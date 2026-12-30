//! Chromium extension management: unpacked folders, CRX installation,
//! per-extension enable/disable, removal and update checks.

use std::collections::HashSet;
use std::io::Read;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
pub struct ExtensionInfo {
    pub folder: String,
    pub name: String,
    #[serde(default)]
    pub version: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub permissions: Vec<String>,
    #[serde(default)]
    pub options_page: String,
    #[serde(default)]
    pub update_url: String,
    #[serde(default)]
    pub source: String,
    #[serde(default)]
    pub installed: u64,
    #[serde(default)]
    pub enabled: bool,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct StateFile {
    #[serde(default)]
    disabled: Vec<String>,
    #[serde(default)]
    meta: Vec<ExtensionMeta>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct ExtensionMeta {
    folder: String,
    source: String,
    installed: u64,
}

pub fn dir() -> PathBuf {
    crate::app::profile_dir().join("extensions")
}

fn state_path() -> PathBuf {
    dir().join("state.json")
}

fn load_state() -> StateFile {
    std::fs::read_to_string(state_path())
        .ok()
        .and_then(|raw| serde_json::from_str(&raw).ok())
        .unwrap_or_default()
}

fn save_state(state: &StateFile) {
    let _ = std::fs::create_dir_all(dir());
    if let Ok(json) = serde_json::to_string_pretty(state) {
        let tmp = state_path().with_extension("json.tmp");
        if std::fs::write(&tmp, json).is_ok() {
            let _ = std::fs::rename(&tmp, state_path());
        }
    }
}

pub fn set_enabled(folder: &str, enabled: bool) {
    let mut state = load_state();
    state.disabled.retain(|item| item != folder);
    if !enabled {
        state.disabled.push(folder.to_owned());
    }
    save_state(&state);
}

pub fn is_disabled(folder: &str) -> bool {
    load_state().disabled.iter().any(|item| item == folder)
}

pub fn set_meta(folder: &str, source: &str) {
    let mut state = load_state();
    if let Some(meta) = state.meta.iter_mut().find(|item| item.folder == folder) {
        meta.source = source.to_owned();
        meta.installed = crate::timeutil::now_unix();
    } else {
        state.meta.push(ExtensionMeta {
            folder: folder.to_owned(),
            source: source.to_owned(),
            installed: crate::timeutil::now_unix(),
        });
    }
    save_state(&state);
}

fn manifest_path(folder: &Path) -> PathBuf {
    folder.join("manifest.json")
}

fn read_manifest(folder: &Path) -> Option<serde_json::Value> {
    let raw = std::fs::read_to_string(manifest_path(folder)).ok()?;
    serde_json::from_str(&raw).ok()
}

fn strings(value: Option<&serde_json::Value>) -> Vec<String> {
    match value {
        Some(serde_json::Value::Array(items)) => items
            .iter()
            .filter_map(|item| item.as_str().map(str::to_owned))
            .collect(),
        Some(serde_json::Value::String(text)) => vec![text.clone()],
        _ => Vec::new(),
    }
}

fn parse_info(folder: &Path, state: &StateFile) -> Option<ExtensionInfo> {
    let manifest = read_manifest(folder)?;
    let folder_name = folder.file_name()?.to_string_lossy().into_owned();
    let mut name = manifest
        .get("name")
        .and_then(|v| v.as_str())
        .unwrap_or(&folder_name)
        .to_owned();
    if let Some(localized) = name.strip_prefix("__MSG_") {
        let key = localized.trim_end_matches("__");
        if let Some(messages) = read_messages(folder) {
            if let Some(found) = messages.get(key) {
                name = found.clone();
            }
        }
    }
    let description = manifest
        .get("description")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_owned();
    let mut permissions = strings(manifest.get("permissions"));
    permissions.extend(strings(manifest.get("host_permissions")));
    let options_page = manifest
        .get("options_page")
        .and_then(|v| v.as_str())
        .or_else(|| {
            manifest
                .get("options_ui")
                .and_then(|ui| ui.get("page"))
                .and_then(|v| v.as_str())
        })
        .unwrap_or("")
        .to_owned();
    let update_url = manifest
        .get("update_url")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_owned();
    let meta = state.meta.iter().find(|item| item.folder == folder_name);
    Some(ExtensionInfo {
        enabled: !state.disabled.iter().any(|item| item == &folder_name),
        folder: folder_name,
        name,
        version: manifest
            .get("version")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_owned(),
        description,
        permissions,
        options_page,
        update_url,
        source: meta.map(|m| m.source.clone()).unwrap_or_default(),
        installed: meta.map(|m| m.installed).unwrap_or(0),
    })
}

fn read_messages(folder: &Path) -> Option<std::collections::HashMap<String, String>> {
    let raw = std::fs::read_to_string(folder.join("_locales").join("ru").join("messages.json"))
        .or_else(|_| std::fs::read_to_string(folder.join("_locales").join("en").join("messages.json")))
        .ok()?;
    let value: serde_json::Value = serde_json::from_str(&raw).ok()?;
    let mut out = std::collections::HashMap::new();
    for (key, entry) in value.as_object()? {
        if let Some(message) = entry.get("message").and_then(|v| v.as_str()) {
            out.insert(key.clone(), message.to_owned());
        }
    }
    Some(out)
}

pub fn list() -> Vec<ExtensionInfo> {
    let state = load_state();
    let mut out = Vec::new();
    let Ok(entries) = std::fs::read_dir(dir()) else {
        return out;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_dir() || !manifest_path(&path).is_file() {
            continue;
        }
        if let Some(info) = parse_info(&path, &state) {
            out.push(info);
        }
    }
    out.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    out
}

pub fn info(folder: &str) -> Option<ExtensionInfo> {
    let state = load_state();
    parse_info(&dir().join(folder), &state)
}

pub fn remove(folder: &str) -> Result<(), String> {
    if folder.contains('/') || folder.contains('\\') || folder.contains("..") || folder.is_empty() {
        return Err("некорректная папка расширения".to_owned());
    }
    let path = dir().join(folder);
    if path.is_dir() {
        std::fs::remove_dir_all(&path).map_err(|err| format!("не удалось удалить расширение: {err}"))?;
    }
    let mut state = load_state();
    state.disabled.retain(|item| item != folder);
    state.meta.retain(|item| item.folder != folder);
    save_state(&state);
    Ok(())
}

/// Parse a CRX2/CRX3 file and return the embedded ZIP bytes.
pub fn crx_zip(data: &[u8]) -> Result<&[u8], String> {
    if data.len() < 16 || &data[..4] != b"Cr24" {
        return Err("файл не является CRX".to_owned());
    }
    let version = u32::from_le_bytes([data[4], data[5], data[6], data[7]]);
    let zip_offset = match version {
        3 => {
            let header = u32::from_le_bytes([data[8], data[9], data[10], data[11]]) as usize;
            12usize
                .checked_add(header)
                .ok_or_else(|| "повреждён заголовок CRX".to_owned())?
        },
        2 => {
            if data.len() < 16 {
                return Err("повреждён заголовок CRX2".to_owned());
            }
            let key_len = u32::from_le_bytes([data[8], data[9], data[10], data[11]]) as usize;
            let sig_len = u32::from_le_bytes([data[12], data[13], data[14], data[15]]) as usize;
            16usize
                .checked_add(key_len)
                .and_then(|v| v.checked_add(sig_len))
                .ok_or_else(|| "повреждён заголовок CRX2".to_owned())?
        },
        _ => return Err(format!("неподдерживаемая версия CRX: {version}")),
    };
    if zip_offset >= data.len() {
        return Err("CRX не содержит ZIP-архив".to_owned());
    }
    let zip = &data[zip_offset..];
    if zip.len() < 4 || &zip[..4] != b"PK\x03\x04" {
        // Some CRX files have trailing padding before the local header.
        if let Some(pos) = zip.windows(4).position(|window| window == b"PK\x03\x04") {
            return Ok(&zip[pos..]);
        }
        return Err("в CRX не найден ZIP".to_owned());
    }
    Ok(zip)
}

fn u16_at(data: &[u8], offset: usize) -> Option<u16> {
    Some(u16::from_le_bytes([*data.get(offset)?, *data.get(offset + 1)?]))
}

fn u32_at(data: &[u8], offset: usize) -> Option<u32> {
    Some(u32::from_le_bytes([
        *data.get(offset)?,
        *data.get(offset + 1)?,
        *data.get(offset + 2)?,
        *data.get(offset + 3)?,
    ]))
}

/// Extract a ZIP archive (stored or deflate entries) into `dest`.
pub fn extract_zip(zip: &[u8], dest: &Path) -> Result<usize, String> {
    let eocd = (0..zip.len().saturating_sub(22).min(65_536))
        .rev()
        .map(|pos| zip.len() - 22 - pos)
        .find(|&pos| u32_at(zip, pos) == Some(0x0605_4b50))
        .ok_or_else(|| "ZIP: не найден конец центрального каталога".to_owned())?;
    let entries = u16_at(zip, eocd + 10).unwrap_or(0) as usize;
    let mut cursor = u32_at(zip, eocd + 16).unwrap_or(0) as usize;
    std::fs::create_dir_all(dest).map_err(|err| format!("не удалось создать папку: {err}"))?;
    let mut written = 0usize;
    for _ in 0..entries {
        if u32_at(zip, cursor) != Some(0x0201_4b50) {
            break;
        }
        let method = u16_at(zip, cursor + 10).unwrap_or(0);
        let compressed = u32_at(zip, cursor + 20).unwrap_or(0) as usize;
        let uncompressed = u32_at(zip, cursor + 24).unwrap_or(0) as usize;
        let name_len = u16_at(zip, cursor + 28).unwrap_or(0) as usize;
        let extra_len = u16_at(zip, cursor + 30).unwrap_or(0) as usize;
        let comment_len = u16_at(zip, cursor + 32).unwrap_or(0) as usize;
        let local_offset = u32_at(zip, cursor + 42).unwrap_or(0) as usize;
        let name_bytes = zip
            .get(cursor + 46..cursor + 46 + name_len)
            .ok_or_else(|| "ZIP: повреждено имя файла".to_owned())?;
        let name = String::from_utf8_lossy(name_bytes).replace('\\', "/");
        cursor += 46 + name_len + extra_len + comment_len;
        if name.is_empty() || name.ends_with('/') || name.contains("..") || name.starts_with('/') {
            continue;
        }
        if uncompressed > 64 * 1024 * 1024 {
            continue;
        }
        if u32_at(zip, local_offset) != Some(0x0403_4b50) {
            continue;
        }
        let local_name_len = u16_at(zip, local_offset + 26).unwrap_or(0) as usize;
        let local_extra_len = u16_at(zip, local_offset + 28).unwrap_or(0) as usize;
        let data_start = local_offset + 30 + local_name_len + local_extra_len;
        let data = zip
            .get(data_start..data_start.saturating_add(compressed))
            .ok_or_else(|| "ZIP: повреждённые данные файла".to_owned())?;
        let bytes = match method {
            0 => data.to_vec(),
            8 => {
                let mut decoder = flate2::read::DeflateDecoder::new(data);
                let mut out = Vec::with_capacity(uncompressed.min(1024 * 1024));
                decoder
                    .read_to_end(&mut out)
                    .map_err(|err| format!("ZIP: ошибка распаковки {name}: {err}"))?;
                out
            },
            _ => continue,
        };
        let target = dest.join(&name);
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent).map_err(|err| format!("не удалось создать папку: {err}"))?;
        }
        std::fs::write(&target, bytes).map_err(|err| format!("не удалось записать {name}: {err}"))?;
        written += 1;
    }
    Ok(written)
}

