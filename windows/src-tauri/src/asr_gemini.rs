//! Google Gemini Live API real-time streaming transcription (`gemini-transcribe-live-1`).
//!
//! Protocol: `BidiGenerateContent` bidirectional WebSocket on `generativelanguage.googleapis.com`.
//! - Setup frame selects `models/gemini-transcribe-live-1` + `inputAudioTranscription`
//!   (`mode: "VERBATIM" | "SMART"`, optional `languageCodes` & `customVocabulary`).
//! - Audio frames stream base64-encoded 16 kHz mono 16-bit PCM under `realtimeInput.audio`.
//! - Release sends `{"realtimeInput": {"audioStreamEnd": true}}` and collects finalized text.

use std::time::Duration;

use base64::Engine;
use futures_util::{SinkExt, StreamExt};
use tokio::sync::mpsc::UnboundedReceiver;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::Message;

use crate::asr::AsrEvent;
use crate::config::GeminiConfig;
use crate::ws_proxy;

const OPEN_TIMEOUT: Duration = Duration::from_secs(10);
const SETUP_TIMEOUT: Duration = Duration::from_secs(10);
const FINISH_TIMEOUT: Duration = Duration::from_secs(10);
const SILENCE_SETTLE_TIMEOUT: Duration = Duration::from_secs(3);

/// 100 ms of 16 kHz mono PCM (3200 bytes raw -> ~4268 chars base64).
const CHUNK_SAMPLES: usize = 1600;

const DEFAULT_MODEL: &str = "gemini-transcribe-live-1";
const DEFAULT_WS_PATH: &str =
    "/ws/google.ai.generativelanguage.v1beta.GenerativeService.BidiGenerateContent";
const DEFAULT_WS_BASE: &str = "wss://generativelanguage.googleapis.com";

pub async fn run_session(
    cfg: GeminiConfig,
    hotwords: Vec<String>,
    proxy: String,
    mut audio_rx: UnboundedReceiver<Vec<i16>>,
    events: tokio::sync::mpsc::UnboundedSender<AsrEvent>,
) {
    if let Err(e) = session(cfg, hotwords, &proxy, &mut audio_rx, &events).await {
        crate::log::error(&format!("gemini asr failed: {e:#}"));
        let _ = events.send(AsrEvent::Error(friendly(&e)));
    }
}

fn friendly(e: &anyhow::Error) -> String {
    let s = format!("{e:#}");
    if s.contains("401") || s.contains("403") || s.contains("API_KEY_INVALID") {
        "Gemini 鉴权失败：请检查 Google AI Studio API Key".into()
    } else if s.contains("404") || s.contains("not found") {
        "Gemini 接口返回 404：请检查模型 ID 或自定义接口地址".into()
    } else if s.contains("timed out") || s.contains("connect") || s.contains("dns") {
        format!("连不上 Gemini 服务（国内请在左侧「网络配置」开启代理）：{s}")
    } else {
        s
    }
}

fn endpoint(cfg: &GeminiConfig) -> anyhow::Result<String> {
    let key = cfg.api_key.trim();
    anyhow::ensure!(!key.is_empty(), "请先填写 Gemini API Key");

    let raw = cfg.endpoint.trim();
    let base = if raw.is_empty() {
        format!("{DEFAULT_WS_BASE}{DEFAULT_WS_PATH}")
    } else {
        let mut normalized = if let Some(rest) = raw.strip_prefix("https://") {
            format!("wss://{rest}")
        } else if let Some(rest) = raw.strip_prefix("http://") {
            format!("ws://{rest}")
        } else {
            raw.to_string()
        };
        if !normalized.contains("BidiGenerateContent") {
            normalized = format!("{}{}", normalized.trim_end_matches('/'), DEFAULT_WS_PATH);
        }
        normalized
    };

    let sep = if base.contains('?') { '&' } else { '?' };
    Ok(format!("{base}{sep}key={}", url_encode(key)))
}

