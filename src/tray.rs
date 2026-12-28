//! Receives the notification-area ("tray") icons of background apps so the pill can
//! show and press them, while Windows' own tray keeps working.
//!
//! Apps send their icons to the first window of class `Shell_TrayWnd`. We keep a
//! hidden window of that class ahead of Explorer's: it notes every icon and passes
//! every message on to Explorer unchanged. When SharkCustom exits (or crashes) the
//! window disappears and apps reach Explorer directly again.
//!
//! `SHAppBarMessage` calls (from any app, ours included) also reach this window first;
//! they are relayed to Explorer, moving their shared memory into Explorer's process.

use crate::traydata::{self, Book, Change};
use std::cell::RefCell;
use std::ffi::c_void;
use std::time::Instant;
use windows::Win32::Foundation::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::{
    GetCurrentProcessId, OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
    QueryFullProcessImageNameW,
};
use windows::Win32::UI::Shell::{SHAllocShared, SHFreeShared, SHLockShared, SHUnlockShared};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{PCWSTR, PWSTR, w};

const APPBAR_DATA: usize = 0;
const TRAY_DATA: usize = 1;
const NIN_SELECT: u32 = WM_USER;
const VERSION_4: u32 = 4;

#[repr(C)]
struct CopyData {
    data: usize,
    size: u32,
    ptr: *mut c_void,
}

thread_local! {
    static BOOK: RefCell<Book> = RefCell::new(Book::default());
    static STATE: RefCell<State> = const { RefCell::new(State { notify: None, announced: None }) };
}

struct State {
    /// Window and message posted when the icons change.
    notify: Option<(HWND, u32)>,
    /// When we last asked apps to send their icons again.
    announced: Option<Instant>,
}

/// An icon ready to draw: identity, picture revision, our own icon handle.
pub struct Visible {
    pub key: (u32, u32),
    pub rev: u32,
    pub picture: HICON,
}

/// Explorer's main taskbar (not our own hidden window).
pub fn explorer_tray() -> Option<HWND> {
    let own = unsafe { GetCurrentProcessId() };
    let mut after: Option<HWND> = None;
    unsafe {
        while let Ok(h) = FindWindowExW(None, after, w!("Shell_TrayWnd"), PCWSTR::null()) {
            if h.is_invalid() {
                break;
            }
            let mut pid = 0;
            GetWindowThreadProcessId(h, Some(&mut pid));
            if pid != own {
                return Some(h);
            }
            after = Some(h);
        }
    }
    None
}

fn exe_of(hwnd: u32) -> String {
    unsafe {
        let mut pid = 0;
        GetWindowThreadProcessId(HWND(hwnd as isize as *mut _), Some(&mut pid));
        let Ok(p) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else {
            return String::new();
        };
        let mut buf = [0u16; 512];
        let mut len = buf.len() as u32;
        let ok =
            QueryFullProcessImageNameW(p, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut len)
                .is_ok();
        let _ = CloseHandle(p);
        if !ok {
            return String::new();
        }
        let path = String::from_utf16_lossy(&buf[..len as usize]);
        path.rsplit('\\').next().unwrap_or("").to_lowercase()
    }
}

fn copy_icon(handle: u32) -> isize {
    if handle == 0 {
        return 0;
    }
    unsafe { CopyIcon(HICON(handle as isize as *mut _)) }.map_or(0, |h| h.0 as isize)
}

fn free_icon(picture: isize) {
    if picture != 0 {
        unsafe {
            let _ = DestroyIcon(HICON(picture as *mut _));
        }
    }
}

/// Records one `Shell_NotifyIcon` message: None if it is not one, otherwise whether
/// anything visible changed.
fn record(bytes: &[u8]) -> Option<bool> {
    let m = traydata::parse(bytes)?;
    let changed = BOOK.with(|b| {
        let Ok(mut book) = b.try_borrow_mut() else {
            return false;
        };
        let has_icon = m.flags & traydata::NIF_ICON != 0;
        let index = match book.apply(&m) {
            Change::Added(i) => i,
            Change::NewPicture { index, old_picture } => {
                free_icon(old_picture);
                index
            }
            Change::Removed(old) => {
                free_icon(old.picture);
                return true;
            }
            Change::Other => return true,
            Change::Nothing => return false,
        };
        let icon = &mut book.icons[index];
        if has_icon {
            icon.picture = copy_icon(m.icon);
        }
        if icon.exe.is_empty() {
            icon.exe = exe_of(icon.hwnd);
        }
        true
    });
    Some(changed)
}

