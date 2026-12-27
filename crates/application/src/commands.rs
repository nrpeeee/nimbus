//! The command surface shared by every non-Tauri client (dev bridge, Android
//! FFI): `dispatch(core, "home", args_json)`. Names and argument keys match the
//! Tauri commands, so every frontend speaks the same protocol.
//!
//! Platform-specific commands (player engine status, window fullscreen) are
//! handled by each shell before falling back to this.

use crate::{AppCore, AppError, CatalogQuery, ErrorCode, Settings};
use nimbus_domain::{MediaId, MediaType, PlayableRef};
use serde::de::DeserializeOwned;
use serde_json::Value;
use std::sync::Arc;

fn arg<T: DeserializeOwned>(args: &Value, name: &str) -> Result<T, AppError> {
    serde_json::from_value(args.get(name).cloned().unwrap_or(Value::Null)).map_err(|e| AppError::invalid(format!("argument '{name}': {e}")))
}

fn ok<T: serde::Serialize>(v: T) -> Result<Value, AppError> {
    Ok(serde_json::to_value(v).expect("serializes"))
}

/// Run work that waits on the database on the blocking pool.
async fn blocking<T: Send + 'static>(core: &Arc<AppCore>, f: impl FnOnce(&AppCore) -> T + Send + 'static) -> Result<T, AppError> {
    let core = core.clone();
    tokio::task::spawn_blocking(move || f(&core)).await.map_err(|e| AppError::new(ErrorCode::Storage, e.to_string()))
}

