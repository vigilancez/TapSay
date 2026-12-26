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
    AiDown,
    AiUp,
    Escape,
    /// A key pressed while the settings window was rebinding the primary shortcut (0 = cancelled).
    Captured(u32),
    /// A key pressed while the settings window was rebinding the AI polish shortcut (0 = cancelled).
    CapturedAi(u32),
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
    Start {
        ai_polish: bool,
        reply: oneshot::Sender<bool>,
    },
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
    ai_polish: bool,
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
    ai_polish: bool,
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
            Msg::Hotkey(HotkeyEvent::Down) => self.on_down(false),
            Msg::Hotkey(HotkeyEvent::Up) => self.on_up(false),
            Msg::Hotkey(HotkeyEvent::AiDown) => self.on_down(true),
            Msg::Hotkey(HotkeyEvent::AiUp) => self.on_up(true),
            Msg::Hotkey(HotkeyEvent::Escape) => {
                if matches!(self.phase, Phase::Recording(_)) {
                    self.cancel();
                }
            }
            Msg::Hotkey(HotkeyEvent::Captured(vk)) => self.on_captured(vk),
            Msg::Hotkey(HotkeyEvent::CapturedAi(vk)) => self.on_captured_ai(vk),
            Msg::Remote(RemoteMsg::Start { ai_polish, reply }) => {
                let ok = matches!(self.phase, Phase::Idle);
                if !ok {
                    self.hint_busy();
                }
                let _ = reply.send(ok);
                if ok {
                    self.begin(Owner::Phone, ai_polish);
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
                    let msg = if self.is_en() { "Inserted" } else { "已上屏" };
                    overlay::emit_state(&self.shared.app, "done", "", msg);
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

    fn on_down(&mut self, ai_polish: bool) {
        log::info(&format!(
            "trigger down (ai={ai_polish}, foreground: {})",
            crate::winx::foreground_exe_name()
        ));
        match &self.phase {
            Phase::Idle => {
                if ai_polish {
                    let cfg = self.config();
                    if !cfg.ai.enabled || !cfg.ai.is_configured() {
                        let msg = if cfg.is_english() {
                            "Configure AI Polish in Settings first"
                        } else {
                            "请先在设置中配置 AI 整理服务"
                        };
                        self.flash("error", "", msg);
                        self.open_settings();
                        return;
                    }
                }
                self.begin(Owner::Pc, ai_polish);
            }
            Phase::Recording(rec)
                if rec.owner == Owner::Pc && rec.locked && rec.ai_polish == ai_polish =>
            {
                self.stop()
            }
            _ => self.hint_busy(),
        }
    }

    fn on_up(&mut self, ai_polish: bool) {
        let threshold = self.config().tap_threshold_ms;
        let mut should_stop = false;
        if let Phase::Recording(rec) = &mut self.phase {
            if rec.owner == Owner::Pc && !rec.locked && rec.ai_polish == ai_polish {
                let held = rec.down_at.map(|t| t.elapsed()).unwrap_or_default();
                if held.as_millis() as u64 >= threshold {
                    should_stop = true;
                } else {
                    // A quick tap latches the recorder: keep going until the next press.
                    rec.locked = true;
                    rec.down_at = None;
                    let text = rec.text.clone();
                    let en = self.shared.cfg.lock().unwrap().is_english();
                    let hint = match (en, rec.ai_polish) {
                        (true, true) => "AI Polish · Locked, press again to stop",
                        (true, false) => "Locked, press again to stop",
                        (false, true) => "AI 整理 · 已锁定，再按一次结束",
                        (false, false) => "已锁定，再按一次结束",
                    };
                    overlay::emit_state(&self.shared.app, "listening", &text, hint);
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
            let _ = self.shared.app.emit(
                "tapsay://hotkey",
                serde_json::json!({ "vk": 0, "cancelled": true }),
            );
            return;
        }
        let ai_active = {
            let mut cfg = self.shared.cfg.lock().unwrap();
            cfg.hotkey_vk = vk;
            if let Err(e) = cfg.save() {
                log::error(&format!("saving hotkey failed: {e:#}"));
            }
            cfg.ai.active_hotkey_vk(vk)
        };
        hotkey::set_hotkey(vk);
        hotkey::set_ai_hotkey(ai_active);
        log::info(&format!("hotkey changed to vk={vk:#x}"));
        let _ = self.shared.app.emit(
            "tapsay://hotkey",
            serde_json::json!({ "vk": vk, "name": hotkey::key_name(vk) }),
        );
    }

    fn on_captured_ai(&mut self, vk: u32) {
        if vk == 0 {
            log::info("ai hotkey capture cancelled");
            let _ = self.shared.app.emit(
                "tapsay://ai-hotkey",
                serde_json::json!({ "vk": 0, "cancelled": true }),
            );
            return;
        }
        let (conflict, active_vk) = {
            let mut cfg = self.shared.cfg.lock().unwrap();
            if vk == cfg.hotkey_vk {
                (true, cfg.ai.active_hotkey_vk(cfg.hotkey_vk))
            } else {
                cfg.ai.hotkey_vk = vk;
                if let Err(e) = cfg.save() {
                    log::error(&format!("saving ai hotkey failed: {e:#}"));
                }
                (false, cfg.ai.active_hotkey_vk(cfg.hotkey_vk))
            }
        };
        if !conflict {
            hotkey::set_ai_hotkey(active_vk);
            log::info(&format!("ai hotkey changed to vk={vk:#x}"));
        }
        let _ = self.shared.app.emit(
            "tapsay://ai-hotkey",
            serde_json::json!({
                "vk": vk,
                "name": hotkey::key_name(vk),
                "conflict": conflict,
            }),
        );
    }

    // ---------------------------------------------------------------- session

    fn begin(&mut self, owner: Owner, ai_polish: bool) {
        if !matches!(self.phase, Phase::Idle) {
            self.hint_busy();
            return;
        }
        let cfg = self.config();
        if !cfg.asr.is_configured() {
            let msg = if cfg.is_english() {
                "ASR service not configured yet — opening Settings"
            } else {
                "还没有配置识别服务，已打开设置"
            };
            self.flash("error", "", msg);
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

        log::info(&format!(
            "session {sid} started by {} (ai={ai_polish})",
            owner.as_str()
        ));
        self.phase = Phase::Recording(Recording {
            sid,
            owner,
            ai_polish,
            locked: false,
            started: Instant::now(),
            down_at: Some(Instant::now()),
            asr_tx,
            capture,
            text: String::new(),
        });
        hotkey::CAPTURE_ESC.store(true, Ordering::SeqCst);
        let en = self.is_en();
        overlay::emit_state(
            &self.shared.app,
            "listening",
            "",
            match (en, owner, ai_polish) {
                (true, Owner::Pc, true) => "AI Polish · Release to finish, tap to lock",
                (true, Owner::Pc, false) => "Release to finish, tap to lock",
                (true, Owner::Phone, true) => "Phone · AI Polish recording…",
                (true, Owner::Phone, false) => "Phone recording…",
                (false, Owner::Pc, true) => "AI 整理 · 松开结束，轻点锁定",
                (false, Owner::Pc, false) => "松开结束，轻点锁定",
                (false, Owner::Phone, true) => "手机 · AI 整理录音中…",
                (false, Owner::Phone, false) => "手机录音中…",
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
            ai_polish: rec.ai_polish,
        });
        let msg = if self.is_en() { "Transcribing…" } else { "识别中…" };
        overlay::emit_state(&self.shared.app, "thinking", &text, msg);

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
        let msg = if self.is_en() { "Cancelled" } else { "已取消" };
        self.flash("idle", "", msg);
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
                        let en = self.shared.cfg.lock().unwrap().is_english();
                        let hint = if rec.locked {
                            match (en, rec.ai_polish) {
                                (true, true) => "AI Polish · Locked, press again to stop",
                                (true, false) => "Locked, press again to stop",
                                (false, true) => "AI 整理 · 已锁定，再按一次结束",
                                (false, false) => "已锁定，再按一次结束",
                            }
                        } else if rec.owner == Owner::Phone {
                            match (en, rec.ai_polish) {
                                (true, true) => "Phone · AI Polish recording…",
                                (true, false) => "Phone recording…",
                                (false, true) => "手机 · AI 整理录音中…",
                                (false, false) => "手机录音中…",
                            }
                        } else {
                            match (en, rec.ai_polish) {
                                (true, true) => "AI Polish · Release to finish, tap to lock",
                                (true, false) => "Release to finish, tap to lock",
                                (false, true) => "AI 整理 · 松开结束，轻点锁定",
                                (false, false) => "松开结束，轻点锁定",
                            }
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
            let msg = if cfg.is_english() {
                "Didn't catch that, please try again"
            } else {
                "没听清，请再说一次"
            };
            self.flash("error", "", msg);
            return;
        }

        self.epoch += 1;
        let epoch = self.epoch;
        let should_polish = fin.ai_polish
            && cfg.ai.is_configured()
            && (fin.owner == Owner::Phone || cfg.ai.enabled);

        if should_polish {
            let msg = if cfg.is_english() { "AI Polishing…" } else { "AI 整理中…" };
            overlay::emit_state(&self.shared.app, "thinking", &text, msg);
            let shared = self.shared.clone();
            let recorded_ms = fin.recorded_ms;
            let owner = fin.owner;
            let preset_used = cfg.ai.preset.clone();
            tauri::async_runtime::spawn(async move {
                let (final_text, raw_text, ai_preset, source) =
                    match crate::ai_polish::polish(&cfg.ai, &text).await {
                        Ok(polished) => {
                            log::info(&format!(
                                "ai polish ok (in={} chars, out={} chars)",
                                text.chars().count(),
                                polished.chars().count()
                            ));
                            (polished, Some(text), Some(preset_used), "pc-ai".to_string())
                        }
                        Err(e) => {
                            log::warn(&format!("ai polish failed, falling back to raw text: {e}"));
                            (text, None, None, owner.as_str().to_string())
                        }
                    };
                record_and_type(
                    shared,
                    cfg,
                    final_text,
                    raw_text,
                    ai_preset,
                    source,
                    recorded_ms,
                    epoch,
                );
            });
            return;
        }

        record_and_type(
            self.shared.clone(),
            cfg,
            text,
            None,
            None,
            fin.owner.as_str().to_string(),
            fin.recorded_ms,
            epoch,
        );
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
                    raw_text: None,
                    ai_preset: None,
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
        let en = cfg.is_english();
        overlay::emit_state(
            &self.shared.app,
            "typing",
            &text,
            if en { "Inserting phone text…" } else { "手机文字上屏中…" },
        );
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
                let msg = if en {
                    "Insert failed: target window may be elevated"
                } else {
                    "上屏失败：目标窗口可能以更高权限运行"
                };
                overlay::emit_state(&app, "error", "", msg);
                return;
            }
            if sent < units {
                let msg = if en {
                    "Some text was rejected by the target window"
                } else {
                    "部分文字被目标窗口拒收"
                };
                overlay::emit_state(&app, "error", "", msg);
                return;
            }
            let _ = tx.send(Msg::Typed(epoch));
        });
    }

    // ---------------------------------------------------------------- helpers

    fn config(&self) -> Config {
        self.shared.cfg.lock().unwrap().clone()
    }

    fn is_en(&self) -> bool {
        self.shared.cfg.lock().unwrap().is_english()
    }

    fn hint_busy(&mut self) {
        let en = self.is_en();
        let who = match &self.phase {
            Phase::Recording(rec) => match (en, rec.owner) {
                (true, Owner::Pc) => "PC is recording",
                (true, Owner::Phone) => "Phone is recording",
                (false, Owner::Pc) => "电脑正在录音",
                (false, Owner::Phone) => "手机正在录音",
            },
            Phase::Finishing(_) => {
                if en {
                    "Finishing previous input"
                } else {
                    "上一段还在上屏"
                }
            }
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

fn record_and_type(
    shared: Arc<Shared>,
    cfg: Config,
    text: String,
    raw_text: Option<String>,
    ai_preset: Option<String>,
    source: String,
    recorded_ms: u64,
    epoch: u64,
) {
    {
        let mut items = shared.history.lock().unwrap();
        history::push(
            &mut items,
            HistoryItem {
                text: text.clone(),
                raw_text,
                ai_preset,
                at: chrono::Local::now().format("%Y-%m-%d %H:%M:%S").to_string(),
                source,
                ms: recorded_ms,
            },
            cfg.history_limit,
            cfg.history_retention_days,
        );
    }

    let en = cfg.is_english();
    overlay::emit_state(
        &shared.app,
        "typing",
        &text,
        if en { "Inserting…" } else { "上屏中…" },
    );

    let app = shared.app.clone();
    let tx = shared.engine_tx.clone();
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
            "typed {sent}/{units} utf-16 units (mode={})",
            if use_clipboard { "clipboard" } else { "sendinput" }
        ));
        if sent == 0 {
            let msg = if en {
                "Insert failed: target window may be elevated"
            } else {
                "上屏失败：目标窗口可能以更高权限运行"
            };
            overlay::emit_state(&app, "error", "", msg);
            return;
        }
        if sent < units {
            let msg = if en {
                "Some text was rejected by the target window"
            } else {
                "部分文字被目标窗口拒收"
            };
            overlay::emit_state(&app, "error", "", msg);
            return;
        }
        let _ = tx.send(Msg::Typed(epoch));
    });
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
