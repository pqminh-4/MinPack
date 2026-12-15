use crate::error::{CoreError, CoreResult};
use crate::format::zip_fmt::emit_progress;
use crate::format::{ArchiveDriver, ArchiveFormat, RawEntry};
use crate::progress::{
    CancelToken, ExtractOptions, ExtractReport, ProgressSink, VerifyReport,
};
use crate::security::{
    ZipBombGuard, is_os_junk_entry, plan_smart_extract, resolve_overwrite_path, safe_join,
    to_windows_long_path,
};
use std::fs::{self, File};
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};
use std::time::{Instant, UNIX_EPOCH};
use unrar_rs::{RarArchive, RarError};

pub struct RarDriver {
    path: PathBuf,
    archive_size: u64,
    entries: Vec<RawEntry>,
    is_solid: bool,
    has_encrypted: bool,
    headers_encrypted: bool,
}

impl RarDriver {
    pub fn open(path: &Path, password: Option<&[u8]>) -> CoreResult<Self> {
        let long_path = to_windows_long_path(path);
        let archive_size = fs::metadata(&long_path).map(|m| m.len()).unwrap_or(0);
        let file = File::open(&long_path)?;

        let pw_str = password.map(|b| String::from_utf8_lossy(b).into_owned());
        let (mut archive, headers_encrypted) = match &pw_str {
            Some(p) if !p.is_empty() => {
                let a = RarArchive::open_with_password(file, p)
                    .map_err(|e| map_rar_err(e, true))?;
                (a, true)
            }
            _ => {
                let a = RarArchive::open(file).map_err(|e| map_rar_err(e, false))?;
                (a, false)
            }
        };
        attach_sibling_volumes(&mut archive, path);

        let mut entries = Vec::with_capacity(archive.len());
        let mut has_encrypted = headers_encrypted;
        let is_solid = archive.is_solid();

        for (idx, m) in archive.entries().enumerate() {
            if m.is_encrypted {
                has_encrypted = true;
            }
            let raw_bytes = m
                .raw_name_bytes
                .clone()
                .unwrap_or_else(|| m.raw_name.as_bytes().to_vec());
            let is_utf8 = std::str::from_utf8(&raw_bytes).is_ok();
            let modified_ts = m
                .mtime
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                .map(|d| d.as_secs() as i64);

            entries.push(RawEntry {
                id: idx as u32,
                raw_path_bytes: raw_bytes,
                is_utf8_flagged: is_utf8,
                is_dir: m.is_directory,
                is_symlink: m.is_symlink || m.is_hardlink,
                uncompressed_size: m.unpacked_size.unwrap_or(0),
                compressed_size: m.compressed_size,
                modified_ts,
                crc32: m.crc32,
                encrypted: m.is_encrypted,
                compression_method: format!("{:?}", m.compression.method),
            });
        }

        Ok(Self {
            path: path.to_path_buf(),
            archive_size,
            entries,
            is_solid,
            has_encrypted,
            headers_encrypted,
        })
    }

    fn open_handle(&self, password: Option<&[u8]>) -> CoreResult<RarArchive> {
        let file = File::open(to_windows_long_path(&self.path))?;
        let pw_str = password.map(|b| String::from_utf8_lossy(b).into_owned());
        let mut archive = match &pw_str {
            Some(p) if !p.is_empty() => {
                RarArchive::open_with_password(file, p).map_err(|e| map_rar_err(e, true))?
            }
            _ => RarArchive::open(file).map_err(|e| map_rar_err(e, false))?,
        };
        if let Some(p) = pw_str {
            if !p.is_empty() {
                archive.set_password(p);
            }
        }
        attach_sibling_volumes(&mut archive, &self.path);
        Ok(archive)
    }
}

impl ArchiveDriver for RarDriver {
    fn format(&self) -> ArchiveFormat {
        ArchiveFormat::Rar
    }

    fn archive_path(&self) -> &Path {
        &self.path
    }

    fn entries(&self) -> &[RawEntry] {
        &self.entries
    }

    fn is_solid(&self) -> bool {
        self.is_solid
    }

    fn encryption_summary(&self) -> Option<String> {
        if self.headers_encrypted {
            Some("RAR AES-256 (Encrypted Headers)".to_string())
        } else if self.has_encrypted {
            Some("RAR AES-256".to_string())
        } else {
            None
        }
    }

    fn read_entry_bytes(
        &self,
        entry_id: u32,
        password: Option<&[u8]>,
        max_bytes: usize,
    ) -> CoreResult<Vec<u8>> {
        let meta = self
            .entries
            .get(entry_id as usize)
            .ok_or(CoreError::EntryNotFound(entry_id))?;
        if meta.uncompressed_size > max_bytes as u64 {
            return Err(CoreError::PreviewTooLarge {
                size: meta.uncompressed_size,
                limit: max_bytes,
            });
        }

        let mut archive = self.open_handle(password)?;
        let mut sink = BoundedVecWriter {
            buf: Vec::with_capacity((meta.uncompressed_size as usize).min(max_bytes)),
            max_bytes,
            overflowed: false,
        };
        let res = archive
            .by_index(entry_id as usize)
            .map_err(|e| map_rar_err(e, password.is_some()))?
            .copy_to(&mut sink);

        if sink.overflowed {
            return Err(CoreError::PreviewTooLarge {
                size: meta.uncompressed_size,
                limit: max_bytes,
            });
        }
        res.map_err(|e| map_rar_err(e, password.is_some()))?;
        Ok(sink.buf)
    }

