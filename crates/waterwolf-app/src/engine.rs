//! Engine layer: owns the Servo instance, the tabs and their WebViews, and
//! applies browser actions that come from the UI.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::{Rc, Weak};
use std::time::Instant;

use serde::{Deserialize, Serialize};

use egui::TextureHandle;
use euclid::Scale;
use servo::{
    Cursor, EmbedderControl, EmbedderControlId, Image, LoadStatus, OffscreenRenderingContext,
    PixelFormat, RenderingContext, Servo, SimpleDialog, UserContentManager, WebView, WebViewBuilder,
    WebViewDelegate, WebViewId, WindowRenderingContext,
};
use url::Url;
use winit::dpi::PhysicalSize;
use winit::keyboard::ModifiersState;
use winit::event_loop::EventLoopProxy;
use winit::window::Window;

use crate::app::UserEvent;
use crate::favicons::StartIcons;

/// Callback that blits a tab's offscreen framebuffer into the window framebuffer.
pub type BlitCallback = Box<dyn Fn(&glow::Context, euclid::default::Rect<i32>) + Send + Sync>;

const ZOOM_STEP: f32 = 1.1;
const ZOOM_MIN: f32 = 0.3;
const ZOOM_MAX: f32 = 5.0;

/// Background tabs stay loaded so switching between them is instant. They
/// are only unloaded when the whole process working set grows past this
/// budget (oldest background tabs first). Override with
/// WATERWOLF_MEMORY_BUDGET_MB; 0 disables the limit.
const DEFAULT_MEMORY_BUDGET_MB: u64 = 1024;

pub struct Favicon {
    pub texture: TextureHandle,
    pub size: [u32; 2],
}

pub struct ChromeTextures {
    pub logo_large: TextureHandle,
    pub logo_small: TextureHandle,
}

pub struct Tab {
    pub id: u64,
    pub webview: Option<WebView>,
    pub offscreen: Option<Rc<OffscreenRenderingContext>>,
    pub title: String,
    pub url: Option<Url>,
    pub load_status: LoadStatus,
    pub can_go_back: bool,
    pub can_go_forward: bool,
    pub favicon: Option<Favicon>,
    pub favicon_dirty: bool,
    pub status_text: Option<String>,
    pub animating: bool,
    pub shown: bool,
    pub zoom: f32,
    /// True when the WebView was dropped to save memory; the tab reloads its
    /// URL when it becomes active again.
    pub unloaded: bool,
    /// Last time this tab was the active one.
    pub last_active: Instant,
}

impl Tab {
    fn new(id: u64) -> Self {
        Self {
            id,
            webview: None,
            offscreen: None,
            title: String::new(),
            url: None,
            load_status: LoadStatus::Complete,
            can_go_back: false,
            can_go_forward: false,
            favicon: None,
            favicon_dirty: false,
            status_text: None,
            animating: false,
            shown: false,
            zoom: 1.0,
            unloaded: false,
            last_active: Instant::now(),
        }
    }

    pub fn is_start_page(&self) -> bool {
        self.webview.is_none() && self.url.is_none()
    }

    /// Built-in page rendered by the shell itself (`waterwolf://history`, …).
    pub fn is_internal(&self) -> bool {
        self.url
            .as_ref()
            .is_some_and(|url| url.scheme() == "waterwolf")
    }

    pub fn is_unloaded(&self) -> bool {
        self.unloaded && self.url.is_some()
    }

    pub fn is_loading(&self) -> bool {
        matches!(self.load_status, LoadStatus::Started | LoadStatus::HeadParsed)
    }

    pub fn display_title(&self) -> String {
        if !self.title.is_empty() {
            return self.title.clone();
        }
        match &self.url {
            Some(url) => url
                .host_str()
                .map(|host| host.trim_start_matches("www.").to_owned())
                .unwrap_or_else(|| url.to_string()),
            None => "Новая вкладка".to_owned(),
        }
    }
}

#[derive(Clone)]
pub struct ClosedTab {
    pub url: String,
    pub title: String,
}

#[derive(Clone)]
pub struct TabMenuState {
    pub tab_id: u64,
    pub pos: egui::Pos2,
}

#[derive(Serialize, Deserialize)]
struct SessionTab {
    url: String,
    #[serde(default)]
    title: String,
}

#[derive(Serialize, Deserialize, Default)]
struct SessionFile {
    #[serde(default)]
    tabs: Vec<SessionTab>,
    #[serde(default)]
    active: usize,
}

pub struct Browser {
    pub tabs: Vec<Tab>,
    pub active: usize,
    pub next_id: u64,
    /// Text currently in the address bar (omnibox).
    pub address: String,
    /// True while the user is editing the address bar.
    pub address_editing: bool,
    /// Set to request egui focus + select-all on the address bar.
    pub focus_address_requested: bool,
    /// Whether keyboard input goes to the page (true) or to egui chrome (false).
    pub webview_focused: bool,
    pub window_focused: bool,
    pub menu_open: bool,
    pub about_open: bool,
    /// Content area in egui points, relative to the window's top-left corner.
    pub content_rect: egui::Rect,
    /// Popup menu rectangle in egui points (set while the menu is drawn).
    pub menu_rect: egui::Rect,
    /// Content area size in physical pixels.
    pub content_size_px: (u32, u32),
    pub newtab_query: String,
    pub focus_start_search: bool,
    pub modifiers: ModifiersState,
    pub pointer_pos: Option<winit::dpi::PhysicalPosition<f64>>,
    pub pointer_in_content: bool,
    pub quit_requested: bool,
    /// Set when egui must drop keyboard focus (e.g. after clicking the page).
    pub surrender_focus: bool,
    pub resize_cursor_active: bool,
    pub textures: Option<ChromeTextures>,
    /// Tab currently being dragged in the tab strip (reordering).
    pub dragging_tab: Option<u64>,
    /// Open tab context menu (tab id + position in egui points).
    pub tab_menu: Option<TabMenuState>,
    /// Recently closed tabs (Ctrl+Shift+T restores the last one).
    pub closed_tabs: Vec<ClosedTab>,
    /// Session file needs to be written.
    pub session_dirty: bool,
    /// Real favicons of the start page quick links.
    pub start_icons: StartIcons,
    /// Page controls: `<select>` dropdown, alert/confirm/prompt, context menu.
    pub controls: crate::controls::Controls,
    /// History and bookmarks (persisted in the profile directory).
    pub store: crate::store::Store,
    /// Find-in-page bar state.
    pub find_open: bool,
    pub find_query: String,
    pub find_counter: String,
    pub find_focus_requested: bool,
    /// Query that was last sent to the page (to detect edits).
    pub find_sent_query: String,
    /// Omnibox suggestions dropdown state.
    pub omni_selected: Option<usize>,
    pub omni_dismissed: bool,
    pub omni_prev_text: String,
    /// User settings: search engine, home page.
    pub settings: crate::settings::Settings,
    /// Last non-zero media volume (restored when un-muting).
    pub volume_before_mute: f32,
    /// Edit buffers of the `waterwolf://settings` page.
    pub settings_home_input: String,
    pub settings_search_input: String,
    /// True while fullscreen was requested by page content.
    pub page_fullscreen: bool,
    /// Search text of the history / bookmarks / downloads (Library) pages.
    pub library_query: String,
    /// Library page the search text belongs to (cleared when switching pages).
    pub library_query_page: String,
    /// Cached rows of the History / Bookmarks pages, rebuilt only when the
    /// page, the search text or the stored data changes.
    pub library_cache: crate::ui::LibraryCache,
    /// Cached omnibox suggestions for the current address bar text.
    pub omni_suggestions: Vec<crate::store::Suggestion>,
    pub omni_suggestions_key: (String, u64),
    /// Running downloads by id (the journal lives in `store.downloads`).
    pub downloads_active: HashMap<u64, crate::download::DownloadHandle>,
    /// URL waiting for the native "Сохранить как" dialog (handled between frames).
    pub pending_save: Option<String>,
    wake: EventLoopProxy<UserEvent>,
}

