//! Lightweight shared infrastructure across MinPack binaries (`MinPack`, `mpk`, `minpack-updater`,
//! and `minpack-setup`) with ZERO dependency on `minpack-core`.
//!
//! Contains:
//! - Canonical archive extension registry (`ARCHIVE_EXTENSIONS`) and install/update markers
//! - Crash-safe, cross-process locked `AppSettings` persistence (`settings.json`)
//! - Atomic directory tree swap with full rollback (`fs_swap`)
//! - Unified Windows Explorer Shell Context Menu & File Type Associations (`win_shell_reg`)

pub mod fs_swap;
pub mod settings;
pub mod win_shell_reg;

pub use fs_swap::{copy_file_with_backup, swap_directory_with_rollback};
pub use settings::{
    AUTO_CHECK_COOLDOWN_SECS, AppSettings, MAX_RECENT_ARCHIVES, SETTINGS_SCHEMA_VERSION,
};
pub use win_shell_reg::{
    MenuVerbSpec, ShellInstallOptions, ShellInstallOutcome, ShellPlan, build_shell_plan,
    install_windows_shell, normalize_win_exe_path, notify_shell_assoc_changed, quote_icon_path,
    uninstall_windows_shell, unregister_context_menu_keys, unregister_file_associations,
    windows_build_number,
};

/// Marker file placed inside the install directory by `minpack-setup.exe`.
pub const INSTALLED_MARKER_FILE: &str = ".minpack-installed";

/// Unique marker embedded in MinPack's own update/setup backup filenames so startup cleanup
/// NEVER touches unrelated user `*.old` or `*.bak` files.
pub const UPDATE_BACKUP_MARKER: &str = ".minpack-upd-";

/// Canonical list of archive extensions supported for Explorer Shell Integration and
/// Per-User File Type Associations across `minpack-setup`, `minpack-cli`, and `minpack-shell-win`.
pub const ARCHIVE_EXTENSIONS: &[&str] = &[
    ".mpk", ".zip", ".7z", ".rar", ".tar", ".tgz", ".tzst", ".txz", ".tbz2", ".gz", ".zst", ".xz",
    ".bz2", ".iso", ".udf", ".jar", ".apk", ".cbz", ".cbr",
];
