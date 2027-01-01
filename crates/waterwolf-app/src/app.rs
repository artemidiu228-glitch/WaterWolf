//! eframe application shell: window, egui pass and WebView2 page placement.

use std::path::PathBuf;
use std::rc::Rc;
use std::time::{Duration, Instant};

use eframe::egui;

use crate::engine::{Action, AppCore};
use crate::theme;
use crate::ui;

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

pub fn base_profile_dir() -> PathBuf {
    #[cfg(target_os = "macos")]
    let base = std::env::var_os("HOME")
        .map(PathBuf::from)
        .map(|home| home.join("Library").join("Application Support"))
        .unwrap_or_else(std::env::temp_dir);
    #[cfg(not(target_os = "macos"))]
    let base = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    let dir = base.join("Waterwolf");
    let _ = std::fs::create_dir_all(&dir);
    dir
}

static PROFILE_OVERRIDE: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
static PROFILE_NAME: std::sync::OnceLock<String> = std::sync::OnceLock::new();
static GUEST_MODE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static APP_MODE_URL: std::sync::OnceLock<String> = std::sync::OnceLock::new();
static WINDOW_ID: std::sync::OnceLock<String> = std::sync::OnceLock::new();
static LAUNCHED_WINDOWS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

pub fn profile_dir() -> PathBuf {
    if let Some(dir) = PROFILE_OVERRIDE.get() {
        let _ = std::fs::create_dir_all(dir);
        return dir.clone();
    }
    base_profile_dir()
}

pub fn private_profile_dir() -> PathBuf {
    profile_dir().join(format!("WebView2-Private-{}", std::process::id()))
}

pub fn active_profile_name() -> String {
    PROFILE_NAME.get().cloned().unwrap_or_else(|| "default".to_owned())
}

pub fn is_guest() -> bool {
    GUEST_MODE.load(std::sync::atomic::Ordering::Relaxed)
}

pub fn app_mode_url() -> Option<String> {
    APP_MODE_URL.get().cloned()
}

pub fn is_app_mode() -> bool {
    APP_MODE_URL.get().is_some()
}

pub fn window_id() -> String {
    WINDOW_ID.get().cloned().unwrap_or_else(|| "main".to_owned())
}

pub fn set_profile(name: &str, guest: bool) {
    if guest {
        GUEST_MODE.store(true, std::sync::atomic::Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "Waterwolf-Guest-{}",
            std::process::id()
        ));
        let _ = std::fs::create_dir_all(&dir);
        let _ = PROFILE_OVERRIDE.set(dir);
        let _ = PROFILE_NAME.set("guest".to_owned());
        return;
    }
    let name = name.trim();
    if name.is_empty() || name.eq_ignore_ascii_case("default") || name.eq_ignore_ascii_case("основной") {
        let _ = PROFILE_NAME.set("default".to_owned());
        return;
    }
    let dir = crate::profiles::dir_for(name);
    let _ = std::fs::create_dir_all(&dir);
    let _ = PROFILE_OVERRIDE.set(dir);
    let _ = PROFILE_NAME.set(crate::profiles::sanitize(name));
}

pub fn set_app_mode(url: &str) {
    let _ = APP_MODE_URL.set(url.to_owned());
}

pub fn set_window_id(id: &str) {
    let _ = WINDOW_ID.set(id.to_owned());
}

