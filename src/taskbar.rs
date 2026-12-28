//! Hides the Windows taskbar while SharkCustom runs and always gives it back:
//! on a normal exit, and through a small watchdog process if SharkCustom crashes.
//!
//! `ShowWindow(SW_HIDE)` is not enough on Windows 11: Explorer shows the auto-hidden
//! taskbar again when the mouse rests on the screen edge. Instead the taskbar is made
//! fully transparent and click-through ("ghost"), so even when Explorer pops it up
//! nothing is seen and clicks reach the windows below.

use crate::winutil::wide;
use windows::Win32::Foundation::*;
use windows::Win32::System::Threading::{
    INFINITE, OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject,
};
use windows::Win32::UI::Shell::{
    ABM_GETSTATE, ABM_SETSTATE, ABS_AUTOHIDE, APPBARDATA, SHAppBarMessage,
};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{PCWSTR, w};

fn state_file() -> std::path::PathBuf {
    crate::config::data_dir().join("barra_windows.txt")
}

/// Explorer's taskbars (main and secondary), never SharkCustom's own tray window.
fn taskbars() -> Vec<HWND> {
    let mut v = Vec::new();
    unsafe {
        if let Some(h) = crate::tray::explorer_tray() {
            v.push(h);
        }
        let mut after: Option<HWND> = None;
        while let Ok(h) = FindWindowExW(None, after, w!("Shell_SecondaryTrayWnd"), PCWSTR::null()) {
            if h.is_invalid() {
                break;
            }
            v.push(h);
            after = Some(h);
        }
    }
    v
}

fn appbar_state() -> u32 {
    let Some(&tray) = taskbars().first() else {
        return 0;
    };
    let mut abd = APPBARDATA {
        cbSize: std::mem::size_of::<APPBARDATA>() as u32,
        hWnd: tray,
        ..Default::default()
    };
    unsafe { SHAppBarMessage(ABM_GETSTATE, &mut abd) as u32 }
}

fn set_appbar_state(state: u32) {
    let Some(&tray) = taskbars().first() else {
        return;
    };
    let mut abd = APPBARDATA {
        cbSize: std::mem::size_of::<APPBARDATA>() as u32,
        hWnd: tray,
        lParam: LPARAM(state as isize),
        ..Default::default()
    };
    unsafe { SHAppBarMessage(ABM_SETSTATE, &mut abd) };
}

const GHOST: isize = (WS_EX_LAYERED.0 | WS_EX_TRANSPARENT.0) as isize;

fn is_ghost(h: HWND) -> bool {
    unsafe {
        if GetWindowLongPtrW(h, GWL_EXSTYLE) & GHOST != GHOST {
            return false;
        }
        let mut alpha = 255u8;
        let mut flags = LAYERED_WINDOW_ATTRIBUTES_FLAGS(0);
        GetLayeredWindowAttributes(h, None, Some(&mut alpha), Some(&mut flags)).is_ok()
            && flags.contains(LWA_ALPHA)
            && alpha == 0
    }
}

fn set_ghost(h: HWND, ghost: bool) {
    unsafe {
        let style = GetWindowLongPtrW(h, GWL_EXSTYLE);
        if ghost {
            SetWindowLongPtrW(h, GWL_EXSTYLE, style | GHOST);
            let _ = SetLayeredWindowAttributes(h, COLORREF(0), 0, LWA_ALPHA);
        } else {
            let _ = SetLayeredWindowAttributes(h, COLORREF(0), 255, LWA_ALPHA);
            SetWindowLongPtrW(h, GWL_EXSTYLE, style & !GHOST);
        }
    }
}

/// Saves the user's taskbar setting, switches it to auto-hide (so its space is freed)
/// and makes it invisible.
pub fn hide() {
    if !state_file().exists() {
        let _ = std::fs::write(state_file(), appbar_state().to_string());
    }
    set_appbar_state(ABS_AUTOHIDE);
    for h in taskbars() {
        set_ghost(h, true);
        if !is_ghost(h) {
            log_failure_once();
        }
    }
}

