use eframe::egui;
use tiny_poe2smoother::patches::{ObjectKind, ObjectReach, PatchId};

use super::editors::{COLOR_ROW_HEIGHT, draw_effects_list_header, list_scroll_area, off_banner};
use super::icon_picker;
use super::settings;
use super::theme::{self, palette};
use super::views::sub_option_checkbox;
use super::widgets;
use crate::GuiApp;

pub fn draw_object_list(app: &mut GuiApp, ctx: &egui::Context) {
    let close = list_modal(ctx, "object_list", |ui| {
        ui.label(theme::heading_text("Objects to mark"))
            .on_hover_text("Checked objects get their icon on the minimap.");
        ui.add_space(8.0);
        let off = !app.selected_patches.contains(&PatchId::ObjectIcons);
        off_banner(app, ui, PatchId::ObjectIcons, off);
        search_field(ui, &mut app.objects_search, "Search objects");
        app.refresh_objects_filter();
        let row_count = app.objects_filter_rows.len();
        let marked = app.marked_object_count();
        draw_effects_list_header(
            ui,
            |ui| ui.label(theme::caption_text(&shown(row_count, marked, "marked"))),
            |_| (),
        );
        ui.add_space(4.0);
        list_scroll_area(ui).id_salt("object_list").show_rows(
            ui,
            COLOR_ROW_HEIGHT,
            row_count,
            |ui, range| {
                for at in range {
                    let kind = app.objects_filter_rows[at];
                    draw_object_row(app, ui, kind);
                }
            },
        );
        let mut close = false;
        ui.add_space(10.0);
        widgets::button_row(ui, |ui| {
            close = ui.add(widgets::primary_button("Close")).clicked();
            ui.add_enabled_ui(row_count > 0, |ui| {
                if ui.add(widgets::secondary_button("Unmark shown")).clicked() {
                    app.set_filtered_objects_marked(false);
                }
                if ui.add(widgets::secondary_button("Mark shown")).clicked() {
                    app.set_filtered_objects_marked(true);
                }
            });
        });
        close
    });
    if close {
        app.show_object_list = false;
    }
}

fn draw_object_row(app: &mut GuiApp, ui: &mut egui::Ui, kind: ObjectKind) {
    let setting = settings::setting_for(PatchId::ObjectIcons);
    let Some(option) = setting
        .sub_options()
        .find(|option| option.key == kind.key())
    else {
        return;
    };
    list_row(ui, |ui| {
        sub_option_checkbox(app, ui, setting, option);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            icon_picker::icon_button(ui, object_icon_label(kind), app.object_icons.get_mut(kind));
            match kind.reach() {
                ObjectReach::WholeMap => {
                    widgets::tag(ui, "Whole map", palette::ACCENT).on_hover_text(
                        "They show as soon as you enter an area, however far away they are.",
                    );
                }
                ObjectReach::PartlyWholeMap => {
                    widgets::tag(ui, "Partly whole map", palette::TEXT_MUTED).on_hover_text(
                        "Some show as soon as you enter an area, the others once you get close.",
                    );
                }
                ObjectReach::Near => {}
            }
            ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                ui.add_space(4.0);
                muted(ui, option.description);
            });
        });
    });
}

