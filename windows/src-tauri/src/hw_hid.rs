//! Native Win32 USB Vendor HID driver for TapSay Deck (RP2040-Zero).
//!
//! Zero external crate dependencies: talks directly to `hid.dll`, `setupapi.dll`, and
//! `kernel32.dll` using standard Windows SDK import libraries.
//!
//! Protocol (Usage Page 0xFF60, Usage 0x61, Report ID 0x01, 8-byte payload -> 9 bytes with ID):
//! - IN  report (device -> host): [0x01, 0x54('T'), 0x01(ver), mask, delta_i8, flags, seq, 0, 0]
//! - OUT report (host -> device): [0x01, 0x54('T'), mode, r, g, b, brightness, 0, 0]

use std::ffi::c_void;
use std::mem::{size_of, zeroed};
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, AtomicU16, AtomicU8, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use serde::Serialize;
use tauri::Emitter;
use windows_sys::Win32::Foundation::{
    CloseHandle, GetLastError, ERROR_IO_PENDING, HANDLE, INVALID_HANDLE_VALUE, WAIT_OBJECT_0,
};
use windows_sys::Win32::System::Threading::{CreateEventW, ResetEvent, WaitForSingleObject};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, INPUT_MOUSE, KEYBDINPUT, KEYEVENTF_EXTENDEDKEY,
    KEYEVENTF_KEYUP, MOUSEEVENTF_WHEEL, MOUSEINPUT, VK_BACK, VK_CONTROL, VK_DELETE, VK_DOWN,
    VK_END, VK_ESCAPE, VK_F1, VK_HOME, VK_INSERT, VK_LEFT, VK_LWIN, VK_MEDIA_NEXT_TRACK,
    VK_MEDIA_PLAY_PAUSE, VK_MEDIA_PREV_TRACK, VK_MENU, VK_NEXT, VK_PRIOR, VK_RETURN, VK_RIGHT,
    VK_SHIFT, VK_SNAPSHOT, VK_SPACE, VK_TAB, VK_UP, VK_VOLUME_DOWN, VK_VOLUME_MUTE, VK_VOLUME_UP,
};
use windows_sys::Win32::UI::Shell::ShellExecuteW;
use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

use crate::config::HwAction;
use crate::engine::{HotkeyEvent, Msg};
use crate::log;
use crate::overlay;
use crate::state::Shared;
use crate::typer;

const TAPSAY_USAGE_PAGE: u16 = 0xFF60;
const TAPSAY_USAGE: u16 = 0x61;
const REPORT_ID: u8 = 0x01;
const MAGIC_BYTE: u8 = 0x54; // 'T'

const DIGCF_PRESENT: u32 = 0x02;
const DIGCF_DEVICEINTERFACE: u32 = 0x10;
const GENERIC_READ: u32 = 0x8000_0000;
const GENERIC_WRITE: u32 = 0x4000_0000;
const FILE_SHARE_READ: u32 = 0x01;
const FILE_SHARE_WRITE: u32 = 0x02;
const OPEN_EXISTING: u32 = 3;
const FILE_FLAG_OVERLAPPED: u32 = 0x4000_0000;

#[repr(C)]
#[derive(Clone, Copy)]
struct Guid {
    data1: u32,
    data2: u16,
    data3: u16,
    data4: [u8; 8],
}

#[repr(C)]
struct SpDeviceInterfaceData {
    cb_size: u32,
    interface_class_guid: Guid,
    flags: u32,
    reserved: usize,
}

#[repr(C)]
struct HiddAttributes {
    size: u32,
    vendor_id: u16,
    product_id: u16,
    version_number: u16,
}

#[repr(C)]
struct HidpCaps {
    usage: u16,
    usage_page: u16,
    input_report_byte_length: u16,
    output_report_byte_length: u16,
    feature_report_byte_length: u16,
    reserved: [u16; 17],
    number_link_collection_nodes: u16,
    number_input_button_caps: u16,
    number_input_value_caps: u16,
    number_input_data_indices: u16,
    number_output_button_caps: u16,
    number_output_value_caps: u16,
    number_output_data_indices: u16,
    number_feature_button_caps: u16,
    number_feature_value_caps: u16,
    number_feature_data_indices: u16,
}

#[repr(C)]
struct Overlapped {
    internal: usize,
    internal_high: usize,
    offset: u32,
    offset_high: u32,
    h_event: HANDLE,
}

