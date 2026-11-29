use nexus_core::*;
use std::fs;
use std::path::Path;

/// Returns false when the OS refuses to create the link (Windows without privilege).
fn make_symlink(target: &Path, link: &Path) -> bool {
    #[cfg(unix)]
    return std::os::unix::fs::symlink(target, link).is_ok();
    #[cfg(windows)]
    return std::os::windows::fs::symlink_file(target, link).is_ok();
    #[cfg(not(any(unix, windows)))]
    return false;
}

fn w(root: &Path, rel: &str, data: &[u8]) {
    let p = root.join(rel);
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    fs::write(p, data).unwrap();
}

fn scan(root: &Path) -> WalkResult {
    walk(&[root.canonicalize().unwrap()], &ScanOptions::default())
}

#[test]
fn identical_content_with_different_names_is_a_duplicate() {
    let d = tempfile::tempdir().unwrap();
    w(d.path(), "a/report.pdf", b"same content here");
    w(d.path(), "b/totally_different_name.bin", b"same content here");
    let r = scan(d.path());
    let rep = find_duplicates(&r.files, &mut HashCache::memory(), 1);
    assert_eq!(rep.groups.len(), 1);
    assert_eq!(rep.groups[0].paths.len(), 2);
}

#[test]
fn same_size_different_content_is_not_a_duplicate() {
    let d = tempfile::tempdir().unwrap();
    w(d.path(), "x.txt", b"aaaaaaaa");
    w(d.path(), "y.txt", b"bbbbbbbb");
    let r = scan(d.path());
    let rep = find_duplicates(&r.files, &mut HashCache::memory(), 1);
    assert!(rep.groups.is_empty());
}

#[test]
fn same_name_different_content_is_not_a_duplicate() {
    let d = tempfile::tempdir().unwrap();
    w(d.path(), "a/notes.txt", b"one");
    w(d.path(), "b/notes.txt", b"two!");
    let r = scan(d.path());
    assert!(find_duplicates(&r.files, &mut HashCache::memory(), 1).groups.is_empty());
}

#[test]
fn difference_after_the_partial_window_is_still_detected() {
    // Identical first 64 KiB, different tail: partial hash collides, full hash must not.
    let d = tempfile::tempdir().unwrap();
    let mut a = vec![7u8; 70_000];
    let mut b = a.clone();
    a[69_999] = 1;
    b[69_999] = 2;
    w(d.path(), "a.bin", &a);
    w(d.path(), "b.bin", &b);
    let r = scan(d.path());
    let rep = find_duplicates(&r.files, &mut HashCache::memory(), 1);
    assert!(rep.groups.is_empty());
    assert_eq!(rep.full_hashed, 2);
}

#[test]
fn zero_byte_files_are_ignored() {
    let d = tempfile::tempdir().unwrap();
    w(d.path(), "a", b"");
    w(d.path(), "b", b"");
    let r = scan(d.path());
    assert!(find_duplicates(&r.files, &mut HashCache::memory(), 1).groups.is_empty());
}

#[test]
fn second_scan_uses_cache_and_rehashes_changed_files() {
    let d = tempfile::tempdir().unwrap();
    let db = d.path().join("cache.db");
    let data = tempfile::tempdir().unwrap();
    w(data.path(), "a.bin", &[9u8; 5000]);
    w(data.path(), "b.bin", &[9u8; 5000]);

    let r = scan(data.path());
    let mut c = HashCache::open(&db).unwrap();
    let first = find_duplicates(&r.files, &mut c, 1);
    c.flush().unwrap();
    assert_eq!(first.full_hashed, 2);

    let r = scan(data.path());
    let mut c = HashCache::open(&db).unwrap();
    let second = find_duplicates(&r.files, &mut c, 1);
    assert_eq!(second.groups.len(), 1);
    assert_eq!(second.partial_hashed + second.full_hashed, 0, "everything cached");

    // Change a file's content and size: its cache entry must be discarded.
    w(data.path(), "b.bin", &[8u8; 5001]);
    let r = scan(data.path());
    let mut c = HashCache::open(&db).unwrap();
    let third = find_duplicates(&r.files, &mut c, 1);
    assert!(third.groups.is_empty());
}

