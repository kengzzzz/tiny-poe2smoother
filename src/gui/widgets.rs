use eframe::egui;

use super::theme::{self, palette};

pub fn card() -> egui::Frame {
    egui::Frame::new()
        .fill(palette::BG_CARD)
        .stroke(egui::Stroke::new(1.0, palette::BORDER))
        .corner_radius(10)
        .inner_margin(egui::Margin::symmetric(16, 14))
}

pub fn primary_button(text: &str) -> egui::Button<'static> {
    egui::Button::new(
        egui::RichText::new(text)
            .size(13.5)
            .family(theme::family_semibold())
            .color(palette::TEXT_ON_ACCENT),
    )
    .fill(palette::ACCENT)
    .corner_radius(8)
    .min_size(egui::vec2(110.0, 34.0))
}

pub fn secondary_button(text: &str) -> egui::Button<'static> {
    egui::Button::new(
        egui::RichText::new(text)
            .size(13.5)
            .family(theme::family_medium())
            .color(palette::TEXT),
    )
    .fill(palette::BG_ELEVATED)
    .stroke(egui::Stroke::new(1.0, palette::BORDER))
    .corner_radius(8)
    .min_size(egui::vec2(110.0, 34.0))
}

pub fn danger_button(text: &str) -> egui::Button<'static> {
    egui::Button::new(
        egui::RichText::new(text)
            .size(13.5)
            .family(theme::family_semibold())
            .color(palette::ERROR),
    )
    .fill(tinted(palette::ERROR, 30))
    .stroke(egui::Stroke::new(1.0, tinted(palette::ERROR, 110)))
    .corner_radius(8)
    .min_size(egui::vec2(110.0, 34.0))
}

pub fn chip(text: &str, active: bool) -> egui::Button<'static> {
    let (fill, stroke_color, text_color) = if active {
        (
            tinted(palette::ACCENT, 26),
            palette::ACCENT,
            palette::ACCENT_HOVER,
        )
    } else {
        (palette::BG_ELEVATED, palette::BORDER, palette::TEXT_MUTED)
    };
    egui::Button::new(egui::RichText::new(text).size(11.5).color(text_color))
        .fill(fill)
        .stroke(egui::Stroke::new(1.0, stroke_color))
        .corner_radius(12)
}

pub fn status_pill(ui: &mut egui::Ui, text: &str, color: egui::Color32) {
    egui::Frame::new()
        .fill(tinted(color, 26))
        .stroke(egui::Stroke::new(1.0, tinted(color, 100)))
        .corner_radius(12)
        .inner_margin(egui::Margin::symmetric(10, 4))
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            ui.horizontal(|ui| {
                let (rect, _) = ui.allocate_exact_size(egui::vec2(6.0, 6.0), egui::Sense::hover());
                ui.painter().circle_filled(rect.center(), 3.0, color);
                ui.label(egui::RichText::new(text).size(11.5).color(color));
            });
        });
}

pub const SWATCH_SIZE: f32 = 16.0;

pub fn color_swatch(ui: &mut egui::Ui, color: egui::Color32, selected: bool) -> egui::Response {
    let (rect, response) =
        ui.allocate_exact_size(egui::Vec2::splat(SWATCH_SIZE), egui::Sense::click());
    let painter = ui.painter();
    painter.rect_filled(rect.shrink(1.0), 4.0, color);
    if selected {
        painter.rect_stroke(
            rect,
            4.0,
            egui::Stroke::new(1.5, palette::TEXT),
            egui::StrokeKind::Outside,
        );
    } else if response.hovered() {
        painter.rect_stroke(
            rect,
            4.0,
            egui::Stroke::new(1.0, palette::TEXT_FAINT),
            egui::StrokeKind::Outside,
        );
    }
    if response.has_focus() {
        focus_ring(painter, rect, 4.0);
    }
    response
}

/// Drawn outside a widget's own border, so focus stays visible on a selected item too.
pub fn focus_ring(painter: &egui::Painter, rect: egui::Rect, radius: f32) {
    painter.rect_stroke(
        rect.expand(2.5),
        radius + 2.5,
        egui::Stroke::new(1.5, palette::ACCENT_HOVER),
        egui::StrokeKind::Outside,
    );
}

