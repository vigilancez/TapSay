//! Native Win32 + GDI+ floating Dynamic Island status capsule.
//!
//! Uses a per-pixel alpha layered window (`WS_EX_LAYERED` + `UpdateLayeredWindow`) with
//! a fixed maximum transparent canvas so the pill can smoothly animate both its width
//! (`170–560 px`) and height (`46 px` single-line up to 5 wrapped lines, growing upward
//! from a fixed bottom anchor) at 60 fps with soft multi-layer drop shadow and zero
//! window-resize flicker — while keeping zero WebView2 / Chromium overhead in the background.
//!
//! Supports five layouts (`left`, `right`, `bottom`, `top`, `header`) and six live audio
//! visualizers (`wave`, `meter_rgb`, `meter_mono`, `meter_center`, `meter_vertical`,
//! `meter_vertical_mono`, with vertical meters available on `left`/`right`), plus a
//! persistent screen-level live preview driven from Settings → Personalization.

use std::ffi::c_void;
use std::mem::size_of;
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicIsize, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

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
    GdipDeleteStringFormat, GdipDrawPath, GdipDrawString, GdipFillPath, GdipFillRectangle,
    GdipMeasureString, GdipResetClip, GdipSetClipRect, GdipSetSmoothingMode,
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
const MIN_PILL_HEIGHT: f32 = 46.0;
const PILL_CORNER_RADIUS: f32 = MIN_PILL_HEIGHT * 0.5;
const MIN_PILL_WIDTH: f32 = 170.0;
const MAX_PILL_WIDTH: f32 = 560.0;
/// Maximum wrapped text lines shown before vertical tail-scrolling kicks in.
const MAX_VISIBLE_LINES: usize = 5;
/// Symmetric horizontal padding for multi-line wrapped text cards (logical px).
const MULTILINE_PAD_X: f32 = 20.0;

/// Vertical chrome metrics for `Bottom` (Scheme A: text above, centered visualizer below).
const BOTTOM_PAD_TOP: f32 = 14.0;
const BOTTOM_GAP: f32 = 8.0;
const BOTTOM_BAR_H: f32 = 20.0;
const BOTTOM_PAD_BOT: f32 = 11.0;

/// Vertical chrome metrics for `Top` (centered visualizer above, text below).
const TOP_PAD_TOP: f32 = 11.0;
const TOP_BAR_H: f32 = 20.0;
const TOP_GAP: f32 = 8.0;
const TOP_PAD_BOT: f32 = 14.0;

/// Vertical chrome metrics for `Header` (Scheme B: top status bar + text below).
const HEADER_PAD_TOP: f32 = 12.0;
const HEADER_BAR_H: f32 = 20.0;
const HEADER_GAP: f32 = 8.0;
const HEADER_PAD_BOT: f32 = 14.0;

/// Vertical padding for `Left` and `Right` side-centered layouts.
const SIDE_PAD_Y: f32 = 12.0;

/// Fixed maximum logical pill height reserved in the transparent layered canvas
/// (comfortably holds 5 lines of 14 px Microsoft YaHei UI + chrome for both layouts).
const MAX_PILL_HEIGHT: f32 = 166.0;
/// Distance between the pill's bottom edge and the monitor's work-area bottom edge.
const BOTTOM_MARGIN: f32 = 88.0;
/// Transparent margin around the max pill to host the soft drop shadow without clipping.
const SHADOW_PAD: f32 = 18.0;
const CANVAS_WIDTH: f32 = MAX_PILL_WIDTH + SHADOW_PAD * 2.0;
const CANVAS_HEIGHT: f32 = MAX_PILL_HEIGHT + SHADOW_PAD * 2.0;

/// Peak-hold window for LED audio meters (matches studio VU meter in Settings).
const PEAK_HOLD_MS: u64 = 450;

const WM_APP_SHOW: u32 = WM_APP + 1;
const WM_APP_HIDE: u32 = WM_APP + 2;
const WM_APP_REDRAW: u32 = WM_APP + 3;
const TIMER_ANIM: usize = 1;
const HTTRANSPARENT: isize = -1;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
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
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum OverlayLayout {
    /// Full-width wrapped text on top + centered visualizer on bottom.
    Bottom,
    /// Centered visualizer on top + full-width wrapped text below.
    Top,
    /// Top compact status header (visualizer + status label) + full-width wrapped text below.
    Header,
    /// Vertically centered visualizer on the left + wrapped text on the right.
    Left,
    /// Wrapped text on the left + vertically centered visualizer on the right.
    Right,
}

impl OverlayLayout {
    fn parse(s: &str) -> Self {
        match s {
            "bottom" => Self::Bottom,
            "top" => Self::Top,
            "header" => Self::Header,
            "right" => Self::Right,
            _ => Self::Left,
        }
    }

