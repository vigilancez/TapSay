//! Global trigger key via a low-level keyboard hook (WH_KEYBOARD_LL).
//!
//! The configured trigger key is swallowed so other apps never see it (e.g. Right Alt
//! won't activate menu bars). Esc is swallowed only while a recording is active
//! (used as "cancel"). Injected events (our own SendInput) are always ignored.

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::OnceLock;
use tokio::sync::mpsc::UnboundedSender;
use windows_sys::Win32::Foundation::{LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, DispatchMessageW, GetMessageW, SetWindowsHookExW, TranslateMessage,
    KBDLLHOOKSTRUCT, LLKHF_INJECTED, MSG, WH_KEYBOARD_LL, WM_KEYDOWN, WM_KEYUP, WM_SYSKEYDOWN,
    WM_SYSKEYUP,
};

use crate::engine::{HotkeyEvent, Msg};

const VK_ESCAPE: u32 = 0x1B;

static HOTKEY_VK: AtomicU32 = AtomicU32::new(0xA5);
static HOTKEY_HELD: AtomicBool = AtomicBool::new(false);
static AI_HOTKEY_VK: AtomicU32 = AtomicU32::new(0);
static AI_HOTKEY_HELD: AtomicBool = AtomicBool::new(false);
/// Set by the engine while recording so Esc gets swallowed.
pub static CAPTURE_ESC: AtomicBool = AtomicBool::new(false);
/// Capture mode: 0 = off, 1 = primary hotkey, 2 = AI polish hotkey.
static CAPTURE_MODE: AtomicU32 = AtomicU32::new(0);
static SENDER: OnceLock<UnboundedSender<Msg>> = OnceLock::new();

pub fn set_hotkey(vk: u32) {
    HOTKEY_VK.store(vk, Ordering::SeqCst);
    HOTKEY_HELD.store(false, Ordering::SeqCst);
}

pub fn set_ai_hotkey(vk: u32) {
    AI_HOTKEY_VK.store(vk, Ordering::SeqCst);
    AI_HOTKEY_HELD.store(false, Ordering::SeqCst);
}

pub fn begin_capture(ai_target: bool) {
    CAPTURE_MODE.store(if ai_target { 2 } else { 1 }, Ordering::SeqCst);
    crate::log::info(if ai_target {
        "ai hotkey capture armed"
    } else {
        "hotkey capture armed"
    });
}

fn send(msg: Msg) {
    if let Some(tx) = SENDER.get() {
        let _ = tx.send(msg);
    }
}

unsafe extern "system" fn hook_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code >= 0 {
        let kb = &*(lparam as *const KBDLLHOOKSTRUCT);
        // Injected keystrokes are ignored so our own SendInput typing can never retrigger
        // a session. Debug builds accept them, which lets the shortcut be exercised by
        // automation.
        let injected = kb.flags & LLKHF_INJECTED != 0;
        if !injected || cfg!(debug_assertions) {
            let msg = wparam as u32;
            let down = msg == WM_KEYDOWN || msg == WM_SYSKEYDOWN;
            let up = msg == WM_KEYUP || msg == WM_SYSKEYUP;
            let vk = kb.vkCode;

            let capture_mode = CAPTURE_MODE.load(Ordering::Relaxed);
            if capture_mode != 0 {
                if down {
                    CAPTURE_MODE.store(0, Ordering::SeqCst);
                    let captured = if vk == VK_ESCAPE { 0 } else { vk };
                    if capture_mode == 2 {
                        send(Msg::Hotkey(HotkeyEvent::CapturedAi(captured)));
                    } else {
                        send(Msg::Hotkey(HotkeyEvent::Captured(captured)));
                    }
                }
                return 1;
            }

            if vk == HOTKEY_VK.load(Ordering::Relaxed) && (down || up) {
                if down {
                    // filter auto-repeat
                    if !HOTKEY_HELD.swap(true, Ordering::SeqCst) {
                        send(Msg::Hotkey(HotkeyEvent::Down));
                    }
                } else {
                    HOTKEY_HELD.store(false, Ordering::SeqCst);
                    send(Msg::Hotkey(HotkeyEvent::Up));
                }
                return 1; // swallow
            }
            let ai_vk = AI_HOTKEY_VK.load(Ordering::Relaxed);
            if ai_vk != 0 && vk == ai_vk && (down || up) {
                if down {
                    if !AI_HOTKEY_HELD.swap(true, Ordering::SeqCst) {
                        send(Msg::Hotkey(HotkeyEvent::AiDown));
                    }
                } else {
                    AI_HOTKEY_HELD.store(false, Ordering::SeqCst);
                    send(Msg::Hotkey(HotkeyEvent::AiUp));
                }
                return 1; // swallow
            }
            if vk == VK_ESCAPE && CAPTURE_ESC.load(Ordering::Relaxed) {
                if down {
                    send(Msg::Hotkey(HotkeyEvent::Escape));
                }
                return 1;
            }
        }
    }
    CallNextHookEx(std::ptr::null_mut(), code, wparam, lparam)
}

