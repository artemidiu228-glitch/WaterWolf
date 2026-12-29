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
use egui_glow::CallbackFn;
use euclid::default::{Point2D, Rect as EuclidRect, Size2D};

use servo::{ContextMenuAction, ContextMenuItem, SelectElementOptionOrOptgroup, SimpleDialog};

use crate::engine::{Action, AppCore, BlitCallback, Browser, Favicon, Tab, display_url};
use crate::theme;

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

/// Main UI entry point. Must be called inside `EguiGlow::run`.
pub fn draw(
    ui: &mut Ui,
    core: &Rc<AppCore>,
    actions: &mut Vec<Action>,
    blit: Option<BlitCallback>,
) {
    let ctx = ui.ctx().clone();
    let mut browser = core.browser.borrow_mut();

    ensure_textures(&ctx, &mut browser);
    let browser_ref = &mut *browser;
    for tab in browser_ref.tabs.iter_mut() {
        refresh_favicon(
            &ctx,
            tab,
            &mut browser_ref.start_icons,
            &browser_ref.store.quick_links,
        );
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
            core.window.is_maximized(),
        );
    });
    let fullscreen = core.window.fullscreen().is_some();
    let vertical_tabs = browser.settings.vertical_tabs && !fullscreen;
    let sidebar_w = if vertical_tabs {
        theme::VERTICAL_TABS_W
    } else {
        0.0
    };
    if !fullscreen {
        if vertical_tabs {
            draw_titlebar(ui, &ctx, &mut browser, actions, width, top);
            draw_vertical_tabs(ui, &ctx, &mut browser, actions, window_rect);
        } else {
            draw_tab_strip(ui, &ctx, &mut browser, actions, width, top);
        }
        draw_toolbar(
            ui,
            &ctx,
            &mut browser,
            actions,
            sidebar_w,
            width - sidebar_w,
            top + theme::TABBAR_H,
        );
    }

    let content_rect = if fullscreen {
        window_rect
    } else {
        Rect::from_min_max(
            pos2(window_rect.left() + sidebar_w, top + theme::CHROME_H),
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
        if let Some(blit) = blit {
            let callback = Arc::new(CallbackFn::new(move |info, painter| {
                let clip = info.viewport_in_pixels();
                let rect_in_parent = EuclidRect::new(
                    Point2D::new(clip.left_px, clip.from_bottom_px),
                    Size2D::new(clip.width_px, clip.height_px),
                );
                blit(painter.gl(), rect_in_parent);
            }));
            ui.painter().add(egui::PaintCallback {
                rect: content_rect,
                callback,
            });
        }
        draw_page_overlays(ui, &ctx, &browser, content_rect);
        draw_findbar(&ctx, &mut browser, actions, content_rect);
    }

    if !fullscreen {
        draw_menu(&ctx, &mut browser, actions, width, top);
        draw_tab_menu(&ctx, &mut browser, actions, width, window_rect.height());
    }
    draw_about(&ctx, &browser, actions);
    draw_controls(&ctx, &mut browser, actions);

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

fn refresh_favicon(
    ctx: &egui::Context,
    tab: &mut Tab,
    start_icons: &mut crate::favicons::StartIcons,
    quick_links: &[crate::favicons::QuickLink],
) {
    if !tab.favicon_dirty {
        return;
    }
    tab.favicon_dirty = false;
    let image = match tab.webview.as_ref().and_then(|webview| {
        let favicon = webview.favicon()?;
        let color_image = crate::engine::image_to_color_image(&favicon);
        Some((color_image, [favicon.width, favicon.height], favicon))
    }) {
        Some(result) => result,
        None => {
            tab.favicon = None;
            return;
        },
    };
    let (color_image, size, source) = image;
    if let Some(url) = &tab.url {
        start_icons.remember(url.as_str(), &source, quick_links);
    }
    let texture = ctx.load_texture(
        format!("favicon-{}", tab.id),
        color_image,
        egui::TextureOptions::LINEAR,
    );
    tab.favicon = Some(Favicon { texture, size });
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
    painter.rect_filled(strip, 0.0, theme::BG_CHROME);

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
            painter.rect_filled(tab_rect, radius, theme::BG_TOOLBAR);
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
                        theme::TEXT_MUTED
                    } else {
                        theme::TEXT_FAINT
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
            theme::TEXT
        } else if unloaded {
            theme::TEXT_FAINT
        } else {
            theme::TEXT_MUTED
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
                theme::ACCENT,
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
                    theme::TEXT
                } else {
                    theme::TEXT_MUTED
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
            theme::TEXT
        } else {
            theme::TEXT_MUTED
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

    draw_window_controls(ui, &painter, ctx, actions, width, top);
}

fn draw_window_controls(
    ui: &mut Ui,
    painter: &Painter,
    ctx: &egui::Context,
    actions: &mut Vec<Action>,
    width: f32,
    top: f32,
) {
    let controls_w = WIN_BTN_W * 3.0;
    let maximized = ctx
        .data(|data| data.get_temp::<bool>(Id::unique("waterwolf-maximized")))
        .unwrap_or(false);
    let mut bx = width - controls_w;
    let btn_rect = |bx: f32| Rect::from_min_size(pos2(bx, top), vec2(WIN_BTN_W, theme::TABBAR_H));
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

/// Title bar used with vertical tabs: no horizontal tab strip, only the drag
/// area and the window buttons.
fn draw_titlebar(
    ui: &mut Ui,
    ctx: &egui::Context,
    _browser: &mut Browser,
    actions: &mut Vec<Action>,
    width: f32,
    top: f32,
) {
    let painter = ui.painter().clone();
    let strip = Rect::from_min_size(pos2(0.0, top), vec2(width, theme::TABBAR_H));
    painter.rect_filled(strip, 0.0, theme::BG_CHROME);
    let controls_w = WIN_BTN_W * 3.0;
    let drag_rect = Rect::from_min_max(
        pos2(8.0, top),
        pos2((width - controls_w - 4.0).max(16.0), top + theme::TABBAR_H),
    );
    if drag_rect.width() > 8.0 {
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
    draw_window_controls(ui, &painter, ctx, actions, width, top);
}

/// Firefox-style vertical tab sidebar on the left edge.
fn draw_vertical_tabs(
    ui: &mut Ui,
    ctx: &egui::Context,
    browser: &mut Browser,
    actions: &mut Vec<Action>,
    window_rect: Rect,
) {
    let painter = ui.painter().clone();
    let sidebar = Rect::from_min_max(
        pos2(window_rect.left(), window_rect.top() + theme::TABBAR_H),
        pos2(
            window_rect.left() + theme::VERTICAL_TABS_W,
            window_rect.bottom(),
        ),
    );
    painter.rect_filled(sidebar, 0.0, theme::BG_CHROME);
    painter.line_segment(
        [
            pos2(sidebar.right() - 0.5, sidebar.top()),
            pos2(sidebar.right() - 0.5, sidebar.bottom()),
        ],
        Stroke::new(1.0, theme::BORDER_SUBTLE),
    );

    let header = Rect::from_min_size(
        pos2(sidebar.left() + 12.0, sidebar.top() + 8.0),
        vec2(sidebar.width() - 24.0, 26.0),
    );
    painter.text(
        pos2(header.left() + 2.0, header.center().y),
        Align2::LEFT_CENTER,
        "Вкладки",
        theme::font_semibold(12.5),
        theme::TEXT_MUTED,
    );
    let plus_rect = Rect::from_center_size(pos2(header.right() - 13.0, header.center().y), vec2(26.0, 26.0));
    let plus_resp = ui
        .interact(plus_rect, Id::unique("waterwolf-vtab-new"), Sense::click())
        .on_hover_text("Новая вкладка (Ctrl+T)");
    if plus_resp.hovered() {
        painter.rect_filled(plus_rect, CornerRadius::same(6), theme::overlay(20));
    }
    let plus_color = if plus_resp.hovered() {
        theme::TEXT
    } else {
        theme::TEXT_MUTED
    };
    let c = plus_rect.center();
    let stroke = Stroke::new(1.7, plus_color);
    painter.line_segment([pos2(c.x - 6.0, c.y), pos2(c.x + 6.0, c.y)], stroke);
    painter.line_segment([pos2(c.x, c.y - 6.0), pos2(c.x, c.y + 6.0)], stroke);
    if plus_resp.clicked() {
        actions.push(Action::NewTab);
    }

    let list_rect = Rect::from_min_max(
        pos2(sidebar.left() + 6.0, header.bottom() + 6.0),
        pos2(sidebar.right() - 6.0, sidebar.bottom() - 6.0),
    );
    let row_h = 34.0;
    let gap = 3.0;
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
                        painter.rect_filled(row_rect, CornerRadius::same(8), theme::overlay(28));
                    } else if resp.hovered() {
                        painter.rect_filled(row_rect, CornerRadius::same(8), theme::overlay(14));
                    }
                    if browser.dragging_tab == Some(tab_id) {
                        painter.rect_filled(row_rect, CornerRadius::same(8), theme::overlay(34));
                    }
                    let close_rect = Rect::from_center_size(
                        pos2(row_rect.right() - 16.0, row_rect.center().y),
                        vec2(22.0, 22.0),
                    );
                    let show_close = active || resp.hovered();
                    let close_hovered = show_close && pointer.is_some_and(|p| close_rect.contains(p));
                    let fav_center = pos2(row_rect.left() + 16.0, row_rect.center().y);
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
                                    theme::TEXT_MUTED
                                } else {
                                    theme::TEXT_FAINT
                                },
                            );
                        },
                    }
                    let title_left = row_rect.left() + 30.0;
                    let title_right = if show_close {
                        close_rect.left() - 2.0
                    } else {
                        row_rect.right() - 8.0
                    };
                    let color = if active {
                        theme::TEXT
                    } else if unloaded {
                        theme::TEXT_FAINT
                    } else {
                        theme::TEXT_MUTED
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
                    if loading && !show_close {
                        painter.circle_filled(
                            pos2(row_rect.right() - 10.0, row_rect.center().y),
                            2.5,
                            theme::ACCENT,
                        );
                    }
                    if show_close {
                        if close_hovered {
                            painter.rect_filled(close_rect, CornerRadius::same(6), theme::overlay(30));
                        }
                        let cc = close_rect.center();
                        let s = 4.2;
                        let close_stroke = Stroke::new(
                            1.6,
                            if close_hovered {
                                theme::TEXT
                            } else {
                                theme::TEXT_MUTED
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
            theme::TEXT
        }
    } else {
        theme::TEXT_MUTED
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

fn draw_toolbar(
    ui: &mut Ui,
    ctx: &egui::Context,
    browser: &mut Browser,
    actions: &mut Vec<Action>,
    left: f32,
    width: f32,
    top: f32,
) {
    let painter = ui.painter().clone();
    let bar = Rect::from_min_size(pos2(left, top), vec2(width, theme::TOOLBAR_H));
    let bar_right = bar.right();
    painter.rect_filled(bar, 0.0, theme::BG_TOOLBAR);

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
        theme::BG_OMNIBOX_FOCUS
    } else {
        theme::BG_OMNIBOX
    };
    let border = if focused {
        theme::BORDER_FOCUS
    } else if hovered {
        Color32::from_rgb(0x3a, 0x46, 0x5e)
    } else {
        theme::BORDER_SUBTLE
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
                theme::ACCENT
            } else {
                theme::TEXT_MUTED
            },
        );
    } else if address.starts_with("https://") {
        draw_icon_lock(&painter, icon_center, theme::TEXT_MUTED);
    } else {
        draw_icon_globe(&painter, icon_center, theme::TEXT_MUTED);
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
            .text_color(theme::TEXT)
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
            theme::ACCENT
        } else if star_response.hovered() {
            theme::TEXT
        } else {
            theme::TEXT_MUTED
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
                                draw_icon_star(ui.painter(), icon_center, theme::ACCENT, true);
                            },
                            crate::store::SuggestionKind::History => {
                                draw_icon_history(ui.painter(), icon_center, theme::TEXT_MUTED);
                            },
                        }
                        let title = ellipsized(
                            ui.painter(),
                            &suggestion.title,
                            theme::font(13.0),
                            theme::TEXT,
                            rect.width() - 52.0,
                        );
                        ui.painter()
                            .galley(pos2(rect.left() + 36.0, rect.top() + 5.0), title, theme::TEXT);
                        let url = ellipsized(
                            ui.painter(),
                            &suggestion.url,
                            theme::font(11.5),
                            theme::TEXT_MUTED,
                            rect.width() - 52.0,
                        );
                        ui.painter().galley(
                            pos2(rect.left() + 36.0, rect.top() + 23.0),
                            url,
                            theme::TEXT_MUTED,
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
        theme::TEXT
    } else {
        theme::TEXT_MUTED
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
        theme::TEXT_FAINT
    } else if hovered {
        theme::TEXT
    } else {
        theme::TEXT_MUTED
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
            painter.rect_filled(seg, 0.0, theme::ACCENT);
        }
    }

    if let Some(status) = &tab.status_text {
        if !status.is_empty() {
            let galley = ellipsized(
                painter,
                status,
                theme::font(12.0),
                theme::TEXT,
                (content_rect.width() * 0.6).max(120.0),
            );
            let pad = vec2(10.0, 5.0);
            let size = galley.size() + pad * 2.0;
            let rect = Rect::from_min_size(
                pos2(content_rect.left() + 8.0, content_rect.bottom() - size.y - 8.0),
                size,
            );
            painter.rect_filled(rect, CornerRadius::same(6), Color32::from_rgba_unmultiplied(20, 24, 33, 235));
            painter.rect_stroke(
                rect,
                CornerRadius::same(6),
                Stroke::new(1.0, theme::BORDER_SUBTLE),
                StrokeKind::Inside,
            );
            painter.galley(rect.min + pad, galley, theme::TEXT);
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
    draw_vertical_gradient(&painter, rect, theme::START_TOP, theme::START_BOTTOM);

    // Faint painting of a wolf in a moonlit winter night behind the start page.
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
            theme::START_TOP,
            Color32::from_rgba_premultiplied(0, 0, 0, 0),
        );
        let bottom_fade = Rect::from_min_max(pos2(rect.left(), rect.bottom() - fade), rect.right_bottom());
        draw_vertical_gradient(
            &painter,
            bottom_fade,
            Color32::from_rgba_premultiplied(0, 0, 0, 0),
            theme::START_BOTTOM,
        );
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
        theme::TEXT,
    );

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
    painter.rect_filled(search_rect, CornerRadius::same(23), theme::BG_OMNIBOX);
    painter.rect_stroke(
        search_rect,
        CornerRadius::same(23),
        Stroke::new(
            1.0,
            if focused {
                theme::BORDER_FOCUS
            } else if hovered {
                Color32::from_rgb(0x3a, 0x46, 0x5e)
            } else {
                theme::BORDER_SUBTLE
            },
        ),
        StrokeKind::Inside,
    );
    draw_icon_search(
        &painter,
        pos2(search_rect.left() + 21.0, search_rect.center().y),
        if focused {
            theme::ACCENT
        } else {
            theme::TEXT_MUTED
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
            .text_color(theme::TEXT)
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

    // Quick links
    let tile_h = 82.0;
    let gap = 10.0;
    let tiles = &browser.store.quick_links;
    let count = tiles.len() as f32;
    let max_w = (rect.width() - 48.0).max(200.0);
    let tile_w = if count > 0.0 {
        ((max_w - (count - 1.0).max(0.0) * gap) / count).clamp(60.0, 88.0)
    } else {
        88.0
    };
    let total_w = if count > 0.0 {
        count * tile_w + (count - 1.0) * gap
    } else {
        0.0
    };
    let mut tile_x = center_x - total_w / 2.0;
    let tile_y = search_rect.bottom() + 34.0;
    for link in tiles {
        let name = link.name.as_str();
        let url = link.url.as_str();
        let tile_rect = Rect::from_min_size(pos2(tile_x, tile_y), vec2(tile_w, tile_h));
        let resp = ui
            .interact(tile_rect, Id::unique(("waterwolf-tile", url)), Sense::click())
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
        let galley = ellipsized(&painter, name, theme::font(12.0), theme::TEXT_MUTED, tile_w - 4.0);
        painter.galley(
            pos2(
                tile_rect.center().x - galley.size().x / 2.0,
                tile_rect.top() + 54.0,
            ),
            galley,
            theme::TEXT_MUTED,
        );
        if resp.clicked() {
            actions.push(Action::Navigate(url.to_owned()));
        }
        tile_x += tile_w + gap;
    }

    painter.text(
        pos2(center_x, rect.bottom() - 22.0),
        Align2::CENTER_CENTER,
        "Waterwolf 0.5.1 · движок Servo · Rust",
        theme::font(11.5),
        theme::TEXT_FAINT,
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
) {
    if !browser.menu_open {
        return;
    }
    let anchor = pos2(width - 8.0, top + theme::CHROME_H + 2.0);
    let vertical_tabs = browser.settings.vertical_tabs;
    let area = egui::Area::new(Id::unique("waterwolf-menu-popup"))
        .order(egui::Order::Foreground)
        .fixed_pos(anchor)
        .pivot(Align2::RIGHT_TOP)
        .show(ctx, |ui| {
            egui::Frame::new()
                .fill(theme::PANEL_BG)
                .stroke(Stroke::new(1.0, theme::BORDER_SUBTLE))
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
                    menu_item(ui, "Найти на странице", Some("Ctrl+F"), actions, Action::FindOpen);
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
        theme::TEXT,
    );
    if let Some(shortcut) = shortcut {
        ui.painter().text(
            pos2(rect.right() - 10.0, rect.center().y),
            Align2::RIGHT_CENTER,
            shortcut,
            theme::font(11.5),
            theme::TEXT_FAINT,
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
    ui.painter().rect_filled(rect, 0.0, theme::BORDER_SUBTLE);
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
                .fill(theme::PANEL_BG)
                .stroke(Stroke::new(1.0, theme::BORDER_SUBTLE))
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
                        .color(theme::TEXT),
                );
                ui.label(
                    egui::RichText::new("Версия 0.5.1 · личный браузер")
                        .size(12.5)
                        .color(theme::TEXT_MUTED),
                );
                ui.add_space(8.0);
                ui.label(
                    egui::RichText::new("Движок: Servo 0.9 (WebRender + Stylo)")
                        .size(12.0)
                        .color(theme::TEXT_MUTED),
                );
                ui.label(
                    egui::RichText::new("Оболочка: egui 0.38 · Rust")
                        .size(12.0)
                        .color(theme::TEXT_MUTED),
                );
                ui.add_space(12.0);
                if ui.button("Закрыть").clicked() {
                    actions.push(Action::CloseAbout);
                }
            });
        });
    if !open {
        actions.push(Action::CloseAbout);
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
        painter.rect_filled(fill, CornerRadius::same(2), theme::ACCENT);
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
            theme::TEXT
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

// ── Page controls (select, context menu, alert/confirm/prompt) ─────────────

fn draw_controls(ctx: &egui::Context, browser: &mut Browser, actions: &mut Vec<Action>) {
    if browser.controls.dialog.is_some() {
        draw_dialog(ctx, browser);
    } else if browser.controls.select.is_some() {
        draw_select_popup(ctx, browser);
    } else if browser.controls.color_picker.is_some() {
        draw_color_picker(ctx, browser);
    } else if browser.controls.context_menu.is_some() {
        draw_context_menu(ctx, browser, actions);
    }
}

fn popup_frame() -> egui::Frame {
    egui::Frame::new()
        .fill(theme::PANEL_BG)
        .stroke(Stroke::new(1.0, theme::BORDER_SUBTLE))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(Margin::symmetric(6, 6))
        .shadow(egui::epaint::Shadow {
            offset: [0, 6],
            blur: 18,
            spread: 0,
            color: Color32::from_black_alpha(120),
        })
}

fn popup_row(ui: &mut Ui, label: &str, marker: &str, disabled: bool) -> bool {
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 28.0), Sense::click());
    let hovered = resp.hovered() && !disabled;
    if hovered {
        ui.painter()
            .rect_filled(rect, CornerRadius::same(6), theme::overlay(20));
    }
    let color = if disabled {
        theme::TEXT_FAINT
    } else {
        theme::TEXT
    };
    let galley = ellipsized(
        ui.painter(),
        label,
        theme::font(13.0),
        color,
        rect.width() - 44.0,
    );
    ui.painter().galley(
        pos2(rect.left() + 10.0, rect.center().y - galley.size().y / 2.0),
        galley,
        color,
    );
    if !marker.is_empty() {
        ui.painter().text(
            pos2(rect.right() - 10.0, rect.center().y),
            Align2::RIGHT_CENTER,
            marker,
            theme::font(12.0),
            theme::ACCENT,
        );
    }
    resp.clicked() && !disabled
}