impl Browser {
    fn new(wake: EventLoopProxy<UserEvent>) -> Self {
        let settings = crate::settings::Settings::load();
        let volume_before_mute = if settings.volume > 0.0 {
            settings.volume
        } else {
            1.0
        };
        Self {
            tabs: Vec::new(),
            active: 0,
            next_id: 1,
            address: String::new(),
            address_editing: false,
            focus_address_requested: false,
            webview_focused: false,
            window_focused: true,
            menu_open: false,
            about_open: false,
            content_rect: egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1280.0, 720.0)),
            menu_rect: egui::Rect::NOTHING,
            content_size_px: (1280, 720),
            newtab_query: String::new(),
            focus_start_search: false,
            modifiers: ModifiersState::empty(),
            pointer_pos: None,
            pointer_in_content: false,
            quit_requested: false,
            surrender_focus: false,
            resize_cursor_active: false,
            textures: None,
            dragging_tab: None,
            tab_menu: None,
            closed_tabs: Vec::new(),
            session_dirty: false,
            start_icons: StartIcons::new(wake.clone()),
            controls: crate::controls::Controls::default(),
            store: crate::store::Store::load(),
            find_open: false,
            find_query: String::new(),
            find_counter: String::new(),
            find_focus_requested: false,
            find_sent_query: String::new(),
            omni_selected: None,
            omni_dismissed: false,
            omni_prev_text: String::new(),
            settings,
            volume_before_mute,
            settings_home_input: String::new(),
            settings_search_input: String::new(),
            page_fullscreen: false,
            library_query: String::new(),
            library_query_page: String::new(),
            library_cache: crate::ui::LibraryCache::default(),
            omni_suggestions: Vec::new(),
            omni_suggestions_key: (String::new(), 0),
            downloads_active: HashMap::new(),
            pending_save: None,
            wake,
        }
    }

    pub fn active_tab(&self) -> Option<&Tab> {
        self.tabs.get(self.active)
    }

    pub fn active_tab_mut(&mut self) -> Option<&mut Tab> {
        self.tabs.get_mut(self.active)
    }

    pub fn tab_index(&self, id: u64) -> Option<usize> {
        self.tabs.iter().position(|tab| tab.id == id)
    }

    pub fn tab_index_by_webview(&self, id: WebViewId) -> Option<usize> {
        self.tabs
            .iter()
            .position(|tab| tab.webview.as_ref().is_some_and(|w| w.id() == id))
    }
}

/// Actions the UI asks the engine/app to perform.
#[derive(Clone, Debug)]
pub enum Action {
    NewTab,
    CloseTab(u64),
    CloseActiveTab,
    ActivateTab(u64),
    ActivateTabIndex(usize),
    NextTab,
    PrevTab,
    MoveTab(u64, usize),
    CloseOtherTabs(u64),
    DuplicateTab(u64),
    UnloadTab(u64),
    RestoreClosedTab,
    Navigate(String),
    Back,
    Forward,
    Reload,
    Stop,
    FocusAddressBar,
    FocusWebview,
    ToggleMenu,
    CloseMenu,
    OpenAbout,
    CloseAbout,
    ZoomIn,
    ZoomOut,
    ZoomReset,
    FindOpen,
    FindClose,
    Find {
        query: String,
        dir: i32,
    },
    ToggleBookmark,
    OpenHistory,
    OpenBookmarks,
    OpenSettings,
    Home,
    SetSearchEngine {
        template: String,
        name: String,
    },
    SetHomepage(String),
    SetVolume(f32),
    SetVerticalTabs(bool),
    ToggleVerticalTabs,
    SetOpenNewInCurrent(bool),
    SetRestoreSession(bool),
    ClearHistory,
    RemoveBookmark(String),
    RemoveHistoryEntry(String),
    OpenDownloads,
    SaveLink(String),
    SaveImage(String),
    CancelDownload(u64),
    RemoveDownload(u64),
    OpenDownload(u64),
    RevealDownload(u64),
    ToggleFullscreen,
    DragWindow,
    MinimizeWindow,
    ToggleMaximize,
    CloseWindow,
    Quit,
}

pub struct AppCore {
    pub window: Window,
    /// Built on demand: the start page is pure chrome and needs no engine, so
    /// startup only pays for Servo when the first page is actually opened.
    servo: RefCell<Option<Servo>>,
    servo_factory: Box<dyn Fn() -> Servo>,
    user_content: RefCell<Option<Rc<UserContentManager>>>,
    pub window_context: Rc<WindowRenderingContext>,
    pub browser: RefCell<Browser>,
    pub scale_factor: Cell<f32>,
    /// Whether the window was maximized before entering fullscreen.
    fullscreen_restore_maximized: Cell<bool>,
    last_window_title: RefCell<String>,
}

impl AppCore {
    pub fn new(
        window: Window,
        window_context: Rc<WindowRenderingContext>,
        servo_factory: Box<dyn Fn() -> Servo>,
        wake: EventLoopProxy<UserEvent>,
    ) -> Rc<Self> {
        let scale_factor = window.scale_factor() as f32;
        Rc::new(Self {
            window,
            servo: RefCell::new(None),
            servo_factory,
            user_content: RefCell::new(None),
            window_context,
            browser: RefCell::new(Browser::new(wake)),
            scale_factor: Cell::new(scale_factor),
            fullscreen_restore_maximized: Cell::new(false),
            last_window_title: RefCell::new(String::new()),
        })
    }

    // ── Engine lifecycle ──────────────────────────────────────────────────

    /// Initialize the Servo engine if it hasn't been built yet.
    pub fn ensure_servo(&self) {
        if self.servo.borrow().is_some() {
            return;
        }
        crate::app::trace_timing("servo: build start");
        let servo = (self.servo_factory)();
        servo.setup_logging();
        let user_content = Rc::new(UserContentManager::new(&servo));
        for script in crate::compat::user_scripts() {
            user_content.add_script(Rc::new(script));
        }
        *self.user_content.borrow_mut() = Some(user_content);
        *self.servo.borrow_mut() = Some(servo);
        crate::app::trace_timing("servo: ready");
        self.spin_servo();
    }

    pub fn spin_servo(&self) {
        if let Some(servo) = self.servo.borrow().as_ref() {
            servo.spin_event_loop();
        }
    }

    // ── Window / title ────────────────────────────────────────────────────

    pub fn update_window_title(&self) {
        let title = {
            let browser = self.browser.borrow();
            match browser.active_tab() {
                Some(tab) if tab.is_start_page() => "Новая вкладка".to_owned(),
                Some(tab) => tab.display_title(),
                None => String::new(),
            }
        };
        let full = if title.is_empty() {
            "Waterwolf".to_owned()
        } else {
            format!("{title} — Waterwolf")
        };
        let mut last = self.last_window_title.borrow_mut();
        if *last != full {
            self.window.set_title(&full);
            *last = full;
        }
    }

    // ── Tabs ──────────────────────────────────────────────────────────────

    pub fn new_tab(self: &Rc<Self>) -> u64 {
        let id = {
            let mut browser = self.browser.borrow_mut();
            let id = browser.next_id;
            browser.next_id += 1;
            browser.tabs.push(Tab::new(id));
            browser.active = browser.tabs.len() - 1;
            browser.webview_focused = false;
            browser.focus_start_search = true;
            browser.focus_address_requested = false;
            browser.address.clear();
            browser.address_editing = false;
            browser.newtab_query.clear();
            browser.menu_open = false;
            browser.tab_menu = None;
            browser.controls.dismiss_all();
            browser.session_dirty = true;
            id
        };
        self.sync_tabs();
        self.update_window_title();
        self.window.request_redraw();
        id
    }

    pub fn activate_tab(self: &Rc<Self>, index: usize) {
        let reload = {
            let mut browser = self.browser.borrow_mut();
            if index >= browser.tabs.len() || browser.active == index {
                return;
            }
            browser.active = index;
            browser.menu_open = false;
            browser.tab_menu = None;
            browser.controls.dismiss_all();
            browser.address_editing = false;
            browser.focus_address_requested = false;
            browser.pointer_in_content = false;
            browser.session_dirty = true;
            let now = Instant::now();
            let tab = &mut browser.tabs[index];
            tab.last_active = now;
            let has_page = tab.url.is_some();
            let has_webview = tab.webview.is_some();
            let reload = if tab.is_unloaded() { tab.url.clone() } else { None };
            browser.address = tab
                .url
                .as_ref()
                .map(display_url)
                .unwrap_or_default();
            if has_page {
                browser.webview_focused = reload.is_none() && has_webview;
                browser.focus_start_search = false;
            } else {
                browser.webview_focused = false;
                browser.focus_start_search = true;
                browser.newtab_query.clear();
            }
            reload
        };
        if let Some(url) = reload {
            self.create_webview_for_tab(index, url);
        }
        self.sync_tabs();
        self.update_window_title();
        self.window.request_redraw();
    }

    pub fn close_tab(self: &Rc<Self>, id: u64) {
        let removed = {
            let mut browser = self.browser.borrow_mut();
            let Some(index) = browser.tab_index(id) else {
                return;
            };
            let tab = browser.tabs.remove(index);
            if tab.url.is_some() {
                browser.closed_tabs.push(ClosedTab {
                    url: tab.url.as_ref().map(|url| url.to_string()).unwrap_or_default(),
                    title: tab.display_title(),
                });
                if browser.closed_tabs.len() > 20 {
                    browser.closed_tabs.remove(0);
                }
            }
            browser.session_dirty = true;
            browser.tab_menu = None;
            browser.controls.dismiss_all();
            if browser.tabs.is_empty() {
                browser.quit_requested = true;
                drop(browser);
                drop(tab);
                return;
            }
            if index < browser.active {
                browser.active -= 1;
            } else if browser.active >= browser.tabs.len() {
                browser.active = browser.tabs.len() - 1;
            }
            let active_index = browser.active;
            let active_tab = &mut browser.tabs[active_index];
            active_tab.last_active = Instant::now();
            let has_page = active_tab.url.is_some();
            let has_webview = active_tab.webview.is_some();
            let reload = if active_tab.is_unloaded() { active_tab.url.clone() } else { None };
            let address = active_tab
                .url
                .as_ref()
                .map(display_url)
                .unwrap_or_default();
            browser.address = address;
            browser.address_editing = false;
            browser.focus_address_requested = false;
            if has_page {
                browser.webview_focused = reload.is_none() && has_webview;
                browser.focus_start_search = false;
            } else {
                browser.webview_focused = false;
                browser.focus_start_search = true;
            }
            (tab, reload, browser.active)
        };
        let (removed, reload, active_index) = removed;
        drop(removed);
        if let Some(url) = reload {
            self.create_webview_for_tab(active_index, url);
        }
        self.sync_tabs();
        self.update_window_title();
        self.window.request_redraw();
    }