/// Installs the hook on a dedicated thread with its own message loop.
pub fn start(initial_vk: u32, initial_ai_vk: u32, tx: UnboundedSender<Msg>) {
    set_hotkey(initial_vk);
    set_ai_hotkey(initial_ai_vk);
    let _ = SENDER.set(tx);
    std::thread::Builder::new()
        .name("kbd-hook".into())
        .spawn(|| unsafe {
            let hmod = GetModuleHandleW(std::ptr::null());
            let hook = SetWindowsHookExW(WH_KEYBOARD_LL, Some(hook_proc), hmod, 0);
            if hook.is_null() {
                crate::log::error("SetWindowsHookExW failed");
                return;
            }
            crate::log::info("keyboard hook installed");
            let mut msg: MSG = std::mem::zeroed();
            while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        })
        .expect("spawn hook thread");
}

/// Human-readable names for the selectable trigger keys (shown in settings).
pub const KEY_CHOICES: &[(u32, &str)] = &[
    (0xA5, "右 Alt"),
    (0xA3, "右 Ctrl"),
    (0xA2, "左 Ctrl"),
    (0xA4, "左 Alt"),
    (0xA0, "左 Shift"),
    (0xA1, "右 Shift"),
    (0x14, "Caps Lock"),
    (0x5D, "菜单键 (Apps)"),
    (0x13, "Pause"),
    (0x91, "Scroll Lock"),
    (0x2D, "Insert"),
    (0x24, "Home"),
    (0x21, "Page Up"),
    (0x22, "Page Down"),
    (0x0D, "Enter"),
    (0x09, "Tab"),
    (0x20, "空格"),
    (0xC0, "` ~"),
    (0x70, "F1"),
    (0x71, "F2"),
    (0x72, "F3"),
    (0x73, "F4"),
    (0x74, "F5"),
    (0x75, "F6"),
    (0x76, "F7"),
    (0x77, "F8"),
    (0x78, "F9"),
    (0x79, "F10"),
    (0x7A, "F11"),
    (0x7B, "F12"),
];

pub fn key_name(vk: u32) -> String {
    if let Some((_, name)) = KEY_CHOICES.iter().find(|(v, _)| *v == vk) {
        return (*name).to_string();
    }
    // Letters, digits and anything else we can describe generically.
    let label = match vk {
        0x30..=0x39 => Some(((b'0' + (vk - 0x30) as u8) as char).to_string()),
        0x41..=0x5A => Some(((b'A' + (vk - 0x41) as u8) as char).to_string()),
        0x60..=0x69 => Some(format!("小键盘 {}", vk - 0x60)),
        _ => None,
    };
    label.unwrap_or_else(|| format!("VK {vk:#04X}"))
}
