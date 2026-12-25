//! Text output via simulated keystrokes (SendInput + KEYEVENTF_UNICODE) or optional
//! stealth clipboard paste (Ctrl+V with backup/restore and Win+V history suppression).
//!
//! Default mode (`sendinput`): each UTF-16 code unit is sent as a VK_PACKET key down/up
//! pair, so any character (Chinese, emoji, ...) is typed directly without going through
//! the active IME and WITHOUT touching the clipboard.
//!
//! Exception for Windows 11 Notepad (`RichEditD2DPT`) in `sendinput` mode: under an
//! English keyboard layout, RichEdit fails font fallback for `WM_CHAR` CJK characters
//! injected via `SendInput` and renders them as tofu boxes. For Notepad's document edit
//! control, we send the standard Win32 `EM_REPLACESEL` message directly (no clipboard,
//! no IME switch/flicker, instant, undoable with Ctrl+Z), falling back to `SendInput`
//! for non-body controls like Find.
//!
//! Optional `clipboard` mode: backs up any previous clipboard text, writes the recognized
//! text along with Windows privacy markers (`ExcludeClipboardContentFromMonitorProcessing`,
//! `CanIncludeInClipboardHistory = 0`, `CanUploadToCloudClipboard = 0`), waits briefly for
//! RDP clipboard redirection sync, sends `Ctrl+V`, and restores the previous clipboard text
//! after a short delay if the clipboard has not been modified in the meantime.

use std::mem::size_of;
use std::ptr::null_mut;
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::{GlobalFree, HANDLE};
use windows_sys::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, GetClipboardData, GetClipboardSequenceNumber,
    IsClipboardFormatAvailable, OpenClipboard, RegisterClipboardFormatW, SetClipboardData,
};
use windows_sys::Win32::System::Memory::{
    GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock, GMEM_MOVEABLE,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, MapVirtualKeyW, SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT,
    KEYEVENTF_KEYUP, KEYEVENTF_UNICODE, MAPVK_VK_TO_VSC, VK_CONTROL, VK_LWIN, VK_MENU, VK_RWIN,
    VK_SHIFT,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GetClassNameW, GetForegroundWindow, GetGUIThreadInfo, GetWindowThreadProcessId,
    SendMessageTimeoutW, GUITHREADINFO, SMTO_ABORTIFHUNG,
};

/// Short pause between characters. Sending one character per SendInput call with a tiny
/// gap prevents WinUI 3 / Electron / Java apps from dropping or overwriting queued events.
const CHAR_PAUSE: Duration = Duration::from_millis(2);

/// Standard Win32 Edit/RichEdit message (< WM_USER, auto-marshaled cross-process).
const EM_REPLACESEL: u32 = 0x00C2;

/// Standard Win32 clipboard format for UTF-16LE NUL-terminated text.
const CF_UNICODETEXT: u32 = 13;

/// Virtual-key code for 'V'.
const VK_V: u16 = 0x56;

/// Delay between writing clipboard and pressing Ctrl+V so RDP clipboard redirection
/// (`CLIPRDR`) has time to synchronize to the remote session.
const CLIPBOARD_SYNC_DELAY: Duration = Duration::from_millis(120);

/// Windows clipboard formats that keep transient programmatic writes out of Win+V
/// clipboard history, cloud sync, and clipboard monitors.
const PRIVACY_FORMATS: &[&str] = &[
    "ExcludeClipboardContentFromMonitorProcessing",
    "CanIncludeInClipboardHistory",
    "CanUploadToCloudClipboard",
];

fn modifiers_down() -> bool {
    [VK_SHIFT, VK_CONTROL, VK_MENU, VK_LWIN, VK_RWIN]
        .iter()
        .any(|&vk| unsafe { (GetAsyncKeyState(vk as i32) as u16 & 0x8000) != 0 })
}

