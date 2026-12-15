use crate::error::{CoreError, CoreResult};
use crate::format::zip_fmt::emit_progress;
use crate::format::{ArchiveDriver, ArchiveFormat, RawEntry, collect_input_files};
use crate::progress::{
    CancelToken, CompressOptions, CompressReport, CreateFormat, ExtractOptions, ExtractReport,
    ProgressSink, VerifyReport,
};
use crate::security::{
    ZipBombGuard, is_os_junk_entry, plan_smart_extract, resolve_overwrite_path, safe_join,
    to_windows_long_path,
};
use std::collections::HashSet;
use std::fs::{self, File};
use std::io::{BufReader, BufWriter, Read, Write};
use std::path::{Path, PathBuf};
use std::time::Instant;

pub struct TarDriver {
    path: PathBuf,
    format: ArchiveFormat,
    archive_size: u64,
    entries: Vec<RawEntry>,
}

impl TarDriver {
    pub fn open(path: &Path, format: ArchiveFormat) -> CoreResult<Self> {
        let long_path = to_windows_long_path(path);
        let archive_size = fs::metadata(&long_path).map(|m| m.len()).unwrap_or(0);
        let reader = open_decompressed_reader(&long_path, format)?;
        let mut tar = tar::Archive::new(reader);

        let mut entries = Vec::new();
        let method_label = match format {
            ArchiveFormat::Tar => "TAR (Stored)",
            ArchiveFormat::TarZst => "TAR + Zstd",
            ArchiveFormat::TarGz => "TAR + Gzip",
            ArchiveFormat::TarXz => "TAR + XZ",
            ArchiveFormat::TarBz2 => "TAR + BZip2",
            _ => "TAR",
        };

        for (idx, entry_res) in tar.entries()?.enumerate() {
            let entry = entry_res?;
            let header = entry.header();
            let raw_path_bytes = entry.path_bytes().into_owned();
            let is_dir = header.entry_type().is_dir();
            let is_symlink = header.entry_type().is_symlink() || header.entry_type().is_hard_link();
            let size = header.size().unwrap_or(0);
            let modified_ts = header.mtime().ok().map(|t| t as i64);
            let is_utf8 = std::str::from_utf8(&raw_path_bytes).is_ok();

            entries.push(RawEntry {
                id: idx as u32,
                raw_path_bytes,
                is_utf8_flagged: is_utf8,
                is_dir,
                is_symlink,
                uncompressed_size: size,
                compressed_size: size, // Stream-compressed tar does not carry per-entry packed size
                modified_ts,
                crc32: None,
                encrypted: false,
                compression_method: method_label.to_string(),
            });
        }

        Ok(Self {
            path: path.to_path_buf(),
            format,
            archive_size,
            entries,
        })
    }
}

impl ArchiveDriver for TarDriver {
    fn format(&self) -> ArchiveFormat {
        self.format
    }