    fn extract_entries(
        &self,
        entry_ids: &[u32],
        decoded_paths: &[String],
        dest_dir: &Path,
        opts: &ExtractOptions,
        task_id: &str,
        progress: &dyn ProgressSink,
        cancel: &CancelToken,
    ) -> CoreResult<ExtractReport> {
        let started = Instant::now();
        let selected_paths: Vec<String> = entry_ids
            .iter()
            .filter_map(|&id| decoded_paths.get(id as usize).cloned())
            .collect();
        let plan = plan_smart_extract(
            dest_dir,
            &self.path,
            &selected_paths,
            opts.mode,
            opts.strip_os_junk,
        );
        fs::create_dir_all(to_windows_long_path(&plan.effective_dest))?;

        let mut sorted_ids = entry_ids.to_vec();
        // Ascending index order is required for solid RAR archives!
        sorted_ids.sort_unstable();
        sorted_ids.dedup();

        let files_total = sorted_ids
            .iter()
            .filter_map(|&id| self.entries.get(id as usize))
            .filter(|e| !e.is_dir && !e.is_symlink)
            .count() as u64;
        let bytes_total: u64 = sorted_ids
            .iter()
            .filter_map(|&id| self.entries.get(id as usize))
            .filter(|e| !e.is_dir && !e.is_symlink)
            .map(|e| e.uncompressed_size)
            .sum();

        let pw_slice = opts.password.as_ref().map(|s| s.as_bytes());
        let mut archive = self.open_handle(pw_slice)?;
        let bomb_guard = ZipBombGuard::new(self.archive_size, opts.allow_high_ratio);

        let mut files_extracted = 0u64;
        let mut dirs_created = 0u64;
        let mut bytes_written = 0u64;
        let mut skipped_files = 0u64;

        for eid in sorted_ids {
            if cancel.is_cancelled() {
                return Err(CoreError::Cancelled);
            }
            let Some(raw) = self.entries.get(eid as usize) else {
                continue;
            };
            let Some(dec_path) = decoded_paths.get(eid as usize) else {
                continue;
            };
            if opts.strip_os_junk && is_os_junk_entry(dec_path) {
                continue;
            }
            if raw.is_symlink {
                continue;
            }

            let target = safe_join(&plan.effective_dest, dec_path)?;
            if raw.is_dir {
                fs::create_dir_all(&target)?;
                dirs_created += 1;
                continue;
            }
            if let Some(parent) = target.parent() {
                fs::create_dir_all(parent)?;
            }

            let Some(final_path) = resolve_overwrite_path(&target, opts.overwrite)? else {
                skipped_files += 1;
                continue;
            };

            let file = File::create(&final_path)?;
            let mut guarded = GuardedWriter {
                inner: BufWriter::with_capacity(256 * 1024, file),
                guard: &bomb_guard,
                cancel,
                written: 0,
                err: None,
            };

            let copy_res = archive
                .by_index(eid as usize)
                .map_err(|e| map_rar_err(e, pw_slice.is_some()))?
                .copy_to(&mut guarded);

            if let Some(err) = guarded.err.take() {
                drop(guarded);
                let _ = fs::remove_file(&final_path);
                return Err(err);
            }
            copy_res.map_err(|e| map_rar_err(e, pw_slice.is_some()))?;
            guarded.inner.flush()?;

            bytes_written += guarded.written;
            files_extracted += 1;
            emit_progress(
                progress,
                task_id,
                "extracting",
                dec_path,
                files_extracted + skipped_files,
                files_total,
                bytes_written,
                bytes_total,
                started,
            );
        }

        Ok(ExtractReport {
            output_dir: plan.effective_dest.to_string_lossy().into_owned(),
            files_extracted,
            dirs_created,
            bytes_written,
            skipped_files,
            elapsed_ms: started.elapsed().as_millis() as u64,
            smart_folder_created: plan.created_subfolder,
        })
    }

