use std::borrow::Cow;

use eframe::egui;
use tiny_poe2smoother::app::{AppStatus, PatchState, repair_steps};
use tiny_poe2smoother::install::{InstallLayout, display_path, is_game_running};
use tiny_poe2smoother::patches::{
    MinimapStyle, ObjectKind, PatchId, PatchOption, Rarity, all_profiles,
};

use super::editors;
use super::icon;
use super::icon_picker;
use super::settings::{self, GROUPS, Setting};
use super::theme::{self, palette};
use super::widgets::{self, small_action};
use crate::{GuiApp, MessageKind};

pub fn draw(app: &mut GuiApp, ui: &mut egui::Ui) {
    draw_header(app, ui);
    draw_footer(app, ui);
    draw_sidebar(app, ui);

    egui::CentralPanel::default()
        .frame(
            egui::Frame::new()
                .fill(palette::BG_APP)
                .inner_margin(egui::Margin::symmetric(24, 18)),
        )
        .show(ui, |ui| {
            egui::ScrollArea::vertical()
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    ui.add_enabled_ui(!app.is_busy(), |ui| draw_main(app, ui));
                });
        });

    let ctx = ui.ctx().clone();
    draw_modals(app, &ctx);
}

fn draw_header(app: &mut GuiApp, ui: &mut egui::Ui) {
    egui::Panel::top("header")
        .frame(
            egui::Frame::new()
                .fill(palette::BG_CARD)
                .stroke(egui::Stroke::new(1.0, palette::BORDER_FAINT))
                .inner_margin(egui::Margin::symmetric(20, 12)),
        )
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                let (rect, _) =
                    ui.allocate_exact_size(egui::vec2(26.0, 26.0), egui::Sense::hover());
                icon::paint_logo_mark(ui.painter(), rect);
                ui.add_space(2.0);
                ui.label(theme::title_text("tiny-poe2smoother"));
                ui.label(theme::caption_text(concat!("v", env!("CARGO_PKG_VERSION"))));
                ui.add_space(12.0);
                draw_install_chip(app, ui);
                ui.with_layout(
                    egui::Layout::right_to_left(egui::Align::Center),
                    |ui| match &app.status {
                        Some(status) => {
                            let (text, color) = patch_state_pill(status.patch_state);
                            let pill = ui.scope(|ui| widgets::status_pill(ui, text, color));
                            if let Some((warning, _)) = install_warning(status) {
                                pill.response.on_hover_text(warning);
                            }
                        }
                        None => widgets::status_pill(ui, "No install", palette::WARNING),
                    },
                );
            });
            if app.editing_folder || (app.status.is_none() && !app.is_busy()) {
                ui.add_space(10.0);
                ui.add_enabled_ui(!app.is_busy(), |ui| draw_install_row(app, ui));
            }
        });
}

fn draw_install_chip(app: &mut GuiApp, ui: &mut egui::Ui) {
    egui::Frame::new()
        .fill(palette::BG_ELEVATED)
        .stroke(egui::Stroke::new(1.0, palette::BORDER))
        .corner_radius(8)
        .inner_margin(egui::Margin::symmetric(10, 5))
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            ui.horizontal(|ui| {
                let Some(status) = &app.status else {
                    let (text, color) = if app.is_busy() {
                        ("Finding the game…", palette::TEXT_MUTED)
                    } else {
                        ("No install found", palette::WARNING)
                    };
                    ui.label(egui::RichText::new(text).size(12.0).color(color));
                    return;
                };
                let layout = match status.install_layout {
                    InstallLayout::LooseBundles => "Steam install",
                    InstallLayout::ContentGgpk => "Standalone install",
                };
                let folder = status
                    .game_dir
                    .file_name()
                    .map(|name| name.to_string_lossy())
                    .unwrap_or_default();
                ui.add(
                    egui::Label::new(
                        egui::RichText::new(format!("{layout}, {folder}"))
                            .size(12.0)
                            .color(palette::TEXT_MUTED),
                    )
                    .truncate(),
                )
                .on_hover_text(display_path(&status.game_dir));
                let action = if app.editing_folder { "Done" } else { "Change" };
                let clicked = ui
                    .add_enabled(
                        !app.is_busy(),
                        egui::Button::new(
                            egui::RichText::new(action)
                                .size(12.0)
                                .color(palette::ACCENT_HOVER),
                        )
                        .frame(false),
                    )
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .clicked();
                if !clicked {
                    return;
                }
                // Apply reads the typed path, so a changed path is checked before the field hides.
                let typed_new_path = app.editing_folder
                    && app.game_dir_input.trim() != display_path(&status.game_dir);
                if typed_new_path {
                    app.spawn_status();
                } else {
                    app.editing_folder = !app.editing_folder;
                }
            });
        });
}

fn draw_install_row(app: &mut GuiApp, ui: &mut egui::Ui) {
    ui.horizontal(|ui| {
        let buttons_width = 190.0;
        let response = ui.add(
            egui::TextEdit::singleline(&mut app.game_dir_input)
                .font(egui::TextStyle::Monospace)
                .hint_text("Path of Exile 2 install folder")
                .desired_width(ui.available_width() - buttons_width)
                .margin(egui::Margin::symmetric(10, 7)),
        );
        if response.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter)) {
            app.spawn_status();
        }
        if ui.button("Browse…").clicked()
            && let Some(path) = rfd::FileDialog::new().pick_folder()
        {
            app.select_game_dir(&path);
        }
        if ui
            .button("Detect")
            .on_hover_text("Find the Steam or standalone install automatically.")
            .clicked()
        {
            app.spawn_autodetect();
        }
    });
}

