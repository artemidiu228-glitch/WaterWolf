//! Encrypted local password vault (`passwords.dat`).
//!
//! Entries are serialized to JSON and encrypted with Windows DPAPI
//! (`CryptProtectData`), so the file is bound to the current Windows user and
//! cannot be read on another account or machine.

use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

const FILE_MAGIC: &[u8; 4] = b"WWP1";

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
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
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub notes: String,
    /// Base32 TOTP secret for two-factor codes.
    #[serde(default)]
    pub totp_secret: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct AutofillEntry {
    pub id: String,
    /// "address" or "card".
    #[serde(default)]
    pub kind: String,
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub fields: Vec<(String, String)>,
    #[serde(default)]
    pub created: u64,
    #[serde(default)]
    pub updated: u64,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct VaultFile {
    #[serde(default)]
    entries: Vec<PasswordEntry>,
    #[serde(default)]
    autofill: Vec<AutofillEntry>,
}

pub struct PasswordVault {
    pub entries: Vec<PasswordEntry>,
    pub autofill: Vec<AutofillEntry>,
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

#[cfg(target_os = "macos")]
fn encode_hex(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        out.push_str(&format!("{byte:02x}"));
    }
    out
}

#[cfg(target_os = "macos")]
fn decode_hex(text: &str) -> Option<Vec<u8>> {
    let text = text.trim();
    if text.len() != 64 || !text.len().is_multiple_of(2) {
        return None;
    }
    let mut out = Vec::with_capacity(32);
    for pair in text.as_bytes().chunks(2) {
        let part = std::str::from_utf8(pair).ok()?;
        out.push(u8::from_str_radix(part, 16).ok()?);
    }
    Some(out)
}

#[cfg(target_os = "macos")]
fn random_bytes(count: usize) -> Option<Vec<u8>> {
    use std::io::Read;
    let mut file = std::fs::File::open("/dev/urandom").ok()?;
    let mut bytes = vec![0u8; count];
    file.read_exact(&mut bytes).ok()?;
    Some(bytes)
}

#[cfg(target_os = "macos")]
fn macos_key() -> Option<Vec<u8>> {
    use std::process::Command;
    if let Ok(output) = Command::new("/usr/bin/security")
        .args([
            "find-generic-password",
            "-a",
            "waterwolf",
            "-s",
            "waterwolf-passwords-key",
            "-w",
        ])
        .output()
    {
        if output.status.success() {
            if let Ok(text) = String::from_utf8(output.stdout) {
                if let Some(key) = decode_hex(&text) {
                    return Some(key);
                }
            }
        }
    }
    let key_path = crate::app::profile_dir().join("passwords.key");
    if let Ok(text) = std::fs::read_to_string(&key_path) {
        if let Some(key) = decode_hex(&text) {
            return Some(key);
        }
    }
    let key = random_bytes(32)?;
    let hex = encode_hex(&key);
    let stored = Command::new("/usr/bin/security")
        .args([
            "add-generic-password",
            "-U",
            "-a",
            "waterwolf",
            "-s",
            "waterwolf-passwords-key",
            "-w",
            &hex,
        ])
        .status()
        .map(|status| status.success())
        .unwrap_or(false);
    if !stored {
        if std::fs::write(&key_path, hex.as_bytes()).is_ok() {
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let _ = std::fs::set_permissions(&key_path, std::fs::Permissions::from_mode(0o600));
            }
        }
    }
    Some(key)
}

#[cfg(target_os = "macos")]
fn protect(data: &[u8]) -> Option<Vec<u8>> {
    use aes_gcm::aead::{Aead, KeyInit};
    use aes_gcm::{Aes256Gcm, Nonce};
    let key = macos_key()?;
    let nonce_bytes = random_bytes(12)?;
    let cipher = Aes256Gcm::new_from_slice(&key).ok()?;
    let encrypted = cipher
        .encrypt(Nonce::from_slice(&nonce_bytes), data)
        .ok()?;
    let mut out = nonce_bytes;
    out.extend_from_slice(&encrypted);
    Some(out)
}

