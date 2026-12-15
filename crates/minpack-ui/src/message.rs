//! Central Elm Message definitions for MinPack Native Iced 0.14.

use crate::theme::{LayoutMode, ThemePreset};
use iced::Event;
use iced::widget::{markdown, text_editor};
use minpack_core::{
    Argon2Preset, CompressReport, CreateFormat, EncodingChoice, ExtractReport, FileCategory,
    OpenedArchive, RenderedPdfPage, RenderedRgba, VerifyReport,
};
use minpack_updater::{CheckOutcome, UpdateOffer};
use std::path::PathBuf;
use std::sync::Arc;

#[derive(Debug, Clone)]
pub enum PaneSlot {
    Primary,
    Secondary,
}

#[derive(Debug, Clone)]
pub enum LoadedPreviewPayload {
    Image {
        img: RenderedRgba,
        mime: String,
        raw_size: u64,
        decode_ms: u64,
    },
    Pdf {
        page: RenderedPdfPage,
        raw_size: u64,
        decode_ms: u64,
    },
    Code {
        text: String,
        language: String,
        encoding: String,
        raw_size: u64,
        blake3_short: String,
    },
    Markdown {
        text: String,
        encoding: String,
        raw_size: u64,
    },
    Hex {
        dump: String,
        raw_size: u64,
        blake3_short: String,
    },
    Info {
        title: String,
        detail: String,
    },
}

#[derive(Clone)]
pub enum Message {
    // Lifecycle & platform
    BackdropApplied,
    SystemEvent(Event),
    AnimationTick,

    // Theme, Layout & Language (hot-swappable)
    SelectTheme(ThemePreset),
    CycleTheme,
    SelectLayout(LayoutMode),
    ToggleLanguage,
    ToggleHideJunk,

    // Opening & Tab Management
    PickOpenArchive(PaneSlot),
    OpenArchivePath(PathBuf, PaneSlot, Option<String>, Option<PathBuf>),
    ArchiveOpened {
        slot: PaneSlot,
        path: PathBuf,
        result: Result<Arc<OpenedArchive>, (String, bool)>, // (error_msg, needs_password)
        used_password: Option<String>,
        used_keyfile: Option<PathBuf>,
    },
    GenerateDemoArchive,
    DemoArchiveReady(Result<PathBuf, String>),
    SwitchTab(usize),
    CloseTab(usize),

    // Browsing, Miller Columns, Filtering & Search
    NavigateDir(PaneSlot, String),
    NavigateParent(PaneSlot),
    SelectMillerRootDir(String),
    SelectMillerSubDir(String),
    SelectEntry(PaneSlot, String),
    SetCategoryFilter(Option<FileCategory>),
    SearchChanged(String),
    TreemapClicked(String),
    SetEncoding(EncodingChoice),

    // Zero-Extract RAM Preview
    PreviewLoaded {
        entry_path: String,
        result: Result<LoadedPreviewPayload, String>,
    },
    PdfPrevPage,
    PdfNextPage,
    CodeEditorAction(text_editor::Action),
    MarkdownLinkClicked(#[allow(dead_code)] markdown::Uri),

    // Extraction, UTF-8 Rewrite & Verification
    PickSmartExtractAll,
    PickExtractSelected,
    RunExtract {
        dest_dir: PathBuf,
        selected_only: bool,
    },
    ExtractFinished(Result<ExtractReport, String>),
    RewriteUtf8Zip,
    RewriteUtf8Finished(Result<(PathBuf, u64), String>),
    VerifyIntegrity,
    VerifyFinished(Result<VerifyReport, String>),
    PollProgress,

    // Create Archive / Argon2id Vault Modal
    OpenCreateModal(CreateFormat),
    CloseModal,
    CreateAddFiles,
    CreateAddFolder,
    CreateInputsPicked(Vec<PathBuf>),
    CreateFormatChanged(CreateFormat),
    CreateLevelChanged(i32),
    CreateArgonPresetChanged(Argon2Preset),
    CreatePasswordChanged(String),
    CreatePickKeyfile,
    CreateKeyfilePicked(Option<PathBuf>),
    CreateSubmit,
    CreateOutputPicked(Option<PathBuf>),
    CreateFinished(Result<CompressReport, String>),

    // Password Unlock Modal
    UnlockPasswordChanged(String),
    UnlockPickKeyfile,
    UnlockKeyfilePicked(Option<PathBuf>),
    UnlockSubmit,

    // Floating Ctrl+K Command Palette
    ToggleCommandPalette,
    CommandQueryChanged(String),
    RunCommandIndex(usize),

    // Auto-Update (Ed25519 + Dual Hash)
    CheckForUpdates(bool),
    UpdateCheckFinished {
        manual: bool,
        result: Result<CheckOutcome, String>,
    },
    OpenUpdateModal,
    StartUpdateDownload,
    CancelUpdateDownload,
    PollUpdateDownload,
    UpdateDownloadFinished(Result<(PathBuf, UpdateOffer), String>),
    SkipAvailableVersion,
    ToggleAutoCheckUpdates,
    OpenReleasePage(String),

    // Notifications
    DismissToast,
}
