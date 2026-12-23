//! All Interactive Modals & Floating Overlays (100% Bilingual VI/EN):
//! 1. Scrollable, keyboard-navigable `Ctrl+K` Command Palette (auto-focused)
//! 2. Create Archive / `.mpk` v2 Vault Modal (all 7 formats + Solid + Split + removable inputs)
//! 3. Advanced Extract Options Modal (Smart/Direct/Subfolder, Overwrite/Skip/Rename, Zip-Bomb override)
//! 4. Settings Modal (persisted in `settings.json`)
//! 5. Unlock Archive Modal (auto-focused, supports Open / Preview / Extract / Verify / Modify)
//! 6. Verify Integrity Report Modal (shows all failure entries & AEAD chunk verification counts)
//! 7. Rename Entry Modal
//! 8. Smart Drop Files Choice Modal
//! 9. Ed25519 v2 Auto-Update Modal (`SelectedArtifact`, async apply)

use crate::i18n::{Language, tr};
use crate::message::{Message, PaneSlot};
use crate::state::{
    ActiveModal, MinPackApp, PALETTE_INPUT_ID, PropertiesState, PropertiesTarget, RENAME_INPUT_ID,
    SplitPreset, UNLOCK_INPUT_ID, UpdateState, widget_id,
};
use crate::theme::{
    LayoutMode, ThemePreset, danger_button, format_bytes, format_ratio, format_short_time,
    ghost_button, modal_card_style, primary_button, row_button, search_input_style, seg_button,
    slim_scrollable, surface_style, with_alpha,
};
use crate::views::icons;
use iced::widget::{
    button, checkbox, column, container, image, markdown, mouse_area, opaque, progress_bar, row,
    scrollable, slider, space, text, text_input,
};
use iced::{Alignment, Color, ContentFit, Element, Font, Length};
use minpack_core::{
    Argon2Preset, CreateFormat, OverwritePolicy, SmartExtractMode, VerifyReport,
    evaluate_password_strength, num_threads_default,
};
use minstudio_ui::theme::glass_slider_style;
use minstudio_ui::{BackdropBlurMode, GlassSettings, ThemeMode};

pub fn view_modal_overlay<'a>(app: &'a MinPackApp) -> Option<Element<'a, Message>> {
    let p = app.palette();
    let content: Element<'a, Message> = match &app.modal {
        ActiveModal::None => return None,
        ActiveModal::CommandPalette => view_command_palette(app),
        ActiveModal::CreateArchive => view_create_modal(app),
        ActiveModal::ExtractOptions => view_extract_options_modal(app),
        ActiveModal::Settings => view_settings_modal(app),
        ActiveModal::About => view_about_modal(app),
        ActiveModal::Properties(st) => view_properties_modal(app, st),
        ActiveModal::ImageLightbox {
            entry_name,
            handle,
            original_width,
            original_height,
            mime,
            raw_size,
            zoom,
        } => view_image_lightbox_modal(
            app,
            entry_name,
            handle,
            *original_width,
            *original_height,
            mime,
            *raw_size,
            *zoom,
        ),
        ActiveModal::ConfirmDelete {
            archive_name,
            paths,
            ..
        } => view_confirm_delete_modal(app, archive_name, paths),
        ActiveModal::UnlockArchive { .. } => view_unlock_modal(app),
        ActiveModal::VerifyReport(rep) => view_verify_report_modal(app, rep),
        ActiveModal::RenameEntry { .. } => view_rename_modal(app),
        ActiveModal::DropFilesChoice { paths } => view_drop_choice_modal(app, paths.len()),
        ActiveModal::Update => view_update_modal(app),
    };

    let backdrop = mouse_area(
        container(opaque(content))
            .width(Length::Fill)
            .height(Length::Fill)
            .align_x(Alignment::Center)
            .align_y(Alignment::Center)
            .style(surface_style(
                Color::from_rgba(0.0, 0.0, 0.0, if p.is_dark { 0.56 } else { 0.34 }),
                Color::TRANSPARENT,
                0.0,
            )),
    )
    .on_press(Message::CloseModal);

    Some(backdrop.into())
}

pub struct PaletteCommand {
    pub label: String,
    pub shortcut: &'static str,
    pub message: Message,
}

pub fn build_palette_commands(app: &MinPackApp) -> Vec<PaletteCommand> {
    let t = tr(app.lang);
    let q = app.cmd_query.trim().to_lowercase();
    let has_tab = !app.tabs.is_empty();
    let mut all = vec![PaletteCommand {
        label: format!(
            "{} (.zip / .7z / .rar / .tar.* / .gz / .zst / .iso / .mpk)",
            t.open_archive
        ),
        shortcut: "Ctrl+O",
        message: Message::PickOpenArchive(PaneSlot::Primary),
    }];

    if has_tab {
        all.push(PaletteCommand {
            label: format!("{} (Multi-Core Rust)", t.smart_extract),
            shortcut: "Ctrl+E",
            message: Message::PickSmartExtractAll,
        });
        all.push(PaletteCommand {
            label: t.extract_options.to_string(),
            shortcut: "Extract",
            message: Message::OpenExtractOptionsModal {
                selected_only: false,
            },
        });
        all.push(PaletteCommand {
            label: format!("{} (CP1258 / SJIS → UTF-8 NFC)", t.rewrite_utf8_zip),
            shortcut: "Ctrl+U",
            message: Message::RewriteUtf8Zip,
        });
        all.push(PaletteCommand {
            label: format!("{} (CRC32 / BLAKE3 / AEAD)", t.verify_integrity),
            shortcut: "Ctrl+T",
            message: Message::VerifyIntegrity,
        });
        all.push(PaletteCommand {
            label: format!("{} (BLAKE3 / SHA-256)", t.properties_title),
            shortcut: "Info",
            message: Message::OpenPropertiesForArchive,
        });
    }

    all.extend([
        PaletteCommand {
            label: format!("{} (.mpk v2 Argon2id + AES-256-GCM)", t.lock_vault_now),
            shortcut: "Ctrl+L",
            message: Message::OpenCreateModal(CreateFormat::MpkVault),
        },
        PaletteCommand {
            label: format!(
                "{} (ZIP / 7z / TAR / TAR.ZST / TAR.GZ / TAR.XZ / TAR.BZ2)",
                t.create_archive
            ),
            shortcut: "Ctrl+N",
            message: Message::OpenCreateModal(CreateFormat::ZipZstd),
        },
        PaletteCommand {
            label: t.settings_title.to_string(),
            shortcut: "Ctrl+,",
            message: Message::OpenSettingsModal,
        },
        PaletteCommand {
            label: t.about_title.to_string(),
            shortcut: "About",
            message: Message::OpenAboutModal,
        },
        PaletteCommand {
            label: format!("{} → {}", t.theme_label, app.theme.next().name()),
            shortcut: "Ctrl+Shift+T",
            message: Message::CycleTheme,
        },
        PaletteCommand {
            label: format!("Layout → {}", t.mode_miller),
            shortcut: "Alt+1",
            message: Message::SelectLayout(LayoutMode::MillerColumns),
        },
        PaletteCommand {
            label: format!("Layout → {}", t.mode_treemap),
            shortcut: "Alt+2",
            message: Message::SelectLayout(LayoutMode::TreemapList),
        },
        PaletteCommand {
            label: format!("Layout → {}", t.mode_editorial),
            shortcut: "Alt+3",
            message: Message::SelectLayout(LayoutMode::SwissEditorial),
        },
        PaletteCommand {
            label: format!("Layout → {}", t.mode_dual),
            shortcut: "Alt+4",
            message: Message::SelectLayout(LayoutMode::DualPane),
        },
        PaletteCommand {
            label: t.check_updates_cmd.to_string(),
            shortcut: "Update",
            message: Message::CheckForUpdates(true),
        },
        PaletteCommand {
            label: format!(
                "{}: {}",
                t.hide_os_junk,
                if app.hide_junk {
                    t.on_label
                } else {
                    t.off_label
                }
            ),
            shortcut: "Filter",
            message: Message::ToggleHideJunk,
        },
        PaletteCommand {
            label: format!("{} → {}", t.language_label, app.lang.toggle().label()),
            shortcut: "VI/EN",
            message: Message::ToggleLanguage,
        },
    ]);

    #[cfg(debug_assertions)]
    all.push(PaletteCommand {
        label: t.demo_sample_btn.to_string(),
        shortcut: "Debug",
        message: Message::GenerateDemoArchive,
    });

    if q.is_empty() {
        all
    } else {
        all.into_iter()
            .filter(|c| {
                c.label.to_lowercase().contains(&q) || c.shortcut.to_lowercase().contains(&q)
            })
            .collect()
    }
}

