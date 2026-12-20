#![allow(unused_imports)]

mod common;
use common::{
    archived_batch, folders, make_symlink, names, prof, rule, scan, scan_files, set_mtime, w, wait_until, write_rules, Rng, DAY, HOUR, MAX_NAME_CHARS_FOR_TEST,
    T0,
};
use nexus_core::*;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

#[test]
fn a_huge_min_size_never_wraps_around_into_matching_everything() {
    // min_size_mb * 1024 * 1024 overflows u64 for 2^44 and up. In a release build that silently
    // wraps (2^44 MB becomes 0 bytes), and a rule meaning "only enormous files" would move a
    // 5-byte file. A size nobody can have must match nothing.
    let d = tempfile::tempdir().unwrap();
    let root = canonicalize(d.path()).unwrap();
    let (watch, dest) = (root.join("W"), root.join("Out"));
    w(&watch, "tiny.txt", b"hello");
    for mb in [1u64 << 44, (1u64 << 44) + 1, 1u64 << 50, u64::MAX / 2, u64::MAX] {
        let mut r = rule("huge", &watch, &dest);
        r.min_size_mb = Some(mb);
        let plan = plan_rules(&RuleSet { rules: vec![r] }, &scan_files(&watch), now_unix());
        assert!(plan.moves.is_empty(), "min_size_mb={mb} matched a 5-byte file: {plan:?}");
    }
    // a normal threshold still works on both sides of the line
    let mut r = rule("ok", &watch, &dest);
    r.min_size_mb = Some(1);
    assert!(plan_rules(&RuleSet { rules: vec![r.clone()] }, &scan_files(&watch), now_unix()).moves.is_empty());
    w(&watch, "big.bin", &vec![0u8; 1024 * 1024]);
    let plan = plan_rules(&RuleSet { rules: vec![r] }, &scan_files(&watch), now_unix());
    assert_eq!(plan.moves.len(), 1, "{plan:?}");
}

#[test]
fn rule_matches_by_extension_and_name_and_moves_only_those() {
    let d = tempfile::tempdir().unwrap();
    let root = canonicalize(d.path()).unwrap();
    let (watch, dest) = (root.join("Downloads"), root.join("Work/Postman"));
    w(&watch, "RTA39.postman_collection.json", b"{}");
    w(&watch, "other.json", b"{}");
    w(&watch, "notes.txt", b"x");
    let mut r = rule("Postman", &watch, &dest);
    r.extensions = vec!["JSON".into()]; // case-insensitive
    r.name_contains = vec!["Postman".into()];
    let plan = plan_rules(&RuleSet { rules: vec![r] }, &scan_files(&watch), now_unix());
    assert_eq!(plan.moves.len(), 1, "{plan:?}");
    assert!(plan.moves[0].from.ends_with("RTA39.postman_collection.json"));
    assert!(watch.join("other.json").exists() && watch.join("notes.txt").exists());
}

#[test]
fn a_rule_with_no_conditions_is_rejected_not_applied() {
    let d = tempfile::tempdir().unwrap();
    let root = canonicalize(d.path()).unwrap();
    let watch = root.join("W");
    w(&watch, "a.txt", b"1");
    w(&watch, "b.pdf", b"2");
    let r = rule("Everything", &watch, &root.join("X"));
    let plan = plan_rules(&RuleSet { rules: vec![r] }, &scan_files(&watch), now_unix());
    assert!(plan.moves.is_empty());
    assert!(plan.rule_errors.iter().any(|e| e.contains("at least one condition")), "{plan:?}");
}

#[test]
fn disabled_rules_do_nothing() {
    let d = tempfile::tempdir().unwrap();
    let root = canonicalize(d.path()).unwrap();
    let watch = root.join("W");
    w(&watch, "a.pdf", b"1");
    let mut r = rule("R", &watch, &root.join("X"));
    r.extensions = vec!["pdf".into()];
    r.enabled = false;
    let plan = plan_rules(&RuleSet { rules: vec![r] }, &scan_files(&watch), now_unix());
    assert!(plan.moves.is_empty() && plan.rule_errors.is_empty());
}

