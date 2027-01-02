//! Tauri IPC surface used by the settings window.

use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};
use tauri::{Emitter, Manager};

use crate::asr::{self, AsrEvent};
use crate::asr_deepgram;
use crate::asr_gemini;
use crate::asr_openai;
use crate::asr_qwen;
use crate::audio::{self, AudioMsg};
use crate::autostart;
use crate::backup::{self, ExportOptions};
use crate::bt;
use crate::config::{AiPolishConfig, AsrConfig, Config, NetworkConfig};
use crate::history;
use crate::hotkey;
use crate::lan;
use crate::log;
use crate::state::{Shared, SharedState};
use crate::typer;
use crate::winx;

fn snapshot(shared: &Arc<Shared>) -> serde_json::Value {
    let cfg = shared.cfg.lock().unwrap().clone();
    let items = shared.history.lock().unwrap().clone();
    let lan_error = shared.lan_error.lock().unwrap().clone();
    let bt_error = shared.bt_error.lock().unwrap().clone();
    let bt_channel = bt::active_channel(shared);
    let port = lan::active_port(shared).unwrap_or(cfg.lan_port);

    let mut paired = cfg.clone();
    paired.lan_port = port;
    let url = if cfg.lan_enabled {
        lan::pair_url(&paired)
    } else {
        String::new()
    };
    let qr = if url.is_empty() {
        String::new()
    } else {
        lan::qr_svg(&url).unwrap_or_default()
    };

    let keys: Vec<serde_json::Value> = hotkey::KEY_CHOICES
        .iter()
        .map(|(vk, name)| serde_json::json!({ "vk": vk, "name": name }))
        .collect();

    serde_json::json!({
        "config": cfg,
        "runtime": {
            "version": env!("CARGO_PKG_VERSION"),
            "admin": winx::is_admin(),
            "autostart": autostart::is_enabled(),
            "asr_configured": cfg.asr.is_configured(),
            "theme": crate::theme::resolve(&cfg),
            "language": cfg.resolved_language(),
            "hotkey_name": hotkey::key_name(cfg.hotkey_vk),
            "ai_hotkey_name": hotkey::key_name(cfg.ai.hotkey_vk),
            "data_dir": crate::config::data_dir().to_string_lossy(),
            "log_path": crate::config::data_dir().join("tapsay.log").to_string_lossy(),
        },
        "mics": audio::list_input_devices(),
        "keys": keys,
        "history": items,
        "pairing": {
            "enabled": cfg.lan_enabled,
            "port": port,
            "url": url,
            "qr": qr,
            "error": lan_error,
            "host": lan::resolve_host(&cfg).unwrap_or_default(),
        },
        "bluetooth": {
            "enabled": cfg.bt_enabled,
            "active": bt_channel.is_some(),
            "channel": bt_channel,
            "error": bt_error,
        },
        // Everything the "broadcast address" dropdown can offer, plus what "auto" resolves
        // to right now.
        "lan_addresses": lan::candidates(),
        "lan_auto_host": lan::local_ipv4().unwrap_or_default(),
        "ai_presets": crate::ai_polish::presets_meta(),
        "hardware": crate::hw_hid::status(shared),
    })
}

#[tauri::command]
pub fn get_state(state: SharedState<'_>) -> serde_json::Value {
    snapshot(state.inner())
}

