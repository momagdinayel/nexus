//! NEXUS's own switches, stored in one small file in its data folder.
//!
//! Everything that reads file CONTENTS or tells you things on its own is OFF until you turn it on.
//! A missing, damaged or oversized settings file means "everything off": the safe answer.

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub struct Settings {
    /// Allow the secret check to read the text of files in a project you choose. Default: off.
    #[serde(default)]
    pub secret_scan_enabled: bool,
    /// Show a short weekly summary as a system notification. Default: off.
    #[serde(default)]
    pub weekly_summary_enabled: bool,
    /// The week (days since 1970, divided by 7) for which the last summary was shown, so each week
    /// produces at most one.
    #[serde(default)]
    pub last_summary_week: Option<i64>,
}

pub fn settings_file(dir: &Path) -> PathBuf {
    dir.join("settings.json")
}

/// Fails closed: anything unreadable gives the all-off defaults, and loading never writes.
pub fn load_settings(file: &Path) -> Settings {
    let Ok(md) = std::fs::metadata(file) else { return Settings::default() };
    if md.len() > 64 * 1024 {
        return Settings::default();
    }
    std::fs::read(file)
        .ok()
        .and_then(|b| serde_json::from_slice::<Settings>(b.strip_prefix(&[0xEF, 0xBB, 0xBF][..]).unwrap_or(&b)).ok())
        .unwrap_or_default()
}

pub fn save_settings(file: &Path, s: &Settings) -> std::io::Result<()> {
    if let Some(p) = file.parent() {
        std::fs::create_dir_all(p)?;
    }
    let tmp = file.with_extension("json.tmp");
    std::fs::write(&tmp, serde_json::to_vec_pretty(s).map_err(std::io::Error::other)?)?;
    crate::platform::replace_file(&tmp, file)
}

/// Proof that the user switched the secret check on. It cannot be built any other way, and the
/// scan function demands one, so no code path can read file contents while the switch is off.
#[derive(Debug)]
pub struct SecretScanConsent(());

impl Settings {
    pub fn secret_scan_consent(&self) -> Option<SecretScanConsent> {
        self.secret_scan_enabled.then_some(SecretScanConsent(()))
    }
}
