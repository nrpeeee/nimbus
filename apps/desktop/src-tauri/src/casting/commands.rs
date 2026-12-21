use crate::casting::cast_client::{CastSessionHandle, StandardLoadParams};
use crate::casting::discovery::{DiscoveryController, sorted_devices};
use crate::casting::media_bridge::{RemuxSession, StreamSession, convert_to_webvtt};
use crate::casting::{CastDevice, CastError, CastMediaRequest, CastSource, CastState};
use nimbus_application::AppCore;
use std::collections::HashMap;
use tauri::{AppHandle, State};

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

    // Reuse existing session if already connected to the same device; otherwise connect fresh
    let mut session_guard = state.active_session.lock().await;
    let needs_reconnect = session_guard.as_ref().map(|s| s.device.id != device.id).unwrap_or(true);

    if needs_reconnect {
        *session_guard = None;
        let new_session = CastSessionHandle::connect(app.clone(), device.clone(), state.trust_anchors.clone()).await?;
        *session_guard = Some(new_session);
    }

    let session = session_guard.as_ref().ok_or(CastError::NoActiveSession)?;
    state.bridge.clear_sessions().await;
    // The bridge answers this TV and nothing else on the network.
    state.bridge.listen_for(device.ip).await?;
    *state.active_remux.lock().await = None;
    let ffmpeg_available = state.bridge.is_ffmpeg_available();
    session.set_time_offset(0.0).await;

    match request.source {
        CastSource::YouTube { video_id } => {
            session.load_youtube(&app, &video_id).await?;
        }
        CastSource::Current => {
            // The address and headers come from the core, checked just now; the page supplied neither.
            let media = core.cast_media().await.map_err(|e| CastError::MediaBridge(e.message))?;
            let name = media.file_name.clone().unwrap_or_else(|| media.url.clone());
            let should_remux = request.use_ffmpeg_remux || ((request.prefer_ffmpeg_remux || is_mkv_url(&name)) && ffmpeg_available);
            let headers: HashMap<String, String> = media.headers.iter().cloned().collect();

            let (playback_url, content_type, start_time) = if should_remux {
                let remux_id = state
                    .bridge
                    .register_remux(RemuxSession {
                        upstream_url: media.url,
                        headers,
                        transcode_video_to_h264: request.transcode_video_to_h264,
                        start_position_secs: request.start_position_secs,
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

            let (subtitle_url, subtitle_lang, subtitle_label) = prepare_subtitle_url(&state, core, request.subtitle).await;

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
    let mut guard = state.active_session.lock().await;
    if let Some(session) = guard.take() {
        let _ = session.stop().await;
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
