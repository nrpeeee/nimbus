//! What this device has actually managed to play.
//!
//! Nothing here asks the GPU what it supports: advertised support is often wrong (a codec the driver lists
//! but decodes in software, a profile it can't do at 4K). Instead, shortly after a video starts playing the
//! player is asked how it is really coping, and a codec that was decoded in software at high resolution, or
//! that dropped many frames, is remembered so the ranking can put sources using it lower next time. Hardware
//! decoding that works with few drops clears the note again. Notes are local to this device, expire after 90
//! days, and can be forgotten in Settings → Advanced playback.

use crate::{AppCore, AppEvent};
use nimbus_playback::{PlaybackState, PlaybackStats};
use nimbus_stream_resolver::CodecTrouble;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::time::{Duration, Instant};

const KEY: &str = "device_compat";
/// How long into playback to look: long enough for the first seconds of start-up to be over.
const LOOK_AFTER: Duration = Duration::from_secs(20);
const EXPIRES_AFTER_DAYS: i64 = 90;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Note {
    reason: String,
    times: u32,
    at: String,
}

/// A codec that has struggled on this device, for the settings screen.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CompatEntry {
    pub codec: String,
    pub reason: String,
    pub times: u32,
    pub at: String,
}

#[derive(Default)]
pub(crate) struct Watch {
    playing_since: Option<Instant>,
    done: bool,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Verdict {
    Trouble(&'static str),
    /// Hardware decoding is in use and frames aren't being lost.
    Fine,
    /// Not enough to say either way.
    Unknown,
}

/// The label `parse_quality` uses, from the player's name for the video format.
fn codec_label(video_format: &str) -> Option<&'static str> {
    match video_format.to_ascii_lowercase().as_str() {
        "h264" | "avc" | "avc1" => Some("H.264"),
        "hevc" | "h265" | "hev1" | "hvc1" => Some("HEVC"),
        "av1" | "av01" => Some("AV1"),
        _ => None,
    }
}

/// Judge how a video is coping from the player's own numbers.
pub(crate) fn assess(st: &PlaybackStats, hardware_decoding_on: bool, playing_secs: f64) -> Option<(&'static str, Verdict)> {
    let codec = codec_label(st.video_codec.as_deref()?)?;
    let (w, h) = (u64::from(st.width.unwrap_or(0)), u64::from(st.height.unwrap_or(0)));
    let big = w >= 1900 || w * h >= 1_500_000;
    let drops = st.dropped_frames.unwrap_or(0).saturating_add(st.decoder_dropped_frames.unwrap_or(0));
    let frames = st.fps.filter(|f| *f > 0.0).unwrap_or(24.0) * playing_secs.max(1.0);
    let many_drops = drops >= 30 && drops as f64 / frames > 0.08;
    let in_software = matches!(st.hwdec.as_deref(), Some("no"));
    let on_gpu = matches!(st.hwdec.as_deref(), Some(d) if d != "no" && !d.is_empty());
    // H.264 in software is normal and cheap; HEVC and AV1 at full HD and up are where a missing hardware decoder hurts.
    let verdict = if hardware_decoding_on && in_software && codec != "H.264" && big {
        Verdict::Trouble("it was decoded in software instead of on the GPU")
    } else if many_drops {
        Verdict::Trouble("it dropped many frames")
    } else if on_gpu {
        Verdict::Fine
    } else {
        Verdict::Unknown
    };
    Some((codec, verdict))
}

impl AppCore {
    fn load_notes(&self) -> BTreeMap<String, Note> {
        self.store.lock().get_pref::<BTreeMap<String, Note>>(KEY).ok().flatten().unwrap_or_default()
    }

    #[cfg(test)]
    fn save_notes(&self, notes: &BTreeMap<String, Note>) {
        {
            let mut s = self.store.lock();
            let _ = s.set_pref(KEY, notes, false);
        }
    }

    fn fresh(note: &Note) -> bool {
        chrono::DateTime::parse_from_rfc3339(&note.at)
            .map(|t| chrono::Utc::now().signed_duration_since(t).num_days() < EXPIRES_AFTER_DAYS)
            .unwrap_or(false)
    }

    /// The codecs to rank down (tests; `streams()` uses [`Self::codec_troubles_async`]).
    #[cfg(test)]
    pub(crate) fn codec_troubles(&self) -> Vec<CodecTrouble> {
        self.load_notes().into_iter().filter(|(_, n)| Self::fresh(n)).map(|(codec, n)| CodecTrouble { codec, reason: n.reason }).collect()
    }