    /// Show/hide webviews according to the active tab and propagate focus.
    pub fn sync_tabs(&self) {
        let plan: Vec<(usize, WebView, bool, bool)> = {
            let browser = self.browser.borrow();
            let has_focus = browser.window_focused && browser.webview_focused;
            browser
                .tabs
                .iter()
                .enumerate()
                .filter_map(|(index, tab)| {
                    let webview = tab.webview.clone()?;
                    let active = index == browser.active;
                    Some((index, webview, active, active && has_focus))
                })
                .collect()
        };

        let mut changes: Vec<(usize, bool)> = Vec::new();
        for (index, webview, active, focused) in &plan {
            let shown = {
                let browser = self.browser.borrow();
                browser.tabs.get(*index).is_some_and(|tab| tab.shown)
            };
            if *active && !shown {
                webview.show();
                changes.push((*index, true));
            } else if !active && shown {
                webview.hide();
                changes.push((*index, false));
            }
            webview.set_focused(*focused);
        }

        if !changes.is_empty() {
            let mut browser = self.browser.borrow_mut();
            for (index, shown) in changes {
                if let Some(tab) = browser.tabs.get_mut(index) {
                    tab.shown = shown;
                }
            }
        }

        // When keyboard focus belongs to a page, make sure egui doesn't keep
        // focus on one of its text inputs (omnibox / start page search).
        if plan.iter().any(|(_, _, _, focused)| *focused) {
            self.browser.borrow_mut().surrender_focus = true;
        }
    }

    // ── Tab management ────────────────────────────────────────────────────

    /// Move a tab to a new position in the strip (drag & drop reordering).
    pub fn move_tab(self: &Rc<Self>, id: u64, to: usize) {
        let mut browser = self.browser.borrow_mut();
        let Some(from) = browser.tab_index(id) else {
            return;
        };
        let to = to.min(browser.tabs.len().saturating_sub(1));
        if from == to {
            return;
        }
        let active_id = browser.tabs.get(browser.active).map(|tab| tab.id);
        let tab = browser.tabs.remove(from);
        browser.tabs.insert(to, tab);
        if let Some(active_id) = active_id {
            if let Some(index) = browser.tab_index(active_id) {
                browser.active = index;
            }
        }
        browser.session_dirty = true;
        drop(browser);
        self.window.request_redraw();
    }

    /// Open a copy of the tab right next to it.
    pub fn duplicate_tab(self: &Rc<Self>, id: u64) {
        let (new_index, url) = {
            let mut browser = self.browser.borrow_mut();
            let Some(index) = browser.tab_index(id) else {
                return;
            };
            let url = browser.tabs[index].url.clone();
            let title = browser.tabs[index].title.clone();
            let new_index = index + 1;
            let new_id = browser.next_id;
            browser.next_id += 1;
            let mut tab = Tab::new(new_id);
            tab.title = title;
            browser.tabs.insert(new_index, tab);
            browser.active = new_index;
            browser.menu_open = false;
            browser.tab_menu = None;
            browser.session_dirty = true;
            (new_index, url)
        };
        if let Some(url) = url {
            self.create_webview_for_tab(new_index, url);
        } else {
            self.sync_tabs();
            self.update_window_title();
            self.window.request_redraw();
        }
    }

    /// Reopen the most recently closed tab (Ctrl+Shift+T).
    pub fn restore_closed_tab(self: &Rc<Self>) {
        let closed = {
            let mut browser = self.browser.borrow_mut();
            browser.closed_tabs.pop()
        };
        let Some(closed) = closed else {
            return;
        };
        self.new_tab();
        let index = self.browser.borrow().active;
        if let Ok(url) = Url::parse(&closed.url) {
            if let Some(tab) = self.browser.borrow_mut().tabs.get_mut(index) {
                tab.title = closed.title;
            }
            self.navigate_index(index, url);
        }
    }

    // ── Session ───────────────────────────────────────────────────────────

    fn session_path() -> std::path::PathBuf {
        crate::app::profile_dir().join("session.json")
    }

    /// Write the open tabs (URL + title) and the active tab to the profile.
    pub fn save_session(&self) {
        let browser = self.browser.borrow();
        let mut tabs: Vec<SessionTab> = Vec::new();
        let mut active = 0usize;
        for (index, tab) in browser.tabs.iter().enumerate() {
            if index == browser.active {
                active = tabs.len();
            }
            if let Some(url) = &tab.url {
                tabs.push(SessionTab {
                    url: url.to_string(),
                    title: tab.title.clone(),
                });
            }
        }
        let session = SessionFile { tabs, active };
        if let Ok(json) = serde_json::to_string(&session) {
            let path = Self::session_path();
            let tmp = path.with_extension("json.tmp");
            if std::fs::write(&tmp, json).is_ok() {
                let _ = std::fs::rename(&tmp, &path);
            }
        }
    }

    /// Restore the previous session: every saved tab is recreated unloaded
    /// (URL, title, favicon from cache when activated) and only the active tab
    /// is loaded right away.
    pub fn restore_session(self: &Rc<Self>) {
        let path = Self::session_path();
        let Ok(raw) = std::fs::read_to_string(&path) else {
            return;
        };
        let Ok(session) = serde_json::from_str::<SessionFile>(&raw) else {
            return;
        };
        let saved: Vec<(Url, String)> = session
            .tabs
            .iter()
            .filter_map(|tab| Url::parse(&tab.url).ok().map(|url| (url, tab.title.clone())))
            .collect();
        if saved.is_empty() {
            return;
        }
        let active_index = {
            let mut browser = self.browser.borrow_mut();
            browser.tabs.clear();
            for (url, title) in saved {
                let id = browser.next_id;
                browser.next_id += 1;
                let mut tab = Tab::new(id);
                if url.scheme() == "waterwolf" {
                    tab.title = Self::internal_page_title(&url).to_owned();
                    tab.unloaded = false;
                } else {
                    tab.title = title;
                    tab.unloaded = true;
                }
                tab.url = Some(url);
                tab.load_status = LoadStatus::Complete;
                browser.tabs.push(tab);
            }
            let active = session.active.min(browser.tabs.len() - 1);
            browser.active = active;
            browser.webview_focused = !browser.tabs[active].is_internal();
            browser.focus_start_search = false;
            browser.address = browser.tabs[active]
                .url
                .as_ref()
                .map(display_url)
                .unwrap_or_default();
            active
        };
        let url = self.browser.borrow().tabs[active_index].url.clone();
        if let Some(url) = url {
            self.create_webview_for_tab(active_index, url);
        }
        self.sync_tabs();
        self.update_window_title();
        self.window.request_redraw();
    }

