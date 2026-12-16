use serde::Serialize;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum CoreError {
    #[error("Unsupported or unrecognized archive format: {0}")]
    UnsupportedFormat(String),

    #[error("Password required to open or decrypt this archive")]
    PasswordRequired { headers_encrypted: bool },

    #[error("Incorrect password or corrupted authentication tag")]
    WrongPassword,

    #[error("Keyfile required to unlock this MinPack Vault")]
    KeyfileRequired,

    #[error("Unsupported MinPack Vault format version v{0} (v2 required)")]
    UnsupportedVaultVersion(u16),

    #[error("Encryption is not supported for archive format: {0}")]
    EncryptionUnsupportedForFormat(String),

    #[error("Source and destination archive paths must be different: {0}")]
    SameSourceAndDestination(String),

    #[error("Archive entry not found: {0}")]
    EntryNotFound(u32),

    #[error("Blocked unsafe path traversal (Zip-Slip): {0}")]
    ZipSlipBlocked(String),

    #[error("Potential Zip-Bomb detected: expanded {expanded_bytes} bytes (ratio {ratio:.1}x)")]
    ZipBombDetected { expanded_bytes: u64, ratio: f64 },

    #[error("File exceeds preview memory limit ({size} bytes > {limit} bytes)")]
    PreviewTooLarge { size: u64, limit: usize },

    #[error("Operation cancelled by user")]
    Cancelled,

    #[error("Read-only format: creating or modifying {0} archives is not supported")]
    ReadOnlyFormat(String),

    #[error("Corrupted or invalid archive: {0}")]
    CorruptedArchive(String),

    #[error("Cryptography error: {0}")]
    Crypto(String),

    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),

    #[error("Internal error: {0}")]
    Other(String),
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ErrorPayload {
    pub code: &'static str,
    pub message: String,
    pub headers_encrypted: Option<bool>,
}

impl From<&CoreError> for ErrorPayload {
    fn from(err: &CoreError) -> Self {
        match err {
            CoreError::UnsupportedFormat(_) => Self {
                code: "UNSUPPORTED_FORMAT",
                message: err.to_string(),
                headers_encrypted: None,
            },
            CoreError::PasswordRequired { headers_encrypted } => Self {
                code: "PASSWORD_REQUIRED",
                message: err.to_string(),
                headers_encrypted: Some(*headers_encrypted),
            },
            CoreError::WrongPassword => Self {
                code: "WRONG_PASSWORD",
                message: err.to_string(),
                headers_encrypted: None,
            },
            CoreError::KeyfileRequired => Self {
                code: "KEYFILE_REQUIRED",
                message: err.to_string(),
                headers_encrypted: Some(true),
            },
            CoreError::UnsupportedVaultVersion(_) => Self {
                code: "UNSUPPORTED_VAULT_VERSION",
                message: err.to_string(),
                headers_encrypted: None,
            },
            CoreError::EncryptionUnsupportedForFormat(_) => Self {
                code: "ENCRYPTION_UNSUPPORTED",
                message: err.to_string(),
                headers_encrypted: None,
            },
            CoreError::SameSourceAndDestination(_) => Self {
                code: "SAME_SOURCE_AND_DEST",
                message: err.to_string(),
                headers_encrypted: None,
            },
            CoreError::EntryNotFound(_) => Self {
                code: "ENTRY_NOT_FOUND",
                message: err.to_string(),
                headers_encrypted: None,
            },
            CoreError::ZipSlipBlocked(_) => Self {
                code: "ZIP_SLIP_BLOCKED",
                message: err.to_string(),
                headers_encrypted: None,
            },
            CoreError::ZipBombDetected { .. } => Self {
                code: "ZIP_BOMB_DETECTED",
                message: err.to_string(),
                headers_encrypted: None,
            },
            CoreError::PreviewTooLarge { .. } => Self {
                code: "PREVIEW_TOO_LARGE",
                message: err.to_string(),
                headers_encrypted: None,
            },
            CoreError::Cancelled => Self {
                code: "CANCELLED",
                message: err.to_string(),
                headers_encrypted: None,
            },
            CoreError::ReadOnlyFormat(_) => Self {
                code: "READ_ONLY_FORMAT",
                message: err.to_string(),
                headers_encrypted: None,
            },
            CoreError::CorruptedArchive(_) => Self {
                code: "CORRUPTED_ARCHIVE",
                message: err.to_string(),
                headers_encrypted: None,
            },
            CoreError::Crypto(_) => Self {
                code: "CRYPTO_ERROR",
                message: err.to_string(),
                headers_encrypted: None,
            },
            CoreError::Io(_) => Self {
                code: "IO_ERROR",
                message: err.to_string(),
                headers_encrypted: None,
            },
            CoreError::Other(_) => Self {
                code: "INTERNAL_ERROR",
                message: err.to_string(),
                headers_encrypted: None,
            },
        }
    }
}

pub type CoreResult<T> = Result<T, CoreError>;
