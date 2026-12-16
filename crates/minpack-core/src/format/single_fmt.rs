use crate::error::{CoreError, CoreResult};
use crate::format::split::{BackingSource, SourceStream};
use crate::format::zip_fmt::emit_progress;
use crate::format::{ArchiveDriver, ArchiveFormat, PartialFileGuard, RawEntry, drain_with_cancel};
use crate::progress::{CancelToken, ExtractOptions, ExtractReport, ProgressSink, VerifyReport};
use crate::security::{
    ZipBombGuard, open_output_file_atomic, plan_smart_extract, safe_join_file, to_windows_long_path,
};
use std::fs;
use std::io::{BufReader, BufWriter, Read, Write};
use std::path::Path;
use std::time::Instant;

/// Driver for single-file compressed archives (`.gz`, `.zst`, `.xz`, `.bz2`) that are NOT tarballs.
pub struct SingleFileDriver {
    source: BackingSource,
    format: ArchiveFormat,
    archive_size: u64,
    entries: Vec<RawEntry>,
}

impl SingleFileDriver {
    pub fn open_source(source: BackingSource, format: ArchiveFormat) -> CoreResult<Self> {
        let archive_size = source.total_len();
        let inner_name = derive_inner_filename(source.display_path(), format);

        // Scan decompressed size under ZipBombGuard so metadata & progress totals are accurate
        let bomb_guard =
            ZipBombGuard::with_thresholds(archive_size, 200.0, 512 * 1024 * 1024, false);
        let mut reader = open_single_decoder(source.open_stream()?, format)?;
        let mut buf = [0u8; 64 * 1024];
        let mut uncompressed_size = 0u64;
        loop {
            let n = reader.read(&mut buf)?;
            if n == 0 {
                break;
            }
            bomb_guard.record(n as u64)?;
            uncompressed_size = uncompressed_size.saturating_add(n as u64);
        }

        let method = match format {
            ArchiveFormat::Gzip => "Gzip",
            ArchiveFormat::Zstd => "Zstandard",
            ArchiveFormat::Xz => "XZ (LZMA2)",
            ArchiveFormat::Bzip2 => "BZip2",
            _ => "Compressed",
        };

        let entries = vec![RawEntry {
            id: 0,
            raw_path_bytes: inner_name.into_bytes(),
            is_utf8_flagged: true,
            is_dir: false,
            is_symlink: false,
            uncompressed_size,
            compressed_size: archive_size,
            modified_ts: None,
            crc32: None,
            encrypted: false,
            compression_method: method.to_string(),
        }];

        Ok(Self {
            source,
            format,
            archive_size,
            entries,
        })
    }
}

impl ArchiveDriver for SingleFileDriver {
    fn format(&self) -> ArchiveFormat {
        self.format
    }

    fn archive_path(&self) -> &Path {
        self.source.display_path()
    }

    fn entries(&self) -> &[RawEntry] {
        &self.entries
    }

