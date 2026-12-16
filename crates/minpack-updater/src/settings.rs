//! Atomic, Crash-Safe User Settings Persistence (`%APPDATA%\MinPack\settings.json`).

use crate::error::UpdateResult;
use serde::{Deserialize, Serialize};
use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

pub const SETTINGS_SCHEMA_VERSION: u32 = 1;
pub const AUTO_CHECK_COOLDOWN_SECS: i64 = 6 * 3600; // 6 hours
pub const MAX_RECENT_ARCHIVES: usize = 10;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct AppSettings {
    pub schema_version: u32,
    pub theme: String,
    pub layout: String,
    pub language: String,
    pub hide_os_junk: bool,
    pub auto_check_updates: bool,
    pub skipped_version: Option<String>,
    pub last_checked_unix: Option<i64>,
    pub default_extract_mode: String,
    pub default_overwrite: String,
    pub threads: Option<usize>,
    pub recent_archives: Vec<String>,
    pub window_width: Option<f32>,
    pub window_height: Option<f32>,
    pub window_maximized: bool,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            schema_version: SETTINGS_SCHEMA_VERSION,
            theme: "CosmicAurora".to_string(),
            layout: "MillerColumns".to_string(),
            language: "vi".to_string(),
            hide_os_junk: true,
            auto_check_updates: true,
            skipped_version: None,
            last_checked_unix: None,
            default_extract_mode: "Smart".to_string(),
            default_overwrite: "Overwrite".to_string(),
            threads: None,
            recent_archives: Vec::new(),
            window_width: None,
            window_height: None,
            window_maximized: false,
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

    /// Loads settings from `path`. If the JSON is corrupted, preserves a `.corrupt` backup
    /// rather than silently losing user data on the next save.
    pub fn load_from(path: &Path) -> Self {
        let bytes = match std::fs::read(path) {
            Ok(b) => b,
            Err(_) => return Self::default(),
        };
        match serde_json::from_slice::<Self>(&bytes) {
            Ok(mut s) => {
                if s.schema_version == 0 {
                    s.schema_version = SETTINGS_SCHEMA_VERSION;
                }
                s.recent_archives.truncate(MAX_RECENT_ARCHIVES);
                s
            }
            Err(_) => {
                let backup = path.with_extension("json.corrupt");
                let _ = std::fs::copy(path, backup);
                Self::default()
            }
        }
    }

    pub fn save_default(&self) -> UpdateResult<()> {
        self.save_to(&Self::default_path())
    }

    /// Atomic durable write: unique temp file + `sync_all()` + safe replace so concurrent
    /// `MinPack.exe` instances or power loss never corrupt `settings.json`.
    pub fn save_to(&self, path: &Path) -> UpdateResult<()> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let tmp_name = format!("settings.{}.{nanos}.tmp", std::process::id());
        let tmp = path
            .parent()
            .map(|p| p.join(&tmp_name))
            .unwrap_or_else(|| PathBuf::from(&tmp_name));

        let json =
            serde_json::to_vec_pretty(self).map_err(|e| std::io::Error::other(e.to_string()))?;

        {
            let mut f: File = OpenOptions::new().write(true).create_new(true).open(&tmp)?;
            f.write_all(&json)?;
            f.sync_all()?;
        }

        // Replace destination atomically; on Windows rename fails if dst exists unless moved/removed
        if let Err(err) = std::fs::rename(&tmp, path) {
            let bak = path.with_extension(format!("json.{}.bak", std::process::id()));
            let moved_old = path.exists() && std::fs::rename(path, &bak).is_ok();
            match std::fs::rename(&tmp, path) {
                Ok(()) => {
                    if moved_old {
                        let _ = std::fs::remove_file(&bak);
                    }
                }
                Err(e2) => {
                    if moved_old {
                        let _ = std::fs::rename(&bak, path);
                    }
                    let _ = std::fs::remove_file(&tmp);
                    let _ = err;
                    return Err(e2.into());
                }
            }
        }
        Ok(())
    }

    pub fn record_recent_archive(&mut self, archive_path: &str) {
        let trimmed = archive_path.trim();
        if trimmed.is_empty() {
            return;
        }
        self.recent_archives
            .retain(|p| !p.eq_ignore_ascii_case(trimmed));
        self.recent_archives.insert(0, trimmed.to_string());
        self.recent_archives.truncate(MAX_RECENT_ARCHIVES);
    }

    pub fn should_auto_check(&self, now_unix: i64) -> bool {
        if !self.auto_check_updates {
            return false;
        }
        match self.last_checked_unix {
            None => true,
            // Recover gracefully if system clock jumped backwards below saved timestamp
            Some(prev) if prev > now_unix => true,
            Some(prev) => now_unix.saturating_sub(prev) >= AUTO_CHECK_COOLDOWN_SECS,
        }
    }
}
