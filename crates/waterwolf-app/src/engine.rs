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
use crate::theme;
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
    pub pinned: bool,
    pub group: String,
    pub muted: bool,
    pub audio_playing: bool,
    pub dirty: bool,
    pub preview_texture: Option<egui::TextureHandle>,
    pub preview_at: Option<Instant>,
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
            pinned: false,
            group: String::new(),
            muted: false,
            audio_playing: false,
            dirty: false,
            preview_texture: None,
            preview_at: None,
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

#[derive(Clone, Debug, Default)]
pub struct CookieDraft {
    pub name: String,
    pub value: String,
    pub domain: String,
    pub path: String,
    pub secure: bool,
    pub http_only: bool,
    pub session: bool,
    pub expires: String,
    pub partition_key: String,
}

#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
pub struct ClosedWindowEntry {
    #[serde(default)]
    pub tabs: Vec<(String, String)>,
    #[serde(default)]
    pub closed_at: u64,
}

fn closed_tabs_path() -> std::path::PathBuf {
    profile_dir().join("closed_tabs.json")
}

pub fn load_last_closed_window() -> Vec<(String, String)> {
    let Ok(raw) = std::fs::read_to_string(profile_dir().join("last_closed_window.json")) else {
        return Vec::new();
    };
    let Ok(value) = serde_json::from_str::<serde_json::Value>(&raw) else {
        return Vec::new();
    };
    value
        .get("tabs")
        .and_then(|tabs| tabs.as_array())
        .map(|list| {
            list.iter()
                .filter_map(|tab| {
                    let url = tab.get("url").and_then(|url| url.as_str())?;
                    if url.is_empty() {
                        return None;
                    }
                    let title = tab
                        .get("title")
                        .and_then(|title| title.as_str())
                        .filter(|title| !title.is_empty())
                        .unwrap_or(url)
                        .to_owned();
                    Some((url.to_owned(), title))
                })
                .collect()
        })
        .unwrap_or_default()
}

pub fn load_closed_tabs() -> Vec<ClosedTab> {
    #[derive(serde::Deserialize)]
    struct FileEntry {
        url: String,
        #[serde(default)]
        title: String,
    }
    std::fs::read_to_string(closed_tabs_path())
        .ok()
        .and_then(|raw| serde_json::from_str::<Vec<FileEntry>>(&raw).ok())
        .map(|list| {
            list.into_iter()
                .filter(|item| !item.url.is_empty())
                .map(|item| ClosedTab { url: item.url, title: item.title })
                .collect()
        })
        .unwrap_or_default()
}

pub fn save_closed_tabs(tabs: &[ClosedTab]) {
    let list: Vec<serde_json::Value> = tabs
        .iter()
        .map(|tab| serde_json::json!({"url": tab.url, "title": tab.title}))
        .collect();
    if let Ok(json) = serde_json::to_string(&list) {
        let path = closed_tabs_path();
        let tmp = path.with_extension("json.tmp");
        if std::fs::write(&tmp, json).is_ok() {
            let _ = std::fs::rename(&tmp, path);
        }
    }
}

fn closed_windows_path() -> std::path::PathBuf {
    profile_dir().join("closed_windows.json")
}

pub fn load_closed_windows() -> Vec<ClosedWindowEntry> {
    std::fs::read_to_string(closed_windows_path())
        .ok()
        .and_then(|raw| serde_json::from_str(&raw).ok())
        .unwrap_or_default()
}

pub fn save_closed_windows(list: &[ClosedWindowEntry]) {
    if let Ok(json) = serde_json::to_string_pretty(list) {
        let path = closed_windows_path();
        let tmp = path.with_extension("json.tmp");
        if std::fs::write(&tmp, json).is_ok() {
            let _ = std::fs::rename(&tmp, path);
        }
    }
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
    #[serde(default)]
    pinned: bool,
    #[serde(default)]
    group: String,
    #[serde(default)]
    muted: bool,
    #[serde(default)]
    zoom: f32,
}

#[derive(Serialize, Deserialize, Default)]
struct SessionFile {
    #[serde(default)]
    tabs: Vec<SessionTab>,
    #[serde(default)]
    active: usize,
}

#[derive(Clone, Debug)]
pub struct PendingPermissionPrompt {
    pub tab_id: u64,
    pub request_id: u64,
    pub host: String,
    pub kind: String,
}

#[derive(Clone, Debug)]
pub struct ClearDataOptions {
    pub history: bool,
    pub cookies: bool,
    pub cache: bool,
    pub downloads: bool,
    pub passwords: bool,
    pub autofill: bool,
    pub range_secs: u64,
}

impl Default for ClearDataOptions {
    fn default() -> Self {
        Self {
            history: true,
            cookies: true,
            cache: true,
            downloads: false,
            passwords: false,
            autofill: false,
            range_secs: 0,
        }
    }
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
    pub menu_submenu: Option<String>,
    pub tab_menu_submenu: Option<String>,
    pub settings_tab: usize,
    pub settings_search: String,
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
    pub app_mode: bool,
    pub sidebar_visible: bool,
    pub downloads_popover: bool,
    pub site_info_open: bool,
    pub wallpaper_menu_open: bool,
    pub quick_link_menu: Option<(usize, egui::Pos2)>,
    pub quick_link_edit: Option<(Option<usize>, String, String)>,
    pub permissions: crate::permissions::PermissionStore,
    pub pending_permission: Option<PendingPermissionPrompt>,
    pub confirm_close_tab: Option<u64>,
    pub tab_search_open: bool,
    pub tab_search_query: String,
    pub bookmark_folder: String,
    pub bookmark_edit: Option<crate::ui::BookmarkEditor>,
    pub cookies_view: Vec<crate::webview::CookieInfo>,
    pub cookies_uri: String,
    pub cookies_status: String,
    pub source_view: Option<(String, String)>,
    pub clear_data: ClearDataOptions,
    pub clear_data_open: bool,
    pub clear_status: String,
    pub password_edit_id: Option<String>,
    pub password_search: String,
    pub password_title_input: String,
    pub password_notes_input: String,
    pub password_totp_input: String,
    pub password_generator_len: usize,
    pub password_generator_upper: bool,
    pub password_generator_digits: bool,
    pub password_generator_symbols: bool,
    pub autofill_kind: String,
    pub autofill_label: String,
    pub autofill_fields_input: String,
    pub vault_unlocked: bool,
    pub master_password_input: String,
    pub master_password_status: String,
    pub extensions_status: String,
    pub extensions_loaded: bool,
    pub userscript_status: String,
    pub settings_proxy_server_input: String,
    pub settings_proxy_bypass_input: String,
    pub settings_secure_dns_input: String,
    pub settings_private_search_input: String,
    pub settings_newtab_input: String,
    pub settings_wallpaper_input: String,
    pub settings_font_family_input: String,
    pub settings_min_font_input: String,
    pub settings_spellcheck_input: String,
    pub settings_dictionary_input: String,
    pub settings_allowlist_input: String,
    pub settings_subscriptions_input: String,
    pub settings_auto_open_input: String,
    pub settings_remote_debug_input: String,
    pub settings_profile_new_name: String,
    pub settings_engine_name_input: String,
    pub settings_engine_keyword_input: String,
    pub settings_engine_template_input: String,
    pub settings_status_extra: String,
    pub omni_provider_query: String,
    pub omni_provider_pending: bool,
    pub omni_provider_suggestions: Vec<String>,
    pub last_closed_window: Vec<(String, String)>,
    pub safe_browsing_warning: Option<(String, String)>,
    pub site_host_input: String,
    pub safe_browsing_checked: std::collections::HashSet<String>,
    pub safe_browsing_allow: std::collections::HashSet<String>,
    pub auto_update_triggered: bool,
    pub safe_browsing_matched: String,
    pub bookmark_drag: Option<String>,
    pub bookmark_tree_open: bool,
    pub bookmark_bar_menu: Option<String>,
    pub bookmark_bar_menu_pos: Option<egui::Pos2>,
    pub tab_hover: Option<(u64, Instant)>,
    pub tab_preview_requested: Option<(u64, Instant)>,
    pub closed_windows: Vec<ClosedWindowEntry>,
    pub extension_ids: HashMap<String, String>,
    pub extension_url_input: String,
    pub userscript_edit_file: Option<String>,
    pub userscript_name_input: String,
    pub userscript_code_input: String,
    pub userstyle_edit_file: Option<String>,
    pub userstyle_name_input: String,
    pub userstyle_code_input: String,
    pub cookie_draft: CookieDraft,
    pub cookie_edit_key: Option<(String, String, String, String)>,
    pub cookie_search: String,
    pub site_exception_host_input: String,
    pub passkeys: Vec<crate::passkeys::PasskeyCredential>,
    pub translate_status: String,
    pub email_check_input: String,
    pub email_breach_status: String,
    pub totp_qr: Option<(String, egui::TextureHandle)>,
    pub vault_last_activity: Instant,
    pub settings_proxy_pac_input: String,
    pub settings_proxy_user_input: String,
    pub settings_proxy_pass_input: String,
    pub settings_engine_suggest_input: String,
    pub settings_engine_edit_index: Option<usize>,
    pub settings_allowlist_host_input: String,
    pub settings_opensearch_input: String,
    pub settings_download_schedule_input: String,
    pub settings_download_mime_input: String,
    pub settings_hibp_key_input: String,
    pub settings_monitor_scale_input: String,
    pub settings_tab_group_input: String,
    pub settings_tab_group_color_input: String,
    pub profile_menu_open: bool,
    pub profile_display_input: String,
    pub profile_color_input: String,
    pub profile_import_name: String,
    pub shortcut_edit_action: Option<String>,
    pub shortcut_edit_keys: String,
    pub adblock_picker_active: bool,
    pub pwa_status: String,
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
        let passwords = crate::passwords::PasswordVault::load();
        let vault_unlocked = !passwords.locked;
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
            menu_submenu: None,
            tab_menu_submenu: None,
            settings_tab: 0,
            settings_search: String::new(),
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
            closed_tabs: load_closed_tabs(),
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
            settings: settings.clone(),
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
            passwords,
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
            app_mode: crate::app::is_app_mode(),
            sidebar_visible: true,
            downloads_popover: false,
            site_info_open: false,
            wallpaper_menu_open: false,
            quick_link_menu: None,
            quick_link_edit: None,
            permissions: crate::permissions::PermissionStore::load(),
            pending_permission: None,
            confirm_close_tab: None,
            tab_search_open: false,
            tab_search_query: String::new(),
            bookmark_folder: String::new(),
            bookmark_edit: None,
            cookies_view: Vec::new(),
            cookies_uri: String::new(),
            cookies_status: String::new(),
            source_view: None,
            clear_data: ClearDataOptions::default(),
            clear_data_open: false,
            clear_status: String::new(),
            password_edit_id: None,
            password_search: String::new(),
            password_title_input: String::new(),
            password_notes_input: String::new(),
            password_totp_input: String::new(),
            password_generator_len: 20,
            password_generator_upper: true,
            password_generator_digits: true,
            password_generator_symbols: true,
            autofill_kind: "address".to_owned(),
            autofill_label: String::new(),
            autofill_fields_input: String::new(),
            vault_unlocked,
            master_password_input: String::new(),
            master_password_status: String::new(),
            extensions_status: String::new(),
            extensions_loaded: false,
            userscript_status: String::new(),
            settings_proxy_server_input: settings.proxy_server.clone(),
            settings_proxy_bypass_input: settings.proxy_bypass.clone(),
            settings_secure_dns_input: settings.secure_dns.clone(),
            settings_private_search_input: settings.private_search_template.clone(),
            settings_newtab_input: settings.newtab_url.clone(),
            settings_wallpaper_input: settings.newtab_wallpaper.clone(),
            settings_font_family_input: settings.font_family.clone(),
            settings_min_font_input: if settings.min_font_size > 0 { settings.min_font_size.to_string() } else { String::new() },
            settings_spellcheck_input: settings.spellcheck_languages.clone(),
            settings_dictionary_input: settings.custom_dictionary.clone(),
            settings_allowlist_input: settings.adblock_allowlist.join("\n"),
            settings_subscriptions_input: settings.filter_subscriptions.join("\n"),
            settings_auto_open_input: settings.auto_open_downloads.clone(),
            settings_remote_debug_input: if settings.remote_debugging_port > 0 { settings.remote_debugging_port.to_string() } else { String::new() },
            settings_profile_new_name: String::new(),
            settings_engine_name_input: String::new(),
            settings_engine_keyword_input: String::new(),
            settings_engine_template_input: String::new(),
            settings_status_extra: String::new(),
            omni_provider_query: String::new(),
            omni_provider_pending: false,
            omni_provider_suggestions: Vec::new(),
            last_closed_window: load_last_closed_window(),
            safe_browsing_warning: None,
            site_host_input: String::new(),
            safe_browsing_checked: std::collections::HashSet::new(),
            safe_browsing_allow: std::collections::HashSet::new(),
            auto_update_triggered: false,
            safe_browsing_matched: String::new(),
            bookmark_drag: None,
            bookmark_tree_open: false,
            bookmark_bar_menu: None,
            bookmark_bar_menu_pos: None,
            tab_hover: None,
            tab_preview_requested: None,
            closed_windows: load_closed_windows(),
            extension_ids: HashMap::new(),
            extension_url_input: String::new(),
            userscript_edit_file: None,
            userscript_name_input: String::new(),
            userscript_code_input: String::new(),
            userstyle_edit_file: None,
            userstyle_name_input: String::new(),
            userstyle_code_input: String::new(),
            cookie_draft: CookieDraft::default(),
            cookie_edit_key: None,
            cookie_search: String::new(),
            site_exception_host_input: String::new(),
            passkeys: crate::passkeys::load(),
            translate_status: String::new(),
            email_check_input: String::new(),
            email_breach_status: String::new(),
            totp_qr: None,
            vault_last_activity: Instant::now(),
            settings_proxy_pac_input: settings.proxy_pac_url.clone(),
            settings_proxy_user_input: settings.proxy_username.clone(),
            settings_proxy_pass_input: String::new(),
            settings_engine_suggest_input: String::new(),
            settings_engine_edit_index: None,
            settings_allowlist_host_input: String::new(),
            settings_opensearch_input: String::new(),
            settings_download_schedule_input: settings.download_schedule_start.clone(),
            settings_download_mime_input: settings.download_mime_open.clone(),
            settings_hibp_key_input: settings.hibp_api_key.clone(),
            settings_monitor_scale_input: String::new(),
            settings_tab_group_input: String::new(),
            settings_tab_group_color_input: String::new(),
            profile_menu_open: false,
            profile_display_input: crate::profiles::display_name(&crate::app::active_profile_name()),
            profile_color_input: crate::profiles::meta(&crate::app::active_profile_name()).color,
            profile_import_name: String::new(),
            shortcut_edit_action: None,
            shortcut_edit_keys: String::new(),
            adblock_picker_active: false,
            pwa_status: String::new(),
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
        title: String,
        notes: String,
        totp_secret: String,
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

    // Windows, profiles and apps
    NewWindow,
    NewPrivateWindow,
    NewGuestWindow,
    MoveTabToNewWindow(u64),
    ReopenClosedWindow,
    SwitchProfile(String),
    CreateProfile(String),
    DeleteProfile(String),
    InstallSiteApp {
        url: String,
        title: String,
    },
    OpenAppWindow(String),

    // Tabs
    TogglePinTab(u64),
    SetTabGroup {
        id: u64,
        group: String,
    },
    ToggleMuteTab(u64),
    OpenTabSearch,
    CloseTabSearch,
    ConfirmCloseTab(u64),
    CancelCloseTab,

    // Page tools
    ViewSource,
    ReaderMode,
    TranslatePage(String),
    PictureInPicture,
    PrintSelection,
    SavePageHtml,
    SavePageMhtml,
    OpenFileDialog,
    HardReload,
    ToggleCaretBrowsing,
    CopyLink,

    // Omnibox / search
    RequestSuggestions(String),
    AddCustomSearchEngine {
        name: String,
        keyword: String,
        template: String,
    },
    RemoveCustomSearchEngine(usize),
    SetPrivateSearch {
        template: String,
        name: String,
    },

    // Bookmarks and history
    AddBookmark {
        url: String,
        title: String,
        parent: String,
    },
    AddBookmarkFolder {
        name: String,
        parent: String,
    },
    UpdateBookmark {
        id: String,
        title: String,
        url: String,
        keyword: String,
        parent: String,
    },
    RemoveBookmarkById(String),
    OpenAllBookmarks(String),
    SetBookmarkFolder(String),
    ToggleBookmarksBar,
    ExportBookmarks,
    ImportBookmarks,
    ImportFirefoxData,
    ImportChromiumData,
    ExportHistory,
    ImportHistory,
    ForgetHistoryHost(String),
    RemoveHistorySince(u64),
    OpenRecent,
    OpenPermissionsPage,
    OpenCookiesPage,
    OpenSiteSettingsPage,
    FetchCookies(String),
    DeleteCookie {
        name: String,
        uri: String,
    },
    DeleteAllCookies,
    ClearSiteForHost(String),
    OpenClearData,
    CloseClearData,
    ApplyClearData,
    RespondPermission {
        request_id: u64,
        allow: bool,
        remember: bool,
    },
    SetSitePermission {
        host: String,
        kind: String,
        allow: bool,
    },
    RemoveSitePermission {
        host: String,
        kind: String,
    },
    ClearSitePermissions,
    SetSiteZoom {
        host: String,
        zoom: Option<f32>,
    },

    // Downloads
    PauseDownload(u64),
    ResumeDownload(u64),
    RetryDownload(u64),
    CopyDownloadUrl(u64),
    ClearDownloads,
    ClearFinishedDownloads,

    // Passwords and autofill
    UpdatePassword {
        id: String,
        host: String,
        username: String,
        password: String,
        title: String,
        notes: String,
        totp_secret: String,
    },
    AddAutofill {
        kind: String,
        label: String,
        fields: String,
    },
    RemoveAutofill(String),
    GeneratePassword {
        length: usize,
        uppercase: bool,
        digits: bool,
        symbols: bool,
    },
    ExportPasswords,
    ImportPasswords,
    SetMasterPassword(String),
    ClearMasterPassword,
    UnlockVault(String),
    LockVault,
    CheckPasswordBreach(String),

    // Privacy and network
    SetHttpsOnly(bool),
    SetSecureDns(String),
    SetProxy {
        mode: String,
        server: String,
        bypass: String,
    },
    SetProxyAuth {
        pac_url: String,
        username: String,
        password: String,
    },
    SetWebrtcProtected(bool),
    SetAutoplayBlocked(bool),
    SetFingerprintProtection(bool),
    SetCookieBannerBlock(bool),
    SetSafeBrowsing(bool),
    SetAdblockAllowlist(String),
    SetFilterSubscriptions(String),
    OpenCertManager,

    // Appearance, language, accessibility
    SetUiScale(f32),
    SetThemePreset(String),
    SetUiLanguage(String),
    SetReducedMotion(bool),
    SetStartupMode(String),
    SetNewtabUrl(String),
    SetNewtabWallpaper(String),
    PickNewtabWallpaper,
    SetShowBookmarksBar(bool),
    SetFontFamily(String),
    SetMinFontSize(u32),
    SetSpellcheckLanguages(String),
    SetCustomDictionary(String),
    SetRemoteDebuggingPort(u16),
    SetAutoUpdate(bool),
    SetAutoOpenDownloads(String),
    SetExtensionsEnabled(bool),
    ReloadExtensions,
    OpenExtensionsFolder,
    OpenExtensionsPage,
    OpenUserscriptsPage,
    SetUserScriptEnabled {
        file: String,
        enabled: bool,
    },
    OpenUserstylesFolder,
    ReloadUserstyles,
    OpenDefaultApps,
    SetDefaultBrowser,

    // Added in 0.9.0
    SetSiteException {
        host: String,
        flag: String,
        disabled: bool,
    },
    UpdateSafeBrowsing,
    OpenPasskeysPage,
    RemovePasskey(String),
    CheckEmailBreach(String),
    SetAutoLockMinutes(u32),
    SetHibpKey(String),
    InstallExtensionFile,
    InstallExtensionUrl(String),
    ToggleExtension {
        folder: String,
        enabled: bool,
    },
    RemoveExtension(String),
    OpenExtensionOptions(String),
    CheckExtensionUpdates,
    SaveUserScript {
        file: Option<String>,
        name: String,
        code: String,
    },
    DeleteUserScript(String),
    SaveUserStyle {
        file: Option<String>,
        name: String,
        code: String,
    },
    DeleteUserStyle(String),
    ToggleUserStyle {
        file: String,
        enabled: bool,
    },
    CheckUserScriptUpdates,
    ReorderBookmark {
        id: String,
        parent: String,
        index: usize,
    },
    MoveBookmark {
        id: String,
        parent: String,
    },
    ToggleBookmarkTree,
    CloseTabsRight(u64),
    MoveTabToWindow {
        id: u64,
        window_id: String,
    },
    AddTabGroup {
        name: String,
        color: String,
    },
    RemoveTabGroup(String),
    SetTabGroupCollapsed {
        name: String,
        collapsed: bool,
    },
    ReopenClosedWindowIndex(usize),
    OpenProfileWindow(String),
    OpenProfileMenu,
    SaveProfileMeta {
        name: String,
        display_name: String,
        color: String,
        avatar: String,
    },
    ExportProfile(String),
    ImportProfile {
        name: String,
    },
    InstallCurrentSiteApp,
    OpenAppsPage,
    OpenSiteApp(String),
    RemoveSiteApp(String),
    ApplyNetworkNow,
    FetchAllCookies,
    SaveCookie {
        original: Option<(String, String, String, String)>,
        cookie: crate::webview::CookieInfo,
    },
    DeleteCookieCdp {
        name: String,
        domain: String,
        path: String,
        partition_key: String,
    },
    ExportCookies,
    ImportCookies,
    StartElementPicker,
    ClearAdblockLog,
    AddAdblockAllowlistHost(String),
    RemoveAdblockAllowlistHost(String),
    UpdateCustomSearchEngine {
        index: usize,
        name: String,
        keyword: String,
        template: String,
        suggest_template: String,
    },
    ImportOpenSearch(String),
    SetSearchSuggestions(bool),
    SetShortcut {
        action: String,
        keys: String,
    },
    ResetShortcuts,
    SetMouseGestures(bool),
    SetMonitorScale {
        monitor: String,
        percent: u32,
    },
    SetAutoHighContrast(bool),
    PauseAllDownloads,
    ResumeAllDownloads,
    SetDownloadSchedule {
        enabled: bool,
        start: String,
    },
    SetDownloadMimeOpen(String),
    SetAutoUpdateInstall(bool),
    SetTranslateLanguage(String),
    SetAdblockLogEnabled(bool),

