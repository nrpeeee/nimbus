//! Request parsing and range handling for the loopback server. Nothing here
//! touches the network, so it is tested on its own.

/// Largest request head we read before giving up.
pub const MAX_HEAD: usize = 16 * 1024;

#[derive(Debug, PartialEq, Eq)]
pub struct Request {
    pub method: String,
    pub path: String,
    pub host: Option<String>,
    pub range: Option<String>,
    /// Sent by browsers (cross-site requests); a media player never sends these.
    pub browser_headers: bool,
}

/// Parse the request line and headers (everything before the blank line).
pub fn parse_request(head: &str) -> Option<Request> {
    let mut lines = head.split("\r\n");
    let mut first = lines.next()?.split(' ');
    let method = first.next()?.to_owned();
    let path = first.next()?.to_owned();
    let version = first.next()?;
    if !matches!(version, "HTTP/1.1" | "HTTP/1.0") || first.next().is_some() {
        return None;
    }
    let (mut host, mut range, mut browser_headers) = (None, None, false);
    for line in lines {
        if line.is_empty() {
            break;
        }
        let (k, v) = line.split_once(':')?;
        let v = v.trim();
        match k.to_ascii_lowercase().as_str() {
            "host" => host = Some(v.to_owned()),
            "range" => range = Some(v.to_owned()),
            "origin" | "sec-fetch-site" | "sec-fetch-mode" => browser_headers = true,
            _ => {}
        }
    }
    Some(Request { method, path, host, range, browser_headers })
}

/// Only our own loopback address, which also blocks DNS-rebinding from a web page.
pub fn host_ok(host: Option<&str>, port: u16) -> bool {
    host.is_some_and(|h| h.eq_ignore_ascii_case(&format!("127.0.0.1:{port}")) || h.eq_ignore_ascii_case(&format!("localhost:{port}")))
}

/// Normalize a BitTorrent v1 info hash (40 hex digits or 32 RFC 4648 base32 chars) to 40 lowercase hex digits, so the
/// same torrent written either way compares equal.
pub fn normalize_info_hash(s: &str) -> Option<String> {
    match s.len() {
        40 if s.bytes().all(|b| b.is_ascii_hexdigit()) => Some(s.to_ascii_lowercase()),
        32 => {
            let (mut bits, mut n) = (0u64, 0u32);
            let mut out = String::with_capacity(40);
            for b in s.bytes() {
                let v = match b {
                    b'A'..=b'Z' => b - b'A',
                    b'a'..=b'z' => b - b'a',
                    b'2'..=b'7' => b - b'2' + 26,
                    _ => return None,
                };
                bits = (bits << 5) | u64::from(v);
                n += 5;
                if n >= 8 {
                    n -= 8;
                    out.push_str(&format!("{:02x}", (bits >> n) & 0xff));
                }
            }
            Some(out)
        }
        _ => None,
    }
}

/// A BitTorrent v1 info hash as a magnet link writes it: 40 hex digits or 32 base32 characters. Checked here too, not
/// only where add-ons are read, because it goes straight into a magnet URI, where anything else (`&tr=…`, `&x.pe=…`)
/// would add trackers or peers of the sender's choosing.
pub fn is_info_hash(s: &str) -> bool {
    normalize_info_hash(s).is_some()
}

/// The secret in `/t/<token>/<file name>`.
pub fn route_token(path: &str) -> Option<&str> {
    // A player may add a query string to the URL it was given.
    let path_only = path.split(['?', '#']).next()?;
    let rest = path_only.strip_prefix("/t/")?;
    let token = rest.split('/').next()?;
    (token.len() == 32 && token.bytes().all(|b| b.is_ascii_hexdigit())).then_some(token)
}

#[derive(Debug, PartialEq, Eq)]
pub struct BadRange;

