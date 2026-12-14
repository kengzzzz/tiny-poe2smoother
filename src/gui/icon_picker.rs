use eframe::egui;
use tiny_poe2smoother::patches::{IconColor, IconShape, IconSize, MonsterIcon, Rarity};

use super::theme::{self, palette};
use super::widgets;

const SHAPE_COLUMNS: usize = 6;
const OUTLINE: egui::Color32 = egui::Color32::from_rgb(5, 7, 11);

pub const fn color32(color: IconColor) -> egui::Color32 {
    match color {
        IconColor::Red => egui::Color32::from_rgb(239, 68, 68),
        IconColor::Green => egui::Color32::from_rgb(34, 197, 94),
        IconColor::Blue => egui::Color32::from_rgb(59, 130, 246),
        IconColor::Brown => egui::Color32::from_rgb(161, 98, 7),
        IconColor::White => egui::Color32::from_rgb(248, 250, 252),
        IconColor::Yellow => egui::Color32::from_rgb(250, 204, 21),
        IconColor::Cyan => egui::Color32::from_rgb(34, 211, 238),
        IconColor::Grey => egui::Color32::from_rgb(156, 163, 175),
        IconColor::Orange => egui::Color32::from_rgb(249, 115, 22),
        IconColor::Pink => egui::Color32::from_rgb(244, 114, 182),
        IconColor::Purple => egui::Color32::from_rgb(168, 85, 247),
    }
}

const fn preview_size(size: IconSize) -> f32 {
    match size {
        IconSize::Small => 12.0,
        IconSize::Medium => 14.0,
        IconSize::Large => 16.0,
    }
}

/// The button that shows a rarity's icon and opens its picker.
pub fn icon_button(ui: &mut egui::Ui, rarity: Rarity, icon: &mut MonsterIcon) -> egui::Response {
    let popup_id = ui.make_persistent_id(("monster icon", rarity.key()));
    // egui shows a popup in its own area, so a disabled row would still leave it editable.
    if !ui.is_enabled() && egui::Popup::is_id_open(ui.ctx(), popup_id) {
        egui::Popup::close_id(ui.ctx(), popup_id);
    }
    let open = egui::Popup::is_id_open(ui.ctx(), popup_id);
    let (rect, mut response) = ui.allocate_exact_size(egui::vec2(46.0, 24.0), egui::Sense::click());
    if ui.is_rect_visible(rect) {
        let border = if open {
            palette::ACCENT
        } else if response.hovered() {
            palette::TEXT_FAINT
        } else {
            palette::BORDER
        };
        let painter = ui.painter();
        painter.rect(
            rect,
            6.0,
            palette::BG_APP,
            egui::Stroke::new(1.0, border),
            egui::StrokeKind::Inside,
        );
        let preview = egui::Rect::from_center_size(
            egui::pos2(rect.left() + 15.0, rect.center().y),
            egui::Vec2::splat(16.0),
        );
        if icon.game && rarity.has_game_icon() {
            painter.text(
                preview.center(),
                egui::Align2::CENTER_CENTER,
                "G",
                egui::FontId::new(11.0, theme::family_semibold()),
                palette::TEXT_SOFT,
            );
        } else {
            let size = preview_size(icon.size);
            paint_icon(
                painter,
                egui::Rect::from_center_size(preview.center(), egui::Vec2::splat(size)),
                icon.shape,
                color32(icon.color),
            );
        }
        paint_caret(
            painter,
            egui::pos2(rect.right() - 12.0, rect.center().y),
            palette::TEXT_MUTED,
        );
        if response.has_focus() {
            widgets::focus_ring(painter, rect, 6.0);
        }
    }

    egui::Popup::menu(&response)
        .id(popup_id)
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
        .show(|ui| {
            if picker(ui, rarity, icon) {
                response.mark_changed();
            }
        });
    let current = *icon;
    let enabled = ui.is_enabled();
    response.widget_info(|| {
        let mut info =
            egui::WidgetInfo::labeled(egui::accesskit::Role::Button, enabled, button_label(rarity));
        info.current_text_value = Some(describe(rarity, current));
        info
    });
    // Built only while hovered, since every row repaints these buttons.
    response.on_hover_ui(|ui| {
        ui.label(describe(rarity, current));
    })
}

const fn button_label(rarity: Rarity) -> &'static str {
    match rarity {
        Rarity::Normal => "Normal icon",
        Rarity::Magic => "Magic icon",
        Rarity::Rare => "Rare icon",
        Rarity::Unique => "Unique icon",
    }
}

fn describe(rarity: Rarity, icon: MonsterIcon) -> String {
    if icon.game && rarity.has_game_icon() {
        return "Game icon".to_string();
    }
    format!(
        "{} {} {}",
        icon.size.name(),
        icon.color.name().to_ascii_lowercase(),
        icon.shape.name().to_ascii_lowercase()
    )
}