#[test]
fn older_than_and_min_size_conditions() {
    let d = tempfile::tempdir().unwrap();
    let root = canonicalize(d.path()).unwrap();
    let watch = root.join("W");
    w(&watch, "old.dmg", &vec![0u8; 3 * 1024 * 1024]);
    w(&watch, "new.dmg", &vec![0u8; 3 * 1024 * 1024]);
    w(&watch, "small_old.dmg", b"tiny");
    set_mtime(&watch.join("old.dmg"), 40 * DAY);
    set_mtime(&watch.join("small_old.dmg"), 40 * DAY);
    let mut r = rule("Installers", &watch, &root.join("Review"));
    r.extensions = vec!["dmg".into()];
    r.older_than_days = Some(30);
    r.min_size_mb = Some(1);
    let plan = plan_rules(&RuleSet { rules: vec![r] }, &scan_files(&watch), now_unix());
    let names: Vec<_> = plan.moves.iter().map(|m| m.from.file_name().unwrap().to_string_lossy().into_owned()).collect();
    assert_eq!(names, vec!["old.dmg"], "only the old AND big one");
}

#[test]
fn an_existing_destination_file_is_never_overwritten_or_renamed() {
    let d = tempfile::tempdir().unwrap();
    let root = canonicalize(d.path()).unwrap();
    let (watch, dest) = (root.join("W"), root.join("Dest"));
    w(&watch, "a.pdf", b"NEW");
    w(&dest, "a.pdf", b"PRECIOUS");
    let mut r = rule("R", &watch, &dest);
    r.extensions = vec!["pdf".into()];
    let set = RuleSet { rules: vec![r] };
    let plan = plan_rules(&set, &scan_files(&watch), now_unix());
    assert!(plan.moves.is_empty());
    assert!(plan.skipped.iter().any(|s| s.reason.contains("already exists")));
    assert_eq!(fs::read(dest.join("a.pdf")).unwrap(), b"PRECIOUS");
}

#[test]
fn a_file_moves_at_most_once_when_two_rules_match() {
    let d = tempfile::tempdir().unwrap();
    let root = canonicalize(d.path()).unwrap();
    let watch = root.join("W");
    w(&watch, "a.pdf", b"1");
    let mut r1 = rule("First", &watch, &root.join("One"));
    r1.extensions = vec!["pdf".into()];
    let mut r2 = rule("Second", &watch, &root.join("Two"));
    r2.extensions = vec!["pdf".into()];
    let plan = plan_rules(&RuleSet { rules: vec![r1, r2] }, &scan_files(&watch), now_unix());
    assert_eq!(plan.moves.len(), 1);
    assert_eq!(plan.moves[0].rule, "First", "earlier rule wins");
}

#[test]
fn symlinks_are_never_moved_by_rules() {
    let d = tempfile::tempdir().unwrap();
    let root = canonicalize(d.path()).unwrap();
    let watch = root.join("W");
    w(&watch, "real.pdf", b"1");
    if !make_symlink(&watch.join("real.pdf"), &watch.join("link.pdf")) {
        return; // Windows without symlink privilege
    }
    let mut r = rule("PDF", &watch, &root.join("X"));
    r.extensions = vec!["pdf".into()];
    let files: Vec<FileEntry> = vec![
        FileEntry { path: watch.join("link.pdf"), size: 1, mtime: 0, identity: None },
        FileEntry { path: watch.join("real.pdf"), size: 1, mtime: 0, identity: None },
    ];
    let plan = plan_rules(&RuleSet { rules: vec![r] }, &files, now_unix());
    assert_eq!(plan.moves.len(), 1);
    assert!(plan.moves[0].from.ends_with("real.pdf"));
    assert!(plan.skipped.iter().any(|s| s.reason.contains("symlink")));
}

#[test]
fn rules_file_round_trips_and_rejects_typos_and_bad_json() {
    let d = tempfile::tempdir().unwrap();
    let path = d.path().join("rules.json");
    assert!(load_rules(&path).unwrap().rules.is_empty(), "missing file = no rules");
    let set = example_rules();
    assert!(set.rules.iter().all(|r| !r.enabled), "starter rules ship disabled");
    save_rules(&path, &set).unwrap();
    assert_eq!(load_rules(&path).unwrap(), set);

    // A misspelled field must be an error, never silently ignored.
    let typo = r#"{"rules":[{"name":"x","enabled":true,"watch":"~/D","extentions":["pdf"],"move_to":"~/X"}]}"#;
    assert!(parse_rules(typo).is_err());
    fs::write(&path, "{ not json").unwrap();
    assert!(load_rules(&path).is_err(), "a broken file must not look like 'no rules'");
}

