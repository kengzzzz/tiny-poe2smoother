use eframe::egui;
use std::sync::Arc;
use tiny_poe2smoother::patches::{
    ColorModEntry, EffectLevel, PRESET_COLORS, PatchId, default_color_mods,
};

use super::settings;
use super::theme::{self, palette};
use super::widgets::{self, count_label, small_action};
use crate::{ColorRowRef, EffectsEditorTab, GuiApp};

pub(super) const COLOR_ROW_HEIGHT: f32 = 26.0;
/// Card margins and strokes, the gap and button row under every list, and room to the window edge.
const DIALOG_RESERVED_HEIGHT: f32 = 2.0 * 21.0 + 6.0 + 10.0 + 34.0 + 2.0 * 12.0;
/// A list dialog's height from its top to the end of its list on a tall window. It gives the
/// effects lists 380 under their tabs, search and header.
const DIALOG_MAX_BODY_HEIGHT: f32 = 508.0;

pub fn draw_color_editor(app: &mut GuiApp, ctx: &egui::Context) {
    let modal = egui::Modal::new(egui::Id::unique("color_mods_editor"))
        .frame(widgets::card().inner_margin(20))
        .backdrop_color(egui::Color32::from_black_alpha(140))
        .show(ctx, |ui| {
            ui.set_width(640.0);
            ui.label(theme::heading_text("Mod colors"));
            ui.add_space(8.0);
            let off = !app.selected_patches.contains(&PatchId::ColorMods);
            off_banner(app, ui, PatchId::ColorMods, off);
            ui.add(
                egui::TextEdit::singleline(&mut app.color_search)
                    .hint_text("Search mods")
                    .desired_width(f32::INFINITY)
                    .margin(egui::Margin::symmetric(10, 8)),
            )
            .on_hover_text(SEARCH_HELP);
            ui.add_space(6.0);
            if app.catalog_task.is_some() {
                ui.horizontal(|ui| {
                    ui.add(egui::Spinner::new().color(palette::ACCENT));
                    ui.label(theme::caption_text("Loading mod catalog from game files…"));
                });
                ui.add_space(4.0);
            } else if let Some(error) = &app.catalog_error {
                if catalog_error_row(ui, "Mod catalog", error, "") {
                    app.catalog_error = None;
                    app.ensure_catalog_loading();
                }
                ui.add_space(4.0);
            }

            app.refresh_color_filter();
            let row_count = app.color_filter_rows.len();
            let colored = app.color_mods.iter().filter(|entry| entry.enabled).count();
            ui.label(theme::caption_text(&format!("{colored} colored")));
            ui.add_space(4.0);
            egui::ScrollArea::vertical()
                .max_height(list_max_height(ui))
                .auto_shrink([false, false])
                .show_rows(ui, COLOR_ROW_HEIGHT, row_count, |ui, range| {
                    for i in range {
                        let row = app.color_filter_rows[i];
                        draw_color_mod_list_row(app, ui, row);
                    }
                });

            ui.add_space(10.0);
            widgets::button_row(ui, |ui| {
                if ui.add(widgets::primary_button("Close")).clicked() {
                    app.show_color_editor = false;
                }
                if ui.add(widgets::secondary_button("Reset colors")).clicked() {
                    app.color_mods = default_color_mods();
                    app.color_filter_key = None;
                }
            });
        })
        .should_close();
    if modal {
        app.show_color_editor = false;
    }
}

fn draw_color_mod_list_row(app: &mut GuiApp, ui: &mut egui::Ui, row: ColorRowRef) {
    match row {
        ColorRowRef::Config(idx) => {
            let text = app
                .catalog_text(&app.color_mods[idx].stat_id)
                .map(str::to_string);
            color_row_ui(ui, &mut app.color_mods[idx], text.as_deref());
        }
        ColorRowRef::Catalog(idx) => {
            // Not configured yet. Any interaction promotes it into the config as enabled.
            let Some(catalog) = &app.stat_catalog else {
                return;
            };
            let catalog_row = &catalog[idx];
            let mut entry = ColorModEntry {
                stat_id: catalog_row.stat_id.clone(),
                color: PRESET_COLORS[0].1,
                enabled: false,
            };
            let text = (!catalog_row.text.is_empty()).then(|| catalog_row.text.clone());
            if color_row_ui(ui, &mut entry, text.as_deref()) {
                entry.enabled = true;
                app.color_mods.push(entry);
            }
        }
    }
}

/// Returns true when the user changed anything.
fn color_row_ui(ui: &mut egui::Ui, entry: &mut ColorModEntry, text: Option<&str>) -> bool {
    let mut changed = false;
    ui.allocate_ui_with_layout(
        egui::vec2(ui.available_width(), COLOR_ROW_HEIGHT),
        egui::Layout::left_to_right(egui::Align::Center),
        |ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            changed |= ui.checkbox(&mut entry.enabled, "").changed();
            for (name, color) in PRESET_COLORS {
                let selected = entry.color == color;
                let swatch = widgets::color_swatch(
                    ui,
                    egui::Color32::from_rgb(color[0], color[1], color[2]),
                    selected,
                )
                .on_hover_text(name);
                if swatch.clicked() && !selected {
                    entry.color = color;
                    changed = true;
                }
            }
            changed |= ui.color_edit_button_srgb(&mut entry.color).changed();
            ui.add_space(4.0);
            // Fall back to the stat id while the catalog has no text. Truncate so rows never widen.
            let display = text.unwrap_or(&entry.stat_id);
            ui.add(
                egui::Label::new(
                    egui::RichText::new(display)
                        .size(11.5)
                        .color(if entry.enabled {
                            palette::TEXT
                        } else {
                            palette::TEXT_MUTED
                        }),
                )
                .truncate(),
            )
            .on_hover_text(&entry.stat_id);
        },
    );
    changed
}

