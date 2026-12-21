//! Core Elm boot, update dispatcher, and adaptive Subscription scheduler.

pub mod archive;
pub mod navigation;
pub mod preview;
pub mod shortcuts;
pub mod update;

use crate::i18n::{Language, tr};
use crate::message::{Message, PaneSlot};
use crate::platform::{win_effects, win_shell};
use crate::state::{
    ActiveModal, CachedFileList, CreateArchiveForm, ExtractOptionsForm, MinPackApp, PreviewState,
    SecondaryPane, SharedProgress, SortColumn, SortDir, StartupAction, UpdateState,
};
use crate::telemetry::cpu_win32::CpuTelemetrySampler;
use crate::theme::{LayoutMode, ThemePreset};
use crate::views::view_root;
use iced::keyboard::Modifiers;
use iced::{Element, Subscription, Task, Theme, event, time, window};
use minpack_core::{OverwritePolicy, SmartExtractMode, num_threads_default};
use minpack_updater::{AppSettings, DownloadProgress};
use parking_lot::Mutex;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::Duration;
use zeroize::Zeroizing;

fn parse_extract_mode(s: &str) -> SmartExtractMode {
    match s {
        "direct" => SmartExtractMode::Direct,
        "subfolder" => SmartExtractMode::IntoSubfolder,
        _ => SmartExtractMode::Smart,
    }
}

pub fn extract_mode_to_str(m: SmartExtractMode) -> &'static str {
    match m {
        SmartExtractMode::Smart => "smart",
        SmartExtractMode::Direct => "direct",
        SmartExtractMode::IntoSubfolder => "subfolder",
    }
}

fn parse_overwrite(s: &str) -> OverwritePolicy {
    match s {
        "skip" => OverwritePolicy::Skip,
        "rename" => OverwritePolicy::Rename,
        _ => OverwritePolicy::Overwrite,
    }
}

pub fn overwrite_to_str(o: OverwritePolicy) -> &'static str {
    match o {
        OverwritePolicy::Overwrite => "overwrite",
        OverwritePolicy::Skip => "skip",
        OverwritePolicy::Rename => "rename",
    }
}

