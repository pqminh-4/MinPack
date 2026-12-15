use crate::error::{CoreError, CoreResult};
use crate::progress::{OverwritePolicy, SmartExtractMode};
use std::collections::HashSet;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

const WINDOWS_RESERVED_NAMES: &[&str] = &[
    "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8",
    "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
];

/// Returns true if the path belongs to macOS/Windows Explorer metadata junk.
pub fn is_os_junk_entry(normalized_path: &str) -> bool {
    let trimmed = normalized_path.trim_matches('/');
    if trimmed.is_empty() {
        return false;
    }
    let parts: Vec<&str> = trimmed.split('/').collect();
    if parts.iter().any(|p| *p == "__MACOSX") {
        return true;
    }
    if let Some(last) = parts.last() {
        if *last == ".DS_Store"
            || *last == "Thumbs.db"
            || *last == "desktop.ini"
            || last.starts_with("._")
        {
            return true;
        }
    }
    false
}

/// Validates and sanitizes an archive member path against Zip-Slip traversal,
/// Windows reserved device names, Alternate Data Streams, and control characters.
pub fn sanitize_archive_path(raw_path: &str) -> CoreResult<PathBuf> {
    if raw_path.contains('\0') {
        return Err(CoreError::ZipSlipBlocked(raw_path.to_string()));
    }

    let unified = raw_path.replace('\\', "/");
    let trimmed = unified.trim_start_matches('/');

    // Reject Windows drive-letter prefixes like "C:/..." or "C:foo"
    if trimmed.len() >= 2 && trimmed.as_bytes()[1] == b':' {
        return Err(CoreError::ZipSlipBlocked(raw_path.to_string()));
    }

    let mut clean = PathBuf::new();
    for segment in trimmed.split('/') {
        if segment.is_empty() || segment == "." {
            continue;
        }
        if segment == ".." {
            return Err(CoreError::ZipSlipBlocked(raw_path.to_string()));
        }
        // Block NTFS Alternate Data Streams (e.g. "file.txt:zone.identifier")
        if segment.contains(':') {
            return Err(CoreError::ZipSlipBlocked(raw_path.to_string()));
        }

        // Sanitize illegal Windows filename chars and trailing dots/spaces
        let mut safe_seg: String = segment
            .chars()
            .map(|c| match c {
                '<' | '>' | '"' | '|' | '?' | '*' => '_',
                c if (c as u32) < 0x20 => '_',
                _ => c,
            })
            .collect();

        while safe_seg.ends_with(' ') || safe_seg.ends_with('.') {
            safe_seg.pop();
        }
        if safe_seg.is_empty() || safe_seg == "." || safe_seg == ".." {
            return Err(CoreError::ZipSlipBlocked(raw_path.to_string()));
        }

        // Check Windows reserved device names (case-insensitive, before first dot)
        let stem = safe_seg.split('.').next().unwrap_or("");
        let upper = stem.to_ascii_uppercase();
        if WINDOWS_RESERVED_NAMES.contains(&upper.as_str()) {
            safe_seg = format!("_{safe_seg}");
        }

        clean.push(safe_seg);
    }

    // Final component audit
    for comp in clean.components() {
        match comp {
            Component::Normal(_) => {}
            _ => return Err(CoreError::ZipSlipBlocked(raw_path.to_string())),
        }
    }

    Ok(clean)
}

/// Joins destination root and sanitized relative path, ensuring the result cannot escape `dest_root`.
pub fn safe_join(dest_root: &Path, archive_entry_path: &str) -> CoreResult<PathBuf> {
    let rel = sanitize_archive_path(archive_entry_path)?;
    if rel.as_os_str().is_empty() {
        return Ok(to_windows_long_path(dest_root));
    }
    let full = dest_root.join(rel);
    Ok(to_windows_long_path(&full))
}

/// Automatically converts paths longer than 240 characters on Windows into `\\?\` extended paths
/// so deeply nested extractions never fail with `ERROR_PATH_NOT_FOUND` (MAX_PATH=260).
pub fn to_windows_long_path(path: &Path) -> PathBuf {
    #[cfg(windows)]
    {
        let s = path.to_string_lossy();
        if s.starts_with(r"\\?\") || s.starts_with(r"\\.\") {
            return path.to_path_buf();
        }
        if s.len() >= 240 {
            let abs = if path.is_absolute() {
                path.to_path_buf()
            } else {
                std::env::current_dir()
                    .map(|cwd| cwd.join(path))
                    .unwrap_or_else(|_| path.to_path_buf())
            };
            let abs_str = abs.to_string_lossy().replace('/', "\\");
            if let Some(unc) = abs_str.strip_prefix(r"\\") {
                return PathBuf::from(format!(r"\\?\UNC\{unc}"));
            }
            return PathBuf::from(format!(r"\\?\{abs_str}"));
        }
    }
    path.to_path_buf()
}