#[tauri::command]
pub fn save_config(state: SharedState<'_>, config: Config) -> Result<serde_json::Value, String> {
    let shared = state.inner().clone();
    let mut cfg = config;
    cfg.ensure_secrets();
    cfg.history_limit = cfg.history_limit.clamp(20, 5000);
    if !matches!(cfg.history_retention_days, 0 | 7 | 30) {
        cfg.history_retention_days = 30;
    }
    cfg.trigger_mode = cfg.trigger_mode().to_string();
    cfg.tap_threshold_ms = cfg.tap_threshold_ms.clamp(80, 2000);
    cfg.clipboard_restore_delay_ms = cfg.clipboard_restore_delay_ms.min(2000);
    cfg.network.proxy_type = cfg.network.proxy_type().to_string();
    cfg.ai.migrate();
    cfg.ai.trigger_mode = cfg.ai.trigger_mode().to_string();
    cfg.ai.press_mode = cfg.ai.press_mode().to_string();
    cfg.ai.timeout_secs = cfg.ai.timeout_secs.clamp(3, 30);
    cfg.hardware.trigger_mode = cfg.hardware.trigger_mode().to_string();
    cfg.hardware.led_brightness = cfg.hardware.led_brightness.min(100);
    cfg.overlay_layout = cfg.overlay_layout().to_string();
    cfg.overlay_visualizer = cfg.overlay_visualizer().to_string();
    if cfg.lan_port < 1024 {
        cfg.lan_port = 47654;
    }
    for word in cfg.hotwords.iter_mut() {
        *word = word.trim().to_string();
    }
    cfg.hotwords.retain(|w| !w.is_empty());

    if cfg.autostart != autostart::is_enabled() {
        if let Err(e) = autostart::set(cfg.autostart) {
            return Err(format!("开机自启设置失败：{e:#}"));
        }
    }
    cfg.autostart = autostart::is_enabled();

    cfg.save().map_err(|e| format!("保存配置失败：{e:#}"))?;
    let active_primary = cfg.active_hotkey_vk();
    hotkey::set_hotkey(active_primary);
    hotkey::set_ai_hotkey(cfg.ai.active_hotkey_vk(active_primary));
    hotkey::set_rdp_compat(cfg.rdp_hotkey_compat);

    let (lan_changed, bt_changed) = {
        let old = shared.cfg.lock().unwrap();
        // Changing `lan_host` only updates the QR code / display address; do not kick
        // already-connected LAN clients when the listener port, toggle, and secrets are unchanged.
        let lan_c = old.lan_enabled != cfg.lan_enabled
            || old.lan_port != cfg.lan_port
            || old.pair_secret != cfg.pair_secret
            || old.pair_id != cfg.pair_id;
        let bt_c = old.bt_enabled != cfg.bt_enabled;
        (lan_c, bt_c)
    };
    let (history_limit, history_retention_days) = (cfg.history_limit, cfg.history_retention_days);
    let overlay_layout = cfg.overlay_layout();
    let overlay_visualizer = cfg.overlay_visualizer();
    *shared.cfg.lock().unwrap() = cfg;
    crate::overlay::set_style(overlay_layout, overlay_visualizer);
    {
        let mut items = shared.history.lock().unwrap();
        history::prune(&mut items, history_limit, history_retention_days);
    }
    if lan_changed {
        lan::restart(&shared);
    }
    if bt_changed {
        bt::restart(&shared);
    }
    crate::hw_hid::refresh_led();
    log::info("settings saved");
    Ok(snapshot(&shared))
}

#[tauri::command]
pub fn list_mics() -> Vec<String> {
    audio::list_input_devices()
}

#[tauri::command]
pub fn clear_history(state: SharedState<'_>) -> serde_json::Value {
    let shared = state.inner().clone();
    {
        let mut items = shared.history.lock().unwrap();
        history::clear(&mut items);
    }
    snapshot(&shared)
}

#[tauri::command]
pub fn delete_history_item(state: SharedState<'_>, id: String) -> Result<serde_json::Value, String> {
    let shared = state.inner().clone();
    let removed = {
        let mut items = shared.history.lock().unwrap();
        history::remove_by_id(&mut items, &id)
    };
    if !removed {
        return Err("该历史记录不存在".into());
    }
    Ok(snapshot(&shared))
}

#[tauri::command]
pub fn reset_pairing(state: SharedState<'_>) -> Result<serde_json::Value, String> {
    let shared = state.inner().clone();
    let mut next_cfg = shared.cfg.lock().unwrap().clone();
    next_cfg.pair_id = uuid::Uuid::new_v4().to_string();
    next_cfg.pair_secret = lan::new_secret();
    next_cfg
        .save()
        .map_err(|e| format!("保存新配对密钥失败：{e:#}"))?;
    *shared.cfg.lock().unwrap() = next_cfg;
    lan::restart(&shared);
    Ok(snapshot(&shared))
}

