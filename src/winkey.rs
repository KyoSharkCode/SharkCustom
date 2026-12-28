//! Our keyboard shortcuts: the Windows key opens our launcher instead of Start,
//! Win+1…9 the bar's apps, Alt+Tab our window switcher, Win+V the clipboard history
//! and Win+Shift+T "copy text from the screen".
//!
//! A low-level keyboard hook (it runs in our own process; nothing is injected
//! anywhere) watches those keys. If the Windows key is pressed and released alone, we
//! send a harmless unassigned key in between, which tells Windows it was a combination
//! (so Start stays closed), and ask the main window to open the launcher. Other
//! combinations like Win+E or Win+Shift+S keep working as usual. The hook is removed
//! while a game is in full screen. It runs on its own thread so it never waits for
//! the main thread.

use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU32, Ordering};
use windows::Win32::Foundation::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

/// Lone Windows key (launcher) and Win+1…9.
pub const WINKEY: u32 = 1;
/// Alt+Tab.
pub const ALTTAB: u32 = 2;
/// Win+V.
pub const CLIPBOARD: u32 = 4;
/// Win+Shift+T.
pub const SNIP: u32 = 8;

static TARGET: AtomicIsize = AtomicIsize::new(0);
static MESSAGE: AtomicIsize = AtomicIsize::new(0);
static FEATURES: AtomicU32 = AtomicU32::new(0);
static WIN_DOWN: AtomicBool = AtomicBool::new(false);
static OTHER_KEY: AtomicBool = AtomicBool::new(false);
/// A Win+key was taken by us while Win is held.
static TOOK_KEY: AtomicBool = AtomicBool::new(false);
/// Alt is held and our switcher is open.
static SWITCHING: AtomicBool = AtomicBool::new(false);

/// Unassigned virtual key used to "mask" the Windows and Alt keys.
const MASK_KEY: u16 = 0xE8;

/// Thread that owns the hook (0 = not installed).
static THREAD: AtomicU32 = AtomicU32::new(0);

/// What the switcher is asked to do (from Alt+Tab and the keys pressed while it is open).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Switch {
    /// Alt+Tab (or Alt+Shift+Tab) pressed: open, marking the next (or last) window.
    Open {
        back: bool,
    },
    Move(crate::alttab::Move),
    /// Alt released or Enter: go to the marked window.
    Commit,
    /// Esc.
    Cancel,
    /// Supr: close the marked window.
    Close,
}

/// A shortcut taken by the hook, as the main window receives it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shortcut {
    Launcher,
    /// Win+1…9: app index, and whether Shift asks for a new window.
    App(usize, bool),
    Switch(Switch),
    Clipboard,
    Snip,
}

fn encode(s: Shortcut) -> (usize, isize) {
    use crate::alttab::Move;
    match s {
        Shortcut::Launcher => (0, 0),
        Shortcut::App(i, new) => (i | if new { 0x100 } else { 0 }, 1),
        Shortcut::Switch(w) => (
            match w {
                Switch::Open { back: false } => 0,
                Switch::Open { back: true } => 1,
                Switch::Move(Move::Next) => 2,
                Switch::Move(Move::Prev) => 3,
                Switch::Commit => 4,
                Switch::Cancel => 5,
                Switch::Close => 6,
                Switch::Move(Move::Left) => 7,
                Switch::Move(Move::Right) => 8,
                Switch::Move(Move::Up) => 9,
                Switch::Move(Move::Down) => 10,
            },
            2,
        ),
        Shortcut::Clipboard => (0, 3),
        Shortcut::Snip => (0, 4),
    }
}

