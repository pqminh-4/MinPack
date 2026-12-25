//! Update manifest schema v2 (`latest.json`), SemVer comparison, typed artifact selection,
//! and Windows InstallMode detection.

use crate::error::{UpdateError, UpdateResult};
use chrono::{DateTime, Utc};
use semver::Version;
use serde::{Deserialize, Serialize};
use std::path::Path;

pub const MANIFEST_SCHEMA_VERSION: u32 = 2;
pub const DEFAULT_MANIFEST_URL: &str =
    "https://github.com/pqminh-4/MinPack/releases/latest/download/latest.json";
pub const DEFAULT_SIGNATURE_URL: &str =
    "https://github.com/pqminh-4/MinPack/releases/latest/download/latest.json.sig";
pub use minpack_shared::INSTALLED_MARKER_FILE;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum InstallMode {
    /// Installed via `MinPack_X.Y.Z_x64-setup.exe` in `%LOCALAPPDATA%\Programs\MinPack`
    InstalledSetup,
    /// Portable folder containing `MinPack.exe` alongside `mpk.exe` or `minpack_shell_win.dll`
    PortableSuite,
    /// Standalone single `MinPack.exe` GUI binary
    PortableSingleExe,
    /// Standalone single `mpk.exe` CLI binary
    PortableSingleCli,
}