#[tauri::command]
pub async fn retype(state: SharedState<'_>, text: String) -> Result<(), String> {
    let shared = state.inner().clone();
    let app = shared.app.clone();
    // Get the settings window out of the way so the text lands in whatever the user
    // was actually writing in.
    if let Some(w) = app.get_webview_window(crate::settings_window::LABEL) {
        let _ = w.hide();
    }
    tokio::time::sleep(std::time::Duration::from_millis(320)).await;
    let payload = text.clone();
    let (richedit_direct, use_clipboard, restore_delay_ms) = {
        let cfg = shared.cfg.lock().unwrap();
        (
            cfg.richedit_direct_insert,
            cfg.is_clipboard_mode(),
            cfg.clipboard_restore_delay_ms,
        )
    };
    let sent = tokio::task::spawn_blocking(move || {
        typer::type_text(&payload, richedit_direct, use_clipboard, restore_delay_ms)
    })
    .await
    .unwrap_or(0);
    if let Some(w) = app.get_webview_window(crate::settings_window::LABEL) {
        let _ = w.show();
    }
    if sent == 0 {
        return Err("没有窗口接收文字（目标窗口可能以更高权限运行）".into());
    }
    Ok(())
}

#[tauri::command]
pub fn begin_hotkey_capture(target: Option<String>) {
    hotkey::begin_capture(target.as_deref() == Some("ai"));
}

#[tauri::command]
pub fn finish_hotkey_capture(
    state: SharedState<'_>,
    vk: u32,
    target: Option<String>,
) -> serde_json::Value {
    hotkey::set_capture_suspended(false);
    let is_ai = target.as_deref() == Some("ai");
    if vk == 0 {
        log::info(if is_ai {
            "ai hotkey capture cancelled"
        } else {
            "hotkey capture cancelled"
        });
        return serde_json::json!({ "vk": 0, "cancelled": true });
    }

    let shared = state.inner();
    if is_ai {
        let (conflict, active_vk) = {
            let mut cfg = shared.cfg.lock().unwrap();
            let active_primary = cfg.active_hotkey_vk();
            if active_primary != 0 && vk == active_primary {
                (true, cfg.ai.active_hotkey_vk(active_primary))
            } else {
                cfg.ai.hotkey_vk = vk;
                if let Err(e) = cfg.save() {
                    log::error(&format!("saving ai hotkey failed: {e:#}"));
                }
                (false, cfg.ai.active_hotkey_vk(active_primary))
            }
        };
        if !conflict {
            hotkey::set_ai_hotkey(active_vk);
            log::info(&format!("ai hotkey changed to vk={vk:#x}"));
        }
        serde_json::json!({
            "vk": vk,
            "name": hotkey::key_name(vk),
            "conflict": conflict,
        })
    } else {
        let ai_active = {
            let mut cfg = shared.cfg.lock().unwrap();
            cfg.hotkey_vk = vk;
            cfg.hotkey_enabled = true;
            if let Err(e) = cfg.save() {
                log::error(&format!("saving hotkey failed: {e:#}"));
            }
            cfg.ai.active_hotkey_vk(vk)
        };
        hotkey::set_hotkey(vk);
        hotkey::set_ai_hotkey(ai_active);
        log::info(&format!("hotkey changed to vk={vk:#x}"));
        serde_json::json!({
            "vk": vk,
            "name": hotkey::key_name(vk),
        })
    }
}

#[tauri::command]
pub async fn test_ai_polish(
    state: SharedState<'_>,
    ai: AiPolishConfig,
    network: Option<NetworkConfig>,
) -> Result<serde_json::Value, String> {
    let proxy = match network {
        Some(n) => n.active_proxy().to_string(),
        None => state
            .inner()
            .cfg
            .lock()
            .unwrap()
            .network
            .active_proxy()
            .to_string(),
    };
    let (output, ms) = crate::ai_polish::test_connection(&ai, &proxy).await?;
    Ok(serde_json::json!({ "output": output, "ms": ms }))
}

#[tauri::command]
pub async fn test_proxy(
    proxy_url: String,
    proxy_type: Option<String>,
) -> Result<serde_json::Value, String> {
    let resolved =
        crate::ws_proxy::resolve_proxy_url(proxy_type.as_deref().unwrap_or("http"), &proxy_url);
    let ms = crate::ws_proxy::test_proxy(&resolved)
        .await
        .map_err(|e| format!("{e:#}"))?;
    Ok(serde_json::json!({ "ms": ms }))
}

