//! The dictation state machine.
//!
//! Owns at most one session at a time: hotkey (or phone) → capture → streaming ASR →
//! post-processing → simulated keystrokes. Everything interesting happens on this single
//! task, so there is exactly one place where "who is recording right now" can change.

use std::collections::VecDeque;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::{Duration, Instant};

use tauri::Emitter;
use tokio::sync::mpsc::{unbounded_channel, UnboundedReceiver, UnboundedSender};
use tokio::sync::oneshot;

use crate::asr::{self, AsrEvent};
use crate::audio::{self, AudioMsg, Capture};
use crate::config::Config;
use crate::history::{self, HistoryItem};
use crate::hotkey;
use crate::log;
use crate::overlay;
use crate::state::Shared;
use crate::typer;

/// Longest single dictation; guards against a stuck button or a lost phone connection.
const MAX_SESSION: Duration = Duration::from_secs(180);
/// How long to wait for the recogniser to deliver its final result after we stop the audio.
const FINAL_TIMEOUT: Duration = Duration::from_secs(8);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HotkeyEvent {
    Down,
    Up,
    Escape,
    /// A key pressed while the settings window was rebinding the shortcut (0 = cancelled).
    Captured(u32),
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Owner {
    Pc,
    Phone,
}

impl Owner {
    fn as_str(self) -> &'static str {
        match self {
            Owner::Pc => "pc",
            Owner::Phone => "phone",
        }
    }
}

pub enum RemoteMsg {
    Start { reply: oneshot::Sender<bool> },
    Pcm(Vec<i16>),
    Stop,
    Cancel,
    /// Pre-composed text sent directly from the phone's own keyboard/IME (no cloud ASR).
    Text(String),
}

pub enum Msg {
    Hotkey(HotkeyEvent),
    Remote(RemoteMsg),
    AudioError(u64, String),
    Asr(u64, AsrEvent),
    AsrTimeout(u64),
    MaxDuration(u64),
    Typed(u64),
    HideOverlay(u64),
}

struct Recording {
    sid: u64,
    owner: Owner,
    /// True once a tap has switched this session into "click again to stop" mode.
    locked: bool,
    started: Instant,
    down_at: Option<Instant>,
    asr_tx: UnboundedSender<Vec<i16>>,
    capture: Option<Capture>,
    text: String,
}

struct Finishing {
    sid: u64,
    text: String,
    recorded_ms: u64,
    owner: Owner,
}

enum Phase {
    Idle,
    Recording(Recording),
    Finishing(Finishing),
}

pub struct Engine {
    shared: Arc<Shared>,
    phase: Phase,
    session_seq: u64,
    /// Invalidates late overlay timers from a previous session.
    epoch: u64,
}

pub fn start(shared: Arc<Shared>, rx: UnboundedReceiver<Msg>) {
    tauri::async_runtime::spawn(async move {
        let mut engine = Engine {
            shared,
            phase: Phase::Idle,
            session_seq: 0,
            epoch: 0,
        };
        engine.run(rx).await;
    });
}

impl Engine {
    async fn run(&mut self, mut rx: UnboundedReceiver<Msg>) {
        while let Some(msg) = rx.recv().await {
            self.handle(msg);
        }
        log::warn("engine channel closed");
    }

