//! Lets the Windows key open our launcher instead of Start.
//!
//! A low-level keyboard hook (it runs in our own process; nothing is injected
//! anywhere) watches the Windows key. If it is pressed and released alone, we send
//! a harmless unassigned key in between, which tells Windows it was a combination
//! (so Start stays closed), and ask the main window to open the launcher.
//! Combinations like Win+E or Win+Shift+S keep working as usual. The hook is removed
//! while a game is in full screen. It runs on its own thread so it never waits for
//! the main thread.

use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use windows::Win32::Foundation::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

static TARGET: AtomicIsize = AtomicIsize::new(0);
static MESSAGE: AtomicIsize = AtomicIsize::new(0);
static WIN_DOWN: AtomicBool = AtomicBool::new(false);
static OTHER_KEY: AtomicBool = AtomicBool::new(false);

/// Unassigned virtual key used to "mask" the Windows key.
const MASK_KEY: u16 = 0xE8;

/// Thread that owns the hook (0 = not installed).
static THREAD: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

/// Installs the hook (if not installed). `msg` is posted to `target` on a lone Win press.
///
/// The hook lives on its own small thread with its own message loop, so it always
/// answers at once even while the main thread is busy (building bars, loading
/// icons). Windows lets the key through to Start when a hook answers late, and
/// may drop a hook that keeps doing so.
pub fn enable(target: HWND, msg: u32) {
    TARGET.store(target.0 as isize, Ordering::Relaxed);
    MESSAGE.store(msg as isize, Ordering::Relaxed);
    if THREAD.load(Ordering::Relaxed) != 0 {
        return;
    }
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || unsafe {
        let hinst = GetModuleHandleW(None).unwrap_or_default();
        let hook = match SetWindowsHookExW(WH_KEYBOARD_LL, Some(hook_proc), Some(hinst.into()), 0) {
            Ok(h) => h,
            Err(e) => {
                crate::log!("No pude vigilar la tecla Windows: {e}");
                let _ = tx.send(0);
                return;
            }
        };
        let _ = tx.send(windows::Win32::System::Threading::GetCurrentThreadId());
        let mut m = MSG::default();
        while GetMessageW(&mut m, None, 0, 0).as_bool() {
            let _ = DispatchMessageW(&m);
        }
        let _ = UnhookWindowsHookEx(hook);
    });
    if let Ok(id) = rx.recv() {
        THREAD.store(id, Ordering::Relaxed);
    }
}

pub fn disable() {
    let id = THREAD.swap(0, Ordering::Relaxed);
    if id != 0 {
        unsafe {
            let _ = PostThreadMessageW(id, WM_QUIT, WPARAM(0), LPARAM(0));
        }
    }
    WIN_DOWN.store(false, Ordering::Relaxed);
}

fn send_mask() {
    let key = |flags| INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: VIRTUAL_KEY(MASK_KEY),
                dwFlags: flags,
                ..Default::default()
            },
        },
    };
    let inputs = [key(KEYBD_EVENT_FLAGS(0)), key(KEYEVENTF_KEYUP)];
    unsafe {
        SendInput(&inputs, std::mem::size_of::<INPUT>() as i32);
    }
}

unsafe extern "system" fn hook_proc(code: i32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 {
        let k = unsafe { &*(lp.0 as *const KBDLLHOOKSTRUCT) };
        let injected = k.flags.0 & LLKHF_INJECTED.0 != 0;
        let vk = k.vkCode as u16;
        let down = wp.0 as u32 == WM_KEYDOWN || wp.0 as u32 == WM_SYSKEYDOWN;
        if !injected {
            if vk == VK_LWIN.0 || vk == VK_RWIN.0 {
                if down {
                    if !WIN_DOWN.swap(true, Ordering::Relaxed) {
                        OTHER_KEY.store(false, Ordering::Relaxed);
                    }
                } else if WIN_DOWN.swap(false, Ordering::Relaxed)
                    && !OTHER_KEY.load(Ordering::Relaxed)
                {
                    send_mask();
                    let target = HWND(TARGET.load(Ordering::Relaxed) as *mut _);
                    let msg = MESSAGE.load(Ordering::Relaxed) as u32;
                    unsafe {
                        let _ = PostMessageW(Some(target), msg, WPARAM(0), LPARAM(0));
                    }
                }
            } else if WIN_DOWN.load(Ordering::Relaxed) {
                OTHER_KEY.store(true, Ordering::Relaxed);
            }
        }
    }
    unsafe { CallNextHookEx(None, code, wp, lp) }
}
