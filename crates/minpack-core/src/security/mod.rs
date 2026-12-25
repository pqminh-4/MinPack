use crate::error::{CoreError, CoreResult};
use crate::progress::{OverwritePolicy, SmartExtractMode};
use std::collections::HashSet;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

const WINDOWS_RESERVED_NAMES: &[&str] = &[
    "CON", "PRN", "AUX", "NUL", "CONIN$", "CONOUT$", "COM1", "COM2", "COM3", "COM4", "COM5",
    "COM6", "COM7", "COM8", "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8",
    "LPT9",
];

/// Returns true if the path belongs to macOS/Windows Explorer metadata junk.
pub fn is_os_junk_entry(normalized_path: &str) -> bool {
    let trimmed = normalized_path.trim_matches('/');
    if trimmed.is_empty() {
        return false;
    }
    let parts: Vec<&str> = trimmed.split('/').collect();
    if parts.iter().any(|p| p.eq_ignore_ascii_case("__MACOSX")) {
        return true;
    }
    if let Some(last) = parts.last()
        && (last.eq_ignore_ascii_case(".DS_Store")
            || last.eq_ignore_ascii_case("Thumbs.db")
            || last.eq_ignore_ascii_case("desktop.ini")
            || last.starts_with("._"))
    {
        return true;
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

        // Check Windows reserved device names (case-insensitive, before first dot, stripping spaces/dots)
        let stem = safe_seg
            .split('.')
            .next()
            .unwrap_or("")
            .trim_end_matches([' ', '.']);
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

/// Joins destination root and sanitized relative path, ensuring the result cannot escape `dest_root`
/// and no existing intermediate component inside `dest_root` is a symlink.
pub fn safe_join(dest_root: &Path, archive_entry_path: &str) -> CoreResult<PathBuf> {
    let rel = sanitize_archive_path(archive_entry_path)?;
    if rel.as_os_str().is_empty() {
        return Ok(to_windows_long_path(dest_root));
    }
    reject_symlink_components_under(dest_root, &rel, archive_entry_path)?;
    let full = dest_root.join(rel);
    Ok(to_windows_long_path(&full))
}

/// Joins destination root and sanitized relative path strictly for a file entry.
/// Rejects empty relative paths (such as `"."`, `"./"`, `"/"`) and existing symlink components
/// under `dest_root` to prevent escaping `dest_root` on extraction.
pub fn safe_join_file(
    dest_root: &Path,
    archive_entry_path: &str,
    flat: bool,
) -> CoreResult<PathBuf> {
    let rel = sanitize_archive_path(archive_entry_path)?;
    if rel.as_os_str().is_empty() {
        return Err(CoreError::ZipSlipBlocked(archive_entry_path.to_string()));
    }
    let target_rel = if flat {
        match rel.file_name() {
            Some(fname) => PathBuf::from(fname),
            None => return Err(CoreError::ZipSlipBlocked(archive_entry_path.to_string())),
        }
    } else {
        rel
    };
    reject_symlink_components_under(dest_root, &target_rel, archive_entry_path)?;
    let full = dest_root.join(target_rel);
    Ok(to_windows_long_path(&full))
}

fn reject_symlink_components_under(
    dest_root: &Path,
    rel: &Path,
    raw_entry: &str,
) -> CoreResult<()> {
    let mut cur = dest_root.to_path_buf();
    for comp in rel.components() {
        cur.push(comp.as_os_str());
        let check = to_windows_long_path(&cur);
        match std::fs::symlink_metadata(&check) {
            Ok(meta) if meta.file_type().is_symlink() => {
                return Err(CoreError::ZipSlipBlocked(raw_entry.to_string()));
            }
            Ok(_) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => break,
            Err(_) => break,
        }
    }
    Ok(())
}

/// Automatically converts paths >= 240 UTF-16 code units on Windows into `\\?\` extended paths
/// after resolving relative paths and lexical normalization so deeply nested extractions never
/// fail with `ERROR_PATH_NOT_FOUND`.
pub fn to_windows_long_path(path: &Path) -> PathBuf {
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        let s = path.to_string_lossy();
        if s.starts_with(r"\\?\") || s.starts_with(r"\\.\") {
            return path.to_path_buf();
        }
        let candidate = if path.is_absolute() {
            path.to_path_buf()
        } else {
            match std::path::absolute(path) {
                Ok(abs) => abs,
                Err(_) => return path.to_path_buf(),
            }
        };
        let utf16_len = candidate.as_os_str().encode_wide().count();
        if utf16_len >= 240 && candidate.is_absolute() {
            let mut normalized = PathBuf::new();
            for comp in candidate.components() {
                match comp {
                    Component::CurDir => {}
                    Component::ParentDir => {
                        normalized.pop();
                    }
                    other => normalized.push(other.as_os_str()),
                }
            }
            let abs_str = normalized.to_string_lossy().replace('/', "\\");
            if let Some(unc) = abs_str.strip_prefix(r"\\") {
                return PathBuf::from(format!(r"\\?\UNC\{unc}"));
            }
            return PathBuf::from(format!(r"\\?\{abs_str}"));
        }
    }
    path.to_path_buf()
}

/// Atomically opens/creates an output file under the selected overwrite policy.
/// Uses `OpenOptions::create_new(true)` for `Skip` and `Rename` to eliminate TOCTOU races
/// during Rayon parallel extraction, and refuses to follow pre-existing symlinks on `Overwrite`.
pub fn open_output_file_atomic(
    path: &Path,
    policy: OverwritePolicy,
) -> CoreResult<Option<(std::fs::File, PathBuf)>> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(to_windows_long_path(parent))?;
    }
    let target = to_windows_long_path(path);
    match policy {
        OverwritePolicy::Overwrite => {
            if let Ok(meta) = std::fs::symlink_metadata(&target)
                && meta.file_type().is_symlink()
            {
                return Err(CoreError::ZipSlipBlocked(path.display().to_string()));
            }
            let file = std::fs::File::create(&target)?;
            Ok(Some((file, target)))
        }
        OverwritePolicy::Skip => {
            match std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&target)
            {
                Ok(file) => Ok(Some((file, target))),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => Ok(None),
                Err(e) => Err(CoreError::Io(e)),
            }
        }
        OverwritePolicy::Rename => {
            match std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&target)
            {
                Ok(file) => return Ok(Some((file, target))),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
                Err(e) => return Err(CoreError::Io(e)),
            }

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
                let candidate = to_windows_long_path(&parent.join(format!("{stem} ({i}){ext}")));
                match std::fs::OpenOptions::new()
                    .write(true)
                    .create_new(true)
                    .open(&candidate)
                {
                    Ok(file) => return Ok(Some((file, candidate))),
                    Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                    Err(e) => return Err(CoreError::Io(e)),
                }
            }
            Err(CoreError::Other(format!(
                "Could not find unique filename for {}",
                path.display()
            )))
        }
    }
}

