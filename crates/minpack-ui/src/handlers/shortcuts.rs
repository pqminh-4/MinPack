//! Context-Aware Keyboard Shortcuts, Window Focus/Resize Tracking, and Smart Drag-and-Drop.

use crate::handlers::archive::spawn_open_archive;
use crate::handlers::navigation::handle_navigation_message;
use crate::message::{DeferredShortcut, Message, PaneSlot};
use crate::state::tabs::looks_like_archive_path;
use crate::state::{ActiveModal, MinPackApp, SEARCH_INPUT_ID, widget_id};
use crate::theme::LayoutMode;
use iced::keyboard::{self, Key};
use iced::widget::operation;
use iced::{Event, Task, mouse, window};
use minpack_core::CreateFormat;
use zeroize::Zeroizing;

pub fn handle_system_event(app: &mut MinPackApp, ev: Event) -> Task<Message> {
    match ev {
        Event::Mouse(mouse::Event::CursorMoved { position }) => {
            app.cursor_pos = position;
            if !app.glass_mode.is_lite() {
                app.cursor_norm = [
                    (position.x / (app.window_size.0.max(1) as f32)).clamp(0.0, 1.0),
                    (position.y / (app.window_size.1.max(1) as f32)).clamp(0.0, 1.0),
                ];
            }
            Task::none()
        }
        Event::Mouse(mouse::Event::CursorLeft) => {
            app.cursor_norm = [-1.0, -1.0];
            Task::none()
        }
        Event::Window(window::Event::Focused) => {
            app.window_focused = true;
            Task::none()
        }
        Event::Window(window::Event::Unfocused) => {
            app.window_focused = false;
            app.is_file_hovered = false;
            Task::none()
        }
        Event::Window(window::Event::Resized(size)) => {
            // Ignore minimized 0x0 resize events on Windows so closing while minimized never corrupts saved size!
            if size.width >= 320.0 && size.height >= 240.0 {
                app.window_size = (size.width.round() as u32, size.height.round() as u32);
            }
            Task::none()
        }
        Event::Window(window::Event::FileHovered(_)) => {
            app.is_file_hovered = true;
            Task::none()
        }
        Event::Window(window::Event::FilesHoveredLeft) => {
            app.is_file_hovered = false;
            Task::none()
        }
        Event::Window(window::Event::FileDropped(path)) => {
            app.is_file_hovered = false;
            // Multi-file drag-in emits one FileDropped per item: accumulate if DropFilesChoice or CreateArchive is already open!
            if let ActiveModal::DropFilesChoice { ref mut paths } = app.modal {
                if !paths.contains(&path) {
                    paths.push(path);
                }
                return Task::none();
            }
            if matches!(app.modal, ActiveModal::CreateArchive) {
                if !app.create_form.inputs.contains(&path) {
                    app.create_form.inputs.push(path);
                }
                return Task::none();
            }
            if path.is_file() && looks_like_archive_path(&path) {
                return spawn_open_archive(path, PaneSlot::Primary, None, None);
            }
            // Regular file or folder dropped!
            if app.active_tab().map(|t| t.is_editable()).unwrap_or(false) {
                app.modal = ActiveModal::DropFilesChoice { paths: vec![path] };
            } else {
                app.create_form.reset_for(CreateFormat::ZipZstd, vec![path]);
                app.modal = ActiveModal::CreateArchive;
            }
            Task::none()
        }

        Event::Keyboard(keyboard::Event::ModifiersChanged(mods)) => {
            app.modifiers = mods;
            Task::none()
        }

        Event::Keyboard(keyboard::Event::KeyPressed { key, modifiers, .. }) => {
            app.modifiers = modifiers;

            // Escape ALWAYS closes active context menu, active modal, or clears search
            if matches!(key, Key::Named(keyboard::key::Named::Escape)) {
                if app.context_menu.is_some() {
                    app.context_menu = None;
                    return Task::none();
                }
                if !matches!(app.modal, ActiveModal::None) {
                    app.unlock_password = Zeroizing::new(String::new());
                    app.unlock_keyfile = None;
                    app.create_form.wipe_secrets();
                    app.modal = ActiveModal::None;
                    return Task::none();
                }
                if !app.search_query.is_empty() {
                    app.search_query.clear();
                    app.invalidate_file_list_cache();
                    app.refresh_file_list_cache();
                }
                return Task::none();
            }

            // ConfirmDelete modal supports Enter to confirm
            if matches!(app.modal, ActiveModal::ConfirmDelete { .. }) {
                if matches!(key, Key::Named(keyboard::key::Named::Enter)) {
                    return app.update(Message::ConfirmDeleteSubmit);
                }
                return Task::none();
            }

            // Command Palette arrow-key navigation + Enter
            if matches!(app.modal, ActiveModal::CommandPalette) {
                match key {
                    Key::Named(keyboard::key::Named::ArrowDown) => {
                        return app.update(Message::PaletteMoveSelection(1));
                    }
                    Key::Named(keyboard::key::Named::ArrowUp) => {
                        return app.update(Message::PaletteMoveSelection(-1));
                    }
                    Key::Named(keyboard::key::Named::Enter) => {
                        let idx = app.palette_selected_idx;
                        return app.update(Message::RunCommandIndex(idx));
                    }
                    _ => {}
                }
                if modifiers.command() && matches!(key.as_ref(), Key::Character("k" | "K")) {
                    return app.update(Message::ToggleCommandPalette);
                }
                return Task::none();
            }

            // When another modal (Create, Unlock, Settings, Rename, ExtractOptions) is open,
            // do not hijack regular typing keys!
            if !matches!(app.modal, ActiveModal::None) {
                return Task::none();
            }

            // Global Ctrl / Cmd shortcuts
            if modifiers.command() {
                match key.as_ref() {
                    Key::Character("k" | "K") => return app.update(Message::ToggleCommandPalette),
                    Key::Character("o" | "O") => {
                        return app.update(Message::PickOpenArchive(PaneSlot::Primary));
                    }
                    Key::Character("n" | "N") => {
                        return app.update(Message::OpenCreateModal(CreateFormat::ZipZstd));
                    }
                    Key::Character("l" | "L") => {
                        return app.update(Message::OpenCreateModal(CreateFormat::MpkVault));
                    }
                    Key::Character("e" | "E") if !app.tabs.is_empty() => {
                        return app.update(Message::PickSmartExtractAll);
                    }
                    Key::Character("u" | "U") if !app.tabs.is_empty() => {
                        return app.update(Message::RewriteUtf8Zip);
                    }
                    Key::Character("f" | "F") => {
                        return operation::focus(widget_id(SEARCH_INPUT_ID));
                    }
                    Key::Character(",") => {
                        return app.update(Message::OpenSettingsModal);
                    }
                    Key::Character("a" | "A") if !app.tabs.is_empty() => {
                        return check_search_focus(DeferredShortcut::SelectAll);
                    }
                    Key::Character("w" | "W") if !app.tabs.is_empty() => {
                        let idx = app.active_tab;
                        return app.update(Message::CloseTab(idx));
                    }
                    Key::Character("t" | "T") if modifiers.shift() => {
                        return app.update(Message::CycleTheme);
                    }
                    Key::Character("t" | "T") if !app.tabs.is_empty() => {
                        return app.update(Message::VerifyIntegrity);
                    }
                    _ => {}
                }
            }

            // Alt+1..4 layout hot-switch
            if modifiers.alt() {
                match key.as_ref() {
                    Key::Character("1") => {
                        return app.update(Message::SelectLayout(LayoutMode::MillerColumns));
                    }
                    Key::Character("2") => {
                        return app.update(Message::SelectLayout(LayoutMode::TreemapList));
                    }
                    Key::Character("3") => {
                        return app.update(Message::SelectLayout(LayoutMode::SwissEditorial));
                    }
                    Key::Character("4") => {
                        return app.update(Message::SelectLayout(LayoutMode::DualPane));
                    }
                    _ => {}
                }
            }

            // Navigation & editing keys: always verify SEARCH_INPUT_ID is NOT focused so typing
            // Delete / Backspace / Arrow keys in the search box NEVER deletes archive entries!
            if !modifiers.command() && !modifiers.alt() && !app.tabs.is_empty() {
                match key {
                    Key::Named(keyboard::key::Named::F2) => {
                        return check_search_focus(DeferredShortcut::OpenRename);
                    }
                    Key::Named(keyboard::key::Named::Delete) => {
                        return check_search_focus(DeferredShortcut::DeleteSelected);
                    }
                    Key::Named(keyboard::key::Named::ArrowDown) => {
                        return check_search_focus(DeferredShortcut::MoveDown);
                    }
                    Key::Named(keyboard::key::Named::ArrowUp) => {
                        return check_search_focus(DeferredShortcut::MoveUp);
                    }
                    Key::Named(keyboard::key::Named::Enter) => {
                        return check_search_focus(DeferredShortcut::EnterDir);
                    }
                    Key::Named(keyboard::key::Named::Backspace) if app.search_query.is_empty() => {
                        return check_search_focus(DeferredShortcut::NavigateParent);
                    }
                    _ => {}
                }
            }
            Task::none()
        }

        _ => Task::none(),
    }
}

