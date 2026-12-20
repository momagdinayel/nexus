use crate::prelude::*;

#[derive(Serialize, Debug, PartialEq)]
pub(crate) struct AppInfo {
    pub(crate) version: String,
    pub(crate) commit: String,
    /// "macos" | "windows" | "linux"
    pub(crate) os: String,
    /// The user's home folder, so the UI can show `~` instead of `/Users/name` or `C:\Users\name`.
    pub(crate) home: String,
    /// Where archived files go, shown to the user as a real path for this OS.
    pub(crate) archive_dir: String,
}

pub(crate) fn app_info_value() -> AppInfo {
    AppInfo {
        version: env!("CARGO_PKG_VERSION").to_string(),
        commit: env!("NEXUS_GIT_SHA").to_string(),
        os: std::env::consts::OS.to_string(),
        home: home_dir().to_string_lossy().into_owned(),
        archive_dir: archive_root().to_string_lossy().into_owned(),
    }
}

#[tauri::command]
pub(crate) fn app_info() -> AppInfo {
    app_info_value()
}
