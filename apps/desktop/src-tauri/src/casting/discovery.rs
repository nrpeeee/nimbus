use crate::casting::{CastDevice, CastError};
use mdns_sd::{ServiceDaemon, ServiceEvent};
use std::collections::HashMap;
use std::sync::Arc;
use tauri::{AppHandle, Emitter};
use tokio::sync::{oneshot, RwLock};

const GOOGLECAST_SERVICE_TYPE: &str = "_googlecast._tcp.local.";
pub const EVENT_DEVICES_UPDATED: &str = "cast://devices-updated";

pub struct DiscoveryController {
    shutdown_tx: Option<oneshot::Sender<()>>,
}

impl DiscoveryController {
    pub fn start(
        app: AppHandle,
        devices: Arc<RwLock<HashMap<String, CastDevice>>>,
    ) -> Result<Self, CastError> {
        let daemon = ServiceDaemon::new()
            .map_err(|e| CastError::Discovery(format!("Failed to start mDNS daemon: {e}")))?;
        let receiver = daemon
            .browse(GOOGLECAST_SERVICE_TYPE)
            .map_err(|e| CastError::Discovery(format!("Failed to browse mDNS service: {e}")))?;

        let (shutdown_tx, mut shutdown_rx) = oneshot::channel::<()>();

        tokio::spawn(async move {
            // Map mDNS fullname -> Cast TXT `id` so ServiceRemoved cleans up reliably
            let mut fullname_to_id: HashMap<String, String> = HashMap::new();

            loop {
                tokio::select! {
                    _ = &mut shutdown_rx => {
                        let _ = daemon.stop_browse(GOOGLECAST_SERVICE_TYPE);
                        let _ = daemon.shutdown();
                        break;
                    }
                    event = receiver.recv_async() => {
                        let Ok(event) = event else { break; };

                        match event {
                            ServiceEvent::ServiceResolved(info) => {
                                let Some(ip) = info
                                    .get_addresses_v4()
                                    .into_iter()
                                    .find(|addr| !addr.is_loopback())
                                else {
                                    continue;
                                };

                                let fullname = info.fullname.clone();

                                let id = info
                                    .txt_properties
                                    .get_property_val_str("id")
                                    .map(ToOwned::to_owned)
                                    .unwrap_or_else(|| fullname.clone());

                                let friendly_name = info
                                    .txt_properties
                                    .get_property_val_str("fn")
                                    .map(ToOwned::to_owned)
                                    .unwrap_or_else(|| "Chromecast".to_string());

                                let model_name = info
                                    .txt_properties
                                    .get_property_val_str("md")
                                    .map(ToOwned::to_owned)
                                    .unwrap_or_else(|| "Cast Device".to_string());

                                let port = match info.port {
                                    0 => 8009,
                                    p => p,
                                };

                                let device = CastDevice {
                                    id: id.clone(),
                                    friendly_name,
                                    model_name,
                                    ip,
                                    port,
                                };

                                fullname_to_id.insert(fullname, id.clone());

                                let snapshot = {
                                    let mut guard = devices.write().await;
                                    guard.insert(id, device);
                                    sorted_devices(&guard)
                                };

                                let _ = app.emit(EVENT_DEVICES_UPDATED, &snapshot);
                            }
                            
                            ServiceEvent::ServiceRemoved(_ty, fullname) => {
                                if let Some(id) = fullname_to_id.remove(&fullname) {
                                    let snapshot = {
                                        let mut guard = devices.write().await;
                                        guard.remove(&id);
                                        sorted_devices(&guard)
                                    };
                                    let _ = app.emit(EVENT_DEVICES_UPDATED, &snapshot);
                                }
                            }
                            _ => {}
                        }
                    }
                }
            }
        });

        Ok(Self {
            shutdown_tx: Some(shutdown_tx),
        })
    }

    pub fn stop(&mut self) {
        if let Some(tx) = self.shutdown_tx.take() {
            let _ = tx.send(());
        }
    }
}

impl Drop for DiscoveryController {
    fn drop(&mut self) {
        self.stop();
    }
}

pub fn sorted_devices(map: &HashMap<String, CastDevice>) -> Vec<CastDevice> {
    let mut list: Vec<CastDevice> = map.values().cloned().collect();
    list.sort_by(|a, b| a.friendly_name.cmp(&b.friendly_name));
    list
}