/// Restores the archived modification timestamp (`mtime`) onto an extracted file handle.
pub fn apply_mtime(file: &std::fs::File, modified_unix: Option<i64>) {
    let Some(secs) = modified_unix else {
        return;
    };
    let ts = if secs >= 0 {
        std::time::UNIX_EPOCH.checked_add(std::time::Duration::from_secs(secs as u64))
    } else {
        std::time::UNIX_EPOCH.checked_sub(std::time::Duration::from_secs(secs.unsigned_abs()))
    };
    if let Some(time) = ts {
        let _ = file.set_modified(time);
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
            let mut non_junk_count = 0usize;
            for p in normalized_paths {
                let clean = p.replace('\\', "/");
                let segs: Vec<&str> = clean
                    .split('/')
                    .filter(|s| !s.is_empty() && *s != ".")
                    .collect();
                if segs.is_empty() {
                    continue;
                }
                let normalized = segs.join("/");
                if strip_os_junk && is_os_junk_entry(&normalized) {
                    continue;
                }
                non_junk_count += 1;
                top_roots.insert(segs[0].to_string());
                if segs.len() > 1 || clean.ends_with('/') {
                    single_root_is_dir = true;
                }
            }

            if (top_roots.len() == 1 && single_root_is_dir)
                || (top_roots.len() <= 1 && non_junk_count <= 1)
            {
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

/// Extracts clean archive folder name (strips `.tar.zst`, `.part01.rar`, `.zip.001`, etc.,
/// and sanitizes Windows reserved device names).
pub fn archive_stem_name(path: &Path) -> String {
    let file_name = path
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "Extracted".to_string());
    // First strip any trailing 3-digit numeric split volume suffix (`.001`..`.999`)
    let mut base_name = file_name.as_str();
    if let Some((prefix, ext)) = base_name.rsplit_once('.')
        && ext.len() == 3
        && ext.bytes().all(|b| b.is_ascii_digit())
        && !prefix.is_empty()
    {
        base_name = prefix;
    }
    let lower = base_name.to_ascii_lowercase();

    let mut raw_stem: Option<String> = None;

    // Strip `.partN.rar` (e.g. `.part1.rar`, `.part01.rar`, `.part001.rar`)
    if let Some(before_rar) = lower.strip_suffix(".rar")
        && let Some(pos) = before_rar.rfind(".part")
    {
        let digits = &before_rar[pos + 5..];
        if !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit()) && pos > 0 {
            raw_stem = Some(base_name[..pos].to_string());
        }
    }

    // Strip compound extensions (`.tar.zst`, `.tar.gz`, `.tar.xz`, `.tar.bz2`)
    if raw_stem.is_none() {
        for compound in [".tar.zst", ".tar.gz", ".tar.xz", ".tar.bz2"] {
            if lower.ends_with(compound) {
                let cut = base_name.len() - compound.len();
                if cut > 0 {
                    raw_stem = Some(base_name[..cut].to_string());
                    break;
                }
            }
        }
    }

    let mut stem = raw_stem.unwrap_or_else(|| {
        Path::new(base_name)
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "Extracted".to_string())
    });

    while stem.ends_with(' ') || stem.ends_with('.') {
        stem.pop();
    }
    if stem.is_empty() {
        stem = "Extracted".to_string();
    }
    let check_stem = stem
        .split('.')
        .next()
        .unwrap_or("")
        .trim_end_matches([' ', '.'])
        .to_ascii_uppercase();
    if WINDOWS_RESERVED_NAMES.contains(&check_stem.as_str()) {
        stem = format!("_{stem}");
    }
    stem
}

