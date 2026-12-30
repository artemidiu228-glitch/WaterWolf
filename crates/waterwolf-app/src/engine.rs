//! Engine layer: owns the tabs, their WebView2 pages and applies browser actions.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
#[cfg(target_os = "windows")]
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use eframe::egui;
use serde::{Deserialize, Serialize};
use url::Url;

use crate::app::profile_dir;
use crate::favicons::StartIcons;
use crate::webview::{Page, WebEvent, WebQueue};

const ZOOM_STEP: f32 = 1.1;
const ZOOM_MIN: f32 = 0.3;
const ZOOM_MAX: f32 = 5.0;

const IDLE_SUSPEND_SECS: u64 = 25;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LoadStatus {
    Started,
    Complete,
}

pub struct Favicon {
    pub texture: egui::TextureHandle,
}

pub struct ChromeTextures {
    pub logo_large: egui::TextureHandle,
    pub logo_small: egui::TextureHandle,
}

pub struct Tab {
    pub id: u64,
    pub webview: Option<Rc<Page>>,
    pub title: String,
    pub url: Option<Url>,
    pub load_status: LoadStatus,
    pub can_go_back: bool,
    pub can_go_forward: bool,
    pub favicon: Option<Favicon>,
    pub favicon_dirty: bool,
    pub favicon_pending: Option<egui::ColorImage>,
    pub status_text: Option<String>,
    pub animating: bool,
    pub shown: bool,
    pub zoom: f32,
    pub unloaded: bool,
    pub last_active: Instant,
    pub error: Option<String>,
    pub private: bool,
}

impl Tab {
    fn new(id: u64) -> Self {
        Self {
            id,
            webview: None,
            title: String::new(),
            url: None,
            load_status: LoadStatus::Complete,
            can_go_back: false,
            can_go_forward: false,
            favicon: None,
            favicon_dirty: false,
            favicon_pending: None,
            status_text: None,
            animating: false,
            shown: false,
            zoom: 1.0,
            unloaded: false,
            last_active: Instant::now(),
            error: None,
            private: false,
        }
    }

    pub fn is_start_page(&self) -> bool {
        self.webview.is_none() && self.url.is_none()
    }

    pub fn is_internal(&self) -> bool {
        self.url
            .as_ref()
            .is_some_and(|url| url.scheme() == "waterwolf")
    }

    pub fn is_unloaded(&self) -> bool {
        self.unloaded && self.url.is_some()
    }

    pub fn is_loading(&self) -> bool {
        matches!(self.load_status, LoadStatus::Started)
    }

    pub fn display_title(&self) -> String {
        if !self.title.is_empty() {
            return if self.private {
                format!("{} (приватная)", self.title)
            } else {
                self.title.clone()
            };
        }
        match &self.url {
            Some(url) => url
                .host_str()
                .map(|host| host.trim_start_matches("www.").to_owned())
                .unwrap_or_else(|| url.to_string()),
            None if self.private => "Приватная вкладка".to_owned(),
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
    pub address: String,
    pub address_editing: bool,
    pub focus_address_requested: bool,
    pub webview_focused: bool,
    pub window_focused: bool,
    pub menu_open: bool,
    pub about_open: bool,
    pub content_rect: egui::Rect,
    pub menu_rect: egui::Rect,
    pub content_size_px: (u32, u32),
    pub newtab_query: String,
    pub focus_start_search: bool,
    pub pointer_in_content: bool,
    pub quit_requested: bool,
    pub surrender_focus: bool,
    pub textures: Option<ChromeTextures>,
    pub dragging_tab: Option<u64>,
    pub tab_menu: Option<TabMenuState>,
    pub closed_tabs: Vec<ClosedTab>,
    pub session_dirty: bool,
    pub start_icons: StartIcons,
    pub controls: crate::controls::Controls,
    pub store: crate::store::Store,
    pub find_open: bool,
    pub find_query: String,
    pub find_counter: String,
    pub find_focus_requested: bool,
    pub find_sent_query: String,
    pub omni_selected: Option<usize>,
    pub omni_dismissed: bool,
    pub omni_prev_text: String,
    pub settings: crate::settings::Settings,
    pub volume_before_mute: f32,
    pub settings_home_input: String,
    pub settings_search_input: String,
    pub settings_download_input: String,
    pub settings_status: String,
    pub quick_links_editor: Option<crate::ui::QuickLinksEditor>,
    pub page_fullscreen: bool,
    pub import_status: String,
    pub library_query: String,
    pub library_query_page: String,
    pub library_cache: crate::ui::LibraryCache,
    pub omni_suggestions: Vec<crate::store::Suggestion>,
    pub omni_suggestions_key: (String, u64),
    pub downloads_active: HashMap<u64, crate::download::DownloadHandle>,
    pub pending_save: Option<String>,
    pub wake: egui::Context,
    pub passwords: crate::passwords::PasswordVault,
    pub password_status: String,
    pub password_host_input: String,
    pub password_user_input: String,
    pub password_pass_input: String,
    pub password_show: bool,
    pub custom_rules_input: String,
    pub filter_status: String,
    pub filter_checking: bool,
    pub update_status: String,
    pub update_checking: bool,
    pub update_info: Option<crate::updater::UpdateInfo>,
    pub notice: String,
    pub notice_until: Option<Instant>,
}

impl Browser {
    fn new(ctx: egui::Context) -> Self {
        let settings = crate::settings::Settings::load();
        let volume_before_mute = if settings.volume > 0.0 {
            settings.volume
        } else {
            1.0
        };
        let settings_download_input = settings.download_folder.clone();
        let custom_rules_input = crate::adblock::custom_rules_text();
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
            pointer_in_content: false,
            quit_requested: false,
            surrender_focus: false,
            textures: None,
            dragging_tab: None,
            tab_menu: None,
            closed_tabs: Vec::new(),
            session_dirty: false,
            start_icons: StartIcons::new(ctx.clone()),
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
            settings_download_input,
            settings_status: String::new(),
            quick_links_editor: None,
            page_fullscreen: false,
            import_status: String::new(),
            library_query: String::new(),
            library_query_page: String::new(),
            library_cache: crate::ui::LibraryCache::default(),
            omni_suggestions: Vec::new(),
            omni_suggestions_key: (String::new(), 0),
            downloads_active: HashMap::new(),
            pending_save: None,
            wake: ctx,
            passwords: crate::passwords::PasswordVault::load(),
            password_status: String::new(),
            password_host_input: String::new(),
            password_user_input: String::new(),
            password_pass_input: String::new(),
            password_show: false,
            custom_rules_input,
            filter_status: String::new(),
            filter_checking: false,
            update_status: String::new(),
            update_checking: false,
            update_info: None,
            notice: String::new(),
            notice_until: None,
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

    pub fn tab_index_by_page(&self, page_id: u64) -> Option<usize> {
        self.tabs
            .iter()
            .position(|tab| tab.webview.as_ref().is_some_and(|page| page.tab_id == page_id))
    }
}

#[derive(Clone, Debug)]
pub enum Action {
    NewTab,
    NewPrivateTab,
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
    OpenQuickLinksEditor,
    CloseQuickLinksEditor,
    SaveQuickLinks(Vec<crate::favicons::QuickLink>),
    SetVolume(f32),
    SetVerticalTabs(bool),
    ToggleVerticalTabs,
    SetOpenNewInCurrent(bool),
    SetRestoreSession(bool),
    SetDefaultZoom(f32),
    SetJavascriptEnabled(bool),
    SetContextMenuEnabled(bool),
    SetAutofillEnabled(bool),
    SetPasswordSave(bool),
    SetTrackingPrevention(u8),
    SetAdblockEnabled(bool),
    SetDownloadFolder(String),
    SetAskWhereToSave(bool),
    SetClearOnExit(bool),
    SetMemoryBudget(u32),
    ClearSiteData,
    ImportFirefox,
    ClearHistory,
    OpenPasswords,
    AddPassword {
        host: String,
        username: String,
        password: String,
    },
    RemovePassword(String),
    SetLightTheme(bool),
    SetPageFont(String),
    SetPageFontSize(u32),
    SetPageLanguage(String),
    SetForceDarkMode(bool),
    SetSpellcheckEnabled(bool),
    SetHistoryRetention(u32),
    SetClearHistoryOnExit(bool),
    SetPasswordManagerEnabled(bool),
    SetAdblockCosmeticEnabled(bool),
    SetUserScriptsEnabled(bool),
    SetUpdateCheckEnabled(bool),
    SaveCustomRules(String),
    UpdateFilterLists,
    ReloadUserScripts,
    OpenUserScriptsFolder,
    OpenDevTools,
    PrintPage,
    SavePdf,
    ScreenshotPage,
    CheckUpdates,
    DownloadUpdate,
    OpenReleasePage,
    OpenMemoryPage,
    RemoveBookmark(String),
    RemoveHistoryEntry(String),
    OpenDownloads,
    #[allow(dead_code)]
    SaveLink(String),
    #[allow(dead_code)]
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
    pub browser: RefCell<Browser>,
    pub scale_factor: Cell<f32>,
    pub egui_ctx: egui::Context,
    window: RefCell<Option<Arc<winit::window::Window>>>,
    #[cfg(target_os = "windows")]
    parent_hwnd: Cell<isize>,
    fullscreen: Cell<bool>,
    fullscreen_restore_maximized: Cell<bool>,
    last_window_title: RefCell<String>,
    web_context: RefCell<wry::WebContext>,
    web_queue: WebQueue,
    focus_target: Cell<Option<u64>>,
    #[cfg(target_os = "windows")]
    import_worker: RefCell<Option<ImportWorker>>,
    clear_worker: RefCell<Option<(Rc<Page>, Instant)>>,
    web_environment: RefCell<Option<crate::webview::Environment>>,
    private_context: RefCell<Option<wry::WebContext>>,
    download_config: Arc<Mutex<crate::webview::DownloadConfig>>,
}

#[cfg(target_os = "windows")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ImportPhase {
    Idle,
    Loading,
    Writing,
    Done,
}

#[cfg(target_os = "windows")]
struct ImportWorker {
    page: Rc<Page>,
    origins: Vec<(String, Vec<crate::firefox_import::LsEntry>)>,
    current: usize,
    phase: ImportPhase,
    pending: Arc<AtomicUsize>,
    errors: Arc<AtomicUsize>,
    marker: crate::firefox_import::ImportMarker,
    started: Instant,
    nav_started: Instant,
}

impl AppCore {
    pub fn new(egui_ctx: egui::Context) -> Rc<Self> {
        crate::adblock::reload_rules();
        #[cfg(target_os = "windows")]
        let _ = std::fs::remove_dir_all(profile_dir().join("WebView2-Private"));
        let mut browser = Browser::new(egui_ctx.clone());
        let retention = browser.settings.history_retention_days;
        browser.store.prune_history(retention);
        browser.store.save_if_dirty();
        browser.passwords.save_if_dirty();
        let download_config = Arc::new(Mutex::new(crate::webview::DownloadConfig {
            ask_where: browser.settings.ask_where_to_save,
            folder: browser.settings.download_folder.clone(),
        }));
        let data_dir = profile_dir().join(if cfg!(target_os = "windows") {
            "WebView2"
        } else {
            "WebKit"
        });
        let clear_marker = data_dir.join("clear-on-exit.pending");
        if clear_marker.is_file() {
            let _ = std::fs::remove_file(&clear_marker);
            #[cfg(target_os = "windows")]
            let _ = std::fs::remove_dir_all(data_dir.join("EBWebView"));
            if std::env::var_os("WATERWOLF_DEBUG_WEB").is_some() {
                eprintln!("[profile] cleared WebView data (clear on exit)");
            }
        }
        Rc::new(Self {
            browser: RefCell::new(browser),
            scale_factor: Cell::new(1.0),
            egui_ctx,
            window: RefCell::new(None),
            #[cfg(target_os = "windows")]
            parent_hwnd: Cell::new(0),
            fullscreen: Cell::new(false),
            fullscreen_restore_maximized: Cell::new(false),
            last_window_title: RefCell::new(String::new()),
            web_context: RefCell::new(wry::WebContext::new(Some(data_dir))),
            web_queue: Arc::new(Mutex::new(Vec::new())),
            focus_target: Cell::new(None),
            #[cfg(target_os = "windows")]
            import_worker: RefCell::new(None),
            clear_worker: RefCell::new(None),
            web_environment: RefCell::new(None),
            private_context: RefCell::new(None),
            download_config,
        })
    }

    pub fn set_window(&self, window: Arc<winit::window::Window>) {
        #[cfg(target_os = "windows")]
        {
            use raw_window_handle::HasWindowHandle;
            if let Ok(handle) = window.window_handle() {
                if let raw_window_handle::RawWindowHandle::Win32(win32) = handle.as_raw() {
                    self.parent_hwnd.set(win32.hwnd.get() as isize);
                }
            }
        }
        self.scale_factor.set(window.scale_factor() as f32);
        *self.window.borrow_mut() = Some(window);
    }

    pub fn window(&self) -> Option<Arc<winit::window::Window>> {
        self.window.borrow().clone()
    }

    pub fn is_maximized(&self) -> bool {
        self.window
            .borrow()
            .as_ref()
            .is_some_and(|window| window.is_maximized())
    }

    pub fn is_fullscreen(&self) -> bool {
        self.fullscreen.get()
            || self
                .window
                .borrow()
                .as_ref()
                .is_some_and(|window| window.fullscreen().is_some())
    }

    pub fn request_repaint(&self) {
        self.egui_ctx.request_repaint();
    }

    #[cfg(target_os = "windows")]
    pub fn parent_hwnd(&self) -> isize {
        self.parent_hwnd.get()
    }

    pub fn focus_chrome(&self) {
        #[cfg(target_os = "windows")]
        {
            let hwnd = self.parent_hwnd.get();
            if hwnd != 0 {
                unsafe {
                    let _ = windows::Win32::UI::Input::KeyboardAndMouse::SetFocus(Some(
                        windows::Win32::Foundation::HWND(hwnd as *mut core::ffi::c_void),
                    ));
                }
            }
        }
        #[cfg(target_os = "macos")]
        {
            if let Some(page) = self
                .browser
                .borrow()
                .active_tab()
                .and_then(|tab| tab.webview.as_ref())
                .cloned()
            {
                page.focus_parent();
            }
        }
        self.focus_target.set(None);
    }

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
            if let Some(window) = self.window.borrow().as_ref() {
                window.set_title(&full);
            }
            self.egui_ctx
                .send_viewport_cmd(egui::ViewportCommand::Title(full.clone()));
            *last = full;
        }
    }