    /// Working set of this process in bytes (0 when unavailable).
    fn process_working_set_bytes() -> u64 {
    #[cfg(target_os = "windows")]
    {
        #[repr(C)]
        struct ProcessMemoryCounters {
            cb: u32,
            page_fault_count: u32,
            peak_working_set_size: usize,
            working_set_size: usize,
            quota_peak_paged_pool_usage: usize,
            quota_paged_pool_usage: usize,
            quota_peak_non_paged_pool_usage: usize,
            quota_non_paged_pool_usage: usize,
            pagefile_usage: usize,
            peak_pagefile_usage: usize,
        }
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn GetCurrentProcess() -> *mut std::ffi::c_void;
            fn K32GetProcessMemoryInfo(
                process: *mut std::ffi::c_void,
                counters: *mut ProcessMemoryCounters,
                size: u32,
            ) -> i32;
        }
        let mut counters = ProcessMemoryCounters {
            cb: std::mem::size_of::<ProcessMemoryCounters>() as u32,
            page_fault_count: 0,
            peak_working_set_size: 0,
            working_set_size: 0,
            quota_peak_paged_pool_usage: 0,
            quota_paged_pool_usage: 0,
            quota_peak_non_paged_pool_usage: 0,
            quota_non_paged_pool_usage: 0,
            pagefile_usage: 0,
            peak_pagefile_usage: 0,
        };
        let ok = unsafe {
            K32GetProcessMemoryInfo(
                GetCurrentProcess(),
                &mut counters,
                std::mem::size_of::<ProcessMemoryCounters>() as u32,
            )
        };
        if ok != 0 {
            counters.working_set_size as u64
        } else {
            0
        }
    }
    #[cfg(not(target_os = "windows"))]
    {
        0
    }
}

    // ── Memory management ─────────────────────────────────────────────────

    /// Drop the WebView of a background tab, keeping its URL, title and favicon.
    /// The tab reloads (from the disk cache when possible) once activated.
    fn unload_tab(self: &Rc<Self>, index: usize) {
        let dropped = {
            let mut browser = self.browser.borrow_mut();
            if browser.active == index {
                return;
            }
            let Some(tab) = browser.tabs.get_mut(index) else {
                return;
            };
            if tab.webview.is_none() {
                return;
            }
            tab.unloaded = true;
            tab.shown = false;
            tab.load_status = LoadStatus::Complete;
            tab.status_text = None;
            tab.animating = false;
            tab.can_go_back = false;
            tab.can_go_forward = false;
            (tab.webview.take(), tab.offscreen.take())
        };
        crate::app::trace_timing("tab unloaded");
        drop(dropped);
        self.window.request_redraw();
    }

    /// Unload the oldest background tabs when the process working set is
    /// over the memory budget. Tabs are never dropped just for being in the
    /// background, so switching back to a tab keeps its page as it was.
    pub fn auto_unload_tabs(self: &Rc<Self>) -> bool {
        let budget_mb: u64 = std::env::var("WATERWOLF_MEMORY_BUDGET_MB")
            .ok()
            .and_then(|value| value.parse().ok())
            .unwrap_or(DEFAULT_MEMORY_BUDGET_MB);
        if budget_mb == 0 {
            return false;
        }
        let budget = budget_mb.saturating_mul(1024 * 1024);
        let working_set = Self::process_working_set_bytes();
        if working_set <= budget {
            return false;
        }
        let to_unload: Vec<usize> = {
            let browser = self.browser.borrow();
            let mut candidates: Vec<(usize, Instant)> = browser
                .tabs
                .iter()
                .enumerate()
                .filter(|(index, tab)| *index != browser.active && tab.webview.is_some())
                .map(|(index, tab)| (index, tab.last_active))
                .collect();
            candidates.sort_by_key(|(_, last_active)| *last_active);
            let loaded = browser
                .tabs
                .iter()
                .filter(|tab| tab.webview.is_some())
                .count();
            if loaded <= 1 {
                return false;
            }
            let per_tab = working_set / loaded as u64;
            let mut projected = working_set;
            let mut remaining = loaded;
            let mut to_unload = Vec::new();
            for (index, _) in candidates {
                if remaining <= 1 || projected <= budget {
                    break;
                }
                to_unload.push(index);
                remaining -= 1;
                projected = projected.saturating_sub(per_tab);
            }
            to_unload
        };
        let unloaded_any = !to_unload.is_empty();
        for index in to_unload {
            self.unload_tab(index);
        }
        unloaded_any
    }

    /// Ask Windows to page out unused pages of this process (they go to the
    /// standby list / pagefile on the SSD and fault back in when needed).
    pub fn trim_memory(&self) {
        #[cfg(target_os = "windows")]
        {
            #[link(name = "kernel32")]
            unsafe extern "system" {
                fn GetCurrentProcess() -> *mut std::ffi::c_void;
                fn SetProcessWorkingSetSize(
                    process: *mut std::ffi::c_void,
                    minimum_working_set_size: usize,
                    maximum_working_set_size: usize,
                ) -> i32;
            }
            // Passing -1 for both sizes empties the working set.
            unsafe {
                SetProcessWorkingSetSize(GetCurrentProcess(), usize::MAX, usize::MAX);
            }
            crate::app::trace_timing("working set trimmed");
        }
    }

    // ── WebView lifecycle ─────────────────────────────────────────────────

    fn new_offscreen(self: &Rc<Self>) -> Rc<OffscreenRenderingContext> {
        let (width, height) = self.browser.borrow().content_size_px;
        Rc::new(
            self.window_context
                .offscreen_context(PhysicalSize::new(width.max(1), height.max(1))),
        )
    }

    fn build_webview(
        self: &Rc<Self>,
        offscreen: Rc<OffscreenRenderingContext>,
        url: Option<Url>,
    ) -> WebView {
        self.ensure_servo();
        let servo = self.servo.borrow();
        let servo = servo.as_ref().expect("servo is initialized above");
        let mut builder = WebViewBuilder::new(servo, offscreen)
            .hidpi_scale_factor(Scale::new(self.scale_factor.get()))
            .delegate(Rc::new(TabDelegate {
                core: Rc::downgrade(self),
            }));
        if let Some(user_content) = self.user_content.borrow().clone() {
            builder = builder.user_content_manager(user_content);
        }
        if let Some(url) = url {
            builder = builder.url(url);
        }
        builder.build()
    }

    pub fn create_webview_for_tab(self: &Rc<Self>, index: usize, url: Url) {
        if url.scheme() == "waterwolf" {
            self.open_internal_page(index, url);
            return;
        }
        let saved_zoom = self
            .browser
            .borrow()
            .tabs
            .get(index)
            .map(|tab| tab.zoom)
            .unwrap_or(1.0);
        let offscreen = self.new_offscreen();
        let webview = self.build_webview(offscreen.clone(), Some(url.clone()));
        self.attach_webview(index, webview.clone(), offscreen, Some(url));
        if (saved_zoom - 1.0).abs() > f32::EPSILON {
            webview.set_page_zoom(saved_zoom);
            if let Some(tab) = self.browser.borrow_mut().tabs.get_mut(index) {
                tab.zoom = saved_zoom;
            }
        }
    }

    pub fn attach_webview(
        self: &Rc<Self>,
        index: usize,
        webview: WebView,
        offscreen: Rc<OffscreenRenderingContext>,
        url: Option<Url>,
    ) {
        {
            let mut browser = self.browser.borrow_mut();
            if let Some(tab) = browser.tabs.get_mut(index) {
                tab.webview = Some(webview);
                tab.offscreen = Some(offscreen);
                tab.url = url.clone();
                tab.title.clear();
                tab.load_status = LoadStatus::Started;
                tab.can_go_back = false;
                tab.can_go_forward = false;
                tab.favicon = None;
                tab.favicon_dirty = false;
                tab.status_text = None;
                tab.shown = false;
                tab.zoom = 1.0;
                tab.unloaded = false;
                tab.last_active = Instant::now();
                browser.session_dirty = true;
            }
            if browser.active == index {
                browser.webview_focused = true;
                browser.focus_start_search = false;
                browser.newtab_query.clear();
                browser.address = url.as_ref().map(display_url).unwrap_or_default();
                browser.address_editing = false;
                browser.focus_address_requested = false;
            }
        }
        self.sync_tabs();
        self.update_window_title();
        self.window.request_redraw();
    }

    // ── Navigation ────────────────────────────────────────────────────────

    pub fn navigate_active(self: &Rc<Self>, input: &str) {
        let settings = self.browser.borrow().settings.clone();
        let Some(url) = normalize_url(input, &settings) else {
            return;
        };
        let index = self.browser.borrow().active;
        self.navigate_index(index, url);
    }

    pub fn navigate_index(self: &Rc<Self>, index: usize, url: Url) {
        if url.scheme() == "waterwolf" {
            self.open_internal_page(index, url);
            return;
        }
        let existing = {
            let browser = self.browser.borrow();
            browser.tabs.get(index).and_then(|tab| tab.webview.clone())
        };
        if let Some(webview) = existing {
            webview.load(url.clone());
            {
                let mut browser = self.browser.borrow_mut();
                if browser.active == index {
                    browser.address = display_url(&url);
                    browser.address_editing = false;
                    browser.webview_focused = true;
                    browser.focus_start_search = false;
                    browser.newtab_query.clear();
                }
                browser.menu_open = false;
            }
            self.sync_tabs();
            self.update_window_title();
            self.window.request_redraw();
        } else {
            self.create_webview_for_tab(index, url);
        }
    }

    fn internal_page_title(url: &Url) -> &'static str {
        match url.host_str() {
            Some("history") => "История",
            Some("bookmarks") => "Закладки",
            Some("settings") => "Настройки",
            Some("downloads") => "Загрузки",
            _ => "Waterwolf",
        }
    }

    /// Turn a tab into a built-in page (`waterwolf://history`,
    /// `waterwolf://bookmarks`): drop its WebView, the shell draws the content.
    fn open_internal_page(self: &Rc<Self>, index: usize, url: Url) {
        let mut browser = self.browser.borrow_mut();
        if let Some(tab) = browser.tabs.get_mut(index) {
            tab.webview = None;
            tab.offscreen = None;
            tab.unloaded = false;
            tab.shown = false;
            tab.url = Some(url.clone());
            tab.title = Self::internal_page_title(&url).to_owned();
            tab.load_status = LoadStatus::Complete;
            tab.can_go_back = false;
            tab.can_go_forward = false;
            tab.favicon = None;
            tab.favicon_dirty = false;
            tab.status_text = None;
            tab.animating = false;
        }
        if browser.active == index {
            browser.address = display_url(&url);
            browser.address_editing = false;
            browser.focus_address_requested = false;
            browser.webview_focused = false;
            browser.focus_start_search = false;
            browser.newtab_query.clear();
            browser.find_open = false;
            browser.find_query.clear();
            browser.find_counter.clear();
            browser.find_sent_query.clear();
            if url.host_str() == Some("settings") {
                browser.settings_home_input = browser.settings.homepage.clone();
                let template = browser.settings.search_template.clone();
                browser.settings_search_input =
                    if crate::settings::SEARCH_ENGINES
                        .iter()
                        .any(|engine| engine.template == template)
                    {
                        String::new()
                    } else {
                        template
                    };
            }
        }
        browser.menu_open = false;
        browser.session_dirty = true;
        drop(browser);
        self.sync_tabs();
        self.update_window_title();
        self.window.request_redraw();
    }

    fn open_internal(self: &Rc<Self>, page: &str) {
        let Ok(url) = Url::parse(&format!("waterwolf://{page}")) else {
            return;
        };
        let index = self.browser.borrow().active;
        self.navigate_index(index, url);
    }

    /// Home button: open the configured home page, or the built-in start page
    /// in the current tab.
    fn go_home(self: &Rc<Self>) {
        let homepage = self.browser.borrow().settings.homepage.clone();
        if !homepage.trim().is_empty() {
            self.navigate_active(homepage.trim());
            return;
        }
        let mut browser = self.browser.borrow_mut();
        let index = browser.active;
        let is_start = browser
            .tabs
            .get(index)
            .is_some_and(|tab| tab.is_start_page());
        if !is_start {
            if let Some(tab) = browser.tabs.get_mut(index) {
                tab.webview = None;
                tab.offscreen = None;
                tab.unloaded = false;
                tab.shown = false;
                tab.url = None;
                tab.title.clear();
                tab.load_status = LoadStatus::Complete;
                tab.can_go_back = false;
                tab.can_go_forward = false;
                tab.favicon = None;
                tab.favicon_dirty = false;
                tab.status_text = None;
                tab.animating = false;
                tab.zoom = 1.0;
            }
        }
        browser.address.clear();
        browser.address_editing = false;
        browser.focus_address_requested = false;
        browser.webview_focused = false;
        browser.focus_start_search = true;
        browser.newtab_query.clear();
        browser.find_open = false;
        browser.find_query.clear();
        browser.find_counter.clear();
        browser.find_sent_query.clear();
        browser.menu_open = false;
        browser.controls.dismiss_all();
        browser.session_dirty = true;
        drop(browser);
        self.sync_tabs();
        self.update_window_title();
        self.window.request_redraw();
    }

    /// "Сохранить ссылку как…" / "Сохранить изображение как…": ask for the
    /// destination with the native Save dialog and start a background download.
    pub fn start_download(self: &Rc<Self>, url: &str) {
        let Some(url) = url::Url::parse(url).ok() else {
            return;
        };
        if url.scheme() != "http" && url.scheme() != "https" {
            return;
        }
        let url_text = url.as_str().to_owned();
        let suggested = crate::download::suggested_filename(&url_text);
        let Some(path) = crate::filedialog::pick_save_path(&self.window, &suggested) else {
            return;
        };
        let path_text = path.to_string_lossy().into_owned();
        let filename = path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| suggested.clone());
        let wake = self.browser.borrow().wake.clone();
        let handle = crate::download::spawn_download(&url_text, path, wake);
        {
            let mut browser = self.browser.borrow_mut();
            let id = browser
                .store
                .add_download(&url_text, &filename, &path_text, crate::timeutil::now_unix());
            browser.downloads_active.insert(id, handle);
        }
        self.window.request_redraw();
    }

    /// Pull progress of running downloads into the journal and persist it
    /// once a transfer finishes.
    pub fn sync_downloads(&self) {
        let mut browser = self.browser.borrow_mut();
        if browser.downloads_active.is_empty() {
            return;
        }
        let mut finished = Vec::new();
        let mut dirty = false;
        let now = crate::timeutil::now_unix();
        let progress: Vec<(u64, u64, u64, crate::download::DownloadState)> = browser
            .downloads_active
            .iter()
            .map(|(&id, handle)| {
                (
                    id,
                    handle.received.load(std::sync::atomic::Ordering::Relaxed),
                    handle.total.load(std::sync::atomic::Ordering::Relaxed),
                    handle.state(),
                )
            })
            .collect();
        for (id, received, total, state) in progress {
            if let Some(entry) = browser.store.download_mut(id) {
                if entry.received != received {
                    entry.received = received;
                    dirty = true;
                }
                if entry.total != total && total > 0 {
                    entry.total = total;
                    dirty = true;
                }
                match &state {
                    crate::download::DownloadState::Active => {},
                    crate::download::DownloadState::Done => {
                        entry.state = "done".to_owned();
                        entry.finished = now;
                        if entry.total == 0 {
                            entry.total = entry.received;
                        }
                        finished.push(id);
                        dirty = true;
                    },
                    crate::download::DownloadState::Failed(message) => {
                        entry.state = "failed".to_owned();
                        entry.error = message.clone();
                        entry.finished = now;
                        finished.push(id);
                        dirty = true;
                    },
                    crate::download::DownloadState::Cancelled => {
                        entry.state = "cancelled".to_owned();
                        entry.finished = now;
                        finished.push(id);
                        dirty = true;
                    },
                }
            } else {
                finished.push(id);
            }
        }
        for id in finished {
            browser.downloads_active.remove(&id);
        }
        if dirty {
            browser.store.mark_downloads_dirty();
        }
    }

    /// Enter borderless fullscreen covering the whole monitor (F11 or a page
    /// request). A maximized window keeps its work-area size when switched to
    /// fullscreen, so it is restored first and maximized again on exit.
    pub fn enter_fullscreen(&self) {
        if self.window.fullscreen().is_some() {
            return;
        }
        if self.window.is_maximized() {
            self.fullscreen_restore_maximized.set(true);
            self.window.set_maximized(false);
        } else {
            self.fullscreen_restore_maximized.set(false);
        }
        self.window
            .set_fullscreen(Some(winit::window::Fullscreen::Borderless(None)));
        self.window
            .set_window_level(winit::window::WindowLevel::AlwaysOnTop);
    }

    pub fn exit_fullscreen(&self) {
        if self.window.fullscreen().is_none() {
            return;
        }
        self.window.set_fullscreen(None);
        self.window
            .set_window_level(winit::window::WindowLevel::Normal);
        if self.fullscreen_restore_maximized.replace(false) {
            self.window.set_maximized(true);
        }
    }

    /// Fullscreen requested (or left) by page content, e.g. a video player.
    pub fn on_page_fullscreen(self: &Rc<Self>, is_fullscreen: bool) {
        if is_fullscreen {
            self.browser.borrow_mut().page_fullscreen = true;
            self.enter_fullscreen();
        } else {
            let was = std::mem::replace(&mut self.browser.borrow_mut().page_fullscreen, false);
            if was {
                self.exit_fullscreen();
            }
        }
        self.window.request_redraw();
    }

    // ── Find in page ──────────────────────────────────────────────────────

    fn open_find(self: &Rc<Self>) {
        let has_page = self
            .browser
            .borrow()
            .active_tab()
            .is_some_and(|tab| tab.webview.is_some());
        if !has_page {
            return;
        }
        {
            let mut browser = self.browser.borrow_mut();
            browser.find_open = true;
            browser.find_focus_requested = true;
            browser.webview_focused = false;
            browser.address_editing = false;
            browser.menu_open = false;
        }
        self.sync_tabs();
        self.window.request_redraw();
    }

    fn close_find(self: &Rc<Self>) {
        let was_open = self.browser.borrow().find_open;
        if !was_open {
            return;
        }
        {
            let mut browser = self.browser.borrow_mut();
            browser.find_open = false;
            browser.find_query.clear();
            browser.find_counter.clear();
            browser.find_sent_query.clear();
            browser.webview_focused = true;
            browser.surrender_focus = true;
        }
        if let Some(webview) = self.active_webview() {
            webview.evaluate_javascript("window.__wwClearFind && window.__wwClearFind()", |_| {});
        }
        self.sync_tabs();
        self.window.request_redraw();
    }

    fn run_find(self: &Rc<Self>, query: &str, dir: i32) {
        {
            let mut browser = self.browser.borrow_mut();
            if !browser.find_open {
                return;
            }
            browser.find_sent_query = query.to_owned();
        }
        let Some(webview) = self.active_webview() else {
            return;
        };
        let Ok(quoted) = serde_json::to_string(query) else {
            return;
        };
        let script = format!(
            "window.__wwFind ? window.__wwFind({quoted}, {dir}) : '0/0'"
        );
        let core = Rc::downgrade(self);
        webview.evaluate_javascript(script, move |result| {
            let counter = match result {
                Ok(servo::JSValue::String(text)) => text,
                _ => "0/0".to_owned(),
            };
            if let Some(core) = core.upgrade() {
                let mut browser = core.browser.borrow_mut();
                if browser.find_open {
                    browser.find_counter = counter;
                }
                drop(browser);
                core.window.request_redraw();
            }
        });
    }

    // ── Bookmarks ─────────────────────────────────────────────────────────

    fn toggle_bookmark(self: &Rc<Self>) {
        let (url, title) = {
            let browser = self.browser.borrow();
            let Some(tab) = browser.active_tab() else {
                return;
            };
            let Some(url) = tab.url.as_ref() else {
                return;
            };
            if !(url.scheme() == "http" || url.scheme() == "https") {
                return;
            }
            (url.to_string(), tab.display_title())
        };
        self.browser.borrow_mut().store.toggle_bookmark(&url, &title);
        self.window.request_redraw();
    }

    pub fn go_back(self: &Rc<Self>) {
        let webview = self.active_webview();
        if let Some(webview) = webview {
            if webview.can_go_back() {
                webview.go_back(1);
                self.focus_webview_after_navigation();
            }
        }
    }

    pub fn go_forward(self: &Rc<Self>) {
        let webview = self.active_webview();
        if let Some(webview) = webview {
            if webview.can_go_forward() {
                webview.go_forward(1);
                self.focus_webview_after_navigation();
            }
        }
    }

    pub fn reload(self: &Rc<Self>) {
        if let Some(webview) = self.active_webview() {
            webview.reload();
            self.focus_webview_after_navigation();
        }
    }

    pub fn stop(self: &Rc<Self>) {
        if let Some(webview) = self.active_webview() {
            webview.stop();
        }
    }

    fn focus_webview_after_navigation(self: &Rc<Self>) {
        {
            let mut browser = self.browser.borrow_mut();
            browser.address_editing = false;
            browser.webview_focused = true;
        }
        self.sync_tabs();
    }

    pub fn active_webview(&self) -> Option<WebView> {
        self.browser
            .borrow()
            .active_tab()
            .and_then(|tab| tab.webview.clone())
    }

    pub fn zoom(self: &Rc<Self>, factor: Option<f32>) {
        let webview = self.active_webview();
        let Some(webview) = webview else {
            return;
        };
        let new_zoom = match factor {
            Some(factor) => (webview.page_zoom() * factor).clamp(ZOOM_MIN, ZOOM_MAX),
            None => 1.0,
        };
        webview.set_page_zoom(new_zoom);
        {
            let mut browser = self.browser.borrow_mut();
            if let Some(tab) = browser.active_tab_mut() {
                tab.zoom = new_zoom;
            }
        }
        self.window.request_redraw();
    }

    // ── Painting ──────────────────────────────────────────────────────────

    /// Resize the active webview to the content area (if needed) and return the
    /// callback that blits its offscreen framebuffer into the window.
    pub fn prepare_frame(&self) -> Option<BlitCallback> {
        let (webview, offscreen, size) = {
            let browser = self.browser.borrow();
            let tab = browser.tabs.get(browser.active)?;
            let webview = tab.webview.clone()?;
            let offscreen = tab.offscreen.clone()?;
            (webview, offscreen, browser.content_size_px)
        };
        let (width, height) = (size.0.max(1), size.1.max(1));
        let current = webview.size();
        if current.width.round().max(1.0) as u32 != width
            || current.height.round().max(1.0) as u32 != height
        {
            webview.resize(PhysicalSize::new(width, height));
        }
        offscreen.render_to_parent_callback()
    }

    /// Render the active tab's page into its offscreen framebuffer.
    pub fn paint_active_webview(&self) {
        let webview = self.active_webview();
        if let Some(webview) = webview {
            let _ = self.window_context.make_current();
            webview.paint();
        }
    }

    /// Push browser-wide page preferences (volume, open-links-in-current-tab)
    /// into one page's user-script state.
    fn apply_page_prefs_to(&self, webview: &WebView) {
        let (volume, open_new) = {
            let browser = self.browser.borrow();
            (browser.settings.volume, browser.settings.open_new_in_current)
        };
        let script = format!(
            "window.__wwOpenNewInCurrent = {open_new}; \
             if (window.__wwSetVolume) window.__wwSetVolume({volume:.3});"
        );
        webview.evaluate_javascript(script, |_| {});
    }

    /// Push browser-wide page preferences into every loaded tab.
    fn apply_page_prefs_all(&self) {
        let (volume, open_new, webviews) = {
            let browser = self.browser.borrow();
            (
                browser.settings.volume,
                browser.settings.open_new_in_current,
                browser
                    .tabs
                    .iter()
                    .filter_map(|tab| tab.webview.clone())
                    .collect::<Vec<_>>(),
            )
        };
        let script = format!(
            "window.__wwOpenNewInCurrent = {open_new}; \
             if (window.__wwSetVolume) window.__wwSetVolume({volume:.3});"
        );
        for webview in webviews {
            webview.evaluate_javascript(script.clone(), |_| {});
        }
    }

    // ── Actions ───────────────────────────────────────────────────────────

    pub fn perform(self: &Rc<Self>, action: Action) {
        match action {
            Action::NewTab => {
                self.new_tab();
            },
            Action::CloseTab(id) => self.close_tab(id),
            Action::CloseActiveTab => {
                let id = self.browser.borrow().active_tab().map(|tab| tab.id);
                if let Some(id) = id {
                    self.close_tab(id);
                }
            },
            Action::ActivateTab(id) => {
                let index = self.browser.borrow().tab_index(id);
                if let Some(index) = index {
                    self.activate_tab(index);
                }
            },
            Action::ActivateTabIndex(index) => {
                let index = if index == usize::MAX {
                    self.browser
                        .borrow()
                        .tabs
                        .len()
                        .saturating_sub(1)
                } else {
                    index
                };
                self.activate_tab(index);
            },
            Action::NextTab => {
                let (active, len) = {
                    let browser = self.browser.borrow();
                    (browser.active, browser.tabs.len())
                };
                if len > 1 {
                    self.activate_tab((active + 1) % len);
                }
            },
            Action::PrevTab => {
                let (active, len) = {
                    let browser = self.browser.borrow();
                    (browser.active, browser.tabs.len())
                };
                if len > 1 {
                    self.activate_tab((active + len - 1) % len);
                }
            },
            Action::MoveTab(id, to) => self.move_tab(id, to),
            Action::CloseOtherTabs(id) => {
                let others: Vec<u64> = self
                    .browser
                    .borrow()
                    .tabs
                    .iter()
                    .filter(|tab| tab.id != id)
                    .map(|tab| tab.id)
                    .collect();
                for other in others {
                    self.close_tab(other);
                }
            },
            Action::DuplicateTab(id) => self.duplicate_tab(id),
            Action::UnloadTab(id) => {
                let index = self.browser.borrow().tab_index(id);
                if let Some(index) = index {
                    self.unload_tab(index);
                    self.trim_memory();
                }
            },
            Action::RestoreClosedTab => self.restore_closed_tab(),
            Action::Navigate(input) => self.navigate_active(&input),
            Action::Back => self.go_back(),
            Action::Forward => self.go_forward(),
            Action::Reload => self.reload(),
            Action::Stop => self.stop(),
            Action::FocusAddressBar => {
                {
                    let mut browser = self.browser.borrow_mut();
                    browser.focus_address_requested = true;
                    browser.webview_focused = false;
                    browser.menu_open = false;
                }
                self.sync_tabs();
                self.window.request_redraw();
            },
            Action::FocusWebview => {
                {
                    let mut browser = self.browser.borrow_mut();
                    browser.webview_focused = true;
                    browser.address_editing = false;
                    browser.focus_address_requested = false;
                }
                self.sync_tabs();
                self.window.request_redraw();
            },
            Action::ToggleMenu => {
                let mut browser = self.browser.borrow_mut();
                browser.menu_open = !browser.menu_open;
                browser.tab_menu = None;
                drop(browser);
                self.window.request_redraw();
            },
            Action::CloseMenu => {
                let mut browser = self.browser.borrow_mut();
                browser.menu_open = false;
                browser.tab_menu = None;
                drop(browser);
                self.window.request_redraw();
            },
            Action::OpenAbout => {
                {
                    let mut browser = self.browser.borrow_mut();
                    browser.menu_open = false;
                    browser.about_open = true;
                }
                self.window.request_redraw();
            },
            Action::CloseAbout => {
                self.browser.borrow_mut().about_open = false;
                self.window.request_redraw();
            },
            Action::ZoomIn => self.zoom(Some(ZOOM_STEP)),
            Action::ZoomOut => self.zoom(Some(1.0 / ZOOM_STEP)),
            Action::ZoomReset => self.zoom(None),
            Action::FindOpen => self.open_find(),
            Action::FindClose => self.close_find(),
            Action::Find { query, dir } => self.run_find(&query, dir),
            Action::ToggleBookmark => self.toggle_bookmark(),
            Action::OpenHistory => self.open_internal("history"),
            Action::OpenBookmarks => self.open_internal("bookmarks"),
            Action::OpenSettings => self.open_internal("settings"),
            Action::Home => self.go_home(),
            Action::SetSearchEngine { template, name } => {
                self.browser
                    .borrow_mut()
                    .settings
                    .set_search(&template, &name);
                self.window.request_redraw();
            },
            Action::SetHomepage(homepage) => {
                self.browser.borrow_mut().settings.set_homepage(&homepage);
                self.window.request_redraw();
            },
            Action::SetVolume(volume) => {
                let volume = if volume.is_finite() {
                    volume.clamp(0.0, 1.0)
                } else {
                    1.0
                };
                {
                    let mut browser = self.browser.borrow_mut();
                    browser.settings.set_volume(volume);
                    if volume > 0.0 {
                        browser.volume_before_mute = volume;
                    }
                }
                self.apply_page_prefs_all();
                self.window.request_redraw();
            },
            Action::SetVerticalTabs(enabled) => {
                self.browser
                    .borrow_mut()
                    .settings
                    .set_vertical_tabs(enabled);
                self.window.request_redraw();
            },
            Action::ToggleVerticalTabs => {
                let enabled = !self.browser.borrow().settings.vertical_tabs;
                self.browser
                    .borrow_mut()
                    .settings
                    .set_vertical_tabs(enabled);
                self.window.request_redraw();
            },
            Action::SetOpenNewInCurrent(enabled) => {
                self.browser
                    .borrow_mut()
                    .settings
                    .set_open_new_in_current(enabled);
                self.apply_page_prefs_all();
                self.window.request_redraw();
            },
            Action::SetRestoreSession(enabled) => {
                self.browser
                    .borrow_mut()
                    .settings
                    .set_restore_session(enabled);
                self.window.request_redraw();
            },
            Action::ClearHistory => {
                self.browser.borrow_mut().store.clear_history();
                self.window.request_redraw();
            },
            Action::RemoveBookmark(url) => {
                self.browser.borrow_mut().store.remove_bookmark(&url);
                self.window.request_redraw();
            },
            Action::RemoveHistoryEntry(url) => {
                self.browser.borrow_mut().store.remove_history_entry(&url);
                self.window.request_redraw();
            },
            Action::OpenDownloads => self.open_internal("downloads"),
            Action::SaveLink(url) | Action::SaveImage(url) => {
                self.browser.borrow_mut().pending_save = Some(url);
                self.window.request_redraw();
            },
            Action::CancelDownload(id) => {
                if let Some(handle) = self.browser.borrow().downloads_active.get(&id) {
                    handle.cancel();
                }
            },
            Action::RemoveDownload(id) => {
                let handle = self.browser.borrow_mut().downloads_active.remove(&id);
                if let Some(handle) = handle {
                    handle.cancel();
                }
                self.browser.borrow_mut().store.remove_download(id);
                self.window.request_redraw();
            },
            Action::OpenDownload(id) => {
                let path = self
                    .browser
                    .borrow()
                    .store
                    .downloads
                    .iter()
                    .find(|entry| entry.id == id)
                    .map(|entry| entry.path.clone())
                    .unwrap_or_default();
                if !path.is_empty() {
                    crate::filedialog::open_path(&path);
                }
            },
            Action::RevealDownload(id) => {
                let path = self
                    .browser
                    .borrow()
                    .store
                    .downloads
                    .iter()
                    .find(|entry| entry.id == id)
                    .map(|entry| entry.path.clone())
                    .unwrap_or_default();
                if !path.is_empty() {
                    crate::filedialog::reveal_path(&path);
                }
            },
            Action::ToggleFullscreen
            | Action::DragWindow
            | Action::MinimizeWindow
            | Action::ToggleMaximize
            | Action::CloseWindow
            | Action::Quit => {},
        }
    }

    // ── Delegate callbacks ────────────────────────────────────────────────

    fn on_url_changed(&self, webview_id: WebViewId, url: Url) {
        let mut browser = self.browser.borrow_mut();
        let active_id = browser.active_tab().map(|tab| tab.id);
        let mut changed_tab = None;
        for tab in browser.tabs.iter_mut() {
            if tab.webview.as_ref().is_some_and(|w| w.id() == webview_id) {
                tab.url = Some(url.clone());
                changed_tab = Some(tab.id);
            }
        }
        if changed_tab.is_some() {
            browser.session_dirty = true;
        }
        if changed_tab.is_some() && changed_tab == active_id && !browser.address_editing {
            browser.address = display_url(&url);
        }
        drop(browser);
        self.update_window_title();
        self.window.request_redraw();
    }

    fn on_title_changed(&self, webview_id: WebViewId, title: Option<String>) {
        {
            let mut browser = self.browser.borrow_mut();
            if let Some(index) = browser.tab_index_by_webview(webview_id) {
                let title = title.unwrap_or_default();
                browser.tabs[index].title = title.clone();
                browser.session_dirty = true;
                if let Some(url) = browser.tabs[index].url.as_ref().map(|url| url.to_string()) {
                    browser.store.update_title(&url, &title);
                }
            }
        }
        self.update_window_title();
        self.window.request_redraw();
    }

    fn on_load_status_changed(&self, webview_id: WebViewId, status: LoadStatus) {
        let mut browser = self.browser.borrow_mut();
        if let Some(index) = browser.tab_index_by_webview(webview_id) {
            browser.tabs[index].load_status = status;
            if browser.active == index && matches!(status, LoadStatus::Started) && browser.find_open {
                browser.find_open = false;
                browser.find_query.clear();
                browser.find_counter.clear();
                browser.find_sent_query.clear();
                browser.webview_focused = true;
            }
            if matches!(status, LoadStatus::Complete) {
                let tab = &browser.tabs[index];
                if let Some(url) = tab.url.as_ref() {
                    let url = url.to_string();
                    let title = tab.title.clone();
                    if url.starts_with("http://") || url.starts_with("https://") {
                        browser.store.record_visit(&url, &title);
                    }
                }
            }
        }
        drop(browser);
        self.window.request_redraw();
    }

    fn on_history_changed(&self, webview_id: WebViewId, entries: Vec<Url>, current: usize) {
        let mut browser = self.browser.borrow_mut();
        if let Some(index) = browser.tab_index_by_webview(webview_id) {
            let tab = &mut browser.tabs[index];
            tab.can_go_back = current > 0;
            tab.can_go_forward = current + 1 < entries.len();
        }
        drop(browser);
        self.window.request_redraw();
    }

    fn on_favicon_changed(&self, webview_id: WebViewId) {
        let mut browser = self.browser.borrow_mut();
        if let Some(index) = browser.tab_index_by_webview(webview_id) {
            browser.tabs[index].favicon_dirty = true;
        }
        drop(browser);
        self.window.request_redraw();
    }

    fn on_status_text_changed(&self, webview_id: WebViewId, text: Option<String>) {
        let mut browser = self.browser.borrow_mut();
        if let Some(index) = browser.tab_index_by_webview(webview_id) {
            browser.tabs[index].status_text = text;
        }
        drop(browser);
        self.window.request_redraw();
    }

    fn on_cursor_changed(&self, webview_id: WebViewId, cursor: Cursor) {
        let is_active = {
            let browser = self.browser.borrow();
            browser
                .active_tab()
                .and_then(|tab| tab.webview.as_ref())
                .is_some_and(|webview| webview.id() == webview_id)
        };
        if is_active {
            self.window.set_cursor(crate::input::cursor_icon(&cursor));
        }
    }

    fn on_animating_changed(&self, webview_id: WebViewId, animating: bool) {
        {
            let mut browser = self.browser.borrow_mut();
            if let Some(index) = browser.tab_index_by_webview(webview_id) {
                browser.tabs[index].animating = animating;
            }
        }
        if animating {
            self.window.request_redraw();
        }
    }

    fn on_closed(self: &Rc<Self>, webview_id: WebViewId) {
        let id = {
            let browser = self.browser.borrow();
            browser
                .tab_index_by_webview(webview_id)
                .map(|index| browser.tabs[index].id)
        };
        if let Some(id) = id {
            // The WebView is being closed from the engine side; make sure it is
            // not dropped again while we still hold a borrow.
            let removed = {
                let mut browser = self.browser.borrow_mut();
                if let Some(index) = browser.tab_index(id) {
                    let tab = browser.tabs.remove(index);
                    if tab.url.is_some() {
                        browser.closed_tabs.push(ClosedTab {
                            url: tab.url.as_ref().map(|url| url.to_string()).unwrap_or_default(),
                            title: tab.display_title(),
                        });
                        if browser.closed_tabs.len() > 20 {
                            browser.closed_tabs.remove(0);
                        }
                    }
                    browser.session_dirty = true;
                    if browser.tabs.is_empty() {
                        browser.quit_requested = true;
                        drop(browser);
                        drop(tab);
                        return;
                    }
                    if index < browser.active {
                        browser.active -= 1;
                    } else if browser.active >= browser.tabs.len() {
                        browser.active = browser.tabs.len() - 1;
                    }
                    let active_index = browser.active;
                    let active_tab = &mut browser.tabs[active_index];
                    active_tab.last_active = Instant::now();
                    let reload = if active_tab.is_unloaded() {
                        active_tab.url.clone()
                    } else {
                        None
                    };
                    Some((tab, reload, active_index))
                } else {
                    None
                }
            };
            let Some((removed, reload, active_index)) = removed else {
                return;
            };
            drop(removed);
            if let Some(url) = reload {
                self.create_webview_for_tab(active_index, url);
            }
            if self.browser.borrow().tabs.is_empty() {
                return;
            }
            self.sync_tabs();
            self.update_window_title();
            self.window.request_redraw();
        }
    }

    fn on_show_embedder_control(self: &Rc<Self>, control: EmbedderControl) {
        let control_id = control.id();
        let mut browser = self.browser.borrow_mut();
        match control {
            EmbedderControl::SelectElement(select) => {
                browser.controls.select_multi = select.selected_options();
                browser.controls.select = Some(select);
                browser.controls.context_menu = None;
            },
            EmbedderControl::SimpleDialog(dialog) => {
                let input = match &dialog {
                    SimpleDialog::Prompt(prompt) => prompt.current_value().to_owned(),
                    _ => String::new(),
                };
                browser.controls.select = None;
                browser.controls.context_menu = None;
                browser.controls.dialog = Some(crate::controls::DialogState {
                    id: control_id,
                    dialog,
                    input,
                    focus_requested: false,
                });
                browser.webview_focused = false;
                browser.surrender_focus = true;
                drop(browser);
                self.sync_tabs();
                self.window.request_redraw();
                return;
            },
            EmbedderControl::ContextMenu(menu) => {
                browser.controls.select = None;
                browser.controls.context_menu = Some(menu);
            },
            EmbedderControl::FilePicker(picker) => {
                browser.controls.file_picker = Some(picker);
            },
            EmbedderControl::ColorPicker(picker) => {
                browser.controls.select = None;
                browser.controls.context_menu = None;
                browser.controls.color_edit = None;
                browser.controls.color_picker = Some(picker);
            },
            // Tooltips and IME requests are not shown yet; dropping the
            // control resolves it the "cancel" way.
            EmbedderControl::Tooltip(_) | EmbedderControl::InputMethod(_) => {},
        }
        drop(browser);
        self.window.request_redraw();
    }

    fn on_hide_embedder_control(self: &Rc<Self>, control_id: EmbedderControlId) {
        self.browser.borrow_mut().controls.hide(control_id);
        self.window.request_redraw();
    }

    fn on_create_new(self: &Rc<Self>, parent: WebView, request: servo::CreateNewWebViewRequest) {
        let offscreen = self.new_offscreen();
        let webview = request
            .builder(offscreen.clone())
            .hidpi_scale_factor(Scale::new(self.scale_factor.get()))
            .delegate(parent.delegate())
            .build();
        let index = {
            let mut browser = self.browser.borrow_mut();
            let id = browser.next_id;
            browser.next_id += 1;
            browser.tabs.push(Tab::new(id));
            browser.active = browser.tabs.len() - 1;
            browser.menu_open = false;
            browser.tabs.len() - 1
        };
        self.attach_webview(index, webview, offscreen, None);
    }
}