/// Tracks decompressed bytes relative to archive size to stop Zip-Bomb attacks.
pub struct ZipBombGuard {
    archive_size: u64,
    written: AtomicU64,
    max_ratio: f64,
    min_trigger_bytes: u64,
    early_extreme_trigger: bool,
    disabled: bool,
}

impl ZipBombGuard {
    pub fn new(archive_size: u64, allow_high_ratio: bool) -> Self {
        Self {
            archive_size: archive_size.max(1024),
            written: AtomicU64::new(0),
            max_ratio: 150.0,
            min_trigger_bytes: 512 * 1024 * 1024, // Standard trigger above 512 MiB expanded
            early_extreme_trigger: true,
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
            early_extreme_trigger: false,
            disabled: allow_high_ratio,
        }
    }

    pub fn record(&self, delta: u64) -> CoreResult<()> {
        if self.disabled {
            return Ok(());
        }
        let total = self
            .written
            .fetch_add(delta, Ordering::Relaxed)
            .saturating_add(delta);
        let ratio = total as f64 / self.archive_size as f64;
        if (total >= self.min_trigger_bytes && ratio > self.max_ratio)
            || (self.early_extreme_trigger && total >= 64 * 1024 * 1024 && ratio > 1000.0)
        {
            return Err(CoreError::ZipBombDetected {
                expanded_bytes: total,
                ratio,
            });
        }
        Ok(())
    }
}