/// Spawn another Waterwolf process with the given arguments.
/// Register Waterwolf capabilities in HKCU and open Windows default-apps settings.
pub fn register_as_default_browser() -> String {
    #[cfg(target_os = "windows")]
    {
        let Ok(exe) = std::env::current_exe() else {
            return "Не удалось определить путь к waterwolf.exe".to_owned();
        };
        let exe = exe.to_string_lossy().to_string();
        let reg = |args: &[&str]| {
            let _ = std::process::Command::new("reg")
                .args(["add"])
                .args(args)
                .args(["/f"])
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .status();
        };
        reg(&["HKCU\\Software\\Waterwolf\\Capabilities", "/v", "ApplicationName", "/d", "Waterwolf"]);
        reg(&["HKCU\\Software\\Waterwolf\\Capabilities", "/v", "ApplicationDescription", "/d", "Waterwolf — личный браузер"]);
        reg(&["HKCU\\Software\\Waterwolf\\Capabilities", "/v", "ApplicationIcon", "/d", &format!("\"{exe}\",0")]);
        reg(&["HKCU\\Software\\Waterwolf\\Capabilities\\URLAssociations", "/v", "http", "/d", "WaterwolfHTML"]);
        reg(&["HKCU\\Software\\Waterwolf\\Capabilities\\URLAssociations", "/v", "https", "/d", "WaterwolfHTML"]);
        reg(&["HKCU\\Software\\Waterwolf\\Capabilities\\FileAssociations", "/v", ".html", "/d", "WaterwolfHTML"]);
        reg(&["HKCU\\Software\\Waterwolf\\Capabilities\\FileAssociations", "/v", ".htm", "/d", "WaterwolfHTML"]);
        reg(&["HKCU\\Software\\Waterwolf\\Capabilities\\URLAssociations", "/v", "mailto", "/d", "WaterwolfMailto"]);
        reg(&["HKCU\\Software\\Waterwolf\\Capabilities\\URLAssociations", "/v", "webcal", "/d", "WaterwolfWebcal"]);
        reg(&["HKCU\\Software\\Classes\\WaterwolfHTML", "/ve", "/d", "Waterwolf HTML Document"]);
        reg(&["HKCU\\Software\\Classes\\WaterwolfHTML\\DefaultIcon", "/ve", "/d", &format!("\"{exe}\",0")]);
        reg(&["HKCU\\Software\\Classes\\WaterwolfHTML\\shell\\open\\command", "/ve", "/d", &format!("\"{exe}\" \"%1\"")]);
        reg(&["HKCU\\Software\\Classes\\WaterwolfMailto", "/ve", "/d", "Waterwolf Mail Link"]);
        reg(&["HKCU\\Software\\Classes\\WaterwolfMailto\\DefaultIcon", "/ve", "/d", &format!("\"{exe}\",0")]);
        reg(&["HKCU\\Software\\Classes\\WaterwolfMailto\\shell\\open\\command", "/ve", "/d", &format!("\"{exe}\" \"%1\"")]);
        reg(&["HKCU\\Software\\Classes\\WaterwolfWebcal", "/ve", "/d", "Waterwolf Calendar Link"]);
        reg(&["HKCU\\Software\\Classes\\WaterwolfWebcal\\DefaultIcon", "/ve", "/d", &format!("\"{exe}\",0")]);
        reg(&["HKCU\\Software\\Classes\\WaterwolfWebcal\\shell\\open\\command", "/ve", "/d", &format!("\"{exe}\" \"%1\"")]);
        reg(&["HKCU\\Software\\RegisteredApplications", "/v", "Waterwolf", "/d", "Software\\Waterwolf\\Capabilities"]);
        let _ = std::process::Command::new("cmd")
            .args(["/C", "start", "", "ms-settings:defaultapps"])
            .spawn();
        "Waterwolf зарегистрирован в системе; выберите его браузером по умолчанию в открывшемся окне настроек Windows".to_owned()
    }
    #[cfg(not(target_os = "windows"))]
    {
        "Регистрация браузера по умолчанию доступна только в Windows".to_owned()
    }
}

pub fn launch_process(args: &[String]) -> bool {
    let Ok(exe) = std::env::current_exe() else {
        return false;
    };
    std::process::Command::new(exe).args(args).spawn().is_ok()
}

/// Open a new browser window (optionally with URLs, private mode, a profile or
/// standalone app mode). Returns true when the process started.
pub fn launch_new_window(
    urls: &[String],
    private: bool,
    profile: Option<&str>,
    app_url: Option<&str>,
    restore_window: bool,
) -> bool {
    let count = LAUNCHED_WINDOWS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let id = format!("w-{}-{count}", crate::timeutil::now_unix());
    let mut args: Vec<String> = vec!["--new-window".to_owned(), "--window-id".to_owned(), id];
    if let Some(profile) = profile {
        if !profile.is_empty() && !profile.eq_ignore_ascii_case("default") && !profile.eq_ignore_ascii_case("guest") {
            args.push("--profile".to_owned());
            args.push(profile.to_owned());
        }
    }
    if private {
        args.push("--private".to_owned());
    }
    if restore_window {
        args.push("--restore-window".to_owned());
    }
    if let Some(app) = app_url {
        args.push(format!("--app={app}"));
    } else {
        for url in urls {
            args.push(url.clone());
        }
    }
    launch_process(&args)
}

