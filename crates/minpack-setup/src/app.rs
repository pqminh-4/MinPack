//! Frameless Native Iced 0.14 (`tiny-skia`) Installer & Maintenance Application.

use crate::backdrop::{
    ChromeGlyph, ChromeIcon, SequoiaBackdrop, SequoiaProgressBar, SpinnerIconHalo, StepStatusDot,
    StepVisualState, SuccessHeroBadge,
};
use crate::engine::{
    APP_VERSION, ExistingInstall, InstallAction, InstallOptions, ProgressEvent, SetupArgs,
    UninstallOptions, available_disk_space, classify_install_action, compressed_payload_bytes,
    detect_existing_install, detect_system_prefers_light_theme, format_bytes, format_speed,
    launch_minpack, load_install_manifest, open_folder_native, required_disk_bytes,
    run_install_with_progress, run_uninstall_with_progress, spawn_self_cleanup_worker,
};
use crate::i18n::Lang;
use crate::theme::{self, Palette, SetupTheme};
use crate::win_chrome;
use iced::widget::{
    Column, Container, Row, Space, button, canvas, checkbox, column, container, image, mouse_area,
    row, scrollable, stack, text, text_input,
};
use iced::{
    Alignment, Element, Event, Font, Length, Padding, Size, Subscription, Task, Theme, event, font,
    keyboard, time, window,
};

const FONT_BOLD: Font = Font {
    weight: font::Weight::Bold,
    ..Font::DEFAULT
};
const FONT_SEMIBOLD: Font = Font {
    weight: font::Weight::Semibold,
    ..Font::DEFAULT
};

fn decode_hero_icon() -> image::Handle {
    static HANDLE: std::sync::OnceLock<image::Handle> = std::sync::OnceLock::new();
    HANDLE
        .get_or_init(|| {
            let img = ::image::load_from_memory(HERO_ICON_PNG)
                .expect("embedded hero PNG")
                .to_rgba8();
            let (w, h) = img.dimensions();
            image::Handle::from_rgba(w, h, img.into_raw())
        })
        .clone()
}
use std::path::PathBuf;
use std::sync::{Arc, Mutex, mpsc};
use std::time::Duration;

const HERO_ICON_PNG: &[u8] = include_bytes!("../../minpack-ui/assets/icons/128x128@2x.png");
pub const WINDOW_WIDTH: f32 = 580.0;

#[derive(Debug, Clone, PartialEq, Eq)]
enum Screen {
    Welcome,
    UninstallConfirm,
    Running {
        is_uninstall: bool,
    },
    Finished {
        is_uninstall: bool,
        target_dir: PathBuf,
        created_start_menu: bool,
        created_desktop: bool,
        added_to_path: bool,
        registered_context_menu: bool,
        registered_file_associations: bool,
        needs_self_cleanup_worker: bool,
    },
    Error {
        message: String,
        was_uninstall: bool,
    },
}

#[derive(Debug, Clone)]
pub enum Message {
    ChromeReady,
    DragWindow,
    MinimizeWindow,
    CloseWindow,
    SetLang(Lang),
    ToggleTheme,
    ToggleCustomize,
    TargetDirChanged(String),
    BrowseFolder,
    FolderPicked(Option<PathBuf>),
    ToggleStartMenu(bool),
    ToggleDesktop(bool),
    TogglePath(bool),
    ToggleContextMenu(bool),
    ToggleFileAssoc(bool),
    ToggleRemoveUserData(bool),
    ToggleLaunchAfter(bool),
    GoToUninstall,
    StartInstall,
    StartUninstall,
    Tick,
    SystemEvent(Event),
    WindowCloseRequested,
    OpenInstalledFolder,
    FinishAndExit,
    RetryFromError,
    #[cfg(debug_assertions)]
    QaTick,
    #[cfg(debug_assertions)]
    QaScreenshotCaptured(window::Screenshot),
}

#[derive(Debug, Clone)]
struct StepItem {
    state: StepVisualState,
    right_note: String,
}

pub struct SetupApp {
    args: SetupArgs,
    screen: Screen,
    lang: Lang,
    theme: SetupTheme,
    backdrop_cache: canvas::Cache,
    hero_handle: image::Handle,

    existing: Option<ExistingInstall>,
    action: InstallAction,

    // Express & Custom options
    customize_expanded: bool,
    target_dir_input: String,
    free_space_bytes: Option<u64>,
    create_start_menu: bool,
    create_desktop: bool,
    add_to_path: bool,
    register_context_menu: bool,
    register_file_associations: bool,

    // Uninstall & Completion options
    remove_user_data: bool,
    launch_after_finish: bool,
    return_to_uninstall_on_error: bool,

    // Running state
    progress: f32,
    current_file: String,
    current_file_size: u64,
    speed_bps: f64,
    steps: Vec<StepItem>,
    anim_phase: f32,
    rx: Option<Arc<Mutex<mpsc::Receiver<ProgressEvent>>>>,
    preview_mode: bool,
    #[cfg(debug_assertions)]
    qa_ticks: u8,
}

impl SetupApp {
    pub fn initial_height(args: &SetupArgs) -> f32 {
        Self::initial_height_for(args, detect_existing_install().is_some())
    }

    pub fn initial_height_for(args: &SetupArgs, has_existing: bool) -> f32 {
        let extra = if has_existing { 42.0 } else { 0.0 };
        match args.preview.as_deref() {
            Some("expanded") => 606.0 + extra,
            Some("progress") => 430.0,
            Some("done") => 445.0,
            Some("uninstall") => 465.0,
            _ if args.uninstall => 465.0,
            _ => 396.0 + extra,
        }
    }

