//! Qwen-Audio ASR WebSocket duplex family (Alibaba Cloud DashScope / Model Studio):
//! - `qwen-audio-4-asr-streaming`: 4th-gen streaming ASR with live captions (default).
//! - `qwen-audio-3.1-asr-flash-streaming`: 3.1-gen streaming ASR with live captions.
//! - `qwen-audio-3.1-asr-flash-message`: 3.1-gen short voice input / messaging ASR.

use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use tokio::sync::mpsc::UnboundedReceiver;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::Message;

use crate::asr::AsrEvent;
use crate::config::QwenConfig;

const OPEN_TIMEOUT: Duration = Duration::from_secs(8);
const START_TIMEOUT: Duration = Duration::from_secs(10);
const FINISH_TIMEOUT: Duration = Duration::from_secs(12);

#[allow(dead_code)]
pub const MODEL_V4_STREAMING: &str = "qwen-audio-4-asr-streaming";
#[allow(dead_code)]
pub const MODEL_STREAMING: &str = "qwen-audio-3.1-asr-flash-streaming";
pub const MODEL_MESSAGE: &str = "qwen-audio-3.1-asr-flash-message";
const DEFAULT_MODEL: &str = MODEL_MESSAGE;

fn active_model(cfg: &QwenConfig) -> &str {
    let m = cfg.model.trim();
    if m.is_empty() {
        DEFAULT_MODEL
    } else {
        m
    }
}

pub async fn run_session(
    cfg: QwenConfig,
    hotwords: Vec<String>,
    proxy: String,
    mut audio_rx: UnboundedReceiver<Vec<i16>>,
    events: tokio::sync::mpsc::UnboundedSender<AsrEvent>,
) {
    if let Err(e) = session(cfg, hotwords, &proxy, &mut audio_rx, &events).await {
        crate::log::error(&format!("qwen asr failed: {e:#}"));
        let _ = events.send(AsrEvent::Error(friendly(&e)));
    }
}

fn friendly(e: &anyhow::Error) -> String {
    let s = format!("{e:#}");
    if s.contains("401") || s.contains("403") || s.contains("Unauthorized") {
        "千问鉴权失败：请检查 API Key 与工作区 ID".into()
    } else if s.contains("404") {
        "千问接口返回 404：请检查区域、模型名与（选填）工作区 ID 是否匹配".into()
    } else if s.contains("resolve") || s.contains("dns") || s.contains("connect") {
        format!("连不上千问服务，请检查网络（{s}）")
    } else {
        s
    }
}

fn endpoint(cfg: &QwenConfig) -> anyhow::Result<String> {
    let workspace = cfg.workspace.trim();
    let region = match cfg.region.trim() {
        "" => "cn-beijing",
        r => r,
    };
    if workspace.is_empty() {
        // Default to each region's public DashScope inference gateway so users only need an API Key.
        let host = match region {
            "cn-beijing" => "dashscope.aliyuncs.com",
            "ap-southeast-1" => "dashscope-intl.aliyuncs.com",
            "us-east-1" => "dashscope-us.aliyuncs.com",
            "eu-central-1" => "eu-central-1.dashscope.aliyuncs.com",
            "cn-hongkong" => "cn-hongkong.dashscope.aliyuncs.com",
            "ap-northeast-1" => "ap-northeast-1.dashscope.aliyuncs.com",
            _ => "dashscope-intl.aliyuncs.com",
        };
        return Ok(format!("wss://{host}/api-ws/v1/inference"));
    }
    Ok(format!(
        "wss://{workspace}.{region}.maas.aliyuncs.com/api-ws/v1/inference"
    ))
}

fn language_hints(language: &str) -> Vec<String> {
    language
        .split(|c: char| c == ',' || c == '，' || c.is_whitespace())
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .map(|s| s.to_string())
        .collect()
}

