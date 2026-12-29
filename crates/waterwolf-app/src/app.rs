//! winit application: window + event loop + input routing between the egui
//! chrome and the active WebView.

use std::path::PathBuf;
use std::rc::Rc;
use std::time::{Duration, Instant};

use servo::{
    DevicePoint, EventLoopWaker, InputEvent, MouseButton as ServoMouseButton, MouseButtonAction,
    MouseButtonEvent, MouseLeftViewportEvent, MouseMoveEvent, Opts, Preferences, RenderingContext,
    Servo, ServoBuilder, WheelDelta, WheelEvent, WheelMode, WindowRenderingContext,
};
use winit::application::ApplicationHandler;
use winit::dpi::{LogicalSize, PhysicalPosition, PhysicalSize};
use winit::event::{ElementState, KeyEvent, MouseButton, MouseScrollDelta, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy};
use winit::keyboard::{
    Key as WinitKey, KeyCode, ModifiersState, NamedKey as WinitNamedKey, PhysicalKey,
};
use winit::raw_window_handle::{HasDisplayHandle, HasWindowHandle};
#[cfg(target_os = "windows")]
use winit::platform::windows::WindowAttributesExtWindows;
use winit::window::{CursorIcon, ResizeDirection, Window, WindowId};

use crate::engine::{Action, AppCore};
use crate::keyutils::{keyboard_event_from_winit, keyboard_modifiers_from_winit_modifiers};
use crate::{theme, ui};

#[derive(Debug)]
pub enum UserEvent {
    Wake,
    Repaint,
}

/// Startup phase timings, printed to stderr when `WATERWOLF_TIMING` is set.
pub fn trace_timing(label: &str) {
    if std::env::var_os("WATERWOLF_TIMING").is_none() {
        return;
    }
    static START: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
    let start = *START.get_or_init(std::time::Instant::now);
    eprintln!(
        "[timing] {:>7.1} ms  {label}",
        start.elapsed().as_secs_f64() * 1000.0
    );
}

struct Waker(EventLoopProxy<UserEvent>);

impl EventLoopWaker for Waker {
    fn clone_box(&self) -> Box<dyn EventLoopWaker> {
        Box::new(Self(self.0.clone()))
    }

    fn wake(&self) {
        let _ = self.0.send_event(UserEvent::Wake);
    }
}

pub struct App {
    proxy: EventLoopProxy<UserEvent>,
    initial_urls: Vec<String>,
    monitor: Option<usize>,
    maximized: bool,
    running: Option<Running>,
}

struct Running {
    core: Rc<AppCore>,
    egui: egui_glow::EguiGlow,
    first_frame: bool,
    /// Last user input event (keyboard / mouse / focus).
    last_activity: Instant,
    /// True once the working set has been paged out since the last input.
    trimmed: bool,
}

/// Idle time after which unused pages are paged out while the window is in the
/// foreground / unfocused / minimized.
const IDLE_TRIM_FOREGROUND: Duration = Duration::from_secs(45);
const IDLE_TRIM_UNFOCUSED: Duration = Duration::from_secs(8);

pub fn run() -> Result<(), Box<dyn std::error::Error>> {
    trace_timing("process start");
    let mut initial_urls: Vec<String> = Vec::new();
    let mut monitor = None;
    let mut maximized = false;
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--monitor" => {
                monitor = args.next().and_then(|value| value.parse::<usize>().ok());
            },
            "--maximized" => maximized = true,
            _ if arg.starts_with('-') => {},
            _ if !arg.is_empty() => initial_urls.push(arg),
            _ => {},
        }
    }
    let event_loop = EventLoop::<UserEvent>::with_user_event().build()?;
    event_loop.set_control_flow(ControlFlow::Wait);
    let proxy = event_loop.create_proxy();
    let mut app = App {
        proxy,
        initial_urls,
        monitor,
        maximized,
        running: None,
    };
    event_loop.run_app(&mut app)?;
    Ok(())
}

/// Monitor selected by a 1-based `--monitor` index: the primary display is 1,
/// the remaining displays follow ordered left-to-right, top-to-bottom.
fn nth_monitor(event_loop: &ActiveEventLoop, index: usize) -> Option<winit::monitor::MonitorHandle> {
    let primary = event_loop.primary_monitor();
    let mut monitors: Vec<_> = event_loop.available_monitors().collect();
    monitors.sort_by_key(|monitor| {
        let is_primary = primary.as_ref().is_some_and(|primary| {
            primary.position() == monitor.position() && primary.size() == monitor.size()
        });
        let position = monitor.position();
        (if is_primary { 0 } else { 1 }, position.x, position.y)
    });
    monitors.into_iter().nth(index.checked_sub(1)?)
}