fn send(target: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> Option<LRESULT> {
    let mut result = 0usize;
    let ok = unsafe {
        SendMessageTimeoutW(
            target,
            msg,
            wp,
            lp,
            SMTO_ABORTIFHUNG,
            2000,
            Some(&mut result),
        )
    };
    (ok.0 != 0).then_some(LRESULT(result as isize))
}

/// Relays an `SHAppBarMessage` to Explorer. Its shared memory was created for our
/// process (the window it found first): copy it into Explorer's, then copy the answer
/// back.
fn relay_appbar(explorer: HWND, wp: WPARAM, cd: &CopyData) -> Option<LRESULT> {
    let plain = || send(explorer, WM_COPYDATA, wp, LPARAM(cd as *const _ as isize));
    // 64-bit callers: 40-byte APPBARDATA, message, handle at 48, pid at 56.
    // 32-bit callers: 36-byte APPBARDATA, message, handle at 40, pid at 44.
    let (abd, h_off, h_len, pid_off) = match cd.size {
        64 => (40u32, 48usize, 8usize, 56usize),
        48 => (36u32, 40usize, 4usize, 44usize),
        _ => return plain(),
    };
    if cd.ptr.is_null() {
        return plain();
    }
    let mut bytes =
        unsafe { std::slice::from_raw_parts(cd.ptr as *const u8, cd.size as usize) }.to_vec();
    let mut hb = [0u8; 8];
    hb[..h_len].copy_from_slice(&bytes[h_off..h_off + h_len]);
    let handle = u64::from_le_bytes(hb) as usize;
    let src_pid = u32::from_le_bytes(bytes[pid_off..pid_off + 4].try_into().ok()?);
    if handle == 0 {
        return plain();
    }
    let mut explorer_pid = 0;
    unsafe { GetWindowThreadProcessId(explorer, Some(&mut explorer_pid)) };
    if explorer_pid == 0 {
        return plain();
    }
    let src = HANDLE(handle as *mut _);
    unsafe {
        let p = SHLockShared(src, src_pid);
        if p.is_null() {
            return plain();
        }
        let moved = SHAllocShared(Some(p), abd, explorer_pid);
        let _ = SHUnlockShared(p);
        if moved.is_invalid() {
            return plain();
        }
        let mh = (moved.0 as usize as u64).to_le_bytes();
        bytes[h_off..h_off + h_len].copy_from_slice(&mh[..h_len]);
        bytes[pid_off..pid_off + 4].copy_from_slice(&explorer_pid.to_le_bytes());
        let new_cd = CopyData {
            data: APPBAR_DATA,
            size: cd.size,
            ptr: bytes.as_mut_ptr() as *mut c_void,
        };
        let answer = send(
            explorer,
            WM_COPYDATA,
            wp,
            LPARAM(&new_cd as *const _ as isize),
        );
        let from = SHLockShared(moved, explorer_pid);
        let to = SHLockShared(src, src_pid);
        if !from.is_null() && !to.is_null() {
            std::ptr::copy_nonoverlapping(from as *const u8, to as *mut u8, abd as usize);
        }
        if !to.is_null() {
            let _ = SHUnlockShared(to);
        }
        if !from.is_null() {
            let _ = SHUnlockShared(from);
        }
        let _ = SHFreeShared(moved, explorer_pid);
        answer.or_else(plain)
    }
}

fn notify() {
    STATE.with(|s| {
        if let Ok(s) = s.try_borrow()
            && let Some((h, m)) = s.notify
        {
            unsafe {
                let _ = PostMessageW(Some(h), m, WPARAM(0), LPARAM(0));
            }
        }
    });
}

unsafe extern "system" fn host_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_COPYDATA => {
            let Some(cd) = (unsafe { (lp.0 as *const CopyData).as_ref() }) else {
                return LRESULT(0);
            };
            let Some(explorer) = explorer_tray() else {
                return LRESULT(0);
            };
            if cd.data == APPBAR_DATA {
                return relay_appbar(explorer, wp, cd).unwrap_or(LRESULT(0));
            }
            let mine = (cd.data == TRAY_DATA && !cd.ptr.is_null())
                .then(|| {
                    let bytes = unsafe {
                        std::slice::from_raw_parts(cd.ptr as *const u8, cd.size as usize)
                    };
                    record(bytes)
                })
                .flatten();
            let theirs = send(explorer, msg, wp, lp).unwrap_or(LRESULT(0));
            if mine == Some(true) {
                notify();
            }
            // An icon message that reached us worked, whatever Explorer answered.
            if mine.is_some() && theirs.0 == 0 {
                LRESULT(1)
            } else {
                theirs
            }
        }
        // Commands some programs send the taskbar (minimize all, etc.).
        m if m == WM_COMMAND || (WM_USER..0x8000).contains(&m) => explorer_tray()
            .and_then(|e| send(e, msg, wp, lp))
            .unwrap_or(LRESULT(0)),
        _ => unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
    }
}

pub struct TrayHost {
    pub hwnd: HWND,
}

impl TrayHost {
    /// Starts receiving icons; `notify_msg` is posted to `notify_hwnd` when they change.
    pub fn start(notify_hwnd: HWND, notify_msg: u32) -> Option<TrayHost> {
        explorer_tray()?;
        let hwnd = unsafe {
            let hinst = GetModuleHandleW(None).ok()?;
            let wc = WNDCLASSW {
                lpfnWndProc: Some(host_proc),
                hInstance: hinst.into(),
                lpszClassName: w!("Shell_TrayWnd"),
                ..Default::default()
            };
            RegisterClassW(&wc);
            CreateWindowExW(
                WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
                w!("Shell_TrayWnd"),
                w!("SharkCustom bandeja"),
                WS_POPUP,
                0,
                0,
                0,
                0,
                None,
                None,
                Some(hinst.into()),
                None,
            )
            .ok()?
        };
        STATE.with(|s| s.borrow_mut().notify = Some((notify_hwnd, notify_msg)));
        let host = TrayHost { hwnd };
        host.keep_first();
        host.announce();
        crate::log!("Bandeja propia activa");
        Some(host)
    }

