//! Ephemeral, zero-DB-churn in-memory presence and command relay for Nimbus Connect.
//!
//! * Devices connect via `GET /v1/presence/stream` (SSE), authenticated by the
//!   existing OIDC JWT + `X-Nimbus-Device` header (revoked/unknown devices are
//!   rejected by `OnDevice`).
//! * Commands are posted to `POST /v1/presence/command`, validated strictly
//!   against `nimbus_sync_protocol::ConnectCommand::validate` (blocking raw
//!   URLs, oversized fields, and invalid bounds), and delivered ONLY to a
//!   target device owned by the SAME authenticated `user_id`.
//! * Nothing is persisted to PostgreSQL. Disconnecting drops the entry.

use nimbus_sync_protocol::{ConnectCommand, InvalidConnectMessage, PresenceDevice, PresenceEvent};
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use tokio::sync::{RwLock, mpsc};
use uuid::Uuid;

const DEVICE_CHANNEL_CAP: usize = 32;
const MAX_DEVICES_PER_USER: usize = 32;

struct OnlineDevice {
    conn_id: u64,
    info: PresenceDevice,
    tx: mpsc::Sender<PresenceEvent>,
}

/// In-memory hub mapping `user_id -> (device_id -> OnlineDevice)`.
#[derive(Default)]
pub struct PresenceHub {
    next_conn_id: AtomicU64,
    users: RwLock<HashMap<Uuid, HashMap<Uuid, OnlineDevice>>>,
}

impl PresenceHub {
    pub fn new() -> Self {
        Self::default()
    }

    /// Register an online device SSE connection. Returns `(conn_id, receiver)`
    /// and notifies all online devices belonging to `user_id` of the updated roster.
    pub async fn connect(
        &self,
        user_id: Uuid,
        device_id: Uuid,
        name: String,
        platform: String,
    ) -> Option<(u64, mpsc::Receiver<PresenceEvent>)> {
        let conn_id = self.next_conn_id.fetch_add(1, Ordering::Relaxed) + 1;
        let (tx, rx) = mpsc::channel(DEVICE_CHANNEL_CAP);
        let mut users = self.users.write().await;
        let map = users.entry(user_id).or_default();
        if !map.contains_key(&device_id) && map.len() >= MAX_DEVICES_PER_USER {
            return None;
        }
        map.insert(device_id, OnlineDevice { conn_id, info: PresenceDevice { device_id, name, platform }, tx });
        Self::broadcast_devices(map);
        Some((conn_id, rx))
    }

    /// Remove a connection only if it is still the active connection for `device_id`.
    pub async fn disconnect(&self, user_id: Uuid, device_id: Uuid, conn_id: u64) {
        let mut users = self.users.write().await;
        let Some(map) = users.get_mut(&user_id) else { return };
        if map.get(&device_id).is_some_and(|d| d.conn_id == conn_id) {
            map.remove(&device_id);
            if map.is_empty() {
                users.remove(&user_id);
            } else {
                Self::broadcast_devices(map);
            }
        }
    }

    /// Immediately evict a revoked device so its SSE stream terminates.
    pub async fn disconnect_device(&self, user_id: Uuid, device_id: Uuid) {
        let mut users = self.users.write().await;
        let Some(map) = users.get_mut(&user_id) else { return };
        if map.remove(&device_id).is_some() {
            if map.is_empty() {
                users.remove(&user_id);
            } else {
                Self::broadcast_devices(map);
            }
        }
    }

    /// Relay a validated command to `target_device_id` belonging to the SAME `user_id`.
    /// Returns `Ok(true)` if delivered, `Ok(false)` if the target is offline.
    pub async fn send_command(
        &self,
        user_id: Uuid,
        from_device_id: Uuid,
        target_device_id: Uuid,
        command: ConnectCommand,
    ) -> Result<bool, InvalidConnectMessage> {
        command.validate()?;
        let users = self.users.read().await;
        let Some(map) = users.get(&user_id) else { return Ok(false) };
        let Some(target) = map.get(&target_device_id) else { return Ok(false) };
        let from_device_name = map.get(&from_device_id).map(|d| d.info.name.clone()).unwrap_or_else(|| "Nimbus".into());
        let event = PresenceEvent::Command { from_device_id, from_device_name, command: Box::new(command) };
        Ok(target.tx.try_send(event).is_ok())
    }

