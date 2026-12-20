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
    assert!(RELEASES_LIST_API.starts_with("https://api.github.com/repos/momagdinayel/nexus/"));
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

// ---- update channels: stable only, or include betas; the user is told when an update is a beta

fn releases(tags: &[(&str, bool, bool)]) -> String {
    // (tag, draft, prerelease flag), in the order GitHub lists them (newest first, usually)
    let items: Vec<String> =
        tags.iter().map(|(t, d, p)| format!(r#"{{"tag_name":"{t}","draft":{d},"prerelease":{p},"html_url":"https://evil.example/{t}"}}"#)).collect();
    format!("[{}]", items.join(","))
}

#[test]
fn the_beta_channel_offers_the_newest_release_and_says_it_is_a_beta() {
    let body = releases(&[("v0.6.0-beta.1", false, false), ("v0.5.2-beta.2", false, false)]);
    let u = interpret_releases("0.5.2-beta.2", &body, UpdateChannel::Beta);
    assert!(u.newer && u.is_beta, "{u:?}");
    assert_eq!(u.latest.as_deref(), Some("v0.6.0-beta.1"));
    assert_eq!(u.page, RELEASES_PAGE, "never a link from the reply");
    assert!(!u.message.contains("evil"));
}

#[test]
fn the_stable_channel_ignores_betas_and_never_says_a_beta_is_stable() {
    let body = releases(&[("v0.6.0-beta.1", false, false), ("v0.5.2-beta.2", false, false)]);
    let u = interpret_releases("0.5.2-beta.2", &body, UpdateChannel::Stable);
    assert!(!u.newer, "no stable release exists, so nothing is offered: {u:?}");
    assert!(u.latest.is_none() && u.no_stable && u.message.to_lowercase().contains("stable"), "{u:?}");
    assert!(!interpret_releases("0.5.2-beta.2", "garbage", UpdateChannel::Stable).no_stable, "an unreadable reply is not \"no stable release\"");
    assert!(!interpret_releases("0.5.2-beta.2", &body, UpdateChannel::Beta).no_stable);
    // once a real release exists it is offered, and it is not called a beta
    let body = releases(&[("v0.6.0-beta.1", false, false), ("v0.5.2", false, false), ("v0.5.2-beta.2", false, false)]);
    let u = interpret_releases("0.5.2-beta.2", &body, UpdateChannel::Stable);
    assert!(u.newer && !u.is_beta && u.latest.as_deref() == Some("v0.5.2"), "{u:?}");
    // the beta channel on the same list still prefers the newest of all
    let u = interpret_releases("0.5.2-beta.2", &body, UpdateChannel::Beta);
    assert_eq!(u.latest.as_deref(), Some("v0.6.0-beta.1"));
}

#[test]
fn the_newest_release_is_chosen_by_version_not_by_the_order_of_the_list() {
    let body = releases(&[("v0.5.2-beta.1", false, false), ("v0.10.0-beta.1", false, false), ("v0.9.0", false, false)]);
    let u = interpret_releases("0.1.0", &body, UpdateChannel::Beta);
    assert_eq!(u.latest.as_deref(), Some("v0.10.0-beta.1"), "0.10 is newer than 0.9");
}

#[test]
fn drafts_and_flagged_prereleases_and_nonsense_entries_are_never_offered() {
    // a draft is not public; a release GitHub itself flags as pre-release counts as a beta even without a suffix
    let body = releases(&[("v9.0.0", true, false), ("v2.0.0", false, true), ("v1.0.0", false, false)]);
    let stable = interpret_releases("0.5.0", &body, UpdateChannel::Stable);
    assert_eq!(stable.latest.as_deref(), Some("v1.0.0"), "{stable:?}");
    let beta = interpret_releases("0.5.0", &body, UpdateChannel::Beta);
    assert_eq!(beta.latest.as_deref(), Some("v2.0.0"));
    assert!(beta.is_beta, "a release flagged as pre-release is told to the user as a beta");
    let junk = r#"[null, 5, "x", {"tag_name":123}, {"tag_name":"<b>"}, {"tag_name":"v1.0.0"}, {}]"#;
    assert_eq!(interpret_releases("0.5.0", junk, UpdateChannel::Beta).latest.as_deref(), Some("v1.0.0"));
    for body in ["", "not json", "{}", "[]", "null", "[[]]", r#"{"tag_name":"<x>"}"#] {
        let u = interpret_releases("0.5.0", body, UpdateChannel::Beta);
        assert!(!u.newer && u.latest.is_none() && u.message.contains("Could not"), "{body}: {u:?}");
    }
}

#[test]
fn a_single_release_object_still_works_and_the_old_entry_point_means_the_beta_channel() {
    let one = r#"{"tag_name":"v0.6.0-beta.1"}"#;
    let u = interpret_releases("0.5.0", one, UpdateChannel::Beta);
    assert!(u.newer && u.is_beta);
    assert_eq!(interpret("0.5.0", one), u);
}

#[test]
fn the_installed_version_is_never_offered_back_and_a_newer_installed_one_is_left_alone() {
    let body = releases(&[("v0.5.2-beta.2", false, false)]);
    for ch in [UpdateChannel::Stable, UpdateChannel::Beta] {
        assert!(!interpret_releases("0.5.2-beta.2", &body, ch).newer);
        assert!(!interpret_releases("0.9.0", &body, ch).newer, "never a downgrade");
    }
}

#[test]
fn a_tag_is_a_beta_when_it_has_a_suffix() {
    assert!(is_beta_tag("v0.6.0-beta.1") && is_beta_tag("0.6.0-rc.1"));
    assert!(!is_beta_tag("v0.6.0") && !is_beta_tag("1.0"));
}

#[test]
fn the_download_address_for_one_release_is_built_only_from_a_valid_tag() {
    let u = release_manifest_url("v0.6.0-beta.1").unwrap();
    assert_eq!(u, "https://github.com/momagdinayel/nexus/releases/download/v0.6.0-beta.1/latest.json");
    for bad in ["", "latest", "v1/../../x", "v1.0.0?x=1", "v1.0.0#a", "v1.0.0 ", "https://evil.example", "v1.0.0%2F..", "../v1.0.0", "v1.0.0\n"] {
        assert!(release_manifest_url(bad).is_none(), "{bad:?}");
    }
}

#[test]
fn the_update_channel_is_remembered_defaults_to_betas_and_survives_a_damaged_value() {
    let d = tempfile::tempdir().unwrap();
    let f = settings_file(d.path());
    assert_eq!(load_settings(&f).update_channel, UpdateChannel::Beta, "all releases are betas today, so betas are offered unless the user turns them off");
    let s = update_settings(&f, |s| s.update_channel = UpdateChannel::Stable).unwrap();
    assert_eq!(s.update_channel, UpdateChannel::Stable);
    assert_eq!(load_settings(&f).update_channel, UpdateChannel::Stable);
    // an unknown word must not wipe the user's other switches
    fs::write(&f, r#"{"secret_scan_enabled":false,"weekly_summary_enabled":true,"update_channel":"nightly"}"#).unwrap();
    let s = load_settings(&f);
    assert!(s.weekly_summary_enabled, "the rest of the file is still read");
    assert_eq!(s.update_channel, UpdateChannel::Beta);
    // a file from an older version, without the field, still loads
    fs::write(&f, r#"{"weekly_summary_enabled":true}"#).unwrap();
    assert!(load_settings(&f).weekly_summary_enabled);
}

#[test]
fn the_version_the_user_last_saw_is_kept_for_the_whats_new_note() {
    let d = tempfile::tempdir().unwrap();
    let f = settings_file(d.path());
    assert_eq!(load_settings(&f).last_seen_version, None);
    update_settings(&f, |s| s.last_seen_version = Some("0.5.2-beta.2".into())).unwrap();
    assert_eq!(load_settings(&f).last_seen_version.as_deref(), Some("0.5.2-beta.2"));
    // changing another switch must not lose it
    update_settings(&f, |s| s.weekly_summary_enabled = true).unwrap();
    assert_eq!(load_settings(&f).last_seen_version.as_deref(), Some("0.5.2-beta.2"));
}

#[test]
fn fuzz_release_lists_never_panic() {
    let mut rng = Rng(0xBEEF);
    for _ in 0..1500 {
        let n = rng.below(60);
        let s: String = (0..n).map(|_| char::from_u32(rng.next() as u32 % 0x300).unwrap_or('x')).collect();
        for ch in [UpdateChannel::Stable, UpdateChannel::Beta] {
            let _ = interpret_releases("0.5.0", &s, ch);
            let _ = interpret_releases("0.5.0", &format!("[{{\"tag_name\":{s:?}}}]"), ch);
        }
        let _ = release_manifest_url(&s);
    }
}

#[test]
fn the_version_to_install_follows_the_channel_and_must_be_the_one_the_user_was_shown() {
    let body = releases(&[("v0.6.0-beta.1", false, false), ("v0.5.2", false, false)]);
    assert_eq!(install_target("0.5.0", &body, UpdateChannel::Stable, None).unwrap(), "v0.5.2");
    assert_eq!(install_target("0.5.0", &body, UpdateChannel::Beta, None).unwrap(), "v0.6.0-beta.1");
    assert_eq!(install_target("0.5.0", &body, UpdateChannel::Beta, Some("v0.6.0-beta.1")).unwrap(), "v0.6.0-beta.1");
    // the page cannot talk NEXUS into a different version than the one it showed, or into a beta on the stable channel
    let e = install_target("0.5.0", &body, UpdateChannel::Beta, Some("v0.5.2")).unwrap_err();
    assert!(e.contains("different"), "{e}");
    assert!(install_target("0.5.0", &body, UpdateChannel::Stable, Some("v0.6.0-beta.1")).is_err());
    // nothing newer, or nothing readable: refuse, never guess
    assert!(install_target("0.9.0", &body, UpdateChannel::Beta, None).unwrap_err().contains("already"));
    assert!(install_target("0.5.0", "garbage", UpdateChannel::Beta, None).is_err());
    assert!(install_target("0.5.0", "[]", UpdateChannel::Beta, Some("v1.0.0")).is_err());
}

#[test]
fn only_three_part_versions_are_offered_because_the_installer_reads_nothing_else() {
    let body = releases(&[("v0.6.0.1", false, false), ("v0.7", false, false), ("v0.5.3", false, false)]);
    let u = interpret_releases("0.5.0", &body, UpdateChannel::Beta);
    assert_eq!(u.latest.as_deref(), Some("v0.5.3"), "{u:?}");
}

#[test]
fn the_release_list_asks_for_enough_releases_that_a_stable_one_is_not_pushed_out_by_betas() {
    assert!(RELEASES_LIST_API.contains("per_page=100"), "{RELEASES_LIST_API}");
}

#[test]
fn the_signed_list_must_name_exactly_the_version_the_user_chose() {
    assert!(manifest_matches_tag("0.6.0-beta.1", "v0.6.0-beta.1", UpdateChannel::Beta));
    assert!(manifest_matches_tag("0.6.0", "v0.6.0", UpdateChannel::Stable));
    assert!(!manifest_matches_tag("0.6.0", "v0.6.1", UpdateChannel::Beta), "a different version than chosen");
    assert!(!manifest_matches_tag("0.6.0-beta.1", "v0.6.0-beta.1", UpdateChannel::Stable), "a beta never installs on the stable channel");
    assert!(!manifest_matches_tag("", "v0.6.0", UpdateChannel::Beta));
}
