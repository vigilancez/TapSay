//! Native Win32 + GDI+ floating Dynamic Island status capsule.
//!
//! Uses a per-pixel alpha layered window (`WS_EX_LAYERED` + `UpdateLayeredWindow`) with
//! a fixed maximum transparent canvas so the pill can smoothly animate its width at 60 fps
//! between compact (`170 px`) and expanded (`480 px`) states with true full-capsule rounded
//! ends, soft multi-layer drop shadow, and zero window-resize flicker — while keeping zero
//! WebView2 / Chromium overhead in the background.

use std::ffi::c_void;
use std::mem::size_of;
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicIsize, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::Instant;

use tauri::{AppHandle, WebviewWindow};
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, SIZE, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{
    CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, GetDC, GetMonitorInfoW,
    MonitorFromPoint, MonitorFromWindow, ReleaseDC, SelectObject, AC_SRC_ALPHA, AC_SRC_OVER,
    BITMAPINFO, BITMAPINFOHEADER, BI_RGB, BLENDFUNCTION, DIB_RGB_COLORS, MONITORINFO,
    MONITOR_DEFAULTTOPRIMARY, MONITOR_DEFAULTTONEAREST,
};
use windows_sys::Win32::Graphics::GdiPlus::{
    CombineModeReplace, GdipAddPathArc, GdipAddPathLine, GdipClosePathFigure, GdipCreateFont,
    GdipCreateFontFamilyFromName, GdipCreateFromHDC, GdipCreateLineBrush, GdipCreatePath,
    GdipCreatePen1, GdipCreateSolidFill, GdipCreateStringFormat, GdipDeleteBrush, GdipDeleteFont,
    GdipDeleteFontFamily, GdipDeleteGraphics, GdipDeletePath, GdipDeletePen,
    GdipDeleteStringFormat, GdipDrawPath, GdipDrawString, GdipFillEllipse, GdipFillPath,
    GdipFillRectangle, GdipMeasureString, GdipResetClip, GdipSetClipRect, GdipSetSmoothingMode,
    GdipSetStringFormatAlign, GdipSetStringFormatFlags, GdipSetStringFormatLineAlign,
    GdipSetStringFormatTrimming, GdipSetTextRenderingHint, GdiplusShutdown, GdiplusStartup,
    GdiplusStartupInput, GpBrush, GpFont, GpFontFamily, GpGraphics, GpLineGradient, GpPath, GpPen,
    GpSolidFill, GpStringFormat, PointF, RectF, SmoothingModeHighQuality, StringAlignmentCenter,
    StringAlignmentNear, StringFormatFlagsNoWrap, StringTrimmingEllipsisCharacter,
    TextRenderingHintAntiAliasGridFit, UnitPixel, WrapModeTileFlipX,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DispatchMessageW, GetForegroundWindow, GetMessageW,
    KillTimer, PostMessageW, RegisterClassW, SetTimer, SetWindowPos, ShowWindow, TranslateMessage,
    UpdateLayeredWindow, CS_HREDRAW, CS_VREDRAW, HWND_TOPMOST, MSG, SWP_NOACTIVATE, SW_HIDE,
    SW_SHOWNOACTIVATE, ULW_ALPHA, WM_APP, WM_ERASEBKGND, WM_NCHITTEST, WM_TIMER, WNDCLASSW,
    WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
};

use crate::winx;

/// Capsule logical geometry at 96 DPI.
const PILL_HEIGHT: f32 = 46.0;
const MIN_PILL_WIDTH: f32 = 170.0;
const MAX_PILL_WIDTH: f32 = 480.0;
/// Distance between the pill's bottom edge and the monitor's work-area bottom edge.
const BOTTOM_MARGIN: f32 = 88.0;
/// Transparent margin around the max pill to host the soft drop shadow without clipping.
const SHADOW_PAD: f32 = 18.0;
const CANVAS_WIDTH: f32 = MAX_PILL_WIDTH + SHADOW_PAD * 2.0;
const CANVAS_HEIGHT: f32 = PILL_HEIGHT + SHADOW_PAD * 2.0;

const WM_APP_SHOW: u32 = WM_APP + 1;
const WM_APP_HIDE: u32 = WM_APP + 2;
const WM_APP_REDRAW: u32 = WM_APP + 3;
const TIMER_ANIM: usize = 1;
const HTTRANSPARENT: isize = -1;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Phase {
    Listening,
    Thinking,
    Typing,
    Done,
    Error,
    Busy,
    Idle,
}

impl Phase {
    fn parse(s: &str) -> Self {
        match s {
            "listening" => Self::Listening,
            "thinking" => Self::Thinking,
            "typing" => Self::Typing,
            "done" => Self::Done,
            "error" => Self::Error,
            "busy" => Self::Busy,
            _ => Self::Idle,
        }
    }

    fn pulses_dot(self) -> bool {
        matches!(self, Self::Listening | Self::Thinking | Self::Typing)
    }
}