/// The shortcut carried by a message posted by the hook.
pub fn decode(wp: WPARAM, lp: LPARAM) -> Option<Shortcut> {
    use crate::alttab::Move;
    Some(match lp.0 {
        0 => Shortcut::Launcher,
        1 => Shortcut::App(wp.0 & 0xFF, wp.0 & 0x100 != 0),
        2 => Shortcut::Switch(match wp.0 {
            0 => Switch::Open { back: false },
            1 => Switch::Open { back: true },
            2 => Switch::Move(Move::Next),
            3 => Switch::Move(Move::Prev),
            4 => Switch::Commit,
            5 => Switch::Cancel,
            6 => Switch::Close,
            7 => Switch::Move(Move::Left),
            8 => Switch::Move(Move::Right),
            9 => Switch::Move(Move::Up),
            10 => Switch::Move(Move::Down),
            _ => return None,
        }),
        3 => Shortcut::Clipboard,
        4 => Shortcut::Snip,
        _ => return None,
    })
}

fn post(s: Shortcut) {
    let (wp, lp) = encode(s);
    let target = HWND(TARGET.load(Ordering::Relaxed) as *mut _);
    let msg = MESSAGE.load(Ordering::Relaxed) as u32;
    unsafe {
        let _ = PostMessageW(Some(target), msg, WPARAM(wp), LPARAM(lp));
    }
}

/// Sets which shortcuts we take (a mix of `WINKEY`, `ALTTAB`, `CLIPBOARD` and `SNIP`;
/// 0 removes the hook). `msg` is posted to `target`; `decode` reads it back.
///
/// The hook lives on its own small thread with its own message loop, so it always
/// answers at once even while the main thread is busy (building bars, loading
/// icons). Windows lets the key through to Start when a hook answers late, and
/// may drop a hook that keeps doing so.
pub fn set(target: HWND, msg: u32, features: u32) {
    if features == 0 {
        disable();
        return;
    }
    TARGET.store(target.0 as isize, Ordering::Relaxed);
    MESSAGE.store(msg as isize, Ordering::Relaxed);
    FEATURES.store(features, Ordering::Relaxed);
    if features & ALTTAB == 0 {
        SWITCHING.store(false, Ordering::Relaxed);
    }
    if THREAD.load(Ordering::Relaxed) != 0 {
        return;
    }
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || unsafe {
        let hinst = GetModuleHandleW(None).unwrap_or_default();
        let hook = match SetWindowsHookExW(WH_KEYBOARD_LL, Some(hook_proc), Some(hinst.into()), 0) {
            Ok(h) => h,
            Err(e) => {
                crate::log!("No pude vigilar el teclado: {e}");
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

/// The switcher closed by itself (a click on a card): Alt's release is not ours any more.
pub fn switch_done() {
    SWITCHING.store(false, Ordering::Relaxed);
}

/// Shows the desktop (or brings the windows back), like Win+D.
pub fn show_desktop() {
    let key = |vk: VIRTUAL_KEY, flags| INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: vk,
                dwFlags: flags,
                ..Default::default()
            },
        },
    };
    let up = KEYEVENTF_KEYUP;
    let inputs = [
        key(VK_LWIN, KEYBD_EVENT_FLAGS(0)),
        key(VK_D, KEYBD_EVENT_FLAGS(0)),
        key(VK_D, up),
        key(VK_LWIN, up),
    ];
    unsafe {
        SendInput(&inputs, std::mem::size_of::<INPUT>() as i32);
    }
}

pub fn disable() {
    let id = THREAD.swap(0, Ordering::Relaxed);
    if id != 0 {
        unsafe {
            let _ = PostThreadMessageW(id, WM_QUIT, WPARAM(0), LPARAM(0));
        }
    }
    FEATURES.store(0, Ordering::Relaxed);
    WIN_DOWN.store(false, Ordering::Relaxed);
    TOOK_KEY.store(false, Ordering::Relaxed);
    SWITCHING.store(false, Ordering::Relaxed);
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
        if k.flags.0 & LLKHF_INJECTED.0 == 0 && on_key(k) {
            return LRESULT(1);
        }
    }
    unsafe { CallNextHookEx(None, code, wp, lp) }
}