    fn handle(&mut self, msg: Msg) {
        match msg {
            Msg::Hotkey(HotkeyEvent::Down) => self.on_down(),
            Msg::Hotkey(HotkeyEvent::Up) => self.on_up(),
            Msg::Hotkey(HotkeyEvent::Escape) => {
                if matches!(self.phase, Phase::Recording(_)) {
                    self.cancel();
                }
            }
            Msg::Hotkey(HotkeyEvent::Captured(vk)) => self.on_captured(vk),
            Msg::Remote(RemoteMsg::Start { reply }) => {
                let ok = matches!(self.phase, Phase::Idle);
                if !ok {
                    self.hint_busy();
                }
                let _ = reply.send(ok);
                if ok {
                    self.begin(Owner::Phone);
                }
            }
            Msg::Remote(RemoteMsg::Pcm(chunk)) => {
                if let Phase::Recording(rec) = &mut self.phase {
                    if rec.owner == Owner::Phone {
                        let _ = rec.asr_tx.send(chunk);
                    }
                }
            }
            Msg::Remote(RemoteMsg::Stop) => {
                if matches!(&self.phase, Phase::Recording(rec) if rec.owner == Owner::Phone) {
                    self.stop();
                }
            }
            Msg::Remote(RemoteMsg::Cancel) => {
                if matches!(&self.phase, Phase::Recording(rec) if rec.owner == Owner::Phone) {
                    self.cancel();
                }
            }
            Msg::Remote(RemoteMsg::Text(text)) => self.type_direct_phone_text(text),
            Msg::AudioError(sid, err) => self.on_audio_error(sid, err),
            Msg::Asr(sid, event) => self.on_asr(sid, event),
            Msg::AsrTimeout(sid) => self.on_asr_timeout(sid),
            Msg::MaxDuration(sid) => {
                if matches!(&self.phase, Phase::Recording(rec) if rec.sid == sid) {
                    log::warn("session hit the duration cap, stopping");
                    self.stop();
                }
            }
            Msg::Typed(epoch) => {
                if epoch == self.epoch {
                    overlay::emit_state(&self.shared.app, "done", "", "已上屏");
                    self.schedule_hide(700);
                }
            }
            Msg::HideOverlay(epoch) => {
                if epoch == self.epoch {
                    overlay::hide(&self.shared.app);
                }
            }
        }
    }

    // ---------------------------------------------------------------- trigger

    fn on_down(&mut self) {
        log::info(&format!(
            "trigger down (foreground: {})",
            crate::winx::foreground_exe_name()
        ));
        match &self.phase {
            Phase::Idle => self.begin(Owner::Pc),
            Phase::Recording(rec) if rec.owner == Owner::Pc && rec.locked => self.stop(),
            _ => self.hint_busy(),
        }
    }

    fn on_up(&mut self) {
        let threshold = self.config().tap_threshold_ms;
        let mut should_stop = false;
        if let Phase::Recording(rec) = &mut self.phase {
            if rec.owner == Owner::Pc && !rec.locked {
                let held = rec.down_at.map(|t| t.elapsed()).unwrap_or_default();
                if held.as_millis() as u64 >= threshold {
                    should_stop = true;
                } else {
                    // A quick tap latches the recorder: keep going until the next press.
                    rec.locked = true;
                    rec.down_at = None;
                    let text = rec.text.clone();
                    overlay::emit_state(
                        &self.shared.app,
                        "listening",
                        &text,
                        "已锁定，再按一次结束",
                    );
                }
            }
        }
        if should_stop {
            self.stop();
        }
    }

    fn on_captured(&mut self, vk: u32) {
        if vk == 0 {
            log::info("hotkey capture cancelled");
            return;
        }
        {
            let mut cfg = self.shared.cfg.lock().unwrap();
            cfg.hotkey_vk = vk;
            if let Err(e) = cfg.save() {
                log::error(&format!("saving hotkey failed: {e:#}"));
            }
        }
        hotkey::set_hotkey(vk);
        log::info(&format!("hotkey changed to vk={vk:#x}"));
        let _ = self.shared.app.emit_to(
            "settings",
            "tapsay://hotkey",
            serde_json::json!({ "vk": vk, "name": hotkey::key_name(vk) }),
        );
    }

    // ---------------------------------------------------------------- session