pub fn profile_dir() -> PathBuf {
    let base = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    let dir = base.join("Waterwolf");
    let _ = std::fs::create_dir_all(&dir);
    dir
}

/// How close to the window edge (in physical pixels) a drag starts a resize.
const RESIZE_BORDER: f64 = 5.0;

fn resize_direction(size: PhysicalSize<u32>, position: PhysicalPosition<f64>) -> Option<ResizeDirection> {
    let width = size.width as f64;
    let height = size.height as f64;
    let left = position.x < RESIZE_BORDER;
    let right = position.x >= width - RESIZE_BORDER;
    let top = position.y < RESIZE_BORDER;
    let bottom = position.y >= height - RESIZE_BORDER;
    match (left, right, top, bottom) {
        (true, _, true, _) => Some(ResizeDirection::NorthWest),
        (_, true, true, _) => Some(ResizeDirection::NorthEast),
        (true, _, _, true) => Some(ResizeDirection::SouthWest),
        (_, true, _, true) => Some(ResizeDirection::SouthEast),
        (true, _, _, _) => Some(ResizeDirection::West),
        (_, true, _, _) => Some(ResizeDirection::East),
        (_, _, true, _) => Some(ResizeDirection::North),
        (_, _, _, true) => Some(ResizeDirection::South),
        _ => None,
    }
}

fn resize_cursor(direction: ResizeDirection) -> CursorIcon {
    match direction {
        ResizeDirection::East | ResizeDirection::West => CursorIcon::EwResize,
        ResizeDirection::North | ResizeDirection::South => CursorIcon::NsResize,
        ResizeDirection::NorthEast | ResizeDirection::SouthWest => CursorIcon::NeswResize,
        ResizeDirection::NorthWest | ResizeDirection::SouthEast => CursorIcon::NwseResize,
    }
}

/// Window-related actions that need the winit `Window` directly.
fn perform_window_action(core: &Rc<AppCore>, action: &Action) -> bool {
    match action {
        Action::Quit | Action::CloseWindow => {
            core.save_session();
            core.browser.borrow_mut().quit_requested = true;
            true
        },
        Action::DragWindow => {
            let _ = core.window.drag_window();
            true
        },
        Action::MinimizeWindow => {
            core.window.set_minimized(true);
            true
        },
        Action::ToggleMaximize => {
            let window = &core.window;
            window.set_maximized(!window.is_maximized());
            true
        },
        Action::ToggleFullscreen => {
            if core.window.fullscreen().is_some() {
                core.exit_fullscreen();
                let page_fullscreen = std::mem::replace(
                    &mut core.browser.borrow_mut().page_fullscreen,
                    false,
                );
                if page_fullscreen {
                    if let Some(webview) = core.active_webview() {
                        webview.exit_fullscreen();
                    }
                }
            } else {
                core.enter_fullscreen();
            }
            true
        },
        _ => false,
    }
}