    fn broadcast_devices(map: &HashMap<Uuid, OnlineDevice>) {
        let mut devices: Vec<PresenceDevice> = map.values().map(|d| d.info.clone()).collect();
        devices.sort_by(|a, b| a.name.cmp(&b.name).then_with(|| a.device_id.cmp(&b.device_id)));
        let ev = PresenceEvent::Devices { devices };
        for d in map.values() {
            let _ = d.tx.try_send(ev.clone());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nimbus_sync_protocol::{HandoffRequest, RemoteAction};

    #[tokio::test]
    async fn presence_hub_isolates_users_and_handles_reconnects() {
        let hub = PresenceHub::new();
        let user_a = Uuid::new_v4();
        let user_b = Uuid::new_v4();
        let dev_a1 = Uuid::new_v4();
        let dev_a2 = Uuid::new_v4();
        let dev_b1 = Uuid::new_v4();

        let (c1, mut rx1) = hub.connect(user_a, dev_a1, "Laptop".into(), "windows".into()).await.unwrap();
        let (c2, mut rx2) = hub.connect(user_a, dev_a2, "Living TV".into(), "android-tv".into()).await.unwrap();
        let (_cb, mut rxb) = hub.connect(user_b, dev_b1, "Other User TV".into(), "android-tv".into()).await.unwrap();

        // Both user A devices learn about each other; user B only sees itself.
        let _ = rx1.recv().await.unwrap(); // initial [Laptop]
        let ev = rx1.recv().await.unwrap();
        match ev {
            PresenceEvent::Devices { devices } => assert_eq!(devices.len(), 2),
            other => panic!("expected Devices, got {other:?}"),
        }
        match rxb.recv().await.unwrap() {
            PresenceEvent::Devices { devices } => assert_eq!(devices.len(), 1),
            other => panic!("expected Devices, got {other:?}"),
        }

        // Same-user command delivery succeeds.
        assert!(hub.send_command(user_a, dev_a1, dev_a2, ConnectCommand::Action { action: RemoteAction::Pause }).await.unwrap());
        let _ = rx2.recv().await.unwrap(); // initial roster
        match rx2.recv().await.unwrap() {
            PresenceEvent::Command { from_device_id, from_device_name, command } => {
                assert_eq!(from_device_id, dev_a1);
                assert_eq!(from_device_name, "Laptop");
                assert_eq!(*command, ConnectCommand::Action { action: RemoteAction::Pause });
            }
            other => panic!("expected Command, got {other:?}"),
        }

        // Cross-user command delivery MUST return false (target invisible).
        assert!(!hub.send_command(user_a, dev_a1, dev_b1, ConnectCommand::Action { action: RemoteAction::Stop }).await.unwrap());
        assert!(rxb.try_recv().is_err());

        // Raw URL inside HandoffRequest is rejected at the relay boundary.
        let bad = ConnectCommand::Handoff {
            request: HandoffRequest {
                profile_id: "default".into(),
                target: serde_json::from_value(serde_json::json!({
                    "mediaType": "movie",
                    "id": "imdb:tt0111161",
                    "videoId": null
                }))
                .unwrap(),
                provider_hint: Some("https://evil.example/video.mp4".into()),
                binge_group: None,
                position_ms: 0,
                audio_lang: None,
                subtitle_lang: None,
                sub_delay_ms: None,
                handoff_id: None,
            },
        };
        assert!(hub.send_command(user_a, dev_a1, dev_a2, bad).await.is_err());

        // Stale disconnect does NOT remove a newer connection for the same device.
        let (c1_new, _rx1_new) = hub.connect(user_a, dev_a1, "Laptop".into(), "windows".into()).await.unwrap();
        assert_ne!(c1, c1_new);
        hub.disconnect(user_a, dev_a1, c1).await;
        assert!(hub.send_command(user_a, dev_a2, dev_a1, ConnectCommand::Ping).await.unwrap());

        // Revocation evicts immediately.
        hub.disconnect_device(user_a, dev_a2).await;
        assert!(!hub.send_command(user_a, dev_a1, dev_a2, ConnectCommand::Ping).await.unwrap());
        hub.disconnect(user_a, dev_a2, c2).await;
    }
}
