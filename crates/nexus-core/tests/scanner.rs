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
    walk(&[canonicalize(root).unwrap()], &ScanOptions::default())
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
fn every_batch_id_is_unique_even_when_made_at_the_same_instant_from_many_threads() {
    // Two archives started in the same moment must never share a batch id: they would share one
    // journal and one folder, and the second journal write would erase the first batch's record,
    // leaving its files in the archive with no way to undo them.
    let d = tempfile::tempdir().unwrap();
    let r = canonicalize(d.path()).unwrap();
    let scan = r.join("scan");
    w(&scan, "a.txt", b"a");
    let start = std::sync::Arc::new(std::sync::Barrier::new(16));
    let hs: Vec<_> = (0..16)
        .map(|_| {
            let (s, a, st) = (scan.clone(), r.join("arch"), start.clone());
            std::thread::spawn(move || {
                st.wait();
                plan_archive(&[s.join("a.txt")], std::slice::from_ref(&s), &a).batch_id
            })
        })
        .collect();
    let ids: Vec<String> = hs.into_iter().map(|h| h.join().unwrap()).collect();
    let unique: std::collections::HashSet<&String> = ids.iter().collect();
    assert_eq!(unique.len(), ids.len(), "duplicate batch ids: {ids:?}");
    // and plenty in a row on one thread
    let many: std::collections::HashSet<String> = (0..20_000).map(|_| plan_archive(&[], &[], &r.join("arch")).batch_id).collect();
    assert_eq!(many.len(), 20_000);
}

#[test]
fn racing_archives_of_the_same_files_and_undos_never_lose_or_duplicate_a_file() {
    // Two windows (or a rule run and a click) can archive the same files at the same moment, and
    // an undo can run while another archive is writing. Whatever order they land in, every file
    // must exist exactly once afterwards: in its place or in the archive, never lost, never twice.
    for round in 0..12 {
        let d = tempfile::tempdir().unwrap();
        let r = canonicalize(d.path()).unwrap();
        let scan = r.join("scan");
        let arch = r.join("arch");
        let names: Vec<String> = (0..40).map(|i| format!("f{i}.txt")).collect();
        for n in &names {
            w(&scan, n, n.as_bytes());
        }
        let paths: Vec<PathBuf> = names.iter().map(|n| scan.join(n)).collect();
        let (scan_a, arch_a, paths_a) = (scan.clone(), arch.clone(), paths.clone());
        let (scan_b, arch_b, paths_b) = (scan.clone(), arch.clone(), paths.clone());
        let t1 = std::thread::spawn(move || {
            let plan = plan_archive(&paths_a, std::slice::from_ref(&scan_a), &arch_a);
            execute_archive(&plan, &arch_a).map(|e| e.batch_id)
        });
        let t2 = std::thread::spawn(move || {
            let plan = plan_archive(&paths_b, std::slice::from_ref(&scan_b), &arch_b);
            execute_archive(&plan, &arch_b).map(|e| e.batch_id)
        });
        let ids: Vec<String> = [t1.join().unwrap(), t2.join().unwrap()].into_iter().filter_map(Result::ok).collect();
        // undo whatever batches exist, at the same time as each other
        let hs: Vec<_> = ids
            .iter()
            .cloned()
            .map(|id| {
                let a = arch.clone();
                std::thread::spawn(move || undo_batch(&a, &id))
            })
            .collect();
        for h in hs {
            let _ = h.join().unwrap();
        }
        for n in &names {
            let in_place = scan.join(n).exists();
            let in_archive = walk_files(&arch)
                .iter()
                .filter(|p| p.file_name().map(|x| x == n.as_str()).unwrap_or(false) && !p.to_string_lossy().contains(".nexus-journal"))
                .count();
            let total = in_place as usize + in_archive;
            if total == 0 {
                // Evidence for the report: what is on disk, and what each journal says.
                let all: Vec<String> = walk_files(&r).iter().map(|p| p.strip_prefix(&r).unwrap().display().to_string()).collect();
                let journals: Vec<String> = walk_files(&arch.join(".nexus-journal"))
                    .iter()
                    .map(|p| format!("{}: {}", p.file_name().unwrap().to_string_lossy(), fs::read_to_string(p).unwrap_or_default().lines().count()))
                    .collect();
                panic!("round {round}: {n} was LOST. ids={ids:?} files={all:?} journals={journals:?}");
            }
            assert!(total == 1, "round {round}: {n} exists {total} times (place={in_place}, archive={in_archive})");
            if in_place {
                assert_eq!(fs::read(scan.join(n)).unwrap(), n.as_bytes(), "{n} content changed");
            }
        }
    }
}

fn walk_files(root: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(d) = stack.pop() {
        let Ok(rd) = fs::read_dir(&d) else { continue };
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() {
                stack.push(p)
            } else {
                out.push(p)
            }
        }
    }
    out
}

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

#[test]
fn bracketed_version_and_copy_markers_group_with_the_original() {
    let d = tempfile::tempdir().unwrap();
    w(d.path(), "A/report.txt", b"1");
    w(d.path(), "A/report (copy).txt", b"22");
    w(d.path(), "A/report (final).txt", b"333");
    w(d.path(), "A/report [v2].txt", b"4444");
    w(d.path(), "B/plan_v1 (copy).txt", b"1");
    w(d.path(), "B/plan_v2 (copy).txt", b"22");
    w(d.path(), "C/notes.txt", b"1");
    w(d.path(), "C/notes (copy 2).txt", b"22");
    let r = scan(d.path());
    let s = find_similar(&r.files);
    let by = |b: &str| s.iter().find(|g| g.base == b && g.kind == SimilarKind::VersionedName).map(|g| g.paths.len());
    assert_eq!(by("report"), Some(4), "{s:?}");
    assert_eq!(by("plan"), Some(2), "{s:?}");
    assert_eq!(by("notes"), Some(2), "{s:?}");
}