    pub fn boot(args: SetupArgs) -> (Self, Task<Message>) {
        let existing = detect_existing_install();
        let action = classify_install_action(existing.as_ref(), APP_VERSION);

        let initial_target = if args.target_dir_explicit {
            args.target_dir.clone()
        } else if let Some(ref ex) = existing {
            ex.install_dir.clone()
        } else {
            args.target_dir.clone()
        };

        let saved_manifest = load_install_manifest(&initial_target);
        let free_space_bytes = available_disk_space(&initial_target);
        let mut lang = if let Some(ref ov) = args.lang_override {
            if ov.eq_ignore_ascii_case("en") {
                Lang::En
            } else {
                Lang::Vi
            }
        } else {
            saved_manifest
                .as_ref()
                .and_then(|m| {
                    if m.language.eq_ignore_ascii_case("en") {
                        Some(Lang::En)
                    } else if m.language.eq_ignore_ascii_case("vi") {
                        Some(Lang::Vi)
                    } else {
                        None
                    }
                })
                .unwrap_or_else(Lang::detect)
        };
        let mut theme = if args.qa_light {
            SetupTheme::WarmPorcelain
        } else if args.qa_capture.is_some() {
            SetupTheme::SequoiaDark
        } else if detect_system_prefers_light_theme() {
            SetupTheme::WarmPorcelain
        } else {
            SetupTheme::SequoiaDark
        };
        let mut customize_expanded = false;
        let mut preview_mode = false;
        let mut progress = 0.0f32;
        let mut current_file = String::new();
        let mut current_file_size = 0u64;
        let mut speed_bps = 0.0f64;
        let mut steps = Vec::new();

        #[cfg(debug_assertions)]
        let preview_arg = args.preview.clone();
        #[cfg(not(debug_assertions))]
        let preview_arg: Option<String> = None;

        let screen = if let Some(ref p) = preview_arg {
            preview_mode = true;
            lang = Lang::Vi;
            match p.as_str() {
                "expanded" => {
                    customize_expanded = true;
                    Screen::Welcome
                }
                "progress" => {
                    progress = 0.68;
                    current_file = "MinPack.exe".into();
                    current_file_size = 37_800_000;
                    speed_bps = 184.0 * 1024.0 * 1024.0;
                    steps = vec![
                        StepItem {
                            state: StepVisualState::Done,
                            right_note: lang.step_done().into(),
                        },
                        StepItem {
                            state: StepVisualState::Active,
                            right_note: "MinPack.exe".into(),
                        },
                        StepItem {
                            state: StepVisualState::Pending,
                            right_note: String::new(),
                        },
                        StepItem {
                            state: StepVisualState::Pending,
                            right_note: String::new(),
                        },
                    ];
                    Screen::Running {
                        is_uninstall: false,
                    }
                }
                "done" => Screen::Finished {
                    is_uninstall: false,
                    target_dir: initial_target.clone(),
                    created_start_menu: true,
                    created_desktop: true,
                    added_to_path: true,
                    registered_context_menu: true,
                    registered_file_associations: true,
                    needs_self_cleanup_worker: false,
                },
                "uninstall" => {
                    theme = SetupTheme::WarmPorcelain;
                    Screen::UninstallConfirm
                }
                _ => Screen::Welcome,
            }
        } else if args.uninstall {
            Screen::UninstallConfirm
        } else {
            Screen::Welcome
        };

        let (c_start, c_desk, c_path, c_ctx, c_assoc) = match &saved_manifest {
            Some(m) => (
                m.create_start_menu && !args.no_start_menu,
                m.create_desktop && !args.no_desktop,
                m.add_to_path && !args.no_path,
                m.register_context_menu && !args.no_context_menu,
                m.register_file_associations && !args.no_assoc,
            ),
            None => (
                !args.no_start_menu,
                !args.no_desktop,
                !args.no_path,
                !args.no_context_menu,
                !args.no_assoc,
            ),
        };

        let remove_user_data = args.remove_data;
        let app = Self {
            args,
            screen,
            lang,
            theme,
            backdrop_cache: canvas::Cache::new(),
            hero_handle: decode_hero_icon(),
            existing,
            action,
            customize_expanded,
            target_dir_input: initial_target.display().to_string(),
            free_space_bytes,
            create_start_menu: c_start,
            create_desktop: c_desk,
            add_to_path: c_path,
            register_context_menu: c_ctx,
            register_file_associations: c_assoc,
            remove_user_data,
            launch_after_finish: true,
            return_to_uninstall_on_error: false,
            progress,
            current_file,
            current_file_size,
            speed_bps,
            steps,
            anim_phase: 0.0,
            rx: None,
            preview_mode,
            #[cfg(debug_assertions)]
            qa_ticks: 0,
        };

        let is_dark = app.theme.is_dark();
        let target_h = app.desired_height();
        let boot_task = Task::batch([
            win_chrome::apply_frameless_chrome(is_dark, || Message::ChromeReady),
            resize_window(target_h),
        ]);
        (app, boot_task)
    }

    pub fn title(&self) -> String {
        format!("{} v{APP_VERSION}", self.lang.window_title())
    }

    pub fn iced_theme(&self) -> Theme {
        self.theme.iced_theme()
    }

    pub fn subscription(&self) -> Subscription<Message> {
        let mut subs = vec![
            window::close_requests().map(|_| Message::WindowCloseRequested),
            event::listen().map(Message::SystemEvent),
        ];
        if matches!(self.screen, Screen::Running { .. }) {
            subs.push(time::every(Duration::from_millis(50)).map(|_| Message::Tick));
        }
        #[cfg(debug_assertions)]
        if self.args.qa_capture.is_some() {
            subs.push(time::every(Duration::from_millis(100)).map(|_| Message::QaTick));
        }
        Subscription::batch(subs)
    }

    fn desired_height(&self) -> f32 {
        Self::height_for_screen(
            &self.screen,
            self.customize_expanded,
            self.existing.is_some(),
        )
    }

    fn height_for_screen(screen: &Screen, customize_expanded: bool, has_existing: bool) -> f32 {
        match screen {
            Screen::Welcome => {
                let extra_banner = if has_existing { 42.0 } else { 0.0 };
                if customize_expanded {
                    606.0 + extra_banner
                } else {
                    396.0 + extra_banner
                }
            }
            Screen::UninstallConfirm => 465.0,
            Screen::Running { is_uninstall } => {
                if *is_uninstall {
                    395.0
                } else {
                    430.0
                }
            }
            Screen::Finished { is_uninstall, .. } => {
                if *is_uninstall {
                    345.0
                } else {
                    445.0
                }
            }
            Screen::Error { .. } => 410.0,
        }
    }