impl ApplicationHandler<UserEvent> for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.running.is_some() {
            return;
        }
        trace_timing("resumed");

        let attributes = Window::default_attributes()
            .with_title("Waterwolf")
            .with_decorations(false)
            .with_inner_size(LogicalSize::new(1600.0, 1000.0))
            .with_min_inner_size(LogicalSize::new(800.0, 560.0))
            .with_window_icon(Some(crate::assets::window_icon()))
            .with_visible(false);
        #[cfg(target_os = "windows")]
        let attributes = attributes.with_undecorated_shadow(true);
        let window = event_loop
            .create_window(attributes)
            .expect("failed to create window");

        if let Some(monitor) = self.monitor.and_then(|index| nth_monitor(event_loop, index)) {
            let size = window.outer_size();
            let monitor_pos = monitor.position();
            let monitor_size = monitor.size();
            let x = monitor_pos.x + (monitor_size.width as i32 - size.width as i32) / 2;
            let y = monitor_pos.y + (monitor_size.height as i32 - size.height as i32) / 2;
            window.set_outer_position(PhysicalPosition::new(x, y));
            if self.maximized {
                window.set_maximized(true);
            }
        }

        trace_timing("window created");

        let display_handle = event_loop
            .display_handle()
            .expect("could not get display handle");
        let window_handle = window
            .window_handle()
            .expect("could not get window handle");
        let window_context = Rc::new(
            WindowRenderingContext::new(display_handle, window_handle, window.inner_size())
                .expect("failed to create window rendering context"),
        );
        trace_timing("rendering context created");
        let _ = window_context.make_current();
        trace_timing("gl context current");

        let proxy = self.proxy.clone();
        let servo_proxy = self.proxy.clone();
        let servo_factory: Box<dyn Fn() -> Servo> = Box::new(move || {
            let profile = profile_dir();
            let opts = Opts {
                storage_directory: Some(profile.join("storage")),
                cache_directory: Some(profile.join("cache")),
                ..Default::default()
            };
            let mut preferences = Preferences::default();
            preferences.network_http_disk_cache_enabled = true;
            // Modern CSS that real sites depend on (all off by default in Servo 0.9).
            // Features whose layout implementation in Servo is still a stub stay off:
            // display:-webkit-box / line-clamp, background-clip:text, flex-wrap:balance,
            // counters, ruby, grid-lanes, light-dark() images. -webkit-text-fill-color
            // stays off too: without background-clip:text it would make gradient text
            // invisible.
            // Spread style/layout work over more of the available cores: the
            // Servo defaults (3 style threads, 4 pool workers) leave most of a
            // 12-thread CPU idle while a heavy page like the TikTok feed updates.
            preferences.layout_threads = 6;
            preferences.layout_parallelism_job_count_minimum = 2;
            preferences.layout_parallelism_job_size_minimum = 8;
            preferences.thread_pool_workers_max = 8;
            preferences.layout_css_anchor_positioning_enabled = true;
            preferences.layout_css_aspect_ratio_enabled = true;
            preferences.layout_css_backdrop_filter_enabled = true;
            preferences.layout_css_columns_enabled = true;
            preferences.layout_css_container_queries_enabled = true;
            preferences.layout_css_font_variations_enabled = true;
            preferences.layout_css_writing_mode_enabled = true;
            // Web platform APIs that real sites expect (also off by default in Servo 0.9).
            preferences.dom_adoptedstylesheet_enabled = true;
            preferences.dom_async_clipboard_enabled = true;
            preferences.dom_entries_api_enabled = true;
            preferences.dom_exec_command_enabled = true;
            preferences.dom_fontface_enabled = true;
            preferences.dom_indexeddb_enabled = true;
            preferences.dom_intersection_observer_enabled = true;
            preferences.dom_permissions_enabled = true;
            preferences.dom_storage_manager_api_enabled = true;
            preferences.dom_web_animations_enabled = true;
            preferences.dom_webgl2_enabled = true;
            preferences.dom_media_source_enabled = true;
            preferences.dom_serviceworker_enabled = true;
            preferences.dom_offscreen_canvas_enabled = true;
            preferences.dom_notification_enabled = true;
            preferences.dom_sanitizer_enabled = true;
            preferences.dom_worklet_enabled = true;
            preferences.dom_wakelock_enabled = true;
            preferences.dom_composition_event_enabled = true;
            preferences.dom_navigator_protocol_handlers_enabled = true;
            preferences.dom_visual_viewport_enabled = true;
            preferences.dom_allow_preloading_module_descendants = true;
            preferences.container_timing_enabled = true;
            preferences.largest_contentful_paint_enabled = true;
            preferences.layout_css_background_clip_text_enabled = true;
            preferences.layout_css_ellipse_corners_enabled = true;
            preferences.layout_css_has_selector_enabled = true;
            preferences.layout_css_masking_enabled = true;
            preferences.layout_css_svg_properties_enabled = true;
            preferences.layout_css_webkit_text_fill_color_enabled = true;
            preferences.mathml_core_enabled = true;
            stylo_static_prefs::set_pref!("layout.css.has-selector.enabled", true);
            stylo_static_prefs::set_pref!("layout.css.nth-child-of.enabled", true);
            stylo_static_prefs::set_pref!("layout.css.text-overflow.enabled", true);
            stylo_static_prefs::set_pref!("layout.css.appearance.enabled", true);
            stylo_static_prefs::set_pref!("layout.css.word-break.break-word.enabled", true);
            stylo_static_prefs::set_pref!("layout.css.masking.enabled", true);
            stylo_static_prefs::set_pref!("layout.css.overscroll-behavior.enabled", true);
            stylo_static_prefs::set_pref!("layout.css.scrollbar-styling.enabled", true);
            stylo_static_prefs::set_pref!("layout.css.scrollbar-gutter.enabled", true);
            stylo_static_prefs::set_pref!("layout.css.text-wrap-style.balance.enabled", true);
            stylo_static_prefs::set_pref!("layout.css.text-wrap-style.pretty.enabled", true);
            stylo_static_prefs::set_pref!("layout.css.webkit-text-stroke.enabled", true);
            stylo_static_prefs::set_pref!("layout.css.hyphens.enabled", true);
            stylo_static_prefs::set_pref!("layout.css.text-underline-position.enabled", true);
            stylo_static_prefs::set_pref!("layout.css.text-emphasis.enabled", true);
            stylo_static_prefs::set_pref!("layout.css.image-orientation.enabled", true);
            stylo_static_prefs::set_pref!("layout.css.transform-box.enabled", true);
            stylo_static_prefs::set_pref!("layout.css.first-line.enabled", true);
            stylo_static_prefs::set_pref!("layout.css.shape-outside.enabled", true);
            stylo_static_prefs::set_pref!("layout.css.resize.enabled", true);
            stylo_static_prefs::set_pref!("layout.css.zoom.enabled", true);
            stylo_static_prefs::set_pref!("layout.css.column-rule.enabled", true);
            stylo_static_prefs::set_pref!("layout.css.break-properties.enabled", true);
            stylo_static_prefs::set_pref!("layout.css.font-synthesis.enabled", true);
            stylo_static_prefs::set_pref!("layout.css.font-size-adjust.enabled", true);
            stylo_static_prefs::set_pref!("layout.css.font-variant-caps.all-values.enabled", true);
            stylo_static_prefs::set_pref!("layout.css.grid-template-subgrid-value.enabled", true);
            stylo_static_prefs::set_pref!("layout.css.at-scope.enabled", true);
            stylo_static_prefs::set_pref!("layout.css.style-queries.enabled", true);
            stylo_static_prefs::set_pref!("layout.css.scroll-behavior.enabled", true);
            stylo_static_prefs::set_pref!("layout.css.svg-properties.enabled", true);
            stylo_static_prefs::set_pref!("layout.css.text-box.enabled", true);
            stylo_static_prefs::set_pref!("layout.css.white-space-collapse.preserve-spaces.enabled", true);
            ServoBuilder::default()
                .opts(opts)
                .preferences(preferences)
                .event_loop_waker(Box::new(Waker(servo_proxy.clone())))
                .build()
        });
        let core = AppCore::new(window, window_context.clone(), servo_factory, proxy.clone());
        trace_timing("window + rendering context ready");

        let egui = egui_glow::EguiGlow::new(
            event_loop,
            window_context.glow_gl_api(),
            None,
            None,
            false,
        );
        theme::configure(&egui.egui_ctx);
        trace_timing("egui + theme ready");

        core.new_tab();
        let urls = std::mem::take(&mut self.initial_urls);
        let restore_session = core.browser.borrow().settings.restore_session;
        if urls.is_empty() {
            if restore_session {
                core.restore_session();
            }
        } else {
            for (index, url) in urls.iter().enumerate() {
                if index > 0 {
                    core.new_tab();
                }
                core.navigate_active(url);
            }
            if urls.len() > 1 {
                core.perform(Action::ActivateTabIndex(0));
            }
        }

        core.window.set_visible(true);
        core.window.request_redraw();
        trace_timing("window visible");
        self.running = Some(Running {
            core,
            egui,
            first_frame: true,
            last_activity: Instant::now(),
            trimmed: false,
        });
    }

    fn user_event(&mut self, _event_loop: &ActiveEventLoop, event: UserEvent) {
        if let Some(running) = &self.running {
            match event {
                UserEvent::Wake => running.core.spin_servo(),
                UserEvent::Repaint => running.core.window.request_redraw(),
            }
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _window_id: WindowId, event: WindowEvent) {
        let Some(running) = self.running.as_mut() else {
            return;
        };
        let core = running.core.clone();
        core.spin_servo();

        if !matches!(
            event,
            WindowEvent::RedrawRequested | WindowEvent::Resized(_) | WindowEvent::ScaleFactorChanged { .. }
        ) {
            running.last_activity = Instant::now();
            running.trimmed = false;
        }

        match event {
            WindowEvent::CloseRequested => {
                core.save_session();
                event_loop.exit();
            },
            WindowEvent::Resized(size) => {
                core.window_context.resize(size);
                core.window.request_redraw();
            },
            WindowEvent::ScaleFactorChanged { scale_factor, .. } => {
                core.scale_factor.set(scale_factor as f32);
                core.window.request_redraw();
            },
            WindowEvent::Focused(focused) => {
                core.browser.borrow_mut().window_focused = focused;
                core.sync_tabs();
                let response = running
                    .egui
                    .on_window_event(&core.window, &WindowEvent::Focused(focused));
                if response.repaint {
                    core.window.request_redraw();
                }
            },
            WindowEvent::RedrawRequested => {
                paint(running);
                if core.browser.borrow().quit_requested {
                    event_loop.exit();
                }
            },
            other => handle_input(event_loop, running, other),
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        let Some(running) = self.running.as_mut() else {
            return;
        };
        let core = running.core.clone();

        if core.auto_unload_tabs() {
            core.trim_memory();
            running.trimmed = true;
        }
        let session_dirty = {
            let mut browser = core.browser.borrow_mut();
            std::mem::replace(&mut browser.session_dirty, false)
        };
        if session_dirty {
            core.save_session();
        }
        core.sync_downloads();
        core.browser.borrow_mut().store.save_if_dirty();
        if !core.browser.borrow().downloads_active.is_empty() {
            core.window.request_redraw();
        }
        let pending_save = core.browser.borrow_mut().pending_save.take();
        if let Some(url) = pending_save {
            core.start_download(&url);
        }
        let picker = core.browser.borrow_mut().controls.file_picker.take();
        if let Some(mut picker) = picker {
            let filters: Vec<String> = picker
                .filter_patterns()
                .iter()
                .map(|pattern| pattern.0.clone())
                .collect();
            let multiple = picker.allow_select_multiple();
            let directory = picker.select_directory();
            let paths =
                crate::filedialog::pick_files(&core.window, &filters, multiple, directory);
            match paths {
                Some(paths) if !paths.is_empty() => {
                    picker.select(&paths);
                    picker.submit();
                },
                _ => picker.dismiss(),
            }
            core.window.request_redraw();
        }
        let sync_focus = {
            let mut browser = core.browser.borrow_mut();
            std::mem::replace(&mut browser.controls.sync_focus, false)
        };
        if sync_focus {
            core.sync_tabs();
        }

        let loading = core
            .browser
            .borrow()
            .active_tab()
            .is_some_and(|tab| tab.is_loading() || tab.animating);
        let window_focused = core.browser.borrow().window_focused
            && !core.window.is_minimized().unwrap_or(false);
        let idle_limit = if window_focused {
            IDLE_TRIM_FOREGROUND
        } else {
            IDLE_TRIM_UNFOCUSED
        };
        let trim_deadline = running.last_activity + idle_limit;
        if !loading && !running.trimmed && Instant::now() >= trim_deadline {
            core.trim_memory();
            running.trimmed = true;
        }

        match (!loading && !running.trimmed).then_some(trim_deadline) {
            Some(deadline) => event_loop.set_control_flow(ControlFlow::WaitUntil(deadline)),
            None => event_loop.set_control_flow(ControlFlow::Wait),
        }
    }
}

fn paint(running: &mut Running) {
    let core = running.core.clone();
    if core.window_context.make_current().is_err() {
        return;
    }
    let blit = core.prepare_frame();
    let mut actions: Vec<Action> = Vec::new();
    {
        let core_ref = &core;
        let actions_ref = &mut actions;
        let mut blit = blit;
        running.egui.run(&core.window, move |ui| {
            ui::draw(ui, core_ref, actions_ref, blit.take());
        });
    }

    for action in actions {
        if !perform_window_action(&core, &action) {
            core.perform(action);
        }
    }

    core.paint_active_webview();

    if running.egui.egui_ctx.has_requested_repaint() {
        core.window.request_redraw();
    }

    let _ = core.window_context.prepare_for_rendering();
    running.egui.paint(&core.window);
    core.window_context.present();
    if running.first_frame {
        running.first_frame = false;
        trace_timing("first frame presented");
    }
}

fn execute_action(event_loop: &ActiveEventLoop, running: &mut Running, action: Action) {
    if !perform_window_action(&running.core, &action) {
        running.core.perform(action);
    }
    if running.core.browser.borrow().quit_requested {
        event_loop.exit();
    }
}

fn handle_input(event_loop: &ActiveEventLoop, running: &mut Running, event: WindowEvent) {
    let core = running.core.clone();
    let window = &core.window;

    match event {
        WindowEvent::KeyboardInput { .. } => {
            let WindowEvent::KeyboardInput {
                event: key_event, ..
            } = &event
            else {
                unreachable!()
            };

            if key_event.state == ElementState::Pressed {
                let modifiers = core.browser.borrow().modifiers;
                if std::env::var_os("WATERWOLF_DEBUG_KEYS").is_some() {
                    eprintln!(
                        "key {:?} logical={:?} mods={modifiers:?}",
                        key_event.physical_key, key_event.logical_key
                    );
                }
                if let Some(action) = global_shortcut(key_event, modifiers) {
                    execute_action(event_loop, running, action);
                    return;
                }
                if is_escape(key_event) {
                    let controls_open = core.browser.borrow().controls.is_open();
                    if controls_open {
                        let mut browser = core.browser.borrow_mut();
                        if let Some(dialog) = browser.controls.dialog.take() {
                            dialog.dialog.dismiss();
                            browser.webview_focused = true;
                            browser.surrender_focus = true;
                        } else {
                            browser.controls.close_popups();
                        }
                        drop(browser);
                        core.sync_tabs();
                        core.window.request_redraw();
                        return;
                    }
                    let (menu_open, tab_menu_open, about_open, find_open) = {
                        let browser = core.browser.borrow();
                        (
                            browser.menu_open,
                            browser.tab_menu.is_some(),
                            browser.about_open,
                            browser.find_open,
                        )
                    };
                    if find_open {
                        core.perform(Action::FindClose);
                        return;
                    }
                    if menu_open || tab_menu_open {
                        core.perform(Action::CloseMenu);
                        return;
                    }
                    if about_open {
                        core.perform(Action::CloseAbout);
                        return;
                    }
                    if core.window.fullscreen().is_some() {
                        execute_action(event_loop, running, Action::ToggleFullscreen);
                        return;
                    }
                    if core.browser.borrow().active_tab().is_some_and(|tab| tab.is_loading()) {
                        core.perform(Action::Stop);
                        return;
                    }
                }
            }

            let (webview_focused, modifiers) = {
                let browser = core.browser.borrow();
                (browser.webview_focused, browser.modifiers)
            };
            if webview_focused {
                if let Some(webview) = core.active_webview() {
                    let keyboard_event = keyboard_event_from_winit(key_event, modifiers);
                    webview.notify_input_event(InputEvent::Keyboard(keyboard_event));
                    return;
                }
            }

            let response = running.egui.on_window_event(window, &event);
            if response.repaint {
                window.request_redraw();
            }
        },
        WindowEvent::ModifiersChanged(modifiers) => {
            core.browser.borrow_mut().modifiers = modifiers.state();
            let response = running.egui.on_window_event(window, &event);
            if response.repaint {
                window.request_redraw();
            }
        },
        WindowEvent::CursorMoved { position, .. } => {
            core.browser.borrow_mut().pointer_pos = Some(position);
            let response = running.egui.on_window_event(window, &event);
            if response.repaint {
                window.request_redraw();
            }
            forward_mouse_move(&core, position);
            update_resize_cursor(&core, position);
        },
        WindowEvent::CursorLeft { .. } => {
            leave_webview(&core);
            core.browser.borrow_mut().pointer_pos = None;
            let response = running.egui.on_window_event(window, &event);
            if response.repaint {
                window.request_redraw();
            }
        },
        WindowEvent::MouseInput { state, button, .. } => {
            handle_mouse_button(&core, state, button);
            let response = running.egui.on_window_event(window, &event);
            if response.repaint {
                window.request_redraw();
            }
        },
        WindowEvent::MouseWheel { delta, .. } => {
            handle_wheel(&core, delta);
            let response = running.egui.on_window_event(window, &event);
            if response.repaint {
                window.request_redraw();
            }
        },
        other => {
            let response = running.egui.on_window_event(window, &other);
            if response.repaint {
                window.request_redraw();
            }
        },
    }
}

fn is_escape(key_event: &KeyEvent) -> bool {
    matches!(key_event.logical_key, WinitKey::Named(WinitNamedKey::Escape))
}

fn global_shortcut(key_event: &KeyEvent, modifiers: ModifiersState) -> Option<Action> {
    let ctrl = modifiers.control_key();
    let alt = modifiers.alt_key();
    let shift = modifiers.shift_key();

    // Shortcuts follow physical keys so they keep working on any keyboard layout
    // (e.g. Ctrl+L with a Russian layout active).
    let PhysicalKey::Code(code) = key_event.physical_key else {
        return None;
    };

    if ctrl {
        match code {
            KeyCode::KeyT if shift => return Some(Action::RestoreClosedTab),
            KeyCode::KeyT => return Some(Action::NewTab),
            KeyCode::KeyW => return Some(Action::CloseActiveTab),
            KeyCode::KeyF => return Some(Action::FindOpen),
            KeyCode::KeyD => return Some(Action::ToggleBookmark),
            KeyCode::KeyH => return Some(Action::OpenHistory),
            KeyCode::KeyJ => return Some(Action::OpenDownloads),
            KeyCode::KeyO if shift => return Some(Action::OpenBookmarks),
            KeyCode::KeyL => return Some(Action::FocusAddressBar),
            KeyCode::KeyR => return Some(Action::Reload),
            KeyCode::KeyQ => return Some(Action::Quit),
            KeyCode::Equal | KeyCode::NumpadAdd => return Some(Action::ZoomIn),
            KeyCode::Minus | KeyCode::NumpadSubtract => return Some(Action::ZoomOut),
            KeyCode::Digit0 | KeyCode::Numpad0 => return Some(Action::ZoomReset),
            KeyCode::Tab => {
                return Some(if shift {
                    Action::PrevTab
                } else {
                    Action::NextTab
                });
            },
            KeyCode::Digit1 => return Some(Action::ActivateTabIndex(0)),
            KeyCode::Digit2 => return Some(Action::ActivateTabIndex(1)),
            KeyCode::Digit3 => return Some(Action::ActivateTabIndex(2)),
            KeyCode::Digit4 => return Some(Action::ActivateTabIndex(3)),
            KeyCode::Digit5 => return Some(Action::ActivateTabIndex(4)),
            KeyCode::Digit6 => return Some(Action::ActivateTabIndex(5)),
            KeyCode::Digit7 => return Some(Action::ActivateTabIndex(6)),
            KeyCode::Digit8 => return Some(Action::ActivateTabIndex(7)),
            KeyCode::Digit9 => return Some(Action::ActivateTabIndex(usize::MAX)),
            _ => {},
        }
    }

    match code {
        KeyCode::F5 => Some(Action::Reload),
        KeyCode::F11 => Some(Action::ToggleFullscreen),
        KeyCode::ArrowLeft if alt => Some(Action::Back),
        KeyCode::ArrowRight if alt => Some(Action::Forward),
        KeyCode::KeyD if alt => Some(Action::FocusAddressBar),
        _ => None,
    }
}

/// Pointer position in the coordinate space of the active WebView, if the
/// pointer is over the content area.
fn content_relative(core: &Rc<AppCore>, position: PhysicalPosition<f64>) -> Option<DevicePoint> {
    let browser = core.browser.borrow();
    let ppp = core.scale_factor.get() as f64;
    let rect = browser.content_rect;
    let min_x = rect.left() as f64 * ppp;
    let min_y = rect.top() as f64 * ppp;
    let max_x = rect.right() as f64 * ppp;
    let max_y = rect.bottom() as f64 * ppp;
    if position.x >= min_x && position.x < max_x && position.y >= min_y && position.y < max_y {
        Some(DevicePoint::new(
            (position.x - min_x) as f32,
            (position.y - min_y) as f32,
        ))
    } else {
        None
    }
}

fn forward_mouse_move(core: &Rc<AppCore>, position: PhysicalPosition<f64>) {
    let Some(webview) = core.active_webview() else {
        return;
    };
    if let Some(point) = content_relative(core, position) {
        core.browser.borrow_mut().pointer_in_content = true;
        webview.notify_input_event(InputEvent::MouseMove(MouseMoveEvent::new(point.into())));
    } else {
        let was_inside = {
            let mut browser = core.browser.borrow_mut();
            std::mem::replace(&mut browser.pointer_in_content, false)
        };
        if was_inside {
            webview.notify_input_event(InputEvent::MouseLeftViewport(
                MouseLeftViewportEvent::default(),
            ));
            core.window.set_cursor(CursorIcon::Default);
        }
    }
}

fn update_resize_cursor(core: &Rc<AppCore>, position: PhysicalPosition<f64>) {
    let window = &core.window;
    if !window.is_maximized() && window.fullscreen().is_none() {
        if let Some(direction) = resize_direction(window.inner_size(), position) {
            window.set_cursor(resize_cursor(direction));
            core.browser.borrow_mut().resize_cursor_active = true;
            return;
        }
    }
    let mut browser = core.browser.borrow_mut();
    if browser.resize_cursor_active {
        browser.resize_cursor_active = false;
        window.set_cursor(CursorIcon::Default);
    }
}

fn leave_webview(core: &Rc<AppCore>) {
    let was_inside = {
        let mut browser = core.browser.borrow_mut();
        std::mem::replace(&mut browser.pointer_in_content, false)
    };
    if !was_inside {
        return;
    }
    if let Some(webview) = core.active_webview() {
        webview.notify_input_event(InputEvent::MouseLeftViewport(
            MouseLeftViewportEvent::default(),
        ));
    }
    core.window.set_cursor(CursorIcon::Default);
}

fn handle_mouse_button(core: &Rc<AppCore>, state: ElementState, button: MouseButton) {
    if state == ElementState::Pressed {
        match button {
            MouseButton::Back => {
                core.perform(Action::Back);
                return;
            },
            MouseButton::Forward => {
                core.perform(Action::Forward);
                return;
            },
            _ => {},
        }
        if button == MouseButton::Left
            && !core.window.is_maximized()
            && core.window.fullscreen().is_none()
        {
            let position = core.browser.borrow().pointer_pos;
            if let Some(position) = position {
                if let Some(direction) = resize_direction(core.window.inner_size(), position) {
                    let _ = core.window.drag_resize_window(direction);
                    return;
                }
            }
        }
    }

    let (position, menu_open, tab_menu_open, about_open, menu_rect) = {
        let browser = core.browser.borrow();
        (
            browser.pointer_pos,
            browser.menu_open,
            browser.tab_menu.is_some(),
            browser.about_open,
            browser.menu_rect,
        )
    };
    if menu_open || tab_menu_open {
        if state == ElementState::Pressed {
            let ppp = core.scale_factor.get().max(0.01);
            let inside_menu = position.is_some_and(|pos| {
                let point = egui::pos2(pos.x as f32 / ppp, pos.y as f32 / ppp);
                menu_rect.contains(point)
            });
            if !inside_menu {
                core.perform(Action::CloseMenu);
            }
        }
        return;
    }
    if about_open {
        return;
    }
    let controls_open = core.browser.borrow().controls.is_open();
    if controls_open {
        if state == ElementState::Pressed {
            let ppp = core.scale_factor.get().max(0.01);
            let rect = core.browser.borrow().controls.rect;
            let inside = position.is_some_and(|pos| {
                rect.contains(egui::pos2(pos.x as f32 / ppp, pos.y as f32 / ppp))
            });
            let mut browser = core.browser.borrow_mut();
            if browser.controls.dialog.is_some() {
                // Modal dialog: swallow clicks outside the dialog box.
            } else if !inside {
                browser.controls.close_popups();
            }
        }
        return;
    }
    let Some(position) = position else {
        return;
    };
    let Some(point) = content_relative(core, position) else {
        return;
    };
    let Some(webview) = core.active_webview() else {
        return;
    };

    if state == ElementState::Pressed
        && (button == MouseButton::Left || button == MouseButton::Right)
    {
        {
            let mut browser = core.browser.borrow_mut();
            browser.webview_focused = true;
            browser.address_editing = false;
            browser.surrender_focus = true;
        }
        core.sync_tabs();
        core.window.request_redraw();
    }

    let servo_button = match button {
        MouseButton::Left => ServoMouseButton::Primary,
        MouseButton::Right => ServoMouseButton::Secondary,
        MouseButton::Middle => ServoMouseButton::Auxiliary,
        MouseButton::Back => ServoMouseButton::Back,
        MouseButton::Forward => ServoMouseButton::Forward,
        MouseButton::Other(value) => ServoMouseButton::Other(value),
    };
    let action = match state {
        ElementState::Pressed => MouseButtonAction::Down,
        ElementState::Released => MouseButtonAction::Up,
    };
    webview.notify_input_event(InputEvent::MouseButton(MouseButtonEvent::new(
        action,
        servo_button,
        point.into(),
    )));
}

fn handle_wheel(core: &Rc<AppCore>, delta: MouseScrollDelta) {
    let (position, modifiers, controls_open) = {
        let browser = core.browser.borrow();
        (
            browser.pointer_pos,
            browser.modifiers,
            browser.controls.is_open(),
        )
    };
    if controls_open {
        return;
    }
    let Some(position) = position else {
        return;
    };
    let Some(point) = content_relative(core, position) else {
        return;
    };
    let Some(webview) = core.active_webview() else {
        return;
    };
    let (delta_x, delta_y, mode) = match delta {
        MouseScrollDelta::LineDelta(dx, dy) => {
            ((dx * 76.0) as f64, (dy * 76.0) as f64, WheelMode::DeltaPixel)
        },
        MouseScrollDelta::PixelDelta(delta) => (delta.x, delta.y, WheelMode::DeltaPixel),
    };
    webview.notify_input_event(InputEvent::Wheel(WheelEvent::new(
        WheelDelta {
            x: delta_x,
            y: delta_y,
            z: 0.0,
            mode,
        },
        point.into(),
        keyboard_modifiers_from_winit_modifiers(modifiers),
    )));
}