#[tauri::command]
pub async fn polish_history_item(
    state: SharedState<'_>,
    id: Option<String>,
    index: Option<usize>,
    preset: String,
) -> Result<serde_json::Value, String> {
    let shared = state.inner().clone();
    let (mut ai_cfg, proxy, target_id, raw_text) = {
        let cfg = shared.cfg.lock().unwrap();
        let items = shared.history.lock().unwrap();
        let entry = if let Some(ref target) = id {
            let trimmed = target.trim();
            items.iter().find(|e| !trimmed.is_empty() && e.id == trimmed)
        } else {
            index.and_then(|i| items.get(i))
        };
        let Some(entry) = entry else {
            return Err("该历史记录不存在".into());
        };
        let raw = entry.raw_text.clone().unwrap_or_else(|| entry.text.clone());
        (
            cfg.ai.clone(),
            cfg.network.active_proxy().to_string(),
            entry.id.clone(),
            raw,
        )
    };
    if !ai_cfg.is_configured() {
        return Err("请先在「AI 整理」页配置模型服务和 API Key".into());
    }
    let preset_id = preset.trim().to_string();
    let is_valid = matches!(preset_id.as_str(), "daily" | "formal" | "bullets" | "custom")
        || ai_cfg.custom_presets.iter().any(|p| p.id == preset_id);
    let normalized_preset = if is_valid {
        preset_id
    } else {
        "daily".to_string()
    };
    ai_cfg.preset = normalized_preset.clone();

    let polished = crate::ai_polish::polish(&ai_cfg, &raw_text, &proxy).await?;
    {
        let mut items = shared.history.lock().unwrap();
        if !history::update_polished_by_id(
            &mut items,
            &target_id,
            raw_text,
            polished,
            normalized_preset,
        ) {
            return Err("历史记录已变更或被删除，请重试".into());
        }
    }
    log::info(&format!(
        "re-polished history item id={target_id} with preset={preset}"
    ));
    Ok(snapshot(&shared))
}

/// Opens a documentation / console link in the user's browser. Only http(s) is accepted so
/// a page cannot hand us a `file:` or `shell:` target.
#[tauri::command]
pub fn open_url(url: String) -> Result<(), String> {
    let url = url.trim();
    if !(url.starts_with("https://") || url.starts_with("http://")) {
        return Err("只支持 http/https 链接".into());
    }
    log::info(&format!("opening {url} in the browser"));
    winx::shell_open(url)
}

/// Switches between `system`, `zh`, and `en`, persists it, and refreshes the tray menu.
#[tauri::command]
pub fn set_language(
    app: tauri::AppHandle,
    state: SharedState<'_>,
    language: String,
) -> serde_json::Value {
    let shared = state.inner().clone();
    let normalized = match language.as_str() {
        "zh" => "zh",
        "en" => "en",
        _ => "system",
    };
    let is_en = {
        let mut cfg = shared.cfg.lock().unwrap();
        cfg.language = normalized.to_string();
        if let Err(e) = cfg.save() {
            log::error(&format!("saving language failed: {e:#}"));
        }
        cfg.is_english()
    };
    log::info(&format!("language set to {normalized} (en={is_en})"));
    crate::refresh_tray(&app, is_en);
    if let Some(w) = app.get_webview_window(crate::settings_window::LABEL) {
        let _ = w.set_title(if is_en {
            "TapSay Settings"
        } else {
            "TapSay 设置"
        });
    }
    snapshot(&shared)
}

/// Switches between `dark` and `light`, persists it, and repaints both windows.
#[tauri::command]
pub fn set_theme(
    app: tauri::AppHandle,
    state: SharedState<'_>,
    theme: String,
) -> serde_json::Value {
    let shared = state.inner().clone();
    let normalized = match theme.as_str() {
        "light" => "light",
        _ => "dark",
    };
    {
        let mut cfg = shared.cfg.lock().unwrap();
        cfg.theme = normalized.to_string();
        if let Err(e) = cfg.save() {
            log::error(&format!("saving theme failed: {e:#}"));
        }
    }
    log::info(&format!("theme set to {normalized}"));
    crate::theme::apply(&app);
    snapshot(&shared)
}