    /// Keeps our window ahead of Explorer's and forgets icons of closed apps.
    /// Cheap enough for the one-second tick.
    pub fn keep_first(&self) {
        unsafe {
            if FindWindowW(w!("Shell_TrayWnd"), PCWSTR::null()).ok() != Some(self.hwnd) {
                let _ = SetWindowPos(
                    self.hwnd,
                    Some(HWND_TOPMOST),
                    0,
                    0,
                    0,
                    0,
                    SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE,
                );
            }
        }
        let gone = BOOK.with(|b| {
            let Ok(mut book) = b.try_borrow_mut() else {
                return false;
            };
            let before = book.icons.len();
            book.icons.retain(|i| {
                let alive = unsafe { IsWindow(Some(HWND(i.hwnd as isize as *mut _))) }.as_bool();
                if !alive {
                    free_icon(i.picture);
                }
                alive
            });
            book.icons.len() != before
        });
        if gone {
            notify();
        }
    }

    /// Asks every app to send its icons again (the message Explorer broadcasts when
    /// it starts), so icons added before SharkCustom started reach us too.
    pub fn announce(&self) {
        STATE.with(|s| s.borrow_mut().announced = Some(Instant::now()));
        unsafe {
            let m = crate::taskbar::taskbar_created_msg();
            let _ = SendNotifyMessageW(HWND_BROADCAST, m, WPARAM(0), LPARAM(0));
        }
    }
}

impl Drop for TrayHost {
    fn drop(&mut self) {
        unsafe {
            let _ = DestroyWindow(self.hwnd);
        }
        BOOK.with(|b| {
            if let Ok(mut book) = b.try_borrow_mut() {
                for i in book.icons.drain(..) {
                    free_icon(i.picture);
                }
            }
        });
    }
}

/// True if a `TaskbarCreated` now was our own request, not Explorer restarting.
pub fn announced_recently() -> bool {
    STATE.with(|s| {
        s.try_borrow()
            .ok()
            .and_then(|s| s.announced)
            .is_some_and(|t| t.elapsed().as_secs() < 3)
    })
}

/// Icons to show, in the order apps added them, skipping hidden ones and `skip` exes.
pub fn visible(skip: &[String]) -> Vec<Visible> {
    BOOK.with(|b| {
        let Ok(book) = b.try_borrow() else {
            return Vec::new();
        };
        book.icons
            .iter()
            .filter(|i| !i.hidden && i.picture != 0 && i.callback != 0)
            .filter(|i| !skip.iter().any(|s| s.eq_ignore_ascii_case(&i.exe)))
            .map(|i| Visible {
                key: (i.hwnd, i.id),
                rev: i.rev,
                picture: HICON(i.picture as *mut _),
            })
            .collect()
    })
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Press {
    /// Left click: what opens most tray apps.
    Open,
    /// Right click: the app's own menu.
    Menu,
}

/// Sends the icon's app the same messages Explorer sends on a click.
pub fn press(key: (u32, u32), how: Press) {
    let Some((hwnd, id, callback, version)) = BOOK.with(|b| {
        b.try_borrow().ok().and_then(|book| {
            book.icons
                .iter()
                .find(|i| (i.hwnd, i.id) == key)
                .map(|i| (i.hwnd, i.id, i.callback, i.version))
        })
    }) else {
        return;
    };
    let target = HWND(hwnd as isize as *mut _);
    let mut pt = POINT::default();
    unsafe {
        let _ = GetCursorPos(&mut pt);
        let mut pid = 0;
        GetWindowThreadProcessId(target, Some(&mut pid));
        let _ = AllowSetForegroundWindow(pid);
    }
    let v4 = version >= VERSION_4;
    let anchor = ((pt.y as u16 as usize) << 16) | pt.x as u16 as usize;
    let post = |event: u32| {
        let (wp, lp) = if v4 {
            (
                anchor,
                ((id as usize & 0xFFFF) << 16) | (event as usize & 0xFFFF),
            )
        } else {
            (id as usize, event as usize)
        };
        unsafe {
            let _ = SendNotifyMessageW(target, callback, WPARAM(wp), LPARAM(lp as isize));
        }
    };
    match how {
        Press::Open => {
            post(WM_LBUTTONDOWN);
            post(WM_LBUTTONUP);
            if v4 {
                post(NIN_SELECT);
            }
            post(WM_LBUTTONDBLCLK);
            post(WM_LBUTTONUP);
        }
        Press::Menu => {
            post(WM_RBUTTONDOWN);
            post(WM_RBUTTONUP);
            if v4 {
                post(WM_CONTEXTMENU);
            }
        }
    }
}
