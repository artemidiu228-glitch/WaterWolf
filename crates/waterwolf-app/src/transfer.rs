//! Import, export and profile backup helpers.

use std::path::{Path, PathBuf};

use crate::store::{Bookmark, HistoryEntry, Store};

fn html_escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

fn html_unescape(text: &str) -> String {
    text.replace("&quot;", "\"")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&amp;", "&")
}

pub fn bookmarks_html(store: &Store) -> String {
    let mut out = String::from(
        "<!DOCTYPE NETSCAPE-Bookmark-file-1>\n<!-- This is an automatically generated file.\n     It will be read and overwritten.\n     DO NOT EDIT! -->\n<META HTTP-EQUIV=\"Content-Type\" CONTENT=\"text/html; charset=UTF-8\">\n<TITLE>Bookmarks</TITLE>\n<H1>Bookmarks</H1>\n<DL><p>\n",
    );
    fn write_folder(store: &Store, parent: &str, indent: usize, out: &mut String) {
        let pad = "    ".repeat(indent);
        for item in store.bookmarks_in(parent) {
            if item.folder {
                out.push_str(&format!(
                    "{pad}<DT><H3 ADD_DATE=\"{}\">{}</H3>\n{pad}<DL><p>\n",
                    item.added,
                    html_escape(&item.title)
                ));
                write_folder(store, &item.id, indent + 1, out);
                out.push_str(&format!("{pad}</DL><p>\n"));
            } else {
                out.push_str(&format!(
                    "{pad}<DT><A HREF=\"{}\" ADD_DATE=\"{}\">{}</A>\n",
                    html_escape(&item.url),
                    item.added,
                    html_escape(&item.title)
                ));
            }
        }
    }
    write_folder(store, "", 1, &mut out);
    out.push_str("</DL><p>\n");
    out
}

/// Import a Netscape bookmark HTML file. Folders become real bookmark folders.
pub fn import_bookmarks_html(store: &mut Store, raw: &str) -> usize {
    let mut stack: Vec<String> = vec![String::new()];
    let mut count = 0usize;
    let lower = raw.to_lowercase();
    let bytes = raw.as_bytes();
    let mut index = 0usize;
    while index < bytes.len() {
        if lower[index..].starts_with("<dl") {
            // Opening <DL> after <H3> keeps the folder stack; top-level <DL> is ignored.
            index += 3;
            continue;
        }
        if lower[index..].starts_with("</dl") {
            if stack.len() > 1 {
                stack.pop();
            }
            index += 4;
            continue;
        }
        if lower[index..].starts_with("<h3") {
            if let Some(gt) = lower[index..].find('>') {
                let start = index + gt + 1;
                if let Some(end) = lower[start..].find("</h3>") {
                    let title = html_unescape(raw[start..start + end].trim());
                    let parent = stack.last().cloned().unwrap_or_default();
                    let id = store.add_bookmark_folder(&title, &parent);
                    stack.push(id);
                    count += 1;
                    index = start + end + 5;
                    continue;
                }
            }
        }
        if lower[index..].starts_with("<a ") {
            if let Some(gt) = lower[index..].find('>') {
                let tag = &raw[index..index + gt];
                let href = attribute(tag, "href").unwrap_or_default();
                let add_date = attribute(tag, "add_date")
                    .and_then(|value| value.parse::<u64>().ok())
                    .unwrap_or(0);
                let start = index + gt + 1;
                if let Some(end) = lower[start..].find("</a>") {
                    let title = html_unescape(raw[start..start + end].trim());
                    if href.starts_with("http://") || href.starts_with("https://") {
                        let parent = stack.last().cloned().unwrap_or_default();
                        if !store.is_bookmarked(&href) {
                            let id = store.add_bookmark(&href, &title, &parent);
                            if add_date > 0 {
                                if let Some(bookmark) = store.bookmarks.iter_mut().find(|b| b.id == id) {
                                    bookmark.added = add_date;
                                }
                            }
                            count += 1;
                        }
                    }
                    index = start + end + 4;
                    continue;
                }
            }
        }
        index += 1;
    }
    if count > 0 {
        store.bookmarks_mark_dirty();
    }
    count
}

