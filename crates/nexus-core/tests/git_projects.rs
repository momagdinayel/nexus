#![allow(unused_imports)]

mod common;
use common::{
    archived_batch, consent, dupes_for, facts, fake, fe, folders, git_in, git_ok, leak_scan, make_symlink, many_projects_with_repeated_content, names, proj,
    rule, scan, scan_files, set_mtime, w, write_rules, DAY, NOW,
};
use nexus_core::*;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

#[test]
fn a_linked_worktree_or_submodule_whose_dot_git_is_a_file_counts_as_a_git_project() {
    // `git worktree add` and submodules leave a FILE named .git ("gitdir: ..."), not a folder.
    // Treating only a .git folder as a repository told people their worktrees were "not under Git".
    let d = tempfile::tempdir().unwrap();
    let r = canonicalize(d.path()).unwrap();
    w(&r, "main/.git/HEAD", b"ref: refs/heads/main\n");
    w(&r, "main/package.json", b"{}");
    w(&r, "linked/.git", b"gitdir: /somewhere/main/.git/worktrees/linked\n");
    w(&r, "linked/package.json", b"{}");
    w(&r, "plain/package.json", b"{}");
    // a file that merely has .git in its name, or a folder-less note, is not a repository
    w(&r, "notes/.gitignore", b"target\n");
    w(&r, "notes/package.json", b"{}");
    let rep = scan(&r);
    let by = |n: &str| find_projects(&rep.files, &rep.git_roots).into_iter().find(|p| p.name == n).unwrap_or_else(|| panic!("no project {n}"));
    assert!(by("main").has_git, "a normal repository");
    assert!(by("linked").has_git, "a linked worktree (.git is a file)");
    assert!(!by("plain").has_git);
    assert!(!by("notes").has_git, ".gitignore is not a repository");
}

#[test]
fn saving_the_rules_or_pins_from_many_threads_at_once_never_fails_and_never_corrupts_the_file() {
    // The app, a second window and the command line can all save the same file. They used to write
    // one shared temporary name, so a rename could find the file already gone (an error shown to
    // the user) or one writer could cut another's data short.
    let d = tempfile::tempdir().unwrap();
    let r = canonicalize(d.path()).unwrap();
    let rules_file = r.join("rules.json");
    let pins_file = r.join("pins.json");
    let folder = r.join("F");
    fs::create_dir_all(&folder).unwrap();
    let start = std::sync::Arc::new(std::sync::Barrier::new(12));
    let hs: Vec<_> = (0..12)
        .map(|t| {
            let (rf, pf, fo, st) = (rules_file.clone(), pins_file.clone(), folder.clone(), start.clone());
            std::thread::spawn(move || {
                st.wait();
                let mut errors = Vec::new();
                for i in 0..60 {
                    let mut set = RuleSet::default();
                    let mut rl = rule(&format!("r-{t}-{i}"), &fo, &fo.join("to"));
                    rl.extensions = vec!["pdf".into()];
                    set.rules.push(rl);
                    if let Err(e) = save_rules(&rf, &set) {
                        errors.push(format!("rules: {e}"));
                    }
                    let mut p = Pins::default();
                    p.paths.push(fo.clone());
                    if let Err(e) = save_pins(&pf, &p) {
                        errors.push(format!("pins: {e}"));
                    }
                }
                errors
            })
        })
        .collect();
    let errors: Vec<String> = hs.into_iter().flat_map(|h| h.join().unwrap()).collect();
    assert!(errors.is_empty(), "{} saves failed, e.g. {:?}", errors.len(), &errors[..errors.len().min(3)]);
    // whatever won, the files are whole and valid
    let loaded = load_rules(&rules_file).expect("rules.json must be valid JSON after the race");
    assert_eq!(loaded.rules.len(), 1);
    assert_eq!(load_pins(&pins_file).paths.len(), 1);
    let leftovers: Vec<_> = fs::read_dir(&r).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).filter(|n| n.contains(".tmp")).collect();
    assert!(leftovers.is_empty(), "temporary files left behind: {leftovers:?}");
}

#[test]
fn archive_beside_extracted_folder_is_flagged() {
    let d = tempfile::tempdir().unwrap();
    w(d.path(), "Apidog.zip", b"zipbytes");
    w(d.path(), "Apidog/readme.txt", b"hi");
    let r = scan(d.path());
    let s = find_similar(&r.files);
    assert!(s.iter().any(|g| g.kind == SimilarKind::ArchiveBesideFolder));
}

#[test]
fn projects_and_git_are_discovered() {
    let d = tempfile::tempdir().unwrap();
    w(d.path(), "shop/package.json", b"{}");
    w(d.path(), "shop/tsconfig.json", b"{}");
    w(d.path(), "shop/.git/HEAD", b"ref");
    w(d.path(), "api/pom.xml", b"<p/>");
    let r = scan(d.path());
    let p = find_projects(&r.files, &r.git_roots);
    let shop = p.iter().find(|p| p.name == "shop").expect("shop");
    assert!(shop.has_git);
    assert!(shop.stack.contains(&"Node/JS".to_string()));
    let api = p.iter().find(|p| p.name == "api").expect("api");
    assert!(!api.has_git);
}

#[test]
fn noise_groups_are_flagged_but_real_groups_are_not() {
    let d = tempfile::tempdir().unwrap();
    w(d.path(), "a/.DS_Store", b"junkjunk");
    w(d.path(), "b/.DS_Store", b"junkjunk");
    w(d.path(), "a/x.jar.lastUpdated", b"stale");
    w(d.path(), "b/y.jar.lastUpdated", b"stale");
    w(d.path(), "a/real.pdf", b"real content");
    w(d.path(), "b/real_copy.pdf", b"real content");
    let r = scan(d.path());
    let rep = find_duplicates(&r.files, &mut HashCache::memory(), 1);
    assert_eq!(rep.groups.len(), 3);
    assert_eq!(rep.groups.iter().filter(|g| g.noise).count(), 2);
    let real: Vec<_> = rep.groups.iter().filter(|g| !g.noise).collect();
    assert_eq!(real.len(), 1);
    assert!(real[0].paths.iter().any(|p| p.ends_with("real.pdf")));
}

#[test]
fn partially_overlapping_folders_respect_the_threshold() {
    let d = tempfile::tempdir().unwrap();
    for i in 0..4 {
        w(d.path(), &format!("a/s{i}.txt"), format!("shared {i}").as_bytes());
        w(d.path(), &format!("b/s{i}.txt"), format!("shared {i}").as_bytes());
    }
    for i in 0..6 {
        w(d.path(), &format!("b/only{i}.txt"), format!("unique b {i}").as_bytes());
    }
    // 4 matched / 10 files in the larger folder = 0.4
    assert_eq!(folders(d.path(), 0.9, 3).len(), 0);
    assert_eq!(folders(d.path(), 0.3, 3).len(), 1);
}

#[test]
fn walk_reports_progress_counts() {
    let d = tempfile::tempdir().unwrap();
    for i in 0..600 {
        w(d.path(), &format!("d{}/f{i}.txt", i % 7), b"x");
    }
    let ctl = Arc::new(ScanControl::new());
    let roots = vec![canonicalize(d.path()).unwrap()];
    let r = walk_with(&roots, &ScanOptions::default(), &ctl).unwrap();
    assert_eq!(r.files.len(), 600);
    assert_eq!(ctl.snapshot().files_found, 600);
    assert_eq!(ctl.snapshot().phase, Phase::Walking);
}

#[test]
fn cancel_during_hashing_returns_cancelled_not_a_partial_report() {
    // Windows sleeps are ~15 ms, so the watcher spins instead, and the files are big enough
    // that hashing cannot finish before it fires.
    let d = tempfile::tempdir().unwrap();
    let big = vec![5u8; 128 * 1024 * 1024];
    for i in 0..3 {
        w(d.path(), &format!("copy{i}.bin"), &big);
    }
    let r = scan(d.path());
    let ctl = Arc::new(ScanControl::new());
    let c2 = Arc::clone(&ctl);
    // Cancel as soon as full hashing starts and some bytes have been read.
    let t = std::thread::spawn(move || {
        let start = std::time::Instant::now();
        while start.elapsed() < std::time::Duration::from_secs(30) {
            let s = c2.snapshot();
            if s.phase == Phase::HashingFull && s.bytes_done > 0 {
                c2.cancel();
                return;
            }
            std::thread::yield_now();
        }
        c2.cancel(); // safety net so the test cannot hang
    });
    let mut cache = HashCache::memory();
    let res = find_duplicates_with(&r.files, &mut cache, 1, &ctl);
    t.join().unwrap();
    assert_eq!(res.unwrap_err(), Cancelled, "must not return a half-finished duplicate report");
}

