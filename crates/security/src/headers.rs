use crate::SecurityError;

/// Request headers a provider may ask the player to send. Anything else
/// (Host, Content-Length, proxy headers, …) is dropped.
pub const ALLOWED_PLAYBACK_HEADERS: &[&str] = &["user-agent", "referer", "origin", "cookie", "authorization", "accept-language"];

const MAX_HEADER_VALUE: usize = 2_048;

/// Returns the canonical (lowercase) name if the header is acceptable.
pub fn validate_header(name: &str, value: &str) -> Result<(String, String), SecurityError> {
    let lname = name.trim().to_ascii_lowercase();
    if !ALLOWED_PLAYBACK_HEADERS.contains(&lname.as_str()) {
        return Err(SecurityError::InvalidHeader(format!("'{}' is not an allowed playback header", crate_clip(name))));
    }
    if value.len() > MAX_HEADER_VALUE {
        return Err(SecurityError::InvalidHeader(format!("value for '{lname}' is too long")));
    }
    // CR/LF would let a provider inject extra headers (or a request body)
    // into the player's request. (The mpv adapter appends each header as one
    // list item, so commas inside a value are safe.)
    if value.bytes().any(|b| b == b'\r' || b == b'\n' || b == 0 || b == 0x7f || (b < 0x20 && b != b'\t')) {
        return Err(SecurityError::InvalidHeader(format!("value for '{lname}' contains control characters")));
    }
    Ok((lname, value.trim().to_owned()))
}

fn crate_clip(s: &str) -> String {
    s.chars().take(40).filter(|c| !c.is_control()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn header_rules() {
        assert_eq!(validate_header("User-Agent", "VLC/3").unwrap(), ("user-agent".into(), "VLC/3".into()));
        assert!(validate_header("Host", "x").is_err());
        assert!(validate_header("X-Forwarded-For", "1.2.3.4").is_err());
        assert!(validate_header("Referer", "a\r\nHost: evil").is_err());
        assert!(validate_header("Cookie", &"a".repeat(3000)).is_err());
        assert!(validate_header("User-Agent", "a\u{7f}b").is_err(), "DEL is not a valid header byte");
    }
}