const EFFECTS_SKILLS_DESCRIPTION: &str =
    "Checked skills keep their original look. The rest are toned down.";
const EFFECTS_MONSTERS_DESCRIPTION: &str = "Checked monsters keep their original look. Effects they share \
     stay original for every monster that uses them. Monsters not listed stay toned down.";
const EFFECTS_OTHERS_DESCRIPTION: &str = "Effects shared by several skills or monsters. Keeping one keeps it \
     for everything that uses it, including its particles with Remove all particles on.";
const MTX_DESCRIPTION: &str = "Checked MTX keep their original look. A kept MTX also keeps the files \
     it uses, even with other settings on.";
const SEARCH_HELP: &str =
    "Every word must match. Use \"quotes\" for a phrase, ! to exclude, and | for either word.";

pub fn draw_effects_editor(app: &mut GuiApp, ctx: &egui::Context) {
    app.invalidate_effect_catalogs_if_stale();
    let modal = egui::Modal::new(egui::Id::unique("effects_editor"))
        .frame(widgets::card().inner_margin(20))
        .backdrop_color(egui::Color32::from_black_alpha(140))
        .show(ctx, |ui| {
            ui.set_width(640.0);
            ui.horizontal(|ui| {
                ui.label(theme::heading_text("Effects to keep"));
                ui.add_space(8.0);
                for (tab, label, hover) in [
                    (
                        EffectsEditorTab::Skills,
                        "Skills",
                        EFFECTS_SKILLS_DESCRIPTION,
                    ),
                    (
                        EffectsEditorTab::Monsters,
                        "Monsters",
                        EFFECTS_MONSTERS_DESCRIPTION,
                    ),
                    (
                        EffectsEditorTab::Others,
                        "Shared effects",
                        EFFECTS_OTHERS_DESCRIPTION,
                    ),
                ] {
                    let active = app.effects_editor_tab == tab;
                    if ui
                        .add(widgets::chip(label, active))
                        .on_hover_text(hover)
                        .clicked()
                        && !active
                    {
                        app.effects_editor_tab = tab;
                        app.ensure_active_effects_tab_loading();
                    }
                }
            });
            ui.add_space(8.0);
            let off = !app.effects_editor_accessible();
            off_banner(app, ui, PatchId::Effects, off);
            match app.effects_editor_tab {
                EffectsEditorTab::Skills => draw_effects_skills_tab(app, ui),
                EffectsEditorTab::Monsters => draw_effects_monsters_tab(app, ui),
                EffectsEditorTab::Others => draw_effects_others_tab(app, ui),
            }
        })
        .should_close();
    if modal {
        app.show_effects_editor = false;
    }
}

fn draw_effects_skills_tab(app: &mut GuiApp, ui: &mut egui::Ui) {
    ui.add(
        egui::TextEdit::singleline(&mut app.effects_search)
            .id_salt("effects_skills_search")
            .hint_text("Search skills")
            .desired_width(f32::INFINITY)
            .margin(egui::Margin::symmetric(10, 8)),
    )
    .on_hover_text(SEARCH_HELP);
    ui.add_space(6.0);
    if app.effect_catalog_task.is_some() {
        ui.horizontal(|ui| {
            ui.add(egui::Spinner::new().color(palette::ACCENT));
            ui.label(theme::caption_text("Loading skill list from game files…"));
        });
        ui.add_space(4.0);
    } else if let Some(error) = &app.effect_catalog_error {
        if catalog_error_row(ui, "Skill list", error, "") {
            app.effect_catalog_error = None;
            app.ensure_effect_catalog_loading();
        }
        ui.add_space(4.0);
    }

    if app.other_catalog_task.is_some() {
        ui.horizontal(|ui| {
            ui.add(egui::Spinner::new().color(palette::ACCENT));
            ui.label(theme::caption_text(
                "Loading shared effects for cross-tab preservation…",
            ));
        });
        ui.add_space(4.0);
    } else if app.effect_catalog.is_some()
        && app.other_catalog.is_none()
        && let Some(error) = &app.other_catalog_error
    {
        let note = ". Reductions that need them stay pending.";
        if catalog_error_row(ui, "Shared effects", error, note) {
            app.other_catalog_error = None;
            app.ensure_other_effect_catalog_loading();
        }
        ui.add_space(4.0);
    }

    app.refresh_effects_filter();
    let row_count = app.effects_filter_rows.len();
    let catalog = app.effect_catalog.as_deref().unwrap_or_default();
    let can_bulk_reduce = app.can_reduce_effect_folder_set(
        app.effects_filter_rows
            .iter()
            .flat_map(|&idx| &catalog[idx].folders),
    );
    let kept = app.kept_original_effect_skill_count();
    draw_effects_list_header(
        ui,
        |ui| {
            ui.label(theme::caption_text(&shown_kept(row_count, kept)));
        },
        |_| {},
    );
    if !can_bulk_reduce && row_count > 0 {
        ui.label(theme::caption_text(
            "Waiting for the skill and shared lists to keep sibling visuals. Reducing stays pending.",
        ));
    }
    ui.add_space(4.0);
    // Per-tab salt, or the lists would share one scroll offset.
    egui::ScrollArea::vertical()
        .id_salt("effects_skills_list")
        .max_height(list_max_height(ui))
        .auto_shrink([false, false])
        .show_rows(ui, COLOR_ROW_HEIGHT, row_count, |ui, range| {
            for i in range {
                let idx = app.effects_filter_rows[i];
                draw_effect_skill_row(app, ui, idx);
            }
        });

    ui.add_space(10.0);
    widgets::button_row(ui, |ui| {
        if ui.add(widgets::primary_button("Close")).clicked() {
            app.show_effects_editor = false;
        }
        ui.add_enabled_ui(row_count > 0, |ui| {
            ui.add_enabled_ui(can_bulk_reduce, |ui| {
                if ui.add(widgets::secondary_button("Reduce shown")).clicked() {
                    app.apply_effect_level_to_filtered_rows(EffectLevel::Reduced);
                }
            });
            if ui.add(widgets::secondary_button("Keep shown")).clicked() {
                app.apply_effect_level_to_filtered_rows(EffectLevel::Full);
            }
        });
    });
}

