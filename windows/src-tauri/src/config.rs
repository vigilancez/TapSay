//! Persistent user configuration stored at %APPDATA%\TapSay\config.json.

use serde::{Deserialize, Serialize};
use std::path::PathBuf;

use crate::log;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AsrConfig {
    /// "doubao" | "qwen" | "openai"
    pub provider: String,
    pub doubao: DoubaoConfig,
    pub qwen: QwenConfig,
    pub openai: OpenAiConfig,
    /// Flat fields from configs written before the provider split; folded into `doubao`
    /// by `migrate` and never written back.
    #[serde(default, skip_serializing, rename = "api_key")]
    legacy_api_key: String,
    #[serde(default, skip_serializing, rename = "resource_id")]
    legacy_resource_id: String,
    #[serde(default, skip_serializing, rename = "endpoint")]
    legacy_endpoint: String,
}

impl AsrConfig {
    /// Which service is selected, normalised so an unknown value falls back to 豆包.
    pub fn provider(&self) -> &'static str {
        match self.provider.as_str() {
            "qwen" => "qwen",
            "openai" => "openai",
            _ => "doubao",
        }
    }

    pub fn is_configured(&self) -> bool {
        match self.provider() {
            "qwen" => !self.qwen.api_key.trim().is_empty(),
            // A local server often needs no key, so the base URL is what matters.
            "openai" => !self.openai.base_url.trim().is_empty(),
            _ => !self.doubao.api_key.trim().is_empty(),
        }
    }

    pub fn migrate(&mut self) {
        if self.doubao.api_key.is_empty() && !self.legacy_api_key.is_empty() {
            self.doubao.api_key = std::mem::take(&mut self.legacy_api_key);
        }
        if !self.legacy_resource_id.is_empty() {
            let v = std::mem::take(&mut self.legacy_resource_id);
            if self.doubao.resource_id.is_empty() {
                self.doubao.resource_id = v;
            }
        }
        if !self.legacy_endpoint.is_empty() {
            let v = std::mem::take(&mut self.legacy_endpoint);
            if self.doubao.endpoint.is_empty() {
                self.doubao.endpoint = v;
            }
        }
        // The Qwen realtime model was replaced by a streaming model that uses a different
        // protocol; older configs would otherwise point at a model the new code can't talk to.
        let qwen = &mut self.qwen;
        if qwen.model.is_empty() || qwen.model == "qwen3-asr-flash-realtime" {
            qwen.model = "qwen-audio-3.1-asr-flash-streaming".into();
        }
        if qwen.vad_model.is_empty() {
            qwen.vad_model = "near_meeting_16k".into();
        }
        if qwen.max_sentence_silence == 0 {
            qwen.max_sentence_silence = 800;
        }
    }
}

impl Default for AsrConfig {
    fn default() -> Self {
        Self {
            provider: "doubao".into(),
            doubao: DoubaoConfig::default(),
            qwen: QwenConfig::default(),
            openai: OpenAiConfig::default(),
            legacy_api_key: String::new(),
            legacy_resource_id: String::new(),
            legacy_endpoint: String::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct DoubaoConfig {
    /// Volcengine "new console" API key (sent as X-Api-Key).
    pub api_key: String,
    pub resource_id: String,
    pub endpoint: String,
}

impl Default for DoubaoConfig {
    fn default() -> Self {
        Self {
            api_key: String::new(),
            resource_id: "volc.seedasr.sauc.duration".into(),
            endpoint: "wss://openspeech.bytedance.com/api/v3/sauc/bigmodel_async".into(),
        }
    }
}

/// Qwen-Audio-ASR-Streaming (DashScope inference protocol). The endpoint is
/// `wss://{workspace}.{region}.maas.aliyuncs.com/api-ws/v1/inference`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct QwenConfig {
    pub api_key: String,
    /// DashScope workspace ID; without it the host cannot be resolved.
    pub workspace: String,
    pub region: String,
    pub model: String,
    /// Language hints, comma separated ("zh", "en", "zh,en"); empty lets the server decide.
    pub language: String,
    /// "near_meeting_16k" (handheld / close mic) or "far_field_meeting_16k" (room / far field).
    pub vad_model: String,
    /// VAD sentence silence threshold in ms, 200..6000.
    pub max_sentence_silence: u32,
    /// Keep dialect wording instead of normalising it to Mandarin.
    pub keep_dialect: bool,
}

impl Default for QwenConfig {
    fn default() -> Self {
        Self {
            api_key: String::new(),
            workspace: String::new(),
            region: "cn-beijing".into(),
            model: "qwen-audio-3.1-asr-flash-streaming".into(),
            language: "zh".into(),
            vad_model: "near_meeting_16k".into(),
            max_sentence_silence: 800,
            keep_dialect: false,
        }
    }
}

/// Any server that speaks the OpenAI `/v1/audio/transcriptions` shape, which covers
/// whisper.cpp, faster-whisper, FunASR wrappers and LM Studio.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct OpenAiConfig {
    /// Base URL including the version, e.g. `http://127.0.0.1:8080/v1`.
    pub base_url: String,
    pub api_key: String,
    pub model: String,
    /// Language hint passed through as `language`; empty omits it.
    pub language: String,
}

impl Default for OpenAiConfig {
    fn default() -> Self {
        Self {
            base_url: "http://127.0.0.1:8080/v1".into(),
            api_key: String::new(),
            model: "whisper-1".into(),
            language: "zh".into(),
        }
    }
}

/// DeepSeek Chat Completions credentials for AI text polishing.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AiDeepSeekConfig {
    pub base_url: String,
    pub api_key: String,
    pub model: String,
}

