//! One-way import of cookies and localStorage from a Firefox profile into the
//! WebView2 (Chromium) profile.
//!
//! History, bookmarks, settings and favicons live in Waterwolf's own JSON
//! profile and are handled by `tools/import-firefox.py`. Site state (cookies and
//! localStorage) must live inside WebView2, so it is imported here: cookies
//! through `ICoreWebView2CookieManager` and localStorage through the DevTools
//! `DOMStorage` domain.

use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use rusqlite::Connection;
use webview2_com::Microsoft::Web::WebView2::Win32::{
    ICoreWebView2CookieManager, COREWEBVIEW2_COOKIE_SAME_SITE_KIND,
    COREWEBVIEW2_COOKIE_SAME_SITE_KIND_LAX, COREWEBVIEW2_COOKIE_SAME_SITE_KIND_NONE,
    COREWEBVIEW2_COOKIE_SAME_SITE_KIND_STRICT,
};
use windows::core::PCWSTR;

#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
pub struct ImportMarker {
    pub source: String,
    pub imported_at: u64,
    pub cookies_total: usize,
    pub cookies_imported: usize,
    pub cookies_partitioned: usize,
    pub cookies_expired: usize,
    pub cookies_fingerprint: usize,
    pub cookies_failed: usize,
    pub localstorage_origins: usize,
    pub localstorage_keys: usize,
    pub localstorage_skipped: usize,
}

#[derive(Clone, Debug, Default)]
pub struct CookieStats {
    pub total: usize,
    pub imported: usize,
    pub skipped_partitioned: usize,
    pub skipped_expired: usize,
    pub skipped_fingerprint: usize,
    pub skipped_invalid: usize,
    pub failed: usize,
}

#[derive(Clone, Debug)]
pub struct LsEntry {
    pub origin: String,
    pub key: String,
    pub value: String,
}

#[derive(Clone, Debug, Default)]
pub struct LsStats {
    pub origins: usize,
    pub keys: usize,
    pub skipped_dirs: usize,
    pub skipped_rows: usize,
}

pub fn marker_path() -> PathBuf {
    crate::app::profile_dir()
        .join("WebView2")
        .join("waterwolf-firefox-import.json")
}

pub fn marker_exists() -> bool {
    marker_path().is_file()
}

pub fn write_marker(marker: &ImportMarker) {
    let path = marker_path();
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if let Ok(json) = serde_json::to_string_pretty(marker) {
        let tmp = path.with_extension("json.tmp");
        if std::fs::write(&tmp, json).is_ok() {
            let _ = std::fs::rename(&tmp, &path);
        }
    }
}

fn now_unix() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn profile_score(dir: &Path) -> Option<u64> {
    let mut newest = None;
    for name in ["cookies.sqlite", "places.sqlite"] {
        if let Ok(meta) = std::fs::metadata(dir.join(name)) {
            let modified = meta
                .modified()
                .ok()
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                .map(|d| d.as_secs())
                .unwrap_or(0);
            newest = Some(newest.map_or(modified, |cur: u64| cur.max(modified)));
        }
    }
    newest
}

fn valid_profile(dir: &Path) -> bool {
    dir.join("cookies.sqlite").is_file()
        || dir.join("places.sqlite").is_file()
        || dir.join("storage").is_dir()
}

fn profiles_ini_defaults(firefox_dir: &Path) -> Vec<PathBuf> {
    let Ok(text) = std::fs::read_to_string(firefox_dir.join("profiles.ini")) else {
        return Vec::new();
    };
    let mut result = Vec::new();
    let mut section = String::new();
    let mut path_value = String::new();
    let mut is_relative = true;
    let mut is_default = false;
    let flush = |section: &str,
                     path_value: &str,
                     is_relative: bool,
                     is_default: bool,
                     result: &mut Vec<PathBuf>| {
        if path_value.is_empty() {
            return;
        }
        let candidate = if is_relative || !Path::new(path_value).is_absolute() {
            firefox_dir.join(path_value)
        } else {
            PathBuf::from(path_value)
        };
        if (is_default || section.starts_with("Install")) && valid_profile(&candidate) {
            result.push(candidate);
        }
    };
    for raw in text.lines() {
        let line = raw.trim();
        if line.starts_with('[') && line.ends_with(']') {
            flush(
                &section,
                &path_value,
                is_relative,
                is_default,
                &mut result,
            );
            section = line[1..line.len() - 1].to_owned();
            path_value.clear();
            is_relative = true;
            is_default = false;
        } else if let Some((key, value)) = line.split_once('=') {
            match key.trim() {
                "Path" => path_value = value.trim().to_owned(),
                "IsRelative" => is_relative = value.trim() != "0",
                "Default" => {
                    if section.starts_with("Install") {
                        if !value.trim().is_empty() {
                            path_value = value.trim().to_owned();
                            is_relative = true;
                        }
                    } else {
                        is_default = value.trim() == "1";
                    }
                },
                _ => {},
            }
        }
    }
    flush(
        &section,
        &path_value,
        is_relative,
        is_default,
        &mut result,
    );
    result
}