    // ── WebView2 event pump ───────────────────────────────────────────────

    pub fn pump_web_events(self: &Rc<Self>) {
        let events: Vec<WebEvent> = {
            let mut queue = self.web_queue.lock().unwrap_or_else(|err| err.into_inner());
            std::mem::take(&mut *queue)
        };
        for event in events {
            self.handle_web_event(event);
        }
    }

    fn handle_web_event(self: &Rc<Self>, event: WebEvent) {
        match event {
            WebEvent::Title(tab_id, title) => {
                let mut browser = self.browser.borrow_mut();
                if let Some(index) = browser.tab_index_by_page(tab_id) {
                    browser.tabs[index].title = title.clone();
                    if !browser.tabs[index].private {
                        browser.session_dirty = true;
                        if let Some(url) = browser.tabs[index].url.as_ref().map(|url| url.to_string()) {
                            browser.store.update_title(&url, &title);
                        }
                    }
                }
                drop(browser);
                self.update_window_title();
                self.request_repaint();
            },
            WebEvent::Url(tab_id, text) => {
                let Ok(url) = Url::parse(&text) else {
                    return;
                };
                let mut browser = self.browser.borrow_mut();
                let active_id = browser.active_tab().map(|tab| tab.id);
                let mut changed = None;
                if let Some(index) = browser.tab_index_by_page(tab_id) {
                    browser.tabs[index].url = Some(url.clone());
                    changed = Some(browser.tabs[index].id);
                    browser.session_dirty = true;
                }
                if changed.is_some() && changed == active_id && !browser.address_editing {
                    browser.address = display_url(&url);
                }
                drop(browser);
                self.update_window_title();
                self.request_repaint();
            },
            WebEvent::LoadStarted(tab_id, url_text) => {
                if url_text == "about:blank" {
                    return;
                }
                let parsed = Url::parse(&url_text).ok();
                {
                    let mut browser = self.browser.borrow_mut();
                    if let Some(index) = browser.tab_index_by_page(tab_id) {
                        browser.tabs[index].load_status = LoadStatus::Started;
                        browser.tabs[index].error = None;
                        if let Some(url) = parsed.clone() {
                            browser.tabs[index].url = Some(url);
                        }
                        if browser.active == index && browser.find_open {
                            browser.find_open = false;
                            browser.find_query.clear();
                            browser.find_counter.clear();
                            browser.find_sent_query.clear();
                            browser.webview_focused = true;
                        }
                    }
                }
                self.request_repaint();
            },
            WebEvent::LoadFinished(tab_id, url_text, success) => {
                if url_text == "about:blank" {
                    return;
                }
                if tab_id == u64::MAX {
                    #[cfg(target_os = "windows")]
                    self.import_origin_loaded();
                    self.request_repaint();
                    return;
                }
                let parsed = Url::parse(&url_text).ok();
                let mut page_to_prefs = None;
                {
                    let mut browser = self.browser.borrow_mut();
                    if let Some(index) = browser.tab_index_by_page(tab_id) {
                        let tab = &mut browser.tabs[index];
                        tab.load_status = LoadStatus::Complete;
                        if let Some(url) = parsed.clone() {
                            tab.url = Some(url);
                        }
                        tab.can_go_back = tab.webview.as_ref().is_some_and(|p| p.can_go_back());
                        tab.can_go_forward = tab.webview.as_ref().is_some_and(|p| p.can_go_forward());
                        page_to_prefs = tab.webview.clone();
                        if success && !tab.private {
                            if let Some(url) = tab.url.as_ref() {
                                let text = url.to_string();
                                if text.starts_with("http://") || text.starts_with("https://") {
                                    let title = tab.title.clone();
                                    browser.store.record_visit(&text, &title);
                                }
                            }
                        } else if !success && url_text.starts_with("http") {
                            tab.error = Some("Не удалось загрузить страницу".to_owned());
                        }
                        browser.session_dirty = true;
                    }
                }
                if let Some(page) = page_to_prefs {
                    self.apply_page_prefs_to(&page);
                    page.fetch_favicon(self.web_queue.clone(), self.egui_ctx.clone());
                    let host_and_entries = {
                        let browser = self.browser.borrow();
                        browser
                            .tab_index_by_page(tab_id)
                            .and_then(|index| browser.tabs.get(index))
                            .filter(|tab| !tab.private && browser.settings.password_manager_enabled)
                            .and_then(|tab| tab.url.as_ref().and_then(|url| url.host_str()))
                            .map(|host| (host.to_owned(), browser.passwords.for_host(host)))
                    };
                    if let Some((host, entries)) = host_and_entries {
                        if let Some(script) = crate::passwords::autofill_script(&host, &entries) {
                            page.eval(&script);
                        }
                    }
                    if std::env::var_os("WATERWOLF_DEBUG_EVAL").is_some() {
                        page.debug_eval(
                            "try { window.chrome && window.chrome.webview && window.chrome.webview.postMessage('from-webview'); } catch (e) {} JSON.stringify({href:location.href,ready:document.readyState,find:typeof window.__wwFind,vol:typeof window.__wwSetVolume,volVal:window.__wwVolume,open:window.__wwOpenNewInCurrent,chrome:typeof window.chrome,webview:(window.chrome&&window.chrome.webview)?typeof window.chrome.webview.postMessage:'no',title:document.title,dpr:window.devicePixelRatio,html:(document.documentElement?document.documentElement.outerHTML.slice(0,240):'no-html'),body:(document.body?document.body.innerText.slice(0,200):'')})",
                        );
                    }
                }
                self.update_window_title();
                self.request_repaint();
            },
            WebEvent::History(tab_id, back, forward) => {
                let mut browser = self.browser.borrow_mut();
                if let Some(index) = browser.tab_index_by_page(tab_id) {
                    browser.tabs[index].can_go_back = back;
                    browser.tabs[index].can_go_forward = forward;
                }
                drop(browser);
                self.request_repaint();
            },
            WebEvent::Favicon(tab_id, bytes) => {
                let Some(image) = crate::favicons::decode_icon(&bytes) else {
                    return;
                };
                {
                    let mut browser = self.browser.borrow_mut();
                    if let Some(index) = browser.tab_index_by_page(tab_id) {
                        let quick_links = browser.store.quick_links.clone();
                        if let Some(url) = browser.tabs[index].url.as_ref() {
                            let url_text = url.to_string();
                            browser
                                .start_icons
                                .remember(&url_text, &image, &quick_links);
                        }
                        browser.tabs[index].favicon_pending = Some(image);
                        browser.tabs[index].favicon_dirty = true;
                    }
                }
                self.request_repaint();
            },
            WebEvent::NewWindow(_tab_id, uri) => {
                let Ok(url) = Url::parse(&uri) else {
                    return;
                };
                if url.scheme() != "http" && url.scheme() != "https" && url.scheme() != "file" {
                    return;
                }
                self.new_tab();
                let index = self.browser.borrow().active;
                self.navigate_index(index, url);
            },
            WebEvent::Fullscreen(tab_id, full) => {
                let is_active = {
                    let browser = self.browser.borrow();
                    browser
                        .active_tab()
                        .and_then(|tab| tab.webview.as_ref())
                        .is_some_and(|page| page.tab_id == tab_id)
                };
                if is_active {
                    self.on_page_fullscreen(full);
                }
            },
            WebEvent::Status(tab_id, status) => {
                let mut browser = self.browser.borrow_mut();
                if let Some(index) = browser.tab_index_by_page(tab_id) {
                    browser.tabs[index].status_text = status;
                }
                drop(browser);
                self.request_repaint();
            },
            WebEvent::Focus(tab_id, focused) => {
                if focused {
                    self.focus_target.set(Some(tab_id));
                    let mut browser = self.browser.borrow_mut();
                    if browser
                        .active_tab()
                        .and_then(|tab| tab.webview.as_ref())
                        .is_some_and(|page| page.tab_id == tab_id)
                    {
                        browser.webview_focused = true;
                        browser.address_editing = false;
                        browser.surrender_focus = true;
                    }
                } else if self.focus_target.get() == Some(tab_id) {
                    self.focus_target.set(None);
                }
                self.request_repaint();
            },
            WebEvent::Accelerator(tab_id, action) => {
                let is_active = {
                    let browser = self.browser.borrow();
                    browser
                        .active_tab()
                        .and_then(|tab| tab.webview.as_ref())
                        .is_some_and(|page| page.tab_id == tab_id)
                };
                if is_active {
                    crate::app::perform_action(self, action);
                }
            },
            WebEvent::DownloadStarted(url, path) => {
                let filename = std::path::Path::new(&path)
                    .file_name()
                    .and_then(|name| name.to_str())
                    .unwrap_or("download")
                    .to_owned();
                let mut browser = self.browser.borrow_mut();
                browser
                    .store
                    .add_download(&url, &filename, &path, crate::timeutil::now_unix());
                drop(browser);
                self.request_repaint();
            },
            WebEvent::DownloadProgress(url, received, total) => {
                let mut browser = self.browser.borrow_mut();
                if let Some(entry) = browser
                    .store
                    .downloads
                    .iter_mut()
                    .rev()
                    .find(|entry| entry.url == url && entry.state == "active")
                {
                    entry.received = received;
                    if total > 0 {
                        entry.total = total;
                    }
                    browser.store.mark_downloads_dirty();
                }
                drop(browser);
                self.request_repaint();
            },
            WebEvent::DownloadCompleted(url, success) => {
                let mut browser = self.browser.borrow_mut();
                if let Some(entry) = browser
                    .store
                    .downloads
                    .iter_mut()
                    .rev()
                    .find(|entry| entry.url == url && entry.state == "active")
                {
                    if success {
                        entry.state = "done".to_owned();
                        if let Ok(meta) = std::fs::metadata(&entry.path) {
                            entry.received = meta.len();
                            entry.total = meta.len();
                        }
                    } else {
                        entry.state = "failed".to_owned();
                        if entry.error.is_empty() {
                            entry.error = "загрузка прервана".to_owned();
                        }
                    }
                    entry.finished = crate::timeutil::now_unix();
                    browser.store.mark_downloads_dirty();
                }
                drop(browser);
                self.request_repaint();
            },
            WebEvent::SiteDataCleared => {
                self.browser.borrow_mut().settings_status =
                    "Данные сайтов (cookies, localStorage, кэш) очищены".to_owned();
                self.request_repaint();
            },
            WebEvent::FindResult(tab_id, counter) => {
                let mut browser = self.browser.borrow_mut();
                if browser
                    .active_tab()
                    .and_then(|tab| tab.webview.as_ref())
                    .is_some_and(|page| page.tab_id == tab_id)
                    && browser.find_open
                {
                    browser.find_counter = counter;
                }
                drop(browser);
                self.request_repaint();
            },
            WebEvent::IpcMessage(tab_id, text) => {
                let Ok(value) = serde_json::from_str::<serde_json::Value>(&text) else {
                    return;
                };
                if value.get("ww").and_then(|v| v.as_str()) == Some("shortcut") {
                    let action = match value.get("action").and_then(|v| v.as_str()) {
                        Some("new-tab") => Some(Action::NewTab),
                        Some("new-private") => Some(Action::NewPrivateTab),
                        Some("close-tab") => Some(Action::CloseActiveTab),
                        Some("restore-tab") => Some(Action::RestoreClosedTab),
                        Some("reload") => Some(Action::Reload),
                        Some("find") => Some(Action::FindOpen),
                        Some("focus-address") => Some(Action::FocusAddressBar),
                        Some("print") => Some(Action::PrintPage),
                        Some("screenshot") => Some(Action::ScreenshotPage),
                        Some("devtools") => Some(Action::OpenDevTools),
                        Some("bookmark") => Some(Action::ToggleBookmark),
                        Some("history") => Some(Action::OpenHistory),
                        Some("downloads") => Some(Action::OpenDownloads),
                        Some("bookmarks") => Some(Action::OpenBookmarks),
                        Some("quit") => Some(Action::Quit),
                        Some("back") => Some(Action::Back),
                        Some("forward") => Some(Action::Forward),
                        Some("next-tab") => Some(Action::NextTab),
                        Some("prev-tab") => Some(Action::PrevTab),
                        Some("zoom-in") => Some(Action::ZoomIn),
                        Some("zoom-out") => Some(Action::ZoomOut),
                        Some("zoom-reset") => Some(Action::ZoomReset),
                        Some("activate-1") => Some(Action::ActivateTabIndex(0)),
                        Some("activate-2") => Some(Action::ActivateTabIndex(1)),
                        Some("activate-3") => Some(Action::ActivateTabIndex(2)),
                        Some("activate-4") => Some(Action::ActivateTabIndex(3)),
                        Some("activate-5") => Some(Action::ActivateTabIndex(4)),
                        Some("activate-6") => Some(Action::ActivateTabIndex(5)),
                        Some("activate-7") => Some(Action::ActivateTabIndex(6)),
                        Some("activate-8") => Some(Action::ActivateTabIndex(7)),
                        Some("activate-9") => Some(Action::ActivateTabIndex(usize::MAX)),
                        _ => None,
                    };
                    if let Some(action) = action {
                        self.perform(action);
                    }
                    return;
                }
                if value.get("ww").and_then(|v| v.as_str()) != Some("login") {
                    return;
                }
                let host = value.get("host").and_then(|v| v.as_str()).unwrap_or("");
                let username = value.get("username").and_then(|v| v.as_str()).unwrap_or("");
                let password = value.get("password").and_then(|v| v.as_str()).unwrap_or("");
                if host.is_empty() || password.is_empty() {
                    return;
                }
                let mut browser = self.browser.borrow_mut();
                let Some(index) = browser.tab_index_by_page(tab_id) else {
                    return;
                };
                if browser.tabs[index].private || !browser.settings.password_manager_enabled {
                    return;
                }
                if browser.passwords.add_or_update(host, username, password) {
                    browser.password_status = format!(
                        "Пароль для {} сохранён в зашифрованном хранилище",
                        crate::passwords::normalize_host(host)
                    );
                    eprintln!(
                        "[passwords] saved login for {} (user {})",
                        crate::passwords::normalize_host(host),
                        if username.is_empty() { "<empty>" } else { username }
                    );
                }
                drop(browser);
                self.request_repaint();
            },
            WebEvent::Notice(message) => {
                {
                    let mut browser = self.browser.borrow_mut();
                    browser.notice = message.clone();
                    browser.notice_until = Some(Instant::now() + std::time::Duration::from_secs(5));
                }
                eprintln!("[notice] {message}");
                self.request_repaint();
            },
            WebEvent::UpdateChecked(result) => {
                if std::env::var_os("WATERWOLF_DEBUG_UPDATE").is_some() {
                    eprintln!("[update] {result:?}");
                }
                let mut browser = self.browser.borrow_mut();
                browser.update_checking = false;
                browser.settings.last_update_check = crate::timeutil::now_unix();
                browser.settings.save();
                match result {
                    Ok(Some(info)) => {
                        browser.update_status = format!("Доступна версия {}", info.version);
                        browser.update_info = Some(info);
                    },
                    Ok(None) => {
                        browser.update_status = format!("Установлена последняя версия ({})", crate::VERSION);
                        browser.update_info = None;
                    },
                    Err(err) => {
                        browser.update_status = format!("Не удалось проверить обновления: {err}");
                    },
                }
                drop(browser);
                self.request_repaint();
            },
            WebEvent::FilterUpdated(result) => {
                if std::env::var_os("WATERWOLF_DEBUG_UPDATE").is_some() {
                    eprintln!("[filter] {result:?}");
                }
                let mut browser = self.browser.borrow_mut();
                browser.filter_checking = false;
                match result {
                    Ok(count) => {
                        browser.settings.last_filter_update = crate::timeutil::now_unix();
                        browser.settings.save();
                        browser.filter_status = format!("Списки обновлены: {count} доменов");
                        browser.notice = format!("Списки блокировки обновлены: {count} доменов");
                        browser.notice_until = Some(Instant::now() + std::time::Duration::from_secs(5));
                    },
                    Err(err) => {
                        browser.filter_status = format!("Не удалось обновить списки: {err}");
                    },
                }
                drop(browser);
                self.apply_page_prefs_all();
                self.request_repaint();
            },
        }
    }

