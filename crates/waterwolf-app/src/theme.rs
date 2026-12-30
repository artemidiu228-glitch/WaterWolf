//! Waterwolf visual identity: dark steel chrome with glacier-blue accents taken
//! from the wolf-and-globe logo.

use egui::{Color32, Context, FontData, FontDefinitions, FontFamily, FontId, Visuals};

pub const TABBAR_H: f32 = 40.0;
pub const TOOLBAR_H: f32 = 40.0;
pub const CHROME_H: f32 = TABBAR_H + TOOLBAR_H;
pub const VERTICAL_TABS_W: f32 = 200.0;
pub const VERTICAL_HEADER_H: f32 = 48.0;

pub const BG_CHROME: Color32 = Color32::from_rgb(0x12, 0x15, 0x1d);
pub const BG_TOOLBAR: Color32 = Color32::from_rgb(0x1d, 0x22, 0x2e);
pub const BG_OMNIBOX: Color32 = Color32::from_rgb(0x12, 0x16, 0x20);
pub const BG_OMNIBOX_FOCUS: Color32 = Color32::from_rgb(0x0d, 0x11, 0x18);
pub const BORDER_SUBTLE: Color32 = Color32::from_rgb(0x2b, 0x33, 0x45);
pub const BORDER_FOCUS: Color32 = Color32::from_rgb(0x4d, 0xa8, 0xff);
pub const ACCENT: Color32 = Color32::from_rgb(0x4d, 0xa8, 0xff);
pub const ACCENT_DEEP: Color32 = Color32::from_rgb(0x1f, 0x6f, 0xd1);
pub const TEXT: Color32 = Color32::from_rgb(0xe8, 0xed, 0xf5);
pub const TEXT_MUTED: Color32 = Color32::from_rgb(0x93, 0x9f, 0xb5);
pub const TEXT_FAINT: Color32 = Color32::from_rgb(0x62, 0x6e, 0x84);
pub const DANGER: Color32 = Color32::from_rgb(0xe5, 0x48, 0x4d);
pub const START_TOP: Color32 = Color32::from_rgb(0x0e, 0x12, 0x1a);
pub const START_BOTTOM: Color32 = Color32::from_rgb(0x17, 0x1e, 0x2c);
pub const PANEL_BG: Color32 = Color32::from_rgb(0x1a, 0x1f, 0x2b);

/// Translucent white used for hover/selection overlays.
pub const fn overlay(alpha: u8) -> Color32 {
    Color32::from_rgba_premultiplied(alpha, alpha, alpha, alpha)
}

pub fn semibold() -> FontFamily {
    FontFamily::Name("semibold".into())
}

pub fn display() -> FontFamily {
    FontFamily::Name("display".into())
}

pub fn font(size: f32) -> FontId {
    FontId::new(size, FontFamily::Proportional)
}

pub fn font_semibold(size: f32) -> FontId {
    FontId::new(size, semibold())
}

pub fn font_display(size: f32) -> FontId {
    FontId::new(size, display())
}

fn add_font(fonts: &mut FontDefinitions, name: &str, bytes: &'static [u8]) {
    fonts
        .font_data
        .insert(name.to_owned(), FontData::from_static(bytes).into());
}

fn family(names: &[&str]) -> Vec<String> {
    let fallbacks = ["egui-icons", "NotoEmoji-Regular", "emoji-icon-font"];
    names
        .iter()
        .chain(fallbacks.iter())
        .map(|name| (*name).to_owned())
        .collect()
}

pub fn configure(ctx: &Context) {
    let mut fonts = FontDefinitions::default();

    // Golos Text — UI face: Cyrillic-native humanist sans with open apertures.
    add_font(
        &mut fonts,
        "golos-regular",
        include_bytes!("../../../assets/fonts/static/GolosText-Regular.ttf"),
    );
    add_font(
        &mut fonts,
        "golos-medium",
        include_bytes!("../../../assets/fonts/static/GolosText-Medium.ttf"),
    );
    add_font(
        &mut fonts,
        "golos-semibold",
        include_bytes!("../../../assets/fonts/static/GolosText-SemiBold.ttf"),
    );
    // Unbounded — geometric display face for the Waterwolf wordmark.
    add_font(
        &mut fonts,
        "unbounded-semibold",
        include_bytes!("../../../assets/fonts/static/Unbounded-SemiBold.ttf"),
    );

    fonts.families.insert(
        FontFamily::Proportional,
        family(&["golos-regular", "golos-medium", "Ubuntu-Light"]),
    );
    fonts
        .families
        .insert(FontFamily::Monospace, family(&["Hack", "Ubuntu-Light"]));
    fonts.families.insert(
        semibold(),
        family(&[
            "golos-semibold",
            "golos-medium",
            "golos-regular",
            "Ubuntu-Light",
        ]),
    );
    fonts.families.insert(
        display(),
        family(&["unbounded-semibold", "golos-semibold", "Ubuntu-Light"]),
    );

    ctx.set_fonts(fonts);

    let mut visuals = Visuals::dark();
    visuals.panel_fill = BG_CHROME;
    visuals.window_fill = PANEL_BG;
    visuals.extreme_bg_color = BG_OMNIBOX;
    visuals.faint_bg_color = Color32::from_rgb(0x17, 0x1c, 0x27);
    visuals.override_text_color = Some(TEXT);
    visuals.selection.bg_fill = ACCENT_DEEP;
    visuals.selection.stroke = egui::Stroke::new(1.0, Color32::WHITE);
    visuals.window_stroke = egui::Stroke::new(1.0, BORDER_SUBTLE);
    visuals.window_corner_radius = egui::CornerRadius::same(10);
    visuals.widgets.noninteractive.bg_stroke = egui::Stroke::new(1.0, BORDER_SUBTLE);
    visuals.widgets.inactive.weak_bg_fill = Color32::TRANSPARENT;
    visuals.widgets.hovered.weak_bg_fill = overlay(22);
    visuals.widgets.active.weak_bg_fill = overlay(34);
    ctx.set_visuals(visuals);

    ctx.options_mut(|options| {
        options.zoom_with_keyboard = false;
        options.fallback_theme = egui::Theme::Dark;
    });
}