    fn begin(&mut self, owner: Owner) {
        if !matches!(self.phase, Phase::Idle) {
            self.hint_busy();
            return;
        }
        let cfg = self.config();
        if !cfg.asr.is_configured() {
            self.flash("error", "", "还没有配置识别服务，已打开设置");
            self.open_settings();
            return;
        }

        self.session_seq += 1;
        let sid = self.session_seq;
        self.epoch += 1;

        let (asr_tx, asr_rx) = unbounded_channel::<Vec<i16>>();
        let (event_tx, mut event_rx) = unbounded_channel::<AsrEvent>();
        let msg_tx = self.shared.engine_tx.clone();

        let asr_cfg = cfg.asr.clone();
        let hotwords = cfg.clean_hotwords();
        tauri::async_runtime::spawn(async move {
            match asr_cfg.provider() {
                "qwen" => {
                    crate::asr_qwen::run_session(
                        asr_cfg.qwen.clone(),
                        hotwords,
                        asr_rx,
                        event_tx,
                    )
                    .await
                }
                "openai" => {
                    crate::asr_openai::run_session(asr_cfg.openai.clone(), asr_rx, event_tx).await
                }
                _ => asr::run_session(asr_cfg.doubao.clone(), hotwords, asr_rx, event_tx).await,
            }
        });
        tauri::async_runtime::spawn(async move {
            while let Some(event) = event_rx.recv().await {
                if msg_tx.send(Msg::Asr(sid, event)).is_err() {
                    break;
                }
            }
        });

        let mut capture = None;
        if owner == Owner::Pc {
            let (cap_tx, mut cap_rx) = unbounded_channel::<AudioMsg>();
            match audio::start(&cfg.mic_device, cap_tx) {
                Ok(handle) => {
                    capture = Some(handle);
                    let pump_asr = asr_tx.clone();
                    let pump_app = self.shared.app.clone();
                    let pump_engine = self.shared.engine_tx.clone();
                    tauri::async_runtime::spawn(async move {
                        let mut last: Option<Instant> = None;
                        let mut gate = SilenceGate::new();
                        while let Some(msg) = cap_rx.recv().await {
                            match msg {
                                AudioMsg::Pcm(pcm) => {
                                    if let Some(chunk) = gate.push(pcm) {
                                        if pump_asr.send(chunk).is_err() {
                                            break;
                                        }
                                    }
                                }
                                AudioMsg::Level(level) => {
                                    let now = Instant::now();
                                    let due = last
                                        .map(|t| now.duration_since(t) >= Duration::from_millis(45))
                                        .unwrap_or(true);
                                    if due {
                                        last = Some(now);
                                        overlay::emit_level(&pump_app, level);
                                    }
                                }
                                AudioMsg::Error(err) => {
                                    let _ = pump_engine.send(Msg::AudioError(sid, err));
                                    break;
                                }
                            }
                        }
                        if let Some(rest) = gate.finish() {
                            let _ = pump_asr.send(rest);
                        }
                    });
                }
                Err(e) => {
                    log::error(&format!("microphone start failed: {e:#}"));
                    self.flash("error", "", &format!("麦克风打不开：{e}"));
                    return;
                }
            }
        }

        log::info(&format!("session {sid} started by {}", owner.as_str()));
        self.phase = Phase::Recording(Recording {
            sid,
            owner,
            locked: false,
            started: Instant::now(),
            down_at: Some(Instant::now()),
            asr_tx,
            capture,
            text: String::new(),
        });
        hotkey::CAPTURE_ESC.store(true, Ordering::SeqCst);
        overlay::emit_state(
            &self.shared.app,
            "listening",
            "",
            match owner {
                Owner::Pc => "松开结束，轻点锁定",
                Owner::Phone => "手机录音中…",
            },
        );
        overlay::show(&self.shared.app);

        let tx = self.shared.engine_tx.clone();
        tauri::async_runtime::spawn(async move {
            tokio::time::sleep(MAX_SESSION).await;
            let _ = tx.send(Msg::MaxDuration(sid));
        });
    }

    fn stop(&mut self) {
        let rec = match std::mem::replace(&mut self.phase, Phase::Idle) {
            Phase::Recording(rec) => rec,
            other => {
                self.phase = other;
                return;
            }
        };
        hotkey::CAPTURE_ESC.store(false, Ordering::SeqCst);
        if let Some(capture) = rec.capture {
            // Tearing the capture down joins the audio thread, so keep it off the executor.
            tauri::async_runtime::spawn_blocking(move || drop(capture));
        }
        // The pump task holds the other sender; the stream closes once capture is gone.
        drop(rec.asr_tx);

        let recorded_ms = rec.started.elapsed().as_millis() as u64;
        log::info(&format!(
            "session {} stopped after {} ms",
            rec.sid, recorded_ms
        ));
        let text = rec.text.clone();
        self.phase = Phase::Finishing(Finishing {
            sid: rec.sid,
            text: text.clone(),
            recorded_ms,
            owner: rec.owner,
        });
        overlay::emit_state(&self.shared.app, "thinking", &text, "识别中…");

        let tx = self.shared.engine_tx.clone();
        let sid = rec.sid;
        tauri::async_runtime::spawn(async move {
            tokio::time::sleep(FINAL_TIMEOUT).await;
            let _ = tx.send(Msg::AsrTimeout(sid));
        });
    }

