#![allow(unused_imports)]
//! Old big files, loose look-alike names, protected folders, archive check, rule trial,
//! settings bundle and portable mode.

mod common;
use common::{fe, w};
use nexus_core::*;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

const DAY: i64 = 86_400;
const MB: u64 = 1024 * 1024;

fn canon(p: &Path) -> PathBuf {
    canonicalize(p).unwrap()
}

// ---------------------------------------------------------------- old big files

#[test]
fn old_files_need_both_size_and_age_and_are_listed_biggest_first() {
    let now = 100 * 365 * DAY;
    let files = vec![
        fe("/a/big_old.iso", 900 * MB, now - 800 * DAY),
        fe("/a/huge_old.mkv", 2000 * MB, now - 400 * DAY),
        fe("/a/big_new.zip", 900 * MB, now - 3 * DAY),
        fe("/a/small_old.txt", 10, now - 5000 * DAY),
        fe("/a/exactly.bin", 100 * MB, now - 365 * DAY),
    ];
    let r = find_old_large(&files, now, 100 * MB, 365);
    let names: Vec<_> = r.files.iter().map(|f| f.path.file_name().unwrap().to_string_lossy().into_owned()).collect();
    assert_eq!(names, ["huge_old.mkv", "big_old.iso", "exactly.bin"], "size and age are both at-least, biggest first");
    assert_eq!(r.total, 3);
    assert_eq!(r.total_bytes, 3000 * MB);
    assert_eq!(r.files[1].age_days, 800);
}

#[test]
fn old_files_never_claim_an_age_for_an_unknown_date_and_skip_system_litter() {
    let now = 50 * 365 * DAY;
    let files = vec![fe("/a/nodate.bin", 500 * MB, 0), fe("/a/.DS_Store", 500 * MB, 1), fe("/a/future.bin", 500 * MB, now + 10 * DAY)];
    let r = find_old_large(&files, now, 1, 1);
    assert!(r.files.is_empty(), "unknown date is not 'old'; litter is skipped; a future date is age 0");
    assert_eq!(r.unknown_age, 1);
}

#[test]
fn old_files_listing_is_capped_but_the_totals_are_not() {
    let now = 100 * 365 * DAY;
    let files: Vec<FileEntry> = (0..(MAX_OLD_LISTED + 25)).map(|i| fe(&format!("/a/f{i}.bin"), 10 + i as u64, now - 900 * DAY)).collect();
    let r = find_old_large(&files, now, 1, 30);
    assert_eq!(r.files.len(), MAX_OLD_LISTED);
    assert_eq!(r.total, MAX_OLD_LISTED + 25);
    assert!(r.files.windows(2).all(|p| p[0].size >= p[1].size));
}

#[test]
fn old_files_huge_numbers_do_not_overflow() {
    let files = vec![fe("/a/x", u64::MAX, i64::MIN + 5), fe("/a/y", u64::MAX, i64::MAX)];
    let r = find_old_large(&files, i64::MAX, 0, u64::MAX);
    assert!(r.files.is_empty());
    let r = find_old_large(&files, i64::MIN, 0, 0);
    assert_eq!((r.total, r.files[0].age_days), (1, 0), "a date in the future is age 0, which a zero-day limit accepts; no overflow");
}

// ---------------------------------------------------------------- near names

fn near(names: &[&str]) -> Vec<SimilarGroup> {
    let files: Vec<FileEntry> = names.iter().map(|n| fe(&format!("/d/{n}"), 5, 1)).collect();
    find_near_names(&files, &find_similar(&files))
}

#[test]
fn a_typo_or_different_punctuation_is_a_near_name() {
    let g = near(&["quarterly_report.docx", "quarterly_reprot.docx", "Quarterly Report.docx", "holiday.docx"]);
    assert_eq!(g.len(), 1, "{g:?}");
    assert_eq!(g[0].kind, SimilarKind::NearName);
    assert_eq!(g[0].paths.len(), 3);
}

#[test]
fn numbered_series_are_not_near_names() {
    let g = near(&["IMG_0001.jpg", "IMG_0002.jpg", "IMG_0003.jpg", "Report 2023.pdf", "Report 2024.pdf", "chapter1_notes.txt", "chapter2_notes.txt"]);
    assert!(g.is_empty(), "files that differ only by their numbers are a series, not copies: {g:?}");
}

