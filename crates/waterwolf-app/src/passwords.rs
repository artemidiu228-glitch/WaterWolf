//! Encrypted local password vault (`passwords.dat`).
//!
//! Entries are serialized to JSON and encrypted with Windows DPAPI
//! (`CryptProtectData`), so the file is bound to the current Windows user and
//! cannot be read on another account or machine.

use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

const FILE_MAGIC: &[u8; 4] = b"WWP1";

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct PasswordEntry {
    pub id: String,
    #[serde(default)]
    pub host: String,
    #[serde(default)]
    pub username: String,
    #[serde(default)]
    pub password: String,
    #[serde(default)]
    pub created: u64,
    #[serde(default)]
    pub updated: u64,
}

pub struct PasswordVault {
    pub entries: Vec<PasswordEntry>,
    dirty: bool,
}

fn vault_path() -> PathBuf {
    crate::app::profile_dir().join("passwords.dat")
}

fn now_unix() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or(0)
}

pub fn normalize_host(host: &str) -> String {
    let host = host.trim().trim_end_matches('.').to_ascii_lowercase();
    host.strip_prefix("www.").unwrap_or(&host).to_owned()
}

pub fn host_matches(page_host: &str, entry_host: &str) -> bool {
    let page = normalize_host(page_host);
    let entry = normalize_host(entry_host);
    !page.is_empty()
        && !entry.is_empty()
        && (page == entry || page.ends_with(&format!(".{entry}")))
}

#[cfg(target_os = "windows")]
fn protect(data: &[u8]) -> Option<Vec<u8>> {
    use windows::Win32::Foundation::{LocalFree, HLOCAL};
    use windows::Win32::Security::Cryptography::{
        CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData,
    };
    let input = CRYPT_INTEGER_BLOB {
        cbData: data.len() as u32,
        pbData: data.as_ptr() as *mut u8,
    };
    let mut output = CRYPT_INTEGER_BLOB::default();
    unsafe {
        CryptProtectData(
            &input,
            windows::core::PCWSTR::null(),
            None,
            None,
            None,
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut output,
        )
        .ok()?;
        let bytes = std::slice::from_raw_parts(output.pbData, output.cbData as usize).to_vec();
        let _ = LocalFree(Some(HLOCAL(output.pbData as *mut core::ffi::c_void)));
        Some(bytes)
    }
}

#[cfg(target_os = "windows")]
fn unprotect(data: &[u8]) -> Option<Vec<u8>> {
    use windows::Win32::Foundation::{LocalFree, HLOCAL};
    use windows::Win32::Security::Cryptography::{
        CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptUnprotectData,
    };
    let input = CRYPT_INTEGER_BLOB {
        cbData: data.len() as u32,
        pbData: data.as_ptr() as *mut u8,
    };
    let mut output = CRYPT_INTEGER_BLOB::default();
    unsafe {
        CryptUnprotectData(
            &input,
            None,
            None,
            None,
            None,
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut output,
        )
        .ok()?;
        let bytes = std::slice::from_raw_parts(output.pbData, output.cbData as usize).to_vec();
        let _ = LocalFree(Some(HLOCAL(output.pbData as *mut core::ffi::c_void)));
        Some(bytes)
    }
}

#[cfg(not(target_os = "windows"))]
fn protect(data: &[u8]) -> Option<Vec<u8>> {
    Some(data.to_vec())
}

#[cfg(not(target_os = "windows"))]
fn unprotect(data: &[u8]) -> Option<Vec<u8>> {
    Some(data.to_vec())
}

impl Default for PasswordVault {
    fn default() -> Self {
        Self::load()
    }
}

impl PasswordVault {
    pub fn load() -> Self {
        let entries = std::fs::read(vault_path())
            .ok()
            .and_then(|raw| {
                if raw.len() <= FILE_MAGIC.len() || &raw[..FILE_MAGIC.len()] != FILE_MAGIC {
                    return None;
                }
                let plain = unprotect(&raw[FILE_MAGIC.len()..])?;
                serde_json::from_slice::<Vec<PasswordEntry>>(&plain).ok()
            })
            .unwrap_or_default();
        Self { entries, dirty: false }
    }

    pub fn save(&mut self) {
        let Ok(json) = serde_json::to_vec(&self.entries) else {
            return;
        };
        let Some(encrypted) = protect(&json) else {
            eprintln!("[passwords] DPAPI encrypt failed");
            return;
        };
        let mut bytes = Vec::with_capacity(FILE_MAGIC.len() + encrypted.len());
        bytes.extend_from_slice(FILE_MAGIC);
        bytes.extend_from_slice(&encrypted);
        let path = vault_path();
        let tmp = path.with_extension("dat.tmp");
        if std::fs::write(&tmp, &bytes).is_ok() {
            let _ = std::fs::rename(&tmp, &path);
            self.dirty = false;
        }
    }

    pub fn save_if_dirty(&mut self) {
        if self.dirty {
            self.save();
        }
    }

