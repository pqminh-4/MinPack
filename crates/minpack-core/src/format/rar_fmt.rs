use crate::error::{CoreError, CoreResult};
use crate::format::split::BackingSource;
use crate::format::zip_fmt::emit_progress;
use crate::format::{
    ArchiveDriver, ArchiveFormat, CancelSink, PartialFileGuard, RawEntry, system_time_to_unix_i64,
};
use crate::progress::{CancelToken, ExtractOptions, ExtractReport, ProgressSink, VerifyReport};
use crate::security::{
    ZipBombGuard, apply_mtime, is_os_junk_entry, open_output_file_atomic, plan_smart_extract,
    safe_join, safe_join_file, to_windows_long_path,
};
use std::fs::{self, File};
use std::io::{BufWriter, Write};
use std::path::Path;
use std::time::Instant;
use unrar_rs::{RarArchive, RarError};
use zeroize::Zeroizing;

pub struct RarDriver {
    source: BackingSource,
    archive_size: u64,
    entries: Vec<RawEntry>,
    is_solid: bool,
    has_encrypted: bool,
    headers_encrypted: bool,
}

impl RarDriver {
    pub fn open(path: &Path, password: Option<&[u8]>) -> CoreResult<Self> {
        Self::open_source(BackingSource::from_path(path)?, password)
    }

    pub fn open_source(source: BackingSource, password: Option<&[u8]>) -> CoreResult<Self> {
        let first_vol_size = source.total_len();
        let pw_zero: Option<Zeroizing<String>> = password
            .filter(|b| !b.is_empty())
            .map(|b| Zeroizing::new(String::from_utf8_lossy(b).into_owned()));

        // Probe without password first to truthfully detect whether headers are encrypted (`-hp`)
        let (mut archive, headers_encrypted) = match RarArchive::open(source.open_stream()?) {
            Ok(mut a) => {
                if let Some(ref p) = pw_zero {
                    a.set_password(p.as_str());
                }
                (a, false)
            }
            Err(RarError::EncryptedArchive) => match &pw_zero {
                Some(p) => {
                    let a = RarArchive::open_with_password(source.open_stream()?, p.as_str())
                        .map_err(|e| map_rar_err(e, true))?;
                    (a, true)
                }
                None => {
                    return Err(CoreError::PasswordRequired {
                        headers_encrypted: true,
                    });
                }
            },
            Err(e) => return Err(map_rar_err(e, pw_zero.is_some())),
        };

        let extra_vol_bytes = match &source {
            BackingSource::File(p) => attach_sibling_volumes(&mut archive, p),
            _ => 0,
        };
        let archive_size = first_vol_size.saturating_add(extra_vol_bytes);

        let mut entries = Vec::with_capacity(archive.len());
        let mut has_encrypted = headers_encrypted;
        let is_solid = archive.is_solid();

        for (idx, m) in archive.entries().enumerate() {
            if m.is_encrypted {
                has_encrypted = true;
            }
            let (raw_bytes, is_utf8) = match &m.raw_name_bytes {
                Some(raw) => (raw.clone(), raw.is_ascii()),
                None => (m.raw_name.as_bytes().to_vec(), true),
            };
            let modified_ts = m.mtime.and_then(system_time_to_unix_i64);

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
            source,
            archive_size,
            entries,
            is_solid,
            has_encrypted,
            headers_encrypted,
        })
    }

    fn open_handle(&self, password: Option<&[u8]>) -> CoreResult<RarArchive> {
        let stream = self.source.open_stream()?;
        let pw_zero: Option<Zeroizing<String>> = password
            .filter(|b| !b.is_empty())
            .map(|b| Zeroizing::new(String::from_utf8_lossy(b).into_owned()));
        let mut archive = match &pw_zero {
            Some(p) => RarArchive::open_with_password(stream, p.as_str())
                .map_err(|e| map_rar_err(e, true))?,
            None => RarArchive::open(stream).map_err(|e| map_rar_err(e, false))?,
        };
        if let Some(ref p) = pw_zero {
            archive.set_password(p.as_str());
        }
        if let BackingSource::File(ref p) = self.source {
            let _ = attach_sibling_volumes(&mut archive, p);
        }
        Ok(archive)
    }
}

impl ArchiveDriver for RarDriver {
    fn format(&self) -> ArchiveFormat {
        ArchiveFormat::Rar
    }