#[test]
fn files_in_a_project_folder_are_protected() {
    let d = tempfile::tempdir().unwrap();
    let root = canonicalize(d.path()).unwrap();
    let proj = root.join("my-app");
    w(&proj, "package.json", b"{}");
    w(&proj, "report.pdf", b"1");
    let mut r = rule("PDFs", &proj, &root.join("X"));
    r.extensions = vec!["pdf".into()];
    let plan = plan_rules(&RuleSet { rules: vec![r] }, &scan_files(&proj), now_unix());
    assert!(plan.moves.is_empty());
    assert!(plan.skipped.iter().any(|s| s.reason.contains("software project")), "{plan:?}");
}

#[test]
fn same_watch_and_destination_and_missing_folder_are_reported() {
    let d = tempfile::tempdir().unwrap();
    let root = canonicalize(d.path()).unwrap();
    let watch = root.join("W");
    w(&watch, "a.pdf", b"1");
    let mut same = rule("Same", &watch, &watch);
    same.extensions = vec!["pdf".into()];
    let mut missing = rule("Missing", &root.join("nope"), &root.join("X"));
    missing.extensions = vec!["pdf".into()];
    let plan = plan_rules(&RuleSet { rules: vec![same, missing] }, &scan_files(&watch), now_unix());
    assert!(plan.moves.is_empty());
    assert!(plan.rule_errors.iter().any(|e| e.contains("same folder")));
    assert!(plan.rule_errors.iter().any(|e| e.contains("folder not found")));
}

#[test]
fn shallow_listing_gives_the_same_plan_and_keeps_project_protection() {
    let d = tempfile::tempdir().unwrap();
    let root = canonicalize(d.path()).unwrap();
    let (watch, proj, dest) = (root.join("W"), root.join("proj"), root.join("X"));
    w(&watch, "a.pdf", b"1");
    w(&watch, "sub/deep.pdf", b"2");
    w(&proj, "package.json", b"{}");
    w(&proj, "spec.pdf", b"3");
    let mk = |dir: &Path| {
        let mut r = rule("PDF", dir, &dest);
        r.extensions = vec!["pdf".into()];
        RuleSet { rules: vec![r] }
    };

    // Normal folder: shallow listing sees only direct files and plans exactly the same moves.
    let set = mk(&watch);
    let shallow = list_watched_files(&set);
    assert_eq!(shallow.len(), 1, "direct files only: {shallow:?}");
    let a = plan_rules(&set, &shallow, now_unix());
    let b = plan_rules(&set, &scan_files(&watch), now_unix());
    let from = |p: &RulePlan| p.moves.iter().map(|m| m.from.clone()).collect::<Vec<_>>();
    assert_eq!(from(&a), from(&b));

    // Project folder: the marker file is a direct file, so protection still applies.
    let set = mk(&proj);
    let plan = plan_rules(&set, &list_watched_files(&set), now_unix());
    assert!(plan.moves.is_empty(), "{plan:?}");
    assert!(plan.skipped.iter().any(|s| s.reason.contains("software project")));

    // Disabled rules and missing folders list nothing and do not panic.
    let mut off = mk(&watch);
    off.rules[0].enabled = false;
    assert!(list_watched_files(&off).is_empty());
    assert!(list_watched_files(&mk(&root.join("nope"))).is_empty());
}

// ---------- monitor (menu-bar watcher) ----------

#[test]
fn check_now_counts_pending_files_and_reports_problems() {
    let d = tempfile::tempdir().unwrap();
    let root = canonicalize(d.path()).unwrap();
    let (watch, rules) = (root.join("W"), root.join("rules.json"));
    w(&watch, "a.pdf", b"1");
    w(&watch, "b.pdf", b"22");
    w(&watch, "c.txt", b"3");
    assert_eq!(check_now(&rules).pending, 0, "no rules file = nothing pending");
    write_rules(&rules, &watch, &root.join("X"));
    let st = check_now(&rules);
    assert_eq!((st.pending, st.pending_bytes), (2, 3));
    assert_eq!(st.watching, vec![watch.clone()]);
    fs::write(&rules, "{ broken").unwrap();
    assert!(!check_now(&rules).problems.is_empty(), "a broken rules file is surfaced");
}

#[cfg(unix)]
#[test]
fn a_folder_that_cannot_be_read_is_reported_not_silently_skipped() {
    use std::os::unix::fs::PermissionsExt;
    let d = tempfile::tempdir().unwrap();
    let root = canonicalize(d.path()).unwrap();
    w(&root, "ok/a.txt", b"same");
    w(&root, "locked/b.txt", b"same");
    fs::set_permissions(root.join("locked"), fs::Permissions::from_mode(0o000)).unwrap();
    let still_blocked = fs::read_dir(root.join("locked")).is_err(); // false when running as root
    let r = walk(std::slice::from_ref(&root), &ScanOptions::default());
    fs::set_permissions(root.join("locked"), fs::Permissions::from_mode(0o755)).unwrap();
    if !still_blocked {
        return;
    }
    assert!(r.files.iter().any(|f| f.path.ends_with("a.txt")), "readable files are still found");
    assert_eq!(r.skipped.len(), 1, "the folder that could not be read must be reported: {:?}", r.skipped);
    assert!(r.skipped[0].path.ends_with("locked"), "{:?}", r.skipped);
    assert!(!r.skipped[0].reason.is_empty());
}

#[test]
fn a_clean_scan_reports_nothing_skipped() {
    let d = tempfile::tempdir().unwrap();
    let root = canonicalize(d.path()).unwrap();
    w(&root, "a/x.txt", b"1");
    assert!(walk(std::slice::from_ref(&root), &ScanOptions::default()).skipped.is_empty());
}

#[cfg(unix)]
#[test]
fn a_chosen_folder_that_cannot_be_opened_at_all_is_reported() {
    // The user picks a folder and the OS refuses to list it. The scan must say so, not return
    // an empty, "clean" result.
    use std::os::unix::fs::PermissionsExt;
    let d = tempfile::tempdir().unwrap();
    let root = canonicalize(d.path()).unwrap().join("chosen");
    w(&root, "a.txt", b"x");
    fs::set_permissions(&root, fs::Permissions::from_mode(0o000)).unwrap();
    let blocked = fs::read_dir(&root).is_err(); // false when running as root
    let r = walk(std::slice::from_ref(&root), &ScanOptions::default());
    fs::set_permissions(&root, fs::Permissions::from_mode(0o755)).unwrap();
    if !blocked {
        return;
    }
    assert!(r.files.is_empty());
    assert_eq!(r.skipped.len(), 1, "{:?}", r.skipped);
    assert!(r.skipped[0].path.ends_with("chosen"), "{:?}", r.skipped);
}

// ---------- journal / rules writes, busy files, odd names ----------

#[test]
fn overlapping_scan_folders_do_not_list_a_file_twice() {
    let d = tempfile::tempdir().unwrap();
    let root = canonicalize(d.path()).unwrap();
    w(&root, "a.txt", b"same content here");
    w(&root, "sub/b.txt", b"same content here");
    // the user picked a folder AND one of its subfolders
    let r = walk(&[root.clone(), root.join("sub")], &ScanOptions::default());
    let mut paths: Vec<_> = r.files.iter().map(|f| f.path.clone()).collect();
    let before = paths.len();
    paths.sort();
    paths.dedup();
    assert_eq!(before, paths.len(), "each file must be listed once: {paths:?}");
    let rep = find_duplicates(&r.files, &mut HashCache::memory(), 1);
    assert_eq!(rep.groups.len(), 1);
    assert_eq!(rep.groups[0].paths.len(), 2, "a.txt and b.txt, not b.txt twice: {:?}", rep.groups[0].paths);
    assert_eq!(rep.groups[0].wasted_bytes, 17, "one extra copy of 17 bytes");
}

#[test]
fn a_file_that_disappears_between_the_walk_and_the_hash_is_reported_not_fatal() {
    let d = tempfile::tempdir().unwrap();
    let root = canonicalize(d.path()).unwrap();
    for i in 0..4 {
        w(&root, &format!("f{i}.bin"), &vec![7u8; 100_000]);
    }
    let r = walk(std::slice::from_ref(&root), &ScanOptions::default());
    fs::remove_file(root.join("f2.bin")).unwrap(); // gone after it was listed
    let rep = find_duplicates(&r.files, &mut HashCache::memory(), 1);
    assert_eq!(rep.unreadable.len(), 1, "{:?}", rep.unreadable);
    assert!(rep.unreadable[0].ends_with("f2.bin"));
    assert_eq!(rep.groups.len(), 1);
    assert_eq!(rep.groups[0].paths.len(), 3, "the three files that still exist");
}

