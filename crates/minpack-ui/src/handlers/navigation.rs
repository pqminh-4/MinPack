//! Browsing, Multi-Select (Click / Ctrl+Click / Shift+Click / Ctrl+A), Sorting,
//! Virtual Viewport Tracking, In-RAM Encoding Switch, Local Dual-Pane Navigation,
//! OLE Drag-Out, and Scrollable Keyboard-Navigable Command Palette handlers.

use crate::handlers::preview;
use crate::i18n::{Language, tr};
use crate::message::{Message, PaneSlot};
use crate::platform::win_dragout;
use crate::state::{
    ActiveModal, FILE_LIST_SCROLL_ID, LocalDirState, MinPackApp, PALETTE_INPUT_ID, PreviewState,
    SecondaryPane, SortDir, widget_id,
};
use crate::views::modals::build_palette_commands;
use iced::Task;
use iced::widget::operation;
use minpack_core::{CancelToken, ExtractOptions, NoopProgress, OpenedArchive, SmartExtractMode};
use std::path::PathBuf;
use std::sync::Arc;

fn snap_file_list_top() -> Task<Message> {
    operation::snap_to(
        widget_id(FILE_LIST_SCROLL_ID),
        operation::RelativeOffset::START,
    )
}

fn spawn_read_local_dir(slot: PaneSlot, dir: PathBuf) -> Task<Message> {
    Task::perform(
        async move {
            let fallback_dir = dir.clone();
            let state = tokio::task::spawn_blocking(move || LocalDirState::read(dir))
                .await
                .unwrap_or_else(|e| LocalDirState {
                    dir: fallback_dir,
                    entries: Vec::new(),
                    selected: None,
                    selected_set: Default::default(),
                    anchor: None,
                    error: Some(e.to_string()),
                });
            (slot, state)
        },
        |(slot, state)| Message::LocalDirLoaded { slot, state },
    )
}

