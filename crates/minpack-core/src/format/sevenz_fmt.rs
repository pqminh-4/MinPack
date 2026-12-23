use crate::error::{CoreError, CoreResult};
use crate::format::split::BackingSource;
use crate::format::zip_fmt::emit_progress;
use crate::format::{
    ArchiveDriver, ArchiveFormat, PartialFileGuard, RawEntry, collect_input_files_with_cancel,
    drain_with_cancel, system_time_to_unix_i64,
};
use crate::progress::{
    CancelToken, CompressOptions, CompressReport, ExtractOptions, ExtractReport, ProgressSink,
    VerifyReport, num_threads_default,
};
use crate::security::{
    ZipBombGuard, apply_mtime, is_os_junk_entry, open_output_file_atomic, plan_smart_extract,
    safe_join, safe_join_file, to_windows_long_path,
};
use sevenz_rust2::encoder_options::{AesEncoderOptions, Lzma2Options};
use sevenz_rust2::{
    Archive, ArchiveEntry, ArchiveReader, ArchiveWriter, EncoderConfiguration, EntryDecision,
    Error as SzError, Password, SourceReader,
};
use std::collections::HashSet;
use std::fs::{self, File};
use std::io::{BufWriter, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Instant, SystemTime};

pub struct SevenZDriver {
    source: BackingSource,
    archive_size: u64,
    entries: Vec<RawEntry>,
    is_solid: bool,
    has_encrypted: bool,
}

impl SevenZDriver {
    pub fn open(path: &Path, password: Option<&[u8]>) -> CoreResult<Self> {
        Self::open_source(BackingSource::from_path(path)?, password)
    }