    fn cancel(&mut self) {
        let rec = match std::mem::replace(&mut self.phase, Phase::Idle) {
            Phase::Recording(rec) => rec,
            other => {
                self.phase = other;
                return;
            }
        };
        hotkey::CAPTURE_ESC.store(false, Ordering::SeqCst);
        if let Some(capture) = rec.capture {
            tauri::async_runtime::spawn_blocking(move || drop(capture));
        }
        drop(rec.asr_tx);
        log::info(&format!("session {} cancelled", rec.sid));
        self.flash("idle", "", "已取消");
    }

    fn on_audio_error(&mut self, sid: u64, err: String) {
        let matches_rec = matches!(&self.phase, Phase::Recording(rec) if rec.sid == sid);
        if !matches_rec {
            return;
        }
        if let Phase::Recording(rec) = std::mem::replace(&mut self.phase, Phase::Idle) {
            hotkey::CAPTURE_ESC.store(false, Ordering::SeqCst);
            if let Some(capture) = rec.capture {
                tauri::async_runtime::spawn_blocking(move || drop(capture));
            }
            drop(rec.asr_tx);
        }
        log::error(&format!("microphone start failed: {err}"));
        self.flash("error", "", &format!("麦克风打不开：{err}"));
    }

    fn on_asr(&mut self, sid: u64, event: AsrEvent) {
        match event {
            AsrEvent::Partial(text) => {
                if let Phase::Recording(rec) = &mut self.phase {
                    if rec.sid == sid {
                        rec.text = text.clone();
                        let hint = if rec.locked {
                            "已锁定，再按一次结束"
                        } else if rec.owner == Owner::Phone {
                            "手机录音中…"
                        } else {
                            "松开结束，轻点锁定"
                        };
                        overlay::emit_state(&self.shared.app, "listening", &text, hint);
                    }
                }
            }
            AsrEvent::Final(text) => self.finish(sid, Some(text)),
            AsrEvent::Error(err) => {
                log::error(&format!("asr error: {err}"));
                if matches!(&self.phase, Phase::Finishing(fin) if fin.sid == sid) {
                    // Keep whatever was already recognised rather than losing the sentence.
                    self.finish(sid, None);
                } else {
                    self.phase = Phase::Idle;
                    hotkey::CAPTURE_ESC.store(false, Ordering::SeqCst);
                    self.flash("error", "", &err);
                }
            }
        }
    }

    fn on_asr_timeout(&mut self, sid: u64) {
        if matches!(&self.phase, Phase::Finishing(fin) if fin.sid == sid) {
            log::warn(&format!("session {sid} timed out waiting for the final result"));
            self.finish(sid, None);
        }
    }

    fn finish(&mut self, sid: u64, result: Option<String>) {
        let fin = match std::mem::replace(&mut self.phase, Phase::Idle) {
            Phase::Finishing(fin) if fin.sid == sid => fin,
            other => {
                self.phase = other;
                return;
            }
        };
        let cfg = self.config();
        let raw = result.unwrap_or(fin.text);
        let text = postprocess(&raw, TextRules::from(&cfg));
        if text.is_empty() {
            log::info(&format!("session {sid} produced no text"));
            self.flash("error", "", "没听清，请再说一次");
            return;
        }

        {
            let mut items = self.shared.history.lock().unwrap();
            history::push(
                &mut items,
                HistoryItem {
                    text: text.clone(),
                    at: chrono::Local::now().format("%Y-%m-%d %H:%M:%S").to_string(),
                    source: fin.owner.as_str().to_string(),
                    ms: fin.recorded_ms,
                },
                cfg.history_limit,
                cfg.history_retention_days,
            );
        }

        self.epoch += 1;
        let epoch = self.epoch;
        overlay::emit_state(&self.shared.app, "typing", &text, "上屏中…");

        let app = self.shared.app.clone();
        let tx = self.shared.engine_tx.clone();
        let payload = text;
        let richedit_direct = cfg.richedit_direct_insert;
        let use_clipboard = cfg.is_clipboard_mode();
        let restore_delay_ms = cfg.clipboard_restore_delay_ms;
        tauri::async_runtime::spawn_blocking(move || {
            let units = payload.encode_utf16().count();
            let sent = typer::type_text(
                &payload,
                richedit_direct,
                use_clipboard,
                restore_delay_ms,
            );
            log::info(&format!(
                "typed {sent}/{units} utf-16 units (mode={})",
                if use_clipboard { "clipboard" } else { "sendinput" }
            ));
            if sent == 0 {
                overlay::emit_state(&app, "error", "", "上屏失败：目标窗口可能以更高权限运行");
                return;
            }
            if sent < units {
                overlay::emit_state(&app, "error", "", "部分文字被目标窗口拒收");
                return;
            }
            let _ = tx.send(Msg::Typed(epoch));
        });
    }