#[test]
fn editing_the_rules_file_changes_what_is_watched() {
    let d = tempfile::tempdir().unwrap();
    let root = canonicalize(d.path()).unwrap();
    let (w1, w2, rules) = (root.join("W1"), root.join("W2"), root.join("rules.json"));
    w(&w1, "a.pdf", b"1");
    fs::create_dir_all(&w2).unwrap();
    write_rules(&rules, &w1, &root.join("X"));
    let m = Monitor::start(rules.clone(), std::time::Duration::from_millis(100), HOUR, |_| {});
    wait_until("watching W1", || m.status().watching == vec![w1.clone()]);
    assert_eq!(m.status().pending, 1);

    // The user edits the rules to watch W2 instead.
    write_rules(&rules, &w2, &root.join("X"));
    wait_until("watching W2", || m.status().watching == vec![w2.clone()]);
    assert_eq!(m.status().pending, 0);
    // New files in the OLD folder must no longer matter, and new files in W2 must.
    fs::write(w2.join("n.pdf"), b"x").unwrap();
    wait_until("W2 file noticed", || m.status().pending == 1);
    m.stop();
}

#[test]
fn a_rules_file_saved_with_a_utf8_bom_still_loads() {
    // Windows Notepad (and PowerShell 5 `Out-File`) write a BOM; serde_json rejects it.
    let d = tempfile::tempdir().unwrap();
    let p = d.path().join("rules.json");
    let body = serde_json::to_string(&example_rules()).unwrap();
    fs::write(&p, [b"\xEF\xBB\xBF".as_slice(), body.as_bytes()].concat()).unwrap();
    assert_eq!(load_rules(&p).unwrap(), example_rules());
    assert!(parse_rules(&format!("\u{feff}{body}")).is_ok());
    // a genuinely broken file is still an error, BOM or not
    fs::write(&p, b"\xEF\xBB\xBF{ nope").unwrap();
    assert!(load_rules(&p).is_err());
}

#[test]
fn rules_with_relative_folders_are_rejected_not_resolved_against_the_current_directory() {
    let d = tempfile::tempdir().unwrap();
    let root = canonicalize(d.path()).unwrap();
    w(&root, "W/a.pdf", b"1");
    for (watch, to, what) in [
        ("W", root.join("X").to_string_lossy().into_owned(), "watch"),
        (root.join("W").to_string_lossy().into_owned().as_str().to_owned().leak() as &str, "X".to_string(), "move_to"),
    ] {
        let mut r = rule("Rel", Path::new(watch), Path::new(&to));
        r.extensions = vec!["pdf".into()];
        let plan = plan_rules(&RuleSet { rules: vec![r] }, &scan_files(&root.join("W")), now_unix());
        assert!(plan.moves.is_empty(), "{what}: a relative folder must not move anything");
        assert!(plan.rule_errors.iter().any(|e| e.contains("full path")), "{what}: {:?}", plan.rule_errors);
    }
    // "~/..." is fine: it is expanded to an absolute path
    let mut ok = rule("Home", Path::new("~/Downloads"), Path::new("~/Sorted"));
    ok.extensions = vec!["pdf".into()];
    let plan = plan_rules(&RuleSet { rules: vec![ok] }, &[], now_unix());
    assert!(plan.rule_errors.iter().all(|e| !e.contains("full path")), "{:?}", plan.rule_errors);
}

#[test]
fn home_dir_prefers_the_windows_profile_over_a_unix_style_home() {
    // Git Bash / MSYS set HOME to /c/Users/me, which is not a Windows path.
    assert_eq!(home_from(Some("/c/Users/me".into()), Some(r"C:\Users\me".into()), true), PathBuf::from(r"C:\Users\me"));
    assert_eq!(home_from(Some("/home/me".into()), None, true), PathBuf::from("/home/me"), "no profile: fall back to HOME");
    assert_eq!(home_from(Some("/Users/me".into()), Some("ignored".into()), false), PathBuf::from("/Users/me"), "off Windows HOME wins");
    assert_eq!(home_from(None, Some(r"C:\Users\me".into()), false), PathBuf::from(r"C:\Users\me"));
    assert_eq!(home_from(None, None, true), PathBuf::new());
    assert_eq!(home_from(Some("".into()), Some("".into()), true), PathBuf::new(), "empty values are ignored");
}