#[test]
fn near_names_need_the_same_folder_and_the_same_extension() {
    let files = vec![fe("/a/annual_summary.pdf", 1, 1), fe("/b/annual_summery.pdf", 1, 1), fe("/a/annual_summary.txt", 1, 1)];
    assert!(find_near_names(&files, &[]).is_empty());
}

#[test]
fn short_names_and_unrelated_names_never_match() {
    assert!(near(&["a.txt", "b.txt", "notes.txt", "todo.txt", "budget_2020.xlsx", "holiday_photos.xlsx"]).is_empty());
}

#[test]
fn names_that_are_already_versions_of_each_other_are_not_listed_twice() {
    let files: Vec<FileEntry> = ["budget.xlsx", "budget_v2.xlsx", "budget_final.xlsx"].iter().map(|n| fe(&format!("/d/{n}"), 5, 1)).collect();
    let versioned = find_similar(&files);
    assert_eq!(versioned.len(), 1);
    assert!(find_near_names(&files, &versioned).is_empty());
}

#[test]
fn near_names_survive_a_crowd_of_files_without_hanging() {
    let files: Vec<FileEntry> = (0..3000).map(|i| fe(&format!("/d/report_{}_{}.txt", i % 97, "x".repeat(i % 40)), 1, 1)).collect();
    let t = std::time::Instant::now();
    let _ = find_near_names(&files, &[]);
    assert!(t.elapsed().as_secs() < 10, "bounded work for large folders");
}

// ---------------------------------------------------------------- protected folders