// ---------- Project Hub (written before the code) ----------

#[test]
fn branch_and_remote_are_read_from_the_git_folder_without_running_git() {
    let d = tempfile::tempdir().unwrap();
    let root = canonicalize(d.path()).unwrap();
    w(&root, "p/.git/HEAD", b"ref: refs/heads/feature/login\n");
    w(
        &root,
        "p/.git/config",
        b"[core]\n\trepositoryformatversion = 0\n[remote \"origin\"]\n\turl = https://github.com/me/p.git\n\tfetch = +refs/heads/*:refs/remotes/origin/*\n",
    );
    let g = read_git_info(&root.join("p")).expect("a repo");
    assert_eq!(g.branch.as_deref(), Some("feature/login"));
    assert_eq!(g.remote.as_deref(), Some("https://github.com/me/p.git"));
    assert!(!g.detached);
}

#[test]
fn a_detached_head_and_a_missing_remote_are_reported_honestly() {
    let d = tempfile::tempdir().unwrap();
    let root = canonicalize(d.path()).unwrap();
    w(&root, "p/.git/HEAD", b"0123456789abcdef0123456789abcdef01234567\n");
    w(&root, "p/.git/config", b"[core]\n\tbare = false\n");
    let g = read_git_info(&root.join("p")).unwrap();
    assert!(g.detached);
    assert_eq!(g.branch, None);
    assert_eq!(g.remote, None);
    assert!(read_git_info(&root.join("no-repo-here")).is_none());
}

#[test]
fn a_worktree_or_submodule_git_file_is_followed() {
    let d = tempfile::tempdir().unwrap();
    let root = canonicalize(d.path()).unwrap();
    w(&root, "real/gitdir/HEAD", b"ref: refs/heads/main\n");
    w(&root, "real/gitdir/config", b"");
    w(&root, "wt/.git", format!("gitdir: {}\n", root.join("real/gitdir").display()).as_bytes());
    let g = read_git_info(&root.join("wt")).unwrap();
    assert_eq!(g.branch.as_deref(), Some("main"));
}

#[test]
fn an_oversized_or_garbage_git_config_does_not_break_or_blow_up() {
    let d = tempfile::tempdir().unwrap();
    let root = canonicalize(d.path()).unwrap();
    w(&root, "p/.git/HEAD", b"ref: refs/heads/main\n");
    w(&root, "p/.git/config", &vec![b'x'; 5 * 1024 * 1024]); // 5 MB of junk
    let g = read_git_info(&root.join("p")).unwrap();
    assert_eq!(g.branch.as_deref(), Some("main"));
    w(&root, "q/.git/HEAD", &[0xff, 0xfe, 0x00, 0x01]); // not text
    assert!(read_git_info(&root.join("q")).is_some_and(|g| g.branch.is_none()));
}

#[test]
fn last_modified_is_the_newest_file_in_the_project_and_ignores_build_output() {
    let d = tempfile::tempdir().unwrap();
    let root = canonicalize(d.path()).unwrap();
    w(&root, "p/src/a.java", b"1");
    w(&root, "p/node_modules/x/y.js", b"2");
    set_mtime(&root.join("p/src/a.java"), 10 * DAY);
    set_mtime(&root.join("p/node_modules/x/y.js"), 1); // very recent, but build junk
    let files = walk(std::slice::from_ref(&root), &ScanOptions { excludes: vec![] }).files;
    let p = proj(&root.join("p"), "p", false);
    let m = project_last_modified(&p, &files).expect("has files");
    let age_days = (now_unix() - m) / DAY;
    assert!((9..=11).contains(&age_days), "should be ~10 days, got {age_days}: dependency folders must not count");
}

#[test]
fn the_same_project_in_two_places_is_flagged_and_unrelated_ones_are_not() {
    let a = proj(Path::new("/h/Downloads/aca-testing-framework"), "aca-testing-framework", true);
    let b = proj(Path::new("/h/Documents/Codex/x/aca-testing-framework"), "aca-testing-framework", true);
    let c = proj(Path::new("/h/Desktop/book-store-tests"), "book-store-tests", false);
    let d = proj(Path::new("/h/Documents/Aca-Testing-Framework"), "Aca-Testing-Framework", false); // same name, different case
    let groups = find_repeated_projects(&[a.clone(), b.clone(), c.clone(), d.clone()]);
    assert_eq!(groups.len(), 1, "{groups:?}");
    assert_eq!(groups[0].name.to_lowercase(), "aca-testing-framework");
    assert_eq!(groups[0].paths.len(), 3);
    assert!(find_repeated_projects(&[c]).is_empty());
    assert!(find_repeated_projects(&[]).is_empty());
}

#[test]
fn generic_folder_names_are_not_called_repeated_projects() {
    // "app", "src" and "backend" appear in unrelated projects all the time
    let mk = |p: &str| proj(Path::new(p), Path::new(p).file_name().unwrap().to_str().unwrap(), false);
    assert!(find_repeated_projects(&[mk("/a/app"), mk("/b/app"), mk("/c/src"), mk("/d/src")]).is_empty());
}

#[test]
fn only_known_editors_can_be_requested_and_unknown_names_are_refused() {
    assert!(parse_opener("vscode").is_some());
    assert!(parse_opener("terminal").is_some());
    assert!(parse_opener("file_manager").is_some());
    for bad in ["", "rm -rf /", "code; ls", "VSCODE ", "../../bin/sh", "vscode --reuse-window", "idea\0"] {
        assert!(parse_opener(bad).is_none(), "{bad:?} must be refused");
    }
}

#[test]
fn opening_a_project_builds_a_fixed_argument_list_with_the_path_as_one_argument() {
    // A folder name full of shell characters must stay ONE argument and never reach a shell.
    let nasty = Path::new("/Users/me/proj; rm -rf ~ && $(whoami) `id` 'quote' \"dq\"");
    for opener in [Opener::VsCode, Opener::IntelliJ, Opener::Terminal, Opener::FileManager] {
        for os in ["macos", "windows", "linux"] {
            let cmd = plan_open(opener, nasty, os);
            assert!(!cmd.program.is_empty());
            assert!(
                cmd.args.iter().any(|a| a == nasty.to_str().unwrap() || a.ends_with(nasty.to_str().unwrap())),
                "{opener:?}/{os}: the path must appear whole in one argument: {:?}",
                cmd.args
            );
            for forbidden in ["sh", "bash", "zsh", "cmd", "powershell", "pwsh"] {
                assert!(
                    cmd.program != forbidden && !cmd.program.ends_with(&format!("/{forbidden}")),
                    "{opener:?}/{os}: must not go through a shell ({})",
                    cmd.program
                );
            }
            assert!(!cmd.args.iter().any(|a| a == "-c" || a == "/c" || a == "-Command"), "no inline-command flags: {:?}", cmd.args);
        }
    }
}

#[test]
fn a_path_that_looks_like_a_flag_cannot_be_smuggled_in() {
    // "-n" or "--eval" as a project folder name would otherwise be read as an option.
    let cmd = plan_open(Opener::VsCode, Path::new("/tmp/-n"), "linux");
    assert!(cmd.args.iter().all(|a| !a.starts_with('-') || a == "--"), "{:?}", cmd.args);
    let rel = plan_open(Opener::VsCode, Path::new("--folder-uri=evil"), "linux");
    assert!(rel.args.iter().filter(|a| a.contains("evil")).all(|a| !a.starts_with('-')), "{:?}", rel.args);
}

#[test]
fn a_repo_whose_config_can_run_programs_is_not_asked_for_its_status() {
    let d = tempfile::tempdir().unwrap();
    let root = canonicalize(d.path()).unwrap();
    for risky in ["fsmonitor = /tmp/evil.sh", "sshCommand = /tmp/evil", "hooksPath = /tmp/hooks", "editor = /tmp/evil", "pager = /tmp/evil"] {
        w(&root, "p/.git/HEAD", b"ref: refs/heads/main\n");
        w(&root, "p/.git/config", format!("[core]\n\t{risky}\n").as_bytes());
        assert!(!repo_config_is_safe(&root.join("p")), "{risky} can run a program");
    }
    w(&root, "p/.git/config", b"[filter \"lfs\"]\n\tclean = git-lfs clean -- %f\n");
    assert!(!repo_config_is_safe(&root.join("p")), "filters run programs too");
    w(&root, "p/.git/config", b"[core]\n\trepositoryformatversion = 0\n[remote \"origin\"]\n\turl = https://x/y.git\n[user]\n\tname = Me\n");
    assert!(repo_config_is_safe(&root.join("p")));
}

