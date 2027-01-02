//! Persistent user configuration stored at %APPDATA%\TapSay\config.json.

use serde::{Deserialize, Serialize};
use std::path::PathBuf;

use crate::log;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AsrConfig {
    /// "doubao" | "qwen" | "gemini" | "deepgram" | "openai"
    pub provider: String,
    pub doubao: DoubaoConfig,
    pub qwen: QwenConfig,
    pub gemini: GeminiConfig,
    pub deepgram: DeepgramConfig,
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
            "gemini" => "gemini",
            "deepgram" => "deepgram",
            "openai" => "openai",
            _ => "doubao",
        }
    }

    pub fn is_configured(&self) -> bool {
        match self.provider() {
            "qwen" => !self.qwen.api_key.trim().is_empty(),
            "gemini" => !self.gemini.api_key.trim().is_empty(),
            "deepgram" => !self.deepgram.api_key.trim().is_empty(),
            // A local server often needs no key, so the base URL is what matters.
            "openai" => !self.openai.base_url.trim().is_empty(),
            _ => !self.doubao.api_key.trim().is_empty(),
        }
    }

    pub fn migrate(&mut self) {
        if self.doubao.api_key.is_empty() && !self.legacy_api_key.is_empty() {
            self.doubao.api_key = std::mem::take(&mut self.legacy_api_key);
            if self.qwen.api_key.is_empty() {
                self.provider = "doubao".into();
            }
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
        if qwen.model.is_empty()
            || qwen.model == "qwen3-asr-flash-realtime"
            || qwen.model.to_ascii_lowercase().contains("filetrans")
        {
            qwen.model = "qwen-audio-3.1-asr-flash-message".into();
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
            gemini: GeminiConfig::default(),
            deepgram: DeepgramConfig::default(),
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
    /// Dual-pass non-streaming refinement on `bigmodel_async` (`enable_nonstream`, 二遍识别精修).
    pub enable_nonstream: bool,
    /// Built-in lightweight disfluency deletion (`enable_ddc`, 语义顺滑).
    pub enable_ddc: bool,
}

impl Default for DoubaoConfig {
    fn default() -> Self {
        Self {
            api_key: String::new(),
            resource_id: "volc.seedasr.sauc.duration".into(),
            endpoint: "wss://openspeech.bytedance.com/api/v3/sauc/bigmodel_async".into(),
            enable_nonstream: true,
            enable_ddc: false,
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
    /// Built-in lightweight disfluency removal & self-correction (`disfluency_removal_enabled`).
    pub disfluency_removal: bool,
    /// Show live intermediate captions in `qwen-audio-3.1-asr-flash-message` (`intermediate_result_enabled`).
    pub intermediate_result: bool,
}

impl Default for QwenConfig {
    fn default() -> Self {
        Self {
            api_key: String::new(),
            workspace: String::new(),
            region: "cn-beijing".into(),
            model: "qwen-audio-3.1-asr-flash-message".into(),
            language: "zh".into(),
            vad_model: "near_meeting_16k".into(),
            max_sentence_silence: 800,
            keep_dialect: false,
            disfluency_removal: false,
            intermediate_result: false,
        }
    }
}

/// Google Gemini Live API streaming speech-to-text (`gemini-transcribe-live-1`).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct GeminiConfig {
    pub api_key: String,
    pub model: String,
    /// "VERBATIM" (default, literal) or "SMART" (removes fillers & self-corrections).
    pub mode: String,
    /// Optional comma-separated BCP-47 language codes (e.g. `zh-CN,en-US`); empty = auto.
    pub language: String,
    /// Optional custom WebSocket or HTTPS reverse-proxy base URL.
    pub endpoint: String,
    /// Legacy per-provider proxy field; migrated to `Config::network` and no longer written.
    #[serde(default, skip_serializing)]
    pub proxy: String,
}

impl Default for GeminiConfig {
    fn default() -> Self {
        Self {
            api_key: String::new(),
            model: "gemini-transcribe-live-1".into(),
            mode: "VERBATIM".into(),
            language: String::new(),
            endpoint: String::new(),
            proxy: String::new(),
        }
    }
}

/// Deepgram real-time streaming ASR (`nova-3` / `nova-2`).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct DeepgramConfig {
    pub api_key: String,
    pub model: String,
    /// Language code, e.g. `multi` (code-switching default), `zh-CN`, `en-US`.
    pub language: String,
    /// Enable Deepgram smart_format (punctuation, numerals, dates).
    pub smart_format: bool,
    /// Optional custom WebSocket endpoint.
    pub endpoint: String,
    /// Legacy per-provider proxy field; migrated to `Config::network` and no longer written.
    #[serde(default, skip_serializing)]
    pub proxy: String,
}

impl Default for DeepgramConfig {
    fn default() -> Self {
        Self {
            api_key: String::new(),
            model: "nova-3".into(),
            language: "multi".into(),
            smart_format: true,
            endpoint: String::new(),
            proxy: String::new(),
        }
    }
}

/// Any server that speaks the OpenAI `/v1/audio/transcriptions` shape, which covers
/// Groq, OpenAI, whisper.cpp, faster-whisper, FunASR wrappers and LM Studio.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct OpenAiConfig {
    /// Base URL including the version, e.g. `https://api.groq.com/openai/v1` or `http://127.0.0.1:8080/v1`.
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

/// Optional LLM text polishing (dedicated secondary key, merged into primary key, or peripherals-only).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AiPolishConfig {
    pub enabled: bool,
    /// Whether AI Polish claims/uses a keyboard trigger key (false = peripherals-only).
    pub keyboard_enabled: bool,
    /// "dedicated" (separate AI trigger key, default) | "shared" (merged into primary keyboard key).
    pub trigger_mode: String,
    /// Press behaviour for the dedicated AI keyboard key: "hold" (default) | "toggle" | "hybrid".
    pub press_mode: String,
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
            keyboard_enabled: true,
            trigger_mode: "dedicated".into(),
            press_mode: "hold".into(),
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
    pub fn trigger_mode(&self) -> &'static str {
        if self.trigger_mode == "shared" {
            "shared"
        } else {
            "dedicated"
        }
    }

    pub fn press_mode(&self) -> &'static str {
        match self.press_mode.as_str() {
            "toggle" => "toggle",
            "hybrid" => "hybrid",
            _ => "hold",
        }
    }

    pub fn migrate(&mut self) {
        if self.trigger_mode == "none" {
            self.keyboard_enabled = false;
            self.trigger_mode = "dedicated".into();
        }
    }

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
        if !self.enabled
            || !self.keyboard_enabled
            || self.trigger_mode() != "dedicated"
            || self.hotkey_vk == 0
            || self.hotkey_vk == primary_vk
        {
            0
        } else {
            self.hotkey_vk
        }
    }
}