fn check_search_focus(action: DeferredShortcut) -> Task<Message> {
    operation::is_focused(widget_id(SEARCH_INPUT_ID))
        .map(move |focused| Message::CheckSearchFocusForShortcut(action, focused))
}

pub fn dispatch_deferred_shortcut(
    app: &mut MinPackApp,
    action: DeferredShortcut,
    is_search_focused: bool,
) -> Task<Message> {
    if is_search_focused || !matches!(app.modal, ActiveModal::None) || app.tabs.is_empty() {
        return Task::none();
    }
    match action {
        DeferredShortcut::SelectAll => app.update(Message::SelectAllEntries),
        DeferredShortcut::OpenRename => app.update(Message::OpenRenameModal),
        DeferredShortcut::DeleteSelected => app.update(Message::EditDeleteSelected),
        DeferredShortcut::MoveDown => move_file_selection(app, 1),
        DeferredShortcut::MoveUp => move_file_selection(app, -1),
        DeferredShortcut::EnterDir => {
            if let Some(sel) = app.active_tab().and_then(|t| t.selection.primary.clone()) {
                let is_dir = app
                    .cached_items()
                    .iter()
                    .find(|n| n.path == sel)
                    .map(|n| n.is_dir)
                    .unwrap_or(false);
                if is_dir {
                    return handle_navigation_message(
                        app,
                        Message::NavigateDir(PaneSlot::Primary, sel),
                    );
                }
            }
            Task::none()
        }
        DeferredShortcut::NavigateParent => {
            handle_navigation_message(app, Message::NavigateParent(PaneSlot::Primary))
        }
    }
}

fn move_file_selection(app: &mut MinPackApp, delta: isize) -> Task<Message> {
    app.refresh_file_list_cache();
    let len = app.cached_items().len();
    if len == 0 {
        return Task::none();
    }
    let cur_idx = app
        .active_tab()
        .and_then(|t| t.selection.primary.as_deref())
        .and_then(|p| app.cached_items().iter().position(|n| n.path == p));
    let next_idx = match cur_idx {
        Some(i) => ((i as isize + delta).clamp(0, (len - 1) as isize)) as usize,
        None => 0,
    };
    let next_path = app.cached_items()[next_idx].path.clone();
    handle_navigation_message(app, Message::SelectEntry(PaneSlot::Primary, next_path))
}
