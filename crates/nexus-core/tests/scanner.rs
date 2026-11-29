use nexus_core::*;
use std::fs;
use std::path::Path;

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
    #[cfg(unix)]
    std::os::unix::fs::symlink(outside.path(), d.path().join("link")).unwrap();
    let r = scan(d.path());
    let names: Vec<_> = r.files.iter().map(|f| f.path.to_string_lossy().into_owned()).collect();
    assert!(names.iter().any(|n| n.ends_with("real/file.txt")));
    assert!(!names.iter().any(|n| n.contains("node_modules")));
    assert!(!names.iter().any(|n| n.contains("secret_elsewhere")));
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
    #[cfg(unix)]
    std::os::unix::fs::symlink(root.join("ok.txt"), root.join("link.txt")).unwrap();

    let plan = plan_archive(
        &[outside.clone(), root.join("link.txt"), root.join("ok.txt"), PathBuf::from("relative.txt")],
        std::slice::from_ref(&root),
        &archive,
    );
    assert_eq!(plan.moves.len(), 1);
    assert_eq!(plan.rejected.len(), 3);
    let reasons: Vec<_> = plan.rejected.iter().map(|r| r.reason.as_str()).collect();
    assert!(reasons.iter().any(|r| r.contains("outside")));
    assert!(reasons.iter().any(|r| r.contains("symlink")));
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