fn draw_select_popup(ctx: &egui::Context, browser: &mut Browser) {
    let Some(mut select) = browser.controls.select.take() else {
        return;
    };
    let ppp = ctx.pixels_per_point().max(0.01);
    let element = select.position();
    let multi = select.allow_select_multiple();
    let selected: Vec<usize> = if multi {
        browser.controls.select_multi.clone()
    } else {
        select.selected_options()
    };
    let width = ((element.width() as f32 / ppp).max(200.0)).min(520.0);
    let screen = ctx.content_rect();
    let pos = egui::pos2(
        (browser.content_rect.left() + element.min.x as f32 / ppp).clamp(screen.left() + 4.0, (screen.right() - width - 20.0).max(4.0)),
        (browser.content_rect.top() + element.max.y as f32 / ppp + 2.0).min((screen.bottom() - 160.0).max(4.0)),
    );
    let mut chosen: Option<usize> = None;
    let mut toggle: Option<usize> = None;
    let area = egui::Area::new(Id::unique("waterwolf-select-popup"))
        .order(egui::Order::Foreground)
        .fixed_pos(pos)
        .show(ctx, |ui| {
            popup_frame().show(ui, |ui| {
                ui.set_width(width);
                ui.spacing_mut().item_spacing.y = 2.0;
                egui::ScrollArea::vertical()
                    .max_height(320.0)
                    .show(ui, |ui| {
                        for entry in select.options() {
                            match entry {
                                SelectElementOptionOrOptgroup::Option(option) => {
                                    let marker = if selected.contains(&option.id) { "✓" } else { "" };
                                    if popup_row(ui, &option.label, marker, option.is_disabled) {
                                        if multi {
                                            toggle = Some(option.id);
                                        } else {
                                            chosen = Some(option.id);
                                        }
                                    }
                                },
                                SelectElementOptionOrOptgroup::Optgroup { label, options } => {
                                    ui.add_space(2.0);
                                    ui.label(
                                        egui::RichText::new(label)
                                            .font(theme::font(11.0))
                                            .color(theme::TEXT_FAINT),
                                    );
                                    for option in options {
                                        let marker = if selected.contains(&option.id) { "✓" } else { "" };
                                        if popup_row(ui, &option.label, marker, option.is_disabled) {
                                            if multi {
                                                toggle = Some(option.id);
                                            } else {
                                                chosen = Some(option.id);
                                            }
                                        }
                                    }
                                },
                            }
                        }
                    });
                if multi {
                    ui.add_space(4.0);
                    if popup_row(ui, "Готово", "", false) {
                        chosen = Some(usize::MAX);
                    }
                }
            });
        });
    browser.controls.rect = area.response.rect;
    if let Some(id) = chosen {
        if multi {
            select.select(browser.controls.select_multi.clone());
        } else {
            select.select(vec![id]);
        }
        select.submit();
        browser.controls.select_multi.clear();
        return;
    }
    if let Some(id) = toggle {
        if let Some(index) = browser.controls.select_multi.iter().position(|item| *item == id) {
            browser.controls.select_multi.remove(index);
        } else {
            browser.controls.select_multi.push(id);
        }
    }
    browser.controls.select = Some(select);
}