fn run_task(cfg: &QwenConfig, hotwords: &[String], task_id: &str) -> serde_json::Value {
    let model = active_model(cfg);
    let mut parameters = serde_json::Map::new();
    parameters.insert("format".into(), "pcm".into());
    parameters.insert("sample_rate".into(), 16000.into());
    let hints = language_hints(&cfg.language);
    if !hints.is_empty() {
        parameters.insert("language_hints".into(), hints.into());
    }
    if !cfg.vad_model.trim().is_empty() {
        parameters.insert("vad_model".into(), cfg.vad_model.trim().into());
    }
    if cfg.max_sentence_silence > 0 {
        parameters.insert(
            "max_sentence_silence".into(),
            cfg.max_sentence_silence.clamp(200, 6000).into(),
        );
    }
    if cfg.keep_dialect {
        parameters.insert("keep_dialect".into(), true.into());
    }
    if cfg.disfluency_removal {
        parameters.insert("disfluency_removal_enabled".into(), true.into());
    }
    if cfg.intermediate_result && model.to_ascii_lowercase().contains("message") {
        parameters.insert("intermediate_result_enabled".into(), true.into());
    }
    if !hotwords.is_empty() {
        let mut vocabulary = serde_json::Map::new();
        for word in hotwords {
            vocabulary.insert(word.clone(), 5.into());
        }
        parameters.insert("vocabulary".into(), serde_json::Value::Object(vocabulary));
    }

    serde_json::json!({
        "header": {
            "action": "run-task",
            "task_id": task_id,
            "streaming": "duplex",
        },
        "payload": {
            "task_group": "audio",
            "task": "asr",
            "function": "recognition",
            "model": model,
            "parameters": serde_json::Value::Object(parameters),
            "input": {},
        }
    })
}

fn finish_task(task_id: &str) -> serde_json::Value {
    serde_json::json!({
        "header": {
            "action": "finish-task",
            "task_id": task_id,
            "streaming": "duplex",
        },
        "payload": { "input": {} }
    })
}

/// Extracts `(text, sentence_end)` from a `result-generated` event; `None` for heartbeats.
fn sentence_of(value: &serde_json::Value) -> Option<(String, bool)> {
    let output = value.get("payload")?.get("output")?;
    let sentence = output.get("sentence").or_else(|| {
        output
            .get("output")
            .and_then(|inner| inner.get("sentence"))
    })?;
    let heartbeat = sentence
        .get("heartbeat")
        .and_then(|v| v.as_bool())
        .unwrap_or(false)
        || sentence
            .get("sentence_id")
            .and_then(|v| v.as_i64())
            .unwrap_or(1)
            == 0;
    if heartbeat {
        return None;
    }
    let text = sentence
        .get("text")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let ended = sentence
        .get("sentence_end")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    Some((text, ended))
}

fn failure(value: &serde_json::Value) -> anyhow::Error {
    let header = value.get("header");
    let message = header
        .and_then(|h| h.get("error_message"))
        .and_then(|v| v.as_str())
        .or_else(|| header.and_then(|h| h.get("error_code")).and_then(|v| v.as_str()))
        .or_else(|| {
            value
                .get("payload")
                .and_then(|p| p.get("message"))
                .and_then(|v| v.as_str())
        })
        .unwrap_or("千问任务失败");
    anyhow::anyhow!("{message}")
}

fn parse_message(msg: Message) -> Option<serde_json::Value> {
    let text = match msg {
        Message::Text(t) => t.to_string(),
        Message::Binary(b) => String::from_utf8_lossy(&b).to_string(),
        _ => return None,
    };
    serde_json::from_str(&text).ok()
}

fn event_of(value: &serde_json::Value) -> &str {
    value
        .get("header")
        .and_then(|h| h.get("event"))
        .and_then(|v| v.as_str())
        .unwrap_or("")
}

async fn sleep_until_opt(deadline: Option<tokio::time::Instant>) {
    match deadline {
        Some(d) => tokio::time::sleep_until(d).await,
        None => std::future::pending::<()>().await,
    }
}