#[test]
fn saving_rules_and_journals_twice_keeps_the_latest_content() {
    let d = tempfile::tempdir().unwrap();
    let path = d.path().join("rules.json");
    let mut set = example_rules();
    save_rules(&path, &set).unwrap();
    set.rules[0].name = "Renamed".into();
    save_rules(&path, &set).unwrap();
    assert_eq!(load_rules(&path).unwrap().rules[0].name, "Renamed");
    assert!(!d.path().join("rules.json.tmp").exists());
}

// ---- 4 + 5. rule packs and the downloads tidy-up
#[test]
fn every_pack_is_added_switched_off_and_never_overwrites_edits() {
    for p in list_packs() {
        let mut set = RuleSet::default();
        let n = add_pack(&mut set, p.id).expect("known pack");
        assert_eq!(n, p.rules);
        assert!(!set.rules.is_empty() && set.rules.iter().all(|r| !r.enabled), "{}: packs ship switched off", p.id);
        for r in &set.rules {
            assert!(
                !r.extensions.is_empty() || !r.name_contains.is_empty() || r.older_than_days.is_some() || r.min_size_mb.is_some(),
                "{}: a rule needs at least one condition",
                r.name
            );
            assert!(r.watch.starts_with("~/") && r.move_to.starts_with("~/"), "{}: full paths only", r.name);
        }
        // adding again changes nothing; an edited rule keeps the user's edit
        set.rules[0].move_to = "~/Mine".into();
        assert_eq!(add_pack(&mut set, p.id), Some(0));
        assert_eq!(set.rules[0].move_to, "~/Mine");
    }
    assert!(add_pack(&mut RuleSet::default(), "no-such-pack").is_none());
    assert!(add_pack(&mut RuleSet::default(), "../../etc").is_none());
    for id in downloads_pack_ids() {
        assert!(list_packs().iter().any(|p| p.id == *id), "the tidy-up uses real packs: {id}");
    }
}

#[test]
fn packs_pass_the_same_validation_as_hand_written_rules() {
    for p in list_packs() {
        let mut set = RuleSet::default();
        add_pack(&mut set, p.id);
        for r in set.rules.iter_mut() {
            r.enabled = true;
        }
        let plan = plan_rules(&set, &[], 0);
        // Whether ~/Downloads exists depends on the machine (a CI runner has none), so that one
        // message is not a pack defect. Every other validation problem is.
        let real: Vec<_> = plan.rule_errors.iter().filter(|e| !e.contains("folder not found")).collect();
        assert!(real.is_empty(), "{}: {:?}", p.id, real);
    }
}

#[test]
fn rule_packs_use_each_rule_name_once_so_adding_two_packs_never_clashes() {
    let mut names = std::collections::HashSet::new();
    for p in list_packs() {
        let mut set = RuleSet::default();
        add_pack(&mut set, p.id);
        for r in set.rules {
            assert!(names.insert(r.name.clone()), "rule name used by two packs: {}", r.name);
        }
    }
}

#[test]
fn a_file_moved_by_a_rule_to_your_own_folder_can_be_restored_on_its_own() {
    // Rules move files to folders YOU chose (e.g. ~/Work/ACA/Postman); only the journal lives in
    // the archive folder. Restoring one of them must work like any other.
    let d = tempfile::tempdir().unwrap();
    let r = canonicalize(d.path()).unwrap();
    let (watch, dest, arch) = (r.join("W"), r.join("Sorted"), r.join("arch"));
    w(&watch, "a.pdf", b"A");
    w(&watch, "b.pdf", b"B");
    let set = RuleSet {
        rules: vec![Rule {
            name: "PDFs".into(),
            enabled: true,
            watch: watch.to_string_lossy().into(),
            extensions: vec!["pdf".into()],
            name_contains: vec![],
            older_than_days: None,
            min_size_mb: None,
            move_to: dest.to_string_lossy().into(),
        }],
    };
    let plan = plan_rules(&set, &list_watched_files(&set), now_unix() + 10);
    assert_eq!(plan.moves.len(), 2, "{:?} {:?}", plan.rule_errors, plan.skipped);
    let ex = execute_rule_plan(&plan, &arch).unwrap();
    let res = undo_file(&arch, &ex.batch_id, &watch.join("a.pdf")).unwrap();
    assert_eq!((res.restored, res.failed.len()), (1, 0), "{:?}", res.failed);
    assert_eq!(fs::read(watch.join("a.pdf")).unwrap(), b"A");
    assert!(dest.join("b.pdf").exists(), "the other one stays where the rule put it");
}