impl InstallMode {
    pub fn label_vi(self) -> &'static str {
        match self {
            Self::InstalledSetup => "Bản cài đặt Windows (Setup 0-UAC)",
            Self::PortableSuite => "Bộ Portable đầy đủ (ZIP Suite)",
            Self::PortableSingleExe => "Bản Portable GUI 1 tệp (.exe)",
            Self::PortableSingleCli => "Bản CLI độc lập (mpk.exe)",
        }
    }

    pub fn label_en(self) -> &'static str {
        match self {
            Self::InstalledSetup => "Windows Installed (0-UAC Setup)",
            Self::PortableSuite => "Portable Suite (ZIP Bundle)",
            Self::PortableSingleExe => "Portable Single GUI EXE",
            Self::PortableSingleCli => "Standalone CLI (mpk.exe)",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ArtifactInfo {
    pub url: String,
    pub file_name: String,
    pub sha256: String,
    pub blake3: String,
    pub size_bytes: u64,
}

/// Strictly typed artifact selection so `launch_update_apply` can NEVER mismatch formats
/// (e.g. overwriting `MinPack.exe` with a `.zip`).
#[derive(Debug, Clone)]
pub enum SelectedArtifact {
    SetupExe(ArtifactInfo),
    PortableZip(ArtifactInfo),
    SingleGuiExe(ArtifactInfo),
    SingleCliExe(ArtifactInfo),
}

impl SelectedArtifact {
    pub fn info(&self) -> &ArtifactInfo {
        match self {
            Self::SetupExe(a)
            | Self::PortableZip(a)
            | Self::SingleGuiExe(a)
            | Self::SingleCliExe(a) => a,
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ManifestArtifacts {
    pub windows_x64_setup: Option<ArtifactInfo>,
    pub windows_x64_portable_zip: Option<ArtifactInfo>,
    pub windows_x64_portable_exe: Option<ArtifactInfo>,
    pub windows_x64_cli_exe: Option<ArtifactInfo>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateManifest {
    pub schema_version: u32,
    #[serde(default)]
    pub key_id: String,
    pub version: String,
    pub published_at: String,
    /// Mandatory RFC 3339 expiration timestamp (anti-freeze protection).
    pub expires_at: String,
    #[serde(default)]
    pub min_supported_version: Option<String>,
    pub release_url: String,
    #[serde(default)]
    pub notes_vi: String,
    #[serde(default)]
    pub notes_en: String,
    pub artifacts: ManifestArtifacts,
}

#[derive(Debug, Clone)]
pub struct UpdateOffer {
    pub current_version: String,
    pub manifest: UpdateManifest,
    pub install_mode: InstallMode,
    pub selected: SelectedArtifact,
    pub artifact: ArtifactInfo,
    pub signature_verified: bool,
}

#[derive(Debug, Clone)]
#[allow(clippy::large_enum_variant)]
pub enum CheckOutcome {
    UpToDate { current_version: String },
    Skipped { version: String },
    UpdateAvailable(UpdateOffer),
}

/// Auto-detects whether the running executable is in Installed, Portable Suite,
/// Standalone GUI EXE, or Standalone CLI EXE mode.
pub fn detect_install_mode(current_exe: &Path) -> InstallMode {
    let exe_name = current_exe
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("");
    let is_cli_binary =
        exe_name.eq_ignore_ascii_case("mpk.exe") || exe_name.eq_ignore_ascii_case("mpk");

    let Some(dir) = current_exe.parent() else {
        return if is_cli_binary {
            InstallMode::PortableSingleCli
        } else {
            InstallMode::PortableSingleExe
        };
    };

    if dir.join(INSTALLED_MARKER_FILE).exists() {
        return InstallMode::InstalledSetup;
    }

    if let Ok(local_app_data) = std::env::var("LOCALAPPDATA") {
        let installed_root = Path::new(&local_app_data).join("Programs").join("MinPack");
        if paths_match_normalized(dir, &installed_root) {
            return InstallMode::InstalledSetup;
        }
    }

    let is_shared_user_dir = is_shared_download_or_desktop_dir(dir);
    let has_suite_marker = dir.join("minpack_shell_win.dll").exists()
        || dir.join("AppxManifest.xml").exists()
        || dir.join(".minpack-portable").exists();

    if is_cli_binary {
        // Standalone `mpk.exe` must NOT trigger PortableSuite in shared dirs like Downloads\
        // just because `MinPack.exe` was also downloaded there!
        if has_suite_marker || (!is_shared_user_dir && dir.join("MinPack.exe").exists()) {
            InstallMode::PortableSuite
        } else {
            InstallMode::PortableSingleCli
        }
    } else if has_suite_marker || (!is_shared_user_dir && dir.join("mpk.exe").exists()) {
        InstallMode::PortableSuite
    } else {
        InstallMode::PortableSingleExe
    }
}

fn is_shared_download_or_desktop_dir(dir: &Path) -> bool {
    let dir_key = normalize_canonical_key(dir);
    if let Ok(profile) = std::env::var("USERPROFILE") {
        let base = Path::new(&profile);
        for sub in ["Downloads", "Desktop", "Documents"] {
            if dir_key == normalize_canonical_key(&base.join(sub)) {
                return true;
            }
        }
    }
    if dir_key == normalize_canonical_key(&std::env::temp_dir()) {
        return true;
    }
    // Also protect relocated user folders like `D:\Downloads` or `D:\Desktop`
    if let Some(name) = dir.file_name().and_then(|n| n.to_str())
        && (name.eq_ignore_ascii_case("downloads") || name.eq_ignore_ascii_case("desktop"))
    {
        return true;
    }
    false
}

fn normalize_canonical_key(p: &Path) -> String {
    let resolved = std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
    let s = resolved.to_string_lossy();
    let stripped = s.strip_prefix(r"\\?\").unwrap_or(&s);
    stripped
        .replace('/', "\\")
        .trim_end_matches('\\')
        .to_ascii_lowercase()
}

fn paths_match_normalized(a: &Path, b: &Path) -> bool {
    normalize_canonical_key(a) == normalize_canonical_key(b)
}

/// Strictly selects the exact compatible artifact for `mode` — zero cross-format fallbacks.
pub fn select_artifact(
    manifest: &UpdateManifest,
    mode: InstallMode,
) -> UpdateResult<SelectedArtifact> {
    let picked = match mode {
        InstallMode::InstalledSetup => manifest
            .artifacts
            .windows_x64_setup
            .clone()
            .map(SelectedArtifact::SetupExe),
        InstallMode::PortableSuite => manifest
            .artifacts
            .windows_x64_portable_zip
            .clone()
            .map(SelectedArtifact::PortableZip),
        InstallMode::PortableSingleExe => manifest
            .artifacts
            .windows_x64_portable_exe
            .clone()
            .map(SelectedArtifact::SingleGuiExe),
        InstallMode::PortableSingleCli => manifest
            .artifacts
            .windows_x64_cli_exe
            .clone()
            .map(SelectedArtifact::SingleCliExe),
    };

    picked.ok_or_else(|| UpdateError::NoCompatibleArtifact(format!("{mode:?}")))
}

/// Strict SemVer comparison preventing downgrade attacks (`remote > current`).
pub fn is_newer_version(current: &str, remote: &str) -> UpdateResult<bool> {
    let cur = parse_semver(current, "current")?;
    let rem = parse_semver(remote, "remote")?;
    Ok(rem > cur)
}

pub fn semver_equal(a: &str, b: &str) -> bool {
    match (parse_semver(a, "a"), parse_semver(b, "b")) {
        (Ok(va), Ok(vb)) => va == vb,
        _ => a
            .trim()
            .trim_start_matches(['v', 'V'])
            .eq_ignore_ascii_case(b.trim().trim_start_matches(['v', 'V'])),
    }
}

pub fn check_min_supported_version(current: &str, min_supported: Option<&str>) -> UpdateResult<()> {
    let Some(min_str) = min_supported.map(str::trim).filter(|s| !s.is_empty()) else {
        return Ok(());
    };
    let cur = parse_semver(current, "current")?;
    let min_v = parse_semver(min_str, "minSupportedVersion")?;
    if cur < min_v {
        return Err(UpdateError::VersionUnsupported {
            current: cur.to_string(),
            minimum: min_v.to_string(),
        });
    }
    Ok(())
}

fn parse_semver(raw: &str, label: &str) -> UpdateResult<Version> {
    let cleaned = raw.trim().trim_start_matches(['v', 'V']);
    Version::parse(cleaned)
        .map_err(|e| UpdateError::InvalidManifest(format!("Invalid {label} SemVer '{raw}': {e}")))
}

pub fn parse_manifest(bytes: &[u8]) -> UpdateResult<UpdateManifest> {
    parse_manifest_at(bytes, Utc::now())
}

pub fn parse_manifest_at(bytes: &[u8], now: DateTime<Utc>) -> UpdateResult<UpdateManifest> {
    let manifest: UpdateManifest =
        serde_json::from_slice(bytes).map_err(|e| UpdateError::InvalidManifest(e.to_string()))?;
    if manifest.schema_version != MANIFEST_SCHEMA_VERSION {
        return Err(UpdateError::InvalidManifest(format!(
            "Unsupported schemaVersion: {} (v{} required)",
            manifest.schema_version, MANIFEST_SCHEMA_VERSION
        )));
    }
    let _ = parse_semver(&manifest.version, "manifest.version")?;
    if let Some(ref min_v) = manifest.min_supported_version
        && !min_v.trim().is_empty()
    {
        let _ = parse_semver(min_v, "minSupportedVersion")?;
    }

    // Validate published_at and mandatory expires_at (anti-freeze check + sane TTL cap)
    let published = DateTime::parse_from_rfc3339(manifest.published_at.trim())
        .map_err(|e| {
            UpdateError::InvalidManifest(format!(
                "Invalid publishedAt '{}': {e}",
                manifest.published_at
            ))
        })?
        .with_timezone(&Utc);
    let expires = DateTime::parse_from_rfc3339(manifest.expires_at.trim())
        .map_err(|e| {
            UpdateError::InvalidManifest(format!(
                "Invalid expiresAt '{}': {e}",
                manifest.expires_at
            ))
        })?
        .with_timezone(&Utc);
    if expires <= published {
        return Err(UpdateError::InvalidManifest(
            "expiresAt must be strictly after publishedAt".to_string(),
        ));
    }
    if (expires - published) > chrono::Duration::days(366) {
        return Err(UpdateError::InvalidManifest(
            "Manifest validity window exceeds 366-day anti-freeze cap".to_string(),
        ));
    }
    if expires < now {
        return Err(UpdateError::ManifestExpired(manifest.expires_at.clone()));
    }

    Ok(manifest)
}
