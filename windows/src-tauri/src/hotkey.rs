//! Global trigger key via a low-level keyboard hook (WH_KEYBOARD_LL).
//!
//! The configured trigger key is swallowed so other apps never see it (e.g. Right Alt
//! won't activate menu bars). Esc is swallowed only while a recording is active
//! (used as "cancel"). Injected events (our own SendInput) are always ignored.

use std::cell::Cell;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::OnceLock;
use tokio::sync::mpsc::UnboundedSender;
use windows_sys::Win32::Foundation::{CloseHandle, HWND, LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Threading::{
    OpenProcess, QueryFullProcessImageNameW, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows_sys::Win32::UI::Accessibility::{SetWinEventHook, HWINEVENTHOOK};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, DispatchMessageW, GetClassNameW, GetMessageW, GetWindowThreadProcessId,
    KillTimer, SetTimer, SetWindowsHookExW, TranslateMessage, UnhookWindowsHookEx,
    EVENT_SYSTEM_FOREGROUND, HHOOK, KBDLLHOOKSTRUCT, LLKHF_INJECTED, MSG, WH_KEYBOARD_LL,
    WINEVENT_OUTOFCONTEXT, WINEVENT_SKIPOWNPROCESS, WM_KEYDOWN, WM_KEYUP, WM_SYSKEYDOWN,
    WM_SYSKEYUP, WM_TIMER,
};

use crate::engine::{HotkeyEvent, Msg};

const VK_ESCAPE: u32 = 0x1B;

static HOTKEY_VK: AtomicU32 = AtomicU32::new(0xA5);
static HOTKEY_HELD: AtomicBool = AtomicBool::new(false);
static AI_HOTKEY_VK: AtomicU32 = AtomicU32::new(0);
static AI_HOTKEY_HELD: AtomicBool = AtomicBool::new(false);
static RDP_COMPAT_ENABLED: AtomicBool = AtomicBool::new(false);
/// Set by the engine while recording so Esc gets swallowed.
pub static CAPTURE_ESC: AtomicBool = AtomicBool::new(false);
/// Capture mode: 0 = off, 1 = primary hotkey, 2 = AI polish hotkey.
static CAPTURE_MODE: AtomicU32 = AtomicU32::new(0);
/// Temporarily lets all keys pass through to the settings window while it captures a new hotkey.
static SUSPEND_FOR_CAPTURE: AtomicBool = AtomicBool::new(false);
static SENDER: OnceLock<UnboundedSender<Msg>> = OnceLock::new();

pub fn set_hotkey(vk: u32) {
    HOTKEY_VK.store(vk, Ordering::SeqCst);
    HOTKEY_HELD.store(false, Ordering::SeqCst);
}

pub fn set_ai_hotkey(vk: u32) {
    AI_HOTKEY_VK.store(vk, Ordering::SeqCst);
    AI_HOTKEY_HELD.store(false, Ordering::SeqCst);
}

pub fn set_rdp_compat(enabled: bool) {
    RDP_COMPAT_ENABLED.store(enabled, Ordering::SeqCst);
}

pub fn set_capture_suspended(suspended: bool) {
    SUSPEND_FOR_CAPTURE.store(suspended, Ordering::SeqCst);
    if suspended {
        HOTKEY_HELD.store(false, Ordering::SeqCst);
        AI_HOTKEY_HELD.store(false, Ordering::SeqCst);
    }
}

pub fn begin_capture(ai_target: bool) {
    set_capture_suspended(true);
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
        if SUSPEND_FOR_CAPTURE.load(Ordering::Relaxed) {
            return CallNextHookEx(std::ptr::null_mut(), code, wparam, lparam);
        }
        let kb = &*(lparam as *const KBDLLHOOKSTRUCT);
        let msg = wparam as u32;
        let down = msg == WM_KEYDOWN || msg == WM_SYSKEYDOWN;
        let up = msg == WM_KEYUP || msg == WM_SYSKEYUP;
        let vk = kb.vkCode;

        // While actively capturing a new shortcut, accept any keydown (including keys
        // remapped by keyboard drivers, PowerToys, or RDP) since TapSay is not typing.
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

        // Injected keystrokes are ignored so our own SendInput typing can never retrigger
        // a session. Debug builds accept them, which lets the shortcut be exercised by
        // automation.
        let injected = kb.flags & LLKHF_INJECTED != 0;
        if !injected || cfg!(debug_assertions) {
            let primary_vk = HOTKEY_VK.load(Ordering::Relaxed);
            if primary_vk != 0 && vk == primary_vk && (down || up) {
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

thread_local! {
    static REHOOK_TIMER: Cell<usize> = const { Cell::new(0) };
    static PENDING_FIRST: Cell<u8> = const { Cell::new(0) };
    static PENDING_SECOND: Cell<u8> = const { Cell::new(0) };
}

const REMOTE_WINDOW_CLASSES: &[&str] = &[
    "TscShellContainerClass",
    "RAIL_WINDOW",
    "VMUIFrame",
    "MKSEmbedded",
];

const REMOTE_PROCESS_NAMES: &[&str] = &[
    // Microsoft RDP / Virtual Desktop / Hyper-V
    "mstsc.exe",
    "msrdc.exe",
    "windowsapp.exe",
    "vmconnect.exe",
    // Multi-protocol RDP managers
    "mremoteng.exe",
    "royalts.exe",
    "remotedesktopmanager.exe",
    "remotedesktopmanager64.exe",
    "remotedesktopmanagerfree.exe",
    "mobaxterm.exe",
    "mobaxterm_personal.exe",
    "mobaxterm_professional.exe",
    "1remote.exe",
    "premote.exe",
    "finalshell.exe",
    // Virtual machines
    "vmware.exe",
    "vmware-vmrc.exe",
    "vmplayer.exe",
    "virtualboxvm.exe",
    "qemu-system-x86_64.exe",
    "qemu-system-aarch64.exe",
    // Remote control & streaming
    "todesk.exe",
    "sunloginclient.exe",
    "rustdesk.exe",
    "anydesk.exe",
    "teamviewer.exe",
    "parsec.exe",
    "parsecd.exe",
    "moonlight.exe",
    "vncviewer.exe",
    "tvnviewer.exe",
    "nxplayer.exe",
    "wfica32.exe",
];

unsafe fn is_remote_or_vm_window(hwnd: HWND) -> bool {
    let mut cls = [0u16; 128];
    let cls_len = GetClassNameW(hwnd, cls.as_mut_ptr(), cls.len() as i32);
    if cls_len > 0 {
        let name = String::from_utf16_lossy(&cls[..cls_len as usize]);
        if REMOTE_WINDOW_CLASSES.iter().any(|&c| c == name) {
            return true;
        }
    }

    let mut pid: u32 = 0;
    GetWindowThreadProcessId(hwnd, &mut pid);
    if pid == 0 {
        return false;
    }

    let proc = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
    if proc.is_null() {
        return false;
    }

    let mut path_buf = [0u16; 512];
    let mut len = path_buf.len() as u32;
    let ok = QueryFullProcessImageNameW(proc, 0, path_buf.as_mut_ptr(), &mut len);
    CloseHandle(proc);
    if ok == 0 || len == 0 {
        return false;
    }

    let full = String::from_utf16_lossy(&path_buf[..len as usize]);
    let exe = full
        .rsplit(['\\', '/'])
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    REMOTE_PROCESS_NAMES.iter().any(|&p| p == exe)
}

unsafe extern "system" fn win_event_proc(
    _hook: HWINEVENTHOOK,
    _event: u32,
    hwnd: HWND,
    _id_object: i32,
    _id_child: i32,
    _event_thread: u32,
    _event_time: u32,
) {
    if hwnd.is_null() || !RDP_COMPAT_ENABLED.load(Ordering::Relaxed) {
        return;
    }
    if !is_remote_or_vm_window(hwnd) {
        return;
    }
    // Schedule two re-top passes (~200ms & ~800ms after foreground change) to land after
    // RDP / remote clients install their own focus hook or finish fullscreen transition.
    PENDING_FIRST.with(|c| c.set(1));
    PENDING_SECOND.with(|c| c.set(4));
    REHOOK_TIMER.with(|t| {
        if t.get() == 0 {
            let id = SetTimer(std::ptr::null_mut(), 0, 200, None);
            t.set(id);
        }
    });
}

/// Installs the hook on a dedicated thread with its own message loop.
///
/// Remote desktop / VM clients (mstsc, msrdc, VMware, ToDesk, etc.) install their own
/// WH_KEYBOARD_LL hook when they gain focus, pushing themselves to the front of Windows'
/// LIFO hook chain and swallowing our trigger key. When `rdp_hotkey_compat` is enabled,
/// we subscribe to `EVENT_SYSTEM_FOREGROUND` via `SetWinEventHook` (zero idle polling)
/// and spin up a short-lived timer only on foreground switches to seamlessly re-install
/// our hook (new hook installed before unhooking the old one so there is zero gap).
pub fn start(
    initial_vk: u32,
    initial_ai_vk: u32,
    initial_rdp_compat: bool,
    tx: UnboundedSender<Msg>,
) {
    set_hotkey(initial_vk);
    set_ai_hotkey(initial_ai_vk);
    set_rdp_compat(initial_rdp_compat);
    let _ = SENDER.set(tx);
    std::thread::Builder::new()
        .name("kbd-hook".into())
        .spawn(|| unsafe {
            let hmod = GetModuleHandleW(std::ptr::null());
            let mut hook: HHOOK = SetWindowsHookExW(WH_KEYBOARD_LL, Some(hook_proc), hmod, 0);
            if hook.is_null() {
                crate::log::error("SetWindowsHookExW failed");
                return;
            }
            crate::log::info("keyboard hook installed");

            let fg_hook = SetWinEventHook(
                EVENT_SYSTEM_FOREGROUND,
                EVENT_SYSTEM_FOREGROUND,
                std::ptr::null_mut(),
                Some(win_event_proc),
                0,
                0,
                WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
            );
            if fg_hook.is_null() {
                crate::log::warn("SetWinEventHook(EVENT_SYSTEM_FOREGROUND) failed");
            }

            let reinstall = |current: &mut HHOOK| {
                let fresh = SetWindowsHookExW(WH_KEYBOARD_LL, Some(hook_proc), hmod, 0);
                if fresh.is_null() {
                    crate::log::error("SetWindowsHookExW re-top failed; keeping previous hook");
                    return;
                }
                UnhookWindowsHookEx(*current);
                *current = fresh;
            };

            let stop_timer = || {
                REHOOK_TIMER.with(|t| {
                    let id = t.replace(0);
                    if id != 0 {
                        KillTimer(std::ptr::null_mut(), id);
                    }
                });
            };

            let mut msg: MSG = std::mem::zeroed();
            while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
                if msg.message == WM_TIMER {
                    if !RDP_COMPAT_ENABLED.load(Ordering::Relaxed) {
                        PENDING_FIRST.with(|c| c.set(0));
                        PENDING_SECOND.with(|c| c.set(0));
                        stop_timer();
                        continue;
                    }

                    let busy = HOTKEY_HELD.load(Ordering::Relaxed)
                        || AI_HOTKEY_HELD.load(Ordering::Relaxed)
                        || CAPTURE_ESC.load(Ordering::Relaxed)
                        || CAPTURE_MODE.load(Ordering::Relaxed) != 0;

                    if !busy {
                        let mut first = PENDING_FIRST.with(|c| c.get());
                        let mut second = PENDING_SECOND.with(|c| c.get());
                        if first > 0 {
                            first -= 1;
                            PENDING_FIRST.with(|c| c.set(first));
                            if first == 0 {
                                reinstall(&mut hook);
                            }
                        }
                        if second > 0 {
                            second -= 1;
                            PENDING_SECOND.with(|c| c.set(second));
                            if second == 0 {
                                reinstall(&mut hook);
                            }
                        }
                        if first == 0 && second == 0 {
                            stop_timer();
                        }
                    }
                    continue;
                }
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
