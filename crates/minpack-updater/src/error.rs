use thiserror::Error;

#[derive(Debug, Error)]
pub enum UpdateError {
    #[error("Network error while contacting update server: {0}")]
    Network(String),

    #[error("Invalid update manifest JSON: {0}")]
    InvalidManifest(String),

    #[error("Update manifest expired at {0} (freeze-attack protection)")]
    ManifestExpired(String),

    #[error(
        "Current version {current} is below minimum supported auto-update version {minimum}; manual install required"
    )]
    VersionUnsupported { current: String, minimum: String },

    #[error("Ed25519 signature verification failed: {0}")]
    SignatureInvalid(String),

    #[error("Blocked disallowed URL (must originate from official HTTPS GitHub repository): {0}")]
    DisallowedUrl(String),

    #[error("Download integrity verification failed ({kind}): expected {expected}, got {actual}")]
    IntegrityMismatch {
        kind: &'static str,
        expected: String,
        actual: String,
    },

    #[error("No compatible release artifact found for install mode {0}")]
    NoCompatibleArtifact(String),

    #[error("Update cancelled by user")]
    Cancelled,

    #[error("Update apply/swap failed: {0}")]
    ApplyFailed(String),

    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
}

pub type UpdateResult<T> = Result<T, UpdateError>;