pub fn launch_profile(name: &str) -> bool {
    let mut args: Vec<String> = vec!["--new-window".to_owned(), "--window-id".to_owned(), format!("w-{}-{}", crate::timeutil::now_unix(), LAUNCHED_WINDOWS.fetch_add(1, std::sync::atomic::Ordering::Relaxed))];
    if !name.eq_ignore_ascii_case("default") {
        args.push("--profile".to_owned());
        args.push(name.to_owned());
    }
    launch_process(&args)
}

pub fn launch_guest_window() -> bool {
    let count = LAUNCHED_WINDOWS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let args = vec![
        "--new-window".to_owned(),
        "--window-id".to_owned(),
        format!("guest-{}-{count}", crate::timeutil::now_unix()),
        "--guest".to_owned(),
        "--private".to_owned(),
    ];
    launch_process(&args)
}

/// Idle time after which unused pages are paged out while the window is in the
/// foreground / unfocused / minimized.
const IDLE_TRIM_FOREGROUND: Duration = Duration::from_secs(45);
const IDLE_TRIM_UNFOCUSED: Duration = Duration::from_secs(8);

/// How close to the window edge (in physical pixels) a drag starts a resize.
const RESIZE_BORDER: f32 = 5.0;

/// Window-related actions that need egui viewport commands.
pub fn perform_action(core: &Rc<AppCore>, action: Action) {
    if std::env::var_os("WATERWOLF_DEBUG_WEB").is_some() {
        eprintln!("[action] {action:?}");
    }
    match action {
        Action::Quit | Action::CloseWindow => {
            core.record_closed_window();
            core.save_last_closed_window();
            core.save_session();
            core.unregister_window();
            core.browser.borrow_mut().quit_requested = true;
            core.egui_ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        },
        Action::DragWindow => {
            core.egui_ctx
                .send_viewport_cmd(egui::ViewportCommand::StartDrag);
        },
        Action::MinimizeWindow => {
            core.egui_ctx
                .send_viewport_cmd(egui::ViewportCommand::Minimized(true));
        },
        Action::ToggleMaximize => {
            let maximized = core.is_maximized();
            core.egui_ctx
                .send_viewport_cmd(egui::ViewportCommand::Maximized(!maximized));
        },
        Action::ToggleFullscreen => {
            if core.is_fullscreen() {
                core.exit_fullscreen();
                let page_fullscreen =
                    std::mem::replace(&mut core.browser.borrow_mut().page_fullscreen, false);
                if page_fullscreen {
                    if let Some(page) = core.active_page() {
                        page.eval("document.exitFullscreen && document.exitFullscreen().catch(function(){})");
                    }
                }
            } else {
                core.enter_fullscreen();
            }
        },
        other => core.perform(other),
    }
}