fn view_command_palette<'a>(app: &'a MinPackApp) -> Element<'a, Message> {
    let p = app.palette();
    let t = tr(app.lang);
    let cmds = build_palette_commands(app);
    let sel_idx = app.palette_selected_idx.min(cmds.len().saturating_sub(1));

    let header = row![
        icons::search_icon(15.0, p.accent),
        text_input(t.cmd_palette_placeholder, &app.cmd_query)
            .id(widget_id(PALETTE_INPUT_ID))
            .on_input(Message::CommandQueryChanged)
            .on_submit(Message::RunCommandIndex(sel_idx))
            .padding([8, 10])
            .size(13)
            .style(search_input_style(p, 8.0))
            .width(Length::Fill),
        text(t.cmd_esc_close)
            .size(10.5)
            .font(Font::MONOSPACE)
            .color(p.text_muted),
    ]
    .spacing(10)
    .align_y(Alignment::Center);

    // Scrollable list showing ALL matching commands (no `.take(8)` cutoff!)
    let mut list = column![].spacing(3);
    for (idx, cmd) in cmds.iter().enumerate() {
        let selected = idx == sel_idx;
        list = list.push(
            button(
                row![
                    icons::terminal_icon(13.0, if selected { p.accent } else { p.text_muted }),
                    text(cmd.label.clone()).size(12.5).color(if selected {
                        p.text_primary
                    } else {
                        p.text_secondary
                    }),
                    space::horizontal(),
                    container(
                        text(cmd.shortcut)
                            .size(10)
                            .font(Font::MONOSPACE)
                            .color(p.text_muted),
                    )
                    .padding([2, 7])
                    .style(surface_style(p.input_bg, p.border_subtle, 5.0)),
                ]
                .spacing(10)
                .align_y(Alignment::Center),
            )
            .width(Length::Fill)
            .padding([8, 12])
            .style(row_button(p, selected, false, 9.0))
            .on_press(Message::RunCommandIndex(idx)),
        );
    }

    container(
        column![
            header,
            container(space::horizontal())
                .width(Length::Fill)
                .height(1)
                .style(surface_style(p.border_subtle, Color::TRANSPARENT, 0.0)),
            scrollable(list)
                .height(Length::Fixed(340.0))
                .style(slim_scrollable(p)),
        ]
        .spacing(10),
    )
    .width(Length::Fixed(600.0))
    .padding(14)
    .style(modal_card_style(p))
    .into()
}

fn view_create_modal<'a>(app: &'a MinPackApp) -> Element<'a, Message> {
    let p = app.palette();
    let t = tr(app.lang);
    let form = &app.create_form;

    let formats = [
        (CreateFormat::Zip, "ZIP"),
        (CreateFormat::ZipZstd, "ZIP+Zstd"),
        (CreateFormat::SevenZ, "7z"),
        (CreateFormat::Tar, "tar"),
        (CreateFormat::TarZst, "tar.zst"),
        (CreateFormat::TarGz, "tar.gz"),
        (CreateFormat::TarXz, "tar.xz"),
        (CreateFormat::TarBz2, "tar.bz2"),
        (CreateFormat::MpkVault, "Vault .mpk"),
    ];

    let mut fmt_row = row![].spacing(5);
    for (fmt, lbl) in formats {
        fmt_row = fmt_row.push(
            button(text(lbl).size(11))
                .padding([5, 9])
                .style(seg_button(p, form.format == fmt, 7.0))
                .on_press(Message::CreateFormatChanged(fmt)),
        );
    }

    let is_vault = form.format == CreateFormat::MpkVault;
    let is_7z = form.format == CreateFormat::SevenZ;
    let supports_pw = matches!(
        form.format,
        CreateFormat::MpkVault | CreateFormat::SevenZ | CreateFormat::Zip | CreateFormat::ZipZstd
    );

    let mut body = column![
        row![
            icons::lock_icon(18.0, if is_vault { p.warning } else { p.accent }),
            text(t.create_modal_title)
                .size(15)
                .font(Font {
                    weight: iced::font::Weight::Bold,
                    ..Font::DEFAULT
                })
                .color(p.text_primary),
            space::horizontal(),
            button(text("✕").size(12))
                .padding([4, 9])
                .style(ghost_button(p, 7.0))
                .on_press(Message::CloseModal),
        ]
        .spacing(9)
        .align_y(Alignment::Center),
        row![
            button(
                row![
                    icons::plus_icon(13.0, p.text_primary),
                    text(t.select_files_btn).size(11.5)
                ]
                .spacing(6)
                .align_y(Alignment::Center)
            )
            .padding([7, 11])
            .style(ghost_button(p, 8.0))
            .on_press(Message::CreateAddFiles),
            button(
                row![
                    icons::folder_icon(13.0, p.accent),
                    text(t.select_folder_btn).size(11.5)
                ]
                .spacing(6)
                .align_y(Alignment::Center)
            )
            .padding([7, 11])
            .style(ghost_button(p, 8.0))
            .on_press(Message::CreateAddFolder),
            space::horizontal(),
            text(if form.inputs.is_empty() {
                t.no_files_selected.to_string()
            } else {
                format!("{} {}", form.inputs.len(), t.selected_sources_unit)
            })
            .size(11.5)
            .color(if form.inputs.is_empty() {
                p.text_muted
            } else {
                p.success
            }),
            if !form.inputs.is_empty() {
                Element::from(
                    button(text(t.clear_all).size(10.5))
                        .padding([4, 8])
                        .style(ghost_button(p, 6.0))
                        .on_press(Message::CreateClearInputs),
                )
            } else {
                Element::from(space::horizontal().width(0))
            },
        ]
        .spacing(8)
        .align_y(Alignment::Center),
    ]
    .spacing(10);

    // Removable list of selected input paths
    if !form.inputs.is_empty() {
        let mut inp_list = column![].spacing(3);
        for (i, pth) in form.inputs.iter().enumerate() {
            let name = pth
                .file_name()
                .map(|s| s.to_string_lossy().to_string())
                .unwrap_or_else(|| pth.display().to_string());
            inp_list = inp_list.push(
                row![
                    text(name)
                        .size(11)
                        .font(Font::MONOSPACE)
                        .color(p.text_secondary),
                    space::horizontal(),
                    button(text("×").size(11).color(p.danger))
                        .padding([1, 6])
                        .style(ghost_button(p, 5.0))
                        .on_press(Message::CreateRemoveInput(i)),
                ]
                .align_y(Alignment::Center),
            );
        }
        body = body.push(
            container(
                scrollable(inp_list)
                    .height(Length::Fixed(64.0))
                    .style(slim_scrollable(p)),
            )
            .padding([5, 8])
            .width(Length::Fill)
            .style(surface_style(p.input_bg, p.border_subtle, 8.0)),
        );
    }

    // Split volume selector
    let mut split_row = row![
        text(t.split_volume_label).size(11.5).color(p.text_muted),
        space::horizontal(),
    ]
    .spacing(5)
    .align_y(Alignment::Center);
    for sp in SplitPreset::ALL {
        split_row = split_row.push(
            button(text(sp.label(t.split_none)).size(10.5))
                .padding([4, 8])
                .style(seg_button(p, form.split == sp, 7.0))
                .on_press(Message::CreateSplitChanged(sp)),
        );
    }

    body = body
        .push(text(t.output_format).size(11.5).color(p.text_muted))
        .push(fmt_row)
        .push(
            row![
                text(
                    if form.level == 0
                        && matches!(form.format, CreateFormat::Zip | CreateFormat::ZipZstd)
                    {
                        format!("{}: 0 (Store)", t.compression_level)
                    } else {
                        format!("{}: {}", t.compression_level, form.level)
                    }
                )
                .size(11.5)
                .color(p.text_secondary),
                slider(
                    if matches!(form.format, CreateFormat::Zip | CreateFormat::ZipZstd) {
                        0..=9
                    } else {
                        1..=9
                    },
                    form.level,
                    Message::CreateLevelChanged
                )
                .width(Length::Fill),
            ]
            .spacing(12)
            .align_y(Alignment::Center),
        )
        .push(split_row);

    if is_7z {
        body = body.push(
            checkbox(form.solid)
                .label(t.solid_archive_label)
                .text_size(11.5)
                .on_toggle(Message::CreateToggleSolid),
        );
    }

    if supports_pw {
        let strength = evaluate_password_strength(form.password.as_str());
        let (st_label, st_col) = match strength.score {
            0..=1 => (
                format!("{} ({:.0} bits)", t.pw_strength_weak, strength.entropy_bits),
                p.danger,
            ),
            2 => (
                format!(
                    "{} ({:.0} bits)",
                    t.pw_strength_medium, strength.entropy_bits
                ),
                p.warning,
            ),
            3 => (
                format!(
                    "{} ({:.0} bits)",
                    t.pw_strength_strong, strength.entropy_bits
                ),
                p.accent,
            ),
            _ => (
                format!(
                    "{} ({:.0} bits)",
                    t.pw_strength_very_strong, strength.entropy_bits
                ),
                p.success,
            ),
        };
        body = body.push(
            column![
                row![
                    text(if is_vault {
                        t.pw_vault_required
                    } else {
                        t.pw_optional_aes
                    })
                    .size(11.5)
                    .color(p.text_secondary),
                    space::horizontal(),
                    text(if form.password.is_empty() {
                        String::new()
                    } else {
                        st_label
                    })
                    .size(11)
                    .color(st_col),
                ],
                text_input(t.password_placeholder, form.password.as_str())
                    .secure(true)
                    .on_input(Message::CreatePasswordChanged)
                    .padding([8, 12])
                    .size(12.5)
                    .style(search_input_style(p, 8.0)),
            ]
            .spacing(5),
        );
    }

    if is_vault {
        let presets = [
            (Argon2Preset::Fast, "Fast (16 MiB)"),
            (Argon2Preset::Balanced, "Balanced (64 MiB)"),
            (Argon2Preset::Paranoid, "Paranoid (256 MiB)"),
        ];
        let mut prow = row![].spacing(6);
        for (pr, lbl) in presets {
            prow = prow.push(
                button(text(lbl).size(11))
                    .padding([5, 10])
                    .style(seg_button(p, form.argon_preset == pr, 8.0))
                    .on_press(Message::CreateArgonPresetChanged(pr)),
            );
        }
        body = body
            .push(text(t.vault_argon2_preset).size(11.5).color(p.text_muted))
            .push(prow)
            .push(
                row![
                    button(text(t.keyfile_optional).size(11))
                        .padding([5, 10])
                        .style(ghost_button(p, 8.0))
                        .on_press(Message::CreatePickKeyfile),
                    text(
                        form.keyfile_path
                            .as_ref()
                            .and_then(|kp| kp.file_name())
                            .map(|n| n.to_string_lossy().to_string())
                            .unwrap_or_else(|| "—".to_string())
                    )
                    .size(11)
                    .font(Font::MONOSPACE)
                    .color(p.warning),
                    if form.keyfile_path.is_some() {
                        Element::from(
                            button(text("×").size(11))
                                .padding([2, 6])
                                .style(ghost_button(p, 6.0))
                                .on_press(Message::CreateClearKeyfile),
                        )
                    } else {
                        Element::from(space::horizontal().width(0))
                    },
                ]
                .spacing(8)
                .align_y(Alignment::Center),
            );
    }

    let can_submit = !form.inputs.is_empty()
        && (!is_vault || !form.password.is_empty() || form.keyfile_path.is_some());
    body = body.push(
        row![
            space::horizontal(),
            button(text(t.cancel_btn).size(12))
                .padding([8, 16])
                .style(ghost_button(p, 9.0))
                .on_press(Message::CloseModal),
            button(
                text(if is_vault {
                    t.lock_vault_now
                } else {
                    t.create_archive
                })
                .size(12)
                .font(Font {
                    weight: iced::font::Weight::Bold,
                    ..Font::DEFAULT
                })
            )
            .padding([8, 18])
            .style(primary_button(p, 9.0))
            .on_press_maybe(can_submit.then_some(Message::CreateSubmit)),
        ]
        .spacing(10),
    );

    container(body)
        .width(Length::Fixed(610.0))
        .padding(18)
        .style(modal_card_style(p))
        .into()
}

