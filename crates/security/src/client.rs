use crate::{IpClass, NetworkPolicy, SecurityError, SharedPolicy, redact_url};
use futures::StreamExt;
use reqwest::dns::{Addrs, Name, Resolve, Resolving};
use reqwest::header::{
    AUTHORIZATION, COOKIE, HeaderMap, HeaderName, HeaderValue, LOCATION, ORIGIN, PROXY_AUTHORIZATION, RANGE, WWW_AUTHENTICATE,
};
use serde::de::DeserializeOwned;
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;
use url::Url;

const MAX_REDIRECTS: usize = 5;

/// An HTTP client that only talks to destinations the [`NetworkPolicy`] allows.
#[derive(Clone)]
pub struct SafeHttpClient {
    inner: reqwest::Client,
    /// The same restrictions, without a limit on the whole request: for a video that is read for hours.
    stream: reqwest::Client,
    policy: SharedPolicy,
}

/// Where a playback URL ends up, and the request headers that may still be sent there.
#[derive(Debug, Clone)]
pub struct ResolvedPlayback {
    pub url: Url,
    pub headers: Vec<(String, String)>,
}

#[derive(Debug)]
pub struct FetchedBytes {
    pub final_url: Url,
    pub content_type: Option<String>,
    pub bytes: Vec<u8>,
}

/// Filters every DNS answer through the policy, so the address we actually
/// connect to is the address we checked (no DNS-rebinding window).
struct PolicyResolver {
    policy: SharedPolicy,
}

impl Resolve for PolicyResolver {
    fn resolve(&self, name: Name) -> Resolving {
        let policy = self.policy.clone();
        let host = name.as_str().to_owned();
        Box::pin(async move {
            let addrs: Vec<SocketAddr> = tokio::net::lookup_host((host.as_str(), 0)).await?.collect();
            if addrs.is_empty() {
                // Not a policy decision: there was simply nothing to connect to.
                let err: Box<dyn std::error::Error + Send + Sync> =
                    Box::new(SecurityError::Network { url: host, message: "DNS lookup returned no addresses".into() });
                return Err(err);
            }
            let policy = policy.read().map(|p| p.clone()).unwrap_or_default();
            let allowed: Vec<SocketAddr> = addrs.iter().copied().filter(|a| policy.allow_resolved(&host, a.ip())).collect();
            if allowed.is_empty() {
                let class = addrs.first().map(|a| crate::classify_ip(a.ip())).unwrap_or(IpClass::Reserved);
                let err: Box<dyn std::error::Error + Send + Sync> = Box::new(SecurityError::DestinationBlocked { host, class });
                return Err(err);
            }
            let it: Addrs = Box::new(allowed.into_iter());
            Ok(it)
        })
    }
}

impl SafeHttpClient {
    pub fn new(policy: SharedPolicy) -> Self {
        Self::with_timeouts(policy, Duration::from_secs(8), Duration::from_secs(20))
    }

    pub fn with_timeouts(policy: SharedPolicy, connect: Duration, total: Duration) -> Self {
        let build = |total: Option<Duration>| {
            let b = reqwest::Client::builder()
                // Redirects are followed by hand so each hop is validated.
                .redirect(reqwest::redirect::Policy::none())
                // A proxy would resolve names itself and defeat the DNS check.
                .no_proxy()
                .dns_resolver(Arc::new(PolicyResolver { policy: policy.clone() }))
                .connect_timeout(connect)
                .user_agent(concat!("nimbus-media/", env!("CARGO_PKG_VERSION")));
            match total {
                Some(t) => b.timeout(t),
                // A stalled connection still ends: no data for this long.
                // Disable transparent gzip on stream relays so HTTP byte ranges and Content-Length stay exact.
                None => b.no_gzip().read_timeout(Duration::from_secs(30)),
            }
            .build()
            .expect("reqwest client builds with static configuration")
        };
        Self { inner: build(Some(total)), stream: build(None), policy }
    }

    pub fn policy(&self) -> &SharedPolicy {
        &self.policy
    }

    fn snapshot(&self) -> NetworkPolicy {
        self.policy.read().map(|p| p.clone()).unwrap_or_default()
    }

    pub fn check_url(&self, raw: &str) -> Result<Url, SecurityError> {
        self.snapshot().check_url(raw)
    }

    /// GET a URL and return at most `max_bytes` of body.
    pub async fn fetch(&self, raw: &str, max_bytes: usize) -> Result<FetchedBytes, SecurityError> {
        self.fetch_with_headers(raw, &[], max_bytes).await
    }