#[test]
fn excluded_dirs_and_symlinks_are_not_followed() {
    let d = tempfile::tempdir().unwrap();
    w(d.path(), "node_modules/pkg/x.js", b"dep");
    w(d.path(), "real/file.txt", b"hello");
    let outside = tempfile::tempdir().unwrap();
    w(outside.path(), "secret_elsewhere.txt", b"outside");
    let _ = make_symlink(outside.path(), &d.path().join("link"));
    let r = scan(d.path());
    let has = |f: &dyn Fn(&Path) -> bool| r.files.iter().any(|e| f(&e.path));
    assert!(has(&|p| p.ends_with(Path::new("real").join("file.txt"))));
    assert!(!has(&|p| p.components().any(|c| c.as_os_str() == "node_modules")));
    assert!(!has(&|p| p.to_string_lossy().contains("secret_elsewhere")));
}

#[test]
fn similar_names_are_candidates_and_never_cross_folders() {
    let d = tempfile::tempdir().unwrap();
    w(d.path(), "ACA/Scope_v1.docx", b"1");
    w(d.path(), "ACA/Scope_v2.docx", b"22");
    w(d.path(), "ACA/Scope.docx", b"333");
    w(d.path(), "Other/Scope_v2.docx", b"4444");
    let r = scan(d.path());
    let s = find_similar(&r.files);
    let g: Vec<_> = s.iter().filter(|g| g.kind == SimilarKind::VersionedName).collect();
    assert_eq!(g.len(), 1);
    assert_eq!(g[0].paths.len(), 3);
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
fn secret_name_warnings_never_need_file_contents() {
    let d = tempfile::tempdir().unwrap();
    // Unreadable (mode 000) file: must still be flagged purely by name.
    w(d.path(), "config/legacy-db-credentials.json", b"TOPSECRET");
    w(d.path(), ".env", b"X=1");
    w(d.path(), "readme.md", b"hello");
    let r = scan(d.path());
    let s = find_secret_names(&r.files);
    assert_eq!(s.len(), 2);
    let json = serde_json::to_string(&s).unwrap();
    assert!(!json.contains("TOPSECRET"));
}

// ---------- noise filter ----------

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
fn mixed_noise_and_real_group_is_not_noise() {
    // Same bytes, one is ".DS_Store" and one is a normal file: keep it visible.
    let d = tempfile::tempdir().unwrap();
    w(d.path(), "a/.DS_Store", b"samebytes");
    w(d.path(), "b/notes.txt", b"samebytes");
    let r = scan(d.path());
    let rep = find_duplicates(&r.files, &mut HashCache::memory(), 1);
    assert_eq!(rep.groups.len(), 1);
    assert!(!rep.groups[0].noise);
}

// ---------- duplicate folders ----------

fn folders(root: &Path, min_sim: f64, min_files: usize) -> Vec<FolderPair> {
    let roots = vec![root.canonicalize().unwrap()];
    let r = walk(&roots, &ScanOptions::default());
    let rep = find_duplicates(&r.files, &mut HashCache::memory(), 1);
    find_duplicate_folders(&r.files, &rep, &roots, min_sim, min_files)
}

#[test]
fn mirrored_folders_are_detected_even_with_renamed_files() {
    let d = tempfile::tempdir().unwrap();
    for i in 0..5 {
        let body = format!("content number {i}");
        w(d.path(), &format!("repo1/lib/f{i}.jar"), body.as_bytes());
        w(d.path(), &format!("repo2/other/g{i}.jar"), body.as_bytes());
    }
    let pairs = folders(d.path(), 0.9, 3);
    assert_eq!(pairs.len(), 1, "{pairs:?}");
    let p = &pairs[0];
    assert_eq!(p.matched_files, 5);
    assert!((p.similarity - 1.0).abs() < 1e-9);
    assert!(p.a.ends_with("repo1") && p.b.ends_with("repo2"));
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
fn nested_pairs_are_pruned_to_the_outermost_pair() {
    let d = tempfile::tempdir().unwrap();
    for i in 0..4 {
        let body = format!("deep {i}");
        w(d.path(), &format!("x/sub/f{i}"), body.as_bytes());
        w(d.path(), &format!("y/sub/f{i}"), body.as_bytes());
    }
    let pairs = folders(d.path(), 0.9, 3);
    assert_eq!(pairs.len(), 1, "{pairs:?}");
    assert!(pairs[0].a.ends_with("x") && pairs[0].b.ends_with("y"));
}

#[test]
fn small_or_noise_only_overlap_is_ignored() {
    let d = tempfile::tempdir().unwrap();
    w(d.path(), "a/.DS_Store", b"junk");
    w(d.path(), "b/.DS_Store", b"junk");
    w(d.path(), "a/one.txt", b"same");
    w(d.path(), "b/one.txt", b"same");
    assert_eq!(folders(d.path(), 0.5, 3).len(), 0, "below min_files");
}

// ---------- archive / undo ----------

fn setup_archive() -> (tempfile::TempDir, PathBuf, PathBuf) {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap().join("scan");
    let archive = d.path().canonicalize().unwrap().join("_Archive");
    fs::create_dir_all(&root).unwrap();
    (d, root, archive)
}
use std::path::PathBuf;

#[test]
fn plan_touches_nothing() {
    let (_d, root, archive) = setup_archive();
    w(&root, "a.txt", b"hello");
    let plan = plan_archive(&[root.join("a.txt")], std::slice::from_ref(&root), &archive);
    assert_eq!(plan.moves.len(), 1);
    assert!(root.join("a.txt").exists());
    assert!(!archive.exists());
}

#[test]
fn archive_moves_files_and_undo_restores_them_exactly() {
    let (_d, root, archive) = setup_archive();
    w(&root, "docs/a.txt", b"alpha");
    w(&root, "docs/sub/b.txt", b"beta");
    let files = [root.join("docs/a.txt"), root.join("docs/sub/b.txt")];
    let plan = plan_archive(&files, std::slice::from_ref(&root), &archive);
    assert!(plan.rejected.is_empty());

    let res = execute_archive(&plan, &archive).unwrap();
    assert_eq!(res.moved, 2);
    assert!(res.failed.is_empty());
    assert!(!files[0].exists() && !files[1].exists());
    for m in &plan.moves {
        assert!(m.to.exists(), "archived copy missing: {:?}", m.to);
    }
    assert_eq!(list_batches(&archive).len(), 1);

    let un = undo_batch(&archive, &plan.batch_id).unwrap();
    assert_eq!(un.restored, 2);
    assert_eq!(fs::read(&files[0]).unwrap(), b"alpha");
    assert_eq!(fs::read(&files[1]).unwrap(), b"beta");
    assert!(list_batches(&archive)[0].undone);
}

#[test]
fn files_outside_chosen_folders_and_symlinks_are_rejected() {
    let (d, root, archive) = setup_archive();
    w(&root, "ok.txt", b"ok");
    let outside = d.path().canonicalize().unwrap().join("elsewhere.txt");
    fs::write(&outside, b"nope").unwrap();
    // Creating symlinks needs a privilege on Windows; if it is refused, skip only that part.
    let made_symlink = make_symlink(&root.join("ok.txt"), &root.join("link.txt"));

    let plan = plan_archive(
        &[outside.clone(), root.join("link.txt"), root.join("ok.txt"), PathBuf::from("relative.txt")],
        std::slice::from_ref(&root),
        &archive,
    );
    assert_eq!(plan.moves.len(), 1);
    let reasons: Vec<_> = plan.rejected.iter().map(|r| r.reason.as_str()).collect();
    assert_eq!(plan.rejected.len(), if made_symlink { 3 } else { 2 });
    assert!(reasons.iter().any(|r| r.contains("outside")));
    if made_symlink {
        assert!(reasons.iter().any(|r| r.contains("symlink")));
    } else {
        eprintln!("note: symlink creation not permitted here; symlink rejection not exercised");
    }
    assert!(reasons.iter().any(|r| r.contains("absolute")));
}

#[test]
fn undo_never_overwrites_a_file_that_reappeared() {
    let (_d, root, archive) = setup_archive();
    w(&root, "a.txt", b"original");
    let plan = plan_archive(&[root.join("a.txt")], std::slice::from_ref(&root), &archive);
    execute_archive(&plan, &archive).unwrap();
    // User creates a new file at the original path in the meantime.
    w(&root, "a.txt", b"NEW WORK");
    let un = undo_batch(&archive, &plan.batch_id).unwrap();
    assert_eq!(un.restored, 0);
    assert_eq!(un.failed.len(), 1);
    assert_eq!(fs::read(root.join("a.txt")).unwrap(), b"NEW WORK");
    assert_eq!(fs::read(&plan.moves[0].to).unwrap(), b"original", "still safe in archive");
}

#[test]
fn files_already_in_the_archive_are_not_archived_again() {
    let (_d, root, archive) = setup_archive();
    fs::create_dir_all(&archive).unwrap();
    // archive inside the allowed root is the dangerous case
    let nested_archive = root.join("_Archive");
    w(&root, "_Archive/old.txt", b"x");
    let plan = plan_archive(&[root.join("_Archive/old.txt")], std::slice::from_ref(&root), &nested_archive);
    assert!(plan.moves.is_empty());
    assert_eq!(plan.rejected.len(), 1);
}

#[test]
fn undo_rejects_path_tricks_in_batch_id() {
    let (_d, _root, archive) = setup_archive();
    assert!(undo_batch(&archive, "../../etc").is_err());
}

#[test]
fn archive_paths_are_short_and_relative_to_the_scan_root() {
    let (_d, root, archive) = setup_archive();
    w(&root, "deep/er/file.txt", b"x");
    let plan = plan_archive(&[root.join("deep/er/file.txt")], std::slice::from_ref(&root), &archive);
    let rel = plan.moves[0].to.strip_prefix(archive.join(&plan.batch_id)).unwrap();
    assert_eq!(rel, Path::new("scan/deep/er/file.txt"));
}

// ---------- progress and cancel ----------

use std::sync::Arc;

#[test]
fn walk_reports_progress_counts() {
    let d = tempfile::tempdir().unwrap();
    for i in 0..600 {
        w(d.path(), &format!("d{}/f{i}.txt", i % 7), b"x");
    }
    let ctl = Arc::new(ScanControl::new());
    let roots = vec![d.path().canonicalize().unwrap()];
    let r = walk_with(&roots, &ScanOptions::default(), &ctl).unwrap();
    assert_eq!(r.files.len(), 600);
    assert_eq!(ctl.snapshot().files_found, 600);
    assert_eq!(ctl.snapshot().phase, Phase::Walking);
}

#[test]
fn cancel_before_walk_returns_cancelled_and_finds_little() {
    let d = tempfile::tempdir().unwrap();
    for i in 0..300 {
        w(d.path(), &format!("a/b/c{}/f{i}", i % 5), b"x");
    }
    let ctl = Arc::new(ScanControl::new());
    ctl.cancel();
    let roots = vec![d.path().canonicalize().unwrap()];
    assert_eq!(walk_with(&roots, &ScanOptions::default(), &ctl).unwrap_err(), Cancelled);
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
fn work_done_before_cancel_is_kept_in_the_cache_and_resumes() {
    let d = tempfile::tempdir().unwrap();
    let db = d.path().join("c.db");
    let data = tempfile::tempdir().unwrap();
    for i in 0..24 {
        // 12 pairs of identical 16 MiB files -> all survive the partial stage
        let body = vec![(i / 2) as u8; 16 * 1024 * 1024];
        w(data.path(), &format!("f{i}.bin"), &body);
    }
    let r = scan(data.path());

    // Cancel once the quick-hash phase is over and full hashing has started.
    let ctl = Arc::new(ScanControl::new());
    let c2 = Arc::clone(&ctl);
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
        c2.cancel();
    });
    let mut cache = HashCache::open(&db).unwrap();
    let _ = find_duplicates_with(&r.files, &mut cache, 1, &ctl);
    t.join().unwrap();
    cache.flush().unwrap();

    // Resume: the quick hashes must come from the cache, and the result must be complete.
    let mut cache = HashCache::open(&db).unwrap();
    let rep = find_duplicates(&r.files, &mut cache, 1);
    assert_eq!(rep.groups.len(), 12, "resumed scan still finds every duplicate pair");
    assert_eq!(rep.partial_hashed, 0, "quick hashes were kept from the cancelled run");
}

#[test]
fn a_cancelled_scan_never_touches_user_files() {
    let d = tempfile::tempdir().unwrap();
    w(d.path(), "a.txt", b"same");
    w(d.path(), "b.txt", b"same");
    let r = scan(d.path());
    let ctl = ScanControl::new();
    ctl.cancel();
    let _ = find_duplicates_with(&r.files, &mut HashCache::memory(), 1, &ctl);
    assert!(d.path().join("a.txt").exists() && d.path().join("b.txt").exists());
}

#[test]
fn cancel_stops_in_the_middle_of_one_huge_file() {
    // The watcher thread polls the progress and cancels after the first MiB. Timer
    // granularity differs a lot between OSes (Windows sleeps are ~15 ms), so the files are
    // large enough that even a slow watcher fires long before hashing could finish, and the
    // watcher spins (yields) instead of sleeping.
    let d = tempfile::tempdir().unwrap();
    let big = vec![3u8; 256 * 1024 * 1024];
    w(d.path(), "a.bin", &big);
    w(d.path(), "b.bin", &big);
    let r = scan(d.path());
    let total: u64 = r.files.iter().map(|f| f.size).sum();

    let ctl = Arc::new(ScanControl::new());
    let c2 = Arc::clone(&ctl);
    let t = std::thread::spawn(move || {
        let start = std::time::Instant::now();
        while start.elapsed() < std::time::Duration::from_secs(30) {
            let s = c2.snapshot();
            if s.phase == Phase::HashingFull && s.bytes_done >= 1024 * 1024 {
                c2.cancel();
                return;
            }
            std::thread::yield_now();
        }
        c2.cancel(); // safety net so the test cannot hang
    });
    let res = find_duplicates_with(&r.files, &mut HashCache::memory(), 1, &ctl);
    t.join().unwrap();
    assert_eq!(res.unwrap_err(), Cancelled);
    let read = ctl.snapshot().bytes_done;
    assert!(read < total / 2, "read {read} of {total} bytes: cancel did not stop mid-file");
}

// ---------- auto-organize rules ----------

const DAY: i64 = 86_400;

fn rule(name: &str, watch: &Path, to: &Path) -> Rule {
    Rule {
        name: name.into(),
        enabled: true,
        watch: watch.to_string_lossy().into_owned(),
        extensions: vec![],
        name_contains: vec![],
        older_than_days: None,
        min_size_mb: None,
        move_to: to.to_string_lossy().into_owned(),
    }
}

fn scan_files(root: &Path) -> Vec<FileEntry> {
    scan(root).files
}

fn set_mtime(p: &Path, secs_ago: i64) {
    let t = std::time::SystemTime::now() - std::time::Duration::from_secs(secs_ago as u64);
    fs::File::options().write(true).open(p).unwrap().set_modified(t).unwrap();
}

#[test]
fn rule_matches_by_extension_and_name_and_moves_only_those() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    let (watch, dest) = (root.join("Downloads"), root.join("Work/Postman"));
    w(&watch, "RTA39.postman_collection.json", b"{}");
    w(&watch, "other.json", b"{}");
    w(&watch, "notes.txt", b"x");
    let mut r = rule("Postman", &watch, &dest);
    r.extensions = vec!["JSON".into()];            // case-insensitive
    r.name_contains = vec!["Postman".into()];
    let plan = plan_rules(&RuleSet { rules: vec![r] }, &scan_files(&watch), now_unix());
    assert_eq!(plan.moves.len(), 1, "{plan:?}");
    assert!(plan.moves[0].from.ends_with("RTA39.postman_collection.json"));
    assert!(watch.join("other.json").exists() && watch.join("notes.txt").exists());
}

