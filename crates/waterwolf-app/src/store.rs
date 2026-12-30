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
    pub url: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub added: u64,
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
        let bookmarks = std::fs::read_to_string(bookmarks_path())
            .ok()
            .and_then(|raw| serde_json::from_str(&raw).ok())
            .unwrap_or_default();
        let mut downloads: Vec<DownloadEntry> = std::fs::read_to_string(downloads_path())
            .ok()
            .and_then(|raw| serde_json::from_str(&raw).ok())
            .unwrap_or_default();
        for entry in &mut downloads {
            if entry.state == "active" {
                entry.state = "cancelled".to_owned();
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
            bookmarks_dirty: false,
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
        self.bookmarks.iter().any(|bookmark| bookmark.url == url)
    }

    /// Add or remove a bookmark; returns `true` when the page is now bookmarked.
    pub fn toggle_bookmark(&mut self, url: &str, title: &str) -> bool {
        if let Some(index) = self
            .bookmarks
            .iter()
            .position(|bookmark| bookmark.url == url)
        {
            self.bookmarks.remove(index);
            self.bookmarks_dirty = true;
            self.bump();
            false
        } else {
            self.bookmarks.push(Bookmark {
                url: url.to_owned(),
                title: title.to_owned(),
                added: now_unix(),
            });
            self.bookmarks_dirty = true;
            self.bump();
            true
        }
    }

    pub fn remove_bookmark(&mut self, url: &str) {
        let before = self.bookmarks.len();
        self.bookmarks.retain(|bookmark| bookmark.url != url);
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
            if matches(&bookmark.title, &bookmark.url) {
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
}
