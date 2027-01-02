//! Small Win32 helpers: elevation check, overlay window styling and placement.

use std::mem::size_of;
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::Graphics::Dwm::DwmSetWindowAttribute;
use windows_sys::Win32::UI::HiDpi::GetDpiForWindow;
use windows_sys::Win32::UI::Shell::IsUserAnAdmin;
use windows_sys::Win32::UI::WindowsAndMessaging::{GetAncestor, GA_ROOT};

pub fn is_admin() -> bool {
    unsafe { IsUserAnAdmin() != 0 }
}

/// Returns true when the current Windows user UI language is Chinese (Simplified/Traditional).
pub fn is_system_chinese() -> bool {
    #[link(name = "kernel32")]
    extern "system" {
        fn GetUserDefaultUILanguage() -> u16;
    }
    let lang_id = unsafe { GetUserDefaultUILanguage() };
    (lang_id & 0x03FF) == 0x04
}

/// Tauri hands out the webview's HWND; every window-level operation needs the top-level one.
fn root(hwnd: HWND) -> HWND {
    if hwnd.is_null() {
        return hwnd;
    }
    unsafe {
        let ancestor = GetAncestor(hwnd, GA_ROOT);
        if ancestor.is_null() {
            hwnd
        } else {
            ancestor
        }
    }
}

/// Effective DPI scale of the window (1.0 = 96 dpi).
pub fn dpi_scale(hwnd: HWND) -> f64 {
    let hwnd = root(hwnd);
    if hwnd.is_null() {
        return 1.0;
    }
    unsafe {
        let dpi = GetDpiForWindow(hwnd);
        if dpi == 0 {
            1.0
        } else {
            dpi as f64 / 96.0
        }
    }
}

/// Windows 11 rounded corners for a decorated=false popup window.
pub fn round_corners(hwnd: HWND) {
    let hwnd = root(hwnd);
    if hwnd.is_null() {
        return;
    }
    // DWMWA_WINDOW_CORNER_PREFERENCE = 33, DWMWCP_ROUND = 2
    const DWMWA_WINDOW_CORNER_PREFERENCE: u32 = 33;
    let preference: u32 = 2;
    unsafe {
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE,
            &preference as *const u32 as *const core::ffi::c_void,
            size_of::<u32>() as u32,
        );
    }
}

/// Matches the native title bar to the app theme. Windows 11 uses attribute 20, older
/// Windows 10 builds used 19; setting both is harmless.
pub fn set_dark_titlebar(hwnd: HWND, dark: bool) {
    let hwnd = root(hwnd);
    if hwnd.is_null() {
        return;
    }
    const DWMWA_USE_IMMERSIVE_DARK_MODE: u32 = 20;
    const DWMWA_USE_IMMERSIVE_DARK_MODE_LEGACY: u32 = 19;
    let value: u32 = if dark { 1 } else { 0 };
    unsafe {
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_USE_IMMERSIVE_DARK_MODE,
            &value as *const u32 as *const core::ffi::c_void,
            size_of::<u32>() as u32,
        );
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_USE_IMMERSIVE_DARK_MODE_LEGACY,
            &value as *const u32 as *const core::ffi::c_void,
            size_of::<u32>() as u32,
        );
    }
}

/// Paints the native caption a flat colour instead of letting DWM pick the system grey.
///
/// `DWMWA_CAPTION_COLOR` (35), `DWMWA_TEXT_COLOR` (36) and `DWMWA_BORDER_COLOR` (34) only
/// exist on Windows 11 22H2+; older builds ignore them and keep the immersive dark caption.
/// Colors are COLORREF (`0x00BBGGRR`).
pub fn set_caption_color(hwnd: HWND, dark: bool, hide_text: bool) {
    let hwnd = root(hwnd);
    if hwnd.is_null() {
        return;
    }
    const DWMWA_BORDER_COLOR: u32 = 34;
    const DWMWA_CAPTION_COLOR: u32 = 35;
    const DWMWA_TEXT_COLOR: u32 = 36;

    let (background, foreground): (u32, u32) = if dark {
        (0x001B_1B1B, 0x00F0_F0F0) // same grey as the window background, near-white text
    } else {
        (0x00FF_FFFF, 0x0014_1414) // white caption, near-black text
    };
    // Painting the text in the caption colour makes the title invisible while the window
    // keeps its real title for the taskbar and Alt-Tab.
    let foreground = if hide_text { background } else { foreground };
    unsafe {
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_CAPTION_COLOR,
            &background as *const u32 as *const core::ffi::c_void,
            size_of::<u32>() as u32,
        );
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_TEXT_COLOR,
            &foreground as *const u32 as *const core::ffi::c_void,
            size_of::<u32>() as u32,
        );
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_BORDER_COLOR,
            &background as *const u32 as *const core::ffi::c_void,
            size_of::<u32>() as u32,
        );
    }
}


/// Opens a URL with the user's default handler (i.e. the browser).
pub fn shell_open(url: &str) -> Result<(), String> {
    use windows_sys::Win32::UI::Shell::ShellExecuteW;
    use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain(std::iter::once(0)).collect()
    }

    let op = wide("open");
    let target = wide(url);
    let result = unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            op.as_ptr(),
            target.as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            SW_SHOWNORMAL,
        )
    };
    // Values <= 32 are error codes documented for ShellExecuteW.
    if result as isize > 32 {
        Ok(())
    } else {
        Err(format!("ShellExecuteW returned {}", result as isize))
    }
}

/// Launches an executable with UAC elevation (`runas` verb).
pub fn shell_runas(exe: &str, args: &str) -> Result<(), String> {
    use windows_sys::Win32::UI::Shell::ShellExecuteW;
    use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain(std::iter::once(0)).collect()
    }

    let op = wide("runas");
    let target = wide(exe);
    let params = wide(args);
    let result = unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            op.as_ptr(),
            target.as_ptr(),
            if args.is_empty() {
                std::ptr::null()
            } else {
                params.as_ptr()
            },
            std::ptr::null(),
            SW_SHOWNORMAL,
        )
    };
    if result as isize > 32 {
        Ok(())
    } else {
        Err("已取消管理员提权或启动失败".into())
    }
}

/// Raw HWND of the current foreground window (0 when unavailable).
pub fn foreground_hwnd() -> isize {
    use windows_sys::Win32::UI::WindowsAndMessaging::GetForegroundWindow;
    unsafe { GetForegroundWindow() as isize }
}

/// File name of the process owning the foreground window, e.g. `mstsc.exe`.
///
/// Used only for diagnostics: if a trigger key press is not seen at all, the log tells us
/// which application had focus at that moment.
pub fn foreground_exe_name() -> String {
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Threading::{
        OpenProcess, QueryFullProcessImageNameW, PROCESS_QUERY_LIMITED_INFORMATION,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};

    unsafe {
        let hwnd = GetForegroundWindow();
        if hwnd.is_null() {
            return "?".into();
        }
        let mut pid: u32 = 0;
        GetWindowThreadProcessId(hwnd, &mut pid);
        if pid == 0 {
            return "?".into();
        }
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if process.is_null() {
            return format!("pid {pid}");
        }
        let mut buf = [0u16; 1024];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(process, 0, buf.as_mut_ptr(), &mut len);
        CloseHandle(process);
        if ok == 0 {
            return format!("pid {pid}");
        }
        let path = String::from_utf16_lossy(&buf[..len as usize]);
        path.rsplit(['\\', '/']).next().unwrap_or(&path).to_string()
    }
}