/// Size, color, and shape always name a real icon, since the game ships every combination.
fn picker(ui: &mut egui::Ui, rarity: Rarity, icon: &mut MonsterIcon) -> bool {
    let mut changed = false;
    ui.spacing_mut().item_spacing.y = 6.0;
    if rarity.has_game_icon() {
        changed |= ui
            .checkbox(&mut icon.game, "Game icon")
            .on_hover_text("The icon the game itself uses for this rarity.")
            .changed();
        ui.add_space(4.0);
    }
    let custom = !(icon.game && rarity.has_game_icon());
    ui.add_enabled_ui(custom, |ui| {
        ui.label(theme::caption_text("Size"));
        ui.horizontal(|ui| {
            for size in IconSize::ALL {
                if ui
                    .add(widgets::chip(size.name(), icon.size == size).selected(icon.size == size))
                    .clicked()
                {
                    icon.size = size;
                    changed = true;
                }
            }
        });
        ui.add_space(4.0);
        ui.label(theme::caption_text("Color"));
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 7.0;
            for color in IconColor::ALL {
                let selected = icon.color == color;
                let response = widgets::color_swatch(ui, color32(color), selected);
                let enabled = ui.is_enabled();
                response.widget_info(|| {
                    egui::WidgetInfo::selected(
                        egui::accesskit::Role::RadioButton,
                        enabled,
                        selected,
                        color.name(),
                    )
                });
                if response.on_hover_text(color.name()).clicked() {
                    icon.color = color;
                    changed = true;
                }
            }
        });
        ui.add_space(4.0);
        ui.label(theme::caption_text("Shape"));
        egui::Grid::new("shapes")
            .spacing([5.0, 5.0])
            .show(ui, |ui| {
                for (index, shape) in IconShape::ALL.into_iter().enumerate() {
                    let selected = icon.shape == shape;
                    if shape_cell(ui, shape, color32(icon.color), selected).clicked() {
                        icon.shape = shape;
                        changed = true;
                    }
                    if (index + 1) % SHAPE_COLUMNS == 0 {
                        ui.end_row();
                    }
                }
            });
    });
    changed
}

fn shape_cell(
    ui: &mut egui::Ui,
    shape: IconShape,
    color: egui::Color32,
    selected: bool,
) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(egui::vec2(38.0, 32.0), egui::Sense::click());
    if ui.is_rect_visible(rect) {
        let (fill, border) = if selected {
            (widgets::tinted(palette::ACCENT, 40), palette::ACCENT)
        } else if response.hovered() {
            (palette::BG_APP, palette::TEXT_FAINT)
        } else {
            (palette::BG_APP, palette::BORDER)
        };
        let painter = ui.painter();
        painter.rect(
            rect,
            6.0,
            fill,
            egui::Stroke::new(1.0, border),
            egui::StrokeKind::Inside,
        );
        let color = if ui.is_enabled() {
            color
        } else {
            color.gamma_multiply(0.4)
        };
        paint_icon(
            painter,
            egui::Rect::from_center_size(rect.center(), egui::Vec2::splat(20.0)),
            shape,
            color,
        );
        if response.has_focus() {
            widgets::focus_ring(painter, rect, 6.0);
        }
    }
    let enabled = ui.is_enabled();
    response.widget_info(|| {
        egui::WidgetInfo::selected(
            egui::accesskit::Role::RadioButton,
            enabled,
            selected,
            shape.name(),
        )
    });
    response.on_hover_text(shape.name())
}

fn paint_caret(painter: &egui::Painter, center: egui::Pos2, color: egui::Color32) {
    let points = vec![
        center + egui::vec2(-3.5, -1.5),
        center + egui::vec2(0.0, 2.0),
        center + egui::vec2(3.5, -1.5),
    ];
    painter.add(egui::Shape::line(points, egui::Stroke::new(1.5, color)));
}

/// Draws a shape from a 24 by 24 grid, scaled into `rect`. Every outline is star-shaped
/// around its fan point except the moon, which is filled as a strip between its two arcs.
pub fn paint_icon(
    painter: &egui::Painter,
    rect: egui::Rect,
    shape: IconShape,
    color: egui::Color32,
) {
    let scale = rect.width() / 24.0;
    let map = |[x, y]: [f32; 2]| rect.center() + egui::vec2(x - 12.0, y - 12.0) * scale;
    let mut mesh = egui::Mesh::default();
    let outline: Vec<egui::Pos2> = if shape == IconShape::Moon {
        let (outer, inner) = moon_arcs();
        for (a, b) in outer.iter().zip(&inner) {
            mesh.colored_vertex(map(*a), color);
            mesh.colored_vertex(map(*b), color);
        }
        for i in 0..outer.len() as u32 - 1 {
            mesh.add_triangle(2 * i, 2 * i + 1, 2 * i + 2);
            mesh.add_triangle(2 * i + 1, 2 * i + 3, 2 * i + 2);
        }
        outer
            .iter()
            .chain(inner.iter().rev())
            .copied()
            .map(map)
            .collect()
    } else {
        let (center, points) = outline(shape);
        let points: Vec<egui::Pos2> = points.into_iter().map(map).collect();
        mesh.colored_vertex(map(center), color);
        for point in &points {
            mesh.colored_vertex(*point, color);
        }
        let count = points.len() as u32;
        for i in 0..count {
            mesh.add_triangle(0, 1 + i, 1 + (i + 1) % count);
        }
        points
    };
    painter.add(egui::Shape::mesh(mesh));
    painter.add(egui::Shape::closed_line(
        outline,
        egui::Stroke::new(1.0, OUTLINE),
    ));
}

