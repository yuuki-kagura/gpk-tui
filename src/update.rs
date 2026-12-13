//! Background check for a newer release on GitHub.
//!
//! The check runs on a detached thread at startup and never blocks the UI:
//! it tries both repository slugs the project has been published under and
//! reports the newest release whose version is greater than the running
//! one. Set `GPK_TUI_NO_UPDATE_CHECK=1` to disable it entirely.

use std::cmp::Ordering;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, channel};
use std::thread;

#[derive(Clone, Debug, PartialEq)]
pub struct ReleaseAsset {
    pub name: String,
    pub url: String,
    pub size: u64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct UpdateInfo {
    /// Version without the leading `v` (e.g. `1.2.3`).
    pub version: String,
    /// Full tag name (e.g. `v1.2.3`).
    pub tag: String,
    /// Release notes body (Markdown), as published on GitHub.
    pub body: String,
    /// HTML URL of the GitHub release page.
    pub url: String,
    /// Downloadable files attached to the release.
    pub assets: Vec<ReleaseAsset>,
}

pub const REPO_CANDIDATES: [&str; 2] = ["yuuki-kagura/gpk-tui", "tachibana-shin/gpk-tui"];

pub fn spawn_update_check() -> Receiver<Option<UpdateInfo>> {
    let (tx, rx) = channel();
    thread::spawn(move || {
        let _ = tx.send(check_latest());
    });
    rx
}

pub fn check_latest() -> Option<UpdateInfo> {
    if std::env::var_os("GPK_TUI_NO_UPDATE_CHECK").is_some() {
        return None;
    }
    let current = env!("CARGO_PKG_VERSION");
    let mut best: Option<UpdateInfo> = None;
    for slug in REPO_CANDIDATES {
        if let Some(info) = fetch_latest(slug)
            && is_newer(&info.version, current)
        {
            let replace = match &best {
                None => true,
                Some(existing) => {
                    compare_versions(&info.version, &existing.version) == Ordering::Greater
                }
            };
            if replace {
                best = Some(info);
            }
        }
    }
    best
}

fn fetch_latest(slug: &str) -> Option<UpdateInfo> {
    let url = format!("https://api.github.com/repos/{slug}/releases/latest");
    let mut response = ureq::get(&url)
        .header("User-Agent", "gpk-tui")
        .header("Accept", "application/vnd.github+json")
        .call()
        .ok()?;
    let body = response.body_mut().read_to_string().ok()?;
    parse_release_json(&body)
}

/// Parse a GitHub `releases/latest` JSON payload into `UpdateInfo`.
pub fn parse_release_json(body: &str) -> Option<UpdateInfo> {
    let value: serde_json::Value = serde_json::from_str(body).ok()?;
    let tag = value.get("tag_name")?.as_str()?.to_string();
    let version = tag.trim_start_matches('v').to_string();
    let assets = value
        .get("assets")
        .and_then(|a| a.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|a| {
                    Some(ReleaseAsset {
                        name: a.get("name")?.as_str()?.to_string(),
                        url: a.get("browser_download_url")?.as_str()?.to_string(),
                        size: a.get("size").and_then(|s| s.as_u64()).unwrap_or(0),
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    Some(UpdateInfo {
        version,
        tag,
        body: value
            .get("body")
            .and_then(|b| b.as_str())
            .unwrap_or_default()
            .to_string(),
        url: value
            .get("html_url")
            .and_then(|u| u.as_str())
            .unwrap_or_default()
            .to_string(),
        assets,
    })
}

/// Platform key used in release asset names, e.g. `windows-x64`,
/// `linux-arm64`, `android-arm`. `None` on platforms without a
/// self-updatable binary (iOS builds are static libraries only).
pub fn current_platform_key() -> Option<&'static str> {
    let os = if cfg!(target_os = "windows") {
        "windows"
    } else if cfg!(target_os = "macos") {
        "macos"
    } else if cfg!(target_os = "linux") {
        "linux"
    } else if cfg!(target_os = "android") {
        "android"
    } else {
        return None;
    };
    let arch = if cfg!(target_arch = "x86_64") {
        "x64"
    } else if cfg!(target_arch = "aarch64") {
        "arm64"
    } else if cfg!(target_arch = "x86") {
        "x86"
    } else if cfg!(target_arch = "arm") {
        "arm"
    } else {
        return None;
    };
    // Leak is bounded (one-time, tiny) and keeps a `&'static str` API.
    Some(Box::leak(format!("{os}-{arch}").into_boxed_str()))
}

/// Pick the raw-binary asset for `platform` (not an archive): release
/// assets are named `gpk-tui-<tag>-<platform>[.exe]`.
pub fn select_asset_for<'a>(info: &'a UpdateInfo, platform: &str) -> Option<&'a ReleaseAsset> {
    let ext = if platform.starts_with("windows") {
        ".exe"
    } else {
        ""
    };
    let wanted = [
        format!("gpk-tui-{}-{platform}{ext}", info.tag),
        format!("gpk-tui-{}-{platform}{ext}", info.version),
    ];
    if let Some(asset) = info.assets.iter().find(|a| wanted.contains(&a.name)) {
        return Some(asset);
    }
    // Fallback: any non-archive asset mentioning the platform.
    info.assets.iter().find(|a| {
        a.name.contains(platform)
            && !a.name.ends_with(".zip")
            && !a.name.ends_with(".tar.gz")
            && !a.name.ends_with(".a")
    })
}

pub fn select_asset(info: &UpdateInfo) -> Option<&ReleaseAsset> {
    select_asset_for(info, current_platform_key()?)
}

/// Download `url` to `dest` on a background thread.
pub fn spawn_download(url: String, dest: PathBuf) -> Receiver<Result<PathBuf, String>> {
    let (tx, rx) = channel();
    thread::spawn(move || {
        let result = (|| -> Result<PathBuf, String> {
            let mut response = ureq::get(&url)
                .header("User-Agent", "gpk-tui")
                .call()
                .map_err(|e| e.to_string())?;
            let bytes = response
                .body_mut()
                .read_to_vec()
                .map_err(|e| e.to_string())?;
            std::fs::write(&dest, &bytes).map_err(|e| e.to_string())?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let _ = std::fs::set_permissions(&dest, std::fs::Permissions::from_mode(0o755));
            }
            Ok(dest.clone())
        })();
        let _ = tx.send(result);
    });
    rx
}

/// Replace the running executable with the downloaded binary. On Windows
/// the running image is first renamed aside (it cannot be overwritten),
/// then deleted on a best-effort basis after the swap.
pub fn install_binary(downloaded: &Path) -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let dir = exe.parent().ok_or("executable has no parent directory")?;
    let staging = dir.join(format!(".gpk-tui-update-{}.tmp", std::process::id()));
    std::fs::copy(downloaded, &staging).map_err(|e| e.to_string())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&staging, std::fs::Permissions::from_mode(0o755));
    }
    #[cfg(windows)]
    {
        let backup = dir.join(format!(".gpk-tui-old-{}.exe", std::process::id()));
        std::fs::rename(&exe, &backup).map_err(|e| {
            let _ = std::fs::remove_file(&staging);
            e.to_string()
        })?;
        match std::fs::rename(&staging, &exe) {
            Ok(()) => {
                let _ = std::fs::remove_file(&backup);
                Ok(())
            }
            Err(e) => {
                let _ = std::fs::rename(&backup, &exe);
                Err(e.to_string())
            }
        }
    }
    #[cfg(not(windows))]
    {
        std::fs::rename(&staging, &exe).map_err(|e| e.to_string())
    }
}