/// Only the states that need the player to act get a notice.
fn install_warning(status: &AppStatus) -> Option<(Cow<'static, str>, egui::Color32)> {
    match status.patch_state {
        PatchState::Clean | PatchState::Patched => None,
        PatchState::PatchDamaged => Some((
            "Part of the patch is missing. Click Restore. If Restore fails, run PackCheck.exe \
             in the game folder. Then start the launcher and let it finish. \
             Close the launcher and the game, then reopen this app."
                .into(),
            palette::WARNING,
        )),
        PatchState::StaleBackup => Some((
            "Not patched, but an old backup is left over. Apply replaces it and Restore removes it."
                .into(),
            palette::WARNING,
        )),
        PatchState::PatchedMissingBackup => Some((
            match status.install_layout {
                InstallLayout::LooseBundles => {
                    "Patched, but the backup is missing. Verify the game files in Steam. \
                     Then reopen this app."
                }
                InstallLayout::ContentGgpk => {
                    "Patched, but the backup is missing. Run PackCheck.exe in the game folder. \
                     Then start the launcher and let it finish. \
                     Close the launcher and the game, then reopen this app."
                }
            }
            .into(),
            palette::ERROR,
        )),
        PatchState::OtherInstallBackup => Some((
            format!(
                "The backup belongs to {}. Restore that install first.",
                status
                    .backup_owner
                    .as_deref()
                    .map_or_else(|| "another install".to_string(), display_path)
            )
            .into(),
            palette::WARNING,
        )),
        PatchState::ForeignEdit => Some((
            match status.install_layout {
                InstallLayout::LooseBundles => {
                    "Another tool changed the game files. Verify the game files in Steam. \
                     Then reopen this app."
                }
                InstallLayout::ContentGgpk => {
                    "Another tool changed the game files. Run PackCheck.exe in the game folder. \
                     Then start the launcher and let it finish. \
                     Close the launcher and the game, then reopen this app."
                }
            }
            .into(),
            palette::WARNING,
        )),
    }
}

fn draw_sidebar(app: &mut GuiApp, ui: &mut egui::Ui) {
    egui::Panel::left("groups")
        .resizable(false)
        .exact_size(220.0)
        .frame(
            egui::Frame::new()
                .fill(palette::BG_APP)
                .stroke(egui::Stroke::new(1.0, palette::BORDER_FAINT))
                .inner_margin(egui::Margin::symmetric(12, 16)),
        )
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 3.0;
            // Pinned first, so a short window scrolls the groups instead of overlapping them.
            egui::Panel::bottom("preset")
                .show_separator_line(false)
                .frame(egui::Frame::new().inner_margin(egui::Margin {
                    top: 8,
                    ..egui::Margin::ZERO
                }))
                .show(ui, |ui| {
                    ui.add_enabled_ui(!app.is_busy(), |ui| draw_preset_picker(app, ui));
                });
            // A floating bar shows only on hover, which would hide that the lists continue.
            ui.spacing_mut().scroll = egui::style::ScrollStyle::solid();
            egui::ScrollArea::vertical()
                .id_salt("sidebar")
                .auto_shrink([false, false])
                .show(ui, |ui| draw_sidebar_items(app, ui));
        });
}

fn draw_sidebar_items(app: &mut GuiApp, ui: &mut egui::Ui) {
    draw_search_box(app, ui);
    ui.add_space(10.0);
    let searching = !app.settings_search.trim().is_empty();
    for (index, group) in GROUPS.iter().enumerate() {
        let count = settings::group_on_count(group, &app.selected_patches, &app.options);
        let active = !searching && app.active_group == index;
        if widgets::nav_item(ui, group.title, count, active).clicked() {
            app.active_group = index;
            app.settings_search.clear();
        }
    }
    ui.add_space(8.0);
    let (rect, _) =
        ui.allocate_exact_size(egui::vec2(ui.available_width(), 1.0), egui::Sense::hover());
    ui.painter().rect_filled(
        rect.shrink2(egui::vec2(4.0, 0.0)),
        0.0,
        palette::BORDER_FAINT,
    );
    ui.add_space(8.0);
    draw_list_items(app, ui);
}

fn draw_search_box(app: &mut GuiApp, ui: &mut egui::Ui) {
    egui::Frame::new()
        .fill(ui.visuals().extreme_bg_color)
        .stroke(egui::Stroke::new(1.0, palette::BORDER))
        .corner_radius(8)
        .inner_margin(egui::Margin::symmetric(10, 6))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                let (rect, _) =
                    ui.allocate_exact_size(egui::vec2(13.0, 13.0), egui::Sense::hover());
                let stroke = egui::Stroke::new(1.6, palette::TEXT_MUTED);
                let center = rect.center() - egui::vec2(1.5, 1.5);
                ui.painter().circle_stroke(center, 4.5, stroke);
                ui.painter()
                    .line_segment([center + egui::vec2(3.3, 3.3), rect.right_bottom()], stroke);
                let response = ui.add(
                    egui::TextEdit::singleline(&mut app.settings_search)
                        .id_salt("settings_search")
                        .hint_text("Search")
                        .frame(egui::Frame::NONE)
                        .desired_width(f32::INFINITY)
                        .margin(egui::Margin::ZERO),
                );
                if response.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Escape)) {
                    app.settings_search.clear();
                }
            });
        });
}

fn draw_list_items(app: &mut GuiApp, ui: &mut egui::Ui) {
    let enabled = app.status.is_some() && !app.is_busy();
    let lists = [
        (
            "Effects to keep",
            app.kept_original_effect_skill_count()
                + app.kept_original_monster_count()
                + app.kept_original_other_effect_count(),
        ),
        ("MTX to keep", app.kept_original_mtx_count()),
        (
            "Mod colors",
            app.color_mods.iter().filter(|entry| entry.enabled).count(),
        ),
    ];
    for (index, (title, count)) in lists.into_iter().enumerate() {
        let response = widgets::list_nav_item(ui, title, count, enabled);
        let response = if enabled {
            response
        } else {
            response.on_hover_text("Pick the game folder first.")
        };
        if response.clicked() {
            match index {
                0 => open_effects_list(app),
                1 => app.show_mtx_editor = true,
                _ => open_color_list(app),
            }
        }
    }
}