pub async fn dispatch(core: &Arc<AppCore>, cmd: &str, a: &Value) -> Result<Value, AppError> {
    match cmd {
        "app_status" => ok(core.status().await?),
        "update_check" => ok(core.check_update(&arg::<String>(a, "manifestUrl")?).await?),
        "settings_get" => ok(core.settings().await?),
        "settings_set" => ok(core.set_settings(arg::<Settings>(a, "settings")?).await?),
        "network_get" => ok(core.network_settings().await?),
        "network_set_hosts" => ok(core.set_approved_hosts(arg(a, "hosts")?).await?),
        "network_approve_host" => ok(core.approve_host(&arg::<String>(a, "host")?).await?),
        "torrent_bind_get" => ok(core.torrent_bind_status().await?),
        "torrent_bind_set" => ok(core.set_torrent_bind(arg(a, "enabled")?, arg(a, "adapter")?).await?),
        "providers_list" => ok(core.list_providers()),
        "provider_preview" => ok(core.preview_provider(&arg::<String>(a, "url")?).await?),
        "provider_install" => ok(core.install_provider(&arg::<String>(a, "url")?).await?),
        "provider_test_jellyfin" => ok(core.provider_test_jellyfin(arg(a, "credentials")?).await?),
        "provider_add_jellyfin" => ok(core.provider_add_jellyfin(arg(a, "credentials")?).await?),
        "provider_remove" => ok(core.remove_provider(&arg::<String>(a, "id")?).await?),
        "provider_set_enabled" => ok(core.set_provider_enabled(&arg::<String>(a, "id")?, arg(a, "enabled")?).await?),
        "provider_move" => ok(core.move_provider(&arg::<String>(a, "id")?, arg(a, "up")?).await?),
        "provider_refresh" => ok(core.refresh_provider(&arg::<String>(a, "id")?).await?),
        "home" => ok(core.home().await?),
        "discover_catalogs" => ok(core.discover_catalogs()),
        "catalog_page" => ok(core.catalog_page(arg::<CatalogQuery>(a, "query")?).await?),
        "search" => ok(core.search(&arg::<String>(a, "query")?).await?),
        "search_history" => ok(core.search_history().await?),
        "search_history_add" => ok(core.search_history_add(&arg::<String>(a, "query")?).await?),
        "search_history_remove" => ok(core.search_history_remove(arg(a, "query")?).await?),
        "details" => {
            let hint: Option<String> = arg(a, "providerHint")?;
            ok(core.details(arg::<MediaType>(a, "mediaType")?, &arg::<MediaId>(a, "id")?, hint.as_deref()).await?)
        }
        "streams" => ok(core.streams(arg::<PlayableRef>(a, "target")?).await?),
        "play" => ok(core
            .play_from(
                &arg::<String>(a, "streamId")?,
                arg::<Option<bool>>(a, "fromStart")?.unwrap_or(false),
                arg::<Option<i64>>(a, "startMs")?,
            )
            .await?),
        "player_play_episode" => ok(core.play_episode(arg(a, "videoId")?).await?),
        "player_prefetch_next" => {
            core.prefetch_next_episode().await;
            ok(())
        }
        "player_state" => ok(core.player_view()),
        "player_cast_target" => ok(core.cast_target()?),
        "player_pause" => ok(core.pause()?),
        "player_resume" => ok(core.resume_playback()?),
        "player_seek" => ok(core.seek(arg(a, "positionMs")?)?),
        "player_seek_by" => ok(core.seek_by(arg(a, "deltaMs")?)?),
        "player_audio" => ok(core.select_audio_track(arg(a, "trackId")?)?),
        "player_subtitle" => ok(core.select_subtitle_track(arg(a, "trackId")?)?),
        "player_sub_delay" => {
            let delay_ms = arg(a, "delayMs")?;
            ok(blocking(core, move |c| c.set_subtitle_delay(delay_ms)).await??)
        }
        "player_volume" => ok(core.set_volume(arg(a, "volume")?)?),
        "player_mute" => ok(core.set_muted(arg(a, "muted")?)?),
        "network_changed" => {
            core.network_changed(arg(a, "online")?);
            ok(())
        }
        "player_stop" => ok(core.stop().await?),
        "library" => ok(core.library().await?),
        "favorite_set" => ok(core.set_favorite(arg(a, "mediaType")?, &arg::<MediaId>(a, "id")?, arg(a, "favorite")?).await?),
        "progress_set_position" => {
            ok(core.set_position(arg(a, "mediaType")?, &arg::<MediaId>(a, "id")?, arg(a, "videoId")?, arg(a, "positionMs")?).await?)
        }
        "watched_set" => {
            ok(core.set_watched(arg(a, "mediaType")?, &arg::<MediaId>(a, "id")?, arg(a, "videoId")?, arg(a, "watched")?).await?)
        }
        "history_remove" => ok(core.remove_from_history(arg(a, "mediaType")?, &arg::<MediaId>(a, "id")?, arg(a, "videoId")?).await?),
        "profiles_list" => ok(core.try_profiles_view_async().await?),
        "profile_select" => ok(core.select_profile(&arg::<String>(a, "id")?, arg(a, "pin")?).await?),
        "profile_create" => ok(core.create_profile(&arg::<String>(a, "name")?, arg(a, "color")?, arg(a, "pin")?).await?),
        "profile_update" => ok(core.update_profile(&arg::<String>(a, "id")?, arg(a, "name")?, arg(a, "color")?).await?),
        "profile_set_pin" => ok(core.set_profile_pin(&arg::<String>(a, "id")?, arg(a, "newPin")?, arg(a, "currentPin")?).await?),
        "profile_delete" => ok(core.delete_profile(&arg::<String>(a, "id")?, arg(a, "pin")?).await?),
        "profile_ask_at_launch" => ok(core.set_ask_at_launch(arg(a, "ask")?).await?),
        "video_choices" => ok(crate::video::video_choices()),
        "player_stats" => ok(core.playback_stats()),
        "addons_backup" => ok(core.addons_backup()),
        "addons_backup_parse" => ok(crate::addon_backup::parse(&arg::<String>(a, "text")?).map_err(AppError::invalid)?),
        "compat_list" => ok(core.compat_entries_async().await),
        "compat_forget" => {
            let codec: String = arg(a, "codec")?;
            blocking(core, move |c| c.forget_compat(&codec)).await?;
            ok(core.compat_entries_async().await)
        }
        "player_audio_delay" => ok(core.set_audio_delay(arg(a, "delayMs")?)?),
        "audio_devices" => ok(core.audio_devices().await),
        "set_audio_capabilities" => {
            core.set_audio_capabilities(arg(a, "capabilities")?);
            ok(())
        }
        "player_subtitle_vobsub" => ok(core
            .add_vobsub(
                &arg::<String>(a, "idxName")?,
                &arg::<String>(a, "idxData")?,
                &arg::<String>(a, "subName")?,
                &arg::<String>(a, "subData")?,
            )
            .await?),
        "player_subtitle_file" => ok(core.add_subtitle_file(&arg::<String>(a, "fileName")?, &arg::<String>(a, "data")?).await?),
        "diagnostics_report" => ok(core.export_diagnostic_report(&arg::<Option<String>>(a, "description")?.unwrap_or_default()).await?),
        "diagnostics_preview" => ok(core.preview_diagnostic_report(&arg::<Option<String>>(a, "description")?.unwrap_or_default()).await?),
        "continue_hide" => ok(core.hide_from_continue_watching(&arg::<MediaId>(a, "id")?).await?),
        "diagnostics_crashes" => ok(core.crash_reports()),
        "diagnostics_clear" => {
            core.clear_crash_reports();
            ok(())
        }
        "sync_status" => ok(core.sync_status().await?),
        "sync_set_server" => ok(core.sync_set_server(&arg::<String>(a, "url")?).await?),
        "sync_sign_in" => ok(core.sync_sign_in(&arg::<String>(a, "method")?).await?),
        "collections_list" => ok(core.collections_list().await?),
        "collection_create" => ok(core.collection_create(&arg::<String>(a, "name")?).await?),
        "collection_delete" => ok(core.collection_delete(&arg::<String>(a, "id")?).await?),
        "collection_toggle_item" => ok(core
            .collection_toggle_item(&arg::<String>(a, "collectionId")?, arg(a, "mediaType")?, &arg::<MediaId>(a, "id")?, arg(a, "summary")?)
            .await?),
        "ratings_list" => ok(core.ratings_list().await?),
        "rating_set" => ok(core.rating_set(arg(a, "mediaType")?, &arg::<MediaId>(a, "id")?, arg(a, "stars")?, arg(a, "summary")?).await?),
        "vault_status" => ok(core.vault_status().await?),
        "vault_generate_pairing_key" => ok(core.vault_generate_pairing_key()?),
        "vault_enable" => ok(core.vault_enable(&arg::<String>(a, "passphrase")?).await?),
        "vault_unlock" => ok(core.vault_unlock(&arg::<String>(a, "passphrase")?).await?),
        "vault_disable" => ok(core.vault_disable().await?),
        "vault_sync_now" => ok(core.vault_sync_now().await?),
        "play_direct" => ok(core.play_direct(&arg::<String>(a, "source")?).await?),
        "sync_cancel_sign_in" => {
            core.sync_cancel_sign_in();
            ok(core.sync_status().await?)
        }
        "sync_now" => ok(core.sync_now().await?),
        "sync_sign_out" => ok(core.sync_sign_out().await?),
        "sync_devices" => ok(core.sync_devices().await?),
        "sync_revoke_device" => ok(core.sync_revoke_device(arg(a, "id")?).await?),
        "sync_delete_cloud_data" => ok(core.sync_delete_cloud_data().await?),
        "connect_status" => ok(core.connect_status().await?),
        "connect_set_enabled" => ok(core.connect_set_enabled(arg(a, "enabled")?).await?),
        "connect_devices" => ok(core.connect_devices().await?),
        "connect_pair_start" => ok(core.connect_pair_start().await?),
        "connect_pair_confirm" => ok(core.connect_pair_confirm(arg(a, "deviceId")?, arg(a, "code")?).await?),
        "connect_unpair" => {
            core.connect_unpair(arg(a, "deviceId")?).await?;
            ok(())
        }
        "connect_handoff" => ok(core.connect_handoff(arg(a, "deviceId")?, arg(a, "request")?).await?),
        "connect_send_action" => ok(core.connect_send_action(arg(a, "deviceId")?, arg(a, "action")?).await?),
        "connect_accept_pending_handoff" => ok(core.connect_accept_pending_handoff(arg(a, "pin")?).await?),
        "connect_dismiss_pending_handoff" => {
            core.connect_dismiss_pending_handoff();
            ok(())
        }
        "connect_clear_remote" => {
            core.connect_clear_remote();
            ok(())
        }
        _ => Err(AppError::new(ErrorCode::NotFound, format!("unknown command '{cmd}'"))),
    }
}
