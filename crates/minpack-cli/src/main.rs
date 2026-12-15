use clap::{Parser, Subcommand, ValueEnum};
use minpack_core::{
    Argon2Preset, CancelToken, CompressOptions, CreateFormat, EncodingChoice, ExtractOptions,
    NoopProgress, OpenedArchive, OverwritePolicy, ProgressEvent, ProgressSink, SmartExtractMode,
    create_archive, num_threads_default, rewrite_zip_utf8,
};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Instant;
use zeroize::Zeroizing;

#[derive(Parser)]
#[command(
    name = "mpk",
    version,
    about = "MinPack CLI — Multi-Core Rust Archiver (.zip, .7z, .rar, .tar.zst, .iso, .mpk Argon2id Vault)"
)]
struct Cli {
    #[command(subcommand)]
    command: Commands,
}

#[derive(Clone, Copy, ValueEnum)]
enum CliEncoding {
    Auto,
    Utf8,
    Cp1258,
    ShiftJis,
    Gb18030,
    EucKr,
    Windows1252,
    Cp437,
    Cp850,
    Tcvn3,
}

impl From<CliEncoding> for EncodingChoice {
    fn from(v: CliEncoding) -> Self {
        match v {
            CliEncoding::Auto => Self::Auto,
            CliEncoding::Utf8 => Self::Utf8,
            CliEncoding::Cp1258 => Self::Cp1258,
            CliEncoding::ShiftJis => Self::ShiftJis,
            CliEncoding::Gb18030 => Self::Gb18030,
            CliEncoding::EucKr => Self::EucKr,
            CliEncoding::Windows1252 => Self::Windows1252,
            CliEncoding::Cp437 => Self::Cp437,
            CliEncoding::Cp850 => Self::Cp850,
            CliEncoding::Tcvn3 => Self::Tcvn3,
        }
    }
}

#[derive(Clone, Copy, ValueEnum)]
enum CliFormat {
    Zip,
    ZipZstd,
    #[value(name = "7z")]
    SevenZ,
    #[value(name = "tar.zst")]
    TarZst,
    #[value(name = "tar.gz")]
    TarGz,
    #[value(name = "tar.xz")]
    TarXz,
    Mpk,
}

impl From<CliFormat> for CreateFormat {
    fn from(f: CliFormat) -> Self {
        match f {
            CliFormat::Zip => Self::Zip,
            CliFormat::ZipZstd => Self::ZipZstd,
            CliFormat::SevenZ => Self::SevenZ,
            CliFormat::TarZst => Self::TarZst,
            CliFormat::TarGz => Self::TarGz,
            CliFormat::TarXz => Self::TarXz,
            CliFormat::Mpk => Self::MpkVault,
        }
    }
}

#[derive(Clone, Copy, ValueEnum)]
enum CliExtractMode {
    Smart,
    Direct,
    Subfolder,
}

#[derive(Clone, Copy, ValueEnum)]
enum CliOverwrite {
    Overwrite,
    Skip,
    Rename,
}

#[derive(Clone, Copy, ValueEnum)]
enum CliArgon2 {
    Fast,
    Balanced,
    Paranoid,
}

#[derive(Subcommand)]
enum Commands {
    /// List archive entries with automatic Vietnamese/CJK mojibake repair
    #[command(alias = "list")]
    L {
        archive: PathBuf,
        #[arg(long, value_enum, default_value_t = CliEncoding::Auto)]
        encoding: CliEncoding,
        #[arg(short, long)]
        password: Option<String>,
        #[arg(long)]
        keyfile: Option<PathBuf>,
        #[arg(long)]
        json: bool,
    },

    /// Extract archive using multi-core engine & Smart Folder layout
    #[command(alias = "extract")]
    X {
        archive: PathBuf,
        #[arg(short, long)]
        output: Option<PathBuf>,
        #[arg(long, value_enum, default_value_t = CliExtractMode::Smart)]
        mode: CliExtractMode,
        #[arg(long, value_enum, default_value_t = CliOverwrite::Overwrite)]
        overwrite: CliOverwrite,
        #[arg(long, value_enum, default_value_t = CliEncoding::Auto)]
        encoding: CliEncoding,
        #[arg(short, long)]
        password: Option<String>,
        #[arg(long)]
        keyfile: Option<PathBuf>,
        #[arg(short = 'j', long)]
        threads: Option<usize>,
    },