/// Action bound to a physical button or rotary encoder direction on TapSay Deck.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct HwAction {
    /// "speak" | "ai_speak" | "toggle_ai" | "cycle_ai_next" | "cycle_ai_prev"
    /// | "retype_last" | "volume_up" | "volume_down" | "volume_mute"
    /// | "media_play_pause" | "media_next" | "media_prev"
    /// | "scroll_up" | "scroll_down" | "key" | "launch_app" | "none"
    pub kind: String,
    /// Optional parameter: shortcut string (e.g. "Enter", "Ctrl+Shift+V", "Win+D")
    /// or executable path / URL for "launch_app".
    pub param: String,
}

impl Default for HwAction {
    fn default() -> Self {
        Self {
            kind: "none".into(),
            param: String::new(),
        }
    }
}

impl HwAction {
    pub fn new(kind: &str, param: &str) -> Self {
        Self {
            kind: kind.into(),
            param: param.into(),
        }
    }
}

/// Configuration for the optional USB Vendor HID desktop controller (TapSay Deck).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct HardwareConfig {
    pub enabled: bool,
    /// Press behaviour for TapSay Deck physical voice/AI keys: "hold" (default) | "toggle" | "hybrid".
    pub trigger_mode: String,
    /// Invert rotary encoder CW/CCW direction without rewiring or reflashing firmware.
    pub invert_knob: bool,
    /// Enable status-synced RGB ambient light ring on the controller.
    pub led_enabled: bool,
    /// Swap R and G channels for boards whose onboard WS2812 uses RGB order (e.g. Waveshare RP2040-Zero).
    pub swap_rgb_rg: bool,
    /// Ambient LED brightness percentage (0..=100).
    pub led_brightness: u8,
    /// Key 1 (top, ○ icon)
    pub key1: HwAction,
    /// Key 2 (middle, ✦ icon)
    pub key2: HwAction,
    /// Key 3 (bottom, waveform icon)
    pub key3: HwAction,
    /// Rotary encoder press switch
    pub knob_press: HwAction,
    /// Rotary encoder clockwise step
    pub knob_cw: HwAction,
    /// Rotary encoder counter-clockwise step
    pub knob_ccw: HwAction,
}