    pub fn update(&mut self, msg: Message) -> Task<Message> {
        match msg {
            Message::ChromeReady => Task::none(),
            Message::DragWindow => window::latest().then(|id| match id {
                Some(id) => window::drag(id),
                None => Task::none(),
            }),
            Message::MinimizeWindow => window::latest().then(|id| match id {
                Some(id) => window::minimize(id, true),
                None => Task::none(),
            }),
            Message::CloseWindow | Message::WindowCloseRequested => {
                if matches!(self.screen, Screen::Running { .. }) && !self.preview_mode {
                    return Task::none();
                }
                self.exit_cleanly(false)
            }
            Message::SystemEvent(ev) => {
                match ev {
                    Event::Window(window::Event::Resized(_)) => {
                        self.backdrop_cache.clear();
                    }
                    Event::Keyboard(keyboard::Event::KeyPressed {
                        key: keyboard::Key::Named(named),
                        ..
                    }) => match named {
                        keyboard::key::Named::Escape => {
                            if !matches!(self.screen, Screen::Running { .. }) {
                                return self.exit_cleanly(false);
                            }
                        }
                        keyboard::key::Named::Enter => {
                            if matches!(self.screen, Screen::Finished { .. }) {
                                return self.exit_cleanly(true);
                            }
                        }
                        _ => {}
                    },
                    _ => {}
                }
                Task::none()
            }
            Message::SetLang(lang) => {
                self.lang = lang;
                // Refresh completed step notes so switching VI/EN mid-install never leaves stale text
                for step in &mut self.steps {
                    if step.state == StepVisualState::Done {
                        step.right_note = self.lang.step_done().to_string();
                    }
                }
                Task::none()
            }
            Message::ToggleTheme => {
                self.theme = self.theme.toggle();
                self.backdrop_cache.clear();
                win_chrome::apply_frameless_chrome(self.theme.is_dark(), || Message::ChromeReady)
            }
            Message::ToggleCustomize => {
                self.customize_expanded = !self.customize_expanded;
                self.backdrop_cache.clear();
                resize_window(self.desired_height())
            }
            Message::TargetDirChanged(v) => {
                self.target_dir_input = v;
                self.free_space_bytes =
                    available_disk_space(&PathBuf::from(&self.target_dir_input));
                Task::none()
            }
            Message::BrowseFolder => {
                let cur = PathBuf::from(&self.target_dir_input);
                Task::perform(
                    async move {
                        let mut dlg = rfd::AsyncFileDialog::new();
                        if cur.exists() {
                            dlg = dlg.set_directory(&cur);
                        }
                        dlg.pick_folder().await.map(|h| h.path().to_path_buf())
                    },
                    Message::FolderPicked,
                )
            }
            Message::FolderPicked(Some(path)) => {
                let chosen = if path
                    .file_name()
                    .map(|n| n.to_string_lossy().eq_ignore_ascii_case("MinPack"))
                    .unwrap_or(false)
                {
                    path
                } else {
                    path.join("MinPack")
                };
                self.free_space_bytes = available_disk_space(&chosen);
                self.target_dir_input = chosen.display().to_string();
                Task::none()
            }
            Message::FolderPicked(None) => Task::none(),
            Message::ToggleStartMenu(v) => {
                self.create_start_menu = v;
                Task::none()
            }
            Message::ToggleDesktop(v) => {
                self.create_desktop = v;
                Task::none()
            }
            Message::TogglePath(v) => {
                self.add_to_path = v;
                Task::none()
            }
            Message::ToggleContextMenu(v) => {
                self.register_context_menu = v;
                Task::none()
            }
            Message::ToggleFileAssoc(v) => {
                self.register_file_associations = v;
                Task::none()
            }
            Message::ToggleRemoveUserData(v) => {
                self.remove_user_data = v;
                Task::none()
            }
            Message::ToggleLaunchAfter(v) => {
                self.launch_after_finish = v;
                Task::none()
            }
            Message::GoToUninstall => {
                self.screen = Screen::UninstallConfirm;
                self.backdrop_cache.clear();
                resize_window(self.desired_height())
            }
            Message::StartInstall => {
                if self.preview_mode {
                    return Task::none();
                }
                let from_uninstall_screen = matches!(self.screen, Screen::UninstallConfirm);
                let target = if from_uninstall_screen {
                    self.existing
                        .as_ref()
                        .map(|e| e.install_dir.clone())
                        .unwrap_or_else(|| PathBuf::from(self.target_dir_input.trim()))
                } else {
                    PathBuf::from(self.target_dir_input.trim())
                };
                let resolved_target = if target.as_os_str().is_empty() {
                    crate::engine::default_install_dir()
                } else {
                    target
                };
                // Enforce disk space check before starting install
                let req = required_disk_bytes();
                if let Some(free) = available_disk_space(&resolved_target)
                    && free < req
                {
                    self.screen = Screen::Error {
                        message: self
                            .lang
                            .insufficient_space_err(&format_bytes(req), &format_bytes(free)),
                        was_uninstall: from_uninstall_screen,
                    };
                    self.backdrop_cache.clear();
                    return resize_window(self.desired_height());
                }
                let opts = InstallOptions {
                    target_dir: resolved_target,
                    create_start_menu: self.create_start_menu,
                    create_desktop: self.create_desktop,
                    add_to_path: self.add_to_path,
                    register_context_menu: self.register_context_menu,
                    register_file_associations: self.register_file_associations,
                    skip_os_integration: self.args.no_system_integration,
                    language: match self.lang {
                        Lang::Vi => "vi".to_string(),
                        Lang::En => "en".to_string(),
                    },
                };
                self.begin_worker(false, from_uninstall_screen, Some(opts), None)
            }
            Message::StartUninstall => {
                if self.preview_mode {
                    return Task::none();
                }
                let target = self
                    .existing
                    .as_ref()
                    .map(|e| e.install_dir.clone())
                    .unwrap_or_else(|| PathBuf::from(self.target_dir_input.trim()));
                let opts = UninstallOptions {
                    target_dir: if target.as_os_str().is_empty() {
                        crate::engine::default_install_dir()
                    } else {
                        target
                    },
                    remove_user_data: self.remove_user_data,
                    skip_os_integration: self.args.no_system_integration,
                };
                self.begin_worker(true, true, None, Some(opts))
            }
            Message::Tick => {
                self.anim_phase += 0.033;
                let mut resize_needed = false;
                let drained: Vec<ProgressEvent> = if let Some(ref rx_arc) = self.rx {
                    if let Ok(rx) = rx_arc.lock() {
                        let mut out = Vec::new();
                        while let Ok(ev) = rx.try_recv() {
                            out.push(ev);
                        }
                        out
                    } else {
                        Vec::new()
                    }
                } else {
                    Vec::new()
                };

                for ev in drained {
                    match ev {
                        ProgressEvent::StepStarted { step, detail } => {
                            if let Some(item) = self.steps.get_mut(step) {
                                item.state = StepVisualState::Active;
                                item.right_note = detail;
                            }
                        }
                        ProgressEvent::ExtractionProgress {
                            fraction,
                            current_file,
                            file_size_bytes,
                            speed_bps,
                        } => {
                            self.progress = fraction.clamp(self.progress, 1.0);
                            if !current_file.is_empty() {
                                self.current_file = current_file;
                            }
                            if file_size_bytes > 0 {
                                self.current_file_size = file_size_bytes;
                            }
                            if speed_bps > 0.0 {
                                self.speed_bps = speed_bps;
                            }
                        }
                        ProgressEvent::StepFinished { step } => {
                            if let Some(item) = self.steps.get_mut(step) {
                                item.state = StepVisualState::Done;
                                item.right_note = self.lang.step_done().to_string();
                            }
                        }
                        ProgressEvent::Completed {
                            is_uninstall,
                            target_dir,
                            created_start_menu,
                            created_desktop,
                            added_to_path,
                            registered_context_menu,
                            registered_file_associations,
                            needs_self_cleanup_worker,
                        } => {
                            self.progress = 1.0;
                            self.rx = None;
                            self.screen = Screen::Finished {
                                is_uninstall,
                                target_dir,
                                created_start_menu,
                                created_desktop,
                                added_to_path,
                                registered_context_menu,
                                registered_file_associations,
                                needs_self_cleanup_worker,
                            };
                            resize_needed = true;
                        }
                        ProgressEvent::Failed(err) => {
                            let was_uninstall = self.return_to_uninstall_on_error;
                            self.rx = None;
                            self.screen = Screen::Error {
                                message: err,
                                was_uninstall,
                            };
                            resize_needed = true;
                        }
                    }
                }

                if resize_needed {
                    self.backdrop_cache.clear();
                    resize_window(self.desired_height())
                } else {
                    Task::none()
                }
            }
            Message::OpenInstalledFolder => {
                if let Screen::Finished { ref target_dir, .. } = self.screen {
                    open_folder_native(target_dir);
                }
                Task::none()
            }
            Message::FinishAndExit => self.exit_cleanly(true),
            Message::RetryFromError => {
                let was_uninst = matches!(
                    self.screen,
                    Screen::Error {
                        was_uninstall: true,
                        ..
                    }
                );
                self.screen = if was_uninst {
                    Screen::UninstallConfirm
                } else {
                    Screen::Welcome
                };
                self.backdrop_cache.clear();
                resize_window(self.desired_height())
            }
            #[cfg(debug_assertions)]
            Message::QaTick => {
                self.qa_ticks = self.qa_ticks.saturating_add(1);
                if self.qa_ticks == 8 {
                    window::latest().then(|maybe_id| match maybe_id {
                        Some(id) => window::screenshot(id).map(Message::QaScreenshotCaptured),
                        None => iced::exit(),
                    })
                } else {
                    Task::none()
                }
            }
            #[cfg(debug_assertions)]
            Message::QaScreenshotCaptured(shot) => {
                if let Some(ref out_path) = self.args.qa_capture {
                    if let Some(parent) = out_path.parent() {
                        let _ = std::fs::create_dir_all(parent);
                    }
                    if let Some(img) = ::image::RgbaImage::from_raw(
                        shot.size.width,
                        shot.size.height,
                        shot.rgba.to_vec(),
                    ) {
                        let _ = img.save(out_path);
                    }
                }
                iced::exit()
            }
        }
    }

