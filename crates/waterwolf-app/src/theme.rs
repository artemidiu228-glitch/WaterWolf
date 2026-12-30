//! Waterwolf visual identity: dark steel chrome with glacier-blue accents taken
//! from the wolf-and-globe logo.

use egui::{Color32, Context, FontData, FontDefinitions, FontFamily, FontId, Visuals};

pub const TABBAR_H: f32 = 40.0;
pub const TOOLBAR_H: f32 = 40.0;
pub const CHROME_H: f32 = TABBAR_H + TOOLBAR_H;
pub const VERTICAL_TABS_W: f32 = 200.0;
pub const VERTICAL_HEADER_H: f32 = 48.0;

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
            // High contrast: near-black surfaces with bright text.
            if dark.r() < 100 { Color32::from_rgb(0x00, 0x00, 0x00) } else { Color32::WHITE }
        },
        3 => {
            // Sepia: warm paper tones.
            if is_light() {
                let _ = dark;
                light
            } else {
                dark
            }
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

pub fn bg_chrome() -> Color32 { pick_custom(Color32::from_rgb(0x12, 0x15, 0x1d), Color32::from_rgb(0xe8, 0xec, 0xf3), Color32::BLACK, Color32::from_rgb(0xef, 0xe4, 0xcf)) }
pub fn bg_toolbar() -> Color32 { pick_custom(Color32::from_rgb(0x1d, 0x22, 0x2e), Color32::from_rgb(0xf5, 0xf7, 0xfb), Color32::from_rgb(0x10, 0x10, 0x10), Color32::from_rgb(0xf7, 0xef, 0xdf)) }
pub fn bg_omnibox() -> Color32 { pick_custom(Color32::from_rgb(0x12, 0x16, 0x20), Color32::from_rgb(0xff, 0xff, 0xff), Color32::from_rgb(0x08, 0x08, 0x08), Color32::from_rgb(0xff, 0xfb, 0xf2)) }
pub fn bg_omnibox_focus() -> Color32 { pick_custom(Color32::from_rgb(0x0d, 0x11, 0x18), Color32::from_rgb(0xff, 0xff, 0xff), Color32::from_rgb(0x00, 0x00, 0x00), Color32::from_rgb(0xff, 0xff, 0xff)) }
pub fn border_subtle() -> Color32 { pick_custom(Color32::from_rgb(0x2b, 0x33, 0x45), Color32::from_rgb(0xc8, 0xd1, 0xdf), Color32::WHITE, Color32::from_rgb(0xcd, 0xbd, 0x9f)) }
pub fn border_focus() -> Color32 { pick_custom(Color32::from_rgb(0x4d, 0xa8, 0xff), Color32::from_rgb(0x1f, 0x6f, 0xd1), Color32::from_rgb(0xff, 0xe6, 0x00), Color32::from_rgb(0x8b, 0x5e, 0x2b)) }
pub fn accent() -> Color32 { pick_custom(Color32::from_rgb(0x4d, 0xa8, 0xff), Color32::from_rgb(0x1f, 0x6f, 0xd1), Color32::from_rgb(0xff, 0xe6, 0x00), Color32::from_rgb(0x8b, 0x5e, 0x2b)) }
pub fn accent_deep() -> Color32 { pick_custom(Color32::from_rgb(0x1f, 0x6f, 0xd1), Color32::from_rgb(0x15, 0x5b, 0xb0), Color32::from_rgb(0xff, 0xe6, 0x00), Color32::from_rgb(0x7a, 0x50, 0x20)) }
pub fn text() -> Color32 { pick_custom(Color32::from_rgb(0xe8, 0xed, 0xf5), Color32::from_rgb(0x18, 0x20, 0x2e), Color32::WHITE, Color32::from_rgb(0x3b, 0x2d, 0x1b)) }
pub fn text_muted() -> Color32 { pick_custom(Color32::from_rgb(0x93, 0x9f, 0xb5), Color32::from_rgb(0x52, 0x60, 0x78), Color32::from_rgb(0xe0, 0xe0, 0xe0), Color32::from_rgb(0x6f, 0x5a, 0x3d)) }
pub fn text_faint() -> Color32 { pick_custom(Color32::from_rgb(0x62, 0x6e, 0x84), Color32::from_rgb(0x7b, 0x87, 0x9b), Color32::from_rgb(0xb0, 0xb0, 0xb0), Color32::from_rgb(0x8c, 0x77, 0x58)) }
pub fn danger() -> Color32 { pick_custom(Color32::from_rgb(0xe5, 0x48, 0x4d), Color32::from_rgb(0xc9, 0x34, 0x3b), Color32::from_rgb(0xff, 0x55, 0x55), Color32::from_rgb(0xb0, 0x2a, 0x2a)) }
pub fn start_top() -> Color32 { pick_custom(Color32::from_rgb(0x0e, 0x12, 0x1a), Color32::from_rgb(0xf2, 0xf5, 0xfa), Color32::BLACK, Color32::from_rgb(0xf4, 0xeb, 0xd8)) }
pub fn start_bottom() -> Color32 { pick_custom(Color32::from_rgb(0x17, 0x1e, 0x2c), Color32::from_rgb(0xdc, 0xe5, 0xf1), Color32::from_rgb(0x10, 0x10, 0x10), Color32::from_rgb(0xe7, 0xda, 0xbf)) }
pub fn page_bg() -> Color32 { pick_custom(Color32::from_rgb(0x16, 0x1a, 0x24), Color32::from_rgb(0xf2, 0xf5, 0xfa), Color32::from_rgb(0x08, 0x08, 0x08), Color32::from_rgb(0xf4, 0xeb, 0xd8)) }
pub fn sidebar_bg() -> Color32 { pick_custom(Color32::from_rgb(0x13, 0x17, 0x20), Color32::from_rgb(0xe9, 0xed, 0xf4), Color32::from_rgb(0x08, 0x08, 0x08), Color32::from_rgb(0xeb, 0xdf, 0xc7)) }
pub fn footer_bg() -> Color32 { pick_custom(Color32::from_rgb(0x12, 0x16, 0x1f), Color32::from_rgb(0xe4, 0xe9, 0xf1), Color32::from_rgb(0x08, 0x08, 0x08), Color32::from_rgb(0xe7, 0xda, 0xbf)) }
#[allow(dead_code)]
pub fn card_bg() -> Color32 { pick(Color32::from_rgb(0x16, 0x1b, 0x26), Color32::from_rgb(0xff, 0xff, 0xff)) }
pub fn panel_bg() -> Color32 { pick_custom(Color32::from_rgb(0x1a, 0x1f, 0x2b), Color32::from_rgb(0xff, 0xff, 0xff), Color32::from_rgb(0x10, 0x10, 0x10), Color32::from_rgb(0xfa, 0xf3, 0xe6)) }

/// Translucent overlay used for hover/selection: white on dark, black on light.
pub fn overlay(alpha: u8) -> Color32 {
    if is_light() {
        Color32::from_rgba_premultiplied(0, 0, 0, alpha)
    } else {
        Color32::from_rgba_premultiplied(alpha, alpha, alpha, alpha)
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
    visuals.faint_bg_color = pick(Color32::from_rgb(0x17, 0x1c, 0x27), Color32::from_rgb(0xed, 0xf1, 0xf7));
    visuals.override_text_color = Some(text());
    visuals.selection.bg_fill = accent_deep();
    visuals.selection.stroke = egui::Stroke::new(1.0, if is_light() { Color32::WHITE } else { Color32::WHITE });
    visuals.window_stroke = egui::Stroke::new(1.0, border_subtle());
    visuals.window_corner_radius = egui::CornerRadius::same(10);
    visuals.widgets.noninteractive.bg_stroke = egui::Stroke::new(1.0, border_subtle());
    visuals.widgets.inactive.weak_bg_fill = Color32::TRANSPARENT;
    visuals.widgets.hovered.weak_bg_fill = overlay(22);
    visuals.widgets.active.weak_bg_fill = overlay(34);
    ctx.set_visuals(visuals);

    ctx.options_mut(|options| {
        options.zoom_with_keyboard = false;
        options.fallback_theme = if is_light() { egui::Theme::Light } else { egui::Theme::Dark };
    });
}