    /// Place WebView2 pages after an egui pass: only the active tab is visible,
    /// its window region excludes interactive egui overlays.
    pub fn place_pages(&self, ctx: &egui::Context, outputs: &[egui::EmbeddedViewOutput]) {
        let (active_id, pages, block_input, overlay_open) = {
            let browser = self.browser.borrow();
            let active_id = browser
                .active_tab()
                .and_then(|tab| tab.webview.as_ref())
                .map(|page| page.tab_id);
            let pages: Vec<(u64, Rc<Page>)> = browser
                .tabs
                .iter()
                .filter_map(|tab| tab.webview.as_ref().map(|page| (tab.id, page.clone())))
                .collect();
            let block_input = browser.menu_open || browser.tab_menu.is_some() || browser.about_open;
            let overlay_open = cfg!(target_os = "macos")
                && (browser.menu_open
                    || browser.tab_menu.is_some()
                    || browser.about_open
                    || browser.find_open
                    || browser.quick_links_editor.is_some());
            (active_id, pages, block_input, overlay_open)
        };
        if std::env::var_os("WATERWOLF_DEBUG_WEB").is_some() {
            for view in outputs {
                eprintln!(
                    "[view] id={:?} rect={:?} visible={:?} paint={:?} input={:?}",
                    view.id, view.rect, view.visible, view.egui_paint_areas, view.egui_input_areas
                );
            }
        }
        for (tab_id, page) in pages {
            if Some(tab_id) == active_id && !overlay_open {
                let view_id = page_view_id(tab_id);
                let output = outputs.iter().find(|view| view.id == view_id);
                page.place(ctx, output, block_input);
            } else {
                page.place(ctx, None, true);
            }
        }
    }

