//! Named browser profiles stored under `%LOCALAPPDATA%\Waterwolf\profiles`.
//! The default profile keeps using the root Waterwolf directory.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ProfileMeta {
    #[serde(default)]
    pub display_name: String,
    #[serde(default = "default_color")]
    pub color: String,
    #[serde(default = "default_avatar")]
    pub avatar: String,
}

fn default_color() -> String {
    "#4da3ff".to_owned()
}

fn default_avatar() -> String {
    String::new()
}

impl Default for ProfileMeta {
    fn default() -> Self {
        Self {
            display_name: String::new(),
            color: default_color(),
            avatar: default_avatar(),
        }
    }
}

pub fn root() -> PathBuf {
    crate::app::base_profile_dir().join("profiles")
}

pub fn sanitize(name: &str) -> String {
    let cleaned: String = name
        .trim()
        .chars()
        .filter(|ch| !matches!(ch, '\\' | '/' | ':' | '*' | '?' | '"' | '<' | '>' | '|') && !ch.is_control())
        .take(48)
        .collect();
    let cleaned = cleaned.trim().trim_matches('.').to_owned();
    if cleaned.is_empty() {
        "profile".to_owned()
    } else {
        cleaned
    }
}

pub fn dir_for(name: &str) -> PathBuf {
    let name = name.trim();
    if name.is_empty() || name.eq_ignore_ascii_case("default") || name.eq_ignore_ascii_case("основной") {
        crate::app::base_profile_dir()
    } else {
        root().join(sanitize(name))
    }
}

pub fn list() -> Vec<String> {
    let mut names = vec!["default".to_owned()];
    let Ok(entries) = std::fs::read_dir(root()) else {
        return names;
    };
    for entry in entries.flatten() {
        if entry.file_type().map(|kind| kind.is_dir()).unwrap_or(false) {
            if let Some(name) = entry.file_name().to_str() {
                if !name.is_empty() && !name.starts_with('.') {
                    names.push(name.to_owned());
                }
            }
        }
    }
    names.sort_by(|a, b| {
        let a_default = a == "default";
        let b_default = b == "default";
        b_default.cmp(&a_default).then_with(|| a.to_lowercase().cmp(&b.to_lowercase()))
    });
    names
}

pub fn create(name: &str) -> Result<String, String> {
    let cleaned = sanitize(name);
    if cleaned.eq_ignore_ascii_case("default") || cleaned.eq_ignore_ascii_case("основной") {
        return Err("Это имя занято основным профилем".to_owned());
    }
    let dir = root().join(&cleaned);
    std::fs::create_dir_all(&dir).map_err(|err| format!("Не удалось создать профиль: {err}"))?;
    Ok(cleaned)
}

pub fn delete(name: &str) -> Result<(), String> {
    if name.eq_ignore_ascii_case("default") || name.eq_ignore_ascii_case("основной") || name.is_empty() {
        return Err("Основной профиль удалить нельзя".to_owned());
    }
    let dir = root().join(sanitize(name));
    if !dir.is_dir() {
        return Err("Профиль не найден".to_owned());
    }
    std::fs::remove_dir_all(&dir).map_err(|err| format!("Не удалось удалить профиль: {err}"))
}

pub fn exists(name: &str) -> bool {
    let name = name.trim();
    name.is_empty() || name.eq_ignore_ascii_case("default") || root().join(sanitize(name)).is_dir()
}

fn meta_path(name: &str) -> PathBuf {
    dir_for(name).join("profile.json")
}

pub fn meta(name: &str) -> ProfileMeta {
    std::fs::read_to_string(meta_path(name))
        .ok()
        .and_then(|raw| serde_json::from_str(&raw).ok())
        .unwrap_or_default()
}

pub fn save_meta(name: &str, meta: &ProfileMeta) -> Result<(), String> {
    let dir = dir_for(name);
    std::fs::create_dir_all(&dir).map_err(|err| format!("не удалось сохранить профиль: {err}"))?;
    let body = serde_json::to_string_pretty(meta).map_err(|err| err.to_string())?;
    std::fs::write(dir.join("profile.json"), body).map_err(|err| format!("не удалось сохранить профиль: {err}"))
}

pub fn export_profile(name: &str, dest: &std::path::Path) -> Result<usize, String> {
    crate::transfer::backup_profile_from(&dir_for(name), dest)
}

pub fn import_profile(source: &std::path::Path, name: &str) -> Result<(String, usize), String> {
    let cleaned = create(name)?;
    let count = crate::transfer::restore_profile_to(source, &dir_for(&cleaned))?;
    Ok((cleaned, count))
}

pub fn display_name(name: &str) -> String {
    let meta = meta(name);
    if meta.display_name.trim().is_empty() {
        if name.eq_ignore_ascii_case("default") || name.is_empty() {
            "Основной".to_owned()
        } else {
            name.to_owned()
        }
    } else {
        meta.display_name.trim().to_owned()
    }
}

/// Remove stale guest profile folders left behind by crashed guest windows.
pub fn cleanup_guest_dirs() {
    let temp = std::env::temp_dir();
    let Ok(entries) = std::fs::read_dir(&temp) else { return; };
    let now = std::time::SystemTime::now();
    for entry in entries.flatten() {
        let path = entry.path();
        let Some(name) = path.file_name().and_then(|name| name.to_str()) else { continue; };
        if !name.starts_with("Waterwolf-Guest-") {
            continue;
        }
        let age = entry
            .metadata()
            .ok()
            .and_then(|meta| meta.modified().ok())
            .and_then(|modified| now.duration_since(modified).ok())
            .map(|duration| duration.as_secs())
            .unwrap_or(0);
        if age > 3600 {
            let _ = std::fs::remove_dir_all(&path);
        }
    }
}


#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitizes_profile_names() {
        assert_eq!(sanitize("  work/profile:1  "), "workprofile1");
        assert_eq!(sanitize("..."), "profile");
        assert_eq!(sanitize(""), "profile");
        assert_eq!(sanitize("Учёба"), "Учёба");
    }
}