    /// Create a new archive (.zip, .7z, .tar.zst, .tar.gz, .tar.xz, or .mpk Argon2id Vault)
    #[command(alias = "add")]
    A {
        output: PathBuf,
        #[arg(required = true)]
        inputs: Vec<PathBuf>,
        #[arg(short, long, value_enum)]
        format: Option<CliFormat>,
        #[arg(short, long, default_value_t = 5)]
        level: i32,
        #[arg(short, long)]
        password: Option<String>,
        #[arg(long)]
        keyfile: Option<PathBuf>,
        #[arg(long, value_enum, default_value_t = CliArgon2::Balanced)]
        argon2: CliArgon2,
        #[arg(short = 'j', long)]
        threads: Option<usize>,
    },

    /// Test full archive integrity (CRC32 / BLAKE3 / AES-256-GCM)
    #[command(alias = "test")]
    T {
        archive: PathBuf,
        #[arg(short, long)]
        password: Option<String>,
        #[arg(long)]
        keyfile: Option<PathBuf>,
    },

    /// Losslessly rewrite a broken CP1258/Shift-JIS ZIP archive into clean UTF-8 NFC headers
    FixUtf8 {
        input_zip: PathBuf,
        output_zip: PathBuf,
        #[arg(long, value_enum, default_value_t = CliEncoding::Auto)]
        encoding: CliEncoding,
    },

    /// Run multi-core compression & extraction throughput benchmark
    Bench {
        #[arg(long, default_value_t = 16)]
        size_mb: usize,
        #[arg(short = 'j', long)]
        threads: Option<usize>,
    },

    /// Manage Windows Explorer Context Menu integration (HKCU classic + Windows 11 COM DLL info)
    Shell {
        #[command(subcommand)]
        action: ShellAction,
    },

    /// Check for and install verified Ed25519-signed updates from GitHub Releases
    Update {
        /// Only check if a newer version is available without downloading
        #[arg(long)]
        check: bool,
        /// Download and apply the update automatically without interactive confirmation
        #[arg(short = 'y', long)]
        yes: bool,
    },

    /// Generate an Ed25519 release signing keypair (stores private key outside git)
    ReleaseKeygen {
        #[arg(long)]
        out: Option<PathBuf>,
    },

    /// Sign a latest.json manifest with Ed25519 and write latest.json.sig
    ReleaseSign {
        #[arg(long)]
        manifest: PathBuf,
        #[arg(long)]
        key: Option<PathBuf>,
        #[arg(long)]
        out: PathBuf,
    },

    /// Print dual SHA-256 + BLAKE3 + byte size JSON for a release asset
    ReleaseHash {
        file: PathBuf,
    },

    /// Internal detached portable swapper invoked by MinPack self-updater
    #[command(hide = true)]
    InternalApplyUpdate {
        #[arg(long)]
        wait_pid: Option<u32>,
        #[arg(long)]
        source: PathBuf,
        #[arg(long)]
        target: PathBuf,
        #[arg(long)]
        relaunch_exe: Option<String>,
        #[arg(long)]
        updated_from: Option<String>,
    },
}

#[derive(Subcommand)]
enum ShellAction {
    /// Register MinPack context menu for current user (no Admin required for HKCU menu)
    Install {
        #[arg(long)]
        app_exe: Option<PathBuf>,
        #[arg(long)]
        windows11: bool,
    },
    /// Remove MinPack Explorer context menu entries for current user
    Uninstall,
}

struct TerminalProgress {
    last_print: Mutex<Instant>,
}

impl TerminalProgress {
    fn new() -> Self {
        Self {
            last_print: Mutex::new(Instant::now() - std::time::Duration::from_secs(1)),
        }
    }
}

impl ProgressSink for TerminalProgress {
    fn on_progress(&self, ev: ProgressEvent) {
        let mut last = self.last_print.lock().unwrap();
        if ev.percent >= 99.9 || last.elapsed().as_millis() >= 120 {
            *last = Instant::now();
            let mbps = ev.speed_bps as f64 / (1024.0 * 1024.0);
            eprint!(
                "\r  [{:>5.1}%] {:>6.1} MB/s | {}/{} files | {:<40}",
                ev.percent,
                mbps,
                ev.files_done,
                ev.files_total,
                truncate_mid(&ev.current_file, 40)
            );
            let _ = std::io::stderr().flush();
        }
    }
}

