//! Cross-window registry and tab hand-off files.
//!
//! Every Waterwolf window writes a small heartbeat file with its screen
//! rectangle. Dragging a tab outside the window (or choosing another window in
//! the tab menu) drops a transfer file that the target window picks up on its
//! next maintenance tick.

use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
pub struct WindowInfo {
    pub id: String,
    pub pid: u32,
    pub title: String,
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    pub updated: u64,
    #[serde(default)]
    pub active_url: String,
    #[serde(default)]
    pub active_title: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
pub struct TransferredTab {
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub pinned: bool,
    #[serde(default)]
    pub group: String,
}

fn dir() -> PathBuf {
    let dir = crate::app::profile_dir().join("windows");
    let _ = std::fs::create_dir_all(&dir);
    dir
}

fn info_path(id: &str) -> PathBuf {
    dir().join(format!("{id}.json"))
}

fn incoming_path(id: &str) -> PathBuf {
    dir().join(format!("incoming-{id}.json"))
}

fn safe_id(id: &str) -> bool {
    !id.is_empty() && id.chars().all(|ch| ch.is_ascii_alphanumeric() || ch == '-' || ch == '_')
}

pub fn update(info: &WindowInfo) {
    if !safe_id(&info.id) {
        return;
    }
    if let Ok(json) = serde_json::to_string(info) {
        let path = info_path(&info.id);
        let tmp = path.with_extension("json.tmp");
        if std::fs::write(&tmp, json).is_ok() {
            let _ = std::fs::rename(&tmp, path);
        }
    }
}

pub fn remove(id: &str) {
    if !safe_id(id) {
        return;
    }
    let _ = std::fs::remove_file(info_path(id));
    let _ = std::fs::remove_file(incoming_path(id));
}

pub fn list() -> Vec<WindowInfo> {
    let now = crate::timeutil::now_unix();
    let mut out = Vec::new();
    let Ok(entries) = std::fs::read_dir(dir()) else {
        return out;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let Some(name) = path.file_name().and_then(|name| name.to_str()) else { continue; };
        if !name.ends_with(".json") || name.starts_with("incoming-") {
            continue;
        }
        let Ok(raw) = std::fs::read_to_string(&path) else { continue; };
        let Ok(info) = serde_json::from_str::<WindowInfo>(&raw) else { continue; };
        if now.saturating_sub(info.updated) > 20 {
            let _ = std::fs::remove_file(&path);
            continue;
        }
        out.push(info);
    }
    out.sort_by_key(|info| info.id.clone());
    out
}

/// Find a different window whose screen rectangle contains a physical pixel.
pub fn find_at_point(exclude_id: &str, x: i32, y: i32) -> Option<WindowInfo> {
    list()
        .into_iter()
        .filter(|info| info.id != exclude_id)
        .find(|info| {
            let left = info.x;
            let top = info.y;
            let right = info.x.saturating_add(info.width as i32);
            let bottom = info.y.saturating_add(info.height as i32);
            x >= left && x <= right && y >= top && y <= bottom
        })
}

pub fn send_tab(target_id: &str, tab: TransferredTab) {
    if !safe_id(target_id) {
        return;
    }
    let path = incoming_path(target_id);
    let mut pending: Vec<TransferredTab> = std::fs::read_to_string(&path)
        .ok()
        .and_then(|raw| serde_json::from_str(&raw).ok())
        .unwrap_or_default();
    pending.push(tab);
    if let Ok(json) = serde_json::to_string(&pending) {
        let tmp = path.with_extension("json.tmp");
        if std::fs::write(&tmp, json).is_ok() {
            let _ = std::fs::rename(&tmp, path);
        }
    }
}

pub fn take_incoming(id: &str) -> Vec<TransferredTab> {
    if !safe_id(id) {
        return Vec::new();
    }
    let path = incoming_path(id);
    let pending: Vec<TransferredTab> = std::fs::read_to_string(&path)
        .ok()
        .and_then(|raw| serde_json::from_str(&raw).ok())
        .unwrap_or_default();
    if !pending.is_empty() {
        let _ = std::fs::remove_file(&path);
    }
    pending
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_window_ids() {
        assert!(safe_id("w-123-1"));
        assert!(!safe_id("../evil"));
        assert!(!safe_id(""));
    }
}
