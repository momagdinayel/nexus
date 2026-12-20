#![allow(unused_imports)]

mod common;
use common::{folders, proj, scan, w};
use nexus_core::*;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

// ======================================================================= tidy-up list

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