fn open_effects_list(app: &mut GuiApp) {
    app.show_effects_editor = true;
    app.ensure_active_effects_tab_loading();
}

fn open_color_list(app: &mut GuiApp) {
    app.show_color_editor = true;
    app.ensure_catalog_loading();
}

fn draw_preset_picker(app: &mut GuiApp, ui: &mut egui::Ui) {
    let busy = app.is_busy();
    let active = app.active_profile();
    let mut picked = None;
    ui.label(
        egui::RichText::new("Preset")
            .size(12.0)
            .color(palette::TEXT_MUTED),
    );
    egui::ComboBox::from_id_salt("preset")
        .selected_text(active.map_or("Custom", |index| all_profiles()[index].title))
        .width(ui.available_width())
        .show_ui(ui, |ui| {
            // The popup is its own area, so a task started while it is open doesn't disable it.
            if busy {
                ui.disable();
            }
            for (index, profile) in all_profiles().iter().enumerate() {
                if ui
                    .selectable_label(active == Some(index), profile.title)
                    .on_hover_text(profile.description)
                    .clicked()
                {
                    picked = Some(index);
                }
            }
        });
    if let Some(index) = picked
        && active != Some(index)
        && !busy
    {
        app.apply_preset(index);
    }
}

fn draw_main(app: &mut GuiApp, ui: &mut egui::Ui) {
    if let Some((text, color)) = app.status.as_ref().and_then(install_warning) {
        widgets::banner(ui, &text, color, None);
        ui.add_space(12.0);
    }
    draw_preset_banner(app, ui);

    let query = std::mem::take(&mut app.settings_search);
    if query.trim().is_empty() {
        let index = app.active_group.min(GROUPS.len() - 1);
        ui.label(theme::heading_text(GROUPS[index].title));
        ui.add_space(12.0);
        draw_rows(app, ui, index, 0..GROUPS[index].settings.len());
    } else {
        draw_search_results(app, ui, query.trim());
    }
    app.settings_search = query;
}

fn draw_preset_banner(app: &mut GuiApp, ui: &mut egui::Ui) {
    let stale = app
        .preset_change
        .as_ref()
        .is_some_and(|change| app.active_profile() != Some(change.profile));
    if stale {
        app.preset_change = None;
    }
    let Some(change) = &app.preset_change else {
        return;
    };
    if widgets::banner(ui, &change.text, palette::ACCENT_HOVER, Some("Undo")) {
        app.undo_preset();
    }
    ui.add_space(12.0);
}

fn draw_search_results(app: &mut GuiApp, ui: &mut egui::Ui, query: &str) {
    let mut any = false;
    for (index, group) in GROUPS.iter().enumerate() {
        let mut rows = (0..group.settings.len())
            .filter(|&row| group.settings[row].matches_search(query))
            .peekable();
        if rows.peek().is_none() {
            continue;
        }
        any = true;
        ui.label(
            egui::RichText::new(group.title)
                .size(13.0)
                .family(theme::family_medium())
                .color(palette::TEXT_MUTED),
        );
        ui.add_space(6.0);
        draw_rows(app, ui, index, rows);
        ui.add_space(16.0);
    }
    if !any {
        ui.label(theme::caption_text("No settings match."));
    }
}

fn draw_rows(app: &mut GuiApp, ui: &mut egui::Ui, group: usize, rows: impl Iterator<Item = usize>) {
    widgets::card()
        .inner_margin(egui::Margin::symmetric(16, 2))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            for (position, row) in rows.enumerate() {
                if position > 0 {
                    let (rect, _) = ui.allocate_exact_size(
                        egui::vec2(ui.available_width(), 1.0),
                        egui::Sense::hover(),
                    );
                    ui.painter().rect_filled(rect, 0.0, palette::BORDER_FAINT);
                }
                draw_setting(app, ui, group, row);
            }
        });
}

fn draw_setting(app: &mut GuiApp, ui: &mut egui::Ui, group: usize, row: usize) {
    let setting = &GROUPS[group].settings[row];
    let included = setting.is_included(&app.selected_patches);
    let marked = app
        .preset_change
        .as_ref()
        .is_some_and(|change| change.changes.rows_on.contains(&(group, row)));
    ui.add_space(10.0);
    ui.horizontal(|ui| {
        let mut on = included || setting.is_on(&app.selected_patches, &app.options);
        let title = egui::RichText::new(setting.title())
            .size(13.5)
            .family(theme::family_medium())
            .color(palette::TEXT);
        let response = ui
            .add_enabled(!included, egui::Checkbox::new(&mut on, title))
            .on_hover_text(setting.hover())
            .on_disabled_hover_text(setting.hover());
        if response.changed() {
            setting.set_on(on, &mut app.selected_patches, &mut app.options);
        }
        if marked {
            widgets::change_dot(ui);
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            draw_row_action(app, ui, setting, included);
        });
    });

    let on = setting.is_on(&app.selected_patches, &app.options);
    if setting.patch == PatchId::MonsterIcons {
        ui.add_space(6.0);
        ui.add_enabled_ui(on, |ui| draw_monster_icon_options(app, ui, setting));
    } else if setting.patch == PatchId::ObjectIcons {
        ui.add_space(6.0);
        ui.add_enabled_ui(on, |ui| draw_object_icon_options(app, ui, setting));
    } else if setting.sub_options().next().is_some() {
        ui.add_space(6.0);
        ui.add_enabled_ui(on && !included, |ui| draw_sub_options(app, ui, setting));
    }
    match setting.patch {
        PatchId::Camera => {
            ui.add_enabled_ui(on, |ui| draw_zoom_row(app, ui));
        }
        PatchId::Minimap => {
            ui.add_enabled_ui(on, |ui| draw_minimap_controls(app, ui));
        }
        _ => {}
    }
    ui.add_space(10.0);
}

