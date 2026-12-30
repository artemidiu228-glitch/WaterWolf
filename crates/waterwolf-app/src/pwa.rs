//! Site apps (PWA-style shortcuts) installed from a page manifest.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
pub struct SiteApp {
    pub id: String,
    pub name: String,
    pub url: String,
    #[serde(default)]
    pub icon_path: String,
    #[serde(default)]
    pub shortcut_path: String,
    #[serde(default)]
    pub installed: u64,
}

#[derive(Clone, Debug, Default)]
pub struct Manifest {
    pub name: String,
    pub short_name: String,
    pub start_url: String,
    pub icon_url: Option<String>,
}

fn dir() -> PathBuf {
    let dir = crate::app::profile_dir().join("pwa");
    let _ = std::fs::create_dir_all(&dir);
    dir
}

fn apps_path() -> PathBuf {
    dir().join("apps.json")
}

pub fn list() -> Vec<SiteApp> {
    std::fs::read_to_string(apps_path())
        .ok()
        .and_then(|raw| serde_json::from_str(&raw).ok())
        .unwrap_or_default()
}

fn save(apps: &[SiteApp]) {
    if let Ok(json) = serde_json::to_string_pretty(apps) {
        let tmp = apps_path().with_extension("json.tmp");
        if std::fs::write(&tmp, json).is_ok() {
            let _ = std::fs::rename(&tmp, apps_path());
        }
    }
}

fn icon_score(sizes: &str) -> u32 {
    sizes
        .split_whitespace()
        .filter_map(|item| item.split_once('x'))
        .filter_map(|(w, _)| w.parse::<u32>().ok())
        .max()
        .unwrap_or(0)
}

pub fn parse_manifest(raw: &str, page_url: &str) -> Option<Manifest> {
    let value: serde_json::Value = serde_json::from_str(raw).ok()?;
    let base = url::Url::parse(page_url).ok()?;
    let name = value
        .get("name")
        .and_then(|v| v.as_str())
        .or_else(|| value.get("short_name").and_then(|v| v.as_str()))
        .unwrap_or("")
        .trim()
        .to_owned();
    let short_name = value
        .get("short_name")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .to_owned();
    let start = value
        .get("start_url")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim();
    let start_url = if start.is_empty() {
        base.to_string()
    } else {
        base.join(start).map(|url| url.to_string()).unwrap_or_else(|_| base.to_string())
    };
    let mut best: Option<(u32, String)> = None;
    if let Some(icons) = value.get("icons").and_then(|v| v.as_array()) {
        for icon in icons {
            let Some(src) = icon.get("src").and_then(|v| v.as_str()) else { continue; };
            if src.trim().is_empty() {
                continue;
            }
            let Ok(resolved) = base.join(src.trim()) else { continue; };
            let sizes = icon.get("sizes").and_then(|v| v.as_str()).unwrap_or("");
            let score = icon_score(sizes);
            if best.as_ref().is_none_or(|(current, _)| score >= *current) {
                best = Some((score, resolved.to_string()));
            }
        }
    }
    Some(Manifest {
        name: if name.is_empty() { short_name.clone() } else { name },
        short_name,
        start_url,
        icon_url: best.map(|(_, url)| url),
    })
}

fn sanitize_id(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|ch| if ch.is_alphanumeric() { ch } else { '-' })
        .collect();
    let cleaned = cleaned.trim_matches('-').to_owned();
    let base = if cleaned.is_empty() { "app".to_owned() } else { cleaned.chars().take(32).collect() };
    format!("{base}-{}", uuid::Uuid::new_v4().simple())
}

fn shortcut_dir() -> PathBuf {
    #[cfg(target_os = "windows")]
    {
        std::env::var_os("APPDATA")
            .map(PathBuf::from)
            .map(|base| base.join("Microsoft").join("Windows").join("Start Menu").join("Programs").join("Waterwolf Apps"))
            .unwrap_or_else(|| dir().join("shortcuts"))
    }
    #[cfg(not(target_os = "windows"))]
    {
        dir().join("shortcuts")
    }
}

