//! Pinned folders and projects: your shortcuts. Stored in one small file in NEXUS's own data
//! folder. Pins are only ever used to open a folder in your file manager; they cannot run anything.

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

pub const MAX_PINS: usize = 24;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
#[serde(deny_unknown_fields)]
pub struct Pins {
    #[serde(default)]
    pub paths: Vec<PathBuf>,
}

pub fn pins_file(dir: &Path) -> PathBuf {
    dir.join("pins.json")
}

/// A missing file is "no pins". A damaged file is also "no pins", but the file is left as it is
/// (never overwritten by a load), so nothing is lost.
pub fn load_pins(file: &Path) -> Pins {
    let Ok(md) = std::fs::metadata(file) else { return Pins::default() };
    if md.len() > 1024 * 1024 {
        return Pins::default();
    }
    std::fs::read(file)
        .ok()
        .and_then(|b| serde_json::from_slice::<Pins>(b.strip_prefix(&[0xEF, 0xBB, 0xBF][..]).unwrap_or(&b)).ok())
        .unwrap_or_default()
}

pub fn save_pins(file: &Path, pins: &Pins) -> std::io::Result<()> {
    if let Some(p) = file.parent() {
        std::fs::create_dir_all(p)?;
    }
    let tmp = file.with_extension("json.tmp");
    std::fs::write(&tmp, serde_json::to_vec_pretty(pins).map_err(std::io::Error::other)?)?;
    crate::platform::replace_file(&tmp, file)
}

/// Add a folder. It must exist and be a folder; the same folder in another spelling is not added
/// twice; the list is capped.
pub fn add_pin(pins: &mut Pins, path: &Path) -> Result<(), String> {
    let c = crate::platform::canonicalize(path).map_err(|_| "That folder could not be found.".to_string())?;
    if !c.is_dir() {
        return Err("Only folders can be pinned.".into());
    }
    let key = crate::platform::comparable(&c);
    if pins.paths.iter().any(|p| crate::platform::comparable(p) == key) {
        return Ok(());
    }
    if pins.paths.len() >= MAX_PINS {
        return Err(format!("You can pin up to {MAX_PINS} folders. Remove one first."));
    }
    pins.paths.push(c);
    Ok(())
}

pub fn remove_pin(pins: &mut Pins, path: &Path) {
    let key = crate::platform::comparable(path);
    pins.paths.retain(|p| crate::platform::comparable(p) != key);
}