impl Default for AiDeepSeekConfig {
    fn default() -> Self {
        Self {
            base_url: "https://api.deepseek.com".into(),
            api_key: String::new(),
            model: "deepseek-flash".into(),
        }
    }
}

/// User-defined AI polish style preset (shown as its own button alongside built-ins).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AiCustomPreset {
    pub id: String,
    pub name: String,
    pub prompt: String,
}

impl Default for AiCustomPreset {
    fn default() -> Self {
        Self {
            id: String::new(),
            name: "自定义风格".into(),
            prompt: String::new(),
        }
    }
}

/// Any OpenAI-compatible Chat Completions endpoint for AI text polishing.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AiOpenAiConfig {
    pub base_url: String,
    pub api_key: String,
    pub model: String,
}

impl Default for AiOpenAiConfig {
    fn default() -> Self {
        Self {
            base_url: "https://dashscope.aliyuncs.com/compatible-mode/v1".into(),
            api_key: String::new(),
            model: "qwen-turbo".into(),
        }
    }
}

/// Optional LLM text polishing triggered by a dedicated secondary hotkey.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AiPolishConfig {
    pub enabled: bool,
    /// Secondary trigger key VK code (default: Right Ctrl = 0xA3).
    pub hotkey_vk: u32,
    /// "deepseek" | "openai"
    pub provider: String,
    pub deepseek: AiDeepSeekConfig,
    pub openai: AiOpenAiConfig,
    /// Active preset id: "daily" | "formal" | "bullets" | custom preset id.
    pub preset: String,
    /// Legacy single custom prompt; kept for backward compatibility.
    pub custom_prompt: String,
    /// User-added custom style presets.
    pub custom_presets: Vec<AiCustomPreset>,
    /// Request timeout in seconds (3..=30).
    pub timeout_secs: u64,
}

impl Default for AiPolishConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            hotkey_vk: 0xA3,
            provider: "deepseek".into(),
            deepseek: AiDeepSeekConfig::default(),
            openai: AiOpenAiConfig::default(),
            preset: "daily".into(),
            custom_prompt: String::new(),
            custom_presets: Vec::new(),
            timeout_secs: 10,
        }
    }
}

