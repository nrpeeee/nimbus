use crate::{IpClass, SecurityError, classify_ip};
use serde::{Deserialize, Serialize};
use std::net::IpAddr;
use std::sync::{Arc, RwLock};
use url::{Host, Url};

pub const MAX_URL_LEN: usize = 4_096;

/// Host names that always mean "this machine" or "the cloud metadata service".
const LOCAL_NAMES: &[&str] = &["localhost", "localhost.localdomain", "ip6-localhost", "ip6-loopback"];
const METADATA_NAMES: &[&str] = &["metadata.google.internal", "metadata", "instance-data", "instance-data.ec2.internal"];

/// A destination the user explicitly allowed even though it isn't public.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ApprovedHost {
    pub host: String,
    pub port: Option<u16>,
}

/// Drop a leading `http://` or `https://`, whatever its letter case.
fn strip_scheme_ci(s: &str) -> &str {
    let b = s.as_bytes();
    if b.get(..7).is_some_and(|p| p.eq_ignore_ascii_case(b"http://")) {
        &s[7..]
    } else if b.get(..8).is_some_and(|p| p.eq_ignore_ascii_case(b"https://")) {
        &s[8..]
    } else {
        s
    }
}

/// Cloud-metadata names, including any subdomain of `metadata.google.internal`. `host` must already be lowercase
/// and free of a trailing dot.
fn is_metadata_domain(host: &str) -> bool {
    METADATA_NAMES.contains(&host) || host.ends_with(".metadata.google.internal")
}

impl ApprovedHost {
    /// Parse `host`, `host:port`, `[v6]` or `[v6]:port`.
    pub fn parse(s: &str) -> Option<Self> {
        let s = strip_scheme_ci(s.trim()).trim_end_matches('/');
        if s.is_empty() || s.contains(['/', '?', '#', '@', '\\']) || s.bytes().any(|b| b.is_ascii_whitespace() || b.is_ascii_control()) {
            return None;
        }
        let url = Url::parse(&format!("http://{s}/")).ok()?;
        let host = host_string(&url)?;
        // `http://` normalizes an explicit `:80` away (`port()` is `None`), which would widen "port 80 only" to every
        // port. Re-read it under `https://`, where `:80` is not the default, to keep it.
        let port = url.port().or_else(|| Url::parse(&format!("https://{s}/")).ok().and_then(|u| u.port()));
        Some(Self { host, port })
    }
}

impl std::fmt::Display for ApprovedHost {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let h = if self.host.contains(':') { format!("[{}]", self.host) } else { self.host.clone() };
        match self.port {
            Some(p) => write!(f, "{h}:{p}"),
            None => f.write_str(&h),
        }
    }
}

/// Which non-public destinations are allowed. The default allows none.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct NetworkPolicy {
    approved: Vec<ApprovedHost>,
}

pub type SharedPolicy = Arc<RwLock<NetworkPolicy>>;

impl NetworkPolicy {
    pub fn new(approved: impl IntoIterator<Item = ApprovedHost>) -> Self {
        Self { approved: approved.into_iter().collect() }
    }

    /// Build from user-entered strings, skipping (and returning) any that don't parse.
    pub fn from_strings<S: AsRef<str>>(entries: &[S]) -> (Self, Vec<String>) {
        let mut ok = Vec::new();
        let mut bad = Vec::new();
        for e in entries {
            match ApprovedHost::parse(e.as_ref()) {
                Some(h) => ok.push(h),
                None => bad.push(e.as_ref().to_owned()),
            }
        }
        (Self::new(ok), bad)
    }

    pub fn approved(&self) -> &[ApprovedHost] {
        &self.approved
    }

    pub fn shared(self) -> SharedPolicy {
        Arc::new(RwLock::new(self))
    }

    fn host_approved_any_port(&self, host: &str) -> bool {
        self.approved.iter().any(|a| a.host == host)
    }

    fn host_approved(&self, host: &str, port: u16) -> bool {
        self.approved.iter().any(|a| a.host == host && a.port.is_none_or(|p| p == port))
    }

    /// Validate a URL before any request is made.
    ///
    /// This is the first of three checks; the resolver and redirect handling in
    /// [`crate::SafeHttpClient`] do the rest.
    pub fn check_url(&self, raw: &str) -> Result<Url, SecurityError> {
        if raw.len() > MAX_URL_LEN {
            return Err(SecurityError::InvalidUrl("URL is too long".into()));
        }
        let url = Url::parse(raw.trim()).map_err(|e| SecurityError::InvalidUrl(e.to_string()))?;
        self.check_parsed(&url)?;
        Ok(url)
    }