/// Runs the real post-processing over arbitrary text so the settings page can show what
/// would actually be typed, without duplicating the rules in JavaScript.
#[tauri::command]
pub fn preview_overlay(
    app: tauri::AppHandle,
    state: SharedState<'_>,
    mode: String,
    layout: Option<String>,
    visualizer: Option<String>,
) {
    if mode == "stop" {
        crate::overlay::stop_preview();
        return;
    }
    let (def_layout, def_viz, is_en) = {
        let cfg = state.inner().cfg.lock().unwrap();
        (
            cfg.overlay_layout().to_string(),
            cfg.overlay_visualizer().to_string(),
            cfg.is_english(),
        )
    };
    let eff_layout = layout.unwrap_or(def_layout);
    let eff_viz = visualizer.unwrap_or(def_viz);
    crate::overlay::start_preview(&app, &mode, &eff_layout, &eff_viz, is_en);
}

#[tauri::command]
pub fn preview_postprocess(
    text: String,
    punctuation_to_space: bool,
    remove_trailing_period: bool,
) -> String {
    crate::engine::postprocess(
        &text,
        crate::engine::TextRules {
            punctuation_to_space,
            remove_trailing_period,
        },
    )
}

#[tauri::command]
pub fn open_settings(app: tauri::AppHandle) {
    crate::settings_window::open(&app);
}

#[tauri::command]
pub fn show_settings(app: tauri::AppHandle) {
    crate::settings_window::reveal(&app);
}

#[tauri::command]
pub fn open_log_folder() -> Result<(), String> {
    let path = crate::config::data_dir();
    std::process::Command::new("explorer")
        .arg(path)
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("打不开目录：{e}"))
}

fn settings_hwnd_raw(app: &tauri::AppHandle) -> isize {
    app.get_webview_window(crate::settings_window::LABEL)
        .map(|w| crate::overlay::hwnd_of(&w) as isize)
        .unwrap_or(0)
}

#[tauri::command]
pub async fn export_backup(
    app: tauri::AppHandle,
    state: SharedState<'_>,
    options: ExportOptions,
) -> Result<serde_json::Value, String> {
    if !options.any() {
        return Err("请至少勾选一项要导出的数据".into());
    }
    let shared = state.inner().clone();
    let is_en = shared.cfg.lock().unwrap().is_english();
    let owner = settings_hwnd_raw(&app);
    let path_opt = tokio::task::spawn_blocking(move || {
        backup::pick_save_path(owner as windows_sys::Win32::Foundation::HWND, is_en)
    })
    .await
    .map_err(|e| format!("打开保存对话框失败：{e}"))?;

    let Some(path) = path_opt else {
        return Ok(serde_json::json!({ "cancelled": true }));
    };

    let cfg = shared.cfg.lock().unwrap().clone();
    let items = shared.history.lock().unwrap().clone();
    let file = backup::build_backup(&cfg, &items, &options);
    backup::write_backup(&path, &file)?;

    let path_str = path.to_string_lossy().to_string();
    log::info(&format!("exported backup to {path_str}"));
    Ok(serde_json::json!({
        "cancelled": false,
        "path": path_str,
    }))
}

#[tauri::command]
pub async fn pick_backup_for_import(
    app: tauri::AppHandle,
    state: SharedState<'_>,
) -> Result<serde_json::Value, String> {
    let is_en = state.inner().cfg.lock().unwrap().is_english();
    let owner = settings_hwnd_raw(&app);
    let path_opt = tokio::task::spawn_blocking(move || {
        backup::pick_open_path(owner as windows_sys::Win32::Foundation::HWND, is_en)
    })
    .await
    .map_err(|e| format!("打开文件对话框失败：{e}"))?;

    let Some(path) = path_opt else {
        return Ok(serde_json::json!({ "cancelled": true }));
    };

    let file = backup::read_backup(&path)?;
    let preview = backup::preview_of(&path, &file);
    Ok(serde_json::json!({
        "cancelled": false,
        "preview": preview,
    }))
}

