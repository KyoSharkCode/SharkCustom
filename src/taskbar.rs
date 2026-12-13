//! Hides the Windows taskbar while SharkCustom runs and always gives it back:
//! on a normal exit, and through a small watchdog process if SharkCustom crashes.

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

fn taskbars() -> Vec<HWND> {
    let mut v = Vec::new();
    unsafe {
        if let Ok(h) = FindWindowW(w!("Shell_TrayWnd"), PCWSTR::null()) {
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

/// Saves the user's taskbar setting, switches it to auto-hide (so its space is freed)
/// and hides it.
pub fn hide() {
    if !state_file().exists() {
        let _ = std::fs::write(state_file(), appbar_state().to_string());
    }
    set_appbar_state(ABS_AUTOHIDE);
    for h in taskbars() {
        unsafe {
            let _ = ShowWindow(h, SW_HIDE);
        }
    }
}

/// True for the main or a secondary Windows taskbar window.
pub fn is_taskbar(hwnd: HWND) -> bool {
    let mut class = [0u16; 32];
    let n = unsafe { GetClassNameW(hwnd, &mut class) } as usize;
    let class = String::from_utf16_lossy(&class[..n]);
    class == "Shell_TrayWnd" || class == "Shell_SecondaryTrayWnd"
}

/// Hides it again if Windows brought it back (for example after Explorer restarts).
pub fn keep_hidden() {
    for h in taskbars() {
        unsafe {
            if IsWindowVisible(h).as_bool() {
                let _ = ShowWindow(h, SW_HIDE);
            }
        }
    }
}

pub fn show_temporarily() {
    for h in taskbars() {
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
