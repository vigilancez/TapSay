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
//! Optional `clipboard` mode: backs up any previous clipboard plain text, screenshot images,
//! and copied/cut file paths (`CF_UNICODETEXT`, `CF_HDROP` + `Preferred DropEffect`, `PNG`,
//! `CF_DIB`/`CF_DIBV5`), writes the recognized text along with Windows privacy markers
//! (`ExcludeClipboardContentFromMonitorProcessing`, `CanIncludeInClipboardHistory = 0`,
//! `CanUploadToCloudClipboard = 0`), waits briefly for RDP clipboard redirection sync, sends
//! `Ctrl+V`, and restores the previous clipboard content after a short delay if the
//! clipboard has not been modified in the meantime.

use std::mem::size_of;
use std::ptr::null_mut;
use std::sync::Mutex;
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::{GlobalFree, HANDLE};
use windows_sys::Win32::System::DataExchange::{
    CloseClipboard, CountClipboardFormats, EmptyClipboard, GetClipboardData,
    GetClipboardSequenceNumber, IsClipboardFormatAvailable, OpenClipboard,
    RegisterClipboardFormatW, SetClipboardData,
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

/// Standard Win32 clipboard format for Device-Independent Bitmap (HGLOBAL).
const CF_DIB: u32 = 8;

/// Standard Win32 clipboard format for UTF-16LE NUL-terminated text.
const CF_UNICODETEXT: u32 = 13;

/// Standard Win32 clipboard format for Explorer file path list (`DROPFILES`, HGLOBAL).
const CF_HDROP: u32 = 15;

/// Standard Win32 clipboard format for BITMAPV5HEADER DIB (HGLOBAL).
const CF_DIBV5: u32 = 17;

/// Registered clipboard format distinguishing Copy (1) vs Cut/Move (2) for `CF_HDROP`.
const PREFERRED_DROPEFFECT_FORMAT_NAME: &str = "Preferred DropEffect";

/// Registered clipboard format used by modern screenshot/browser/chat apps for RGBA PNGs.
const PNG_FORMAT_NAME: &str = "PNG";
const PNG_MAGIC: &[u8] = b"\x89PNG\r\n\x1a\n";

/// Cap total memory cloned during a single clipboard backup (64 MB covers up to ~4K RGBA
/// screenshots while keeping huge Photoshop/design buffers from spiking RAM).
const MAX_CLIPBOARD_BACKUP_BYTES: usize = 64 * 1024 * 1024;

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

struct ClipboardBackup {
    /// Saved `(format_id, raw_hglobal_bytes)` entries (plain text and/or screenshot images).
    entries: Vec<(u32, Vec<u8>)>,
}

enum ClipboardSnapshot {
    /// Clipboard had zero formats before TapSay wrote to it.
    Empty,
    /// Clipboard held one or more supported formats we can faithfully restore.
    Captured(ClipboardBackup),
    /// Clipboard held formats we could not safely back up (e.g. >64 MB or opaque app-private).
    Unbackable,
}

/// Serializes clipboard backup/write/restore so back-to-back TapSay pastes inherit the user's
/// original pre-dictation clipboard instead of backing up TapSay's own transient text.
static PENDING_RESTORE: Mutex<Option<(u32, ClipboardSnapshot)>> = Mutex::new(None);

/// Outcome of a `type_text_checked` attempt.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TypeOutcome {
    /// Typing proceeded against the expected window; carries UTF-16 units sent.
    Inserted(usize),
    /// Foreground window changed away from `expected_hwnd` before or during typing.
    WindowSwitched { sent: usize },
}

fn text_to_utf16_bytes(text: &str) -> Vec<u8> {
    let wide: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
    let mut bytes = Vec::with_capacity(wide.len() * 2);
    for unit in wide {
        bytes.extend_from_slice(&unit.to_ne_bytes());
    }
    bytes
}

fn is_valid_dib(bytes: &[u8]) -> bool {
    if bytes.len() < 12 {
        return false;
    }
    let header_size = u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]) as usize;
    header_size >= 12 && header_size <= bytes.len()
}

fn is_valid_hdrop(bytes: &[u8]) -> bool {
    // DROPFILES header is 20 bytes (pFiles u32, pt POINT, fNC BOOL, fWide BOOL),
    // followed by a double-NUL-terminated path list.
    if bytes.len() < 22 {
        return false;
    }
    let p_files = u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]) as usize;
    p_files >= 20 && p_files < bytes.len()
}