struct TabDelegate {
    core: Weak<AppCore>,
}

impl WebViewDelegate for TabDelegate {
    fn notify_new_frame_ready(&self, _webview: WebView) {
        if let Some(core) = self.core.upgrade() {
            core.window.request_redraw();
        }
    }

    fn notify_url_changed(&self, webview: WebView, url: Url) {
        if let Some(core) = self.core.upgrade() {
            core.on_url_changed(webview.id(), url);
        }
    }

    fn notify_page_title_changed(&self, webview: WebView, title: Option<String>) {
        if let Some(core) = self.core.upgrade() {
            core.on_title_changed(webview.id(), title);
        }
    }

    fn notify_load_status_changed(&self, webview: WebView, status: LoadStatus) {
        if let Some(core) = self.core.upgrade() {
            core.on_load_status_changed(webview.id(), status);
            if matches!(status, LoadStatus::HeadParsed | LoadStatus::Complete) {
                core.apply_page_prefs_to(&webview);
            }
        }
    }

    fn notify_history_changed(&self, webview: WebView, entries: Vec<Url>, current: usize) {
        if let Some(core) = self.core.upgrade() {
            core.on_history_changed(webview.id(), entries, current);
        }
    }

    fn notify_favicon_changed(&self, webview: WebView) {
        if let Some(core) = self.core.upgrade() {
            core.on_favicon_changed(webview.id());
        }
    }