/// What to send: `(first byte, last byte inclusive, answered with 206)`.
/// Multiple ranges aren't supported; players ask for one at a time.
pub fn resolve_range(header: Option<&str>, total: u64) -> Result<(u64, u64, bool), BadRange> {
    if total == 0 {
        return Err(BadRange);
    }
    let Some(h) = header else { return Ok((0, total - 1, false)) };
    // The unit is case-insensitive.
    let spec = h.get(..6).filter(|p| p.eq_ignore_ascii_case("bytes=")).map(|_| &h[6..]).ok_or(BadRange)?;
    if spec.contains(',') {
        return Err(BadRange);
    }
    let (a, b) = spec.split_once('-').ok_or(BadRange)?;
    // `str::parse` would accept a leading `+`; a range is digits only.
    let is_digits = |s: &str| !s.is_empty() && s.bytes().all(|c| c.is_ascii_digit());
    let (start, end) = if a.is_empty() {
        if !is_digits(b) {
            return Err(BadRange);
        }
        let n: u64 = b.parse().map_err(|_| BadRange)?;
        if n == 0 {
            return Err(BadRange);
        }
        (total.saturating_sub(n), total - 1)
    } else {
        if !is_digits(a) || (!b.is_empty() && !is_digits(b)) {
            return Err(BadRange);
        }
        let start: u64 = a.parse().map_err(|_| BadRange)?;
        let end = if b.is_empty() { total - 1 } else { b.parse::<u64>().map_err(|_| BadRange)?.min(total - 1) };
        (start, end)
    };
    if start > end || start >= total {
        return Err(BadRange);
    }
    Ok((start, end, true))
}

pub fn mime_for(name: &str) -> &'static str {
    match name.rsplit('.').next().map(str::to_ascii_lowercase).as_deref() {
        Some("mkv") => "video/x-matroska",
        Some("mp4" | "m4v") => "video/mp4",
        Some("webm") => "video/webm",
        Some("avi") => "video/x-msvideo",
        Some("mov") => "video/quicktime",
        Some("ts" | "m2ts") => "video/mp2t",
        Some("mpg" | "mpeg") => "video/mpeg",
        Some("wmv") => "video/x-ms-wmv",
        _ => "application/octet-stream",
    }
}

pub const VIDEO_EXTENSIONS: &[&str] = &["mkv", "mp4", "m4v", "webm", "avi", "mov", "ts", "m2ts", "mpg", "mpeg", "wmv"];

pub fn is_video(name: &str) -> bool {
    name.rsplit('.').next().map(str::to_ascii_lowercase).is_some_and(|e| VIDEO_EXTENSIONS.contains(&e.as_str()))
}

/// The main video of a torrent: the biggest video file, or the biggest file if none looks like video.
pub fn pick_main_file(files: &[(u64, String)]) -> Option<usize> {
    let biggest = |only_video: bool| {
        files
            .iter()
            .enumerate()
            .filter(|(_, (len, n))| *len > 0 && (!only_video || is_video(n)))
            .max_by_key(|(_, (len, _))| *len)
            .map(|(i, _)| i)
    };
    biggest(true).or_else(|| biggest(false))
}