fn view_extract_options_modal<'a>(app: &'a MinPackApp) -> Element<'a, Message> {
    let p = app.palette();
    let t = tr(app.lang);
    let f = &app.extract_form;

    let modes = [
        (SmartExtractMode::Smart, t.extract_mode_smart),
        (SmartExtractMode::Direct, t.extract_mode_direct),
        (SmartExtractMode::IntoSubfolder, t.extract_mode_subfolder),
    ];
    let mut mode_row = row![].spacing(6);
    for (m, lbl) in modes {
        mode_row = mode_row.push(
            button(text(lbl).size(11.5))
                .padding([6, 10])
                .style(seg_button(p, f.mode == m, 8.0))
                .on_press(Message::ExtractModalModeChanged(m)),
        );
    }

    let overwrites = [
        (OverwritePolicy::Overwrite, t.overwrite_replace),
        (OverwritePolicy::Skip, t.overwrite_skip),
        (OverwritePolicy::Rename, t.overwrite_rename),
    ];
    let mut ow_row = row![].spacing(6);
    for (ow, lbl) in overwrites {
        ow_row = ow_row.push(
            button(text(lbl).size(11.5))
                .padding([6, 10])
                .style(seg_button(p, f.overwrite == ow, 8.0))
                .on_press(Message::ExtractModalOverwriteChanged(ow)),
        );
    }

    let can_start = !f.dest_dir.as_os_str().is_empty();
    let body = column![
        row![
            icons::extract_icon(18.0, p.accent),
            text(t.extract_modal_title)
                .size(15)
                .font(Font {
                    weight: iced::font::Weight::Bold,
                    ..Font::DEFAULT
                })
                .color(p.text_primary),
            space::horizontal(),
            button(text("✕").size(12))
                .padding([4, 9])
                .style(ghost_button(p, 7.0))
                .on_press(Message::CloseModal),
        ]
        .spacing(8)
        .align_y(Alignment::Center),
        text(t.destination_folder).size(11.5).color(p.text_muted),
        row![
            container(
                text(f.dest_dir.display().to_string())
                    .size(11.5)
                    .font(Font::MONOSPACE)
                    .color(p.text_primary),
            )
            .padding([7, 10])
            .width(Length::Fill)
            .style(surface_style(p.input_bg, p.border, 8.0)),
            button(text(t.choose_folder_btn).size(11.5))
                .padding([7, 12])
                .style(ghost_button(p, 8.0))
                .on_press(Message::ExtractModalPickDest),
        ]
        .spacing(8)
        .align_y(Alignment::Center),
        text(t.extract_mode_label).size(11.5).color(p.text_muted),
        mode_row,
        text(t.overwrite_policy_label)
            .size(11.5)
            .color(p.text_muted),
        ow_row,
        checkbox(f.strip_os_junk)
            .label(t.strip_os_junk_opt)
            .text_size(11.5)
            .on_toggle(Message::ExtractModalToggleJunk),
        checkbox(f.restore_mtime)
            .label(t.restore_mtime_opt)
            .text_size(11.5)
            .on_toggle(Message::ExtractModalToggleMtime),
        checkbox(f.flat_extract)
            .label(t.flat_extract_opt)
            .text_size(11.5)
            .on_toggle(Message::ExtractModalToggleFlat),
        checkbox(f.allow_high_ratio)
            .label(t.allow_high_ratio_opt)
            .text_size(11.5)
            .on_toggle(Message::ExtractModalToggleHighRatio),
        row![
            text(format!("{}: {}", t.threads_label, f.threads))
                .size(11.5)
                .color(p.text_secondary),
            slider(
                1..=(num_threads_default().clamp(1, 64).max(32) as u32),
                f.threads as u32,
                |v| Message::ExtractModalThreadsChanged(v as usize)
            )
            .width(Length::Fill),
        ]
        .spacing(12)
        .align_y(Alignment::Center),
        row![
            space::horizontal(),
            button(text(t.cancel_btn).size(12))
                .padding([8, 16])
                .style(ghost_button(p, 9.0))
                .on_press(Message::CloseModal),
            button(text(t.start_extract_btn).size(12))
                .padding([8, 18])
                .style(primary_button(p, 9.0))
                .on_press_maybe(can_start.then_some(Message::ExtractModalSubmit)),
        ]
        .spacing(10),
    ]
    .spacing(10);

    container(body)
        .width(Length::Fixed(560.0))
        .padding(18)
        .style(modal_card_style(p))
        .into()
}

