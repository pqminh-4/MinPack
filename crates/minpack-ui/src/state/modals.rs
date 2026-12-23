//! Modal forms, pending protected actions (for encrypted ZIP/7z/RAR/MPK auto-resume),
//! extract/create option models, Properties/About/Lightbox/ConfirmDelete modals, and
//! internal right-click Context Menu state. All secret passwords are wrapped in `Zeroizing<String>`.

use crate::message::PaneSlot;
use iced::Point;
use iced::widget::image;
use minpack_core::{
    ArchiveMutation, Argon2Preset, CreateFormat, ExtractOptions, ModifyOptions, OverwritePolicy,
    SmartExtractMode, VerifyReport, num_threads_default,
};
use std::path::PathBuf;
use zeroize::Zeroizing;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SplitPreset {
    #[default]
    None,
    Mb100,
    Mb700,
    Gb4,
}

impl SplitPreset {
    pub const ALL: [Self; 4] = [Self::None, Self::Mb100, Self::Mb700, Self::Gb4];

    pub fn bytes(self) -> Option<u64> {
        match self {
            Self::None => None,
            Self::Mb100 => Some(100 * 1024 * 1024),
            Self::Mb700 => Some(700 * 1024 * 1024),
            Self::Gb4 => Some(4 * 1024 * 1024 * 1024),
        }
    }

    pub fn label(self, none_label: &'static str) -> &'static str {
        match self {
            Self::None => none_label,
            Self::Mb100 => "100 MiB",
            Self::Mb700 => "700 MiB",
            Self::Gb4 => "4 GiB",
        }
    }
}

pub struct CreateArchiveForm {
    pub inputs: Vec<PathBuf>,
    pub format: CreateFormat,
    pub level: i32,
    pub password: Zeroizing<String>,
    pub argon_preset: Argon2Preset,
    pub keyfile_path: Option<PathBuf>,
    pub solid: bool,
    pub split: SplitPreset,
}

impl Default for CreateArchiveForm {
    fn default() -> Self {
        Self {
            inputs: Vec::new(),
            format: CreateFormat::ZipZstd,
            level: 5,
            password: Zeroizing::new(String::new()),
            argon_preset: Argon2Preset::Balanced,
            keyfile_path: None,
            solid: true,
            split: SplitPreset::None,
        }
    }
}

impl CreateArchiveForm {
    pub fn reset_for(&mut self, fmt: CreateFormat, prefill_inputs: Vec<PathBuf>) {
        self.inputs = prefill_inputs;
        self.format = fmt;
        self.level = 5;
        self.password = Zeroizing::new(String::new());
        self.argon_preset = Argon2Preset::Balanced;
        self.keyfile_path = None;
        self.solid = true;
        self.split = SplitPreset::None;
    }

    pub fn wipe_secrets(&mut self) {
        self.password = Zeroizing::new(String::new());
        self.keyfile_path = None;
    }
}

pub struct ExtractOptionsForm {
    pub dest_dir: PathBuf,
    pub selected_only: bool,
    pub mode: SmartExtractMode,
    pub overwrite: OverwritePolicy,
    pub strip_os_junk: bool,
    pub allow_high_ratio: bool,
    pub restore_mtime: bool,
    pub flat_extract: bool,
    pub threads: usize,
}

impl Default for ExtractOptionsForm {
    fn default() -> Self {
        Self {
            dest_dir: PathBuf::new(),
            selected_only: false,
            mode: SmartExtractMode::Smart,
            overwrite: OverwritePolicy::Overwrite,
            strip_os_junk: true,
            allow_high_ratio: false,
            restore_mtime: true,
            flat_extract: false,
            threads: num_threads_default(),
        }
    }
}

#[derive(Clone)]
pub enum PendingProtectedAction {
    OpenArchive {
        path: PathBuf,
        slot: PaneSlot,
    },
    OpenNestedRam {
        tab_id: Option<u64>,
        entry_id: u32,
        virtual_name: String,
    },
    PreviewEntry {
        source: PaneSlot,
        entry_path: String,
        pdf_page: usize,
    },
    Extract {
        tab_id: Option<u64>,
        dest_dir: PathBuf,
        selected_only: bool,
        opts: ExtractOptions,
    },
    Verify {
        tab_id: Option<u64>,
    },
    Modify {
        archive_path: PathBuf,
        mutations: Vec<ArchiveMutation>,
        opts: ModifyOptions,
    },
}

#[derive(Debug, Clone)]
pub enum PropertiesTarget {
    Archive {
        path: PathBuf,
        title: String,
        format: String,
        total_files: u64,
        total_dirs: u64,
        uncompressed: u64,
        compressed: u64,
        ratio: f32,
        encryption: Option<String>,
        encoding: String,
        is_solid: bool,
        aead_chunks: u64,
        is_in_memory: bool,
    },
    Entry {
        slot: PaneSlot,
        entry_id: Option<u32>,
        name: String,
        path: String,
        is_dir: bool,
        size: u64,
        compressed_size: u64,
        modified_ts: Option<i64>,
        crc32: Option<u32>,
        method: String,
        encrypted: bool,
        child_count: u32,
    },
}

#[derive(Debug, Clone)]
pub struct PropertiesState {
    pub target: PropertiesTarget,
    pub blake3: Option<String>,
    pub sha256: Option<String>,
    pub computing_hashes: bool,
    pub hash_error: Option<String>,
}

#[derive(Debug, Clone)]
pub enum ContextMenuTarget {
    Entry {
        slot: PaneSlot,
        path: String,
        is_dir: bool,
    },
    Tab {
        index: usize,
    },
}

#[derive(Debug, Clone)]
pub struct ContextMenuState {
    pub target: ContextMenuTarget,
    pub position: Point,
}

pub enum ActiveModal {
    None,
    CommandPalette,
    CreateArchive,
    ExtractOptions,
    Settings,
    About,
    Properties(Box<PropertiesState>),
    ImageLightbox {
        entry_name: String,
        handle: image::Handle,
        original_width: u32,
        original_height: u32,
        mime: String,
        raw_size: u64,
        zoom: f32,
    },
    ConfirmDelete {
        archive_path: PathBuf,
        archive_name: String,
        paths: Vec<String>,
    },
    UnlockArchive {
        title: String,
        action: PendingProtectedAction,
        error: Option<String>,
    },
    VerifyReport(VerifyReport),
    RenameEntry {
        original_path: String,
        new_path: String,
    },
    DropFilesChoice {
        paths: Vec<PathBuf>,
    },
    Update,
}