    /// Types text composed directly on the phone (using the phone's own IME/voice input)
    /// verbatim without post-processing, records it in history, and flashes the overlay.
    fn type_direct_phone_text(&mut self, text: String) {
        if text.is_empty() {
            return;
        }
        let cfg = self.config();
        {
            let mut items = self.shared.history.lock().unwrap();
            history::push(
                &mut items,
                HistoryItem {
                    text: text.clone(),
                    at: chrono::Local::now().format("%Y-%m-%d %H:%M:%S").to_string(),
                    source: Owner::Phone.as_str().to_string(),
                    ms: 0,
                },
                cfg.history_limit,
                cfg.history_retention_days,
            );
        }

        self.epoch += 1;
        let epoch = self.epoch;
        overlay::emit_state(&self.shared.app, "typing", &text, "手机文字上屏中…");
        overlay::show(&self.shared.app);

        let app = self.shared.app.clone();
        let tx = self.shared.engine_tx.clone();
        let richedit_direct = cfg.richedit_direct_insert;
        let use_clipboard = cfg.is_clipboard_mode();
        let restore_delay_ms = cfg.clipboard_restore_delay_ms;
        tauri::async_runtime::spawn_blocking(move || {
            let units = text.encode_utf16().count();
            let sent = typer::type_text(
                &text,
                richedit_direct,
                use_clipboard,
                restore_delay_ms,
            );
            log::info(&format!(
                "direct phone text typed {sent}/{units} utf-16 units (mode={})",
                if use_clipboard { "clipboard" } else { "sendinput" }
            ));
            if sent == 0 {
                overlay::emit_state(&app, "error", "", "上屏失败：目标窗口可能以更高权限运行");
                return;
            }
            if sent < units {
                overlay::emit_state(&app, "error", "", "部分文字被目标窗口拒收");
                return;
            }
            let _ = tx.send(Msg::Typed(epoch));
        });
    }

    // ---------------------------------------------------------------- helpers

    fn config(&self) -> Config {
        self.shared.cfg.lock().unwrap().clone()
    }

    fn hint_busy(&mut self) {
        let who = match &self.phase {
            Phase::Recording(rec) => match rec.owner {
                Owner::Pc => "电脑正在录音",
                Owner::Phone => "手机正在录音",
            },
            Phase::Finishing(_) => "上一段还在上屏",
            Phase::Idle => return,
        };
        log::info(&format!("trigger ignored: {who}"));
        self.flash("busy", "", who);
    }

    /// Shows a short-lived message and hides the overlay again.
    fn flash(&mut self, phase: &str, text: &str, hint: &str) {
        self.epoch += 1;
        overlay::emit_state(&self.shared.app, phase, text, hint);
        overlay::show(&self.shared.app);
        self.schedule_hide(1400);
    }

    fn schedule_hide(&mut self, delay_ms: u64) {
        let epoch = self.epoch;
        let tx = self.shared.engine_tx.clone();
        tauri::async_runtime::spawn(async move {
            tokio::time::sleep(Duration::from_millis(delay_ms)).await;
            let _ = tx.send(Msg::HideOverlay(epoch));
        });
    }

    fn open_settings(&self) {
        crate::settings_window::open(&self.shared.app);
    }
}

/// Sentence punctuation that gets replaced by a space when the option is on.
///
/// Structural symbols (brackets, quotes, `/`, `-`, `_`, `@`, ...) are deliberately not in
/// this list: replacing them would mangle paths, versions and email addresses.
const PUNCTUATION: &[char] = &[
    '，', '。', '、', '；', '：', '！', '？', '…', '～', '·', ',', '.', ';', ':', '!', '?',
];