fn newest_profile_in(root: &Path) -> Option<PathBuf> {
    let entries = std::fs::read_dir(root).ok()?;
    let mut best: Option<(u64, PathBuf)> = None;
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        let Some(score) = profile_score(&path) else {
            continue;
        };
        if !valid_profile(&path) {
            continue;
        }
        if best.as_ref().is_none_or(|(top, _)| score > *top) {
            best = Some((score, path));
        }
    }
    best.map(|(_, path)| path)
}

/// Locate the Firefox profile to import from: explicit override first, then the
/// live profile from `%APPDATA%\Mozilla\Firefox` (newest default-release), then
/// a copy kept in the repository's `Firefox\Profiles` folder.
pub fn find_firefox_profile() -> Option<PathBuf> {
    if let Some(dir) = std::env::var_os("WATERWOLF_FIREFOX_PROFILE") {
        let dir = PathBuf::from(dir);
        if valid_profile(&dir) {
            return Some(dir);
        }
    }
    let appdata = std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var_os("USERPROFILE").map(|home| PathBuf::from(home).join("AppData/Roaming"))
        });
    if let Some(appdata) = appdata {
        let firefox_dir = appdata.join("Mozilla").join("Firefox");
        for candidate in profiles_ini_defaults(&firefox_dir) {
            if valid_profile(&candidate) {
                return Some(candidate);
            }
        }
        let profiles_root = firefox_dir.join("Profiles");
        if let Ok(entries) = std::fs::read_dir(&profiles_root) {
            let mut releases: Vec<(u64, PathBuf)> = Vec::new();
            let mut others: Vec<(u64, PathBuf)> = Vec::new();
            for entry in entries.flatten() {
                let path = entry.path();
                if !path.is_dir() || !valid_profile(&path) {
                    continue;
                }
                let score = profile_score(&path).unwrap_or(0);
                let name = path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or_default()
                    .to_owned();
                if name.ends_with(".default-release") {
                    releases.push((score, path));
                } else {
                    others.push((score, path));
                }
            }
            releases.sort_by(|a, b| b.0.cmp(&a.0));
            others.sort_by(|a, b| b.0.cmp(&a.0));
            if let Some((_, path)) = releases.into_iter().next().or_else(|| others.into_iter().next())
            {
                return Some(path);
            }
        }
    }
    let mut roots: Vec<PathBuf> = Vec::new();
    if let Ok(cwd) = std::env::current_dir() {
        roots.push(cwd.join("Firefox").join("Profiles"));
    }
    if let Ok(exe) = std::env::current_exe() {
        let mut dir = exe.parent().map(Path::to_path_buf);
        for _ in 0..4 {
            let Some(current) = dir else { break };
            roots.push(current.join("Firefox").join("Profiles"));
            dir = current.parent().map(Path::to_path_buf);
        }
    }
    for root in roots {
        if let Some(found) = newest_profile_in(&root) {
            return Some(found);
        }
    }
    None
}

