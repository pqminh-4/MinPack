mod shell_win;

use clap::{Args, Parser, Subcommand, ValueEnum};
use minpack_core::{
    ArchiveMutation, Argon2Preset, CancelToken, CompressOptions, CoreError, CreateFormat,
    EncodingChoice, ExtractOptions, ModifyOptions, NoopProgress, OpenedArchive, OverwritePolicy,
    ProgressEvent, ProgressSink, SmartExtractMode, create_archive, detect_split_volumes,
    modify_archive, num_threads_default, rewrite_zip_utf8,
};
use std::collections::HashSet;
use std::io::{IsTerminal, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::Instant;
use zeroize::{Zeroize, Zeroizing};

static ACTIVE_CANCEL: OnceLock<Mutex<Option<CancelToken>>> = OnceLock::new();
static ORIG_INPUT_MODE: AtomicU32 = AtomicU32::new(0);
static INPUT_MODE_ACTIVE: AtomicBool = AtomicBool::new(false);

fn set_active_cancel(token: Option<CancelToken>) {
    let lock = ACTIVE_CANCEL.get_or_init(|| Mutex::new(None));
    if let Ok(mut guard) = lock.lock() {
        *guard = token;
    }
}

struct ActiveCancelGuard;
impl ActiveCancelGuard {
    fn register(token: &CancelToken) -> Self {
        set_active_cancel(Some(token.clone()));
        Self
    }
}
impl Drop for ActiveCancelGuard {
    fn drop(&mut self) {
        set_active_cancel(None);
    }
}

#[cfg(windows)]
struct ConsoleCpGuard {
    orig_output_cp: u32,
}

#[cfg(windows)]
impl Drop for ConsoleCpGuard {
    fn drop(&mut self) {
        if self.orig_output_cp != 0 {
            unsafe {
                let _ = windows::Win32::System::Console::SetConsoleOutputCP(self.orig_output_cp);
            }
        }
    }
}

#[cfg(not(windows))]
struct ConsoleCpGuard;

#[cfg(windows)]
unsafe extern "system" fn console_ctrl_handler(
    _ctrl_type: u32,
) -> windows::Win32::Foundation::BOOL {
    // Restore terminal echo immediately if Ctrl+C hits during a hidden password prompt!
    if INPUT_MODE_ACTIVE.swap(false, Ordering::AcqRel) {
        use windows::Win32::System::Console::{
            CONSOLE_MODE, GetStdHandle, STD_INPUT_HANDLE, SetConsoleMode,
        };
        if let Ok(handle) = unsafe { GetStdHandle(STD_INPUT_HANDLE) } {
            let orig = ORIG_INPUT_MODE.load(Ordering::Acquire);
            let _ = unsafe { SetConsoleMode(handle, CONSOLE_MODE(orig)) };
        }
    }
    // Never call `eprintln!` here — locking stderr from the OS Ctrl-C thread can deadlock!
    if let Some(lock) = ACTIVE_CANCEL.get()
        && let Ok(mut guard) = lock.try_lock()
        && let Some(tok) = guard.take()
    {
        tok.cancel();
        return windows::Win32::Foundation::BOOL(1);
    }
    windows::Win32::Foundation::BOOL(0)
}

#[cfg(windows)]
fn init_console() -> ConsoleCpGuard {
    use windows::Win32::Foundation::BOOL;
    use windows::Win32::System::Console::{
        GetConsoleOutputCP, SetConsoleCtrlHandler, SetConsoleOutputCP,
    };
    let orig_output_cp = unsafe { GetConsoleOutputCP() };
    unsafe {
        let _ = SetConsoleOutputCP(65001);
        let _ = SetConsoleCtrlHandler(Some(console_ctrl_handler), BOOL(1));
    }
    ConsoleCpGuard { orig_output_cp }
}

#[cfg(not(windows))]
fn init_console() -> ConsoleCpGuard {
    ConsoleCpGuard
}

#[derive(Parser)]
#[command(
    name = "mpk",
    version,
    about = "MinPack CLI — Multi-Core Rust Archiver (.zip, .7z, .rar, .tar.zst, .gz/.zst/.xz/.bz2, .iso, .mpk v2 Vault)"
)]
struct Cli {
    #[command(subcommand)]
    command: Commands,
}

#[derive(Args, Clone, Default)]
struct PasswordArgs {
    /// Archive password (prefer --ask-password, --password-stdin, --password-file, or MPK_PASSWORD)
    #[arg(short, long)]
    password: Option<String>,
    /// Prompt interactively for password with hidden terminal echo
    #[arg(long)]
    ask_password: bool,
    /// Read password from standard input (first line, trailing CR/LF stripped)
    #[arg(long)]
    password_stdin: bool,
    /// Read password from a UTF-8 file (trailing CR/LF stripped, max 64 KiB)
    #[arg(long)]
    password_file: Option<PathBuf>,
    /// Path to an optional keyfile (for .mpk v2 Vault 2FA)
    #[arg(long)]
    keyfile: Option<PathBuf>,
}