/// Reducing under an inherited parent expands it first.
fn draw_effect_skill_row(app: &mut GuiApp, ui: &mut egui::Ui, idx: usize) {
    let Some(catalog) = &app.effect_catalog else {
        return;
    };
    let row = &catalog[idx];
    let level = app.effect_level_for_folders(&row.folders);
    let reducible = app.can_reduce_effect_folders(&row.folders);
    let mixed = level.is_none();
    // A mixed row starts checked, so a click reduces it.
    let mut kept = level != Some(EffectLevel::Reduced);
    let blocked = level != Some(EffectLevel::Reduced) && !reducible;
    let hover = row_hover(&row.hover, blocked);
    let changed = ui
        .allocate_ui_with_layout(
            egui::vec2(ui.available_width(), COLOR_ROW_HEIGHT),
            egui::Layout::left_to_right(egui::Align::Center),
            |ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                let toggle = ui.add_enabled_ui(!blocked, |ui| {
                    ui.add(egui::Checkbox::without_text(&mut kept).indeterminate(mixed))
                });
                let toggle = toggle.inner;
                ui.add_space(4.0);
                ui.add(
                    egui::Label::new(egui::RichText::new(&row.display).size(11.5).color(
                        if level == Some(EffectLevel::Reduced) {
                            palette::TEXT_MUTED
                        } else {
                            palette::TEXT
                        },
                    ))
                    .truncate(),
                )
                .on_hover_text(hover.clone());
                toggle.on_hover_text(hover).changed()
            },
        )
        .inner;
    if changed {
        let folders = row.folders.clone();
        let new_level = if kept {
            EffectLevel::Full
        } else {
            EffectLevel::Reduced
        };
        app.set_skill_folders_level(&folders, new_level);
    }
}