fn draw_row_action(app: &mut GuiApp, ui: &mut egui::Ui, setting: &Setting, included: bool) {
    if included {
        ui.label(theme::caption_text("Included above"));
        return;
    }
    let lists_enabled = app.status.is_some();
    let open = |ui: &mut egui::Ui, text: &str| {
        ui.add_enabled_ui(lists_enabled, |ui| small_action(ui, text))
            .inner
    };
    match setting.patch {
        PatchId::Effects => {
            if open(ui, "Effects to keep") {
                open_effects_list(app);
            }
        }
        PatchId::MtxSoft => {
            if open(ui, "MTX to keep") {
                app.show_mtx_editor = true;
            }
            if setting.is_on(&app.selected_patches, &app.options) && app.every_mtx_kept() {
                ui.label(
                    egui::RichText::new("Every MTX is kept")
                        .size(12.0)
                        .color(palette::WARNING),
                );
            }
        }
        PatchId::ColorMods if open(ui, "Mod colors") => open_color_list(app),
        _ => {}
    }
}

fn draw_sub_options(app: &mut GuiApp, ui: &mut egui::Ui, setting: &Setting) {
    widgets::indented(ui, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 16.0;
            for option in setting.sub_options() {
                sub_option_checkbox(app, ui, setting, option);
            }
        });
    });
}

/// Each rarity keeps its checkbox and icon button together when the row wraps.
fn draw_monster_icon_options(app: &mut GuiApp, ui: &mut egui::Ui, setting: &Setting) {
    widgets::indented(ui, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 20.0;
            // The icon buttons are taller than a checkbox, so every pair shares their height.
            ui.set_row_height(24.0);
            for option in setting.sub_options() {
                let Some(rarity) = Rarity::from_key(option.key) else {
                    continue;
                };
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    sub_option_checkbox(app, ui, setting, option);
                    icon_picker::icon_button(
                        ui,
                        monster_icon_label(rarity),
                        app.monster_icons.get_mut(rarity),
                    );
                });
            }
        });
    });
}

const fn monster_icon_label(rarity: Rarity) -> &'static str {
    match rarity {
        Rarity::Normal => "Normal icon",
        Rarity::Magic => "Magic icon",
        Rarity::Rare => "Rare icon",
        Rarity::Unique => "Unique icon",
    }
}

const OBJECT_LINES: [&[ObjectKind]; 5] = [
    &[
        ObjectKind::Checkpoints,
        ObjectKind::Waypoints,
        ObjectKind::Exits,
    ],
    &[
        ObjectKind::Essences,
        ObjectKind::Strongboxes,
        ObjectKind::Shrines,
    ],
    &[
        ObjectKind::Breaches,
        ObjectKind::Abyss,
        ObjectKind::Expedition,
    ],
    &[
        ObjectKind::Delirium,
        ObjectKind::Ritual,
        ObjectKind::Supplies,
    ],
    &[ObjectKind::Quest],
];
const OBJECT_CELL: f32 = 160.0;
const ICON_BUTTON_WIDTH: f32 = 46.0;

/// Objects sit in lines of related kinds, each checkbox with its icon button in a fixed cell
/// so the buttons line up.
fn draw_object_icon_options(app: &mut GuiApp, ui: &mut egui::Ui, setting: &Setting) {
    widgets::indented(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 6.0;
        for line in OBJECT_LINES {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 12.0;
                ui.set_row_height(24.0);
                for (index, &kind) in line.iter().enumerate() {
                    let Some(option) = setting
                        .sub_options()
                        .find(|option| option.key == kind.key())
                    else {
                        continue;
                    };
                    // A nested row never wraps by itself, so a cell that can't fit starts the
                    // next one.
                    if index > 0 && ui.available_size_before_wrap().x < OBJECT_CELL {
                        ui.end_row();
                    }
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 8.0;
                        let left = ui.cursor().min.x;
                        sub_option_checkbox(app, ui, setting, option);
                        let used = ui.cursor().min.x - left;
                        ui.add_space((OBJECT_CELL - ICON_BUTTON_WIDTH - used).max(0.0));
                        icon_picker::icon_button(
                            ui,
                            object_icon_label(kind),
                            app.object_icons.get_mut(kind),
                        );
                    });
                }
            });
        }
    });
}

const fn object_icon_label(kind: ObjectKind) -> &'static str {
    match kind {
        ObjectKind::Checkpoints => "Checkpoints icon",
        ObjectKind::Waypoints => "Waypoints icon",
        ObjectKind::Exits => "Exits icon",
        ObjectKind::Essences => "Essences icon",
        ObjectKind::Strongboxes => "Strongboxes icon",
        ObjectKind::Shrines => "Shrines icon",
        ObjectKind::Breaches => "Breaches icon",
        ObjectKind::Abyss => "Abyss icon",
        ObjectKind::Expedition => "Expedition icon",
        ObjectKind::Delirium => "Delirium icon",
        ObjectKind::Ritual => "Ritual icon",
        ObjectKind::Supplies => "Supply chests icon",
        ObjectKind::Quest => "Quest objects icon",
    }
}

const GEARS_STEAM_ONLY: &str = "Steam install only.";