    /// [`Self::codec_troubles`] for async code: the read runs on the blocking pool.
    pub(crate) async fn codec_troubles_async(&self) -> Vec<CodecTrouble> {
        let notes = self.db(|s| s.get_pref::<BTreeMap<String, Note>>(KEY)).await.ok().flatten().unwrap_or_default();
        notes.into_iter().filter(|(_, n)| Self::fresh(n)).map(|(codec, n)| CodecTrouble { codec, reason: n.reason }).collect()
    }

    /// What has struggled on this device, newest first.
    pub fn compat_entries(&self) -> Vec<CompatEntry> {
        Self::entries_of(self.load_notes())
    }

    /// [`Self::compat_entries`] for async code: the read runs on the blocking pool.
    pub async fn compat_entries_async(&self) -> Vec<CompatEntry> {
        Self::entries_of(self.db(|s| s.get_pref::<BTreeMap<String, Note>>(KEY)).await.ok().flatten().unwrap_or_default())
    }

    fn entries_of(notes: BTreeMap<String, Note>) -> Vec<CompatEntry> {
        let mut v: Vec<CompatEntry> = notes
            .into_iter()
            .filter(|(_, n)| Self::fresh(n))
            .map(|(codec, n)| CompatEntry { codec, reason: n.reason, times: n.times, at: n.at })
            .collect();
        v.sort_by(|a, b| b.at.cmp(&a.at));
        v
    }

    /// Forget a codec's note ("it was fine after all", or a new GPU driver).
    pub fn forget_compat(&self, codec: &str) {
        // Read and write under one hold of the lock, so a note being added at the same moment isn't overwritten.
        let removed = {
            let mut s = self.store.lock();
            let mut notes = s.get_pref::<BTreeMap<String, Note>>(KEY).ok().flatten().unwrap_or_default();
            let removed = notes.remove(codec).is_some();
            if removed {
                let _ = s.set_pref(KEY, &notes, false);
            }
            removed
        };
        if removed {
            self.clear_streams_view();
        }
    }

    /// A new playback is starting: look again once it has settled.
    pub(crate) fn compat_reset(&self) {
        {
            let mut w = self.compat_watch.lock();
            *w = Watch::default();
        }
    }

    pub(crate) fn compat_mark_playing(&self) {
        let mut w = self.compat_watch.lock();
        if w.playing_since.is_none() {
            w.playing_since = Some(Instant::now());
        }
    }