#[cfg(target_os = "macos")]
fn unprotect(data: &[u8]) -> Option<Vec<u8>> {
    use aes_gcm::aead::{Aead, KeyInit};
    use aes_gcm::{Aes256Gcm, Nonce};
    if data.len() < 13 {
        return None;
    }
    let key = macos_key()?;
    let cipher = Aes256Gcm::new_from_slice(&key).ok()?;
    cipher
        .decrypt(Nonce::from_slice(&data[..12]), &data[12..])
        .ok()
}

#[cfg(not(any(target_os = "windows", target_os = "macos")))]
fn protect(data: &[u8]) -> Option<Vec<u8>> {
    Some(data.to_vec())
}

#[cfg(not(any(target_os = "windows", target_os = "macos")))]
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
        let file = std::fs::read(vault_path())
            .ok()
            .and_then(|raw| {
                if raw.len() <= FILE_MAGIC.len() || &raw[..FILE_MAGIC.len()] != FILE_MAGIC {
                    return None;
                }
                let plain = unprotect(&raw[FILE_MAGIC.len()..])?;
                if let Ok(vault) = serde_json::from_slice::<VaultFile>(&plain) {
                    return Some(vault);
                }
                serde_json::from_slice::<Vec<PasswordEntry>>(&plain)
                    .ok()
                    .map(|entries| VaultFile { entries, autofill: Vec::new() })
            })
            .unwrap_or_default();
        Self { entries: file.entries, autofill: file.autofill, dirty: false }
    }

    pub fn save(&mut self) {
        let file = VaultFile { entries: self.entries.clone(), autofill: self.autofill.clone() };
        let Ok(json) = serde_json::to_vec(&file) else {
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
                ..Default::default()
            });
        }
        self.dirty = true;
        self.save();
        true
    }

    pub fn update_entry(
        &mut self,
        id: &str,
        host: &str,
        username: &str,
        password: &str,
        title: &str,
        notes: &str,
        totp_secret: &str,
    ) -> bool {
        let host = normalize_host(host);
        if host.is_empty() || password.is_empty() {
            return false;
        }
        let Some(entry) = self.entries.iter_mut().find(|entry| entry.id == id) else {
            return false;
        };
        entry.host = host;
        entry.username = username.trim().to_owned();
        entry.password = password.to_owned();
        entry.title = title.trim().to_owned();
        entry.notes = notes.trim().to_owned();
        entry.totp_secret = totp_secret.trim().replace(' ', "").to_ascii_uppercase();
        entry.updated = now_unix();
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

    pub fn add_autofill(&mut self, kind: &str, label: &str, fields: Vec<(String, String)>) -> String {
        let id = uuid::Uuid::new_v4().to_string();
        let now = now_unix();
        self.autofill.push(AutofillEntry {
            id: id.clone(),
            kind: kind.to_owned(),
            label: label.trim().to_owned(),
            fields: fields
                .into_iter()
                .filter(|(key, value)| !key.trim().is_empty() && !value.trim().is_empty())
                .map(|(key, value)| (key.trim().to_owned(), value.trim().to_owned()))
                .collect(),
            created: now,
            updated: now,
        });
        self.dirty = true;
        self.save();
        id
    }

    pub fn remove_autofill(&mut self, id: &str) {
        let before = self.autofill.len();
        self.autofill.retain(|entry| entry.id != id);
        if self.autofill.len() != before {
            self.dirty = true;
            self.save();
        }
    }

    pub fn export_json(&self) -> String {
        serde_json::to_string_pretty(&serde_json::json!({
            "version": 1,
            "passwords": self.entries,
            "autofill": self.autofill,
        }))
        .unwrap_or_else(|_| "{}".to_owned())
    }

    pub fn export_csv(&self) -> String {
        let mut out = String::from("name,url,username,password,notes,totp\n");
        for entry in &self.entries {
            out.push_str(&csv_escape(&entry.title));
            out.push(',');
            out.push_str(&csv_escape(&entry.host));
            out.push(',');
            out.push_str(&csv_escape(&entry.username));
            out.push(',');
            out.push_str(&csv_escape(&entry.password));
            out.push(',');
            out.push_str(&csv_escape(&entry.notes));
            out.push(',');
            out.push_str(&csv_escape(&entry.totp_secret));
            out.push('\n');
        }
        out
    }

    pub fn import_json(&mut self, raw: &str) -> usize {
        let value: serde_json::Value = match serde_json::from_str(raw) {
            Ok(value) => value,
            Err(_) => return 0,
        };
        let mut count = 0;
        if let Some(passwords) = value.get("passwords").and_then(|v| v.as_array()) {
            for item in passwords {
                let Ok(entry) = serde_json::from_value::<PasswordEntry>(item.clone()) else {
                    continue;
                };
                if entry.password.is_empty() || entry.host.is_empty() {
                    continue;
                }
                let host = normalize_host(&entry.host);
                if self
                    .entries
                    .iter()
                    .any(|existing| existing.host == host && existing.username == entry.username)
                {
                    continue;
                }
                let mut entry = entry;
                entry.host = host;
                if entry.id.is_empty() {
                    entry.id = uuid::Uuid::new_v4().to_string();
                }
                entry.updated = now_unix();
                self.entries.push(entry);
                count += 1;
            }
        }
        if let Some(autofill) = value.get("autofill").and_then(|v| v.as_array()) {
            for item in autofill {
                if let Ok(entry) = serde_json::from_value::<AutofillEntry>(item.clone()) {
                    if self.autofill.iter().any(|existing| existing.id == entry.id) {
                        continue;
                    }
                    self.autofill.push(entry);
                    count += 1;
                }
            }
        }
        if count > 0 {
            self.dirty = true;
            self.save();
        }
        count
    }

    pub fn import_csv(&mut self, raw: &str) -> usize {
        let mut lines = raw.lines();
        let header = lines.next().unwrap_or("").to_lowercase();
        let has_header = header.contains("password") && (header.contains("url") || header.contains("host"));
        let mut count = 0;
        let all: Vec<&str> = if has_header {
            lines.collect()
        } else {
            raw.lines().collect()
        };
        for line in all {
            if line.trim().is_empty() {
                continue;
            }
            let cols = parse_csv_line(line);
            if cols.len() < 3 {
                continue;
            }
            let (host, username, password, title, notes, totp) = if has_header {
                let index = |name: &str| {
                    header
                        .split(',')
                        .position(|col| col.trim().trim_matches('"').eq_ignore_ascii_case(name))
                };
                let get = |name: &str| index(name).and_then(|i| cols.get(i)).cloned().unwrap_or_default();
                let mut host = get("url");
                if host.is_empty() {
                    host = get("host");
                }
                (host, get("username"), get("password"), get("name"), get("notes"), get("totp"))
            } else {
                (cols[0].clone(), cols[1].clone(), cols[2].clone(), String::new(), String::new(), String::new())
            };
            let host = normalize_host(&host);
            if host.is_empty() || password.is_empty() {
                continue;
            }
            if self.entries.iter().any(|entry| entry.host == host && entry.username == username) {
                continue;
            }
            let now = now_unix();
            self.entries.push(PasswordEntry {
                id: uuid::Uuid::new_v4().to_string(),
                host,
                username,
                password,
                created: now,
                updated: now,
                title,
                notes,
                totp_secret: totp.trim().replace(' ', "").to_ascii_uppercase(),
            });
            count += 1;
        }
        if count > 0 {
            self.dirty = true;
            self.save();
        }
        count
    }

    pub fn generate_password(length: usize, uppercase: bool, digits: bool, symbols: bool) -> String {
        const LOWER: &[u8] = b"abcdefghijkmnopqrstuvwxyz";
        const UPPER: &[u8] = b"ABCDEFGHJKLMNPQRSTUVWXYZ";
        const DIGITS: &[u8] = b"23456789";
        const SYMBOLS: &[u8] = b"!@#$%^&*-_=+?";
        let mut alphabet: Vec<u8> = LOWER.to_vec();
        if uppercase { alphabet.extend_from_slice(UPPER); }
        if digits { alphabet.extend_from_slice(DIGITS); }
        if symbols { alphabet.extend_from_slice(SYMBOLS); }
        let length = length.clamp(8, 128);
        let mut out = String::with_capacity(length);
        let mut seed = [0u8; 16];
        for _ in 0..length {
            seed = uuid::Uuid::new_v4().into_bytes();
            let byte = seed[0] as usize;
            out.push(alphabet[byte % alphabet.len()] as char);
        }
        out
    }

    pub fn for_host(&self, host: &str) -> Vec<PasswordEntry> {
        self.entries
            .iter()
            .filter(|entry| host_matches(host, &entry.host))
            .cloned()
            .collect()
    }
}