    pub fn open_source(source: BackingSource, password: Option<&[u8]>) -> CoreResult<Self> {
        let archive_size = source.total_len();
        let pw = to_sz_password(password);
        let stream = source.open_stream()?;

        let reader = ArchiveReader::new(stream, pw)
            .map_err(|e| map_sz_err(e, password.is_some_and(|p| !p.is_empty()), true))?;
        let archive = reader.archive();

        let mut entries = Vec::with_capacity(archive.files.len());
        let mut has_encrypted = false;

        for (idx, f) in archive.files.iter().enumerate() {
            let encrypted = archive.is_file_encrypted(idx);
            if encrypted {
                has_encrypted = true;
            }
            let modified_ts = if f.has_last_modified_date {
                system_time_to_unix_i64(SystemTime::from(f.last_modified_date))
            } else {
                None
            };
            // Unix mode stored in high 16 bits of Windows attributes in 7z (S_IFLNK = 0o120000)
            let is_symlink =
                f.has_windows_attributes && ((f.windows_attributes >> 16) & 0o170000) == 0o120000;
            let codec_label = describe_7z_method(archive, idx);

            entries.push(RawEntry {
                id: idx as u32,
                raw_path_bytes: f.name.as_bytes().to_vec(),
                is_utf8_flagged: true, // 7z stores UTF-16LE names natively
                is_dir: f.is_directory,
                is_symlink,
                uncompressed_size: f.size,
                compressed_size: f.compressed_size,
                modified_ts,
                crc32: if f.has_crc { Some(f.crc as u32) } else { None },
                encrypted,
                compression_method: codec_label,
            });
        }

        Ok(Self {
            source,
            archive_size,
            entries,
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
        self.source.display_path()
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

        let pw_provided = password.is_some_and(|p| !p.is_empty());
        let pw = to_sz_password(password);
        let mut reader = ArchiveReader::new(self.source.open_stream()?, pw)
            .map_err(|e| map_sz_err(e, pw_provided, true))?;
        reader.set_thread_count(num_threads_default().clamp(1, 16) as u32);

        let visit_order = build_7z_visit_order(reader.archive());
        let mut found: Option<Vec<u8>> = None;
        let mut too_large = false;
        let mut read_err: Option<std::io::Error> = None;
        let mut visit_pos = 0usize;

        let res = reader.for_each_entries_with_decision(|entry, r| {
            let idx = visit_order.get(visit_pos).copied().unwrap_or(u32::MAX);
            visit_pos += 1;
            if idx == entry_id && !entry.is_directory {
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
            if meta.encrypted {
                return Err(if pw_provided {
                    CoreError::WrongPassword
                } else {
                    CoreError::PasswordRequired {
                        headers_encrypted: false,
                    }
                });
            }
            return Err(CoreError::Io(io_e));
        }
        if too_large {
            return Err(CoreError::PreviewTooLarge {
                size: meta.uncompressed_size,
                limit: max_bytes,
            });
        }
        res.map_err(|e| map_sz_err(e, pw_provided, false))?;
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

        let mut files_total = 0u64;
        let mut bytes_total = 0u64;
        for &id in entry_ids {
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
        let pw = to_sz_password(pw_slice);
        let mut reader = ArchiveReader::new(self.source.open_stream()?, pw)
            .map_err(|e| map_sz_err(e, pw_provided, true))?;
        reader.set_thread_count(opts.threads.clamp(1, 32) as u32);

        let visit_order = build_7z_visit_order(reader.archive());
        let bomb_guard = ZipBombGuard::new(self.archive_size, opts.allow_high_ratio);
        let mut files_extracted = 0u64;
        let mut dirs_created = 0u64;
        let mut bytes_written = 0u64;
        let mut bytes_progress = 0u64;
        let mut skipped_files = 0u64;
        let mut aborted_err: Option<CoreError> = None;
        let mut visit_pos = 0usize;
        let mut remaining_wanted = wanted_ids.len();

        let res = reader.for_each_entries_with_decision(|entry, r| {
            let eid = visit_order.get(visit_pos).copied().unwrap_or(u32::MAX);
            visit_pos += 1;

            if cancel.is_cancelled() {
                aborted_err = Some(CoreError::Cancelled);
                return Ok(EntryDecision::Stop);
            }
            if !wanted_ids.contains(&eid) {
                return Ok(EntryDecision::Continue);
            }
            remaining_wanted = remaining_wanted.saturating_sub(1);
            let done_decision = if remaining_wanted == 0 {
                EntryDecision::Stop
            } else {
                EntryDecision::Continue
            };

            let meta = self.entries.get(eid as usize);
            if meta.is_some_and(|m| m.is_symlink) {
                return Ok(done_decision);
            }
            let dec_path = decoded_paths
                .get(eid as usize)
                .map(String::as_str)
                .unwrap_or(entry.name.as_str());
            if opts.strip_os_junk && is_os_junk_entry(dec_path) {
                return Ok(done_decision);
            }

            if entry.is_directory {
                if !opts.flat_extract {
                    match safe_join(&plan.effective_dest, dec_path) {
                        Ok(target) => {
                            if let Err(e) = fs::create_dir_all(&target) {
                                aborted_err = Some(CoreError::Io(e));
                                return Ok(EntryDecision::Stop);
                            }
                            dirs_created += 1;
                        }
                        Err(e) => {
                            aborted_err = Some(e);
                            return Ok(EntryDecision::Stop);
                        }
                    }
                }
                return Ok(done_decision);
            }

            let target = match safe_join_file(&plan.effective_dest, dec_path, opts.flat_extract) {
                Ok(p) => p,
                Err(e) => {
                    aborted_err = Some(e);
                    return Ok(EntryDecision::Stop);
                }
            };

            // Read first decrypted chunk BEFORE opening/truncating any existing destination file
            // so a wrong password never destroys the user's pre-existing file under Overwrite!
            let is_encrypted = meta.is_some_and(|m| m.encrypted);
            let mut buf = [0u8; 64 * 1024];
            let first_n = match r.read(&mut buf) {
                Ok(n) => n,
                Err(e) => {
                    aborted_err = Some(if is_encrypted {
                        if pw_provided {
                            CoreError::WrongPassword
                        } else {
                            CoreError::PasswordRequired {
                                headers_encrypted: false,
                            }
                        }
                    } else {
                        CoreError::Io(e)
                    });
                    return Ok(EntryDecision::Stop);
                }
            };

            let (out_file, final_path) = match open_output_file_atomic(&target, opts.overwrite) {
                Ok(Some(pair)) => pair,
                Ok(None) => {
                    skipped_files += 1;
                    bytes_progress = bytes_progress.saturating_add(entry.size);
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
                    return Ok(done_decision);
                }
                Err(e) => {
                    aborted_err = Some(e);
                    return Ok(EntryDecision::Stop);
                }
            };

            let mut guard = PartialFileGuard::new(final_path);
            let mut out = BufWriter::with_capacity(256 * 1024, out_file);

            if first_n > 0 {
                if let Err(e) = bomb_guard.record(first_n as u64) {
                    aborted_err = Some(e);
                    return Ok(EntryDecision::Stop);
                }
                if let Err(e) = out.write_all(&buf[..first_n]) {
                    aborted_err = Some(CoreError::Io(e));
                    return Ok(EntryDecision::Stop);
                }
                bytes_written += first_n as u64;
                bytes_progress += first_n as u64;

                loop {
                    if cancel.is_cancelled() {
                        aborted_err = Some(CoreError::Cancelled);
                        return Ok(EntryDecision::Stop);
                    }
                    match r.read(&mut buf) {
                        Ok(0) => break,
                        Ok(n) => {
                            if let Err(e) = bomb_guard.record(n as u64) {
                                aborted_err = Some(e);
                                return Ok(EntryDecision::Stop);
                            }
                            if let Err(e) = out.write_all(&buf[..n]) {
                                aborted_err = Some(CoreError::Io(e));
                                return Ok(EntryDecision::Stop);
                            }
                            bytes_written += n as u64;
                            bytes_progress += n as u64;
                        }
                        Err(e) => {
                            drop(out);
                            drop(guard);
                            aborted_err = Some(if is_encrypted {
                                if pw_provided {
                                    CoreError::WrongPassword
                                } else {
                                    CoreError::PasswordRequired {
                                        headers_encrypted: false,
                                    }
                                }
                            } else {
                                CoreError::Io(e)
                            });
                            return Ok(EntryDecision::Stop);
                        }
                    }
                }
            }
            if let Err(e) = out.flush() {
                aborted_err = Some(CoreError::Io(e));
                return Ok(EntryDecision::Stop);
            }
            match out.into_inner() {
                Ok(inner_file) => {
                    if opts.restore_mtime {
                        let mtime = meta.and_then(|m| m.modified_ts);
                        apply_mtime(&inner_file, mtime);
                    }
                    drop(inner_file);
                    guard.defuse();
                }
                Err(e) => {
                    aborted_err = Some(CoreError::Io(e.into_error()));
                    return Ok(EntryDecision::Stop);
                }
            }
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
            Ok(done_decision)
        });

        if let Some(err) = aborted_err {
            return Err(err);
        }
        res.map_err(|e| map_sz_err(e, pw_provided, false))?;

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
        let pw = to_sz_password(password);
        let mut reader = ArchiveReader::new(self.source.open_stream()?, pw)
            .map_err(|e| map_sz_err(e, pw_provided, true))?;
        reader.set_thread_count(num_threads_default().clamp(1, 32) as u32);

        let files_total = self.entries.iter().filter(|e| !e.is_dir).count() as u64;
        let bytes_total: u64 = self
            .entries
            .iter()
            .filter(|e| !e.is_dir)
            .map(|e| e.uncompressed_size)
            .sum();
        let visit_order = build_7z_visit_order(reader.archive());
        let mut files_checked = 0u64;
        let mut bytes_checked = 0u64;
        let mut failures = Vec::new();
        let mut fatal_err: Option<CoreError> = None;
        let mut visit_pos = 0usize;

        let res = reader.for_each_entries_with_decision(|entry, r| {
            let idx = visit_order.get(visit_pos).copied().unwrap_or(u32::MAX) as usize;
            visit_pos += 1;
            if cancel.is_cancelled() {
                fatal_err = Some(CoreError::Cancelled);
                return Ok(EntryDecision::Stop);
            }
            if entry.is_directory {
                return Ok(EntryDecision::Continue);
            }
            let is_encrypted = self.entries.get(idx).is_some_and(|e| e.encrypted);
            match drain_with_cancel(r, cancel) {
                Ok(n) => bytes_checked += n,
                Err(CoreError::Cancelled) => {
                    fatal_err = Some(CoreError::Cancelled);
                    return Ok(EntryDecision::Stop);
                }
                Err(e) => {
                    if is_encrypted {
                        fatal_err = Some(if pw_provided {
                            CoreError::WrongPassword
                        } else {
                            CoreError::PasswordRequired {
                                headers_encrypted: false,
                            }
                        });
                        return Ok(EntryDecision::Stop);
                    }
                    failures.push(format!("{}: {e}", entry.name));
                }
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

        if let Some(err) = fatal_err {
            return Err(err);
        }
        if let Err(e) = res {
            let mapped = map_sz_err(e, pw_provided, false);
            if matches!(
                mapped,
                CoreError::WrongPassword | CoreError::PasswordRequired { .. }
            ) {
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
            chunks_verified: 0,
            chunks_total: 0,
        })
    }
}

/// Creates a `.7z` archive using multi-threaded LZMA2 in proper 7-Zip pipeline order (`[AES, LZMA2]`),
/// standard `2^19` SHA-256 KDF rounds, solid block compression (default) or per-file fresh IVs,
/// and RAII cleanup of partial archives on cancel/error.
pub fn create_sevenz_archive(
    inputs: &[PathBuf],
    output_path: &Path,
    opts: &CompressOptions,
    task_id: &str,
    progress: &dyn ProgressSink,
    cancel: &CancelToken,
) -> CoreResult<CompressReport> {
    if opts.keyfile_path.is_some() {
        return Err(CoreError::EncryptionUnsupportedForFormat(
            "7-Zip does not support keyfile 2FA (use MinPack Vault .mpk)".to_string(),
        ));
    }

    let started = Instant::now();
    let items = collect_input_files_with_cancel(inputs, opts.skip_os_junk, cancel)?;
    let files_total = items.iter().filter(|i| !i.is_dir).count() as u64;
    let input_bytes: u64 = items.iter().map(|i| i.size).sum();

    if let Some(parent) = output_path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(to_windows_long_path(parent))?;
    }

    let long_out = to_windows_long_path(output_path);
    let mut partial_guard = PartialFileGuard::new(long_out.clone());

    let mut writer =
        ArchiveWriter::create(&long_out).map_err(|e| CoreError::Other(e.to_string()))?;

    let threads = opts.threads.clamp(1, 32) as u32;
    let level = opts.level.clamp(0, 9) as u32;
    let make_lzma2 = || -> EncoderConfiguration {
        if threads > 1 {
            Lzma2Options::from_level_mt(level, threads, 8 * 1024 * 1024).into()
        } else {
            Lzma2Options::from_level(level).into()
        }
    };

    let pw_str = opts
        .password
        .as_ref()
        .map(|p| p.as_str())
        .filter(|s| !s.is_empty());

    // IMPORTANT: `sevenz-rust2` wraps writers outward from output file in slice order:
    // methods[0] = AES-256-CBC (outermost on disk), methods[1] = LZMA2 (compresses plaintext FIRST!).
    let build_methods = |pw: Option<&str>| -> Vec<EncoderConfiguration> {
        let mut m = Vec::with_capacity(2);
        if let Some(p) = pw {
            let mut aes = AesEncoderOptions::new(Password::from(p));
            aes.num_cycles_power = 19; // Standard 7-Zip KDF: 2^19 = 524,288 SHA-256 rounds
            m.push(aes.into());
        }
        m.push(make_lzma2());
        m
    };

    if pw_str.is_some() {
        writer.set_encrypt_header(opts.encrypt_headers);
    }

    let mut files_done = 0u64;
    let mut bytes_done = 0u64;

    if opts.solid {
        // Push directories first, then pack all regular files into a single solid LZMA2 (+ AES) block
        writer.set_content_methods(build_methods(pw_str));

        let mut solid_entries = Vec::new();
        let mut solid_readers = Vec::new();
        let shared_files = Arc::new(AtomicU64::new(0));
        let shared_bytes = Arc::new(AtomicU64::new(0));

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
                let disk = to_windows_long_path(&item.disk_path);
                let entry = ArchiveEntry::from_path(&disk, clean_name.to_string());
                let lazy = LazyCancelProgressReader {
                    path: disk,
                    rel_name: clean_name.to_string(),
                    file: None,
                    done: false,
                    cancel: cancel.clone(),
                    files_done: shared_files.clone(),
                    bytes_done: shared_bytes.clone(),
                    files_total,
                    input_bytes,
                    started,
                    task_id: task_id.to_string(),
                    progress,
                };
                solid_entries.push(entry);
                solid_readers.push(SourceReader::new(lazy));
            }
        }

        if !solid_entries.is_empty() {
            writer
                .push_archive_entries(solid_entries, solid_readers)
                .map_err(|e| {
                    if cancel.is_cancelled() {
                        CoreError::Cancelled
                    } else {
                        CoreError::Other(e.to_string())
                    }
                })?;
        }
        files_done = shared_files.load(Ordering::Relaxed);
    } else {
        // Non-solid mode: generate a fresh random salt + IV per file stream when encrypted!
        if pw_str.is_none() {
            writer.set_content_methods(build_methods(None));
        }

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
                if pw_str.is_some() {
                    writer.set_content_methods(build_methods(pw_str));
                }
                let disk = to_windows_long_path(&item.disk_path);
                let entry = ArchiveEntry::from_path(&disk, clean_name.to_string());
                let file = File::open(&disk)?;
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
    }

    writer
        .finish()
        .map_err(|e| CoreError::Other(e.to_string()))?;
    partial_guard.defuse();

    let output_bytes = fs::metadata(&long_out).map(|m| m.len()).unwrap_or(0);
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

struct LazyCancelProgressReader<'a> {
    path: PathBuf,
    rel_name: String,
    file: Option<File>,
    done: bool,
    cancel: CancelToken,
    files_done: Arc<AtomicU64>,
    bytes_done: Arc<AtomicU64>,
    files_total: u64,
    input_bytes: u64,
    started: Instant,
    task_id: String,
    progress: &'a dyn ProgressSink,
}

impl Read for LazyCancelProgressReader<'_> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        if self.cancel.is_cancelled() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::Interrupted,
                "cancelled",
            ));
        }
        if self.done {
            return Ok(0);
        }
        if self.file.is_none() {
            self.file = Some(File::open(&self.path)?);
        }
        let n = self.file.as_mut().unwrap().read(buf)?;
        if n == 0 {
            self.file = None;
            self.done = true;
            let df = self.files_done.fetch_add(1, Ordering::Relaxed) + 1;
            let db = self.bytes_done.load(Ordering::Relaxed);
            emit_progress(
                self.progress,
                &self.task_id,
                "compressing",
                &self.rel_name,
                df,
                self.files_total,
                db,
                self.input_bytes,
                self.started,
            );
        } else {
            self.bytes_done.fetch_add(n as u64, Ordering::Relaxed);
        }
        Ok(n)
    }
}