    /// GET a URL with validated headers and return at most `max_bytes` of body.
    pub async fn fetch_with_headers(
        &self,
        raw: &str,
        headers: &[(String, String)],
        max_bytes: usize,
    ) -> Result<FetchedBytes, SecurityError> {
        let map = build_headers(headers)?;
        let (final_url, resp, _) = self.send_following(raw, map, None).await?;
        let content_type = resp.headers().get(reqwest::header::CONTENT_TYPE).and_then(|v| v.to_str().ok()).map(str::to_owned);
        let bytes = read_limited(resp, max_bytes, &final_url).await?;
        Ok(FetchedBytes { final_url, content_type, bytes })
    }

    /// Open a long download (a video being relayed to another device): follows redirects like [`Self::fetch`], checking
    /// every hop, but has no limit on the whole transfer and hands back the response to read as it arrives. `headers`
    /// get the usual provider-header checks; `range` and `if_range` are passed on as given.
    pub async fn open_stream(
        &self,
        raw: &str,
        headers: &[(String, String)],
        range: Option<&str>,
        if_range: Option<&str>,
    ) -> Result<(Url, reqwest::Response), SecurityError> {
        let (url, resp, _) = self.open_stream_inner(reqwest::Method::GET, raw, headers, range, if_range, false).await?;
        Ok((url, resp))
    }

    /// Like [`Self::open_stream`], but forwards `method` (`GET` or `HEAD`) and returns non-2xx upstream HTTP responses
    /// intact (e.g. `416`, `404`) along with the post-redirect filtered request headers so the loopback policy proxy can
    /// faithfully relay status codes and derive headers for rewritten HLS child resources.
    pub(crate) async fn open_stream_raw(
        &self,
        method: reqwest::Method,
        raw: &str,
        headers: &[(String, String)],
        range: Option<&str>,
        if_range: Option<&str>,
    ) -> Result<(Url, reqwest::Response, HeaderMap), SecurityError> {
        self.open_stream_inner(method, raw, headers, range, if_range, true).await
    }

    async fn open_stream_inner(
        &self,
        method: reqwest::Method,
        raw: &str,
        headers: &[(String, String)],
        range: Option<&str>,
        if_range: Option<&str>,
        allow_non_2xx: bool,
    ) -> Result<(Url, reqwest::Response, HeaderMap), SecurityError> {
        let mut map = HeaderMap::new();
        for (k, v) in headers {
            let (name, value) = crate::validate_header(k, v)?;
            let hname = HeaderName::from_bytes(name.as_bytes()).map_err(|_| SecurityError::InvalidHeader(k.clone()))?;
            let hvalue = HeaderValue::from_str(&value).map_err(|_| SecurityError::InvalidHeader(k.clone()))?;
            map.insert(hname, hvalue);
        }
        if let Some(r) = range {
            map.insert(RANGE, HeaderValue::from_str(r).map_err(|_| SecurityError::InvalidHeader("range".into()))?);
        }
        if let Some(r) = if_range {
            map.insert(reqwest::header::IF_RANGE, HeaderValue::from_str(r).map_err(|_| SecurityError::InvalidHeader("if-range".into()))?);
        }
        self.send_following_on(&self.stream, method, raw, map, None, allow_non_2xx).await
    }

    pub async fn get_json<T: DeserializeOwned>(&self, raw: &str, max_bytes: usize) -> Result<(Url, T), SecurityError> {
        self.get_json_with_headers(raw, &[], max_bytes).await
    }

    pub async fn get_json_with_headers<T: DeserializeOwned>(
        &self,
        raw: &str,
        headers: &[(String, String)],
        max_bytes: usize,
    ) -> Result<(Url, T), SecurityError> {
        let f = self.fetch_with_headers(raw, headers, max_bytes).await?;
        let v = serde_json::from_slice(&f.bytes).map_err(|e| SecurityError::Decode(e.to_string()))?;
        Ok((f.final_url, v))
    }

    /// POST JSON to a URL validated by the [`NetworkPolicy`] (no automatic redirects, so credentials in the body or
    /// headers are never bounced elsewhere) and decode a size-capped JSON response.
    pub async fn post_json<B: serde::Serialize, T: DeserializeOwned>(
        &self,
        raw: &str,
        headers: &[(String, String)],
        body: &B,
        max_bytes: usize,
    ) -> Result<(Url, T), SecurityError> {
        let policy = self.snapshot();
        let url = policy.check_url(raw)?;
        let map = build_headers(headers)?;
        tracing::debug!(url = %redact_url(url.as_str()), "POST");
        let resp = self.inner.post(url.clone()).headers(map).json(body).send().await.map_err(|e| map_reqwest(e, &url))?;
        let status = resp.status();
        if !status.is_success() {
            return Err(SecurityError::HttpStatus { status: status.as_u16(), url: redact_url(url.as_str()) });
        }
        let bytes = read_limited(resp, max_bytes, &url).await?;
        let v = serde_json::from_slice(&bytes).map_err(|e| SecurityError::Decode(e.to_string()))?;
        Ok((url, v))
    }

