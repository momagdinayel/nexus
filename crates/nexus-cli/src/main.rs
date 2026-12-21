use clap::{Parser, Subcommand};
use nexus_core::*;
use std::io::IsTerminal;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

#[derive(Parser)]
#[command(name = "nexus", version, about = "NEXUS: workspace scanner and safe archiver (never deletes)")]
struct Cli {
    /// Emit JSON instead of text (the UI uses the same output).
    #[arg(long, global = true)]
    json: bool,
    /// Path of the SQLite hash cache.
    #[arg(long, global = true)]
    cache: Option<PathBuf>,
    /// NEXUS's data folder (settings, pins, scan records). Default: the app's own folder.
    #[arg(long, global = true)]
    data_dir: Option<PathBuf>,
    /// Include system/cache duplicates (.DS_Store, *.lastUpdated, ...) in the output.
    #[arg(long, global = true)]
    show_noise: bool,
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
    /// Folders that are mostly byte-identical copies of each other.
    Folders {
        paths: Vec<PathBuf>,
        /// Minimum share of files that must match (0..1).
        #[arg(long, default_value_t = 0.8)]
        min_similarity: f64,
        /// Minimum number of matching files.
        #[arg(long, default_value_t = 3)]
        min_files: usize,
    },
    /// Preview moving files into an archive folder. Moves NOTHING unless --yes.
    Archive {
        /// Folder you scanned; files must live inside it.
        #[arg(long, required = true)]
        root: Vec<PathBuf>,
        /// Archive folder (default: <first root>/_Archive).
        #[arg(long)]
        to: Option<PathBuf>,
        /// Actually move the files after reviewing the preview.
        #[arg(long)]
        yes: bool,
        /// Files to archive (absolute paths).
        files: Vec<PathBuf>,
    },
    /// Auto-organize rules: list, create a starter file, preview, apply. Always previews first.
    Rules {
        #[command(subcommand)]
        action: RulesCmd,
        /// Rules file (default: the app's rules.json).
        #[arg(long, global = true)]
        file: Option<PathBuf>,
    },
    /// Find files and projects by name (from a fresh scan of the folders you give).
    Search {
        /// What to look for: every word must appear in the file name or its folder.
        query: String,
        paths: Vec<PathBuf>,
        /// Most results to show.
        #[arg(long, default_value_t = 30)]
        limit: usize,
    },
    /// Files changed recently, newest first (build output, dependency folders and hidden files left out).
    Recent {
        paths: Vec<PathBuf>,
        /// How many days back.
        #[arg(long, default_value_t = 7)]
        days: u32,
        #[arg(long, default_value_t = 30)]
        limit: usize,
    },
    /// Uncommitted and unpushed work in every Git project (read-only; runs a guarded `git status`).
    Hygiene { paths: Vec<PathBuf> },
    /// For each project: is there a copy somewhere else? (Git remote, unpushed work, synced folder.)
    Backup { paths: Vec<PathBuf> },
    /// Look-alike pictures: the same image at another size or quality. Only suggests; moves nothing.
    Images {
        paths: Vec<PathBuf>,
        /// How many of 64 hash bits may differ (0 = identical only; default 6; at most 24).
        #[arg(long, default_value_t = DEFAULT_MAX_DISTANCE)]
        distance: u32,
    },
    /// Look INSIDE one project's text files for passwords, keys and tokens. Off until you allow it
    /// with `nexus settings secret-scan on`. Shows file, line and kind; never the secret itself.
    Leaks {
        /// The project folder.
        project: PathBuf,
    },
    /// NEXUS's switches.
    Settings {
        #[command(subcommand)]
        action: SettingsCmd,
    },
    /// List archive batches.
    Batches { archive: PathBuf },
    /// Compare a folder with its copy (USB drive, server, backup): what is missing, different or only
    /// in the copy. Read-only. Exit code 0 only when the copy is identical, 1 when it is not.
    Verify { original: PathBuf, copy: PathBuf },
    /// Where did my file go? Search everything NEXUS has archived, by name or folder.
    Find {
        query: String,
        /// The archive folder (default: the app's own, ~/NEXUS_Archive).
        #[arg(long)]
        archive: Option<PathBuf>,
        /// Most results to show (default 30, at most 200).
        #[arg(long, default_value_t = 30)]
        limit: usize,
    },
    /// Folders you can make again (node_modules, target, venv, build output) inside projects not
    /// touched for a long time, with sizes and the command that rebuilds them. Lists only; NEXUS
    /// never deletes anything.
    Rebuildable {
        paths: Vec<PathBuf>,
        /// Only projects idle at least this many days (default 90).
        #[arg(long, default_value_t = 90)]
        days: u32,
        /// Only folders at least this many megabytes (default 50).
        #[arg(long, default_value_t = 50)]
        min_mb: u64,
    },
    /// Empty folders, empty files and broken links. Lists only; nothing is changed.
    Tidy { paths: Vec<PathBuf> },
    /// What is taking the space: the contents of one scanned folder, biggest first, sizes including
    /// everything below. Give the folder to look at, and the scanned folder it is in (default: the same).
    DiskMap {
        folder: PathBuf,
        /// The folder to scan (when it is not the same as the folder to look at).
        #[arg(long)]
        root: Option<PathBuf>,
        /// Most rows to show (default 25).
        #[arg(long, default_value_t = 25)]
        top: usize,
    },
    /// A short summary of a scan (files, size, duplicate sets, projects), or one spreadsheet-ready list. Prints; saves nothing.
    Report {
        paths: Vec<PathBuf>,
        /// What to print: summary (default), duplicates, large or folders (the last three are CSV).
        #[arg(long, default_value = "summary", value_parser = ["summary", "duplicates", "large", "folders"])]
        kind: String,
    },
    /// Big files nobody has touched for a long time. Lists only; nothing is changed.
    Old {
        paths: Vec<PathBuf>,
        /// Only files at least this many megabytes (default 100).
        #[arg(long, default_value_t = 100)]
        min_mb: u64,
        /// Only files untouched for at least this many days (default 365).
        #[arg(long, default_value_t = 365)]
        days: u64,
    },
    /// Check that everything NEXUS archived is still there and unchanged. Reports only; exit code 1 when something is wrong.
    CheckArchive {
        /// The archive folder (default: the app's own, ~/NEXUS_Archive).
        archive: Option<PathBuf>,
    },
    /// Folders NEXUS must leave alone: not scanned, never archived from, never touched by rules.
    Protect {
        #[command(subcommand)]
        action: ProtectCmd,
    },
    /// Restore every file of a batch to its original location.
    Undo { archive: PathBuf, batch_id: String },
    /// Restore ONE file of a batch (give the path it had before it was moved).
    UndoFile { archive: PathBuf, batch_id: String, original: PathBuf },
}

