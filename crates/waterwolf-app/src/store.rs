//! Browsing history and bookmarks, persisted as JSON files in the profile
//! directory (`%LOCALAPPDATA%\Waterwolf`), plus omnibox suggestions built from
//! both lists.

use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::favicons::{QuickLink, default_quick_links};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct HistoryEntry {
    pub url: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub last_visit: u64,
    #[serde(default)]
    pub visits: u32,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Bookmark {
    #[serde(default)]
    pub id: String,
    pub url: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub added: u64,
    /// Parent folder id; empty means the root folder.
    #[serde(default)]
    pub parent: String,
    /// A folder entry has no URL and can contain other bookmarks.
    #[serde(default)]
    pub folder: bool,
    /// Optional bookmark keyword for omnibox search.
    #[serde(default)]
    pub keyword: String,
    /// Sort position inside the parent folder.
    #[serde(default)]
    pub order: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct DownloadEntry {
    pub id: u64,
    pub url: String,
    #[serde(default)]
    pub filename: String,
    #[serde(default)]
    pub path: String,
    #[serde(default)]
    pub total: u64,
    #[serde(default)]
    pub received: u64,
    /// "active", "done", "failed" or "cancelled".
    #[serde(default)]
    pub state: String,
    #[serde(default)]
    pub error: String,
    #[serde(default)]
    pub started: u64,
    #[serde(default)]
    pub finished: u64,
    #[serde(default)]
    pub paused: bool,
    /// Server supports HTTP Range / partial file can be resumed.
    #[serde(default = "default_true")]
    pub resumable: bool,
    #[serde(default)]
    pub mime: String,
    /// Unix timestamp before which a queued download should not start (0 = now).
    #[serde(default)]
    pub scheduled: u64,
    /// Paused by the download queue/schedule rather than by the user.
    #[serde(default)]
    pub held: bool,
}

fn default_true() -> bool {
    true
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SuggestionKind {
    Bookmark,
    History,
}

#[derive(Clone, Debug)]
pub struct Suggestion {
    pub kind: SuggestionKind,
    pub title: String,
    pub url: String,
}

const HISTORY_LIMIT: usize = 50_000;

#[derive(Default)]
pub struct Store {
    pub history: Vec<HistoryEntry>,
    pub bookmarks: Vec<Bookmark>,
    pub downloads: Vec<DownloadEntry>,
    pub quick_links: Vec<QuickLink>,
    /// Incremented whenever history or bookmarks change; the UI uses it to
    /// invalidate its cached library rows and omnibox suggestions.
    generation: u64,
    history_dirty: bool,
    bookmarks_dirty: bool,
    downloads_dirty: bool,
    quick_links_dirty: bool,
}

fn now_unix() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or(0)
}

fn history_path() -> PathBuf {
    crate::app::profile_dir().join("history.json")
}

fn bookmarks_path() -> PathBuf {
    crate::app::profile_dir().join("bookmarks.json")
}

fn downloads_path() -> PathBuf {
    crate::app::profile_dir().join("downloads.json")
}

fn quick_links_path() -> PathBuf {
    crate::app::profile_dir().join("quick_links.json")
}

fn write_json<T: Serialize>(path: &PathBuf, value: &T) {
    if let Ok(json) = serde_json::to_string(value) {
        let tmp = path.with_extension("json.tmp");
        if std::fs::write(&tmp, json).is_ok() {
            let _ = std::fs::rename(&tmp, path);
        }
    }
}

/// Case-insensitive substring search without allocating for ASCII text.
pub fn contains_ci(haystack: &str, needle_lower: &str) -> bool {
    if needle_lower.is_empty() {
        return true;
    }
    if haystack.is_ascii() && needle_lower.is_ascii() {
        let hay = haystack.as_bytes();
        let needle = needle_lower.as_bytes();
        if needle.len() > hay.len() {
            return false;
        }
        return hay.windows(needle.len()).any(|window| {
            window
                .iter()
                .zip(needle)
                .all(|(byte, expected)| byte.to_ascii_lowercase() == *expected)
        });
    }
    let needle: Vec<char> = needle_lower.chars().collect();
    haystack.char_indices().any(|(start, _)| {
        let mut matched = 0;
        for ch in haystack[start..].chars() {
            if matched == needle.len() {
                break;
            }
            let lower = ch.to_lowercase().next().unwrap_or(ch);
            if lower != needle[matched] {
                break;
            }
            matched += 1;
        }
        matched == needle.len()
    })
}

impl Store {
    pub fn load() -> Self {
        let history = std::fs::read_to_string(history_path())
            .ok()
            .and_then(|raw| serde_json::from_str(&raw).ok())
            .unwrap_or_default();
        let mut bookmarks: Vec<Bookmark> = std::fs::read_to_string(bookmarks_path())
            .ok()
            .and_then(|raw| serde_json::from_str(&raw).ok())
            .unwrap_or_default();
        let mut used_ids: std::collections::HashSet<String> = bookmarks
            .iter()
            .filter(|bookmark| !bookmark.id.is_empty())
            .map(|bookmark| bookmark.id.clone())
            .collect();
        let mut next_id = 1u64;
        let mut order_by_parent: std::collections::HashMap<String, u64> = std::collections::HashMap::new();
        for bookmark in &mut bookmarks {
            if bookmark.id.is_empty() {
                let mut id = format!("b{next_id}");
                while used_ids.contains(&id) {
                    next_id += 1;
                    id = format!("b{next_id}");
                }
                used_ids.insert(id.clone());
                bookmark.id = id;
                next_id += 1;
            }
            if bookmark.folder {
                bookmark.url.clear();
            }
            let next_order = order_by_parent.entry(bookmark.parent.clone()).or_insert(0);
            if bookmark.order == 0 {
                *next_order += 1;
                bookmark.order = *next_order;
            } else {
                *next_order = (*next_order).max(bookmark.order);
            }
        }
        let mut downloads: Vec<DownloadEntry> = std::fs::read_to_string(downloads_path())
            .ok()
            .and_then(|raw| serde_json::from_str(&raw).ok())
            .unwrap_or_default();
        for entry in &mut downloads {
            if entry.state == "active" {
                // Keep the journal entry alive so the shell can resume it on startup.
                entry.state = "active".to_owned();
                entry.paused = true;
            }
        }
        let quick_links: Vec<QuickLink> = std::fs::read_to_string(quick_links_path())
            .ok()
            .and_then(|raw| serde_json::from_str::<Vec<QuickLink>>(&raw).ok())
            .unwrap_or_else(default_quick_links);
        Self {
            history,
            bookmarks,
            downloads,
            quick_links,
            generation: 1,
            history_dirty: false,
            bookmarks_dirty: true,
            downloads_dirty: false,
            quick_links_dirty: false,
        }
    }

    pub fn generation(&self) -> u64 {
        self.generation
    }

    fn bump(&mut self) {
        self.generation = self.generation.wrapping_add(1);
    }

    pub fn record_visit(&mut self, url: &str, title: &str) {
        if !(url.starts_with("http://") || url.starts_with("https://")) {
            return;
        }
        let now = now_unix();
        if let Some(entry) = self.history.iter_mut().find(|entry| entry.url == url) {
            entry.last_visit = now;
            entry.visits = entry.visits.saturating_add(1);
            if !title.is_empty() {
                entry.title = title.to_owned();
            }
        } else {
            self.history.push(HistoryEntry {
                url: url.to_owned(),
                title: title.to_owned(),
                last_visit: now,
                visits: 1,
            });
            while self.history.len() > HISTORY_LIMIT {
                let oldest = self
                    .history
                    .iter()
                    .enumerate()
                    .min_by_key(|(_, entry)| entry.last_visit)
                    .map(|(index, _)| index);
                match oldest {
                    Some(index) => {
                        self.history.remove(index);
                    },
                    None => break,
                }
            }
        }
        self.history_dirty = true;
        self.bump();
    }

    /// Refresh the stored title once the page reports it (after load).
    pub fn update_title(&mut self, url: &str, title: &str) {
        if title.is_empty() {
            return;
        }
        let mut changed = false;
        if let Some(entry) = self
            .history
            .iter_mut()
            .find(|entry| entry.url == url && entry.title != title)
        {
            entry.title = title.to_owned();
            self.history_dirty = true;
            changed = true;
        }
        if let Some(entry) = self
            .bookmarks
            .iter_mut()
            .find(|entry| entry.url == url && entry.title != title)
        {
            entry.title = title.to_owned();
            self.bookmarks_dirty = true;
            changed = true;
        }
        if changed {
            self.bump();
        }
    }

    pub fn is_bookmarked(&self, url: &str) -> bool {
        self.bookmarks
            .iter()
            .any(|bookmark| !bookmark.folder && bookmark.url == url)
    }

    fn next_bookmark_id(&self) -> String {
        let mut index = self.bookmarks.len() as u64 + 1;
        loop {
            let id = format!("b{index}");
            if !self.bookmarks.iter().any(|bookmark| bookmark.id == id) {
                return id;
            }
            index += 1;
        }
    }

    pub fn bookmark_by_id(&self, id: &str) -> Option<&Bookmark> {
        self.bookmarks.iter().find(|bookmark| bookmark.id == id)
    }

    pub fn bookmarks_in(&self, parent: &str) -> Vec<Bookmark> {
        let mut list: Vec<Bookmark> = self
            .bookmarks
            .iter()
            .filter(|bookmark| bookmark.parent == parent)
            .cloned()
            .collect();
        list.sort_by(|a, b| {
            a.order
                .cmp(&b.order)
                .then_with(|| b.folder.cmp(&a.folder))
                .then_with(|| a.title.to_lowercase().cmp(&b.title.to_lowercase()))
        });
        list
    }

    pub fn add_bookmark(&mut self, url: &str, title: &str, parent: &str) -> String {
        if let Some(existing) = self
            .bookmarks
            .iter()
            .find(|bookmark| !bookmark.folder && bookmark.url == url)
        {
            return existing.id.clone();
        }
        let id = self.next_bookmark_id();
        let parent = if parent.is_empty() || !self.bookmarks.iter().any(|b| b.folder && b.id == parent) {
            String::new()
        } else {
            parent.to_owned()
        };
        let order = self.next_bookmark_order(&parent);
        self.bookmarks.push(Bookmark {
            id: id.clone(),
            url: url.to_owned(),
            title: title.to_owned(),
            added: now_unix(),
            parent,
            folder: false,
            keyword: String::new(),
            order,
        });
        self.bookmarks_dirty = true;
        self.bump();
        id
    }

    pub fn add_bookmark_folder(&mut self, name: &str, parent: &str) -> String {
        let id = self.next_bookmark_id();
        let parent = if parent.is_empty() || !self.bookmarks.iter().any(|b| b.folder && b.id == parent) {
            String::new()
        } else {
            parent.to_owned()
        };
        let order = self.next_bookmark_order(&parent);
        self.bookmarks.push(Bookmark {
            id: id.clone(),
            url: String::new(),
            title: if name.trim().is_empty() { "Новая папка".to_owned() } else { name.trim().to_owned() },
            added: now_unix(),
            parent,
            folder: true,
            keyword: String::new(),
            order,
        });
        self.bookmarks_dirty = true;
        self.bump();
        id
    }

    pub fn update_bookmark(&mut self, id: &str, title: &str, url: &str, keyword: &str, parent: &str) {
        let parent_valid = parent.is_empty()
            || (parent != id && self.bookmarks.iter().any(|b| b.folder && b.id == parent));
        let Some(index) = self.bookmarks.iter().position(|bookmark| bookmark.id == id) else {
            return;
        };
        let old_parent = self.bookmarks[index].parent.clone();
        let moved = parent_valid && old_parent != parent;
        let order = if moved {
            Some(self.next_bookmark_order(parent))
        } else {
            None
        };
        let bookmark = &mut self.bookmarks[index];
        bookmark.title = title.trim().to_owned();
        if !bookmark.folder {
            if !url.trim().is_empty() {
                bookmark.url = url.trim().to_owned();
            }
            bookmark.keyword = keyword.trim().trim_start_matches('@').to_owned();
        }
        if parent_valid {
            bookmark.parent = parent.to_owned();
        }
        if let Some(order) = order {
            bookmark.order = order;
        }
        self.bookmarks_dirty = true;
        self.bump();
    }

    fn next_bookmark_order(&self, parent: &str) -> u64 {
        self.bookmarks
            .iter()
            .filter(|bookmark| bookmark.parent == parent)
            .map(|bookmark| bookmark.order)
            .max()
            .unwrap_or(0)
            .saturating_add(1)
    }

    pub fn move_bookmark(&mut self, id: &str, parent: &str) {
        let parent_valid = parent.is_empty()
            || (parent != id && self.bookmarks.iter().any(|b| b.folder && b.id == parent));
        if !parent_valid {
            return;
        }
        let order = self
            .bookmarks
            .iter()
            .filter(|item| item.parent == parent && item.id != id)
            .map(|item| item.order)
            .max()
            .unwrap_or(0)
            .saturating_add(1);
        if let Some(bookmark) = self.bookmarks.iter_mut().find(|bookmark| bookmark.id == id) {
            if bookmark.parent != parent {
                bookmark.parent = parent.to_owned();
                bookmark.order = order;
                self.bookmarks_dirty = true;
                self.bump();
            }
        }
    }

    /// Move a bookmark/folder to a position inside `parent`; `index` is the
    /// zero-based slot among the parent's children after the move.
    pub fn reorder_bookmark(&mut self, id: &str, parent: &str, index: usize) {
        let parent_valid = parent.is_empty()
            || (parent != id && self.bookmarks.iter().any(|b| b.folder && b.id == parent));
        if !parent_valid {
            return;
        }
        let mut cursor = parent.to_owned();
        while !cursor.is_empty() {
            if cursor == id {
                return;
            }
            cursor = self
                .bookmarks
                .iter()
                .find(|b| b.id == cursor)
                .map(|b| b.parent.clone())
                .unwrap_or_default();
        }
        let mut children: Vec<String> = self
            .bookmarks
            .iter()
            .filter(|b| b.parent == parent && b.id != id)
            .map(|b| b.id.clone())
            .collect();
        children.sort_by_key(|child| {
            self.bookmarks
                .iter()
                .find(|b| &b.id == child)
                .map(|b| b.order)
                .unwrap_or(0)
        });
        let slot = index.min(children.len());
        children.insert(slot, id.to_owned());
        for (position, child) in children.iter().enumerate() {
            if let Some(bookmark) = self.bookmarks.iter_mut().find(|b| &b.id == child) {
                bookmark.parent = parent.to_owned();
                bookmark.order = (position as u64) + 1;
            }
        }
        self.bookmarks_dirty = true;
        self.bump();
    }

    pub fn remove_bookmark_by_id(&mut self, id: &str) {
        let mut remove = vec![id.to_owned()];
        let mut index = 0;
        while index < remove.len() {
            let parent = remove[index].clone();
            for bookmark in &self.bookmarks {
                if bookmark.parent == parent && !remove.contains(&bookmark.id) {
                    remove.push(bookmark.id.clone());
                }
            }
            index += 1;
        }
        let before = self.bookmarks.len();
        self.bookmarks.retain(|bookmark| !remove.contains(&bookmark.id));
        if self.bookmarks.len() != before {
            self.bookmarks_dirty = true;
            self.bump();
        }
    }

    /// Add or remove a bookmark; returns `true` when the page is now bookmarked.
    pub fn toggle_bookmark(&mut self, url: &str, title: &str) -> bool {
        if let Some(index) = self
            .bookmarks
            .iter()
            .position(|bookmark| !bookmark.folder && bookmark.url == url)
        {
            self.bookmarks.remove(index);
            self.bookmarks_dirty = true;
            self.bump();
            false
        } else {
            self.add_bookmark(url, title, "");
            true
        }
    }

    pub fn remove_bookmark(&mut self, url: &str) {
        let before = self.bookmarks.len();
        self.bookmarks.retain(|bookmark| bookmark.folder || bookmark.url != url);
        if self.bookmarks.len() != before {
            self.bookmarks_dirty = true;
            self.bump();
        }
    }

    pub fn set_quick_links(&mut self, links: Vec<QuickLink>) {
        self.quick_links = links;
        self.quick_links_dirty = true;
        self.bump();
    }

    pub fn clear_history(&mut self) {
        self.history.clear();
        self.history_dirty = true;
        self.bump();
    }

    /// Remove history entries visited within the last `seconds`.
    pub fn remove_history_since(&mut self, seconds: u64) -> usize {
        let cutoff = now_unix().saturating_sub(seconds);
        let before = self.history.len();
        self.history.retain(|entry| entry.last_visit < cutoff);
        let removed = before - self.history.len();
        if removed > 0 {
            self.history_dirty = true;
            self.bump();
        }
        removed
    }

    /// Remove all history entries belonging to a host (and its subdomains).
    pub fn remove_history_host(&mut self, host: &str) -> usize {
        let host = host.trim().trim_start_matches("www.").to_lowercase();
        if host.is_empty() {
            return 0;
        }
        let before = self.history.len();
        self.history.retain(|entry| {
            let entry_host = url::Url::parse(&entry.url)
                .ok()
                .and_then(|url| url.host_str().map(|h| h.trim_start_matches("www.").to_lowercase()))
                .unwrap_or_default();
            !(entry_host == host || entry_host.ends_with(&format!(".{host}")))
        });
        let removed = before - self.history.len();
        if removed > 0 {
            self.history_dirty = true;
            self.bump();
        }
        removed
    }

    /// Site statistics: `(host, visits, last_visit)` sorted by visits.
    pub fn history_sites(&self) -> Vec<(String, u32, u64)> {
        let mut map: std::collections::HashMap<String, (u32, u64)> = std::collections::HashMap::new();
        for entry in &self.history {
            let host = url::Url::parse(&entry.url)
                .ok()
                .and_then(|url| url.host_str().map(|h| h.trim_start_matches("www.").to_lowercase()))
                .unwrap_or_default();
            if host.is_empty() {
                continue;
            }
            let slot = map.entry(host).or_insert((0, 0));
            slot.0 = slot.0.saturating_add(entry.visits.max(1));
            slot.1 = slot.1.max(entry.last_visit);
        }
        let mut list: Vec<(String, u32, u64)> = map.into_iter().map(|(host, (visits, last))| (host, visits, last)).collect();
        list.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| b.2.cmp(&a.2)));
        list
    }

    pub fn clear_downloads(&mut self) {
        if !self.downloads.is_empty() {
            self.downloads.clear();
            self.downloads_dirty = true;
        }
    }

    pub fn clear_finished_downloads(&mut self) {
        let before = self.downloads.len();
        self.downloads.retain(|entry| entry.state == "active" || entry.state == "paused");
        if self.downloads.len() != before {
            self.downloads_dirty = true;
        }
    }

    pub fn history_mark_dirty(&mut self) {
        self.history_dirty = true;
        self.bump();
    }

    pub fn bookmarks_mark_dirty(&mut self) {
        self.bookmarks_dirty = true;
        self.bump();
    }

    /// Drop history entries older than `days` days (0 = keep everything).
    pub fn prune_history(&mut self, days: u32) -> usize {
        if days == 0 {
            return 0;
        }
        let cutoff = now_unix().saturating_sub(days as u64 * 86_400);
        let before = self.history.len();
        self.history.retain(|entry| entry.last_visit >= cutoff);
        let removed = before - self.history.len();
        if removed > 0 {
            self.history_dirty = true;
            self.bump();
        }
        removed
    }

    pub fn remove_history_entry(&mut self, url: &str) {
        let before = self.history.len();
        self.history.retain(|entry| entry.url != url);
        if self.history.len() != before {
            self.history_dirty = true;
            self.bump();
        }
    }

    pub fn add_download(&mut self, url: &str, filename: &str, path: &str, started: u64) -> u64 {
        let id = self.downloads.iter().map(|entry| entry.id).max().unwrap_or(0) + 1;
        self.downloads.push(DownloadEntry {
            id,
            url: url.to_owned(),
            filename: filename.to_owned(),
            path: path.to_owned(),
            total: 0,
            received: 0,
            state: "active".to_owned(),
            error: String::new(),
            started,
            finished: 0,
            paused: false,
            resumable: true,
            mime: String::new(),
            scheduled: 0,
            held: false,
        });
        self.downloads_dirty = true;
        id
    }

    pub fn download_mut(&mut self, id: u64) -> Option<&mut DownloadEntry> {
        self.downloads.iter_mut().find(|entry| entry.id == id)
    }

    pub fn remove_download(&mut self, id: u64) {
        let before = self.downloads.len();
        self.downloads.retain(|entry| entry.id != id);
        if self.downloads.len() != before {
            self.downloads_dirty = true;
        }
    }

    pub fn mark_downloads_dirty(&mut self) {
        self.downloads_dirty = true;
    }

    pub fn suggestions(&self, query: &str, limit: usize) -> Vec<Suggestion> {
        let query = query.trim().to_lowercase();
        if query.is_empty() {
            return Vec::new();
        }
        let matches = |title: &str, url: &str| contains_ci(title, &query) || contains_ci(url, &query);
        let mut out: Vec<Suggestion> = Vec::new();
        for bookmark in &self.bookmarks {
            if out.len() >= limit {
                break;
            }
            if bookmark.folder || bookmark.url.is_empty() {
                continue;
            }
            if matches(&bookmark.title, &bookmark.url)
                || (!bookmark.keyword.is_empty() && query == bookmark.keyword.to_lowercase())
            {
                out.push(Suggestion {
                    kind: SuggestionKind::Bookmark,
                    title: if bookmark.title.is_empty() {
                        bookmark.url.clone()
                    } else {
                        bookmark.title.clone()
                    },
                    url: bookmark.url.clone(),
                });
            }
        }
        let mut history: Vec<&HistoryEntry> = self
            .history
            .iter()
            .filter(|entry| {
                matches(&entry.title, &entry.url)
                    && !out.iter().any(|suggestion| suggestion.url == entry.url)
            })
            .collect();
        history.sort_by(|a, b| b.last_visit.cmp(&a.last_visit));
        for entry in history.into_iter().take(limit.saturating_sub(out.len())) {
            out.push(Suggestion {
                kind: SuggestionKind::History,
                title: if entry.title.is_empty() {
                    entry.url.clone()
                } else {
                    entry.title.clone()
                },
                url: entry.url.clone(),
            });
        }
        out
    }

    pub fn save_if_dirty(&mut self) {
        if self.history_dirty {
            write_json(&history_path(), &self.history);
            self.history_dirty = false;
        }
        if self.bookmarks_dirty {
            write_json(&bookmarks_path(), &self.bookmarks);
            self.bookmarks_dirty = false;
        }
        if self.downloads_dirty {
            write_json(&downloads_path(), &self.downloads);
            self.downloads_dirty = false;
        }
        if self.quick_links_dirty {
            write_json(&quick_links_path(), &self.quick_links);
            self.quick_links_dirty = false;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prune_history_respects_retention_days() {
        let now = now_unix();
        let mut store = Store::default();
        store.history = vec![
            HistoryEntry {
                url: "https://old.example/".into(),
                title: "Old".into(),
                last_visit: now.saturating_sub(40 * 86_400),
                visits: 1,
            },
            HistoryEntry {
                url: "https://fresh.example/".into(),
                title: "Fresh".into(),
                last_visit: now.saturating_sub(86_400),
                visits: 1,
            },
        ];
        assert_eq!(store.prune_history(30), 1);
        assert_eq!(store.history.len(), 1);
        assert_eq!(store.history[0].url, "https://fresh.example/");
        assert_eq!(store.prune_history(0), 0);
    }

    #[test]
    fn bookmark_folders_keep_children_and_remove_recursively() {
        let mut store = Store::default();
        let folder = store.add_bookmark_folder("Работа", "");
        let nested = store.add_bookmark_folder("Проекты", &folder);
        let bookmark = store.add_bookmark("https://example.com/", "Example", &nested);
        let other = store.add_bookmark("https://other.example/", "Other", "");
        assert_eq!(store.bookmarks_in("").len(), 2);
        assert_eq!(store.bookmarks_in(&folder).len(), 1);
        assert_eq!(store.bookmarks_in(&nested).len(), 1);
        assert_eq!(store.bookmark_by_id(&bookmark).map(|b| b.title.as_str()), Some("Example"));
        store.update_bookmark(&bookmark, "Renamed", "https://example.com/", "@ex", &folder);
        assert_eq!(store.bookmark_by_id(&bookmark).map(|b| b.keyword.as_str()), Some("ex"));
        assert_eq!(store.bookmark_by_id(&bookmark).map(|b| b.parent.as_str()), Some(folder.as_str()));
        store.move_bookmark(&other, &nested);
        assert_eq!(store.bookmark_by_id(&other).map(|b| b.parent.as_str()), Some(nested.as_str()));
        store.remove_bookmark_by_id(&folder);
        assert_eq!(store.bookmarks.len(), 0);
    }

    #[test]
    fn history_removal_helpers_filter_by_time_and_host() {
        let now = now_unix();
        let mut store = Store::default();
        store.history = vec![
            HistoryEntry { url: "https://a.example/".into(), title: "A".into(), last_visit: now, visits: 1 },
            HistoryEntry { url: "https://a.example/old".into(), title: "Old".into(), last_visit: now.saturating_sub(90_000), visits: 1 },
            HistoryEntry { url: "https://b.example/".into(), title: "B".into(), last_visit: now, visits: 1 },
        ];
        assert_eq!(store.remove_history_host("a.example"), 2);
        assert_eq!(store.history.len(), 1);
        assert_eq!(store.history_sites().len(), 1);
        assert_eq!(store.remove_history_since(3600), 1);
    }
}