#[test]
fn profiles_are_created_replaced_deduped_and_limited() {
    let d = tempfile::tempdir().unwrap();
    let r = canonicalize(d.path()).unwrap();
    for n in ["a", "b", "c"] {
        fs::create_dir_all(r.join(n)).unwrap();
    }
    w(&r, "file.txt", b"x");
    let mut p = Profiles::default();
    assert!(upsert_profile(&mut p, "  Work  ", &[r.join("a"), r.join("a/../a"), r.join("b")], Schedule::Daily).is_ok());
    assert_eq!(p.profiles.len(), 1);
    assert_eq!(p.profiles[0].name, "Work");
    assert_eq!(p.profiles[0].folders.len(), 2, "the same folder in two spellings is kept once");
    // same name in another case replaces, never duplicates, and keeps one entry
    upsert_profile(&mut p, "WORK", &[r.join("c")], Schedule::Off).unwrap();
    assert_eq!((p.profiles.len(), p.profiles[0].folders.len(), p.profiles[0].schedule), (1, 1, Schedule::Off));
    // refusals
    assert!(upsert_profile(&mut p, "", &[r.join("a")], Schedule::Off).unwrap_err().contains("name"));
    assert!(upsert_profile(&mut p, "  \t\n ", &[r.join("a")], Schedule::Off).is_err());
    assert!(upsert_profile(&mut p, "x", &[], Schedule::Off).unwrap_err().contains("at least one"));
    assert!(upsert_profile(&mut p, "x", &[r.join("missing")], Schedule::Off).unwrap_err().contains("Not a readable"));
    assert!(upsert_profile(&mut p, "x", &[r.join("file.txt")], Schedule::Off).unwrap_err().contains("Not a folder"));
    // a hostile name is cut and stripped of control characters
    upsert_profile(&mut p, &format!("Evil\u{0}\n{}", "z".repeat(500)), &[r.join("a")], Schedule::Off).unwrap();
    let evil = p.profiles.iter().find(|x| x.name.starts_with("Evil")).unwrap();
    assert!(evil.name.chars().count() <= MAX_NAME_CHARS_FOR_TEST && !evil.name.chars().any(|c| c.is_control()), "{:?}", evil.name);
    // too many profiles
    let mut p = Profiles::default();
    for i in 0..MAX_PROFILES {
        upsert_profile(&mut p, &format!("p{i}"), &[r.join("a")], Schedule::Off).unwrap();
    }
    assert!(upsert_profile(&mut p, "one-too-many", &[r.join("a")], Schedule::Off).unwrap_err().contains("up to"));
    assert!(upsert_profile(&mut p, "P0", &[r.join("b")], Schedule::Off).is_ok(), "replacing an existing one is allowed at the limit");
    // too many folders in one profile
    let many: Vec<PathBuf> = (0..30)
        .map(|i| {
            let f = r.join(format!("m{i}"));
            fs::create_dir_all(&f).unwrap();
            f
        })
        .collect();
    assert!(upsert_profile(&mut Profiles::default(), "big", &many, Schedule::Off).unwrap_err().contains("up to"));
    // delete
    assert!(delete_profile(&mut p, "p1") && !delete_profile(&mut p, "p1"));
    assert!(find_profile(&p, "P2").is_some() && find_profile(&p, "nope").is_none());
}

