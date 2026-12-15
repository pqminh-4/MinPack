//! Update manifest schema (`latest.json`), SemVer comparison, and Windows InstallMode detection.

use crate::error::{UpdateError, UpdateResult};
use semver::Version;
use serde::{Deserialize, Serialize};
use std::path::Path;

pub const DEFAULT_MANIFEST_URL: &str =
    "https://github.com/pqminh-4/MinPack/releases/latest/download/latest.json";
pub const DEFAULT_SIGNATURE_URL: &str =
    "https://github.com/pqminh-4/MinPack/releases/latest/download/latest.json.sig";
pub const INSTALLED_MARKER_FILE: &str = ".minpack-installed";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum InstallMode {
    /// Installed via `MinPack_X.Y.Z_x64-setup.exe` in `%LOCALAPPDATA%\Programs\MinPack`
    InstalledSetup,
    /// Portable folder containing `MinPack.exe` alongside `mpk.exe` or `minpack_shell_win.dll`
    PortableSuite,
    /// Standalone single `MinPack.exe` binary
    PortableSingleExe,
}

impl InstallMode {
    pub fn label_vi(self) -> &'static str {
        match self {
            Self::InstalledSetup => "Bản cài đặt Windows (Setup 0-UAC)",
            Self::PortableSuite => "Bộ Portable đầy đủ (ZIP Suite)",
            Self::PortableSingleExe => "Bản Portable 1 tệp (.exe)",
        }
    }

    pub fn label_en(self) -> &'static str {
        match self {
            Self::InstalledSetup => "Windows Installed (0-UAC Setup)",
            Self::PortableSuite => "Portable Suite (ZIP Bundle)",
            Self::PortableSingleExe => "Portable Single EXE",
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

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ManifestArtifacts {
    pub windows_x64_setup: Option<ArtifactInfo>,
    pub windows_x64_portable_zip: Option<ArtifactInfo>,
    pub windows_x64_portable_exe: Option<ArtifactInfo>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateManifest {
    pub schema_version: u32,
    pub version: String,
    pub published_at: String,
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
    pub artifact: ArtifactInfo,
    pub signature_verified: bool,
}

#[derive(Debug, Clone)]
pub enum CheckOutcome {
    UpToDate { current_version: String },
    Skipped { version: String },
    UpdateAvailable(UpdateOffer),
}

/// Auto-detects whether the running executable is in Installed mode, Portable Suite mode, or Single-EXE mode.
pub fn detect_install_mode(current_exe: &Path) -> InstallMode {
    let Some(dir) = current_exe.parent() else {
        return InstallMode::PortableSingleExe;
    };

    if dir.join(INSTALLED_MARKER_FILE).exists() {
        return InstallMode::InstalledSetup;
    }

    if let Ok(local_app_data) = std::env::var("LOCALAPPDATA") {
        let installed_root = Path::new(&local_app_data).join("Programs").join("MinPack");
        if dir
            .to_string_lossy()
            .eq_ignore_ascii_case(&installed_root.to_string_lossy())
        {
            return InstallMode::InstalledSetup;
        }
    }

    if dir.join("mpk.exe").exists() || dir.join("minpack_shell_win.dll").exists() {
        return InstallMode::PortableSuite;
    }

    InstallMode::PortableSingleExe
}

/// Selects the optimal release artifact for the detected installation mode (with graceful fallback).
pub fn select_artifact(manifest: &UpdateManifest, mode: InstallMode) -> UpdateResult<ArtifactInfo> {
    let picked = match mode {
        InstallMode::InstalledSetup => manifest
            .artifacts
            .windows_x64_setup
            .as_ref()
            .or(manifest.artifacts.windows_x64_portable_zip.as_ref())
            .or(manifest.artifacts.windows_x64_portable_exe.as_ref()),
        InstallMode::PortableSuite => manifest
            .artifacts
            .windows_x64_portable_zip
            .as_ref()
            .or(manifest.artifacts.windows_x64_portable_exe.as_ref()),
        InstallMode::PortableSingleExe => manifest
            .artifacts
            .windows_x64_portable_exe
            .as_ref()
            .or(manifest.artifacts.windows_x64_portable_zip.as_ref()),
    };

    picked
        .cloned()
        .ok_or_else(|| UpdateError::NoCompatibleArtifact(format!("{mode:?}")))
}

/// Strict SemVer comparison preventing downgrade attacks (`remote > current`).
pub fn is_newer_version(current: &str, remote: &str) -> UpdateResult<bool> {
    let cur = Version::parse(current.trim().trim_start_matches('v'))
        .map_err(|e| UpdateError::InvalidManifest(format!("Invalid current SemVer '{current}': {e}")))?;
    let rem = Version::parse(remote.trim().trim_start_matches('v'))
        .map_err(|e| UpdateError::InvalidManifest(format!("Invalid remote SemVer '{remote}': {e}")))?;
    Ok(rem > cur)
}

pub fn parse_manifest(bytes: &[u8]) -> UpdateResult<UpdateManifest> {
    let manifest: UpdateManifest = serde_json::from_slice(bytes)
        .map_err(|e| UpdateError::InvalidManifest(e.to_string()))?;
    if manifest.schema_version != 1 {
        return Err(UpdateError::InvalidManifest(format!(
            "Unsupported schemaVersion: {}",
            manifest.schema_version
        )));
    }
    // Validate SemVer syntax upfront
    let _ = Version::parse(manifest.version.trim().trim_start_matches('v'))
        .map_err(|e| UpdateError::InvalidManifest(format!("Bad version '{}': {e}", manifest.version)))?;
    Ok(manifest)
}