async fn session(
    cfg: QwenConfig,
    hotwords: Vec<String>,
    proxy: &str,
    audio_rx: &mut UnboundedReceiver<Vec<i16>>,
    events: &tokio::sync::mpsc::UnboundedSender<AsrEvent>,
) -> anyhow::Result<()> {
    let url = endpoint(&cfg)?;
    let mut req = url.as_str().into_client_request()?;
    {
        let h = req.headers_mut();
        h.insert(
            "Authorization",
            format!("Bearer {}", cfg.api_key.trim()).parse()?,
        );
        if !cfg.workspace.trim().is_empty() {
            h.insert("X-DashScope-WorkSpace", cfg.workspace.trim().parse()?);
        }
    }
    let (ws, _) = crate::ws_proxy::connect_ws(req, proxy, OPEN_TIMEOUT).await?;
    let (mut sink, mut stream) = ws.split();

    let task_id = uuid::Uuid::new_v4().to_string();
    sink.send(Message::Text(
        run_task(&cfg, &hotwords, &task_id).to_string(),
    ))
    .await?;

    // Audio must not be sent before the server acknowledges the task.
    let start_deadline = tokio::time::Instant::now() + START_TIMEOUT;
    loop {
        tokio::select! {
            msg = stream.next() => {
                let Some(msg) = msg else { anyhow::bail!("千问连接在任务开始前就关闭了") };
                let value = match msg? {
                    Message::Close(_) => anyhow::bail!("千问在任务开始前关闭了连接"),
                    other => parse_message(other).unwrap_or(serde_json::Value::Null),
                };
                match event_of(&value) {
                    "task-started" => break,
                    "task-failed" => return Err(failure(&value)),
                    _ => {}
                }
            }
            _ = tokio::time::sleep_until(start_deadline) => {
                anyhow::bail!("等待千问任务启动超时");
            }
        }
    }

    let mut committed = String::new();
    let mut current = String::new();
    let mut sent_audio = false;
    let mut audio_done = false;
    let mut finish_sent = false;
    let mut deadline: Option<tokio::time::Instant> = None;

    loop {
        tokio::select! {
            // Audio from the microphone; the sender dropping means "released".
            chunk = audio_rx.recv(), if !audio_done => {
                match chunk {
                    Some(pcm) => {
                        let mut bytes = Vec::with_capacity(pcm.len() * 2);
                        for sample in pcm {
                            bytes.extend_from_slice(&sample.to_le_bytes());
                        }
                        if !bytes.is_empty() {
                            sent_audio = true;
                            sink.send(Message::Binary(bytes)).await?;
                        }
                    }
                    None => {
                        audio_done = true;
                        if !sent_audio {
                            break;
                        }
                        sink.send(Message::Text(finish_task(&task_id).to_string())).await?;
                        finish_sent = true;
                        deadline = Some(tokio::time::Instant::now() + FINISH_TIMEOUT);
                    }
                }
            }

            msg = stream.next() => {
                let Some(msg) = msg else { break };
                let value = match msg? {
                    Message::Close(_) => break,
                    other => parse_message(other).unwrap_or(serde_json::Value::Null),
                };
                match event_of(&value) {
                    "result-generated" => {
                        if let Some((text, ended)) = sentence_of(&value) {
                            if ended {
                                committed.push_str(&text);
                                current.clear();
                            } else {
                                current = text;
                            }
                            let _ = events.send(AsrEvent::Partial(format!("{committed}{current}")));
                        }
                    }
                    "task-finished" => break,
                    "task-failed" => return Err(failure(&value)),
                    _ => {}
                }
            }

            _ = sleep_until_opt(deadline), if finish_sent => break,
        }
    }

    let _ = sink.send(Message::Close(None)).await;
    let text = format!("{committed}{current}");
    let _ = events.send(AsrEvent::Final(text.trim().to_string()));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg() -> QwenConfig {
        QwenConfig {
            api_key: "k".into(),
            workspace: "ws".into(),
            region: "cn-beijing".into(),
            model: "qwen-audio-3.1-asr-flash-streaming".into(),
            language: "zh, en".into(),
            vad_model: "near_meeting_16k".into(),
            max_sentence_silence: 600,
            keep_dialect: true,
            disfluency_removal: false,
            intermediate_result: false,
        }
    }

    #[test]
    fn endpoint_uses_the_inference_path() {
        let url = endpoint(&cfg()).unwrap();
        assert_eq!(
            url,
            "wss://ws.cn-beijing.maas.aliyuncs.com/api-ws/v1/inference"
        );

        let mut no_ws = cfg();
        no_ws.workspace.clear();
        assert_eq!(
            endpoint(&no_ws).unwrap(),
            "wss://dashscope.aliyuncs.com/api-ws/v1/inference"
        );
        no_ws.region = "ap-southeast-1".into();
        assert_eq!(
            endpoint(&no_ws).unwrap(),
            "wss://dashscope-intl.aliyuncs.com/api-ws/v1/inference"
        );
        no_ws.region = "us-east-1".into();
        assert_eq!(
            endpoint(&no_ws).unwrap(),
            "wss://dashscope-us.aliyuncs.com/api-ws/v1/inference"
        );
        no_ws.region = "eu-central-1".into();
        assert_eq!(
            endpoint(&no_ws).unwrap(),
            "wss://eu-central-1.dashscope.aliyuncs.com/api-ws/v1/inference"
        );
        no_ws.region = "cn-hongkong".into();
        assert_eq!(
            endpoint(&no_ws).unwrap(),
            "wss://cn-hongkong.dashscope.aliyuncs.com/api-ws/v1/inference"
        );
        no_ws.region = "ap-northeast-1".into();
        assert_eq!(
            endpoint(&no_ws).unwrap(),
            "wss://ap-northeast-1.dashscope.aliyuncs.com/api-ws/v1/inference"
        );
    }

    #[test]
    fn run_task_carries_model_and_parameters() {
        let task = run_task(&cfg(), &["豆包".into()], "tid");
        assert_eq!(task["header"]["action"], "run-task");
        assert_eq!(task["header"]["streaming"], "duplex");
        assert_eq!(task["payload"]["task_group"], "audio");
        assert_eq!(task["payload"]["task"], "asr");
        assert_eq!(task["payload"]["function"], "recognition");
        assert_eq!(
            task["payload"]["model"],
            "qwen-audio-3.1-asr-flash-streaming"
        );
        let p = &task["payload"]["parameters"];
        assert_eq!(p["format"], "pcm");
        assert_eq!(p["sample_rate"], 16000);
        assert_eq!(p["language_hints"], serde_json::json!(["zh", "en"]));
        assert_eq!(p["vad_model"], "near_meeting_16k");
        assert_eq!(p["max_sentence_silence"], 600);
        assert_eq!(p["keep_dialect"], true);
        assert_eq!(p["vocabulary"]["豆包"], 5);
    }

    #[test]
    fn parses_sentences_and_skips_heartbeats() {
        let partial = serde_json::json!({
            "header": {"event": "result-generated"},
            "payload": {"output": {"sentence": {
                "sentence_id": 1, "text": "情感", "sentence_end": false
            }}}
        });
        assert_eq!(sentence_of(&partial), Some(("情感".into(), false)));

        let heartbeat = serde_json::json!({
            "header": {"event": "result-generated"},
            "payload": {"output": {"sentence": {
                "sentence_id": 0, "text": "", "sentence_end": false, "heartbeat": true
            }}}
        });
        assert_eq!(sentence_of(&heartbeat), None);

        let ended = serde_json::json!({
            "header": {"event": "result-generated"},
            "payload": {"output": {"sentence": {
                "sentence_id": 1, "text": "你好。", "sentence_end": true
            }}}
        });
        assert_eq!(sentence_of(&ended), Some(("你好。".into(), true)));
    }

    #[test]
    fn message_mode_sends_vad_and_silence() {
        let mut c = cfg();
        c.model = MODEL_MESSAGE.into();
        c.disfluency_removal = true;
        c.intermediate_result = true;
        let task = run_task(&c, &[], "tid");
        assert_eq!(task["payload"]["model"], "qwen-audio-3.1-asr-flash-message");
        let p = &task["payload"]["parameters"];
        assert_eq!(p["vad_model"], "near_meeting_16k");
        assert_eq!(p["max_sentence_silence"], 600);
        assert_eq!(p["format"], "pcm");
        assert_eq!(p["keep_dialect"], true);
        assert_eq!(p["disfluency_removal_enabled"], true);
        assert_eq!(p["intermediate_result_enabled"], true);
    }

    #[test]
    fn v4_streaming_keeps_vad_and_model_id() {
        let mut c = cfg();
        c.model = MODEL_V4_STREAMING.into();
        let task = run_task(&c, &[], "tid");
        assert_eq!(task["payload"]["model"], "qwen-audio-4-asr-streaming");
        let p = &task["payload"]["parameters"];
        assert_eq!(p["vad_model"], "near_meeting_16k");
        assert_eq!(p["max_sentence_silence"], 600);
    }
}
