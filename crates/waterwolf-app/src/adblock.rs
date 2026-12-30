//! Network and cosmetic ad/tracker blocking for WebView2 pages.
//!
//! The built-in domain list in `adblock_domains.txt` is derived from EasyList
//! and EasyPrivacy (https://easylist.to/, CC BY-SA 3.0 / GPLv3) plus additional
//! ad-network and analytics domains. Users can add their own network/cosmetic
//! rules in `adblock_custom.txt`, and refresh the EasyList/EasyPrivacy domains
//! into `adblock_updated.txt`.

use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Mutex, OnceLock, RwLock};

const BLOCKED_DOMAINS: &str = include_str!("adblock_domains.txt");
const FILTER_LIST_HEADER: &str = "# waterwolf-filter-v2";

static BLOCKED_TOTAL: AtomicUsize = AtomicUsize::new(0);

#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
pub fn record_blocked() {
    BLOCKED_TOTAL.fetch_add(1, Ordering::Relaxed);
}

pub fn blocked_total() -> usize {
    BLOCKED_TOTAL.load(Ordering::Relaxed)
}

static BLOCK_LOG_ENABLED: AtomicBool = AtomicBool::new(false);

fn block_log() -> &'static Mutex<VecDeque<String>> {
    static LOG: OnceLock<Mutex<VecDeque<String>>> = OnceLock::new();
    LOG.get_or_init(|| Mutex::new(VecDeque::new()))
}

pub fn set_log_enabled(enabled: bool) {
    BLOCK_LOG_ENABLED.store(enabled, Ordering::Relaxed);
}

#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
pub fn log_blocked(uri: &str) {
    if !BLOCK_LOG_ENABLED.load(Ordering::Relaxed) {
        return;
    }
    if let Ok(mut log) = block_log().lock() {
        log.push_front(uri.to_owned());
        while log.len() > 300 {
            log.pop_back();
        }
    }
}

pub fn log_entries() -> Vec<String> {
    block_log()
        .lock()
        .map(|log| log.iter().cloned().collect())
        .unwrap_or_default()
}

pub fn clear_log() {
    if let Ok(mut log) = block_log().lock() {
        log.clear();
    }
}

/// First-party endpoints that serve ads or tracking pixels on large sites
/// whose main domains must stay reachable.
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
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

/// Safe generic cosmetic selectors hiding common ad placeholders that stay in
/// the markup even when their network requests are blocked.
const GENERIC_COSMETIC: &[&str] = &[
    ".adsbygoogle",
    "ins.adsbygoogle",
    "iframe[id^=\"google_ads_iframe\"]",
    "iframe[src*=\"doubleclick.net\"]",
    "iframe[src*=\"googlesyndication.com\"]",
    "iframe[src*=\"amazon-adsystem.com\"]",
    "iframe[src*=\"adservice.google.com\"]",
    "div[id^=\"ad-banner\"]",
    "div[id^=\"ad_banner\"]",
    "div[id^=\"ad-slot\"]",
    "div[class*=\"ad-banner\"]",
    "div[class*=\"ad_banner\"]",
    "#ad-banner",
    "#ad_banner",
    "#ad-slot",
    "[data-ad-slot]",
    "ytd-companion-slot-renderer",
    "ytd-action-companion-ad-renderer",
    "ytd-promoted-sparkles-web-renderer",
    "ytd-display-ad-renderer",
    "ytd-ad-slot-renderer",
    "#player-ads",
    "#masthead-ad",
    "div[data-testid=\"ad-slot\"]",
];

#[derive(Default)]
struct CustomRules {
    domains: Vec<String>,
    updated_domains: Vec<String>,
    /// Exception domains (`@@||example.com^`) that are never blocked.
    exceptions: Vec<String>,
    updated_exceptions: Vec<String>,
    /// Per-site allowlist from settings.
    allowlist: Vec<String>,
    /// `(host scope, css selector)`; `None` applies to every site.
    cosmetic: Vec<(Option<String>, String)>,
    custom_text: String,
}

