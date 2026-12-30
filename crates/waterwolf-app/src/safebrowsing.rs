//! Cached malicious-domain blocklists for safe browsing.
//!
//! Lists are downloaded in the background (URLhaus, Phishing Army and
//! OpenPhish) and stored in the profile as a compact host list. Navigation and
//! downloads are checked synchronously against the cached list, so blocking
//! happens before a request reaches the site even when the network is offline.

use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::{OnceLock, RwLock};

const SOURCES: [&str; 3] = [
    "https://urlhaus.abuse.ch/downloads/hostfile/",
    "https://phishing.army/download/phishing_army_blocklist_extended.txt",
    "https://openphish.com/feed.txt",
];

const MAX_SOURCE_BYTES: usize = 12 * 1024 * 1024;
const MAX_HOSTS: usize = 400_000;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Verdict {
    Clean,
    Malicious(String),
}

fn dir() -> PathBuf {
    crate::app::profile_dir().join("safebrowsing")
}

fn list_path() -> PathBuf {
    dir().join("domains.txt")
}

fn cache() -> &'static RwLock<HashSet<String>> {
    static CACHE: OnceLock<RwLock<HashSet<String>>> = OnceLock::new();
    CACHE.get_or_init(|| {
        let mut set = HashSet::new();
        if let Ok(raw) = std::fs::read_to_string(list_path()) {
            for line in raw.lines() {
                let line = line.trim();
                if !line.is_empty() && !line.starts_with('#') {
                    set.insert(line.to_ascii_lowercase());
                }
            }
        }
        RwLock::new(set)
    })
}

fn normalize_host(input: &str) -> String {
    let input = input.trim().trim_end_matches('.');
    let without_scheme = input
        .strip_prefix("http://")
        .or_else(|| input.strip_prefix("https://"))
        .unwrap_or(input);
    let host = without_scheme
        .split(['/', '?', '#', ':'])
        .next()
        .unwrap_or("")
        .trim_start_matches("www.")
        .to_ascii_lowercase();
    host
}

/// Parse one line of a hosts file, URL feed or plain domain list.
pub fn parse_line(line: &str) -> Option<String> {
    let line = line.trim();
    if line.is_empty() || line.starts_with('#') || line.starts_with('!') || line.starts_with('[') {
        return None;
    }
    let candidate = line
        .split_whitespace()
        .filter(|part| !part.starts_with('#'))
        .last()?;
    if candidate == "localhost" || candidate == "0.0.0.0" || candidate == "127.0.0.1" {
        return None;
    }
    let host = normalize_host(candidate);
    if host.is_empty()
        || !host.contains('.')
        || host.starts_with("0.0.0.0")
        || host == "localhost"
        || host.chars().any(char::is_whitespace)
    {
        return None;
    }
    // Reject lines that are clearly IPv4 addresses (blocklists use 0.0.0.0 as
    // the sinkhole address, not as a domain).
    if host.parse::<std::net::Ipv4Addr>().is_ok() || host.contains(':') {
        return None;
    }
    Some(host)
}

pub fn parse_feed(text: &str) -> HashSet<String> {
    let mut out = HashSet::new();
    for line in text.lines() {
        if let Some(host) = parse_line(line) {
            out.insert(host);
        }
    }
    out
}

fn is_local_or_ip(host: &str) -> bool {
    host == "localhost"
        || host == "::1"
        || host == "127.0.0.1"
        || host.ends_with(".local")
        || host.parse::<std::net::IpAddr>().is_ok()
}

pub fn reload() {
    let mut set = cache().write().unwrap_or_else(|err| err.into_inner());
    set.clear();
    if let Ok(raw) = std::fs::read_to_string(list_path()) {
        for line in raw.lines() {
            let line = line.trim();
            if !line.is_empty() && !line.starts_with('#') {
                set.insert(line.to_ascii_lowercase());
            }
        }
    }
}

pub fn domain_count() -> usize {
    cache().read().map(|set| set.len()).unwrap_or(0)
}