fn sub_option_checkbox(
    app: &mut GuiApp,
    ui: &mut egui::Ui,
    setting: &Setting,
    option: &PatchOption,
) {
    let patch = setting.patch;
    let steam_only = patch == PatchId::LoadingScreen
        && option.key == "gears"
        && app
            .status
            .as_ref()
            .is_some_and(|status| status.install_layout == InstallLayout::ContentGgpk);
    let mut enabled = !steam_only && app.options.enabled(patch, option.key);
    let label = egui::RichText::new(option.label)
        .size(12.5)
        .color(palette::TEXT_SOFT);
    let marked = app
        .preset_change
        .as_ref()
        .is_some_and(|change| change.changes.options_on.contains(&(patch, option.key)));
    let response = if steam_only {
        ui.add_enabled_ui(false, |ui| {
            widgets::marked_checkbox(ui, &mut enabled, label, option.description, marked)
        })
        .inner
        .on_disabled_hover_text(GEARS_STEAM_ONLY)
    } else {
        widgets::marked_checkbox(ui, &mut enabled, label, option.description, marked)
    };
    if response.changed() {
        setting.set_option(
            option.key,
            enabled,
            &mut app.selected_patches,
            &mut app.options,
        );
    }
}

fn draw_zoom_row(app: &mut GuiApp, ui: &mut egui::Ui) {
    ui.add_space(6.0);
    widgets::indented(ui, |ui| {
        ui.horizontal(|ui| {
            control_label(ui, "Zoom");
            ui.add(
                egui::Slider::new(&mut app.zoom, 1.2..=2.4)
                    .step_by(0.1)
                    .show_value(false),
            );
            value_label(ui, format!("{:.1}×", app.zoom));
        });
    });
}

fn draw_minimap_controls(app: &mut GuiApp, ui: &mut egui::Ui) {
    ui.add_space(6.0);
    widgets::indented(ui, |ui| {
        ui.horizontal(|ui| {
            control_label(ui, "Reveal");
            ui.add(
                egui::Slider::new(&mut app.minimap.reveal, 0.0..=1.0)
                    .step_by(0.01)
                    .show_value(false),
            )
            .on_hover_text("How strongly unexplored terrain is drawn. 100% looks fully explored.");
            value_label(ui, format!("{:.0}%", app.minimap.reveal * 100.0));
        });
        ui.horizontal(|ui| {
            control_label(ui, "Floor");
            floor_color_button(ui, &mut app.minimap.walkable)
                .on_hover_text("Fill color and opacity of walkable ground.");
            ui.add_space(12.0);
            control_label(ui, "Walls");
            wall_color_button(ui, &mut app.minimap)
                .on_hover_text("Wall color, with the brightness applied.");
            let mut brightness = app.minimap.wall_brightness();
            ui.spacing_mut().slider_width = 100.0;
            let slider = egui::Slider::new(&mut brightness, 0.0..=2.0)
                .step_by(0.01)
                .clamping(egui::SliderClamping::Never)
                .show_value(false);
            if ui
                .add(slider)
                .on_hover_text("How bright walls are drawn.")
                .changed()
            {
                app.minimap.set_wall_brightness(brightness);
            }
            value_label(ui, format!("{:.0}%", app.minimap.wall_brightness() * 100.0));
            ui.add_space(12.0);
            if app.minimap != MinimapStyle::DEFAULT && small_action(ui, "Reset") {
                app.minimap = MinimapStyle::DEFAULT;
            }
        });
    });
}

/// egui's own unmultiplied button turns any color with zero alpha into black.
fn floor_color_button(ui: &mut egui::Ui, rgba: &mut [f32; 4]) -> egui::Response {
    let id = egui::Id::unique("minimap floor color");
    // The id egui's color_edit_button_hsva gives its popup.
    close_popup_when_disabled(ui, ui.auto_id_with("popup"));
    let before = picker_hsva(ui, id, *rgba);
    let mut hsva = before;
    let response = egui::color_picker::color_edit_button_hsva(
        ui,
        &mut hsva,
        egui::color_picker::Alpha::OnlyBlend,
    );
    if let Some(color) = finish_pick(ui, id, *rgba, before, hsva) {
        *rgba = color;
    }
    response
}

/// A color button that shows the wall color with its brightness applied and edits only the color.
fn wall_color_button(ui: &mut egui::Ui, style: &mut MinimapStyle) -> egui::Response {
    use egui::color_picker::{Alpha, color_picker_hsva_2d};

    let id = egui::Id::unique("minimap wall color");
    let popup_id = ui.auto_id_with("wall color");
    close_popup_when_disabled(ui, popup_id);
    let open = egui::Popup::is_id_open(ui.ctx(), popup_id);
    let (rect, mut response) =
        ui.allocate_exact_size(ui.spacing().interact_size, egui::Sense::click());
    if ui.is_rect_visible(rect) {
        let visuals = if open {
            &ui.visuals().widgets.open
        } else {
            ui.style().interact(&response)
        };
        let rect = rect.expand(visuals.expansion);
        let [r, g, b] = style.wall_light();
        let painter = ui.painter();
        painter.rect_filled(
            rect.shrink(1.0),
            visuals.corner_radius,
            egui::Rgba::from_rgb(r, g, b),
        );
        painter.rect_stroke(
            rect,
            visuals.corner_radius,
            egui::Stroke::new(1.0, visuals.bg_fill),
            egui::StrokeKind::Inside,
        );
    }

    egui::Popup::menu(&response)
        .id(popup_id)
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
        .show(|ui| {
            ui.spacing_mut().slider_width = 275.0;
            let [r, g, b, _] = style.edge;
            let saved = [r, g, b, 1.0];
            let before = picker_hsva(ui, id, saved);
            let mut hsva = before;
            color_picker_hsva_2d(ui, &mut hsva, Alpha::Opaque);
            if let Some([r, g, b, _]) = finish_pick(ui, id, saved, before, hsva) {
                [style.edge[0], style.edge[1], style.edge[2]] = [r, g, b];
                response.mark_changed();
            }
        });
    let [r, g, b, _] = egui::Color32::from(egui::Rgba::from_rgb(
        style.edge[0],
        style.edge[1],
        style.edge[2],
    ))
    .to_srgba_unmultiplied();
    response.widget_info(|| {
        let mut info = egui::WidgetInfo::labeled(
            egui::accesskit::Role::ColorWell,
            ui.is_enabled(),
            "Wall color",
        );
        info.current_text_value = Some(format!("#{r:02x}{g:02x}{b:02x}"));
        info
    });
    response
}