/// Waits (up to `timeout`) until the user has released all modifier keys, otherwise
/// typed characters could be interpreted as shortcuts (Ctrl+V, Alt+F4 ...).
fn wait_modifiers_released(timeout: Duration) {
    let start = Instant::now();
    while modifiers_down() && start.elapsed() < timeout {
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Inserts text directly into a focused Windows 11 `RichEditD2DPT` control (such as
/// modern Notepad) via `EM_REPLACESEL`. Avoids the EN-US tofu-box rendering bug and any
/// keyboard-layout flicker without touching the clipboard or opening process handles.
fn try_richedit_replacesel(text: &str) -> bool {
    unsafe {
        let fg = GetForegroundWindow();
        if fg.is_null() {
            return false;
        }
        let tid = GetWindowThreadProcessId(fg, null_mut());
        if tid == 0 {
            return false;
        }
        let mut gui: GUITHREADINFO = std::mem::zeroed();
        gui.cbSize = size_of::<GUITHREADINFO>() as u32;
        if GetGUIThreadInfo(tid, &mut gui) == 0 || gui.hwndFocus.is_null() {
            return false;
        }

        let mut cls = [0u16; 64];
        let n = GetClassNameW(gui.hwndFocus, cls.as_mut_ptr(), cls.len() as i32);
        if n <= 0 {
            return false;
        }
        let class_name = String::from_utf16_lossy(&cls[..n as usize]);
        if class_name != "RichEditD2DPT" {
            return false;
        }

        let wide: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
        let mut result: usize = 0;
        let ok = SendMessageTimeoutW(
            gui.hwndFocus,
            EM_REPLACESEL,
            1, // fCanUndo = TRUE
            wide.as_ptr() as isize,
            SMTO_ABORTIFHUNG,
            1000,
            &mut result,
        );
        if ok != 0 {
            crate::log::info(&format!(
                "RichEditD2DPT EM_REPLACESEL inserted {} utf-16 units",
                wide.len() - 1
            ));
            true
        } else {
            crate::log::warn("RichEditD2DPT EM_REPLACESEL failed, falling back to SendInput");
            false
        }
    }
}

fn open_clipboard_retry() -> bool {
    for _ in 0..6 {
        if unsafe { OpenClipboard(null_mut()) } != 0 {
            return true;
        }
        std::thread::sleep(Duration::from_millis(15));
    }
    false
}

unsafe fn set_clipboard_bytes(format: u32, data: &[u8]) -> bool {
    let hmem = GlobalAlloc(GMEM_MOVEABLE, data.len());
    if hmem.is_null() {
        return false;
    }
    let ptr = GlobalLock(hmem) as *mut u8;
    if ptr.is_null() {
        GlobalFree(hmem);
        return false;
    }
    std::ptr::copy_nonoverlapping(data.as_ptr(), ptr, data.len());
    GlobalUnlock(hmem);
    if SetClipboardData(format, hmem as HANDLE).is_null() {
        GlobalFree(hmem);
        return false;
    }
    true
}

unsafe fn read_clipboard_text_locked() -> Option<String> {
    if IsClipboardFormatAvailable(CF_UNICODETEXT) == 0 {
        return None;
    }
    let h = GetClipboardData(CF_UNICODETEXT);
    if h.is_null() {
        return None;
    }
    let max_units = GlobalSize(h) / 2;
    if max_units == 0 {
        return None;
    }
    let ptr = GlobalLock(h) as *const u16;
    if ptr.is_null() {
        return None;
    }
    let slice = std::slice::from_raw_parts(ptr, max_units);
    let len = slice.iter().position(|&c| c == 0).unwrap_or(slice.len());
    let text = String::from_utf16_lossy(&slice[..len]);
    GlobalUnlock(h);
    Some(text)
}

unsafe fn write_clipboard_stealth_locked(text: &str) -> bool {
    if EmptyClipboard() == 0 {
        return false;
    }
    let wide: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
    let bytes = std::slice::from_raw_parts(wide.as_ptr() as *const u8, wide.len() * 2);
    if !set_clipboard_bytes(CF_UNICODETEXT, bytes) {
        return false;
    }
    let zero_dword = 0u32.to_ne_bytes();
    for name in PRIVACY_FORMATS {
        let name_w: Vec<u16> = name.encode_utf16().chain(std::iter::once(0)).collect();
        let fmt = RegisterClipboardFormatW(name_w.as_ptr());
        if fmt != 0 {
            let _ = set_clipboard_bytes(fmt, &zero_dword);
        }
    }
    true
}

fn vk_input(vk: u16, up: bool) -> INPUT {
    let scan = unsafe { MapVirtualKeyW(vk as u32, MAPVK_VK_TO_VSC) as u16 };
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: vk,
                wScan: scan,
                dwFlags: if up { KEYEVENTF_KEYUP } else { 0 },
                time: 0,
                dwExtraInfo: 0,
            },
        },
    }
}