    fn begin_worker(
        &mut self,
        is_uninstall: bool,
        return_to_uninstall_on_error: bool,
        install_opts: Option<InstallOptions>,
        uninstall_opts: Option<UninstallOptions>,
    ) -> Task<Message> {
        self.return_to_uninstall_on_error = return_to_uninstall_on_error;
        let step_count = if is_uninstall { 3 } else { 4 };
        self.steps = (0..step_count)
            .map(|_| StepItem {
                state: StepVisualState::Pending,
                right_note: String::new(),
            })
            .collect();
        self.progress = 0.04;
        self.current_file.clear();
        self.current_file_size = 0;
        self.speed_bps = 0.0;
        self.screen = Screen::Running { is_uninstall };

        let (tx, rx) = mpsc::channel::<ProgressEvent>();
        self.rx = Some(Arc::new(Mutex::new(rx)));

        std::thread::spawn(move || {
            let res = if let Some(opts) = install_opts {
                run_install_with_progress(&opts, |ev| {
                    let _ = tx.send(ev);
                })
            } else if let Some(opts) = uninstall_opts {
                run_uninstall_with_progress(&opts, |ev| {
                    let _ = tx.send(ev);
                })
            } else {
                Ok(())
            };
            if let Err(err) = res {
                let _ = tx.send(ProgressEvent::Failed(err));
            }
        });

        self.backdrop_cache.clear();
        resize_window(self.desired_height())
    }

    fn exit_cleanly(&self, trigger_finish_actions: bool) -> Task<Message> {
        if let Screen::Finished {
            is_uninstall,
            ref target_dir,
            needs_self_cleanup_worker,
            ..
        } = self.screen
        {
            if is_uninstall && needs_self_cleanup_worker && !self.preview_mode {
                spawn_self_cleanup_worker(target_dir);
            } else if !is_uninstall
                && trigger_finish_actions
                && self.launch_after_finish
                && !self.preview_mode
            {
                launch_minpack(target_dir, self.args.updated_from.as_deref());
            }
        }
        iced::exit()
    }

    pub fn view(&self) -> Element<'_, Message> {
        let p = self.theme.palette();

        let bg = canvas(SequoiaBackdrop {
            palette: p,
            cache: &self.backdrop_cache,
        })
        .width(Length::Fill)
        .height(Length::Fill);

