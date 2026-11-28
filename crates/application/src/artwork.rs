//! Artwork (posters, backdrops, logos) fetched on the UI's behalf, so it goes through the same network policy as
//! every other add-on-supplied URL instead of the web view fetching whatever an add-on points it at.

use crate::{AppCore, AppError, AppResult, ErrorCode};

/// Larger than any poster or backdrop; smaller than something an add-on could use to burn memory.
const MAX_ARTWORK_BYTES: usize = 8 * 1024 * 1024;

/// An image the UI may show.
pub struct Artwork {
    pub content_type: String,
    pub bytes: Vec<u8>,
}

impl AppCore {
    /// Fetch an artwork URL under the network policy: private, loopback and metadata addresses are refused unless the
    /// user approved that host, every redirect hop and DNS answer is checked, and only image responses are returned.
    pub async fn fetch_artwork(&self, url: &str) -> AppResult<Artwork> {
        let fetched = self.http.fetch(url, MAX_ARTWORK_BYTES).await?;
        let content_type = fetched.content_type.unwrap_or_default().split(';').next().unwrap_or("").trim().to_ascii_lowercase();
        if !content_type.starts_with("image/") {
            return Err(AppError::new(ErrorCode::Provider, "That address didn't return an image"));
        }
        if fetched.bytes.is_empty() {
            return Err(AppError::new(ErrorCode::Provider, "That address returned an empty image"));
        }
        Ok(Artwork { content_type, bytes: fetched.bytes })
    }
}
