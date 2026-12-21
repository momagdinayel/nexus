#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

//! NEXUS desktop shell. The work is done by `nexus-core`; these modules only connect it to the window.

mod commands;
mod dropzone;
mod paths;
mod scheduler;
mod state;
#[cfg(test)]
mod tests;
mod theme;
mod tray;

/// Everything the modules share, so each one starts with one `use`.
#[allow(unused_imports)]
mod prelude {
    pub(crate) use crate::commands::archive::*;
    pub(crate) use crate::commands::checks::*;
    pub(crate) use crate::commands::info::*;
    pub(crate) use crate::commands::pins::*;
    pub(crate) use crate::commands::profiles::*;
    pub(crate) use crate::commands::reports::*;
    pub(crate) use crate::commands::rules::*;
    pub(crate) use crate::commands::scan::*;
    pub(crate) use crate::commands::search::*;
    pub(crate) use crate::commands::settings::*;
    pub(crate) use crate::commands::tools::*;
    pub(crate) use crate::dropzone::*;
    pub(crate) use crate::paths::*;
    pub(crate) use crate::scheduler::*;
    pub(crate) use crate::state::*;
    pub(crate) use crate::theme::*;
    pub(crate) use crate::tray::*;
    pub(crate) use nexus_core::platform::LockOk;
    pub(crate) use nexus_core::*;
    pub(crate) use serde::Serialize;
    pub(crate) use std::path::PathBuf;
    pub(crate) use std::sync::{Arc, Mutex};
    pub(crate) use std::time::{Duration, Instant};
    pub(crate) use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
    pub(crate) use tauri::tray::{TrayIcon, TrayIconBuilder};
    pub(crate) use tauri::{Emitter, Manager};
}
use prelude::*;

/// Builds the app with every command registered. `main` and the tests share this, so
/// the tests exercise the same IPC surface the UI uses.
fn builder<R: tauri::Runtime>() -> tauri::Builder<R> {
    tauri::Builder::<R>::new()
        .manage(ScanState::default())
        .manage(KnownProjects::default())
        .manage(LastScan::default())
        .manage(Extras::default())
        .manage(Scheduled::default())
        .manage(MonitorState::default())
        .manage(ThemeState::default())
        .manage(TrayState::default())
        .invoke_handler(tauri::generate_handler![
            monitor_status,
            monitor_refresh,
            autostart_get,
            autostart_set,
            set_window_theme,
            app_info,
            scan,
            scan_progress,
            scan_cancel,
            project_open,
            project_changes,
            home_summary,
            search,
            recent,
            reveal_known,
            pins_get,
            pins_add_pick,
            pins_add_project,
            pins_remove,
            pins_open,
            hygiene,
            compare,
            packs_list,
            packs_add,
            downloads_tidyup_add,
            archive_overview_get,
            update_check,
            update_open_page,
            update_install,
            disk_now,
            settings_get,
            settings_set_update_channel,
            whats_new_get,
            whats_new_seen,
            scan_history,
            export_report,
            protected_get,
            protected_add_pick,
            protected_remove,
            old_files_find,
            archive_check_run,
            rule_try,
            settings_export,
            settings_import,
            portable_status,
            settings_set_summary,
            settings_set_secret_scan,
            secret_check,
            backup_check_run,
            images_find,
            pick_folder,
            verify_folders,
            archive_find,
            rebuildable_find,
            tidy_find,
            disk_map_get,
            archive_undo_file,
            profiles_get,
            profiles_save,
            profiles_delete,
            profiles_scan,
            scheduled_result_take,
            pick_folders,
            archive_preview,
            archive_execute,
            archive_batches,
            archive_undo,
            reveal_in_finder,
            file_times,
            rules_get,
            rules_save,
            rules_add_examples,
            rules_preview,
            rules_apply
        ])
}

fn main() {
    builder::<tauri::Wry>()
        // A second launch (Dock click, login item, `open`) shows the running app instead.
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| show_main(app, None)))
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        // Remember the window's size and place (not whether it was hidden: a login start with --background must stay hidden).
        .plugin(
            tauri_plugin_window_state::Builder::default()
                .with_state_flags(
                    tauri_plugin_window_state::StateFlags::SIZE
                        | tauri_plugin_window_state::StateFlags::POSITION
                        | tauri_plugin_window_state::StateFlags::MAXIMIZED,
                )
                .build(),
        )
        .plugin(tauri_plugin_autostart::init(tauri_plugin_autostart::MacosLauncher::LaunchAgent, Some(vec!["--background"])))
        .setup(|app| {
            app.manage(UpdaterOn);
            // Scheduled re-scans and the weekly summary: one background pass a minute, starting a
            // little after launch so startup is not slowed. It only ever READS (a scan moves
            // nothing) and shows a notification; it does nothing at all unless a profile has a
            // schedule or the weekly summary is switched on.
            let handle = app.handle().clone();
            std::thread::spawn(move || {
                use tauri_plugin_notification::NotificationExt;
                std::thread::sleep(Duration::from_secs(45));
                loop {
                    let h = handle.clone();
                    let notify = move |title: &str, body: &str| {
                        let _ = h.notification().builder().title(title).body(body).show();
                    };
                    scheduler_tick(&handle, now_unix(), &notify);
                    std::thread::sleep(Duration::from_secs(60));
                }
            });
            // The tray is a convenience. If the system refuses it (no tray on this desktop, or a
            // broken icon), the app must still open instead of failing to start at all.
            match setup_tray(app) {
                Ok(()) => app.state::<TrayState>().0.store(true, std::sync::atomic::Ordering::Relaxed),
                Err(e) => eprintln!("NEXUS: the menu-bar / tray item is unavailable ({e}); continuing without it"),
            }
            // Started at login with --background: stay in the menu bar, no window.
            if std::env::args().any(|a| a == "--background") {
                if let Some(w) = app.get_webview_window("main") {
                    let _ = w.hide();
                }
            }
            Ok(())
        })
        // Closing the window hides it; the monitor keeps running. Quit lives in the menu.
        .on_window_event(|window, event| {
            match event {
                tauri::WindowEvent::CloseRequested { api, .. } => {
                    let tray = window.app_handle().state::<TrayState>().0.load(std::sync::atomic::Ordering::Relaxed);
                    if close_action(tray) == CloseAction::Hide {
                        api.prevent_close();
                        let _ = window.hide();
                    } // else: let the window close, which ends the app
                }
                tauri::WindowEvent::ThemeChanged(os) => on_os_theme_changed(window, *os),
                tauri::WindowEvent::DragDrop(e) => on_drag_drop(window, e),
                _ => {}
            }
        })
        .run(tauri::generate_context!())
        .expect("error while running NEXUS");
}