fn rules_cell() -> &'static RwLock<CustomRules> {
    static RULES: OnceLock<RwLock<CustomRules>> = OnceLock::new();
    RULES.get_or_init(|| RwLock::new(CustomRules::default()))
}

pub fn custom_rules_path() -> PathBuf {
    crate::app::profile_dir().join("adblock_custom.txt")
}

pub fn updated_domains_path() -> PathBuf {
    crate::app::profile_dir().join("adblock_updated.txt")
}

pub fn updated_exceptions_path() -> PathBuf {
    crate::app::profile_dir().join("adblock_exceptions.txt")
}

pub fn set_allowlist(sites: Vec<String>) {
    let cleaned: Vec<String> = sites
        .into_iter()
        .filter_map(|site| {
            let site = site.trim().trim_start_matches("www.").to_ascii_lowercase();
            if valid_domain(&site) { Some(site) } else { None }
        })
        .collect();
    if let Ok(mut rules) = rules_cell().write() {
        rules.allowlist = cleaned;
    }
}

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
    let custom = rules_cell().read().map(|rules| rules.domains.len() + rules.updated_domains.len()).unwrap_or(0);
    domains().len() + custom
}

fn valid_domain(host: &str) -> bool {
    let host = host.trim().trim_end_matches('.');
    !host.is_empty()
        && host.len() <= 253
        && host.contains('.')
        && host
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'-' | b'_'))
}

fn normalize_domain(input: &str) -> Option<String> {
    let mut value = input.trim().trim_start_matches("||").trim();
    if let Some((head, _)) = value.split_once('^') {
        value = head;
    }
    if let Some((head, _)) = value.split_once('$') {
        value = head;
    }
    if let Some((head, _)) = value.split_once('/') {
        value = head;
    }
    if let Some((head, _)) = value.split_once('|') {
        value = head;
    }
    let value = value.trim_start_matches('.').trim_end_matches('.').to_ascii_lowercase();
    if valid_domain(&value) { Some(value) } else { None }
}

fn parse_custom_rules(text: &str) -> (Vec<String>, Vec<(Option<String>, String)>, Vec<String>) {
    let mut domains = Vec::new();
    let mut cosmetic = Vec::new();
    let mut exceptions = Vec::new();
    for raw in text.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('!') {
            continue;
        }
        if line.starts_with('[') {
            continue;
        }
        if let Some(index) = line.find("##") {
            let scope = line[..index].trim();
            let selector = line[index + 2..].trim();
            if selector.is_empty() || selector.len() > 400 {
                continue;
            }
            if scope.is_empty() {
                cosmetic.push((None, selector.to_owned()));
            } else {
                for part in scope.split(',') {
                    let part = part.trim().trim_start_matches('~');
                    let Some(host) = normalize_domain(part) else {
                        continue;
                    };
                    if part.starts_with('~') {
                        continue;
                    }
                    cosmetic.push((Some(host), selector.to_owned()));
                }
            }
            continue;
        }
        if line.starts_with('#') {
            continue;
        }
        if let Some(rest) = line.strip_prefix("@@") {
            if let Some(domain) = normalize_domain(rest) {
                exceptions.push(domain);
            }
            continue;
        }
        if line.starts_with("||") || line.contains('.') {
            if let Some(domain) = normalize_domain(line) {
                domains.push(domain);
            }
        }
    }
    domains.sort_unstable();
    domains.dedup();
    exceptions.sort_unstable();
    exceptions.dedup();
    (domains, cosmetic, exceptions)
}

