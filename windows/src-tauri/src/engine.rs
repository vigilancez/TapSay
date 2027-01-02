//! The dictation state machine.
//!
//! Owns at most one session at a time: hotkey (or phone) → capture → streaming ASR →
//! post-processing → simulated keystrokes. Everything interesting happens on this single
//! task, so there is exactly one place where "who is recording right now" can change.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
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
    /// Hardware Deck physical "speak" button (always pure voice input).
    HwDown,
    HwUp,
    /// Hardware Deck physical "ai_speak" button (always voice input + AI polish).
    HwAiDown,
    HwAiUp,
    Escape,
    /// A key pressed while the settings window was rebinding the primary shortcut (0 = cancelled).
    Captured(u32),
    /// A key pressed while the settings window was rebinding the AI polish shortcut (0 = cancelled).
    CapturedAi(u32),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TriggerSlot {
    KeyboardPrimary,
    DedicatedAi,
    HardwareSpeak,
    HardwareAi,
    Phone,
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
    SilenceTimeout { sid: u64, had_voice: bool },
    Asr(u64, AsrEvent),
    AsrTimeout(u64),
    MaxDuration(u64),
    Typed { epoch: u64, note: Option<String> },
    HideOverlay(u64),
}

struct Recording {
    sid: u64,
    owner: Owner,
    slot: TriggerSlot,
    ai_polish: bool,
    /// True once a tap has switched this session into "click again to stop" mode.
    locked: bool,
    started: Instant,
    down_at: Option<Instant>,
    asr_tx: UnboundedSender<Vec<i16>>,
    capture: Option<Capture>,
    text: String,
    /// Cached final transcript when the server ends the stream before the user releases the key.
    early_final: Option<String>,
    /// Shared cancellation flag to prevent OpenAI-compatible batch uploads and pump flushes on cancel.
    cancelled: Arc<AtomicBool>,
    /// Foreground window HWND captured when recording started (#03 target window lock).
    target_hwnd: isize,
}