fn draw_effects_others_tab(app: &mut GuiApp, ui: &mut egui::Ui) {
    ui.add(
        egui::TextEdit::singleline(&mut app.others_search)
            .id_salt("effects_others_search")
            .hint_text("Search shared effects")
            .desired_width(f32::INFINITY)
            .margin(egui::Margin::symmetric(10, 8)),
    )
    .on_hover_text(SEARCH_HELP);
    ui.add_space(6.0);
    if app.other_catalog_task.is_some() {
        ui.horizontal(|ui| {
            ui.add(egui::Spinner::new().color(palette::ACCENT));
            ui.label(theme::caption_text(
                "Loading shared effects list from game files…",
            ));
        });
        ui.add_space(4.0);
    } else if let Some(error) = &app.other_catalog_error {
        if catalog_error_row(ui, "Shared effects list", error, "") {
            app.other_catalog_error = None;
            app.ensure_other_effect_catalog_loading();
        }
        ui.add_space(4.0);
    }

    if app.effect_catalog_task.is_some() {
        ui.horizontal(|ui| {
            ui.add(egui::Spinner::new().color(palette::ACCENT));
            ui.label(theme::caption_text(
                "Loading skill list for cross-tab preservation…",
            ));
        });
        ui.add_space(4.0);
    } else if app.other_catalog.is_some()
        && app.effect_catalog.is_none()
        && let Some(error) = &app.effect_catalog_error
    {
        let note = ". Reductions that need it stay pending.";
        if catalog_error_row(ui, "Skill list", error, note) {
            app.effect_catalog_error = None;
            app.ensure_effect_catalog_loading();
        }
        ui.add_space(4.0);
    }

    app.refresh_others_filter();
    let row_count = app.others_filter_rows.len();
    let catalog = app.other_catalog.as_deref().unwrap_or_default();
    let can_bulk_reduce = app.can_reduce_effect_folder_set(
        app.others_filter_rows
            .iter()
            .map(|&idx| &catalog[idx].folder),
    );
    let kept = app.kept_original_other_effect_count();
    draw_effects_list_header(
        ui,
        |ui| {
            ui.label(theme::caption_text(&shown_kept(row_count, kept)));
        },
        |_| {},
    );
    if !can_bulk_reduce && row_count > 0 {
        ui.label(theme::caption_text(
            "Waiting for the skill and shared lists to keep sibling visuals. Reducing stays pending.",
        ));
    }
    ui.add_space(4.0);
    // Per-tab salt, or the lists would share one scroll offset.
    egui::ScrollArea::vertical()
        .id_salt("effects_others_list")
        .max_height(list_max_height(ui))
        .auto_shrink([false, false])
        .show_rows(ui, COLOR_ROW_HEIGHT, row_count, |ui, range| {
            for i in range {
                let idx = app.others_filter_rows[i];
                draw_other_effect_row(app, ui, idx);
            }
        });

    ui.add_space(10.0);
    widgets::button_row(ui, |ui| {
        if ui.add(widgets::primary_button("Close")).clicked() {
            app.show_effects_editor = false;
        }
        ui.add_enabled_ui(row_count > 0, |ui| {
            ui.add_enabled_ui(can_bulk_reduce, |ui| {
                if ui.add(widgets::secondary_button("Reduce shown")).clicked() {
                    app.apply_other_effect_level_to_filtered_rows(EffectLevel::Reduced);
                }
            });
            if ui.add(widgets::secondary_button("Keep shown")).clicked() {
                app.apply_other_effect_level_to_filtered_rows(EffectLevel::Full);
            }
        });
    });
}

/// Reducing under an inherited parent expands it first so siblings stay Full.
fn draw_other_effect_row(app: &mut GuiApp, ui: &mut egui::Ui, idx: usize) {
    let Some(catalog) = &app.other_catalog else {
        return;
    };
    let row = &catalog[idx];
    let level = app.other_effect_level(&row.folder);
    let reducible = app.can_reduce_effect_folders(std::slice::from_ref(&row.folder));
    let mut kept = level == EffectLevel::Full;
    let blocked = level == EffectLevel::Full && !reducible;
    let hover = row_hover(&row.hover, blocked);
    let changed = ui
        .allocate_ui_with_layout(
            egui::vec2(ui.available_width(), COLOR_ROW_HEIGHT),
            egui::Layout::left_to_right(egui::Align::Center),
            |ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                let toggle = ui.add_enabled_ui(!blocked, |ui| {
                    ui.add(egui::Checkbox::without_text(&mut kept))
                });
                let toggle = toggle.inner;
                ui.add_space(4.0);
                ui.add(
                    egui::Label::new(egui::RichText::new(&row.display).size(11.5).color(
                        if level == EffectLevel::Reduced {
                            palette::TEXT_MUTED
                        } else {
                            palette::TEXT
                        },
                    ))
                    .truncate(),
                )
                .on_hover_text(hover.clone());
                toggle.on_hover_text(hover).changed()
            },
        )
        .inner;
    if changed {
        let folder = row.folder.clone();
        let new_level = if kept {
            EffectLevel::Full
        } else {
            EffectLevel::Reduced
        };
        app.set_other_effect_level(&folder, new_level);
    }
}