#[derive(Subcommand)]
enum ProtectCmd {
    /// Show the protected folders.
    List,
    /// Protect a folder.
    Add { folder: PathBuf },
    /// Stop protecting a folder.
    Remove { folder: PathBuf },
}

#[derive(Subcommand)]
enum SettingsCmd {
    /// Show the current switches.
    Show,
    /// Save rules, pinned and protected folders and the update choice to a file (never the consent switches). Will not overwrite a file.
    Export {
        file: PathBuf,
        /// Rules file to read (default: the app's rules.json).
        #[arg(long)]
        rules_file: Option<PathBuf>,
    },
    /// Add what such a file holds. Rules arrive switched OFF; consent switches can never be set by a file.
    Import {
        file: PathBuf,
        /// Rules file to add to (default: the app's rules.json).
        #[arg(long)]
        rules_file: Option<PathBuf>,
    },
    /// Allow or forbid the secret check. Turning it ON asks you to confirm at the terminal.
    SecretScan {
        #[arg(value_parser = ["on", "off"])]
        state: String,
    },
}

#[derive(Subcommand)]
enum RulesCmd {
    /// Show the rules and whether each is on.
    List,
    /// Write a starter rules file (all rules OFF). Refuses to overwrite an existing file.
    Init,
    /// Show what the enabled rules would move. Moves NOTHING.
    Preview,
    /// Move the files shown by `preview`. Undo with `nexus undo`.
    Apply {
        /// Required: confirms you reviewed the preview.
        #[arg(long)]
        yes: bool,
    },
}

fn default_cache() -> PathBuf {
    default_cache_path()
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
        match nexus_core::canonicalize(p) {
            Ok(c) if c.is_dir() => ok.push(c),
            _ => {
                eprintln!("error: not a readable directory: {}", p.display());
                std::process::exit(2);
            }
        }
    }
    ok
}

fn data_root(cli: &Cli) -> PathBuf {
    cli.data_dir.clone().unwrap_or_else(data_dir)
}

fn fail(msg: &str) -> ! {
    eprintln!("error: {msg}");
    std::process::exit(1);
}

/// Walk the folders for a read-only command, with Ctrl-C support and a progress line.
/// What a read-only command needs after the walk: the folders, what was found, the cancel handle,
/// and a function that stops the progress line.
struct Scanned {
    roots: Vec<PathBuf>,
    walk: WalkResult,
    ctl: Arc<ScanControl>,
    stop: Box<dyn FnOnce()>,
}

/// Protected folders, or stop: a damaged list must never mean "nothing is protected".
fn protected_or_stop(cli: &Cli) -> Protected {
    try_load_protected(&protected_file(&data_root(cli))).unwrap_or_else(|e| fail(&e))
}

fn scan_for(cli: &Cli, paths: &[PathBuf]) -> Scanned {
    let roots = check_paths(paths);
    let ctl = Arc::new(ScanControl::new());
    {
        let c = Arc::clone(&ctl);
        let _ = ctrlc::set_handler(move || {
            if c.is_cancelled() {
                std::process::exit(130);
            }
            c.cancel();
        });
    }
    let show_progress = !cli.json && std::io::stderr().is_terminal() && ansi_ok();
    let stop = start_progress(Arc::clone(&ctl), show_progress);
    let mut w = match walk_with(&roots, &ScanOptions::default(), &ctl) {
        Ok(w) => w,
        Err(_) => {
            stop();
            eprintln!("Cancelled while scanning folders. Nothing was changed.");
            std::process::exit(130);
        }
    };
    protected_or_stop(cli).filter_walk(&mut w);
    if !w.skipped.is_empty() && !cli.json {
        eprintln!("warning: {} folder(s) could not be read, so results may be incomplete.", w.skipped.len());
    }
    Scanned { roots, walk: w, ctl, stop: Box::new(stop) }
}

