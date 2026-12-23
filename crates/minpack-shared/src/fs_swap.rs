//! Shared crash-resilient atomic directory tree swap with unique `.minpack-upd-*.old`
//! backup naming and automatic rollback on copy or lock failures.
//!
//! Used by both `minpack-setup` and `minpack-updater` so file/directory collision handling
//! and rollback semantics remain consistent across Installer and Portable Auto-Updates.

use crate::UPDATE_BACKUP_MARKER;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

static SWAP_SEQ: AtomicU64 = AtomicU64::new(1);

fn unique_backup_path(dst: &Path, seq: u64, attempt: u32) -> PathBuf {
    let name = dst
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "item".to_string());
    let pid = std::process::id();
    dst.with_file_name(format!(
        "{name}{UPDATE_BACKUP_MARKER}{pid}-{seq}-{attempt}.old"
    ))
}

fn move_existing_aside(dst: &Path) -> io::Result<PathBuf> {
    let seq = SWAP_SEQ.fetch_add(1, Ordering::Relaxed);
    let mut last_err = None;
    for attempt in 0..12u32 {
        let candidate = unique_backup_path(dst, seq, attempt);
        match fs::rename(dst, &candidate) {
            Ok(()) => return Ok(candidate),
            Err(e) => {
                last_err = Some(e);
                std::thread::sleep(Duration::from_millis(100));
            }
        }
    }
    Err(last_err.unwrap_or_else(|| {
        io::Error::new(
            io::ErrorKind::PermissionDenied,
            format!("File is locked by another process: {}", dst.display()),
        )
    }))
}

/// Replaces `dst` with a copy of `src`, moving any pre-existing file/dir aside to a unique
/// `.minpack-upd-*.old` backup path (restoring it immediately if the copy fails).
pub fn copy_file_with_backup(src: &Path, dst: &Path) -> io::Result<Option<PathBuf>> {
    if dst.symlink_metadata().is_ok() {
        let bak = move_existing_aside(dst)?;
        if let Err(e) = fs::copy(src, dst) {
            let _ = fs::remove_file(dst);
            let _ = fs::rename(&bak, dst);
            return Err(e);
        }
        Ok(Some(bak))
    } else {
        fs::copy(src, dst)?;
        Ok(None)
    }
}

/// Recursively swaps all files and subdirectories from `src_dir` into `dst_dir` with full rollback:
/// - Handles file-vs-directory collisions by moving colliding destinations aside first
/// - Rolls back all newly created files/dirs and restores all backups in reverse order on failure
/// - Cleans up backups after full success (ignoring still-loaded DLL backups such as Explorer hooks)
pub fn swap_directory_with_rollback<F>(
    src_dir: &Path,
    dst_dir: &Path,
    on_file: &mut F,
) -> io::Result<()>
where
    F: FnMut(&str),
{
    let mut backups: Vec<(PathBuf, PathBuf)> = Vec::new();
    let mut newly_created_files: Vec<PathBuf> = Vec::new();
    let mut newly_created_dirs: Vec<PathBuf> = Vec::new();

    if !dst_dir.exists() {
        fs::create_dir_all(dst_dir)?;
    }

    let res = copy_tree_inner(
        src_dir,
        dst_dir,
        &mut backups,
        &mut newly_created_files,
        &mut newly_created_dirs,
        on_file,
    );

    if let Err(err) = res {
        for f in newly_created_files.into_iter().rev() {
            let _ = fs::remove_file(f);
        }
        for d in newly_created_dirs.into_iter().rev() {
            let _ = fs::remove_dir(d);
        }
        for (orig, bak) in backups.into_iter().rev() {
            if let Ok(meta) = orig.symlink_metadata() {
                if meta.is_dir() {
                    let _ = fs::remove_dir_all(&orig);
                } else {
                    let _ = fs::remove_file(&orig);
                }
            }
            for attempt in 0..4u32 {
                if fs::rename(&bak, &orig).is_ok() {
                    break;
                }
                std::thread::sleep(Duration::from_millis(60 * (attempt as u64 + 1)));
            }
        }
        return Err(err);
    }

    for (_, bak) in backups {
        if let Ok(meta) = bak.symlink_metadata() {
            if meta.is_dir() {
                let _ = fs::remove_dir_all(&bak);
            } else {
                let _ = fs::remove_file(&bak);
            }
        }
    }
    Ok(())
}

fn copy_tree_inner<F>(
    src: &Path,
    dst: &Path,
    backups: &mut Vec<(PathBuf, PathBuf)>,
    newly_created_files: &mut Vec<PathBuf>,
    newly_created_dirs: &mut Vec<PathBuf>,
    on_file: &mut F,
) -> io::Result<()>
where
    F: FnMut(&str),
{
    for entry in fs::read_dir(src)? {
        let entry = entry?;
        let name = entry.file_name();
        let src_path = entry.path();
        let dst_path = dst.join(&name);

        if entry.file_type()?.is_dir() {
            if let Ok(meta) = dst_path.symlink_metadata() {
                if !meta.is_dir() {
                    let bak = move_existing_aside(&dst_path)?;
                    backups.push((dst_path.clone(), bak));
                    fs::create_dir_all(&dst_path)?;
                    newly_created_dirs.push(dst_path.clone());
                }
            } else {
                fs::create_dir_all(&dst_path)?;
                newly_created_dirs.push(dst_path.clone());
            }
            copy_tree_inner(
                &src_path,
                &dst_path,
                backups,
                newly_created_files,
                newly_created_dirs,
                on_file,
            )?;
        } else {
            let label = name.to_string_lossy();
            on_file(&label);
            if let Some(bak) = copy_file_with_backup(&src_path, &dst_path)? {
                backups.push((dst_path, bak));
            } else {
                newly_created_files.push(dst_path);
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn swap_handles_file_vs_dir_collision_and_succeeds() {
        let tmp = tempfile::tempdir().unwrap();
        let src = tmp.path().join("src");
        let dst = tmp.path().join("dst");
        fs::create_dir_all(src.join("icons")).unwrap();
        fs::write(src.join("icons/32x32.png"), b"png-bytes").unwrap();
        fs::write(src.join("MinPack.exe"), b"new-bin").unwrap();

        fs::create_dir_all(&dst).unwrap();
        // Existing destination has a FILE where new release has an `icons/` DIRECTORY!
        fs::write(dst.join("icons"), b"stale-file").unwrap();
        fs::write(dst.join("MinPack.exe"), b"old-bin").unwrap();

        let mut seen = Vec::new();
        swap_directory_with_rollback(&src, &dst, &mut |name| seen.push(name.to_string())).unwrap();

        assert!(dst.join("icons").is_dir());
        assert_eq!(fs::read(dst.join("icons/32x32.png")).unwrap(), b"png-bytes");
        assert_eq!(fs::read(dst.join("MinPack.exe")).unwrap(), b"new-bin");
        assert!(seen.iter().any(|s| s == "MinPack.exe"));
    }
}