pub fn tinted(color: egui::Color32, alpha: u8) -> egui::Color32 {
    egui::Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), alpha)
}

/// Rows that hold a `small_action` start at this height. A row that only grows when the button
/// is added leaves the text before it too high.
pub const ACTION_ROW_HEIGHT: f32 = 28.0;

/// Text and controls on one centered line of a known height.
pub fn centered_row<R>(
    ui: &mut egui::Ui,
    height: f32,
    add_contents: impl FnOnce(&mut egui::Ui) -> R,
) -> R {
    ui.allocate_ui_with_layout(
        egui::vec2(ui.available_width(), height),
        egui::Layout::left_to_right(egui::Align::Center),
        add_contents,
    )
    .inner
}

pub fn small_action(ui: &mut egui::Ui, text: &str) -> bool {
    ui.add(
        egui::Button::new(
            egui::RichText::new(text)
                .size(11.5)
                .color(palette::TEXT_MUTED),
        )
        .fill(egui::Color32::TRANSPARENT)
        .stroke(egui::Stroke::new(1.0, palette::BORDER)),
    )
    .clicked()
}

/// A flat label, without the frame that would make it look like a button.
pub fn tag(ui: &mut egui::Ui, text: &str, color: egui::Color32) -> egui::Response {
    let font = egui::FontId::proportional(10.5);
    let galley = ui.painter().layout_no_wrap(text.to_owned(), font, color);
    let (rect, response) =
        ui.allocate_exact_size(galley.size() + egui::vec2(12.0, 4.0), egui::Sense::hover());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, text));
    ui.painter().rect_filled(rect, 6.0, tinted(color, 26));
    ui.painter()
        .galley(rect.min + egui::vec2(6.0, 2.0), galley, color);
    response
}

pub fn nav_item(ui: &mut egui::Ui, title: &str, count: usize, active: bool) -> egui::Response {
    let (rect, response) = nav_rect(ui, title, active, true);
    if count > 0 {
        count_badge(
            ui.painter(),
            rect.right_center() - egui::vec2(18.0, 0.0),
            count,
        );
    }
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// A group name with the sidebar's count badge. It lights up on hover and takes keyboard
/// focus, so its details can be shown either way.
pub fn summary_row(
    ui: &mut egui::Ui,
    title: &str,
    count: usize,
    accessible: impl Fn() -> String,
) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(
        egui::vec2(ui.available_width(), 32.0),
        egui::Sense::focusable_noninteractive(),
    );
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, accessible()));
    let painter = ui.painter();
    if response.hovered() || response.has_focus() {
        painter.rect_filled(rect, 6.0, palette::BG_ELEVATED);
    }
    if response.has_focus() {
        focus_ring(painter, rect, 6.0);
    }
    painter.text(
        rect.left_center() + egui::vec2(12.0, 0.0),
        egui::Align2::LEFT_CENTER,
        title,
        egui::FontId::new(13.5, egui::FontFamily::Proportional),
        palette::TEXT_SOFT,
    );
    count_badge(painter, rect.right_center() - egui::vec2(18.0, 0.0), count);
    response
}

fn count_badge(painter: &egui::Painter, center: egui::Pos2, count: usize) {
    let galley = painter.layout_no_wrap(
        count.to_string(),
        egui::FontId::new(11.5, theme::family_semibold()),
        palette::TEXT_ON_ACCENT,
    );
    let badge =
        egui::Rect::from_center_size(center, egui::vec2((galley.size().x + 12.0).max(20.0), 18.0));
    painter.rect_filled(badge, 9.0, palette::ACCENT);
    painter.galley(
        badge.center() - galley.size() / 2.0,
        galley,
        palette::TEXT_ON_ACCENT,
    );
}

pub fn list_nav_item(
    ui: &mut egui::Ui,
    title: &str,
    count: usize,
    enabled: bool,
) -> egui::Response {
    let (rect, response) = nav_rect(ui, title, false, enabled);
    if count > 0 {
        ui.painter().text(
            rect.right_center() - egui::vec2(12.0, 0.0),
            egui::Align2::RIGHT_CENTER,
            count.to_string(),
            egui::FontId::new(12.0, theme::family_medium()),
            palette::TEXT_FAINT,
        );
    }
    if enabled {
        response.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        response
    }
}

