use crate::walk::FileEntry;
use serde::Serialize;
use std::collections::BTreeMap;
use std::path::PathBuf;

#[derive(Debug, Clone, Serialize)]
pub struct Project {
    pub name: String,
    pub path: PathBuf,
    pub stack: Vec<String>,
    pub has_git: bool,
}

/// True for files that mark a folder as a software project (package.json, pom.xml, ...).
pub fn is_project_marker(file_name: &str) -> bool {
    stack_for(file_name).is_some()
}

fn stack_for(file_name: &str) -> Option<&'static str> {
    Some(match file_name {
        "package.json" => "Node/JS",
        "tsconfig.json" => "TypeScript",
        "pom.xml" => "Java/Maven",
        "build.gradle" | "build.gradle.kts" | "settings.gradle" | "settings.gradle.kts" => {
            "Gradle"
        }
        "pyproject.toml" | "requirements.txt" | "setup.py" => "Python",
        "Cargo.toml" => "Rust",
        "playwright.config.ts" | "playwright.config.js" => "Playwright",
        _ => return None,
    })
}

/// Discover projects from marker files found during the walk.
/// `git_roots` comes from `WalkResult::git_roots`.
pub fn find_projects(files: &[FileEntry], git_roots: &[PathBuf]) -> Vec<Project> {
    let mut by_dir: BTreeMap<PathBuf, Vec<&'static str>> = BTreeMap::new();
    for f in files {
        let (Some(parent), Some(name)) = (f.path.parent(), f.path.file_name().and_then(|n| n.to_str()))
        else {
            continue;
        };
        if let Some(stack) = stack_for(name) {
            let entry = by_dir.entry(parent.to_path_buf()).or_default();
            if !entry.contains(&stack) {
                entry.push(stack);
            }
        }
    }
    for g in git_roots {
        by_dir.entry(g.clone()).or_default();
    }

    // Keep only top-most project dirs: nested module dirs fold into their parent.
    let dirs: Vec<PathBuf> = by_dir.keys().cloned().collect();
    let mut out = Vec::new();
    for (dir, stack) in by_dir {
        let nested = dirs.iter().any(|d| d != &dir && dir.starts_with(d));
        if nested {
            continue;
        }
        out.push(Project {
            name: dir
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default(),
            has_git: git_roots.contains(&dir),
            path: dir,
            stack: stack.into_iter().map(String::from).collect(),
        });
    }
    out
}
