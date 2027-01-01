//! Waterwolf Sonnet visual identity: steel-and-ice-blue chrome taken from the
//! wolf-and-globe logo, with floating glass panels and a violet private mode.

use egui::{Color32, Context, FontData, FontDefinitions, FontFamily, FontId, Visuals};

pub const TABBAR_H: f32 = 42.0;
pub const TOOLBAR_H: f32 = 46.0;
pub const CHROME_H: f32 = TABBAR_H + TOOLBAR_H;
pub const VERTICAL_TABS_W: f32 = 228.0;
pub const VERTICAL_HEADER_H: f32 = 52.0;
pub const CONTENT_RADIUS: u8 = 11;
pub const CONTENT_MARGIN: f32 = 6.0;

use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};

static LIGHT: AtomicBool = AtomicBool::new(false);
static PRESET: AtomicU8 = AtomicU8::new(0);

pub fn set_light(light: bool) {
    LIGHT.store(light, Ordering::Relaxed);
}

pub fn set_preset(preset: &str) {
    let code = match preset {
        "light" => 1,
        "high_contrast" => 2,
        "sepia" => 3,
        _ => 0,
    };
    PRESET.store(code, Ordering::Relaxed);
    if code == 1 || code == 3 {
        LIGHT.store(true, Ordering::Relaxed);
    } else if code == 0 || code == 2 {
        LIGHT.store(false, Ordering::Relaxed);
    }
}

pub fn preset() -> u8 {
    PRESET.load(Ordering::Relaxed)
}

pub fn is_light() -> bool {
    LIGHT.load(Ordering::Relaxed)
}

fn pick(dark: Color32, light: Color32) -> Color32 {
    match preset() {
        2 => {
            if dark.r() < 100 { Color32::from_rgb(0x00, 0x00, 0x00) } else { Color32::WHITE }
        },
        3 => {
            if is_light() { light } else { dark }
        },
        _ => if is_light() { light } else { dark },
    }
}

fn pick_custom(dark: Color32, light: Color32, hc: Color32, sepia: Color32) -> Color32 {
    match preset() {
        2 => hc,
        3 => sepia,
        _ => if is_light() { light } else { dark },
    }
}

