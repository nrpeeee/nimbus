//! Hard limits applied to anything that came from outside the process.

pub const MAX_NAMESPACE_LEN: usize = 32;
pub const MAX_ID_LEN: usize = 256;
pub const MAX_NAME_LEN: usize = 300;
pub const MAX_DESCRIPTION_LEN: usize = 4_000;
pub const MAX_URL_LEN: usize = 4_096;
pub const MAX_GENRES: usize = 16;
pub const MAX_CAST: usize = 30;
pub const MAX_CATALOG_ITEMS: usize = 200;
pub const MAX_VIDEOS: usize = 5_000;
pub const MAX_STREAMS_PER_PROVIDER: usize = 300;
pub const MAX_SUBTITLES: usize = 200;
pub const MAX_HEADERS: usize = 8;

/// Truncate to at most `max` bytes on a char boundary.
pub fn clip(s: &str, max: usize) -> String {
    if s.len() <= max {
        return s.to_owned();
    }
    let mut end = max;
    while !s.is_char_boundary(end) {
        end -= 1;
    }
    s[..end].to_owned()
}

/// Trim, drop control characters (keeping newlines), and clip.
pub fn clean_text(s: &str, max: usize) -> String {
    let cleaned: String = s.trim().chars().filter(|c| !c.is_control() || *c == '\n').collect();
    clip(&cleaned, max)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn clip_respects_char_boundaries() {
        assert_eq!(clip("héllo", 2), "h");
        assert_eq!(clip("abc", 10), "abc");
        assert_eq!(clean_text("  a\u{0007}b\nc  ", 10), "ab\nc");
    }
}