fn is_own(hwnd: HWND) -> bool {
    let mut pid = 0;
    unsafe {
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        pid == windows::Win32::System::Threading::GetCurrentProcessId()
    }
}

/// True for the main or a secondary Windows taskbar window.
pub fn is_taskbar(hwnd: HWND) -> bool {
    let mut class = [0u16; 32];
    let n = unsafe { GetClassNameW(hwnd, &mut class) } as usize;
    let class = String::from_utf16_lossy(&class[..n]);
    (class == "Shell_TrayWnd" || class == "Shell_SecondaryTrayWnd") && !is_own(hwnd)
}

/// Makes it invisible again if Explorer reset it (for example after it restarts or a
/// new monitor gets a taskbar). Cheap: only reads the window style.
pub fn keep_hidden() {
    for h in taskbars() {
        if !is_ghost(h) {
            set_ghost(h, true);
            if !is_ghost(h) {
                log_failure_once();
            }
        }
    }
}

fn log_failure_once() {
    use std::sync::atomic::{AtomicBool, Ordering};
    static LOGGED: AtomicBool = AtomicBool::new(false);
    if !LOGGED.swap(true, Ordering::Relaxed) {
        let err = unsafe { GetLastError() };
        crate::log!("No pude volver invisible la barra de Windows ({err:?})");
    }
}

/// True while the user is using a peeked taskbar: the mouse is over it or it has
/// the keyboard focus.
pub fn in_use() -> bool {
    let mut pt = POINT::default();
    unsafe {
        let _ = GetCursorPos(&mut pt);
        let fg = GetForegroundWindow();
        taskbars().into_iter().any(|h| {
            let mut r = RECT::default();
            let _ = GetWindowRect(h, &mut r);
            h == fg || (pt.x >= r.left && pt.x < r.right && pt.y >= r.top && pt.y < r.bottom)
        })
    }
}

pub fn show_temporarily() {
    for h in taskbars() {
        set_ghost(h, false);
        unsafe {
            let _ = ShowWindow(h, SW_SHOWNA);
        }
    }
}

/// Puts everything back as the user had it.
pub fn restore() {
    let original = std::fs::read_to_string(state_file())
        .ok()
        .and_then(|s| s.trim().parse::<u32>().ok());
    if let Some(state) = original {
        set_appbar_state(state);
        let _ = std::fs::remove_file(state_file());
    }
    for h in taskbars() {
        set_ghost(h, false);
        unsafe {
            let _ = ShowWindow(h, SW_SHOWNA);
        }
    }
}

/// True if a previous run left the taskbar hidden (crash with no watchdog).
pub fn needs_recovery() -> bool {
    state_file().exists()
}

/// Starts `SharkCustom.exe --vigilante <pid>`, which waits for this process to end
/// and then restores the taskbar.
pub fn spawn_watchdog() {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    const DETACHED_PROCESS: u32 = 0x0000_0008;
    let Ok(exe) = std::env::current_exe() else {
        return;
    };
    let pid = std::process::id().to_string();
    if let Err(e) = std::process::Command::new(exe)
        .args(["--vigilante", &pid])
        .creation_flags(CREATE_NO_WINDOW | DETACHED_PROCESS)
        .spawn()
    {
        crate::log!("No pude iniciar el vigilante de la barra de Windows: {e}");
    }
}

/// Body of the watchdog process.
pub fn run_watchdog(pid: u32) {
    unsafe {
        if let Ok(h) = OpenProcess(PROCESS_SYNCHRONIZE, false, pid) {
            WaitForSingleObject(h, INFINITE);
            let _ = CloseHandle(h);
        }
    }
    if needs_recovery() {
        restore();
        crate::log!("Vigilante: barra de Windows restaurada");
    }
}

/// Registered message Explorer broadcasts when it (re)creates the taskbar.
pub fn taskbar_created_msg() -> u32 {
    let name = wide("TaskbarCreated");
    unsafe { RegisterWindowMessageW(PCWSTR(name.as_ptr())) }
}