struct OverlayData {
    phase: Phase,
    text: String,
    hint: String,
    light: bool,
    visible: bool,
    target_level: f32,
    shown_level: f32,
    current_pill_w: f32,
    target_pill_w: f32,
    snap_width: bool,
    scale: f32,
    canvas_w: i32,
    canvas_h: i32,
    started_at: Instant,
}

impl Default for OverlayData {
    fn default() -> Self {
        Self {
            phase: Phase::Idle,
            text: String::new(),
            hint: String::new(),
            light: false,
            visible: false,
            target_level: 0.0,
            shown_level: 0.0,
            current_pill_w: MIN_PILL_WIDTH,
            target_pill_w: MIN_PILL_WIDTH,
            snap_width: true,
            scale: 1.0,
            canvas_w: CANVAS_WIDTH as i32,
            canvas_h: CANVAS_HEIGHT as i32,
            started_at: Instant::now(),
        }
    }
}

static STATE: OnceLock<Mutex<OverlayData>> = OnceLock::new();
static OVERLAY_HWND: AtomicIsize = AtomicIsize::new(0);

fn state() -> &'static Mutex<OverlayData> {
    STATE.get_or_init(|| Mutex::new(OverlayData::default()))
}

fn hwnd_global() -> HWND {
    OVERLAY_HWND.load(Ordering::Acquire) as HWND
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Raw HWND of a Tauri window (used by settings window & theme helpers).
pub fn hwnd_of(w: &WebviewWindow) -> HWND {
    match w.hwnd() {
        Ok(h) => h.0 as HWND,
        Err(_) => null_mut(),
    }
}

/// Spawns the native overlay window thread once at startup.
pub fn init(initial_theme: &str) {
    {
        let mut s = state().lock().unwrap();
        s.light = initial_theme == "light";
    }
    let _ = std::thread::Builder::new()
        .name("overlay-ui".into())
        .spawn(run_window_thread);
}

pub fn show(app: &AppHandle) {
    let light = crate::theme::current(app) == "light";
    {
        let mut s = state().lock().unwrap();
        s.light = light;
        if !s.visible {
            s.snap_width = true;
            s.current_pill_w = MIN_PILL_WIDTH;
            s.target_pill_w = MIN_PILL_WIDTH;
        }
        s.visible = true;
    }
    let hwnd = hwnd_global();
    if !hwnd.is_null() {
        unsafe {
            PostMessageW(hwnd, WM_APP_SHOW, 0, 0);
        }
    }
}

pub fn hide(_app: &AppHandle) {
    {
        let mut s = state().lock().unwrap();
        s.visible = false;
        s.target_level = 0.0;
        s.snap_width = true;
    }
    crate::hw_hid::set_led_for_phase("idle", false);
    let hwnd = hwnd_global();
    if !hwnd.is_null() {
        unsafe {
            PostMessageW(hwnd, WM_APP_HIDE, 0, 0);
        }
    }
}

fn is_ai_context(text: &str, hint: &str) -> bool {
    hint.contains("AI") || text.contains("AI")
}

/// phase: listening | thinking | typing | done | error | busy | idle
pub fn emit_state(_app: &AppHandle, phase: &str, text: &str, hint: &str) {
    let is_ai = is_ai_context(text, hint);
    {
        let mut s = state().lock().unwrap();
        s.phase = Phase::parse(phase);
        s.text = text.to_string();
        s.hint = hint.to_string();
        if s.phase != Phase::Listening {
            s.target_level = 0.0;
        }
    }
    crate::hw_hid::set_led_for_phase(phase, is_ai);
    let hwnd = hwnd_global();
    if !hwnd.is_null() {
        unsafe {
            PostMessageW(hwnd, WM_APP_REDRAW, 0, 0);
        }
    }
}

/// Maps linear RMS `[0..1]` to perceptual dBFS `[0..1]` (`-52 dBFS -> 0`, `-10 dBFS -> 1`).
/// Normal close-mic speech (-36..-18 dBFS) lands cleanly in `0.38..0.81` instead of stalling
/// near zero like a raw linear gain.
fn rms_to_overlay_level(level: f32) -> f32 {
    let lv = level.clamp(0.0, 1.0);
    if lv <= 0.0025 {
        return 0.0;
    }
    let db = 20.0 * lv.log10();
    ((db + 52.0) / 42.0).clamp(0.0, 1.0)
}

pub fn emit_level(_app: &AppHandle, level: f32) {
    let mut s = state().lock().unwrap();
    let scaled = rms_to_overlay_level(level);
    if scaled > s.target_level {
        s.target_level = scaled;
    }
}

pub fn set_theme(resolved: &str) {
    {
        let mut s = state().lock().unwrap();
        s.light = resolved == "light";
    }
    let hwnd = hwnd_global();
    if !hwnd.is_null() {
        unsafe {
            PostMessageW(hwnd, WM_APP_REDRAW, 0, 0);
        }
    }
}

fn is_english_hint(hint: &str) -> bool {
    !hint.is_empty() && hint.is_ascii()
}

/// Resolves the concise single-line text shown inside the capsule and whether it is a muted
/// placeholder (true) vs active transcript/status (false).
fn resolve_display_text<'a>(phase: Phase, text: &'a str, hint: &'a str) -> (String, bool) {
    let t = text.trim();
    let h = hint.trim();
    let ai = is_ai_context(t, h);
    let en = is_english_hint(h);

    match phase {
        Phase::Listening => {
            if !t.is_empty() {
                (t.to_string(), false)
            } else if ai {
                (
                    if en {
                        "AI Listening…".into()
                    } else {
                        "AI 聆听中…".into()
                    },
                    true,
                )
            } else if h.contains("锁定") || h.contains("Locked") || h.contains("再按一次") || h.contains("press again") {
                (
                    if en {
                        "Locked · Listening…".into()
                    } else {
                        "已锁定 · 聆听中…".into()
                    },
                    true,
                )
            } else if h.contains("手机") || h.contains("Phone") {
                (
                    if en {
                        "Phone listening…".into()
                    } else {
                        "手机聆听中…".into()
                    },
                    true,
                )
            } else {
                (
                    if en {
                        "Listening…".into()
                    } else {
                        "聆听中…".into()
                    },
                    true,
                )
            }
        }
        Phase::Thinking => {
            if ai && !h.is_empty() {
                (h.to_string(), false)
            } else if !t.is_empty() {
                (t.to_string(), false)
            } else if !h.is_empty() {
                (h.to_string(), true)
            } else {
                ("识别中…".into(), true)
            }
        }
        Phase::Typing => {
            if !t.is_empty() {
                (t.to_string(), false)
            } else {
                (h.to_string(), true)
            }
        }
        Phase::Done | Phase::Error | Phase::Busy | Phase::Idle => {
            if !h.is_empty() {
                (h.to_string(), false)
            } else {
                (t.to_string(), false)
            }
        }
    }
}

