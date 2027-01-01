//! Deepgram real-time streaming ASR (`wss://api.deepgram.com/v1/listen`, Nova-3 / Nova-2).
//!
//! Streams raw 16 kHz mono 16-bit PCM binary frames, renders live interim transcripts,
//! and sends `{"type": "CloseStream"}` on key release to flush final text cleanly.

use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use tokio::sync::mpsc::UnboundedReceiver;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::http::HeaderValue;
use tokio_tungstenite::tungstenite::Message;

use crate::asr::AsrEvent;
use crate::config::DeepgramConfig;
use crate::ws_proxy;

const OPEN_TIMEOUT: Duration = Duration::from_secs(10);
const FINISH_TIMEOUT: Duration = Duration::from_secs(10);
const DEFAULT_ENDPOINT: &str = "wss://api.deepgram.com/v1/listen";
const DEFAULT_MODEL: &str = "nova-3";

/// 100 ms of 16 kHz mono PCM.
const CHUNK_SAMPLES: usize = 1600;

pub async fn run_session(
    cfg: DeepgramConfig,
    hotwords: Vec<String>,
    proxy: String,
    mut audio_rx: UnboundedReceiver<Vec<i16>>,
    events: tokio::sync::mpsc::UnboundedSender<AsrEvent>,
) {
    if let Err(e) = session(cfg, hotwords, &proxy, &mut audio_rx, &events).await {
        crate::log::error(&format!("deepgram asr failed: {e:#}"));
        let _ = events.send(AsrEvent::Error(friendly(&e)));
    }
}

