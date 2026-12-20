use crate::prelude::*;

#[tauri::command]
pub(crate) fn settings_get() -> Settings {
    load_settings(&settings_path())
}

/// Switch the weekly summary on or off. (The secret check has its own command below, because
/// turning it ON is confirmed by the operating system, not by the interface.)
#[tauri::command]
pub(crate) fn settings_set_summary(enabled: bool) -> Result<Settings, String> {
    update_settings(&settings_path(), |s| s.weekly_summary_enabled = enabled).map_err(|e| format!("Could not save the setting: {e}"))
}

/// Ask the user to confirm, in a native window the web page cannot click, before the secret check
/// is switched on. Tests replace the answer through an environment variable that only exists in
/// test builds.
pub(crate) async fn native_confirm(title: &str, text: &str) -> bool {
    if let Some(v) = std::env::var_os("NEXUS_CONFIRM_FOR_TESTS").filter(|_| cfg!(test)) {
        return v == "yes";
    }
    let r = rfd::AsyncMessageDialog::new()
        .set_title(title)
        .set_description(text)
        .set_level(rfd::MessageLevel::Warning)
        .set_buttons(rfd::MessageButtons::YesNo)
        .show()
        .await;
    r == rfd::MessageDialogResult::Yes
}

/// Turn the secret check on (after a native confirmation) or off (immediately).
#[tauri::command]
pub(crate) async fn settings_set_secret_scan(enabled: bool) -> Result<Settings, String> {
    if enabled
        && !native_confirm(
            "Allow NEXUS to read file contents?",
            "The secret check reads the TEXT of files inside a project you choose, to look for passwords, keys and tokens before you push them.\n\nNothing leaves this computer. The matched text is never shown or saved: you only see the file, the line number and the kind of secret.\n\nYou can switch this off at any time.",
        )
        .await
    {
        return Err("The secret check stays off.".into());
    }
    update_settings(&settings_path(), |s| s.secret_scan_enabled = enabled).map_err(|e| format!("Could not save the setting: {e}"))
}

/// Choose which releases "Check for updates" offers: "stable" (final releases only) or "beta" (test versions too).
#[tauri::command]
pub(crate) fn settings_set_update_channel(channel: String) -> Result<Settings, String> {
    let ch = match channel.as_str() {
        "stable" => UpdateChannel::Stable,
        "beta" => UpdateChannel::Beta,
        _ => return Err("Unknown update channel.".into()),
    };
    update_settings(&settings_path(), |s| s.update_channel = ch).map_err(|e| format!("Could not save the setting: {e}"))
}

#[derive(Serialize)]
pub(crate) struct WhatsNew {
    pub(crate) version: String,
    /// True when the user has not yet been shown the note for this version.
    pub(crate) show: bool,
}

/// Is there a "What's new" note to show for the version that is running now?
#[tauri::command]
pub(crate) fn whats_new_get() -> WhatsNew {
    let version = env!("CARGO_PKG_VERSION").to_string();
    let show = load_settings(&settings_path()).last_seen_version.as_deref() != Some(version.as_str());
    WhatsNew { version, show }
}

/// The user closed the note: remember that this version's note was seen.
#[tauri::command]
pub(crate) fn whats_new_seen() -> Result<(), String> {
    let v = env!("CARGO_PKG_VERSION").to_string();
    update_settings(&settings_path(), |s| s.last_seen_version = Some(v)).map(|_| ()).map_err(|e| format!("Could not save the setting: {e}"))
}
