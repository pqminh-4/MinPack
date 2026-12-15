pub mod apply;
pub mod client;
pub mod error;
pub mod manifest;
pub mod settings;
pub mod verify;

pub use apply::{cleanup_old_update_files, execute_portable_swap, launch_update_apply, update_staging_root};
pub use client::{
    DownloadProgress, check_official_update, check_update_from_urls, download_verified_artifact,
    fetch_and_verify_manifest,
};
pub use error::{UpdateError, UpdateResult};
pub use manifest::{
    ArtifactInfo, CheckOutcome, DEFAULT_MANIFEST_URL, DEFAULT_SIGNATURE_URL, INSTALLED_MARKER_FILE,
    InstallMode, ManifestArtifacts, UpdateManifest, UpdateOffer, detect_install_mode,
    is_newer_version, parse_manifest, select_artifact,
};
pub use settings::{AUTO_CHECK_COOLDOWN_SECS, AppSettings};
pub use verify::{
    ALLOWED_DOWNLOAD_PREFIX, RELEASE_PUBLIC_KEY_HEX, compute_dual_hashes, default_private_key_path,
    decode_hex_32, embedded_public_key, encode_hex, generate_release_keypair, sign_manifest_bytes,
    validate_allowed_download_url, verify_file_integrity, verify_manifest_signature,
};