/// Resolves output file path under the selected overwrite policy.
/// Returns `Ok(None)` when the entry should be skipped.
pub fn resolve_overwrite_path(path: &Path, policy: OverwritePolicy) -> CoreResult<Option<PathBuf>> {
    if !path.exists() {
        return Ok(Some(path.to_path_buf()));
    }
    match policy {
        OverwritePolicy::Overwrite => Ok(Some(path.to_path_buf())),
        OverwritePolicy::Skip => Ok(None),
        OverwritePolicy::Rename => {
            let parent = path.parent().unwrap_or_else(|| Path::new("."));
            let stem = path
                .file_stem()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_else(|| "file".to_string());
            let ext = path
                .extension()
                .map(|e| format!(".{}", e.to_string_lossy()))
                .unwrap_or_default();

            for i in 1..10_000u32 {
                let candidate = parent.join(format!("{stem} ({i}){ext}"));
                if !candidate.exists() {
                    return Ok(Some(to_windows_long_path(&candidate)));
                }
            }
            Err(CoreError::Other(format!(
                "Could not find unique filename for {}",
                path.display()
            )))
        }
    }
}

#[derive(Debug, Clone)]
pub struct SmartExtractPlan {
    pub effective_dest: PathBuf,
    pub created_subfolder: bool,
}

/// Implements Bandizip/Keka-style "Smart Extract":
/// - If archive root contains exactly 1 folder (ignoring OS junk) -> extract directly.
/// - If archive root contains multiple files/folders -> create `<dest>/<archive_stem>/` automatically.
pub fn plan_smart_extract(
    dest_dir: &Path,
    archive_path: &Path,
    normalized_paths: &[String],
    mode: SmartExtractMode,
    strip_os_junk: bool,
) -> SmartExtractPlan {
    let stem = archive_stem_name(archive_path);
    match mode {
        SmartExtractMode::Direct => SmartExtractPlan {
            effective_dest: dest_dir.to_path_buf(),
            created_subfolder: false,
        },
        SmartExtractMode::IntoSubfolder => SmartExtractPlan {
            effective_dest: dest_dir.join(stem),
            created_subfolder: true,
        },
        SmartExtractMode::Smart => {
            let mut top_roots: HashSet<String> = HashSet::new();
            let mut single_root_is_dir = false;
            for p in normalized_paths {
                let clean = p.replace('\\', "/");
                let trimmed = clean.trim_matches('/');
                if trimmed.is_empty() {
                    continue;
                }
                if strip_os_junk && is_os_junk_entry(trimmed) {
                    continue;
                }
                let mut parts = trimmed.split('/');
                if let Some(first) = parts.next() {
                    top_roots.insert(first.to_string());
                    if parts.next().is_some() || clean.ends_with('/') {
                        single_root_is_dir = true;
                    }
                }
            }

            if top_roots.len() == 1 && single_root_is_dir {
                SmartExtractPlan {
                    effective_dest: dest_dir.to_path_buf(),
                    created_subfolder: false,
                }
            } else if top_roots.len() <= 1 && normalized_paths.len() <= 1 {
                SmartExtractPlan {
                    effective_dest: dest_dir.to_path_buf(),
                    created_subfolder: false,
                }
            } else {
                SmartExtractPlan {
                    effective_dest: dest_dir.join(stem),
                    created_subfolder: true,
                }
            }
        }
    }
}

/// Extracts clean archive folder name (strips `.tar.zst`, `.tar.gz`, etc. cleanly).
pub fn archive_stem_name(path: &Path) -> String {
    let file_name = path
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "Extracted".to_string());
    let lower = file_name.to_ascii_lowercase();
    for compound in [".tar.zst", ".tar.gz", ".tar.xz", ".tar.bz2", ".part1.rar"] {
        if lower.ends_with(compound) {
            let cut = file_name.len() - compound.len();
            if cut > 0 {
                return file_name[..cut].to_string();
            }
        }
    }
    path.file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "Extracted".to_string())
}

/// Tracks decompressed bytes relative to archive size to stop Zip-Bomb attacks.
pub struct ZipBombGuard {
    archive_size: u64,
    written: AtomicU64,
    max_ratio: f64,
    min_trigger_bytes: u64,
    disabled: bool,
}

impl ZipBombGuard {
    pub fn new(archive_size: u64, allow_high_ratio: bool) -> Self {
        Self {
            archive_size: archive_size.max(1024),
            written: AtomicU64::new(0),
            max_ratio: 150.0,
            min_trigger_bytes: 512 * 1024 * 1024, // Only trigger above 512 MiB expanded
            disabled: allow_high_ratio,
        }
    }

    pub fn with_thresholds(
        archive_size: u64,
        max_ratio: f64,
        min_trigger_bytes: u64,
        allow_high_ratio: bool,
    ) -> Self {
        Self {
            archive_size: archive_size.max(1024),
            written: AtomicU64::new(0),
            max_ratio,
            min_trigger_bytes,
            disabled: allow_high_ratio,
        }
    }

    pub fn record(&self, delta: u64) -> CoreResult<()> {
        if self.disabled {
            return Ok(());
        }
        let total = self.written.fetch_add(delta, Ordering::Relaxed) + delta;
        if total >= self.min_trigger_bytes {
            let ratio = total as f64 / self.archive_size as f64;
            if ratio > self.max_ratio {
                return Err(CoreError::ZipBombDetected {
                    expanded_bytes: total,
                    ratio,
                });
            }
        }
        Ok(())
    }
}
