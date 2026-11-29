use clap::{Parser, Subcommand};
use nexus_core::*;
use std::path::PathBuf;
use std::time::Instant;

#[derive(Parser)]
#[command(name = "nexus", version, about = "NEXUS: read-only workspace scanner")]
struct Cli {
    /// Emit JSON instead of text (the UI uses the same output).
    #[arg(long, global = true)]
    json: bool,
    /// Path of the SQLite hash cache.
    #[arg(long, global = true)]
    cache: Option<PathBuf>,
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Everything: duplicates, similar names, projects, secret-name warnings.
    Scan { paths: Vec<PathBuf> },
    /// True duplicates only (identical content, any filename).
    Dupes {
        paths: Vec<PathBuf>,
        /// Ignore files smaller than this many bytes.
        #[arg(long, default_value_t = 1)]
        min_size: u64,
    },
    /// Similar-name candidates (versions, copies, archive beside folder).
    Similar { paths: Vec<PathBuf> },
    /// Discovered projects.
    Projects { paths: Vec<PathBuf> },
    /// Suspicious filenames (names only; contents are never read).
    Secrets { paths: Vec<PathBuf> },
}

fn default_cache() -> PathBuf {
    let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default();
    home.join("Library/Application Support/nexus/cache.db")
}

fn human(n: u64) -> String {
    let units = ["B", "KB", "MB", "GB", "TB"];
    let mut v = n as f64;
    let mut i = 0;
    while v >= 1024.0 && i < units.len() - 1 {
        v /= 1024.0;
        i += 1;
    }
    format!("{v:.1} {}", units[i])
}

fn check_paths(paths: &[PathBuf]) -> Vec<PathBuf> {
    if paths.is_empty() {
        eprintln!("error: give at least one folder to scan (NEXUS never scans by default).");
        std::process::exit(2);
    }
    let mut ok = Vec::new();
    for p in paths {
        match p.canonicalize() {
            Ok(c) if c.is_dir() => ok.push(c),
            _ => {
                eprintln!("error: not a readable directory: {}", p.display());
                std::process::exit(2);
            }
        }
    }
    ok
}

fn main() {
    let cli = Cli::parse();
    let cache_path = cli.cache.clone().unwrap_or_else(default_cache);
    let mut cache = HashCache::open(&cache_path).unwrap_or_else(|e| {
        eprintln!("warning: cache unavailable ({e}); continuing without it");
        HashCache::memory()
    });

    let (paths, min_size) = match &cli.cmd {
        Cmd::Scan { paths }
        | Cmd::Similar { paths }
        | Cmd::Projects { paths }
        | Cmd::Secrets { paths } => (paths.clone(), 1),
        Cmd::Dupes { paths, min_size } => (paths.clone(), *min_size),
    };
    let roots = check_paths(&paths);

    let t = Instant::now();
    let w = walk(&roots, &ScanOptions::default());
    let walk_ms = t.elapsed().as_millis();

    let want = |c: &str| matches!(
        (&cli.cmd, c),
        (Cmd::Scan { .. }, _)
            | (Cmd::Dupes { .. }, "dupes")
            | (Cmd::Similar { .. }, "similar")
            | (Cmd::Projects { .. }, "projects")
            | (Cmd::Secrets { .. }, "secrets")
    );

    let t = Instant::now();
    let dupes = want("dupes").then(|| find_duplicates(&w.files, &mut cache, min_size));
    let hash_ms = t.elapsed().as_millis();
    let similar = want("similar").then(|| find_similar(&w.files));
    let projects = want("projects").then(|| find_projects(&w.files, &w.git_roots));
    let secrets = want("secrets").then(|| find_secret_names(&w.files));
    if let Err(e) = cache.flush() {
        eprintln!("warning: could not save cache: {e}");
    }

    if cli.json {
        let v = serde_json::json!({
            "files_scanned": w.files.len(),
            "duplicates": dupes, "similar": similar,
            "projects": projects, "secret_name_warnings": secrets,
        });
        println!("{}", serde_json::to_string_pretty(&v).unwrap());
        return;
    }

    println!("Scanned {} files (walk {walk_ms} ms, hashing {hash_ms} ms)\n", w.files.len());
    if let Some(d) = dupes {
        let wasted: u64 = d.groups.iter().map(|g| g.wasted_bytes).sum();
        println!(
            "== True duplicates: {} groups, {} reclaimable ==\n(stats: {} candidates, {} partial / {} full hashes computed, {} unreadable)",
            d.groups.len(), human(wasted), d.files_considered, d.partial_hashed, d.full_hashed, d.unreadable.len()
        );
        for g in d.groups.iter().take(50) {
            println!("\n  {} each, {} copies", human(g.size), g.paths.len());
            for p in &g.paths {
                println!("    {}", p.display());
            }
        }
        println!();
    }
    if let Some(s) = similar {
        println!("== Similar-name candidates: {} (NOT confirmed; no file is assumed newest) ==", s.len());
        for g in s.iter().take(50) {
            println!("\n  [{:?}] {}", g.kind, g.base);
            for p in &g.paths {
                println!("    {}", p.display());
            }
        }
        println!();
    }
    if let Some(p) = projects {
        println!("== Projects: {} ==", p.len());
        for pr in &p {
            println!(
                "  {:<32} {:<28} git:{}  {}",
                pr.name,
                pr.stack.join(", "),
                if pr.has_git { "yes" } else { "no " },
                pr.path.display()
            );
        }
        println!();
    }
    if let Some(s) = secrets {
        println!("== Suspicious filenames: {} (name-only hint; contents never read) ==", s.len());
        for w in &s {
            println!("  {}  [{}]", w.path.display(), w.reason);
        }
    }
}