unsafe fn register_format(name: &str) -> u32 {
    let name_w: Vec<u16> = name.encode_utf16().chain(std::iter::once(0)).collect();
    RegisterClipboardFormatW(name_w.as_ptr())
}

unsafe fn read_clipboard_bytes_locked(format: u32, max_bytes: usize) -> Option<Vec<u8>> {
    if format == 0 || max_bytes == 0 || IsClipboardFormatAvailable(format) == 0 {
        return None;
    }
    let h = GetClipboardData(format);
    if h.is_null() {
        return None;
    }
    let size = GlobalSize(h);
    if size == 0 || size > max_bytes {
        return None;
    }
    let ptr = GlobalLock(h) as *const u8;
    if ptr.is_null() {
        return None;
    }
    let bytes = std::slice::from_raw_parts(ptr, size).to_vec();
    GlobalUnlock(h);
    Some(bytes)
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

/// Captures plain text, file path lists (`CF_HDROP`), and/or screenshot image formats
/// currently on the clipboard (must be called while clipboard is open).
///
/// Order matters: lightweight `CF_UNICODETEXT`, `CF_HDROP`, and compressed `PNG` are
/// captured before uncompressed `CF_DIB`, so even a massive >64 MB uncompressed bitmap
/// still keeps its compressed `PNG` backup. Windows automatically synthesizes `CF_BITMAP` /
/// `CF_DIBV5` from `CF_DIB` (and vice versa), avoiding unsafe `GlobalLock` on GDI handles.
unsafe fn backup_clipboard_locked() -> ClipboardSnapshot {
    if CountClipboardFormats() == 0 {
        return ClipboardSnapshot::Empty;
    }

    let mut entries: Vec<(u32, Vec<u8>)> = Vec::new();
    let mut remaining = MAX_CLIPBOARD_BACKUP_BYTES;

    if let Some(text) = read_clipboard_text_locked() {
        let bytes = text_to_utf16_bytes(&text);
        if bytes.len() <= remaining {
            remaining -= bytes.len();
            entries.push((CF_UNICODETEXT, bytes));
        }
    }

    if let Some(hdrop_bytes) = read_clipboard_bytes_locked(CF_HDROP, remaining) {
        if is_valid_hdrop(&hdrop_bytes) {
            remaining -= hdrop_bytes.len();
            entries.push((CF_HDROP, hdrop_bytes));
            let fmt_effect = register_format(PREFERRED_DROPEFFECT_FORMAT_NAME);
            if let Some(effect_bytes) = read_clipboard_bytes_locked(fmt_effect, remaining.min(16)) {
                if effect_bytes.len() == 4 {
                    remaining -= effect_bytes.len();
                    entries.push((fmt_effect, effect_bytes));
                }
            }
        }
    }

    let fmt_png = register_format(PNG_FORMAT_NAME);
    if let Some(png_bytes) = read_clipboard_bytes_locked(fmt_png, remaining) {
        if png_bytes.starts_with(PNG_MAGIC) {
            remaining -= png_bytes.len();
            entries.push((fmt_png, png_bytes));
        }
    }

    let mut dib_saved = false;
    if let Some(dib_bytes) = read_clipboard_bytes_locked(CF_DIB, remaining) {
        if is_valid_dib(&dib_bytes) {
            remaining -= dib_bytes.len();
            entries.push((CF_DIB, dib_bytes));
            dib_saved = true;
        }
    }
    if !dib_saved {
        if let Some(dibv5_bytes) = read_clipboard_bytes_locked(CF_DIBV5, remaining) {
            if is_valid_dib(&dibv5_bytes) {
                entries.push((CF_DIBV5, dibv5_bytes));
            }
        }
    }

    if entries.is_empty() {
        ClipboardSnapshot::Unbackable
    } else {
        ClipboardSnapshot::Captured(ClipboardBackup { entries })
    }
}

unsafe fn write_privacy_markers_locked() {
    let zero_dword = 0u32.to_ne_bytes();
    for name in PRIVACY_FORMATS {
        let fmt = register_format(name);
        if fmt != 0 {
            let _ = set_clipboard_bytes(fmt, &zero_dword);
        }
    }
}

unsafe fn write_clipboard_stealth_locked(text: &str) -> bool {
    if EmptyClipboard() == 0 {
        return false;
    }
    let bytes = text_to_utf16_bytes(text);
    if !set_clipboard_bytes(CF_UNICODETEXT, &bytes) {
        return false;
    }
    write_privacy_markers_locked();
    true
}

unsafe fn restore_clipboard_locked(backup: &ClipboardBackup) -> bool {
    if EmptyClipboard() == 0 {
        return false;
    }
    let mut any_ok = false;
    for (fmt, bytes) in &backup.entries {
        if set_clipboard_bytes(*fmt, bytes) {
            any_ok = true;
        }
    }
    if any_ok {
        // Mark the restored snapshot so Win+V does not record a duplicate entry.
        write_privacy_markers_locked();
    }
    any_ok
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

/// Copies `text` to the clipboard with Win+V / cloud-sync privacy markers and cancels any
/// pending TapSay restore so the copied text stays available for manual pasting.
pub fn copy_stealth_text(text: &str) -> bool {
    let mut pending = PENDING_RESTORE.lock().unwrap_or_else(|e| e.into_inner());
    if !open_clipboard_retry() {
        crate::log::warn("OpenClipboard failed during stealth copy");
        return false;
    }
    let ok = unsafe {
        let wrote = write_clipboard_stealth_locked(text);
        CloseClipboard();
        wrote
    };
    if ok {
        *pending = None;
    }
    ok
}

/// Stealth clipboard paste: optionally backs up existing clipboard text, files, and
/// screenshots (or tracks an initially empty clipboard), writes `text` with Win+V/cloud-sync
/// exclusion markers (rolling back on write failure), waits briefly for RDP sync, sends
/// Ctrl+V, and asynchronously restores the previous clipboard state after `restore_delay_ms`
/// (0 = do not restore) if the clipboard wasn't touched in the meantime.
fn type_via_clipboard(text: &str, unit_count: usize, restore_delay_ms: u64) -> usize {
    let seq_after_write = {
        let mut pending = PENDING_RESTORE.lock().unwrap_or_else(|e| e.into_inner());
        if !open_clipboard_retry() {
            crate::log::warn("OpenClipboard failed");
            return 0;
        }
        let (prev_snapshot, write_ok) = unsafe {
            let seq_before = GetClipboardSequenceNumber();
            let prev = if restore_delay_ms > 0 {
                match pending.take() {
                    Some((pending_seq, snap)) if pending_seq == seq_before => snap,
                    _ => backup_clipboard_locked(),
                }
            } else {
                *pending = None;
                ClipboardSnapshot::Unbackable
            };
            let ok = write_clipboard_stealth_locked(text);
            if !ok {
                if let ClipboardSnapshot::Captured(ref backup) = prev {
                    let _ = restore_clipboard_locked(backup);
                }
            }
            CloseClipboard();
            (prev, ok)
        };
        if !write_ok {
            crate::log::warn("SetClipboardData failed");
            return 0;
        }
        let seq = unsafe { GetClipboardSequenceNumber() };
        if restore_delay_ms > 0
            && matches!(
                prev_snapshot,
                ClipboardSnapshot::Empty | ClipboardSnapshot::Captured(_)
            )
        {
            *pending = Some((seq, prev_snapshot));
        }
        seq
    };

    std::thread::sleep(CLIPBOARD_SYNC_DELAY);
    let pasted = send_ctrl_v();

    if restore_delay_ms > 0 {
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(restore_delay_ms));
            let mut pending = PENDING_RESTORE.lock().unwrap_or_else(|e| e.into_inner());
            let matches_pending = matches!(
                pending.as_ref(),
                Some((pending_seq, _)) if *pending_seq == seq_after_write
            );
            if !matches_pending {
                return;
            }
            if unsafe { GetClipboardSequenceNumber() } != seq_after_write {
                *pending = None;
                return;
            }
            if open_clipboard_retry() {
                unsafe {
                    if GetClipboardSequenceNumber() == seq_after_write {
                        if let Some((_, snap)) = pending.take() {
                            match snap {
                                ClipboardSnapshot::Empty => {
                                    let _ = EmptyClipboard();
                                }
                                ClipboardSnapshot::Captured(ref backup) => {
                                    let _ = restore_clipboard_locked(backup);
                                }
                                ClipboardSnapshot::Unbackable => {}
                            }
                        }
                    } else {
                        *pending = None;
                    }
                    CloseClipboard();
                }
            }
        });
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

fn window_changed(expected_hwnd: isize) -> bool {
    expected_hwnd != 0 && unsafe { GetForegroundWindow() as isize } != expected_hwnd
}

/// Types `text` into the currently focused window without locking a specific target window.
/// Blocking; call off the UI thread. Returns the number of UTF-16 units successfully injected.
pub fn type_text(
    text: &str,
    richedit_direct_insert: bool,
    use_clipboard: bool,
    clipboard_restore_delay_ms: u64,
) -> usize {
    match type_text_checked(
        text,
        richedit_direct_insert,
        use_clipboard,
        clipboard_restore_delay_ms,
        0,
    ) {
        TypeOutcome::Inserted(n) | TypeOutcome::WindowSwitched { sent: n } => n,
    }
}

/// Types `text` into the focused window while enforcing that `expected_hwnd` (when non-zero)
/// remains the foreground window before pasting and throughout `SendInput` typing.
pub fn type_text_checked(
    text: &str,
    richedit_direct_insert: bool,
    use_clipboard: bool,
    clipboard_restore_delay_ms: u64,
    expected_hwnd: isize,
) -> TypeOutcome {
    if window_changed(expected_hwnd) {
        return TypeOutcome::WindowSwitched { sent: 0 };
    }
    wait_modifiers_released(Duration::from_millis(1500));
    if window_changed(expected_hwnd) {
        return TypeOutcome::WindowSwitched { sent: 0 };
    }
    let units: Vec<u16> = text.encode_utf16().collect();
    if use_clipboard {
        return TypeOutcome::Inserted(type_via_clipboard(
            text,
            units.len(),
            clipboard_restore_delay_ms,
        ));
    }
    if richedit_direct_insert && try_richedit_replacesel(text) {
        return TypeOutcome::Inserted(units.len());
    }
    let mut sent_total = 0usize;
    let mut i = 0;
    while i < units.len() {
        if window_changed(expected_hwnd) {
            crate::log::warn(&format!(
                "foreground window switched mid-typing after {sent_total}/{} utf-16 units",
                units.len()
            ));
            return TypeOutcome::WindowSwitched { sent: sent_total };
        }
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
    TypeOutcome::Inserted(sent_total)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dib_validation_checks_header_size_and_bounds() {
        // Valid 40-byte BITMAPINFOHEADER + 4 bytes of pixel data
        let mut valid_dib = vec![0u8; 44];
        valid_dib[..4].copy_from_slice(&40u32.to_le_bytes());
        assert!(is_valid_dib(&valid_dib));

        // Valid 124-byte BITMAPV5HEADER
        let mut valid_v5 = vec![0u8; 128];
        valid_v5[..4].copy_from_slice(&124u32.to_le_bytes());
        assert!(is_valid_dib(&valid_v5));

        // Header claims 40 bytes but buffer only has 20
        let mut truncated = vec![0u8; 20];
        truncated[..4].copy_from_slice(&40u32.to_le_bytes());
        assert!(!is_valid_dib(&truncated));

        // Header size < 12 or empty buffer
        assert!(!is_valid_dib(&[]));
        assert!(!is_valid_dib(&[4, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]));
    }

    #[test]
    fn utf16_bytes_include_nul_terminator_and_preserve_surrogates() {
        let bytes = text_to_utf16_bytes("你好🎙");
        let units: Vec<u16> = bytes
            .chunks_exact(2)
            .map(|c| u16::from_ne_bytes([c[0], c[1]]))
            .collect();
        assert_eq!(units.last(), Some(&0));
        assert_eq!(String::from_utf16(&units[..units.len() - 1]).unwrap(), "你好🎙");
    }

    #[test]
    fn hdrop_validation_checks_dropfiles_header_and_offset() {
        let mut valid = vec![0u8; 20];
        valid[..4].copy_from_slice(&20u32.to_le_bytes()); // pFiles = 20
        valid[16..20].copy_from_slice(&1u32.to_le_bytes()); // fWide = 1
        for u in "C:\\a.txt\0\0".encode_utf16() {
            valid.extend_from_slice(&u.to_le_bytes());
        }
        assert!(is_valid_hdrop(&valid));

        // Offset < 20 (invalid DROPFILES header)
        let mut bad_offset = valid.clone();
        bad_offset[..4].copy_from_slice(&12u32.to_le_bytes());
        assert!(!is_valid_hdrop(&bad_offset));

        // Offset past end of buffer
        let mut oob = vec![0u8; 24];
        oob[..4].copy_from_slice(&32u32.to_le_bytes());
        assert!(!is_valid_hdrop(&oob));
    }
}
