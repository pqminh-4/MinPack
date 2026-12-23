//! Atomic, Crash-Safe User Settings Persistence (`%APPDATA%\MinPack\settings.json`).

use serde::{Deserialize, Serialize};
use std::fs::{File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

static SAVE_SEQ: AtomicU64 = AtomicU64::new(1);

struct SettingsFileLock {
    lock_path: PathBuf,
}

impl SettingsFileLock {
    fn acquire(settings_path: &Path) -> Option<Self> {
        let lock_path = settings_path.with_extension("json.lock");
        for attempt in 0..40u32 {
            match OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&lock_path)
            {
                Ok(mut f) => {
                    let _ = writeln!(f, "{}", std::process::id());
                    return Some(Self { lock_path });
                }
                Err(_) => {
                    // Break stale locks older than 5 seconds (crashed writer)
                    if let Ok(meta) = std::fs::metadata(&lock_path)
                        && let Ok(modified) = meta.modified()
                        && modified.elapsed().is_ok_and(|e| e > Duration::from_secs(5))
                    {
                        let _ = std::fs::remove_file(&lock_path);
                        continue;
                    }
                    std::thread::sleep(Duration::from_millis(10 + (attempt as u64).min(15)));
                }
            }
        }
        None
    }
}

impl Drop for SettingsFileLock {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.lock_path);
    }
}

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
    pub highest_seen_version: Option<String>,
    pub last_checked_unix: Option<i64>,
    pub default_extract_mode: String,
    pub default_overwrite: String,
    pub threads: Option<usize>,
    pub recent_archives: Vec<String>,
    pub window_width: Option<f32>,
    pub window_height: Option<f32>,
    pub window_maximized: bool,
    // MinDesign v3.2 Glass & Pro Workstation persistence
    pub glass_mode: Option<String>,
    pub backdrop_frost: Option<f32>,
    pub menu_expanded_frost: Option<f32>,
    pub blur_mode: Option<String>,
    pub dock_pinned: Option<bool>,
    pub inspector_open: Option<bool>,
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
            highest_seen_version: None,
            last_checked_unix: None,
            default_extract_mode: "Smart".to_string(),
            default_overwrite: "Overwrite".to_string(),
            threads: None,
            recent_archives: Vec::new(),
            window_width: None,
            window_height: None,
            window_maximized: false,
            glass_mode: None,
            backdrop_frost: None,
            menu_expanded_frost: None,
            blur_mode: None,
            dock_pinned: None,
            inspector_open: None,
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

    /// Loads settings from `path`. Retries briefly on transient sharing violations and
    /// preserves unique `.json.corrupt.<ts>` backups if corrupted.
    pub fn load_from(path: &Path) -> Self {
        let mut bytes_opt = None;
        for attempt in 0..5u32 {
            match std::fs::read(path) {
                Ok(b) => {
                    bytes_opt = Some(b);
                    break;
                }
                Err(e) if e.kind() == io::ErrorKind::NotFound => return Self::default(),
                Err(_) if attempt < 4 => {
                    std::thread::sleep(Duration::from_millis(15 * (attempt as u64 + 1)));
                }
                Err(_) => return Self::default(),
            }
        }
        let Some(bytes) = bytes_opt else {
            return Self::default();
        };
        match serde_json::from_slice::<Self>(&bytes) {
            Ok(mut s) => {
                if s.schema_version == 0 {
                    s.schema_version = SETTINGS_SCHEMA_VERSION;
                }
                s.sanitize_bounds();
                s
            }
            Err(_) => {
                let ts = SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .map(|d| d.as_secs())
                    .unwrap_or(0);
                let backup = path.with_extension(format!("json.corrupt.{ts}"));
                let _ = std::fs::copy(path, backup);
                Self::default()
            }
        }
    }

    pub fn sanitize_bounds(&mut self) {
        self.recent_archives.truncate(MAX_RECENT_ARCHIVES);
        if let Some(t) = self.threads {
            self.threads = Some(t.clamp(1, 64));
        }
        if let Some(w) = self.window_width {
            self.window_width = if w.is_finite() {
                Some(w.clamp(640.0, 16384.0))
            } else {
                None
            };
        }
        if let Some(h) = self.window_height {
            self.window_height = if h.is_finite() {
                Some(h.clamp(480.0, 16384.0))
            } else {
                None
            };
        }
        if let Some(f) = self.backdrop_frost {
            self.backdrop_frost = if f.is_finite() {
                Some(f.clamp(0.0, 1.0))
            } else {
                None
            };
        }
        if let Some(f) = self.menu_expanded_frost {
            self.menu_expanded_frost = if f.is_finite() {
                Some(f.clamp(0.65, 0.98))
            } else {
                None
            };
        }
    }

    pub fn save_default(&self) -> io::Result<()> {
        self.save_to(&Self::default_path())
    }

    /// Atomic durable write: cross-process lock + unique temp file + `sync_all()` + safe replace
    /// so concurrent `MinPack.exe` / `mpk` instances never collide or corrupt `settings.json`.
    pub fn save_to(&self, path: &Path) -> io::Result<()> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let _lock = SettingsFileLock::acquire(path);
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let seq = SAVE_SEQ.fetch_add(1, Ordering::Relaxed);
        let tmp_name = format!("settings.{}.{nanos}.{seq}.tmp", std::process::id());
        let tmp = path
            .parent()
            .map(|p| p.join(&tmp_name))
            .unwrap_or_else(|| PathBuf::from(&tmp_name));

        let json = serde_json::to_vec_pretty(self).map_err(|e| io::Error::other(e.to_string()))?;

        {
            let mut f: File = OpenOptions::new().write(true).create_new(true).open(&tmp)?;
            f.write_all(&json)?;
            f.sync_all()?;
        }

        // Replace destination atomically; on Windows rename fails if dst exists unless moved/removed
        if let Err(err) = std::fs::rename(&tmp, path) {
            let bak = path.with_extension(format!("json.{}.{seq}.bak", std::process::id()));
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
                    return Err(e2);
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitize_bounds_clamps_invalid_values() {
        let mut s = AppSettings {
            threads: Some(999),
            window_width: Some(f32::NAN),
            window_height: Some(200.0),
            backdrop_frost: Some(2.5),
            menu_expanded_frost: Some(0.1),
            ..Default::default()
        };
        s.sanitize_bounds();
        assert_eq!(s.threads, Some(64));
        assert_eq!(s.window_width, None);
        assert_eq!(s.window_height, Some(480.0));
        assert_eq!(s.backdrop_frost, Some(1.0));
        assert_eq!(s.menu_expanded_frost, Some(0.65));
    }

    #[test]
    fn concurrent_saves_stay_valid_json() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");

        std::thread::scope(|scope| {
            for i in 0..6u32 {
                let p = path.clone();
                scope.spawn(move || {
                    for j in 0..5u32 {
                        let s = AppSettings {
                            language: if (i + j).is_multiple_of(2) {
                                "vi".into()
                            } else {
                                "en".into()
                            },
                            backdrop_frost: Some(0.45),
                            ..Default::default()
                        };
                        s.save_to(&p).unwrap();
                    }
                });
            }
        });

        let loaded = AppSettings::load_from(&path);
        assert!(loaded.language == "vi" || loaded.language == "en");
        assert_eq!(loaded.backdrop_frost, Some(0.45));
    }
}