fn url_encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

fn normalized_model(cfg: &GeminiConfig) -> String {
    let m = cfg.model.trim();
    let name = if m.is_empty() { DEFAULT_MODEL } else { m };
    if name.starts_with("models/") {
        name.to_string()
    } else {
        format!("models/{name}")
    }
}

fn language_codes(language: &str) -> Vec<String> {
    language
        .split(|c: char| c == ',' || c == '，' || c.is_whitespace())
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .map(|s| s.to_string())
        .collect()
}

fn setup_message(cfg: &GeminiConfig, hotwords: &[String]) -> serde_json::Value {
    let mode = if cfg.mode.trim().eq_ignore_ascii_case("SMART") {
        "SMART"
    } else {
        "VERBATIM"
    };
    let mut transcription = serde_json::Map::new();
    transcription.insert("mode".into(), mode.into());

    let langs = language_codes(&cfg.language);
    if !langs.is_empty() {
        transcription.insert("languageCodes".into(), langs.into());
    }
    let vocab: Vec<String> = hotwords
        .iter()
        .map(|w| w.trim())
        .filter(|w| !w.is_empty())
        .take(1000)
        .map(|w| w.to_string())
        .collect();
    if !vocab.is_empty() {
        transcription.insert("customVocabulary".into(), vocab.into());
    }

    serde_json::json!({
        "setup": {
            "model": normalized_model(cfg),
            "generationConfig": {
                "responseModalities": ["TEXT"],
            },
            "inputAudioTranscription": serde_json::Value::Object(transcription),
        }
    })
}

fn audio_chunk_message(pcm: &[i16]) -> String {
    let mut bytes = Vec::with_capacity(pcm.len() * 2);
    for sample in pcm {
        bytes.extend_from_slice(&sample.to_le_bytes());
    }
    let b64 = base64::engine::general_purpose::STANDARD.encode(&bytes);
    serde_json::json!({
        "realtimeInput": {
            "audio": {
                "data": b64,
                "mimeType": "audio/pcm;rate=16000",
            }
        }
    })
    .to_string()
}

fn stream_end_message() -> String {
    serde_json::json!({
        "realtimeInput": {
            "audioStreamEnd": true
        }
    })
    .to_string()
}

fn parse_message(msg: Message) -> Option<serde_json::Value> {
    // Gemini Live WebSocket frequently delivers JSON inside Binary frames.
    match msg {
        Message::Text(t) => serde_json::from_str(&t).ok(),
        Message::Binary(b) => serde_json::from_slice(&b).ok(),
        _ => None,
    }
}

#[derive(Debug, Default, PartialEq, Eq)]
struct ParsedServerEvent {
    setup_complete: bool,
    interim: Option<String>,
    final_text: Option<String>,
    final_finished: bool,
    turn_complete: bool,
    error: Option<String>,
}

fn parse_server_event(v: &serde_json::Value) -> ParsedServerEvent {
    let mut ev = ParsedServerEvent::default();
    if let Some(err) = v.get("error") {
        let msg = err
            .get("message")
            .and_then(|m| m.as_str())
            .unwrap_or("Gemini 服务返回错误");
        ev.error = Some(msg.to_string());
        return ev;
    }
    if v.get("setupComplete").is_some() {
        ev.setup_complete = true;
    }
    if let Some(sc) = v.get("serverContent") {
        if let Some(interim) = sc
            .get("interimInputTranscription")
            .and_then(|t| t.get("text"))
            .and_then(|s| s.as_str())
        {
            ev.interim = Some(interim.to_string());
        }
        if let Some(it) = sc.get("inputTranscription") {
            if let Some(text) = it.get("text").and_then(|s| s.as_str()) {
                ev.final_text = Some(text.to_string());
            }
            if it.get("finished").and_then(|b| b.as_bool()).unwrap_or(false) {
                ev.final_finished = true;
            }
        }
        if sc
            .get("turnComplete")
            .and_then(|b| b.as_bool())
            .unwrap_or(false)
        {
            ev.turn_complete = true;
        }
    }
    ev
}