fn run_tools(cli: &Cli) {
    let now = now_unix();
    match &cli.cmd {
        Cmd::Search { query, paths, limit } => {
            let Scanned { walk: w, stop, .. } = scan_for(cli, paths);
            stop();
            let files = search_files(&w.files, query, *limit);
            let projects = find_projects(&w.files, &w.git_roots);
            let found = search_projects(&projects, query, 8);
            if cli.json {
                println!("{}", serde_json::to_string_pretty(&serde_json::json!({ "files": files, "projects": found })).unwrap());
                return;
            }
            if files.is_empty() && found.is_empty() {
                println!("Nothing matches \"{query}\".");
            }
            for p in &found {
                println!("[project] {:<30} {}", p.name, p.path.display());
            }
            for h in &files {
                println!("[file]    {:>9}  {}", human(h.size), h.path.display());
            }
        }
        Cmd::Recent { paths, days, limit } => {
            let Scanned { roots, walk: w, stop, .. } = scan_for(cli, paths);
            stop();
            let hits = recent_files_in(&w.files, &roots, now, (*days).clamp(1, 365), *limit);
            if cli.json {
                println!("{}", serde_json::to_string_pretty(&hits).unwrap());
                return;
            }
            if hits.is_empty() {
                println!("No files changed in the last {days} days.");
            }
            for h in &hits {
                println!("{:<14} {:>9}  {}", agoline(h.mtime, now), human(h.size), h.path.display());
            }
        }
        Cmd::Hygiene { paths } => {
            let Scanned { walk: w, stop, .. } = scan_for(cli, paths);
            stop();
            let projects = find_projects(&w.files, &w.git_roots);
            let git: Vec<&std::path::Path> = projects.iter().filter(|p| p.has_git).map(|p| p.path.as_path()).collect();
            let items = hygiene_all(&git);
            let unusual = unusual_repos(&projects, &home_dir());
            if cli.json {
                let u: Vec<_> = unusual.iter().map(|(p, why)| serde_json::json!({ "path": p, "why": why })).collect();
                println!("{}", serde_json::to_string_pretty(&serde_json::json!({ "items": items, "unusual": u })).unwrap());
                return;
            }
            if items.is_empty() {
                println!("No Git projects found.");
            }
            for (p, why) in &unusual {
                println!("UNUSUAL  {}  ({why})", p.display());
            }
            let mut sorted = items.clone();
            sorted.sort_by_key(|h| std::cmp::Reverse(h.changed.unwrap_or(0) + h.unpushed.unwrap_or(0)));
            for h in &sorted {
                let text = match &h.problem {
                    Some(p) => p.clone(),
                    None => format!(
                        "{} uncommitted, {}",
                        h.changed.map(|n| n.to_string()).unwrap_or_else(|| "?".into()),
                        h.unpushed.map(|n| format!("{n} unpushed")).unwrap_or_else(|| "no upstream to compare".into())
                    ),
                };
                println!("{:<60} {text}", h.path.display());
            }
        }
        Cmd::Backup { paths } => {
            let Scanned { walk: w, stop, .. } = scan_for(cli, paths);
            stop();
            let projects = find_projects(&w.files, &w.git_roots);
            let items = backup_check(&projects, &w.files, &home_dir(), now);
            if cli.json {
                println!("{}", serde_json::to_string_pretty(&items).unwrap());
                return;
            }
            if items.is_empty() {
                println!("No projects found.");
            }
            for i in &items {
                let tag = match i.risk {
                    Risk::AtRisk => "AT RISK",
                    Risk::Unknown => "UNKNOWN",
                    Risk::Watch => "WATCH  ",
                    Risk::Ok => "ok     ",
                };
                println!("[{tag}] {}  {}", i.name, i.path.display());
                for r in &i.reasons {
                    println!("           {r}");
                }
            }
            println!("\nThis cannot see Time Machine, external drives or company backups: it only reports what it found.");
        }
        Cmd::Images { paths, distance } => {
            let Scanned { walk: w, ctl, stop, .. } = scan_for(cli, paths);
            let mut cache = HashCache::open(&cli.cache.clone().unwrap_or_else(default_cache)).unwrap_or_else(|_| HashCache::memory());
            let rep = find_similar_images(&w.files, &mut cache, *distance, &ctl);
            stop();
            let _ = cache.flush();
            let Ok(rep) = rep else {
                eprintln!("Cancelled. Pictures already checked were saved. Nothing was changed.");
                std::process::exit(130);
            };
            if cli.json {
                println!("{}", serde_json::to_string_pretty(&rep).unwrap());
                return;
            }
            println!("Checked {} pictures ({} unreadable, {} blank/flat skipped).", rep.images_checked, rep.images_unreadable, rep.images_flat);
            if rep.images_unsupported > 0 {
                println!("{} photo(s) in HEIC or camera RAW formats were NOT checked (not supported yet).", rep.images_unsupported);
            }
            if rep.groups.is_empty() {
                println!("No look-alike pictures found.");
            }
            for g in &rep.groups {
                println!("\n  {} pictures{}", g.members.len(), if g.looks_identical { " that look identical" } else { " that look alike" });
                for m in &g.members {
                    println!("    {:>9}  {}x{}  {}", human(m.size), m.width, m.height, m.path.display());
                }
            }
            if rep.truncated {
                println!("\n(more exist than are shown)");
            }
            println!("\nThese are candidates: look at them before archiving anything.");
        }
        Cmd::Leaks { project } => {
            let settings = load_settings(&settings_file(&data_root(cli)));
            let Some(consent) = settings.secret_scan_consent() else {
                eprintln!("error: the secret check is switched off. It reads the text of files, so it needs your OK.\nTurn it on with:  nexus settings secret-scan on");
                std::process::exit(2);
            };
            let Scanned { roots, walk: w, ctl, stop } = scan_for(cli, std::slice::from_ref(project));
            let rep = scan_project_for_secrets(&consent, &roots[0], &w.files, &ctl);
            stop();
            let Ok(rep) = rep else {
                eprintln!("Cancelled. Nothing was changed.");
                std::process::exit(130);
            };
            if cli.json {
                println!("{}", serde_json::to_string_pretty(&rep).unwrap());
            } else {
                println!("Checked {} files ({} skipped: binary, huge or generated).", rep.files_checked, rep.files_skipped);
                if rep.findings.is_empty() {
                    println!("No likely secrets found. (This is a hint, not a guarantee.)");
                }
                for f in &rep.findings {
                    println!("  {}:{}  [{}]", f.path.display(), f.line, f.kind);
                }
                if rep.truncated {
                    println!("  (more findings exist than are shown)");
                }
                println!("\nThe values themselves are never shown. Add `nexus-ignore` to a line to mark it as intended.");
            }
            if !rep.findings.is_empty() {
                std::process::exit(3); // lets a script or a pre-push hook stop on a finding
            }
        }
        Cmd::Settings { action } => {
            let file = settings_file(&data_root(cli));
            let mut s = load_settings(&file);
            match action {
                SettingsCmd::Show => {
                    if cli.json {
                        println!("{}", serde_json::to_string_pretty(&s).unwrap());
                    } else {
                        println!("secret check (reads file text): {}", if s.secret_scan_enabled { "ON" } else { "off" });
                        println!("weekly summary (app only):       {}", if s.weekly_summary_enabled { "on" } else { "off" });
                    }
                }
                SettingsCmd::Export { file: out, rules_file } => {
                    let rules = load_rules(&rules_file.clone().unwrap_or_else(rules_file_path)).unwrap_or_else(|e| fail(&e));
                    let text = export_bundle(&rules, &load_pins(&pins_file(&data_root(cli))), &protected_or_stop(cli), &s);
                    match write_export(out, &text) {
                        Ok(p) if p == *out => println!("Saved {}", p.display()),
                        Ok(p) => println!("{} already exists, so it was saved as {}", out.display(), p.display()),
                        Err(e) => fail(&format!("could not save: {e}")),
                    }
                }
                SettingsCmd::Import { file: input, rules_file } => {
                    let md = std::fs::metadata(input).unwrap_or_else(|e| fail(&format!("could not read that file: {e}")));
                    if md.len() > MAX_BUNDLE_BYTES as u64 {
                        fail("that file is too big to be a NEXUS settings file.");
                    }
                    let text = String::from_utf8({
                        use std::io::Read;
                        let mut v = Vec::new();
                        std::fs::File::open(input)
                            .and_then(|f| f.take(MAX_BUNDLE_BYTES as u64 + 1).read_to_end(&mut v))
                            .unwrap_or_else(|e| fail(&format!("could not read that file: {e}")));
                        if v.len() > MAX_BUNDLE_BYTES {
                            fail("that file is too big to be a NEXUS settings file.");
                        }
                        v
                    })
                    .unwrap_or_else(|_| fail("that is not a NEXUS settings file."));
                    let rpath = rules_file.clone().unwrap_or_else(rules_file_path);
                    let mut rules = load_rules(&rpath).unwrap_or_else(|e| fail(&e));
                    let (pf, prf) = (pins_file(&data_root(cli)), protected_file(&data_root(cli)));
                    let (mut pins, mut prot) = (load_pins(&pf), protected_or_stop(cli));
                    let rep = import_bundle(&text, &mut rules, &mut pins, &mut prot, &mut s).unwrap_or_else(|e| fail(&e));
                    if rep.rules_added > 0 {
                        save_rules(&rpath, &rules).unwrap_or_else(|e| fail(&e));
                    }
                    if rep.pins_added > 0 {
                        save_pins(&pf, &pins).unwrap_or_else(|e| fail(&format!("could not save: {e}")));
                    }
                    if rep.protected_added > 0 {
                        save_protected(&prf, &prot).unwrap_or_else(|e| fail(&format!("could not save: {e}")));
                    }
                    if rep.channel_set {
                        let ch = s.update_channel;
                        update_settings(&file, |x| x.update_channel = ch).unwrap_or_else(|e| fail(&format!("could not save: {e}")));
                    }
                    println!(
                        "Added {} rules (switched off), {} pinned and {} protected folders. Skipped {} rules; {} folders are not on this computer.",
                        rep.rules_added, rep.pins_added, rep.protected_added, rep.rules_skipped, rep.folders_missing
                    );
                }
                SettingsCmd::SecretScan { state } => {
                    let on = state == "on";
                    if on && !s.secret_scan_enabled {
                        // Consent must be given by a person at a terminal. A script with no
                        // terminal cannot switch it on.
                        if !std::io::stdin().is_terminal() {
                            fail("the secret check can only be switched on by answering a question at a terminal.");
                        }
                        eprintln!("The secret check reads the TEXT of files inside a project you choose, to look for passwords, keys and tokens.\nNothing leaves this computer, and the matched text is never shown or saved: only the file, the line and the kind.");
                        eprint!("Allow it? Type yes to confirm: ");
                        let mut line = String::new();
                        let _ = std::io::stdin().read_line(&mut line);
                        if line.trim() != "yes" {
                            fail("not confirmed; the secret check stays off.");
                        }
                    }
                    s.secret_scan_enabled = on;
                    if let Err(e) = save_settings(&file, &s) {
                        fail(&format!("could not save the setting: {e}"));
                    }
                    println!("Secret check is now {}.", if on { "ON" } else { "off" });
                }
            }
        }
        Cmd::Verify { original, copy } => {
            let ctl = Arc::new(ScanControl::new());
            {
                let c = Arc::clone(&ctl);
                let _ = ctrlc::set_handler(move || {
                    if c.is_cancelled() {
                        std::process::exit(130);
                    }
                    c.cancel();
                });
            }
            let stop = start_progress(Arc::clone(&ctl), !cli.json && std::io::stderr().is_terminal() && ansi_ok());
            let res = verify_copy(original, copy, &ctl);
            stop();
            let rep = match res {
                Ok(r) => r,
                Err(e) if e == "cancelled" => {
                    eprintln!("Cancelled. Nothing was changed.");
                    std::process::exit(130);
                }
                Err(e) => {
                    eprintln!("error: {e}");
                    std::process::exit(2);
                }
            };
            if cli.json {
                println!("{}", serde_json::to_string_pretty(&rep).unwrap());
            } else {
                println!("{}\n", verify_headline(&rep));
                let section = |title: &str, list: &[Difference]| {
                    if list.is_empty() {
                        return;
                    }
                    println!("{title} ({}):", list.len());
                    for d in list.iter().take(50) {
                        println!("  {}  ({})", d.path, d.detail);
                    }
                    if list.len() > 50 {
                        println!("  ... and {} more (use --json for the full list)", list.len() - 50);
                    }
                    println!();
                };
                section("Missing from the copy", &rep.missing);
                section("Different content", &rep.different);
                section("Only in the copy", &rep.extra);
                section("Could not be checked", &rep.unchecked);
                for f in rep.unreadable_folders.iter().take(10) {
                    println!("could not read folder: {f}");
                }
                println!("Compared by content (BLAKE3). Nothing was changed in either folder.");
            }
            if !rep.identical {
                std::process::exit(1);
            }
        }
        Cmd::Find { query, archive, limit } => {
            let root = archive.clone().unwrap_or_else(default_archive_dir);
            let hits = search_archived(&root, query, *limit);
            if cli.json {
                println!("{}", serde_json::to_string_pretty(&hits).unwrap());
                return;
            }
            if hits.is_empty() {
                println!("Nothing archived matches \"{query}\" in {}.", root.display());
                return;
            }
            for h in &hits {
                println!("{}  {}", human(h.size), h.original.display());
                if h.missing {
                    println!("    archived copy is MISSING: {}", h.archived.display());
                } else {
                    println!("    now at {}", h.archived.display());
                }
                println!("    restore: nexus undo-file \"{}\" {} \"{}\"", root.display(), h.batch_id, h.original.display());
            }
            println!("\n{} found. Restoring never overwrites a file that is already in the original place.", hits.len());
        }
        Cmd::Rebuildable { paths, days, min_mb } => {
            let roots = check_paths(paths);
            let ctl = Arc::new(ScanControl::new());
            {
                let c = Arc::clone(&ctl);
                let _ = ctrlc::set_handler(move || {
                    if c.is_cancelled() {
                        std::process::exit(130);
                    }
                    c.cancel();
                });
            }
            let prot = protected_or_stop(cli);
            let rep = match find_rebuildable(&roots, now, *days, min_mb.saturating_mul(1024 * 1024), &ctl) {
                Ok(mut r) => {
                    r.items.retain(|i| !prot.covers(&i.path) && !prot.covers(&i.project));
                    r.total_bytes = r.items.iter().fold(0u64, |a, i| a.saturating_add(i.bytes));
                    r
                }
                Err(e) if e == "cancelled" => {
                    eprintln!("Cancelled. Nothing was changed.");
                    std::process::exit(130);
                }
                Err(e) => {
                    eprintln!("error: {e}");
                    std::process::exit(2);
                }
            };
            if cli.json {
                println!("{}", serde_json::to_string_pretty(&rep).unwrap());
                return;
            }
            if rep.items.is_empty() {
                println!("No rebuildable folders of at least {min_mb} MB in projects idle for {days}+ days.");
            }
            for i in &rep.items {
                println!("{:>10}  {}{}", human(i.bytes), i.path.display(), if i.size_is_lower_bound { "  (at least; part could not be read)" } else { "" });
                println!("            idle {} days; rebuild with: {}", i.days_idle, i.regenerate);
            }
            if !rep.items.is_empty() {
                println!("\nTotal {} that could be made again. NEXUS never deletes: remove a folder yourself only if you are happy to run the command above when you need it.", human(rep.total_bytes));
            }
            if rep.age_unknown > 0 {
                println!("{} folder(s) left out because the project's age could not be established.", rep.age_unknown);
            }
            if !rep.unreadable_folders.is_empty() {
                println!("warning: {} folder(s) could not be read, so the list may be incomplete.", rep.unreadable_folders.len());
            }
        }
        Cmd::Report { paths, kind } => {
            let Scanned { roots, walk: w, ctl, stop } = scan_for(cli, paths);
            let mut cache = HashCache::open(&cli.cache.clone().unwrap_or_else(default_cache)).unwrap_or_else(|_| HashCache::memory());
            let needs_hash = !matches!(kind.as_str(), "large" | "folders");
            let dupes = if needs_hash {
                match find_duplicates_with(&w.files, &mut cache, 1, &ctl) {
                    Ok(d) => d,
                    Err(_) => {
                        stop();
                        eprintln!("Cancelled. Nothing was changed.");
                        std::process::exit(130);
                    }
                }
            } else {
                Default::default()
            };
            stop();
            let _ = cache.flush();
            let groups: Vec<&DupeGroup> = dupes.groups.iter().filter(|g| !g.noise).collect();
            let wasted = groups.iter().fold(0u64, |a, g| a.saturating_add(g.wasted_bytes));
            let bytes = w.files.iter().fold(0u64, |a, f| a.saturating_add(f.size));
            let projects = find_projects(&w.files, &w.git_roots).len();
            match kind.as_str() {
                "duplicates" | "large" | "folders" => {
                    let ex = match kind.as_str() {
                        "duplicates" => export_duplicates_csv(&dupes.groups, false),
                        "large" => export_large_files_csv(&w.files, MAX_EXPORT_ROWS),
                        _ => export_folders_csv(&biggest_folders(&w.files, &roots, 10)),
                    };
                    print!("{}", ex.text);
                    if ex.truncated {
                        eprintln!("note: the list was cut short; more rows exist than are shown.");
                    }
                }
                _ if cli.json => println!(
                    "{}",
                    serde_json::to_string_pretty(&serde_json::json!({
                        "roots": roots, "files": w.files.len(), "bytes": bytes, "duplicate_sets": groups.len(), "wasted_bytes": wasted, "projects": projects,
                    }))
                    .unwrap()
                ),
                _ => print!(
                    "{}",
                    export_summary_text(&SummaryInput {
                        roots: roots.clone(),
                        files: w.files.len(),
                        bytes,
                        wasted,
                        groups: groups.len(),
                        projects,
                        taken_at: now
                    })
                ),
            }
        }
        Cmd::Old { paths, min_mb, days } => {
            let Scanned { walk: w, stop, .. } = scan_for(cli, paths);
            stop();
            let r = find_old_large(&w.files, now, (*min_mb).min(1 << 30).saturating_mul(1024 * 1024), (*days).min(100_000));
            if cli.json {
                println!("{}", serde_json::to_string_pretty(&r).unwrap());
                return;
            }
            println!("== {} big files untouched for {} days or more ({}) ==", r.total, days, human(r.total_bytes));
            for f in &r.files {
                println!("{:>9}  {:>5} days  {}", human(f.size), f.age_days, f.path.display());
            }
            if r.total > r.files.len() {
                println!("... and {} more not listed", r.total - r.files.len());
            }
            if r.unknown_age > 0 {
                println!("{} big files have no usable date, so their age is unknown and they are not listed.", r.unknown_age);
            }
            println!("\nNothing was changed. Archive from the app, where you preview first and can undo.");
        }
        Cmd::CheckArchive { archive } => {
            let dir = canonical_or_self(&archive.clone().unwrap_or_else(default_archive_dir));
            let ctl = Arc::new(ScanControl::new());
            {
                let c = Arc::clone(&ctl);
                let _ = ctrlc::set_handler(move || {
                    if c.is_cancelled() {
                        std::process::exit(130);
                    }
                    c.cancel();
                });
            }
            let r = match check_archive(&dir, &ctl) {
                Ok(r) => r,
                Err(_) => {
                    eprintln!("Cancelled. Nothing was changed.");
                    std::process::exit(130);
                }
            };
            let bad = r.missing.len() + r.changed.len() + r.unreadable.len();
            if cli.json {
                println!("{}", serde_json::to_string_pretty(&r).unwrap());
            } else {
                println!("Checked {} in {}", if r.files == 1 { "1 file".to_string() } else { format!("{} files", r.files) }, dir.display());
                for (label, list) in [("MISSING", &r.missing), ("CHANGED", &r.changed), ("UNREADABLE", &r.unreadable)] {
                    for p in list {
                        println!("  {label}  {}  ({})", p.path.display(), p.detail);
                    }
                }
                if r.truncated {
                    println!("  (more problems exist than are listed)");
                }
                if r.newly_fingerprinted > 0 {
                    println!("{} files were fingerprinted for the first time; later checks compare against that.", r.newly_fingerprinted);
                }
                if r.rule_batches_skipped > 0 {
                    println!("{} batches made by auto-organize rules were not checked (their files live in folders you chose).", r.rule_batches_skipped);
                }
                if bad == 0 {
                    println!("All {} are there and unchanged.", if r.files == 1 { "1 file".to_string() } else { format!("{} files", r.files) });
                } else {
                    println!("\n{bad} problem(s). Nothing was changed or repaired.");
                }
            }
            if bad > 0 {
                std::process::exit(1);
            }
        }
        Cmd::Protect { action } => {
            let file = protected_file(&data_root(cli));
            let mut p = protected_or_stop(cli);
            match action {
                ProtectCmd::List => {
                    if cli.json {
                        println!("{}", serde_json::to_string_pretty(&p).unwrap());
                    } else if p.paths.is_empty() {
                        println!("No protected folders.");
                    }
                    if !cli.json {
                        for x in &p.paths {
                            println!("{}", x.display());
                        }
                    }
                }
                ProtectCmd::Add { folder } => {
                    if let Err(e) = add_protected(&mut p, folder) {
                        fail(&e);
                    }
                    if let Err(e) = save_protected(&file, &p) {
                        fail(&format!("could not save: {e}"));
                    }
                    println!("Protected: {}", folder.display());
                }
                ProtectCmd::Remove { folder } => {
                    remove_protected(&mut p, folder);
                    if let Err(e) = save_protected(&file, &p) {
                        fail(&format!("could not save: {e}"));
                    }
                    println!("No longer protected: {}", folder.display());
                }
            }
        }
        Cmd::Tidy { paths } => {
            let roots = check_paths(paths);
            let ctl = Arc::new(ScanControl::new());
            {
                let c = Arc::clone(&ctl);
                let _ = ctrlc::set_handler(move || {
                    if c.is_cancelled() {
                        std::process::exit(130);
                    }
                    c.cancel();
                });
            }
            let prot = protected_or_stop(cli);
            let rep = match find_tidy(&roots, &ctl) {
                Ok(mut r) => {
                    r.items.retain(|i| !prot.covers(&i.path));
                    r.empty_folders = r.items.iter().filter(|i| i.kind == TidyKind::EmptyFolder).count();
                    r.zero_byte_files = r.items.iter().filter(|i| i.kind == TidyKind::ZeroByteFile).count();
                    r.broken_links = r.items.iter().filter(|i| i.kind == TidyKind::BrokenLink).count();
                    r
                }
                Err(e) if e == "cancelled" => {
                    eprintln!("Cancelled. Nothing was changed.");
                    std::process::exit(130);
                }
                Err(e) => {
                    eprintln!("error: {e}");
                    std::process::exit(2);
                }
            };
            if cli.json {
                println!("{}", serde_json::to_string_pretty(&rep).unwrap());
                return;
            }
            println!("{}\n", tidy_headline(&rep));
            for i in &rep.items {
                let tag = match i.kind {
                    TidyKind::BrokenLink => "broken link ",
                    TidyKind::ZeroByteFile => "empty file  ",
                    TidyKind::EmptyFolder => "empty folder",
                };
                println!("[{tag}] {}", i.path.display());
                if let Some(t) = &i.target {
                    println!("               points at: {t}");
                }
                if i.kind == TidyKind::EmptyFolder && i.note.starts_with("Holds") {
                    println!("               {}", i.note);
                }
            }
            if !rep.items.is_empty() {
                println!("\nNothing was changed. To remove any of these, use your file manager; NEXUS only lists them.");
            }
            for f in rep.unreadable_folders.iter().take(10) {
                println!("could not read folder: {f}");
            }
        }
        Cmd::DiskMap { folder, root, top } => {
            let look = root.clone().unwrap_or_else(|| folder.clone());
            let roots = check_paths(std::slice::from_ref(&look));
            let Scanned { walk: w, stop, .. } = scan_for(cli, &[look]);
            stop();
            let target = nexus_core::canonicalize(folder).unwrap_or_else(|_| folder.clone());
            let Some(m) = disk_map(&w.files, &roots, &target) else {
                eprintln!("error: {} is not inside the scanned folder.", folder.display());
                std::process::exit(2);
            };
            if cli.json {
                println!("{}", serde_json::to_string_pretty(&m).unwrap());
                return;
            }
            println!("{}  ({} in {} files)\n", m.folder.display(), human(m.total_bytes), m.total_files);
            if m.entries.is_empty() {
                println!("Nothing in this folder.");
            }
            for e in m.entries.iter().take((*top).clamp(1, 200)) {
                let pct = if m.total_bytes == 0 { 0.0 } else { e.bytes as f64 * 100.0 / m.total_bytes as f64 };
                println!("{:>10} {:>5.1}%  {}{}", human(e.bytes), pct, e.name, if e.is_folder { format!("/  ({} files)", e.files) } else { String::new() });
            }
            if m.other_count > 0 {
                println!("{:>10}         ... and {} smaller entries", human(m.other_bytes), m.other_count);
            }
        }
        Cmd::UndoFile { archive, batch_id, original } => match undo_file(archive, batch_id, original) {
            Ok(r) if cli.json => {
                println!("{}", serde_json::to_string_pretty(&r).unwrap());
                if r.restored == 0 {
                    std::process::exit(1);
                }
            }
            Ok(r) => {
                println!("Restored {} file.", r.restored);
                for f in &r.failed {
                    println!("  NOT RESTORED {}  ({}); it stays where it is", f.path.display(), f.reason);
                }
                if r.restored == 0 {
                    std::process::exit(1);
                }
            }
            Err(e) => fail(&e),
        },
        _ => unreachable!(),
    }
}

