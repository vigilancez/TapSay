//! Doubao (Volcengine) streaming ASR client — "大模型流式语音识别" v3 binary protocol.
//!
//! Frame layout: 4-byte header | [4-byte sequence] | 4-byte payload size | payload
//!   header[0] = protocol version(4b)=1 | header size(4b)=1 (×4 bytes)
//!   header[1] = message type(4b) | flags(4b)
//!   header[2] = serialization(4b) | compression(4b)
//!   header[3] = reserved

use crate::config::DoubaoConfig;
use flate2::{read::GzDecoder, write::GzEncoder, Compression};
use futures_util::{SinkExt, StreamExt};
use std::io::{Read, Write};
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender};
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::http::HeaderValue;
use tokio_tungstenite::tungstenite::Message;

const MSG_FULL_CLIENT_REQUEST: u8 = 0b0001;
const MSG_AUDIO_ONLY: u8 = 0b0010;
const MSG_FULL_SERVER_RESPONSE: u8 = 0b1001;
const MSG_ERROR: u8 = 0b1111;

const FLAG_LAST_NO_SEQ: u8 = 0b0010;
const SER_NONE: u8 = 0b0000;
const SER_JSON: u8 = 0b0001;
const COMP_GZIP: u8 = 0b0001;

/// 200 ms of 16 kHz mono PCM
const PACKET_SAMPLES: usize = 3200;

#[derive(Debug, Clone)]
pub enum AsrEvent {
    /// Full text recognised so far (may still change)
    Partial(String),
    /// Final full text; the session is over
    Final(String),
    Error(String),
}

fn gzip(data: &[u8]) -> Vec<u8> {
    let mut e = GzEncoder::new(Vec::new(), Compression::fast());
    let _ = e.write_all(data);
    e.finish().unwrap_or_default()
}

fn gunzip(data: &[u8]) -> anyhow::Result<Vec<u8>> {
    let mut out = Vec::new();
    GzDecoder::new(data).read_to_end(&mut out)?;
    Ok(out)
}

fn frame(msg_type: u8, flags: u8, ser: u8, payload: &[u8]) -> Vec<u8> {
    let body = gzip(payload);
    let mut f = Vec::with_capacity(8 + body.len());
    f.extend_from_slice(&[0x11, (msg_type << 4) | flags, (ser << 4) | COMP_GZIP, 0x00]);
    f.extend_from_slice(&(body.len() as u32).to_be_bytes());
    f.extend_from_slice(&body);
    f
}

struct ServerMsg {
    is_last: bool,
    text: Option<String>,
    error: Option<String>,
}

fn parse_server(data: &[u8]) -> anyhow::Result<ServerMsg> {
    anyhow::ensure!(data.len() >= 4, "short frame");
    let header_len = ((data[0] & 0x0f) as usize) * 4;
    let msg_type = data[1] >> 4;
    let flags = data[1] & 0x0f;
    let compression = data[2] & 0x0f;
    let mut p = header_len;
    let read_u32 = |p: &mut usize| -> anyhow::Result<u32> {
        anyhow::ensure!(data.len() >= *p + 4, "truncated frame");
        let v = u32::from_be_bytes(data[*p..*p + 4].try_into().unwrap());
        *p += 4;
        Ok(v)
    };
    match msg_type {
        MSG_ERROR => {
            let code = read_u32(&mut p)?;
            let size = read_u32(&mut p)? as usize;
            let raw = &data[p..(p + size).min(data.len())];
            let msg = if compression == COMP_GZIP {
                gunzip(raw).unwrap_or_else(|_| raw.to_vec())
            } else {
                raw.to_vec()
            };
            Ok(ServerMsg {
                is_last: true,
                text: None,
                error: Some(format!("识别服务错误 {code}: {}", String::from_utf8_lossy(&msg))),
            })
        }
        MSG_FULL_SERVER_RESPONSE => {
            if flags & 0b0001 != 0 {
                read_u32(&mut p)?; // sequence
            }
            let size = read_u32(&mut p)? as usize;
            let raw = &data[p..(p + size).min(data.len())];
            let payload = if compression == COMP_GZIP { gunzip(raw)? } else { raw.to_vec() };
            let text = if payload.is_empty() {
                None
            } else {
                let v: serde_json::Value = serde_json::from_slice(&payload)?;
                v.pointer("/result/text").and_then(|t| t.as_str()).map(|s| s.to_string())
            };
            Ok(ServerMsg { is_last: flags & 0b0010 != 0, text, error: None })
        }
        _ => Ok(ServerMsg { is_last: false, text: None, error: None }),
    }
}