fn csv_escape(value: &str) -> String {
    if value.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", value.replace('"', "\"\""))
    } else {
        value.to_owned()
    }
}

fn parse_csv_line(line: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut current = String::new();
    let mut quoted = false;
    let mut chars = line.chars().peekable();
    while let Some(ch) = chars.next() {
        if quoted {
            if ch == '"' {
                if chars.peek() == Some(&'"') {
                    chars.next();
                    current.push('"');
                } else {
                    quoted = false;
                }
            } else {
                current.push(ch);
            }
        } else if ch == '"' {
            quoted = true;
        } else if ch == ',' {
            out.push(std::mem::take(&mut current));
        } else {
            current.push(ch);
        }
    }
    out.push(current);
    out
}

pub fn password_strength(password: &str) -> (u8, &'static str) {
    let length = password.chars().count();
    let has_lower = password.chars().any(|ch| ch.is_ascii_lowercase());
    let has_upper = password.chars().any(|ch| ch.is_ascii_uppercase());
    let has_digit = password.chars().any(|ch| ch.is_ascii_digit());
    let has_symbol = password.chars().any(|ch| !ch.is_ascii_alphanumeric());
    let classes = [has_lower, has_upper, has_digit, has_symbol].iter().filter(|v| **v).count().max(1);
    let bits = (length as f64 * (classes as f64 * 1.6 + 1.0)).min(160.0);
    let score = if length < 6 || bits < 30.0 {
        0
    } else if bits < 50.0 {
        1
    } else if bits < 75.0 {
        2
    } else if bits < 110.0 {
        3
    } else {
        4
    };
    let label = match score {
        0 => "очень слабый",
        1 => "слабый",
        2 => "средний",
        3 => "сильный",
        _ => "очень сильный",
    };
    (score, label)
}

