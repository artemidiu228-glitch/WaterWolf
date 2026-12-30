//! User settings persisted in `%LOCALAPPDATA%\Waterwolf\settings.json`:
//! the default search engine and the home page.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use url::Url;

pub struct SearchEngine {
    pub name: &'static str,
    pub template: &'static str,
}

pub const SEARCH_ENGINES: [SearchEngine; 3] = [
    SearchEngine {
        name: "DuckDuckGo",
        template: "https://duckduckgo.com/?q=%s",
    },
    SearchEngine {
        name: "Google",
        template: "https://www.google.com/search?q=%s",
    },
    SearchEngine {
        name: "Bing",
        template: "https://www.bing.com/search?q=%s",
    },
];

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct SearchEngineDef {
    pub name: String,
    #[serde(default)]
    pub keyword: String,
    pub template: String,
}

pub const DEFAULT_SEARCH_TEMPLATE: &str = "https://duckduckgo.com/?q=%s";
pub const DEFAULT_SEARCH_NAME: &str = "DuckDuckGo";

pub const PAGE_FONTS: [(&str, &str); 4] = [
    ("", "Как на сайте"),
    ("sans", "Без засечек"),
    ("serif", "С засечками"),
    ("mono", "Моноширинная"),
];

pub const PAGE_LANGUAGES: [(&str, &str); 7] = [
    ("", "Системный"),
    ("ru-RU", "Русский"),
    ("en-US", "English (US)"),
    ("en-GB", "English (UK)"),
    ("de-DE", "Deutsch"),
    ("fr-FR", "Français"),
    ("es-ES", "Español"),
];