fn view_settings_modal<'a>(app: &'a MinPackApp) -> Element<'a, Message> {
    let p = app.palette();
    let st = app.studio_theme();
    let t = tr(app.lang);
    let is_vi = app.lang == Language::Vi;

    // 5 VisionOS ThemeModes
    let mut glass_modes_row = row![].spacing(6);
    for m in ThemeMode::ALL {
        let lbl = match m {
            ThemeMode::VisionGlass => "Vision",
            ThemeMode::VisionGlassLight => "Mist",
            ThemeMode::ObsidianAurora => "Obsidian",
            ThemeMode::LuminousPearl => "Pearl",
            ThemeMode::OpticalLite => "Lite",
        };
        glass_modes_row = glass_modes_row.push(
            button(text(lbl).size(11))
                .padding([6, 10])
                .style(seg_button(p, app.glass_mode == m, 8.0))
                .on_press(Message::SetGlassMode(m)),
        );
    }

    // 3 Glass Clarity Presets & Win11 Blur Mode
    let clear_p = GlassSettings::clear();
    let bal_p = GlassSettings::balanced().with_menu_expanded_frost(0.92);
    let frost_p = GlassSettings::frosted();
    let frost_pct = (app.glass.backdrop_frost * 100.0).round() as u32;
    let menu_pct = (app.glass.menu_expanded_frost * 100.0).round() as u32;

    let glass_presets_row = row![
        button(text(if is_vi { "Siêu trong" } else { "Ultra Clear" }).size(11))
            .padding([5, 10])
            .style(seg_button(
                p,
                (app.glass.backdrop_frost - clear_p.backdrop_frost).abs() < 0.03
                    && app.glass.blur_mode == clear_p.blur_mode,
                8.0,
            ))
            .on_press(Message::SetGlassPreset(clear_p)),
        button(text(if is_vi { "Cân bằng" } else { "Balanced" }).size(11))
            .padding([5, 10])
            .style(seg_button(
                p,
                (app.glass.backdrop_frost - bal_p.backdrop_frost).abs() < 0.03
                    && app.glass.blur_mode == bal_p.blur_mode,
                8.0,
            ))
            .on_press(Message::SetGlassPreset(bal_p)),
        button(text(if is_vi { "Mờ sâu" } else { "Deep Frost" }).size(11))
            .padding([5, 10])
            .style(seg_button(
                p,
                (app.glass.backdrop_frost - frost_p.backdrop_frost).abs() < 0.03
                    && app.glass.blur_mode == frost_p.blur_mode,
                8.0,
            ))
            .on_press(Message::SetGlassPreset(frost_p)),
        space::horizontal(),
        button(text("Win11 Acrylic").size(10.5))
            .padding([5, 9])
            .style(seg_button(
                p,
                app.glass.blur_mode == BackdropBlurMode::Win11Acrylic,
                8.0,
            ))
            .on_press(Message::SetBlurMode(BackdropBlurMode::Win11Acrylic)),
        button(text("0-Blur Clear").size(10.5))
            .padding([5, 9])
            .style(seg_button(
                p,
                app.glass.blur_mode == BackdropBlurMode::ClearGlass,
                8.0,
            ))
            .on_press(Message::SetBlurMode(BackdropBlurMode::ClearGlass)),
    ]
    .spacing(6)
    .align_y(Alignment::Center);

    let glass_section = container(
        column![
            row![
                text(if is_vi {
                    "Chế độ Giao diện VisionOS & Hiệu ứng Kính"
                } else {
                    "VisionOS Theme Mode & Glass Effects"
                })
                .size(12)
                .font(Font {
                    weight: iced::font::Weight::Bold,
                    ..Font::DEFAULT
                })
                .color(p.text_primary),
                space::horizontal(),
                text(format!(
                    "{} • {}",
                    if is_vi {
                        app.layout_preset.label_vi()
                    } else {
                        app.layout_preset.label_en()
                    },
                    if is_vi {
                        app.backdrop_status.label_vi()
                    } else {
                        app.backdrop_status.label_en()
                    }
                ))
                .size(10.5)
                .font(Font::MONOSPACE)
                .color(p.accent),
            ]
            .align_y(Alignment::Center),
            glass_modes_row,
            glass_presets_row,
            row![
                text(if is_vi {
                    "Độ mờ nền xuyên thấu"
                } else {
                    "Backdrop Frost"
                })
                .size(11)
                .color(p.text_secondary),
                space::horizontal(),
                text(format!("{frost_pct}%"))
                    .size(11)
                    .font(Font::MONOSPACE)
                    .color(p.accent),
            ],
            slider(
                0.0_f32..=1.0_f32,
                app.glass.backdrop_frost,
                Message::SetBackdropFrost
            )
            .step(0.01_f32)
            .style(glass_slider_style(st)),
            row![
                text(if is_vi {
                    "Độ mờ đục Dock & Inspector mở rộng"
                } else {
                    "Expanded Dock & Inspector Frost"
                })
                .size(11)
                .color(p.text_secondary),
                space::horizontal(),
                text(format!("{menu_pct}%"))
                    .size(11)
                    .font(Font::MONOSPACE)
                    .color(p.accent),
            ],
            slider(
                0.65_f32..=0.98_f32,
                app.glass.menu_expanded_frost,
                Message::SetMenuExpandedFrost,
            )
            .step(0.01_f32)
            .style(glass_slider_style(st)),
        ]
        .spacing(7),
    )
    .width(Length::Fill)
    .padding(12)
    .style(surface_style(p.input_bg, p.border, 12.0));

    let mut themes = row![].spacing(6);
    for th in ThemePreset::ALL {
        themes = themes.push(
            button(text(th.name()).size(11))
                .padding([6, 10])
                .style(seg_button(p, app.theme == th, 8.0))
                .on_press(Message::SelectTheme(th)),
        );
    }

    let layouts = [
        (LayoutMode::MillerColumns, t.mode_miller),
        (LayoutMode::TreemapList, t.mode_treemap),
        (LayoutMode::SwissEditorial, t.mode_editorial),
        (LayoutMode::DualPane, t.mode_dual),
    ];
    let mut layout_row = row![].spacing(6);
    for (l, lbl) in layouts {
        layout_row = layout_row.push(
            button(text(lbl).size(11))
                .padding([6, 10])
                .style(seg_button(p, app.layout == l, 8.0))
                .on_press(Message::SelectLayout(l)),
        );
    }

    let modes = [
        (SmartExtractMode::Smart, t.extract_mode_smart),
        (SmartExtractMode::Direct, t.extract_mode_direct),
        (SmartExtractMode::IntoSubfolder, t.extract_mode_subfolder),
    ];
    let mut em_row = row![].spacing(6);
    for (m, lbl) in modes {
        em_row = em_row.push(
            button(text(lbl).size(11))
                .padding([5, 9])
                .style(seg_button(p, app.extract_form.mode == m, 8.0))
                .on_press(Message::SettingsExtractModeChanged(m)),
        );
    }

    let overwrites = [
        (OverwritePolicy::Overwrite, t.overwrite_replace),
        (OverwritePolicy::Skip, t.overwrite_skip),
        (OverwritePolicy::Rename, t.overwrite_rename),
    ];
    let mut ow_row = row![].spacing(6);
    for (ow, lbl) in overwrites {
        ow_row = ow_row.push(
            button(text(lbl).size(11))
                .padding([5, 9])
                .style(seg_button(p, app.extract_form.overwrite == ow, 8.0))
                .on_press(Message::SettingsOverwriteChanged(ow)),
        );
    }

    let max_threads = num_threads_default().clamp(1, 64).max(32) as u32;
    let scrollable_content = column![
        text(t.theme_label).size(11.5).color(p.text_muted),
        themes,
        glass_section,
        text(t.layout_label).size(11.5).color(p.text_muted),
        layout_row,
        row![
            text(t.language_label).size(11.5).color(p.text_muted),
            space::horizontal(),
            button(text(app.lang.label()).size(11.5))
                .padding([5, 12])
                .style(ghost_button(p, 8.0))
                .on_press(Message::ToggleLanguage),
        ]
        .align_y(Alignment::Center),
        text(t.extract_mode_label).size(11.5).color(p.text_muted),
        em_row,
        text(t.overwrite_policy_label)
            .size(11.5)
            .color(p.text_muted),
        ow_row,
        checkbox(app.hide_junk)
            .label(t.hide_os_junk)
            .text_size(11.5)
            .on_toggle(|_| Message::ToggleHideJunk),
        checkbox(app.settings.auto_check_updates)
            .label(t.update_auto_check)
            .text_size(11.5)
            .on_toggle(|_| Message::ToggleAutoCheckUpdates),
        row![
            text(format!("{}: {}", t.threads_label, app.thread_count))
                .size(11.5)
                .color(p.text_secondary),
            slider(1..=max_threads, app.thread_count as u32, |v| {
                Message::SettingsThreadsChanged(v as usize)
            })
            .width(Length::Fill),
        ]
        .spacing(12)
        .align_y(Alignment::Center),
    ]
    .spacing(10);

    let max_body_h = ((app.window_size.1 as f32) - 210.0).clamp(280.0, 540.0);
    let body = column![
        row![
            icons::settings_icon(18.0, p.accent),
            text(t.settings_title)
                .size(15)
                .font(Font {
                    weight: iced::font::Weight::Bold,
                    ..Font::DEFAULT
                })
                .color(p.text_primary),
            space::horizontal(),
            button(text("✕").size(12))
                .padding([4, 9])
                .style(ghost_button(p, 7.0))
                .on_press(Message::CloseModal),
        ]
        .spacing(8)
        .align_y(Alignment::Center),
        scrollable(scrollable_content)
            .height(Length::Fixed(max_body_h))
            .style(slim_scrollable(p)),
        row![
            button(text(t.check_updates_cmd).size(11))
                .padding([6, 11])
                .style(ghost_button(p, 8.0))
                .on_press(Message::CheckForUpdates(true)),
            button(text(t.clear_recent_btn).size(11))
                .padding([6, 11])
                .style(ghost_button(p, 8.0))
                .on_press(Message::ClearRecentArchives),
            button(text(t.about_btn).size(11))
                .padding([6, 11])
                .style(ghost_button(p, 8.0))
                .on_press(Message::OpenAboutModal),
            space::horizontal(),
            button(text(t.close_btn).size(12))
                .padding([7, 16])
                .style(primary_button(p, 8.0))
                .on_press(Message::CloseModal),
        ]
        .spacing(8)
        .align_y(Alignment::Center),
    ]
    .spacing(10);

    container(body)
        .width(Length::Fixed(590.0))
        .padding(18)
        .style(modal_card_style(p))
        .into()
}

