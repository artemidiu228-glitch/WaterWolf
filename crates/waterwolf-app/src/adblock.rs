//! Network-level ad and tracker blocking for WebView2 pages.
//!
//! The domain list in `adblock_domains.txt` is derived from EasyList and
//! EasyPrivacy (https://easylist.to/, CC BY-SA 3.0 / GPLv3) plus additional
//! ad-network and analytics domains. Requests to listed hosts are cancelled
//! by answering them with an empty 403 response; top-level document
//! navigations are never blocked, so opening a site directly still works.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicUsize, Ordering};

const BLOCKED_DOMAINS: &str = include_str!("adblock_domains.txt");

static BLOCKED_TOTAL: AtomicUsize = AtomicUsize::new(0);

pub fn record_blocked() {
    BLOCKED_TOTAL.fetch_add(1, Ordering::Relaxed);
}

pub fn blocked_total() -> usize {
    BLOCKED_TOTAL.load(Ordering::Relaxed)
}

/// First-party endpoints that serve ads or tracking pixels on large sites
/// whose main domains must stay reachable.
const FIRST_PARTY_PATH_BLOCKS: &[(&str, &[&str])] = &[
    (
        "youtube.com",
        &[
            "/pagead/",
            "/ptracking",
            "/api/stats/ads",
            "/get_midroll_info",
        ],
    ),
    ("google.com", &["/pagead/", "/adsense/"]),
    ("facebook.com", &["/tr", "/tr/"]),
    ("vk.com", &["/rtrg"]),
    ("tiktok.com", &["/api/v1/insight/"]),
];

fn domains() -> &'static [&'static str] {
    static DOMAINS: OnceLock<Vec<&'static str>> = OnceLock::new();
    DOMAINS.get_or_init(|| {
        let mut list: Vec<&'static str> = BLOCKED_DOMAINS
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty() && !line.starts_with('#'))
            .collect();
        list.sort_unstable();
        list.dedup();
        list
    })
}

pub fn domain_count() -> usize {
    domains().len()
}

fn host_matches(host: &str, domain: &str) -> bool {
    host == domain
        || (host.len() > domain.len()
            && host.ends_with(domain)
            && host.as_bytes()[host.len() - domain.len() - 1] == b'.')
}

pub fn is_blocked_host(host: &str) -> bool {
    let host = host.trim_end_matches('.').to_ascii_lowercase();
    if host.is_empty() {
        return false;
    }
    let list = domains();
    let mut candidate = host.as_str();
    loop {
        if list.binary_search(&candidate).is_ok() {
            return true;
        }
        match candidate.find('.') {
            Some(position) => candidate = &candidate[position + 1..],
            None => break,
        }
    }
    false
}

pub fn is_blocked_url(uri: &str) -> bool {
    let Ok(url) = url::Url::parse(uri) else {
        return false;
    };
    if !matches!(url.scheme(), "http" | "https") {
        return false;
    }
    let Some(host) = url.host_str() else {
        return false;
    };
    let host = host.trim_end_matches('.').to_ascii_lowercase();
    if is_blocked_host(&host) {
        return true;
    }
    let path = url.path().to_ascii_lowercase();
    for (domain, prefixes) in FIRST_PARTY_PATH_BLOCKS {
        if host_matches(&host, domain) && prefixes.iter().any(|prefix| path.starts_with(prefix)) {
            return true;
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blocks_listed_domains_and_subdomains() {
        assert!(is_blocked_url("https://www.google-analytics.com/analytics.js"));
        assert!(is_blocked_url("https://pagead2.googlesyndication.com/pagead/js/adsbygoogle.js"));
        assert!(is_blocked_url("https://ad.doubleclick.net/ddm/ad"));
        assert!(is_blocked_host("sub.doubleclick.net"));
        assert!(is_blocked_host("doubleclick.net"));
    }

    #[test]
    fn allows_regular_sites_and_first_party_pages() {
        assert!(!is_blocked_url("https://www.youtube.com/"));
        assert!(!is_blocked_url("https://www.youtube.com/watch?v=abc"));
        assert!(!is_blocked_url("https://www.youtube.com/s/player/abc/player_ias.vflset/ru_RU/base.js"));
        assert!(!is_blocked_url("https://github.com/"));
        assert!(!is_blocked_url("https://www.roblox.com/"));
        assert!(!is_blocked_url("https://www.tiktok.com/"));
    }

    #[test]
    fn blocks_first_party_ad_paths() {
        assert!(is_blocked_url("https://www.youtube.com/pagead/adview?ai=1"));
        assert!(is_blocked_url("https://www.youtube.com/api/stats/ads?ad=1"));
        assert!(is_blocked_url("https://www.facebook.com/tr/?id=1"));
        assert!(!is_blocked_url("https://www.facebook.com/"));
    }
}