/// egui shows a popup in its own area, so a disabled row would still leave it editable.
fn close_popup_when_disabled(ui: &egui::Ui, popup_id: egui::Id) {
    if !ui.is_enabled() && egui::Popup::is_id_open(ui.ctx(), popup_id) {
        egui::Popup::close_id(ui.ctx(), popup_id);
    }
}

/// Hsva from a gray or black color loses its hue, so pickers keep their own copy between frames.
fn picker_hsva(ui: &egui::Ui, id: egui::Id, rgba: [f32; 4]) -> egui::ecolor::Hsva {
    let [r, g, b, a] = rgba;
    ui.data(|data| data.get_temp::<egui::ecolor::Hsva>(id))
        .filter(|hsva| hsva.to_rgba_unmultiplied().map(f32::to_bits) == rgba.map(f32::to_bits))
        .unwrap_or_else(|| egui::ecolor::Hsva::from_rgba_unmultiplied(r, g, b, a))
}

/// Returns the picked color only for a real edit and keeps the picker's Hsva for the next frame.
fn finish_pick(
    ui: &egui::Ui,
    id: egui::Id,
    saved: [f32; 4],
    before: egui::ecolor::Hsva,
    after: egui::ecolor::Hsva,
) -> Option<[f32; 4]> {
    let (picked, color) = picked_color(saved, before, after)?;
    ui.data_mut(|data| data.insert_temp(id, picked));
    Some(color)
}

/// Only a change beyond egui's per-frame gamma round trip of v counts. Untouched parts keep their saved values.
fn picked_color(
    saved: [f32; 4],
    before: egui::ecolor::Hsva,
    after: egui::ecolor::Hsva,
) -> Option<(egui::ecolor::Hsva, [f32; 4])> {
    let untouched = egui::ecolor::Hsva::from(egui::ecolor::HsvaGamma::from(before));
    let v = if after.v.to_bits() == untouched.v.to_bits() {
        before.v
    } else {
        after.v
    };
    let picked = egui::ecolor::Hsva { v, ..after };
    if picked == before {
        return None;
    }
    let hsv = |hsva: egui::ecolor::Hsva| [hsva.h, hsva.s, hsva.v].map(f32::to_bits);
    let [r, g, b, _] = if hsv(picked) == hsv(before) {
        saved
    } else {
        picked.to_rgba_unmultiplied()
    };
    Some((picked, [r, g, b, picked.a]))
}

fn value_label(ui: &mut egui::Ui, text: String) {
    let width = ui
        .label(
            egui::RichText::new(text)
                .size(12.5)
                .monospace()
                .color(palette::ACCENT),
        )
        .rect
        .width();
    ui.add_space((40.0 - width).max(0.0));
}

fn control_label(ui: &mut egui::Ui, text: &str) {
    ui.add_sized(
        [44.0, 18.0],
        egui::Label::new(
            egui::RichText::new(text)
                .size(12.0)
                .color(palette::TEXT_FAINT),
        ),
    );
}

fn draw_footer(app: &mut GuiApp, ui: &mut egui::Ui) {
    egui::Panel::bottom("footer")
        .frame(
            egui::Frame::new()
                .fill(palette::BG_CARD)
                .stroke(egui::Stroke::new(1.0, palette::BORDER_FAINT))
                .inner_margin(egui::Margin::symmetric(20, 12)),
        )
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                let busy = app.is_busy();
                let found = app.status.is_some();
                let missing_backup = app
                    .status
                    .as_ref()
                    .filter(|status| status.patch_state == PatchState::PatchedMissingBackup)
                    .map(|status| status.install_layout);
                let other_tool = app
                    .status
                    .as_ref()
                    .filter(|status| status.patch_state == PatchState::ForeignEdit)
                    .map(|status| repair_steps(status.install_layout));
                let can_restore = app
                    .status
                    .as_ref()
                    .is_some_and(|status| status.patch_state.can_restore());

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let loading = app.catalogs_loading();
                    let other_install = app
                        .status
                        .as_ref()
                        .is_some_and(|status| status.patch_state == PatchState::OtherInstallBackup);
                    let apply = ui
                        .add_enabled(
                            found
                                && missing_backup.is_none()
                                && other_tool.is_none()
                                && !other_install
                                && !busy
                                && !loading,
                            widgets::primary_button("Apply"),
                        )
                        .on_disabled_hover_text(if busy {
                            "Working…"
                        } else if !found {
                            "Pick the game folder first."
                        } else if let Some(layout) = missing_backup {
                            repair_steps(layout)
                        } else if let Some(hint) = other_tool {
                            hint
                        } else if other_install {
                            "Restore the install that owns the backup first."
                        } else {
                            "Loading game data…"
                        });
                    if apply.clicked() {
                        match app.patch_request() {
                            Ok(_) => app.confirm_apply = true,
                            Err(err) => app.set_message(err, MessageKind::Error),
                        }
                    }
                    let restore = ui.add_enabled(
                        can_restore && !busy && !loading,
                        widgets::secondary_button("Restore"),
                    );
                    let restore = if can_restore && loading {
                        restore.on_disabled_hover_text("Loading game data…")
                    } else if let Some(hint) = other_tool {
                        restore.on_disabled_hover_text(hint)
                    } else {
                        restore
                    };
                    if restore.clicked() {
                        app.confirm_restore = true;
                    }

                    ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                        if busy {
                            ui.add(egui::Spinner::new().color(palette::ACCENT));
                        } else {
                            let (rect, _) =
                                ui.allocate_exact_size(egui::vec2(8.0, 8.0), egui::Sense::hover());
                            ui.painter().circle_filled(
                                rect.center(),
                                4.0,
                                message_color(app.message_kind),
                            );
                        }
                        ui.add(
                            egui::Label::new(
                                egui::RichText::new(&app.message)
                                    .size(12.5)
                                    .color(message_color(app.message_kind)),
                            )
                            .truncate(),
                        )
                        .on_hover_text(&app.message);
                    });
                });
            });
        });
}