#[test]
fn a_rule_with_no_conditions_is_rejected_not_applied() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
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
    let root = d.path().canonicalize().unwrap();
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
    let root = d.path().canonicalize().unwrap();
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
fn subfolders_hidden_files_and_noise_are_never_touched() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    let watch = root.join("W");
    w(&watch, "top.pdf", b"1");
    w(&watch, "sub/inner.pdf", b"2");       // direct children only
    w(&watch, ".hidden.pdf", b"3");
    w(&watch, "x.pdf.lastUpdated", b"4");   // noise
    let mut r = rule("PDF", &watch, &root.join("X"));
    r.name_contains = vec!["pdf".into()];
    let plan = plan_rules(&RuleSet { rules: vec![r] }, &scan_files(&watch), now_unix());
    assert_eq!(plan.moves.len(), 1);
    assert!(plan.moves[0].from.ends_with("top.pdf"));
}

#[test]
fn files_in_a_project_folder_are_protected() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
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
fn an_existing_destination_file_is_never_overwritten_or_renamed() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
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
    let root = d.path().canonicalize().unwrap();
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
fn same_watch_and_destination_and_missing_folder_are_reported() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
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
fn symlinks_are_never_moved_by_rules() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    let watch = root.join("W");
    w(&watch, "real.pdf", b"1");
    if !make_symlink(&watch.join("real.pdf"), &watch.join("link.pdf")) {
        return; // Windows without symlink privilege
    }
    let mut r = rule("PDF", &watch, &root.join("X"));
    r.extensions = vec!["pdf".into()];
    let files: Vec<FileEntry> = vec![
        FileEntry { path: watch.join("link.pdf"), size: 1, mtime: 0 },
        FileEntry { path: watch.join("real.pdf"), size: 1, mtime: 0 },
    ];
    let plan = plan_rules(&RuleSet { rules: vec![r] }, &files, now_unix());
    assert_eq!(plan.moves.len(), 1);
    assert!(plan.moves[0].from.ends_with("real.pdf"));
    assert!(plan.skipped.iter().any(|s| s.reason.contains("symlink")));
}