pub fn draw_atlas_list(app: &mut GuiApp, ctx: &egui::Context) {
    let close = list_modal(ctx, "atlas_list", |ui| {
        ui.label(theme::heading_text("Atlas nodes"))
            .on_hover_text("Checked nodes are filled with a bright color on the Atlas.");
        ui.add_space(8.0);
        let off = !app.selected_patches.contains(&PatchId::AtlasNodes);
        off_banner(app, ui, PatchId::AtlasNodes, off);
        search_field(ui, &mut app.atlas_search, "Search Atlas nodes");
        app.refresh_atlas_filter();
        let row_count = app.atlas_filter_rows.len();
        let highlighted = app.highlighted_node_count();
        draw_effects_list_header(
            ui,
            |ui| {
                ui.label(theme::caption_text(&shown(
                    row_count,
                    highlighted,
                    "highlighted",
                )))
            },
            |ui| {
                let size = egui::vec2(icon_picker::COLOR_ROW_WIDTH, ui.available_height());
                let layout = egui::Layout::left_to_right(egui::Align::Center);
                ui.allocate_ui_with_layout(size, layout, |ui| {
                    icon_picker::color_row(ui, &mut app.atlas.color);
                });
                ui.label(theme::caption_text("Color"));
            },
        );
        ui.add_space(4.0);
        list_scroll_area(ui).id_salt("atlas_list").show_rows(
            ui,
            COLOR_ROW_HEIGHT,
            row_count.max(1),
            |ui, range| {
                if let Some(error) = &app.atlas_error {
                    ui.label(theme::caption_text(
                        "The list could not be read from this game version.",
                    ))
                    .on_hover_text(error);
                    return;
                }
                for at in range.take_while(|&at| at < row_count) {
                    let index = app.atlas_filter_rows[at];
                    draw_atlas_row(app, ui, index);
                }
            },
        );
        let mut close = false;
        ui.add_space(10.0);
        widgets::button_row(ui, |ui| {
            close = ui.add(widgets::primary_button("Close")).clicked();
            ui.add_enabled_ui(row_count > 0, |ui| {
                if ui.add(widgets::secondary_button("Clear shown")).clicked() {
                    app.set_filtered_nodes_highlighted(false);
                }
                let highlight = widgets::secondary_button("Highlight shown");
                if ui.add(highlight).clicked() {
                    app.set_filtered_nodes_highlighted(true);
                }
            });
        });
        close
    });
    if close {
        app.show_atlas_list = false;
    }
}

fn draw_atlas_row(app: &mut GuiApp, ui: &mut egui::Ui, index: usize) {
    let row = &app.atlas_catalog[index];
    let mut picked = app.atlas.nodes.contains(&row.id);
    list_row(ui, |ui| {
        let color = if picked {
            palette::TEXT
        } else {
            palette::TEXT_SOFT
        };
        let name = egui::RichText::new(&row.name).size(12.5).color(color);
        let toggle = ui.checkbox(&mut picked, name);
        if !row.also.is_empty() {
            ui.add_space(4.0);
            muted(ui, &row.also);
        }
        if toggle.changed() {
            if picked {
                app.atlas.nodes.insert(row.id.clone());
            } else {
                app.atlas.nodes.remove(&row.id);
            }
        }
    });
}

fn list_modal(
    ctx: &egui::Context,
    id: &str,
    add_contents: impl FnOnce(&mut egui::Ui) -> bool,
) -> bool {
    let modal = egui::Modal::new(egui::Id::unique(id))
        .frame(widgets::card().inner_margin(20))
        .backdrop_color(egui::Color32::from_black_alpha(140))
        .show(ctx, |ui| {
            ui.set_width(640.0);
            add_contents(ui)
        });
    modal.should_close() || modal.inner
}

fn search_field(ui: &mut egui::Ui, text: &mut String, hint: &str) {
    ui.add(
        egui::TextEdit::singleline(text)
            .id_salt(hint)
            .hint_text(hint)
            .desired_width(f32::INFINITY)
            .margin(egui::Margin::symmetric(10, 8)),
    );
    ui.add_space(6.0);
}

fn list_row(ui: &mut egui::Ui, add_contents: impl FnOnce(&mut egui::Ui)) {
    ui.allocate_ui_with_layout(
        egui::vec2(ui.available_width(), COLOR_ROW_HEIGHT),
        egui::Layout::left_to_right(egui::Align::Center),
        |ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            add_contents(ui);
        },
    );
}

fn muted(ui: &mut egui::Ui, text: &str) {
    ui.add(
        egui::Label::new(
            egui::RichText::new(text)
                .size(11.5)
                .color(palette::TEXT_MUTED),
        )
        .truncate(),
    );
}

fn shown(shown: usize, picked: usize, what: &str) -> String {
    if picked == 0 {
        format!("{shown} shown, none {what}")
    } else {
        format!("{shown} shown, {picked} {what}")
    }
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
        ObjectKind::VaalBeacons => "Vaal beacons icon",
        ObjectKind::BossRooms => "Boss rooms icon",
        ObjectKind::Landmarks => "Landmarks icon",
        ObjectKind::Quest => "Quest objects icon",
    }
}