pub fn handle_navigation_message(app: &mut MinPackApp, msg: Message) -> Task<Message> {
    match msg {
        Message::NavigateDir(slot, dir) => match slot {
            PaneSlot::Primary => {
                let hide_junk = app.hide_junk;
                if let Some(tab) = app.active_tab_mut() {
                    tab.current_dir = dir;
                    tab.selection.clear();
                    tab.refresh_treemap(hide_junk);
                }
                app.category_filter = None;
                app.file_list_scroll_y = 0.0;
                app.invalidate_file_list_cache();
                app.refresh_file_list_cache();
                Task::batch([
                    snap_file_list_top(),
                    preview::maybe_spawn_filmstrip_thumbnails(app),
                ])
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
            let hide_junk = app.hide_junk;
            if let Some(tab) = app.active_tab_mut() {
                tab.miller_root_dir = Some(dir.clone());
                tab.current_dir = dir;
                tab.selection.clear();
                tab.refresh_treemap(hide_junk);
            }
            app.category_filter = None;
            app.file_list_scroll_y = 0.0;
            app.invalidate_file_list_cache();
            app.refresh_file_list_cache();
            snap_file_list_top()
        }

        Message::SelectMillerSubDir(dir) => {
            let hide_junk = app.hide_junk;
            if let Some(tab) = app.active_tab_mut() {
                tab.current_dir = dir;
                tab.selection.clear();
                tab.refresh_treemap(hide_junk);
            }
            app.category_filter = None;
            app.file_list_scroll_y = 0.0;
            app.invalidate_file_list_cache();
            app.refresh_file_list_cache();
            snap_file_list_top()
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
                    let ctrl = app.modifiers.command();
                    let shift = app.modifiers.shift();
                    let hide_junk = app.hide_junk;
                    if let Some(sec) = app.secondary.as_archive_mut() {
                        if shift {
                            let ordered: Vec<String> = sec
                                .archive
                                .vfs
                                .list_dir(&sec.current_dir, hide_junk)
                                .into_iter()
                                .map(|n| n.path)
                                .collect();
                            sec.selection.select_range(&ordered, &path);
                        } else if ctrl {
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
            app.file_list_scroll_y = 0.0;
            app.invalidate_file_list_cache();
            app.refresh_file_list_cache();
            snap_file_list_top()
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
            snap_file_list_top()
        }

        Message::SearchChanged(q) => {
            app.search_query = q;
            app.file_list_scroll_y = 0.0;
            app.invalidate_file_list_cache();
            app.refresh_file_list_cache();
            snap_file_list_top()
        }

        Message::TreemapClicked(path) => {
            let is_dir = app
                .active_tab()
                .and_then(|tb| tb.archive.vfs.get_by_path(&path))
                .map(|n| n.is_dir)
                .unwrap_or(false);
            if is_dir {
                handle_navigation_message(app, Message::NavigateDir(PaneSlot::Primary, path))
            } else {
                handle_navigation_message(app, Message::SelectEntry(PaneSlot::Primary, path))
            }
        }

        // Instant In-RAM encoding override (falls back to async reopen if an inflight preview holds an Arc clone)
        Message::SetEncoding(choice) => {
            if app.is_busy() {
                app.toast = Some((tr(app.lang).busy_wait_toast.to_string(), true));
                return Task::none();
            }
            let Some(tab_meta) = app.active_tab().map(|t| {
                (
                    t.id,
                    t.path.clone(),
                    t.password.clone(),
                    t.keyfile.clone(),
                    t.is_in_memory,
                )
            }) else {
                return Task::none();
            };
            let (tab_id, tab_path, tab_pw, tab_kf, is_in_memory) = tab_meta;
            app.evict_thumbnails_for_archive(&tab_path);
            app.thumb_inflight.retain(|(p, _)| p != &tab_path);

            let hide_junk = app.hide_junk;
            let in_place = if let Some(tab) = app.active_tab_mut() {
                if let Some(opened_mut) = Arc::get_mut(&mut tab.archive) {
                    opened_mut.set_encoding(choice);
                    let applied = opened_mut.encoding_report.applied_encoding.clone();
                    tab.current_dir.clear();
                    tab.miller_root_dir = None;
                    tab.selection.clear();
                    tab.rebuild_analytics(hide_junk);
                    Some(applied)
                } else {
                    None
                }
            } else {
                None
            };

            if let Some(applied) = in_place {
                app.preview = PreviewState::Empty;
                app.file_list_scroll_y = 0.0;
                app.refresh_dual_diff_cache();
                app.invalidate_file_list_cache();
                app.refresh_file_list_cache();
                let msg = match app.lang {
                    Language::Vi => format!("Đã chuyển bảng mã trong RAM → {applied} ✓"),
                    Language::En => format!("Switched encoding in RAM → {applied} ✓"),
                };
                app.toast = Some((msg, false));
                Task::batch([
                    snap_file_list_top(),
                    preview::maybe_spawn_filmstrip_thumbnails(app),
                ])
            } else if !is_in_memory {
                Task::perform(
                    async move {
                        let res = tokio::task::spawn_blocking(move || {
                            OpenedArchive::open(
                                &tab_path,
                                tab_pw.as_deref().map(|s| s.as_bytes()),
                                tab_kf.as_deref(),
                                choice,
                            )
                            .map(Arc::new)
                            .map_err(|e| e.to_string())
                        })
                        .await
                        .unwrap_or_else(|e| Err(e.to_string()));
                        (tab_id, res)
                    },
                    |(tab_id, result)| Message::EncodingReopened { tab_id, result },
                )
            } else {
                app.toast = Some((tr(app.lang).busy_wait_toast.to_string(), true));
                Task::none()
            }
        }

        Message::EncodingReopened { tab_id, result } => match result {
            Ok(opened) => {
                let applied = opened.encoding_report.applied_encoding.clone();
                let hide_junk = app.hide_junk;
                if let Some(tab) = app.tabs.iter_mut().find(|t| t.id == tab_id) {
                    tab.archive = opened;
                    tab.current_dir.clear();
                    tab.miller_root_dir = None;
                    tab.selection.clear();
                    tab.rebuild_analytics(hide_junk);
                }
                app.preview = PreviewState::Empty;
                app.file_list_scroll_y = 0.0;
                app.refresh_dual_diff_cache();
                app.invalidate_file_list_cache();
                app.refresh_file_list_cache();
                let msg = match app.lang {
                    Language::Vi => format!("Đã chuyển bảng mã → {applied} ✓"),
                    Language::En => format!("Switched encoding → {applied} ✓"),
                };
                app.toast = Some((msg, false));
                Task::batch([
                    snap_file_list_top(),
                    preview::maybe_spawn_filmstrip_thumbnails(app),
                ])
            }
            Err(e) => {
                app.toast = Some((e, true));
                Task::none()
            }
        },

        // Local Filesystem Dual-Pane (100% async directory reads, zero UI freeze)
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
                    None => Message::NoOp,
                },
            )
        }

        Message::NavigateLocalDir(slot, dir) => {
            if slot == PaneSlot::Secondary {
                return spawn_read_local_dir(slot, dir);
            }
            Task::none()
        }

        Message::LocalDirLoaded { slot, state } => {
            if slot == PaneSlot::Secondary {
                app.secondary = SecondaryPane::Local(state);
                app.refresh_dual_diff_cache();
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
                return spawn_read_local_dir(slot, parent);
            }
            Task::none()
        }

        Message::SelectLocalEntry(slot, path) => {
            if slot == PaneSlot::Secondary {
                let ctrl = app.modifiers.command();
                let shift = app.modifiers.shift();
                if !ctrl
                    && !shift
                    && path.is_dir()
                    && app.secondary.as_local().and_then(|l| l.selected.as_ref()) == Some(&path)
                {
                    // Second plain click on selected directory enters it asynchronously!
                    return spawn_read_local_dir(slot, path);
                }
                if let Some(local) = app.secondary.as_local_mut() {
                    if shift {
                        local.select_range(&path);
                    } else if ctrl {
                        local.toggle_select(path);
                    } else {
                        local.select_single(path);
                    }
                }
            }
            Task::none()
        }

        // Native Windows Explorer Clipboard CF_HDROP Copy (reliable Ctrl+V paste in Explorer/Desktop)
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

                        // Keep staged folder alive for Explorer Ctrl+V; cleaned up on next startup (>5 min old).
                        win_dragout::copy_files_to_clipboard_hdrop(staged)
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
                    app.toast = Some((tr(app.lang).copy_explorer_done.to_string(), false));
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
