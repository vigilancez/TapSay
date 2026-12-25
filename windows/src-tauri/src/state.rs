//! Shared, process-wide state handed to Tauri commands and the dictation engine.

use crate::bt;
use crate::config::Config;
use crate::engine;
use crate::history::HistoryItem;
use crate::lan;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};
use tauri::AppHandle;
use tokio::sync::mpsc::UnboundedSender;

pub struct Shared {
    pub app: AppHandle,
    pub cfg: Mutex<Config>,
    /// Newest first.
    pub history: Mutex<Vec<HistoryItem>>,
    pub engine_tx: UnboundedSender<engine::Msg>,
    pub lan: Mutex<Option<lan::LanHandle>>,
    /// Last LAN bridge startup failure, surfaced in settings.
    pub lan_error: Mutex<Option<String>>,
    pub bt: Mutex<Option<bt::BtHandle>>,
    /// Last Bluetooth bridge startup failure, surfaced in settings.
    pub bt_error: Mutex<Option<String>>,
    /// Set while TapSay is really shutting down (so "last window closed" does not).
    pub quitting: AtomicBool,
}

pub type SharedState<'a> = tauri::State<'a, Arc<Shared>>;