pub fn run() -> Result<(), Box<dyn std::error::Error>> {
    trace_timing("process start");
    let mut initial_urls: Vec<String> = Vec::new();
    let mut monitor = None;
    let mut maximized = false;
    let mut private_start = false;
    let mut profile_name: Option<String> = None;
    let mut guest = false;
    let mut app_url: Option<String> = None;
    let mut restore_window = false;
    let mut window_id: Option<String> = None;
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        if let Some(value) = arg.strip_prefix("--profile=") {
            profile_name = Some(value.to_owned());
            continue;
        }
        if let Some(value) = arg.strip_prefix("--app=") {
            app_url = Some(value.to_owned());
            continue;
        }
        if let Some(value) = arg.strip_prefix("--window-id=") {
            window_id = Some(value.to_owned());
            continue;
        }
        match arg.as_str() {
            "--monitor" => {
                monitor = args.next().and_then(|value| value.parse::<usize>().ok());
            },
            "--maximized" => maximized = true,
            "--private" => private_start = true,
            "--profile" => {
                profile_name = args.next();
            },
            "--app" => {
                app_url = args.next();
            },
            "--window-id" => {
                window_id = args.next();
            },
            "--guest" => guest = true,
            "--new-window" => {},
            "--restore-window" => restore_window = true,
            _ if arg.starts_with('-') => {},
            _ if !arg.is_empty() => initial_urls.push(arg),
            _ => {},
        }
    }
    if guest {
        set_profile("guest", true);
        private_start = true;
    } else if let Some(name) = profile_name.as_deref() {
        set_profile(name, false);
    }
    if let Some(id) = window_id {
        set_window_id(&id);
    }
    if let Some(app) = app_url.clone() {
        set_app_mode(&app);
        if !initial_urls.iter().any(|url| url == &app) {
            initial_urls.push(app);
        }
    }
    if restore_window {
        if let Ok(raw) = std::fs::read_to_string(profile_dir().join("last_closed_window.json")) {
            if let Ok(value) = serde_json::from_str::<serde_json::Value>(&raw) {
                if let Some(tabs) = value.get("tabs").and_then(|tabs| tabs.as_array()) {
                    for tab in tabs {
                        if let Some(url) = tab.get("url").and_then(|url| url.as_str()) {
                            if !url.is_empty() {
                                initial_urls.push(url.to_owned());
                            }
                        }
                    }
                }
            }
        }
    }

    let mut wgpu_options = eframe::egui_wgpu::WgpuConfiguration::default();
    wgpu_options.present_above_child_windows = cfg!(target_os = "windows");
    if let eframe::egui_wgpu::WgpuSetup::CreateNew(setup) = &mut wgpu_options.wgpu_setup {
        setup.instance_descriptor.backends = if cfg!(target_os = "macos") {
            eframe::wgpu::Backends::METAL
        } else {
            eframe::wgpu::Backends::DX12
        };
    }
    let options = eframe::NativeOptions {
        renderer: eframe::Renderer::Wgpu,
        wgpu_options,
        viewport: egui::ViewportBuilder::default()
            .with_title("Waterwolf Sonnet")
            .with_decorations(false)
            .with_inner_size([1600.0, 1000.0])
            .with_min_inner_size([800.0, 560.0])
            .with_icon(std::sync::Arc::new(crate::assets::window_icon_data()))
            .with_transparent(cfg!(target_os = "windows"))
            .with_app_id("Waterwolf"),
        persist_window: false,
        centered: false,
        ..Default::default()
    };

    let result = eframe::run_native(
        "Waterwolf Sonnet",
        options,
        Box::new(move |cc| {
            let loaded_settings = crate::settings::Settings::load();
            theme::set_light(loaded_settings.light_theme);
            theme::set_preset(&loaded_settings.theme_preset);
            theme::configure(&cc.egui_ctx);
            cc.egui_ctx.set_zoom_factor(loaded_settings.ui_scale);
            if loaded_settings.reduced_motion {
                cc.egui_ctx.all_styles_mut(|style| style.animation_time = 0.0);
            }
            let core = AppCore::new(cc.egui_ctx.clone());
            Ok(Box::new(App::new(core, initial_urls, monitor, maximized, private_start)))
        }),
    );
    result.map_err(|err| Box::new(err) as Box<dyn std::error::Error>)
}

struct App {
    core: Rc<AppCore>,
    initial_urls: Vec<String>,
    monitor: Option<usize>,
    maximized: bool,
    private_start: bool,
    initialized: bool,
    close_sent: bool,
    ui_seen: bool,
    output_seen: bool,
    started: Instant,
    last_activity: Instant,
    trimmed: bool,
    last_maintenance: Instant,
    last_screen: egui::Rect,
    last_maximized: bool,
    last_memory_log: Instant,
}

impl App {
    fn new(
        core: Rc<AppCore>,
        initial_urls: Vec<String>,
        monitor: Option<usize>,
        maximized: bool,
        private_start: bool,
    ) -> Self {
        Self {
            core,
            initial_urls,
            monitor,
            maximized,
            private_start,
            initialized: false,
            close_sent: false,
            ui_seen: false,
            output_seen: false,
            started: Instant::now(),
            last_activity: Instant::now(),
            trimmed: false,
            last_maintenance: Instant::now(),
            last_screen: egui::Rect::NOTHING,
            last_maximized: false,
            last_memory_log: Instant::now(),
        }
    }