impl AiPolishConfig {
    pub fn provider(&self) -> &'static str {
        if self.provider == "openai" {
            "openai"
        } else {
            "deepseek"
        }
    }

    pub fn is_configured(&self) -> bool {
        if self.provider() == "openai" {
            !self.openai.base_url.trim().is_empty() && !self.openai.model.trim().is_empty()
        } else {
            !self.deepseek.api_key.trim().is_empty()
        }
    }

    pub fn active_hotkey_vk(&self, primary_vk: u32) -> u32 {
        if !self.enabled || self.hotkey_vk == 0 || self.hotkey_vk == primary_vk {
            0
        } else {
            self.hotkey_vk
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub asr: AsrConfig,
    pub ai: AiPolishConfig,
    /// Virtual-key code of the trigger key (default: Right Alt = 0xA5)
    pub hotkey_vk: u32,
    /// A press shorter than this (ms) switches to toggle mode instead of push-to-talk
    pub tap_threshold_ms: u64,
    pub remove_trailing_period: bool,
    /// Replace sentence punctuation with spaces before typing.
    pub punctuation_to_space: bool,
    /// Output method: "clipboard" (default, stealth Ctrl+V) | "sendinput" (simulated keystrokes).
    pub output_mode: String,
    /// Delay (ms) after Ctrl+V before restoring previous clipboard text (0 = do not restore).
    pub clipboard_restore_delay_ms: u64,
    /// Use Win32 EM_REPLACESEL directly on focused RichEditD2DPT controls (e.g. Win11 Notepad).
    pub richedit_direct_insert: bool,
    pub hotwords: Vec<String>,
    pub autostart: bool,
    /// When true, automatically self-elevates via UAC (`runas`) on startup if not admin.
    pub run_as_admin: bool,
    /// Re-install WH_KEYBOARD_LL on foreground window switch so RDP / remote control / VM
    /// clients don't swallow the global trigger key.
    pub rdp_hotkey_compat: bool,
    /// Input device name; empty = system default
    pub mic_device: String,
    pub history_limit: usize,
    /// Auto-delete history entries older than this many days (0 = keep forever).
    pub history_retention_days: u32,
    /// Accept audio from a paired phone on the local network
    pub lan_enabled: bool,
    pub lan_port: u16,
    /// Address the QR code and mDNS advertise. Empty means "pick automatically".
    pub lan_host: String,
    /// Accept audio from a system-paired phone over Classic Bluetooth (RFCOMM).
    pub bt_enabled: bool,
    /// Stable identifier advertised in the pairing QR code
    pub pair_id: String,
    /// 32 random bytes, base64url. Everything on the LAN is encrypted with it.
    pub pair_secret: String,
    /// "dark" | "light"
    pub theme: String,
    /// "system" | "zh" | "en"
    pub language: String,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            asr: AsrConfig::default(),
            ai: AiPolishConfig::default(),
            hotkey_vk: 0xA5,
            tap_threshold_ms: 300,
            remove_trailing_period: false,
            punctuation_to_space: true,
            output_mode: "clipboard".into(),
            clipboard_restore_delay_ms: 200,
            richedit_direct_insert: true,
            hotwords: Vec::new(),
            autostart: false,
            run_as_admin: false,
            rdp_hotkey_compat: false,
            mic_device: String::new(),
            history_limit: 200,
            history_retention_days: 7,
            lan_enabled: true,
            lan_port: 47654,
            lan_host: String::new(),
            bt_enabled: false,
            pair_id: String::new(),
            pair_secret: String::new(),
            theme: "dark".into(),
            language: "system".into(),
        }
    }
}

impl Config {
    pub fn resolved_language(&self) -> &'static str {
        match self.language.as_str() {
            "zh" => "zh",
            "en" => "en",
            _ => {
                if crate::winx::is_system_chinese() {
                    "zh"
                } else {
                    "en"
                }
            }
        }
    }

    pub fn is_english(&self) -> bool {
        self.resolved_language() == "en"
    }

    pub fn is_clipboard_mode(&self) -> bool {
        self.output_mode != "sendinput"
    }

    /// Non-empty, de-duplicated, trimmed hotwords.
    pub fn clean_hotwords(&self) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        for w in &self.hotwords {
            let w = w.trim();
            if !w.is_empty() && !out.iter().any(|x| x == w) {
                out.push(w.to_string());
            }
        }
        out
    }
}

pub fn data_dir() -> PathBuf {
    let base = std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    let dir = base.join("TapSay");
    let _ = std::fs::create_dir_all(&dir);
    dir
}

fn config_path() -> PathBuf {
    data_dir().join("config.json")
}

impl Config {
    pub fn load() -> Self {
        let mut cfg = match std::fs::read_to_string(config_path()) {
            // Editors on Windows like to prepend a BOM; serde_json chokes on it.
            Ok(s) => match serde_json::from_str::<Config>(s.trim_start_matches('\u{feff}')) {
                Ok(cfg) => cfg,
                Err(e) => {
                    log::warn(&format!("config parse failed, using defaults: {e}"));
                    Config::default()
                }
            },
            Err(_) => Config::default(),
        };
        if cfg.ensure_secrets() {
            if let Err(e) = cfg.save() {
                log::error(&format!("could not persist generated pairing secret: {e:#}"));
            }
        }
        cfg.asr.migrate();
        cfg
    }

    /// Creates the pairing identity on first run. Returns true when something changed.
    pub fn ensure_secrets(&mut self) -> bool {
        let mut changed = false;
        if self.pair_id.trim().is_empty() {
            self.pair_id = uuid::Uuid::new_v4().to_string();
            changed = true;
        }
        if crate::lan::decode_secret(&self.pair_secret).is_none() {
            self.pair_secret = crate::lan::new_secret();
            changed = true;
        }
        if self.lan_port == 0 {
            self.lan_port = 47654;
            changed = true;
        }
        changed
    }

    pub fn save(&self) -> anyhow::Result<()> {
        let tmp = config_path().with_extension("json.tmp");
        std::fs::write(&tmp, serde_json::to_string_pretty(self)?)?;
        std::fs::rename(&tmp, config_path())?;
        Ok(())
    }
}
