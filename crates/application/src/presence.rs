//! Discord Rich Presence (Settings → Playback): shows what is playing on the user's Discord profile.
//!
//! The shell installs a [`crate::discord::DiscordRpc`] with [`AppCore::set_discord`]; until then (and in builds
//! without the `discord` feature, such as Android) everything here does nothing. Updates come from the player-event
//! loop: every state change, plus position ticks, which only reach Discord after a seek, a new title or every
//! [`REFRESH_EVERY`] (Discord counts the elapsed time itself from the start timestamp).

use crate::AppCore;
use nimbus_playback::PlaybackState;

#[cfg(feature = "discord")]
use std::time::{Duration, Instant};

/// How often a steady playback is re-sent, which is also how soon a change made on another device (via sync) shows.
#[cfg(feature = "discord")]
const REFRESH_EVERY: Duration = Duration::from_secs(15);
/// A position this far from where the clock says it should be is a seek (or a long stall), so Discord's timer moves.
#[cfg(feature = "discord")]
const SEEK_TOLERANCE_MS: i64 = 3_000;

#[cfg(feature = "discord")]
enum Sent {
    Cleared { at: Instant },
    Active { at: Instant, title: String, position_ms: i64, has_duration: bool },
}

#[cfg(feature = "discord")]
struct Want {
    title: String,
    poster: Option<String>,
    position_ms: i64,
    duration_ms: i64,
}

#[derive(Default)]
pub(crate) struct Presence {
    #[cfg(feature = "discord")]
    client: parking_lot::Mutex<Option<crate::discord::DiscordRpc>>,
    /// What Discord was last told. Held across the settings read, so two updates never interleave.
    #[cfg(feature = "discord")]
    last: tokio::sync::Mutex<Option<Sent>>,
}

impl AppCore {
    /// Show playback on Discord through `rpc` (subject to the Discord Rich Presence setting).
    #[cfg(feature = "discord")]
    pub fn set_discord(&self, rpc: crate::discord::DiscordRpc) {
        {
            let mut c = self.presence.client.lock();
            *c = Some(rpc);
        }
        // The new connection knows nothing of what the old one was told, so the next update must not be skipped as
        // "already sent". (Skipped if an update is in progress right now; that one resends anyway.)
        if let Ok(mut last) = self.presence.last.try_lock() {
            *last = None;
        }
    }

    /// Clear the presence and close the Discord connection (on exit). Safe to call without a client.
    pub async fn shutdown_discord(&self) {
        #[cfg(feature = "discord")]
        {
            let rpc = self.presence.client.lock().take();
            *self.presence.last.lock().await = None;
            if let Some(rpc) = rpc {
                rpc.clear();
                rpc.shutdown().await;
            }
        }
    }

    /// Bring Discord in line with the player. `state` is the state just reported (`None` asks the player); `force`
    /// skips the throttle (state changes, the setting being switched).
    pub(crate) async fn presence_sync(&self, state: Option<PlaybackState>, force: bool) {
        #[cfg(not(feature = "discord"))]
        let _ = (&self.presence, state, force);
        #[cfg(feature = "discord")]
        {
            if self.presence.client.lock().is_none() {
                return;
            }
            // What is loaded. Whether it is actually playing is checked only once an update is due, so the frequent
            // position ticks don't have to ask the player.
            let loaded = self.now_playing.lock().as_ref().map(|n| Want {
                title: match &n.video_title {
                    Some(v) => format!("{} — {v}", n.summary.name),
                    None => n.summary.name.clone(),
                },
                poster: n.summary.poster.clone(),
                position_ms: n.position_ms.max(0),
                duration_ms: n.duration_ms.max(0),
            });

            let mut last = self.presence.last.lock().await;
            let due = force
                || match (&*last, &loaded) {
                    (Some(Sent::Active { .. }), None) => true,
                    (_, None) => false,
                    (None, Some(_)) => true,
                    (Some(Sent::Cleared { at }), Some(_)) => at.elapsed() >= REFRESH_EVERY,
                    (Some(Sent::Active { at, title, position_ms, has_duration }), Some(w)) => {
                        let expected = position_ms.saturating_add(at.elapsed().as_millis() as i64);
                        *title != w.title
                            || *has_duration != (w.duration_ms > 0)
                            || at.elapsed() >= REFRESH_EVERY
                            || (w.position_ms - expected).abs() > SEEK_TOLERANCE_MS
                    }
                };
            if !due {
                return;
            }
            let state = state.unwrap_or_else(|| self.player.snapshot().state);
            let want = loaded.filter(|_| matches!(state, PlaybackState::Playing | PlaybackState::Buffering));

            let enabled = want.is_some() && self.settings().await.is_ok_and(|s| s.discord_rich_presence);
            let client = self.presence.client.lock();
            let Some(rpc) = client.as_ref() else { return };
            match want.filter(|_| enabled) {
                Some(w) => {
                    rpc.update(crate::discord::PlaybackState {
                        title: w.title.clone(),
                        poster_url: w.poster,
                        elapsed_secs: (w.position_ms / 1000) as u64,
                        duration_secs: (w.duration_ms / 1000) as u64,
                        is_playing: true,
                    });
                    *last = Some(Sent::Active {
                        at: Instant::now(),
                        title: w.title,
                        position_ms: w.position_ms,
                        has_duration: w.duration_ms > 0,
                    });
                }
                None => {
                    if !matches!(*last, None | Some(Sent::Cleared { .. })) {
                        rpc.clear();
                    }
                    *last = Some(Sent::Cleared { at: Instant::now() });
                }
            }
        }
    }
}
