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
        "Windows DPAPI"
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

    ctx.data_mut(|data| {
        data.insert_temp(
            Id::unique("waterwolf-maximized"),
            core.is_maximized(),
        );
    });
    let fullscreen = core.is_fullscreen();
    let vertical_tabs = browser.settings.vertical_tabs && !fullscreen;
    let sidebar_w = if vertical_tabs {
        theme::VERTICAL_TABS_W
    } else {
        0.0
    };
    let header_h = if vertical_tabs {
        theme::VERTICAL_HEADER_H
    } else {
        theme::CHROME_H
    };
    if !fullscreen {
        if vertical_tabs {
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
            );
        }
    }

    let content_rect = if fullscreen {
        window_rect
    } else {
        Rect::from_min_max(
            pos2(window_rect.left() + sidebar_w, top + header_h),
            window_rect.max,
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

    if !fullscreen {
        draw_menu(&ctx, &mut browser, actions, width, top, header_h);
        draw_tab_menu(&ctx, &mut browser, actions, width, window_rect.height());
    }
    draw_about(&ctx, &browser, actions);
    draw_quick_links_editor(&ctx, &mut browser, actions);
    draw_notice(&ctx, &mut browser);

    let needs_animation = browser
        .active_tab()
        .is_some_and(|tab| tab.is_loading() || tab.animating);
    if needs_animation {
        ctx.request_repaint();
    }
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
    painter.rect_filled(strip, 0.0, theme::bg_chrome());

    let controls_w = WIN_BTN_W * 3.0;
    let count = browser.tabs.len().max(1) as f32;
    let plus_w = 34.0;
    let left_pad = 8.0;
    let tabs_right_limit = width - controls_w - 4.0;
    let avail = (tabs_right_limit - left_pad - plus_w - 4.0).max(120.0);
    let tab_w = ((avail / count) - 2.0).clamp(96.0, 224.0);
    let tab_h = 34.0;
    let tab_bottom = strip.bottom();
    let radius = CornerRadius {
        nw: 9,
        ne: 9,
        sw: 0,
        se: 0,
    };
    let pointer = ctx.pointer_latest_pos();
    let mut x = left_pad;
    let mut last_right = left_pad;

    for index in 0..browser.tabs.len() {
        let tab_rect = Rect::from_min_size(pos2(x, tab_bottom - tab_h), vec2(tab_w, tab_h));
        if tab_rect.right() > tabs_right_limit - plus_w - 2.0 {
            break;
        }
        last_right = tab_rect.right();

        let tab_id = browser.tabs[index].id;
        let active = index == browser.active;
        let unloaded = browser.tabs[index].is_unloaded();
        let title = browser.tabs[index].display_title();
        let favicon_tex = browser.tabs[index]
            .favicon
            .as_ref()
            .map(|favicon| favicon.texture.id());
        let loading = browser.tabs[index].is_loading();

        let resp = ui
            .interact(
                tab_rect,
                Id::unique(("waterwolf-tab", tab_id)),
                Sense::click_and_drag(),
            )
            .on_hover_text(if unloaded {
                format!("{title} · выгружена из памяти, откроется при выборе")
            } else {
                title.clone()
            });

        if active {
            painter.rect_filled(tab_rect, radius, theme::bg_toolbar());
        } else if resp.hovered() {
            painter.rect_filled(tab_rect, radius, theme::overlay(16));
        }
        if browser.dragging_tab == Some(tab_id) {
            painter.rect_filled(tab_rect, radius, theme::overlay(28));
        }

        let close_rect = Rect::from_center_size(
            pos2(tab_rect.right() - 18.0, tab_rect.center().y),
            vec2(22.0, 22.0),
        );
        let show_close = active || resp.hovered();
        let close_hovered = show_close && pointer.is_some_and(|p| close_rect.contains(p));

        // Favicon (or a globe placeholder for pages without one).
        let fav_center = pos2(tab_rect.left() + 16.0, tab_rect.center().y);
        let fav_rect = Rect::from_center_size(fav_center, vec2(16.0, 16.0));
        match favicon_tex {
            Some(texture_id) => {
                painter.image(texture_id, fav_rect, uv_full(), Color32::WHITE);
            },
            None => {
                draw_icon_globe(
                    &painter,
                    fav_center,
                    if active {
                        theme::text_muted()
                    } else {
                        theme::text_faint()
                    },
                );
            },
        }

        // Title
        let title_left = tab_rect.left() + 30.0;
        let title_right = if show_close {
            close_rect.left() - 2.0
        } else {
            tab_rect.right() - 8.0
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

        // Loading dot for background tabs (hidden while the close button is shown).
        if loading && !show_close {
            painter.circle_filled(
                pos2(tab_rect.right() - 10.0, tab_rect.center().y),
                2.5,
                theme::accent(),
            );
        }

        // Close button
        if show_close {
            if close_hovered {
                painter.rect_filled(close_rect, CornerRadius::same(6), theme::overlay(30));
            }
            let c = close_rect.center();
            let s = 4.2;
            let stroke = Stroke::new(
                1.6,
                if close_hovered {
                    theme::text()
                } else {
                    theme::text_muted()
                },
            );
            painter.line_segment([pos2(c.x - s, c.y - s), pos2(c.x + s, c.y + s)], stroke);
            painter.line_segment([pos2(c.x - s, c.y + s), pos2(c.x + s, c.y - s)], stroke);
        }

        if resp.drag_started() {
            browser.dragging_tab = Some(tab_id);
        }
        if browser.dragging_tab == Some(tab_id) {
            if resp.dragged() {
                if let Some(pointer) = pointer {
                    let slot = (((pointer.x - left_pad) / (tab_w + 2.0)).floor() as isize)
                        .clamp(0, browser.tabs.len().saturating_sub(1) as isize)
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
            }
        }

        x = tab_rect.right() + 2.0;
    }

    // "+" new tab button
    let plus_rect = Rect::from_min_size(
        pos2(
            (last_right + 4.0).min(tabs_right_limit - plus_w - 4.0),
            tab_bottom - tab_h + 3.0,
        ),
        vec2(28.0, 28.0),
    );
    let plus_resp = ui
        .interact(plus_rect, Id::unique("waterwolf-new-tab"), Sense::click())
        .on_hover_text("Новая вкладка (Ctrl+T)");
    if plus_resp.hovered() {
        painter.rect_filled(plus_rect, CornerRadius::same(7), theme::overlay(20));
    }
    let c = plus_rect.center();
    let stroke = Stroke::new(
        1.7,
        if plus_resp.hovered() {
            theme::text()
        } else {
            theme::text_muted()
        },
    );
    painter.line_segment([pos2(c.x - 6.0, c.y), pos2(c.x + 6.0, c.y)], stroke);
    painter.line_segment([pos2(c.x, c.y - 6.0), pos2(c.x, c.y + 6.0)], stroke);
    if plus_resp.clicked() {
        actions.push(Action::NewTab);
    }

    // Draggable title bar area between the "+" button and the window controls.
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

/// Unified single-row header for vertical tabs: sidebar header, navigation
/// buttons, omnibox, volume, Waterwolf menu and window controls all share one
/// row so no empty second title bar is left above the page.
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
    let sidebar_w = theme::VERTICAL_TABS_W;
    let controls_w = WIN_BTN_W * 3.0;

    let main_header = Rect::from_min_size(
        pos2(sidebar_w, top),
        vec2((width - sidebar_w).max(0.0), header_h),
    );
    painter.rect_filled(main_header, 0.0, theme::bg_toolbar());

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

    draw_vertical_tabs(ui, ctx, browser, actions, window_rect);
    draw_toolbar(
        ui,
        ctx,
        browser,
        actions,
        sidebar_w,
        (width - sidebar_w - controls_w).max(160.0),
        top,
        header_h,
    );
    draw_window_controls(ui, &painter, ctx, actions, width, top, header_h);

    painter.line_segment(
        [
            pos2(sidebar_w - 0.5, top),
            pos2(sidebar_w - 0.5, window_rect.bottom()),
        ],
        Stroke::new(1.0, theme::border_subtle()),
    );
    painter.line_segment(
        [
            pos2(sidebar_w, top + header_h - 0.5),
            pos2(width, top + header_h - 0.5),
        ],
        Stroke::new(1.0, theme::border_subtle()),
    );
}

/// Firefox-style compact vertical tab sidebar on the left edge.
fn draw_vertical_tabs(
    ui: &mut Ui,
    ctx: &egui::Context,
    browser: &mut Browser,
    actions: &mut Vec<Action>,
    window_rect: Rect,
) {
    let painter = ui.painter().clone();
    let sidebar = Rect::from_min_max(
        pos2(window_rect.left(), window_rect.top()),
        pos2(
            window_rect.left() + theme::VERTICAL_TABS_W,
            window_rect.bottom(),
        ),
    );
    painter.rect_filled(sidebar, 0.0, theme::bg_chrome());
    painter.line_segment(
        [
            pos2(sidebar.right() - 0.5, sidebar.top()),
            pos2(sidebar.right() - 0.5, sidebar.bottom()),
        ],
        Stroke::new(1.0, theme::border_subtle()),
    );

    let header = Rect::from_min_size(
        pos2(sidebar.left() + 10.0, sidebar.top()),
        vec2(sidebar.width() - 20.0, theme::VERTICAL_HEADER_H),
    );
    painter.text(
        pos2(header.left() + 2.0, header.center().y),
        Align2::LEFT_CENTER,
        "Вкладки",
        theme::font_semibold(11.5),
        theme::text_muted(),
    );
    let plus_rect = Rect::from_center_size(
        pos2(header.right() - 10.0, header.center().y),
        vec2(22.0, 22.0),
    );
    let plus_resp = ui
        .interact(plus_rect, Id::unique("waterwolf-vtab-new"), Sense::click())
        .on_hover_text("Новая вкладка (Ctrl+T)");
    if plus_resp.hovered() {
        painter.rect_filled(plus_rect, CornerRadius::same(5), theme::overlay(20));
    }
    let plus_color = if plus_resp.hovered() {
        theme::text()
    } else {
        theme::text_muted()
    };
    let c = plus_rect.center();
    let stroke = Stroke::new(1.6, plus_color);
    painter.line_segment([pos2(c.x - 5.0, c.y), pos2(c.x + 5.0, c.y)], stroke);
    painter.line_segment([pos2(c.x, c.y - 5.0), pos2(c.x, c.y + 5.0)], stroke);
    if plus_resp.clicked() {
        actions.push(Action::NewTab);
    }

    let list_rect = Rect::from_min_max(
        pos2(
            sidebar.left() + 4.0,
            sidebar.top() + theme::VERTICAL_HEADER_H + 2.0,
        ),
        pos2(sidebar.right() - 4.0, sidebar.bottom() - 4.0),
    );
    let row_h = 28.0;
    let gap = 2.0;
    let pointer = ctx.pointer_latest_pos();
    let tab_count = browser.tabs.len();
    ui.scope_builder(egui::UiBuilder::new().max_rect(list_rect), |ui| {
        egui::ScrollArea::vertical()
            .id_salt("waterwolf-vtabs-scroll")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = gap;
                let content_top = ui.cursor().top();
                for index in 0..tab_count {
                    let tab_id = browser.tabs[index].id;
                    let active = index == browser.active;
                    let unloaded = browser.tabs[index].is_unloaded();
                    let title = browser.tabs[index].display_title();
                    let favicon_tex = browser.tabs[index]
                        .favicon
                        .as_ref()
                        .map(|favicon| favicon.texture.id());
                    let loading = browser.tabs[index].is_loading();
                    let (row_rect, resp) =
                        ui.allocate_exact_size(vec2(ui.available_width(), row_h), Sense::click_and_drag());
                    let resp = resp.on_hover_text(if unloaded {
                        format!("{title} · выгружена из памяти, откроется при выборе")
                    } else {
                        title.clone()
                    });
                    if active {
                        painter.rect_filled(row_rect, CornerRadius::same(6), theme::overlay(28));
                    } else if resp.hovered() {
                        painter.rect_filled(row_rect, CornerRadius::same(6), theme::overlay(14));
                    }
                    if browser.dragging_tab == Some(tab_id) {
                        painter.rect_filled(row_rect, CornerRadius::same(6), theme::overlay(34));
                    }
                    let close_rect = Rect::from_center_size(
                        pos2(row_rect.right() - 13.0, row_rect.center().y),
                        vec2(18.0, 18.0),
                    );
                    let show_close = active || resp.hovered();
                    let close_hovered = show_close && pointer.is_some_and(|p| close_rect.contains(p));
                    let fav_center = pos2(row_rect.left() + 14.0, row_rect.center().y);
                    let fav_rect = Rect::from_center_size(fav_center, vec2(14.0, 14.0));
                    match favicon_tex {
                        Some(texture_id) => {
                            painter.image(texture_id, fav_rect, uv_full(), Color32::WHITE);
                        },
                        None => {
                            draw_icon_globe(
                                &painter,
                                fav_center,
                                if active {
                                    theme::text_muted()
                                } else {
                                    theme::text_faint()
                                },
                            );
                        },
                    }
                    let title_left = row_rect.left() + 25.0;
                    let title_right = if show_close {
                        close_rect.left() - 1.0
                    } else {
                        row_rect.right() - 6.0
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
                        theme::font(12.0),
                        color,
                        (title_right - title_left).max(10.0),
                    );
                    painter.galley(
                        pos2(title_left, row_rect.center().y - galley.size().y / 2.0),
                        galley,
                        color,
                    );
                    if loading && !show_close {
                        painter.circle_filled(
                            pos2(row_rect.right() - 9.0, row_rect.center().y),
                            2.2,
                            theme::accent(),
                        );
                    }
                    if show_close {
                        if close_hovered {
                            painter.rect_filled(close_rect, CornerRadius::same(4), theme::overlay(30));
                        }
                        let cc = close_rect.center();
                        let s = 3.6;
                        let close_stroke = Stroke::new(
                            1.5,
                            if close_hovered {
                                theme::text()
                            } else {
                                theme::text_muted()
                            },
                        );
                        painter.line_segment(
                            [pos2(cc.x - s, cc.y - s), pos2(cc.x + s, cc.y + s)],
                            close_stroke,
                        );
                        painter.line_segment(
                            [pos2(cc.x - s, cc.y + s), pos2(cc.x + s, cc.y - s)],
                            close_stroke,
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
                        }
                    }
                }
                ui.add_space(4.0);
            });
    });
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
) {
    let painter = ui.painter().clone();
    let bar = Rect::from_min_size(pos2(left, top), vec2(width, height));
    let bar_right = bar.right();
    painter.rect_filled(bar, 0.0, theme::bg_toolbar());

    let active = browser.active_tab();
    let can_back = active.is_some_and(|tab| tab.can_go_back);
    let can_forward = active.is_some_and(|tab| tab.can_go_forward);
    let loading = active.is_some_and(|tab| tab.is_loading());
    let has_webview = active.is_some_and(|tab| !tab.is_start_page());

    let button_size = 32.0;
    let cy = bar.center().y;
    let mut x = left + 8.0;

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
        has_webview,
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
        "Домашняя страница",
        draw_icon_home,
    ) {
        actions.push(Action::Home);
    }
    x += button_size + 6.0;

    // ── Omnibox ──────────────────────────────────────────────────────────
    let right_side = 158.0;
    let omni_rect = Rect::from_min_max(pos2(x, cy - 16.0), pos2(bar_right - right_side, cy + 16.0));
    let focused = browser.address_editing;
    let hovered = ctx
        .pointer_latest_pos()
        .is_some_and(|pointer| omni_rect.contains(pointer));
    let bg = if focused {
        theme::bg_omnibox_focus()
    } else {
        theme::bg_omnibox()
    };
    let border = if focused {
        theme::border_focus()
    } else if hovered {
        theme::border_focus()
    } else {
        theme::border_subtle()
    };
    painter.rect_filled(omni_rect, CornerRadius::same(8), bg);
    painter.rect_stroke(
        omni_rect,
        CornerRadius::same(8),
        Stroke::new(1.0, border),
        StrokeKind::Inside,
    );

    let icon_center = pos2(omni_rect.left() + 16.0, omni_rect.center().y);
    let address = browser.address.as_str();
    let looks_like_url = address.contains("://")
        || address.starts_with("about:")
        || address.starts_with("localhost")
        || address.starts_with("127.0.0.1");
    if address.is_empty() || (focused && !looks_like_url) {
        draw_icon_search(
            &painter,
            icon_center,
            if focused {
                theme::accent()
            } else {
                theme::text_muted()
            },
        );
    } else if address.starts_with("https://") {
        draw_icon_lock(&painter, icon_center, theme::text_muted());
    } else {
        draw_icon_globe(&painter, icon_center, theme::text_muted());
    }

    let omni_font = theme::font(13.5);
    let omni_row_h = ctx.fonts_mut(|fonts| fonts.row_height(&omni_font));
    let star_url = browser
        .active_tab()
        .filter(|tab| tab.webview.is_some())
        .and_then(|tab| tab.url.as_ref())
        .filter(|url| url.scheme() == "http" || url.scheme() == "https")
        .map(|url| url.to_string());
    let bookmarked = star_url
        .as_deref()
        .is_some_and(|url| browser.store.is_bookmarked(url));
    let star_rect = Rect::from_center_size(
        pos2(omni_rect.right() - 20.0, omni_rect.center().y),
        vec2(24.0, 24.0),
    );
    let text_right = if star_url.is_some() {
        omni_rect.right() - 36.0
    } else {
        omni_rect.right() - 10.0
    };
    let text_rect = Rect::from_min_max(
        pos2(
            omni_rect.left() + 30.0,
            omni_rect.center().y - omni_row_h / 2.0,
        ),
        pos2(text_right, omni_rect.center().y + omni_row_h / 2.0),
    );

    let query = browser.address.clone();
    if browser.omni_prev_text != query {
        browser.omni_prev_text = query.clone();
        browser.omni_selected = None;
        browser.omni_dismissed = false;
    }
    let suggestions: Vec<crate::store::Suggestion> =
        if browser.address_editing && !browser.omni_dismissed && !query.trim().is_empty() {
            let key = (query.clone(), browser.store.generation());
            if browser.omni_suggestions_key != key {
                browser.omni_suggestions = browser.store.suggestions(&query, 6);
                browser.omni_suggestions_key = key;
            }
            browser.omni_suggestions.clone()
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
            let target = match browser.omni_selected {
                Some(index) => suggestions[index].url.clone(),
                None => query.trim().to_owned(),
            };
            browser.omni_selected = None;
            browser.surrender_focus = true;
            if !target.is_empty() {
                actions.push(Action::Navigate(target));
            }
        }
    }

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
                "Поиск в {} или введите адрес",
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
            .active_tab()
            .and_then(|tab| tab.url.as_ref())
            .map(display_url)
            .unwrap_or_default();
        ctx.memory_mut(|memory| memory.surrender_focus(omnibox_id()));
        browser.address_editing = false;
        actions.push(Action::FocusWebview);
    }

    if star_url.is_some() {
        let star_response = ui
            .interact(star_rect, Id::unique("waterwolf-star"), Sense::click())
            .on_hover_text(if bookmarked {
                "Убрать из закладок (Ctrl+D)"
            } else {
                "Добавить в закладки (Ctrl+D)"
            });
        if star_response.hovered() {
            painter.rect_filled(star_rect, CornerRadius::same(6), theme::overlay(20));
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

    if browser.address_editing && !suggestions.is_empty() {
        egui::Area::new(Id::unique("waterwolf-omni-suggestions"))
            .order(egui::Order::Foreground)
            .fixed_pos(omni_rect.left_bottom() + vec2(0.0, 4.0))
            .show(ctx, |ui| {
                popup_frame().show(ui, |ui| {
                    ui.set_width((omni_rect.width() - 12.0).max(260.0));
                    ui.spacing_mut().item_spacing.y = 2.0;
                    for (index, suggestion) in suggestions.iter().enumerate() {
                        let selected = browser.omni_selected == Some(index);
                        let (rect, resp) = ui
                            .allocate_exact_size(vec2(ui.available_width(), 44.0), Sense::click());
                        if selected || resp.hovered() {
                            ui.painter().rect_filled(
                                rect,
                                CornerRadius::same(6),
                                if selected {
                                    theme::overlay(30)
                                } else {
                                    theme::overlay(18)
                                },
                            );
                        }
                        let icon_center = pos2(rect.left() + 18.0, rect.center().y);
                        match suggestion.kind {
                            crate::store::SuggestionKind::Bookmark => {
                                draw_icon_star(ui.painter(), icon_center, theme::accent(), true);
                            },
                            crate::store::SuggestionKind::History => {
                                draw_icon_history(ui.painter(), icon_center, theme::text_muted());
                            },
                        }
                        let title = ellipsized(
                            ui.painter(),
                            &suggestion.title,
                            theme::font(13.0),
                            theme::text(),
                            rect.width() - 52.0,
                        );
                        ui.painter()
                            .galley(pos2(rect.left() + 36.0, rect.top() + 5.0), title, theme::text());
                        let url = ellipsized(
                            ui.painter(),
                            &suggestion.url,
                            theme::font(11.5),
                            theme::text_muted(),
                            rect.width() - 52.0,
                        );
                        ui.painter().galley(
                            pos2(rect.left() + 36.0, rect.top() + 23.0),
                            url,
                            theme::text_muted(),
                        );
                        if resp.clicked() {
                            browser.omni_selected = None;
                            browser.surrender_focus = true;
                            actions.push(Action::Navigate(suggestion.url.clone()));
                        }
                    }
                });
            });
    }

    // ── Volume (browser-wide) ─────────────────────────────────────────────
    let volume = browser.settings.volume.clamp(0.0, 1.0);
    let slider_rect = Rect::from_center_size(pos2(bar_right - 110.0, cy), vec2(76.0, 18.0));
    let (volume_change, slider_resp) =
        slider_control(ui, slider_rect, Id::unique("waterwolf-volume-slider"), volume);
    let _ = slider_resp.on_hover_text(format!("Громкость: {}%", (volume * 100.0).round() as i32));
    if let Some(value) = volume_change {
        if (value - volume).abs() > 0.001 {
            actions.push(Action::SetVolume(value));
        }
    }
    let speaker_rect = Rect::from_center_size(pos2(bar_right - 56.0, cy), vec2(28.0, 28.0));
    let speaker_response = ui
        .interact(
            speaker_rect,
            Id::unique("waterwolf-volume-mute"),
            Sense::click(),
        )
        .on_hover_text(if volume > 0.001 {
            "Выключить звук"
        } else {
            "Включить звук"
        });
    if speaker_response.hovered() {
        painter.rect_filled(speaker_rect, CornerRadius::same(6), theme::overlay(20));
    }
    let speaker_color = if speaker_response.hovered() {
        theme::text()
    } else {
        theme::text_muted()
    };
    draw_icon_volume(&painter, speaker_rect.center(), speaker_color, volume);
    if speaker_response.clicked() {
        let target = if volume > 0.001 {
            0.0
        } else {
            browser.volume_before_mute.clamp(0.05, 1.0)
        };
        actions.push(Action::SetVolume(target));
    }

    // ── Waterwolf menu button (wolf logo) ──────────────────────────────────
    let menu_rect = Rect::from_center_size(pos2(bar_right - 21.0, cy), vec2(30.0, 30.0));
    let menu_response = ui
        .interact(menu_rect, Id::unique("waterwolf-menu"), Sense::click())
        .on_hover_text("Меню Waterwolf");
    if browser.menu_open || menu_response.hovered() {
        painter.rect_filled(
            menu_rect,
            CornerRadius::same(7),
            if browser.menu_open {
                theme::overlay(32)
            } else {
                theme::overlay(18)
            },
        );
    }
    if let Some(textures) = &browser.textures {
        painter.image(
            textures.logo_small.id(),
            menu_rect.shrink(3.0),
            uv_full(),
            Color32::WHITE,
        );
    }
    if menu_response.clicked() {
        actions.push(Action::ToggleMenu);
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
        painter.rect_filled(rect, CornerRadius::same(7), theme::overlay(20));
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

    if tab.is_loading() {
        let time = ctx.input(|i| i.time) as f32;
        let track = Rect::from_min_size(content_rect.min, vec2(content_rect.width(), 2.5));
        painter.rect_filled(track, 0.0, theme::overlay(22));
        let segment = content_rect.width() * 0.28;
        let travel = content_rect.width() + segment;
        let phase = (time * 0.75).fract();
        let left = content_rect.left() - segment + travel * phase;
        let seg = Rect::from_min_max(
            pos2(left.max(content_rect.left()), track.top()),
            pos2(
                (left + segment).min(content_rect.right()),
                track.bottom(),
            ),
        );
        if seg.width() > 1.0 {
            painter.rect_filled(seg, 0.0, theme::accent());
        }
    }

    if let Some(status) = &tab.status_text {
        if !status.is_empty() {
            let galley = ellipsized(
                painter,
                status,
                theme::font(12.0),
                theme::text(),
                (content_rect.width() * 0.6).max(120.0),
            );
            let pad = vec2(10.0, 5.0);
            let size = galley.size() + pad * 2.0;
            let rect = Rect::from_min_size(
                pos2(content_rect.left() + 8.0, content_rect.bottom() - size.y - 8.0),
                size,
            );
            painter.rect_filled(rect, CornerRadius::same(6), theme::panel_bg());
            painter.rect_stroke(
                rect,
                CornerRadius::same(6),
                Stroke::new(1.0, theme::border_subtle()),
                StrokeKind::Inside,
            );
            painter.galley(rect.min + pad, galley, theme::text());
        }
    }
}

// ── Start page ────────────────────────────────────────────────────────────

fn draw_start_page(
    ui: &mut Ui,
    ctx: &egui::Context,
    browser: &mut Browser,
    actions: &mut Vec<Action>,
    rect: Rect,
) {
    let painter = ui.painter().with_clip_rect(rect);
    draw_vertical_gradient(&painter, rect, theme::start_top(), theme::start_bottom());

    // Faint painting of a wolf in a moonlit winter night behind the start page.
    if !theme::is_light() {
    if let Some(texture) = browser.start_icons.wallpaper(ctx) {
        let tex_size = texture.resolution_vec2();
        let scale = (rect.width() / tex_size.x).max(rect.height() / tex_size.y);
        let image_rect = Rect::from_center_size(rect.center(), tex_size * scale);
        painter.image(
            texture.id(),
            image_rect,
            uv_full(),
            Color32::from_white_alpha(46),
        );
        let fade = 150.0_f32.min(rect.height() * 0.22);
        let top_fade = Rect::from_min_size(rect.left_top(), vec2(rect.width(), fade));
        draw_vertical_gradient(
            &painter,
            top_fade,
            theme::start_top(),
            Color32::from_rgba_premultiplied(0, 0, 0, 0),
        );
        let bottom_fade = Rect::from_min_max(pos2(rect.left(), rect.bottom() - fade), rect.right_bottom());
        draw_vertical_gradient(
            &painter,
            bottom_fade,
            Color32::from_rgba_premultiplied(0, 0, 0, 0),
            theme::start_bottom(),
        );
    }
    }

    let background = ui.interact(rect, Id::unique("waterwolf-start-bg"), Sense::click());
    if background.clicked() {
        ctx.memory_mut(|memory| memory.surrender_focus(start_search_id()));
        browser.webview_focused = false;
    }

    let center_x = rect.center().x;
    let anchor_y = rect.top() + (rect.height() * 0.24).max(96.0);

    if let Some(textures) = &browser.textures {
        let logo_size = 116.0;
        let logo_rect = Rect::from_center_size(pos2(center_x, anchor_y), vec2(logo_size, logo_size));
        painter.image(textures.logo_large.id(), logo_rect, uv_full(), Color32::WHITE);
    }

    painter.text(
        pos2(center_x, anchor_y + 90.0),
        Align2::CENTER_CENTER,
        "Waterwolf",
        theme::font_display(29.0),
        theme::text(),
    );

    let private_tab = browser.active_tab().is_some_and(|tab| tab.private);
    if private_tab {
        let hint = "Приватная вкладка — история, cookies и данные сайтов не сохраняются";
        let galley = ellipsized(
            &painter,
            hint,
            theme::font(12.5),
            theme::accent(),
            (rect.width() - 80.0).max(200.0),
        );
        let pill = Rect::from_center_size(
            pos2(center_x, anchor_y + 122.0),
            galley.size() + vec2(24.0, 10.0),
        );
        painter.rect_filled(pill, CornerRadius::same(11), theme::overlay(18));
        painter.rect_stroke(
            pill,
            CornerRadius::same(11),
            Stroke::new(1.0, theme::border_subtle()),
            StrokeKind::Inside,
        );
        painter.galley(pill.center() - galley.size() / 2.0, galley, theme::accent());
    }

    // Search box
    let search_width = (rect.width() * 0.5).clamp(360.0, 640.0);
    let search_height = 46.0;
    let search_rect = Rect::from_center_size(
        pos2(center_x, anchor_y + 160.0),
        vec2(search_width, search_height),
    );
    let search_id = start_search_id();
    let focused = ctx.memory(|memory| memory.has_focus(search_id));
    let hovered = ctx
        .pointer_latest_pos()
        .is_some_and(|pointer| search_rect.contains(pointer));
    painter.rect_filled(search_rect, CornerRadius::same(23), theme::bg_omnibox());
    painter.rect_stroke(
        search_rect,
        CornerRadius::same(23),
        Stroke::new(
            1.0,
            if focused {
                theme::border_focus()
            } else if hovered {
                theme::border_focus()
            } else {
                theme::border_subtle()
            },
        ),
        StrokeKind::Inside,
    );
    draw_icon_search(
        &painter,
        pos2(search_rect.left() + 21.0, search_rect.center().y),
        if focused {
            theme::accent()
        } else {
            theme::text_muted()
        },
    );

    let search_font = theme::font(15.0);
    let search_row_h = ctx.fonts_mut(|fonts| fonts.row_height(&search_font));
    let text_rect = Rect::from_min_max(
        pos2(
            search_rect.left() + 40.0,
            search_rect.center().y - search_row_h / 2.0,
        ),
        pos2(
            search_rect.right() - 16.0,
            search_rect.center().y + search_row_h / 2.0,
        ),
    );
    let search_response = ui.put(
        text_rect,
        egui::TextEdit::singleline(&mut browser.newtab_query)
            .id(search_id)
            .frame(egui::Frame::NONE)
            .margin(Margin::symmetric(0, 0))
            .font(search_font)
            .align(Align2::LEFT_CENTER)
            .text_color(theme::text())
            .hint_text("Поиск или введите адрес")
            .desired_width(text_rect.width()),
    );
    if browser.focus_start_search {
        search_response.request_focus();
        browser.focus_start_search = false;
    }
    if search_response.has_focus() {
        browser.webview_focused = false;
    }
    if search_response.lost_focus() && ctx.input(|i| i.key_pressed(egui::Key::Enter)) {
        let text = browser.newtab_query.clone();
        if !text.trim().is_empty() {
            actions.push(Action::Navigate(text));
        }
    }

    let edit_w = 190.0;
    let edit_rect = Rect::from_min_size(
        pos2(rect.right() - 20.0 - edit_w, rect.top() + 18.0),
        vec2(edit_w, 30.0),
    );
    let edit_resp = ui
        .interact(
            edit_rect,
            Id::unique("waterwolf-quick-links-edit"),
            Sense::click(),
        )
        .on_hover_text("Добавить, изменить или удалить плитки на стартовой");
    let edit_hovered = edit_resp.hovered();
    painter.rect_filled(
        edit_rect,
        CornerRadius::same(8),
        if edit_hovered {
            theme::overlay(24)
        } else {
            theme::overlay(12)
        },
    );
    painter.rect_stroke(
        edit_rect,
        CornerRadius::same(8),
        Stroke::new(
            1.0,
            if edit_hovered {
                theme::border_focus()
            } else {
                theme::border_subtle()
            },
        ),
        StrokeKind::Inside,
    );
    painter.text(
        edit_rect.center(),
        Align2::CENTER_CENTER,
        "Изменить быстрые ссылки",
        theme::font_semibold(12.0),
        theme::text(),
    );
    if edit_resp.clicked() {
        actions.push(Action::OpenQuickLinksEditor);
    }

    // Quick links
    let tile_h = 82.0;
    let gap = 10.0;
    let tiles = &browser.store.quick_links;
    let max_w = (rect.width() - 48.0).max(200.0);
    let base_y = search_rect.bottom() + 34.0;
    if tiles.is_empty() {
        painter.text(
            pos2(center_x, base_y + 26.0),
            Align2::CENTER_CENTER,
            "Нет быстрых ссылок",
            theme::font(13.0),
            theme::text_muted(),
        );
        painter.text(
            pos2(center_x, base_y + 48.0),
            Align2::CENTER_CENTER,
            "Нажмите «Изменить быстрые ссылки» справа сверху, чтобы добавить",
            theme::font(11.0),
            theme::text_faint(),
        );
    } else {
        let max_cols = (((max_w + gap) / (88.0 + gap)).floor() as usize).max(1);
        let per_row = max_cols.min(tiles.len()).max(1);
        let tile_w = if tiles.len() <= per_row {
            let count = tiles.len() as f32;
            ((max_w - (count - 1.0) * gap) / count).clamp(60.0, 88.0)
        } else {
            88.0
        };
        for (row_index, row) in tiles.chunks(per_row).enumerate() {
            let count = row.len() as f32;
            let row_w = count * tile_w + (count - 1.0) * gap;
            let mut tile_x = center_x - row_w / 2.0;
            let tile_y = base_y + row_index as f32 * (tile_h + gap);
            for (col_index, link) in row.iter().enumerate() {
                let name = link.name.as_str();
                let url = link.url.as_str();
                let tile_rect = Rect::from_min_size(pos2(tile_x, tile_y), vec2(tile_w, tile_h));
                let resp = ui
                    .interact(
                        tile_rect,
                        Id::unique(("waterwolf-tile", row_index, col_index, url)),
                        Sense::click(),
                    )
                    .on_hover_text(url);
                if resp.hovered() {
                    painter.rect_filled(tile_rect, CornerRadius::same(12), theme::overlay(14));
                }
                let circle = pos2(tile_rect.center().x, tile_rect.top() + 27.0);
                let icon = browser.start_icons.texture(ctx, link);
                match icon {
                    Some(texture) => {
                        let chip = Rect::from_center_size(circle, vec2(36.0, 36.0));
                        painter.rect_filled(chip, CornerRadius::same(10), Color32::from_rgb(0xf2, 0xf5, 0xfa));
                        let icon_rect = Rect::from_center_size(circle, vec2(26.0, 26.0));
                        painter.image(texture.id(), icon_rect, uv_full(), Color32::WHITE);
                    },
                    None => {
                        let color = link.color();
                        painter.circle_filled(circle, 19.0, Color32::from_rgb(color[0], color[1], color[2]));
                        let letter = name.chars().next().unwrap_or('?').to_string();
                        painter.text(
                            circle,
                            Align2::CENTER_CENTER,
                            letter,
                            theme::font_semibold(16.0),
                            Color32::WHITE,
                        );
                    },
                }
                let galley = ellipsized(&painter, name, theme::font(12.0), theme::text_muted(), tile_w - 4.0);
                painter.galley(
                    pos2(
                        tile_rect.center().x - galley.size().x / 2.0,
                        tile_rect.top() + 54.0,
                    ),
                    galley,
                    theme::text_muted(),
                );
                if resp.clicked() {
                    actions.push(Action::Navigate(url.to_owned()));
                }
                tile_x += tile_w + gap;
            }
        }
    }

    painter.text(
        pos2(center_x, rect.bottom() - 22.0),
        Align2::CENTER_CENTER,
        &format!("Waterwolf {} · движок {} · Rust", crate::VERSION, engine_name()),
        theme::font(11.5),
        theme::text_faint(),
    );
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

fn draw_menu(
    ctx: &egui::Context,
    browser: &mut Browser,
    actions: &mut Vec<Action>,
    width: f32,
    top: f32,
    header_h: f32,
) {
    if !browser.menu_open {
        return;
    }
    let anchor = pos2(width - 8.0, top + header_h + 2.0);
    let vertical_tabs = browser.settings.vertical_tabs;
    let area = egui::Area::new(Id::unique("waterwolf-menu-popup"))
        .order(egui::Order::Foreground)
        .fixed_pos(anchor)
        .pivot(Align2::RIGHT_TOP)
        .show(ctx, |ui| {
            egui::Frame::new()
                .fill(theme::panel_bg())
                .stroke(Stroke::new(1.0, theme::border_subtle()))
                .corner_radius(CornerRadius::same(10))
                .inner_margin(Margin::symmetric(6, 6))
                .shadow(egui::epaint::Shadow {
                    offset: [0, 6],
                    blur: 18,
                    spread: 0,
                    color: Color32::from_black_alpha(120),
                })
                .show(ui, |ui| {
                    ui.set_width(248.0);
                    ui.spacing_mut().item_spacing.y = 2.0;
                    menu_item(ui, "Новая вкладка", Some("Ctrl+T"), actions, Action::NewTab);
                    menu_item(
                        ui,
                        "Новая приватная вкладка",
                        Some("Ctrl+Shift+P"),
                        actions,
                        Action::NewPrivateTab,
                    );
                    menu_item(ui, "Обновить", Some("F5"), actions, Action::Reload);
                    menu_item(ui, "Назад", Some("Alt+←"), actions, Action::Back);
                    menu_item(ui, "Вперёд", Some("Alt+→"), actions, Action::Forward);
                    menu_separator(ui);
                    menu_item(ui, "История", Some("Ctrl+H"), actions, Action::OpenHistory);
                    menu_item(ui, "Загрузки", Some("Ctrl+J"), actions, Action::OpenDownloads);
                    menu_item(
                        ui,
                        "Закладки",
                        Some("Ctrl+Shift+O"),
                        actions,
                        Action::OpenBookmarks,
                    );
                    menu_item(ui, "Пароли", None, actions, Action::OpenPasswords);
                    menu_item(ui, "Память", None, actions, Action::OpenMemoryPage);
                    menu_separator(ui);
                    menu_item(ui, "Найти на странице", Some("Ctrl+F"), actions, Action::FindOpen);
                    menu_item(ui, "Печать…", Some("Ctrl+P"), actions, Action::PrintPage);
                    menu_item(ui, "Сохранить в PDF", None, actions, Action::SavePdf);
                    menu_item(
                        ui,
                        "Скриншот страницы",
                        Some("Ctrl+Shift+S"),
                        actions,
                        Action::ScreenshotPage,
                    );
                    menu_item(
                        ui,
                        "Инструменты разработчика",
                        Some("F12"),
                        actions,
                        Action::OpenDevTools,
                    );
                    menu_separator(ui);
                    menu_item(
                        ui,
                        "Вкладки слева",
                        if vertical_tabs { Some("вкл") } else { None },
                        actions,
                        Action::ToggleVerticalTabs,
                    );
                    menu_item(ui, "Настройки", None, actions, Action::OpenSettings);
                    menu_separator(ui);
                    menu_item(ui, "О Waterwolf", None, actions, Action::OpenAbout);
                    menu_item(ui, "Выход", None, actions, Action::Quit);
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
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 30.0), Sense::click());
    if resp.hovered() {
        ui.painter()
            .rect_filled(rect, CornerRadius::same(6), theme::overlay(20));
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
            theme::font(11.5),
            theme::text_faint(),
        );
    }
    if resp.clicked() {
        actions.push(action);
        actions.push(Action::CloseMenu);
    }
}

fn menu_separator(ui: &mut Ui) {
    ui.add_space(4.0);
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.0), Sense::hover());
    ui.painter().rect_filled(rect, 0.0, theme::border_subtle());
    ui.add_space(4.0);
}

fn draw_tab_menu(
    ctx: &egui::Context,
    browser: &mut Browser,
    actions: &mut Vec<Action>,
    width: f32,
    height: f32,
) {
    let Some(state) = browser.tab_menu.clone() else {
        return;
    };
    let tab_id = state.tab_id;
    let Some(index) = browser.tab_index(tab_id) else {
        browser.tab_menu = None;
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
                .fill(theme::panel_bg())
                .stroke(Stroke::new(1.0, theme::border_subtle()))
                .corner_radius(CornerRadius::same(10))
                .inner_margin(Margin::symmetric(6, 6))
                .shadow(egui::epaint::Shadow {
                    offset: [0, 6],
                    blur: 18,
                    spread: 0,
                    color: Color32::from_black_alpha(120),
                })
                .show(ui, |ui| {
                    ui.set_width(224.0);
                    ui.spacing_mut().item_spacing.y = 2.0;
                    menu_item(ui, "Дублировать вкладку", None, actions, Action::DuplicateTab(tab_id));
                    if can_unload {
                        menu_item(ui, "Выгрузить из памяти", None, actions, Action::UnloadTab(tab_id));
                    }
                    menu_separator(ui);
                    menu_item(ui, "Закрыть вкладку", Some("Ctrl+W"), actions, Action::CloseTab(tab_id));
                    if tab_count > 1 {
                        menu_item(ui, "Закрыть другие вкладки", None, actions, Action::CloseOtherTabs(tab_id));
                    }
                });
        });
    browser.menu_rect = area.response.rect;
    if ctx.input(|i| i.pointer.any_pressed()) {
        let pointer = ctx.input(|i| i.pointer.interact_pos());
        let inside = pointer.is_some_and(|pointer| area.response.rect.contains(pointer));
        if !inside {
            browser.tab_menu = None;
        }
    }
}

fn draw_about(ctx: &egui::Context, browser: &Browser, actions: &mut Vec<Action>) {
    if !browser.about_open {
        return;
    }
    let mut open = true;
    egui::Window::new("О Waterwolf")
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
                    egui::RichText::new("Waterwolf")
                        .font(theme::font_display(22.0))
                        .color(theme::text()),
                );
                ui.label(
                    egui::RichText::new(format!("Версия {} · личный браузер", crate::VERSION))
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
    let (rect, resp) = ui.allocate_exact_size(vec2(width, 30.0), Sense::click());
    let fill = if resp.hovered() {
        Color32::from_rgb(0x2f, 0x86, 0xe8)
    } else {
        theme::accent_deep()
    };
    ui.painter()
        .rect_filled(rect, CornerRadius::same(8), fill);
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
                .fill(theme::panel_bg())
                .stroke(Stroke::new(1.0, theme::border_subtle()))
                .corner_radius(CornerRadius::same(12))
                .inner_margin(Margin::same(16))
                .shadow(egui::epaint::Shadow {
                    offset: [0, 8],
                    blur: 24,
                    spread: 0,
                    color: Color32::from_black_alpha(140),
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
        .fill(theme::panel_bg())
        .stroke(Stroke::new(1.0, theme::border_subtle()))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(Margin::symmetric(6, 6))
        .shadow(egui::epaint::Shadow {
            offset: [0, 6],
            blur: 18,
            spread: 0,
            color: Color32::from_black_alpha(120),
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
    let anchor = pos2(
        (content_rect.right() - 48.0).max(content_rect.left() + 440.0),
        content_rect.top() + 12.0,
    );
    let mut submitted: Option<i32> = None;
    egui::Area::new(Id::unique("waterwolf-findbar"))
        .order(egui::Order::Foreground)
        .fixed_pos(anchor)
        .pivot(Align2::RIGHT_TOP)
        .show(ctx, |ui| {
            popup_frame().show(ui, |ui| {
                let row_h = 26.0;
                let row_w = ui.available_width();
                ui.allocate_ui_with_layout(
                    vec2(row_w, row_h),
                    egui::Layout::left_to_right(egui::Align::Center),
                    |ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    ui.add_space(2.0);
                    let edit = egui::TextEdit::singleline(&mut browser.find_query)
                        .id(find_input_id())
                        .frame(egui::Frame::NONE)
                        .margin(Margin::symmetric(8, 0))
                        .font(theme::font(13.0))
                        .align(Align2::LEFT_CENTER)
                        .text_color(theme::text())
                        .hint_text("Найти на странице")
                        .desired_width(210.0)
                        .min_size(vec2(210.0, row_h));
                    let response = ui.add_sized([210.0, row_h], edit);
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
                        "нет совпадений".to_owned()
                    } else {
                        browser.find_counter.clone()
                    };
                    if !counter.is_empty() {
                        let galley = ui.painter().layout_no_wrap(
                            counter,
                            theme::font(12.0),
                            theme::text_muted(),
                        );
                        let (rect, _) =
                            ui.allocate_exact_size(vec2(galley.size().x, row_h), Sense::hover());
                        ui.painter().galley(
                            pos2(rect.left(), rect.center().y - galley.size().y / 2.0),
                            galley,
                            theme::text_muted(),
                        );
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
                    },
                );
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
    let (rect, resp) = ui.allocate_exact_size(vec2(width, 30.0), Sense::click());
    let hovered = resp.hovered();
    ui.painter().rect_filled(
        rect,
        CornerRadius::same(8),
        if hovered {
            theme::overlay(24)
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
    download_id: Option<u64>,
    download_state: String,
    download_received: u64,
    download_total: u64,
    download_error: String,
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
                download_id: None,
                download_state: String::new(),
                download_received: 0,
                download_total: 0,
                download_error: String::new(),
            });
        }
    } else if is_bookmarks {
        let mut entries: Vec<&crate::store::Bookmark> = browser.store.bookmarks.iter().collect();
        entries.sort_by(|a, b| b.added.cmp(&a.added));
        for bookmark in entries {
            let title = if bookmark.title.is_empty() {
                bookmark.url.clone()
            } else {
                bookmark.title.clone()
            };
            if !matches(&title, &bookmark.url) {
                continue;
            }
            rows.push(LibraryRow {
                title,
                url: bookmark.url.clone(),
                meta: crate::timeutil::format_date(bookmark.added),
                group: None,
                host: library_host(&bookmark.url),
                download_id: None,
                download_state: String::new(),
                download_received: 0,
                download_total: 0,
                download_error: String::new(),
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
                download_id: Some(entry.id),
                download_state: entry.state.clone(),
                download_received: entry.received,
                download_total: entry.total,
                download_error: entry.error.clone(),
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
    let (title, hint, empty_title, empty_hint) = if is_history {
        (
            "История",
            "Поиск в истории",
            "Нет элементов истории",
            "Страницы, которые вы открываете, появятся здесь.",
        )
    } else if is_bookmarks {
        (
            "Закладки",
            "Поиск в закладках",
            "Нет закладок",
            "Звёздочка в адресной строке или Ctrl+D добавляет страницу в закладки.",
        )
    } else {
        (
            "Загрузки",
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
        theme::font_semibold(15.0),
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
            page.to_owned(),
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
                        let resp = ui.interact(
                            row_rect_full,
                            Id::unique(("waterwolf-library-row", page, index)),
                            Sense::click(),
                        );
                        let row_rect = row_rect_full.shrink2(vec2(8.0, 0.0));
                        let hovered = resp.hovered();
                        if hovered {
                            ui.painter().rect_filled(row_rect, CornerRadius::same(8), theme::overlay(14));
                        }
                        let texture = row
                            .host
                            .as_deref()
                            .and_then(|host| icons.host_icon(ctx, host));
                        draw_favicon_or_chip(
                            ui.painter(),
                            pos2(row_rect.left() + 22.0, row_rect.center().y),
                            row.host.as_deref().unwrap_or(""),
                            texture,
                        );

                        let right_reserve = if is_downloads { 190.0 } else { 96.0 };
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
                                let label = if row.download_total > 0 {
                                    format!(
                                        "{} из {}",
                                        crate::timeutil::format_size(row.download_received),
                                        crate::timeutil::format_size(row.download_total)
                                    )
                                } else {
                                    format!("Загрузка… {}", crate::timeutil::format_size(row.download_received))
                                };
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
                            if state == "done" {
                                let open_rect = Rect::from_center_size(
                                    pos2(delete_rect.left() - 42.0, row_rect.center().y),
                                    vec2(72.0, 26.0),
                                );
                                if library_text_button(ui, open_rect, Id::unique(("waterwolf-dl-open", id)), "Открыть", true) {
                                    actions.push(Action::OpenDownload(id));
                                    handled = true;
                                }
                                let folder_rect = Rect::from_center_size(
                                    pos2(open_rect.left() - 42.0, row_rect.center().y),
                                    vec2(78.0, 26.0),
                                );
                                if library_text_button(ui, folder_rect, Id::unique(("waterwolf-dl-reveal", id)), "В папке", true) {
                                    actions.push(Action::RevealDownload(id));
                                    handled = true;
                                }
                            } else if state == "active" {
                                let cancel_rect = Rect::from_center_size(
                                    pos2(delete_rect.left() - 42.0, row_rect.center().y),
                                    vec2(72.0, 26.0),
                                );
                                if library_text_button(ui, cancel_rect, Id::unique(("waterwolf-dl-cancel", id)), "Отмена", true) {
                                    actions.push(Action::CancelDownload(id));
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
                            ui.painter().text(
                                pos2(row_rect.right() - 44.0, row_rect.center().y),
                                Align2::RIGHT_CENTER,
                                &row.meta,
                                theme::font(12.0),
                                theme::text_faint(),
                            );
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
                            if delete.clicked() {
                                if is_bookmarks {
                                    actions.push(Action::RemoveBookmark(row.url.clone()));
                                } else {
                                    actions.push(Action::RemoveHistoryEntry(row.url.clone()));
                                }
                            } else if resp.clicked() {
                                actions.push(Action::Navigate(row.url.clone()));
                            }
                        }
                    }
                });
        });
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
        .fill(theme::card_bg())
        .stroke(Stroke::new(1.0, theme::border_subtle()))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(Margin::same(12))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(
                egui::RichText::new(title)
                    .font(theme::font_semibold(13.5))
                    .color(theme::text()),
            );
            ui.add_space(6.0);
            add_contents(ui)
        })
        .inner
}

fn settings_radio_row(ui: &mut Ui, name: &str, detail: &str, selected: bool) -> bool {
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 32.0), Sense::click());
    if resp.hovered() {
        ui.painter()
            .rect_filled(rect, CornerRadius::same(6), theme::overlay(14));
    }
    let center = pos2(rect.left() + 12.0, rect.center().y);
    ui.painter().circle_stroke(
        center,
        6.5,
        Stroke::new(
            1.5,
            if selected {
                theme::accent()
            } else {
                theme::text_muted()
            },
        ),
    );
    if selected {
        ui.painter().circle_filled(center, 3.5, theme::accent());
    }
    ui.painter().text(
        pos2(rect.left() + 28.0, rect.center().y),
        Align2::LEFT_CENTER,
        name,
        theme::font(13.0),
        theme::text(),
    );
    if !detail.is_empty() {
        let galley = ellipsized(
            ui.painter(),
            detail,
            theme::font(11.0),
            theme::text_faint(),
            (rect.width() - 140.0).max(40.0),
        );
        ui.painter().galley(
            pos2(
                rect.right() - 8.0 - galley.size().x,
                rect.center().y - galley.size().y / 2.0,
            ),
            galley,
            theme::text_faint(),
        );
    }
    resp.clicked()
}

fn settings_toggle_row(ui: &mut Ui, label: &str, detail: &str, value: bool) -> bool {
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 40.0), Sense::click());
    if resp.hovered() {
        ui.painter()
            .rect_filled(rect, CornerRadius::same(6), theme::overlay(14));
    }
    ui.painter().text(
        pos2(rect.left() + 2.0, rect.top() + 13.0),
        Align2::LEFT_CENTER,
        label,
        theme::font(13.0),
        theme::text(),
    );
    if !detail.is_empty() {
        let galley = ellipsized(
            ui.painter(),
            detail,
            theme::font(11.0),
            theme::text_muted(),
            (rect.width() - 56.0).max(40.0),
        );
        ui.painter().galley(
            pos2(rect.left() + 2.0, rect.top() + 29.0 - galley.size().y / 2.0),
            galley,
            theme::text_muted(),
        );
    }
    let switch =
        Rect::from_center_size(pos2(rect.right() - 22.0, rect.center().y), vec2(34.0, 18.0));
    ui.painter().rect_filled(
        switch,
        CornerRadius::same(9),
        if value {
            theme::accent()
        } else {
            theme::overlay(36)
        },
    );
    let knob_x = if value {
        switch.right() - 9.0
    } else {
        switch.left() + 9.0
    };
    ui.painter()
        .circle_filled(pos2(knob_x, switch.center().y), 6.5, Color32::WHITE);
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
    ui.painter().rect_filled(
        btn_rect,
        CornerRadius::same(7),
        if hovered {
            theme::overlay(28)
        } else {
            theme::overlay(14)
        },
    );
    ui.painter().text(
        btn_rect.center(),
        Align2::CENTER_CENTER,
        button,
        theme::font_semibold(11.5),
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

fn draw_settings_page(
    ui: &mut Ui,
    browser: &mut Browser,
    actions: &mut Vec<Action>,
    rect: Rect,
) {
    ui.scope_builder(egui::UiBuilder::new().max_rect(rect), |ui| {
        let painter = ui.painter().clone();
        draw_vertical_gradient(&painter, rect, theme::start_top(), theme::start_bottom());
        let max_w = 980.0_f32.min(rect.width() - 40.0);
        let pad = ((rect.width() - max_w) / 2.0).max(20.0);
        let col_gap = 12.0;
        let col_w = ((max_w - col_gap) / 2.0).max(260.0);
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.add_space(pad);
                    ui.vertical(|ui| {
                        ui.set_width(max_w);
                        ui.add_space(18.0);
                        ui.label(
                            egui::RichText::new("Настройки")
                                .font(theme::font_display(24.0))
                                .color(theme::text()),
                        );
                        ui.add_space(12.0);
                        ui.horizontal_top(|ui| {
                            ui.vertical(|ui| {
                                ui.set_width(col_w);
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
                                ui.add_space(10.0);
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
                                ui.add_space(10.0);
                                settings_card(ui, "Оформление", |ui| {
                                    for (light, name, detail) in [
                                        (false, "Тёмная", "сталь и ледяной синий"),
                                        (true, "Светлая", "светлый интерфейс"),
                                    ] {
                                        if settings_radio_row(
                                            ui,
                                            name,
                                            detail,
                                            browser.settings.light_theme == light,
                                        ) {
                                            actions.push(Action::SetLightTheme(light));
                                        }
                                    }
                                });
                                ui.add_space(10.0);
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
                                ui.add_space(10.0);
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
                                ui.add_space(10.0);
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
                                ui.add_space(10.0);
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
                                        egui::RichText::new(
                                            "Пароли шифруются средствами системы (Windows DPAPI / macOS Keychain + AES-256-GCM). В приватных вкладках не сохраняются.",
                                        )
                                        .font(theme::font(10.5))
                                        .color(theme::text_faint()),
                                    );
                                });
                                ui.add_space(10.0);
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
                                    ui.label(
                                        egui::RichText::new(format!(
                                            "Найдено скриптов: {}",
                                            scripts.len()
                                        ))
                                        .font(theme::font(11.0))
                                        .color(theme::text_muted()),
                                    );
                                    ui.horizontal(|ui| {
                                        if text_button(ui, "Открыть папку", 130.0) {
                                            actions.push(Action::OpenUserScriptsFolder);
                                        }
                                        if text_button(ui, "Перезагрузить", 130.0) {
                                            actions.push(Action::ReloadUserScripts);
                                        }
                                    });
                                });
                                ui.add_space(10.0);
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
                                });
                            });
                            ui.add_space(col_gap);
                            ui.vertical(|ui| {
                                ui.set_width(col_w);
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
                                ui.add_space(10.0);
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
                                });
                                ui.add_space(10.0);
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
                                ui.add_space(10.0);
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
                                ui.add_space(10.0);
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
                                ui.add_space(10.0);
                                settings_card(ui, "О браузере", |ui| {
                                    ui.label(
                                        egui::RichText::new(format!(
                                            "Waterwolf {} · движок {}",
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
                                    ui.label(
                                        egui::RichText::new(
                                            "Cookies и localStorage из Firefox переносятся автоматически; история и закладки — скриптом tools/import-firefox.py",
                                        )
                                        .font(theme::font(11.0))
                                        .color(theme::text_faint()),
                                    );
                                });
                            });
                        });
                        ui.add_space(24.0);
                    });
                });
            });
    });
}