fn attribute(tag: &str, name: &str) -> Option<String> {
    let lower = tag.to_lowercase();
    let needle = format!("{name}=\"");
    let start = lower.find(&needle)? + needle.len();
    let end = tag[start..].find('"')? + start;
    Some(html_unescape(&tag[start..end]))
}

pub fn history_json(store: &Store) -> String {
    serde_json::to_string_pretty(&store.history).unwrap_or_else(|_| "[]".to_owned())
}

pub fn history_csv(store: &Store) -> String {
    let mut out = String::from("url,title,last_visit,visits\n");
    for entry in &store.history {
        let escape = |value: &str| {
            if value.contains([',', '"', '\n', '\r']) {
                format!("\"{}\"", value.replace('"', "\"\""))
            } else {
                value.to_owned()
            }
        };
        out.push_str(&format!(
            "{},{},{},{}\n",
            escape(&entry.url),
            escape(&entry.title),
            entry.last_visit,
            entry.visits
        ));
    }
    out
}

pub fn history_html(store: &Store) -> String {
    let mut out = String::from("<!DOCTYPE NETSCAPE-Bookmark-file-1>\n<TITLE>History</TITLE>\n<H1>History</H1>\n<DL><p>\n");
    let mut entries: Vec<&HistoryEntry> = store.history.iter().collect();
    entries.sort_by(|a, b| b.last_visit.cmp(&a.last_visit));
    for entry in entries {
        out.push_str(&format!(
            "    <DT><A HREF=\"{}\" ADD_DATE=\"{}\">{}</A>\n",
            html_escape(&entry.url),
            entry.last_visit,
            html_escape(&entry.title)
        ));
    }
    out.push_str("</DL><p>\n");
    out
}

pub fn import_history_json(store: &mut Store, raw: &str) -> usize {
    let Ok(entries) = serde_json::from_str::<Vec<HistoryEntry>>(raw) else {
        return 0;
    };
    let mut count = 0;
    for entry in entries {
        if !(entry.url.starts_with("http://") || entry.url.starts_with("https://")) {
            continue;
        }
        if let Some(existing) = store.history.iter_mut().find(|item| item.url == entry.url) {
            if entry.last_visit > existing.last_visit {
                existing.last_visit = entry.last_visit;
                existing.title = entry.title;
            }
            existing.visits = existing.visits.max(entry.visits);
        } else {
            store.history.push(entry);
            count += 1;
        }
    }
    if count > 0 {
        store.history_mark_dirty();
    }
    count
}

pub fn import_history_html(store: &mut Store, raw: &str) -> usize {
    let lower = raw.to_lowercase();
    let mut count = 0usize;
    let mut index = 0usize;
    while index < raw.len() {
        if lower[index..].starts_with("<a ") {
            if let Some(gt) = lower[index..].find('>') {
                let tag = &raw[index..index + gt];
                if let Some(href) = attribute(tag, "href") {
                    let add_date = attribute(tag, "add_date")
                        .and_then(|value| value.parse::<u64>().ok())
                        .unwrap_or(0);
                    let start = index + gt + 1;
                    if let Some(end) = lower[start..].find("</a>") {
                        let title = html_unescape(raw[start..start + end].trim());
                        if href.starts_with("http://") || href.starts_with("https://") {
                            if import_history_entry(store, &href, &title, add_date, 1) {
                                count += 1;
                            }
                        }
                        index = start + end + 4;
                        continue;
                    }
                }
            }
        }
        index += 1;
    }
    if count > 0 {
        store.history_mark_dirty();
    }
    count
}