fn view_unlock_modal<'a>(app: &'a MinPackApp) -> Element<'a, Message> {
    let p = app.palette();
    let t = tr(app.lang);
    let (file_name, err_msg) = match &app.modal {
        ActiveModal::UnlockArchive { title, error, .. } => (title.clone(), error.clone()),
        _ => (String::new(), None),
    };

    let mut body = column![
        row![
            icons::lock_icon(18.0, p.warning),
            text(t.password_required_title)
                .size(14.5)
                .font(Font {
                    weight: iced::font::Weight::Bold,
                    ..Font::DEFAULT
                })
                .color(p.text_primary),
            space::horizontal(),
            button(text("✕").size(12))
                .padding([4, 9])
                .style(ghost_button(p, 7.0))
                .on_press(Message::CloseModal),
        ]
        .spacing(8)
        .align_y(Alignment::Center),
        text(file_name)
            .size(12)
            .font(Font::MONOSPACE)
            .color(p.accent),
        text_input(t.password_placeholder, app.unlock_password.as_str())
            .id(widget_id(UNLOCK_INPUT_ID))
            .secure(true)
            .on_input(Message::UnlockPasswordChanged)
            .on_submit(Message::UnlockSubmit)
            .padding([9, 12])
            .size(13)
            .style(search_input_style(p, 9.0)),
        row![
            button(text(t.keyfile_optional).size(11.5))
                .padding([6, 10])
                .style(ghost_button(p, 8.0))
                .on_press(Message::UnlockPickKeyfile),
            text(
                app.unlock_keyfile
                    .as_ref()
                    .and_then(|kp| kp.file_name())
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_else(|| "—".to_string())
            )
            .size(11)
            .font(Font::MONOSPACE)
            .color(p.warning),
            if app.unlock_keyfile.is_some() {
                Element::from(
                    button(text("×").size(11))
                        .padding([2, 6])
                        .style(ghost_button(p, 6.0))
                        .on_press(Message::UnlockClearKeyfile),
                )
            } else {
                Element::from(space::horizontal().width(0))
            },
        ]
        .spacing(8)
        .align_y(Alignment::Center),
    ]
    .spacing(11);

    if let Some(err) = err_msg {
        body = body.push(text(err).size(11.5).color(p.danger));
    }

    body = body.push(
        row![
            space::horizontal(),
            button(text(t.cancel_btn).size(12))
                .padding([8, 16])
                .style(ghost_button(p, 9.0))
                .on_press(Message::CloseModal),
            button(text(t.unlock_btn).size(12).font(Font {
                weight: iced::font::Weight::Bold,
                ..Font::DEFAULT
            }))
            .padding([8, 18])
            .style(primary_button(p, 9.0))
            .on_press(Message::UnlockSubmit),
        ]
        .spacing(10),
    );

    container(body)
        .width(Length::Fixed(460.0))
        .padding(18)
        .style(modal_card_style(p))
        .into()
}

fn view_verify_report_modal<'a>(
    app: &'a MinPackApp,
    rep: &'a VerifyReport,
) -> Element<'a, Message> {
    let p = app.palette();
    let t = tr(app.lang);

    let badge_col = if rep.ok { p.success } else { p.danger };
    let badge_txt = if rep.ok {
        t.verify_passed_badge
    } else {
        t.verify_failed_badge
    };

    let mut summary = format!(
        "{} {} • {} • {} ms",
        rep.files_checked,
        t.files_unit,
        format_bytes(rep.bytes_checked),
        rep.elapsed_ms
    );
    if rep.chunks_total > 0 {
        summary.push_str(&format!(
            " • AEAD {}/{}",
            rep.chunks_verified, rep.chunks_total
        ));
    }

    let mut body = column![
        row![
            icons::shield_icon(18.0, badge_col),
            text(t.verify_modal_title)
                .size(15)
                .font(Font {
                    weight: iced::font::Weight::Bold,
                    ..Font::DEFAULT
                })
                .color(p.text_primary),
            space::horizontal(),
            container(text(badge_txt).size(10.5).color(badge_col))
                .padding([3, 9])
                .style(surface_style(
                    if rep.ok {
                        p.success_soft
                    } else {
                        p.danger_soft
                    },
                    with_alpha(badge_col, 0.45),
                    999.0
                )),
        ]
        .spacing(8)
        .align_y(Alignment::Center),
        text(summary)
            .size(11.5)
            .font(Font::MONOSPACE)
            .color(p.text_secondary),
    ]
    .spacing(10);

    if !rep.failures.is_empty() {
        let mut fail_col = column![].spacing(4);
        for f in &rep.failures {
            fail_col = fail_col.push(
                text(format!("• {f}"))
                    .size(11)
                    .font(Font::MONOSPACE)
                    .color(p.danger),
            );
        }
        body = body.push(
            container(
                scrollable(fail_col)
                    .height(Length::Fixed(200.0))
                    .style(slim_scrollable(p)),
            )
            .padding(10)
            .width(Length::Fill)
            .style(surface_style(p.input_bg, with_alpha(p.danger, 0.35), 9.0)),
        );
    }

    body = body.push(row![
        space::horizontal(),
        button(text(t.close_btn).size(12))
            .padding([8, 16])
            .style(primary_button(p, 9.0))
            .on_press(Message::CloseModal),
    ]);

    container(body)
        .width(Length::Fixed(540.0))
        .padding(18)
        .style(modal_card_style(p))
        .into()
}

fn view_rename_modal<'a>(app: &'a MinPackApp) -> Element<'a, Message> {
    let p = app.palette();
    let t = tr(app.lang);
    let (orig, cur) = match &app.modal {
        ActiveModal::RenameEntry {
            original_path,
            new_path,
        } => (original_path.as_str(), new_path.as_str()),
        _ => ("", ""),
    };
    let body = column![
        row![
            icons::edit_icon(17.0, p.accent),
            text(t.rename_modal_title)
                .size(14.5)
                .font(Font {
                    weight: iced::font::Weight::Bold,
                    ..Font::DEFAULT
                })
                .color(p.text_primary),
        ]
        .spacing(8)
        .align_y(Alignment::Center),
        text(orig)
            .size(11)
            .font(Font::MONOSPACE)
            .color(p.text_muted),
        text_input(orig, cur)
            .id(widget_id(RENAME_INPUT_ID))
            .on_input(Message::RenameInputChanged)
            .on_submit(Message::RenameSubmit)
            .padding([8, 12])
            .size(12.5)
            .style(search_input_style(p, 8.0)),
        row![
            space::horizontal(),
            button(text(t.cancel_btn).size(12))
                .padding([7, 14])
                .style(ghost_button(p, 8.0))
                .on_press(Message::CloseModal),
            button(text(t.apply_btn).size(12))
                .padding([7, 16])
                .style(primary_button(p, 8.0))
                .on_press(Message::RenameSubmit),
        ]
        .spacing(10),
    ]
    .spacing(11);

    container(body)
        .width(Length::Fixed(460.0))
        .padding(18)
        .style(modal_card_style(p))
        .into()
}