pub const HISTORY_RETENTIONS: [u32; 5] = [0, 7, 30, 90, 365];

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Settings {
    /// Search URL template; `%s` is replaced with the encoded query.
    #[serde(default = "default_template")]
    pub search_template: String,
    #[serde(default = "default_name")]
    pub search_name: String,
    /// Home page URL; empty means the built-in start page.
    #[serde(default)]
    pub homepage: String,
    /// Browser-wide media volume (0.0..=1.0) applied to every page.
    #[serde(default = "default_volume")]
    pub volume: f32,
    /// Firefox-style vertical tab sidebar on the left.
    #[serde(default)]
    pub vertical_tabs: bool,
    /// Open `target=_blank` / `window.open` links in the current tab.
    #[serde(default = "default_true")]
    pub open_new_in_current: bool,
    /// Restore the tabs of the previous session on startup.
    #[serde(default = "default_true")]
    pub restore_session: bool,
    /// Default page zoom (1.0 = 100%).
    #[serde(default = "default_zoom")]
    pub default_zoom: f32,
    /// Run JavaScript on pages.
    #[serde(default = "default_true")]
    pub javascript_enabled: bool,
    /// Native page context menu (Chromium).
    #[serde(default = "default_true")]
    pub context_menu_enabled: bool,
    /// General form autofill in WebView2.
    #[serde(default = "default_true")]
    pub autofill_enabled: bool,
    /// Password autosave in WebView2.
    #[serde(default = "default_true")]
    pub password_save: bool,
    /// WebView2 tracking prevention level: 0 off, 1 basic, 2 balanced, 3 strict.
    #[serde(default = "default_tracking")]
    pub tracking_prevention: u8,
    /// Network-level ad and tracker blocking (EasyList/EasyPrivacy domains).
    #[serde(default = "default_true")]
    pub adblock_enabled: bool,
    /// Default download folder; empty means the system Downloads folder.
    #[serde(default)]
    pub download_folder: String,
    /// Ask where to save every download.
    #[serde(default)]
    pub ask_where_to_save: bool,
    /// Clear cookies and site data on the next launch after exiting.
    #[serde(default)]
    pub clear_on_exit: bool,
    /// Memory budget in MiB for automatic tab unloading (0 = disabled).
    #[serde(default = "default_memory_budget")]
    pub memory_budget_mb: u32,
    /// Light color theme instead of the default dark one.
    #[serde(default)]
    pub light_theme: bool,
    /// Page font override: "", "sans", "serif" or "mono".
    #[serde(default)]
    pub page_font: String,
    /// Default page font size in px (0 = site default).
    #[serde(default)]
    pub page_font_size: u32,
    /// Accept-Language / navigator.language override ("" = system).
    #[serde(default)]
    pub page_language: String,
    /// Force dark mode for websites (CDP auto dark mode).
    #[serde(default)]
    pub force_dark_mode: bool,
    /// Enable spellcheck attributes on editable fields.
    #[serde(default = "default_true")]
    pub spellcheck_enabled: bool,
    /// Keep history for this many days (0 = forever).
    #[serde(default)]
    pub history_retention_days: u32,
    /// Clear browsing history when the browser exits.
    #[serde(default)]
    pub clear_history_on_exit: bool,
    /// Built-in encrypted password manager.
    #[serde(default = "default_true")]
    pub password_manager_enabled: bool,
    /// Hide ad placeholders left in the page markup (cosmetic filtering).
    #[serde(default = "default_true")]
    pub adblock_cosmetic_enabled: bool,
    /// Load user scripts from the profile `userscripts` folder.
    #[serde(default = "default_true")]
    pub user_scripts_enabled: bool,
    /// Check GitHub Releases for updates in the background once a day.
    #[serde(default = "default_true")]
    pub update_check_enabled: bool,
    /// Unix timestamp of the last update check.
    #[serde(default)]
    pub last_update_check: u64,
    /// Unix timestamp of the last filter list update.
    #[serde(default)]
    pub last_filter_update: u64,

    // ── Added in 0.8.0 ────────────────────────────────────────────────────
    /// Interface scale (0.75..=1.5).
    #[serde(default = "default_ui_scale")]
    pub ui_scale: f32,
    /// Theme preset: "dark", "light", "high_contrast" or "sepia".
    #[serde(default)]
    pub theme_preset: String,
    /// Interface language: "ru" or "en".
    #[serde(default = "default_ui_language")]
    pub ui_language: String,
    /// Disable animations.
    #[serde(default)]
    pub reduced_motion: bool,
    /// Caret browsing mode.
    #[serde(default)]
    pub caret_browsing: bool,
    /// Startup mode: "start", "home" or "restore".
    #[serde(default)]
    pub startup_mode: String,
    /// URL opened by the New tab button; empty means the built-in start page.
    #[serde(default)]
    pub newtab_url: String,
    /// Custom start page wallpaper path; empty = built-in, "none" = plain.
    #[serde(default)]
    pub newtab_wallpaper: String,
    /// Show the bookmarks toolbar under the navigation bar.
    #[serde(default)]
    pub show_bookmarks_bar: bool,
    /// Custom page font family (empty = preset above).
    #[serde(default)]
    pub font_family: String,
    /// Minimum page font size in px (0 = off).
    #[serde(default)]
    pub min_font_size: u32,
    /// Comma-separated spellcheck languages (empty = system).
    #[serde(default)]
    pub spellcheck_languages: String,
    /// Comma-separated custom dictionary words.
    #[serde(default)]
    pub custom_dictionary: String,
    /// Extra search engines with optional keywords.
    #[serde(default)]
    pub custom_search_engines: Vec<SearchEngineDef>,
    /// Separate search engine for private tabs (empty = normal engine).
    #[serde(default)]
    pub private_search_template: String,
    #[serde(default)]
    pub private_search_name: String,
    /// Redirect HTTP navigations to HTTPS (except localhost/IPs).
    #[serde(default)]
    pub https_only: bool,
    /// Secure DNS: "", "cloudflare", "google", "quad9" or a DoH template URL.
    #[serde(default)]
    pub secure_dns: String,
    /// Proxy: "system", "direct" or "manual".
    #[serde(default)]
    pub proxy_mode: String,
    #[serde(default)]
    pub proxy_server: String,
    #[serde(default)]
    pub proxy_bypass: String,
    /// Disable non-proxied WebRTC UDP.
    #[serde(default)]
    pub webrtc_protected: bool,
    /// Block autoplay of audio/video without user gesture.
    #[serde(default)]
    pub autoplay_blocked: bool,
    /// Basic anti-fingerprinting script.
    #[serde(default)]
    pub fingerprint_protection: bool,
    /// Hide common cookie consent banners.
    #[serde(default)]
    pub cookie_banner_block: bool,
    /// Warn before opening sites reported as malicious.
    #[serde(default)]
    pub safe_browsing: bool,
    /// Allowlist of sites where adblock is disabled.
    #[serde(default)]
    pub adblock_allowlist: Vec<String>,
    /// Extra filter list URLs.
    #[serde(default)]
    pub filter_subscriptions: Vec<String>,
    /// Load unpacked Chromium extensions from the profile `extensions` folder.
    #[serde(default)]
    pub extensions_enabled: bool,
    /// Download and install updates automatically in the background.
    #[serde(default)]
    pub auto_update: bool,
    /// File extensions opened automatically after download (comma-separated).
    #[serde(default)]
    pub auto_open_downloads: String,
    /// Remote debugging port (0 = disabled, applied on next launch).
    #[serde(default)]
    pub remote_debugging_port: u16,
}