#[tauri::command]
pub fn apply_backup(
    app: tauri::AppHandle,
    state: SharedState<'_>,
    path: String,
) -> Result<serde_json::Value, String> {
    let shared = state.inner().clone();
    let file = backup::read_backup(std::path::Path::new(&path))?;

    let mut imported_parts: Vec<&'static str> = Vec::new();
    let mut merged_history_count = 0usize;

    let (
        history_limit,
        history_retention_days,
        new_hotkey_vk,
        theme_changed,
        hotkey_changed,
    ) = {
        let mut cfg = shared.cfg.lock().unwrap();
        let old_theme = cfg.theme.clone();
        let old_hotkey = cfg.active_hotkey_vk();

        if let Some(settings) = &file.settings {
            settings.apply_to(&mut cfg);
            imported_parts.push("应用设置");
        }
        if let Some(mut asr) = file.asr.clone() {
            asr.migrate();
            cfg.asr = asr;
            imported_parts.push("AI 服务与 API Key");
        }
        if let Some(ai) = file.ai.clone() {
            cfg.ai = ai;
            cfg.ai.migrate();
            cfg.network.proxy_type = cfg.network.proxy_type().to_string();
            cfg.ai.trigger_mode = cfg.ai.trigger_mode().to_string();
            cfg.ai.press_mode = cfg.ai.press_mode().to_string();
            cfg.ai.timeout_secs = cfg.ai.timeout_secs.clamp(3, 30);
            cfg.hardware.trigger_mode = cfg.hardware.trigger_mode().to_string();
            if !imported_parts.contains(&"AI 服务与 API Key") {
                imported_parts.push("AI 服务与 API Key");
            }
        }
        if let Some(hotwords) = &file.hotwords {
            cfg.hotwords = backup::clean_hotwords_list(hotwords);
            imported_parts.push("自定义热词");
        }

        // Preserve machine-bound autostart & all phone-mic network/Bluetooth/pairing settings.
        cfg.autostart = autostart::is_enabled();
        cfg.ensure_secrets();
        cfg.save().map_err(|e| format!("保存导入配置失败：{e:#}"))?;

        let theme_changed = old_theme != cfg.theme;
        let active_primary = cfg.active_hotkey_vk();
        let hotkey_changed = old_hotkey != active_primary;
        (
            cfg.history_limit,
            cfg.history_retention_days,
            active_primary,
            theme_changed,
            hotkey_changed,
        )
    };

    if let Some(incoming_history) = file.history {
        let mut items = shared.history.lock().unwrap();
        merged_history_count =
            history::merge(&mut items, incoming_history, history_limit, history_retention_days);
        imported_parts.push("识别历史");
    } else if file.settings.is_some() {
        let mut items = shared.history.lock().unwrap();
        history::prune(&mut items, history_limit, history_retention_days);
    }

    if hotkey_changed {
        hotkey::set_hotkey(new_hotkey_vk);
    }
    {
        let cfg = shared.cfg.lock().unwrap();
        let is_en = cfg.is_english();
        hotkey::set_ai_hotkey(cfg.ai.active_hotkey_vk(cfg.active_hotkey_vk()));
        hotkey::set_rdp_compat(cfg.rdp_hotkey_compat);
        crate::overlay::set_style(cfg.overlay_layout(), cfg.overlay_visualizer());
        crate::refresh_tray(&app, is_en);
        if let Some(w) = app.get_webview_window(crate::settings_window::LABEL) {
            let _ = w.set_title(if is_en {
                "TapSay Settings"
            } else {
                "TapSay 设置"
            });
        }
    }
    if theme_changed {
        crate::theme::apply(&app);
    }

    log::info(&format!(
        "imported backup from {path} (parts={:?}, merged_history={merged_history_count})",
        imported_parts
    ));

    Ok(serde_json::json!({
        "state": snapshot(&shared),
        "parts": imported_parts,
        "merged_history": merged_history_count,
    }))
}

#[tauri::command]
pub fn restart_as_admin(app: tauri::AppHandle, state: SharedState<'_>) -> Result<(), String> {
    if winx::is_admin() {
        return Ok(());
    }
    let exe = std::env::current_exe().map_err(|e| format!("获取程序路径失败：{e}"))?;
    let exe_str = exe.to_string_lossy().to_string();
    winx::shell_runas(&exe_str, "--elevated-relaunch")?;
    state
        .inner()
        .quitting
        .store(true, std::sync::atomic::Ordering::SeqCst);
    log::info("relaunching as administrator");
    app.exit(0);
    Ok(())
}

