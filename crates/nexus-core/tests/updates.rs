#![allow(unused_imports)]

mod common;
use common::Rng;
use nexus_core::*;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

#[test]
fn an_installed_build_is_never_told_to_update_to_its_own_release() {
    // Releases are tagged vX.Y.Z-beta.N and the app reports X.Y.Z, so the same build must not look old.
    for v in ["0.3.4", "1.0.0", "0.10.2"] {
        let tag = format!("v{v}-beta.1");
        assert!(!is_newer(v, &tag), "{v} vs {tag}");
        assert!(!is_newer(v, &format!("v{v}")), "{v} vs v{v}");
    }
    // while the installed 0.3.0 IS correctly told about v0.3.3-beta.1 (the situation the old builds were in)
    assert!(is_newer("0.3.0", "v0.3.3-beta.1"));
}

// ---- 12. update check (no network in tests: only the pure parts)
#[test]
fn version_comparison_handles_betas_releases_and_nonsense() {
    assert!(is_newer("0.1.0-beta.1", "v0.1.0-beta.2"));
    assert!(is_newer("0.1.0-beta.9", "v0.1.0-beta.10"), "numbers compare as numbers");
    assert!(is_newer("0.1.0-beta.3", "0.1.0"), "the release beats its own beta");
    assert!(is_newer("0.1.0", "0.2.0"));
    assert!(is_newer("0.1.9", "0.1.10"));
    assert!(!is_newer("0.2.0", "0.1.0"));
    assert!(!is_newer("0.1.0", "0.1.0"));
    assert!(!is_newer("0.1.0", "0.1.0-beta.5"), "a beta of the same version is not newer than the release");
    for bad in ["", "latest", "v", "1..2", "9".repeat(100).as_str(), "<script>", "1.2.3.4.5"] {
        assert!(!is_newer("0.1.0", bad), "{bad:?} must never raise a false alarm");
        assert!(!is_newer(bad, "0.1.0"));
    }
}

#[test]
fn update_answers_for_every_shape_of_reply_and_never_uses_a_link_from_it() {
    let newer = interpret("0.1.0-beta.1", r#"{"tag_name":"v0.1.0-beta.2","html_url":"https://evil.example/x"}"#);
    assert!(newer.newer && newer.latest.as_deref() == Some("v0.1.0-beta.2"));
    assert_eq!(newer.page, RELEASES_PAGE, "the link is fixed in the program, not taken from the reply");
    assert!(!newer.message.contains("evil"));
    let same = interpret("0.1.0-beta.2", r#"{"tag_name":"v0.1.0-beta.2"}"#);
    assert!(!same.newer && same.message.contains("latest version"));
    for body in ["", "not json", "{}", r#"{"tag_name":123}"#, r#"{"tag_name":"<b>hi</b>"}"#, "[]", "null"] {
        let u = interpret("0.1.0", body);
        assert!(!u.newer && u.latest.is_none() && u.message.contains("Could not"), "{body}: {u:?}");
    }
}

#[test]
fn the_update_check_cannot_be_pointed_anywhere_else() {
    assert!(LATEST_RELEASE_API.starts_with("https://api.github.com/repos/momagdinayel/nexus/"));
    assert!(RELEASES_PAGE.starts_with("https://github.com/momagdinayel/nexus/"));
    // the page that gets opened is the constant, whatever a reply contains
    let body = r#"{"tag_name":"v9.9.9","html_url":"https://evil.example","assets":[{"browser_download_url":"https://evil.example/x"}]}"#;
    let u = interpret("0.1.0", body);
    assert_eq!(u.page, RELEASES_PAGE);
    assert!(!u.message.contains("evil"));
    // a hostile tag can never smuggle markup or a link into the message
    let u = interpret("0.1.0", r#"{"tag_name":"v1.0.0\"><script>alert(1)</script>"}"#);
    assert!(u.latest.is_none() && !u.message.contains("script"), "{u:?}");
    let long = format!(r#"{{"tag_name":"v{}"}}"#, "1".repeat(100_000));
    assert!(interpret("0.1.0", &long).latest.is_none());
    for os in ["macos", "windows", "linux", "freebsd", ""] {
        let c = open_releases_command(os);
        assert_eq!(c.args.last().unwrap(), RELEASES_PAGE, "{os}");
        assert!(!["sh", "bash", "cmd", "powershell"].contains(&c.program.as_str()));
    }
}

#[test]
fn fuzz_version_strings_and_update_replies_never_panic() {
    let mut rng = Rng(0x1234ABCD);
    for _ in 0..2000 {
        let n = rng.below(80);
        let s: String = (0..n).map(|_| char::from_u32(rng.next() as u32 % 0x3000).unwrap_or('x')).collect();
        let _ = parse_version(&s);
        let _ = is_newer("0.3.0", &s);
        let _ = is_newer(&s, "0.3.0");
        let _ = interpret("0.3.0", &s);
        let _ = interpret("0.3.0", &format!("{{\"tag_name\":{s:?}}}"));
    }
    for s in ["", "v", "vv1", "1.2.3-", "-", "1..", "...", "9999999999999999999999.1", "1.2.3.4.5.6", "ｖ１．２", "\u{0}", "1.2.3-\u{202e}beta"] {
        let _ = parse_version(s);
        let _ = is_newer(s, s);
    }
}

#[test]
fn the_update_check_notices_each_beta_that_the_release_page_really_serves() {
    // The tags the repository's releases have really had, in order. The page serves the newest as "latest".
    let tags = ["v0.4.0-beta.1", "v0.5.0-beta.1", "v0.5.1-beta.1", "v0.5.1-beta.2", "v0.5.1-beta.3"];
    let versions = ["0.4.0-beta.1", "0.5.0-beta.1", "0.5.1-beta.1", "0.5.1-beta.2", "0.5.1-beta.3"];
    let latest = format!(r#"{{"tag_name":"{}","prerelease":false,"draft":false}}"#, tags[4]);
    for (i, v) in versions.iter().enumerate() {
        let u = interpret(v, &latest);
        assert_eq!(u.newer, i < 4, "installed {v}: {u:?}");
        assert_eq!(u.latest.as_deref(), Some(tags[4]));
    }
    // a final release beats every beta of the same number
    assert!(interpret("0.5.1-beta.3", r#"{"tag_name":"v0.5.1"}"#).newer);
    assert!(!interpret("0.5.1", r#"{"tag_name":"v0.5.1-beta.3"}"#).newer);
}