fn friendly(e: &anyhow::Error) -> String {
    let s = format!("{e:#}");
    if s.contains("401") || s.contains("403") {
        "Deepgram 鉴权失败：请检查 API Key".into()
    } else if s.contains("400") || s.contains("404") {
        format!("Deepgram 参数或接口错误：{s}")
    } else if s.contains("timed out") || s.contains("connect") || s.contains("dns") {
        format!("连不上 Deepgram 服务（国内请在左侧「网络配置」开启代理）：{s}")
    } else {
        s
    }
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

fn build_url(cfg: &DeepgramConfig, hotwords: &[String]) -> anyhow::Result<String> {
    anyhow::ensure!(!cfg.api_key.trim().is_empty(), "请先填写 Deepgram API Key");
    let raw_base = cfg.endpoint.trim();
    let base = if raw_base.is_empty() {
        DEFAULT_ENDPOINT.to_string()
    } else if let Some(rest) = raw_base.strip_prefix("https://") {
        format!("wss://{rest}")
    } else if let Some(rest) = raw_base.strip_prefix("http://") {
        format!("ws://{rest}")
    } else {
        raw_base.to_string()
    };

    let model = {
        let m = cfg.model.trim();
        if m.is_empty() { DEFAULT_MODEL } else { m }
    };
    let mut params = vec![
        format!("model={}", url_encode(model)),
        "encoding=linear16".to_string(),
        "sample_rate=16000".to_string(),
        "channels=1".to_string(),
        "interim_results=true".to_string(),
        "punctuate=true".to_string(),
    ];
    let lang = cfg.language.trim();
    if !lang.is_empty() {
        params.push(format!("language={}", url_encode(lang)));
    }
    if cfg.smart_format {
        params.push("smart_format=true".to_string());
    }
    // Nova-3 uses `keyterm`; Nova-2 uses `keywords`.
    let hw_param = if model.to_ascii_lowercase().starts_with("nova-3") {
        "keyterm"
    } else {
        "keywords"
    };
    for word in hotwords
        .iter()
        .map(|w| w.trim())
        .filter(|w| !w.is_empty())
        .take(100)
    {
        params.push(format!("{hw_param}={}", url_encode(word)));
    }

    let sep = if base.contains('?') { '&' } else { '?' };
    Ok(format!("{base}{sep}{}", params.join("&")))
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

fn parse_result(v: &serde_json::Value) -> Option<(String, bool)> {
    if v.get("type").and_then(|t| t.as_str()) != Some("Results") {
        return None;
    }
    let transcript = v
        .pointer("/channel/alternatives/0/transcript")
        .and_then(|s| s.as_str())
        .unwrap_or("")
        .to_string();
    let is_final = v.get("is_final").and_then(|b| b.as_bool()).unwrap_or(false);
    Some((transcript, is_final))
}

async fn sleep_until_opt(deadline: Option<tokio::time::Instant>) {
    match deadline {
        Some(d) => tokio::time::sleep_until(d).await,
        None => std::future::pending::<()>().await,
    }
}

async fn session(
    cfg: DeepgramConfig,
    hotwords: Vec<String>,
    proxy: &str,
    audio_rx: &mut UnboundedReceiver<Vec<i16>>,
    events: &tokio::sync::mpsc::UnboundedSender<AsrEvent>,
) -> anyhow::Result<()> {
    let url = build_url(&cfg, &hotwords)?;
    let mut req = url.as_str().into_client_request()?;
    req.headers_mut().insert(
        "Authorization",
        HeaderValue::from_str(&format!("Token {}", cfg.api_key.trim()))?,
    );

    let (ws, _) = ws_proxy::connect_ws(req, proxy, OPEN_TIMEOUT).await?;
    let (mut sink, mut stream) = ws.split();

    let mut pcm_buf: Vec<i16> = Vec::with_capacity(CHUNK_SAMPLES * 2);
    let mut sent_audio = false;
    let mut committed = String::new();
    let mut interim = String::new();
    let mut last_emitted = String::new();
    let mut audio_done = false;
    let mut deadline: Option<tokio::time::Instant> = None;

    let to_bytes = |s: &[i16]| -> Vec<u8> {
        let mut out = Vec::with_capacity(s.len() * 2);
        for sample in s {
            out.extend_from_slice(&sample.to_le_bytes());
        }
        out
    };

    loop {
        tokio::select! {
            chunk = audio_rx.recv(), if !audio_done => {
                match chunk {
                    Some(pcm) => {
                        pcm_buf.extend_from_slice(&pcm);
                        while pcm_buf.len() >= CHUNK_SAMPLES {
                            let pkt: Vec<i16> = pcm_buf.drain(..CHUNK_SAMPLES).collect();
                            sent_audio = true;
                            sink.send(Message::Binary(to_bytes(&pkt))).await?;
                        }
                    }
                    None => {
                        audio_done = true;
                        if !sent_audio && pcm_buf.is_empty() {
                            break;
                        }
                        if !pcm_buf.is_empty() {
                            let rest = std::mem::take(&mut pcm_buf);
                            sink.send(Message::Binary(to_bytes(&rest))).await?;
                        }
                        sink.send(Message::Text(r#"{"type":"CloseStream"}"#.into())).await?;
                        deadline = Some(tokio::time::Instant::now() + FINISH_TIMEOUT);
                    }
                }
            }
            msg = stream.next() => {
                let Some(msg) = msg else { break };
                match msg? {
                    Message::Close(_) => break,
                    Message::Text(t) => {
                        let Ok(val) = serde_json::from_str::<serde_json::Value>(&t) else {
                            continue;
                        };
                        if val.get("type").and_then(|s| s.as_str()) == Some("Error") {
                            let msg = val
                                .get("description")
                                .or_else(|| val.get("message"))
                                .and_then(|s| s.as_str())
                                .unwrap_or("Deepgram 服务错误");
                            anyhow::bail!("{msg}");
                        }
                        if val.get("type").and_then(|s| s.as_str()) == Some("Metadata") && audio_done {
                            break;
                        }
                        if let Some((text, is_final)) = parse_result(&val) {
                            if is_final {
                                if !text.trim().is_empty() {
                                    committed = join_segments(&committed, &text);
                                }
                                interim.clear();
                            } else {
                                interim = text;
                            }
                            let combined = join_segments(&committed, &interim);
                            if combined != last_emitted {
                                last_emitted = combined.clone();
                                let _ = events.send(AsrEvent::Partial(combined));
                            }
                        }
                    }
                    _ => {}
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
    fn builds_nova3_url_with_keyterms() {
        let cfg = DeepgramConfig {
            api_key: "dg-key".into(),
            ..DeepgramConfig::default()
        };
        let url = build_url(&cfg, &["TapSay".into(), "DeepSeek".into()]).unwrap();
        assert!(url.starts_with("wss://api.deepgram.com/v1/listen?"));
        assert!(url.contains("model=nova-3"));
        assert!(url.contains("language=multi"));
        assert!(url.contains("smart_format=true"));
        assert!(url.contains("keyterm=TapSay"));
        assert!(url.contains("keyterm=DeepSeek"));
    }

    #[test]
    fn builds_nova2_url_with_keywords() {
        let cfg = DeepgramConfig {
            api_key: "dg-key".into(),
            model: "nova-2".into(),
            language: "zh-CN".into(),
            smart_format: false,
            ..DeepgramConfig::default()
        };
        let url = build_url(&cfg, &["Kubernetes".into()]).unwrap();
        assert!(url.contains("model=nova-2"));
        assert!(url.contains("language=zh-CN"));
        assert!(!url.contains("smart_format=true"));
        assert!(url.contains("keywords=Kubernetes"));
    }

    #[test]
    fn parses_deepgram_results_frame() {
        let v = serde_json::json!({
            "type": "Results",
            "is_final": true,
            "channel": { "alternatives": [{ "transcript": "Hello TapSay" }] }
        });
        assert_eq!(parse_result(&v), Some(("Hello TapSay".into(), true)));
    }
}