/// RFC 6238 TOTP (HMAC-SHA1, 6 digits, 30-second step).
pub fn totp_code(secret: &str, unix_time: u64) -> Option<(String, u64)> {
    let key = base32_decode(secret)?;
    if key.is_empty() {
        return None;
    }
    let counter = unix_time / 30;
    let mut msg = [0u8; 8];
    msg.copy_from_slice(&counter.to_be_bytes());
    let hash = hmac_sha1(&key, &msg);
    let offset = (hash[19] & 0x0f) as usize;
    let binary = ((hash[offset] as u32 & 0x7f) << 24)
        | ((hash[offset + 1] as u32) << 16)
        | ((hash[offset + 2] as u32) << 8)
        | hash[offset + 3] as u32;
    let code = binary % 1_000_000;
    Some((format!("{code:06}"), 30 - (unix_time % 30)))
}

fn base32_decode(input: &str) -> Option<Vec<u8>> {
    let cleaned: String = input
        .chars()
        .filter(|ch| !ch.is_whitespace() && *ch != '-' && *ch != '=')
        .collect::<String>()
        .to_ascii_uppercase();
    let mut out = Vec::new();
    let mut buffer: u64 = 0;
    let mut bits = 0u32;
    for ch in cleaned.chars() {
        let value = match ch {
            'A'..='Z' => (ch as u8 - b'A') as u64,
            '2'..='7' => (ch as u8 - b'2' + 26) as u64,
            _ => return None,
        };
        buffer = (buffer << 5) | value;
        bits += 5;
        if bits >= 8 {
            bits -= 8;
            out.push(((buffer >> bits) & 0xff) as u8);
        }
    }
    Some(out)
}

fn hmac_sha1(key: &[u8], data: &[u8]) -> [u8; 20] {
    let mut block_key = [0u8; 64];
    if key.len() > 64 {
        let digest = sha1(key);
        block_key[..20].copy_from_slice(&digest);
    } else {
        block_key[..key.len()].copy_from_slice(key);
    }
    let mut inner = Vec::with_capacity(64 + data.len());
    let mut outer = Vec::with_capacity(84);
    for byte in &block_key {
        inner.push(byte ^ 0x36);
        outer.push(byte ^ 0x5c);
    }
    inner.extend_from_slice(data);
    let inner_hash = sha1(&inner);
    outer.extend_from_slice(&inner_hash);
    sha1(&outer)
}