pub fn is_newer(candidate: &str, current: &str) -> bool {
    compare_versions(candidate, current) == Ordering::Greater
}

/// Compare dotted numeric versions (`1.10.0 > 1.9.9`), ignoring a leading
/// `v`. A version with a `-prerelease` suffix sorts before the plain one.
pub fn compare_versions(a: &str, b: &str) -> Ordering {
    fn parse(v: &str) -> (Vec<u64>, Option<String>) {
        let v = v.trim_start_matches('v');
        let (core, pre) = match v.split_once('-') {
            Some((core, pre)) => (core, Some(pre.to_string())),
            None => (v, None),
        };
        let nums = core
            .split('.')
            .map(|part| {
                let digits: String = part.chars().take_while(|c| c.is_ascii_digit()).collect();
                digits.parse::<u64>().unwrap_or(0)
            })
            .collect();
        (nums, pre)
    }
    let (an, apre) = parse(a);
    let (bn, bpre) = parse(b);
    for i in 0..an.len().max(bn.len()) {
        let ord = an
            .get(i)
            .copied()
            .unwrap_or(0)
            .cmp(&bn.get(i).copied().unwrap_or(0));
        if ord != Ordering::Equal {
            return ord;
        }
    }
    match (apre, bpre) {
        (None, None) => Ordering::Equal,
        (None, Some(_)) => Ordering::Greater,
        (Some(_), None) => Ordering::Less,
        (Some(x), Some(y)) => x.cmp(&y),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn asset(name: &str) -> ReleaseAsset {
        ReleaseAsset {
            name: name.to_string(),
            url: format!("https://example.invalid/{name}"),
            size: 1,
        }
    }

    #[test]
    fn parses_release_json_with_assets() {
        let json = r#"{"tag_name":"v1.2.3","body":"notes","html_url":"https://example.invalid/r",
            "assets":[{"name":"gpk-tui-v1.2.3-linux-x64","browser_download_url":"https://example.invalid/dl","size":42}]}"#;
        let info = parse_release_json(json).expect("parse");
        assert_eq!(info.version, "1.2.3");
        assert_eq!(info.assets.len(), 1);
        assert_eq!(info.assets[0].size, 42);
    }

    #[test]
    fn selects_raw_binary_asset_not_archive() {
        let info = UpdateInfo {
            version: "1.2.3".into(),
            tag: "v1.2.3".into(),
            body: String::new(),
            url: String::new(),
            assets: vec![
                asset("gpk-tui-v1.2.3-linux-x64.tar.gz"),
                asset("gpk-tui-v1.2.3-linux-x64"),
                asset("gpk-tui-v1.2.3-windows-x64.exe"),
                asset("gpk-tui-v1.2.3-windows-x64.zip"),
            ],
        };
        assert_eq!(
            select_asset_for(&info, "linux-x64").map(|a| a.name.as_str()),
            Some("gpk-tui-v1.2.3-linux-x64")
        );
        assert_eq!(
            select_asset_for(&info, "windows-x64").map(|a| a.name.as_str()),
            Some("gpk-tui-v1.2.3-windows-x64.exe")
        );
        assert!(select_asset_for(&info, "macos-arm64").is_none());
    }

    #[test]
    fn version_comparison_is_numeric_and_prerelease_aware() {
        assert_eq!(compare_versions("1.10.0", "1.9.9"), Ordering::Greater);
        assert_eq!(compare_versions("v2.0.0", "1.99.99"), Ordering::Greater);
        assert_eq!(compare_versions("1.2.3", "1.2.3"), Ordering::Equal);
        assert_eq!(compare_versions("1.2", "1.2.0"), Ordering::Equal);
        assert_eq!(compare_versions("1.0.0-alpha", "1.0.0"), Ordering::Less);
        assert_eq!(compare_versions("1.0.0", "1.0.0-rc.1"), Ordering::Greater);
        assert_eq!(compare_versions("0.1.0", "1.0.0"), Ordering::Less);
        assert!(is_newer("0.2.0", "0.1.9"));
        assert!(!is_newer("0.1.0", "0.1.0"));
        assert!(!is_newer("0.0.9", "0.1.0"));
    }
}