const COLOR_PRESETS: [[u8; 3]; 16] = [
    [0x00, 0x00, 0x00],
    [0x7f, 0x7f, 0x7f],
    [0x88, 0x17, 0x14],
    [0x80, 0x80, 0x00],
    [0x00, 0x80, 0x00],
    [0x00, 0x80, 0x80],
    [0x00, 0x00, 0x80],
    [0x80, 0x00, 0x80],
    [0xff, 0xff, 0xff],
    [0xc0, 0xc0, 0xc0],
    [0xff, 0x00, 0x00],
    [0xff, 0xff, 0x00],
    [0x00, 0xff, 0x00],
    [0x00, 0xff, 0xff],
    [0x00, 0x00, 0xff],
    [0xff, 0x00, 0xff],
];

fn draw_color_picker(ctx: &egui::Context, browser: &mut Browser) {
    let Some(mut picker) = browser.controls.color_picker.take() else {
        return;
    };
    let ppp = ctx.pixels_per_point().max(0.01);
    let element = picker.position();
    if browser.controls.color_edit.is_none() {
        let initial = picker
            .current_color()
            .map(|color| [color.red, color.green, color.blue])
            .unwrap_or([0x33, 0x66, 0xcc]);
        browser.controls.color_edit = Some(initial);
    }
    let mut rgb = browser.controls.color_edit.unwrap_or([0x33, 0x66, 0xcc]);
    let width = 272.0;
    let height = 244.0;
    let screen = ctx.content_rect();
    let pos = egui::pos2(
        (browser.content_rect.left() + element.min.x as f32 / ppp)
            .clamp(screen.left() + 4.0, (screen.right() - width - 20.0).max(4.0)),
        (browser.content_rect.top() + element.max.y as f32 / ppp + 2.0)
            .min((screen.bottom() - height).max(4.0)),
    );
    let mut decision: Option<bool> = None;
    let area = egui::Area::new(Id::unique("waterwolf-color-picker"))
        .order(egui::Order::Foreground)
        .fixed_pos(pos)
        .show(ctx, |ui| {
            popup_frame().show(ui, |ui| {
                ui.set_width(width);
                ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
                ui.label(
                    egui::RichText::new("Цвет")
                        .font(theme::font_semibold(13.0))
                        .color(theme::TEXT),
                );
                for row in 0..2 {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        for col in 0..8 {
                            let preset = COLOR_PRESETS[row * 8 + col];
                            let (rect, resp) =
                                ui.allocate_exact_size(vec2(26.0, 20.0), Sense::click());
                            ui.painter().rect_filled(
                                rect,
                                CornerRadius::same(4),
                                Color32::from_rgb(preset[0], preset[1], preset[2]),
                            );
                            let border = if resp.hovered() {
                                Stroke::new(1.5, Color32::WHITE)
                            } else if preset == rgb {
                                Stroke::new(1.5, theme::ACCENT)
                            } else {
                                Stroke::new(1.0, theme::BORDER_SUBTLE)
                            };
                            ui.painter().rect_stroke(
                                rect,
                                CornerRadius::same(4),
                                border,
                                StrokeKind::Inside,
                            );
                            if resp.clicked() {
                                rgb = preset;
                            }
                        }
                    });
                }
                ui.horizontal(|ui| {
                    let (rect, _) = ui.allocate_exact_size(vec2(64.0, 26.0), Sense::hover());
                    ui.painter().rect_filled(
                        rect,
                        CornerRadius::same(6),
                        Color32::from_rgb(rgb[0], rgb[1], rgb[2]),
                    );
                    ui.painter().rect_stroke(
                        rect,
                        CornerRadius::same(6),
                        Stroke::new(1.0, theme::BORDER_SUBTLE),
                        StrokeKind::Inside,
                    );
                    ui.label(
                        egui::RichText::new(format!("#{:02X}{:02X}{:02X}", rgb[0], rgb[1], rgb[2]))
                            .font(theme::font(13.0))
                            .color(theme::TEXT_MUTED),
                    );
                });
                ui.add(egui::Slider::new(&mut rgb[0], 0..=255).text("К"));
                ui.add(egui::Slider::new(&mut rgb[1], 0..=255).text("З"));
                ui.add(egui::Slider::new(&mut rgb[2], 0..=255).text("С"));
                ui.add_space(2.0);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if dialog_button(ui, "ОК", true) {
                        decision = Some(true);
                    }
                    if dialog_button(ui, "Отмена", false) {
                        decision = Some(false);
                    }
                });
            });
        });
    browser.controls.rect = area.response.rect;
    browser.controls.color_edit = Some(rgb);
    if decision.is_none() && ctx.input(|i| i.pointer.any_pressed()) {
        let pointer = ctx.input(|i| i.pointer.interact_pos());
        let inside = pointer.is_some_and(|pointer| area.response.rect.contains(pointer));
        if !inside {
            decision = Some(false);
        }
    }
    match decision {
        Some(true) => {
            picker.select(Some(servo::RgbColor {
                red: rgb[0],
                green: rgb[1],
                blue: rgb[2],
            }));
            picker.submit();
            browser.controls.color_edit = None;
        },
        Some(false) => {
            drop(picker);
            browser.controls.color_edit = None;
        },
        None => {
            browser.controls.color_picker = Some(picker);
        },
    }
}