    fn archive_path(&self) -> &Path {
        &self.path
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

        let reader = open_decompressed_reader(&to_windows_long_path(&self.path), self.format)?;
        let mut tar = tar::Archive::new(reader);
        for (idx, entry_res) in tar.entries()?.enumerate() {
            let mut entry = entry_res?;
            if idx == entry_id as usize {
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
        let wanted: HashSet<u32> = entry_ids.iter().copied().collect();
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
            .filter(|e| !e.is_dir && !e.is_symlink)
            .count() as u64;
        let bytes_total: u64 = entry_ids
            .iter()
            .filter_map(|&id| self.entries.get(id as usize))
            .filter(|e| !e.is_dir && !e.is_symlink)
            .map(|e| e.uncompressed_size)
            .sum();

        let bomb_guard = ZipBombGuard::new(self.archive_size, opts.allow_high_ratio);
        let reader = open_decompressed_reader(&to_windows_long_path(&self.path), self.format)?;
        let mut tar = tar::Archive::new(reader);

        let mut files_extracted = 0u64;
        let mut dirs_created = 0u64;
        let mut bytes_written = 0u64;
        let mut skipped_files = 0u64;

        for (idx, entry_res) in tar.entries()?.enumerate() {
            if cancel.is_cancelled() {
                return Err(CoreError::Cancelled);
            }
            let mut entry = entry_res?;
            let eid = idx as u32;
            if !wanted.contains(&eid) {
                continue;
            }
            let Some(dec_path) = decoded_paths.get(idx) else {
                continue;
            };
            if opts.strip_os_junk && is_os_junk_entry(dec_path) {
                continue;
            }

            let entry_type = entry.header().entry_type();
            if entry_type.is_symlink() || entry_type.is_hard_link() {
                continue;
            }

            let target = safe_join(&plan.effective_dest, dec_path)?;
            if entry_type.is_dir() {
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

            let mut out = BufWriter::with_capacity(256 * 1024, File::create(&final_path)?);
            let mut buf = [0u8; 64 * 1024];
            loop {
                if cancel.is_cancelled() {
                    drop(out);
                    let _ = fs::remove_file(&final_path);
                    return Err(CoreError::Cancelled);
                }
                let n = entry.read(&mut buf)?;
                if n == 0 {
                    break;
                }
                bomb_guard.record(n as u64)?;
                out.write_all(&buf[..n])?;
                bytes_written += n as u64;
            }
            out.flush()?;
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
        _password: Option<&[u8]>,
        task_id: &str,
        progress: &dyn ProgressSink,
        cancel: &CancelToken,
    ) -> CoreResult<VerifyReport> {
        let started = Instant::now();
        let reader = open_decompressed_reader(&to_windows_long_path(&self.path), self.format)?;
        let mut tar = tar::Archive::new(reader);

        let files_total = self.entries.len() as u64;
        let bytes_total: u64 = self.entries.iter().map(|e| e.uncompressed_size).sum();
        let mut files_checked = 0u64;
        let mut bytes_checked = 0u64;
        let mut failures = Vec::new();

        for (idx, entry_res) in tar.entries()?.enumerate() {
            if cancel.is_cancelled() {
                return Err(CoreError::Cancelled);
            }
            match entry_res {
                Ok(mut entry) => {
                    let name = String::from_utf8_lossy(&entry.path_bytes()).into_owned();
                    let mut sink = std::io::sink();
                    match std::io::copy(&mut entry, &mut sink) {
                        Ok(n) => bytes_checked += n,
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
                    break;
                }
            }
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

/// Creates `.tar.zst` (native multi-threaded Zstandard!), `.tar.gz`, or `.tar.xz`.
pub fn create_tar_archive(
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

    let out_file = BufWriter::with_capacity(512 * 1024, File::create(to_windows_long_path(output_path))?);

    let files_archived = match opts.format {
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
            enc.finish()?;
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
            enc.finish()?;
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
            enc.finish()?;
            count
        }
        _ => {
            return Err(CoreError::UnsupportedFormat(format!(
                "Unsupported tar creation format: {:?}",
                opts.format
            )));
        }
    };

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
            let mut f = File::open(to_windows_long_path(&item.disk_path))?;
            builder.append_file(clean_name, &mut f)?;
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

fn open_decompressed_reader(path: &Path, format: ArchiveFormat) -> CoreResult<Box<dyn Read>> {
    let file = BufReader::with_capacity(256 * 1024, File::open(path)?);
    match format {
        ArchiveFormat::Tar => Ok(Box::new(file)),
        ArchiveFormat::TarZst => Ok(Box::new(zstd::stream::read::Decoder::new(file)?)),
        ArchiveFormat::TarGz => Ok(Box::new(flate2::read::GzDecoder::new(file))),
        ArchiveFormat::TarXz => Ok(Box::new(liblzma::read::XzDecoder::new(file))),
        ArchiveFormat::TarBz2 => Ok(Box::new(bzip2::read::BzDecoder::new(file))),
        _ => Err(CoreError::UnsupportedFormat(format.display_name().to_string())),
    }
}

fn map_level_to_zstd(level: i32) -> i32 {
    match level.clamp(1, 9) {
        1 => 1,
        2 => 2,
        3 => 3,
        4 => 5,
        5 => 7,
        6 => 10,
        7 => 13,
        8 => 16,
        _ => 19,
    }
}