static MIC_TEST: OnceLock<Mutex<Option<audio::Capture>>> = OnceLock::new();

fn mic_test_slot() -> &'static Mutex<Option<audio::Capture>> {
    MIC_TEST.get_or_init(|| Mutex::new(None))
}

pub fn stop_mic_test_inner() {
    if let Ok(mut guard) = mic_test_slot().lock() {
        let _ = guard.take();
    }
}

#[tauri::command]
pub fn start_mic_test(app: tauri::AppHandle, device: Option<String>) -> Result<(), String> {
    stop_mic_test_inner();
    let device_name = device.unwrap_or_default();
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    let cap = audio::start(&device_name, tx).map_err(|e| format!("无法打开麦克风：{e:#}"))?;
    *mic_test_slot().lock().unwrap() = Some(cap);

    tauri::async_runtime::spawn(async move {
        let started = Instant::now();
        let mut last_emit = Instant::now() - Duration::from_millis(100);
        let mut peak_level: f32 = 0.0;
        while let Some(msg) = rx.recv().await {
            if started.elapsed() >= Duration::from_secs(30) {
                stop_mic_test_inner();
                let _ = app.emit(
                    "tapsay://mic-level",
                    serde_json::json!({ "level": 0.0, "stopped": true }),
                );
                break;
            }
            match msg {
                AudioMsg::Level(level) => {
                    if level > peak_level {
                        peak_level = level;
                    }
                    if last_emit.elapsed() >= Duration::from_millis(45) {
                        last_emit = Instant::now();
                        let emit_level = peak_level;
                        peak_level = 0.0;
                        let _ = app.emit(
                            "tapsay://mic-level",
                            serde_json::json!({ "level": emit_level }),
                        );
                    }
                }
                AudioMsg::Error(err) => {
                    stop_mic_test_inner();
                    let _ = app.emit(
                        "tapsay://mic-level",
                        serde_json::json!({ "level": 0.0, "stopped": true, "error": err }),
                    );
                    break;
                }
                AudioMsg::Pcm(_) => {}
            }
        }
    });
    Ok(())
}

#[tauri::command]
pub fn stop_mic_test() {
    stop_mic_test_inner();
}

#[tauri::command]
pub async fn test_asr(
    state: SharedState<'_>,
    asr: AsrConfig,
    network: Option<NetworkConfig>,
) -> Result<serde_json::Value, String> {
    let mut cfg = asr;
    cfg.migrate();
    if !cfg.is_configured() {
        return Err("请先填写当前识别服务的 API Key 或服务地址".into());
    }
    let proxy = match network {
        Some(n) => n.active_proxy().to_string(),
        None => state
            .inner()
            .cfg
            .lock()
            .unwrap()
            .network
            .active_proxy()
            .to_string(),
    };
    let started = Instant::now();
    let (audio_tx, audio_rx) = tokio::sync::mpsc::unbounded_channel::<Vec<i16>>();
    let (ev_tx, mut ev_rx) = tokio::sync::mpsc::unbounded_channel::<AsrEvent>();

    // Send 300ms of silence and close the stream so the provider completes a real
    // handshake + authentication round-trip without billing meaningful audio.
    let _ = audio_tx.send(vec![0i16; 4800]);
    drop(audio_tx);

    match cfg.provider() {
        "qwen" => {
            let q = cfg.qwen.clone();
            tokio::spawn(async move {
                asr_qwen::run_session(q, Vec::new(), proxy, audio_rx, ev_tx).await;
            });
        }
        "gemini" => {
            let g = cfg.gemini.clone();
            tokio::spawn(async move {
                asr_gemini::run_session(g, Vec::new(), proxy, audio_rx, ev_tx).await;
            });
        }
        "deepgram" => {
            let dg = cfg.deepgram.clone();
            tokio::spawn(async move {
                asr_deepgram::run_session(dg, Vec::new(), proxy, audio_rx, ev_tx).await;
            });
        }
        "openai" => {
            let o = cfg.openai.clone();
            let cancelled = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
            tokio::spawn(async move {
                asr_openai::run_session(o, Vec::new(), proxy, audio_rx, ev_tx, cancelled).await;
            });
        }
        _ => {
            let d = cfg.doubao.clone();
            tokio::spawn(async move {
                asr::run_session(d, Vec::new(), proxy, audio_rx, ev_tx).await;
            });
        }
    }

    let deadline = tokio::time::sleep(Duration::from_secs(12));
    tokio::pin!(deadline);
    loop {
        tokio::select! {
            _ = &mut deadline => {
                return Err("连接测试超时（12 秒），请检查网络或服务地址".into());
            }
            ev = ev_rx.recv() => {
                match ev {
                    Some(AsrEvent::Error(e)) => return Err(e),
                    Some(AsrEvent::Final(_)) | None => {
                        let ms = started.elapsed().as_millis() as u64;
                        return Ok(serde_json::json!({ "ok": true, "ms": ms }));
                    }
                    Some(AsrEvent::Partial(_)) => {}
                }
            }
        }
    }
}

