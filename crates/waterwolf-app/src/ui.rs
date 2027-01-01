//! Firefox-like egui chrome for Waterwolf: tab strip, navigation toolbar,
//! omnibox, start page, menu and about dialog.

use std::rc::Rc;
use std::sync::Arc;

use egui::text::{CCursor, CCursorRange};
use egui::text_edit::TextEditState;
use egui::{
    Align2, Color32, CornerRadius, Id, Margin, Painter, Pos2, Rect, Sense, Stroke, StrokeKind, Ui,
    pos2, vec2,
};
use crate::engine::{Action, AppCore, Browser, Favicon, Tab, display_url};
use crate::favicons::QuickLink;
use crate::theme;


fn engine_name() -> &'static str {
    if cfg!(target_os = "macos") {
        "WKWebView (WebKit)"
    } else {
        "WebView2 (Chromium)"
    }
}

fn profile_hint() -> &'static str {
    if cfg!(target_os = "macos") {
        "~/Library/Application Support/Waterwolf"
    } else {
        "%LOCALAPPDATA%\\Waterwolf"
    }
}

fn vault_encryption_name() -> &'static str {
    if cfg!(target_os = "macos") {
        "macOS Keychain + AES-256-GCM"
    } else {
        "AES-256-GCM (PBKDF2) + Windows DPAPI"
    }
}


const OMNIBOX_ID: &str = "waterwolf-omnibox";
const START_SEARCH_ID: &str = "waterwolf-start-search";
const FIND_INPUT_ID: &str = "waterwolf-find-input";

fn omnibox_id() -> Id {
    Id::unique(OMNIBOX_ID)
}

fn start_search_id() -> Id {
    Id::unique(START_SEARCH_ID)
}

fn find_input_id() -> Id {
    Id::unique(FIND_INPUT_ID)
}

fn uv_full() -> Rect {
    Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0))
}

fn ellipsized(
    painter: &Painter,
    text: &str,
    font_id: egui::FontId,
    color: Color32,
    max_width: f32,
) -> Arc<egui::Galley> {
    let mut job = egui::text::LayoutJob::single_section(
        text.to_owned(),
        egui::TextFormat {
            font_id,
            color,
            ..Default::default()
        },
    );
    job.wrap = egui::text::TextWrapping {
        max_width: max_width.max(1.0),
        max_rows: 1,
        break_anywhere: true,
        overflow_character: Some('…'),
    };
    painter.layout_job(job)
}

/// Main UI entry point. Called from the eframe `App::ui` pass.
pub fn draw(ui: &mut Ui, core: &Rc<AppCore>, actions: &mut Vec<Action>) {
    let ctx = ui.ctx().clone();
    let mut browser = core.browser.borrow_mut();

    ensure_textures(&ctx, &mut browser);
    let browser_ref = &mut *browser;
    for tab in browser_ref.tabs.iter_mut() {
        refresh_favicon(&ctx, tab);
    }

    if browser.surrender_focus {
        browser.surrender_focus = false;
        ctx.memory_mut(|memory| {
            memory.surrender_focus(omnibox_id());
            memory.surrender_focus(start_search_id());
            memory.surrender_focus(find_input_id());
        });
    }

    let window_rect = ui.max_rect();
    let width = window_rect.width();
    let top = window_rect.top();
    let painter = ui.painter().clone();

    ctx.data_mut(|data| {
        data.insert_temp(
            Id::unique("waterwolf-maximized"),
            core.is_maximized(),
        );
    });
    let fullscreen = core.is_fullscreen();
    let app_mode = browser.app_mode && !fullscreen;
    let vertical_tabs = browser.settings.vertical_tabs && !fullscreen && !app_mode;
    let sidebar_visible = vertical_tabs && browser.sidebar_visible;
    let sidebar_w = if sidebar_visible {
        theme::VERTICAL_TABS_W
    } else {
        0.0
    };
    let header_h = if app_mode {
        32.0
    } else if vertical_tabs {
        theme::VERTICAL_HEADER_H
    } else {
        theme::CHROME_H
    };
    let bookmarks_bar = !fullscreen && !app_mode && browser.settings.show_bookmarks_bar;
    let bookmarks_h = if bookmarks_bar { 28.0 } else { 0.0 };
    let private_window = core.is_private_window()
        || browser.active_tab().is_some_and(|tab| tab.private);

    if !fullscreen && !app_mode {
        draw_backdrop(&painter, window_rect, private_window);
    }

    if !fullscreen {
        if app_mode {
            draw_app_mode_bar(ui, &ctx, &mut browser, actions, width, top);
        } else if vertical_tabs {
            draw_vertical_chrome(ui, &ctx, &mut browser, actions, window_rect);
        } else {
            draw_tab_strip(ui, &ctx, &mut browser, actions, width, top);
            draw_toolbar(
                ui,
                &ctx,
                &mut browser,
                actions,
                0.0,
                width,
                top + theme::TABBAR_H,
                theme::TOOLBAR_H,
                false,
            );
        }
        if bookmarks_bar {
            draw_bookmarks_bar(
                ui,
                &ctx,
                &mut browser,
                actions,
                Rect::from_min_max(
                    pos2(0.0, top + header_h),
                    pos2(width, top + header_h + bookmarks_h),
                ),
            );
        }
    }

    let content_rect = if fullscreen {
        window_rect
    } else if app_mode {
        Rect::from_min_max(
            pos2(window_rect.left(), top + header_h),
            window_rect.max,
        )
    } else {
        Rect::from_min_max(
            pos2(
                window_rect.left() + sidebar_w + theme::CONTENT_MARGIN,
                top + header_h + bookmarks_h + 2.0,
            ),
            pos2(
                window_rect.right() - theme::CONTENT_MARGIN,
                window_rect.bottom() - theme::CONTENT_MARGIN,
            ),
        )
    };
    let ppp = ctx.pixels_per_point();
    browser.content_rect = content_rect;
    let new_size = (
        (content_rect.width() * ppp).round().max(1.0) as u32,
        (content_rect.height() * ppp).round().max(1.0) as u32,
    );
    if browser.content_size_px != new_size {
        browser.content_size_px = new_size;
        ctx.request_repaint();
    }

    let is_start_page = browser.active_tab().is_some_and(|tab| tab.is_start_page());
    let internal_page = browser
        .active_tab()
        .filter(|tab| tab.is_internal())
        .and_then(|tab| tab.url.as_ref())
        .and_then(|url| url.host_str())
        .map(str::to_owned);

    if is_start_page {
        draw_start_page(ui, &ctx, &mut browser, actions, content_rect);
    } else if let Some(page) = internal_page {
        draw_internal_page(ui, &ctx, &mut browser, actions, content_rect, &page);
    } else {
        if let Some(tab_id) = browser.active_tab().map(|tab| tab.id) {
            egui::EmbeddedView::new(crate::engine::page_view_id(tab_id))
                .show_in(ui, content_rect);
        }
        draw_page_overlays(ui, &ctx, &browser, content_rect);
        draw_findbar(&ctx, &mut browser, actions, content_rect);
    }

    if !fullscreen && !app_mode {
        draw_content_frame(&painter, window_rect, content_rect, private_window);
    }

    if !fullscreen {
        draw_menu(&ctx, &mut browser, actions, width, top, header_h, window_rect.height());
        draw_profile_menu(&ctx, &mut browser, actions, width, top, header_h);
        draw_tab_menu(&ctx, &mut browser, actions, width, window_rect.height());
        draw_downloads_popover(&ctx, &mut browser, actions, width, top, header_h);
    }
    draw_about(&ctx, &browser, actions);
    draw_quick_links_editor(&ctx, &mut browser, actions);
    draw_quick_link_edit(&ctx, &mut browser);
    draw_bookmark_editor(&ctx, &mut browser, actions);
    draw_tab_search(&ctx, &mut browser, actions);
    draw_permission_prompt(&ctx, &mut browser, actions);
    draw_clear_data_dialog(&ctx, &mut browser, actions);
    draw_confirm_close_tab(&ctx, &mut browser, actions);
    draw_safe_browsing_warning(&ctx, &mut browser, actions);
    draw_notice(&ctx, &mut browser);

    let needs_animation = browser
        .active_tab()
        .is_some_and(|tab| tab.is_loading() || tab.animating);
    if needs_animation {
        ctx.request_repaint();
    }
}

fn draw_backdrop(painter: &Painter, rect: Rect, private: bool) {
    let top = if private {
        Color32::from_rgb(0x1d, 0x18, 0x33)
    } else {
        theme::chrome_top()
    };
    let bottom = if private {
        Color32::from_rgb(0x0d, 0x0a, 0x19)
    } else {
        theme::chrome_bottom()
    };
    draw_vertical_gradient(painter, rect, top, bottom);
    let glow = if private {
        Color32::from_rgba_unmultiplied(0x7a, 0x4f, 0xe0, 78)
    } else {
        Color32::from_rgba_unmultiplied(theme::accent().r(), theme::accent().g(), theme::accent().b(), 38)
    };
    draw_radial_glow(painter, pos2(rect.left() + 40.0, rect.top() + 20.0), 560.0, glow);
}

fn draw_radial_glow(painter: &Painter, center: Pos2, radius: f32, color: Color32) {
    const SEGMENTS: usize = 40;
    let mut mesh = egui::Mesh::default();
    let clear = Color32::from_rgba_unmultiplied(0, 0, 0, 0);
    mesh.colored_vertex(center, color);
    for i in 0..=SEGMENTS {
        let angle = i as f32 / SEGMENTS as f32 * std::f32::consts::TAU;
        mesh.colored_vertex(
            pos2(center.x + angle.cos() * radius, center.y + angle.sin() * radius),
            clear,
        );
    }
    for i in 0..SEGMENTS {
        mesh.add_triangle(0, (i + 1) as u32, (i + 2) as u32);
    }
    painter.add(egui::Shape::mesh(mesh));
}

fn backdrop_color_at(rect: Rect, y: f32, private: bool) -> Color32 {
    let top = if private {
        Color32::from_rgb(0x1d, 0x18, 0x33)
    } else {
        theme::chrome_top()
    };
    let bottom = if private {
        Color32::from_rgb(0x0d, 0x0a, 0x19)
    } else {
        theme::chrome_bottom()
    };
    let t = ((y - rect.top()) / rect.height().max(1.0)).clamp(0.0, 1.0);
    Color32::from_rgb(
        (top.r() as f32 + (bottom.r() as f32 - top.r() as f32) * t) as u8,
        (top.g() as f32 + (bottom.g() as f32 - top.g() as f32) * t) as u8,
        (top.b() as f32 + (bottom.b() as f32 - top.b() as f32) * t) as u8,
    )
}

fn draw_content_frame(painter: &Painter, window: Rect, content: Rect, private: bool) {
    let radius = theme::CONTENT_RADIUS;
    let cr = CornerRadius::same(radius);
    let r = radius as f32;
    let corners = [
        (content.left_top(), vec![pos2(content.left(), content.top() + r), pos2(content.left() + r, content.top()), content.left_top()]),
        (content.right_top(), vec![pos2(content.right() - r, content.top()), pos2(content.right(), content.top() + r), content.right_top()]),
        (content.left_bottom(), vec![pos2(content.left(), content.bottom() - r), pos2(content.left() + r, content.bottom()), content.left_bottom()]),
        (content.right_bottom(), vec![pos2(content.right() - r, content.bottom()), pos2(content.right(), content.bottom() - r), content.right_bottom()]),
    ];
    for (_, mut poly) in corners {
        let color = backdrop_color_at(window, poly[0].y, private);
        poly.reverse();
        painter.add(egui::Shape::convex_polygon(poly, color, Stroke::NONE));
    }
    painter.rect_stroke(content, cr, Stroke::new(1.0, theme::hairline()), StrokeKind::Inside);
    let outer = content.expand(1.0);
    painter.rect_stroke(
        outer,
        CornerRadius::same(radius + 1),
        Stroke::new(1.0, Color32::from_black_alpha(if theme::is_light() { 18 } else { 70 })),
        StrokeKind::Outside,
    );
}

fn ensure_textures(ctx: &egui::Context, browser: &mut Browser) {
    if browser.textures.is_some() {
        return;
    }
    let logo_large = ctx.load_texture(
        "waterwolf-logo-large",
        crate::assets::logo_large(),
        egui::TextureOptions::LINEAR,
    );
    let logo_small = ctx.load_texture(
        "waterwolf-logo-small",
        crate::assets::logo_small(),
        egui::TextureOptions::LINEAR,
    );
    browser.textures = Some(crate::engine::ChromeTextures {
        logo_large,
        logo_small,
    });
}

fn refresh_favicon(ctx: &egui::Context, tab: &mut Tab) {
    if !tab.favicon_dirty {
        return;
    }
    tab.favicon_dirty = false;
    let Some(image) = tab.favicon_pending.take() else {
        return;
    };
    let [width, height] = image.resolution();
    if width == 0 || height == 0 {
        return;
    }
    let _ = (width, height);
    let texture = ctx.load_texture(
        format!("favicon-{}", tab.id),
        image,
        egui::TextureOptions::LINEAR,
    );
    tab.favicon = Some(Favicon { texture });
}

// ── Tab strip ─────────────────────────────────────────────────────────────

fn draw_app_mode_bar(
    ui: &mut Ui,
    ctx: &egui::Context,
    browser: &mut Browser,
    actions: &mut Vec<Action>,
    width: f32,
    top: f32,
) {
    let painter = ui.painter().clone();
    let bar = Rect::from_min_size(pos2(0.0, top), vec2(width, 32.0));
    painter.rect_filled(bar, 0.0, theme::bg_chrome());
    let drag_rect = Rect::from_min_max(bar.min, pos2(width - WIN_BTN_W * 3.0, bar.max.y));
    let drag = ui.interact(drag_rect, Id::unique("waterwolf-app-drag"), Sense::click_and_drag());
    if drag.dragged() {
        actions.push(Action::DragWindow);
    }
    if drag.double_clicked() {
        actions.push(Action::ToggleMaximize);
    }
    let title = browser
        .active_tab()
        .map(|tab| tab.display_title())
        .unwrap_or_else(|| "Waterwolf".to_owned());
    let galley = ellipsized(&painter, &title, theme::font(12.5), theme::text_muted(), drag_rect.width() - 24.0);
    painter.galley(
        pos2(drag_rect.left() + 12.0, bar.center().y - galley.size().y / 2.0),
        galley,
        theme::text_muted(),
    );
    draw_window_controls(ui, &painter, ctx, actions, width, top, 32.0);
}

fn draw_bookmarks_bar(
    ui: &mut Ui,
    ctx: &egui::Context,
    browser: &mut Browser,
    actions: &mut Vec<Action>,
    rect: Rect,
) {
    let painter = ui.painter().clone();
    painter.rect_filled(rect, 0.0, theme::bg_toolbar());
    let line = Rect::from_min_size(pos2(rect.left(), rect.bottom() - 1.0), vec2(rect.width(), 1.0));
    painter.rect_filled(line, 0.0, theme::border_subtle());
    let items = browser.store.bookmarks_in("");
    let mut x = rect.left() + 6.0;
    let max_x = rect.right() - 6.0;
    if items.is_empty() {
        painter.text(
            pos2(rect.left() + 10.0, rect.center().y),
            Align2::LEFT_CENTER,
            "Панель закладок пуста — добавьте страницу через ★ или Ctrl+D",
            theme::font(11.0),
            theme::text_faint(),
        );
        return;
    }
    for item in items {
        if x >= max_x - 40.0 {
            break;
        }
        let label = if item.title.trim().is_empty() { item.url.clone() } else { item.title.clone() };
        let galley = ellipsized(&painter, &label, theme::font(11.5), theme::text(), 150.0);
        let w = (galley.size().x + 24.0).min(max_x - x);
        if w < 36.0 {
            break;
        }
        let item_rect = Rect::from_min_size(pos2(x, rect.top() + 2.0), vec2(w, rect.height() - 5.0));
        let resp = ui.interact(item_rect, Id::unique(("waterwolf-bm-bar", &item.id)), Sense::click());
        if resp.hovered() {
            painter.rect_filled(item_rect, CornerRadius::same(3), theme::overlay(18));
        }
        if item.folder {
            draw_icon_star(&painter, pos2(item_rect.left() + 10.0, item_rect.center().y), theme::text_muted(), false);
        } else if let Some(host) = library_host(&item.url) {
            draw_favicon_or_chip(&painter, pos2(item_rect.left() + 10.0, item_rect.center().y), &host, None);
        }
        painter.galley(
            pos2(item_rect.left() + 20.0, item_rect.center().y - galley.size().y / 2.0),
            galley,
            theme::text(),
        );
        if resp.clicked() {
            if item.folder {
                browser.bookmark_folder = item.id.clone();
                actions.push(Action::OpenBookmarks);
            } else if !item.url.is_empty() {
                actions.push(Action::Navigate(item.url.clone()));
            }
        } else if resp.secondary_clicked() {
            if let Some(pointer) = ctx.pointer_latest_pos() {
                browser.bookmark_bar_menu = Some(item.id.clone());
                browser.bookmark_bar_menu_pos = Some(pointer);
            }
        }
        x += w + 2.0;
    }
    if let Some(folder_id) = browser.bookmark_bar_menu.clone() {
        if let Some(folder) = browser.store.bookmark_by_id(&folder_id) {
            if folder.folder {
                let pos = browser.bookmark_bar_menu_pos.unwrap_or(pos2(rect.left() + 8.0, rect.bottom() + 4.0));
                let area = egui::Area::new(Id::unique("waterwolf-bm-bar-menu"))
                    .order(egui::Order::Foreground)
                    .fixed_pos(pos)
                    .show(ctx, |ui| {
                        egui::Frame::new()
                            .fill(theme::panel_bg())
                            .stroke(Stroke::new(1.0, theme::border_subtle()))
                            .corner_radius(CornerRadius::same(8))
                            .inner_margin(Margin::symmetric(4, 4))
                            .show(ui, |ui| {
                                ui.set_width(210.0);
                                menu_item(ui, "Открыть все закладки", None, actions, Action::OpenAllBookmarks(folder_id.clone()));
                                menu_item(ui, "Открыть папку", None, actions, Action::SetBookmarkFolder(folder_id.clone()));
                                menu_item(ui, "Удалить папку", None, actions, Action::RemoveBookmarkById(folder_id.clone()));
                            });
                    });
                browser.menu_rect = area.response.rect;
                if ctx.input(|i| i.pointer.any_pressed()) {
                    let inside = ctx.input(|i| i.pointer.interact_pos()).is_some_and(|p| area.response.rect.contains(p));
                    if !inside {
                        browser.bookmark_bar_menu = None;
                        browser.bookmark_bar_menu_pos = None;
                    }
                }
            } else {
                browser.bookmark_bar_menu = None;
            }
        } else {
            browser.bookmark_bar_menu = None;
        }
    }
}

fn draw_spinner(painter: &Painter, center: Pos2, radius: f32, color: Color32, time: f64) {
    let phase = ((time * 1.6) % 1.0) as f32;
    let mut points = Vec::new();
    for i in 0..24 {
        let t = i as f32 / 23.0;
        let angle = phase * std::f32::consts::TAU + t * std::f32::consts::TAU * 0.72;
        points.push(pos2(center.x + angle.cos() * radius, center.y + angle.sin() * radius));
    }
    for pair in points.windows(2) {
        let alpha = (pair[0].x * 0.0 + 1.0) as f32;
        let _ = alpha;
        painter.line_segment([pair[0], pair[1]], Stroke::new(1.5, color));
    }
}

fn draw_tab_icon(
    painter: &Painter,
    browser: &Browser,
    index: usize,
    center: Pos2,
    size: f32,
) {
    let tab = &browser.tabs[index];
    if tab.is_loading() {
        let time = painter.ctx().input(|i| i.time);
        draw_spinner(painter, center, size * 0.42, theme::accent(), time);
        return;
    }
    if tab.is_start_page() {
        if let Some(textures) = &browser.textures {
            let rect = Rect::from_center_size(center, vec2(size, size));
            painter.image(textures.logo_small.id(), rect, uv_full(), Color32::WHITE);
            return;
        }
    }
    if let Some(favicon) = &tab.favicon {
        let rect = Rect::from_center_size(center, vec2(size, size));
        painter.image(favicon.texture.id(), rect, uv_full(), Color32::WHITE);
        return;
    }
    let color = if tab.is_start_page() {
        theme::text_muted()
    } else {
        theme::text_muted()
    };
    draw_icon_globe(painter, center, color);
}

fn draw_tab_audio(painter: &Painter, center: Pos2, muted: bool) {
    let color = if muted { theme::text_faint() } else { theme::accent() };
    let speaker = Rect::from_min_max(pos2(center.x - 4.5, center.y - 1.8), pos2(center.x - 2.0, center.y + 1.8));
    painter.rect_filled(speaker, CornerRadius::same(1), color);
    painter.line_segment([pos2(center.x - 2.0, center.y - 1.8), pos2(center.x + 0.8, center.y - 4.0)], Stroke::new(1.2, color));
    painter.line_segment([pos2(center.x - 2.0, center.y + 1.8), pos2(center.x + 0.8, center.y + 4.0)], Stroke::new(1.2, color));
    painter.line_segment([pos2(center.x + 0.8, center.y - 4.0), pos2(center.x + 0.8, center.y + 4.0)], Stroke::new(1.2, color));
    if muted {
        painter.line_segment([pos2(center.x - 4.5, center.y - 4.5), pos2(center.x + 4.5, center.y + 4.5)], Stroke::new(1.3, color));
    } else {
        painter.line_segment([pos2(center.x + 2.8, center.y - 2.2), pos2(center.x + 2.8, center.y + 2.2)], Stroke::new(1.1, color));
    }
}

fn draw_close_x(painter: &Painter, center: Pos2, size: f32, color: Color32, width: f32) {
    let s = size * 0.5;
    let stroke = Stroke::new(width, color);
    painter.line_segment([pos2(center.x - s, center.y - s), pos2(center.x + s, center.y + s)], stroke);
    painter.line_segment([pos2(center.x - s, center.y + s), pos2(center.x + s, center.y - s)], stroke);
}

fn draw_private_badge(painter: &Painter, pos: Pos2) -> Rect {
    let text = "Приватно";
    let galley = painter.layout_no_wrap(text.to_owned(), theme::font_semibold(11.0), Color32::WHITE);
    let w = galley.size().x + 34.0;
    let rect = Rect::from_min_size(pos, vec2(w, 22.0));
    painter.rect_filled(rect, CornerRadius::same(11), theme::private_accent());
    let ey = rect.center().y;
    let ex = rect.left() + 12.0;
    painter.circle_stroke(pos2(ex - 3.0, ey), 3.0, Stroke::new(1.3, Color32::WHITE));
    painter.circle_stroke(pos2(ex + 3.0, ey), 3.0, Stroke::new(1.3, Color32::WHITE));
    painter.galley(pos2(rect.left() + 24.0, ey - galley.size().y / 2.0), galley, Color32::WHITE);
    rect
}

fn draw_tab_strip(
    ui: &mut Ui,
    ctx: &egui::Context,
    browser: &mut Browser,
    actions: &mut Vec<Action>,
    width: f32,
    top: f32,
) {
    let painter = ui.painter().clone();
    let strip = Rect::from_min_size(pos2(0.0, top), vec2(width, theme::TABBAR_H));
    let controls_w = WIN_BTN_W * 3.0;
    let tabs_right_limit = width - controls_w - 4.0;
    let pointer = ctx.pointer_latest_pos();
    let private_window = browser.active_tab().is_some_and(|tab| tab.private);

    let mut left_pad = 8.0;
    if private_window {
        let badge = draw_private_badge(&painter, pos2(left_pad, strip.center().y - 11.0));
        left_pad = badge.right() + 6.0;
    }

    let pinned = browser.tabs.iter().filter(|tab| tab.pinned).count();
    let regular = browser.tabs.len().saturating_sub(pinned);
    let plus_w = 28.0;
    let spacing = 3.0;
    let pinned_w = 40.0;
    let available = (tabs_right_limit - left_pad - plus_w - 10.0).max(120.0);
    let fixed = pinned as f32 * (pinned_w + spacing);
    let regular_w = if regular > 0 {
        ((available - fixed) / regular as f32 - spacing).clamp(76.0, 224.0)
    } else {
        224.0
    };
    let tab_h = 32.0;
    let tab_y = strip.center().y - tab_h / 2.0;
    let mut x = left_pad;
    let mut last_right = left_pad;
    let mut hovered_tab: Option<(u64, Rect)> = None;

    for index in 0..browser.tabs.len() {
        let tab_id = browser.tabs[index].id;
        let is_pinned = browser.tabs[index].pinned;
        let tab_w = if is_pinned { pinned_w } else { regular_w };
        let tab_rect = Rect::from_min_size(pos2(x, tab_y), vec2(tab_w, tab_h));
        if tab_rect.right() > tabs_right_limit - plus_w - 2.0 {
            break;
        }
        last_right = tab_rect.right();

        let active = index == browser.active;
        let unloaded = browser.tabs[index].is_unloaded();
        let title = browser.tabs[index].display_title();
        let loading = browser.tabs[index].is_loading();
        let muted = browser.tabs[index].muted;
        let audio_playing = browser.tabs[index].audio_playing;
        let group = browser.tabs[index].group.clone();
        let compact = is_pinned || tab_w < 64.0;

        let mut tooltip = if unloaded {
            format!("{title} · выгружена из памяти, откроется при выборе")
        } else {
            title.clone()
        };
        if is_pinned {
            tooltip.push_str(" · закреплена");
        }
        if !group.is_empty() {
            tooltip.push_str(&format!(" · группа: {group}"));
        }
        if muted {
            tooltip.push_str(" · звук выключен");
        } else if audio_playing {
            tooltip.push_str(" · воспроизводит звук");
        }
        let resp = ui
            .interact(
                tab_rect,
                Id::unique(("waterwolf-tab", tab_id)),
                Sense::click_and_drag(),
            )
            .on_hover_text(tooltip);
        if resp.hovered() && browser.dragging_tab.is_none() {
            hovered_tab = Some((tab_id, tab_rect));
            let fresh = match &browser.tab_hover {
                Some((id, since)) if *id == tab_id => since.elapsed().as_millis() < 500,
                _ => false,
            };
            if !fresh {
                let now = std::time::Instant::now();
                browser.tab_hover = Some((tab_id, now));
                let stale = browser.tabs[index]
                    .preview_at
                    .is_none_or(|at| at.elapsed().as_secs() >= 3);
                if stale {
                    browser.tab_preview_requested = Some((tab_id, now));
                }
            }
        }

        if active {
            painter.rect_filled(tab_rect, CornerRadius::same(10), theme::tab_active());
            painter.rect_stroke(
                tab_rect,
                CornerRadius::same(10),
                Stroke::new(1.0, Color32::from_black_alpha(if theme::is_light() { 16 } else { 40 })),
                StrokeKind::Inside,
            );
        } else if resp.hovered() {
            painter.rect_filled(tab_rect, CornerRadius::same(10), theme::hover_bg());
        }
        if browser.dragging_tab == Some(tab_id) {
            painter.rect_filled(tab_rect, CornerRadius::same(10), theme::overlay(28));
        }

        if !group.is_empty() {
            let bar = Rect::from_min_size(
                pos2(tab_rect.left() + 3.0, tab_rect.center().y - 8.0),
                vec2(3.0, 16.0),
            );
            painter.rect_filled(bar, CornerRadius::same(2), chip_color(&group));
        }

        if compact {
            let center = tab_rect.center();
            draw_tab_icon(&painter, browser, index, center, 16.0);
            if muted || audio_playing {
                let c = pos2(center.x + 9.0, center.y - 8.0);
                draw_tab_audio(&painter, c, muted);
            }
        } else {
            let fav_center = pos2(tab_rect.left() + 18.0, tab_rect.center().y);
            draw_tab_icon(&painter, browser, index, fav_center, 16.0);

            let close_rect = Rect::from_center_size(
                pos2(tab_rect.right() - 15.0, tab_rect.center().y),
                vec2(20.0, 20.0),
            );
            let show_close = active || (resp.hovered() && tab_w > 100.0);
            let close_hovered = show_close && pointer.is_some_and(|p| close_rect.contains(p));
            let audio_icon = muted || audio_playing;
            let audio_rect = Rect::from_center_size(
                pos2(close_rect.left() - 11.0, tab_rect.center().y),
                vec2(18.0, 18.0),
            );
            let audio_hovered = audio_icon && pointer.is_some_and(|p| audio_rect.contains(p));
            let title_left = tab_rect.left() + 32.0;
            let title_right = if audio_icon {
                audio_rect.left() - 2.0
            } else if show_close {
                close_rect.left() - 2.0
            } else {
                tab_rect.right() - 9.0
            };
            let color = if active {
                theme::text()
            } else if unloaded {
                theme::text_faint()
            } else {
                theme::text_muted()
            };
            let galley = ellipsized(
                &painter,
                &title,
                theme::font(12.5),
                color,
                (title_right - title_left).max(10.0),
            );
            painter.galley(
                pos2(title_left, tab_rect.center().y - galley.size().y / 2.0),
                galley,
                color,
            );
            if loading && !show_close && !audio_icon {
                let time = ctx.input(|i| i.time);
                draw_spinner(&painter, pos2(tab_rect.right() - 12.0, tab_rect.center().y), 4.0, theme::accent(), time);
            }
            if audio_icon {
                if audio_hovered {
                    painter.circle_filled(audio_rect.center(), 9.0, theme::hover_bg());
                }
                draw_tab_audio(&painter, audio_rect.center(), muted);
                if audio_hovered && resp.clicked() {
                    actions.push(Action::ToggleMuteTab(tab_id));
                }
            }
            if show_close {
                if close_hovered {
                    painter.circle_filled(close_rect.center(), 9.0, theme::hover_bg());
                }
                draw_close_x(
                    &painter,
                    close_rect.center(),
                    7.0,
                    if close_hovered { theme::text() } else { theme::text_muted() },
                    1.6,
                );
            }
            if resp.clicked() {
                if close_hovered {
                    actions.push(Action::CloseTab(tab_id));
                } else if audio_hovered {
                    // handled above
                } else {
                    actions.push(Action::ActivateTab(tab_id));
                }
            } else if resp.clicked_by(egui::PointerButton::Middle) {
                actions.push(Action::CloseTab(tab_id));
            } else if resp.secondary_clicked() {
                if let Some(pointer) = pointer {
                    browser.tab_menu = Some(crate::engine::TabMenuState {
                        tab_id,
                        pos: pointer,
                    });
                    browser.menu_open = false;
                    browser.profile_menu_open = false;
                }
            }
        }

        if resp.drag_started() {
            browser.dragging_tab = Some(tab_id);
        }
        if browser.dragging_tab == Some(tab_id) {
            if resp.dragged() {
                if let Some(pointer) = pointer {
                    let slot = (((pointer.x - left_pad) / ((regular_w + spacing).max(1.0))).floor() as isize)
                        .clamp(0, browser.tabs.len().saturating_sub(1) as isize)
                        as usize;
                    if slot != index {
                        actions.push(Action::MoveTab(tab_id, slot));
                    }
                }
            }
            if resp.drag_stopped() {
                browser.dragging_tab = None;
                #[cfg(target_os = "windows")]
                {
                    let mut point = windows::Win32::Foundation::POINT::default();
                    if unsafe { windows::Win32::UI::WindowsAndMessaging::GetCursorPos(&mut point) }.is_ok() {
                        if let Some(target) = crate::windows::find_at_point(
                            &crate::app::window_id(),
                            point.x,
                            point.y,
                        ) {
                            actions.push(Action::MoveTabToWindow {
                                id: tab_id,
                                window_id: target.id,
                            });
                        }
                    }
                }
            }
        }
        if compact {
            if resp.clicked() {
                actions.push(Action::ActivateTab(tab_id));
            } else if resp.clicked_by(egui::PointerButton::Middle) {
                actions.push(Action::CloseTab(tab_id));
            } else if resp.secondary_clicked() {
                if let Some(pointer) = pointer {
                    browser.tab_menu = Some(crate::engine::TabMenuState {
                        tab_id,
                        pos: pointer,
                    });
                    browser.menu_open = false;
                    browser.profile_menu_open = false;
                }
            }
        }

        x = tab_rect.right() + spacing;
    }

    let plus_rect = Rect::from_min_size(
        pos2(
            (last_right + 4.0).min(tabs_right_limit - plus_w - 4.0),
            strip.center().y - 14.0,
        ),
        vec2(28.0, 28.0),
    );
    let plus_resp = ui
        .interact(plus_rect, Id::unique("waterwolf-new-tab"), Sense::click())
        .on_hover_text("Новая вкладка (Ctrl+T)");
    if plus_resp.hovered() {
        painter.rect_filled(plus_rect, CornerRadius::same(8), theme::hover_bg());
    }
    let c = plus_rect.center();
    let stroke = Stroke::new(
        1.7,
        if plus_resp.hovered() { theme::text() } else { theme::text_muted() },
    );
    painter.line_segment([pos2(c.x - 5.5, c.y), pos2(c.x + 5.5, c.y)], stroke);
    painter.line_segment([pos2(c.x, c.y - 5.5), pos2(c.x, c.y + 5.5)], stroke);
    if plus_resp.clicked() {
        actions.push(Action::NewTab);
    }

    let drag_left = (plus_rect.right() + 2.0).max(left_pad);
    if tabs_right_limit > drag_left + 8.0 {
        let drag_rect = Rect::from_min_max(
            pos2(drag_left, strip.top()),
            pos2(tabs_right_limit, strip.bottom()),
        );
        let drag_resp = ui.interact(
            drag_rect,
            Id::unique("waterwolf-titlebar-drag"),
            Sense::click_and_drag(),
        );
        if drag_resp.drag_started() {
            actions.push(Action::DragWindow);
        }
        if drag_resp.double_clicked() {
            actions.push(Action::ToggleMaximize);
        }
    }

    if hovered_tab.is_none() {
        browser.tab_hover = None;
    } else if let Some((hover_id, tab_rect)) = hovered_tab {
        if browser.dragging_tab.is_none() {
            if let Some((id, since)) = browser.tab_hover {
                if id == hover_id && since.elapsed().as_millis() >= 350 {
                    if let Some(tab) = browser.tabs.iter().find(|tab| tab.id == hover_id) {
                        if let Some(texture) = tab.preview_texture.as_ref() {
                            if tab.preview_at.is_some_and(|at| at.elapsed().as_secs() < 12) {
                                let title = tab.display_title();
                                let size = texture.size_vec2();
                                let max_w = 300.0;
                                let scale = (max_w / size.x.max(1.0)).min(1.0);
                                let image_size = size * scale;
                                let popup_pos = pos2(
                                    tab_rect.left().clamp(8.0, (width - image_size.x - 16.0).max(8.0)),
                                    tab_rect.bottom() + 6.0,
                                );
                                egui::Area::new(Id::unique("waterwolf-tab-preview"))
                                    .order(egui::Order::Tooltip)
                                    .fixed_pos(popup_pos)
                                    .interactable(false)
                                    .show(ctx, |ui| {
                                        egui::Frame::new()
                                            .fill(theme::glass_fill())
                                            .stroke(Stroke::new(1.0, theme::hairline()))
                                            .corner_radius(CornerRadius::same(12))
                                            .inner_margin(Margin::same(6))
                                            .show(ui, |ui| {
                                                ui.set_max_width(max_w);
                                                ui.label(
                                                    egui::RichText::new(&title)
                                                        .font(theme::font_semibold(11.5))
                                                        .color(theme::text()),
                                                );
                                                ui.add_space(2.0);
                                                let (rect, _) = ui.allocate_exact_size(image_size, Sense::hover());
                                                ui.painter().image(
                                                    texture.id(),
                                                    rect,
                                                    uv_full(),
                                                    Color32::WHITE,
                                                );
                                            });
                                    });
                            }
                        }
                    }
                }
            }
        }
    }

    draw_window_controls(ui, &painter, ctx, actions, width, top, theme::TABBAR_H);
}

fn draw_window_controls(
    ui: &mut Ui,
    painter: &Painter,
    ctx: &egui::Context,
    actions: &mut Vec<Action>,
    width: f32,
    top: f32,
    height: f32,
) {
    let controls_w = WIN_BTN_W * 3.0;
    let maximized = ctx
        .data(|data| data.get_temp::<bool>(Id::unique("waterwolf-maximized")))
        .unwrap_or(false);
    let mut bx = width - controls_w;
    let btn_rect = |bx: f32| Rect::from_min_size(pos2(bx, top), vec2(WIN_BTN_W, height));
    draw_window_button(
        ui,
        painter,
        btn_rect(bx),
        Id::unique("waterwolf-win-min"),
        WinButton::Minimize,
        false,
        &mut *actions,
        Action::MinimizeWindow,
    );
    bx += WIN_BTN_W;
    draw_window_button(
        ui,
        painter,
        btn_rect(bx),
        Id::unique("waterwolf-win-max"),
        WinButton::MaximizeRestore(maximized),
        false,
        &mut *actions,
        Action::ToggleMaximize,
    );
    bx += WIN_BTN_W;
    draw_window_button(
        ui,
        painter,
        btn_rect(bx),
        Id::unique("waterwolf-win-close"),
        WinButton::Close,
        true,
        &mut *actions,
        Action::CloseWindow,
    );
}

/// Full-width title row for vertical tabs: navigation, omnibox, downloads,
/// wolf menu and window controls sit in the header row; the tab sidebar starts
/// below it and below the bookmarks bar.
fn draw_vertical_chrome(
    ui: &mut Ui,
    ctx: &egui::Context,
    browser: &mut Browser,
    actions: &mut Vec<Action>,
    window_rect: Rect,
) {
    let painter = ui.painter().clone();
    let top = window_rect.top();
    let width = window_rect.width();
    let header_h = theme::VERTICAL_HEADER_H;
    let controls_w = WIN_BTN_W * 3.0;
    let bookmarks_h = if browser.settings.show_bookmarks_bar { 28.0 } else { 0.0 };

    let drag_rect = Rect::from_min_size(pos2(0.0, top), vec2(width, header_h));
    let drag_resp = ui.interact(
        drag_rect,
        Id::unique("waterwolf-titlebar-drag"),
        Sense::click_and_drag(),
    );
    if drag_resp.drag_started() {
        actions.push(Action::DragWindow);
    }
    if drag_resp.double_clicked() {
        actions.push(Action::ToggleMaximize);
    }

    draw_toolbar(
        ui,
        ctx,
        browser,
        actions,
        0.0,
        (width - controls_w).max(160.0),
        top,
        header_h,
        true,
    );
    draw_window_controls(ui, &painter, ctx, actions, width, top, header_h);
    if browser.sidebar_visible {
        draw_vertical_tabs(ui, ctx, browser, actions, window_rect, top + header_h + bookmarks_h);
    }
}

/// Sonnet-style vertical tab sidebar: pinned grid, 32 px rows, soft plates,
/// and a "Новая вкладка" row at the bottom.
fn draw_vertical_tabs(
    ui: &mut Ui,
    ctx: &egui::Context,
    browser: &mut Browser,
    actions: &mut Vec<Action>,
    window_rect: Rect,
    sidebar_top: f32,
) {
    let painter = ui.painter().clone();
    let width = theme::VERTICAL_TABS_W;
    let sidebar = Rect::from_min_max(
        pos2(window_rect.left(), sidebar_top),
        pos2(window_rect.left() + width, window_rect.bottom()),
    );
    let pointer = ctx.pointer_latest_pos();
    let padding_left = 8.0;
    let padding_right = 2.0;
    let row_w = (width - padding_left - padding_right).max(80.0);
    let row_x = sidebar.left() + padding_left;
    let row_h = 32.0;
    let gap = 3.0;
    let pinned_indices: Vec<usize> = browser
        .tabs
        .iter()
        .enumerate()
        .filter(|(_, tab)| tab.pinned)
        .map(|(index, _)| index)
        .collect();
    let regular_indices: Vec<usize> = browser
        .tabs
        .iter()
        .enumerate()
        .filter(|(_, tab)| !tab.pinned)
        .map(|(index, _)| index)
        .collect();

    let mut y = sidebar.top() + 8.0;
    if !pinned_indices.is_empty() {
        let cols = 4usize;
        let cell_gap = 4.0;
        let cell_w = ((row_w - cell_gap * (cols as f32 - 1.0)) / cols as f32).max(36.0);
        let cell_h = 34.0;
        for (slot, &index) in pinned_indices.iter().enumerate() {
            let col = slot % cols;
            let row = slot / cols;
            let cell = Rect::from_min_size(
                pos2(row_x + col as f32 * (cell_w + cell_gap), y + row as f32 * (cell_h + cell_gap)),
                vec2(cell_w, cell_h),
            );
            let tab_id = browser.tabs[index].id;
            let active = index == browser.active;
            let resp = ui
                .interact(cell, Id::unique(("waterwolf-vpin", tab_id)), Sense::click())
                .on_hover_text(browser.tabs[index].display_title());
            if active {
                painter.rect_filled(cell, CornerRadius::same(10), theme::tab_active());
            } else if resp.hovered() {
                painter.rect_filled(cell, CornerRadius::same(10), theme::hover_bg());
            }
            draw_tab_icon(&painter, browser, index, cell.center(), 18.0);
            if browser.tabs[index].muted || browser.tabs[index].audio_playing {
                draw_tab_audio(
                    &painter,
                    pos2(cell.center().x + 12.0, cell.center().y - 9.0),
                    browser.tabs[index].muted,
                );
            }
            if resp.clicked() {
                actions.push(Action::ActivateTab(tab_id));
            } else if resp.clicked_by(egui::PointerButton::Middle) {
                actions.push(Action::CloseTab(tab_id));
            } else if resp.secondary_clicked() {
                if let Some(pointer) = pointer {
                    browser.tab_menu = Some(crate::engine::TabMenuState { tab_id, pos: pointer });
                    browser.menu_open = false;
                    browser.profile_menu_open = false;
                }
            }
        }
        let rows = (pinned_indices.len() + cols - 1) / cols;
        y += rows as f32 * (cell_h + cell_gap) + 2.0;
        let divider = Rect::from_min_size(pos2(row_x + 4.0, y), vec2(row_w - 8.0, 1.0));
        painter.rect_filled(divider, 0.0, theme::hairline());
        y += 9.0;
    }

    let bottom_h = 38.0;
    let list_rect = Rect::from_min_max(
        pos2(row_x, y),
        pos2(row_x + row_w, (sidebar.bottom() - bottom_h).max(y + 40.0)),
    );
    let tab_count = browser.tabs.len();
    ui.scope_builder(egui::UiBuilder::new().max_rect(list_rect), |ui| {
        egui::ScrollArea::vertical()
            .id_salt("waterwolf-vtabs-scroll")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = gap;
                let content_top = ui.cursor().top();
                for &index in &regular_indices {
                    let tab_id = browser.tabs[index].id;
                    let active = index == browser.active;
                    let unloaded = browser.tabs[index].is_unloaded();
                    let title = browser.tabs[index].display_title();
                    let loading = browser.tabs[index].is_loading();
                    let muted = browser.tabs[index].muted;
                    let audio_playing = browser.tabs[index].audio_playing;
                    let group = browser.tabs[index].group.clone();
                    let mut tooltip = if unloaded {
                        format!("{title} · выгружена из памяти, откроется при выборе")
                    } else {
                        title.clone()
                    };
                    if !group.is_empty() {
                        tooltip.push_str(&format!(" · группа: {group}"));
                    }
                    if muted {
                        tooltip.push_str(" · звук выключен");
                    } else if audio_playing {
                        tooltip.push_str(" · воспроизводит звук");
                    }
                    let (row_rect, resp) =
                        ui.allocate_exact_size(vec2(ui.available_width(), row_h), Sense::click_and_drag());
                    let resp = resp.on_hover_text(tooltip);
                    if active {
                        painter.rect_filled(row_rect, CornerRadius::same(10), theme::tab_active());
                    } else if resp.hovered() {
                        painter.rect_filled(row_rect, CornerRadius::same(10), theme::hover_bg());
                    }
                    if browser.dragging_tab == Some(tab_id) {
                        painter.rect_filled(row_rect, CornerRadius::same(10), theme::overlay(34));
                    }
                    let close_rect = Rect::from_center_size(
                        pos2(row_rect.right() - 15.0, row_rect.center().y),
                        vec2(20.0, 20.0),
                    );
                    let show_close = active || resp.hovered();
                    let close_hovered = show_close && pointer.is_some_and(|p| close_rect.contains(p));
                    if !group.is_empty() {
                        let bar = Rect::from_min_size(
                            pos2(row_rect.left() + 2.0, row_rect.center().y - 7.0),
                            vec2(2.5, 14.0),
                        );
                        painter.rect_filled(bar, CornerRadius::same(2), chip_color(&group));
                    }
                    let fav_center = pos2(row_rect.left() + 17.0, row_rect.center().y);
                    draw_tab_icon(&painter, browser, index, fav_center, 16.0);
                    let audio_icon = muted || audio_playing;
                    let audio_rect = Rect::from_center_size(
                        pos2(close_rect.left() - 10.0, row_rect.center().y),
                        vec2(18.0, 18.0),
                    );
                    let audio_hovered = audio_icon && pointer.is_some_and(|p| audio_rect.contains(p));
                    let title_left = row_rect.left() + 31.0;
                    let title_right = if audio_icon {
                        audio_rect.left() - 2.0
                    } else if show_close {
                        close_rect.left() - 2.0
                    } else {
                        row_rect.right() - 7.0
                    };
                    let color = if active {
                        theme::text()
                    } else if unloaded {
                        theme::text_faint()
                    } else {
                        theme::text_muted()
                    };
                    let galley = ellipsized(
                        &painter,
                        &title,
                        theme::font(12.5),
                        color,
                        (title_right - title_left).max(10.0),
                    );
                    painter.galley(
                        pos2(title_left, row_rect.center().y - galley.size().y / 2.0),
                        galley,
                        color,
                    );
                    if loading && !show_close && !audio_icon {
                        let time = ctx.input(|i| i.time);
                        draw_spinner(&painter, pos2(row_rect.right() - 12.0, row_rect.center().y), 4.0, theme::accent(), time);
                    }
                    if audio_icon {
                        if audio_hovered {
                            painter.circle_filled(audio_rect.center(), 9.0, theme::hover_bg());
                        }
                        draw_tab_audio(&painter, audio_rect.center(), muted);
                    }
                    if show_close {
                        if close_hovered {
                            painter.circle_filled(close_rect.center(), 9.0, theme::hover_bg());
                        }
                        draw_close_x(
                            &painter,
                            close_rect.center(),
                            7.0,
                            if close_hovered { theme::text() } else { theme::text_muted() },
                            1.6,
                        );
                    }
                    if resp.drag_started() {
                        browser.dragging_tab = Some(tab_id);
                    }
                    if browser.dragging_tab == Some(tab_id) {
                        if resp.dragged() {
                            if let Some(pointer) = pointer {
                                let slot = (((pointer.y - content_top) / (row_h + gap)).floor() as isize)
                                    .clamp(0, tab_count.saturating_sub(1) as isize)
                                    as usize;
                                if slot != index {
                                    actions.push(Action::MoveTab(tab_id, slot));
                                }
                            }
                        }
                        if resp.drag_stopped() {
                            browser.dragging_tab = None;
                        }
                    }
                    if resp.clicked() {
                        if close_hovered {
                            actions.push(Action::CloseTab(tab_id));
                        } else if audio_hovered {
                            actions.push(Action::ToggleMuteTab(tab_id));
                        } else {
                            actions.push(Action::ActivateTab(tab_id));
                        }
                    } else if resp.clicked_by(egui::PointerButton::Middle) {
                        actions.push(Action::CloseTab(tab_id));
                    } else if resp.secondary_clicked() {
                        if let Some(pointer) = pointer {
                            browser.tab_menu = Some(crate::engine::TabMenuState {
                                tab_id,
                                pos: pointer,
                            });
                            browser.menu_open = false;
                            browser.profile_menu_open = false;
                        }
                    }
                }
            });
    });

    let new_rect = Rect::from_min_size(
        pos2(row_x, sidebar.bottom() - bottom_h + 2.0),
        vec2(row_w, 32.0),
    );
    let new_resp = ui
        .interact(new_rect, Id::unique("waterwolf-vtabs-new"), Sense::click())
        .on_hover_text("Новая вкладка (Ctrl+T)");
    if new_resp.hovered() {
        painter.rect_filled(new_rect, CornerRadius::same(10), theme::hover_bg());
    }
    let plus_center = pos2(new_rect.left() + 17.0, new_rect.center().y);
    let plus_color = if new_resp.hovered() { theme::text() } else { theme::text_muted() };
    let plus_stroke = Stroke::new(1.6, plus_color);
    painter.line_segment(
        [pos2(plus_center.x - 5.0, plus_center.y), pos2(plus_center.x + 5.0, plus_center.y)],
        plus_stroke,
    );
    painter.line_segment(
        [pos2(plus_center.x, plus_center.y - 5.0), pos2(plus_center.x, plus_center.y + 5.0)],
        plus_stroke,
    );
    painter.text(
        pos2(new_rect.left() + 31.0, new_rect.center().y),
        Align2::LEFT_CENTER,
        "Новая вкладка",
        theme::font(12.5),
        if new_resp.hovered() { theme::text() } else { theme::text_muted() },
    );
    painter.text(
        pos2(new_rect.right() - 8.0, new_rect.center().y),
        Align2::RIGHT_CENTER,
        "Ctrl+T",
        theme::font(11.0),
        theme::text_faint(),
    );
    if new_resp.clicked() {
        actions.push(Action::NewTab);
    }
}

const WIN_BTN_W: f32 = 46.0;

enum WinButton {
    Minimize,
    MaximizeRestore(bool),
    Close,
}

#[allow(clippy::too_many_arguments)]
fn draw_window_button(
    ui: &mut Ui,
    painter: &Painter,
    rect: Rect,
    id: Id,
    kind: WinButton,
    is_close: bool,
    actions: &mut Vec<Action>,
    action: Action,
) {
    let resp = ui.interact(rect, id, Sense::click());
    let hovered = resp.hovered();
    if hovered {
        painter.rect_filled(
            rect,
            0.0,
            if is_close {
                Color32::from_rgb(0xc4, 0x2b, 0x2b)
            } else {
                theme::overlay(24)
            },
        );
    }
    let color = if hovered {
        if is_close {
            Color32::WHITE
        } else {
            theme::text()
        }
    } else {
        theme::text_muted()
    };
    let c = rect.center();
    let stroke = Stroke::new(1.2, color);
    match kind {
        WinButton::Minimize => {
            painter.line_segment([pos2(c.x - 5.0, c.y), pos2(c.x + 5.0, c.y)], stroke);
        },
        WinButton::MaximizeRestore(false) => {
            let r = Rect::from_center_size(pos2(c.x, c.y), vec2(9.5, 9.5));
            painter.rect_stroke(r, 0.0, stroke, StrokeKind::Inside);
        },
        WinButton::MaximizeRestore(true) => {
            let front = Rect::from_min_size(pos2(c.x - 5.5, c.y - 3.0), vec2(8.0, 8.0));
            painter.rect_stroke(front, 0.0, stroke, StrokeKind::Inside);
            painter.line(
                vec![
                    pos2(c.x - 2.5, c.y - 3.0),
                    pos2(c.x - 2.5, c.y - 5.0),
                    pos2(c.x + 4.5, c.y - 5.0),
                    pos2(c.x + 4.5, c.y + 2.0),
                    pos2(c.x + 2.5, c.y + 2.0),
                ],
                stroke,
            );
        },
        WinButton::Close => {
            let s = 4.8;
            painter.line_segment([pos2(c.x - s, c.y - s), pos2(c.x + s, c.y + s)], stroke);
            painter.line_segment([pos2(c.x - s, c.y + s), pos2(c.x + s, c.y - s)], stroke);
        },
    }
    if resp.clicked() {
        actions.push(action);
    }
}

// ── Toolbar + omnibox ─────────────────────────────────────────────────────

#[derive(Clone, Copy, PartialEq, Eq)]
enum OmniKind {
    Bookmark,
    History,
    Tab,
    Search,
    Calculator,
    Keyword,
}

#[derive(Clone)]
enum OmniAction {
    Navigate(String),
    ActivateTab(u64),
    CopyResult(String),
}

#[derive(Clone)]
struct OmniSuggestion {
    kind: OmniKind,
    title: String,
    detail: String,
    action: OmniAction,
}

struct CalcParser<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> CalcParser<'a> {
    fn new(text: &'a str) -> Self {
        Self { bytes: text.as_bytes(), pos: 0 }
    }

    fn skip_spaces(&mut self) {
        while self.pos < self.bytes.len() && self.bytes[self.pos].is_ascii_whitespace() {
            self.pos += 1;
        }
    }

    fn peek(&mut self) -> Option<u8> {
        self.skip_spaces();
        self.bytes.get(self.pos).copied()
    }

    fn parse_expr(&mut self) -> Option<f64> {
        let mut value = self.parse_term()?;
        loop {
            match self.peek() {
                Some(b'+') => {
                    self.pos += 1;
                    value += self.parse_term()?;
                },
                Some(b'-') => {
                    self.pos += 1;
                    value -= self.parse_term()?;
                },
                _ => break,
            }
        }
        Some(value)
    }

    fn parse_term(&mut self) -> Option<f64> {
        let mut value = self.parse_power()?;
        loop {
            match self.peek() {
                Some(b'*') => {
                    self.pos += 1;
                    value *= self.parse_power()?;
                },
                Some(b'/') => {
                    self.pos += 1;
                    let rhs = self.parse_power()?;
                    if rhs == 0.0 {
                        return None;
                    }
                    value /= rhs;
                },
                Some(b'%') => {
                    self.pos += 1;
                    let rhs = self.parse_power()?;
                    if rhs == 0.0 {
                        return None;
                    }
                    value %= rhs;
                },
                _ => break,
            }
        }
        Some(value)
    }

    fn parse_power(&mut self) -> Option<f64> {
        let base = self.parse_unary()?;
        if self.peek() == Some(b'^') {
            self.pos += 1;
            let exp = self.parse_power()?;
            Some(base.powf(exp))
        } else {
            Some(base)
        }
    }

    fn parse_unary(&mut self) -> Option<f64> {
        match self.peek() {
            Some(b'+') => {
                self.pos += 1;
                self.parse_unary()
            },
            Some(b'-') => {
                self.pos += 1;
                Some(-self.parse_unary()?)
            },
            _ => self.parse_primary(),
        }
    }

    fn parse_primary(&mut self) -> Option<f64> {
        match self.peek()? {
            b'(' => {
                self.pos += 1;
                let value = self.parse_expr()?;
                if self.peek() == Some(b')') {
                    self.pos += 1;
                    Some(value)
                } else {
                    None
                }
            },
            b'0'..=b'9' | b'.' => {
                let start = self.pos;
                let mut dots = 0;
                while let Some(byte) = self.bytes.get(self.pos).copied() {
                    if byte.is_ascii_digit() {
                        self.pos += 1;
                    } else if byte == b'.' && dots == 0 {
                        dots += 1;
                        self.pos += 1;
                    } else {
                        break;
                    }
                }
                let text = std::str::from_utf8(&self.bytes[start..self.pos]).ok()?;
                text.parse::<f64>().ok()
            },
            _ => None,
        }
    }
}

fn try_calculate(input: &str) -> Option<f64> {
    let trimmed = input.trim();
    if trimmed.len() < 3 {
        return None;
    }
    if !trimmed.chars().any(|ch| ch.is_ascii_digit()) {
        return None;
    }
    if !trimmed.chars().any(|ch| matches!(ch, '+' | '-' | '*' | '/' | '%' | '^' | '(' | ')')) {
        return None;
    }
    if !trimmed
        .chars()
        .all(|ch| ch.is_ascii_digit() || matches!(ch, '.' | '+' | '-' | '*' | '/' | '%' | '^' | '(' | ')' | ' ' | ','))
    {
        return None;
    }
    let cleaned = trimmed.replace(',', ".");
    let mut parser = CalcParser::new(&cleaned);
    let value = parser.parse_expr()?;
    parser.skip_spaces();
    if parser.pos != parser.bytes.len() || !value.is_finite() {
        return None;
    }
    Some(value)
}

fn format_calc_result(value: f64) -> String {
    if value.abs() < 1e-12 {
        return "0".to_owned();
    }
    let rounded = (value * 1e10).round() / 1e10;
    if (rounded - rounded.round()).abs() < 1e-9 && rounded.abs() < 1e15 {
        format!("{}", rounded.round() as i64)
    } else {
        let text = format!("{rounded:.10}");
        text.trim_end_matches('0').trim_end_matches('.').to_owned()
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_toolbar(
    ui: &mut Ui,
    ctx: &egui::Context,
    browser: &mut Browser,
    actions: &mut Vec<Action>,
    left: f32,
    width: f32,
    top: f32,
    height: f32,
    title_row: bool,
) {
    let painter = ui.painter().clone();
    let bar = Rect::from_min_size(pos2(left, top), vec2(width, height));
    let bar_right = bar.right();
    let cy = bar.center().y;
    let active_index = browser.active;
    let active = browser.tabs.get(active_index);
    let can_back = active.is_some_and(|tab| tab.can_go_back);
    let can_forward = active.is_some_and(|tab| tab.can_go_forward);
    let loading = active.is_some_and(|tab| tab.is_loading());
    let is_web = active.is_some_and(|tab| !tab.is_start_page() && !tab.is_internal());
    let is_http = active
        .and_then(|tab| tab.url.as_ref())
        .is_some_and(|url| url.scheme() == "http");
    let is_https = active
        .and_then(|tab| tab.url.as_ref())
        .is_some_and(|url| url.scheme() == "https");
    let private_window = active.is_some_and(|tab| tab.private);
    let zoom = active.map(|tab| tab.zoom).unwrap_or(1.0);

    let button_size = 30.0;
    let mut x = left + if title_row { 6.0 } else { 8.0 };

    if title_row {
        let toggle_rect = Rect::from_min_size(pos2(x, cy - button_size / 2.0), vec2(button_size, button_size));
        let toggle_resp = ui
            .interact(toggle_rect, Id::unique("waterwolf-sidebar-toggle"), Sense::click())
            .on_hover_text(if browser.sidebar_visible { "Скрыть боковую панель" } else { "Показать боковую панель" });
        if toggle_resp.hovered() {
            painter.rect_filled(toggle_rect, CornerRadius::same(9), theme::hover_bg());
        }
        draw_sidebar_icon(
            &painter,
            toggle_rect.center(),
            if toggle_resp.hovered() { theme::text() } else { theme::text_muted() },
            browser.sidebar_visible,
        );
        if toggle_resp.clicked() {
            browser.sidebar_visible = !browser.sidebar_visible;
        }
        x += button_size + 4.0;
        if private_window {
            let badge = draw_private_badge(&painter, pos2(x, cy - 11.0));
            x = badge.right() + 6.0;
        }
    }

    if nav_button(
        ui,
        &painter,
        pos2(x, cy - button_size / 2.0),
        button_size,
        "waterwolf-back",
        can_back,
        "Назад (Alt+←)",
        draw_icon_back,
    ) {
        actions.push(Action::Back);
    }
    x += button_size + 2.0;
    if nav_button(
        ui,
        &painter,
        pos2(x, cy - button_size / 2.0),
        button_size,
        "waterwolf-forward",
        can_forward,
        "Вперёд (Alt+→)",
        draw_icon_forward,
    ) {
        actions.push(Action::Forward);
    }
    x += button_size + 2.0;
    if loading {
        if nav_button(
            ui,
            &painter,
            pos2(x, cy - button_size / 2.0),
            button_size,
            "waterwolf-stop",
            true,
            "Остановить (Esc)",
            draw_icon_stop,
        ) {
            actions.push(Action::Stop);
        }
    } else if nav_button(
        ui,
        &painter,
        pos2(x, cy - button_size / 2.0),
        button_size,
        "waterwolf-reload",
        active.is_some() && !active.is_some_and(|tab| tab.is_start_page()),
        "Обновить (F5)",
        draw_icon_reload,
    ) {
        actions.push(Action::Reload);
    }
    x += button_size + 2.0;
    if nav_button(
        ui,
        &painter,
        pos2(x, cy - button_size / 2.0),
        button_size,
        "waterwolf-home",
        true,
        "Домой (Alt+Home)",
        draw_icon_home,
    ) {
        actions.push(Action::Home);
    }
    x += button_size + 6.0;

    // ── Right-side buttons: downloads and wolf menu ──────────────────────
    let menu_rect = Rect::from_min_size(pos2(bar_right - 38.0, cy - 15.0), vec2(30.0, 30.0));
    let has_downloads = !browser.store.downloads.is_empty();
    let downloads_rect = Rect::from_min_size(pos2(menu_rect.left() - 32.0, cy - 15.0), vec2(30.0, 30.0));
    let omni_right = if has_downloads {
        downloads_rect.left() - 6.0
    } else {
        menu_rect.left() - 6.0
    };
    let omni_rect = Rect::from_min_max(pos2(x, cy - 16.0), pos2(omni_right.max(x + 180.0), cy + 16.0));
    let focused = browser.address_editing;
    let hovered = ctx
        .pointer_latest_pos()
        .is_some_and(|pointer| omni_rect.contains(pointer));
    painter.rect_filled(omni_rect, CornerRadius::same(16), theme::field_bg());
    painter.rect_stroke(
        omni_rect,
        CornerRadius::same(16),
        Stroke::new(
            if focused { 1.5 } else { 1.0 },
            if focused || hovered { theme::border_focus() } else { theme::hairline() },
        ),
        StrokeKind::Inside,
    );

    let leading_web = is_web && !focused;
    let mut leading_w = 22.0;
    let mut leading_rect = Rect::from_min_size(omni_rect.left_top(), vec2(22.0, omni_rect.height()));
    if leading_web {
        if is_http {
            let label = "Не защищено";
            let galley = painter.layout_no_wrap(label.to_owned(), theme::font(11.0), theme::warning());
            let w = galley.size().x + 36.0;
            leading_rect = Rect::from_min_size(omni_rect.left_top(), vec2(w, omni_rect.height()));
            let lead_resp = ui
                .interact(leading_rect, Id::unique("waterwolf-site-info"), Sense::click())
                .on_hover_text("О соединении и защите на этом сайте");
            let c = pos2(leading_rect.left() + 16.0, cy);
            draw_warning_icon(&painter, c, theme::warning());
            painter.galley(
                pos2(leading_rect.left() + 26.0, cy - galley.size().y / 2.0),
                galley,
                theme::warning(),
            );
            if lead_resp.clicked() {
                browser.site_info_open = !browser.site_info_open;
            }
            leading_w = w;
        } else {
            leading_rect = Rect::from_min_size(omni_rect.left_top(), vec2(32.0, omni_rect.height()));
            let lead_resp = ui
                .interact(leading_rect, Id::unique("waterwolf-site-info"), Sense::click())
                .on_hover_text("О соединении и защите на этом сайте");
            let c = pos2(leading_rect.left() + 18.0, cy);
            if is_https {
                draw_icon_lock(&painter, c, theme::text_muted());
            } else {
                draw_icon_globe(&painter, c, theme::text_muted());
            }
            if lead_resp.clicked() {
                browser.site_info_open = !browser.site_info_open;
            }
            leading_w = 32.0;
        }
    } else {
        let lead_resp = ui.interact(leading_rect, Id::unique("waterwolf-site-info-search"), Sense::click());
        let c = pos2(leading_rect.left() + 17.0, cy);
        draw_icon_search(&painter, c, if focused { theme::accent() } else { theme::text_muted() });
        if lead_resp.clicked() && !focused {
            actions.push(Action::FocusAddressBar);
        }
        leading_w = 30.0;
    }

    // ── Right-side controls inside the omnibox ───────────────────────────
    let star_url = browser
        .tabs
        .get(active_index)
        .filter(|tab| tab.webview.is_some())
        .and_then(|tab| tab.url.as_ref())
        .filter(|url| url.scheme() == "http" || url.scheme() == "https")
        .map(|url| url.to_string());
    let bookmarked = star_url
        .as_deref()
        .is_some_and(|url| browser.store.is_bookmarked(url));
    let show_page_actions = leading_web;
    let star_rect = Rect::from_center_size(pos2(omni_rect.right() - 18.0, cy), vec2(24.0, 24.0));
    let reader_rect = Rect::from_center_size(pos2(star_rect.left() - 24.0, cy), vec2(24.0, 24.0));
    let zoom_rect = if (zoom - 1.0).abs() > 0.001 {
        let label = format!("{}%", (zoom * 100.0).round() as i32);
        let galley = painter.layout_no_wrap(label, theme::font_semibold(11.0), theme::text());
        Some((
            Rect::from_center_size(
                pos2(reader_rect.left() - galley.size().x / 2.0 - 12.0, cy),
                vec2(galley.size().x + 14.0, 20.0),
            ),
            galley,
        ))
    } else {
        None
    };
    let text_right = if show_page_actions {
        if let Some((rect, _)) = &zoom_rect {
            rect.left() - 6.0
        } else {
            reader_rect.left() - 4.0
        }
    } else {
        omni_rect.right() - 12.0
    };
    let text_left = omni_rect.left() + leading_w + 4.0;

    let query = browser.address.clone();
    if browser.omni_prev_text != query {
        browser.omni_prev_text = query.clone();
        browser.omni_selected = None;
        browser.omni_dismissed = false;
    }
    let query_trimmed = query.trim().to_owned();
    let query_looks_like_url = query_trimmed.contains("://")
        || query_trimmed.starts_with("about:")
        || query_trimmed.starts_with("waterwolf:")
        || (query_trimmed.contains('.') && !query_trimmed.contains(' '));
    if browser.address_editing
        && browser.settings.search_suggestions_enabled
        && !browser.omni_dismissed
        && !query_trimmed.is_empty()
        && !query_looks_like_url
        && browser.omni_provider_query != query_trimmed
        && !browser.omni_provider_pending
    {
        actions.push(Action::RequestSuggestions(query_trimmed.clone()));
    }
    let suggestions: Vec<OmniSuggestion> =
        if browser.address_editing && !browser.omni_dismissed && !query_trimmed.is_empty() {
            let mut list: Vec<OmniSuggestion> = Vec::new();
            if let Some(value) = try_calculate(&query_trimmed) {
                let result = format_calc_result(value);
                list.push(OmniSuggestion {
                    kind: OmniKind::Calculator,
                    title: format!("{} = {result}", query_trimmed),
                    detail: "Калькулятор · Enter — скопировать результат".to_owned(),
                    action: OmniAction::CopyResult(result),
                });
            }
            let private_tab = browser.tabs.get(active_index).is_some_and(|tab| tab.private);
            let mut parts = query_trimmed.splitn(2, char::is_whitespace);
            let first = parts.next().unwrap_or("");
            if let Some(engine) = browser.settings.engine_for_keyword(first) {
                let rest = parts.next().unwrap_or("").trim();
                let encoded: String = url::form_urlencoded::byte_serialize(rest.as_bytes()).collect();
                let target = engine.template.replacen("%s", &encoded, 1);
                if url::Url::parse(&target).is_ok() {
                    list.push(OmniSuggestion {
                        kind: OmniKind::Keyword,
                        title: format!("{}: {}", engine.name, if rest.is_empty() { first } else { rest }),
                        detail: target.clone(),
                        action: OmniAction::Navigate(target),
                    });
                }
            }
            let needle = query_trimmed.to_lowercase();
            let active_id = browser.tabs.get(active_index).map(|tab| tab.id);
            let mut tab_matches = 0;
            for tab in &browser.tabs {
                if tab_matches >= 4 {
                    break;
                }
                if Some(tab.id) == active_id || tab.is_start_page() {
                    continue;
                }
                let title = tab.display_title();
                let url = tab.url.as_ref().map(|url| url.to_string()).unwrap_or_default();
                if title.to_lowercase().contains(&needle) || url.to_lowercase().contains(&needle) {
                    list.push(OmniSuggestion {
                        kind: OmniKind::Tab,
                        title,
                        detail: format!("Переключиться на вкладку · {url}"),
                        action: OmniAction::ActivateTab(tab.id),
                    });
                    tab_matches += 1;
                }
            }
            let key = (query.clone(), browser.store.generation());
            if browser.omni_suggestions_key != key {
                browser.omni_suggestions = browser.store.suggestions(&query, 6);
                browser.omni_suggestions_key = key;
            }
            for suggestion in browser.omni_suggestions.clone() {
                let kind = match suggestion.kind {
                    crate::store::SuggestionKind::Bookmark => OmniKind::Bookmark,
                    crate::store::SuggestionKind::History => OmniKind::History,
                };
                list.push(OmniSuggestion {
                    kind,
                    title: suggestion.title,
                    detail: suggestion.url.clone(),
                    action: OmniAction::Navigate(suggestion.url),
                });
            }
            if browser.omni_provider_query == query_trimmed {
                for text in browser.omni_provider_suggestions.clone() {
                    if list.len() >= 12 {
                        break;
                    }
                    if list.iter().any(|item| item.title.eq_ignore_ascii_case(&text)) {
                        continue;
                    }
                    let target = browser.settings.search_for(&text, private_tab).to_string();
                    list.push(OmniSuggestion {
                        kind: OmniKind::Search,
                        title: text,
                        detail: format!("Поиск в {}", browser.settings.search_name),
                        action: OmniAction::Navigate(target),
                    });
                }
            }
            list.truncate(12);
            list
        } else {
            Vec::new()
        };
    if browser
        .omni_selected
        .is_some_and(|index| index >= suggestions.len())
    {
        browser.omni_selected = None;
    }
    if browser.address_editing && !suggestions.is_empty() {
        let down = ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowDown));
        let up = ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowUp));
        let enter = ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Enter));
        let esc = ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
        if down {
            browser.omni_selected = Some(match browser.omni_selected {
                Some(index) => (index + 1).min(suggestions.len() - 1),
                None => 0,
            });
        }
        if up {
            browser.omni_selected = match browser.omni_selected {
                Some(0) | None => None,
                Some(index) => Some(index - 1),
            };
        }
        if esc {
            browser.omni_dismissed = true;
            browser.omni_selected = None;
        }
        if enter {
            let chosen = browser.omni_selected.and_then(|index| suggestions.get(index)).cloned();
            browser.omni_selected = None;
            browser.surrender_focus = true;
            match chosen.map(|item| item.action) {
                Some(OmniAction::Navigate(target)) => {
                    if !target.is_empty() {
                        actions.push(Action::Navigate(target));
                    }
                },
                Some(OmniAction::ActivateTab(id)) => {
                    actions.push(Action::ActivateTab(id));
                },
                Some(OmniAction::CopyResult(result)) => {
                    ctx.copy_text(result.clone());
                    browser.notice = format!("Результат скопирован: {result}");
                    browser.notice_until = Some(std::time::Instant::now() + std::time::Duration::from_secs(2));
                },
                None => {
                    if let Some(value) = try_calculate(&query_trimmed) {
                        let result = format_calc_result(value);
                        ctx.copy_text(result.clone());
                        browser.notice = format!("Результат скопирован: {result}");
                        browser.notice_until = Some(std::time::Instant::now() + std::time::Duration::from_secs(2));
                    } else if !query_trimmed.is_empty() {
                        actions.push(Action::Navigate(query_trimmed.clone()));
                    }
                },
            }
        }
    }

    let omni_font = theme::font(13.0);
    let omni_row_h = ctx.fonts_mut(|fonts| fonts.row_height(&omni_font));
    let text_rect = Rect::from_min_max(
        pos2(text_left, cy - omni_row_h / 2.0),
        pos2(text_right.max(text_left + 40.0), cy + omni_row_h / 2.0),
    );
    let omni_response = ui.put(
        text_rect,
        egui::TextEdit::singleline(&mut browser.address)
            .id(omnibox_id())
            .frame(egui::Frame::NONE)
            .margin(Margin::symmetric(0, 0))
            .font(omni_font)
            .align(Align2::LEFT_CENTER)
            .text_color(theme::text())
            .hint_text(format!(
                "Поиск в {} или адрес",
                browser.settings.search_name
            ))
            .desired_width(text_rect.width()),
    );
    if browser.focus_address_requested {
        omni_response.request_focus();
        browser.focus_address_requested = false;
        browser.webview_focused = false;
        select_all(ctx, omnibox_id(), browser.address.chars().count());
    }
    if omni_response.gained_focus() {
        select_all(ctx, omnibox_id(), browser.address.chars().count());
        browser.omni_selected = None;
        browser.omni_dismissed = false;
        browser.site_info_open = false;
    }
    browser.address_editing = omni_response.has_focus();
    if browser.address_editing {
        browser.webview_focused = false;
    }
    if omni_response.lost_focus() && ctx.input(|i| i.key_pressed(egui::Key::Enter)) {
        let text = browser.address.clone();
        if !text.trim().is_empty() {
            actions.push(Action::Navigate(text));
        }
    }
    if omni_response.has_focus() && ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
        browser.address = browser
            .tabs
            .get(active_index)
            .and_then(|tab| tab.url.as_ref())
            .map(display_url)
            .unwrap_or_default();
        ctx.memory_mut(|memory| memory.surrender_focus(omnibox_id()));
        browser.address_editing = false;
        actions.push(Action::FocusWebview);
    }

    if show_page_actions {
        if let Some((rect, galley)) = &zoom_rect {
            let resp = ui
                .interact(*rect, Id::unique("waterwolf-zoom-badge"), Sense::click())
                .on_hover_text("Сбросить масштаб (Ctrl+0)");
            painter.rect_filled(*rect, CornerRadius::same(10), theme::hover_bg());
            painter.galley(
                pos2(rect.center().x - galley.size().x / 2.0, cy - galley.size().y / 2.0),
                galley.clone(),
                theme::text(),
            );
            if resp.clicked() {
                actions.push(Action::ZoomReset);
            }
        }
        let reader_resp = ui
            .interact(reader_rect, Id::unique("waterwolf-reader"), Sense::click())
            .on_hover_text("Режим чтения");
        if reader_resp.hovered() {
            painter.rect_filled(reader_rect, CornerRadius::same(8), theme::hover_bg());
        }
        draw_reader_icon(
            &painter,
            reader_rect.center(),
            if reader_resp.hovered() { theme::text() } else { theme::text_muted() },
        );
        if reader_resp.clicked() {
            actions.push(Action::ReaderMode);
        }
        if star_url.is_some() {
            let star_response = ui
                .interact(star_rect, Id::unique("waterwolf-star"), Sense::click())
                .on_hover_text(if bookmarked {
                    "Убрать из закладок (Ctrl+D)"
                } else {
                    "В закладки (Ctrl+D)"
                });
            if star_response.hovered() {
                painter.rect_filled(star_rect, CornerRadius::same(8), theme::hover_bg());
            }
            let color = if bookmarked {
                theme::accent()
            } else if star_response.hovered() {
                theme::text()
            } else {
                theme::text_muted()
            };
            draw_icon_star(&painter, star_rect.center(), color, bookmarked);
            if star_response.clicked() {
                actions.push(Action::ToggleBookmark);
            }
        }
    }

    if loading && !browser.address_editing {
        let time = ctx.input(|i| i.time) as f32;
        let phase = (time * 0.55).fract();
        let track_w = omni_rect.width() - 28.0;
        let seg_w = track_w * 0.32;
        let seg_x = omni_rect.left() + 14.0 + (track_w + seg_w) * phase - seg_w;
        let left_x = seg_x.max(omni_rect.left() + 14.0);
        let right_x = (seg_x + seg_w).min(omni_rect.right() - 14.0);
        if right_x > left_x + 2.0 {
            let bar = Rect::from_min_max(
                pos2(left_x, omni_rect.bottom() - 3.0),
                pos2(right_x, omni_rect.bottom() - 1.0),
            );
            painter.rect_filled(bar, CornerRadius::same(1), theme::accent());
        }
    }

    if browser.address_editing && !suggestions.is_empty() {
        egui::Area::new(Id::unique("waterwolf-omni-suggestions"))
            .order(egui::Order::Foreground)
            .fixed_pos(omni_rect.left_bottom() + vec2(0.0, 6.0))
            .show(ctx, |ui| {
                egui::Frame::new()
                    .fill(theme::glass_fill())
                    .stroke(Stroke::new(1.0, theme::hairline()))
                    .corner_radius(CornerRadius::same(14))
                    .inner_margin(Margin::same(6))
                    .shadow(egui::epaint::Shadow {
                        offset: [0, 12],
                        blur: 28,
                        spread: 0,
                        color: Color32::from_black_alpha(150),
                    })
                    .show(ui, |ui| {
                        ui.set_width((omni_rect.width() - 12.0).max(360.0));
                        ui.spacing_mut().item_spacing.y = 1.0;
                        for (index, suggestion) in suggestions.iter().enumerate() {
                            let selected = browser.omni_selected == Some(index);
                            let (rect, resp) = ui
                                .allocate_exact_size(vec2(ui.available_width(), 32.0), Sense::click());
                            if selected {
                                painter.rect_filled(rect, CornerRadius::same(9), Color32::from_rgba_unmultiplied(theme::accent().r(), theme::accent().g(), theme::accent().b(), 56));
                            } else if resp.hovered() {
                                painter.rect_filled(rect, CornerRadius::same(9), theme::hover_bg());
                            }
                            let icon_center = pos2(rect.left() + 17.0, rect.center().y);
                            match suggestion.kind {
                                OmniKind::Bookmark => {
                                    draw_icon_star(ui.painter(), icon_center, theme::accent(), true);
                                },
                                OmniKind::History => {
                                    draw_icon_history(ui.painter(), icon_center, theme::text_muted());
                                },
                                OmniKind::Tab => {
                                    draw_tab_switch_icon(ui.painter(), icon_center, theme::text_muted());
                                },
                                OmniKind::Search | OmniKind::Keyword => {
                                    draw_icon_search(ui.painter(), icon_center, theme::text_muted());
                                },
                                OmniKind::Calculator => {
                                    ui.painter().text(
                                        icon_center,
                                        Align2::CENTER_CENTER,
                                        "=",
                                        theme::font_semibold(14.0),
                                        theme::accent(),
                                    );
                                },
                            }
                            let title_color = theme::text();
                            let title_left = rect.left() + 34.0;
                            let max_w = rect.width() - 46.0;
                            let title_galley = ellipsized(
                                ui.painter(),
                                &suggestion.title,
                                theme::font(13.0),
                                title_color,
                                max_w,
                            );
                            let title_w = title_galley.size().x;
                            ui.painter().galley(
                                pos2(title_left, rect.center().y - title_galley.size().y / 2.0),
                                title_galley,
                                title_color,
                            );
                            if !suggestion.detail.is_empty() {
                                let remaining = max_w - title_w - 8.0;
                                if remaining > 36.0 {
                                    let detail = ellipsized(
                                        ui.painter(),
                                        &format!("— {}", suggestion.detail),
                                        theme::font(12.0),
                                        theme::text_muted(),
                                        remaining,
                                    );
                                    ui.painter().galley(
                                        pos2(title_left + title_w + 7.0, rect.center().y - detail.size().y / 2.0),
                                        detail,
                                        theme::text_muted(),
                                    );
                                }
                            }
                            if resp.clicked() {
                                browser.omni_selected = None;
                                browser.surrender_focus = true;
                                match &suggestion.action {
                                    OmniAction::Navigate(url) => {
                                        actions.push(Action::Navigate(url.clone()));
                                    },
                                    OmniAction::ActivateTab(id) => {
                                        actions.push(Action::ActivateTab(*id));
                                    },
                                    OmniAction::CopyResult(result) => {
                                        ctx.copy_text(result.clone());
                                        browser.notice = format!("Результат скопирован: {result}");
                                        browser.notice_until = Some(std::time::Instant::now() + std::time::Duration::from_secs(2));
                                    },
                                }
                            }
                        }
                    });
            });
    }

    // ── Site info popover ────────────────────────────────────────────────
    if browser.site_info_open && !browser.address_editing {
        let tab_info = browser.tabs.get(active_index).map(|tab| {
            let url = tab.url.clone();
            let host = url
                .as_ref()
                .and_then(|u| u.host_str().map(str::to_owned))
                .unwrap_or_default();
            let secure = url.as_ref().is_some_and(|u| u.scheme() == "https");
            let file = url.as_ref().is_some_and(|u| u.scheme() == "file");
            (host, secure, file)
        });
        if let Some((host, secure, file)) = tab_info {
            let popup_pos = pos2(omni_rect.left(), omni_rect.bottom() + 6.0);
            let area = egui::Area::new(Id::unique("waterwolf-site-info-popup"))
                .order(egui::Order::Foreground)
                .fixed_pos(popup_pos)
                .show(ctx, |ui| {
                    egui::Frame::new()
                        .fill(theme::glass_fill())
                        .stroke(Stroke::new(1.0, theme::hairline()))
                        .corner_radius(CornerRadius::same(14))
                        .inner_margin(Margin::same(14))
                        .shadow(egui::epaint::Shadow {
                            offset: [0, 10],
                            blur: 24,
                            spread: 0,
                            color: Color32::from_black_alpha(140),
                        })
                        .show(ui, |ui| {
                            ui.set_width(300.0);
                            let title = if host.is_empty() { "Локальный файл".to_owned() } else { host.clone() };
                            ui.label(
                                egui::RichText::new(title)
                                    .font(theme::font_semibold(14.0))
                                    .color(theme::text()),
                            );
                            ui.add_space(2.0);
                            let (status, color) = if file {
                                ("Локальный файл", theme::text_muted())
                            } else if secure {
                                ("Соединение защищено", theme::success())
                            } else {
                                ("Соединение не защищено", theme::warning())
                            };
                            ui.label(egui::RichText::new(status).font(theme::font(12.0)).color(color));
                            ui.add_space(6.0);
                            ui.separator();
                            if browser.settings.adblock_enabled && !host.is_empty() {
                                let host_lower = host.to_ascii_lowercase();
                                let allowed = browser
                                    .settings
                                    .adblock_allowlist
                                    .iter()
                                    .any(|entry| entry.eq_ignore_ascii_case(&host_lower));
                                let mut block = !allowed;
                                if ui.checkbox(&mut block, "Блокировать рекламу и трекеры").changed() {
                                    let mut list = browser.settings.adblock_allowlist.clone();
                                    list.retain(|entry| !entry.eq_ignore_ascii_case(&host_lower));
                                    if !block {
                                        list.push(host_lower.clone());
                                    }
                                    browser.settings.set_adblock_allowlist(list);
                                    actions.push(Action::Reload);
                                }
                            }
                            if !host.is_empty() {
                                if text_button(ui, "Удалить cookie и данные сайта", 260.0) {
                                    actions.push(Action::ClearSiteForHost(host.clone()));
                                    browser.site_info_open = false;
                                }
                            }
                        });
                });
            let pointer = ctx.input(|i| i.pointer.interact_pos());
            let pressed = ctx.input(|i| i.pointer.any_pressed());
            if pressed
                && pointer.is_some_and(|p| {
                    !area.response.rect.contains(p) && !leading_rect.contains(p) && !omni_rect.contains(p)
                })
            {
                browser.site_info_open = false;
            }
        } else {
            browser.site_info_open = false;
        }
    }

    // ── Downloads button ─────────────────────────────────────────────────
    if has_downloads {
        let active_download = browser
            .store
            .downloads
            .iter()
            .any(|entry| entry.state == "active" || entry.state == "paused");
        let resp = ui
            .interact(downloads_rect, Id::unique("waterwolf-downloads"), Sense::click())
            .on_hover_text("Загрузки (Ctrl+J)");
        if browser.downloads_popover || resp.hovered() {
            painter.rect_filled(downloads_rect, CornerRadius::same(9), theme::hover_bg());
        }
        draw_download_icon(
            &painter,
            downloads_rect.center(),
            if active_download || browser.downloads_popover { theme::accent() } else { theme::text_muted() },
            active_download,
            ctx.input(|i| i.time),
        );
        if resp.clicked() {
            browser.downloads_popover = !browser.downloads_popover;
            browser.menu_open = false;
            browser.profile_menu_open = false;
            browser.site_info_open = false;
        }
    }

    // ── Waterwolf menu button (wolf logo) ────────────────────────────────
    let menu_response = ui
        .interact(menu_rect, Id::unique("waterwolf-menu"), Sense::click())
        .on_hover_text("Меню Waterwolf");
    if browser.menu_open || menu_response.hovered() {
        painter.rect_filled(
            menu_rect,
            CornerRadius::same(9),
            if browser.menu_open { theme::overlay(32) } else { theme::hover_bg() },
        );
    }
    if let Some(textures) = &browser.textures {
        painter.image(
            textures.logo_small.id(),
            menu_rect.shrink(4.0),
            uv_full(),
            Color32::WHITE,
        );
    }
    if menu_response.clicked() {
        actions.push(Action::ToggleMenu);
        browser.downloads_popover = false;
    }
}

fn draw_sidebar_icon(painter: &Painter, c: Pos2, color: Color32, filled: bool) {
    let rect = Rect::from_center_size(c, vec2(17.0, 14.0));
    painter.rect_stroke(rect, CornerRadius::same(3), Stroke::new(1.4, color), StrokeKind::Inside);
    let split = rect.left() + rect.width() * 0.36;
    painter.line_segment([pos2(split, rect.top() + 1.0), pos2(split, rect.bottom() - 1.0)], Stroke::new(1.2, color));
    if filled {
        let panel = Rect::from_min_max(pos2(rect.left() + 1.2, rect.top() + 1.2), pos2(split - 0.8, rect.bottom() - 1.2));
        painter.rect_filled(panel, CornerRadius { nw: 2, sw: 2, ne: 0, se: 0 }, color);
    }
}

fn draw_reader_icon(painter: &Painter, c: Pos2, color: Color32) {
    let rect = Rect::from_center_size(c, vec2(13.0, 15.0));
    painter.rect_stroke(rect, CornerRadius::same(2), Stroke::new(1.3, color), StrokeKind::Inside);
    for i in 0..3 {
        let y = rect.top() + 4.5 + i as f32 * 3.0;
        let right = if i == 2 { rect.right() - 5.0 } else { rect.right() - 3.0 };
        painter.line_segment([pos2(rect.left() + 3.0, y), pos2(right, y)], Stroke::new(1.1, color));
    }
}

fn draw_warning_icon(painter: &Painter, c: Pos2, color: Color32) {
    let r = 6.5;
    let top = pos2(c.x, c.y - r);
    let left = pos2(c.x - r * 0.92, c.y + r * 0.72);
    let right = pos2(c.x + r * 0.92, c.y + r * 0.72);
    painter.line_segment([top, left], Stroke::new(1.5, color));
    painter.line_segment([left, right], Stroke::new(1.5, color));
    painter.line_segment([right, top], Stroke::new(1.5, color));
    painter.line_segment([pos2(c.x, c.y - 2.0), pos2(c.x, c.y + 1.5)], Stroke::new(1.4, color));
    painter.circle_filled(pos2(c.x, c.y + 3.8), 0.9, color);
}

fn draw_tab_switch_icon(painter: &Painter, c: Pos2, color: Color32) {
    let rect = Rect::from_center_size(c, vec2(12.0, 12.0));
    painter.rect_stroke(rect, CornerRadius::same(2), Stroke::new(1.2, color), StrokeKind::Inside);
    painter.line_segment([pos2(rect.left() + 3.0, c.y), pos2(rect.right() - 3.0, c.y)], Stroke::new(1.2, color));
    painter.line_segment([pos2(rect.right() - 5.0, c.y - 2.0), pos2(rect.right() - 3.0, c.y)], Stroke::new(1.2, color));
    painter.line_segment([pos2(rect.right() - 5.0, c.y + 2.0), pos2(rect.right() - 3.0, c.y)], Stroke::new(1.2, color));
}

fn draw_download_icon(painter: &Painter, c: Pos2, color: Color32, active: bool, time: f64) {
    if active {
        let radius = 9.0;
        let phase = (time * 1.2).fract() as f32;
        let mut points = Vec::new();
        for i in 0..18 {
            let t = i as f32 / 17.0;
            let angle = -std::f32::consts::FRAC_PI_2 + phase * std::f32::consts::TAU + t * std::f32::consts::TAU * 0.72;
            points.push(pos2(c.x + angle.cos() * radius, c.y + angle.sin() * radius));
        }
        for pair in points.windows(2) {
            painter.line_segment([pair[0], pair[1]], Stroke::new(1.8, color));
        }
        painter.line_segment([pos2(c.x, c.y - 3.0), pos2(c.x, c.y + 2.5)], Stroke::new(1.6, color));
        painter.line_segment([pos2(c.x - 2.5, c.y), pos2(c.x, c.y + 2.5)], Stroke::new(1.6, color));
        painter.line_segment([pos2(c.x + 2.5, c.y), pos2(c.x, c.y + 2.5)], Stroke::new(1.6, color));
    } else {
        painter.circle_stroke(c, 8.0, Stroke::new(1.5, color));
        painter.line_segment([pos2(c.x, c.y - 4.0), pos2(c.x, c.y + 2.5)], Stroke::new(1.5, color));
        painter.line_segment([pos2(c.x - 2.5, c.y), pos2(c.x, c.y + 2.5)], Stroke::new(1.5, color));
        painter.line_segment([pos2(c.x + 2.5, c.y), pos2(c.x, c.y + 2.5)], Stroke::new(1.5, color));
    }
}

#[allow(clippy::too_many_arguments)]
fn nav_button(
    ui: &mut Ui,
    painter: &Painter,
    top_left: Pos2,
    size: f32,
    id: &str,
    enabled: bool,
    tooltip: &str,
    icon: fn(&Painter, Pos2, Color32),
) -> bool {
    let rect = Rect::from_min_size(top_left, vec2(size, size));
    let resp = ui.interact(rect, Id::unique(id), Sense::click());
    let hovered = enabled && resp.hovered();
    if hovered {
        painter.rect_filled(rect, CornerRadius::same(9), theme::hover_bg());
    }
    let color = if !enabled {
        theme::text_faint()
    } else if hovered {
        theme::text()
    } else {
        theme::text_muted()
    };
    icon(painter, rect.center(), color);
    let resp = if enabled {
        resp.on_hover_text(tooltip)
    } else {
        resp
    };
    enabled && resp.clicked()
}

// ── Page overlays (status text, loading bar) ──────────────────────────────

fn draw_page_overlays(ui: &Ui, ctx: &egui::Context, browser: &Browser, content_rect: Rect) {
    let painter = ui.painter();
    let Some(tab) = browser.active_tab() else {
        return;
    };
    let _ = ctx;
    if let Some(status) = &tab.status_text {
        if !status.is_empty() {
            let galley = ellipsized(
                painter,
                status,
                theme::font(11.5),
                theme::text(),
                (content_rect.width() * 0.6).max(120.0),
            );
            let pad = vec2(10.0, 5.0);
            let size = galley.size() + pad * 2.0;
            let rect = Rect::from_min_size(
                pos2(content_rect.left() + 8.0, content_rect.bottom() - size.y - 8.0),
                size,
            );
            let pill_r = (size.y / 2.0).round().clamp(1.0, 255.0) as u8;
            painter.rect_filled(rect, CornerRadius::same(pill_r), theme::glass_fill());
            painter.rect_stroke(
                rect,
                CornerRadius::same(pill_r),
                Stroke::new(1.0, theme::hairline()),
                StrokeKind::Inside,
            );
            painter.galley(rect.min + pad, galley, theme::text());
        }
    }
}

// ── Start page ────────────────────────────────────────────────────────────

fn wallpaper_title(setting: &str) -> &'static str {
    match setting.trim().to_ascii_lowercase().as_str() {
        "" | "lone" => "Одинокий волк",
        "moon" => "Погоня при луне",
        "steppe" => "Тройка в степи",
        "none" => "Без картины",
        _ => "Своя картина",
    }
}

fn hsl_to_rgb(hue: f32, sat: f32, light: f32) -> [u8; 3] {
    let c = (1.0 - (2.0 * light - 1.0).abs()) * sat;
    let h = hue.rem_euclid(360.0) / 60.0;
    let x = c * (1.0 - (h % 2.0 - 1.0).abs());
    let (r1, g1, b1) = match h as i32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    let m = light - c / 2.0;
    [
        ((r1 + m) * 255.0).clamp(0.0, 255.0) as u8,
        ((g1 + m) * 255.0).clamp(0.0, 255.0) as u8,
        ((b1 + m) * 255.0).clamp(0.0, 255.0) as u8,
    ]
}

fn link_tile_color(name: &str) -> [u8; 3] {
    let hash = name
        .chars()
        .fold(7u32, |acc, ch| acc.wrapping_mul(31).wrapping_add(ch as u32) % 360);
    hsl_to_rgb(hash as f32, 0.45, 0.62)
}

fn draw_gradient_stops(painter: &Painter, rect: Rect, stops: &[(f32, Color32)]) {
    let mut mesh = egui::Mesh::default();
    for (t, color) in stops {
        let y = rect.top() + rect.height() * t.clamp(0.0, 1.0);
        mesh.colored_vertex(pos2(rect.left(), y), *color);
        mesh.colored_vertex(pos2(rect.right(), y), *color);
    }
    for i in 0..stops.len().saturating_sub(1) {
        let base = (i * 2) as u32;
        mesh.add_triangle(base, base + 1, base + 2);
        mesh.add_triangle(base + 1, base + 3, base + 2);
    }
    painter.add(egui::Shape::mesh(mesh));
}

fn draw_popup_row(ui: &mut Ui, label: &str, color: Color32) -> bool {
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 30.0), Sense::click());
    if resp.hovered() {
        ui.painter().rect_filled(rect, CornerRadius::same(8), theme::hover_bg());
    }
    ui.painter().text(
        pos2(rect.left() + 10.0, rect.center().y),
        Align2::LEFT_CENTER,
        label,
        theme::font(13.0),
        color,
    );
    resp.clicked()
}

fn draw_start_page(
    ui: &mut Ui,
    ctx: &egui::Context,
    browser: &mut Browser,
    actions: &mut Vec<Action>,
    rect: Rect,
) {
    let painter = ui.painter().with_clip_rect(rect);
    let private_tab = browser.active_tab().is_some_and(|tab| tab.private);
    let wallpaper_setting = browser.settings.newtab_wallpaper.trim().to_owned();
    let builtin_name = match wallpaper_setting.to_ascii_lowercase().as_str() {
        "" => "lone",
        "lone" | "moon" | "steppe" | "none" => wallpaper_setting.as_str(),
        _ => "",
    };
    let custom = if builtin_name.is_empty() {
        browser.start_icons.custom_wallpaper(ctx, &wallpaper_setting)
    } else {
        None
    };
    let custom_active = custom.is_some();
    let wallpaper = if private_tab {
        browser.start_icons.private_wallpaper(ctx)
    } else if custom_active {
        custom
    } else {
        browser.start_icons.builtin_wallpaper(ctx, builtin_name)
    };
    let has_picture = wallpaper.is_some();

    if let Some(texture) = &wallpaper {
        let tex_size = texture.resolution_vec2();
        let aspect = (tex_size.x / tex_size.y.max(1.0)).max(0.1);
        let drawn_w = rect.width().max(rect.height() * aspect);
        let drawn_h = (drawn_w / aspect).max(rect.height());
        let excess = (drawn_h - rect.height()).max(0.0);
        let cut = excess.min((drawn_h * 0.8 - rect.height()).max(0.0));
        let offset_y = excess / 2.0 - cut;
        let image_rect = Rect::from_center_size(
            rect.center() + vec2(0.0, offset_y),
            vec2(drawn_w, drawn_h),
        );
        painter.image(texture.id(), image_rect, uv_full(), Color32::WHITE);
        draw_gradient_stops(
            &painter,
            rect,
            &[
                (0.0, Color32::from_black_alpha(110)),
                (0.55, Color32::from_black_alpha(48)),
                (1.0, Color32::from_black_alpha(82)),
            ],
        );
    } else {
        painter.rect_filled(rect, CornerRadius::same(theme::CONTENT_RADIUS), theme::surface());
        let glow = if theme::is_light() {
            Color32::from_rgba_unmultiplied(theme::accent().r(), theme::accent().g(), theme::accent().b(), 28)
        } else {
            Color32::from_rgba_unmultiplied(theme::accent().r(), theme::accent().g(), theme::accent().b(), 40)
        };
        draw_radial_glow(&painter, pos2(rect.center().x, rect.top()), rect.width() * 0.7, glow);
    }

    let primary = if has_picture { Color32::WHITE } else { theme::text() };
    let secondary = if has_picture {
        Color32::from_white_alpha(188)
    } else {
        theme::text_muted()
    };
    let faint = if has_picture {
        Color32::from_white_alpha(140)
    } else {
        theme::text_faint()
    };
    let glass_fill = if has_picture {
        Color32::from_rgba_unmultiplied(18, 28, 42, 128)
    } else if theme::is_light() {
        Color32::from_rgba_unmultiplied(255, 255, 255, 205)
    } else {
        Color32::from_rgba_unmultiplied(255, 255, 255, 18)
    };
    let glass_hover = if has_picture {
        Color32::from_rgba_unmultiplied(24, 38, 56, 176)
    } else if theme::is_light() {
        Color32::from_rgba_unmultiplied(255, 255, 255, 238)
    } else {
        Color32::from_rgba_unmultiplied(255, 255, 255, 32)
    };
    let glass_stroke = if has_picture {
        Color32::from_white_alpha(38)
    } else {
        theme::hairline()
    };

    let background = ui.interact(rect, Id::unique("waterwolf-start-bg"), Sense::click());
    if background.clicked() {
        ctx.memory_mut(|memory| memory.surrender_focus(start_search_id()));
        browser.webview_focused = false;
        browser.wallpaper_menu_open = false;
        browser.quick_link_menu = None;
    }

    let center_x = rect.center().x;
    let compact = rect.height() < 520.0;
    let hero_top = rect.top()
        + if has_picture {
            (rect.height() * 0.045).max(16.0)
        } else {
            (rect.height() * 0.13).max(16.0)
        };
    let logo_size = if compact { 60.0 } else { 88.0 };
    let logo_rect = Rect::from_center_size(
        pos2(center_x, hero_top + logo_size / 2.0),
        vec2(logo_size, logo_size),
    );
    if let Some(textures) = &browser.textures {
        painter.image(textures.logo_large.id(), logo_rect, uv_full(), Color32::WHITE);
    }
    let brand_size = if compact { 22.0 } else { 30.0 };
    let brand_y = logo_rect.bottom() + if compact { 8.0 } else { 12.0 };
    let brand_galley = painter.layout_no_wrap(
        "Waterwolf".to_owned(),
        theme::font_display(brand_size),
        primary,
    );
    if has_picture {
        let shadow_galley = painter.layout_no_wrap(
            "Waterwolf".to_owned(),
            theme::font_display(brand_size),
            Color32::from_black_alpha(110),
        );
        painter.galley(
            pos2(center_x - shadow_galley.size().x / 2.0, brand_y + 3.0),
            shadow_galley,
            Color32::from_black_alpha(110),
        );
    }
    painter.galley(
        pos2(center_x - brand_galley.size().x / 2.0, brand_y),
        brand_galley.clone(),
        primary,
    );

    // ── Search pill (focuses the address bar, like Sonnet) ───────────────
    let search_w = (rect.width() - 40.0).clamp(280.0, 540.0);
    let search_h = 46.0;
    let search_top = brand_y + brand_galley.size().y + 20.0;
    let search_rect = Rect::from_min_size(
        pos2(center_x - search_w / 2.0, search_top),
        vec2(search_w, search_h),
    );
    let search_hovered = ctx
        .pointer_latest_pos()
        .is_some_and(|pointer| search_rect.contains(pointer));
    let search_resp = ui
        .interact(
            search_rect,
            Id::unique("waterwolf-start-search-pill"),
            Sense::click(),
        )
        .on_hover_text("Перейти в адресную строку (Ctrl+L)");
    painter.rect_filled(
        search_rect,
        CornerRadius::same(23),
        if search_hovered { glass_hover } else { glass_fill },
    );
    painter.rect_stroke(
        search_rect,
        CornerRadius::same(23),
        Stroke::new(1.0, if search_hovered { theme::accent() } else { glass_stroke }),
        StrokeKind::Inside,
    );
    draw_icon_search(
        &painter,
        pos2(search_rect.left() + 20.0, search_rect.center().y),
        secondary,
    );
    painter.text(
        pos2(search_rect.left() + 42.0, search_rect.center().y),
        Align2::LEFT_CENTER,
        "Поиск или адрес сайта",
        theme::font(15.0),
        secondary,
    );
    painter.text(
        pos2(search_rect.right() - 18.0, search_rect.center().y),
        Align2::RIGHT_CENTER,
        "Ctrl+L",
        theme::font_semibold(11.0),
        faint,
    );
    if search_resp.clicked() {
        actions.push(Action::FocusAddressBar);
    }

    if private_tab {
        let note_w = 640.0_f32.min(rect.width() - 40.0);
        let title = "Приватное окно";
        let body = "История, cookie и данные сайтов не сохраняются и стираются при закрытии окна.\nЗагруженные файлы и закладки остаются на компьютере.";
        let title_galley = painter.layout_no_wrap(title.to_owned(), theme::font_semibold(15.0), primary);
        let mut job = egui::text::LayoutJob::single_section(
            body.to_owned(),
            egui::TextFormat {
                font_id: theme::font(12.5),
                color: secondary,
                ..Default::default()
            },
        );
        job.wrap = egui::text::TextWrapping {
            max_width: note_w - 48.0,
            max_rows: 3,
            break_anywhere: true,
            overflow_character: Some('…'),
        };
        job.halign = egui::Align::Center;
        let body_galley = painter.layout_job(job);
        let note_h = 18.0 + 22.0 + 8.0 + body_galley.size().y + 18.0;
        let note_rect = Rect::from_min_size(
            pos2(center_x - note_w / 2.0, search_rect.bottom() + 22.0),
            vec2(note_w, note_h),
        );
        painter.rect_filled(note_rect, CornerRadius::same(18), glass_fill);
        painter.rect_stroke(note_rect, CornerRadius::same(18), Stroke::new(1.0, glass_stroke), StrokeKind::Inside);
        let ey = note_rect.top() + 18.0 + 11.0;
        let ex = center_x - title_galley.size().x / 2.0 - 16.0;
        painter.circle_stroke(pos2(ex - 4.0, ey), 4.0, Stroke::new(1.5, primary));
        painter.circle_stroke(pos2(ex + 4.0, ey), 4.0, Stroke::new(1.5, primary));
        painter.galley(
            pos2(center_x - title_galley.size().x / 2.0, note_rect.top() + 18.0),
            title_galley,
            primary,
        );
        painter.galley(
            pos2(center_x - body_galley.size().x / 2.0, note_rect.top() + 18.0 + 22.0 + 8.0),
            body_galley,
            secondary,
        );
    } else {
        let links = browser.store.quick_links.clone();
        let item_count = links.len() + usize::from(links.len() < 18);
        let columns = item_count.clamp(1, 7);
        let tile_w = 86.0;
        let tile_h = 76.0;
        let gap = 10.0;
        let grid_w = columns as f32 * tile_w + (columns as f32 - 1.0) * gap;
        let grid_left = center_x - grid_w / 2.0;
        let grid_top = search_rect.bottom() + 22.0;
        let mut hovered_link: Option<(usize, Rect)> = None;
        let pointer = ctx.pointer_latest_pos();
        for (index, link) in links.iter().enumerate() {
            let col = index % columns;
            let row = index / columns;
            let tile_rect = Rect::from_min_size(
                pos2(
                    grid_left + col as f32 * (tile_w + gap),
                    grid_top + row as f32 * (tile_h + gap),
                ),
                vec2(tile_w, tile_h),
            );
            let resp = ui
                .interact(
                    tile_rect,
                    Id::unique(("waterwolf-tile", index, link.url.as_str())),
                    Sense::click(),
                )
                .on_hover_text(link.url.clone());
            let hovered = resp.hovered();
            if hovered {
                hovered_link = Some((index, tile_rect));
            }
            painter.rect_filled(
                tile_rect,
                CornerRadius::same(18),
                if hovered { glass_hover } else { glass_fill },
            );
            painter.rect_stroke(
                tile_rect,
                CornerRadius::same(18),
                Stroke::new(1.0, if hovered { theme::accent() } else { glass_stroke }),
                StrokeKind::Inside,
            );
            let icon_center = pos2(tile_rect.center().x, tile_rect.top() + 27.0);
            let icon = browser.start_icons.texture(ctx, link);
            match icon {
                Some(texture) => {
                    let icon_rect = Rect::from_center_size(icon_center, vec2(30.0, 30.0));
                    painter.image(texture.id(), icon_rect, uv_full(), Color32::WHITE);
                },
                None => {
                    let color = link_tile_color(&link.name);
                    let plate = Rect::from_center_size(icon_center, vec2(30.0, 30.0));
                    painter.rect_filled(
                        plate,
                        CornerRadius::same(8),
                        Color32::from_rgb(color[0], color[1], color[2]),
                    );
                    let letter = link
                        .name
                        .chars()
                        .find(|ch| ch.is_alphanumeric())
                        .or_else(|| link.name.chars().next())
                        .unwrap_or('?')
                        .to_uppercase()
                        .next()
                        .unwrap_or('?')
                        .to_string();
                    painter.text(
                        icon_center,
                        Align2::CENTER_CENTER,
                        letter,
                        theme::font_semibold(17.0),
                        Color32::WHITE,
                    );
                },
            }
            let name_galley = ellipsized(
                &painter,
                &link.name,
                theme::font_semibold(11.5),
                primary,
                tile_w - 10.0,
            );
            painter.galley(
                pos2(
                    tile_rect.center().x - name_galley.size().x / 2.0,
                    tile_rect.top() + 53.0,
                ),
                name_galley,
                primary,
            );
            if resp.clicked() {
                actions.push(Action::Navigate(link.url.clone()));
            } else if resp.secondary_clicked() {
                if let Some(pointer) = pointer {
                    browser.quick_link_menu = Some((index, pointer));
                    browser.menu_open = false;
                    browser.profile_menu_open = false;
                }
            }
        }
        if links.len() < 18 {
            let index = links.len();
            let col = index % columns;
            let row = index / columns;
            let tile_rect = Rect::from_min_size(
                pos2(
                    grid_left + col as f32 * (tile_w + gap),
                    grid_top + row as f32 * (tile_h + gap),
                ),
                vec2(tile_w, tile_h),
            );
            let resp = ui
                .interact(tile_rect, Id::unique("waterwolf-tile-add"), Sense::click())
                .on_hover_text("Добавить быструю ссылку");
            let hovered = resp.hovered();
            let dashed = if hovered { theme::accent() } else { glass_stroke };
            draw_dashed_rounded_rect(&painter, tile_rect, 18.0, dashed);
            let c = pos2(tile_rect.center().x, tile_rect.top() + 27.0);
            let plus = Stroke::new(1.5, secondary);
            painter.line_segment([pos2(c.x - 7.0, c.y), pos2(c.x + 7.0, c.y)], plus);
            painter.line_segment([pos2(c.x, c.y - 7.0), pos2(c.x, c.y + 7.0)], plus);
            let galley = painter.layout_no_wrap("Добавить".to_owned(), theme::font(11.5), secondary);
            painter.galley(
                pos2(tile_rect.center().x - galley.size().x / 2.0, tile_rect.top() + 53.0),
                galley,
                secondary,
            );
            if resp.clicked() {
                browser.quick_link_edit = Some((None, String::new(), String::new()));
            }
        }

        // Wallpaper switcher pill at the bottom right.
        let setting_label = if has_picture {
            if custom_active {
                "Своя картина".to_owned()
            } else {
                format!("{} · А. Ковальский", wallpaper_title(&wallpaper_setting))
            }
        } else {
            "Картина".to_owned()
        };
        let galley = painter.layout_no_wrap(setting_label.clone(), theme::font(11.0), secondary);
        let pill_w = galley.size().x + 42.0;
        let pill_rect = Rect::from_min_size(
            pos2(rect.right() - 14.0 - pill_w, rect.bottom() - 14.0 - 28.0),
            vec2(pill_w, 28.0),
        );
        let pill_resp = ui
            .interact(pill_rect, Id::unique("waterwolf-wallpaper-pill"), Sense::click())
            .on_hover_text("Картина на стартовой");
        if browser.wallpaper_menu_open || pill_resp.hovered() {
            painter.rect_filled(pill_rect, CornerRadius::same(14), glass_hover);
        } else {
            painter.rect_filled(pill_rect, CornerRadius::same(14), glass_fill);
        }
        painter.rect_stroke(pill_rect, CornerRadius::same(14), Stroke::new(1.0, glass_stroke), StrokeKind::Inside);
        draw_photo_icon(&painter, pos2(pill_rect.left() + 16.0, pill_rect.center().y), secondary);
        painter.galley(
            pos2(pill_rect.left() + 28.0, pill_rect.center().y - galley.size().y / 2.0),
            galley,
            secondary,
        );
        if pill_resp.clicked() {
            browser.wallpaper_menu_open = !browser.wallpaper_menu_open;
            browser.quick_link_menu = None;
        }
        if browser.wallpaper_menu_open {
            let menu_pos = pos2(pill_rect.right() - 220.0, pill_rect.top() - 6.0);
            let area = egui::Area::new(Id::unique("waterwolf-wallpaper-menu"))
                .order(egui::Order::Foreground)
                .fixed_pos(menu_pos)
                .pivot(Align2::RIGHT_BOTTOM)
                .show(ctx, |ui| {
                    egui::Frame::new()
                        .fill(theme::glass_fill())
                        .stroke(Stroke::new(1.0, theme::hairline()))
                        .corner_radius(CornerRadius::same(14))
                        .inner_margin(Margin::same(6))
                        .shadow(egui::epaint::Shadow {
                            offset: [0, 12],
                            blur: 28,
                            spread: 0,
                            color: Color32::from_black_alpha(150),
                        })
                        .show(ui, |ui| {
                            ui.set_width(214.0);
                            ui.spacing_mut().item_spacing.y = 1.0;
                            let current = if wallpaper_setting.is_empty() { "lone" } else { wallpaper_setting.as_str() };
                            for (value, title) in [
                                ("lone", "Одинокий волк"),
                                ("moon", "Погоня при луне"),
                                ("steppe", "Тройка в степи"),
                                ("none", "Без картины"),
                            ] {
                                let selected = current.eq_ignore_ascii_case(value);
                                let label = if selected { format!("✓  {title}") } else { format!("    {title}") };
                                if draw_popup_row(ui, &label, if selected { theme::accent() } else { theme::text() }) {
                                    actions.push(Action::SetNewtabWallpaper(value.to_owned()));
                                    browser.wallpaper_menu_open = false;
                                }
                            }
                        });
                });
            let pointer = ctx.input(|i| i.pointer.interact_pos());
            if ctx.input(|i| i.pointer.any_pressed())
                && pointer.is_some_and(|p| !area.response.rect.contains(p) && !pill_rect.contains(p))
            {
                browser.wallpaper_menu_open = false;
            }
        }

        // Quick link context menu.
        if let Some((index, pos)) = browser.quick_link_menu {
            if index < links.len() {
                let link = links[index].clone();
                let menu_pos = pos2(
                    pos.x.clamp(4.0, (rect.right() - 220.0).max(4.0)),
                    pos.y.clamp(4.0, (rect.bottom() - 150.0).max(4.0)),
                );
                let area = egui::Area::new(Id::unique("waterwolf-quick-link-menu"))
                    .order(egui::Order::Foreground)
                    .fixed_pos(menu_pos)
                    .show(ctx, |ui| {
                        egui::Frame::new()
                            .fill(theme::glass_fill())
                            .stroke(Stroke::new(1.0, theme::hairline()))
                            .corner_radius(CornerRadius::same(12))
                            .inner_margin(Margin::same(6))
                            .shadow(egui::epaint::Shadow {
                                offset: [0, 10],
                                blur: 24,
                                spread: 0,
                                color: Color32::from_black_alpha(140),
                            })
                            .show(ui, |ui| {
                                ui.set_width(204.0);
                                ui.spacing_mut().item_spacing.y = 1.0;
                                if draw_popup_row(ui, "Изменить…", theme::text()) {
                                    browser.quick_link_edit = Some((Some(index), link.name.clone(), link.url.clone()));
                                    browser.quick_link_menu = None;
                                }
                                if draw_popup_row(ui, "Переместить левее", if index > 0 { theme::text() } else { theme::text_faint() }) && index > 0 {
                                    let mut list = browser.store.quick_links.clone();
                                    list.swap(index, index - 1);
                                    browser.store.set_quick_links(list);
                                    browser.quick_link_menu = None;
                                }
                                if draw_popup_row(ui, "Переместить правее", if index + 1 < links.len() { theme::text() } else { theme::text_faint() }) && index + 1 < links.len() {
                                    let mut list = browser.store.quick_links.clone();
                                    list.swap(index, index + 1);
                                    browser.store.set_quick_links(list);
                                    browser.quick_link_menu = None;
                                }
                                ui.add_space(2.0);
                                if draw_popup_row(ui, "Удалить", theme::danger()) {
                                    let mut list = browser.store.quick_links.clone();
                                    list.remove(index);
                                    browser.store.set_quick_links(list);
                                    browser.quick_link_menu = None;
                                }
                            });
                    });
                let pointer = ctx.input(|i| i.pointer.interact_pos());
                if ctx.input(|i| i.pointer.any_pressed())
                    && pointer.is_some_and(|p| !area.response.rect.contains(p))
                {
                    browser.quick_link_menu = None;
                }
            } else {
                browser.quick_link_menu = None;
            }
        }
        let _ = hovered_link;
    }
}

fn draw_photo_icon(painter: &Painter, c: Pos2, color: Color32) {
    let rect = Rect::from_center_size(c, vec2(13.0, 11.0));
    painter.rect_stroke(rect, CornerRadius::same(2), Stroke::new(1.2, color), StrokeKind::Inside);
    painter.circle_filled(pos2(rect.left() + 3.6, rect.top() + 3.4), 1.1, color);
    painter.line_segment([pos2(rect.left() + 1.8, rect.bottom() - 2.2), pos2(rect.left() + 5.2, rect.center().y + 0.5)], Stroke::new(1.1, color));
    painter.line_segment([pos2(rect.left() + 5.2, rect.center().y + 0.5), pos2(rect.left() + 8.0, rect.bottom() - 3.4)], Stroke::new(1.1, color));
    painter.line_segment([pos2(rect.left() + 8.0, rect.bottom() - 3.4), pos2(rect.right() - 1.8, rect.center().y - 0.5)], Stroke::new(1.1, color));
}

fn draw_dashed_rounded_rect(painter: &Painter, rect: Rect, radius: f32, color: Color32) {
    let r = radius.min(rect.width() / 2.0).min(rect.height() / 2.0);
    let dash = 5.0;
    let gap = 4.0;
    let stroke = Stroke::new(1.0, color);
    let draw_line = |a: Pos2, b: Pos2| {
        let len = (b - a).length();
        if len <= 0.01 {
            return;
        }
        let dir = (b - a) / len;
        let mut t = 0.0;
        while t < len {
            let end = (t + dash).min(len);
            painter.line_segment([a + dir * t, a + dir * end], stroke);
            t += dash + gap;
        }
    };
    let arc_points = |cx: f32, cy: f32, start: f32, end: f32| -> Vec<Pos2> {
        let mut pts = Vec::new();
        for i in 0..=8 {
            let a = start + (end - start) * i as f32 / 8.0;
            pts.push(pos2(cx + a.cos() * r, cy + a.sin() * r));
        }
        pts
    };
    draw_line(pos2(rect.left() + r, rect.top()), pos2(rect.right() - r, rect.top()));
    draw_line(pos2(rect.right(), rect.top() + r), pos2(rect.right(), rect.bottom() - r));
    draw_line(pos2(rect.right() - r, rect.bottom()), pos2(rect.left() + r, rect.bottom()));
    draw_line(pos2(rect.left(), rect.bottom() - r), pos2(rect.left(), rect.top() + r));
    for pts in [
        arc_points(rect.left() + r, rect.top() + r, std::f32::consts::PI, std::f32::consts::PI * 1.5),
        arc_points(rect.right() - r, rect.top() + r, std::f32::consts::PI * 1.5, std::f32::consts::TAU),
        arc_points(rect.right() - r, rect.bottom() - r, 0.0, std::f32::consts::FRAC_PI_2),
        arc_points(rect.left() + r, rect.bottom() - r, std::f32::consts::FRAC_PI_2, std::f32::consts::PI),
    ] {
        for pair in pts.windows(2) {
            painter.line_segment([pair[0], pair[1]], stroke);
        }
    }
}

fn draw_quick_link_edit(ctx: &egui::Context, browser: &mut Browser) {
    let Some((index, mut name, mut url)) = browser.quick_link_edit.clone() else {
        return;
    };
    let mut save = false;
    let mut cancel = false;
    let mut error = String::new();
    let modal = egui::Modal::new(Id::unique("waterwolf-quick-link-edit"))
        .backdrop_color(Color32::from_black_alpha(150))
        .frame(
            egui::Frame::new()
                .fill(theme::glass_fill())
                .stroke(Stroke::new(1.0, theme::hairline()))
                .corner_radius(CornerRadius::same(16))
                .inner_margin(Margin::same(20))
                .shadow(egui::epaint::Shadow {
                    offset: [0, 12],
                    blur: 30,
                    spread: 0,
                    color: Color32::from_black_alpha(160),
                }),
        )
        .show(ctx, |ui| {
            ui.set_width(340.0);
            let title = if name.is_empty() { "Новая быстрая ссылка" } else { "Быстрая ссылка" };
            ui.label(
                egui::RichText::new(title)
                    .font(theme::font_semibold(16.0))
                    .color(theme::text()),
            );
            ui.add_space(12.0);
            ui.label(egui::RichText::new("Название").font(theme::font(11.5)).color(theme::text_muted()));
            ui.add_sized(
                vec2(ui.available_width(), 32.0),
                egui::TextEdit::singleline(&mut name)
                    .font(theme::font(13.0))
                    .text_color(theme::text())
                    .hint_text("Название")
                    .margin(Margin::symmetric(8, 5)),
            );
            ui.add_space(8.0);
            ui.label(egui::RichText::new("Адрес").font(theme::font(11.5)).color(theme::text_muted()));
            let url_resp = ui.add_sized(
                vec2(ui.available_width(), 32.0),
                egui::TextEdit::singleline(&mut url)
                    .font(theme::font(13.0))
                    .text_color(theme::text())
                    .hint_text("example.com")
                    .margin(Margin::symmetric(8, 5)),
            );
            if url_resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                save = true;
            }
            if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                cancel = true;
            }
            ui.add_space(14.0);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                if primary_button(ui, "Сохранить", 100.0) {
                    save = true;
                }
                if text_button(ui, "Отмена", 84.0) {
                    cancel = true;
                }
            });
        });
    if modal.backdrop_response.clicked() {
        cancel = true;
    }
    if save {
        if let Some(link) = crate::favicons::normalize_quick_link(&name, &url) {
            let mut links = browser.store.quick_links.clone();
            match index {
                Some(index) if index < links.len() => links[index] = link,
                _ => links.push(link),
            }
            browser.store.set_quick_links(links);
            browser.quick_link_edit = None;
        } else {
            error = "Введите корректный http(s)-адрес".to_owned();
            browser.quick_link_edit = Some((index, name, url));
        }
    } else if cancel {
        browser.quick_link_edit = None;
    }
    if !error.is_empty() {
        browser.notice = error;
        browser.notice_until = Some(std::time::Instant::now() + std::time::Duration::from_secs(3));
    }
}

fn draw_vertical_gradient(painter: &Painter, rect: Rect, top: Color32, bottom: Color32) {
    let mut mesh = egui::Mesh::default();
    mesh.colored_vertex(rect.left_top(), top);
    mesh.colored_vertex(rect.right_top(), top);
    mesh.colored_vertex(rect.left_bottom(), bottom);
    mesh.colored_vertex(rect.right_bottom(), bottom);
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(1, 3, 2);
    painter.add(egui::Shape::mesh(mesh));
}

// ── Menu & about ──────────────────────────────────────────────────────────

fn draw_downloads_popover(
    ctx: &egui::Context,
    browser: &mut Browser,
    actions: &mut Vec<Action>,
    width: f32,
    top: f32,
    header_h: f32,
) {
    if !browser.downloads_popover {
        return;
    }
    if browser.store.downloads.is_empty() {
        browser.downloads_popover = false;
        return;
    }
    let anchor = pos2(width - 8.0, top + header_h + 2.0);
    let downloads: Vec<_> = browser.store.downloads.iter().rev().take(5).cloned().collect();
    let active_count = browser
        .store
        .downloads
        .iter()
        .filter(|entry| entry.state == "active" || entry.state == "paused")
        .count();
    let area = egui::Area::new(Id::unique("waterwolf-downloads-popover"))
        .order(egui::Order::Foreground)
        .fixed_pos(anchor)
        .pivot(Align2::RIGHT_TOP)
        .show(ctx, |ui| {
            egui::Frame::new()
                .fill(theme::glass_fill())
                .stroke(Stroke::new(1.0, theme::hairline()))
                .corner_radius(CornerRadius::same(14))
                .inner_margin(Margin::same(12))
                .shadow(egui::epaint::Shadow {
                    offset: [0, 12],
                    blur: 28,
                    spread: 0,
                    color: Color32::from_black_alpha(150),
                })
                .show(ui, |ui| {
                    ui.set_width(336.0);
                    ui.spacing_mut().item_spacing.y = 4.0;
                    ui.label(
                        egui::RichText::new("Загрузки")
                            .font(theme::font_semibold(14.0))
                            .color(theme::text()),
                    );
                    ui.add_space(2.0);
                    for item in &downloads {
                        let name = if item.filename.trim().is_empty() {
                            item.url.clone()
                        } else {
                            item.filename.clone()
                        };
                        let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 46.0), Sense::click());
                        if resp.hovered() {
                            ui.painter().rect_filled(rect, CornerRadius::same(9), theme::hover_bg());
                        }
                        let title = ellipsized(ui.painter(), &name, theme::font_semibold(12.5), theme::text(), rect.width() - 40.0);
                        ui.painter().galley(pos2(rect.left() + 4.0, rect.top() + 4.0), title, theme::text());
                        let frac = if item.total > 0 {
                            (item.received as f32 / item.total as f32).clamp(0.0, 1.0)
                        } else {
                            0.0
                        };
                        let detail = match item.state.as_str() {
                            "active" => format!(
                                "{}% · {} из {}",
                                (frac * 100.0).round() as i32,
                                crate::timeutil::format_size(item.received),
                                crate::timeutil::format_size(item.total)
                            ),
                            "paused" => "Пауза".to_owned(),
                            "done" => crate::timeutil::format_size(if item.total > 0 { item.total } else { item.received }),
                            "failed" => if item.error.is_empty() { "Ошибка".to_owned() } else { item.error.clone() },
                            "cancelled" => "Отменено".to_owned(),
                            _ => String::new(),
                        };
                        let detail_color = if item.state == "failed" { theme::warning() } else { theme::text_muted() };
                        let detail_galley = ellipsized(ui.painter(), &detail, theme::font(11.0), detail_color, rect.width() - 40.0);
                        ui.painter().galley(pos2(rect.left() + 4.0, rect.top() + 23.0), detail_galley, detail_color);
                        if item.state == "active" {
                            let bar = Rect::from_min_size(pos2(rect.left() + 4.0, rect.bottom() - 5.0), vec2(rect.width() - 40.0, 2.0));
                            ui.painter().rect_filled(bar, CornerRadius::same(1), theme::overlay(28));
                            let fill = Rect::from_min_size(bar.min, vec2(bar.width() * frac.max(0.04), 2.0));
                            ui.painter().rect_filled(fill, CornerRadius::same(1), theme::accent());
                        }
                        let action_rect = Rect::from_center_size(pos2(rect.right() - 16.0, rect.center().y), vec2(24.0, 24.0));
                        let action_resp = ui.interact(action_rect, Id::unique(("waterwolf-dl-pop-action", item.id)), Sense::click());
                        if action_resp.hovered() {
                            ui.painter().rect_filled(action_rect, CornerRadius::same(7), theme::overlay(26));
                        }
                        let c = action_rect.center();
                        let icon_color = if action_resp.hovered() { theme::text() } else { theme::text_muted() };
                        if item.state == "active" || item.state == "paused" {
                            draw_close_x(ui.painter(), c, 7.0, icon_color, 1.6);
                            if action_resp.clicked() {
                                actions.push(Action::CancelDownload(item.id));
                            }
                        } else if item.state == "done" {
                            ui.painter().circle_stroke(c, 7.0, Stroke::new(1.4, icon_color));
                            ui.painter().line_segment([pos2(c.x - 3.0, c.y), pos2(c.x - 0.5, c.y + 2.5)], Stroke::new(1.4, icon_color));
                            ui.painter().line_segment([pos2(c.x - 0.5, c.y + 2.5), pos2(c.x + 3.5, c.y - 2.5)], Stroke::new(1.4, icon_color));
                            if action_resp.clicked() {
                                actions.push(Action::RevealDownload(item.id));
                            }
                        } else if action_resp.clicked() {
                            actions.push(Action::RetryDownload(item.id));
                        }
                        if resp.clicked() && item.state == "done" {
                            actions.push(Action::OpenDownload(item.id));
                            browser.downloads_popover = false;
                        }
                    }
                    ui.add_space(2.0);
                    ui.separator();
                    ui.horizontal(|ui| {
                        if text_button(ui, "Все загрузки", 116.0) {
                            browser.downloads_popover = false;
                            actions.push(Action::OpenDownloads);
                        }
                        let _ = active_count;
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if text_button(ui, "Очистить", 82.0) {
                                actions.push(Action::ClearFinishedDownloads);
                            }
                        });
                    });
                });
        });
    let pointer = ctx.input(|i| i.pointer.interact_pos());
    if ctx.input(|i| i.pointer.any_pressed()) {
        let inside = pointer.is_some_and(|pointer| area.response.rect.contains(pointer));
        let button_zone = Rect::from_min_max(
            pos2(width - 110.0, top),
            pos2(width, top + header_h),
        );
        if !inside && !pointer.is_some_and(|pointer| button_zone.contains(pointer)) {
            browser.downloads_popover = false;
        }
    }
}

fn draw_menu(
    ctx: &egui::Context,
    browser: &mut Browser,
    actions: &mut Vec<Action>,
    width: f32,
    top: f32,
    header_h: f32,
    window_height: f32,
) {
    if !browser.menu_open {
        browser.menu_submenu = None;
        return;
    }
    let anchor = pos2(width - 8.0, top + header_h + 2.0);
    let vertical_tabs = browser.settings.vertical_tabs;
    let bookmarks_bar = browser.settings.show_bookmarks_bar;
    let has_web = browser.active_tab().is_some_and(|tab| !tab.is_start_page());
    let translate_lang = browser.settings.translate_language.clone();
    let area = egui::Area::new(Id::unique("waterwolf-menu-popup"))
        .order(egui::Order::Foreground)
        .fixed_pos(anchor)
        .pivot(Align2::RIGHT_TOP)
        .show(ctx, |ui| {
            egui::Frame::new()
                .fill(theme::glass_fill())
                .stroke(Stroke::new(1.0, theme::hairline()))
                .corner_radius(CornerRadius::same(14))
                .inner_margin(Margin::symmetric(6, 6))
                .shadow(egui::epaint::Shadow {
                    offset: [0, 12],
                    blur: 28,
                    spread: 0,
                    color: Color32::from_black_alpha(150),
                })
                .show(ui, |ui| {
                    ui.set_width(304.0);
                    ui.spacing_mut().item_spacing.y = 1.0;
                    let _ = (window_height, top, header_h);
                    {
                            menu_item(ui, "Новая вкладка", Some("Ctrl+T"), actions, Action::NewTab);
                            menu_item(ui, "Новое окно", Some("Ctrl+N"), actions, Action::NewWindow);
                            menu_item(ui, "Новое приватное окно", Some("Ctrl+Shift+P"), actions, Action::NewPrivateWindow);
                            menu_separator(ui);
                            menu_item(ui, "История", Some("Ctrl+H"), actions, Action::OpenHistory);
                            menu_item(ui, "Закладки", Some("Ctrl+Shift+O"), actions, Action::OpenBookmarks);
                            menu_item(ui, "Загрузки", Some("Ctrl+J"), actions, Action::OpenDownloads);
                            menu_separator(ui);
                            menu_item(ui, "Найти на странице…", Some("Ctrl+F"), actions, Action::FindOpen);
                            menu_item(ui, "Крупнее", Some("Ctrl+="), actions, Action::ZoomIn);
                            menu_item(ui, "Мельче", Some("Ctrl+-"), actions, Action::ZoomOut);
                            menu_item(ui, "Перевести страницу", None, actions, Action::TranslatePage(translate_lang));
                            menu_item(ui, "Картинка в картинке", None, actions, Action::PictureInPicture);
                            menu_item(ui, "Снимок страницы", Some("Ctrl+Shift+S"), actions, Action::ScreenshotPage);
                            menu_item(ui, "Сохранить как PDF…", None, actions, Action::SavePdf);
                            menu_item(ui, "Напечатать…", Some("Ctrl+P"), actions, Action::PrintPage);
                            menu_separator(ui);
                            menu_item(
                                ui,
                                if vertical_tabs { "Горизонтальные вкладки" } else { "Вертикальные вкладки" },
                                None,
                                actions,
                                Action::ToggleVerticalTabs,
                            );
                            menu_item(
                                ui,
                                if bookmarks_bar { "Скрыть панель закладок" } else { "Показать панель закладок" },
                                None,
                                actions,
                                Action::ToggleBookmarksBar,
                            );
                            menu_item(ui, "Инструменты разработчика", Some("F12"), actions, Action::OpenDevTools);
                            menu_separator(ui);

                            let submenu = browser.menu_submenu.clone();
                            let is_open = |name: &str| submenu.as_deref() == Some(name);
                            if menu_submenu_header(ui, "Ещё инструменты", is_open("tools")) {
                                browser.menu_submenu = if is_open("tools") { None } else { Some("tools".to_owned()) };
                            }
                            if is_open("tools") {
                                menu_subitem(ui, "Просмотр кода страницы", Some("Ctrl+U"), actions, Action::ViewSource);
                                menu_subitem(ui, "Печать выделенного", None, actions, Action::PrintSelection);
                                menu_subitem(ui, "Сохранить страницу (HTML)", None, actions, Action::SavePageHtml);
                                menu_subitem(ui, "Сохранить страницу (MHTML)", None, actions, Action::SavePageMhtml);
                                menu_subitem(ui, "Открыть файл…", Some("Ctrl+O"), actions, Action::OpenFileDialog);
                                menu_subitem(ui, "Память", None, actions, Action::OpenMemoryPage);
                                menu_subitem(ui, "Поиск по вкладкам", Some("Ctrl+Shift+K"), actions, Action::OpenTabSearch);
                                menu_subitem(ui, "Недавно закрытые", None, actions, Action::OpenRecent);
                                menu_subitem(ui, "Восстановить закрытое окно", None, actions, Action::ReopenClosedWindow);
                                menu_subitem(ui, "Окно гостя", None, actions, Action::NewGuestWindow);
                                menu_subitem(ui, "Приложения", None, actions, Action::OpenAppsPage);
                            }
                            if menu_submenu_header(ui, "Профили", is_open("profiles")) {
                                browser.menu_submenu = if is_open("profiles") { None } else { Some("profiles".to_owned()) };
                            }
                            if is_open("profiles") {
                                menu_subitem(ui, "Профили и окна…", None, actions, Action::OpenProfileMenu);
                                menu_subitem(ui, "Новое окно", Some("Ctrl+N"), actions, Action::NewWindow);
                                menu_subitem(ui, "Новое приватное окно", Some("Ctrl+Shift+P"), actions, Action::NewPrivateWindow);
                            }
                            if menu_submenu_header(ui, "Данные сайтов", is_open("sitedata")) {
                                browser.menu_submenu = if is_open("sitedata") { None } else { Some("sitedata".to_owned()) };
                            }
                            if is_open("sitedata") {
                                menu_subitem(ui, "Разрешения сайтов", None, actions, Action::OpenPermissionsPage);
                                menu_subitem(ui, "Cookie", None, actions, Action::OpenCookiesPage);
                                menu_subitem(ui, "Настройки сайта", None, actions, Action::OpenSiteSettingsPage);
                                menu_subitem(ui, "Очистить данные…", Some("Ctrl+Shift+Del"), actions, Action::OpenClearData);
                            }
                            if menu_submenu_header(ui, "Пароли и passkeys", is_open("passwords")) {
                                browser.menu_submenu = if is_open("passwords") { None } else { Some("passwords".to_owned()) };
                            }
                            if is_open("passwords") {
                                menu_subitem(ui, "Пароли", None, actions, Action::OpenPasswords);
                                menu_subitem(ui, "Passkeys", None, actions, Action::OpenPasskeysPage);
                            }
                            if menu_submenu_header(ui, "Расширения и скрипты", is_open("extensions")) {
                                browser.menu_submenu = if is_open("extensions") { None } else { Some("extensions".to_owned()) };
                            }
                            if is_open("extensions") {
                                menu_subitem(ui, "Расширения", None, actions, Action::OpenExtensionsPage);
                                menu_subitem(ui, "Скрипты и стили", None, actions, Action::OpenUserscriptsPage);
                            }
                            menu_separator(ui);
                            menu_item(ui, "Настройки…", Some("Ctrl+,"), actions, Action::OpenSettings);
                            menu_item(ui, "О Waterwolf", None, actions, Action::OpenAbout);
                            menu_item(ui, "Выход", None, actions, Action::Quit);
                            let _ = has_web;
                    }
                });
        });

    browser.menu_rect = area.response.rect;
    if ctx.input(|i| i.pointer.any_pressed()) {
        let pointer = ctx.input(|i| i.pointer.interact_pos());
        let inside = pointer.is_some_and(|pointer| area.response.rect.contains(pointer));
        if !inside {
            actions.push(Action::CloseMenu);
        }
    }
}

fn menu_item(
    ui: &mut Ui,
    label: &str,
    shortcut: Option<&str>,
    actions: &mut Vec<Action>,
    action: Action,
) {
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 32.0), Sense::click());
    if resp.hovered() {
        ui.painter()
            .rect_filled(rect, CornerRadius::same(8), theme::hover_bg());
    }
    ui.painter().text(
        pos2(rect.left() + 10.0, rect.center().y),
        Align2::LEFT_CENTER,
        label,
        theme::font(13.0),
        theme::text(),
    );
    if let Some(shortcut) = shortcut {
        ui.painter().text(
            pos2(rect.right() - 10.0, rect.center().y),
            Align2::RIGHT_CENTER,
            shortcut,
            theme::font(11.0),
            theme::text_muted(),
        );
    }
    if resp.clicked() {
        actions.push(action);
        actions.push(Action::CloseMenu);
    }
}

fn menu_submenu_header(ui: &mut Ui, label: &str, open: bool) -> bool {
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 32.0), Sense::click());
    if resp.hovered() || open {
        ui.painter().rect_filled(
            rect,
            CornerRadius::same(8),
            if open { theme::overlay(30) } else { theme::hover_bg() },
        );
    }
    ui.painter().text(
        pos2(rect.left() + 10.0, rect.center().y),
        Align2::LEFT_CENTER,
        label,
        theme::font(13.0),
        theme::text(),
    );
    let c = pos2(rect.right() - 14.0, rect.center().y);
    let stroke = Stroke::new(1.4, theme::text_faint());
    if open {
        ui.painter()
            .line_segment([pos2(c.x - 4.0, c.y - 2.0), pos2(c.x, c.y + 2.0)], stroke);
        ui.painter()
            .line_segment([pos2(c.x, c.y + 2.0), pos2(c.x + 4.0, c.y - 2.0)], stroke);
    } else {
        ui.painter()
            .line_segment([pos2(c.x - 2.0, c.y - 4.0), pos2(c.x + 2.0, c.y)], stroke);
        ui.painter()
            .line_segment([pos2(c.x + 2.0, c.y), pos2(c.x - 2.0, c.y + 4.0)], stroke);
    }
    resp.clicked()
}

fn menu_subitem(
    ui: &mut Ui,
    label: &str,
    shortcut: Option<&str>,
    actions: &mut Vec<Action>,
    action: Action,
) {
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 32.0), Sense::click());
    if resp.hovered() {
        ui.painter()
            .rect_filled(rect, CornerRadius::same(8), theme::hover_bg());
    }
    ui.painter().text(
        pos2(rect.left() + 26.0, rect.center().y),
        Align2::LEFT_CENTER,
        label,
        theme::font(13.0),
        theme::text(),
    );
    if let Some(shortcut) = shortcut {
        ui.painter().text(
            pos2(rect.right() - 10.0, rect.center().y),
            Align2::RIGHT_CENTER,
            shortcut,
            theme::font(11.0),
            theme::text_muted(),
        );
    }
    if resp.clicked() {
        actions.push(action);
        actions.push(Action::CloseMenu);
    }
}

fn menu_separator(ui: &mut Ui) {
    ui.add_space(2.0);
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.0), Sense::hover());
    ui.painter().rect_filled(rect, 0.0, theme::border_subtle());
    ui.add_space(2.0);
}

fn draw_profile_menu(
    ctx: &egui::Context,
    browser: &mut Browser,
    actions: &mut Vec<Action>,
    width: f32,
    top: f32,
    header_h: f32,
) {
    if !browser.profile_menu_open {
        return;
    }
    let anchor = pos2(width - 8.0, top + header_h + 2.0);
    let active = crate::app::active_profile_name();
    let profiles = crate::profiles::list();
    let active_meta = crate::profiles::meta(&active);
    let area = egui::Area::new(Id::unique("waterwolf-profile-popup"))
        .order(egui::Order::Foreground)
        .fixed_pos(anchor)
        .pivot(Align2::RIGHT_TOP)
        .show(ctx, |ui| {
            egui::Frame::new()
                .fill(theme::glass_fill())
                .stroke(Stroke::new(1.0, theme::hairline()))
                .corner_radius(CornerRadius::same(14))
                .inner_margin(Margin::symmetric(12, 12))
                .shadow(egui::epaint::Shadow {
                    offset: [0, 12],
                    blur: 28,
                    spread: 0,
                    color: Color32::from_black_alpha(150),
                })
                .show(ui, |ui| {
                    ui.set_width(300.0);
                    ui.label(
                        egui::RichText::new(crate::profiles::display_name(&active))
                            .font(theme::font_semibold(14.0))
                            .color(theme::text()),
                    );
                    ui.label(
                        egui::RichText::new(format!("Профиль: {active}"))
                            .font(theme::font(11.0))
                            .color(theme::text_muted()),
                    );
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        internal_input(ui, &mut browser.profile_display_input, "Отображаемое имя", 160.0);
                        internal_input(ui, &mut browser.profile_color_input, "#4da3ff", 86.0);
                    });
                    ui.horizontal(|ui| {
                        if text_button(ui, "Сохранить профиль", 150.0) {
                            actions.push(Action::SaveProfileMeta {
                                name: active.clone(),
                                display_name: browser.profile_display_input.clone(),
                                color: browser.profile_color_input.clone(),
                                avatar: active_meta.avatar.clone(),
                            });
                        }
                        if text_button(ui, "Экспорт…", 86.0) {
                            actions.push(Action::ExportProfile(active.clone()));
                        }
                    });
                    ui.separator();
                    ui.label(
                        egui::RichText::new("Профили")
                            .font(theme::font_semibold(11.5))
                            .color(theme::text_muted()),
                    );
                    for name in &profiles {
                        ui.horizontal(|ui| {
                            let label = crate::profiles::display_name(name);
                            let marker = if *name == active { " · открыт" } else { "" };
                            ui.label(
                                egui::RichText::new(format!("{label}{marker}"))
                                    .font(theme::font(12.0))
                                    .color(theme::text()),
                            );
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                if *name != active {
                                    if text_button(ui, "Окно", 58.0) {
                                        actions.push(Action::OpenProfileWindow(name.clone()));
                                    }
                                    if text_button(ui, "Сменить", 68.0) {
                                        actions.push(Action::SwitchProfile(name.clone()));
                                    }
                                    if *name != "default" && *name != "guest" && text_button(ui, "Удалить", 66.0) {
                                        actions.push(Action::DeleteProfile(name.clone()));
                                    }
                                }
                            });
                        });
                    }
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        internal_input(ui, &mut browser.settings_profile_new_name, "Новый профиль", 150.0);
                        if text_button(ui, "Создать", 76.0) && !browser.settings_profile_new_name.trim().is_empty() {
                            actions.push(Action::CreateProfile(browser.settings_profile_new_name.clone()));
                        }
                    });
                    ui.horizontal(|ui| {
                        internal_input(ui, &mut browser.profile_import_name, "Имя для импорта", 150.0);
                        if text_button(ui, "Импорт…", 76.0) {
                            actions.push(Action::ImportProfile {
                                name: browser.profile_import_name.clone(),
                            });
                        }
                    });
                    ui.separator();
                    ui.horizontal(|ui| {
                        if text_button(ui, "Новое окно", 96.0) {
                            actions.push(Action::NewWindow);
                        }
                        if text_button(ui, "Приватное", 86.0) {
                            actions.push(Action::NewPrivateWindow);
                        }
                        if text_button(ui, "Гость", 60.0) {
                            actions.push(Action::NewGuestWindow);
                        }
                    });
                    ui.horizontal(|ui| {
                        if text_button(ui, "Приложения", 100.0) {
                            actions.push(Action::OpenAppsPage);
                        }
                        if text_button(ui, "Passkeys", 86.0) {
                            actions.push(Action::OpenPasskeysPage);
                        }
                        if text_button(ui, "Настройки", 90.0) {
                            actions.push(Action::OpenSettings);
                        }
                    });
                });
        });
    browser.menu_rect = area.response.rect;
    if ctx.input(|i| i.pointer.any_pressed()) {
        let pointer = ctx.input(|i| i.pointer.interact_pos());
        let inside = pointer.is_some_and(|pointer| area.response.rect.contains(pointer));
        if !inside && pointer.is_some_and(|pointer| pointer.y > top + header_h) {
            browser.profile_menu_open = false;
        }
    }
}

fn draw_tab_menu(
    ctx: &egui::Context,
    browser: &mut Browser,
    actions: &mut Vec<Action>,
    width: f32,
    height: f32,
) {
    let Some(state) = browser.tab_menu.clone() else {
        browser.tab_menu_submenu = None;
        return;
    };
    let tab_id = state.tab_id;
    let Some(index) = browser.tab_index(tab_id) else {
        browser.tab_menu = None;
        browser.tab_menu_submenu = None;
        return;
    };
    let tab_count = browser.tabs.len();
    let is_active = index == browser.active;
    let can_unload = !is_active && browser.tabs[index].webview.is_some();
    let pos = pos2(
        state.pos.x.clamp(4.0, (width - 240.0).max(4.0)),
        state.pos.y.clamp(4.0, (height - 220.0).max(4.0)),
    );
    let area = egui::Area::new(Id::unique("waterwolf-tab-menu"))
        .order(egui::Order::Foreground)
        .fixed_pos(pos)
        .show(ctx, |ui| {
            egui::Frame::new()
                .fill(theme::glass_fill())
                .stroke(Stroke::new(1.0, theme::hairline()))
                .corner_radius(CornerRadius::same(14))
                .inner_margin(Margin::symmetric(6, 6))
                .shadow(egui::epaint::Shadow {
                    offset: [0, 12],
                    blur: 28,
                    spread: 0,
                    color: Color32::from_black_alpha(150),
                })
                .show(ui, |ui| {
                    ui.set_width(224.0);
                    ui.spacing_mut().item_spacing.y = 2.0;
                    let pinned = browser.tabs[index].pinned;
                    let muted = browser.tabs[index].muted;
                    menu_item(ui, if pinned { "Открепить вкладку" } else { "Закрепить вкладку" }, None, actions, Action::TogglePinTab(tab_id));
                    menu_item(ui, if muted { "Включить звук" } else { "Выключить звук" }, None, actions, Action::ToggleMuteTab(tab_id));
                    menu_item(ui, "Переместить в новое окно", None, actions, Action::MoveTabToNewWindow(tab_id));
                    let current_window = crate::app::window_id();
                    let other_windows: Vec<_> = crate::windows::list()
                        .into_iter()
                        .filter(|window| window.id != current_window)
                        .collect();
                    let tab_submenu = browser.tab_menu_submenu.clone();
                    if !other_windows.is_empty() {
                        if menu_submenu_header(ui, "Переместить в другое окно", tab_submenu.as_deref() == Some("windows")) {
                            browser.tab_menu_submenu = if tab_submenu.as_deref() == Some("windows") {
                                None
                            } else {
                                Some("windows".to_owned())
                            };
                        }
                        if tab_submenu.as_deref() == Some("windows") {
                            for window in other_windows {
                                let label = if window.title.trim().is_empty() {
                                    format!("В окно {}", window.id)
                                } else {
                                    format!("В окно: {}", window.title)
                                };
                                menu_subitem(ui, &label, None, actions, Action::MoveTabToWindow { id: tab_id, window_id: window.id.clone() });
                            }
                        }
                    }
                    let groups = browser.settings.tab_groups.clone();
                    let tab_group = browser.tabs[index].group.clone();
                    if !groups.is_empty() || !tab_group.is_empty() {
                        if menu_submenu_header(ui, "Группа вкладок", tab_submenu.as_deref() == Some("groups")) {
                            browser.tab_menu_submenu = if tab_submenu.as_deref() == Some("groups") {
                                None
                            } else {
                                Some("groups".to_owned())
                            };
                        }
                        if tab_submenu.as_deref() == Some("groups") {
                            if !tab_group.is_empty() {
                                menu_subitem(ui, "Убрать из группы", None, actions, Action::SetTabGroup { id: tab_id, group: String::new() });
                            }
                            for group in &groups {
                                menu_subitem(
                                    ui,
                                    &format!("В группу «{}»", group.name),
                                    None,
                                    actions,
                                    Action::SetTabGroup { id: tab_id, group: group.name.clone() },
                                );
                            }
                            if let Some(group) = groups.iter().find(|group| group.name == tab_group) {
                                menu_subitem(
                                    ui,
                                    if group.collapsed { "Развернуть группу" } else { "Свернуть группу" },
                                    None,
                                    actions,
                                    Action::SetTabGroupCollapsed { name: group.name.clone(), collapsed: !group.collapsed },
                                );
                            }
                        }
                    }
                    menu_separator(ui);
                    menu_item(ui, "Дублировать вкладку", None, actions, Action::DuplicateTab(tab_id));
                    if can_unload {
                        menu_item(ui, "Выгрузить из памяти", None, actions, Action::UnloadTab(tab_id));
                    }
                    menu_separator(ui);
                    menu_item(ui, "Закрыть вкладку", Some("Ctrl+W"), actions, Action::CloseTab(tab_id));
                    if tab_count > 1 {
                        menu_item(ui, "Закрыть другие вкладки", None, actions, Action::CloseOtherTabs(tab_id));
                    }
                    if index + 1 < tab_count {
                        menu_item(ui, "Закрыть вкладки справа", None, actions, Action::CloseTabsRight(tab_id));
                    }
                });
        });
    browser.menu_rect = area.response.rect;
    if ctx.input(|i| i.pointer.any_pressed()) {
        let pointer = ctx.input(|i| i.pointer.interact_pos());
        let inside = pointer.is_some_and(|pointer| area.response.rect.contains(pointer));
        if !inside {
            browser.tab_menu = None;
            browser.tab_menu_submenu = None;
        }
    }
}

fn draw_about(ctx: &egui::Context, browser: &Browser, actions: &mut Vec<Action>) {
    if !browser.about_open {
        return;
    }
    let mut open = true;
    egui::Window::new("О Waterwolf Sonnet")
        .open(&mut open)
        .collapsible(false)
        .resizable(false)
        .anchor(Align2::CENTER_CENTER, vec2(0.0, -24.0))
        .show(ctx, |ui| {
            ui.set_width(320.0);
            ui.vertical_centered(|ui| {
                if let Some(textures) = &browser.textures {
                    let (rect, _) = ui.allocate_exact_size(vec2(88.0, 88.0), Sense::hover());
                    ui.painter().image(
                        textures.logo_large.id(),
                        rect,
                        uv_full(),
                        Color32::WHITE,
                    );
                }
                ui.add_space(4.0);
                ui.label(
                    egui::RichText::new("Waterwolf Sonnet")
                        .font(theme::font_display(22.0))
                        .color(theme::text()),
                );
                ui.label(
                    egui::RichText::new(format!("Waterwolf Sonnet {} · личный браузер", crate::VERSION))
                        .size(12.5)
                        .color(theme::text_muted()),
                );
                ui.add_space(8.0);
                ui.label(
                    egui::RichText::new(format!("Движок: {}", if cfg!(target_os = "macos") { "WKWebView (WebKit)" } else { "WebView2 (Chromium, Microsoft Edge)" }))
                        .size(12.0)
                        .color(theme::text_muted()),
                );
                ui.label(
                    egui::RichText::new("Оболочка: egui 0.38 · Rust")
                        .size(12.0)
                        .color(theme::text_muted()),
                );
                ui.add_space(8.0);
                ui.label(
                    egui::RichText::new(format!(
                        "Обновления: {}",
                        if browser.update_status.is_empty() {
                            "проверка ещё не выполнялась"
                        } else {
                            browser.update_status.as_str()
                        }
                    ))
                    .size(11.5)
                    .color(theme::text_muted()),
                );
                if let Some(info) = &browser.update_info {
                    ui.label(
                        egui::RichText::new(format!("Доступна версия {}", info.version))
                            .size(11.5)
                            .color(theme::accent()),
                    );
                }
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    if ui.button("Проверить обновления").clicked() {
                        actions.push(Action::CheckUpdates);
                    }
                    if ui.button("Закрыть").clicked() {
                        actions.push(Action::CloseAbout);
                    }
                });
            });
        });
    if !open {
        actions.push(Action::CloseAbout);
    }
}

pub struct QuickLinkDraft {
    key: u64,
    name: String,
    url: String,
}

pub struct BookmarkEditor {
    pub id: Option<String>,
    pub title: String,
    pub url: String,
    pub keyword: String,
    pub parent: String,
    pub is_folder: bool,
    pub error: String,
}

impl BookmarkEditor {
    pub fn new_bookmark(url: &str, title: &str, parent: &str) -> Self {
        Self {
            id: None,
            title: title.to_owned(),
            url: url.to_owned(),
            keyword: String::new(),
            parent: parent.to_owned(),
            is_folder: false,
            error: String::new(),
        }
    }

    pub fn new_folder(parent: &str) -> Self {
        Self {
            id: None,
            title: String::new(),
            url: String::new(),
            keyword: String::new(),
            parent: parent.to_owned(),
            is_folder: true,
            error: String::new(),
        }
    }

    pub fn edit(bookmark: &crate::store::Bookmark) -> Self {
        Self {
            id: Some(bookmark.id.clone()),
            title: bookmark.title.clone(),
            url: bookmark.url.clone(),
            keyword: bookmark.keyword.clone(),
            parent: bookmark.parent.clone(),
            is_folder: bookmark.folder,
            error: String::new(),
        }
    }
}

fn modal_frame() -> egui::Frame {
    egui::Frame::new()
        .fill(theme::glass_fill())
        .stroke(Stroke::new(1.0, theme::hairline()))
        .corner_radius(CornerRadius::same(16))
        .inner_margin(Margin::same(18))
        .shadow(egui::epaint::Shadow {
            offset: [0, 12],
            blur: 30,
            spread: 0,
            color: Color32::from_black_alpha(160),
        })
}

fn draw_bookmark_editor(
    ctx: &egui::Context,
    browser: &mut Browser,
    actions: &mut Vec<Action>,
) {
    let Some(editor) = browser.bookmark_edit.as_mut() else {
        return;
    };
    let mut save = false;
    let mut cancel = false;
    let folders: Vec<(String, String)> = {
        let mut list = vec![(String::new(), "Корень".to_owned())];
        fn collect(store: &crate::store::Store, parent: &str, depth: usize, list: &mut Vec<(String, String)>) {
            for item in store.bookmarks_in(parent) {
                if item.folder {
                    let pad = "  ".repeat(depth);
                    list.push((item.id.clone(), format!("{pad}{}", if item.title.is_empty() { "Папка" } else { &item.title })));
                    collect(store, &item.id, depth + 1, list);
                }
            }
        }
        collect(&browser.store, "", 0, &mut list);
        list
    };
    let modal = egui::Modal::new(Id::unique("waterwolf-bookmark-editor"))
        .backdrop_color(Color32::from_black_alpha(130))
        .frame(modal_frame())
        .show(ctx, |ui| {
            ui.set_width(460.0);
            let title = if editor.is_folder {
                if editor.id.is_some() { "Изменить папку" } else { "Новая папка" }
            } else if editor.id.is_some() {
                "Изменить закладку"
            } else {
                "Новая закладка"
            };
            ui.label(egui::RichText::new(title).font(theme::font_semibold(15.0)).color(theme::text()));
            ui.add_space(6.0);
            ui.label(egui::RichText::new("Название").font(theme::font(11.5)).color(theme::text_muted()));
            ui.add(
                egui::TextEdit::singleline(&mut editor.title)
                    .font(theme::font(12.5))
                    .text_color(theme::text())
                    .desired_width(f32::INFINITY),
            );
            if !editor.is_folder {
                ui.label(egui::RichText::new("Адрес").font(theme::font(11.5)).color(theme::text_muted()));
                ui.add(
                    egui::TextEdit::singleline(&mut editor.url)
                        .font(theme::font(12.5))
                        .text_color(theme::text())
                        .hint_text("https://example.com")
                        .desired_width(f32::INFINITY),
                );
                ui.label(egui::RichText::new("Ключевое слово для омнибокса (необязательно)").font(theme::font(11.5)).color(theme::text_muted()));
                ui.add(
                    egui::TextEdit::singleline(&mut editor.keyword)
                        .font(theme::font(12.5))
                        .text_color(theme::text())
                        .hint_text("например wiki")
                        .desired_width(f32::INFINITY),
                );
            }
            ui.label(egui::RichText::new("Папка").font(theme::font(11.5)).color(theme::text_muted()));
            let current_label = folders
                .iter()
                .find(|(id, _)| *id == editor.parent)
                .map(|(_, label)| label.trim().to_owned())
                .unwrap_or_else(|| "Корень".to_owned());
            egui::ComboBox::from_id_salt("waterwolf-bookmark-parent")
                .selected_text(current_label)
                .width(260.0)
                .show_ui(ui, |ui| {
                    for (id, label) in &folders {
                        if editor.id.as_deref() == Some(id.as_str()) {
                            continue;
                        }
                        ui.selectable_value(&mut editor.parent, id.clone(), label.trim());
                    }
                });
            if !editor.error.is_empty() {
                ui.label(egui::RichText::new(&editor.error).font(theme::font(11.5)).color(theme::danger()));
            }
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if primary_button(ui, "Сохранить", 110.0) {
                    save = true;
                }
                if text_button(ui, "Отмена", 90.0) {
                    cancel = true;
                }
            });
        });
    let _ = modal;
    if save {
        let mut error = String::new();
        if editor.is_folder {
            if editor.title.trim().is_empty() {
                error = "Введите название папки".to_owned();
            }
        } else if editor.url.trim().is_empty() {
            error = "Введите адрес закладки".to_owned();
        }
        if !error.is_empty() {
            editor.error = error;
            return;
        }
        if editor.is_folder {
            if let Some(id) = editor.id.clone() {
                let title = editor.title.clone();
                let parent = editor.parent.clone();
                actions.push(Action::UpdateBookmark { id, title, url: String::new(), keyword: String::new(), parent });
            } else {
                actions.push(Action::AddBookmarkFolder { name: editor.title.clone(), parent: editor.parent.clone() });
                browser.bookmark_edit = None;
            }
        } else {
            let mut url = editor.url.trim().to_owned();
            if !url.contains("://") && !url.starts_with("waterwolf:") && !url.starts_with("file:") {
                url = format!("https://{url}");
            }
            if let Some(id) = editor.id.clone() {
                actions.push(Action::UpdateBookmark {
                    id,
                    title: editor.title.clone(),
                    url,
                    keyword: editor.keyword.clone(),
                    parent: editor.parent.clone(),
                });
            } else {
                actions.push(Action::AddBookmark {
                    url,
                    title: editor.title.clone(),
                    parent: editor.parent.clone(),
                });
            }
        }
    } else if cancel {
        browser.bookmark_edit = None;
    }
}

fn draw_tab_search(ctx: &egui::Context, browser: &mut Browser, actions: &mut Vec<Action>) {
    if !browser.tab_search_open {
        return;
    }
    let query = browser.tab_search_query.trim().to_lowercase();
    let tabs: Vec<(u64, String, String, bool, String)> = browser
        .tabs
        .iter()
        .map(|tab| {
            (
                tab.id,
                tab.display_title(),
                tab.url.as_ref().map(|url| url.to_string()).unwrap_or_default(),
                tab.audio_playing,
                tab.group.clone(),
            )
        })
        .filter(|(_, title, url, _, _)| {
            query.is_empty() || title.to_lowercase().contains(&query) || url.to_lowercase().contains(&query)
        })
        .collect();
    let mut chosen: Option<u64> = None;
    let mut close = false;
    egui::Area::new(Id::unique("waterwolf-tab-search"))
        .order(egui::Order::Foreground)
        .anchor(Align2::CENTER_TOP, vec2(0.0, 56.0))
        .show(ctx, |ui| {
            egui::Frame::new()
                .fill(theme::panel_bg())
                .stroke(Stroke::new(1.0, theme::border_subtle()))
                .corner_radius(CornerRadius::same(4))
                .inner_margin(Margin::same(12))
                .show(ui, |ui| {
                    ui.set_width(520.0);
                    ui.label(egui::RichText::new("Поиск по вкладкам").font(theme::font_semibold(13.5)).color(theme::text()));
                    let resp = ui.add(
                        egui::TextEdit::singleline(&mut browser.tab_search_query)
                            .id(Id::unique("waterwolf-tab-search-input"))
                            .font(theme::font(13.0))
                            .text_color(theme::text())
                            .hint_text("Название или адрес вкладки")
                            .desired_width(f32::INFINITY),
                    );
                    if resp.has_focus() {
                        if ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                            if let Some((id, ..)) = tabs.first() {
                                chosen = Some(*id);
                            }
                        }
                        if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                            close = true;
                        }
                    }
                    ui.add_space(6.0);
                    egui::ScrollArea::vertical().max_height(320.0).show(ui, |ui| {
                        for (id, title, url, audio, group) in &tabs {
                            let label = format!(
                                "{}{}{}",
                                if *audio { "♪ " } else { "" },
                                title,
                                if group.is_empty() { String::new() } else { format!("  [{group}]") }
                            );
                            let button = ui.add_sized(
                                [ui.available_width(), 30.0],
                                egui::Button::new(egui::RichText::new(&label).font(theme::font(12.5)).color(theme::text()))
                                    .fill(Color32::TRANSPARENT)
                                    .stroke(Stroke::new(1.0, theme::border_subtle())),
                            );
                            if button.clicked() {
                                chosen = Some(*id);
                            }
                            ui.label(egui::RichText::new(url).font(theme::font(10.5)).color(theme::text_faint()));
                        }
                        if tabs.is_empty() {
                            ui.label(egui::RichText::new("Ничего не найдено").font(theme::font(12.0)).color(theme::text_muted()));
                        }
                    });
                    ui.add_space(4.0);
                    if text_button(ui, "Закрыть", 90.0) {
                        close = true;
                    }
                });
        });
    if let Some(id) = chosen {
        actions.push(Action::ActivateTab(id));
        actions.push(Action::CloseTabSearch);
    } else if close {
        actions.push(Action::CloseTabSearch);
    }
}

fn draw_permission_prompt(ctx: &egui::Context, browser: &mut Browser, actions: &mut Vec<Action>) {
    let Some(pending) = browser.pending_permission.clone() else {
        return;
    };
    let kind = crate::permissions::kind_label(&pending.kind);
    egui::Window::new("Запрос разрешения")
        .collapsible(false)
        .resizable(false)
        .anchor(Align2::CENTER_CENTER, vec2(0.0, 0.0))
        .show(ctx, |ui| {
            ui.set_width(380.0);
            ui.label(
                egui::RichText::new(format!("Сайт {} запрашивает доступ: {}", pending.host, kind))
                    .font(theme::font(12.5))
                    .color(theme::text()),
            );
            ui.add_space(8.0);
            ui.horizontal_wrapped(|ui| {
                if primary_button(ui, "Разрешить", 100.0) {
                    actions.push(Action::RespondPermission { request_id: pending.request_id, allow: true, remember: false });
                }
                if text_button(ui, "Разрешать всегда", 145.0) {
                    actions.push(Action::RespondPermission { request_id: pending.request_id, allow: true, remember: true });
                }
                if text_button(ui, "Запретить", 100.0) {
                    actions.push(Action::RespondPermission { request_id: pending.request_id, allow: false, remember: false });
                }
                if text_button(ui, "Запрещать всегда", 145.0) {
                    actions.push(Action::RespondPermission { request_id: pending.request_id, allow: false, remember: true });
                }
            });
        });
}

fn draw_clear_data_dialog(ctx: &egui::Context, browser: &mut Browser, actions: &mut Vec<Action>) {
    if !browser.clear_data_open {
        return;
    }
    let mut apply = false;
    let mut cancel = false;
    let modal = egui::Modal::new(Id::unique("waterwolf-clear-data"))
        .backdrop_color(Color32::from_black_alpha(130))
        .frame(modal_frame())
        .show(ctx, |ui| {
            ui.set_width(440.0);
            ui.label(egui::RichText::new("Очистить данные").font(theme::font_semibold(15.0)).color(theme::text()));
            ui.add_space(4.0);
            ui.label(egui::RichText::new("Что удалить").font(theme::font(12.0)).color(theme::text_muted()));
            if settings_toggle_row(ui, "История", "Посещённые страницы", browser.clear_data.history) {
                browser.clear_data.history = !browser.clear_data.history;
            }
            if settings_toggle_row(ui, "Cookie и данные сайтов", "Cookie, localStorage, IndexedDB, service workers", browser.clear_data.cookies) {
                browser.clear_data.cookies = !browser.clear_data.cookies;
            }
            if settings_toggle_row(ui, "Кэш", "Кэш страниц и файлов", browser.clear_data.cache) {
                browser.clear_data.cache = !browser.clear_data.cache;
            }
            if settings_toggle_row(ui, "Журнал загрузок", "Список скачанных файлов", browser.clear_data.downloads) {
                browser.clear_data.downloads = !browser.clear_data.downloads;
            }
            if settings_toggle_row(ui, "Пароли", "Сохранённые пароли Waterwolf", browser.clear_data.passwords) {
                browser.clear_data.passwords = !browser.clear_data.passwords;
            }
            if settings_toggle_row(ui, "Автозаполнение", "Сохранённые адреса и карты", browser.clear_data.autofill) {
                browser.clear_data.autofill = !browser.clear_data.autofill;
            }
            ui.add_space(4.0);
            ui.label(egui::RichText::new("За какой период").font(theme::font(12.0)).color(theme::text_muted()));
            for (secs, name) in [
                (3600u64, "За последний час"),
                (86_400, "За 24 часа"),
                (7 * 86_400, "За 7 дней"),
                (30 * 86_400, "За 30 дней"),
                (0, "За всё время"),
            ] {
                if settings_radio_row(ui, name, "", browser.clear_data.range_secs == secs) {
                    browser.clear_data.range_secs = secs;
                }
            }
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if primary_button(ui, "Очистить", 110.0) {
                    apply = true;
                }
                if text_button(ui, "Отмена", 90.0) {
                    cancel = true;
                }
            });
        });
    let _ = modal;
    if apply {
        actions.push(Action::ApplyClearData);
    } else if cancel {
        actions.push(Action::CloseClearData);
    }
}

fn draw_confirm_close_tab(ctx: &egui::Context, browser: &mut Browser, actions: &mut Vec<Action>) {
    let Some(id) = browser.confirm_close_tab else {
        return;
    };
    let title = browser
        .tabs
        .iter()
        .find(|tab| tab.id == id)
        .map(|tab| tab.display_title())
        .unwrap_or_default();
    let mut confirm = false;
    let mut cancel = false;
    egui::Window::new("Закрыть вкладку?")
        .collapsible(false)
        .resizable(false)
        .anchor(Align2::CENTER_CENTER, vec2(0.0, 0.0))
        .show(ctx, |ui| {
            ui.set_width(360.0);
            ui.label(
                egui::RichText::new(format!("На вкладке «{title}» есть несохранённые данные. Закрыть её?"))
                    .font(theme::font(12.5))
                    .color(theme::text()),
            );
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if primary_button(ui, "Закрыть", 110.0) {
                    confirm = true;
                }
                if text_button(ui, "Отмена", 90.0) {
                    cancel = true;
                }
            });
        });
    if confirm {
        actions.push(Action::ConfirmCloseTab(id));
    } else if cancel {
        actions.push(Action::CancelCloseTab);
    }
}

fn draw_safe_browsing_warning(ctx: &egui::Context, browser: &mut Browser, actions: &mut Vec<Action>) {
    let Some((url, reason)) = browser.safe_browsing_warning.clone() else {
        return;
    };
    let mut proceed = false;
    let mut back = false;
    egui::Window::new("Предупреждение безопасности")
        .collapsible(false)
        .resizable(false)
        .anchor(Align2::CENTER_CENTER, vec2(0.0, 0.0))
        .show(ctx, |ui| {
            ui.set_width(420.0);
            ui.label(egui::RichText::new(format!("Сайт может быть опасен: {url}")).font(theme::font_semibold(13.0)).color(theme::danger()));
            ui.label(egui::RichText::new(&reason).font(theme::font(12.0)).color(theme::text()));
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if primary_button(ui, "Назад", 100.0) {
                    back = true;
                }
                if text_button(ui, "Всё равно открыть", 160.0) {
                    proceed = true;
                }
            });
        });
    if back {
        browser.safe_browsing_warning = None;
        actions.push(Action::Back);
    } else if proceed {
        browser.safe_browsing_warning = None;
        if let Some(host) = url::Url::parse(&url).ok().and_then(|parsed| parsed.host_str().map(|host| host.to_ascii_lowercase())) {
            browser.safe_browsing_allow.insert(host.clone());
            actions.push(Action::SetSiteException {
                host,
                flag: "safe_browsing".to_owned(),
                disabled: true,
            });
        }
        actions.push(Action::Navigate(url));
    }
}

pub struct QuickLinksEditor {
    drafts: Vec<QuickLinkDraft>,
    next_key: u64,
    focus: Option<u64>,
    error: String,
}

impl QuickLinksEditor {
    pub fn new(links: &[QuickLink]) -> Self {
        let mut next_key = 1u64;
        let mut drafts = Vec::with_capacity(links.len());
        for link in links {
            let key = next_key;
            next_key += 1;
            drafts.push(QuickLinkDraft {
                key,
                name: link.name.clone(),
                url: link.url.clone(),
            });
        }
        Self {
            drafts,
            next_key,
            focus: None,
            error: String::new(),
        }
    }
}

fn primary_button(ui: &mut Ui, label: &str, width: f32) -> bool {
    let (rect, resp) = ui.allocate_exact_size(vec2(width, 32.0), Sense::click());
    let fill = if resp.hovered() {
        theme::accent()
    } else {
        theme::accent_deep()
    };
    ui.painter()
        .rect_filled(rect, CornerRadius::same(9), fill);
    ui.painter().text(
        rect.center(),
        Align2::CENTER_CENTER,
        label,
        theme::font_semibold(12.5),
        Color32::WHITE,
    );
    resp.clicked()
}

fn draw_quick_links_editor(
    ctx: &egui::Context,
    browser: &mut Browser,
    actions: &mut Vec<Action>,
) {
    let Some(editor) = browser.quick_links_editor.as_mut() else {
        return;
    };
    let mut save_requested = false;
    let mut cancel_requested = false;
    let mut save_links: Option<Vec<QuickLink>> = None;
    let modal_response = egui::Modal::new(Id::unique("waterwolf-quick-links-editor"))
        .backdrop_color(Color32::from_black_alpha(150))
        .frame(
            egui::Frame::new()
                .fill(theme::glass_fill())
                .stroke(Stroke::new(1.0, theme::hairline()))
                .corner_radius(CornerRadius::same(16))
                .inner_margin(Margin::same(18))
                .shadow(egui::epaint::Shadow {
                    offset: [0, 12],
                    blur: 30,
                    spread: 0,
                    color: Color32::from_black_alpha(160),
                }),
        )
        .show(ctx, |ui| {
            ui.set_width(560.0);
            ui.label(
                egui::RichText::new("Быстрые ссылки")
                    .font(theme::font_semibold(16.0))
                    .color(theme::text()),
            );
            ui.add_space(2.0);
            ui.label(
                egui::RichText::new(
                    "Плитки на стартовой странице. Адрес можно вставить без https:// — схема добавится сама; пустое название заменится доменом.",
                )
                .font(theme::font(11.0))
                .color(theme::text_muted()),
            );
            ui.add_space(10.0);
            let mut delete_index: Option<usize> = None;
            let mut clear_error = false;
            let mut enter_in_field = false;
            let focus_key = editor.focus.take();
            egui::ScrollArea::vertical()
                .id_salt("waterwolf-quick-links-scroll")
                .max_height(300.0)
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 6.0;
                    if editor.drafts.is_empty() {
                        ui.add_space(6.0);
                        ui.label(
                            egui::RichText::new(
                                "Пока нет быстрых ссылок. Нажмите «Добавить ссылку» ниже.",
                            )
                            .font(theme::font(12.0))
                            .color(theme::text_muted()),
                        );
                        ui.add_space(6.0);
                    }
                    let row_w = ui.available_width();
                    let name_w = 150.0;
                    let delete_w = 28.0;
                    let gap = 8.0;
                    let url_w = (row_w - 22.0 - name_w - delete_w - gap * 3.0).max(120.0);
                    for (index, draft) in editor.drafts.iter_mut().enumerate() {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = gap;
                            let host = crate::favicons::host_of(&draft.url).unwrap_or_default();
                            let color = crate::favicons::color_for_url(&draft.url);
                            let letter = draft
                                .name
                                .trim()
                                .chars()
                                .next()
                                .or_else(|| host.chars().next())
                                .unwrap_or('?')
                                .to_uppercase()
                                .next()
                                .unwrap_or('?')
                                .to_string();
                            let (chip_rect, _) =
                                ui.allocate_exact_size(vec2(22.0, 28.0), Sense::hover());
                            let circle = chip_rect.center();
                            ui.painter().circle_filled(
                                circle,
                                11.0,
                                Color32::from_rgb(color[0], color[1], color[2]),
                            );
                            ui.painter().text(
                                circle,
                                Align2::CENTER_CENTER,
                                letter,
                                theme::font_semibold(10.5),
                                Color32::WHITE,
                            );
                            let name_id = Id::unique(("waterwolf-quick-name", draft.key));
                            let name_resp = ui.add_sized(
                                vec2(name_w, 28.0),
                                egui::TextEdit::singleline(&mut draft.name)
                                    .id(name_id)
                                    .font(theme::font(12.5))
                                    .text_color(theme::text())
                                    .hint_text("Название")
                                    .margin(Margin::symmetric(8, 4)),
                            );
                            let url_id = Id::unique(("waterwolf-quick-url", draft.key));
                            let url_resp = ui.add_sized(
                                vec2(url_w, 28.0),
                                egui::TextEdit::singleline(&mut draft.url)
                                    .id(url_id)
                                    .font(theme::font(12.5))
                                    .text_color(theme::text())
                                    .hint_text("https://example.com")
                                    .margin(Margin::symmetric(8, 4)),
                            );
                            if focus_key == Some(draft.key) {
                                url_resp.request_focus();
                            }
                            if name_resp.changed() || url_resp.changed() {
                                clear_error = true;
                            }
                            if (name_resp.lost_focus() || url_resp.lost_focus())
                                && ui.input(|input| input.key_pressed(egui::Key::Enter))
                            {
                                enter_in_field = true;
                            }
                            let (del_rect, del_resp) =
                                ui.allocate_exact_size(vec2(delete_w, 28.0), Sense::click());
                            let del_resp = del_resp.on_hover_text("Удалить ссылку");
                            if del_resp.hovered() {
                                ui.painter().rect_filled(
                                    del_rect,
                                    CornerRadius::same(7),
                                    Color32::from_rgba_unmultiplied(0xe5, 0x48, 0x4d, 40),
                                );
                            }
                            let center = del_rect.center();
                            let icon_color = if del_resp.hovered() {
                                theme::danger()
                            } else {
                                theme::text_muted()
                            };
                            let stroke = Stroke::new(1.6, icon_color);
                            ui.painter().line_segment(
                                [
                                    pos2(center.x - 4.5, center.y - 4.5),
                                    pos2(center.x + 4.5, center.y + 4.5),
                                ],
                                stroke,
                            );
                            ui.painter().line_segment(
                                [
                                    pos2(center.x + 4.5, center.y - 4.5),
                                    pos2(center.x - 4.5, center.y + 4.5),
                                ],
                                stroke,
                            );
                            if del_resp.clicked() {
                                delete_index = Some(index);
                            }
                        });
                    }
                });
            if let Some(index) = delete_index {
                if index < editor.drafts.len() {
                    editor.drafts.remove(index);
                }
                clear_error = true;
            }
            if clear_error {
                editor.error.clear();
            }
            ui.add_space(8.0);
            if text_button(ui, "+ Добавить ссылку", 172.0) {
                let key = editor.next_key;
                editor.next_key += 1;
                editor.drafts.push(QuickLinkDraft {
                    key,
                    name: String::new(),
                    url: String::new(),
                });
                editor.focus = Some(key);
                editor.error.clear();
            }
            if !editor.error.is_empty() {
                ui.add_space(6.0);
                ui.label(
                    egui::RichText::new(&editor.error)
                        .font(theme::font(11.5))
                        .color(theme::danger()),
                );
            }
            ui.add_space(10.0);
            let (line_rect, _) =
                ui.allocate_exact_size(vec2(ui.available_width(), 1.0), Sense::hover());
            ui.painter().rect_filled(line_rect, 0.0, theme::border_subtle());
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    if primary_button(ui, "Сохранить", 108.0) {
                        save_requested = true;
                    }
                    if text_button(ui, "Отмена", 88.0) {
                        cancel_requested = true;
                    }
                });
            });
            if enter_in_field {
                save_requested = true;
            }
        });
    if modal_response.backdrop_response.clicked() {
        cancel_requested = true;
    }
    if save_requested {
        let mut links = Vec::new();
        let mut error = None;
        for (index, draft) in editor.drafts.iter().enumerate() {
            let name = draft.name.trim();
            let url = draft.url.trim();
            if name.is_empty() && url.is_empty() {
                continue;
            }
            if url.is_empty() {
                error = Some(format!("Укажите адрес для строки {}", index + 1));
                break;
            }
            match crate::favicons::normalize_quick_link(name, url) {
                Some(link) => links.push(link),
                None => {
                    error = Some(format!("Некорректный адрес: {url}"));
                    break;
                }
            }
        }
        if let Some(error) = error {
            editor.error = error;
        } else {
            save_links = Some(links);
        }
    }
    if let Some(links) = save_links {
        actions.push(Action::SaveQuickLinks(links));
    } else if cancel_requested {
        actions.push(Action::CloseQuickLinksEditor);
    }
}

// ── Icons ─────────────────────────────────────────────────────────────────

fn draw_icon_star_outline(painter: &Painter, c: Pos2, color: Color32) {
    draw_icon_star(painter, c, color, false);
}

fn draw_icon_profile(painter: &Painter, c: Pos2, color: Color32) {
    painter.circle_filled(pos2(c.x, c.y - 3.2), 3.1, color);
    painter.rect_filled(
        Rect::from_center_size(pos2(c.x, c.y + 4.3), vec2(11.5, 6.8)),
        CornerRadius::same(5),
        color,
    );
}

fn draw_icon_back(painter: &Painter, c: Pos2, color: Color32) {
    let stroke = Stroke::new(1.8, color);
    painter.line_segment([pos2(c.x - 6.0, c.y), pos2(c.x + 8.0, c.y)], stroke);
    painter.line_segment([pos2(c.x - 6.0, c.y), pos2(c.x - 0.5, c.y - 5.5)], stroke);
    painter.line_segment([pos2(c.x - 6.0, c.y), pos2(c.x - 0.5, c.y + 5.5)], stroke);
}

fn draw_icon_forward(painter: &Painter, c: Pos2, color: Color32) {
    let stroke = Stroke::new(1.8, color);
    painter.line_segment([pos2(c.x + 6.0, c.y), pos2(c.x - 8.0, c.y)], stroke);
    painter.line_segment([pos2(c.x + 6.0, c.y), pos2(c.x + 0.5, c.y - 5.5)], stroke);
    painter.line_segment([pos2(c.x + 6.0, c.y), pos2(c.x + 0.5, c.y + 5.5)], stroke);
}

fn draw_icon_reload(painter: &Painter, c: Pos2, color: Color32) {
    let radius = 6.8;
    let start = -std::f32::consts::FRAC_PI_2 + 0.7;
    let sweep = std::f32::consts::TAU - 1.4;
    let steps = 22;
    let points: Vec<Pos2> = (0..=steps)
        .map(|i| {
            let angle = start + sweep * (i as f32 / steps as f32);
            pos2(c.x + radius * angle.cos(), c.y + radius * angle.sin())
        })
        .collect();
    let stroke = Stroke::new(1.8, color);
    let tip = *points.last().unwrap();
    let before = points[points.len() - 3];
    let dir = (tip - before).normalized();
    let perp = vec2(-dir.y, dir.x);
    painter.line(points, stroke);
    painter.line_segment([tip, tip - dir * 5.5 + perp * 4.0], stroke);
    painter.line_segment([tip, tip - dir * 5.5 - perp * 4.0], stroke);
}

fn draw_icon_stop(painter: &Painter, c: Pos2, color: Color32) {
    let stroke = Stroke::new(1.8, color);
    let s = 5.5;
    painter.line_segment([pos2(c.x - s, c.y - s), pos2(c.x + s, c.y + s)], stroke);
    painter.line_segment([pos2(c.x - s, c.y + s), pos2(c.x + s, c.y - s)], stroke);
}

fn draw_icon_home(painter: &Painter, c: Pos2, color: Color32) {
    let stroke = Stroke::new(1.7, color);
    painter.line(
        vec![
            pos2(c.x - 8.0, c.y - 0.5),
            pos2(c.x, c.y - 7.5),
            pos2(c.x + 8.0, c.y - 0.5),
        ],
        stroke,
    );
    painter.line(
        vec![
            pos2(c.x - 5.5, c.y - 1.5),
            pos2(c.x - 5.5, c.y + 7.0),
            pos2(c.x + 5.5, c.y + 7.0),
            pos2(c.x + 5.5, c.y - 1.5),
        ],
        stroke,
    );
    painter.line_segment([pos2(c.x - 2.0, c.y + 7.0), pos2(c.x - 2.0, c.y + 2.0)], stroke);
    painter.line_segment([pos2(c.x + 2.0, c.y + 7.0), pos2(c.x + 2.0, c.y + 2.0)], stroke);
    painter.line_segment([pos2(c.x - 2.0, c.y + 2.0), pos2(c.x + 2.0, c.y + 2.0)], stroke);
}

fn draw_icon_search(painter: &Painter, c: Pos2, color: Color32) {
    let stroke = Stroke::new(1.7, color);
    painter.circle_stroke(pos2(c.x - 1.5, c.y - 1.5), 5.0, stroke);
    painter.line_segment([pos2(c.x + 2.2, c.y + 2.2), pos2(c.x + 6.0, c.y + 6.0)], stroke);
}

fn draw_icon_globe(painter: &Painter, c: Pos2, color: Color32) {
    let stroke = Stroke::new(1.4, color);
    let radius = 6.2;
    painter.circle_stroke(c, radius, stroke);
    painter.line_segment([pos2(c.x - radius, c.y), pos2(c.x + radius, c.y)], stroke);
    let ellipse: Vec<Pos2> = (0..=20)
        .map(|i| {
            let angle = std::f32::consts::TAU * (i as f32 / 20.0);
            pos2(c.x + radius * 0.45 * angle.sin(), c.y + radius * angle.cos())
        })
        .collect();
    painter.line(ellipse, stroke);
}

fn draw_icon_lock(painter: &Painter, c: Pos2, color: Color32) {
    let stroke = Stroke::new(1.5, color);
    let body = Rect::from_center_size(pos2(c.x, c.y + 2.5), vec2(10.0, 8.0));
    painter.rect_stroke(body, CornerRadius::same(2), stroke, StrokeKind::Inside);
    let shackle: Vec<Pos2> = (0..=12)
        .map(|i| {
            let angle = std::f32::consts::PI + std::f32::consts::PI * (i as f32 / 12.0);
            pos2(c.x + 3.5 * angle.cos(), c.y - 1.5 + 3.5 * angle.sin())
        })
        .collect();
    painter.line(shackle, stroke);
}

/// Compact horizontal slider used in the toolbar and on the settings page.
/// Returns `(Some(new_value), response)` while the user clicks or drags.
fn slider_control(
    ui: &mut Ui,
    rect: Rect,
    id: Id,
    value: f32,
) -> (Option<f32>, egui::Response) {
    let value = value.clamp(0.0, 1.0);
    let resp = ui.interact(rect.expand2(vec2(4.0, 6.0)), id, Sense::click_and_drag());
    let painter = ui.painter();
    let track = Rect::from_center_size(rect.center(), vec2(rect.width(), 4.0));
    painter.rect_filled(track, CornerRadius::same(2), theme::overlay(40));
    let fill_w = track.width() * value;
    if fill_w > 0.5 {
        let fill = Rect::from_min_size(track.min, vec2(fill_w, track.height()));
        painter.rect_filled(fill, CornerRadius::same(2), theme::accent());
    }
    let knob = pos2(track.left() + track.width() * value, track.center().y);
    if resp.hovered() || resp.dragged() {
        painter.circle_filled(knob, 7.0, theme::overlay(30));
    }
    painter.circle_filled(
        knob,
        5.0,
        if resp.hovered() || resp.dragged() {
            Color32::WHITE
        } else {
            theme::text()
        },
    );
    let mut changed = None;
    if resp.clicked() || resp.dragged() {
        if let Some(pointer) = resp.interact_pointer_pos() {
            let new_value = ((pointer.x - track.left()) / track.width().max(1.0)).clamp(0.0, 1.0);
            if (new_value - value).abs() > 0.0005 {
                changed = Some(new_value);
            }
        }
    }
    (changed, resp)
}

fn draw_icon_volume(painter: &Painter, c: Pos2, color: Color32, level: f32) {
    let stroke = Stroke::new(1.5, color);
    let body = Rect::from_min_max(pos2(c.x - 8.5, c.y - 2.5), pos2(c.x - 5.0, c.y + 2.5));
    painter.rect_filled(body, CornerRadius::same(1), color);
    let cone = vec![
        pos2(c.x - 5.0, c.y - 2.5),
        pos2(c.x - 1.5, c.y - 6.0),
        pos2(c.x - 1.5, c.y + 6.0),
        pos2(c.x - 5.0, c.y + 2.5),
    ];
    painter.add(egui::Shape::convex_polygon(cone, color, Stroke::NONE));
    if level <= 0.001 {
        painter.line_segment([pos2(c.x + 2.0, c.y - 3.0), pos2(c.x + 7.0, c.y + 3.0)], stroke);
        painter.line_segment([pos2(c.x + 2.0, c.y + 3.0), pos2(c.x + 7.0, c.y - 3.0)], stroke);
        return;
    }
    let waves = if level < 0.5 { 1 } else { 2 };
    let radii = [4.2_f32, 7.8_f32];
    for (i, radius) in radii.iter().enumerate() {
        if i >= waves {
            break;
        }
        let mut points = Vec::with_capacity(9);
        for step in 0..=8 {
            let t = -0.85 + 1.7 * (step as f32 / 8.0);
            points.push(pos2(c.x + 0.5 + radius * t.cos(), c.y + radius * t.sin()));
        }
        painter.add(egui::Shape::line(points, Stroke::new(1.4, color)));
    }
}

// ── Text selection helper ─────────────────────────────────────────────────

fn select_all(ctx: &egui::Context, id: Id, char_count: usize) {
    if let Some(mut state) = TextEditState::load(ctx, id) {
        state.cursor.set_char_range(Some(CCursorRange::two(
            CCursor::new(0),
            CCursor::new(char_count),
        )));
        state.store(ctx, id);
    }
}

// ── Popup frame shared by omnibox suggestions and the find bar ────────────

fn popup_frame() -> egui::Frame {
    egui::Frame::new()
        .fill(theme::glass_fill())
        .stroke(Stroke::new(1.0, theme::hairline()))
        .corner_radius(CornerRadius::same(14))
        .inner_margin(Margin::same(6))
        .shadow(egui::epaint::Shadow {
            offset: [0, 12],
            blur: 28,
            spread: 0,
            color: Color32::from_black_alpha(150),
        })
}


// ── Find in page bar ──────────────────────────────────────────────────────

fn findbar_button(ui: &mut Ui, label: &str, tooltip: &str) -> bool {
    let (rect, resp) = ui.allocate_exact_size(vec2(26.0, 26.0), Sense::click());
    let resp = resp.on_hover_text(tooltip);
    if resp.hovered() {
        ui.painter()
            .rect_filled(rect, CornerRadius::same(6), theme::overlay(22));
    }
    ui.painter().text(
        rect.center(),
        Align2::CENTER_CENTER,
        label,
        theme::font(13.0),
        if resp.hovered() {
            theme::text()
        } else {
            theme::text_muted()
        },
    );
    resp.clicked()
}

fn draw_findbar(
    ctx: &egui::Context,
    browser: &mut Browser,
    actions: &mut Vec<Action>,
    content_rect: Rect,
) {
    if !browser.find_open {
        return;
    }
    let anchor = pos2(content_rect.right() - 10.0, content_rect.top() + 10.0);
    let mut submitted: Option<i32> = None;
    egui::Area::new(Id::unique("waterwolf-findbar"))
        .order(egui::Order::Foreground)
        .fixed_pos(anchor)
        .pivot(Align2::RIGHT_TOP)
        .show(ctx, |ui| {
            egui::Frame::new()
                .fill(theme::glass_fill())
                .stroke(Stroke::new(1.0, theme::hairline()))
                .corner_radius(CornerRadius::same(18))
                .inner_margin(Margin::symmetric(12, 5))
                .shadow(egui::epaint::Shadow {
                    offset: [0, 10],
                    blur: 24,
                    spread: 0,
                    color: Color32::from_black_alpha(140),
                })
                .show(ui, |ui| {
                    let row_h = 26.0;
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        draw_icon_search(
                            ui.painter(),
                            pos2(ui.cursor().left() + 8.0, ui.cursor().top() + row_h / 2.0),
                            theme::text_muted(),
                        );
                        ui.add_space(16.0);
                        let edit = egui::TextEdit::singleline(&mut browser.find_query)
                            .id(find_input_id())
                            .frame(egui::Frame::NONE)
                            .margin(Margin::symmetric(0, 0))
                            .font(theme::font(13.0))
                            .align(Align2::LEFT_CENTER)
                            .text_color(theme::text())
                            .hint_text("Найти на странице")
                            .desired_width(180.0)
                            .min_size(vec2(180.0, row_h));
                        let response = ui.add(edit);
                        if browser.find_focus_requested {
                            response.request_focus();
                            browser.find_focus_requested = false;
                            select_all(ctx, find_input_id(), browser.find_query.chars().count());
                        }
                        if response.has_focus() {
                            browser.webview_focused = false;
                        }
                        if response.lost_focus() && ctx.input(|i| i.key_pressed(egui::Key::Enter)) {
                            let shift = ctx.input(|i| i.modifiers.shift);
                            submitted = Some(if shift { -1 } else { 1 });
                            response.request_focus();
                        }
                        let counter = if browser.find_query.is_empty() {
                            String::new()
                        } else if browser.find_counter.is_empty() || browser.find_counter == "0/0" {
                            "Нет совпадений".to_owned()
                        } else {
                            format!("Совпадений: {}", browser.find_counter)
                        };
                        if !counter.is_empty() {
                            let color = if counter == "Нет совпадений" { theme::warning() } else { theme::text_muted() };
                            ui.label(egui::RichText::new(counter).font(theme::font(11.0)).color(color));
                        }
                        if findbar_button(ui, "↑", "Предыдущее (Shift+Enter)") {
                            submitted = Some(-1);
                        }
                        if findbar_button(ui, "↓", "Следующее (Enter)") {
                            submitted = Some(1);
                        }
                        if findbar_button(ui, "×", "Закрыть (Esc)") {
                            actions.push(Action::FindClose);
                        }
                    });
                });
        });
    if let Some(dir) = submitted {
        actions.push(Action::Find {
            query: browser.find_query.clone(),
            dir,
        });
    } else if browser.find_query != browser.find_sent_query {
        actions.push(Action::Find {
            query: browser.find_query.clone(),
            dir: 0,
        });
    }
}

// ── Built-in pages (waterwolf://history, waterwolf://bookmarks) ───────────

fn text_button(ui: &mut Ui, label: &str, width: f32) -> bool {
    let (rect, resp) = ui.allocate_exact_size(vec2(width, 32.0), Sense::click());
    let hovered = resp.hovered();
    ui.painter().rect_filled(
        rect,
        CornerRadius::same(9),
        if hovered {
            theme::hover_bg()
        } else {
            theme::overlay(12)
        },
    );
    ui.painter().text(
        rect.center(),
        Align2::CENTER_CENTER,
        label,
        theme::font_semibold(12.5),
        theme::text(),
    );
    resp.clicked()
}

fn internal_page_shell(ui: &mut Ui, rect: Rect, title: &str, add: impl FnOnce(&mut Ui)) {
    ui.scope_builder(egui::UiBuilder::new().max_rect(rect), |ui| {
        ui.painter().rect_filled(rect, 0.0, theme::page_bg());
        let max_w = 860.0_f32.min(rect.width() - 40.0);
        let pad = ((rect.width() - max_w) / 2.0).max(20.0);
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.add_space(pad);
                    ui.vertical(|ui| {
                        ui.set_width(max_w);
                        ui.add_space(18.0);
                        ui.label(
                            egui::RichText::new(title)
                                .font(theme::font_semibold(20.0))
                                .color(theme::text()),
                        );
                        ui.add_space(8.0);
                        add(ui);
                        ui.add_space(24.0);
                    });
                });
            });
    });
}

fn internal_input(ui: &mut Ui, value: &mut String, hint: &str, width: f32) -> egui::Response {
    ui.add(
        egui::TextEdit::singleline(value)
            .font(theme::font(12.5))
            .text_color(theme::text())
            .hint_text(hint)
            .desired_width(width),
    )
}

fn internal_muted(ui: &mut Ui, text: &str) {
    ui.label(
        egui::RichText::new(text)
            .font(theme::font(11.5))
            .color(theme::text_muted()),
    );
}

fn internal_section(ui: &mut Ui, title: &str, add: impl FnOnce(&mut Ui)) {
    ui.add_space(6.0);
    ui.label(
        egui::RichText::new(title)
            .font(theme::font_semibold(13.5))
            .color(theme::text()),
    );
    ui.add_space(2.0);
    add(ui);
    ui.add_space(8.0);
}

fn permission_label(kind: &str) -> &str {
    match kind {
        "microphone" => "Микрофон",
        "camera" => "Камера",
        "geolocation" => "Геолокация",
        "notifications" => "Уведомления",
        "clipboard-read" => "Чтение буфера обмена",
        "clipboard-write" => "Запись в буфер обмена",
        "midi" => "MIDI-устройства",
        "pointerLock" => "Захват указателя",
        "fullscreen" => "Полноэкранный режим",
        "autoplay" => "Автовоспроизведение",
        "unknown" => "Другое",
        other => other,
    }
}

fn draw_recent_page(ui: &mut Ui, browser: &mut Browser, actions: &mut Vec<Action>, rect: Rect) {
    let windows = browser.closed_windows.clone();
    let last_tabs = browser.last_closed_window.clone();
    internal_page_shell(ui, rect, "Недавно закрытые", |ui| {
        internal_muted(
            ui,
            "Закрытые вкладки и окна. Можно открыть окно целиком или отдельные вкладки.",
        );
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            if text_button(ui, "Восстановить последнюю вкладку", 230.0) {
                actions.push(Action::RestoreClosedTab);
            }
            if text_button(ui, "Восстановить последнее окно", 210.0) {
                actions.push(Action::ReopenClosedWindow);
            }
        });
        ui.add_space(10.0);
        internal_section(ui, &format!("Закрытые окна ({})", windows.len()), |ui| {
            if windows.is_empty() {
                internal_muted(ui, "Закрытых окон пока нет.");
            }
            for (index, entry) in windows.iter().enumerate() {
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.set_width((ui.available_width() - 130.0).max(200.0));
                        let title = if entry.tabs.is_empty() {
                            "Окно без вкладок".to_owned()
                        } else {
                            format!(
                                "{} · вкладок: {}",
                                crate::timeutil::format_date(entry.closed_at),
                                entry.tabs.len()
                            )
                        };
                        ui.label(
                            egui::RichText::new(title)
                                .font(theme::font_semibold(12.5))
                                .color(theme::text()),
                        );
                        let preview = entry
                            .tabs
                            .iter()
                            .take(3)
                            .map(|(_, title)| title.as_str())
                            .collect::<Vec<_>>()
                            .join(" · ");
                        if !preview.is_empty() {
                            ui.label(
                                egui::RichText::new(preview)
                                    .font(theme::font(11.0))
                                    .color(theme::text_muted()),
                            );
                        }
                    });
                    if text_button(ui, "Открыть окно", 110.0) {
                        actions.push(Action::ReopenClosedWindowIndex(index));
                    }
                });
                ui.separator();
            }
        });
        internal_section(ui, "Вкладки последнего окна", |ui| {
            if last_tabs.is_empty() {
                internal_muted(ui, "Нет данных о последнем закрытом окне.");
                return;
            }
            for (url, title) in &last_tabs {
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.set_width((ui.available_width() - 110.0).max(200.0));
                        ui.label(
                            egui::RichText::new(title)
                                .font(theme::font(12.5))
                                .color(theme::text()),
                        );
                        ui.label(
                            egui::RichText::new(url)
                                .font(theme::font(11.0))
                                .color(theme::text_muted()),
                        );
                    });
                    if text_button(ui, "Открыть", 86.0) {
                        actions.push(Action::Navigate(url.clone()));
                    }
                });
                ui.separator();
            }
        });
    });
}

fn draw_permissions_page(ui: &mut Ui, browser: &mut Browser, actions: &mut Vec<Action>, rect: Rect) {
    let entries = browser.permissions.entries.clone();
    let mut zoom: Vec<(String, f32)> = browser
        .permissions
        .zoom
        .iter()
        .map(|(host, value)| (host.clone(), *value))
        .collect();
    zoom.sort_by(|a, b| a.0.cmp(&b.0));
    internal_page_shell(ui, rect, "Разрешения сайтов", |ui| {
        internal_muted(
            ui,
            "Сохранённые решения для запросов сайтов: микрофон, камера, геолокация, уведомления и другие. Запросы без сохранённого решения спрашиваются при каждом обращении.",
        );
        ui.add_space(8.0);
        if text_button(ui, "Очистить все разрешения", 210.0) && !entries.is_empty() {
            actions.push(Action::ClearSitePermissions);
        }
        ui.add_space(8.0);
        internal_section(ui, "Сохранённые разрешения", |ui| {
            if entries.is_empty() {
                internal_muted(ui, "Пока нет сохранённых разрешений.");
                return;
            }
            for entry in &entries {
                ui.horizontal(|ui| {
                    ui.label(
                        egui::RichText::new(&entry.host)
                            .font(theme::font(12.5))
                            .color(theme::text()),
                    );
                    ui.label(
                        egui::RichText::new(permission_label(&entry.kind))
                            .font(theme::font(11.5))
                            .color(theme::text_muted()),
                    );
                    ui.label(
                        egui::RichText::new(if entry.allow { "разрешено" } else { "заблокировано" })
                            .font(theme::font(11.5))
                            .color(if entry.allow { theme::accent() } else { theme::danger() }),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if text_button(ui, "Удалить", 78.0) {
                            actions.push(Action::RemoveSitePermission {
                                host: entry.host.clone(),
                                kind: entry.kind.clone(),
                            });
                        }
                        let toggle_label = if entry.allow { "Запретить" } else { "Разрешить" };
                        if text_button(ui, toggle_label, 86.0) {
                            actions.push(Action::SetSitePermission {
                                host: entry.host.clone(),
                                kind: entry.kind.clone(),
                                allow: !entry.allow,
                            });
                        }
                    });
                });
                ui.separator();
            }
        });
        internal_section(ui, "Масштаб сайтов", |ui| {
            if zoom.is_empty() {
                internal_muted(ui, "Масштаб для отдельных сайтов не менялся.");
                return;
            }
            for (host, value) in &zoom {
                ui.horizontal(|ui| {
                    ui.label(
                        egui::RichText::new(host)
                            .font(theme::font(12.5))
                            .color(theme::text()),
                    );
                    ui.label(
                        egui::RichText::new(format!("{}%", (value * 100.0).round() as i32))
                            .font(theme::font(11.5))
                            .color(theme::text_muted()),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if text_button(ui, "Сбросить", 84.0) {
                            actions.push(Action::SetSiteZoom { host: host.clone(), zoom: None });
                        }
                    });
                });
                ui.separator();
            }
        });
    });
}

fn draw_cookies_page(ui: &mut Ui, browser: &mut Browser, actions: &mut Vec<Action>, rect: Rect) {
    let cookies = browser.cookies_view.clone();
    let mut uri = browser.cookies_uri.clone();
    let status = browser.cookies_status.clone();
    internal_page_shell(ui, rect, "Cookie", |ui| {
        internal_muted(
            ui,
            "Просмотр, создание, редактирование, удаление и импорт/экспорт cookie профиля (включая разделённые cookie с partitionKey).",
        );
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            internal_input(ui, &mut uri, "example.com или https://example.com/", 300.0);
            if text_button(ui, "Показать", 80.0) && !uri.trim().is_empty() {
                actions.push(Action::FetchCookies(uri.clone()));
            }
            if text_button(ui, "Все cookie", 96.0) {
                actions.push(Action::FetchAllCookies);
            }
            if text_button(ui, "Экспорт…", 86.0) {
                actions.push(Action::ExportCookies);
            }
            if text_button(ui, "Импорт…", 86.0) {
                actions.push(Action::ImportCookies);
            }
            if text_button(ui, "Удалить все", 110.0) {
                actions.push(Action::DeleteAllCookies);
            }
        });
        browser.cookies_uri = uri.clone();
        if !status.is_empty() {
            ui.add_space(4.0);
            internal_muted(ui, &status);
        }
        ui.add_space(8.0);
        internal_section(
            ui,
            if browser.cookie_edit_key.is_some() {
                "Редактировать cookie"
            } else {
                "Добавить cookie"
            },
            |ui| {
                ui.horizontal(|ui| {
                    internal_input(ui, &mut browser.cookie_draft.name, "name", 130.0);
                    internal_input(ui, &mut browser.cookie_draft.value, "value", 220.0);
                    internal_input(ui, &mut browser.cookie_draft.domain, "example.com", 170.0);
                    internal_input(ui, &mut browser.cookie_draft.path, "/", 70.0);
                });
                ui.horizontal(|ui| {
                    internal_input(ui, &mut browser.cookie_draft.expires, "expires unix (0 = сессия)", 150.0);
                    internal_input(ui, &mut browser.cookie_draft.partition_key, "partitionKey (необяз.)", 190.0);
                    ui.checkbox(&mut browser.cookie_draft.secure, "Secure");
                    ui.checkbox(&mut browser.cookie_draft.http_only, "HttpOnly");
                    ui.checkbox(&mut browser.cookie_draft.session, "Сессионная");
                });
                ui.horizontal(|ui| {
                    if primary_button(ui, "Сохранить cookie", 150.0)
                        && !browser.cookie_draft.name.trim().is_empty()
                        && !browser.cookie_draft.domain.trim().is_empty()
                    {
                        let expires = browser.cookie_draft.expires.trim().parse::<f64>().unwrap_or(0.0);
                        let session = browser.cookie_draft.session || expires <= 0.0;
                        let cookie = crate::webview::CookieInfo {
                            name: browser.cookie_draft.name.trim().to_owned(),
                            value: browser.cookie_draft.value.clone(),
                            domain: browser.cookie_draft.domain.trim().to_owned(),
                            path: if browser.cookie_draft.path.trim().is_empty() {
                                "/".to_owned()
                            } else {
                                browser.cookie_draft.path.trim().to_owned()
                            },
                            secure: browser.cookie_draft.secure,
                            http_only: browser.cookie_draft.http_only,
                            session,
                            expires: if session { -1.0 } else { expires },
                            same_site: "Lax".to_owned(),
                            partition_key: browser.cookie_draft.partition_key.trim().to_owned(),
                        };
                        actions.push(Action::SaveCookie {
                            original: browser.cookie_edit_key.clone(),
                            cookie,
                        });
                    }
                    if browser.cookie_edit_key.is_some() && text_button(ui, "Отмена", 80.0) {
                        browser.cookie_edit_key = None;
                        browser.cookie_draft = crate::engine::CookieDraft::default();
                    }
                    if text_button(ui, "Очистить", 80.0) {
                        browser.cookie_edit_key = None;
                        browser.cookie_draft = crate::engine::CookieDraft::default();
                    }
                });
            },
        );
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            internal_input(ui, &mut browser.cookie_search, "Поиск по имени или домену", 260.0);
        });
        let needle = browser.cookie_search.trim().to_lowercase();
        let filtered: Vec<_> = cookies
            .iter()
            .filter(|cookie| {
                needle.is_empty()
                    || cookie.name.to_lowercase().contains(&needle)
                    || cookie.domain.to_lowercase().contains(&needle)
            })
            .collect();
        if filtered.is_empty() {
            internal_muted(ui, if cookies.is_empty() { "Cookie не загружены." } else { "Ничего не найдено." });
            return;
        }
        for cookie in filtered {
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.set_width((ui.available_width() - 180.0).max(200.0));
                    ui.label(
                        egui::RichText::new(format!("{} = {}", cookie.name, cookie.value))
                            .font(theme::font(12.0))
                            .color(theme::text()),
                    );
                    let mut flags = vec![cookie.domain.clone(), cookie.path.clone()];
                    if cookie.secure {
                        flags.push("Secure".to_owned());
                    }
                    if cookie.http_only {
                        flags.push("HttpOnly".to_owned());
                    }
                    if cookie.session {
                        flags.push("сессионная".to_owned());
                    } else if cookie.expires > 0.0 {
                        flags.push(format!("до {}", crate::timeutil::format_date(cookie.expires as u64)));
                    }
                    if !cookie.same_site.is_empty() {
                        flags.push(format!("SameSite {}", cookie.same_site));
                    }
                    if !cookie.partition_key.is_empty() {
                        flags.push(format!("partition {}", cookie.partition_key));
                    }
                    ui.label(
                        egui::RichText::new(flags.join(" · "))
                            .font(theme::font(11.0))
                            .color(theme::text_muted()),
                    );
                });
                if text_button(ui, "Изменить", 80.0) {
                    browser.cookie_edit_key = Some((
                        cookie.name.clone(),
                        cookie.domain.clone(),
                        cookie.path.clone(),
                        cookie.partition_key.clone(),
                    ));
                    browser.cookie_draft = crate::engine::CookieDraft {
                        name: cookie.name.clone(),
                        value: cookie.value.clone(),
                        domain: cookie.domain.clone(),
                        path: cookie.path.clone(),
                        secure: cookie.secure,
                        http_only: cookie.http_only,
                        session: cookie.session,
                        expires: if cookie.session { String::new() } else { format!("{:.0}", cookie.expires.max(0.0)) },
                        partition_key: cookie.partition_key.clone(),
                    };
                }
                if text_button(ui, "Удалить", 78.0) {
                    actions.push(Action::DeleteCookieCdp {
                        name: cookie.name.clone(),
                        domain: cookie.domain.clone(),
                        path: cookie.path.clone(),
                        partition_key: cookie.partition_key.clone(),
                    });
                }
            });
            ui.separator();
        }
    });
}

fn draw_site_page(ui: &mut Ui, browser: &mut Browser, actions: &mut Vec<Action>, rect: Rect) {
    let host = crate::permissions::normalize_host(&browser.site_host_input);
    let entries: Vec<crate::permissions::PermissionEntry> = if host.is_empty() {
        Vec::new()
    } else {
        browser
            .permissions
            .entries
            .iter()
            .filter(|entry| entry.host == host)
            .cloned()
            .collect()
    };
    let zoom = browser.permissions.zoom_for(&host);
    let history_count = if host.is_empty() {
        0
    } else {
        browser
            .store
            .history
            .iter()
            .filter(|entry| library_host(&entry.url).as_deref() == Some(host.as_str()))
            .count()
    };
    internal_page_shell(ui, rect, "Настройки сайта", |ui| {
        internal_muted(
            ui,
            "Введите домен сайта (например, example.com), чтобы управлять его разрешениями, масштабом, cookie и историей.",
        );
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            internal_input(ui, &mut browser.site_host_input, "example.com", 320.0);
            if text_button(ui, "Текущий сайт", 120.0) {
                if let Some(current) = browser
                    .active_tab()
                    .and_then(|tab| tab.url.as_ref())
                    .and_then(|url| url.host_str())
                {
                    browser.site_host_input = current.to_owned();
                }
            }
            if text_button(ui, "Показать cookie", 140.0) && !host.is_empty() {
                actions.push(Action::FetchCookies(host.clone()));
            }
        });
        if host.is_empty() {
            ui.add_space(8.0);
            internal_muted(ui, "Домен не указан.");
            return;
        }
        ui.add_space(10.0);
        ui.label(
            egui::RichText::new(&host)
                .font(theme::font_semibold(16.0))
                .color(theme::text()),
        );
        internal_muted(ui, &format!("Записей в истории: {history_count}"));
        ui.add_space(6.0);
        internal_section(ui, "Разрешения", |ui| {
            if entries.is_empty() {
                internal_muted(ui, "Для этого сайта нет сохранённых разрешений.");
                return;
            }
            for entry in &entries {
                ui.horizontal(|ui| {
                    ui.label(
                        egui::RichText::new(permission_label(&entry.kind))
                            .font(theme::font(12.5))
                            .color(theme::text()),
                    );
                    ui.label(
                        egui::RichText::new(if entry.allow { "разрешено" } else { "заблокировано" })
                            .font(theme::font(11.5))
                            .color(if entry.allow { theme::accent() } else { theme::danger() }),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if text_button(ui, "Удалить", 78.0) {
                            actions.push(Action::RemoveSitePermission {
                                host: entry.host.clone(),
                                kind: entry.kind.clone(),
                            });
                        }
                        if text_button(ui, if entry.allow { "Запретить" } else { "Разрешить" }, 86.0) {
                            actions.push(Action::SetSitePermission {
                                host: entry.host.clone(),
                                kind: entry.kind.clone(),
                                allow: !entry.allow,
                            });
                        }
                    });
                });
                ui.separator();
            }
        });
        internal_section(ui, "Масштаб", |ui| {
            ui.horizontal(|ui| {
                internal_muted(
                    ui,
                    &format!("Текущий: {}%", (zoom.unwrap_or(browser.settings.default_zoom) * 100.0).round() as i32),
                );
                for (label, value) in [("100%", Some(1.0)), ("110%", Some(1.1)), ("125%", Some(1.25)), ("150%", Some(1.5))] {
                    if text_button(ui, label, 70.0) {
                        actions.push(Action::SetSiteZoom { host: host.clone(), zoom: value });
                    }
                }
                if text_button(ui, "Сброс", 70.0) {
                    actions.push(Action::SetSiteZoom { host: host.clone(), zoom: None });
                }
            });
        });
        internal_section(ui, "Исключения для сайта", |ui| {
            internal_muted(
                ui,
                "Отключить отдельные защиты для этого домена. Исключения действуют на HTTPS-перенаправление, защиту отпечатков, скрытие cookie-баннеров, блокировку автозапуска, косметический адблок и безопасный просмотр.",
            );
            for (flag, label, detail) in [
                ("https_only", "Разрешить HTTP", "Не перенаправлять http:// на https:// на этом сайте"),
                ("fingerprint", "Отключить защиту отпечатков", "Не сглаживать Canvas/WebGL и другие параметры"),
                ("cookie_banner", "Показывать cookie-баннеры", "Не скрывать баннеры согласия"),
                ("autoplay", "Разрешить автозапуск", "Не блокировать автоматическое воспроизведение"),
                ("adblock_cosmetic", "Отключить косметический адблок", "Не скрывать рекламные блоки CSS-правилами"),
                ("safe_browsing", "Отключить безопасный просмотр", "Не проверять этот домен по спискам опасных сайтов"),
            ] {
                let exempt = browser.settings.is_exempt(&host, flag);
                if settings_toggle_row(ui, label, detail, exempt) {
                    actions.push(Action::SetSiteException {
                        host: host.clone(),
                        flag: flag.to_owned(),
                        disabled: !exempt,
                    });
                }
            }
        });
        internal_section(ui, "Данные сайта", |ui| {
            ui.horizontal(|ui| {
                if text_button(ui, "Очистить данные сайта", 190.0) {
                    actions.push(Action::ClearSiteForHost(host.clone()));
                }
                if text_button(ui, "Удалить из истории", 170.0) {
                    actions.push(Action::ForgetHistoryHost(host.clone()));
                }
                if text_button(ui, "Удалить cookie", 140.0) {
                    actions.push(Action::DeleteCookie {
                        name: String::new(),
                        uri: format!("https://{host}/"),
                    });
                    actions.push(Action::FetchCookies(host.clone()));
                }
            });
        });
    });
}

fn draw_extensions_page(ui: &mut Ui, browser: &mut Browser, actions: &mut Vec<Action>, rect: Rect) {
    let dir = crate::extensions::dir();
    let extensions = crate::extensions::list();
    let enabled = browser.settings.extensions_enabled;
    let status = browser.extensions_status.clone();
    internal_page_shell(ui, rect, "Расширения", |ui| {
        internal_muted(
            ui,
            "Waterwolf загружает расширения Chromium (Manifest V3) через WebView2. Можно устанавливать CRX/ZIP-файлы и расширения по ссылке; состояние включения хранится в профиле.",
        );
        ui.add_space(6.0);
        if settings_toggle_row(
            ui,
            "Включить расширения",
            "Загружать расширения при запуске и перезагружать список",
            enabled,
        ) {
            actions.push(Action::SetExtensionsEnabled(!enabled));
        }
        if settings_toggle_row(
            ui,
            "Автообновление расширений",
            "Раз в сутки проверять manifest update_url и скачивать новые версии",
            browser.settings.extensions_auto_update,
        ) {
            let mut value = browser.settings.extensions_auto_update;
            value = !value;
            browser.settings.extensions_auto_update = value;
            browser.settings.save();
        }
        if !status.is_empty() {
            internal_muted(ui, &status);
        }
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            if text_button(ui, "Установить CRX/ZIP…", 170.0) {
                actions.push(Action::InstallExtensionFile);
            }
            if text_button(ui, "Проверить обновления", 170.0) {
                actions.push(Action::CheckExtensionUpdates);
            }
            if text_button(ui, "Перезагрузить", 120.0) {
                actions.push(Action::ReloadExtensions);
            }
            if text_button(ui, "Открыть папку", 120.0) {
                actions.push(Action::OpenExtensionsFolder);
            }
        });
        ui.horizontal(|ui| {
            let edit_w = (ui.available_width() - 170.0).max(180.0);
            ui.add(
                egui::TextEdit::singleline(&mut browser.extension_url_input)
                    .font(theme::font(12.0))
                    .text_color(theme::text())
                    .hint_text("https://example.com/extension.crx")
                    .desired_width(edit_w),
            );
            if text_button(ui, "Установить по ссылке", 160.0)
                && !browser.extension_url_input.trim().is_empty()
            {
                actions.push(Action::InstallExtensionUrl(
                    browser.extension_url_input.clone(),
                ));
                browser.extension_url_input.clear();
            }
        });
        ui.add_space(10.0);
        internal_section(ui, &format!("Установленные расширения ({})", extensions.len()), |ui| {
            if extensions.is_empty() {
                internal_muted(
                    ui,
                    "Расширения не найдены. Установите CRX/ZIP или положите распакованную папку с manifest.json в extensions.",
                );
                return;
            }
            for info in &extensions {
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.set_width((ui.available_width() - 360.0).max(180.0));
                        ui.label(
                            egui::RichText::new(format!(
                                "{}{}",
                                info.name,
                                if info.version.is_empty() { String::new() } else { format!(" · {}", info.version) }
                            ))
                            .font(theme::font_semibold(12.5))
                            .color(theme::text()),
                        );
                        let mut detail = info.folder.clone();
                        if !info.description.is_empty() {
                            detail.push_str(&format!(" — {}", info.description));
                        }
                        if !info.permissions.is_empty() {
                            detail.push_str(&format!(" · права: {}", info.permissions.join(", ")));
                        }
                        ui.label(
                            egui::RichText::new(detail)
                                .font(theme::font(11.0))
                                .color(theme::text_muted()),
                        );
                        ui.label(
                            egui::RichText::new(format!(
                                "{}{}{}",
                                if info.enabled { "включено" } else { "выключено" },
                                if info.source.is_empty() { String::new() } else { format!(" · {}", info.source) },
                                if info.installed > 0 {
                                    format!(" · установлено {}", crate::timeutil::format_date(info.installed))
                                } else {
                                    String::new()
                                }
                            ))
                            .font(theme::font(10.5))
                            .color(theme::text_faint()),
                        );
                    });
                    if !info.options_page.is_empty() && text_button(ui, "Настройки", 86.0) {
                        actions.push(Action::OpenExtensionOptions(info.folder.clone()));
                    }
                    if text_button(ui, if info.enabled { "Выключить" } else { "Включить" }, 84.0) {
                        actions.push(Action::ToggleExtension {
                            folder: info.folder.clone(),
                            enabled: !info.enabled,
                        });
                    }
                    if text_button(ui, "Удалить", 76.0) {
                        actions.push(Action::RemoveExtension(info.folder.clone()));
                    }
                });
                ui.separator();
            }
        });
        internal_muted(ui, &format!("Папка расширений: {}", dir.to_string_lossy()));
    });
}

fn draw_userscripts_page(ui: &mut Ui, browser: &mut Browser, actions: &mut Vec<Action>, rect: Rect) {
    let scripts = crate::userscripts::load_scripts();
    let styles = crate::userscripts::load_userstyles();
    let enabled = browser.settings.user_scripts_enabled;
    let status = browser.userscript_status.clone();
    internal_page_shell(ui, rect, "Скрипты и стили", |ui| {
        internal_muted(
            ui,
            "Пользовательские скрипты (.user.js / .js) и CSS-стили. Поддерживаются @name, @version, @match/@include, @exclude, @run-at, @grant, @require, @updateURL/@downloadURL, GM_* API и unsafeWindow.",
        );
        ui.add_space(6.0);
        if settings_toggle_row(
            ui,
            "Загружать пользовательские скрипты",
            "Внедрять скрипты и стили в подходящие страницы",
            enabled,
        ) {
            actions.push(Action::SetUserScriptsEnabled(!enabled));
        }
        if settings_toggle_row(
            ui,
            "Автообновление скриптов и стилей",
            "Раз в сутки проверять @updateURL/@downloadURL",
            browser.settings.userscripts_auto_update,
        ) {
            browser.settings.userscripts_auto_update = !browser.settings.userscripts_auto_update;
            browser.settings.save();
        }
        if !status.is_empty() {
            internal_muted(ui, &status);
        }
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            if text_button(ui, "Проверить обновления", 170.0) {
                actions.push(Action::CheckUserScriptUpdates);
            }
            if text_button(ui, "Перезагрузить скрипты", 170.0) {
                actions.push(Action::ReloadUserScripts);
            }
            if text_button(ui, "Папка скриптов", 120.0) {
                actions.push(Action::OpenUserScriptsFolder);
            }
            if text_button(ui, "Папка стилей", 110.0) {
                actions.push(Action::OpenUserstylesFolder);
            }
            if text_button(ui, "Перезагрузить стили", 160.0) {
                actions.push(Action::ReloadUserstyles);
            }
        });
        ui.add_space(10.0);
        internal_section(
            ui,
            if browser.userscript_edit_file.is_some() {
                "Редактировать скрипт"
            } else {
                "Новый скрипт"
            },
            |ui| {
                ui.horizontal(|ui| {
                    internal_muted(ui, "Название");
                    internal_input(ui, &mut browser.userscript_name_input, "Мой скрипт", 220.0);
                    if browser.userscript_edit_file.is_some() {
                        internal_muted(ui, &browser.userscript_edit_file.clone().unwrap_or_default());
                    }
                });
                ui.add(
                    egui::TextEdit::multiline(&mut browser.userscript_code_input)
                        .font(theme::font(11.0))
                        .text_color(theme::text())
                        .hint_text("// ==UserScript==\n// @name ...\n// @match *://*/*\n// ==/UserScript==\n...")
                        .desired_rows(8)
                        .desired_width(f32::INFINITY),
                );
                ui.horizontal(|ui| {
                    if primary_button(ui, "Сохранить скрипт", 150.0)
                        && !browser.userscript_code_input.trim().is_empty()
                    {
                        actions.push(Action::SaveUserScript {
                            file: browser.userscript_edit_file.clone(),
                            name: browser.userscript_name_input.clone(),
                            code: browser.userscript_code_input.clone(),
                        });
                    }
                    if browser.userscript_edit_file.is_some() && text_button(ui, "Отмена", 80.0) {
                        browser.userscript_edit_file = None;
                        browser.userscript_name_input.clear();
                        browser.userscript_code_input.clear();
                    }
                    if text_button(ui, "Очистить", 80.0) {
                        browser.userscript_name_input.clear();
                        browser.userscript_code_input.clear();
                    }
                });
            },
        );
        internal_section(ui, &format!("Скрипты ({})", scripts.len()), |ui| {
            if scripts.is_empty() {
                internal_muted(ui, "Скрипты не найдены. Создайте новый выше или положите .user.js в папку скриптов.");
                return;
            }
            for script in &scripts {
                let disabled = crate::userscripts::is_disabled(&script.file);
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.set_width((ui.available_width() - 330.0).max(180.0));
                        ui.label(
                            egui::RichText::new(format!(
                                "{}{}",
                                script.name,
                                if script.version.is_empty() { String::new() } else { format!(" · {}", script.version) }
                            ))
                            .font(theme::font_semibold(12.5))
                            .color(theme::text()),
                        );
                        let mut detail = format!("{} · {}", script.file, script.patterns.join(", "));
                        if !script.grants.is_empty() {
                            detail.push_str(&format!(" · grants: {}", script.grants.join(", ")));
                        }
                        if !script.requires.is_empty() {
                            detail.push_str(&format!(" · requires: {}", script.requires.len()));
                        }
                        ui.label(
                            egui::RichText::new(detail)
                                .font(theme::font(11.0))
                                .color(theme::text_muted()),
                        );
                    });
                    if text_button(ui, "Изменить", 80.0) {
                        browser.userscript_edit_file = Some(script.file.clone());
                        browser.userscript_name_input = script.name.clone();
                        browser.userscript_code_input = script.code.clone();
                    }
                    if text_button(ui, if disabled { "Включить" } else { "Выключить" }, 84.0) {
                        actions.push(Action::SetUserScriptEnabled {
                            file: script.file.clone(),
                            enabled: disabled,
                        });
                    }
                    if text_button(ui, "Удалить", 76.0) {
                        actions.push(Action::DeleteUserScript(script.file.clone()));
                    }
                });
                ui.separator();
            }
        });
        internal_section(
            ui,
            if browser.userstyle_edit_file.is_some() {
                "Редактировать стиль"
            } else {
                "Новый стиль"
            },
            |ui| {
                ui.horizontal(|ui| {
                    internal_muted(ui, "Имя файла");
                    internal_input(ui, &mut browser.userstyle_name_input, "style.css", 220.0);
                    if let Some(file) = &browser.userstyle_edit_file {
                        internal_muted(ui, file);
                    }
                });
                ui.add(
                    egui::TextEdit::multiline(&mut browser.userstyle_code_input)
                        .font(theme::font(11.0))
                        .text_color(theme::text())
                        .hint_text("/* @match *://example.com/* */\nbody { background: #111; }")
                        .desired_rows(6)
                        .desired_width(f32::INFINITY),
                );
                ui.horizontal(|ui| {
                    if primary_button(ui, "Сохранить стиль", 140.0)
                        && !browser.userstyle_code_input.trim().is_empty()
                    {
                        actions.push(Action::SaveUserStyle {
                            file: browser.userstyle_edit_file.clone(),
                            name: browser.userstyle_name_input.clone(),
                            code: browser.userstyle_code_input.clone(),
                        });
                    }
                    if browser.userstyle_edit_file.is_some() && text_button(ui, "Отмена", 80.0) {
                        browser.userstyle_edit_file = None;
                        browser.userstyle_name_input.clear();
                        browser.userstyle_code_input.clear();
                    }
                });
            },
        );
        internal_section(ui, &format!("Пользовательские стили ({})", styles.len()), |ui| {
            if styles.is_empty() {
                internal_muted(ui, "CSS-стили не найдены. Создайте новый выше или положите .css в папку стилей.");
                return;
            }
            for (file, patterns, code) in &styles {
                let disabled = crate::userscripts::is_style_disabled(file);
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.set_width((ui.available_width() - 250.0).max(180.0));
                        ui.label(
                            egui::RichText::new(file)
                                .font(theme::font_semibold(12.5))
                                .color(theme::text()),
                        );
                        ui.label(
                            egui::RichText::new(format!("{} · {} байт", patterns.join(", "), code.len()))
                                .font(theme::font(11.0))
                                .color(theme::text_muted()),
                        );
                    });
                    if text_button(ui, "Изменить", 80.0) {
                        browser.userstyle_edit_file = Some(file.clone());
                        browser.userstyle_name_input = file.clone();
                        browser.userstyle_code_input = code.clone();
                    }
                    if text_button(ui, if disabled { "Включить" } else { "Выключить" }, 84.0) {
                        actions.push(Action::ToggleUserStyle {
                            file: file.clone(),
                            enabled: disabled,
                        });
                    }
                    if text_button(ui, "Удалить", 76.0) {
                        actions.push(Action::DeleteUserStyle(file.clone()));
                    }
                });
                ui.separator();
            }
        });
    });
}

fn draw_passkeys_page(ui: &mut Ui, browser: &mut Browser, actions: &mut Vec<Action>, rect: Rect) {
    let passkeys = browser.passkeys.clone();
    internal_page_shell(ui, rect, "Passkeys", |ui| {
        internal_muted(
            ui,
            "Passkeys создаются и используются через виртуальный аутентификатор WebView2 (WebAuthn CDP) и сохраняются в профиле в зашифрованном виде. Открывайте страницу входа сайта и выбирайте «Войти с passkey».",
        );
        ui.add_space(8.0);
        internal_section(ui, &format!("Сохранённые passkeys ({})", passkeys.len()), |ui| {
            if passkeys.is_empty() {
                internal_muted(
                    ui,
                    "Passkeys пока нет. Зарегистрируйте passkey на сайте — Waterwolf предложит создать его в виртуальном аутентификаторе.",
                );
                return;
            }
            for credential in &passkeys {
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.set_width((ui.available_width() - 110.0).max(200.0));
                        let label = crate::passkeys::site_label(credential);
                        ui.label(
                            egui::RichText::new(label)
                                .font(theme::font_semibold(12.5))
                                .color(theme::text()),
                        );
                        let mut detail = credential.rp_id.clone();
                        if !credential.user_name.is_empty() {
                            detail.push_str(&format!(" · {}", credential.user_name));
                        } else if !credential.user_display_name.is_empty() {
                            detail.push_str(&format!(" · {}", credential.user_display_name));
                        }
                        if !credential.credential_id.is_empty() {
                            let short: String = credential.credential_id.chars().take(14).collect();
                            detail.push_str(&format!(" · id {short}…"));
                        }
                        ui.label(
                            egui::RichText::new(detail)
                                .font(theme::font(11.0))
                                .color(theme::text_muted()),
                        );
                    });
                    if text_button(ui, "Удалить", 78.0) {
                        actions.push(Action::RemovePasskey(credential.credential_id.clone()));
                    }
                });
                ui.separator();
            }
        });
    });
}

fn draw_apps_page(ui: &mut Ui, browser: &mut Browser, actions: &mut Vec<Action>, rect: Rect) {
    let apps = crate::pwa::list();
    let status = browser.pwa_status.clone();
    internal_page_shell(ui, rect, "Приложения", |ui| {
        internal_muted(
            ui,
            "Установленные сайты открываются в отдельном окне без вкладок и панели браузера. При установке Waterwolf читает web app manifest, скачивает иконку и создаёт ярлык на рабочем столе.",
        );
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            if primary_button(ui, "Установить текущий сайт", 200.0) {
                actions.push(Action::InstallCurrentSiteApp);
            }
            if text_button(ui, "Открыть Waterwolf", 140.0) {
                actions.push(Action::NewWindow);
            }
        });
        if !status.is_empty() {
            ui.add_space(4.0);
            internal_muted(ui, &status);
        }
        ui.add_space(8.0);
        internal_section(ui, &format!("Установленные приложения ({})", apps.len()), |ui| {
            if apps.is_empty() {
                internal_muted(ui, "Приложения не установлены.");
                return;
            }
            for app in &apps {
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.set_width((ui.available_width() - 190.0).max(180.0));
                        ui.label(
                            egui::RichText::new(&app.name)
                                .font(theme::font_semibold(12.5))
                                .color(theme::text()),
                        );
                        ui.label(
                            egui::RichText::new(format!(
                                "{}{}",
                                app.url,
                                if app.installed > 0 {
                                    format!(" · установлено {}", crate::timeutil::format_date(app.installed))
                                } else {
                                    String::new()
                                }
                            ))
                            .font(theme::font(11.0))
                            .color(theme::text_muted()),
                        );
                    });
                    if text_button(ui, "Открыть", 76.0) {
                        actions.push(Action::OpenSiteApp(app.id.clone()));
                    }
                    if text_button(ui, "Удалить", 76.0) {
                        actions.push(Action::RemoveSiteApp(app.id.clone()));
                    }
                });
                ui.separator();
            }
        });
    });
}

fn draw_source_page(ui: &mut Ui, browser: &mut Browser, actions: &mut Vec<Action>, rect: Rect) {
    let source = browser.source_view.clone();
    let _ = actions;
    internal_page_shell(ui, rect, "Исходный код", |ui| {
        let Some((url, html)) = source else {
            internal_muted(ui, "Исходный код ещё не загружен. Откройте страницу и выберите «Просмотр кода» в меню.");
            return;
        };
        ui.horizontal(|ui| {
            internal_muted(ui, &url);
            if text_button(ui, "Копировать HTML", 150.0) {
                ui.ctx().copy_text(html.clone());
            }
        });
        ui.add_space(6.0);
        let mut text = html;
        ui.add(
            egui::TextEdit::multiline(&mut text)
                .font(theme::font(11.0))
                .text_color(theme::text())
                .interactive(false)
                .desired_width(f32::INFINITY)
                .desired_rows(28),
        );
    });
}

fn draw_internal_page(
    ui: &mut Ui,
    ctx: &egui::Context,
    browser: &mut Browser,
    actions: &mut Vec<Action>,
    rect: Rect,
    page: &str,
) {
    if page == "settings" {
        draw_settings_page(ui, browser, actions, rect);
        return;
    }
    if page == "passwords" {
        draw_passwords_page(ui, browser, actions, rect);
        return;
    }
    if page == "memory" {
        draw_memory_page(ui, ctx, browser, actions, rect);
        return;
    }
    match page {
        "recent" => {
            draw_recent_page(ui, browser, actions, rect);
            return;
        },
        "permissions" => {
            draw_permissions_page(ui, browser, actions, rect);
            return;
        },
        "cookies" => {
            draw_cookies_page(ui, browser, actions, rect);
            return;
        },
        "site" => {
            draw_site_page(ui, browser, actions, rect);
            return;
        },
        "extensions" => {
            draw_extensions_page(ui, browser, actions, rect);
            return;
        },
        "userscripts" => {
            draw_userscripts_page(ui, browser, actions, rect);
            return;
        },
        "passkeys" => {
            draw_passkeys_page(ui, browser, actions, rect);
            return;
        },
        "apps" => {
            draw_apps_page(ui, browser, actions, rect);
            return;
        },
        "source" => {
            draw_source_page(ui, browser, actions, rect);
            return;
        },
        _ => {},
    }
    draw_library_page(ui, ctx, browser, actions, rect, page);
}

// ── Firefox-style Library pages (history / downloads / bookmarks) ─────────

#[derive(Clone)]
struct LibraryRow {
    title: String,
    url: String,
    meta: String,
    group: Option<String>,
    host: Option<String>,
    bookmark_id: String,
    is_folder: bool,
    download_id: Option<u64>,
    download_state: String,
    download_received: u64,
    download_total: u64,
    download_error: String,
    download_paused: bool,
    download_started: u64,
}

/// Cached rows of the History / Bookmarks pages so a large imported history
/// is not re-sorted and re-formatted on every frame.
#[derive(Default)]
pub struct LibraryCache {
    key: Option<(String, String, u64, i64)>,
    rows: Vec<LibraryRow>,
    tops: Vec<f32>,
    total_height: f32,
}

fn library_host(url: &str) -> Option<String> {
    url::Url::parse(url)
        .ok()
        .and_then(|parsed| parsed.host_str().map(|host| host.to_ascii_lowercase()))
}

/// URL without the scheme, percent-escapes decoded for readability.
fn library_link(url: &str) -> String {
    let stripped = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"))
        .unwrap_or(url);
    let bytes = stripped.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' && index + 2 < bytes.len() {
            if let Ok(value) = u8::from_str_radix(&stripped[index + 1..index + 3], 16) {
                out.push(value);
                index += 3;
                continue;
            }
        }
        out.push(bytes[index]);
        index += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn plural_elements(count: usize) -> String {
    let word = match count % 10 {
        1 if count % 100 != 11 => "элемент",
        2..=4 if !(12..=14).contains(&(count % 100)) => "элемента",
        _ => "элементов",
    };
    format!("{count} {word}")
}

fn plural_elements_of(count: usize) -> String {
    let word = if count % 10 == 1 && count % 100 != 11 {
        "элемента"
    } else {
        "элементов"
    };
    format!("{count} {word}")
}

fn chip_color(host: &str) -> Color32 {
    const COLORS: [Color32; 8] = [
        Color32::from_rgb(0x3d, 0x6f, 0xb5),
        Color32::from_rgb(0x2f, 0x8a, 0x6e),
        Color32::from_rgb(0x9a, 0x5a, 0xb5),
        Color32::from_rgb(0xc0, 0x6a, 0x2e),
        Color32::from_rgb(0x3a, 0x8a, 0xb0),
        Color32::from_rgb(0xb0, 0x4a, 0x5a),
        Color32::from_rgb(0x5a, 0x7a, 0x3a),
        Color32::from_rgb(0x6a, 0x6a, 0x8a),
    ];
    let hash = host.bytes().fold(0u32, |acc, byte| acc.wrapping_mul(31).wrapping_add(byte as u32));
    COLORS[(hash as usize) % COLORS.len()]
}

fn draw_icon_download(painter: &Painter, c: Pos2, color: Color32) {
    let stroke = Stroke::new(1.5, color);
    painter.line_segment([pos2(c.x, c.y - 6.0), pos2(c.x, c.y + 2.0)], stroke);
    painter.line_segment([pos2(c.x - 3.5, c.y - 1.5), pos2(c.x, c.y + 2.0)], stroke);
    painter.line_segment([pos2(c.x + 3.5, c.y - 1.5), pos2(c.x, c.y + 2.0)], stroke);
    painter.line_segment([pos2(c.x - 5.5, c.y + 6.0), pos2(c.x + 5.5, c.y + 6.0)], stroke);
}

fn draw_library_search_icon(painter: &Painter, c: Pos2, color: Color32) {
    let stroke = Stroke::new(1.4, color);
    painter.circle_stroke(pos2(c.x - 1.0, c.y - 1.0), 4.5, stroke);
    painter.line_segment([pos2(c.x + 2.4, c.y + 2.4), pos2(c.x + 5.5, c.y + 5.5)], stroke);
}

fn draw_favicon_or_chip(painter: &Painter, center: Pos2, host: &str, texture: Option<egui::TextureHandle>) {
    if let Some(texture) = texture {
        let size = texture.resolution_vec2();
        let side = 18.0_f32.max(size.x.min(20.0));
        let scale = side / size.x.max(size.y).max(1.0);
        let rect = Rect::from_center_size(center, size * scale);
        painter.image(texture.id(), rect, uv_full(), Color32::WHITE);
        return;
    }
    let rect = Rect::from_center_size(center, vec2(20.0, 20.0));
    painter.rect_filled(rect, CornerRadius::same(5), chip_color(host));
    let letter = host
        .chars()
        .find(|ch| ch.is_alphanumeric())
        .map(|ch| ch.to_uppercase().to_string())
        .unwrap_or_else(|| "•".to_owned());
    painter.text(
        rect.center(),
        Align2::CENTER_CENTER,
        letter,
        theme::font_semibold(11.0),
        Color32::WHITE,
    );
}

fn library_text_button(ui: &Ui, rect: Rect, id: Id, label: &str, enabled: bool) -> bool {
    let resp = ui.interact(rect, id, Sense::click());
    let hovered = resp.hovered() && enabled;
    if hovered {
        ui.painter()
            .rect_filled(rect, CornerRadius::same(7), theme::overlay(24));
    }
    ui.painter().text(
        rect.center(),
        Align2::CENTER_CENTER,
        label,
        theme::font_semibold(12.0),
        if !enabled {
            theme::text_faint()
        } else if hovered {
            theme::text()
        } else {
            theme::text_muted()
        },
    );
    resp.clicked() && enabled
}

fn build_library_rows(
    page: &str,
    browser: &Browser,
    needle: &str,
    now: crate::timeutil::LocalTime,
) -> Vec<LibraryRow> {
    let is_history = page == "history";
    let is_bookmarks = page == "bookmarks";
    let matches = |title: &str, url: &str| {
        needle.is_empty()
            || crate::store::contains_ci(title, needle)
            || crate::store::contains_ci(url, needle)
    };
    let mut rows: Vec<LibraryRow> = Vec::new();
    if is_history {
        let mut entries: Vec<&crate::store::HistoryEntry> = browser.store.history.iter().collect();
        entries.sort_by(|a, b| b.last_visit.cmp(&a.last_visit));
        let mut last_group = String::new();
        for entry in entries {
            let title = if entry.title.is_empty() {
                entry.url.clone()
            } else {
                entry.title.clone()
            };
            if !matches(&title, &entry.url) {
                continue;
            }
            let group = crate::timeutil::HistoryGroup::of(entry.last_visit, &now);
            let label = group.label(entry.last_visit);
            let header = if label != last_group {
                last_group = label.clone();
                Some(label)
            } else {
                None
            };
            let meta = match group {
                crate::timeutil::HistoryGroup::Today | crate::timeutil::HistoryGroup::Yesterday => {
                    crate::timeutil::format_time(entry.last_visit)
                },
                _ => crate::timeutil::format_date(entry.last_visit),
            };
            rows.push(LibraryRow {
                title,
                url: entry.url.clone(),
                meta,
                group: header,
                host: library_host(&entry.url),
                bookmark_id: String::new(),
                is_folder: false,
                download_id: None,
                download_state: String::new(),
                download_received: 0,
                download_total: 0,
                download_error: String::new(),
                download_paused: false,
                download_started: 0,
            });
        }
    } else if is_bookmarks {
        let entries: Vec<crate::store::Bookmark> = if needle.is_empty() {
            browser.store.bookmarks_in(&browser.bookmark_folder)
        } else {
            let mut list: Vec<crate::store::Bookmark> = browser
                .store
                .bookmarks
                .iter()
                .filter(|bookmark| {
                    let title = if bookmark.title.is_empty() { &bookmark.url } else { &bookmark.title };
                    matches(title, &bookmark.url)
                })
                .cloned()
                .collect();
            list.sort_by(|a, b| b.folder.cmp(&a.folder).then_with(|| a.title.to_lowercase().cmp(&b.title.to_lowercase())));
            list
        };
        for bookmark in entries {
            let title = if bookmark.title.is_empty() {
                if bookmark.folder { "Папка".to_owned() } else { bookmark.url.clone() }
            } else {
                bookmark.title.clone()
            };
            rows.push(LibraryRow {
                title,
                url: bookmark.url.clone(),
                meta: if bookmark.folder { "Папка".to_owned() } else { crate::timeutil::format_date(bookmark.added) },
                group: None,
                host: library_host(&bookmark.url),
                bookmark_id: bookmark.id.clone(),
                is_folder: bookmark.folder,
                download_id: None,
                download_state: String::new(),
                download_received: 0,
                download_total: 0,
                download_error: String::new(),
                download_paused: false,
                download_started: 0,
            });
        }
    } else {
        let mut entries: Vec<&crate::store::DownloadEntry> = browser.store.downloads.iter().collect();
        entries.sort_by(|a, b| b.started.cmp(&a.started).then(b.id.cmp(&a.id)));
        for entry in entries {
            let title = if entry.filename.is_empty() {
                entry.url.clone()
            } else {
                entry.filename.clone()
            };
            if !matches(&title, &entry.url) {
                continue;
            }
            rows.push(LibraryRow {
                title,
                url: entry.url.clone(),
                meta: crate::timeutil::format_time(entry.started),
                group: None,
                host: library_host(&entry.url),
                bookmark_id: String::new(),
                is_folder: false,
                download_id: Some(entry.id),
                download_state: entry.state.clone(),
                download_received: entry.received,
                download_total: entry.total,
                download_error: entry.error.clone(),
                download_paused: entry.paused,
                download_started: entry.started,
            });
        }
    }
    rows
}

fn layout_library_rows(rows: &[LibraryRow], is_downloads: bool) -> (Vec<f32>, f32) {
    let row_h = if is_downloads { 58.0 } else { 52.0 };
    let mut tops = Vec::with_capacity(rows.len());
    let mut y = 0.0_f32;
    for row in rows {
        if row.group.is_some() {
            y += 32.0;
        }
        tops.push(y);
        y += row_h;
    }
    (tops, y)
}

fn draw_bookmark_tree(
    ui: &mut Ui,
    browser: &mut Browser,
    actions: &mut Vec<Action>,
    parent: &str,
    depth: usize,
) {
    let children: Vec<_> = browser
        .store
        .bookmarks_in(parent)
        .into_iter()
        .filter(|bookmark| bookmark.folder)
        .collect();
    for folder in children {
        let selected = browser.bookmark_folder == folder.id;
        ui.horizontal(|ui| {
            ui.add_space(depth as f32 * 12.0);
            let color = if selected { theme::accent() } else { theme::text_muted() };
            let label = ui.add(
                egui::Label::new(
                    egui::RichText::new(format!("▸ {}", folder.title))
                        .font(theme::font(12.0))
                        .color(color),
                )
                .sense(Sense::click()),
            );
            if label.clicked() {
                actions.push(Action::SetBookmarkFolder(folder.id.clone()));
            }
            if ui
                .add(
                    egui::Label::new(
                        egui::RichText::new("✕")
                            .font(theme::font(10.5))
                            .color(theme::text_faint()),
                    )
                    .sense(Sense::click()),
                )
                .on_hover_text("Удалить папку")
                .clicked()
            {
                actions.push(Action::RemoveBookmarkById(folder.id.clone()));
            }
        });
        draw_bookmark_tree(ui, browser, actions, &folder.id, depth + 1);
    }
}

fn draw_library_page(
    ui: &mut Ui,
    ctx: &egui::Context,
    browser: &mut Browser,
    actions: &mut Vec<Action>,
    rect: Rect,
    page: &str,
) {
    if browser.library_query_page != page {
        browser.library_query.clear();
        browser.library_query_page = page.to_owned();
    }
    let mut query = std::mem::take(&mut browser.library_query);
    let painter = ui.painter().with_clip_rect(rect);
    let page_bg = theme::page_bg();
    painter.rect_filled(rect, 0.0, page_bg);

    let is_history = page == "history";
    let is_bookmarks = page == "bookmarks";
    let is_downloads = page == "downloads";
    let bookmark_folder_name = if is_bookmarks {
        browser
            .store
            .bookmark_by_id(&browser.bookmark_folder)
            .map(|folder| folder.title.clone())
            .unwrap_or_default()
    } else {
        String::new()
    };
    let title_owned = if is_bookmarks && !bookmark_folder_name.is_empty() {
        format!("Закладки — {bookmark_folder_name}")
    } else if is_history {
        "История".to_owned()
    } else if is_bookmarks {
        "Закладки".to_owned()
    } else {
        "Загрузки".to_owned()
    };
    let title = title_owned.as_str();
    let (hint, empty_title, empty_hint) = if is_history {
        (
            "Поиск в истории",
            "Нет элементов истории",
            "Страницы, которые вы открываете, появятся здесь.",
        )
    } else if is_bookmarks {
        (
            "Поиск в закладках",
            "Нет закладок",
            "Звёздочка в адресной строке или Ctrl+D добавляет страницу в закладки.",
        )
    } else {
        (
            "Поиск в загрузках",
            "Нет загрузок",
            "Сохранить ссылку или изображение можно через контекстное меню страницы.",
        )
    };

    // Toolbar
    let toolbar_h = 48.0;
    let toolbar = Rect::from_min_size(rect.min, vec2(rect.width(), toolbar_h));
    painter.rect_filled(toolbar, 0.0, theme::bg_toolbar());
    painter.line_segment(
        [pos2(rect.left(), toolbar.bottom() - 0.5), pos2(rect.right(), toolbar.bottom() - 0.5)],
        Stroke::new(1.0, theme::border_subtle()),
    );
    let icon_center = pos2(rect.left() + 28.0, toolbar.center().y);
    if is_history {
        draw_icon_history(&painter, icon_center, theme::text_muted());
    } else if is_bookmarks {
        draw_icon_star(&painter, icon_center, theme::text_muted(), false);
    } else {
        draw_icon_download(&painter, icon_center, theme::text_muted());
    }
    painter.text(
        pos2(rect.left() + 46.0, toolbar.center().y),
        Align2::LEFT_CENTER,
        title,
        theme::font_display(22.0),
        theme::text(),
    );

    // Search box (right side of the toolbar)
    let search_w = 280.0;
    let search_rect = Rect::from_center_size(
        pos2(rect.right() - 16.0 - search_w / 2.0, toolbar.center().y),
        vec2(search_w, 30.0),
    );
    let search_id = Id::unique("waterwolf-library-search");
    let focused = ctx.memory(|memory| memory.has_focus(search_id));
    painter.rect_filled(search_rect, CornerRadius::same(15), theme::bg_omnibox());
    painter.rect_stroke(
        search_rect,
        CornerRadius::same(15),
        Stroke::new(
            1.0,
            if focused {
                theme::border_focus()
            } else {
                theme::border_subtle()
            },
        ),
        StrokeKind::Inside,
    );
    draw_library_search_icon(&painter, pos2(search_rect.left() + 16.0, search_rect.center().y), theme::text_faint());
    let edit_rect = Rect::from_min_max(
        pos2(search_rect.left() + 30.0, search_rect.top() + 2.0),
        pos2(search_rect.right() - 28.0, search_rect.bottom() - 2.0),
    );
    let edit = egui::TextEdit::singleline(&mut query)
        .id(search_id)
        .frame(egui::Frame::NONE)
        .margin(Margin::symmetric(0, 0))
        .font(theme::font(13.0))
        .align(Align2::LEFT_CENTER)
        .text_color(theme::text())
        .hint_text(hint)
        .desired_width(edit_rect.width())
        .min_size(vec2(edit_rect.width(), edit_rect.height()));
    ui.put(edit_rect, edit);
    if !query.is_empty() {
        let clear_rect = Rect::from_center_size(
            pos2(search_rect.right() - 16.0, search_rect.center().y),
            vec2(22.0, 22.0),
        );
        let clear = ui.interact(clear_rect, Id::unique("waterwolf-library-clear"), Sense::click());
        if clear.hovered() {
            ui.painter().rect_filled(clear_rect, CornerRadius::same(11), theme::overlay(24));
        }
        ui.painter().text(
            clear_rect.center(),
            Align2::CENTER_CENTER,
            "×",
            theme::font(13.0),
            theme::text_muted(),
        );
        if clear.clicked() {
            query.clear();
            ui.memory_mut(|memory| memory.request_focus(search_id));
        }
    }

    // "Очистить историю" button (history only)
    if is_history && !browser.store.history.is_empty() {
        let clear_btn = Rect::from_min_size(
            pos2(search_rect.left() - 12.0 - 150.0, toolbar.center().y - 15.0),
            vec2(150.0, 30.0),
        );
        if library_text_button(ui, clear_btn, Id::unique("waterwolf-library-clear-history"), "Очистить историю", true) {
            actions.push(Action::ClearHistory);
        }
    }

    // Sidebar
    let sidebar_w = 208.0;
    let body_top = toolbar.bottom() + 1.0;
    let sidebar = Rect::from_min_max(pos2(rect.left(), body_top), pos2(rect.left() + sidebar_w, rect.bottom()));
    painter.rect_filled(sidebar, 0.0, theme::sidebar_bg());
    painter.line_segment(
        [pos2(sidebar.right() - 0.5, sidebar.top()), pos2(sidebar.right() - 0.5, sidebar.bottom())],
        Stroke::new(1.0, theme::border_subtle()),
    );
    let entries: [(&str, &str, Action); 3] = [
        ("history", "История", Action::OpenHistory),
        ("downloads", "Загрузки", Action::OpenDownloads),
        ("bookmarks", "Закладки", Action::OpenBookmarks),
    ];
    for (index, (key, label, action)) in entries.iter().enumerate() {
        let item_rect = Rect::from_min_size(
            pos2(sidebar.left() + 8.0, sidebar.top() + 10.0 + index as f32 * 40.0),
            vec2(sidebar.width() - 16.0, 36.0),
        );
        let selected = *key == page;
        let resp = ui.interact(item_rect, Id::unique(("waterwolf-library-nav", *key)), Sense::click());
        if selected {
            ui.painter().rect_filled(item_rect, CornerRadius::same(8), theme::overlay(24));
        } else if resp.hovered() {
            ui.painter().rect_filled(item_rect, CornerRadius::same(8), theme::overlay(12));
        }
        let color = if selected {
            theme::text()
        } else {
            theme::text_muted()
        };
        let c = pos2(item_rect.left() + 22.0, item_rect.center().y);
        match *key {
            "history" => draw_icon_history(ui.painter(), c, if selected { theme::accent() } else { color }),
            "bookmarks" => draw_icon_star(ui.painter(), c, if selected { theme::accent() } else { color }, selected),
            _ => draw_icon_download(ui.painter(), c, if selected { theme::accent() } else { color }),
        }
        ui.painter().text(
            pos2(item_rect.left() + 42.0, item_rect.center().y),
            Align2::LEFT_CENTER,
            *label,
            if selected {
                theme::font_semibold(13.5)
            } else {
                theme::font(13.5)
            },
            color,
        );
        if resp.clicked() && !selected {
            actions.push(action.clone());
        }
    }

    // Page-specific sidebar actions
    let mut action_y = sidebar.top() + 10.0 + 3.0 * 40.0 + 8.0;
    let sidebar_button = |ui: &Ui, actions: &mut Vec<Action>, label: &str, id: &str, action: Action, y: f32| -> f32 {
        let rect = Rect::from_min_size(
            pos2(sidebar.left() + 10.0, y),
            vec2(sidebar.width() - 20.0, 28.0),
        );
        if library_text_button(ui, rect, Id::unique(("waterwolf-library-action", id)), label, true) {
            actions.push(action);
        }
        y + 30.0
    };
    if is_history {
        action_y = sidebar_button(ui, actions, "Экспорт истории…", "hist-export", Action::ExportHistory, action_y);
        action_y = sidebar_button(ui, actions, "Импорт истории…", "hist-import", Action::ImportHistory, action_y);
        action_y = sidebar_button(ui, actions, "Очистить за час", "hist-1h", Action::RemoveHistorySince(3600), action_y);
        action_y = sidebar_button(ui, actions, "Очистить за 24 часа", "hist-24h", Action::RemoveHistorySince(86_400), action_y);
        action_y = sidebar_button(ui, actions, "Очистить за 7 дней", "hist-7d", Action::RemoveHistorySince(7 * 86_400), action_y);
    } else if is_bookmarks {
        if !browser.bookmark_folder.is_empty() {
            let parent = browser
                .store
                .bookmark_by_id(&browser.bookmark_folder)
                .map(|b| b.parent.clone())
                .unwrap_or_default();
            action_y = sidebar_button(ui, actions, "↑ Наверх", "bm-up", Action::SetBookmarkFolder(parent), action_y);
        }
        action_y = sidebar_button(
            ui,
            actions,
            if browser.bookmark_tree_open { "Скрыть дерево папок" } else { "Дерево папок" },
            "bm-tree",
            Action::ToggleBookmarkTree,
            action_y,
        );
        let folder_rect = Rect::from_min_size(
            pos2(sidebar.left() + 10.0, action_y),
            vec2(sidebar.width() - 20.0, 28.0),
        );
        if library_text_button(ui, folder_rect, Id::unique("waterwolf-library-action-bm-new-folder"), "+ Новая папка", true) {
            browser.bookmark_edit = Some(BookmarkEditor::new_folder(&browser.bookmark_folder));
        }
        action_y += 30.0;
        action_y = sidebar_button(ui, actions, "Открыть все", "bm-open-all", Action::OpenAllBookmarks(browser.bookmark_folder.clone()), action_y);
        action_y = sidebar_button(ui, actions, "Импорт HTML…", "bm-import", Action::ImportBookmarks, action_y);
        action_y = sidebar_button(ui, actions, "Экспорт HTML…", "bm-export", Action::ExportBookmarks, action_y);
        action_y = sidebar_button(ui, actions, "Импорт из Firefox", "bm-firefox", Action::ImportFirefoxData, action_y);
        action_y = sidebar_button(ui, actions, "Импорт из Chrome/Edge", "bm-chromium", Action::ImportChromiumData, action_y);
        if browser.bookmark_tree_open {
            let tree_rect = Rect::from_min_max(
                pos2(sidebar.left() + 8.0, action_y + 4.0),
                pos2(sidebar.right() - 8.0, sidebar.bottom() - 6.0),
            );
            if tree_rect.height() > 20.0 {
                ui.scope_builder(egui::UiBuilder::new().max_rect(tree_rect), |ui| {
                    egui::ScrollArea::vertical()
                        .id_salt("waterwolf-bookmark-tree")
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            let root_selected = browser.bookmark_folder.is_empty();
                            if ui
                                .add(
                                    egui::Label::new(
                                        egui::RichText::new("Все закладки")
                                            .font(theme::font_semibold(12.0))
                                            .color(if root_selected { theme::accent() } else { theme::text() }),
                                    )
                                    .sense(Sense::click()),
                                )
                                .clicked()
                            {
                                actions.push(Action::SetBookmarkFolder(String::new()));
                            }
                            draw_bookmark_tree(ui, browser, actions, "", 0);
                        });
                });
            }
        }
    } else {
        if browser.settings.download_queue_paused {
            action_y = sidebar_button(ui, actions, "Возобновить очередь", "dl-queue-resume", Action::ResumeAllDownloads, action_y);
        } else {
            action_y = sidebar_button(ui, actions, "Приостановить очередь", "dl-queue-pause", Action::PauseAllDownloads, action_y);
        }
        if !browser.settings.download_schedule_start.is_empty() {
            internal_muted(ui, &format!("Расписание: с {}", browser.settings.download_schedule_start));
            action_y += 18.0;
        }
        action_y = sidebar_button(ui, actions, "Очистить завершённые", "dl-clear-done", Action::ClearFinishedDownloads, action_y);
        action_y = sidebar_button(ui, actions, "Очистить все загрузки", "dl-clear-all", Action::ClearDownloads, action_y);
    }
    // Bookmark toolbar buttons (rendered above the list, next to the title)
    if is_bookmarks {
        let new_folder_btn = Rect::from_min_size(
            pos2(rect.left() + 230.0, toolbar.center().y - 15.0),
            vec2(130.0, 30.0),
        );
        if library_text_button(ui, new_folder_btn, Id::unique("waterwolf-bm-new-folder"), "+ Папка", true) {
            browser.bookmark_edit = Some(BookmarkEditor::new_folder(&browser.bookmark_folder));
        }
        let new_bookmark_btn = Rect::from_min_size(
            pos2(new_folder_btn.right() + 6.0, toolbar.center().y - 15.0),
            vec2(130.0, 30.0),
        );
        if library_text_button(ui, new_bookmark_btn, Id::unique("waterwolf-bm-new-bookmark"), "+ Закладка", true) {
            browser.bookmark_edit = Some(BookmarkEditor::new_bookmark("", "", &browser.bookmark_folder));
        }
    }

    // Rows
    let now = crate::timeutil::now_local();
    let needle = query.trim().to_lowercase();
    let live_rows: Vec<LibraryRow>;
    let live_tops: Vec<f32>;
    let (rows, tops, total_height): (&[LibraryRow], &[f32], f32) = if is_downloads {
        live_rows = build_library_rows(page, browser, &needle, now);
        let (built_tops, built_height) = layout_library_rows(&live_rows, true);
        live_tops = built_tops;
        (&live_rows, &live_tops, built_height)
    } else {
        let key = (
            format!("{page}:{}", browser.bookmark_folder),
            needle.clone(),
            browser.store.generation(),
            now.days,
        );
        if browser.library_cache.key.as_ref() != Some(&key) {
            let built = build_library_rows(page, browser, &needle, now);
            let (built_tops, built_height) = layout_library_rows(&built, false);
            browser.library_cache.key = Some(key);
            browser.library_cache.rows = built;
            browser.library_cache.tops = built_tops;
            browser.library_cache.total_height = built_height;
        }
        let cache = &browser.library_cache;
        (&cache.rows[..], &cache.tops[..], cache.total_height)
    };
    let total_rows = rows.len();

    let main_rect = Rect::from_min_max(pos2(sidebar.right() + 1.0, body_top), rect.max);
    let footer_h = 26.0;
    let list_rect = Rect::from_min_max(main_rect.min, pos2(main_rect.right(), main_rect.bottom() - footer_h));
    let icons = &mut browser.start_icons;
    if rows.is_empty() {
        let center = pos2(list_rect.center().x, list_rect.top() + 140.0);
        let (head, sub) = if !needle.is_empty() {
            ("Ничего не найдено", "Попробуйте изменить запрос.")
        } else {
            (empty_title, empty_hint)
        };
        painter.text(center, Align2::CENTER_CENTER, head, theme::font_semibold(15.0), theme::text_muted());
        painter.text(
            pos2(center.x, center.y + 24.0),
            Align2::CENTER_CENTER,
            sub,
            theme::font(12.5),
            theme::text_faint(),
        );
    } else {
        let row_h = if is_downloads { 58.0 } else { 52.0 };
        let pad_top = 6.0;
        let pad_bottom = 12.0;
        let content_h = pad_top + total_height + pad_bottom;
        let mut edit_request: Option<String> = None;
        let mut bookmark_drop: Option<(String, bool, String, usize)> = None;
        ui.scope_builder(egui::UiBuilder::new().max_rect(list_rect), |ui| {
            ui.set_clip_rect(list_rect);
            egui::ScrollArea::vertical()
                .auto_shrink([false, false])
                .show_viewport(ui, |ui, viewport| {
                    ui.set_height(content_h);
                    let origin = pos2(ui.max_rect().left(), ui.max_rect().top());
                    let width = ui.available_width();
                    let view_top = viewport.min.y - pad_top;
                    let view_bottom = viewport.max.y - pad_top;
                    let first = tops.partition_point(|&top| top + row_h <= view_top);
                    let end = tops
                        .partition_point(|&top| top < view_bottom)
                        .min(rows.len());
                    for index in first..end {
                        let row = &rows[index];
                        let row_top = origin.y + pad_top + tops[index];
                        if let Some(group) = &row.group {
                            ui.painter().text(
                                pos2(origin.x + 18.0, row_top - 32.0 + 20.0),
                                Align2::LEFT_CENTER,
                                group,
                                theme::font_semibold(12.5),
                                theme::text_muted(),
                            );
                        }
                        let row_rect_full = Rect::from_min_size(pos2(origin.x, row_top), vec2(width, row_h));
                        let sense = if is_bookmarks { Sense::click_and_drag() } else { Sense::click() };
                        let resp = ui.interact(
                            row_rect_full,
                            Id::unique(("waterwolf-library-row", page, index)),
                            sense,
                        );
                        let row_rect = row_rect_full.shrink2(vec2(8.0, 0.0));
                        let hovered = resp.hovered();
                        if hovered {
                            ui.painter().rect_filled(row_rect, CornerRadius::same(8), theme::overlay(14));
                        }
                        if is_bookmarks {
                            if resp.drag_started() {
                                browser.bookmark_drag = Some(row.bookmark_id.clone());
                            }
                            if browser.bookmark_drag.is_some()
                                && ui.ctx().pointer_latest_pos().is_some_and(|p| row_rect_full.contains(p))
                            {
                                let parent = browser
                                    .store
                                    .bookmark_by_id(&row.bookmark_id)
                                    .map(|bookmark| bookmark.parent.clone())
                                    .unwrap_or_default();
                                let target_index = browser
                                    .store
                                    .bookmarks_in(&parent)
                                    .iter()
                                    .position(|bookmark| bookmark.id == row.bookmark_id)
                                    .unwrap_or(0);
                                bookmark_drop = Some((row.bookmark_id.clone(), row.is_folder, parent, target_index));
                                ui.painter().rect_stroke(
                                    row_rect,
                                    CornerRadius::same(8),
                                    Stroke::new(1.5, theme::accent()),
                                    StrokeKind::Inside,
                                );
                            }
                        }
                        let texture = row
                            .host
                            .as_deref()
                            .and_then(|host| icons.host_icon(ctx, host));
                        if row.is_folder {
                            let c = pos2(row_rect.left() + 22.0, row_rect.center().y);
                            let color = theme::accent();
                            ui.painter().rect_filled(
                                Rect::from_min_max(pos2(c.x - 8.0, c.y - 5.0), pos2(c.x + 8.0, c.y + 6.0)),
                                CornerRadius::same(2),
                                color.gamma_multiply(0.35),
                            );
                            ui.painter().rect_filled(
                                Rect::from_min_max(pos2(c.x - 8.0, c.y - 7.0), pos2(c.x - 1.0, c.y - 4.0)),
                                CornerRadius::same(1),
                                color.gamma_multiply(0.35),
                            );
                            ui.painter().rect_stroke(
                                Rect::from_min_max(pos2(c.x - 8.0, c.y - 5.0), pos2(c.x + 8.0, c.y + 6.0)),
                                CornerRadius::same(2),
                                Stroke::new(1.2, color),
                                StrokeKind::Inside,
                            );
                        } else {
                            draw_favicon_or_chip(
                                ui.painter(),
                                pos2(row_rect.left() + 22.0, row_rect.center().y),
                                row.host.as_deref().unwrap_or(""),
                                texture,
                            );
                        }

                        let right_reserve = if is_downloads { 300.0 } else if is_bookmarks { 130.0 } else { 96.0 };
                        let text_w = (row_rect.width() - 48.0 - right_reserve).max(120.0);
                        let title_color = if is_downloads && row.download_state == "failed" {
                            theme::text_muted()
                        } else {
                            theme::text()
                        };
                        let title_galley = ellipsized(
                            ui.painter(),
                            &row.title,
                            theme::font(13.5),
                            title_color,
                            text_w,
                        );
                        ui.painter().galley(
                            pos2(row_rect.left() + 46.0, row_rect.top() + 9.0),
                            title_galley,
                            title_color,
                        );
                        let link_galley = ellipsized(
                            ui.painter(),
                            &library_link(&row.url),
                            theme::font(12.0),
                            theme::text_muted(),
                            text_w,
                        );
                        ui.painter().galley(
                            pos2(row_rect.left() + 46.0, row_rect.top() + 29.0),
                            link_galley,
                            theme::text_muted(),
                        );

                        if is_downloads {
                            let id = row.download_id.unwrap_or(0);
                            let state = row.download_state.as_str();
                            let status_x = row_rect.left() + 46.0;
                            let status_y = row_rect.top() + 46.0;
                            if state == "active" {
                                let bar_w = 150.0;
                                let track = Rect::from_min_size(pos2(status_x, status_y), vec2(bar_w, 4.0));
                                ui.painter().rect_filled(track, CornerRadius::same(2), theme::overlay(26));
                                let fraction = if row.download_total > 0 {
                                    (row.download_received as f32 / row.download_total as f32).clamp(0.0, 1.0)
                                } else {
                                    0.0
                                };
                                if fraction > 0.0 {
                                    let fill = Rect::from_min_size(
                                        track.min,
                                        vec2((bar_w * fraction).max(2.0), 4.0),
                                    );
                                    ui.painter().rect_filled(fill, CornerRadius::same(2), theme::accent());
                                }
                                let mut label = if row.download_paused {
                                    format!(
                                        "Пауза · {}",
                                        crate::timeutil::format_size(row.download_received)
                                    )
                                } else if row.download_total > 0 {
                                    format!(
                                        "{} из {}",
                                        crate::timeutil::format_size(row.download_received),
                                        crate::timeutil::format_size(row.download_total)
                                    )
                                } else {
                                    format!("Загрузка… {}", crate::timeutil::format_size(row.download_received))
                                };
                                if !row.download_paused && row.download_received > 0 {
                                    let now_secs = std::time::SystemTime::now()
                                        .duration_since(std::time::UNIX_EPOCH)
                                        .map(|d| d.as_secs())
                                        .unwrap_or(0);
                                    let elapsed = now_secs.saturating_sub(row.download_started).max(1);
                                    let speed = row.download_received / elapsed;
                                    if speed > 0 {
                                        label.push_str(&format!(" · {}/с", crate::timeutil::format_size(speed)));
                                        if row.download_total > row.download_received {
                                            let eta = (row.download_total - row.download_received) / speed;
                                            let eta_text = if eta >= 3600 {
                                                format!("{} ч {} мин", eta / 3600, (eta % 3600) / 60)
                                            } else if eta >= 60 {
                                                format!("{} мин {} с", eta / 60, eta % 60)
                                            } else {
                                                format!("{eta} с")
                                            };
                                            label.push_str(&format!(" · осталось {eta_text}"));
                                        }
                                    }
                                }
                                ui.painter().text(
                                    pos2(status_x + bar_w + 10.0, status_y + 1.0),
                                    Align2::LEFT_CENTER,
                                    label,
                                    theme::font(11.5),
                                    theme::text_muted(),
                                );
                            } else {
                                let (label, color) = match state {
                                    "done" => (
                                        format!("Готово · {}", crate::timeutil::format_size(row.download_total.max(row.download_received))),
                                        theme::text_muted(),
                                    ),
                                    "failed" => (
                                        if row.download_error.is_empty() {
                                            "Ошибка загрузки".to_owned()
                                        } else {
                                            format!("Ошибка: {}", row.download_error)
                                        },
                                        theme::danger(),
                                    ),
                                    _ => ("Отменено".to_owned(), theme::text_faint()),
                                };
                                let galley = ellipsized(ui.painter(), &label, theme::font(11.5), color, text_w);
                                ui.painter().galley(pos2(status_x, status_y - 8.0), galley, color);
                            }
                            let delete_rect = Rect::from_center_size(
                                pos2(row_rect.right() - 22.0, row_rect.center().y),
                                vec2(28.0, 28.0),
                            );
                            let delete = ui.interact(
                                delete_rect,
                                Id::unique(("waterwolf-library-delete", page, id)),
                                Sense::click(),
                            );
                            if delete.hovered() {
                                ui.painter().rect_filled(delete_rect, CornerRadius::same(6), theme::overlay(24));
                            }
                            ui.painter().text(
                                delete_rect.center(),
                                Align2::CENTER_CENTER,
                                "×",
                                theme::font(13.0),
                                theme::text_muted(),
                            );
                            let mut handled = false;
                            let copy_rect = Rect::from_center_size(
                                pos2(delete_rect.left() - 34.0, row_rect.center().y),
                                vec2(58.0, 26.0),
                            );
                            if library_text_button(ui, copy_rect, Id::unique(("waterwolf-dl-copy", id)), "Ссылка", true) {
                                actions.push(Action::CopyDownloadUrl(id));
                                handled = true;
                            }
                            if state == "done" {
                                let open_rect = Rect::from_center_size(
                                    pos2(copy_rect.left() - 36.0, row_rect.center().y),
                                    vec2(68.0, 26.0),
                                );
                                if library_text_button(ui, open_rect, Id::unique(("waterwolf-dl-open", id)), "Открыть", true) {
                                    actions.push(Action::OpenDownload(id));
                                    handled = true;
                                }
                                let folder_rect = Rect::from_center_size(
                                    pos2(open_rect.left() - 38.0, row_rect.center().y),
                                    vec2(74.0, 26.0),
                                );
                                if library_text_button(ui, folder_rect, Id::unique(("waterwolf-dl-reveal", id)), "В папке", true) {
                                    actions.push(Action::RevealDownload(id));
                                    handled = true;
                                }
                            } else if state == "active" {
                                let cancel_rect = Rect::from_center_size(
                                    pos2(copy_rect.left() - 36.0, row_rect.center().y),
                                    vec2(68.0, 26.0),
                                );
                                if library_text_button(ui, cancel_rect, Id::unique(("waterwolf-dl-cancel", id)), "Отмена", true) {
                                    actions.push(Action::CancelDownload(id));
                                    handled = true;
                                }
                                let pause_rect = Rect::from_center_size(
                                    pos2(cancel_rect.left() - 42.0, row_rect.center().y),
                                    vec2(80.0, 26.0),
                                );
                                let pause_label = if row.download_paused { "Продолжить" } else { "Пауза" };
                                if library_text_button(ui, pause_rect, Id::unique(("waterwolf-dl-pause", id)), pause_label, true) {
                                    if row.download_paused {
                                        actions.push(Action::ResumeDownload(id));
                                    } else {
                                        actions.push(Action::PauseDownload(id));
                                    }
                                    handled = true;
                                }
                            } else {
                                let retry_rect = Rect::from_center_size(
                                    pos2(copy_rect.left() - 40.0, row_rect.center().y),
                                    vec2(78.0, 26.0),
                                );
                                if library_text_button(ui, retry_rect, Id::unique(("waterwolf-dl-retry", id)), "Повторить", true) {
                                    actions.push(Action::RetryDownload(id));
                                    handled = true;
                                }
                            }
                            if delete.clicked() {
                                if state == "active" {
                                    actions.push(Action::CancelDownload(id));
                                } else {
                                    actions.push(Action::RemoveDownload(id));
                                }
                            } else if !handled && resp.clicked() && state == "done" {
                                actions.push(Action::OpenDownload(id));
                            }
                        } else {
                            if !is_bookmarks {
                                ui.painter().text(
                                    pos2(row_rect.right() - 44.0, row_rect.center().y),
                                    Align2::RIGHT_CENTER,
                                    &row.meta,
                                    theme::font(12.0),
                                    theme::text_faint(),
                                );
                            }
                            let delete_rect = Rect::from_center_size(
                                pos2(row_rect.right() - 22.0, row_rect.center().y),
                                vec2(28.0, 28.0),
                            );
                            let delete = ui.interact(
                                delete_rect,
                                Id::unique(("waterwolf-library-delete", page, index)),
                                Sense::click(),
                            );
                            if delete.hovered() {
                                ui.painter().rect_filled(delete_rect, CornerRadius::same(6), theme::overlay(24));
                            }
                            ui.painter().text(
                                delete_rect.center(),
                                Align2::CENTER_CENTER,
                                "×",
                                theme::font(13.0),
                                theme::text_muted(),
                            );
                            let mut handled = false;
                            if is_bookmarks {
                                let edit_rect = Rect::from_center_size(
                                    pos2(delete_rect.left() - 40.0, row_rect.center().y),
                                    vec2(64.0, 26.0),
                                );
                                if library_text_button(ui, edit_rect, Id::unique(("waterwolf-bm-edit", index)), "Изменить", true) {
                                    edit_request = Some(row.bookmark_id.clone());
                                    handled = true;
                                }
                            }
                            if delete.clicked() {
                                if is_bookmarks {
                                    actions.push(Action::RemoveBookmarkById(row.bookmark_id.clone()));
                                } else {
                                    actions.push(Action::RemoveHistoryEntry(row.url.clone()));
                                }
                            } else if !handled && resp.clicked() {
                                if is_bookmarks {
                                    if row.is_folder {
                                        actions.push(Action::SetBookmarkFolder(row.bookmark_id.clone()));
                                    } else {
                                        actions.push(Action::Navigate(row.url.clone()));
                                    }
                                } else {
                                    actions.push(Action::Navigate(row.url.clone()));
                                }
                            }
                        }
                    }
                });
        });
        if is_bookmarks {
            if let Some(dragged) = browser.bookmark_drag.clone() {
                if ctx.input(|i| i.pointer.any_released()) {
                    if let Some((target_id, is_folder, parent, target_index)) = bookmark_drop {
                        if target_id != dragged {
                            if is_folder {
                                actions.push(Action::MoveBookmark {
                                    id: dragged,
                                    parent: target_id,
                                });
                            } else {
                                actions.push(Action::ReorderBookmark {
                                    id: dragged,
                                    parent,
                                    index: target_index,
                                });
                            }
                        }
                    }
                    browser.bookmark_drag = None;
                } else if !ctx.input(|i| i.pointer.primary_down()) {
                    browser.bookmark_drag = None;
                }
            }
        }
        if let Some(id) = edit_request {
            if let Some(bookmark) = browser.store.bookmark_by_id(&id) {
                browser.bookmark_edit = Some(BookmarkEditor::edit(bookmark));
            }
        }
    }

    // Footer status bar
    let footer = Rect::from_min_max(pos2(main_rect.left(), main_rect.bottom() - footer_h), main_rect.max);
    painter.rect_filled(footer, 0.0, theme::footer_bg());
    painter.line_segment(
        [pos2(footer.left(), footer.top() + 0.5), pos2(footer.right(), footer.top() + 0.5)],
        Stroke::new(1.0, theme::border_subtle()),
    );
    painter.text(
        pos2(footer.left() + 16.0, footer.center().y),
        Align2::LEFT_CENTER,
        if needle.is_empty() {
            plural_elements(total_rows)
        } else {
            format!("{} из {}", plural_elements(total_rows), plural_elements_of(rows_total_hint(page, browser)))
        },
        theme::font(11.5),
        theme::text_faint(),
    );

    browser.library_query = query;
}

fn rows_total_hint(page: &str, browser: &Browser) -> usize {
    match page {
        "history" => browser.store.history.len(),
        "bookmarks" => browser.store.bookmarks.len(),
        _ => browser.store.downloads.len(),
    }
}

// ── Extra painter icons ───────────────────────────────────────────────────

fn draw_icon_star(painter: &Painter, c: Pos2, color: Color32, filled: bool) {
    let mut points = Vec::with_capacity(10);
    for i in 0..10 {
        let radius = if i % 2 == 0 { 8.0 } else { 3.6 };
        let angle = -std::f32::consts::FRAC_PI_2 + std::f32::consts::PI * (i as f32) / 5.0;
        points.push(pos2(c.x + radius * angle.cos(), c.y + radius * angle.sin()));
    }
    if filled {
        let mut mesh = egui::Mesh::default();
        for i in 0..10 {
            let a = points[i];
            let b = points[(i + 1) % 10];
            let base = mesh.vertices.len() as u32;
            mesh.colored_vertex(c, color);
            mesh.colored_vertex(a, color);
            mesh.colored_vertex(b, color);
            mesh.add_triangle(base, base + 1, base + 2);
        }
        painter.add(egui::Shape::mesh(mesh));
    } else {
        let mut closed = points;
        closed.push(closed[0]);
        painter.line(closed, Stroke::new(1.5, color));
    }
}

fn draw_icon_history(painter: &Painter, c: Pos2, color: Color32) {
    let stroke = Stroke::new(1.5, color);
    painter.circle_stroke(c, 7.5, stroke);
    painter.line_segment([c, pos2(c.x, c.y - 4.0)], stroke);
    painter.line_segment([c, pos2(c.x + 3.0, c.y + 1.5)], stroke);
}

// ── Settings page (waterwolf://settings) ──────────────────────────────────

fn settings_card<R>(
    ui: &mut Ui,
    title: &str,
    add_contents: impl FnOnce(&mut Ui) -> R,
) -> R {
    egui::Frame::new()
        .fill(theme::surface())
        .stroke(Stroke::new(1.0, theme::hairline()))
        .corner_radius(CornerRadius::same(14))
        .inner_margin(Margin::symmetric(18, 16))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(
                egui::RichText::new(title)
                    .font(theme::font_semibold(15.0))
                    .color(theme::text()),
            );
            ui.add_space(6.0);
            ui.scope(|ui| {
                ui.spacing_mut().item_spacing.y = 4.0;
                add_contents(ui)
            })
            .inner
        })
        .inner
}

fn settings_radio_row(ui: &mut Ui, name: &str, detail: &str, selected: bool) -> bool {
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 28.0), Sense::click());
    if resp.hovered() {
        ui.painter().rect_filled(rect, 0.0, theme::overlay(10));
    }
    let center = pos2(rect.left() + 10.0, rect.center().y);
    ui.painter().circle_stroke(
        center,
        5.0,
        Stroke::new(
            1.0,
            if selected {
                theme::accent()
            } else {
                theme::text_muted()
            },
        ),
    );
    if selected {
        ui.painter().circle_filled(center, 2.5, theme::accent());
    }
    ui.painter().text(
        pos2(rect.left() + 22.0, rect.center().y),
        Align2::LEFT_CENTER,
        name,
        theme::font(12.5),
        theme::text(),
    );
    if !detail.is_empty() {
        let galley = ellipsized(
            ui.painter(),
            detail,
            theme::font(11.0),
            theme::text_faint(),
            (rect.width() - 150.0).max(40.0),
        );
        ui.painter().galley(
            pos2(
                rect.right() - 4.0 - galley.size().x,
                rect.center().y - galley.size().y / 2.0,
            ),
            galley,
            theme::text_faint(),
        );
    }
    resp.clicked()
}

fn settings_toggle_row(ui: &mut Ui, label: &str, detail: &str, value: bool) -> bool {
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 34.0), Sense::click());
    if resp.hovered() {
        ui.painter().rect_filled(rect, 0.0, theme::overlay(10));
    }
    let box_rect = Rect::from_center_size(
        pos2(rect.left() + 8.0, rect.top() + 12.0),
        vec2(13.0, 13.0),
    );
    ui.painter().rect_filled(
        box_rect,
        0.0,
        if value { theme::accent_deep() } else { Color32::TRANSPARENT },
    );
    ui.painter().rect_stroke(
        box_rect,
        0.0,
        Stroke::new(1.0, if value { theme::accent() } else { theme::text_muted() }),
        StrokeKind::Inside,
    );
    if value {
        let c = box_rect.center();
        ui.painter().line_segment(
            [pos2(c.x - 3.0, c.y), pos2(c.x - 0.5, c.y + 2.5)],
            Stroke::new(1.5, Color32::WHITE),
        );
        ui.painter().line_segment(
            [pos2(c.x - 0.5, c.y + 2.5), pos2(c.x + 3.5, c.y - 2.5)],
            Stroke::new(1.5, Color32::WHITE),
        );
    }
    ui.painter().text(
        pos2(rect.left() + 22.0, rect.top() + 12.0),
        Align2::LEFT_CENTER,
        label,
        theme::font(12.5),
        theme::text(),
    );
    if !detail.is_empty() {
        let galley = ellipsized(
            ui.painter(),
            detail,
            theme::font(11.0),
            theme::text_muted(),
            (rect.width() - 28.0).max(40.0),
        );
        ui.painter().galley(
            pos2(rect.left() + 22.0, rect.top() + 26.0 - galley.size().y / 2.0),
            galley,
            theme::text_muted(),
        );
    }
    resp.clicked()
}

fn settings_action_row(ui: &mut Ui, label: &str, value: &str, button: &str, width: f32) -> bool {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 32.0), Sense::hover());
    ui.painter().text(
        pos2(rect.left() + 2.0, rect.center().y),
        Align2::LEFT_CENTER,
        label,
        theme::font(13.0),
        theme::text(),
    );
    let value_galley = ellipsized(
        ui.painter(),
        value,
        theme::font(11.5),
        theme::text_muted(),
        (rect.width() - width - 110.0).max(20.0),
    );
    ui.painter().galley(
        pos2(
            rect.right() - width - 10.0 - value_galley.size().x,
            rect.center().y - value_galley.size().y / 2.0,
        ),
        value_galley,
        theme::text_muted(),
    );
    let btn_rect = Rect::from_min_max(
        pos2(rect.right() - width, rect.top() + 3.0),
        pos2(rect.right(), rect.bottom() - 3.0),
    );
    let btn_resp = ui.interact(btn_rect, ui.scope_id().with(("settings-btn", label)), Sense::click());
    let hovered = btn_resp.hovered();
    if hovered {
        ui.painter().rect_filled(btn_rect, 0.0, theme::overlay(16));
    }
    ui.painter().rect_stroke(
        btn_rect,
        0.0,
        Stroke::new(1.0, theme::border_subtle()),
        StrokeKind::Inside,
    );
    ui.painter().text(
        btn_rect.center(),
        Align2::CENTER_CENTER,
        button,
        theme::font(12.0),
        theme::text(),
    );
    btn_resp.clicked()
}

fn settings_slider_row(ui: &mut Ui, label: &str, value: f32, id: Id) -> Option<f32> {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 34.0), Sense::hover());
    ui.painter().text(
        pos2(rect.left() + 2.0, rect.center().y),
        Align2::LEFT_CENTER,
        label,
        theme::font(13.0),
        theme::text(),
    );
    let pct = format!("{}%", (value * 100.0).round() as i32);
    let slider_rect = Rect::from_min_max(
        pos2(rect.right() - 196.0, rect.top() + 8.0),
        pos2(rect.right() - 56.0, rect.bottom() - 8.0),
    );
    let (changed, resp) = slider_control(ui, slider_rect, id, value);
    let _ = resp.on_hover_text(format!("Громкость: {pct}"));
    ui.painter().text(
        pos2(rect.right() - 2.0, rect.center().y),
        Align2::RIGHT_CENTER,
        pct,
        theme::font(11.5),
        theme::text_muted(),
    );
    changed
}

fn settings_zoom_row(ui: &mut Ui, label: &str, value: f32, id: Id) -> Option<f32> {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 34.0), Sense::hover());
    ui.painter().text(
        pos2(rect.left() + 2.0, rect.center().y),
        Align2::LEFT_CENTER,
        label,
        theme::font(13.0),
        theme::text(),
    );
    let pct = format!("{}%", (value * 100.0).round() as i32);
    let slider_rect = Rect::from_min_max(
        pos2(rect.right() - 196.0, rect.top() + 8.0),
        pos2(rect.right() - 56.0, rect.bottom() - 8.0),
    );
    let normalized = ((value - 0.5) / 1.5).clamp(0.0, 1.0);
    let (changed, resp) = slider_control(ui, slider_rect, id, normalized);
    let _ = resp.on_hover_text(format!("Масштаб страниц: {pct}"));
    ui.painter().text(
        pos2(rect.right() - 2.0, rect.center().y),
        Align2::RIGHT_CENTER,
        pct,
        theme::font(11.5),
        theme::text_muted(),
    );
    changed.map(|value| (0.5 + value * 1.5).clamp(0.5, 2.0))
}

fn shortcut_label(action: &str) -> String {
    if let Some((_, label, _)) = crate::settings::SHORTCUT_ACTIONS
        .iter()
        .find(|(id, _, _)| *id == action)
    {
        return (*label).to_owned();
    }
    match action {
        "new-window" => "Новое окно",
        "new-private-window" => "Новое приватное окно",
        "close-window" => "Закрыть окно",
        "hard-reload" => "Жёсткое обновление",
        "zoom-reset" => "Сбросить масштаб",
        "back" => "Назад",
        "forward" => "Вперёд",
        "home" => "Домой",
        "devtools" => "Инструменты разработчика",
        "fullscreen" => "Полный экран",
        "screenshot" => "Скриншот страницы",
        "view-source" => "Просмотр кода",
        "tab-search" => "Поиск по вкладкам",
        "clear-data" => "Очистить данные",
        "open-file" => "Открыть файл",
        "bookmarks-bar" => "Панель закладок",
        "quit" => "Выход",
        "activate-1" | "activate-2" | "activate-3" | "activate-4" | "activate-5"
        | "activate-6" | "activate-7" | "activate-8" | "activate-9" => {
            return format!("Вкладка {}", &action[action.len() - 1..]);
        },
        other => return other.to_owned(),
    }
    .to_owned()
}

fn settings_nav_item(
    ui: &mut Ui,
    label: &str,
    icon: fn(&Painter, Pos2, Color32),
    selected: bool,
) -> bool {
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 36.0), Sense::click());
    if selected {
        ui.painter().rect_filled(rect, CornerRadius::same(8), theme::overlay(26));
    } else if resp.hovered() {
        ui.painter().rect_filled(rect, CornerRadius::same(8), theme::overlay(12));
    }
    if selected {
        let bar = Rect::from_min_size(
            pos2(rect.left(), rect.center().y - 9.0),
            vec2(3.0, 18.0),
        );
        ui.painter().rect_filled(bar, CornerRadius::same(2), theme::accent());
    }
    icon(
        ui.painter(),
        pos2(rect.left() + 20.0, rect.center().y),
        if selected { theme::accent() } else { theme::text_muted() },
    );
    ui.painter().text(
        pos2(rect.left() + 40.0, rect.center().y),
        Align2::LEFT_CENTER,
        label,
        theme::font(if selected { 13.0 } else { 13.0 }),
        theme::text(),
    );
    resp.clicked()
}

fn draw_settings_page(
    ui: &mut Ui,
    browser: &mut Browser,
    actions: &mut Vec<Action>,
    rect: Rect,
) {
    ui.scope_builder(egui::UiBuilder::new().max_rect(rect), |ui| {
        let painter = ui.painter().clone();
        painter.rect_filled(rect, 0.0, theme::page_bg());
        let max_w = 1120.0_f32.min(rect.width() - 40.0);
        let pad = ((rect.width() - max_w) / 2.0).max(20.0);
        let sidebar_w = 250.0;
        let gap = 28.0;
        let content_w = (max_w - sidebar_w - gap).max(320.0);
        let sidebar_rect = Rect::from_min_size(
            pos2(rect.left() + pad, rect.top() + 22.0),
            vec2(sidebar_w, (rect.height() - 44.0).max(120.0)),
        );
        ui.scope_builder(egui::UiBuilder::new().max_rect(sidebar_rect), |ui| {
            ui.set_width(sidebar_w);
            ui.add_space(4.0);
            egui::Frame::new()
                .fill(theme::bg_omnibox())
                .stroke(Stroke::new(1.0, theme::border_subtle()))
                .corner_radius(CornerRadius::same(8))
                .inner_margin(Margin::symmetric(10, 7))
                .show(ui, |ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut browser.settings_search)
                            .frame(egui::Frame::NONE)
                            .font(theme::font(12.5))
                            .text_color(theme::text())
                            .hint_text("Найти в параметрах")
                            .desired_width(ui.available_width()),
                    );
                });
            ui.add_space(12.0);
            let query_empty = browser.settings_search.trim().is_empty();
            let categories: [(&str, fn(&Painter, Pos2, Color32)); 7] = [
                ("Общие", draw_icon_home),
                ("Дом", draw_icon_star_outline),
                ("Поиск", draw_icon_search),
                ("Приватность и защита", draw_icon_lock),
                ("Пароли и расширения", draw_icon_profile),
                ("Данные и профили", draw_icon_history),
                ("О браузере", draw_icon_globe),
            ];
            let active = browser.settings_tab.min(categories.len() - 1);
            for (index, (name, icon)) in categories.iter().enumerate() {
                if settings_nav_item(ui, name, *icon, query_empty && active == index) {
                    browser.settings_tab = index;
                    browser.settings_search.clear();
                }
            }
            ui.add_space(16.0);
            ui.label(
                egui::RichText::new(format!("Waterwolf Sonnet {}", crate::VERSION))
                    .font(theme::font(11.0))
                    .color(theme::text_faint()),
            );
        });
        let content_rect = Rect::from_min_size(
            pos2(sidebar_rect.right() + gap, rect.top()),
            vec2(content_w, rect.height()),
        );
        ui.scope_builder(egui::UiBuilder::new().max_rect(content_rect), |ui| {
            egui::ScrollArea::vertical()
                .id_salt("waterwolf-settings-scroll")
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    ui.set_width(content_w);
                    ui.add_space(22.0);
                    let query = browser.settings_search.trim().to_lowercase();
                    let query_empty = query.is_empty();
                    let active = browser.settings_tab.min(6);
                    let heading = if query_empty {
                        ["Общие", "Дом", "Поиск", "Приватность и защита", "Пароли и расширения", "Данные и профили", "О браузере"][active]
                    } else {
                        "Результаты поиска"
                    };
                    ui.label(
                        egui::RichText::new(heading)
                            .font(theme::font_display(22.0))
                            .color(theme::text()),
                    );
                    ui.add_space(12.0);
                    let mut any_shown = false;
                    if (query_empty && active == 0) || (!query_empty && "оформление".contains(query.as_str())) {
                        any_shown = true;
                                    settings_card(ui, "Оформление", |ui| {
                                        let current_preset = if browser.settings.theme_preset.is_empty() {
                                            if browser.settings.light_theme { "light" } else { "dark" }
                                        } else {
                                            browser.settings.theme_preset.as_str()
                                        };
                                        for (preset, name, detail) in [
                                            ("dark", "Тёмная", "сталь и ледяной синий"),
                                            ("light", "Светлая", "светлый интерфейс"),
                                            ("high_contrast", "Высокий контраст", "чёрный фон, яркие границы"),
                                            ("sepia", "Сепия", "тёплые бумажные тона"),
                                        ] {
                                            if settings_radio_row(
                                                ui,
                                                name,
                                                detail,
                                                current_preset == preset,
                                            ) {
                                                actions.push(Action::SetThemePreset(preset.to_owned()));
                                            }
                                        }
                                        ui.add_space(4.0);
                                        ui.label(
                                            egui::RichText::new("Масштаб интерфейса")
                                                .font(theme::font(12.0))
                                                .color(theme::text_muted()),
                                        );
                                        for (scale, name) in [
                                            (0.75f32, "75%"),
                                            (1.0, "100%"),
                                            (1.25, "125%"),
                                            (1.5, "150%"),
                                        ] {
                                            if settings_radio_row(
                                                ui,
                                                name,
                                                "",
                                                (browser.settings.ui_scale - scale).abs() < 0.02,
                                            ) {
                                                actions.push(Action::SetUiScale(scale));
                                            }
                                        }
                                        ui.add_space(4.0);
                                        if settings_toggle_row(
                                            ui,
                                            "Уменьшить анимации",
                                            "Меньше плавных переходов и анимаций интерфейса",
                                            browser.settings.reduced_motion,
                                        ) {
                                            actions.push(Action::SetReducedMotion(
                                                !browser.settings.reduced_motion,
                                            ));
                                        }
                                        if settings_toggle_row(
                                            ui,
                                            "Режим каретки",
                                            "Перемещать текстовый курсор по странице клавиатурой (F7)",
                                            browser.settings.caret_browsing,
                                        ) {
                                            actions.push(Action::ToggleCaretBrowsing);
                                        }
                                        if settings_toggle_row(
                                            ui,
                                            "Панель закладок",
                                            "Показывать панель закладок под адресной строкой",
                                            browser.settings.show_bookmarks_bar,
                                        ) {
                                            actions.push(Action::SetShowBookmarksBar(
                                                !browser.settings.show_bookmarks_bar,
                                            ));
                                        }
                                        if settings_toggle_row(
                                            ui,
                                            "Автовысокий контраст",
                                            "Переключать тему на высококонтрастную при включённом режиме Windows",
                                            browser.settings.auto_high_contrast,
                                        ) {
                                            actions.push(Action::SetAutoHighContrast(!browser.settings.auto_high_contrast));
                                        }
                                        if settings_toggle_row(
                                            ui,
                                            "Мышиные жесты",
                                            "Правая кнопка + движение: влево — назад, вправо — вперёд, вверх — новая вкладка, вниз — обновить",
                                            browser.settings.mouse_gestures,
                                        ) {
                                            actions.push(Action::SetMouseGestures(!browser.settings.mouse_gestures));
                                        }
                                        ui.label(
                                            egui::RichText::new(r"Масштаб интерфейса для монитора (например: current 125 или \\.\DISPLAY1 125; 100 — сброс)")
                                                .font(theme::font(11.5))
                                                .color(theme::text_muted()),
                                        );
                                        ui.horizontal(|ui| {
                                            let edit_w = (ui.available_width() - 96.0).max(100.0);
                                            ui.add(
                                                egui::TextEdit::singleline(&mut browser.settings_monitor_scale_input)
                                                    .font(theme::font(12.5))
                                                    .text_color(theme::text())
                                                    .hint_text("current 125")
                                                    .desired_width(edit_w),
                                            );
                                            if text_button(ui, "Применить", 86.0) {
                                                let text = browser.settings_monitor_scale_input.trim().to_owned();
                                                if let Some((monitor, percent)) = text.rsplit_once(char::is_whitespace) {
                                                    if let Ok(percent) = percent.trim_end_matches('%').parse::<u32>() {
                                                        let monitor = if monitor.trim().is_empty() { "current".to_owned() } else { monitor.trim().to_owned() };
                                                        actions.push(Action::SetMonitorScale { monitor, percent });
                                                    }
                                                }
                                            }
                                        });
                                        for item in browser.settings.monitor_scales.clone() {
                                            ui.horizontal(|ui| {
                                                internal_muted(ui, &format!("{} — {}%", item.monitor, item.scale));
                                                if text_button(ui, "Сброс", 64.0) {
                                                    actions.push(Action::SetMonitorScale { monitor: item.monitor.clone(), percent: 100 });
                                                }
                                            });
                                        }
                                    });
                        ui.add_space(12.0);
                    }
                    if (query_empty && active == 0) || (!query_empty && "страница".contains(query.as_str())) {
                        any_shown = true;
                                    settings_card(ui, "Страница", |ui| {
                                        if let Some(value) = settings_zoom_row(
                                            ui,
                                            "Масштаб по умолчанию",
                                            browser.settings.default_zoom,
                                            Id::unique("waterwolf-settings-zoom"),
                                        ) {
                                            actions.push(Action::SetDefaultZoom(value));
                                        }
                                        if settings_toggle_row(
                                            ui,
                                            "JavaScript",
                                            "Скрипты на страницах; изменение применится после перезагрузки",
                                            browser.settings.javascript_enabled,
                                        ) {
                                            actions.push(Action::SetJavascriptEnabled(
                                                !browser.settings.javascript_enabled,
                                            ));
                                        }
                                        if settings_toggle_row(
                                            ui,
                                            "Контекстное меню страниц",
                                            "Стандартное меню Chromium по правому клику",
                                            browser.settings.context_menu_enabled,
                                        ) {
                                            actions.push(Action::SetContextMenuEnabled(
                                                !browser.settings.context_menu_enabled,
                                            ));
                                        }
                                        if settings_toggle_row(
                                            ui,
                                            "Автозаполнение форм",
                                            "Подсказки имён, адресов, email и телефонов",
                                            browser.settings.autofill_enabled,
                                        ) {
                                            actions.push(Action::SetAutofillEnabled(
                                                !browser.settings.autofill_enabled,
                                            ));
                                        }
                                        if settings_toggle_row(
                                            ui,
                                            "Сохранять пароли",
                                            "Предлагать сохранить пароль в WebView2",
                                            browser.settings.password_save,
                                        ) {
                                            actions.push(Action::SetPasswordSave(
                                                !browser.settings.password_save,
                                            ));
                                        }
                                    });
                        ui.add_space(12.0);
                    }
                    if (query_empty && active == 0) || (!query_empty && "шрифты и словарь".contains(query.as_str())) {
                        any_shown = true;
                                    settings_card(ui, "Шрифты и словарь", |ui| {
                                        ui.label(
                                            egui::RichText::new("Свой шрифт страниц (например, Segoe UI)")
                                                .font(theme::font(11.5))
                                                .color(theme::text_muted()),
                                        );
                                        ui.horizontal(|ui| {
                                            let edit_w = (ui.available_width() - 96.0).max(100.0);
                                            ui.add(
                                                egui::TextEdit::singleline(&mut browser.settings_font_family_input)
                                                    .font(theme::font(12.5))
                                                    .text_color(theme::text())
                                                    .hint_text("по умолчанию")
                                                    .desired_width(edit_w),
                                            );
                                            if text_button(ui, "Сохранить", 86.0) {
                                                actions.push(Action::SetFontFamily(
                                                    browser.settings_font_family_input.clone(),
                                                ));
                                            }
                                        });
                                        ui.label(
                                            egui::RichText::new("Минимальный размер шрифта, px (0 — выкл.)")
                                                .font(theme::font(11.5))
                                                .color(theme::text_muted()),
                                        );
                                        ui.horizontal(|ui| {
                                            let edit_w = (ui.available_width() - 96.0).max(100.0);
                                            ui.add(
                                                egui::TextEdit::singleline(&mut browser.settings_min_font_input)
                                                    .font(theme::font(12.5))
                                                    .text_color(theme::text())
                                                    .hint_text("0")
                                                    .desired_width(edit_w),
                                            );
                                            if text_button(ui, "Применить", 86.0) {
                                                let size = browser.settings_min_font_input.trim().parse::<u32>().unwrap_or(0).min(72);
                                                actions.push(Action::SetMinFontSize(size));
                                            }
                                        });
                                        ui.label(
                                            egui::RichText::new("Языки проверки орфографии (через запятую, например ru-RU,en-US)")
                                                .font(theme::font(11.5))
                                                .color(theme::text_muted()),
                                        );
                                        ui.horizontal(|ui| {
                                            let edit_w = (ui.available_width() - 96.0).max(100.0);
                                            ui.add(
                                                egui::TextEdit::singleline(&mut browser.settings_spellcheck_input)
                                                    .font(theme::font(12.5))
                                                    .text_color(theme::text())
                                                    .hint_text("ru-RU, en-US")
                                                    .desired_width(edit_w),
                                            );
                                            if text_button(ui, "Сохранить", 86.0) {
                                                actions.push(Action::SetSpellcheckLanguages(
                                                    browser.settings_spellcheck_input.clone(),
                                                ));
                                            }
                                        });
                                        ui.label(
                                            egui::RichText::new("Свой словарь (слова через запятую или с новой строки)")
                                                .font(theme::font(11.5))
                                                .color(theme::text_muted()),
                                        );
                                        ui.add(
                                            egui::TextEdit::multiline(&mut browser.settings_dictionary_input)
                                                .font(theme::font(11.5))
                                                .text_color(theme::text())
                                                .hint_text("Waterwolf, словo1, слово2")
                                                .desired_rows(2)
                                                .desired_width(f32::INFINITY),
                                        );
                                        if text_button(ui, "Сохранить словарь", 170.0) {
                                            actions.push(Action::SetCustomDictionary(
                                                browser.settings_dictionary_input.clone(),
                                            ));
                                        }
                                    });
                        ui.add_space(12.0);
                    }
                    if (query_empty && active == 0) || (!query_empty && "шрифты и язык страниц".contains(query.as_str())) {
                        any_shown = true;
                                    settings_card(ui, "Шрифты и язык страниц", |ui| {
                                        ui.label(
                                            egui::RichText::new("Шрифт страниц")
                                                .font(theme::font(12.0))
                                                .color(theme::text_muted()),
                                        );
                                        for (code, name) in crate::settings::PAGE_FONTS {
                                            if settings_radio_row(
                                                ui,
                                                name,
                                                "",
                                                browser.settings.page_font == code,
                                            ) {
                                                actions.push(Action::SetPageFont(code.to_owned()));
                                            }
                                        }
                                        ui.add_space(4.0);
                                        ui.label(
                                            egui::RichText::new("Базовый размер шрифта")
                                                .font(theme::font(12.0))
                                                .color(theme::text_muted()),
                                        );
                                        for (size, name) in [
                                            (0u32, "Как на сайте"),
                                            (14u32, "14 px"),
                                            (16u32, "16 px"),
                                            (18u32, "18 px"),
                                            (20u32, "20 px"),
                                        ] {
                                            if settings_radio_row(
                                                ui,
                                                name,
                                                "",
                                                browser.settings.page_font_size == size,
                                            ) {
                                                actions.push(Action::SetPageFontSize(size));
                                            }
                                        }
                                        ui.add_space(4.0);
                                        ui.label(
                                            egui::RichText::new("Язык страниц (Accept-Language)")
                                                .font(theme::font(12.0))
                                                .color(theme::text_muted()),
                                        );
                                        for (code, name) in crate::settings::PAGE_LANGUAGES {
                                            if settings_radio_row(
                                                ui,
                                                name,
                                                code,
                                                browser.settings.page_language == code,
                                            ) {
                                                actions.push(Action::SetPageLanguage(code.to_owned()));
                                            }
                                        }
                                        ui.add_space(4.0);
                                        if settings_toggle_row(
                                            ui,
                                            "Тёмная тема для сайтов",
                                            "Принудительно затемнять страницы без своей тёмной темы",
                                            browser.settings.force_dark_mode,
                                        ) {
                                            actions.push(Action::SetForceDarkMode(
                                                !browser.settings.force_dark_mode,
                                            ));
                                        }
                                        if settings_toggle_row(
                                            ui,
                                            "Проверка орфографии",
                                            "Включает spellcheck в полях ввода (IME работает нативно в WebView2)",
                                            browser.settings.spellcheck_enabled,
                                        ) {
                                            actions.push(Action::SetSpellcheckEnabled(
                                                !browser.settings.spellcheck_enabled,
                                            ));
                                        }
                                    });
                        ui.add_space(12.0);
                    }
                    if (query_empty && active == 0) || (!query_empty && "перевод страниц".contains(query.as_str())) {
                        any_shown = true;
                                    settings_card(ui, "Перевод страниц", |ui| {
                                        ui.label(
                                            egui::RichText::new("Язык перевода по умолчанию (пункт меню «Перевести на …»)")
                                                .font(theme::font(11.5))
                                                .color(theme::text_muted()),
                                        );
                                        for (code, name) in [
                                            ("ru", "Русский"),
                                            ("en", "English"),
                                        ] {
                                            if settings_radio_row(
                                                ui,
                                                name,
                                                code,
                                                browser.settings.translate_language == code,
                                            ) {
                                                actions.push(Action::SetTranslateLanguage(code.to_owned()));
                                            }
                                        }
                                        ui.label(
                                            egui::RichText::new("Перевод выполняется через публичный endpoint Google Translate без отправки cookie и данных входа.")
                                                .font(theme::font(10.5))
                                                .color(theme::text_faint()),
                                        );
                                    });
                        ui.add_space(12.0);
                    }
                    if (query_empty && active == 0) || (!query_empty && "вкладки".contains(query.as_str())) {
                        any_shown = true;
                                    settings_card(ui, "Вкладки", |ui| {
                                        if settings_toggle_row(
                                            ui,
                                            "Вкладки слева",
                                            "Вертикальная панель как в Firefox",
                                            browser.settings.vertical_tabs,
                                        ) {
                                            actions.push(Action::SetVerticalTabs(
                                                !browser.settings.vertical_tabs,
                                            ));
                                        }
                                        if settings_toggle_row(
                                            ui,
                                            "Ссылки в текущей вкладке",
                                            "target=_blank и window.open не плодят вкладки",
                                            browser.settings.open_new_in_current,
                                        ) {
                                            actions.push(Action::SetOpenNewInCurrent(
                                                !browser.settings.open_new_in_current,
                                            ));
                                        }
                                        if settings_toggle_row(
                                            ui,
                                            "Восстанавливать сессию",
                                            "Открывать вкладки прошлого запуска",
                                            browser.settings.restore_session,
                                        ) {
                                            actions.push(Action::SetRestoreSession(
                                                !browser.settings.restore_session,
                                            ));
                                        }
                                        ui.add_space(4.0);
                                        ui.label(
                                            egui::RichText::new("Группы вкладок")
                                                .font(theme::font(11.5))
                                                .color(theme::text_muted()),
                                        );
                                        for group in browser.settings.tab_groups.clone() {
                                            ui.horizontal(|ui| {
                                                ui.label(
                                                    egui::RichText::new(format!("{} · {}", group.name, group.color))
                                                        .font(theme::font(12.0))
                                                        .color(theme::text()),
                                                );
                                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                                    if text_button(ui, "Удалить", 68.0) {
                                                        actions.push(Action::RemoveTabGroup(group.name.clone()));
                                                    }
                                                    if text_button(
                                                        ui,
                                                        if group.collapsed { "Развернуть" } else { "Свернуть" },
                                                        86.0,
                                                    ) {
                                                        actions.push(Action::SetTabGroupCollapsed {
                                                            name: group.name.clone(),
                                                            collapsed: !group.collapsed,
                                                        });
                                                    }
                                                });
                                            });
                                        }
                                        ui.horizontal(|ui| {
                                            internal_input(ui, &mut browser.settings_tab_group_input, "Название группы", 140.0);
                                            internal_input(ui, &mut browser.settings_tab_group_color_input, "#4da3ff", 80.0);
                                            if text_button(ui, "Создать", 78.0)
                                                && !browser.settings_tab_group_input.trim().is_empty()
                                            {
                                                actions.push(Action::AddTabGroup {
                                                    name: browser.settings_tab_group_input.clone(),
                                                    color: browser.settings_tab_group_color_input.clone(),
                                                });
                                                browser.settings_tab_group_input.clear();
                                                browser.settings_tab_group_color_input.clear();
                                            }
                                        });
                                    });
                        ui.add_space(12.0);
                    }
                    if (query_empty && active == 0) || (!query_empty && "звук".contains(query.as_str())) {
                        any_shown = true;
                                    settings_card(ui, "Звук", |ui| {
                                        if let Some(value) = settings_slider_row(
                                            ui,
                                            "Громкость браузера",
                                            browser.settings.volume,
                                            Id::unique("waterwolf-settings-volume"),
                                        ) {
                                            actions.push(Action::SetVolume(value));
                                        }
                                        ui.label(
                                            egui::RichText::new(
                                                "Работает на YouTube, Shorts, TikTok и любых сайтах — общий ползунок в панели сверху.",
                                            )
                                            .font(theme::font(11.0))
                                            .color(theme::text_muted()),
                                        );
                                    });
                        ui.add_space(12.0);
                    }
                    if (query_empty && active == 0) || (!query_empty && "загрузки".contains(query.as_str())) {
                        any_shown = true;
                                    settings_card(ui, "Загрузки", |ui| {
                                        ui.label(
                                            egui::RichText::new(
                                                "Папка для скачиваемых файлов; пусто — системная «Загрузки».",
                                            )
                                            .font(theme::font(11.0))
                                            .color(theme::text_muted()),
                                        );
                                        ui.add_space(5.0);
                                        ui.horizontal(|ui| {
                                            let buttons = if browser.settings.download_folder.is_empty() {
                                                96.0
                                            } else {
                                                180.0
                                            };
                                            let edit_w = (ui.available_width() - buttons).max(100.0);
                                            ui.add(
                                                egui::TextEdit::singleline(
                                                    &mut browser.settings_download_input,
                                                )
                                                .font(theme::font(12.5))
                                                .align(Align2::LEFT_CENTER)
                                                .text_color(theme::text())
                                                .hint_text("C:\\Users\\…\\Downloads")
                                                .desired_width(edit_w),
                                            );
                                            if text_button(ui, "Сохранить", 86.0) {
                                                actions.push(Action::SetDownloadFolder(
                                                    browser.settings_download_input.clone(),
                                                ));
                                            }
                                            if !browser.settings.download_folder.is_empty()
                                                && text_button(ui, "Сброс", 76.0)
                                            {
                                                browser.settings_download_input.clear();
                                                actions.push(Action::SetDownloadFolder(String::new()));
                                            }
                                        });
                                        if settings_toggle_row(
                                            ui,
                                            "Спрашивать, куда сохранять",
                                            "Показывать диалог выбора файла для каждой загрузки",
                                            browser.settings.ask_where_to_save,
                                        ) {
                                            actions.push(Action::SetAskWhereToSave(
                                                !browser.settings.ask_where_to_save,
                                            ));
                                        }
                                        ui.horizontal(|ui| {
                                            if text_button(ui, "Приостановить очередь", 180.0) {
                                                actions.push(Action::PauseAllDownloads);
                                            }
                                            if text_button(ui, "Возобновить очередь", 180.0) {
                                                actions.push(Action::ResumeAllDownloads);
                                            }
                                        });
                                        ui.label(
                                            egui::RichText::new("Расписание загрузок: не начинать новые загрузки раньше времени HH:MM (пусто — всегда)")
                                                .font(theme::font(11.5))
                                                .color(theme::text_muted()),
                                        );
                                        ui.horizontal(|ui| {
                                            let edit_w = (ui.available_width() - 190.0).max(100.0);
                                            ui.add(
                                                egui::TextEdit::singleline(&mut browser.settings_download_schedule_input)
                                                    .font(theme::font(12.5))
                                                    .text_color(theme::text())
                                                    .hint_text("09:00")
                                                    .desired_width(edit_w),
                                            );
                                            if text_button(ui, "Сохранить", 86.0) {
                                                let start = browser.settings_download_schedule_input.trim().to_owned();
                                                actions.push(Action::SetDownloadSchedule {
                                                    enabled: !start.is_empty(),
                                                    start,
                                                });
                                            }
                                            if !browser.settings.download_schedule_start.is_empty() && text_button(ui, "Сброс", 72.0) {
                                                browser.settings_download_schedule_input.clear();
                                                actions.push(Action::SetDownloadSchedule { enabled: false, start: String::new() });
                                            }
                                        });
                                        ui.label(
                                            egui::RichText::new("Автоматически открывать загрузки с MIME-типами (через запятую)")
                                                .font(theme::font(11.5))
                                                .color(theme::text_muted()),
                                        );
                                        ui.horizontal(|ui| {
                                            let edit_w = (ui.available_width() - 96.0).max(100.0);
                                            ui.add(
                                                egui::TextEdit::singleline(&mut browser.settings_download_mime_input)
                                                    .font(theme::font(12.5))
                                                    .text_color(theme::text())
                                                    .hint_text("application/pdf, image/png")
                                                    .desired_width(edit_w),
                                            );
                                            if text_button(ui, "Сохранить", 86.0) {
                                                actions.push(Action::SetDownloadMimeOpen(browser.settings_download_mime_input.clone()));
                                            }
                                        });
                                    });
                        ui.add_space(12.0);
                    }
                    if (query_empty && active == 0) || (!query_empty && "сочетания клавиш".contains(query.as_str())) {
                        any_shown = true;
                                    settings_card(ui, "Сочетания клавиш", |ui| {
                                        internal_muted(
                                            ui,
                                            "Нажмите «Изменить» и введите сочетание (например Ctrl+Shift+Y) или none, чтобы отключить действие.",
                                        );
                                        for action in crate::shortcuts::all_actions() {
                                            let spec = crate::shortcuts::effective_spec(&browser.settings, action)
                                                .unwrap_or_else(|| "не задано".to_owned());
                                            ui.horizontal(|ui| {
                                                ui.label(
                                                    egui::RichText::new(shortcut_label(action))
                                                        .font(theme::font(12.0))
                                                        .color(theme::text()),
                                                );
                                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                                    if text_button(ui, "Изменить", 74.0) {
                                                        browser.shortcut_edit_action = Some(action.to_owned());
                                                        browser.shortcut_edit_keys = spec.clone();
                                                    }
                                                    ui.label(
                                                        egui::RichText::new(&spec)
                                                            .font(theme::font(11.5))
                                                            .color(theme::text_muted()),
                                                    );
                                                });
                                            });
                                            if browser.shortcut_edit_action.as_deref() == Some(action) {
                                                ui.horizontal(|ui| {
                                                    internal_input(ui, &mut browser.shortcut_edit_keys, "Ctrl+Shift+Y", 140.0);
                                                    if text_button(ui, "Сохранить", 80.0) {
                                                        actions.push(Action::SetShortcut {
                                                            action: action.to_owned(),
                                                            keys: browser.shortcut_edit_keys.clone(),
                                                        });
                                                    }
                                                    if text_button(ui, "Отмена", 70.0) {
                                                        browser.shortcut_edit_action = None;
                                                    }
                                                });
                                            }
                                        }
                                        ui.add_space(4.0);
                                        if text_button(ui, "Сбросить все сочетания", 200.0) {
                                            actions.push(Action::ResetShortcuts);
                                        }
                                    });
                        ui.add_space(12.0);
                    }
                    if (query_empty && active == 0) || (!query_empty && "производительность".contains(query.as_str())) {
                        any_shown = true;
                                    settings_card(ui, "Производительность", |ui| {
                                        ui.label(
                                            egui::RichText::new(
                                                "Бюджет памяти: при превышении неактивные вкладки выгружаются из RAM и восстанавливаются при выборе.",
                                            )
                                            .font(theme::font(11.0))
                                            .color(theme::text_muted()),
                                        );
                                        for (mb, name) in [
                                            (384u32, "384 МБ"),
                                            (512u32, "512 МБ (по умолчанию)"),
                                            (768u32, "768 МБ"),
                                            (1024u32, "1 ГБ"),
                                            (2048u32, "2 ГБ"),
                                            (0u32, "Без ограничения"),
                                        ] {
                                            if settings_radio_row(
                                                ui,
                                                name,
                                                "",
                                                browser.settings.memory_budget_mb == mb,
                                            ) {
                                                actions.push(Action::SetMemoryBudget(mb));
                                            }
                                        }
                                    });
                        ui.add_space(12.0);
                    }
                    if (query_empty && active == 1) || (!query_empty && "домашняя страница".contains(query.as_str())) {
                        any_shown = true;
                                    settings_card(ui, "Домашняя страница", |ui| {
                                        ui.label(
                                            egui::RichText::new(
                                                "Кнопка «Домой» открывает этот адрес; пусто — стартовая Waterwolf.",
                                            )
                                            .font(theme::font(11.0))
                                            .color(theme::text_muted()),
                                        );
                                        ui.add_space(5.0);
                                        ui.horizontal(|ui| {
                                            let buttons = if browser.settings.homepage.is_empty() {
                                                96.0
                                            } else {
                                                180.0
                                            };
                                            let edit_w = (ui.available_width() - buttons).max(100.0);
                                            ui.add(
                                                egui::TextEdit::singleline(
                                                    &mut browser.settings_home_input,
                                                )
                                                .font(theme::font(12.5))
                                                .align(Align2::LEFT_CENTER)
                                                .text_color(theme::text())
                                                .hint_text("https://…")
                                                .desired_width(edit_w),
                                            );
                                            if text_button(ui, "Сохранить", 86.0) {
                                                actions.push(Action::SetHomepage(
                                                    browser.settings_home_input.clone(),
                                                ));
                                            }
                                            if !browser.settings.homepage.is_empty()
                                                && text_button(ui, "Сброс", 76.0)
                                            {
                                                browser.settings_home_input.clear();
                                                actions.push(Action::SetHomepage(String::new()));
                                            }
                                        });
                                    });
                        ui.add_space(12.0);
                    }
                    if (query_empty && active == 1) || (!query_empty && "запуск и новая вкладка".contains(query.as_str())) {
                        any_shown = true;
                                    settings_card(ui, "Запуск и новая вкладка", |ui| {
                                        for (mode, name, detail) in [
                                            ("restore", "Восстанавливать сессию", "открывать вкладки прошлого запуска"),
                                            ("home", "Открывать домашнюю", "переходить на домашнюю страницу"),
                                            ("start", "Стартовая страница", "новая вкладка Waterwolf"),
                                        ] {
                                            let selected = if browser.settings.startup_mode.is_empty() {
                                                mode == "restore" && browser.settings.restore_session || mode == "start"
                                            } else {
                                                browser.settings.startup_mode == mode
                                            };
                                            if settings_radio_row(ui, name, detail, selected) {
                                                actions.push(Action::SetStartupMode(mode.to_owned()));
                                            }
                                        }
                                        ui.add_space(4.0);
                                        ui.label(
                                            egui::RichText::new("Адрес новой вкладки (пусто — стартовая Waterwolf)")
                                                .font(theme::font(11.5))
                                                .color(theme::text_muted()),
                                        );
                                        ui.horizontal(|ui| {
                                            let edit_w = (ui.available_width() - 96.0).max(100.0);
                                            ui.add(
                                                egui::TextEdit::singleline(&mut browser.settings_newtab_input)
                                                    .font(theme::font(12.5))
                                                    .text_color(theme::text())
                                                    .hint_text("https://…")
                                                    .desired_width(edit_w),
                                            );
                                            if text_button(ui, "Сохранить", 86.0) {
                                                actions.push(Action::SetNewtabUrl(
                                                    browser.settings_newtab_input.clone(),
                                                ));
                                            }
                                        });
                                        ui.label(
                                            egui::RichText::new("Картина на стартовой")
                                                .font(theme::font(11.5))
                                                .color(theme::text_muted()),
                                        );
                                        let current_wallpaper = browser.settings.newtab_wallpaper.trim().to_ascii_lowercase();
                                        let selected_wallpaper = if current_wallpaper.is_empty() { "lone" } else { current_wallpaper.as_str() };
                                        for (value, title) in [
                                            ("lone", "Одинокий волк"),
                                            ("moon", "Погоня при луне"),
                                            ("steppe", "Тройка в степи"),
                                            ("none", "Без картины"),
                                        ] {
                                            if settings_radio_row(ui, title, "", selected_wallpaper == value) {
                                                actions.push(Action::SetNewtabWallpaper(value.to_owned()));
                                                browser.settings_wallpaper_input = value.to_owned();
                                            }
                                        }
                                        ui.label(
                                            egui::RichText::new("Своя картина (путь к изображению)")
                                                .font(theme::font(11.5))
                                                .color(theme::text_muted()),
                                        );
                                        ui.horizontal(|ui| {
                                            let edit_w = (ui.available_width() - 190.0).max(100.0);
                                            ui.add(
                                                egui::TextEdit::singleline(&mut browser.settings_wallpaper_input)
                                                    .font(theme::font(12.5))
                                                    .text_color(theme::text())
                                                    .hint_text(r"C:\Pictures\wallpaper.jpg")
                                                    .desired_width(edit_w),
                                            );
                                            if text_button(ui, "Выбрать", 86.0) {
                                                actions.push(Action::PickNewtabWallpaper);
                                            }
                                            if text_button(ui, "Применить", 86.0) {
                                                actions.push(Action::SetNewtabWallpaper(
                                                    browser.settings_wallpaper_input.clone(),
                                                ));
                                            }
                                        });
                                        ui.label(
                                            egui::RichText::new("Автоматически открывать файлы после загрузки (расширения через запятую, например pdf,zip)")
                                                .font(theme::font(11.5))
                                                .color(theme::text_muted()),
                                        );
                                        ui.horizontal(|ui| {
                                            let edit_w = (ui.available_width() - 96.0).max(100.0);
                                            ui.add(
                                                egui::TextEdit::singleline(&mut browser.settings_auto_open_input)
                                                    .font(theme::font(12.5))
                                                    .text_color(theme::text())
                                                    .hint_text("pdf, zip")
                                                    .desired_width(edit_w),
                                            );
                                            if text_button(ui, "Сохранить", 86.0) {
                                                actions.push(Action::SetAutoOpenDownloads(
                                                    browser.settings_auto_open_input.clone(),
                                                ));
                                            }
                                        });
                                    });
                        ui.add_space(12.0);
                    }
                    if (query_empty && active == 2) || (!query_empty && "поиск в интернете".contains(query.as_str())) {
                        any_shown = true;
                                    settings_card(ui, "Поиск в интернете", |ui| {
                                        for engine in crate::settings::SEARCH_ENGINES {
                                            let selected =
                                                browser.settings.search_template == engine.template;
                                            if settings_radio_row(
                                                ui,
                                                engine.name,
                                                engine.template,
                                                selected,
                                            ) {
                                                actions.push(Action::SetSearchEngine {
                                                    template: engine.template.to_owned(),
                                                    name: engine.name.to_owned(),
                                                });
                                            }
                                        }
                                        let custom_selected = !crate::settings::SEARCH_ENGINES
                                            .iter()
                                            .any(|engine| {
                                                engine.template == browser.settings.search_template
                                            });
                                        ui.add_space(4.0);
                                        ui.horizontal(|ui| {
                                            let edit_w = (ui.available_width() - 104.0).max(120.0);
                                            ui.add(
                                                egui::TextEdit::singleline(
                                                    &mut browser.settings_search_input,
                                                )
                                                .font(theme::font(12.5))
                                                .align(Align2::LEFT_CENTER)
                                                .text_color(theme::text())
                                                .hint_text(if custom_selected {
                                                    "Свой шаблон (активен)"
                                                } else {
                                                    "Свой шаблон с %s"
                                                })
                                                .desired_width(edit_w),
                                            );
                                            if text_button(ui, "Применить", 90.0)
                                                && !browser.settings_search_input.trim().is_empty()
                                            {
                                                actions.push(Action::SetSearchEngine {
                                                    template: browser.settings_search_input.clone(),
                                                    name: "поиск".to_owned(),
                                                });
                                            }
                                        });
                                    });
                        ui.add_space(12.0);
                    }
                    if (query_empty && active == 2) || (!query_empty && "поиск и омнибокс".contains(query.as_str())) {
                        any_shown = true;
                                    settings_card(ui, "Поиск и омнибокс", |ui| {
                                        let engines = browser.settings.custom_search_engines.clone();
                                        ui.label(
                                            egui::RichText::new("Дополнительные поисковики с ключевым словом (например @yt)")
                                                .font(theme::font(11.5))
                                                .color(theme::text_muted()),
                                        );
                                        for (index, engine) in engines.iter().enumerate() {
                                            ui.horizontal(|ui| {
                                                let keyword = if engine.keyword.is_empty() {
                                                    String::new()
                                                } else {
                                                    format!("@{} ", engine.keyword)
                                                };
                                                ui.label(
                                                    egui::RichText::new(format!("{}{}", keyword, engine.name))
                                                        .font(theme::font(12.0))
                                                        .color(theme::text()),
                                                );
                                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                                    if text_button(ui, "Удалить", 68.0) {
                                                        actions.push(Action::RemoveCustomSearchEngine(index));
                                                    }
                                                    if text_button(ui, "Изменить", 72.0) {
                                                        browser.settings_engine_edit_index = Some(index);
                                                        browser.settings_engine_name_input = engine.name.clone();
                                                        browser.settings_engine_keyword_input = engine.keyword.clone();
                                                        browser.settings_engine_template_input = engine.template.clone();
                                                        browser.settings_engine_suggest_input = engine.suggest_template.clone();
                                                    }
                                                });
                                            });
                                            if browser.settings_engine_edit_index == Some(index) {
                                                ui.horizontal(|ui| {
                                                    internal_input(ui, &mut browser.settings_engine_name_input, "Название", 100.0);
                                                    internal_input(ui, &mut browser.settings_engine_keyword_input, "@yt", 56.0);
                                                    internal_input(ui, &mut browser.settings_engine_template_input, "https://…?q=%s", 170.0);
                                                });
                                                ui.horizontal(|ui| {
                                                    internal_input(ui, &mut browser.settings_engine_suggest_input, "URL подсказок с %s (необяз.)", 220.0);
                                                    if text_button(ui, "Сохранить", 82.0) {
                                                        actions.push(Action::UpdateCustomSearchEngine {
                                                            index,
                                                            name: browser.settings_engine_name_input.clone(),
                                                            keyword: browser.settings_engine_keyword_input.clone(),
                                                            template: browser.settings_engine_template_input.clone(),
                                                            suggest_template: browser.settings_engine_suggest_input.clone(),
                                                        });
                                                    }
                                                    if text_button(ui, "Отмена", 70.0) {
                                                        browser.settings_engine_edit_index = None;
                                                    }
                                                });
                                            }
                                        }
                                        ui.horizontal(|ui| {
                                            internal_input(ui, &mut browser.settings_engine_name_input, "Название", 110.0);
                                            internal_input(ui, &mut browser.settings_engine_keyword_input, "@yt", 56.0);
                                            internal_input(ui, &mut browser.settings_engine_template_input, "https://…?q=%s", 180.0);
                                            if text_button(ui, "Добавить", 78.0)
                                                && !browser.settings_engine_template_input.trim().is_empty()
                                            {
                                                actions.push(Action::AddCustomSearchEngine {
                                                    name: browser.settings_engine_name_input.clone(),
                                                    keyword: browser.settings_engine_keyword_input.clone(),
                                                    template: browser.settings_engine_template_input.clone(),
                                                });
                                            }
                                        });
                                        ui.horizontal(|ui| {
                                            internal_input(ui, &mut browser.settings_opensearch_input, "URL OpenSearch XML", 230.0);
                                            if text_button(ui, "Импорт OpenSearch", 140.0)
                                                && !browser.settings_opensearch_input.trim().is_empty()
                                            {
                                                actions.push(Action::ImportOpenSearch(browser.settings_opensearch_input.clone()));
                                            }
                                        });
                                        ui.add_space(4.0);
                                        ui.label(
                                            egui::RichText::new("Поиск в приватных вкладках (шаблон с %s; пусто — обычный поиск)")
                                                .font(theme::font(11.5))
                                                .color(theme::text_muted()),
                                        );
                                        ui.horizontal(|ui| {
                                            let edit_w = (ui.available_width() - 96.0).max(100.0);
                                            ui.add(
                                                egui::TextEdit::singleline(&mut browser.settings_private_search_input)
                                                    .font(theme::font(12.5))
                                                    .text_color(theme::text())
                                                    .hint_text("https://duckduckgo.com/?q=%s")
                                                    .desired_width(edit_w),
                                            );
                                            if text_button(ui, "Сохранить", 86.0) {
                                                let template = browser.settings_private_search_input.trim().to_owned();
                                                let name = if template.is_empty() {
                                                    String::new()
                                                } else {
                                                    "Приватный поиск".to_owned()
                                                };
                                                actions.push(Action::SetPrivateSearch { template, name });
                                            }
                                        });
                                        ui.add_space(4.0);
                                        if settings_toggle_row(
                                            ui,
                                            "Подсказки поиска",
                                            "Запрашивать подсказки у поисковой системы (учитывается suggest_template своих поисковиков)",
                                            browser.settings.search_suggestions_enabled,
                                        ) {
                                            actions.push(Action::SetSearchSuggestions(!browser.settings.search_suggestions_enabled));
                                        }
                                    });
                        ui.add_space(12.0);
                    }
                    if (query_empty && active == 3) || (!query_empty && "приватность и защита".contains(query.as_str())) {
                        any_shown = true;
                                    settings_card(ui, "Приватность и защита", |ui| {
                                        if settings_toggle_row(
                                            ui,
                                            "Блокировать рекламу и трекеры",
                                            "Сетевой фильтр рекламных сетей, аналитики и трекеров (EasyList/EasyPrivacy)",
                                            browser.settings.adblock_enabled,
                                        ) {
                                            actions.push(Action::SetAdblockEnabled(
                                                !browser.settings.adblock_enabled,
                                            ));
                                        }
                                        ui.label(
                                            egui::RichText::new(format!(
                                                "Заблокировано запросов за сеанс: {} · доменов в списке: {}",
                                                crate::adblock::blocked_total(),
                                                crate::adblock::domain_count()
                                            ))
                                            .font(theme::font(11.0))
                                            .color(theme::text_muted()),
                                        );
                                        let (custom_domains, updated_domains, cosmetic_rules) =
                                            crate::adblock::custom_rule_counts();
                                        ui.label(
                                            egui::RichText::new(format!(
                                                "Свои правила: доменов {custom_domains} · из обновлённых списков {updated_domains} · косметических {cosmetic_rules}"
                                            ))
                                            .font(theme::font(10.5))
                                            .color(theme::text_faint()),
                                        );
                                        if settings_toggle_row(
                                            ui,
                                            "Косметическая блокировка",
                                            "Скрывать рекламные блоки и пустые места в разметке (CSS)",
                                            browser.settings.adblock_cosmetic_enabled,
                                        ) {
                                            actions.push(Action::SetAdblockCosmeticEnabled(
                                                !browser.settings.adblock_cosmetic_enabled,
                                            ));
                                        }
                                        if settings_action_row(
                                            ui,
                                            "Списки EasyList/EasyPrivacy",
                                            &format!(
                                                "обновлено: {}",
                                                if browser.settings.last_filter_update == 0 {
                                                    "никогда".to_owned()
                                                } else {
                                                    format!(
                                                        "{} дн. назад",
                                                        (crate::timeutil::now_unix().saturating_sub(
                                                            browser.settings.last_filter_update
                                                        )) / 86_400
                                                    )
                                                }
                                            ),
                                            if browser.filter_checking {
                                                "…"
                                            } else {
                                                "Обновить"
                                            },
                                            86.0,
                                        ) {
                                            actions.push(Action::UpdateFilterLists);
                                        }
                                        if !browser.filter_status.is_empty() {
                                            ui.label(
                                                egui::RichText::new(&browser.filter_status)
                                                    .font(theme::font(11.0))
                                                    .color(theme::text_muted()),
                                            );
                                        }
                                        ui.label(
                                            egui::RichText::new(
                                                "Свои правила: домены (example.com или ||ads.example.com^), косметические селекторы (site.com##.ad, ##.global-ad); строки с ! — комментарии.",
                                            )
                                            .font(theme::font(10.5))
                                            .color(theme::text_faint()),
                                        );
                                        ui.add(
                                            egui::TextEdit::multiline(&mut browser.custom_rules_input)
                                                .font(theme::font(11.5))
                                                .text_color(theme::text())
                                                .hint_text("||ads.example.com^\nexample.com##.banner")
                                                .desired_rows(3)
                                                .desired_width(f32::INFINITY),
                                        );
                                        if text_button(ui, "Сохранить правила", 170.0) {
                                            actions.push(Action::SaveCustomRules(
                                                browser.custom_rules_input.clone(),
                                            ));
                                        }
                                        ui.add_space(6.0);
                                        ui.label(
                                            egui::RichText::new("Защита от отслеживания")
                                                .font(theme::font(12.0))
                                                .color(theme::text_muted()),
                                        );
                                        for (level, name, detail) in [
                                            (0u8, "Выключено", "без фильтрации"),
                                            (1u8, "Базовый", "минимум ограничений"),
                                            (2u8, "Сбалансированный", "рекомендуется"),
                                            (3u8, "Строгий", "максимум блокировок"),
                                        ] {
                                            if settings_radio_row(
                                                ui,
                                                name,
                                                detail,
                                                browser.settings.tracking_prevention == level,
                                            ) {
                                                actions.push(Action::SetTrackingPrevention(level));
                                            }
                                        }
                                        ui.add_space(4.0);
                                        if settings_toggle_row(
                                            ui,
                                            "Очищать данные сайтов при выходе",
                                            "При следующем запуске cookies, localStorage и кэш удаляются",
                                            browser.settings.clear_on_exit,
                                        ) {
                                            actions.push(Action::SetClearOnExit(
                                                !browser.settings.clear_on_exit,
                                            ));
                                        }
                                        if settings_action_row(
                                            ui,
                                            "Данные сайтов",
                                            "",
                                            "Очистить",
                                            86.0,
                                        ) {
                                            actions.push(Action::ClearSiteData);
                                        }
                                        if !browser.settings_status.is_empty() {
                                            ui.label(
                                                egui::RichText::new(&browser.settings_status)
                                                    .font(theme::font(11.0))
                                                    .color(theme::text_muted()),
                                            );
                                        }
                                    });
                        ui.add_space(12.0);
                    }
                    if (query_empty && active == 3) || (!query_empty && "сеть и приватность".contains(query.as_str())) {
                        any_shown = true;
                                    settings_card(ui, "Сеть и приватность", |ui| {
                                        if settings_toggle_row(
                                            ui,
                                            "Только HTTPS",
                                            "Перенаправлять http:// на https:// (кроме localhost и IP-адресов)",
                                            browser.settings.https_only,
                                        ) {
                                            actions.push(Action::SetHttpsOnly(!browser.settings.https_only));
                                        }
                                        ui.label(
                                            egui::RichText::new("Защищённый DNS: cloudflare, google, quad9, off или URL DoH")
                                                .font(theme::font(11.5))
                                                .color(theme::text_muted()),
                                        );
                                        ui.horizontal(|ui| {
                                            let edit_w = (ui.available_width() - 96.0).max(100.0);
                                            ui.add(
                                                egui::TextEdit::singleline(&mut browser.settings_secure_dns_input)
                                                    .font(theme::font(12.5))
                                                    .text_color(theme::text())
                                                    .hint_text("cloudflare")
                                                    .desired_width(edit_w),
                                            );
                                            if text_button(ui, "Сохранить", 86.0) {
                                                actions.push(Action::SetSecureDns(
                                                    browser.settings_secure_dns_input.clone(),
                                                ));
                                            }
                                        });
                                        ui.label(
                                            egui::RichText::new("Прокси (применяется сразу, перезапуск WebView2)")
                                                .font(theme::font(11.5))
                                                .color(theme::text_muted()),
                                        );
                                        for (mode, name) in [
                                            ("system", "Системный"),
                                            ("direct", "Без прокси"),
                                            ("manual", "Вручную"),
                                            ("pac", "PAC-скрипт"),
                                        ] {
                                            if settings_radio_row(
                                                ui,
                                                name,
                                                "",
                                                browser.settings.proxy_mode == mode,
                                            ) {
                                                actions.push(Action::SetProxy {
                                                    mode: mode.to_owned(),
                                                    server: browser.settings_proxy_server_input.clone(),
                                                    bypass: browser.settings_proxy_bypass_input.clone(),
                                                });
                                            }
                                        }
                                        ui.horizontal(|ui| {
                                            internal_input(ui, &mut browser.settings_proxy_server_input, "http://host:port", 190.0);
                                            internal_input(ui, &mut browser.settings_proxy_bypass_input, "<local>;localhost", 170.0);
                                            if text_button(ui, "Применить", 86.0) {
                                                actions.push(Action::SetProxy {
                                                    mode: if browser.settings.proxy_mode.is_empty() {
                                                        "manual".to_owned()
                                                    } else {
                                                        browser.settings.proxy_mode.clone()
                                                    },
                                                    server: browser.settings_proxy_server_input.clone(),
                                                    bypass: browser.settings_proxy_bypass_input.clone(),
                                                });
                                            }
                                        });
                                        ui.label(
                                            egui::RichText::new("PAC URL и авторизация прокси")
                                                .font(theme::font(11.5))
                                                .color(theme::text_muted()),
                                        );
                                        ui.horizontal(|ui| {
                                            internal_input(ui, &mut browser.settings_proxy_pac_input, "https://example/proxy.pac", 180.0);
                                            internal_input(ui, &mut browser.settings_proxy_user_input, "Логин прокси", 110.0);
                                            ui.add(
                                                egui::TextEdit::singleline(&mut browser.settings_proxy_pass_input)
                                                    .font(theme::font(12.0))
                                                    .text_color(theme::text())
                                                    .password(true)
                                                    .hint_text("Пароль")
                                                    .desired_width(100.0),
                                            );
                                            if text_button(ui, "Применить", 86.0) {
                                                actions.push(Action::SetProxyAuth {
                                                    pac_url: browser.settings_proxy_pac_input.clone(),
                                                    username: browser.settings_proxy_user_input.clone(),
                                                    password: browser.settings_proxy_pass_input.clone(),
                                                });
                                            }
                                        });
                                        ui.horizontal(|ui| {
                                            if text_button(ui, "Применить сетевые настройки сейчас", 250.0) {
                                                actions.push(Action::ApplyNetworkNow);
                                            }
                                        });
                                        if settings_toggle_row(
                                            ui,
                                            "Защита WebRTC",
                                            "Скрывать локальные IP-адреса при WebRTC-соединениях",
                                            browser.settings.webrtc_protected,
                                        ) {
                                            actions.push(Action::SetWebrtcProtected(!browser.settings.webrtc_protected));
                                        }
                                        if settings_toggle_row(
                                            ui,
                                            "Блокировать автовоспроизведение",
                                            "Не запускать видео и звук без действия пользователя",
                                            browser.settings.autoplay_blocked,
                                        ) {
                                            actions.push(Action::SetAutoplayBlocked(!browser.settings.autoplay_blocked));
                                        }
                                        if settings_toggle_row(
                                            ui,
                                            "Защита от отпечатков",
                                            "Сглаживать Canvas/WebGL и другие параметры для снижения отслеживания",
                                            browser.settings.fingerprint_protection,
                                        ) {
                                            actions.push(Action::SetFingerprintProtection(!browser.settings.fingerprint_protection));
                                        }
                                        if settings_toggle_row(
                                            ui,
                                            "Скрывать баннеры cookie",
                                            "Скрывать всплывающие баннеры согласия на cookie",
                                            browser.settings.cookie_banner_block,
                                        ) {
                                            actions.push(Action::SetCookieBannerBlock(!browser.settings.cookie_banner_block));
                                        }
                                        if settings_toggle_row(
                                            ui,
                                            "Безопасный просмотр",
                                            "Блокировать переходы на сайты из фишинговых списков (URLhaus, Phishing Army, OpenPhish)",
                                            browser.settings.safe_browsing,
                                        ) {
                                            actions.push(Action::SetSafeBrowsing(!browser.settings.safe_browsing));
                                        }
                                        ui.horizontal(|ui| {
                                            internal_muted(
                                                ui,
                                                &format!(
                                                    "База: {} доменов · обновлено: {}",
                                                    crate::safebrowsing::domain_count(),
                                                    if browser.settings.safe_browsing_updated == 0 {
                                                        "никогда".to_owned()
                                                    } else {
                                                        crate::timeutil::format_date(browser.settings.safe_browsing_updated)
                                                    }
                                                ),
                                            );
                                            if text_button(ui, "Обновить базу", 120.0) {
                                                actions.push(Action::UpdateSafeBrowsing);
                                            }
                                        });
                                        ui.label(
                                            egui::RichText::new("Домены-исключения блокировщика (по одному в строке)")
                                                .font(theme::font(11.5))
                                                .color(theme::text_muted()),
                                        );
                                        ui.add(
                                            egui::TextEdit::multiline(&mut browser.settings_allowlist_input)
                                                .font(theme::font(11.5))
                                                .text_color(theme::text())
                                                .hint_text("example.com")
                                                .desired_rows(2)
                                                .desired_width(f32::INFINITY),
                                        );
                                        if text_button(ui, "Сохранить исключения", 190.0) {
                                            actions.push(Action::SetAdblockAllowlist(
                                                browser.settings_allowlist_input.clone(),
                                            ));
                                        }
                                        ui.horizontal(|ui| {
                                            internal_input(ui, &mut browser.settings_allowlist_host_input, "example.com", 180.0);
                                            if text_button(ui, "Добавить в исключения", 170.0)
                                                && !browser.settings_allowlist_host_input.trim().is_empty()
                                            {
                                                actions.push(Action::AddAdblockAllowlistHost(
                                                    browser.settings_allowlist_host_input.clone(),
                                                ));
                                                browser.settings_allowlist_host_input.clear();
                                            }
                                            if text_button(ui, "Убрать из исключений", 170.0)
                                                && !browser.settings_allowlist_host_input.trim().is_empty()
                                            {
                                                actions.push(Action::RemoveAdblockAllowlistHost(
                                                    browser.settings_allowlist_host_input.clone(),
                                                ));
                                                browser.settings_allowlist_host_input.clear();
                                            }
                                        });
                                        ui.add_space(4.0);
                                        ui.horizontal(|ui| {
                                            if text_button(ui, "Скрыть элемент на странице", 190.0) {
                                                actions.push(Action::StartElementPicker);
                                            }
                                        });
                                        if settings_toggle_row(
                                            ui,
                                            "Журнал блокировок",
                                            "Записывать заблокированные запросы (последние 300)",
                                            browser.settings.adblock_log_enabled,
                                        ) {
                                            actions.push(Action::SetAdblockLogEnabled(!browser.settings.adblock_log_enabled));
                                        }
                                        if browser.settings.adblock_log_enabled {
                                            let entries = crate::adblock::log_entries();
                                            ui.horizontal(|ui| {
                                                internal_muted(ui, &format!("Записей в журнале: {}", entries.len()));
                                                if text_button(ui, "Очистить журнал", 120.0) {
                                                    actions.push(Action::ClearAdblockLog);
                                                }
                                            });
                                            for entry in entries.iter().take(8) {
                                                ui.label(
                                                    egui::RichText::new(entry)
                                                        .font(theme::font(10.5))
                                                        .color(theme::text_faint()),
                                                );
                                            }
                                        }
                                        ui.label(
                                            egui::RichText::new("Дополнительные списки фильтров (URL по одному в строке)")
                                                .font(theme::font(11.5))
                                                .color(theme::text_muted()),
                                        );
                                        ui.add(
                                            egui::TextEdit::multiline(&mut browser.settings_subscriptions_input)
                                                .font(theme::font(11.5))
                                                .text_color(theme::text())
                                                .hint_text("https://…/filters.txt")
                                                .desired_rows(2)
                                                .desired_width(f32::INFINITY),
                                        );
                                        if text_button(ui, "Сохранить списки", 170.0) {
                                            actions.push(Action::SetFilterSubscriptions(
                                                browser.settings_subscriptions_input.clone(),
                                            ));
                                        }
                                        ui.horizontal(|ui| {
                                            if text_button(ui, "Разрешения сайтов", 150.0) {
                                                actions.push(Action::OpenPermissionsPage);
                                            }
                                            if text_button(ui, "Cookie", 76.0) {
                                                actions.push(Action::OpenCookiesPage);
                                            }
                                            if text_button(ui, "Настройки сайта", 140.0) {
                                                actions.push(Action::OpenSiteSettingsPage);
                                            }
                                        });
                                        ui.horizontal(|ui| {
                                            if text_button(ui, "Очистить данные…", 150.0) {
                                                actions.push(Action::OpenClearData);
                                            }
                                            if text_button(ui, "Сертификаты", 110.0) {
                                                actions.push(Action::OpenCertManager);
                                            }
                                        });
                                    });
                        ui.add_space(12.0);
                    }
                    if (query_empty && active == 4) || (!query_empty && "пароли".contains(query.as_str())) {
                        any_shown = true;
                                    settings_card(ui, "Пароли", |ui| {
                                        if settings_toggle_row(
                                            ui,
                                            "Менеджер паролей",
                                            &format!("Зашифрованное хранилище passwords.dat ({}), автозаполнение и сохранение входов", vault_encryption_name()),
                                            browser.settings.password_manager_enabled,
                                        ) {
                                            actions.push(Action::SetPasswordManagerEnabled(
                                                !browser.settings.password_manager_enabled,
                                            ));
                                        }
                                        if settings_action_row(
                                            ui,
                                            "Сохранённые пароли",
                                            &format!("{} шт.", browser.passwords.entries.len()),
                                            "Открыть",
                                            78.0,
                                        ) {
                                            actions.push(Action::OpenPasswords);
                                        }
                                        ui.label(
                                            egui::RichText::new("API-ключ HaveIBeenPwned для проверки email")
                                                .font(theme::font(11.5))
                                                .color(theme::text_muted()),
                                        );
                                        ui.horizontal(|ui| {
                                            let edit_w = (ui.available_width() - 96.0).max(100.0);
                                            ui.add(
                                                egui::TextEdit::singleline(&mut browser.settings_hibp_key_input)
                                                    .font(theme::font(12.5))
                                                    .text_color(theme::text())
                                                    .password(true)
                                                    .hint_text("hibp-api-key")
                                                    .desired_width(edit_w),
                                            );
                                            if text_button(ui, "Сохранить", 86.0) {
                                                actions.push(Action::SetHibpKey(browser.settings_hibp_key_input.clone()));
                                            }
                                        });
                                        ui.label(
                                            egui::RichText::new(
                                                "Пароли шифруются средствами системы (Windows DPAPI / macOS Keychain + AES-256-GCM). В приватных вкладках не сохраняются.",
                                            )
                                            .font(theme::font(10.5))
                                            .color(theme::text_faint()),
                                        );
                                    });
                        ui.add_space(12.0);
                    }
                    if (query_empty && active == 4) || (!query_empty && "расширения".contains(query.as_str())) {
                        any_shown = true;
                                    settings_card(ui, "Расширения", |ui| {
                                        if settings_toggle_row(
                                            ui,
                                            "Загружать расширения Chromium",
                                            &format!(r"Распакованные расширения из {}\extensions", profile_hint()),
                                            browser.settings.extensions_enabled,
                                        ) {
                                            actions.push(Action::SetExtensionsEnabled(
                                                !browser.settings.extensions_enabled,
                                            ));
                                        }
                                        if settings_toggle_row(
                                            ui,
                                            "Автообновление расширений",
                                            "Раз в сутки проверять update_url расширений",
                                            browser.settings.extensions_auto_update,
                                        ) {
                                            browser.settings.extensions_auto_update = !browser.settings.extensions_auto_update;
                                            browser.settings.save();
                                        }
                                        if !browser.extensions_status.is_empty() {
                                            ui.label(
                                                egui::RichText::new(&browser.extensions_status)
                                                    .font(theme::font(11.0))
                                                    .color(theme::text_muted()),
                                            );
                                        }
                                        ui.horizontal(|ui| {
                                            if text_button(ui, "Проверить обновления", 160.0) {
                                                actions.push(Action::CheckExtensionUpdates);
                                            }
                                            if text_button(ui, "Перезагрузить", 130.0) {
                                                actions.push(Action::ReloadExtensions);
                                            }
                                            if text_button(ui, "Открыть папку", 130.0) {
                                                actions.push(Action::OpenExtensionsFolder);
                                            }
                                            if text_button(ui, "Страница", 90.0) {
                                                actions.push(Action::OpenExtensionsPage);
                                            }
                                        });
                                    });
                        ui.add_space(12.0);
                    }
                    if (query_empty && active == 4) || (!query_empty && "пользовательские скрипты".contains(query.as_str())) {
                        any_shown = true;
                                    settings_card(ui, "Пользовательские скрипты", |ui| {
                                        if settings_toggle_row(
                                            ui,
                                            "Загружать пользовательские скрипты",
                                            &format!("Файлы .user.js / .js из {}\\userscripts с @match и @run-at", profile_hint()),
                                            browser.settings.user_scripts_enabled,
                                        ) {
                                            actions.push(Action::SetUserScriptsEnabled(
                                                !browser.settings.user_scripts_enabled,
                                            ));
                                        }
                                        let scripts = crate::userscripts::load_scripts();
                                        if settings_toggle_row(
                                            ui,
                                            "Автообновление скриптов и стилей",
                                            "Раз в сутки проверять @updateURL/@downloadURL",
                                            browser.settings.userscripts_auto_update,
                                        ) {
                                            browser.settings.userscripts_auto_update = !browser.settings.userscripts_auto_update;
                                            browser.settings.save();
                                        }
                                        ui.label(
                                            egui::RichText::new(format!(
                                                "Найдено скриптов: {}",
                                                scripts.len()
                                            ))
                                            .font(theme::font(11.0))
                                            .color(theme::text_muted()),
                                        );
                                        ui.horizontal(|ui| {
                                            if text_button(ui, "Проверить обновления", 160.0) {
                                                actions.push(Action::CheckUserScriptUpdates);
                                            }
                                            if text_button(ui, "Открыть папку", 130.0) {
                                                actions.push(Action::OpenUserScriptsFolder);
                                            }
                                            if text_button(ui, "Перезагрузить", 130.0) {
                                                actions.push(Action::ReloadUserScripts);
                                            }
                                            if text_button(ui, "Скрипты и стили", 140.0) {
                                                actions.push(Action::OpenUserscriptsPage);
                                            }
                                        });
                                        ui.horizontal(|ui| {
                                            if text_button(ui, "Папка стилей", 130.0) {
                                                actions.push(Action::OpenUserstylesFolder);
                                            }
                                            if text_button(ui, "Перезагрузить стили", 150.0) {
                                                actions.push(Action::ReloadUserstyles);
                                            }
                                        });
                                        if !browser.userscript_status.is_empty() {
                                            ui.label(
                                                egui::RichText::new(&browser.userscript_status)
                                                    .font(theme::font(11.0))
                                                    .color(theme::text_muted()),
                                            );
                                        }
                                    });
                        ui.add_space(12.0);
                    }
                    if (query_empty && active == 5) || (!query_empty && "данные и история".contains(query.as_str())) {
                        any_shown = true;
                                    let history_count = browser.store.history.len();
                                    let bookmarks_count = browser.store.bookmarks.len();
                                    let downloads_count = browser.store.downloads.len();
                                    settings_card(ui, "Данные и история", |ui| {
                                        if settings_action_row(
                                            ui,
                                            "Быстрые ссылки",
                                            &format!("{} шт.", browser.store.quick_links.len()),
                                            "Изменить",
                                            86.0,
                                        ) {
                                            actions.push(Action::OpenQuickLinksEditor);
                                        }
                                        if settings_action_row(
                                            ui,
                                            "История",
                                            &format!("{history_count} записей"),
                                            "Открыть",
                                            78.0,
                                        ) {
                                            actions.push(Action::OpenHistory);
                                        }
                                        if settings_action_row(
                                            ui,
                                            "Закладки",
                                            &format!("{bookmarks_count} шт."),
                                            "Открыть",
                                            78.0,
                                        ) {
                                            actions.push(Action::OpenBookmarks);
                                        }
                                        if settings_action_row(
                                            ui,
                                            "Загрузки",
                                            &format!("{downloads_count} шт."),
                                            "Открыть",
                                            78.0,
                                        ) {
                                            actions.push(Action::OpenDownloads);
                                        }
                                        ui.add_space(4.0);
                                        ui.label(
                                            egui::RichText::new("Срок хранения истории")
                                                .font(theme::font(12.0))
                                                .color(theme::text_muted()),
                                        );
                                        for days in crate::settings::HISTORY_RETENTIONS {
                                            let name = if days == 0 {
                                                "Бессрочно".to_owned()
                                            } else {
                                                format!("{days} дн.")
                                            };
                                            if settings_radio_row(
                                                ui,
                                                &name,
                                                "",
                                                browser.settings.history_retention_days == days,
                                            ) {
                                                actions.push(Action::SetHistoryRetention(days));
                                            }
                                        }
                                        if settings_toggle_row(
                                            ui,
                                            "Очищать историю при выходе",
                                            "Удалять историю посещений при закрытии браузера",
                                            browser.settings.clear_history_on_exit,
                                        ) {
                                            actions.push(Action::SetClearHistoryOnExit(
                                                !browser.settings.clear_history_on_exit,
                                            ));
                                        }
                                        ui.add_space(4.0);
                                        if settings_action_row(
                                            ui,
                                            "Очистить историю",
                                            "",
                                            "Очистить",
                                            86.0,
                                        ) {
                                            actions.push(Action::ClearHistory);
                                        }
                                    });
                        ui.add_space(12.0);
                    }
                    if (query_empty && active == 5) || (!query_empty && "профили".contains(query.as_str())) {
                        any_shown = true;
                                    settings_card(ui, "Профили", |ui| {
                                        let active = crate::app::active_profile_name();
                                        let profiles = crate::profiles::list();
                                        internal_muted(
                                            ui,
                                            "Каждый профиль хранит свою историю, закладки, пароли и входы. Переключение открывает новый профиль в отдельном окне.",
                                        );
                                        for name in &profiles {
                                            ui.horizontal(|ui| {
                                                let label = crate::profiles::display_name(name);
                                                let marker = if *name == active { " (открыт)" } else { "" };
                                                ui.label(
                                                    egui::RichText::new(format!("{label}{marker}"))
                                                        .font(theme::font(12.5))
                                                        .color(theme::text()),
                                                );
                                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                                    if *name != active {
                                                        if text_button(ui, "Удалить", 72.0) && *name != "default" && *name != "guest" {
                                                            actions.push(Action::DeleteProfile(name.clone()));
                                                        }
                                                        if text_button(ui, "Окно", 62.0) {
                                                            actions.push(Action::OpenProfileWindow(name.clone()));
                                                        }
                                                        if text_button(ui, "Сменить", 72.0) {
                                                            actions.push(Action::SwitchProfile(name.clone()));
                                                        }
                                                    }
                                                });
                                            });
                                        }
                                        ui.add_space(4.0);
                                        ui.label(
                                            egui::RichText::new("Имя и цвет текущего профиля")
                                                .font(theme::font(11.5))
                                                .color(theme::text_muted()),
                                        );
                                        ui.horizontal(|ui| {
                                            internal_input(ui, &mut browser.profile_display_input, "Отображаемое имя", 150.0);
                                            internal_input(ui, &mut browser.profile_color_input, "#4da3ff", 86.0);
                                            if text_button(ui, "Сохранить", 82.0) {
                                                let meta = crate::profiles::meta(&active);
                                                actions.push(Action::SaveProfileMeta {
                                                    name: active.clone(),
                                                    display_name: browser.profile_display_input.clone(),
                                                    color: browser.profile_color_input.clone(),
                                                    avatar: meta.avatar.clone(),
                                                });
                                            }
                                        });
                                        ui.horizontal(|ui| {
                                            if text_button(ui, "Экспорт профиля…", 150.0) {
                                                actions.push(Action::ExportProfile(active.clone()));
                                            }
                                            if text_button(ui, "Импорт профиля…", 150.0) {
                                                actions.push(Action::ImportProfile {
                                                    name: browser.profile_import_name.clone(),
                                                });
                                            }
                                        });
                                        ui.add_space(4.0);
                                        ui.horizontal(|ui| {
                                            internal_input(ui, &mut browser.settings_profile_new_name, "Имя нового профиля", 190.0);
                                            if text_button(ui, "Создать профиль", 140.0)
                                                && !browser.settings_profile_new_name.trim().is_empty()
                                            {
                                                actions.push(Action::CreateProfile(
                                                    browser.settings_profile_new_name.clone(),
                                                ));
                                            }
                                        });
                                        ui.horizontal(|ui| {
                                            if text_button(ui, "Новое окно", 110.0) {
                                                actions.push(Action::NewWindow);
                                            }
                                            if text_button(ui, "Приватное окно", 130.0) {
                                                actions.push(Action::NewPrivateWindow);
                                            }
                                            if text_button(ui, "Окно гостя", 110.0) {
                                                actions.push(Action::NewGuestWindow);
                                            }
                                        });
                                        ui.horizontal(|ui| {
                                            if text_button(ui, "Создать приложение из вкладки", 250.0) {
                                                if let Some(tab) = browser.active_tab() {
                                                    if let Some(url) = tab.url.as_ref() {
                                                        if url.scheme() == "http" || url.scheme() == "https" {
                                                            actions.push(Action::InstallSiteApp {
                                                                url: url.to_string(),
                                                                title: tab.title.clone(),
                                                            });
                                                        }
                                                    }
                                                }
                                            }
                                        });
                                    });
                        ui.add_space(12.0);
                    }
                    if (query_empty && active == 5) || (!query_empty && "резервные копии и перенос".contains(query.as_str())) {
                        any_shown = true;
                                    settings_card(ui, "Резервные копии и перенос", |ui| {
                                        internal_muted(
                                            ui,
                                            "Копия профиля сохраняет закладки, историю, пароли, разрешения и настройки. Файлы копируются в выбранную папку.",
                                        );
                                        ui.horizontal(|ui| {
                                            if text_button(ui, "Создать копию…", 150.0) {
                                                actions.push(Action::BackupProfile);
                                            }
                                            if text_button(ui, "Восстановить…", 140.0) {
                                                actions.push(Action::RestoreProfile);
                                            }
                                        });
                                        ui.horizontal(|ui| {
                                            if text_button(ui, "Экспорт настроек…", 170.0) {
                                                actions.push(Action::ExportSettings);
                                            }
                                            if text_button(ui, "Импорт настроек…", 170.0) {
                                                actions.push(Action::ImportSettings);
                                            }
                                        });
                                        ui.horizontal(|ui| {
                                            if text_button(ui, "Сбросить данные профиля", 220.0) {
                                                actions.push(Action::ResetProfile);
                                            }
                                        });
                                    });
                        ui.add_space(12.0);
                    }
                    if (query_empty && active == 5) || (!query_empty && "перенос из firefox".contains(query.as_str())) {
                        any_shown = true;
                                    settings_card(ui, "Перенос из Firefox", |ui| {
                                        ui.label(
                                            egui::RichText::new(
                                                "При первом запуске Waterwolf сам переносит cookies и localStorage из профиля Firefox (входы на сайты и данные вроде Roblox Switch Accounts). История, закладки и настройки переносятся скриптом tools/import-firefox.py.",
                                            )
                                            .font(theme::font(11.5))
                                            .color(theme::text_muted()),
                                        );
                                        if !browser.import_status.is_empty() {
                                            ui.label(
                                                egui::RichText::new(&browser.import_status)
                                                    .font(theme::font(11.5))
                                                    .color(theme::text()),
                                            );
                                        }
                                        ui.add_space(4.0);
                                        if text_button(ui, "Импортировать из Firefox", 230.0) {
                                            actions.push(Action::ImportFirefox);
                                        }
                                        ui.label(
                                            egui::RichText::new(
                                                "Повторный импорт перезапишет cookies и localStorage данными из Firefox.",
                                            )
                                            .font(theme::font(10.5))
                                            .color(theme::text_faint()),
                                        );
                                    });
                        ui.add_space(12.0);
                    }
                    if (query_empty && active == 6) || (!query_empty && "о браузере".contains(query.as_str())) {
                        any_shown = true;
                                    settings_card(ui, "О браузере", |ui| {
                                        ui.label(
                                            egui::RichText::new(format!(
                                                "Waterwolf Sonnet {} · движок {}",
                                                crate::VERSION,
                                                engine_name()
                                            ))
                                            .font(theme::font(12.5))
                                            .color(theme::text_muted()),
                                        );
                                        ui.label(
                                            egui::RichText::new(
                                                format!("Оболочка на Rust + egui. Профиль: {}", profile_hint()),
                                            )
                                            .font(theme::font(11.0))
                                            .color(theme::text_faint()),
                                        );
                                        if settings_toggle_row(
                                            ui,
                                            "Проверять обновления",
                                            "Автоматически проверять GitHub Releases раз в сутки",
                                            browser.settings.update_check_enabled,
                                        ) {
                                            actions.push(Action::SetUpdateCheckEnabled(
                                                !browser.settings.update_check_enabled,
                                            ));
                                        }
                                        if settings_action_row(
                                            ui,
                                            "Обновления",
                                            if browser.update_checking {
                                                "проверка…"
                                            } else if browser.update_status.is_empty() {
                                                "не проверялось"
                                            } else {
                                                browser.update_status.as_str()
                                            },
                                            "Проверить",
                                            86.0,
                                        ) {
                                            actions.push(Action::CheckUpdates);
                                        }
                                        if settings_toggle_row(
                                            ui,
                                            "Автоматически скачивать обновления",
                                            "При наличии новой версии установщик скачивается в папку загрузок",
                                            browser.settings.auto_update,
                                        ) {
                                            actions.push(Action::SetAutoUpdate(!browser.settings.auto_update));
                                        }
                                        if settings_toggle_row(
                                            ui,
                                            "Автоматически устанавливать обновления",
                                            "Запускать скачанный установщик после проверки SHA-256",
                                            browser.settings.auto_update_install,
                                        ) {
                                            actions.push(Action::SetAutoUpdateInstall(!browser.settings.auto_update_install));
                                        }
                                        if settings_toggle_row(
                                            ui,
                                            "Проверять контрольную сумму обновлений",
                                            "Сверять SHA-256 установщика с digest из GitHub Releases",
                                            browser.settings.update_verify_checksum,
                                        ) {
                                            browser.settings.update_verify_checksum = !browser.settings.update_verify_checksum;
                                            browser.settings.save();
                                        }
                                        if let Some(info) = browser.update_info.clone() {
                                            ui.label(
                                                egui::RichText::new(format!(
                                                    "Доступна версия {} — скачайте установщик и запустите его.",
                                                    info.version
                                                ))
                                                .font(theme::font(11.5))
                                                .color(theme::accent()),
                                            );
                                            ui.horizontal(|ui| {
                                                if text_button(ui, "Скачать установщик", 170.0) {
                                                    actions.push(Action::DownloadUpdate);
                                                }
                                                if text_button(ui, "Открыть релиз", 130.0) {
                                                    actions.push(Action::OpenReleasePage);
                                                }
                                            });
                                        }
                                        ui.add_space(4.0);
                                        ui.label(
                                            egui::RichText::new("Порт удалённой отладки (0 — выключено, применится после перезапуска)")
                                                .font(theme::font(11.5))
                                                .color(theme::text_muted()),
                                        );
                                        ui.horizontal(|ui| {
                                            let edit_w = (ui.available_width() - 96.0).max(100.0);
                                            ui.add(
                                                egui::TextEdit::singleline(&mut browser.settings_remote_debug_input)
                                                    .font(theme::font(12.5))
                                                    .text_color(theme::text())
                                                    .hint_text("9222")
                                                    .desired_width(edit_w),
                                            );
                                            if text_button(ui, "Сохранить", 86.0) {
                                                let port = browser.settings_remote_debug_input.trim().parse::<u16>().unwrap_or(0);
                                                actions.push(Action::SetRemoteDebuggingPort(port));
                                            }
                                        });
                                        if !browser.settings_status_extra.is_empty() {
                                            internal_muted(ui, &browser.settings_status_extra);
                                        }
                                        ui.horizontal(|ui| {
                                            if text_button(ui, "Настройки приложений по умолчанию", 250.0) {
                                                actions.push(Action::OpenDefaultApps);
                                            }
                                        });
                                        ui.horizontal(|ui| {
                                            if text_button(ui, "Сделать Waterwolf браузером по умолчанию", 300.0) {
                                                actions.push(Action::SetDefaultBrowser);
                                            }
                                        });
                                        ui.label(
                                            egui::RichText::new(
                                                "Cookies и localStorage из Firefox переносятся автоматически; история и закладки — скриптом tools/import-firefox.py",
                                            )
                                            .font(theme::font(11.0))
                                            .color(theme::text_faint()),
                                        );
                                    });
                        ui.add_space(12.0);
                    }
                    if !query_empty && !any_shown {
                        ui.label(
                            egui::RichText::new("Ничего не найдено. Попробуйте изменить запрос.")
                                .font(theme::font(12.5))
                                .color(theme::text_muted()),
                        );
                    }
                    ui.add_space(24.0);
                });
        });
    });
}
fn draw_notice(ctx: &egui::Context, browser: &mut Browser) {
    if browser.notice.is_empty() {
        return;
    }
    let now = std::time::Instant::now();
    if let Some(until) = browser.notice_until {
        if now >= until {
            browser.notice.clear();
            browser.notice_until = None;
            return;
        }
        ctx.request_repaint_after(until.saturating_duration_since(now));
    }
    let text = browser.notice.clone();
    egui::Area::new(Id::unique("waterwolf-notice"))
        .order(egui::Order::Tooltip)
        .anchor(Align2::CENTER_BOTTOM, vec2(0.0, -26.0))
        .interactable(false)
        .show(ctx, |ui| {
            egui::Frame::new()
                .fill(theme::glass_fill())
                .stroke(Stroke::new(1.0, theme::hairline()))
                .corner_radius(CornerRadius::same(14))
                .inner_margin(Margin::symmetric(16, 10))
                .shadow(egui::epaint::Shadow {
                    offset: [0, 10],
                    blur: 24,
                    spread: 0,
                    color: Color32::from_black_alpha(140),
                })
                .show(ui, |ui| {
                    ui.label(
                        egui::RichText::new(text)
                            .font(theme::font(12.5))
                            .color(theme::text()),
                    );
                });
        });
}

// ── Password manager page (waterwolf://passwords) ─────────────────────────

fn draw_passwords_page(ui: &mut Ui, browser: &mut Browser, actions: &mut Vec<Action>, rect: Rect) {
    internal_page_shell(ui, rect, "Пароли", |ui| {
        internal_muted(
            ui,
            &format!(
                "Хранилище passwords.dat зашифровано ({}). Пароли автоматически подставляются в формы входа и сохраняются при отправке формы; в приватных вкладках не сохраняются.",
                vault_encryption_name()
            ),
        );
        ui.add_space(6.0);
        internal_section(ui, "Мастер-пароль", |ui| {
            if crate::passwords::has_master_password() {
                if browser.vault_unlocked {
                    internal_muted(ui, "Хранилище разблокировано.");
                    ui.horizontal(|ui| {
                        if text_button(ui, "Заблокировать", 130.0) {
                            actions.push(Action::LockVault);
                        }
                        if text_button(ui, "Удалить мастер-пароль", 190.0) {
                            actions.push(Action::ClearMasterPassword);
                        }
                    });
                } else {
                    internal_muted(ui, "Введите мастер-пароль, чтобы открыть сохранённые пароли.");
                    ui.horizontal(|ui| {
                        ui.add(
                            egui::TextEdit::singleline(&mut browser.master_password_input)
                                .font(theme::font(12.5))
                                .text_color(theme::text())
                                .password(true)
                                .hint_text("Мастер-пароль")
                                .desired_width(240.0),
                        );
                        if primary_button(ui, "Разблокировать", 140.0) {
                            actions.push(Action::UnlockVault(browser.master_password_input.clone()));
                        }
                    });
                }
            } else {
                internal_muted(
                    ui,
                    "Мастер-пароль шифрует хранилище AES-256-GCM с ключом из PBKDF2-HMAC-SHA256 и блокирует доступ к сохранённым паролям после бездействия или перезапуска.",
                );
                ui.horizontal(|ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut browser.master_password_input)
                            .font(theme::font(12.5))
                            .text_color(theme::text())
                            .password(true)
                            .hint_text("Новый мастер-пароль")
                            .desired_width(240.0),
                    );
                    if text_button(ui, "Установить", 110.0)
                        && !browser.master_password_input.trim().is_empty()
                    {
                        actions.push(Action::SetMasterPassword(
                            browser.master_password_input.clone(),
                        ));
                    }
                });
            }
            if !browser.master_password_status.is_empty() {
                internal_muted(ui, &browser.master_password_status);
            }
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                internal_muted(ui, "Автоблокировка хранилища:");
                for (minutes, label) in [(0u32, "Выкл"), (5, "5 мин"), (15, "15 мин"), (30, "30 мин"), (60, "60 мин")] {
                    let selected = browser.settings.auto_lock_minutes == minutes;
                    let text = if selected { format!("• {label}") } else { label.to_owned() };
                    if text_button(ui, &text, 76.0) {
                        actions.push(Action::SetAutoLockMinutes(minutes));
                    }
                }
            });
        });
        let locked = crate::passwords::has_master_password() && !browser.vault_unlocked;
        if locked {
            return;
        }

        let editing = browser.password_edit_id.is_some();
        internal_section(
            ui,
            if editing { "Редактировать пароль" } else { "Добавить пароль" },
            |ui| {
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        internal_muted(ui, "Сайт (домен)");
                        ui.add(
                            egui::TextEdit::singleline(&mut browser.password_host_input)
                                .font(theme::font(12.5))
                                .text_color(theme::text())
                                .hint_text("example.com")
                                .desired_width(260.0),
                        );
                        internal_muted(ui, "Логин или email");
                        ui.add(
                            egui::TextEdit::singleline(&mut browser.password_user_input)
                                .font(theme::font(12.5))
                                .text_color(theme::text())
                                .hint_text("user@example.com")
                                .desired_width(260.0),
                        );
                        internal_muted(ui, "Пароль");
                        ui.add(
                            egui::TextEdit::singleline(&mut browser.password_pass_input)
                                .font(theme::font(12.5))
                                .text_color(theme::text())
                                .password(!browser.password_show)
                                .desired_width(260.0),
                        );
                    });
                    ui.add_space(12.0);
                    ui.vertical(|ui| {
                        internal_muted(ui, "Название (необязательно)");
                        ui.add(
                            egui::TextEdit::singleline(&mut browser.password_title_input)
                                .font(theme::font(12.5))
                                .text_color(theme::text())
                                .hint_text("Личный кабинет")
                                .desired_width(260.0),
                        );
                        internal_muted(ui, "Заметки");
                        ui.add(
                            egui::TextEdit::singleline(&mut browser.password_notes_input)
                                .font(theme::font(12.5))
                                .text_color(theme::text())
                                .desired_width(260.0),
                        );
                        internal_muted(ui, "Секрет TOTP (base32, необязательно)");
                        ui.add(
                            egui::TextEdit::singleline(&mut browser.password_totp_input)
                                .font(theme::font(12.5))
                                .text_color(theme::text())
                                .hint_text("JBSWY3DPEHPK3PXP")
                                .desired_width(260.0),
                        );
                    });
                });
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    if text_button(ui, if browser.password_show { "Скрыть пароль" } else { "Показать пароль" }, 130.0) {
                        browser.password_show = !browser.password_show;
                    }
                    if primary_button(ui, if editing { "Сохранить изменения" } else { "Сохранить пароль" }, 180.0) {
                        if let Some(id) = browser.password_edit_id.clone() {
                            actions.push(Action::UpdatePassword {
                                id,
                                host: browser.password_host_input.clone(),
                                username: browser.password_user_input.clone(),
                                password: browser.password_pass_input.clone(),
                                title: browser.password_title_input.clone(),
                                notes: browser.password_notes_input.clone(),
                                totp_secret: browser.password_totp_input.clone(),
                            });
                        } else {
                            actions.push(Action::AddPassword {
                                host: browser.password_host_input.clone(),
                                username: browser.password_user_input.clone(),
                                password: browser.password_pass_input.clone(),
                                title: browser.password_title_input.clone(),
                                notes: browser.password_notes_input.clone(),
                                totp_secret: browser.password_totp_input.clone(),
                            });
                        }
                    }
                    if editing && text_button(ui, "Отмена", 86.0) {
                        browser.password_edit_id = None;
                        browser.password_host_input.clear();
                        browser.password_user_input.clear();
                        browser.password_pass_input.clear();
                        browser.password_title_input.clear();
                        browser.password_notes_input.clear();
                        browser.password_totp_input.clear();
                    }
                    if text_button(ui, "Проверить в утечках", 160.0)
                        && !browser.password_pass_input.trim().is_empty()
                    {
                        actions.push(Action::CheckPasswordBreach(
                            browser.password_pass_input.clone(),
                        ));
                    }
                });
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    internal_muted(ui, "Генератор:");
                    ui.add(
                        egui::DragValue::new(&mut browser.password_generator_len)
                            .range(8..=64)
                            .speed(0.2),
                    );
                    ui.checkbox(&mut browser.password_generator_upper, "A-Z");
                    ui.checkbox(&mut browser.password_generator_digits, "0-9");
                    ui.checkbox(&mut browser.password_generator_symbols, "!@#");
                    if text_button(ui, "Сгенерировать", 120.0) {
                        actions.push(Action::GeneratePassword {
                            length: browser.password_generator_len,
                            uppercase: browser.password_generator_upper,
                            digits: browser.password_generator_digits,
                            symbols: browser.password_generator_symbols,
                        });
                    }
                });
                if !browser.password_pass_input.is_empty() {
                    let (score, label) = crate::passwords::password_strength(&browser.password_pass_input);
                    internal_muted(ui, &format!("Надёжность пароля: {label} ({score}/4)"));
                }
                if !browser.password_status.is_empty() {
                    internal_muted(ui, &browser.password_status);
                }
            },
        );

        let entries = browser.passwords.entries.clone();
        let show = browser.password_show;
        let now = crate::timeutil::now_unix();
        internal_section(ui, &format!("Сохранённые пароли ({})", entries.len()), |ui| {
            if entries.is_empty() {
                internal_muted(
                    ui,
                    "Пока пусто. Добавьте пароль вручную или войдите на сайт — Waterwolf предложит сохранить его автоматически.",
                );
                return;
            }
            for entry in &entries {
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.set_width((ui.available_width() - 430.0).max(200.0));
                        let title = if entry.title.is_empty() { entry.host.clone() } else { format!("{} · {}", entry.title, entry.host) };
                        ui.label(
                            egui::RichText::new(title)
                                .font(theme::font_semibold(12.5))
                                .color(theme::text()),
                        );
                        let (_, strength_label) = crate::passwords::password_strength(&entry.password);
                        let mut detail = format!(
                            "{} · {}",
                            if entry.username.is_empty() { "—" } else { entry.username.as_str() },
                            if show { entry.password.as_str() } else { "••••••••" }
                        );
                        detail.push_str(&format!(" · {strength_label}"));
                        if !entry.totp_secret.is_empty() {
                            if let Some((code, left)) = crate::passwords::totp_code(&entry.totp_secret, now) {
                                detail.push_str(&format!(" · TOTP {code} ({left} с)"));
                            }
                        }
                        if !entry.notes.is_empty() {
                            detail.push_str(&format!(" · {}", entry.notes));
                        }
                        if !entry.history.is_empty() {
                            detail.push_str(&format!(" · история смен: {}", entry.history.len()));
                        }
                        ui.label(
                            egui::RichText::new(detail)
                                .font(theme::font(11.0))
                                .color(theme::text_muted()),
                        );
                        if !entry.history.is_empty() {
                            let mut previous: Vec<String> = entry
                                .history
                                .iter()
                                .rev()
                                .take(3)
                                .map(|old| {
                                    let value = if show { old.password.as_str() } else { "••••••••" };
                                    format!("{}: {}", crate::timeutil::format_date(old.changed), value)
                                })
                                .collect();
                            if entry.history.len() > 3 {
                                previous.push(format!("ещё {}", entry.history.len() - 3));
                            }
                            ui.label(
                                egui::RichText::new(format!("История: {}", previous.join(" · ")))
                                    .font(theme::font(10.5))
                                    .color(theme::text_faint()),
                            );
                        }
                        let qr_texture = browser
                            .totp_qr
                            .as_ref()
                            .and_then(|(id, texture)| (id == &entry.id).then(|| texture.clone()));
                        if let Some(texture) = qr_texture {
                            let size = texture.size_vec2();
                            let side = 150.0_f32.min(size.x.max(1.0));
                            ui.add_space(4.0);
                            ui.horizontal(|ui| {
                                let (rect, _) = ui.allocate_exact_size(vec2(side, side), Sense::hover());
                                ui.painter().image(texture.id(), rect, uv_full(), Color32::WHITE);
                                ui.vertical(|ui| {
                                    internal_muted(ui, "QR-код для добавления в приложение-аутентификатор");
                                    if text_button(ui, "Скрыть QR", 90.0) {
                                        browser.totp_qr = None;
                                    }
                                });
                            });
                        }
                    });
                    if text_button(ui, "Изменить", 80.0) {
                        browser.password_edit_id = Some(entry.id.clone());
                        browser.password_host_input = entry.host.clone();
                        browser.password_user_input = entry.username.clone();
                        browser.password_pass_input = entry.password.clone();
                        browser.password_title_input = entry.title.clone();
                        browser.password_notes_input = entry.notes.clone();
                        browser.password_totp_input = entry.totp_secret.clone();
                        browser.password_show = false;
                    }
                    if text_button(ui, "Логин", 62.0) {
                        ui.ctx().copy_text(entry.username.clone());
                    }
                    if text_button(ui, "Пароль", 68.0) {
                        ui.ctx().copy_text(entry.password.clone());
                    }
                    if !entry.totp_secret.is_empty() {
                        if text_button(ui, "TOTP", 58.0) {
                            if let Some((code, _)) = crate::passwords::totp_code(&entry.totp_secret, now) {
                                ui.ctx().copy_text(code);
                            }
                        }
                        if text_button(ui, "QR", 42.0) {
                            if browser.totp_qr.as_ref().is_some_and(|(id, _)| id == &entry.id) {
                                browser.totp_qr = None;
                            } else if let Some(png) = crate::passwords::totp_qr_png(&crate::passwords::totp_uri(
                                &entry.totp_secret,
                                &entry.username,
                                &entry.host,
                            )) {
                                if let Ok(image) = image::load_from_memory(&png) {
                                    let rgba = image.to_rgba8();
                                    let size = [rgba.width() as usize, rgba.height() as usize];
                                    let color = egui::ColorImage::from_rgba_unmultiplied(size, rgba.as_raw());
                                    let texture = ui.ctx().load_texture(
                                        format!("waterwolf-totp-qr-{}", entry.id),
                                        color,
                                        egui::TextureOptions::LINEAR,
                                    );
                                    browser.totp_qr = Some((entry.id.clone(), texture));
                                }
                            }
                        }
                    }
                    if text_button(ui, "Удалить", 76.0) {
                        actions.push(Action::RemovePassword(entry.id.clone()));
                    }
                });
                ui.separator();
            }
        });

        let weak = browser.passwords.weak_entries();
        let reused = browser.passwords.reused_passwords();
        let duplicate_groups = browser.passwords.duplicate_groups();
        internal_section(ui, "Аудит паролей", |ui| {
            if weak.is_empty() && reused.is_empty() && duplicate_groups.is_empty() {
                internal_muted(ui, "Слабых и повторяющихся паролей не найдено.");
                return;
            }
            if !weak.is_empty() {
                internal_muted(ui, &format!("Слабые пароли ({}): {}", weak.len(), weak.join(", ")));
            }
            if !reused.is_empty() {
                internal_muted(ui, &format!("Повторно используются ({}): {}", reused.len(), reused.join(", ")));
            }
            for group in &duplicate_groups {
                internal_muted(ui, &format!("Одинаковый пароль: {}", group.join(", ")));
            }
        });
        internal_section(ui, "Проверка email в утечках", |ui| {
            internal_muted(
                ui,
                "Проверка через HaveIBeenPwned требует API-ключ (задаётся в настройках → Пароли). Email никуда не отправляется, кроме запроса HIBP.",
            );
            ui.horizontal(|ui| {
                internal_input(ui, &mut browser.email_check_input, "user@example.com", 260.0);
                if text_button(ui, "Проверить email", 140.0)
                    && !browser.email_check_input.trim().is_empty()
                {
                    actions.push(Action::CheckEmailBreach(browser.email_check_input.clone()));
                }
            });
            if !browser.email_breach_status.is_empty() {
                internal_muted(ui, &browser.email_breach_status);
            }
        });

        let autofill = browser.passwords.autofill.clone();
        internal_section(ui, &format!("Адреса и карты ({})", autofill.len()), |ui| {
            if autofill.is_empty() {
                internal_muted(ui, "Нет сохранённых адресов и платёжных данных для автозаполнения форм.");
            }
            for entry in &autofill {
                ui.horizontal(|ui| {
                    ui.label(
                        egui::RichText::new(format!(
                            "{} · {} · {}",
                            if entry.kind == "card" { "Карта" } else { "Адрес" },
                            if entry.label.is_empty() { "Без названия" } else { entry.label.as_str() },
                            entry
                                .fields
                                .iter()
                                .map(|(key, value)| format!("{key}={value}"))
                                .collect::<Vec<_>>()
                                .join(", ")
                        ))
                        .font(theme::font(12.0))
                        .color(theme::text()),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if text_button(ui, "Удалить", 76.0) {
                            actions.push(Action::RemoveAutofill(entry.id.clone()));
                        }
                    });
                });
                ui.separator();
            }
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                internal_input(ui, &mut browser.autofill_label, "Название (Дом)", 160.0);
                internal_input(ui, &mut browser.autofill_kind, "address или card", 130.0);
            });
            ui.add(
                egui::TextEdit::multiline(&mut browser.autofill_fields_input)
                    .font(theme::font(11.5))
                    .text_color(theme::text())
                    .hint_text("name=Иван\nemail=ivan@example.com\nphone=+7...\naddress=...")
                    .desired_rows(3)
                    .desired_width(f32::INFINITY),
            );
            if text_button(ui, "Добавить данные", 150.0) {
                actions.push(Action::AddAutofill {
                    kind: if browser.autofill_kind.trim().is_empty() { "address".to_owned() } else { browser.autofill_kind.trim().to_owned() },
                    label: browser.autofill_label.clone(),
                    fields: browser.autofill_fields_input.clone(),
                });
            }
        });

        internal_section(ui, "Экспорт и импорт", |ui| {
            internal_muted(ui, "Экспорт создаёт JSON или CSV (если указать расширение .csv). Импорт понимает JSON и CSV Chrome/Edge/Firefox.");
            ui.horizontal(|ui| {
                if text_button(ui, "Экспорт паролей…", 150.0) {
                    actions.push(Action::ExportPasswords);
                }
                if text_button(ui, "Импорт паролей…", 150.0) {
                    actions.push(Action::ImportPasswords);
                }
            });
        });
    });
}

// ── Memory dashboard page (waterwolf://memory) ────────────────────────────

fn draw_memory_page(
    ui: &mut Ui,
    ctx: &egui::Context,
    browser: &mut Browser,
    actions: &mut Vec<Action>,
    rect: Rect,
) {
    let report = crate::engine::AppCore::memory_report();
    let loaded = browser.tabs.iter().filter(|tab| tab.webview.is_some()).count();
    let unloaded = browser.tabs.iter().filter(|tab| tab.is_unloaded()).count();
    let total_tabs = browser.tabs.len();
    let private_tabs = browser.tabs.iter().filter(|tab| tab.private).count();
    let budget = browser.settings.memory_budget_mb;
    let tabs_snapshot: Vec<(u64, String, String, bool, bool, bool)> = browser
        .tabs
        .iter()
        .map(|tab| {
            (
                tab.id,
                tab.display_title(),
                tab.url.as_ref().map(|url| url.to_string()).unwrap_or_default(),
                tab.webview.is_some(),
                tab.is_unloaded(),
                tab.private,
            )
        })
        .collect();
    ui.scope_builder(egui::UiBuilder::new().max_rect(rect), |ui| {
        let painter = ui.painter().clone();
        draw_vertical_gradient(&painter, rect, theme::start_top(), theme::start_bottom());
        let max_w = 900.0_f32.min(rect.width() - 40.0);
        let pad = ((rect.width() - max_w) / 2.0).max(20.0);
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.add_space(pad);
                    ui.vertical(|ui| {
                        ui.set_width(max_w);
                        ui.add_space(18.0);
                        ui.label(
                            egui::RichText::new("Память")
                                .font(theme::font_display(24.0))
                                .color(theme::text()),
                        );
                        ui.label(
                            egui::RichText::new(
                                "Сводка по процессам Waterwolf/WebView2 и вкладкам. Данные обновляются при открытии страницы и по кнопке.",
                            )
                            .font(theme::font(11.5))
                            .color(theme::text_muted()),
                        );
                        ui.add_space(12.0);
                        settings_card(ui, "Сводка", |ui| {
                            ui.label(
                                egui::RichText::new(format!(
                                    "Оболочка Waterwolf: {}",
                                    crate::timeutil::format_size(report.own)
                                ))
                                .font(theme::font(12.5))
                                .color(theme::text()),
                            );
                            ui.label(
                                egui::RichText::new(format!(
                                    "Всего процессы Waterwolf + WebView2 ({} шт.): {}",
                                    report.processes.len(),
                                    crate::timeutil::format_size(report.total)
                                ))
                                .font(theme::font(12.5))
                                .color(theme::text()),
                            );
                            ui.label(
                                egui::RichText::new(format!(
                                    "WebView2 (msedgewebview2.exe): {}",
                                    crate::timeutil::format_size(report.webview_total)
                                ))
                                .font(theme::font(12.0))
                                .color(theme::text_muted()),
                            );
                            ui.label(
                                egui::RichText::new(format!(
                                    "Вкладки: {total_tabs} · загружено {loaded} · выгружено {unloaded} · приватных {private_tabs} · бюджет памяти: {}",
                                    if budget == 0 {
                                        "без ограничения".to_owned()
                                    } else {
                                        format!("{budget} МБ")
                                    }
                                ))
                                .font(theme::font(11.5))
                                .color(theme::text_muted()),
                            );
                            ui.horizontal(|ui| {
                                if text_button(ui, "Обновить", 110.0) {
                                    ctx.request_repaint();
                                }
                                if text_button(ui, "Настройки", 110.0) {
                                    actions.push(Action::OpenSettings);
                                }
                            });
                        });
                        ui.add_space(10.0);
                        settings_card(ui, "Процессы", |ui| {
                            if report.processes.is_empty() {
                                ui.label(
                                    egui::RichText::new("Список процессов недоступен")
                                        .font(theme::font(11.5))
                                        .color(theme::text_muted()),
                                );
                            }
                            for process in &report.processes {
                                ui.horizontal(|ui| {
                                    ui.label(
                                        egui::RichText::new(if process.name.is_empty() {
                                            "process".to_owned()
                                        } else {
                                            process.name.clone()
                                        })
                                        .font(theme::font_semibold(12.0))
                                        .color(theme::text()),
                                    );
                                    ui.label(
                                        egui::RichText::new(format!("PID {}", process.pid))
                                            .font(theme::font(11.0))
                                            .color(theme::text_faint()),
                                    );
                                    if process.is_self {
                                        ui.label(
                                            egui::RichText::new("оболочка")
                                                .font(theme::font(11.0))
                                                .color(theme::accent()),
                                        );
                                    }
                                    ui.label(
                                        egui::RichText::new(crate::timeutil::format_size(
                                            process.working_set,
                                        ))
                                        .font(theme::font(11.5))
                                        .color(theme::text_muted()),
                                    );
                                });
                            }
                        });
                        ui.add_space(10.0);
                        settings_card(ui, "Вкладки", |ui| {
                            if tabs_snapshot.is_empty() {
                                ui.label(
                                    egui::RichText::new("Вкладок нет")
                                        .font(theme::font(11.5))
                                        .color(theme::text_muted()),
                                );
                            }
                            for (id, title, url, has_view, is_unloaded, is_private) in &tabs_snapshot {
                                ui.horizontal(|ui| {
                                    ui.label(
                                        egui::RichText::new(title)
                                            .font(theme::font(12.0))
                                            .color(theme::text()),
                                    );
                                    ui.label(
                                        egui::RichText::new(if *is_private {
                                            "приватная"
                                        } else if *is_unloaded {
                                            "выгружена"
                                        } else if *has_view {
                                            "загружена"
                                        } else {
                                            "стартовая"
                                        })
                                        .font(theme::font(11.0))
                                        .color(theme::text_faint()),
                                    );
                                    if text_button(ui, "Перейти", 80.0) {
                                        actions.push(Action::ActivateTab(*id));
                                    }
                                    if *has_view && !*is_unloaded {
                                        if text_button(ui, "Выгрузить", 96.0) {
                                            actions.push(Action::UnloadTab(*id));
                                        }
                                    }
                                });
                                if !url.is_empty() {
                                    ui.label(
                                        egui::RichText::new(library_link(url))
                                            .font(theme::font(10.5))
                                            .color(theme::text_faint()),
                                    );
                                }
                                ui.add_space(2.0);
                            }
                        });
                        ui.add_space(24.0);
                    });
                });
            });
    });
}


#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn calculator_handles_arithmetic_and_rejects_text() {
        assert_eq!(try_calculate("2+2*2"), Some(6.0));
        assert_eq!(try_calculate("(1+2)^3"), Some(27.0));
        assert_eq!(try_calculate("10/4"), Some(2.5));
        assert_eq!(try_calculate("2,5 * 2"), Some(5.0));
        assert_eq!(try_calculate("https://example.com"), None);
        assert_eq!(try_calculate("hello+world"), None);
        assert_eq!(try_calculate("1/0"), None);
        assert_eq!(format_calc_result(6.0), "6");
        assert_eq!(format_calc_result(2.5), "2.5");
    }
}