    /// Follow a playback URL's redirects (validating each hop) without
    /// downloading it, and return where it ends up. The player is then given
    /// the final URL, so it never follows an unvalidated redirect itself.
    pub async fn resolve_playback_url(&self, raw: &str, headers: &[(String, String)]) -> Result<Url, SecurityError> {
        self.resolve_playback_url_within(raw, headers, None).await
    }

    /// Like `resolve_playback_url`, but the whole check (every redirect hop together) may take up to `timeout` instead
    /// of the client's usual limit per request. Some providers resolve the real video address on demand through a
    /// chain of slow redirects, so a limit per hop would add up to minutes.
    pub async fn resolve_playback_url_within(
        &self,
        raw: &str,
        headers: &[(String, String)],
        timeout: Option<Duration>,
    ) -> Result<Url, SecurityError> {
        Ok(self.resolve_playback(raw, headers, timeout).await?.url)
    }

    /// Follow a playback URL's redirects like [`Self::resolve_playback_url_within`], and also return which of
    /// `headers` may go to where it ends up. Credentials (`Authorization`, `Cookie`, …) given for one origin are
    /// dropped once a redirect leaves it, and the player must be handed this filtered list, not the original one:
    /// otherwise it would send them to the other origin itself.
    pub async fn resolve_playback(
        &self,
        raw: &str,
        headers: &[(String, String)],
        timeout: Option<Duration>,
    ) -> Result<ResolvedPlayback, SecurityError> {
        let mut map = HeaderMap::new();
        let mut validated: Vec<(String, String)> = Vec::with_capacity(headers.len());
        for (k, v) in headers {
            // The same allowlist and value checks as every other provider-supplied header.
            let (name, value) = crate::validate_header(k, v)?;
            let hname = HeaderName::from_bytes(name.as_bytes()).map_err(|_| SecurityError::InvalidHeader(k.clone()))?;
            let hvalue = HeaderValue::from_str(&value).map_err(|_| SecurityError::InvalidHeader(k.clone()))?;
            map.insert(hname, hvalue);
            validated.push((name, value));
        }
        map.insert(RANGE, HeaderValue::from_static("bytes=0-0"));
        let (url, resp, sent) = self.send_following(raw, map, timeout).await?;
        drop(resp); // don't read the body
        // Every name parsed above, so the lookup can't fail; RANGE was our own and isn't in `headers`.
        let headers =
            validated.into_iter().filter(|(k, _)| HeaderName::from_bytes(k.as_bytes()).is_ok_and(|n| sent.contains_key(&n))).collect();
        Ok(ResolvedPlayback { url, headers })
    }

    /// The torrent trackers from `trackers` that the policy lets the torrent engine announce to.
    ///
    /// The engine contacts trackers itself (HTTP or UDP), outside this client, so an add-on could otherwise point it
    /// at a router or NAS on the local network. Each tracker's address is checked like a URL, and a tracker given by
    /// name must also resolve only to allowed addresses. Names that don't resolve within a moment are dropped too:
    /// they couldn't be checked, and the torrent still finds peers through the DHT and the other trackers.
    pub async fn allowed_trackers(&self, trackers: &[String]) -> Vec<String> {
        const RESOLVE_TIMEOUT: Duration = Duration::from_millis(1500);
        let policy = self.snapshot();
        let checks = trackers.iter().map(|raw| {
            let policy = policy.clone();
            async move {
                let (host, port) = tracker_address(raw)?;
                // The same rules as for a URL: literal private and loopback addresses, local names, metadata hosts.
                let as_http = if host.contains(':') { format!("http://[{host}]:{port}/") } else { format!("http://{host}:{port}/") };
                let url = policy.check_url(&as_http).ok()?;
                // Only pass on an address written the standard way (no `0x7f.1`, `2130706433`, …): the engine parses
                // it again itself, and must not read anything other than what was checked here.
                if !url.host_str()?.trim_start_matches('[').trim_end_matches(']').eq_ignore_ascii_case(&host) {
                    return None;
                }
                if let Some(url::Host::Domain(name)) = url.host() {
                    let resolved = tokio::time::timeout(RESOLVE_TIMEOUT, tokio::net::lookup_host((name, port))).await.ok()?.ok()?;
                    let addrs: Vec<SocketAddr> = resolved.collect();
                    if addrs.is_empty() || !addrs.iter().all(|a| policy.allow_resolved(name, a.ip())) {
                        return None;
                    }
                }
                Some(raw.clone())
            }
        });
        let kept: Vec<String> = futures::future::join_all(checks).await.into_iter().flatten().collect();
        if kept.len() < trackers.len() {
            tracing::info!(
                kept = kept.len(),
                dropped = trackers.len() - kept.len(),
                "torrent trackers outside the network policy were dropped"
            );
        }
        kept
    }

    async fn send_following(
        &self,
        raw: &str,
        headers: HeaderMap,
        timeout: Option<Duration>,
    ) -> Result<(Url, reqwest::Response, HeaderMap), SecurityError> {
        self.send_following_on(&self.inner, reqwest::Method::GET, raw, headers, timeout, false).await
    }

