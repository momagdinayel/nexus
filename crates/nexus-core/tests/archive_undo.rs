#![allow(unused_imports)]

mod common;
use common::{
    archived_batch, edit_journal, folders, journal_with, make_symlink, names, rule, scan, scan_files, setup_archive, snapshot_tree, tree_snapshot, w,
    walk_files, Rng,
};
use nexus_core::*;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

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

#[test]
fn updating_one_setting_never_undoes_another_that_changed_in_the_meantime() {
    // The weekly summary reads the settings, does slow work, then records "this week was shown".
    // If the user switched the secret check OFF in between, writing back the old copy would turn
    // it back ON without their confirmation.
    let d = tempfile::tempdir().unwrap();
    let f = settings_file(d.path());
    save_settings(&f, &Settings { secret_scan_enabled: true, weekly_summary_enabled: true, last_summary_week: None, ..Default::default() }).unwrap();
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
