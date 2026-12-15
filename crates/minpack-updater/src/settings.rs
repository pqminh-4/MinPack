//! Atomic User Settings Persistence (`%APPDATA%\MinPack\settings.json`).

use crate::error::UpdateResult;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

pub const AUTO_CHECK_COOLDOWN_SECS: i64 = 6 * 3600; // 6 hours

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct AppSettings {
    pub theme: String,
    pub layout: String,
    pub language: String,
    pub hide_os_junk: bool,
    pub auto_check_updates: bool,
    pub skipped_version: Option<String>,
    pub last_checked_unix: Option<i64>,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            theme: "CosmicAurora".to_string(),
            layout: "MillerColumns".to_string(),
            language: "vi".to_string(),
            hide_os_junk: true,
            auto_check_updates: true,
            skipped_version: None,
            last_checked_unix: None,
        }
    }
}

impl AppSettings {
    pub fn default_path() -> PathBuf {
        if let Ok(appdata) = std::env::var("APPDATA") {
            PathBuf::from(appdata).join("MinPack").join("settings.json")
        } else if let Ok(home) = std::env::var("HOME") {
            PathBuf::from(home)
                .join(".config")
                .join("minpack")
                .join("settings.json")
        } else {
            PathBuf::from("minpack_settings.json")
        }
    }

    pub fn load_default() -> Self {
        Self::load_from(&Self::default_path())
    }

    pub fn load_from(path: &Path) -> Self {
        std::fs::read(path)
            .ok()
            .and_then(|bytes| serde_json::from_slice::<Self>(&bytes).ok())
            .unwrap_or_default()
    }

    pub fn save_default(&self) -> UpdateResult<()> {
        self.save_to(&Self::default_path())
    }

    /// Atomic write (write `.tmp` then rename) so abrupt termination never corrupts JSON.
    pub fn save_to(&self, path: &Path) -> UpdateResult<()> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let tmp = path.with_extension("json.tmp");
        let json = serde_json::to_vec_pretty(self)
            .map_err(|e| std::io::Error::other(e.to_string()))?;
        std::fs::write(&tmp, json)?;
        std::fs::rename(&tmp, path)?;
        Ok(())
    }

    pub fn should_auto_check(&self, now_unix: i64) -> bool {
        if !self.auto_check_updates {
            return false;
        }
        match self.last_checked_unix {
            None => true,
            Some(prev) => now_unix.saturating_sub(prev) >= AUTO_CHECK_COOLDOWN_SECS,
        }
    }
}