/// Reload `adblock_custom.txt` and `adblock_updated.txt` from the profile.
pub fn reload_rules() {
    let custom_text = std::fs::read_to_string(custom_rules_path()).unwrap_or_default();
    let (domains, cosmetic, exceptions) = parse_custom_rules(&custom_text);
    let updated_text = std::fs::read_to_string(updated_domains_path()).unwrap_or_default();
    let mut updated_domains: Vec<String> = if has_filter_header(&updated_text) {
        updated_text.lines().filter_map(normalize_domain).collect()
    } else {
        Vec::new()
    };
    updated_domains.sort_unstable();
    updated_domains.dedup();
    let exceptions_text = std::fs::read_to_string(updated_exceptions_path()).unwrap_or_default();
    let mut updated_exceptions: Vec<String> = if has_filter_header(&exceptions_text) {
        exceptions_text.lines().filter_map(normalize_domain).collect()
    } else {
        Vec::new()
    };
    updated_exceptions.sort_unstable();
    updated_exceptions.dedup();
    if let Ok(mut rules) = rules_cell().write() {
        rules.domains = domains;
        rules.updated_domains = updated_domains;
        rules.exceptions = exceptions;
        rules.updated_exceptions = updated_exceptions;
        rules.cosmetic = cosmetic;
        rules.custom_text = custom_text;
    }
}

pub fn custom_rules_text() -> String {
    rules_cell()
        .read()
        .map(|rules| rules.custom_text.clone())
        .unwrap_or_default()
}

pub fn save_custom_rules(text: &str) -> Result<(), String> {
    let path = custom_rules_path();
    std::fs::write(&path, text).map_err(|err| format!("не удалось сохранить правила: {err}"))?;
    reload_rules();
    Ok(())
}

pub fn custom_rule_counts() -> (usize, usize, usize) {
    rules_cell()
        .read()
        .map(|rules| {
            (
                rules.domains.len(),
                rules.updated_domains.len(),
                rules.cosmetic.len(),
            )
        })
        .unwrap_or((0, 0, 0))
}

#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
fn host_matches(host: &str, domain: &str) -> bool {
    host == domain
        || (host.len() > domain.len()
            && host.ends_with(domain)
            && host.as_bytes()[host.len() - domain.len() - 1] == b'.')
}