#[link(name = "hid")]
extern "system" {
    fn HidD_GetHidGuid(hid_guid: *mut Guid);
    fn HidD_GetAttributes(handle: HANDLE, attributes: *mut HiddAttributes) -> i32;
    fn HidD_GetPreparsedData(handle: HANDLE, preparsed_data: *mut *mut c_void) -> i32;
    fn HidD_FreePreparsedData(preparsed_data: *mut c_void) -> i32;
    fn HidP_GetCaps(preparsed_data: *mut c_void, caps: *mut HidpCaps) -> i32;
}

#[link(name = "setupapi")]
extern "system" {
    fn SetupDiGetClassDevsW(
        class_guid: *const Guid,
        enumerator: *const u16,
        hwnd_parent: HANDLE,
        flags: u32,
    ) -> HANDLE;
    fn SetupDiEnumDeviceInterfaces(
        device_info_set: HANDLE,
        device_info_data: *const c_void,
        interface_class_guid: *const Guid,
        member_index: u32,
        device_interface_data: *mut SpDeviceInterfaceData,
    ) -> i32;
    fn SetupDiGetDeviceInterfaceDetailW(
        device_info_set: HANDLE,
        device_interface_data: *const SpDeviceInterfaceData,
        device_interface_detail_data: *mut c_void,
        device_interface_detail_data_size: u32,
        required_size: *mut u32,
        device_info_data: *mut c_void,
    ) -> i32;
    fn SetupDiDestroyDeviceInfoList(device_info_set: HANDLE) -> i32;
}

#[link(name = "kernel32")]
extern "system" {
    fn CreateFileW(
        file_name: *const u16,
        desired_access: u32,
        share_mode: u32,
        security_attributes: *const c_void,
        creation_disposition: u32,
        flags_and_attributes: u32,
        template_file: HANDLE,
    ) -> HANDLE;
    fn ReadFile(
        h_file: HANDLE,
        lp_buffer: *mut u8,
        n_number_of_bytes_to_read: u32,
        lp_number_of_bytes_read: *mut u32,
        lp_overlapped: *mut Overlapped,
    ) -> i32;
    fn WriteFile(
        h_file: HANDLE,
        lp_buffer: *const u8,
        n_number_of_bytes_to_write: u32,
        lp_number_of_bytes_written: *mut u32,
        lp_overlapped: *mut Overlapped,
    ) -> i32;
    fn GetOverlappedResult(
        h_file: HANDLE,
        lp_overlapped: *const Overlapped,
        lp_number_of_bytes_transferred: *mut u32,
        b_wait: i32,
    ) -> i32;
    fn CancelIoEx(h_file: HANDLE, lp_overlapped: *const Overlapped) -> i32;
}

#[derive(Debug, Clone, Serialize)]
pub struct HwStatus {
    pub enabled: bool,
    pub connected: bool,
    pub vid: u16,
    pub pid: u16,
}

#[derive(Debug, Clone, Copy)]
struct LedCmd {
    mode: u8,
    r: u8,
    g: u8,
    b: u8,
    /// If Some(br), override config brightness (used for LED off or flash).
    brightness_override: Option<u8>,
}

static CONNECTED: AtomicBool = AtomicBool::new(false);
static DEV_VID: AtomicU16 = AtomicU16::new(0);
static DEV_PID: AtomicU16 = AtomicU16::new(0);
static LAST_MASK: AtomicU8 = AtomicU8::new(0);
static STARTED: AtomicBool = AtomicBool::new(false);

static PENDING_LED: OnceLock<Mutex<Option<LedCmd>>> = OnceLock::new();
static LAST_PHASE_LED: OnceLock<Mutex<LedCmd>> = OnceLock::new();

fn idle_led() -> LedCmd {
    LedCmd {
        mode: 2, // slow breathing
        r: 110,
        g: 175,
        b: 255,
        brightness_override: None,
    }
}

fn queue_led(cmd: LedCmd) {
    let slot = PENDING_LED.get_or_init(|| Mutex::new(None));
    *slot.lock().unwrap() = Some(cmd);
}

/// Returns current connection status for the Settings UI.
pub fn status(shared: &Arc<Shared>) -> HwStatus {
    let enabled = shared.cfg.lock().unwrap().hardware.enabled;
    HwStatus {
        enabled,
        connected: CONNECTED.load(Ordering::SeqCst),
        vid: DEV_VID.load(Ordering::SeqCst),
        pid: DEV_PID.load(Ordering::SeqCst),
    }
}

