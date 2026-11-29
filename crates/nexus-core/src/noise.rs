use std::path::Path;

/// True for system, cache and temp files that are never worth a human's attention
/// in a duplicate report. Name-based only; contents are never opened.
pub fn is_noise(path: &Path) -> bool {
    let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
        return false;
    };
    let lower = name.to_lowercase();
    if matches!(
        lower.as_str(),
        ".ds_store" | "thumbs.db" | "desktop.ini" | ".localized" | "_remote.repositories"
    ) {
        return true;
    }
    if lower.starts_with("._") || lower.starts_with("~$") || lower.starts_with(".~lock") {
        return true;
    }
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_lowercase();
    matches!(
        ext.as_str(),
        "lastupdated" | "tmp" | "part" | "crdownload" | "download" | "pyc"
    )
}