struct Finishing {
    sid: u64,
    text: String,
    recorded_ms: u64,
    owner: Owner,
    ai_polish: bool,
    target_hwnd: isize,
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
            Msg::Hotkey(HotkeyEvent::Down) => self.on_down(TriggerSlot::KeyboardPrimary),
            Msg::Hotkey(HotkeyEvent::Up) => self.on_up(TriggerSlot::KeyboardPrimary),
            Msg::Hotkey(HotkeyEvent::AiDown) => self.on_down(TriggerSlot::DedicatedAi),
            Msg::Hotkey(HotkeyEvent::AiUp) => self.on_up(TriggerSlot::DedicatedAi),
            Msg::Hotkey(HotkeyEvent::HwDown) => self.on_down(TriggerSlot::HardwareSpeak),
            Msg::Hotkey(HotkeyEvent::HwUp) => self.on_up(TriggerSlot::HardwareSpeak),
            Msg::Hotkey(HotkeyEvent::HwAiDown) => self.on_down(TriggerSlot::HardwareAi),
            Msg::Hotkey(HotkeyEvent::HwAiUp) => self.on_up(TriggerSlot::HardwareAi),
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
                    self.begin(Owner::Phone, TriggerSlot::Phone, ai_polish);
                }
            }
            Msg::Remote(RemoteMsg::Pcm(chunk)) => {
                if let Phase::Recording(rec) = &mut self.phase {
                    if rec.owner == Owner::Phone {
                        if !chunk.is_empty() {
                            let rms = (chunk
                                .iter()
                                .map(|&s| {
                                    let f = s as f32 / 32768.0;
                                    f * f
                                })
                                .sum::<f32>()
                                / chunk.len() as f32)
                                .sqrt();
                            overlay::emit_level(&self.shared.app, rms);
                        }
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
            Msg::SilenceTimeout { sid, had_voice } => {
                if matches!(&self.phase, Phase::Recording(rec) if rec.sid == sid) {
                    if had_voice {
                        log::info(&format!(
                            "session {sid} hit 30s continuous silence after voice, finishing"
                        ));
                        self.stop();
                    } else {
                        log::info(&format!(
                            "session {sid} hit 30s continuous silence with no voice, cancelling silently"
                        ));
                        self.cancel_silent();
                    }
                }
            }
            Msg::Asr(sid, event) => self.on_asr(sid, event),
            Msg::AsrTimeout(sid) => self.on_asr_timeout(sid),
            Msg::MaxDuration(sid) => {
                if matches!(&self.phase, Phase::Recording(rec) if rec.sid == sid) {
                    log::warn("session hit the duration cap, stopping");
                    self.stop();
                }
            }
            Msg::Typed { epoch, note } => {
                if epoch == self.epoch {
                    let (msg, delay) = match note {
                        Some(n) => (n, 1800),
                        None => (
                            if self.is_en() {
                                "Inserted".to_string()
                            } else {
                                "已上屏".to_string()
                            },
                            700,
                        ),
                    };
                    overlay::emit_state(&self.shared.app, "done", "", &msg);
                    self.schedule_hide(delay);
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

    fn on_down(&mut self, slot: TriggerSlot) {
        let cfg = self.config();
        let ai_polish = resolve_slot_ai(slot, &cfg.ai);
        log::info(&format!(
            "trigger down (slot={slot:?}, ai={ai_polish}, foreground: {})",
            crate::winx::foreground_exe_name()
        ));
        match &self.phase {
            Phase::Idle => {
                if ai_polish && (!cfg.ai.enabled || !cfg.ai.is_configured()) {
                    let msg = if cfg.is_english() {
                        "Configure AI Polish in Settings first"
                    } else {
                        "请先在设置中配置 AI 整理服务"
                    };
                    self.flash("error", "", msg);
                    self.open_settings();
                    return;
                }
                self.begin(Owner::Pc, slot, ai_polish);
            }
            Phase::Recording(rec)
                if rec.owner == Owner::Pc && rec.locked && rec.slot == slot =>
            {
                self.stop()
            }
            _ => self.hint_busy(),
        }
    }

    fn on_up(&mut self, slot: TriggerSlot) {
        let (mode, threshold) = {
            let cfg = self.config();
            (trigger_mode_for_slot(slot, &cfg), cfg.tap_threshold_ms)
        };
        let mut action = UpAction::Ignore;
        if let Phase::Recording(rec) = &mut self.phase {
            if rec.owner == Owner::Pc && !rec.locked && rec.slot == slot {
                let held_ms = rec
                    .down_at
                    .map(|t| t.elapsed().as_millis() as u64)
                    .unwrap_or(0);
                action = decide_up_action(mode, held_ms, threshold);
                if action == UpAction::Lock {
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
        match action {
            UpAction::Stop => self.stop(),
            UpAction::Cancel => self.cancel_silent(),
            UpAction::Lock | UpAction::Ignore => {}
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
            cfg.hotkey_enabled = true;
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
            let active_primary = cfg.active_hotkey_vk();
            if active_primary != 0 && vk == active_primary {
                (true, cfg.ai.active_hotkey_vk(active_primary))
            } else {
                cfg.ai.hotkey_vk = vk;
                if let Err(e) = cfg.save() {
                    log::error(&format!("saving ai hotkey failed: {e:#}"));
                }
                (false, cfg.ai.active_hotkey_vk(active_primary))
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

    fn begin(&mut self, owner: Owner, slot: TriggerSlot, ai_polish: bool) {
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
        let target_hwnd = crate::winx::foreground_hwnd();
        let cancelled = Arc::new(AtomicBool::new(false));

        let (asr_tx, mut asr_rx) = unbounded_channel::<Vec<i16>>();
        let (event_tx, mut event_rx) = unbounded_channel::<AsrEvent>();
        let msg_tx = self.shared.engine_tx.clone();

        let asr_cfg = cfg.asr.clone();
        let hotwords = cfg.clean_hotwords();
        let proxy = cfg.network.active_proxy().to_string();
        let asr_cancelled = cancelled.clone();
        tauri::async_runtime::spawn(async move {
            // Lazy connect: wait for the first non-empty PCM chunk before opening any cloud
            // WebSocket/HTTP session so holding/locking the key silently incurs zero connection,
            // zero billing, and zero server-side packet-wait timeout (e.g. Volcengine 45000081).
            let first = loop {
                match asr_rx.recv().await {
                    Some(pcm) if pcm.is_empty() => continue,
                    Some(pcm) => {
                        if asr_cancelled.load(Ordering::SeqCst) && asr_cfg.provider() == "openai" {
                            return;
                        }
                        break pcm;
                    }
                    None => {
                        if !asr_cancelled.load(Ordering::SeqCst) {
                            let _ = event_tx.send(AsrEvent::Final(String::new()));
                        }
                        return;
                    }
                }
            };
            let (inner_tx, inner_rx) = unbounded_channel::<Vec<i16>>();
            let _ = inner_tx.send(first);
            let fwd_cancelled = asr_cancelled.clone();
            let is_openai = asr_cfg.provider() == "openai";
            tauri::async_runtime::spawn(async move {
                while let Some(pcm) = asr_rx.recv().await {
                    if is_openai && fwd_cancelled.load(Ordering::SeqCst) {
                        break;
                    }
                    if inner_tx.send(pcm).is_err() {
                        break;
                    }
                }
            });

            match asr_cfg.provider() {
                "qwen" => {
                    crate::asr_qwen::run_session(
                        asr_cfg.qwen.clone(),
                        hotwords,
                        proxy,
                        inner_rx,
                        event_tx,
                    )
                    .await
                }
                "gemini" => {
                    crate::asr_gemini::run_session(
                        asr_cfg.gemini.clone(),
                        hotwords,
                        proxy,
                        inner_rx,
                        event_tx,
                    )
                    .await
                }
                "deepgram" => {
                    crate::asr_deepgram::run_session(
                        asr_cfg.deepgram.clone(),
                        hotwords,
                        proxy,
                        inner_rx,
                        event_tx,
                    )
                    .await
                }
                "openai" => {
                    crate::asr_openai::run_session(
                        asr_cfg.openai.clone(),
                        hotwords,
                        proxy,
                        inner_rx,
                        event_tx,
                        asr_cancelled,
                    )
                    .await
                }
                _ => {
                    asr::run_session(asr_cfg.doubao.clone(), hotwords, proxy, inner_rx, event_tx)
                        .await
                }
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
                    let pump_cancelled = cancelled.clone();
                    tauri::async_runtime::spawn(async move {
                        let mut last: Option<Instant> = None;
                        let mut peak_level: f32 = 0.0;
                        let mut gate = SilenceGate::new();
                        let mut skip_finish_flush = false;
                        while let Some(msg) = cap_rx.recv().await {
                            if pump_cancelled.load(Ordering::SeqCst) {
                                skip_finish_flush = true;
                                break;
                            }
                            match msg {
                                AudioMsg::Pcm(pcm) => match gate.push(pcm) {
                                    GateOutput::Suppress => {}
                                    GateOutput::Forward(chunk) => {
                                        if pump_asr.send(chunk).is_err() {
                                            break;
                                        }
                                    }
                                    GateOutput::SilenceTimeout { had_voice } => {
                                        let _ = pump_engine
                                            .send(Msg::SilenceTimeout { sid, had_voice });
                                        if !had_voice {
                                            skip_finish_flush = true;
                                        }
                                        break;
                                    }
                                },
                                AudioMsg::Level(level) => {
                                    if level > peak_level {
                                        peak_level = level;
                                    }
                                    let now = Instant::now();
                                    let due = last
                                        .map(|t| now.duration_since(t) >= Duration::from_millis(45))
                                        .unwrap_or(true);
                                    if due {
                                        last = Some(now);
                                        overlay::emit_level(&pump_app, peak_level);
                                        peak_level = 0.0;
                                    }
                                }
                                AudioMsg::Error(err) => {
                                    let _ = pump_engine.send(Msg::AudioError(sid, err));
                                    skip_finish_flush = true;
                                    break;
                                }
                            }
                        }
                        if !skip_finish_flush && !pump_cancelled.load(Ordering::SeqCst) {
                            if let Some(rest) = gate.finish() {
                                let _ = pump_asr.send(rest);
                            }
                        }
                    });
                }
                Err(e) => {
                    log::error(&format!("microphone start failed: {e:#}"));
                    let msg = if cfg.is_english() {
                        format!("Could not open microphone: {e}")
                    } else {
                        format!("麦克风打不开：{e}")
                    };
                    self.flash("error", "", &msg);
                    return;
                }
            }
        }

        let trigger_mode = trigger_mode_for_slot(slot, &cfg);
        let start_locked = owner == Owner::Pc && trigger_mode == "toggle";
        log::info(&format!(
            "session {sid} started by {} (ai={ai_polish}, mode={trigger_mode})",
            owner.as_str()
        ));
        self.phase = Phase::Recording(Recording {
            sid,
            owner,
            slot,
            ai_polish,
            locked: start_locked,
            started: Instant::now(),
            down_at: if start_locked { None } else { Some(Instant::now()) },
            asr_tx,
            capture,
            text: String::new(),
            early_final: None,
            cancelled,
            target_hwnd,
        });
        hotkey::CAPTURE_ESC.store(true, Ordering::SeqCst);
        let en = self.is_en();
        overlay::emit_state(
            &self.shared.app,
            "listening",
            "",
            match (en, owner, ai_polish, trigger_mode) {
                (true, Owner::Pc, true, "hold") => "AI Polish · Release to finish",
                (true, Owner::Pc, false, "hold") => "Release to finish",
                (true, Owner::Pc, true, "toggle") => "AI Polish · Recording, press again to stop",
                (true, Owner::Pc, false, "toggle") => "Recording, press again to stop",
                (true, Owner::Pc, true, _) => "AI Polish · Release to finish, tap to lock",
                (true, Owner::Pc, false, _) => "Release to finish, tap to lock",
                (true, Owner::Phone, true, _) => "Phone · AI Polish recording…",
                (true, Owner::Phone, false, _) => "Phone recording…",
                (false, Owner::Pc, true, "hold") => "AI 整理 · 松开结束",
                (false, Owner::Pc, false, "hold") => "松开结束",
                (false, Owner::Pc, true, "toggle") => "AI 整理 · 录音中，再按一次结束",
                (false, Owner::Pc, false, "toggle") => "录音中，再按一次结束",
                (false, Owner::Pc, true, _) => "AI 整理 · 松开结束，轻点锁定",
                (false, Owner::Pc, false, _) => "松开结束，轻点锁定",
                (false, Owner::Phone, true, _) => "手机 · AI 整理录音中…",
                (false, Owner::Phone, false, _) => "手机录音中…",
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
        let early_final = rec.early_final;
        let sid = rec.sid;
        self.phase = Phase::Finishing(Finishing {
            sid,
            text: text.clone(),
            recorded_ms,
            owner: rec.owner,
            ai_polish: rec.ai_polish,
            target_hwnd: rec.target_hwnd,
        });
        if let Some(final_text) = early_final {
            log::info(&format!(
                "session {sid} using cached early final result immediately"
            ));
            self.finish_with_note(sid, Some(final_text), None);
            return;
        }
        let msg = if self.is_en() { "Transcribing…" } else { "识别中…" };
        overlay::emit_state(&self.shared.app, "thinking", &text, msg);

        let tx = self.shared.engine_tx.clone();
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
        rec.cancelled.store(true, Ordering::SeqCst);
        hotkey::CAPTURE_ESC.store(false, Ordering::SeqCst);
        if let Some(capture) = rec.capture {
            tauri::async_runtime::spawn_blocking(move || drop(capture));
        }
        drop(rec.asr_tx);
        log::info(&format!("session {} cancelled", rec.sid));
        let msg = if self.is_en() { "Cancelled" } else { "已取消" };
        self.flash("idle", "", msg);
    }

    fn cancel_silent(&mut self) {
        let rec = match std::mem::replace(&mut self.phase, Phase::Idle) {
            Phase::Recording(rec) => rec,
            other => {
                self.phase = other;
                return;
            }
        };
        rec.cancelled.store(true, Ordering::SeqCst);
        hotkey::CAPTURE_ESC.store(false, Ordering::SeqCst);
        if let Some(capture) = rec.capture {
            tauri::async_runtime::spawn_blocking(move || drop(capture));
        }
        drop(rec.asr_tx);
        log::info(&format!(
            "session {} ignored (brief accidental tap in hold mode)",
            rec.sid
        ));
        overlay::hide(&self.shared.app);
    }

    fn on_audio_error(&mut self, sid: u64, err: String) {
        let matches_rec = matches!(&self.phase, Phase::Recording(rec) if rec.sid == sid);
        if !matches_rec {
            return;
        }
        if let Phase::Recording(rec) = std::mem::replace(&mut self.phase, Phase::Idle) {
            rec.cancelled.store(true, Ordering::SeqCst);
            hotkey::CAPTURE_ESC.store(false, Ordering::SeqCst);
            if let Some(capture) = rec.capture {
                tauri::async_runtime::spawn_blocking(move || drop(capture));
            }
            drop(rec.asr_tx);
        }
        log::error(&format!("microphone start failed: {err}"));
        let msg = if self.is_en() {
            format!("Could not open microphone: {err}")
        } else {
            format!("麦克风打不开：{err}")
        };
        self.flash("error", "", &msg);
    }

    fn on_asr(&mut self, sid: u64, event: AsrEvent) {
        match event {
            AsrEvent::Partial(text) => {
                if let Phase::Recording(rec) = &mut self.phase {
                    if rec.sid == sid {
                        rec.text = text.clone();
                        let (en, trigger_mode) = {
                            let c = self.shared.cfg.lock().unwrap();
                            (c.is_english(), trigger_mode_for_slot(rec.slot, &c))
                        };
                        let hint = if rec.owner == Owner::Phone {
                            match (en, rec.ai_polish) {
                                (true, true) => "Phone · AI Polish recording…",
                                (true, false) => "Phone recording…",
                                (false, true) => "手机 · AI 整理录音中…",
                                (false, false) => "手机录音中…",
                            }
                        } else if rec.locked {
                            match (en, rec.ai_polish, trigger_mode) {
                                (true, true, "toggle") => "AI Polish · Recording, press again to stop",
                                (true, false, "toggle") => "Recording, press again to stop",
                                (true, true, _) => "AI Polish · Locked, press again to stop",
                                (true, false, _) => "Locked, press again to stop",
                                (false, true, "toggle") => "AI 整理 · 录音中，再按一次结束",
                                (false, false, "toggle") => "录音中，再按一次结束",
                                (false, true, _) => "AI 整理 · 已锁定，再按一次结束",
                                (false, false, _) => "已锁定，再按一次结束",
                            }
                        } else {
                            match (en, rec.ai_polish, trigger_mode) {
                                (true, true, "hold") => "AI Polish · Release to finish",
                                (true, false, "hold") => "Release to finish",
                                (true, true, _) => "AI Polish · Release to finish, tap to lock",
                                (true, false, _) => "Release to finish, tap to lock",
                                (false, true, "hold") => "AI 整理 · 松开结束",
                                (false, false, "hold") => "松开结束",
                                (false, true, _) => "AI 整理 · 松开结束，轻点锁定",
                                (false, false, _) => "松开结束，轻点锁定",
                            }
                        };
                        overlay::emit_state(&self.shared.app, "listening", &text, hint);
                    }
                }
            }
            AsrEvent::Final(text) => {
                if let Phase::Recording(rec) = &mut self.phase {
                    if rec.sid == sid {
                        log::info(&format!(
                            "session {sid} received early final result while still recording"
                        ));
                        if !text.trim().is_empty() || rec.early_final.is_none() {
                            rec.early_final = Some(text.clone());
                        }
                        if !text.is_empty() {
                            rec.text = text.clone();
                        }
                        let hint = if self.shared.cfg.lock().unwrap().is_english() {
                            "Server finished early — release to insert"
                        } else {
                            "服务端已提前结束，松开上屏"
                        };
                        overlay::emit_state(&self.shared.app, "listening", &rec.text, hint);
                        return;
                    }
                }
                self.finish_with_note(sid, Some(text), None);
            }
            AsrEvent::Error(err) => {
                log::error(&format!("asr error (sid={sid}): {err}"));
                let finishing_draft_empty = matches!(
                    &self.phase,
                    Phase::Finishing(fin) if fin.sid == sid && fin.text.trim().is_empty()
                );
                let finishing_matches = matches!(
                    &self.phase,
                    Phase::Finishing(fin) if fin.sid == sid
                );
                if finishing_matches {
                    if finishing_draft_empty {
                        self.phase = Phase::Idle;
                        self.flash("error", "", &err);
                    } else {
                        // Keep whatever was already recognised rather than losing the sentence,
                        // and surface a brief fallback notice once inserted.
                        let note = if self.is_en() {
                            "Connection dropped — inserted draft".to_string()
                        } else {
                            "识别连接中断，已用草稿上屏".to_string()
                        };
                        self.finish_with_note(sid, None, Some(note));
                    }
                } else if matches!(&self.phase, Phase::Recording(rec) if rec.sid == sid) {
                    if let Phase::Recording(rec) =
                        std::mem::replace(&mut self.phase, Phase::Idle)
                    {
                        rec.cancelled.store(true, Ordering::SeqCst);
                        hotkey::CAPTURE_ESC.store(false, Ordering::SeqCst);
                        if let Some(capture) = rec.capture {
                            tauri::async_runtime::spawn_blocking(move || drop(capture));
                        }
                        drop(rec.asr_tx);
                    }
                    self.flash("error", "", &err);
                } else {
                    log::info(&format!(
                        "ignoring stale asr error for ended session {sid}"
                    ));
                }
            }
        }
    }

    fn on_asr_timeout(&mut self, sid: u64) {
        if matches!(&self.phase, Phase::Finishing(fin) if fin.sid == sid) {
            log::warn(&format!("session {sid} timed out waiting for the final result"));
            self.finish_with_note(sid, None, None);
        }
    }

    fn finish_with_note(&mut self, sid: u64, result: Option<String>, done_note: Option<String>) {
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
            let target_hwnd = fin.target_hwnd;
            let preset_used = cfg.ai.preset.clone();
            tauri::async_runtime::spawn(async move {
                let (final_text, raw_text, ai_preset, source) = match crate::ai_polish::polish(
                    &cfg.ai,
                    &text,
                    &cfg.network.active_proxy(),
                )
                .await
                {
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
                    target_hwnd,
                    done_note,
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
            fin.target_hwnd,
            done_note,
        );
    }

    /// Types text composed directly on the phone (using the phone's own IME/voice input)
    /// verbatim without post-processing, records it in history, and flashes the overlay.
    fn type_direct_phone_text(&mut self, text: String) {
        if text.is_empty() {
            return;
        }
        let cfg = self.config();
        if cfg.history_enabled {
            let snapshot_items = {
                let mut items = self.shared.history.lock().unwrap();
                history::push(
                    &mut items,
                    HistoryItem {
                        id: String::new(),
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
                items.clone()
            };
            let _ = self.shared.app.emit("tapsay://history-changed", &snapshot_items);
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
                schedule_hide_delayed(tx, epoch, 2400);
                return;
            }
            if sent < units {
                let msg = if en {
                    "Some text was rejected by the target window"
                } else {
                    "部分文字被目标窗口拒收"
                };
                overlay::emit_state(&app, "error", "", msg);
                schedule_hide_delayed(tx, epoch, 2400);
                return;
            }
            let _ = tx.send(Msg::Typed { epoch, note: None });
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

#[allow(clippy::too_many_arguments)]
fn record_and_type(
    shared: Arc<Shared>,
    cfg: Config,
    text: String,
    raw_text: Option<String>,
    ai_preset: Option<String>,
    source: String,
    recorded_ms: u64,
    epoch: u64,
    target_hwnd: isize,
    done_note: Option<String>,
) {
    let history_enabled = cfg.history_enabled;
    if history_enabled {
        let snapshot_items = {
            let mut items = shared.history.lock().unwrap();
            history::push(
                &mut items,
                HistoryItem {
                    id: String::new(),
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
            items.clone()
        };
        let _ = shared.app.emit("tapsay://history-changed", &snapshot_items);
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
        match typer::type_text_checked(
            &text,
            richedit_direct,
            use_clipboard,
            restore_delay_ms,
            target_hwnd,
        ) {
            typer::TypeOutcome::WindowSwitched { sent } => {
                log::info(&format!(
                    "typing intercepted due to foreground window switch (sent={sent}/{units}, history_enabled={history_enabled})"
                ));
                if history_enabled {
                    let msg = match (en, sent > 0) {
                        (true, true) => "Window switched — full text saved to History",
                        (true, false) => "Window switched — saved to History",
                        (false, true) => "窗口已切换，完整文字已存入识别历史",
                        (false, false) => "窗口已切换，文字已存入识别历史",
                    };
                    overlay::emit_state(&app, "busy", &text, msg);
                } else {
                    let copied = typer::copy_stealth_text(&text);
                    let (phase, msg) = match (en, copied, sent > 0) {
                        (true, true, true) => ("busy", "Window switched — full text copied to clipboard"),
                        (true, true, false) => ("busy", "Window switched — copied to clipboard"),
                        (true, false, _) => ("error", "Window switched — clipboard copy failed"),
                        (false, true, true) => ("busy", "窗口已切换，完整文字已复制到剪贴板"),
                        (false, true, false) => ("busy", "窗口已切换，文字已复制到剪贴板"),
                        (false, false, _) => ("error", "窗口已切换，复制到剪贴板失败"),
                    };
                    overlay::emit_state(&app, phase, &text, msg);
                }
                schedule_hide_delayed(tx, epoch, 2400);
            }
            typer::TypeOutcome::Inserted(sent) => {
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
                    schedule_hide_delayed(tx, epoch, 2400);
                    return;
                }
                if sent < units {
                    let msg = if en {
                        "Some text was rejected by the target window"
                    } else {
                        "部分文字被目标窗口拒收"
                    };
                    overlay::emit_state(&app, "error", "", msg);
                    schedule_hide_delayed(tx, epoch, 2400);
                    return;
                }
                let _ = tx.send(Msg::Typed {
                    epoch,
                    note: done_note,
                });
            }
        }
    });
}

fn schedule_hide_delayed(tx: UnboundedSender<Msg>, epoch: u64, delay_ms: u64) {
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(Duration::from_millis(delay_ms)).await;
        let _ = tx.send(Msg::HideOverlay(epoch));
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

#[derive(Debug, PartialEq, Eq)]
enum GateOutput {
    Suppress,
    Forward(Vec<i16>),
    SilenceTimeout { had_voice: bool },
}

/// Lightweight client-side silence gate to avoid streaming dead silence to cloud ASR.
///
/// - Before first voice: suppresses all silence (paired with lazy WebSocket connect so
///   holding the key silently incurs zero connection, zero billing, and zero timeout).
/// - Keeps a 300 ms pre-roll ring buffer so word onsets are never clipped.
/// - Preserves natural mid-utterance pauses (1500 ms hangover), then sends a tiny 200 ms
///   (3200 samples = 1 Doubao packet) silent keepalive every 5 s while paused so cloud ASR
///   servers (e.g. Volcengine ~8 s `45000081` packet timeout) never drop the live session.
/// - Emits `SilenceTimeout` after 30 s of continuous silence so forgotten sessions finish
///   cleanly (inserting spoken text if any, or cancelling silently if none).
struct SilenceGate {
    threshold: f32,
    preroll_samples: usize,
    hangover_samples: usize,
    keepalive_interval_samples: usize,
    keepalive_chunk_samples: usize,
    silence_timeout_samples: usize,
    active: bool,
    forwarded_any: bool,
    silent_samples: usize,
    gated_silence_samples: usize,
    continuous_silence_samples: usize,
    preroll: VecDeque<i16>,
}

impl SilenceGate {
    fn new() -> Self {
        let rate = audio::TARGET_RATE as usize;
        let preroll_samples = (rate * 300) / 1000;
        let hangover_samples = (rate * 1500) / 1000;
        let keepalive_interval_samples = rate * 5;
        let keepalive_chunk_samples = (rate * 200) / 1000; // 3200 samples = 1 full ASR packet
        let silence_timeout_samples = rate * 30;
        Self {
            threshold: 0.005, // ~ -46 dBFS
            preroll_samples,
            hangover_samples,
            keepalive_interval_samples,
            keepalive_chunk_samples,
            silence_timeout_samples,
            active: false,
            forwarded_any: false,
            silent_samples: 0,
            gated_silence_samples: 0,
            continuous_silence_samples: 0,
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

    fn push(&mut self, pcm: Vec<i16>) -> GateOutput {
        if pcm.is_empty() {
            return GateOutput::Suppress;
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
            self.gated_silence_samples = 0;
            self.continuous_silence_samples = 0;
            self.forwarded_any = true;
            if !self.active {
                self.active = true;
                if self.preroll.is_empty() {
                    return GateOutput::Forward(pcm);
                }
                let mut out = Vec::with_capacity(self.preroll.len() + pcm.len());
                out.extend(self.preroll.drain(..));
                out.extend_from_slice(&pcm);
                return GateOutput::Forward(out);
            }
            return GateOutput::Forward(pcm);
        }

        self.continuous_silence_samples += pcm.len();
        if self.continuous_silence_samples >= self.silence_timeout_samples {
            return GateOutput::SilenceTimeout {
                had_voice: self.forwarded_any,
            };
        }

        if self.active {
            self.silent_samples += pcm.len();
            if self.silent_samples <= self.hangover_samples {
                return GateOutput::Forward(pcm);
            }
            self.active = false;
            self.gated_silence_samples = 0;
        }

        self.push_preroll(&pcm);

        // Once a cloud ASR session is open, send a 200 ms silent keepalive every 5 s of gated
        // silence so server-side packet-wait timers (~8 s on Doubao) never abort a pause.
        if self.forwarded_any {
            self.gated_silence_samples += pcm.len();
            if self.gated_silence_samples >= self.keepalive_interval_samples {
                self.gated_silence_samples = 0;
                return GateOutput::Forward(vec![0i16; self.keepalive_chunk_samples]);
            }
        }
        GateOutput::Suppress
    }

    fn finish(&mut self) -> Option<Vec<i16>> {
        // In debug builds (`e2e.ps1` silent smoke tests), flush buffered pre-roll on release
        // so the local stub ASR still receives a frame; in release builds, skip flushing dead
        // silence so silent holds never trigger unnecessary cloud connections or billing.
        if cfg!(debug_assertions) && !self.forwarded_any && !self.preroll.is_empty() {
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
            assert_eq!(gate.push(vec![0i16; 1600]), GateOutput::Suppress);
        }
        // Speech chunk arrives: should emit 300 ms pre-roll (4800) + 1600 speech samples.
        let speech = vec![4000i16; 1600];
        match gate.push(speech) {
            GateOutput::Forward(out) => assert_eq!(out.len(), 4800 + 1600),
            other => panic!("expected Forward, got {other:?}"),
        }
        // After speech has been forwarded, finish() does not emit extra tail.
        assert!(gate.finish().is_none());
    }

    #[test]
    fn silence_gate_mutes_extended_mid_utterance_silence_and_sends_keepalive() {
        let mut gate = SilenceGate::new();
        assert!(matches!(
            gate.push(vec![4000i16; 1600]),
            GateOutput::Forward(_)
        ));
        // First 1500 ms of silence passes through (hangover).
        for _ in 0..15 {
            assert!(matches!(
                gate.push(vec![0i16; 1600]),
                GateOutput::Forward(_)
            ));
        }
        // Next 4.9 s (49 chunks of 100 ms) are suppressed.
        for _ in 0..49 {
            assert_eq!(gate.push(vec![0i16; 1600]), GateOutput::Suppress);
        }
        // At 5.0 s of gated silence, emits one 200 ms (3200-sample) silent keepalive packet.
        match gate.push(vec![0i16; 1600]) {
            GateOutput::Forward(pkt) => assert_eq!(pkt.len(), 3200),
            other => panic!("expected 200 ms keepalive Forward, got {other:?}"),
        }
    }

    #[test]
    fn silence_gate_never_sends_keepalive_before_voice_and_times_out_at_30s() {
        let mut gate = SilenceGate::new();
        // 29.9 s of leading silence (299 chunks of 100 ms): strictly suppressed (0 packets).
        for _ in 0..299 {
            assert_eq!(gate.push(vec![0i16; 1600]), GateOutput::Suppress);
        }
        // At 30.0 s, emits SilenceTimeout { had_voice: false }.
        assert_eq!(
            gate.push(vec![0i16; 1600]),
            GateOutput::SilenceTimeout { had_voice: false }
        );

        // Now verify mid-session 30 s continuous silence after voice -> had_voice: true.
        let mut gate2 = SilenceGate::new();
        assert!(matches!(
            gate2.push(vec![4000i16; 1600]),
            GateOutput::Forward(_)
        ));
        let mut timed_out = false;
        let mut keepalives = 0usize;
        for i in 0..300 {
            match gate2.push(vec![0i16; 1600]) {
                GateOutput::Forward(v) if i >= 15 && v.len() == 3200 => keepalives += 1,
                GateOutput::SilenceTimeout { had_voice } => {
                    assert!(had_voice);
                    timed_out = true;
                    break;
                }
                _ => {}
            }
        }
        assert!(timed_out);
        assert!(keepalives >= 5);
    }

    #[test]
    fn silence_gate_flushes_preroll_if_entire_session_was_quiet() {
        let mut gate = SilenceGate::new();
        assert_eq!(gate.push(vec![10i16; 1600]), GateOutput::Suppress);
        let tail = gate.finish().expect("quiet session should flush pre-roll in debug/test");
        assert_eq!(tail.len(), 1600);
    }

    #[test]
    fn trigger_mode_up_decisions_match_modes() {
        // Hold-only: brief accidental bump (<250 ms) cancels silently; normal hold stops; never locks.
        assert_eq!(decide_up_action("hold", 80, 300), UpAction::Cancel);
        assert_eq!(decide_up_action("hold", 220, 300), UpAction::Cancel);
        assert_eq!(decide_up_action("hold", 260, 300), UpAction::Stop);
        assert_eq!(decide_up_action("hold", 1000, 300), UpAction::Stop);

        // Toggle-only: release never stops or locks (session already started locked).
        assert_eq!(decide_up_action("toggle", 50, 300), UpAction::Ignore);
        assert_eq!(decide_up_action("toggle", 1000, 300), UpAction::Ignore);

        // Hybrid: short tap locks, long hold stops.
        assert_eq!(decide_up_action("hybrid", 120, 300), UpAction::Lock);
        assert_eq!(decide_up_action("hybrid", 300, 300), UpAction::Stop);
    }

    #[test]
    fn shared_ai_mode_merges_keyboard_only_and_releases_dedicated_key() {
        let mut cfg = Config {
            trigger_mode: "hold".into(),
            ..Config::default()
        };
        cfg.ai.enabled = true;
        cfg.ai.keyboard_enabled = true;
        cfg.ai.press_mode = "toggle".into();
        cfg.hardware.trigger_mode = "hybrid".into();

        // Dedicated mode: keyboard primary is raw (hold), dedicated AI key is active (toggle),
        // hardware Deck speak & AI both use hardware.trigger_mode (hybrid).
        assert_eq!(cfg.ai.active_hotkey_vk(0xA5), 0xA3);
        assert!(!resolve_slot_ai(TriggerSlot::KeyboardPrimary, &cfg.ai));
        assert!(resolve_slot_ai(TriggerSlot::DedicatedAi, &cfg.ai));
        assert!(!resolve_slot_ai(TriggerSlot::HardwareSpeak, &cfg.ai));
        assert!(resolve_slot_ai(TriggerSlot::HardwareAi, &cfg.ai));
        assert_eq!(trigger_mode_for_slot(TriggerSlot::KeyboardPrimary, &cfg), "hold");
        assert_eq!(trigger_mode_for_slot(TriggerSlot::DedicatedAi, &cfg), "toggle");
        assert_eq!(trigger_mode_for_slot(TriggerSlot::HardwareSpeak, &cfg), "hybrid");
        assert_eq!(trigger_mode_for_slot(TriggerSlot::HardwareAi, &cfg), "hybrid");

        // Shared mode: keyboard primary triggers AI (following cfg.trigger_mode = hold),
        // dedicated key is released (0), hardware Deck "speak" stays pure voice input.
        cfg.ai.trigger_mode = "shared".into();
        assert_eq!(cfg.ai.active_hotkey_vk(0xA5), 0);
        assert!(resolve_slot_ai(TriggerSlot::KeyboardPrimary, &cfg.ai));
        assert!(!resolve_slot_ai(TriggerSlot::HardwareSpeak, &cfg.ai));
        assert!(resolve_slot_ai(TriggerSlot::HardwareAi, &cfg.ai));

        // Keyboard disabled (peripherals-only): no keyboard AI hotkey at all, primary stays raw,
        // while Hardware Deck AI key still triggers AI polish.
        cfg.ai.keyboard_enabled = false;
        assert_eq!(cfg.ai.active_hotkey_vk(0xA5), 0);
        assert!(!resolve_slot_ai(TriggerSlot::KeyboardPrimary, &cfg.ai));
        assert!(resolve_slot_ai(TriggerSlot::HardwareAi, &cfg.ai));
    }
}

fn resolve_slot_ai(slot: TriggerSlot, ai: &crate::config::AiPolishConfig) -> bool {
    match slot {
        TriggerSlot::DedicatedAi | TriggerSlot::HardwareAi => true,
        TriggerSlot::HardwareSpeak | TriggerSlot::Phone => false,
        TriggerSlot::KeyboardPrimary => {
            ai.enabled && ai.keyboard_enabled && ai.trigger_mode() == "shared"
        }
    }
}

fn trigger_mode_for_slot(slot: TriggerSlot, cfg: &Config) -> &'static str {
    match slot {
        TriggerSlot::KeyboardPrimary => cfg.trigger_mode(),
        TriggerSlot::DedicatedAi => cfg.ai.press_mode(),
        TriggerSlot::HardwareSpeak | TriggerSlot::HardwareAi => cfg.hardware.trigger_mode(),
        TriggerSlot::Phone => "hold",
    }
}

/// Minimum hold duration in push-to-talk-only mode; shorter taps are treated as accidental bumps.
const HOLD_MIN_MS: u64 = 250;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum UpAction {
    Stop,
    Cancel,
    Lock,
    Ignore,
}

fn decide_up_action(mode: &str, held_ms: u64, tap_threshold_ms: u64) -> UpAction {
    match mode {
        "toggle" => UpAction::Ignore,
        "hybrid" => {
            if held_ms >= tap_threshold_ms {
                UpAction::Stop
            } else {
                UpAction::Lock
            }
        }
        _ => {
            if held_ms < HOLD_MIN_MS {
                UpAction::Cancel
            } else {
                UpAction::Stop
            }
        }
    }
}
