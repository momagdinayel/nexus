use crate::prelude::*;

/// What the native window should look like for a theme choice. Pure, so it is tested.
///
/// `os_theme` is for the title bar and for `prefers-color-scheme`: `None` means "follow the
/// operating system", which is exactly what "Match system" must do.
///
/// `background` is NEVER `None`. Passing `None` to `set_background_color` does not mean "let
/// the page decide": Tauri then paints the webview opaque white
/// (`unwrap_or((255, 255, 255, 255))`), which put a white layer behind a dark page. So
/// "Match system" picks the light or dark colour from what the OS is using right now.
#[derive(Debug, PartialEq)]
pub(crate) struct NativeTheme {
    pub(crate) os_theme: Option<tauri::Theme>,
    /// Window and webview background; equals the page's `--bg` for the theme in effect.
    pub(crate) background: tauri::window::Color,
}

pub(crate) const BG_DARK: tauri::window::Color = tauri::window::Color(20, 23, 31, 255);
pub(crate) const BG_LIGHT: tauri::window::Color = tauri::window::Color(246, 247, 249, 255);

/// `system_theme` is what the OS is showing now (used only for "system").
pub(crate) fn native_theme(choice: &str, system_theme: tauri::Theme) -> NativeTheme {
    let (os_theme, effective) = match choice {
        "dark" => (Some(tauri::Theme::Dark), tauri::Theme::Dark),
        "light" => (Some(tauri::Theme::Light), tauri::Theme::Light),
        // "system" and anything unknown: follow the OS, but paint the colour it implies.
        _ => (None, system_theme),
    };
    let background = if effective == tauri::Theme::Dark { BG_DARK } else { BG_LIGHT };
    NativeTheme { os_theme, background }
}

/// The user's last choice, so a change of the OS theme can be re-applied without the page.
#[derive(Default)]
pub(crate) struct ThemeState(pub(crate) Mutex<String>);

/// The three things the native theme code needs from a window. A trait so the ORDER of the
/// calls (which is what a bug hid in) can be tested with a fake that behaves like the real one.
pub(crate) trait ThemeTarget {
    /// Pin the window to a theme, or `None` to hand it back to the operating system.
    fn set_os_theme(&self, t: Option<tauri::Theme>);
    /// The theme the window is showing right now. While pinned this is the PINNED theme, not
    /// the OS's; it only reflects the OS once the window has been handed back with `None`.
    fn os_theme(&self) -> tauri::Theme;
    fn set_background(&self, c: tauri::window::Color);
}

impl<R: tauri::Runtime> ThemeTarget for tauri::WebviewWindow<R> {
    fn set_os_theme(&self, t: Option<tauri::Theme>) {
        let _ = self.set_theme(t);
    }
    fn os_theme(&self) -> tauri::Theme {
        self.theme().unwrap_or(tauri::Theme::Light)
    }
    fn set_background(&self, c: tauri::window::Color) {
        let _ = self.set_background_color(Some(c));
    }
}

/// Hand the window to the right theme, THEN read what it is showing, THEN paint. Reading
/// first was a bug: coming from a pinned Dark choice back to "Match system", the read still
/// returned the pinned Dark, so a light OS got a dark native background under a light page.
pub(crate) fn apply_native_theme(w: &dyn ThemeTarget, choice: &str) {
    // `os_theme` of a NativeTheme does not depend on the OS value passed in.
    let pinned = native_theme(choice, tauri::Theme::Light).os_theme;
    w.set_os_theme(pinned);
    let showing = w.os_theme();
    w.set_background(native_theme(choice, showing).background);
}

/// Called by the UI whenever the theme choice changes.
#[tauri::command]
pub(crate) fn set_window_theme<R: tauri::Runtime>(window: tauri::WebviewWindow<R>, state: tauri::State<'_, ThemeState>, theme: String) {
    *state.0.lock_ok() = theme.clone();
    apply_native_theme(&window, &theme);
}

/// What to paint when the OS flips between light and dark. `None` = do nothing, because an
/// explicit Light/Dark choice does not follow the OS. Pure, so it is tested.
pub(crate) fn repaint_on_os_flip(saved_choice: &str, os: tauri::Theme) -> Option<tauri::window::Color> {
    match saved_choice {
        "dark" | "light" => None,
        _ => Some(native_theme("system", os).background),
    }
}

/// The OS flipped between light and dark. With "Match system" selected, repaint the native
/// background, otherwise it keeps the old colour while the page has already switched.
pub(crate) fn on_os_theme_changed<R: tauri::Runtime>(window: &tauri::Window<R>, os: tauri::Theme) {
    let app = window.app_handle();
    let choice = app.state::<ThemeState>().0.lock_ok().clone();
    if let (Some(color), Some(w)) = (repaint_on_os_flip(&choice, os), app.get_webview_window(window.label())) {
        let _ = w.set_background_color(Some(color));
    }
}
