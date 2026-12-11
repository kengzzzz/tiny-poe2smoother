use eframe::egui;
use eframe::egui::Color32;

pub mod palette {
    use eframe::egui::Color32;

    pub const BG_APP: Color32 = Color32::from_rgb(11, 14, 20);
    pub const BG_CARD: Color32 = Color32::from_rgb(20, 26, 37);
    pub const BG_ELEVATED: Color32 = Color32::from_rgb(28, 36, 51);
    pub const BG_ACTIVE: Color32 = Color32::from_rgb(36, 46, 64);

    pub const BORDER: Color32 = Color32::from_rgb(42, 52, 71);
    pub const BORDER_FAINT: Color32 = Color32::from_rgb(30, 38, 53);

    pub const ACCENT: Color32 = Color32::from_rgb(20, 184, 166);
    pub const ACCENT_HOVER: Color32 = Color32::from_rgb(45, 212, 191);
    pub const ACCENT_ACTIVE: Color32 = Color32::from_rgb(13, 148, 136);

    pub const TEXT: Color32 = Color32::from_rgb(230, 237, 247);
    pub const TEXT_SOFT: Color32 = Color32::from_rgb(196, 206, 220);
    pub const TEXT_MUTED: Color32 = Color32::from_rgb(148, 163, 184);
    pub const TEXT_FAINT: Color32 = Color32::from_rgb(138, 151, 171);
    pub const TEXT_ON_ACCENT: Color32 = Color32::from_rgb(6, 24, 22);

    pub const SUCCESS: Color32 = Color32::from_rgb(52, 211, 153);
    pub const WARNING: Color32 = Color32::from_rgb(250, 190, 88);
    pub const ERROR: Color32 = Color32::from_rgb(244, 113, 116);
    pub const NEUTRAL: Color32 = TEXT_MUTED;
}

pub const FAMILY_MEDIUM: &str = "inter-medium";
pub const FAMILY_SEMIBOLD: &str = "inter-semibold";

pub fn family_medium() -> egui::FontFamily {
    egui::FontFamily::Name(FAMILY_MEDIUM.into())
}

pub fn family_semibold() -> egui::FontFamily {
    egui::FontFamily::Name(FAMILY_SEMIBOLD.into())
}

pub fn install_fonts(ctx: &egui::Context) {
    use egui::{FontData, FontDefinitions, FontFamily};
    use std::sync::Arc;

    let mut fonts = FontDefinitions::default();
    fonts.font_data.insert(
        "inter".into(),
        Arc::new(FontData::from_static(include_bytes!(
            "../../assets/fonts/Inter-Regular.ttf"
        ))),
    );
    fonts.font_data.insert(
        FAMILY_MEDIUM.into(),
        Arc::new(FontData::from_static(include_bytes!(
            "../../assets/fonts/Inter-Medium.ttf"
        ))),
    );
    fonts.font_data.insert(
        FAMILY_SEMIBOLD.into(),
        Arc::new(FontData::from_static(include_bytes!(
            "../../assets/fonts/Inter-SemiBold.ttf"
        ))),
    );
    // egui 0.37 ships no emoji font. This subset holds only the color picker's copy button
    // glyph, at the scale egui uses for Noto Emoji.
    fonts.font_data.insert(
        "noto-emoji".into(),
        Arc::new(
            FontData::from_static(include_bytes!("../../assets/fonts/NotoEmoji-Subset.ttf")).tweak(
                egui::FontTweak {
                    scale: 0.81,
                    ..Default::default()
                },
            ),
        ),
    );

    // Inter first. egui defaults stay as fallbacks for emoji and symbols.
    let proportional = fonts
        .families
        .get_mut(&FontFamily::Proportional)
        .expect("proportional family exists");
    proportional.insert(0, "inter".into());
    proportional.push("noto-emoji".into());
    fonts.families.insert(
        FontFamily::Name(FAMILY_MEDIUM.into()),
        vec![FAMILY_MEDIUM.into(), "inter".into()],
    );
    fonts.families.insert(
        FontFamily::Name(FAMILY_SEMIBOLD.into()),
        vec![FAMILY_SEMIBOLD.into(), "inter".into()],
    );
    ctx.set_fonts(fonts);
}

