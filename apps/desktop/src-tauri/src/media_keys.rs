//! Windows system media controls: the keyboard's media keys, headphone and Bluetooth buttons, and the
//! now-playing card in Windows' volume flyout.
//!
//! The controls live on their own thread, which owns them for good, so nothing here has to be shared between
//! threads. The rest of the app sends it small updates over a channel; button presses come back through a
//! callback that calls the same core functions as the on-screen controls.

use crate::casting::cast_client::CastSessionHandle;
use crate::casting::{CastState, EVENT_SESSION_ENDED, commands};
use nimbus_application::{AppCore, AppResult, PlayerView};
use nimbus_playback::PlaybackState;
use souvlaki::{MediaControlEvent, MediaControls, MediaMetadata, MediaPlayback, PlatformConfig};
use std::ffi::c_void;
use std::sync::{Arc, mpsc};
use tauri::{Emitter, Manager, State};

/// What the system card should show.
#[derive(Clone, PartialEq, Eq)]
struct Shown {
    title: Option<String>,
    /// `Some(true)` playing, `Some(false)` paused, `None` nothing loaded.
    playing: Option<bool>,
}

pub struct MediaKeys {
    tx: mpsc::Sender<Shown>,
    last: Option<Shown>,
}

impl MediaKeys {
    /// Start the controls for the window with this `hwnd`. `None` if Windows refuses (it then simply isn't
    /// available; nothing else is affected).
    pub fn start(hwnd: isize, core: Arc<AppCore>, app: tauri::AppHandle) -> Option<Self> {
        let (tx, rx) = mpsc::channel::<Shown>();
        let (ready_tx, ready_rx) = mpsc::channel::<bool>();
        std::thread::Builder::new()
            .name("media-controls".into())
            .spawn(move || {
                let config = PlatformConfig { dbus_name: "dev.nimbus.media", display_name: "Nimbus", hwnd: Some(hwnd as *mut c_void) };
                let mut controls = match MediaControls::new(config) {
                    Ok(c) => c,
                    Err(e) => {
                        tracing::warn!("media keys unavailable: {e:?}");
                        let _ = ready_tx.send(false);
                        return;
                    }
                };
                if let Err(e) = controls.attach(move |event| on_event(&core, &app, event)) {
                    tracing::warn!("media keys could not attach: {e:?}");
                    let _ = ready_tx.send(false);
                    return;
                }
                let _ = ready_tx.send(true);
                while let Ok(shown) = rx.recv() {
                    show(&mut controls, &shown);
                }
            })
            .ok()?;
        // Not forever: this runs on the UI thread, and the Windows media-controls setup is out of our hands.
        ready_rx.recv_timeout(std::time::Duration::from_secs(5)).ok().filter(|ok| *ok)?;
        Some(Self { tx, last: None })
    }

    /// Bring the system card in line with the player. Cheap to call often: nothing is sent unless the title or
    /// the playing state changed.
    pub fn sync(&mut self, view: &PlayerView) {
        let shown = shown_for(view);
        if self.last.as_ref() == Some(&shown) {
            return;
        }
        let _ = self.tx.send(shown.clone());
        self.last = Some(shown);
    }
}

fn shown_for(view: &PlayerView) -> Shown {
    let playing = match view.snapshot.state {
        PlaybackState::Playing | PlaybackState::Buffering => Some(true),
        PlaybackState::Paused | PlaybackState::Ready => Some(false),
        PlaybackState::Idle | PlaybackState::Resolving | PlaybackState::Ended | PlaybackState::Failed => None,
    };
    let title = view
        .now_playing
        .as_ref()
        .map(|n| match &n.video_title {
            Some(v) => format!("{} — {v}", n.summary.name),
            None => n.summary.name.clone(),
        })
        .or_else(|| view.snapshot.title.clone());
    Shown { title, playing }
}

fn show(controls: &mut MediaControls, shown: &Shown) {
    let playback = match shown.playing {
        Some(true) => MediaPlayback::Playing { progress: None },
        Some(false) => MediaPlayback::Paused { progress: None },
        None => MediaPlayback::Stopped,
    };
    let _ = controls.set_metadata(MediaMetadata { title: shown.title.as_deref(), artist: Some("Nimbus"), ..Default::default() });
    let _ = controls.set_playback(playback);
}

fn on_event(core: &Arc<AppCore>, app: &tauri::AppHandle, event: MediaControlEvent) {
    let core = core.clone();
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        // While casting, the keys steer the TV; the picture on this computer is paused behind it.
        if let Some(cast) = app.try_state::<CastState>() {
            let session = cast.active_session.lock().await.clone();
            if let Some(session) = session {
                on_cast_event(&core, &app, cast, &session, event).await;
                return;
            }
        }
        // The player calls can block, so they are kept off the async workers.
        match event {
            MediaControlEvent::Play => player(core, |c| c.resume_playback()).await,
            MediaControlEvent::Pause => player(core, |c| c.pause()).await,
            MediaControlEvent::Toggle => {
                player(core, |c| if c.player_view().snapshot.state == PlaybackState::Paused { c.resume_playback() } else { c.pause() })
                    .await;
            }
            // The next episode is picked by the page (it knows the binge group and the sources), so hand it over.
            MediaControlEvent::Next => {
                let _ = app.emit("nimbus://media-key", "next");
            }
            // Like most players, Previous goes back to the start of what is playing.
            MediaControlEvent::Previous => player(core, |c| c.seek(0)).await,
            MediaControlEvent::Stop => {
                let _ = core.stop().await;
            }
            _ => {}
        }
    });
}

async fn player(core: Arc<AppCore>, call: impl FnOnce(&AppCore) -> AppResult<()> + Send + 'static) {
    let _ = tauri::async_runtime::spawn_blocking(move || call(&core)).await;
}

/// The same commands the page's controls use while casting.
async fn on_cast_event(
    core: &AppCore,
    app: &tauri::AppHandle,
    cast: State<'_, CastState>,
    session: &CastSessionHandle,
    event: MediaControlEvent,
) {
    let result = match event {
        MediaControlEvent::Play => commands::cast_play(cast).await,
        MediaControlEvent::Pause => commands::cast_pause(cast).await,
        // What the TV last reported, whoever paused it (these keys, the page or the TV's remote).
        MediaControlEvent::Toggle => {
            if session.is_playing().await {
                commands::cast_pause(cast).await
            } else {
                commands::cast_play(cast).await
            }
        }
        MediaControlEvent::Previous => commands::cast_seek(app.clone(), cast, core, 0.0).await,
        MediaControlEvent::Stop => {
            let stopped = commands::cast_stop(cast).await;
            // The page didn't ask for this stop, so it has to be told.
            let _ = app.emit(EVENT_SESSION_ENDED, serde_json::json!({ "deviceId": session.device.id }));
            stopped
        }
        // The next episode is picked by the page, as for local playback.
        MediaControlEvent::Next => {
            let _ = app.emit("nimbus://media-key", "next");
            Ok(())
        }
        _ => Ok(()),
    };
    if let Err(e) = result {
        tracing::debug!(error = %e, "media key not passed to the TV");
    }
}
