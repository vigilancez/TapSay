//! Light/dark theme for the settings window and the native overlay.
//!
//! Two states: `dark` (default) and `light`. Any legacy `system` value in older configs
//! falls back to `dark`. The resolved value is pushed to the settings webview (which
//! flips `<html data-theme>`) and to the native overlay renderer.

use std::sync::Arc;

use tauri::{AppHandle, Emitter, Manager};

use crate::config::Config;
use crate::state::Shared;
use crate::winx;

pub const EVENT: &str = "tapsay://theme";

/// The value actually shown (`"dark"` or `"light"`).
pub fn resolve(cfg: &Config) -> &'static str {
    match cfg.theme.as_str() {
        "light" => "light",
        _ => "dark",
    }
}

pub fn current(app: &AppHandle) -> &'static str {
    let cfg = app.state::<Arc<Shared>>().cfg.lock().unwrap().clone();
    resolve(&cfg)
}

/// Pushes the resolved theme to both windows and keeps the settings title bar in sync.
pub fn apply(app: &AppHandle) {
    let resolved = current(app);
    if let Some(settings) = app.get_webview_window(crate::settings_window::LABEL) {
        let hwnd = crate::overlay::hwnd_of(&settings);
        winx::set_dark_titlebar(hwnd, resolved == "dark");
        // A flat caption instead of DWM's system grey / Mica tint.
        winx::set_caption_color(hwnd, resolved == "dark", true);
        let _ = app.emit_to(crate::settings_window::LABEL, EVENT, resolved);
    }
    emit_overlay(app);
}

/// Pushes the resolved theme to the native overlay.
pub fn emit_overlay(app: &AppHandle) {
    let resolved = current(app);
    crate::overlay::set_theme(resolved);
}