fn create_shortcut(app: &SiteApp) -> Option<String> {
    #[cfg(target_os = "windows")]
    {
        let exe = std::env::current_exe().ok()?;
        let shortcut_dir = shortcut_dir();
        std::fs::create_dir_all(&shortcut_dir).ok()?;
        let safe_name: String = app
            .name
            .chars()
            .map(|ch| if matches!(ch, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*') { '_' } else { ch })
            .collect();
        let shortcut = shortcut_dir.join(format!("{}.lnk", if safe_name.trim().is_empty() { "Waterwolf App" } else { safe_name.trim() }));
        let icon = if app.icon_path.is_empty() {
            format!("{},0", exe.to_string_lossy())
        } else {
            format!("{},0", app.icon_path)
        };
        let script = format!(
            "$ws = New-Object -ComObject WScript.Shell; $lnk = $ws.CreateShortcut('{}'); $lnk.TargetPath = '{}'; $lnk.Arguments = '--app={}'; $lnk.WorkingDirectory = '{}'; $lnk.IconLocation = '{}'; $lnk.Description = '{}'; $lnk.Save()",
            ps_escape(&shortcut.to_string_lossy()),
            ps_escape(&exe.to_string_lossy()),
            ps_escape(&app.url),
            ps_escape(&exe.parent().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default()),
            ps_escape(&icon),
            ps_escape(&app.name),
        );
        let ok = std::process::Command::new("powershell")
            .args(["-NoProfile", "-NonInteractive", "-Command", &script])
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .map(|status| status.success())
            .unwrap_or(false);
        if ok {
            Some(shortcut.to_string_lossy().into_owned())
        } else {
            None
        }
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = app;
        None
    }
}

fn ps_escape(text: &str) -> String {
    text.replace('\'', "''")
}

/// Install an app record after the caller fetched manifest/icon bytes.
pub fn install(name: &str, url: &str, icon_bytes: Option<&[u8]>, icon_ext: &str) -> Result<SiteApp, String> {
    let parsed = url::Url::parse(url).map_err(|_| "некорректный адрес приложения".to_owned())?;
    if parsed.scheme() != "http" && parsed.scheme() != "https" {
        return Err("приложение должно открывать http/https сайт".to_owned());
    }
    let id = sanitize_id(name);
    let mut icon_path = String::new();
    if let Some(bytes) = icon_bytes {
        if !bytes.is_empty() {
            let ext = match icon_ext.to_ascii_lowercase().as_str() {
                "svg" => "svg",
                "ico" => "ico",
                "jpg" | "jpeg" => "jpg",
                _ => "png",
            };
            let path = dir().join("icons").join(format!("{id}.{ext}"));
            if let Some(parent) = path.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            if std::fs::write(&path, bytes).is_ok() {
                icon_path = path.to_string_lossy().into_owned();
            }
        }
    }
    let mut app = SiteApp {
        id: id.clone(),
        name: if name.trim().is_empty() { parsed.host_str().unwrap_or("Waterwolf App").to_owned() } else { name.trim().to_owned() },
        url: url.to_owned(),
        icon_path,
        shortcut_path: String::new(),
        installed: crate::timeutil::now_unix(),
    };
    if let Some(shortcut) = create_shortcut(&app) {
        app.shortcut_path = shortcut;
    }
    let mut apps = list();
    apps.push(app.clone());
    save(&apps);
    Ok(app)
}

pub fn remove(id: &str) -> Result<(), String> {
    let mut apps = list();
    let Some(index) = apps.iter().position(|app| app.id == id) else {
        return Err("приложение не найдено".to_owned());
    };
    let app = apps.remove(index);
    if !app.shortcut_path.is_empty() {
        let _ = std::fs::remove_file(&app.shortcut_path);
    }
    if !app.icon_path.is_empty() {
        let _ = std::fs::remove_file(&app.icon_path);
    }
    save(&apps);
    Ok(())
}

pub fn open(app: &SiteApp) -> bool {
    crate::app::launch_new_window(&[], false, None, Some(&app.url), false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_manifest_and_resolves_urls() {
        let raw = r#"{
            "name": "Example App",
            "short_name": "Example",
            "start_url": "/app?source=pwa",
            "icons": [
                {"src": "icon-192.png", "sizes": "192x192"},
                {"src": "/icon-512.png", "sizes": "512x512"}
            ]
        }"#;
        let manifest = parse_manifest(raw, "https://example.com/page").unwrap();
        assert_eq!(manifest.name, "Example App");
        assert_eq!(manifest.start_url, "https://example.com/app?source=pwa");
        assert_eq!(manifest.icon_url.as_deref(), Some("https://example.com/icon-512.png"));
    }
}