fn copy_with_sidecars(source: &Path, dest: &Path) -> bool {
    if std::fs::copy(source, dest).is_err() {
        return false;
    }
    for suffix in ["-wal", "-shm"] {
        let mut name = source.as_os_str().to_os_string();
        name.push(suffix);
        let sidecar = PathBuf::from(name);
        if sidecar.is_file() {
            let mut dest_name = dest.as_os_str().to_os_string();
            dest_name.push(suffix);
            let _ = std::fs::copy(&sidecar, PathBuf::from(dest_name));
        }
    }
    true
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

fn fingerprint_bound_cookie(name: &str) -> bool {
    name.eq_ignore_ascii_case("_waftokenid")
        || name.eq_ignore_ascii_case("cf_clearance")
        || name.eq_ignore_ascii_case("__cf_bm")
        || name.eq_ignore_ascii_case("datadome")
}

fn same_site_kind(value: i64) -> COREWEBVIEW2_COOKIE_SAME_SITE_KIND {
    match value {
        0 => COREWEBVIEW2_COOKIE_SAME_SITE_KIND_NONE,
        2 => COREWEBVIEW2_COOKIE_SAME_SITE_KIND_STRICT,
        _ => COREWEBVIEW2_COOKIE_SAME_SITE_KIND_LAX,
    }
}

pub fn import_cookies(manager: &ICoreWebView2CookieManager, profile: &Path) -> CookieStats {
    let mut stats = CookieStats::default();
    let source = profile.join("cookies.sqlite");
    if !source.is_file() {
        return stats;
    }
    let temp_dir = std::env::temp_dir().join(format!("waterwolf-cookies-{}", std::process::id()));
    let _ = std::fs::create_dir_all(&temp_dir);
    let copy = temp_dir.join("cookies.sqlite");
    let _ = std::fs::remove_file(&copy);
    if !copy_with_sidecars(&source, &copy) {
        let _ = std::fs::remove_dir_all(&temp_dir);
        return stats;
    }
    let now = now_unix() as i64;
    let result = (|| -> rusqlite::Result<()> {
        let connection = Connection::open(&copy)?;
        let mut statement = connection.prepare(
            "SELECT name, value, host, path, expiry, isSecure, isHttpOnly, sameSite, originAttributes FROM moz_cookies",
        )?;
        let rows = statement.query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
                row.get::<_, i64>(4)?,
                row.get::<_, i64>(5)?,
                row.get::<_, i64>(6)?,
                row.get::<_, i64>(7)?,
                row.get::<_, String>(8)?,
            ))
        })?;
        for row in rows.flatten() {
            let (name, value, host, path, expiry, secure, http_only, same_site, origin_attrs) = row;
            stats.total += 1;
            if !origin_attrs.is_empty() {
                stats.skipped_partitioned += 1;
                continue;
            }
            if expiry > 0 && expiry <= now {
                stats.skipped_expired += 1;
                continue;
            }
            if fingerprint_bound_cookie(&name) {
                stats.skipped_fingerprint += 1;
                continue;
            }
            if name.is_empty()
                || host.is_empty()
                || !path.starts_with('/')
                || name.len() > 256
                || value.len() > 4096
            {
                stats.skipped_invalid += 1;
                continue;
            }
            let path = if path.is_empty() { "/".to_owned() } else { path };
            let name_w = wide(&name);
            let value_w = wide(&value);
            let domain_w = wide(&host);
            let path_w = wide(&path);
            unsafe {
                let Ok(cookie) = manager.CreateCookie(
                    PCWSTR(name_w.as_ptr()),
                    PCWSTR(value_w.as_ptr()),
                    PCWSTR(domain_w.as_ptr()),
                    PCWSTR(path_w.as_ptr()),
                ) else {
                    stats.failed += 1;
                    continue;
                };
                let _ = cookie.SetIsSecure(secure != 0);
                let _ = cookie.SetIsHttpOnly(http_only != 0);
                let _ = cookie.SetSameSite(same_site_kind(same_site));
                let _ = cookie.SetExpires(if expiry > 0 { expiry as f64 } else { -1.0 });
                match manager.AddOrUpdateCookie(&cookie) {
                    Ok(()) => stats.imported += 1,
                    Err(_) => stats.failed += 1,
                }
            }
        }
        Ok(())
    })();
    if let Err(error) = result {
        eprintln!("[import] cookies.sqlite read failed: {error}");
    }
    let _ = std::fs::remove_dir_all(&temp_dir);
    stats
}

fn snappy_decompress(data: &[u8]) -> Option<Vec<u8>> {
    let mut i = 0usize;
    let mut size = 0usize;
    let mut shift = 0u32;
    loop {
        let byte = *data.get(i)?;
        i += 1;
        size |= ((byte & 0x7f) as usize) << shift;
        if byte & 0x80 == 0 {
            break;
        }
        shift += 7;
        if shift > 35 {
            return None;
        }
    }
    let mut out: Vec<u8> = Vec::with_capacity(size.min(16 * 1024 * 1024));
    while i < data.len() {
        let tag = data[i];
        i += 1;
        match tag & 3 {
            0 => {
                let mut length = (tag >> 2) as usize;
                if length < 60 {
                    length += 1;
                } else {
                    let extra = length - 59;
                    let bytes = data.get(i..i + extra)?;
                    length = bytes
                        .iter()
                        .enumerate()
                        .fold(0usize, |acc, (idx, b)| acc | ((*b as usize) << (8 * idx)))
                        + 1;
                    i += extra;
                }
                let literal = data.get(i..i + length)?;
                out.extend_from_slice(literal);
                i += length;
            },
            1 => {
                let length = 4 + ((tag >> 2) & 7) as usize;
                let low = *data.get(i)? as usize;
                i += 1;
                let offset = (((tag >> 5) as usize) << 8) | low;
                copy_snappy(&mut out, offset, length)?;
            },
            2 => {
                let length = 1 + (tag >> 2) as usize;
                let bytes = data.get(i..i + 2)?;
                i += 2;
                let offset = u16::from_le_bytes([bytes[0], bytes[1]]) as usize;
                copy_snappy(&mut out, offset, length)?;
            },
            _ => {
                let length = 1 + (tag >> 2) as usize;
                let bytes = data.get(i..i + 4)?;
                i += 4;
                let offset = u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]) as usize;
                copy_snappy(&mut out, offset, length)?;
            },
        }
    }
    if out.len() != size {
        return None;
    }
    Some(out)
}