    // ── Firefox import ────────────────────────────────────────────────────

    #[cfg(not(target_os = "windows"))]
    pub fn import_active(&self) -> bool {
        false
    }

    #[cfg(not(target_os = "windows"))]
    pub fn maybe_import_firefox(self: &Rc<Self>) {}

    #[cfg(not(target_os = "windows"))]
    pub fn start_firefox_import(self: &Rc<Self>) {
        self.browser.borrow_mut().import_status =
            "Импорт cookies/localStorage из Firefox пока доступен только в Windows-версии".to_owned();
        self.request_repaint();
    }

    #[cfg(not(target_os = "windows"))]
    fn finish_firefox_import(&self) {}

    #[cfg(target_os = "windows")]
    pub fn import_active(&self) -> bool {
        self.import_worker.borrow().is_some()
    }

    #[cfg(target_os = "windows")]
    pub fn maybe_import_firefox(self: &Rc<Self>) {
        if self.import_worker.borrow().is_some() || crate::firefox_import::marker_exists() {
            return;
        }
        self.start_firefox_import();
    }

    #[cfg(target_os = "windows")]
    pub fn start_firefox_import(self: &Rc<Self>) {
        if self.import_worker.borrow().is_some() {
            return;
        }
        let Some(profile) = crate::firefox_import::find_firefox_profile() else {
            self.browser.borrow_mut().import_status = "Профиль Firefox не найден".to_owned();
            return;
        };
        let Some(window) = self.window() else {
            return;
        };
        let settings_snapshot = self.browser.borrow().settings.clone();
        let page = {
            let mut context = self.web_context.borrow_mut();
            Page::new(
                window.as_ref(),
                &mut context,
                "about:blank",
                u64::MAX,
                self.web_queue.clone(),
                self.egui_ctx.clone(),
                &settings_snapshot,
                None,
                self.download_config.clone(),
                false,
            )
        };
        let page = match page {
            Ok(page) => page,
            Err(error) => {
                eprintln!("[import] worker page failed: {error}");
                self.browser.borrow_mut().import_status = "Не удалось запустить импорт".to_owned();
                return;
            },
        };
        let mut marker = crate::firefox_import::ImportMarker {
            source: profile.display().to_string(),
            ..Default::default()
        };
        if let Some(manager) = page.cookie_manager() {
            let stats = crate::firefox_import::import_cookies(&manager, &profile);
            marker.cookies_total = stats.total;
            marker.cookies_imported = stats.imported;
            marker.cookies_partitioned = stats.skipped_partitioned;
            marker.cookies_expired = stats.skipped_expired;
            marker.cookies_fingerprint = stats.skipped_fingerprint;
            marker.cookies_failed = stats.failed + stats.skipped_invalid;
            eprintln!(
                "[import] cookies total={} imported={} partitioned={} expired={} fingerprint={} failed={}",
                stats.total,
                stats.imported,
                stats.skipped_partitioned,
                stats.skipped_expired,
                stats.skipped_fingerprint,
                stats.failed + stats.skipped_invalid
            );
        } else {
            eprintln!("[import] cookie manager unavailable");
        }
        let (entries, ls_stats) = crate::firefox_import::read_local_storage(&profile);
        marker.localstorage_origins = ls_stats.origins;
        marker.localstorage_keys = ls_stats.keys;
        marker.localstorage_skipped = ls_stats.skipped_rows;
        eprintln!(
            "[import] localStorage origins={} keys={} skipped_dirs={} skipped_rows={}",
            ls_stats.origins, ls_stats.keys, ls_stats.skipped_dirs, ls_stats.skipped_rows
        );
        let mut grouped: HashMap<String, Vec<crate::firefox_import::LsEntry>> = HashMap::new();
        for entry in entries {
            grouped.entry(entry.origin.clone()).or_default().push(entry);
        }
        let mut origins: Vec<(String, Vec<crate::firefox_import::LsEntry>)> =
            grouped.into_iter().collect();
        origins.sort_by(|a, b| b.1.len().cmp(&a.1.len()).then_with(|| a.0.cmp(&b.0)));
        let phase = if origins.is_empty() {
            ImportPhase::Done
        } else {
            ImportPhase::Idle
        };
        page.intercept_resources_with_html();
        page.cdp("DOMStorage.enable", "{}", |res, _| {
            if let Err(err) = res {
                eprintln!("[import] DOMStorage.enable failed: {err}");
            }
        });
        self.browser.borrow_mut().import_status = "Импорт из Firefox…".to_owned();
        *self.import_worker.borrow_mut() = Some(ImportWorker {
            page,
            origins,
            current: 0,
            phase,
            pending: Arc::new(AtomicUsize::new(0)),
            errors: Arc::new(AtomicUsize::new(0)),
            marker,
            started: Instant::now(),
            nav_started: Instant::now(),
        });
        self.request_repaint();
    }

    #[cfg(target_os = "windows")]
    fn start_import_origin(worker: &mut ImportWorker) {
        let origin = worker.origins[worker.current].0.clone();
        worker.phase = ImportPhase::Loading;
        worker.nav_started = Instant::now();
        worker.page.load(&format!("{origin}/"));
    }

    #[cfg(target_os = "windows")]
    fn advance_import_origin(worker: &mut ImportWorker) {
        if worker.current + 1 < worker.origins.len() {
            worker.current += 1;
            Self::start_import_origin(worker);
        } else {
            worker.phase = ImportPhase::Done;
        }
    }

    #[cfg(target_os = "windows")]
    fn import_origin_loaded(&self) {
        let mut guard = self.import_worker.borrow_mut();
        let Some(worker) = guard.as_mut() else {
            return;
        };
        if worker.phase != ImportPhase::Loading {
            return;
        }
        let origin = worker.origins[worker.current].0.clone();
        let entries = &worker.origins[worker.current].1;
        worker.pending.store(entries.len(), Ordering::Relaxed);
        worker.phase = ImportPhase::Writing;
        if entries.is_empty() {
            return;
        }
        let pending = worker.pending.clone();
        let errors = worker.errors.clone();
        let ctx = self.egui_ctx.clone();
        for entry in entries {
            let params = serde_json::json!({
                "storageId": {
                    "securityOrigin": origin,
                    "isLocalStorage": true
                },
                "key": entry.key,
                "value": entry.value
            })
            .to_string();
            let p = pending.clone();
            let e = errors.clone();
            let ctx = ctx.clone();
            worker
                .page
                .cdp("DOMStorage.setDOMStorageItem", &params, move |res, _| {
                    if let Err(err) = res {
                        if e.fetch_add(1, Ordering::Relaxed) < 5 {
                            eprintln!("[import] setDOMStorageItem failed: {err}");
                        }
                    }
                    if p.fetch_sub(1, Ordering::Relaxed) == 1 {
                        ctx.request_repaint();
                    }
                });
        }
    }

    #[cfg(target_os = "windows")]
    fn finish_firefox_import(&self) {
        let mut guard = self.import_worker.borrow_mut();
        let Some(worker) = guard.as_mut() else {
            return;
        };
        let elapsed = worker.started.elapsed();
        if elapsed.as_secs() >= 90 {
            worker.phase = ImportPhase::Done;
        } else {
            let phase = worker.phase;
            match phase {
                ImportPhase::Idle => {
                    if worker.started.elapsed().as_millis() >= 300 {
                        Self::start_import_origin(worker);
                    }
                },
                ImportPhase::Loading => {
                    if worker.nav_started.elapsed().as_millis() >= 4000 {
                        worker.errors.fetch_add(1, Ordering::Relaxed);
                        Self::advance_import_origin(worker);
                    }
                },
                ImportPhase::Writing => {
                    if worker.pending.load(Ordering::Relaxed) == 0 {
                        Self::advance_import_origin(worker);
                    }
                },
                ImportPhase::Done => {},
            }
        }
        if worker.phase != ImportPhase::Done {
            self.egui_ctx.request_repaint();
            return;
        }
        let worker = guard.take().expect("import worker present");
        drop(guard);
        let left = worker.pending.load(Ordering::Relaxed);
        let errors = worker.errors.load(Ordering::Relaxed);
        let mut marker = worker.marker.clone();
        marker.imported_at = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        crate::firefox_import::write_marker(&marker);
        eprintln!(
            "[import] finished in {} ms pending={left} errors={errors} cookies={}/{} ls_origins={} ls_keys={}",
            worker.started.elapsed().as_millis(),
            marker.cookies_imported,
            marker.cookies_total,
            marker.localstorage_origins,
            marker.localstorage_keys
        );
        self.browser.borrow_mut().import_status = format!(
            "Импортировано из Firefox: cookies {} из {}, ключей localStorage {}",
            marker.cookies_imported, marker.cookies_total, marker.localstorage_keys
        );
        drop(worker);
        self.request_repaint();
    }

    pub fn maintenance(self: &Rc<Self>) {
        self.finish_firefox_import();
        let drop_clear = self
            .clear_worker
            .borrow()
            .as_ref()
            .is_some_and(|(_, started)| started.elapsed().as_secs() >= 8);
        if drop_clear {
            self.clear_worker.borrow_mut().take();
        }
        let now = Instant::now();
        let suspend: Vec<Rc<Page>> = {
            let browser = self.browser.borrow();
            browser
                .tabs
                .iter()
                .enumerate()
                .filter(|(index, tab)| {
                    *index != browser.active
                        && tab.webview.is_some()
                        && now.duration_since(tab.last_active).as_secs() >= IDLE_SUSPEND_SECS
                })
                .filter_map(|(_, tab)| tab.webview.clone())
                .collect()
        };
        for page in suspend {
            page.suspend();
        }
        if self.auto_unload_tabs() {
            self.trim_memory();
        }
        let (auto_update, auto_filter, update_checking, filter_checking) = {
            let browser = self.browser.borrow();
            (
                browser.settings.update_check_enabled,
                cfg!(target_os = "windows") && browser.settings.adblock_enabled,
                browser.update_checking,
                browser.filter_checking,
            )
        };
        let now = crate::timeutil::now_unix();
        let (last_update, last_filter) = {
            let browser = self.browser.borrow();
            (
                browser.settings.last_update_check,
                browser.settings.last_filter_update,
            )
        };
        if auto_update && !update_checking && now.saturating_sub(last_update) >= 24 * 3600 {
            self.start_update_check();
        }
        if auto_filter && !filter_checking && (last_filter == 0 || now.saturating_sub(last_filter) >= 7 * 24 * 3600) {
            self.start_filter_update();
        }
    }

