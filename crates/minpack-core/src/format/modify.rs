use crate::encoding::EncodingChoice;
use crate::error::{CoreError, CoreResult};
use crate::format::mpk_fmt::{
    MAX_MPK_IN_RAM_MODIFY_BYTES, MpkDriver, RamMpkEntry, write_mpk_from_ram_entries,
};
use crate::format::split::BackingSource;
use crate::format::zip_fmt::{emit_progress, file_mtime_zip, map_zip_err};
use crate::format::{
    ArchiveFormat, OpenedArchive, PartialFileGuard, collect_input_files_with_cancel,
    create_archive, detect_format, map_level_to_zstd, system_time_to_unix_i64,
};
use crate::progress::{
    Argon2Preset, CancelToken, CompressOptions, CreateFormat, ExtractOptions, NoopProgress,
    OverwritePolicy, ProgressSink, SmartExtractMode, num_threads_default,
};
use crate::security::{sanitize_archive_path, to_windows_long_path};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::fs::{self, File};
use std::io::{BufWriter, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;
use zeroize::Zeroizing;
use zip::{AesMode, CompressionMethod, ZipArchive, ZipWriter};

static TEMP_SEQ: AtomicU64 = AtomicU64::new(1);

#[derive(Debug, Clone)]
pub enum ArchiveMutation {
    /// Add one or more disk files/directories under `target_dir` inside the archive (`""` = root).
    AddFiles {
        inputs: Vec<PathBuf>,
        target_dir: String,
    },
    /// Delete entries matching these normalized archive paths (and any children if directory).
    DeletePaths(Vec<String>),
    /// Rename a single file or directory prefix inside the archive.
    RenamePath { from: String, to: String },
}

#[derive(Debug, Clone)]
pub struct ModifyOptions {
    pub level: i32,
    pub threads: usize,
    pub password: Option<Zeroizing<String>>,
    pub keyfile_path: Option<PathBuf>,
    pub argon2_preset: Argon2Preset,
    pub skip_os_junk: bool,
    pub solid: bool,
}

impl Default for ModifyOptions {
    fn default() -> Self {
        Self {
            level: 5,
            threads: num_threads_default(),
            password: None,
            keyfile_path: None,
            argon2_preset: Argon2Preset::Balanced,
            skip_os_junk: true,
            solid: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModifyReport {
    pub archive_path: String,
    pub added_count: u64,
    pub deleted_count: u64,
    pub renamed_count: u64,
    pub output_bytes: u64,
    pub elapsed_ms: u64,
}

/// Atomically modifies an existing `.zip`, `.mpk` v2, or `.7z` archive in place
/// (writes to a sibling temp file, flushes, and atomically swaps on success).
///
/// - `.zip`: Lossless `raw_copy_file` / `raw_copy_file_rename` for untouched entries (no re-compression).
/// - `.mpk` v2: Fresh random `salt` + `base_nonce` re-encryption (zero GCM nonce reuse).
/// - `.7z`: Atomic repack with `[AES, LZMA2]` + `2^19` KDF.
pub fn modify_archive(
    archive_path: &Path,
    mutations: &[ArchiveMutation],
    opts: &ModifyOptions,
    task_id: &str,
    progress: &dyn ProgressSink,
    cancel: &CancelToken,
) -> CoreResult<ModifyReport> {
    if mutations.is_empty() {
        let sz = fs::metadata(to_windows_long_path(archive_path))
            .map(|m| m.len())
            .unwrap_or(0);
        return Ok(ModifyReport {
            archive_path: archive_path.to_string_lossy().into_owned(),
            added_count: 0,
            deleted_count: 0,
            renamed_count: 0,
            output_bytes: sz,
            elapsed_ms: 0,
        });
    }

    let format = detect_format(archive_path)?;
    match format {
        ArchiveFormat::Zip => {
            modify_zip_lossless(archive_path, mutations, opts, task_id, progress, cancel)
        }
        ArchiveFormat::MpkVault => {
            modify_mpk_in_ram(archive_path, mutations, opts, task_id, progress, cancel)
        }
        ArchiveFormat::SevenZ => modify_via_repack(
            archive_path,
            CreateFormat::SevenZ,
            mutations,
            opts,
            task_id,
            progress,
            cancel,
        ),
        other => Err(CoreError::ReadOnlyFormat(other.display_name().to_string())),
    }
}

fn modify_zip_lossless(
    archive_path: &Path,
    mutations: &[ArchiveMutation],
    opts: &ModifyOptions,
    task_id: &str,
    progress: &dyn ProgressSink,
    cancel: &CancelToken,
) -> CoreResult<ModifyReport> {
    let started = Instant::now();
    let long_src = to_windows_long_path(archive_path);

    let mut delete_set: HashSet<String> = HashSet::new();
    let mut renames: Vec<(String, String)> = Vec::new();
    let mut additions: Vec<(Vec<PathBuf>, String)> = Vec::new();

    for m in mutations {
        match m {
            ArchiveMutation::DeletePaths(paths) => {
                for p in paths {
                    let norm = sanitize_mutation_path(p, false)?;
                    if !norm.is_empty() {
                        delete_set.insert(norm);
                    }
                }
            }
            ArchiveMutation::RenamePath { from, to } => {
                let f = sanitize_mutation_path(from, false)?;
                let t = sanitize_mutation_path(to, false)?;
                if !f.is_empty() && !t.is_empty() && f != t {
                    renames.push((f, t));
                }
            }
            ArchiveMutation::AddFiles { inputs, target_dir } => {
                additions.push((inputs.clone(), sanitize_mutation_path(target_dir, true)?));
            }
        }
    }

    let tmp_path = sibling_temp_path(archive_path, "mod");
    let long_tmp = to_windows_long_path(&tmp_path);
    let mut partial_guard = PartialFileGuard::new(long_tmp.clone());

    let mut added_count = 0u64;
    let mut deleted_count = 0u64;
    let mut renamed_count = 0u64;

    {
        let opened = OpenedArchive::open(archive_path, None, None, EncodingChoice::Auto)?;
        let mut reader = ZipArchive::new(File::open(&long_src)?).map_err(map_zip_err)?;
        let has_existing_encrypted = opened.vfs.summary.has_encrypted_entries;

        // Detect existing archive's dominant method (Zstd vs Deflated) so added entries stay consistent
        let uses_zstd = opened
            .driver
            .entries()
            .iter()
            .any(|e| !e.is_dir && e.compression_method.eq_ignore_ascii_case("zstd"));

        // Collect names of new files to replace colliding old paths cleanly
        let mut new_items_collected = Vec::new();
        let mut overwrite_names: HashSet<String> = HashSet::new();
        for (inputs, target_dir) in &additions {
            let items = collect_input_files_with_cancel(inputs, opts.skip_os_junk, cancel)?;
            for mut item in items {
                if !target_dir.is_empty() {
                    item.archive_rel_path = format!("{target_dir}/{}", item.archive_rel_path);
                }
                overwrite_names.insert(norm_archive_path(&item.archive_rel_path));
                new_items_collected.push(item);
            }
        }

        // If adding files into an already-encrypted ZIP, require & verify the existing password
        // so plaintext files aren't silently mixed or encrypted with a mismatched password.
        let adding_any_file = new_items_collected.iter().any(|i| !i.is_dir);
        let pw_opt = opts
            .password
            .as_ref()
            .map(|p| p.as_str())
            .filter(|s| !s.is_empty());
        if adding_any_file && has_existing_encrypted {
            let pw = pw_opt.ok_or(CoreError::PasswordRequired {
                headers_encrypted: false,
            })?;
            if let Some(enc_entry) = opened
                .driver
                .entries()
                .iter()
                .find(|e| !e.is_dir && e.encrypted)
            {
                let _ = opened
                    .driver
                    .read_entry_bytes(enc_entry.id, Some(pw.as_bytes()), 1024 * 1024)
                    .or_else(|e| match e {
                        CoreError::PreviewTooLarge { .. } => Ok(Vec::new()),
                        other => Err(other),
                    })?;
            }
        }

        let out_file = File::create(&long_tmp)?;
        let mut writer = ZipWriter::new(BufWriter::with_capacity(512 * 1024, out_file));

        let count = reader.len();
        let total_ops = (count + new_items_collected.len()) as u64;
        let mut ops_done = 0u64;
        let mut bytes_done = 0u64;
        let bytes_total: u64 = opened
            .driver
            .entries()
            .iter()
            .map(|e| e.compressed_size)
            .sum::<u64>()
            .saturating_add(new_items_collected.iter().map(|i| i.size).sum::<u64>());

        for i in 0..count {
            if cancel.is_cancelled() {
                return Err(CoreError::Cancelled);
            }
            let entry = reader.by_index_raw(i).map_err(map_zip_err)?;
            let decoded = opened
                .decoded_paths
                .get(i)
                .cloned()
                .unwrap_or_else(|| String::from_utf8_lossy(entry.name_raw()).into_owned());
            let is_dir = entry.is_dir();
            let comp_sz = entry.compressed_size();
            let norm = norm_archive_path(&decoded);

            if is_deleted(&norm, &delete_set) {
                deleted_count += 1;
                ops_done += 1;
                continue;
            }

            let mut final_norm = norm.clone();
            for (from, to) in &renames {
                if final_norm == *from {
                    final_norm = to.clone();
                    renamed_count += 1;
                } else if let Some(rest) = final_norm.strip_prefix(&format!("{from}/")) {
                    final_norm = format!("{to}/{rest}");
                    renamed_count += 1;
                }
            }

            // If an added file explicitly replaces this path, skip old entry
            if !is_dir && overwrite_names.contains(&final_norm) {
                ops_done += 1;
                continue;
            }

            let final_name = if is_dir {
                format!("{final_norm}/")
            } else {
                final_norm.clone()
            };

            if final_norm != norm {
                writer
                    .raw_copy_file_rename(entry, final_name)
                    .map_err(map_zip_err)?;
            } else {
                writer.raw_copy_file(entry).map_err(map_zip_err)?;
            }
            ops_done += 1;
            bytes_done = bytes_done.saturating_add(comp_sz);
            emit_progress(
                progress,
                task_id,
                "modifying",
                &final_norm,
                ops_done,
                total_ops,
                bytes_done,
                bytes_total,
                started,
            );
        }

        // Write newly added files/dirs preserving compression method & mtime
        let (method, zip_level) = if opts.level <= 0 {
            (CompressionMethod::Stored, None)
        } else if uses_zstd {
            (
                CompressionMethod::Zstd,
                Some(map_level_to_zstd(opts.level) as i64),
            )
        } else {
            (
                CompressionMethod::Deflated,
                Some(opts.level.clamp(1, 9) as i64),
            )
        };

        let mut copy_buf = vec![0u8; 64 * 1024];
        for item in &new_items_collected {
            if cancel.is_cancelled() {
                return Err(CoreError::Cancelled);
            }
            let mtime = file_mtime_zip(&item.disk_path);
            if item.is_dir {
                let mut dir_opts = zip::write::SimpleFileOptions::default()
                    .compression_method(CompressionMethod::Stored);
                if let Some(dt) = mtime {
                    dir_opts = dir_opts.last_modified_time(dt);
                }
                writer
                    .add_directory(&item.archive_rel_path, dir_opts)
                    .map_err(map_zip_err)?;
            } else {
                let mut fo = zip::write::FileOptions::<()>::default()
                    .compression_method(method)
                    .compression_level(zip_level)
                    .large_file(item.size > 3_500_000_000);
                if let Some(dt) = mtime {
                    fo = fo.last_modified_time(dt);
                }
                if let Some(p) = pw_opt {
                    fo = fo.with_aes_encryption(AesMode::Aes256, p);
                }
                writer
                    .start_file(&item.archive_rel_path, fo)
                    .map_err(map_zip_err)?;
                let mut src = File::open(to_windows_long_path(&item.disk_path))?;
                loop {
                    if cancel.is_cancelled() {
                        return Err(CoreError::Cancelled);
                    }
                    let n = src.read(&mut copy_buf)?;
                    if n == 0 {
                        break;
                    }
                    writer.write_all(&copy_buf[..n])?;
                    bytes_done = bytes_done.saturating_add(n as u64);
                }
                added_count += 1;
            }
            ops_done += 1;
            emit_progress(
                progress,
                task_id,
                "modifying",
                &item.archive_rel_path,
                ops_done,
                total_ops,
                bytes_done,
                bytes_total,
                started,
            );
        }

        let mut bw = writer.finish().map_err(map_zip_err)?;
        bw.flush()?;
    }

    replace_file_atomic(&long_tmp, &long_src)?;
    partial_guard.defuse();

    let output_bytes = fs::metadata(&long_src).map(|m| m.len()).unwrap_or(0);
    Ok(ModifyReport {
        archive_path: archive_path.to_string_lossy().into_owned(),
        added_count,
        deleted_count,
        renamed_count,
        output_bytes,
        elapsed_ms: started.elapsed().as_millis() as u64,
    })
}

/// Zero-disk in-RAM modification for `.mpk` v2 vaults (strictly capped at 256 MiB total
/// uncompressed size): decrypts surviving entries strictly into `Zeroizing<Vec<u8>>` RAM buffers,
/// applies delete/rename/add mutations in memory, and writes a fresh vault with a brand-new random
/// `salt` + `base_nonce` (0 plaintext bytes EVER written to `%TEMP%` or disk!).
fn modify_mpk_in_ram(
    archive_path: &Path,
    mutations: &[ArchiveMutation],
    opts: &ModifyOptions,
    task_id: &str,
    progress: &dyn ProgressSink,
    cancel: &CancelToken,
) -> CoreResult<ModifyReport> {
    let started = Instant::now();
    let pw_bytes = opts
        .password
        .as_ref()
        .map(|p| p.as_bytes())
        .filter(|b| !b.is_empty());

    let driver = MpkDriver::open_source(
        BackingSource::from_path(archive_path)?,
        pw_bytes,
        opts.keyfile_path.as_deref(),
    )?;

    let mut delete_set: HashSet<String> = HashSet::new();
    let mut renames: Vec<(String, String)> = Vec::new();
    let mut additions: Vec<(Vec<PathBuf>, String)> = Vec::new();

    for m in mutations {
        match m {
            ArchiveMutation::DeletePaths(paths) => {
                for p in paths {
                    let norm = sanitize_mutation_path(p, false)?;
                    if !norm.is_empty() {
                        delete_set.insert(norm);
                    }
                }
            }
            ArchiveMutation::RenamePath { from, to } => {
                let f = sanitize_mutation_path(from, false)?;
                let t = sanitize_mutation_path(to, false)?;
                if !f.is_empty() && !t.is_empty() && f != t {
                    renames.push((f, t));
                }
            }
            ArchiveMutation::AddFiles { inputs, target_dir } => {
                additions.push((inputs.clone(), sanitize_mutation_path(target_dir, true)?));
            }
        }
    }

    // Collect newly added items & pre-check total RAM cap BEFORE decrypting any payloads!
    let mut new_items_collected = Vec::new();
    let mut overwrite_names: HashSet<String> = HashSet::new();
    for (inputs, target_dir) in &additions {
        let items = collect_input_files_with_cancel(inputs, opts.skip_os_junk, cancel)?;
        for mut item in items {
            if !target_dir.is_empty() {
                item.archive_rel_path = format!("{target_dir}/{}", item.archive_rel_path);
            }
            overwrite_names.insert(norm_archive_path(&item.archive_rel_path));
            new_items_collected.push(item);
        }
    }

    let mut estimated_ram: u64 = 0;
    for entry in &driver.index.entries {
        let norm = norm_archive_path(&entry.path);
        if is_deleted(&norm, &delete_set) {
            continue;
        }
        let mut final_norm = norm.clone();
        for (from, to) in &renames {
            if final_norm == *from {
                final_norm = to.clone();
            } else if let Some(rest) = final_norm.strip_prefix(&format!("{from}/")) {
                final_norm = format!("{to}/{rest}");
            }
        }
        if !entry.is_dir && overwrite_names.contains(&final_norm) {
            continue;
        }
        estimated_ram = estimated_ram.saturating_add(entry.size);
    }
    for item in &new_items_collected {
        if !item.is_dir {
            estimated_ram = estimated_ram.saturating_add(item.size);
        }
    }

    if estimated_ram > MAX_MPK_IN_RAM_MODIFY_BYTES {
        return Err(CoreError::Other(format!(
            "Vault modification exceeds the {} MiB zero-disk in-RAM limit ({:.1} MiB required); extract and re-create the vault to avoid writing plaintext to temp storage.",
            MAX_MPK_IN_RAM_MODIFY_BYTES / (1024 * 1024),
            estimated_ram as f64 / (1024.0 * 1024.0)
        )));
    }

    let mut added_count = 0u64;
    let mut deleted_count = 0u64;
    let mut renamed_count = 0u64;
    let mut ram_entries: Vec<RamMpkEntry> =
        Vec::with_capacity(driver.index.entries.len() + new_items_collected.len());

    // 1. Decrypt surviving entries strictly into Zeroizing<Vec<u8>> RAM buffers
    for (idx, entry) in driver.index.entries.iter().enumerate() {
        if cancel.is_cancelled() {
            return Err(CoreError::Cancelled);
        }
        let norm = norm_archive_path(&entry.path);
        if is_deleted(&norm, &delete_set) {
            deleted_count += 1;
            continue;
        }
        let mut final_norm = norm.clone();
        for (from, to) in &renames {
            if final_norm == *from {
                final_norm = to.clone();
                renamed_count += 1;
            } else if let Some(rest) = final_norm.strip_prefix(&format!("{from}/")) {
                final_norm = format!("{to}/{rest}");
                renamed_count += 1;
            }
        }
        if !entry.is_dir && overwrite_names.contains(&final_norm) {
            continue;
        }
        let data = if entry.is_dir {
            Zeroizing::new(Vec::new())
        } else {
            driver.decrypt_entry_zeroized(idx, cancel)?
        };
        ram_entries.push(RamMpkEntry {
            path: final_norm,
            is_dir: entry.is_dir,
            modified_ts: entry.modified_ts,
            data,
        });
    }
    drop(driver);

    // 2. Load newly added files strictly into Zeroizing<Vec<u8>> RAM buffers
    let mut running_ram: u64 = ram_entries.iter().map(|e| e.data.len() as u64).sum();
    for item in &new_items_collected {
        if cancel.is_cancelled() {
            return Err(CoreError::Cancelled);
        }
        let norm = norm_archive_path(&item.archive_rel_path);
        let disk = to_windows_long_path(&item.disk_path);
        let modified_ts = fs::metadata(&disk)
            .ok()
            .and_then(|m| m.modified().ok())
            .and_then(system_time_to_unix_i64);
        if item.is_dir {
            ram_entries.push(RamMpkEntry {
                path: norm,
                is_dir: true,
                modified_ts,
                data: Zeroizing::new(Vec::new()),
            });
        } else {
            let mut plain = Zeroizing::new(Vec::with_capacity(item.size as usize));
            let mut f = File::open(&disk)?;
            let mut buf = [0u8; 64 * 1024];
            loop {
                if cancel.is_cancelled() {
                    return Err(CoreError::Cancelled);
                }
                let n = f.read(&mut buf)?;
                if n == 0 {
                    break;
                }
                running_ram = running_ram.saturating_add(n as u64);
                if running_ram > MAX_MPK_IN_RAM_MODIFY_BYTES {
                    return Err(CoreError::Other(format!(
                        "Vault modification exceeded the {} MiB zero-disk in-RAM limit while reading '{}'.",
                        MAX_MPK_IN_RAM_MODIFY_BYTES / (1024 * 1024),
                        item.archive_rel_path
                    )));
                }
                plain.extend_from_slice(&buf[..n]);
            }
            ram_entries.push(RamMpkEntry {
                path: norm,
                is_dir: false,
                modified_ts,
                data: plain,
            });
            added_count += 1;
        }
    }

    // 3. Re-encrypt directly from zeroized RAM with brand-new salt + base_nonce and swap atomically
    let tmp_out = sibling_temp_path(archive_path, "mod");
    let long_tmp = to_windows_long_path(&tmp_out);
    let mut partial_guard = PartialFileGuard::new(long_tmp.clone());

    let comp_opts = CompressOptions {
        format: CreateFormat::MpkVault,
        level: opts.level,
        threads: opts.threads,
        password: opts.password.clone(),
        keyfile_path: opts.keyfile_path.clone(),
        encrypt_headers: true,
        argon2_preset: opts.argon2_preset,
        skip_os_junk: opts.skip_os_junk,
        solid: opts.solid,
        split_size_bytes: None,
    };

    let _ = write_mpk_from_ram_entries(
        &ram_entries,
        &tmp_out,
        &comp_opts,
        task_id,
        progress,
        cancel,
    )?;
    drop(ram_entries);

    let long_dst = to_windows_long_path(archive_path);
    replace_file_atomic(&long_tmp, &long_dst)?;
    partial_guard.defuse();

    let output_bytes = fs::metadata(&long_dst).map(|m| m.len()).unwrap_or(0);
    Ok(ModifyReport {
        archive_path: archive_path.to_string_lossy().into_owned(),
        added_count,
        deleted_count,
        renamed_count,
        output_bytes,
        elapsed_ms: started.elapsed().as_millis() as u64,
    })
}

/// Safe atomic repack for `.mpk` v2 (guarantees fresh salt + base_nonce so no AES-GCM nonce
/// is ever reused!) and `.7z` (guarantees valid solid block + `[AES, LZMA2]` + `2^19` KDF).
#[allow(clippy::too_many_arguments)]
fn modify_via_repack(
    archive_path: &Path,
    create_fmt: CreateFormat,
    mutations: &[ArchiveMutation],
    opts: &ModifyOptions,
    task_id: &str,
    progress: &dyn ProgressSink,
    cancel: &CancelToken,
) -> CoreResult<ModifyReport> {
    let started = Instant::now();
    let pw_bytes = opts
        .password
        .as_ref()
        .map(|p| p.as_bytes())
        .filter(|b| !b.is_empty());

    let opened = OpenedArchive::open(
        archive_path,
        pw_bytes,
        opts.keyfile_path.as_deref(),
        EncodingChoice::Auto,
    )?;

    // Stage extracted contents in a private auto-cleaned temp workspace
    let stage_dir = tempfile::Builder::new().prefix("minpack_mod_").tempdir()?;
    let root = stage_dir.path().to_path_buf();

    let extract_opts = ExtractOptions {
        mode: SmartExtractMode::Direct,
        overwrite: OverwritePolicy::Overwrite,
        password: opts.password.clone(),
        keyfile_path: opts.keyfile_path.clone(),
        strip_os_junk: false,
        allow_high_ratio: true,
        threads: opts.threads,
        encoding_override: None,
        restore_mtime: true,
        flat_extract: false,
    };
    opened.extract(None, &root, &extract_opts, task_id, &NoopProgress, cancel)?;
    drop(opened);

    let mut added_count = 0u64;
    let mut deleted_count = 0u64;
    let mut renamed_count = 0u64;

    // Apply mutations cleanly on the staged tree (strictly contained inside `root`)
    for m in mutations {
        if cancel.is_cancelled() {
            return Err(CoreError::Cancelled);
        }
        match m {
            ArchiveMutation::DeletePaths(paths) => {
                for p in paths {
                    let rel = sanitize_archive_path(p)?;
                    if rel.as_os_str().is_empty() {
                        return Err(CoreError::ZipSlipBlocked(p.clone()));
                    }
                    let target = to_windows_long_path(&root.join(&rel));
                    match fs::symlink_metadata(&target) {
                        Ok(meta) => {
                            if meta.file_type().is_symlink() {
                                return Err(CoreError::ZipSlipBlocked(p.clone()));
                            }
                            if meta.is_dir() {
                                fs::remove_dir_all(&target)?;
                            } else {
                                fs::remove_file(&target)?;
                            }
                            deleted_count += 1;
                        }
                        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                        Err(e) => return Err(CoreError::Io(e)),
                    }
                }
            }
            ArchiveMutation::RenamePath { from, to } => {
                let f_rel = sanitize_archive_path(from)?;
                let t_rel = sanitize_archive_path(to)?;
                if f_rel.as_os_str().is_empty() || t_rel.as_os_str().is_empty() {
                    return Err(CoreError::ZipSlipBlocked(format!("{from} -> {to}")));
                }
                if f_rel == t_rel {
                    continue;
                }
                let src_p = to_windows_long_path(&root.join(&f_rel));
                let dst_p = to_windows_long_path(&root.join(&t_rel));
                match fs::symlink_metadata(&src_p) {
                    Ok(meta) => {
                        if meta.file_type().is_symlink() {
                            return Err(CoreError::ZipSlipBlocked(from.clone()));
                        }
                        if let Some(parent) = dst_p.parent() {
                            fs::create_dir_all(parent)?;
                        }
                        fs::rename(&src_p, &dst_p)?;
                        renamed_count += 1;
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                    Err(e) => return Err(CoreError::Io(e)),
                }
            }
            ArchiveMutation::AddFiles { inputs, target_dir } => {
                let t_rel = if target_dir.trim().is_empty() {
                    PathBuf::new()
                } else {
                    sanitize_archive_path(target_dir)?
                };
                let base_dst = if t_rel.as_os_str().is_empty() {
                    root.clone()
                } else {
                    root.join(&t_rel)
                };
                fs::create_dir_all(to_windows_long_path(&base_dst))?;
                let collected = collect_input_files_with_cancel(inputs, opts.skip_os_junk, cancel)?;
                for item in collected {
                    let rel_item = sanitize_archive_path(&item.archive_rel_path)?;
                    if rel_item.as_os_str().is_empty() {
                        continue;
                    }
                    let dst = to_windows_long_path(&base_dst.join(&rel_item));
                    if item.is_dir {
                        fs::create_dir_all(&dst)?;
                    } else {
                        if let Some(p) = dst.parent() {
                            fs::create_dir_all(p)?;
                        }
                        fs::copy(to_windows_long_path(&item.disk_path), &dst)?;
                        added_count += 1;
                    }
                }
            }
        }
    }

    // Collect top-level children of `root` so archive paths remain relative without a wrapper folder
    let mut top_inputs = Vec::new();
    for entry in fs::read_dir(&root)? {
        top_inputs.push(entry?.path());
    }

    let tmp_out = sibling_temp_path(archive_path, "mod");
    let long_tmp = to_windows_long_path(&tmp_out);
    let mut partial_guard = PartialFileGuard::new(long_tmp.clone());

    let comp_opts = CompressOptions {
        format: create_fmt,
        level: opts.level,
        threads: opts.threads,
        password: opts.password.clone(),
        keyfile_path: opts.keyfile_path.clone(),
        encrypt_headers: true,
        argon2_preset: opts.argon2_preset,
        skip_os_junk: opts.skip_os_junk,
        solid: opts.solid,
        split_size_bytes: None,
    };

    let _ = create_archive(&top_inputs, &tmp_out, &comp_opts, task_id, progress, cancel)?;
    let long_dst = to_windows_long_path(archive_path);
    replace_file_atomic(&long_tmp, &long_dst)?;
    partial_guard.defuse();

    let output_bytes = fs::metadata(&long_dst).map(|m| m.len()).unwrap_or(0);
    Ok(ModifyReport {
        archive_path: archive_path.to_string_lossy().into_owned(),
        added_count,
        deleted_count,
        renamed_count,
        output_bytes,
        elapsed_ms: started.elapsed().as_millis() as u64,
    })
}

fn sanitize_mutation_path(raw: &str, allow_empty: bool) -> CoreResult<String> {
    if allow_empty && raw.trim().is_empty() {
        return Ok(String::new());
    }
    let clean = sanitize_archive_path(raw)?;
    let joined = clean
        .components()
        .map(|c| c.as_os_str().to_string_lossy().into_owned())
        .collect::<Vec<_>>()
        .join("/");
    if joined.is_empty() && !allow_empty {
        return Err(CoreError::ZipSlipBlocked(raw.to_string()));
    }
    Ok(joined)
}

fn norm_archive_path(p: &str) -> String {
    p.split(['/', '\\'])
        .filter(|s| !s.is_empty() && *s != ".")
        .collect::<Vec<_>>()
        .join("/")
}

fn is_deleted(path: &str, delete_set: &HashSet<String>) -> bool {
    if delete_set.contains(path) {
        return true;
    }
    for del in delete_set {
        if path.starts_with(&format!("{del}/")) {
            return true;
        }
    }
    false
}

pub(crate) fn sibling_temp_path(target: &Path, tag: &str) -> PathBuf {
    let fname = target
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "archive".to_string());
    let seq = TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let unique = format!(
        ".{fname}.minpack-{tag}-{}-{}-{seq}.tmp",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    );
    target
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .map(|p| p.join(&unique))
        .unwrap_or_else(|| PathBuf::from(&unique))
}

pub(crate) fn replace_file_atomic(tmp_src: &Path, dst: &Path) -> CoreResult<()> {
    // Keep a transient rollback backup on Windows where rename cannot replace an existing file directly
    let backup = to_windows_long_path(&sibling_temp_path(dst, "bak"));
    let had_dst = dst.exists();
    if had_dst {
        rename_with_retry(dst, &backup)?;
    }
    match rename_with_retry(tmp_src, dst) {
        Ok(()) => {
            if had_dst {
                let _ = fs::remove_file(&backup);
            }
            Ok(())
        }
        Err(e) => {
            if had_dst
                && backup.exists()
                && let Err(rb_err) = rename_with_retry(&backup, dst)
            {
                return Err(CoreError::Other(format!(
                    "Atomic replace failed ({e}) and rollback restore of {} also failed ({rb_err}); backup preserved at {}",
                    dst.display(),
                    backup.display()
                )));
            }
            Err(CoreError::Io(e))
        }
    }
}

fn rename_with_retry(src: &Path, dst: &Path) -> std::io::Result<()> {
    let mut last_err = None;
    for attempt in 0..5u32 {
        match fs::rename(src, dst) {
            Ok(()) => return Ok(()),
            Err(e) => {
                last_err = Some(e);
                if attempt < 4 {
                    std::thread::sleep(std::time::Duration::from_millis(25 * (attempt as u64 + 1)));
                }
            }
        }
    }
    Err(last_err.unwrap_or_else(|| std::io::Error::other("rename failed")))
}