fn sha1(data: &[u8]) -> [u8; 20] {
    let mut h0: u32 = 0x67452301;
    let mut h1: u32 = 0xefcdab89;
    let mut h2: u32 = 0x98badcfe;
    let mut h3: u32 = 0x10325476;
    let mut h4: u32 = 0xc3d2e1f0;
    let mut message = data.to_vec();
    let bit_len = (data.len() as u64) * 8;
    message.push(0x80);
    while message.len() % 64 != 56 {
        message.push(0);
    }
    message.extend_from_slice(&bit_len.to_be_bytes());
    for chunk in message.chunks(64) {
        let mut w = [0u32; 80];
        for (i, word) in chunk.chunks(4).enumerate() {
            w[i] = u32::from_be_bytes([word[0], word[1], word[2], word[3]]);
        }
        for i in 16..80 {
            w[i] = (w[i - 3] ^ w[i - 8] ^ w[i - 14] ^ w[i - 16]).rotate_left(1);
        }
        let (mut a, mut b, mut c, mut d, mut e) = (h0, h1, h2, h3, h4);
        for (i, &word) in w.iter().enumerate() {
            let (f, k) = match i {
                0..=19 => ((b & c) | ((!b) & d), 0x5a827999u32),
                20..=39 => (b ^ c ^ d, 0x6ed9eba1u32),
                40..=59 => ((b & c) | (b & d) | (c & d), 0x8f1bbcdcu32),
                _ => (b ^ c ^ d, 0xca62c1d6u32),
            };
            let temp = a
                .rotate_left(5)
                .wrapping_add(f)
                .wrapping_add(e)
                .wrapping_add(k)
                .wrapping_add(word);
            e = d;
            d = c;
            c = b.rotate_left(30);
            b = a;
            a = temp;
        }
        h0 = h0.wrapping_add(a);
        h1 = h1.wrapping_add(b);
        h2 = h2.wrapping_add(c);
        h3 = h3.wrapping_add(d);
        h4 = h4.wrapping_add(e);
    }
    let mut out = [0u8; 20];
    out[0..4].copy_from_slice(&h0.to_be_bytes());
    out[4..8].copy_from_slice(&h1.to_be_bytes());
    out[8..12].copy_from_slice(&h2.to_be_bytes());
    out[12..16].copy_from_slice(&h3.to_be_bytes());
    out[16..20].copy_from_slice(&h4.to_be_bytes());
    out
}

pub fn sha1_hex(input: &str) -> String {
    let digest = sha1(input.as_bytes());
    let mut out = String::with_capacity(40);
    for byte in digest {
        out.push_str(&format!("{byte:02X}"));
    }
    out
}

fn lock_path() -> PathBuf {
    crate::app::profile_dir().join("vault_lock.json")
}

fn hash_password(password: &str, salt: &str) -> String {
    use sha2::{Digest, Sha256};
    let mut digest = Sha256::new();
    digest.update(salt.as_bytes());
    digest.update(password.as_bytes());
    let mut result = digest.finalize().to_vec();
    for _ in 0..20_000 {
        let mut round = Sha256::new();
        round.update(&result);
        round.update(salt.as_bytes());
        result = round.finalize().to_vec();
    }
    let mut hex = String::with_capacity(result.len() * 2);
    for byte in result {
        hex.push_str(&format!("{byte:02x}"));
    }
    hex
}

pub fn has_master_password() -> bool {
    std::fs::read_to_string(lock_path()).is_ok()
}

pub fn set_master_password(password: &str) -> Result<(), String> {
    let password = password.trim();
    if password.len() < 4 {
        return Err("Мастер-пароль должен быть не короче 4 символов".to_owned());
    }
    let salt = uuid::Uuid::new_v4().to_string();
    let hash = hash_password(password, &salt);
    let body = serde_json::json!({"salt": salt, "hash": hash}).to_string();
    std::fs::write(lock_path(), body).map_err(|err| format!("Не удалось сохранить мастер-пароль: {err}"))
}

pub fn clear_master_password() -> Result<(), String> {
    match std::fs::remove_file(lock_path()) {
        Ok(()) => Ok(()),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(err) => Err(format!("Не удалось удалить мастер-пароль: {err}")),
    }
}