/// Just the options that shape the text, so the same rules can serve the settings preview
/// without a full config.
#[derive(Debug, Clone, Copy)]
pub struct TextRules {
    pub punctuation_to_space: bool,
    pub remove_trailing_period: bool,
}

impl From<&Config> for TextRules {
    fn from(cfg: &Config) -> Self {
        Self {
            punctuation_to_space: cfg.punctuation_to_space,
            remove_trailing_period: cfg.remove_trailing_period,
        }
    }
}

/// Newlines are dropped (in chat apps Enter sends the message), punctuation can be turned
/// into spaces, and optional trailing sentence-final punctuation is removed.
pub fn postprocess(raw: &str, rules: TextRules) -> String {
    let text = raw.replace(['\r', '\n', '\u{2028}', '\u{2029}'], " ");
    let mut text = if rules.punctuation_to_space {
        replace_punctuation(&text)
    } else {
        text
    };
    while text.contains("  ") {
        text = text.replace("  ", " ");
    }
    let mut text = text.trim().to_string();
    // With punctuation already turned into spaces, a trailing full stop has become a space
    // that `trim` removed, so the older switch has nothing left to do.
    if rules.remove_trailing_period && !rules.punctuation_to_space {
        loop {
            let trimmed = text
                .trim_end_matches(['。', '.', '．', '｡'])
                .trim_end()
                .to_string();
            if trimmed == text {
                break;
            }
            text = trimmed;
        }
    }
    text
}

fn replace_punctuation(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    for (index, &ch) in chars.iter().enumerate() {
        if PUNCTUATION.contains(&ch) {
            // Keep "3.14" and "10:30" intact.
            if matches!(ch, '.' | ':') {
                let previous = index.checked_sub(1).and_then(|i| chars.get(i)).copied();
                let next = chars.get(index + 1).copied();
                let is_digit = |c: Option<char>| matches!(c, Some(d) if d.is_ascii_digit());
                if is_digit(previous) && is_digit(next) {
                    out.push(ch);
                    continue;
                }
            }
            out.push(' ');
        } else {
            out.push(ch);
        }
    }
    out
}

/// Lightweight client-side silence gate to avoid streaming dead silence to cloud ASR.
///
/// Keeps a 300 ms pre-roll ring buffer so word onsets are never clipped, preserves
/// natural mid-utterance pauses (1500 ms hangover), and flushes buffered audio on close
/// if the whole recording stayed below threshold (quiet speech or silent smoke tests).
struct SilenceGate {
    threshold: f32,
    preroll_samples: usize,
    hangover_samples: usize,
    active: bool,
    forwarded_any: bool,
    silent_samples: usize,
    preroll: VecDeque<i16>,
}

impl SilenceGate {
    fn new() -> Self {
        let preroll_samples = (audio::TARGET_RATE as usize * 300) / 1000;
        let hangover_samples = (audio::TARGET_RATE as usize * 1500) / 1000;
        Self {
            threshold: 0.005, // ~ -46 dBFS
            preroll_samples,
            hangover_samples,
            active: false,
            forwarded_any: false,
            silent_samples: 0,
            preroll: VecDeque::with_capacity(preroll_samples),
        }
    }

    fn push_preroll(&mut self, pcm: &[i16]) {
        for &s in pcm {
            if self.preroll.len() >= self.preroll_samples {
                self.preroll.pop_front();
            }
            self.preroll.push_back(s);
        }
    }

    fn push(&mut self, pcm: Vec<i16>) -> Option<Vec<i16>> {
        if pcm.is_empty() {
            return None;
        }
        let rms = (pcm
            .iter()
            .map(|&s| {
                let f = s as f32 / 32768.0;
                f * f
            })
            .sum::<f32>()
            / pcm.len() as f32)
            .sqrt();

        if rms >= self.threshold {
            self.silent_samples = 0;
            self.forwarded_any = true;
            if !self.active {
                self.active = true;
                if self.preroll.is_empty() {
                    return Some(pcm);
                }
                let mut out = Vec::with_capacity(self.preroll.len() + pcm.len());
                out.extend(self.preroll.drain(..));
                out.extend_from_slice(&pcm);
                return Some(out);
            }
            return Some(pcm);
        }

        if self.active {
            self.silent_samples += pcm.len();
            if self.silent_samples <= self.hangover_samples {
                return Some(pcm);
            }
            self.active = false;
        }
        self.push_preroll(&pcm);
        None
    }