fn view_drop_choice_modal<'a>(app: &'a MinPackApp, count: usize) -> Element<'a, Message> {
    let p = app.palette();
    let t = tr(app.lang);
    let body = column![
        text(format!("{} ({count})", t.drop_choice_title))
            .size(14.5)
            .font(Font {
                weight: iced::font::Weight::Bold,
                ..Font::DEFAULT
            })
            .color(p.text_primary),
        button(
            container(text(t.drop_choice_add_current).size(12.5))
                .width(Length::Fill)
                .align_x(Alignment::Center),
        )
        .width(Length::Fill)
        .padding([10, 14])
        .style(primary_button(p, 9.0))
        .on_press(Message::DropChoiceAddToCurrent),
        button(
            container(text(t.drop_choice_create_new).size(12.5))
                .width(Length::Fill)
                .align_x(Alignment::Center),
        )
        .width(Length::Fill)
        .padding([10, 14])
        .style(ghost_button(p, 9.0))
        .on_press(Message::DropChoiceCreateNew),
        row![
            space::horizontal(),
            button(text(t.cancel_btn).size(11.5))
                .padding([6, 12])
                .style(ghost_button(p, 8.0))
                .on_press(Message::CloseModal),
        ],
    ]
    .spacing(10);

    container(body)
        .width(Length::Fixed(440.0))
        .padding(18)
        .style(modal_card_style(p))
        .into()
}

fn view_update_modal<'a>(app: &'a MinPackApp) -> Element<'a, Message> {
    let p = app.palette();
    let t = tr(app.lang);

    let (offer, notes_md, dl_stats) = match &app.update_state {
        UpdateState::Available {
            offer,
            notes_vi,
            notes_en,
        } => (
            offer,
            match app.lang {
                Language::Vi => notes_vi,
                Language::En => notes_en,
            },
            None,
        ),
        UpdateState::Downloading {
            offer,
            notes_vi,
            notes_en,
            done,
            total,
            speed_bps,
        } => (
            offer,
            match app.lang {
                Language::Vi => notes_vi,
                Language::En => notes_en,
            },
            Some((*done, *total, *speed_bps)),
        ),
        UpdateState::Applying => {
            return container(
                column![text(t.update_applying).size(13).color(p.accent),]
                    .spacing(12)
                    .align_x(Alignment::Center),
            )
            .width(Length::Fixed(420.0))
            .padding(22)
            .style(modal_card_style(p))
            .into();
        }
        _ => {
            let (msg, is_err) = match &app.update_state {
                UpdateState::Error(e) => (e.clone(), true),
                _ => (t.update_up_to_date.to_string(), false),
            };
            return container(
                column![
                    text(msg)
                        .size(13)
                        .color(if is_err { p.danger } else { p.text_primary }),
                    button(text(t.close_btn).size(12))
                        .padding([7, 14])
                        .style(ghost_button(p, 8.0))
                        .on_press(Message::CloseModal),
                ]
                .spacing(12)
                .align_x(Alignment::Center),
            )
            .width(Length::Fixed(420.0))
            .padding(20)
            .style(modal_card_style(p))
            .into();
        }
    };

    let mode_lbl = match app.lang {
        Language::Vi => offer.install_mode.label_vi(),
        Language::En => offer.install_mode.label_en(),
    };
    let info = offer.selected.info();

    let header = row![
        icons::sparkles_icon(19.0, p.accent),
        column![
            text(t.update_modal_title)
                .size(15)
                .font(Font {
                    weight: iced::font::Weight::Bold,
                    ..Font::DEFAULT
                })
                .color(p.text_primary),
            text(format!(
                "v{} → v{} • {} • {}",
                offer.current_version,
                offer.manifest.version,
                format_bytes(info.size_bytes),
                mode_lbl
            ))
            .size(11.5)
            .font(Font::MONOSPACE)
            .color(p.accent),
        ]
        .spacing(2),
        space::horizontal(),
        button(text("✕").size(12))
            .padding([4, 9])
            .style(ghost_button(p, 7.0))
            .on_press(Message::CloseModal),
    ]
    .spacing(10)
    .align_y(Alignment::Center);

    let security_badge = container(
        row![
            icons::shield_icon(14.0, p.success),
            text(t.update_verified_ed25519)
                .size(11.5)
                .font(Font {
                    weight: iced::font::Weight::Semibold,
                    ..Font::DEFAULT
                })
                .color(p.success),
            space::horizontal(),
            text("SHA-256 + BLAKE3")
                .size(10.5)
                .font(Font::MONOSPACE)
                .color(p.text_secondary),
        ]
        .spacing(7)
        .align_y(Alignment::Center),
    )
    .padding([7, 11])
    .width(Length::Fill)
    .style(surface_style(
        p.success_soft,
        with_alpha(p.success, 0.34),
        9.0,
    ));

    let changelog_box = container(
        scrollable(
            container(
                markdown::view(
                    notes_md.items(),
                    markdown::Settings::with_text_size(12.5, app.iced_theme()),
                )
                .map(Message::MarkdownLinkClicked),
            )
            .padding(12),
        )
        .height(Length::Fixed(180.0))
        .style(slim_scrollable(p)),
    )
    .width(Length::Fill)
    .style(surface_style(p.input_bg, p.border_subtle, 10.0));

    let mut body = column![header, security_badge, changelog_box].spacing(12);

    if let Some((done, total, speed_bps)) = dl_stats {
        let pct = if total > 0 {
            (done as f32 / total as f32).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let mbps = speed_bps as f64 / (1024.0 * 1024.0);
        body = body.push(
            column![
                row![
                    text(t.update_downloading).size(11.5).color(p.accent),
                    space::horizontal(),
                    text(format!(
                        "{} / {} • {:.1} MB/s ({:.0}%)",
                        format_bytes(done),
                        format_bytes(total),
                        mbps,
                        pct * 100.0
                    ))
                    .size(11)
                    .font(Font::MONOSPACE)
                    .color(p.text_secondary),
                ],
                progress_bar(0.0..=1.0, pct),
                row![
                    space::horizontal(),
                    button(text(t.update_cancel_download).size(11.5))
                        .padding([6, 14])
                        .style(ghost_button(p, 8.0))
                        .on_press(Message::CancelUpdateDownload),
                ],
            ]
            .spacing(7),
        );
    } else {
        let auto_toggle = button(
            text(format!(
                "{}: {}",
                t.update_auto_check,
                if app.settings.auto_check_updates {
                    t.on_label
                } else {
                    t.off_label
                }
            ))
            .size(11)
            .color(p.text_secondary),
        )
        .padding([5, 10])
        .style(ghost_button(p, 7.0))
        .on_press(Message::ToggleAutoCheckUpdates);

        body = body.push(
            row![
                auto_toggle,
                space::horizontal(),
                button(text(t.update_skip_btn).size(11.5))
                    .padding([8, 12])
                    .style(ghost_button(p, 9.0))
                    .on_press(Message::SkipAvailableVersion),
                button(text(t.update_open_github).size(11.5))
                    .padding([8, 12])
                    .style(ghost_button(p, 9.0))
                    .on_press(Message::OpenReleasePage(offer.manifest.release_url.clone())),
                button(text(t.update_now_btn).size(12).font(Font {
                    weight: iced::font::Weight::Bold,
                    ..Font::DEFAULT
                }))
                .padding([8, 16])
                .style(primary_button(p, 9.0))
                .on_press(Message::StartUpdateDownload),
            ]
            .spacing(8)
            .align_y(Alignment::Center),
        );
    }

    container(body)
        .width(Length::Fixed(610.0))
        .padding(18)
        .style(modal_card_style(p))
        .into()
}

