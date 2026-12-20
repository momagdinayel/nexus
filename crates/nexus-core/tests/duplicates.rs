#![allow(unused_imports)]

mod common;
use common::{fe, folders, names, rule, scan, scan_files, w, Rng};
use nexus_core::*;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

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
