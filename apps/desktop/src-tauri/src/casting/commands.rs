use crate::casting::cast_client::{CastSessionHandle, EndReason, EventSink, SessionEvent, StandardLoadParams};
use crate::casting::discovery::{DiscoveryController, sorted_devices};
use crate::casting::media_bridge::{RemuxSession, StreamSession, convert_to_webvtt};
use crate::casting::{
    CastDevice, CastError, CastMediaRequest, CastSource, CastState, EVENT_PLAYBACK_STATUS, EVENT_SESSION_ENDED, PlaybackStatusEvent,
};
use nimbus_application::{AppCore, CastMedia, CastPlayback};
use std::collections::HashMap;
use std::sync::Arc;
use tauri::{AppHandle, Emitter, Manager, State};

pub async fn start_cast_discovery(app: AppHandle, state: State<'_, CastState>) -> Result<(), CastError> {
    let mut guard = state.discovery.lock().await;
    if guard.is_some() {
        return Ok(());
    }
    let controller = DiscoveryController::start(app, state.devices.clone())?;
    *guard = Some(controller);
    Ok(())
}

pub async fn stop_cast_discovery(state: State<'_, CastState>) -> Result<(), CastError> {
    let mut guard = state.discovery.lock().await;
    if let Some(mut controller) = guard.take() {
        controller.stop();
    }
    Ok(())
}

pub async fn get_cast_devices(state: State<'_, CastState>) -> Result<Vec<CastDevice>, CastError> {
    let guard = state.devices.read().await;
    Ok(sorted_devices(&guard))
}

pub async fn cast_load_media(
    app: AppHandle,
    state: State<'_, CastState>,
    core: &AppCore,
    device_id: String,
    request: CastMediaRequest,
) -> Result<(), CastError> {
    let original_request = request.clone();
    let device = {
        let guard = state.devices.read().await;
        guard.get(&device_id).cloned().ok_or_else(|| CastError::DeviceNotFound(device_id.clone()))?
    };

    tracing::info!(device = %device.friendly_name, source = match &request.source { CastSource::Current => "current video", CastSource::YouTube { .. } => "youtube" }, title = ?request.title, "cast: load requested");

    // A later load or a stop calls this one off wherever it is waiting, so neither waits for this one.
    let mine = state.requests.next();
    let load = load_on(&app, &state, core, device, request, original_request);
    state.requests.unless_superseded(mine, load).await.unwrap_or(Ok(()))
}

async fn load_on(
    app: &AppHandle,
    state: &CastState,
    core: &AppCore,
    device: CastDevice,
    request: CastMediaRequest,
    original_request: CastMediaRequest,
) -> Result<(), CastError> {
    // Find out whether it can be cast at all before anything on a TV is touched.
    let castable = match request.source {
        CastSource::Current => {
            // The address and headers come from the core, checked just now; the page supplied neither.
            let media = core.cast_media().await.map_err(|e| CastError::MediaBridge(e.message))?;
            let remux = wants_remux(&request, &media, state.bridge.is_ffmpeg_available())?;
            Some((media, remux))
        }
        CastSource::YouTube { .. } => None,
    };
    let _loading = state.loading.lock().await;

    // Reuse existing session if already connected to the same device and it still answers; otherwise connect fresh
    let current = state.active_session.lock().await.clone();
    let session = match current {
        Some(s) if s.device.id == device.id && s.is_alive() => s,
        _ => {
            // Stop the old TV before moving to another: once its connection is gone, nothing here can.
            let old = state.active_session.lock().await.take();
            if let Some(old) = old {
                // In a task of its own, so that calling this load off doesn't leave the old TV playing.
                let _ = tauri::async_runtime::spawn(async move { old.close().await }).await;
            }
            let new = Arc::new(CastSessionHandle::connect(device.clone(), state.trust_anchors.clone(), session_events(app)).await?);
            *state.active_session.lock().await = Some(new.clone());
            new
        }
    };
    // Before the old stream is cut off below, which the TV reports as that video ending.
    session.begin_load().await;
    state.bridge.clear_sessions().await;
    // The bridge answers this TV and nothing else on the network.
    state.bridge.listen_for(device.ip).await?;
    *state.active_remux.lock().await = None;
    session.set_time_offset(0.0).await;

    match request.source {
        CastSource::YouTube { video_id } => {
            session.load_youtube(&session_events(app), &video_id).await?;
        }
        CastSource::Current => {
            let Some((media, should_remux)) = castable else { return Err(CastError::NoActiveSession) };
            let name = media.file_name.clone().unwrap_or_else(|| media.url.clone());
            let headers: HashMap<String, String> = media.headers.iter().cloned().collect();
            session.set_playback(media.playback).await;

            let (playback_url, content_type, start_time) = if should_remux {
                let remux_id = state
                    .bridge
                    .register_remux(RemuxSession {
                        upstream_url: media.url,
                        headers,
                        transcode_video_to_h264: request.transcode_video_to_h264,
                        start_position_secs: request.start_position_secs,
                        local: media.torrent,
                    })
                    .await?;
                *state.active_remux.lock().await =
                    Some(crate::casting::ActiveRemuxContext { device_id: device.id.clone(), request: original_request });
                // The TV counts from where FFmpeg starts, so show its time from there.
                session.set_time_offset(request.start_position_secs.unwrap_or(0.0)).await;
                // FFmpeg already applied `-ss` on its input, so the receiver starts at 0.
                (state.bridge.remux_url(&remux_id)?, "video/mp4".to_string(), None)
            } else {
                let ct = request.content_type.unwrap_or_else(|| infer_mime_type(&name));
                // A torrent's address is only reachable from this computer, and headers can't be given to the TV:
                // both go through the bridge. A plain link with no headers goes to the TV as it is.
                let resolved_url = if media.torrent || !headers.is_empty() {
                    let id = state
                        .bridge
                        .register_stream(StreamSession {
                            upstream_url: media.url,
                            headers,
                            content_type: Some(ct.clone()),
                            local: media.torrent,
                        })
                        .await?;
                    state.bridge.stream_url(&id)?
                } else {
                    media.url
                };
                (resolved_url, ct, request.start_position_secs)
            };

            let (subtitle_url, subtitle_lang, subtitle_label) = prepare_subtitle_url(state, core, request.subtitle).await;

            session
                .load_standard_media(StandardLoadParams {
                    content_url: playback_url,
                    content_type,
                    title: request.title,
                    poster_url: request.poster_url,
                    subtitle_url,
                    subtitle_lang,
                    subtitle_label,
                    start_time,
                })
                .await?;
        }
    }

    Ok(())
}