fn view_confirm_delete_modal<'a>(
    app: &'a MinPackApp,
    archive_name: &'a str,
    paths: &'a [String],
) -> Element<'a, Message> {
    let p = app.palette();
    let t = tr(app.lang);

    let mut list_col = column![].spacing(3);
    for path in paths.iter().take(25) {
        list_col = list_col.push(
            text(format!("• {path}"))
                .size(11.0)
                .font(Font::MONOSPACE)
                .color(p.text_secondary),
        );
    }
    if paths.len() > 25 {
        list_col = list_col.push(
            text(format!("… +{}", paths.len() - 25))
                .size(10.5)
                .font(Font::MONOSPACE)
                .color(p.text_muted),
        );
    }

    let body = column![
        row![
            icons::trash_icon(18.0, p.danger),
            text(format!("{} ({})", t.confirm_delete_title, paths.len()))
                .size(14.5)
                .font(Font {
                    weight: iced::font::Weight::Bold,
                    ..Font::DEFAULT
                })
                .color(p.text_primary),
            space::horizontal(),
            button(text("✕").size(12))
                .padding([4, 9])
                .style(ghost_button(p, 7.0))
                .on_press(Message::CloseModal),
        ]
        .spacing(8)
        .align_y(Alignment::Center),
        text(archive_name)
            .size(11.5)
            .font(Font::MONOSPACE)
            .color(p.accent),
        text(t.confirm_delete_body)
            .size(11.5)
            .color(p.text_secondary),
        container(
            scrollable(list_col)
                .height(Length::Fixed(150.0))
                .style(slim_scrollable(p)),
        )
        .padding(10)
        .width(Length::Fill)
        .style(surface_style(p.input_bg, with_alpha(p.danger, 0.35), 9.0)),
        row![
            space::horizontal(),
            button(text(t.cancel_btn).size(12))
                .padding([8, 16])
                .style(ghost_button(p, 9.0))
                .on_press(Message::CloseModal),
            button(text(t.confirm_delete_btn).size(12).font(Font {
                weight: iced::font::Weight::Bold,
                ..Font::DEFAULT
            }))
            .padding([8, 18])
            .style(danger_button(p, 9.0))
            .on_press(Message::ConfirmDeleteSubmit),
        ]
        .spacing(10),
    ]
    .spacing(11);

    container(body)
        .width(Length::Fixed(500.0))
        .padding(18)
        .style(modal_card_style(p))
        .into()
}

fn view_about_modal<'a>(app: &'a MinPackApp) -> Element<'a, Message> {
    let p = app.palette();
    let t = tr(app.lang);
    let is_vi = app.lang == Language::Vi;

    let info_row = |k: &'static str, v: &'static str, col: Color| {
        row![
            text(k).size(11.5).color(p.text_muted),
            space::horizontal(),
            text(v).size(11.0).font(Font::MONOSPACE).color(col),
        ]
        .align_y(Alignment::Center)
    };

    let body = column![
        row![
            icons::logo_icon(26.0, p.accent),
            column![
                text(format!("MinPack v{}", env!("CARGO_PKG_VERSION")))
                    .size(16.0)
                    .font(Font {
                        weight: iced::font::Weight::Bold,
                        ..Font::DEFAULT
                    })
                    .color(p.text_primary),
                text(if is_vi {
                    "Trạm Nén Đa nhân 100% Rust Native DirectX 12 • Zero WebView2"
                } else {
                    "100% Pure Rust Multi-Core DirectX 12 Archiver • Zero WebView2"
                })
                .size(11.2)
                .color(p.text_secondary),
            ]
            .spacing(2),
            space::horizontal(),
            button(text("✕").size(12))
                .padding([4, 9])
                .style(ghost_button(p, 7.0))
                .on_press(Message::CloseModal),
        ]
        .spacing(10)
        .align_y(Alignment::Center),
        container(
            column![
                info_row("Engine", "Rust + Iced 0.14 (DX12 / wgpu)", p.accent),
                info_row(
                    "Vault",
                    ".mpk v2 (Argon2id + AES-256-GCM 1 MiB AEAD)",
                    p.warning
                ),
                info_row(
                    "Formats",
                    "ZIP/Zstd, 7z, RAR4/5, TAR.*, GZ/ZST/XZ/BZ2, ISO",
                    p.text_primary
                ),
                info_row(
                    "Encoding",
                    "Auto Mojibake Repair (CP1258/SJIS/GB18030/EUC-KR/TCVN3)",
                    p.success
                ),
                info_row("Updates", "Ed25519 v2 Signed + SHA-256 & BLAKE3", p.success),
                info_row(
                    "Security",
                    "Zero-Disk RAM Preview • Zip-Slip & Zip-Bomb Guard",
                    p.success
                ),
            ]
            .spacing(7),
        )
        .padding(12)
        .width(Length::Fill)
        .style(surface_style(p.input_bg, p.border_subtle, 10.0)),
        row![
            button(text(t.check_updates_cmd).size(11.5))
                .padding([7, 12])
                .style(ghost_button(p, 8.0))
                .on_press(Message::CheckForUpdates(true)),
            button(text(t.update_open_github).size(11.5))
                .padding([7, 12])
                .style(ghost_button(p, 8.0))
                .on_press(Message::OpenReleasePage(
                    "https://github.com/pqminh-4/MinPack/releases".to_string()
                )),
            space::horizontal(),
            button(text(t.close_btn).size(12))
                .padding([7, 16])
                .style(primary_button(p, 8.0))
                .on_press(Message::CloseModal),
        ]
        .spacing(8)
        .align_y(Alignment::Center),
    ]
    .spacing(12);

    container(body)
        .width(Length::Fixed(540.0))
        .padding(18)
        .style(modal_card_style(p))
        .into()
}