fn folder_slug(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|ch| if ch.is_ascii_alphanumeric() { ch.to_ascii_lowercase() } else { '-' })
        .collect();
    let cleaned = cleaned.trim_matches('-').to_owned();
    if cleaned.is_empty() { "extension".to_owned() } else { cleaned.chars().take(32).collect() }
}

/// Install a CRX byte buffer into the profile extension folder.
pub fn install_crx(data: &[u8], source: &str) -> Result<ExtensionInfo, String> {
    let zip = crx_zip(data)?;
    let _ = std::fs::create_dir_all(dir());
    let temp = dir().join(format!(".install-{}", uuid::Uuid::new_v4()));
    let extracted = extract_zip(zip, &temp)?;
    if extracted == 0 || !temp.join("manifest.json").is_file() {
        let _ = std::fs::remove_dir_all(&temp);
        return Err("в расширении нет manifest.json".to_owned());
    }
    let manifest = read_manifest(&temp).ok_or_else(|| "не удалось прочитать manifest.json".to_owned())?;
    let name = manifest
        .get("name")
        .and_then(|v| v.as_str())
        .unwrap_or("extension")
        .to_owned();
    let hash = Sha256::digest(data);
    let short: String = hash.iter().take(4).map(|byte| format!("{byte:02x}")).collect();
    let folder = format!("{}-{short}", folder_slug(&name));
    let target = dir().join(&folder);
    if target.exists() {
        let _ = std::fs::remove_dir_all(&target);
    }
    std::fs::rename(&temp, &target).map_err(|err| format!("не удалось установить расширение: {err}"))?;
    set_meta(&folder, source);
    set_enabled(&folder, true);
    info(&folder).ok_or_else(|| "не удалось прочитать установленное расширение".to_owned())
}

