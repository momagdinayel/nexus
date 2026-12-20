//! "Is there a newer version?" It only LOOKS: one request to the repository's public
//! releases page, no personal data sent, and it never downloads or installs anything. It is
//! never done on its own: the app calls it only when the user presses the button.

use crate::settings::UpdateChannel;
use serde::Serialize;

/// Fixed in the program, never taken from the interface.
pub const RELEASES_LIST_API: &str = "https://api.github.com/repos/momagdinayel/nexus/releases?per_page=100";
pub const RELEASES_PAGE: &str = "https://github.com/momagdinayel/nexus/releases/latest";

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct UpdateInfo {
    pub current: String,
    pub latest: Option<String>,
    pub newer: bool,
    /// The offered version is a beta (a test version). Only ever true together with `newer`.
    pub is_beta: bool,
    /// The reply was readable but holds no final release (stable channel with betas only).
    pub no_stable: bool,
    /// Always the fixed releases page, never a link taken from the reply.
    pub page: &'static str,
    pub message: String,
}

/// "v0.1.0-beta.2" -> ([0,1,0], Some("beta.2")). Anything unparsable -> None.
pub fn parse_version(s: &str) -> Option<(Vec<u64>, Option<String>)> {
    let s = s.trim().trim_start_matches(['v', 'V']);
    if s.is_empty() || s.len() > 64 {
        return None;
    }
    let (core, pre) = match s.split_once('-') {
        Some((c, p)) => (c, Some(p.to_string())),
        None => (s, None),
    };
    let nums: Option<Vec<u64>> = core.split('.').map(|p| p.parse::<u64>().ok()).collect();
    let nums = nums?;
    if nums.is_empty() || nums.len() > 4 {
        return None;
    }
    Some((nums, pre))
}

/// Is `latest` newer than `current`? A release beats its own pre-releases (0.2.0 > 0.2.0-beta.3);
/// pre-releases compare number by number; anything that cannot be understood is "not newer",
/// never a false alarm.
pub fn is_newer(current: &str, latest: &str) -> bool {
    let (Some((cn, cp)), Some((ln, lp))) = (parse_version(current), parse_version(latest)) else { return false };
    let pad = |v: &Vec<u64>| {
        let mut v = v.clone();
        v.resize(4, 0);
        v
    };
    match pad(&ln).cmp(&pad(&cn)) {
        std::cmp::Ordering::Greater => true,
        std::cmp::Ordering::Less => false,
        std::cmp::Ordering::Equal => match (cp, lp) {
            (Some(_), None) => true, // current is a pre-release, latest is the real release
            (None, _) => false,
            (Some(c), Some(l)) => pre_cmp(&l, &c) == std::cmp::Ordering::Greater,
        },
    }
}

fn pre_cmp(a: &str, b: &str) -> std::cmp::Ordering {
    let key = |s: &str| -> Vec<(u8, u64, String)> {
        s.split(['.', '-'])
            .map(|p| match p.parse::<u64>() {
                Ok(n) => (0, n, String::new()),
                Err(_) => (1, 0, p.to_lowercase()),
            })
            .collect()
    };
    key(a).cmp(&key(b))
}

/// A tag with a suffix ("v0.6.0-beta.1", "1.0.0-rc.1") is a pre-release.
pub fn is_beta_tag(tag: &str) -> bool {
    parse_version(tag).is_some_and(|(_, pre)| pre.is_some())
}

fn cmp_versions(a: &str, b: &str) -> std::cmp::Ordering {
    if is_newer(a, b) {
        std::cmp::Ordering::Less
    } else if is_newer(b, a) {
        std::cmp::Ordering::Greater
    } else {
        std::cmp::Ordering::Equal
    }
}

/// Every public, readable release in a reply (a list, or one release object), as (tag, is_beta).
fn candidates(body: &str) -> Vec<(String, bool)> {
    let Ok(v) = serde_json::from_str::<serde_json::Value>(body) else { return Vec::new() };
    let items: Vec<&serde_json::Value> = match &v {
        serde_json::Value::Array(a) => a.iter().collect(),
        o @ serde_json::Value::Object(_) => vec![o],
        _ => Vec::new(),
    };
    items
        .into_iter()
        .filter(|r| r.get("draft").and_then(|d| d.as_bool()) != Some(true))
        .filter_map(|r| {
            let tag = r.get("tag_name")?.as_str()?;
            parse_version(tag).filter(|(n, _)| n.len() == 3)?;
            let flagged = r.get("prerelease").and_then(|p| p.as_bool()) == Some(true);
            Some((tag.to_string(), flagged || is_beta_tag(tag)))
        })
        .collect()
}

fn newest(c: &[(String, bool)], channel: UpdateChannel) -> Option<&(String, bool)> {
    c.iter().filter(|(_, beta)| channel == UpdateChannel::Beta || !beta).max_by(|a, b| cmp_versions(&a.0, &b.0))
}