fn join_segments(committed: &str, current: &str) -> String {
    let a = committed.trim();
    let b = current.trim();
    if a.is_empty() {
        return b.to_string();
    }
    if b.is_empty() {
        return a.to_string();
    }
    // Insert a space only when joining two ASCII/Latin word boundaries.
    let need_space = a
        .chars()
        .last()
        .map(|c| c.is_ascii_alphanumeric())
        .unwrap_or(false)
        && b.chars()
            .next()
            .map(|c| c.is_ascii_alphanumeric())
            .unwrap_or(false);
    if need_space {
        format!("{a} {b}")
    } else {
        format!("{a}{b}")
    }
}

async fn sleep_until_opt(deadline: Option<tokio::time::Instant>) {
    match deadline {
        Some(d) => tokio::time::sleep_until(d).await,
        None => std::future::pending::<()>().await,
    }
}

async fn session(
    cfg: GeminiConfig,
    hotwords: Vec<String>,
    proxy: &str,
    audio_rx: &mut UnboundedReceiver<Vec<i16>>,
    events: &tokio::sync::mpsc::UnboundedSender<AsrEvent>,
) -> anyhow::Result<()> {
    let url = endpoint(&cfg)?;
    let req = url.as_str().into_client_request()?;
    let (ws, _) = ws_proxy::connect_ws(req, proxy, OPEN_TIMEOUT).await?;
    let (mut sink, mut stream) = ws.split();

    sink.send(Message::Text(setup_message(&cfg, &hotwords).to_string()))
        .await?;

    // Wait for `setupComplete` before streaming audio frames.
    let setup_deadline = tokio::time::Instant::now() + SETUP_TIMEOUT;
    loop {
        tokio::select! {
            msg = stream.next() => {
                let Some(msg) = msg else {
                    anyhow::bail!("Gemini 在会话初始化前关闭了连接");
                };
                match msg? {
                    Message::Close(frame) => {
                        let reason = frame.map(|f| f.reason.to_string()).unwrap_or_default();
                        anyhow::bail!("Gemini 拒绝了连接：{}", if reason.is_empty() { "请检查 API Key 或模型权限" } else { &reason });
                    }
                    other => {
                        if let Some(val) = parse_message(other) {
                            let ev = parse_server_event(&val);
                            if let Some(err) = ev.error {
                                anyhow::bail!(err);
                            }
                            if ev.setup_complete {
                                break;
                            }
                        }
                    }
                }
            }
            _ = tokio::time::sleep_until(setup_deadline) => {
                anyhow::bail!("等待 Gemini 会话初始化超时");
            }
        }
    }

    let mut pcm_buf: Vec<i16> = Vec::with_capacity(CHUNK_SAMPLES * 2);
    let mut sent_audio = false;
    let mut committed = String::new();
    let mut interim = String::new();
    let mut last_emitted = String::new();
    let mut audio_done = false;
    let mut deadline: Option<tokio::time::Instant> = None;

    loop {
        tokio::select! {
            chunk = audio_rx.recv(), if !audio_done => {
                match chunk {
                    Some(pcm) => {
                        pcm_buf.extend_from_slice(&pcm);
                        while pcm_buf.len() >= CHUNK_SAMPLES {
                            let pkt: Vec<i16> = pcm_buf.drain(..CHUNK_SAMPLES).collect();
                            sent_audio = true;
                            sink.send(Message::Text(audio_chunk_message(&pkt))).await?;
                        }
                    }
                    None => {
                        audio_done = true;
                        if !sent_audio && pcm_buf.is_empty() {
                            break;
                        }
                        if !pcm_buf.is_empty() {
                            let rest = std::mem::take(&mut pcm_buf);
                            sink.send(Message::Text(audio_chunk_message(&rest))).await?;
                        }
                        sink.send(Message::Text(stream_end_message())).await?;
                        let wait = if committed.is_empty() && interim.is_empty() {
                            SILENCE_SETTLE_TIMEOUT
                        } else {
                            FINISH_TIMEOUT
                        };
                        deadline = Some(tokio::time::Instant::now() + wait);
                    }
                }
            }
            msg = stream.next() => {
                let Some(msg) = msg else { break };
                match msg? {
                    Message::Close(_) => break,
                    other => {
                        let Some(val) = parse_message(other) else { continue };
                        let ev = parse_server_event(&val);
                        if let Some(err) = ev.error {
                            anyhow::bail!(err);
                        }
                        if let Some(t) = ev.final_text {
                            if !t.is_empty() {
                                committed = join_segments(&committed, &t);
                                interim.clear();
                            }
                        }
                        if let Some(t) = ev.interim {
                            interim = t;
                        }
                        let combined = join_segments(&committed, &interim);
                        if combined != last_emitted {
                            last_emitted = combined.clone();
                            let _ = events.send(AsrEvent::Partial(combined));
                        }
                        if audio_done && (ev.turn_complete || ev.final_finished) {
                            break;
                        }
                    }
                }
            }
            _ = sleep_until_opt(deadline) => {
                break;
            }
        }
    }

    let final_text = join_segments(&committed, &interim);
    let _ = events.send(AsrEvent::Final(final_text));
    let _ = sink.close().await;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn setup_message_defaults_to_verbatim_and_includes_hotwords() {
        let cfg = GeminiConfig::default();
        let msg = setup_message(&cfg, &["TapSay".into(), "DeepSeek".into()]);
        assert_eq!(msg["setup"]["model"], "models/gemini-transcribe-live-1");
        assert_eq!(msg["setup"]["inputAudioTranscription"]["mode"], "VERBATIM");
        assert_eq!(
            msg["setup"]["inputAudioTranscription"]["customVocabulary"],
            serde_json::json!(["TapSay", "DeepSeek"])
        );
        assert!(msg["setup"]["inputAudioTranscription"]
            .get("languageCodes")
            .is_none());
    }

    #[test]
    fn setup_message_supports_smart_mode_and_languages() {
        let cfg = GeminiConfig {
            mode: "SMART".into(),
            language: "zh-CN, en-US".into(),
            ..GeminiConfig::default()
        };
        let msg = setup_message(&cfg, &[]);
        assert_eq!(msg["setup"]["inputAudioTranscription"]["mode"], "SMART");
        assert_eq!(
            msg["setup"]["inputAudioTranscription"]["languageCodes"],
            serde_json::json!(["zh-CN", "en-US"])
        );
    }

    #[test]
    fn parses_interim_and_final_server_events() {
        let v = serde_json::json!({
            "serverContent": {
                "interimInputTranscription": { "text": "hello wor" },
                "inputTranscription": { "text": "hello world", "finished": true },
                "turnComplete": true
            }
        });
        let ev = parse_server_event(&v);
        assert_eq!(ev.interim.as_deref(), Some("hello wor"));
        assert_eq!(ev.final_text.as_deref(), Some("hello world"));
        assert!(ev.final_finished);
        assert!(ev.turn_complete);
    }

    #[test]
    fn endpoint_normalizes_custom_https_proxy() {
        let cfg = GeminiConfig {
            api_key: "AIza-test".into(),
            endpoint: "https://my-proxy.example.com".into(),
            ..GeminiConfig::default()
        };
        let url = endpoint(&cfg).unwrap();
        assert_eq!(
            url,
            "wss://my-proxy.example.com/ws/google.ai.generativelanguage.v1beta.GenerativeService.BidiGenerateContent?key=AIza-test"
        );
    }
}