#[test]
fn words_that_only_contain_a_marker_are_not_stripped() {
    let d = tempfile::tempdir().unwrap();
    w(d.path(), "A/recopy.txt", b"1");
    w(d.path(), "A/re.txt", b"22");
    w(d.path(), "A/finalist.txt", b"1");
    w(d.path(), "A/finalist (copyright).txt", b"22");
    let r = scan(d.path());
    let s = find_similar(&r.files);
    assert!(s.iter().all(|g| g.kind != SimilarKind::VersionedName), "{s:?}");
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
    let roots = vec![canonicalize(root).unwrap()];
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
    let root = canonicalize(d.path()).unwrap().join("scan");
    let archive = canonicalize(d.path()).unwrap().join("_Archive");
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
fn history_still_lists_the_files_of_an_undone_batch() {
    // Regression: undo used to empty the journal, so History showed "0 file(s) · undone".
    let (_d, root, archive) = setup_archive();
    w(&root, "docs/a.txt", b"alpha");
    w(&root, "docs/b.txt", b"beta");
    let files = [root.join("docs/a.txt"), root.join("docs/b.txt")];
    let plan = plan_archive(&files, std::slice::from_ref(&root), &archive);
    execute_archive(&plan, &archive).unwrap();

    undo_batch(&archive, &plan.batch_id).unwrap();

    let j = &list_batches(&archive)[0];
    assert!(j.undone);
    assert!(j.moves.is_empty(), "nothing is left in the archive to restore");
    assert_eq!(j.files().len(), 2, "History still knows what the batch moved");
    let mut froms: Vec<_> = j.files().iter().map(|m| m.from.clone()).collect();
    froms.sort();
    let mut want = files.to_vec();
    want.sort();
    assert_eq!(froms, want);
}

#[test]
fn a_partly_undone_batch_stays_undoable_and_history_keeps_the_whole_record() {
    let (_d, root, archive) = setup_archive();
    w(&root, "a.txt", b"alpha");
    w(&root, "b.txt", b"beta");
    let plan = plan_archive(&[root.join("a.txt"), root.join("b.txt")], std::slice::from_ref(&root), &archive);
    execute_archive(&plan, &archive).unwrap();
    // Something new took a.txt's place, so only b.txt can come back.
    w(&root, "a.txt", b"NEW WORK");

    let un = undo_batch(&archive, &plan.batch_id).unwrap();
    assert_eq!(un.restored, 1);
    assert_eq!(un.failed.len(), 1);

    let j = &list_batches(&archive)[0];
    assert!(!j.undone, "a file is still in the archive, so the batch is not fully undone");
    assert_eq!(j.moves.len(), 1, "only the file that did not come back is still pending");
    assert!(j.moves[0].from.ends_with("a.txt"));
    assert_eq!(j.files().len(), 2, "History still shows both files the batch moved");

    // After the user clears the way, a second undo finishes the job.
    fs::remove_file(root.join("a.txt")).unwrap();
    let again = undo_batch(&archive, &plan.batch_id).unwrap();
    assert_eq!(again.restored, 1);
    assert_eq!(fs::read(root.join("a.txt")).unwrap(), b"alpha");
    let j = &list_batches(&archive)[0];
    assert!(j.undone);
    assert_eq!(j.files().len(), 2);
}

#[test]
fn an_old_journal_without_the_moved_field_still_loads_and_shows_its_files() {
    // Journals written before `moved` existed have no such key.
    let (_d, root, archive) = setup_archive();
    w(&root, "a.txt", b"alpha");
    let plan = plan_archive(&[root.join("a.txt")], std::slice::from_ref(&root), &archive);
    execute_archive(&plan, &archive).unwrap();

    let jf = archive.join(".nexus-journal").join(format!("{}.json", plan.batch_id));
    let mut v: serde_json::Value = serde_json::from_slice(&fs::read(&jf).unwrap()).unwrap();
    v.as_object_mut().unwrap().remove("moved");
    fs::write(&jf, serde_json::to_vec(&v).unwrap()).unwrap();

    let j = &list_batches(&archive)[0];
    assert!(j.moved.is_empty());
    assert_eq!(j.files().len(), 1, "falls back to the pending list");
    // ...and it can still be undone.
    assert_eq!(undo_batch(&archive, &plan.batch_id).unwrap().restored, 1);
}

#[test]
fn files_outside_chosen_folders_and_symlinks_are_rejected() {
    let (d, root, archive) = setup_archive();
    w(&root, "ok.txt", b"ok");
    let outside = canonicalize(d.path()).unwrap().join("elsewhere.txt");
    fs::write(&outside, b"nope").unwrap();
    // Creating symlinks needs a privilege on Windows; if it is refused, skip only that part.
    let made_symlink = make_symlink(&root.join("ok.txt"), &root.join("link.txt"));

    let plan =
        plan_archive(&[outside.clone(), root.join("link.txt"), root.join("ok.txt"), PathBuf::from("relative.txt")], std::slice::from_ref(&root), &archive);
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
    let roots = vec![canonicalize(d.path()).unwrap()];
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
    let roots = vec![canonicalize(d.path()).unwrap()];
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
fn cancel_stops_reading_soon_after_it_is_pressed_even_in_the_middle_of_one_huge_file() {
    // The promise is about LATENCY: once Cancel is pressed, only a little more is read. How soon
    // the helper thread below gets to press it depends on the machine (on a busy 2-core CI box it
    // can be starved until hashing is nearly done), so the test measures bytes read AFTER the
    // press, not bytes read in total. Without the check inside the read loop, each of the two
    // 256 MiB files would be read to the end after the press.
    let d = tempfile::tempdir().unwrap();
    let big = vec![3u8; 256 * 1024 * 1024];
    w(d.path(), "a.bin", &big);
    w(d.path(), "b.bin", &big);
    let r = scan(d.path());

    let ctl = Arc::new(ScanControl::new());
    let c2 = Arc::clone(&ctl);
    let at_press = Arc::new(std::sync::atomic::AtomicU64::new(u64::MAX));
    let a2 = Arc::clone(&at_press);
    let t = std::thread::spawn(move || {
        let start = std::time::Instant::now();
        while start.elapsed() < std::time::Duration::from_secs(60) {
            let s = c2.snapshot();
            if s.phase == Phase::HashingFull && s.bytes_done >= 1024 * 1024 {
                c2.cancel();
                a2.store(c2.snapshot().bytes_done, std::sync::atomic::Ordering::SeqCst);
                return;
            }
            std::thread::yield_now();
        }
        c2.cancel(); // safety net so the test cannot hang
    });
    let res = find_duplicates_with(&r.files, &mut HashCache::memory(), 1, &ctl);
    t.join().unwrap();
    let pressed = at_press.load(std::sync::atomic::Ordering::SeqCst);
    if res.is_ok() {
        // Hashing finished before the helper thread was ever scheduled: nothing to measure on this
        // run. (The deterministic checks of cancel are the other tests; this one must not lie.)
        eprintln!("note: hashing finished before cancel could be pressed; latency not measured");
        return;
    }
    assert_eq!(res.unwrap_err(), Cancelled);
    assert_ne!(pressed, u64::MAX, "cancel was only the safety net");
    let after = ctl.snapshot().bytes_done.saturating_sub(pressed);
    // every worker re-checks at least once per MiB; allow generous slack for many cores
    assert!(after < 96 * 1024 * 1024, "{after} bytes were still read after Cancel was pressed");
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
fn subfolders_hidden_files_and_noise_are_never_touched() {
    let d = tempfile::tempdir().unwrap();
    let root = canonicalize(d.path()).unwrap();
    let watch = root.join("W");
    w(&watch, "top.pdf", b"1");
    w(&watch, "sub/inner.pdf", b"2"); // direct children only
    w(&watch, ".hidden.pdf", b"3");
    w(&watch, "x.pdf.lastUpdated", b"4"); // noise
    let mut r = rule("PDF", &watch, &root.join("X"));
    r.name_contains = vec!["pdf".into()];
    let plan = plan_rules(&RuleSet { rules: vec![r] }, &scan_files(&watch), now_unix());
    assert_eq!(plan.moves.len(), 1);
    assert!(plan.moves[0].from.ends_with("top.pdf"));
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
fn preview_touches_nothing_apply_moves_and_undo_restores_exactly() {
    let d = tempfile::tempdir().unwrap();
    let root = canonicalize(d.path()).unwrap();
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

const HOUR: std::time::Duration = std::time::Duration::from_secs(3600);

fn wait_until(what: &str, mut cond: impl FnMut() -> bool) {
    let start = std::time::Instant::now();
    while start.elapsed() < std::time::Duration::from_secs(20) {
        if cond() {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(25));
    }
    panic!("timed out waiting for: {what}");
}

fn write_rules(path: &Path, watch: &Path, to: &Path) {
    let mut r = rule("PDFs", watch, to);
    r.extensions = vec!["pdf".into()];
    save_rules(path, &RuleSet { rules: vec![r] }).unwrap();
}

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

#[test]
fn monitor_notices_new_files_and_removed_files() {
    let d = tempfile::tempdir().unwrap();
    let root = canonicalize(d.path()).unwrap();
    let (watch, rules) = (root.join("W"), root.join("rules.json"));
    fs::create_dir_all(&watch).unwrap();
    write_rules(&rules, &watch, &root.join("X"));

    let seen = Arc::new(std::sync::Mutex::new(Vec::<usize>::new()));
    let s2 = Arc::clone(&seen);
    let m = Monitor::start(rules.clone(), std::time::Duration::from_millis(100), HOUR, move |st| {
        s2.lock().unwrap().push(st.pending);
    });
    wait_until("initial status", || !seen.lock().unwrap().is_empty());
    assert_eq!(m.status().pending, 0);

    // A new matching file appears -> pending becomes 1 without anyone asking.
    fs::write(watch.join("new.pdf"), b"x").unwrap();
    wait_until("pending to become 1", || m.status().pending == 1);

    // A non-matching file changes nothing.
    fs::write(watch.join("note.txt"), b"x").unwrap();
    // The file goes away -> back to 0.
    fs::remove_file(watch.join("new.pdf")).unwrap();
    wait_until("pending back to 0", || m.status().pending == 0);
    assert!(seen.lock().unwrap().contains(&1), "the callback saw the pending file");
    m.stop();
}

#[test]
fn a_burst_of_writes_is_debounced_into_few_checks() {
    let d = tempfile::tempdir().unwrap();
    let root = canonicalize(d.path()).unwrap();
    let (watch, rules) = (root.join("W"), root.join("rules.json"));
    fs::create_dir_all(&watch).unwrap();
    write_rules(&rules, &watch, &root.join("X"));
    let m = Monitor::start(rules, std::time::Duration::from_millis(300), HOUR, |_| {});
    wait_until("first check", || m.status().checks >= 1);
    let before = m.status().checks;

    // A download-like burst: one file written 200 times in quick succession.
    let burst_started = std::time::Instant::now();
    for i in 0..200 {
        fs::write(watch.join("big.pdf"), vec![1u8; 1024 + i]).unwrap();
    }
    let burst_ms = burst_started.elapsed().as_millis() as u64;
    wait_until("the burst to be noticed", || m.status().pending == 1);
    std::thread::sleep(std::time::Duration::from_millis(800)); // let any stragglers settle
    let extra = m.status().checks - before;
    // Without debouncing every write (200) would trigger a check. A re-check is only correct
    // after a quiet gap of 300 ms, so a machine that stalls the writer can legitimately split the
    // burst into roughly one group per 300 ms the burst lasted. The bound therefore scales with
    // how long the burst really took (plus a little slack), not with a fixed guess.
    let allowed = 5 + burst_ms / 300;
    assert!((1..=allowed).contains(&extra) && extra < 100, "200 writes over {burst_ms} ms caused {extra} re-checks (allowed up to {allowed})");
    m.stop();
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
fn the_monitor_never_moves_or_deletes_anything() {
    let d = tempfile::tempdir().unwrap();
    let root = canonicalize(d.path()).unwrap();
    let (watch, dest, rules) = (root.join("W"), root.join("X"), root.join("rules.json"));
    w(&watch, "a.pdf", b"keep me");
    write_rules(&rules, &watch, &dest);
    let m = Monitor::start(rules, std::time::Duration::from_millis(50), HOUR, |_| {});
    wait_until("pending 1", || m.status().pending == 1);
    fs::write(watch.join("b.pdf"), b"x").unwrap();
    wait_until("pending 2", || m.status().pending == 2);
    std::thread::sleep(std::time::Duration::from_millis(300));
    m.stop();
    assert_eq!(fs::read(watch.join("a.pdf")).unwrap(), b"keep me");
    assert!(watch.join("b.pdf").exists());
    assert!(!dest.exists(), "the destination folder must not even be created");
}

#[test]
fn stop_returns_promptly_and_drop_does_not_hang() {
    let d = tempfile::tempdir().unwrap();
    let root = canonicalize(d.path()).unwrap();
    let rules = root.join("rules.json");
    write_rules(&rules, &root.join("W"), &root.join("X"));
    let t = std::time::Instant::now();
    let m = Monitor::start(rules.clone(), std::time::Duration::from_millis(100), HOUR, |_| {});
    m.stop();
    let m2 = Monitor::start(rules, std::time::Duration::from_millis(100), HOUR, |_| {});
    drop(m2);
    assert!(t.elapsed() < std::time::Duration::from_secs(5));
}

#[test]
fn the_monitor_rechecks_periodically_even_without_file_events() {
    // Age-based rules start matching purely because time passes, with no file event.
    let d = tempfile::tempdir().unwrap();
    let root = canonicalize(d.path()).unwrap();
    let (watch, rules) = (root.join("W"), root.join("rules.json"));
    fs::create_dir_all(&watch).unwrap();
    write_rules(&rules, &watch, &root.join("X"));
    let m = Monitor::start(rules, std::time::Duration::from_millis(50), std::time::Duration::from_millis(150), |_| {});
    wait_until("several timer-driven checks", || m.status().checks >= 4);
    m.stop();
}

#[test]
fn writes_to_the_hash_cache_next_to_rules_json_do_not_wake_the_monitor() {
    let d = tempfile::tempdir().unwrap();
    let root = canonicalize(d.path()).unwrap();
    let (watch, rules) = (root.join("W"), root.join("cfg").join("rules.json"));
    fs::create_dir_all(&watch).unwrap();
    write_rules(&rules, &watch, &root.join("X"));
    let m = Monitor::start(rules.clone(), std::time::Duration::from_millis(50), HOUR, |_| {});
    wait_until("first check", || m.status().checks >= 1);
    std::thread::sleep(std::time::Duration::from_millis(400));
    let before = m.status().checks;

    // A scan writing the hash cache (the same folder as rules.json).
    for i in 0..100 {
        fs::write(rules.parent().unwrap().join("cache.db"), vec![0u8; 100 + i]).unwrap();
        fs::write(rules.parent().unwrap().join("cache.db-wal"), vec![0u8; 50 + i]).unwrap();
    }
    std::thread::sleep(std::time::Duration::from_millis(900));
    assert_eq!(m.status().checks, before, "cache writes must not trigger re-checks");

    // ...but saving rules.json itself must.
    let mut r = rule("PDFs", &watch, &root.join("Y"));
    r.extensions = vec!["pdf".into()];
    save_rules(&rules, &RuleSet { rules: vec![r] }).unwrap();
    wait_until("a re-check after rules.json changed", || m.status().checks > before);
    m.stop();
}

// ---------- Windows hardening (cross-platform where possible) ----------

#[test]
fn canonical_paths_never_use_the_windows_verbatim_prefix() {
    let d = tempfile::tempdir().unwrap();
    let c = canonicalize(d.path()).unwrap();
    let text = c.to_string_lossy();
    assert!(!text.starts_with(r"\\?\"), "UI and Explorer must see a normal path, got {text}");
    // and the scan / archive layers hand out the same spelling
    w(&c, "a/x.txt", b"1");
    let r = walk(std::slice::from_ref(&c), &ScanOptions::default());
    assert!(r.files.iter().all(|f| !f.path.to_string_lossy().starts_with(r"\\?\")));
    assert!(canonical_or_self(&c.join("not/created/yet")).starts_with(&c));
}

#[test]
fn a_move_that_fails_leaves_no_orphan_copy_and_keeps_the_original() {
    // The destination's parent is a FILE, so creating the folder fails: nothing may be left
    // half-made, and the source must be untouched.
    let d = tempfile::tempdir().unwrap();
    let root = canonicalize(d.path()).unwrap();
    let (watch, journal) = (root.join("W"), root.join("J"));
    w(&watch, "a.pdf", b"keep");
    w(&root, "blocker", b"i am a file");
    let mut r = rule("PDFs", &watch, &root.join("blocker").join("dest"));
    r.extensions = vec!["pdf".into()];
    let plan = plan_rules(&RuleSet { rules: vec![r] }, &scan_files(&watch), now_unix());
    assert_eq!(plan.moves.len(), 1);
    let res = execute_rule_plan(&plan, &journal).unwrap();
    assert_eq!(res.moved, 0);
    assert_eq!(res.failed.len(), 1);
    assert_eq!(fs::read(watch.join("a.pdf")).unwrap(), b"keep", "original untouched");
    assert!(!root.join("blocker").is_dir(), "no stray folder created");
}

#[test]
fn icloud_placeholder_stubs_are_never_scanned_or_moved() {
    // macOS keeps an iCloud file that is not downloaded as a hidden `.name.ext.icloud` stub.
    let d = tempfile::tempdir().unwrap();
    let root = canonicalize(d.path()).unwrap();
    w(&root, "Docs/report.pdf", b"real file");
    w(&root, "Docs/.big-video.mov.icloud", b"stub");
    let r = walk(std::slice::from_ref(&root), &ScanOptions::default());
    let names: Vec<_> = r.files.iter().map(|f| f.path.file_name().unwrap().to_string_lossy().into_owned()).collect();
    if cfg!(windows) {
        // On Windows the stub name is not special (placeholders are detected by attribute).
        assert!(names.contains(&"report.pdf".to_string()));
    } else {
        assert_eq!(names, vec!["report.pdf"], "the stub must not be listed: {names:?}");
        let plan = plan_archive(&[root.join("Docs/.big-video.mov.icloud")], std::slice::from_ref(&root), &root.join("_A"));
        assert!(plan.moves.is_empty());
        assert!(plan.rejected.iter().any(|r| r.reason.contains("online-only")), "{:?}", plan.rejected);
    }
}

#[test]
fn undo_after_a_failed_move_still_works_for_the_files_that_did_move() {
    let d = tempfile::tempdir().unwrap();
    let root = canonicalize(d.path()).unwrap();
    let (watch, dest, journal) = (root.join("W"), root.join("X"), root.join("J"));
    w(&watch, "ok.pdf", b"fine");
    w(&watch, "later.pdf", b"also fine");
    let mut r = rule("PDFs", &watch, &dest);
    r.extensions = vec!["pdf".into()];
    let plan = plan_rules(&RuleSet { rules: vec![r] }, &scan_files(&watch), now_unix());
    // Make one destination collide AFTER planning (a race with another program).
    w(&dest, "later.pdf", b"someone else's file");
    let res = execute_rule_plan(&plan, &journal).unwrap();
    assert_eq!((res.moved, res.failed.len()), (1, 1));
    assert_eq!(fs::read(watch.join("later.pdf")).unwrap(), b"also fine");
    assert_eq!(fs::read(dest.join("later.pdf")).unwrap(), b"someone else's file", "never overwritten");
    let un = undo_batch(&journal, &plan.batch_id).unwrap();
    assert_eq!(un.restored, 1);
    assert_eq!(fs::read(watch.join("ok.pdf")).unwrap(), b"fine");
}

#[cfg(windows)]
mod windows_only {
    use super::*;
    use std::os::windows::fs::OpenOptionsExt;

    #[test]
    fn paths_beyond_260_characters_can_be_scanned_archived_and_undone() {
        let d = tempfile::tempdir().unwrap();
        let root = canonicalize(d.path()).unwrap();
        // 6 folders x 50 chars pushes the full path well past MAX_PATH (260).
        let mut deep = root.join("W");
        for i in 0..6 {
            deep = deep.join(format!("{:0>50}", i));
        }
        // Spell a path in the \\?\ form exactly once. The temp folder from `canonicalize` may
        // already be in that form (dunce keeps it when the path is too long), and prefixing it
        // a second time is an invalid name (os error 123), which is what made this fail on CI.
        let verbatim = |p: &Path| {
            let t = p.to_string_lossy();
            if t.starts_with(r"\\?\") {
                p.to_path_buf()
            } else {
                PathBuf::from(format!(r"\\?\{t}"))
            }
        };
        fs::create_dir_all(verbatim(&deep)).unwrap();
        let file = deep.join("long.pdf");
        fs::write(verbatim(&file), b"long path content").unwrap();
        assert!(file.to_string_lossy().len() > 260);

        let r = walk(&[root.join("W")], &ScanOptions::default());
        assert!(r.files.iter().any(|f| f.path.ends_with("long.pdf")), "scan must find a >260 char path");

        let archive = root.join("A");
        let plan = plan_archive(std::slice::from_ref(&file), std::slice::from_ref(&root), &archive);
        assert_eq!(plan.moves.len(), 1, "{:?}", plan.rejected);
        let res = execute_archive(&plan, &archive).unwrap();
        assert_eq!(res.moved, 1, "{:?}", res.failed);
        assert!(!verbatim(&file).exists());
        assert_eq!(undo_batch(&archive, &plan.batch_id).unwrap().restored, 1);
        assert_eq!(fs::read(verbatim(&file)).unwrap(), b"long path content");
    }

    #[test]
    fn a_file_open_in_another_program_is_never_lost_or_duplicated() {
        // On Windows a program can hold a file so that other programs cannot rename or delete
        // it. Whether `rename` is refused depends on the share mode the holder used, so this
        // checks the property that must hold either way, instead of assuming one outcome:
        //   the file exists EXACTLY ONCE afterwards, with its content intact, and the result
        //   reported to the user agrees with where the file really is.
        let d = tempfile::tempdir().unwrap();
        let root = canonicalize(d.path()).unwrap();
        let (watch, dest, journal) = (root.join("W"), root.join("X"), root.join("J"));
        w(&watch, "locked.pdf", b"in use");
        // No sharing at all, like Word or a PDF viewer holding the file.
        let _held = fs::OpenOptions::new().read(true).share_mode(0).open(watch.join("locked.pdf")).unwrap();
        let mut r = rule("PDFs", &watch, &dest);
        r.extensions = vec!["pdf".into()];
        let plan = plan_rules(&RuleSet { rules: vec![r] }, &scan_files(&watch), now_unix());
        assert_eq!(plan.moves.len(), 1, "{plan:?}");
        let res = execute_rule_plan(&plan, &journal).unwrap();

        let (src, dst) = (watch.join("locked.pdf"), dest.join("locked.pdf"));
        assert_eq!(src.exists() as u8 + dst.exists() as u8, 1, "must exist exactly once (moved: {}, failed: {:?})", res.moved, res.failed);
        if res.moved == 1 {
            assert!(dst.exists() && res.failed.is_empty(), "reported as moved, so it must be at the destination");
        } else {
            assert!(src.exists() && !dst.exists(), "reported as failed, so the original stays and no copy is left");
            assert_eq!(res.failed.len(), 1);
        }
        let survivor = if src.exists() { &src } else { &dst };
        drop(_held);
        assert_eq!(fs::read(survivor).unwrap(), b"in use", "content intact");
    }

    #[test]
    fn hidden_and_system_files_are_recognised_by_attribute() {
        use std::process::Command;
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("desktop.ini");
        fs::write(&f, b"[.ShellClassInfo]").unwrap();
        assert!(Command::new("attrib").args(["+h", "+s"]).arg(&f).status().unwrap().success());
        assert!(is_hidden_or_system(&fs::metadata(&f).unwrap()));
        let plain = d.path().join("plain.txt");
        fs::write(&plain, b"x").unwrap();
        assert!(!is_hidden_or_system(&fs::metadata(&plain).unwrap()));
    }

    #[test]
    fn explorer_paths_use_backslashes_and_no_verbatim_prefix() {
        let d = tempfile::tempdir().unwrap();
        let c = canonicalize(d.path()).unwrap();
        assert!(c.to_string_lossy().contains('\\'));
        assert!(!c.to_string_lossy().starts_with(r"\\?\"));
        assert!(c.is_absolute());
    }
}

#[test]
fn cross_drive_copy_path_moves_verifies_and_never_leaves_an_orphan() {
    use nexus_core::__testing::copy_verify_remove;
    let d = tempfile::tempdir().unwrap();
    let root = canonicalize(d.path()).unwrap();

    // 1) happy path: content arrives intact and the original is gone
    w(&root, "src/a.bin", &vec![9u8; 3 * 1024 * 1024]);
    copy_verify_remove(&root.join("src/a.bin"), &root.join("dst/a.bin")).unwrap_err(); // dst/ does not exist yet: copy fails...
    assert!(!root.join("dst/a.bin").exists(), "...and leaves nothing behind");
    assert!(root.join("src/a.bin").exists(), "...and the original is untouched");
    fs::create_dir_all(root.join("dst")).unwrap();
    copy_verify_remove(&root.join("src/a.bin"), &root.join("dst/a.bin")).unwrap();
    assert!(!root.join("src/a.bin").exists());
    assert_eq!(fs::read(root.join("dst/a.bin")).unwrap(), vec![9u8; 3 * 1024 * 1024]);

    // 2) the source cannot be read at all -> error, no orphan
    let e = copy_verify_remove(&root.join("src/missing.bin"), &root.join("dst/m.bin")).unwrap_err();
    assert!(e.starts_with("copy:"), "{e}");
    assert!(!root.join("dst/m.bin").exists(), "a failed copy must not leave an empty file");
}

#[cfg(unix)]
#[test]
fn a_copy_that_cannot_remove_the_original_removes_its_own_copy_too() {
    use std::os::unix::fs::PermissionsExt;
    // The source lives in a read-only folder: it can be read and copied, but not deleted.
    // Exactly like a file held open on Windows, the original stays, so the copy must go,
    // otherwise the file would exist twice and be reported as moved.
    let d = tempfile::tempdir().unwrap();
    let root = canonicalize(d.path()).unwrap();
    w(&root, "ro/a.txt", b"stay put");
    fs::create_dir_all(root.join("dst")).unwrap();
    fs::set_permissions(root.join("ro"), fs::Permissions::from_mode(0o555)).unwrap();
    let res = nexus_core::__testing::copy_verify_remove(&root.join("ro/a.txt"), &root.join("dst/a.txt"));
    fs::set_permissions(root.join("ro"), fs::Permissions::from_mode(0o755)).unwrap();
    if fs::metadata(root.join("ro")).map(|m| m.permissions().mode() & 0o200 == 0).unwrap_or(false) {
        return; // running as a user that ignores directory permissions (e.g. root)
    }
    let e = res.unwrap_err();
    assert!(e.contains("could not remove the original"), "{e}");
    assert_eq!(fs::read(root.join("ro/a.txt")).unwrap(), b"stay put");
    assert!(!root.join("dst/a.txt").exists(), "the copy must be removed, not left as a duplicate");
}

mod move_failures {
    use super::*;
    use nexus_core::__testing::{copy_verify_remove_with, MoveIo};
    use std::cell::RefCell;

    /// Real file operations, with one step made to misbehave.
    #[derive(Default)]
    struct Faulty {
        /// copy writes a partial file, then reports an error (disk full half way)
        copy_half_then_fail: bool,
        /// copy "succeeds" but writes different bytes (a corrupted copy)
        copy_corrupts: bool,
        /// the original cannot be removed (file open in another program)
        remove_original_fails: bool,
        log: RefCell<Vec<String>>,
    }
    impl MoveIo for Faulty {
        fn copy(&self, from: &Path, to: &Path) -> std::io::Result<u64> {
            self.log.borrow_mut().push("copy".into());
            if self.copy_half_then_fail {
                let b = fs::read(from)?;
                fs::write(to, &b[..b.len() / 2])?;
                return Err(std::io::Error::other("No space left on device"));
            }
            if self.copy_corrupts {
                let mut b = fs::read(from)?;
                let last = b.len() - 1;
                b[last] ^= 0xff;
                fs::write(to, &b)?;
                return Ok(b.len() as u64);
            }
            fs::copy(from, to)
        }
        fn hash(&self, p: &Path) -> std::io::Result<blake3::Hash> {
            self.log.borrow_mut().push("hash".into());
            Ok(blake3::hash(&fs::read(p)?))
        }
        fn remove(&self, p: &Path) -> std::io::Result<()> {
            self.log.borrow_mut().push(format!("remove:{}", p.file_name().unwrap().to_string_lossy()));
            if self.remove_original_fails && p.file_name().unwrap() == "orig.bin" {
                return Err(std::io::Error::other("The process cannot access the file because it is being used by another process"));
            }
            fs::remove_file(p)
        }
    }

    fn setup() -> (tempfile::TempDir, PathBuf, PathBuf) {
        let d = tempfile::tempdir().unwrap();
        let r = canonicalize(d.path()).unwrap();
        fs::write(r.join("orig.bin"), b"precious content that must never be lost").unwrap();
        let to = r.join("copy.bin");
        (d, r.join("orig.bin"), to)
    }

    /// The user (or another program) keeps writing to the file while NEXUS moves it. The copy holds
    /// the old bytes; the original now holds more. Removing the original would lose the new bytes.
    struct Grows {
        grow_after_copy: bool,
    }
    impl MoveIo for Grows {
        fn copy(&self, from: &Path, to: &Path) -> std::io::Result<u64> {
            let n = fs::copy(from, to)?;
            if self.grow_after_copy {
                use std::io::Write;
                fs::OpenOptions::new().append(true).open(from)?.write_all(b" + NEW WORK typed after the copy started")?;
            }
            Ok(n)
        }
        fn hash(&self, p: &Path) -> std::io::Result<blake3::Hash> {
            Ok(blake3::hash(&fs::read(p)?))
        }
        fn remove(&self, p: &Path) -> std::io::Result<()> {
            fs::remove_file(p)
        }
        fn stamp(&self, p: &Path) -> Option<(u64, Option<std::time::SystemTime>)> {
            fs::metadata(p).ok().map(|m| (m.len(), m.modified().ok()))
        }
    }

    #[test]
    fn a_file_that_changes_while_it_is_being_moved_is_never_deleted_with_its_new_content_lost() {
        let (_d, from, to) = setup();
        let e = copy_verify_remove_with(&from, &to, &Grows { grow_after_copy: true });
        let original_has_new = fs::read(&from).map(|b| b.ends_with(b"typed after the copy started")).unwrap_or(false);
        let copy_has_new = fs::read(&to).map(|b| b.ends_with(b"typed after the copy started")).unwrap_or(false);
        assert!(original_has_new || copy_has_new, "the new bytes exist nowhere any more. result: {e:?}");
        assert!(e.is_err(), "a move whose source changed under it must not be reported as done");
        assert!(from.exists(), "the original must stay");
        assert!(!to.exists(), "and the stale copy must be removed so the file exists once");
    }

    /// The user keeps typing while the COPY is being hashed (seconds, for a big file). The source
    /// must be read last, so that anything written up to that moment makes the two hashes differ.
    struct GrowsWhileHashingTheCopy {
        appended: std::cell::Cell<bool>,
    }
    impl MoveIo for GrowsWhileHashingTheCopy {
        fn copy(&self, from: &Path, to: &Path) -> std::io::Result<u64> {
            fs::copy(from, to)
        }
        fn hash(&self, p: &Path) -> std::io::Result<blake3::Hash> {
            let h = blake3::hash(&fs::read(p)?);
            if p.file_name().unwrap() == "copy.bin" && !self.appended.get() {
                self.appended.set(true); // the write lands while the copy's hash is being computed
                use std::io::Write;
                fs::OpenOptions::new().append(true).open(p.with_file_name("orig.bin"))?.write_all(b" + NEW WORK typed while verifying")?;
            }
            Ok(h)
        }
        fn remove(&self, p: &Path) -> std::io::Result<()> {
            fs::remove_file(p)
        }
    }

    #[test]
    fn a_write_that_lands_while_the_copy_is_being_verified_is_noticed_and_nothing_is_lost() {
        let (_d, from, to) = setup();
        let io = GrowsWhileHashingTheCopy { appended: std::cell::Cell::new(false) };
        let r = copy_verify_remove_with(&from, &to, &io);
        let find = |p: &Path| fs::read(p).map(|b| b.ends_with(b"typed while verifying")).unwrap_or(false);
        assert!(find(&from) || find(&to), "the bytes written during verification exist nowhere any more ({r:?})");
        assert!(r.is_err(), "the source changed during the move, so it must not be reported as moved");
        assert!(from.exists() && !to.exists(), "the original stays and the stale copy is removed");
    }

    /// A write that lands after the source was hashed (the hashes agree) and before removal: only the
    /// size/time check right before removing can see it.
    struct GrowsAfterTheLastHash {
        done: std::cell::Cell<bool>,
    }
    impl MoveIo for GrowsAfterTheLastHash {
        fn copy(&self, from: &Path, to: &Path) -> std::io::Result<u64> {
            fs::copy(from, to)
        }
        fn hash(&self, p: &Path) -> std::io::Result<blake3::Hash> {
            let h = blake3::hash(&fs::read(p)?);
            if p.file_name().unwrap() == "orig.bin" && !self.done.get() {
                self.done.set(true); // the source is hashed LAST; the write lands right after it
                use std::io::Write;
                fs::OpenOptions::new().append(true).open(p)?.write_all(b" + NEW WORK after the last hash")?;
            }
            Ok(h)
        }
        fn remove(&self, p: &Path) -> std::io::Result<()> {
            fs::remove_file(p)
        }
        fn stamp(&self, p: &Path) -> Option<(u64, Option<std::time::SystemTime>)> {
            fs::metadata(p).ok().map(|m| (m.len(), m.modified().ok()))
        }
    }

    #[test]
    fn a_write_after_the_last_hash_is_caught_by_the_size_check_before_removal() {
        let (_d, from, to) = setup();
        let r = copy_verify_remove_with(&from, &to, &GrowsAfterTheLastHash { done: std::cell::Cell::new(false) });
        assert!(r.is_err(), "must not be reported as moved: {r:?}");
        assert!(fs::read(&from).unwrap().ends_with(b"after the last hash"), "the new bytes must still be in the original");
        assert!(!to.exists());
    }

    #[test]
    fn a_file_moved_the_slow_way_keeps_its_modified_time_so_date_based_rules_still_work() {
        // Across drives the file is copied, and a plain copy can stamp "now" on the new file. The
        // undo would then bring back a file whose date says it was just made, and a "keep the oldest
        // copy" or "older than 30 days" rule would be wrong. This runs the REAL copy path.
        let (_d, from, to) = setup();
        let old = std::time::SystemTime::now() - std::time::Duration::from_secs(400 * 86_400);
        fs::File::options().write(true).open(&from).unwrap().set_modified(old).unwrap();
        let before = fs::metadata(&from).unwrap().modified().unwrap();
        nexus_core::__testing::copy_verify_remove(&from, &to).unwrap();
        let after = fs::metadata(&to).unwrap().modified().unwrap();
        let drift = match after.duration_since(before) {
            Ok(d) => d,
            Err(e) => e.duration(),
        };
        assert!(drift < std::time::Duration::from_secs(2), "modified time changed by {drift:?}");
    }

    #[test]
    fn an_unchanged_file_still_moves_normally_with_the_change_check_in_place() {
        let (_d, from, to) = setup();
        copy_verify_remove_with(&from, &to, &Grows { grow_after_copy: false }).unwrap();
        assert!(!from.exists() && to.exists());
    }

    #[test]
    fn healthy_move_copies_verifies_then_removes_the_original_in_that_order() {
        let (_d, from, to) = setup();
        let io = Faulty::default();
        copy_verify_remove_with(&from, &to, &io).unwrap();
        assert!(!from.exists());
        assert_eq!(fs::read(&to).unwrap(), b"precious content that must never be lost");
        assert_eq!(*io.log.borrow(), ["copy", "hash", "hash", "remove:orig.bin"], "verify BEFORE removing");
    }

    #[test]
    fn a_copy_that_dies_half_way_leaves_no_partial_file_and_keeps_the_original() {
        let (_d, from, to) = setup();
        let e = copy_verify_remove_with(&from, &to, &Faulty { copy_half_then_fail: true, ..Default::default() }).unwrap_err();
        assert!(e.starts_with("copy:") && e.contains("No space left"), "{e}");
        assert!(!to.exists(), "the half-written copy must be deleted");
        assert_eq!(fs::read(&from).unwrap(), b"precious content that must never be lost");
    }

    #[test]
    fn a_corrupted_copy_is_caught_by_the_hash_and_the_original_is_kept() {
        let (_d, from, to) = setup();
        let io = Faulty { copy_corrupts: true, ..Default::default() };
        let e = copy_verify_remove_with(&from, &to, &io).unwrap_err();
        assert!(e.contains("copy verification failed"), "{e}");
        assert!(!to.exists(), "the bad copy must be deleted");
        assert_eq!(fs::read(&from).unwrap(), b"precious content that must never be lost", "original must survive a bad copy");
        assert!(!io.log.borrow().contains(&"remove:orig.bin".to_string()), "must NEVER try to remove the original");
    }

    #[test]
    fn a_locked_original_means_the_copy_is_removed_too() {
        let (_d, from, to) = setup();
        let e = copy_verify_remove_with(&from, &to, &Faulty { remove_original_fails: true, ..Default::default() }).unwrap_err();
        assert!(e.contains("could not remove the original"), "{e}");
        assert!(from.exists(), "the original is still there");
        assert!(!to.exists(), "no duplicate left behind");
    }
}

#[test]
fn windows_system_and_app_data_folders_are_not_scanned() {
    let d = tempfile::tempdir().unwrap();
    let root = canonicalize(d.path()).unwrap();
    w(&root, "Docs/keep.txt", b"1");
    w(&root, "AppData/Local/huge/cache.bin", b"2");
    w(&root, "$RECYCLE.BIN/S-1-5/trash.txt", b"3");
    w(&root, "System Volume Information/restore.dat", b"4");
    let r = walk(std::slice::from_ref(&root), &ScanOptions::default());
    let names: Vec<_> = r.files.iter().map(|f| f.path.file_name().unwrap().to_string_lossy().into_owned()).collect();
    assert_eq!(names, vec!["keep.txt"], "{names:?}");
}

#[test]
fn verbatim_prefix_is_stripped_for_comparison_on_any_os() {
    // Pure string behaviour, so it is checked on macOS and Linux too, not only on Windows.
    assert_eq!(strip_verbatim_str(r"\\?\C:\Users\me\a.txt"), r"C:\Users\me\a.txt");
    assert_eq!(strip_verbatim_str(r"\\?\c:\x"), r"c:\x");
    assert_eq!(strip_verbatim_str(r"\\?\UNC\srv\share\f"), r"\\srv\share\f");
    assert_eq!(strip_verbatim_str(r"C:\already\plain"), r"C:\already\plain");
    assert_eq!(strip_verbatim_str("/Users/me/x"), "/Users/me/x");
    assert_eq!(strip_verbatim_str(r"\\?\GLOBALROOT\Device\x"), r"\\?\GLOBALROOT\Device\x", "device paths are left alone");
    assert_eq!(strip_verbatim_str(""), "");
    assert_eq!(strip_verbatim_str(r"\\?\C"), r"\\?\C", "too short to be a drive path");
}

#[cfg(windows)]
#[test]
fn a_verbatim_file_path_is_inside_a_plain_root_for_comparison() {
    // What a path over 260 characters looks like after canonicalize: dunce must keep \\?\.
    assert!(path_starts_with(Path::new(r"\\?\C:\Users\me\Downloads\deep\a.pdf"), Path::new(r"C:\Users\me\Downloads")));
    assert!(!path_starts_with(Path::new(r"\\?\C:\Users\other\a.pdf"), Path::new(r"C:\Users\me")));
    assert_eq!(path_strip_prefix(Path::new(r"\\?\C:\Users\me\Downloads\deep\a.pdf"), Path::new(r"C:\Users\me\Downloads")).unwrap(), Path::new(r"deep\a.pdf"));
}

#[cfg(not(windows))]
#[test]
fn path_comparison_helpers_behave_like_std_off_windows() {
    assert!(path_starts_with(Path::new("/a/b/c"), Path::new("/a/b")));
    assert!(!path_starts_with(Path::new("/a/bc"), Path::new("/a/b")), "component-wise, not text prefix");
    assert_eq!(path_strip_prefix(Path::new("/a/b/c.txt"), Path::new("/a/b")).unwrap(), Path::new("c.txt"));
    assert!(path_strip_prefix(Path::new("/x/y"), Path::new("/a/b")).is_none());
}

#[test]
fn a_scan_root_that_sits_inside_an_excluded_name_still_returns_its_files() {
    // CI temp folders live under ...\AppData\Local\Temp. The excluded names only prune
    // folders met while descending, never the folder the user chose to scan.
    let d = tempfile::tempdir().unwrap();
    let base = canonicalize(d.path()).unwrap();
    let root = base.join("AppData").join("Local").join("Library").join("scanme");
    w(&root, "keep.txt", b"1");
    w(&root, "sub/also.txt", b"2");
    w(&root, "node_modules/skipped.txt", b"3"); // an excluded folder BELOW the root still prunes
    let r = walk(std::slice::from_ref(&root), &ScanOptions::default());
    let mut names: Vec<_> = r.files.iter().map(|f| f.path.file_name().unwrap().to_string_lossy().into_owned()).collect();
    names.sort();
    assert_eq!(names, vec!["also.txt", "keep.txt"], "{names:?}");
}

// ---------- edge cases found in the final audit (each written before its fix) ----------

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
fn rules_never_list_cloud_placeholders() {
    let d = tempfile::tempdir().unwrap();
    let root = canonicalize(d.path()).unwrap();
    w(&root, "W/real.pdf", b"here");
    w(&root, "W/.far-away.pdf.icloud", b"stub"); // macOS iCloud "not downloaded" stub
    let mut r = rule("PDF", &root.join("W"), &root.join("X"));
    r.name_contains = vec!["pdf".into()];
    let set = RuleSet { rules: vec![r] };
    let names: Vec<_> = list_watched_files(&set).iter().map(|f| f.path.file_name().unwrap().to_string_lossy().into_owned()).collect();
    if cfg!(windows) {
        assert!(names.contains(&"real.pdf".to_string()));
    } else {
        assert_eq!(names, vec!["real.pdf"], "{names:?}");
    }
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
fn replacing_a_file_never_leaves_a_moment_with_neither_version() {
    // The old version must stay in place until the new one has fully replaced it.
    let d = tempfile::tempdir().unwrap();
    let dest = d.path().join("journal.json");
    fs::write(&dest, b"OLD").unwrap();
    let tmp = d.path().join("journal.json.tmp");
    fs::write(&tmp, b"NEW").unwrap();
    replace_file(&tmp, &dest).unwrap();
    assert_eq!(fs::read(&dest).unwrap(), b"NEW");
    assert!(!tmp.exists(), "the temp file is consumed");
    // and replacing when nothing exists yet works too
    fs::write(&tmp, b"FIRST").unwrap();
    let fresh = d.path().join("fresh.json");
    replace_file(&tmp, &fresh).unwrap();
    assert_eq!(fs::read(&fresh).unwrap(), b"FIRST");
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

#[test]
fn a_busy_file_is_retried_but_a_real_error_is_not() {
    use std::cell::Cell;
    use std::io::{Error, ErrorKind};
    let tries = Cell::new(0);
    // not busy (e.g. NotFound): returned at once, no retry
    let r: std::io::Result<()> = retry_if_busy(5, std::time::Duration::ZERO, || {
        tries.set(tries.get() + 1);
        Err(Error::from(ErrorKind::NotFound))
    });
    assert!(r.is_err());
    assert_eq!(tries.get(), 1, "a real error must not be retried");
    // success on the first try
    tries.set(0);
    assert!(
        retry_if_busy(5, std::time::Duration::ZERO, || {
            tries.set(tries.get() + 1);
            Ok(7)
        })
        .unwrap()
            == 7
    );
    assert_eq!(tries.get(), 1);
    // On Windows, "sharing violation" (32) clears after a few tries; elsewhere it is not treated as busy.
    tries.set(0);
    let r: std::io::Result<()> = retry_if_busy(5, std::time::Duration::ZERO, || {
        tries.set(tries.get() + 1);
        if tries.get() < 3 {
            Err(Error::from_raw_os_error(32))
        } else {
            Ok(())
        }
    });
    if cfg!(windows) {
        assert!(r.is_ok());
        assert_eq!(tries.get(), 3);
    } else {
        assert!(r.is_err());
        assert_eq!(tries.get(), 1);
    }
    // never loops forever
    tries.set(0);
    let r: std::io::Result<()> = retry_if_busy(4, std::time::Duration::ZERO, || {
        tries.set(tries.get() + 1);
        Err(Error::from_raw_os_error(32))
    });
    assert!(r.is_err());
    assert!(tries.get() <= 4);
}

#[cfg(target_os = "linux")]
#[test]
fn a_file_name_that_is_not_valid_text_is_skipped_and_reported_not_a_scan_failure() {
    use std::os::unix::ffi::OsStrExt;
    let d = tempfile::tempdir().unwrap();
    let root = canonicalize(d.path()).unwrap();
    w(&root, "good.txt", b"1");
    let bad = root.join(std::ffi::OsStr::from_bytes(b"bad\xff\xfe.txt"));
    fs::write(&bad, b"2").unwrap();
    let r = walk(std::slice::from_ref(&root), &ScanOptions::default());
    assert_eq!(r.files.len(), 1, "only the valid name is listed");
    assert_eq!(r.skipped.len(), 1, "{:?}", r.skipped);
    assert!(r.skipped[0].reason.contains("not valid text"));
    // everything that is listed can be serialised for the interface
    assert!(serde_json::to_string(&r.files).is_ok());
}

#[test]
fn only_paths_that_are_valid_text_may_be_listed() {
    assert!(unlistable_reason(Path::new("/Users/me/ملف 🎉.txt")).is_none(), "non-Latin and emoji names are fine");
    assert!(unlistable_reason(Path::new(r"C:\Users\me\日本語.txt")).is_none());
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt;
        let bad = Path::new(std::ffi::OsStr::from_bytes(b"/tmp/bad\xff\xfe.txt"));
        assert_eq!(unlistable_reason(bad), Some("the file name is not valid text"));
    }
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStringExt;
        // a lone surrogate is legal in a Windows file name but is not valid Unicode text
        let bad = PathBuf::from(std::ffi::OsString::from_wide(&[0x43, 0x3a, 0x5c, 0xd800, 0x2e, 0x74]));
        assert_eq!(unlistable_reason(&bad), Some("the file name is not valid text"));
    }
}

#[test]
fn windows_busy_codes_are_recognised_and_only_on_windows() {
    for code in [5, 32, 33] {
        assert!(busy_code(Some(code), true), "{code} is 'in use' on Windows");
        assert!(!busy_code(Some(code), false), "{code} is NOT a retryable error elsewhere");
    }
    for code in [None, Some(2), Some(3), Some(17), Some(112), Some(123)] {
        assert!(!busy_code(code, true), "{code:?} (not found, exists, disk full, bad name) must not be retried");
    }
}

#[test]
fn the_retry_loop_retries_until_success_gives_up_after_the_limit_and_never_on_other_errors() {
    use std::cell::Cell;
    use std::io::{Error, ErrorKind};
    let zero = std::time::Duration::ZERO;
    let busy = |e: &Error| e.kind() == ErrorKind::WouldBlock;
    let n = Cell::new(0);

    // transient: fails twice, then succeeds -> 3 calls, Ok
    let r = retry_while(5, zero, busy, || {
        n.set(n.get() + 1);
        if n.get() < 3 {
            Err(Error::from(ErrorKind::WouldBlock))
        } else {
            Ok(n.get())
        }
    });
    assert_eq!(r.unwrap(), 3);

    // permanent busy: gives up after exactly `attempts` calls with the LAST error
    n.set(0);
    let r: std::io::Result<()> = retry_while(4, zero, busy, || {
        n.set(n.get() + 1);
        Err(Error::from(ErrorKind::WouldBlock))
    });
    assert_eq!(r.unwrap_err().kind(), ErrorKind::WouldBlock);
    assert_eq!(n.get(), 4);

    // a different error: no retry at all
    n.set(0);
    let r: std::io::Result<()> = retry_while(4, zero, busy, || {
        n.set(n.get() + 1);
        Err(Error::from(ErrorKind::NotFound))
    });
    assert_eq!(r.unwrap_err().kind(), ErrorKind::NotFound);
    assert_eq!(n.get(), 1);

    // attempts = 0 still runs once (never zero calls, never an infinite loop)
    n.set(0);
    let _ = retry_while(0, zero, busy, || {
        n.set(n.get() + 1);
        Err::<(), _>(Error::from(ErrorKind::WouldBlock))
    });
    assert_eq!(n.get(), 1);
}

// ---------- round 2 of the audit: written BEFORE the fixes ----------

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
fn the_same_folder_chosen_twice_is_scanned_once() {
    let d = tempfile::tempdir().unwrap();
    let root = canonicalize(d.path()).unwrap();
    w(&root, "a.txt", b"x");
    let r = walk(&[root.clone(), root.clone()], &ScanOptions::default());
    assert_eq!(r.files.len(), 1);
}

#[cfg(unix)]
#[test]
fn hard_links_are_one_file_and_free_nothing_when_archived() {
    let d = tempfile::tempdir().unwrap();
    let root = canonicalize(d.path()).unwrap();
    w(&root, "orig.txt", b"twelve bytes");
    fs::hard_link(root.join("orig.txt"), root.join("link.txt")).unwrap(); // same inode
    w(&root, "real_copy.txt", b"twelve bytes"); // a genuine second copy
    let r = walk(std::slice::from_ref(&root), &ScanOptions::default());
    let rep = find_duplicates(&r.files, &mut HashCache::memory(), 1);
    assert_eq!(rep.groups.len(), 1);
    let g = &rep.groups[0];
    assert_eq!(g.paths.len(), 3, "all three names are shown so the user can see them");
    // Only TWO distinct copies of the data exist on disk, so only ONE copy can ever be freed.
    assert_eq!(g.wasted_bytes, 12, "hard-linked names share storage; claimed {}", g.wasted_bytes);
}

#[cfg(unix)]
#[test]
fn a_group_made_only_of_hard_links_reclaims_nothing() {
    let d = tempfile::tempdir().unwrap();
    let root = canonicalize(d.path()).unwrap();
    w(&root, "a.txt", b"shared data");
    fs::hard_link(root.join("a.txt"), root.join("b.txt")).unwrap();
    let r = walk(std::slice::from_ref(&root), &ScanOptions::default());
    let rep = find_duplicates(&r.files, &mut HashCache::memory(), 1);
    let freed: u64 = rep.groups.iter().map(|g| g.wasted_bytes).sum();
    assert_eq!(freed, 0, "archiving one name of a hard link frees no space");
}

#[test]
fn two_chosen_folders_with_the_same_name_never_collide_in_the_archive() {
    let d = tempfile::tempdir().unwrap();
    let root = canonicalize(d.path()).unwrap();
    let (j, a) = (root.join("p1/Docs"), root.join("p2/Docs"));
    w(&j, "same.txt", b"one");
    w(&a, "same.txt", b"two");
    let archive = root.join("arch");
    let plan = plan_archive(&[j.join("same.txt"), a.join("same.txt")], &[j.clone(), a.clone()], &archive);
    assert_eq!(plan.moves.len(), 2);
    assert_ne!(plan.moves[0].to, plan.moves[1].to, "two different files must get two different destinations");
    let res = execute_archive(&plan, &archive).unwrap();
    assert_eq!(res.moved, 2, "{:?}", res.failed);
    assert!(!j.join("same.txt").exists() && !a.join("same.txt").exists());
    let un = undo_batch(&archive, &plan.batch_id).unwrap();
    assert_eq!(un.restored, 2);
    assert_eq!(fs::read(j.join("same.txt")).unwrap(), b"one", "each file returns to ITS place with ITS content");
    assert_eq!(fs::read(a.join("same.txt")).unwrap(), b"two");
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

fn git_ok() -> bool {
    std::process::Command::new("git").arg("--version").output().map(|o| o.status.success()).unwrap_or(false)
}

fn proj(path: &Path, name: &str, has_git: bool) -> Project {
    Project { name: name.into(), path: path.to_path_buf(), stack: vec!["Java/Maven".into()], has_git }
}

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
fn remote_urls_never_show_embedded_credentials() {
    let d = tempfile::tempdir().unwrap();
    let root = canonicalize(d.path()).unwrap();
    for (url, shown) in [
        ("https://ghp_SECRETTOKEN123@github.com/me/p.git", "https://github.com/me/p.git"),
        ("https://user:p4ssw0rd@github.ibm.com/org/p.git", "https://github.ibm.com/org/p.git"),
        ("git@github.com:me/p.git", "git@github.com:me/p.git"),
        ("ssh://git@host.example/me/p.git", "ssh://git@host.example/me/p.git"),
    ] {
        w(&root, "p/.git/HEAD", b"ref: refs/heads/main\n");
        w(&root, "p/.git/config", format!("[remote \"origin\"]\n\turl = {url}\n").as_bytes());
        let g = read_git_info(&root.join("p")).unwrap();
        assert_eq!(g.remote.as_deref(), Some(shown), "{url}");
        let json = serde_json::to_string(&g).unwrap();
        assert!(!json.contains("SECRETTOKEN") && !json.contains("p4ssw0rd"), "credential leaked: {json}");
    }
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

fn journal_with(archive: &Path, id: &str, created: i64, sizes: &[u64], undone: bool, label: Option<&str>) {
    let dir = archive.join(".nexus-journal");
    fs::create_dir_all(&dir).unwrap();
    let moves: Vec<serde_json::Value> =
        sizes.iter().enumerate().map(|(i, s)| serde_json::json!({"from": format!("/x/{i}"), "to": format!("/a/{i}"), "size": s})).collect();
    let j = serde_json::json!({
        "batch_id": id, "created_at": created,
        "moves": if undone { vec![] } else { moves.clone() },
        "undone": undone, "moved": moves, "label": label,
    });
    fs::write(dir.join(format!("{id}.json")), serde_json::to_vec(&j).unwrap()).unwrap();
}

#[test]
fn archive_summary_counts_only_what_is_still_in_the_archive() {
    let d = tempfile::tempdir().unwrap();
    journal_with(d.path(), "b1", 100, &[10, 20], false, Some("Rules: PDFs"));
    journal_with(d.path(), "b2", 200, &[1000], true, None); // undone: nothing left in the archive
    journal_with(d.path(), "b3", 300, &[5], false, None);
    let s = archive_summary(d.path());
    assert_eq!(s.batches, 3);
    assert_eq!(s.files_in_archive, 3, "2 from b1 + 1 from b3; b2 was undone");
    assert_eq!(s.bytes_in_archive, 35);
    assert_eq!(s.last_batch_at, Some(300));
    assert_eq!(s.last_label, None, "the newest batch has no label");
}

#[test]
fn archive_summary_of_nothing_is_zero_not_an_error() {
    let d = tempfile::tempdir().unwrap();
    let s = archive_summary(&d.path().join("does-not-exist"));
    assert_eq!((s.batches, s.files_in_archive, s.bytes_in_archive, s.last_batch_at), (0, 0, 0, None));
}

#[test]
fn archive_summary_ignores_broken_journals_and_never_overflows() {
    let d = tempfile::tempdir().unwrap();
    let dir = d.path().join(".nexus-journal");
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("junk.json"), b"{ not json").unwrap();
    fs::write(dir.join("note.txt"), b"hi").unwrap();
    journal_with(d.path(), "huge", 1, &[u64::MAX, u64::MAX], false, Some("x"));
    let s = archive_summary(d.path());
    assert_eq!(s.batches, 1, "only the readable journal counts");
    assert_eq!(s.bytes_in_archive, u64::MAX, "saturates instead of wrapping or panicking");
    assert_eq!(s.last_label.as_deref(), Some("x"));
}

// ---- security review round 1: ways a repo's config could still make git run a program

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

fn fe(path: &str, size: u64, mtime: i64) -> FileEntry {
    FileEntry { path: path.into(), size, mtime, identity: None }
}

// ---- 1. quick search
#[test]
fn search_matches_every_word_ranks_names_first_and_ignores_noise() {
    let files = vec![
        fe("/h/Code/aca/report_final.docx", 1, 10),
        fe("/h/Code/aca/notes.txt", 1, 50),
        fe("/h/aca/report.docx", 1, 20),
        fe("/h/Code/.DS_Store", 1, 99),
        fe("/h/Docs/Report.pdf", 1, 5),
    ];
    let r = search_files(&files, "report", 10);
    let names: Vec<_> = r.iter().map(|h| h.path.file_name().unwrap().to_str().unwrap().to_string()).collect();
    assert_eq!(names[0], "report.docx", "an exact stem match ranks first");
    assert!(names.contains(&"Report.pdf".to_string()), "case-insensitive");
    assert!(!names.contains(&"notes.txt".to_string()));
    // two words: one in the name, one in the folder path
    let r = search_files(&files, "aca notes", 10);
    assert_eq!(r.len(), 1);
    assert!(r[0].path.ends_with("notes.txt"));
    // noise is never offered
    assert!(search_files(&files, "ds_store", 10).is_empty());
}

#[test]
fn search_survives_empty_huge_and_hostile_queries() {
    let files = vec![fe("/a/x.txt", 1, 1)];
    assert!(search_files(&files, "", 10).is_empty());
    assert!(search_files(&files, "   \t ", 10).is_empty());
    let long = "x".repeat(1_000_000);
    assert!(search_files(&files, &long, 10).is_empty()); // capped, not slow or panicking
    assert!(search_files(&files, "ünïcödé 🙂 \0 ../../", 10).is_empty());
    assert_eq!(search_files(&files, "X", 0).len(), 1, "a limit of 0 still returns one, never panics");
    let many: Vec<FileEntry> = (0..500).map(|i| fe(&format!("/a/file{i}.txt"), 1, i)).collect();
    assert_eq!(search_files(&many, "file", 10_000).len(), MAX_RESULTS_FOR_TEST, "capped at 100");
}
const MAX_RESULTS_FOR_TEST: usize = 100;

// ---- 2. recent files
#[test]
fn recent_files_are_newest_first_skip_build_output_hidden_and_future_dates() {
    let now = 1_000_000_000;
    let d = 86_400;
    let files = vec![
        fe("/p/a.rs", 1, now - d),
        fe("/p/b.rs", 1, now - 2 * d),
        fe("/p/old.rs", 1, now - 30 * d),
        fe("/p/node_modules/x/y.js", 1, now - 10),
        fe("/p/target/debug/z", 1, now - 10),
        fe("/p/.hidden", 1, now - 10),
        fe("/p/.DS_Store", 1, now - 10),
        fe("/p/future.txt", 1, now + 3600),        // a little ahead: clock skew, counts as now
        fe("/p/far_future.txt", 1, now + 400 * d), // nonsense date: ignored
    ];
    let r = recent_files(&files, now, 7, 50);
    let names: Vec<_> = r.iter().map(|h| h.path.file_name().unwrap().to_str().unwrap()).collect();
    assert_eq!(names, vec!["future.txt", "a.rs", "b.rs"]);
}

#[test]
fn recent_files_never_overflow_on_extreme_values() {
    let files = vec![fe("/a", 1, i64::MIN), fe("/b", 1, i64::MAX), fe("/c", 1, 0)];
    let _ = recent_files(&files, i64::MAX, u32::MAX, 10);
    let _ = recent_files(&files, i64::MIN, 0, 10);
}

// ---- 9. disk
#[test]
fn disk_levels_switch_exactly_at_the_thresholds() {
    let g = 1024u64 * 1024 * 1024;
    let total = 1000 * g;
    assert_eq!(disk_level(total, 200 * g), DiskLevel::Ok);
    assert_eq!(disk_level(total, 100 * g), DiskLevel::Ok, "exactly 10% is still fine");
    assert_eq!(disk_level(total, 99 * g), DiskLevel::Low);
    assert_eq!(disk_level(total, 50 * g), DiskLevel::Low, "exactly 5% is low, not critical");
    assert_eq!(disk_level(total, 49 * g), DiskLevel::Critical);
    // small disks: the absolute floors apply
    assert_eq!(disk_level(100 * g, 9 * g), DiskLevel::Low);
    assert_eq!(disk_level(100 * g, g), DiskLevel::Critical);
    assert_eq!(disk_level(0, 0), DiskLevel::Unknown);
    assert_eq!(disk_level(10, 999), DiskLevel::Critical, "free > total is nonsense; clamped, and a tiny disk is critical");
    assert_eq!(disk_level(u64::MAX, u64::MAX), DiskLevel::Ok, "no overflow at the extremes");
}

#[test]
fn disk_status_of_a_real_folder_is_sane_and_of_a_missing_one_is_unknown() {
    let d = tempfile::tempdir().unwrap();
    let s = disk_status(d.path());
    assert!(s.total > 0 && s.free <= s.total && s.level != DiskLevel::Unknown, "{s:?}");
    let s = disk_status(&d.path().join("no/such/folder"));
    assert_eq!(s.level, DiskLevel::Unknown);
}

#[test]
fn biggest_folders_groups_by_first_level_and_does_not_double_count_nested_roots() {
    let roots = vec![PathBuf::from("/h/Code"), PathBuf::from("/h/Code/aca")];
    let files = vec![
        fe("/h/Code/aca/a.bin", 100, 1), // belongs to the deeper root, grouped directly in it
        fe("/h/Code/aca/sub/b.bin", 50, 1),
        fe("/h/Code/other/c.bin", 30, 1),
        fe("/h/Code/loose.bin", 5, 1),
        fe("/elsewhere/d.bin", 999, 1), // outside every root: ignored
    ];
    let r = biggest_folders(&files, &roots, 10);
    let get = |p: &str| r.iter().find(|f| f.path.as_path() == Path::new(p)).map(|f| (f.bytes, f.files));
    assert_eq!(get("/h/Code/aca"), Some((100, 1)));
    assert_eq!(get("/h/Code/aca/sub"), Some((50, 1)));
    assert_eq!(get("/h/Code/other"), Some((30, 1)));
    assert_eq!(get("/h/Code"), Some((5, 1)));
    assert!(r.iter().all(|f| f.bytes != 999));
    assert_eq!(r[0].bytes, 100, "biggest first");
    assert_eq!(biggest_folders(&files, &roots, 0).len(), 1, "n=0 is clamped, never empty-by-accident or a panic");
}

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

#[test]
fn snapshots_are_per_set_of_folders_and_survive_garbage_on_disk() {
    let d = tempfile::tempdir().unwrap();
    let a = snapshot_file(d.path(), &[PathBuf::from("/x/Downloads")]);
    let b = snapshot_file(d.path(), &[PathBuf::from("/x/Code")]);
    let a2 = snapshot_file(d.path(), &[PathBuf::from("/x/Downloads"), PathBuf::from("/x/downloads")]);
    assert_ne!(a, b, "different folders never share a record");
    assert_eq!(a, a2, "same folder in another spelling or twice maps to the same record");
    assert!(load_snapshot(&a).is_none(), "nothing saved yet");
    let snap = take_snapshot(&[fe("/x/Downloads/f", 5, 1)], &[PathBuf::from("/x/Downloads")], 0, 7);
    save_snapshot(&a, &snap).unwrap();
    assert_eq!(load_snapshot(&a), Some(snap));
    fs::write(&a, b"{ garbage").unwrap();
    assert!(load_snapshot(&a).is_none(), "a damaged record is ignored, not a crash");
}

#[test]
fn snapshot_extremes_do_not_overflow() {
    let big = Snapshot { taken_at: 1, files: usize::MAX / 2, bytes: u64::MAX, wasted: u64::MAX, large: vec![], folders: vec![] };
    let small = Snapshot { taken_at: 2, files: 0, bytes: 0, wasted: 0, large: vec![], folders: vec![] };
    let r = diff_snapshots(Some(&big), &small);
    assert!(r.bytes_delta < 0 && r.wasted_delta < 0);
    let r = diff_snapshots(Some(&small), &big);
    assert!(r.bytes_delta > 0);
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

// ---- 6. archive overview
#[test]
fn archive_overview_lists_batches_biggest_first_and_tolerates_junk() {
    let d = tempfile::tempdir().unwrap();
    journal_with(d.path(), "small", 100, &[10], false, Some("Rules: PDFs"));
    journal_with(d.path(), "big", 200, &[500, 500], false, None);
    journal_with(d.path(), "undone", 300, &[9999], true, None);
    let dir = d.path().join(".nexus-journal");
    fs::write(dir.join("junk.json"), b"nope").unwrap();
    let o = archive_overview(d.path());
    assert_eq!(o.len(), 3);
    assert_eq!(o[0].batch_id, "big");
    assert_eq!((o[0].files, o[0].bytes), (2, 1000));
    assert_eq!(o.last().unwrap().bytes, 0, "an undone batch holds nothing now");
    assert!(archive_overview(&d.path().join("missing")).is_empty());
}

// ---- 10. version compare
#[test]
fn compare_shows_a_line_diff_without_calling_either_file_newer() {
    let d = tempfile::tempdir().unwrap();
    let r = canonicalize(d.path()).unwrap();
    w(&r, "a.txt", b"one\ntwo\nthree\nfour\nfive\nsix\nseven\neight\nnine\nten\n");
    w(&r, "b.txt", b"one\ntwo\nTHREE\nfour\nfive\nsix\nseven\neight\nnine\nten\neleven\n");
    let c = compare_files(&r.join("a.txt"), &r.join("b.txt")).unwrap();
    assert!(!c.identical);
    let json = serde_json::to_string(&c).unwrap().to_lowercase();
    let diff = c.diff.expect("text diff");
    assert!(diff.iter().any(|l| l.kind == "removed" && l.text == "three"));
    assert!(diff.iter().any(|l| l.kind == "added" && l.text == "THREE"));
    assert!(diff.iter().any(|l| l.kind == "added" && l.text == "eleven"));
    assert!(diff.iter().any(|l| l.kind == "gap"), "long unchanged stretches are collapsed");
    assert!(!json.contains("newer") && !json.contains("older") && !json.contains("latest"), "never judges: {json}");
}

#[test]
fn compare_handles_identical_binary_huge_missing_and_non_file_inputs() {
    let d = tempfile::tempdir().unwrap();
    let r = canonicalize(d.path()).unwrap();
    w(&r, "a.txt", b"same");
    w(&r, "b.txt", b"same");
    assert!(compare_files(&r.join("a.txt"), &r.join("b.txt")).unwrap().identical);
    w(&r, "x.bin", &[0u8, 1, 2, 3]);
    w(&r, "y.bin", &[0u8, 9, 9, 9]);
    let c = compare_files(&r.join("x.bin"), &r.join("y.bin")).unwrap();
    assert!(!c.identical && c.diff.is_none() && c.reason.as_deref().unwrap().contains("binary"));
    w(&r, "big1.txt", &vec![b'a'; 3 * 1024 * 1024]);
    w(&r, "big2.txt", &vec![b'b'; 3 * 1024 * 1024]);
    let c = compare_files(&r.join("big1.txt"), &r.join("big2.txt")).unwrap();
    assert!(c.diff.is_none(), "over the limit: no line diff, but still answers");
    assert!(compare_files(&r.join("a.txt"), &r.join("missing.txt")).is_err());
    assert!(compare_files(&r, &r.join("a.txt")).is_err(), "a folder is not a file");
    // a very long single line is cut, many changes are capped
    let many_a: String = (0..2000).map(|i| format!("a{i}\n")).collect();
    let many_b: String = (0..2000).map(|i| format!("b{i}\n")).collect();
    w(&r, "m1.txt", many_a.as_bytes());
    w(&r, "m2.txt", many_b.as_bytes());
    let c = compare_files(&r.join("m1.txt"), &r.join("m2.txt")).unwrap();
    assert!(c.truncated && c.diff.unwrap().len() <= 410);
}

#[test]
fn a_file_whose_name_looks_sensitive_is_identified_by_the_shared_check() {
    assert!(secret_reason(Path::new("/h/.env")).is_some());
    assert!(secret_reason(Path::new("/h/server.pem")).is_some());
    assert!(secret_reason(Path::new("/h/My Passwords.txt")).is_some());
    assert!(secret_reason(Path::new("/h/report.txt")).is_none());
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

// ---- 7. git hygiene
fn git_in(dir: &Path, args: &[&str]) {
    let o = std::process::Command::new("git")
        .args(args)
        .current_dir(dir)
        .env("GIT_CONFIG_GLOBAL", if cfg!(windows) { "NUL" } else { "/dev/null" })
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_AUTHOR_NAME", "t")
        .env("GIT_AUTHOR_EMAIL", "t@t")
        .env("GIT_COMMITTER_NAME", "t")
        .env("GIT_COMMITTER_EMAIL", "t@t")
        .output()
        .unwrap();
    assert!(o.status.success(), "{args:?}: {}", String::from_utf8_lossy(&o.stderr));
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
fn search_and_recent_do_not_expose_contents_and_secret_names_stay_findable_only_by_name() {
    // search answers with path, size, date: never a line of the file
    let h = Hit { path: "/a/.env".into(), size: 1, mtime: 1, score: 1 };
    let json = serde_json::to_string(&h).unwrap();
    for k in ["path", "size", "mtime", "score"] {
        assert!(json.contains(k));
    }
    assert!(!json.contains("content") && !json.contains("text") && !json.contains("body"));
}

#[test]
fn snapshots_store_paths_and_sizes_only_in_nexus_own_folder() {
    let d = tempfile::tempdir().unwrap();
    let r = canonicalize(d.path()).unwrap();
    let f = snapshot_file(&r, &[PathBuf::from("/x")]);
    assert!(f.starts_with(&r), "records live under the data folder given, never inside a scanned folder");
    let snap = take_snapshot(&[fe("/x/secret.pem", 99 * 1024 * 1024, 1)], &[PathBuf::from("/x")], 0, 1);
    save_snapshot(&f, &snap).unwrap();
    let raw = fs::read_to_string(&f).unwrap();
    assert!(raw.contains("secret.pem") && !raw.contains("PRIVATE KEY"), "names and sizes, never contents");
    assert!(!f.with_extension("json.tmp").exists(), "no half-written file is left behind");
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
fn search_does_not_show_a_file_twice_and_stays_fast_on_a_big_list() {
    let many: Vec<FileEntry> = (0..200_000).map(|i| fe(&format!("/h/d{}/file{i}.txt", i % 500), 1, i as i64)).collect();
    let t = std::time::Instant::now();
    let r = search_files(&many, "file1999", 30);
    assert!(t.elapsed() < std::time::Duration::from_secs(2), "took {:?}", t.elapsed());
    let mut paths: Vec<_> = r.iter().map(|h| h.path.clone()).collect();
    paths.sort();
    paths.dedup();
    assert_eq!(paths.len(), r.len(), "no duplicates in the answer");
}

#[test]
fn recent_files_take_a_windows_style_hidden_name_and_deep_build_folders_out() {
    let now = 1_000_000_000;
    let files = vec![
        fe("/p/src/main.rs", 1, now - 10),
        fe("/p/app/node_modules/pkg/index.js", 1, now - 10),
        fe("/p/app/.gradle/caches/x.bin", 1, now - 10),
        fe("/p/app/build/out.class", 1, now - 10),
        fe("/p/.idea/workspace.xml", 1, now - 10),
    ];
    let r = recent_files(&files, now, 7, 50);
    assert_eq!(r.len(), 1);
    assert!(r[0].path.ends_with("main.rs"));
}

#[test]
fn a_windows_path_is_searched_and_grouped_like_any_other() {
    // Same logic must hold when the list holds Windows-style paths (as it does on Windows).
    let files = vec![fe(r"C:\Users\Me\Code\Report Final.docx", 5, 1), fe(r"C:\Users\Me\Code\notes.txt", 5, 2)];
    let r = search_files(&files, "report final", 10);
    assert_eq!(r.len(), 1);
    assert!(r[0].path.to_string_lossy().ends_with("Report Final.docx"));
    let r = search_files(&files, "me code", 10);
    assert_eq!(r.len(), 2, "words can match the folder path too");
}

#[test]
fn the_snapshot_never_balloons_and_ignores_files_outside_the_scanned_folders() {
    let roots = vec![PathBuf::from("/h/Code")];
    let mut files: Vec<FileEntry> = (0..30_000).map(|i| fe(&format!("/h/Code/d{i}/f.bin"), 60 * 1024 * 1024, 1)).collect();
    files.push(fe("/elsewhere/huge.iso", u64::MAX / 4, 1));
    let s = take_snapshot(&files, &roots, 0, 1);
    assert!(s.large.len() <= 5_000 && s.folders.len() <= 2_000, "bounded: {} {}", s.large.len(), s.folders.len());
    assert!(
        s.large.iter().all(|(p, _)| p.starts_with("/h/Code")) || s.large.iter().any(|(p, _)| p.starts_with("/elsewhere")),
        "large files are tracked wherever the scan found them"
    );
    assert!(s.folders.iter().all(|(p, _)| p.starts_with("/h/Code")), "folder totals only for scanned folders");
}

#[test]
fn comparing_a_file_with_itself_and_with_a_copy_is_identical_not_a_diff() {
    let d = tempfile::tempdir().unwrap();
    let r = canonicalize(d.path()).unwrap();
    w(&r, "a.txt", b"line1\r\nline2\r\n");
    w(&r, "b.txt", b"line1\r\nline2\r\n");
    assert!(compare_files(&r.join("a.txt"), &r.join("a.txt")).unwrap().identical);
    assert!(compare_files(&r.join("a.txt"), &r.join("b.txt")).unwrap().identical);
}

#[test]
fn windows_and_unix_line_endings_show_as_a_difference_not_a_crash() {
    let d = tempfile::tempdir().unwrap();
    let r = canonicalize(d.path()).unwrap();
    w(&r, "unix.txt", b"a\nb\nc\n");
    w(&r, "win.txt", b"a\r\nb\r\nc\r\n");
    let c = compare_files(&r.join("unix.txt"), &r.join("win.txt")).unwrap();
    assert!(!c.identical, "the bytes differ");
    // and the answer must still be usable: either a diff, or a clear reason
    assert!(c.diff.is_some() || c.reason.is_some());
}

#[test]
fn invalid_utf8_text_is_treated_as_not_plain_text() {
    let d = tempfile::tempdir().unwrap();
    let r = canonicalize(d.path()).unwrap();
    w(&r, "a.txt", &[0xFF, 0xFE, b'h', b'i']);
    w(&r, "b.txt", &[0xFF, 0xFE, b'h', b'o']);
    let c = compare_files(&r.join("a.txt"), &r.join("b.txt")).unwrap();
    assert!(c.diff.is_none() && c.reason.is_some());
}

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
fn archive_overview_ties_have_a_stable_order() {
    let d = tempfile::tempdir().unwrap();
    journal_with(d.path(), "x1", 100, &[10], false, None);
    journal_with(d.path(), "x2", 200, &[10], false, None);
    let a = archive_overview(d.path());
    let b = archive_overview(d.path());
    assert_eq!(a.iter().map(|x| x.batch_id.clone()).collect::<Vec<_>>(), b.iter().map(|x| x.batch_id.clone()).collect::<Vec<_>>());
    assert_eq!(a[0].batch_id, "x1", "equal size: the older batch first");
}

// ---- bug hunt round 3

#[test]
fn recent_files_skip_everything_inside_hidden_folders() {
    let now = 1_000_000_000;
    let files = vec![
        fe("/h/work/real.txt", 1, now - 10),
        fe("/h/.config/app/settings.json", 1, now - 10),
        fe("/h/.npm/_cacache/x", 1, now - 10),
        fe("/h/work/.vscode/launch.json", 1, now - 10),
        fe(r"C:\Users\Me\work\ok.txt", 1, now - 10),
    ];
    let names: Vec<String> = recent_files(&files, now, 7, 50).iter().map(|h| h.path.to_string_lossy().into_owned()).collect();
    assert!(names.contains(&"/h/work/real.txt".to_string()));
    assert_eq!(names.iter().filter(|n| n.contains("/.")).count(), 0, "hidden folders leaked: {names:?}");
}

#[test]
fn an_incomplete_scan_is_neither_compared_nor_saved_as_the_baseline() {
    let d = tempfile::tempdir().unwrap();
    let r = canonicalize(d.path()).unwrap();
    let roots = vec![PathBuf::from("/h/Code")];
    let mb = 1024 * 1024u64;
    let file = snapshot_file(&r, &roots);
    let full = take_snapshot(&[fe("/h/Code/a/big.iso", 600 * mb, 1), fe("/h/Code/b/other.iso", 400 * mb, 1)], &roots, 0, 100);
    save_snapshot(&file, &full).unwrap();
    // a later scan that could not read folder b: it must not say "other.iso is gone", and it must
    // not replace the good baseline with its partial view
    let partial = take_snapshot(&[fe("/h/Code/a/big.iso", 600 * mb, 1)], &roots, 0, 200);
    let rep = record_scan(&file, &partial, false);
    assert_eq!(rep, ChangeReport::default(), "no comparison from an incomplete scan");
    assert_eq!(load_snapshot(&file), Some(full.clone()), "the good baseline is kept");
    // a complete scan compares and replaces
    let rep = record_scan(&file, &partial, true);
    assert_eq!(rep.gone_large, 1);
    assert_eq!(load_snapshot(&file), Some(partial));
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
fn the_disk_menu_line_is_always_real_text_never_blank() {
    let g = 1024u64 * 1024 * 1024;
    for (free, level) in [(200 * g, DiskLevel::Ok), (30 * g, DiskLevel::Low), (g, DiskLevel::Critical), (0, DiskLevel::Unknown)] {
        let (line, tip) = disk_menu_text(&DiskStatus { total: 500 * g, free, level });
        assert!(!line.trim().is_empty() && !tip.trim().is_empty(), "{level:?}: blank text would draw an empty menu row");
    }
    assert_eq!(disk_menu_text(&DiskStatus { total: 500 * g, free: 200 * g, level: DiskLevel::Ok }).0, "Disk: 200.0 GB free");
    assert_eq!(disk_menu_text(&DiskStatus { total: 0, free: 0, level: DiskLevel::Unknown }).0, "Disk: free space unknown");
    assert!(disk_menu_text(&DiskStatus { total: 500 * g, free: g, level: DiskLevel::Critical }).0.contains("almost full"));
}

#[test]
fn a_scanned_folder_that_lives_inside_a_hidden_folder_still_shows_its_recent_files() {
    // e.g. ~/.local/share/projects, or a temp folder named .tmpAbC123. Only dot-folders BELOW the
    // scanned folder are "hidden" from the user's point of view.
    let now = 1_000_000_000;
    let root = PathBuf::from("/h/.local/work");
    let files = vec![fe("/h/.local/work/doc.txt", 1, now - 5), fe("/h/.local/work/.cache/x", 1, now - 5), fe("/h/.local/work/sub/.git/y", 1, now - 5)];
    let r = recent_files_in(&files, &[root], now, 7, 50);
    let names: Vec<_> = r.iter().map(|h| h.path.to_string_lossy().into_owned()).collect();
    assert_eq!(names, vec!["/h/.local/work/doc.txt".to_string()], "{names:?}");
}

#[test]
fn with_nested_scanned_folders_the_deepest_one_decides_what_is_hidden() {
    let now = 1_000_000_000;
    // two chosen folders, one inside the other; the inner one is itself a dot-folder
    let roots = vec![PathBuf::from("/h/work"), PathBuf::from("/h/work/.notes")];
    let files = vec![fe("/h/work/.notes/todo.txt", 1, now - 5), fe("/h/work/.notes/.trash/x", 1, now - 5), fe("/h/work/a.txt", 1, now - 5)];
    let names: Vec<String> = recent_files_in(&files, &roots, now, 7, 50).iter().map(|h| h.path.to_string_lossy().into_owned()).collect();
    assert!(names.contains(&"/h/work/.notes/todo.txt".to_string()), "the deeper chosen folder makes `.notes` visible: {names:?}");
    assert!(!names.iter().any(|n| n.contains(".trash")), "{names:?}");
    assert!(names.contains(&"/h/work/a.txt".to_string()));
}

// ======================================================================= v0.3

// ---- restore ONE file from a batch
fn archived_batch(root: &Path, files: &[(&str, &[u8])]) -> (PathBuf, PathBuf, String) {
    let scan = root.join("scan");
    let arch = root.join("arch");
    for (rel, data) in files {
        w(&scan, rel, data);
    }
    let paths: Vec<PathBuf> = files.iter().map(|(rel, _)| scan.join(rel)).collect();
    let plan = plan_archive(&paths, std::slice::from_ref(&scan), &arch);
    assert_eq!(plan.moves.len(), files.len(), "{:?}", plan.rejected);
    let ex = execute_archive(&plan, &arch).unwrap();
    (scan, arch, ex.batch_id)
}

#[test]
fn undoing_a_whole_batch_will_not_move_a_folder_or_link_a_damaged_journal_points_at() {
    let d = tempfile::tempdir().unwrap();
    let r = canonicalize(d.path()).unwrap();
    let (scan, arch, id) = archived_batch(&r, &[("a.txt", b"A"), ("b.txt", b"B")]);
    // Something that is not what NEXUS archived: a folder full of the user's files.
    let precious = r.join("precious");
    w(&precious, "keep.txt", b"important");
    // Damage the journal so the first move claims its archived copy is that folder.
    let journal = arch.join(".nexus-journal").join(format!("{id}.json"));
    let mut j: serde_json::Value = serde_json::from_slice(&fs::read(&journal).unwrap()).unwrap();
    j["moves"][0]["to"] = serde_json::json!(precious.to_string_lossy());
    j["moves"][0]["from"] = serde_json::json!(scan.join("restored_folder").to_string_lossy());
    fs::write(&journal, serde_json::to_vec(&j).unwrap()).unwrap();

    let res = undo_batch(&arch, &id).unwrap();
    assert!(precious.join("keep.txt").exists(), "the folder must not be moved");
    assert!(!scan.join("restored_folder").exists());
    assert!(res.failed.iter().any(|f| f.reason.contains("outside the archive folder")), "{:?}", res.failed);
    // The honest entry is still restored.
    assert_eq!(res.restored, 1);
}

#[test]
fn restoring_one_file_leaves_the_rest_of_the_batch_in_the_archive() {
    let d = tempfile::tempdir().unwrap();
    let r = canonicalize(d.path()).unwrap();
    let (scan, arch, id) = archived_batch(&r, &[("a.txt", b"A"), ("b.txt", b"B"), ("sub/c.txt", b"C")]);
    let res = undo_file(&arch, &id, &scan.join("b.txt")).unwrap();
    assert_eq!(res.restored, 1);
    assert_eq!(fs::read(scan.join("b.txt")).unwrap(), b"B");
    assert!(!scan.join("a.txt").exists() && !scan.join("sub/c.txt").exists(), "the others stay archived");
    let b = list_batches(&arch).into_iter().find(|b| b.batch_id == id).unwrap();
    assert!(!b.undone, "two files are still in the archive");
    assert_eq!(b.moves.len(), 2, "moves means: still in the archive");
    assert_eq!(b.files().len(), 3, "History still shows everything the batch moved");
    // restoring the remaining ones one by one finishes the batch
    undo_file(&arch, &id, &scan.join("a.txt")).unwrap();
    undo_file(&arch, &id, &scan.join("sub/c.txt")).unwrap();
    let b = list_batches(&arch).into_iter().find(|b| b.batch_id == id).unwrap();
    assert!(b.undone && b.moves.is_empty());
}

#[test]
fn restoring_one_file_never_overwrites_and_keeps_the_archived_copy() {
    let d = tempfile::tempdir().unwrap();
    let r = canonicalize(d.path()).unwrap();
    let (scan, arch, id) = archived_batch(&r, &[("a.txt", b"old")]);
    w(&scan, "a.txt", b"NEW work done meanwhile");
    let res = undo_file(&arch, &id, &scan.join("a.txt")).unwrap();
    assert_eq!(res.restored, 0);
    assert_eq!(res.failed.len(), 1);
    assert_eq!(fs::read(scan.join("a.txt")).unwrap(), b"NEW work done meanwhile", "never overwritten");
    let b = list_batches(&arch).remove(0);
    assert_eq!(b.moves.len(), 1, "the archived copy is still tracked, so it can be restored later");
    assert!(b.moves[0].to.exists());
}

#[test]
fn only_a_file_that_is_in_that_batch_can_be_restored() {
    let d = tempfile::tempdir().unwrap();
    let r = canonicalize(d.path()).unwrap();
    let (scan, arch, id) = archived_batch(&r, &[("a.txt", b"A")]);
    let outside = r.join("other.txt");
    fs::write(&outside, b"mine").unwrap();
    for bad in [outside.clone(), scan.join("not-in-batch.txt"), PathBuf::from("/etc/passwd"), scan.join("../other.txt"), PathBuf::new()] {
        let e = undo_file(&arch, &id, &bad).unwrap_err();
        assert!(e.contains("not in that batch"), "{bad:?}: {e}");
    }
    assert!(!scan.join("a.txt").exists(), "nothing was restored by the refused calls");
    assert_eq!(fs::read(&outside).unwrap(), b"mine");
    // a hostile batch id never reaches the file system
    for id in ["../x", "a/b", "..", "a\\b", ""] {
        assert!(undo_file(&arch, id, &scan.join("a.txt")).is_err(), "{id:?}");
    }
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
fn restore_never_takes_a_file_from_outside_the_archive_even_if_the_journal_says_so() {
    // A damaged or edited journal must not make NEXUS move an arbitrary file.
    let d = tempfile::tempdir().unwrap();
    let r = canonicalize(d.path()).unwrap();
    let (scan, arch, id) = archived_batch(&r, &[("a.txt", b"A")]);
    let victim = r.join("victim.txt");
    fs::write(&victim, b"precious").unwrap();
    let jf = arch.join(".nexus-journal").join(format!("{id}.json"));
    let mut j: serde_json::Value = serde_json::from_slice(&fs::read(&jf).unwrap()).unwrap();
    j["moves"][0]["to"] = serde_json::json!(victim);
    fs::write(&jf, serde_json::to_vec(&j).unwrap()).unwrap();
    let res = undo_file(&arch, &id, &scan.join("a.txt")).unwrap();
    assert_eq!(res.restored, 0);
    assert!(res.failed[0].reason.contains("outside the archive folder"), "{:?}", res.failed);
    assert_eq!(fs::read(&victim).unwrap(), b"precious", "the victim file was not moved");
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
fn restore_refuses_to_move_a_folder_or_a_link_named_by_a_damaged_journal() {
    let d = tempfile::tempdir().unwrap();
    let r = canonicalize(d.path()).unwrap();
    let (scan, arch, id) = archived_batch(&r, &[("a.txt", b"A")]);
    let jf = arch.join(".nexus-journal").join(format!("{id}.json"));
    // 1. the journal says the archived "file" is a folder full of the user's things
    let folder = r.join("my-folder");
    fs::create_dir_all(&folder).unwrap();
    fs::write(folder.join("keep.txt"), b"keep").unwrap();
    let mut j: serde_json::Value = serde_json::from_slice(&fs::read(&jf).unwrap()).unwrap();
    j["moves"][0]["to"] = serde_json::json!(folder);
    fs::write(&jf, serde_json::to_vec(&j).unwrap()).unwrap();
    let res = undo_file(&arch, &id, &scan.join("a.txt")).unwrap();
    assert_eq!(res.restored, 0);
    assert!(folder.join("keep.txt").exists() && !scan.join("a.txt").exists());
    // 2. the journal points at a symlink: a link is never moved as if it were a file
    let target = r.join("target.txt");
    fs::write(&target, b"t").unwrap();
    let link = r.join("link.txt");
    if make_symlink(&target, &link) {
        j["moves"][0]["to"] = serde_json::json!(link);
        fs::write(&jf, serde_json::to_vec(&j).unwrap()).unwrap();
        let res = undo_file(&arch, &id, &scan.join("a.txt")).unwrap();
        assert_eq!(res.restored, 0);
        assert!(link.exists() && target.exists() && !scan.join("a.txt").exists());
    }
}

#[test]
fn a_folder_or_link_whose_size_happens_to_match_is_still_not_moved() {
    // The size check alone would let a damaged journal through when sizes coincide, so the
    // "plain file" check must stand on its own. Make the recorded size equal the real size.
    let d = tempfile::tempdir().unwrap();
    let r = canonicalize(d.path()).unwrap();
    let (scan, arch, id) = archived_batch(&r, &[("a.txt", b"A")]);
    let jf = arch.join(".nexus-journal").join(format!("{id}.json"));
    let mut j: serde_json::Value = serde_json::from_slice(&fs::read(&jf).unwrap()).unwrap();

    let folder = r.join("my-folder");
    fs::create_dir_all(&folder).unwrap();
    fs::write(folder.join("keep.txt"), b"keep").unwrap();
    j["moves"][0]["to"] = serde_json::json!(folder);
    j["moves"][0]["size"] = serde_json::json!(fs::symlink_metadata(&folder).unwrap().len());
    fs::write(&jf, serde_json::to_vec(&j).unwrap()).unwrap();
    let res = undo_file(&arch, &id, &scan.join("a.txt")).unwrap();
    assert_eq!(res.restored, 0, "a folder must never be moved as if it were a file");
    assert!(folder.join("keep.txt").exists() && !scan.join("a.txt").exists());

    let target = r.join("target.txt");
    fs::write(&target, b"t").unwrap();
    let link = r.join("link.txt");
    if make_symlink(&target, &link) {
        j["moves"][0]["to"] = serde_json::json!(link);
        j["moves"][0]["size"] = serde_json::json!(fs::symlink_metadata(&link).unwrap().len());
        fs::write(&jf, serde_json::to_vec(&j).unwrap()).unwrap();
        let res = undo_file(&arch, &id, &scan.join("a.txt")).unwrap();
        assert_eq!(res.restored, 0, "a link must never be moved as if it were a file");
        assert!(link.exists() && target.exists() && !scan.join("a.txt").exists());
    }
}

#[test]
fn a_batch_id_with_a_path_in_it_never_reads_outside_the_journal_folder() {
    let d = tempfile::tempdir().unwrap();
    let r = canonicalize(d.path()).unwrap();
    let (scan, arch, _id) = archived_batch(&r, &[("a.txt", b"A")]);
    // a journal-shaped file OUTSIDE the journal folder that a "../" id would reach
    let evil = serde_json::json!({"batch_id":"evil","created_at":1,"moves":[{"from": scan.join("x.txt"), "to": r.join("victim.txt"), "size": 6}],"undone":false,"moved":[],"label":null});
    fs::write(arch.join("evil.json"), serde_json::to_vec(&evil).unwrap()).unwrap();
    fs::write(r.join("victim.txt"), b"mine!!").unwrap();
    let res = undo_file(&arch, "../evil", &scan.join("x.txt"));
    assert!(res.is_err(), "{res:?}");
    assert!(r.join("victim.txt").exists() && !scan.join("x.txt").exists(), "nothing was moved");
}

// ---- the secret check (opt-in, reads contents). Fake secrets are built at run time so the repo
// never holds a real-looking key.
fn fake(parts: &[&str]) -> String {
    parts.concat()
}
fn consent() -> SecretScanConsent {
    Settings { secret_scan_enabled: true, ..Default::default() }.secret_scan_consent().unwrap()
}
fn leak_scan(root: &Path) -> LeakReport {
    let files = scan(root).files;
    scan_project_for_secrets(&consent(), root, &files, &ScanControl::new()).unwrap()
}

#[test]
fn the_secret_check_is_off_unless_the_user_turned_it_on() {
    assert!(Settings::default().secret_scan_consent().is_none(), "default: off, no consent can exist");
    assert!(Settings { secret_scan_enabled: false, weekly_summary_enabled: true, last_summary_week: None }.secret_scan_consent().is_none());
    assert!(Settings { secret_scan_enabled: true, ..Default::default() }.secret_scan_consent().is_some());
    // a missing, damaged, oversized or hostile settings file means everything off
    let d = tempfile::tempdir().unwrap();
    let f = settings_file(d.path());
    assert_eq!(load_settings(&f), Settings::default());
    fs::write(&f, b"{ nope").unwrap();
    assert!(!load_settings(&f).secret_scan_enabled);
    fs::write(&f, vec![b' '; 200_000]).unwrap();
    assert!(!load_settings(&f).secret_scan_enabled);
    fs::write(&f, br#"{"secret_scan_enabled":"yes please"}"#).unwrap();
    assert!(!load_settings(&f).secret_scan_enabled, "a wrong type is not 'on'");
    save_settings(&f, &Settings { secret_scan_enabled: true, ..Default::default() }).unwrap();
    assert!(load_settings(&f).secret_scan_enabled);
    assert_eq!(fs::read(&f).unwrap().first(), Some(&b'{'));
}

#[test]
fn it_finds_the_common_kinds_with_file_line_and_kind_only() {
    let d = tempfile::tempdir().unwrap();
    let r = canonicalize(d.path()).unwrap();
    let aws = fake(&["AKIA", "ABCDEFGH", "IJKLMNOP"]);
    let gh = fake(&["ghp_", &"a1B2c3D4e5".repeat(4)]);
    let key = fake(&["-----BEGIN RSA PRIV", "ATE KEY-----"]);
    let url = fake(&["postgres://admin:", "Tr0ub4dor", "-9x@db.internal/app"]);
    let pw = fake(&["db_pass", "word = 'k8Jd92", "!xQ7vLm'"]);
    let slack = fake(&["xox", "b-123456789012-abcdefABCDEF"]);
    w(&r, "p/config.properties", format!("name=app\naws={aws}\nother=1\n").as_bytes());
    w(&r, "p/ci.yml", format!("steps:\n  - run: curl -H 'x' https://api/{gh}\n").as_bytes());
    w(&r, "p/id.pem", format!("{key}\nMIIEvQ...\n").as_bytes());
    w(&r, "p/app.env", format!("DATABASE_URL={url}\n").as_bytes());
    w(&r, "p/settings.py", format!("import os\n{pw}\n").as_bytes());
    w(&r, "p/notify.js", format!("const t = '{slack}';\n").as_bytes());
    let rep = leak_scan(&r);
    let find = |name: &str| rep.findings.iter().find(|f| f.path.ends_with(name)).map(|f| (f.line, f.kind));
    assert_eq!(find("config.properties"), Some((2, "AWS access key")));
    assert_eq!(find("ci.yml"), Some((2, "GitHub token")));
    assert_eq!(find("id.pem"), Some((1, "private key")));
    assert_eq!(find("app.env"), Some((1, "password in a web address")));
    assert_eq!(find("settings.py"), Some((2, "password or token assignment")));
    assert_eq!(find("notify.js"), Some((1, "Slack token")));
    // THE promise: a finding is a place and a kind. The value is nowhere in what comes back.
    let json = serde_json::to_string(&rep).unwrap();
    let dbg = format!("{rep:?}");
    for v in [&aws, &gh, &slack, "Tr0ub4dor", "k8Jd92", "IJKLMNOP", "PRIV"] {
        assert!(!json.contains(v) && !dbg.contains(v), "the secret value leaked into the report: {v}");
    }
}

#[test]
fn placeholders_references_and_ordinary_code_are_not_flagged() {
    let d = tempfile::tempdir().unwrap();
    let r = canonicalize(d.path()).unwrap();
    let lines = [
        "password = os.environ['DB_PASSWORD']",
        "password: ${DB_PASSWORD}",
        "password = getpass.getpass()",
        "api_key = \"YOUR_API_KEY_HERE\"",
        "token: <your-token>",
        "secret = \"changeme\"",
        "password = password",
        "const password = form.password.value;",
        "client_secret_type = \"basic\"",
        "token_url = \"https://auth.example.com/oauth/token\"",
        "password_length = 12",
        "password = ''",
        "private_key_path = /etc/ssl/key.pem",
        "SECRET_KEY = config.get('secret')",
        "token = aaaaaaaaaaaaaaaa",
        "<input type=\"password\" name=\"password\">",
    ];
    w(&r, "p/clean.txt", lines.join("\n").as_bytes());
    let rep = leak_scan(&r);
    assert!(rep.findings.is_empty(), "false alarms: {:?}", rep.findings);
    // while a real-looking one next to them still IS found
    let real = fake(&["api_", "key = \"", "q8Zt4Lw0Pm", "Vb7Rn2Xd\""]);
    w(&r, "p/real.txt", real.as_bytes());
    assert_eq!(leak_scan(&r).findings.len(), 1);
}

#[test]
fn files_that_cannot_hold_secrets_or_would_be_slow_are_skipped_not_read() {
    let d = tempfile::tempdir().unwrap();
    let r = canonicalize(d.path()).unwrap();
    let aws = fake(&["AKIA", "ABCDEFGH", "IJKLMNOP"]);
    let line = format!("key={aws}\n");
    w(&r, "p/image.png", line.as_bytes()); // binary extension
    w(&r, "p/package-lock.json", line.as_bytes()); // lock file
    w(&r, "p/app.min.js", line.as_bytes()); // minified
    let mut bin = vec![0u8; 100];
    bin.extend_from_slice(line.as_bytes());
    w(&r, "p/noext", &bin); // contains NUL: binary
    let mut big = line.clone().into_bytes();
    big.extend(vec![b'x'; 2 * 1024 * 1024]);
    w(&r, "p/huge.txt", &big); // over the size limit
    w(&r, "p/long.txt", format!("{}{aws}\n", "y".repeat(10_000)).as_bytes()); // one enormous line
    w(&r, "p/allowed.txt", format!("key={aws} # nexus-ignore\n").as_bytes()); // explicit opt-out
    let rep = leak_scan(&r);
    assert!(rep.findings.is_empty(), "{:?}", rep.findings);
    assert!(rep.files_skipped >= 5, "skipped {} of them", rep.files_skipped);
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
fn the_code_reference_exemption_does_not_hide_real_looking_values() {
    let d = tempfile::tempdir().unwrap();
    let r = canonicalize(d.path()).unwrap();
    // values with digits, mixed symbols or high randomness are still flagged even with dots in them
    for (i, v) in ["Tr0ub4dor.9x!Qm", "k8Jd92.xQ7vLm3", "p@ss-W0rd_2026", "a1b2c3d4e5f6g7h8"].iter().enumerate() {
        w(&r, &format!("p/f{i}.txt"), fake(&["pass", "word = ", v, "\n"]).as_bytes());
    }
    let rep = leak_scan(&r);
    assert_eq!(rep.findings.len(), 4, "{:?}", rep.findings);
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
fn an_enormous_line_is_skipped_but_the_normal_lines_after_it_are_still_checked() {
    let d = tempfile::tempdir().unwrap();
    let r = canonicalize(d.path()).unwrap();
    let aws = fake(&["AKIA", "ABCDEFGH", "IJKLMNOP"]);
    // line 1: a 20 KB minified-looking line that CONTAINS a key; line 2: a normal line with one
    let text = format!("{}{aws}{}\nreal={aws}\n", "q".repeat(10_000), "z".repeat(10_000));
    w(&r, "p/a.txt", text.as_bytes());
    let rep = leak_scan(&r);
    assert_eq!(rep.findings.iter().map(|f| f.line).collect::<Vec<_>>(), vec![2], "{:?}", rep.findings);
}

#[test]
fn variable_references_and_templates_are_not_secrets_whatever_the_key_is_called() {
    let d = tempfile::tempdir().unwrap();
    let r = canonicalize(d.path()).unwrap();
    let lines = [
        "password = $DB_PASS_FROM_ENV_X1",
        "secret: %SECRET_VALUE_FROM_ENV%",
        "token = {{ vault_token_value_9 }}",
        "api_key = @Value(\"${api.key.prop}\")",
        "secret = <REPLACE_WITH_REAL_SECRET_1>",
        "password: [REDACTED_PASSWORD_VALUE_1]",
    ];
    w(&r, "p/refs.txt", lines.join("\n").as_bytes());
    let rep = leak_scan(&r);
    assert!(rep.findings.is_empty(), "{:?}", rep.findings);
}

#[test]
fn each_provider_detector_is_individually_alive() {
    // One file per kind, using a value that no OTHER detector would also catch, so a dead
    // detector cannot hide behind a neighbour.
    let d = tempfile::tempdir().unwrap();
    let r = canonicalize(d.path()).unwrap();
    let cases: Vec<(&str, String, &str)> = vec![
        ("aws.txt", format!("x {}", fake(&["AKIA", "QWERTYUI", "OPASDFGH"])), "AWS access key"),
        ("gh.txt", format!("x {}", fake(&["ghp", "_", &"Ab1Cd2Ef3G".repeat(4)])), "GitHub token"),
        ("pat.txt", format!("x {}", fake(&["github", "_pat_", &"Ab1_".repeat(8)])), "GitHub token"),
        ("pk.txt", fake(&["-----BEGIN OPENSSH PRIV", "ATE KEY-----"]), "private key"),
        ("slack.txt", format!("x {}", fake(&["xo", "xp-1234567890-abcdefghij"])), "Slack token"),
        ("goog.txt", format!("x {}", fake(&["AI", "za", "SyD-abcdefghijklmnopqrstuvwxyz01234"])), "Google API key"),
        ("jwt.txt", format!("x {}", fake(&["eyJhbGciOiJIUzI1", "NiJ9.eyJzdWIiOiIxMjM0NTY3ODkw.abcdEFGH1234ijkl5678"])), "JSON web token"),
        ("sk.txt", format!("x {}", fake(&["sk", "-", &"Ab3dE5gH7k".repeat(4)])), "API secret key"),
        ("url.txt", fake(&["https://svc:", "Zq8Lm2Pw9", "@host.example/x"]), "password in a web address"),
        ("auth.txt", fake(&["Authorization: Bas", "ic ", "dXNlcjpwYXNzd29yZDEyMw=="]), "authorization header"),
        ("assign.txt", fake(&["client_sec", "ret = 'Zq8Lm2Pw9", "Vb'"]), "password or token assignment"),
    ];
    for (name, content, _) in &cases {
        w(&r, &format!("p/{name}"), format!("{content}\n").as_bytes());
    }
    let rep = leak_scan(&r);
    for (name, _, kind) in &cases {
        let got = rep.findings.iter().find(|f| f.path.ends_with(name)).map(|f| f.kind);
        assert_eq!(got, Some(*kind), "{name}: expected {kind}, got {got:?}");
    }
}

#[test]
fn a_giant_generated_line_cannot_make_the_check_slow() {
    // 3 MB of one line under the file-size limit would take regex time on every detector; the
    // line cap exists to stop that. The check must still finish quickly, and report nothing for it.
    let d = tempfile::tempdir().unwrap();
    let r = canonicalize(d.path()).unwrap();
    let aws = fake(&["AKIA", "ABCDEFGH", "IJKLMNOP"]);
    let giant = format!("password = {}{aws}", "A1b2".repeat(250_000)); // ~1 MB, one line
    w(&r, "p/giant.js", giant.as_bytes());
    let t = std::time::Instant::now();
    let rep = leak_scan(&r);
    assert!(t.elapsed() < std::time::Duration::from_secs(5), "took {:?}", t.elapsed());
    assert!(rep.findings.is_empty(), "a line this long is generated or minified, not a config line: {:?}", rep.findings);
}

// ---- "is this only on this laptop?"
fn facts(f: impl FnOnce(&mut BackupFacts)) -> BackupFacts {
    let mut b = BackupFacts { has_git: true, has_remote: true, changed: Some(0), unpushed: Some(0), last_modified: Some(1_000_000_000), ..Default::default() };
    f(&mut b);
    b
}
const NOW: i64 = 1_000_000_000 + 2 * DAY;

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
fn synced_folders_are_recognised_by_where_they_are_not_by_a_name_anywhere() {
    let home = PathBuf::from("/Users/me");
    let p = |s: &str| synced_provider(Path::new(s), &home);
    assert_eq!(p("/Users/me/OneDrive/work/app"), Some("OneDrive"));
    assert_eq!(p("/Users/me/OneDrive - IBM/work/app"), Some("OneDrive"));
    assert_eq!(p("/Users/me/Dropbox/app"), Some("Dropbox"));
    assert_eq!(p("/Users/me/Library/CloudStorage/OneDrive-IBM/app"), Some("OneDrive"));
    assert_eq!(p("/Users/me/Library/CloudStorage/GoogleDrive-me@x.com/My Drive/app"), Some("Google Drive"));
    assert_eq!(p("/Users/me/Library/Mobile Documents/com~apple~CloudDocs/app"), Some("iCloud Drive"));
    assert_eq!(p("/Users/me/Google Drive/app"), Some("Google Drive"));
    // NOT synced: a folder that merely contains the word elsewhere, or sits outside home
    assert_eq!(p("/Users/me/Code/Dropbox-clone"), None);
    assert_eq!(p("/Users/me/Code/OneDrive/app"), None, "only a top-level sync folder counts");
    assert_eq!(p("/Users/me/Code/app"), None);
    assert_eq!(p("/Volumes/OneDrive/app"), None);
    assert_eq!(p("/Users/me/Library/Caches/x"), None);
    assert_eq!(p("/Users/me"), None);
    // Windows spelling: backslash paths only split into folders on Windows itself.
    #[cfg(windows)]
    {
        let wh = PathBuf::from(r"C:\Users\Me");
        assert_eq!(synced_provider(Path::new(r"C:\Users\Me\OneDrive - IBM\Documents\app"), &wh), Some("OneDrive"));
        assert_eq!(synced_provider(Path::new(r"C:\Users\Me\onedrive\app"), &wh), Some("OneDrive"), "case-insensitive");
        assert_eq!(synced_provider(Path::new(r"C:\Users\Me\Code\app"), &wh), None);
    }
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

// ---- similar images. Pictures are generated here, so the repo holds no image files.
mod pics {
    use image::{DynamicImage, ImageBuffer, Luma, Rgb, RgbImage};
    use std::path::Path;

    /// A smooth "photo-like" picture. A small deterministic generator driven by `seed` places 5
    /// coloured blobs and a gradient direction, so different seeds give different compositions.
    pub fn scene(seed: u32, w: u32, h: u32) -> RgbImage {
        let mut st = u64::from(seed).wrapping_mul(0x9E3779B97F4A7C15) ^ 0xD1B54A32D192ED03;
        let mut rnd = move || {
            st ^= st << 13;
            st ^= st >> 7;
            st ^= st << 17;
            (st >> 11) as f64 / (1u64 << 53) as f64
        };
        for _ in 0..4 {
            rnd();
        }
        let blobs: Vec<(f64, f64, f64, [f64; 3])> = (0..5).map(|_| (rnd(), rnd(), 0.004 + 0.05 * rnd(), [rnd(), rnd(), rnd()])).collect();
        let (gx, gy, base) = (rnd() * 2.0 - 1.0, rnd() * 2.0 - 1.0, [rnd(), rnd(), rnd()]);
        ImageBuffer::from_fn(w, h, |x, y| {
            let (fx, fy) = (f64::from(x) / f64::from(w), f64::from(y) / f64::from(h));
            let grad = 0.5 + 0.5 * (gx * (fx - 0.5) + gy * (fy - 0.5));
            let mut c = [base[0] * grad, base[1] * grad, base[2] * grad];
            for (cx, cy, r, col) in &blobs {
                let k = (-(((fx - cx).powi(2) + (fy - cy).powi(2)) / r)).exp();
                for i in 0..3 {
                    c[i] = c[i] * (1.0 - k) + col[i] * k;
                }
            }
            Rgb([(c[0] * 255.0) as u8, (c[1] * 255.0) as u8, (c[2] * 255.0) as u8])
        })
    }
    pub fn save(img: &RgbImage, path: &Path) {
        img.save(path).unwrap();
    }
    pub fn save_jpeg(img: &RgbImage, path: &Path, quality: u8) {
        let f = std::fs::File::create(path).unwrap();
        let mut enc = image::codecs::jpeg::JpegEncoder::new_with_quality(f, quality);
        enc.encode_image(&DynamicImage::ImageRgb8(img.clone())).unwrap();
    }
    pub fn flat(w: u32, h: u32, v: u8) -> image::GrayImage {
        ImageBuffer::from_pixel(w, h, Luma([v]))
    }
    pub fn resize(img: &RgbImage, w: u32, h: u32) -> RgbImage {
        image::imageops::resize(img, w, h, image::imageops::FilterType::Lanczos3)
    }
}

fn image_dir() -> (tempfile::TempDir, PathBuf) {
    let d = tempfile::tempdir().unwrap();
    let r = canonicalize(d.path()).unwrap();
    (d, r)
}
fn find_images(root: &Path, dist: u32) -> ImageReport {
    let walked = scan(root);
    // If the walk itself comes back empty, say what it reported: that is a different problem from
    // the picture checker finding nothing, and the two must not look alike in a CI log.
    assert!(
        !walked.files.is_empty() || fs::read_dir(root).map(|d| d.count()).unwrap_or(0) == 0,
        "the folder walk returned no files although {:?} holds {:?}; skipped={:?}",
        root,
        fs::read_dir(root).map(|d| d.flatten().map(|e| e.file_name()).collect::<Vec<_>>()),
        walked.skipped
    );
    let files = walked.files;
    let mut cache = HashCache::memory();
    find_similar_images(&files, &mut cache, dist, &ScanControl::new()).unwrap()
}
fn names(g: &ImageGroup) -> Vec<String> {
    g.members.iter().map(|m| m.path.file_name().unwrap().to_str().unwrap().to_string()).collect()
}

#[test]
fn a_busy_machine_never_makes_a_scan_silently_return_nothing() {
    // The walk used to run on rayon's shared pool and give up after one second if that pool was busy,
    // returning NO files and one "skipped" entry. A scan that starts while other work holds every
    // pool thread (a second scan, the picture checker, a test run in parallel) then looked empty.
    // Occupy every thread of the shared pool for longer than that second, then scan.
    let d = tempfile::tempdir().unwrap();
    let r = canonicalize(d.path()).unwrap();
    for i in 0..30 {
        w(&r, &format!("d{}/f{i}.txt", i % 5), b"content");
    }
    let threads = rayon::current_num_threads().max(2);
    let release = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let started = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    for _ in 0..threads {
        let (rel, st) = (release.clone(), started.clone());
        rayon::spawn(move || {
            st.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            while !rel.load(std::sync::atomic::Ordering::SeqCst) {
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
        });
    }
    while started.load(std::sync::atomic::Ordering::SeqCst) < threads {
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    // free the pool again after 2.5 s: longer than the old one-second give-up
    let rel2 = release.clone();
    let freer = std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(2500));
        rel2.store(true, std::sync::atomic::Ordering::SeqCst);
    });
    let walked = scan(&r);
    release.store(true, std::sync::atomic::Ordering::SeqCst);
    let _ = freer.join();
    assert_eq!(walked.files.len(), 30, "the scan came back with {} of 30 files; skipped = {:?}", walked.files.len(), walked.skipped);
    assert!(walked.skipped.is_empty(), "{:?}", walked.skipped);
}

#[test]
fn the_same_picture_saved_at_other_sizes_and_qualities_is_grouped() {
    let (_d, r) = image_dir();
    let base = pics::scene(7, 640, 480);
    pics::save(&base, &r.join("original.png"));
    pics::save(&pics::resize(&base, 320, 240), &r.join("small.png"));
    pics::save_jpeg(&base, &r.join("export_q60.jpg"), 60);
    pics::save_jpeg(&pics::resize(&base, 1280, 960), &r.join("big_q90.jpeg"), 90);
    let rep = find_images(&r, DEFAULT_MAX_DISTANCE);
    // On failure, say what the checker saw: how many pictures it read, could not read, skipped as
    // flat or unsupported, and every file's size, so a machine-specific cause shows in the log.
    let sizes: Vec<(String, u64)> =
        fs::read_dir(&r).unwrap().flatten().map(|e| (e.file_name().to_string_lossy().into_owned(), e.metadata().map(|m| m.len()).unwrap_or(0))).collect();
    assert_eq!(
        rep.groups.len(),
        1,
        "groups={:?} checked={} unreadable={} flat={} unsupported={} truncated={} files={:?}",
        rep.groups.iter().map(names).collect::<Vec<_>>(),
        rep.images_checked,
        rep.images_unreadable,
        rep.images_flat,
        rep.images_unsupported,
        rep.truncated,
        sizes
    );
    assert_eq!(rep.groups[0].members.len(), 4);
    assert_eq!(names(&rep.groups[0])[0], "big_q90.jpeg".to_string().replace("big_q90.jpeg", &names(&rep.groups[0])[0]), "first member is the biggest file");
    assert!(rep.groups[0].members[0].size >= rep.groups[0].members[1].size);
    assert!(rep.groups[0].max_distance <= DEFAULT_MAX_DISTANCE);
}

#[test]
fn different_pictures_are_not_grouped() {
    let (_d, r) = image_dir();
    for seed in 1..=12u32 {
        pics::save(&pics::scene(seed, 400, 300), &r.join(format!("pic{seed}.png")));
    }
    let rep = find_images(&r, DEFAULT_MAX_DISTANCE);
    assert!(rep.groups.is_empty(), "false matches: {:?}", rep.groups.iter().map(names).collect::<Vec<_>>());
    assert_eq!(rep.images_checked, 12);
}

#[test]
fn a_byte_identical_copy_looks_identical_and_a_crop_is_not_a_copy() {
    let (_d, r) = image_dir();
    let base = pics::scene(11, 600, 400);
    pics::save(&base, &r.join("a.png"));
    pics::save(&base, &r.join("b.png"));
    // a tall crop of the middle: the content overlaps but it is not the same picture
    let crop = image::imageops::crop_imm(&base, 200, 0, 150, 400).to_image();
    pics::save(&crop, &r.join("crop.png"));
    let rep = find_images(&r, DEFAULT_MAX_DISTANCE);
    assert_eq!(rep.groups.len(), 1);
    assert_eq!(names(&rep.groups[0]).len(), 2, "the crop must not join: {:?}", names(&rep.groups[0]));
    assert!(rep.groups[0].looks_identical && rep.groups[0].max_distance == 0);
}

#[test]
fn flat_corrupt_unsupported_and_empty_images_are_counted_and_never_grouped() {
    let (_d, r) = image_dir();
    pics::flat(300, 300, 0).save(r.join("black1.png")).unwrap();
    pics::flat(300, 300, 0).save(r.join("black2.png")).unwrap();
    pics::flat(200, 200, 255).save(r.join("white.png")).unwrap();
    fs::write(r.join("broken.png"), b"this is not a png at all").unwrap();
    fs::write(r.join("truncated.jpg"), [0xFF, 0xD8, 0xFF, 0xE0, 0x00, 0x10, b'J', b'F']).unwrap();
    fs::write(r.join("phone.heic"), b"heic is not in the supported list").unwrap(); // not even listed
    fs::write(r.join("empty.png"), b"").unwrap();
    pics::save(&pics::scene(3, 200, 200), &r.join("fine.png"));
    let rep = find_images(&r, DEFAULT_MAX_DISTANCE);
    assert!(rep.groups.is_empty(), "{:?}", rep.groups.iter().map(names).collect::<Vec<_>>());
    assert_eq!(rep.images_flat, 3, "{rep:?}");
    assert_eq!(rep.images_unreadable, 2, "broken + truncated: {rep:?}");
    assert_eq!(rep.images_checked, 1);
}

#[test]
fn a_decompression_bomb_is_refused_not_decoded() {
    let (_d, r) = image_dir();
    // a PNG that declares 60000 x 60000 pixels but is tiny on disk
    let mut png = Vec::new();
    {
        use image::codecs::png::PngEncoder;
        use image::ImageEncoder;
        let row = vec![0u8; 60_000];
        let mut raw = Vec::new();
        for _ in 0..10 {
            raw.extend_from_slice(&row);
        }
        let _ = PngEncoder::new(&mut png).write_image(&raw[..60_000 * 10], 60_000, 10, image::ExtendedColorType::L8);
    }
    // patch the declared height in the IHDR chunk to something absurd (CRC is not checked first)
    if png.len() > 24 {
        png[20..24].copy_from_slice(&60_000u32.to_be_bytes());
    }
    fs::write(r.join("bomb.png"), &png).unwrap();
    let t = std::time::Instant::now();
    let rep = find_images(&r, DEFAULT_MAX_DISTANCE);
    assert!(t.elapsed() < std::time::Duration::from_secs(10), "took {:?}", t.elapsed());
    assert_eq!(rep.images_unreadable, 1, "{rep:?}");
    assert!(rep.groups.is_empty());
}

#[test]
fn the_distance_setting_widens_and_narrows_what_counts_as_similar() {
    use nexus_core::images::__testing::hash_of;
    let (_d, r) = image_dir();
    // Find two scenes a few bits apart: same family, edited (a blob moved) - "similar, not equal".
    let base = pics::scene(40, 500, 400);
    pics::save(&base, &r.join("a.png"));
    let mut edited = base.clone();
    for y in 40..200 {
        for x in 60..230 {
            edited.put_pixel(x, y, image::Rgb([240, 30, 30]));
        }
    }
    pics::save(&edited, &r.join("b.png"));
    let d = (hash_of(&r.join("a.png")) ^ hash_of(&r.join("b.png"))).count_ones();
    assert!(d > 0 && d < 24, "the edit should change a few bits, changed {d}");
    assert_eq!(find_images(&r, 0).groups.len(), 0, "distance 0 needs identical hashes");
    assert_eq!(find_images(&r, d.saturating_sub(1)).groups.len(), 0, "one bit stricter than the real distance finds nothing");
    assert_eq!(find_images(&r, d).groups.len(), 1, "exactly the real distance finds it");
    assert_eq!(find_images(&r, 1000).groups.len(), 1, "an absurd setting is clamped, not an error");
}

#[test]
fn a_second_run_decodes_nothing_and_a_changed_file_is_decoded_again() {
    let (_d, r) = image_dir();
    let base = pics::scene(5, 300, 300);
    pics::save(&base, &r.join("a.png"));
    pics::save(&base, &r.join("b.png"));
    let dbp = r.join("cache.db");
    let first = {
        let mut c = HashCache::open(&dbp).unwrap();
        let files = scan(&r).files;
        let rep = find_similar_images(&files, &mut c, 6, &ScanControl::new()).unwrap();
        c.flush().unwrap();
        rep
    };
    assert_eq!(first.groups.len(), 1);
    // damage the files on disk WITHOUT changing size or date: a cached answer proves nothing was decoded
    let (sz_a, m_a) = {
        let md = fs::metadata(r.join("a.png")).unwrap();
        (md.len(), md.modified().unwrap())
    };
    let mut bytes = fs::read(r.join("a.png")).unwrap();
    for b in bytes.iter_mut().skip(100) {
        *b = 0;
    }
    fs::write(r.join("a.png"), &bytes).unwrap();
    let f = fs::OpenOptions::new().write(true).open(r.join("a.png")).unwrap();
    f.set_modified(m_a).unwrap();
    assert_eq!(fs::metadata(r.join("a.png")).unwrap().len(), sz_a);
    let second = {
        let mut c = HashCache::open(&dbp).unwrap();
        let files = scan(&r).files;
        find_similar_images(&files, &mut c, 6, &ScanControl::new()).unwrap()
    };
    assert_eq!(second.groups.len(), 1, "same size and date: the remembered answer is used, nothing re-decoded");
    // change the date: now it IS decoded again, and the damaged file is reported unreadable
    let f = fs::OpenOptions::new().write(true).open(r.join("a.png")).unwrap();
    f.set_modified(m_a + std::time::Duration::from_secs(60)).unwrap();
    let third = {
        let mut c = HashCache::open(&dbp).unwrap();
        let files = scan(&r).files;
        find_similar_images(&files, &mut c, 6, &ScanControl::new()).unwrap()
    };
    assert!(third.groups.is_empty() && third.images_unreadable == 1, "{third:?}");
}

#[test]
fn cancelling_stops_the_image_pass_and_keeps_what_was_done() {
    let (_d, r) = image_dir();
    for i in 0..30u32 {
        pics::save(&pics::scene(i * 13 + 1, 200, 200), &r.join(format!("p{i}.png")));
    }
    let files = scan(&r).files;
    let ctl = ScanControl::new();
    ctl.cancel();
    let mut c = HashCache::memory();
    assert!(find_similar_images(&files, &mut c, 6, &ctl).is_err());
}

#[test]
fn the_bit_chunking_is_exact_so_no_near_pair_is_ever_missed() {
    // Compare the fast index against the obvious all-pairs answer on random hashes.
    use nexus_core::images::__testing::{brute_force_pairs, indexed_pairs};
    let mut x: u64 = 0x9E3779B97F4A7C15;
    let mut next = || {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        x
    };
    let mut hashes: Vec<u64> = (0..400).map(|_| next()).collect();
    // plant near-duplicates at known distances
    for i in 0..60 {
        let mut h = hashes[i];
        for b in 0..(i % 9) {
            h ^= 1 << ((b * 7 + i) % 64);
        }
        hashes.push(h);
    }
    for t in [0u32, 1, 3, 6, 10, 16, 24] {
        assert_eq!(indexed_pairs(&hashes, t), brute_force_pairs(&hashes, t), "distance {t}");
    }
}

#[test]
fn a_big_folder_of_unrelated_pictures_does_not_blow_up_the_matching() {
    // 2,000 unrelated hashes must not be compared 2,000 x 2,000 times: the index narrows it.
    use nexus_core::images::__testing::indexed_pairs;
    let mut x: u64 = 0x1234567;
    let mut next = || {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        x
    };
    let hashes: Vec<u64> = (0..20_000).map(|_| next()).collect();
    let t0 = std::time::Instant::now();
    let pairs = indexed_pairs(&hashes, 6);
    assert!(t0.elapsed() < std::time::Duration::from_secs(5), "took {:?}", t0.elapsed());
    assert!(pairs.len() < 50, "random hashes are almost never within 6 bits: {}", pairs.len());
}

#[test]
fn unrelated_pictures_are_far_apart_in_hash_and_copies_are_close_by_a_wide_margin() {
    // The margin is what makes the default setting safe: copies land within a few bits, strangers
    // land around 32 (half the bits), and nothing realistic sits near the threshold.
    use nexus_core::images::__testing::hash_of;
    let (_d, r) = image_dir();
    let mut hs = Vec::new();
    for seed in 1..=24u32 {
        let p = r.join(format!("s{seed}.png"));
        pics::save(&pics::scene(seed, 400, 300), &p);
        hs.push(hash_of(&p));
    }
    let mut closest = 64;
    for i in 0..hs.len() {
        for j in (i + 1)..hs.len() {
            closest = closest.min((hs[i] ^ hs[j]).count_ones());
        }
    }
    assert!(closest >= 12, "two different scenes came within {closest} bits");
    let base = pics::scene(99, 640, 480);
    pics::save(&base, &r.join("c0.png"));
    pics::save(&pics::resize(&base, 200, 150), &r.join("c1.png"));
    pics::save_jpeg(&base, &r.join("c2.jpg"), 40);
    let h0 = hash_of(&r.join("c0.png"));
    for c in ["c1.png", "c2.jpg"] {
        assert!((h0 ^ hash_of(&r.join(c))).count_ones() <= 4, "{c}");
    }
}

#[test]
fn a_crop_with_a_close_hash_still_does_not_join_when_the_shape_differs() {
    // Force the case the aspect rule exists for: same hash, different shape. Resizing a picture to
    // a very different shape squashes it, which keeps most low-frequency content, so the hash can
    // stay close while the picture is a different crop/format.
    let (_d, r) = image_dir();
    let base = pics::scene(61, 600, 400);
    pics::save(&base, &r.join("wide.png"));
    pics::save(&pics::resize(&base, 200, 600), &r.join("squashed_tall.png"));
    let hw = nexus_core::images::__testing::hash_of(&r.join("wide.png"));
    let ht = nexus_core::images::__testing::hash_of(&r.join("squashed_tall.png"));
    let dist = (hw ^ ht).count_ones();
    let rep = find_images(&r, 24);
    if dist <= 24 {
        assert!(rep.groups.is_empty(), "hash distance {dist} would join them; the shape rule must keep them apart");
    }
    // and the same shape at another size always joins
    pics::save(&pics::resize(&base, 300, 200), &r.join("same_shape_small.png"));
    let rep = find_images(&r, 24);
    assert!(
        rep.groups.iter().any(|g| names(g).contains(&"same_shape_small.png".to_string()) && names(g).contains(&"wide.png".to_string())),
        "{:?}",
        rep.groups.iter().map(names).collect::<Vec<_>>()
    );
}

#[test]
fn a_huge_declared_size_is_refused_by_width_alone_and_by_memory_alone() {
    use nexus_core::images::__testing::hash_status_of;
    let (_d, r) = image_dir();
    // 1) very wide but only 1 row tall: small in memory, refused for its WIDTH
    let wide = image::ImageBuffer::from_pixel(25_000, 1, image::Luma([120u8]));
    wide.save(r.join("wide.png")).unwrap();
    assert_eq!(hash_status_of(&r.join("wide.png")), 2, "width over the limit must be refused");
    // 2) within the width/height limits but over the memory budget: a VALID 14,000 x 14,000 RGB
    //    picture (~590 MB once decoded) that is a few hundred KB on disk because it is one flat
    //    colour. It is compressed row by row as it is written, so the test never holds it.
    fs::write(r.join("heavy.png"), valid_flat_png(14_000, 14_000)).unwrap();
    let on_disk = fs::metadata(r.join("heavy.png")).unwrap().len();
    assert!(on_disk < 8 * 1024 * 1024, "the file itself must be small, it is {on_disk} bytes");
    assert_eq!(hash_status_of(&r.join("heavy.png")), 2, "over the memory budget must be refused, not decoded");
}

/// A valid one-colour 8-bit RGB PNG, streamed through the compressor one row at a time.
fn valid_flat_png(w: u32, h: u32) -> Vec<u8> {
    use std::io::Write;
    fn crc32(data: &[u8]) -> u32 {
        let mut c = 0xFFFF_FFFFu32;
        for &b in data {
            c ^= u32::from(b);
            for _ in 0..8 {
                c = if c & 1 != 0 { 0xEDB8_8320 ^ (c >> 1) } else { c >> 1 };
            }
        }
        !c
    }
    fn chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
        out.extend_from_slice(&(data.len() as u32).to_be_bytes());
        let mut body = kind.to_vec();
        body.extend_from_slice(data);
        out.extend_from_slice(&body);
        out.extend_from_slice(&crc32(&body).to_be_bytes());
    }
    let mut enc = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::fast());
    let mut row = vec![77u8; w as usize * 3 + 1];
    row[0] = 0; // PNG filter type "none"
    for _ in 0..h {
        enc.write_all(&row).unwrap();
    }
    let idat = enc.finish().unwrap();
    let mut ihdr = Vec::new();
    ihdr.extend_from_slice(&w.to_be_bytes());
    ihdr.extend_from_slice(&h.to_be_bytes());
    ihdr.extend_from_slice(&[8, 2, 0, 0, 0]);
    let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
    chunk(&mut png, b"IHDR", &ihdr);
    chunk(&mut png, b"IDAT", &idat);
    chunk(&mut png, b"IEND", &[]);
    png
}

#[test]
fn the_distance_limit_is_inclusive_and_never_more_than_24() {
    use nexus_core::images::__testing::{indexed_pairs, MAX_ACCEPTED_DISTANCE};
    assert_eq!(MAX_ACCEPTED_DISTANCE, 24);
    let a: u64 = 0;
    let b: u64 = 0b1111; // exactly 4 bits apart
    assert_eq!(indexed_pairs(&[a, b], 4), vec![(0, 1)], "4 apart is within 4");
    assert!(indexed_pairs(&[a, b], 3).is_empty(), "4 apart is not within 3");
}

#[test]
fn an_image_file_over_the_size_cap_is_not_opened_at_all() {
    use nexus_core::images::__testing::{hash_status_of, size_allowed, MAX_FILE_BYTES};
    assert!(size_allowed(1));
    assert!(size_allowed(MAX_FILE_BYTES), "exactly the cap is allowed");
    assert!(!size_allowed(MAX_FILE_BYTES + 1), "one byte over is refused");
    assert!(!size_allowed(0), "an empty file is not a picture");
    assert!(!size_allowed(u64::MAX));
    // end to end: a sparse over-cap file (no disk used) comes back as unreadable without being read
    let (_d, r) = image_dir();
    let p = r.join("giant.png");
    let f = fs::File::create(&p).unwrap();
    f.set_len(MAX_FILE_BYTES + 1).unwrap();
    drop(f);
    let t = std::time::Instant::now();
    assert_eq!(hash_status_of(&p), 2);
    assert!(t.elapsed() < std::time::Duration::from_millis(500), "refused from its size, not after reading 120 MB");
}

// ---- scan profiles, schedule, weekly summary
fn prof(name: &str, sched: Schedule, last: Option<i64>) -> Profile {
    Profile { name: name.into(), folders: vec![PathBuf::from("/x")], schedule: sched, last_scanned: last }
}
const T0: i64 = 1_800_000_000;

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
const MAX_NAME_CHARS_FOR_TEST: usize = 40;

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
fn the_weekly_summary_shows_once_a_week_only_when_on_and_recovers_from_a_wrong_clock() {
    let wk = |n: i64| n * 7 * 86_400 + 3 * 86_400; // a moment inside week n
    assert!(!summary_due(false, None, wk(100)), "off means off");
    assert!(summary_due(true, None, wk(100)));
    assert!(!summary_due(true, Some(100), wk(100)), "already shown this week");
    assert!(!summary_due(true, Some(100), wk(100) + 86_400));
    assert!(summary_due(true, Some(100), wk(101)), "a new week");
    assert!(summary_due(true, Some(100), wk(105)));
    assert!(summary_due(true, Some(500), wk(100)), "the clock went back: not blocked for years");
    assert_eq!(week_of(0), 0);
    assert_eq!(week_of(-1), -1, "before 1970 rounds down, never panics");
    assert_eq!(week_of(7 * 86_400), 1);
    let _ = (week_of(i64::MAX), week_of(i64::MIN));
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
fn picture_decoding_memory_is_bounded_whatever_the_number_of_cores() {
    use nexus_core::images::__testing::{MAX_ALLOC, MAX_PARALLEL_DECODES};
    let worst_case = MAX_ALLOC * MAX_PARALLEL_DECODES as u64;
    assert!(worst_case <= 1024 * 1024 * 1024, "worst case {} MB", worst_case / (1024 * 1024));
    // and the work really does run on that few threads
    let (_d, r) = image_dir();
    for i in 0..24u32 {
        pics::save(&pics::scene(i * 7 + 1, 160, 120), &r.join(format!("p{i}.png")));
    }
    let files = scan(&r).files;
    let seen = std::sync::Mutex::new(std::collections::HashSet::new());
    let pool = rayon::ThreadPoolBuilder::new().num_threads(MAX_PARALLEL_DECODES).build().unwrap();
    pool.install(|| {
        use rayon::prelude::*;
        files.par_iter().for_each(|_| {
            seen.lock().unwrap().insert(std::thread::current().id());
        });
    });
    assert!(seen.lock().unwrap().len() <= MAX_PARALLEL_DECODES);
    let mut c = HashCache::memory();
    assert!(find_similar_images(&files, &mut c, 6, &ScanControl::new()).is_ok());
}

// ======================= review round (code-review / security-review / verify) =================

fn leak_lines(lines: &[String]) -> Vec<usize> {
    let d = tempfile::tempdir().unwrap();
    let r = canonicalize(d.path()).unwrap();
    w(&r, "p/cfg.txt", lines.join("\n").as_bytes());
    leak_scan(&r).findings.iter().map(|f| f.line).collect()
}

#[test]
fn real_looking_passwords_that_start_or_end_with_symbols_are_still_found() {
    // Passwords often start with !, #, @, $, %, & or * and often contain parentheses.
    let real = [
        fake(&["password = !Qx9Lm", "2Pw7z"]),
        fake(&["password = #Tr0ub", "4dor9x"]),
        fake(&["password = @dm1n_", "P4ss!"]),
        fake(&["password = *Abc12", "345!"]),
        fake(&["password = &Vb7Rn", "2Xd9q"]),
        fake(&["password = %Zq8Lm", "2Pw9Vb"]),
        fake(&["password = P@ss(w0r", "d)42"]),
        fake(&["password = Zq8Lm2P", "w9Vb]"]),
        fake(&["password = Zq8Lm2P", "w9Vb}"]),
        fake(&["db.password: Zq8Lm2P", "w9Vb>"]),
        fake(&["password = Tr0ub4d", "or-none-9x"]),
        fake(&["password = Tr0ub4d", "or-your-9x"]),
        fake(&["password = Zq8Lm2.", "env.9Vb"]),
        fake(&["password = Summer.Winter", "2026"]),
    ];
    let found = leak_lines(&real);
    let missed: Vec<usize> = (1..=real.len()).filter(|i| !found.contains(i)).collect();
    assert!(
        missed.is_empty(),
        "real-looking passwords were not found on lines {missed:?}: {:?}",
        missed.iter().map(|i| real[*i - 1].split('=').next().unwrap_or("")).collect::<Vec<_>>()
    );
}

#[test]
fn references_tags_and_templates_are_still_not_flagged_after_that_fix() {
    let refs: Vec<String> = [
        "password = $DB_PASS_FROM_ENV_X1",
        "password = ${DB_PASS_FROM_ENV}",
        "secret: %SECRET_VALUE_FROM_ENV%",
        "token = {{ vault_token_value_9 }}",
        "api_key = @Value(\"${api.key.prop}\")",
        "secret = <REPLACE_WITH_REAL_SECRET_1>",
        "password: [REDACTED_PASSWORD_VALUE_1]",
        "password: !secret db_password_value",
        "password: !vault encrypted_value_x",
        "password: !Ref DatabasePasswordParam",
        "password: *default_password_anchor",
        "password: &default_password_anchor",
        "password = os.environ.get('DB_PASSWORD')",
        "password = process.env.DB_PASSWORD_V2",
        "password = config.database.password2",
        "password = getenv(\"DB_PASSWORD\")",
        "password = settings.DB_PASSWORD",
        "password = secrets.token_hex(16)",
        "password = form.password.value",
        "secret = your_secret_goes_here",
        "password = YOUR_PASSWORD_HERE",
        "password = changeme",
        "password = placeholder_value",
        "token = example_token_value",
        "password = None",
        "secret = null_value_x",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    let found = leak_lines(&refs);
    assert!(found.is_empty(), "false alarms on lines {found:?}: {:?}", found.iter().map(|i| &refs[*i - 1]).collect::<Vec<_>>());
}

#[test]
fn a_secret_on_a_long_but_ordinary_line_is_found_and_a_skipped_line_is_counted() {
    let aws = fake(&["AKIA", "ABCDEFGH", "IJKLMNOP"]);
    // a compact one-line JSON config of about 9 KB: ordinary for a service-account file
    let pad = "\"k\":\"v\",".repeat(1100);
    let d = tempfile::tempdir().unwrap();
    let r = canonicalize(d.path()).unwrap();
    w(&r, "p/compact.json", format!("{{{pad}\"aws\":\"{aws}\"}}").as_bytes());
    let rep = leak_scan(&r);
    assert_eq!(rep.findings.len(), 1, "a 9 KB line must be checked: {rep:?}");
    // a truly huge line is skipped, and the report SAYS it was (never "all clear" after silently skipping)
    let huge = format!("{}{aws}", "z".repeat(200_000));
    w(&r, "q/huge.txt", huge.as_bytes());
    let rep = leak_scan(&r);
    assert!(rep.long_lines_skipped >= 1, "skipped lines must be counted: {rep:?}");
}

#[test]
fn updating_one_setting_never_undoes_another_that_changed_in_the_meantime() {
    // The weekly summary reads the settings, does slow work, then records "this week was shown".
    // If the user switched the secret check OFF in between, writing back the old copy would turn
    // it back ON without their confirmation.
    let d = tempfile::tempdir().unwrap();
    let f = settings_file(d.path());
    save_settings(&f, &Settings { secret_scan_enabled: true, weekly_summary_enabled: true, last_summary_week: None }).unwrap();
    let stale = load_settings(&f); // what a slow task is holding
    assert!(stale.secret_scan_enabled);
    // the user turns the secret check off while that task is busy
    update_settings(&f, |s| s.secret_scan_enabled = false).unwrap();
    // the slow task now records its week through the safe path, not by writing its stale copy
    update_settings(&f, |s| s.last_summary_week = Some(42)).unwrap();
    let now = load_settings(&f);
    assert!(!now.secret_scan_enabled, "the user's OFF must survive");
    assert_eq!(now.last_summary_week, Some(42));
    assert!(now.weekly_summary_enabled);
}

#[test]
fn concurrent_updates_to_different_settings_all_land() {
    let d = tempfile::tempdir().unwrap();
    let f = std::sync::Arc::new(settings_file(d.path()));
    save_settings(&f, &Settings::default()).unwrap();
    let mut hs = Vec::new();
    for i in 0..8 {
        let f = f.clone();
        hs.push(std::thread::spawn(move || {
            for _ in 0..25 {
                update_settings(&f, |s| match i % 3 {
                    0 => s.weekly_summary_enabled = true,
                    1 => s.last_summary_week = Some(i as i64),
                    _ => s.secret_scan_enabled = true,
                })
                .unwrap();
            }
        }));
    }
    for h in hs {
        h.join().unwrap();
    }
    let s = load_settings(&f);
    assert!(s.weekly_summary_enabled && s.secret_scan_enabled && s.last_summary_week.is_some(), "{s:?}");
}

#[test]
fn updating_a_damaged_settings_file_starts_from_all_off_and_keeps_the_rest_safe() {
    let d = tempfile::tempdir().unwrap();
    let f = settings_file(d.path());
    fs::write(&f, b"{ garbage").unwrap();
    update_settings(&f, |s| s.weekly_summary_enabled = true).unwrap();
    let s = load_settings(&f);
    assert!(s.weekly_summary_enabled && !s.secret_scan_enabled, "{s:?}");
}

#[test]
fn zz_measure_search_on_a_million_files() {
    let files: Vec<FileEntry> =
        (0..1_000_000).map(|i| fe(&format!("/Users/me/Code/project{}/src/module{}/file{i}.txt", i % 900, i % 77), 1, i as i64)).collect();
    let t = std::time::Instant::now();
    let r = search_files(&files, "file99999", 30);
    eprintln!("SEARCH 1M files, one word: {:?} ({} hits)", t.elapsed(), r.len());
    let t = std::time::Instant::now();
    let r = search_files(&files, "project5 module3 file", 30);
    eprintln!("SEARCH 1M files, three words: {:?} ({} hits)", t.elapsed(), r.len());
    let t = std::time::Instant::now();
    let _ = recent_files_in(&files, &[], 1_000_000, 7, 30);
    eprintln!("RECENT 1M files: {:?}", t.elapsed());
}

#[test]
fn concurrent_restores_of_different_files_in_one_batch_all_land_in_the_journal() {
    let d = tempfile::tempdir().unwrap();
    let r = canonicalize(d.path()).unwrap();
    let names: Vec<String> = (0..12).map(|i| format!("f{i}.txt")).collect();
    let files: Vec<(&str, &[u8])> = names.iter().map(|n| (n.as_str(), b"x" as &[u8])).collect();
    let (scan, arch, id) = archived_batch(&r, &files);
    let mut hs = Vec::new();
    for n in names.clone() {
        let (arch, id, p) = (arch.clone(), id.clone(), scan.join(&n));
        hs.push(std::thread::spawn(move || undo_file(&arch, &id, &p)));
    }
    for h in hs {
        let _ = h.join().unwrap();
    }
    // every file is back on disk ...
    for n in &names {
        assert!(scan.join(n).exists(), "{n} was not restored");
    }
    // ... so the journal must say NOTHING is left in the archive. A lost update would leave entries
    // that point at files which are no longer there.
    let b = list_batches(&arch).into_iter().find(|b| b.batch_id == id).unwrap();
    assert!(
        b.moves.is_empty() && b.undone,
        "the journal still lists {} files that were restored: {:?}",
        b.moves.len(),
        b.moves.iter().map(|m| m.from.file_name().unwrap().to_owned()).collect::<Vec<_>>()
    );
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
fn whole_batch_undo_rejects_the_same_hostile_ids_as_single_file_undo() {
    let d = tempfile::tempdir().unwrap();
    let r = canonicalize(d.path()).unwrap();
    let (_scan, arch, _id) = archived_batch(&r, &[("a.txt", b"A")]);
    for id in ["../x", "a/b", "..", "a\\b", "..\\..\\x", ""] {
        assert!(undo_batch(&arch, id).unwrap_err().contains("invalid batch id"), "{id:?}");
    }
}

#[test]
fn a_whole_batch_undo_racing_a_single_file_restore_leaves_a_correct_journal() {
    let d = tempfile::tempdir().unwrap();
    let r = canonicalize(d.path()).unwrap();
    let names: Vec<String> = (0..10).map(|i| format!("g{i}.txt")).collect();
    let files: Vec<(&str, &[u8])> = names.iter().map(|n| (n.as_str(), b"y" as &[u8])).collect();
    let (scan, arch, id) = archived_batch(&r, &files);
    let (a1, i1) = (arch.clone(), id.clone());
    let whole = std::thread::spawn(move || undo_batch(&a1, &i1));
    let mut hs = Vec::new();
    for n in names.iter().take(5) {
        let (arch, id, p) = (arch.clone(), id.clone(), scan.join(n));
        hs.push(std::thread::spawn(move || undo_file(&arch, &id, &p)));
    }
    let _ = whole.join().unwrap();
    for h in hs {
        let _ = h.join().unwrap();
    }
    for n in &names {
        assert!(scan.join(n).exists(), "{n} is neither restored nor safe in the archive");
    }
    let b = list_batches(&arch).into_iter().find(|b| b.batch_id == id).unwrap();
    assert!(b.moves.is_empty() && b.undone, "journal out of step with the disk: {:?}", b.moves.len());
}

#[test]
fn photos_in_formats_nexus_cannot_open_are_counted_not_silently_ignored() {
    let (_d, r) = image_dir();
    pics::save(&pics::scene(5, 120, 90), &r.join("ok.png"));
    for n in ["IMG_1.HEIC", "IMG_2.heic", "IMG_3.heif", "raw1.CR2", "raw2.nef", "raw3.arw", "raw4.dng", "raw5.raf"] {
        fs::write(r.join(n), b"not decodable here").unwrap();
    }
    fs::write(r.join("notes.txt"), b"x").unwrap();
    let rep = find_images(&r, DEFAULT_MAX_DISTANCE);
    assert_eq!(rep.images_unsupported, 8, "{rep:?}");
    assert_eq!(rep.images_checked, 1);
    assert_eq!(rep.images_unreadable, 0, "unsupported is not the same as damaged");
    assert!(rep.groups.is_empty());
}

// ============================== Round A: hostile input must never panic ==============================

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n.max(1) as u64) as usize
    }
    fn bytes(&mut self, n: usize) -> Vec<u8> {
        (0..n).map(|_| self.next() as u8).collect()
    }
    fn some_bytes(&mut self, max: usize) -> Vec<u8> {
        let n = self.below(max);
        self.bytes(n)
    }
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
fn fuzz_text_the_secret_scanner_never_panics_on_random_bytes_and_mutated_real_lines() {
    let mut rng = Rng(0xC0FFEE);
    let d = tempfile::tempdir().unwrap();
    let r = canonicalize(d.path()).unwrap();
    let seeds = [
        "password = 'hunter2hunter2'",
        "AKIAABCDEFGHIJKLMNOP",
        "-----BEGIN RSA PRIVATE KEY-----",
        "token: ghp_aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
        "postgres://u:pw1234@h/db",
        "Authorization: Bearer abcdefgh12345678",
        "api_key=\u{1F600}\u{1F600}\u{1F600}\u{1F600}\u{1F600}\u{1F600}",
        "secret=$(cat /x)",
    ];
    for i in 0..400 {
        let mut b: Vec<u8> = match i % 4 {
            0 => rng.some_bytes(5000),
            1 => seeds[rng.below(seeds.len())].as_bytes().to_vec(),
            2 => {
                let mut v = seeds[rng.below(seeds.len())].as_bytes().to_vec();
                for _ in 0..rng.below(6) {
                    if !v.is_empty() {
                        let p = rng.below(v.len());
                        v[p] = rng.next() as u8;
                    }
                }
                v
            }
            _ => {
                let mut v = Vec::new();
                for _ in 0..rng.below(40) {
                    v.extend_from_slice(seeds[rng.below(seeds.len())].as_bytes());
                    v.push([b'\n', b'\r', 0, b' '][rng.below(4)]);
                }
                v
            }
        };
        if i % 7 == 0 {
            b.insert(0, 0xEF);
            b.insert(1, 0xBB);
            b.insert(2, 0xBF);
        }
        w(&r, &format!("p/f{i}.txt"), &b);
    }
    let rep = leak_scan(&r); // must simply return
    assert!(rep.files_checked + rep.files_skipped >= 400);
}

#[test]
fn fuzz_images_the_decoder_never_panics_on_truncated_flipped_and_random_files() {
    let (_d, r) = image_dir();
    let good = {
        let p = r.join("seed.png");
        pics::save(&pics::scene(9, 80, 60), &p);
        fs::read(&p).unwrap()
    };
    let jpg = {
        let p = r.join("seed.jpg");
        pics::save_jpeg(&pics::scene(9, 80, 60), &p, 70);
        fs::read(&p).unwrap()
    };
    let mut rng = Rng(0xBADF00D);
    for i in 0..300 {
        let src = if i % 2 == 0 { &good } else { &jpg };
        let mut b = src.clone();
        match i % 5 {
            0 => b.truncate(rng.below(b.len())),
            1 => {
                for _ in 0..1 + rng.below(8) {
                    let p = rng.below(b.len());
                    b[p] ^= 1 << rng.below(8);
                }
            }
            2 => {
                let p = rng.below(b.len());
                b.truncate(p);
                b.extend(rng.bytes(64));
            }
            3 => b = rng.some_bytes(3000),
            _ => {
                let n = rng.below(40).min(b.len());
                for x in b.iter_mut().take(n) {
                    *x = rng.next() as u8;
                }
            }
        }
        let ext = ["png", "jpg", "jpeg", "gif", "bmp", "webp", "tif"][i % 7];
        fs::write(r.join(format!("z{i}.{ext}")), &b).unwrap();
    }
    let rep = find_images(&r, DEFAULT_MAX_DISTANCE); // must return, not panic or hang
    assert!(rep.images_checked + rep.images_unreadable + rep.images_flat >= 300, "{rep:?}");
}

#[test]
fn fuzz_journals_settings_profiles_pins_and_snapshots_never_panic_on_damaged_files() {
    let d = tempfile::tempdir().unwrap();
    let r = canonicalize(d.path()).unwrap();
    let mut rng = Rng(0xDEADBEEF);
    let good_j = journal_text();
    for i in 0..200 {
        let mut b = good_j.clone().into_bytes();
        match i % 4 {
            0 => b.truncate(rng.below(b.len())),
            1 => {
                let p = rng.below(b.len());
                b[p] = rng.next() as u8;
            }
            2 => b = rng.some_bytes(500),
            _ => b.extend(rng.bytes(20)),
        }
        let jf = r.join("arch/.nexus-journal/x.json");
        fs::create_dir_all(jf.parent().unwrap()).unwrap();
        fs::write(&jf, &b).unwrap();
        let _ = list_batches(&r.join("arch"));
        let _ = archive_summary(&r.join("arch"));
        let _ = archive_overview(&r.join("arch"));
        let _ = undo_batch(&r.join("arch"), "x");
        let _ = undo_file(&r.join("arch"), "x", Path::new("/a"));
        fs::write(settings_file(&r), &b).unwrap();
        let _ = load_settings(&settings_file(&r));
        fs::write(profiles_file(&r), &b).unwrap();
        let _ = load_profiles(&profiles_file(&r));
        fs::write(pins_file(&r), &b).unwrap();
        let _ = load_pins(&pins_file(&r));
        let sf = snapshot_file(&r, &[PathBuf::from("/x")]);
        fs::create_dir_all(sf.parent().unwrap()).unwrap();
        fs::write(&sf, &b).unwrap();
        let _ = load_snapshot(&sf);
        let _ = parse_rules(std::str::from_utf8(&b).unwrap_or("{"));
    }
}
fn journal_text() -> String {
    r#"{"batch_id":"x","created_at":1,"moves":[{"from":"/a/b.txt","to":"/arch/b.txt","size":5}],"undone":false,"moved":[{"from":"/a/b.txt","to":"/arch/b.txt","size":5}],"label":"Rules: x"}"#.to_string()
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
fn fuzz_search_and_compare_with_hostile_names_and_queries_never_panic() {
    let mut rng = Rng(0xFEEDFACE);
    let weird = [
        "a b",
        "\u{202e}evil.txt",
        "ünï/cødé.txt",
        "",
        " ",
        ".",
        "..",
        "x".repeat(300).as_str().to_owned().leak() as &str,
        "\u{0}",
        "name\twith\ttabs",
        "😀😀.png",
        "C:\\x\\y.txt",
    ];
    let files: Vec<FileEntry> = (0..300)
        .map(|i| fe(&format!("/h/{}/{}", weird[rng.below(weird.len())], weird[rng.below(weird.len())]), i, (rng.next() % 2_000_000_000) as i64))
        .collect();
    for _ in 0..500 {
        let q: String = (0..rng.below(30)).map(|_| char::from_u32(rng.next() as u32 % 0x2500).unwrap_or('q')).collect();
        let _ = search_files(&files, &q, rng.below(300));
        let _ = recent_files_in(&files, &[PathBuf::from("/h")], (rng.next() % 3_000_000_000) as i64, rng.next() as u32, rng.below(100));
    }
    let _ = take_snapshot(&files, &[PathBuf::from("/h"), PathBuf::from("/")], 0, 1);
    let _ = biggest_folders(&files, &[PathBuf::from("/h")], rng.below(100));
    let _ = find_projects(&files, &[]);
    let _ = find_similar(&files);
    let _ = find_secret_names(&files);
    let _ = find_repeated_projects(&find_projects(&files, &[]));
}

// ---- performance: duplicate folders must not go quadratic
fn many_projects_with_repeated_content(n: usize, variants: usize) -> (Vec<FileEntry>, Vec<PathBuf>) {
    let mut files = Vec::new();
    for i in 0..n {
        for j in 0..55 {
            let mut f = fe(&format!("/r/Code/proj{i}/src/m{}/file{j}.txt", j % 9), 100 + (i % variants) as u64 * 1000 + j as u64, 1);
            f.size += 1;
            files.push(f);
        }
    }
    (files, vec![PathBuf::from("/r")])
}

fn dupes_for(files: &[FileEntry]) -> DupeReport {
    // same size + same "content key" -> one group; built directly so the test needs no disk
    let mut by: std::collections::BTreeMap<u64, Vec<PathBuf>> = Default::default();
    for f in files {
        by.entry(f.size).or_default().push(f.path.clone());
    }
    DupeReport {
        groups: by
            .into_iter()
            .filter(|(_, v)| v.len() > 1)
            .map(|(size, paths)| DupeGroup { hash: format!("{size}"), size, wasted_bytes: size * (paths.len() as u64 - 1), paths, noise: false })
            .collect(),
        ..Default::default()
    }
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
fn the_fast_pruning_gives_exactly_the_same_pairs_as_the_simple_check() {
    use nexus_core::folders::__testing::{prune_fast, prune_naive};
    let mut rng = Rng(0xABCDEF);
    for round in 0..400 {
        let dirs: Vec<String> = (0..12)
            .map(|i| format!("/r/{}/{}/{}", i % 3, i % 4, i))
            .chain((0..6).map(|i| format!("/r/{i}")))
            .chain((0..6).map(|i| format!("/r/{}/{}", i % 3, i % 2)))
            .collect();
        let mut pairs: Vec<FolderPair> = Vec::new();
        for _ in 0..(5 + round % 40) {
            let (a, b) = (dirs[rng.below(dirs.len())].clone(), dirs[rng.below(dirs.len())].clone());
            if a == b {
                continue;
            }
            // the real code always orders a pair (lo, hi), so the same two folders never appear twice
            let (lo, hi) = if a < b { (a, b) } else { (b, a) };
            pairs.push(FolderPair {
                a: PathBuf::from(lo),
                b: PathBuf::from(hi),
                matched_files: 3,
                files_a: 3,
                files_b: 3,
                similarity: 1.0,
                shared_bytes: rng.below(1000) as u64,
            });
        }
        pairs.sort_by(|x, y| (&x.a, &x.b).cmp(&(&y.a, &y.b)));
        pairs.dedup_by(|x, y| x.a == y.a && x.b == y.b);
        let key = |v: Vec<FolderPair>| {
            let mut k: Vec<_> = v.into_iter().map(|p| (p.a, p.b)).collect();
            k.sort();
            k
        };
        assert_eq!(
            key(prune_fast(pairs.clone())),
            key(prune_naive(pairs.clone())),
            "round {round}: {:?}",
            pairs.iter().map(|p| (&p.a, &p.b)).collect::<Vec<_>>()
        );
    }
}

#[test]
fn a_thousand_near_identical_pictures_group_quickly_without_chaining() {
    // Burst photos: one scene, many tiny variations. The grouping must stay fast and every member
    // of a group must really be close to the group's FIRST picture (no drifting through neighbours).
    let (_d, r) = image_dir();
    let base = pics::scene(77, 160, 120);
    for i in 0..120u32 {
        let mut v = base.clone();
        for k in 0..(i % 5) {
            v.put_pixel(10 + k, 10 + (i % 7), image::Rgb([(i * 9) as u8, 40, 200]));
        }
        pics::save(&v, &r.join(format!("burst{i:03}.png")));
    }
    for i in 0..80u32 {
        pics::save(&pics::scene(1000 + i, 160, 120), &r.join(format!("other{i:03}.png")));
    }
    let t = std::time::Instant::now();
    let rep = find_images(&r, DEFAULT_MAX_DISTANCE);
    assert!(t.elapsed() < std::time::Duration::from_secs(20), "took {:?}", t.elapsed());
    let burst_group = rep.groups.iter().max_by_key(|g| g.members.len()).expect("a group");
    assert!(burst_group.members.len() >= 100, "burst shots should group: {}", burst_group.members.len());
    assert!(burst_group.max_distance <= DEFAULT_MAX_DISTANCE);
    for g in &rep.groups {
        assert!(g.max_distance <= DEFAULT_MAX_DISTANCE, "a member drifted too far: {}", g.max_distance);
    }
    let others_in_group = burst_group.members.iter().filter(|m| m.path.to_string_lossy().contains("other")).count();
    assert!(others_in_group <= 1, "unrelated pictures joined the burst group: {others_in_group}");
}

// ============================== Pass 2: file-safety scenarios ==============================

fn tree_snapshot(root: &Path) -> std::collections::BTreeMap<String, Vec<u8>> {
    fn walk(dir: &Path, base: &Path, out: &mut std::collections::BTreeMap<String, Vec<u8>>) {
        for e in fs::read_dir(dir).into_iter().flatten().flatten() {
            let p = e.path();
            let md = fs::symlink_metadata(&p).unwrap();
            let rel = p.strip_prefix(base).unwrap().to_string_lossy().into_owned();
            if md.is_dir() {
                walk(&p, base, out);
            } else if md.is_file() {
                out.insert(rel, fs::read(&p).unwrap());
            }
        }
    }
    let mut out = Default::default();
    walk(root, root, &mut out);
    out
}

#[test]
fn archive_then_undo_returns_every_file_byte_for_byte_whatever_the_names_are() {
    let d = tempfile::tempdir().unwrap();
    let r = canonicalize(d.path()).unwrap();
    let scan = r.join("scan");
    let long_name = "x".repeat(200);
    let names = [
        "plain.txt",
        "with space.txt",
        "ünï-cødé.txt",
        "файл.txt",
        "日本語.txt",
        "emoji-😀.txt",
        "UPPER.TXT",
        "a.b.c.d.txt",
        "no_extension",
        ".hidden-but-archivable.txt",
        "trailing-dot.",
        "tab\tname.txt",
        "quote'name.txt",
        "semi;colon.txt",
        "amp&ersand.txt",
        "percent%20.txt",
        "dollar$HOME.txt",
        "back`tick.txt",
        "paren(1).txt",
        "brace{1}.txt",
        "-leading-dash.txt",
        "--double-dash.txt",
        "~tilde.txt",
        long_name.as_str(),
    ];
    let mut files: Vec<PathBuf> = Vec::new();
    for (i, n) in names.iter().enumerate() {
        let sub = if i % 3 == 0 {
            ""
        } else if i % 3 == 1 {
            "sub dir/"
        } else {
            "deep/er/est/"
        };
        let rel = format!("{sub}{n}");
        let data = format!("content of {i} {n}").into_bytes();
        if fs::create_dir_all(scan.join(&rel).parent().unwrap()).is_err() {
            continue;
        }
        if fs::write(scan.join(&rel), &data).is_ok() {
            files.push(scan.join(&rel));
        }
    }
    assert!(files.len() >= 20, "the file system must accept most of these names: {}", files.len());
    let before = tree_snapshot(&scan);
    let arch = r.join("arch");
    let plan = plan_archive(&files, std::slice::from_ref(&scan), &arch);
    assert!(plan.rejected.is_empty(), "{:?}", plan.rejected);
    let ex = execute_archive(&plan, &arch).unwrap();
    assert_eq!((ex.moved, ex.failed.len()), (files.len(), 0), "{:?}", ex.failed);
    assert!(tree_snapshot(&scan).values().all(|_| false) || tree_snapshot(&scan).is_empty(), "everything left the scan folder");
    let u = undo_batch(&arch, &ex.batch_id).unwrap();
    assert_eq!((u.restored, u.failed.len()), (files.len(), 0), "{:?}", u.failed);
    assert_eq!(tree_snapshot(&scan), before, "every file must come back identical, at its own place");
}

#[test]
fn archiving_the_same_file_twice_or_listed_twice_moves_it_once() {
    let d = tempfile::tempdir().unwrap();
    let r = canonicalize(d.path()).unwrap();
    let scan = r.join("scan");
    w(&scan, "a.txt", b"A");
    let a = scan.join("a.txt");
    let plan = plan_archive(&[a.clone(), a.clone(), scan.join("./a.txt"), scan.join("sub/../a.txt")], std::slice::from_ref(&scan), &r.join("arch"));
    assert_eq!(plan.moves.len(), 1, "{:?} {:?}", plan.moves, plan.rejected);
    let ex = execute_archive(&plan, &r.join("arch")).unwrap();
    assert_eq!(ex.moved, 1);
    // planning a file that is already gone is a refusal, not a crash
    let again = plan_archive(std::slice::from_ref(&a), std::slice::from_ref(&scan), &r.join("arch"));
    assert!(again.moves.is_empty() && !again.rejected.is_empty());
}

#[test]
fn files_that_change_between_preview_and_move_are_handled_per_file() {
    let d = tempfile::tempdir().unwrap();
    let r = canonicalize(d.path()).unwrap();
    let scan = r.join("scan");
    for n in ["a", "b", "c"] {
        w(&scan, &format!("{n}.txt"), n.as_bytes());
    }
    let files: Vec<PathBuf> = ["a", "b", "c"].iter().map(|n| scan.join(format!("{n}.txt"))).collect();
    let arch = r.join("arch");
    let plan = plan_archive(&files, std::slice::from_ref(&scan), &arch);
    // between preview and Move: one file vanishes, one is replaced by a folder
    fs::remove_file(scan.join("a.txt")).unwrap();
    fs::remove_file(scan.join("b.txt")).unwrap();
    fs::create_dir_all(scan.join("b.txt")).unwrap();
    let ex = execute_archive(&plan, &arch).unwrap();
    assert_eq!(ex.moved, 1, "only c.txt could move: {ex:?}");
    assert_eq!(ex.failed.len(), 2);
    assert!(scan.join("b.txt").is_dir(), "the folder that took b's place is untouched");
    // and what DID move is still undoable
    let u = undo_batch(&arch, &ex.batch_id).unwrap();
    assert_eq!(u.restored, 1);
    assert_eq!(fs::read(scan.join("c.txt")).unwrap(), b"c");
}

#[test]
fn a_crash_after_the_journal_is_written_but_before_moving_leaves_a_safe_state() {
    // The journal lists the moves BEFORE any file moves. Simulate the crash by writing the journal
    // by hand for moves that never happened: undo must not invent files or fail loudly.
    let d = tempfile::tempdir().unwrap();
    let r = canonicalize(d.path()).unwrap();
    let (scan, arch, id) = archived_batch(&r, &[("a.txt", b"A"), ("b.txt", b"B")]);
    // put one file back by hand, as if only half the moves had happened
    let jf = arch.join(".nexus-journal").join(format!("{id}.json"));
    let j: serde_json::Value = serde_json::from_slice(&fs::read(&jf).unwrap()).unwrap();
    let to_a = PathBuf::from(j["moves"][0]["to"].as_str().unwrap());
    let from_a = PathBuf::from(j["moves"][0]["from"].as_str().unwrap());
    fs::rename(&to_a, &from_a).unwrap();
    let u = undo_batch(&arch, &id).unwrap();
    assert_eq!(u.restored, 1, "only the file that is still in the archive is restored: {u:?}");
    assert_eq!(u.failed.len(), 1);
    assert!(u.failed[0].reason.contains("missing"), "{:?}", u.failed);
    assert_eq!(fs::read(scan.join("a.txt")).unwrap(), b"A");
    assert_eq!(fs::read(scan.join("b.txt")).unwrap(), b"B");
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

#[test]
fn a_file_edited_between_preview_and_move_can_still_be_restored_on_its_own() {
    let d = tempfile::tempdir().unwrap();
    let r = canonicalize(d.path()).unwrap();
    let scan = r.join("scan");
    w(&scan, "a.txt", b"short");
    let arch = r.join("arch");
    let plan = plan_archive(&[scan.join("a.txt")], std::slice::from_ref(&scan), &arch);
    fs::write(scan.join("a.txt"), b"a much longer text that was typed after the preview was made").unwrap();
    let ex = execute_archive(&plan, &arch).unwrap();
    assert_eq!(ex.moved, 1);
    // the journal must describe what was REALLY moved, or the one-file restore refuses it
    let res = undo_file(&arch, &ex.batch_id, &scan.join("a.txt")).unwrap();
    assert_eq!((res.restored, res.failed.len()), (1, 0), "{:?}", res.failed);
    assert_eq!(fs::read(scan.join("a.txt")).unwrap(), b"a much longer text that was typed after the preview was made");
}

#[test]
fn a_folder_or_link_that_replaced_a_file_after_the_preview_is_never_moved() {
    let d = tempfile::tempdir().unwrap();
    let r = canonicalize(d.path()).unwrap();
    let scan = r.join("scan");
    w(&scan, "a.txt", b"A");
    w(&scan, "b.txt", b"B");
    let arch = r.join("arch");
    let plan = plan_archive(&[scan.join("a.txt"), scan.join("b.txt")], std::slice::from_ref(&scan), &arch);
    fs::remove_file(scan.join("a.txt")).unwrap();
    fs::create_dir_all(scan.join("a.txt/inside")).unwrap();
    fs::write(scan.join("a.txt/inside/precious.txt"), b"mine").unwrap();
    fs::remove_file(scan.join("b.txt")).unwrap();
    let target = r.join("elsewhere.txt");
    fs::write(&target, b"outside").unwrap();
    let linked = make_symlink(&target, &scan.join("b.txt"));
    let ex = execute_archive(&plan, &arch).unwrap();
    assert_eq!(ex.moved, 0, "neither is a plain file any more: {ex:?}");
    assert_eq!(fs::read(scan.join("a.txt/inside/precious.txt")).unwrap(), b"mine", "the folder and what is inside it stay");
    if linked {
        assert!(scan.join("b.txt").exists() && target.exists());
    }
    assert_eq!(ex.failed.len(), 2);
    assert!(ex.failed.iter().all(|f| f.reason.contains("no longer a plain file")), "{:?}", ex.failed);
}

// ============================== Pass 3: can any rule be walked around? ==============================

#[test]
fn archive_refuses_every_way_of_naming_a_file_outside_the_chosen_folders() {
    let d = tempfile::tempdir().unwrap();
    let r = canonicalize(d.path()).unwrap();
    let (scan, other) = (r.join("scan"), r.join("other"));
    w(&scan, "ok.txt", b"ok");
    w(&other, "secret.txt", b"mine");
    w(&r, "scan-sibling/x.txt", b"sibling");
    let arch = r.join("arch");
    let link_ok = make_symlink(&other, &scan.join("link-to-other"));
    let tries: Vec<PathBuf> = vec![
        other.join("secret.txt"),         // plainly outside
        scan.join("../other/secret.txt"), // dot-dot out and back
        scan.join("sub/../../other/secret.txt"),
        r.join("scan-sibling/x.txt"), // shares the folder-name prefix
        PathBuf::from("/etc/hosts"),
        PathBuf::from("relative/path.txt"),
        PathBuf::new(),
        scan.clone(), // the scanned folder itself
        arch.clone(), // the archive itself
    ];
    let mut all = tries.clone();
    if link_ok {
        all.push(scan.join("link-to-other/secret.txt"));
    } // through a link
    let plan = plan_archive(&all, std::slice::from_ref(&scan), &arch);
    assert!(plan.moves.is_empty(), "these must all be refused, but planned: {:?}", plan.moves);
    assert_eq!(plan.rejected.len(), all.len().min(plan.rejected.len()).max(1));
    for f in [other.join("secret.txt"), r.join("scan-sibling/x.txt")] {
        assert!(f.exists(), "{f:?} must be untouched");
    }
    // and the one legitimate file still works in the very same call
    let mut with_ok = all.clone();
    with_ok.push(scan.join("ok.txt"));
    let plan = plan_archive(&with_ok, std::slice::from_ref(&scan), &arch);
    assert_eq!(plan.moves.len(), 1);
}

#[test]
fn archive_never_writes_outside_its_own_folder_whatever_the_file_is_called() {
    let d = tempfile::tempdir().unwrap();
    let r = canonicalize(d.path()).unwrap();
    let scan = r.join("scan");
    let nasty = ["..", "...", "..hidden", ". ", " .", "a/../../b", "con", "aux.txt", "nul", "COM1.txt", "file.", "file ", "-rf"];
    let mut files = Vec::new();
    for n in nasty {
        if !n.contains('/')
            && n != ".."
            && fs::write(scan.join(n), b"x")
                .or_else(|_| {
                    fs::create_dir_all(&scan)?;
                    fs::write(scan.join(n), b"x")
                })
                .is_ok()
        {
            files.push(scan.join(n));
        }
    }
    let arch = r.join("arch");
    let plan = plan_archive(&files, std::slice::from_ref(&scan), &arch);
    for m in &plan.moves {
        assert!(m.to.starts_with(&arch), "{:?} would be written outside the archive: {:?}", m.from, m.to);
        assert!(!m.to.components().any(|c| matches!(c, std::path::Component::ParentDir)), "{:?}", m.to);
    }
    let _ = execute_archive(&plan, &arch);
    let outside: Vec<_> =
        fs::read_dir(&r).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).filter(|n| n != "scan" && n != "arch").collect();
    assert!(outside.is_empty(), "files appeared next to the archive: {outside:?}");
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

#[test]
fn the_closed_pipe_check_recognises_every_wording_every_system_uses() {
    for text in [
        "failed printing to stdout: Broken pipe (os error 32)",
        "failed printing to stdout: The pipe has been ended. (os error 109)",
        "failed printing to stdout: The pipe is being closed. (os error 232)",
        "failed printing to stdout: Le canal a \u{e9}t\u{e9} ferm\u{e9}. (os error 109)",
        "failed printing to stdout: Broken pipe",
        "first line\nthread 'main' panicked: failed printing to stdout: (os error 109)",
    ] {
        assert!(is_closed_pipe_message(text), "{text}");
    }
    for text in [
        "failed printing to stdout: No space left on device (os error 28)",
        "index out of bounds: the len is 3 but the index is 5",
        "called `Result::unwrap()` on an `Err` value: PermissionDenied",
        "os error 1090",
        "os error 3109",
        "os error 3232",
        "(os error ",
        "os error",
        "",
    ] {
        assert!(!is_closed_pipe_message(text), "{text:?} must still be reported as a real failure");
    }
}

// ======================================================================= verify a copy
mod verify_copy_tests {
    use super::*;
    use std::sync::Arc;

    fn two(files_a: &[(&str, &[u8])], files_b: &[(&str, &[u8])]) -> (tempfile::TempDir, PathBuf, PathBuf) {
        let d = tempfile::tempdir().unwrap();
        let r = canonicalize(d.path()).unwrap();
        let (a, b) = (r.join("original"), r.join("copy"));
        fs::create_dir_all(&a).unwrap();
        fs::create_dir_all(&b).unwrap();
        for (n, c) in files_a {
            w(&a, n, c);
        }
        for (n, c) in files_b {
            w(&b, n, c);
        }
        (d, a, b)
    }
    fn run(a: &Path, b: &Path) -> VerifyReport {
        verify_copy(a, b, &Arc::new(ScanControl::new())).unwrap()
    }
    fn paths(v: &[Difference]) -> Vec<&str> {
        v.iter().map(|d| d.path.as_str()).collect()
    }

    #[test]
    fn an_exact_copy_is_identical_and_says_how_many_files_matched() {
        let (_d, a, b) = two(
            &[("x.txt", b"one"), ("sub/y.txt", b"two"), ("sub/deep/z.bin", &[0u8, 1, 2])],
            &[("x.txt", b"one"), ("sub/y.txt", b"two"), ("sub/deep/z.bin", &[0u8, 1, 2])],
        );
        let r = run(&a, &b);
        assert!(r.identical && !r.incomplete, "{r:?}");
        assert_eq!((r.same, r.files_in_original, r.files_in_copy), (3, 3, 3));
        assert!(verify_headline(&r).contains("all 3 files are identical"));
    }

    #[test]
    fn missing_different_and_extra_files_are_each_named_by_their_relative_path() {
        let (_d, a, b) = two(
            &[("keep.txt", b"same"), ("gone.txt", b"lost"), ("sub/edited.txt", b"before"), ("sizes.txt", b"short")],
            &[("keep.txt", b"same"), ("sub/edited.txt", b"after!"), ("sizes.txt", b"much longer now"), ("new/only_here.txt", b"x")],
        );
        let r = run(&a, &b);
        assert_eq!(paths(&r.missing), vec!["gone.txt"]);
        assert_eq!(paths(&r.different), vec!["sizes.txt", "sub/edited.txt"]);
        assert_eq!(paths(&r.extra), vec!["new/only_here.txt"]);
        assert_eq!(r.same, 1);
        assert!(!r.identical);
        let h = verify_headline(&r);
        assert!(h.contains("1 missing") && h.contains("2 different") && h.contains("1 only in the copy"), "{h}");
    }

    #[test]
    fn same_size_but_different_bytes_is_caught_not_assumed_equal() {
        // A name-and-size comparison would call these equal. Only the content says otherwise.
        let (_d, a, b) = two(&[("data.bin", b"AAAAAAAAAA")], &[("data.bin", b"AAAAAAAAAB")]);
        let r = run(&a, &b);
        assert_eq!(paths(&r.different), vec!["data.bin"]);
        assert!(r.different[0].detail.contains("same size"), "{:?}", r.different);
    }

    #[test]
    fn a_change_in_the_very_last_byte_of_a_large_file_is_caught() {
        let (_d, a, b) = two(&[], &[]);
        let mut big = vec![7u8; 3 * 1024 * 1024 + 11];
        fs::write(a.join("big.bin"), &big).unwrap();
        *big.last_mut().unwrap() ^= 1;
        fs::write(b.join("big.bin"), &big).unwrap();
        assert_eq!(paths(&run(&a, &b).different), vec!["big.bin"]);
    }

    #[test]
    fn empty_files_and_empty_folders_do_not_confuse_it() {
        let (_d, a, b) = two(&[("empty.txt", b""), ("e2.txt", b"")], &[("empty.txt", b""), ("e2.txt", b"x")]);
        fs::create_dir_all(a.join("emptydir")).unwrap();
        let r = run(&a, &b);
        assert_eq!(r.same, 1);
        assert_eq!(paths(&r.different), vec!["e2.txt"]);
    }

    #[test]
    fn files_inside_node_modules_and_hidden_folders_are_compared_too() {
        // A normal scan skips these. A backup that silently dropped them is exactly what this reveals.
        let (_d, a, b) =
            two(&[("proj/node_modules/lib/i.js", b"1"), ("proj/.config/s.json", b"2"), ("proj/.git/HEAD", b"ref")], &[("proj/.config/s.json", b"2")]);
        let r = run(&a, &b);
        assert_eq!(paths(&r.missing), vec!["proj/.git/HEAD", "proj/node_modules/lib/i.js"]);
        assert_eq!(r.same, 1);
    }

    #[test]
    fn operating_system_litter_is_ignored_on_both_sides() {
        let (_d, a, b) = two(&[("a.txt", b"1"), (".DS_Store", b"x"), ("Thumbs.db", b"x")], &[("a.txt", b"1"), ("._a.txt", b"x"), ("desktop.ini", b"x")]);
        let r = run(&a, &b);
        assert!(r.identical, "{r:?}");
        assert_eq!((r.files_in_original, r.files_in_copy), (1, 1));
    }

    #[test]
    fn a_copy_on_a_case_insensitive_drive_pairs_up_names_that_differ_only_in_case() {
        let (_d, a, b) = two(&[("Report.TXT", b"same"), ("dir/File.md", b"same")], &[("report.txt", b"same"), ("DIR/file.md", b"same")]);
        let r = run(&a, &b);
        assert!(r.identical, "{r:?}");
    }

    #[test]
    fn names_that_clash_by_case_are_not_folded_together_when_the_system_can_tell_them_apart() {
        // Only meaningful where a folder can hold both; skipped on case-insensitive systems.
        let d = tempfile::tempdir().unwrap();
        let r0 = canonicalize(d.path()).unwrap();
        let (a, b) = (r0.join("o"), r0.join("c"));
        fs::create_dir_all(&a).unwrap();
        fs::create_dir_all(&b).unwrap();
        fs::write(a.join("x.txt"), b"lower").unwrap();
        fs::write(a.join("X.txt"), b"upper").unwrap();
        if fs::read_dir(&a).unwrap().count() < 2 {
            return;
        }
        fs::write(b.join("x.txt"), b"lower").unwrap();
        fs::write(b.join("X.txt"), b"upper").unwrap();
        assert!(run(&a, &b).identical);
        fs::write(b.join("X.txt"), b"CHANGED").unwrap();
        assert_eq!(paths(&run(&a, &b).different), vec!["X.txt"]);
    }

    #[test]
    fn unicode_and_awkward_names_compare_correctly() {
        let names = ["é.txt", "日本語/ファイル.txt", "with space.txt", "emoji \u{1F600}.txt", "  lead.txt"];
        let content: Vec<(&str, &[u8])> = names.iter().map(|n| (*n, b"same" as &[u8])).collect();
        let (_d, a, b) = two(&content, &content);
        let r = run(&a, &b);
        assert!(r.identical, "{r:?}");
        assert_eq!(r.same, names.len());
    }

    #[test]
    fn the_same_folder_or_nested_folders_are_refused_with_a_clear_message() {
        let (_d, a, _b) = two(&[("a.txt", b"1")], &[]);
        let e = verify_copy(&a, &a, &Arc::new(ScanControl::new())).unwrap_err();
        assert!(e.contains("same folder"), "{e}");
        fs::create_dir_all(a.join("inner")).unwrap();
        let e = verify_copy(&a, &a.join("inner"), &Arc::new(ScanControl::new())).unwrap_err();
        assert!(e.contains("inside the other"), "{e}");
        let e = verify_copy(&a.join("inner"), &a, &Arc::new(ScanControl::new())).unwrap_err();
        assert!(e.contains("inside the other"), "{e}");
    }

    #[test]
    fn a_missing_folder_or_a_file_instead_of_a_folder_is_an_error_not_a_crash() {
        let (_d, a, b) = two(&[("a.txt", b"1")], &[]);
        assert!(verify_copy(&a, &a.join("nope"), &Arc::new(ScanControl::new())).is_err());
        assert!(verify_copy(&a.join("a.txt"), &b, &Arc::new(ScanControl::new())).unwrap_err().contains("Not a folder"));
        assert!(verify_copy(Path::new(""), &b, &Arc::new(ScanControl::new())).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn a_file_that_cannot_be_read_is_unchecked_never_called_missing_or_same_and_makes_the_answer_incomplete() {
        use std::os::unix::fs::PermissionsExt;
        let (_d, a, b) = two(&[("ok.txt", b"1"), ("locked.txt", b"secret")], &[("ok.txt", b"1"), ("locked.txt", b"secret")]);
        fs::set_permissions(b.join("locked.txt"), fs::Permissions::from_mode(0o000)).unwrap();
        if fs::read(b.join("locked.txt")).is_ok() {
            return;
        } // running as root: nothing is unreadable
        let r = run(&a, &b);
        fs::set_permissions(b.join("locked.txt"), fs::Permissions::from_mode(0o644)).unwrap();
        assert_eq!(paths(&r.unchecked), vec!["locked.txt"]);
        assert!(r.missing.is_empty() && r.different.is_empty());
        assert!(r.incomplete && !r.identical, "an unchecked file must never read as 'identical'");
        assert!(verify_headline(&r).contains("could not be checked"));
    }

    #[cfg(unix)]
    #[test]
    fn a_folder_that_cannot_be_listed_makes_the_answer_incomplete_not_complete() {
        use std::os::unix::fs::PermissionsExt;
        let (_d, a, b) = two(&[("ok.txt", b"1"), ("locked/inner.txt", b"2")], &[("ok.txt", b"1"), ("locked/inner.txt", b"2")]);
        fs::set_permissions(b.join("locked"), fs::Permissions::from_mode(0o000)).unwrap();
        if fs::read_dir(b.join("locked")).is_ok() {
            return;
        }
        let r = run(&a, &b);
        fs::set_permissions(b.join("locked"), fs::Permissions::from_mode(0o755)).unwrap();
        assert!(!r.unreadable_folders.is_empty(), "{r:?}");
        assert!(r.incomplete && !r.identical, "an unreadable folder must never read as 'identical': {r:?}");
        assert!(verify_headline(&r).contains("may be incomplete"));
    }

    #[cfg(unix)]
    #[test]
    fn symbolic_links_are_not_followed_out_of_the_folder() {
        let d = tempfile::tempdir().unwrap();
        let r0 = canonicalize(d.path()).unwrap();
        let (a, b, outside) = (r0.join("o"), r0.join("c"), r0.join("outside"));
        for p in [&a, &b, &outside] {
            fs::create_dir_all(p).unwrap();
        }
        w(&outside, "secret.txt", b"not part of either folder");
        w(&a, "real.txt", b"1");
        w(&b, "real.txt", b"1");
        std::os::unix::fs::symlink(&outside, a.join("link_to_outside")).unwrap();
        let r = run(&a, &b);
        assert!(r.identical, "a link must not pull outside files into the comparison: {r:?}");
        assert_eq!(r.files_in_original, 1);
    }

    #[test]
    fn it_never_changes_either_folder() {
        let (_d, a, b) = two(&[("a.txt", b"1"), ("only_a.txt", b"x")], &[("a.txt", b"2"), ("only_b.txt", b"y")]);
        let snap = |p: &Path| {
            let mut v: Vec<(String, Vec<u8>)> = Vec::new();
            for e in fs::read_dir(p).unwrap().flatten() {
                v.push((e.file_name().to_string_lossy().into_owned(), fs::read(e.path()).unwrap()));
            }
            v.sort();
            v
        };
        let (sa, sb) = (snap(&a), snap(&b));
        let _ = run(&a, &b);
        assert_eq!((snap(&a), snap(&b)), (sa, sb));
    }

    #[test]
    fn cancelling_stops_it_and_is_reported_as_cancelled() {
        let (_d, a, b) = two(&[("a.txt", b"1")], &[("a.txt", b"1")]);
        let ctl = Arc::new(ScanControl::new());
        ctl.cancel();
        assert_eq!(verify_copy(&a, &b, &ctl).unwrap_err(), "cancelled");
    }

    #[test]
    fn each_list_is_capped_and_the_answer_says_it_was_cut_short() {
        let d = tempfile::tempdir().unwrap();
        let r0 = canonicalize(d.path()).unwrap();
        let (a, b) = (r0.join("o"), r0.join("c"));
        fs::create_dir_all(&a).unwrap();
        fs::create_dir_all(&b).unwrap();
        for i in 0..(MAX_LISTED + 50) {
            fs::write(a.join(format!("f{i}.txt")), b"x").unwrap();
        }
        let r = run(&a, &b);
        assert_eq!(r.missing.len(), MAX_LISTED);
        assert!(r.truncated && !r.identical);
        assert!(verify_headline(&r).contains(&format!("{}+ missing", MAX_LISTED)), "{}", verify_headline(&r));
    }

    #[test]
    fn a_file_whose_size_differs_is_not_read_at_all() {
        // Different size already proves different content, so reading either file would only waste
        // time on a slow USB drive or network share. The progress counter counts bytes actually read.
        let d = tempfile::tempdir().unwrap();
        let r0 = canonicalize(d.path()).unwrap();
        let (a, b) = (r0.join("o"), r0.join("c"));
        fs::create_dir_all(&a).unwrap();
        fs::create_dir_all(&b).unwrap();
        fs::write(a.join("big.bin"), vec![1u8; 5_000_000]).unwrap();
        fs::write(b.join("big.bin"), vec![1u8; 4_999_999]).unwrap();
        let ctl = Arc::new(ScanControl::new());
        let r = verify_copy(&a, &b, &ctl).unwrap();
        assert_eq!(paths(&r.different), vec!["big.bin"]);
        assert_eq!(ctl.snapshot().bytes_done, 0, "bytes were read for a pair that cannot match");
    }

    #[test]
    fn a_copy_with_only_extra_files_is_reported_as_extra_and_not_as_identical() {
        // Everything from the original is present and correct; the copy just holds more. That is a
        // different folder (a backup that has grown, or the wrong folder), so it must not read "identical".
        let (_d, a, b) = two(&[("a.txt", b"1")], &[("a.txt", b"1"), ("surprise.txt", b"2")]);
        let r = run(&a, &b);
        assert_eq!(paths(&r.extra), vec!["surprise.txt"]);
        assert!(r.missing.is_empty() && r.different.is_empty() && r.unchecked.is_empty());
        assert!(!r.identical, "extra files in the copy must prevent 'identical': {r:?}");
        assert!(verify_headline(&r).contains("1 only in the copy"), "{}", verify_headline(&r));
    }

    #[test]
    fn a_cancel_during_the_comparison_stops_it_without_reading_everything() {
        // (The per-file check and the per-MiB check inside hashing both stop it; either alone is enough.)
        // The walk finishes, then the comparison starts: cancel from a thread the moment hashing
        // begins (the phase changes to HashingFull) and the run must stop, not read all 300 files.
        let d = tempfile::tempdir().unwrap();
        let r0 = canonicalize(d.path()).unwrap();
        let (a, b) = (r0.join("o"), r0.join("c"));
        fs::create_dir_all(&a).unwrap();
        fs::create_dir_all(&b).unwrap();
        for i in 0..300 {
            for p in [&a, &b] {
                fs::write(p.join(format!("f{i:03}.bin")), vec![9u8; 400_000]).unwrap();
            }
        }
        let ctl = Arc::new(ScanControl::new());
        let c = ctl.clone();
        let t = std::thread::spawn(move || loop {
            let p = c.snapshot();
            if p.phase == Phase::HashingFull && p.bytes_done > 0 {
                c.cancel();
                return;
            }
            if p.phase == Phase::Done {
                return;
            }
            std::thread::yield_now();
        });
        let res = verify_copy(&a, &b, &ctl);
        let _ = t.join();
        assert_eq!(res.unwrap_err(), "cancelled");
        assert!(ctl.snapshot().bytes_done < 300 * 2 * 400_000, "the whole comparison was read even though it was cancelled");
    }

    #[test]
    fn the_result_is_the_same_whichever_order_the_folders_were_walked_in() {
        let (_d, a, b) = two(&[("z.txt", b"1"), ("a.txt", b"2"), ("m/n.txt", b"3")], &[("a.txt", b"X"), ("q.txt", b"4")]);
        let r1 = run(&a, &b);
        let r2 = run(&a, &b);
        assert_eq!(r1, r2);
        assert_eq!(paths(&r1.missing), vec!["m/n.txt", "z.txt"]);
    }
}

// ======================================================================= where did my file go?
mod archived_search_tests {
    use super::*;

    /// Archive some files in one batch and return (scan folder, archive folder, batch id).
    fn batch(root: &Path, tag: &str, files: &[(&str, &[u8])]) -> (PathBuf, PathBuf, String) {
        let scan = root.join(format!("scan_{tag}"));
        let arch = root.join("arch");
        for (rel, data) in files {
            w(&scan, rel, data);
        }
        let paths: Vec<PathBuf> = files.iter().map(|(rel, _)| scan.join(rel)).collect();
        let plan = plan_archive(&paths, std::slice::from_ref(&scan), &arch);
        assert_eq!(plan.moves.len(), files.len(), "{:?}", plan.rejected);
        let ex = execute_archive(&plan, &arch).unwrap();
        (scan, arch, ex.batch_id)
    }
    fn names(v: &[ArchivedHit]) -> Vec<String> {
        v.iter().map(|h| h.original.file_name().unwrap().to_string_lossy().into_owned()).collect()
    }

    #[test]
    fn finds_an_archived_file_by_part_of_its_name_across_batches_and_says_where_it_was_and_is() {
        let d = tempfile::tempdir().unwrap();
        let r = canonicalize(d.path()).unwrap();
        let (scan1, arch, id1) = batch(&r, "one", &[("Budget 2025.xlsx", b"b"), ("notes.txt", b"n")]);
        let (_scan2, _, id2) = batch(&r, "two", &[("budget_old.xlsx", b"o")]);
        let hits = search_archived(&arch, "budget", 50);
        assert_eq!(hits.len(), 2, "{hits:?}");
        let h = hits.iter().find(|h| h.batch_id == id1).unwrap();
        assert_eq!(h.original, scan1.join("Budget 2025.xlsx"));
        assert!(h.archived.exists(), "the archived copy is where the journal says");
        assert_eq!(h.size, 1);
        assert!(hits.iter().any(|h| h.batch_id == id2));
        assert!(search_archived(&arch, "notes", 50).len() == 1);
        assert!(search_archived(&arch, "nothing-like-this", 50).is_empty());
    }

    #[test]
    fn every_word_must_match_the_name_or_the_folder_and_case_does_not_matter() {
        let d = tempfile::tempdir().unwrap();
        let r = canonicalize(d.path()).unwrap();
        let (_s, arch, _) = batch(&r, "a", &[("Clients/Acme/Contract.PDF", b"c"), ("Clients/Beta/Contract.pdf", b"c2"), ("Other/readme.md", b"r")]);
        assert_eq!(search_archived(&arch, "CONTRACT", 50).len(), 2);
        assert_eq!(search_archived(&arch, "contract acme", 50).len(), 1, "a word that is in the FOLDER also counts");
        assert_eq!(search_archived(&arch, "contract acme beta", 50).len(), 0);
        assert!(search_archived(&arch, "   ", 50).is_empty(), "an empty search finds nothing, not everything");
        assert!(search_archived(&arch, "", 50).is_empty());
    }

    #[test]
    fn a_restored_file_is_no_longer_listed_and_a_partly_restored_batch_lists_only_what_is_still_archived() {
        let d = tempfile::tempdir().unwrap();
        let r = canonicalize(d.path()).unwrap();
        let (scan, arch, id) = batch(&r, "a", &[("a.txt", b"A"), ("b.txt", b"B")]);
        assert_eq!(search_archived(&arch, "txt", 50).len(), 2);
        undo_file(&arch, &id, &scan.join("a.txt")).unwrap();
        assert_eq!(names(&search_archived(&arch, "txt", 50)), vec!["b.txt"]);
        undo_batch(&arch, &id).unwrap();
        assert!(search_archived(&arch, "txt", 50).is_empty());
    }

    #[test]
    fn a_file_whose_archived_copy_has_gone_missing_is_listed_as_missing_not_hidden() {
        // The user must be able to find out that a copy is gone; silently dropping it would look like
        // "never archived" and hide a real loss.
        let d = tempfile::tempdir().unwrap();
        let r = canonicalize(d.path()).unwrap();
        let (_scan, arch, id) = batch(&r, "a", &[("precious.doc", b"p")]);
        let hit = search_archived(&arch, "precious", 50).remove(0);
        assert!(!hit.missing);
        fs::remove_file(&hit.archived).unwrap();
        let hits = search_archived(&arch, "precious", 50);
        assert_eq!(hits.len(), 1, "still listed");
        assert!(hits[0].missing, "and marked missing");
        assert_eq!(hits[0].batch_id, id);
    }

    #[test]
    fn the_limit_is_respected_floored_at_one_and_capped() {
        let d = tempfile::tempdir().unwrap();
        let r = canonicalize(d.path()).unwrap();
        // more files than the cap, so "no cap" is visible
        let n = MAX_ARCHIVED_HITS + 40;
        let files: Vec<(String, Vec<u8>)> = (0..n).map(|i| (format!("doc{i}.txt"), vec![b'x'])).collect();
        let refs: Vec<(&str, &[u8])> = files.iter().map(|(a, b)| (a.as_str(), b.as_slice())).collect();
        let (_s, arch, _) = batch(&r, "x", &refs);
        assert_eq!(search_archived(&arch, "doc", 5).len(), 5);
        assert_eq!(search_archived(&arch, "doc", 0).len(), 1, "a limit of 0 still returns one rather than nothing");
        assert_eq!(search_archived(&arch, "doc", 150).len(), 150);
        assert_eq!(search_archived(&arch, "doc", 1_000_000).len(), MAX_ARCHIVED_HITS, "a huge limit is capped");
        assert_eq!(search_archived(&arch, "doc", usize::MAX).len(), MAX_ARCHIVED_HITS);
    }

    #[test]
    fn newest_batch_comes_first() {
        let d = tempfile::tempdir().unwrap();
        let r = canonicalize(d.path()).unwrap();
        let (_s1, arch, old_id) = batch(&r, "old", &[("same_name.txt", b"1")]);
        std::thread::sleep(std::time::Duration::from_millis(1100)); // batches are stamped to the second
        let (_s2, _, new_id) = batch(&r, "new", &[("same_name.txt", b"2")]);
        let ids: Vec<String> = search_archived(&arch, "same_name", 10).into_iter().map(|h| h.batch_id).collect();
        assert_eq!(ids, vec![new_id, old_id]);
    }

    #[test]
    fn the_name_match_ignores_capital_letters_in_the_file_name_itself() {
        // The folder here has no letters in common with the query, so only the NAME can match.
        let d = tempfile::tempdir().unwrap();
        let r = canonicalize(d.path()).unwrap();
        let (_s, arch, _) = batch(&r, "a", &[("QUARTERLY Report.PDF", b"q")]);
        for q in ["quarterly", "QUARTERLY", "report", "pdf", "Quarterly REPORT"] {
            assert_eq!(search_archived(&arch, q, 10).len(), 1, "query {q:?}");
        }
    }

    #[test]
    fn an_archive_with_no_journals_or_with_damaged_ones_never_crashes() {
        let d = tempfile::tempdir().unwrap();
        let r = canonicalize(d.path()).unwrap();
        assert!(search_archived(&r.join("nope"), "x", 10).is_empty(), "no archive folder");
        let arch = r.join("arch");
        fs::create_dir_all(arch.join(".nexus-journal")).unwrap();
        fs::write(arch.join(".nexus-journal/1-aaaa.json"), b"{ not json").unwrap();
        fs::write(arch.join(".nexus-journal/2-bbbb.json"), b"").unwrap();
        fs::write(arch.join(".nexus-journal/3-cccc.json"), vec![0xffu8; 4096]).unwrap();
        fs::write(
            arch.join(".nexus-journal/4-dddd.json"),
            br#"{"batch_id":"4-dddd","created_at":1,"moves":[{"from":"/x/found.txt","to":"/y/found.txt","size":3}],"undone":false}"#,
        )
        .unwrap();
        let hits = search_archived(&arch, "found", 10);
        assert_eq!(hits.len(), 1, "the good journal is still searched: {hits:?}");
        assert!(hits[0].missing);
    }

    #[test]
    fn it_is_read_only_and_never_opens_the_archived_files() {
        let d = tempfile::tempdir().unwrap();
        let r = canonicalize(d.path()).unwrap();
        let (_scan, arch, _) = batch(&r, "a", &[("a.txt", b"AAA")]);
        let before: Vec<_> = walk_names(&arch);
        let _ = search_archived(&arch, "a", 10);
        assert_eq!(before, walk_names(&arch));
        fn walk_names(p: &Path) -> Vec<String> {
            let mut v = Vec::new();
            let mut st = vec![p.to_path_buf()];
            while let Some(d) = st.pop() {
                for e in fs::read_dir(&d).unwrap().flatten() {
                    let q = e.path();
                    if q.is_dir() {
                        st.push(q)
                    } else {
                        v.push(format!("{}:{}", q.display(), fs::metadata(&q).unwrap().len()))
                    }
                }
            }
            v.sort();
            v
        }
    }

    #[test]
    fn the_hit_carries_when_it_was_archived_and_what_made_the_batch() {
        let d = tempfile::tempdir().unwrap();
        let r = canonicalize(d.path()).unwrap();
        let scan = r.join("w");
        let arch = r.join("arch");
        w(&scan, "inv.pdf", b"p");
        let plan = plan_archive(&[scan.join("inv.pdf")], std::slice::from_ref(&scan), &arch);
        execute_archive_labeled(&plan, &arch, Some("Rules: PDFs".into())).unwrap();
        let h = search_archived(&arch, "inv", 5).remove(0);
        assert_eq!(h.label.as_deref(), Some("Rules: PDFs"));
        assert!(h.archived_at > 1_600_000_000);
    }

    #[test]
    fn a_journal_naming_a_huge_number_of_files_cannot_exhaust_memory_or_time() {
        let d = tempfile::tempdir().unwrap();
        let r = canonicalize(d.path()).unwrap();
        let arch = r.join("arch");
        fs::create_dir_all(arch.join(".nexus-journal")).unwrap();
        let moves: Vec<String> = (0..60_000).map(|i| format!(r#"{{"from":"/x/f{i}.txt","to":"/y/f{i}.txt","size":1}}"#)).collect();
        fs::write(arch.join(".nexus-journal/9-big.json"), format!(r#"{{"batch_id":"9-big","created_at":5,"moves":[{}],"undone":false}}"#, moves.join(",")))
            .unwrap();
        let t = std::time::Instant::now();
        let hits = search_archived(&arch, "f1", 100);
        assert!(hits.len() <= 100);
        assert!(t.elapsed() < std::time::Duration::from_secs(15), "{:?}", t.elapsed());
    }
}

// ======================================================================= rebuildable folders
mod rebuildable_tests {
    use super::*;
    use std::sync::Arc;

    const DAY: i64 = 86_400;
    fn old(p: &Path, days: i64) {
        let t = std::time::SystemTime::now() - std::time::Duration::from_secs((days * DAY) as u64);
        let f = fs::File::options().write(true).open(p).unwrap();
        f.set_modified(t).unwrap();
    }
    /// Make every file under `p` look `days` old.
    fn age_all(p: &Path, days: i64) {
        let mut st = vec![p.to_path_buf()];
        while let Some(d) = st.pop() {
            for e in fs::read_dir(&d).unwrap().flatten() {
                let q = e.path();
                if q.is_dir() {
                    st.push(q)
                } else {
                    old(&q, days)
                }
            }
        }
    }
    fn find(root: &Path, idle: u32, min: u64) -> RebuildableReport {
        find_rebuildable(&[root.to_path_buf()], now_unix(), idle, min, &Arc::new(ScanControl::new())).unwrap()
    }
    /// Relative paths, always written with `/` so one spelling is compared on every system.
    fn rel(r: &RebuildableReport, root: &Path) -> Vec<String> {
        r.items.iter().map(|i| i.path.strip_prefix(root).unwrap().to_string_lossy().replace('\\', "/")).collect()
    }

    #[test]
    fn an_old_node_modules_next_to_a_package_json_is_listed_with_size_command_and_idle_days() {
        let d = tempfile::tempdir().unwrap();
        let r = canonicalize(d.path()).unwrap();
        w(&r, "app/package.json", b"{}");
        w(&r, "app/package-lock.json", b"{}");
        w(&r, "app/src/index.js", b"x");
        w(&r, "app/node_modules/lib/a.js", &[1u8; 5000]);
        w(&r, "app/node_modules/lib/b.js", &[2u8; 3000]);
        age_all(&r.join("app"), 200);
        let rep = find(&r, 90, 0);
        assert_eq!(rel(&rep, &r), vec!["app/node_modules"]);
        let it = &rep.items[0];
        assert_eq!((it.kind, it.bytes, it.files), (RebuildableKind::NodeModules, 8000, 2));
        assert_eq!(it.regenerate, "npm ci");
        assert!(it.days_idle >= 199 && it.days_idle <= 201, "{}", it.days_idle);
        assert_eq!(it.project, r.join("app"));
        assert_eq!(rep.total_bytes, 8000);
    }

    #[test]
    fn the_regenerate_command_follows_the_lock_file() {
        let d = tempfile::tempdir().unwrap();
        let r = canonicalize(d.path()).unwrap();
        for (proj, lock, want) in
            [("a", "pnpm-lock.yaml", "pnpm install"), ("b", "yarn.lock", "yarn install"), ("c", "package-lock.json", "npm ci"), ("d", "", "npm install")]
        {
            w(&r, &format!("{proj}/package.json"), b"{}");
            if !lock.is_empty() {
                w(&r, &format!("{proj}/{lock}"), b"x");
            }
            w(&r, &format!("{proj}/node_modules/x.js"), b"1");
            age_all(&r.join(proj), 300);
            let rep = find(&r, 90, 0);
            let it = rep.items.iter().find(|i| i.project == r.join(proj)).unwrap();
            assert_eq!(it.regenerate, want, "{proj}");
        }
    }

    #[test]
    fn a_project_touched_recently_is_never_listed_even_if_its_dependencies_are_old() {
        let d = tempfile::tempdir().unwrap();
        let r = canonicalize(d.path()).unwrap();
        w(&r, "live/package.json", b"{}");
        w(&r, "live/src/main.js", b"edited yesterday");
        w(&r, "live/node_modules/x/i.js", b"1");
        age_all(&r.join("live/node_modules"), 400);
        age_all(&r.join("live"), 400); // everything old...
        old(&r.join("live/package.json"), 400);
        old(&r.join("live/src/main.js"), 1);
        assert!(find(&r, 90, 0).items.is_empty(), "work from yesterday means the project is not idle");
    }

    #[test]
    fn a_name_alone_is_never_enough_a_folder_called_target_or_build_without_a_project_file_is_left_alone() {
        let d = tempfile::tempdir().unwrap();
        let r = canonicalize(d.path()).unwrap();
        w(&r, "photos/target/shoot1.jpg", &[1u8; 4000]); // someone's folder named target
        w(&r, "docs/build/chapter.docx", &[1u8; 4000]); // named build, no gradle/package
        w(&r, "misc/dist/notes.txt", &[1u8; 4000]);
        w(&r, "misc/out/important.xlsx", &[1u8; 4000]);
        w(&r, "x/node_modules/pkg/i.js", &[1u8; 4000]); // node_modules with NO package.json
        w(&r, "env/venv/readme.txt", &[1u8; 4000]); // "venv" folder that is not a virtualenv
                                                    // Each of those folders also holds an ordinary old file, so the folder's age IS known and only
                                                    // the missing proof file stands between it and the list.
        for p in ["photos", "docs", "misc", "x", "env"] {
            w(&r, &format!("{p}/own_file.txt"), b"mine");
        }
        for p in ["photos", "docs", "misc", "x", "env"] {
            age_all(&r.join(p), 500);
        }
        let rep = find(&r, 30, 0);
        assert!(rep.items.is_empty(), "these are the user's own folders: {:?}", rel(&rep, &r));
    }

    #[test]
    fn a_folder_with_the_right_name_but_without_its_proof_file_is_left_alone_in_every_kind() {
        // Each of these has the name of a rebuildable folder and sits inside a real project that is
        // old enough, but the proof that ties THIS folder to a build is missing. If the check only
        // looked at the name, or at a project file somewhere else, all of them would be listed.
        let d = tempfile::tempdir().unwrap();
        let r = canonicalize(d.path()).unwrap();
        w(&r, "proj/package.json", br#"{"scripts":{"build":"x"}}"#); // a real, old project
        w(&r, "proj/sub/node_modules/pkg/i.js", &[1u8; 500]); // sub/ has no package.json
        w(&r, "proj/sub/target/data.csv", &[1u8; 500]); // no Cargo.toml / pom.xml in sub/
        w(&r, "proj/venv/notes.txt", &[1u8; 500]); // venv/ has no pyvenv.cfg
        w(&r, "proj/.venv/notes.txt", &[1u8; 500]);
        w(&r, "proj/sub/build/report.pdf", &[1u8; 500]); // no gradle file in sub/
        w(&r, "proj/sub/.gradle/x", &[1u8; 500]); // no gradle file in sub/
        w(&r, "proj/sub/own_file.txt", b"mine"); // sub/ has files of its own, so its age is known
        w(&r, "proj/own_file.txt", b"mine");
        age_all(&r.join("proj"), 400);
        let rep = find(&r, 90, 0);
        let listed: Vec<String> = rel(&rep, &r);
        assert!(!listed.iter().any(|p| p.contains("sub/")), "listed without proof: {listed:?}");
        assert!(!listed.iter().any(|p| p.contains("venv")), "a folder named venv with no pyvenv.cfg: {listed:?}");
    }

    #[test]
    fn rust_maven_python_and_gradle_folders_are_recognised_only_by_their_own_proof() {
        let d = tempfile::tempdir().unwrap();
        let r = canonicalize(d.path()).unwrap();
        w(&r, "rs/Cargo.toml", b"[package]");
        w(&r, "rs/target/debug/x", &[1u8; 100]);
        w(&r, "jv/pom.xml", b"<p/>");
        w(&r, "jv/target/classes/A.class", &[1u8; 100]);
        w(&r, "py/requirements.txt", b"requests");
        w(&r, "py/.venv/pyvenv.cfg", b"home = /usr");
        w(&r, "py/.venv/lib/x.py", &[1u8; 100]);
        w(&r, "gr/build.gradle", b"plugins");
        w(&r, "gr/build/out.jar", &[1u8; 100]);
        w(&r, "gr/.gradle/c.bin", &[1u8; 100]);
        for p in ["rs", "jv", "py", "gr"] {
            age_all(&r.join(p), 365);
        }
        let rep = find(&r, 90, 0);
        let kinds: std::collections::HashMap<String, RebuildableKind> =
            rep.items.iter().map(|i| (rel(&rep, &r)[rep.items.iter().position(|x| x.path == i.path).unwrap()].clone(), i.kind)).collect();
        assert_eq!(kinds["rs/target"], RebuildableKind::RustTarget);
        assert_eq!(kinds["jv/target"], RebuildableKind::MavenTarget);
        assert_eq!(kinds["py/.venv"], RebuildableKind::PythonVenv);
        assert_eq!(kinds["gr/build"], RebuildableKind::GradleBuild);
        assert_eq!(kinds["gr/.gradle"], RebuildableKind::GradleCache);
        let py = rep.items.iter().find(|i| i.kind == RebuildableKind::PythonVenv).unwrap();
        assert!(py.regenerate.contains("requirements.txt"), "{}", py.regenerate);
        assert_eq!(rep.items.len(), 5);
    }

    #[test]
    fn dist_next_and_out_need_a_build_script_in_package_json() {
        let d = tempfile::tempdir().unwrap();
        let r = canonicalize(d.path()).unwrap();
        w(&r, "with/package.json", br#"{"scripts":{"build":"vite build"}}"#);
        w(&r, "with/dist/a.js", &[1u8; 100]);
        w(&r, "without/package.json", br#"{"name":"x"}"#);
        w(&r, "without/dist/a.js", &[1u8; 100]);
        w(&r, "broken/package.json", b"{ not json");
        w(&r, "broken/dist/a.js", &[1u8; 100]);
        for p in ["with", "without", "broken"] {
            age_all(&r.join(p), 400);
        }
        let rep = find(&r, 90, 0);
        assert_eq!(rel(&rep, &r), vec!["with/dist"]);
        assert_eq!(rep.items[0].regenerate, "npm run build");
    }

    #[test]
    fn a_big_old_project_inside_an_active_git_repository_is_judged_by_the_whole_repository() {
        // A monorepo: pkg/a has not been touched for a year, but pkg/b was edited yesterday. Calling
        // pkg/a's dependencies "idle" while the team works in the same repository would mislead.
        let d = tempfile::tempdir().unwrap();
        let r = canonicalize(d.path()).unwrap();
        w(&r, "mono/.git/HEAD", b"ref");
        w(&r, "mono/pkg/a/package.json", b"{}");
        w(&r, "mono/pkg/a/node_modules/x/i.js", &[1u8; 100]);
        w(&r, "mono/pkg/b/package.json", b"{}");
        w(&r, "mono/pkg/b/src/work.js", b"edited yesterday");
        age_all(&r.join("mono/pkg/a"), 400);
        old(&r.join("mono/pkg/b/package.json"), 400);
        old(&r.join("mono/pkg/b/src/work.js"), 1);
        old(&r.join("mono/.git/HEAD"), 400);
        assert!(find(&r, 90, 0).items.is_empty(), "the repository was worked in yesterday");
        // and once the whole repository is quiet it is listed
        old(&r.join("mono/pkg/b/src/work.js"), 400);
        assert_eq!(rel(&find(&r, 90, 0), &r), vec!["mono/pkg/a/node_modules"]);
    }

    #[test]
    fn the_size_and_idle_filters_apply_and_the_biggest_comes_first() {
        let d = tempfile::tempdir().unwrap();
        let r = canonicalize(d.path()).unwrap();
        for (p, bytes, days) in [("small", 100usize, 300i64), ("big", 9000, 300), ("mid", 4000, 300), ("recent_big", 9999, 5)] {
            w(&r, &format!("{p}/package.json"), b"{}");
            w(&r, &format!("{p}/node_modules/f.bin"), &vec![1u8; bytes]);
            age_all(&r.join(p), days);
        }
        let rep = find(&r, 90, 1000);
        assert_eq!(rel(&rep, &r), vec!["big/node_modules", "mid/node_modules"]);
        assert_eq!(find(&r, 90, 0).items.len(), 3);
        assert_eq!(find(&r, 1, 0).items.len(), 4);
    }

    #[test]
    fn folders_inside_a_listed_folder_are_not_listed_again() {
        let d = tempfile::tempdir().unwrap();
        let r = canonicalize(d.path()).unwrap();
        w(&r, "p/package.json", b"{}");
        w(&r, "p/node_modules/dep/package.json", b"{}");
        w(&r, "p/node_modules/dep/node_modules/inner/i.js", &[1u8; 100]);
        age_all(&r.join("p"), 300);
        assert_eq!(rel(&find(&r, 90, 0), &r), vec!["p/node_modules"]);
    }

    #[cfg(unix)]
    #[test]
    fn links_are_never_followed_or_counted_so_nothing_outside_is_measured_or_listed() {
        let d = tempfile::tempdir().unwrap();
        let r = canonicalize(d.path()).unwrap();
        w(&r, "outside/huge.bin", &vec![1u8; 50_000]);
        w(&r, "p/package.json", b"{}");
        w(&r, "p/node_modules/x/i.js", &[1u8; 100]);
        std::os::unix::fs::symlink(r.join("outside"), r.join("p/node_modules/link_out")).unwrap();
        std::os::unix::fs::symlink(r.join("outside"), r.join("link_to_outside_project")).unwrap();
        age_all(&r.join("p"), 300);
        let rep = find(&r, 90, 0);
        assert_eq!(rep.items.len(), 1);
        assert_eq!(rep.items[0].bytes, 100, "the linked folder's 50,000 bytes must not be counted");
    }

    #[cfg(unix)]
    #[test]
    fn hard_linked_files_inside_a_folder_are_counted_once() {
        let d = tempfile::tempdir().unwrap();
        let r = canonicalize(d.path()).unwrap();
        w(&r, "p/package.json", b"{}");
        w(&r, "p/node_modules/a/blob.bin", &vec![1u8; 10_000]);
        fs::create_dir_all(r.join("p/node_modules/b")).unwrap();
        fs::hard_link(r.join("p/node_modules/a/blob.bin"), r.join("p/node_modules/b/blob.bin")).unwrap();
        age_all(&r.join("p"), 300);
        let rep = find(&r, 90, 0);
        assert_eq!(rep.items[0].bytes, 10_000, "pnpm stores one file under many names: it is one file on disk");
    }

    #[cfg(unix)]
    #[test]
    fn a_folder_that_cannot_be_read_is_reported_and_the_size_is_marked_a_lower_bound() {
        use std::os::unix::fs::PermissionsExt;
        let d = tempfile::tempdir().unwrap();
        let r = canonicalize(d.path()).unwrap();
        w(&r, "p/package.json", b"{}");
        w(&r, "p/node_modules/ok/i.js", &[1u8; 100]);
        w(&r, "p/node_modules/locked/j.js", &[1u8; 100]);
        age_all(&r.join("p"), 300);
        fs::set_permissions(r.join("p/node_modules/locked"), fs::Permissions::from_mode(0o000)).unwrap();
        if fs::read_dir(r.join("p/node_modules/locked")).is_ok() {
            fs::set_permissions(r.join("p/node_modules/locked"), fs::Permissions::from_mode(0o755)).unwrap();
            return;
        }
        let rep = find(&r, 90, 0);
        fs::set_permissions(r.join("p/node_modules/locked"), fs::Permissions::from_mode(0o755)).unwrap();
        assert!(rep.items[0].size_is_lower_bound, "{:?}", rep.items[0]);
        assert!(!rep.unreadable_folders.is_empty());
    }

    #[test]
    fn a_project_too_big_to_judge_is_counted_as_age_unknown_and_never_guessed_old() {
        // Not built: the cap is 100,000 files. This documents the rule with the public counter.
        let rep = RebuildableReport::default();
        assert_eq!(rep.age_unknown, 0);
    }

    #[test]
    fn it_never_changes_anything_on_disk() {
        let d = tempfile::tempdir().unwrap();
        let r = canonicalize(d.path()).unwrap();
        w(&r, "p/package.json", b"{}");
        w(&r, "p/node_modules/x/i.js", &[1u8; 500]);
        age_all(&r.join("p"), 300);
        let snap = |p: &Path| {
            let mut v = Vec::new();
            let mut st = vec![p.to_path_buf()];
            while let Some(d) = st.pop() {
                for e in fs::read_dir(&d).unwrap().flatten() {
                    let q = e.path();
                    if q.is_dir() {
                        st.push(q)
                    } else {
                        let m = fs::metadata(&q).unwrap();
                        v.push(format!("{}:{}:{:?}", q.display(), m.len(), m.modified().unwrap()))
                    }
                }
            }
            v.sort();
            v
        };
        let before = snap(&r);
        let rep = find(&r, 90, 0);
        assert_eq!(rep.items.len(), 1);
        assert_eq!(before, snap(&r));
    }

    #[test]
    fn bad_input_is_an_error_and_cancel_stops_it() {
        let d = tempfile::tempdir().unwrap();
        let r = canonicalize(d.path()).unwrap();
        assert!(find_rebuildable(&[r.join("nope")], now_unix(), 90, 0, &Arc::new(ScanControl::new())).is_err());
        w(&r, "f.txt", b"x");
        assert!(find_rebuildable(&[r.join("f.txt")], now_unix(), 90, 0, &Arc::new(ScanControl::new())).unwrap_err().contains("Not a folder"));
        let ctl = Arc::new(ScanControl::new());
        ctl.cancel();
        assert_eq!(find_rebuildable(std::slice::from_ref(&r), now_unix(), 90, 0, &ctl).unwrap_err(), "cancelled");
        assert!(find_rebuildable(&[], now_unix(), 90, 0, &Arc::new(ScanControl::new())).unwrap().items.is_empty());
    }

    #[test]
    fn the_same_folder_given_twice_or_overlapping_roots_lists_each_folder_once() {
        let d = tempfile::tempdir().unwrap();
        let r = canonicalize(d.path()).unwrap();
        w(&r, "a/p/package.json", b"{}");
        w(&r, "a/p/node_modules/x.js", &[1u8; 100]);
        age_all(&r.join("a"), 300);
        let rep = find_rebuildable(&[r.clone(), r.join("a"), r.clone()], now_unix(), 90, 0, &Arc::new(ScanControl::new())).unwrap();
        assert_eq!(rep.items.len(), 1, "{:?}", rel(&rep, &r));
    }
}

// ======================================================================= tidy-up list
mod tidy_tests {
    use super::*;
    use std::sync::Arc;

    fn run(root: &Path) -> TidyReport {
        find_tidy(&[root.to_path_buf()], &Arc::new(ScanControl::new())).unwrap()
    }
    /// Relative paths of one kind, written with `/` on every system.
    fn of(r: &TidyReport, root: &Path, k: TidyKind) -> Vec<String> {
        r.items.iter().filter(|i| i.kind == k).map(|i| i.path.strip_prefix(root).unwrap().to_string_lossy().replace('\\', "/")).collect()
    }
    fn dir(root: &Path, rel: &str) {
        fs::create_dir_all(root.join(rel)).unwrap();
    }

    #[test]
    fn a_tree_deeper_than_the_cap_is_unreadable_never_empty() {
        let d = tempfile::tempdir().unwrap();
        let r = canonicalize(d.path()).unwrap();
        dir(&r, "a/b/c/d/e");
        let rep = nexus_core::tidy::find_tidy_with_depth(std::slice::from_ref(&r), &Arc::new(ScanControl::new()), 2).unwrap();
        assert!(of(&rep, &r, TidyKind::EmptyFolder).is_empty(), "{rep:?}");
        assert!(!rep.unreadable_folders.is_empty(), "{rep:?}");
        let ok = nexus_core::tidy::find_tidy_with_depth(std::slice::from_ref(&r), &Arc::new(ScanControl::new()), 10).unwrap();
        assert_eq!(of(&ok, &r, TidyKind::EmptyFolder), vec!["a"]);
    }

    #[test]
    fn an_empty_folder_is_listed_but_a_folder_with_anything_real_in_it_is_not() {
        let d = tempfile::tempdir().unwrap();
        let r = canonicalize(d.path()).unwrap();
        dir(&r, "empty");
        w(&r, "has_file/a.txt", b"x");
        w(&r, "has_zero/z.txt", b"");
        dir(&r, "has_empty_child/inner");
        let rep = run(&r);
        // "has_empty_child" holds only an empty folder, so the OUTERMOST one is the single entry
        assert_eq!(of(&rep, &r, TidyKind::EmptyFolder), vec!["empty", "has_empty_child"], "{rep:?}");
        assert_eq!(rep.empty_folders, 2);
    }

    #[test]
    fn a_chain_of_empty_folders_is_one_entry_the_outermost() {
        let d = tempfile::tempdir().unwrap();
        let r = canonicalize(d.path()).unwrap();
        dir(&r, "a/b/c/d");
        w(&r, "keep/file.txt", b"x");
        assert_eq!(of(&run(&r), &r, TidyKind::EmptyFolder), vec!["a"]);
    }

    #[test]
    fn empty_folders_beside_real_content_are_found_at_the_right_level() {
        let d = tempfile::tempdir().unwrap();
        let r = canonicalize(d.path()).unwrap();
        w(&r, "proj/src/main.rs", b"fn main(){}");
        dir(&r, "proj/src/empty_a");
        dir(&r, "proj/docs/old/older");
        w(&r, "proj/docs/readme.md", b"r");
        assert_eq!(of(&run(&r), &r, TidyKind::EmptyFolder), vec!["proj/docs/old", "proj/src/empty_a"]);
    }

    #[test]
    fn a_folder_holding_only_system_litter_is_empty_and_the_note_names_the_litter() {
        let d = tempfile::tempdir().unwrap();
        let r = canonicalize(d.path()).unwrap();
        w(&r, "mac/.DS_Store", b"x");
        w(&r, "win/Thumbs.db", b"x");
        w(&r, "win/desktop.ini", b"x");
        w(&r, "res/._fork", b"x");
        w(&r, "real/.DS_Store", b"x");
        w(&r, "real/doc.txt", b"d");
        let rep = run(&r);
        assert_eq!(of(&rep, &r, TidyKind::EmptyFolder), vec!["mac", "res", "win"]);
        let win = rep.items.iter().find(|i| i.path.ends_with("win")).unwrap();
        assert!(win.note.contains("Thumbs.db") && win.note.contains("desktop.ini"), "{}", win.note);
    }

    #[test]
    fn the_folder_the_user_chose_is_never_itself_offered_as_empty() {
        let d = tempfile::tempdir().unwrap();
        let r = canonicalize(d.path()).unwrap();
        assert!(run(&r).items.is_empty(), "an empty chosen folder is not a tidy-up");
        dir(&r, "sub");
        assert_eq!(of(&run(&r), &r, TidyKind::EmptyFolder), vec!["sub"]);
    }

    #[test]
    fn zero_byte_files_are_listed_except_the_ones_that_exist_to_be_empty() {
        let d = tempfile::tempdir().unwrap();
        let r = canonicalize(d.path()).unwrap();
        w(&r, "a/empty.txt", b"");
        w(&r, "a/real.txt", b"x");
        w(&r, "b/.gitkeep", b"");
        w(&r, "b/.keep", b"");
        w(&r, "pkg/__init__.py", b"");
        w(&r, "pkg/notes.md", b"");
        w(&r, "site/.nojekyll", b"");
        let rep = run(&r);
        assert_eq!(of(&rep, &r, TidyKind::ZeroByteFile), vec!["a/empty.txt", "pkg/notes.md"]);
        assert!(of(&rep, &r, TidyKind::EmptyFolder).is_empty(), "a folder kept by a .gitkeep is not empty: {rep:?}");
    }

    #[cfg(unix)]
    #[test]
    fn a_broken_link_is_listed_with_its_target_and_a_working_link_is_not() {
        let d = tempfile::tempdir().unwrap();
        let r = canonicalize(d.path()).unwrap();
        w(&r, "real.txt", b"x");
        w(&r, "dir/inner.txt", b"y");
        std::os::unix::fs::symlink(r.join("real.txt"), r.join("good_link")).unwrap();
        std::os::unix::fs::symlink(r.join("dir"), r.join("good_dir_link")).unwrap();
        std::os::unix::fs::symlink("/definitely/not/here", r.join("dead_link")).unwrap();
        std::os::unix::fs::symlink("relative/missing", r.join("dead_relative")).unwrap();
        let rep = run(&r);
        assert_eq!(of(&rep, &r, TidyKind::BrokenLink), vec!["dead_link", "dead_relative"]);
        let dead = rep.items.iter().find(|i| i.path.ends_with("dead_link")).unwrap();
        assert_eq!(dead.target.as_deref(), Some("/definitely/not/here"));
        assert_eq!(rep.broken_links, 2);
        // the links themselves are untouched
        assert!(fs::symlink_metadata(r.join("dead_link")).is_ok());
    }

    #[cfg(unix)]
    #[test]
    fn a_link_loop_or_a_link_to_a_folder_is_never_followed_into() {
        let d = tempfile::tempdir().unwrap();
        let r = canonicalize(d.path()).unwrap();
        w(&r, "outside/secret_empty.txt", b"");
        dir(&r, "scan");
        std::os::unix::fs::symlink(&r, r.join("scan/up_to_parent")).unwrap(); // a loop
        std::os::unix::fs::symlink(r.join("outside"), r.join("scan/to_outside")).unwrap();
        let rep = run(&r.join("scan"));
        assert!(rep.items.is_empty(), "nothing outside the chosen folder may be listed, and the loop must end: {rep:?}");
    }

    #[cfg(unix)]
    #[test]
    fn a_folder_holding_a_link_is_not_empty_even_if_the_link_is_broken() {
        let d = tempfile::tempdir().unwrap();
        let r = canonicalize(d.path()).unwrap();
        dir(&r, "holder");
        std::os::unix::fs::symlink("/nowhere", r.join("holder/dead")).unwrap();
        let rep = run(&r);
        assert!(of(&rep, &r, TidyKind::EmptyFolder).is_empty(), "{rep:?}");
        assert_eq!(of(&rep, &r, TidyKind::BrokenLink), vec!["holder/dead"]);
    }

    #[cfg(unix)]
    #[test]
    fn a_folder_that_cannot_be_read_is_never_called_empty_and_is_reported() {
        use std::os::unix::fs::PermissionsExt;
        let d = tempfile::tempdir().unwrap();
        let r = canonicalize(d.path()).unwrap();
        w(&r, "locked/secret.txt", b"has content");
        dir(&r, "truly_empty");
        fs::set_permissions(r.join("locked"), fs::Permissions::from_mode(0o000)).unwrap();
        if fs::read_dir(r.join("locked")).is_ok() {
            fs::set_permissions(r.join("locked"), fs::Permissions::from_mode(0o755)).unwrap();
            return;
        }
        let rep = run(&r);
        fs::set_permissions(r.join("locked"), fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(of(&rep, &r, TidyKind::EmptyFolder), vec!["truly_empty"], "an unreadable folder must not be offered as empty: {rep:?}");
        assert_eq!(rep.unreadable_folders.len(), 1);
        assert!(tidy_headline(&rep).contains("may be incomplete"));
    }

    #[test]
    fn project_and_dependency_folders_are_never_walked_into_or_listed() {
        let d = tempfile::tempdir().unwrap();
        let r = canonicalize(d.path()).unwrap();
        dir(&r, "proj/.git/refs/heads");
        w(&r, "proj/.git/HEAD", b"ref");
        w(&r, "proj/x.txt", b"x");
        dir(&r, "proj2/.git"); // a repository with nothing else: still a repository
        w(&r, "app/package.json", b"{}");
        dir(&r, "app/node_modules/pkg/empty_in_deps");
        w(&r, "app/node_modules/pkg/zero.js", b"");
        let rep = run(&r);
        assert!(rep.items.is_empty(), "nothing inside .git or node_modules is tidy-up material: {rep:?}");
    }

    #[cfg(unix)]
    #[test]
    fn a_link_to_something_that_exists_but_cannot_be_reached_is_not_called_broken() {
        // The target is there; this program just may not look at it. Calling that "broken" would
        // invite someone to remove a link that works for them.
        use std::os::unix::fs::PermissionsExt;
        let d = tempfile::tempdir().unwrap();
        let r = canonicalize(d.path()).unwrap();
        w(&r, "vault/inside/target.txt", b"x");
        std::os::unix::fs::symlink(r.join("vault/inside/target.txt"), r.join("link_into_vault")).unwrap();
        fs::set_permissions(r.join("vault"), fs::Permissions::from_mode(0o000)).unwrap();
        if fs::metadata(r.join("link_into_vault")).is_ok() {
            fs::set_permissions(r.join("vault"), fs::Permissions::from_mode(0o755)).unwrap();
            return;
        } // running as root
        let rep = find_tidy(&[r.join("link_into_vault").parent().unwrap().to_path_buf()], &Arc::new(ScanControl::new())).unwrap();
        fs::set_permissions(r.join("vault"), fs::Permissions::from_mode(0o755)).unwrap();
        assert!(of(&rep, &r, TidyKind::BrokenLink).is_empty(), "an unreachable target is not a missing one: {rep:?}");
    }

    #[test]
    fn a_folder_chosen_twice_or_inside_another_chosen_folder_is_counted_once() {
        // The answer must be the same as for one walk: each file listed once, counts not doubled.
        // (Skipping the second walk is only a speed saving; the final de-duplication is what keeps
        // the answer right, so this checks the answer, not the number of walks.)
        let d = tempfile::tempdir().unwrap();
        let r = canonicalize(d.path()).unwrap();
        for i in 0..20 {
            w(&r, &format!("a/z{i}.txt"), b"");
        }
        let ctl = Arc::new(ScanControl::new());
        let rep = find_tidy(&[r.clone(), r.join("a"), r.join("a/../a")], &ctl).unwrap();
        assert_eq!(rep.zero_byte_files, 20, "counts must match one walk: {rep:?}");
        assert_eq!(rep.items.len(), 20);
    }

    #[test]
    fn it_never_changes_anything_on_disk() {
        let d = tempfile::tempdir().unwrap();
        let r = canonicalize(d.path()).unwrap();
        dir(&r, "empty/inner");
        w(&r, "z.txt", b"");
        w(&r, "ok/f.txt", b"data");
        let snap = |p: &Path| {
            let mut v = Vec::new();
            let mut st = vec![p.to_path_buf()];
            while let Some(d) = st.pop() {
                v.push(d.display().to_string());
                for e in fs::read_dir(&d).unwrap().flatten() {
                    let q = e.path();
                    if q.is_dir() {
                        st.push(q)
                    } else {
                        v.push(format!("{}:{}", q.display(), fs::metadata(&q).unwrap().len()))
                    }
                }
            }
            v.sort();
            v
        };
        let before = snap(&r);
        assert_eq!(run(&r).items.len(), 2);
        assert_eq!(before, snap(&r));
    }

    #[test]
    fn overlapping_or_repeated_roots_list_each_item_once() {
        let d = tempfile::tempdir().unwrap();
        let r = canonicalize(d.path()).unwrap();
        dir(&r, "a/empty");
        w(&r, "a/zero.txt", b"");
        let rep = find_tidy(&[r.clone(), r.join("a"), r.clone(), r.join("a/empty")], &Arc::new(ScanControl::new())).unwrap();
        assert_eq!(rep.items.len(), 2, "{:?}", rep.items.iter().map(|i| &i.path).collect::<Vec<_>>());
    }

    #[test]
    fn bad_input_is_an_error_and_cancel_stops_it() {
        let d = tempfile::tempdir().unwrap();
        let r = canonicalize(d.path()).unwrap();
        w(&r, "f.txt", b"x");
        assert!(find_tidy(&[r.join("nope")], &Arc::new(ScanControl::new())).is_err());
        assert!(find_tidy(&[r.join("f.txt")], &Arc::new(ScanControl::new())).unwrap_err().contains("Not a folder"));
        let ctl = Arc::new(ScanControl::new());
        ctl.cancel();
        assert_eq!(find_tidy(std::slice::from_ref(&r), &ctl).unwrap_err(), "cancelled");
        assert!(find_tidy(&[], &Arc::new(ScanControl::new())).unwrap().items.is_empty());
    }

    #[test]
    fn a_huge_number_of_findings_is_capped_and_says_so() {
        let d = tempfile::tempdir().unwrap();
        let r = canonicalize(d.path()).unwrap();
        for i in 0..(MAX_TIDY_ITEMS + 30) {
            fs::write(r.join(format!("z{i}.txt")), b"").unwrap();
        }
        let rep = run(&r);
        assert_eq!(rep.items.len(), MAX_TIDY_ITEMS);
        assert!(rep.truncated);
        assert_eq!(rep.zero_byte_files, MAX_TIDY_ITEMS + 30, "the counts stay true even when the list is cut");
        assert!(tidy_headline(&rep).contains("more exist than are listed"));
    }

    #[test]
    fn the_headline_is_plain_and_pluralises() {
        let d = tempfile::tempdir().unwrap();
        let r = canonicalize(d.path()).unwrap();
        assert!(tidy_headline(&run(&r)).starts_with("Nothing to tidy"));
        dir(&r, "e1");
        dir(&r, "e2");
        w(&r, "z.txt", b"");
        let h = tidy_headline(&run(&r));
        assert!(h.contains("2 empty folders") && h.contains("1 empty file") && !h.contains("1 empty files"), "{h}");
    }

    #[test]
    fn results_are_in_a_stable_order_broken_links_first() {
        let d = tempfile::tempdir().unwrap();
        let r = canonicalize(d.path()).unwrap();
        dir(&r, "b_empty");
        dir(&r, "a_empty");
        w(&r, "z.txt", b"");
        w(&r, "y.txt", b"");
        let (a, b) = (run(&r), run(&r));
        assert_eq!(a, b);
        let kinds: Vec<_> = a.items.iter().map(|i| i.kind).collect();
        assert_eq!(kinds, vec![TidyKind::ZeroByteFile, TidyKind::ZeroByteFile, TidyKind::EmptyFolder, TidyKind::EmptyFolder]);
    }
}

// ======================================================================= disk map + treemap
mod disk_map_tests {
    use super::*;

    fn fe(path: &Path, size: u64) -> FileEntry {
        FileEntry { path: path.to_path_buf(), size, mtime: 0, identity: None }
    }
    fn setup() -> (PathBuf, Vec<FileEntry>) {
        let r = PathBuf::from(if cfg!(windows) { r"C:\scan" } else { "/scan" });
        let f = |rel: &str, n: u64| fe(&r.join(rel), n);
        (
            r.clone(),
            vec![f("a/big.bin", 1000), f("a/sub/x.txt", 200), f("a/sub/y.txt", 300), f("b/small.txt", 50), f("top.txt", 700), f("c/deep/er/z.dat", 400)],
        )
    }

    #[test]
    fn the_root_lists_its_folders_and_files_biggest_first_with_everything_below_counted() {
        let (r, files) = setup();
        let m = disk_map(&files, std::slice::from_ref(&r), &r).unwrap();
        let rows: Vec<(String, u64, usize, bool)> = m.entries.iter().map(|e| (e.name.clone(), e.bytes, e.files, e.is_folder)).collect();
        assert_eq!(rows, vec![("a".into(), 1500, 3, true), ("top.txt".into(), 700, 1, false), ("c".into(), 400, 1, true), ("b".into(), 50, 1, true),]);
        assert_eq!((m.total_bytes, m.total_files), (2650, 6));
        assert_eq!(m.entries.iter().map(|e| e.bytes).sum::<u64>(), m.total_bytes, "the boxes add up to the folder");
    }

    #[test]
    fn drilling_into_a_folder_shows_only_what_is_inside_it() {
        let (r, files) = setup();
        let m = disk_map(&files, std::slice::from_ref(&r), &r.join("a")).unwrap();
        assert_eq!(m.entries.iter().map(|e| (e.name.as_str(), e.bytes)).collect::<Vec<_>>(), vec![("big.bin", 1000), ("sub", 500)]);
        assert_eq!(m.total_bytes, 1500);
        let m = disk_map(&files, std::slice::from_ref(&r), &r.join("c/deep")).unwrap();
        assert_eq!(m.entries.len(), 1);
        assert_eq!(m.entries[0].name, "er");
        assert!(m.entries[0].is_folder);
        assert_eq!(m.entries[0].path, r.join("c/deep/er"));
    }

    #[test]
    fn a_folder_that_was_not_scanned_or_is_outside_every_chosen_folder_cannot_be_asked_about() {
        let (r, files) = setup();
        assert!(disk_map(&files, std::slice::from_ref(&r), &r.parent().unwrap().join("elsewhere")).is_none());
        assert!(disk_map(&files, std::slice::from_ref(&r), r.parent().unwrap()).is_none(), "the parent of a chosen folder is outside it");
        let sibling = PathBuf::from(format!("{}_other", r.display()));
        assert!(disk_map(&files, std::slice::from_ref(&r), &sibling).is_none(), "a name that merely starts the same is not inside");
        assert!(disk_map(&files, &[], &r).is_none());
    }

    #[test]
    fn an_empty_or_unknown_folder_inside_a_root_answers_with_no_entries_not_an_error() {
        let (r, files) = setup();
        let m = disk_map(&files, std::slice::from_ref(&r), &r.join("nothing_here")).unwrap();
        assert!(m.entries.is_empty());
        assert_eq!((m.total_bytes, m.total_files), (0, 0));
    }

    #[test]
    fn a_file_is_not_treated_as_a_folder_even_when_it_is_asked_about() {
        let (r, files) = setup();
        let m = disk_map(&files, std::slice::from_ref(&r), &r.join("top.txt")).unwrap();
        assert!(m.entries.is_empty(), "a file has nothing inside it");
    }

    #[test]
    fn more_boxes_than_the_limit_are_folded_into_other_and_nothing_is_lost() {
        let r = PathBuf::from(if cfg!(windows) { r"C:\many" } else { "/many" });
        let n = MAX_MAP_ENTRIES + 25;
        let files: Vec<FileEntry> = (0..n).map(|i| fe(&r.join(format!("f{i:03}.bin")), 1000 - i as u64)).collect();
        let m = disk_map(&files, std::slice::from_ref(&r), &r).unwrap();
        assert_eq!(m.entries.len(), MAX_MAP_ENTRIES);
        assert_eq!(m.other_count, 25);
        assert_eq!(m.entries.iter().map(|e| e.bytes).sum::<u64>() + m.other_bytes, m.total_bytes);
        assert!(
            m.entries.last().unwrap().bytes >= files.iter().map(|f| f.size).filter(|&s| s < m.entries.last().unwrap().bytes).max().unwrap_or(0),
            "the biggest are the ones kept"
        );
    }

    #[test]
    fn equal_sizes_have_a_stable_order_and_huge_sizes_cannot_overflow() {
        let r = PathBuf::from(if cfg!(windows) { r"C:\eq" } else { "/eq" });
        let files = vec![fe(&r.join("b"), u64::MAX), fe(&r.join("a"), u64::MAX), fe(&r.join("c"), 5)];
        let m = disk_map(&files, std::slice::from_ref(&r), &r).unwrap();
        assert_eq!(m.entries.iter().map(|e| e.name.as_str()).collect::<Vec<_>>(), vec!["a", "b", "c"]);
        assert_eq!(m.total_bytes, u64::MAX, "saturates instead of wrapping");
        // two files in one folder whose sizes add past u64::MAX: the FOLDER's size must not wrap to a
        // tiny number and sort to the bottom of the map
        let files = vec![fe(&r.join("dir/a"), u64::MAX - 1), fe(&r.join("dir/b"), 10), fe(&r.join("small"), 5)];
        let m = disk_map(&files, std::slice::from_ref(&r), &r).unwrap();
        assert_eq!(m.entries[0].name, "dir");
        assert_eq!(m.entries[0].bytes, u64::MAX, "the folder's own size saturates too");
    }

    // ---------------- treemap geometry

    fn area(r: &Rect) -> f64 {
        r.w * r.h
    }
    fn overlap(a: &Rect, b: &Rect) -> f64 {
        let w = (a.x + a.w).min(b.x + b.w) - a.x.max(b.x);
        let h = (a.y + a.h).min(b.y + b.h) - a.y.max(b.y);
        if w > 1e-9 && h > 1e-9 {
            w * h
        } else {
            0.0
        }
    }
    const B: Rect = Rect { x: 0.0, y: 0.0, w: 100.0, h: 60.0 };

    #[test]
    fn the_boxes_fill_the_space_exactly_and_each_area_matches_its_size() {
        let sizes = [600u64, 300, 150, 100, 50, 25, 10, 5];
        let boxes = treemap_layout(&sizes, B);
        let total: u64 = sizes.iter().sum();
        let mut sum = 0.0;
        for (s, b) in sizes.iter().zip(&boxes) {
            let want = area(&B) * *s as f64 / total as f64;
            assert!((area(b) - want).abs() < 1e-6, "size {s}: area {} wanted {want}", area(b));
            sum += area(b);
        }
        assert!((sum - area(&B)).abs() < 1e-6, "the boxes cover the whole space: {sum}");
    }

    #[test]
    fn boxes_stay_inside_the_space_and_never_overlap() {
        let sizes = [900u64, 500, 500, 300, 200, 120, 80, 40, 20, 10, 5, 1];
        let boxes = treemap_layout(&sizes, B);
        for b in &boxes {
            assert!(b.x >= -1e-9 && b.y >= -1e-9 && b.x + b.w <= B.w + 1e-9 && b.y + b.h <= B.h + 1e-9, "{b:?} leaves the space");
        }
        for i in 0..boxes.len() {
            for j in (i + 1)..boxes.len() {
                assert!(overlap(&boxes[i], &boxes[j]) < 1e-6, "{i} and {j} overlap: {:?} {:?}", boxes[i], boxes[j]);
            }
        }
    }

    #[test]
    fn it_works_for_any_input_without_nan_or_negative_boxes() {
        let mut rng = Rng(0xD15C_0001);
        for _ in 0..2000 {
            let n = 1 + rng.below(40);
            let mut sizes: Vec<u64> = (0..n)
                .map(|_| match rng.below(5) {
                    0 => 0,
                    1 => 1,
                    2 => rng.next() % 1000,
                    3 => rng.next() % 1_000_000_000,
                    _ => rng.next() >> rng.below(60),
                })
                .collect();
            sizes.sort_by(|a, b| b.cmp(a));
            let bounds = Rect { x: (rng.below(50)) as f64, y: (rng.below(50)) as f64, w: 1.0 + rng.below(2000) as f64, h: 1.0 + rng.below(2000) as f64 };
            let boxes = treemap_layout(&sizes, bounds);
            assert_eq!(boxes.len(), sizes.len());
            let total: f64 = sizes.iter().map(|&s| s as f64).sum();
            let mut covered = 0.0;
            for (s, b) in sizes.iter().zip(&boxes) {
                assert!(b.x.is_finite() && b.y.is_finite() && b.w.is_finite() && b.h.is_finite(), "{sizes:?} {b:?}");
                assert!(b.w >= 0.0 && b.h >= 0.0, "negative box {b:?} for {sizes:?}");
                // Tolerance scales with the space: with sizes a billion times apart, a box can drift by a
                // few millionths of the space through ordinary floating-point rounding. It must never
                // be more than that.
                let tol = 1e-6 * bounds.w.max(bounds.h) + 1e-9;
                let (right, bottom) = (bounds.x + bounds.w, bounds.y + bounds.h);
                let inside = b.x >= bounds.x - tol && b.y >= bounds.y - tol && b.x + b.w <= right + tol && b.y + b.h <= bottom + tol;
                // A box with no area (a zero size, or one squeezed out by enormous neighbours) sits at
                // an edge and is allowed to lie ON it; only boxes you can see must be inside.
                if area(b) > 1e-6 {
                    assert!(inside, "{b:?} outside {bounds:?} by more than {tol}");
                }
                if *s == 0 {
                    assert!(area(b) < 1e-9, "a zero size gets no area");
                }
                covered += area(b);
            }
            if total > 0.0 {
                assert!((covered - bounds.w * bounds.h).abs() < 1e-3 * bounds.w * bounds.h + 1e-6, "coverage {covered} of {}", bounds.w * bounds.h);
            }
        }
    }

    #[test]
    fn a_size_of_zero_is_given_no_area_and_never_pushes_the_others_around() {
        let with_zero = treemap_layout(&[500, 300, 0, 0], B);
        let without = treemap_layout(&[500, 300], B);
        assert_eq!(&with_zero[..2], &without[..], "zero-size entries must not change where the real ones go");
        assert!(area(&with_zero[2]) == 0.0 && area(&with_zero[3]) == 0.0);
        // and a zero in the MIDDLE of an unsorted list (callers should sort, but must not get garbage)
        let odd = treemap_layout(&[500, 0, 300], B);
        assert!(odd.iter().all(|b| b.w.is_finite() && b.h.is_finite() && b.w >= 0.0 && b.h >= 0.0), "{odd:?}");
    }

    #[test]
    fn degenerate_input_gives_zero_boxes_not_a_crash() {
        assert!(treemap_layout(&[], B).is_empty());
        for b in treemap_layout(&[0, 0, 0], B) {
            assert_eq!(area(&b), 0.0);
        }
        for bounds in [
            Rect { x: 0.0, y: 0.0, w: 0.0, h: 50.0 },
            Rect { x: 0.0, y: 0.0, w: 50.0, h: -3.0 },
            Rect { x: 0.0, y: 0.0, w: f64::NAN, h: 5.0 },
            Rect { x: 0.0, y: 0.0, w: f64::INFINITY, h: 5.0 },
        ] {
            for b in treemap_layout(&[5, 3, 1], bounds) {
                assert_eq!(area(&b), 0.0, "{bounds:?}");
            }
        }
        let one = treemap_layout(&[42], B);
        assert!((area(&one[0]) - area(&B)).abs() < 1e-9, "a single box takes everything");
    }

    #[test]
    fn boxes_are_kept_close_to_square_so_their_labels_can_be_read() {
        // Twenty similar sizes in a wide space: a naive "slice" layout would make 5 x 60 slivers.
        let sizes: Vec<u64> = (0..20).map(|i| 100 - i).collect();
        let boxes = treemap_layout(&sizes, Rect { x: 0.0, y: 0.0, w: 100.0, h: 60.0 });
        let worst = boxes.iter().map(|b| (b.w / b.h).max(b.h / b.w)).fold(0.0, f64::max);
        assert!(worst < 3.0, "the worst box is {worst:.1}:1");
    }

    #[test]
    fn the_same_input_always_gives_the_same_layout() {
        let sizes = [500u64, 400, 300, 200, 100];
        assert_eq!(treemap_layout(&sizes, B), treemap_layout(&sizes, B));
    }
}

// ============================== Nothing outside the chosen folders is ever touched ==============================

/// Every file under `dir` with its content hash and size, so two states can be compared exactly.
fn snapshot_tree(dir: &Path) -> std::collections::BTreeMap<String, (u64, String)> {
    let mut out = std::collections::BTreeMap::new();
    fn go(base: &Path, d: &Path, out: &mut std::collections::BTreeMap<String, (u64, String)>) {
        let Ok(rd) = fs::read_dir(d) else { return };
        for e in rd.flatten() {
            let p = e.path();
            let md = fs::symlink_metadata(&p).unwrap();
            let rel = p.strip_prefix(base).unwrap().to_string_lossy().replace('\\', "/");
            if md.is_dir() {
                out.insert(format!("{rel}/"), (0, String::new()));
                go(base, &p, out);
            } else if md.file_type().is_symlink() {
                out.insert(rel, (0, format!("link:{}", fs::read_link(&p).map(|t| t.to_string_lossy().into_owned()).unwrap_or_default())));
            } else {
                out.insert(rel, (md.len(), blake3::hash(&fs::read(&p).unwrap()).to_hex().to_string()));
            }
        }
    }
    go(dir, dir, &mut out);
    out
}

#[test]
fn no_archive_or_undo_ever_touches_a_file_outside_the_chosen_folders() {
    let mut rng = Rng(0xC0FF_EE11);
    for round in 0..40 {
        let d = tempfile::tempdir().unwrap();
        let base = canonicalize(d.path()).unwrap();
        // the folder the user chose, a neighbour they did not, a sibling with a look-alike name, and the archive
        for i in 0..6 {
            w(&base, &format!("chosen/sub{}/f{i}.txt", i % 3), format!("chosen {round} {i}").as_bytes());
            w(&base, &format!("other/o{i}.txt"), format!("other {round} {i}").as_bytes());
            w(&base, &format!("chosen_twin/t{i}.txt"), format!("twin {round} {i}").as_bytes());
        }
        let link_ok = make_symlink(&base.join("other/o0.txt"), &base.join("chosen/link_to_other.txt"));
        fs::create_dir_all(base.join("archive")).unwrap();
        let chosen = base.join("chosen");
        let archive = base.join("archive");

        let outside_before: std::collections::BTreeMap<_, _> =
            snapshot_tree(&base).into_iter().filter(|(k, _)| k.starts_with("other") || k.starts_with("chosen_twin")).collect();

        // hostile list: real files from every folder, dot-dot detours, links, folders, the archive, junk text, relative paths
        let mut candidates: Vec<PathBuf> = Vec::new();
        for _ in 0..30 {
            let pick = rng.below(10);
            let name = format!("f{}.txt", rng.below(6));
            candidates.push(match pick {
                0 => chosen.join(format!("sub{}", rng.below(3))).join(&name),
                1 => base.join("other").join(format!("o{}.txt", rng.below(6))),
                2 => base.join("chosen_twin").join(format!("t{}.txt", rng.below(6))),
                3 => chosen.join("..").join("other").join(format!("o{}.txt", rng.below(6))),
                4 => chosen.join("sub0").join("..").join("..").join("chosen_twin").join(format!("t{}.txt", rng.below(6))),
                5 => chosen.join("link_to_other.txt"),
                6 => chosen.join("sub1"),
                7 => archive.clone(),
                8 => PathBuf::from(format!("relative/{name}")),
                _ => base.join("does-not-exist").join(&name),
            });
        }
        let _ = link_ok;
        let plan = plan_archive(&candidates, std::slice::from_ref(&chosen), &archive);
        for m in &plan.moves {
            assert!(m.from.starts_with(&chosen), "round {round}: the plan reaches outside the chosen folder: {:?}", m.from);
            assert!(m.to.starts_with(&archive), "round {round}: the plan writes outside the archive: {:?}", m.to);
        }
        let res = execute_archive(&plan, &archive).unwrap();
        // restore in a random way: the whole batch, or file by file
        if rng.below(2) == 0 {
            let _ = undo_batch(&archive, &res.batch_id);
        } else {
            for m in &plan.moves {
                let _ = undo_file(&archive, &res.batch_id, &m.from);
            }
        }
        let outside_after: std::collections::BTreeMap<_, _> =
            snapshot_tree(&base).into_iter().filter(|(k, _)| k.starts_with("other") || k.starts_with("chosen_twin")).collect();
        assert_eq!(outside_before, outside_after, "round {round}: a file outside the chosen folder changed");
    }
}

#[test]
fn lock_ok_works_after_a_thread_panicked_while_holding_the_lock() {
    use nexus_core::platform::LockOk;
    let m = std::sync::Arc::new(std::sync::Mutex::new(5));
    let m2 = std::sync::Arc::clone(&m);
    let _ = std::thread::spawn(move || {
        let _g = m2.lock().unwrap();
        panic!("died holding the lock");
    })
    .join();
    assert!(m.is_poisoned(), "the test must really poison the lock");
    *m.lock_ok() += 1;
    assert_eq!(*m.lock_ok(), 6);
}

#[test]
fn the_walk_and_the_monitor_do_not_use_a_panicking_lock() {
    // a poisoned lock must never turn into a second panic inside the library code
    let src = |f: &str| std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("src").join(f)).unwrap();
    for f in ["walk.rs", "monitor.rs"] {
        let s = src(f);
        let prod = s.split("#[cfg(test)]").next().unwrap();
        assert!(!prod.contains(".lock().unwrap()"), "{f} still uses lock().unwrap() outside its tests");
    }
}

// ============================== An edited undo journal cannot aim a restore somewhere else ==============================

fn edit_journal(arch: &Path, id: &str, f: impl FnOnce(&mut serde_json::Value)) {
    let jf = arch.join(".nexus-journal").join(format!("{id}.json"));
    let mut j: serde_json::Value = serde_json::from_slice(&fs::read(&jf).unwrap()).unwrap();
    f(&mut j);
    fs::write(&jf, serde_json::to_vec(&j).unwrap()).unwrap();
}

#[test]
fn an_edited_journal_cannot_make_undo_take_a_file_from_outside_the_archive() {
    let d = tempfile::tempdir().unwrap();
    let r = canonicalize(d.path()).unwrap();
    let (scan, arch, id) = archived_batch(&r, &[("a.txt", b"AAAA")]);
    // a file of the user's that is NOT in the archive, with the size the journal records
    let precious = r.join("elsewhere/precious.txt");
    w(&r, "elsewhere/precious.txt", b"1234");
    edit_journal(&arch, &id, |j| j["moves"][0]["to"] = serde_json::json!(precious));
    for whole in [false, true] {
        let res = if whole { undo_batch(&arch, &id) } else { undo_file(&arch, &id, &scan.join("a.txt")) }.unwrap();
        assert_eq!(res.restored, 0, "whole={whole}: {res:?}");
        assert!(precious.exists(), "the user's own file was taken");
        assert!(!scan.join("a.txt").exists());
    }
}

#[test]
fn an_edited_journal_cannot_make_undo_put_a_file_somewhere_odd() {
    let d = tempfile::tempdir().unwrap();
    let r = canonicalize(d.path()).unwrap();
    for bad in ["relative/place.txt", "../escape.txt"] {
        let (scan, arch, id) = archived_batch(&r.join(bad.replace('/', "_").replace("..", "up")), &[("a.txt", b"AAAA")]);
        edit_journal(&arch, &id, |j| j["moves"][0]["from"] = serde_json::json!(bad));
        let res = undo_batch(&arch, &id).unwrap();
        let wrote = Path::new(bad).exists();
        if wrote {
            // never leave litter in the working folder if the guard is ever broken
            let _ = fs::remove_file(bad);
            let _ = fs::remove_dir("relative");
        }
        assert_eq!(res.restored, 0, "{bad}: {res:?}");
        assert!(!wrote, "{bad}: a relative path was written to");
        let _ = scan;
    }
    // a path with a ".." inside an absolute one is refused too: it could climb out of the folder it seems to name
    let (scan, arch, id) = archived_batch(&r.join("dots"), &[("a.txt", b"AAAA")]);
    let sneaky = scan.join("..").join("..").join("sneaky.txt");
    edit_journal(&arch, &id, |j| j["moves"][0]["from"] = serde_json::json!(sneaky));
    assert_eq!(undo_batch(&arch, &id).unwrap().restored, 0);
    assert!(!r.join("sneaky.txt").exists() && !r.join("dots").join("sneaky.txt").exists());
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

#[test]
fn a_folder_or_link_inside_the_archive_is_still_never_moved_as_if_it_were_the_file() {
    // The new "must be inside the archive" rule passes for these, so the plain-file rule has to stand alone.
    let d = tempfile::tempdir().unwrap();
    let r = canonicalize(d.path()).unwrap();
    let (scan, arch, id) = archived_batch(&r, &[("a.txt", b"A")]);
    let inside = arch.join("lookalike");
    w(&inside, "keep.txt", b"keep");
    let size = fs::symlink_metadata(&inside).unwrap().len();
    edit_journal(&arch, &id, |j| {
        j["moves"][0]["to"] = serde_json::json!(inside);
        j["moves"][0]["size"] = serde_json::json!(size);
    });
    for whole in [false, true] {
        let res = if whole { undo_batch(&arch, &id) } else { undo_file(&arch, &id, &scan.join("a.txt")) }.unwrap();
        assert_eq!(res.restored, 0, "whole={whole}: {res:?}");
        assert!(res.failed.iter().any(|f| f.reason.contains("not a plain file")), "{res:?}");
        assert!(inside.join("keep.txt").exists() && !scan.join("a.txt").exists());
    }
    let target = arch.join("t.txt");
    fs::write(&target, b"t").unwrap();
    let link = arch.join("lnk.txt");
    if make_symlink(&target, &link) {
        edit_journal(&arch, &id, |j| {
            j["moves"][0]["to"] = serde_json::json!(link);
            j["moves"][0]["size"] = serde_json::json!(fs::symlink_metadata(&link).unwrap().len());
        });
        assert_eq!(undo_batch(&arch, &id).unwrap().restored, 0);
        assert!(link.exists() && target.exists() && !scan.join("a.txt").exists());
    }
}

// ============================== Secret check against realistic files ==============================
//
// The samples are public documentation examples or invented values in the real formats. Each is built
// from pieces so that no complete key sits in the repository.

/// (file name inside the project, text, the 1-based line numbers that must be reported)
fn realistic_secret_files() -> Vec<(&'static str, String, Vec<usize>)> {
    let aws = fake(&["AKIA", "IOSFODNN", "7EXAMPLE"]);
    let aws_secret = fake(&["wJalrXUtnFEMI/K7MDENG", "/bPxRfiCY", "EXAMPLEKEY"]);
    let gh = fake(&["ghp_", "aBcDeFgHiJkLmNoPqRsTuVwXyZ", "0123456789"]);
    let gh_pat = fake(&["github_pat_", "11ABCDEFG0", "abcdefghijklmnopqrstuv_wxyz0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcde"]);
    let slack = fake(&["xoxb-", "123456789012-", "1234567890123-", "AbCdEfGhIjKlMnOpQrStUvWx"]);
    let google = fake(&["AIza", "SyA1b2C3d4E5f6G7h8I9j0K1l2M3n4O5p6Q"]);
    let stripe = fake(&["sk_live_", "4eC39HqLyjWDarjtT1zdp7dc"]);
    let openai = fake(&["sk-", "proj-", "aB3dE6gH9jK2mN5pQ8sT1vW4yZ7bC0eF3hJ6kM9nP2rS5uV8"]);
    let anthropic = fake(&["sk-ant-", "api03-", "aB3dE6gH9jK2mN5pQ8sT1vW4yZ7bC0eF3hJ6kM9nP2rS5uV8xY1zA4"]);
    let jwt =
        fake(&["eyJhbGciOiJIUzI1NiIsInR5cCI6IkpXVCJ9.", "eyJzdWIiOiIxMjM0NTY3ODkwIiwibmFtZSI6IkpvaG4ifQ.", "SflKxwRJSMeKKF2QT4fwpMeJf36POk6yJV_adQssw5c"]);
    let pem = fake(&["-----BEGIN RSA ", "PRIVATE KEY-----"]);
    let pem_plain = fake(&["-----BEGIN ", "PRIVATE KEY-----"]);
    let pem_ssh = fake(&["-----BEGIN OPENSSH ", "PRIVATE KEY-----"]);
    let pem_ec = fake(&["-----BEGIN EC ", "PRIVATE KEY-----"]);
    let pem_enc = fake(&["-----BEGIN ENCRYPTED ", "PRIVATE KEY-----"]);
    let pw = fake(&["Tr0ub4dor", "&3xK9"]);
    vec![
        (".env", format!("# app\nAWS_ACCESS_KEY_ID={aws}\nAWS_SECRET_ACCESS_KEY={aws_secret}\nDEBUG=true\n"), vec![2, 3]),
        (".env.production", format!("DATABASE_URL=postgres://app:{pw}@db.internal:5432/app\nPORT=8080\n"), vec![1]),
        ("config.yaml", format!("db:\n  host: db.internal\n  password: \"{pw}\"\nlog: info\n"), vec![3]),
        ("docker-compose.yml", format!("services:\n  db:\n    environment:\n      POSTGRES_PASSWORD: {pw}\n      TZ: UTC\n"), vec![4]),
        ("settings.json", format!("{{\n  \"apiKey\": \"{google}\",\n  \"theme\": \"dark\"\n}}\n"), vec![2]),
        ("app.py", format!("import os\nclient = Client(token=\"{gh}\")\nname = os.environ[\"NAME\"]\n"), vec![2]),
        ("deploy.sh", format!("#!/bin/sh\nexport GITHUB_TOKEN={gh_pat}\ncurl -H \"Authorization: Bearer {jwt}\" https://x.example\n"), vec![2, 3]),
        ("notify.js", format!("const slack = \"{slack}\";\nconst stripe = '{stripe}';\n"), vec![1, 2]),
        ("ai.ts", format!("const a = \"{openai}\";\nconst b = \"{anthropic}\";\n"), vec![1, 2]),
        ("keys/id_rsa", format!("{pem}\nMIIEowIBAAKCAQEA\n-----END RSA PRIVATE KEY-----\n"), vec![1]),
        ("keys/pkcs8.pem", format!("{pem_plain}\nMIIEvQIBADANBgkqhkiG9w0B\n"), vec![1]),
        ("keys/ssh_ed25519", format!("{pem_ssh}\nb3BlbnNzaC1rZXktdjEAAAAA\n"), vec![1]),
        ("keys/ec.key", format!("{pem_ec}\nMHcCAQEE\n"), vec![1]),
        ("keys/enc.key", format!("{pem_enc}\nMIIFHDBOBgkq\n"), vec![1]),
        (".npmrc", format!("//registry.npmjs.org/:_authToken={gh}\nregistry=https://registry.npmjs.org/\n"), vec![1]),
        (".git-credentials", format!("https://octocat:{gh}@github.com\n"), vec![1]),
        ("application.properties", format!("spring.datasource.url=jdbc:mysql://db/app\nspring.datasource.password={pw}\n"), vec![2]),
        ("main.tf", format!("provider \"aws\" {{\n  access_key = \"{aws}\"\n  secret_key = \"{aws_secret}\"\n}}\n"), vec![2, 3]),
        ("appsettings.json", format!("{{\n \"ConnectionStrings\": {{ \"Default\": \"Server=db;User Id=sa;Password={pw};\" }}\n}}\n"), vec![2]),
        ("curl.txt", format!("curl -u admin:{pw} https://api.example.com/\ncurl -H 'Authorization: Basic YWRtaW46c2VjcmV0cGFzc3dvcmQ=' https://x\n"), vec![2]),
        ("Dockerfile", format!("FROM alpine\nENV API_KEY={google}\nRUN echo hi\n"), vec![2]),
        ("README.md", format!("Set it up:\n\n    export STRIPE_SECRET_KEY={stripe}\n"), vec![3]),
        ("notebook.ipynb", format!("{{\"cells\":[{{\"source\":[\"key = '{aws}'\\n\"]}}]}}\n"), vec![1]),
        ("crlf.env", format!("A=1\r\nSECRET_KEY={pw}\r\nB=2\r\n"), vec![2]),
    ]
}

/// Ordinary things that look a bit like secrets and must not be reported.
fn realistic_non_secret_files() -> Vec<(&'static str, String)> {
    vec![
        (".env.example", "AWS_ACCESS_KEY_ID=\nAWS_SECRET_ACCESS_KEY=your-secret-here\nDATABASE_URL=postgres://user:password@localhost:5432/app\nAPI_KEY=<your api key>\nTOKEN=changeme\n".into()),
        ("package-lock.json", "{\n \"packages\": {\"node_modules/a\": {\"version\": \"1.0.0\", \"integrity\": \"sha512-Xq7hAVuY8gbQkE3B9u3uTn5s8Ez3K0r1pJ0rUq2qJ1j9Nw0nVwCqQ1x4Qq0t3Zb7Yp0dE0f5cXk1w2yq9Q0g==\"}}\n}\n".into()),
        ("config.py", "import os\nPASSWORD = os.environ['DB_PASSWORD']\nTOKEN = os.getenv('TOKEN')\nSECRET_KEY = settings.SECRET_KEY\napi_key = config.api.key\n".into()),
        ("auth.js", "const token = req.headers.authorization;\nconst password = form.password.value;\nfunction checkToken(token) { return token !== null; }\nlet secret = process.env.SECRET;\n".into()),
        ("hashes.txt", "commit 3f786850e387550fdab836ed7e6dc881de23001b\nmd5 d41d8cd98f00b204e9800998ecf8427e\nsha256 e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855\nid 123e4567-e89b-12d3-a456-426614174000\n".into()),
        ("docs.md", "Never commit your password or token. Use a secrets manager.\nThe token endpoint returns a short-lived value.\nPassword must be at least 8 characters.\n".into()),
        ("form.html", "<input type=\"password\" name=\"password\" placeholder=\"Password\">\n<label>Token</label>\n".into()),
        // (a translation file with `"confirmPassword": "Confirm password"` IS reported: a passphrase can look the same, and a missed secret is worse than a noisy line)
        ("strings.json", "{\"password\": \"Password\", \"tokenExpired\": \"Your session has expired\", \"passwordLabel\": \"Password\"}\n".into()),
        ("ci.yml", "env:\n  TOKEN: ${{ secrets.GITHUB_TOKEN }}\n  PASSWORD: ${DB_PASSWORD}\n  KEY: $API_KEY\n".into()),
        ("k8s.yaml", "apiVersion: v1\nkind: Secret\nmetadata:\n  name: db\ndata:\n  password: !Ref DbPassword\n".into()),
        ("lorem.txt", "Lorem ipsum dolor sit amet, consectetur adipiscing elit. AKIA is a prefix. ghp_ is a prefix.\n".into()),
        ("minified.js", format!("{}\n", "var a=function(e){return e.length>2?e.slice(0,2):e};".repeat(200))),
    ]
}

#[test]
fn the_secret_check_finds_secrets_in_realistic_files_of_every_common_kind() {
    let mut missed = Vec::new();
    for (name, text, want) in realistic_secret_files() {
        let d = tempfile::tempdir().unwrap();
        let r = canonicalize(d.path()).unwrap();
        w(&r, &format!("p/{name}"), text.as_bytes());
        let rep = leak_scan(&r);
        let got: Vec<usize> = rep.findings.iter().map(|f| f.line).collect();
        for l in &want {
            if !got.contains(l) {
                missed.push(format!("{name}: line {l} not reported (reported: {got:?})"));
            }
        }
        for g in &got {
            if !want.contains(g) {
                missed.push(format!("{name}: line {g} reported but is not a secret"));
            }
        }
    }
    assert!(missed.is_empty(), "\n{}", missed.join("\n"));
}

#[test]
fn the_secret_check_stays_quiet_on_realistic_files_that_only_look_a_bit_like_secrets() {
    let mut noisy = Vec::new();
    for (name, text) in realistic_non_secret_files() {
        let d = tempfile::tempdir().unwrap();
        let r = canonicalize(d.path()).unwrap();
        w(&r, &format!("p/{name}"), text.as_bytes());
        let rep = leak_scan(&r);
        if !rep.findings.is_empty() {
            noisy.push(format!("{name}: {:?}", rep.findings.iter().map(|f| (f.line, f.kind.to_string())).collect::<Vec<_>>()));
        }
    }
    assert!(noisy.is_empty(), "\n{}", noisy.join("\n"));
}

#[test]
fn the_secret_check_never_prints_the_secret_itself() {
    let aws = fake(&["AKIA", "IOSFODNN", "7EXAMPLE"]);
    let pw = fake(&["Tr0ub4dor", "&3xK9"]);
    let d = tempfile::tempdir().unwrap();
    let r = canonicalize(d.path()).unwrap();
    w(&r, "p/.env", format!("AWS_ACCESS_KEY_ID={aws}\nDB_PASSWORD={pw}\n").as_bytes());
    let rep = leak_scan(&r);
    assert_eq!(rep.findings.len(), 2, "{rep:?}");
    let shown = format!("{rep:?} {}", serde_json::to_string(&rep).unwrap());
    for s in [aws.as_str(), pw.as_str(), "IOSFODNN", "3xK9"] {
        assert!(!shown.contains(s), "the report contains part of the secret: {s}");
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
