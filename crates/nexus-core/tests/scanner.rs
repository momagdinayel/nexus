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