// ── Toast notice ──────────────────────────────────────────────────────────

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
                .fill(theme::panel_bg())
                .stroke(Stroke::new(1.0, theme::border_subtle()))
                .corner_radius(CornerRadius::same(9))
                .inner_margin(Margin::symmetric(14, 9))
                .shadow(egui::epaint::Shadow {
                    offset: [0, 5],
                    blur: 16,
                    spread: 0,
                    color: Color32::from_black_alpha(110),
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
                            egui::RichText::new("Пароли")
                                .font(theme::font_display(24.0))
                                .color(theme::text()),
                        );
                        ui.label(
                            egui::RichText::new(
                                format!("Хранилище passwords.dat зашифровано ({}). При включённом менеджере пароли автоматически подставляются в формы входа и сохраняются при отправке формы; в приватных вкладках не сохраняются.", vault_encryption_name()),
                            )
                            .font(theme::font(11.5))
                            .color(theme::text_muted()),
                        );
                        ui.add_space(12.0);
                        settings_card(ui, "Добавить пароль", |ui| {
                            ui.label(
                                egui::RichText::new("Сайт (домен)")
                                    .font(theme::font(11.0))
                                    .color(theme::text_muted()),
                            );
                            ui.add(
                                egui::TextEdit::singleline(&mut browser.password_host_input)
                                    .font(theme::font(12.5))
                                    .text_color(theme::text())
                                    .hint_text("example.com")
                                    .desired_width(f32::INFINITY),
                            );
                            ui.label(
                                egui::RichText::new("Логин или email")
                                    .font(theme::font(11.0))
                                    .color(theme::text_muted()),
                            );
                            ui.add(
                                egui::TextEdit::singleline(&mut browser.password_user_input)
                                    .font(theme::font(12.5))
                                    .text_color(theme::text())
                                    .hint_text("user@example.com")
                                    .desired_width(f32::INFINITY),
                            );
                            ui.label(
                                egui::RichText::new("Пароль")
                                    .font(theme::font(11.0))
                                    .color(theme::text_muted()),
                            );
                            ui.add(
                                egui::TextEdit::singleline(&mut browser.password_pass_input)
                                    .font(theme::font(12.5))
                                    .text_color(theme::text())
                                    .password(!browser.password_show)
                                    .desired_width(f32::INFINITY),
                            );
                            ui.horizontal(|ui| {
                                if text_button(
                                    ui,
                                    if browser.password_show {
                                        "Скрыть пароль"
                                    } else {
                                        "Показать пароль"
                                    },
                                    150.0,
                                ) {
                                    browser.password_show = !browser.password_show;
                                }
                                if primary_button(ui, "Сохранить пароль", 170.0) {
                                    actions.push(Action::AddPassword {
                                        host: browser.password_host_input.clone(),
                                        username: browser.password_user_input.clone(),
                                        password: browser.password_pass_input.clone(),
                                    });
                                }
                            });
                            if !browser.password_status.is_empty() {
                                ui.label(
                                    egui::RichText::new(&browser.password_status)
                                        .font(theme::font(11.5))
                                        .color(theme::text_muted()),
                                );
                            }
                        });
                        ui.add_space(10.0);
                        let entries = browser.passwords.entries.clone();
                        let show = browser.password_show;
                        settings_card(
                            ui,
                            &format!("Сохранённые пароли ({})", entries.len()),
                            |ui| {
                                if entries.is_empty() {
                                    ui.label(
                                        egui::RichText::new(
                                            "Пока пусто. Добавь пароль вручную или войди на сайт — Waterwolf предложит сохранить его автоматически.",
                                        )
                                        .font(theme::font(11.5))
                                        .color(theme::text_muted()),
                                    );
                                }
                                for entry in entries {
                                    ui.horizontal(|ui| {
                                        ui.label(
                                            egui::RichText::new(&entry.host)
                                                .font(theme::font_semibold(12.5))
                                                .color(theme::text()),
                                        );
                                        ui.label(
                                            egui::RichText::new(if entry.username.is_empty() {
                                                "—"
                                            } else {
                                                entry.username.as_str()
                                            })
                                            .font(theme::font(12.0))
                                            .color(theme::text_muted()),
                                        );
                                        ui.label(
                                            egui::RichText::new(if show {
                                                entry.password.as_str()
                                            } else {
                                                "••••••••"
                                            })
                                            .font(theme::font(12.0))
                                            .color(theme::text_faint()),
                                        );
                                        if text_button(ui, "Копировать логин", 140.0) {
                                            ui.ctx().copy_text(entry.username.clone());
                                        }
                                        if text_button(ui, "Копировать пароль", 145.0) {
                                            ui.ctx().copy_text(entry.password.clone());
                                        }
                                        if text_button(ui, "Удалить", 82.0) {
                                            actions.push(Action::RemovePassword(entry.id.clone()));
                                        }
                                    });
                                    ui.add_space(2.0);
                                }
                            },
                        );
                        ui.add_space(24.0);
                    });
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