#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
pub fn is_blocked_host(host: &str) -> bool {
    let host = host.trim_end_matches('.').to_ascii_lowercase();
    if host.is_empty() {
        return false;
    }
    if let Ok(rules) = rules_cell().read() {
        let matches_any = |list: &[String]| {
            list.iter().any(|domain| host_matches(&host, domain))
        };
        if matches_any(&rules.allowlist) || matches_any(&rules.exceptions) || matches_any(&rules.updated_exceptions) {
            return false;
        }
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
    if let Ok(rules) = rules_cell().read() {
        for list in [&rules.domains, &rules.updated_domains] {
            let mut candidate = host.as_str();
            loop {
                if list.binary_search_by(|domain| domain.as_str().cmp(candidate)).is_ok() {
                    return true;
                }
                match candidate.find('.') {
                    Some(position) => candidate = &candidate[position + 1..],
                    None => break,
                }
            }
        }
    }
    false
}

#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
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
    if let Ok(rules) = rules_cell().read() {
        if rules.allowlist.iter().any(|domain| host_matches(&host, domain)) {
            return false;
        }
    }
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

/// All cosmetic rules as a JSON array of `{host, selector}` objects; `host`
/// is null for global rules. The page script matches `location.hostname` at
/// runtime so navigating to another site picks the right rules.
pub fn cosmetic_rules_json() -> String {
    let mut rules: Vec<serde_json::Value> = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for selector in GENERIC_COSMETIC {
        if seen.insert((None::<String>, (*selector).to_owned())) {
            rules.push(serde_json::json!({"host": null, "selector": selector}));
        }
    }
    if let Ok(guard) = rules_cell().read() {
        for (scope, selector) in &guard.cosmetic {
            if seen.insert((scope.clone(), selector.clone())) {
                rules.push(serde_json::json!({"host": scope, "selector": selector}));
            }
        }
    }
    serde_json::to_string(&rules).unwrap_or_else(|_| "[]".to_owned())
}

fn has_filter_header(text: &str) -> bool {
    text.lines().next().map(|line| line.trim() == FILTER_LIST_HEADER).unwrap_or(false)
}

pub fn updated_list_is_current() -> bool {
    let Ok(text) = std::fs::read_to_string(updated_domains_path()) else {
        return false;
    };
    has_filter_header(&text)
}

/// Only whole-domain rules are converted into the domain block list. Rules
/// with a path, query, wildcard or options (for example
/// `||youtube.com/api/stats/ads?` or `||googlevideo.com/videoplayback?$...`)
/// must stay path-specific: stripping them to the host would block the entire
/// site, including its video and API endpoints.
fn pure_rule_domain(rest: &str) -> Option<String> {
    let value = rest.strip_prefix("||").unwrap_or(rest).trim();
    let value = value.strip_suffix('^').unwrap_or(value);
    if value.is_empty()
        || value.contains(|ch: char| {
            matches!(ch, '/' | '?' | '*' | '$' | '=' | '|' | ',' | ':' | ' ' | '\t')
        })
    {
        return None;
    }
    normalize_domain(value)
}

/// Parse EasyList/EasyPrivacy-style rules into sorted domain and exception lists.
pub fn parse_filter_rules(text: &str, out: &mut Vec<String>, exceptions: &mut Vec<String>) {
    for raw in text.lines() {
        let line = raw.trim();
        if line.is_empty()
            || line.starts_with('!')
            || line.starts_with('[')
            || line.starts_with('#')
        {
            continue;
        }
        if let Some(rest) = line.strip_prefix("@@") {
            if let Some(domain) = pure_rule_domain(rest) {
                exceptions.push(domain);
            }
            continue;
        }
        if line.starts_with("||") {
            if let Some(domain) = pure_rule_domain(line) {
                out.push(domain);
            }
        } else if line.starts_with("|http://") || line.starts_with("|https://") {
            let url = line.trim_start_matches('|');
            if let Ok(parsed) = url::Url::parse(url) {
                if parsed.path() == "/" && parsed.query().is_none() && parsed.fragment().is_none() {
                    if let Some(host) = parsed.host_str() {
                        if let Some(domain) = normalize_domain(host) {
                            out.push(domain);
                        }
                    }
                }
            }
        }
    }
}

/// Backwards-compatible helper that only collects blocked domains.
pub fn parse_filter_domains(text: &str, out: &mut Vec<String>) {
    let mut exceptions = Vec::new();
    parse_filter_rules(text, out, &mut exceptions);
}

/// Download EasyList + EasyPrivacy and save their domains to
/// `adblock_updated.txt`. Blocking list is applied immediately.
pub fn update_filter_lists(extra: &[String]) -> Result<usize, String> {
    let mut urls: Vec<String> = vec![
        "https://easylist.to/easylist/easylist.txt".to_owned(),
        "https://easylist.to/easylist/easyprivacy.txt".to_owned(),
    ];
    for url in extra {
        let url = url.trim();
        if url.starts_with("http://") || url.starts_with("https://") {
            urls.push(url.to_owned());
        }
    }
    let mut domains = Vec::new();
    let mut exceptions = Vec::new();
    for url in urls {
        let bytes = crate::net::http_get(&url, None, 16 * 1024 * 1024)?;
        let text = String::from_utf8_lossy(&bytes);
        parse_filter_rules(&text, &mut domains, &mut exceptions);
    }
    domains.sort_unstable();
    domains.dedup();
    exceptions.sort_unstable();
    exceptions.dedup();
    if domains.is_empty() {
        return Err("в загруженных списках не найдено доменов".to_owned());
    }
    let body = format!("{FILTER_LIST_HEADER}\n{}\n", domains.join("\n"));
    let path = updated_domains_path();
    let tmp = path.with_extension("txt.tmp");
    std::fs::write(&tmp, body).map_err(|err| format!("не удалось записать список: {err}"))?;
    std::fs::rename(&tmp, &path).map_err(|err| format!("не удалось сохранить список: {err}"))?;
    let exc_body = format!("{FILTER_LIST_HEADER}\n{}\n", exceptions.join("\n"));
    let exc_path = updated_exceptions_path();
    let exc_tmp = exc_path.with_extension("txt.tmp");
    std::fs::write(&exc_tmp, exc_body).map_err(|err| format!("не удалось записать исключения: {err}"))?;
    std::fs::rename(&exc_tmp, &exc_path).map_err(|err| format!("не удалось сохранить исключения: {err}"))?;
    reload_rules();
    Ok(domains.len())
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
    fn skips_path_and_option_rules_when_building_domain_list() {
        let mut domains = Vec::new();
        let mut exceptions = Vec::new();
        parse_filter_rules(
            "||ads.example.com^\n\
             ||youtube.com/api/stats/ads?\n\
             ||googlevideo.com/videoplayback?$rewrite=blank,domain=example.com\n\
             ||googleusercontent.com/tracker/\n\
             ||tracker.example.org^$third-party\n\
             |https://banner.example.net/ad.js\n\
             |https://cdn.example.com/\n\
             @@||good.example.com^\n\
             @@||youtube.com/get_video_info?$xmlhttprequest\n",
            &mut domains,
            &mut exceptions,
        );
        assert!(domains.contains(&"ads.example.com".to_owned()));
        assert!(domains.contains(&"cdn.example.com".to_owned()));
        assert!(!domains.contains(&"youtube.com".to_owned()));
        assert!(!domains.contains(&"googlevideo.com".to_owned()));
        assert!(!domains.contains(&"googleusercontent.com".to_owned()));
        assert!(!domains.contains(&"tracker.example.org".to_owned()));
        assert!(!domains.contains(&"banner.example.net".to_owned()));
        assert!(exceptions.contains(&"good.example.com".to_owned()));
        assert!(!exceptions.contains(&"youtube.com".to_owned()));
    }

    #[test]
    fn blocks_first_party_ad_paths() {
        assert!(is_blocked_url("https://www.youtube.com/pagead/adview?ai=1"));
        assert!(is_blocked_url("https://www.youtube.com/api/stats/ads?ad=1"));
        assert!(is_blocked_url("https://www.facebook.com/tr/?id=1"));
        assert!(!is_blocked_url("https://www.facebook.com/"));
    }

    #[test]
    fn parses_custom_rules_and_cosmetic_scopes() {
        let text = "! comment\n||ads.example.com^\nexample.com##.banner\n##.global-ad\n@@||ok.example.com^\n";
        let (domains, cosmetic, exceptions) = parse_custom_rules(text);
        assert_eq!(domains, vec!["ads.example.com".to_owned()]);
        assert_eq!(exceptions, vec!["ok.example.com".to_owned()]);
        assert_eq!(cosmetic.len(), 2);
        assert!(cosmetic.iter().any(|(scope, sel)| scope.as_deref() == Some("example.com") && sel == ".banner"));
        assert!(cosmetic.iter().any(|(scope, sel)| scope.is_none() && sel == ".global-ad"));
    }

    #[test]
    fn parses_easylist_domains() {
        let mut out = Vec::new();
        parse_filter_domains(
            "! title\n||ads.example.com^\n||ads-options.example.com^$third-party\n||tracker.example.org/pixel.js\n@@||good.example.com^\n/ads/123\n",
            &mut out,
        );
        assert!(out.contains(&"ads.example.com".to_owned()));
        assert!(!out.contains(&"ads-options.example.com".to_owned()));
        assert!(!out.contains(&"tracker.example.org".to_owned()));
        assert!(!out.contains(&"good.example.com".to_owned()));
    }
}