    fn ensure_initialized(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        if self.initialized {
            return;
        }
        let Some(window) = frame.winit_window().cloned() else {
            return;
        };
        self.initialized = true;
        self.core.set_window(window.clone());
        self.core.set_private_window(self.private_start);
        self.core.resume_interrupted_downloads();
        if let Some(monitor) = self.monitor.and_then(|index| nth_monitor(&window, index)) {
            let size = window.outer_size();
            let monitor_pos = monitor.position();
            let monitor_size = monitor.size();
            let x = monitor_pos.x + (monitor_size.width as i32 - size.width as i32) / 2;
            let y = monitor_pos.y + (monitor_size.height as i32 - size.height as i32) / 2;
            window.set_outer_position(winit::dpi::PhysicalPosition::new(x, y));
            if self.maximized {
                ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(true));
            }
        } else if self.maximized {
            ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(true));
        }
        trace_timing("window created");
        self.core.maybe_import_firefox();

        if self.private_start {
            self.core.new_private_tab();
        } else {
            self.core.new_tab();
        }
        let urls = std::mem::take(&mut self.initial_urls);
        let (restore_session, startup_mode, homepage) = {
            let browser = self.core.browser.borrow();
            let mode = browser.settings.startup_mode.clone();
            let restore = mode == "restore" || (mode.is_empty() && browser.settings.restore_session);
            (restore, mode, browser.settings.homepage.clone())
        };
        if urls.is_empty() {
            if restore_session && !self.private_start {
                self.core.restore_session();
            } else if startup_mode == "home" && !homepage.trim().is_empty() && !self.private_start {
                self.core.navigate_active(homepage.trim());
            }
        } else {
            for (index, url) in urls.iter().enumerate() {
                if index > 0 {
                    if self.private_start {
                        self.core.new_private_tab();
                    } else {
                        self.core.new_tab();
                    }
                }
                self.core.navigate_active(url);
            }
            if urls.len() > 1 {
                self.core.perform(Action::ActivateTabIndex(0));
            }
        }
        self.core.sync_tabs();
        self.core.update_window_title();
        trace_timing("window ready");
    }

    fn maintenance(&mut self, ctx: &egui::Context) {
        let core = self.core.clone();
        core.pump_web_events();

        let focused = window_is_active(&core);
        let focus_changed = {
            let mut browser = core.browser.borrow_mut();
            let previous = browser.window_focused;
            browser.window_focused = focused;
            previous != focused
        };
        if focus_changed {
            if focused {
                core.resync_focus();
            } else {
                core.sync_tabs();
            }
        }
        core.scale_factor.set(ctx.pixels_per_point());
        {
            let settings = core.browser.borrow().settings.clone();
            let monitor_name = core
                .window()
                .and_then(|window| window.current_monitor())
                .and_then(|monitor| monitor.name().map(|name| name.to_string()));
            let desired_scale = monitor_name
                .as_deref()
                .and_then(|name| settings.monitor_scale(name))
                .unwrap_or(settings.ui_scale);
            if (ctx.zoom_factor() - desired_scale).abs() > 0.01 {
                ctx.set_zoom_factor(desired_scale);
            }
            let high_contrast = windows_high_contrast();
            let preset = if settings.auto_high_contrast && high_contrast {
                "high_contrast"
            } else if settings.theme_preset.is_empty() {
                if settings.light_theme { "light" } else { "dark" }
            } else {
                settings.theme_preset.as_str()
            };
            theme::set_preset(preset);
        }
        let screen = ctx.content_rect();
        let maximized = core.is_maximized();
        if screen != self.last_screen || maximized != self.last_maximized {
            self.last_screen = screen;
            self.last_maximized = maximized;
            if std::env::var_os("WATERWOLF_DEBUG_WEB").is_some() {
                eprintln!("[win] screen={screen:?} maximized={maximized} focused={focused}");
            }
        }

        let import_active = core.import_active();
        if import_active || self.last_maintenance.elapsed() >= Duration::from_millis(700) {
            self.last_maintenance = Instant::now();
            core.maintenance();
        }
        if import_active {
            ctx.request_repaint_after(Duration::from_millis(20));
        }
        let session_dirty = std::mem::replace(&mut core.browser.borrow_mut().session_dirty, false);
        if session_dirty {
            core.save_session();
        }
        core.sync_downloads();
        if std::env::var_os("WATERWOLF_DEBUG_MEMORY").is_some() {
            ctx.request_repaint_after(Duration::from_secs(2));
        }
        if std::env::var_os("WATERWOLF_DEBUG_MEMORY").is_some()
            && self.last_memory_log.elapsed() >= Duration::from_secs(2)
        {
            self.last_memory_log = Instant::now();
            let browser = core.browser.borrow();
            let loaded = browser.tabs.iter().filter(|tab| tab.webview.is_some()).count();
            let total = browser.tabs.len();
            drop(browser);
            eprintln!(
                "[mem] total_mb={:.1} loaded={} tabs={}",
                AppCore::memory_usage_bytes() as f64 / (1024.0 * 1024.0),
                loaded,
                total
            );
        }
        core.browser.borrow_mut().store.save_if_dirty();
        let pending_save = core.browser.borrow_mut().pending_save.take();
        if let Some(url) = pending_save {
            core.start_download(&url);
        }

        let (loading, downloads) = {
            let browser = core.browser.borrow();
            (
                browser
                    .active_tab()
                    .is_some_and(|tab| tab.is_loading() || tab.animating),
                !browser.downloads_active.is_empty(),
            )
        };
        if loading || downloads {
            ctx.request_repaint_after(Duration::from_millis(80));
        }
        if let Some(ms) = std::env::var("WATERWOLF_AUTOCLOSE_MS")
            .ok()
            .and_then(|value| value.parse::<u64>().ok())
        {
            let deadline = Duration::from_millis(ms);
            let elapsed = self.started.elapsed();
            if elapsed < deadline {
                ctx.request_repaint_after(deadline - elapsed);
            }
        }

        let minimized = core
            .window()
            .is_some_and(|window| window.is_minimized().unwrap_or(false));
        let window_focused = focused && !minimized;
        let idle_limit = if window_focused {
            IDLE_TRIM_FOREGROUND
        } else {
            IDLE_TRIM_UNFOCUSED
        };
        let trim_deadline = self.last_activity + idle_limit;
        if !loading && !self.trimmed {
            if Instant::now() >= trim_deadline {
                core.trim_memory();
                self.trimmed = true;
            } else {
                ctx.request_repaint_after(trim_deadline - Instant::now());
            }
        }
    }

    fn escape_action(&self) -> Option<Action> {
        let browser = self.core.browser.borrow();
        if browser.quick_links_editor.is_some() {
            return Some(Action::CloseQuickLinksEditor);
        }
        if browser.find_open {
            return Some(Action::FindClose);
        }
        if browser.menu_open || browser.tab_menu.is_some() {
            return Some(Action::CloseMenu);
        }
        if browser.about_open {
            return Some(Action::CloseAbout);
        }
        if self.core.is_fullscreen() {
            return Some(Action::ToggleFullscreen);
        }
        if browser.active_tab().is_some_and(|tab| tab.is_loading()) {
            return Some(Action::Stop);
        }
        None
    }

    fn update_resize_cursor(&self, ctx: &egui::Context) {
        if self.core.is_maximized() || self.core.is_fullscreen() {
            return;
        }
        let ppp = ctx.pixels_per_point().max(0.01);
        let screen = ctx.content_rect();
        let Some(pos) = ctx.input(|input| input.pointer.hover_pos()) else {
            return;
        };
        let Some(direction) = resize_direction(screen, pos, RESIZE_BORDER / ppp) else {
            return;
        };
        let icon = match direction {
            egui::viewport::ResizeDirection::East
            | egui::viewport::ResizeDirection::West => egui::CursorIcon::ResizeHorizontal,
            egui::viewport::ResizeDirection::North
            | egui::viewport::ResizeDirection::South => egui::CursorIcon::ResizeVertical,
            egui::viewport::ResizeDirection::NorthEast
            | egui::viewport::ResizeDirection::SouthWest => egui::CursorIcon::ResizeNeSw,
            egui::viewport::ResizeDirection::NorthWest
            | egui::viewport::ResizeDirection::SouthEast => egui::CursorIcon::ResizeNwSe,
        };
        ctx.set_cursor_icon(icon);
    }
}