fn nav_rect(
    ui: &mut egui::Ui,
    title: &str,
    active: bool,
    enabled: bool,
) -> (egui::Rect, egui::Response) {
    let sense = if enabled {
        egui::Sense::click()
    } else {
        egui::Sense::hover()
    };
    let (rect, response) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 34.0), sense);
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, enabled, active, title));
    let painter = ui.painter();
    if active {
        painter.rect_filled(rect, 8.0, palette::BG_ELEVATED);
    } else if enabled && response.hovered() {
        painter.rect_filled(rect, 8.0, tinted(palette::BG_ELEVATED, 140));
    }
    let color = if active {
        palette::TEXT
    } else if enabled {
        palette::TEXT_SOFT
    } else {
        palette::TEXT_FAINT
    };
    let family = if active {
        theme::family_medium()
    } else {
        egui::FontFamily::Proportional
    };
    painter.text(
        rect.left_center() + egui::vec2(12.0, 0.0),
        egui::Align2::LEFT_CENTER,
        title,
        egui::FontId::new(13.5, family),
        color,
    );
    (rect, response)
}

/// A one-line notice with an action button. Returns true when the button is clicked.
pub fn banner(ui: &mut egui::Ui, text: &str, tone: egui::Color32, action: Option<&str>) -> bool {
    egui::Frame::new()
        .fill(tinted(tone, 24))
        .stroke(egui::Stroke::new(1.0, tinted(tone, 90)))
        .corner_radius(10)
        .inner_margin(egui::Margin {
            left: 14,
            right: 8,
            top: 6,
            bottom: 6,
        })
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            let height = if action.is_some() {
                ACTION_ROW_HEIGHT
            } else {
                ui.spacing().interact_size.y
            };
            centered_row(ui, height, |ui| {
                ui.add(egui::Label::new(egui::RichText::new(text).size(12.5).color(tone)).wrap());
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    action.is_some_and(|action| small_action(ui, action))
                })
                .inner
            })
        })
        .inner
}

/// Marks what the last preset switch turned on.
pub fn change_dot(ui: &mut egui::Ui) {
    let (rect, response) = ui.allocate_exact_size(egui::vec2(6.0, 6.0), egui::Sense::hover());
    ui.painter()
        .circle_filled(rect.center(), 3.0, palette::ACCENT_HOVER);
    response.on_hover_text(CHANGE_DOT_HOVER);
}

const CHANGE_DOT_HOVER: &str = "Turned on by the preset";

/// A checkbox that holds the change dot inside its own rect, so a wrapping row moves them
/// to the next line together.
pub fn marked_checkbox(
    ui: &mut egui::Ui,
    checked: &mut bool,
    text: egui::RichText,
    hover: &str,
    marked: bool,
) -> egui::Response {
    if !marked {
        return ui.checkbox(checked, text).on_hover_text(hover);
    }
    let dot = egui::Atom::custom(egui::IdSalt::new("change_dot"), egui::vec2(6.0, 6.0));
    let response = ui.add(egui::Checkbox::new(checked, (text, dot)));
    // The checkbox frame has no margin, so the last atom ends at the right edge.
    ui.painter().circle_filled(
        response.rect.right_center() - egui::vec2(3.0, 0.0),
        3.0,
        palette::ACCENT_HOVER,
    );
    response.on_hover_ui(|ui| {
        ui.label(hover);
        ui.label(theme::caption_text(CHANGE_DOT_HOVER));
    })
}

/// A right-aligned row of dialog buttons. A plain right-to-left layout fills the height left
/// in a dialog, and the dialog then keeps that height after its content shrinks.
pub fn button_row<R>(ui: &mut egui::Ui, add_contents: impl FnOnce(&mut egui::Ui) -> R) -> R {
    ui.allocate_ui_with_layout(
        egui::vec2(ui.available_width(), 0.0),
        egui::Layout::right_to_left(egui::Align::Center),
        add_contents,
    )
    .inner
}

pub fn indented<R>(ui: &mut egui::Ui, add_contents: impl FnOnce(&mut egui::Ui) -> R) -> R {
    ui.horizontal(|ui| {
        ui.add_space(28.0);
        ui.vertical(add_contents).inner
    })
    .inner
}