fn message_color(kind: MessageKind) -> egui::Color32 {
    match kind {
        MessageKind::Info => palette::TEXT_MUTED,
        MessageKind::Success => palette::SUCCESS,
        MessageKind::Error => palette::ERROR,
    }
}

fn draw_modals(app: &mut GuiApp, ctx: &egui::Context) {
    if app.confirm_apply {
        let close = confirm_modal(ctx, "confirm_apply", |ui| {
            draw_apply_summary(app, ui);
            ui.add_space(14.0);
            widgets::button_row(ui, |ui| {
                if ui.add(widgets::primary_button("Apply")).clicked() {
                    app.confirm_apply = false;
                    if is_game_running(app.status.as_ref().map(|status| status.game_dir.as_path()))
                    {
                        app.show_game_running_dialog = true;
                    } else {
                        match app.patch_request() {
                            Ok(request) => app.spawn_apply(request),
                            Err(err) => app.set_message(err, MessageKind::Error),
                        }
                    }
                }
                if ui.add(widgets::secondary_button("Cancel")).clicked() {
                    app.confirm_apply = false;
                }
            });
        });
        if close {
            app.confirm_apply = false;
        }
    }

    if app.confirm_restore {
        let backup = app
            .status
            .as_ref()
            .map(|status| display_path(&status.backup_path));
        let close = confirm_modal(ctx, "confirm_restore", |ui| {
            ui.label(theme::heading_text("Restore original files?"));
            ui.add_space(6.0);
            ui.label(
                egui::RichText::new("Every patched file is restored from the backup.")
                    .color(palette::TEXT_MUTED),
            );
            if let Some(backup) = &backup {
                ui.add_space(4.0);
                ui.label(
                    egui::RichText::new(backup)
                        .size(11.5)
                        .monospace()
                        .color(palette::TEXT_FAINT),
                );
            }
            ui.add_space(12.0);
            widgets::button_row(ui, |ui| {
                if ui.add(widgets::danger_button("Restore")).clicked() {
                    app.confirm_restore = false;
                    if is_game_running(app.status.as_ref().map(|status| status.game_dir.as_path()))
                    {
                        app.show_game_running_dialog = true;
                    } else {
                        app.spawn_restore();
                    }
                }
                if ui.add(widgets::secondary_button("Cancel")).clicked() {
                    app.confirm_restore = false;
                }
            });
        });
        if close {
            app.confirm_restore = false;
        }
    }

    if app.show_color_editor {
        editors::draw_color_editor(app, ctx);
    }

    if app.show_effects_editor {
        editors::draw_effects_editor(app, ctx);
    }

    if app.show_mtx_editor {
        editors::draw_mtx_editor(app, ctx);
    }

    if app.show_game_running_dialog {
        let close = confirm_modal(ctx, "game_running", |ui| {
            ui.label(
                egui::RichText::new("Path of Exile 2 is running")
                    .size(15.0)
                    .family(theme::family_semibold())
                    .color(palette::WARNING),
            );
            ui.add_space(6.0);
            ui.label(
                egui::RichText::new(
                    "Close the game completely, not just minimized to the tray, then try again.",
                )
                .color(palette::TEXT_MUTED),
            );
            ui.add_space(12.0);
            widgets::button_row(ui, |ui| {
                if ui.add(widgets::primary_button("OK")).clicked() {
                    app.show_game_running_dialog = false;
                }
            });
        });
        if close {
            app.show_game_running_dialog = false;
        }
    }
}

fn draw_apply_summary(app: &GuiApp, ui: &mut egui::Ui) {
    let (selected, options) = (&app.selected_patches, &app.options);
    let counts: [usize; GROUPS.len()] =
        std::array::from_fn(|index| settings::group_on_count(&GROUPS[index], selected, options));
    let total: usize = counts.iter().sum();
    ui.label(theme::heading_text(&apply_heading(total)));
    ui.add_space(6.0);
    let note = if app.status.as_ref().is_some_and(|status| {
        matches!(
            status.patch_state,
            PatchState::Patched | PatchState::PatchDamaged
        )
    }) {
        "This replaces the current patch."
    } else {
        "The game files are backed up first."
    };
    ui.label(egui::RichText::new(note).color(palette::TEXT_MUTED));
    ui.add_space(12.0);
    egui::Frame::new()
        .fill(widgets::tinted(palette::BG_ELEVATED, 140))
        .stroke(egui::Stroke::new(1.0, palette::BORDER_FAINT))
        .corner_radius(8)
        .inner_margin(4)
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            for (group, &count) in GROUPS.iter().zip(&counts) {
                if count == 0 {
                    continue;
                }
                let names =
                    || settings::group_on_settings(group, selected, options).map(Setting::title);
                let accessible = || {
                    let mut text = format!("{}, {count}:", group.title);
                    for name in names() {
                        text.push(' ');
                        text.push_str(name);
                        text.push(',');
                    }
                    text.pop();
                    text
                };
                let list = |ui: &mut egui::Ui| {
                    for name in names() {
                        ui.label(name);
                    }
                };
                let response = widgets::summary_row(ui, group.title, count, accessible);
                if response.has_focus() {
                    response.show_tooltip_ui(list);
                } else {
                    response.on_hover_ui(list);
                }
            }
        });
}