// Sonnet palette: chromeTop #142033, chromeBottom #0B111C, surface #151C29,
// accent #3CBBF5 in the dark; #E7EEF6 / #DDE5EF / white / #0A7FC2 in the light.
pub fn chrome_top() -> Color32 { pick_custom(Color32::from_rgb(0x14, 0x20, 0x33), Color32::from_rgb(0xe7, 0xee, 0xf6), Color32::BLACK, Color32::from_rgb(0xef, 0xe4, 0xcf)) }
pub fn chrome_bottom() -> Color32 { pick_custom(Color32::from_rgb(0x0b, 0x11, 0x1c), Color32::from_rgb(0xdd, 0xe5, 0xef), Color32::from_rgb(0x10, 0x10, 0x10), Color32::from_rgb(0xe7, 0xda, 0xbf)) }
pub fn bg_chrome() -> Color32 { chrome_top() }
pub fn bg_toolbar() -> Color32 { chrome_top() }
pub fn surface() -> Color32 { pick_custom(Color32::from_rgb(0x15, 0x1c, 0x29), Color32::WHITE, Color32::from_rgb(0x08, 0x08, 0x08), Color32::from_rgb(0xfa, 0xf3, 0xe6)) }
pub fn bg_omnibox() -> Color32 { pick_custom(Color32::from_rgb(0x0d, 0x16, 0x24), Color32::from_rgb(0xf7, 0xfa, 0xfd), Color32::from_rgb(0x08, 0x08, 0x08), Color32::from_rgb(0xff, 0xfb, 0xf2)) }
pub fn bg_omnibox_focus() -> Color32 { pick_custom(Color32::from_rgb(0x0a, 0x12, 0x1e), Color32::from_rgb(0xff, 0xff, 0xff), Color32::from_rgb(0x00, 0x00, 0x00), Color32::from_rgb(0xff, 0xff, 0xff)) }
pub fn border_subtle() -> Color32 { pick_custom(Color32::from_rgb(0x2d, 0x38, 0x4c), Color32::from_rgb(0xd2, 0xda, 0xe6), Color32::WHITE, Color32::from_rgb(0xcd, 0xbd, 0x9f)) }
pub fn hairline() -> Color32 { border_subtle() }
pub fn border_focus() -> Color32 { accent() }
pub fn accent() -> Color32 { pick_custom(Color32::from_rgb(0x3c, 0xbb, 0xf5), Color32::from_rgb(0x0a, 0x7f, 0xc2), Color32::from_rgb(0xff, 0xe6, 0x00), Color32::from_rgb(0x8b, 0x5e, 0x2b)) }
pub fn accent_deep() -> Color32 { pick_custom(Color32::from_rgb(0x1b, 0x8f, 0xd0), Color32::from_rgb(0x08, 0x66, 0xa0), Color32::from_rgb(0xff, 0xe6, 0x00), Color32::from_rgb(0x7a, 0x50, 0x20)) }
pub fn text() -> Color32 { pick_custom(Color32::from_rgb(0xf0, 0xf4, 0xfa), Color32::from_rgb(0x18, 0x20, 0x2e), Color32::WHITE, Color32::from_rgb(0x3b, 0x2d, 0x1b)) }
pub fn text_muted() -> Color32 { pick_custom(Color32::from_rgb(0x9a, 0xa7, 0xbc), Color32::from_rgb(0x52, 0x60, 0x78), Color32::from_rgb(0xe0, 0xe0, 0xe0), Color32::from_rgb(0x6f, 0x5a, 0x3d)) }
pub fn text_faint() -> Color32 { pick_custom(Color32::from_rgb(0x64, 0x71, 0x88), Color32::from_rgb(0x7b, 0x87, 0x9b), Color32::from_rgb(0xb0, 0xb0, 0xb0), Color32::from_rgb(0x8c, 0x77, 0x58)) }
pub fn danger() -> Color32 { pick_custom(Color32::from_rgb(0xe5, 0x48, 0x4d), Color32::from_rgb(0xc9, 0x34, 0x3b), Color32::from_rgb(0xff, 0x55, 0x55), Color32::from_rgb(0xb0, 0x2a, 0x2a)) }
pub fn success() -> Color32 { pick_custom(Color32::from_rgb(0x4c, 0xc3, 0x7a), Color32::from_rgb(0x1f, 0x8f, 0x4d), Color32::from_rgb(0x00, 0xff, 0x66), Color32::from_rgb(0x2f, 0x7d, 0x32)) }
pub fn warning() -> Color32 { pick_custom(Color32::from_rgb(0xf0, 0x9a, 0x3c), Color32::from_rgb(0xc2, 0x6a, 0x0a), Color32::from_rgb(0xff, 0xb0, 0x00), Color32::from_rgb(0xa5, 0x5a, 0x12)) }
pub fn start_top() -> Color32 { pick_custom(Color32::from_rgb(0x0b, 0x11, 0x1c), Color32::from_rgb(0xe7, 0xee, 0xf6), Color32::BLACK, Color32::from_rgb(0xef, 0xe4, 0xcf)) }
pub fn start_bottom() -> Color32 { pick_custom(Color32::from_rgb(0x0b, 0x11, 0x1c), Color32::from_rgb(0xdd, 0xe5, 0xef), Color32::from_rgb(0x10, 0x10, 0x10), Color32::from_rgb(0xe7, 0xda, 0xbf)) }
pub fn page_bg() -> Color32 { surface() }
pub fn sidebar_bg() -> Color32 { pick_custom(Color32::from_rgb(0x10, 0x18, 0x28), Color32::from_rgb(0xe1, 0xe9, 0xf3), Color32::from_rgb(0x08, 0x08, 0x08), Color32::from_rgb(0xeb, 0xdf, 0xc7)) }
pub fn footer_bg() -> Color32 { pick_custom(Color32::from_rgb(0x0b, 0x11, 0x1c), Color32::from_rgb(0xdd, 0xe5, 0xef), Color32::from_rgb(0x08, 0x08, 0x08), Color32::from_rgb(0xe7, 0xda, 0xbf)) }
#[allow(dead_code)]
pub fn card_bg() -> Color32 { pick(Color32::from_rgb(0x18, 0x20, 0x30), Color32::WHITE) }
pub fn panel_bg() -> Color32 { pick_custom(Color32::from_rgb(0x15, 0x1c, 0x29), Color32::WHITE, Color32::from_rgb(0x10, 0x10, 0x10), Color32::from_rgb(0xfa, 0xf3, 0xe6)) }
pub fn private_accent() -> Color32 { pick_custom(Color32::from_rgb(0x7a, 0x4f, 0xe0), Color32::from_rgb(0x6c, 0x45, 0xd4), Color32::from_rgb(0xcc, 0x99, 0xff), Color32::from_rgb(0x7a, 0x4f, 0xe0)) }