    fn archive_path(&self) -> &Path {
        self.source.display_path()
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

        let pw_provided = password.is_some_and(|p| !p.is_empty());
        let mut archive = self.open_handle(password)?;
        let mut sink = BoundedVecWriter {
            buf: Vec::with_capacity((meta.uncompressed_size as usize).min(max_bytes)),
            max_bytes,
            overflowed: false,
        };
        let res = archive
            .by_index(entry_id as usize)
            .map_err(|e| map_rar_err(e, pw_provided))?
            .copy_to(&mut sink);

        if sink.overflowed {
            return Err(CoreError::PreviewTooLarge {
                size: meta.uncompressed_size.max(max_bytes as u64 + 1),
                limit: max_bytes,
            });
        }
        res.map_err(|e| map_rar_err(e, pw_provided))?;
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
            self.source.display_path(),
            &selected_paths,
            opts.mode,
            opts.strip_os_junk,
        );
        fs::create_dir_all(to_windows_long_path(&plan.effective_dest))?;

        let mut sorted_ids = entry_ids.to_vec();
        // Ascending index order is required for solid RAR archives!
        sorted_ids.sort_unstable();
        sorted_ids.dedup();

        let mut files_total = 0u64;
        let mut bytes_total = 0u64;
        for &id in &sorted_ids {
            let Some(e) = self.entries.get(id as usize) else {
                continue;
            };
            let Some(dp) = decoded_paths.get(id as usize) else {
                continue;
            };
            if e.is_dir || e.is_symlink || (opts.strip_os_junk && is_os_junk_entry(dp)) {
                continue;
            }
            files_total += 1;
            bytes_total = bytes_total.saturating_add(e.uncompressed_size);
        }

        let pw_slice = opts
            .password
            .as_ref()
            .map(|s| s.as_bytes())
            .filter(|b| !b.is_empty());
        let pw_provided = pw_slice.is_some();
        let mut archive = self.open_handle(pw_slice)?;
        let bomb_guard = ZipBombGuard::new(self.archive_size, opts.allow_high_ratio);

        let mut files_extracted = 0u64;
        let mut dirs_created = 0u64;
        let mut bytes_written = 0u64;
        let mut bytes_progress = 0u64;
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

            if raw.is_dir {
                if !opts.flat_extract {
                    let target = safe_join(&plan.effective_dest, dec_path)?;
                    fs::create_dir_all(&target)?;
                    dirs_created += 1;
                }
                continue;
            }

            let target = safe_join_file(&plan.effective_dest, dec_path, opts.flat_extract)?;
            // Under Overwrite, when the target already exists, extract into a sibling temp file
            // and atomically swap ONLY after decryption/CRC succeeds so wrong passwords never
            // truncate or destroy the pre-existing file on disk!
            let staged_overwrite =
                opts.overwrite == crate::progress::OverwritePolicy::Overwrite && target.exists();
            let (file, final_path, swap_dest) = if staged_overwrite {
                if let Ok(meta) = fs::symlink_metadata(&target)
                    && meta.file_type().is_symlink()
                {
                    return Err(CoreError::ZipSlipBlocked(dec_path.to_string()));
                }
                let tmp =
                    to_windows_long_path(&crate::format::modify::sibling_temp_path(&target, "rar"));
                let f = File::create(&tmp)?;
                (f, tmp, Some(target.clone()))
            } else {
                let Some((f, fp)) = open_output_file_atomic(&target, opts.overwrite)? else {
                    skipped_files += 1;
                    bytes_progress = bytes_progress.saturating_add(raw.uncompressed_size);
                    emit_progress(
                        progress,
                        task_id,
                        "extracting",
                        dec_path,
                        files_extracted + skipped_files,
                        files_total,
                        bytes_progress,
                        bytes_total,
                        started,
                    );
                    continue;
                };
                (f, fp, None)
            };

            let mut guard = PartialFileGuard::new(final_path.clone());
            let mut guarded = GuardedWriter {
                inner: BufWriter::with_capacity(256 * 1024, file),
                guard: &bomb_guard,
                cancel,
                written: 0,
                err: None,
            };

            let copy_res = archive
                .by_index(eid as usize)
                .map_err(|e| map_rar_err(e, pw_provided))?
                .copy_to(&mut guarded);

            if let Some(err) = guarded.err.take() {
                drop(guarded);
                return Err(err);
            }
            copy_res.map_err(|e| map_rar_err(e, pw_provided))?;
            guarded.inner.flush()?;
            let inner_file = guarded
                .inner
                .into_inner()
                .map_err(|e| CoreError::Io(e.into_error()))?;
            if opts.restore_mtime {
                apply_mtime(&inner_file, raw.modified_ts);
            }
            drop(inner_file);
            if let Some(dest_real) = swap_dest {
                crate::format::modify::replace_file_atomic(&final_path, &dest_real)?;
            }
            guard.defuse();