pub fn install_crx_url(url: &str) -> Result<ExtensionInfo, String> {
    let bytes = crate::net::http_get(url, None, 32 * 1024 * 1024)?;
    install_crx(&bytes, url)
}

/// Parse a Chrome update manifest (`updatecheck` XML) or a plain JSON reply.
pub fn parse_update_manifest(raw: &str) -> Option<(String, String)> {
    let version = extract_attr(raw, "version");
    let codebase = extract_attr(raw, "codebase");
    match (version, codebase) {
        (Some(version), Some(codebase)) if !version.is_empty() && !codebase.is_empty() => Some((version, codebase)),
        _ => {
            let value: serde_json::Value = serde_json::from_str(raw).ok()?;
            let version = value.get("version")?.as_str()?.to_owned();
            let codebase = value
                .get("codebase")
                .or_else(|| value.get("url"))
                .and_then(|v| v.as_str())?
                .to_owned();
            Some((version, codebase))
        },
    }
}

fn extract_attr(raw: &str, key: &str) -> Option<String> {
    let needle = format!("{key}=");
    let mut search = raw;
    while let Some(pos) = search.find(&needle) {
        let rest = search[pos + needle.len()..].trim_start();
        let quote = rest.chars().next()?;
        if quote == '"' || quote == '\'' {
            let rest = &rest[1..];
            if let Some(end) = rest.find(quote) {
                let value = rest[..end].trim().to_owned();
                if !value.is_empty() {
                    return Some(value);
                }
            }
        }
        search = &search[pos + needle.len()..];
    }
    None
}