/// Translucent overlay used for hover/selection: white on dark, black on light.
pub fn overlay(alpha: u8) -> Color32 {
    if is_light() {
        Color32::from_rgba_unmultiplied(0, 0, 0, alpha)
    } else {
        Color32::from_rgba_unmultiplied(255, 255, 255, alpha)
    }
}

/// Fill of the active tab / selected row (white 13% on dark, white 95% on light).
pub fn tab_active() -> Color32 {
    if is_light() {
        Color32::from_rgba_unmultiplied(255, 255, 255, 242)
    } else {
        Color32::from_rgba_unmultiplied(255, 255, 255, 33)
    }
}

pub fn hover_bg() -> Color32 {
    if is_light() {
        Color32::from_rgba_unmultiplied(0, 0, 0, 15)
    } else {
        Color32::from_rgba_unmultiplied(255, 255, 255, 20)
    }
}

/// Omnibox / glass field background (black 28% on dark, white 85% on light).
pub fn field_bg() -> Color32 {
    if preset() == 2 || preset() == 3 {
        return bg_omnibox();
    }
    if is_light() {
        Color32::from_rgba_unmultiplied(255, 255, 255, 217)
    } else {
        Color32::from_rgba_unmultiplied(0, 0, 0, 71)
    }
}

pub fn glass_fill() -> Color32 {
    if is_light() {
        Color32::from_rgba_unmultiplied(255, 255, 255, 210)
    } else {
        Color32::from_rgba_unmultiplied(21, 28, 41, 224)
    }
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
    add_font(
        &mut fonts,
        "unbounded-bold",
        include_bytes!("../../../assets/fonts/static/Unbounded-Bold.ttf"),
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
        family(&["unbounded-bold", "golos-semibold", "Ubuntu-Light"]),
    );

    ctx.set_fonts(fonts);

    let mut visuals = if preset() == 2 {
        Visuals::dark()
    } else if is_light() {
        Visuals::light()
    } else {
        Visuals::dark()
    };
    visuals.panel_fill = bg_chrome();
    visuals.window_fill = panel_bg();
    visuals.extreme_bg_color = bg_omnibox();
    visuals.faint_bg_color = pick(Color32::from_rgb(0x18, 0x20, 0x30), Color32::from_rgb(0xed, 0xf1, 0xf7));
    visuals.override_text_color = Some(text());
    visuals.selection.bg_fill = accent_deep();
    visuals.selection.stroke = egui::Stroke::new(1.0, Color32::WHITE);
    visuals.window_stroke = egui::Stroke::new(1.0, border_subtle());
    visuals.window_corner_radius = egui::CornerRadius::same(12);
    visuals.widgets.noninteractive.bg_stroke = egui::Stroke::new(1.0, border_subtle());
    visuals.widgets.inactive.weak_bg_fill = Color32::TRANSPARENT;
    visuals.widgets.hovered.weak_bg_fill = hover_bg();
    visuals.widgets.active.weak_bg_fill = overlay(34);
    ctx.set_visuals(visuals);

    ctx.all_styles_mut(|style| {
        style.spacing.item_spacing = egui::vec2(8.0, 6.0);
        style.spacing.button_padding = egui::vec2(10.0, 5.0);
        style.text_styles.insert(
            egui::TextStyle::Body,
            FontId::new(13.0, FontFamily::Proportional),
        );
        style.text_styles.insert(
            egui::TextStyle::Button,
            FontId::new(13.0, FontFamily::Proportional),
        );
        style.text_styles.insert(
            egui::TextStyle::Small,
            FontId::new(11.5, FontFamily::Proportional),
        );
        style.text_styles.insert(
            egui::TextStyle::Heading,
            FontId::new(19.0, semibold()),
        );
        style.text_styles.insert(
            egui::TextStyle::Monospace,
            FontId::new(12.5, FontFamily::Monospace),
        );
    });

    ctx.options_mut(|options| {
        options.zoom_with_keyboard = false;
        options.fallback_theme = if is_light() { egui::Theme::Light } else { egui::Theme::Dark };
    });
}