fn context_action_label(action: ContextMenuAction, _fallback: &str) -> String {
    match action {
        ContextMenuAction::GoBack => "Назад".to_owned(),
        ContextMenuAction::GoForward => "Вперёд".to_owned(),
        ContextMenuAction::Reload => "Обновить".to_owned(),
        ContextMenuAction::CopyLink => "Копировать ссылку".to_owned(),
        ContextMenuAction::OpenLinkInNewWebView => "Открыть в новой вкладке".to_owned(),
        ContextMenuAction::CopyImageLink => "Копировать адрес картинки".to_owned(),
        ContextMenuAction::OpenImageInNewView => "Открыть картинку в новой вкладке".to_owned(),
        ContextMenuAction::Cut => "Вырезать".to_owned(),
        ContextMenuAction::Copy => "Копировать".to_owned(),
        ContextMenuAction::Paste => "Вставить".to_owned(),
        ContextMenuAction::SelectAll => "Выделить всё".to_owned(),
    }
}

fn draw_context_menu(ctx: &egui::Context, browser: &mut Browser, actions: &mut Vec<Action>) {
    let Some(menu) = browser.controls.context_menu.take() else {
        return;
    };
    let ppp = ctx.pixels_per_point().max(0.01);
    let element = menu.position();
    let entries: Vec<Option<(String, ContextMenuAction, bool)>> = menu
        .items()
        .iter()
        .map(|item| match item {
            ContextMenuItem::Item {
                label,
                action,
                enabled,
            } => Some((context_action_label(*action, label), *action, *enabled)),
            ContextMenuItem::Separator => None,
        })
        .collect();
    let info = menu.element_info();
    let link_url = info.link_url.as_ref().map(|url| url.as_str().to_owned());
    let image_url = info.image_url.as_ref().map(|url| url.as_str().to_owned());
    let width = 248.0;
    let screen = ctx.content_rect();
    let custom_rows = usize::from(link_url.is_some()) + usize::from(image_url.is_some());
    let height = (entries.len() + custom_rows) as f32 * 30.0 + 24.0;
    let pos = egui::pos2(
        (browser.content_rect.left() + element.min.x as f32 / ppp)
            .clamp(screen.left() + 4.0, (screen.right() - width - 16.0).max(4.0)),
        (browser.content_rect.top() + element.max.y as f32 / ppp)
            .clamp(screen.top() + 4.0, (screen.bottom() - height - 4.0).max(4.0)),
    );
    let mut chosen: Option<ContextMenuAction> = None;
    let mut save_link = false;
    let mut save_image = false;
    let area = egui::Area::new(Id::unique("waterwolf-context-menu"))
        .order(egui::Order::Foreground)
        .fixed_pos(pos)
        .show(ctx, |ui| {
            popup_frame().show(ui, |ui| {
                ui.set_width(width);
                ui.spacing_mut().item_spacing.y = 2.0;
                for entry in &entries {
                    match entry {
                        Some((label, action, enabled)) => {
                            if popup_row(ui, label, "", !*enabled) {
                                chosen = Some(*action);
                            }
                        },
                        None => menu_separator(ui),
                    }
                }
                if link_url.is_some() || image_url.is_some() {
                    menu_separator(ui);
                }
                if link_url.is_some() && popup_row(ui, "Сохранить ссылку как…", "", false) {
                    save_link = true;
                }
                if image_url.is_some() && popup_row(ui, "Сохранить изображение как…", "", false) {
                    save_image = true;
                }
            });
        });
    browser.controls.rect = area.response.rect;
    if save_link {
        menu.dismiss();
        if let Some(url) = link_url {
            actions.push(Action::SaveLink(url));
        }
    } else if save_image {
        menu.dismiss();
        if let Some(url) = image_url {
            actions.push(Action::SaveImage(url));
        }
    } else if let Some(action) = chosen {
        menu.select(action);
    } else if ctx.input(|i| i.pointer.any_pressed()) {
        let pointer = ctx.input(|i| i.pointer.interact_pos());
        let inside = pointer.is_some_and(|pointer| area.response.rect.contains(pointer));
        if inside {
            browser.controls.context_menu = Some(menu);
        } else {
            menu.dismiss();
        }
    } else {
        browser.controls.context_menu = Some(menu);
    }
}

