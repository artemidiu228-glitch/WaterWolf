//! Per-site permissions and per-site zoom, persisted in `permissions.json`.

use std::collections::HashMap;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PermissionEntry {
    pub host: String,
    pub kind: String,
    pub allow: bool,
    #[serde(default)]
    pub updated: u64,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct PermissionStore {
    #[serde(default)]
    pub entries: Vec<PermissionEntry>,
    #[serde(default)]
    pub zoom: HashMap<String, f32>,
}

fn path() -> PathBuf {
    crate::app::profile_dir().join("permissions.json")
}

fn now_unix() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or(0)
}

pub fn normalize_host(host: &str) -> String {
    let host = host.trim().trim_end_matches('.').to_ascii_lowercase();
    host.strip_prefix("www.").unwrap_or(&host).to_owned()
}

impl PermissionStore {
    pub fn load() -> Self {
        let mut store: Self = std::fs::read_to_string(path())
            .ok()
            .and_then(|raw| serde_json::from_str(&raw).ok())
            .unwrap_or_default();
        store.entries.retain(|entry| !entry.host.is_empty() && !entry.kind.is_empty());
        store.entries.sort_by(|a, b| a.host.cmp(&b.host).then_with(|| a.kind.cmp(&b.kind)));
        store
    }

    pub fn save(&self) {
        if let Ok(json) = serde_json::to_string_pretty(self) {
            let path = path();
            let tmp = path.with_extension("json.tmp");
            if std::fs::write(&tmp, json).is_ok() {
                let _ = std::fs::rename(&tmp, &path);
            }
        }
    }

    pub fn decision(&self, host: &str, kind: &str) -> Option<bool> {
        let host = normalize_host(host);
        self.entries
            .iter()
            .find(|entry| entry.host == host && entry.kind == kind)
            .map(|entry| entry.allow)
    }

    pub fn set(&mut self, host: &str, kind: &str, allow: bool) {
        let host = normalize_host(host);
        if host.is_empty() || kind.is_empty() {
            return;
        }
        if let Some(entry) = self
            .entries
            .iter_mut()
            .find(|entry| entry.host == host && entry.kind == kind)
        {
            entry.allow = allow;
            entry.updated = now_unix();
        } else {
            self.entries.push(PermissionEntry {
                host,
                kind: kind.to_owned(),
                allow,
                updated: now_unix(),
            });
        }
        self.save();
    }

    pub fn remove(&mut self, host: &str, kind: &str) {
        let host = normalize_host(host);
        let before = self.entries.len();
        self.entries.retain(|entry| !(entry.host == host && entry.kind == kind));
        if self.entries.len() != before {
            self.save();
        }
    }

    pub fn clear(&mut self) {
        if !self.entries.is_empty() {
            self.entries.clear();
            self.save();
        }
    }

    pub fn zoom_for(&self, host: &str) -> Option<f32> {
        let host = normalize_host(host);
        self.zoom.get(&host).copied().filter(|value| value.is_finite())
    }

    pub fn set_zoom(&mut self, host: &str, zoom: Option<f32>) {
        let host = normalize_host(host);
        if host.is_empty() {
            return;
        }
        match zoom {
            Some(value) if value.is_finite() => {
                self.zoom.insert(host, value.clamp(0.3, 5.0));
            },
            _ => {
                self.zoom.remove(&host);
            },
        }
        self.save();
    }
}

pub fn kind_label(kind: &str) -> &'static str {
    match kind {
        "camera" => "Камера",
        "microphone" => "Микрофон",
        "geolocation" => "Геолокация",
        "notifications" => "Уведомления",
        "clipboard" => "Буфер обмена",
        "autoplay" => "Автозапуск медиа",
        _ => "Доступ",
    }
}


#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_hosts_and_reads_zoom() {
        assert_eq!(normalize_host(" WWW.Example.COM. "), "example.com");
        let mut store = PermissionStore::default();
        store.zoom.insert("example.com".into(), 1.25);
        assert_eq!(store.zoom_for("www.example.com"), Some(1.25));
        store.zoom.insert("broken".into(), f32::NAN);
        assert_eq!(store.zoom_for("broken"), None);
    }

    #[test]
    fn decisions_use_normalized_hosts() {
        let store = PermissionStore {
            entries: vec![PermissionEntry {
                host: "example.com".into(),
                kind: "microphone".into(),
                allow: true,
                updated: 0,
            }],
            zoom: HashMap::new(),
        };
        assert_eq!(store.decision("www.example.com", "microphone"), Some(true));
        assert_eq!(store.decision("example.com", "camera"), None);
    }
}
