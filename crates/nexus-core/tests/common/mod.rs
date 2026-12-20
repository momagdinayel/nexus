//! Helpers shared by the test files in this folder.
#![allow(dead_code, unused_imports)]

use nexus_core::*;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// Returns false when the OS refuses to create the link (Windows without privilege).
pub fn make_symlink(target: &Path, link: &Path) -> bool {
    #[cfg(unix)]
    return std::os::unix::fs::symlink(target, link).is_ok();
    #[cfg(windows)]
    return std::os::windows::fs::symlink_file(target, link).is_ok();
    #[cfg(not(any(unix, windows)))]
    return false;
}

pub fn w(root: &Path, rel: &str, data: &[u8]) {
    let p = root.join(rel);
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    fs::write(p, data).unwrap();
}

pub fn scan(root: &Path) -> WalkResult {
    walk(&[canonicalize(root).unwrap()], &ScanOptions::default())
}

pub fn walk_files(root: &Path) -> Vec<PathBuf> {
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

pub fn folders(root: &Path, min_sim: f64, min_files: usize) -> Vec<FolderPair> {
    let roots = vec![canonicalize(root).unwrap()];
    let r = walk(&roots, &ScanOptions::default());
    let rep = find_duplicates(&r.files, &mut HashCache::memory(), 1);
    find_duplicate_folders(&r.files, &rep, &roots, min_sim, min_files)
}

pub fn setup_archive() -> (tempfile::TempDir, PathBuf, PathBuf) {
    let d = tempfile::tempdir().unwrap();
    let root = canonicalize(d.path()).unwrap().join("scan");
    let archive = canonicalize(d.path()).unwrap().join("_Archive");
    fs::create_dir_all(&root).unwrap();
    (d, root, archive)
}

pub const DAY: i64 = 86_400;

pub fn rule(name: &str, watch: &Path, to: &Path) -> Rule {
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

pub fn scan_files(root: &Path) -> Vec<FileEntry> {
    scan(root).files
}

pub fn set_mtime(p: &Path, secs_ago: i64) {
    let t = std::time::SystemTime::now() - std::time::Duration::from_secs(secs_ago as u64);
    fs::File::options().write(true).open(p).unwrap().set_modified(t).unwrap();
}

pub const HOUR: std::time::Duration = std::time::Duration::from_secs(3600);

pub fn wait_until(what: &str, mut cond: impl FnMut() -> bool) {
    let start = std::time::Instant::now();
    while start.elapsed() < std::time::Duration::from_secs(20) {
        if cond() {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(25));
    }
    panic!("timed out waiting for: {what}");
}

pub fn write_rules(path: &Path, watch: &Path, to: &Path) {
    let mut r = rule("PDFs", watch, to);
    r.extensions = vec!["pdf".into()];
    save_rules(path, &RuleSet { rules: vec![r] }).unwrap();
}

pub fn git_ok() -> bool {
    std::process::Command::new("git").arg("--version").output().map(|o| o.status.success()).unwrap_or(false)
}

pub fn proj(path: &Path, name: &str, has_git: bool) -> Project {
    Project { name: name.into(), path: path.to_path_buf(), stack: vec!["Java/Maven".into()], has_git }
}

pub fn journal_with(archive: &Path, id: &str, created: i64, sizes: &[u64], undone: bool, label: Option<&str>) {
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

pub fn fe(path: &str, size: u64, mtime: i64) -> FileEntry {
    FileEntry { path: path.into(), size, mtime, identity: None }
}

pub const MAX_RESULTS_FOR_TEST: usize = 100;

// ---- 7. git hygiene
pub fn git_in(dir: &Path, args: &[&str]) {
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

// ---- restore ONE file from a batch
pub fn archived_batch(root: &Path, files: &[(&str, &[u8])]) -> (PathBuf, PathBuf, String) {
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

// ---- the secret check (opt-in, reads contents). Fake secrets are built at run time so the repo
// never holds a real-looking key.
pub fn fake(parts: &[&str]) -> String {
    parts.concat()
}

pub fn consent() -> SecretScanConsent {
    Settings { secret_scan_enabled: true, ..Default::default() }.secret_scan_consent().unwrap()
}

pub fn leak_scan(root: &Path) -> LeakReport {
    let files = scan(root).files;
    scan_project_for_secrets(&consent(), root, &files, &ScanControl::new()).unwrap()
}

// ---- "is this only on this laptop?"
pub fn facts(f: impl FnOnce(&mut BackupFacts)) -> BackupFacts {
    let mut b = BackupFacts { has_git: true, has_remote: true, changed: Some(0), unpushed: Some(0), last_modified: Some(1_000_000_000), ..Default::default() };
    f(&mut b);
    b
}

pub const NOW: i64 = 1_000_000_000 + 2 * DAY;

pub fn image_dir() -> (tempfile::TempDir, PathBuf) {
    let d = tempfile::tempdir().unwrap();
    let r = canonicalize(d.path()).unwrap();
    (d, r)
}

pub fn find_images(root: &Path, dist: u32) -> ImageReport {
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

pub fn names(g: &ImageGroup) -> Vec<String> {
    g.members.iter().map(|m| m.path.file_name().unwrap().to_str().unwrap().to_string()).collect()
}

/// A valid one-colour 8-bit RGB PNG, streamed through the compressor one row at a time.
pub fn valid_flat_png(w: u32, h: u32) -> Vec<u8> {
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

// ---- scan profiles, schedule, weekly summary
pub fn prof(name: &str, sched: Schedule, last: Option<i64>) -> Profile {
    Profile { name: name.into(), folders: vec![PathBuf::from("/x")], schedule: sched, last_scanned: last }
}

pub const T0: i64 = 1_800_000_000;

pub const MAX_NAME_CHARS_FOR_TEST: usize = 40;

pub fn leak_lines(lines: &[String]) -> Vec<usize> {
    let d = tempfile::tempdir().unwrap();
    let r = canonicalize(d.path()).unwrap();
    w(&r, "p/cfg.txt", lines.join("\n").as_bytes());
    leak_scan(&r).findings.iter().map(|f| f.line).collect()
}

pub struct Rng(pub u64);

impl Rng {
    pub fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    pub fn below(&mut self, n: usize) -> usize {
        (self.next() % n.max(1) as u64) as usize
    }
    pub fn bytes(&mut self, n: usize) -> Vec<u8> {
        (0..n).map(|_| self.next() as u8).collect()
    }
    pub fn some_bytes(&mut self, max: usize) -> Vec<u8> {
        let n = self.below(max);
        self.bytes(n)
    }
}

pub fn journal_text() -> String {
    r#"{"batch_id":"x","created_at":1,"moves":[{"from":"/a/b.txt","to":"/arch/b.txt","size":5}],"undone":false,"moved":[{"from":"/a/b.txt","to":"/arch/b.txt","size":5}],"label":"Rules: x"}"#.to_string()
}

// ---- performance: duplicate folders must not go quadratic
pub fn many_projects_with_repeated_content(n: usize, variants: usize) -> (Vec<FileEntry>, Vec<PathBuf>) {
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

pub fn dupes_for(files: &[FileEntry]) -> DupeReport {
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

pub fn tree_snapshot(root: &Path) -> std::collections::BTreeMap<String, Vec<u8>> {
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

/// Every file under `dir` with its content hash and size, so two states can be compared exactly.
pub fn snapshot_tree(dir: &Path) -> std::collections::BTreeMap<String, (u64, String)> {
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

pub fn edit_journal(arch: &Path, id: &str, f: impl FnOnce(&mut serde_json::Value)) {
    let jf = arch.join(".nexus-journal").join(format!("{id}.json"));
    let mut j: serde_json::Value = serde_json::from_slice(&fs::read(&jf).unwrap()).unwrap();
    f(&mut j);
    fs::write(&jf, serde_json::to_vec(&j).unwrap()).unwrap();
}

/// (file name inside the project, text, the 1-based line numbers that must be reported)
pub fn realistic_secret_files() -> Vec<(&'static str, String, Vec<usize>)> {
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
pub fn realistic_non_secret_files() -> Vec<(&'static str, String)> {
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