/// Builds the exact entry-index visitation sequence used by `ArchiveReader::for_each_entries_with_decision`
/// in O(B + F) time (all streamed entries block-by-block, followed by all non-streamed/empty/directory entries),
/// preserving exact 1:1 identity even when a `.7z` contains duplicate filenames.
fn build_7z_visit_order(archive: &Archive) -> Vec<u32> {
    let mut by_block: Vec<Vec<u32>> = vec![Vec::new(); archive.blocks.len()];
    let mut no_stream: Vec<u32> = Vec::new();
    for (file_idx, f) in archive.files.iter().enumerate() {
        let block_opt = archive
            .stream_map
            .file_block_index
            .get(file_idx)
            .copied()
            .flatten();
        match (f.has_stream, block_opt) {
            (true, Some(bi)) if bi < by_block.len() => by_block[bi].push(file_idx as u32),
            _ => no_stream.push(file_idx as u32),
        }
    }
    let mut order = Vec::with_capacity(archive.files.len());
    for bucket in by_block {
        order.extend(bucket);
    }
    order.extend(no_stream);
    order
}

fn describe_7z_method(archive: &Archive, file_idx: usize) -> String {
    let block_opt = archive
        .stream_map
        .file_block_index
        .get(file_idx)
        .copied()
        .flatten();
    let Some(block_idx) = block_opt else {
        return "Stored".to_string();
    };
    let Some(block) = archive.blocks.get(block_idx) else {
        return if archive.is_solid {
            "LZMA2 (Solid)".to_string()
        } else {
            "LZMA2".to_string()
        };
    };

    let mut names: Vec<&'static str> = Vec::new();
    for coder in &block.coders {
        let name = match coder.encoder_method_id() {
            [0x00] => "Store",
            [0x21] => "LZMA2",
            [0x03, 0x01, 0x01] => "LZMA",
            [0x03, 0x04, 0x01] => "PPMd",
            [0x04, 0x01, 0x08] => "Deflate",
            [0x04, 0x02, 0x02] => "BZip2",
            [0x04, 0xF7, 0x11, 0x01] => "Zstd",
            [0x06, 0xF1, 0x07, 0x01] => "AES-256",
            [0x03, 0x03, 0x01, 0x1B] => "BCJ2",
            [0x03, 0x03, 0x01, 0x03] => "BCJ",
            [0x03] => "Delta",
            _ => "7z",
        };
        if !names.contains(&name) {
            names.push(name);
        }
    }
    let joined = if names.is_empty() {
        "LZMA2".to_string()
    } else {
        names.join(" + ")
    };
    if archive.is_solid {
        format!("{joined} (Solid)")
    } else {
        joined
    }
}

fn to_sz_password(password: Option<&[u8]>) -> Password {
    match password {
        Some(bytes) if !bytes.is_empty() => {
            let s = zeroize::Zeroizing::new(String::from_utf8_lossy(bytes).into_owned());
            Password::from(s.as_str())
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
        SzError::ChecksumVerificationFailed if opening_headers && password_provided => {
            CoreError::WrongPassword
        }
        SzError::ChecksumVerificationFailed => {
            CoreError::CorruptedArchive("7z CRC32 checksum verification failed".to_string())
        }
        SzError::Io(e, _) => CoreError::Io(e),
        SzError::FileOpen(e, _) => CoreError::Io(e),
        other => CoreError::CorruptedArchive(other.to_string()),
    }
}