#[test]
fn profile_files_survive_damage_and_never_run_anything() {
    let d = tempfile::tempdir().unwrap();
    let f = profiles_file(d.path());
    assert!(load_profiles(&f).profiles.is_empty());
    fs::write(&f, b"{ not json").unwrap();
    assert!(load_profiles(&f).profiles.is_empty());
    assert_eq!(fs::read(&f).unwrap(), b"{ not json", "a damaged file is never overwritten by loading");
    fs::write(&f, vec![b' '; 2_000_000]).unwrap();
    assert!(load_profiles(&f).profiles.is_empty());
    // unknown fields (a command, a hook...) make the whole file untrusted
    fs::write(&f, br#"{"profiles":[{"name":"x","folders":["/tmp"],"run":"rm -rf ~"}]}"#).unwrap();
    assert!(load_profiles(&f).profiles.is_empty());
    let mut p = Profiles::default();
    p.profiles.push(prof("x", Schedule::Weekly, Some(5)));
    save_profiles(&f, &p).unwrap();
    assert_eq!(load_profiles(&f), p);
    fs::write(&f, b"\xEF\xBB\xBF{\"profiles\":[]}").unwrap();
    assert!(load_profiles(&f).profiles.is_empty(), "a Notepad BOM is accepted");
}

#[test]
fn the_schedule_picks_the_most_overdue_profile_and_never_more_than_one() {
    let day = 86_400;
    let p = Profiles {
        profiles: vec![
            prof("off", Schedule::Off, None),
            prof("daily-fresh", Schedule::Daily, Some(T0 - day / 2)),
            prof("daily-late", Schedule::Daily, Some(T0 - 3 * day)),
            prof("weekly-late", Schedule::Weekly, Some(T0 - 8 * day)),
        ],
    };
    assert_eq!(next_due(&p, T0).unwrap().name, "daily-late", "overdue by 2 days vs 1 day");
    // exactly at the interval is due; one second before is not
    let q = Profiles { profiles: vec![prof("d", Schedule::Daily, Some(T0 - day))] };
    assert!(next_due(&q, T0).is_some());
    assert!(next_due(&q, T0 - 1).is_none());
    // never scanned + scheduled = due; never scanned + off = not due
    assert!(next_due(&Profiles { profiles: vec![prof("n", Schedule::Weekly, None)] }, T0).is_some());
    assert!(next_due(&Profiles { profiles: vec![prof("n", Schedule::Off, None)] }, T0).is_none());
    assert!(next_due(&Profiles::default(), T0).is_none());
    // a clock that went backwards (last scan in the future) is due, not frozen forever
    assert!(next_due(&Profiles { profiles: vec![prof("f", Schedule::Daily, Some(T0 + 10 * day))] }, T0).is_some());
    // ties are broken by name so the choice is stable
    let t = Profiles { profiles: vec![prof("b", Schedule::Daily, None), prof("a", Schedule::Daily, None)] };
    assert_eq!(next_due(&t, T0).unwrap().name, "a");
    // marking a scan stops it being due
    let mut m = Profiles { profiles: vec![prof("m", Schedule::Daily, None)] };
    mark_scanned(&mut m, "M", T0);
    assert!(next_due(&m, T0 + 60).is_none());
    // extreme values do not overflow
    let e = Profiles { profiles: vec![prof("e", Schedule::Weekly, Some(i64::MIN))] };
    let _ = next_due(&e, i64::MAX);
}

#[test]
fn a_profile_saved_while_the_scheduler_marks_another_scanned_is_never_lost() {
    let d = tempfile::tempdir().unwrap();
    let r = canonicalize(d.path()).unwrap();
    for n in ["a", "b"] {
        fs::create_dir_all(r.join(n)).unwrap();
    }
    let f = std::sync::Arc::new(profiles_file(&r));
    let mut seed = Profiles::default();
    upsert_profile(&mut seed, "First", &[r.join("a")], Schedule::Daily).unwrap();
    save_profiles(&f, &seed).unwrap();
    let mut hs = Vec::new();
    for i in 0..6 {
        let (f, r) = (f.clone(), r.clone());
        hs.push(std::thread::spawn(move || {
            for k in 0..15 {
                if i % 2 == 0 {
                    update_profiles(&f, |p| mark_scanned(p, "First", 1000 + k)).unwrap();
                } else {
                    let name = format!("P{i}");
                    update_profiles(&f, |p| {
                        let _ = upsert_profile(p, &name, &[r.join("b")], Schedule::Off);
                    })
                    .unwrap();
                }
            }
        }));
    }
    for h in hs {
        h.join().unwrap();
    }
    let p = load_profiles(&f);
    for n in ["First", "P1", "P3", "P5"] {
        assert!(find_profile(&p, n).is_some(), "profile {n} was lost: {:?}", p.profiles.iter().map(|x| &x.name).collect::<Vec<_>>());
    }
    assert!(find_profile(&p, "First").unwrap().last_scanned.is_some());
}

#[test]
fn fuzz_schedule_math_never_panics_and_obeys_its_rules_for_any_clock_and_any_last_scan() {
    let mut rng = Rng(0x5EED_5EED);
    let extremes: [i64; 8] = [i64::MIN, i64::MIN + 1, -1, 0, 1, i64::MAX - 1, i64::MAX, 1_796_000_000];
    let pick = |rng: &mut Rng| -> i64 {
        if rng.below(3) == 0 {
            extremes[rng.below(extremes.len())]
        } else {
            (rng.next() >> rng.below(40)) as i64 * if rng.below(2) == 0 { 1 } else { -1 }
        }
    };
    for _ in 0..20_000 {
        let now = pick(&mut rng);
        // week_of and summary_due: no panic, week numbers never go backwards as time moves forward
        let w = week_of(now);
        assert!(week_of(now.saturating_add(86_400 * 7)) >= w);
        let last = if rng.below(4) == 0 { None } else { Some(pick(&mut rng)) };
        let enabled = rng.below(2) == 0;
        let due = summary_due(enabled, last, now);
        if !enabled {
            assert!(!due, "disabled must never be due");
        }
        if enabled && last.is_none() {
            assert!(due, "never shown before: due");
        }
        if enabled {
            if let Some(l) = last {
                if l == w {
                    assert!(!due, "already shown this week");
                }
            }
        }

        // next_due: no panic, at most one profile, never one that is switched off or not yet overdue
        let mut profiles = Vec::new();
        for i in 0..rng.below(6) {
            profiles.push(Profile {
                name: format!("p{i}"),
                folders: vec![],
                schedule: [Schedule::Off, Schedule::Daily, Schedule::Weekly][rng.below(3)],
                last_scanned: if rng.below(4) == 0 { None } else { Some(pick(&mut rng)) },
            });
        }
        let all = Profiles { profiles };
        if let Some(p) = next_due(&all, now) {
            let every = p.schedule.seconds().expect("a profile that is off is never due");
            match p.last_scanned {
                None => {}
                Some(t) if t > now => {}
                Some(t) => assert!(now.saturating_sub(t) >= every, "{p:?} is not overdue at {now}"),
            }
        }
    }
}

#[test]
fn the_rules_file_cannot_make_a_rule_watch_or_write_somewhere_dangerous() {
    let home = home_dir();
    let mk = |watch: &str, to: &str| {
        format!(
            r#"{{"rules":[{{"name":"x","enabled":true,"watch":"{}","extensions":["pdf"],"name_contains":[],"older_than_days":null,"min_size_mb":null,"move_to":"{}"}}]}}"#,
            watch.replace('\\', "\\\\"),
            to.replace('\\', "\\\\")
        )
    };
    let hostile = [
        ("relative/folder", "~/Sorted"),
        ("~/Downloads", "relative/dest"),
        ("", "~/x"),
        ("~/Downloads", ""),
        ("~/Downloads", "~/Downloads"),
        ("~/Downloads", "~/Downloads/sub/../.."),
        ("/", "~/x"),
        ("~/Downloads", "/"),
    ];
    for (watch, to) in hostile {
        let set = parse_rules(&mk(watch, to));
        if let Ok(set) = set {
            let plan = plan_rules(&set, &[], 0);
            // either the file is refused outright, or every rule is reported as a problem and nothing is planned
            assert!(plan.moves.is_empty(), "{watch:?} -> {to:?} planned {:?}", plan.moves);
            let _ = &home;
        }
    }
}

#[test]
fn an_honest_batch_still_restores_whole_and_one_by_one_and_a_rules_batch_may_live_outside_the_archive() {
    let d = tempfile::tempdir().unwrap();
    let r = canonicalize(d.path()).unwrap();
    let (scan, arch, id) = archived_batch(&r, &[("a.txt", b"A"), ("sub/b.txt", b"B")]);
    assert_eq!(undo_file(&arch, &id, &scan.join("a.txt")).unwrap().restored, 1);
    assert_eq!(undo_batch(&arch, &id).unwrap().restored, 1);
    assert!(scan.join("a.txt").exists() && scan.join("sub/b.txt").exists());
    // a rules batch: the destination is a folder of the user's choosing, not the archive
    let src = r.join("inbox");
    w(&src, "x.pdf", b"PDF!");
    let dest = r.join("Documents/PDFs/x.pdf");
    let plan = ArchivePlan {
        batch_id: "rules-1".into(),
        moves: vec![PlannedMove { from: src.join("x.pdf"), to: dest.clone(), size: 4 }],
        rejected: vec![],
        total_bytes: 4,
    };
    let ex = execute_archive_labeled(&plan, &arch, Some("Rules: PDFs".into())).unwrap();
    assert_eq!(ex.moved, 1, "{ex:?}");
    assert!(dest.exists());
    assert_eq!(undo_batch(&arch, "rules-1").unwrap().restored, 1);
    assert!(src.join("x.pdf").exists() && !dest.exists());
}