    pub fn check_parsed(&self, url: &Url) -> Result<(), SecurityError> {
        match url.scheme() {
            "http" | "https" => {}
            other => return Err(SecurityError::SchemeNotAllowed(other.to_owned())),
        }
        if !url.username().is_empty() || url.password().is_some() {
            return Err(SecurityError::CredentialsInUrl);
        }
        let host = host_string(url).ok_or_else(|| SecurityError::InvalidUrl("missing host".into()))?;
        let port = url.port_or_known_default().unwrap_or(80);

        match url.host() {
            Some(Host::Ipv4(v4)) => self.check_ip_for(&host, port, IpAddr::V4(v4)),
            Some(Host::Ipv6(v6)) => self.check_ip_for(&host, port, IpAddr::V6(v6)),
            Some(Host::Domain(_)) => {
                if is_metadata_domain(&host) {
                    return Err(SecurityError::HostBlocked(host));
                }
                let is_local_name = LOCAL_NAMES.contains(&host.as_str()) || host.ends_with(".localhost");
                if is_local_name && !self.host_approved(&host, port) {
                    return Err(SecurityError::DestinationBlocked { host, class: IpClass::Loopback });
                }
                // Approved for a different port only: refuse, otherwise the
                // resolver (which can't see ports) would let it through.
                if self.host_approved_any_port(&host) && !self.host_approved(&host, port) {
                    return Err(SecurityError::HostBlocked(format!("{host}:{port} (approved for a different port)")));
                }
                Ok(())
            }
            None => Err(SecurityError::InvalidUrl("missing host".into())),
        }
    }

    fn check_ip_for(&self, host: &str, port: u16, ip: IpAddr) -> Result<(), SecurityError> {
        let class = classify_ip(ip);
        match class {
            IpClass::Public => Ok(()),
            IpClass::Metadata | IpClass::Unspecified | IpClass::Multicast => {
                Err(SecurityError::DestinationBlocked { host: host.to_owned(), class })
            }
            _ if self.host_approved(host, port) => Ok(()),
            _ => Err(SecurityError::DestinationBlocked { host: host.to_owned(), class }),
        }
    }

    /// Called for every address DNS returns for `host`.
    pub fn allow_resolved(&self, host: &str, ip: IpAddr) -> bool {
        match classify_ip(ip) {
            IpClass::Public => true,
            IpClass::Metadata | IpClass::Unspecified | IpClass::Multicast => false,
            _ => self.host_approved_any_port(&host.trim_end_matches('.').to_ascii_lowercase()),
        }
    }
}

/// Whether a URL points somewhere no approval can ever allow: cloud-metadata names and addresses, the unspecified
/// address, multicast, or credentials embedded in the URL. Unlike [`NetworkPolicy::check_url`] this ignores which
/// hosts the user approved and doesn't reject private or loopback addresses, so it suits artwork URLs, which the
/// UI (not [`crate::SafeHttpClient`]) fetches. It does no DNS lookup.
pub fn is_never_allowed_url(raw: &str) -> bool {
    let Ok(url) = Url::parse(raw.trim()) else { return true };
    if !url.username().is_empty() || url.password().is_some() {
        return true;
    }
    match url.host() {
        Some(Host::Ipv4(v4)) => matches!(classify_ip(IpAddr::V4(v4)), IpClass::Metadata | IpClass::Unspecified | IpClass::Multicast),
        Some(Host::Ipv6(v6)) => matches!(classify_ip(IpAddr::V6(v6)), IpClass::Metadata | IpClass::Unspecified | IpClass::Multicast),
        Some(Host::Domain(d)) => is_metadata_domain(&d.trim_end_matches('.').to_ascii_lowercase()),
        None => true,
    }
}

/// Lowercased host without IPv6 brackets.
fn host_string(url: &Url) -> Option<String> {
    Some(match url.host()? {
        Host::Domain(d) => d.trim_end_matches('.').to_ascii_lowercase(),
        Host::Ipv4(v4) => v4.to_string(),
        Host::Ipv6(v6) => v6.to_string(),
    })
}

