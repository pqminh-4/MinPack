//! Interactive Modals & Floating Overlays:
//! 1. Floating `Ctrl+K` Command Palette (Demo 04 signature, available in ALL layouts!)
//! 2. Create Multi-Core Archive / Argon2id `.mpk` Vault Modal with live Password Strength meter
//! 3. Password & 2FA Keyfile Unlock Modal for encrypted `.7z` / `.rar` / `.zip` / `.mpk`

use crate::app::{ActiveModal, MinPackApp, UpdateState};
use crate::i18n::{Language, tr};
use crate::message::Message;
use crate::theme::{
    LayoutMode, ThemePreset, format_bytes, ghost_button, modal_card_style, primary_button,
    row_button, search_input_style, seg_button, slim_scrollable, surface_style, with_alpha,
};
use crate::views::icons;
use iced::widget::{
    button, column, container, markdown, mouse_area, opaque, progress_bar, row, scrollable, slider,
    space, text, text_input,
};
use iced::{Alignment, Color, Element, Font, Length};
use minpack_core::{Argon2Preset, CreateFormat, evaluate_password_strength};

pub fn view_modal_overlay<'a>(app: &'a MinPackApp) -> Option<Element<'a, Message>> {
    let p = app.theme.palette();
    let content: Element<'a, Message> = match &app.modal {
        ActiveModal::None => return None,
        ActiveModal::CommandPalette => view_command_palette(app),
        ActiveModal::CreateArchive => view_create_modal(app),
        ActiveModal::UnlockArchive { .. } => view_unlock_modal(app),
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
    let all = vec![
        PaletteCommand {
            label: format!("{} (ZIP / 7z / RAR / TAR.ZST / ISO / MPK)", t.open_archive),
            shortcut: "Ctrl+O",
            message: Message::PickOpenArchive(crate::message::PaneSlot::Primary),
        },
        PaletteCommand {
            label: format!("{} (Smart Extract • Multi-Core Rust)", t.smart_extract),
            shortcut: "Ctrl+E",
            message: Message::PickSmartExtractAll,
        },
        PaletteCommand {
            label: format!("{} (.mpk Argon2id + AES-256-GCM)", t.lock_vault_now),
            shortcut: "Ctrl+L",
            message: Message::OpenCreateModal(CreateFormat::MpkVault),
        },
        PaletteCommand {
            label: format!("{} (ZIP Zstd / TAR.ZST / 7z)", t.create_archive),
            shortcut: "Ctrl+N",
            message: Message::OpenCreateModal(CreateFormat::ZipZstd),
        },
        PaletteCommand {
            label: format!("{} (Lossless CP1258 → UTF-8 NFC)", t.rewrite_utf8_zip),
            shortcut: "Ctrl+U",
            message: Message::RewriteUtf8Zip,
        },
        PaletteCommand {
            label: format!("{} (BLAKE3 + Zip-Bomb Guard)", t.verify_integrity),
            shortcut: "Ctrl+T",
            message: Message::VerifyIntegrity,
        },
        PaletteCommand {
            label: format!("{} → {}", t.theme_label, app.theme.next().name()),
            shortcut: "Ctrl+Shift+T",
            message: Message::CycleTheme,
        },
        PaletteCommand {
            label: format!("Layout → {} (Demo 01)", t.mode_miller),
            shortcut: "Alt+1",
            message: Message::SelectLayout(LayoutMode::MillerColumns),
        },
        PaletteCommand {
            label: format!("Layout → {} (Demo 02)", t.mode_treemap),
            shortcut: "Alt+2",
            message: Message::SelectLayout(LayoutMode::TreemapList),
        },
        PaletteCommand {
            label: format!("Layout → {} (Demo 03)", t.mode_editorial),
            shortcut: "Alt+3",
            message: Message::SelectLayout(LayoutMode::SwissEditorial),
        },
        PaletteCommand {
            label: format!("Layout → {} (Demo 04)", t.mode_dual),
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
                t.update_auto_check,
                if app.settings.auto_check_updates {
                    "ON"
                } else {
                    "OFF"
                }
            ),
            shortcut: "Auto",
            message: Message::ToggleAutoCheckUpdates,
        },
        PaletteCommand {
            label: t.demo_sample_btn.to_string(),
            shortcut: "Demo",
            message: Message::GenerateDemoArchive,
        },
        PaletteCommand {
            label: format!(
                "{}: {}",
                t.hide_os_junk,
                if app.hide_junk { "ON" } else { "OFF" }
            ),
            shortcut: "Filter",
            message: Message::ToggleHideJunk,
        },
        PaletteCommand {
            label: format!("Language / Ngôn ngữ → {}", app.lang.toggle().label()),
            shortcut: "VI/EN",
            message: Message::ToggleLanguage,
        },
    ];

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
    let p = app.theme.palette();
    let t = tr(app.lang);
    let cmds = build_palette_commands(app);

    let header = row![
        icons::search_icon(15.0, p.accent),
        text_input(t.cmd_palette_placeholder, &app.cmd_query)
            .on_input(Message::CommandQueryChanged)
            .on_submit(Message::RunCommandIndex(0))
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

    let mut list = column![].spacing(3);
    for (idx, cmd) in cmds.iter().take(8).enumerate() {
        let selected = idx == 0;
        list = list.push(
            button(
                row![
                    icons::terminal_icon(13.0, if selected { p.accent } else { p.text_muted }),
                    text(cmd.label.clone())
                        .size(12.5)
                        .color(if selected {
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

    // Wrap inside mouse_area with no-op? Opaque already prevents backdrop click-through.
    container(
        column![
            header,
            container(space::horizontal())
                .width(Length::Fill)
                .height(1)
                .style(surface_style(p.border_subtle, Color::TRANSPARENT, 0.0)),
            list,
        ]
        .spacing(10),
    )
    .width(Length::Fixed(580.0))
    .padding(14)
    .style(modal_card_style(p))
    .into()
}

fn view_create_modal<'a>(app: &'a MinPackApp) -> Element<'a, Message> {
    let p = app.theme.palette();
    let t = tr(app.lang);
    let form = &app.create_form;

    let formats = [
        (CreateFormat::ZipZstd, "ZIP + Zstd MT"),
        (CreateFormat::Zip, "ZIP Deflate"),
        (CreateFormat::TarZst, "TAR.ZST MT"),
        (CreateFormat::SevenZ, "7-Zip LZMA2"),
        (CreateFormat::MpkVault, "Vault .mpk 🔒"),
    ];

    let mut fmt_row = row![].spacing(6);
    for (fmt, lbl) in formats {
        let active = form.format == fmt;
        fmt_row = fmt_row.push(
            button(text(lbl).size(11.5))
                .padding([6, 10])
                .style(seg_button(p, active, 8.0))
                .on_press(Message::CreateFormatChanged(fmt)),
        );
    }

    let is_vault = form.format == CreateFormat::MpkVault;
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
        // Input source picker
        row![
            button(
                row![icons::plus_icon(13.0, p.text_primary), text(t.select_files_btn).size(12)]
                    .spacing(6)
                    .align_y(Alignment::Center)
            )
            .padding([7, 12])
            .style(ghost_button(p, 8.0))
            .on_press(Message::CreateAddFiles),
            button(
                row![icons::folder_icon(13.0, p.accent), text(t.select_folder_btn).size(12)]
                    .spacing(6)
                    .align_y(Alignment::Center)
            )
            .padding([7, 12])
            .style(ghost_button(p, 8.0))
            .on_press(Message::CreateAddFolder),
            space::horizontal(),
            text(if form.inputs.is_empty() {
                t.no_files_selected.to_string()
            } else {
                format!("{} mục nguồn đã chọn", form.inputs.len())
            })
            .size(11.5)
            .color(if form.inputs.is_empty() {
                p.text_muted
            } else {
                p.success
            }),
        ]
        .spacing(8)
        .align_y(Alignment::Center),
        text(t.output_format).size(11.5).color(p.text_muted),
        fmt_row,
        row![
            text(format!("{}: {}", t.compression_level, form.level))
                .size(11.5)
                .color(p.text_secondary),
            slider(1..=9, form.level, Message::CreateLevelChanged).width(Length::Fill),
        ]
        .spacing(12)
        .align_y(Alignment::Center),
    ]
    .spacing(11);

    if supports_pw {
        let strength = evaluate_password_strength(&form.password);
        let (st_label, st_col) = match strength.score {
            0..=1 => (format!("Yếu ({:.0} bits)", strength.entropy_bits), p.danger),
            2 => (format!("Trung bình ({:.0} bits)", strength.entropy_bits), p.warning),
            3 => (format!("Mạnh ({:.0} bits)", strength.entropy_bits), p.accent),
            _ => (format!("Rất mạnh ({:.0} bits) ✓", strength.entropy_bits), p.success),
        };
        body = body.push(
            column![
                row![
                    text(if is_vault {
                        "Mật khẩu Két sắt Argon2id (bắt buộc)"
                    } else {
                        "Mật khẩu bảo vệ AES-256 (tùy chọn)"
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
                text_input(t.password_placeholder, &form.password)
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
                button(text(lbl).size(11.5))
                    .padding([6, 10])
                    .style(seg_button(p, form.argon_preset == pr, 8.0))
                    .on_press(Message::CreateArgonPresetChanged(pr)),
            );
        }
        body = body.push(text(t.vault_argon2_preset).size(11.5).color(p.text_muted));
        body = body.push(prow);
        body = body.push(
            row![
                button(text(t.keyfile_optional).size(11.5))
                    .padding([6, 11])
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
            ]
            .spacing(10)
            .align_y(Alignment::Center),
        );
    }

    let can_submit = !form.inputs.is_empty() && (!is_vault || !form.password.is_empty());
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
        .width(Length::Fixed(560.0))
        .padding(18)
        .style(modal_card_style(p))
        .into()
}

fn view_unlock_modal<'a>(app: &'a MinPackApp) -> Element<'a, Message> {
    let p = app.theme.palette();
    let t = tr(app.lang);
    let (file_name, err_msg) = match &app.modal {
        ActiveModal::UnlockArchive { path, error, .. } => (
            path.file_name()
                .map(|s| s.to_string_lossy().to_string())
                .unwrap_or_else(|| path.display().to_string()),
            error.clone(),
        ),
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
        ]
        .spacing(8)
        .align_y(Alignment::Center),
        text(file_name)
            .size(12)
            .font(Font::MONOSPACE)
            .color(p.accent),
        text_input(t.password_placeholder, &app.unlock_password)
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
        ]
        .spacing(10)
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
            button(
                text(t.unlock_btn)
                    .size(12)
                    .font(Font {
                        weight: iced::font::Weight::Bold,
                        ..Font::DEFAULT
                    })
            )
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

fn view_update_modal<'a>(app: &'a MinPackApp) -> Element<'a, Message> {
    let p = app.theme.palette();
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
                    button(text(t.cancel_btn).size(12))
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
                format_bytes(offer.artifact.size_bytes),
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
                    markdown::Settings::with_text_size(12.5, app.theme.iced_theme()),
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
                    "BẬT / ON"
                } else {
                    "TẮT / OFF"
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
                button(
                    text(t.update_now_btn)
                        .size(12)
                        .font(Font {
                            weight: iced::font::Weight::Bold,
                            ..Font::DEFAULT
                        })
                )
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

pub fn theme_badge_row<'a>(app: &'a MinPackApp) -> Element<'a, Message> {
    let p = app.theme.palette();
    let mut r = row![].spacing(4);
    for preset in ThemePreset::ALL {
        let on = app.theme == preset;
        let short = match preset {
            ThemePreset::CosmicAurora => "COSMIC",
            ThemePreset::ObsidianPrism => "Prism",
            ThemePreset::SwissPorcelain => "Porcelain",
            ThemePreset::HyperionVault => "Vault",
        };
        r = r.push(
            button(text(short).size(10.5))
                .padding([4, 8])
                .style(seg_button(p, on, 999.0))
                .on_press(Message::SelectTheme(preset)),
        );
    }
    container(r)
        .padding(2)
        .style(surface_style(p.input_bg, p.border_subtle, 999.0))
        .into()
}