    async fn send_following_on(
        &self,
        client: &reqwest::Client,
        method: reqwest::Method,
        raw: &str,
        mut headers: HeaderMap,
        timeout: Option<Duration>,
        allow_non_2xx: bool,
    ) -> Result<(Url, reqwest::Response, HeaderMap), SecurityError> {
        let policy = self.snapshot();
        let mut url = policy.check_url(raw)?;
        let began = std::time::Instant::now();
        for _ in 0..=MAX_REDIRECTS {
            tracing::debug!(%method, url = %redact_url(url.as_str()), "upstream request");
            let mut request = client.request(method.clone(), url.clone()).headers(headers.clone());
            if let Some(total) = timeout {
                // What is left of the whole budget, not a fresh allowance for every hop.
                let left = total.checked_sub(began.elapsed()).filter(|d| !d.is_zero());
                let Some(left) = left else { return Err(SecurityError::Timeout { url: redact_url(url.as_str()) }) };
                request = request.timeout(left);
            }
            let resp = request.send().await.map_err(|e| map_reqwest(e, &url))?;
            let status = resp.status();
            // Only the statuses that mean "go to Location"; 300, 305 and the like don't.
            if matches!(status.as_u16(), 301 | 302 | 303 | 307 | 308) {
                let loc = resp
                    .headers()
                    .get(LOCATION)
                    .and_then(|v| v.to_str().ok())
                    .ok_or_else(|| SecurityError::InvalidUrl("redirect without Location".into()))?;
                let next = url.join(loc).map_err(|e| SecurityError::InvalidUrl(e.to_string()))?;
                policy.check_parsed(&next)?;
                // Another origin was never trusted with this one's credentials, so they don't follow the redirect
                // (browsers drop them too). Ordinary headers (referer, range, provider keys) still go through.
                let crossed = next.scheme() != url.scheme()
                    || next.host_str() != url.host_str()
                    || next.port_or_known_default() != url.port_or_known_default();
                if crossed {
                    for name in [AUTHORIZATION, COOKIE, ORIGIN, PROXY_AUTHORIZATION, WWW_AUTHENTICATE] {
                        headers.remove(name);
                    }
                }
                url = next;
                continue;
            }
            if !allow_non_2xx && !status.is_success() {
                return Err(SecurityError::HttpStatus { status: status.as_u16(), url: redact_url(url.as_str()) });
            }
            return Ok((url, resp, headers));
        }
        Err(SecurityError::TooManyRedirects)
    }
}

fn build_headers(headers: &[(String, String)]) -> Result<HeaderMap, SecurityError> {
    let mut map = HeaderMap::new();
    for (k, v) in headers {
        let (name, value) = crate::validate_header(k, v)?;
        let hname = HeaderName::from_bytes(name.as_bytes()).map_err(|_| SecurityError::InvalidHeader(k.clone()))?;
        let hvalue = HeaderValue::from_str(&value).map_err(|_| SecurityError::InvalidHeader(k.clone()))?;
        map.insert(hname, hvalue);
    }
    Ok(map)
}

async fn read_limited(resp: reqwest::Response, max: usize, url: &Url) -> Result<Vec<u8>, SecurityError> {
    if resp.content_length().is_some_and(|n| n > max as u64) {
        return Err(SecurityError::ResponseTooLarge { limit: max });
    }
    let mut out = Vec::new();
    let mut stream = resp.bytes_stream();
    while let Some(chunk) = stream.next().await {
        let chunk = chunk.map_err(|e| map_reqwest(e, url))?;
        if chunk.len() > max.saturating_sub(out.len()) {
            return Err(SecurityError::ResponseTooLarge { limit: max });
        }
        out.extend_from_slice(&chunk);
    }
    Ok(out)
}