    pub fn start_update_check(self: &Rc<Self>) {
        {
            let mut browser = self.browser.borrow_mut();
            if browser.update_checking {
                return;
            }
            browser.update_checking = true;
            browser.update_status = "Проверка обновлений…".to_owned();
        }
        self.request_repaint();
        let queue = self.web_queue.clone();
        let ctx = self.egui_ctx.clone();
        std::thread::spawn(move || {
            let result = crate::updater::check_latest();
            crate::webview::push(&queue, WebEvent::UpdateChecked(result), &ctx);
        });
    }

    pub fn start_filter_update(self: &Rc<Self>) {
        {
            let mut browser = self.browser.borrow_mut();
            if browser.filter_checking {
                return;
            }
            browser.filter_checking = true;
            browser.filter_status = "Обновление списков EasyList/EasyPrivacy…".to_owned();
        }
        self.request_repaint();
        let queue = self.web_queue.clone();
        let ctx = self.egui_ctx.clone();
        std::thread::spawn(move || {
            let result = crate::adblock::update_filter_lists();
            crate::webview::push(&queue, WebEvent::FilterUpdated(result), &ctx);
        });
    }

    fn downloads_dir(&self) -> std::path::PathBuf {
        let browser = self.browser.borrow();
        let folder = browser.settings.download_folder.trim();
        if !folder.is_empty() {
            return std::path::PathBuf::from(folder);
        }
        drop(browser);
        crate::filedialog::downloads_dir()
    }

