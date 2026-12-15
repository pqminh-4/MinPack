use crate::error::{CoreError, CoreResult};
use crate::format::zip_fmt::emit_progress;
use crate::format::{ArchiveDriver, ArchiveFormat, RawEntry, collect_input_files};
use crate::progress::{
    CancelToken, CompressOptions, CompressReport, ExtractOptions, ExtractReport, ProgressSink,
    VerifyReport, num_threads_default,
};
use crate::security::{
    ZipBombGuard, is_os_junk_entry, plan_smart_extract, resolve_overwrite_path, safe_join,
    to_windows_long_path,
};
use sevenz_rust2::encoder_options::{AesEncoderOptions, Lzma2Options};
use sevenz_rust2::{
    Archive, ArchiveEntry, ArchiveReader, ArchiveWriter, EncoderConfiguration, EntryDecision,
    Error as SzError, Password,
};
use std::collections::{HashMap, HashSet};
use std::fs::{self, File};
use std::io::{BufWriter, Read, Write};
use std::path::{Path, PathBuf};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

pub struct SevenZDriver {
    path: PathBuf,
    archive_size: u64,
    entries: Vec<RawEntry>,
    original_names: Vec<String>,
    is_solid: bool,
    has_encrypted: bool,
}

impl SevenZDriver {
    pub fn open(path: &Path, password: Option<&[u8]>) -> CoreResult<Self> {
        let long_path = to_windows_long_path(path);
        let archive_size = fs::metadata(&long_path).map(|m| m.len()).unwrap_or(0);
        let pw = to_sz_password(password);

        let archive = Archive::open_with_password(&long_path, &pw)
            .map_err(|e| map_sz_err(e, password.is_some(), true))?;

        let mut entries = Vec::with_capacity(archive.files.len());
        let mut original_names = Vec::with_capacity(archive.files.len());
        let mut has_encrypted = false;

        for (idx, f) in archive.files.iter().enumerate() {
            let encrypted = archive.is_file_encrypted(idx);
            if encrypted {
                has_encrypted = true;
            }
            let modified_ts = if f.has_last_modified_date {
                SystemTime::from(f.last_modified_date)
                    .duration_since(UNIX_EPOCH)
                    .ok()
                    .map(|d| d.as_secs() as i64)
            } else {
                None
            };
            entries.push(RawEntry {
                id: idx as u32,
                raw_path_bytes: f.name.as_bytes().to_vec(),
                is_utf8_flagged: true, // 7z stores UTF-16LE names natively
                is_dir: f.is_directory,
                is_symlink: false,
                uncompressed_size: f.size,
                compressed_size: f.compressed_size,
                modified_ts,
                crc32: if f.has_crc { Some(f.crc as u32) } else { None },
                encrypted,
                compression_method: if archive.is_solid {
                    "LZMA2 (Solid)".to_string()
                } else {
                    "LZMA2".to_string()
                },
            });
            original_names.push(f.name.clone());
        }

        Ok(Self {
            path: path.to_path_buf(),
            archive_size,
            entries,
            original_names,
            is_solid: archive.is_solid,
            has_encrypted,
        })
    }
}