        let body: Element<'_, Message> = match &self.screen {
            Screen::Welcome => self.view_welcome(p),
            Screen::UninstallConfirm => self.view_uninstall_confirm(p),
            Screen::Running { is_uninstall } => self.view_running(p, *is_uninstall),
            Screen::Finished {
                is_uninstall,
                target_dir,
                created_start_menu,
                created_desktop,
                added_to_path,
                registered_context_menu,
                registered_file_associations,
                ..
            } => self.view_finished(
                p,
                *is_uninstall,
                target_dir,
                *created_start_menu,
                *created_desktop,
                *added_to_path,
                *registered_context_menu,
                *registered_file_associations,
            ),
            Screen::Error { message, .. } => self.view_error(p, message),
        };

        let foreground = column![
            self.view_titlebar(p),
            container(body).width(Length::Fill).height(Length::Fill),
        ]
        .width(Length::Fill)
        .height(Length::Fill);

        stack![bg, foreground]
            .width(Length::Fill)
            .height(Length::Fill)
            .into()
    }

    fn view_titlebar(&self, p: Palette) -> Element<'_, Message> {
        let brand_left = mouse_area(
            row![
                image(self.hero_handle.clone()).width(20).height(20),
                text(self.lang.window_title())
                    .size(13)
                    .font(FONT_SEMIBOLD)
                    .color(p.text_primary),
                container(text(format!("v{APP_VERSION}")).size(11).color(p.text_muted),)
                    .padding([2, 7])
                    .style(move |_| theme::version_badge(p)),
                Space::new().width(Length::Fill),
            ]
            .spacing(8)
            .align_y(Alignment::Center)
            .width(Length::Fill)
            .height(42),
        )
        .on_press(Message::DragWindow);

        let lang_switch = container(
            row![
                button(text("VI").size(11))
                    .padding([3, 8])
                    .style(move |_, s| theme::lang_pill_button(p, self.lang == Lang::Vi, s))
                    .on_press(Message::SetLang(Lang::Vi)),
                button(text("EN").size(11))
                    .padding([3, 8])
                    .style(move |_, s| theme::lang_pill_button(p, self.lang == Lang::En, s))
                    .on_press(Message::SetLang(Lang::En)),
            ]
            .spacing(2),
        )
        .padding(2)
        .style(move |_| theme::lang_group_container(p));

        let theme_btn = button(
            canvas(ChromeIcon {
                glyph: if self.theme.is_dark() {
                    ChromeGlyph::Moon
                } else {
                    ChromeGlyph::Sun
                },
                color: p.text_secondary,
            })
            .width(16)
            .height(16),
        )
        .padding([6, 7])
        .style(move |_, s| theme::ghost_button(p, s))
        .on_press(Message::ToggleTheme);

        let min_btn = button(
            canvas(ChromeIcon {
                glyph: ChromeGlyph::Minimize,
                color: p.text_secondary,
            })
            .width(14)
            .height(14),
        )
        .padding([7, 9])
        .style(move |_, s| theme::ghost_button(p, s))
        .on_press(Message::MinimizeWindow);

        let can_close = !matches!(self.screen, Screen::Running { .. }) || self.preview_mode;
        let close_btn = button(
            canvas(ChromeIcon {
                glyph: ChromeGlyph::Close,
                color: if can_close {
                    p.text_secondary
                } else {
                    p.text_muted
                },
            })
            .width(14)
            .height(14),
        )
        .padding([7, 9])
        .style(move |_, s| theme::close_button(p, s))
        .on_press_maybe(can_close.then_some(Message::CloseWindow));

        container(
            row![brand_left, lang_switch, theme_btn, min_btn, close_btn]
                .spacing(6)
                .align_y(Alignment::Center),
        )
        .padding(Padding {
            top: 0.0,
            right: 10.0,
            bottom: 0.0,
            left: 16.0,
        })
        .height(42)
        .width(Length::Fill)
        .into()
    }

    fn view_welcome(&self, p: Palette) -> Element<'_, Message> {
        let pills = row![
            pill_tag(p, "Native Iced 0.14"),
            pill_tag(p, "0% WebView2"),
            pill_tag(p, self.lang.pill_no_uac()),
        ]
        .spacing(7);

        let hero = row![
            image(self.hero_handle.clone()).width(74).height(74),
            column![
                text("MinPack")
                    .size(28)
                    .font(FONT_BOLD)
                    .color(p.text_primary),
                text(self.lang.hero_subtitle())
                    .size(13)
                    .color(p.text_secondary),
                Space::new().height(4),
                pills,
            ]
            .spacing(4),
        ]
        .spacing(18)
        .align_y(Alignment::Center);

        let mut content = Column::new().spacing(14).push(hero);

        // Existing install banner (Upgrade / Repair detection)
        match &self.action {
            InstallAction::Upgrade { from } => {
                content = content.push(
                    container(
                        text(self.lang.upgrade_banner(from, APP_VERSION))
                            .size(12)
                            .color(p.accent),
                    )
                    .padding([7, 12])
                    .width(Length::Fill)
                    .style(move |_| container::Style {
                        background: Some(iced::Background::Color(p.accent_soft)),
                        border: iced::Border {
                            color: p.accent_border,
                            width: 1.0,
                            radius: 9.0.into(),
                        },
                        ..Default::default()
                    }),
                );
            }
            InstallAction::Repair { current } => {
                content = content.push(
                    container(
                        text(self.lang.installed_banner(current))
                            .size(12)
                            .color(p.text_secondary),
                    )
                    .padding([7, 12])
                    .width(Length::Fill)
                    .style(move |_| theme::frosted_card(p)),
                );
            }
            InstallAction::Downgrade { current } => {
                content = content.push(
                    container(
                        text(self.lang.downgrade_banner(current, APP_VERSION))
                            .size(12)
                            .color(p.danger),
                    )
                    .padding([7, 12])
                    .width(Length::Fill)
                    .style(move |_| theme::warning_card(p)),
                );
            }
            InstallAction::Fresh => {}
        }

        // Expandable Customize Card
        let req_str = format_bytes(required_disk_bytes());
        let free_str = self.free_space_bytes.map(format_bytes);

        let header_btn = button(
            row![
                text(self.lang.customize_label(self.customize_expanded))
                    .size(13)
                    .font(FONT_SEMIBOLD)
                    .color(p.text_primary),
                Space::new().width(Length::Fill),
                if !self.customize_expanded {
                    text(req_str.clone()).size(11.5).color(p.text_muted)
                } else {
                    text("").size(11.5)
                },
            ]
            .align_y(Alignment::Center)
            .width(Length::Fill),
        )
        .padding([4, 2])
        .width(Length::Fill)
        .style(move |_, s| theme::ghost_button(p, s))
        .on_press(Message::ToggleCustomize);

        let mut custom_col = Column::new().spacing(10).push(header_btn);

        if self.customize_expanded {
            let path_row = row![
                text_input("", &self.target_dir_input)
                    .on_input(Message::TargetDirChanged)
                    .padding([9, 12])
                    .size(12.5)
                    .style(move |_, s| theme::path_input_style(p, s))
                    .width(Length::Fill),
                button(text(self.lang.browse_btn()).size(12.5))
                    .padding([9, 14])
                    .style(move |_, s| theme::secondary_button(p, s))
                    .on_press(Message::BrowseFolder),
            ]
            .spacing(8)
            .align_y(Alignment::Center);

            let space_caption = text(self.lang.space_info(&req_str, free_str.as_deref()))
                .size(11.5)
                .color(p.text_muted);

            let grid_row_1 = row![
                container(
                    checkbox(self.create_start_menu)
                        .label(self.lang.opt_start_menu())
                        .on_toggle(Message::ToggleStartMenu)
                        .size(16)
                        .text_size(12.5)
                        .spacing(8)
                        .style(move |_, s| theme::setup_checkbox(p, s)),
                )
                .width(Length::FillPortion(1)),
                container(
                    checkbox(self.create_desktop)
                        .label(self.lang.opt_desktop())
                        .on_toggle(Message::ToggleDesktop)
                        .size(16)
                        .text_size(12.5)
                        .spacing(8)
                        .style(move |_, s| theme::setup_checkbox(p, s)),
                )
                .width(Length::FillPortion(1)),
            ]
            .spacing(12);

            let grid_row_2 = row![
                container(
                    checkbox(self.add_to_path)
                        .label(self.lang.opt_path())
                        .on_toggle(Message::TogglePath)
                        .size(16)
                        .text_size(12.5)
                        .spacing(8)
                        .style(move |_, s| theme::setup_checkbox(p, s)),
                )
                .width(Length::FillPortion(1)),
                container(
                    checkbox(self.register_context_menu)
                        .label(self.lang.opt_context_menu())
                        .on_toggle(Message::ToggleContextMenu)
                        .size(16)
                        .text_size(12.5)
                        .spacing(8)
                        .style(move |_, s| theme::setup_checkbox(p, s)),
                )
                .width(Length::FillPortion(1)),
            ]
            .spacing(12);

            let assoc_row = checkbox(self.register_file_associations)
                .label(self.lang.opt_file_assoc())
                .on_toggle(Message::ToggleFileAssoc)
                .size(16)
                .text_size(12.5)
                .spacing(8)
                .style(move |_, s| theme::setup_checkbox(p, s));

            custom_col = custom_col
                .push(path_row)
                .push(space_caption)
                .push(Space::new().height(2))
                .push(grid_row_1)
                .push(grid_row_2)
                .push(assoc_row);
        } else {
            custom_col = custom_col.push(
                text(self.target_dir_input.clone())
                    .size(11.5)
                    .color(p.text_muted),
            );
        }

        content = content.push(
            container(custom_col)
                .padding([12, 16])
                .width(Length::Fill)
                .style(move |_| theme::frosted_card(p)),
        );

        content = content.push(Space::new().height(Length::Fill));

        // Primary CTA Button
        let cta_label = match &self.action {
            InstallAction::Fresh => self.lang.install_now().to_string(),
            InstallAction::Upgrade { .. } => self.lang.upgrade_now(APP_VERSION),
            InstallAction::Repair { .. } => self.lang.repair_now(APP_VERSION),
            InstallAction::Downgrade { .. } => self.lang.downgrade_now(APP_VERSION),
        };

        let cta_btn = button(
            container(text(cta_label).size(15).font(FONT_BOLD))
                .width(Length::Fill)
                .align_x(Alignment::Center),
        )
        .padding([12, 20])
        .width(Length::Fill)
        .style(move |_, s| theme::primary_cta_button(p, s))
        .on_press(Message::StartInstall);

        content = content.push(cta_btn);

        // Footer license + optional Uninstall link if already installed
        let footer: Element<'_, Message> = if self.existing.is_some() {
            row![
                text(self.lang.license_note()).size(11).color(p.text_muted),
                Space::new().width(Length::Fill),
                button(text(self.lang.uninstall_link()).size(11.5).color(p.danger))
                    .padding([2, 6])
                    .style(move |_, s| theme::ghost_button(p, s))
                    .on_press(Message::GoToUninstall),
            ]
            .align_y(Alignment::Center)
            .width(Length::Fill)
            .into()
        } else {
            container(text(self.lang.license_note()).size(11).color(p.text_muted))
                .width(Length::Fill)
                .align_x(Alignment::Center)
                .into()
        };

        content = content.push(footer);

        container(content)
            .padding(Padding {
                top: 20.0,
                right: 26.0,
                bottom: 20.0,
                left: 26.0,
            })
            .width(Length::Fill)
            .height(Length::Fill)
            .into()
    }

    fn view_running(&self, p: Palette, is_uninstall: bool) -> Element<'_, Message> {
        let pct = (self.progress * 100.0).round().clamp(0.0, 100.0) as u32;

        let icon_badge = stack![
            canvas(SpinnerIconHalo {
                phase: self.anim_phase,
                palette: p,
            })
            .width(48)
            .height(48),
            container(image(self.hero_handle.clone()).width(30).height(30))
                .width(48)
                .height(48)
                .align_x(Alignment::Center)
                .align_y(Alignment::Center),
        ]
        .width(48)
        .height(48);

        let title_str = if is_uninstall {
            self.lang.uninstalling_title().to_string()
        } else {
            self.lang.installing_title(APP_VERSION)
        };

        let header = row![
            icon_badge,
            text(title_str)
                .size(17)
                .font(FONT_BOLD)
                .color(p.text_primary),
            Space::new().width(Length::Fill),
            text(format!("{pct}%"))
                .size(18)
                .font(FONT_BOLD)
                .color(p.accent),
        ]
        .spacing(12)
        .align_y(Alignment::Center)
        .width(Length::Fill);

        let bar = canvas(SequoiaProgressBar {
            progress: self.progress,
            phase: self.anim_phase,
            palette: p,
        })
        .width(Length::Fill)
        .height(10);

        let file_label = if self.current_file.is_empty() {
            String::new()
        } else {
            let sz = (self.current_file_size > 0).then(|| format_bytes(self.current_file_size));
            self.lang.extracting_file(&self.current_file, sz.as_deref())
        };
        let speed_label = if self.speed_bps > 1024.0 {
            format_speed(self.speed_bps)
        } else {
            String::new()
        };

        let detail_row = row![
            text(file_label).size(12).color(p.text_secondary),
            Space::new().width(Length::Fill),
            text(speed_label).size(12).color(p.accent),
        ]
        .width(Length::Fill);

        // Live checklist card
        let zstd_sz = format_bytes(compressed_payload_bytes());
        let labels: Vec<String> = if is_uninstall {
            self.lang.uninstall_step_labels().to_vec()
        } else {
            self.lang.install_step_labels(&zstd_sz).to_vec()
        };

        let mut step_col = Column::new().spacing(12);
        for (idx, label) in labels.iter().enumerate() {
            let item = self.steps.get(idx).cloned().unwrap_or(StepItem {
                state: StepVisualState::Pending,
                right_note: String::new(),
            });
            let text_color = match item.state {
                StepVisualState::Done | StepVisualState::Active => p.text_primary,
                StepVisualState::Pending => p.text_muted,
            };
            let note_color = match item.state {
                StepVisualState::Done => p.success,
                StepVisualState::Active => p.accent,
                StepVisualState::Pending => p.text_muted,
            };

            let step_row = row![
                canvas(StepStatusDot {
                    state: item.state,
                    phase: self.anim_phase,
                    palette: p,
                })
                .width(18)
                .height(18),
                text(label.clone()).size(13).color(text_color),
                Space::new().width(Length::Fill),
                text(item.right_note).size(12).color(note_color),
            ]
            .spacing(11)
            .align_y(Alignment::Center)
            .width(Length::Fill);

            step_col = step_col.push(step_row);
        }

        let steps_card = container(step_col)
            .padding([16, 18])
            .width(Length::Fill)
            .style(move |_| theme::frosted_card(p));

        let footer = container(
            text(self.lang.running_footer())
                .size(11.5)
                .color(p.text_muted),
        )
        .width(Length::Fill)
        .align_x(Alignment::Center);

        container(
            column![
                header,
                bar,
                detail_row,
                Space::new().height(4),
                steps_card,
                Space::new().height(Length::Fill),
                footer,
            ]
            .spacing(11)
            .width(Length::Fill)
            .height(Length::Fill),
        )
        .padding(Padding {
            top: 22.0,
            right: 26.0,
            bottom: 20.0,
            left: 26.0,
        })
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
    }

    #[allow(clippy::too_many_arguments)]
    fn view_finished(
        &self,
        p: Palette,
        is_uninstall: bool,
        target_dir: &std::path::Path,
        created_start_menu: bool,
        created_desktop: bool,
        added_to_path: bool,
        registered_context_menu: bool,
        registered_file_associations: bool,
    ) -> Element<'_, Message> {
        let badge = canvas(SuccessHeroBadge { is_error: false })
            .width(82)
            .height(82);

        let title_str = if is_uninstall {
            self.lang.done_uninstall_title()
        } else {
            self.lang.done_install_title()
        };
        let sub_str = if is_uninstall {
            self.lang.done_uninstall_sub().to_string()
        } else {
            self.lang
                .done_install_sub(APP_VERSION, &target_dir.display().to_string())
        };

        let mut col = Column::new()
            .spacing(12)
            .align_x(Alignment::Center)
            .width(Length::Fill)
            .push(badge)
            .push(
                text(title_str)
                    .size(22)
                    .font(FONT_BOLD)
                    .color(p.text_primary),
            )
            .push(text(sub_str).size(12.5).color(p.text_secondary));

        if !is_uninstall {
            let mut pills = Row::new().spacing(8).align_y(Alignment::Center);
            if created_start_menu && created_desktop {
                pills = pills.push(done_pill(p, self.lang.pill_shortcuts()));
            } else if created_start_menu {
                pills = pills.push(done_pill(p, self.lang.pill_start_only()));
            } else if created_desktop {
                pills = pills.push(done_pill(p, self.lang.pill_desktop_only()));
            }
            if added_to_path {
                pills = pills.push(done_pill(p, self.lang.pill_path()));
            }
            if registered_context_menu {
                pills = pills.push(done_pill(p, self.lang.pill_explorer()));
            }
            if registered_file_associations {
                pills = pills.push(done_pill(p, self.lang.pill_file_assoc()));
            }
            col = col.push(Space::new().height(4)).push(pills);

            let launch_row = container(
                checkbox(self.launch_after_finish)
                    .label(self.lang.launch_now_check())
                    .on_toggle(Message::ToggleLaunchAfter)
                    .size(16)
                    .text_size(13)
                    .spacing(9)
                    .style(move |_, s| theme::setup_checkbox(p, s)),
            )
            .width(Length::Fill)
            .padding([6, 4]);
            col = col.push(launch_row);
        }

        col = col.push(Space::new().height(Length::Fill));

        let action_row: Element<'_, Message> = if is_uninstall {
            row![
                Space::new().width(Length::Fill),
                button(text(self.lang.close_btn()).size(13.5))
                    .padding([10, 28])
                    .style(move |_, s| theme::solid_accent_button(p, s))
                    .on_press(Message::FinishAndExit),
            ]
            .width(Length::Fill)
            .into()
        } else {
            row![
                button(text(self.lang.open_folder_btn()).size(13))
                    .padding([10, 18])
                    .style(move |_, s| theme::secondary_button(p, s))
                    .on_press(Message::OpenInstalledFolder),
                Space::new().width(Length::Fill),
                button(text(self.lang.finish_btn()).size(13.5).font(FONT_BOLD))
                    .padding([10, 28])
                    .style(move |_, s| theme::solid_accent_button(p, s))
                    .on_press(Message::FinishAndExit),
            ]
            .align_y(Alignment::Center)
            .width(Length::Fill)
            .into()
        };

        col = col.push(action_row);

        container(col)
            .padding(Padding {
                top: 22.0,
                right: 28.0,
                bottom: 22.0,
                left: 28.0,
            })
            .width(Length::Fill)
            .height(Length::Fill)
            .into()
    }

    fn view_uninstall_confirm(&self, p: Palette) -> Element<'_, Message> {
        let installed_ver = self
            .existing
            .as_ref()
            .map(|e| e.version.as_str())
            .unwrap_or(APP_VERSION);

        let installed_dir_display = self
            .existing
            .as_ref()
            .map(|e| e.install_dir.display().to_string())
            .unwrap_or_else(|| self.target_dir_input.clone());
        let header = row![
            image(self.hero_handle.clone()).width(50).height(50),
            column![
                text(self.lang.manage_title())
                    .size(19)
                    .font(FONT_BOLD)
                    .color(p.text_primary),
                text(self.lang.manage_sub(installed_ver, &installed_dir_display))
                    .size(12)
                    .color(p.text_secondary),
            ]
            .spacing(4),
        ]
        .spacing(14)
        .align_y(Alignment::Center);

        let summary_card = container(
            column![
                bullet_row(p, self.lang.uninstall_bullet_1()),
                bullet_row(p, self.lang.uninstall_bullet_2()),
                bullet_row(p, self.lang.uninstall_bullet_3()),
            ]
            .spacing(11),
        )
        .padding([16, 18])
        .width(Length::Fill)
        .style(move |_| theme::frosted_card(p));

        let data_card = container(
            column![
                checkbox(self.remove_user_data)
                    .label(self.lang.remove_data_check())
                    .on_toggle(Message::ToggleRemoveUserData)
                    .size(16)
                    .text_size(12.5)
                    .spacing(9)
                    .style(move |_, s| theme::setup_checkbox(p, s)),
                container(
                    text(self.lang.remove_data_hint())
                        .size(11.5)
                        .color(p.text_muted),
                )
                .padding(Padding {
                    top: 0.0,
                    right: 0.0,
                    bottom: 0.0,
                    left: 25.0,
                }),
            ]
            .spacing(5),
        )
        .padding([14, 16])
        .width(Length::Fill)
        .style(move |_| theme::warning_card(p));

        let actions = row![
            button(text(self.lang.repair_btn()).size(13))
                .padding([10, 18])
                .style(move |_, s| theme::secondary_button(p, s))
                .on_press(Message::StartInstall),
            Space::new().width(Length::Fill),
            button(text(self.lang.uninstall_btn()).size(13.5).font(FONT_BOLD))
                .padding([10, 26])
                .style(move |_, s| theme::danger_button(p, s))
                .on_press(Message::StartUninstall),
        ]
        .align_y(Alignment::Center)
        .width(Length::Fill);

        container(
            column![
                header,
                summary_card,
                data_card,
                Space::new().height(Length::Fill),
                actions,
            ]
            .spacing(14)
            .width(Length::Fill)
            .height(Length::Fill),
        )
        .padding(Padding {
            top: 22.0,
            right: 26.0,
            bottom: 22.0,
            left: 26.0,
        })
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
    }

    fn view_error(&self, p: Palette, err_msg: &str) -> Element<'_, Message> {
        let badge = canvas(SuccessHeroBadge { is_error: true })
            .width(72)
            .height(72);

        let err_card = container(
            scrollable(text(err_msg.to_string()).size(12.5).color(p.text_primary))
                .height(Length::Fixed(120.0)),
        )
        .padding([12, 16])
        .width(Length::Fill)
        .style(move |_| theme::warning_card(p));

        let actions = row![
            button(text(self.lang.close_btn()).size(13))
                .padding([10, 20])
                .style(move |_, s| theme::secondary_button(p, s))
                .on_press(Message::CloseWindow),
            Space::new().width(Length::Fill),
            button(text(self.lang.retry_btn()).size(13.5))
                .padding([10, 24])
                .style(move |_, s| theme::solid_accent_button(p, s))
                .on_press(Message::RetryFromError),
        ]
        .width(Length::Fill);

        container(
            column![
                badge,
                text(self.lang.error_title()).size(19).color(p.text_primary),
                err_card,
                Space::new().height(Length::Fill),
                actions,
            ]
            .spacing(12)
            .align_x(Alignment::Center)
            .width(Length::Fill)
            .height(Length::Fill),
        )
        .padding([22, 26])
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
    }
}