fn view_properties_modal<'a>(app: &'a MinPackApp, st: &'a PropertiesState) -> Element<'a, Message> {
    let p = app.palette();
    let t = tr(app.lang);
    let is_vi = app.lang == Language::Vi;

    let prop_row = |label: &'static str, value: String, col: Color| {
        row![
            text(label).size(11.2).color(p.text_muted),
            space::horizontal(),
            text(value).size(10.8).font(Font::MONOSPACE).color(col),
        ]
        .align_y(Alignment::Center)
    };

    let (title_text, copy_path_val, can_hash, mut meta_col) = match &st.target {
        PropertiesTarget::Archive {
            path,
            title,
            format,
            total_files,
            total_dirs,
            uncompressed,
            compressed,
            ratio,
            encryption,
            encoding,
            is_solid,
            aead_chunks,
            is_in_memory,
        } => {
            let mut col = column![
                prop_row(
                    if is_vi { "Định dạng" } else { "Format" },
                    format.clone(),
                    p.accent
                ),
                prop_row(
                    if is_vi { "Đường dẫn" } else { "Path" },
                    path.display().to_string(),
                    p.text_secondary
                ),
                prop_row(
                    if is_vi { "Số mục" } else { "Contents" },
                    format!("{total_files} {} • {total_dirs} dirs", t.files_unit),
                    p.text_primary
                ),
                prop_row(t.original_size, format_bytes(*uncompressed), p.text_primary),
                prop_row(
                    t.compressed_size,
                    format!("{} (−{ratio:.1}%)", format_bytes(*compressed)),
                    p.success
                ),
                prop_row(
                    if is_vi { "Bảng mã" } else { "Encoding" },
                    encoding.clone(),
                    p.success
                ),
                prop_row(
                    if is_vi { "Mã hóa" } else { "Encryption" },
                    encryption.clone().unwrap_or_else(|| if is_vi {
                        "Không".into()
                    } else {
                        "None".into()
                    }),
                    if encryption.is_some() {
                        p.warning
                    } else {
                        p.text_muted
                    }
                ),
            ]
            .spacing(6);
            if *is_solid {
                col = col.push(prop_row("Solid", "Yes".to_string(), p.warning));
            }
            if *aead_chunks > 0 {
                col = col.push(prop_row(
                    "AEAD 1 MiB",
                    format!("{aead_chunks} chunks"),
                    p.warning,
                ));
            }
            (
                title.clone(),
                path.display().to_string(),
                !*is_in_memory,
                col,
            )
        }
        PropertiesTarget::Entry {
            name,
            path,
            is_dir,
            size,
            compressed_size,
            modified_ts,
            crc32,
            method,
            encrypted,
            child_count,
            ..
        } => {
            let mut col = column![
                prop_row(
                    if is_vi { "Đường dẫn" } else { "Path" },
                    path.clone(),
                    p.text_secondary
                ),
                prop_row(
                    t.col_raw_size,
                    if *is_dir {
                        format!("{child_count} {}", t.files_unit)
                    } else {
                        format_bytes(*size)
                    },
                    p.text_primary
                ),
                prop_row(
                    t.col_packed_size,
                    if *is_dir {
                        "—".to_string()
                    } else {
                        format!(
                            "{} ({})",
                            format_bytes(*compressed_size),
                            format_ratio(*size, *compressed_size)
                        )
                    },
                    p.success
                ),
                prop_row(
                    t.col_modified,
                    format_short_time(*modified_ts),
                    p.text_secondary
                ),
                prop_row(
                    t.col_status,
                    if *encrypted {
                        format!("🔒 {method}")
                    } else if method.is_empty() {
                        "—".to_string()
                    } else {
                        method.clone()
                    },
                    if *encrypted { p.warning } else { p.accent }
                ),
            ]
            .spacing(6);
            if let Some(crc) = crc32 {
                col = col.push(prop_row("CRC32", format!("{crc:08X}"), p.success));
            }
            (name.clone(), path.clone(), !*is_dir, col)
        }
    };

    // Cryptographic Hash Section (on-demand BLAKE3 + SHA-256)
    if let Some(ref b3) = st.blake3 {
        meta_col = meta_col.push(
            row![
                text("BLAKE3")
                    .size(10.5)
                    .font(Font::MONOSPACE)
                    .color(p.text_muted),
                space::horizontal(),
                button(text(t.ws_copy_hash).size(9.8))
                    .padding([2, 7])
                    .style(ghost_button(p, 6.0))
                    .on_press(Message::CopyHashToClipboard(b3.clone())),
            ]
            .align_y(Alignment::Center),
        );
        meta_col = meta_col.push(text(b3).size(10.0).font(Font::MONOSPACE).color(p.success));
    }
    if let Some(ref sha) = st.sha256 {
        meta_col = meta_col.push(
            row![
                text("SHA-256")
                    .size(10.5)
                    .font(Font::MONOSPACE)
                    .color(p.text_muted),
                space::horizontal(),
                button(text(t.ws_copy_hash).size(9.8))
                    .padding([2, 7])
                    .style(ghost_button(p, 6.0))
                    .on_press(Message::CopyHashToClipboard(sha.clone())),
            ]
            .align_y(Alignment::Center),
        );
        meta_col = meta_col.push(text(sha).size(10.0).font(Font::MONOSPACE).color(p.accent));
    }
    if let Some(ref err) = st.hash_error {
        meta_col = meta_col.push(text(err).size(11.0).color(p.danger));
    }

    let hash_btn: Element<'a, Message> = if can_hash {
        button(
            text(if st.computing_hashes {
                t.computing_hashes_label
            } else {
                t.compute_hashes_btn
            })
            .size(11.2),
        )
        .padding([7, 12])
        .style(ghost_button(p, 8.0))
        .on_press_maybe((!st.computing_hashes).then_some(Message::ComputePropertiesHashes))
        .into()
    } else {
        space::horizontal().width(0).into()
    };

    let body = column![
        row![
            icons::shield_icon(18.0, p.accent),
            column![
                text(t.properties_title)
                    .size(14.5)
                    .font(Font {
                        weight: iced::font::Weight::Bold,
                        ..Font::DEFAULT
                    })
                    .color(p.text_primary),
                text(title_text)
                    .size(11.5)
                    .font(Font::MONOSPACE)
                    .color(p.accent),
            ]
            .spacing(2),
            space::horizontal(),
            button(text("✕").size(12))
                .padding([4, 9])
                .style(ghost_button(p, 7.0))
                .on_press(Message::CloseModal),
        ]
        .spacing(8)
        .align_y(Alignment::Center),
        container(
            scrollable(meta_col)
                .height(Length::Fixed(270.0))
                .style(slim_scrollable(p)),
        )
        .padding(12)
        .width(Length::Fill)
        .style(surface_style(p.input_bg, p.border_subtle, 10.0)),
        row![
            hash_btn,
            button(text(t.copy_path_btn).size(11.2))
                .padding([7, 12])
                .style(ghost_button(p, 8.0))
                .on_press(Message::CopyTextToClipboard(copy_path_val)),
            space::horizontal(),
            button(text(t.close_btn).size(12))
                .padding([7, 16])
                .style(primary_button(p, 8.0))
                .on_press(Message::CloseModal),
        ]
        .spacing(8)
        .align_y(Alignment::Center),
    ]
    .spacing(11);

    container(body)
        .width(Length::Fixed(580.0))
        .padding(18)
        .style(modal_card_style(p))
        .into()
}

#[allow(clippy::too_many_arguments)]
fn view_image_lightbox_modal<'a>(
    app: &'a MinPackApp,
    entry_name: &'a str,
    handle: &'a image::Handle,
    original_width: u32,
    original_height: u32,
    mime: &'a str,
    raw_size: u64,
    zoom: f32,
) -> Element<'a, Message> {
    let p = app.palette();
    let t = tr(app.lang);

    let modal_w = ((app.window_size.0 as f32) * 0.84).clamp(620.0, 1240.0);
    let modal_h = ((app.window_size.1 as f32) * 0.82).clamp(440.0, 860.0);
    let stage_w = (modal_w - 44.0).max(400.0);
    let stage_h = (modal_h - 110.0).max(280.0);

    let img_widget: Element<'a, Message> = if (zoom - 1.0).abs() < 0.01 {
        container(
            image(handle.clone())
                .width(Length::Fill)
                .height(Length::Fixed(stage_h - 16.0))
                .content_fit(ContentFit::Contain),
        )
        .width(Length::Fill)
        .height(Length::Fixed(stage_h))
        .align_x(Alignment::Center)
        .align_y(Alignment::Center)
        .into()
    } else {
        let render_w = (stage_w * zoom).clamp(180.0, 4096.0);
        scrollable(
            container(
                image(handle.clone())
                    .width(Length::Fixed(render_w))
                    .content_fit(ContentFit::Contain),
            )
            .padding(10)
            .align_x(Alignment::Center),
        )
        .direction(scrollable::Direction::Both {
            vertical: scrollable::Scrollbar::new().width(5).scroller_width(5),
            horizontal: scrollable::Scrollbar::new().width(5).scroller_width(5),
        })
        .width(Length::Fill)
        .height(Length::Fixed(stage_h))
        .style(slim_scrollable(p))
        .into()
    };

    let body = column![
        row![
            icons::eye_icon(17.0, p.accent),
            text(entry_name)
                .size(14.0)
                .font(Font {
                    weight: iced::font::Weight::Bold,
                    ..Font::DEFAULT
                })
                .color(p.text_primary),
            space::horizontal(),
            button(text("−").size(12))
                .padding([4, 9])
                .style(ghost_button(p, 7.0))
                .on_press(Message::LightboxZoom(zoom - 0.25)),
            text(format!("{:.0}%", zoom * 100.0))
                .size(11.0)
                .font(Font::MONOSPACE)
                .color(p.accent),
            button(text("+").size(12))
                .padding([4, 9])
                .style(ghost_button(p, 7.0))
                .on_press(Message::LightboxZoom(zoom + 0.25)),
            button(text(t.lightbox_fit).size(11.0))
                .padding([4, 9])
                .style(seg_button(p, (zoom - 1.0).abs() < 0.01, 7.0))
                .on_press(Message::LightboxFit),
            button(text("200%").size(10.5))
                .padding([4, 8])
                .style(seg_button(p, (zoom - 2.0).abs() < 0.01, 7.0))
                .on_press(Message::LightboxZoom(2.0)),
            button(text("✕").size(12))
                .padding([4, 9])
                .style(ghost_button(p, 7.0))
                .on_press(Message::CloseModal),
        ]
        .spacing(7)
        .align_y(Alignment::Center),
        container(img_widget)
            .width(Length::Fill)
            .style(surface_style(p.input_bg, p.border, 10.0)),
        row![
            text(format!(
                "{original_width} × {original_height} px • {mime} • {}",
                format_bytes(raw_size)
            ))
            .size(11.0)
            .font(Font::MONOSPACE)
            .color(p.text_secondary),
            space::horizontal(),
            text("ZERO-DISK RAM GPU TEXTURE")
                .size(10.0)
                .font(Font::MONOSPACE)
                .color(p.success),
        ]
        .align_y(Alignment::Center),
    ]
    .spacing(10);

    container(body)
        .width(Length::Fixed(modal_w))
        .padding(16)
        .style(modal_card_style(p))
        .into()
}