fn window_is_active(core: &Rc<AppCore>) -> bool {
    #[cfg(target_os = "windows")]
    {
        let hwnd = core.parent_hwnd();
        if hwnd == 0 {
            return false;
        }
        let foreground = unsafe {
            windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow()
        };
        foreground.0 as isize == hwnd
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = core;
        true
    }
}

fn nth_monitor(
    window: &winit::window::Window,
    index: usize,
) -> Option<winit::monitor::MonitorHandle> {
    let primary = window.primary_monitor();
    let mut monitors: Vec<_> = window.available_monitors().collect();
    monitors.sort_by_key(|monitor| {
        let is_primary = primary.as_ref().is_some_and(|primary| {
            primary.position() == monitor.position() && primary.size() == monitor.size()
        });
        let position = monitor.position();
        (if is_primary { 0 } else { 1 }, position.x, position.y)
    });
    monitors.into_iter().nth(index.checked_sub(1)?)
}

fn resize_direction(
    screen: egui::Rect,
    position: egui::Pos2,
    border: f32,
) -> Option<egui::viewport::ResizeDirection> {
    use egui::viewport::ResizeDirection;
    let left = position.x < screen.left() + border;
    let right = position.x >= screen.right() - border;
    let top = position.y < screen.top() + border;
    let bottom = position.y >= screen.bottom() - border;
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

fn global_shortcut(
    settings: &crate::settings::Settings,
    key: egui::Key,
    modifiers: egui::Modifiers,
) -> Option<Action> {
    use egui::Key;
    let ctrl = modifiers.ctrl || (cfg!(target_os = "macos") && modifiers.command);
    let alt = modifiers.alt;
    let shift = modifiers.shift;
    if let Some(name) = crate::shortcuts::egui_key_name(key) {
        if let Some(action) = crate::shortcuts::action_for_key(settings, ctrl, shift, alt, name) {
            return Some(action);
        }
    }
    match key {
        Key::F7 => Some(Action::ToggleCaretBrowsing),
        _ => None,
    }
}

#[cfg(target_os = "windows")]
fn windows_high_contrast() -> bool {
    use std::mem::size_of;
    use windows::Win32::UI::Accessibility::{HCF_HIGHCONTRASTON, HIGHCONTRASTW};
    use windows::Win32::UI::WindowsAndMessaging::{
        SystemParametersInfoW, SPI_GETHIGHCONTRAST, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS,
    };
    let mut info = HIGHCONTRASTW {
        cbSize: size_of::<HIGHCONTRASTW>() as u32,
        ..Default::default()
    };
    unsafe {
        SystemParametersInfoW(
            SPI_GETHIGHCONTRAST,
            info.cbSize,
            Some(&mut info as *mut _ as *mut core::ffi::c_void),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
        .is_ok()
            && (info.dwFlags & HCF_HIGHCONTRASTON) != Default::default()
    }
}

#[cfg(not(target_os = "windows"))]
fn windows_high_contrast() -> bool {
    false
}



impl eframe::App for App {
    fn logic(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        self.ensure_initialized(ctx, frame);
        if self.initialized {
            self.maintenance(ctx);
        }
    }

    fn raw_input_hook(&mut self, ctx: &egui::Context, raw_input: &mut egui::RawInput) {
        if !raw_input.events.is_empty() {
            self.last_activity = Instant::now();
            self.trimmed = false;
        }
        if !self.initialized {
            return;
        }
        let ppp = ctx.pixels_per_point().max(0.01);
        let screen = raw_input.screen_rect;
        let mut actions: Vec<Action> = Vec::new();
        let mut consumed = vec![false; raw_input.events.len()];
        for (index, event) in raw_input.events.iter().enumerate() {
            match event {
                egui::Event::PointerButton {
                    pos,
                    button,
                    pressed: true,
                    ..
                } => {
                    let menu_open = {
                        let browser = self.core.browser.borrow();
                        browser.menu_open || browser.tab_menu.is_some()
                    };
                    if menu_open {
                        let inside_menu = {
                            let browser = self.core.browser.borrow();
                            browser.menu_rect.contains(*pos)
                        };
                        if !inside_menu {
                            actions.push(Action::CloseMenu);
                            consumed[index] = true;
                            continue;
                        }
                    }
                    match button {
                        egui::PointerButton::Primary => {
                            if let Some(screen) = screen {
                                if !self.core.is_maximized() && !self.core.is_fullscreen() {
                                    if let Some(direction) =
                                        resize_direction(screen, *pos, RESIZE_BORDER / ppp)
                                    {
                                        ctx.send_viewport_cmd(egui::ViewportCommand::BeginResize(
                                            direction,
                                        ));
                                        consumed[index] = true;
                                    }
                                }
                            }
                        },
                        egui::PointerButton::Extra1 => {
                            if self.core.browser.borrow().quick_links_editor.is_none() {
                                actions.push(Action::Back);
                            }
                            consumed[index] = true;
                        },
                        egui::PointerButton::Extra2 => {
                            if self.core.browser.borrow().quick_links_editor.is_none() {
                                actions.push(Action::Forward);
                            }
                            consumed[index] = true;
                        },
                        _ => {},
                    }
                },
                egui::Event::Key {
                    key,
                    physical_key,
                    pressed: true,
                    modifiers,
                    ..
                } => {
                    let code = physical_key.unwrap_or(*key);
                    if code == egui::Key::Escape {
                        if self.core.browser.borrow().profile_menu_open {
                            self.core.browser.borrow_mut().profile_menu_open = false;
                            consumed[index] = true;
                        } else if let Some(action) = self.escape_action() {
                            actions.push(action);
                            consumed[index] = true;
                        }
                    } else if self.core.browser.borrow().quick_links_editor.is_none() {
                        let shortcut = {
                            let browser = self.core.browser.borrow();
                            global_shortcut(&browser.settings, code, *modifiers)
                        };
                        if let Some(action) = shortcut {
                            actions.push(action);
                            consumed[index] = true;
                        }
                    }
                },
                _ => {},
            }
        }
        if consumed.iter().any(|value| *value) {
            let mut index = 0usize;
            raw_input.events.retain(|_| {
                let keep = !consumed[index];
                index += 1;
                keep
            });
        }
        for action in actions {
            perform_action(&self.core, action);
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.ensure_initialized(&ctx, frame);
        let core = self.core.clone();
        core.pump_web_events();
        self.update_resize_cursor(&ctx);

        if !self.ui_seen {
            self.ui_seen = true;
            trace_timing("first ui pass");
        }
        let mut actions: Vec<Action> = Vec::new();
        ui::draw(ui, &core, &mut actions);
        for action in actions {
            perform_action(&core, action);
        }
        core.sync_tabs();

        let autoclose = std::env::var("WATERWOLF_AUTOCLOSE_MS")
            .ok()
            .and_then(|value| value.parse::<u64>().ok())
            .is_some_and(|ms| self.started.elapsed() >= Duration::from_millis(ms));
        if (core.browser.borrow().quit_requested || autoclose) && !self.close_sent {
            self.close_sent = true;
            core.record_closed_window();
            core.save_last_closed_window();
            core.save_session();
            core.unregister_window();
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }

    fn output_hook(&mut self, ctx: &egui::Context, output: &mut egui::FullOutput) {
        if !self.initialized {
            return;
        }
        if !self.output_seen {
            self.output_seen = true;
            trace_timing("first output hook");
        }
        self.core
            .place_pages(ctx, &output.platform_output.embedded_views);
    }

    fn on_exit(&mut self) {
        {
            let browser = self.core.browser.borrow();
            if browser.settings.clear_on_exit {
                #[cfg(target_os = "macos")]
                {
                    drop(browser);
                    self.core.clear_browsing_data_now();
                }
                #[cfg(target_os = "windows")]
                {
                    let dir = crate::app::profile_dir().join("WebView2");
                    let _ = std::fs::create_dir_all(&dir);
                    let _ = std::fs::write(dir.join("clear-on-exit.pending"), b"1");
                }
            }
        }
        {
            let mut browser = self.core.browser.borrow_mut();
            if browser.settings.clear_history_on_exit {
                browser.store.clear_history();
            }
            browser.passwords.save_if_dirty();
            browser.store.save_if_dirty();
        }
        self.core.save_session();
        self.core.unregister_window();
        #[cfg(target_os = "windows")]
        let _ = std::fs::remove_dir_all(crate::app::private_profile_dir());
        let _ = std::fs::remove_dir_all(crate::app::profile_dir().join("WebView2-Private"));
        if crate::app::is_guest() {
            let dir = crate::app::profile_dir();
            let _ = std::fs::remove_dir_all(dir);
        }
    }

    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        theme::bg_chrome().to_normalized_gamma_f32()
    }
}