fn parse_semver(s: &str) -> (u32, u32, u32) {
    let clean = s.trim().trim_start_matches(['v', 'V']);
    let mut parts = clean.split('.').map(|p| {
        p.chars()
            .take_while(|c| c.is_ascii_digit())
            .collect::<String>()
            .parse::<u32>()
            .unwrap_or(0)
    });
    (
        parts.next().unwrap_or(0),
        parts.next().unwrap_or(0),
        parts.next().unwrap_or(0),
    )
}

#[tauri::command]
pub async fn check_update(state: SharedState<'_>) -> Result<serde_json::Value, String> {
    let current = env!("CARGO_PKG_VERSION");
    let proxy = state
        .inner()
        .cfg
        .lock()
        .unwrap()
        .network
        .active_proxy()
        .to_string();
    let url = "https://api.github.com/repos/vigilancez/TapSay/releases/latest";
    let ua = format!("TapSay/{current}");
    let client =
        crate::ws_proxy::build_http_client(Duration::from_secs(8), &proxy, url, Some(&ua))
            .map_err(|e| format!("初始化网络客户端失败：{e}"))?;

    let resp = client
        .get(url)
        .header("Accept", "application/vnd.github+json")
        .send()
        .await
        .map_err(|e| format!("检查更新失败（无法访问 GitHub）：{e}"))?;

    if !resp.status().is_success() {
        return Err(format!("GitHub 返回状态 {}", resp.status()));
    }
    let body = resp
        .text()
        .await
        .map_err(|e| format!("读取更新信息失败：{e}"))?;
    let v: serde_json::Value =
        serde_json::from_str(&body).map_err(|e| format!("解析更新信息失败：{e}"))?;

    let tag = v
        .get("tag_name")
        .and_then(|x| x.as_str())
        .unwrap_or("")
        .trim();
    if tag.is_empty() {
        return Err("未找到已发布的版本信息".into());
    }
    let url = v
        .get("html_url")
        .and_then(|x| x.as_str())
        .unwrap_or("https://github.com/vigilancez/TapSay/releases/latest");
    let has_update = parse_semver(tag) > parse_semver(current);

    Ok(serde_json::json!({
        "current": current,
        "latest": tag.trim_start_matches(['v', 'V']),
        "tag": tag,
        "has_update": has_update,
        "url": url,
    }))
}

#[tauri::command]
pub fn test_hw_led() {
    crate::hw_hid::flash_test_led();
}

#[tauri::command]
pub async fn pick_hw_app(
    window: tauri::WebviewWindow,
    state: SharedState<'_>,
) -> Result<Option<String>, String> {
    let is_en = state.inner().cfg.lock().unwrap().is_english();
    let hwnd = window.hwnd().map(|h| h.0 as isize).unwrap_or(0);
    let path = tokio::task::spawn_blocking(move || {
        backup::pick_app_path(hwnd as windows_sys::Win32::Foundation::HWND, is_en)
    })
    .await
    .map_err(|e| format!("打开文件选择器失败：{e}"))?;
    Ok(path.map(|p| p.to_string_lossy().to_string()))
}

#[tauri::command]
pub fn quit_app(app: tauri::AppHandle, state: SharedState<'_>) {
    stop_mic_test_inner();
    state.inner().quitting.store(true, std::sync::atomic::Ordering::SeqCst);
    log::info("quit requested from settings");
    app.exit(0);
}