fn default_template() -> String {
    DEFAULT_SEARCH_TEMPLATE.to_owned()
}

fn default_name() -> String {
    DEFAULT_SEARCH_NAME.to_owned()
}

fn default_volume() -> f32 {
    1.0
}

fn default_true() -> bool {
    true
}

fn default_zoom() -> f32 {
    1.0
}

fn default_tracking() -> u8 {
    2
}

fn default_ui_scale() -> f32 {
    1.0
}

fn default_ui_language() -> String {
    "ru".to_owned()
}

fn default_memory_budget() -> u32 {
    512
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            search_template: default_template(),
            search_name: default_name(),
            homepage: String::new(),
            volume: default_volume(),
            vertical_tabs: false,
            open_new_in_current: true,
            restore_session: true,
            default_zoom: default_zoom(),
            javascript_enabled: true,
            context_menu_enabled: true,
            autofill_enabled: true,
            password_save: true,
            tracking_prevention: default_tracking(),
            adblock_enabled: true,
            download_folder: String::new(),
            ask_where_to_save: false,
            clear_on_exit: false,
            memory_budget_mb: default_memory_budget(),
            light_theme: false,
            page_font: String::new(),
            page_font_size: 0,
            page_language: String::new(),
            force_dark_mode: false,
            spellcheck_enabled: true,
            history_retention_days: 0,
            clear_history_on_exit: false,
            password_manager_enabled: true,
            adblock_cosmetic_enabled: true,
            user_scripts_enabled: true,
            update_check_enabled: true,
            last_update_check: 0,
            last_filter_update: 0,
            ui_scale: default_ui_scale(),
            theme_preset: String::new(),
            ui_language: default_ui_language(),
            reduced_motion: false,
            caret_browsing: false,
            startup_mode: String::new(),
            newtab_url: String::new(),
            newtab_wallpaper: String::new(),
            show_bookmarks_bar: false,
            font_family: String::new(),
            min_font_size: 0,
            spellcheck_languages: String::new(),
            custom_dictionary: String::new(),
            custom_search_engines: Vec::new(),
            private_search_template: String::new(),
            private_search_name: String::new(),
            https_only: false,
            secure_dns: String::new(),
            proxy_mode: "system".to_owned(),
            proxy_server: String::new(),
            proxy_bypass: String::new(),
            webrtc_protected: false,
            autoplay_blocked: false,
            fingerprint_protection: false,
            cookie_banner_block: false,
            safe_browsing: false,
            adblock_allowlist: Vec::new(),
            filter_subscriptions: Vec::new(),
            extensions_enabled: false,
            auto_update: true,
            auto_open_downloads: String::new(),
            remote_debugging_port: 0,
        }
    }
}

fn settings_path() -> PathBuf {
    crate::app::profile_dir().join("settings.json")
}