fn outline(shape: IconShape) -> ([f32; 2], Vec<[f32; 2]>) {
    let polygon = |points: &[[f32; 2]]| points.to_vec();
    match shape {
        IconShape::Circle => ([12.0, 12.0], arc([12.0, 12.0], 8.5, 0.0, 360.0, 32, false)),
        IconShape::Diamond => (
            [12.0, 12.0],
            polygon(&[[12.0, 2.5], [21.5, 12.0], [12.0, 21.5], [2.5, 12.0]]),
        ),
        IconShape::Hexagon => (
            [12.0, 12.0],
            polygon(&[
                [12.0, 2.5],
                [20.5, 7.3],
                [20.5, 16.7],
                [12.0, 21.5],
                [3.5, 16.7],
                [3.5, 7.3],
            ]),
        ),
        IconShape::Square => (
            [12.0, 12.0],
            polygon(&[[4.0, 4.0], [20.0, 4.0], [20.0, 20.0], [4.0, 20.0]]),
        ),
        IconShape::Star => (
            [12.0, 12.5],
            polygon(&[
                [12.0, 2.0],
                [14.7, 8.9],
                [22.0, 9.3],
                [16.3, 13.9],
                [18.2, 21.0],
                [12.0, 17.0],
                [5.8, 21.0],
                [7.7, 13.9],
                [2.0, 9.3],
                [9.3, 8.9],
            ]),
        ),
        IconShape::Triangle => (
            [12.0, 14.0],
            polygon(&[[12.0, 3.0], [21.5, 20.0], [2.5, 20.0]]),
        ),
        IconShape::Cross => (
            [12.0, 12.0],
            polygon(&[
                [9.0, 3.0],
                [15.0, 3.0],
                [15.0, 9.0],
                [21.0, 9.0],
                [21.0, 15.0],
                [15.0, 15.0],
                [15.0, 21.0],
                [9.0, 21.0],
                [9.0, 15.0],
                [3.0, 15.0],
                [3.0, 9.0],
                [9.0, 9.0],
            ]),
        ),
        IconShape::Raindrop => {
            let mut points = vec![[12.0, 2.5]];
            points.extend(arc([12.0, 15.0], 7.0, -50.0, 230.0, 24, true));
            ([12.0, 15.0], points)
        }
        IconShape::Kite => (
            [12.0, 10.0],
            polygon(&[[12.0, 2.0], [19.5, 9.5], [12.0, 22.0], [4.5, 9.5]]),
        ),
        IconShape::Pentagon => (
            [12.0, 12.5],
            polygon(&[
                [12.0, 2.5],
                [21.5, 9.6],
                [17.9, 20.8],
                [6.1, 20.8],
                [2.5, 9.6],
            ]),
        ),
        IconShape::UpsideDownHouse => (
            [12.0, 11.0],
            polygon(&[
                [3.5, 3.5],
                [20.5, 3.5],
                [20.5, 13.0],
                [12.0, 21.5],
                [3.5, 13.0],
            ]),
        ),
        IconShape::Moon => ([12.0, 12.0], Vec::new()),
    }
}

/// The outer arc and the inner arc of a crescent opening to the right, both from its top tip
/// to its bottom tip, with matching point counts.
fn moon_arcs() -> (Vec<[f32; 2]>, Vec<[f32; 2]>) {
    const STEPS: usize = 20;
    let outer = arc([12.0, 12.0], 9.0, 280.0, 80.0, STEPS, true);
    let inner = arc([20.0, 12.0], 10.95, 234.0, 126.0, STEPS, true);
    (outer, inner)
}

/// Points on a circle from `from` to `to` degrees. `inclusive` keeps the end point, which an
/// open arc needs and a closed circle must not repeat.
fn arc(
    center: [f32; 2],
    radius: f32,
    from: f32,
    to: f32,
    steps: usize,
    inclusive: bool,
) -> Vec<[f32; 2]> {
    let last = if inclusive { steps } else { steps - 1 };
    (0..=last)
        .map(|step| {
            let t = step as f32 / steps as f32;
            let angle = (from + (to - from) * t).to_radians();
            [
                center[0] + radius * angle.cos(),
                center[1] + radius * angle.sin(),
            ]
        })
        .collect()
}