// ------------------------------------------------------------------ Win32 thread

fn run_window_thread() {
    unsafe {
        let mut gdiplus_token: usize = 0;
        let startup = GdiplusStartupInput {
            GdiplusVersion: 1,
            DebugEventCallback: 0,
            SuppressBackgroundThread: 0,
            SuppressExternalCodecs: 0,
        };
        if GdiplusStartup(&mut gdiplus_token, &startup, null_mut()) != 0 {
            crate::log::error("GdiplusStartup failed");
            return;
        }

        let hinst = GetModuleHandleW(null());
        let class_name = wide("TapSayNativeOverlay");
        let wc = WNDCLASSW {
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(wnd_proc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: hinst,
            hIcon: null_mut(),
            hCursor: null_mut(),
            hbrBackground: null_mut(),
            lpszMenuName: null(),
            lpszClassName: class_name.as_ptr(),
        };
        RegisterClassW(&wc);

        let title = wide("TapSay Overlay");
        let ex_style = WS_EX_LAYERED
            | WS_EX_TOPMOST
            | WS_EX_TOOLWINDOW
            | WS_EX_NOACTIVATE
            | WS_EX_TRANSPARENT;
        let hwnd = CreateWindowExW(
            ex_style,
            class_name.as_ptr(),
            title.as_ptr(),
            WS_POPUP,
            0,
            0,
            CANVAS_WIDTH as i32,
            CANVAS_HEIGHT as i32,
            null_mut(),
            null_mut(),
            hinst,
            null(),
        );
        if hwnd.is_null() {
            crate::log::error("CreateWindowExW failed for native overlay");
            GdiplusShutdown(gdiplus_token);
            return;
        }

        OVERLAY_HWND.store(hwnd as isize, Ordering::Release);

        let mut msg: MSG = std::mem::zeroed();
        while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }

        GdiplusShutdown(gdiplus_token);
    }
}

/// Sizes and places the transparent layered canvas on the monitor owning the foreground window.
unsafe fn position_for_foreground_monitor(hwnd: HWND) {
    let fg = GetForegroundWindow();
    let monitor = if fg.is_null() {
        MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY)
    } else {
        MonitorFromWindow(fg, MONITOR_DEFAULTTONEAREST)
    };

    let mut dpi_x: u32 = 96;
    let mut dpi_y: u32 = 96;
    let scale = if GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi_x, &mut dpi_y) == 0
        && dpi_x > 0
    {
        dpi_x as f32 / 96.0
    } else {
        winx::dpi_scale(hwnd) as f32
    };

    let w = (CANVAS_WIDTH * scale).round() as i32;
    let h = (CANVAS_HEIGHT * scale).round() as i32;

    {
        let mut s = state().lock().unwrap();
        s.scale = scale;
        s.canvas_w = w;
        s.canvas_h = h;
    }

    let mut info: MONITORINFO = std::mem::zeroed();
    info.cbSize = size_of::<MONITORINFO>() as u32;
    if GetMonitorInfoW(monitor, &mut info) != 0 {
        let work = info.rcWork;
        let work_w = work.right - work.left;
        let x = work.left + (work_w - w) / 2;
        // Keep the capsule's bottom edge at BOTTOM_MARGIN (88 logical px) above work.bottom.
        let y = work.bottom - ((BOTTOM_MARGIN + PILL_HEIGHT + SHADOW_PAD) * scale).round() as i32;
        SetWindowPos(hwnd, HWND_TOPMOST, x, y, w, h, SWP_NOACTIVATE);
    }
}