impl Settings {
    pub fn load() -> Self {
        let mut settings: Self = std::fs::read_to_string(settings_path())
            .ok()
            .and_then(|raw| serde_json::from_str(&raw).ok())
            .unwrap_or_default();
        if settings.search_template.contains("yandex.") {
            settings.search_template = default_template();
            settings.search_name = default_name();
        }
        if !settings.volume.is_finite() {
            settings.volume = default_volume();
        }
        settings.volume = settings.volume.clamp(0.0, 1.0);
        if !settings.default_zoom.is_finite() {
            settings.default_zoom = default_zoom();
        }
        settings.default_zoom = settings.default_zoom.clamp(0.5, 2.0);
        if settings.tracking_prevention > 3 {
            settings.tracking_prevention = default_tracking();
        }
        if !matches!(settings.page_font.as_str(), "" | "sans" | "serif" | "mono") {
            settings.page_font.clear();
        }
        if settings.page_font_size != 0 && !(12..=24).contains(&settings.page_font_size) {
            settings.page_font_size = 0;
        }
        if !PAGE_LANGUAGES.iter().any(|(code, _)| *code == settings.page_language) {
            settings.page_language.clear();
        }
        if !HISTORY_RETENTIONS.contains(&settings.history_retention_days) {
            settings.history_retention_days = 0;
        }
        if !settings.ui_scale.is_finite() {
            settings.ui_scale = 1.0;
        }
        settings.ui_scale = settings.ui_scale.clamp(0.75, 1.5);
        if !matches!(settings.ui_language.as_str(), "ru" | "en") {
            settings.ui_language = "ru".to_owned();
        }
        if !matches!(settings.theme_preset.as_str(), "" | "dark" | "light" | "high_contrast" | "sepia") {
            settings.theme_preset.clear();
        }
        if settings.theme_preset.is_empty() {
            settings.theme_preset = if settings.light_theme { "light" } else { "dark" }.to_owned();
        }
        if !matches!(settings.startup_mode.as_str(), "" | "start" | "home" | "restore") {
            settings.startup_mode.clear();
        }
        if settings.startup_mode.is_empty() {
            settings.startup_mode = if settings.restore_session { "restore" } else { "start" }.to_owned();
        }
        if settings.min_font_size > 32 {
            settings.min_font_size = 0;
        }
        if !matches!(settings.proxy_mode.as_str(), "system" | "direct" | "manual") {
            settings.proxy_mode = "system".to_owned();
        }
        settings.remote_debugging_port = settings.remote_debugging_port.min(65535);
        settings
    }

    pub fn save(&self) {
        if let Ok(json) = serde_json::to_string_pretty(self) {
            let path = settings_path();
            let tmp = path.with_extension("json.tmp");
            if std::fs::write(&tmp, json).is_ok() {
                let _ = std::fs::rename(&tmp, &path);
            }
        }
    }

    pub fn set_search(&mut self, template: &str, name: &str) {
        let template = template.trim();
        if template.is_empty() {
            return;
        }
        self.search_template = if template.contains("%s") {
            template.to_owned()
        } else {
            format!("{template}%s")
        };
        self.search_name = if name.trim().is_empty() {
            "поиск".to_owned()
        } else {
            name.trim().to_owned()
        };
        self.save();
    }

    pub fn set_homepage(&mut self, homepage: &str) {
        let homepage = homepage.trim();
        self.homepage = if homepage.is_empty() {
            String::new()
        } else if homepage.contains("://") || homepage.starts_with("about:") {
            homepage.to_owned()
        } else {
            format!("https://{homepage}")
        };
        self.save();
    }

    pub fn set_volume(&mut self, volume: f32) {
        self.volume = if volume.is_finite() {
            volume.clamp(0.0, 1.0)
        } else {
            default_volume()
        };
        self.save();
    }

    pub fn set_vertical_tabs(&mut self, enabled: bool) {
        self.vertical_tabs = enabled;
        self.save();
    }

    pub fn set_open_new_in_current(&mut self, enabled: bool) {
        self.open_new_in_current = enabled;
        self.save();
    }

    pub fn set_restore_session(&mut self, enabled: bool) {
        self.restore_session = enabled;
        self.save();
    }

    pub fn set_default_zoom(&mut self, zoom: f32) {
        self.default_zoom = if zoom.is_finite() {
            zoom.clamp(0.5, 2.0)
        } else {
            default_zoom()
        };
        self.save();
    }

    pub fn set_javascript_enabled(&mut self, enabled: bool) {
        self.javascript_enabled = enabled;
        self.save();
    }

    pub fn set_context_menu_enabled(&mut self, enabled: bool) {
        self.context_menu_enabled = enabled;
        self.save();
    }

    pub fn set_autofill_enabled(&mut self, enabled: bool) {
        self.autofill_enabled = enabled;
        self.save();
    }

    pub fn set_password_save(&mut self, enabled: bool) {
        self.password_save = enabled;
        self.save();
    }

    pub fn set_tracking_prevention(&mut self, level: u8) {
        self.tracking_prevention = level.min(3);
        self.save();
    }

    pub fn set_adblock_enabled(&mut self, enabled: bool) {
        self.adblock_enabled = enabled;
        self.save();
    }

    pub fn set_download_folder(&mut self, folder: &str) {
        let folder = folder.trim().to_owned();
        self.download_folder = folder;
        self.save();
    }

    pub fn set_ask_where_to_save(&mut self, enabled: bool) {
        self.ask_where_to_save = enabled;
        self.save();
    }