impl Drop for PasswordArgs {
    fn drop(&mut self) {
        if let Some(ref mut p) = self.password {
            p.zeroize();
        }
    }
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

#[derive(Clone, Copy, ValueEnum, Debug, PartialEq, Eq)]
enum CliFormat {
    Zip,
    ZipZstd,
    #[value(name = "7z")]
    SevenZ,
    Tar,
    #[value(name = "tar.zst")]
    TarZst,
    #[value(name = "tar.gz")]
    TarGz,
    #[value(name = "tar.xz")]
    TarXz,
    #[value(name = "tar.bz2")]
    TarBz2,
    Mpk,
}

impl From<CliFormat> for CreateFormat {
    fn from(f: CliFormat) -> Self {
        match f {
            CliFormat::Zip => Self::Zip,
            CliFormat::ZipZstd => Self::ZipZstd,
            CliFormat::SevenZ => Self::SevenZ,
            CliFormat::Tar => Self::Tar,
            CliFormat::TarZst => Self::TarZst,
            CliFormat::TarGz => Self::TarGz,
            CliFormat::TarXz => Self::TarXz,
            CliFormat::TarBz2 => Self::TarBz2,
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

#[derive(Clone, Copy, ValueEnum, Debug, PartialEq, Eq)]
enum CliArgon2 {
    Fast,
    Balanced,
    Paranoid,
}

#[derive(Clone, Copy, ValueEnum)]
enum CompletionShell {
    Powershell,
    Bash,
    Zsh,
}

#[derive(Subcommand)]
enum Commands {
    /// List archive entries with Size, Packed, Modified, Crypto, Method, and auto UTF-8 repair
    #[command(alias = "list")]
    L {
        archive: PathBuf,
        #[arg(long, value_enum, default_value_t = CliEncoding::Auto)]
        encoding: CliEncoding,
        #[command(flatten)]
        auth: PasswordArgs,
        #[arg(long)]
        json: bool,
    },

    /// Display rich archive metadata, split volume count, encoding report, and category stats
    Info {
        archive: PathBuf,
        #[arg(long, value_enum, default_value_t = CliEncoding::Auto)]
        encoding: CliEncoding,
        #[command(flatten)]
        auth: PasswordArgs,
        #[arg(long)]
        json: bool,
    },

    /// Extract archive with full directory structure (supports optional path/glob filters)
    #[command(alias = "extract")]
    X {
        archive: PathBuf,
        /// Optional archive entry paths or glob patterns (e.g. `docs/*`, `*.rs`)
        paths: Vec<String>,
        #[arg(short, long)]
        output: Option<PathBuf>,
        #[arg(long, value_enum, default_value_t = CliExtractMode::Smart)]
        mode: CliExtractMode,
        #[arg(long, value_enum, default_value_t = CliOverwrite::Overwrite)]
        overwrite: CliOverwrite,
        #[arg(long, value_enum, default_value_t = CliEncoding::Auto)]
        encoding: CliEncoding,
        /// Allow extracting high compression-ratio entries (>100:1, disables Zip-Bomb ratio guard)
        #[arg(long)]
        allow_high_ratio: bool,
        /// Keep OS junk files (__MACOSX, .DS_Store, Thumbs.db)
        #[arg(long)]
        keep_os_junk: bool,
        /// Skip restoring original modification timestamps
        #[arg(long)]
        no_mtime: bool,
        #[command(flatten)]
        auth: PasswordArgs,
        #[arg(short = 'j', long)]
        threads: Option<usize>,
        #[arg(long)]
        json: bool,
    },

    /// Flat-extract files directly into destination directory (ignoring internal folders)
    E {
        archive: PathBuf,
        /// Optional archive entry paths or glob patterns
        paths: Vec<String>,
        #[arg(short, long)]
        output: Option<PathBuf>,
        #[arg(long, value_enum, default_value_t = CliOverwrite::Rename)]
        overwrite: CliOverwrite,
        #[arg(long, value_enum, default_value_t = CliEncoding::Auto)]
        encoding: CliEncoding,
        #[arg(long)]
        allow_high_ratio: bool,
        #[arg(long)]
        keep_os_junk: bool,
        #[arg(long)]
        no_mtime: bool,
        #[command(flatten)]
        auth: PasswordArgs,
        #[arg(short = 'j', long)]
        threads: Option<usize>,
        #[arg(long)]
        json: bool,
    },

    /// Extract a single archive entry straight to stdout (zero temporary disk files)
    Cat {
        archive: PathBuf,
        /// Entry path inside the archive
        entry: String,
        #[arg(long, value_enum, default_value_t = CliEncoding::Auto)]
        encoding: CliEncoding,
        /// Maximum allowed bytes to buffer in RAM (default 256 MiB)
        #[arg(long, default_value_t = 256 * 1024 * 1024)]
        max_bytes: usize,
        #[command(flatten)]
        auth: PasswordArgs,
    },

    /// Create a new archive (.zip, .7z, .tar, .tar.zst, .tar.gz, .tar.xz, .tar.bz2, or .mpk v2 Vault)
    #[command(alias = "create", alias = "pack")]
    A {
        output: PathBuf,
        #[arg(required = true)]
        inputs: Vec<PathBuf>,
        #[arg(short, long, value_enum)]
        format: Option<CliFormat>,
        #[arg(short, long, default_value_t = 5, value_parser = clap::value_parser!(i32).range(0..=9))]
        level: i32,
        #[arg(long, value_enum)]
        argon2: Option<CliArgon2>,
        /// Disable solid compression for .7z archives (solid is enabled by default)
        #[arg(long)]
        no_solid: bool,
        /// Split output archive into fixed-size volumes (e.g. `100m`, `700MiB`, `4g`)
        #[arg(long)]
        split: Option<String>,
        /// Include OS junk files (__MACOSX, .DS_Store, Thumbs.db)
        #[arg(long)]
        keep_os_junk: bool,
        /// Disable header encryption for .7z archives
        #[arg(long)]
        no_encrypt_headers: bool,
        #[command(flatten)]
        auth: PasswordArgs,
        #[arg(short = 'j', long)]
        threads: Option<usize>,
        #[arg(long)]
        json: bool,
    },

    /// Add files or folders into an existing .zip, .mpk v2, or .7z archive atomically
    Add {
        archive: PathBuf,
        #[arg(required = true)]
        inputs: Vec<PathBuf>,
        /// Target subdirectory inside the archive (default: archive root)
        #[arg(long, default_value = "")]
        in_dir: String,
        #[arg(short, long, default_value_t = 5, value_parser = clap::value_parser!(i32).range(0..=9))]
        level: i32,
        #[arg(long)]
        no_solid: bool,
        #[arg(long)]
        keep_os_junk: bool,
        #[arg(long, value_enum, default_value_t = CliArgon2::Balanced)]
        argon2: CliArgon2,
        #[command(flatten)]
        auth: PasswordArgs,
        #[arg(short = 'j', long)]
        threads: Option<usize>,
        #[arg(long)]
        json: bool,
    },

    /// Delete one or more entries (files or directories) from an existing .zip, .mpk v2, or .7z archive
    Rm {
        archive: PathBuf,
        #[arg(required = true)]
        paths: Vec<String>,
        #[arg(short, long, default_value_t = 5, value_parser = clap::value_parser!(i32).range(1..=9))]
        level: i32,
        #[arg(long)]
        no_solid: bool,
        #[arg(long)]
        keep_os_junk: bool,
        #[arg(long, value_enum)]
        argon2: Option<CliArgon2>,
        #[command(flatten)]
        auth: PasswordArgs,
        #[arg(short = 'j', long)]
        threads: Option<usize>,
        #[arg(long)]
        json: bool,
    },

    /// Rename a file or directory inside an existing .zip, .mpk v2, or .7z archive
    Rn {
        archive: PathBuf,
        from: String,
        to: String,
        #[arg(short, long, default_value_t = 5, value_parser = clap::value_parser!(i32).range(1..=9))]
        level: i32,
        #[arg(long)]
        no_solid: bool,
        #[arg(long)]
        keep_os_junk: bool,
        #[arg(long, value_enum)]
        argon2: Option<CliArgon2>,
        #[command(flatten)]
        auth: PasswordArgs,
        #[arg(short = 'j', long)]
        threads: Option<usize>,
        #[arg(long)]
        json: bool,
    },

    /// Test full archive integrity (CRC32 / BLAKE3 / AES-256-GCM AEAD chunks)
    #[command(alias = "test")]
    T {
        archive: PathBuf,
        #[command(flatten)]
        auth: PasswordArgs,
        #[arg(short = 'j', long)]
        threads: Option<usize>,
        #[arg(long)]
        json: bool,
    },

    /// Losslessly rewrite a broken CP1258/Shift-JIS ZIP archive into clean UTF-8 NFC headers
    FixUtf8 {
        input_zip: PathBuf,
        /// Output ZIP path (omit to atomically rewrite input_zip in place)
        output_zip: Option<PathBuf>,
        #[arg(long, value_enum, default_value_t = CliEncoding::Auto)]
        encoding: CliEncoding,
        #[arg(long)]
        json: bool,
    },

    /// Compute dual BLAKE3 + SHA-256 checksums for one or more files
    Hash {
        #[arg(required = true)]
        files: Vec<PathBuf>,
        #[arg(long)]
        json: bool,
    },

    /// Run multi-core compression & extraction throughput benchmark
    Bench {
        #[arg(long, default_value_t = 16)]
        size_mb: usize,
        #[arg(short = 'j', long)]
        threads: Option<usize>,
        #[arg(long)]
        json: bool,
    },

    /// Manage Windows Explorer Context Menu & File Associations (HKCU, zero Admin)
    Shell {
        #[command(subcommand)]
        action: ShellAction,
    },

    /// Check for and install verified Ed25519 v2 signed updates from GitHub Releases
    /// (Exit code 10 on `--check` when an update is available unless `--json` is used)
    Update {
        /// Only check if a newer version is available without downloading
        #[arg(long)]
        check: bool,
        /// Download and apply the update automatically without interactive confirmation
        #[arg(short = 'y', long)]
        yes: bool,
        #[arg(long)]
        json: bool,
    },

    /// Generate shell tab-completion scripts (powershell, bash, zsh)
    Completions {
        #[arg(value_enum)]
        shell: CompletionShell,
    },

    /// Generate an Ed25519 release signing keypair (stores private key outside git)
    #[command(hide = true)]
    ReleaseKeygen {
        #[arg(long)]
        out: Option<PathBuf>,
    },

    /// Sign a latest.json manifest with Ed25519 v2 domain separation and write latest.json.sig
    #[command(hide = true)]
    ReleaseSign {
        #[arg(long)]
        manifest: PathBuf,
        #[arg(long)]
        key: Option<PathBuf>,
        #[arg(long)]
        out: PathBuf,
        /// Allow signing with a key whose public key is not in the compiled-in RELEASE_PUBLIC_KEYS ring
        #[arg(long)]
        allow_custom_key: bool,
    },

    /// Print dual SHA-256 + BLAKE3 + byte size JSON for a release asset
    #[command(hide = true)]
    ReleaseHash { file: PathBuf },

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
    /// Register clean cascading MinPack context menu for current user (zero Admin)
    Install {
        #[arg(long)]
        app_exe: Option<PathBuf>,
        /// Also register HKCU File Type Associations (.mpk default + OpenWithProgids)
        #[arg(long)]
        file_assoc: bool,
        #[arg(long)]
        windows11: bool,
    },
    /// Remove MinPack Explorer context menu and file associations for current user
    Uninstall,
}

struct TerminalProgress {
    enabled: bool,
    state: Mutex<(Instant, bool)>,
}

impl TerminalProgress {
    fn new(suppress: bool) -> Self {
        let enabled = !suppress && std::io::stderr().is_terminal();
        Self {
            enabled,
            state: Mutex::new((Instant::now() - std::time::Duration::from_secs(1), false)),
        }
    }

    fn finish_line(&self) {
        if self.enabled {
            eprintln!();
        }
    }
}

impl ProgressSink for TerminalProgress {
    fn on_progress(&self, ev: ProgressEvent) {
        if !self.enabled {
            return;
        }
        let Ok(mut guard) = self.state.lock() else {
            return;
        };
        let (last, finished_printed) = &mut *guard;
        let is_done = ev.percent >= 99.9 && ev.files_done >= ev.files_total;
        if (is_done && !*finished_printed) || last.elapsed().as_millis() >= 120 {
            *last = Instant::now();
            if is_done {
                *finished_printed = true;
            }
            let mbps = ev.speed_bps as f64 / (1024.0 * 1024.0);
            // Total line length kept strictly <= 76 columns to prevent Windows console wrapping!
            let name = truncate_mid(&ev.current_file, 26);
            eprint!(
                "\r [{:>5.1}%] {:>5.1} MB/s | {:>4}/{:<4} | {:<26}",
                ev.percent.clamp(0.0, 100.0),
                mbps,
                ev.files_done,
                ev.files_total,
                name
            );
            let _ = std::io::stderr().flush();
        }
    }
}

pub(crate) fn truncate_mid(s: &str, max: usize) -> String {
    let chars: Vec<char> = s.chars().collect();
    if chars.len() <= max {
        return s.to_string();
    }
    if max <= 3 {
        return chars[..max].iter().collect();
    }
    let head = (max - 3) / 2;
    let tail = max - 3 - head;
    let left: String = chars[..head].iter().collect();
    let right: String = chars[chars.len() - tail..].iter().collect();
    format!("{left}...{right}")
}

pub(crate) fn infer_format_from_output(path: &Path) -> Result<CreateFormat, String> {
    let lower = path
        .file_name()
        .map(|s| s.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    if lower.ends_with(".mpk") {
        Ok(CreateFormat::MpkVault)
    } else if lower.ends_with(".7z") {
        Ok(CreateFormat::SevenZ)
    } else if lower.ends_with(".tar.zst") || lower.ends_with(".tzst") {
        Ok(CreateFormat::TarZst)
    } else if lower.ends_with(".tar.gz") || lower.ends_with(".tgz") {
        Ok(CreateFormat::TarGz)
    } else if lower.ends_with(".tar.xz") || lower.ends_with(".txz") {
        Ok(CreateFormat::TarXz)
    } else if lower.ends_with(".tar.bz2") || lower.ends_with(".tbz2") {
        Ok(CreateFormat::TarBz2)
    } else if lower.ends_with(".tar") {
        Ok(CreateFormat::Tar)
    } else if lower.ends_with(".zip") {
        Ok(CreateFormat::Zip)
    } else {
        Err(format!(
            "Unsupported or read-only output archive extension '{}'. Supported output extensions: .zip, .7z, .tar, .tar.zst, .tar.gz, .tar.xz, .tar.bz2, .mpk (or pass `--format` explicitly).",
            path.display()
        ))
    }
}

/// Parses human-friendly volume sizes like `100m`, `700MiB`, `4g`, `10485760`.
pub(crate) fn parse_split_size(raw: &str) -> Result<u64, String> {
    let s = raw.trim().to_ascii_lowercase();
    if s.is_empty() {
        return Err("Split size cannot be empty".into());
    }
    let (num_part, mult): (&str, u64) = if let Some(n) = s
        .strip_suffix("gib")
        .or_else(|| s.strip_suffix("gb"))
        .or_else(|| s.strip_suffix('g'))
    {
        (n, 1024 * 1024 * 1024)
    } else if let Some(n) = s
        .strip_suffix("mib")
        .or_else(|| s.strip_suffix("mb"))
        .or_else(|| s.strip_suffix('m'))
    {
        (n, 1024 * 1024)
    } else if let Some(n) = s
        .strip_suffix("kib")
        .or_else(|| s.strip_suffix("kb"))
        .or_else(|| s.strip_suffix('k'))
    {
        (n, 1024)
    } else if let Some(n) = s.strip_suffix('b') {
        (n, 1)
    } else {
        (s.as_str(), 1)
    };
    let val: f64 = num_part
        .trim()
        .parse()
        .map_err(|_| format!("Invalid split size '{raw}' (examples: 100m, 700MiB, 4g)"))?;
    if !val.is_finite() || val <= 0.0 {
        return Err(format!("Split size must be positive: '{raw}'"));
    }
    let prod = val * mult as f64;
    if !prod.is_finite() || prod >= u64::MAX as f64 {
        return Err(format!("Split size overflows maximum limit: '{raw}'"));
    }
    let bytes = prod.round() as u64;
    if bytes < 64 * 1024 {
        return Err("Minimum split volume size is 64 KiB".into());
    }
    Ok(bytes)
}

/// Simple wildcard matcher supporting `*` and `?` (Unicode case-insensitive on archive paths).
pub(crate) fn wildcard_match_ci(pattern: &str, text: &str) -> bool {
    let p: Vec<char> = pattern.to_lowercase().chars().collect();
    let t: Vec<char> = text.to_lowercase().chars().collect();
    let (mut pi, mut ti) = (0usize, 0usize);
    let mut star_pi: Option<usize> = None;
    let mut star_ti = 0usize;

    while ti < t.len() {
        if pi < p.len() && (p[pi] == '?' || p[pi] == t[ti]) {
            pi += 1;
            ti += 1;
        } else if pi < p.len() && p[pi] == '*' {
            star_pi = Some(pi);
            star_ti = ti;
            pi += 1;
        } else if let Some(sp) = star_pi {
            pi = sp + 1;
            star_ti += 1;
            ti = star_ti;
        } else {
            return false;
        }
    }
    while pi < p.len() && p[pi] == '*' {
        pi += 1;
    }
    pi == p.len()
}

fn resolve_selected_archive_paths(
    opened: &OpenedArchive,
    patterns: &[String],
) -> Result<Option<Vec<String>>, String> {
    if patterns.is_empty() {
        return Ok(None);
    }
    let mut matched = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    for raw_pat in patterns {
        let norm = raw_pat.replace('\\', "/").trim_matches('/').to_string();
        if norm.is_empty() {
            continue;
        }
        let has_glob = norm.contains('*') || norm.contains('?');
        let norm_lower = norm.to_lowercase();
        let norm_prefix = format!("{norm_lower}/");
        for node in &opened.vfs.nodes {
            let np = node.path.trim_matches('/');
            let hit = if has_glob {
                wildcard_match_ci(&norm, np)
            } else {
                let np_lower = np.to_lowercase();
                np_lower == norm_lower || np_lower.starts_with(&norm_prefix)
            };
            if hit && seen.insert(node.path.clone()) {
                matched.push(node.path.clone());
            }
        }
    }
    if matched.is_empty() {
        return Err(format!(
            "No archive entries matched requested path filter(s): {}",
            patterns.join(", ")
        ));
    }
    Ok(Some(matched))
}

fn read_password_hidden_tty(prompt: &str) -> Result<Zeroizing<String>, Box<dyn std::error::Error>> {
    eprint!("{prompt}");
    let _ = std::io::stderr().flush();

    #[cfg(windows)]
    {
        use windows::Win32::System::Console::{
            CONSOLE_MODE, ENABLE_ECHO_INPUT, GetConsoleMode, GetStdHandle, STD_INPUT_HANDLE,
            SetConsoleMode,
        };
        struct EchoRestoreGuard {
            handle: windows::Win32::Foundation::HANDLE,
            orig_mode: CONSOLE_MODE,
            active: bool,
        }
        impl Drop for EchoRestoreGuard {
            fn drop(&mut self) {
                if self.active {
                    INPUT_MODE_ACTIVE.store(false, Ordering::Release);
                    let _ = unsafe { SetConsoleMode(self.handle, self.orig_mode) };
                }
            }
        }

        let handle = unsafe { GetStdHandle(STD_INPUT_HANDLE)? };
        let mut orig_mode = CONSOLE_MODE(0);
        let toggled = unsafe { GetConsoleMode(handle, &mut orig_mode).is_ok() };
        let _restore = if toggled {
            ORIG_INPUT_MODE.store(orig_mode.0, Ordering::Release);
            INPUT_MODE_ACTIVE.store(true, Ordering::Release);
            let _ =
                unsafe { SetConsoleMode(handle, CONSOLE_MODE(orig_mode.0 & !ENABLE_ECHO_INPUT.0)) };
            Some(EchoRestoreGuard {
                handle,
                orig_mode,
                active: true,
            })
        } else {
            None
        };
        let mut line = Zeroizing::new(String::new());
        let read_res = std::io::stdin().read_line(&mut line);
        drop(_restore);
        eprintln!();
        read_res?;
        while line.ends_with('\n') || line.ends_with('\r') {
            line.pop();
        }
        Ok(line)
    }

    #[cfg(not(windows))]
    {
        let mut line = Zeroizing::new(String::new());
        std::io::stdin().read_line(&mut line)?;
        while line.ends_with('\n') || line.ends_with('\r') {
            line.pop();
        }
        Ok(line)
    }
}

fn resolve_password(
    auth: &PasswordArgs,
    prompt_label: &str,
) -> Result<Option<Zeroizing<String>>, Box<dyn std::error::Error>> {
    const MAX_PASSWORD_FILE_BYTES: u64 = 64 * 1024;
    if let Some(ref p) = auth.password {
        return Ok(Some(Zeroizing::new(p.clone())));
    }
    if auth.password_stdin {
        let mut line = Zeroizing::new(String::new());
        std::io::stdin().read_line(&mut line)?;
        while line.ends_with('\n') || line.ends_with('\r') {
            line.pop();
        }
        return Ok(Some(line));
    }
    if let Some(ref pfile) = auth.password_file {
        let meta = std::fs::metadata(pfile)?;
        if meta.len() > MAX_PASSWORD_FILE_BYTES {
            return Err(format!(
                "Password file '{}' exceeds 64 KiB safety limit",
                pfile.display()
            )
            .into());
        }
        let raw = Zeroizing::new(std::fs::read_to_string(pfile)?);
        let stripped = raw.strip_prefix('\u{FEFF}').unwrap_or(&raw);
        let first_line = stripped.lines().next().unwrap_or("");
        let mut text = Zeroizing::new(first_line.to_string());
        while text.ends_with('\n') || text.ends_with('\r') {
            text.pop();
        }
        return Ok(Some(text));
    }
    if auth.ask_password {
        return Ok(Some(read_password_hidden_tty(prompt_label)?));
    }
    if let Ok(env_pw) = std::env::var("MPK_PASSWORD")
        && !env_pw.is_empty()
    {
        return Ok(Some(Zeroizing::new(env_pw)));
    }
    Ok(None)
}

/// Opens an archive; if `PasswordRequired` is returned and we are on an interactive terminal
/// without `--json`, transparently prompts for a hidden password and retries once!
type OpenedWithPassword = (OpenedArchive, Option<Zeroizing<String>>);

fn open_archive_with_optional_prompt(
    archive: &Path,
    auth: &PasswordArgs,
    encoding: EncodingChoice,
    allow_prompt: bool,
) -> Result<OpenedWithPassword, Box<dyn std::error::Error>> {
    let mut pw = resolve_password(auth, "Enter archive password: ")?;
    match OpenedArchive::open(
        archive,
        pw.as_deref().map(|s| s.as_bytes()),
        auth.keyfile.as_deref(),
        encoding,
    ) {
        Ok(opened) => Ok((opened, pw)),
        Err(CoreError::PasswordRequired { .. })
            if allow_prompt && pw.is_none() && std::io::stdin().is_terminal() =>
        {
            let entered = read_password_hidden_tty(&format!(
                "Password required for '{}': ",
                archive.display()
            ))?;
            let opened = OpenedArchive::open(
                archive,
                Some(entered.as_bytes()),
                auth.keyfile.as_deref(),
                encoding,
            )?;
            pw = Some(entered);
            Ok((opened, pw))
        }
        Err(e) => Err(Box::new(e)),
    }
}

fn normalize_abs_ci(p: &Path) -> String {
    let resolved = std::fs::canonicalize(p).unwrap_or_else(|_| {
        // Output archives typically do not exist yet; canonicalize the deepest existing ancestor
        // so Windows 8.3 short paths (e.g. `RUNNER~1` vs `runneradmin`) and junctions match.
        let abs = std::path::absolute(p).unwrap_or_else(|_| p.to_path_buf());
        let mut suffix: Vec<std::ffi::OsString> = Vec::new();
        let mut cur = abs.as_path();
        while let Some(parent) = cur.parent() {
            if let Some(name) = cur.file_name() {
                suffix.push(name.to_os_string());
            }
            if let Ok(mut canon) = std::fs::canonicalize(parent) {
                for part in suffix.into_iter().rev() {
                    canon.push(part);
                }
                return canon;
            }
            cur = parent;
        }
        abs
    });
    let s = resolved.to_string_lossy().replace('/', "\\");
    let trimmed = s.strip_prefix(r"\\?\").unwrap_or(&s).trim_end_matches('\\');
    trimmed.to_lowercase()
}

fn check_no_self_inclusion(output: &Path, inputs: &[PathBuf], split: bool) -> Result<(), String> {
    let mut outputs_to_check = vec![output.to_path_buf()];
    if split {
        outputs_to_check.push(PathBuf::from(format!("{}.001", output.display())));
    }
    for out_cand in &outputs_to_check {
        let out_norm = normalize_abs_ci(out_cand);
        for inp in inputs {
            let inp_norm = normalize_abs_ci(inp);
            if out_norm == inp_norm {
                return Err(format!(
                    "Refusing to overwrite input path with output archive: '{}'",
                    out_cand.display()
                ));
            }
            if inp.is_dir() && out_norm.starts_with(&format!("{inp_norm}\\")) {
                return Err(format!(
                    "Output archive '{}' lies inside input directory '{}' (would cause recursive self-inclusion).",
                    out_cand.display(),
                    inp.display()
                ));
            }
        }
    }
    Ok(())
}

fn format_unix_time(ts: Option<i64>) -> String {
    let Some(secs) = ts else {
        return "-".to_string();
    };
    chrono::DateTime::<chrono::Utc>::from_timestamp(secs, 0)
        .map(|dt| dt.format("%Y-%m-%d %H:%M").to_string())
        .unwrap_or_else(|| "-".to_string())
}

fn main() {
    let _cp_guard = init_console();
    let cli = Cli::parse();
    if let Err(err) = run(cli) {
        eprintln!("\n[MinPack Error] {err}");
        drop(_cp_guard);
        std::process::exit(1);
    }
}

fn run(cli: Cli) -> Result<(), Box<dyn std::error::Error>> {
    match cli.command {
        Commands::L {
            archive,
            encoding,
            auth,
            json,
        } => {
            let (opened, _) =
                open_archive_with_optional_prompt(&archive, &auth, encoding.into(), !json)?;

            if json {
                let payload = serde_json::json!({
                    "format": opened.driver.format(),
                    "encryption": opened.driver.encryption_summary(),
                    "aeadChunks": opened.driver.total_aead_chunks(),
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
                println!(
                    "{:<4} {:>11} {:>11} {:<16} {:<3} {:<10} Path",
                    "Type", "Size", "Packed", "Modified", "Enc", "Method"
                );
                println!("{:-<96}", "");
                for node in &opened.vfs.nodes {
                    let kind = if node.is_dir { "DIR" } else { "FILE" };
                    let enc = if node.encrypted { "YES" } else { "-" };
                    let method = if node.method.is_empty() {
                        "-"
                    } else {
                        node.method.as_str()
                    };
                    let method_trunc = truncate_mid(method, 10);
                    println!(
                        "{:<4} {:>11} {:>11} {:<16} {:<3} {:<10} {}",
                        kind,
                        node.size,
                        node.compressed_size,
                        format_unix_time(node.modified_ts),
                        enc,
                        method_trunc,
                        node.path
                    );
                }
                println!("{:-<96}", "");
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

        Commands::Info {
            archive,
            encoding,
            auth,
            json,
        } => {
            let (opened, _) =
                open_archive_with_optional_prompt(&archive, &auth, encoding.into(), !json)?;
            let volumes = detect_split_volumes(&archive);
            let split_count = volumes.as_ref().map(|v| v.len()).unwrap_or(1);

            if json {
                let payload = serde_json::json!({
                    "path": archive,
                    "format": opened.driver.format(),
                    "formatName": opened.driver.format().display_name(),
                    "archiveSizeBytes": opened.archive_size,
                    "splitVolumes": split_count,
                    "supportsModify": opened.driver.format().supports_modify(),
                    "supportsRewriteUtf8": opened.driver.format().supports_rewrite_utf8(),
                    "encryption": opened.driver.encryption_summary(),
                    "aeadChunks": opened.driver.total_aead_chunks(),
                    "encodingReport": opened.encoding_report,
                    "summary": opened.vfs.summary,
                });
                println!("{}", serde_json::to_string_pretty(&payload)?);
            } else {
                println!("Archive      : {}", archive.display());
                println!("Format       : {}", opened.driver.format().display_name());
                println!(
                    "Archive Size : {} bytes{}",
                    opened.archive_size,
                    if split_count > 1 {
                        format!(" ({split_count} split volumes)")
                    } else {
                        String::new()
                    }
                );
                println!(
                    "Encryption   : {}",
                    opened
                        .driver
                        .encryption_summary()
                        .unwrap_or_else(|| "None".into())
                );
                let chunks = opened.driver.total_aead_chunks();
                if chunks > 0 {
                    println!("AEAD Chunks  : {chunks}");
                }
                println!(
                    "Encoding     : {} (repaired={}, doubleUtf8={}, nfd={})",
                    opened.encoding_report.applied_encoding,
                    opened.encoding_report.was_repaired,
                    opened.encoding_report.double_utf8_fixed_count,
                    opened.encoding_report.nfd_normalized_count
                );
                println!(
                    "Contents     : {} files, {} folders ({} bytes uncompressed, {:.1}% saved)",
                    opened.vfs.summary.total_files,
                    opened.vfs.summary.total_dirs,
                    opened.vfs.summary.total_uncompressed,
                    opened.vfs.summary.ratio_percent
                );
                println!(
                    "Capabilities : editable={}, fix-utf8={}",
                    opened.driver.format().supports_modify(),
                    opened.driver.format().supports_rewrite_utf8()
                );
            }
        }

        Commands::X {
            archive,
            paths,
            output,
            mode,
            overwrite,
            encoding,
            allow_high_ratio,
            keep_os_junk,
            no_mtime,
            auth,
            threads,
            json,
        } => {
            handle_extract(
                archive,
                paths,
                output,
                match mode {
                    CliExtractMode::Smart => SmartExtractMode::Smart,
                    CliExtractMode::Direct => SmartExtractMode::Direct,
                    CliExtractMode::Subfolder => SmartExtractMode::IntoSubfolder,
                },
                match overwrite {
                    CliOverwrite::Overwrite => OverwritePolicy::Overwrite,
                    CliOverwrite::Skip => OverwritePolicy::Skip,
                    CliOverwrite::Rename => OverwritePolicy::Rename,
                },
                encoding.into(),
                allow_high_ratio,
                !keep_os_junk,
                !no_mtime,
                false,
                auth,
                threads,
                json,
            )?;
        }

        Commands::E {
            archive,
            paths,
            output,
            overwrite,
            encoding,
            allow_high_ratio,
            keep_os_junk,
            no_mtime,
            auth,
            threads,
            json,
        } => {
            handle_extract(
                archive,
                paths,
                output,
                SmartExtractMode::Direct,
                match overwrite {
                    CliOverwrite::Overwrite => OverwritePolicy::Overwrite,
                    CliOverwrite::Skip => OverwritePolicy::Skip,
                    CliOverwrite::Rename => OverwritePolicy::Rename,
                },
                encoding.into(),
                allow_high_ratio,
                !keep_os_junk,
                !no_mtime,
                true,
                auth,
                threads,
                json,
            )?;
        }

        Commands::Cat {
            archive,
            entry,
            encoding,
            max_bytes,
            auth,
        } => {
            let (opened, mut pw) =
                open_archive_with_optional_prompt(&archive, &auth, encoding.into(), true)?;
            let norm_lower = entry.replace('\\', "/").trim_matches('/').to_lowercase();
            let node = opened
                .vfs
                .nodes
                .iter()
                .find(|n| !n.is_dir && n.path.trim_matches('/').to_lowercase() == norm_lower)
                .ok_or_else(|| format!("Entry '{entry}' not found in '{}'", archive.display()))?;
            let entry_id = node
                .entry_id
                .ok_or_else(|| format!("Entry '{entry}' has no readable file stream"))?;
            let bytes = match opened.driver.read_entry_bytes(
                entry_id,
                pw.as_deref().map(|s| s.as_bytes()),
                max_bytes,
            ) {
                Ok(b) => b,
                Err(CoreError::PasswordRequired { .. })
                    if pw.is_none() && std::io::stdin().is_terminal() =>
                {
                    let entered = read_password_hidden_tty(&format!(
                        "Password required to read '{}': ",
                        node.path
                    ))?;
                    let b = opened.driver.read_entry_bytes(
                        entry_id,
                        Some(entered.as_bytes()),
                        max_bytes,
                    )?;
                    pw = Some(entered);
                    b
                }
                Err(e) => return Err(Box::new(e)),
            };
            let _ = pw;
            let mut stdout = std::io::stdout().lock();
            stdout.write_all(&bytes)?;
            stdout.flush()?;
        }

        Commands::A {
            output,
            inputs,
            format,
            level,
            argon2,
            no_solid,
            split,
            keep_os_junk,
            no_encrypt_headers,
            auth,
            threads,
            json,
        } => {
            let fmt = match format {
                Some(f) => CreateFormat::from(f),
                None => infer_format_from_output(&output)?,
            };
            check_no_self_inclusion(&output, &inputs, split.is_some())?;
            let pw = resolve_password(&auth, "Enter new archive password: ")?;
            let has_non_empty_pw = pw.as_deref().is_some_and(|s| !s.is_empty());

            // Enforce format-specific crypto argument validation instead of silently ignoring flags!
            let is_tar = matches!(
                fmt,
                CreateFormat::TarZst | CreateFormat::TarGz | CreateFormat::TarXz
            );
            if is_tar && (has_non_empty_pw || auth.keyfile.is_some() || argon2.is_some()) {
                return Err(format!(
                    "Format {:?} does not support encryption (-p/--keyfile/--argon2). Use .mpk, .7z, or .zip instead.",
                    fmt
                )
                .into());
            }
            if fmt != CreateFormat::MpkVault && auth.keyfile.is_some() {
                return Err(
                    "--keyfile is only supported for MinPack Vault (.mpk) archives.".into(),
                );
            }
            if fmt != CreateFormat::MpkVault && argon2.is_some() {
                return Err("--argon2 is only supported for MinPack Vault (.mpk) archives.".into());
            }
            if fmt == CreateFormat::MpkVault && !has_non_empty_pw {
                return Err("MinPack Vault (.mpk) requires a non-empty password.".into());
            }

            let split_size_bytes = match split {
                Some(ref raw) => Some(parse_split_size(raw)?),
                None => None,
            };

            let opts = CompressOptions {
                format: fmt,
                level,
                threads: threads.unwrap_or_else(num_threads_default),
                password: pw,
                keyfile_path: auth.keyfile.clone(),
                encrypt_headers: !no_encrypt_headers,
                argon2_preset: match argon2.unwrap_or(CliArgon2::Balanced) {
                    CliArgon2::Fast => Argon2Preset::Fast,
                    CliArgon2::Balanced => Argon2Preset::Balanced,
                    CliArgon2::Paranoid => Argon2Preset::Paranoid,
                },
                skip_os_junk: !keep_os_junk,
                solid: !no_solid,
                split_size_bytes,
            };

            let cancel = CancelToken::new();
            let _guard = ActiveCancelGuard::register(&cancel);
            let sink = TerminalProgress::new(json);
            let rep = create_archive(&inputs, &output, &opts, "cli-a", &sink, &cancel)?;
            sink.finish_line();

            if json {
                println!("{}", serde_json::to_string_pretty(&rep)?);
            } else {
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
        }

        Commands::Add {
            archive,
            inputs,
            in_dir,
            level,
            no_solid,
            keep_os_junk,
            argon2,
            auth,
            threads,
            json,
        } => {
            check_no_self_inclusion(&archive, &inputs, false)?;
            let mut opts = ModifyOptions {
                level,
                threads: threads.unwrap_or_else(num_threads_default),
                password: resolve_password(&auth, "Enter archive password: ")?,
                keyfile_path: auth.keyfile.clone(),
                argon2_preset: match argon2 {
                    CliArgon2::Fast => Argon2Preset::Fast,
                    CliArgon2::Balanced => Argon2Preset::Balanced,
                    CliArgon2::Paranoid => Argon2Preset::Paranoid,
                },
                skip_os_junk: !keep_os_junk,
                solid: !no_solid,
            };
            let cancel = CancelToken::new();
            let _guard = ActiveCancelGuard::register(&cancel);
            let sink = TerminalProgress::new(json);
            let mutations = [ArchiveMutation::AddFiles {
                inputs,
                target_dir: in_dir,
            }];
            let rep = match modify_archive(&archive, &mutations, &opts, "cli-add", &sink, &cancel) {
                Ok(r) => r,
                Err(CoreError::PasswordRequired { .. })
                    if !json && opts.password.is_none() && std::io::stdin().is_terminal() =>
                {
                    opts.password = Some(read_password_hidden_tty(&format!(
                        "Password required to modify '{}': ",
                        archive.display()
                    ))?);
                    modify_archive(&archive, &mutations, &opts, "cli-add", &sink, &cancel)?
                }
                Err(e) => return Err(Box::new(e)),
            };
            sink.finish_line();
            if json {
                println!("{}", serde_json::to_string_pretty(&rep)?);
            } else {
                println!(
                    "Updated {} (+{} added, {} bytes) in {} ms",
                    rep.archive_path, rep.added_count, rep.output_bytes, rep.elapsed_ms
                );
            }
        }

        Commands::Rm {
            archive,
            paths,
            level,
            no_solid,
            keep_os_junk,
            argon2,
            auth,
            threads,
            json,
        } => {
            let mut opts = ModifyOptions {
                level,
                threads: threads.unwrap_or_else(num_threads_default),
                password: resolve_password(&auth, "Enter archive password: ")?,
                keyfile_path: auth.keyfile.clone(),
                argon2_preset: match argon2.unwrap_or(CliArgon2::Balanced) {
                    CliArgon2::Fast => Argon2Preset::Fast,
                    CliArgon2::Balanced => Argon2Preset::Balanced,
                    CliArgon2::Paranoid => Argon2Preset::Paranoid,
                },
                skip_os_junk: !keep_os_junk,
                solid: !no_solid,
            };
            let cancel = CancelToken::new();
            let _guard = ActiveCancelGuard::register(&cancel);
            let sink = TerminalProgress::new(json);
            let mutations = [ArchiveMutation::DeletePaths(paths)];
            let rep = match modify_archive(&archive, &mutations, &opts, "cli-rm", &sink, &cancel) {
                Ok(r) => r,
                Err(CoreError::PasswordRequired { .. })
                    if !json && opts.password.is_none() && std::io::stdin().is_terminal() =>
                {
                    opts.password = Some(read_password_hidden_tty(&format!(
                        "Password required to modify '{}': ",
                        archive.display()
                    ))?);
                    modify_archive(&archive, &mutations, &opts, "cli-rm", &sink, &cancel)?
                }
                Err(e) => return Err(Box::new(e)),
            };
            sink.finish_line();
            if json {
                println!("{}", serde_json::to_string_pretty(&rep)?);
            } else {
                println!(
                    "Updated {} (-{} deleted, {} bytes) in {} ms",
                    rep.archive_path, rep.deleted_count, rep.output_bytes, rep.elapsed_ms
                );
            }
        }

        Commands::Rn {
            archive,
            from,
            to,
            level,
            no_solid,
            keep_os_junk,
            argon2,
            auth,
            threads,
            json,
        } => {
            let mut opts = ModifyOptions {
                level,
                threads: threads.unwrap_or_else(num_threads_default),
                password: resolve_password(&auth, "Enter archive password: ")?,
                keyfile_path: auth.keyfile.clone(),
                argon2_preset: match argon2.unwrap_or(CliArgon2::Balanced) {
                    CliArgon2::Fast => Argon2Preset::Fast,
                    CliArgon2::Balanced => Argon2Preset::Balanced,
                    CliArgon2::Paranoid => Argon2Preset::Paranoid,
                },
                skip_os_junk: !keep_os_junk,
                solid: !no_solid,
            };
            let cancel = CancelToken::new();
            let _guard = ActiveCancelGuard::register(&cancel);
            let sink = TerminalProgress::new(json);
            let mutations = [ArchiveMutation::RenamePath { from, to }];
            let rep = match modify_archive(&archive, &mutations, &opts, "cli-rn", &sink, &cancel) {
                Ok(r) => r,
                Err(CoreError::PasswordRequired { .. })
                    if !json && opts.password.is_none() && std::io::stdin().is_terminal() =>
                {
                    opts.password = Some(read_password_hidden_tty(&format!(
                        "Password required to modify '{}': ",
                        archive.display()
                    ))?);
                    modify_archive(&archive, &mutations, &opts, "cli-rn", &sink, &cancel)?
                }
                Err(e) => return Err(Box::new(e)),
            };
            sink.finish_line();
            if json {
                println!("{}", serde_json::to_string_pretty(&rep)?);
            } else {
                println!(
                    "Updated {} ({} renamed, {} bytes) in {} ms",
                    rep.archive_path, rep.renamed_count, rep.output_bytes, rep.elapsed_ms
                );
            }
        }

        Commands::T {
            archive,
            auth,
            threads,
            json,
        } => {
            let (opened, mut pw) =
                open_archive_with_optional_prompt(&archive, &auth, EncodingChoice::Auto, !json)?;
            let cancel = CancelToken::new();
            let _guard = ActiveCancelGuard::register(&cancel);
            let sink = TerminalProgress::new(json);

            let run_verify =
                |pass: Option<&[u8]>| -> Result<minpack_core::VerifyReport, CoreError> {
                    if let Some(n) = threads.filter(|&t| t > 0)
                        && let Ok(pool) = rayon::ThreadPoolBuilder::new().num_threads(n).build()
                    {
                        return pool.install(|| opened.verify(pass, "cli-t", &sink, &cancel));
                    }
                    opened.verify(pass, "cli-t", &sink, &cancel)
                };

            let rep = match run_verify(pw.as_deref().map(|s| s.as_bytes())) {
                Ok(r) => r,
                Err(CoreError::PasswordRequired { .. })
                    if !json && pw.is_none() && std::io::stdin().is_terminal() =>
                {
                    let entered = read_password_hidden_tty(&format!(
                        "Password required to verify '{}': ",
                        archive.display()
                    ))?;
                    let r = run_verify(Some(entered.as_bytes()))?;
                    pw = Some(entered);
                    r
                }
                Err(e) => return Err(Box::new(e)),
            };
            let _ = pw;
            sink.finish_line();

            if json {
                println!("{}", serde_json::to_string_pretty(&rep)?);
                if !rep.ok {
                    std::process::exit(2);
                }
            } else if rep.ok {
                let chunk_info = if rep.chunks_total > 0 {
                    format!(
                        ", {}/{} AEAD chunks verified",
                        rep.chunks_verified, rep.chunks_total
                    )
                } else {
                    String::new()
                };
                println!(
                    "OK: verified {} files ({} bytes{chunk_info}) in {} ms",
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
            json,
        } => {
            if detect_split_volumes(&input_zip).is_some() {
                return Err(
                    "`fix-utf8` does not support split multi-volume archives (.zip.001).".into(),
                );
            }
            let cancel = CancelToken::new();
            let _guard = ActiveCancelGuard::register(&cancel);
            let opened = OpenedArchive::open(&input_zip, None, None, encoding.into())?;
            if !opened.driver.format().supports_rewrite_utf8() {
                return Err(format!(
                    "`fix-utf8` only supports .zip archives (detected: {}).",
                    opened.driver.format().display_name()
                )
                .into());
            }
            let out = output_zip.unwrap_or_else(|| input_zip.clone());
            let count = rewrite_zip_utf8(&input_zip, &opened.decoded_paths, &out)?;
            if json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&serde_json::json!({
                        "input": input_zip,
                        "output": out,
                        "entriesRewritten": count,
                        "appliedEncoding": opened.encoding_report.applied_encoding,
                    }))?
                );
            } else {
                println!(
                    "Rewrote {} entries ({}) -> {}",
                    count,
                    opened.encoding_report.applied_encoding,
                    out.display()
                );
            }
        }

        Commands::Hash { files, json } => {
            let mut results = Vec::with_capacity(files.len());
            for path in &files {
                let (sha256, blake3_hex, size_bytes) = minpack_updater::compute_dual_hashes(path)?;
                results.push(serde_json::json!({
                    "file": path.display().to_string(),
                    "sizeBytes": size_bytes,
                    "blake3": blake3_hex,
                    "sha256": sha256,
                }));
                if !json {
                    println!("File   : {} ({} bytes)", path.display(), size_bytes);
                    println!("BLAKE3 : {blake3_hex}");
                    println!("SHA256 : {sha256}");
                    if files.len() > 1 {
                        println!();
                    }
                }
            }
            if json {
                println!("{}", serde_json::to_string_pretty(&results)?);
            }
        }

        Commands::Bench {
            size_mb,
            threads,
            json,
        } => {
            let clamped = size_mb.clamp(1, 256);
            if clamped != size_mb && !json {
                eprintln!(
                    "Note: --size-mb {size_mb} clamped to supported range [1..256] ({clamped} MiB)."
                );
            }
            run_benchmark(clamped, threads.unwrap_or_else(num_threads_default), json)?;
        }

        Commands::Shell { action } => match action {
            ShellAction::Install {
                app_exe,
                file_assoc,
                windows11,
            } => shell_win::install_shell_menu(app_exe, file_assoc, windows11)?,
            ShellAction::Uninstall => shell_win::uninstall_shell_menu()?,
        },

        Commands::Update { check, yes, json } => {
            handle_update_command(check, yes, json)?;
        }

        Commands::Completions { shell } => {
            print_shell_completions(shell);
        }

        Commands::ReleaseKeygen { out } => {
            let key_path = out.unwrap_or_else(minpack_updater::default_private_key_path);
            if key_path.exists() {
                let pub_hex = minpack_updater::public_key_hex_from_private_key(&key_path)?;
                println!(
                    "Existing Ed25519 private key found at: {}",
                    key_path.display()
                );
                println!("PUBLIC_KEY_HEX={pub_hex}");
            } else {
                let pub_hex = minpack_updater::generate_release_keypair(&key_path)?;
                println!(
                    "Generated new Ed25519 private key at: {}",
                    key_path.display()
                );
                println!("PUBLIC_KEY_HEX={pub_hex}");
                println!(
                    "IMPORTANT: Back up this private key securely and NEVER commit it to git."
                );
            }
        }

        Commands::ReleaseSign {
            manifest,
            key,
            out,
            allow_custom_key,
        } => {
            let key_path = key.unwrap_or_else(minpack_updater::default_private_key_path);
            let pub_hex = minpack_updater::public_key_hex_from_private_key(&key_path)?;
            if !allow_custom_key
                && !minpack_updater::RELEASE_PUBLIC_KEYS
                    .iter()
                    .any(|(_, k)| k.eq_ignore_ascii_case(&pub_hex))
            {
                return Err(format!(
                    "Signing key public key ({pub_hex}) does NOT match any trusted key in RELEASE_PUBLIC_KEYS! Update verify.rs or pass --allow-custom-key."
                )
                .into());
            }
            let bytes = std::fs::read(&manifest)?;
            // Validate manifest JSON schema v2 before signing!
            let parsed = minpack_updater::parse_manifest(&bytes)?;
            let (sig_b64, _) = minpack_updater::sign_manifest_bytes(&bytes, &key_path)?;
            std::fs::write(&out, format!("{sig_b64}\n"))?;
            println!(
                "Signed {} (v{}, schema v{}, keyId={}) -> {} (Ed25519 pubkey {}...{})",
                manifest.display(),
                parsed.version,
                parsed.schema_version,
                parsed.key_id,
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

#[allow(clippy::too_many_arguments)]
fn handle_extract(
    archive: PathBuf,
    paths: Vec<String>,
    output: Option<PathBuf>,
    mode: SmartExtractMode,
    overwrite: OverwritePolicy,
    encoding: EncodingChoice,
    allow_high_ratio: bool,
    strip_os_junk: bool,
    restore_mtime: bool,
    flat_extract: bool,
    auth: PasswordArgs,
    threads: Option<usize>,
    json: bool,
) -> Result<(), Box<dyn std::error::Error>> {
    let dest = output.unwrap_or_else(|| {
        archive
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .map(Path::to_path_buf)
            .unwrap_or_else(|| PathBuf::from("."))
    });
    let (opened, mut pw) = open_archive_with_optional_prompt(&archive, &auth, encoding, !json)?;
    let selected = resolve_selected_archive_paths(&opened, &paths)?;
    let cancel = CancelToken::new();
    let _guard = ActiveCancelGuard::register(&cancel);
    let sink = TerminalProgress::new(json);

    let make_opts = |password: Option<Zeroizing<String>>| ExtractOptions {
        mode,
        overwrite,
        password,
        keyfile_path: auth.keyfile.clone(),
        strip_os_junk,
        allow_high_ratio,
        threads: threads.unwrap_or_else(num_threads_default),
        encoding_override: Some(encoding),
        restore_mtime,
        flat_extract,
    };

    let rep = match opened.extract(
        selected.as_deref(),
        &dest,
        &make_opts(pw.clone()),
        "cli-x",
        &sink,
        &cancel,
    ) {
        Ok(r) => r,
        Err(CoreError::PasswordRequired { .. })
            if !json && pw.is_none() && std::io::stdin().is_terminal() =>
        {
            let entered = read_password_hidden_tty(&format!(
                "Password required to extract '{}': ",
                archive.display()
            ))?;
            pw = Some(entered);
            opened.extract(
                selected.as_deref(),
                &dest,
                &make_opts(pw),
                "cli-x",
                &sink,
                &cancel,
            )?
        }
        Err(e) => return Err(Box::new(e)),
    };
    sink.finish_line();

    if json {
        println!("{}", serde_json::to_string_pretty(&rep)?);
    } else {
        println!(
            "Extracted {} files ({} bytes) into {} in {} ms",
            rep.files_extracted, rep.bytes_written, rep.output_dir, rep.elapsed_ms
        );
    }
    Ok(())
}

fn handle_update_command(
    check_only: bool,
    auto_yes: bool,
    json: bool,
) -> Result<(), Box<dyn std::error::Error>> {
    let current_exe = std::env::current_exe()?;
    if let Some(dir) = current_exe.parent() {
        minpack_updater::cleanup_old_update_files(dir);
    }

    let mode = minpack_updater::detect_install_mode(&current_exe);
    let current_ver = env!("CARGO_PKG_VERSION");

    if !json {
        println!("MinPack v{current_ver} — Checking GitHub Releases (Ed25519 v2 verified)...");
    }

    let mut settings = minpack_updater::AppSettings::load_default();
    let outcome = minpack_updater::check_official_update(current_ver, mode, None, true)?;
    settings.last_checked_unix = Some(chrono::Utc::now().timestamp());
    let _ = settings.save_default();

    match outcome {
        minpack_updater::CheckOutcome::UpToDate { current_version } => {
            if json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&serde_json::json!({
                        "status": "upToDate",
                        "currentVersion": current_version,
                        "installMode": mode.label_en(),
                    }))?
                );
            } else {
                println!("You are already on the latest version (v{current_version}).");
            }
            Ok(())
        }
        minpack_updater::CheckOutcome::Skipped { .. } => Ok(()),
        minpack_updater::CheckOutcome::UpdateAvailable(offer) => {
            let info = offer.selected.info();
            if check_only {
                if json {
                    println!(
                        "{}",
                        serde_json::to_string_pretty(&serde_json::json!({
                            "status": "updateAvailable",
                            "currentVersion": offer.current_version,
                            "latestVersion": offer.manifest.version,
                            "publishedAt": offer.manifest.published_at,
                            "expiresAt": offer.manifest.expires_at,
                            "releaseUrl": offer.manifest.release_url,
                            "installMode": offer.install_mode.label_en(),
                            "asset": {
                                "fileName": info.file_name,
                                "sizeBytes": info.size_bytes,
                                "sha256": info.sha256,
                                "blake3": info.blake3,
                            },
                            "notesEn": offer.manifest.notes_en,
                            "notesVi": offer.manifest.notes_vi,
                        }))?
                    );
                    return Ok(());
                } else {
                    println!(
                        "\nNew version available: v{} -> v{} [Ed25519 v2 Verified]",
                        offer.current_version, offer.manifest.version
                    );
                    println!("Mode: {}", offer.install_mode.label_en());
                    println!(
                        "Asset: {} ({:.2} MB)",
                        info.file_name,
                        info.size_bytes as f64 / (1024.0 * 1024.0)
                    );
                    if !offer.manifest.notes_en.is_empty() {
                        println!("\nRelease Notes:\n{}", offer.manifest.notes_en);
                    }
                    println!("\nRun `mpk update --yes` to download and install.");
                    std::process::exit(10);
                }
            }

            if !json {
                println!(
                    "\nNew version available: v{} -> v{} [Ed25519 v2 Verified]",
                    offer.current_version, offer.manifest.version
                );
                println!("Mode: {}", offer.install_mode.label_en());
                println!(
                    "Asset: {} ({:.2} MB)",
                    info.file_name,
                    info.size_bytes as f64 / (1024.0 * 1024.0)
                );
                if !offer.manifest.notes_en.is_empty() {
                    println!("\nRelease Notes:\n{}", offer.manifest.notes_en);
                }
            }

            if !auto_yes {
                if !std::io::stdin().is_terminal() {
                    return Err("Non-interactive terminal; pass `--yes` to apply update.".into());
                }
                print!(
                    "\nDownload and install v{} now? [y/N]: ",
                    offer.manifest.version
                );
                let _ = std::io::stdout().flush();
                let mut answer = String::new();
                std::io::stdin().read_line(&mut answer)?;
                if !matches!(answer.trim().to_ascii_lowercase().as_str(), "y" | "yes") {
                    println!("Update cancelled.");
                    return Ok(());
                }
            }

            let staging = minpack_updater::create_private_staging_dir(&format!(
                "v{}",
                offer.manifest.version
            ))?;
            let cancel = CancelToken::new();
            let _guard = ActiveCancelGuard::register(&cancel);
            let show_progress = !json && std::io::stderr().is_terminal();

            let downloaded =
                minpack_updater::download_verified_artifact(info, &staging, true, &cancel, |p| {
                    if !show_progress {
                        return;
                    }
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
                })?;
            if show_progress {
                eprintln!("\nSHA-256 & BLAKE3 verified.");
            }
            minpack_updater::launch_update_apply(
                &downloaded,
                &offer.selected,
                &current_exe,
                current_ver,
                false,
            )?;
            if json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&serde_json::json!({
                        "status": "applying",
                        "fromVersion": current_ver,
                        "toVersion": offer.manifest.version,
                        "installMode": offer.install_mode.label_en(),
                    }))?
                );
            } else {
                println!("Updater started. Exiting mpk.exe for safe replacement.");
            }
            Ok(())
        }
    }
}

fn run_benchmark(
    size_mb: usize,
    threads: usize,
    json: bool,
) -> Result<(), Box<dyn std::error::Error>> {
    if !json {
        println!(
            "=== MinPack Multi-Core Benchmark ({} MiB mixed corpus, {} threads) ===",
            size_mb, threads
        );
    }

    // RAII TempDir guarantees cleanup even on error or Ctrl+C unwind!
    let tmp_dir = tempfile::Builder::new()
        .prefix("minpack_bench_")
        .tempdir()?;
    let tmp_root = tmp_dir.path();
    let src_dir = tmp_root.join("corpus");
    std::fs::create_dir_all(&src_dir)?;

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
        (
            "ZIP + Zstd MT",
            CreateFormat::ZipZstd,
            "bench_zst.zip",
            None,
        ),
        ("TAR.ZST (MT)", CreateFormat::TarZst, "bench.tar.zst", None),
        (
            "7-Zip (LZMA2 Solid)",
            CreateFormat::SevenZ,
            "bench.7z",
            None,
        ),
        (
            "MPK v2 Vault (Argon2id+GCM)",
            CreateFormat::MpkVault,
            "bench.mpk",
            Some("BenchVault!2026"),
        ),
    ];

    if !json {
        println!(
            "{:<30} | {:>10} | {:>10} | {:>10} | {:>8}",
            "Format", "Pack MB/s", "Unpack MB/s", "Out Size", "Saved"
        );
        println!("{:-<80}", "");
    }

    let cancel = CancelToken::new();
    let _guard = ActiveCancelGuard::register(&cancel);
    let mut json_rows = Vec::new();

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
            std::slice::from_ref(&src_dir),
            &out_archive,
            &opts,
            "bench",
            &NoopProgress,
            &cancel,
        )?;
        let pack_mbps = (c_rep.input_bytes as f64 / (1024.0 * 1024.0))
            / (c_rep.elapsed_ms.max(1) as f64 / 1000.0);

        let t_unpack = Instant::now();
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
            &cancel,
        )?;
        let unpack_ms = t_unpack.elapsed().as_millis().max(1) as f64;
        let unpack_mbps = (x_rep.bytes_written as f64 / (1024.0 * 1024.0)) / (unpack_ms / 1000.0);

        if json {
            json_rows.push(serde_json::json!({
                "format": label,
                "packMbps": (pack_mbps * 10.0).round() / 10.0,
                "unpackMbps": (unpack_mbps * 10.0).round() / 10.0,
                "inputBytes": c_rep.input_bytes,
                "outputBytes": c_rep.output_bytes,
                "savedPercent": (c_rep.ratio_percent * 10.0).round() / 10.0,
                "packMs": c_rep.elapsed_ms,
                "unpackMs": unpack_ms as u64,
            }));
        } else {
            println!(
                "{:<30} | {:>10.1} | {:>10.1} | {:>7.2} MB | {:>6.1}%",
                label,
                pack_mbps,
                unpack_mbps,
                c_rep.output_bytes as f64 / (1024.0 * 1024.0),
                c_rep.ratio_percent
            );
        }
    }

    if json {
        println!(
            "{}",
            serde_json::to_string_pretty(&serde_json::json!({
                "sizeMiB": size_mb,
                "threads": threads,
                "results": json_rows,
            }))?
        );
    }
    Ok(())
}

fn print_shell_completions(shell: CompletionShell) {
    match shell {
        CompletionShell::Powershell => {
            println!(
                r#"Register-ArgumentCompleter -Native -CommandName mpk -ScriptBlock {{
    param($wordToComplete, $commandAst, $cursorPosition)
    $cmds = @('l','info','x','e','cat','a','add','rm','rn','t','fix-utf8','hash','bench','shell','update','completions')
    $tokens = $commandAst.CommandElements
    if ($tokens.Count -le 2) {{
        $cmds | Where-Object {{ $_ -like "$wordToComplete*" }} | ForEach-Object {{
            [System.Management.Automation.CompletionResult]::new($_, $_, 'ParameterValue', $_)
        }}
    }}
}}"#
            );
        }
        CompletionShell::Bash => {
            println!(
                r#"_mpk_completions() {{
    local cur="${{COMP_WORDS[COMP_CWORD]}}"
    if [[ $COMP_CWORD -eq 1 ]]; then
        COMPREPLY=( $(compgen -W "l info x e cat a add rm rn t fix-utf8 hash bench shell update completions" -- "$cur") )
    else
        COMPREPLY=( $(compgen -f -- "$cur") )
    fi
}}
complete -F _mpk_completions mpk"#
            );
        }
        CompletionShell::Zsh => {
            println!(
                r#"#compdef mpk
_mpk() {{
    local -a commands
    commands=(
        'l:List archive entries'
        'info:Show archive metadata & encoding report'
        'x:Extract archive with directories'
        'e:Flat-extract archive files'
        'cat:Extract single entry to stdout'
        'a:Create new archive'
        'add:Add files to existing archive'
        'rm:Delete entries from existing archive'
        'rn:Rename entry inside existing archive'
        't:Test full archive integrity'
        'fix-utf8:Rewrite broken ZIP headers to UTF-8 NFC'
        'hash:Compute dual BLAKE3 and SHA-256 hashes'
        'bench:Run multi-core compression benchmark'
        'shell:Manage Windows Explorer context menu'
        'update:Check and apply Ed25519 v2 updates'
        'completions:Generate shell completion scripts'
    )
    _describe 'command' commands
}}
_mpk "$@""#
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn truncate_mid_never_underflows_on_tiny_widths() {
        assert_eq!(truncate_mid("abcdef", 0), "");
        assert_eq!(truncate_mid("abcdef", 1), "a");
        assert_eq!(truncate_mid("abcdef", 3), "abc");
        assert_eq!(truncate_mid("abcdef", 4), "...f");
        assert_eq!(truncate_mid("abcdefghij", 7), "ab...ij");
        assert_eq!(truncate_mid("short", 10), "short");
    }

    #[test]
    fn infer_format_rejects_unsupported_output_extensions() {
        assert_eq!(
            infer_format_from_output(Path::new("out.zip")).unwrap(),
            CreateFormat::Zip
        );
        assert_eq!(
            infer_format_from_output(Path::new("out.7z")).unwrap(),
            CreateFormat::SevenZ
        );
        assert_eq!(
            infer_format_from_output(Path::new("out.mpk")).unwrap(),
            CreateFormat::MpkVault
        );
        assert_eq!(
            infer_format_from_output(Path::new("out.tar")).unwrap(),
            CreateFormat::Tar
        );
        assert_eq!(
            infer_format_from_output(Path::new("out.tar.zst")).unwrap(),
            CreateFormat::TarZst
        );
        assert_eq!(
            infer_format_from_output(Path::new("out.tar.bz2")).unwrap(),
            CreateFormat::TarBz2
        );
        assert!(infer_format_from_output(Path::new("out.rar")).is_err());
        assert!(infer_format_from_output(Path::new("out.iso")).is_err());
        assert!(infer_format_from_output(Path::new("no_ext")).is_err());
    }

    #[test]
    fn parses_split_sizes_and_globs() {
        assert_eq!(parse_split_size("100m").unwrap(), 100 * 1024 * 1024);
        assert_eq!(parse_split_size("700MiB").unwrap(), 700 * 1024 * 1024);
        assert_eq!(parse_split_size("1g").unwrap(), 1024 * 1024 * 1024);
        assert!(parse_split_size("0").is_err());
        assert!(parse_split_size("-5m").is_err());
        assert!(parse_split_size("10k").is_err()); // below 64 KiB minimum

        assert!(wildcard_match_ci("docs/*.md", "docs/README.MD"));
        assert!(wildcard_match_ci("src/??.rs", "src/ui.rs"));
        assert!(!wildcard_match_ci("src/??.rs", "src/main.rs"));
    }
}