/// Sync controller RGB ambient LED ring with the dictation phase.
pub fn set_led_for_phase(phase: &str, ai_polish: bool) {
    let cmd = match phase {
        "listening" if ai_polish => LedCmd {
            mode: 3, // active pulse
            r: 185,
            g: 80,
            b: 255,
            brightness_override: None,
        },
        "listening" => LedCmd {
            mode: 3,
            r: 35,
            g: 135,
            b: 255,
            brightness_override: None,
        },
        "thinking" | "typing" => LedCmd {
            mode: 3,
            r: 165,
            g: 100,
            b: 255,
            brightness_override: None,
        },
        "done" => LedCmd {
            mode: 1, // solid mint green briefly
            r: 45,
            g: 225,
            b: 125,
            brightness_override: None,
        },
        "error" | "busy" => LedCmd {
            mode: 3,
            r: 255,
            g: 65,
            b: 65,
            brightness_override: None,
        },
        _ => idle_led(),
    };
    let last = LAST_PHASE_LED.get_or_init(|| Mutex::new(idle_led()));
    *last.lock().unwrap() = cmd;
    queue_led(cmd);
}

/// Re-send the last phase LED using current settings (brightness / swap_rgb_rg / led_enabled).
pub fn refresh_led() {
    let cmd = *LAST_PHASE_LED
        .get_or_init(|| Mutex::new(idle_led()))
        .lock()
        .unwrap();
    queue_led(cmd);
}

/// Flash a brief rainbow/purple-green confirmation pulse when user clicks "Test LED" in Settings.
pub fn flash_test_led() {
    std::thread::spawn(|| {
        queue_led(LedCmd {
            mode: 1,
            r: 185,
            g: 80,
            b: 255,
            brightness_override: Some(60),
        });
        std::thread::sleep(Duration::from_millis(450));
        queue_led(LedCmd {
            mode: 1,
            r: 45,
            g: 230,
            b: 120,
            brightness_override: Some(60),
        });
        std::thread::sleep(Duration::from_millis(450));
        refresh_led();
    });
}

/// Starts the background HID discovery & reader thread (idempotent).
pub fn start(shared: Arc<Shared>) {
    if STARTED.swap(true, Ordering::SeqCst) {
        return;
    }
    std::thread::Builder::new()
        .name("tapsay-hw-hid".into())
        .spawn(move || run_loop(shared))
        .expect("failed to spawn hw_hid thread");
}

struct FoundDevice {
    path_w: Vec<u16>,
    vid: u16,
    pid: u16,
    in_len: usize,
    out_len: usize,
}

fn find_tapsay_device() -> Option<FoundDevice> {
    unsafe {
        let mut hid_guid: Guid = zeroed();
        HidD_GetHidGuid(&mut hid_guid);
        let dev_info = SetupDiGetClassDevsW(
            &hid_guid,
            null(),
            0 as HANDLE,
            DIGCF_PRESENT | DIGCF_DEVICEINTERFACE,
        );
        if dev_info == INVALID_HANDLE_VALUE {
            return None;
        }
        let mut found: Option<FoundDevice> = None;
        let mut idx: u32 = 0;
        loop {
            let mut if_data: SpDeviceInterfaceData = zeroed();
            if_data.cb_size = size_of::<SpDeviceInterfaceData>() as u32;
            if SetupDiEnumDeviceInterfaces(dev_info, null(), &hid_guid, idx, &mut if_data) == 0 {
                break;
            }
            idx += 1;

            let mut req_size: u32 = 0;
            SetupDiGetDeviceInterfaceDetailW(
                dev_info,
                &if_data,
                null_mut(),
                0,
                &mut req_size,
                null_mut(),
            );
            if req_size < 8 {
                continue;
            }
            let mut buf = vec![0u8; req_size as usize];
            // SP_DEVICE_INTERFACE_DETAIL_DATA_W.cbSize is 8 on x64, 6 on x86.
            let cb_size: u32 = if size_of::<usize>() == 8 { 8 } else { 6 };
            buf[0..4].copy_from_slice(&cb_size.to_ne_bytes());

            let mut dummy: u32 = 0;
            if SetupDiGetDeviceInterfaceDetailW(
                dev_info,
                &if_data,
                buf.as_mut_ptr() as *mut c_void,
                req_size,
                &mut dummy,
                null_mut(),
            ) == 0
            {
                continue;
            }
            // DevicePath UTF-16 starts at byte offset 4.
            let mut path_w: Vec<u16> = buf[4..]
                .chunks_exact(2)
                .map(|c| u16::from_ne_bytes([c[0], c[1]]))
                .take_while(|&ch| ch != 0)
                .collect();
            path_w.push(0);

            let h = CreateFileW(
                path_w.as_ptr(),
                GENERIC_READ | GENERIC_WRITE,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                null(),
                OPEN_EXISTING,
                0,
                0 as HANDLE,
            );
            if h == INVALID_HANDLE_VALUE {
                continue;
            }

            let mut attrs: HiddAttributes = zeroed();
            attrs.size = size_of::<HiddAttributes>() as u32;
            HidD_GetAttributes(h, &mut attrs);

            let mut ppd: *mut c_void = null_mut();
            if HidD_GetPreparsedData(h, &mut ppd) != 0 {
                let mut caps: HidpCaps = zeroed();
                HidP_GetCaps(ppd, &mut caps);
                HidD_FreePreparsedData(ppd);
                if caps.usage_page == TAPSAY_USAGE_PAGE && caps.usage == TAPSAY_USAGE {
                    found = Some(FoundDevice {
                        path_w,
                        vid: attrs.vendor_id,
                        pid: attrs.product_id,
                        in_len: (caps.input_report_byte_length as usize).max(9),
                        out_len: (caps.output_report_byte_length as usize).max(9),
                    });
                }
            }
            CloseHandle(h);
            if found.is_some() {
                break;
            }
        }
        SetupDiDestroyDeviceInfoList(dev_info);
        found
    }
}

