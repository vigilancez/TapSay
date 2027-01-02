//! Settings & history backup export / import with native Win32 file dialogs.
//!
//! Machine-bound fields (`autostart`, `lan_enabled`, `lan_port`, `lan_host`, `bt_enabled`,
//! `pair_id`, `pair_secret`) are intentionally excluded from backups and preserved on import
//! so moving between PCs never alters Windows scheduled tasks or phone-mic transport settings.

use std::collections::HashSet;
use std::mem::size_of;
use std::path::{Path, PathBuf};
use std::ptr::{null, null_mut};

use serde::{Deserialize, Serialize};
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::UI::Controls::Dialogs::{
    GetOpenFileNameW, GetSaveFileNameW, OFN_EXPLORER, OFN_FILEMUSTEXIST, OFN_NOCHANGEDIR,
    OFN_OVERWRITEPROMPT, OFN_PATHMUSTEXIST, OPENFILENAMEW,
};

use crate::config::{AiPolishConfig, AsrConfig, Config, HardwareConfig, NetworkConfig};
use crate::history::HistoryItem;

const BACKUP_FORMAT: &str = "tapsay-backup";
const BACKUP_VERSION: u32 = 1;

#[derive(Debug, Clone, Deserialize)]
pub struct ExportOptions {
    pub settings: bool,
    pub asr: bool,
    pub hotwords: bool,
    pub history: bool,
}

impl ExportOptions {
    pub fn any(&self) -> bool {
        self.settings || self.asr || self.hotwords || self.history
    }
}

fn default_system_lang() -> String {
    "system".into()
}

fn default_trigger_mode() -> String {
    "hold".into()
}

fn default_overlay_layout() -> String {
    "left".into()
}

fn default_overlay_visualizer() -> String {
    "wave".into()
}

fn default_true() -> bool {
    true
}

/// Portable subset of `Config` (excludes machine-bound autostart and all phone-mic
/// network/Bluetooth/pairing settings).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PortableSettings {
    #[serde(default = "default_true")]
    pub hotkey_enabled: bool,
    pub hotkey_vk: u32,
    #[serde(default = "default_trigger_mode")]
    pub trigger_mode: String,
    pub tap_threshold_ms: u64,
    pub output_mode: String,
    pub clipboard_restore_delay_ms: u64,
    pub richedit_direct_insert: bool,
    pub punctuation_to_space: bool,
    pub remove_trailing_period: bool,
    #[serde(default)]
    pub rdp_hotkey_compat: bool,
    pub mic_device: String,
    #[serde(default = "default_true")]
    pub history_enabled: bool,
    pub history_limit: usize,
    pub history_retention_days: u32,
    pub theme: String,
    #[serde(default = "default_system_lang")]
    pub language: String,
    #[serde(default = "default_overlay_layout")]
    pub overlay_layout: String,
    #[serde(default = "default_overlay_visualizer")]
    pub overlay_visualizer: String,
    #[serde(default)]
    pub hardware: HardwareConfig,
    #[serde(default)]
    pub network: NetworkConfig,
}

impl From<&Config> for PortableSettings {
    fn from(cfg: &Config) -> Self {
        Self {
            hotkey_enabled: cfg.hotkey_enabled,
            hotkey_vk: cfg.hotkey_vk,
            trigger_mode: cfg.trigger_mode().to_string(),
            tap_threshold_ms: cfg.tap_threshold_ms,
            output_mode: cfg.output_mode.clone(),
            clipboard_restore_delay_ms: cfg.clipboard_restore_delay_ms,
            richedit_direct_insert: cfg.richedit_direct_insert,
            punctuation_to_space: cfg.punctuation_to_space,
            remove_trailing_period: cfg.remove_trailing_period,
            rdp_hotkey_compat: cfg.rdp_hotkey_compat,
            mic_device: cfg.mic_device.clone(),
            history_enabled: cfg.history_enabled,
            history_limit: cfg.history_limit,
            history_retention_days: cfg.history_retention_days,
            theme: cfg.theme.clone(),
            language: cfg.language.clone(),
            overlay_layout: cfg.overlay_layout().to_string(),
            overlay_visualizer: cfg.overlay_visualizer().to_string(),
            hardware: cfg.hardware.clone(),
            network: cfg.network.clone(),
        }
    }
}