/// "3 days ago" style, for the terminal.
fn agoline(mtime: i64, now: i64) -> String {
    let d = now.saturating_sub(mtime).max(0);
    match d {
        0..=59 => "just now".into(),
        60..=3599 => format!("{} min ago", d / 60),
        3600..=86_399 => format!("{} h ago", d / 3600),
        _ => format!("{} d ago", d / 86_400),
    }
}

fn run_rules(action: &RulesCmd, file: Option<PathBuf>, json: bool, prot: &Protected) {
    let path = file.unwrap_or_else(rules_file_path);
    match action {
        RulesCmd::Init => {
            if path.exists() {
                eprintln!("error: {} already exists; not overwriting it.", path.display());
                std::process::exit(1);
            }
            if let Err(e) = save_rules(&path, &example_rules()) {
                eprintln!("error: {e}");
                std::process::exit(1);
            }
            println!("Wrote {}\nAll starter rules are OFF. Edit the file, set \"enabled\": true, then run `nexus rules preview`.", path.display());
        }
        RulesCmd::List => {
            let set = load_rules(&path).unwrap_or_else(|e| {
                eprintln!("error: {e}");
                std::process::exit(1);
            });
            if json {
                println!("{}", serde_json::to_string_pretty(&set).unwrap());
                return;
            }
            if set.rules.is_empty() {
                println!("No rules in {} (create a starter file with `nexus rules init`).", path.display());
            }
            for r in &set.rules {
                println!("{} {}\n    {} -> {}", if r.enabled { "[on ]" } else { "[off]" }, r.name, r.watch, r.move_to);
            }
        }
        RulesCmd::Preview | RulesCmd::Apply { .. } => {
            let set = load_rules(&path).unwrap_or_else(|e| {
                eprintln!("error: {e}");
                std::process::exit(1);
            });
            let files = list_watched_files(&set);
            let plan = plan_rules_protected(&set, &files, now_unix(), prot);
            if json {
                println!("{}", serde_json::to_string_pretty(&plan).unwrap());
                if !matches!(action, RulesCmd::Apply { .. }) {
                    return;
                }
            } else {
                println!("== Rules preview: {} files, {} ==", plan.moves.len(), human(plan.total_bytes));
                for m in &plan.moves {
                    println!("  [{}] {}\n      -> {}", m.rule, m.from.display(), m.to.display());
                }
                for s in &plan.skipped {
                    println!("  SKIPPED {}  ({})", s.path.display(), s.reason);
                }
                for e in &plan.rule_errors {
                    println!("  RULE PROBLEM: {e}");
                }
            }
            let RulesCmd::Apply { yes } = action else {
                if !json {
                    println!("\nNothing was moved. Run `nexus rules apply --yes` to move these files (nothing is deleted; undo with `nexus undo`).");
                }
                return;
            };
            if !yes {
                eprintln!("\nerror: `apply` needs --yes after you have reviewed the preview above. Nothing was moved.");
                std::process::exit(2);
            }
            if !plan.rule_errors.is_empty() {
                eprintln!("\nerror: fix the rule problems above first. Nothing was moved.");
                std::process::exit(2);
            }
            if plan.moves.is_empty() {
                println!("\nNothing to move.");
                return;
            }
            let journal = canonical_or_self(&default_archive_dir());
            match execute_rule_plan(&plan, &journal) {
                Ok(r) => {
                    println!("\nMoved {} files. Batch id: {}", r.moved, r.batch_id);
                    for f in &r.failed {
                        println!("  FAILED {}  ({})", f.path.display(), f.reason);
                    }
                    println!("Undo with: nexus undo \"{}\" {}", journal.display(), r.batch_id);
                }
                Err(e) => {
                    eprintln!("error: {e}");
                    std::process::exit(1);
                }
            }
        }
    }
}