fn import_history_entry(store: &mut Store, url: &str, title: &str, last_visit: u64, visits: u32) -> bool {
    if !(url.starts_with("http://") || url.starts_with("https://")) {
        return false;
    }
    if let Some(existing) = store.history.iter_mut().find(|item| item.url == url) {
        if last_visit > existing.last_visit {
            existing.last_visit = last_visit;
            if !title.is_empty() {
                existing.title = title.to_owned();
            }
        }
        existing.visits = existing.visits.max(visits.max(1));
        return false;
    }
    store.history.push(HistoryEntry {
        url: url.to_owned(),
        title: title.to_owned(),
        last_visit,
        visits: visits.max(1),
    });
    true
}

fn copy_sqlite(src: &Path, dest: &Path) -> bool {
    if !src.is_file() {
        return false;
    }
    if std::fs::copy(src, dest).is_err() {
        return false;
    }
    for suffix in ["-wal", "-shm"] {
        let side = PathBuf::from(format!("{}{}", src.to_string_lossy(), suffix));
        if side.is_file() {
            let _ = std::fs::copy(&side, PathBuf::from(format!("{}{}", dest.to_string_lossy(), suffix)));
        }
    }
    true
}

#[cfg(target_os = "windows")]
pub fn import_firefox_data(store: &mut Store) -> Result<(usize, usize), String> {
    use rusqlite::Connection;
    let Some(profile) = crate::firefox_import::find_firefox_profile() else {
        return Err("Профиль Firefox не найден".to_owned());
    };
    let places = profile.join("places.sqlite");
    if !places.is_file() {
        return Err("В профиле Firefox нет places.sqlite".to_owned());
    }
    let temp = std::env::temp_dir().join(format!("waterwolf-places-{}.sqlite", std::process::id()));
    if !copy_sqlite(&places, &temp) {
        return Err("Не удалось прочитать places.sqlite".to_owned());
    }
    let result = (|| -> rusqlite::Result<(usize, usize)> {
        let connection = Connection::open(&temp)?;
        let mut history_count = 0usize;
        {
            let mut stmt = connection.prepare(
                "SELECT url, COALESCE(title, ''), COALESCE(last_visit_date, 0), COALESCE(visit_count, 1) FROM moz_places WHERE url LIKE 'http%'",
            )?;
            let rows = stmt.query_map([], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, i64>(2)?,
                    row.get::<_, i64>(3)?,
                ))
            })?;
            for row in rows.flatten() {
                let last = (row.2.max(0) as u64) / 1_000_000;
                if import_history_entry(store, &row.0, &row.1, last, row.3.max(1) as u32) {
                    history_count += 1;
                }
            }
        }
        let mut bookmark_count = 0usize;
        let root = store.add_bookmark_folder("Firefox", "");
        let mut folders: std::collections::HashMap<i64, String> = std::collections::HashMap::new();
        for root_id in [2i64, 3, 5] {
            folders.insert(root_id, root.clone());
        }
        let mut folder_rows: Vec<(i64, i64, String)> = Vec::new();
        {
            let mut stmt = connection.prepare(
                "SELECT id, parent, COALESCE(title, '') FROM moz_bookmarks WHERE type = 2 AND id NOT IN (1, 2, 3, 4, 5)",
            )?;
            let rows = stmt.query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?;
            for row in rows.flatten() {
                folder_rows.push(row);
            }
        }
        // Create folders breadth-first until no more parents resolve.
        for _ in 0..8 {
            let mut progress = false;
            for (id, parent, title) in folder_rows.clone() {
                if folders.contains_key(&id) {
                    continue;
                }
                if let Some(parent_id) = folders.get(&parent).cloned() {
                    let name = if title.trim().is_empty() { "Папка".to_owned() } else { title };
                    let new_id = store.add_bookmark_folder(&name, &parent_id);
                    folders.insert(id, new_id);
                    progress = true;
                }
            }
            if !progress {
                break;
            }
        }
        let mut stmt = connection.prepare(
            "SELECT b.parent, p.url, COALESCE(b.title, p.title, ''), COALESCE(b.dateAdded, 0) FROM moz_bookmarks b JOIN moz_places p ON p.id = b.fk WHERE b.type = 1",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?, row.get::<_, String>(2)?, row.get::<_, i64>(3)?))
        })?;
        for row in rows.flatten() {
            let (parent, url, title, added) = row;
            if !(url.starts_with("http://") || url.starts_with("https://")) {
                continue;
            }
            let parent_id = folders.get(&parent).cloned().unwrap_or_else(|| root.clone());
            if !store.is_bookmarked(&url) {
                let id = store.add_bookmark(&url, &title, &parent_id);
                if added > 0 {
                    if let Some(bookmark) = store.bookmarks.iter_mut().find(|b| b.id == id) {
                        bookmark.added = (added.max(0) as u64) / 1_000_000;
                    }
                }
                bookmark_count += 1;
            }
        }
        Ok((history_count, bookmark_count))
    })();
    let _ = std::fs::remove_file(&temp);
    for suffix in ["-wal", "-shm"] {
        let _ = std::fs::remove_file(PathBuf::from(format!("{}{}", temp.to_string_lossy(), suffix)));
    }
    let (history, bookmarks) = result.map_err(|err| format!("Ошибка чтения Firefox: {err}"))?;
    if history > 0 {
        store.history_mark_dirty();
    }
    if bookmarks > 0 {
        store.bookmarks_mark_dirty();
    }
    Ok((history, bookmarks))
}