    fn notify_status_text_changed(&self, webview: WebView, text: Option<String>) {
        if let Some(core) = self.core.upgrade() {
            core.on_status_text_changed(webview.id(), text);
        }
    }

    fn notify_cursor_changed(&self, webview: WebView, cursor: Cursor) {
        if let Some(core) = self.core.upgrade() {
            core.on_cursor_changed(webview.id(), cursor);
        }
    }

    fn notify_animating_changed(&self, webview: WebView, animating: bool) {
        if let Some(core) = self.core.upgrade() {
            core.on_animating_changed(webview.id(), animating);
        }
    }

    fn notify_closed(&self, webview: WebView) {
        if let Some(core) = self.core.upgrade() {
            core.on_closed(webview.id());
        }
    }

    fn request_create_new(&self, parent: WebView, request: servo::CreateNewWebViewRequest) {
        if let Some(core) = self.core.upgrade() {
            core.on_create_new(parent, request);
        }
    }

    fn show_embedder_control(&self, _webview: WebView, embedder_control: EmbedderControl) {
        if let Some(core) = self.core.upgrade() {
            core.on_show_embedder_control(embedder_control);
        }
    }

    fn hide_embedder_control(&self, _webview: WebView, control_id: EmbedderControlId) {
        if let Some(core) = self.core.upgrade() {
            core.on_hide_embedder_control(control_id);
        }
    }

