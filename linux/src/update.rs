//! Is there a newer release? Asks the project's GitHub releases at most every six hours; never downloads or installs
//! anything, the package manager does that. Wording and flow are shared with Android (docs/design.md, "Update").

use serde::Deserialize;

pub const SOURCE_URL: &str = "https://github.com/justinmdickey/stereo";
const API_URL: &str = "https://api.github.com/repos/justinmdickey/stereo";
/// An automatic check runs at most this often (seconds).
pub const EVERY: i64 = 6 * 3600;

const UNREACHABLE: &str = "Can't reach the update server";

#[derive(Debug, Clone, PartialEq)]
pub struct Release {
    pub version: String,
    pub notes: String,
    /// The release's page.
    pub url: String,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub enum State {
    /// A development build: only the version is shown.
    Disabled,
    #[default]
    Idle,
    Checking,
    UpToDate,
    Available(Release),
    /// The check the user asked for failed.
    Failed(String),
}

impl State {
    pub fn release(&self) -> Option<&Release> {
        match self {
            State::Available(r) => Some(r),
            _ => None,
        }
    }

    /// Second line of "Check for updates".
    pub fn check_line(&self) -> &str {
        match self {
            State::Checking => "Checking…",
            State::UpToDate => "Up to date",
            State::Failed(m) => m,
            _ => "",
        }
    }
}

/// Where to ask, or `None` in a development build (`STEREO_UPDATE_URL` points one at a fake server).
pub fn endpoint() -> Option<String> {
    if cfg!(debug_assertions) {
        std::env::var("STEREO_UPDATE_URL").ok().filter(|u| !u.is_empty())
    } else {
        Some(API_URL.to_string())
    }
}

/// `last` is 0 when the last check found an update, so the next start looks again and the dot is back.
pub fn due(last: i64, now: i64) -> bool {
    last <= 0 || now < last || now - last >= EVERY
}

#[derive(Deserialize)]
struct ApiRelease {
    tag_name: String,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    prerelease: bool,
    #[serde(default)]
    body: Option<String>,
    #[serde(default)]
    assets: Vec<ApiAsset>,
}

#[derive(Deserialize)]
struct ApiAsset {
    name: String,
}

fn parts(v: &str) -> Option<[u64; 3]> {
    let mut it = v.split('.').map(|p| p.parse::<u64>().ok());
    let out = [it.next()??, it.next()??, it.next()??];
    it.next().is_none().then_some(out)
}

/// The desktop app's version is in the package's file name; the tag is the Android version.
fn package_version(asset: &str) -> Option<&str> {
    let v = asset.strip_prefix("stereo-linux-")?.strip_suffix("-x86_64.pkg.tar.zst")?.split('-').next()?;
    parts(v).map(|_| v)
}

/// The highest version newer than `current` that has a desktop package, whatever order the list comes in.
pub fn newest(json: &str, current: &str) -> Result<Option<Release>, String> {
    let list: Vec<ApiRelease> = serde_json::from_str(json).map_err(|_| UNREACHABLE.to_string())?;
    let mut best = parts(current).unwrap_or_default();
    let mut found = None;
    for r in list.iter().filter(|r| !r.draft && !r.prerelease) {
        let Some(v) = r.assets.iter().find_map(|a| package_version(&a.name)) else { continue };
        let n = parts(v).unwrap_or_default();
        if n > best && r.tag_name.chars().all(|c| c.is_ascii_alphanumeric() || ".-_".contains(c)) {
            best = n;
            found = Some(Release { version: v.to_string(), notes: short_notes(r.body.as_deref().unwrap_or(""), 6), url: format!("{SOURCE_URL}/releases/tag/{}", r.tag_name) });
        }
    }
    Ok(found)
}

/// The release notes in short: what stands above the first `---`, no headings or blank lines, at most `lines` lines and 400
/// letters. The same rule as Android.
pub fn short_notes(text: &str, lines: usize) -> String {
    let all: Vec<String> = text
        .lines()
        .map(str::trim)
        .take_while(|l| *l != "---")
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .map(|l| match l.strip_prefix("- ").or_else(|| l.strip_prefix("* ")) {
            Some(rest) => format!("• {}", rest.trim()),
            None => l.to_string(),
        })
        .collect();
    let kept = all.iter().take(lines).cloned().collect::<Vec<_>>().join("\n");
    let cut: String = kept.chars().take(400).collect();
    if cut.chars().count() < kept.chars().count() || all.len() > lines {
        format!("{}…", cut.trim_end())
    } else {
        cut
    }
}

pub async fn check(base: &str, current: &str) -> Result<Option<Release>, String> {
    let http = reqwest::Client::builder()
        .user_agent(concat!("stereo-linux/", env!("CARGO_PKG_VERSION")))
        .timeout(std::time::Duration::from_secs(15))
        .https_only(base.starts_with("https://"))
        .build()
        .map_err(|_| UNREACHABLE.to_string())?;
    let r = http.get(format!("{base}/releases?per_page=30")).header("Accept", "application/vnd.github+json").send().await.map_err(|_| UNREACHABLE.to_string())?;
    match r.status().as_u16() {
        200..=299 => newest(&r.text().await.map_err(|_| UNREACHABLE.to_string())?, current),
        403 | 429 => Err("Too many checks. Try again later".into()),
        code => Err(format!("The update server answered {code}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rel(tag: &str, asset: &str, extra: &str) -> String {
        format!(r#"{{"tag_name":"{tag}","body":"- One","assets":[{{"name":"stereo-9.9.9.apk"}},{{"name":"{asset}"}}]{extra}}}"#)
    }

    #[test]
    fn the_package_name_decides_the_version_not_the_tag_or_the_order() {
        let list = format!(
            "[{},{},{},{}]",
            rel("v0.40.0", "notes.txt", ""),
            rel("v0.37.0", "stereo-linux-0.9.0-1-x86_64.pkg.tar.zst", ""),
            rel("v0.38.0", "stereo-linux-0.30.0-2-x86_64.pkg.tar.zst", ""),
            rel("v0.36.0", "stereo-linux-0.29.1-1-x86_64.pkg.tar.zst", ""),
        );
        let r = newest(&list, "0.29.1").unwrap().unwrap();
        assert_eq!((r.version.as_str(), r.url.as_str(), r.notes.as_str()), ("0.30.0", "https://github.com/justinmdickey/stereo/releases/tag/v0.38.0", "• One"));
        assert_eq!(newest(&list, "0.30.0").unwrap(), None);
    }

    #[test]
    fn drafts_and_prereleases_are_not_offered() {
        let a = "stereo-linux-1.0.0-1-x86_64.pkg.tar.zst";
        let list = format!("[{},{}]", rel("v1", a, r#","draft":true"#), rel("v1", a, r#","prerelease":true"#));
        assert_eq!(newest(&list, "0.29.1").unwrap(), None);
        assert_eq!(newest("[]", "0.29.1").unwrap(), None);
        assert_eq!(newest("<html>", "0.29.1").unwrap_err(), "Can't reach the update server");
    }

    #[test]
    fn automatic_checks_are_six_hours_apart() {
        assert!(due(0, 1_000_000));
        assert!(!due(1_000_000, 1_000_000 + EVERY - 1));
        assert!(due(1_000_000, 1_000_000 + EVERY));
        assert!(due(2_000_000, 1_000_000)); // the clock went back
    }

    #[test]
    fn release_notes_are_cut_to_what_fits() {
        assert_eq!(short_notes("# Stereo 1.0\n\nIntro\n\n- One\n* Two\n\n---\nInstall steps", 6), "Intro\n• One\n• Two");
        assert_eq!(short_notes("- 1\n- 2\n- 3", 2), "• 1\n• 2…");
        assert_eq!(short_notes(&"a".repeat(900), 6).chars().count(), 401);
    }

    #[test]
    fn a_dead_server_says_so() {
        let e = crate::rt::block_with_timeout(check("http://127.0.0.1:9", "0.1.0"), std::time::Duration::from_secs(20)).unwrap();
        assert_eq!(e.unwrap_err(), "Can't reach the update server");
    }
}