/// A URL that's safe to log or show in an error: no credentials, no query
/// string, no fragment, and no path segments that could hold secrets.
///
/// Stremio add-ons keep their configuration (often including auth tokens) in
/// a path segment before `/manifest.json`, e.g. `/%7B"auth_token":"…"%7D/`,
/// and CDNs put signatures in paths too. Any segment that is long, encoded,
/// or JSON-like is replaced with `…`; short structural segments
/// (`catalog`, `tv`, `stream`) and the final file name are kept.
pub fn redact_url(raw: &str) -> String {
    let Ok(url) = Url::parse(raw) else { return "<invalid url>".into() };
    let mut out = format!("{}://{}", url.scheme(), url.host_str().unwrap_or("?"));
    if let Some(p) = url.port() {
        out.push_str(&format!(":{p}"));
    }
    let segments: Vec<&str> = url.path().split('/').skip(1).collect();
    let last = segments.len().saturating_sub(1);
    for (i, seg) in segments.iter().enumerate() {
        out.push('/');
        let sensitive = |s: &str| {
            let lower = s.to_ascii_lowercase();
            s.contains('%')
                || s.contains('{')
                || s.contains('=')
                || lower.contains("token")
                || lower.contains("key")
                || lower.contains("auth")
        };
        if i == last {
            // Keep the resource name (`pp-live-now.json`) unless it looks secret.
            if sensitive(seg) || seg.len() > 64 {
                let ext = seg.rsplit_once('.').map(|(_, e)| e).filter(|e| e.len() <= 5 && !e.contains('%'));
                out.push('…');
                if let Some(e) = ext {
                    out.push('.');
                    out.push_str(e);
                }
            } else {
                out.push_str(seg);
            }
        } else if seg.len() > 24 || sensitive(seg) {
            out.push('…');
        } else {
            out.push_str(seg);
        }
    }
    if url.query().is_some() {
        out.push_str("?…");
    }
    out
}

