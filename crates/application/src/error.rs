use nimbus_provider_api::ProviderError;
use nimbus_security::{IpClass, SecurityError};
use serde::Serialize;

/// The one error type the UI sees. `code` is stable and machine-readable;
/// `message` is safe to display (no tokens or query strings).
#[derive(Debug, Clone, Serialize, thiserror::Error)]
#[serde(rename_all = "camelCase")]
#[error("{message}")]
pub struct AppError {
    pub code: ErrorCode,
    pub message: String,
    /// For `LocalNeedsApproval`: the `host:port` the user can choose to allow.
    pub host: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum ErrorCode {
    Invalid,
    NotFound,
    Network,
    Blocked,
    LocalNeedsApproval,
    Provider,
    Player,
    Storage,
}

impl AppError {
    pub fn new(code: ErrorCode, message: impl Into<String>) -> Self {
        Self { code, message: message.into(), host: None }
    }
    pub fn invalid(m: impl Into<String>) -> Self {
        Self::new(ErrorCode::Invalid, m)
    }
    pub fn not_found(m: impl Into<String>) -> Self {
        Self::new(ErrorCode::NotFound, m)
    }
}

impl From<SecurityError> for AppError {
    fn from(e: SecurityError) -> Self {
        let code = match &e {
            SecurityError::DestinationBlocked {
                class: IpClass::Loopback | IpClass::Private | IpClass::LinkLocal | IpClass::SharedAddressSpace,
                host,
            } => {
                return Self { code: ErrorCode::LocalNeedsApproval, message: e.to_string(), host: Some(host.clone()) };
            }
            SecurityError::DestinationBlocked { .. }
            | SecurityError::HostBlocked(_)
            | SecurityError::SchemeNotAllowed(_)
            | SecurityError::CredentialsInUrl => ErrorCode::Blocked,
            SecurityError::InvalidUrl(_) | SecurityError::InvalidHeader(_) => ErrorCode::Invalid,
            SecurityError::HttpStatus { status: 404, .. } => ErrorCode::NotFound,
            SecurityError::Decode(_) | SecurityError::ResponseTooLarge { .. } => ErrorCode::Provider,
            _ => ErrorCode::Network,
        };
        Self::new(code, e.to_string())
    }
}

impl From<ProviderError> for AppError {
    fn from(e: ProviderError) -> Self {
        match e {
            ProviderError::Network(s) => s.into(),
            other => Self::new(ErrorCode::Provider, other.to_string()),
        }
    }
}

impl From<nimbus_local_store::StoreError> for AppError {
    fn from(e: nimbus_local_store::StoreError) -> Self {
        Self::new(ErrorCode::Storage, e.to_string())
    }
}

impl From<nimbus_playback::PlayerError> for AppError {
    fn from(e: nimbus_playback::PlayerError) -> Self {
        Self::new(ErrorCode::Player, e.to_string())
    }
}

impl From<nimbus_domain::DomainError> for AppError {
    fn from(e: nimbus_domain::DomainError) -> Self {
        Self::invalid(e.to_string())
    }
}

pub type AppResult<T> = Result<T, AppError>;