fn draw_effects_monsters_tab(app: &mut GuiApp, ui: &mut egui::Ui) {
    ui.add(
        egui::TextEdit::singleline(&mut app.monsters_search)
            .id_salt("effects_monsters_search")
            .hint_text("Search monsters")
            .desired_width(f32::INFINITY)
            .margin(egui::Margin::symmetric(10, 8)),
    )
    .on_hover_text(SEARCH_HELP);
    ui.add_space(6.0);
    if app.monster_catalog_task.is_some() {
        ui.horizontal(|ui| {
            ui.add(egui::Spinner::new().color(palette::ACCENT));
            ui.label(theme::caption_text(
                "Loading monster list from game files… (first open takes a moment)",
            ));
        });
        ui.add_space(4.0);
    } else if let Some(error) = &app.monster_catalog_error {
        if catalog_error_row(ui, "Monster list", error, "") {
            app.monster_catalog_error = None;
            app.ensure_monster_catalog_loading();
        }
        ui.add_space(4.0);
    }

    let unnamed_rows = app.unnamed_monster_row_count();
    let overridden = app.overridden_unnamed_monster_row_count();
    let show_unnamed = std::cell::Cell::new(app.show_unnamed_monsters);
    let (row_count, ()) = draw_effects_list_header(
        ui,
        |ui| {
            // The right side renders first, so this frame's filter and count see the change.
            app.show_unnamed_monsters = show_unnamed.get();
            app.refresh_monsters_filter();
            let row_count = app.monsters_filter_rows.len();
            let kept = app.kept_original_monster_count();
            ui.label(theme::caption_text(&shown_kept(row_count, kept)));
            row_count
        },
        |ui| {
            if unnamed_rows > 0 {
                // Own ID space, since the Skills tab puts widgets at the same position.
                let mut show = show_unnamed.get();
                ui.push_id("effects_monsters_show_unnamed", |ui| {
                    ui.checkbox(
                        &mut show,
                        egui::RichText::new(format!("Show unnamed ({unnamed_rows})")).size(11.5),
                    )
                    .on_hover_text(
                        "Internal rows with no in-game name. While hidden, rows keeping \
                         original visuals are still counted here.",
                    );
                });
                if !show && overridden > 0 {
                    if small_action(ui, "Show") {
                        show = true;
                    }
                    ui.label(theme::caption_text(&format!(
                        "{} keeping original visuals hidden",
                        count_label(overridden, "unnamed row")
                    )));
                }
                show_unnamed.set(show);
            }
        },
    );
    ui.add_space(4.0);
    egui::ScrollArea::vertical()
        .id_salt("effects_monsters_list")
        .max_height(list_max_height(ui))
        .auto_shrink([false, false])
        .show_rows(ui, COLOR_ROW_HEIGHT, row_count, |ui, range| {
            for i in range {
                let idx = app.monsters_filter_rows[i];
                draw_monster_row(app, ui, idx);
            }
        });

    ui.add_space(10.0);
    widgets::button_row(ui, |ui| {
        if ui.add(widgets::primary_button("Close")).clicked() {
            app.show_effects_editor = false;
        }
        ui.add_enabled_ui(row_count > 0, |ui| {
            if ui.add(widgets::secondary_button("Reduce shown")).clicked() {
                app.apply_monster_level_to_filtered_rows(EffectLevel::Reduced);
            }
            if ui.add(widgets::secondary_button("Keep shown")).clicked() {
                app.apply_monster_level_to_filtered_rows(EffectLevel::Full);
            }
        });
    });
}

pub fn draw_mtx_editor(app: &mut GuiApp, ctx: &egui::Context) {
    let modal = egui::Modal::new(egui::Id::unique("mtx_editor"))
        .frame(widgets::card().inner_margin(20))
        .backdrop_color(egui::Color32::from_black_alpha(140))
        .show(ctx, |ui| {
            ui.set_width(640.0);
            draw_mtx_tab(app, ui);
        })
        .should_close();
    if modal {
        app.show_mtx_editor = false;
    }
}

fn draw_mtx_tab(app: &mut GuiApp, ui: &mut egui::Ui) {
    ui.label(theme::heading_text("MTX to keep"))
        .on_hover_text(MTX_DESCRIPTION);
    ui.add_space(8.0);
    let off = !app.selected_patches.contains(&PatchId::MtxSoft);
    off_banner(app, ui, PatchId::MtxSoft, off);
    ui.add(
        egui::TextEdit::singleline(&mut app.mtx_search)
            .id_salt("mtx_search")
            .hint_text("Search MTX")
            .desired_width(f32::INFINITY)
            .margin(egui::Margin::symmetric(10, 8)),
    )
    .on_hover_text("Search by name or effect file. Every word must match.");
    ui.add_space(6.0);
    app.refresh_mtx_filter();
    let row_count = app.mtx_filter_rows.len();
    let portals_hidden = !app.options.enabled(PatchId::MtxSoft, "town_portals");
    let kept = app.kept_original_mtx_count();
    draw_effects_list_header(
        ui,
        |ui| {
            ui.label(theme::caption_text(&shown_kept(row_count, kept)));
        },
        |ui| {
            if portals_hidden {
                ui.label(theme::caption_text("Portals not listed"))
                    .on_hover_text(
                        "Town portals stay visible while the Town portals option is off.",
                    );
            }
        },
    );
    ui.add_space(4.0);
    egui::ScrollArea::vertical()
        .id_salt("mtx_list")
        .max_height(list_max_height(ui))
        .auto_shrink([false, false])
        .show_rows(ui, COLOR_ROW_HEIGHT, row_count, |ui, range| {
            for i in range {
                let idx = app.mtx_filter_rows[i];
                draw_mtx_list_row(app, ui, idx);
            }
        });

    ui.add_space(10.0);
    widgets::button_row(ui, |ui| {
        if ui.add(widgets::primary_button("Close")).clicked() {
            app.show_mtx_editor = false;
        }
        ui.add_enabled_ui(row_count > 0, |ui| {
            if ui.add(widgets::secondary_button("Remove shown")).clicked() {
                app.set_filtered_mtx_kept(false);
            }
            if ui.add(widgets::secondary_button("Keep shown")).clicked() {
                app.set_filtered_mtx_kept(true);
            }
        });
    });
}