/// Runs one recognition session. Feed PCM through `audio_rx`; drop the sender to
/// signal end-of-speech. Results are pushed to `events`; the last event is always
/// `Final` or `Error`.
pub async fn run_session(
    cfg: DoubaoConfig,
    hotwords: Vec<String>,
    proxy: String,
    mut audio_rx: UnboundedReceiver<Vec<i16>>,
    events: UnboundedSender<AsrEvent>,
) {
    if let Err(e) = session_inner(cfg, hotwords, &proxy, &mut audio_rx, &events).await {
        crate::log::error(&format!("asr session failed: {e:#}"));
        let _ = events.send(AsrEvent::Error(friendly_error(&e)));
    }
}

fn friendly_error(e: &anyhow::Error) -> String {
    let s = format!("{e:#}");
    if s.contains("401") || s.contains("403") {
        "鉴权失败：请检查 API Key 和资源 ID".into()
    } else if s.contains("dns") || s.contains("connect") || s.contains("os error") {
        format!("连不上识别服务，请检查网络（{s}）")
    } else {
        s
    }
}

async fn session_inner(
    cfg: DoubaoConfig,
    hotwords: Vec<String>,
    proxy: &str,
    audio_rx: &mut UnboundedReceiver<Vec<i16>>,
    events: &UnboundedSender<AsrEvent>,
) -> anyhow::Result<()> {
    let mut req = cfg.endpoint.as_str().into_client_request()?;
    let h = req.headers_mut();
    h.insert("X-Api-Key", HeaderValue::from_str(cfg.api_key.trim())?);
    h.insert("X-Api-Resource-Id", HeaderValue::from_str(cfg.resource_id.trim())?);
    let connect_id = uuid::Uuid::new_v4().to_string();
    h.insert("X-Api-Connect-Id", HeaderValue::from_str(&connect_id)?);

    let (ws, resp) = crate::ws_proxy::connect_ws(req, proxy, std::time::Duration::from_secs(8))
        .await
        .map_err(|e| anyhow::anyhow!("连接识别服务失败：{e:#}"))?;
    let logid = resp
        .headers()
        .get("X-Tt-Logid")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("-")
        .to_string();
    crate::log::info(&format!("asr connected, connect_id={connect_id} logid={logid}"));
    let (mut sink, mut stream) = ws.split();

    let request = build_full_client_request(&cfg, &hotwords);
    sink.send(Message::Binary(frame(
        MSG_FULL_CLIENT_REQUEST,
        0,
        SER_JSON,
        request.to_string().as_bytes(),
    )))
    .await?;

    let mut buf: Vec<i16> = Vec::with_capacity(PACKET_SAMPLES * 2);
    let mut sent_audio = false;
    let mut audio_done = false;
    let mut last_text = String::new();
    let to_bytes = |s: &[i16]| s.iter().flat_map(|v| v.to_le_bytes()).collect::<Vec<u8>>();

    loop {
        tokio::select! {
            chunk = audio_rx.recv(), if !audio_done => {
                match chunk {
                    Some(pcm) => {
                        buf.extend_from_slice(&pcm);
                        while buf.len() >= PACKET_SAMPLES {
                            let pkt: Vec<i16> = buf.drain(..PACKET_SAMPLES).collect();
                            sent_audio = true;
                            sink.send(Message::Binary(frame(MSG_AUDIO_ONLY, 0, SER_NONE, &to_bytes(&pkt)))).await?;
                        }
                    }
                    None => {
                        audio_done = true;
                        let rest = std::mem::take(&mut buf);
                        if !sent_audio && rest.is_empty() {
                            // Released before mic produced any PCM sample: close cleanly so
                            // Volcengine doesn't reject an empty session with error 45000002.
                            break;
                        }
                        sink.send(Message::Binary(frame(MSG_AUDIO_ONLY, FLAG_LAST_NO_SEQ, SER_NONE, &to_bytes(&rest)))).await?;
                    }
                }
            }
            msg = stream.next() => {
                let msg = match msg {
                    Some(m) => m?,
                    None => break,
                };
                match msg {
                    Message::Binary(data) => {
                        let m = parse_server(&data)?;
                        if let Some(err) = m.error {
                            anyhow::bail!(err);
                        }
                        if let Some(t) = m.text {
                            if t != last_text {
                                last_text = t;
                                if !m.is_last {
                                    let _ = events.send(AsrEvent::Partial(last_text.clone()));
                                }
                            }
                        }
                        if m.is_last {
                            break;
                        }
                    }
                    Message::Close(_) => break,
                    _ => {}
                }
            }
        }
    }
    let _ = events.send(AsrEvent::Final(last_text));
    let _ = sink.close().await;
    Ok(())
}

