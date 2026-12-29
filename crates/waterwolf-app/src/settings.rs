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

pub const DEFAULT_SEARCH_TEMPLATE: &str = "https://duckduckgo.com/?q=%s";
pub const DEFAULT_SEARCH_NAME: &str = "DuckDuckGo";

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
