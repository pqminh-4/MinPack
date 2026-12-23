use crate::error::{CoreError, CoreResult};
use crate::format::split::{BackingSource, SourceStream};
use crate::format::zip_fmt::emit_progress;
use crate::format::{
    ArchiveDriver, ArchiveFormat, PartialFileGuard, RawEntry, drain_with_cancel, map_level_to_zstd,
    ratio_percent,
};
use crate::progress::{
    CancelToken, CompressOptions, CompressReport, CreateFormat, ExtractOptions, ExtractReport,
    ProgressSink, VerifyReport,
};
use crate::security::{
    ZipBombGuard, apply_mtime, is_os_junk_entry, open_output_file_atomic, plan_smart_extract,
    safe_join, safe_join_file, to_windows_long_path,
};
use parking_lot::Mutex;
use std::collections::HashSet;
use std::fs::{self, File};
use std::io::{BufReader, BufWriter, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

pub struct TarDriver {
    source: BackingSource,
    format: ArchiveFormat,
    archive_size: u64,
    entries: Vec<RawEntry>,
    /// Maps contiguous `RawEntry.id` -> original enumeration index in `tar::Archive::entries()`.
    tar_indices: Vec<usize>,
}

impl TarDriver {
    pub fn open(path: &Path, format: ArchiveFormat) -> CoreResult<Self> {
        Self::open_source(BackingSource::from_path(path)?, format)
    }

    pub fn open_source(source: BackingSource, format: ArchiveFormat) -> CoreResult<Self> {
        Self::open_source_with_options(source, format, false, &CancelToken::new())
    }

    pub fn open_source_with_options(
        source: BackingSource,
        format: ArchiveFormat,
        allow_high_ratio: bool,
        cancel: &CancelToken,
    ) -> CoreResult<Self> {
        let archive_size = source.total_len();
        let inner_reader = open_decompressed_stream(source.open_stream()?, format)?;
        // Guard compressed TAR open against decompression bombs (ratio > 200x above 512 MiB)
        let guard = ZipBombGuard::with_thresholds(
            archive_size,
            200.0,
            512 * 1024 * 1024,
            allow_high_ratio || format == ArchiveFormat::Tar,
        );
        let bomb_err = Arc::new(Mutex::new(None));
        let guarded_reader = BombGuardedReader {
            inner: inner_reader,
            guard,
            bomb_err: bomb_err.clone(),
        };
        let mut tar = tar::Archive::new(guarded_reader);

        let mut entries = Vec::new();
        let mut tar_indices = Vec::new();
        let method_label = match format {
            ArchiveFormat::Tar => "TAR (Stored)",
            ArchiveFormat::TarZst => "TAR + Zstd",
            ArchiveFormat::TarGz => "TAR + Gzip",
            ArchiveFormat::TarXz => "TAR + XZ",
            ArchiveFormat::TarBz2 => "TAR + BZip2",
            _ => "TAR",
        };

        let iter = match tar.entries() {
            Ok(it) => it,
            Err(e) => {
                if let Some(be) = bomb_err.lock().take() {
                    return Err(be);
                }
                return Err(CoreError::Io(e));
            }
        };

        for (raw_idx, entry_res) in iter.enumerate() {
            if cancel.is_cancelled() {
                return Err(CoreError::Cancelled);
            }
            let entry = match entry_res {
                Ok(ent) => ent,
                Err(e) => {
                    if let Some(be) = bomb_err.lock().take() {
                        return Err(be);
                    }
                    return Err(CoreError::Io(e));
                }
            };
            let header = entry.header();
            let entry_type = header.entry_type();
            // Skip PAX global headers, FIFOs, device nodes, and non-file special TAR records
            if !(entry_type.is_file()
                || entry_type.is_dir()
                || entry_type.is_symlink()
                || entry_type.is_hard_link())
            {
                continue;
            }
            let raw_path_bytes = entry.path_bytes().into_owned();
            let is_dir = entry_type.is_dir();
            let is_symlink = entry_type.is_symlink() || entry_type.is_hard_link();
            let size = header.size().unwrap_or(0);
            let modified_ts = header.mtime().ok().and_then(|t| i64::try_from(t).ok());
            // Do not forge UTF-8 flag for non-ASCII legacy TAR paths; let corpus scorer inspect
            let is_utf8 = raw_path_bytes.is_ascii();

            let id = entries.len() as u32;
            tar_indices.push(raw_idx);
            entries.push(RawEntry {
                id,
                raw_path_bytes,
                is_utf8_flagged: is_utf8,
                is_dir,
                is_symlink,
                uncompressed_size: size,
                compressed_size: size,
                modified_ts,
                crc32: None,
                encrypted: false,
                compression_method: method_label.to_string(),
            });
        }

        // Estimate proportional packed size per entry for solid stream-compressed tar archives
        // so ArchiveSummary.ratio_percent and Space Treemap savings reflect real compression.
        if format != ArchiveFormat::Tar {
            let total_uncomp: u64 = entries
                .iter()
                .filter(|e| !e.is_dir)
                .map(|e| e.uncompressed_size)
                .sum();
            if total_uncomp > 0 && archive_size < total_uncomp {
                let ratio = archive_size as f64 / total_uncomp as f64;
                for e in &mut entries {
                    if !e.is_dir {
                        e.compressed_size = ((e.uncompressed_size as f64) * ratio).round() as u64;
                    }
                }
            }
        }

        Ok(Self {
            source,
            format,
            archive_size,
            entries,
            tar_indices,
        })
    }
}

impl ArchiveDriver for TarDriver {
    fn format(&self) -> ArchiveFormat {
        self.format
    }

    fn archive_path(&self) -> &Path {
        self.source.display_path()
    }

    fn entries(&self) -> &[RawEntry] {
        &self.entries
    }

    fn is_solid(&self) -> bool {
        self.format != ArchiveFormat::Tar
    }

    fn read_entry_bytes(
        &self,
        entry_id: u32,
        _password: Option<&[u8]>,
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

        let target_raw_idx = *self
            .tar_indices
            .get(entry_id as usize)
            .ok_or(CoreError::EntryNotFound(entry_id))?;

        let reader = open_decompressed_stream(self.source.open_stream()?, self.format)?;
        let mut tar = tar::Archive::new(reader);
        for (raw_idx, entry_res) in tar.entries()?.enumerate() {
            let mut entry = entry_res?;
            if raw_idx == target_raw_idx {
                let mut buf = Vec::with_capacity((meta.uncompressed_size as usize).min(max_bytes));
                let mut limited = (&mut entry).take(max_bytes as u64 + 1);
                limited.read_to_end(&mut buf)?;
                if buf.len() > max_bytes {
                    return Err(CoreError::PreviewTooLarge {
                        size: buf.len() as u64,
                        limit: max_bytes,
                    });
                }
                return Ok(buf);
            }
        }
        Err(CoreError::EntryNotFound(entry_id))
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

        // Map raw tar iteration index -> contiguous entry_id for wanted entries
        let mut wanted_raw: std::collections::HashMap<usize, u32> =
            HashSet::<u32>::from_iter(entry_ids.iter().copied())
                .into_iter()
                .filter_map(|eid| self.tar_indices.get(eid as usize).map(|&ridx| (ridx, eid)))
                .collect();

        // Guard the entire decompressed stream (including skipped entries) against decompression bombs
        let bomb_err = Arc::new(Mutex::new(None));
        let guarded_reader = BombGuardedReader {
            inner: open_decompressed_stream(self.source.open_stream()?, self.format)?,
            guard: ZipBombGuard::new(
                self.archive_size,
                opts.allow_high_ratio || self.format == ArchiveFormat::Tar,
            ),
            bomb_err: bomb_err.clone(),
        };
        let mut tar = tar::Archive::new(guarded_reader);

        let mut files_extracted = 0u64;
        let mut dirs_created = 0u64;
        let mut bytes_written = 0u64;
        let mut bytes_progress = 0u64;
        let mut skipped_files = 0u64;

        let iter = match tar.entries() {
            Ok(it) => it,
            Err(e) => {
                if let Some(be) = bomb_err.lock().take() {
                    return Err(be);
                }
                return Err(CoreError::Io(e));
            }
        };

        for (raw_idx, entry_res) in iter.enumerate() {
            if cancel.is_cancelled() {
                return Err(CoreError::Cancelled);
            }
            if wanted_raw.is_empty() {
                break;
            }
            let mut entry = match entry_res {
                Ok(ent) => ent,
                Err(e) => {
                    if let Some(be) = bomb_err.lock().take() {
                        return Err(be);
                    }
                    return Err(CoreError::Io(e));
                }
            };
            let Some(eid) = wanted_raw.remove(&raw_idx) else {
                continue;
            };
            let idx = eid as usize;
            let Some(dec_path) = decoded_paths.get(idx) else {
                continue;
            };
            if opts.strip_os_junk && is_os_junk_entry(dec_path) {
                continue;
            }

            let entry_type = entry.header().entry_type();
            if !(entry_type.is_file() || entry_type.is_dir()) {
                continue;
            }

            if entry_type.is_dir() {
                if !opts.flat_extract {
                    let target = safe_join(&plan.effective_dest, dec_path)?;
                    fs::create_dir_all(&target)?;
                    dirs_created += 1;
                }
                continue;
            }

            let target = safe_join_file(&plan.effective_dest, dec_path, opts.flat_extract)?;
            let Some((out_file, final_path)) = open_output_file_atomic(&target, opts.overwrite)?
            else {
                let raw_sz = self
                    .entries
                    .get(idx)
                    .map(|e| e.uncompressed_size)
                    .unwrap_or(0);
                skipped_files += 1;
                bytes_progress = bytes_progress.saturating_add(raw_sz);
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

            let mtime = entry
                .header()
                .mtime()
                .ok()
                .and_then(|t| i64::try_from(t).ok());
            let mut guard = PartialFileGuard::new(final_path);
            let mut out = BufWriter::with_capacity(256 * 1024, out_file);
            let mut buf = [0u8; 64 * 1024];
            loop {
                if cancel.is_cancelled() {
                    return Err(CoreError::Cancelled);
                }
                let n = match entry.read(&mut buf) {
                    Ok(n) => n,
                    Err(e) => {
                        if let Some(be) = bomb_err.lock().take() {
                            return Err(be);
                        }
                        return Err(CoreError::Io(e));
                    }
                };
                if n == 0 {
                    break;
                }
                out.write_all(&buf[..n])?;
                bytes_written += n as u64;
                bytes_progress += n as u64;
            }
            out.flush()?;
            let inner_file = out
                .into_inner()
                .map_err(|e| CoreError::Io(e.into_error()))?;
            if opts.restore_mtime {
                apply_mtime(&inner_file, mtime);
            }
            drop(inner_file);
            guard.defuse();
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
        _password: Option<&[u8]>,
        task_id: &str,
        progress: &dyn ProgressSink,
        cancel: &CancelToken,
    ) -> CoreResult<VerifyReport> {
        let started = Instant::now();
        let reader = open_decompressed_stream(self.source.open_stream()?, self.format)?;
        let mut tar = tar::Archive::new(reader);

        let files_total = self.entries.iter().filter(|e| !e.is_dir).count() as u64;
        let bytes_total: u64 = self
            .entries
            .iter()
            .filter(|e| !e.is_dir)
            .map(|e| e.uncompressed_size)
            .sum();
        let mut files_checked = 0u64;
        let mut bytes_checked = 0u64;
        let mut failures = Vec::new();

        let mut stream_failed = false;
        for (idx, entry_res) in tar.entries()?.enumerate() {
            if cancel.is_cancelled() {
                return Err(CoreError::Cancelled);
            }
            match entry_res {
                Ok(mut entry) => {
                    let et = entry.header().entry_type();
                    if !et.is_file() {
                        continue;
                    }
                    let name = String::from_utf8_lossy(&entry.path_bytes()).into_owned();
                    match drain_with_cancel(&mut entry, cancel) {
                        Ok(n) => bytes_checked += n,
                        Err(CoreError::Cancelled) => return Err(CoreError::Cancelled),
                        Err(e) => failures.push(format!("{name}: stream error ({e})")),
                    }
                    files_checked += 1;
                    emit_progress(
                        progress,
                        task_id,
                        "verifying",
                        &name,
                        files_checked,
                        files_total,
                        bytes_checked,
                        bytes_total,
                        started,
                    );
                }
                Err(e) => {
                    failures.push(format!("Entry #{idx}: header/stream error ({e})"));
                    stream_failed = true;
                    break;
                }
            }
        }

        // Drain any trailing bytes past the TAR EOF zero-blocks so compressed stream trailers
        // (Gzip CRC32/ISIZE, XZ/Zstd/BZip2 checksums) are strictly verified!
        if !stream_failed {
            let mut inner = tar.into_inner();
            match drain_with_cancel(&mut *inner, cancel) {
                Ok(_) => {}
                Err(CoreError::Cancelled) => return Err(CoreError::Cancelled),
                Err(e) => failures.push(format!("Compressed stream trailer error ({e})")),
            }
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

/// Creates `.tar` (uncompressed), `.tar.zst` (multi-threaded Zstandard), `.tar.gz`,
/// `.tar.xz` (multi-threaded LZMA2), or `.tar.bz2` (BZip2).
/// Explicitly rejects encryption/keyfile flags instead of silently producing unencrypted output,
/// flushes the underlying `BufWriter` after finishing, and removes partial output on error/cancel.
pub fn create_tar_archive(
    inputs: &[PathBuf],
    output_path: &Path,
    opts: &CompressOptions,
    task_id: &str,
    progress: &dyn ProgressSink,
    cancel: &CancelToken,
) -> CoreResult<CompressReport> {
    if opts.password.as_ref().is_some_and(|p| !p.is_empty()) || opts.keyfile_path.is_some() {
        return Err(CoreError::EncryptionUnsupportedForFormat(format!(
            "{:?} does not support encryption (use .mpk, .7z, or .zip)",
            opts.format
        )));
    }

    let started = Instant::now();
    let items = crate::format::collect_input_files_with_cancel(inputs, opts.skip_os_junk, cancel)?;
    let files_total = items.iter().filter(|i| !i.is_dir).count() as u64;
    let input_bytes: u64 = items.iter().map(|i| i.size).sum();

    if let Some(parent) = output_path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(to_windows_long_path(parent))?;
    }

    let long_out = to_windows_long_path(output_path);
    let mut partial_guard = PartialFileGuard::new(long_out.clone());
    let out_file = BufWriter::with_capacity(512 * 1024, File::create(&long_out)?);

    let files_archived = match opts.format {
        CreateFormat::Tar => {
            let mut builder = tar::Builder::new(out_file);
            let count = append_tar_items(
                &mut builder,
                &items,
                files_total,
                input_bytes,
                task_id,
                progress,
                cancel,
                started,
            )?;
            let mut bw = builder.into_inner()?;
            bw.flush()?;
            count
        }
        CreateFormat::TarZst => {
            let zstd_level = map_level_to_zstd(opts.level);
            let mut enc = zstd::stream::write::Encoder::new(out_file, zstd_level)?;
            let threads = opts.threads.clamp(1, 32) as u32;
            let _ = enc.multithread(threads);
            let mut builder = tar::Builder::new(enc);
            let count = append_tar_items(
                &mut builder,
                &items,
                files_total,
                input_bytes,
                task_id,
                progress,
                cancel,
                started,
            )?;
            let enc = builder.into_inner()?;
            let mut bw = enc.finish()?;
            bw.flush()?;
            count
        }
        CreateFormat::TarGz => {
            let gz_level = flate2::Compression::new(opts.level.clamp(1, 9) as u32);
            let enc = flate2::write::GzEncoder::new(out_file, gz_level);
            let mut builder = tar::Builder::new(enc);
            let count = append_tar_items(
                &mut builder,
                &items,
                files_total,
                input_bytes,
                task_id,
                progress,
                cancel,
                started,
            )?;
            let enc = builder.into_inner()?;
            let mut bw = enc.finish()?;
            bw.flush()?;
            count
        }
        CreateFormat::TarXz => {
            let xz_level = opts.level.clamp(1, 9) as u32;
            let threads = opts.threads.clamp(1, 32) as u32;
            let stream = liblzma::stream::MtStreamBuilder::new()
                .threads(threads)
                .preset(xz_level)
                .encoder()
                .map_err(|e| CoreError::Other(e.to_string()))?;
            let enc = liblzma::write::XzEncoder::new_stream(out_file, stream);
            let mut builder = tar::Builder::new(enc);
            let count = append_tar_items(
                &mut builder,
                &items,
                files_total,
                input_bytes,
                task_id,
                progress,
                cancel,
                started,
            )?;
            let enc = builder.into_inner()?;
            let mut bw = enc.finish()?;
            bw.flush()?;
            count
        }
        CreateFormat::TarBz2 => {
            let bz_level = bzip2::Compression::new(opts.level.clamp(1, 9) as u32);
            let enc = bzip2::write::BzEncoder::new(out_file, bz_level);
            let mut builder = tar::Builder::new(enc);
            let count = append_tar_items(
                &mut builder,
                &items,
                files_total,
                input_bytes,
                task_id,
                progress,
                cancel,
                started,
            )?;
            let enc = builder.into_inner()?;
            let mut bw = enc.finish()?;
            bw.flush()?;
            count
        }
        _ => {
            return Err(CoreError::UnsupportedFormat(format!(
                "Unsupported tar creation format: {:?}",
                opts.format
            )));
        }
    };

    partial_guard.defuse();

    let output_bytes = fs::metadata(&long_out).map(|m| m.len()).unwrap_or(0);
    let ratio_percent = ratio_percent(input_bytes, output_bytes);

    Ok(CompressReport {
        output_path: output_path.to_string_lossy().into_owned(),
        files_archived,
        input_bytes,
        output_bytes,
        ratio_percent,
        elapsed_ms: started.elapsed().as_millis() as u64,
    })
}

#[allow(clippy::too_many_arguments)]
fn append_tar_items<W: Write>(
    builder: &mut tar::Builder<W>,
    items: &[crate::format::SourceFileItem],
    files_total: u64,
    input_bytes: u64,
    task_id: &str,
    progress: &dyn ProgressSink,
    cancel: &CancelToken,
    started: Instant,
) -> CoreResult<u64> {
    let mut files_done = 0u64;
    let mut bytes_done = 0u64;

    for item in items {
        if cancel.is_cancelled() {
            return Err(CoreError::Cancelled);
        }
        let clean_name = item.archive_rel_path.trim_end_matches('/');
        if item.is_dir {
            builder.append_dir(clean_name, to_windows_long_path(&item.disk_path))?;
        } else {
            let disk = to_windows_long_path(&item.disk_path);
            let f = File::open(&disk)?;
            let meta = f.metadata()?;
            let mut header = tar::Header::new_gnu();
            header.set_metadata(&meta);
            let mut cr = crate::format::CancelReader::new(f, cancel);
            if let Err(e) = builder.append_data(&mut header, clean_name, &mut cr) {
                if cr.was_cancelled() || cancel.is_cancelled() {
                    return Err(CoreError::Cancelled);
                }
                return Err(CoreError::Io(e));
            }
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
    Ok(files_done)
}

struct BombGuardedReader<R: Read> {
    inner: R,
    guard: ZipBombGuard,
    bomb_err: Arc<Mutex<Option<CoreError>>>,
}

impl<R: Read> Read for BombGuardedReader<R> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let n = self.inner.read(buf)?;
        if n > 0
            && let Err(e) = self.guard.record(n as u64)
        {
            let msg = e.to_string();
            *self.bomb_err.lock() = Some(e);
            return Err(std::io::Error::other(msg));
        }
        Ok(n)
    }
}

pub(crate) fn open_decompressed_stream(
    stream: SourceStream,
    format: ArchiveFormat,
) -> CoreResult<Box<dyn Read>> {
    let file = BufReader::with_capacity(256 * 1024, stream);
    match format {
        ArchiveFormat::Tar => Ok(Box::new(file)),
        ArchiveFormat::TarZst => Ok(Box::new(zstd::stream::read::Decoder::new(file)?)),
        ArchiveFormat::TarGz => Ok(Box::new(flate2::read::MultiGzDecoder::new(file))),
        ArchiveFormat::TarXz => Ok(Box::new(liblzma::read::XzDecoder::new(file))),
        ArchiveFormat::TarBz2 => Ok(Box::new(bzip2::read::MultiBzDecoder::new(file))),
        _ => Err(CoreError::UnsupportedFormat(
            format.display_name().to_string(),
        )),
    }
}