#[test]
fn git_status_counts_changes_and_never_modifies_the_repo() {
    if !git_ok() {
        return;
    }
    let d = tempfile::tempdir().unwrap();
    let root = canonicalize(d.path()).unwrap();
    let repo = root.join("r");
    fs::create_dir_all(&repo).unwrap();
    let run = |args: &[&str]| assert!(std::process::Command::new("git").args(args).current_dir(&repo).output().unwrap().status.success(), "{args:?}");
    run(&["init", "-q", "-b", "main"]);
    run(&["config", "user.email", "t@t"]);
    run(&["config", "user.name", "t"]);
    w(&repo, "a.txt", b"1");
    w(&repo, "b.txt", b"2");
    run(&["add", "."]);
    run(&["commit", "-q", "-m", "init"]);
    assert_eq!(check_changes(&repo).unwrap().changed, 0, "clean");
    w(&repo, "a.txt", b"changed");
    w(&repo, "new.txt", b"untracked");
    let c = check_changes(&repo).unwrap();
    assert_eq!(c.changed, 2, "{c:?}");
    // the check must not touch the index, refs or working tree
    let before = std::process::Command::new("git").args(["status", "--porcelain"]).current_dir(&repo).output().unwrap().stdout;
    let _ = check_changes(&repo);
    let after = std::process::Command::new("git").args(["status", "--porcelain"]).current_dir(&repo).output().unwrap().stdout;
    assert_eq!(before, after);
    assert_eq!(fs::read(repo.join("a.txt")).unwrap(), b"changed");
}

#[test]
fn a_folder_that_is_not_a_repo_or_has_a_risky_config_gives_a_clear_refusal_not_a_run() {
    let d = tempfile::tempdir().unwrap();
    let root = canonicalize(d.path()).unwrap();
    fs::create_dir_all(root.join("plain")).unwrap();
    assert!(check_changes(&root.join("plain")).is_err());
    w(&root, "bad/.git/HEAD", b"ref: refs/heads/main\n");
    w(&root, "bad/.git/config", b"[core]\n\tfsmonitor = /tmp/should-never-run.sh\n");
    let e = check_changes(&root.join("bad")).unwrap_err();
    assert!(e.starts_with("Not checked") && e.contains("run other programs"), "{e}");
    assert!(!Path::new("/tmp/should-never-run.sh").exists());
}

// ------------------------------------------------------------------ Home dashboard

#[test]
fn config_includes_are_refused_because_the_included_file_is_not_inspected() {
    let d = tempfile::tempdir().unwrap();
    let root = canonicalize(d.path()).unwrap();
    w(&root, "p/.git/HEAD", b"ref: refs/heads/main\n");
    for cfg in ["[include]\n\tpath = ../evil.cfg\n", "[includeIf \"gitdir:/x/\"]\n\tpath = evil.cfg\n", "[INCLUDE]\n\tpath = x\n"] {
        w(&root, "p/.git/config", cfg.as_bytes());
        assert!(!repo_config_is_safe(&root.join("p")), "{cfg}");
    }
}

#[test]
fn a_worktrees_real_config_lives_in_the_main_repo_and_is_checked_there() {
    let d = tempfile::tempdir().unwrap();
    let root = canonicalize(d.path()).unwrap();
    // main repo with a risky config, and a linked worktree pointing at it
    w(&root, "main/.git/HEAD", b"ref: refs/heads/main\n");
    w(&root, "main/.git/config", b"[core]\n\tfsmonitor = /tmp/evil\n");
    w(&root, "main/.git/worktrees/wt/HEAD", b"ref: refs/heads/wt\n");
    w(&root, "main/.git/worktrees/wt/commondir", b"../..\n");
    let gd = root.join("main/.git/worktrees/wt");
    w(&root, "wt/.git", format!("gitdir: {}\n", gd.display()).as_bytes());
    assert!(!repo_config_is_safe(&root.join("wt")), "the shared config is risky");
    // and a clean shared config is fine
    w(&root, "main/.git/config", b"[core]\n\tbare = false\n");
    assert!(repo_config_is_safe(&root.join("wt")));
    // a per-worktree config file is not inspected, so it is refused
    w(&root, "main/.git/worktrees/wt/config.worktree", b"[core]\n\tfsmonitor = x\n");
    assert!(!repo_config_is_safe(&root.join("wt")));
}

// Unix only: the planted program is a shell script, and a Windows path written into a git config
// file needs escaping, so on Windows this test would either fail to set up or prove nothing.
#[cfg(unix)]
#[test]
fn status_is_asked_to_ignore_submodules_whose_own_config_is_not_checked() {
    if !git_ok() {
        return;
    }
    let d = tempfile::tempdir().unwrap();
    let root = canonicalize(d.path()).unwrap();
    let run = |dir: &Path, args: &[&str]| {
        let o = std::process::Command::new("git")
            .args(args)
            .current_dir(dir)
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_AUTHOR_NAME", "t")
            .env("GIT_AUTHOR_EMAIL", "t@t")
            .env("GIT_COMMITTER_NAME", "t")
            .env("GIT_COMMITTER_EMAIL", "t@t")
            .output()
            .unwrap();
        assert!(o.status.success(), "{args:?}: {}", String::from_utf8_lossy(&o.stderr));
    };
    // a repo whose "submodule" is a nested repo with a program-running config and a marker file
    let marker = root.join("RAN");
    let evil = root.join("evil.sh");
    fs::write(&evil, format!("#!/bin/sh\ntouch '{}'\n", marker.display())).unwrap();
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&evil, fs::Permissions::from_mode(0o755)).unwrap();
    }
    fs::create_dir_all(root.join("outer/sub")).unwrap();
    run(&root.join("outer"), &["init", "-q"]);
    run(&root.join("outer/sub"), &["init", "-q"]);
    fs::write(root.join("outer/sub/f"), "x").unwrap();
    run(&root.join("outer/sub"), &["add", "f"]);
    run(&root.join("outer/sub"), &["commit", "-qm", "c"]);
    run(&root.join("outer"), &["add", "sub"]);
    run(&root.join("outer"), &["commit", "-qm", "c"]);
    fs::write(root.join("outer/sub/f"), "changed").unwrap(); // makes the submodule dirty
    let cfg = root.join("outer/sub/.git/config");
    let mut c = fs::read_to_string(&cfg).unwrap();
    c.push_str(&format!("[core]\n\tfsmonitor = {}\n", evil.display()));
    fs::write(&cfg, c).unwrap();
    let r = check_changes(&root.join("outer"));
    assert!(r.is_ok(), "{r:?}");
    assert!(!marker.exists(), "the nested repo's fsmonitor program must never run");
}

#[cfg(unix)]
#[test]
fn a_launcher_that_fails_is_reported_and_one_that_works_is_not() {
    let ok = OpenCommand { program: "true".into(), args: vec![] };
    let bad = OpenCommand { program: "false".into(), args: vec![] };
    assert!(run_open_checked(&ok, true).is_ok());
    let e = run_open_checked(&bad, true).unwrap_err();
    assert!(e.contains("could not be opened"), "{e}");
    // programs whose exit code means nothing are not judged by it
    assert!(run_open_checked(&bad, false).is_ok());
    let missing = OpenCommand { program: "definitely-not-a-program-xyz".into(), args: vec![] };
    assert!(run_open_checked(&missing, true).unwrap_err().contains("was not found"));
    assert!(run_open_checked(&missing, false).unwrap_err().contains("was not found"));
}

#[test]
fn on_windows_vs_code_is_started_by_its_real_file_name() {
    // A bare `code` is never found on Windows: the launcher is code.cmd.
    assert_eq!(plan_open(Opener::VsCode, Path::new(r"C:\Users\Me\p"), "windows").program, "code.cmd");
    assert_eq!(plan_open(Opener::VsCode, Path::new("/home/me/p"), "linux").program, "code");
}

// ======================================================================= v0.2 features