/// Passes a session's news on to the page and into watch history, and closes the session when it ends on its own.
fn session_events(app: &AppHandle) -> EventSink {
    let app = app.clone();
    // One task per session takes them in turn, so an older position can't be saved after a newer one.
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    tauri::async_runtime::spawn(async move {
        while let Some(event) = rx.recv().await {
            match event {
                SessionEvent::Status { status, playback } => {
                    let _ = app.emit(EVENT_PLAYBACK_STATUS, &status);
                    if let Some(playback) = playback {
                        save_progress(&app, playback, &status).await;
                    }
                }
                SessionEvent::Ended { serial, reason } => end_session(app.clone(), serial, reason).await,
            }
        }
    });
    Arc::new(move |event| {
        let _ = tx.send(event);
    })
}

async fn save_progress(app: &AppHandle, playback: u64, status: &PlaybackStatusEvent) {
    let state = match (status.player_state.as_str(), status.idle_reason.as_deref()) {
        ("PLAYING", _) => CastPlayback::Playing,
        ("PAUSED", _) => CastPlayback::Paused,
        ("IDLE", Some("FINISHED")) => CastPlayback::Finished,
        _ => return,
    };
    let Some(core) = app.try_state::<Arc<AppCore>>() else { return };
    let ms = |secs: f64| (secs * 1000.0) as i64;
    core.cast_progress(playback, ms(status.current_time), status.duration.map_or(0, ms), state).await;
}

/// The cast is over without anyone stopping it: let go of the session and the bridge, so the controls (and the media
/// keys) are this computer's again.
async fn end_session(app: AppHandle, serial: u64, reason: EndReason) {
    let Some(state) = app.try_state::<CastState>() else { return };
    let mut guard = state.active_session.lock().await;
    // A newer cast may have taken its place in the meantime.
    let Some(session) = guard.take_if(|s| s.serial == serial) else { return };
    // The video finished: send the TV back to its home screen. After a takeover the TV is someone else's.
    if reason == EndReason::Finished {
        session.close().await;
    }
    *state.active_remux.lock().await = None;
    state.bridge.shutdown().await;
    tracing::info!(?reason, "cast: session ended");
    let _ = app.emit(EVENT_SESSION_ENDED, serde_json::json!({ "deviceId": session.device.id }));
}

pub async fn cast_play(state: State<'_, CastState>) -> Result<(), CastError> {
    tracing::info!("cast: play");
    let guard = state.active_session.lock().await;
    let session = guard.as_ref().ok_or(CastError::NoActiveSession)?;
    session.play().await
}

pub async fn cast_pause(state: State<'_, CastState>) -> Result<(), CastError> {
    tracing::info!("cast: pause");
    let guard = state.active_session.lock().await;
    let session = guard.as_ref().ok_or(CastError::NoActiveSession)?;
    session.pause().await
}

pub async fn cast_seek(app: AppHandle, state: State<'_, CastState>, core: &AppCore, position_secs: f64) -> Result<(), CastError> {
    // A remuxed stream can't be scrubbed on the TV: start FFmpeg again at the new position.
    let remux_ctx = state.active_remux.lock().await.clone();
    if let Some(mut ctx) = remux_ctx {
        ctx.request.start_position_secs = Some(position_secs);
        return cast_load_media(app, state, core, ctx.device_id, ctx.request).await;
    }

    let guard = state.active_session.lock().await;
    let session = guard.as_ref().ok_or(CastError::NoActiveSession)?;
    tracing::info!(position_secs, "cast: seek");
    session.seek(position_secs).await
}