#[test]
fn protected_folders_roundtrip_dedupe_and_cap() {
    let d = tempfile::tempdir().unwrap();
    let f = protected_file(d.path());
    let mut p = load_protected(&f);
    assert!(p.paths.is_empty());
    let keep = d.path().join("keep");
    fs::create_dir_all(&keep).unwrap();
    add_protected(&mut p, &keep).unwrap();
    add_protected(&mut p, &keep).unwrap();
    assert_eq!(p.paths.len(), 1, "the same folder twice is one");
    assert!(add_protected(&mut p, &d.path().join("missing")).is_err());
    let file = d.path().join("a.txt");
    fs::write(&file, "x").unwrap();
    assert!(add_protected(&mut p, &file).is_err(), "only folders");
    save_protected(&f, &p).unwrap();
    assert_eq!(load_protected(&f), p);
    remove_protected(&mut p, &keep);
    assert!(p.paths.is_empty());
    fs::write(&f, "{ not json").unwrap();
    assert!(load_protected(&f).paths.is_empty(), "for display only a damaged file shows as empty");
    assert!(try_load_protected(&f).is_err(), "but deciding what may move must fail closed");
    assert_eq!(fs::read_to_string(&f).unwrap(), "{ not json", "and it is left as it is");
    fs::write(&f, r#"{"paths":["/x"],"note":"from a newer version"}"#).unwrap();
    assert_eq!(try_load_protected(&f).unwrap().paths.len(), 1, "an unknown key does not switch protection off");
    assert!(try_load_protected(&f.with_file_name("none.json")).unwrap().paths.is_empty(), "a missing file is simply none");
}

#[test]
fn a_protected_folder_covers_everything_inside_it_and_nothing_beside_it() {
    let d = tempfile::tempdir().unwrap();
    let root = canon(d.path());
    fs::create_dir_all(root.join("Taxes/2020")).unwrap();
    fs::create_dir_all(root.join("Taxes-old")).unwrap();
    let mut p = Protected::default();
    add_protected(&mut p, &root.join("Taxes")).unwrap();
    assert!(p.covers(&root.join("Taxes/2020/a.pdf")));
    assert!(p.covers(&root.join("Taxes")));
    assert!(!p.covers(&root.join("Taxes-old/a.pdf")), "a folder with a similar name is not covered");
    assert!(!p.covers(&root.join("a.pdf")));
}

#[test]
fn a_scan_leaves_protected_folders_out_and_says_how_many_files() {
    let d = tempfile::tempdir().unwrap();
    let root = canon(d.path());
    w(&root, "open/a.txt", b"1");
    w(&root, "private/b.txt", b"2");
    w(&root, "private/deep/c.txt", b"3");
    let mut p = Protected::default();
    add_protected(&mut p, &root.join("private")).unwrap();
    let mut r = walk(std::slice::from_ref(&root), &ScanOptions::default());
    let left_out = p.filter_walk(&mut r);
    assert_eq!(left_out, 2);
    assert_eq!(r.files.len(), 1);
    assert!(r.files[0].path.ends_with("a.txt"));
}

#[test]
fn archiving_never_moves_a_file_from_a_protected_folder() {
    let d = tempfile::tempdir().unwrap();
    let root = canon(d.path());
    w(&root, "scan/ok.txt", b"1");
    w(&root, "scan/safe/no.txt", b"2");
    let mut p = Protected::default();
    add_protected(&mut p, &root.join("scan/safe")).unwrap();
    let paths = vec![root.join("scan/ok.txt"), root.join("scan/safe/no.txt")];
    let plan = plan_archive_protected(&paths, &[root.join("scan")], &root.join("arch"), &p);
    assert_eq!(plan.moves.len(), 1);
    assert_eq!(plan.rejected.len(), 1);
    assert!(plan.rejected[0].reason.contains("protected"));
    // The plain function (no protected list) behaves as before.
    assert_eq!(plan_archive(&paths, &[root.join("scan")], &root.join("arch")).moves.len(), 2);
}

#[test]
fn rules_never_move_a_file_from_a_protected_folder() {
    let d = tempfile::tempdir().unwrap();
    let root = canon(d.path());
    w(&root, "dl/a.pdf", b"1");
    let rule = Rule {
        name: "pdfs".into(),
        enabled: true,
        watch: root.join("dl").to_string_lossy().into_owned(),
        extensions: vec!["pdf".into()],
        name_contains: vec![],
        older_than_days: None,
        min_size_mb: None,
        move_to: root.join("out").to_string_lossy().into_owned(),
    };
    let set = RuleSet { rules: vec![rule] };
    let files = list_watched_files(&set);
    assert_eq!(plan_rules(&set, &files, now_unix()).moves.len(), 1);
    let mut p = Protected::default();
    add_protected(&mut p, &root.join("dl")).unwrap();
    let plan = plan_rules_protected(&set, &files, now_unix(), &p);
    assert!(plan.moves.is_empty());
    assert!(plan.skipped.iter().any(|s| s.reason.contains("protected")), "{:?}", plan.skipped);
}

// ---------------------------------------------------------------- rule trial

fn pdf_rule(watch: &Path, to: &Path, enabled: bool) -> Rule {
    Rule {
        name: "pdfs".into(),
        enabled,
        watch: watch.to_string_lossy().into_owned(),
        extensions: vec!["pdf".into()],
        name_contains: vec![],
        older_than_days: None,
        min_size_mb: None,
        move_to: to.to_string_lossy().into_owned(),
    }
}

#[test]
fn a_rule_can_be_tried_while_it_is_off_and_nothing_moves() {
    let d = tempfile::tempdir().unwrap();
    let root = canon(d.path());
    w(&root, "dl/a.pdf", b"1");
    w(&root, "dl/b.txt", b"2");
    let rule = pdf_rule(&root.join("dl"), &root.join("out"), false);
    let plan = try_rule(&rule, now_unix(), &Protected::default());
    assert_eq!(plan.moves.len(), 1);
    assert!(plan.rule_errors.is_empty());
    assert!(root.join("dl/a.pdf").exists(), "a trial never moves a file");
    assert!(!root.join("out").exists(), "and does not even create the destination");
}

#[test]
fn trying_a_broken_rule_reports_the_problem_instead_of_moving() {
    let d = tempfile::tempdir().unwrap();
    let root = canon(d.path());
    let mut r = pdf_rule(&root.join("dl"), &root.join("out"), false);
    r.extensions.clear();
    let plan = try_rule(&r, now_unix(), &Protected::default());
    assert!(plan.moves.is_empty());
    assert!(!plan.rule_errors.is_empty(), "a rule with no condition is refused");
    let missing = try_rule(&pdf_rule(&root.join("nope"), &root.join("out"), false), now_unix(), &Protected::default());
    assert!(!missing.rule_errors.is_empty());
}

// ---------------------------------------------------------------- archive check

fn archive_two(root: &Path) -> (PathBuf, ExecResult) {
    w(root, "scan/a.txt", b"hello");
    w(root, "scan/sub/b.txt", b"world!");
    let arch = root.join("arch");
    let plan = plan_archive(&[root.join("scan/a.txt"), root.join("scan/sub/b.txt")], &[root.join("scan")], &arch);
    let r = execute_archive(&plan, &arch).unwrap();
    (arch, r)
}

#[test]
fn a_healthy_archive_checks_clean_and_the_first_check_records_fingerprints() {
    let d = tempfile::tempdir().unwrap();
    let root = canon(d.path());
    let (arch, _) = archive_two(&root);
    let ctl = Arc::new(ScanControl::new());
    let r = check_archive(&arch, &ctl).unwrap();
    assert_eq!((r.files, r.ok), (2, 2));
    assert!(r.missing.is_empty() && r.changed.is_empty() && r.unreadable.is_empty());
    assert_eq!(r.newly_fingerprinted, 2, "nothing was known about these files before");
    let again = check_archive(&arch, &ctl).unwrap();
    assert_eq!((again.ok, again.newly_fingerprinted), (2, 0), "the second check compares against the first");
}

#[test]
fn a_missing_resized_or_altered_file_is_found() {
    let d = tempfile::tempdir().unwrap();
    let root = canon(d.path());
    let (arch, r) = archive_two(&root);
    let ctl = Arc::new(ScanControl::new());
    check_archive(&arch, &ctl).unwrap();
    let j = list_batches(&arch).into_iter().find(|j| j.batch_id == r.batch_id).unwrap();
    let a = j.moves.iter().find(|m| m.to.ends_with("a.txt")).unwrap().to.clone();
    let b = j.moves.iter().find(|m| m.to.ends_with("b.txt")).unwrap().to.clone();
    fs::write(&a, b"HELLO").unwrap(); // same size, different bytes
    fs::remove_file(&b).unwrap();
    let c = check_archive(&arch, &ctl).unwrap();
    assert_eq!(c.ok, 0);
    assert_eq!(c.changed.len(), 1, "{c:?}");
    assert_eq!(c.missing.len(), 1, "{c:?}");
    assert!(c.changed[0].path.ends_with("a.txt") && c.missing[0].path.ends_with("b.txt"));
    fs::write(&a, b"hi").unwrap(); // a different size is caught without a fingerprint
    assert_eq!(check_archive(&arch, &ctl).unwrap().changed.len(), 1);
}

#[test]
fn restored_batches_and_rule_batches_are_not_checked() {
    let d = tempfile::tempdir().unwrap();
    let root = canon(d.path());
    let (arch, r) = archive_two(&root);
    undo_batch(&arch, &r.batch_id).unwrap();
    let ctl = Arc::new(ScanControl::new());
    let c = check_archive(&arch, &ctl).unwrap();
    assert_eq!(c.files, 0, "files put back are no longer the archive's");
    // A rules batch lives in folders the user chose, not inside the archive.
    w(&root, "dl/x.pdf", b"1");
    let set = RuleSet { rules: vec![pdf_rule(&root.join("dl"), &root.join("sorted"), true)] };
    let plan = plan_rules(&set, &list_watched_files(&set), now_unix());
    execute_rule_plan(&plan, &arch).unwrap();
    let c = check_archive(&arch, &ctl).unwrap();
    assert_eq!(c.files, 0);
    assert_eq!(c.rule_batches_skipped, 1);
}

#[test]
fn an_archive_check_can_be_cancelled_and_never_writes_into_user_files() {
    let d = tempfile::tempdir().unwrap();
    let root = canon(d.path());
    let (arch, r) = archive_two(&root);
    let ctl = Arc::new(ScanControl::new());
    ctl.cancel();
    assert!(check_archive(&arch, &ctl).is_err());
    let before: Vec<_> = list_batches(&arch).into_iter().find(|j| j.batch_id == r.batch_id).unwrap().moves.iter().map(|m| fs::read(&m.to).unwrap()).collect();
    check_archive(&arch, &Arc::new(ScanControl::new())).unwrap();
    let after: Vec<_> = list_batches(&arch).into_iter().find(|j| j.batch_id == r.batch_id).unwrap().moves.iter().map(|m| fs::read(&m.to).unwrap()).collect();
    assert_eq!(before, after);
    assert!(check_archive(&root.join("no-such-archive"), &Arc::new(ScanControl::new())).unwrap().files == 0);
}

#[test]
fn a_damaged_fingerprint_file_is_not_trusted_and_not_fatal() {
    let d = tempfile::tempdir().unwrap();
    let root = canon(d.path());
    let (arch, _) = archive_two(&root);
    let ctl = Arc::new(ScanControl::new());
    check_archive(&arch, &ctl).unwrap();
    for e in fs::read_dir(arch.join(".nexus-fingerprints")).unwrap().flatten() {
        fs::write(e.path(), b"\xff\xfe garbage").unwrap();
    }
    let c = check_archive(&arch, &ctl).unwrap();
    assert_eq!((c.ok, c.changed.len()), (2, 0), "unreadable fingerprints are rebuilt, never reported as damage");
}

// ---------------------------------------------------------------- settings bundle

#[test]
fn a_bundle_roundtrips_rules_pins_protected_and_channel_but_never_the_consent_switches() {
    let d = tempfile::tempdir().unwrap();
    let root = canon(d.path());
    fs::create_dir_all(root.join("pinme")).unwrap();
    fs::create_dir_all(root.join("guard")).unwrap();
    let mut pins = Pins::default();
    add_pin(&mut pins, &root.join("pinme")).unwrap();
    let mut prot = Protected::default();
    add_protected(&mut prot, &root.join("guard")).unwrap();
    let settings = Settings { secret_scan_enabled: true, weekly_summary_enabled: true, update_channel: UpdateChannel::Stable, ..Default::default() };
    let rules = RuleSet { rules: vec![pdf_rule(&root.join("dl"), &root.join("out"), true)] };
    let text = export_bundle(&rules, &pins, &prot, &settings);
    assert!(!text.contains("secret_scan") && !text.contains("weekly_summary"), "consent switches are never written: {text}");

    let mut got_rules = RuleSet::default();
    let mut got_pins = Pins::default();
    let mut got_prot = Protected::default();
    let mut got_settings = Settings::default();
    let rep = import_bundle(&text, &mut got_rules, &mut got_pins, &mut got_prot, &mut got_settings).unwrap();
    assert_eq!((rep.rules_added, rep.pins_added, rep.protected_added), (1, 1, 1));
    assert!(!got_rules.rules[0].enabled, "imported rules arrive OFF");
    assert_eq!(got_settings.update_channel, UpdateChannel::Stable);
    assert!(!got_settings.secret_scan_enabled && !got_settings.weekly_summary_enabled);

    // A second import adds nothing new.
    let rep = import_bundle(&text, &mut got_rules, &mut got_pins, &mut got_prot, &mut got_settings).unwrap();
    assert_eq!((rep.rules_added, rep.pins_added, rep.protected_added), (0, 0, 0));
    assert_eq!(rep.rules_skipped, 1);
    assert_eq!(got_rules.rules.len(), 1);
}

#[test]
fn a_bundle_cannot_switch_on_the_secret_check_or_add_unsafe_rules() {
    let evil = r#"{"nexus_bundle":1,"settings":{"secret_scan_enabled":true},"rules":[]}"#;
    let (mut r, mut p, mut pr, mut s) = (RuleSet::default(), Pins::default(), Protected::default(), Settings::default());
    assert!(import_bundle(evil, &mut r, &mut p, &mut pr, &mut s).is_err(), "unknown fields are refused");
    assert!(!s.secret_scan_enabled);
    let bad_rule = r#"{"nexus_bundle":1,"rules":[{"name":"all","enabled":true,"watch":"~/a","move_to":"~/b"}],"pins":[],"protected":[]}"#;
    let rep = import_bundle(bad_rule, &mut r, &mut p, &mut pr, &mut s).unwrap();
    assert_eq!(rep.rules_added, 0, "a rule that would match every file is refused");
    assert_eq!(rep.rules_skipped, 1);
    assert!(r.rules.is_empty());
}

#[test]
fn a_bundle_that_is_wrong_in_any_way_changes_nothing() {
    let (mut r, mut p, mut pr, mut s) = (RuleSet::default(), Pins::default(), Protected::default(), Settings::default());
    for bad in ["", "not json", "[]", "null", r#"{"nexus_bundle":2}"#, r#"{"nexus_bundle":"1"}"#, r#"{"rules":[]}"#, &"x".repeat(2_000_000)] {
        assert!(import_bundle(bad, &mut r, &mut p, &mut pr, &mut s).is_err(), "{:.40}", bad);
    }
    assert_eq!((r, p, pr), (RuleSet::default(), Pins::default(), Protected::default()));
    assert_eq!(s, Settings::default());
    // A byte order mark (Notepad adds one) is fine.
    let ok = "\u{feff}{\"nexus_bundle\":1}";
    assert!(import_bundle(ok, &mut RuleSet::default(), &mut Pins::default(), &mut Protected::default(), &mut Settings::default()).is_ok());
}

#[test]
fn pins_and_protected_folders_that_do_not_exist_here_are_skipped_with_a_count() {
    let text = r#"{"nexus_bundle":1,"pins":["/definitely/not/here"],"protected":["/also/not/here"]}"#;
    let (mut r, mut p, mut pr, mut s) = (RuleSet::default(), Pins::default(), Protected::default(), Settings::default());
    let rep = import_bundle(text, &mut r, &mut p, &mut pr, &mut s).unwrap();
    assert_eq!((rep.pins_added, rep.protected_added, rep.folders_missing), (0, 0, 2));
}

#[test]
fn a_bundle_cannot_overfill_the_lists() {
    let many: Vec<String> = (0..500).map(|i| format!("\"/x/{i}\"")).collect();
    let text = format!("{{\"nexus_bundle\":1,\"pins\":[{}]}}", many.join(","));
    let (mut r, mut p, mut pr, mut s) = (RuleSet::default(), Pins::default(), Protected::default(), Settings::default());
    let rep = import_bundle(&text, &mut r, &mut p, &mut pr, &mut s).unwrap();
    assert!(p.paths.len() <= MAX_PINS);
    assert_eq!(rep.folders_missing, 200, "no more than 200 paths are ever looked up");
}

// ---------------------------------------------------------------- portable mode

#[test]
fn portable_mode_needs_the_marker_next_to_the_program_and_a_writable_folder() {
    let d = tempfile::tempdir().unwrap();
    let exe = d.path().join("nexus.exe");
    assert!(portable_root_from(&exe).is_none(), "no marker: normal mode");
    fs::write(d.path().join(PORTABLE_MARKER), b"").unwrap();
    let r = portable_root_from(&exe).expect("marker present");
    assert_eq!(r, d.path().join("nexus-data"));
    assert!(r.is_dir(), "the data folder is created so a problem shows up now");
    // A marker that is a folder is not a marker.
    let d2 = tempfile::tempdir().unwrap();
    fs::create_dir(d2.path().join(PORTABLE_MARKER)).unwrap();
    assert!(portable_root_from(&d2.path().join("nexus.exe")).is_none());
    // A program path with no parent is safe.
    assert!(portable_root_from(Path::new("")).is_none());
}

#[test]
fn portable_mode_falls_back_when_the_data_folder_cannot_be_made() {
    let d = tempfile::tempdir().unwrap();
    fs::write(d.path().join(PORTABLE_MARKER), b"").unwrap();
    fs::write(d.path().join("nexus-data"), b"a file is in the way").unwrap();
    assert!(portable_root_from(&d.path().join("nexus")).is_none());
}

#[test]
fn numbered_series_in_any_script_are_not_near_names() {
    let files = vec![fe("/d/تقرير_٢٠٢٣_النهائي.pdf", 10, 1), fe("/d/تقرير_٢٠٢٤_النهائي.pdf", 10, 1)];
    assert!(find_near_names(&files, &[]).is_empty());
}

#[test]
fn a_settings_file_naming_another_computer_is_never_looked_up() {
    use nexus_core::*;
    let (mut rules, mut pins, mut prot, mut st) = (RuleSet::default(), Pins::default(), Protected::default(), Settings::default());
    let text = r#"{"nexus_bundle":1,"rules":[],"pins":["\\\\evil\\share"],"protected":["//evil/share"],"settings":{}}"#;
    let rep = import_bundle(text, &mut rules, &mut pins, &mut prot, &mut st).unwrap();
    assert!(pins.paths.is_empty() && prot.paths.is_empty());
    assert_eq!(rep.folders_missing, 2);
}