fn apply_heading(total: usize) -> String {
    let plural = if total == 1 { "" } else { "s" };
    format!("Apply {total} setting{plural}?")
}

/// Returns true when the modal should close (Esc or backdrop click).
fn confirm_modal(ctx: &egui::Context, id: &str, add_contents: impl FnOnce(&mut egui::Ui)) -> bool {
    egui::Modal::new(egui::Id::unique(id))
        .frame(widgets::card().inner_margin(20))
        .backdrop_color(egui::Color32::from_black_alpha(140))
        .show(ctx, |ui| {
            ui.set_max_width(400.0);
            add_contents(ui);
        })
        .should_close()
}

fn patch_state_pill(state: PatchState) -> (&'static str, egui::Color32) {
    match state {
        PatchState::Clean => ("Not patched", palette::NEUTRAL),
        PatchState::Patched => ("Patched", palette::SUCCESS),
        PatchState::PatchDamaged => ("Patch damaged", palette::WARNING),
        PatchState::StaleBackup => ("Old backup", palette::WARNING),
        PatchState::PatchedMissingBackup => ("Backup missing", palette::ERROR),
        PatchState::OtherInstallBackup => ("Other install", palette::WARNING),
        PatchState::ForeignEdit => ("Other tool", palette::WARNING),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn picker_round_trip_alone_is_not_an_edit() {
        use egui::ecolor::{Hsva, HsvaGamma};
        let saved = [0.12345, 0.2, 0.9, 0.4];
        let before = Hsva::from_rgba_unmultiplied(0.12345, 0.2, 0.9, 0.4);
        let untouched = Hsva::from(HsvaGamma::from(before));
        assert_eq!(picked_color(saved, before, before), None);
        assert_eq!(picked_color(saved, before, untouched), None);

        let (_, color) = picked_color(
            saved,
            before,
            Hsva {
                a: 0.5,
                ..untouched
            },
        )
        .unwrap();
        assert_eq!(
            color.map(f32::to_bits),
            [0.12345, 0.2, 0.9, 0.5].map(f32::to_bits)
        );
    }

    #[test]
    fn picker_hue_edit_on_gray_keeps_the_gray() {
        use egui::ecolor::{Hsva, HsvaGamma};
        let saved = [0.12345, 0.12345, 0.12345, 1.0];
        let before = Hsva::from_rgba_unmultiplied(0.12345, 0.12345, 0.12345, 1.0);
        let untouched = Hsva::from(HsvaGamma::from(before));
        let (picked, color) = picked_color(
            saved,
            before,
            Hsva {
                h: 0.6,
                ..untouched
            },
        )
        .unwrap();
        assert_eq!(picked.h, 0.6);
        assert_eq!(color.map(f32::to_bits), saved.map(f32::to_bits));
    }

    #[test]
    fn picker_keeps_tiny_edits() {
        use egui::ecolor::Hsva;
        let saved = [0.010, 0.0, 0.0, 1.0];
        let before = Hsva::from_rgba_unmultiplied(0.010, 0.0, 0.0, 1.0);
        let (_, color) = picked_color(
            saved,
            before,
            Hsva {
                v: 0.010_005,
                ..before
            },
        )
        .unwrap();
        assert!((color[0] - 0.010_005).abs() < 1e-9, "{color:?}");
    }

    #[test]
    fn count_label_pluralizes() {
        use super::widgets::count_label;
        assert_eq!(count_label(0, "skill"), "0 skills");
        assert_eq!(count_label(1, "skill"), "1 skill");
        assert_eq!(count_label(2, "monster"), "2 monsters");
        assert_eq!(count_label(1, "other"), "1 other");
        assert_eq!(count_label(2, "other"), "2 others");
    }

    fn render(app: &mut GuiApp) {
        let ctx = egui::Context::default();
        theme::install_fonts(&ctx);
        ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(980.0, 680.0),
                )),
                ..Default::default()
            },
            |ui| draw(app, ui),
        )
        .drop_without_applying_deltas();
    }

    #[test]
    fn every_group_and_search_result_renders() {
        let mut app = GuiApp {
            selected_patches: tiny_poe2smoother::patches::all_patches()
                .iter()
                .map(|patch| patch.id)
                .collect(),
            ..GuiApp::default()
        };
        for index in 0..GROUPS.len() {
            app.active_group = index;
            render(&mut app);
        }
        app.settings_search = "fog".to_string();
        render(&mut app);
        assert_eq!(app.settings_search, "fog");
    }

    #[test]
    fn apply_summary_skips_included_sound_rows() {
        let app = GuiApp {
            selected_patches: HashSet::from([
                PatchId::DisableSounds,
                PatchId::SkillSounds,
                PatchId::Camera,
            ]),
            ..GuiApp::default()
        };
        let rows: Vec<(&str, Vec<&str>)> = GROUPS
            .iter()
            .map(|group| {
                let titles =
                    settings::group_on_settings(group, &app.selected_patches, &app.options)
                        .map(Setting::title)
                        .collect();
                (group.title, titles)
            })
            .filter(|(_, titles): &(&str, Vec<&str>)| !titles.is_empty())
            .collect();
        assert_eq!(
            rows,
            [
                ("Map and camera", vec!["Zoom out farther"]),
                ("Sound", vec!["Mute all effect sounds"]),
            ]
        );
        assert_eq!(apply_heading(1), "Apply 1 setting?");
        assert_eq!(apply_heading(12), "Apply 12 settings?");
    }
}
