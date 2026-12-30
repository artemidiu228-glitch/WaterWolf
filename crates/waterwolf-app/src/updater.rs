//! GitHub Releases update checker.
//!
//! Compares the running version with the latest published release, exposes the
//! release page and installer asset link, and lets the UI start downloading the
//! installer through the normal downloads pipeline.

use serde::Deserialize;

const LATEST_API: &str = "https://api.github.com/repos/artemidiu228-glitch/WaterWolf/releases/latest";

#[derive(Clone, Debug)]
pub struct UpdateInfo {
    pub version: String,
    pub url: String,
    pub installer_url: Option<String>,
    pub installer_name: Option<String>,
}

#[derive(Deserialize)]
struct ReleaseAsset {
    name: String,
    browser_download_url: String,
}

#[derive(Deserialize)]
struct Release {
    tag_name: String,
    html_url: String,
    #[serde(default)]
    assets: Vec<ReleaseAsset>,
}

pub fn version_parts(version: &str) -> Vec<u64> {
    version
        .trim()
        .trim_start_matches('v')
        .split(|ch: char| !ch.is_ascii_digit())
        .filter(|part| !part.is_empty())
        .filter_map(|part| part.parse::<u64>().ok())
        .collect()
}

/// `true` when `candidate` is strictly newer than `current`.
pub fn is_newer(candidate: &str, current: &str) -> bool {
    let mut a = version_parts(candidate);
    let mut b = version_parts(current);
    let len = a.len().max(b.len());
    a.resize(len, 0);
    b.resize(len, 0);
    a > b
}

pub fn parse_release(raw: &str) -> Result<UpdateInfo, String> {
    let release: Release = serde_json::from_str(raw).map_err(|err| format!("ответ GitHub: {err}"))?;
    let version = release.tag_name.trim().trim_start_matches('v').to_owned();
    let installer = release
        .assets
        .iter()
        .find(|asset| {
            let name = asset.name.to_ascii_lowercase();
            name.ends_with(".exe") && name.contains("setup")
        })
        .or_else(|| {
            release
                .assets
                .iter()
                .find(|asset| asset.name.to_ascii_lowercase().ends_with(".exe"))
        });
    Ok(UpdateInfo {
        version,
        url: release.html_url,
        installer_url: installer.map(|asset| asset.browser_download_url.clone()),
        installer_name: installer.map(|asset| asset.name.clone()),
    })
}

pub fn check_latest() -> Result<Option<UpdateInfo>, String> {
    let bytes = crate::net::http_get(
        LATEST_API,
        Some("application/vnd.github+json"),
        512 * 1024,
    )?;
    let raw = String::from_utf8_lossy(&bytes);
    let info = parse_release(&raw)?;
    if is_newer(&info.version, crate::VERSION) {
        Ok(Some(info))
    } else {
        Ok(None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn version_comparison() {
        assert!(is_newer("0.7.0", "0.6.2"));
        assert!(is_newer("1.0.0", "0.9.9"));
        assert!(is_newer("v0.10.0", "0.9.1"));
        assert!(!is_newer("0.6.2", "0.6.2"));
        assert!(!is_newer("0.6.1", "0.6.2"));
        assert!(is_newer("1.0.0-beta", "0.9.0"));
    }

    #[test]
    fn parses_github_release() {
        let raw = r#"{
            "tag_name": "v0.8.0",
            "html_url": "https://github.com/example/release",
            "body": "notes",
            "assets": [
                {"name": "Waterwolf-Setup-0.8.0.exe", "browser_download_url": "https://example/setup.exe"},
                {"name": "Waterwolf-0.8.0-win64.zip", "browser_download_url": "https://example/zip"}
            ]
        }"#;
        let info = parse_release(raw).unwrap();
        assert_eq!(info.version, "0.8.0");
        assert_eq!(info.url, "https://github.com/example/release");
        assert_eq!(info.installer_url.as_deref(), Some("https://example/setup.exe"));
        assert_eq!(info.installer_name.as_deref(), Some("Waterwolf-Setup-0.8.0.exe"));
    }
}