    fn verify_integrity(
        &self,
        password: Option<&[u8]>,
        task_id: &str,
        progress: &dyn ProgressSink,
        cancel: &CancelToken,
    ) -> CoreResult<VerifyReport> {
        let started = Instant::now();
        let mut archive = self.open_handle(password)?;
        let files_total = self.entries.iter().filter(|e| !e.is_dir).count() as u64;
        let bytes_total: u64 = self.entries.iter().map(|e| e.uncompressed_size).sum();

        let mut files_checked = 0u64;
        let mut bytes_checked = 0u64;
        let mut failures = Vec::new();

        for entry in &self.entries {
            if cancel.is_cancelled() {
                return Err(CoreError::Cancelled);
            }
            if entry.is_dir || entry.is_symlink {
                continue;
            }
            let mut sink = std::io::sink();
            match archive
                .by_index(entry.id as usize)
                .and_then(|e| e.copy_to(&mut sink))
            {
                Ok(n) => bytes_checked += n,
                Err(e) => {
                    let mapped = map_rar_err(e, password.is_some());
                    if matches!(mapped, CoreError::WrongPassword | CoreError::PasswordRequired { .. }) {
                        return Err(mapped);
                    }
                    failures.push(format!("Entry #{}: {mapped}", entry.id));
                }
            }
            files_checked += 1;
            emit_progress(
                progress,
                task_id,
                "verifying",
                &String::from_utf8_lossy(&entry.raw_path_bytes),
                files_checked,
                files_total,
                bytes_checked,
                bytes_total,
                started,
            );
        }

        Ok(VerifyReport {
            ok: failures.is_empty(),
            files_checked,
            bytes_checked,
            failures,
            elapsed_ms: started.elapsed().as_millis() as u64,
        })
    }
}

struct BoundedVecWriter {
    buf: Vec<u8>,
    max_bytes: usize,
    overflowed: bool,
}

impl Write for BoundedVecWriter {
    fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
        if self.buf.len() + data.len() > self.max_bytes {
            self.overflowed = true;
            return Err(std::io::Error::other("preview limit exceeded"));
        }
        self.buf.extend_from_slice(data);
        Ok(data.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

struct GuardedWriter<'a, W: Write> {
    inner: W,
    guard: &'a ZipBombGuard,
    cancel: &'a CancelToken,
    written: u64,
    err: Option<CoreError>,
}

impl<W: Write> Write for GuardedWriter<'_, W> {
    fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
        if self.cancel.is_cancelled() {
            self.err = Some(CoreError::Cancelled);
            return Err(std::io::Error::new(std::io::ErrorKind::Interrupted, "cancelled"));
        }
        if let Err(e) = self.guard.record(data.len() as u64) {
            self.err = Some(e);
            return Err(std::io::Error::other("zip-bomb guard triggered"));
        }
        self.inner.write_all(data)?;
        self.written += data.len() as u64;
        Ok(data.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.inner.flush()
    }
}

/// Discovers and attaches sibling RAR volumes (`.part2.rar`, `.part02.rar`, `.r00`...) next to volume 0.
fn attach_sibling_volumes(archive: &mut RarArchive, first_path: &Path) {
    let Some(parent) = first_path.parent() else {
        return;
    };
    let Some(fname) = first_path.file_name().and_then(|s| s.to_str()) else {
        return;
    };
    let lower = fname.to_ascii_lowercase();

    // New-style naming: `name.part1.rar`, `name.part01.rar`, `name.part001.rar`
    if let Some(part_pos) = lower.rfind(".part") {
        let after_part = &fname[part_pos + 5..];
        if let Some(dot_rar) = after_part.to_ascii_lowercase().find(".rar") {
            let digits = &after_part[..dot_rar];
            if !digits.is_empty() && digits.chars().all(|c| c.is_ascii_digit()) {
                let width = digits.len();
                let prefix = &fname[..part_pos + 5];
                let suffix = &after_part[dot_rar..];
                for vol_num in 2..=999usize {
                    let cand = parent.join(format!("{prefix}{vol_num:0width$}{suffix}"));
                    if !cand.exists() {
                        break;
                    }
                    if let Ok(f) = File::open(to_windows_long_path(&cand)) {
                        let _ = archive.add_volume(vol_num - 1, Box::new(f));
                    }
                }
                return;
            }
        }
    }

    // Legacy naming: `name.rar` -> `name.r00`, `name.r01`, ...
    if lower.ends_with(".rar") {
        let stem = &fname[..fname.len() - 4];
        for idx in 0..=99usize {
            let cand = parent.join(format!("{stem}.r{idx:02}"));
            if !cand.exists() {
                break;
            }
            if let Ok(f) = File::open(to_windows_long_path(&cand)) {
                let _ = archive.add_volume(idx + 1, Box::new(f));
            }
        }
    }
}

fn map_rar_err(err: RarError, password_provided: bool) -> CoreError {
    match err {
        RarError::EncryptedArchive => CoreError::PasswordRequired {
            headers_encrypted: true,
        },
        RarError::EncryptedMember { .. } => CoreError::PasswordRequired {
            headers_encrypted: false,
        },
        RarError::InvalidPassword | RarError::WrongPassword { .. } => {
            if password_provided {
                CoreError::WrongPassword
            } else {
                CoreError::PasswordRequired {
                    headers_encrypted: false,
                }
            }
        }
        RarError::Io(e) => CoreError::Io(e),
        other => CoreError::CorruptedArchive(other.to_string()),
    }
}
