//! Save your rules, pinned folders, protected folders and update choice to one file, and load them on
//! another computer. The file never carries the two consent switches (the secret check and the weekly
//! summary), so loading a file can never turn on something that reads file text or notifies you.
//! Imported rules arrive switched OFF; you preview them before using them.

use crate::pins::{add_pin, Pins};
use crate::protect::{add_protected, Protected};
use crate::rules::{rule_problems, Rule, RuleSet};
use crate::settings::{Settings, UpdateChannel};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

pub const MAX_BUNDLE_BYTES: usize = 1024 * 1024;
pub const MAX_BUNDLE_RULES: usize = 200;

#[derive(Serialize, Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct BundleSettings {
    #[serde(default)]
    update_channel: Option<UpdateChannel>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Bundle {
    nexus_bundle: u32,
    #[serde(default)]
    rules: Vec<Rule>,
    #[serde(default)]
    pins: Vec<PathBuf>,
    #[serde(default)]
    protected: Vec<PathBuf>,
    #[serde(default)]
    settings: BundleSettings,
}

#[derive(Debug, Clone, Serialize, Default, PartialEq, Eq)]
pub struct ImportReport {
    pub rules_added: usize,
    /// Rules not added: already there under that name, or not allowed.
    pub rules_skipped: usize,
    pub pins_added: usize,
    pub protected_added: usize,
    /// Folders that do not exist on this computer, or could not be added.
    pub folders_missing: usize,
    pub channel_set: bool,
}

pub fn export_bundle(rules: &RuleSet, pins: &Pins, prot: &Protected, settings: &Settings) -> String {
    let b = Bundle {
        nexus_bundle: 1,
        rules: rules.rules.clone(),
        pins: pins.paths.clone(),
        protected: prot.paths.clone(),
        settings: BundleSettings { update_channel: Some(settings.update_channel) },
    };
    serde_json::to_string_pretty(&b).unwrap_or_default()
}

/// Add what the file holds to what is already here. Anything wrong with the file as a whole is an error
/// and changes nothing; a single rule or folder that cannot be used is skipped and counted.
pub fn import_bundle(text: &str, rules: &mut RuleSet, pins: &mut Pins, prot: &mut Protected, settings: &mut Settings) -> Result<ImportReport, String> {
    if text.len() > MAX_BUNDLE_BYTES {
        return Err("That file is too big to be a NEXUS settings file.".into());
    }
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let b: Bundle = serde_json::from_str(text).map_err(|_| "That is not a NEXUS settings file.".to_string())?;
    if b.nexus_bundle != 1 {
        return Err("That settings file is from a version this NEXUS does not understand.".into());
    }
    if b.rules.len() > MAX_BUNDLE_RULES {
        return Err("That settings file has too many rules.".into());
    }
    let mut rep = ImportReport::default();
    for mut r in b.rules {
        let dup = rules.rules.iter().any(|x| x.name.trim().eq_ignore_ascii_case(r.name.trim()));
        if dup || !rule_problems(&r).is_empty() || rules.rules.len() >= MAX_BUNDLE_RULES {
            rep.rules_skipped += 1;
            continue;
        }
        r.enabled = false;
        rules.rules.push(r);
        rep.rules_added += 1;
    }
    // A path that names another computer (UNC) is never looked up, and no more than the caps are tried.
    let local = |p: &PathBuf| {
        let s = p.to_string_lossy();
        !(s.starts_with("\\\\") || s.starts_with("//"))
    };
    for p in b.pins.into_iter().take(200) {
        if !local(&p) {
            rep.folders_missing += 1;
            continue;
        }
        let before = pins.paths.len();
        match add_pin(pins, &p) {
            Ok(()) if pins.paths.len() > before => rep.pins_added += 1,
            Ok(()) => {}
            Err(_) => rep.folders_missing += 1,
        }
    }
    for p in b.protected.into_iter().take(200) {
        if !local(&p) {
            rep.folders_missing += 1;
            continue;
        }
        let before = prot.paths.len();
        match add_protected(prot, &p) {
            Ok(()) if prot.paths.len() > before => rep.protected_added += 1,
            Ok(()) => {}
            Err(_) => rep.folders_missing += 1,
        }
    }
    if let Some(c) = b.settings.update_channel {
        settings.update_channel = c;
        rep.channel_set = true;
    }
    Ok(rep)
}