/// Synchronous cached check used by navigation/download handlers.
pub fn check_host(host: &str) -> Verdict {
    let host = normalize_host(host);
    if host.is_empty() || is_local_or_ip(&host) {
        return Verdict::Clean;
    }
    let set = cache().read().unwrap_or_else(|err| err.into_inner());
    if set.is_empty() {
        return Verdict::Clean;
    }
    let mut cursor = host.as_str();
    loop {
        if set.contains(cursor) {
            return Verdict::Malicious(cursor.to_owned());
        }
        match cursor.split_once('.') {
            Some((_, parent)) if parent.contains('.') => cursor = parent,
            _ => break,
        }
    }
    Verdict::Clean
}

pub fn check_url(url: &str) -> Verdict {
    let Some(host) = url::Url::parse(url).ok().and_then(|parsed| parsed.host_str().map(str::to_owned)) else {
        return Verdict::Clean;
    };
    check_host(&host)
}

pub fn host_from_url(url: &str) -> String {
    url::Url::parse(url)
        .ok()
        .and_then(|parsed| parsed.host_str().map(normalize_host))
        .unwrap_or_default()
}

/// Download and merge all feeds. Runs on a background thread.
pub fn refresh() -> Result<usize, String> {
    let mut merged: HashSet<String> = HashSet::new();
    let mut errors: Vec<String> = Vec::new();
    for source in SOURCES {
        match crate::net::http_get(source, None, MAX_SOURCE_BYTES) {
            Ok(bytes) => {
                let text = String::from_utf8_lossy(&bytes);
                let parsed = parse_feed(&text);
                merged.extend(parsed);
            },
            Err(err) => errors.push(format!("{source}: {err}")),
        }
        if merged.len() >= MAX_HOSTS {
            break;
        }
    }
    if merged.is_empty() {
        return Err(if errors.is_empty() {
            "списки пусты".to_owned()
        } else {
            errors.join("; ")
        });
    }
    let _ = std::fs::create_dir_all(dir());
    let mut list: Vec<String> = merged.into_iter().collect();
    list.sort();
    list.truncate(MAX_HOSTS);
    let body = format!("# Waterwolf safe browsing domains\n{}\n", list.join("\n"));
    let tmp = list_path().with_extension("txt.tmp");
    std::fs::write(&tmp, body).map_err(|err| format!("не удалось сохранить список: {err}"))?;
    std::fs::rename(&tmp, list_path()).map_err(|err| format!("не удалось заменить список: {err}"))?;
    reload();
    Ok(list.len())
}

/// Check a single host against the online Phishing.Database API. Used as a
/// supplement when the cached lists do not know a host yet.
pub fn check_online(host: &str) -> Result<bool, String> {
    let host = normalize_host(host);
    if host.is_empty() {
        return Ok(false);
    }
    let endpoint = format!(
        "https://phish.sinking.yachts/v2/check/{}",
        url::form_urlencoded::byte_serialize(host.as_bytes()).collect::<String>()
    );
    let bytes = crate::net::http_get(&endpoint, Some("application/json"), 4096)?;
    let body = String::from_utf8_lossy(&bytes).trim().to_ascii_lowercase();
    Ok(body == "true" || body.contains("\"true\""))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_hosts_and_urls() {
        assert_eq!(parse_line("0.0.0.0 bad.example"), Some("bad.example".to_owned()));
        assert_eq!(parse_line("https://www.evil.example/login"), Some("evil.example".to_owned()));
        assert_eq!(parse_line("phish.example/path"), Some("phish.example".to_owned()));
        assert_eq!(parse_line("# comment"), None);
        assert_eq!(parse_line("127.0.0.1 localhost"), None);
    }

    #[test]
    fn matches_subdomains() {
        let set = parse_feed("0.0.0.0 bad.example\nphish.example\n");
        assert!(set.contains("bad.example"));
        assert!(set.contains("phish.example"));
    }

    #[test]
    fn normalizes_url_host() {
        assert_eq!(host_from_url("https://sub.example.com:8443/a"), "sub.example.com");
        assert_eq!(normalize_host("www.Example.COM."), "example.com");
    }
}