fn send_led_report(h: HANDLE, out_len: usize, cmd: LedCmd, shared: &Arc<Shared>) -> bool {
    let (enabled, swap_rg, cfg_br) = {
        let hw = &shared.cfg.lock().unwrap().hardware;
        (hw.led_enabled, hw.swap_rgb_rg, hw.led_brightness.min(100))
    };
    let (mode, r, g, b, br) = if !enabled {
        (0u8, 0u8, 0u8, 0u8, 0u8)
    } else {
        let br = cmd.brightness_override.unwrap_or(cfg_br).min(100);
        if swap_rg {
            (cmd.mode, cmd.g, cmd.r, cmd.b, br)
        } else {
            (cmd.mode, cmd.r, cmd.g, cmd.b, br)
        }
    };

    let mut buf = vec![0u8; out_len.max(9)];
    buf[0] = REPORT_ID;
    buf[1] = MAGIC_BYTE;
    buf[2] = mode;
    buf[3] = r;
    buf[4] = g;
    buf[5] = b;
    buf[6] = br;

    unsafe {
        let evt = CreateEventW(null(), 1, 0, null());
        if evt == 0 as HANDLE {
            return false;
        }
        let mut ov: Overlapped = zeroed();
        ov.h_event = evt;
        let mut written: u32 = 0;
        let ok = WriteFile(
            h,
            buf.as_ptr(),
            buf.len() as u32,
            &mut written,
            &mut ov,
        );
        let success = if ok != 0 {
            true
        } else if GetLastError() == ERROR_IO_PENDING {
            if WaitForSingleObject(evt, 300) == WAIT_OBJECT_0 {
                GetOverlappedResult(h, &ov, &mut written, 0) != 0
            } else {
                CancelIoEx(h, &ov);
                // Must wait until the kernel finishes cancelling before releasing stack `ov` & `buf`.
                let _ = GetOverlappedResult(h, &ov, &mut written, 1);
                false
            }
        } else {
            false
        };
        CloseHandle(evt);
        success
    }
}

fn emit_status(shared: &Arc<Shared>) {
    let _ = shared.app.emit("tapsay://hw-status", status(shared));
}