#[test]
fn preview_touches_nothing_apply_moves_and_undo_restores_exactly() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    let (watch, dest, journal) = (root.join("W"), root.join("Sorted"), root.join("J"));
    w(&watch, "a.pdf", b"alpha");
    w(&watch, "b.pdf", b"beta");
    w(&watch, "c.txt", b"gamma");
    let mut r = rule("PDFs", &watch, &dest);
    r.extensions = vec!["pdf".into()];
    let set = RuleSet { rules: vec![r] };

    let plan = plan_rules(&set, &scan_files(&watch), now_unix());
    assert_eq!(plan.moves.len(), 2);
    assert!(watch.join("a.pdf").exists() && !dest.exists(), "preview must not move or create anything");

    let res = execute_rule_plan(&plan, &journal).unwrap();
    assert_eq!(res.moved, 2);
    assert!(!watch.join("a.pdf").exists() && dest.join("a.pdf").exists());
    assert!(watch.join("c.txt").exists());
    let batches = list_batches(&journal);
    assert_eq!(batches[0].label.as_deref(), Some("Rules: PDFs"));

    let un = undo_batch(&journal, &plan.batch_id).unwrap();
    assert_eq!(un.restored, 2);
    assert_eq!(fs::read(watch.join("a.pdf")).unwrap(), b"alpha");
    assert_eq!(fs::read(watch.join("b.pdf")).unwrap(), b"beta");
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
fn home_expansion() {
    assert_eq!(expand_home("~/Downloads"), home_dir().join("Downloads"));
    assert_eq!(expand_home("/abs/path"), PathBuf::from("/abs/path"));
    assert_eq!(expand_home("relative"), PathBuf::from("relative"));
}