    // Backup and settings transfer
    BackupProfile,
    RestoreProfile,
    ExportSettings,
    ImportSettings,
    ResetProfile,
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
    aux_pages: RefCell<Vec<Rc<Page>>>,
    web_environment: RefCell<Option<crate::webview::Environment>>,
    private_context: RefCell<Option<wry::WebContext>>,
    private_window: Cell<bool>,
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
        {
            let _ = std::fs::remove_dir_all(profile_dir().join("WebView2-Private"));
            let _ = std::fs::remove_dir_all(crate::app::private_profile_dir());
        }
        let mut browser = Browser::new(egui_ctx.clone());
        if !crate::adblock::updated_list_is_current() && browser.settings.last_filter_update != 0 {
            browser.settings.last_filter_update = 0;
            browser.settings.save();
        }
        crate::webview::sync_permission_store(&browser.permissions);
        crate::adblock::set_allowlist(browser.settings.adblock_allowlist.clone());
        crate::adblock::set_log_enabled(browser.settings.adblock_log_enabled);
        let retention = browser.settings.history_retention_days;
        browser.store.prune_history(retention);
        browser.store.save_if_dirty();
        browser.passwords.save_if_dirty();
        crate::profiles::cleanup_guest_dirs();
        crate::safebrowsing::reload();
        let _ = crate::dictionary::apply(
            &browser.settings.custom_dictionary,
            &browser.settings.spellcheck_languages,
        );
        crate::shortcuts::set_live_bindings(browser.settings.shortcut_bindings.clone());
        std::thread::spawn(|| {
            let fetched = crate::userscripts::sync_requires();
            if fetched > 0 {
                eprintln!("[userscripts] cached @require files: {fetched}");
            }
        });
        let download_config = Arc::new(Mutex::new(crate::webview::DownloadConfig {
            ask_where: browser.settings.ask_where_to_save,
            folder: browser.settings.download_folder.clone(),
            queue_paused: browser.settings.download_queue_paused,
            schedule_start: browser.settings.download_schedule_start.clone(),
            safe_browsing: browser.settings.safe_browsing,
            site_exceptions: browser.settings.site_exceptions.clone(),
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
            aux_pages: RefCell::new(Vec::new()),
            web_environment: RefCell::new(None),
            private_context: RefCell::new(None),
            private_window: Cell::new(false),
            download_config,
        })
    }

    pub fn set_private_window(&self, value: bool) {
        self.private_window.set(value);
    }