    pub fn set_clear_on_exit(&mut self, enabled: bool) {
        self.clear_on_exit = enabled;
        self.save();
    }

    pub fn set_memory_budget(&mut self, mb: u32) {
        self.memory_budget_mb = mb;
        self.save();
    }

    pub fn set_light_theme(&mut self, light: bool) {
        self.light_theme = light;
        self.save();
    }

    pub fn set_page_font(&mut self, font: &str) {
        self.page_font = match font {
            "sans" | "serif" | "mono" => font.to_owned(),
            _ => String::new(),
        };
        self.save();
    }

    pub fn set_page_font_size(&mut self, size: u32) {
        self.page_font_size = if (12..=24).contains(&size) { size } else { 0 };
        self.save();
    }

    pub fn set_page_language(&mut self, language: &str) {
        self.page_language = if PAGE_LANGUAGES.iter().any(|(code, _)| *code == language) {
            language.to_owned()
        } else {
            String::new()
        };
        self.save();
    }

    pub fn set_force_dark_mode(&mut self, enabled: bool) {
        self.force_dark_mode = enabled;
        self.save();
    }

    pub fn set_spellcheck_enabled(&mut self, enabled: bool) {
        self.spellcheck_enabled = enabled;
        self.save();
    }

    pub fn set_history_retention_days(&mut self, days: u32) {
        self.history_retention_days = if HISTORY_RETENTIONS.contains(&days) { days } else { 0 };
        self.save();
    }

    pub fn set_clear_history_on_exit(&mut self, enabled: bool) {
        self.clear_history_on_exit = enabled;
        self.save();
    }

    pub fn set_password_manager_enabled(&mut self, enabled: bool) {
        self.password_manager_enabled = enabled;
        self.save();
    }

    pub fn set_adblock_cosmetic_enabled(&mut self, enabled: bool) {
        self.adblock_cosmetic_enabled = enabled;
        self.save();
    }

    pub fn set_user_scripts_enabled(&mut self, enabled: bool) {
        self.user_scripts_enabled = enabled;
        self.save();
    }

    pub fn set_update_check_enabled(&mut self, enabled: bool) {
        self.update_check_enabled = enabled;
        self.save();
    }

    pub fn set_ui_scale(&mut self, scale: f32) {
        self.ui_scale = if scale.is_finite() { scale.clamp(0.75, 1.5) } else { 1.0 };
        self.save();
    }

    pub fn set_theme_preset(&mut self, preset: &str) {
        let preset = if matches!(preset, "dark" | "light" | "high_contrast" | "sepia") {
            preset
        } else {
            "dark"
        };
        self.theme_preset = preset.to_owned();
        self.light_theme = matches!(preset, "light" | "sepia");
        self.save();
    }

    pub fn set_ui_language(&mut self, language: &str) {
        self.ui_language = if language == "en" { "en".to_owned() } else { "ru".to_owned() };
        self.save();
    }

    pub fn set_startup_mode(&mut self, mode: &str) {
        self.startup_mode = match mode {
            "home" | "restore" => mode.to_owned(),
            _ => "start".to_owned(),
        };
        self.restore_session = self.startup_mode == "restore";
        self.save();
    }

    pub fn set_newtab_url(&mut self, url: &str) {
        let url = url.trim();
        self.newtab_url = if url.is_empty() || url.contains("://") || url.starts_with("about:") || url.starts_with("waterwolf:") {
            url.to_owned()
        } else {
            format!("https://{url}")
        };
        self.save();
    }

    pub fn set_newtab_wallpaper(&mut self, path: &str) {
        self.newtab_wallpaper = path.trim().to_owned();
        self.save();
    }

    pub fn set_show_bookmarks_bar(&mut self, show: bool) {
        self.show_bookmarks_bar = show;
        self.save();
    }

    pub fn set_font_family(&mut self, family: &str) {
        self.font_family = family.trim().chars().filter(|ch| !matches!(ch, ';' | '{' | '}' | '<' | '>')).take(120).collect();
        self.save();
    }

    pub fn set_min_font_size(&mut self, size: u32) {
        self.min_font_size = if (8..=32).contains(&size) { size } else { 0 };
        self.save();
    }

    pub fn set_spellcheck_languages(&mut self, langs: &str) {
        self.spellcheck_languages = langs.trim().to_owned();
        self.save();
    }