    /// Once a second: when a video has been playing for a while, check how it is coping, once.
    pub(crate) async fn compat_tick(&self) {
        let secs = {
            let mut w = self.compat_watch.lock();
            let Some(since) = w.playing_since.filter(|_| !w.done) else { return };
            if since.elapsed() < LOOK_AFTER || self.player.snapshot().state != PlaybackState::Playing {
                return;
            }
            w.done = true;
            since.elapsed().as_secs_f64()
        };
        // Asking the player for its stats waits on the engine, so it is not done on the async worker.
        let player = self.player.clone();
        let Some(stats) = tokio::task::spawn_blocking(move || player.stats()).await.ok().flatten() else { return };
        let hardware = self.settings().await.map(|s| s.hardware_decoding).unwrap_or(true);
        let Some((codec, verdict)) = assess(&stats, hardware, secs) else { return };
        tracing::info!(codec, ?verdict, hwdec = ?stats.hwdec, dropped = ?stats.dropped_frames, "compat: how this video is coping");
        // Read, change and write in one go on the database thread, so a note forgotten in Settings meanwhile isn't
        // written back.
        let trouble_reason = if let Verdict::Trouble(r) = &verdict { Some(*r) } else { None };
        let is_fine = verdict == Verdict::Fine;
        if trouble_reason.is_none() && !is_fine {
            return;
        }
        let key = codec.to_owned();
        let changed = self
            .db(move |s| {
                let mut notes = s.get_pref::<BTreeMap<String, Note>>(KEY)?.unwrap_or_default();
                let changed = match trouble_reason {
                    Some(reason) => {
                        let times = notes.get(&key).map_or(0, |n| n.times) + 1;
                        notes.insert(key, Note { reason: reason.to_owned(), times, at: chrono::Utc::now().to_rfc3339() });
                        true
                    }
                    None => notes.remove(&key).is_some(),
                };
                if changed {
                    s.set_pref(KEY, &notes, false)?;
                }
                Ok(changed)
            })
            .await
            .unwrap_or(false);
        if !changed {
            return;
        }
        self.clear_streams_view();
        if let Some(reason) = trouble_reason {
            self.emit(AppEvent::Notice {
                message: format!("{codec} didn't play well here ({reason}). Nimbus will rank other sources first next time."),
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stats(codec: &str, hwdec: Option<&str>, w: u32, h: u32, dropped: u64) -> PlaybackStats {
        PlaybackStats {
            video_codec: Some(codec.into()),
            hwdec: hwdec.map(Into::into),
            width: Some(w),
            height: Some(h),
            fps: Some(24.0),
            dropped_frames: Some(dropped),
            decoder_dropped_frames: Some(0),
            ..Default::default()
        }
    }

    #[test]
    fn software_hevc_at_full_hd_is_trouble_but_software_h264_is_not() {
        let v = |s: &PlaybackStats, hw| assess(s, hw, 20.0);
        assert!(
            matches!(v(&stats("hevc", Some("no"), 3840, 2160, 0), true), Some(("HEVC", Verdict::Trouble(r))) if r.contains("software"))
        );
        assert!(
            matches!(v(&stats("av1", Some("no"), 1920, 800, 0), true), Some(("AV1", Verdict::Trouble(_)))),
            "2.4:1 full-HD width counts"
        );
        assert_eq!(v(&stats("h264", Some("no"), 1920, 1080, 0), true), Some(("H.264", Verdict::Unknown)));
        // Software decoding the user asked for isn't the codec's fault.
        assert_eq!(v(&stats("hevc", Some("no"), 3840, 2160, 0), false), Some(("HEVC", Verdict::Unknown)));
        // Small pictures are cheap in software.
        assert_eq!(v(&stats("hevc", Some("no"), 1280, 720, 0), true), Some(("HEVC", Verdict::Unknown)));
    }

    #[test]
    fn many_dropped_frames_are_trouble_and_a_working_gpu_is_fine() {
        // 20 s at 24 fps is 480 frames: 40 dropped is 8%+, 5 is nothing.
        assert!(
            matches!(assess(&stats("hevc", Some("d3d11va"), 3840, 2160, 80), true, 20.0), Some(("HEVC", Verdict::Trouble(r))) if r.contains("dropped"))
        );
        assert_eq!(assess(&stats("hevc", Some("d3d11va"), 3840, 2160, 5), true, 20.0), Some(("HEVC", Verdict::Fine)));
        assert_eq!(
            assess(&stats("hevc", None, 3840, 2160, 0), true, 20.0),
            Some(("HEVC", Verdict::Unknown)),
            "decoder unknown: no verdict"
        );
        assert!(assess(&stats("vp9", Some("no"), 3840, 2160, 0), true, 20.0).is_none(), "codecs the ranking can't see aren't tracked");
        assert!(assess(&PlaybackStats::default(), true, 20.0).is_none());
    }

    #[test]
    fn labels_match_the_ranking() {
        assert_eq!(
            (codec_label("h264"), codec_label("HEVC"), codec_label("av1"), codec_label("mpeg2video")),
            (Some("H.264"), Some("HEVC"), Some("AV1"), None)
        );
    }

    #[tokio::test]
    async fn notes_are_kept_ranked_forgotten_and_expire() {
        use nimbus_playback::*;
        struct P;
        impl Player for P {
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
            fn set_subtitle_delay(&self, _: i64) -> Result<(), PlayerError> {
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
                PlayerSnapshot { state: PlaybackState::Playing, ..Default::default() }
            }
            fn stats(&self) -> Option<PlaybackStats> {
                Some(stats("hevc", Some("no"), 3840, 2160, 0))
            }
        }
        let core = AppCore::start_in_memory(|_| std::sync::Arc::new(P)).await.unwrap();
        assert!(core.codec_troubles().is_empty());
        // Playing for long enough: the check runs once and remembers HEVC.
        core.compat_mark_playing();
        core.compat_watch.lock().playing_since = Some(Instant::now() - Duration::from_secs(25));
        core.compat_tick().await;
        let t = core.codec_troubles();
        assert_eq!(t.len(), 1);
        assert_eq!(t[0].codec, "HEVC");
        // It looks once per playback, not every second.
        core.compat_tick().await;
        assert_eq!(core.compat_entries()[0].times, 1);
        // Forgetting works, and a note older than the expiry is ignored.
        core.forget_compat("HEVC");
        assert!(core.compat_entries().is_empty());
        let mut notes = BTreeMap::new();
        notes.insert(
            "AV1".to_owned(),
            Note { reason: "x".into(), times: 3, at: (chrono::Utc::now() - chrono::Duration::days(120)).to_rfc3339() },
        );
        core.save_notes(&notes);
        assert!(core.codec_troubles().is_empty(), "stale notes don't affect ranking");
    }
}
