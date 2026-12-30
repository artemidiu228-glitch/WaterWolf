//! Software passkey storage.
//!
//! Passkeys are created and asserted through Chromium's WebAuthn virtual
//! authenticator (CDP `WebAuthn` domain) so any WebView2 page can use
//! discoverable credentials. Credentials are exported from the authenticator
//! and persisted in `passkeys.dat`, encrypted with DPAPI on Windows.

use serde::{Deserialize, Serialize};

const FILE_MAGIC: &[u8; 4] = b"WWK1";

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct PasskeyCredential {
    pub credential_id: String,
    #[serde(default)]
    pub is_resident_credential: bool,
    pub rp_id: String,
    pub private_key: String,
    #[serde(default)]
    pub user_handle: String,
    #[serde(default)]
    pub sign_count: u32,
    #[serde(default)]
    pub user_name: String,
    #[serde(default)]
    pub user_display_name: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct PasskeyFile {
    #[serde(default)]
    credentials: Vec<PasskeyCredential>,
}

fn path() -> std::path::PathBuf {
    crate::app::profile_dir().join("passkeys.dat")
}

pub fn load() -> Vec<PasskeyCredential> {
    let Ok(raw) = std::fs::read(path()) else {
        return Vec::new();
    };
    if raw.len() <= FILE_MAGIC.len() || &raw[..FILE_MAGIC.len()] != FILE_MAGIC {
        return Vec::new();
    }
    let Some(plain) = crate::passwords::unprotect_bytes(&raw[FILE_MAGIC.len()..]) else {
        return Vec::new();
    };
    serde_json::from_slice::<PasskeyFile>(&plain)
        .map(|file| file.credentials)
        .unwrap_or_default()
}

pub fn save(credentials: &[PasskeyCredential]) {
    let file = PasskeyFile { credentials: credentials.to_vec() };
    let Ok(json) = serde_json::to_vec(&file) else {
        return;
    };
    let Some(protected) = crate::passwords::protect_bytes(&json) else {
        eprintln!("[passkeys] encryption failed");
        return;
    };
    let mut bytes = Vec::with_capacity(FILE_MAGIC.len() + protected.len());
    bytes.extend_from_slice(FILE_MAGIC);
    bytes.extend_from_slice(&protected);
    let target = path();
    let tmp = target.with_extension("dat.tmp");
    if std::fs::write(&tmp, &bytes).is_ok() {
        let _ = std::fs::rename(&tmp, &target);
    }
}

/// Merge a snapshot exported from a virtual authenticator. Existing entries
/// for the same credential id are updated, new ones appended.
pub fn merge(snapshot: &[PasskeyCredential]) -> Vec<PasskeyCredential> {
    let mut merged = load();
    for credential in snapshot {
        if credential.credential_id.is_empty() || credential.rp_id.is_empty() {
            continue;
        }
        if let Some(existing) = merged
            .iter_mut()
            .find(|item| item.credential_id == credential.credential_id)
        {
            *existing = credential.clone();
        } else {
            merged.push(credential.clone());
        }
    }
    save(&merged);
    merged
}

pub fn remove(credential_id: &str) {
    let mut list = load();
    let before = list.len();
    list.retain(|item| item.credential_id != credential_id);
    if list.len() != before {
        save(&list);
    }
}

pub fn clear() {
    let _ = std::fs::remove_file(path());
}

pub fn site_label(credential: &PasskeyCredential) -> String {
    let rp = credential.rp_id.trim();
    if rp.is_empty() { "passkey".to_owned() } else { rp.to_owned() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn credential_json_uses_cdp_names() {
        let raw = r#"{"credentialId":"abc","isResidentCredential":true,"rpId":"example.com","privateKey":"key","userHandle":"dXNlcg==","signCount":1,"userName":"alice"}"#;
        let credential: PasskeyCredential = serde_json::from_str(raw).unwrap();
        assert_eq!(credential.rp_id, "example.com");
        assert_eq!(credential.user_name, "alice");
        let out = serde_json::to_value(&credential).unwrap();
        assert_eq!(out["rpId"], "example.com");
        assert_eq!(out["isResidentCredential"], true);
    }
}
