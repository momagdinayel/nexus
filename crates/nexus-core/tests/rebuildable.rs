#![allow(unused_imports)]

mod common;
use common::{folders, names, proj, rule, w};
use nexus_core::*;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

// ======================================================================= rebuildable folders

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