fn run_loop(shared: Arc<Shared>) {
    loop {
        if shared.quitting.load(Ordering::SeqCst) {
            return;
        }
        if !shared.cfg.lock().unwrap().hardware.enabled {
            if CONNECTED.swap(false, Ordering::SeqCst) {
                emit_status(&shared);
            }
            std::thread::sleep(Duration::from_millis(800));
            continue;
        }

        let Some(dev) = find_tapsay_device() else {
            if CONNECTED.swap(false, Ordering::SeqCst) {
                DEV_VID.store(0, Ordering::SeqCst);
                DEV_PID.store(0, Ordering::SeqCst);
                emit_status(&shared);
            }
            std::thread::sleep(Duration::from_millis(1500));
            continue;
        };

        let handle = unsafe {
            CreateFileW(
                dev.path_w.as_ptr(),
                GENERIC_READ | GENERIC_WRITE,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                null(),
                OPEN_EXISTING,
                FILE_FLAG_OVERLAPPED,
                0 as HANDLE,
            )
        };
        if handle == INVALID_HANDLE_VALUE {
            std::thread::sleep(Duration::from_millis(1500));
            continue;
        }

        CONNECTED.store(true, Ordering::SeqCst);
        DEV_VID.store(dev.vid, Ordering::SeqCst);
        DEV_PID.store(dev.pid, Ordering::SeqCst);
        LAST_MASK.store(0, Ordering::SeqCst);
        log::info(&format!(
            "TapSay Deck connected (VID=0x{:04X}, PID=0x{:04X})",
            dev.vid, dev.pid
        ));
        emit_status(&shared);
        refresh_led();

        let read_evt = unsafe { CreateEventW(null(), 1, 0, null()) };
        if read_evt == 0 as HANDLE {
            unsafe { CloseHandle(handle) };
            std::thread::sleep(Duration::from_millis(1000));
            continue;
        }

        let mut in_buf = vec![0u8; dev.in_len];
        let mut read_ov: Overlapped = unsafe { zeroed() };
        read_ov.h_event = read_evt;
        let mut read_pending = false;
        let mut prev_mask: u8 = 0;

        while !shared.quitting.load(Ordering::SeqCst)
            && shared.cfg.lock().unwrap().hardware.enabled
        {
            // 1. Flush any pending LED update to the controller
            let pending_led = PENDING_LED
                .get_or_init(|| Mutex::new(None))
                .lock()
                .unwrap()
                .take();
            if let Some(cmd) = pending_led {
                if !send_led_report(handle, dev.out_len, cmd, &shared) {
                    log::warn("TapSay Deck LED write failed; reconnecting");
                    break;
                }
            }

            // 2. Start overlapped read if not already waiting
            if !read_pending {
                unsafe { ResetEvent(read_evt) };
                read_ov.internal = 0;
                read_ov.internal_high = 0;
                read_ov.offset = 0;
                read_ov.offset_high = 0;
                let mut got: u32 = 0;
                let ok = unsafe {
                    ReadFile(
                        handle,
                        in_buf.as_mut_ptr(),
                        in_buf.len() as u32,
                        &mut got,
                        &mut read_ov,
                    )
                };
                if ok != 0 {
                    handle_input_report(&shared, &in_buf[..got as usize], &mut prev_mask);
                    continue;
                }
                let err = unsafe { GetLastError() };
                if err == ERROR_IO_PENDING {
                    read_pending = true;
                } else {
                    log::info(&format!("TapSay Deck disconnected (ReadFile err={err})"));
                    break;
                }
            }

            // 3. Wait up to 60ms so LED commands and config changes stay snappy
            let wait = unsafe { WaitForSingleObject(read_evt, 60) };
            if wait == WAIT_OBJECT_0 {
                let mut got: u32 = 0;
                let ok = unsafe { GetOverlappedResult(handle, &read_ov, &mut got, 0) };
                read_pending = false;
                if ok == 0 {
                    let err = unsafe { GetLastError() };
                    log::info(&format!("TapSay Deck disconnected (Overlapped err={err})"));
                    break;
                }
                handle_input_report(&shared, &in_buf[..got as usize], &mut prev_mask);
            }
        }

        if read_pending {
            unsafe {
                CancelIoEx(handle, &read_ov);
                let mut got: u32 = 0;
                let _ = GetOverlappedResult(handle, &read_ov, &mut got, 1);
            }
        }
        unsafe {
            CloseHandle(read_evt);
            CloseHandle(handle);
        }

        // Release any held voice trigger if unplugged mid-recording
        if prev_mask != 0 {
            let hw = shared.cfg.lock().unwrap().hardware.clone();
            let slots = [
                (0, &hw.key1),
                (1, &hw.key2),
                (2, &hw.key3),
                (3, &hw.knob_press),
            ];
            for (bit, act) in slots {
                if (prev_mask & (1 << bit)) != 0 {
                    dispatch_action(&shared, act, false);
                }
            }
        }

        CONNECTED.store(false, Ordering::SeqCst);
        DEV_VID.store(0, Ordering::SeqCst);
        DEV_PID.store(0, Ordering::SeqCst);
        LAST_MASK.store(0, Ordering::SeqCst);
        emit_status(&shared);
        std::thread::sleep(Duration::from_millis(800));
    }
}