impl MinPackApp {
    pub fn boot(startup: StartupAction, updated_from: Option<String>) -> (Self, Task<Message>) {
        let settings = AppSettings::load_default();
        let theme = ThemePreset::from_key(&settings.theme);
        let layout = LayoutMode::from_key(&settings.layout);
        let lang = if settings.language.eq_ignore_ascii_case("en") {
            Language::En
        } else {
            Language::Vi
        };
        let hide_junk = settings.hide_os_junk;
        let default_threads = settings
            .threads
            .filter(|&t| t > 0)
            .unwrap_or_else(num_threads_default)
            .clamp(1, 64);

        let mut cpu_sampler = CpuTelemetrySampler::new();
        let initial_loads = cpu_sampler.sample_per_core(default_threads.min(16));
        // Real zero baseline — never fake throughput wave ramps!
        let initial_wave = vec![0.0_f32; 24];

        let welcome_toast = updated_from.map(|prev| {
            let cur = env!("CARGO_PKG_VERSION");
            let msg = match lang {
                Language::Vi => format!("Đã cập nhật thành công MinPack v{prev} → v{cur} ✓"),
                Language::En => format!("Successfully updated MinPack v{prev} → v{cur} ✓"),
            };
            (msg, false)
        });

        let should_auto = settings.should_auto_check(chrono::Utc::now().timestamp());
        let extract_form = ExtractOptionsForm {
            dest_dir: std::path::PathBuf::new(),
            selected_only: false,
            mode: parse_extract_mode(&settings.default_extract_mode),
            overwrite: parse_overwrite(&settings.default_overwrite),
            strip_os_junk: hide_junk,
            allow_high_ratio: false,
            restore_mtime: true,
            flat_extract: false,
            threads: default_threads,
        };
        let init_win_size = (
            settings.window_width.unwrap_or(1380.0).round() as u32,
            settings.window_height.unwrap_or(840.0).round() as u32,
        );

        let initial_glass_mode = if theme.is_dark() {
            minstudio_ui::ThemeMode::VisionGlass
        } else {
            minstudio_ui::ThemeMode::VisionGlassLight
        };
        let initial_glass = minstudio_ui::GlassSettings::balanced().with_menu_expanded_frost(0.92);
        let layout_preset =
            minstudio_ui::LayoutPreset::default_for_app(minstudio_ui::AppId::MinPack);
        let initial_dock = layout_preset.initial_dock_state();

        let mut app = Self {
            theme,
            layout,
            lang,
            hide_junk,
            thread_count: default_threads,
            backdrop_translucent: false,
            glass_mode: initial_glass_mode,
            backdrop_status: minstudio_ui::BackdropStatus::Disabled,
            glass: initial_glass,
            layout_preset,
            dock: initial_dock,
            inspector_open: true,
            glass_panel_open: false,
            cursor_norm: [-1.0, -1.0],
            window_focused: true,
            window_size: init_win_size,
            modifiers: Modifiers::empty(),

            tabs: Vec::new(),
            active_tab: 0,
            secondary: SecondaryPane::Empty,

            category_filter: None,
            search_query: String::new(),
            sort_col: SortColumn::Name,
            sort_dir: SortDir::Asc,
            file_list_cache: CachedFileList::default(),
            file_list_scroll_y: 0.0,
            file_list_viewport_h: 600.0,

            preview: PreviewState::Empty,
            preview_pdf_page: 0,
            preview_pdf_zoom: 1.0,
            preview_request_id: 0,

            thumbnails: HashMap::new(),
            thumb_inflight: HashSet::new(),

            modal: ActiveModal::None,
            cmd_query: String::new(),
            palette_selected_idx: 0,
            create_form: CreateArchiveForm::default(),
            extract_form,
            unlock_password: Zeroizing::new(String::new()),
            unlock_keyfile: None,

            is_file_hovered: false,
            busy_label: None,
            active_cancel: None,
            live_progress: SharedProgress::default(),
            peak_speed_bps: 0,
            core_loads: initial_loads,
            cpu_sampler,
            wave_samples: initial_wave,
            shader_time: 0.0,
            toast: welcome_toast,

            settings,
            update_state: UpdateState::Idle,
            update_progress: Arc::new(Mutex::new(DownloadProgress {
                bytes_done: 0,
                total_bytes: 0,
                speed_bps: 0,
            })),
            update_cancel: None,

            progress_shared: Arc::new(Mutex::new(SharedProgress::default())),
        };

        let mut tasks = vec![win_effects::apply_vision_backdrop(
            app.glass_mode,
            app.glass.blur_mode,
            Message::BackdropStatusUpdated,
        )];
        if app.settings.window_maximized {
            tasks.push(window::oldest().then(|maybe_id| match maybe_id {
                Some(id) => window::maximize(id, true),
                None => Task::none(),
            }));
        }

        match startup {
            StartupAction::OpenPaths(paths) => {
                for path in paths {
                    if crate::state::tabs::looks_like_archive_path(&path) {
                        tasks.push(archive::spawn_open_archive(
                            path,
                            PaneSlot::Primary,
                            None,
                            None,
                        ));
                    }
                }
            }
            StartupAction::SmartExtract(paths) => {
                if let Some(first) = paths.into_iter().next() {
                    tasks.push(archive::spawn_quick_shell_extract(
                        &mut app,
                        first,
                        SmartExtractMode::Smart,
                    ));
                }
            }
            StartupAction::ExtractSubfolder(paths) => {
                if let Some(first) = paths.into_iter().next() {
                    tasks.push(archive::spawn_quick_shell_extract(
                        &mut app,
                        first,
                        SmartExtractMode::IntoSubfolder,
                    ));
                }
            }
            StartupAction::FixUtf8(paths) => {
                if let Some(first) = paths.into_iter().next() {
                    tasks.push(archive::spawn_quick_shell_fix_utf8(&mut app, first));
                }
            }
            StartupAction::Verify(paths) => {
                if let Some(first) = paths.into_iter().next() {
                    tasks.push(archive::spawn_quick_shell_verify(&mut app, first));
                }
            }
            StartupAction::CreateVault(paths) => {
                app.create_form
                    .reset_for(minpack_core::CreateFormat::MpkVault, paths);
                app.modal = ActiveModal::CreateArchive;
            }
            StartupAction::QuickCompress {
                format,
                out,
                inputs,
            } => {
                tasks.push(archive::spawn_quick_shell_compress(
                    &mut app, format, out, inputs,
                ));
            }
        }

        if should_auto {
            tasks.push(Task::done(Message::CheckForUpdates(false)));
        }

        (app, Task::batch(tasks))
    }