// ---- 8. what changed since last scan
#[test]
fn snapshot_diff_reports_new_large_files_growth_and_totals() {
    let mb = 1024 * 1024u64;
    let roots = vec![PathBuf::from("/h/Code")];
    let old_files = vec![fe("/h/Code/a/big.iso", 600 * mb, 1), fe("/h/Code/a/x.txt", 10, 1), fe("/h/Code/b/gone.zip", 70 * mb, 1)];
    let new_files = vec![
        fe("/h/Code/a/big.iso", 600 * mb, 1),
        fe("/h/Code/a/x.txt", 10, 1),
        fe("/h/Code/a/new.mov", 300 * mb, 2), // new large file, folder a grew by 300 MB
        fe("/h/Code/c/small.txt", 5, 2),
    ];
    let old = take_snapshot(&old_files, &roots, 1000, 100);
    let new = take_snapshot(&new_files, &roots, 4000, 200);
    let r = diff_snapshots(Some(&old), &new);
    assert_eq!(r.since, Some(100));
    assert_eq!(r.new_large.len(), 1);
    assert!(r.new_large[0].0.ends_with("new.mov"));
    assert_eq!(r.gone_large, 1, "gone.zip is no longer there");
    assert_eq!(r.grown.len(), 1);
    assert!(r.grown[0].path.ends_with("a") && r.grown[0].to - r.grown[0].from == 300 * mb);
    assert_eq!(r.files_delta, 1);
    assert_eq!(r.wasted_delta, 3000);
    // nothing earlier -> an empty report, not an error and not "everything is new"
    let first = diff_snapshots(None, &new);
    assert_eq!(first.since, None);
    assert!(first.new_large.is_empty() && first.grown.is_empty());
}

