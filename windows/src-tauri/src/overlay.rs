//! Native Win32 + GDI+ floating status bar.
//!
//! Replaces the previous WebView2 overlay so TapSay keeps zero resident Chromium
//! processes in the background (~50-100 MB RAM saved) and shows instantaneously with
//! no off-screen warm-up hack.
//!
//! The window is an opaque WS_POPUP with Windows 11 DWM rounded corners, click-through
//! (`WS_EX_TRANSPARENT`), non-activating (`WS_EX_NOACTIVATE` + `SW_SHOWNOACTIVATE`),
//! and double-buffered GDI+ rendering (anti-aliased shapes + ClearType text).

use std::ffi::c_void;
use std::mem::size_of;
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicIsize, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::Instant;

use tauri::{AppHandle, WebviewWindow};
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{
    BeginPaint, BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, DeleteDC, DeleteObject,
    EndPaint, GetMonitorInfoW, InvalidateRect, MonitorFromPoint, MonitorFromWindow, SelectObject,
    MONITORINFO, MONITOR_DEFAULTTOPRIMARY, MONITOR_DEFAULTTONEAREST, PAINTSTRUCT, SRCCOPY,
};
use windows_sys::Win32::Graphics::GdiPlus::{
    GdipAddPathArc, GdipClosePathFigure, GdipCreateFont, GdipCreateFontFamilyFromName,
    GdipCreateFromHDC, GdipCreatePath, GdipCreatePen1, GdipCreateSolidFill, GdipCreateStringFormat,
    GdipDeleteBrush, GdipDeleteFont, GdipDeleteFontFamily, GdipDeleteGraphics, GdipDeletePath,
    GdipDeletePen, GdipDeleteStringFormat, GdipDrawArc, GdipDrawEllipse, GdipDrawLine,
    GdipDrawRectangle, GdipDrawString, GdipFillEllipse, GdipFillPath, GdipFillRectangle,
    GdipSetPenEndCap, GdipSetPenStartCap, GdipSetSmoothingMode, GdipSetStringFormatAlign,
    GdipSetStringFormatFlags, GdipSetStringFormatLineAlign, GdipSetStringFormatTrimming,
    GdipSetTextRenderingHint, GdiplusShutdown, GdiplusStartup, GdiplusStartupInput, GpBrush,
    GpFont, GpFontFamily, GpGraphics, GpPath, GpPen, GpSolidFill, GpStringFormat, LineCapRound,
    RectF, SmoothingModeHighQuality, StringAlignmentNear, StringFormatFlagsNoWrap,
    StringTrimmingEllipsisCharacter, TextRenderingHintClearTypeGridFit, UnitPixel,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DispatchMessageW, GetForegroundWindow, GetMessageW,
    KillTimer, PostMessageW, RegisterClassW, SetTimer, SetWindowPos, ShowWindow, TranslateMessage,
    CS_HREDRAW, CS_VREDRAW, HWND_TOPMOST, MSG, SWP_NOACTIVATE, SW_HIDE, SW_SHOWNOACTIVATE,
    WM_APP, WM_ERASEBKGND, WM_NCHITTEST, WM_PAINT, WM_TIMER, WNDCLASSW, WS_EX_NOACTIVATE,
    WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
};

use crate::winx;

/// Logical size of the bar in 96-DPI pixels.
const LOGICAL_WIDTH: f32 = 720.0;
const LOGICAL_HEIGHT: f32 = 116.0;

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

    fn shows_placeholder(self) -> bool {
        matches!(self, Self::Listening | Self::Thinking | Self::Typing)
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
    }
    let hwnd = hwnd_global();
    if !hwnd.is_null() {
        unsafe {
            PostMessageW(hwnd, WM_APP_HIDE, 0, 0);
        }
    }
}

/// phase: listening | thinking | typing | done | error | busy | idle
pub fn emit_state(_app: &AppHandle, phase: &str, text: &str, hint: &str) {
    {
        let mut s = state().lock().unwrap();
        s.phase = Phase::parse(phase);
        s.text = text.to_string();
        s.hint = hint.to_string();
        if s.phase != Phase::Listening {
            s.target_level = 0.0;
        }
    }
    let hwnd = hwnd_global();
    if !hwnd.is_null() {
        unsafe {
            PostMessageW(hwnd, WM_APP_REDRAW, 0, 0);
        }
    }
}

