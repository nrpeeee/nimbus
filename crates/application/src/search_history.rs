//! What was searched for lately, newest first, so it can be searched again with one press. It belongs to the profile (a
//! profile with a PIN keeps it behind it) and stays on this device: it is never synced and never in a report.

use crate::{AppCore, AppResult};

const KEY: &str = "ui.searches";
const MAX_SEARCHES: usize = 12;
const MAX_CHARS: usize = 100;

/// A search as it is remembered: one line, single spaces, not absurdly long. `None` if nothing is left of it.
fn tidy(query: &str) -> Option<String> {
    let words: Vec<&str> = query.split_whitespace().collect();
    let line: String = words.join(" ").chars().filter(|c| !c.is_control()).take(MAX_CHARS).collect();
    (!line.is_empty()).then_some(line)
}

fn same(a: &str, b: &str) -> bool {
    a.to_lowercase() == b.to_lowercase()
}

impl AppCore {
    pub async fn search_history(&self) -> AppResult<Vec<String>> {
        Ok(self.pdb(|s| s.get_pref::<Vec<String>>(KEY)).await?.unwrap_or_default())
    }

    /// Put a search at the top of the list. One that is there already moves up instead of being listed twice.
    pub async fn search_history_add(&self, query: &str) -> AppResult<Vec<String>> {
        let Some(query) = tidy(query) else { return self.search_history().await };
        self.pdb(move |s| {
            let mut list = s.get_pref::<Vec<String>>(KEY)?.unwrap_or_default();
            list.retain(|q| !same(q, &query));
            list.insert(0, query);
            list.truncate(MAX_SEARCHES);
            s.set_pref(KEY, &list, false)?;
            Ok(list)
        })
        .await
    }

    /// Forget one search, or with `None` all of them.
    pub async fn search_history_remove(&self, query: Option<String>) -> AppResult<Vec<String>> {
        self.pdb(move |s| {
            let mut list = s.get_pref::<Vec<String>>(KEY)?.unwrap_or_default();
            list.retain(|q| query.as_ref().is_some_and(|gone| !same(q, gone)));
            s.set_pref(KEY, &list, false)?;
            Ok(list)
        })
        .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn searches_are_kept_newest_first_without_repeats() {
        let core = crate::profiles::tests::core().await;
        let outbox = core.status().await.unwrap().outbox_pending;
        for q in ["  the   long static ", "garden", "", "   ", "The Long Static"] {
            core.search_history_add(q).await.unwrap();
        }
        assert_eq!(core.search_history().await.unwrap(), ["The Long Static", "garden"]);
        for i in 0..30 {
            core.search_history_add(&format!("film {i}")).await.unwrap();
        }
        let list = core.search_history().await.unwrap();
        assert_eq!((list.len(), list[0].as_str()), (MAX_SEARCHES, "film 29"));
        assert_eq!(core.status().await.unwrap().outbox_pending, outbox, "not synced");

        assert!(!core.search_history_remove(Some("FILM 29".into())).await.unwrap().contains(&"film 29".to_owned()));
        assert!(core.search_history_remove(None).await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn another_profile_does_not_see_them() {
        let core = crate::profiles::tests::core().await;
        core.search_history_add("surprise party ideas").await.unwrap();
        let kid = core.create_profile("Kid", None, None).await.unwrap();
        core.select_profile(&kid.id, None).await.unwrap();
        assert!(core.search_history().await.unwrap().is_empty());
    }
}