impl PortableSettings {
    pub fn apply_to(&self, cfg: &mut Config) {
        cfg.hotkey_enabled = self.hotkey_enabled;
        cfg.hotkey_vk = self.hotkey_vk;
        cfg.trigger_mode = match self.trigger_mode.as_str() {
            "toggle" => "toggle".into(),
            "hybrid" => "hybrid".into(),
            _ => "hold".into(),
        };
        cfg.tap_threshold_ms = self.tap_threshold_ms.clamp(80, 2000);
        cfg.output_mode = if self.output_mode == "sendinput" {
            "sendinput".into()
        } else {
            "clipboard".into()
        };
        cfg.clipboard_restore_delay_ms = self.clipboard_restore_delay_ms.min(2000);
        cfg.richedit_direct_insert = self.richedit_direct_insert;
        cfg.punctuation_to_space = self.punctuation_to_space;
        cfg.remove_trailing_period = self.remove_trailing_period;
        cfg.rdp_hotkey_compat = self.rdp_hotkey_compat;
        cfg.mic_device = self.mic_device.clone();
        cfg.history_enabled = self.history_enabled;
        cfg.history_limit = self.history_limit.clamp(20, 5000);
        cfg.history_retention_days = if matches!(self.history_retention_days, 0 | 7 | 30) {
            self.history_retention_days
        } else {
            30
        };
        cfg.theme = if self.theme == "light" {
            "light".into()
        } else {
            "dark".into()
        };
        cfg.language = match self.language.as_str() {
            "zh" => "zh".into(),
            "en" => "en".into(),
            _ => "system".into(),
        };
        cfg.overlay_layout = match self.overlay_layout.as_str() {
            "bottom" => "bottom".into(),
            "top" => "top".into(),
            "header" => "header".into(),
            "right" => "right".into(),
            _ => "left".into(),
        };
        cfg.overlay_visualizer = match self.overlay_visualizer.as_str() {
            "meter_rgb" => "meter_rgb".into(),
            "meter_mono" => "meter_mono".into(),
            "meter_center" => "meter_center".into(),
            "meter_vertical" if matches!(cfg.overlay_layout.as_str(), "left" | "right") => {
                "meter_vertical".into()
            }
            "meter_vertical_mono" if matches!(cfg.overlay_layout.as_str(), "left" | "right") => {
                "meter_vertical_mono".into()
            }
            _ => "wave".into(),
        };
        cfg.hardware = self.hardware.clone();
        cfg.network = self.network.clone();
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BackupFile {
    pub format: String,
    pub version: u32,
    pub exported_at: String,
    pub app_version: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub settings: Option<PortableSettings>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub asr: Option<AsrConfig>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ai: Option<AiPolishConfig>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hotwords: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub history: Option<Vec<HistoryItem>>,
}

#[derive(Debug, Clone, Serialize)]
pub struct BackupPreview {
    pub path: String,
    pub file_name: String,
    pub exported_at: String,
    pub app_version: String,
    pub has_settings: bool,
    pub has_asr: bool,
    pub has_hotwords: bool,
    pub hotwords_count: usize,
    pub has_history: bool,
    pub history_count: usize,
}

pub fn build_backup(cfg: &Config, history: &[HistoryItem], opts: &ExportOptions) -> BackupFile {
    let settings = opts.settings.then(|| {
        let mut s = PortableSettings::from(cfg);
        if !opts.asr {
            // Strip embedded proxy username/password when exporting without credentials (#15).
            s.network.proxy_url = crate::ws_proxy::strip_proxy_credentials(&s.network.proxy_url);
        }
        s
    });
    BackupFile {
        format: BACKUP_FORMAT.into(),
        version: BACKUP_VERSION,
        exported_at: chrono::Local::now().format("%Y-%m-%d %H:%M:%S").to_string(),
        app_version: env!("CARGO_PKG_VERSION").into(),
        settings,
        asr: opts.asr.then(|| cfg.asr.clone()),
        ai: opts.asr.then(|| cfg.ai.clone()),
        hotwords: opts.hotwords.then(|| cfg.clean_hotwords()),
        history: opts.history.then(|| history.to_vec()),
    }
}

pub fn write_backup(path: &Path, backup: &BackupFile) -> Result<(), String> {
    let json = serde_json::to_string_pretty(backup).map_err(|e| format!("序列化失败：{e}"))?;
    std::fs::write(path, json).map_err(|e| format!("写入文件失败：{e}"))
}

pub fn read_backup(path: &Path) -> Result<BackupFile, String> {
    let raw = std::fs::read_to_string(path).map_err(|e| format!("读取文件失败：{e}"))?;
    let trimmed = raw.trim_start_matches('\u{feff}');
    let backup: BackupFile =
        serde_json::from_str(trimmed).map_err(|e| format!("备份文件格式无效：{e}"))?;
    if backup.format != BACKUP_FORMAT {
        return Err("不是有效的 TapSay 备份文件".into());
    }
    if backup.version == 0 || backup.version > BACKUP_VERSION {
        return Err(format!("不支持的备份版本：v{}", backup.version));
    }
    if backup.settings.is_none()
        && backup.asr.is_none()
        && backup.ai.is_none()
        && backup.hotwords.is_none()
        && backup.history.is_none()
    {
        return Err("备份文件中不包含任何可导入的数据".into());
    }
    Ok(backup)
}

pub fn preview_of(path: &Path, backup: &BackupFile) -> BackupPreview {
    let file_name = path
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| path.to_string_lossy().to_string());
    BackupPreview {
        path: path.to_string_lossy().to_string(),
        file_name,
        exported_at: backup.exported_at.clone(),
        app_version: backup.app_version.clone(),
        has_settings: backup.settings.is_some(),
        has_asr: backup.asr.is_some() || backup.ai.is_some(),
        has_hotwords: backup.hotwords.is_some(),
        hotwords_count: backup.hotwords.as_ref().map(|v| v.len()).unwrap_or(0),
        has_history: backup.history.is_some(),
        history_count: backup.history.as_ref().map(|v| v.len()).unwrap_or(0),
    }
}

pub fn clean_hotwords_list(words: &[String]) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for w in words {
        let t = w.trim();
        if !t.is_empty() && seen.insert(t.to_string()) {
            out.push(t.to_string());
        }
    }
    out
}

