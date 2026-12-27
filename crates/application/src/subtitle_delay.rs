//! Remembering the subtitle delay per language.
//!
//! Off by default (Settings → Subtitles). A delay that fixes one release is wrong for the next, so
//! this is a convenience for people whose subtitles from one source are reliably off by the same
//! amount, not something to assume. When it is on:
//! * adjusting the delay while a subtitle track is showing saves it for that track's language;
//! * when a track in a language becomes the one showing, that language's saved delay is applied
//!   (and back to 0 for a language with none, so one language's fix never leaks into another).
//!
//! Stored on this device only, under the `subtitle_delays` preference.

use crate::settings::iso1_for;
use crate::{AppCore, AppEvent};
use nimbus_local_store::Store;
use nimbus_playback::{Track, TrackKind};
use std::collections::BTreeMap;
use std::sync::atomic::Ordering;

const KEY: &str = "subtitle_delays";
const MAX_LANGUAGES: usize = 64;

/// One key per language however a track spells it: `eng`, `en` and `en-US` are all `en`; no tag is `und`.
pub(crate) fn language_key(lang: &str) -> String {
    let l = lang.trim().to_ascii_lowercase();
    if l.is_empty() || l == "und" {
        return "und".into();
    }
    if let Some(iso) = iso1_for(&l) {
        return iso.to_owned();
    }
    let base: String = l.split(['-', '_']).next().unwrap_or(&l).chars().take(3).collect();
    if base.is_empty() { "und".into() } else { base }
}

fn showing_language(tracks: &[Track]) -> Option<String> {
    tracks.iter().find(|t| t.kind == TrackKind::Subtitle && t.selected).map(|t| language_key(t.lang.as_deref().unwrap_or("")))
}

impl AppCore {
    fn load_delays(&self) -> BTreeMap<String, i64> {
        self.store.lock().get_pref::<BTreeMap<String, i64>>(KEY).ok().flatten().unwrap_or_default()
    }

    /// A new playback starts with no language chosen (and the player starts at no delay).
    pub(crate) fn forget_subtitle_language(&self) {
        {
            let mut l = self.sub_delay_lang.lock();
            *l = None;
        }
    }

    /// The tracks changed: if a different language's subtitles are showing now, apply that language's delay.
    pub(crate) fn on_tracks_for_delay(&self, tracks: &[Track]) {
        if !self.remember_sub_delay.load(Ordering::Relaxed) {
            return;
        }
        let Some(lang) = showing_language(tracks) else {
            // Subtitles are off: no language owns the delay now, so a nudge isn't saved for the one shown before, and
            // showing that language again applies its saved delay afresh.
            self.forget_subtitle_language();
            return;
        };
        {
            let mut current = self.sub_delay_lang.lock();
            if current.as_deref() == Some(lang.as_str()) {
                return;
            }
            *current = Some(lang.clone());
        }
        let wanted = self.load_delays().get(&lang).copied().unwrap_or(0);
        if self.player.snapshot().subtitle_delay_ms != wanted {
            let _ = self.player.set_subtitle_delay(wanted);
            // Say so when a remembered delay comes back, so it isn't a mystery why subtitles are shifted.
            if wanted != 0 {
                let language = if lang == "und" { "these subtitles".to_owned() } else { format!("{lang} subtitles") };
                self.emit(AppEvent::Notice {
                    message: format!("Subtitle delay set to {:+.1} s, as you left it for {language}.", wanted as f64 / 1000.0),
                });
            }
        }
    }

    /// The user changed the delay: remember it for the language showing, if any.
    pub(crate) fn note_manual_delay(&self, ms: i64) {
        if !self.remember_sub_delay.load(Ordering::Relaxed) {
            return;
        }
        let Some(lang) = self.sub_delay_lang.lock().clone() else { return };
        save_delay(&mut self.store.lock(), lang, ms);
    }

    /// [`Self::note_manual_delay`] for async code: the write runs on the blocking pool.
    pub(crate) async fn note_manual_delay_async(&self, ms: i64) {
        if !self.remember_sub_delay.load(Ordering::Relaxed) {
            return;
        }
        let Some(lang) = self.sub_delay_lang.lock().clone() else { return };
        let _ = self
            .db(move |s| {
                save_delay(s, lang, ms);
                Ok(())
            })
            .await;
    }
}

/// Remember `lang`'s delay. The caller holds the database for the read and the write, so two quick nudges can't lose
/// each other's change.
fn save_delay(s: &mut Store, lang: String, ms: i64) {
    let mut delays = s.get_pref::<BTreeMap<String, i64>>(KEY).ok().flatten().unwrap_or_default();
    if ms == 0 {
        delays.remove(&lang);
    } else if delays.contains_key(&lang) || delays.len() < MAX_LANGUAGES {
        delays.insert(lang, ms);
    }
    let _ = s.set_pref(KEY, &delays, false);
}