pub fn emit_level(_app: &AppHandle, level: f32) {
    let mut s = state().lock().unwrap();
    let scaled = (level * 11.0).clamp(0.0, 1.0);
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
        let ex_style =
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TRANSPARENT;
        let hwnd = CreateWindowExW(
            ex_style,
            class_name.as_ptr(),
            title.as_ptr(),
            WS_POPUP,
            0,
            0,
            LOGICAL_WIDTH as i32,
            LOGICAL_HEIGHT as i32,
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

        winx::round_corners(hwnd);
        OVERLAY_HWND.store(hwnd as isize, Ordering::Release);

        let mut msg: MSG = std::mem::zeroed();
        while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }

        GdiplusShutdown(gdiplus_token);
    }
}

/// Sizes and places the overlay on the monitor owning the current foreground window.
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

    let w = (LOGICAL_WIDTH * scale).round() as i32;
    let h = (LOGICAL_HEIGHT * scale).round() as i32;

    let mut info: MONITORINFO = std::mem::zeroed();
    info.cbSize = size_of::<MONITORINFO>() as u32;
    if GetMonitorInfoW(monitor, &mut info) != 0 {
        let work = info.rcWork;
        let work_w = work.right - work.left;
        let x = work.left + (work_w - w) / 2;
        let margin = (88.0 * scale).round() as i32;
        let y = work.bottom - h - margin;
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
            winx::round_corners(hwnd);
            SetTimer(hwnd, TIMER_ANIM, 16, None);
            ShowWindow(hwnd, SW_SHOWNOACTIVATE);
            InvalidateRect(hwnd, null(), 0);
            0
        }
        WM_APP_HIDE => {
            KillTimer(hwnd, TIMER_ANIM);
            ShowWindow(hwnd, SW_HIDE);
            0
        }
        WM_APP_REDRAW => {
            InvalidateRect(hwnd, null(), 0);
            0
        }
        WM_TIMER => {
            if wparam == TIMER_ANIM {
                let mut s = state().lock().unwrap();
                s.shown_level += (s.target_level - s.shown_level) * 0.30;
                s.target_level *= 0.90;
                if s.visible {
                    drop(s);
                    InvalidateRect(hwnd, null(), 0);
                }
            }
            0
        }
        WM_PAINT => {
            paint_window(hwnd);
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
    text: u32,
    typing_text: u32,
    placeholder: u32,
    muted: u32,
    accent: u32,
    accent_2: u32,
    accent_soft: u32,
    accent_line: u32,
    warn: u32,
    warn_soft: u32,
    warn_line: u32,
    ok: u32,
    ok_soft: u32,
    ok_line: u32,
    error: u32,
    error_soft: u32,
    error_line: u32,
    error_ring: u32,
    idle: u32,
}

const DARK: Palette = Palette {
    bg: 0xFF23_2323,
    border: 0x14FF_FFFF,
    highlight: 0x10FF_FFFF,
    text: 0xFFF0_F0F0,
    typing_text: 0xFFD0_D0D0,
    placeholder: 0xFF7A_7A7A,
    muted: 0xFF9A_9A9A,
    accent: 0xFFD8_D8D8,
    accent_2: 0xFFD8_D8D8,
    accent_soft: 0x14FF_FFFF,
    accent_line: 0x29FF_FFFF,
    warn: 0xFFFB_BF24,
    warn_soft: 0x1AFB_BF24,
    warn_line: 0x38FB_BF24,
    ok: 0xFF34_D399,
    ok_soft: 0x1F34_D399,
    ok_line: 0x4034_D399,
    error: 0xFFF8_7171,
    error_soft: 0x1FF8_7171,
    error_line: 0x40F8_7171,
    error_ring: 0x59F8_7171,
    idle: 0xFF94_A3B8,
};

const LIGHT: Palette = Palette {
    bg: 0xFFF6_F9FE,
    border: 0x290B_57D0,
    highlight: 0xE6FF_FFFF,
    text: 0xFF16_202E,
    typing_text: 0xFF10_336E,
    placeholder: 0xFF93_A1B6,
    muted: 0xFF5B_6B84,
    accent: 0xFF0F_766E,
    accent_2: 0xFF0B_57D0,
    accent_soft: 0x1A0F_766E,
    accent_line: 0x3D0F_766E,
    warn: 0xFFB2_6A00,
    warn_soft: 0x1AB2_6A00,
    warn_line: 0x3DB2_6A00,
    ok: 0xFF1B_7F4B,
    ok_soft: 0x1A1B_7F4B,
    ok_line: 0x3D1B_7F4B,
    error: 0xFFB3_261E,
    error_soft: 0x14B3_261E,
    error_line: 0x3DB3_261E,
    error_ring: 0x4DB3_261E,
    idle: 0xFF5B_6B84,
};