fn copy_snappy(out: &mut Vec<u8>, offset: usize, length: usize) -> Option<()> {
    if offset == 0 || offset > out.len() {
        return None;
    }
    for _ in 0..length {
        let byte = *out.get(out.len() - offset)?;
        out.push(byte);
    }
    Some(())
}

fn origin_from_dir_name(name: &str) -> Option<String> {
    let (scheme, rest) = name.split_once("+++")?;
    if scheme != "http" && scheme != "https" {
        return None;
    }
    let mut origin = format!("{scheme}://");
    for (index, part) in rest.split('+').enumerate() {
        if index > 0 {
            origin.push(':');
        }
        origin.push_str(part);
    }
    Some(origin)
}

/// Read all unpartitioned http(s) localStorage entries from a Firefox profile.
pub fn read_local_storage(profile: &Path) -> (Vec<LsEntry>, LsStats) {
    let mut entries = Vec::new();
    let mut stats = LsStats::default();
    let base = profile.join("storage").join("default");
    let Ok(dirs) = std::fs::read_dir(&base) else {
        return (entries, stats);
    };
    let temp_dir = std::env::temp_dir().join(format!("waterwolf-ls-{}", std::process::id()));
    let _ = std::fs::create_dir_all(&temp_dir);
    let mut dir_paths: Vec<PathBuf> = dirs.flatten().map(|entry| entry.path()).collect();
    dir_paths.sort();
    let mut temp_index = 0usize;
    for dir in dir_paths {
        if !dir.is_dir() {
            continue;
        }
        let name = dir
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or_default()
            .to_owned();
        if name.contains('^') {
            stats.skipped_dirs += 1;
            continue;
        }
        let db = dir.join("ls").join("data.sqlite");
        if !db.is_file() {
            continue;
        }
        temp_index += 1;
        let copy = temp_dir.join(format!("ls-{temp_index}.sqlite"));
        if !copy_with_sidecars(&db, &copy) {
            stats.skipped_dirs += 1;
            continue;
        }
        let result = (|| -> rusqlite::Result<()> {
            let connection = Connection::open(&copy)?;
            let origin: Option<String> = connection
                .query_row("SELECT origin FROM database LIMIT 1", [], |row| row.get(0))
                .ok();
            let Some(origin) = origin.or_else(|| origin_from_dir_name(&name)) else {
                return Ok(());
            };
            let Ok(parsed) = url::Url::parse(&origin) else {
                stats.skipped_dirs += 1;
                return Ok(());
            };
            if parsed.scheme() != "http" && parsed.scheme() != "https" {
                stats.skipped_dirs += 1;
                return Ok(());
            }
            let origin = parsed.origin().ascii_serialization();
            if origin == "null" {
                stats.skipped_dirs += 1;
                return Ok(());
            }
            let mut statement = connection
                .prepare("SELECT key, conversion_type, compression_type, value FROM data")?;
            let rows = statement.query_map([], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, i64>(1)?,
                    row.get::<_, i64>(2)?,
                    row.get::<_, Vec<u8>>(3)?,
                ))
            })?;
            let mut added_here = false;
            let mut bytes_here = 0usize;
            for row in rows.flatten() {
                let (key, conversion, compression, raw) = row;
                if conversion != 1 {
                    stats.skipped_rows += 1;
                    continue;
                }
                let bytes = match compression {
                    0 => raw,
                    1 => match snappy_decompress(&raw) {
                        Some(bytes) => bytes,
                        None => {
                            stats.skipped_rows += 1;
                            continue;
                        },
                    },
                    _ => {
                        stats.skipped_rows += 1;
                        continue;
                    },
                };
                let value_len = bytes.len();
                let Ok(value) = String::from_utf8(bytes) else {
                    stats.skipped_rows += 1;
                    continue;
                };
                if bytes_here + key.len() + value_len > 5_000_000 {
                    stats.skipped_rows += 1;
                    continue;
                }
                bytes_here += key.len() + value_len;
                entries.push(LsEntry {
                    origin: origin.clone(),
                    key,
                    value,
                });
                added_here = true;
            }
            if added_here {
                stats.origins += 1;
            }
            Ok(())
        })();
        if let Err(error) = result {
            eprintln!("[import] localStorage db read failed: {error}");
        }
        let _ = std::fs::remove_file(&copy);
        for suffix in ["-wal", "-shm"] {
            let _ = std::fs::remove_file(format!("{}{suffix}", copy.display()));
        }
    }
    let _ = std::fs::remove_dir_all(&temp_dir);
    stats.keys = entries.len();
    (entries, stats)
}