impl HardwareConfig {
    pub fn trigger_mode(&self) -> &'static str {
        match self.trigger_mode.as_str() {
            "toggle" => "toggle",
            "hybrid" => "hybrid",
            _ => "hold",
        }
    }
}

impl Default for HardwareConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            trigger_mode: "hold".into(),
            invert_knob: false,
            led_enabled: true,
            swap_rgb_rg: true,
            led_brightness: 35,
            key1: HwAction::new("retype_last", ""),
            key2: HwAction::new("ai_speak", ""),
            key3: HwAction::new("speak", ""),
            knob_press: HwAction::new("key", "Enter"),
            knob_cw: HwAction::new("volume_up", ""),
            knob_ccw: HwAction::new("volume_down", ""),
        }
    }
}

/// Global outbound proxy settings shared by ASR, AI Polish, and update checks.
/// Loopback hosts (`127.0.0.1`, `localhost`, `[::1]`) always bypass the proxy.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct NetworkConfig {
    pub proxy_enabled: bool,
    /// "http" (default) | "socks5"
    pub proxy_type: String,
    pub proxy_url: String,
}

impl Default for NetworkConfig {
    fn default() -> Self {
        Self {
            proxy_enabled: false,
            proxy_type: "http".into(),
            proxy_url: String::new(),
        }
    }
}

impl NetworkConfig {
    pub fn proxy_type(&self) -> &'static str {
        if self.proxy_type.trim().eq_ignore_ascii_case("socks5") {
            "socks5"
        } else {
            "http"
        }
    }

    /// Returns the resolved proxy URL with scheme (`http://...` or `socks5://...`), or empty if disabled.
    pub fn active_proxy(&self) -> String {
        if !self.proxy_enabled {
            return String::new();
        }
        crate::ws_proxy::resolve_proxy_url(self.proxy_type(), &self.proxy_url)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub asr: AsrConfig,
    pub ai: AiPolishConfig,
    pub hardware: HardwareConfig,
    pub network: NetworkConfig,
    /// Whether the global keyboard primary trigger key is enabled (false = peripherals-only mode).
    pub hotkey_enabled: bool,
    /// Virtual-key code of the trigger key (default: Right Alt = 0xA5)
    pub hotkey_vk: u32,
    /// Trigger behaviour: "hold" (push-to-talk only, default) | "toggle" (click to start/stop) | "hybrid" (hold + tap-to-lock).
    pub trigger_mode: String,
    /// A press shorter than this (ms) switches to toggle mode in "hybrid" mode.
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
    /// Whether recognized transcripts and phone direct text are persisted to local history.
    pub history_enabled: bool,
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
    /// Multi-line floating capsule layout: "left" (default) | "right" | "bottom" | "top" | "header".
    pub overlay_layout: String,
    /// Floating capsule audio visualizer: "wave" (default) | "meter_rgb" | "meter_mono" | "meter_center" | "meter_vertical" | "meter_vertical_mono".
    pub overlay_visualizer: String,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            asr: AsrConfig::default(),
            ai: AiPolishConfig::default(),
            hardware: HardwareConfig::default(),
            network: NetworkConfig::default(),
            hotkey_enabled: true,
            hotkey_vk: 0xA5,
            trigger_mode: "hold".into(),
            tap_threshold_ms: 300,
            remove_trailing_period: false,
            punctuation_to_space: false,
            output_mode: "clipboard".into(),
            clipboard_restore_delay_ms: 200,
            richedit_direct_insert: true,
            hotwords: Vec::new(),
            autostart: false,
            run_as_admin: false,
            rdp_hotkey_compat: false,
            mic_device: String::new(),
            history_enabled: true,
            history_limit: 500,
            history_retention_days: 30,
            lan_enabled: false,
            lan_port: 47654,
            lan_host: String::new(),
            bt_enabled: false,
            pair_id: String::new(),
            pair_secret: String::new(),
            theme: "dark".into(),
            language: "system".into(),
            overlay_layout: "left".into(),
            overlay_visualizer: "wave".into(),
        }
    }
}

