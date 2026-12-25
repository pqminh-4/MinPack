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

pub type CoreResult<T> = Result<T, CoreError>;