    fn finish(&mut self) -> Option<Vec<i16>> {
        if !self.forwarded_any && !self.preroll.is_empty() {
            return Some(self.preroll.drain(..).collect());
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rules(punctuation_to_space: bool, remove_trailing_period: bool) -> TextRules {
        TextRules {
            punctuation_to_space,
            remove_trailing_period,
        }
    }

    #[test]
    fn punctuation_becomes_a_single_space() {
        let c = rules(true, false);
        assert_eq!(postprocess("你好，世界。", c), "你好 世界");
        assert_eq!(postprocess("你好，，世界", c), "你好 世界");
        assert_eq!(postprocess("第一行\n第二行", c), "第一行 第二行");
    }

    #[test]
    fn numbers_keep_their_dots_and_colons() {
        let c = rules(true, false);
        assert_eq!(postprocess("版本3.14在10:30发布。", c), "版本3.14在10:30发布");
        assert_eq!(postprocess("3.14", c), "3.14");
        assert_eq!(postprocess("10:30", c), "10:30");
    }

    #[test]
    fn structural_symbols_are_left_alone() {
        let c = rules(true, false);
        // Slash, backslash, hyphen, underscore and @ are not sentence punctuation.
        assert_eq!(postprocess("/usr/local/a-b_c@d", c), "/usr/local/a-b_c@d");
        // A colon is punctuation, so a Windows drive letter loses it.
        assert_eq!(postprocess("C:\\temp", c), "C \\temp");
        // A dot between letters is a full stop, not a decimal point, so it becomes a space.
        // Protecting domains would mean extending the digit rule to letters.
        assert_eq!(postprocess("visit a.com", c), "visit a com");
    }

    #[test]
    fn only_punctuation_leaves_nothing_behind() {
        let c = rules(true, false);
        assert_eq!(postprocess("。。！？", c), "");
    }

    #[test]
    fn disabled_keeps_punctuation() {
        let c = rules(false, false);
        assert_eq!(postprocess("你好，世界。", c), "你好，世界。");
    }

    #[test]
    fn trailing_period_switch_still_works_when_replacement_is_off() {
        let c = rules(false, true);
        assert_eq!(postprocess("你好，世界。", c), "你好，世界");
    }

    #[test]
    fn trailing_period_switch_is_redundant_when_replacement_is_on() {
        let c = rules(true, true);
        assert_eq!(postprocess("你好，世界。", c), "你好 世界");
    }

    #[test]
    fn silence_gate_trims_leading_silence_and_keeps_preroll() {
        let mut gate = SilenceGate::new();
        // 1 second of leading silence (10 chunks of 1600 samples = 100 ms each).
        for _ in 0..10 {
            assert!(gate.push(vec![0i16; 1600]).is_none());
        }
        // Speech chunk arrives: should emit 300 ms pre-roll (4800) + 1600 speech samples.
        let speech = vec![4000i16; 1600];
        let out = gate.push(speech).expect("speech should open gate");
        assert_eq!(out.len(), 4800 + 1600);
        // After speech has been forwarded, finish() does not emit extra tail.
        assert!(gate.finish().is_none());
    }

    #[test]
    fn silence_gate_mutes_extended_mid_utterance_silence() {
        let mut gate = SilenceGate::new();
        assert!(gate.push(vec![4000i16; 1600]).is_some());
        // First 1500 ms of silence passes through (hangover).
        for _ in 0..15 {
            assert!(gate.push(vec![0i16; 1600]).is_some());
        }
        // Further silence is gated.
        assert!(gate.push(vec![0i16; 1600]).is_none());
    }

    #[test]
    fn silence_gate_flushes_preroll_if_entire_session_was_quiet() {
        let mut gate = SilenceGate::new();
        assert!(gate.push(vec![10i16; 1600]).is_none());
        let tail = gate.finish().expect("quiet session should flush pre-roll");
        assert_eq!(tail.len(), 1600);
    }
}
