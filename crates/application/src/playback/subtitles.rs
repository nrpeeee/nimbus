//! Subtitles from add-ons, fetched while the video is already playing.

use super::*;
use futures::StreamExt;
use nimbus_playback::SubtitleFile;
use std::path::Path;
use std::sync::atomic::AtomicBool;

const MAX_SUBTITLE_BYTES: usize = 5 * 1024 * 1024;
/// How long one subtitle may take. Nothing waits for it but the subtitles after it.
const FETCH_TIMEOUT: Duration = Duration::from_secs(20);
const FETCHES_AT_ONCE: usize = 4;
const DIR: &str = "addon-subtitles";

/// The subtitles being fetched for what is playing. Dropping it calls that off.
pub(crate) struct SubtitleLoad {
    task: tokio::task::AbortHandle,
    /// The user picked a subtitle (or none) themselves, so one that arrives later must not replace their choice.
    user_chose: Arc<AtomicBool>,
}

impl Drop for SubtitleLoad {
    fn drop(&mut self) {
        self.task.abort();
    }
}

impl AppCore {
    /// Fetch `list` and hand each file to the player as it arrives, best language first. Nimbus fetches them itself, under
    /// the network policy and without the video's headers: those can hold a login that is no business of a subtitle host.
    pub(super) fn load_subtitles(&self, session: u64, mut list: Vec<ExternalSubtitle>, preferred: &[String]) {
        if list.is_empty() {
            return;
        }
        let rank = |s: &ExternalSubtitle| preferred.iter().position(|p| p.eq_ignore_ascii_case(&s.lang));
        list.sort_by_key(|s| rank(s).unwrap_or(usize::MAX));
        let list: Vec<(usize, bool, ExternalSubtitle)> = list.into_iter().enumerate().map(|(i, s)| (i, rank(&s).is_some(), s)).collect();

        let user_chose = Arc::new(AtomicBool::new(false));
        let (http, player, chose) = (self.http.clone(), self.player.clone(), user_chose.clone());
        let root = self.data_dir.join(DIR);
        let task = tokio::spawn(async move {
            let dir = root.join(session.to_string());
            let d = dir.clone();
            let ready = tokio::task::spawn_blocking(move || {
                let _ = std::fs::remove_dir_all(&root); // what earlier titles left behind
                std::fs::create_dir_all(&d)
            });
            if !matches!(ready.await, Ok(Ok(()))) {
                tracing::warn!("no place to save subtitles");
                return;
            }
            let http = &http;
            let mut files = futures::stream::iter(list)
                .map(|(i, wanted, s)| async move {
                    let headers: Vec<(String, String)> = s.headers.iter().map(|h| (h.name.clone(), h.value.clone())).collect();
                    let fetched = tokio::time::timeout(FETCH_TIMEOUT, http.fetch_with_headers(&s.url, &headers, MAX_SUBTITLE_BYTES))
                        .await
                        .ok()?
                        .ok()?;
                    Some((format!("{i}.{}", extension(fetched.final_url.path())), fetched.bytes, wanted, s))
                })
                .buffered(FETCHES_AT_ONCE);
            // One that couldn't be had is left out: a missing subtitle is no reason to bother anyone.
            while let Some(file) = files.next().await {
                let Some((name, bytes, wanted, s)) = file else { continue };
                let (path, player) = (dir.join(name), player.clone());
                let select = wanted && !chose.load(Ordering::SeqCst);
                let added = tokio::task::spawn_blocking(move || {
                    std::fs::write(&path, bytes).map_err(|e| e.to_string())?;
                    let title = s.title.unwrap_or_else(|| s.lang.clone());
                    player.add_subtitle(SubtitleFile { path, lang: s.lang, title, select, session }).map_err(|e| e.to_string())
                });
                if let Ok(Err(e)) = added.await {
                    tracing::warn!("subtitle not added: {e}");
                }
            }
        });
        *self.subtitle_load.lock() = Some(SubtitleLoad { task: task.abort_handle(), user_chose });
    }

    /// Whatever is still being fetched is no longer wanted.
    pub(super) fn cancel_subtitles(&self) {
        *self.subtitle_load.lock() = None;
    }

    pub(super) fn note_subtitle_choice(&self) {
        if let Some(load) = self.subtitle_load.lock().as_ref() {
            load.user_chose.store(true, Ordering::SeqCst);
        }
    }

    pub(crate) fn clear_addon_subtitles(&self) {
        let _ = std::fs::remove_dir_all(self.data_dir.join(DIR));
    }
}

/// Players recognize most formats by content; the ending helps with the rest. What most subtitle add-ons serve is SubRip.
fn extension(url_path: &str) -> &'static str {
    let ext = Path::new(url_path).extension().and_then(|e| e.to_str()).unwrap_or_default();
    ["ass", "ssa", "vtt", "sub", "ttml"].into_iter().find(|known| ext.eq_ignore_ascii_case(known)).unwrap_or("srt")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_saved_subtitle_only_gets_an_ending_from_the_list() {
        assert_eq!(extension("/subs/en.VTT"), "vtt");
        assert_eq!(extension("/download/12345"), "srt");
        assert_eq!(extension("/x/../a.exe"), "srt");
    }
}