    pub fn set_custom_dictionary(&mut self, words: &str) {
        self.custom_dictionary = words.trim().to_owned();
        self.save();
    }

    pub fn set_private_search(&mut self, template: &str, name: &str) {
        let template = template.trim();
        if template.is_empty() {
            self.private_search_template.clear();
            self.private_search_name.clear();
        } else {
            self.private_search_template = if template.contains("%s") { template.to_owned() } else { format!("{template}%s") };
            self.private_search_name = if name.trim().is_empty() { "поиск".to_owned() } else { name.trim().to_owned() };
        }
        self.save();
    }

    pub fn set_https_only(&mut self, enabled: bool) {
        self.https_only = enabled;
        self.save();
    }

    pub fn set_secure_dns(&mut self, value: &str) {
        self.secure_dns = value.trim().to_owned();
        self.save();
    }

    pub fn set_proxy(&mut self, mode: &str, server: &str, bypass: &str) {
        self.proxy_mode = match mode {
            "direct" | "manual" => mode.to_owned(),
            _ => "system".to_owned(),
        };
        self.proxy_server = server.trim().to_owned();
        self.proxy_bypass = bypass.trim().to_owned();
        self.save();
    }

    pub fn set_webrtc_protected(&mut self, enabled: bool) {
        self.webrtc_protected = enabled;
        self.save();
    }

    pub fn set_autoplay_blocked(&mut self, enabled: bool) {
        self.autoplay_blocked = enabled;
        self.save();
    }

    pub fn set_fingerprint_protection(&mut self, enabled: bool) {
        self.fingerprint_protection = enabled;
        self.save();
    }

    pub fn set_cookie_banner_block(&mut self, enabled: bool) {
        self.cookie_banner_block = enabled;
        self.save();
    }

    pub fn set_safe_browsing(&mut self, enabled: bool) {
        self.safe_browsing = enabled;
        self.save();
    }

    pub fn set_adblock_allowlist(&mut self, list: Vec<String>) {
        self.adblock_allowlist = list;
        self.save();
    }

    pub fn set_extensions_enabled(&mut self, enabled: bool) {
        self.extensions_enabled = enabled;
        self.save();
    }

    pub fn set_auto_update(&mut self, enabled: bool) {
        self.auto_update = enabled;
        self.save();
    }

    pub fn set_auto_open_downloads(&mut self, value: &str) {
        self.auto_open_downloads = value.trim().to_owned();
        self.save();
    }

    pub fn set_remote_debugging_port(&mut self, port: u16) {
        self.remote_debugging_port = port;
        self.save();
    }

    pub fn set_ui_toggles(&mut self, reduced_motion: bool, caret_browsing: bool) {
        self.reduced_motion = reduced_motion;
        self.caret_browsing = caret_browsing;
        self.save();
    }

    pub fn search_for(&self, query: &str, private: bool) -> Url {
        let encoded: String = url::form_urlencoded::byte_serialize(query.as_bytes()).collect();
        let template = if private && self.private_search_template.contains("%s") {
            self.private_search_template.as_str()
        } else if self.search_template.contains("%s") {
            self.search_template.as_str()
        } else {
            DEFAULT_SEARCH_TEMPLATE
        };
        let text = template.replacen("%s", &encoded, 1);
        Url::parse(&text).unwrap_or_else(|_| Url::parse("https://duckduckgo.com/").expect("valid fallback URL"))
    }

    /// Find an extra search engine by its keyword (`@yt`, `yt`).
    pub fn engine_for_keyword(&self, keyword: &str) -> Option<&SearchEngineDef> {
        let keyword = keyword.trim().trim_start_matches('@').to_lowercase();
        self.custom_search_engines.iter().find(|engine| {
            !engine.keyword.is_empty() && engine.keyword.trim().trim_start_matches('@').eq_ignore_ascii_case(&keyword)
        })
    }

    /// URL of a search query for the configured engine.
    pub fn search(&self, query: &str) -> Url {
        let encoded: String = url::form_urlencoded::byte_serialize(query.as_bytes()).collect();
        let template = if self.search_template.contains("%s") {
            self.search_template.as_str()
        } else {
            DEFAULT_SEARCH_TEMPLATE
        };
        let text = template.replacen("%s", &encoded, 1);
        Url::parse(&text)
            .unwrap_or_else(|_| Url::parse("https://duckduckgo.com/").expect("valid fallback URL"))
    }
}