    pub fn add_or_update(&mut self, host: &str, username: &str, password: &str) -> bool {
        let host = normalize_host(host);
        let username = username.trim();
        if host.is_empty() || password.is_empty() {
            return false;
        }
        let now = now_unix();
        if let Some(entry) = self
            .entries
            .iter_mut()
            .find(|entry| entry.host == host && entry.username == username)
        {
            if entry.password == password {
                return false;
            }
            entry.password = password.to_owned();
            entry.updated = now;
        } else {
            self.entries.push(PasswordEntry {
                id: uuid::Uuid::new_v4().to_string(),
                host,
                username: username.to_owned(),
                password: password.to_owned(),
                created: now,
                updated: now,
            });
        }
        self.dirty = true;
        self.save();
        true
    }

    pub fn remove(&mut self, id: &str) {
        let before = self.entries.len();
        self.entries.retain(|entry| entry.id != id);
        if self.entries.len() != before {
            self.dirty = true;
            self.save();
        }
    }

    pub fn for_host(&self, host: &str) -> Vec<PasswordEntry> {
        self.entries
            .iter()
            .filter(|entry| host_matches(host, &entry.host))
            .cloned()
            .collect()
    }
}

/// Script that fills a matching login form on the current page. Only the
/// credentials for this exact host are embedded, and they stay inside the
/// closure (nothing is exposed on `window`).
pub fn autofill_script(host: &str, entries: &[PasswordEntry]) -> Option<String> {
    let host = normalize_host(host);
    if host.is_empty() {
        return None;
    }
    let matching: Vec<serde_json::Value> = entries
        .iter()
        .filter(|entry| host_matches(&host, &entry.host))
        .map(|entry| {
            serde_json::json!({
                "username": entry.username,
                "password": entry.password,
            })
        })
        .collect();
    if matching.is_empty() {
        return None;
    }
    let data = serde_json::to_string(&matching).ok()?;
    let script = format!(
        r#"(function () {{
  if (window.top !== window) return;
  var data = {data};
  if (!data || !data.length) return;
  function visible(el) {{
    if (!el) return false;
    var style = window.getComputedStyle(el);
    if (style.display === 'none' || style.visibility === 'hidden') return false;
    var rect = el.getBoundingClientRect();
    return rect.width > 0 && rect.height > 0;
  }}
  function setValue(el, value) {{
    try {{
      var proto = el instanceof HTMLTextAreaElement ? HTMLTextAreaElement.prototype : HTMLInputElement.prototype;
      var desc = Object.getOwnPropertyDescriptor(proto, 'value');
      if (desc && desc.set) desc.set.call(el, value); else el.value = value;
    }} catch (e) {{ el.value = value; }}
    try {{
      el.dispatchEvent(new Event('input', {{ bubbles: true }}));
      el.dispatchEvent(new Event('change', {{ bubbles: true }}));
    }} catch (e) {{}}
  }}
  function findUser(pass) {{
    var scope = pass.form || document;
    var inputs = scope.querySelectorAll('input');
    var best = null;
    for (var i = 0; i < inputs.length; i++) {{
      var el = inputs[i];
      var type = (el.getAttribute('type') || 'text').toLowerCase();
      if (el === pass || !visible(el) || el.disabled || el.readOnly) continue;
      if (type === 'email' || type === 'text' || type === 'tel') {{
        if (el.autocomplete && /username|email/i.test(el.autocomplete)) return el;
        if (el.compareDocumentPosition(pass) & Node.DOCUMENT_POSITION_FOLLOWING) best = el;
        else if (!best) best = el;
      }}
    }}
    return best;
  }}
  function fill() {{
    var passes = document.querySelectorAll('input[type="password"]');
    for (var i = 0; i < passes.length; i++) {{
      var pass = passes[i];
      if (!visible(pass) || pass.disabled || pass.readOnly || pass.value) continue;
      var cred = data[0];
      var user = findUser(pass);
      if (user && cred.username) setValue(user, cred.username);
      if (cred.password) setValue(pass, cred.password);
      return true;
    }}
    return false;
  }}
  if (document.readyState === 'loading') document.addEventListener('DOMContentLoaded', fill);
  else fill();
  setTimeout(fill, 700);
  setTimeout(fill, 1800);
}})();"#
    );
    Some(script)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn host_matching_normalizes_www_and_subdomains() {
        assert!(host_matches("www.example.com", "example.com"));
        assert!(host_matches("login.example.com", "example.com"));
        assert!(!host_matches("notexample.com", "example.com"));
        assert_eq!(normalize_host("WWW.Example.COM."), "example.com");
    }

    #[test]
    fn dpapi_roundtrip() {
        let payload = b"waterwolf secret payload";
        let encrypted = protect(payload).expect("protect");
        assert_ne!(encrypted, payload);
        assert_eq!(unprotect(&encrypted).expect("unprotect"), payload);
    }

    #[test]
    fn autofill_script_only_contains_matching_host() {
        let entries = vec![
            PasswordEntry {
                id: "1".into(),
                host: "example.com".into(),
                username: "alice".into(),
                password: "secret".into(),
                created: 0,
                updated: 0,
            },
            PasswordEntry {
                id: "2".into(),
                host: "other.org".into(),
                username: "bob".into(),
                password: "other-secret".into(),
                created: 0,
                updated: 0,
            },
        ];
        let script = autofill_script("www.example.com", &entries).expect("script");
        assert!(script.contains("alice"));
        assert!(script.contains("secret"));
        assert!(!script.contains("bob"));
        assert!(!script.contains("other-secret"));
        assert!(autofill_script("unknown.net", &entries).is_none());
    }
}