#[cfg(not(target_os = "windows"))]
pub fn import_firefox_data(_store: &mut Store) -> Result<(usize, usize), String> {
    Err("Импорт Firefox доступен только в Windows-версии".to_owned())
}

#[cfg(target_os = "windows")]
fn chromium_roots() -> Vec<(&'static str, PathBuf)> {
    let Some(local) = std::env::var_os("LOCALAPPDATA").map(PathBuf::from) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for (name, rel) in [
        ("Chrome", "Google\\Chrome\\User Data"),
        ("Edge", "Microsoft\\Edge\\User Data"),
        ("Brave", "BraveSoftware\\Brave-Browser\\User Data"),
        ("Yandex", "Yandex\\YandexBrowser\\User Data"),
    ] {
        let base = local.join(rel);
        if base.is_dir() {
            out.push((name, base));
        }
    }
    out
}

#[cfg(target_os = "windows")]
pub fn import_chromium_data(store: &mut Store) -> Result<(usize, usize), String> {
    use rusqlite::Connection;
    let mut history_count = 0usize;
    let mut bookmark_count = 0usize;
    let mut found = false;
    for (browser_name, base) in chromium_roots() {
        let mut profiles: Vec<PathBuf> = Vec::new();
        let default = base.join("Default");
        if default.is_dir() {
            profiles.push(default);
        }
        if let Ok(entries) = std::fs::read_dir(&base) {
            for entry in entries.flatten() {
                let path = entry.path();
                let name = entry.file_name().to_string_lossy().to_string();
                if path.is_dir() && name.starts_with("Profile ") && !profiles.contains(&path) {
                    profiles.push(path);
                }
            }
        }
        for profile in profiles {
            let bookmarks_file = profile.join("Bookmarks");
            if bookmarks_file.is_file() {
                found = true;
                if let Ok(raw) = std::fs::read_to_string(&bookmarks_file) {
                    if let Ok(value) = serde_json::from_str::<serde_json::Value>(&raw) {
                        if let Some(roots) = value.get("roots") {
                            for (root_key, root_name) in [
                                ("bookmark_bar", "Панель закладок"),
                                ("other", "Другие закладки"),
                                ("synced", "Синхронизированные"),
                            ] {
                                if let Some(root_node) = roots.get(root_key) {
                                    let folder_name = format!("{browser_name} — {root_name}");
                                    let folder_id = store.add_bookmark_folder(&folder_name, "");
                                    bookmark_count += import_chromium_node(store, root_node, &folder_id);
                                }
                            }
                        }
                    }
                }
            }
            let history_file = profile.join("History");
            if history_file.is_file() {
                found = true;
                let temp = std::env::temp_dir().join(format!(
                    "waterwolf-chrome-history-{}.sqlite",
                    std::process::id()
                ));
                if copy_sqlite(&history_file, &temp) {
                    if let Ok(connection) = Connection::open(&temp) {
                        if let Ok(mut stmt) = connection.prepare(
                            "SELECT url, COALESCE(title, ''), COALESCE(last_visit_time, 0), COALESCE(visit_count, 1) FROM urls WHERE url LIKE 'http%'",
                        ) {
                            if let Ok(rows) = stmt.query_map([], |row| {
                                Ok((
                                    row.get::<_, String>(0)?,
                                    row.get::<_, String>(1)?,
                                    row.get::<_, i64>(2)?,
                                    row.get::<_, i64>(3)?,
                                ))
                            }) {
                                for row in rows.flatten() {
                                    let chrome_time = row.2.max(0) as u64;
                                    let last = chrome_time / 1_000_000;
                                    let last = if last > 11_644_473_600 { last - 11_644_473_600 } else { 0 };
                                    if import_history_entry(store, &row.0, &row.1, last, row.3.max(1) as u32) {
                                        history_count += 1;
                                    }
                                }
                            }
                        }
                    }
                    let _ = std::fs::remove_file(&temp);
                    for suffix in ["-wal", "-shm"] {
                        let _ = std::fs::remove_file(PathBuf::from(format!("{}{}", temp.to_string_lossy(), suffix)));
                    }
                }
            }
        }
    }
    if !found {
        return Err("Не найдены профили Chrome, Edge, Brave или Yandex".to_owned());
    }
    if history_count > 0 {
        store.history_mark_dirty();
    }
    if bookmark_count > 0 {
        store.bookmarks_mark_dirty();
    }
    Ok((history_count, bookmark_count))
}

