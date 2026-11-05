use crate::{IpClass, NetworkPolicy, SecurityError, SharedPolicy, redact_url};
use futures::StreamExt;
use reqwest::dns::{Addrs, Name, Resolve, Resolving};
use reqwest::header::{AUTHORIZATION, COOKIE, HeaderMap, HeaderName, HeaderValue, LOCATION, PROXY_AUTHORIZATION, RANGE, WWW_AUTHENTICATE};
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
    policy: SharedPolicy,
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
        let inner = reqwest::Client::builder()
            // Redirects are followed by hand so each hop is validated.
            .redirect(reqwest::redirect::Policy::none())
            // A proxy would resolve names itself and defeat the DNS check.
            .no_proxy()
            .dns_resolver(Arc::new(PolicyResolver { policy: policy.clone() }))
            .connect_timeout(connect)
            .timeout(total)
            .user_agent(concat!("nimbus-media/", env!("CARGO_PKG_VERSION")))
            .build()
            .expect("reqwest client builds with static configuration");
        Self { inner, policy }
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
        let (final_url, resp) = self.send_following(raw, HeaderMap::new(), None).await?;
        let content_type = resp.headers().get(reqwest::header::CONTENT_TYPE).and_then(|v| v.to_str().ok()).map(str::to_owned);
        let bytes = read_limited(resp, max_bytes, &final_url).await?;
        Ok(FetchedBytes { final_url, content_type, bytes })
    }

    pub async fn get_json<T: DeserializeOwned>(&self, raw: &str, max_bytes: usize) -> Result<(Url, T), SecurityError> {
        let f = self.fetch(raw, max_bytes).await?;
        let v = serde_json::from_slice(&f.bytes).map_err(|e| SecurityError::Decode(e.to_string()))?;
        Ok((f.final_url, v))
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
        let mut map = HeaderMap::new();
        for (k, v) in headers {
            let name = HeaderName::from_bytes(k.as_bytes()).map_err(|_| SecurityError::InvalidHeader(k.clone()))?;
            let value = HeaderValue::from_str(v).map_err(|_| SecurityError::InvalidHeader(k.clone()))?;
            map.insert(name, value);
        }
        map.insert(RANGE, HeaderValue::from_static("bytes=0-0"));
        let (url, resp) = self.send_following(raw, map, timeout).await?;
        drop(resp); // don't read the body
        Ok(url)
    }

    async fn send_following(
        &self,
        raw: &str,
        mut headers: HeaderMap,
        timeout: Option<Duration>,
    ) -> Result<(Url, reqwest::Response), SecurityError> {
        let policy = self.snapshot();
        let mut url = policy.check_url(raw)?;
        let began = std::time::Instant::now();
        for _ in 0..=MAX_REDIRECTS {
            tracing::debug!(url = %redact_url(url.as_str()), "GET");
            let mut request = self.inner.get(url.clone()).headers(headers.clone());
            if let Some(total) = timeout {
                // What is left of the whole budget, not a fresh allowance for every hop.
                let left = total.checked_sub(began.elapsed()).filter(|d| !d.is_zero());
                let Some(left) = left else { return Err(SecurityError::Timeout { url: redact_url(url.as_str()) }) };
                request = request.timeout(left);
            }
            let resp = request.send().await.map_err(|e| map_reqwest(e, &url))?;
            let status = resp.status();
            if status.is_redirection() && status != reqwest::StatusCode::NOT_MODIFIED {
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
                    for name in [AUTHORIZATION, COOKIE, PROXY_AUTHORIZATION, WWW_AUTHENTICATE] {
                        headers.remove(name);
                    }
                }
                url = next;
                continue;
            }
            if !status.is_success() {
                return Err(SecurityError::HttpStatus { status: status.as_u16(), url: redact_url(url.as_str()) });
            }
            return Ok((url, resp));
        }
        Err(SecurityError::TooManyRedirects)
    }
}

async fn read_limited(resp: reqwest::Response, max: usize, url: &Url) -> Result<Vec<u8>, SecurityError> {
    if resp.content_length().is_some_and(|n| n as usize > max) {
        return Err(SecurityError::ResponseTooLarge { limit: max });
    }
    let mut out = Vec::new();
    let mut stream = resp.bytes_stream();
    while let Some(chunk) = stream.next().await {
        let chunk = chunk.map_err(|e| map_reqwest(e, url))?;
        if out.len() + chunk.len() > max {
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
}