#[cfg(test)]
mod tests {
    use super::*;
    use nimbus_playback::*;
    use parking_lot::Mutex;
    use std::sync::Arc;

    #[test]
    fn languages_share_one_key_however_they_are_spelled() {
        for (raw, key) in [
            ("eng", "en"),
            ("en", "en"),
            ("en-US", "en"),
            ("fre", "fr"),
            ("fra", "fr"),
            ("ger", "de"),
            ("deu", "de"),
            ("pt-BR", "pt"),
            ("zho", "zh"),
            ("", "und"),
            ("-us", "und"),
            ("und", "und"),
            ("xyz", "xyz"),
        ] {
            assert_eq!(language_key(raw), key, "{raw}");
        }
    }

    #[derive(Default)]
    struct Mock {
        delay: Mutex<i64>,
    }
    impl Player for Mock {
        fn prepare(&self, _: MediaSource) -> Result<(), PlayerError> {
            Ok(())
        }
        fn play(&self) -> Result<(), PlayerError> {
            Ok(())
        }
        fn pause(&self) -> Result<(), PlayerError> {
            Ok(())
        }
        fn seek(&self, _: i64) -> Result<(), PlayerError> {
            Ok(())
        }
        fn select_audio_track(&self, _: i64) -> Result<(), PlayerError> {
            Ok(())
        }
        fn select_subtitle_track(&self, _: Option<i64>) -> Result<(), PlayerError> {
            Ok(())
        }
        fn set_subtitle_delay(&self, ms: i64) -> Result<(), PlayerError> {
            *self.delay.lock() = ms;
            Ok(())
        }
        fn set_volume(&self, _: f64) -> Result<(), PlayerError> {
            Ok(())
        }
        fn set_muted(&self, _: bool) -> Result<(), PlayerError> {
            Ok(())
        }
        fn stop(&self) -> Result<(), PlayerError> {
            Ok(())
        }
        fn snapshot(&self) -> PlayerSnapshot {
            PlayerSnapshot { subtitle_delay_ms: *self.delay.lock(), ..Default::default() }
        }
    }

    fn showing(lang: &str) -> Vec<Track> {
        vec![Track {
            id: 1,
            kind: TrackKind::Subtitle,
            title: None,
            lang: Some(lang.into()),
            codec: None,
            selected: true,
            external: true,
            source: None,
        }]
    }

    #[tokio::test]
    async fn each_language_gets_back_its_own_delay_and_the_feature_is_off_by_default() {
        let mock = Arc::new(Mock::default());
        let m2 = mock.clone();
        let core = AppCore::start_in_memory(move |_| m2 as Arc<dyn Player>).await.unwrap();
        let delay = || *mock.delay.lock();

        // Off: nothing is remembered or applied.
        core.on_tracks_for_delay(&showing("eng"));
        core.note_manual_delay(900);
        assert!(core.load_delays().is_empty());

        core.remember_sub_delay.store(true, Ordering::Relaxed);
        core.forget_subtitle_language();
        core.on_tracks_for_delay(&showing("eng"));
        core.set_subtitle_delay(1500).unwrap(); // the user nudges English
        assert_eq!(core.load_delays().get("en"), Some(&1500));

        core.on_tracks_for_delay(&showing("spa")); // Spanish starts clean: English's fix doesn't leak
        assert_eq!(delay(), 0);
        core.set_subtitle_delay(-700).unwrap();
        assert_eq!(core.load_delays().get("es"), Some(&-700));

        let mut events = core.subscribe();
        core.on_tracks_for_delay(&showing("en")); // back to English (spelled differently): its delay returns
        assert_eq!(delay(), 1500);
        match events.try_recv() {
            Ok(AppEvent::Notice { message }) => assert!(message.contains("+1.5 s") && message.contains("en subtitles"), "{message}"),
            other => panic!("expected a notice, got {other:?}"),
        }

        // A new playback begins from nothing, then picks the saved delay up when English shows.
        *mock.delay.lock() = 0;
        core.forget_subtitle_language();
        core.on_tracks_for_delay(&showing("eng"));
        assert_eq!(delay(), 1500);

        // Setting the delay back to zero forgets it.
        core.set_subtitle_delay(0).unwrap();
        assert!(!core.load_delays().contains_key("en"));

        // Subtitles turned off: a nudge is not saved for the language shown before.
        core.on_tracks_for_delay(&showing("eng"));
        core.set_subtitle_delay(800).unwrap();
        core.on_tracks_for_delay(&[]);
        core.set_subtitle_delay(300).unwrap();
        assert_eq!(core.load_delays().get("en"), Some(&800));

        // No subtitle showing: nothing to remember it for.
        core.forget_subtitle_language();
        core.set_subtitle_delay(300).unwrap();
        assert!(!core.load_delays().contains_key("und"));
    }
}