impl Config {
    pub fn overlay_layout(&self) -> &'static str {
        match self.overlay_layout.as_str() {
            "bottom" => "bottom",
            "top" => "top",
            "header" => "header",
            "right" => "right",
            _ => "left",
        }
    }

    pub fn overlay_visualizer(&self) -> &'static str {
        let layout = self.overlay_layout();
        match self.overlay_visualizer.as_str() {
            "meter_rgb" => "meter_rgb",
            "meter_mono" => "meter_mono",
            "meter_center" => "meter_center",
            "meter_vertical" if matches!(layout, "left" | "right") => "meter_vertical",
            "meter_vertical_mono" if matches!(layout, "left" | "right") => "meter_vertical_mono",
            _ => "wave",
        }
    }
    /// Active primary keyboard VK code (0 when keyboard trigger is disabled / peripherals-only).
    pub fn active_hotkey_vk(&self) -> u32 {
        if self.hotkey_enabled {
            self.hotkey_vk
        } else {
            0
        }
    }

    /// Normalised trigger mode ("hold" | "toggle" | "hybrid"); unknown values fall back to "hold".
    pub fn trigger_mode(&self) -> &'static str {
        match self.trigger_mode.as_str() {
            "toggle" => "toggle",
            "hybrid" => "hybrid",
            _ => "hold",
        }
    }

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
        let path = config_path();
        let mut cfg = match std::fs::read_to_string(&path) {
            // Editors on Windows like to prepend a BOM; serde_json chokes on it.
            Ok(s) => match serde_json::from_str::<Config>(s.trim_start_matches('\u{feff}')) {
                Ok(cfg) => cfg,
                Err(e) => {
                    let backup = path.with_extension("json.corrupt.bak");
                    if let Err(be) = std::fs::copy(&path, &backup) {
                        log::warn(&format!("could not back up corrupt config: {be}"));
                    } else {
                        log::warn(&format!(
                            "backed up corrupt config.json to {}",
                            backup.display()
                        ));
                    }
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
        if cfg.network.proxy_url.trim().is_empty() {
            let legacy = if !cfg.asr.gemini.proxy.trim().is_empty() {
                std::mem::take(&mut cfg.asr.gemini.proxy)
            } else if !cfg.asr.deepgram.proxy.trim().is_empty() {
                std::mem::take(&mut cfg.asr.deepgram.proxy)
            } else {
                String::new()
            };
            if !legacy.trim().is_empty() {
                let trimmed = legacy.trim();
                if trimmed.to_ascii_lowercase().starts_with("socks5") {
                    cfg.network.proxy_type = "socks5".into();
                }
                cfg.network.proxy_url = trimmed.to_string();
                cfg.network.proxy_enabled = true;
            }
        }
        cfg.ai.migrate();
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
