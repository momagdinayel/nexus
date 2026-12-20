#![allow(unused_imports)]

mod common;
use common::{scan, w};
use nexus_core::*;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

// ======================================================================= where did my file go?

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