fn show_dupes(d: &DupeReport, hide_noise: bool) {
    let groups: Vec<&DupeGroup> = d.groups.iter().filter(|g| !(hide_noise && g.noise)).collect();
    let hidden = d.groups.len() - groups.len();
    let wasted: u64 = groups.iter().map(|g| g.wasted_bytes).sum();
    println!(
        "== True duplicates: {} groups, {} reclaimable ==\n(stats: {} candidates, {} partial / {} full hashes computed, {} unreadable{})",
        groups.len(),
        human(wasted),
        d.files_considered,
        d.partial_hashed,
        d.full_hashed,
        d.unreadable.len(),
        if hidden > 0 { format!("; {hidden} system/cache groups hidden, use --show-noise") } else { String::new() }
    );
    for g in groups.iter().take(50) {
        println!("\n  {} each, {} copies{}", human(g.size), g.paths.len(), if g.noise { "  [noise]" } else { "" });
        for p in &g.paths {
            println!("    {}", p.display());
        }
    }
    println!();
}

fn run_archive(roots: &[PathBuf], to: Option<PathBuf>, yes: bool, files: &[PathBuf], json: bool, prot: &Protected) {
    let roots = check_paths(roots);
    let archive = to.unwrap_or_else(|| roots[0].join("_Archive"));
    let archive = canonical_or_self(&archive);
    if files.is_empty() {
        eprintln!("error: list the files to archive (absolute paths).");
        std::process::exit(2);
    }
    let plan = plan_archive_protected(files, &roots, &archive, prot);
    if json && !yes {
        println!("{}", serde_json::to_string_pretty(&plan).unwrap());
        return;
    }
    println!("== Archive preview: {} files, {} -> {} ==", plan.moves.len(), human(plan.total_bytes), archive.display());
    for m in &plan.moves {
        println!("  {}\n    -> {}", m.from.display(), m.to.display());
    }
    for r in &plan.rejected {
        println!("  SKIPPED {}  ({})", r.path.display(), r.reason);
    }
    if !yes {
        println!("\nNothing was moved. Re-run with --yes to move these files (nothing is deleted; undo with `nexus undo`).");
        return;
    }
    if plan.moves.is_empty() {
        println!("\nNothing to move.");
        return;
    }
    match execute_archive(&plan, &archive) {
        Ok(r) => {
            println!("\nMoved {} files. Batch id: {}", r.moved, r.batch_id);
            for f in &r.failed {
                println!("  FAILED {}  ({})", f.path.display(), f.reason);
            }
            println!("Undo with: nexus undo \"{}\" {}", archive.display(), r.batch_id);
        }
        Err(e) => {
            eprintln!("error: {e}");
            std::process::exit(1);
        }
    }
}