            bytes_written += guarded.written;
            bytes_progress += guarded.written;
            files_extracted += 1;
            emit_progress(
                progress,
                task_id,
                "extracting",
                dec_path,
                files_extracted + skipped_files,
                files_total,
                bytes_progress,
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
        let pw_provided = password.is_some_and(|p| !p.is_empty());
        let mut archive = self.open_handle(password)?;
        let files_total = self
            .entries
            .iter()
            .filter(|e| !e.is_dir && !e.is_symlink)
            .count() as u64;
        let bytes_total: u64 = self
            .entries
            .iter()
            .filter(|e| !e.is_dir && !e.is_symlink)
            .map(|e| e.uncompressed_size)
            .sum();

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
            let mut sink = CancelSink::new(cancel);
            match archive
                .by_index(entry.id as usize)
                .and_then(|e| e.copy_to(&mut sink))
            {
                Ok(n) => bytes_checked += n,
                Err(e) => {
                    if sink.cancelled || cancel.is_cancelled() {
                        return Err(CoreError::Cancelled);
                    }
                    let mapped = map_rar_err(e, pw_provided);
                    if matches!(
                        mapped,
                        CoreError::WrongPassword | CoreError::PasswordRequired { .. }
                    ) {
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
            chunks_verified: 0,
            chunks_total: 0,
        })
    }
}

pub(crate) struct BoundedVecWriter {
    pub buf: Vec<u8>,
    pub max_bytes: usize,
    pub overflowed: bool,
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

pub(crate) struct GuardedWriter<'a, W: Write> {
    pub inner: W,
    pub guard: &'a ZipBombGuard,
    pub cancel: &'a CancelToken,
    pub written: u64,
    pub err: Option<CoreError>,
}

impl<W: Write> Write for GuardedWriter<'_, W> {
    fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
        if self.cancel.is_cancelled() {
            self.err = Some(CoreError::Cancelled);
            return Err(std::io::Error::new(
                std::io::ErrorKind::Interrupted,
                "cancelled",
            ));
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

/// Discovers and attaches sibling RAR volumes (`.partN.rar`, `.r00..r99`, `.s00..z99`)
/// and returns total byte size of all attached sibling volumes so `ZipBombGuard` never false-positives.
fn attach_sibling_volumes(archive: &mut RarArchive, first_path: &Path) -> u64 {
    let Some(parent) = first_path.parent() else {
        return 0;
    };
    let Some(fname) = first_path.file_name().and_then(|s| s.to_str()) else {
        return 0;
    };
    let lower = fname.to_ascii_lowercase();
    let mut extra_bytes = 0u64;

    // New-style naming: `name.part1.rar`, `name.part01.rar`, `name.part001.rar`
    if let Some(part_pos) = lower.rfind(".part") {
        let after_part = &fname[part_pos + 5..];
        if let Some(dot_rar) = after_part.to_ascii_lowercase().find(".rar") {
            let digits = &after_part[..dot_rar];
            if !digits.is_empty() && digits.chars().all(|c| c.is_ascii_digit()) {
                let width = digits.len();
                let opened_num: usize = digits.parse().unwrap_or(1);
                let prefix = &fname[..part_pos + 5];
                let suffix = &after_part[dot_rar..];
                for vol_num in 1..=999usize {
                    if vol_num == opened_num {
                        continue;
                    }
                    let cand = parent.join(format!("{prefix}{vol_num:0width$}{suffix}"));
                    if !cand.exists() {
                        if vol_num > opened_num {
                            break;
                        }
                        continue;
                    }
                    if let Ok(f) = File::open(to_windows_long_path(&cand)) {
                        let sz = f.metadata().map(|m| m.len()).unwrap_or(0);
                        if archive.add_volume(vol_num - 1, Box::new(f)).is_ok() {
                            extra_bytes = extra_bytes.saturating_add(sz);
                        }
                    }
                }
                return extra_bytes;
            }
        }
    }

    // Legacy naming: `name.rar` -> `name.r00..r99`, `name.s00..z99`
    if lower.ends_with(".rar") {
        let stem = &fname[..fname.len() - 4];
        let mut vol_index = 1usize;
        'outer: for letter in b'r'..=b'z' {
            let ch = letter as char;
            for idx in 0..=99usize {
                let cand = parent.join(format!("{stem}.{ch}{idx:02}"));
                if !cand.exists() {
                    break 'outer;
                }
                if let Ok(f) = File::open(to_windows_long_path(&cand)) {
                    let sz = f.metadata().map(|m| m.len()).unwrap_or(0);
                    if archive.add_volume(vol_index, Box::new(f)).is_ok() {
                        extra_bytes = extra_bytes.saturating_add(sz);
                    }
                }
                vol_index += 1;
            }
        }
    }
    extra_bytes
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
