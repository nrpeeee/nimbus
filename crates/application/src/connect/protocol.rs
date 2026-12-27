//! Length-prefixed JSON framing for Nimbus Connect LAN mTLS streams.

use nimbus_sync_protocol::{ConnectCommand, MAX_CONNECT_FRAME_BYTES, RemotePlaybackStatus};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use uuid::Uuid;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PairHello {
    pub device_id: Uuid,
    pub device_name: String,
    pub platform: String,
    /// First message of the key exchange. The pairing code itself is never sent.
    pub request: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PairResult {
    pub accepted: bool,
    pub device_id: Uuid,
    pub device_name: String,
    pub platform: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum LanEnvelope {
    /// How `nimbus-connect/1` paired, sending the code itself. Only recognized so that it can be refused.
    Pair {},
    PairStart {
        hello: PairHello,
    },
    /// Second message from the entering device, on the same connection.
    PairFinish {
        proof: String,
    },
    Command {
        command: ConnectCommand,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum LanReply {
    PairChallenge { reply: String },
    PairResult { result: PairResult },
    Status { status: RemotePlaybackStatus },
    Ok,
    Error { message: String },
}

pub async fn write_frame<W: AsyncWrite + Unpin, T: Serialize>(w: &mut W, msg: &T) -> Result<(), String> {
    let bytes = serde_json::to_vec(msg).map_err(|e| format!("encode error: {e}"))?;
    if bytes.len() > MAX_CONNECT_FRAME_BYTES {
        return Err("frame exceeds maximum size".into());
    }
    let len = (bytes.len() as u32).to_be_bytes();
    w.write_all(&len).await.map_err(|e| format!("write error: {e}"))?;
    w.write_all(&bytes).await.map_err(|e| format!("write error: {e}"))?;
    w.flush().await.map_err(|e| format!("flush error: {e}"))?;
    Ok(())
}

pub async fn read_frame<R: AsyncRead + Unpin, T: DeserializeOwned>(r: &mut R) -> Result<T, String> {
    let mut len_buf = [0u8; 4];
    r.read_exact(&mut len_buf).await.map_err(|e| format!("read error: {e}"))?;
    let len = u32::from_be_bytes(len_buf) as usize;
    if len == 0 || len > MAX_CONNECT_FRAME_BYTES {
        return Err("invalid frame size".into());
    }
    let mut buf = vec![0u8; len];
    r.read_exact(&mut buf).await.map_err(|e| format!("read error: {e}"))?;
    serde_json::from_slice(&buf).map_err(|e| format!("decode error: {e}"))
}