    pub fn title(&self) -> String {
        let t = tr(self.lang);
        if let Some(tab) = self.active_tab() {
            format!("{} — {} ({})", tab.title, t.app_title, self.theme.name())
        } else {
            format!("{} — {}", t.app_title, self.theme.name())
        }
    }

    pub fn iced_theme(&self) -> Theme {
        self.studio_theme().iced_theme()
    }

    pub fn style(&self, _theme: &Theme) -> iced::theme::Style {
        self.studio_theme().application_style()
    }

    pub fn subscription(&self) -> Subscription<Message> {
        let mut subs = vec![
            event::listen().map(Message::SystemEvent),
            window::close_requests().map(Message::WindowCloseRequested),
        ];

        if self.dock.is_animating() {
            subs.push(time::every(Duration::from_millis(16)).map(|_| Message::DockTick(0.016)));
        }

        // Animate WGSL shader ONLY when window is focused and either on Welcome screen or Obsidian Prism layout
        let shader_visible = !self.glass_mode.is_lite()
            && (self.tabs.is_empty()
                || (self.layout == LayoutMode::TreemapList
                    && self.theme == ThemePreset::ObsidianPrism));
        if self.window_focused && shader_visible {
            subs.push(time::every(Duration::from_millis(33)).map(|_| Message::AnimationTick));
        }

        // Real Win32 per-core CPU telemetry every 500ms ONLY when focused & telemetry inspector is visible
        if self.window_focused && (self.inspector_open || self.layout == LayoutMode::MillerColumns)
        {
            subs.push(time::every(Duration::from_millis(500)).map(|_| Message::TelemetryTick));
        }

        if self.busy_label.is_some() {
            subs.push(time::every(Duration::from_millis(60)).map(|_| Message::PollProgress));
        }
        if matches!(self.update_state, UpdateState::Downloading { .. }) {
            subs.push(time::every(Duration::from_millis(90)).map(|_| Message::PollUpdateDownload));
        }
        Subscription::batch(subs)
    }

