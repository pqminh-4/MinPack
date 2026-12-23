//! Central Elm Message definitions for MinPack Native Iced 0.14 (v0.3.0).

use crate::state::{ContextMenuTarget, LocalDirState, SortColumn, SplitPreset};
use crate::theme::{LayoutMode, ThemePreset};
use iced::widget::{markdown, scrollable, text_editor};
use iced::{Event, window};
use minpack_core::{
    ArchiveMutation, Argon2Preset, CompressReport, CreateFormat, EncodingChoice, ExtractReport,
    FileCategory, ModifyOptions, ModifyReport, OpenedArchive, OverwritePolicy, RenderedPdfPage,
    RenderedRgba, SmartExtractMode, VerifyReport,
};
use minpack_updater::{CheckOutcome, UpdateOffer};
use std::path::PathBuf;
use std::sync::Arc;
use zeroize::Zeroizing;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeferredShortcut {
    SelectAll,
    OpenRename,
    DeleteSelected,
    MoveDown,
    MoveUp,
    EnterDir,
    NavigateParent,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PaneSlot {
    Primary,
    Secondary,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OpenFailureKind {
    PasswordRequired,
    WrongPassword,
    KeyfileRequired,
    Other,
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
        truncated: bool,
    },
    Markdown {
        text: String,
        encoding: String,
        raw_size: u64,
        truncated: bool,
    },
    Hex {
        dump: String,
        raw_size: u64,
        blake3_short: String,
        truncated: bool,
    },
    NestedArchive {
        entry_id: u32,
        virtual_name: String,
        raw_size: u64,
    },
}

#[derive(Clone)]
pub enum Message {
    // Lifecycle, window & real telemetry
    BackdropStatusUpdated(minstudio_ui::BackdropStatus),
    SetGlassMode(minstudio_ui::ThemeMode),
    SetGlassPreset(minstudio_ui::GlassSettings),
    SetBackdropFrost(f32),
    SetMenuExpandedFrost(f32),
    SetBlurMode(minstudio_ui::BackdropBlurMode),
    DockHover(bool),
    ToggleDockPin,
    DockTick(f32),
    ToggleInspector,
    OpenQuickCompressProfile {
        format: CreateFormat,
        level: i32,
    },
    CopyHashToClipboard(String),
    SystemEvent(Event),
    CheckSearchFocusForShortcut(DeferredShortcut, bool),
    WindowDrag,
    WindowMinimize,
    WindowToggleMaximize,
    WindowCloseClick,
    WindowCloseRequested(window::Id),
    WindowCloseFinalize(window::Id, bool),
    AnimationTick,
    TelemetryTick,
    PollProgress,
    CancelActiveJob,

    // Theme, Layout, Language & Settings
    SelectTheme(ThemePreset),
    CycleTheme,
    SelectLayout(LayoutMode),
    ToggleLanguage,
    ToggleHideJunk,
    OpenSettingsModal,
    OpenAboutModal,
    OpenPropertiesForArchive,
    OpenPropertiesForEntry {
        slot: PaneSlot,
        path: String,
    },
    ComputePropertiesHashes,
    PropertiesHashesReady(Result<(String, String), String>),
    OpenImageLightbox,
    LightboxZoom(f32),
    LightboxFit,
    OpenContextMenu(ContextMenuTarget),
    CloseContextMenu,
    CopyTextToClipboard(String),
    SettingsExtractModeChanged(SmartExtractMode),
    SettingsOverwriteChanged(OverwritePolicy),
    SettingsThreadsChanged(usize),
    ClearRecentArchives,

    // Opening, Tabs & Nested RAM Archives
    PickOpenArchive(PaneSlot),
    OpenArchivePath(
        PathBuf,
        PaneSlot,
        Option<Zeroizing<String>>,
        Option<PathBuf>,
    ),
    ArchiveOpened {
        slot: PaneSlot,
        path: PathBuf,
        result: Result<Arc<OpenedArchive>, (String, OpenFailureKind)>,
        used_password: Option<Zeroizing<String>>,
        used_keyfile: Option<PathBuf>,
    },
    OpenNestedArchiveRam {
        entry_id: u32,
        virtual_name: String,
    },
    NestedArchiveOpened {
        tab_id: Option<u64>,
        entry_id: u32,
        virtual_name: String,
        result: Result<Arc<OpenedArchive>, (String, OpenFailureKind)>,
        used_password: Option<Zeroizing<String>>,
    },
    PopNestedArchive,
    SwitchTab(usize),
    CloseTab(usize),
    CloseSecondaryPane,

    #[cfg(debug_assertions)]
    GenerateDemoArchive,
    #[cfg(debug_assertions)]
    DemoArchiveReady(Result<PathBuf, String>),

    // Local Filesystem Dual-Pane (Hyperion Vault)
    PickLocalFolder(PaneSlot),
    NavigateLocalDir(PaneSlot, PathBuf),
    LocalDirLoaded {
        slot: PaneSlot,
        state: LocalDirState,
    },
    NavigateLocalParent(PaneSlot),
    SelectLocalEntry(PaneSlot, PathBuf),
    TransferLeftToRight,
    TransferRightToLeft,

    // Browsing, Multi-Select, Sort, Virtual Scroll & Filtering
    NavigateDir(PaneSlot, String),
    NavigateParent(PaneSlot),
    SelectMillerRootDir(String),
    SelectMillerSubDir(String),
    SelectEntry(PaneSlot, String),
    SelectAllEntries,
    ToggleSortColumn(SortColumn),
    FileListScrolled(scrollable::Viewport),
    SetCategoryFilter(Option<FileCategory>),
    SearchChanged(String),
    TreemapClicked(String),
    SetEncoding(EncodingChoice),
    EncodingReopened {
        tab_id: u64,
        result: Result<Arc<OpenedArchive>, String>,
    },

    // Zero-Extract RAM Preview & Swiss Filmstrip Thumbnails
    PreviewLoaded {
        request_id: u64,
        source: PaneSlot,
        entry_path: String,
        result: Result<LoadedPreviewPayload, (String, OpenFailureKind)>,
    },
    ThumbnailLoaded {
        tab_path: PathBuf,
        entry_path: String,
        rgba: Option<RenderedRgba>,
    },
    PdfPrevPage,
    PdfNextPage,
    PdfZoomIn,
    PdfZoomOut,
    CodeEditorAction(text_editor::Action),
    MarkdownLinkClicked(markdown::Uri),

    // Extraction (Quick & Advanced Modal), UTF-8 Rewrite & Verification
    PickSmartExtractAll,
    PickExtractSelected,
    OpenExtractOptionsModal {
        selected_only: bool,
    },
    ExtractModalPickDest,
    ExtractModalDestPicked(Option<PathBuf>),
    ExtractModalModeChanged(SmartExtractMode),
    ExtractModalOverwriteChanged(OverwritePolicy),
    ExtractModalToggleJunk(bool),
    ExtractModalToggleHighRatio(bool),
    ExtractModalToggleMtime(bool),
    ExtractModalToggleFlat(bool),
    ExtractModalThreadsChanged(usize),
    ExtractModalSubmit,
    RunExtract {
        dest_dir: PathBuf,
        selected_only: bool,
    },
    ExtractFinished {
        tab_id: Option<u64>,
        result: Result<ExtractReport, (String, OpenFailureKind)>,
        dest_dir: PathBuf,
        selected_only: bool,
    },
    RewriteUtf8Zip,
    RewriteUtf8Finished {
        result: Result<(PathBuf, u64), String>,
        open_after: bool,
    },
    VerifyIntegrity,
    VerifyFinished {
        tab_id: Option<u64>,
        result: Result<VerifyReport, (String, OpenFailureKind)>,
        open_after: Option<PathBuf>,
    },
    OpenVerifyReportModal,

    // Direct Archive Editing (Add / Delete / Rename) & OLE Drag-Out
    EditAddFiles,
    EditAddFolder,
    EditAddInputsPicked(Vec<PathBuf>),
    EditDeleteSelected,
    ConfirmDeleteSubmit,
    OpenRenameModal,
    RenameInputChanged(String),
    RenameSubmit,
    ArchiveModified {
        archive_path: PathBuf,
        mutations: Vec<ArchiveMutation>,
        opts: ModifyOptions,
        result: Result<ModifyReport, (String, OpenFailureKind)>,
    },
    StartDragOutSelected,
    DragOutFinished(Result<bool, String>),

    // Smart Drop-In Choice Modal
    DropChoiceAddToCurrent,
    DropChoiceCreateNew,

    // Create Archive / Argon2id Vault Modal
    OpenCreateModal(CreateFormat),
    CloseModal,
    CreateAddFiles,
    CreateAddFolder,
    CreateInputsPicked(Vec<PathBuf>),
    CreateRemoveInput(usize),
    CreateClearInputs,
    CreateFormatChanged(CreateFormat),
    CreateLevelChanged(i32),
    CreateArgonPresetChanged(Argon2Preset),
    CreateToggleSolid(bool),
    CreateSplitChanged(SplitPreset),
    CreatePasswordChanged(String),
    CreatePickKeyfile,
    CreateKeyfilePicked(Option<PathBuf>),
    CreateClearKeyfile,
    CreateSubmit,
    CreateOutputPicked(Option<PathBuf>),
    CreateFinished(Result<CompressReport, String>),

    // Password Unlock Modal (handles Open, Preview, Extract, Verify, Modify!)
    UnlockPasswordChanged(String),
    UnlockPickKeyfile,
    UnlockKeyfilePicked(Option<PathBuf>),
    UnlockClearKeyfile,
    UnlockSubmit,

    // Floating Ctrl+K Command Palette (scrollable & arrow-key navigable)
    ToggleCommandPalette,
    CommandQueryChanged(String),
    PaletteMoveSelection(isize),
    RunCommandIndex(usize),

    // Auto-Update (Ed25519 v2 + Dual Hash + Async Apply)
    CheckForUpdates(bool),
    UpdateCheckFinished {
        manual: bool,
        result: Result<CheckOutcome, String>,
    },
    OpenUpdateModal,
    StartUpdateDownload,
    CancelUpdateDownload,
    PollUpdateDownload,
    UpdateDownloadFinished(Result<(PathBuf, UpdateOffer), (String, bool)>), // (err, cancelled)
    UpdateApplyFinished(Result<(), String>),
    SkipAvailableVersion,
    ToggleAutoCheckUpdates,
    OpenReleasePage(String),
    OpenFolderInExplorer(PathBuf),

    // Notifications & Dialog No-Op
    DismissToast,
    NoOp,
}
