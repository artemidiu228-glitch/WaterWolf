//! Embedded Waterwolf brand assets (the user's wolf-around-globe logo).

use egui::ColorImage;

const LOGO_128: &[u8] = include_bytes!("../../../logo/png/waterwolf-128.png");
const LOGO_64: &[u8] = include_bytes!("../../../logo/png/waterwolf-64.png");
const LOGO_32: &[u8] = include_bytes!("../../../logo/png/waterwolf-32.png");

fn decode_rgba(png: &[u8]) -> (u32, u32, Vec<u8>) {
    let image = image::load_from_memory(png)
        .expect("embedded Waterwolf logo must be a valid PNG")
        .to_rgba8();
    let (width, height) = image.dimensions();
    (width, height, image.into_raw())
}

fn color_image(png: &[u8]) -> ColorImage {
    let (width, height, rgba) = decode_rgba(png);
    ColorImage::from_rgba_unmultiplied([width as usize, height as usize], &rgba)
}

pub fn logo_large() -> ColorImage {
    color_image(LOGO_128)
}

pub fn logo_medium() -> ColorImage {
    color_image(LOGO_64)
}

pub fn logo_small() -> ColorImage {
    color_image(LOGO_32)
}

pub fn window_icon() -> winit::window::Icon {
    let (width, height, rgba) = decode_rgba(LOGO_64);
    winit::window::Icon::from_rgba(rgba, width, height).expect("valid window icon")
}
