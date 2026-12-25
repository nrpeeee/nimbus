//! First-class per-profile collections and 1..=5 star ratings.
//!
//! Each profile keeps its own `collections`, `collection_items`, and `ratings`
//! tables in its SQLite database, synced with tombstones and LWW `Stamp`
//! merging when connected to a sync server supporting `FEATURE_COLLECTIONS`.

use crate::{AppCore, AppError, AppEvent, AppResult};
use nimbus_domain::{MediaId, MediaSummary, MediaType};
use serde::Serialize;

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CollectionView {
    pub id: String,
    pub name: String,
    pub items: Vec<MediaSummary>,
    pub updated_at: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RatingView {
    pub media: MediaSummary,
    pub stars: u8,
    pub updated_at: String,
}

fn sanitize_summary(mut s: MediaSummary) -> MediaSummary {
    s.description = None;
    s
}

fn clean_collection_name(raw: &str) -> AppResult<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(AppError::invalid("Collection name must not be empty"));
    }
    if trimmed.chars().count() > nimbus_sync_protocol::MAX_COLLECTION_NAME || trimmed.chars().any(char::is_control) {
        return Err(AppError::invalid("Collection name must be 1 to 80 characters"));
    }
    Ok(trimmed.to_owned())
}

fn new_collection_id() -> String {
    format!("c{}", uuid::Uuid::new_v4().simple())
}

impl AppCore {
    async fn resolve_summary(&self, media_type: MediaType, id: &MediaId, supplied: Option<MediaSummary>) -> AppResult<MediaSummary> {
        if let Some(s) = supplied {
            if s.id != *id {
                return Err(AppError::invalid("summary id does not match media id"));
            }
            return Ok(sanitize_summary(s));
        }
        let mid = id.clone();
        if let Some(cached) = self.pdb(move |s| s.get_media(&mid)).await? {
            return Ok(sanitize_summary(cached));
        }
        if let Some(d) = self.details.lock().get(id).cloned() {
            return Ok(sanitize_summary(d.summary()));
        }
        Ok(MediaSummary {
            id: id.clone(),
            media_type,
            name: id.to_string(),
            poster: None,
            poster_shape: Default::default(),
            release_info: None,
            rating: None,
            genres: vec![],
            description: None,
            provider_id: String::new(),
            alternate_ids: vec![],
        })
    }

    pub async fn collections_list(&self) -> AppResult<Vec<CollectionView>> {
        let rows = self.pdb(|s| s.collections()).await?;
        Ok(rows
            .into_iter()
            .map(|r| CollectionView { id: r.id, name: r.name, items: r.items, updated_at: r.updated_at })
            .collect())
    }

    pub async fn collection_create(&self, name: &str) -> AppResult<CollectionView> {
        let clean = clean_collection_name(name)?;
        let id = new_collection_id();
        let row = self.pdb(move |s| s.create_collection(&id, &clean)).await?;
        self.sync_poke();
        self.emit(AppEvent::LibraryChanged);
        Ok(CollectionView { id: row.id, name: row.name, items: row.items, updated_at: row.updated_at })
    }

    pub async fn collection_delete(&self, id: &str) -> AppResult<bool> {
        if !nimbus_sync_protocol::valid_collection_id(id) {
            return Err(AppError::invalid("Invalid collection id"));
        }
        let cid = id.to_owned();
        let deleted = self.pdb(move |s| s.delete_collection(&cid)).await?;
        if deleted {
            self.sync_poke();
            self.emit(AppEvent::LibraryChanged);
        }
        Ok(deleted)
    }

    /// Toggle membership of a title in a collection. Returns `true` if now included, `false` if removed.
    pub async fn collection_toggle_item(
        &self,
        collection_id: &str,
        media_type: MediaType,
        id: &MediaId,
        summary: Option<MediaSummary>,
    ) -> AppResult<bool> {
        if !nimbus_sync_protocol::valid_collection_id(collection_id) {
            return Err(AppError::invalid("Invalid collection id"));
        }
        let summary = self.resolve_summary(media_type, id, summary).await?;
        let cid = collection_id.to_owned();
        let present = self.pdb(move |s| s.toggle_collection_item(&cid, &summary)).await?;
        self.sync_poke();
        self.emit(AppEvent::LibraryChanged);
        Ok(present)
    }

    pub async fn ratings_list(&self) -> AppResult<Vec<RatingView>> {
        let rows = self.pdb(|s| s.ratings()).await?;
        Ok(rows
            .into_iter()
            .map(|r| RatingView { media: r.media, stars: r.stars, updated_at: r.updated_at })
            .collect())
    }

    pub async fn rating_set(
        &self,
        media_type: MediaType,
        id: &MediaId,
        stars: Option<u8>,
        summary: Option<MediaSummary>,
    ) -> AppResult<()> {
        if let Some(st) = stars
            && !(1..=5).contains(&st)
        {
            return Err(AppError::invalid("Star rating must be between 1 and 5"));
        }
        let summary = self.resolve_summary(media_type, id, summary).await?;
        self.pdb(move |s| s.set_rating(&summary, stars)).await?;
        self.sync_poke();
        self.emit(AppEvent::LibraryChanged);
        Ok(())
    }
}