/// A file name that is safe in a URL path.
pub fn safe_name(path: &str) -> String {
    let leaf = path.rsplit(['/', '\\']).next().unwrap_or("video");
    let cleaned: String = leaf.chars().map(|c| if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_') { c } else { '_' }).collect();
    if cleaned.is_empty() { "video".into() } else { cleaned.chars().take(80).collect() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_a_range_request() {
        let r =
            parse_request("GET /t/abc/file.mkv HTTP/1.1\r\nHost: 127.0.0.1:5000\r\nRange: bytes=100-\r\nUser-Agent: mpv\r\n\r\n").unwrap();
        assert_eq!(r.method, "GET");
        assert_eq!(r.range.as_deref(), Some("bytes=100-"));
        assert!(host_ok(r.host.as_deref(), 5000));
        assert!(!host_ok(r.host.as_deref(), 5001));
        assert!(!r.browser_headers);
    }

    #[test]
    fn browser_requests_and_rebinding_are_refused() {
        let r = parse_request("GET / HTTP/1.1\r\nHost: evil.example:5000\r\nOrigin: http://evil.example\r\n\r\n").unwrap();
        assert!(r.browser_headers);
        assert!(!host_ok(r.host.as_deref(), 5000));
        assert!(!host_ok(None, 5000));
        assert!(parse_request("NOT HTTP").is_none());
    }

    #[test]
    fn info_hashes() {
        assert!(is_info_hash("0123456789abcdef0123456789ABCDEF01234567"), "hex");
        assert!(is_info_hash("ABCDEFGHIJKLMNOPQRSTUVWXYZ234567"), "base32");
        for bad in [
            "",
            "0123456789abcdef0123456789abcdef0123456",                  // 39
            "0123456789abcdef0123456789abcdef01234567&tr=udp://x:1",    // injection
            "0123456789abcdef0123456789abcdef0123456g",                 // not hex
            "ABCDEFGHIJKLMNOPQRSTUVWXYZ234561",                         // 1 isn't base32
            "0123456789abcdef0123456789abcdef0123456789abcdef01234567", // v2 (not supported)
        ] {
            assert!(!is_info_hash(bad), "{bad:?}");
        }
    }

    #[test]
    fn token_must_be_32_hex() {
        let t = "0123456789abcdef0123456789abcdef";
        assert_eq!(route_token(&format!("/t/{t}/movie.mkv")), Some(t));
        assert_eq!(route_token("/t/short/movie.mkv"), None);
        assert_eq!(route_token("/other"), None);
    }

    #[test]
    fn ranges() {
        assert_eq!(resolve_range(None, 1000), Ok((0, 999, false)));
        assert_eq!(resolve_range(Some("bytes=0-99"), 1000), Ok((0, 99, true)));
        assert_eq!(resolve_range(Some("bytes=900-"), 1000), Ok((900, 999, true)));
        assert_eq!(resolve_range(Some("bytes=-100"), 1000), Ok((900, 999, true)));
        assert_eq!(resolve_range(Some("bytes=500-5000"), 1000), Ok((500, 999, true)));
        assert_eq!(resolve_range(Some("bytes=1000-"), 1000), Err(BadRange));
        assert_eq!(resolve_range(Some("bytes=5-2"), 1000), Err(BadRange));
        assert_eq!(resolve_range(Some("bytes=0-1,5-9"), 1000), Err(BadRange));
        assert_eq!(resolve_range(Some("items=0-1"), 1000), Err(BadRange));
        assert_eq!(resolve_range(Some("bytes=0-"), 0), Err(BadRange));
    }

    #[test]
    fn stricter_request_syntax() {
        assert!(parse_request("GET / HTTP/1.1 extra\r\nHost: x\r\n\r\n").is_none());
        assert!(parse_request("GET / HTTP/1.9\r\nHost: x\r\n\r\n").is_none());
        assert!(parse_request("GET / HTTP/1.0\r\nHost: x\r\n\r\n").is_some());
        assert!(host_ok(Some("Localhost:5000"), 5000));
        assert!(host_ok(Some("127.0.0.1:5000"), 5000));
        assert!(!host_ok(Some("localhost:5000.evil.example"), 5000));
        let t = "0123456789abcdef0123456789abcdef";
        assert_eq!(route_token(&format!("/t/{t}/movie.mkv?x=1")), Some(t));
        assert_eq!(route_token(&format!("/t/{t}?x=1")), Some(t));
        assert_eq!(resolve_range(Some("Bytes=0-9"), 1000), Ok((0, 9, true)));
        for bad in ["bytes=+5-9", "bytes=5-+9", "bytes=-+5", "bytes=-", "bytes=a-b", "bytes= 5-9"] {
            assert_eq!(resolve_range(Some(bad), 1000), Err(BadRange), "{bad}");
        }
    }

    #[test]
    fn hex_and_base32_hashes_compare_equal() {
        // The all-zero hash in both spellings, and a mixed one.
        assert_eq!(normalize_info_hash("AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA").as_deref(), Some("0".repeat(40).as_str()));
        assert_eq!(normalize_info_hash("77777777777777777777777777777777").as_deref(), Some("f".repeat(40).as_str()));
        assert_eq!(normalize_info_hash("ABCDEFGHIJKLMNOPQRSTUVWXYZ234567"), normalize_info_hash("abcdefghijklmnopqrstuvwxyz234567"));
        assert_eq!(normalize_info_hash("0123456789ABCDEF0123456789ABCDEF01234567").unwrap(), "0123456789abcdef0123456789abcdef01234567");
        assert_eq!(normalize_info_hash("ABCDEFGHIJKLMNOPQRSTUVWXYZ234561"), None);
    }

    #[test]
    fn picks_the_main_video() {
        let files = vec![
            (10, "readme.txt".to_owned()),
            (900, "Movie.mkv".to_owned()),
            (5000, "extras.zip".to_owned()),
            (700, "Sample.mp4".to_owned()),
        ];
        assert_eq!(pick_main_file(&files), Some(1));
        let no_video = vec![(3, "a.bin".to_owned()), (9, "b.bin".to_owned())];
        assert_eq!(pick_main_file(&no_video), Some(1));
        assert_eq!(pick_main_file(&[]), None);
        // Empty files can't be played.
        assert_eq!(pick_main_file(&[(0, "a.mkv".into()), (5, "b.mkv".into())]), Some(1));
        assert_eq!(pick_main_file(&[(0, "a.mkv".into())]), None);
    }

    #[test]
    fn names_are_url_safe() {
        assert_eq!(safe_name("Show/Season 1/E01 [1080p].mkv"), "E01__1080p_.mkv");
        assert_eq!(safe_name(""), "video");
        assert_eq!(mime_for("a.MKV"), "video/x-matroska");
    }
}