/// Prints one self-updating progress line on stderr (only on a terminal and not in
/// --json mode, so piped output and scripts stay clean). Returns a stop handle.
/// Whether this terminal understands ANSI escapes. Always on macOS/Linux; on Windows only
/// inside Windows Terminal / VS Code / ConEmu, or when the user opted in with a TERM value.
fn ansi_ok() -> bool {
    if !cfg!(windows) {
        return true;
    }
    ["WT_SESSION", "ConEmuANSI", "ANSICON", "TERM_PROGRAM"].iter().any(|k| std::env::var_os(k).is_some())
        || std::env::var("TERM").map(|t| !t.is_empty()).unwrap_or(false)
}

fn start_progress(ctl: Arc<ScanControl>, enabled: bool) -> impl FnOnce() {
    let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let handle = if enabled {
        let (stop2, ctl2) = (Arc::clone(&stop), ctl);
        Some(std::thread::spawn(move || {
            while !stop2.load(std::sync::atomic::Ordering::Relaxed) {
                let p = ctl2.snapshot();
                let line = match p.phase {
                    Phase::Walking => format!("Scanning folders... {} files found", p.files_found),
                    Phase::HashingQuick | Phase::HashingFull => {
                        let pct = if p.bytes_total > 0 { (p.bytes_done as f64 / p.bytes_total as f64 * 100.0).min(100.0) } else { 100.0 };
                        let kind = if p.phase == Phase::HashingFull { "Verifying" } else { "Checking" };
                        format!("{kind} {}/{} files, {:.0}%  (Ctrl-C to cancel)", p.done, p.total, pct)
                    }
                    _ => String::new(),
                };
                if !line.is_empty() {
                    eprint!("\r\x1b[2K{line}");
                }
                std::thread::sleep(Duration::from_millis(120));
            }
            eprint!("\r\x1b[2K");
        }))
    } else {
        None
    };
    move || {
        stop.store(true, std::sync::atomic::Ordering::Relaxed);
        if let Some(h) = handle {
            let _ = h.join();
        }
    }
}

