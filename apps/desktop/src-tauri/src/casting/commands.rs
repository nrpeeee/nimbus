use crate::casting::cast_client::{CastSessionHandle, StandardLoadParams};
use crate::casting::discovery::{sorted_devices, DiscoveryController};
use crate::casting::media_bridge::StreamSession;
use crate::casting::{CastDevice, CastError, CastMediaRequest, CastSource, CastState};
use std::collections::HashMap;
use tauri::{AppHandle, State};

pub async fn start_cast_discovery(
    app: AppHandle,
    state: State<'_, CastState>,
) -> Result<(), CastError> {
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
    device_id: String,
    request: CastMediaRequest,
) -> Result<(), CastError> {
    let original_request = request.clone();
    let device = {
        let guard = state.devices.read().await;
        guard
            .get(&device_id)
            .cloned()
            .ok_or_else(|| CastError::DeviceNotFound(device_id.clone()))?
    };

    tracing::info!(device = %device.friendly_name, source = match &request.source { CastSource::DirectUrl { .. } => "direct url", CastSource::LocalTorrentStream { .. } => "torrent stream", CastSource::YouTube { .. } => "youtube" }, title = ?request.title, "cast: load requested");

    // Reuse existing session if already connected to the same device; otherwise connect fresh
    let mut session_guard = state.active_session.lock().await;
    let needs_reconnect = session_guard
        .as_ref()
        .map(|s| s.device.id != device.id)
        .unwrap_or(true);

    if needs_reconnect {
        *session_guard = None;
        let new_session = CastSessionHandle::connect(
            app.clone(),
            device.clone(),
            state.trust_anchors.clone(),
        )
        .await?;
        *session_guard = Some(new_session);
    }

    let session = session_guard.as_ref().ok_or(CastError::NoActiveSession)?;
    state.bridge.clear_sessions().await;
    *state.active_remux.lock().await = None;
    let ffmpeg_available = state.bridge.is_ffmpeg_available();
    session.set_time_offset(0.0).await;

    match request.source {
        CastSource::YouTube { video_id } => {
            session.load_youtube(&app, &video_id).await?;
        }
        CastSource::LocalTorrentStream { local_stream_url } => {
            let should_remux = request.use_ffmpeg_remux
                || ((request.prefer_ffmpeg_remux || is_mkv_url(&local_stream_url)) && ffmpeg_available);

            let (playback_url, content_type, start_time) = if should_remux {
                let remux_id = state
                    .bridge
                    .register_remux(crate::casting::media_bridge::RemuxSession {
                        upstream_url: local_stream_url,
                        headers: HashMap::new(),
                        transcode_video_to_h264: request.transcode_video_to_h264,
                        start_position_secs: request.start_position_secs,
                    })
                    .await?;
                *state.active_remux.lock().await = Some(crate::casting::ActiveRemuxContext {
                    device_id: device.id.clone(),
                    request: original_request,
                });
                // The TV counts from where FFmpeg starts, so show its time from there.
                session.set_time_offset(request.start_position_secs.unwrap_or(0.0)).await;
                // FFmpeg already applied `-ss` on its input, so the receiver starts at 0.
                (state.bridge.remux_url_for(device.ip, &remux_id)?, "video/mp4".to_string(), None)
            } else {
                let ct = request
                    .content_type
                    .unwrap_or_else(|| infer_mime_type(&local_stream_url));
                let stream_session_id = state
                    .bridge
                    .register_stream(StreamSession {
                        upstream_url: local_stream_url,
                        headers: HashMap::new(),
                        content_type: Some(ct.clone()),
                    })
                    .await;
                (state.bridge.stream_url_for(device.ip, &stream_session_id)?, ct, request.start_position_secs)
            };

            let (subtitle_url, subtitle_lang, subtitle_label) =
                prepare_subtitle_url(&state, device.ip, request.subtitle).await?;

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
        CastSource::DirectUrl {
            url,
            headers,
            force_proxy,
        } => {
            let should_remux = request.use_ffmpeg_remux
                || ((request.prefer_ffmpeg_remux || is_mkv_url(&url)) && ffmpeg_available);

            let (playback_url, content_type, start_time) = if should_remux {
                let remux_id = state
                    .bridge
                    .register_remux(crate::casting::media_bridge::RemuxSession {
                        upstream_url: url,
                        headers,
                        transcode_video_to_h264: request.transcode_video_to_h264,
                        start_position_secs: request.start_position_secs,
                    })
                    .await?;
                *state.active_remux.lock().await = Some(crate::casting::ActiveRemuxContext {
                    device_id: device.id.clone(),
                    request: original_request,
                });
                // The TV counts from where FFmpeg starts, so show its time from there.
                session.set_time_offset(request.start_position_secs.unwrap_or(0.0)).await;
                (state.bridge.remux_url_for(device.ip, &remux_id)?, "video/mp4".to_string(), None)
            } else {
                let ct = request
                    .content_type
                    .unwrap_or_else(|| infer_mime_type(&url));
                let resolved_url = if force_proxy || !headers.is_empty() || is_loopback_url(&url) {
                    let stream_session_id = state
                        .bridge
                        .register_stream(StreamSession {
                            upstream_url: url,
                            headers,
                            content_type: Some(ct.clone()),
                        })
                        .await;
                    state.bridge.stream_url_for(device.ip, &stream_session_id)?
                } else {
                    url
                };
                (resolved_url, ct, request.start_position_secs)
            };

            let (subtitle_url, subtitle_lang, subtitle_label) =
                prepare_subtitle_url(&state, device.ip, request.subtitle).await?;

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

pub async fn cast_seek(
    app: AppHandle,
    state: State<'_, CastState>,
    position_secs: f64,
) -> Result<(), CastError> {
    // A remuxed stream can't be scrubbed on the TV: start FFmpeg again at the new position.
    let remux_ctx = state.active_remux.lock().await.clone();
    if let Some(mut ctx) = remux_ctx {
        ctx.request.start_position_secs = Some(position_secs);
        return cast_load_media(app, state, ctx.device_id, ctx.request).await;
    }

    let guard = state.active_session.lock().await;
    let session = guard.as_ref().ok_or(CastError::NoActiveSession)?;
    tracing::info!(position_secs, "cast: seek");
    session.seek(position_secs).await
}

pub async fn cast_set_volume(
    state: State<'_, CastState>,
    level: f32,
    muted: bool,
) -> Result<(), CastError> {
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
    state.bridge.clear_sessions().await;
    Ok(())
}

async fn prepare_subtitle_url(
    state: &CastState,
    device_ip: std::net::Ipv4Addr,
    subtitle: Option<crate::casting::SubtitleTrackRequest>,
) -> Result<(Option<String>, String, String), CastError> {
    let Some(track) = subtitle else {
        return Ok((None, "en".to_string(), "Subtitles".to_string()));
    };

    let lang = track.language.clone();
    let label = track.label.clone();
    let sub_id = state.bridge.register_subtitle(track).await;
    let url = state.bridge.subtitle_url_for(device_ip, &sub_id)?;

    Ok((Some(url), lang, label))
}

fn is_loopback_url(url: &str) -> bool {
    url.starts_with("http://127.0.0.1") || url.starts_with("http://localhost")
}

fn is_mkv_url(url: &str) -> bool {
    url.split('?')
        .next()
        .unwrap_or(url)
        .to_ascii_lowercase()
        .ends_with(".mkv")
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