pub async fn cast_set_volume(state: State<'_, CastState>, level: f32, muted: bool) -> Result<(), CastError> {
    let guard = state.active_session.lock().await;
    let session = guard.as_ref().ok_or(CastError::NoActiveSession)?;
    tracing::info!(level, muted, "cast: set volume");
    session.set_volume(level, muted).await
}

pub async fn cast_stop(state: State<'_, CastState>) -> Result<(), CastError> {
    tracing::info!("cast: stop");
    state.requests.next();
    let session = state.active_session.lock().await.take();
    if let Some(session) = session {
        session.close().await;
    }
    // A load that was under way has let go by now, unless a newer one has started: that one's bridge is left alone.
    let _loading = state.loading.lock().await;
    if state.active_session.lock().await.is_some() {
        return Ok(());
    }
    // Stopping ends the FFmpeg processes, forgets every session and closes the bridge.
    *state.active_remux.lock().await = None;
    state.bridge.shutdown().await;
    Ok(())
}

/// A subtitle the player loaded, converted to WebVTT for the TV. The core reads it (and refuses any file or address
/// the player didn't load, or one over the size limit); when it can't, the cast goes ahead without subtitles.
async fn prepare_subtitle_url(
    state: &CastState,
    core: &AppCore,
    subtitle: Option<crate::casting::SubtitleTrackRequest>,
) -> (Option<String>, String, String) {
    let Some(track) = subtitle else {
        return (None, "en".to_string(), "Subtitles".to_string());
    };
    let none = || (None, track.language.clone(), track.label.clone());
    let text = match core.cast_subtitle(&track.source).await {
        Ok(t) => t,
        Err(e) => {
            tracing::warn!(reason = %e.message, "cast: subtitle skipped");
            return none();
        }
    };
    let id = state.bridge.register_subtitle(convert_to_webvtt(&text)).await;
    match state.bridge.subtitle_url(&id) {
        Ok(url) => (Some(url), track.language.clone(), track.label.clone()),
        Err(_) => none(),
    }
}

/// Whether the video has to go through FFmpeg. A playlist that needs headers does: the bridge serves only the
/// address it was given, so the TV's requests for the segments the playlist names would fail.
fn wants_remux(request: &CastMediaRequest, media: &CastMedia, ffmpeg: bool) -> Result<bool, CastError> {
    let name = media.file_name.as_deref().unwrap_or(&media.url);
    let content_type = request.content_type.as_deref().unwrap_or("").to_ascii_lowercase();
    let playlist = content_type.contains("mpegurl")
        || content_type.contains("dash+xml")
        || [name, &media.url].iter().any(|s| matches!(infer_mime_type(s).as_str(), "application/x-mpegURL" | "application/dash+xml"));
    let needed = playlist && !media.headers.is_empty();
    if needed && !ffmpeg {
        return Err(CastError::MediaBridge(
            "This stream can only be cast with FFmpeg installed. Install FFmpeg, or pick another source.".into(),
        ));
    }
    Ok(needed || request.use_ffmpeg_remux || ((request.prefer_ffmpeg_remux || is_mkv_url(name)) && ffmpeg))
}

fn is_mkv_url(url: &str) -> bool {
    url.split('?').next().unwrap_or(url).to_ascii_lowercase().ends_with(".mkv")
}

fn infer_mime_type(url: &str) -> String {
    let path_part = url.split('?').next().unwrap_or(url).to_ascii_lowercase();
    if path_part.ends_with(".m3u8") {
        "application/x-mpegURL".to_string()
    } else if path_part.ends_with(".mpd") {
        "application/dash+xml".to_string()
    } else if path_part.ends_with(".webm") {
        "video/webm".to_string()
    } else if path_part.ends_with(".mkv") {
        "video/x-matroska".to_string()
    } else {
        "video/mp4".to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn media(url: &str, headers: bool) -> CastMedia {
        let headers = if headers { vec![("authorization".into(), "Bearer x".into())] } else { vec![] };
        CastMedia { url: url.into(), headers, torrent: false, file_name: None, playback: 1 }
    }

    #[test]
    fn a_playlist_that_needs_headers_goes_through_ffmpeg_or_says_why_not() {
        let request: CastMediaRequest = serde_json::from_value(serde_json::json!({ "source": "current" })).unwrap();
        for playlist in ["https://cdn.example/live/index.m3u8?token=1", "https://cdn.example/manifest.mpd"] {
            assert!(wants_remux(&request, &media(playlist, true), true).unwrap());
            assert!(wants_remux(&request, &media(playlist, true), false).unwrap_err().to_string().contains("FFmpeg"));
            // Without headers the TV fetches it all itself.
            assert!(!wants_remux(&request, &media(playlist, false), false).unwrap());
        }
        // A single file with headers is what the bridge is for.
        assert!(!wants_remux(&request, &media("https://cdn.example/film.mp4", true), false).unwrap());
    }
}