fn draw_mtx_list_row(app: &mut GuiApp, ui: &mut egui::Ui, idx: usize) {
    let row = &app.mtx_catalog[idx];
    let mut kept = app.kept_mtx.contains(&row.folder);
    ui.allocate_ui_with_layout(
        egui::vec2(ui.available_width(), COLOR_ROW_HEIGHT),
        egui::Layout::left_to_right(egui::Align::Center),
        |ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            let toggle = ui.add(egui::Checkbox::without_text(&mut kept));
            if toggle.changed() {
                if kept {
                    app.kept_mtx.insert(row.folder.clone());
                } else {
                    app.kept_mtx.remove(&row.folder);
                }
            }
            ui.add_space(4.0);
            ui.add(
                egui::Label::new(egui::RichText::new(&row.display).size(11.5).color(if kept {
                    palette::TEXT
                } else {
                    palette::TEXT_MUTED
                }))
                .truncate(),
            )
            .on_hover_text(Arc::clone(&row.hover));
            if !row.context.is_empty() {
                ui.add(
                    egui::Label::new(
                        egui::RichText::new(monster_context_label(&row.context))
                            .size(11.5)
                            .color(palette::TEXT_MUTED),
                    )
                    .truncate(),
                )
                .on_hover_text(Arc::clone(&row.hover));
            }
            toggle.on_hover_text(Arc::clone(&row.hover));
        },
    );
}

fn shown_kept(shown: usize, kept: usize) -> String {
    if kept == 0 {
        format!("{shown} shown, none kept")
    } else {
        format!("{shown} shown, {kept} kept")
    }
}

/// A list only matters while its setting is on, so say so and offer to turn it on.
pub(super) fn off_banner(app: &mut GuiApp, ui: &mut egui::Ui, patch: PatchId, off: bool) {
    if !off {
        return;
    }
    let setting = settings::setting_for(patch);
    let text = format!("{} is off", setting.title());
    if widgets::banner(ui, &text, palette::WARNING, Some("Turn on")) {
        setting.set_on(true, &mut app.selected_patches, &mut app.options);
    }
    ui.add_space(8.0);
}

pub(super) fn draw_effects_list_header<L, R>(
    ui: &mut egui::Ui,
    add_left: impl FnOnce(&mut egui::Ui) -> L,
    add_right: impl FnOnce(&mut egui::Ui) -> R,
) -> (L, R) {
    // A fixed height keeps the list anchored across tabs.
    const HEIGHT: f32 = 32.0;
    // Right first so a monster-control change updates the count this frame.
    egui::Sides::new()
        .height(HEIGHT)
        .shrink_left()
        .show(ui, add_left, add_right)
}

/// Controls every variant sharing the name. Checking it clears all their overrides.
fn draw_monster_row(app: &mut GuiApp, ui: &mut egui::Ui, idx: usize) {
    let Some(catalog) = &app.monster_catalog else {
        return;
    };
    let row = &catalog[idx];
    let keys = &row.monster_keys;
    let level = app.monster_level_for_keys(keys);
    let mixed = level.is_none();
    // A mixed row starts checked, so a click reduces it.
    let mut kept = level != Some(EffectLevel::Reduced);
    ui.allocate_ui_with_layout(
        egui::vec2(ui.available_width(), COLOR_ROW_HEIGHT),
        egui::Layout::left_to_right(egui::Align::Center),
        |ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            let toggle = ui.add(egui::Checkbox::without_text(&mut kept).indeterminate(mixed));
            if toggle.changed() {
                let new_level = if kept {
                    EffectLevel::Full
                } else {
                    EffectLevel::Reduced
                };
                for key in keys {
                    if new_level == EffectLevel::Reduced {
                        app.monster_overrides.remove(key);
                    } else {
                        app.monster_overrides.insert(key.clone(), new_level);
                    }
                }
            }
            ui.add_space(4.0);
            ui.add(
                egui::Label::new(egui::RichText::new(&row.display).size(11.5).color(
                    if level == Some(EffectLevel::Reduced) {
                        palette::TEXT_MUTED
                    } else {
                        palette::TEXT
                    },
                ))
                .truncate(),
            )
            .on_hover_text(Arc::clone(&row.hover));
            // Truncate the muted context suffix so the name keeps priority.
            if let Some(context) = &row.context {
                ui.add(
                    egui::Label::new(
                        egui::RichText::new(monster_context_label(context))
                            .size(11.5)
                            .color(palette::TEXT_MUTED),
                    )
                    .truncate(),
                )
                .on_hover_text(Arc::clone(&row.hover));
            }
            toggle.on_hover_text(Arc::clone(&row.hover));
        },
    );
}

fn monster_context_label(context: &str) -> String {
    format!("· {context}")
}

/// A list takes what the rows above it leave of a fixed body height. Banners, status rows and
/// notices then come and go without resizing the centered dialog. Only a list at its floor, on a
/// very short window, lets the dialog grow.
pub(super) fn list_max_height(ui: &egui::Ui) -> f32 {
    let above = ui.cursor().min.y - ui.max_rect().min.y;
    let body =
        (ui.ctx().content_rect().height() - DIALOG_RESERVED_HEIGHT).min(DIALOG_MAX_BODY_HEIGHT);
    (body - above).max(120.0)
}

/// Errors can carry several lines of help, so the row shows the first and hovers the rest.
fn catalog_error_row(ui: &mut egui::Ui, list: &str, error: &str, note: &str) -> bool {
    let first = error
        .lines()
        .next()
        .unwrap_or_default()
        .trim_end_matches('.');
    ui.horizontal_wrapped(|ui| {
        ui.label(
            egui::RichText::new(format!("{list} unavailable: {first}{note}"))
                .size(11.5)
                .color(palette::WARNING),
        )
        .on_hover_text(error);
        small_action(ui, "Retry")
    })
    .inner
}

