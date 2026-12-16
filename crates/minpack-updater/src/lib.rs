pub mod apply;
pub mod client;
pub mod error;
pub mod manifest;
pub mod settings;
pub mod verify;

pub use apply::{
    UPDATE_BACKUP_MARKER, cleanup_old_update_files, create_private_staging_dir,
    execute_portable_swap, launch_update_apply, update_staging_root,
};
pub use client::{
    DownloadProgress, check_official_update, check_update_from_urls, download_verified_artifact,
    fetch_and_verify_manifest,
};
pub use error::{UpdateError, UpdateResult};
pub use manifest::{
    ArtifactInfo, CheckOutcome, DEFAULT_MANIFEST_URL, DEFAULT_SIGNATURE_URL, INSTALLED_MARKER_FILE,
    InstallMode, MANIFEST_SCHEMA_VERSION, ManifestArtifacts, SelectedArtifact, UpdateManifest,
    UpdateOffer, check_min_supported_version, detect_install_mode, is_newer_version,
    parse_manifest, parse_manifest_at, select_artifact, semver_equal,
};
pub use settings::{
    AUTO_CHECK_COOLDOWN_SECS, AppSettings, MAX_RECENT_ARCHIVES, SETTINGS_SCHEMA_VERSION,
};
pub use verify::{
    ALLOWED_DOWNLOAD_PREFIX, ALLOWED_MANIFEST_PREFIX, ALLOWED_REDIRECT_HOSTS,
    ALLOWED_RELEASE_PAGE_PREFIX, MANIFEST_SIG_DOMAIN, RELEASE_KEY_ID, RELEASE_PUBLIC_KEY_HEX,
    RELEASE_PUBLIC_KEYS, compute_dual_hashes, decode_hex_32, default_private_key_path,
    embedded_public_key, embedded_public_keyring, encode_hex, generate_release_keypair,
    public_key_hex_from_private_key, sign_manifest_bytes, validate_allowed_download_url,
    validate_allowed_manifest_url, validate_allowed_redirect_url, validate_allowed_release_url,
    verify_file_integrity, verify_manifest_signature, verify_manifest_signature_with_keyring,
};
