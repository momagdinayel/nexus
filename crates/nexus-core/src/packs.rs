//! Rule packs and the Downloads tidy-up. A pack is a ready-made set of rules that is always added
//! SWITCHED OFF, so nothing can move until you review the preview and switch it on.

use crate::rules::{Rule, RuleSet};
use serde::Serialize;

#[derive(Debug, Clone, Serialize)]
pub struct PackInfo {
    pub id: &'static str,
    pub title: &'static str,
    pub about: &'static str,
    pub rules: usize,
}

struct Pack {
    id: &'static str,
    title: &'static str,
    about: &'static str,
    make: fn() -> Vec<Rule>,
}

fn rule(name: &str, watch: &str, ext: &[&str], contains: &[&str], older: Option<u32>, min_mb: Option<u64>, to: &str) -> Rule {
    Rule {
        name: name.into(),
        enabled: false, // a pack NEVER switches itself on
        watch: watch.into(),
        extensions: ext.iter().map(|s| s.to_string()).collect(),
        name_contains: contains.iter().map(|s| s.to_string()).collect(),
        older_than_days: older,
        min_size_mb: min_mb,
        move_to: to.into(),
    }
}

const PACKS: &[Pack] = &[
    Pack {
        id: "installers",
        title: "Old installers",
        about: "Installers (.dmg, .pkg, .exe, .msi) in Downloads that are two weeks old or more.",
        make: || {
            vec![
                rule("Pack: old Mac installers", "~/Downloads", &["dmg", "pkg"], &[], Some(14), None, "~/Downloads/_Review/Installers"),
                rule("Pack: old Windows installers", "~/Downloads", &["exe", "msi"], &[], Some(14), None, "~/Downloads/_Review/Installers"),
            ]
        },
    },
    Pack {
        id: "screenshots",
        title: "Old screenshots",
        about: "Screenshots on the Desktop that are a month old or more.",
        make: || {
            vec![
                rule("Pack: Mac screenshots", "~/Desktop", &["png"], &["screenshot"], Some(30), None, "~/Pictures/_Review/Screenshots"),
                rule("Pack: Mac screen recordings", "~/Desktop", &["mov"], &["screen recording"], Some(30), None, "~/Pictures/_Review/Screenshots"),
                rule("Pack: Windows screenshots", "~/Desktop", &["png"], &["snip"], Some(30), None, "~/Pictures/_Review/Screenshots"),
            ]
        },
    },
    Pack {
        id: "api-collections",
        title: "API collections",
        about: "Postman and Apidog exports lying in Downloads.",
        make: || {
            vec![
                rule("Pack: Postman exports", "~/Downloads", &["json"], &["postman"], None, None, "~/Work/API/Collections"),
                rule("Pack: Apidog exports", "~/Downloads", &["json"], &["apidog"], None, None, "~/Work/API/Collections"),
            ]
        },
    },
    Pack {
        id: "documents",
        title: "Documents in Downloads",
        about: "PDF, Word, Excel and PowerPoint files in Downloads that are a month old or more.",
        make: || {
            vec![rule(
                "Pack: old documents",
                "~/Downloads",
                &["pdf", "docx", "xlsx", "pptx"],
                &[],
                Some(30),
                None,
                "~/Documents/_Review/From Downloads",
            )]
        },
    },
    Pack {
        id: "big-files",
        title: "Big files",
        about: "Anything of 500 MB or more in Downloads that is two weeks old or more.",
        make: || vec![rule("Pack: big old files", "~/Downloads", &["zip", "iso", "mp4", "mov", "7z", "tar", "gz"], &[], Some(14), Some(500), "~/Downloads/_Review/Big files")],
    },
];

pub fn list_packs() -> Vec<PackInfo> {
    PACKS.iter().map(|p| PackInfo { id: p.id, title: p.title, about: p.about, rules: (p.make)().len() }).collect()
}

/// Add a pack's rules (switched off) to `set`. A rule whose name is already there is left alone,
/// so adding a pack twice, or after editing one of its rules, never overwrites your changes.
/// Returns how many rules were added, or `None` for an unknown pack id.
pub fn add_pack(set: &mut RuleSet, id: &str) -> Option<usize> {
    let pack = PACKS.iter().find(|p| p.id == id)?;
    let mut added = 0;
    for r in (pack.make)() {
        if !set.rules.iter().any(|x| x.name == r.name) {
            set.rules.push(r);
            added += 1;
        }
    }
    Some(added)
}

/// The Downloads tidy-up is the "documents + installers + big files" packs together, as one
/// ready-made starting point.
pub fn downloads_pack_ids() -> &'static [&'static str] {
    &["installers", "documents", "big-files"]
}
