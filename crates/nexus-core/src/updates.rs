//! "Is there a newer version?" It only LOOKS: one request to the repository's public
//! releases page, no personal data sent, and it never downloads or installs anything. It is
//! never done on its own: the app calls it only when the user presses the button.

use serde::Serialize;

/// Fixed in the program, never taken from the interface.
pub const LATEST_RELEASE_API: &str = "https://api.github.com/repos/momagdinayel/nexus/releases/latest";
pub const RELEASES_PAGE: &str = "https://github.com/momagdinayel/nexus/releases/latest";

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct UpdateInfo {
    pub current: String,
    pub latest: Option<String>,
    pub newer: bool,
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
            (Some(_), None) => true,  // current is a pre-release, latest is the real release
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

/// Pure: turn the response body into the answer, so every shape of reply is tested without a network.
pub fn interpret(current: &str, body: &str) -> UpdateInfo {
    let tag = serde_json::from_str::<serde_json::Value>(body)
        .ok()
        .and_then(|v| v.get("tag_name").and_then(|t| t.as_str()).map(|s| s.to_string()))
        .filter(|t| parse_version(t).is_some());
    match tag {
        Some(t) if is_newer(current, &t) => UpdateInfo {
            current: current.into(),
            newer: true,
            message: format!("A newer version is available: {t}. You have {current}."),
            latest: Some(t),
            page: RELEASES_PAGE,
        },
        Some(t) => UpdateInfo {
            current: current.into(),
            newer: false,
            message: format!("You have the latest version ({current})."),
            latest: Some(t),
            page: RELEASES_PAGE,
        },
        None => UpdateInfo {
            current: current.into(),
            latest: None,
            newer: false,
            page: RELEASES_PAGE,
            message: "Could not read the latest version. Try again later, or open the releases page.".into(),
        },
    }
}

/// One GET with short time limits and a size cap. Never fails loudly: any problem becomes a
/// plain message (no connection, a private repository, rate limited).
pub fn check_for_update(current: &str) -> UpdateInfo {
    let agent = ureq::AgentBuilder::new()
        .timeout_connect(std::time::Duration::from_secs(6))
        .timeout(std::time::Duration::from_secs(10))
        .redirects(0)
        .https_only(true)
        .build();
    let resp = agent
        .get(LATEST_RELEASE_API)
        .set("Accept", "application/vnd.github+json")
        .set("User-Agent", "NEXUS-update-check")
        .call();
    match resp {
        Ok(r) => {
            use std::io::Read;
            let mut body = String::new();
            let _ = r.into_reader().take(256 * 1024).read_to_string(&mut body);
            interpret(current, &body)
        }
        Err(ureq::Error::Status(404, _)) | Err(ureq::Error::Status(403, _)) => UpdateInfo {
            current: current.into(),
            latest: None,
            newer: false,
            page: RELEASES_PAGE,
            message: "Could not check: the releases page is private or not reachable from here.".into(),
        },
        Err(_) => UpdateInfo {
            current: current.into(),
            latest: None,
            newer: false,
            page: RELEASES_PAGE,
            message: "Could not check for updates. Are you online?".into(),
        },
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
