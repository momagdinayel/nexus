use crate::prelude::*;

/// Whether the tray / menu-bar item exists. Closing the window hides it ONLY if there is a tray
/// to bring it back from; otherwise the app would keep running invisibly with no way to reopen it.
#[derive(Default)]
pub(crate) struct TrayState(pub(crate) std::sync::atomic::AtomicBool);

#[derive(Debug, PartialEq)]
pub(crate) enum CloseAction {
    Hide,
    Quit,
}

pub(crate) fn close_action(tray_available: bool) -> CloseAction {
    if tray_available {
        CloseAction::Hide
    } else {
        CloseAction::Quit
    }
}

/// Holds the running monitor and the tray handle so menu text can be updated.
#[derive(Default)]
pub(crate) struct MonitorState {
    pub(crate) monitor: Mutex<Option<Monitor>>,
}

/// Status line shown in the menu and used for the tray tooltip. Pure, so it is tested.
pub(crate) fn tray_text(st: &MonitorStatus) -> (String, String) {
    if !st.problems.is_empty() {
        return ("Rules need attention".into(), "NEXUS: a rule has a problem".into());
    }
    match st.pending {
        0 => ("Nothing to organize".into(), "NEXUS: nothing to organize".into()),
        1 => ("1 file waiting to be organized".into(), "NEXUS: 1 file waiting".into()),
        n => (format!("{n} files waiting to be organized"), format!("NEXUS: {n} files waiting")),
    }
}

pub(crate) fn show_main<R: tauri::Runtime>(app: &tauri::AppHandle<R>, tab: Option<&str>) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.show();
        let _ = w.unminimize();
        let _ = w.set_focus();
        if let Some(t) = tab {
            let _ = w.emit("nexus:goto", t);
        }
    }
}

#[tauri::command]
pub(crate) fn monitor_status(state: tauri::State<'_, MonitorState>) -> MonitorStatus {
    state.monitor.lock_ok().as_ref().map(|m| m.status()).unwrap_or_default()
}

/// Called by the UI after it saved rules or applied a plan, so the count updates at once.
#[tauri::command]
pub(crate) fn monitor_refresh(state: tauri::State<'_, MonitorState>) {
    if let Some(m) = state.monitor.lock_ok().as_ref() {
        m.refresh();
    }
}

#[tauri::command]
pub(crate) fn autostart_get<R: tauri::Runtime>(app: tauri::AppHandle<R>) -> bool {
    use tauri_plugin_autostart::ManagerExt;
    app.autolaunch().is_enabled().unwrap_or(false)
}

/// Start at login is OFF until the user turns it on here.
#[tauri::command]
pub(crate) fn autostart_set<R: tauri::Runtime>(app: tauri::AppHandle<R>, enabled: bool) -> Result<bool, String> {
    use tauri_plugin_autostart::ManagerExt;
    let l = app.autolaunch();
    if enabled { l.enable() } else { l.disable() }.map_err(|e| e.to_string())?;
    l.is_enabled().map_err(|e| e.to_string())
}

pub(crate) fn setup_tray(app: &tauri::App) -> tauri::Result<()> {
    let handle = app.handle().clone();

    let status_item = MenuItem::with_id(app, "status", "Checking…", false, None::<&str>)?;
    let disk_item = MenuItem::with_id(app, "disk", "", false, None::<&str>)?;
    let open = MenuItem::with_id(app, "open", "Open NEXUS", true, None::<&str>)?;
    let review = MenuItem::with_id(app, "review", "Review and organize…", true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", "Quit NEXUS", true, Some("CmdOrCtrl+Q"))?;
    let menu =
        Menu::with_items(app, &[&status_item, &disk_item, &PredefinedMenuItem::separator(app)?, &review, &open, &PredefinedMenuItem::separator(app)?, &quit])?;

    let builder = TrayIconBuilder::with_id("nexus");
    // macOS: a black "template" image that the menu bar tints for light and dark. Windows and
    // Linux have no template images, and a black icon vanishes on a dark taskbar, so they get
    // the coloured logo, which reads on both.
    #[cfg(target_os = "macos")]
    let builder = builder.icon_templated(tauri::image::Image::from_bytes(include_bytes!("../icons/tray@2x.png"))?);
    #[cfg(not(target_os = "macos"))]
    let builder = builder.icon(tauri::image::Image::from_bytes(include_bytes!("../icons/32x32.png"))?);
    let tray: TrayIcon<tauri::Wry> = builder
        .menu(&menu)
        .show_menu_on_left_click(true)
        .tooltip("NEXUS")
        .on_menu_event(|app, ev| match ev.id().as_ref() {
            "open" => show_main(app, None),
            "review" => show_main(app, Some("rules")),
            "quit" => app.exit(0),
            _ => {}
        })
        .build(app)?;

    // The monitor thread updates the menu text and tooltip when the count changes.
    let (status_item2, tray2, h2) = (status_item.clone(), tray.clone(), handle.clone());
    let monitor = Monitor::start(rules_path(), Duration::from_millis(1500), Duration::from_secs(15 * 60), move |st| {
        let (line, tip) = tray_text(st);
        let _ = status_item2.set_text(line);
        let _ = tray2.set_tooltip(Some(tip));
        // macOS shows a short text next to the icon; nothing when there is nothing to do.
        #[cfg(target_os = "macos")]
        let _ = tray2.set_title(if st.pending > 0 && st.problems.is_empty() { Some(st.pending.to_string()) } else { None });
        let _ = h2.emit("nexus:monitor", st.clone());
    });
    *handle.state::<MonitorState>().monitor.lock_ok() = Some(monitor);

    // Disk space: checked now and then every 10 minutes, shown in the menu and the tooltip.
    let (disk_item2, tray3) = (disk_item.clone(), tray.clone());
    std::thread::spawn(move || loop {
        let (line, _tip) = disk_menu_text(&disk_status(&home_dir()));
        let _ = disk_item2.set_text(line);
        let _ = &tray3;
        std::thread::sleep(Duration::from_secs(10 * 60));
    });
    Ok(())
}