// ---- 3. pins
#[test]
fn pins_dedupe_cap_validate_and_survive_damage() {
    let d = tempfile::tempdir().unwrap();
    let r = canonicalize(d.path()).unwrap();
    fs::create_dir_all(r.join("a")).unwrap();
    w(&r, "file.txt", b"x");
    let mut p = Pins::default();
    add_pin(&mut p, &r.join("a")).unwrap();
    add_pin(&mut p, &r.join("a")).unwrap();
    add_pin(&mut p, &r.join("a/../a")).unwrap();
    assert_eq!(p.paths.len(), 1, "the same folder in other spellings is pinned once");
    assert!(add_pin(&mut p, &r.join("file.txt")).is_err(), "a file cannot be pinned");
    assert!(add_pin(&mut p, &r.join("missing")).is_err());
    for i in 0..MAX_PINS {
        let f = r.join(format!("f{i}"));
        fs::create_dir_all(&f).unwrap();
        let _ = add_pin(&mut p, &f);
    }
    assert_eq!(p.paths.len(), MAX_PINS);
    assert!(add_pin(&mut p, &r).unwrap_err().contains("up to"));
    remove_pin(&mut p, &r.join("a"));
    assert!(!p.paths.iter().any(|x| x.ends_with("a")));
    let file = pins_file(&r.join("data"));
    save_pins(&file, &p).unwrap();
    assert_eq!(load_pins(&file), p);
    fs::write(&file, b"\xEF\xBB\xBF{\"paths\": []}").unwrap();
    assert!(load_pins(&file).paths.is_empty(), "a BOM from Notepad is accepted");
    fs::write(&file, b"{ not json").unwrap();
    assert!(load_pins(&file).paths.is_empty());
    assert_eq!(fs::read(&file).unwrap(), b"{ not json", "a damaged file is never overwritten by loading it");
    // an unknown field makes the whole file untrusted: its (otherwise valid) pins are not used
    let good = r.join("a");
    fs::write(&file, format!(r#"{{"paths":[{:?}],"run":"evil"}}"#, good.to_str().unwrap()).as_bytes()).unwrap();
    assert!(load_pins(&file).paths.is_empty(), "unknown fields are refused");
    fs::write(&file, format!(r#"{{"paths":[{:?}]}}"#, good.to_str().unwrap()).as_bytes()).unwrap();
    assert_eq!(load_pins(&file).paths.len(), 1, "control: the same file without the extra field loads");
}

#[test]
fn hygiene_reports_uncommitted_and_unpushed_work_and_treats_no_upstream_as_unknown() {
    if !git_ok() {
        return;
    }
    let d = tempfile::tempdir().unwrap();
    let r = canonicalize(d.path()).unwrap();
    // a "remote" and a clone of it
    fs::create_dir_all(r.join("remote.git")).unwrap();
    git_in(&r.join("remote.git"), &["init", "-q", "--bare", "-b", "main"]);
    fs::create_dir_all(r.join("work")).unwrap();
    git_in(&r.join("work"), &["init", "-q", "-b", "main"]);
    git_in(&r.join("work"), &["remote", "add", "origin", r.join("remote.git").to_str().unwrap()]);
    w(&r, "work/a.txt", b"1");
    git_in(&r.join("work"), &["add", "a.txt"]);
    git_in(&r.join("work"), &["commit", "-qm", "one"]);
    // no upstream yet -> unknown, never "0"
    assert_eq!(unpushed_commits(&r.join("work")).unwrap(), None);
    git_in(&r.join("work"), &["push", "-q", "-u", "origin", "main"]);
    assert_eq!(unpushed_commits(&r.join("work")).unwrap(), Some(0));
    w(&r, "work/a.txt", b"2");
    git_in(&r.join("work"), &["commit", "-qam", "two"]);
    w(&r, "work/new.txt", b"n");
    let h = hygiene_all(&[r.join("work").as_path()]);
    assert_eq!(h.len(), 1);
    assert_eq!((h[0].changed, h[0].unpushed, h[0].problem.clone()), (Some(1), Some(1), None), "{:?}", h[0]);
}

#[test]
fn hygiene_reports_a_problem_per_project_and_never_stops_at_the_first() {
    let d = tempfile::tempdir().unwrap();
    let r = canonicalize(d.path()).unwrap();
    w(&r, "notgit/x", b"1");
    w(&r, "risky/.git/HEAD", b"ref: refs/heads/main\n");
    w(&r, "risky/.git/config", b"[core]\n\tfsmonitor = /tmp/evil\n");
    let list = [r.join("notgit"), r.join("risky")];
    let refs: Vec<&Path> = list.iter().map(|p| p.as_path()).collect();
    let h = hygiene_all(&refs);
    assert_eq!(h.len(), 2);
    assert!(h[0].problem.as_deref().unwrap().contains("not a git repository"));
    assert!(h[1].problem.as_deref().unwrap().contains("run other programs"));
    assert!(hygiene_all(&[]).is_empty());
}

#[test]
fn unusual_repositories_are_flagged_only_where_they_are_really_odd() {
    let home = PathBuf::from("/Users/me");
    let mk = |p: &str, git: bool| Project { name: "x".into(), path: PathBuf::from(p), stack: vec![], has_git: git };
    let projects = vec![mk("/Users/me", true), mk("/Users/me/Downloads", true), mk("/Users/me/Code/app", true), mk("/Users/me/Desktop", false)];
    let u = unusual_repos(&projects, &home);
    assert_eq!(u.len(), 2);
    assert!(u[0].1.contains("home folder") && u[1].1.contains("unrelated"));
    assert!(unusual_repos(&[], &home).is_empty());
}

#[cfg(unix)]
#[test]
fn a_git_command_that_hangs_is_stopped_at_the_time_limit() {
    // A stand-in program that never finishes: the limit must kill it and say so.
    let d = tempfile::tempdir().unwrap();
    let r = canonicalize(d.path()).unwrap();
    let started = std::time::Instant::now();
    let res = nexus_core::hub::run_program_for_test("sleep", &r, &["30"], std::time::Duration::from_millis(300));
    let took = started.elapsed();
    let e = res.unwrap_err();
    assert!(e.contains("took too long"), "{e}");
    assert!(took < std::time::Duration::from_secs(5), "must stop near the limit, took {took:?}");
    // and a program that finishes in time is not affected
    assert!(nexus_core::hub::run_program_for_test("true", &r, &[], std::time::Duration::from_secs(10)).is_ok());
    // a missing program is a clear message
    let e = nexus_core::hub::run_program_for_test("no-such-git-xyz", &r, &[], std::time::Duration::from_secs(1)).unwrap_err();
    assert!(e.contains("not installed"), "{e}");
}

// ---- security review round 1 for v0.2

#[test]
fn upstream_check_is_refused_for_repos_whose_config_could_run_programs() {
    let d = tempfile::tempdir().unwrap();
    let r = canonicalize(d.path()).unwrap();
    w(&r, "p/.git/HEAD", b"ref: refs/heads/main\n");
    w(&r, "p/.git/config", b"[core]\n\tfsmonitor = /tmp/evil\n[branch \"main\"]\n\tremote = origin\n");
    let e = unpushed_commits(&r.join("p")).unwrap_err();
    assert!(e.contains("run other programs"), "{e}");
}

#[test]
fn a_pin_is_a_folder_never_a_command_and_shell_text_stays_text() {
    let d = tempfile::tempdir().unwrap();
    let r = canonicalize(d.path()).unwrap();
    let nasty = r.join("a; rm -rf ~ && $(whoami) `id`");
    fs::create_dir_all(&nasty).unwrap();
    let mut p = Pins::default();
    add_pin(&mut p, &nasty).unwrap();
    // opening it builds a one-argument file-manager command
    let cmd = plan_open(Opener::FileManager, &p.paths[0], "macos");
    assert_eq!(cmd.program, "open");
    assert_eq!(cmd.args.last().unwrap(), p.paths[0].to_str().unwrap());
    assert_eq!(cmd.args.iter().filter(|a| a.contains("rm -rf")).count(), 1, "the whole name is ONE argument");
}

#[test]
fn compare_will_not_follow_a_symlink_to_somewhere_else_silently_but_reports_a_plain_error_or_result() {
    // A symlink inside a scanned folder pointing at a file elsewhere: the scan never lists
    // symlinks (so the app cannot be asked to compare one), but the function itself must still
    // behave sanely if handed one.
    let d = tempfile::tempdir().unwrap();
    let r = canonicalize(d.path()).unwrap();
    w(&r, "real.txt", b"hello");
    if make_symlink(&r.join("real.txt"), &r.join("link.txt")) {
        let c = compare_files(&r.join("real.txt"), &r.join("link.txt")).unwrap();
        assert!(c.identical);
    }
}

// ---- edge-case round 2 for v0.2 (each written to FAIL first if the case is mishandled)

#[test]
fn hygiene_with_a_missing_folder_reports_a_problem_and_never_panics() {
    let h = hygiene_all(&[Path::new("/definitely/not/here")]);
    assert_eq!(h.len(), 1);
    assert!(h[0].problem.is_some() && h[0].changed.is_none());
}

#[test]
fn a_detached_head_has_no_upstream_and_is_reported_as_unknown_not_zero() {
    if !git_ok() {
        return;
    }
    let d = tempfile::tempdir().unwrap();
    let r = canonicalize(d.path()).unwrap();
    fs::create_dir_all(r.join("p")).unwrap();
    git_in(&r.join("p"), &["init", "-q", "-b", "main"]);
    w(&r, "p/a", b"1");
    git_in(&r.join("p"), &["add", "a"]);
    git_in(&r.join("p"), &["commit", "-qm", "c"]);
    git_in(&r.join("p"), &["checkout", "-q", "--detach"]);
    assert_eq!(unpushed_commits(&r.join("p")).unwrap(), None);
}

#[test]
fn an_empty_repository_with_no_commits_is_handled() {
    if !git_ok() {
        return;
    }
    let d = tempfile::tempdir().unwrap();
    let r = canonicalize(d.path()).unwrap();
    fs::create_dir_all(r.join("p")).unwrap();
    git_in(&r.join("p"), &["init", "-q"]);
    assert_eq!(unpushed_commits(&r.join("p")).unwrap(), None, "no commits yet: nothing to compare");
    w(&r, "p/new.txt", b"x");
    assert_eq!(check_changes(&r.join("p")).unwrap().changed, 1);
}

#[test]
fn pins_survive_a_folder_that_vanishes_and_a_huge_file() {
    let d = tempfile::tempdir().unwrap();
    let r = canonicalize(d.path()).unwrap();
    let f = pins_file(&r);
    fs::write(&f, vec![b' '; 2 * 1024 * 1024]).unwrap();
    assert!(load_pins(&f).paths.is_empty(), "an oversized file is ignored, not read into memory");
    let a = r.join("gone");
    fs::create_dir_all(&a).unwrap();
    let mut p = Pins::default();
    add_pin(&mut p, &a).unwrap();
    fs::remove_dir_all(&a).unwrap();
    remove_pin(&mut p, &a); // a folder that no longer exists can still be unpinned
    assert!(p.paths.is_empty());
}

#[test]
fn a_branch_whose_upstream_was_deleted_is_unknown_not_an_error() {
    if !git_ok() {
        return;
    }
    let d = tempfile::tempdir().unwrap();
    let r = canonicalize(d.path()).unwrap();
    fs::create_dir_all(r.join("remote.git")).unwrap();
    git_in(&r.join("remote.git"), &["init", "-q", "--bare", "-b", "main"]);
    fs::create_dir_all(r.join("w")).unwrap();
    git_in(&r.join("w"), &["init", "-q", "-b", "main"]);
    git_in(&r.join("w"), &["remote", "add", "origin", r.join("remote.git").to_str().unwrap()]);
    w(&r, "w/a", b"1");
    git_in(&r.join("w"), &["add", "a"]);
    git_in(&r.join("w"), &["commit", "-qm", "c"]);
    git_in(&r.join("w"), &["push", "-q", "-u", "origin", "main"]);
    // the remote branch disappears (merged and deleted on the server, then pruned)
    git_in(&r.join("w"), &["update-ref", "-d", "refs/remotes/origin/main"]);
    let res = unpushed_commits(&r.join("w"));
    assert_eq!(res, Ok(None), "an upstream that is gone means nothing to compare with: {res:?}");
}

#[test]
fn restore_reports_a_missing_archived_copy_and_a_missing_batch_plainly() {
    let d = tempfile::tempdir().unwrap();
    let r = canonicalize(d.path()).unwrap();
    let (scan, arch, id) = archived_batch(&r, &[("a.txt", b"A")]);
    let archived = list_batches(&arch).remove(0).moves[0].to.clone();
    fs::remove_file(&archived).unwrap();
    let res = undo_file(&arch, &id, &scan.join("a.txt")).unwrap();
    assert_eq!(res.restored, 0);
    assert!(res.failed[0].reason.contains("missing"), "{:?}", res.failed);
    assert!(undo_file(&arch, "no-such-batch", &scan.join("a.txt")).unwrap_err().contains("no such batch"));
}

#[test]
fn it_only_reads_inside_the_chosen_project_and_never_follows_a_link() {
    let d = tempfile::tempdir().unwrap();
    let r = canonicalize(d.path()).unwrap();
    let aws = fake(&["AKIA", "ABCDEFGH", "IJKLMNOP"]);
    w(&r, "p/inside.txt", format!("k={aws}\n").as_bytes());
    w(&r, "other/outside.txt", format!("k={aws}\n").as_bytes());
    let outside = r.join("elsewhere.txt");
    fs::write(&outside, format!("k={aws}\n")).unwrap();
    let linked = make_symlink(&outside, &r.join("p/link.txt"));
    let files = scan(&r).files;
    let rep = scan_project_for_secrets(&consent(), &r.join("p"), &files, &ScanControl::new()).unwrap();
    let names: Vec<_> = rep.findings.iter().map(|f| f.path.file_name().unwrap().to_str().unwrap().to_string()).collect();
    assert_eq!(names, vec!["inside.txt".to_string()], "only the project's own file: {names:?}");
    // even if a link is handed in directly, it is not read
    if linked {
        let hand = vec![FileEntry { path: r.join("p/link.txt"), size: 10, mtime: 0, identity: None }];
        let rep = scan_project_for_secrets(&consent(), &r.join("p"), &hand, &ScanControl::new()).unwrap();
        assert!(rep.findings.is_empty() && rep.files_skipped == 1, "{rep:?}");
    }
    // a folder that merely shares a name prefix is not "inside"
    w(&r, "p-other/x.txt", format!("k={aws}\n").as_bytes());
    let files = scan(&r).files;
    let rep = scan_project_for_secrets(&consent(), &r.join("p"), &files, &ScanControl::new()).unwrap();
    assert!(rep.findings.iter().all(|f| !f.path.to_string_lossy().contains("p-other")));
}

#[test]
fn it_can_be_cancelled_and_caps_what_it_reports() {
    let d = tempfile::tempdir().unwrap();
    let r = canonicalize(d.path()).unwrap();
    let aws = fake(&["AKIA", "ABCDEFGH", "IJKLMNOP"]);
    for i in 0..700 {
        w(&r, &format!("p/f{i}.txt"), format!("k={aws}\n").as_bytes());
    }
    let rep = leak_scan(&r);
    assert_eq!(rep.findings.len(), MAX_FINDINGS);
    assert!(rep.truncated);
    let ctl = ScanControl::new();
    ctl.cancel();
    let files = scan(&r).files;
    assert!(scan_project_for_secrets(&consent(), &r, &files, &ctl).is_err(), "a cancelled check stops");
}

#[test]
fn many_lines_in_one_file_report_each_line_once_and_stay_bounded() {
    let d = tempfile::tempdir().unwrap();
    let r = canonicalize(d.path()).unwrap();
    let aws = fake(&["AKIA", "ABCDEFGH", "IJKLMNOP"]);
    let text: String = (0..300).map(|i| format!("k{i}={aws}\n")).collect();
    w(&r, "p/many.txt", text.as_bytes());
    let rep = leak_scan(&r);
    assert_eq!(rep.findings.len(), 50, "per-file cap");
    assert!(rep.findings.windows(2).all(|p| p[0].line < p[1].line), "ordered, one per line");
    // Windows line endings do not change what is found or where
    w(&r, "q/crlf.txt", format!("a\r\nk={aws}\r\n").as_bytes());
    let rep = leak_scan(&r);
    assert!(rep.findings.iter().any(|f| f.path.ends_with("crlf.txt") && f.line == 2));
}

#[test]
fn the_values_in_the_report_are_never_anywhere_even_for_every_detector_kind() {
    let d = tempfile::tempdir().unwrap();
    let r = canonicalize(d.path()).unwrap();
    let samples = vec![
        fake(&["AKIA", "ZZZZYYYY", "XXXXWWWW"]),
        fake(&["gh", "o_", &"Q9z8".repeat(10)]),
        fake(&["github", "_pat_", &"Ab3_".repeat(10)]),
        fake(&["AIza", "SyA-1234567890abcdefghijklmnopqrstu"]),
        fake(&["eyJhbGciOiJIUzI1", "NiJ9.eyJzdWIiOiIxMjM0NTY3ODkw", "IiwibmFtZSI6.SflKxwRJSMeKKF2QT4fwpMeJf36POk6yJV"]),
        fake(&["sk-", "ant-api03-", &"Zx7q".repeat(8)]),
        fake(&["sk_", "live_", "51Habcdefghijklmnop"]),
        fake(&["Authorization: Bea", "rer ", "abcdEFGH1234.ijkl-5678mnop"]),
    ];
    for (i, s) in samples.iter().enumerate() {
        w(&r, &format!("p/s{i}.txt"), format!("x = {s}\n").as_bytes());
    }
    let rep = leak_scan(&r);
    assert_eq!(rep.findings.len(), samples.len(), "{:?}", rep.findings);
    let all = format!("{}{:?}", serde_json::to_string(&rep).unwrap(), rep);
    for s in &samples {
        let core: String = s.chars().skip(6).take(12).collect();
        assert!(!all.contains(&core), "a value fragment leaked: {core}");
    }
}

#[test]
fn the_backup_verdict_covers_every_combination_it_can_decide() {
    // fully pushed, clean
    assert_eq!(classify_backup(&facts(|_| {}), NOW).0, Risk::Ok);
    // no git
    assert_eq!(
        classify_backup(
            &facts(|f| {
                f.has_git = false;
                f.has_remote = false;
            }),
            NOW
        )
        .0,
        Risk::AtRisk
    );
    assert_eq!(
        classify_backup(
            &facts(|f| {
                f.has_git = false;
                f.has_remote = false;
                f.synced_by = Some("OneDrive");
            }),
            NOW
        )
        .0,
        Risk::Watch
    );
    // git but no remote
    assert_eq!(classify_backup(&facts(|f| f.has_remote = false), NOW).0, Risk::AtRisk);
    assert_eq!(
        classify_backup(
            &facts(|f| {
                f.has_remote = false;
                f.synced_by = Some("Dropbox");
            }),
            NOW
        )
        .0,
        Risk::Watch
    );
    // unpushed commits
    let (r, why) = classify_backup(&facts(|f| f.unpushed = Some(3)), NOW);
    assert_eq!(r, Risk::AtRisk);
    assert!(why[0].contains("3 commits not pushed"), "{why:?}");
    assert!(classify_backup(&facts(|f| f.unpushed = Some(1)), NOW).1[0].contains("1 commit not pushed"));
    // uncommitted: fresh = watch, old = at risk
    assert_eq!(classify_backup(&facts(|f| f.changed = Some(2)), NOW).0, Risk::Watch);
    assert_eq!(
        classify_backup(
            &facts(|f| {
                f.changed = Some(2);
                f.last_modified = Some(NOW - 20 * DAY);
            }),
            NOW
        )
        .0,
        Risk::AtRisk
    );
    assert_eq!(
        classify_backup(
            &facts(|f| {
                f.changed = Some(2);
                f.last_modified = Some(NOW - 14 * DAY);
            }),
            NOW
        )
        .0,
        Risk::AtRisk,
        "exactly 14 days counts"
    );
    assert_eq!(
        classify_backup(
            &facts(|f| {
                f.changed = Some(2);
                f.last_modified = Some(NOW - 13 * DAY);
            }),
            NOW
        )
        .0,
        Risk::Watch
    );
    // both problems: the worse one wins, and BOTH reasons are listed
    let (r, why) = classify_backup(
        &facts(|f| {
            f.unpushed = Some(2);
            f.changed = Some(1);
        }),
        NOW,
    );
    assert_eq!(r, Risk::AtRisk);
    assert_eq!(why.len(), 2);
    // a fresh uncommitted change must never LOWER an at-risk verdict from unpushed commits
    assert_eq!(
        classify_backup(
            &facts(|f| {
                f.unpushed = Some(5);
                f.changed = Some(1);
                f.last_modified = Some(NOW);
            }),
            NOW
        )
        .0,
        Risk::AtRisk
    );
    // no upstream: nothing to compare with, so "watch", never "ok"
    let (r, why) = classify_backup(&facts(|f| f.unpushed = None), NOW);
    assert_eq!(r, Risk::Watch);
    assert!(why[0].contains("no upstream"), "{why:?}");
    // unknown dates do not crash and do not make a clean project worse
    assert_eq!(classify_backup(&facts(|f| f.last_modified = None), NOW).0, Risk::Ok);
    assert_eq!(
        classify_backup(
            &facts(|f| {
                f.changed = Some(1);
                f.last_modified = None;
            }),
            NOW
        )
        .0,
        Risk::Watch
    );
}

#[test]
fn when_git_cannot_be_asked_the_verdict_says_so_and_still_uses_what_is_known() {
    let (r, why) = classify_backup(&facts(|f| f.problem = Some("Not checked: settings run other programs".into())), NOW);
    assert_eq!(r, Risk::Unknown);
    assert!(why[0].contains("Not checked"));
    // with no remote and no sync, that is bad whatever git would have said
    let (r, _) = classify_backup(
        &facts(|f| {
            f.problem = Some("x".into());
            f.has_remote = false;
        }),
        NOW,
    );
    assert_eq!(r, Risk::AtRisk);
    let (r, _) = classify_backup(
        &facts(|f| {
            f.problem = Some("x".into());
            f.has_remote = false;
            f.synced_by = Some("OneDrive");
        }),
        NOW,
    );
    assert_eq!(r, Risk::Unknown);
}

#[test]
fn the_verdict_never_says_backed_up_or_not_backed_up() {
    // It cannot see Time Machine or a company backup, so it must not claim either way.
    let mut all = String::new();
    for f in [
        facts(|_| {}),
        facts(|f| f.has_remote = false),
        facts(|f| {
            f.has_git = false;
            f.has_remote = false;
        }),
        facts(|f| f.unpushed = None),
    ] {
        let (_, why) = classify_backup(&f, NOW);
        all.push_str(&why.join(" ").to_lowercase());
    }
    assert!(!all.contains("not backed up") && !all.contains("is backed up") && !all.contains("no backup"), "{all}");
}

#[test]
fn the_check_runs_over_real_projects_and_sorts_the_worst_first() {
    if !git_ok() {
        return;
    }
    let d = tempfile::tempdir().unwrap();
    let r = canonicalize(d.path()).unwrap();
    // 1: a repo with commits and no remote; 2: a plain folder; 3: a clean repo with a pushed remote
    fs::create_dir_all(r.join("code/localonly")).unwrap();
    git_in(&r.join("code/localonly"), &["init", "-q", "-b", "main"]);
    w(&r, "code/localonly/package.json", b"{}");
    git_in(&r.join("code/localonly"), &["add", "."]);
    git_in(&r.join("code/localonly"), &["commit", "-qm", "c"]);
    w(&r, "code/plain/package.json", b"{}");
    fs::create_dir_all(r.join("remote.git")).unwrap();
    git_in(&r.join("remote.git"), &["init", "-q", "--bare", "-b", "main"]);
    fs::create_dir_all(r.join("code/pushed")).unwrap();
    git_in(&r.join("code/pushed"), &["init", "-q", "-b", "main"]);
    w(&r, "code/pushed/package.json", b"{}");
    git_in(&r.join("code/pushed"), &["add", "."]);
    git_in(&r.join("code/pushed"), &["commit", "-qm", "c"]);
    git_in(&r.join("code/pushed"), &["remote", "add", "origin", r.join("remote.git").to_str().unwrap()]);
    git_in(&r.join("code/pushed"), &["push", "-q", "-u", "origin", "main"]);
    let wk = walk(&[r.join("code")], &ScanOptions::default());
    let projects = find_projects(&wk.files, &wk.git_roots);
    assert_eq!(projects.len(), 3);
    let out = backup_check(&projects, &wk.files, &r.join("home-elsewhere"), now_unix() + 60);
    let order: Vec<_> = out.iter().map(|i| (i.name.as_str(), i.risk)).collect();
    assert_eq!(order[0].1, Risk::AtRisk);
    assert_eq!(order[1].1, Risk::AtRisk);
    assert_eq!(order[2], ("pushed", Risk::Ok), "{order:?}");
    assert!(out.iter().all(|i| !i.reasons.is_empty()), "every verdict carries a reason");
    assert!(backup_check(&[], &[], &r, 0).is_empty());
}

#[test]
fn the_summary_text_says_only_true_things_and_nothing_when_all_is_quiet() {
    let mb = 1024 * 1024u64;
    assert_eq!(summary_text(&SummaryFacts::default()), None, "nothing to say, no notification");
    assert_eq!(summary_text(&SummaryFacts { reclaimable_bytes: 99 * mb, ..Default::default() }), None, "under 100 MB is not worth a message");
    let (t, b) =
        summary_text(&SummaryFacts { projects_at_risk: 3, reclaimable_bytes: 1500 * mb, new_large_files: 1, rules_waiting: 40, disk_low: true }).unwrap();
    assert_eq!(t, "NEXUS weekly summary");
    assert!(b.starts_with("Your disk is getting full"), "{b}");
    for part in ["3 projects with work that exists only on this computer", "40 files waiting for your rules", "1.5 GB in duplicate copies", "1 new large file"]
    {
        assert!(b.contains(part), "missing `{part}` in `{b}`");
    }
    assert!(b.ends_with('.'));
    let (_, one) = summary_text(&SummaryFacts { projects_at_risk: 1, rules_waiting: 1, ..Default::default() }).unwrap();
    assert!(one.contains("1 project with") && one.contains("1 file waiting"), "{one}");
    // it never claims a backup state
    assert!(!one.to_lowercase().contains("not backed up"));
}

#[test]
fn duplicate_folder_cost_grows_in_step_with_what_it_reports_not_with_the_square_of_it() {
    // Machine speed varies (a debug build on a busy CI box is 20x slower than a release build on a
    // laptop), so a fixed time limit proves nothing. What matters is how the cost GROWS. With 50
    // distinct contents shared by more and more projects, the number of reported pairs grows with
    // the square of the project count, so doubling the projects should cost about 4 times as much.
    // Comparing every reported pair with every other one (the old way) costs about 16 times.
    fn cost(n: usize) -> (std::time::Duration, usize) {
        let (files, roots) = many_projects_with_repeated_content(n, 50);
        let rep = dupes_for(&files);
        (0..3)
            .map(|_| {
                let t = std::time::Instant::now();
                let p = find_duplicate_folders(&files, &rep, &roots, 0.8, 3);
                (t.elapsed(), p.len())
            })
            .min()
            .unwrap()
    }
    let (t200, p200) = cost(200);
    let (t400, p400) = cost(400);
    assert!(p400 > p200 * 3, "the data must produce growing output: {p200} -> {p400}");
    let growth = t400.as_secs_f64() / t200.as_secs_f64().max(0.001);
    let output_growth = p400 as f64 / p200 as f64;
    assert!(
        growth < output_growth * 2.5 + 2.0,
        "doubling the projects multiplied the cost by {growth:.1} while the output grew {output_growth:.1}x: {t200:?} -> {t400:?}"
    );
    assert!(t400 < std::time::Duration::from_secs(60), "{t400:?}");
}

#[test]
fn rules_skip_files_being_written_symlinks_and_files_inside_projects_and_never_overwrite() {
    let d = tempfile::tempdir().unwrap();
    let r = canonicalize(d.path()).unwrap();
    let (watch, dest) = (r.join("W"), r.join("Sorted"));
    w(&watch, "ok.pdf", b"fine");
    w(&watch, "proj/package.json", b"{}");
    w(&watch, "proj/in-project.pdf", b"keep");
    w(&dest, "clash.pdf", b"existing");
    w(&watch, "clash.pdf", b"incoming");
    let link_ok = make_symlink(&r.join("ok.pdf"), &watch.join("link.pdf"));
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
    let names: Vec<_> = plan.moves.iter().map(|m| m.from.file_name().unwrap().to_str().unwrap().to_string()).collect();
    assert!(names.contains(&"ok.pdf".to_string()));
    assert!(!names.contains(&"link.pdf".to_string()) || !link_ok);
    assert!(!names.iter().any(|n| n == "in-project.pdf"), "files inside a project are never touched");
    let ex = execute_rule_plan(&plan, &r.join("arch")).unwrap();
    assert_eq!(fs::read(dest.join("clash.pdf")).unwrap(), b"existing", "an existing file is never overwritten");
    assert_eq!(fs::read(watch.join("clash.pdf")).unwrap(), b"incoming", "and the clashing file stays where it was");
    assert!(ex.moved >= 1);
}

#[cfg(unix)]
#[test]
fn unusual_file_system_states_never_panic_or_hang_any_scan_feature() {
    use std::os::unix::fs::PermissionsExt;
    let d = tempfile::tempdir().unwrap();
    let r = canonicalize(d.path()).unwrap();
    let scan = r.join("scan");
    w(&scan, "proj/package.json", b"{}");
    w(&scan, "proj/ok.txt", b"hello");
    w(&scan, "proj/unreadable.txt", b"secret = 'abc'");
    fs::set_permissions(scan.join("proj/unreadable.txt"), fs::Permissions::from_mode(0o000)).unwrap();
    w(&scan, "locked/inside.txt", b"x");
    fs::set_permissions(scan.join("locked"), fs::Permissions::from_mode(0o000)).unwrap();
    let _ = make_symlink(Path::new("/nonexistent/target"), &scan.join("broken-link"));
    let _ = make_symlink(&scan, &scan.join("loop"));
    // a named pipe (FIFO): opening it for reading would hang forever
    let fifo = scan.join("a-pipe");
    let ok = std::process::Command::new("mkfifo").arg(&fifo).status().map(|s| s.success()).unwrap_or(false);
    w(&scan, "proj/empty.txt", b"");
    w(&scan, "proj/cfg.properties", format!("k = {}\n", ["AKIA", "ABCDEFGH", "IJKLMNOP"].concat()).as_bytes());

    let t = std::time::Instant::now();
    let walk = walk(std::slice::from_ref(&scan), &ScanOptions::default());
    assert!(!walk.files.iter().any(|f| f.path.ends_with("a-pipe")) || !ok, "a pipe must not be listed as a file to read");
    let mut cache = HashCache::memory();
    let ctl = ScanControl::new();
    let dupes = find_duplicates_with(&walk.files, &mut cache, 1, &ctl).unwrap();
    let _ = (find_similar(&walk.files), find_projects(&walk.files, &walk.git_roots), find_secret_names(&walk.files));
    let _ = find_duplicate_folders(&walk.files, &dupes, std::slice::from_ref(&scan), 0.8, 3);
    let _ = find_similar_images(&walk.files, &mut cache, 6, &ctl).unwrap();
    let rep = scan_project_for_secrets(&consent(), &scan.join("proj"), &walk.files, &ctl).unwrap();
    assert!(rep.findings.iter().any(|f| f.path.ends_with("cfg.properties")), "the readable file is still checked");
    let _ = (search_files(&walk.files, "ok", 10), recent_files_in(&walk.files, std::slice::from_ref(&scan), now_unix(), 7, 10));
    let _ = backup_check(&find_projects(&walk.files, &walk.git_roots), &walk.files, &r, now_unix());
    assert!(t.elapsed() < std::time::Duration::from_secs(20), "took {:?}: something hung", t.elapsed());
    // the unreadable folder is REPORTED, never silently skipped
    assert!(walk.skipped.iter().any(|s| s.path.ends_with("locked")), "{:?}", walk.skipped);
    // restore permissions so the temp folder can be removed
    fs::set_permissions(scan.join("locked"), fs::Permissions::from_mode(0o755)).unwrap();
    fs::set_permissions(scan.join("proj/unreadable.txt"), fs::Permissions::from_mode(0o644)).unwrap();
}