    fn safe_file_stem(&self, fallback: &str) -> String {
        let browser = self.browser.borrow();
        let raw = browser
            .active_tab()
            .map(|tab| {
                let host = tab
                    .url
                    .as_ref()
                    .and_then(|url| url.host_str())
                    .unwrap_or("");
                if !host.is_empty() {
                    host.trim_start_matches("www.").to_owned()
                } else if !tab.title.is_empty() {
                    tab.title.clone()
                } else {
                    fallback.to_owned()
                }
            })
            .unwrap_or_else(|| fallback.to_owned());
        let cleaned: String = raw
            .chars()
            .map(|ch| {
                if ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_' | '.') {
                    ch
                } else if ch.is_alphanumeric() {
                    ch
                } else {
                    '_'
                }
            })
            .take(60)
            .collect();
        let cleaned = cleaned.trim_matches('_').to_owned();
        if cleaned.is_empty() { fallback.to_owned() } else { cleaned }
    }

    fn direct_download(self: &Rc<Self>, url: &str, filename: &str) -> Option<std::path::PathBuf> {
        let parsed = Url::parse(url).ok()?;
        if parsed.scheme() != "http" && parsed.scheme() != "https" {
            return None;
        }
        let dir = self.downloads_dir();
        let _ = std::fs::create_dir_all(&dir);
        let mut path = dir.join(filename);
        if path.exists() {
            let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("file").to_owned();
            let ext = path.extension().and_then(|s| s.to_str()).unwrap_or("").to_owned();
            for index in 1..1000 {
                let candidate = if ext.is_empty() {
                    dir.join(format!("{stem} ({index})"))
                } else {
                    dir.join(format!("{stem} ({index}).{ext}"))
                };
                if !candidate.exists() {
                    path = candidate;
                    break;
                }
            }
        }
        let path_text = path.to_string_lossy().into_owned();
        let wake = self.browser.borrow().wake.clone();
        let handle = crate::download::spawn_download(url, path.clone(), wake);
        {
            let mut browser = self.browser.borrow_mut();
            let id = browser
                .store
                .add_download(url, filename, &path_text, crate::timeutil::now_unix());
            browser.downloads_active.insert(id, handle);
        }
        self.request_repaint();
        Some(path)
    }

    pub fn open_url_new_tab(self: &Rc<Self>, url: &str) {
        let Ok(url) = Url::parse(url) else {
            return;
        };
        self.new_tab();
        let index = self.browser.borrow().active;
        self.navigate_index(index, url);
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
        self.request_repaint();
        id
    }

    pub fn new_private_tab(self: &Rc<Self>) -> u64 {
        let id = {
            let mut browser = self.browser.borrow_mut();
            let id = browser.next_id;
            browser.next_id += 1;
            let mut tab = Tab::new(id);
            tab.private = true;
            browser.tabs.push(tab);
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
        self.request_repaint();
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
        self.request_repaint();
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
        self.request_repaint();
    }

    /// Propagate active/background state and keyboard focus to WebView2 pages.
    pub fn sync_tabs(&self) {
        let (active_index, pages, want_page, active_page_id) = {
            let browser = self.browser.borrow();
            let active_index = browser.active;
            let active_page_id = browser
                .active_tab()
                .and_then(|tab| tab.webview.as_ref())
                .map(|page| page.tab_id);
            let chrome_wants_keys = browser.menu_open
                || browser.tab_menu.is_some()
                || browser.about_open
                || browser.find_open
                || browser.address_editing
                || browser.focus_address_requested;
            let want_page = browser.window_focused
                && browser.webview_focused
                && !chrome_wants_keys
                && active_page_id.is_some();
            let pages: Vec<(usize, Rc<Page>)> = browser
                .tabs
                .iter()
                .enumerate()
                .filter_map(|(index, tab)| tab.webview.as_ref().map(|page| (index, page.clone())))
                .collect();
            (active_index, pages, want_page, active_page_id)
        };
        for (index, page) in &pages {
            let active = *index == active_index;
            page.set_background(!active);
            if active && want_page {
                if self.focus_target.get() != Some(page.tab_id) {
                    page.focus_webview();
                    self.focus_target.set(Some(page.tab_id));
                }
            }
        }
        if !want_page {
            if self.focus_target.get().is_some() {
                self.focus_chrome();
            }
        } else if active_page_id.is_some() {
            self.browser.borrow_mut().surrender_focus = true;
        }
    }

    /// Force keyboard focus to follow the current chrome/page state (used
    /// when the window gains activation).
    pub fn resync_focus(&self) {
        self.focus_target.set(None);
        self.sync_tabs();
    }

    // ── Tab management ────────────────────────────────────────────────────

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
        self.request_repaint();
    }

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
            self.request_repaint();
        }
    }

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
        profile_dir().join("session.json")
    }

    pub fn save_session(&self) {
        let browser = self.browser.borrow();
        let mut tabs: Vec<SessionTab> = Vec::new();
        let mut active = 0usize;
        for (index, tab) in browser.tabs.iter().enumerate() {
            if index == browser.active {
                active = tabs.len();
            }
            if tab.private {
                continue;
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
        self.request_repaint();
    }

    // ── Memory management ─────────────────────────────────────────────────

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
            tab.webview.take()
        };
        crate::app::trace_timing("tab unloaded");
        drop(dropped);
        self.request_repaint();
    }

    pub fn auto_unload_tabs(self: &Rc<Self>) -> bool {
        let budget_mb: u64 = std::env::var("WATERWOLF_MEMORY_BUDGET_MB")
            .ok()
            .and_then(|value| value.parse().ok())
            .unwrap_or_else(|| self.browser.borrow().settings.memory_budget_mb as u64);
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
            unsafe {
                SetProcessWorkingSetSize(GetCurrentProcess(), usize::MAX, usize::MAX);
            }
            crate::app::trace_timing("working set trimmed");
        }
    }

    // ── WebView lifecycle ─────────────────────────────────────────────────

    pub fn create_webview_for_tab(self: &Rc<Self>, index: usize, url: Url) {
        if url.scheme() == "waterwolf" {
            self.open_internal_page(index, url);
            return;
        }
        let Some(window) = self.window() else {
            return;
        };
        let tab_id = match self.browser.borrow().tabs.get(index) {
            Some(tab) => tab.id,
            None => return,
        };
        let (settings_snapshot, default_zoom) = {
            let browser = self.browser.borrow();
            (
                browser.settings.clone(),
                browser.settings.default_zoom,
            )
        };
        crate::app::trace_timing("webview create start");
        let is_private = self
            .browser
            .borrow()
            .tabs
            .get(index)
            .is_some_and(|tab| tab.private);
        let page_result = if is_private {
            if self.private_context.borrow().is_none() {
                let dir = profile_dir().join("WebView2-Private");
                *self.private_context.borrow_mut() = Some(wry::WebContext::new(Some(dir)));
            }
            let mut context = self.private_context.borrow_mut();
            let context = context.as_mut().expect("private context");
            Page::new(
                window.as_ref(),
                context,
                url.as_str(),
                tab_id,
                self.web_queue.clone(),
                self.egui_ctx.clone(),
                &settings_snapshot,
                None,
                self.download_config.clone(),
                true,
            )
        } else {
            let mut context = self.web_context.borrow_mut();
            let environment = self.web_environment.borrow().clone();
            Page::new(
                window.as_ref(),
                &mut context,
                url.as_str(),
                tab_id,
                self.web_queue.clone(),
                self.egui_ctx.clone(),
                &settings_snapshot,
                environment.as_ref(),
                self.download_config.clone(),
                false,
            )
        };
        match page_result {
            Ok(page) => {
                #[cfg(target_os = "windows")]
                if self.web_environment.borrow().is_none() {
                    *self.web_environment.borrow_mut() =
                        Some(wry::WebViewExtWindows::environment(&page.webview));
                }
                let saved_zoom = {
                    let mut browser = self.browser.borrow_mut();
                    let saved = browser
                        .tabs
                        .get(index)
                        .map(|tab| tab.zoom)
                        .unwrap_or(1.0);
                    if let Some(tab) = browser.tabs.get_mut(index) {
                        tab.webview = Some(page.clone());
                        tab.url = Some(url.clone());
                        tab.title.clear();
                        tab.load_status = LoadStatus::Started;
                        tab.can_go_back = false;
                        tab.can_go_forward = false;
                        tab.favicon = None;
                        tab.favicon_pending = None;
                        tab.favicon_dirty = false;
                        tab.status_text = None;
                        tab.shown = false;
                        tab.zoom = 1.0;
                        tab.unloaded = false;
                        tab.error = None;
                        tab.last_active = Instant::now();
                        browser.session_dirty = true;
                    }
                    if browser.active == index {
                        browser.webview_focused = true;
                        browser.focus_start_search = false;
                        browser.newtab_query.clear();
                        browser.address = display_url(&url);
                        browser.address_editing = false;
                        browser.focus_address_requested = false;
                    }
                    saved
                };
                let target_zoom = if (saved_zoom - 1.0).abs() < 0.001 {
                    default_zoom
                } else {
                    saved_zoom
                };
                if (target_zoom - 1.0).abs() > f32::EPSILON {
                    page.set_zoom(target_zoom);
                    if let Some(tab) = self.browser.borrow_mut().tabs.get_mut(index) {
                        tab.zoom = target_zoom;
                    }
                }
                self.sync_tabs();
                self.update_window_title();
                self.request_repaint();
            },
            Err(error) => {
                eprintln!("waterwolf: failed to create WebView2 page: {error}");
                crate::app::trace_timing("webview create failed");
                let mut browser = self.browser.borrow_mut();
                if let Some(tab) = browser.tabs.get_mut(index) {
                    tab.url = Some(url);
                    tab.title = "Ошибка WebView2".to_owned();
                    tab.load_status = LoadStatus::Complete;
                    tab.error = Some(error.to_string());
                    tab.unloaded = false;
                }
                drop(browser);
                self.update_window_title();
                self.request_repaint();
            },
        }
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
        if let Some(page) = existing {
            page.load(url.as_str());
            {
                let mut browser = self.browser.borrow_mut();
                if let Some(tab) = browser.tabs.get_mut(index) {
                    tab.url = Some(url.clone());
                    tab.load_status = LoadStatus::Started;
                    tab.error = None;
                    tab.unloaded = false;
                    tab.last_active = Instant::now();
                }
                if browser.active == index {
                    browser.address = display_url(&url);
                    browser.address_editing = false;
                    browser.webview_focused = true;
                    browser.focus_start_search = false;
                    browser.newtab_query.clear();
                }
                browser.menu_open = false;
                browser.session_dirty = true;
            }
            self.sync_tabs();
            self.update_window_title();
            self.request_repaint();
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
            Some("passwords") => "Пароли",
            Some("memory") => "Память",
            _ => "Waterwolf",
        }
    }

    fn open_internal_page(self: &Rc<Self>, index: usize, url: Url) {
        let mut browser = self.browser.borrow_mut();
        if let Some(tab) = browser.tabs.get_mut(index) {
            tab.webview = None;
            tab.unloaded = false;
            tab.shown = false;
            tab.url = Some(url.clone());
            tab.title = Self::internal_page_title(&url).to_owned();
            tab.load_status = LoadStatus::Complete;
            tab.can_go_back = false;
            tab.can_go_forward = false;
            tab.favicon = None;
            tab.favicon_pending = None;
            tab.favicon_dirty = false;
            tab.status_text = None;
            tab.animating = false;
            tab.error = None;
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
            if url.host_str() == Some("passwords") {
                browser.password_status.clear();
                browser.password_host_input.clear();
                browser.password_user_input.clear();
                browser.password_pass_input.clear();
            }
            if url.host_str() == Some("settings") {
                browser.custom_rules_input = crate::adblock::custom_rules_text();
                browser.settings_home_input = browser.settings.homepage.clone();
                browser.settings_download_input = browser.settings.download_folder.clone();
                browser.settings_status.clear();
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
        self.request_repaint();
    }

    fn open_internal(self: &Rc<Self>, page: &str) {
        let Ok(url) = Url::parse(&format!("waterwolf://{page}")) else {
            return;
        };
        let index = self.browser.borrow().active;
        self.navigate_index(index, url);
    }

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
                tab.unloaded = false;
                tab.shown = false;
                tab.url = None;
                tab.title.clear();
                tab.load_status = LoadStatus::Complete;
                tab.can_go_back = false;
                tab.can_go_forward = false;
                tab.favicon = None;
                tab.favicon_pending = None;
                tab.favicon_dirty = false;
                tab.status_text = None;
                tab.animating = false;
                tab.zoom = 1.0;
                tab.error = None;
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
        self.request_repaint();
    }

    pub fn start_download(self: &Rc<Self>, url: &str) {
        let Some(url) = url::Url::parse(url).ok() else {
            return;
        };
        if url.scheme() != "http" && url.scheme() != "https" {
            return;
        }
        let Some(window) = self.window() else {
            return;
        };
        let url_text = url.as_str().to_owned();
        let suggested = crate::download::suggested_filename(&url_text);
        let Some(path) = crate::filedialog::pick_save_path(window.as_ref(), &suggested) else {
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
        self.request_repaint();
    }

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

    pub fn enter_fullscreen(&self) {
        if self.is_fullscreen() {
            return;
        }
        let maximized = self.is_maximized();
        self.fullscreen_restore_maximized.set(maximized);
        if maximized {
            self.egui_ctx
                .send_viewport_cmd(egui::ViewportCommand::Maximized(false));
        }
        self.egui_ctx
            .send_viewport_cmd(egui::ViewportCommand::Fullscreen(true));
        self.fullscreen.set(true);
    }

    pub fn exit_fullscreen(&self) {
        if !self.fullscreen.get() {
            return;
        }
        self.egui_ctx
            .send_viewport_cmd(egui::ViewportCommand::Fullscreen(false));
        if self.fullscreen_restore_maximized.replace(false) {
            self.egui_ctx
                .send_viewport_cmd(egui::ViewportCommand::Maximized(true));
        }
        self.fullscreen.set(false);
    }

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
        self.request_repaint();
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
        self.focus_chrome();
        self.request_repaint();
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
        if let Some(page) = self.active_page() {
            page.eval("window.__wwClearFind && window.__wwClearFind()");
        }
        self.sync_tabs();
        self.request_repaint();
    }

    fn run_find(self: &Rc<Self>, query: &str, dir: i32) {
        {
            let mut browser = self.browser.borrow_mut();
            if !browser.find_open {
                return;
            }
            browser.find_sent_query = query.to_owned();
        }
        let Some(page) = self.active_page() else {
            return;
        };
        let Ok(quoted) = serde_json::to_string(query) else {
            return;
        };
        let script = format!("window.__wwFind ? window.__wwFind({quoted}, {dir}) : '0/0'");
        page.eval_find(&script, self.web_queue.clone(), self.egui_ctx.clone());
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
        self.request_repaint();
    }

    pub fn go_back(self: &Rc<Self>) {
        if let Some(page) = self.active_page() {
            if page.can_go_back() {
                page.go_back();
                self.focus_webview_after_navigation();
            }
        }
    }

    pub fn go_forward(self: &Rc<Self>) {
        if let Some(page) = self.active_page() {
            if page.can_go_forward() {
                page.go_forward();
                self.focus_webview_after_navigation();
            }
        }
    }

    pub fn reload(self: &Rc<Self>) {
        if let Some(page) = self.active_page() {
            page.reload();
            self.focus_webview_after_navigation();
        }
    }

    pub fn stop(self: &Rc<Self>) {
        if let Some(page) = self.active_page() {
            page.stop();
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

    pub fn active_page(&self) -> Option<Rc<Page>> {
        self.browser
            .borrow()
            .active_tab()
            .and_then(|tab| tab.webview.clone())
    }

    pub fn zoom(self: &Rc<Self>, factor: Option<f32>) {
        let Some(page) = self.active_page() else {
            return;
        };
        let new_zoom = match factor {
            Some(factor) => (page.zoom.get() as f32 * factor).clamp(ZOOM_MIN, ZOOM_MAX),
            None => self.browser.borrow().settings.default_zoom.clamp(ZOOM_MIN, ZOOM_MAX),
        };
        page.set_zoom(new_zoom);
        {
            let mut browser = self.browser.borrow_mut();
            if let Some(tab) = browser.active_tab_mut() {
                tab.zoom = new_zoom;
            }
        }
        self.request_repaint();
    }

    fn apply_page_prefs_to(&self, page: &Rc<Page>) {
        let (volume, open_new, settings) = {
            let browser = self.browser.borrow();
            (
                browser.settings.volume,
                browser.settings.open_new_in_current,
                browser.settings.clone(),
            )
        };
        page.apply_settings(&settings);
        let script = format!(
            "window.__wwOpenNewInCurrent = {open_new}; \
             if (window.__wwSetVolume) window.__wwSetVolume({volume:.3});"
        );
        page.eval(&script);
    }

    fn apply_page_prefs_all(&self) {
        let (volume, open_new, settings, pages) = {
            let browser = self.browser.borrow();
            (
                browser.settings.volume,
                browser.settings.open_new_in_current,
                browser.settings.clone(),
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
        for page in pages {
            page.apply_settings(&settings);
            page.eval(&script);
        }
    }

    pub fn clear_site_data(self: &Rc<Self>) {
        if let Some(page) = self.active_page() {
            page.clear_site_data(self.web_queue.clone(), self.egui_ctx.clone());
            self.browser.borrow_mut().settings_status = "Очистка данных сайтов…".to_owned();
            self.request_repaint();
            return;
        }
        if self.clear_worker.borrow().is_some() {
            return;
        }
        let Some(window) = self.window() else {
            return;
        };
        let settings_snapshot = self.browser.borrow().settings.clone();
        let page = {
            let mut context = self.web_context.borrow_mut();
            Page::new(
                window.as_ref(),
                &mut context,
                "about:blank",
                u64::MAX,
                self.web_queue.clone(),
                self.egui_ctx.clone(),
                &settings_snapshot,
                None,
                self.download_config.clone(),
                false,
            )
        };
        if let Ok(page) = page {
            page.clear_site_data(self.web_queue.clone(), self.egui_ctx.clone());
            *self.clear_worker.borrow_mut() = Some((page, Instant::now()));
            self.browser.borrow_mut().settings_status = "Очистка данных сайтов…".to_owned();
            self.request_repaint();
        }
    }

    #[cfg(target_os = "macos")]
    pub fn clear_browsing_data_now(&self) {
        let pages: Vec<Rc<Page>> = self
            .browser
            .borrow()
            .tabs
            .iter()
            .filter_map(|tab| tab.webview.clone())
            .collect();
        for page in pages {
            page.clear_browsing_data_sync();
        }
    }

    // ── Actions ───────────────────────────────────────────────────────────

    pub fn perform(self: &Rc<Self>, action: Action) {
        match action {
            Action::NewTab => {
                self.new_tab();
            },
            Action::NewPrivateTab => {
                self.new_private_tab();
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
                    self.browser.borrow().tabs.len().saturating_sub(1)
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
                self.focus_chrome();
                self.request_repaint();
            },
            Action::FocusWebview => {
                {
                    let mut browser = self.browser.borrow_mut();
                    browser.webview_focused = true;
                    browser.address_editing = false;
                    browser.focus_address_requested = false;
                }
                self.sync_tabs();
                self.request_repaint();
            },
            Action::ToggleMenu => {
                let mut browser = self.browser.borrow_mut();
                browser.menu_open = !browser.menu_open;
                browser.tab_menu = None;
                drop(browser);
                self.request_repaint();
            },
            Action::CloseMenu => {
                let mut browser = self.browser.borrow_mut();
                browser.menu_open = false;
                browser.tab_menu = None;
                drop(browser);
                self.request_repaint();
            },
            Action::OpenAbout => {
                {
                    let mut browser = self.browser.borrow_mut();
                    browser.menu_open = false;
                    browser.about_open = true;
                }
                self.request_repaint();
            },
            Action::CloseAbout => {
                self.browser.borrow_mut().about_open = false;
                self.request_repaint();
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
                self.request_repaint();
            },
            Action::SetHomepage(homepage) => {
                self.browser.borrow_mut().settings.set_homepage(&homepage);
                self.request_repaint();
            },
            Action::OpenQuickLinksEditor => {
                let mut browser = self.browser.borrow_mut();
                let links = browser.store.quick_links.clone();
                browser.menu_open = false;
                browser.tab_menu = None;
                browser.quick_links_editor = Some(crate::ui::QuickLinksEditor::new(&links));
                browser.surrender_focus = true;
                browser.webview_focused = false;
                drop(browser);
                self.request_repaint();
            },
            Action::CloseQuickLinksEditor => {
                self.browser.borrow_mut().quick_links_editor = None;
                self.request_repaint();
            },
            Action::SaveQuickLinks(links) => {
                let mut browser = self.browser.borrow_mut();
                browser.store.set_quick_links(links);
                browser.store.save_if_dirty();
                browser.quick_links_editor = None;
                drop(browser);
                self.request_repaint();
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
                self.request_repaint();
            },
            Action::SetVerticalTabs(enabled) => {
                self.browser
                    .borrow_mut()
                    .settings
                    .set_vertical_tabs(enabled);
                self.request_repaint();
            },
            Action::ToggleVerticalTabs => {
                let enabled = !self.browser.borrow().settings.vertical_tabs;
                self.browser
                    .borrow_mut()
                    .settings
                    .set_vertical_tabs(enabled);
                self.request_repaint();
            },
            Action::SetOpenNewInCurrent(enabled) => {
                self.browser
                    .borrow_mut()
                    .settings
                    .set_open_new_in_current(enabled);
                self.apply_page_prefs_all();
                self.request_repaint();
            },
            Action::ImportFirefox => {
                #[cfg(target_os = "windows")]
                let _ = std::fs::remove_file(crate::firefox_import::marker_path());
                self.start_firefox_import();
            },
            Action::SetRestoreSession(enabled) => {
                self.browser
                    .borrow_mut()
                    .settings
                    .set_restore_session(enabled);
                self.request_repaint();
            },
            Action::SetDefaultZoom(zoom) => {
                let mut browser = self.browser.borrow_mut();
                browser.settings.set_default_zoom(zoom);
                let zoom = browser.settings.default_zoom;
                drop(browser);
                if let Some(page) = self.active_page() {
                    page.set_zoom(zoom);
                    if let Some(tab) = self.browser.borrow_mut().active_tab_mut() {
                        tab.zoom = zoom;
                    }
                }
                self.request_repaint();
            },
            Action::SetJavascriptEnabled(enabled) => {
                self.browser
                    .borrow_mut()
                    .settings
                    .set_javascript_enabled(enabled);
                self.apply_page_prefs_all();
                self.request_repaint();
            },
            Action::SetContextMenuEnabled(enabled) => {
                self.browser
                    .borrow_mut()
                    .settings
                    .set_context_menu_enabled(enabled);
                self.apply_page_prefs_all();
                self.request_repaint();
            },
            Action::SetAutofillEnabled(enabled) => {
                self.browser
                    .borrow_mut()
                    .settings
                    .set_autofill_enabled(enabled);
                self.apply_page_prefs_all();
                self.request_repaint();
            },
            Action::SetPasswordSave(enabled) => {
                self.browser
                    .borrow_mut()
                    .settings
                    .set_password_save(enabled);
                self.apply_page_prefs_all();
                self.request_repaint();
            },
            Action::SetTrackingPrevention(level) => {
                self.browser
                    .borrow_mut()
                    .settings
                    .set_tracking_prevention(level);
                self.apply_page_prefs_all();
                self.request_repaint();
            },
            Action::SetAdblockEnabled(enabled) => {
                self.browser
                    .borrow_mut()
                    .settings
                    .set_adblock_enabled(enabled);
                self.apply_page_prefs_all();
                self.request_repaint();
            },
            Action::SetDownloadFolder(folder) => {
                {
                    let mut browser = self.browser.borrow_mut();
                    browser.settings.set_download_folder(&folder);
                    browser.settings_download_input =
                        browser.settings.download_folder.clone();
                    let mut config = self
                        .download_config
                        .lock()
                        .unwrap_or_else(|err| err.into_inner());
                    config.folder = browser.settings.download_folder.clone();
                }
                self.apply_page_prefs_all();
                self.request_repaint();
            },
            Action::SetAskWhereToSave(enabled) => {
                {
                    let mut browser = self.browser.borrow_mut();
                    browser.settings.set_ask_where_to_save(enabled);
                    let mut config = self
                        .download_config
                        .lock()
                        .unwrap_or_else(|err| err.into_inner());
                    config.ask_where = enabled;
                }
                self.request_repaint();
            },
            Action::SetClearOnExit(enabled) => {
                self.browser
                    .borrow_mut()
                    .settings
                    .set_clear_on_exit(enabled);
                self.request_repaint();
            },
            Action::SetMemoryBudget(mb) => {
                self.browser
                    .borrow_mut()
                    .settings
                    .set_memory_budget(mb);
                self.request_repaint();
            },
            Action::ClearSiteData => self.clear_site_data(),
            Action::ClearHistory => {
                self.browser.borrow_mut().store.clear_history();
                self.request_repaint();
            },
            Action::OpenPasswords => self.open_internal("passwords"),
            Action::OpenMemoryPage => self.open_internal("memory"),
            Action::AddPassword {
                host,
                username,
                password,
            } => {
                let mut browser = self.browser.borrow_mut();
                if browser.passwords.add_or_update(&host, &username, &password) {
                    browser.password_status = format!(
                        "Пароль для {} сохранён (зашифрован DPAPI)",
                        crate::passwords::normalize_host(&host)
                    );
                    browser.password_host_input.clear();
                    browser.password_user_input.clear();
                    browser.password_pass_input.clear();
                } else {
                    browser.password_status =
                        "Укажите сайт и пароль (или такая запись уже есть)".to_owned();
                }
                drop(browser);
                self.request_repaint();
            },
            Action::RemovePassword(id) => {
                {
                    let mut browser = self.browser.borrow_mut();
                    browser.passwords.remove(&id);
                    browser.password_status = "Запись удалена".to_owned();
                }
                self.request_repaint();
            },
            Action::SetLightTheme(light) => {
                self.browser.borrow_mut().settings.set_light_theme(light);
                crate::theme::set_light(light);
                crate::theme::configure(&self.egui_ctx);
                self.request_repaint();
            },
            Action::SetPageFont(font) => {
                self.browser.borrow_mut().settings.set_page_font(&font);
                self.apply_page_prefs_all();
                self.request_repaint();
            },
            Action::SetPageFontSize(size) => {
                self.browser.borrow_mut().settings.set_page_font_size(size);
                self.apply_page_prefs_all();
                self.request_repaint();
            },
            Action::SetPageLanguage(language) => {
                self.browser.borrow_mut().settings.set_page_language(&language);
                self.apply_page_prefs_all();
                self.request_repaint();
            },
            Action::SetForceDarkMode(enabled) => {
                self.browser.borrow_mut().settings.set_force_dark_mode(enabled);
                self.apply_page_prefs_all();
                self.request_repaint();
            },
            Action::SetSpellcheckEnabled(enabled) => {
                self.browser.borrow_mut().settings.set_spellcheck_enabled(enabled);
                self.apply_page_prefs_all();
                self.request_repaint();
            },
            Action::SetHistoryRetention(days) => {
                let mut browser = self.browser.borrow_mut();
                browser.settings.set_history_retention_days(days);
                let days = browser.settings.history_retention_days;
                let removed = browser.store.prune_history(days);
                browser.store.save_if_dirty();
                browser.settings_status = if days == 0 {
                    "История будет храниться бессрочно".to_owned()
                } else {
                    format!("Удалено старых записей истории: {removed}; срок хранения — {days} дн.")
                };
                drop(browser);
                self.request_repaint();
            },
            Action::SetClearHistoryOnExit(enabled) => {
                self.browser.borrow_mut().settings.set_clear_history_on_exit(enabled);
                self.request_repaint();
            },
            Action::SetPasswordManagerEnabled(enabled) => {
                self.browser.borrow_mut().settings.set_password_manager_enabled(enabled);
                self.apply_page_prefs_all();
                self.request_repaint();
            },
            Action::SetAdblockCosmeticEnabled(enabled) => {
                self.browser.borrow_mut().settings.set_adblock_cosmetic_enabled(enabled);
                self.apply_page_prefs_all();
                self.request_repaint();
            },
            Action::SetUserScriptsEnabled(enabled) => {
                self.browser.borrow_mut().settings.set_user_scripts_enabled(enabled);
                self.apply_page_prefs_all();
                self.request_repaint();
            },
            Action::SetUpdateCheckEnabled(enabled) => {
                self.browser.borrow_mut().settings.set_update_check_enabled(enabled);
                self.request_repaint();
            },
            Action::SaveCustomRules(text) => {
                let result = crate::adblock::save_custom_rules(&text);
                let mut browser = self.browser.borrow_mut();
                browser.custom_rules_input = text;
                match result {
                    Ok(()) => {
                        let (domains, _, cosmetic) = crate::adblock::custom_rule_counts();
                        browser.filter_status = format!(
                            "Свои правила сохранены: доменов {domains}, косметических правил {cosmetic}"
                        );
                    },
                    Err(err) => browser.filter_status = err,
                }
                drop(browser);
                self.apply_page_prefs_all();
                self.request_repaint();
            },
            Action::UpdateFilterLists => self.start_filter_update(),
            Action::ReloadUserScripts => {
                self.apply_page_prefs_all();
                let count = crate::userscripts::load_scripts().len();
                let mut browser = self.browser.borrow_mut();
                browser.notice = format!("Пользовательских скриптов загружено: {count}");
                browser.notice_until = Some(Instant::now() + std::time::Duration::from_secs(4));
                drop(browser);
                self.request_repaint();
            },
            Action::OpenUserScriptsFolder => {
                let dir = crate::userscripts::dir();
                crate::filedialog::open_path(&dir.to_string_lossy());
            },
            Action::OpenDevTools => {
                if let Some(page) = self.active_page() {
                    page.open_devtools();
                }
            },
            Action::PrintPage => {
                if let Some(page) = self.active_page() {
                    page.print_page();
                }
            },
            Action::SavePdf => {
                let Some(page) = self.active_page() else {
                    return;
                };
                let dir = self.downloads_dir();
                let _ = std::fs::create_dir_all(&dir);
                let stamp = crate::timeutil::now_unix();
                let stem = self.safe_file_stem("page");
                let path = dir.join(format!("{stem}-{stamp}.pdf"));
                page.print_to_pdf(
                    &path.to_string_lossy(),
                    self.web_queue.clone(),
                    self.egui_ctx.clone(),
                );
            },
            Action::ScreenshotPage => {
                let Some(page) = self.active_page() else {
                    return;
                };
                let dir = self.downloads_dir();
                let _ = std::fs::create_dir_all(&dir);
                let stamp = crate::timeutil::now_unix();
                let stem = self.safe_file_stem("page");
                let path = dir.join(format!("{stem}-{stamp}.png"));
                page.capture_screenshot(
                    &path.to_string_lossy(),
                    self.web_queue.clone(),
                    self.egui_ctx.clone(),
                );
            },
            Action::CheckUpdates => self.start_update_check(),
            Action::DownloadUpdate => {
                let info = self.browser.borrow().update_info.clone();
                if let Some(info) = info {
                    if let Some(url) = info.installer_url {
                        let name = info
                            .installer_name
                            .unwrap_or_else(|| "Waterwolf-Setup.exe".to_owned());
                        if let Some(path) = self.direct_download(&url, &name) {
                            let mut browser = self.browser.borrow_mut();
                            browser.update_status = format!(
                                "Установщик скачивается в {}",
                                path.to_string_lossy()
                            );
                        }
                    }
                }
            },
            Action::OpenReleasePage => {
                let url = self
                    .browser
                    .borrow()
                    .update_info
                    .as_ref()
                    .map(|info| info.url.clone());
                if let Some(url) = url {
                    self.open_url_new_tab(&url);
                }
            },
            Action::RemoveBookmark(url) => {
                self.browser.borrow_mut().store.remove_bookmark(&url);
                self.request_repaint();
            },
            Action::RemoveHistoryEntry(url) => {
                self.browser.borrow_mut().store.remove_history_entry(&url);
                self.request_repaint();
            },
            Action::OpenDownloads => self.open_internal("downloads"),
            Action::SaveLink(url) | Action::SaveImage(url) => {
                self.browser.borrow_mut().pending_save = Some(url);
                self.request_repaint();
            },
            Action::CancelDownload(id) => {
                let legacy = self.browser.borrow().downloads_active.get(&id).cloned();
                if let Some(handle) = legacy {
                    handle.cancel();
                } else {
                    let (url, pages) = {
                        let mut browser = self.browser.borrow_mut();
                        let url = browser
                            .store
                            .downloads
                            .iter()
                            .find(|entry| entry.id == id)
                            .map(|entry| entry.url.clone());
                        if let Some(entry) = browser.store.download_mut(id) {
                            if entry.state == "active" {
                                entry.state = "cancelled".to_owned();
                                entry.finished = crate::timeutil::now_unix();
                            }
                        }
                        browser.store.mark_downloads_dirty();
                        let pages: Vec<Rc<Page>> = browser
                            .tabs
                            .iter()
                            .filter_map(|tab| tab.webview.clone())
                            .collect();
                        (url, pages)
                    };
                    if let Some(url) = url {
                        for page in pages {
                            page.cancel_download(&url);
                        }
                    }
                    self.request_repaint();
                }
            },
            Action::RemoveDownload(id) => {
                let handle = self.browser.borrow_mut().downloads_active.remove(&id);
                if let Some(handle) = handle {
                    handle.cancel();
                }
                self.browser.borrow_mut().store.remove_download(id);
                self.request_repaint();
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
            Action::ToggleFullscreen => {
                if self.is_fullscreen() {
                    self.exit_fullscreen();
                } else {
                    self.enter_fullscreen();
                }
            },
            Action::DragWindow
            | Action::MinimizeWindow
            | Action::ToggleMaximize
            | Action::CloseWindow
            | Action::Quit => {},
        }
    }

    pub fn memory_usage_bytes() -> u64 {
        Self::process_working_set_bytes()
    }

    fn process_working_set_bytes() -> u64 {
        #[cfg(target_os = "windows")]
        {
            use windows::Win32::Foundation::CloseHandle;
            use windows::Win32::System::Diagnostics::ToolHelp::{
                CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W,
                TH32CS_SNAPPROCESS,
            };
            use windows::Win32::System::ProcessStatus::{
                GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS,
            };
            use windows::Win32::System::Threading::{
                OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_VM_READ,
            };
            unsafe {
                let Ok(snapshot) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
                    return 0;
                };
                let mut entries: Vec<(u32, u32)> = Vec::new();
                let mut entry = PROCESSENTRY32W {
                    dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
                    ..Default::default()
                };
                if Process32FirstW(snapshot, &mut entry).is_ok() {
                    loop {
                        entries.push((entry.th32ProcessID, entry.th32ParentProcessID));
                        if Process32NextW(snapshot, &mut entry).is_err() {
                            break;
                        }
                    }
                }
                let _ = CloseHandle(snapshot);
                let mut tree: Vec<u32> = vec![std::process::id()];
                let mut index = 0;
                while index < tree.len() {
                    let parent = tree[index];
                    index += 1;
                    for (pid, ppid) in &entries {
                        if *ppid == parent && !tree.contains(pid) {
                            tree.push(*pid);
                        }
                    }
                }
                let mut total = 0u64;
                for pid in tree {
                    let Ok(handle) = OpenProcess(
                        PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_VM_READ,
                        false,
                        pid,
                    ) else {
                        continue;
                    };
                    let mut counters = PROCESS_MEMORY_COUNTERS {
                        cb: std::mem::size_of::<PROCESS_MEMORY_COUNTERS>() as u32,
                        ..Default::default()
                    };
                    if GetProcessMemoryInfo(handle, &mut counters, counters.cb).is_ok() {
                        total += counters.WorkingSetSize as u64;
                    }
                    let _ = CloseHandle(handle);
                }
                total
            }
        }
        #[cfg(target_os = "macos")]
        {
            let output = std::process::Command::new("/bin/ps")
                .args(["-o", "rss=", "-p", &std::process::id().to_string()])
                .output()
                .ok();
            output
                .and_then(|output| String::from_utf8(output.stdout).ok())
                .and_then(|text| text.trim().parse::<u64>().ok())
                .map(|kb| kb * 1024)
                .unwrap_or(0)
        }
        #[cfg(not(any(target_os = "windows", target_os = "macos")))]
        {
            0
        }
    }

}

pub struct MemoryProcess {
    pub pid: u32,
    pub name: String,
    pub working_set: u64,
    pub is_self: bool,
}

pub struct MemoryReport {
    pub own: u64,
    pub total: u64,
    pub webview_total: u64,
    pub processes: Vec<MemoryProcess>,
}

impl AppCore {
    pub fn memory_report() -> MemoryReport {
        #[cfg(target_os = "windows")]
        {
            use windows::Win32::Foundation::CloseHandle;
            use windows::Win32::System::Diagnostics::ToolHelp::{
                CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W,
                TH32CS_SNAPPROCESS,
            };
            use windows::Win32::System::ProcessStatus::{
                GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS,
            };
            use windows::Win32::System::Threading::{
                OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_VM_READ,
            };
            unsafe {
                let Ok(snapshot) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
                    return MemoryReport {
                        own: 0,
                        total: 0,
                        webview_total: 0,
                        processes: Vec::new(),
                    };
                };
                let mut entries: Vec<(u32, u32, String)> = Vec::new();
                let mut entry = PROCESSENTRY32W {
                    dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
                    ..Default::default()
                };
                if Process32FirstW(snapshot, &mut entry).is_ok() {
                    loop {
                        let name = String::from_utf16_lossy(
                            &entry.szExeFile[..entry
                                .szExeFile
                                .iter()
                                .position(|&c| c == 0)
                                .unwrap_or(entry.szExeFile.len())],
                        );
                        entries.push((entry.th32ProcessID, entry.th32ParentProcessID, name));
                        if Process32NextW(snapshot, &mut entry).is_err() {
                            break;
                        }
                    }
                }
                let _ = CloseHandle(snapshot);
                let own_pid = std::process::id();
                let mut tree: Vec<u32> = vec![own_pid];
                let mut index = 0;
                while index < tree.len() {
                    let parent = tree[index];
                    index += 1;
                    for (pid, ppid, _) in &entries {
                        if *ppid == parent && !tree.contains(pid) {
                            tree.push(*pid);
                        }
                    }
                }
                let mut processes = Vec::new();
                let mut total = 0u64;
                let mut own = 0u64;
                let mut webview_total = 0u64;
                for pid in &tree {
                    let Ok(handle) = OpenProcess(
                        PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_VM_READ,
                        false,
                        *pid,
                    ) else {
                        continue;
                    };
                    let mut counters = PROCESS_MEMORY_COUNTERS {
                        cb: std::mem::size_of::<PROCESS_MEMORY_COUNTERS>() as u32,
                        ..Default::default()
                    };
                    if GetProcessMemoryInfo(handle, &mut counters, counters.cb).is_ok() {
                        let ws = counters.WorkingSetSize as u64;
                        let name = entries
                            .iter()
                            .find(|(entry_pid, _, _)| entry_pid == pid)
                            .map(|(_, _, name)| name.clone())
                            .unwrap_or_default();
                        total += ws;
                        if *pid == own_pid {
                            own = ws;
                        }
                        if name.to_ascii_lowercase().contains("msedgewebview2") {
                            webview_total += ws;
                        }
                        processes.push(MemoryProcess {
                            pid: *pid,
                            name,
                            working_set: ws,
                            is_self: *pid == own_pid,
                        });
                    }
                    let _ = CloseHandle(handle);
                }
                processes.sort_by(|a, b| b.working_set.cmp(&a.working_set));
                MemoryReport {
                    own,
                    total,
                    webview_total,
                    processes,
                }
            }
        }
        #[cfg(not(target_os = "windows"))]
        {
            let own = Self::memory_usage_bytes();
            MemoryReport {
                own,
                total: own,
                webview_total: 0,
                processes: vec![MemoryProcess {
                    pid: std::process::id(),
                    name: "waterwolf".to_owned(),
                    working_set: own,
                    is_self: true,
                }],
            }
        }
    }
}

pub fn page_view_id(tab_id: u64) -> egui::Id {
    egui::Id::unique(("waterwolf-page", tab_id))
}

// ── URL helpers ───────────────────────────────────────────────────────────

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

pub fn normalize_url(input: &str, settings: &crate::settings::Settings) -> Option<Url> {
    let text = input.trim();
    if text.is_empty() {
        return None;
    }

    if let Ok(url) = Url::parse(text) {
        match url.scheme() {
            "http" | "https" | "file" | "about" | "data" | "view-source" | "blob" | "ftp"
            | "ws" | "wss" | "waterwolf" => return Some(url),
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