fn build_full_client_request(cfg: &DoubaoConfig, hotwords: &[String]) -> serde_json::Value {
    let mut request = serde_json::json!({
        "user": { "uid": "tapsay" },
        "audio": { "format": "pcm", "codec": "raw", "rate": 16000, "bits": 16, "channel": 1 },
        "request": {
            "model_name": "bigmodel",
            "enable_itn": true,
            "enable_punc": true,
            "enable_ddc": cfg.enable_ddc,
            "result_type": "full",
        }
    });
    // Dual-pass non-streaming refinement applies to the bidirectional streaming endpoint;
    // omit it on `bigmodel_nostream` where every utterance is already non-streaming.
    if cfg.enable_nonstream && !cfg.endpoint.contains("bigmodel_nostream") {
        request["request"]["enable_nonstream"] = serde_json::json!(true);
    }
    let words: Vec<_> = hotwords
        .iter()
        .map(|w| w.trim())
        .filter(|w| !w.is_empty())
        .map(|w| serde_json::json!({ "word": w }))
        .collect();
    if !words.is_empty() {
        let ctx = serde_json::json!({ "hotwords": words }).to_string();
        request["request"]["corpus"] = serde_json::json!({ "context": ctx });
    }
    request
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn async_mode_enables_nonstream_by_default() {
        let cfg = DoubaoConfig::default();
        let req = build_full_client_request(&cfg, &[]);
        assert_eq!(req["request"]["enable_nonstream"], serde_json::json!(true));
        assert_eq!(req["request"]["enable_ddc"], serde_json::json!(false));
    }

    #[test]
    fn async_mode_omits_nonstream_when_disabled() {
        let cfg = DoubaoConfig {
            enable_nonstream: false,
            enable_ddc: true,
            ..DoubaoConfig::default()
        };
        let req = build_full_client_request(&cfg, &[]);
        assert!(req["request"].get("enable_nonstream").is_none());
        assert_eq!(req["request"]["enable_ddc"], serde_json::json!(true));
    }

    #[test]
    fn nostream_endpoint_omits_enable_nonstream() {
        let cfg = DoubaoConfig {
            endpoint: "wss://openspeech.bytedance.com/api/v3/sauc/bigmodel_nostream".into(),
            enable_nonstream: true,
            ..DoubaoConfig::default()
        };
        let req = build_full_client_request(&cfg, &[]);
        assert!(req["request"].get("enable_nonstream").is_none());
    }
}