    fn read_entry_bytes(
        &self,
        entry_id: u32,
        _password: Option<&[u8]>,
        max_bytes: usize,
    ) -> CoreResult<Vec<u8>> {
        if entry_id != 0 {
            return Err(CoreError::EntryNotFound(entry_id));
        }
        let meta = &self.entries[0];
        if meta.uncompressed_size > max_bytes as u64 {
            return Err(CoreError::PreviewTooLarge {
                size: meta.uncompressed_size,
                limit: max_bytes,
            });
        }
        let reader = open_single_decoder(self.source.open_stream()?, self.format)?;
        let mut out = Vec::with_capacity((meta.uncompressed_size as usize).min(max_bytes));
        reader.take(max_bytes as u64 + 1).read_to_end(&mut out)?;
        if out.len() > max_bytes {
            return Err(CoreError::PreviewTooLarge {
                size: out.len() as u64,
                limit: max_bytes,
            });
        }
        Ok(out)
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
        if !entry_ids.contains(&0) {
            return Ok(ExtractReport {
                output_dir: dest_dir.to_string_lossy().into_owned(),
                files_extracted: 0,
                dirs_created: 0,
                bytes_written: 0,
                skipped_files: 0,
                elapsed_ms: 0,
                smart_folder_created: false,
            });
        }
        let dec_path = decoded_paths
            .first()
            .map(String::as_str)
            .unwrap_or("payload.bin");
        let plan = plan_smart_extract(
            dest_dir,
            self.source.display_path(),
            &[dec_path.to_string()],
            opts.mode,
            opts.strip_os_junk,
        );
        fs::create_dir_all(to_windows_long_path(&plan.effective_dest))?;

        let target = safe_join_file(&plan.effective_dest, dec_path, opts.flat_extract)?;
        let total = self.entries[0].uncompressed_size;
        let Some((out_file, final_path)) = open_output_file_atomic(&target, opts.overwrite)? else {
            emit_progress(
                progress,
                task_id,
                "extracting",
                dec_path,
                1,
                1,
                total,
                total,
                started,
            );
            return Ok(ExtractReport {
                output_dir: plan.effective_dest.to_string_lossy().into_owned(),
                files_extracted: 0,
                dirs_created: 0,
                bytes_written: 0,
                skipped_files: 1,
                elapsed_ms: started.elapsed().as_millis() as u64,
                smart_folder_created: plan.created_subfolder,
            });
        };

        let mut guard = PartialFileGuard::new(final_path);
        let bomb_guard = ZipBombGuard::new(self.archive_size, opts.allow_high_ratio);
        let mut reader = open_single_decoder(self.source.open_stream()?, self.format)?;
        let mut out = BufWriter::with_capacity(256 * 1024, out_file);
        let mut buf = [0u8; 64 * 1024];
        let mut written = 0u64;

        loop {
            if cancel.is_cancelled() {
                return Err(CoreError::Cancelled);
            }
            let n = reader.read(&mut buf)?;
            if n == 0 {
                break;
            }
            bomb_guard.record(n as u64)?;
            out.write_all(&buf[..n])?;
            written += n as u64;
        }
        out.flush()?;
        drop(out);
        guard.defuse();

        emit_progress(
            progress,
            task_id,
            "extracting",
            dec_path,
            1,
            1,
            written,
            total.max(written),
            started,
        );

        Ok(ExtractReport {
            output_dir: plan.effective_dest.to_string_lossy().into_owned(),
            files_extracted: 1,
            dirs_created: 0,
            bytes_written: written,
            skipped_files: 0,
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
        let name = String::from_utf8_lossy(&self.entries[0].raw_path_bytes).into_owned();
        let total = self.entries[0].uncompressed_size;
        let mut reader = open_single_decoder(self.source.open_stream()?, self.format)?;
        let mut failures = Vec::new();
        let bytes_checked = match drain_with_cancel(&mut *reader, cancel) {
            Ok(n) => n,
            Err(CoreError::Cancelled) => return Err(CoreError::Cancelled),
            Err(e) => {
                failures.push(format!("{name}: stream error ({e})"));
                0
            }
        };
        emit_progress(
            progress,
            task_id,
            "verifying",
            &name,
            1,
            1,
            bytes_checked,
            total.max(bytes_checked),
            started,
        );

        Ok(VerifyReport {
            ok: failures.is_empty(),
            files_checked: 1,
            bytes_checked,
            failures,
            elapsed_ms: started.elapsed().as_millis() as u64,
            chunks_verified: 0,
            chunks_total: 0,
        })
    }
}

pub(crate) fn open_single_decoder(
    stream: SourceStream,
    format: ArchiveFormat,
) -> CoreResult<Box<dyn Read>> {
    let buffered = BufReader::with_capacity(256 * 1024, stream);
    match format {
        ArchiveFormat::Gzip => Ok(Box::new(flate2::read::GzDecoder::new(buffered))),
        ArchiveFormat::Zstd => Ok(Box::new(zstd::stream::read::Decoder::new(buffered)?)),
        ArchiveFormat::Xz => Ok(Box::new(liblzma::read::XzDecoder::new(buffered))),
        ArchiveFormat::Bzip2 => Ok(Box::new(bzip2::read::BzDecoder::new(buffered))),
        _ => Err(CoreError::UnsupportedFormat(
            format.display_name().to_string(),
        )),
    }
}

/// Probes whether a compressed stream starts with a valid 512-byte TAR header (`ustar` or valid header checksum).
pub(crate) fn probe_is_tar_payload(stream: SourceStream, single_fmt: ArchiveFormat) -> bool {
    let Ok(mut dec) = open_single_decoder(stream, single_fmt) else {
        return false;
    };
    let mut block = [0u8; 512];
    let mut filled = 0usize;
    while filled < 512 {
        match dec.read(&mut block[filled..]) {
            Ok(0) => break,
            Ok(n) => filled += n,
            Err(_) => return false,
        }
    }
    if filled < 512 {
        return false;
    }
    if &block[257..262] == b"ustar" {
        return true;
    }
    // Check POSIX/old-style TAR header checksum in bytes 148..156
    let Ok(chksum_str) = std::str::from_utf8(&block[148..156]) else {
        return false;
    };
    let trimmed = chksum_str.trim_matches(|c: char| c == '\0' || c == ' ');
    let Ok(expected) = u32::from_str_radix(trimmed, 8) else {
        return false;
    };
    let mut computed: u32 = 0;
    for (i, &b) in block.iter().enumerate() {
        computed += if (148..156).contains(&i) {
            b' ' as u32
        } else {
            b as u32
        };
    }
    computed == expected && block[0] != 0
}

fn derive_inner_filename(path: &Path, format: ArchiveFormat) -> String {
    let fname = path
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "payload".to_string());
    let lower = fname.to_ascii_lowercase();
    let suffix = match format {
        ArchiveFormat::Gzip => ".gz",
        ArchiveFormat::Zstd => ".zst",
        ArchiveFormat::Xz => ".xz",
        ArchiveFormat::Bzip2 => ".bz2",
        _ => "",
    };
    if !suffix.is_empty() && lower.ends_with(suffix) && fname.len() > suffix.len() {
        return fname[..fname.len() - suffix.len()].to_string();
    }
    format!("{fname}.out")
}