    pub fn view(&self) -> Element<'_, Message> {
        view_root(self)
    }

    pub fn update(&mut self, msg: Message) -> Task<Message> {
        match msg {
            Message::BackdropStatusUpdated(status) => {
                self.backdrop_status = status;
                self.backdrop_translucent =
                    self.glass_mode.is_translucent() && status.is_translucent_active();
                Task::none()
            }
            Message::SetGlassMode(mode) => {
                self.glass_mode = mode;
                if mode == minstudio_ui::ThemeMode::VisionGlassLight
                    || mode == minstudio_ui::ThemeMode::LuminousPearl
                {
                    self.theme = ThemePreset::SwissPorcelain;
                } else if self.theme == ThemePreset::SwissPorcelain {
                    self.theme = ThemePreset::ObsidianPrism;
                }
                win_effects::apply_vision_backdrop(
                    self.glass_mode,
                    self.glass.blur_mode,
                    Message::BackdropStatusUpdated,
                )
            }
            Message::ToggleGlassPanel => {
                // Theme & Glass settings live exclusively inside Settings Modal
                self.glass_panel_open = false;
                self.modal = ActiveModal::Settings;
                Task::none()
            }
            Message::SetGlassPreset(preset) => {
                self.glass = preset;
                win_effects::apply_vision_backdrop(
                    self.glass_mode,
                    self.glass.blur_mode,
                    Message::BackdropStatusUpdated,
                )
            }
            Message::SetBackdropFrost(val) => {
                self.glass = self.glass.with_backdrop_frost(val);
                Task::none()
            }
            Message::SetMenuExpandedFrost(val) => {
                self.glass = self.glass.with_menu_expanded_frost(val);
                Task::none()
            }
            Message::SetBlurMode(blur) => {
                self.glass.blur_mode = blur;
                win_effects::apply_vision_backdrop(
                    self.glass_mode,
                    self.glass.blur_mode,
                    Message::BackdropStatusUpdated,
                )
            }
            Message::DockHover(hovered) => {
                self.dock.set_hovered(hovered);
                Task::none()
            }
            Message::ToggleDockPin => {
                self.dock.toggle_pin();
                Task::none()
            }
            Message::DockTick(dt) => {
                self.dock.tick(dt);
                Task::none()
            }
            Message::ToggleInspector => {
                self.inspector_open = !self.inspector_open;
                Task::none()
            }
            Message::OpenQuickCompressProfile { format, level } => {
                if self.is_busy() {
                    self.toast = Some((tr(self.lang).busy_wait_toast.to_string(), true));
                    return Task::none();
                }
                self.create_form.reset_for(format, Vec::new());
                self.create_form.level = level.clamp(1, 9);
                self.modal = ActiveModal::CreateArchive;
                Task::none()
            }
            Message::CopyHashToClipboard(hash) => {
                self.toast = Some((tr(self.lang).ws_hash_copied.to_string(), false));
                iced::clipboard::write(hash)
            }
            Message::WindowDrag => window::oldest().and_then(window::drag),
            Message::WindowMinimize => window::oldest().and_then(|id| window::minimize(id, true)),
            Message::WindowToggleMaximize => window::oldest().and_then(window::toggle_maximize),
            Message::WindowCloseClick => window::oldest().then(|maybe_id| match maybe_id {
                Some(id) => Task::done(Message::WindowCloseRequested(id)),
                None => iced::exit(),
            }),
            Message::WindowCloseRequested(id) => {
                if self.is_busy() {
                    if let Some(cancel) = self.active_cancel.take() {
                        cancel.cancel();
                    }
                    if let Some(cancel) = self.update_cancel.take() {
                        cancel.cancel();
                    }
                }
                window::is_maximized(id).map(move |is_max| Message::WindowCloseFinalize(id, is_max))
            }
            Message::WindowCloseFinalize(id, is_max) => {
                self.settings.window_maximized = is_max;
                if !is_max {
                    self.settings.window_width = Some(self.window_size.0.max(1040) as f32);
                    self.settings.window_height = Some(self.window_size.1.max(680) as f32);
                }
                self.save_settings_quietly();
                window::close(id)
            }
            Message::AnimationTick => {
                self.shader_time = (self.shader_time + 0.033) % 628.0;
                Task::none()
            }
            Message::TelemetryTick => {
                self.core_loads = self.cpu_sampler.sample_per_core(self.thread_count.min(16));
                Task::none()
            }
            Message::PollProgress => {
                let snap = self.progress_shared.lock().clone();
                self.live_progress = snap.clone();
                if snap.speed_bps > self.peak_speed_bps {
                    self.peak_speed_bps = snap.speed_bps;
                }
                let scale = (self.peak_speed_bps.max(100 * 1024 * 1024)) as f32;
                let norm = (snap.speed_bps as f32 / scale).clamp(0.0, 0.96);
                self.wave_samples.remove(0);
                self.wave_samples.push(norm);
                Task::none()
            }
            Message::CancelActiveJob => {
                if let Some(cancel) = self.active_cancel.take() {
                    cancel.cancel();
                    let msg = match self.lang {
                        Language::Vi => "Đang hủy tác vụ nền...",
                        Language::En => "Cancelling background task...",
                    };
                    self.toast = Some((msg.to_string(), false));
                }
                Task::none()
            }

            // Events & Keyboard shortcuts
            Message::SystemEvent(ev) => shortcuts::handle_system_event(self, ev),

            // Theme, Layout, Language, Settings
            Message::SelectTheme(preset) => {
                self.theme = preset;
                self.layout = preset.default_layout();
                self.settings.theme = preset.to_key().to_string();
                self.settings.layout = self.layout.to_key().to_string();
                self.save_settings_quietly();
                if preset.is_dark()
                    && matches!(
                        self.glass_mode,
                        minstudio_ui::ThemeMode::VisionGlassLight
                            | minstudio_ui::ThemeMode::LuminousPearl
                    )
                {
                    self.glass_mode = if self.glass_mode.is_translucent() {
                        minstudio_ui::ThemeMode::VisionGlass
                    } else {
                        minstudio_ui::ThemeMode::ObsidianAurora
                    };
                } else if !preset.is_dark()
                    && matches!(
                        self.glass_mode,
                        minstudio_ui::ThemeMode::VisionGlass
                            | minstudio_ui::ThemeMode::ObsidianAurora
                    )
                {
                    self.glass_mode = if self.glass_mode.is_translucent() {
                        minstudio_ui::ThemeMode::VisionGlassLight
                    } else {
                        minstudio_ui::ThemeMode::LuminousPearl
                    };
                }
                let thumb_task = preview::maybe_spawn_filmstrip_thumbnails(self);
                Task::batch([
                    win_effects::apply_vision_backdrop(
                        self.glass_mode,
                        self.glass.blur_mode,
                        Message::BackdropStatusUpdated,
                    ),
                    thumb_task,
                ])
            }
            Message::CycleTheme => {
                let next = self.theme.next();
                self.update(Message::SelectTheme(next))
            }
            Message::SelectLayout(mode) => {
                self.layout = mode;
                self.settings.layout = mode.to_key().to_string();
                self.save_settings_quietly();
                preview::maybe_spawn_filmstrip_thumbnails(self)
            }
            Message::ToggleLanguage => {
                self.lang = self.lang.toggle();
                self.settings.language = match self.lang {
                    Language::Vi => "vi".to_string(),
                    Language::En => "en".to_string(),
                };
                self.save_settings_quietly();
                Task::none()
            }
            Message::ToggleHideJunk => {
                self.hide_junk = !self.hide_junk;
                self.settings.hide_os_junk = self.hide_junk;
                self.extract_form.strip_os_junk = self.hide_junk;
                self.invalidate_file_list_cache();
                self.refresh_file_list_cache();
                self.save_settings_quietly();
                Task::none()
            }
            Message::OpenSettingsModal => {
                self.modal = ActiveModal::Settings;
                Task::none()
            }
            Message::SettingsExtractModeChanged(mode) => {
                self.extract_form.mode = mode;
                self.settings.default_extract_mode = extract_mode_to_str(mode).to_string();
                self.save_settings_quietly();
                Task::none()
            }
            Message::SettingsOverwriteChanged(ow) => {
                self.extract_form.overwrite = ow;
                self.settings.default_overwrite = overwrite_to_str(ow).to_string();
                self.save_settings_quietly();
                Task::none()
            }
            Message::SettingsThreadsChanged(n) => {
                let clamped = n.clamp(1, 64);
                self.thread_count = clamped;
                self.extract_form.threads = clamped;
                self.settings.threads = Some(clamped);
                self.save_settings_quietly();
                Task::none()
            }
            Message::ClearRecentArchives => {
                self.settings.recent_archives.clear();
                self.save_settings_quietly();
                Task::none()
            }

            // Archive lifecycle, extract, create, verify, modify, Dual-Pane transfer
            Message::PickOpenArchive(_)
            | Message::OpenArchivePath(..)
            | Message::ArchiveOpened { .. }
            | Message::OpenNestedArchiveRam { .. }
            | Message::NestedArchiveOpened { .. }
            | Message::PopNestedArchive
            | Message::SwitchTab(_)
            | Message::CloseTab(_)
            | Message::CloseSecondaryPane
            | Message::PickSmartExtractAll
            | Message::PickExtractSelected
            | Message::OpenExtractOptionsModal { .. }
            | Message::ExtractModalPickDest
            | Message::ExtractModalDestPicked(_)
            | Message::ExtractModalModeChanged(_)
            | Message::ExtractModalOverwriteChanged(_)
            | Message::ExtractModalToggleJunk(_)
            | Message::ExtractModalToggleHighRatio(_)
            | Message::ExtractModalToggleMtime(_)
            | Message::ExtractModalToggleFlat(_)
            | Message::ExtractModalThreadsChanged(_)
            | Message::ExtractModalSubmit
            | Message::RunExtract { .. }
            | Message::ExtractFinished { .. }
            | Message::RewriteUtf8Zip
            | Message::RewriteUtf8Finished(_)
            | Message::VerifyIntegrity
            | Message::VerifyFinished(_)
            | Message::OpenVerifyReportModal
            | Message::EditAddFiles
            | Message::EditAddFolder
            | Message::EditAddInputsPicked(_)
            | Message::EditDeleteSelected
            | Message::OpenRenameModal
            | Message::RenameInputChanged(_)
            | Message::RenameSubmit
            | Message::ArchiveModified { .. }
            | Message::DropChoiceAddToCurrent
            | Message::DropChoiceCreateNew
            | Message::OpenCreateModal(_)
            | Message::CloseModal
            | Message::CreateAddFiles
            | Message::CreateAddFolder
            | Message::CreateInputsPicked(_)
            | Message::CreateRemoveInput(_)
            | Message::CreateClearInputs
            | Message::CreateFormatChanged(_)
            | Message::CreateLevelChanged(_)
            | Message::CreateArgonPresetChanged(_)
            | Message::CreateToggleSolid(_)
            | Message::CreateSplitChanged(_)
            | Message::CreatePasswordChanged(_)
            | Message::CreatePickKeyfile
            | Message::CreateKeyfilePicked(_)
            | Message::CreateClearKeyfile
            | Message::CreateSubmit
            | Message::CreateOutputPicked(_)
            | Message::CreateFinished(_)
            | Message::UnlockPasswordChanged(_)
            | Message::UnlockPickKeyfile
            | Message::UnlockKeyfilePicked(_)
            | Message::UnlockSubmit
            | Message::TransferLeftToRight
            | Message::TransferRightToLeft => archive::handle_archive_message(self, msg),

            #[cfg(debug_assertions)]
            Message::GenerateDemoArchive | Message::DemoArchiveReady(_) => {
                archive::handle_archive_message(self, msg)
            }

            // Navigation, Multi-Select, Sort, Virtual Scroll, Local Dual-Pane, OLE Drag-Out
            Message::PickLocalFolder(_)
            | Message::NavigateLocalDir(..)
            | Message::NavigateLocalParent(_)
            | Message::SelectLocalEntry(..)
            | Message::NavigateDir(..)
            | Message::NavigateParent(_)
            | Message::SelectMillerRootDir(_)
            | Message::SelectMillerSubDir(_)
            | Message::SelectEntry(..)
            | Message::SelectAllEntries
            | Message::ToggleSortColumn(_)
            | Message::FileListScrolled(_)
            | Message::SetCategoryFilter(_)
            | Message::SearchChanged(_)
            | Message::TreemapClicked(_)
            | Message::SetEncoding(_)
            | Message::StartDragOutSelected
            | Message::DragOutFinished(_)
            | Message::ToggleCommandPalette
            | Message::CommandQueryChanged(_)
            | Message::PaletteMoveSelection(_)
            | Message::RunCommandIndex(_) => navigation::handle_navigation_message(self, msg),

            // RAM Previews, PDF zoom, Markdown links, Filmstrip Thumbnails
            Message::PreviewLoaded { .. }
            | Message::ThumbnailLoaded { .. }
            | Message::PdfPrevPage
            | Message::PdfNextPage
            | Message::PdfZoomIn
            | Message::PdfZoomOut
            | Message::CodeEditorAction(_)
            | Message::MarkdownLinkClicked(_) => preview::handle_preview_message(self, msg),

            // Ed25519 v2 Auto-Update
            Message::CheckForUpdates(_)
            | Message::UpdateCheckFinished { .. }
            | Message::OpenUpdateModal
            | Message::StartUpdateDownload
            | Message::CancelUpdateDownload
            | Message::PollUpdateDownload
            | Message::UpdateDownloadFinished(_)
            | Message::UpdateApplyFinished(_)
            | Message::SkipAvailableVersion
            | Message::ToggleAutoCheckUpdates
            | Message::OpenReleasePage(_) => update::handle_update_message(self, msg),

            Message::OpenFolderInExplorer(dir) => {
                if let Err(e) = win_shell::open_folder_in_explorer(&dir) {
                    self.toast = Some((e, true));
                }
                Task::none()
            }
            Message::DismissToast => {
                self.toast = None;
                Task::none()
            }
        }
    }
}