    fn request_permission(&self, _webview: WebView, request: servo::PermissionRequest) {
        request.deny();
    }

    fn notify_fullscreen_state_changed(&self, _webview: WebView, is_fullscreen: bool) {
        if let Some(core) = self.core.upgrade() {
            core.on_page_fullscreen(is_fullscreen);
        }
    }

    fn show_console_message(
        &self,
        _webview: WebView,
        level: servo::ConsoleLogLevel,
        message: String,
    ) {
        if std::env::var_os("WATERWOLF_DEBUG_JS").is_some() {
            eprintln!("js [{level:?}] {message}");
        }
        log::debug!("console [{level:?}]: {message}");
    }

    fn notify_crashed(&self, _webview: WebView, reason: String, _backtrace: Option<String>) {
        log::error!("webview crashed: {reason}");
    }
}

// ── URL helpers ───────────────────────────────────────────────────────────

/// URL for the omnibox: percent-encoded non-ASCII UTF-8 sequences are shown as
/// readable characters (e.g. Cyrillic Wikipedia paths), ASCII escapes stay as-is.
pub fn display_url(url: &Url) -> String {
    let raw = url.to_string();
    let bytes = raw.as_bytes();
    let mut out = String::with_capacity(raw.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            let start = i;
            let mut decoded: Vec<u8> = Vec::new();
            while i + 2 < bytes.len() && bytes[i] == b'%' {
                let (Some(hi), Some(lo)) = (hex_value(bytes[i + 1]), hex_value(bytes[i + 2]))
                else {
                    break;
                };
                decoded.push(hi * 16 + lo);
                i += 3;
            }
            if !decoded.is_empty() {
                if let Ok(text) = std::str::from_utf8(&decoded) {
                    if text.chars().any(|c| !c.is_ascii()) {
                        out.push_str(text);
                        continue;
                    }
                }
                out.push_str(&raw[start..i]);
                continue;
            }
            i = start;
        }
        let ch = raw[i..].chars().next().unwrap_or('\u{fffd}');
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

fn hex_value(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

/// Turn omnibox / start page input into a URL: either a typed address or a
/// search query for the configured search engine.
pub fn normalize_url(input: &str, settings: &crate::settings::Settings) -> Option<Url> {
    let text = input.trim();
    if text.is_empty() {
        return None;
    }

    if let Ok(url) = Url::parse(text) {
        match url.scheme() {
            "http" | "https" | "file" | "about" | "data" | "servo" | "view-source" | "blob"
            | "ftp" | "ws" | "wss" | "waterwolf" => return Some(url),
            _ => {},
        }
    }

    let has_space = text.chars().any(char::is_whitespace);
    let looks_like_host = !has_space
        && (text.contains('.')
            || text.starts_with("localhost")
            || text.starts_with("127.0.0.1")
            || text.starts_with('['));
    if looks_like_host {
        if let Ok(url) = Url::parse(&format!("https://{text}")) {
            return Some(url);
        }
    }

    Some(settings.search(text))
}

/// Convert an embedder image (favicon) into an egui texture image.
pub fn image_to_color_image(image: &Image) -> egui::ColorImage {
    let width = image.width as usize;
    let height = image.height as usize;
    match image.format {
        PixelFormat::K8 => egui::ColorImage::from_gray([width, height], image.data()),
        PixelFormat::KA8 => {
            let data: Vec<u8> = image
                .data()
                .chunks_exact(2)
                .flat_map(|pixel| [pixel[0], pixel[0], pixel[0], pixel[1]])
                .collect();
            egui::ColorImage::from_rgba_unmultiplied([width, height], &data)
        },
        PixelFormat::RGB8 => egui::ColorImage::from_rgb([width, height], image.data()),
        PixelFormat::RGBA8 => {
            egui::ColorImage::from_rgba_unmultiplied([width, height], image.data())
        },
        PixelFormat::BGRA8 => {
            let data: Vec<u8> = image
                .data()
                .chunks_exact(4)
                .flat_map(|pixel| [pixel[2], pixel[1], pixel[0], pixel[3]])
                .collect();
            egui::ColorImage::from_rgba_unmultiplied([width, height], &data)
        },
    }
}