fn handle_input_report(shared: &Arc<Shared>, data: &[u8], prev_mask: &mut u8) {
    // Expected: [ReportID=1, 'T'(0x54), ver(1), mask, delta_i8, flags, seq, ...]
    if data.len() < 7 || data[1] != MAGIC_BYTE {
        return;
    }
    let mask = data[3];
    let raw_delta = data[4] as i8;
    let flags = data[5];

    if (flags & 0x03) == 0 {
        // Heartbeat only
        return;
    }

    let hw = shared.cfg.lock().unwrap().hardware.clone();
    let delta = if hw.invert_knob {
        raw_delta.saturating_neg()
    } else {
        raw_delta
    };

    LAST_MASK.store(mask, Ordering::SeqCst);
    let _ = shared.app.emit(
        "tapsay://hw-event",
        serde_json::json!({ "mask": mask, "delta": delta }),
    );

    // 1. Process button edges (bits 0..=3)
    let changed = mask ^ *prev_mask;
    if changed != 0 {
        let slots = [
            (0u8, &hw.key1),
            (1u8, &hw.key2),
            (2u8, &hw.key3),
            (3u8, &hw.knob_press),
        ];
        for (bit, action) in slots {
            let b = 1u8 << bit;
            if (changed & b) != 0 {
                let pressed = (mask & b) != 0;
                dispatch_action(shared, action, pressed);
            }
        }
        *prev_mask = mask;
    }

    // 2. Process rotary encoder steps
    if delta != 0 {
        let steps = (delta.unsigned_abs() as usize).min(12);
        let action = if delta > 0 { &hw.knob_cw } else { &hw.knob_ccw };
        for _ in 0..steps {
            dispatch_action(shared, action, true);
        }
    }
}

fn dispatch_action(shared: &Arc<Shared>, action: &HwAction, pressed: bool) {
    match action.kind.as_str() {
        // Hardware "speak" always stays pure voice input (even if keyboard AI mode is merged into Right Alt),
        // because the deck already has its own dedicated "ai_speak" key.
        "speak" => {
            let ev = if pressed {
                HotkeyEvent::HwDown
            } else {
                HotkeyEvent::HwUp
            };
            let _ = shared.engine_tx.send(Msg::Hotkey(ev));
        }
        "ai_speak" => {
            let ev = if pressed {
                HotkeyEvent::HwAiDown
            } else {
                HotkeyEvent::HwAiUp
            };
            let _ = shared.engine_tx.send(Msg::Hotkey(ev));
        }
        // One-shot actions fire on press edge only
        other if pressed => match other {
            "none" | "" => {}
            "toggle_ai" => toggle_ai_polish(shared),
            "cycle_ai_next" => cycle_ai_preset(shared, 1),
            "cycle_ai_prev" => cycle_ai_preset(shared, -1),
            "retype_last" => retype_last_history(shared),
            "volume_up" => send_vk_tap(VK_VOLUME_UP, true),
            "volume_down" => send_vk_tap(VK_VOLUME_DOWN, true),
            "volume_mute" => send_vk_tap(VK_VOLUME_MUTE, true),
            "media_play_pause" => send_vk_tap(VK_MEDIA_PLAY_PAUSE, true),
            "media_next" => send_vk_tap(VK_MEDIA_NEXT_TRACK, true),
            "media_prev" => send_vk_tap(VK_MEDIA_PREV_TRACK, true),
            "scroll_up" => send_mouse_wheel(120),
            "scroll_down" => send_mouse_wheel(-120),
            "key" => send_shortcut_string(&action.param),
            "launch_app" => launch_app(&action.param),
            unknown => log::warn(&format!("unknown hardware action: {unknown}")),
        },
        _ => {}
    }
}

fn flash_quick_overlay(shared: &Arc<Shared>, title: &str, hint: &str) {
    overlay::emit_state(&shared.app, "done", title, hint);
    overlay::show(&shared.app);
    let app = shared.app.clone();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(1100));
        // Only hide if no recording started in the meantime
        overlay::hide(&app);
    });
}