fn with_alpha(argb: u32, alpha: u8) -> u32 {
    (argb & 0x00FF_FFFF) | ((alpha as u32) << 24)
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
    let r = r.min(w * 0.5).min(h * 0.5);
    let d = r * 2.0;
    let mut path: *mut GpPath = null_mut();
    if GdipCreatePath(0, &mut path) != 0 || path.is_null() {
        return;
    }
    GdipAddPathArc(path, x, y, d, d, 180.0, 90.0);
    GdipAddPathArc(path, x + w - d, y, d, d, 270.0, 90.0);
    GdipAddPathArc(path, x + w - d, y + h - d, d, d, 0.0, 90.0);
    GdipAddPathArc(path, x, y + h - d, d, d, 90.0, 90.0);
    GdipClosePathFigure(path);
    GdipFillPath(g, brush, path);
    GdipDeletePath(path);
}

unsafe fn paint_window(hwnd: HWND) {
    let mut ps: PAINTSTRUCT = std::mem::zeroed();
    let hdc = BeginPaint(hwnd, &mut ps);
    if hdc.is_null() {
        return;
    }

    let mut rc: RECT = std::mem::zeroed();
    windows_sys::Win32::UI::WindowsAndMessaging::GetClientRect(hwnd, &mut rc);
    let w = (rc.right - rc.left).max(1);
    let h = (rc.bottom - rc.top).max(1);

    // Double-buffered off-screen DC eliminates any flicker during 60 fps animation.
    let mem_dc = CreateCompatibleDC(hdc);
    let mem_bmp = CreateCompatibleBitmap(hdc, w, h);
    let old_bmp = SelectObject(mem_dc, mem_bmp as *mut c_void);

    let (phase, text, hint, light, shown_level, elapsed_s) = {
        let s = state().lock().unwrap();
        (
            s.phase,
            s.text.clone(),
            s.hint.clone(),
            s.light,
            s.shown_level,
            s.started_at.elapsed().as_secs_f32(),
        )
    };

    let mut g: *mut GpGraphics = null_mut();
    if GdipCreateFromHDC(mem_dc, &mut g) == 0 && !g.is_null() {
        GdipSetSmoothingMode(g, SmoothingModeHighQuality);
        GdipSetTextRenderingHint(g, TextRenderingHintClearTypeGridFit);

        let scale = w as f32 / LOGICAL_WIDTH;
        let pal = if light { &LIGHT } else { &DARK };

        // 1. Background & subtle inner border.
        let mut bg_brush: *mut GpSolidFill = null_mut();
        GdipCreateSolidFill(pal.bg, &mut bg_brush);
        GdipFillRectangle(g, bg_brush as *mut GpBrush, 0.0, 0.0, w as f32, h as f32);
        GdipDeleteBrush(bg_brush as *mut GpBrush);

        let ring_color = if phase == Phase::Error {
            pal.error_ring
        } else {
            pal.border
        };
        let mut ring_pen: *mut GpPen = null_mut();
        GdipCreatePen1(ring_color, 1.0 * scale, UnitPixel, &mut ring_pen);
        GdipDrawRectangle(
            g,
            ring_pen,
            0.5 * scale,
            0.5 * scale,
            w as f32 - 1.0 * scale,
            h as f32 - 1.0 * scale,
        );
        GdipDeletePen(ring_pen);

        let mut hi_pen: *mut GpPen = null_mut();
        GdipCreatePen1(pal.highlight, 1.0 * scale, UnitPixel, &mut hi_pen);
        GdipDrawLine(g, hi_pen, 0.0, 0.5 * scale, w as f32, 0.5 * scale);
        GdipDeletePen(hi_pen);

        // 2. Mic badge (38x38 circle at x=20, centered vertically).
        let (mic_fg, mic_bg, mic_line) = match phase {
            Phase::Thinking => (pal.warn, pal.warn_soft, pal.warn_line),
            Phase::Done => (pal.ok, pal.ok_soft, pal.ok_line),
            Phase::Error => (pal.error, pal.error_soft, pal.error_line),
            _ => (pal.accent, pal.accent_soft, pal.accent_line),
        };
        let mic_size = 38.0 * scale;
        let mic_x = 20.0 * scale;
        let mic_y = (h as f32 - mic_size) * 0.5;

        let mut mic_bg_brush: *mut GpSolidFill = null_mut();
        GdipCreateSolidFill(mic_bg, &mut mic_bg_brush);
        GdipFillEllipse(g, mic_bg_brush as *mut GpBrush, mic_x, mic_y, mic_size, mic_size);
        GdipDeleteBrush(mic_bg_brush as *mut GpBrush);

        let mut mic_line_pen: *mut GpPen = null_mut();
        GdipCreatePen1(mic_line, 1.0 * scale, UnitPixel, &mut mic_line_pen);
        GdipDrawEllipse(g, mic_line_pen, mic_x, mic_y, mic_size, mic_size);
        GdipDeletePen(mic_line_pen);

        // Vector microphone glyph centered inside badge (24x24 -> 19x19 scaled).
        let cx = mic_x + mic_size * 0.5;
        let cy = mic_y + mic_size * 0.5;
        let u = (19.0 / 24.0) * scale;

        let mut mic_fg_brush: *mut GpSolidFill = null_mut();
        GdipCreateSolidFill(mic_fg, &mut mic_fg_brush);
        fill_rounded_rect(
            g,
            mic_fg_brush as *mut GpBrush,
            cx - 3.5 * u,
            cy - 9.0 * u,
            7.0 * u,
            12.0 * u,
            3.5 * u,
        );
        GdipDeleteBrush(mic_fg_brush as *mut GpBrush);

        let mut mic_stroke: *mut GpPen = null_mut();
        GdipCreatePen1(mic_fg, 1.8 * u, UnitPixel, &mut mic_stroke);
        GdipSetPenStartCap(mic_stroke, LineCapRound);
        GdipSetPenEndCap(mic_stroke, LineCapRound);
        GdipDrawArc(
            g,
            mic_stroke,
            cx - 6.5 * u,
            cy - 7.0 * u,
            13.0 * u,
            13.0 * u,
            0.0,
            180.0,
        );
        GdipDrawLine(g, mic_stroke, cx, cy + 6.0 * u, cx, cy + 9.0 * u);
        GdipDeletePen(mic_stroke);

        // 3. 5-bar waveform meter (x=72, width=46, height=26).
        let bar_color = if phase == Phase::Thinking {
            pal.warn
        } else {
            pal.accent
        };
        let mut bar_brush: *mut GpSolidFill = null_mut();
        GdipCreateSolidFill(with_alpha(bar_color, 230), &mut bar_brush);
        let bars_x = 72.0 * scale + 7.0 * scale; // centered within 46px box (5*4 + 4*3 = 32px)
        let max_bar_h = 26.0 * scale;
        let bar_w = 4.0 * scale;
        let bar_step = 7.0 * scale;
        let anim_t = elapsed_s / 0.15;

        for i in 0..5 {
            let ratio = match phase {
                Phase::Listening => {
                    let wobble = 0.7 + 0.3 * (anim_t + i as f32 * 0.85).sin();
                    (shown_level * wobble).clamp(0.16, 1.0)
                }
                Phase::Thinking => 0.35,
                _ => 0.16,
            };
            let bh = max_bar_h * ratio;
            let bx = bars_x + i as f32 * bar_step;
            let by = (h as f32 - bh) * 0.5;
            fill_rounded_rect(g, bar_brush as *mut GpBrush, bx, by, bar_w, bh, 2.0 * scale);
        }
        GdipDeleteBrush(bar_brush as *mut GpBrush);

        // 4. Primary text + hint text (x=132..677).
        let font_name = wide("Microsoft YaHei UI");
        let mut family: *mut GpFontFamily = null_mut();
        if GdipCreateFontFamilyFromName(font_name.as_ptr(), null_mut(), &mut family) == 0
            && !family.is_null()
        {
            let text_x = 132.0 * scale;
            let text_w = (LOGICAL_WIDTH - 132.0 - 43.0) * scale;

            let (display_text, text_color) = if !text.is_empty() {
                let color = if phase == Phase::Typing {
                    pal.typing_text
                } else {
                    pal.text
                };
                (text.as_str(), color)
            } else if phase.shows_placeholder() {
                ("正在聆听…", pal.placeholder)
            } else {
                ("", pal.text)
            };

            let has_main = !display_text.is_empty();
            let has_hint = !hint.is_empty();

            // Vertically center the text stack inside the 116px bar.
            let main_y = if has_main && has_hint {
                26.0 * scale
            } else {
                44.0 * scale
            };
            let hint_y = if has_main { 74.0 * scale } else { 48.0 * scale };

            if has_main {
                let mut font: *mut GpFont = null_mut();
                let mut fmt: *mut GpStringFormat = null_mut();
                let mut brush: *mut GpSolidFill = null_mut();
                GdipCreateFont(family, 15.0 * scale, 0, UnitPixel, &mut font);
                GdipCreateStringFormat(0, 0, &mut fmt);
                GdipSetStringFormatAlign(fmt, StringAlignmentNear);
                GdipSetStringFormatLineAlign(fmt, StringAlignmentNear);
                GdipSetStringFormatTrimming(fmt, StringTrimmingEllipsisCharacter);
                GdipCreateSolidFill(text_color, &mut brush);

                let wide_text: Vec<u16> = display_text.encode_utf16().collect();
                let layout = RectF {
                    X: text_x,
                    Y: main_y,
                    Width: text_w,
                    Height: 46.0 * scale,
                };
                GdipDrawString(
                    g,
                    wide_text.as_ptr(),
                    wide_text.len() as i32,
                    font,
                    &layout,
                    fmt,
                    brush as *mut GpBrush,
                );

                GdipDeleteBrush(brush as *mut GpBrush);
                GdipDeleteStringFormat(fmt);
                GdipDeleteFont(font);
            }

            if has_hint {
                let mut font: *mut GpFont = null_mut();
                let mut fmt: *mut GpStringFormat = null_mut();
                let mut brush: *mut GpSolidFill = null_mut();
                GdipCreateFont(family, 11.5 * scale, 0, UnitPixel, &mut font);
                GdipCreateStringFormat(0, 0, &mut fmt);
                GdipSetStringFormatAlign(fmt, StringAlignmentNear);
                GdipSetStringFormatLineAlign(fmt, StringAlignmentNear);
                GdipSetStringFormatFlags(fmt, StringFormatFlagsNoWrap);
                GdipSetStringFormatTrimming(fmt, StringTrimmingEllipsisCharacter);
                GdipCreateSolidFill(pal.muted, &mut brush);

                let wide_hint: Vec<u16> = hint.encode_utf16().collect();
                let layout = RectF {
                    X: text_x,
                    Y: hint_y,
                    Width: text_w,
                    Height: 20.0 * scale,
                };
                GdipDrawString(
                    g,
                    wide_hint.as_ptr(),
                    wide_hint.len() as i32,
                    font,
                    &layout,
                    fmt,
                    brush as *mut GpBrush,
                );

                GdipDeleteBrush(brush as *mut GpBrush);
                GdipDeleteStringFormat(fmt);
                GdipDeleteFont(font);
            }

            GdipDeleteFontFamily(family);
        }

        // 5. Status dot with subtle pulse halo on the right.
        let dot_color = match phase {
            Phase::Thinking => pal.warn,
            Phase::Typing => pal.accent_2,
            Phase::Done => pal.ok,
            Phase::Error => pal.error,
            Phase::Busy | Phase::Idle => pal.idle,
            Phase::Listening => pal.accent,
        };
        let dot_d = 9.0 * scale;
        let dot_cx = (LOGICAL_WIDTH - 20.0 - 4.5) * scale;
        let dot_cy = h as f32 * 0.5;

        if phase.pulses_dot() {
            let period = if phase == Phase::Thinking { 0.9 } else { 1.6 };
            let wave = 0.5 - 0.5 * (elapsed_s * std::f32::consts::TAU / period).cos();
            let halo_r = (4.5 + 3.0 + 4.0 * wave) * scale;
            let halo_alpha = (36.0 * (1.0 - 0.65 * wave)) as u8;
            let mut halo_brush: *mut GpSolidFill = null_mut();
            GdipCreateSolidFill(with_alpha(dot_color, halo_alpha), &mut halo_brush);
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
        GdipCreateSolidFill(dot_color, &mut dot_brush);
        GdipFillEllipse(
            g,
            dot_brush as *mut GpBrush,
            dot_cx - dot_d * 0.5,
            dot_cy - dot_d * 0.5,
            dot_d,
            dot_d,
        );
        GdipDeleteBrush(dot_brush as *mut GpBrush);

        GdipDeleteGraphics(g);
    }

    BitBlt(hdc, 0, 0, w, h, mem_dc, 0, 0, SRCCOPY);
    SelectObject(mem_dc, old_bmp);
    DeleteObject(mem_bmp as *mut c_void);
    DeleteDC(mem_dc);
    EndPaint(hwnd, &ps);
}