unsafe extern "system" fn wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_NCHITTEST => HTTRANSPARENT,
        WM_ERASEBKGND => 1,
        WM_APP_SHOW => {
            position_for_foreground_monitor(hwnd);
            render_layered(hwnd);
            SetTimer(hwnd, TIMER_ANIM, 16, None);
            ShowWindow(hwnd, SW_SHOWNOACTIVATE);
            0
        }
        WM_APP_HIDE => {
            KillTimer(hwnd, TIMER_ANIM);
            ShowWindow(hwnd, SW_HIDE);
            0
        }
        WM_APP_REDRAW => {
            let visible = state().lock().unwrap().visible;
            if visible {
                render_layered(hwnd);
            }
            0
        }
        WM_TIMER => {
            if wparam == TIMER_ANIM {
                let visible = {
                    let mut s = state().lock().unwrap();
                    let rate = if s.target_level > s.shown_level { 0.48 } else { 0.22 };
                    s.shown_level += (s.target_level - s.shown_level) * rate;
                    s.target_level *= 0.86;
                    if s.shown_level < 0.005 {
                        s.shown_level = 0.0;
                    }
                    let diff = s.target_pill_w - s.current_pill_w;
                    if diff.abs() < 0.6 {
                        s.current_pill_w = s.target_pill_w;
                    } else {
                        s.current_pill_w += diff * 0.26;
                    }
                    s.visible
                };
                if visible {
                    render_layered(hwnd);
                }
            }
            0
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

// ------------------------------------------------------------------ GDI+ drawing

struct Palette {
    bg: u32,
    border: u32,
    highlight: u32,
    shadow: u32,
    text: u32,
    typing_text: u32,
    placeholder: u32,
    accent: u32,
    accent_2: u32,
    ai: u32,
    warn: u32,
    ok: u32,
    error: u32,
    error_ring: u32,
    idle: u32,
}

const DARK: Palette = Palette {
    bg: 0xF520_2022,
    border: 0x24FF_FFFF,
    highlight: 0x16FF_FFFF,
    shadow: 0x0000_0000,
    text: 0xFFF2_F2F4,
    typing_text: 0xFFD4_D4D8,
    placeholder: 0xFF9A_9AA2,
    accent: 0xFFE4_E4E7,
    accent_2: 0xFF60_A5FA,
    ai: 0xFFC0_84FC,
    warn: 0xFFFB_BF24,
    ok: 0xFF34_D399,
    error: 0xFFF8_7171,
    error_ring: 0x70F8_7171,
    idle: 0xFF94_A3B8,
};

const LIGHT: Palette = Palette {
    bg: 0xFAFF_FFFF,
    border: 0x260F_172A,
    highlight: 0xE6FF_FFFF,
    shadow: 0x000F_172A,
    text: 0xFF16_202E,
    typing_text: 0xFF10_336E,
    placeholder: 0xFF64_748B,
    accent: 0xFF0F_766E,
    accent_2: 0xFF0B_57D0,
    ai: 0xFF7C_3AED,
    warn: 0xFFD9_7706,
    ok: 0xFF16_A34A,
    error: 0xFFDC_2626,
    error_ring: 0x60DC_2626,
    idle: 0xFF64_748B,
};

fn with_alpha(argb: u32, alpha: u8) -> u32 {
    (argb & 0x00FF_FFFF) | ((alpha as u32) << 24)
}

unsafe fn create_rounded_rect_path(x: f32, y: f32, w: f32, h: f32, r: f32) -> *mut GpPath {
    let r = r.min(w * 0.5).min(h * 0.5).max(0.5);
    let d = r * 2.0;
    let mut path: *mut GpPath = null_mut();
    if GdipCreatePath(0, &mut path) != 0 || path.is_null() {
        return null_mut();
    }
    GdipAddPathArc(path, x, y, d, d, 180.0, 90.0);
    GdipAddPathArc(path, x + w - d, y, d, d, 270.0, 90.0);
    GdipAddPathArc(path, x + w - d, y + h - d, d, d, 0.0, 90.0);
    GdipAddPathArc(path, x, y + h - d, d, d, 90.0, 90.0);
    GdipClosePathFigure(path);
    path
}

unsafe fn fill_rounded_rect(
    g: *mut GpGraphics,
    brush: *mut GpBrush,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    r: f32,
) {
    let path = create_rounded_rect_path(x, y, w, h, r);
    if !path.is_null() {
        GdipFillPath(g, brush, path);
        GdipDeletePath(path);
    }
}

unsafe fn stroke_rounded_rect(
    g: *mut GpGraphics,
    pen: *mut GpPen,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    r: f32,
) {
    let path = create_rounded_rect_path(x, y, w, h, r);
    if !path.is_null() {
        GdipDrawPath(g, pen, path);
        GdipDeletePath(path);
    }
}

/// Draws a crisp 4-point sparkle (`✦`) centered at `(cx, cy)` with outer radius `r`.
unsafe fn fill_sparkle(g: *mut GpGraphics, brush: *mut GpBrush, cx: f32, cy: f32, r: f32) {
    let k = r * 0.27;
    let pts = [
        (cx, cy - r),
        (cx + k, cy - k),
        (cx + r, cy),
        (cx + k, cy + k),
        (cx, cy + r),
        (cx - k, cy + k),
        (cx - r, cy),
        (cx - k, cy - k),
    ];
    let mut path: *mut GpPath = null_mut();
    if GdipCreatePath(0, &mut path) != 0 || path.is_null() {
        return;
    }
    for i in 0..pts.len() {
        let (x1, y1) = pts[i];
        let (x2, y2) = pts[(i + 1) % pts.len()];
        GdipAddPathLine(path, x1, y1, x2, y2);
    }
    GdipClosePathFigure(path);
    GdipFillPath(g, brush, path);
    GdipDeletePath(path);
}

unsafe fn render_layered(hwnd: HWND) {
    let (phase, text, hint, light, shown_level, elapsed_s, scale, w, h, cur_w, snap_w) = {
        let s = state().lock().unwrap();
        (
            s.phase,
            s.text.clone(),
            s.hint.clone(),
            s.light,
            s.shown_level,
            s.started_at.elapsed().as_secs_f32(),
            s.scale,
            s.canvas_w.max(1),
            s.canvas_h.max(1),
            s.current_pill_w,
            s.snap_width,
        )
    };

    let screen_dc = GetDC(null_mut());
    if screen_dc.is_null() {
        return;
    }
    let mem_dc = CreateCompatibleDC(screen_dc);
    if mem_dc.is_null() {
        ReleaseDC(null_mut(), screen_dc);
        return;
    }

    let bmi = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: w,
            biHeight: -h, // top-down DIB
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB,
            biSizeImage: 0,
            biXPelsPerMeter: 0,
            biYPelsPerMeter: 0,
            biClrUsed: 0,
            biClrImportant: 0,
        },
        bmiColors: [std::mem::zeroed()],
    };

    let mut bits: *mut c_void = null_mut();
    let dib = CreateDIBSection(mem_dc, &bmi, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
    if dib.is_null() || bits.is_null() {
        DeleteDC(mem_dc);
        ReleaseDC(null_mut(), screen_dc);
        return;
    }
    // Start fully transparent.
    std::ptr::write_bytes(bits as *mut u8, 0, (w as usize) * (h as usize) * 4);
    let old_bmp = SelectObject(mem_dc, dib);

    let mut g: *mut GpGraphics = null_mut();
    if GdipCreateFromHDC(mem_dc, &mut g) == 0 && !g.is_null() {
        GdipSetSmoothingMode(g, SmoothingModeHighQuality);
        // AntiAliasGridFit writes clean alpha channels into 32-bit layered DIBs (unlike ClearType).
        GdipSetTextRenderingHint(g, TextRenderingHintAntiAliasGridFit);

        let pal = if light { &LIGHT } else { &DARK };
        let is_ai = is_ai_context(&text, &hint);
        let (display_text, is_placeholder) = resolve_display_text(phase, &text, &hint);

        // Layout metrics in logical pixels (scaled by `scale`).
        let pad_left: f32 = 16.0;
        let sparkle_w: f32 = if is_ai { 16.0 } else { 0.0 }; // 11px sparkle + 5px gap
        let wave_w: f32 = 27.0; // 5 bars * 3px + 4 gaps * 3px
        let gap_wave_text: f32 = 11.0;
        let gap_text_dot: f32 = 12.0;
        let dot_d: f32 = 7.0;
        let pad_right: f32 = 16.0;
        let left_zone = pad_left + sparkle_w + wave_w + gap_wave_text;
        let right_zone = gap_text_dot + dot_d + pad_right;

        // Prepare font & measure exact single-line text width.
        let font_name = wide("Microsoft YaHei UI");
        let mut family: *mut GpFontFamily = null_mut();
        let mut font: *mut GpFont = null_mut();
        let mut measure_fmt: *mut GpStringFormat = null_mut();
        let wide_text: Vec<u16> = display_text.encode_utf16().collect();
        let mut measured_text_logical: f32 = 0.0;

        if GdipCreateFontFamilyFromName(font_name.as_ptr(), null_mut(), &mut family) == 0
            && !family.is_null()
        {
            GdipCreateFont(family, 14.0 * scale, 0, UnitPixel, &mut font);
            GdipCreateStringFormat(0, 0, &mut measure_fmt);
            GdipSetStringFormatFlags(measure_fmt, StringFormatFlagsNoWrap);
            GdipSetStringFormatAlign(measure_fmt, StringAlignmentNear);
            GdipSetStringFormatLineAlign(measure_fmt, StringAlignmentCenter);

            if !wide_text.is_empty() && !font.is_null() && !measure_fmt.is_null() {
                let layout = RectF {
                    X: 0.0,
                    Y: 0.0,
                    Width: 4000.0 * scale,
                    Height: PILL_HEIGHT * scale,
                };
                let mut bounds = RectF {
                    X: 0.0,
                    Y: 0.0,
                    Width: 0.0,
                    Height: 0.0,
                };
                GdipMeasureString(
                    g,
                    wide_text.as_ptr(),
                    wide_text.len() as i32,
                    font,
                    &layout,
                    measure_fmt,
                    &mut bounds,
                    null_mut(),
                    null_mut(),
                );
                measured_text_logical = (bounds.Width / scale).ceil();
            }
        }

        let desired_pill_w =
            (left_zone + measured_text_logical + 4.0 + right_zone).clamp(MIN_PILL_WIDTH, MAX_PILL_WIDTH);
        let pill_w_logical = if snap_w {
            let mut s = state().lock().unwrap();
            s.target_pill_w = desired_pill_w;
            s.current_pill_w = desired_pill_w;
            s.snap_width = false;
            desired_pill_w
        } else {
            let mut s = state().lock().unwrap();
            s.target_pill_w = desired_pill_w;
            cur_w.clamp(MIN_PILL_WIDTH, MAX_PILL_WIDTH)
        };

        let pill_w = pill_w_logical * scale;
        let pill_h = PILL_HEIGHT * scale;
        let pill_x = (w as f32 - pill_w) * 0.5;
        let pill_y = SHADOW_PAD * scale;
        let pill_r = pill_h * 0.5;

        // 1. Soft layered drop shadow under the capsule.
        let shadow_layers: &[(f32, f32, u8)] = if light {
            &[
                (6.0, 4.0, 12),
                (4.0, 2.5, 16),
                (2.0, 1.5, 18),
                (0.8, 0.8, 16),
            ]
        } else {
            &[
                (7.0, 4.5, 18),
                (4.5, 3.0, 24),
                (2.2, 1.5, 28),
                (0.8, 0.8, 22),
            ]
        };
        for &(spread, dy, alpha) in shadow_layers {
            let mut sh_brush: *mut GpSolidFill = null_mut();
            GdipCreateSolidFill(with_alpha(pal.shadow, alpha), &mut sh_brush);
            let sx = pill_x - spread * scale;
            let sy = pill_y + dy * scale - spread * 0.5 * scale;
            let sw = pill_w + spread * 2.0 * scale;
            let sh = pill_h + spread * scale;
            fill_rounded_rect(g, sh_brush as *mut GpBrush, sx, sy, sw, sh, sh * 0.5);
            GdipDeleteBrush(sh_brush as *mut GpBrush);
        }

        // 2. Capsule fill + crisp hairline outline + subtle inner top highlight.
        let mut bg_brush: *mut GpSolidFill = null_mut();
        GdipCreateSolidFill(pal.bg, &mut bg_brush);
        fill_rounded_rect(g, bg_brush as *mut GpBrush, pill_x, pill_y, pill_w, pill_h, pill_r);
        GdipDeleteBrush(bg_brush as *mut GpBrush);

        let ring_color = match phase {
            Phase::Error => pal.error_ring,
            _ if is_ai => with_alpha(pal.ai, if light { 0x66 } else { 0x55 }),
            _ => pal.border,
        };
        let mut ring_pen: *mut GpPen = null_mut();
        GdipCreatePen1(ring_color, 1.0 * scale, UnitPixel, &mut ring_pen);
        stroke_rounded_rect(
            g,
            ring_pen,
            pill_x + 0.5 * scale,
            pill_y + 0.5 * scale,
            pill_w - 1.0 * scale,
            pill_h - 1.0 * scale,
            pill_r - 0.5 * scale,
        );
        GdipDeletePen(ring_pen);

        if !light {
            let mut hi_pen: *mut GpPen = null_mut();
            GdipCreatePen1(pal.highlight, 1.0 * scale, UnitPixel, &mut hi_pen);
            stroke_rounded_rect(
                g,
                hi_pen,
                pill_x + 1.5 * scale,
                pill_y + 1.5 * scale,
                pill_w - 3.0 * scale,
                pill_h - 3.0 * scale,
                pill_r - 1.5 * scale,
            );
            GdipDeletePen(hi_pen);
        }

        // Accent color for waveform & status dot.
        let state_color = match phase {
            Phase::Error => pal.error,
            Phase::Done => pal.ok,
            Phase::Thinking if is_ai => pal.ai,
            Phase::Thinking => pal.warn,
            Phase::Typing if is_ai => pal.ai,
            Phase::Typing => pal.accent_2,
            Phase::Listening if is_ai => pal.ai,
            Phase::Listening => pal.accent,
            Phase::Busy | Phase::Idle => pal.idle,
        };

        // 3. Optional AI sparkle (`✦`) on the left.
        let mut cursor_x = pill_x + pad_left * scale;
        let center_y = pill_y + pill_h * 0.5;
        if is_ai {
            let mut sp_brush: *mut GpSolidFill = null_mut();
            GdipCreateSolidFill(state_color, &mut sp_brush);
            fill_sparkle(g, sp_brush as *mut GpBrush, cursor_x + 5.5 * scale, center_y, 5.8 * scale);
            GdipDeleteBrush(sp_brush as *mut GpBrush);
            cursor_x += sparkle_w * scale;
        }

        // 4. Compact 5-bar animated waveform (center-peaked Siri/ChatGPT style).
        let mut bar_brush: *mut GpSolidFill = null_mut();
        GdipCreateSolidFill(with_alpha(state_color, 238), &mut bar_brush);
        let max_bar_h = 24.0 * scale;
        let bar_w = 3.0 * scale;
        let bar_step = 6.0 * scale;
        const ENVELOPE: [f32; 5] = [0.58, 0.84, 1.00, 0.82, 0.56];
        const BAR_FREQ: [f32; 5] = [8.5, 11.2, 13.4, 10.6, 9.1];
        const BAR_PHASE: [f32; 5] = [0.0, 1.3, 2.5, 3.8, 5.1];
        const REST_SHAPE: [f32; 5] = [0.16, 0.22, 0.28, 0.22, 0.16];

        for i in 0..5 {
            let ratio = match phase {
                Phase::Listening => {
                    if shown_level < 0.03 {
                        // Gentle idle breathing dots while waiting for voice.
                        let breath = 0.5 + 0.5 * (elapsed_s * 3.0 + i as f32 * 0.75).sin();
                        0.13 + 0.05 * breath * ENVELOPE[i]
                    } else {
                        let bounce = 0.68 + 0.32 * (elapsed_s * BAR_FREQ[i] + BAR_PHASE[i]).sin();
                        (0.16 + shown_level * ENVELOPE[i] * bounce * 0.90).clamp(0.16, 1.0)
                    }
                }
                Phase::Thinking => {
                    let wave = 0.5 + 0.5 * (elapsed_s * 6.0 - i as f32 * 0.85).sin();
                    (0.18 + 0.46 * ENVELOPE[i] * wave).clamp(0.16, 0.72)
                }
                Phase::Typing => 0.16 + 0.22 * ENVELOPE[i],
                _ => REST_SHAPE[i],
            };
            let bh = (max_bar_h * ratio).max(bar_w);
            let bx = cursor_x + i as f32 * bar_step;
            let by = center_y - bh * 0.5;
            fill_rounded_rect(g, bar_brush as *mut GpBrush, bx, by, bar_w, bh, 1.5 * scale);
        }
        GdipDeleteBrush(bar_brush as *mut GpBrush);

        // 5. Single-line adaptive text (tail-scrolling with smooth left fade on overflow).
        let text_x = pill_x + left_zone * scale;
        let avail_text_w = (pill_w_logical - left_zone - right_zone).max(20.0) * scale;
        if !wide_text.is_empty() && !font.is_null() && !measure_fmt.is_null() {
            let text_color = if phase == Phase::Error {
                pal.error
            } else if is_placeholder {
                pal.placeholder
            } else if phase == Phase::Typing {
                pal.typing_text
            } else {
                pal.text
            };

            let mut text_brush: *mut GpSolidFill = null_mut();
            GdipCreateSolidFill(text_color, &mut text_brush);

            let measured_px = measured_text_logical * scale;
            let overflows = measured_px > avail_text_w + 1.0;
            let tail_scroll = overflows && phase != Phase::Error;

            GdipSetClipRect(
                g,
                text_x,
                pill_y,
                avail_text_w,
                pill_h,
                CombineModeReplace,
            );

            if tail_scroll {
                // Shift left so the newest words at the end stay right-aligned inside the viewport.
                let overflow_px = measured_px - avail_text_w;
                let layout = RectF {
                    X: text_x - overflow_px,
                    Y: pill_y + 0.5 * scale,
                    Width: measured_px + 12.0 * scale,
                    Height: pill_h,
                };
                GdipDrawString(
                    g,
                    wide_text.as_ptr(),
                    wide_text.len() as i32,
                    font,
                    &layout,
                    measure_fmt,
                    text_brush as *mut GpBrush,
                );

                // Soft left-edge fade gradient so scrolled-off characters dissolve gracefully.
                let fade_w = (22.0 * scale).min(avail_text_w * 0.35);
                let p1 = PointF {
                    X: text_x - 1.0,
                    Y: pill_y,
                };
                let p2 = PointF {
                    X: text_x + fade_w,
                    Y: pill_y,
                };
                let mut grad: *mut GpLineGradient = null_mut();
                if GdipCreateLineBrush(
                    &p1,
                    &p2,
                    pal.bg,
                    with_alpha(pal.bg, 0),
                    WrapModeTileFlipX,
                    &mut grad,
                ) == 0
                    && !grad.is_null()
                {
                    GdipFillRectangle(
                        g,
                        grad as *mut GpBrush,
                        text_x,
                        pill_y + 2.0 * scale,
                        fade_w,
                        pill_h - 4.0 * scale,
                    );
                    GdipDeleteBrush(grad as *mut GpBrush);
                }
            } else {
                GdipSetStringFormatTrimming(measure_fmt, StringTrimmingEllipsisCharacter);
                let layout = RectF {
                    X: text_x,
                    Y: pill_y + 0.5 * scale,
                    Width: avail_text_w,
                    Height: pill_h,
                };
                GdipDrawString(
                    g,
                    wide_text.as_ptr(),
                    wide_text.len() as i32,
                    font,
                    &layout,
                    measure_fmt,
                    text_brush as *mut GpBrush,
                );
            }

            GdipResetClip(g);
            GdipDeleteBrush(text_brush as *mut GpBrush);
        }

        if !measure_fmt.is_null() {
            GdipDeleteStringFormat(measure_fmt);
        }
        if !font.is_null() {
            GdipDeleteFont(font);
        }
        if !family.is_null() {
            GdipDeleteFontFamily(family);
        }

        // 6. Right status dot with subtle breathing halo.
        let dot_px = dot_d * scale;
        let dot_cx = pill_x + pill_w - (pad_right + dot_d * 0.5) * scale;
        let dot_cy = center_y;

        if phase.pulses_dot() {
            let period = if phase == Phase::Thinking { 0.9 } else { 1.5 };
            let wave = 0.5 - 0.5 * (elapsed_s * std::f32::consts::TAU / period).cos();
            let halo_r = (dot_d * 0.5 + 2.2 + 3.2 * wave) * scale;
            let halo_alpha = (56.0 * (1.0 - 0.65 * wave)) as u8;
            let mut halo_brush: *mut GpSolidFill = null_mut();
            GdipCreateSolidFill(with_alpha(state_color, halo_alpha), &mut halo_brush);
            GdipFillEllipse(
                g,
                halo_brush as *mut GpBrush,
                dot_cx - halo_r,
                dot_cy - halo_r,
                halo_r * 2.0,
                halo_r * 2.0,
            );
            GdipDeleteBrush(halo_brush as *mut GpBrush);
        }

        let mut dot_brush: *mut GpSolidFill = null_mut();
        GdipCreateSolidFill(state_color, &mut dot_brush);
        GdipFillEllipse(
            g,
            dot_brush as *mut GpBrush,
            dot_cx - dot_px * 0.5,
            dot_cy - dot_px * 0.5,
            dot_px,
            dot_px,
        );
        GdipDeleteBrush(dot_brush as *mut GpBrush);

        GdipDeleteGraphics(g);
    }

    let size = SIZE { cx: w, cy: h };
    let src_pt = POINT { x: 0, y: 0 };
    let blend = BLENDFUNCTION {
        BlendOp: AC_SRC_OVER as u8,
        BlendFlags: 0,
        SourceConstantAlpha: 255,
        AlphaFormat: AC_SRC_ALPHA as u8,
    };
    UpdateLayeredWindow(
        hwnd,
        screen_dc,
        null(),
        &size,
        mem_dc,
        &src_pt,
        0,
        &blend,
        ULW_ALPHA,
    );

    SelectObject(mem_dc, old_bmp);
    DeleteObject(dib);
    DeleteDC(mem_dc);
    ReleaseDC(null_mut(), screen_dc);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_compact_capsule_copy_for_each_phase() {
        assert_eq!(
            resolve_display_text(Phase::Listening, "", "松开结束"),
            ("聆听中…".to_string(), true)
        );
        assert_eq!(
            resolve_display_text(Phase::Listening, "", "AI 整理 · 松开结束"),
            ("AI 聆听中…".to_string(), true)
        );
        assert_eq!(
            resolve_display_text(Phase::Listening, "你好世界", "松开结束"),
            ("你好世界".to_string(), false)
        );
        assert_eq!(
            resolve_display_text(Phase::Thinking, "原文", "AI 整理中…"),
            ("AI 整理中…".to_string(), false)
        );
        assert_eq!(
            resolve_display_text(Phase::Thinking, "流式文本", "识别中…"),
            ("流式文本".to_string(), false)
        );
        assert_eq!(
            resolve_display_text(Phase::Done, "", "已上屏"),
            ("已上屏".to_string(), false)
        );
        assert_eq!(
            resolve_display_text(Phase::Error, "", "网络连接失败"),
            ("网络连接失败".to_string(), false)
        );
    }

    #[test]
    fn overlay_level_uses_logarithmic_dbfs_curve() {
        assert_eq!(rms_to_overlay_level(0.0), 0.0);
        assert_eq!(rms_to_overlay_level(0.001), 0.0); // <= -52 dBFS noise floor
        let soft = rms_to_overlay_level(0.015); // ~ -36.5 dBFS
        let normal = rms_to_overlay_level(0.06); // ~ -24.4 dBFS
        let loud = rms_to_overlay_level(0.25); // ~ -12 dBFS
        assert!(soft > 0.30 && soft < 0.45, "soft={soft}");
        assert!(normal > 0.60 && normal < 0.75, "normal={normal}");
        assert!(loud > 0.90 && loud <= 1.0, "loud={loud}");
    }
}