#[cfg(target_os = "windows")]
fn import_chromium_node(store: &mut Store, node: &serde_json::Value, parent: &str) -> usize {
    let mut count = 0;
    let kind = node.get("type").and_then(|v| v.as_str()).unwrap_or("");
    if kind == "url" {
        if let Some(url) = node.get("url").and_then(|v| v.as_str()) {
            if url.starts_with("http://") || url.starts_with("https://") {
                let title = node.get("name").and_then(|v| v.as_str()).unwrap_or("");
                if !store.is_bookmarked(url) {
                    let id = store.add_bookmark(url, title, parent);
                    if let Some(added) = node.get("date_added").and_then(|v| v.as_str()) {
                        if let Ok(micros) = added.parse::<u64>() {
                            let secs = micros / 1_000_000;
                            if secs > 11_644_473_600 {
                                if let Some(bookmark) = store.bookmarks.iter_mut().find(|b| b.id == id) {
                                    bookmark.added = secs - 11_644_473_600;
                                }
                            }
                        }
                    }
                    count += 1;
                }
            }
        }
    } else if kind == "folder" {
        let title = node.get("name").and_then(|v| v.as_str()).unwrap_or("Папка");
        let folder_id = store.add_bookmark_folder(title, parent);
        if let Some(children) = node.get("children").and_then(|v| v.as_array()) {
            for child in children {
                count += import_chromium_node(store, child, &folder_id);
            }
        }
    }
    count
}

#[cfg(not(target_os = "windows"))]
pub fn import_chromium_data(_store: &mut Store) -> Result<(usize, usize), String> {
    Err("Импорт Chromium доступен только в Windows-версии".to_owned())
}

const BACKUP_ITEMS: &[&str] = &[
    "settings.json",
    "history.json",
    "bookmarks.json",
    "downloads.json",
    "quick_links.json",
    "passwords.dat",
    "permissions.json",
    "adblock_custom.txt",
    "adblock_updated.txt",
    "adblock_exceptions.txt",
    "vault_lock.json",
    "userscripts",
    "userstyles",
    "extensions",
];

