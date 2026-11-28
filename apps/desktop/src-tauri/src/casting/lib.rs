pub mod casting;

use casting::commands::{
    cast_load_media, cast_pause, cast_play, cast_seek, cast_set_volume, cast_stop,
    get_cast_devices, start_cast_discovery, stop_cast_discovery,
};
use casting::CastState;
use tauri::Manager;

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .setup(|app| {
            let cast_state = tauri::async_runtime::block_on(CastState::new())
                .expect("Failed to initialize Chromecast subsystem");
            app.manage(cast_state);
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            start_cast_discovery,
            stop_cast_discovery,
            get_cast_devices,
            cast_load_media,
            cast_play,
            cast_pause,
            cast_seek,
            cast_set_volume,
            cast_stop,
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}

tauri::Builder::default()
    // ... setup & invoke_handler ...
    .build(tauri::generate_context!())
    .expect("error while building tauri application")
    .run(|app_handle, event| {
        if let tauri::RunEvent::Exit = event {
            if let Some(cast_state) = app_handle.try_state::<CastState>() {
                tauri::async_runtime::block_on(async {
                    if let Some(session) = cast_state.active_session.lock().await.take() {
                        let _ = session.stop().await;
                    }
                    if let Some(mut disc) = cast_state.discovery.lock().await.take() {
                        disc.stop();
                    }
                });
            }
        }
    });