/// `nexus scan | head` closes our output early. Rust ignores SIGPIPE, so a closed pipe makes the
/// next `println!` panic with a backtrace hint. Every other command-line tool exits quietly then,
/// so restore that. (Windows has no SIGPIPE; there a closed pipe is a write error, handled below.)
fn quiet_on_closed_pipe() {
    #[cfg(unix)]
    unsafe {
        // SAFETY: setting a signal's disposition to the default is always valid, and nothing else
        // in this program installs a SIGPIPE handler.
        libc::signal(libc::SIGPIPE, libc::SIG_DFL);
    }
    // On every system: if a panic message is about a broken pipe, leave without the noise.
    let default = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let text = info.to_string();
        if is_closed_pipe_message(&text) {
            std::process::exit(0);
        }
        default(info);
    }));
}

fn main() {
    quiet_on_closed_pipe();
    let cli = Cli::parse();

    // The newer read-only tools and the settings.
    if matches!(
        cli.cmd,
        Cmd::Search { .. }
            | Cmd::Recent { .. }
            | Cmd::Hygiene { .. }
            | Cmd::Backup { .. }
            | Cmd::Images { .. }
            | Cmd::Leaks { .. }
            | Cmd::Settings { .. }
            | Cmd::UndoFile { .. }
            | Cmd::Verify { .. }
            | Cmd::Find { .. }
            | Cmd::Rebuildable { .. }
            | Cmd::Tidy { .. }
            | Cmd::DiskMap { .. }
            | Cmd::Report { .. }
            | Cmd::Old { .. }
            | Cmd::CheckArchive { .. }
            | Cmd::Protect { .. }
    ) {
        return run_tools(&cli);
    }

    // Commands that do not scan.
    match &cli.cmd {
        Cmd::Rules { action, file } => return run_rules(action, file.clone(), cli.json, &protected_or_stop(&cli)),
        Cmd::Archive { root, to, yes, files } => return run_archive(root, to.clone(), *yes, files, cli.json, &protected_or_stop(&cli)),
        Cmd::Batches { archive } => {
            let b = list_batches(archive);
            if cli.json {
                println!("{}", serde_json::to_string_pretty(&b).unwrap());
            } else if b.is_empty() {
                println!("No batches in {}", archive.display());
            }
            for j in b {
                println!("{}  {} files{}", j.batch_id, j.files().len(), if j.undone { "  (undone)" } else { "" });
            }
            return;
        }
        Cmd::Undo { archive, batch_id } => {
            match undo_batch(archive, batch_id) {
                Ok(r) if cli.json => println!("{}", serde_json::to_string_pretty(&r).unwrap()),
                Ok(r) => {
                    println!("Restored {} files.", r.restored);
                    for f in &r.failed {
                        println!("  NOT RESTORED {}  ({}); it stays safe in the archive", f.path.display(), f.reason);
                    }
                }
                Err(e) => {
                    eprintln!("error: {e}");
                    std::process::exit(1);
                }
            }
            return;
        }
        _ => {}
    }

    let cache_path = cli.cache.clone().unwrap_or_else(default_cache);
    let mut cache = HashCache::open(&cache_path).unwrap_or_else(|e| {
        eprintln!("warning: cache unavailable ({e}); continuing without it");
        HashCache::memory()
    });

    let (paths, min_size) = match &cli.cmd {
        Cmd::Scan { paths } | Cmd::Similar { paths } | Cmd::Projects { paths } | Cmd::Secrets { paths } | Cmd::Folders { paths, .. } => (paths.clone(), 1),
        Cmd::Dupes { paths, min_size } => (paths.clone(), *min_size),
        _ => unreachable!(),
    };
    let roots = check_paths(&paths);

    // Ctrl-C asks the scan to stop cleanly (keeps work already hashed in the cache).
    let ctl = Arc::new(ScanControl::new());
    {
        let c = Arc::clone(&ctl);
        let _ = ctrlc::set_handler(move || {
            if c.is_cancelled() {
                std::process::exit(130); // second Ctrl-C: leave immediately
            }
            c.cancel();
        });
    }
    // The progress line uses a "erase line" escape. Modern Windows Terminal handles it, but the
    // old console host prints it as junk, so enable it only where it is known to work.
    let show_progress = !cli.json && std::io::stderr().is_terminal() && ansi_ok();
    let stop_progress = start_progress(Arc::clone(&ctl), show_progress);

    let t = Instant::now();
    let mut w = match walk_with(&roots, &ScanOptions::default(), &ctl) {
        Ok(w) => w,
        Err(_) => {
            stop_progress();
            eprintln!("Cancelled while scanning folders. Nothing was changed.");
            std::process::exit(130);
        }
    };
    protected_or_stop(&cli).filter_walk(&mut w);
    let walk_ms = t.elapsed().as_millis();

    let is_scan = matches!(cli.cmd, Cmd::Scan { .. });
    let want = |c: &str| {
        is_scan
            || matches!(
                (&cli.cmd, c),
                (Cmd::Dupes { .. }, "dupes")
                    | (Cmd::Similar { .. }, "similar")
                    | (Cmd::Projects { .. }, "projects")
                    | (Cmd::Secrets { .. }, "secrets")
                    | (Cmd::Folders { .. }, "folders")
            )
    };

    let t = Instant::now();
    let need_dupes = want("dupes") || want("folders");
    let dupes = if need_dupes {
        match find_duplicates_with(&w.files, &mut cache, min_size, &ctl) {
            Ok(d) => Some(d),
            Err(_) => {
                stop_progress();
                let _ = cache.flush();
                eprintln!("Cancelled. Work already done was saved, so the next scan resumes quickly. Nothing was changed.");
                std::process::exit(130);
            }
        }
    } else {
        None
    };
    let hash_ms = t.elapsed().as_millis();
    stop_progress();
    let folders = match (&cli.cmd, &dupes) {
        (Cmd::Folders { min_similarity, min_files, .. }, Some(d)) => Some(find_duplicate_folders(&w.files, d, &roots, *min_similarity, *min_files)),
        (Cmd::Scan { .. }, Some(d)) => Some(find_duplicate_folders(&w.files, d, &roots, 0.8, 3)),
        _ => None,
    };
    let similar = want("similar").then(|| {
        let mut s = find_similar(&w.files);
        let near = find_near_names(&w.files, &s);
        s.extend(near);
        s
    });
    let projects = want("projects").then(|| find_projects(&w.files, &w.git_roots));
    let secrets = want("secrets").then(|| find_secret_names(&w.files));
    if let Err(e) = cache.flush() {
        eprintln!("warning: could not save cache: {e}");
    }
    let show_dupes_now = want("dupes");

    if cli.json {
        let v = serde_json::json!({
            "files_scanned": w.files.len(),
            "skipped": w.skipped,
            "duplicates": if show_dupes_now { dupes.as_ref().map(|d| serde_json::to_value(d).unwrap()) } else { None },
            "duplicate_folders": folders, "similar": similar,
            "projects": projects, "secret_name_warnings": secrets,
        });
        println!("{}", serde_json::to_string_pretty(&v).unwrap());
        return;
    }

    println!("Scanned {} files (walk {walk_ms} ms, hashing {hash_ms} ms)\n", w.files.len());
    if !w.skipped.is_empty() {
        println!("WARNING: {} folder(s) could NOT be read, so the results below may be incomplete:", w.skipped.len());
        for sk in w.skipped.iter().take(20) {
            println!("  {}  ({})", sk.path.display(), sk.reason);
        }
        if w.skipped.len() > 20 {
            println!("  ... and {} more", w.skipped.len() - 20);
        }
        println!();
    }
    if let (true, Some(d)) = (show_dupes_now, &dupes) {
        show_dupes(d, !cli.show_noise);
    }
    if let Some(f) = folders {
        println!("== Duplicate folders: {} pairs ==", f.len());
        for p in f.iter().take(30) {
            println!("\n  {:.0}% identical, {} files match, {} shared", p.similarity * 100.0, p.matched_files, human(p.shared_bytes));
            println!("    A ({} files): {}", p.files_a, p.a.display());
            println!("    B ({} files): {}", p.files_b, p.b.display());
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
            println!("  {:<32} {:<28} git:{}  {}", pr.name, pr.stack.join(", "), if pr.has_git { "yes" } else { "no " }, pr.path.display());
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