pub fn install_style(ctx: &egui::Context) {
    use palette::{
        ACCENT, ACCENT_ACTIVE, BG_ACTIVE, BG_APP, BG_CARD, BG_ELEVATED, BORDER, BORDER_FAINT, TEXT,
        TEXT_FAINT,
    };

    // Otherwise egui follows the OS theme and uses its stock light style.
    ctx.set_theme(egui::Theme::Dark);

    let mut visuals = egui::Visuals::dark();

    visuals.panel_fill = BG_APP;
    visuals.window_fill = BG_CARD;
    visuals.faint_bg_color = BG_ELEVATED;
    visuals.extreme_bg_color = Color32::from_rgb(8, 10, 15);
    visuals.code_bg_color = BG_ELEVATED;
    visuals.window_corner_radius = egui::CornerRadius::same(10);
    visuals.window_stroke = egui::Stroke::new(1.0, BORDER);
    visuals.window_shadow = egui::epaint::Shadow {
        offset: [0, 6],
        blur: 24,
        spread: 0,
        color: Color32::from_black_alpha(120),
    };

    visuals.hyperlink_color = ACCENT;
    visuals.selection = egui::style::Selection {
        bg_fill: ACCENT.gamma_multiply(0.35),
        stroke: egui::Stroke::new(1.0, ACCENT),
    };
    visuals.slider_trailing_fill = true;
    visuals.weak_text_color = Some(TEXT_FAINT);

    visuals.widgets.noninteractive.bg_fill = BG_CARD;
    visuals.widgets.noninteractive.weak_bg_fill = BG_CARD;
    visuals.widgets.noninteractive.bg_stroke = egui::Stroke::new(1.0, BORDER_FAINT);
    visuals.widgets.noninteractive.fg_stroke = egui::Stroke::new(1.0, TEXT);
    visuals.widgets.noninteractive.corner_radius = egui::CornerRadius::same(8);

    visuals.widgets.inactive.bg_fill = BG_ELEVATED;
    visuals.widgets.inactive.weak_bg_fill = BG_ELEVATED;
    visuals.widgets.inactive.bg_stroke = egui::Stroke::new(1.0, BORDER);
    visuals.widgets.inactive.fg_stroke = egui::Stroke::new(1.0, TEXT);
    visuals.widgets.inactive.corner_radius = egui::CornerRadius::same(8);

    visuals.widgets.hovered.bg_fill = BG_ACTIVE;
    visuals.widgets.hovered.weak_bg_fill = BG_ACTIVE;
    visuals.widgets.hovered.bg_stroke = egui::Stroke::new(1.0, ACCENT);
    visuals.widgets.hovered.fg_stroke = egui::Stroke::new(1.5, TEXT);
    visuals.widgets.hovered.corner_radius = egui::CornerRadius::same(8);
    visuals.widgets.hovered.expansion = 1.0;

    visuals.widgets.active.bg_fill = ACCENT_ACTIVE;
    visuals.widgets.active.weak_bg_fill = ACCENT_ACTIVE;
    visuals.widgets.active.bg_stroke = egui::Stroke::new(1.0, ACCENT);
    visuals.widgets.active.fg_stroke = egui::Stroke::new(1.5, Color32::WHITE);
    visuals.widgets.active.corner_radius = egui::CornerRadius::same(8);

    visuals.widgets.open.bg_fill = BG_ELEVATED;
    visuals.widgets.open.weak_bg_fill = BG_ELEVATED;
    visuals.widgets.open.bg_stroke = egui::Stroke::new(1.0, BORDER);
    visuals.widgets.open.fg_stroke = egui::Stroke::new(1.0, TEXT);
    visuals.widgets.open.corner_radius = egui::CornerRadius::same(8);

    ctx.set_visuals(visuals);

    let mut style = (*ctx.global_style()).clone();
    style.spacing.item_spacing = egui::vec2(8.0, 6.0);
    style.spacing.button_padding = egui::vec2(14.0, 7.0);
    style.spacing.icon_width = 16.0;
    style.spacing.icon_width_inner = 9.0;
    style.spacing.slider_width = 160.0;

    use egui::{FontFamily, FontId, TextStyle};
    style
        .text_styles
        .insert(TextStyle::Heading, FontId::new(15.0, family_semibold()));
    style
        .text_styles
        .insert(TextStyle::Body, FontId::new(13.5, FontFamily::Proportional));
    style
        .text_styles
        .insert(TextStyle::Button, FontId::new(13.5, family_medium()));
    style.text_styles.insert(
        TextStyle::Small,
        FontId::new(11.5, FontFamily::Proportional),
    );
    style.text_styles.insert(
        TextStyle::Monospace,
        FontId::new(12.5, FontFamily::Monospace),
    );
    ctx.set_global_style(style);

    ctx.options_mut(|options| options.zoom_with_keyboard = false);
}

pub fn title_text(text: &str) -> egui::RichText {
    egui::RichText::new(text)
        .size(22.0)
        .family(family_semibold())
        .color(palette::TEXT)
}

pub fn heading_text(text: &str) -> egui::RichText {
    egui::RichText::new(text)
        .size(15.0)
        .family(family_semibold())
        .color(palette::TEXT)
}

pub fn caption_text(text: &str) -> egui::RichText {
    egui::RichText::new(text)
        .size(11.5)
        .color(palette::TEXT_MUTED)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn style_survives_a_light_system_theme() {
        let ctx = egui::Context::default();
        install_style(&ctx);
        let input = egui::RawInput {
            system_theme: Some(egui::Theme::Light),
            ..Default::default()
        };
        ctx.run_ui(input, |_| {}).drop_without_applying_deltas();
        let style = ctx.global_style();
        assert!(style.visuals.dark_mode);
        assert_eq!(style.spacing.button_padding, egui::vec2(14.0, 7.0));
    }

    #[test]
    fn zoom_keys_do_nothing() {
        let ctx = egui::Context::default();
        install_style(&ctx);
        for key in [egui::Key::Plus, egui::Key::Equals, egui::Key::Plus] {
            let input = egui::RawInput {
                events: vec![egui::Event::Key {
                    key,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers::COMMAND,
                }],
                ..Default::default()
            };
            ctx.run_ui(input, |_| {}).drop_without_applying_deltas();
        }
        ctx.run_ui(egui::RawInput::default(), |_| {})
            .drop_without_applying_deltas();
        assert_eq!(ctx.zoom_factor().to_bits(), 1.0_f32.to_bits());
    }
}