fn pill_tag<'a>(p: Palette, label: &'a str) -> Container<'a, Message> {
    container(text(label).size(11).color(p.text_secondary))
        .padding([3, 9])
        .style(move |_| theme::micro_pill(p))
}

fn done_pill<'a>(p: Palette, label: &'a str) -> Container<'a, Message> {
    container(text(label).size(11.5).color(p.success))
        .padding([6, 10])
        .style(move |_| theme::summary_pill(p))
}

fn bullet_row<'a>(p: Palette, label: &'a str) -> Element<'a, Message> {
    row![
        canvas(ChromeIcon {
            glyph: ChromeGlyph::BulletDot,
            color: p.accent,
        })
        .width(12)
        .height(12),
        text(label).size(13).color(p.text_primary),
    ]
    .spacing(10)
    .align_y(Alignment::Center)
    .into()
}

fn resize_window(height: f32) -> Task<Message> {
    window::latest().then(move |maybe_id| match maybe_id {
        Some(id) => window::resize(id, Size::new(WINDOW_WIDTH, height)),
        None => Task::none(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::parse_args_from;

    #[test]
    fn setup_window_layout_bounds_guarantee_headroom_and_initial_height_parity() {
        // Horizontal width must fit 2-column checkbox grid + path input + Browse CTA cleanly
        const { assert!(WINDOW_WIDTH >= 560.0 && WINDOW_WIDTH <= 720.0) };

        // Vertical content budget components:
        // titlebar (42) + outer padding (40) + hero (74) + customize card + CTA (46) + footer (20) + spacings
        const MIN_WELCOME_COLLAPSED: f32 = 42.0 + 40.0 + 74.0 + 78.0 + 46.0 + 20.0 + 56.0; // 356px
        const MIN_WELCOME_EXPANDED: f32 = 42.0 + 40.0 + 74.0 + 242.0 + 46.0 + 20.0 + 70.0; // 534px
        const BANNER_HEIGHT: f32 = 42.0;

        for has_existing in [false, true] {
            let banner = if has_existing { BANNER_HEIGHT } else { 0.0 };

            let h_collapsed = SetupApp::height_for_screen(&Screen::Welcome, false, has_existing);
            let h_expanded = SetupApp::height_for_screen(&Screen::Welcome, true, has_existing);

            assert!(
                h_collapsed >= MIN_WELCOME_COLLAPSED + banner + 24.0,
                "Collapsed Welcome height {h_collapsed} lacks headroom (existing={has_existing})"
            );
            assert!(
                h_expanded >= MIN_WELCOME_EXPANDED + banner + 40.0,
                "Expanded Customize height {h_expanded} lacks headroom (existing={has_existing})"
            );
            assert!(
                h_expanded - h_collapsed >= 200.0,
                "Expanded Customize must grow window by >= 200px (got {})",
                h_expanded - h_collapsed
            );

            // initial_height_for must exactly match height_for_screen on boot (no first-frame clip)
            let default_args = parse_args_from(Vec::<String>::new());
            assert_eq!(
                SetupApp::initial_height_for(&default_args, has_existing),
                h_collapsed
            );

            let exp_args = parse_args_from(["--preview", "expanded"]);
            assert_eq!(
                SetupApp::initial_height_for(&exp_args, has_existing),
                h_expanded
            );

            let uninst_args = parse_args_from(["--uninstall"]);
            assert_eq!(
                SetupApp::initial_height_for(&uninst_args, has_existing),
                SetupApp::height_for_screen(&Screen::UninstallConfirm, false, has_existing)
            );
        }

        // Running, Finished, and Error screens must stay comfortably above minimum content height
        assert!(
            SetupApp::height_for_screen(
                &Screen::Running {
                    is_uninstall: false
                },
                false,
                false
            ) >= 400.0
        );
        assert!(
            SetupApp::height_for_screen(&Screen::Running { is_uninstall: true }, false, false)
                >= 360.0
        );
        assert!(
            SetupApp::height_for_screen(
                &Screen::Finished {
                    is_uninstall: false,
                    target_dir: PathBuf::from("MinPack"),
                    created_start_menu: true,
                    created_desktop: true,
                    added_to_path: true,
                    registered_context_menu: true,
                    registered_file_associations: true,
                    needs_self_cleanup_worker: false,
                },
                false,
                false
            ) >= 420.0
        );
        assert!(
            SetupApp::height_for_screen(
                &Screen::Error {
                    message: "err".into(),
                    was_uninstall: false,
                },
                false,
                false
            ) >= 380.0
        );
    }
}
