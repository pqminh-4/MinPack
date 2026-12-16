//! Browsing, Multi-Select (Click / Ctrl+Click / Shift+Click / Ctrl+A), Sorting,
//! Virtual Viewport Tracking, In-RAM Encoding Switch, Local Dual-Pane Navigation,
//! OLE Drag-Out, and Scrollable Keyboard-Navigable Command Palette handlers.

use crate::handlers::preview;
use crate::i18n::{Language, tr};
use crate::message::{Message, PaneSlot};
use crate::platform::win_dragout;
use crate::state::{
    ActiveModal, LocalDirState, MinPackApp, PALETTE_INPUT_ID, PreviewState, SecondaryPane, SortDir,
    widget_id,
};
use crate::views::modals::build_palette_commands;
use iced::Task;
use iced::widget::operation;
use minpack_core::{CancelToken, ExtractOptions, NoopProgress, SmartExtractMode};
use std::path::PathBuf;
use std::sync::Arc;

pub fn handle_navigation_message(app: &mut MinPackApp, msg: Message) -> Task<Message> {
    match msg {
        Message::NavigateDir(slot, dir) => match slot {
            PaneSlot::Primary => {
                if let Some(tab) = app.active_tab_mut() {
                    tab.current_dir = dir;
                    tab.selection.clear();
                }
                app.category_filter = None;
                app.file_list_scroll_y = 0.0;
                app.invalidate_file_list_cache();
                app.refresh_file_list_cache();
                preview::maybe_spawn_filmstrip_thumbnails(app)
            }
            PaneSlot::Secondary => {
                if let Some(sec) = app.secondary.as_archive_mut() {
                    sec.current_dir = dir;
                    sec.selection.clear();
                }
                Task::none()
            }
        },

        Message::NavigateParent(slot) => {
            let cur = match slot {
                PaneSlot::Primary => app.active_tab().map(|t| t.current_dir.clone()),
                PaneSlot::Secondary => app.secondary.as_archive().map(|t| t.current_dir.clone()),
            }
            .unwrap_or_default();
            let parent = match cur.rfind('/') {
                Some(idx) => cur[..idx].to_string(),
                None => String::new(),
            };
            handle_navigation_message(app, Message::NavigateDir(slot, parent))
        }

        Message::SelectMillerRootDir(dir) => {
            if let Some(tab) = app.active_tab_mut() {
                tab.miller_root_dir = Some(dir.clone());
                tab.current_dir = dir;
                tab.selection.clear();
            }
            app.category_filter = None;
            app.invalidate_file_list_cache();
            app.refresh_file_list_cache();
            Task::none()
        }

        Message::SelectMillerSubDir(dir) => {
            if let Some(tab) = app.active_tab_mut() {
                tab.current_dir = dir;
                tab.selection.clear();
            }
            app.category_filter = None;
            app.invalidate_file_list_cache();
            app.refresh_file_list_cache();
            Task::none()
        }

        Message::SelectEntry(slot, path) => {
            match slot {
                PaneSlot::Primary => {
                    app.refresh_file_list_cache();
                    let ordered: Vec<String> =
                        app.cached_items().iter().map(|n| n.path.clone()).collect();
                    let ctrl = app.modifiers.command();
                    let shift = app.modifiers.shift();
                    if let Some(tab) = app.active_tab_mut() {
                        if shift {
                            tab.selection.select_range(&ordered, &path);
                        } else if ctrl {
                            tab.selection.toggle(&path);
                        } else {
                            tab.selection.select_single(&path);
                        }
                    }
                    app.preview_pdf_page = 0;
                    app.preview_pdf_zoom = 1.0;
                    preview::spawn_preview_for_path(app, &path, 0)
                }
                PaneSlot::Secondary => {
                    if let Some(sec) = app.secondary.as_archive_mut() {
                        if app.modifiers.command() {
                            sec.selection.toggle(&path);
                        } else {
                            sec.selection.select_single(&path);
                        }
                    }
                    // Allow instant RAM preview from Secondary pane too!
                    app.preview_pdf_page = 0;
                    app.preview_pdf_zoom = 1.0;
                    preview::spawn_preview_for_secondary(app, &path, 0)
                }
            }
        }

        Message::SelectAllEntries => {
            app.refresh_file_list_cache();
            let ordered: Vec<String> = app.cached_items().iter().map(|n| n.path.clone()).collect();
            if let Some(tab) = app.active_tab_mut() {
                tab.selection.select_all(&ordered);
            }
            Task::none()
        }

        Message::ToggleSortColumn(col) => {
            if app.sort_col == col {
                app.sort_dir = app.sort_dir.flip();
            } else {
                app.sort_col = col;
                app.sort_dir = SortDir::Asc;
            }
            app.invalidate_file_list_cache();
            app.refresh_file_list_cache();
            Task::none()
        }

        Message::FileListScrolled(vp) => {
            app.file_list_scroll_y = vp.absolute_offset().y.max(0.0);
            let vh = vp.bounds().height;
            if vh > 50.0 {
                app.file_list_viewport_h = vh;
            }
            Task::none()
        }

        Message::SetCategoryFilter(cat) => {
            app.category_filter = cat;
            app.file_list_scroll_y = 0.0;
            app.invalidate_file_list_cache();
            app.refresh_file_list_cache();
            Task::none()
        }

        Message::SearchChanged(q) => {
            app.search_query = q;
            app.file_list_scroll_y = 0.0;
            app.invalidate_file_list_cache();
            app.refresh_file_list_cache();
            Task::none()
        }

        Message::TreemapClicked(path) => {
            let is_dir = app
                .active_tab()
                .and_then(|tb| tb.archive.vfs.nodes.iter().find(|n| n.path == path))
                .map(|n| n.is_dir)
                .unwrap_or(false);
            if is_dir {
                handle_navigation_message(app, Message::NavigateDir(PaneSlot::Primary, path))
            } else {
                handle_navigation_message(app, Message::SelectEntry(PaneSlot::Primary, path))
            }
        }

        // Instant In-RAM encoding override (ZERO disk re-read!)
        Message::SetEncoding(choice) => {
            if app.is_busy() {
                app.toast = Some((tr(app.lang).busy_wait_toast.to_string(), true));
                return Task::none();
            }
            let Some(tab) = app.active_tab_mut() else {
                return Task::none();
            };
            if let Some(opened_mut) = Arc::get_mut(&mut tab.archive) {
                opened_mut.set_encoding(choice);
                let applied = opened_mut.encoding_report.applied_encoding.clone();
                tab.current_dir.clear();
                tab.miller_root_dir = None;
                tab.selection.clear();
                app.preview = PreviewState::Empty;
                app.file_list_scroll_y = 0.0;
                app.invalidate_file_list_cache();
                app.refresh_file_list_cache();
                let msg = match app.lang {
                    Language::Vi => format!("Đã chuyển bảng mã trong RAM → {applied} ✓"),
                    Language::En => format!("Switched encoding in RAM → {applied} ✓"),
                };
                app.toast = Some((msg, false));
                preview::maybe_spawn_filmstrip_thumbnails(app)
            } else {
                app.toast = Some((tr(app.lang).busy_wait_toast.to_string(), true));
                Task::none()
            }
        }

        // Local Filesystem Dual-Pane
        Message::PickLocalFolder(slot) => {
            let start = app
                .secondary
                .as_local()
                .map(|l| l.dir.clone())
                .unwrap_or_else(LocalDirState::default_home_dir);
            Task::perform(
                async move {
                    let mut dlg = rfd::AsyncFileDialog::new();
                    if start.exists() {
                        dlg = dlg.set_directory(start);
                    }
                    dlg.pick_folder().await.map(|h| h.path().to_path_buf())
                },
                move |opt| match opt {
                    Some(dir) => Message::NavigateLocalDir(slot, dir),
                    None => Message::DismissToast,
                },
            )
        }

        Message::NavigateLocalDir(slot, dir) => {
            if slot == PaneSlot::Secondary {
                app.secondary = SecondaryPane::Local(LocalDirState::read(dir));
            }
            Task::none()
        }

        Message::NavigateLocalParent(slot) => {
            if slot == PaneSlot::Secondary
                && let Some(parent) = app
                    .secondary
                    .as_local()
                    .and_then(|l| l.dir.parent().map(|p| p.to_path_buf()))
            {
                app.secondary = SecondaryPane::Local(LocalDirState::read(parent));
            }
            Task::none()
        }

        Message::SelectLocalEntry(slot, path) => {
            if slot == PaneSlot::Secondary {
                if path.is_dir()
                    && app.secondary.as_local().and_then(|l| l.selected.as_ref()) == Some(&path)
                {
                    // Second click on selected directory enters it!
                    app.secondary = SecondaryPane::Local(LocalDirState::read(path));
                    return Task::none();
                }
                if let Some(local) = app.secondary.as_local_mut() {
                    local.selected = Some(path);
                }
            }
            Task::none()
        }

        // Native Windows OLE Drag-Out to Explorer / Desktop
        Message::StartDragOutSelected => {
            let Some(tab) = app.active_tab() else {
                return Task::none();
            };
            let selected = tab.selection.selected_paths();
            if selected.is_empty() {
                return Task::none();
            }
            let archive = tab.archive.clone();
            let pw = tab.password.clone();
            let kf = tab.keyfile.clone();
            let threads = app.thread_count;
            let hide_junk = app.hide_junk;

            Task::perform(
                async move {
                    tokio::task::spawn_blocking(move || {
                        let stage_root = std::env::temp_dir().join(format!(
                            "minpack_dragout_{}_{}",
                            std::process::id(),
                            chrono::Utc::now().timestamp_millis()
                        ));
                        std::fs::create_dir_all(&stage_root).map_err(|e| e.to_string())?;
                        let opts = ExtractOptions {
                            mode: SmartExtractMode::Direct,
                            password: pw,
                            keyfile_path: kf,
                            strip_os_junk: hide_junk,
                            threads,
                            ..Default::default()
                        };
                        archive
                            .extract(
                                Some(&selected),
                                &stage_root,
                                &opts,
                                "dragout",
                                &NoopProgress,
                                &CancelToken::new(),
                            )
                            .map_err(|e| e.to_string())?;

                        let staged: Vec<PathBuf> = std::fs::read_dir(&stage_root)
                            .map_err(|e| e.to_string())?
                            .flatten()
                            .map(|e| e.path())
                            .collect();

                        let drag_res = win_dragout::start_ole_file_drag(staged);
                        // Give Explorer a brief moment to finish async copy if accepted, then clean temp stage
                        if matches!(drag_res, Ok(true)) {
                            std::thread::sleep(std::time::Duration::from_millis(800));
                        }
                        let _ = std::fs::remove_dir_all(&stage_root);
                        drag_res
                    })
                    .await
                    .unwrap_or_else(|e| Err(e.to_string()))
                },
                Message::DragOutFinished,
            )
        }

        Message::DragOutFinished(res) => {
            match res {
                Ok(true) => {
                    let msg = match app.lang {
                        Language::Vi => "Đã thả tệp ra Windows Explorer thành công ✓",
                        Language::En => "Dropped files into Windows Explorer ✓",
                    };
                    app.toast = Some((msg.to_string(), false));
                }
                Ok(false) => {}
                Err(e) => {
                    app.toast = Some((e, true));
                }
            }
            Task::none()
        }

        // Scrollable Keyboard-Navigable Command Palette
        Message::ToggleCommandPalette => {
            if matches!(app.modal, ActiveModal::CommandPalette) {
                app.modal = ActiveModal::None;
                Task::none()
            } else {
                app.cmd_query.clear();
                app.palette_selected_idx = 0;
                app.modal = ActiveModal::CommandPalette;
                operation::focus(widget_id(PALETTE_INPUT_ID))
            }
        }
        Message::CommandQueryChanged(q) => {
            app.cmd_query = q;
            app.palette_selected_idx = 0;
            Task::none()
        }
        Message::PaletteMoveSelection(delta) => {
            let count = build_palette_commands(app).len();
            if count > 0 {
                let next =
                    (app.palette_selected_idx as isize + delta).rem_euclid(count as isize) as usize;
                app.palette_selected_idx = next;
            }
            Task::none()
        }
        Message::RunCommandIndex(idx) => {
            let cmds = build_palette_commands(app);
            app.modal = ActiveModal::None;
            if let Some(cmd) = cmds.into_iter().nth(idx) {
                return app.update(cmd.message);
            }
            Task::none()
        }

        _ => Task::none(),
    }
}