/// Pure: turn the reply of the releases page into the answer for one channel, so every shape of
/// reply is tested without a network. A draft is never offered; the link is always the fixed page.
pub fn interpret_releases(current: &str, body: &str, channel: UpdateChannel) -> UpdateInfo {
    let c = candidates(body);
    let mk = |latest: Option<String>, newer: bool, is_beta: bool, message: String| UpdateInfo {
        current: current.into(),
        latest,
        newer,
        is_beta,
        no_stable: false,
        page: RELEASES_PAGE,
        message,
    };
    if c.is_empty() {
        return mk(None, false, false, "Could not read the latest version. Try again later, or open the releases page.".into());
    }
    match newest(&c, channel) {
        Some((t, beta)) if is_newer(current, t) => mk(Some(t.clone()), true, *beta, format!("A newer version is available: {t}. You have {current}.")),
        Some((t, _)) => mk(Some(t.clone()), false, false, format!("You have the latest version ({current}).")),
        None => UpdateInfo {
            no_stable: true,
            ..mk(None, false, false, format!("No stable release is available yet. You have {current}. Switch to “include betas” to see test versions."))
        },
    }
}

/// The answer for a single release reply, as the program used to ask: betas included.
pub fn interpret(current: &str, body: &str) -> UpdateInfo {
    interpret_releases(current, body, UpdateChannel::Beta)
}

/// Which tag "Install update" may install: the newest one of the channel, newer than this build,
/// and, when the page names the version it showed the user, exactly that one.
pub fn install_target(current: &str, body: &str, channel: UpdateChannel, expected: Option<&str>) -> Result<String, String> {
    let u = interpret_releases(current, body, channel);
    let Some(tag) = u.latest.filter(|_| u.newer) else {
        return Err(if u.message.starts_with("You have") { "You already have the newest version.".into() } else { u.message });
    };
    if let Some(e) = expected {
        if e != tag {
            return Err(format!("A different version is now the newest ({tag}). Check for updates again."));
        }
    }
    Ok(tag)
}

/// Does the signed list say exactly the version the user chose? A mistake in a release (the wrong list
/// copied in) must never install another version, and a beta must never install on the stable channel.
pub fn manifest_matches_tag(manifest_version: &str, tag: &str, channel: UpdateChannel) -> bool {
    let want = tag.trim_start_matches(['v', 'V']);
    !manifest_version.is_empty() && manifest_version == want && (channel == UpdateChannel::Beta || !is_beta_tag(want))
}

/// The signed update list of ONE release. Built only from a tag that parses as a version and holds
/// nothing but letters, digits, dots and dashes, so a tag can never add a path, query or host.
pub fn release_manifest_url(tag: &str) -> Option<String> {
    parse_version(tag)?;
    if tag.is_empty() || !tag.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-') {
        return None;
    }
    Some(format!("https://github.com/momagdinayel/nexus/releases/download/{tag}/latest.json"))
}

/// One GET with short time limits and a size cap. Never fails loudly: any problem becomes a
/// plain message (no connection, a private repository, rate limited).
pub fn check_for_update(current: &str, channel: UpdateChannel) -> UpdateInfo {
    let fail =
        |m: &str| UpdateInfo { current: current.into(), latest: None, newer: false, is_beta: false, no_stable: false, page: RELEASES_PAGE, message: m.into() };
    match fetch_releases() {
        Ok(body) => interpret_releases(current, &body, channel),
        Err(true) => fail("Could not check: the releases page is private or not reachable from here."),
        Err(false) => fail("Could not check for updates. Are you online?"),
    }
}

/// The releases reply. `Err(true)` = the page said no (private / rate limited), `Err(false)` = no connection.
pub fn fetch_releases() -> Result<String, bool> {
    let agent = ureq::AgentBuilder::new()
        .timeout_connect(std::time::Duration::from_secs(6))
        .timeout(std::time::Duration::from_secs(10))
        .redirects(0)
        .https_only(true)
        .build();
    match agent.get(RELEASES_LIST_API).set("Accept", "application/vnd.github+json").set("User-Agent", "NEXUS-update-check").call() {
        Ok(r) => {
            use std::io::Read;
            let mut body = String::new();
            let _ = r.into_reader().take(3 * 1024 * 1024).read_to_string(&mut body);
            Ok(body)
        }
        Err(ureq::Error::Status(404, _)) | Err(ureq::Error::Status(403, _)) => Err(true),
        Err(_) => Err(false),
    }
}

/// How to open the (fixed) releases page in the default browser. Never takes a URL from outside.
/// Windows uses `rundll32 url.dll,FileProtocolHandler`, which opens a URL without a shell.
pub fn open_releases_command(os: &str) -> crate::hub::OpenCommand {
    let cmd = |program: &str, args: &[&str]| crate::hub::OpenCommand {
        program: program.into(),
        args: args.iter().map(|a| a.to_string()).chain(std::iter::once(RELEASES_PAGE.to_string())).collect(),
    };
    match os {
        "macos" => cmd("open", &[]),
        "windows" => cmd("rundll32", &["url.dll,FileProtocolHandler"]),
        _ => cmd("xdg-open", &[]),
    }
}
