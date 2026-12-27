//! Local storage for Nimbus Connect paired-device Ed25519 certificate pins.
//!
//! Device pins are strictly local to this device and never synced through the
//! account sync server.

use super::{Result, Store, now};
use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PairedDeviceRow {
    pub device_id: String,
    pub device_name: String,
    pub platform: String,
    pub cert_fingerprint: String,
    pub paired_at: String,
    pub last_seen_at: String,
}

impl Store {
    pub fn list_paired_devices(&self) -> Result<Vec<PairedDeviceRow>> {
        let mut st = self.conn.prepare(
            "SELECT device_id, device_name, platform, cert_fingerprint, paired_at, last_seen_at
             FROM connect_paired_devices ORDER BY device_name COLLATE NOCASE, device_id",
        )?;
        let rows = st.query_map([], |r| {
            Ok(PairedDeviceRow {
                device_id: r.get(0)?,
                device_name: r.get(1)?,
                platform: r.get(2)?,
                cert_fingerprint: r.get(3)?,
                paired_at: r.get(4)?,
                last_seen_at: r.get(5)?,
            })
        })?;
        rows.collect::<std::result::Result<Vec<_>, _>>().map_err(Into::into)
    }

    pub fn get_paired_device(&self, device_id: &str) -> Result<Option<PairedDeviceRow>> {
        self.conn
            .query_row(
                "SELECT device_id, device_name, platform, cert_fingerprint, paired_at, last_seen_at
                 FROM connect_paired_devices WHERE device_id = ?1",
                params![device_id],
                |r| {
                    Ok(PairedDeviceRow {
                        device_id: r.get(0)?,
                        device_name: r.get(1)?,
                        platform: r.get(2)?,
                        cert_fingerprint: r.get(3)?,
                        paired_at: r.get(4)?,
                        last_seen_at: r.get(5)?,
                    })
                },
            )
            .optional()
            .map_err(Into::into)
    }

    pub fn upsert_paired_device(&mut self, row: &PairedDeviceRow) -> Result<()> {
        let ts = now();
        let paired_at = if row.paired_at.is_empty() { ts.as_str() } else { row.paired_at.as_str() };
        let last_seen = if row.last_seen_at.is_empty() { ts.as_str() } else { row.last_seen_at.as_str() };
        self.conn.execute(
            "INSERT INTO connect_paired_devices (device_id, device_name, platform, cert_fingerprint, paired_at, last_seen_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)
             ON CONFLICT(device_id) DO UPDATE SET
               device_name = excluded.device_name,
               platform = excluded.platform,
               cert_fingerprint = excluded.cert_fingerprint,
               last_seen_at = excluded.last_seen_at",
            params![row.device_id, row.device_name, row.platform, row.cert_fingerprint, paired_at, last_seen],
        )?;
        Ok(())
    }

    pub fn touch_paired_device(&mut self, device_id: &str, device_name: &str, platform: &str) -> Result<()> {
        self.conn.execute(
            "UPDATE connect_paired_devices SET device_name = ?2, platform = ?3, last_seen_at = ?4 WHERE device_id = ?1",
            params![device_id, device_name, platform, now()],
        )?;
        Ok(())
    }

    pub fn remove_paired_device(&mut self, device_id: &str) -> Result<bool> {
        let n = self.conn.execute("DELETE FROM connect_paired_devices WHERE device_id = ?1", params![device_id])?;
        Ok(n > 0)
    }

    pub fn paired_device_by_fingerprint(&self, cert_fingerprint: &str) -> Result<Option<PairedDeviceRow>> {
        let fp = cert_fingerprint.to_ascii_lowercase();
        self.conn
            .query_row(
                "SELECT device_id, device_name, platform, cert_fingerprint, paired_at, last_seen_at
                 FROM connect_paired_devices WHERE lower(cert_fingerprint) = ?1",
                params![fp],
                |r| {
                    Ok(PairedDeviceRow {
                        device_id: r.get(0)?,
                        device_name: r.get(1)?,
                        platform: r.get(2)?,
                        cert_fingerprint: r.get(3)?,
                        paired_at: r.get(4)?,
                        last_seen_at: r.get(5)?,
                    })
                },
            )
            .optional()
            .map_err(Into::into)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn upgrading_forgets_pairings_made_by_sending_the_code() {
        let path = std::env::temp_dir().join(format!("nimbus-repair-{}.db", uuid::Uuid::new_v4()));
        drop(Store::open(&path).unwrap());
        // Put it back to schema 6, holding a pairing.
        let c = rusqlite::Connection::open(&path).unwrap();
        c.execute_batch(
            "INSERT INTO connect_paired_devices (device_id, device_name, platform, cert_fingerprint, paired_at, last_seen_at)
             VALUES ('d', 'TV', 'android-tv', 'ab', '', '');
             PRAGMA user_version = 6;",
        )
        .unwrap();
        drop(c);
        assert!(Store::open(&path).unwrap().list_paired_devices().unwrap().is_empty());
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn paired_devices_crud_and_fingerprint_lookup() {
        let mut s = Store::open_in_memory().unwrap();
        assert_eq!(s.schema_version().unwrap(), 7);
        assert!(s.list_paired_devices().unwrap().is_empty());

        let row = PairedDeviceRow {
            device_id: "11111111-1111-1111-1111-111111111111".into(),
            device_name: "Living room TV".into(),
            platform: "android-tv".into(),
            cert_fingerprint: "ab".repeat(32),
            paired_at: String::new(),
            last_seen_at: String::new(),
        };
        s.upsert_paired_device(&row).unwrap();
        let list = s.list_paired_devices().unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].device_name, "Living room TV");
        assert!(!list[0].paired_at.is_empty());

        let by_fp = s.paired_device_by_fingerprint(&"AB".repeat(32)).unwrap().unwrap();
        assert_eq!(by_fp.device_id, row.device_id);

        s.touch_paired_device(&row.device_id, "Bedroom TV", "android-tv").unwrap();
        assert_eq!(s.get_paired_device(&row.device_id).unwrap().unwrap().device_name, "Bedroom TV");

        assert!(s.remove_paired_device(&row.device_id).unwrap());
        assert!(!s.remove_paired_device(&row.device_id).unwrap());
        assert!(s.list_paired_devices().unwrap().is_empty());
    }
}
