//! NEXUS's own switches, stored in one small file in its data folder.
//!
//! Everything that reads file CONTENTS or tells you things on its own is OFF until you turn it on.
//! A missing, damaged or oversized settings file means "everything off": the safe answer.

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// Which releases "Check for updates" offers. Betas are the default today because every release is
/// still a beta; once a final release exists, "Stable only" skips the betas.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "lowercase")]
pub enum UpdateChannel {
    Stable,
    /// Also the answer for any word this version does not know, so a damaged value never wipes the other switches.
    #[default]
    #[serde(other)]
    Beta,
}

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
    /// Stable releases only, or betas too.
    #[serde(default)]
    pub update_channel: UpdateChannel,
    /// The app version the user was last shown the "What's new" note for. `None` = never (a first install).
    #[serde(default)]
    pub last_seen_version: Option<String>,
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
    std::fs::read(file).ok().and_then(|b| serde_json::from_slice::<Settings>(b.strip_prefix(&[0xEF, 0xBB, 0xBF][..]).unwrap_or(&b)).ok()).unwrap_or_default()
}

pub fn save_settings(file: &Path, s: &Settings) -> std::io::Result<()> {
    crate::platform::write_atomic(file, &serde_json::to_vec_pretty(s).map_err(std::io::Error::other)?)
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

static WRITE_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Change settings safely: under a lock, re-read the file as it is NOW, apply `change`, save.
///
/// Never save a copy you loaded earlier. A slow task (the weekly summary) holding an old copy
/// would otherwise write it back over a switch the user flipped meanwhile, which could turn the
/// secret check back ON without their confirmation.
pub fn update_settings(file: &Path, change: impl FnOnce(&mut Settings)) -> std::io::Result<Settings> {
    let _g = WRITE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut s = load_settings(file);
    change(&mut s);
    save_settings(file, &s)?;
    Ok(s)
}