fn copy_dir_all(source: &Path, dest: &Path) -> std::io::Result<usize> {
    let mut count = 0;
    std::fs::create_dir_all(dest)?;
    for entry in std::fs::read_dir(source)? {
        let entry = entry?;
        let path = entry.path();
        let target = dest.join(entry.file_name());
        if path.is_dir() {
            count += copy_dir_all(&path, &target)?;
        } else if path.is_file() {
            std::fs::copy(&path, &target)?;
            count += 1;
        }
    }
    Ok(count)
}

pub fn backup_profile_from(profile: &Path, dest: &Path) -> Result<usize, String> {
    std::fs::create_dir_all(dest).map_err(|err| format!("Не удалось создать папку резервной копии: {err}"))?;
    let mut count = 0;
    for item in BACKUP_ITEMS {
        let source = profile.join(item);
        let target = dest.join(item);
        if source.is_dir() {
            count += copy_dir_all(&source, &target).map_err(|err| format!("Ошибка копирования {item}: {err}"))?;
        } else if source.is_file() {
            std::fs::copy(&source, &target).map_err(|err| format!("Ошибка копирования {item}: {err}"))?;
            count += 1;
        }
    }
    let manifest = serde_json::json!({
        "app": "Waterwolf",
        "version": crate::VERSION,
        "created": crate::timeutil::now_unix(),
        "files": count,
    });
    let _ = std::fs::write(dest.join("waterwolf-backup.json"), manifest.to_string());
    Ok(count)
}

pub fn restore_profile_to(source: &Path, profile: &Path) -> Result<usize, String> {
    if !source.is_dir() {
        return Err("Папка резервной копии не найдена".to_owned());
    }
    let mut count = 0;
    for item in BACKUP_ITEMS {
        let from = source.join(item);
        let to = profile.join(item);
        if from.is_dir() {
            count += copy_dir_all(&from, &to).map_err(|err| format!("Ошибка восстановления {item}: {err}"))?;
        } else if from.is_file() {
            std::fs::copy(&from, &to).map_err(|err| format!("Ошибка восстановления {item}: {err}"))?;
            count += 1;
        }
    }
    Ok(count)
}

pub fn backup_profile(dest: &Path) -> Result<usize, String> {
    backup_profile_from(&crate::app::profile_dir(), dest)
}

pub fn restore_profile(source: &Path) -> Result<usize, String> {
    restore_profile_to(source, &crate::app::profile_dir())
}

/// Settings JSON export (without per-user tokens; Waterwolf has none).
pub fn export_settings(settings: &crate::settings::Settings) -> String {
    serde_json::to_string_pretty(settings).unwrap_or_else(|_| "{}".to_owned())
}

pub fn import_settings(settings: &mut crate::settings::Settings, raw: &str) -> bool {
    if let Ok(imported) = serde_json::from_str::<crate::settings::Settings>(raw) {
        *settings = imported;
        settings.save();
        true
    } else {
        false
    }
}

#[allow(dead_code)]
pub fn bookmark_export_line(bookmark: &Bookmark) -> String {
    format!("{} {}", bookmark.title, bookmark.url)
}


#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bookmarks_html_roundtrip_keeps_folders() {
        let mut store = Store::default();
        let folder = store.add_bookmark_folder("Работа", "");
        store.add_bookmark("https://example.com/", "Example", &folder);
        let html = bookmarks_html(&store);
        assert!(html.contains("Работа"));
        let mut imported = Store::default();
        let count = import_bookmarks_html(&mut imported, &html);
        assert_eq!(count, 2);
        assert!(imported.bookmarks.iter().any(|b| b.folder && b.title == "Работа"));
        assert!(imported.bookmarks.iter().any(|b| b.url == "https://example.com/" && b.title == "Example"));
    }

    #[test]
    fn history_json_import_skips_duplicates() {
        let mut store = Store::default();
        let raw = r#"[{"url":"https://example.com/","title":"Example","last_visit":100,"visits":2}]"#;
        assert_eq!(import_history_json(&mut store, raw), 1);
        assert_eq!(import_history_json(&mut store, raw), 0);
        assert_eq!(store.history.len(), 1);
        assert_eq!(store.history[0].visits, 2);
    }
}