fn send_ctrl_v() -> bool {
    let inputs = [
        vk_input(VK_CONTROL, false),
        vk_input(VK_V, false),
        vk_input(VK_V, true),
        vk_input(VK_CONTROL, true),
    ];
    let sent = unsafe {
        SendInput(
            inputs.len() as u32,
            inputs.as_ptr(),
            size_of::<INPUT>() as i32,
        )
    } as usize;
    sent == inputs.len()
}

/// Stealth clipboard paste: optionally backs up existing clipboard text, writes `text` with
/// Win+V/cloud-sync exclusion markers, waits briefly for RDP sync, sends Ctrl+V,
/// and asynchronously restores the previous text after `restore_delay_ms` (0 = do not restore)
/// if the clipboard wasn't touched in the meantime.
fn type_via_clipboard(text: &str, unit_count: usize, restore_delay_ms: u64) -> usize {
    if !open_clipboard_retry() {
        crate::log::warn("OpenClipboard failed");
        return 0;
    }
    let (prev_text, write_ok) = unsafe {
        let prev = if restore_delay_ms > 0 {
            read_clipboard_text_locked()
        } else {
            None
        };
        let ok = write_clipboard_stealth_locked(text);
        CloseClipboard();
        (prev, ok)
    };
    if !write_ok {
        crate::log::warn("SetClipboardData failed");
        return 0;
    }
    let seq_after_write = unsafe { GetClipboardSequenceNumber() };

    std::thread::sleep(CLIPBOARD_SYNC_DELAY);
    let pasted = send_ctrl_v();

    if restore_delay_ms > 0 {
        if let Some(old_text) = prev_text {
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(restore_delay_ms));
                if unsafe { GetClipboardSequenceNumber() } != seq_after_write {
                    return;
                }
                if open_clipboard_retry() {
                    unsafe {
                        if GetClipboardSequenceNumber() == seq_after_write {
                            let _ = write_clipboard_stealth_locked(&old_text);
                        }
                        CloseClipboard();
                    }
                }
            });
        }
    }

    if pasted {
        unit_count
    } else {
        crate::log::warn("Ctrl+V SendInput was blocked (target window may be elevated)");
        0
    }
}

fn key(unit: u16, up: bool) -> INPUT {
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: 0,
                wScan: unit,
                dwFlags: KEYEVENTF_UNICODE | if up { KEYEVENTF_KEYUP } else { 0 },
                time: 0,
                dwExtraInfo: 0,
            },
        },
    }
}

/// Types `text` into the currently focused window. Blocking; call off the UI thread.
/// Returns the number of UTF-16 units successfully injected.
pub fn type_text(
    text: &str,
    richedit_direct_insert: bool,
    use_clipboard: bool,
    clipboard_restore_delay_ms: u64,
) -> usize {
    wait_modifiers_released(Duration::from_millis(1500));
    let units: Vec<u16> = text.encode_utf16().collect();
    if use_clipboard {
        return type_via_clipboard(text, units.len(), clipboard_restore_delay_ms);
    }
    if richedit_direct_insert && try_richedit_replacesel(text) {
        return units.len();
    }
    let mut sent_total = 0usize;
    let mut i = 0;
    while i < units.len() {
        // Send one Unicode scalar value per call (keep UTF-16 surrogate pairs together).
        let end = if i + 1 < units.len() && (0xD800..0xDC00).contains(&units[i]) {
            i + 2
        } else {
            i + 1
        };
        let mut inputs = Vec::with_capacity((end - i) * 2);
        for &u in &units[i..end] {
            inputs.push(key(u, false));
            inputs.push(key(u, true));
        }
        let sent = unsafe {
            SendInput(
                inputs.len() as u32,
                inputs.as_ptr(),
                size_of::<INPUT>() as i32,
            )
        } as usize;
        sent_total += sent / 2;
        if sent < inputs.len() {
            crate::log::warn(&format!(
                "SendInput blocked after {sent}/{} events (target window may be elevated)",
                inputs.len()
            ));
            break;
        }
        i = end;
        if i < units.len() {
            std::thread::sleep(CHAR_PAUSE);
        }
    }
    sent_total
}