    fn allows_vertical_meter(self) -> bool {
        matches!(self, Self::Left | Self::Right)
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum OverlayVisualizer {
    /// Animated vertical sound wave bars (5 bars compact, 9 bars centered on top/bottom layout).
    Wave,
    /// Studio segmented LED level meter (green -> yellow -> red) with peak hold.
    MeterRgb,
    /// Minimal monochrome segmented LED meter following current state color with peak hold.
    MeterMono,
    /// Center-outward symmetric segmented LED meter (green -> yellow -> red) with dual peak hold.
    MeterCenter,
    /// Vertical studio segmented LED bar (bottom-to-top green -> yellow -> red + peak hold);
    /// only permitted with `OverlayLayout::Left` or `OverlayLayout::Right`.
    MeterVertical,
    /// Vertical monochrome segmented LED bar following state color + peak hold;
    /// only permitted with `OverlayLayout::Left` or `OverlayLayout::Right`.
    MeterVerticalMono,
}

impl OverlayVisualizer {
    fn parse(s: &str) -> Self {
        match s {
            "meter_rgb" => Self::MeterRgb,
            "meter_mono" => Self::MeterMono,
            "meter_center" => Self::MeterCenter,
            "meter_vertical" => Self::MeterVertical,
            "meter_vertical_mono" => Self::MeterVerticalMono,
            _ => Self::Wave,
        }
    }

    fn is_vertical(self) -> bool {
        matches!(self, Self::MeterVertical | Self::MeterVerticalMono)
    }

    fn resolved_for(self, layout: OverlayLayout) -> Self {
        if self.is_vertical() && !layout.allows_vertical_meter() {
            Self::Wave
        } else {
            self
        }
    }

    fn compact_width(self) -> f32 {
        match self {
            Self::Wave => 27.0, // 5 bars * 3px + 4 gaps * 3px
            Self::MeterRgb | Self::MeterMono | Self::MeterCenter => 58.0, // 10 segs * 4px + 9 gaps * 2px
            Self::MeterVertical | Self::MeterVerticalMono => 10.0, // sleek 8px vertical bar + 1px side margin
        }
    }

    fn wide_width(self) -> f32 {
        match self {
            Self::Wave => 51.0, // 9 bars * 3px + 8 gaps * 3px
            Self::MeterRgb | Self::MeterMono | Self::MeterCenter => 142.0, // 24 segs * 4px + 23 gaps * 2px
            Self::MeterVertical | Self::MeterVerticalMono => 10.0,
        }
    }
}

struct OverlayData {
    phase: Phase,
    text: String,
    hint: String,
    light: bool,
    visible: bool,
    layout: OverlayLayout,
    visualizer: OverlayVisualizer,
    preview_active: bool,
    preview_layout: Option<OverlayLayout>,
    preview_visualizer: Option<OverlayVisualizer>,
    target_level: f32,
    shown_level: f32,
    peak_level: f32,
    peak_hold_until: Instant,
    current_pill_w: f32,
    target_pill_w: f32,
    current_pill_h: f32,
    target_pill_h: f32,
    snap_size: bool,
    scale: f32,
    canvas_w: i32,
    canvas_h: i32,
    started_at: Instant,
}

impl Default for OverlayData {
    fn default() -> Self {
        let now = Instant::now();
        Self {
            phase: Phase::Idle,
            text: String::new(),
            hint: String::new(),
            light: false,
            visible: false,
            layout: OverlayLayout::Left,
            visualizer: OverlayVisualizer::Wave,
            preview_active: false,
            preview_layout: None,
            preview_visualizer: None,
            target_level: 0.0,
            shown_level: 0.0,
            peak_level: 0.0,
            peak_hold_until: now,
            current_pill_w: MIN_PILL_WIDTH,
            target_pill_w: MIN_PILL_WIDTH,
            current_pill_h: MIN_PILL_HEIGHT,
            target_pill_h: MIN_PILL_HEIGHT,
            snap_size: true,
            scale: 1.0,
            canvas_w: CANVAS_WIDTH as i32,
            canvas_h: CANVAS_HEIGHT as i32,
            started_at: now,
        }
    }
}

impl OverlayData {
    fn effective_layout(&self) -> OverlayLayout {
        self.preview_layout.unwrap_or(self.layout)
    }

    fn effective_visualizer(&self) -> OverlayVisualizer {
        let layout = self.effective_layout();
        self.preview_visualizer
            .unwrap_or(self.visualizer)
            .resolved_for(layout)
    }

    fn clear_preview(&mut self) {
        self.preview_active = false;
        self.preview_layout = None;
        self.preview_visualizer = None;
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

/// Applies persisted overlay layout & visualizer preferences immediately.
pub fn set_style(layout: &str, visualizer: &str) {
    {
        let mut s = state().lock().unwrap();
        s.layout = OverlayLayout::parse(layout);
        s.visualizer = OverlayVisualizer::parse(visualizer);
    }
    let hwnd = hwnd_global();
    if !hwnd.is_null() {
        unsafe {
            PostMessageW(hwnd, WM_APP_REDRAW, 0, 0);
        }
    }
}

/// Displays a persistent live simulated preview of the real native floating capsule
/// while the Personalization settings tab is active (yields immediately to any real dictation).
pub fn start_preview(app: &AppHandle, mode: &str, layout: &str, visualizer: &str, is_en: bool) {
    let light = crate::theme::current(app) == "light";
    let (sample_text, sample_hint) = match (mode, is_en) {
        ("single", true) => (
            "Let's sync on the new release at 3 PM today.",
            "Release to finish",
        ),
        ("single", false) => ("今天下午三点在会议室同步新版本进度。", "松开结束"),
        ("ai_multiline", true) => (
            "Um, let's meet at three this afternoon to review the release schedule, double-check the installer build, update the website copy, and compare the multi-line floating capsule layouts and audio meters to pick our favorite.",
            "AI Polish · Release to finish",
        ),
        ("ai_multiline", false) => (
            "嗯那个，今天下午三点我们在会议室同步一下新版本的发布计划，顺便确认一下客户端打包流程、官网文案更新，还有悬浮气泡的多行排版和分段电平条样式，看看哪一种搭配在桌面上看着最顺眼。",
            "AI 整理 · 松开结束",
        ),
        (_, true) => (
            "Let's meet at three this afternoon to review the new release schedule, double-check the desktop installer build, update the website copy, and compare the multi-line floating capsule layouts and live audio meters together.",
            "Release to finish",
        ),
        (_, false) => (
            "今天下午三点我们在会议室同步一下新版本的发布计划，顺便确认一下客户端的打包流程、官网文案的更新进度，以及桌面悬浮气泡的自动换行和多种电平条样式效果，大家有其他想法也可以直接提出来一起讨论。",
            "松开结束",
        ),
    };

    let was_visible = {
        let mut s = state().lock().unwrap();
        // Never interrupt a live real dictation session.
        if s.visible && !s.preview_active {
            return;
        }
        let was_vis = s.visible;
        s.light = light;
        s.phase = Phase::Listening;
        s.text = sample_text.to_string();
        s.hint = sample_hint.to_string();
        s.preview_layout = Some(OverlayLayout::parse(layout));
        s.preview_visualizer = Some(OverlayVisualizer::parse(visualizer));
        s.preview_active = true;
        if !was_vis {
            s.snap_size = true;
            s.current_pill_w = MIN_PILL_WIDTH;
            s.target_pill_w = MIN_PILL_WIDTH;
            s.current_pill_h = MIN_PILL_HEIGHT;
            s.target_pill_h = MIN_PILL_HEIGHT;
            s.shown_level = 0.0;
            s.peak_level = 0.0;
        }
        s.visible = true;
        was_vis
    };

    let hwnd = hwnd_global();
    if !hwnd.is_null() {
        unsafe {
            PostMessageW(
                hwnd,
                if was_visible { WM_APP_REDRAW } else { WM_APP_SHOW },
                0,
                0,
            );
        }
    }
}

/// Stops an active preview (no-op if a real dictation session is currently visible).
pub fn stop_preview() {
    let should_hide = {
        let mut s = state().lock().unwrap();
        if !s.preview_active {
            return;
        }
        s.clear_preview();
        s.visible = false;
        s.target_level = 0.0;
        s.peak_level = 0.0;
        s.snap_size = true;
        true
    };
    if should_hide {
        let hwnd = hwnd_global();
        if !hwnd.is_null() {
            unsafe {
                PostMessageW(hwnd, WM_APP_HIDE, 0, 0);
            }
        }
    }
}

pub fn show(app: &AppHandle) {
    let light = crate::theme::current(app) == "light";
    {
        let mut s = state().lock().unwrap();
        s.clear_preview();
        s.light = light;
        if !s.visible {
            s.snap_size = true;
            s.current_pill_w = MIN_PILL_WIDTH;
            s.target_pill_w = MIN_PILL_WIDTH;
            s.current_pill_h = MIN_PILL_HEIGHT;
            s.target_pill_h = MIN_PILL_HEIGHT;
            s.peak_level = 0.0;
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
        s.clear_preview();
        s.visible = false;
        s.target_level = 0.0;
        s.peak_level = 0.0;
        s.snap_size = true;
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
        s.clear_preview();
        s.phase = Phase::parse(phase);
        s.text = text.to_string();
        s.hint = hint.to_string();
        if s.phase != Phase::Listening {
            s.target_level = 0.0;
            s.peak_level = 0.0;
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
    if s.preview_active {
        return;
    }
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

/// Resolves the concise display text shown inside the capsule and whether it is a muted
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
            } else if h.contains("锁定")
                || h.contains("Locked")
                || h.contains("再按一次")
                || h.contains("press again")
            {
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

/// Concise status title rendered in the top bar for `OverlayLayout::Header`.
fn resolve_header_label(phase: Phase, text: &str, hint: &str) -> String {
    let h = hint.trim();
    let ai = is_ai_context(text, h);
    let en = is_english_hint(h);
    match phase {
        Phase::Listening => {
            if h.contains("提前结束") || h.contains("finished early") {
                if en {
                    "Finished early · Release to insert".into()
                } else {
                    "服务端已结束 · 松开上屏".into()
                }
            } else if ai && (h.contains("手机") || h.contains("Phone")) {
                if en {
                    "Phone · AI Polish".into()
                } else {
                    "手机 · AI 整理".into()
                }
            } else if h.contains("手机") || h.contains("Phone") {
                if en {
                    "Phone recording".into()
                } else {
                    "手机录音中".into()
                }
            } else if ai && (h.contains("锁定") || h.contains("Locked")) {
                if en {
                    "AI Polish · Locked".into()
                } else {
                    "AI 整理 · 已锁定".into()
                }
            } else if ai {
                if en {
                    "AI Polish · Listening".into()
                } else {
                    "AI 整理 · 录音中".into()
                }
            } else if h.contains("锁定") || h.contains("Locked") {
                if en {
                    "Locked · Listening".into()
                } else {
                    "已锁定 · 录音中".into()
                }
            } else if en {
                "Listening".into()
            } else {
                "录音中".into()
            }
        }
        Phase::Thinking => {
            if ai {
                if en { "AI Polishing…".into() } else { "AI 整理中…".into() }
            } else if en {
                "Transcribing…".into()
            } else {
                "识别中…".into()
            }
        }
        Phase::Typing => {
            if en { "Inserting…".into() } else { "上屏中…".into() }
        }
        Phase::Done => {
            if en { "Inserted".into() } else { "已上屏".into() }
        }
        Phase::Error => {
            if en { "Error".into() } else { "提示".into() }
        }
        Phase::Busy | Phase::Idle => {
            if en { "Notice".into() } else { "提示".into() }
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
        // Anchor the pill's bottom edge at BOTTOM_MARGIN (88 logical px) above work.bottom;
        // multi-line cards grow smoothly upward inside the fixed transparent canvas.
        let y = work.bottom - ((BOTTOM_MARGIN + MAX_PILL_HEIGHT + SHADOW_PAD) * scale).round() as i32;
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
                    let now = Instant::now();
                    if s.preview_active {
                        // Organic speech-cadence simulation for live persistent preview.
                        let t = s.started_at.elapsed().as_secs_f32();
                        let cadence = (t * 2.2).sin() * 0.5 + 0.5;
                        let burst = if cadence > 0.16 { 1.0 } else { 0.14 };
                        let sim = (0.14
                            + 0.42 * ((t * 5.9).sin() * 0.5 + 0.5)
                            + 0.38 * ((t * 9.7 + 1.2).sin() * 0.5 + 0.5) * burst)
                            .clamp(0.05, 0.96);
                        s.target_level = sim;
                    }

                    let rate = if s.target_level > s.shown_level { 0.48 } else { 0.22 };
                    s.shown_level += (s.target_level - s.shown_level) * rate;
                    s.target_level *= 0.86;
                    if s.shown_level < 0.005 {
                        s.shown_level = 0.0;
                    }

                    if s.shown_level >= s.peak_level {
                        s.peak_level = s.shown_level;
                        s.peak_hold_until = now + Duration::from_millis(PEAK_HOLD_MS);
                    } else if now >= s.peak_hold_until {
                        s.peak_level = (s.peak_level - 0.022).max(s.shown_level);
                    }

                    let diff_w = s.target_pill_w - s.current_pill_w;
                    if diff_w.abs() < 0.6 {
                        s.current_pill_w = s.target_pill_w;
                    } else {
                        s.current_pill_w += diff_w * 0.26;
                    }
                    let diff_h = s.target_pill_h - s.current_pill_h;
                    if diff_h.abs() < 0.6 {
                        s.current_pill_h = s.target_pill_h;
                    } else {
                        s.current_pill_h += diff_h * 0.26;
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
    meter_track: u32,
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
    meter_track: 0x22FF_FFFF,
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
    meter_track: 0x180F_172A,
};

// Studio LED meter palette (green -> yellow -> red, matching Settings mic VU meter).
const LED_GREEN: u32 = 0xFF22_C55E;
const LED_GREEN_PEAK: u32 = 0xFF4A_DE80;
const LED_YELLOW: u32 = 0xFFEA_B308;
const LED_YELLOW_PEAK: u32 = 0xFFFA_CC15;
const LED_RED: u32 = 0xFFEF_4444;
const LED_RED_PEAK: u32 = 0xFFF8_7171;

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

fn rgb_meter_color(ratio: f32, peak: bool) -> u32 {
    if ratio >= 0.84 {
        if peak { LED_RED_PEAK } else { LED_RED }
    } else if ratio >= 0.66 {
        if peak { LED_YELLOW_PEAK } else { LED_YELLOW }
    } else if peak {
        LED_GREEN_PEAK
    } else {
        LED_GREEN
    }
}

/// Renders the chosen audio visualizer (`wave`, `meter_rgb`, `meter_mono`, `meter_center`)
/// inside the logical slot starting at `x_px`, centered vertically at `center_y`.
#[allow(clippy::too_many_arguments)]
unsafe fn draw_visualizer(
    g: *mut GpGraphics,
    pal: &Palette,
    state_color: u32,
    phase: Phase,
    viz: OverlayVisualizer,
    wide_mode: bool,
    shown_level: f32,
    peak_level: f32,
    elapsed_s: f32,
    x_px: f32,
    center_y: f32,
    max_h_logical: f32,
    scale: f32,
) {
    match viz {
        OverlayVisualizer::Wave => {
            let mut bar_brush: *mut GpSolidFill = null_mut();
            GdipCreateSolidFill(with_alpha(state_color, 238), &mut bar_brush);
            let max_bar_h = max_h_logical * scale;
            let bar_w = 3.0 * scale;
            let bar_step = 6.0 * scale;

            const ENV_5: [f32; 5] = [0.58, 0.84, 1.00, 0.82, 0.56];
            const FREQ_5: [f32; 5] = [8.5, 11.2, 13.4, 10.6, 9.1];
            const PHASE_5: [f32; 5] = [0.0, 1.3, 2.5, 3.8, 5.1];
            const REST_5: [f32; 5] = [0.16, 0.22, 0.28, 0.22, 0.16];

            const ENV_9: [f32; 9] = [0.38, 0.56, 0.78, 0.94, 1.00, 0.92, 0.76, 0.54, 0.36];
            const FREQ_9: [f32; 9] = [7.8, 9.4, 11.1, 12.6, 13.8, 12.1, 10.5, 8.9, 7.5];
            const PHASE_9: [f32; 9] = [0.0, 0.9, 1.8, 2.7, 3.6, 4.5, 5.4, 6.3, 7.2];
            const REST_9: [f32; 9] = [0.15, 0.18, 0.22, 0.26, 0.30, 0.26, 0.22, 0.18, 0.15];

            let count = if wide_mode { 9 } else { 5 };
            for i in 0..count {
                let (env, freq, ph, rest) = if wide_mode {
                    (ENV_9[i], FREQ_9[i], PHASE_9[i], REST_9[i])
                } else {
                    (ENV_5[i], FREQ_5[i], PHASE_5[i], REST_5[i])
                };
                let ratio = match phase {
                    Phase::Listening => {
                        if shown_level < 0.03 {
                            let breath = 0.5 + 0.5 * (elapsed_s * 3.0 + i as f32 * 0.65).sin();
                            0.14 + 0.06 * breath * env
                        } else {
                            let bounce = 0.68 + 0.32 * (elapsed_s * freq + ph).sin();
                            (0.16 + shown_level * env * bounce * 0.90).clamp(0.16, 1.0)
                        }
                    }
                    Phase::Thinking => {
                        let wave = 0.5 + 0.5 * (elapsed_s * 6.0 - i as f32 * 0.72).sin();
                        (0.18 + 0.46 * env * wave).clamp(0.16, 0.72)
                    }
                    Phase::Typing => 0.16 + 0.22 * env,
                    _ => rest,
                };
                let bh = (max_bar_h * ratio).max(bar_w);
                let bx = x_px + i as f32 * bar_step;
                let by = center_y - bh * 0.5;
                fill_rounded_rect(g, bar_brush as *mut GpBrush, bx, by, bar_w, bh, 1.5 * scale);
            }
            GdipDeleteBrush(bar_brush as *mut GpBrush);
        }
        OverlayVisualizer::MeterRgb | OverlayVisualizer::MeterMono | OverlayVisualizer::MeterCenter => {
            let count: usize = if wide_mode { 24 } else { 10 };
            let seg_w = 4.0 * scale;
            let seg_gap = 2.0 * scale;
            let seg_step = seg_w + seg_gap;
            let seg_h = if wide_mode { 7.0 * scale } else { 6.5 * scale };
            let seg_y = center_y - seg_h * 0.5;
            let seg_r = 2.0 * scale;

            let is_center = viz == OverlayVisualizer::MeterCenter;
            let is_mono = viz == OverlayVisualizer::MeterMono;
            let half = (count / 2).max(1);

            // Scanning index for Thinking phase so the bar stays visibly alive while transcribing.
            let scan_pos = if phase == Phase::Thinking {
                Some(((elapsed_s * 1.4) % 1.0) * (count as f32))
            } else {
                None
            };

            let peak_slot = if phase == Phase::Listening && peak_level > 0.04 {
                if is_center {
                    Some(((peak_level * half as f32).ceil() as usize).clamp(1, half) - 1)
                } else {
                    Some(((peak_level * count as f32).ceil() as usize).clamp(1, count) - 1)
                }
            } else {
                None
            };

            for i in 0..count {
                let sx = x_px + i as f32 * seg_step;
                let (dist_idx, norm_ratio) = if is_center {
                    let dist = if i < half { half - 1 - i } else { i - half };
                    (dist, (dist as f32 + 0.5) / half as f32)
                } else {
                    (i, (i as f32 + 0.5) / count as f32)
                };

                let color = match phase {
                    Phase::Listening => {
                        let lit = shown_level > 0.02 && norm_ratio <= shown_level;
                        let is_peak = peak_slot == Some(dist_idx) && !lit;
                        if lit {
                            if is_mono {
                                with_alpha(state_color, 232)
                            } else {
                                rgb_meter_color(norm_ratio, false)
                            }
                        } else if is_peak {
                            if is_mono {
                                with_alpha(state_color, 255)
                            } else {
                                rgb_meter_color(norm_ratio, true)
                            }
                        } else {
                            pal.meter_track
                        }
                    }
                    Phase::Thinking => {
                        let pos = scan_pos.unwrap_or(0.0);
                        let d = (i as f32 - pos).abs();
                        let wrap_d = d.min(count as f32 - d);
                        if wrap_d < 2.2 {
                            let a = ((1.0 - wrap_d / 2.2) * 230.0 + 25.0).clamp(40.0, 255.0) as u8;
                            with_alpha(state_color, a)
                        } else {
                            pal.meter_track
                        }
                    }
                    Phase::Typing => {
                        if norm_ratio <= 0.45 {
                            with_alpha(state_color, 210)
                        } else {
                            pal.meter_track
                        }
                    }
                    Phase::Done | Phase::Error => with_alpha(state_color, 210),
                    Phase::Busy | Phase::Idle => pal.meter_track,
                };

                let mut seg_brush: *mut GpSolidFill = null_mut();
                GdipCreateSolidFill(color, &mut seg_brush);
                fill_rounded_rect(g, seg_brush as *mut GpBrush, sx, seg_y, seg_w, seg_h, seg_r);
                GdipDeleteBrush(seg_brush as *mut GpBrush);
            }
        }
        OverlayVisualizer::MeterVertical | OverlayVisualizer::MeterVerticalMono => {
            // Vertical studio segmented LED bar growing upward from bottom to top,
            // dynamically scaling segment count with `max_h_logical` (pill height).
            let is_mono = viz == OverlayVisualizer::MeterVerticalMono;
            let seg_w = 8.0 * scale;
            let seg_h = 3.5 * scale;
            let seg_gap = 2.0 * scale;
            let seg_step = seg_h + seg_gap;
            let avail_h = (max_h_logical.max(24.0)) * scale;
            let count = (((avail_h + seg_gap) / seg_step).floor() as usize).clamp(4, 24);
            let total_h = (count as f32) * seg_h + ((count - 1) as f32) * seg_gap;
            let bar_x = x_px + 1.0 * scale;
            let bottom_y = center_y + total_h * 0.5;
            let seg_r = 1.6 * scale;

            let scan_pos = if phase == Phase::Thinking {
                Some(((elapsed_s * 1.4) % 1.0) * (count as f32))
            } else {
                None
            };

            let peak_slot = if phase == Phase::Listening && peak_level > 0.04 {
                Some(((peak_level * count as f32).ceil() as usize).clamp(1, count) - 1)
            } else {
                None
            };

            for i in 0..count {
                // i = 0 at the bottom, count - 1 at the top.
                let sy = bottom_y - (i as f32) * seg_step - seg_h;
                let norm_ratio = (i as f32 + 0.5) / count as f32;
                let color = match phase {
                    Phase::Listening => {
                        let lit = shown_level > 0.02 && norm_ratio <= shown_level;
                        let is_peak = peak_slot == Some(i) && !lit;
                        if lit {
                            if is_mono {
                                with_alpha(state_color, 232)
                            } else {
                                rgb_meter_color(norm_ratio, false)
                            }
                        } else if is_peak {
                            if is_mono {
                                with_alpha(state_color, 255)
                            } else {
                                rgb_meter_color(norm_ratio, true)
                            }
                        } else {
                            pal.meter_track
                        }
                    }
                    Phase::Thinking => {
                        let pos = scan_pos.unwrap_or(0.0);
                        let d = (i as f32 - pos).abs();
                        let wrap_d = d.min(count as f32 - d);
                        if wrap_d < 2.2 {
                            let a = ((1.0 - wrap_d / 2.2) * 230.0 + 25.0).clamp(40.0, 255.0) as u8;
                            with_alpha(state_color, a)
                        } else {
                            pal.meter_track
                        }
                    }
                    Phase::Typing => {
                        if norm_ratio <= 0.45 {
                            with_alpha(state_color, 210)
                        } else {
                            pal.meter_track
                        }
                    }
                    Phase::Done | Phase::Error => with_alpha(state_color, 210),
                    Phase::Busy | Phase::Idle => pal.meter_track,
                };

                let mut seg_brush: *mut GpSolidFill = null_mut();
                GdipCreateSolidFill(color, &mut seg_brush);
                fill_rounded_rect(g, seg_brush as *mut GpBrush, bar_x, sy, seg_w, seg_h, seg_r);
                GdipDeleteBrush(seg_brush as *mut GpBrush);
            }
        }
    }
}

/// Pure logical layout result computed from GDI+ font metrics.
#[derive(Debug, Clone, Copy, PartialEq)]
struct CapsuleLayout {
    target_w: f32,
    target_h: f32,
    multiline: bool,
    /// Height of the visible text viewport in logical pixels (only used in multi-line mode).
    max_text_h: f32,
}

fn multiline_vertical_chrome(layout: OverlayLayout) -> f32 {
    match layout {
        OverlayLayout::Bottom => BOTTOM_PAD_TOP + BOTTOM_GAP + BOTTOM_BAR_H + BOTTOM_PAD_BOT,
        OverlayLayout::Top => TOP_PAD_TOP + TOP_BAR_H + TOP_GAP + TOP_PAD_BOT,
        OverlayLayout::Header => HEADER_PAD_TOP + HEADER_BAR_H + HEADER_GAP + HEADER_PAD_BOT,
        OverlayLayout::Left | OverlayLayout::Right => SIDE_PAD_Y * 2.0,
    }
}

#[allow(clippy::too_many_arguments)]
fn compute_capsule_layout(
    layout: OverlayLayout,
    single_left_zone: f32,
    single_right_zone: f32,
    single_w: f32,
    single_line_h: f32,
    line_step: f32,
    wrapped_h: f32,
    has_newline: bool,
) -> CapsuleLayout {
    let max_single_text_w = (MAX_PILL_WIDTH - single_left_zone - single_right_zone).max(60.0);
    let chrome_v = multiline_vertical_chrome(layout);
    let max_text_h = (single_line_h + (MAX_VISIBLE_LINES.saturating_sub(1) as f32) * line_step)
        .min(MAX_PILL_HEIGHT - chrome_v);
    let needs_wrap = has_newline || single_w > max_single_text_w;
    if !needs_wrap {
        let target_w = (single_left_zone + single_w + 4.0 + single_right_zone)
            .clamp(MIN_PILL_WIDTH, MAX_PILL_WIDTH);
        CapsuleLayout {
            target_w,
            target_h: MIN_PILL_HEIGHT,
            multiline: false,
            max_text_h,
        }
    } else {
        let visible_h = wrapped_h.max(single_line_h).min(max_text_h);
        let target_h = (visible_h + chrome_v).clamp(MIN_PILL_HEIGHT, MAX_PILL_HEIGHT);
        CapsuleLayout {
            target_w: MAX_PILL_WIDTH,
            target_h,
            multiline: true,
            max_text_h,
        }
    }
}

unsafe fn render_layered(hwnd: HWND) {
    let (
        phase,
        text,
        hint,
        light,
        layout_mode,
        viz_mode,
        shown_level,
        peak_level,
        elapsed_s,
        scale,
        w,
        h,
        cur_w,
        cur_h,
        snap_sz,
    ) = {
        let s = state().lock().unwrap();
        (
            s.phase,
            s.text.clone(),
            s.hint.clone(),
            s.light,
            s.effective_layout(),
            s.effective_visualizer(),
            s.shown_level,
            s.peak_level,
            s.started_at.elapsed().as_secs_f32(),
            s.scale,
            s.canvas_w.max(1),
            s.canvas_h.max(1),
            s.current_pill_w,
            s.current_pill_h,
            s.snap_size,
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
    std::ptr::write_bytes(bits as *mut u8, 0, (w as usize) * (h as usize) * 4);
    let old_bmp = SelectObject(mem_dc, dib);

    let mut g: *mut GpGraphics = null_mut();
    if GdipCreateFromHDC(mem_dc, &mut g) == 0 && !g.is_null() {
        GdipSetSmoothingMode(g, SmoothingModeHighQuality);
        GdipSetTextRenderingHint(g, TextRenderingHintAntiAliasGridFit);

        let pal = if light { &LIGHT } else { &DARK };
        let is_ai = is_ai_context(&text, &hint);
        let (display_text, is_placeholder) = resolve_display_text(phase, &text, &hint);

        // Single-line capsule zones (right status dot removed; symmetric 18 px outer padding).
        let pad_left: f32 = 18.0;
        let pad_right: f32 = 18.0;
        let sparkle_w: f32 = if is_ai { 16.0 } else { 0.0 };
        let compact_viz_w = viz_mode.compact_width();
        let gap_viz_text: f32 = 12.0;
        let side_viz_zone = pad_left + sparkle_w + compact_viz_w + gap_viz_text;
        let (single_left_zone, single_right_zone) = if layout_mode == OverlayLayout::Right {
            (pad_left, side_viz_zone)
        } else {
            (side_viz_zone, pad_right)
        };
        let max_single_text_w = (MAX_PILL_WIDTH - single_left_zone - single_right_zone).max(60.0);
        let multiline_wrap_w = match layout_mode {
            OverlayLayout::Left | OverlayLayout::Right => {
                (MAX_PILL_WIDTH - side_viz_zone - pad_right).max(120.0)
            }
            OverlayLayout::Bottom | OverlayLayout::Top | OverlayLayout::Header => {
                (MAX_PILL_WIDTH - MULTILINE_PAD_X * 2.0).max(120.0)
            }
        };

        // Prepare fonts & measure both single-line width and multi-line wrapped height.
        let font_name = wide("Microsoft YaHei UI");
        let mut family: *mut GpFontFamily = null_mut();
        let mut font: *mut GpFont = null_mut();
        let mut header_font: *mut GpFont = null_mut();
        let mut single_fmt: *mut GpStringFormat = null_mut();
        let mut wrap_fmt: *mut GpStringFormat = null_mut();
        let wide_text: Vec<u16> = display_text.encode_utf16().collect();
        let mut measured_single_w_logical: f32 = 0.0;
        let mut single_line_h_logical: f32 = 21.0;
        let mut line_step_logical: f32 = 20.0;
        let mut measured_wrapped_h_logical: f32 = 21.0;

        if GdipCreateFontFamilyFromName(font_name.as_ptr(), null_mut(), &mut family) == 0
            && !family.is_null()
        {
            GdipCreateFont(family, 14.0 * scale, 0, UnitPixel, &mut font);
            GdipCreateFont(family, 12.0 * scale, 0, UnitPixel, &mut header_font);

            GdipCreateStringFormat(0, 0, &mut single_fmt);
            GdipSetStringFormatFlags(single_fmt, StringFormatFlagsNoWrap);
            GdipSetStringFormatAlign(single_fmt, StringAlignmentNear);
            GdipSetStringFormatLineAlign(single_fmt, StringAlignmentCenter);

            GdipCreateStringFormat(0, 0, &mut wrap_fmt);
            GdipSetStringFormatAlign(wrap_fmt, StringAlignmentNear);
            GdipSetStringFormatLineAlign(wrap_fmt, StringAlignmentNear);

            if !font.is_null() && !wrap_fmt.is_null() {
                let sample1: Vec<u16> = "中Ag".encode_utf16().collect();
                let sample2: Vec<u16> = "中Ag\n中Ag".encode_utf16().collect();
                let probe_rect = RectF {
                    X: 0.0,
                    Y: 0.0,
                    Width: 400.0 * scale,
                    Height: 400.0 * scale,
                };
                let mut b1 = RectF { X: 0.0, Y: 0.0, Width: 0.0, Height: 0.0 };
                let mut b2 = RectF { X: 0.0, Y: 0.0, Width: 0.0, Height: 0.0 };
                GdipMeasureString(
                    g,
                    sample1.as_ptr(),
                    sample1.len() as i32,
                    font,
                    &probe_rect,
                    wrap_fmt,
                    &mut b1,
                    null_mut(),
                    null_mut(),
                );
                GdipMeasureString(
                    g,
                    sample2.as_ptr(),
                    sample2.len() as i32,
                    font,
                    &probe_rect,
                    wrap_fmt,
                    &mut b2,
                    null_mut(),
                    null_mut(),
                );
                if b1.Height > 0.0 {
                    single_line_h_logical = (b1.Height / scale).ceil();
                }
                if b2.Height > b1.Height {
                    line_step_logical = ((b2.Height - b1.Height) / scale).ceil();
                }
            }

            if !wide_text.is_empty() && !font.is_null() && !single_fmt.is_null() {
                let layout = RectF {
                    X: 0.0,
                    Y: 0.0,
                    Width: 8000.0 * scale,
                    Height: MIN_PILL_HEIGHT * scale,
                };
                let mut bounds = RectF { X: 0.0, Y: 0.0, Width: 0.0, Height: 0.0 };
                GdipMeasureString(
                    g,
                    wide_text.as_ptr(),
                    wide_text.len() as i32,
                    font,
                    &layout,
                    single_fmt,
                    &mut bounds,
                    null_mut(),
                    null_mut(),
                );
                measured_single_w_logical = (bounds.Width / scale).ceil();
            }

            if !wide_text.is_empty()
                && !font.is_null()
                && !wrap_fmt.is_null()
                && (measured_single_w_logical > max_single_text_w || display_text.contains('\n'))
            {
                let wrap_rect = RectF {
                    X: 0.0,
                    Y: 0.0,
                    Width: multiline_wrap_w * scale,
                    Height: 4000.0 * scale,
                };
                let mut bounds = RectF { X: 0.0, Y: 0.0, Width: 0.0, Height: 0.0 };
                GdipMeasureString(
                    g,
                    wide_text.as_ptr(),
                    wide_text.len() as i32,
                    font,
                    &wrap_rect,
                    wrap_fmt,
                    &mut bounds,
                    null_mut(),
                    null_mut(),
                );
                measured_wrapped_h_logical = (bounds.Height / scale).ceil();
            }
        }

        let cap = compute_capsule_layout(
            layout_mode,
            single_left_zone,
            single_right_zone,
            measured_single_w_logical,
            single_line_h_logical,
            line_step_logical,
            measured_wrapped_h_logical,
            display_text.contains('\n'),
        );

        let (pill_w_logical, pill_h_logical) = if snap_sz {
            let mut s = state().lock().unwrap();
            s.target_pill_w = cap.target_w;
            s.current_pill_w = cap.target_w;
            s.target_pill_h = cap.target_h;
            s.current_pill_h = cap.target_h;
            s.snap_size = false;
            (cap.target_w, cap.target_h)
        } else {
            let mut s = state().lock().unwrap();
            s.target_pill_w = cap.target_w;
            s.target_pill_h = cap.target_h;
            (
                cur_w.clamp(MIN_PILL_WIDTH, MAX_PILL_WIDTH),
                cur_h.clamp(MIN_PILL_HEIGHT, MAX_PILL_HEIGHT),
            )
        };

        let pill_w = pill_w_logical * scale;
        let pill_h = pill_h_logical * scale;
        let pill_x = (w as f32 - pill_w) * 0.5;
        let pill_y = (h as f32) - SHADOW_PAD * scale - pill_h;
        let pill_r = (PILL_CORNER_RADIUS * scale).min(pill_h * 0.5);

        // 1. Soft layered drop shadow hugging the capsule / card contour.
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
            let sr = (pill_r + spread * 0.5 * scale).min(sh * 0.5);
            fill_rounded_rect(g, sh_brush as *mut GpBrush, sx, sy, sw, sh, sr);
            GdipDeleteBrush(sh_brush as *mut GpBrush);
        }

        // 2. Capsule fill + hairline border + subtle inner highlight.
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

        let text_color = if phase == Phase::Error {
            pal.error
        } else if is_placeholder {
            pal.placeholder
        } else if phase == Phase::Typing {
            pal.typing_text
        } else {
            pal.text
        };

        // 3. Draw layout-specific visualizer + text (no right status dot).
        if cap.multiline {
            let pad_x_px = MULTILINE_PAD_X * scale;
            let wrap_w_px = multiline_wrap_w * scale;
            let wrapped_h_px = measured_wrapped_h_logical * scale;
            let max_viewport_px = cap.max_text_h * scale;
            let side_meter_h = (pill_h_logical - 28.0).max(26.0);

            let (text_x, avail_text_w, viewport_y, viewport_h) = match layout_mode {
                OverlayLayout::Bottom => {
                    // Bottom-centered wide visualizer strip.
                    let wide_viz_w = viz_mode.wide_width();
                    let group_w = (sparkle_w + wide_viz_w) * scale;
                    let mut vx = pill_x + (pill_w - group_w) * 0.5;
                    let bar_cy = pill_y + pill_h - (BOTTOM_PAD_BOT + BOTTOM_BAR_H * 0.5) * scale;

                    if is_ai {
                        let mut sp_brush: *mut GpSolidFill = null_mut();
                        GdipCreateSolidFill(state_color, &mut sp_brush);
                        fill_sparkle(g, sp_brush as *mut GpBrush, vx + 5.5 * scale, bar_cy, 5.4 * scale);
                        GdipDeleteBrush(sp_brush as *mut GpBrush);
                        vx += sparkle_w * scale;
                    }
                    draw_visualizer(
                        g,
                        pal,
                        state_color,
                        phase,
                        viz_mode,
                        true,
                        shown_level,
                        peak_level,
                        elapsed_s,
                        vx,
                        bar_cy,
                        18.0,
                        scale,
                    );

                    let vy = pill_y + BOTTOM_PAD_TOP * scale;
                    let chrome_px = multiline_vertical_chrome(OverlayLayout::Bottom) * scale;
                    let vh = (pill_h - chrome_px).max(single_line_h_logical * scale);
                    (
                        pill_x + pad_x_px,
                        (pill_w - pad_x_px * 2.0).max(40.0),
                        vy,
                        vh,
                    )
                }
                OverlayLayout::Top => {
                    // Top-centered wide visualizer strip (mirror of Bottom).
                    let wide_viz_w = viz_mode.wide_width();
                    let group_w = (sparkle_w + wide_viz_w) * scale;
                    let mut vx = pill_x + (pill_w - group_w) * 0.5;
                    let bar_cy = pill_y + (TOP_PAD_TOP + TOP_BAR_H * 0.5) * scale;

                    if is_ai {
                        let mut sp_brush: *mut GpSolidFill = null_mut();
                        GdipCreateSolidFill(state_color, &mut sp_brush);
                        fill_sparkle(g, sp_brush as *mut GpBrush, vx + 5.5 * scale, bar_cy, 5.4 * scale);
                        GdipDeleteBrush(sp_brush as *mut GpBrush);
                        vx += sparkle_w * scale;
                    }
                    draw_visualizer(
                        g,
                        pal,
                        state_color,
                        phase,
                        viz_mode,
                        true,
                        shown_level,
                        peak_level,
                        elapsed_s,
                        vx,
                        bar_cy,
                        18.0,
                        scale,
                    );

                    let vy = pill_y + (TOP_PAD_TOP + TOP_BAR_H + TOP_GAP) * scale;
                    let chrome_px = multiline_vertical_chrome(OverlayLayout::Top) * scale;
                    let vh = (pill_h - chrome_px).max(single_line_h_logical * scale);
                    (
                        pill_x + pad_x_px,
                        (pill_w - pad_x_px * 2.0).max(40.0),
                        vy,
                        vh,
                    )
                }
                OverlayLayout::Header => {
                    // Top status header: compact visualizer + status label.
                    let mut hx = pill_x + pad_x_px;
                    let header_cy = pill_y + (HEADER_PAD_TOP + HEADER_BAR_H * 0.5) * scale;

                    if is_ai {
                        let mut sp_brush: *mut GpSolidFill = null_mut();
                        GdipCreateSolidFill(state_color, &mut sp_brush);
                        fill_sparkle(g, sp_brush as *mut GpBrush, hx + 5.0 * scale, header_cy, 5.2 * scale);
                        GdipDeleteBrush(sp_brush as *mut GpBrush);
                        hx += sparkle_w * scale;
                    }
                    draw_visualizer(
                        g,
                        pal,
                        state_color,
                        phase,
                        viz_mode,
                        false,
                        shown_level,
                        peak_level,
                        elapsed_s,
                        hx,
                        header_cy,
                        16.0,
                        scale,
                    );
                    hx += (compact_viz_w + 10.0) * scale;

                    let header_label = resolve_header_label(phase, &text, &hint);
                    let wide_hdr: Vec<u16> = header_label.encode_utf16().collect();
                    if !wide_hdr.is_empty() && !header_font.is_null() && !single_fmt.is_null() {
                        let hdr_color = if is_ai || phase == Phase::Error || phase == Phase::Done {
                            state_color
                        } else {
                            pal.placeholder
                        };
                        let mut hdr_brush: *mut GpSolidFill = null_mut();
                        GdipCreateSolidFill(hdr_color, &mut hdr_brush);
                        let hdr_w = (pill_x + pill_w - pad_x_px - hx).max(20.0);
                        let hdr_rect = RectF {
                            X: hx,
                            Y: pill_y + HEADER_PAD_TOP * scale,
                            Width: hdr_w,
                            Height: HEADER_BAR_H * scale,
                        };
                        GdipDrawString(
                            g,
                            wide_hdr.as_ptr(),
                            wide_hdr.len() as i32,
                            header_font,
                            &hdr_rect,
                            single_fmt,
                            hdr_brush as *mut GpBrush,
                        );
                        GdipDeleteBrush(hdr_brush as *mut GpBrush);
                    }

                    let vy = pill_y + (HEADER_PAD_TOP + HEADER_BAR_H + HEADER_GAP) * scale;
                    let chrome_px = multiline_vertical_chrome(OverlayLayout::Header) * scale;
                    let vh = (pill_h - chrome_px).max(single_line_h_logical * scale);
                    (
                        pill_x + pad_x_px,
                        (pill_w - pad_x_px * 2.0).max(40.0),
                        vy,
                        vh,
                    )
                }
                OverlayLayout::Left => {
                    // Left vertically centered visualizer + wrapped text on the right.
                    let mut vx = pill_x + pad_left * scale;
                    let center_y = pill_y + pill_h * 0.5;
                    if is_ai {
                        let mut sp_brush: *mut GpSolidFill = null_mut();
                        GdipCreateSolidFill(state_color, &mut sp_brush);
                        fill_sparkle(g, sp_brush as *mut GpBrush, vx + 5.5 * scale, center_y, 5.6 * scale);
                        GdipDeleteBrush(sp_brush as *mut GpBrush);
                        vx += sparkle_w * scale;
                    }
                    let viz_h = if viz_mode.is_vertical() {
                        side_meter_h
                    } else {
                        22.0
                    };
                    draw_visualizer(
                        g,
                        pal,
                        state_color,
                        phase,
                        viz_mode,
                        false,
                        shown_level,
                        peak_level,
                        elapsed_s,
                        vx,
                        center_y,
                        viz_h,
                        scale,
                    );

                    let tx = pill_x + side_viz_zone * scale;
                    let tw = (pill_w - (side_viz_zone + pad_right) * scale).max(40.0);
                    let vy = pill_y + SIDE_PAD_Y * scale;
                    let vh = (pill_h - SIDE_PAD_Y * 2.0 * scale).max(single_line_h_logical * scale);
                    (tx, tw, vy, vh)
                }
                OverlayLayout::Right => {
                    // Wrapped text on the left + right vertically centered visualizer.
                    let center_y = pill_y + pill_h * 0.5;
                    let mut vx = pill_x + pill_w - (pad_right + compact_viz_w + sparkle_w) * scale;
                    if is_ai {
                        let mut sp_brush: *mut GpSolidFill = null_mut();
                        GdipCreateSolidFill(state_color, &mut sp_brush);
                        fill_sparkle(g, sp_brush as *mut GpBrush, vx + 5.5 * scale, center_y, 5.6 * scale);
                        GdipDeleteBrush(sp_brush as *mut GpBrush);
                        vx += sparkle_w * scale;
                    }
                    let viz_h = if viz_mode.is_vertical() {
                        side_meter_h
                    } else {
                        22.0
                    };
                    draw_visualizer(
                        g,
                        pal,
                        state_color,
                        phase,
                        viz_mode,
                        false,
                        shown_level,
                        peak_level,
                        elapsed_s,
                        vx,
                        center_y,
                        viz_h,
                        scale,
                    );

                    let tx = pill_x + pad_left * scale;
                    let tw = (pill_w - (pad_left + side_viz_zone) * scale).max(40.0);
                    let vy = pill_y + SIDE_PAD_Y * scale;
                    let vh = (pill_h - SIDE_PAD_Y * 2.0 * scale).max(single_line_h_logical * scale);
                    (tx, tw, vy, vh)
                }
            };

            if !wide_text.is_empty() && !font.is_null() && !wrap_fmt.is_null() {
                let mut text_brush: *mut GpSolidFill = null_mut();
                GdipCreateSolidFill(text_color, &mut text_brush);

                let overflows_v =
                    wrapped_h_px > viewport_h + 1.0 && wrapped_h_px > max_viewport_px + 1.0;

                GdipSetClipRect(g, text_x, viewport_y, avail_text_w, viewport_h, CombineModeReplace);

                if overflows_v && phase != Phase::Error {
                    let overflow_y = wrapped_h_px - viewport_h;
                    let layout = RectF {
                        X: text_x,
                        Y: viewport_y - overflow_y,
                        Width: wrap_w_px,
                        Height: wrapped_h_px + line_step_logical * scale,
                    };
                    GdipDrawString(
                        g,
                        wide_text.as_ptr(),
                        wide_text.len() as i32,
                        font,
                        &layout,
                        wrap_fmt,
                        text_brush as *mut GpBrush,
                    );

                    // Soft top-edge vertical fade so scrolled-off lines dissolve cleanly.
                    let fade_h = (18.0 * scale).min(viewport_h * 0.28);
                    let p1 = PointF {
                        X: text_x,
                        Y: viewport_y - 1.0,
                    };
                    let p2 = PointF {
                        X: text_x,
                        Y: viewport_y + fade_h + 1.0,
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
                            viewport_y,
                            avail_text_w,
                            fade_h,
                        );
                        GdipDeleteBrush(grad as *mut GpBrush);
                    }
                } else {
                    if phase == Phase::Error && wrapped_h_px > viewport_h + 1.0 {
                        GdipSetStringFormatTrimming(wrap_fmt, StringTrimmingEllipsisCharacter);
                    }
                    let draw_y = if wrapped_h_px < viewport_h {
                        viewport_y + (viewport_h - wrapped_h_px) * 0.5
                    } else {
                        viewport_y
                    };
                    let layout = RectF {
                        X: text_x,
                        Y: draw_y,
                        Width: wrap_w_px,
                        Height: viewport_h.max(wrapped_h_px),
                    };
                    GdipDrawString(
                        g,
                        wide_text.as_ptr(),
                        wide_text.len() as i32,
                        font,
                        &layout,
                        wrap_fmt,
                        text_brush as *mut GpBrush,
                    );
                }

                GdipResetClip(g);
                GdipDeleteBrush(text_brush as *mut GpBrush);
            }
        } else {
            // Compact single-line capsule: visualizer on left (or right for `OverlayLayout::Right`).
            let center_y = pill_y + pill_h * 0.5;
            let viz_h = if viz_mode.is_vertical() {
                (pill_h_logical - 18.0).max(24.0)
            } else {
                22.0
            };
            let mut cursor_x = if layout_mode == OverlayLayout::Right {
                pill_x + pill_w - (pad_right + compact_viz_w + sparkle_w) * scale
            } else {
                pill_x + pad_left * scale
            };
            if is_ai {
                let mut sp_brush: *mut GpSolidFill = null_mut();
                GdipCreateSolidFill(state_color, &mut sp_brush);
                fill_sparkle(
                    g,
                    sp_brush as *mut GpBrush,
                    cursor_x + 5.5 * scale,
                    center_y,
                    5.8 * scale,
                );
                GdipDeleteBrush(sp_brush as *mut GpBrush);
                cursor_x += sparkle_w * scale;
            }
            draw_visualizer(
                g,
                pal,
                state_color,
                phase,
                viz_mode,
                false,
                shown_level,
                peak_level,
                elapsed_s,
                cursor_x,
                center_y,
                viz_h,
                scale,
            );

            let text_x = pill_x + single_left_zone * scale;
            let avail_text_w = (pill_w_logical - single_left_zone - single_right_zone).max(20.0) * scale;
            if !wide_text.is_empty() && !font.is_null() && !single_fmt.is_null() {
                let mut text_brush: *mut GpSolidFill = null_mut();
                GdipCreateSolidFill(text_color, &mut text_brush);
                GdipSetClipRect(g, text_x, pill_y, avail_text_w, pill_h, CombineModeReplace);
                let layout = RectF {
                    X: text_x,
                    Y: pill_y + 0.5 * scale,
                    Width: (measured_single_w_logical * scale).max(avail_text_w) + 8.0 * scale,
                    Height: pill_h,
                };
                GdipDrawString(
                    g,
                    wide_text.as_ptr(),
                    wide_text.len() as i32,
                    font,
                    &layout,
                    single_fmt,
                    text_brush as *mut GpBrush,
                );
                GdipResetClip(g);
                GdipDeleteBrush(text_brush as *mut GpBrush);
            }
        }

        if !single_fmt.is_null() {
            GdipDeleteStringFormat(single_fmt);
        }
        if !wrap_fmt.is_null() {
            GdipDeleteStringFormat(wrap_fmt);
        }
        if !header_font.is_null() {
            GdipDeleteFont(header_font);
        }
        if !font.is_null() {
            GdipDeleteFont(font);
        }
        if !family.is_null() {
            GdipDeleteFontFamily(family);
        }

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
        assert_eq!(rms_to_overlay_level(0.001), 0.0);
        let soft = rms_to_overlay_level(0.015);
        let normal = rms_to_overlay_level(0.06);
        let loud = rms_to_overlay_level(0.25);
        assert!(soft > 0.30 && soft < 0.45, "soft={soft}");
        assert!(normal > 0.60 && normal < 0.75, "normal={normal}");
        assert!(loud > 0.90 && loud <= 1.0, "loud={loud}");
    }

    #[test]
    fn capsule_layout_supports_bottom_and_header_multiline_capped_at_five_lines() {
        let left = 57.0;
        let right = 18.0;
        let line_h = 21.0;
        let step = 20.0;

        let short = compute_capsule_layout(
            OverlayLayout::Bottom,
            left,
            right,
            60.0,
            line_h,
            step,
            21.0,
            false,
        );
        assert!(!short.multiline);
        assert_eq!(short.target_w, MIN_PILL_WIDTH);
        assert_eq!(short.target_h, MIN_PILL_HEIGHT);

        let three_bottom = compute_capsule_layout(
            OverlayLayout::Bottom,
            left,
            right,
            900.0,
            line_h,
            step,
            61.0,
            false,
        );
        assert!(three_bottom.multiline);
        assert_eq!(three_bottom.target_w, MAX_PILL_WIDTH);
        assert_eq!(
            three_bottom.target_h,
            61.0 + multiline_vertical_chrome(OverlayLayout::Bottom)
        );

        let ten_header = compute_capsule_layout(
            OverlayLayout::Header,
            left,
            right,
            3000.0,
            line_h,
            step,
            201.0,
            false,
        );
        assert!(ten_header.multiline);
        assert_eq!(ten_header.target_w, MAX_PILL_WIDTH);
        assert_eq!(ten_header.max_text_h, 101.0);
        assert_eq!(
            ten_header.target_h,
            101.0 + multiline_vertical_chrome(OverlayLayout::Header)
        );
        assert!(ten_header.target_h <= MAX_PILL_HEIGHT);
    }

    #[test]
    fn parses_layout_and_visualizer_modes_safely() {
        assert_eq!(OverlayLayout::parse("bottom"), OverlayLayout::Bottom);
        assert_eq!(OverlayLayout::parse("top"), OverlayLayout::Top);
        assert_eq!(OverlayLayout::parse("header"), OverlayLayout::Header);
        assert_eq!(OverlayLayout::parse("left"), OverlayLayout::Left);
        assert_eq!(OverlayLayout::parse("right"), OverlayLayout::Right);
        assert_eq!(OverlayLayout::parse("unknown"), OverlayLayout::Left);

        assert_eq!(OverlayVisualizer::parse("wave"), OverlayVisualizer::Wave);
        assert_eq!(
            OverlayVisualizer::parse("meter_rgb"),
            OverlayVisualizer::MeterRgb
        );
        assert_eq!(
            OverlayVisualizer::parse("meter_mono"),
            OverlayVisualizer::MeterMono
        );
        assert_eq!(
            OverlayVisualizer::parse("meter_center"),
            OverlayVisualizer::MeterCenter
        );
        assert_eq!(
            OverlayVisualizer::parse("meter_vertical"),
            OverlayVisualizer::MeterVertical
        );
        assert_eq!(
            OverlayVisualizer::parse("meter_vertical_mono"),
            OverlayVisualizer::MeterVerticalMono
        );
        assert_eq!(OverlayVisualizer::parse("other"), OverlayVisualizer::Wave);

        // Vertical meters are only permitted for Left / Right layouts.
        assert_eq!(
            OverlayVisualizer::MeterVertical.resolved_for(OverlayLayout::Left),
            OverlayVisualizer::MeterVertical
        );
        assert_eq!(
            OverlayVisualizer::MeterVerticalMono.resolved_for(OverlayLayout::Right),
            OverlayVisualizer::MeterVerticalMono
        );
        assert_eq!(
            OverlayVisualizer::MeterVertical.resolved_for(OverlayLayout::Bottom),
            OverlayVisualizer::Wave
        );
        assert_eq!(
            OverlayVisualizer::MeterVerticalMono.resolved_for(OverlayLayout::Top),
            OverlayVisualizer::Wave
        );
        assert_eq!(
            OverlayVisualizer::MeterVertical.resolved_for(OverlayLayout::Header),
            OverlayVisualizer::Wave
        );
    }
}