fn toggle_ai_polish(shared: &Arc<Shared>) {
    let (enabled, en) = {
        let mut cfg = shared.cfg.lock().unwrap();
        cfg.ai.enabled = !cfg.ai.enabled;
        let _ = cfg.save();
        crate::hotkey::set_ai_hotkey(cfg.ai.active_hotkey_vk(cfg.active_hotkey_vk()));
        (cfg.ai.enabled, cfg.is_english())
    };
    let _ = shared.app.emit("tapsay://config-changed", ());
    let (t, h) = match (en, enabled) {
        (true, true) => ("✦ AI Polish: ON", "TapSay Deck"),
        (true, false) => ("✦ AI Polish: OFF", "TapSay Deck"),
        (false, true) => ("✦ AI 整理：已开启", "硬件控制器"),
        (false, false) => ("✦ AI 整理：已关闭", "硬件控制器"),
    };
    flash_quick_overlay(shared, t, h);
    if enabled {
        queue_led(LedCmd {
            mode: 1,
            r: 185,
            g: 80,
            b: 255,
            brightness_override: None,
        });
        std::thread::spawn(|| {
            std::thread::sleep(Duration::from_millis(550));
            refresh_led();
        });
    }
}

fn cycle_ai_preset(shared: &Arc<Shared>, dir: i32) {
    let (label, en) = {
        let mut cfg = shared.cfg.lock().unwrap();
        let en = cfg.is_english();
        let mut list: Vec<(String, String)> = vec![
            (
                "daily".into(),
                if en { "Daily Polish" } else { "日常润色" }.into(),
            ),
            (
                "formal".into(),
                if en { "Formal" } else { "正式书面" }.into(),
            ),
            (
                "bullets".into(),
                if en { "Bullet Points" } else { "提炼要点" }.into(),
            ),
        ];
        for p in &cfg.ai.custom_presets {
            if !p.id.trim().is_empty() {
                list.push((
                    p.id.clone(),
                    if p.name.trim().is_empty() {
                        p.id.clone()
                    } else {
                        p.name.clone()
                    },
                ));
            }
        }
        let cur_idx = list
            .iter()
            .position(|(id, _)| id == &cfg.ai.preset)
            .unwrap_or(0);
        let len = list.len() as i32;
        let next_idx = ((cur_idx as i32 + dir).rem_euclid(len)) as usize;
        cfg.ai.preset = list[next_idx].0.clone();
        let _ = cfg.save();
        (list[next_idx].1.clone(), en)
    };
    let _ = shared.app.emit("tapsay://config-changed", ());
    let title = if en {
        format!("✦ Style: {label}")
    } else {
        format!("✦ AI 风格：{label}")
    };
    let hint = if en { "TapSay Deck" } else { "硬件控制器" };
    flash_quick_overlay(shared, &title, hint);
}

fn retype_last_history(shared: &Arc<Shared>) {
    let text = {
        let items = shared.history.lock().unwrap();
        items.first().map(|it| it.text.clone()).unwrap_or_default()
    };
    if text.is_empty() {
        return;
    }
    let (richedit, use_clip, delay_ms) = {
        let cfg = shared.cfg.lock().unwrap();
        (
            cfg.richedit_direct_insert,
            cfg.is_clipboard_mode(),
            cfg.clipboard_restore_delay_ms,
        )
    };
    let shared_clone = shared.clone();
    std::thread::spawn(move || {
        let sent = typer::type_text(&text, richedit, use_clip, delay_ms);
        if sent > 0 {
            let en = shared_clone.cfg.lock().unwrap().is_english();
            flash_quick_overlay(
                &shared_clone,
                if en { "Re-inserted last text" } else { "已重新上屏最近一条" },
                if en { "TapSay Deck" } else { "硬件控制器" },
            );
        }
    });
}

fn launch_app(target: &str) {
    let trimmed = target.trim();
    if trimmed.is_empty() {
        return;
    }
    let mut op: Vec<u16> = "open".encode_utf16().collect();
    op.push(0);
    let mut file: Vec<u16> = trimmed.encode_utf16().collect();
    file.push(0);
    unsafe {
        ShellExecuteW(
            0 as HANDLE,
            op.as_ptr(),
            file.as_ptr(),
            null(),
            null(),
            SW_SHOWNORMAL,
        );
    }
}

fn make_kb_input(vk: u16, up: bool, extended: bool) -> INPUT {
    let mut flags = if up { KEYEVENTF_KEYUP } else { 0 };
    if extended {
        flags |= KEYEVENTF_EXTENDEDKEY;
    }
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: vk,
                wScan: 0,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: 0,
            },
        },
    }
}