fn wide_null(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn json_filter_wide(is_en: bool) -> Vec<u16> {
    let (label_json, label_all) = if is_en {
        ("TapSay Backup (*.json)", "All Files (*.*)")
    } else {
        ("TapSay 备份文件 (*.json)", "所有文件 (*.*)")
    };
    let mut v: Vec<u16> = label_json.encode_utf16().collect();
    v.push(0);
    v.extend("*.json".encode_utf16());
    v.push(0);
    v.extend(label_all.encode_utf16());
    v.push(0);
    v.extend("*.*".encode_utf16());
    v.push(0);
    v.push(0);
    v
}

/// Opens a native Win32 Save File dialog. Blocking; call off the async executor.
pub fn pick_save_path(owner: HWND, is_en: bool) -> Option<PathBuf> {
    let default_name = format!(
        "TapSay-backup-{}.json",
        chrono::Local::now().format("%Y%m%d-%H%M%S")
    );
    let mut buf = vec![0u16; 4096];
    let init: Vec<u16> = default_name.encode_utf16().collect();
    let copy_len = init.len().min(buf.len() - 1);
    buf[..copy_len].copy_from_slice(&init[..copy_len]);

    let filter = json_filter_wide(is_en);
    let title = wide_null(if is_en {
        "Export TapSay Backup"
    } else {
        "导出 TapSay 备份"
    });
    let def_ext = wide_null("json");

    unsafe {
        let mut ofn: OPENFILENAMEW = std::mem::zeroed();
        ofn.lStructSize = size_of::<OPENFILENAMEW>() as u32;
        ofn.hwndOwner = owner;
        ofn.lpstrFilter = filter.as_ptr();
        ofn.nFilterIndex = 1;
        ofn.lpstrFile = buf.as_mut_ptr();
        ofn.nMaxFile = buf.len() as u32;
        ofn.lpstrTitle = title.as_ptr();
        ofn.lpstrDefExt = def_ext.as_ptr();
        ofn.Flags = OFN_EXPLORER | OFN_PATHMUSTEXIST | OFN_OVERWRITEPROMPT | OFN_NOCHANGEDIR;

        if GetSaveFileNameW(&mut ofn) == 0 {
            return None;
        }
    }

    let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    if len == 0 {
        return None;
    }
    Some(PathBuf::from(String::from_utf16_lossy(&buf[..len])))
}

/// Opens a native Win32 Open File dialog. Blocking; call off the async executor.
pub fn pick_open_path(owner: HWND, is_en: bool) -> Option<PathBuf> {
    let mut buf = vec![0u16; 4096];
    let filter = json_filter_wide(is_en);
    let title = wide_null(if is_en {
        "Select TapSay Backup File"
    } else {
        "选择 TapSay 备份文件"
    });

    unsafe {
        let mut ofn: OPENFILENAMEW = std::mem::zeroed();
        ofn.lStructSize = size_of::<OPENFILENAMEW>() as u32;
        ofn.hwndOwner = owner;
        ofn.lpstrFilter = filter.as_ptr();
        ofn.nFilterIndex = 1;
        ofn.lpstrFile = buf.as_mut_ptr();
        ofn.nMaxFile = buf.len() as u32;
        ofn.lpstrTitle = title.as_ptr();
        ofn.lpstrDefExt = null();
        ofn.Flags = OFN_EXPLORER | OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR;

        if GetOpenFileNameW(&mut ofn) == 0 {
            return None;
        }
    }

    let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    if len == 0 {
        return None;
    }
    let _ = null_mut::<std::ffi::c_void>();
    Some(PathBuf::from(String::from_utf16_lossy(&buf[..len])))
}

/// Opens a native Win32 Open File dialog to pick any application (.exe / .lnk / .bat / all files).
pub fn pick_app_path(owner: HWND, is_en: bool) -> Option<PathBuf> {
    let mut buf = vec![0u16; 4096];
    let (label_app, label_all, title_str) = if is_en {
        (
            "Applications (*.exe;*.lnk;*.bat;*.cmd)",
            "All Files (*.*)",
            "Select Application or File to Launch",
        )
    } else {
        (
            "应用程序 (*.exe;*.lnk;*.bat;*.cmd)",
            "所有文件 (*.*)",
            "选择要启动的软件或文件",
        )
    };
    let mut filter: Vec<u16> = label_app.encode_utf16().collect();
    filter.push(0);
    filter.extend("*.exe;*.lnk;*.bat;*.cmd".encode_utf16());
    filter.push(0);
    filter.extend(label_all.encode_utf16());
    filter.push(0);
    filter.extend("*.*".encode_utf16());
    filter.push(0);
    filter.push(0);
    let title = wide_null(title_str);

    unsafe {
        let mut ofn: OPENFILENAMEW = std::mem::zeroed();
        ofn.lStructSize = size_of::<OPENFILENAMEW>() as u32;
        ofn.hwndOwner = owner;
        ofn.lpstrFilter = filter.as_ptr();
        ofn.nFilterIndex = 1;
        ofn.lpstrFile = buf.as_mut_ptr();
        ofn.nMaxFile = buf.len() as u32;
        ofn.lpstrTitle = title.as_ptr();
        ofn.lpstrDefExt = null();
        ofn.Flags = OFN_EXPLORER | OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR;

        if GetOpenFileNameW(&mut ofn) == 0 {
            return None;
        }
    }

    let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    if len == 0 {
        return None;
    }
    Some(PathBuf::from(String::from_utf16_lossy(&buf[..len])))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn build_backup_strips_proxy_credentials_when_asr_excluded() {
        let mut cfg = Config::default();
        cfg.network.proxy_enabled = true;
        cfg.network.proxy_url = "http://alice:s3cr3t@127.0.0.1:7890".into();

        let without_creds = build_backup(
            &cfg,
            &[],
            &ExportOptions {
                settings: true,
                asr: false,
                hotwords: false,
                history: false,
            },
        );
        let url_clean = without_creds.settings.unwrap().network.proxy_url;
        assert_eq!(url_clean, "http://127.0.0.1:7890");
        assert!(!url_clean.contains("s3cr3t"));

        let with_creds = build_backup(
            &cfg,
            &[],
            &ExportOptions {
                settings: true,
                asr: true,
                hotwords: false,
                history: false,
            },
        );
        assert_eq!(
            with_creds.settings.unwrap().network.proxy_url,
            "http://alice:s3cr3t@127.0.0.1:7890"
        );
    }
}