/// Handles a real (not injected) key. Returns true to swallow it.
fn on_key(k: &KBDLLHOOKSTRUCT) -> bool {
    use crate::alttab::Move;
    let vk = k.vkCode as u16;
    let up = k.flags.0 & LLKHF_UP.0 != 0;
    let down = !up;
    let alt = k.flags.0 & LLKHF_ALTDOWN.0 != 0;
    let features = FEATURES.load(Ordering::Relaxed);
    let held = |k: VIRTUAL_KEY| unsafe { GetAsyncKeyState(k.0 as i32) } < 0;

    // Our switcher is open: its keys are ours until Alt is released.
    if SWITCHING.load(Ordering::Relaxed) {
        if vk == VK_LMENU.0 || vk == VK_RMENU.0 || vk == VK_MENU.0 {
            if up {
                SWITCHING.store(false, Ordering::Relaxed);
                post(Shortcut::Switch(Switch::Commit));
            }
            return false;
        }
        let act = match VIRTUAL_KEY(vk) {
            VK_TAB if held(VK_SHIFT) => Some(Switch::Move(Move::Prev)),
            VK_TAB => Some(Switch::Move(Move::Next)),
            VK_ESCAPE => Some(Switch::Cancel),
            VK_DELETE => Some(Switch::Close),
            VK_RETURN => Some(Switch::Commit),
            VK_LEFT => Some(Switch::Move(Move::Left)),
            VK_RIGHT => Some(Switch::Move(Move::Right)),
            VK_UP => Some(Switch::Move(Move::Up)),
            VK_DOWN => Some(Switch::Move(Move::Down)),
            _ => None,
        };
        if let Some(act) = act {
            if down {
                if matches!(act, Switch::Cancel | Switch::Commit) {
                    SWITCHING.store(false, Ordering::Relaxed);
                }
                post(Shortcut::Switch(act));
            }
            return true;
        }
        return false;
    }

    // Alt+Tab: our switcher. Alt's own release then never opens the app's menu,
    // because the mask key sits between Alt's press and release.
    if vk == VK_TAB.0
        && alt
        && features & ALTTAB != 0
        && !WIN_DOWN.load(Ordering::Relaxed)
        && !held(VK_CONTROL)
    {
        if down {
            SWITCHING.store(true, Ordering::Relaxed);
            send_mask();
            post(Shortcut::Switch(Switch::Open {
                back: held(VK_SHIFT),
            }));
        }
        return true;
    }

    if vk == VK_LWIN.0 || vk == VK_RWIN.0 {
        if down {
            if !WIN_DOWN.swap(true, Ordering::Relaxed) {
                OTHER_KEY.store(false, Ordering::Relaxed);
            }
        } else if WIN_DOWN.swap(false, Ordering::Relaxed) && TOOK_KEY.swap(false, Ordering::Relaxed)
        {
            // Windows never saw the other key: mask the Windows key so Start stays shut.
            send_mask();
        } else if !OTHER_KEY.load(Ordering::Relaxed) && features & WINKEY != 0 {
            send_mask();
            post(Shortcut::Launcher);
        }
        return false;
    }

    if WIN_DOWN.load(Ordering::Relaxed) {
        OTHER_KEY.store(true, Ordering::Relaxed);
        if held(VK_CONTROL) || held(VK_MENU) {
            return false;
        }
        let shift = held(VK_SHIFT);
        let take = match vk {
            // Win+1…9 (or Shift): our bar's apps instead of Windows' taskbar.
            0x31..=0x39 if features & WINKEY != 0 => {
                Some(Shortcut::App((vk - 0x31) as usize, shift))
            }
            0x56 if !shift && features & CLIPBOARD != 0 => Some(Shortcut::Clipboard),
            0x54 if shift && features & SNIP != 0 => Some(Shortcut::Snip),
            _ => None,
        };
        if let Some(s) = take {
            if down {
                TOOK_KEY.store(true, Ordering::Relaxed);
                post(s);
            }
            return true;
        }
    }
    false
}
