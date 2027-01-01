//! The settings window is created on demand and destroyed when closed, so the resident
//! footprint is just the Rust background process and the native Win32 overlay.
//!
//! To avoid WebView2's white flash on creation, the window starts hidden with a native
//! background colour matching the active theme, and is revealed by the frontend right
//! after its first paint (with a short fallback timer in case the page stalls).

use std::time::Duration;
use tauri::window::Color;
use tauri::{AppHandle, Manager, WebviewUrl, WebviewWindowBuilder};

pub const LABEL: &str = "settings";

pub fn open(app: &AppHandle) {
    if let Some(w) = app.get_webview_window(LABEL) {
        let _ = w.unminimize();
        let _ = w.show();
        let _ = w.set_focus();
        return;
    }

    let bg = if crate::theme::current(app) == "light" {
        Color(238, 242, 249, 255) // #eef2f9
    } else {
        Color(27, 27, 27, 255) // #1b1b1b
    };

    let is_en = app
        .try_state::<std::sync::Arc<crate::state::Shared>>()
        .map(|s| s.cfg.lock().unwrap().is_english())
        .unwrap_or(false);
    let win_title = if is_en { "TapSay Settings" } else { "TapSay 设置" };

    // Undecorated: the page draws its own title bar (bigger logo, 42px tall). The window
    // keeps its title and app icon so the taskbar shows the localized title with the real icon.
    let built = WebviewWindowBuilder::new(app, LABEL, WebviewUrl::App("index.html".into()))
        .title(win_title)
        .inner_size(1060.0, 780.0)
        .min_inner_size(900.0, 620.0)
        .decorations(false)
        .background_color(bg)
        .visible(false)
        .center()
        .build();
    match built {
        Ok(w) => {
            crate::winx::round_corners(crate::overlay::hwnd_of(&w));
            crate::theme::apply(app);
            // Fallback in case the webview fails to call `show_settings`.
            let handle = app.clone();
            tauri::async_runtime::spawn(async move {
                tokio::time::sleep(Duration::from_millis(800)).await;
                reveal(&handle);
            });
        }
        Err(e) => crate::log::error(&format!("settings window failed: {e}")),
    }
}

/// Shows and focuses the settings window once its first frame has painted.
pub fn reveal(app: &AppHandle) {
    if let Some(w) = app.get_webview_window(LABEL) {
        if !w.is_visible().unwrap_or(false) {
            let _ = w.show();
            let _ = w.set_focus();
        }
    }
}