impl ArchiveDriver for SevenZDriver {
    fn format(&self) -> ArchiveFormat {
        ArchiveFormat::SevenZ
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
        if self.has_encrypted {
            Some("7z AES-256-CBC (SHA-256)".to_string())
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
        let target_name = self
            .original_names
            .get(entry_id as usize)
            .ok_or(CoreError::EntryNotFound(entry_id))?
            .clone();

        let pw = to_sz_password(password);
        let mut reader = ArchiveReader::open(to_windows_long_path(&self.path), pw)
            .map_err(|e| map_sz_err(e, password.is_some(), true))?;
        reader.set_thread_count(num_threads_default().clamp(1, 16) as u32);

        let mut found: Option<Vec<u8>> = None;
        let mut too_large = false;
        let mut read_err: Option<std::io::Error> = None;

        let res = reader.for_each_entries_with_decision(|entry, r| {
            if entry.name == target_name && !entry.is_directory {
                let mut buf = Vec::with_capacity((entry.size as usize).min(max_bytes));
                let mut limited = r.take(max_bytes as u64 + 1);
                match limited.read_to_end(&mut buf) {
                    Ok(_) => {
                        if buf.len() > max_bytes {
                            too_large = true;
                        } else {
                            found = Some(buf);
                        }
                    }
                    Err(e) => read_err = Some(e),
                }
                return Ok(EntryDecision::Stop);
            }
            Ok(EntryDecision::Continue)
        });

        if let Some(io_e) = read_err {
            return Err(CoreError::Io(io_e));
        }
        if too_large {
            return Err(CoreError::PreviewTooLarge {
                size: meta.uncompressed_size,
                limit: max_bytes,
            });
        }
        res.map_err(|e| map_sz_err(e, password.is_some(), false))?;
        found.ok_or(CoreError::EntryNotFound(entry_id))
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
        let wanted_ids: HashSet<u32> = entry_ids.iter().copied().collect();
        let mut name_to_id: HashMap<&str, u32> = HashMap::with_capacity(self.original_names.len());
        for (idx, name) in self.original_names.iter().enumerate() {
            name_to_id.insert(name.as_str(), idx as u32);
        }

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

        let files_total = entry_ids
            .iter()
            .filter_map(|&id| self.entries.get(id as usize))
            .filter(|e| !e.is_dir)
            .count() as u64;
        let bytes_total: u64 = entry_ids
            .iter()
            .filter_map(|&id| self.entries.get(id as usize))
            .filter(|e| !e.is_dir)
            .map(|e| e.uncompressed_size)
            .sum();

        let pw_slice = opts.password.as_ref().map(|s| s.as_bytes());
        let pw = to_sz_password(pw_slice);
        let mut reader = ArchiveReader::open(to_windows_long_path(&self.path), pw)
            .map_err(|e| map_sz_err(e, pw_slice.is_some(), true))?;
        reader.set_thread_count(opts.threads.clamp(1, 32) as u32);

        let bomb_guard = ZipBombGuard::new(self.archive_size, opts.allow_high_ratio);
        let mut files_extracted = 0u64;
        let mut dirs_created = 0u64;
        let mut bytes_written = 0u64;
        let mut skipped_files = 0u64;
        let mut aborted_err: Option<CoreError> = None;

        let res = reader.for_each_entries_with_decision(|entry, r| {
            if cancel.is_cancelled() {
                aborted_err = Some(CoreError::Cancelled);
                return Ok(EntryDecision::Stop);
            }
            let Some(&eid) = name_to_id.get(entry.name.as_str()) else {
                return Ok(EntryDecision::Continue);
            };
            if !wanted_ids.contains(&eid) {
                return Ok(EntryDecision::Continue);
            }
            let dec_path = decoded_paths
                .get(eid as usize)
                .map(String::as_str)
                .unwrap_or(entry.name.as_str());
            if opts.strip_os_junk && is_os_junk_entry(dec_path) {
                return Ok(EntryDecision::Continue);
            }

            let target = match safe_join(&plan.effective_dest, dec_path) {
                Ok(p) => p,
                Err(e) => {
                    aborted_err = Some(e);
                    return Ok(EntryDecision::Stop);
                }
            };

            if entry.is_directory {
                if let Err(e) = fs::create_dir_all(&target) {
                    aborted_err = Some(CoreError::Io(e));
                    return Ok(EntryDecision::Stop);
                }
                dirs_created += 1;
                return Ok(EntryDecision::Continue);
            }

            if let Some(parent) = target.parent() {
                if let Err(e) = fs::create_dir_all(parent) {
                    aborted_err = Some(CoreError::Io(e));
                    return Ok(EntryDecision::Stop);
                }
            }

            let final_path = match resolve_overwrite_path(&target, opts.overwrite) {
                Ok(Some(p)) => p,
                Ok(None) => {
                    skipped_files += 1;
                    return Ok(EntryDecision::Continue);
                }
                Err(e) => {
                    aborted_err = Some(e);
                    return Ok(EntryDecision::Stop);
                }
            };

            let out_file = match File::create(&final_path) {
                Ok(f) => f,
                Err(e) => {
                    aborted_err = Some(CoreError::Io(e));
                    return Ok(EntryDecision::Stop);
                }
            };
            let mut out = BufWriter::with_capacity(256 * 1024, out_file);
            let mut buf = [0u8; 64 * 1024];

            loop {
                if cancel.is_cancelled() {
                    drop(out);
                    let _ = fs::remove_file(&final_path);
                    aborted_err = Some(CoreError::Cancelled);
                    return Ok(EntryDecision::Stop);
                }
                match r.read(&mut buf) {
                    Ok(0) => break,
                    Ok(n) => {
                        if let Err(e) = bomb_guard.record(n as u64) {
                            drop(out);
                            let _ = fs::remove_file(&final_path);
                            aborted_err = Some(e);
                            return Ok(EntryDecision::Stop);
                        }
                        if let Err(e) = out.write_all(&buf[..n]) {
                            aborted_err = Some(CoreError::Io(e));
                            return Ok(EntryDecision::Stop);
                        }
                        bytes_written += n as u64;
                    }
                    Err(e) => return Err(SzError::from(e)),
                }
            }
            if let Err(e) = out.flush() {
                aborted_err = Some(CoreError::Io(e));
                return Ok(EntryDecision::Stop);
            }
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
            Ok(EntryDecision::Continue)
        });

        if let Some(err) = aborted_err {
            return Err(err);
        }
        res.map_err(|e| map_sz_err(e, pw_slice.is_some(), false))?;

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
        let pw = to_sz_password(password);
        let mut reader = ArchiveReader::open(to_windows_long_path(&self.path), pw)
            .map_err(|e| map_sz_err(e, password.is_some(), true))?;
        reader.set_thread_count(num_threads_default().clamp(1, 32) as u32);

        let files_total = self.entries.iter().filter(|e| !e.is_dir).count() as u64;
        let bytes_total: u64 = self.entries.iter().map(|e| e.uncompressed_size).sum();
        let mut files_checked = 0u64;
        let mut bytes_checked = 0u64;
        let mut failures = Vec::new();
        let mut cancelled = false;

        let res = reader.for_each_entries_with_decision(|entry, r| {
            if cancel.is_cancelled() {
                cancelled = true;
                return Ok(EntryDecision::Stop);
            }
            if entry.is_directory {
                return Ok(EntryDecision::Continue);
            }
            let mut sink = std::io::sink();
            match std::io::copy(r, &mut sink) {
                Ok(n) => bytes_checked += n,
                Err(e) => failures.push(format!("{}: {e}", entry.name)),
            }
            files_checked += 1;
            emit_progress(
                progress,
                task_id,
                "verifying",
                &entry.name,
                files_checked,
                files_total,
                bytes_checked,
                bytes_total,
                started,
            );
            Ok(EntryDecision::Continue)
        });

        if cancelled {
            return Err(CoreError::Cancelled);
        }
        if let Err(e) = res {
            let mapped = map_sz_err(e, password.is_some(), false);
            if matches!(mapped, CoreError::WrongPassword | CoreError::PasswordRequired { .. }) {
                return Err(mapped);
            }
            failures.push(mapped.to_string());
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

/// Creates a `.7z` archive using multi-threaded LZMA2 and optional AES-256 + encrypted headers.
pub fn create_sevenz_archive(
    inputs: &[PathBuf],
    output_path: &Path,
    opts: &CompressOptions,
    task_id: &str,
    progress: &dyn ProgressSink,
    cancel: &CancelToken,
) -> CoreResult<CompressReport> {
    let started = Instant::now();
    let items = collect_input_files(inputs, opts.skip_os_junk)?;
    let files_total = items.iter().filter(|i| !i.is_dir).count() as u64;
    let input_bytes: u64 = items.iter().map(|i| i.size).sum();

    if let Some(parent) = output_path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(to_windows_long_path(parent))?;
        }
    }

    let mut writer = ArchiveWriter::create(to_windows_long_path(output_path))
        .map_err(|e| CoreError::Other(e.to_string()))?;

    let threads = opts.threads.clamp(1, 32) as u32;
    let level = opts.level.clamp(0, 9) as u32;
    let lzma2_cfg: EncoderConfiguration = if threads > 1 {
        Lzma2Options::from_level_mt(level, threads, 8 * 1024 * 1024).into()
    } else {
        Lzma2Options::from_level(level).into()
    };

    let mut methods = vec![lzma2_cfg];
    if let Some(ref pw) = opts.password {
        if !pw.is_empty() {
            methods.push(AesEncoderOptions::new(Password::from(pw.as_str())).into());
            writer.set_encrypt_header(opts.encrypt_headers);
        }
    }
    writer.set_content_methods(methods);

    let mut files_done = 0u64;
    let mut bytes_done = 0u64;

    for item in &items {
        if cancel.is_cancelled() {
            return Err(CoreError::Cancelled);
        }
        let clean_name = item.archive_rel_path.trim_end_matches('/');
        if item.is_dir {
            writer
                .push_archive_entry::<File>(ArchiveEntry::new_directory(clean_name), None)
                .map_err(|e| CoreError::Other(e.to_string()))?;
        } else {
            let entry = ArchiveEntry::from_path(to_windows_long_path(&item.disk_path), clean_name.to_string());
            let file = File::open(to_windows_long_path(&item.disk_path))?;
            writer
                .push_archive_entry(entry, Some(file))
                .map_err(|e| CoreError::Other(e.to_string()))?;
            files_done += 1;
            bytes_done = bytes_done.saturating_add(item.size);
            emit_progress(
                progress,
                task_id,
                "compressing",
                clean_name,
                files_done,
                files_total,
                bytes_done,
                input_bytes,
                started,
            );
        }
    }

    writer.finish().map_err(|e| CoreError::Other(e.to_string()))?;

    let output_bytes = fs::metadata(to_windows_long_path(output_path))
        .map(|m| m.len())
        .unwrap_or(0);
    let ratio_percent = if input_bytes > 0 {
        (1.0 - (output_bytes as f64 / input_bytes as f64)) as f32 * 100.0
    } else {
        0.0
    };

    Ok(CompressReport {
        output_path: output_path.to_string_lossy().into_owned(),
        files_archived: files_done,
        input_bytes,
        output_bytes,
        ratio_percent,
        elapsed_ms: started.elapsed().as_millis() as u64,
    })
}

fn to_sz_password(password: Option<&[u8]>) -> Password {
    match password {
        Some(bytes) if !bytes.is_empty() => {
            let s = String::from_utf8_lossy(bytes);
            Password::from(s.as_ref())
        }
        _ => Password::empty(),
    }
}

fn map_sz_err(err: SzError, password_provided: bool, opening_headers: bool) -> CoreError {
    match err {
        SzError::PasswordRequired => CoreError::PasswordRequired {
            headers_encrypted: opening_headers,
        },
        SzError::MaybeBadPassword(_) => {
            if password_provided {
                CoreError::WrongPassword
            } else {
                CoreError::PasswordRequired {
                    headers_encrypted: opening_headers,
                }
            }
        }
        SzError::ChecksumVerificationFailed if password_provided => CoreError::WrongPassword,
        SzError::Io(e, _) => CoreError::Io(e),
        SzError::FileOpen(e, _) => CoreError::Io(e),
        other => CoreError::CorruptedArchive(other.to_string()),
    }
}