/// Surface our own policy error if the resolver produced it; otherwise describe
/// the failure without leaking query strings.
fn map_reqwest(e: reqwest::Error, url: &Url) -> SecurityError {
    let mut src: Option<&(dyn std::error::Error + 'static)> = Some(&e);
    while let Some(s) = src {
        if let Some(SecurityError::DestinationBlocked { host, class }) = s.downcast_ref::<SecurityError>() {
            return SecurityError::DestinationBlocked { host: host.clone(), class: *class };
        }
        src = s.source();
    }
    let url = redact_url(url.as_str());
    if e.is_timeout() {
        return SecurityError::Timeout { url };
    }
    let mut message = e.to_string();
    let mut src = std::error::Error::source(&e);
    while let Some(s) = src {
        message = s.to_string();
        src = s.source();
    }
    SecurityError::Network { url, message }
}

/// Host and port of an `http(s)://` or `udp://` tracker URL. (For `udp://` the URL parser keeps the host as plain
/// text, so it is checked by re-reading it as an `http://` address.)
fn tracker_address(raw: &str) -> Option<(String, u16)> {
    let url = Url::parse(raw.trim()).ok()?;
    let port = match url.scheme() {
        "http" | "https" => url.port_or_known_default()?,
        "udp" => url.port()?,
        _ => return None,
    };
    if port == 0 || !url.username().is_empty() || url.password().is_some() {
        return None;
    }
    let host = url.host_str()?.trim_start_matches('[').trim_end_matches(']').to_owned();
    (!host.is_empty()).then_some((host, port))
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    /// A one-route HTTP server that answers every request with `response`.
    async fn serve(response: String) -> u16 {
        let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = l.local_addr().unwrap().port();
        tokio::spawn(async move {
            loop {
                let Ok((mut s, _)) = l.accept().await else { break };
                let r = response.clone();
                tokio::spawn(async move {
                    let mut buf = [0u8; 2048];
                    let _ = s.read(&mut buf).await;
                    let _ = s.write_all(r.as_bytes()).await;
                });
            }
        });
        port
    }

    fn ok(body: &str) -> String {
        format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len())
    }

    fn redirect(to: &str) -> String {
        format!("HTTP/1.1 302 Found\r\nLocation: {to}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
    }

    fn client(approved: &[&str]) -> SafeHttpClient {
        SafeHttpClient::new(NetworkPolicy::from_strings(approved).0.shared())
    }

    /// Like serve, but records the head of every request it receives so a test can inspect the headers.
    async fn capture(response: String) -> (u16, Arc<std::sync::Mutex<Vec<String>>>) {
        let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = l.local_addr().unwrap().port();
        let seen = Arc::new(std::sync::Mutex::new(Vec::new()));
        let sink = seen.clone();
        tokio::spawn(async move {
            loop {
                let Ok((mut s, _)) = l.accept().await else { break };
                let r = response.clone();
                let sink = sink.clone();
                tokio::spawn(async move {
                    let mut buf = [0u8; 2048];
                    let n = s.read(&mut buf).await.unwrap_or(0);
                    sink.lock().unwrap().push(String::from_utf8_lossy(&buf[..n]).to_ascii_lowercase());
                    let _ = s.write_all(r.as_bytes()).await;
                });
            }
        });
        (port, seen)
    }

    #[tokio::test]
    async fn a_redirect_to_another_origin_drops_this_origin_s_credentials() {
        let body = "HTTP/1.1 206 Partial Content\r\nContent-Length: 1\r\nConnection: close\r\n\r\nx";
        let (target, seen) = capture(body.to_string()).await;
        // Another name for the same machine, so the hop really crosses origins.
        let first = serve(redirect(&format!("http://localhost:{target}/video.mp4"))).await;
        let c = client(&[&format!("127.0.0.1:{first}"), &format!("localhost:{target}")]);
        let headers = [
            ("authorization".to_owned(), "Bearer secret".to_owned()),
            ("cookie".to_owned(), "sid=1".to_owned()),
            ("referer".to_owned(), "http://127.0.0.1/".to_owned()),
        ];
        let url = c.resolve_playback_url_within(&format!("http://127.0.0.1:{first}/play"), &headers, None).await.unwrap();
        assert_eq!(url.host_str(), Some("localhost"));
        let head = seen.lock().unwrap().first().cloned().unwrap_or_default();
        assert!(!head.contains("bearer secret"), "authorization went to the other origin: {head}");
        assert!(!head.contains("sid=1"), "the cookie went to the other origin: {head}");
        assert!(head.contains("referer"), "ordinary headers still go through: {head}");
    }

    #[tokio::test]
    async fn the_player_is_not_handed_credentials_for_another_origin() {
        let body = "HTTP/1.1 206 Partial Content\r\nContent-Length: 1\r\nConnection: close\r\n\r\nx";
        let target = serve(body.to_string()).await;
        let first = serve(redirect(&format!("http://localhost:{target}/video.mp4"))).await;
        let c = client(&[&format!("127.0.0.1:{first}"), &format!("localhost:{target}")]);
        let headers = [
            ("authorization".to_owned(), "Bearer secret".to_owned()),
            ("cookie".to_owned(), "sid=1".to_owned()),
            ("referer".to_owned(), "http://127.0.0.1/".to_owned()),
            ("user-agent".to_owned(), "VLC/3".to_owned()),
        ];
        let r = c.resolve_playback(&format!("http://127.0.0.1:{first}/play"), &headers, None).await.unwrap();
        assert_eq!(r.url.host_str(), Some("localhost"));
        let names: Vec<&str> = r.headers.iter().map(|(k, _)| k.as_str()).collect();
        assert_eq!(names, vec!["referer", "user-agent"], "only the headers that survived the redirect");
    }

    #[tokio::test]
    async fn the_player_keeps_every_header_when_the_origin_stays_the_same() {
        let port = serve("HTTP/1.1 206 Partial Content\r\nContent-Length: 1\r\nConnection: close\r\n\r\nx".into()).await;
        let c = client(&[&format!("127.0.0.1:{port}")]);
        let headers = [("authorization".to_owned(), "Bearer secret".to_owned()), ("cookie".to_owned(), "sid=1".to_owned())];
        let r = c.resolve_playback(&format!("http://127.0.0.1:{port}/play"), &headers, None).await.unwrap();
        assert_eq!(r.headers, headers.to_vec());
    }

    #[tokio::test]
    async fn same_origin_redirects_keep_the_provider_s_headers() {
        let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = l.local_addr().unwrap().port();
        let seen = Arc::new(std::sync::Mutex::new(Vec::new()));
        let sink = seen.clone();
        tokio::spawn(async move {
            loop {
                let Ok((mut s, _)) = l.accept().await else { break };
                let sink = sink.clone();
                tokio::spawn(async move {
                    let mut buf = [0u8; 2048];
                    let n = s.read(&mut buf).await.unwrap_or(0);
                    let head = String::from_utf8_lossy(&buf[..n]).to_ascii_lowercase();
                    let first = !head.contains("/video.mp4");
                    sink.lock().unwrap().push(head);
                    let resp = if first {
                        "HTTP/1.1 302 Found\r\nLocation: /video.mp4\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                    } else {
                        "HTTP/1.1 206 Partial Content\r\nContent-Length: 1\r\nConnection: close\r\n\r\nx"
                    };
                    let _ = s.write_all(resp.as_bytes()).await;
                });
            }
        });
        let c = client(&[&format!("127.0.0.1:{port}")]);
        let headers = [("authorization".to_owned(), "Bearer secret".to_owned())];
        c.resolve_playback_url_within(&format!("http://127.0.0.1:{port}/play"), &headers, None).await.unwrap();
        let last = seen.lock().unwrap().last().cloned().unwrap_or_default();
        assert!(last.contains("bearer secret"), "a same-origin hop keeps its credentials: {last}");
    }

    #[tokio::test]
    async fn trackers_on_the_local_network_are_dropped() {
        let c = client(&["127.0.0.1:6969"]);
        let trackers: Vec<String> = [
            "udp://93.184.216.34:1337/announce",        // public: kept
            "http://93.184.216.34/announce",            // public: kept
            "udp://192.168.1.1:80/announce",            // the router
            "http://10.0.0.5:8080/announce",            // something on the LAN
            "udp://[::1]:6969/announce",                // loopback, v6
            "http://localhost:6969/announce",           // a local name
            "http://169.254.169.254/latest/meta-data/", // cloud metadata
            "udp://0x7f.1:6969/announce",               // 127.0.0.1 in another spelling, even though approved
            "udp://127.0.0.1:6969/announce",            // approved by the user: kept
            "udp://127.0.0.1:22/announce",              // approved for another port only
            "wss://93.184.216.34/announce",             // not a tracker scheme the engine uses
            "udp://user:pw@93.184.216.34:1337/",        // credentials
            "udp://93.184.216.34/announce",             // UDP without a port
            "udp://tracker.invalid:1337/announce",      // a name that doesn't resolve
        ]
        .map(String::from)
        .to_vec();
        let kept = c.allowed_trackers(&trackers).await;
        assert_eq!(kept, vec!["udp://93.184.216.34:1337/announce", "http://93.184.216.34/announce", "udp://127.0.0.1:6969/announce"]);
    }

    #[tokio::test]
    async fn a_tracker_name_that_resolves_to_a_private_address_is_dropped() {
        // "localhost" stands in for a public-looking name whose DNS points inside the network.
        let c = client(&[]);
        assert!(c.allowed_trackers(&["udp://localhost.:6969/announce".into()]).await.is_empty());
        assert!(c.allowed_trackers(&["udp://LocalHost:6969/announce".into()]).await.is_empty(), "capitals don't hide it");
        // Approved by name, its loopback answers are fine.
        let c = client(&["localhost:6969"]);
        assert_eq!(c.allowed_trackers(&["udp://localhost:6969/announce".into()]).await.len(), 1);
        assert_eq!(c.allowed_trackers(&["udp://LOCALHOST:6969/announce".into()]).await.len(), 1, "names are case-insensitive");
    }

    #[tokio::test]
    async fn loopback_needs_approval() {
        let port = serve(ok("{\"a\":1}")).await;
        let url = format!("http://127.0.0.1:{port}/m.json");
        assert!(matches!(client(&[]).fetch(&url, 1024).await, Err(SecurityError::DestinationBlocked { .. })));
        let c = client(&[&format!("127.0.0.1:{port}")]);
        let (_, v): (_, serde_json::Value) = c.get_json(&url, 1024).await.unwrap();
        assert_eq!(v["a"], 1);
    }

    #[tokio::test]
    async fn localhost_name_goes_through_resolver_filter() {
        let port = serve(ok("{}")).await;
        // "localhost" is approved by name, so its loopback answers are allowed…
        let c = client(&[&format!("localhost:{port}")]);
        assert!(c.fetch(&format!("http://localhost:{port}/"), 1024).await.is_ok());
    }

    #[tokio::test]
    async fn redirect_to_metadata_is_blocked() {
        let port = serve(redirect("http://169.254.169.254/latest/meta-data/")).await;
        let c = client(&[&format!("127.0.0.1:{port}")]);
        let err = c.fetch(&format!("http://127.0.0.1:{port}/"), 1024).await.unwrap_err();
        assert!(matches!(err, SecurityError::DestinationBlocked { class: IpClass::Metadata, .. }), "{err}");
    }

    #[tokio::test]
    async fn redirect_to_unapproved_private_port_is_blocked() {
        let target = serve(ok("{}")).await;
        let port = serve(redirect(&format!("http://127.0.0.1:{target}/secret"))).await;
        let c = client(&[&format!("127.0.0.1:{port}")]);
        assert!(c.fetch(&format!("http://127.0.0.1:{port}/"), 1024).await.is_err());
    }

    #[tokio::test]
    async fn redirect_scheme_change_is_blocked() {
        let port = serve(redirect("file:///etc/passwd")).await;
        let c = client(&[&format!("127.0.0.1:{port}")]);
        assert!(matches!(c.fetch(&format!("http://127.0.0.1:{port}/"), 1024).await, Err(SecurityError::SchemeNotAllowed(_))));
    }

    #[tokio::test]
    async fn redirect_loop_is_bounded() {
        let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = l.local_addr().unwrap().port();
        drop(l);
        let port = {
            // server that redirects to itself
            let l = TcpListener::bind(("127.0.0.1", port)).await.unwrap();
            let r = redirect(&format!("http://127.0.0.1:{port}/again"));
            tokio::spawn(async move {
                loop {
                    let Ok((mut s, _)) = l.accept().await else { break };
                    let r = r.clone();
                    tokio::spawn(async move {
                        let mut buf = [0u8; 1024];
                        let _ = s.read(&mut buf).await;
                        let _ = s.write_all(r.as_bytes()).await;
                    });
                }
            });
            port
        };
        let c = client(&[&format!("127.0.0.1:{port}")]);
        assert!(matches!(c.fetch(&format!("http://127.0.0.1:{port}/"), 1024).await, Err(SecurityError::TooManyRedirects)));
    }

    #[tokio::test]
    async fn body_limit_is_enforced() {
        let port = serve(ok(&"x".repeat(5000))).await;
        let c = client(&[&format!("127.0.0.1:{port}")]);
        assert!(matches!(c.fetch(&format!("http://127.0.0.1:{port}/"), 1000).await, Err(SecurityError::ResponseTooLarge { .. })));
    }

    #[tokio::test]
    async fn chunked_body_limit_is_enforced() {
        // No Content-Length: the limit must be enforced while streaming.
        let chunk = "x".repeat(800);
        let body = format!("{:x}\r\n{chunk}\r\n{:x}\r\n{chunk}\r\n0\r\n\r\n", chunk.len(), chunk.len());
        let resp = format!("HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n{body}");
        let port = serve(resp).await;
        let c = client(&[&format!("127.0.0.1:{port}")]);
        assert!(matches!(c.fetch(&format!("http://127.0.0.1:{port}/"), 1000).await, Err(SecurityError::ResponseTooLarge { .. })));
    }

    #[tokio::test]
    async fn a_slow_link_check_can_be_given_more_time() {
        // A server that answers after 400 ms. The client's own limit is far longer, so only the per-request limit matters.
        let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = l.local_addr().unwrap().port();
        tokio::spawn(async move {
            loop {
                let Ok((mut s, _)) = l.accept().await else { break };
                tokio::spawn(async move {
                    let mut buf = [0u8; 2048];
                    let _ = s.read(&mut buf).await;
                    tokio::time::sleep(Duration::from_millis(400)).await;
                    let _ = s.write_all(b"HTTP/1.1 206 Partial Content\r\nContent-Length: 1\r\nConnection: close\r\n\r\nx").await;
                });
            }
        });
        let c = client(&[&format!("127.0.0.1:{port}")]);
        let url = format!("http://127.0.0.1:{port}/slow");
        let short = c.resolve_playback_url_within(&url, &[], Some(Duration::from_millis(100))).await;
        assert!(matches!(short, Err(SecurityError::Timeout { .. })), "{short:?}");
        assert!(c.resolve_playback_url_within(&url, &[], Some(Duration::from_secs(5))).await.is_ok());
        assert!(c.resolve_playback_url(&url, &[]).await.is_ok(), "the default still works");
    }

    #[tokio::test]
    async fn the_time_allowed_covers_the_whole_redirect_chain() {
        // Two hops that each take 300 ms. 500 ms in total is not enough for both, even though each hop alone fits.
        async fn slow(delay_ms: u64, response: String) -> u16 {
            let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let port = l.local_addr().unwrap().port();
            tokio::spawn(async move {
                loop {
                    let Ok((mut s, _)) = l.accept().await else { break };
                    let r = response.clone();
                    tokio::spawn(async move {
                        let mut buf = [0u8; 2048];
                        let _ = s.read(&mut buf).await;
                        tokio::time::sleep(Duration::from_millis(delay_ms)).await;
                        let _ = s.write_all(r.as_bytes()).await;
                    });
                }
            });
            port
        }
        let last = slow(300, "HTTP/1.1 206 Partial Content\r\nContent-Length: 1\r\nConnection: close\r\n\r\nx".into()).await;
        let first = slow(300, redirect(&format!("http://127.0.0.1:{last}/video.mp4"))).await;
        let c = client(&[&format!("127.0.0.1:{first}"), &format!("127.0.0.1:{last}")]);
        let url = format!("http://127.0.0.1:{first}/play");
        let tight = c.resolve_playback_url_within(&url, &[], Some(Duration::from_millis(500))).await;
        assert!(matches!(tight, Err(SecurityError::Timeout { .. })), "{tight:?}");
        assert!(c.resolve_playback_url_within(&url, &[], Some(Duration::from_secs(5))).await.is_ok());
    }

    #[tokio::test]
    async fn playback_url_resolution_returns_final_hop() {
        let target = serve("HTTP/1.1 206 Partial Content\r\nContent-Length: 1\r\nConnection: close\r\n\r\nx".into()).await;
        let port = serve(redirect(&format!("http://127.0.0.1:{target}/video.mp4?sig=1"))).await;
        let c = client(&[&format!("127.0.0.1:{port}"), &format!("127.0.0.1:{target}")]);
        let u = c.resolve_playback_url(&format!("http://127.0.0.1:{port}/play"), &[]).await.unwrap();
        assert_eq!(u.as_str(), format!("http://127.0.0.1:{target}/video.mp4?sig=1"));
    }

    #[tokio::test]
    async fn a_redirect_to_another_origin_drops_origin_too() {
        let body = "HTTP/1.1 206 Partial Content\r\nContent-Length: 1\r\nConnection: close\r\n\r\nx";
        let (target, seen) = capture(body.to_string()).await;
        let first = serve(redirect(&format!("http://localhost:{target}/video.mp4"))).await;
        let c = client(&[&format!("127.0.0.1:{first}"), &format!("localhost:{target}")]);
        let headers = [("origin".to_owned(), "http://127.0.0.1".to_owned()), ("referer".to_owned(), "http://127.0.0.1/".to_owned())];
        let r = c.resolve_playback(&format!("http://127.0.0.1:{first}/play"), &headers, None).await.unwrap();
        let head = seen.lock().unwrap().first().cloned().unwrap_or_default().to_ascii_lowercase();
        assert!(!head.contains("origin:"), "origin went to the other origin: {head}");
        assert!(head.contains("referer"), "{head}");
        assert_eq!(r.headers.iter().map(|(k, _)| k.as_str()).collect::<Vec<_>>(), vec!["referer"]);
    }

    #[tokio::test]
    async fn resolve_playback_rejects_headers_the_allowlist_refuses() {
        let port = serve(ok("{}")).await;
        let c = client(&[&format!("127.0.0.1:{port}")]);
        let url = format!("http://127.0.0.1:{port}/play");
        for bad in [("host", "evil"), ("x-forwarded-for", "1.2.3.4"), ("user-agent", "a\u{7f}b")] {
            let headers = [(bad.0.to_owned(), bad.1.to_owned())];
            assert!(matches!(c.resolve_playback(&url, &headers, None).await, Err(SecurityError::InvalidHeader(_))), "{bad:?}");
        }
    }

    #[tokio::test]
    async fn multiple_choices_is_an_error_not_a_redirect() {
        let port = serve("HTTP/1.1 300 Multiple Choices\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_string()).await;
        let c = client(&[&format!("127.0.0.1:{port}")]);
        let r = c.fetch(&format!("http://127.0.0.1:{port}/x"), 1024).await;
        assert!(matches!(r, Err(SecurityError::HttpStatus { status: 300, .. })), "{r:?}");
    }

    #[test]
    fn tracker_port_zero_is_rejected() {
        assert_eq!(tracker_address("udp://tracker.example.com:6969/announce"), Some(("tracker.example.com".into(), 6969)));
        assert_eq!(tracker_address("udp://tracker.example.com:0/announce"), None);
        assert_eq!(tracker_address("http://tracker.example.com:0/announce"), None);
    }
}