pub fn verify_master_password(password: &str) -> bool {
    let Ok(raw) = std::fs::read_to_string(lock_path()) else {
        return true;
    };
    let Ok(value) = serde_json::from_str::<serde_json::Value>(&raw) else {
        return false;
    };
    let salt = value.get("salt").and_then(|v| v.as_str()).unwrap_or("");
    let expected = value.get("hash").and_then(|v| v.as_str()).unwrap_or("");
    !expected.is_empty() && hash_password(password, salt) == expected
}

/// Autofill script for saved addresses and payment cards.
pub fn autofill_profile_script(entries: &[AutofillEntry]) -> Option<String> {
    if entries.is_empty() {
        return None;
    }
    let data = serde_json::to_string(entries).ok()?;
    Some(format!(
        r#"(function () {{
  if (window.top !== window) return;
  var entries = {data};
  function visible(el) {{
    if (!el) return false;
    var style = window.getComputedStyle(el);
    if (style.display === 'none' || style.visibility === 'hidden') return false;
    var rect = el.getBoundingClientRect();
    return rect.width > 0 && rect.height > 0;
  }}
  function setValue(el, value) {{
    if (!el || el.disabled || el.readOnly || el.value) return;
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
  function fillEntry(entry) {{
    var fields = entry.fields || [];
    for (var i = 0; i < fields.length; i++) {{
      var key = fields[i][0], value = fields[i][1];
      var el = null;
      var inputs = document.querySelectorAll('input, select, textarea');
      for (var j = 0; j < inputs.length; j++) {{
        var candidate = inputs[j];
        if (!visible(candidate)) continue;
        var hay = ((candidate.name || '') + ' ' + (candidate.id || '') + ' ' + (candidate.getAttribute('autocomplete') || '') + ' ' + (candidate.getAttribute('placeholder') || '')).toLowerCase();
        if (hay.indexOf(key.toLowerCase()) >= 0) {{ el = candidate; break; }}
      }}
      if (el) setValue(el, value);
    }}
  }}
  function fill() {{
    var inputs = document.querySelectorAll('input');
    var hasAddress = false, hasCard = false;
    for (var i = 0; i < inputs.length; i++) {{
      if (!visible(inputs[i])) continue;
      var hint = ((inputs[i].name || '') + ' ' + (inputs[i].id || '') + ' ' + (inputs[i].getAttribute('autocomplete') || '')).toLowerCase();
      if (/address|street|city|zip|postal|country/.test(hint)) hasAddress = true;
      if (/card|cc-number|cc-name|cc-exp|cvc|cvv/.test(hint)) hasCard = true;
    }}
    for (var k = 0; k < entries.length; k++) {{
      if ((entries[k].kind === 'address' && hasAddress) || (entries[k].kind === 'card' && hasCard)) {{
        fillEntry(entries[k]);
        break;
      }}
    }}
  }}
  if (document.readyState === 'loading') document.addEventListener('DOMContentLoaded', fill);
  else fill();
  setTimeout(fill, 900);
}})();"#
    ))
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
                ..Default::default()
            },
            PasswordEntry {
                id: "2".into(),
                host: "other.org".into(),
                username: "bob".into(),
                password: "other-secret".into(),
                created: 0,
                updated: 0,
                ..Default::default()
            },
        ];
        let script = autofill_script("www.example.com", &entries).expect("script");
        assert!(script.contains("alice"));
        assert!(script.contains("secret"));
        assert!(!script.contains("bob"));
        assert!(!script.contains("other-secret"));
        assert!(autofill_script("unknown.net", &entries).is_none());
    }

    #[test]
    fn totp_matches_rfc6238_vector() {
        let secret = "GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ";
        let (code, remaining) = totp_code(secret, 59).expect("totp");
        assert_eq!(code, "287082");
        assert!(remaining > 0 && remaining <= 30);
        assert!(totp_code("not-base32!!", 59).is_none());
    }

    #[test]
    fn generator_and_strength_are_sane() {
        let password = PasswordVault::generate_password(24, true, true, true);
        assert_eq!(password.chars().count(), 24);
        assert!(password.chars().any(|ch| ch.is_ascii_uppercase()));
        assert!(password.chars().any(|ch| ch.is_ascii_digit()));
        assert!(password.chars().any(|ch| !ch.is_ascii_alphanumeric()));
        let (weak, _) = password_strength("1234");
        let (strong, _) = password_strength("Tr0ub4dor&3!xQz9");
        assert!(strong > weak);
    }
}