/// Whether a URL is safe to copy off this device (e.g. a poster in synced
/// library data): http(s), no credentials, query or fragment, and nothing in
/// the path that [`redact_url`] would hide as a possible secret.
pub fn is_shareable_url(raw: &str) -> bool {
    let Ok(url) = Url::parse(raw) else { return false };
    if !matches!(url.scheme(), "http" | "https")
        || !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
        || url.host_str().is_none()
        || is_never_allowed_url(raw)
    {
        return false;
    }
    let mut plain = format!("{}://{}", url.scheme(), url.host_str().unwrap_or_default());
    if let Some(p) = url.port() {
        plain.push_str(&format!(":{p}"));
    }
    plain.push_str(url.path());
    redact_url(raw) == plain
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_policy_blocks_non_public() {
        let p = NetworkPolicy::default();
        assert!(p.check_url("https://example.com/manifest.json").is_ok());
        assert!(p.check_url("http://93.184.216.34/x").is_ok());
        for bad in [
            "http://127.0.0.1:7000/manifest.json",
            "http://localhost/",
            "http://foo.localhost/",
            "http://10.0.0.5/",
            "http://[::1]/",
            "http://[::ffff:127.0.0.1]/",
            "http://169.254.169.254/latest/meta-data/",
            "http://metadata.google.internal/",
            "http://0.0.0.0/",
            "http://2130706433/", // 127.0.0.1 as a decimal integer
            "http://0x7f.1/",     // 127.0.0.1 in hex shorthand
        ] {
            assert!(p.check_url(bad).is_err(), "{bad} should be blocked");
        }
    }

    #[test]
    fn rejects_bad_schemes_and_credentials() {
        let p = NetworkPolicy::default();
        assert!(matches!(p.check_url("file:///etc/passwd"), Err(SecurityError::SchemeNotAllowed(_))));
        assert!(matches!(p.check_url("ftp://example.com/"), Err(SecurityError::SchemeNotAllowed(_))));
        assert!(matches!(p.check_url("javascript:alert(1)"), Err(SecurityError::SchemeNotAllowed(_))));
        assert!(matches!(p.check_url("https://user:pw@example.com/"), Err(SecurityError::CredentialsInUrl)));
        assert!(p.check_url(&format!("https://e.com/{}", "a".repeat(5000))).is_err());
    }

    #[test]
    fn approved_hosts() {
        let (p, bad) = NetworkPolicy::from_strings(&["127.0.0.1:7000", "nas.lan", "[::1]", "not a host/x"]);
        assert_eq!(bad, vec!["not a host/x"]);
        assert!(p.check_url("http://127.0.0.1:7000/manifest.json").is_ok());
        assert!(p.check_url("http://127.0.0.1:22/").is_err(), "port is part of the approval");
        assert!(p.check_url("http://[::1]:9/").is_ok());
        assert!(p.check_url("http://nas.lan:8096/").is_ok());
        // Metadata endpoints stay blocked even if someone approves them.
        let (p2, _) = NetworkPolicy::from_strings(&["169.254.169.254"]);
        assert!(p2.check_url("http://169.254.169.254/").is_err());
    }

    #[test]
    fn port_scoped_domain_approval() {
        let (p, _) = NetworkPolicy::from_strings(&["nas.lan:8096"]);
        assert!(p.check_url("http://nas.lan:8096/").is_ok());
        assert!(p.check_url("http://nas.lan:22/").is_err());
    }

    #[test]
    fn explicit_port_80_is_not_widened_to_every_port() {
        let h = ApprovedHost::parse("127.0.0.1:80").unwrap();
        assert_eq!(h.port, Some(80));
        assert_eq!(ApprovedHost::parse("HTTP://nas.lan:80/").unwrap().port, Some(80));
        assert_eq!(ApprovedHost::parse("nas.lan").unwrap().port, None);
        let (p, _) = NetworkPolicy::from_strings(&["127.0.0.1:80"]);
        assert!(p.check_url("http://127.0.0.1/").is_ok());
        assert!(p.check_url("http://127.0.0.1:22/").is_err());
    }

    #[test]
    fn approved_host_input_is_strict() {
        assert_eq!(ApprovedHost::parse("HTTPS://NAS.lan:8096").unwrap(), ApprovedHost { host: "nas.lan".into(), port: Some(8096) });
        for bad in ["nas.lan?x=1", "nas.lan#f", "nas lan", "nas\t.lan", "user@nas.lan", "nas.lan\\x"] {
            assert!(ApprovedHost::parse(bad).is_none(), "{bad:?} should be rejected");
        }
    }

    #[test]
    fn trailing_dot_names_still_match_approvals() {
        let (p, _) = NetworkPolicy::from_strings(&["nas.lan"]);
        let private: IpAddr = "192.168.1.20".parse().unwrap();
        assert!(p.allow_resolved("nas.lan.", private));
        assert!(p.allow_resolved("NAS.LAN.", private));
        assert!(p.check_url("http://nas.lan.:8096/").is_ok());
    }

    #[test]
    fn metadata_subdomains_are_never_allowed() {
        let p = NetworkPolicy::default();
        assert!(p.check_url("http://foo.metadata.google.internal/").is_err());
        assert!(p.check_url("http://metadata.google.internal./").is_err());
        assert!(is_never_allowed_url("http://a.metadata.google.internal/x.png"));
        assert!(!is_never_allowed_url("http://notmetadata.google.internal.example.com/x.png"));
        assert!(!is_shareable_url("http://169.254.169.254/latest/meta-data"));
        assert!(!is_shareable_url("http://a.metadata.google.internal/p.jpg"));
    }

    #[test]
    fn resolver_filter() {
        let (p, _) = NetworkPolicy::from_strings(&["nas.lan"]);
        let private: IpAddr = "192.168.1.20".parse().unwrap();
        let public: IpAddr = "1.1.1.1".parse().unwrap();
        let meta: IpAddr = "169.254.169.254".parse().unwrap();
        assert!(p.allow_resolved("evil.example", public));
        assert!(!p.allow_resolved("evil.example", private), "DNS rebinding to a private address");
        assert!(p.allow_resolved("NAS.lan", private));
        assert!(!p.allow_resolved("nas.lan", meta));
    }

    #[test]
    fn redaction() {
        assert_eq!(
            redact_url("https://user:pw@cdn.example.com:8443/v/file.mp4?token=SECRET#t=1"),
            "https://cdn.example.com:8443/v/file.mp4?…"
        );
        assert_eq!(redact_url("nonsense"), "<invalid url>");
        assert!(!redact_url("https://a.b/x?sig=abc").contains("abc"));
    }

    #[test]
    fn shareable_urls_carry_no_secrets() {
        assert!(is_shareable_url("https://image.tmdb.org/t/p/w500/kXfqcdQKsToO0OUXHcrrNCHDBzO.jpg"));
        assert!(is_shareable_url("https://images.metahub.space/poster/medium/tt0111161/img"));
        assert!(!is_shareable_url("https://cdn.example/p.jpg?token=abc"));
        assert!(!is_shareable_url("https://user:pw@cdn.example/p.jpg"));
        assert!(!is_shareable_url("https://addon.example/eyJhcGlLZXkiOiJzZWNyZXQifQ/poster/1.jpg"));
        assert!(!is_shareable_url("https://addon.example/apikey123/poster.jpg"));
        assert!(!is_shareable_url("file:///etc/passwd"));
    }

    #[test]
    fn redaction_hides_addon_config_in_path() {
        let u = "https://addon.example/%7B%22auth_token%22%3A%22SECRET123%22%7D/catalog/tv/pp-live-now.json";
        let r = redact_url(u);
        assert_eq!(r, "https://addon.example/…/catalog/tv/pp-live-now.json");
        assert!(!r.contains("SECRET"));
        // Plain base64-ish config segments and signed CDN paths too.
        let r = redact_url("https://a.example/eyJhbGciOiJIUzI1NiJ9abcdefghijkl/manifest.json");
        assert_eq!(r, "https://a.example/…/manifest.json");
        let r = redact_url("https://cdn.example/hls/api_key=XYZ/index.m3u8");
        assert_eq!(r, "https://cdn.example/hls/…/index.m3u8");
        let r = redact_url("https://cdn.example/v/token-abc123.mp4");
        assert_eq!(r, "https://cdn.example/v/….mp4");
    }
}