    pub fn is_private_window(&self) -> bool {
        self.private_window.get()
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

    pub fn request_tab_preview(self: &Rc<Self>, tab_id: u64) {
        let page = {
            let browser = self.browser.borrow();
            browser
                .tabs
                .iter()
                .find(|tab| tab.id == tab_id)
                .and_then(|tab| tab.webview.clone())
        };
        if let Some(page) = page {
            page.capture_tab_preview(self.web_queue.clone(), self.egui_ctx.clone());
        }
    }

    #[cfg(target_os = "windows")]
    pub fn parent_hwnd(&self) -> isize {
        self.parent_hwnd.get()
    }

    #[cfg(not(target_os = "windows"))]
    pub fn parent_hwnd(&self) -> isize {
        0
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
                self.check_safe_browsing(&url_text);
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
                    let site_zoom = {
                        let browser = self.browser.borrow();
                        browser
                            .tab_index_by_page(tab_id)
                            .and_then(|index| browser.tabs.get(index))
                            .filter(|tab| !tab.private)
                            .and_then(|tab| tab.url.as_ref().and_then(|url| url.host_str()))
                            .and_then(|host| browser.permissions.zoom_for(host))
                    };
                    if let Some(zoom) = site_zoom {
                        page.set_zoom(zoom);
                        let mut browser = self.browser.borrow_mut();
                        if let Some(index) = browser.tab_index_by_page(tab_id) {
                            browser.tabs[index].zoom = zoom;
                        }
                    }
                    if let Some(script) = crate::passwords::autofill_profile_script(&self.browser.borrow().passwords.autofill) {
                        page.eval(&script);
                    }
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
            WebEvent::DownloadStarted(url, path, mime) => {
                let filename = std::path::Path::new(&path)
                    .file_name()
                    .and_then(|name| name.to_str())
                    .unwrap_or("download")
                    .to_owned();
                let held = {
                    let browser = self.browser.borrow();
                    browser.settings.download_queue_paused
                        || !schedule_allows(&browser.settings.download_schedule_start)
                };
                let id = {
                    let mut browser = self.browser.borrow_mut();
                    let id = browser
                        .store
                        .add_download(&url, &filename, &path, crate::timeutil::now_unix());
                    if let Some(entry) = browser.store.download_mut(id) {
                        entry.mime = mime.clone();
                        entry.paused = held;
                    }
                    browser.store.mark_downloads_dirty();
                    id
                };
                let _ = id;
                if held {
                    let pages: Vec<Rc<Page>> = self
                        .browser
                        .borrow()
                        .tabs
                        .iter()
                        .filter_map(|tab| tab.webview.clone())
                        .collect();
                    for page in pages {
                        page.pause_download(&url, true);
                    }
                }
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
                let mut completed_path: Option<(String, String)> = None;
                {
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
                            completed_path = Some((entry.path.clone(), entry.mime.clone()));
                        } else {
                            entry.state = "failed".to_owned();
                            if entry.error.is_empty() {
                                entry.error = "загрузка прервана".to_owned();
                            }
                        }
                        entry.finished = crate::timeutil::now_unix();
                        browser.store.mark_downloads_dirty();
                    }
                }
                if let Some((path, mime)) = completed_path {
                    if !self.maybe_install_update(&url, &path) {
                        self.auto_open_download(&path, &mime);
                    }
                }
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
                if value.get("ww").and_then(|v| v.as_str()) == Some("dirty") {
                    let dirty = value.get("dirty").and_then(|v| v.as_bool()).unwrap_or(true);
                    let mut browser = self.browser.borrow_mut();
                    if let Some(index) = browser.tab_index_by_page(tab_id) {
                        browser.tabs[index].dirty = dirty;
                    }
                    return;
                }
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
                if value.get("ww").and_then(|v| v.as_str()) == Some("gesture") {
                    let action = match value.get("action").and_then(|v| v.as_str()) {
                        Some("back") => Some(Action::Back),
                        Some("forward") => Some(Action::Forward),
                        Some("reload") => Some(Action::Reload),
                        Some("new-tab") => Some(Action::NewTab),
                        _ => None,
                    };
                    if let Some(action) = action {
                        self.perform(action);
                    }
                    return;
                }
                if value.get("ww").and_then(|v| v.as_str()) == Some("zapper") {
                    let cancel = value.get("cancel").and_then(|v| v.as_bool()).unwrap_or(false);
                    let selector = value.get("selector").and_then(|v| v.as_str()).unwrap_or("").trim().to_owned();
                    let mut host = value.get("host").and_then(|v| v.as_str()).unwrap_or("").to_owned();
                    if host.is_empty() {
                        host = self
                            .browser
                            .borrow()
                            .active_tab()
                            .and_then(|tab| tab.url.as_ref())
                            .and_then(|url| url.host_str())
                            .unwrap_or("")
                            .to_owned();
                    }
                    let host = crate::permissions::normalize_host(&host);
                    let mut browser = self.browser.borrow_mut();
                    browser.adblock_picker_active = false;
                    if cancel || selector.is_empty() || host.is_empty() {
                        drop(browser);
                        self.request_repaint();
                        return;
                    }
                    let rule = format!("{host}##{selector}");
                    let mut text = crate::adblock::custom_rules_text();
                    if !text.lines().any(|line| line.trim() == rule) {
                        if !text.is_empty() && !text.ends_with('\n') {
                            text.push('\n');
                        }
                        text.push_str(&rule);
                        text.push('\n');
                        match crate::adblock::save_custom_rules(&text) {
                            Ok(()) => {
                                browser.custom_rules_input = text;
                                browser.notice = format!("Элемент скрыт правилом {rule}");
                            },
                            Err(err) => browser.notice = format!("Не удалось сохранить правило: {err}"),
                        }
                        browser.notice_until = Some(Instant::now() + std::time::Duration::from_secs(4));
                    }
                    drop(browser);
                    self.apply_page_prefs_all();
                    self.request_repaint();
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
                let mut auto_download = false;
                match result {
                    Ok(Some(info)) => {
                        browser.update_status = format!("Доступна версия {}", info.version);
                        browser.update_info = Some(info);
                        if browser.settings.auto_update && !browser.auto_update_triggered {
                            browser.auto_update_triggered = true;
                            auto_download = true;
                        }
                    },
                    Ok(None) => {
                        browser.update_status = format!("Установлена последняя версия ({})", crate::VERSION);
                        browser.update_info = None;
                        browser.auto_update_triggered = false;
                    },
                    Err(err) => {
                        browser.update_status = format!("Не удалось проверить обновления: {err}");
                    },
                }
                drop(browser);
                if auto_download {
                    self.perform(Action::DownloadUpdate);
                }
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
            WebEvent::AudioState(tab_id, playing) => {
                let mut browser = self.browser.borrow_mut();
                if let Some(index) = browser.tab_index_by_page(tab_id) {
                    browser.tabs[index].audio_playing = playing;
                }
                drop(browser);
                self.request_repaint();
            },
            WebEvent::PermissionRequested {
                tab_id,
                request_id,
                host,
                kind,
            } => {
                let mut browser = self.browser.borrow_mut();
                browser.pending_permission = Some(PendingPermissionPrompt {
                    tab_id,
                    request_id,
                    host,
                    kind,
                });
                drop(browser);
                self.request_repaint();
            },
            WebEvent::Cookies(_tab_id, uri, list) => {
                let mut browser = self.browser.borrow_mut();
                browser.cookies_uri = uri;
                browser.cookies_status = format!("Найдено cookie: {}", list.len());
                browser.cookies_view = list;
                drop(browser);
                self.request_repaint();
            },
            WebEvent::PageSource(tab_id, html) => {
                let url = {
                    let browser = self.browser.borrow();
                    browser
                        .tab_index_by_page(tab_id)
                        .and_then(|index| browser.tabs[index].url.as_ref().map(|url| url.to_string()))
                        .unwrap_or_default()
                };
                {
                    let mut browser = self.browser.borrow_mut();
                    browser.source_view = Some((url, html));
                }
                self.new_tab();
                self.open_internal("source");
            },
            WebEvent::SearchSuggestions(query, list) => {
                let mut browser = self.browser.borrow_mut();
                if browser.omni_provider_query == query {
                    browser.omni_provider_pending = false;
                    browser.omni_provider_suggestions = list;
                }
                drop(browser);
                self.request_repaint();
            },
            WebEvent::BreachChecked(password, result) => {
                let mut browser = self.browser.borrow_mut();
                let _ = password;
                browser.password_status = match result {
                    Ok(0) => "Пароль не найден в утечках HaveIBeenPwned".to_owned(),
                    Ok(count) => format!("Пароль встречается в утечках {count} раз — смените его"),
                    Err(err) => format!("Не удалось проверить пароль: {err}"),
                };
                drop(browser);
                self.request_repaint();
            },
            WebEvent::SafeBrowsingResult { url, host, bad } => {
                if bad {
                    if let Some(page) = self.active_page() {
                        page.stop();
                    }
                    let mut browser = self.browser.borrow_mut();
                    browser.safe_browsing_warning = Some((
                        url,
                        format!("Домен {host} найден в базе фишинговых сайтов Phishing.Database. Не вводите пароли и данные карт на этом сайте."),
                    ));
                    drop(browser);
                }
                self.request_repaint();
            },
            WebEvent::SafeBrowsingBlocked { tab_id, url, host, matched } => {
                if let Some(index) = self.browser.borrow().tab_index_by_page(tab_id) {
                    let mut browser = self.browser.borrow_mut();
                    if let Some(tab) = browser.tabs.get_mut(index) {
                        tab.load_status = LoadStatus::Complete;
                    }
                    browser.safe_browsing_warning = Some((
                        url,
                        format!("Домен {host} найден в списке опасных сайтов ({matched}). Переход заблокирован до подтверждения."),
                    ));
                    browser.safe_browsing_matched = matched;
                    browser.safe_browsing_checked.insert(host);
                }
                self.request_repaint();
            },
            WebEvent::SafeBrowsingUpdated(result) => {
                let mut browser = self.browser.borrow_mut();
                match result {
                    Ok(count) => {
                        browser.settings.safe_browsing_updated = crate::timeutil::now_unix();
                        browser.settings.save();
                        browser.filter_status = format!("База безопасного просмотра обновлена: {count} доменов");
                    },
                    Err(err) => {
                        browser.filter_status = format!("Не удалось обновить базу безопасного просмотра: {err}");
                    },
                }
                drop(browser);
                self.request_repaint();
            },
            WebEvent::CookiesAll(cookies) => {
                let mut browser = self.browser.borrow_mut();
                browser.cookies_status = format!("Всего cookie: {}", cookies.len());
                browser.cookies_view = cookies;
                drop(browser);
                self.request_repaint();
            },
            WebEvent::TabPreview(tab_id, bytes) => {
                let Ok(image) = image::load_from_memory(&bytes) else {
                    return;
                };
                let rgba = image.to_rgba8();
                let size = [rgba.width() as usize, rgba.height() as usize];
                let color = egui::ColorImage::from_rgba_unmultiplied(size, rgba.as_raw());
                let ctx = self.egui_ctx.clone();
                let texture = ctx.load_texture(
                    format!("waterwolf-tab-preview-{tab_id}-{}", crate::timeutil::now_unix()),
                    color,
                    egui::TextureOptions::LINEAR,
                );
                let mut browser = self.browser.borrow_mut();
                if let Some(index) = browser.tab_index_by_page(tab_id) {
                    browser.tabs[index].preview_texture = Some(texture);
                    browser.tabs[index].preview_at = Some(Instant::now());
                }
                drop(browser);
                self.request_repaint();
            },
            WebEvent::PasskeysSnapshot(credentials) => {
                let merged = crate::passkeys::merge(&credentials);
                let mut browser = self.browser.borrow_mut();
                browser.passkeys = merged;
                drop(browser);
                self.request_repaint();
            },
            WebEvent::ExtensionLoaded { folder, id, name, ok, message } => {
                let mut browser = self.browser.borrow_mut();
                if ok {
                    browser.extension_ids.insert(folder, id);
                    browser.extensions_status = format!("Загружено расширений: {}", browser.extension_ids.len());
                    if !name.is_empty() {
                        browser.notice = message;
                        browser.notice_until = Some(Instant::now() + std::time::Duration::from_secs(4));
                    }
                } else {
                    browser.extensions_status = message;
                }
                drop(browser);
                self.request_repaint();
            },
            WebEvent::ExtensionsChanged(message) => {
                let mut browser = self.browser.borrow_mut();
                browser.extensions_status = message.clone();
                browser.notice = message;
                browser.notice_until = Some(Instant::now() + std::time::Duration::from_secs(4));
                drop(browser);
                self.request_repaint();
            },
            WebEvent::ExtensionsReload(message) => {
                {
                    let mut browser = self.browser.borrow_mut();
                    browser.extensions_status = message.clone();
                    browser.notice = message;
                    browser.notice_until = Some(Instant::now() + std::time::Duration::from_secs(5));
                    browser.extensions_loaded = false;
                    browser.extension_ids.clear();
                }
                self.load_extensions();
                self.request_repaint();
            },
            WebEvent::OpenSearchImported(result) => {
                let mut browser = self.browser.borrow_mut();
                match result {
                    Ok(engine) => {
                        browser.settings.custom_search_engines.push(engine.clone());
                        browser.settings.save();
                        browser.settings_opensearch_input.clear();
                        browser.notice = format!("Поисковик «{}» добавлен из OpenSearch", engine.name);
                    },
                    Err(err) => {
                        browser.notice = format!("Не удалось импортировать OpenSearch: {err}");
                    },
                }
                browser.notice_until = Some(Instant::now() + std::time::Duration::from_secs(5));
                drop(browser);
                self.request_repaint();
            },
            WebEvent::TranslationDone(tab_id, result) => {
                match result {
                    Ok((originals, translated, lang)) => {
                        let script = crate::translate::apply_script(&originals, &translated, &lang);
                        let page = {
                            let browser = self.browser.borrow();
                            browser
                                .tab_index_by_page(tab_id)
                                .and_then(|index| browser.tabs.get(index).and_then(|tab| tab.webview.clone()))
                        };
                        if let Some(page) = page {
                            page.eval(&script);
                        }
                        let mut browser = self.browser.borrow_mut();
                        browser.translate_status = format!(
                            "Переведено узлов: {} ({})",
                            originals.len(),
                            crate::translate::language_name(&lang)
                        );
                        browser.notice = browser.translate_status.clone();
                        browser.notice_until = Some(Instant::now() + std::time::Duration::from_secs(3));
                    },
                    Err(err) => {
                        let mut browser = self.browser.borrow_mut();
                        browser.translate_status = format!("Не удалось перевести: {err}");
                        browser.notice = browser.translate_status.clone();
                        browser.notice_until = Some(Instant::now() + std::time::Duration::from_secs(5));
                    },
                }
                self.request_repaint();
            },
            WebEvent::EmailBreachChecked(email, result) => {
                let mut browser = self.browser.borrow_mut();
                browser.email_breach_status = match result {
                    Ok(list) if list.is_empty() => format!("{email}: утечек не найдено"),
                    Ok(list) => format!("{email}: найдено утечек — {}", list.join(", ")),
                    Err(err) => format!("Не удалось проверить email: {err}"),
                };
                drop(browser);
                self.request_repaint();
            },
            WebEvent::ExtensionUpdatesChecked(result) => {
                let mut browser = self.browser.borrow_mut();
                browser.settings.extensions_last_update = crate::timeutil::now_unix();
                browser.settings.save();
                browser.extensions_status = match result {
                    Ok(list) if list.is_empty() => "Обновлений расширений нет".to_owned(),
                    Ok(list) => format!("Обновлены расширения: {}", list.join(", ")),
                    Err(err) => format!("Не удалось проверить обновления расширений: {err}"),
                };
                browser.extensions_loaded = false;
                drop(browser);
                self.load_extensions();
                self.request_repaint();
            },
            WebEvent::UserScriptUpdatesChecked(result) => {
                let mut browser = self.browser.borrow_mut();
                browser.settings.userscripts_last_update = crate::timeutil::now_unix();
                browser.settings.save();
                browser.userscript_status = match result {
                    Ok(list) if list.is_empty() => "Обновлений скриптов и стилей нет".to_owned(),
                    Ok(list) => format!("Обновлены: {}", list.join(", ")),
                    Err(err) => format!("Не удалось проверить обновления: {err}"),
                };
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
        let (safe_enabled, last_safe, extensions_enabled, extensions_auto, extensions_last, scripts_auto, scripts_last, extensions_checking) = {
            let browser = self.browser.borrow();
            (
                browser.settings.safe_browsing,
                browser.settings.safe_browsing_updated,
                browser.settings.extensions_enabled,
                browser.settings.extensions_auto_update,
                browser.settings.extensions_last_update,
                browser.settings.userscripts_auto_update,
                browser.settings.userscripts_last_update,
                browser.extensions_loaded,
            )
        };
        if safe_enabled && !filter_checking && (last_safe == 0 || now.saturating_sub(last_safe) >= 24 * 3600) {
            self.start_safe_browsing_update();
        }
        if extensions_enabled && extensions_auto && extensions_checking && (extensions_last == 0 || now.saturating_sub(extensions_last) >= 24 * 3600) {
            self.start_extension_update_check();
        }
        if scripts_auto && (scripts_last == 0 || now.saturating_sub(scripts_last) >= 24 * 3600) {
            self.start_userscript_update_check();
        }
        self.resume_held_downloads();
        let preview_request = self.browser.borrow_mut().tab_preview_requested.take();
        if let Some((tab_id, since)) = preview_request {
            if since.elapsed().as_millis() >= 250 {
                let page = {
                    let browser = self.browser.borrow();
                    browser
                        .tabs
                        .iter()
                        .find(|tab| tab.id == tab_id)
                        .filter(|tab| tab.preview_at.is_none_or(|at| at.elapsed().as_secs() >= 3))
                        .and_then(|tab| tab.webview.clone())
                };
                if let Some(page) = page {
                    page.capture_tab_preview(self.web_queue.clone(), self.egui_ctx.clone());
                }
            } else {
                self.browser.borrow_mut().tab_preview_requested = Some((tab_id, since));
            }
        }
        self.vault_auto_lock();
        self.update_window_registry();
        self.receive_transfers();
    }

    pub fn start_extension_update_check(self: &Rc<Self>) {
        if self.browser.borrow().extensions_status == "Проверка обновлений расширений…" {
            return;
        }
        self.browser.borrow_mut().extensions_status = "Проверка обновлений расширений…".to_owned();
        self.request_repaint();
        let queue = self.web_queue.clone();
        let ctx = self.egui_ctx.clone();
        std::thread::spawn(move || {
            let result = crate::extensions::check_updates();
            crate::webview::push(&queue, WebEvent::ExtensionUpdatesChecked(result), &ctx);
        });
    }

    pub fn start_userscript_update_check(self: &Rc<Self>) {
        if self.browser.borrow().userscript_status == "Проверка обновлений скриптов и стилей…" {
            return;
        }
        self.browser.borrow_mut().userscript_status = "Проверка обновлений скриптов и стилей…".to_owned();
        self.request_repaint();
        let queue = self.web_queue.clone();
        let ctx = self.egui_ctx.clone();
        std::thread::spawn(move || {
            let result = crate::userscripts::check_updates();
            crate::webview::push(&queue, WebEvent::UserScriptUpdatesChecked(result), &ctx);
        });
    }

    fn vault_auto_lock(&self) {
        let (minutes, locked, unlocked) = {
            let browser = self.browser.borrow();
            (
                browser.settings.auto_lock_minutes,
                browser.passwords.locked,
                browser.vault_unlocked,
            )
        };
        if minutes == 0 || locked || !unlocked || !crate::passwords::has_master_password() {
            return;
        }
        let elapsed = {
            let browser = self.browser.borrow();
            browser.vault_last_activity.elapsed().as_secs()
        };
        if elapsed >= minutes as u64 * 60 {
            let mut browser = self.browser.borrow_mut();
            browser.passwords.lock();
            browser.vault_unlocked = false;
            browser.password_show = false;
            browser.password_edit_id = None;
            browser.master_password_status = "Хранилище заблокировано по таймауту".to_owned();
            drop(browser);
            self.request_repaint();
        }
    }

    pub fn resume_interrupted_downloads(self: &Rc<Self>) {
        let pending: Vec<(u64, String, String)> = {
            let browser = self.browser.borrow();
            browser
                .store
                .downloads
                .iter()
                .filter(|entry| entry.state == "active" && !browser.downloads_active.contains_key(&entry.id))
                .filter(|entry| !entry.url.is_empty() && !entry.path.is_empty())
                .map(|entry| (entry.id, entry.url.clone(), entry.path.clone()))
                .collect()
        };
        for (id, url, path) in pending {
            let mut browser = self.browser.borrow_mut();
            if let Some(entry) = browser.store.download_mut(id) {
                entry.held = true;
                entry.paused = true;
            }
        }
        self.resume_held_downloads();
    }

    fn resume_held_downloads(self: &Rc<Self>) {
        let (queue_paused, schedule, allowed) = {
            let browser = self.browser.borrow();
            (
                browser.settings.download_queue_paused,
                browser.settings.download_schedule_start.clone(),
                schedule_allows(&browser.settings.download_schedule_start),
            )
        };
        if queue_paused || !allowed {
            return;
        }
        let pending: Vec<(u64, String, String, bool)> = {
            let browser = self.browser.borrow();
            browser
                .store
                .downloads
                .iter()
                .filter(|entry| entry.state == "active" && entry.held && entry.paused)
                .filter(|entry| !entry.url.is_empty() && !entry.path.is_empty())
                .map(|entry| {
                    (
                        entry.id,
                        entry.url.clone(),
                        entry.path.clone(),
                        browser.downloads_active.contains_key(&entry.id),
                    )
                })
                .collect()
        };
        for (id, url, path, custom_active) in pending {
            let pages: Vec<Rc<Page>> = self
                .browser
                .borrow()
                .tabs
                .iter()
                .filter_map(|tab| tab.webview.clone())
                .collect();
            let native_active = pages.iter().any(|page| page.has_download(&url));
            if native_active {
                for page in &pages {
                    page.pause_download(&url, false);
                }
            } else if custom_active {
                if let Some(handle) = self.browser.borrow().downloads_active.get(&id).cloned() {
                    handle.resume();
                }
            } else {
                let wake = self.browser.borrow().wake.clone();
                let handle = crate::download::spawn_download_resume(
                    &url,
                    std::path::PathBuf::from(&path),
                    true,
                    wake,
                );
                let mut browser = self.browser.borrow_mut();
                browser.downloads_active.insert(id, handle);
            }
            let mut browser = self.browser.borrow_mut();
            if let Some(entry) = browser.store.download_mut(id) {
                entry.held = false;
                entry.paused = false;
                entry.error.clear();
                entry.started = crate::timeutil::now_unix();
                browser.store.mark_downloads_dirty();
            }
        }
    }

    pub fn update_window_registry(&self) {
        let Some(window) = self.window() else { return; };
        let Ok(position) = window.outer_position() else { return; };
        let size = window.outer_size();
        let (title, active_url, active_title) = {
            let browser = self.browser.borrow();
            let tab = browser.active_tab();
            (
                tab.map(|tab| tab.display_title()).unwrap_or_default(),
                tab.and_then(|tab| tab.url.as_ref().map(|url| url.to_string())).unwrap_or_default(),
                tab.map(|tab| tab.title.clone()).unwrap_or_default(),
            )
        };
        let info = crate::windows::WindowInfo {
            id: crate::app::window_id(),
            pid: std::process::id(),
            title,
            x: position.x,
            y: position.y,
            width: size.width,
            height: size.height,
            updated: crate::timeutil::now_unix(),
            active_url,
            active_title,
        };
        crate::windows::update(&info);
    }

    pub fn unregister_window(&self) {
        crate::windows::remove(&crate::app::window_id());
    }

    pub fn receive_transfers(self: &Rc<Self>) {
        let pending = crate::windows::take_incoming(&crate::app::window_id());
        for tab in pending {
            let Ok(url) = Url::parse(&tab.url) else { continue; };
            self.new_tab();
            let index = self.browser.borrow().active;
            {
                let mut browser = self.browser.borrow_mut();
                if let Some(current) = browser.tabs.get_mut(index) {
                    current.title = tab.title.clone();
                    current.pinned = tab.pinned;
                    current.group = tab.group.clone();
                }
            }
            self.navigate_index(index, url);
        }
    }

    pub fn move_tab_to_window(self: &Rc<Self>, id: u64, target_window: &str) {
        let tab = {
            let browser = self.browser.borrow();
            browser.tabs.iter().find(|tab| tab.id == id).map(|tab| {
                crate::windows::TransferredTab {
                    url: tab.url.as_ref().map(|url| url.to_string()).unwrap_or_default(),
                    title: tab.title.clone(),
                    pinned: tab.pinned,
                    group: tab.group.clone(),
                }
            })
        };
        if let Some(tab) = tab {
            if tab.url.is_empty() {
                return;
            }
            crate::windows::send_tab(target_window, tab);
            self.close_tab(id);
            self.browser.borrow_mut().notice = "Вкладка перемещена в другое окно".to_owned();
            self.browser.borrow_mut().notice_until = Some(Instant::now() + std::time::Duration::from_secs(3));
            self.request_repaint();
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

    fn maybe_install_update(&self, url: &str, path: &str) -> bool {
        let (info, auto_update, auto_install, verify) = {
            let browser = self.browser.borrow();
            (
                browser.update_info.clone(),
                browser.settings.auto_update,
                browser.settings.auto_update_install,
                browser.settings.update_verify_checksum,
            )
        };
        let Some(info) = info else { return false; };
        if info.installer_url.as_deref() != Some(url) {
            return false;
        }
        if !auto_update || !auto_install {
            return false;
        }
        let mut message = String::new();
        if verify {
            match info.installer_sha256.as_deref() {
                Some(expected) => {
                    if let Err(err) = crate::updater::verify_file(std::path::Path::new(path), expected) {
                        message = format!("Обновление не установлено: {err}");
                        let mut browser = self.browser.borrow_mut();
                        browser.update_status = message.clone();
                        browser.notice = message;
                        browser.notice_until = Some(Instant::now() + std::time::Duration::from_secs(8));
                        drop(browser);
                        self.request_repaint();
                        return true;
                    }
                },
                None => {
                    message = "Обновление не установлено: в релизе нет SHA-256 установщика".to_owned();
                    let mut browser = self.browser.borrow_mut();
                    browser.update_status = message.clone();
                    browser.notice = message;
                    browser.notice_until = Some(Instant::now() + std::time::Duration::from_secs(8));
                    drop(browser);
                    self.request_repaint();
                    return true;
                },
            }
        }
        match crate::updater::install_update(std::path::Path::new(path)) {
            Ok(()) => {
                self.browser.borrow_mut().update_status = format!("Установщик {} запущен", info.version);
                self.save_session();
                self.browser.borrow_mut().quit_requested = true;
                self.egui_ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            },
            Err(err) => {
                let mut browser = self.browser.borrow_mut();
                browser.update_status = format!("Не удалось запустить установщик: {err}");
                browser.notice = browser.update_status.clone();
                browser.notice_until = Some(Instant::now() + std::time::Duration::from_secs(8));
                drop(browser);
                self.request_repaint();
            },
        }
        true
    }

    pub fn start_safe_browsing_update(self: &Rc<Self>) {
        {
            let mut browser = self.browser.borrow_mut();
            if browser.filter_checking {
                return;
            }
            browser.filter_checking = true;
            browser.filter_status = "Обновление базы безопасного просмотра…".to_owned();
        }
        self.request_repaint();
        let queue = self.web_queue.clone();
        let ctx = self.egui_ctx.clone();
        std::thread::spawn(move || {
            let result = crate::safebrowsing::refresh();
            crate::webview::push(&queue, WebEvent::SafeBrowsingUpdated(result), &ctx);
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
        let extra = self.browser.borrow().settings.filter_subscriptions.clone();
        std::thread::spawn(move || {
            let result = crate::adblock::update_filter_lists(&extra);
            crate::webview::push(&queue, WebEvent::FilterUpdated(result), &ctx);
        });
    }

    fn auto_open_download(&self, path: &str, mime: &str) {
        let (list, mime_list) = {
            let browser = self.browser.borrow();
            (
                browser.settings.auto_open_downloads.clone(),
                browser.settings.download_mime_open.clone(),
            )
        };
        let ext = std::path::Path::new(path)
            .extension()
            .and_then(|ext| ext.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        let inferred = mime_for_extension(&ext);
        let actual_mime = if mime.trim().is_empty() { inferred } else { mime.trim().to_ascii_lowercase() };
        let wanted_ext = !ext.is_empty()
            && list
                .split(|ch: char| ch == ',' || ch == ';' || ch.is_whitespace())
                .map(|item| item.trim().trim_start_matches('.').to_ascii_lowercase())
                .filter(|item| !item.is_empty())
                .any(|item| item == ext);
        let wanted_mime = !actual_mime.is_empty()
            && mime_list
                .split(|ch: char| ch == ',' || ch == ';' || ch.is_whitespace())
                .map(|item| item.trim().to_ascii_lowercase())
                .filter(|item| !item.is_empty())
                .any(|item| actual_mime == item || actual_mime.starts_with(&format!("{item}/")));
        if wanted_ext || wanted_mime {
            crate::filedialog::open_path(path);
        }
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
        if self.private_window.get() {
            return self.new_private_tab();
        }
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
        let newtab = {
            let browser = self.browser.borrow();
            let url = browser.settings.newtab_url.trim().to_owned();
            if url.is_empty() {
                None
            } else {
                normalize_url(&url, &browser.settings)
            }
        };
        if let Some(url) = newtab {
            let index = self.browser.borrow().active;
            self.navigate_index(index, url);
        }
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
        save_closed_tabs(&self.browser.borrow().closed_tabs);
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
        save_closed_tabs(&self.browser.borrow().closed_tabs);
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
        let id = crate::app::window_id();
        if id == "main" || id.is_empty() {
            profile_dir().join("session.json")
        } else {
            profile_dir().join(format!("session-{id}.json"))
        }
    }

    pub fn save_session(&self) {
        if self.private_window.get() {
            return;
        }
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
                    pinned: tab.pinned,
                    group: tab.group.clone(),
                    muted: tab.muted,
                    zoom: tab.zoom,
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
        let saved: Vec<(Url, String, bool, String, bool, f32)> = session
            .tabs
            .iter()
            .filter_map(|tab| {
                Url::parse(&tab.url).ok().map(|url| {
                    (
                        url,
                        tab.title.clone(),
                        tab.pinned,
                        tab.group.clone(),
                        tab.muted,
                        tab.zoom,
                    )
                })
            })
            .collect();
        if saved.is_empty() {
            return;
        }
        let active_index = {
            let mut browser = self.browser.borrow_mut();
            browser.tabs.clear();
            for (url, title, pinned, group, muted, zoom) in saved {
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
                tab.pinned = pinned;
                tab.group = group;
                tab.muted = muted;
                if zoom.is_finite() && zoom > 0.0 {
                    tab.zoom = zoom.clamp(ZOOM_MIN, ZOOM_MAX);
                }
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
                let dir = crate::app::private_profile_dir();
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
                if self.browser.borrow().tabs.get(index).is_some_and(|tab| tab.muted) {
                    page.set_muted(true);
                }
                self.load_extensions();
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
        let (settings, private, keyword_url) = {
            let browser = self.browser.borrow();
            let private = browser.active_tab().is_some_and(|tab| tab.private);
            let text = input.trim();
            let first = text.split_whitespace().next().unwrap_or("");
            let keyword = if first.is_empty() {
                None
            } else {
                browser
                    .store
                    .bookmarks
                    .iter()
                    .find(|bookmark| {
                        !bookmark.folder
                            && !bookmark.keyword.is_empty()
                            && bookmark.keyword.eq_ignore_ascii_case(first.trim_start_matches('@'))
                    })
                    .map(|bookmark| {
                        let rest = text[first.len()..].trim();
                        if rest.is_empty() {
                            bookmark.url.clone()
                        } else {
                            format!("{}?q={}", bookmark.url, url::form_urlencoded::byte_serialize(rest.as_bytes()).collect::<String>())
                        }
                    })
            };
            (browser.settings.clone(), private, keyword)
        };
        let url = if let Some(keyword) = keyword_url {
            Url::parse(&keyword).ok()
        } else {
            normalize_url_for(input, &settings, private)
        };
        let Some(url) = url else {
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
            Some("recent") => "Недавно закрытые",
            Some("permissions") => "Разрешения сайтов",
            Some("cookies") => "Cookie",
            Some("site") => "Настройки сайта",
            Some("extensions") => "Расширения",
            Some("userscripts") => "Скрипты и стили",
            Some("passkeys") => "Passkeys",
            Some("apps") => "Приложения",
            Some("source") => "Исходный код",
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
        let mut open_paths: Vec<(String, String)> = Vec::new();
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
                        open_paths.push((entry.path.clone(), entry.mime.clone()));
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
        drop(browser);
        for (path, mime) in open_paths {
            self.auto_open_download(&path, &mime);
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
            let host = browser
                .active_tab()
                .and_then(|tab| tab.url.as_ref())
                .and_then(|url| url.host_str().map(str::to_owned));
            if let Some(tab) = browser.active_tab_mut() {
                tab.zoom = new_zoom;
            }
            if let Some(host) = host {
                let default_zoom = browser.settings.default_zoom;
                if (new_zoom - default_zoom).abs() < 0.001 {
                    browser.permissions.set_zoom(&host, None);
                } else {
                    browser.permissions.set_zoom(&host, Some(new_zoom));
                }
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

    pub fn update_download_config(&self) {
        let browser = self.browser.borrow();
        if let Ok(mut config) = self.download_config.lock() {
            config.ask_where = browser.settings.ask_where_to_save;
            config.folder = browser.settings.download_folder.clone();
            config.queue_paused = browser.settings.download_queue_paused;
            config.schedule_start = browser.settings.download_schedule_start.clone();
            config.safe_browsing = browser.settings.safe_browsing;
            config.site_exceptions = browser.settings.site_exceptions.clone();
        }
    }

    pub fn rebuild_web_engine(self: &Rc<Self>, status: &str) {
        let (active, active_url) = {
            let browser = self.browser.borrow();
            let active = browser.active;
            let url = browser
                .tabs
                .get(active)
                .and_then(|tab| tab.url.clone())
                .filter(|url| url.scheme() != "waterwolf");
            (active, url)
        };
        {
            let mut browser = self.browser.borrow_mut();
            for tab in &mut browser.tabs {
                if tab.webview.is_some() {
                    tab.webview = None;
                    tab.shown = false;
                    tab.unloaded = tab
                        .url
                        .as_ref()
                        .is_some_and(|url| url.scheme() != "waterwolf");
                }
            }
            browser.webview_focused = false;
            browser.extensions_loaded = false;
            browser.notice = status.to_owned();
            browser.notice_until = Some(Instant::now() + std::time::Duration::from_secs(4));
            browser.settings_status_extra = status.to_owned();
        }
        self.aux_pages.borrow_mut().clear();
        *self.clear_worker.borrow_mut() = None;
        *self.web_environment.borrow_mut() = None;
        *self.private_context.borrow_mut() = None;
        let data_dir = profile_dir().join(if cfg!(target_os = "windows") {
            "WebView2"
        } else {
            "WebKit"
        });
        *self.web_context.borrow_mut() = wry::WebContext::new(Some(data_dir));
        if let Some(url) = active_url {
            self.create_webview_for_tab(active, url);
        } else {
            self.request_repaint();
        }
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

    fn aux_page(self: &Rc<Self>) -> Option<Rc<Page>> {
        if let Some(page) = self.active_page() {
            return Some(page);
        }
        if let Some(page) = self.aux_pages.borrow().first().cloned() {
            return Some(page);
        }
        let window = self.window()?;
        let settings_snapshot = self.browser.borrow().settings.clone();
        let page = {
            let mut context = self.web_context.borrow_mut();
            let environment = self.web_environment.borrow().clone();
            Page::new(
                window.as_ref(),
                &mut context,
                "about:blank",
                u64::MAX,
                self.web_queue.clone(),
                self.egui_ctx.clone(),
                &settings_snapshot,
                environment.as_ref(),
                self.download_config.clone(),
                false,
            )
        };
        if let Ok(page) = page {
            self.aux_pages.borrow_mut().push(page.clone());
            Some(page)
        } else {
            None
        }
    }

    fn open_internal_tab(self: &Rc<Self>, page: &str) {
        self.new_tab();
        self.open_internal(page);
    }

    fn set_permission_decision(&self, host: &str, kind: &str, allow: bool) {
        let mut browser = self.browser.borrow_mut();
        browser.permissions.set(host, kind, allow);
        crate::webview::set_permission_decision(host, kind, allow);
    }

    pub fn save_last_closed_window(&self) {
        let mut browser = self.browser.borrow_mut();
        let tabs: Vec<serde_json::Value> = browser
            .tabs
            .iter()
            .filter(|tab| !tab.private)
            .filter_map(|tab| {
                tab.url.as_ref().map(|url| {
                    serde_json::json!({"url": url.to_string(), "title": tab.title, "pinned": tab.pinned})
                })
            })
            .collect();
        if tabs.is_empty() {
            return;
        }
        let pairs: Vec<(String, String)> = browser
            .tabs
            .iter()
            .filter(|tab| !tab.private)
            .filter_map(|tab| {
                tab.url.as_ref().map(|url| {
                    (
                        url.to_string(),
                        if tab.title.is_empty() { tab.display_title() } else { tab.title.clone() },
                    )
                })
            })
            .collect();
        browser.last_closed_window = pairs;
        let body = serde_json::json!({"tabs": tabs, "closed_at": crate::timeutil::now_unix()}).to_string();
        let _ = std::fs::write(profile_dir().join("last_closed_window.json"), body);
    }

    pub fn record_closed_window(&self) {
        let tabs: Vec<(String, String)> = {
            let browser = self.browser.borrow();
            browser
                .tabs
                .iter()
                .filter(|tab| !tab.private)
                .filter_map(|tab| {
                    tab.url.as_ref().map(|url| {
                        (
                            url.to_string(),
                            if tab.title.is_empty() { tab.display_title() } else { tab.title.clone() },
                        )
                    })
                })
                .collect()
        };
        if tabs.is_empty() {
            return;
        }
        let mut browser = self.browser.borrow_mut();
        if browser.closed_windows.last().is_some_and(|entry| entry.tabs == tabs) {
            return;
        }
        browser.closed_windows.push(ClosedWindowEntry {
            tabs,
            closed_at: crate::timeutil::now_unix(),
        });
        if browser.closed_windows.len() > 15 {
            browser.closed_windows.remove(0);
        }
        save_closed_windows(&browser.closed_windows);
    }

    fn refresh_adblock_settings(&self) {
        let browser = self.browser.borrow();
        crate::webview::sync_permission_store(&browser.permissions);
        crate::adblock::set_allowlist(browser.settings.adblock_allowlist.clone());
        crate::adblock::set_log_enabled(browser.settings.adblock_log_enabled);
    }

    fn load_extensions(self: &Rc<Self>) {
        if !self.browser.borrow().settings.extensions_enabled {
            return;
        }
        if self.browser.borrow().extensions_loaded {
            return;
        }
        let dir = profile_dir().join("extensions");
        let _ = std::fs::create_dir_all(&dir);
        let mut folders: Vec<std::path::PathBuf> = Vec::new();
        if let Ok(entries) = std::fs::read_dir(&dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                if path.is_dir() && path.join("manifest.json").is_file() {
                    let folder = path
                        .file_name()
                        .and_then(|name| name.to_str())
                        .unwrap_or("")
                        .to_owned();
                    if !folder.is_empty() && !crate::extensions::is_disabled(&folder) {
                        folders.push(path);
                    }
                }
            }
        }
        folders.sort();
        if folders.is_empty() {
            self.browser.borrow_mut().extensions_loaded = true;
            return;
        }
        let Some(page) = self.aux_page() else {
            return;
        };
        let mut loaded = 0usize;
        for folder in &folders {
            if page.add_browser_extension(
                &folder.to_string_lossy(),
                self.web_queue.clone(),
                self.egui_ctx.clone(),
            ) {
                loaded += 1;
            }
        }
        let mut browser = self.browser.borrow_mut();
        browser.extensions_loaded = true;
        browser.extensions_status = format!("Загружено расширений: {loaded} из {}", folders.len());
        drop(browser);
        self.request_repaint();
    }

    fn apply_ui_scale(&self, scale: f32) {
        self.egui_ctx.set_zoom_factor(scale.clamp(0.75, 1.5));
        self.request_repaint();
    }

    fn check_safe_browsing(self: &Rc<Self>, url_text: &str) {
        let (enabled, host, checked, allowed) = {
            let browser = self.browser.borrow();
            let parsed = Url::parse(url_text).ok();
            let scheme = parsed.as_ref().map(|url| url.scheme().to_owned()).unwrap_or_default();
            let host = parsed
                .as_ref()
                .and_then(|url| url.host_str().map(|host| host.to_ascii_lowercase()))
                .unwrap_or_default();
            if !browser.settings.safe_browsing || host.is_empty() {
                return;
            }
            if scheme != "http" && scheme != "https" {
                return;
            }
            if host == "localhost"
                || host == "::1"
                || host == "127.0.0.1"
                || host.starts_with("192.168.")
                || host.starts_with("10.")
                || host.starts_with("172.16.")
                || host.starts_with("172.17.")
                || host.starts_with("172.18.")
                || host.starts_with("172.19.")
                || host.starts_with("172.2")
                || host.ends_with(".local")
                || host.parse::<std::net::IpAddr>().is_ok()
            {
                return;
            }
            (
                true,
                host.clone(),
                browser.safe_browsing_checked.contains(&host),
                browser.safe_browsing_allow.contains(&host),
            )
        };
        if !enabled || checked || allowed {
            return;
        }
        {
            let mut browser = self.browser.borrow_mut();
            browser.safe_browsing_checked.insert(host.clone());
        }
        let queue = self.web_queue.clone();
        let ctx = self.egui_ctx.clone();
        let url = url_text.to_owned();
        std::thread::spawn(move || {
            let endpoint = format!(
                "https://phish.sinking.yachts/v2/check/{}",
                url::form_urlencoded::byte_serialize(host.as_bytes()).collect::<String>()
            );
            let bad = match crate::net::http_get(&endpoint, Some("application/json"), 4096) {
                Ok(bytes) => {
                    let body = String::from_utf8_lossy(&bytes).trim().to_ascii_lowercase();
                    body == "true" || body.contains("\"true\"")
                },
                Err(_) => false,
            };
            crate::webview::push(
                &queue,
                WebEvent::SafeBrowsingResult { url, host, bad },
                &ctx,
            );
        });
    }

    fn request_search_suggestions(self: &Rc<Self>, query: String) {
        let query = query.trim().to_owned();
        if query.is_empty() {
            let mut browser = self.browser.borrow_mut();
            browser.omni_provider_pending = false;
            browser.omni_provider_query.clear();
            browser.omni_provider_suggestions.clear();
            return;
        }
        let (suggest_template, template) = {
            let browser = self.browser.borrow();
            if !browser.settings.search_suggestions_enabled {
                return;
            }
            let template = browser.settings.search_template.clone();
            let custom = browser
                .settings
                .custom_search_engines
                .iter()
                .find(|engine| engine.template == template)
                .map(|engine| engine.suggest_template.clone())
                .unwrap_or_default();
            (custom, template)
        };
        {
            let mut browser = self.browser.borrow_mut();
            if browser.omni_provider_pending && browser.omni_provider_query == query {
                return;
            }
            browser.omni_provider_query = query.clone();
            browser.omni_provider_pending = true;
        }
        let queue = self.web_queue.clone();
        let ctx = self.egui_ctx.clone();
        std::thread::spawn(move || {
            let encoded: String = url::form_urlencoded::byte_serialize(query.as_bytes()).collect();
            let url = if !suggest_template.is_empty() && suggest_template.contains("%s") {
                suggest_template.replacen("%s", &encoded, 1)
            } else if template.contains("google.") {
                format!("https://suggestqueries.google.com/complete/search?client=firefox&q={encoded}")
            } else if template.contains("bing.") {
                format!("https://api.bing.com/osjson.aspx?query={encoded}")
            } else if template.contains("duckduckgo.") {
                format!("https://duckduckgo.com/ac/?q={encoded}&type=list")
            } else {
                String::new()
            };
            let mut suggestions: Vec<String> = Vec::new();
            if !url.is_empty() {
                if let Ok(bytes) = crate::net::http_get(&url, None, 256 * 1024) {
                    let text = String::from_utf8_lossy(&bytes);
                    if let Ok(value) = serde_json::from_str::<serde_json::Value>(&text) {
                        let list = value
                            .get(1)
                            .and_then(|v| v.as_array())
                            .or_else(|| value.as_array());
                        if let Some(list) = list {
                            for item in list {
                                if let Some(text) = item.as_str() {
                                    suggestions.push(text.to_owned());
                                } else if let Some(text) = item.get("phrase").and_then(|v| v.as_str()) {
                                    suggestions.push(text.to_owned());
                                }
                            }
                        }
                    }
                }
            }
            suggestions.truncate(8);
            crate::webview::push(&queue, WebEvent::SearchSuggestions(query, suggestions), &ctx);
        });
    }

    // ── Actions ───────────────────────────────────────────────────────────

    pub fn perform(self: &Rc<Self>, action: Action) {
        match action {
            Action::NewTab => {
                self.new_tab();
            },
            Action::NewPrivateTab => {
                crate::app::launch_new_window(&[], true, None, None, false);
            },
            Action::CloseTab(id) => {
                let dirty = self.browser.borrow().tabs.iter().any(|tab| tab.id == id && tab.dirty);
                if dirty {
                    self.browser.borrow_mut().confirm_close_tab = Some(id);
                    self.request_repaint();
                } else {
                    self.close_tab(id);
                }
            },
            Action::CloseActiveTab => {
                let (id, dirty) = self
                    .browser
                    .borrow()
                    .active_tab()
                    .map(|tab| (tab.id, tab.dirty))
                    .unwrap_or((0, false));
                if id != 0 {
                    if dirty {
                        self.browser.borrow_mut().confirm_close_tab = Some(id);
                        self.request_repaint();
                    } else {
                        self.close_tab(id);
                    }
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
                browser.profile_menu_open = false;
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
                title,
                notes,
                totp_secret,
            } => {
                let totp_secret = crate::passwords::parse_totp(&totp_secret)
                    .map(|params| params.secret)
                    .unwrap_or_else(|| totp_secret.trim().replace(' ', "").to_ascii_uppercase());
                let mut browser = self.browser.borrow_mut();
                if browser.passwords.locked {
                    browser.password_status = "Хранилище заблокировано — введите мастер-пароль".to_owned();
                    drop(browser);
                    self.request_repaint();
                    return;
                }
                if browser.passwords.add_or_update(&host, &username, &password) {
                    browser.vault_last_activity = Instant::now();
                    let normalized = crate::passwords::normalize_host(&host);
                    if let Some(entry) = browser
                        .passwords
                        .entries
                        .iter()
                        .find(|entry| entry.host == normalized && entry.username == username.trim())
                        .map(|entry| entry.id.clone())
                    {
                        if !title.trim().is_empty()
                            || !notes.trim().is_empty()
                            || !totp_secret.trim().is_empty()
                        {
                            browser.passwords.update_entry(
                                &entry,
                                &host,
                                &username,
                                &password,
                                &title,
                                &notes,
                                &totp_secret,
                            );
                        }
                    }
                    browser.password_status = format!(
                        "Пароль для {} сохранён (зашифрован)",
                        crate::passwords::normalize_host(&host)
                    );
                    browser.password_host_input.clear();
                    browser.password_user_input.clear();
                    browser.password_pass_input.clear();
                    browser.password_title_input.clear();
                    browser.password_notes_input.clear();
                    browser.password_totp_input.clear();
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
            Action::OpenProfileMenu => {
                let mut browser = self.browser.borrow_mut();
                browser.profile_menu_open = true;
                browser.menu_open = false;
                browser.site_info_open = false;
                browser.downloads_popover = false;
            },
            Action::NewWindow => {
                crate::app::launch_new_window(&[], false, None, None, false);
            },
            Action::NewPrivateWindow => {
                crate::app::launch_new_window(&[], true, None, None, false);
            },
            Action::NewGuestWindow => {
                crate::app::launch_guest_window();
            },
            Action::MoveTabToNewWindow(id) => {
                let url = self
                    .browser
                    .borrow()
                    .tabs
                    .iter()
                    .find(|tab| tab.id == id)
                    .and_then(|tab| tab.url.as_ref().map(|url| url.to_string()));
                if let Some(url) = url {
                    crate::app::launch_new_window(&[url], false, None, None, false);
                    self.close_tab(id);
                }
            },
            Action::ReopenClosedWindow => {
                crate::app::launch_new_window(&[], false, None, None, true);
            },
            Action::SwitchProfile(name) => {
                if crate::app::launch_profile(&name) {
                    self.browser.borrow_mut().quit_requested = true;
                    self.egui_ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
            },
            Action::CreateProfile(name) => {
                match crate::profiles::create(&name) {
                    Ok(clean) => {
                        let mut browser = self.browser.borrow_mut();
                        browser.notice = format!("Профиль «{clean}» создан");
                        browser.notice_until = Some(Instant::now() + std::time::Duration::from_secs(4));
                        browser.settings_profile_new_name.clear();
                    },
                    Err(err) => {
                        let mut browser = self.browser.borrow_mut();
                        browser.notice = err;
                        browser.notice_until = Some(Instant::now() + std::time::Duration::from_secs(4));
                    },
                }
                self.request_repaint();
            },
            Action::DeleteProfile(name) => {
                let active = crate::app::active_profile_name();
                let message = if name == active {
                    "Нельзя удалить профиль, который сейчас открыт".to_owned()
                } else {
                    match crate::profiles::delete(&name) {
                        Ok(()) => format!("Профиль «{name}» удалён"),
                        Err(err) => err,
                    }
                };
                let mut browser = self.browser.borrow_mut();
                browser.notice = message;
                browser.notice_until = Some(Instant::now() + std::time::Duration::from_secs(4));
                drop(browser);
                self.request_repaint();
            },
            Action::InstallSiteApp { url, title } => {
                let result = crate::pwa::install(&title, &url, None, "png");
                let mut browser = self.browser.borrow_mut();
                match result {
                    Ok(app) => {
                        browser.pwa_status = format!("Приложение «{}» установлено", app.name);
                        browser.notice = browser.pwa_status.clone();
                    },
                    Err(err) => {
                        browser.pwa_status = format!("Не удалось установить приложение: {err}");
                        browser.notice = browser.pwa_status.clone();
                    },
                }
                browser.notice_until = Some(Instant::now() + std::time::Duration::from_secs(5));
                drop(browser);
                self.request_repaint();
            },
            Action::InstallCurrentSiteApp => {
                let Some(page) = self.active_page() else {
                    self.browser.borrow_mut().notice = "Откройте сайт, который хотите установить".to_owned();
                    self.request_repaint();
                    return;
                };
                let page_url = self
                    .browser
                    .borrow()
                    .active_tab()
                    .and_then(|tab| tab.url.as_ref().map(|url| url.to_string()))
                    .unwrap_or_default();
                let title = self
                    .browser
                    .borrow()
                    .active_tab()
                    .map(|tab| tab.display_title())
                    .unwrap_or_default();
                let queue = self.web_queue.clone();
                let ctx = self.egui_ctx.clone();
                let script = r#"(function(){var l=document.querySelector('link[rel="manifest"]');return JSON.stringify({manifest:l?l.href:'',title:document.title||''});})()"#;
                page.cdp_eval_json(script, move |result| {
                    let data = result
                        .ok()
                        .and_then(|value| value.as_str().and_then(|raw| serde_json::from_str::<serde_json::Value>(raw).ok()))
                        .unwrap_or_default();
                    let manifest_url = data.get("manifest").and_then(|v| v.as_str()).unwrap_or("").to_owned();
                    let page_title = data
                        .get("title")
                        .and_then(|v| v.as_str())
                        .filter(|title| !title.trim().is_empty())
                        .unwrap_or(&title)
                        .to_owned();
                    let install = move || {
                        let mut name = page_title.clone();
                        let mut start_url = page_url.clone();
                        let mut icon_bytes: Option<Vec<u8>> = None;
                        let mut icon_ext = "png".to_owned();
                        if !manifest_url.is_empty() {
                            if let Ok(bytes) = crate::net::http_get(&manifest_url, None, 512 * 1024) {
                                let raw = String::from_utf8_lossy(&bytes);
                                if let Some(manifest) = crate::pwa::parse_manifest(&raw, &page_url) {
                                    if !manifest.name.is_empty() {
                                        name = manifest.name;
                                    }
                                    start_url = manifest.start_url;
                                    if let Some(icon_url) = manifest.icon_url {
                                        if let Ok(icon) = crate::net::http_get(&icon_url, None, 2 * 1024 * 1024) {
                                            icon_ext = icon_url
                                                .rsplit('.')
                                                .next()
                                                .unwrap_or("png")
                                                .split(['?', '#'])
                                                .next()
                                                .unwrap_or("png")
                                                .to_ascii_lowercase();
                                            icon_bytes = Some(icon);
                                        }
                                    }
                                }
                            }
                        }
                        let result = crate::pwa::install(&name, &start_url, icon_bytes.as_deref(), &icon_ext);
                        crate::webview::push(&queue, WebEvent::Notice(match result {
                            Ok(app) => format!("Приложение «{}» установлено", app.name),
                            Err(err) => format!("Не удалось установить приложение: {err}"),
                        }), &ctx);
                    };
                    std::thread::spawn(install);
                });
            },
            Action::OpenAppsPage => self.open_internal("apps"),
            Action::OpenSiteApp(id) => {
                let apps = crate::pwa::list();
                if let Some(app) = apps.iter().find(|app| app.id == id) {
                    crate::pwa::open(app);
                }
            },
            Action::RemoveSiteApp(id) => {
                let result = crate::pwa::remove(&id);
                let mut browser = self.browser.borrow_mut();
                browser.pwa_status = match result {
                    Ok(()) => "Приложение удалено".to_owned(),
                    Err(err) => err,
                };
                browser.notice = browser.pwa_status.clone();
                browser.notice_until = Some(Instant::now() + std::time::Duration::from_secs(4));
                drop(browser);
                self.request_repaint();
            },
            Action::OpenAppWindow(url) => {
                crate::app::launch_new_window(&[], false, None, Some(&url), false);
            },
            Action::TogglePinTab(id) => {
                let mut browser = self.browser.borrow_mut();
                if let Some(index) = browser.tab_index(id) {
                    browser.tabs[index].pinned = !browser.tabs[index].pinned;
                    browser.session_dirty = true;
                }
                drop(browser);
                self.request_repaint();
            },
            Action::SetTabGroup { id, group } => {
                let mut browser = self.browser.borrow_mut();
                if let Some(index) = browser.tab_index(id) {
                    browser.tabs[index].group = group.trim().to_owned();
                    browser.session_dirty = true;
                }
                drop(browser);
                self.request_repaint();
            },
            Action::ToggleMuteTab(id) => {
                let (page, muted) = {
                    let mut browser = self.browser.borrow_mut();
                    if let Some(index) = browser.tab_index(id) {
                        browser.tabs[index].muted = !browser.tabs[index].muted;
                        (browser.tabs[index].webview.clone(), browser.tabs[index].muted)
                    } else {
                        (None, false)
                    }
                };
                if let Some(page) = page {
                    page.set_muted(muted);
                }
                self.request_repaint();
            },
            Action::OpenTabSearch => {
                {
                    let mut browser = self.browser.borrow_mut();
                    browser.tab_search_open = true;
                    browser.tab_search_query.clear();
                    browser.menu_open = false;
                    browser.webview_focused = false;
                    browser.address_editing = false;
                    browser.surrender_focus = true;
                }
                self.sync_tabs();
                self.focus_chrome();
                self.request_repaint();
            },
            Action::CloseTabSearch => {
                self.browser.borrow_mut().tab_search_open = false;
                self.browser.borrow_mut().tab_search_query.clear();
                self.request_repaint();
            },
            Action::ConfirmCloseTab(id) => {
                self.browser.borrow_mut().confirm_close_tab = None;
                self.close_tab(id);
            },
            Action::CancelCloseTab => {
                self.browser.borrow_mut().confirm_close_tab = None;
                self.request_repaint();
            },
            Action::ViewSource => {
                if let Some(page) = self.active_page() {
                    page.fetch_source(self.web_queue.clone(), self.egui_ctx.clone());
                } else {
                    let mut browser = self.browser.borrow_mut();
                    browser.notice = "Нет загруженной страницы для просмотра исходного кода".to_owned();
                    browser.notice_until = Some(Instant::now() + std::time::Duration::from_secs(3));
                }
            },
            Action::ReaderMode => {
                if let Some(page) = self.active_page() {
                    page.eval(crate::compat::reader_script());
                    let mut browser = self.browser.borrow_mut();
                    browser.notice = "Режим чтения включён; повторное нажатие вернёт страницу".to_owned();
                    browser.notice_until = Some(Instant::now() + std::time::Duration::from_secs(3));
                }
            },
            Action::TranslatePage(lang) => {
                let Some(page) = self.active_page() else { return; };
                let lang = if crate::translate::supported_language(&lang) { lang } else { "ru".to_owned() };
                let page_restore = page.clone();
                let page_collect = page.clone();
                let queue = self.web_queue.clone();
                let ctx = self.egui_ctx.clone();
                let tab_id = page.tab_id;
                page_restore.cdp_eval_json(crate::translate::restore_script(), move |result| {
                    let restored = result
                        .ok()
                        .and_then(|value| value.as_i64().or_else(|| value.as_u64().map(|v| v as i64)))
                        .unwrap_or(0);
                    if restored > 0 {
                        crate::webview::push(
                            &queue,
                            WebEvent::Notice("Показан оригинальный текст".to_owned()),
                            &ctx,
                        );
                        return;
                    }
                    let queue2 = queue.clone();
                    let ctx2 = ctx.clone();
                    page_collect.cdp_eval_json(crate::translate::collect_script(), move |result| {
                        let texts: Vec<String> = result
                            .ok()
                            .and_then(|value| {
                                value.as_str().and_then(|raw| serde_json::from_str::<Vec<String>>(raw).ok())
                            })
                            .unwrap_or_default();
                        if texts.is_empty() {
                            crate::webview::push(
                                &queue2,
                                WebEvent::Notice("На странице не найден текст для перевода".to_owned()),
                                &ctx2,
                            );
                            return;
                        }
                        std::thread::spawn(move || {
                            let translated = crate::translate::translate_all(&texts, &lang);
                            let payload = match translated {
                                Ok(translated) => Ok((texts, translated, lang)),
                                Err(err) => Err(err),
                            };
                            crate::webview::push(&queue2, WebEvent::TranslationDone(tab_id, payload), &ctx2);
                        });
                    });
                });
            },
            Action::PictureInPicture => {
                if let Some(page) = self.active_page() {
                    page.eval_with_gesture(crate::compat::pip_script());
                    page.eval(crate::compat::pip_script());
                }
            },
            Action::PrintSelection => {
                if let Some(page) = self.active_page() {
                    page.eval(crate::compat::print_selection_script());
                }
            },
            Action::SavePageHtml | Action::SavePageMhtml => {
                let mhtml = matches!(action, Action::SavePageMhtml);
                let Some(page) = self.active_page() else {
                    return;
                };
                let Some(window) = self.window() else {
                    return;
                };
                let stem = self.safe_file_stem("page");
                let name = format!("{stem}.{}", if mhtml { "mhtml" } else { "html" });
                if let Some(path) = crate::filedialog::pick_save_path(window.as_ref(), &name) {
                    page.save_page(&path.to_string_lossy(), mhtml, self.web_queue.clone(), self.egui_ctx.clone());
                }
            },
            Action::OpenFileDialog => {
                let Some(window) = self.window() else {
                    return;
                };
                let filters: Vec<String> = vec![
                    "html".to_owned(),
                    "htm".to_owned(),
                    "xhtml".to_owned(),
                    "pdf".to_owned(),
                    "txt".to_owned(),
                ];
                if let Some(paths) = crate::filedialog::pick_files(window.as_ref(), &filters, true, false) {
                    for path in paths {
                        if let Ok(url) = Url::from_file_path(&path) {
                            self.open_url_new_tab(url.as_str());
                        }
                    }
                }
            },
            Action::HardReload => {
                if let Some(page) = self.active_page() {
                    page.hard_reload();
                }
            },
            Action::ToggleCaretBrowsing => {
                let mut browser = self.browser.borrow_mut();
                let caret = !browser.settings.caret_browsing;
                let reduced = browser.settings.reduced_motion;
                browser.settings.set_ui_toggles(reduced, caret);
                browser.notice = if caret { "Режим каретки включён".to_owned() } else { "Режим каретки выключен".to_owned() };
                browser.notice_until = Some(Instant::now() + std::time::Duration::from_secs(3));
                drop(browser);
                self.apply_page_prefs_all();
                self.request_repaint();
            },
            Action::CopyLink => {
                let url = self
                    .browser
                    .borrow()
                    .active_tab()
                    .and_then(|tab| tab.url.as_ref().map(|url| url.to_string()));
                if let Some(url) = url {
                    self.egui_ctx.copy_text(url);
                    let mut browser = self.browser.borrow_mut();
                    browser.notice = "Ссылка скопирована".to_owned();
                    browser.notice_until = Some(Instant::now() + std::time::Duration::from_secs(2));
                }
            },
            Action::RequestSuggestions(query) => {
                self.request_search_suggestions(query);
            },
            Action::AddCustomSearchEngine { name, keyword, template } => {
                let template = template.trim().to_owned();
                if template.is_empty() {
                    return;
                }
                let template = if template.contains("%s") { template } else { format!("{template}%s") };
                let mut browser = self.browser.borrow_mut();
                browser.settings.custom_search_engines.push(crate::settings::SearchEngineDef {
                    name: if name.trim().is_empty() { "Поиск".to_owned() } else { name.trim().to_owned() },
                    keyword: keyword.trim().trim_start_matches('@').to_owned(),
                    template,
                    suggest_template: String::new(),
                });
                browser.settings.save();
                browser.settings_engine_name_input.clear();
                browser.settings_engine_keyword_input.clear();
                browser.settings_engine_template_input.clear();
                browser.settings_engine_suggest_input.clear();
                browser.settings_engine_edit_index = None;
                browser.notice = "Поисковик добавлен".to_owned();
                browser.notice_until = Some(Instant::now() + std::time::Duration::from_secs(3));
                drop(browser);
                self.request_repaint();
            },
            Action::RemoveCustomSearchEngine(index) => {
                let mut browser = self.browser.borrow_mut();
                if index < browser.settings.custom_search_engines.len() {
                    browser.settings.custom_search_engines.remove(index);
                    browser.settings.save();
                }
                drop(browser);
                self.request_repaint();
            },
            Action::SetPrivateSearch { template, name } => {
                self.browser.borrow_mut().settings.set_private_search(&template, &name);
                self.request_repaint();
            },
            Action::AddBookmark { url, title, parent } => {
                let mut browser = self.browser.borrow_mut();
                let id = browser.store.add_bookmark(&url, &title, &parent);
                browser.store.save_if_dirty();
                browser.bookmark_edit = None;
                browser.notice = if browser.store.bookmark_by_id(&id).is_some() {
                    "Закладка добавлена".to_owned()
                } else {
                    "Не удалось добавить закладку".to_owned()
                };
                browser.notice_until = Some(Instant::now() + std::time::Duration::from_secs(3));
                drop(browser);
                self.request_repaint();
            },
            Action::AddBookmarkFolder { name, parent } => {
                let mut browser = self.browser.borrow_mut();
                let id = browser.store.add_bookmark_folder(&name, &parent);
                browser.store.save_if_dirty();
                browser.bookmark_folder = id;
                browser.bookmark_edit = None;
                drop(browser);
                self.request_repaint();
            },
            Action::UpdateBookmark { id, title, url, keyword, parent } => {
                let mut browser = self.browser.borrow_mut();
                browser.store.update_bookmark(&id, &title, &url, &keyword, &parent);
                browser.store.save_if_dirty();
                browser.bookmark_edit = None;
                drop(browser);
                self.request_repaint();
            },
            Action::RemoveBookmarkById(id) => {
                let mut browser = self.browser.borrow_mut();
                browser.store.remove_bookmark_by_id(&id);
                browser.store.save_if_dirty();
                drop(browser);
                self.request_repaint();
            },
            Action::OpenAllBookmarks(parent) => {
                let urls = {
                    let browser = self.browser.borrow();
                    let mut out: Vec<String> = Vec::new();
                    fn collect(store: &crate::store::Store, parent: &str, out: &mut Vec<String>) {
                        for item in store.bookmarks_in(parent) {
                            if item.folder {
                                collect(store, &item.id, out);
                            } else if item.url.starts_with("http") {
                                out.push(item.url.clone());
                            }
                        }
                    }
                    collect(&browser.store, &parent, &mut out);
                    out
                };
                for url in urls {
                    self.open_url_new_tab(&url);
                }
            },
            Action::SetBookmarkFolder(id) => {
                self.browser.borrow_mut().bookmark_folder = id;
                self.request_repaint();
            },
            Action::ToggleBookmarksBar => {
                let mut browser = self.browser.borrow_mut();
                let show = !browser.settings.show_bookmarks_bar;
                browser.settings.set_show_bookmarks_bar(show);
                drop(browser);
                self.request_repaint();
            },
            Action::ExportBookmarks => {
                let Some(window) = self.window() else { return; };
                if let Some(path) = crate::filedialog::pick_save_path(window.as_ref(), "bookmarks.html") {
                    let html = crate::transfer::bookmarks_html(&self.browser.borrow().store);
                    let message = match std::fs::write(&path, html) {
                        Ok(()) => format!("Закладки сохранены: {}", path.to_string_lossy()),
                        Err(err) => format!("Не удалось сохранить закладки: {err}"),
                    };
                    let mut browser = self.browser.borrow_mut();
                    browser.notice = message;
                    browser.notice_until = Some(Instant::now() + std::time::Duration::from_secs(4));
                }
            },
            Action::ImportBookmarks => {
                let Some(window) = self.window() else { return; };
                if let Some(paths) = crate::filedialog::pick_files(window.as_ref(), &[], false, false) {
                    if let Some(path) = paths.first() {
                        let count = std::fs::read_to_string(path)
                            .map(|raw| crate::transfer::import_bookmarks_html(&mut self.browser.borrow_mut().store, &raw))
                            .unwrap_or(0);
                        self.browser.borrow_mut().store.save_if_dirty();
                        let mut browser = self.browser.borrow_mut();
                        browser.notice = format!("Импортировано закладок: {count}");
                        browser.notice_until = Some(Instant::now() + std::time::Duration::from_secs(4));
                    }
                }
            },
            Action::ImportFirefoxData => {
                let result = crate::transfer::import_firefox_data(&mut self.browser.borrow_mut().store);
                let mut browser = self.browser.borrow_mut();
                match result {
                    Ok((history, bookmarks)) => {
                        browser.notice = format!("Из Firefox импортировано: история {history}, закладки {bookmarks}");
                        browser.store.save_if_dirty();
                    },
                    Err(err) => browser.notice = err,
                }
                browser.notice_until = Some(Instant::now() + std::time::Duration::from_secs(5));
            },
            Action::ImportChromiumData => {
                let result = crate::transfer::import_chromium_data(&mut self.browser.borrow_mut().store);
                let mut browser = self.browser.borrow_mut();
                match result {
                    Ok((history, bookmarks)) => {
                        browser.notice = format!("Из Chromium-браузеров импортировано: история {history}, закладки {bookmarks}");
                        browser.store.save_if_dirty();
                    },
                    Err(err) => browser.notice = err,
                }
                browser.notice_until = Some(Instant::now() + std::time::Duration::from_secs(5));
            },
            Action::ExportHistory => {
                let Some(window) = self.window() else { return; };
                if let Some(path) = crate::filedialog::pick_save_path(window.as_ref(), "history.html") {
                    let text = if path.extension().and_then(|e| e.to_str()).is_some_and(|e| e.eq_ignore_ascii_case("json")) {
                        crate::transfer::history_json(&self.browser.borrow().store)
                    } else if path.extension().and_then(|e| e.to_str()).is_some_and(|e| e.eq_ignore_ascii_case("csv")) {
                        crate::transfer::history_csv(&self.browser.borrow().store)
                    } else {
                        crate::transfer::history_html(&self.browser.borrow().store)
                    };
                    let message = match std::fs::write(&path, text) {
                        Ok(()) => format!("История сохранена: {}", path.to_string_lossy()),
                        Err(err) => format!("Не удалось сохранить историю: {err}"),
                    };
                    let mut browser = self.browser.borrow_mut();
                    browser.notice = message;
                    browser.notice_until = Some(Instant::now() + std::time::Duration::from_secs(4));
                }
            },
            Action::ImportHistory => {
                let Some(window) = self.window() else { return; };
                if let Some(paths) = crate::filedialog::pick_files(window.as_ref(), &[], false, false) {
                    if let Some(path) = paths.first() {
                        let raw = std::fs::read_to_string(path).unwrap_or_default();
                        let count = if raw.trim_start().starts_with('[') {
                            crate::transfer::import_history_json(&mut self.browser.borrow_mut().store, &raw)
                        } else {
                            crate::transfer::import_history_html(&mut self.browser.borrow_mut().store, &raw)
                        };
                        self.browser.borrow_mut().store.save_if_dirty();
                        let mut browser = self.browser.borrow_mut();
                        browser.notice = format!("Импортировано записей истории: {count}");
                        browser.notice_until = Some(Instant::now() + std::time::Duration::from_secs(4));
                    }
                }
            },
            Action::ForgetHistoryHost(host) => {
                let removed = self.browser.borrow_mut().store.remove_history_host(&host);
                self.browser.borrow_mut().store.save_if_dirty();
                let mut browser = self.browser.borrow_mut();
                browser.notice = format!("Удалено записей сайта {host}: {removed}");
                browser.notice_until = Some(Instant::now() + std::time::Duration::from_secs(3));
            },
            Action::RemoveHistorySince(seconds) => {
                let removed = self.browser.borrow_mut().store.remove_history_since(seconds);
                self.browser.borrow_mut().store.save_if_dirty();
                let mut browser = self.browser.borrow_mut();
                browser.notice = format!("Удалено записей истории: {removed}");
                browser.notice_until = Some(Instant::now() + std::time::Duration::from_secs(3));
            },
            Action::OpenRecent => self.open_internal("recent"),
            Action::OpenPermissionsPage => self.open_internal("permissions"),
            Action::OpenCookiesPage => self.open_internal("cookies"),
            Action::OpenSiteSettingsPage => self.open_internal("site"),
            Action::FetchCookies(uri) => {
                let uri = uri.trim().to_owned();
                if uri.is_empty() {
                    return;
                }
                let uri = if uri.contains("://") { uri } else { format!("https://{uri}/") };
                if let Some(page) = self.aux_page() {
                    page.fetch_cookies(&uri, self.web_queue.clone(), self.egui_ctx.clone());
                    let mut browser = self.browser.borrow_mut();
                    browser.cookies_status = "Загрузка cookie…".to_owned();
                }
            },
            Action::FetchAllCookies => {
                if let Some(page) = self.aux_page() {
                    page.fetch_all_cookies(self.web_queue.clone(), self.egui_ctx.clone());
                    let mut browser = self.browser.borrow_mut();
                    browser.cookies_status = "Загрузка всех cookie…".to_owned();
                }
            },
            Action::DeleteCookie { name, uri } => {
                if let Some(page) = self.aux_page() {
                    if name.is_empty() {
                        page.delete_cookies_for_uri(&uri);
                    } else {
                        page.delete_cookie(&name, &uri);
                    }
                    if !uri.is_empty() {
                        page.fetch_cookies(&uri, self.web_queue.clone(), self.egui_ctx.clone());
                    }
                }
            },
            Action::DeleteAllCookies => {
                if let Some(page) = self.aux_page() {
                    page.delete_all_cookies();
                    let mut browser = self.browser.borrow_mut();
                    browser.cookies_view.clear();
                    browser.cookies_status = "Все cookie удалены".to_owned();
                    browser.notice = "Все cookie удалены".to_owned();
                    browser.notice_until = Some(Instant::now() + std::time::Duration::from_secs(3));
                }
            },
            Action::SaveCookie { original, cookie } => {
                let Some(page) = self.aux_page() else { return; };
                if let Some((name, domain, path, partition)) = original {
                    let mut params = serde_json::json!({
                        "name": name,
                        "domain": domain.trim_start_matches('.'),
                        "path": path,
                    });
                    if let Some(key) = parse_partition_key(&partition) {
                        params["partitionKey"] = key;
                    }
                    page.delete_cookie_json(&params, self.web_queue.clone(), self.egui_ctx.clone());
                }
                let params = cookie_to_cdp(&cookie);
                page.set_cookie_json(&params, self.web_queue.clone(), self.egui_ctx.clone());
                page.fetch_all_cookies(self.web_queue.clone(), self.egui_ctx.clone());
                let mut browser = self.browser.borrow_mut();
                browser.cookie_edit_key = None;
                browser.cookie_draft = CookieDraft::default();
                browser.cookies_status = "Cookie сохранено".to_owned();
            },
            Action::DeleteCookieCdp { name, domain, path, partition_key } => {
                let Some(page) = self.aux_page() else { return; };
                let mut params = serde_json::json!({
                    "name": name,
                    "domain": domain.trim_start_matches('.'),
                    "path": path,
                });
                if let Some(key) = parse_partition_key(&partition_key) {
                    params["partitionKey"] = key;
                }
                page.delete_cookie_json(&params, self.web_queue.clone(), self.egui_ctx.clone());
                page.fetch_all_cookies(self.web_queue.clone(), self.egui_ctx.clone());
            },
            Action::ExportCookies => {
                let Some(window) = self.window() else { return; };
                if let Some(path) = crate::filedialog::pick_save_path(window.as_ref(), "waterwolf-cookies.json") {
                    let list: Vec<serde_json::Value> = self
                        .browser
                        .borrow()
                        .cookies_view
                        .iter()
                        .map(|cookie| {
                            serde_json::json!({
                                "name": cookie.name,
                                "value": cookie.value,
                                "domain": cookie.domain,
                                "path": cookie.path,
                                "secure": cookie.secure,
                                "httpOnly": cookie.http_only,
                                "session": cookie.session,
                                "expires": cookie.expires,
                                "sameSite": cookie.same_site,
                                "partitionKey": cookie.partition_key,
                            })
                        })
                        .collect();
                    let message = match std::fs::write(&path, serde_json::to_string_pretty(&list).unwrap_or_else(|_| "[]".to_owned())) {
                        Ok(()) => format!("Cookie экспортированы: {}", path.to_string_lossy()),
                        Err(err) => format!("Не удалось экспортировать cookie: {err}"),
                    };
                    let mut browser = self.browser.borrow_mut();
                    browser.cookies_status = message.clone();
                    browser.notice = message;
                    browser.notice_until = Some(Instant::now() + std::time::Duration::from_secs(4));
                }
            },
            Action::ImportCookies => {
                let Some(window) = self.window() else { return; };
                let Some(paths) = crate::filedialog::pick_files(window.as_ref(), &[], false, false) else { return; };
                let Some(path) = paths.first() else { return; };
                let raw = std::fs::read_to_string(path).unwrap_or_default();
                let Ok(list) = serde_json::from_str::<Vec<serde_json::Value>>(&raw) else {
                    self.browser.borrow_mut().cookies_status = "Не удалось прочитать JSON cookie".to_owned();
                    self.request_repaint();
                    return;
                };
                let Some(page) = self.aux_page() else { return; };
                let mut count = 0usize;
                for item in &list {
                    let cookie = crate::webview::CookieInfo {
                        name: item.get("name").and_then(|v| v.as_str()).unwrap_or("").to_owned(),
                        value: item.get("value").and_then(|v| v.as_str()).unwrap_or("").to_owned(),
                        domain: item.get("domain").and_then(|v| v.as_str()).unwrap_or("").to_owned(),
                        path: item.get("path").and_then(|v| v.as_str()).unwrap_or("/").to_owned(),
                        secure: item.get("secure").and_then(|v| v.as_bool()).unwrap_or(false),
                        http_only: item.get("httpOnly").and_then(|v| v.as_bool()).unwrap_or(false),
                        session: item.get("session").and_then(|v| v.as_bool()).unwrap_or(true),
                        expires: item.get("expires").and_then(|v| v.as_f64()).unwrap_or(0.0),
                        same_site: item.get("sameSite").and_then(|v| v.as_str()).unwrap_or("").to_owned(),
                        partition_key: item.get("partitionKey").and_then(|v| v.as_str()).unwrap_or("").to_owned(),
                    };
                    if cookie.name.is_empty() || cookie.domain.is_empty() {
                        continue;
                    }
                    page.set_cookie_json(&cookie_to_cdp(&cookie), self.web_queue.clone(), self.egui_ctx.clone());
                    count += 1;
                }
                page.fetch_all_cookies(self.web_queue.clone(), self.egui_ctx.clone());
                let mut browser = self.browser.borrow_mut();
                browser.cookies_status = format!("Импортировано cookie: {count}");
                browser.notice = browser.cookies_status.clone();
                browser.notice_until = Some(Instant::now() + std::time::Duration::from_secs(4));
            },
            Action::ClearSiteForHost(host) => {
                let host = crate::permissions::normalize_host(&host);
                if host.is_empty() {
                    return;
                }
                if let Some(page) = self.aux_page() {
                    page.clear_site_data_for_host(&host, self.web_queue.clone(), self.egui_ctx.clone());
                    let mut browser = self.browser.borrow_mut();
                    browser.notice = format!("Данные сайта {host} очищены (cookie, localStorage, IndexedDB, кэш, service workers)");
                    browser.notice_until = Some(Instant::now() + std::time::Duration::from_secs(4));
                }
            },
            Action::OpenClearData => {
                let mut browser = self.browser.borrow_mut();
                browser.clear_data_open = true;
                browser.menu_open = false;
                browser.webview_focused = false;
                browser.surrender_focus = true;
                drop(browser);
                self.sync_tabs();
                self.focus_chrome();
                self.request_repaint();
            },
            Action::CloseClearData => {
                self.browser.borrow_mut().clear_data_open = false;
                self.request_repaint();
            },
            Action::ApplyClearData => {
                let options = self.browser.borrow().clear_data.clone();
                self.browser.borrow_mut().clear_data_open = false;
                let now = crate::timeutil::now_unix();
                {
                    let mut browser = self.browser.borrow_mut();
                    if options.history {
                        if options.range_secs == 0 {
                            browser.store.clear_history();
                        } else {
                            browser.store.remove_history_since(options.range_secs);
                        }
                    }
                    if options.downloads {
                        browser.store.clear_downloads();
                    }
                    if options.passwords {
                        browser.passwords.entries.clear();
                        browser.passwords.save();
                    }
                    if options.autofill {
                        browser.passwords.autofill.clear();
                        browser.passwords.save();
                    }
                    browser.store.save_if_dirty();
                    browser.clear_status = "Очистка данных…".to_owned();
                }
                if options.cookies || options.cache {
                    #[cfg(target_os = "windows")]
                    {
                        use webview2_com::Microsoft::Web::WebView2::Win32::*;
                        let mut kinds = COREWEBVIEW2_BROWSING_DATA_KINDS(0);
                        if options.cookies {
                            kinds |= COREWEBVIEW2_BROWSING_DATA_KINDS_COOKIES
                                | COREWEBVIEW2_BROWSING_DATA_KINDS_LOCAL_STORAGE
                                | COREWEBVIEW2_BROWSING_DATA_KINDS_INDEXED_DB
                                | COREWEBVIEW2_BROWSING_DATA_KINDS_SERVICE_WORKERS
                                | COREWEBVIEW2_BROWSING_DATA_KINDS_CACHE_STORAGE
                                | COREWEBVIEW2_BROWSING_DATA_KINDS_FILE_SYSTEMS
                                | COREWEBVIEW2_BROWSING_DATA_KINDS_WEB_SQL
                                | COREWEBVIEW2_BROWSING_DATA_KINDS_ALL_DOM_STORAGE
                                | COREWEBVIEW2_BROWSING_DATA_KINDS_ALL_SITE;
                        }
                        if options.cache {
                            kinds |= COREWEBVIEW2_BROWSING_DATA_KINDS_DISK_CACHE;
                        }
                        if let Some(page) = self.aux_page() {
                            let start = if options.range_secs > 0 { (now.saturating_sub(options.range_secs)) as f64 } else { 0.0 };
                            let end = if options.range_secs > 0 { now as f64 } else { 0.0 };
                            page.clear_browsing_data(kinds, start, end, self.web_queue.clone(), self.egui_ctx.clone());
                        }
                    }
                }
                let mut browser = self.browser.borrow_mut();
                browser.clear_status = "Данные очищены".to_owned();
                browser.notice = "Очистка данных завершена".to_owned();
                browser.notice_until = Some(Instant::now() + std::time::Duration::from_secs(3));
                drop(browser);
                self.request_repaint();
            },
            Action::RespondPermission { request_id, allow, remember } => {
                let pending = self.browser.borrow().pending_permission.clone();
                if let Some(pending) = pending {
                    if pending.request_id == request_id {
                        if remember {
                            self.set_permission_decision(&pending.host, &pending.kind, allow);
                        }
                        self.browser.borrow_mut().pending_permission = None;
                    }
                }
                crate::webview::complete_permission(request_id, allow);
                self.request_repaint();
            },
            Action::SetSitePermission { host, kind, allow } => {
                self.set_permission_decision(&host, &kind, allow);
                self.request_repaint();
            },
            Action::RemoveSitePermission { host, kind } => {
                let snapshot = {
                    let mut browser = self.browser.borrow_mut();
                    browser.permissions.remove(&host, &kind);
                    browser.permissions.clone()
                };
                crate::webview::sync_permission_store(&snapshot);
                self.request_repaint();
            },
            Action::ClearSitePermissions => {
                let snapshot = {
                    let mut browser = self.browser.borrow_mut();
                    browser.permissions.clear();
                    browser.permissions.clone()
                };
                crate::webview::sync_permission_store(&snapshot);
                self.request_repaint();
            },
            Action::SetSiteZoom { host, zoom } => {
                {
                    let mut browser = self.browser.borrow_mut();
                    browser.permissions.set_zoom(&host, zoom);
                    let normalized = crate::permissions::normalize_host(&host);
                    if browser
                        .active_tab()
                        .and_then(|tab| tab.url.as_ref())
                        .and_then(|url| url.host_str())
                        .map(crate::permissions::normalize_host)
                        .as_deref()
                        == Some(normalized.as_str())
                    {
                        if let Some(page) = self.active_page() {
                            let target = zoom.unwrap_or(browser.settings.default_zoom);
                            page.set_zoom(target);
                            if let Some(tab) = browser.active_tab_mut() {
                                tab.zoom = target;
                            }
                        }
                    }
                    let host_label = normalized;
                    browser.notice = match zoom {
                        Some(z) => format!("Масштаб для {host_label}: {}%", (z * 100.0).round() as i32),
                        None => format!("Масштаб для {host_label} сброшен"),
                    };
                    browser.notice_until = Some(Instant::now() + std::time::Duration::from_secs(3));
                }
                self.request_repaint();
            },
            Action::PauseDownload(id) => {
                let (url, legacy, active) = {
                    let browser = self.browser.borrow();
                    let entry = browser.store.downloads.iter().find(|entry| entry.id == id);
                    let url = entry.map(|entry| entry.url.clone());
                    let active = browser.downloads_active.get(&id).cloned();
                    (url, active.is_none(), active.is_some())
                };
                let _ = active;
                if let Some(handle) = self.browser.borrow().downloads_active.get(&id).cloned() {
                    handle.pause();
                } else if let Some(url) = url.as_deref() {
                    if legacy {
                        let pages: Vec<Rc<Page>> = self.browser.borrow().tabs.iter().filter_map(|tab| tab.webview.clone()).collect();
                        for page in pages {
                            page.pause_download(url, true);
                        }
                    }
                }
                let mut browser = self.browser.borrow_mut();
                if let Some(entry) = browser.store.download_mut(id) {
                    entry.paused = true;
                    browser.store.mark_downloads_dirty();
                }
                drop(browser);
                self.request_repaint();
            },
            Action::ResumeDownload(id) => {
                let url = {
                    let browser = self.browser.borrow();
                    if let Some(handle) = browser.downloads_active.get(&id).cloned() {
                        handle.resume();
                    }
                    browser.store.downloads.iter().find(|entry| entry.id == id).map(|entry| entry.url.clone())
                };
                if let Some(url) = url.as_deref() {
                    let pages: Vec<Rc<Page>> = self.browser.borrow().tabs.iter().filter_map(|tab| tab.webview.clone()).collect();
                    for page in pages {
                        page.pause_download(url, false);
                    }
                }
                let mut browser = self.browser.borrow_mut();
                if let Some(entry) = browser.store.download_mut(id) {
                    entry.paused = false;
                    browser.store.mark_downloads_dirty();
                }
                drop(browser);
                self.request_repaint();
            },
            Action::RetryDownload(id) => {
                let info = {
                    let browser = self.browser.borrow();
                    browser.store.downloads.iter().find(|entry| entry.id == id).map(|entry| {
                        (entry.url.clone(), entry.path.clone(), entry.filename.clone())
                    })
                };
                let Some((url, path, _filename)) = info else { return; };
                if url.is_empty() || path.is_empty() {
                    return;
                }
                let wake = self.browser.borrow().wake.clone();
                let handle = crate::download::spawn_download(&url, std::path::PathBuf::from(&path), wake);
                {
                    let mut browser = self.browser.borrow_mut();
                    browser.downloads_active.insert(id, handle);
                    if let Some(entry) = browser.store.download_mut(id) {
                        entry.state = "active".to_owned();
                        entry.received = 0;
                        entry.total = 0;
                        entry.error.clear();
                        entry.paused = false;
                        entry.started = crate::timeutil::now_unix();
                        entry.finished = 0;
                        browser.store.mark_downloads_dirty();
                    }
                }
                self.request_repaint();
            },
            Action::CopyDownloadUrl(id) => {
                let url = self
                    .browser
                    .borrow()
                    .store
                    .downloads
                    .iter()
                    .find(|entry| entry.id == id)
                    .map(|entry| entry.url.clone());
                if let Some(url) = url {
                    self.egui_ctx.copy_text(url);
                    let mut browser = self.browser.borrow_mut();
                    browser.notice = "Ссылка на файл скопирована".to_owned();
                    browser.notice_until = Some(Instant::now() + std::time::Duration::from_secs(2));
                }
            },
            Action::ClearDownloads => {
                let handles: Vec<crate::download::DownloadHandle> = self.browser.borrow_mut().downloads_active.drain().map(|(_, handle)| handle).collect();
                for handle in handles {
                    handle.cancel();
                }
                self.browser.borrow_mut().store.clear_downloads();
                self.browser.borrow_mut().store.save_if_dirty();
                self.request_repaint();
            },
            Action::ClearFinishedDownloads => {
                self.browser.borrow_mut().store.clear_finished_downloads();
                self.browser.borrow_mut().store.save_if_dirty();
                self.request_repaint();
            },
            Action::UpdatePassword { id, host, username, password, title, notes, totp_secret } => {
                let totp_secret = crate::passwords::parse_totp(&totp_secret)
                    .map(|params| params.secret)
                    .unwrap_or_else(|| totp_secret.trim().replace(' ', "").to_ascii_uppercase());
                let mut browser = self.browser.borrow_mut();
                if browser.passwords.locked {
                    browser.password_status = "Хранилище заблокировано — введите мастер-пароль".to_owned();
                    drop(browser);
                    self.request_repaint();
                    return;
                }
                if browser.passwords.update_entry(&id, &host, &username, &password, &title, &notes, &totp_secret) {
                    browser.vault_last_activity = Instant::now();
                    browser.password_status = format!("Пароль для {} обновлён", crate::passwords::normalize_host(&host));
                    browser.password_edit_id = None;
                    browser.password_host_input.clear();
                    browser.password_user_input.clear();
                    browser.password_pass_input.clear();
                    browser.password_title_input.clear();
                    browser.password_notes_input.clear();
                    browser.password_totp_input.clear();
                    browser.notice = "Пароль обновлён".to_owned();
                    browser.notice_until = Some(Instant::now() + std::time::Duration::from_secs(3));
                } else {
                    browser.password_status = "Не удалось обновить пароль: проверьте домен и пароль".to_owned();
                }
                drop(browser);
                self.request_repaint();
            },
            Action::AddAutofill { kind, label, fields } => {
                let parsed: Vec<(String, String)> = fields
                    .lines()
                    .filter_map(|line| {
                        let line = line.trim();
                        if line.is_empty() { return None; }
                        let (key, value) = line.split_once('=').or_else(|| line.split_once(':'))?;
                        Some((key.trim().to_owned(), value.trim().to_owned()))
                    })
                    .collect();
                let mut browser = self.browser.borrow_mut();
                if parsed.is_empty() {
                    browser.password_status = "Укажите поля в виде key=value (по одному на строку)".to_owned();
                } else {
                    browser.passwords.add_autofill(&kind, &label, parsed);
                    browser.autofill_label.clear();
                    browser.autofill_fields_input.clear();
                    browser.password_status = "Данные автозаполнения сохранены".to_owned();
                    browser.notice = "Данные автозаполнения сохранены".to_owned();
                    browser.notice_until = Some(Instant::now() + std::time::Duration::from_secs(3));
                }
                drop(browser);
                self.request_repaint();
            },
            Action::RemoveAutofill(id) => {
                self.browser.borrow_mut().passwords.remove_autofill(&id);
                self.request_repaint();
            },
            Action::GeneratePassword { length, uppercase, digits, symbols } => {
                let generated = crate::passwords::PasswordVault::generate_password(length, uppercase, digits, symbols);
                let mut browser = self.browser.borrow_mut();
                browser.password_pass_input = generated;
                browser.password_show = true;
                browser.password_status = "Пароль сгенерирован".to_owned();
                drop(browser);
                self.request_repaint();
            },
            Action::ExportPasswords => {
                let Some(window) = self.window() else { return; };
                if let Some(path) = crate::filedialog::pick_save_path(window.as_ref(), "waterwolf-passwords.json") {
                    let text = if path.extension().and_then(|e| e.to_str()).is_some_and(|e| e.eq_ignore_ascii_case("csv")) {
                        self.browser.borrow().passwords.export_csv()
                    } else {
                        self.browser.borrow().passwords.export_json()
                    };
                    let message = match std::fs::write(&path, text) {
                        Ok(()) => format!("Пароли экспортированы: {}", path.to_string_lossy()),
                        Err(err) => format!("Не удалось экспортировать пароли: {err}"),
                    };
                    let mut browser = self.browser.borrow_mut();
                    browser.password_status = message.clone();
                    browser.notice = message;
                    browser.notice_until = Some(Instant::now() + std::time::Duration::from_secs(4));
                }
            },
            Action::ImportPasswords => {
                let Some(window) = self.window() else { return; };
                if let Some(paths) = crate::filedialog::pick_files(window.as_ref(), &[], false, false) {
                    if let Some(path) = paths.first() {
                        let raw = std::fs::read_to_string(path).unwrap_or_default();
                        let count = if path.extension().and_then(|e| e.to_str()).is_some_and(|e| e.eq_ignore_ascii_case("csv")) || !raw.trim_start().starts_with('{') {
                            self.browser.borrow_mut().passwords.import_csv(&raw)
                        } else {
                            self.browser.borrow_mut().passwords.import_json(&raw)
                        };
                        let mut browser = self.browser.borrow_mut();
                        browser.password_status = format!("Импортировано записей: {count}");
                        browser.notice = format!("Импортировано записей паролей: {count}");
                        browser.notice_until = Some(Instant::now() + std::time::Duration::from_secs(4));
                    }
                }
            },
            Action::SetMasterPassword(password) => {
                let mut browser = self.browser.borrow_mut();
                if browser.passwords.locked {
                    browser.master_password_status = "Сначала разблокируйте хранилище".to_owned();
                    drop(browser);
                    self.request_repaint();
                    return;
                }
                match browser.passwords.set_master_password(&password) {
                    Ok(()) => {
                        browser.vault_unlocked = true;
                        browser.vault_last_activity = Instant::now();
                        browser.master_password_status = "Мастер-пароль установлен; хранилище перешифровано AES-256-GCM".to_owned();
                        browser.master_password_input.clear();
                        browser.notice = "Мастер-пароль установлен".to_owned();
                    },
                    Err(err) => browser.master_password_status = err.clone(),
                }
                browser.notice_until = Some(Instant::now() + std::time::Duration::from_secs(4));
                drop(browser);
                self.request_repaint();
            },
            Action::ClearMasterPassword => {
                let mut browser = self.browser.borrow_mut();
                if browser.passwords.locked {
                    browser.master_password_status = "Сначала разблокируйте хранилище".to_owned();
                    drop(browser);
                    self.request_repaint();
                    return;
                }
                match browser.passwords.clear_master_password() {
                    Ok(()) => {
                        browser.vault_unlocked = true;
                        browser.master_password_status = "Мастер-пароль удалён; хранилище снова защищено DPAPI".to_owned();
                        browser.notice = "Мастер-пароль удалён".to_owned();
                        browser.notice_until = Some(Instant::now() + std::time::Duration::from_secs(4));
                    },
                    Err(err) => browser.master_password_status = err,
                }
                drop(browser);
                self.request_repaint();
            },
            Action::UnlockVault(password) => {
                let mut browser = self.browser.borrow_mut();
                match browser.passwords.unlock(&password) {
                    Ok(()) => {
                        browser.vault_unlocked = true;
                        browser.vault_last_activity = Instant::now();
                        browser.master_password_input.clear();
                        browser.master_password_status = "Хранилище разблокировано (AES-256-GCM)".to_owned();
                    },
                    Err(err) => browser.master_password_status = err,
                }
                drop(browser);
                self.request_repaint();
            },
            Action::LockVault => {
                let mut browser = self.browser.borrow_mut();
                browser.passwords.lock();
                browser.vault_unlocked = false;
                browser.master_password_input.clear();
                browser.password_show = false;
                browser.password_edit_id = None;
                browser.master_password_status = "Хранилище заблокировано; данные удалены из памяти".to_owned();
                drop(browser);
                self.request_repaint();
            },
            Action::CheckEmailBreach(email) => {
                let email = email.trim().to_owned();
                if email.is_empty() {
                    return;
                }
                let key = self.browser.borrow().settings.hibp_api_key.trim().to_owned();
                let mut browser = self.browser.borrow_mut();
                browser.email_breach_status = "Проверка email в HaveIBeenPwned…".to_owned();
                if key.is_empty() {
                    browser.email_breach_status = "Для проверки email укажите API-ключ HaveIBeenPwned в настройках".to_owned();
                    drop(browser);
                    self.request_repaint();
                    return;
                }
                drop(browser);
                let queue = self.web_queue.clone();
                let ctx = self.egui_ctx.clone();
                std::thread::spawn(move || {
                    let encoded: String = url::form_urlencoded::byte_serialize(email.as_bytes()).collect();
                    let url = format!("https://haveibeenpwned.com/api/v3/breachedaccount/{encoded}?truncateResponse=false");
                    let result = crate::net::http_get_with_headers(
                        &url,
                        Some("application/json"),
                        1024 * 1024,
                        &[("hibp-api-key", key.as_str()), ("user-agent", "Waterwolf")],
                    )
                    .and_then(|bytes| {
                        let text = String::from_utf8_lossy(&bytes);
                        let value: serde_json::Value = serde_json::from_str(&text)
                            .map_err(|err| format!("ответ HIBP: {err}"))?;
                        let mut names = Vec::new();
                        if let Some(list) = value.as_array() {
                            for item in list {
                                if let Some(name) = item.get("Name").and_then(|v| v.as_str()) {
                                    names.push(name.to_owned());
                                }
                            }
                        }
                        Ok(names)
                    });
                    crate::webview::push(&queue, WebEvent::EmailBreachChecked(email, result), &ctx);
                });
                self.request_repaint();
            },
            Action::CheckPasswordBreach(password) => {
                if password.trim().is_empty() {
                    return;
                }
                let queue = self.web_queue.clone();
                let ctx = self.egui_ctx.clone();
                let hash = crate::passwords::sha1_hex(password.trim());
                let prefix = hash[..5].to_owned();
                let suffix = hash[5..].to_owned();
                self.browser.borrow_mut().password_status = "Проверка пароля в утечках…".to_owned();
                std::thread::spawn(move || {
                    let result = crate::net::http_get(
                        &format!("https://api.pwnedpasswords.com/range/{prefix}"),
                        None,
                        512 * 1024,
                    )
                    .map(|bytes| {
                        let text = String::from_utf8_lossy(&bytes);
                        text.lines()
                            .filter_map(|line| {
                                let (part, count) = line.split_once(':')?;
                                if part.trim().eq_ignore_ascii_case(&suffix) {
                                    count.trim().parse::<usize>().ok()
                                } else {
                                    None
                                }
                            })
                            .max()
                            .unwrap_or(0)
                    })
                    .map_err(|err| err);
                    crate::webview::push(&queue, WebEvent::BreachChecked(String::new(), result), &ctx);
                });
                self.request_repaint();
            },
            Action::SetHttpsOnly(enabled) => {
                let mut browser = self.browser.borrow_mut();
                browser.settings.set_https_only(enabled);
                drop(browser);
                self.apply_page_prefs_all();
                self.request_repaint();
            },
            Action::SetSecureDns(value) => {
                let mut browser = self.browser.borrow_mut();
                browser.settings.set_secure_dns(&value);
                browser.settings_secure_dns_input = value;
                drop(browser);
                self.rebuild_web_engine("Secure DNS применён");
            },
            Action::SetProxy { mode, server, bypass } => {
                let mut browser = self.browser.borrow_mut();
                browser.settings.set_proxy(&mode, &server, &bypass);
                browser.settings_proxy_server_input = server;
                browser.settings_proxy_bypass_input = bypass;
                drop(browser);
                self.rebuild_web_engine("Настройки прокси применены");
            },
            Action::SetProxyAuth { pac_url, username, password } => {
                let mut browser = self.browser.borrow_mut();
                browser.settings.set_proxy_auth(&pac_url, &username, &password);
                browser.settings_proxy_pac_input = browser.settings.proxy_pac_url.clone();
                browser.settings_proxy_user_input = browser.settings.proxy_username.clone();
                browser.settings_proxy_pass_input.clear();
                drop(browser);
                self.rebuild_web_engine("PAC и авторизация прокси применены");
            },
            Action::SetWebrtcProtected(enabled) => {
                let mut browser = self.browser.borrow_mut();
                browser.settings.set_webrtc_protected(enabled);
                drop(browser);
                self.rebuild_web_engine("Защита WebRTC применена");
            },
            Action::SetAutoplayBlocked(enabled) => {
                let mut browser = self.browser.borrow_mut();
                browser.settings.set_autoplay_blocked(enabled);
                drop(browser);
                self.apply_page_prefs_all();
                self.request_repaint();
            },
            Action::SetFingerprintProtection(enabled) => {
                let mut browser = self.browser.borrow_mut();
                browser.settings.set_fingerprint_protection(enabled);
                drop(browser);
                self.apply_page_prefs_all();
                self.request_repaint();
            },
            Action::SetCookieBannerBlock(enabled) => {
                let mut browser = self.browser.borrow_mut();
                browser.settings.set_cookie_banner_block(enabled);
                drop(browser);
                self.apply_page_prefs_all();
                self.request_repaint();
            },
            Action::SetSafeBrowsing(enabled) => {
                let mut browser = self.browser.borrow_mut();
                browser.settings.set_safe_browsing(enabled);
                drop(browser);
                self.update_download_config();
                if enabled {
                    self.start_safe_browsing_update();
                }
                self.request_repaint();
            },
            Action::SetAdblockAllowlist(text) => {
                let list: Vec<String> = text
                    .split(|ch: char| ch.is_whitespace() || ch == ',' || ch == ';')
                    .map(str::trim)
                    .filter(|item| !item.is_empty())
                    .map(|item| item.to_owned())
                    .collect();
                let mut browser = self.browser.borrow_mut();
                browser.settings.set_adblock_allowlist(list.clone());
                browser.settings_allowlist_input = list.join("\n");
                drop(browser);
                crate::adblock::set_allowlist(list);
                self.apply_page_prefs_all();
                self.request_repaint();
            },
            Action::SetFilterSubscriptions(text) => {
                let list: Vec<String> = text
                    .lines()
                    .map(str::trim)
                    .filter(|line| line.starts_with("http://") || line.starts_with("https://"))
                    .map(|line| line.to_owned())
                    .collect();
                let mut browser = self.browser.borrow_mut();
                browser.settings.filter_subscriptions = list.clone();
                browser.settings.save();
                browser.settings_subscriptions_input = list.join("\n");
                browser.notice = "Подписки сохранены".to_owned();
                browser.notice_until = Some(Instant::now() + std::time::Duration::from_secs(3));
                drop(browser);
                self.request_repaint();
            },
            Action::OpenCertManager => {
                #[cfg(target_os = "windows")]
                {
                    let _ = std::process::Command::new("cmd").args(["/C", "start", "", "certmgr.msc"]).spawn();
                }
            },
            Action::SetUiScale(scale) => {
                let mut browser = self.browser.borrow_mut();
                browser.settings.set_ui_scale(scale);
                let value = browser.settings.ui_scale;
                drop(browser);
                self.apply_ui_scale(value);
            },
            Action::SetThemePreset(preset) => {
                let mut browser = self.browser.borrow_mut();
                browser.settings.set_theme_preset(&preset);
                let light = browser.settings.light_theme;
                let scale = browser.settings.ui_scale;
                let preset = browser.settings.theme_preset.clone();
                drop(browser);
                theme::set_light(light);
                theme::set_preset(&preset);
                theme::configure(&self.egui_ctx);
                self.egui_ctx.set_zoom_factor(scale);
                self.request_repaint();
            },
            Action::SetUiLanguage(language) => {
                let mut browser = self.browser.borrow_mut();
                browser.settings.set_ui_language(&language);
                browser.notice = if language == "en" { "Interface language is not translated yet; setting saved".to_owned() } else { "Язык интерфейса сохранён".to_owned() };
                browser.notice_until = Some(Instant::now() + std::time::Duration::from_secs(3));
                drop(browser);
                self.request_repaint();
            },
            Action::SetReducedMotion(enabled) => {
                let mut browser = self.browser.borrow_mut();
                let caret = browser.settings.caret_browsing;
                browser.settings.set_ui_toggles(enabled, caret);
                drop(browser);
                let animation = if enabled { 0.0 } else { egui::Style::default().animation_time };
                self.egui_ctx.all_styles_mut(|style| style.animation_time = animation);
                self.apply_page_prefs_all();
                self.request_repaint();
            },
            Action::SetStartupMode(mode) => {
                self.browser.borrow_mut().settings.set_startup_mode(&mode);
                self.request_repaint();
            },
            Action::SetNewtabUrl(url) => {
                let mut browser = self.browser.borrow_mut();
                browser.settings.set_newtab_url(&url);
                browser.settings_newtab_input = browser.settings.newtab_url.clone();
                drop(browser);
                self.request_repaint();
            },
            Action::SetNewtabWallpaper(path) => {
                let mut browser = self.browser.borrow_mut();
                browser.settings.set_newtab_wallpaper(&path);
                browser.settings_wallpaper_input = browser.settings.newtab_wallpaper.clone();
                drop(browser);
                self.request_repaint();
            },
            Action::PickNewtabWallpaper => {
                let Some(window) = self.window() else { return; };
                let filters = vec!["png".to_owned(), "jpg".to_owned(), "jpeg".to_owned(), "webp".to_owned(), "bmp".to_owned()];
                if let Some(paths) = crate::filedialog::pick_files(window.as_ref(), &filters, false, false) {
                    if let Some(path) = paths.first() {
                        let mut browser = self.browser.borrow_mut();
                        let value = path.to_string_lossy().to_string();
                        browser.settings.set_newtab_wallpaper(&value);
                        browser.settings_wallpaper_input = value;
                    }
                }
            },
            Action::SetShowBookmarksBar(show) => {
                self.browser.borrow_mut().settings.set_show_bookmarks_bar(show);
                self.request_repaint();
            },
            Action::SetFontFamily(family) => {
                let mut browser = self.browser.borrow_mut();
                browser.settings.set_font_family(&family);
                browser.settings_font_family_input = browser.settings.font_family.clone();
                drop(browser);
                self.apply_page_prefs_all();
                self.request_repaint();
            },
            Action::SetMinFontSize(size) => {
                let mut browser = self.browser.borrow_mut();
                browser.settings.set_min_font_size(size);
                browser.settings_min_font_input = if browser.settings.min_font_size > 0 { browser.settings.min_font_size.to_string() } else { String::new() };
                drop(browser);
                self.apply_page_prefs_all();
                self.request_repaint();
            },
            Action::SetSpellcheckLanguages(langs) => {
                let mut browser = self.browser.borrow_mut();
                browser.settings.set_spellcheck_languages(&langs);
                let _ = crate::dictionary::apply(
                    &browser.settings.custom_dictionary,
                    &browser.settings.spellcheck_languages,
                );
                drop(browser);
                self.apply_page_prefs_all();
                self.request_repaint();
            },
            Action::SetCustomDictionary(words) => {
                let mut browser = self.browser.borrow_mut();
                browser.settings.set_custom_dictionary(&words);
                let result = crate::dictionary::apply(
                    &browser.settings.custom_dictionary,
                    &browser.settings.spellcheck_languages,
                );
                browser.settings_status_extra = match result {
                    Ok(count) => format!("Свой словарь сохранён: {count} слов; файл Chromium обновлён"),
                    Err(err) => format!("Не удалось применить словарь: {err}"),
                };
                drop(browser);
                self.apply_page_prefs_all();
                self.request_repaint();
            },
            Action::SetRemoteDebuggingPort(port) => {
                let mut browser = self.browser.borrow_mut();
                browser.settings.set_remote_debugging_port(port);
                drop(browser);
                self.rebuild_web_engine("Порт удалённой отладки применён");
            },
            Action::SetAutoUpdate(enabled) => {
                self.browser.borrow_mut().settings.set_auto_update(enabled);
                self.request_repaint();
            },
            Action::SetAutoOpenDownloads(value) => {
                let mut browser = self.browser.borrow_mut();
                browser.settings.set_auto_open_downloads(&value);
                browser.settings_auto_open_input = browser.settings.auto_open_downloads.clone();
                drop(browser);
                self.request_repaint();
            },
            Action::SetExtensionsEnabled(enabled) => {
                let mut browser = self.browser.borrow_mut();
                browser.settings.set_extensions_enabled(enabled);
                if enabled {
                    browser.extensions_loaded = false;
                } else {
                    browser.extensions_status = "Расширения отключатся после перезапуска браузера".to_owned();
                }
                drop(browser);
                if enabled {
                    self.load_extensions();
                }
                self.request_repaint();
            },
            Action::ReloadExtensions => {
                {
                    let mut browser = self.browser.borrow_mut();
                    browser.extensions_loaded = false;
                    browser.extensions_status = "Загрузка расширений…".to_owned();
                }
                self.load_extensions();
                self.request_repaint();
            },
            Action::OpenExtensionsFolder => {
                let dir = profile_dir().join("extensions");
                let _ = std::fs::create_dir_all(&dir);
                crate::filedialog::open_path(&dir.to_string_lossy());
            },
            Action::OpenExtensionsPage => self.open_internal("extensions"),
            Action::OpenUserscriptsPage => self.open_internal("userscripts"),
            Action::SetUserScriptEnabled { file, enabled } => {
                crate::userscripts::set_disabled(&file, !enabled);
                let mut browser = self.browser.borrow_mut();
                browser.userscript_status = format!("Скрипт {} {}", file, if enabled { "включён" } else { "выключен" });
                drop(browser);
                self.apply_page_prefs_all();
                self.request_repaint();
            },
            Action::OpenUserstylesFolder => {
                let dir = crate::userscripts::userstyles_dir();
                crate::filedialog::open_path(&dir.to_string_lossy());
            },
            Action::ReloadUserstyles => {
                self.apply_page_prefs_all();
                self.browser.borrow_mut().notice = "Пользовательские стили перезагружены".to_owned();
                self.browser.borrow_mut().notice_until = Some(Instant::now() + std::time::Duration::from_secs(3));
                self.request_repaint();
            },
            Action::OpenDefaultApps => {
                #[cfg(target_os = "windows")]
                {
                    let _ = std::process::Command::new("cmd").args(["/C", "start", "", "ms-settings:defaultapps"]).spawn();
                }
            },
            Action::SetDefaultBrowser => {
                let message = crate::app::register_as_default_browser();
                let mut browser = self.browser.borrow_mut();
                browser.notice = message;
                browser.notice_until = Some(Instant::now() + std::time::Duration::from_secs(5));
                drop(browser);
                self.request_repaint();
            },
            Action::BackupProfile => {
                let Some(window) = self.window() else { return; };
                let owner = self.parent_hwnd();
                let _ = window;
                if let Some(folder) = crate::filedialog::pick_folder(owner, "Куда сохранить резервную копию") {
                    let dest = folder.join(format!("Waterwolf-backup-{}", crate::timeutil::now_unix()));
                    let message = match crate::transfer::backup_profile(&dest) {
                        Ok(count) => format!("Резервная копия сохранена: {} ({count} файлов)", dest.to_string_lossy()),
                        Err(err) => err,
                    };
                    let mut browser = self.browser.borrow_mut();
                    browser.notice = message;
                    browser.notice_until = Some(Instant::now() + std::time::Duration::from_secs(5));
                }
            },
            Action::RestoreProfile => {
                let owner = self.parent_hwnd();
                if let Some(folder) = crate::filedialog::pick_folder(owner, "Выберите папку резервной копии") {
                    let message = match crate::transfer::restore_profile(&folder) {
                        Ok(count) => {
                            let mut browser = self.browser.borrow_mut();
                            browser.store = crate::store::Store::load();
                            browser.passwords = crate::passwords::PasswordVault::load();
                            browser.permissions = crate::permissions::PermissionStore::load();
                            browser.settings = crate::settings::Settings::load();
                            browser.vault_unlocked = !crate::passwords::has_master_password();
                            browser.session_dirty = true;
                            drop(browser);
                            theme::set_light(crate::settings::Settings::load().light_theme);
                            format!("Профиль восстановлен из копии ({count} файлов)")
                        },
                        Err(err) => err,
                    };
                    let mut browser = self.browser.borrow_mut();
                    browser.notice = message;
                    browser.notice_until = Some(Instant::now() + std::time::Duration::from_secs(5));
                    drop(browser);
                    self.apply_page_prefs_all();
                    self.request_repaint();
                }
            },
            Action::ExportSettings => {
                let Some(window) = self.window() else { return; };
                if let Some(path) = crate::filedialog::pick_save_path(window.as_ref(), "waterwolf-settings.json") {
                    let text = crate::transfer::export_settings(&self.browser.borrow().settings);
                    let message = match std::fs::write(&path, text) {
                        Ok(()) => format!("Настройки сохранены: {}", path.to_string_lossy()),
                        Err(err) => format!("Не удалось сохранить настройки: {err}"),
                    };
                    let mut browser = self.browser.borrow_mut();
                    browser.notice = message;
                    browser.notice_until = Some(Instant::now() + std::time::Duration::from_secs(4));
                }
            },
            Action::ImportSettings => {
                let Some(window) = self.window() else { return; };
                if let Some(paths) = crate::filedialog::pick_files(window.as_ref(), &[], false, false) {
                    if let Some(path) = paths.first() {
                        let raw = std::fs::read_to_string(path).unwrap_or_default();
                        let mut browser = self.browser.borrow_mut();
                        let ok = crate::transfer::import_settings(&mut browser.settings, &raw);
                        browser.notice = if ok { "Настройки импортированы".to_owned() } else { "Не удалось прочитать файл настроек".to_owned() };
                        browser.notice_until = Some(Instant::now() + std::time::Duration::from_secs(4));
                        drop(browser);
                        self.apply_page_prefs_all();
                        self.request_repaint();
                    }
                }
            },
            Action::ResetProfile => {
                let mut browser = self.browser.borrow_mut();
                browser.store.clear_history();
                browser.store.bookmarks.clear();
                browser.store.bookmarks_mark_dirty();
                browser.store.clear_downloads();
                browser.store.save_if_dirty();
                browser.passwords.entries.clear();
                browser.passwords.autofill.clear();
                browser.passwords.save();
                browser.permissions = crate::permissions::PermissionStore::default();
                browser.permissions.save();
                crate::webview::sync_permission_store(&browser.permissions);
                browser.notice = "Данные профиля очищены".to_owned();
                browser.notice_until = Some(Instant::now() + std::time::Duration::from_secs(4));
                drop(browser);
                self.request_repaint();
            },
            Action::SetSiteException { host, flag, disabled } => {
                let mut browser = self.browser.borrow_mut();
                browser.settings.set_exception_flag(&host, &flag, disabled);
                let host = crate::permissions::normalize_host(&host);
                browser.notice = format!("Исключение для {host} обновлено");
                browser.notice_until = Some(Instant::now() + std::time::Duration::from_secs(3));
                drop(browser);
                self.update_download_config();
                self.apply_page_prefs_all();
                self.request_repaint();
            },
            Action::UpdateSafeBrowsing => self.start_safe_browsing_update(),
            Action::OpenPasskeysPage => self.open_internal("passkeys"),
            Action::RemovePasskey(id) => {
                crate::passkeys::remove(&id);
                let mut browser = self.browser.borrow_mut();
                browser.passkeys = crate::passkeys::load();
                browser.notice = "Passkey удалён".to_owned();
                browser.notice_until = Some(Instant::now() + std::time::Duration::from_secs(3));
                drop(browser);
                self.request_repaint();
            },
            Action::SetAutoLockMinutes(minutes) => {
                let mut browser = self.browser.borrow_mut();
                browser.settings.set_auto_lock_minutes(minutes);
                browser.master_password_status = if minutes == 0 {
                    "Автоблокировка хранилища отключена".to_owned()
                } else {
                    format!("Автоблокировка хранилища: {minutes} мин бездействия")
                };
                drop(browser);
                self.request_repaint();
            },
            Action::SetHibpKey(key) => {
                let mut browser = self.browser.borrow_mut();
                browser.settings.hibp_api_key = key.trim().to_owned();
                browser.settings.save();
                browser.settings_hibp_key_input = browser.settings.hibp_api_key.clone();
                browser.notice = if browser.settings.hibp_api_key.is_empty() {
                    "API-ключ HaveIBeenPwned удалён".to_owned()
                } else {
                    "API-ключ HaveIBeenPwned сохранён".to_owned()
                };
                browser.notice_until = Some(Instant::now() + std::time::Duration::from_secs(3));
                drop(browser);
                self.request_repaint();
            },
            Action::InstallExtensionFile => {
                let Some(window) = self.window() else { return; };
                let Some(paths) = crate::filedialog::pick_files(window.as_ref(), &[], false, false) else { return; };
                let Some(path) = paths.first() else { return; };
                let bytes = match std::fs::read(path) {
                    Ok(bytes) => bytes,
                    Err(err) => {
                        self.browser.borrow_mut().extensions_status = format!("Не удалось прочитать файл расширения: {err}");
                        self.request_repaint();
                        return;
                    },
                };
                let result = crate::extensions::install_crx(&bytes, &path.to_string_lossy());
                let message = match result {
                    Ok(info) => format!("Расширение «{}» установлено", info.name),
                    Err(err) => format!("Не удалось установить расширение: {err}"),
                };
                {
                    let mut browser = self.browser.borrow_mut();
                    browser.extensions_status = message.clone();
                    browser.notice = message;
                    browser.notice_until = Some(Instant::now() + std::time::Duration::from_secs(5));
                    if browser.settings.extensions_enabled {
                        browser.extensions_loaded = false;
                        browser.extension_ids.clear();
                    }
                }
                self.load_extensions();
                self.request_repaint();
            },
            Action::InstallExtensionUrl(url) => {
                let url = url.trim().to_owned();
                if url.is_empty() {
                    return;
                }
                self.browser.borrow_mut().extensions_status = "Установка расширения из интернета…".to_owned();
                self.request_repaint();
                let queue = self.web_queue.clone();
                let ctx = self.egui_ctx.clone();
                std::thread::spawn(move || {
                    let message = match crate::extensions::install_crx_url(&url) {
                        Ok(info) => format!("Расширение «{}» установлено", info.name),
                        Err(err) => format!("Не удалось установить расширение: {err}"),
                    };
                    crate::webview::push(&queue, WebEvent::ExtensionsReload(message), &ctx);
                });
            },
            Action::ToggleExtension { folder, enabled } => {
                crate::extensions::set_enabled(&folder, enabled);
                let id = self.browser.borrow().extension_ids.get(&folder).cloned();
                let mut message = format!("Расширение {} {}", folder, if enabled { "включено" } else { "выключено" });
                if let Some(id) = id {
                    if let Some(page) = self.aux_page() {
                        page.set_browser_extension_enabled(&id, enabled, self.web_queue.clone(), self.egui_ctx.clone());
                    }
                } else if enabled {
                    {
                        let mut browser = self.browser.borrow_mut();
                        browser.extensions_loaded = false;
                        browser.extension_ids.clear();
                    }
                    self.load_extensions();
                    message = format!("Расширение {folder} включено");
                }
                let mut browser = self.browser.borrow_mut();
                browser.extensions_status = message.clone();
                browser.notice = message;
                browser.notice_until = Some(Instant::now() + std::time::Duration::from_secs(3));
                drop(browser);
                self.request_repaint();
            },
            Action::RemoveExtension(folder) => {
                let id = self.browser.borrow_mut().extension_ids.remove(&folder);
                if let Some(id) = id {
                    if let Some(page) = self.aux_page() {
                        page.remove_browser_extension(&id, self.web_queue.clone(), self.egui_ctx.clone());
                    }
                }
                let result = crate::extensions::remove(&folder);
                let message = match result {
                    Ok(()) => "Расширение удалено".to_owned(),
                    Err(err) => format!("Не удалось удалить расширение: {err}"),
                };
                {
                    let mut browser = self.browser.borrow_mut();
                    browser.extensions_status = message.clone();
                    browser.notice = message;
                    browser.notice_until = Some(Instant::now() + std::time::Duration::from_secs(4));
                }
                self.request_repaint();
            },
            Action::OpenExtensionOptions(folder) => {
                let info = crate::extensions::info(&folder);
                let id = self.browser.borrow().extension_ids.get(&folder).cloned();
                if let Some(info) = info {
                    if !info.options_page.trim().is_empty() {
                        let url = match id {
                            Some(id) => format!("chrome-extension://{id}/{}", info.options_page.trim_start_matches('/')),
                            None => crate::extensions::options_url(&info).unwrap_or_default(),
                        };
                        if !url.is_empty() {
                            self.open_url_new_tab(&url);
                            return;
                        }
                    }
                }
                let mut browser = self.browser.borrow_mut();
                browser.notice = "У расширения нет страницы настроек".to_owned();
                browser.notice_until = Some(Instant::now() + std::time::Duration::from_secs(3));
                drop(browser);
                self.request_repaint();
            },
            Action::CheckExtensionUpdates => self.start_extension_update_check(),
            Action::SaveUserScript { file, name, code } => {
                let result = crate::userscripts::save_script(file.as_deref(), &name, &code);
                let mut browser = self.browser.borrow_mut();
                match result {
                    Ok(saved) => {
                        browser.userscript_status = format!("Скрипт сохранён: {saved}");
                        browser.userscript_edit_file = Some(saved);
                        browser.notice = browser.userscript_status.clone();
                    },
                    Err(err) => {
                        browser.userscript_status = format!("Не удалось сохранить скрипт: {err}");
                        browser.notice = browser.userscript_status.clone();
                    },
                }
                browser.notice_until = Some(Instant::now() + std::time::Duration::from_secs(4));
                drop(browser);
                self.apply_page_prefs_all();
                self.request_repaint();
            },
            Action::DeleteUserScript(file) => {
                let result = crate::userscripts::delete_script(&file);
                let mut browser = self.browser.borrow_mut();
                match result {
                    Ok(()) => {
                        if browser.userscript_edit_file.as_deref() == Some(file.as_str()) {
                            browser.userscript_edit_file = None;
                            browser.userscript_name_input.clear();
                            browser.userscript_code_input.clear();
                        }
                        browser.userscript_status = format!("Скрипт {file} удалён");
                    },
                    Err(err) => browser.userscript_status = format!("Не удалось удалить скрипт: {err}"),
                }
                browser.notice = browser.userscript_status.clone();
                browser.notice_until = Some(Instant::now() + std::time::Duration::from_secs(4));
                drop(browser);
                self.apply_page_prefs_all();
                self.request_repaint();
            },
            Action::SaveUserStyle { file, name, code } => {
                let result = crate::userscripts::save_style(file.as_deref(), &name, &code);
                let mut browser = self.browser.borrow_mut();
                match result {
                    Ok(saved) => {
                        browser.userscript_status = format!("Стиль сохранён: {saved}");
                        browser.userstyle_edit_file = Some(saved);
                        browser.notice = browser.userscript_status.clone();
                    },
                    Err(err) => {
                        browser.userscript_status = format!("Не удалось сохранить стиль: {err}");
                        browser.notice = browser.userscript_status.clone();
                    },
                }
                browser.notice_until = Some(Instant::now() + std::time::Duration::from_secs(4));
                drop(browser);
                self.apply_page_prefs_all();
                self.request_repaint();
            },
            Action::DeleteUserStyle(file) => {
                let result = crate::userscripts::delete_style(&file);
                let mut browser = self.browser.borrow_mut();
                match result {
                    Ok(()) => {
                        if browser.userstyle_edit_file.as_deref() == Some(file.as_str()) {
                            browser.userstyle_edit_file = None;
                            browser.userstyle_name_input.clear();
                            browser.userstyle_code_input.clear();
                        }
                        browser.userscript_status = format!("Стиль {file} удалён");
                    },
                    Err(err) => browser.userscript_status = format!("Не удалось удалить стиль: {err}"),
                }
                browser.notice = browser.userscript_status.clone();
                browser.notice_until = Some(Instant::now() + std::time::Duration::from_secs(4));
                drop(browser);
                self.apply_page_prefs_all();
                self.request_repaint();
            },
            Action::ToggleUserStyle { file, enabled } => {
                crate::userscripts::set_style_disabled(&file, !enabled);
                let mut browser = self.browser.borrow_mut();
                browser.userscript_status = format!("Стиль {file} {}", if enabled { "включён" } else { "выключен" });
                drop(browser);
                self.apply_page_prefs_all();
                self.request_repaint();
            },
            Action::CheckUserScriptUpdates => self.start_userscript_update_check(),
            Action::ReorderBookmark { id, parent, index } => {
                let mut browser = self.browser.borrow_mut();
                browser.store.reorder_bookmark(&id, &parent, index);
                browser.store.save_if_dirty();
                browser.notice = "Закладка перемещена".to_owned();
                browser.notice_until = Some(Instant::now() + std::time::Duration::from_secs(2));
                drop(browser);
                self.request_repaint();
            },
            Action::MoveBookmark { id, parent } => {
                let mut browser = self.browser.borrow_mut();
                browser.store.move_bookmark(&id, &parent);
                browser.store.save_if_dirty();
                browser.notice = "Закладка перемещена в папку".to_owned();
                browser.notice_until = Some(Instant::now() + std::time::Duration::from_secs(2));
                drop(browser);
                self.request_repaint();
            },
            Action::ToggleBookmarkTree => {
                let mut browser = self.browser.borrow_mut();
                browser.bookmark_tree_open = !browser.bookmark_tree_open;
                drop(browser);
                self.request_repaint();
            },
            Action::CloseTabsRight(id) => {
                let ids: Vec<u64> = {
                    let browser = self.browser.borrow();
                    let Some(index) = browser.tab_index(id) else { return; };
                    browser.tabs[index + 1..].iter().map(|tab| tab.id).collect()
                };
                for other in ids.into_iter().rev() {
                    self.close_tab(other);
                }
            },
            Action::MoveTabToWindow { id, window_id } => {
                self.move_tab_to_window(id, &window_id);
            },
            Action::AddTabGroup { name, color } => {
                let name = name.trim().to_owned();
                if name.is_empty() {
                    return;
                }
                let mut browser = self.browser.borrow_mut();
                if !browser.settings.tab_groups.iter().any(|group| group.name == name) {
                    browser.settings.tab_groups.push(crate::settings::TabGroupDef {
                        name: name.clone(),
                        color: if color.trim().is_empty() { "#4da3ff".to_owned() } else { color.trim().to_owned() },
                        collapsed: false,
                    });
                    browser.settings.save();
                    browser.notice = format!("Группа вкладок «{name}» создана");
                    browser.notice_until = Some(Instant::now() + std::time::Duration::from_secs(3));
                }
                drop(browser);
                self.request_repaint();
            },
            Action::RemoveTabGroup(name) => {
                let mut browser = self.browser.borrow_mut();
                browser.settings.tab_groups.retain(|group| group.name != name);
                browser.settings.save();
                for tab in &mut browser.tabs {
                    if tab.group == name {
                        tab.group.clear();
                    }
                }
                browser.session_dirty = true;
                browser.notice = format!("Группа вкладок «{name}» удалена");
                browser.notice_until = Some(Instant::now() + std::time::Duration::from_secs(3));
                drop(browser);
                self.request_repaint();
            },
            Action::SetTabGroupCollapsed { name, collapsed } => {
                let mut browser = self.browser.borrow_mut();
                if let Some(group) = browser.settings.tab_groups.iter_mut().find(|group| group.name == name) {
                    group.collapsed = collapsed;
                    browser.settings.save();
                }
                drop(browser);
                self.request_repaint();
            },
            Action::ReopenClosedWindowIndex(index) => {
                let entry = {
                    let mut browser = self.browser.borrow_mut();
                    if index >= browser.closed_windows.len() {
                        return;
                    }
                    let entry = browser.closed_windows.remove(index);
                    save_closed_windows(&browser.closed_windows);
                    entry
                };
                let urls: Vec<String> = entry.tabs.into_iter().map(|(url, _)| url).filter(|url| !url.is_empty()).collect();
                crate::app::launch_new_window(&urls, false, None, None, false);
            },
            Action::OpenProfileWindow(name) => {
                let name = name.trim().to_owned();
                if name.is_empty() {
                    return;
                }
                crate::app::launch_new_window(&[], false, Some(&name), None, false);
            },
            Action::SaveProfileMeta { name, display_name, color, avatar } => {
                let mut meta = crate::profiles::meta(&name);
                meta.display_name = display_name.trim().to_owned();
                meta.color = color.trim().to_owned();
                meta.avatar = avatar.trim().to_owned();
                let result = crate::profiles::save_meta(&name, &meta);
                let mut browser = self.browser.borrow_mut();
                if name == crate::app::active_profile_name() {
                    browser.profile_display_input = crate::profiles::display_name(&name);
                    browser.profile_color_input = meta.color.clone();
                }
                browser.notice = match result {
                    Ok(()) => "Профиль сохранён".to_owned(),
                    Err(err) => err,
                };
                browser.notice_until = Some(Instant::now() + std::time::Duration::from_secs(4));
                drop(browser);
                self.request_repaint();
            },
            Action::ExportProfile(name) => {
                let owner = self.parent_hwnd();
                let Some(folder) = crate::filedialog::pick_folder(owner, "Куда экспортировать профиль") else { return; };
                let dest = folder.join(format!("{}-profile-backup", crate::profiles::sanitize(&name)));
                let message = match crate::profiles::export_profile(&name, &dest) {
                    Ok(count) => format!("Профиль экспортирован: {} ({count} файлов)", dest.to_string_lossy()),
                    Err(err) => format!("Не удалось экспортировать профиль: {err}"),
                };
                let mut browser = self.browser.borrow_mut();
                browser.notice = message;
                browser.notice_until = Some(Instant::now() + std::time::Duration::from_secs(5));
                drop(browser);
                self.request_repaint();
            },
            Action::ImportProfile { name } => {
                let owner = self.parent_hwnd();
                let Some(folder) = crate::filedialog::pick_folder(owner, "Выберите папку резервной копии профиля") else { return; };
                let name = if name.trim().is_empty() { "Импорт".to_owned() } else { name.trim().to_owned() };
                let message = match crate::profiles::import_profile(&folder, &name) {
                    Ok((clean, count)) => format!("Профиль «{clean}» импортирован ({count} файлов)"),
                    Err(err) => format!("Не удалось импортировать профиль: {err}"),
                };
                let mut browser = self.browser.borrow_mut();
                browser.profile_import_name.clear();
                browser.notice = message;
                browser.notice_until = Some(Instant::now() + std::time::Duration::from_secs(5));
                drop(browser);
                self.request_repaint();
            },
            Action::ApplyNetworkNow => {
                self.update_download_config();
                self.rebuild_web_engine("Сетевые настройки применены");
            },
            Action::StartElementPicker => {
                if let Some(page) = self.active_page() {
                    page.eval(crate::compat::element_picker_script());
                    let mut browser = self.browser.borrow_mut();
                    browser.adblock_picker_active = true;
                    browser.notice = "Выберите элемент на странице для скрытия (Esc — отмена)".to_owned();
                    browser.notice_until = Some(Instant::now() + std::time::Duration::from_secs(4));
                    drop(browser);
                    self.request_repaint();
                }
            },
            Action::ClearAdblockLog => {
                crate::adblock::clear_log();
                self.request_repaint();
            },
            Action::AddAdblockAllowlistHost(host) => {
                let host = crate::permissions::normalize_host(&host);
                if host.is_empty() {
                    return;
                }
                let mut browser = self.browser.borrow_mut();
                if !browser.settings.adblock_allowlist.iter().any(|item| item.eq_ignore_ascii_case(&host)) {
                    browser.settings.adblock_allowlist.push(host.clone());
                    browser.settings.save();
                }
                browser.settings_allowlist_input = browser.settings.adblock_allowlist.join("\n");
                browser.notice = format!("{host} добавлен в исключения блокировщика");
                browser.notice_until = Some(Instant::now() + std::time::Duration::from_secs(3));
                drop(browser);
                self.refresh_adblock_settings();
                self.apply_page_prefs_all();
                self.request_repaint();
            },
            Action::RemoveAdblockAllowlistHost(host) => {
                let host = crate::permissions::normalize_host(&host);
                let mut browser = self.browser.borrow_mut();
                browser.settings.adblock_allowlist.retain(|item| !item.eq_ignore_ascii_case(&host));
                browser.settings.save();
                browser.settings_allowlist_input = browser.settings.adblock_allowlist.join("\n");
                drop(browser);
                self.refresh_adblock_settings();
                self.apply_page_prefs_all();
                self.request_repaint();
            },
            Action::UpdateCustomSearchEngine { index, name, keyword, template, suggest_template } => {
                let template = template.trim().to_owned();
                let mut browser = self.browser.borrow_mut();
                if index < browser.settings.custom_search_engines.len() && !template.is_empty() {
                    let template = if template.contains("%s") { template } else { format!("{template}%s") };
                    let suggest = suggest_template.trim().to_owned();
                    let engine = &mut browser.settings.custom_search_engines[index];
                    engine.name = if name.trim().is_empty() { "Поиск".to_owned() } else { name.trim().to_owned() };
                    engine.keyword = keyword.trim().trim_start_matches('@').to_owned();
                    engine.template = template;
                    engine.suggest_template = if suggest.is_empty() || suggest.contains("%s") { suggest } else { format!("{suggest}%s") };
                    browser.settings.save();
                    browser.settings_engine_suggest_input.clear();
                    browser.notice = "Поисковик обновлён".to_owned();
                    browser.notice_until = Some(Instant::now() + std::time::Duration::from_secs(3));
                }
                drop(browser);
                self.request_repaint();
            },
            Action::ImportOpenSearch(url) => {
                let url = url.trim().to_owned();
                if url.is_empty() {
                    return;
                }
                let queue = self.web_queue.clone();
                let ctx = self.egui_ctx.clone();
                std::thread::spawn(move || {
                    let result = crate::net::http_get(&url, Some("application/opensearchdescription+xml, application/xml, text/xml"), 512 * 1024)
                        .map_err(|err| err.to_string())
                        .and_then(|bytes| {
                            let raw = String::from_utf8_lossy(&bytes);
                            parse_opensearch(&raw, &url).ok_or_else(|| "в документе нет OpenSearch-описания".to_owned())
                        });
                    crate::webview::push(&queue, WebEvent::OpenSearchImported(result), &ctx);
                });
            },
            Action::SetSearchSuggestions(enabled) => {
                let mut browser = self.browser.borrow_mut();
                browser.settings.set_search_suggestions_enabled(enabled);
                if !enabled {
                    browser.omni_provider_pending = false;
                    browser.omni_provider_suggestions.clear();
                }
                browser.notice = if enabled { "Подсказки поиска включены".to_owned() } else { "Подсказки поиска отключены".to_owned() };
                browser.notice_until = Some(Instant::now() + std::time::Duration::from_secs(3));
                drop(browser);
                self.request_repaint();
            },
            Action::SetShortcut { action, keys } => {
                let trimmed = keys.trim();
                let mut browser = self.browser.borrow_mut();
                if !trimmed.is_empty() && crate::shortcuts::parse(trimmed).is_none() {
                    browser.notice = format!("Некорректное сочетание клавиш: {trimmed}");
                    browser.notice_until = Some(Instant::now() + std::time::Duration::from_secs(4));
                    drop(browser);
                    self.request_repaint();
                    return;
                }
                browser.settings.set_shortcut(&action, trimmed);
                crate::shortcuts::set_live_bindings(browser.settings.shortcut_bindings.clone());
                browser.shortcut_edit_action = None;
                browser.shortcut_edit_keys.clear();
                browser.notice = format!("Сочетание для {action} сохранено");
                browser.notice_until = Some(Instant::now() + std::time::Duration::from_secs(3));
                drop(browser);
                self.request_repaint();
            },
            Action::ResetShortcuts => {
                let mut browser = self.browser.borrow_mut();
                browser.settings.shortcut_bindings.clear();
                browser.settings.save();
                crate::shortcuts::set_live_bindings(Vec::new());
                browser.shortcut_edit_action = None;
                browser.shortcut_edit_keys.clear();
                browser.notice = "Сочетания клавиш сброшены".to_owned();
                browser.notice_until = Some(Instant::now() + std::time::Duration::from_secs(3));
                drop(browser);
                self.request_repaint();
            },
            Action::SetMouseGestures(enabled) => {
                let mut browser = self.browser.borrow_mut();
                browser.settings.set_mouse_gestures(enabled);
                browser.notice = if enabled { "Мышиные жесты включены".to_owned() } else { "Мышиные жесты отключены".to_owned() };
                browser.notice_until = Some(Instant::now() + std::time::Duration::from_secs(3));
                drop(browser);
                self.apply_page_prefs_all();
                self.request_repaint();
            },
            Action::SetMonitorScale { monitor, percent } => {
                let mut browser = self.browser.borrow_mut();
                browser.settings.set_monitor_scale(&monitor, percent);
                browser.settings_monitor_scale_input.clear();
                browser.notice = format!("Масштаб для {monitor}: {percent}%");
                browser.notice_until = Some(Instant::now() + std::time::Duration::from_secs(3));
                drop(browser);
                if monitor.eq_ignore_ascii_case("current") {
                    self.apply_ui_scale(percent as f32 / 100.0);
                }
                self.request_repaint();
            },
            Action::SetAutoHighContrast(enabled) => {
                let mut browser = self.browser.borrow_mut();
                browser.settings.set_auto_high_contrast(enabled);
                browser.notice = if enabled {
                    "Автовысокий контраст включён: тема следует системной настройке Windows".to_owned()
                } else {
                    "Автовысокий контраст отключён".to_owned()
                };
                browser.notice_until = Some(Instant::now() + std::time::Duration::from_secs(3));
                drop(browser);
                self.request_repaint();
            },
            Action::PauseAllDownloads => {
                let urls: Vec<String> = {
                    let mut browser = self.browser.borrow_mut();
                    browser.settings.set_download_queue_paused(true);
                    let urls: Vec<String> = browser
                        .store
                        .downloads
                        .iter()
                        .filter(|entry| entry.state == "active")
                        .map(|entry| entry.url.clone())
                        .collect();
                    for entry in &mut browser.store.downloads {
                        if entry.state == "active" {
                            entry.held = true;
                            entry.paused = true;
                        }
                    }
                    browser.store.mark_downloads_dirty();
                    browser.notice = "Очередь загрузок приостановлена".to_owned();
                    browser.notice_until = Some(Instant::now() + std::time::Duration::from_secs(3));
                    urls
                };
                let handles: Vec<crate::download::DownloadHandle> = self
                    .browser
                    .borrow()
                    .downloads_active
                    .values()
                    .cloned()
                    .collect();
                for handle in handles {
                    handle.pause();
                }
                let pages: Vec<Rc<Page>> = self
                    .browser
                    .borrow()
                    .tabs
                    .iter()
                    .filter_map(|tab| tab.webview.clone())
                    .collect();
                for url in urls {
                    for page in &pages {
                        page.pause_download(&url, true);
                    }
                }
                self.update_download_config();
                self.request_repaint();
            },
            Action::ResumeAllDownloads => {
                let mut browser = self.browser.borrow_mut();
                browser.settings.set_download_queue_paused(false);
                browser.notice = "Очередь загрузок возобновлена".to_owned();
                browser.notice_until = Some(Instant::now() + std::time::Duration::from_secs(3));
                drop(browser);
                self.update_download_config();
                self.resume_held_downloads();
                self.request_repaint();
            },
            Action::SetDownloadSchedule { enabled, start } => {
                let mut browser = self.browser.borrow_mut();
                browser.settings.set_download_schedule(enabled, &start);
                browser.settings_download_schedule_input = browser.settings.download_schedule_start.clone();
                browser.notice = if browser.settings.download_schedule_start.is_empty() {
                    "Расписание загрузок отключено".to_owned()
                } else {
                    format!("Загрузки разрешены с {}", browser.settings.download_schedule_start)
                };
                browser.notice_until = Some(Instant::now() + std::time::Duration::from_secs(3));
                drop(browser);
                self.update_download_config();
                self.resume_held_downloads();
                self.request_repaint();
            },
            Action::SetDownloadMimeOpen(value) => {
                let mut browser = self.browser.borrow_mut();
                browser.settings.set_download_mime_open(&value);
                browser.settings_download_mime_input = browser.settings.download_mime_open.clone();
                browser.notice = "Правила автооткрытия загрузок сохранены".to_owned();
                browser.notice_until = Some(Instant::now() + std::time::Duration::from_secs(3));
                drop(browser);
                self.request_repaint();
            },
            Action::SetTranslateLanguage(language) => {
                let mut browser = self.browser.borrow_mut();
                browser.settings.set_translate_language(&language);
                browser.notice = format!(
                    "Язык перевода страниц: {}",
                    crate::translate::language_name(&browser.settings.translate_language)
                );
                browser.notice_until = Some(Instant::now() + std::time::Duration::from_secs(3));
                drop(browser);
                self.request_repaint();
            },
            Action::SetAdblockLogEnabled(enabled) => {
                let mut browser = self.browser.borrow_mut();
                browser.settings.adblock_log_enabled = enabled;
                browser.settings.save();
                crate::adblock::set_log_enabled(enabled);
                if !enabled {
                    crate::adblock::clear_log();
                }
                browser.notice = if enabled {
                    "Журнал блокировок включён".to_owned()
                } else {
                    "Журнал блокировок отключён".to_owned()
                };
                browser.notice_until = Some(Instant::now() + std::time::Duration::from_secs(3));
                drop(browser);
                self.request_repaint();
            },
            Action::SetAutoUpdateInstall(enabled) => {
                let mut browser = self.browser.borrow_mut();
                browser.settings.set_auto_update_install(enabled);
                browser.notice = if enabled {
                    "Автоустановка обновлений включена (после проверки контрольной суммы)".to_owned()
                } else {
                    "Автоустановка обновлений отключена".to_owned()
                };
                browser.notice_until = Some(Instant::now() + std::time::Duration::from_secs(3));
                drop(browser);
                self.request_repaint();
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

fn parse_partition_key(text: &str) -> Option<serde_json::Value> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Ok(value) = serde_json::from_str::<serde_json::Value>(trimmed) {
        if value.is_object() {
            return Some(value);
        }
    }
    let (top_level_site, has_cross_site) = if let Some(rest) = trimmed.strip_prefix("http://") {
        (format!("http://{}", rest.split_whitespace().next().unwrap_or(rest)), trimmed.contains("cross-site") || trimmed.contains("cross_site"))
    } else if let Some(rest) = trimmed.strip_prefix("https://") {
        (format!("https://{}", rest.split_whitespace().next().unwrap_or(rest)), trimmed.contains("cross-site") || trimmed.contains("cross_site"))
    } else {
        (format!("https://{trimmed}"), false)
    };
    Some(serde_json::json!({
        "topLevelSite": top_level_site,
        "hasCrossSiteAncestor": has_cross_site,
    }))
}

fn cookie_to_cdp(cookie: &crate::webview::CookieInfo) -> serde_json::Value {
    let domain = cookie.domain.trim().trim_start_matches('.');
    let scheme = if cookie.secure { "https" } else { "http" };
    let path = if cookie.path.is_empty() { "/" } else { cookie.path.as_str() };
    let mut params = serde_json::json!({
        "name": cookie.name,
        "value": cookie.value,
        "url": format!("{scheme}://{domain}{path}"),
        "path": path,
        "secure": cookie.secure,
        "httpOnly": cookie.http_only,
    });
    if cookie.domain.starts_with('.') {
        params["domain"] = serde_json::Value::String(cookie.domain.clone());
    }
    if !cookie.session && cookie.expires > 0.0 {
        params["expires"] = serde_json::json!(cookie.expires);
    }
    if !cookie.same_site.is_empty() {
        params["sameSite"] = serde_json::Value::String(cookie.same_site.clone());
    }
    if let Some(key) = parse_partition_key(&cookie.partition_key) {
        params["partitionKey"] = key;
    }
    params
}

fn decode_xml_entities(text: &str) -> String {
    text.replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
}

fn xml_attr(tag: &str, name: &str) -> Option<String> {
    let lower = tag.to_ascii_lowercase();
    let needle = format!("{}=", name.to_ascii_lowercase());
    let mut index = 0usize;
    while let Some(found) = lower[index..].find(&needle) {
        let position = index + found;
        let preceded = position == 0
            || lower.as_bytes()[position - 1].is_ascii_whitespace();
        if preceded {
            let rest = &tag[position + needle.len()..];
            let quote = rest.chars().next()?;
            if quote == '"' || quote == '\'' {
                let end = rest[1..].find(quote)?;
                return Some(decode_xml_entities(&rest[1..1 + end]));
            }
        }
        index = position + needle.len();
    }
    None
}

pub fn parse_opensearch(raw: &str, base_url: &str) -> Option<crate::settings::SearchEngineDef> {
    let mut name = String::new();
    let mut template = String::new();
    let mut suggest = String::new();
    for chunk in raw.split('<') {
        let lower = chunk.to_ascii_lowercase();
        if lower.starts_with("shortname")
            && lower
                .as_bytes()
                .get(9)
                .is_some_and(|byte| byte.is_ascii_whitespace() || *byte == b'>')
        {
            if let Some(gt) = chunk.find('>') {
                let rest = &chunk[gt + 1..];
                let rest_lower = rest.to_ascii_lowercase();
                let end = rest_lower.find("</shortname").unwrap_or(rest.len());
                let value = decode_xml_entities(rest[..end].trim());
                if !value.is_empty() {
                    name = value;
                }
            }
        }
        if lower.starts_with("url")
            && lower
                .as_bytes()
                .get(3)
                .is_some_and(|byte| byte.is_ascii_whitespace() || *byte == b'>')
        {
            let Some(gt) = chunk.find('>') else { continue; };
            let tag = &chunk[..gt];
            let kind = xml_attr(tag, "type").unwrap_or_else(|| "text/html".to_owned());
            let Some(mut value) = xml_attr(tag, "template") else { continue; };
            value = value.replace("{searchTerms}", "%s");
            if value.starts_with('/') {
                if let Ok(base) = Url::parse(base_url) {
                    if let Some(host) = base.host_str() {
                        let port = base.port().map(|port| format!(":{port}")).unwrap_or_default();
                        value = format!("{}://{host}{port}{value}", base.scheme());
                    }
                }
            }
            if kind.to_ascii_lowercase().contains("text/html") && template.is_empty() {
                template = value;
            } else if kind.to_ascii_lowercase().contains("suggestion") && suggest.is_empty() {
                suggest = value;
            }
        }
    }
    if template.is_empty() || !template.contains("%s") {
        return None;
    }
    if !suggest.contains("%s") {
        suggest.clear();
    }
    if name.is_empty() {
        name = Url::parse(base_url)
            .ok()
            .and_then(|url| url.host_str().map(str::to_owned))
            .unwrap_or_else(|| "Поиск".to_owned());
    }
    Some(crate::settings::SearchEngineDef {
        name,
        keyword: String::new(),
        template,
        suggest_template: suggest,
    })
}

pub fn mime_for_extension(ext: &str) -> String {
    match ext.to_ascii_lowercase().as_str() {
        "pdf" => "application/pdf",
        "zip" => "application/zip",
        "rar" => "application/vnd.rar",
        "7z" => "application/x-7z-compressed",
        "txt" => "text/plain",
        "html" | "htm" => "text/html",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "svg" => "image/svg+xml",
        "mp3" => "audio/mpeg",
        "wav" => "audio/wav",
        "mp4" => "video/mp4",
        "webm" => "video/webm",
        "json" => "application/json",
        "csv" => "text/csv",
        "doc" => "application/msword",
        "docx" => "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
        "xls" => "application/vnd.ms-excel",
        "xlsx" => "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
        "exe" | "msi" => "application/octet-stream",
        _ => "",
    }
    .to_owned()
}

pub fn schedule_allows(start: &str) -> bool {
    let start = start.trim();
    if start.len() != 5 || start.as_bytes()[2] != b':' {
        return true;
    }
    let Ok(hour) = start[..2].parse::<u32>() else { return true; };
    let Ok(minute) = start[3..].parse::<u32>() else { return true; };
    let local = crate::timeutil::now_local();
    local.hour * 60 + local.minute >= hour * 60 + minute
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
    normalize_url_for(input, settings, false)
}

pub fn normalize_url_for(
    input: &str,
    settings: &crate::settings::Settings,
    private: bool,
) -> Option<Url> {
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

    let mut parts = text.splitn(2, char::is_whitespace);
    let first = parts.next().unwrap_or("");
    if !first.is_empty() && !has_space {
        if let Some(engine) = settings.engine_for_keyword(first) {
            let encoded: String =
                url::form_urlencoded::byte_serialize("".as_bytes()).collect();
            let target = engine.template.replacen("%s", &encoded, 1);
            if let Ok(url) = Url::parse(&target) {
                return Some(url);
            }
        }
    }
    if !first.is_empty() {
        if let Some(engine) = settings.engine_for_keyword(first) {
            let rest = parts.next().unwrap_or("").trim();
            let encoded: String = url::form_urlencoded::byte_serialize(rest.as_bytes()).collect();
            let target = engine.template.replacen("%s", &encoded, 1);
            if let Ok(url) = Url::parse(&target) {
                return Some(url);
            }
        }
    }

    Some(settings.search_for(text, private))
}