fn truncate_mid(s: &str, max: usize) -> String {
    let chars: Vec<char> = s.chars().collect();
    if chars.len() <= max {
        return s.to_string();
    }
    let head = max / 2 - 2;
    let tail = max - head - 3;
    let left: String = chars[..head].iter().collect();
    let right: String = chars[chars.len() - tail..].iter().collect();
    format!("{left}...{right}")
}

fn infer_format_from_output(path: &Path) -> CreateFormat {
    let lower = path
        .file_name()
        .map(|s| s.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    if lower.ends_with(".mpk") {
        CreateFormat::MpkVault
    } else if lower.ends_with(".7z") {
        CreateFormat::SevenZ
    } else if lower.ends_with(".tar.zst") || lower.ends_with(".tzst") {
        CreateFormat::TarZst
    } else if lower.ends_with(".tar.gz") || lower.ends_with(".tgz") {
        CreateFormat::TarGz
    } else if lower.ends_with(".tar.xz") || lower.ends_with(".txz") {
        CreateFormat::TarXz
    } else {
        CreateFormat::Zip
    }
}

fn main() {
    let cli = Cli::parse();
    if let Err(err) = run(cli) {
        eprintln!("\n[MinPack Error] {err}");
        std::process::exit(1);
    }
}

fn run(cli: Cli) -> Result<(), Box<dyn std::error::Error>> {
    match cli.command {
        Commands::L {
            archive,
            encoding,
            password,
            keyfile,
            json,
        } => {
            let opened = OpenedArchive::open(
                &archive,
                password.as_deref().map(str::as_bytes),
                keyfile.as_deref(),
                encoding.into(),
            )?;

            if json {
                let payload = serde_json::json!({
                    "format": opened.driver.format(),
                    "encryption": opened.driver.encryption_summary(),
                    "encodingReport": opened.encoding_report,
                    "summary": opened.vfs.summary,
                    "entries": opened.vfs.nodes,
                });
                println!("{}", serde_json::to_string_pretty(&payload)?);
            } else {
                println!(
                    "Archive: {} [{}]",
                    archive.display(),
                    opened.driver.format().display_name()
                );
                if let Some(enc) = opened.driver.encryption_summary() {
                    println!("Encryption: {enc}");
                }
                println!(
                    "Encoding: {} (repaired={})",
                    opened.encoding_report.applied_encoding, opened.encoding_report.was_repaired
                );
                println!("{:-<76}", "");
                for node in &opened.vfs.nodes {
                    let kind = if node.is_dir { "DIR " } else { "FILE" };
                    println!("{kind} {:>12}  {}", node.size, node.path);
                }
                println!("{:-<76}", "");
                println!(
                    "Total: {} files, {} dirs | {} -> {} ({:.1}% saved)",
                    opened.vfs.summary.total_files,
                    opened.vfs.summary.total_dirs,
                    opened.vfs.summary.total_uncompressed,
                    opened.archive_size,
                    opened.vfs.summary.ratio_percent
                );
            }
        }

        Commands::X {
            archive,
            output,
            mode,
            overwrite,
            encoding,
            password,
            keyfile,
            threads,
        } => {
            let dest = output.unwrap_or_else(|| {
                archive
                    .parent()
                    .filter(|p| !p.as_os_str().is_empty())
                    .map(Path::to_path_buf)
                    .unwrap_or_else(|| PathBuf::from("."))
            });
            let opened = OpenedArchive::open(
                &archive,
                password.as_deref().map(str::as_bytes),
                keyfile.as_deref(),
                encoding.into(),
            )?;
            let opts = ExtractOptions {
                mode: match mode {
                    CliExtractMode::Smart => SmartExtractMode::Smart,
                    CliExtractMode::Direct => SmartExtractMode::Direct,
                    CliExtractMode::Subfolder => SmartExtractMode::IntoSubfolder,
                },
                overwrite: match overwrite {
                    CliOverwrite::Overwrite => OverwritePolicy::Overwrite,
                    CliOverwrite::Skip => OverwritePolicy::Skip,
                    CliOverwrite::Rename => OverwritePolicy::Rename,
                },
                password: password.map(Zeroizing::new),
                keyfile_path: keyfile,
                threads: threads.unwrap_or_else(num_threads_default),
                ..Default::default()
            };
            let sink = TerminalProgress::new();
            let rep = opened.extract(None, &dest, &opts, "cli-x", &sink, &CancelToken::new())?;
            eprintln!();
            println!(
                "Extracted {} files ({} bytes) into {} in {} ms",
                rep.files_extracted, rep.bytes_written, rep.output_dir, rep.elapsed_ms
            );
        }

        Commands::A {
            output,
            inputs,
            format,
            level,
            password,
            keyfile,
            argon2,
            threads,
        } => {
            let fmt = format
                .map(CreateFormat::from)
                .unwrap_or_else(|| infer_format_from_output(&output));
            let opts = CompressOptions {
                format: fmt,
                level,
                threads: threads.unwrap_or_else(num_threads_default),
                password: password.map(Zeroizing::new),
                keyfile_path: keyfile,
                encrypt_headers: true,
                argon2_preset: match argon2 {
                    CliArgon2::Fast => Argon2Preset::Fast,
                    CliArgon2::Balanced => Argon2Preset::Balanced,
                    CliArgon2::Paranoid => Argon2Preset::Paranoid,
                },
                skip_os_junk: true,
            };
            let sink = TerminalProgress::new();
            let rep = create_archive(&inputs, &output, &opts, "cli-a", &sink, &CancelToken::new())?;
            eprintln!();
            println!(
                "Created {} ({} files, {} -> {} bytes, {:.1}% saved) in {} ms",
                rep.output_path,
                rep.files_archived,
                rep.input_bytes,
                rep.output_bytes,
                rep.ratio_percent,
                rep.elapsed_ms
            );
        }

        Commands::T {
            archive,
            password,
            keyfile,
        } => {
            let opened = OpenedArchive::open(
                &archive,
                password.as_deref().map(str::as_bytes),
                keyfile.as_deref(),
                EncodingChoice::Auto,
            )?;
            let sink = TerminalProgress::new();
            let rep = opened.verify(
                password.as_deref().map(str::as_bytes),
                "cli-t",
                &sink,
                &CancelToken::new(),
            )?;
            eprintln!();
            if rep.ok {
                println!(
                    "OK: verified {} files ({} bytes) in {} ms",
                    rep.files_checked, rep.bytes_checked, rep.elapsed_ms
                );
            } else {
                eprintln!("FAILED ({} errors):", rep.failures.len());
                for f in &rep.failures {
                    eprintln!("  - {f}");
                }
                std::process::exit(2);
            }
        }

        Commands::FixUtf8 {
            input_zip,
            output_zip,
            encoding,
        } => {
            let opened = OpenedArchive::open(&input_zip, None, None, encoding.into())?;
            let count = rewrite_zip_utf8(&input_zip, &opened.decoded_paths, &output_zip)?;
            println!(
                "Rewrote {} entries ({}) -> {}",
                count,
                opened.encoding_report.applied_encoding,
                output_zip.display()
            );
        }

        Commands::Bench { size_mb, threads } => {
            run_benchmark(size_mb.clamp(1, 256), threads.unwrap_or_else(num_threads_default))?;
        }

        Commands::Shell { action } => {
            handle_shell_command(action)?;
        }

        Commands::Update { check, yes } => {
            handle_update_command(check, yes)?;
        }

        Commands::ReleaseKeygen { out } => {
            let key_path = out.unwrap_or_else(minpack_updater::default_private_key_path);
            if key_path.exists() {
                let (_, pub_hex) = minpack_updater::sign_manifest_bytes(b"minpack-key-probe", &key_path)?;
                println!("Existing Ed25519 private key found at: {}", key_path.display());
                println!("PUBLIC_KEY_HEX={pub_hex}");
            } else {
                let pub_hex = minpack_updater::generate_release_keypair(&key_path)?;
                println!("Generated new Ed25519 private key at: {}", key_path.display());
                println!("PUBLIC_KEY_HEX={pub_hex}");
                println!("IMPORTANT: Back up this private key securely and NEVER commit it to git.");
            }
        }

        Commands::ReleaseSign { manifest, key, out } => {
            let key_path = key.unwrap_or_else(minpack_updater::default_private_key_path);
            let bytes = std::fs::read(&manifest)?;
            let (sig_b64, pub_hex) = minpack_updater::sign_manifest_bytes(&bytes, &key_path)?;
            std::fs::write(&out, format!("{sig_b64}\n"))?;
            println!(
                "Signed {} -> {} (Ed25519 pubkey {}...{})",
                manifest.display(),
                out.display(),
                &pub_hex[..12],
                &pub_hex[pub_hex.len() - 8..]
            );
        }

        Commands::ReleaseHash { file } => {
            let (sha256, blake3, size_bytes) = minpack_updater::compute_dual_hashes(&file)?;
            let payload = serde_json::json!({
                "fileName": file.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default(),
                "sha256": sha256,
                "blake3": blake3,
                "sizeBytes": size_bytes,
            });
            println!("{}", serde_json::to_string(&payload)?);
        }

        Commands::InternalApplyUpdate {
            wait_pid,
            source,
            target,
            relaunch_exe,
            updated_from,
        } => {
            minpack_updater::execute_portable_swap(
                wait_pid,
                &source,
                &target,
                relaunch_exe.as_deref(),
                updated_from.as_deref(),
            )?;
        }
    }
    Ok(())
}

fn handle_update_command(check_only: bool, auto_yes: bool) -> Result<(), Box<dyn std::error::Error>> {
    let current_exe = std::env::current_exe()?;
    let mode = minpack_updater::detect_install_mode(&current_exe);
    let current_ver = env!("CARGO_PKG_VERSION");

    println!("MinPack v{current_ver} — Checking GitHub Releases (Ed25519 verified)...");
    match minpack_updater::check_official_update(current_ver, mode, None, true)? {
        minpack_updater::CheckOutcome::UpToDate { current_version } => {
            println!("You are already on the latest version (v{current_version}).");
            return Ok(());
        }
        minpack_updater::CheckOutcome::Skipped { version } => {
            println!("Version v{version} is skipped.");
            return Ok(());
        }
        minpack_updater::CheckOutcome::UpdateAvailable(offer) => {
            println!(
                "\nNew version available: v{} -> v{} [Ed25519 Verified ✓]",
                offer.current_version, offer.manifest.version
            );
            println!("Mode: {}", offer.install_mode.label_en());
            println!(
                "Asset: {} ({:.2} MB)",
                offer.artifact.file_name,
                offer.artifact.size_bytes as f64 / (1024.0 * 1024.0)
            );
            if !offer.manifest.notes_en.is_empty() {
                println!("\nRelease Notes:\n{}", offer.manifest.notes_en);
            }
            if check_only {
                println!("\nRun `mpk update --yes` to download and install.");
                return Ok(());
            }
            if !auto_yes {
                print!("\nDownload and install v{} now? [y/N]: ", offer.manifest.version);
                let _ = std::io::stdout().flush();
                let mut answer = String::new();
                std::io::stdin().read_line(&mut answer)?;
                if !matches!(answer.trim().to_ascii_lowercase().as_str(), "y" | "yes") {
                    println!("Update cancelled.");
                    return Ok(());
                }
            }

            let staging = minpack_updater::update_staging_root().join(format!("v{}", offer.manifest.version));
            let cancel = CancelToken::new();
            let downloaded = minpack_updater::download_verified_artifact(
                &offer.artifact,
                &staging,
                true,
                &cancel,
                |p| {
                    let pct = if p.total_bytes > 0 {
                        p.bytes_done as f64 / p.total_bytes as f64 * 100.0
                    } else {
                        0.0
                    };
                    eprint!(
                        "\r  Downloading [{:>5.1}%] {:>5.1} MB/s ({:.1}/{:.1} MB)",
                        pct,
                        p.speed_bps as f64 / (1024.0 * 1024.0),
                        p.bytes_done as f64 / (1024.0 * 1024.0),
                        p.total_bytes as f64 / (1024.0 * 1024.0),
                    );
                    let _ = std::io::stderr().flush();
                },
            )?;
            eprintln!("\nSHA-256 & BLAKE3 verified ✓");
            println!("Applying update in background...");
            minpack_updater::launch_update_apply(
                &downloaded,
                offer.install_mode,
                &current_exe,
                current_ver,
                false,
            )?;
            println!("Updater started. Exiting mpk.exe for safe replacement.");
        }
    }
    Ok(())
}

fn run_benchmark(size_mb: usize, threads: usize) -> Result<(), Box<dyn std::error::Error>> {
    println!(
        "=== MinPack Multi-Core Benchmark ({} MiB mixed corpus, {} threads) ===",
        size_mb, threads
    );

    let tmp_root = std::env::temp_dir().join(format!("minpack_bench_{}", std::process::id()));
    let src_dir = tmp_root.join("corpus");
    std::fs::create_dir_all(&src_dir)?;

    // Generate deterministic mixed corpus: 8 files (JSON/text + structured binary)
    let per_file_bytes = (size_mb * 1024 * 1024) / 8;
    for i in 0..8usize {
        let mut buf = Vec::with_capacity(per_file_bytes);
        if i % 2 == 0 {
            let line = format!(
                "{{\"id\":{i},\"name\":\"Báo cáo hiệu năng đa nhân MinPack\",\"status\":\"ok\",\"payload\":\"0123456789abcdef\"}}\n"
            );
            while buf.len() < per_file_bytes {
                buf.extend_from_slice(line.as_bytes());
            }
            buf.truncate(per_file_bytes);
            std::fs::write(src_dir.join(format!("Báo_cáo_{i}.json")), &buf)?;
        } else {
            let mut state = 0x1234_5678u32.wrapping_add(i as u32 * 97);
            for j in 0..per_file_bytes {
                // Semi-compressible structured binary
                let v = if j % 3 == 0 {
                    (j & 0xFF) as u8
                } else {
                    state = state.wrapping_mul(1664525).wrapping_add(1013904223);
                    (state >> 24) as u8
                };
                buf.push(v);
            }
            std::fs::write(src_dir.join(format!("chunk_{i}.bin")), &buf)?;
        }
    }

    let cases: Vec<(&str, CreateFormat, &str, Option<&str>)> = vec![
        ("ZIP (Deflate MT)", CreateFormat::Zip, "bench.zip", None),
        ("ZIP + Zstd MT", CreateFormat::ZipZstd, "bench_zst.zip", None),
        ("TAR.ZST (MT)", CreateFormat::TarZst, "bench.tar.zst", None),
        ("7-Zip (LZMA2 MT)", CreateFormat::SevenZ, "bench.7z", None),
        (
            "MPK Vault (Argon2id+AES-GCM)",
            CreateFormat::MpkVault,
            "bench.mpk",
            Some("BenchVault!2026"),
        ),
    ];

    println!(
        "{:<30} | {:>10} | {:>10} | {:>10} | {:>8}",
        "Format", "Pack MB/s", "Unpack MB/s", "Out Size", "Saved"
    );
    println!("{:-<80}", "");

    for (label, fmt, fname, pw) in cases {
        let out_archive = tmp_root.join(fname);
        let extract_dir = tmp_root.join(format!("ext_{fname}"));
        let opts = CompressOptions {
            format: fmt,
            level: 3,
            threads,
            password: pw.map(|s| Zeroizing::new(s.to_string())),
            argon2_preset: Argon2Preset::Fast,
            ..Default::default()
        };

        let c_rep = create_archive(
            &[src_dir.clone()],
            &out_archive,
            &opts,
            "bench",
            &NoopProgress,
            &CancelToken::new(),
        )?;
        let pack_mbps = (c_rep.input_bytes as f64 / (1024.0 * 1024.0))
            / (c_rep.elapsed_ms.max(1) as f64 / 1000.0);

        let opened = OpenedArchive::open(
            &out_archive,
            pw.map(str::as_bytes),
            None,
            EncodingChoice::Auto,
        )?;
        let ext_opts = ExtractOptions {
            password: pw.map(|s| Zeroizing::new(s.to_string())),
            threads,
            ..Default::default()
        };
        let x_rep = opened.extract(
            None,
            &extract_dir,
            &ext_opts,
            "bench-x",
            &NoopProgress,
            &CancelToken::new(),
        )?;
        let unpack_mbps = (x_rep.bytes_written as f64 / (1024.0 * 1024.0))
            / (x_rep.elapsed_ms.max(1) as f64 / 1000.0);

        println!(
            "{:<30} | {:>10.1} | {:>10.1} | {:>7.2} MB | {:>6.1}%",
            label,
            pack_mbps,
            unpack_mbps,
            c_rep.output_bytes as f64 / (1024.0 * 1024.0),
            c_rep.ratio_percent
        );
    }

    let _ = std::fs::remove_dir_all(&tmp_root);
    Ok(())
}

fn handle_shell_command(action: ShellAction) -> Result<(), Box<dyn std::error::Error>> {
    #[cfg(not(windows))]
    {
        let _ = action;
        println!("Windows Explorer Shell Integration is only available on Windows.");
        return Ok(());
    }

    #[cfg(windows)]
    {
        let mpk_exe = std::env::current_exe()?;
        match action {
            ShellAction::Install { app_exe, windows11 } => {
                let gui_exe = app_exe.unwrap_or_else(|| {
                    mpk_exe
                        .parent()
                        .unwrap_or(Path::new("."))
                        .join("MinPack.exe")
                });
                let gui_str = gui_exe.to_string_lossy();
                let mpk_str = mpk_exe.to_string_lossy();

                // Register clean HKCU classic Explorer verbs (zero Admin/UAC needed!)
                let verbs: &[(&str, &str, String)] = &[
                    (
                        r"HKCU\Software\Classes\*\shell\MinPackOpen",
                        "Open with MinPack",
                        format!("\"{gui_str}\" \"%1\""),
                    ),
                    (
                        r"HKCU\Software\Classes\*\shell\MinPackSmartExtract",
                        "MinPack: Smart Extract Here",
                        format!("\"{mpk_str}\" x \"%1\" --mode smart"),
                    ),
                    (
                        r"HKCU\Software\Classes\Directory\shell\MinPackCompressZip",
                        "MinPack: Compress to .zip (Multi-Core)",
                        format!("\"{mpk_str}\" a \"%1.zip\" \"%1\" --format zip-zstd"),
                    ),
                    (
                        r"HKCU\Software\Classes\Directory\shell\MinPackCompressZst",
                        "MinPack: Compress to .tar.zst (Multi-Core)",
                        format!("\"{mpk_str}\" a \"%1.tar.zst\" \"%1\" --format tar.zst"),
                    ),
                ];

                for (key, label, cmd) in verbs {
                    run_reg(&["add", key, "/ve", "/d", label, "/f"])?;
                    run_reg(&["add", key, "/v", "Icon", "/d", &gui_str, "/f"])?;
                    let cmd_key = format!(r"{key}\command");
                    run_reg(&["add", &cmd_key, "/ve", "/d", cmd, "/f"])?;
                }
                println!("Installed HKCU Explorer Context Menu entries for MinPack.");
                if windows11 {
                    println!(
                        "For native top-level Windows 11 Explorer menu (IExplorerCommand COM DLL), run:\n  powershell -ExecutionPolicy Bypass -File scripts\\register-win11-shell.ps1"
                    );
                }
            }
            ShellAction::Uninstall => {
                for key in [
                    r"HKCU\Software\Classes\*\shell\MinPackOpen",
                    r"HKCU\Software\Classes\*\shell\MinPackSmartExtract",
                    r"HKCU\Software\Classes\Directory\shell\MinPackCompressZip",
                    r"HKCU\Software\Classes\Directory\shell\MinPackCompressZst",
                ] {
                    let _ = run_reg(&["delete", key, "/f"]);
                }
                println!("Removed HKCU Explorer Context Menu entries for MinPack.");
            }
        }
        Ok(())
    }
}

#[cfg(windows)]
fn run_reg(args: &[&str]) -> Result<(), Box<dyn std::error::Error>> {
    let status = std::process::Command::new("reg.exe").args(args).status()?;
    if !status.success() {
        return Err(format!("reg.exe exited with {status}").into());
    }
    Ok(())
}