fn send_vk_tap(vk: u16, extended: bool) {
    let inputs = [
        make_kb_input(vk, false, extended),
        make_kb_input(vk, true, extended),
    ];
    unsafe {
        SendInput(inputs.len() as u32, inputs.as_ptr(), size_of::<INPUT>() as i32);
    }
}

fn send_mouse_wheel(delta: i32) {
    let input = INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 {
            mi: MOUSEINPUT {
                dx: 0,
                dy: 0,
                mouseData: delta as u32,
                dwFlags: MOUSEEVENTF_WHEEL,
                time: 0,
                dwExtraInfo: 0,
            },
        },
    };
    unsafe {
        SendInput(1, &input, size_of::<INPUT>() as i32);
    }
}

fn parse_vk_token(tok: &str) -> Option<(u16, bool)> {
    let up = tok.trim().to_ascii_uppercase();
    match up.as_str() {
        "CTRL" | "CONTROL" => Some((VK_CONTROL, false)),
        "ALT" => Some((VK_MENU, false)),
        "SHIFT" => Some((VK_SHIFT, false)),
        "WIN" | "META" | "SUPER" => Some((VK_LWIN, true)),
        "ENTER" | "RETURN" => Some((VK_RETURN, false)),
        "ESC" | "ESCAPE" => Some((VK_ESCAPE, false)),
        "TAB" => Some((VK_TAB, false)),
        "SPACE" => Some((VK_SPACE, false)),
        "BACKSPACE" | "BS" => Some((VK_BACK, false)),
        "DELETE" | "DEL" => Some((VK_DELETE, true)),
        "INSERT" | "INS" => Some((VK_INSERT, true)),
        "HOME" => Some((VK_HOME, true)),
        "END" => Some((VK_END, true)),
        "PAGEUP" | "PGUP" => Some((VK_PRIOR, true)),
        "PAGEDOWN" | "PGDN" => Some((VK_NEXT, true)),
        "UP" => Some((VK_UP, true)),
        "DOWN" => Some((VK_DOWN, true)),
        "LEFT" => Some((VK_LEFT, true)),
        "RIGHT" => Some((VK_RIGHT, true)),
        "PRINTSCREEN" | "PRTSC" => Some((VK_SNAPSHOT, true)),
        "VOLUMEUP" | "VOLUP" => Some((VK_VOLUME_UP, true)),
        "VOLUMEDOWN" | "VOLDOWN" => Some((VK_VOLUME_DOWN, true)),
        "MUTE" | "VOLUMEMUTE" => Some((VK_VOLUME_MUTE, true)),
        "-" | "MINUS" => Some((0xBD, false)),
        "=" | "EQUAL" => Some((0xBB, false)),
        "[" => Some((0xDB, false)),
        "]" => Some((0xDD, false)),
        "\\" => Some((0xDC, false)),
        ";" => Some((0xBA, false)),
        "'" => Some((0xDE, false)),
        "," => Some((0xBC, false)),
        "." => Some((0xBE, false)),
        "/" => Some((0xBF, false)),
        "`" => Some((0xC0, false)),
        s if s.starts_with('F') && s.len() >= 2 => {
            let n: u16 = s[1..].parse().ok()?;
            if (1..=24).contains(&n) {
                Some((VK_F1 + (n - 1), false))
            } else {
                None
            }
        }
        s if s.len() == 1 => {
            let b = s.as_bytes()[0];
            if b.is_ascii_uppercase() || b.is_ascii_digit() {
                Some((b as u16, false))
            } else {
                None
            }
        }
        _ => None,
    }
}

fn send_shortcut_string(spec: &str) {
    let mut keys: Vec<(u16, bool)> = Vec::new();
    for part in spec.split('+') {
        let p = part.trim();
        if p.is_empty() {
            continue;
        }
        if let Some(pair) = parse_vk_token(p) {
            keys.push(pair);
        } else {
            log::warn(&format!("unrecognized shortcut token '{p}' in '{spec}'"));
        }
    }
    if keys.is_empty() {
        return;
    }
    let mut inputs = Vec::with_capacity(keys.len() * 2);
    for &(vk, ext) in &keys {
        inputs.push(make_kb_input(vk, false, ext));
    }
    for &(vk, ext) in keys.iter().rev() {
        inputs.push(make_kb_input(vk, true, ext));
    }
    unsafe {
        SendInput(inputs.len() as u32, inputs.as_ptr(), size_of::<INPUT>() as i32);
    }
}
