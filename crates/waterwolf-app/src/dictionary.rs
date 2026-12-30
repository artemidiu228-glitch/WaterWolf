//! Custom spelling dictionary integration for the WebView2 profile.
//!
//! Chromium's Hunspell integration reads user-added words from
//! `Custom Dictionary.txt` in the active profile directory. WebView2 does not
//! expose an API for it, so we write the words there and keep the profile's
//! `spellcheck.dictionaries` list in sync with the languages selected in
//! Waterwolf. The file is plain UTF-8, one word per line.

use std::path::PathBuf;

pub fn words(input: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for raw in input.split(|ch: char| ch == ',' || ch == ';' || ch == '\n' || ch == '\r' || ch == '\t') {
        let word = raw.trim().trim_matches('"');
        if word.is_empty() {
            continue;
        }
        if word.chars().count() > 64 {
            continue;
        }
        if !word.chars().all(|ch| ch.is_alphabetic() || ch == '-' || ch == '\'' || ch == '’') {
            continue;
        }
        let lower = word.to_lowercase();
        if !out.iter().any(|existing| existing.eq_ignore_ascii_case(&lower)) {
            out.push(word.to_owned());
        }
    }
    out
}

fn profile_dir() -> PathBuf {
    #[cfg(target_os = "windows")]
    {
        crate::app::profile_dir().join("WebView2").join("EBWebView").join("Default")
    }
    #[cfg(not(target_os = "windows"))]
    {
        crate::app::profile_dir().join("WebKit").join("Default")
    }
}

pub fn custom_dictionary_path() -> PathBuf {
    profile_dir().join("Custom Dictionary.txt")
}

/// Write the custom words into Chromium's profile dictionary file.
pub fn sync_custom_dictionary(custom: &str) -> Result<usize, String> {
    let list = words(custom);
    let dir = profile_dir();
    let _ = std::fs::create_dir_all(&dir);
    let path = custom_dictionary_path();
    let body = if list.is_empty() {
        String::new()
    } else {
        format!("{}\n", list.join("\n"))
    };
    let tmp = path.with_extension("txt.tmp");
    std::fs::write(&tmp, &body).map_err(|err| format!("не удалось записать словарь: {err}"))?;
    std::fs::rename(&tmp, &path).map_err(|err| format!("не удалось заменить словарь: {err}"))?;
    Ok(list.len())
}

/// Ensure the Chromium preferences enable spellcheck with the requested
/// dictionaries. Called on startup and when spellcheck settings change.
pub fn sync_languages(languages: &str) {
    let langs: Vec<String> = languages
        .split(|ch: char| ch == ',' || ch == ';' || ch.is_whitespace())
        .map(str::trim)
        .filter(|item| !item.is_empty())
        .filter_map(|item| {
            let lower = item.to_ascii_lowercase();
            match lower.as_str() {
                "ru-ru" | "ru" => Some("ru".to_owned()),
                "en-us" | "en-gb" | "en" => Some("en-US".to_owned()),
                _ => None,
            }
        })
        .collect();
    let dir = profile_dir();
    let _ = std::fs::create_dir_all(&dir);
    let path = dir.join("Preferences");
    let Ok(raw) = std::fs::read_to_string(&path) else {
        return;
    };
    let Ok(mut value) = serde_json::from_str::<serde_json::Value>(&raw) else {
        return;
    };
    let Some(object) = value.as_object_mut() else {
        return;
    };
    let entry = object
        .entry("spellcheck".to_owned())
        .or_insert_with(|| serde_json::json!({}));
    if let Some(spellcheck) = entry.as_object_mut() {
        if !langs.is_empty() {
            spellcheck.insert(
                "dictionaries".to_owned(),
                serde_json::Value::Array(langs.into_iter().map(serde_json::Value::String).collect()),
            );
        }
        spellcheck.insert("enable_spellcheck".to_owned(), serde_json::Value::Bool(true));
    }
    if let Ok(json) = serde_json::to_string(&value) {
        let tmp = path.with_extension("tmp");
        if std::fs::write(&tmp, json).is_ok() {
            let _ = std::fs::rename(&tmp, &path);
        }
    }
}

/// Apply both custom words and languages, returning the number of words.
pub fn apply(custom: &str, languages: &str) -> Result<usize, String> {
    sync_languages(languages);
    sync_custom_dictionary(custom)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_and_filters_words() {
        let list = words("Waterwolf, слово\nпривет, Waterwolf, bad word, 123, a-b");
        assert_eq!(list, vec!["Waterwolf", "слово", "привет", "a-b"]);
    }
}