/// Blocked rows are rare, so only they pay for a copy.
fn row_hover(hover: &Arc<egui::RichText>, blocked: bool) -> egui::WidgetText {
    if blocked {
        format!(
            "{}\nWaiting for skill/shared lists to preserve sibling visuals…",
            hover.text()
        )
        .into()
    } else {
        Arc::clone(hover).into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn monster_context_label_formats_the_rendered_suffix() {
        assert_eq!(
            monster_context_label("Viper Legionnaire"),
            "· Viper Legionnaire"
        );
    }

    /// Every tab's search field sits at the same widget position, so each needs its own salt.
    #[test]
    fn effects_tab_search_fields_persist_state_under_distinct_ids() {
        use egui::widgets::text_edit::TextEditState;

        let ctx = egui::Context::default();
        theme::install_fonts(&ctx);
        let mut app = GuiApp::default();
        ctx.run_ui(egui::RawInput::default(), |ui| {
            draw_effects_skills_tab(&mut app, ui);
        })
        .drop_without_applying_deltas();
        assert_eq!(ctx.data(egui::util::IdTypeMap::count::<TextEditState>), 1);
        ctx.run_ui(egui::RawInput::default(), |ui| {
            draw_effects_others_tab(&mut app, ui);
        })
        .drop_without_applying_deltas();
        assert_eq!(ctx.data(egui::util::IdTypeMap::count::<TextEditState>), 2);
        ctx.run_ui(egui::RawInput::default(), |ui| {
            draw_effects_monsters_tab(&mut app, ui);
        })
        .drop_without_applying_deltas();
        assert_eq!(ctx.data(egui::util::IdTypeMap::count::<TextEditState>), 3);
    }

    #[test]
    fn effects_list_header_keeps_count_at_the_left_anchor() {
        fn count_left(with_monster_control: bool) -> f32 {
            let ctx = egui::Context::default();
            theme::install_fonts(&ctx);
            theme::install_style(&ctx);
            let mut left = 0.0;
            ctx.run_ui(egui::RawInput::default(), |ui| {
                ui.set_width(640.0);
                let mut show_unnamed = false;
                let response = if with_monster_control {
                    let (count, ()) = draw_effects_list_header(
                        ui,
                        |ui| ui.label(theme::caption_text("539 shown")),
                        |ui| {
                            ui.checkbox(&mut show_unnamed, "Show unnamed entities (427)");
                        },
                    );
                    count
                } else {
                    let (count, ()) = draw_effects_list_header(
                        ui,
                        |ui| ui.label(theme::caption_text("287 shown")),
                        |_| {},
                    );
                    count
                };
                left = response.rect.left();
            })
            .drop_without_applying_deltas();
            left
        }

        assert_eq!(count_left(false), count_left(true));
    }

    fn monster_row(display: &str, keys: &[&str], named: bool) -> crate::MonsterCatalogRow {
        let monster_keys: Vec<String> = keys.iter().map(ToString::to_string).collect();
        crate::MonsterCatalogRow {
            hover: Default::default(),
            display_lower: display.to_lowercase(),
            search_lower: format!("{} {}", display.to_lowercase(), monster_keys.join(" ")),
            display: display.to_string(),
            monster_keys,
            context: None,
            named,
        }
    }

    #[test]
    fn effects_tabs_keep_the_same_vertical_extent_with_monster_controls() {
        fn tab_height(app: &mut GuiApp, draw_tab: fn(&mut GuiApp, &mut egui::Ui)) -> f32 {
            let ctx = egui::Context::default();
            theme::install_fonts(&ctx);
            theme::install_style(&ctx);
            let mut height = 0.0;
            ctx.run_ui(egui::RawInput::default(), |ui| {
                ui.set_width(640.0);
                let top = ui.cursor().top();
                draw_tab(app, ui);
                height = ui.cursor().top() - top;
            })
            .drop_without_applying_deltas();
            height
        }

        let mut skills = GuiApp::default();
        let mut monsters = GuiApp {
            monster_catalog: Some(vec![monster_row(
                "internal helper",
                &["metadata/monsters/internal/helper"],
                false,
            )]),
            ..GuiApp::default()
        };

        assert_eq!(
            tab_height(&mut skills, draw_effects_skills_tab),
            tab_height(&mut monsters, draw_effects_monsters_tab)
        );
        let mut others = GuiApp::default();
        assert_eq!(
            tab_height(&mut skills, draw_effects_skills_tab),
            tab_height(&mut others, draw_effects_others_tab)
        );
    }

    /// Fallback rows stay hidden until the checkbox is on, and the hint counts hidden overrides.
    #[test]
    fn monsters_tab_hides_unnamed_rows_until_checkbox_enabled() {
        let ctx = egui::Context::default();
        theme::install_fonts(&ctx);
        let mut app = GuiApp::default();
        let wolf = "metadata/monsters/baron/phase2/baronphase2wolf";
        let mut fallback = monster_row("baronphase 2 wolf", &[wolf], false);
        fallback.context = Some("Count Geonor / Geonor, the Putrid Wolf".to_string());
        app.monster_catalog = Some(vec![
            monster_row("Bog Hulk", &["metadata/monsters/boghulk/boghulk"], true),
            fallback,
        ]);
        app.monster_overrides
            .insert(wolf.to_string(), EffectLevel::Full);

        ctx.run_ui(egui::RawInput::default(), |ui| {
            draw_effects_monsters_tab(&mut app, ui);
        })
        .drop_without_applying_deltas();
        assert_eq!(app.monsters_filter_rows, vec![0]);
        assert_eq!(app.overridden_unnamed_monster_row_count(), 1);

        app.show_unnamed_monsters = true;
        ctx.run_ui(egui::RawInput::default(), |ui| {
            draw_effects_monsters_tab(&mut app, ui);
        })
        .drop_without_applying_deltas();
        assert_eq!(app.monsters_filter_rows, vec![0, 1]);
    }

    #[test]
    fn clicking_an_mtx_row_checkbox_toggles_the_kept_list() {
        let ctx = egui::Context::default();
        theme::install_fonts(&ctx);
        let mut app = GuiApp {
            mtx_catalog: vec![crate::MtxRow {
                hover: Default::default(),
                folder: "foot_prints".to_string(),
                display: "Foot Prints".to_string(),
                context: String::new(),
                display_lower: "foot prints".to_string(),
                search_lower: "foot prints foot_prints".to_string(),
                file_words: String::new(),
            }],
            ..GuiApp::default()
        };
        let frame = |events: Vec<egui::Event>, app: &mut GuiApp| {
            let input = egui::RawInput {
                events,
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(600.0, 200.0),
                )),
                ..Default::default()
            };
            ctx.run_ui(input, |ui| draw_mtx_list_row(app, ui, 0))
                .drop_without_applying_deltas();
        };
        let click = |app: &mut GuiApp| {
            let pos = egui::pos2(16.0, 21.0);
            let button = |pressed| egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            };
            frame(vec![egui::Event::PointerMoved(pos)], app);
            frame(vec![button(true)], app);
            frame(vec![button(false)], app);
        };

        frame(Vec::new(), &mut app);
        click(&mut app);
        assert!(app.kept_mtx.contains("foot_prints"));
        click(&mut app);
        assert!(app.kept_mtx.is_empty());
    }

    #[test]
    fn mtx_editor_renders_rows_and_filters_by_folder_text() {
        let ctx = egui::Context::default();
        theme::install_fonts(&ctx);
        let row = |folder: &str, display: &str, context: &str| crate::MtxRow {
            hover: Default::default(),
            search_lower: format!("{display} {context} {folder}").to_lowercase(),
            display_lower: display.to_lowercase(),
            folder: folder.to_string(),
            display: display.to_string(),
            context: context.to_string(),
            file_words: String::new(),
        };
        let mut app = GuiApp {
            mtx_catalog: vec![
                row(
                    "misc/uniques/berekthetaming",
                    "Berekthetaming",
                    "Misc · Uniques",
                ),
                row("spells/witch/chaoscurse", "Chaoscurse", "Spells · Witch"),
            ],
            ..GuiApp::default()
        };

        ctx.run_ui(egui::RawInput::default(), |ui| draw_mtx_tab(&mut app, ui))
            .drop_without_applying_deltas();
        assert_eq!(app.mtx_filter_rows, vec![0, 1]);

        app.mtx_search = "taming".to_string();
        ctx.run_ui(egui::RawInput::default(), |ui| draw_mtx_tab(&mut app, ui))
            .drop_without_applying_deltas();
        assert_eq!(app.mtx_filter_rows, vec![0]);

        app.mtx_search = "witch !bolt".to_string();
        ctx.run_ui(egui::RawInput::default(), |ui| draw_mtx_tab(&mut app, ui))
            .drop_without_applying_deltas();
        assert_eq!(app.mtx_filter_rows, vec![1]);
    }

    fn other_row(folder: &str, display: &str) -> crate::OtherEffectRow {
        crate::OtherEffectRow {
            hover: Default::default(),
            display_lower: display.to_lowercase(),
            search_lower: format!("{display} {folder}").to_lowercase(),
            folder: folder.to_string(),
            display: display.to_string(),
        }
    }

    #[test]
    fn others_tab_keeps_independent_filter_state_from_skills_tab() {
        let ctx = egui::Context::default();
        theme::install_fonts(&ctx);
        let mut app = GuiApp {
            other_catalog: Some(vec![
                other_row("ground_effects/fire", "Ground Fire"),
                other_row("ambient_sparkles.ao", "Ambient Sparkles"),
            ]),
            ..GuiApp::default()
        };

        ctx.run_ui(egui::RawInput::default(), |ui| {
            draw_effects_others_tab(&mut app, ui);
        })
        .drop_without_applying_deltas();
        assert_eq!(app.others_filter_rows, vec![0, 1]);
        assert!(app.effects_filter_rows.is_empty());

        app.others_search = "ambient".to_string();
        ctx.run_ui(egui::RawInput::default(), |ui| {
            draw_effects_others_tab(&mut app, ui);
        })
        .drop_without_applying_deltas();
        assert_eq!(app.others_filter_rows, vec![1]);
        assert!(app.effects_filter_rows.is_empty());
    }
}
