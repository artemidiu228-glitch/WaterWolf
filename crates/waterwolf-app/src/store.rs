//! Browsing history and bookmarks, persisted as JSON files in the profile
//! directory (`%LOCALAPPDATA%\Waterwolf`), plus omnibox suggestions built from
//! both lists.

use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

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

const HISTORY_LIMIT: usize = 3000;

#[derive(Default)]
pub struct Store {
    pub history: Vec<HistoryEntry>,
    pub bookmarks: Vec<Bookmark>,
    history_dirty: bool,
    bookmarks_dirty: bool,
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

fn write_json<T: Serialize>(path: &PathBuf, value: &T) {
    if let Ok(json) = serde_json::to_string(value) {
        let tmp = path.with_extension("json.tmp");
        if std::fs::write(&tmp, json).is_ok() {
            let _ = std::fs::rename(&tmp, path);
        }
    }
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
        Self {
            history,
            bookmarks,
            history_dirty: false,
            bookmarks_dirty: false,
        }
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
    }

    /// Refresh the stored title once the page reports it (after load).
    pub fn update_title(&mut self, url: &str, title: &str) {
        if title.is_empty() {
            return;
        }
        if let Some(entry) = self
            .history
            .iter_mut()
            .find(|entry| entry.url == url && entry.title != title)
        {
            entry.title = title.to_owned();
            self.history_dirty = true;
        }
        if let Some(entry) = self
            .bookmarks
            .iter_mut()
            .find(|entry| entry.url == url && entry.title != title)
        {
            entry.title = title.to_owned();
            self.bookmarks_dirty = true;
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
            false
        } else {
            self.bookmarks.push(Bookmark {
                url: url.to_owned(),
                title: title.to_owned(),
                added: now_unix(),
            });
            self.bookmarks_dirty = true;
            true
        }
    }

    pub fn remove_bookmark(&mut self, url: &str) {
        let before = self.bookmarks.len();
        self.bookmarks.retain(|bookmark| bookmark.url != url);
        if self.bookmarks.len() != before {
            self.bookmarks_dirty = true;
        }
    }

    pub fn clear_history(&mut self) {
        self.history.clear();
        self.history_dirty = true;
    }

    pub fn suggestions(&self, query: &str, limit: usize) -> Vec<Suggestion> {
        let query = query.trim().to_lowercase();
        if query.is_empty() {
            return Vec::new();
        }
        let matches = |title: &str, url: &str| {
            title.to_lowercase().contains(&query) || url.to_lowercase().contains(&query)
        };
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
    }
}
