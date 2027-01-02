//! OpenAI-compatible `/v1/audio/transcriptions`, i.e. the de-facto local-ASR shape used by
//! whisper.cpp's server, faster-whisper, FunASR wrappers and LM Studio.
//!
//! This is a batch protocol: the whole utterance is uploaded once the key is released, so
//! there are no partial results — the overlay shows "识别中…" until the text arrives.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use tokio::sync::mpsc::UnboundedReceiver;

use crate::asr::AsrEvent;
use crate::config::OpenAiConfig;

const TIMEOUT_SECS: u64 = 60;

pub async fn run_session(
    cfg: OpenAiConfig,
    hotwords: Vec<String>,
    proxy: String,
    mut audio_rx: UnboundedReceiver<Vec<i16>>,
    events: tokio::sync::mpsc::UnboundedSender<AsrEvent>,
    cancelled: Arc<AtomicBool>,
) {
    let mut pcm: Vec<i16> = Vec::new();
    while let Some(chunk) = audio_rx.recv().await {
        if cancelled.load(Ordering::SeqCst) {
            return;
        }
        pcm.extend_from_slice(&chunk);
    }
    if cancelled.load(Ordering::SeqCst) {
        return;
    }
    if pcm.is_empty() {
        let _ = events.send(AsrEvent::Final(String::new()));
        return;
    }
    match transcribe(cfg, &hotwords, &proxy, &pcm).await {
        Ok(text) => {
            let _ = events.send(AsrEvent::Final(text));
        }
        Err(e) => {
            crate::log::error(&format!("openai-compatible asr failed: {e:#}"));
            let _ = events.send(AsrEvent::Error(friendly(&e)));
        }
    }
}

fn friendly(e: &anyhow::Error) -> String {
    let s = format!("{e:#}");
    if s.contains("401") || s.contains("403") {
        "本地/其他模型鉴权失败：请检查 API Key".into()
    } else if s.contains("connect") || s.contains("dns") || s.contains("os error") {
        format!("连不上语音服务，请确认地址可访问（{s}）")
    } else if s.contains("404") {
        "接口返回 404：base URL 是否少了 /v1 或路径不对".into()
    } else {
        s
    }
}

async fn transcribe(
    cfg: OpenAiConfig,
    hotwords: &[String],
    proxy: &str,
    pcm: &[i16],
) -> anyhow::Result<String> {
    let base = cfg.base_url.trim().trim_end_matches('/');
    if base.is_empty() {
        anyhow::bail!("还没有填写服务地址");
    }
    let url = format!("{base}/audio/transcriptions");

    let wav = wav_bytes(pcm);
    let boundary = "----tapsay7d1f3c";
    let mut body: Vec<u8> = Vec::with_capacity(wav.len() + 512);
    body.extend_from_slice(format!(
        "--{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"audio.wav\"\r\nContent-Type: audio/wav\r\n\r\n"
    ).as_bytes());
    body.extend_from_slice(&wav);
    body.extend_from_slice(b"\r\n");
    field(
        &mut body,
        boundary,
        "model",
        if cfg.model.trim().is_empty() {
            "whisper-1"
        } else {
            cfg.model.trim()
        },
    );
    if !cfg.language.trim().is_empty() {
        field(&mut body, boundary, "language", cfg.language.trim());
    }
    let words: Vec<&str> = hotwords
        .iter()
        .map(|w| w.trim())
        .filter(|w| !w.is_empty())
        .collect();
    if !words.is_empty() {
        field(&mut body, boundary, "prompt", &words.join(", "));
    }
    body.extend_from_slice(format!("--{boundary}--\r\n").as_bytes());

    let client =
        crate::ws_proxy::build_http_client(Duration::from_secs(TIMEOUT_SECS), proxy, &url, None)?;
    let mut req = client
        .post(&url)
        .header(
            "Content-Type",
            format!("multipart/form-data; boundary={boundary}"),
        )
        .body(body);
    if !cfg.api_key.trim().is_empty() {
        req = req.bearer_auth(cfg.api_key.trim());
    }
    let resp = req.send().await?;
    let status = resp.status();
    let text = resp.text().await?;
    if !status.is_success() {
        anyhow::bail!("HTTP {status}: {}", text.trim());
    }
    Ok(parse_text(&text))
}

/// Servers answer either `{"text": "..."}` or bare text depending on `response_format`.
fn field(out: &mut Vec<u8>, boundary: &str, name: &str, value: &str) {
    out.extend_from_slice(
        format!("--{boundary}\r\nContent-Disposition: form-data; name=\"{name}\"\r\n\r\n{value}\r\n")
            .as_bytes(),
    );
}

fn parse_text(raw: &str) -> String {
    if let Ok(v) = serde_json::from_str::<serde_json::Value>(raw) {
        if let Some(t) = v.get("text").and_then(|t| t.as_str()) {
            return t.trim().to_string();
        }
    }
    raw.trim().to_string()
}

/// 44-byte RIFF header + 16-bit mono PCM at 16 kHz.
fn wav_bytes(pcm: &[i16]) -> Vec<u8> {
    let data_len = (pcm.len() * 2) as u32;
    let mut out = Vec::with_capacity(44 + data_len as usize);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data_len).to_le_bytes());
    out.extend_from_slice(b"WAVE");
    out.extend_from_slice(b"fmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes()); // PCM
    out.extend_from_slice(&1u16.to_le_bytes()); // mono
    out.extend_from_slice(&16_000u32.to_le_bytes());
    out.extend_from_slice(&(16_000u32 * 2).to_le_bytes()); // byte rate
    out.extend_from_slice(&2u16.to_le_bytes()); // block align
    out.extend_from_slice(&16u16.to_le_bytes()); // bits per sample
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_len.to_le_bytes());
    for s in pcm {
        out.extend_from_slice(&s.to_le_bytes());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wav_header_is_44_bytes_and_sized() {
        let samples = vec![0i16; 1600];
        let bytes = wav_bytes(&samples);
        assert_eq!(bytes.len(), 44 + 3200);
        assert_eq!(&bytes[0..4], b"RIFF");
        assert_eq!(&bytes[8..12], b"WAVE");
        // RIFF size = total - 8
        assert_eq!(u32::from_le_bytes(bytes[4..8].try_into().unwrap()), 3236);
    }

    #[test]
    fn parses_json_and_plain_text() {
        assert_eq!(parse_text(r#"{"text":"你好"}"#), "你好");
        assert_eq!(parse_text("  你好  "), "你好");
    }

    #[tokio::test]
    async fn cancelled_session_never_uploads_audio() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let hits = Arc::new(AtomicBool::new(false));
        let hits_bg = hits.clone();
        let server = tokio::spawn(async move {
            if listener.accept().await.is_ok() {
                hits_bg.store(true, Ordering::SeqCst);
            }
        });

        let cfg = OpenAiConfig {
            base_url: format!("http://127.0.0.1:{port}/v1"),
            api_key: String::new(),
            model: "whisper-1".into(),
            language: "zh".into(),
        };
        let (audio_tx, audio_rx) = tokio::sync::mpsc::unbounded_channel();
        let (ev_tx, mut ev_rx) = tokio::sync::mpsc::unbounded_channel();
        let cancelled = Arc::new(AtomicBool::new(false));

        audio_tx.send(vec![1200i16; 1600]).unwrap();
        cancelled.store(true, Ordering::SeqCst);
        drop(audio_tx);

        run_session(cfg, Vec::new(), String::new(), audio_rx, ev_tx, cancelled).await;
        assert!(ev_rx.try_recv().is_err());
        assert!(!hits.load(Ordering::SeqCst));
        server.abort();
    }
}
