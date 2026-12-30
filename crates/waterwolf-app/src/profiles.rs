//! Named browser profiles stored under `%LOCALAPPDATA%\Waterwolf\profiles`.
//! The default profile keeps using the root Waterwolf directory.

use std::path::PathBuf;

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
