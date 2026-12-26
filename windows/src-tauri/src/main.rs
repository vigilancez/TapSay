//! TapSay — voice input for Windows that types with simulated keystrokes.
//!
//! Resident process: global hotkey hook, tray icon, overlay bar, LAN microphone bridge.
//! There is no main window; settings is created on demand and destroyed when closed.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod ai_polish;
mod asr;
mod asr_openai;
mod asr_qwen;
mod audio;
mod autostart;
mod backup;
mod bt;
mod commands;
mod config;
mod engine;
mod history;
mod hotkey;
mod lan;
mod log;
mod overlay;
mod settings_window;
mod state;
mod theme;
mod typer;
mod winx;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use tauri::{AppHandle, Manager};
use tokio::sync::mpsc::unbounded_channel;

use config::Config;
use state::Shared;

fn main() {
    let elevated_relaunch = std::env::args().any(|a| a == "--elevated-relaunch");
    let auto_elevated = std::env::args().any(|a| a == "--auto-elevated");
    if elevated_relaunch {
        // Give the previous non-elevated instance a moment to release the single-instance lock.
        std::thread::sleep(std::time::Duration::from_millis(800));
    }
    let cfg = Config::load();
    let admin = winx::is_admin();

    if cfg.run_as_admin && !admin && !auto_elevated && !elevated_relaunch {
        if let Ok(exe) = std::env::current_exe() {
            let exe_str = exe.to_string_lossy().to_string();
            if winx::shell_runas(&exe_str, "--auto-elevated").is_ok() {
                return;
            }
            // User declined UAC: continue running as standard user instead of refusing to start.
            log::warn("auto-elevation declined by user; continuing with standard privileges");
        }
    }

    let app = tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _argv, _cwd| {
            // Second launch: just bring the settings window forward.
            settings_window::open(app);
        }))
        .setup(move |app| {
            let handle = app.handle().clone();
            let (tx, rx) = unbounded_channel();
            let mut initial_history = history::load();
            history::prune(
                &mut initial_history,
                cfg.history_limit,
                cfg.history_retention_days,
            );
            let shared = Arc::new(Shared {
                app: handle.clone(),
                cfg: Mutex::new(cfg.clone()),
                history: Mutex::new(initial_history),
                engine_tx: tx.clone(),
                lan: Mutex::new(None),
                lan_error: Mutex::new(None),
                bt: Mutex::new(None),
                bt_error: Mutex::new(None),
                quitting: AtomicBool::new(false),
            });
            app.manage(shared.clone());

            overlay::init(theme::resolve(&cfg));
            engine::start(shared.clone(), rx);
            hotkey::start(
                cfg.hotkey_vk,
                cfg.ai.active_hotkey_vk(cfg.hotkey_vk),
                cfg.rdp_hotkey_compat,
                tx,
            );
            lan::restart(&shared);
            bt::restart(&shared);
            if let Err(e) = build_tray(&handle) {
                log::error(&format!("tray icon failed: {e}"));
            }

            log::info(&format!(
                "TapSay {} started (admin={admin}, hotkey={})",
                env!("CARGO_PKG_VERSION"),
                hotkey::key_name(cfg.hotkey_vk)
            ));

            if !cfg.asr.is_configured() || elevated_relaunch {
                settings_window::open(&handle);
            }
            Ok(())
        })
        .on_window_event(|window, event| {
            // Closing settings really destroys it; the process keeps running.
            if let tauri::WindowEvent::Destroyed = event {
                hotkey::set_capture_suspended(false);
                log::info(&format!("window {} destroyed", window.label()));
            }
        })
        .invoke_handler(tauri::generate_handler![
            commands::get_state,
            commands::save_config,
            commands::list_mics,
            commands::clear_history,
            commands::reset_pairing,
            commands::retype,
            commands::begin_hotkey_capture,
            commands::finish_hotkey_capture,
            commands::test_ai_polish,
            commands::polish_history_item,
            commands::open_url,
            commands::preview_postprocess,
            commands::set_theme,
            commands::open_settings,
            commands::show_settings,
            commands::open_log_folder,
            commands::export_backup,
            commands::pick_backup_for_import,
            commands::apply_backup,
            commands::restart_as_admin,
            commands::quit_app,
        ])
        .build(tauri::generate_context!())
        .expect("failed to build TapSay");

    app.run(|app_handle, event| {
        if let tauri::RunEvent::ExitRequested { api, .. } = event {
            let quitting = app_handle
                .state::<Arc<Shared>>()
                .quitting
                .load(Ordering::SeqCst);
            if !quitting {
                // Settings was closed: keep the resident process alive.
                api.prevent_exit();
            }
        }
    });
}

fn build_tray(app: &AppHandle) -> tauri::Result<()> {
    use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
    use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};

    let settings = MenuItem::with_id(app, "settings", "设置…", true, None::<&str>)?;
    let log_item = MenuItem::with_id(app, "log", "打开日志目录", true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", "退出", true, None::<&str>)?;
    let sep = PredefinedMenuItem::separator(app)?;
    let menu = Menu::with_items(app, &[&settings, &log_item, &sep, &quit])?;

    let icon = tauri::image::Image::from_bytes(include_bytes!("../icons/tray.png"))?;

    TrayIconBuilder::with_id("main")
        .icon(icon)
        .tooltip("TapSay 语音输入")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| match event.id().as_ref() {
            "settings" => settings_window::open(app),
            "log" => {
                let _ = std::process::Command::new("explorer")
                    .arg(config::data_dir())
                    .spawn();
            }
            "quit" => {
                app.state::<Arc<Shared>>()
                    .quitting
                    .store(true, Ordering::SeqCst);
                log::info("quit requested from tray");
                app.exit(0);
            }
            other => log::warn(&format!("unknown tray action {other}")),
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                settings_window::open(tray.app_handle());
            }
        })
        .build(app)?;
    Ok(())
}