/// Check all extensions that declare `update_url`. Returns names of updated
/// extensions.
pub fn check_updates() -> Result<Vec<String>, String> {
    let mut updated = Vec::new();
    let mut errors = Vec::new();
    for extension in list() {
        if extension.update_url.trim().is_empty() {
            continue;
        }
        let raw = match crate::net::http_get(extension.update_url.trim(), None, 512 * 1024) {
            Ok(bytes) => String::from_utf8_lossy(&bytes).into_owned(),
            Err(err) => {
                errors.push(format!("{}: {err}", extension.name));
                continue;
            },
        };
        let Some((version, codebase)) = parse_update_manifest(&raw) else {
            continue;
        };
        if !crate::updater::is_newer(&version, &extension.version) {
            continue;
        }
        let Some(folder) = list().into_iter().find(|item| item.folder == extension.folder) else {
            continue;
        };
        let bytes = match crate::net::http_get(&codebase, None, 32 * 1024 * 1024) {
            Ok(bytes) => bytes,
            Err(err) => {
                errors.push(format!("{}: {err}", folder.name));
                continue;
            },
        };
        match install_crx(&bytes, &codebase) {
            Ok(info) => {
                if info.folder != extension.folder {
                    let _ = remove(&extension.folder);
                }
                updated.push(info.name);
            },
            Err(err) => errors.push(format!("{}: {err}", folder.name)),
        }
    }
    if updated.is_empty() && !errors.is_empty() {
        Err(errors.join("; "))
    } else {
        Ok(updated)
    }
}

/// Find an extension folder that owns an options page URL or action.
pub fn options_url(extension: &ExtensionInfo) -> Option<String> {
    if extension.options_page.trim().is_empty() {
        return None;
    }
    Some(format!(
        "chrome-extension://{}/{}",
        extension_id(&extension.folder),
        extension.options_page.trim_start_matches('/')
    ))
}

fn extension_id(folder: &str) -> String {
    // WebView2 derives IDs from the public key; this value is only a fallback
    // for opening an options page when the browser-reported ID is unavailable.
    let digest = Sha256::digest(folder.as_bytes());
    digest.iter().take(16).map(|byte| format!("{:02x}", byte % 16)).collect()
}

pub fn has_disabled() -> HashSet<String> {
    load_state().disabled.into_iter().collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_update_xml_and_json() {
        let xml = r#"<gupdate><app appid="x"><updatecheck version="1.2.3" codebase="https://example/ext.crx"/></app></gupdate>"#;
        assert_eq!(
            parse_update_manifest(xml),
            Some(("1.2.3".to_owned(), "https://example/ext.crx".to_owned()))
        );
        let json = r#"{"version":"2.0.0","url":"https://example/e.crx"}"#;
        assert_eq!(
            parse_update_manifest(json),
            Some(("2.0.0".to_owned(), "https://example/e.crx".to_owned()))
        );
    }

    #[test]
    fn parses_crx3_header() {
        let mut data = Vec::new();
        data.extend_from_slice(b"Cr24");
        data.extend_from_slice(&3u32.to_le_bytes());
        data.extend_from_slice(&4u32.to_le_bytes());
        data.extend_from_slice(b"head");
        data.extend_from_slice(b"PK\x03\x04rest");
        assert_eq!(crx_zip(&data).unwrap(), b"PK\x03\x04rest");
    }
}