fn dialog_button(ui: &mut Ui, label: &str, primary: bool) -> bool {
    let (rect, resp) = ui.allocate_exact_size(vec2(96.0, 32.0), Sense::click());
    let hovered = resp.hovered();
    let fill = if primary {
        if hovered {
            theme::ACCENT.gamma_multiply(1.15)
        } else {
            theme::ACCENT
        }
    } else if hovered {
        theme::overlay(24)
    } else {
        theme::overlay(12)
    };
    ui.painter().rect_filled(rect, CornerRadius::same(8), fill);
    ui.painter().text(
        rect.center(),
        Align2::CENTER_CENTER,
        label,
        theme::font_semibold(13.0),
        if primary {
            Color32::WHITE
        } else {
            theme::TEXT
        },
    );
    resp.clicked()
}

fn draw_dialog(ctx: &egui::Context, browser: &mut Browser) {
    let Some(state) = browser.controls.dialog.as_ref() else {
        return;
    };
    let message = state.dialog.message().to_owned();
    let is_prompt = matches!(state.dialog, SimpleDialog::Prompt(_));
    let is_alert = matches!(state.dialog, SimpleDialog::Alert(_));
    let focus_requested = state.focus_requested;
    let mut input = state.input.clone();
    let mut result: Option<bool> = None;
    let mut focus_now = focus_requested;
    let modal = egui::Modal::new(Id::unique("waterwolf-page-dialog")).show(ctx, |ui| {
        popup_frame()
            .inner_margin(Margin::same(18))
            .corner_radius(CornerRadius::same(12))
            .show(ui, |ui| {
                ui.set_width(380.0);
                if !is_prompt && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                    result = Some(true);
                }
                ui.label(
                    egui::RichText::new(&message)
                        .font(theme::font(14.0))
                        .color(theme::TEXT),
                );
                if is_prompt {
                    ui.add_space(10.0);
                    let resp = ui.add(
                        egui::TextEdit::singleline(&mut input)
                            .font(theme::font(14.0))
                            .align(Align2::LEFT_CENTER)
                            .text_color(theme::TEXT)
                            .desired_width(f32::INFINITY),
                    );
                    if !focus_now {
                        resp.request_focus();
                        focus_now = true;
                    }
                    if resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                        result = Some(true);
                    }
                }
                ui.add_space(14.0);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if dialog_button(ui, "ОК", true) {
                        result = Some(true);
                    }
                    if !is_alert && dialog_button(ui, "Отмена", false) {
                        result = Some(false);
                    }
                });
            });
    });
    browser.controls.rect = modal.response.rect;
    if let Some(state) = browser.controls.dialog.as_mut() {
        state.input = input;
        state.focus_requested = focus_now;
    }
    if result.is_none() && modal.should_close() {
        result = Some(false);
    }
    let Some(confirm) = result else {
        return;
    };
    let Some(state) = browser.controls.dialog.take() else {
        return;
    };
    if confirm {
        match state.dialog {
            SimpleDialog::Prompt(mut prompt) => {
                prompt.set_current_value(&state.input);
                prompt.confirm();
            },
            other => other.confirm(),
        }
    } else {
        state.dialog.dismiss();
    }
    browser.webview_focused = true;
    browser.surrender_focus = true;
    browser.controls.sync_focus = true;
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
            theme::TEXT
        } else {
            theme::TEXT_MUTED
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
                        .text_color(theme::TEXT)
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
                            theme::TEXT_MUTED,
                        );
                        let (rect, _) =
                            ui.allocate_exact_size(vec2(galley.size().x, row_h), Sense::hover());
                        ui.painter().galley(
                            pos2(rect.left(), rect.center().y - galley.size().y / 2.0),
                            galley,
                            theme::TEXT_MUTED,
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
        theme::TEXT,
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
            theme::TEXT_FAINT
        } else if hovered {
            theme::TEXT
        } else {
            theme::TEXT_MUTED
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
    let page_bg = Color32::from_rgb(0x16, 0x1a, 0x24);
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
    painter.rect_filled(toolbar, 0.0, theme::BG_TOOLBAR);
    painter.line_segment(
        [pos2(rect.left(), toolbar.bottom() - 0.5), pos2(rect.right(), toolbar.bottom() - 0.5)],
        Stroke::new(1.0, theme::BORDER_SUBTLE),
    );
    let icon_center = pos2(rect.left() + 28.0, toolbar.center().y);
    if is_history {
        draw_icon_history(&painter, icon_center, theme::TEXT_MUTED);
    } else if is_bookmarks {
        draw_icon_star(&painter, icon_center, theme::TEXT_MUTED, false);
    } else {
        draw_icon_download(&painter, icon_center, theme::TEXT_MUTED);
    }
    painter.text(
        pos2(rect.left() + 46.0, toolbar.center().y),
        Align2::LEFT_CENTER,
        title,
        theme::font_semibold(15.0),
        theme::TEXT,
    );

    // Search box (right side of the toolbar)
    let search_w = 280.0;
    let search_rect = Rect::from_center_size(
        pos2(rect.right() - 16.0 - search_w / 2.0, toolbar.center().y),
        vec2(search_w, 30.0),
    );
    let search_id = Id::unique("waterwolf-library-search");
    let focused = ctx.memory(|memory| memory.has_focus(search_id));
    painter.rect_filled(search_rect, CornerRadius::same(15), theme::BG_OMNIBOX);
    painter.rect_stroke(
        search_rect,
        CornerRadius::same(15),
        Stroke::new(
            1.0,
            if focused {
                theme::BORDER_FOCUS
            } else {
                theme::BORDER_SUBTLE
            },
        ),
        StrokeKind::Inside,
    );
    draw_library_search_icon(&painter, pos2(search_rect.left() + 16.0, search_rect.center().y), theme::TEXT_FAINT);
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
        .text_color(theme::TEXT)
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
            theme::TEXT_MUTED,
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
    painter.rect_filled(sidebar, 0.0, Color32::from_rgb(0x13, 0x17, 0x20));
    painter.line_segment(
        [pos2(sidebar.right() - 0.5, sidebar.top()), pos2(sidebar.right() - 0.5, sidebar.bottom())],
        Stroke::new(1.0, theme::BORDER_SUBTLE),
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
            theme::TEXT
        } else {
            theme::TEXT_MUTED
        };
        let c = pos2(item_rect.left() + 22.0, item_rect.center().y);
        match *key {
            "history" => draw_icon_history(ui.painter(), c, if selected { theme::ACCENT } else { color }),
            "bookmarks" => draw_icon_star(ui.painter(), c, if selected { theme::ACCENT } else { color }, selected),
            _ => draw_icon_download(ui.painter(), c, if selected { theme::ACCENT } else { color }),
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
        painter.text(center, Align2::CENTER_CENTER, head, theme::font_semibold(15.0), theme::TEXT_MUTED);
        painter.text(
            pos2(center.x, center.y + 24.0),
            Align2::CENTER_CENTER,
            sub,
            theme::font(12.5),
            theme::TEXT_FAINT,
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
                                theme::TEXT_MUTED,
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
                            theme::TEXT_MUTED
                        } else {
                            theme::TEXT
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
                            theme::TEXT_MUTED,
                            text_w,
                        );
                        ui.painter().galley(
                            pos2(row_rect.left() + 46.0, row_rect.top() + 29.0),
                            link_galley,
                            theme::TEXT_MUTED,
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
                                    ui.painter().rect_filled(fill, CornerRadius::same(2), theme::ACCENT);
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
                                    theme::TEXT_MUTED,
                                );
                            } else {
                                let (label, color) = match state {
                                    "done" => (
                                        format!("Готово · {}", crate::timeutil::format_size(row.download_total.max(row.download_received))),
                                        theme::TEXT_MUTED,
                                    ),
                                    "failed" => (
                                        if row.download_error.is_empty() {
                                            "Ошибка загрузки".to_owned()
                                        } else {
                                            format!("Ошибка: {}", row.download_error)
                                        },
                                        theme::DANGER,
                                    ),
                                    _ => ("Отменено".to_owned(), theme::TEXT_FAINT),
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
                                theme::TEXT_MUTED,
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
                                theme::TEXT_FAINT,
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
                                theme::TEXT_MUTED,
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
    painter.rect_filled(footer, 0.0, Color32::from_rgb(0x12, 0x16, 0x1f));
    painter.line_segment(
        [pos2(footer.left(), footer.top() + 0.5), pos2(footer.right(), footer.top() + 0.5)],
        Stroke::new(1.0, theme::BORDER_SUBTLE),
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
        theme::TEXT_FAINT,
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
        .fill(Color32::from_rgb(0x16, 0x1b, 0x26))
        .stroke(Stroke::new(1.0, theme::BORDER_SUBTLE))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(Margin::same(12))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(
                egui::RichText::new(title)
                    .font(theme::font_semibold(13.5))
                    .color(theme::TEXT),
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
                theme::ACCENT
            } else {
                theme::TEXT_MUTED
            },
        ),
    );
    if selected {
        ui.painter().circle_filled(center, 3.5, theme::ACCENT);
    }
    ui.painter().text(
        pos2(rect.left() + 28.0, rect.center().y),
        Align2::LEFT_CENTER,
        name,
        theme::font(13.0),
        theme::TEXT,
    );
    if !detail.is_empty() {
        let galley = ellipsized(
            ui.painter(),
            detail,
            theme::font(11.0),
            theme::TEXT_FAINT,
            (rect.width() - 140.0).max(40.0),
        );
        ui.painter().galley(
            pos2(
                rect.right() - 8.0 - galley.size().x,
                rect.center().y - galley.size().y / 2.0,
            ),
            galley,
            theme::TEXT_FAINT,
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
        theme::TEXT,
    );
    if !detail.is_empty() {
        let galley = ellipsized(
            ui.painter(),
            detail,
            theme::font(11.0),
            theme::TEXT_MUTED,
            (rect.width() - 56.0).max(40.0),
        );
        ui.painter().galley(
            pos2(rect.left() + 2.0, rect.top() + 29.0 - galley.size().y / 2.0),
            galley,
            theme::TEXT_MUTED,
        );
    }
    let switch =
        Rect::from_center_size(pos2(rect.right() - 22.0, rect.center().y), vec2(34.0, 18.0));
    ui.painter().rect_filled(
        switch,
        CornerRadius::same(9),
        if value {
            theme::ACCENT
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
        theme::TEXT,
    );
    let value_galley = ellipsized(
        ui.painter(),
        value,
        theme::font(11.5),
        theme::TEXT_MUTED,
        (rect.width() - width - 110.0).max(20.0),
    );
    ui.painter().galley(
        pos2(
            rect.right() - width - 10.0 - value_galley.size().x,
            rect.center().y - value_galley.size().y / 2.0,
        ),
        value_galley,
        theme::TEXT_MUTED,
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
        theme::TEXT,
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
        theme::TEXT,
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
        theme::TEXT_MUTED,
    );
    changed
}

fn draw_settings_page(
    ui: &mut Ui,
    browser: &mut Browser,
    actions: &mut Vec<Action>,
    rect: Rect,
) {
    ui.scope_builder(egui::UiBuilder::new().max_rect(rect), |ui| {
        let painter = ui.painter().clone();
        draw_vertical_gradient(&painter, rect, theme::START_TOP, theme::START_BOTTOM);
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
                                .color(theme::TEXT),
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
                                            .text_color(theme::TEXT)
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
                                        .color(theme::TEXT_MUTED),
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
                                            .text_color(theme::TEXT)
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
                                        .color(theme::TEXT_MUTED),
                                    );
                                });
                                ui.add_space(10.0);
                                let history_count = browser.store.history.len();
                                let bookmarks_count = browser.store.bookmarks.len();
                                let downloads_count = browser.store.downloads.len();
                                settings_card(ui, "Данные и история", |ui| {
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
                                settings_card(ui, "О браузере", |ui| {
                                    ui.label(
                                        egui::RichText::new("Waterwolf 0.5.1 · движок Servo 0.9")
                                            .font(theme::font(12.5))
                                            .color(theme::TEXT_MUTED),
                                    );
                                    ui.label(
                                        egui::RichText::new(
                                            "Оболочка на Rust + egui. Профиль: %LOCALAPPDATA%\\Waterwolf",
                                        )
                                        .font(theme::font(11.0))
                                        .color(theme::TEXT_FAINT),
                                    );
                                    ui.label(
                                        egui::RichText::new(
                                            "Данные Firefox переносятся скриптом tools/import-firefox.py",
                                        )
                                        .font(theme::font(11.0))
                                        .color(theme::TEXT_FAINT),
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
