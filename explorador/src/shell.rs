//! The parts shared with the rest of Windows: opening files, clipboard, drag
//! and drop, known folders and the classic context menu.

use crate::model::Local;
use crate::worker::Pixels;
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::{BI_BITFIELDS, BITMAPV5HEADER};
use windows::Win32::System::Com::*;
use windows::Win32::System::DataExchange::*;
use windows::Win32::System::Memory::*;
use windows::Win32::System::Ole::*;
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::System::SystemServices::{MK_CONTROL, MK_SHIFT, MODIFIERKEYS_FLAGS};
use windows::Win32::System::Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTime};
use windows::Win32::UI::Shell::Common::ITEMIDLIST;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::*;

// ---------- Dates and folders ----------

fn local(s: &SYSTEMTIME) -> Local {
    Local {
        year: s.wYear as i32,
        month: s.wMonth as u32,
        day: s.wDay as u32,
        hour: s.wHour as u32,
        minute: s.wMinute as u32,
    }
}

pub fn now() -> Local {
    unsafe { local(&GetLocalTime()) }
}

/// A FILETIME in local time.
pub fn local_time(filetime: u64) -> Option<Local> {
    if filetime == 0 {
        return None;
    }
    let ft = FILETIME {
        dwLowDateTime: filetime as u32,
        dwHighDateTime: (filetime >> 32) as u32,
    };
    let (mut utc, mut loc) = (SYSTEMTIME::default(), SYSTEMTIME::default());
    unsafe {
        FileTimeToSystemTime(&ft, &mut utc).ok()?;
        SystemTimeToTzSpecificLocalTime(None, &utc, &mut loc).ok()?;
    }
    Some(local(&loc))
}

pub fn date_text(filetime: u64, now: &Local) -> String {
    local_time(filetime).map_or_else(String::new, |d| crate::model::date_text(&d, now))
}

/// The user's own folders: (name in Spanish, icon, path).
pub fn places() -> Vec<(&'static str, &'static str, PathBuf)> {
    use crate::icons::*;
    [
        ("Escritorio", DESK, FOLDERID_Desktop),
        ("Descargas", DOWN, FOLDERID_Downloads),
        ("Documentos", DOC, FOLDERID_Documents),
        ("Imágenes", IMAGE, FOLDERID_Pictures),
        ("Videos", VIDEO, FOLDERID_Videos),
        ("Música", AUDIO, FOLDERID_Music),
    ]
    .into_iter()
    .filter_map(|(n, i, id)| unsafe {
        let p = SHGetKnownFolderPath(&id, KF_FLAG_DEFAULT, None).ok()?;
        let s = p.to_string().ok();
        CoTaskMemFree(Some(p.0 as *const _));
        Some((n, i, PathBuf::from(s?)))
    })
    .collect()
}

// ---------- Opening ----------

/// Runs a shell verb ("open", "openas"...) from the file's own folder.
pub fn run_verb(hwnd: HWND, verb: PCWSTR, path: &Path) -> bool {
    let file = HSTRING::from(path);
    let dir = HSTRING::from(path.parent().unwrap_or(path));
    unsafe {
        ShellExecuteW(Some(hwnd), verb, &file, PCWSTR::null(), &dir, SW_SHOWNORMAL).0 as isize > 32
    }
}

pub fn open_recycle_bin(hwnd: HWND) {
    unsafe {
        ShellExecuteW(
            Some(hwnd),
            w!("open"),
            w!("shell:RecycleBinFolder"),
            PCWSTR::null(),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        );
    }
}

pub fn properties(hwnd: HWND, path: &Path) {
    unsafe {
        let _ = SHObjectProperties(
            Some(hwnd),
            SHOP_FILEPATH,
            &HSTRING::from(path),
            PCWSTR::null(),
        );
    }
}

/// Windows' own object for several files (menus, dragging).
fn items(paths: &[PathBuf]) -> Result<IShellItemArray> {
    unsafe {
        let mut ids: Vec<*const ITEMIDLIST> = Vec::new();
        let mut result = Ok(());
        for p in paths {
            let mut id = std::ptr::null_mut();
            result = SHParseDisplayName(&HSTRING::from(p.as_path()), None, &mut id, 0, None);
            if result.is_err() {
                break;
            }
            ids.push(id);
        }
        let r = result.and_then(|_| SHCreateShellItemArrayFromIDLists(&ids));
        for id in ids {
            CoTaskMemFree(Some(id as *const _));
        }
        r
    }
}

// ---------- Classic context menu ----------

thread_local! {
    static MENU: RefCell<Option<IContextMenu2>> = const { RefCell::new(None) };
}

/// Messages the classic menu needs while it is open (submenus, icons).
pub fn menu_message(msg: u32, wp: WPARAM, lp: LPARAM) -> bool {
    if !matches!(msg, WM_INITMENUPOPUP | WM_DRAWITEM | WM_MEASUREITEM) {
        return false;
    }
    let m = MENU.with(|m| m.borrow().clone());
    m.is_some_and(|m| unsafe { m.HandleMenuMsg(msg, wp, lp).is_ok() })
}

pub fn shell_menu(hwnd: HWND, paths: &[PathBuf], x: i32, y: i32) -> Result<()> {
    unsafe {
        let m: IContextMenu = items(paths)?.BindToHandler(None, &BHID_SFUIObject)?;
        let h = CreatePopupMenu()?;
        let r = m.QueryContextMenu(h, 0, 1, 0x7FFF, CMF_NORMAL);
        if r.is_ok() {
            MENU.with(|c| *c.borrow_mut() = m.cast().ok());
            let id = TrackPopupMenuEx(h, (TPM_RETURNCMD | TPM_RIGHTBUTTON).0, x, y, hwnd, None).0;
            MENU.with(|c| *c.borrow_mut() = None);
            if id > 0 {
                let info = CMINVOKECOMMANDINFO {
                    cbSize: size_of::<CMINVOKECOMMANDINFO>() as u32,
                    hwnd,
                    lpVerb: PCSTR((id - 1) as usize as *const u8),
                    nShow: SW_SHOWNORMAL.0,
                    ..Default::default()
                };
                let _ = m.InvokeCommand(&info);
            }
        }
        DestroyMenu(h)
    }
}

/// "Eject" of the menu of a drive.
pub fn eject(hwnd: HWND, drive: &Path) -> Result<()> {
    unsafe {
        let m: IContextMenu =
            items(&[drive.to_path_buf()])?.BindToHandler(None, &BHID_SFUIObject)?;
        m.InvokeCommand(&CMINVOKECOMMANDINFO {
            cbSize: size_of::<CMINVOKECOMMANDINFO>() as u32,
            fMask: 0x100, // CMIC_MASK_NOASYNC
            hwnd,
            lpVerb: s!("eject"),
            ..Default::default()
        })
    }
}

// ---------- Clipboard ----------

/// Keeps the clipboard open while it lives.
struct Clip;

impl Clip {
    fn open(hwnd: HWND) -> Option<Clip> {
        // Another program may hold it for an instant.
        for _ in 0..10 {
            if unsafe { OpenClipboard(Some(hwnd)) }.is_ok() {
                return Some(Clip);
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        None
    }
    fn put(&self, format: u32, bytes: &[u8]) -> bool {
        unsafe {
            let Ok(h) = GlobalAlloc(GMEM_MOVEABLE, bytes.len().max(1)) else {
                return false;
            };
            let p = GlobalLock(h) as *mut u8;
            if p.is_null() {
                let _ = GlobalFree(Some(h));
                return false;
            }
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), p, bytes.len());
            let _ = GlobalUnlock(h);
            // On success the memory belongs to Windows.
            if SetClipboardData(format, Some(HANDLE(h.0))).is_err() {
                let _ = GlobalFree(Some(h));
                return false;
            }
            true
        }
    }
}

impl Drop for Clip {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseClipboard();
        }
    }
}

fn wide_bytes(v: &[u16]) -> Vec<u8> {
    v.iter().flat_map(|c| c.to_ne_bytes()).collect()
}

pub fn copy_text(hwnd: HWND, text: &str) -> bool {
    let Some(c) = Clip::open(hwnd) else {
        return false;
    };
    let v: Vec<u16> = text
        .replace("\r\n", "\n")
        .replace('\n', "\r\n")
        .encode_utf16()
        .chain([0])
        .collect();
    unsafe { EmptyClipboard() }.is_ok() && c.put(CF_UNICODETEXT.0 as u32, &wide_bytes(&v))
}

/// The picture itself, ready to paste in a chat or an editor. `p` has straight
/// (not premultiplied) alpha. A PNG file also goes as it is, which keeps its
/// transparency in the programs that read that format.
pub fn copy_image(hwnd: HWND, p: &Pixels, png: Option<Vec<u8>>) -> bool {
    let head = BITMAPV5HEADER {
        bV5Size: size_of::<BITMAPV5HEADER>() as u32,
        bV5Width: p.w as i32,
        // Bottom-up: some programs do not read the other order.
        bV5Height: p.h as i32,
        bV5Planes: 1,
        bV5BitCount: 32,
        bV5Compression: BI_BITFIELDS,
        bV5SizeImage: p.data.len() as u32,
        bV5RedMask: 0x00FF_0000,
        bV5GreenMask: 0x0000_FF00,
        bV5BlueMask: 0x0000_00FF,
        bV5AlphaMask: 0xFF00_0000,
        bV5CSType: 0x7352_4742, // sRGB
        bV5Intent: 4,
        ..Default::default()
    };
    let mut b = Vec::with_capacity(size_of::<BITMAPV5HEADER>() + p.data.len());
    b.extend_from_slice(unsafe {
        std::slice::from_raw_parts(&head as *const _ as *const u8, size_of::<BITMAPV5HEADER>())
    });
    for row in p.data.chunks_exact(p.w as usize * 4).rev() {
        b.extend_from_slice(row);
    }
    let Some(c) = Clip::open(hwnd) else {
        return false;
    };
    if unsafe { EmptyClipboard() }.is_err() {
        return false;
    }
    if let Some(png) = png {
        c.put(unsafe { RegisterClipboardFormatW(w!("PNG")) }, &png);
    }
    c.put(CF_DIBV5.0 as u32, &b)
}

pub fn copy_files(hwnd: HWND, paths: &[PathBuf], cut: bool) -> bool {
    let head = DROPFILES {
        pFiles: size_of::<DROPFILES>() as u32,
        fWide: true.into(),
        ..Default::default()
    };
    let mut b = unsafe {
        std::slice::from_raw_parts(&head as *const _ as *const u8, size_of::<DROPFILES>())
    }
    .to_vec();
    for p in paths {
        b.extend(wide_bytes(&HSTRING::from(p.as_path())));
        b.extend([0, 0]);
    }
    b.extend([0, 0]);
    let Some(c) = Clip::open(hwnd) else {
        return false;
    };
    let effect = if cut {
        DROPEFFECT_MOVE
    } else {
        DROPEFFECT_COPY
    };
    unsafe {
        EmptyClipboard().is_ok()
            && c.put(CF_HDROP.0 as u32, &b)
            && c.put(
                RegisterClipboardFormatW(w!("Preferred DropEffect")),
                &effect.0.to_ne_bytes(),
            )
    }
}

pub fn has_files() -> bool {
    unsafe { IsClipboardFormatAvailable(CF_HDROP.0 as u32) }.is_ok()
}

/// Files waiting in the clipboard, and whether they were cut.
pub fn paste_files(hwnd: HWND) -> Option<(Vec<PathBuf>, bool)> {
    let _c = Clip::open(hwnd)?;
    unsafe {
        let h = GetClipboardData(CF_HDROP.0 as u32).ok()?;
        let files = read_drop(HDROP(h.0));
        let cut = GetClipboardData(RegisterClipboardFormatW(w!("Preferred DropEffect")))
            .ok()
            .and_then(|h| {
                let g = HGLOBAL(h.0);
                let p = GlobalLock(g) as *const u32;
                let v = (!p.is_null() && GlobalSize(g) >= 4).then(|| p.read_unaligned());
                let _ = GlobalUnlock(g);
                v
            })
            .is_some_and(|e| e & DROPEFFECT_MOVE.0 != 0 && e & DROPEFFECT_COPY.0 == 0);
        (!files.is_empty()).then_some((files, cut))
    }
}

pub fn paste_text(hwnd: HWND) -> Option<String> {
    let _c = Clip::open(hwnd)?;
    unsafe {
        let g = HGLOBAL(GetClipboardData(CF_UNICODETEXT.0 as u32).ok()?.0);
        let p = GlobalLock(g) as *const u16;
        if p.is_null() {
            return None;
        }
        let v = std::slice::from_raw_parts(p, GlobalSize(g) / 2);
        let n = v.iter().position(|&c| c == 0).unwrap_or(v.len());
        let s = String::from_utf16_lossy(&v[..n]);
        let _ = GlobalUnlock(g);
        Some(s)
    }
}

pub fn clear_clipboard(hwnd: HWND) {
    if let Some(_c) = Clip::open(hwnd) {
        unsafe {
            let _ = EmptyClipboard();
        }
    }
}

unsafe fn read_drop(h: HDROP) -> Vec<PathBuf> {
    use std::os::windows::ffi::OsStringExt;
    unsafe {
        let n = DragQueryFileW(h, u32::MAX, None);
        (0..n)
            .map(|i| {
                let len = DragQueryFileW(h, i, None) as usize;
                let mut b = vec![0u16; len + 1];
                DragQueryFileW(h, i, Some(&mut b));
                PathBuf::from(std::ffi::OsString::from_wide(&b[..len]))
            })
            .collect()
    }
}

// ---------- Drag and drop ----------

/// Drags files out of the window; returns when the button is released.
pub fn drag(hwnd: HWND, paths: &[PathBuf]) {
    unsafe {
        let r = items(paths)
            .and_then(|a| a.BindToHandler::<_, IDataObject>(None, &BHID_DataObject))
            .and_then(|d| {
                SHDoDragDrop(
                    Some(hwnd),
                    &d,
                    None::<&IDropSource>,
                    DROPEFFECT_COPY | DROPEFFECT_MOVE | DROPEFFECT_LINK,
                )
            });
        if let Err(e) = r {
            crate::log!("No pude arrastrar: {e}");
        }
    }
}

/// What the window says about files hovering over it.
#[derive(Clone, Copy)]
pub struct DropHost {
    /// Files, client point, Ctrl, Shift → whether they can be dropped there:
    /// `Some(true)` moves them, `Some(false)` copies them (or just keeps them).
    pub over: fn(&[PathBuf], i32, i32, bool, bool) -> Option<bool>,
    pub leave: fn(),
    pub drop: fn(Vec<PathBuf>, i32, i32, bool),
}

#[implement(IDropTarget)]
struct Target {
    hwnd: HWND,
    files: RefCell<Vec<PathBuf>>,
    host: DropHost,
}

pub fn accept_drops(hwnd: HWND, host: DropHost) {
    let t: IDropTarget = Target {
        hwnd,
        files: Default::default(),
        host,
    }
    .into();
    unsafe {
        if let Err(e) = RegisterDragDrop(hwnd, &t) {
            crate::log!("No pude activar el arrastre: {e}");
        }
    }
}

impl Target {
    fn ask(&self, keys: MODIFIERKEYS_FLAGS, pt: &POINTL) -> (Option<bool>, POINT) {
        let mut p = POINT { x: pt.x, y: pt.y };
        unsafe {
            let _ = windows::Win32::Graphics::Gdi::ScreenToClient(self.hwnd, &mut p);
        }
        let on = |k: MODIFIERKEYS_FLAGS| keys.0 & k.0 != 0;
        let r = (self.host.over)(&self.files.borrow(), p.x, p.y, on(MK_CONTROL), on(MK_SHIFT));
        (r, p)
    }
}

/// The effect to answer, always one the source allows.
fn effect(r: Option<bool>, allowed: DROPEFFECT) -> DROPEFFECT {
    let want = match r {
        Some(true) if allowed.contains(DROPEFFECT_MOVE) => DROPEFFECT_MOVE,
        Some(_) => DROPEFFECT_COPY,
        None => DROPEFFECT_NONE,
    };
    want & allowed
}

impl IDropTarget_Impl for Target_Impl {
    fn DragEnter(
        &self,
        data: Ref<'_, IDataObject>,
        keys: MODIFIERKEYS_FLAGS,
        pt: &POINTL,
        out: *mut DROPEFFECT,
    ) -> Result<()> {
        let format = FORMATETC {
            cfFormat: CF_HDROP.0,
            ptd: std::ptr::null_mut(),
            dwAspect: DVASPECT_CONTENT.0,
            lindex: -1,
            tymed: TYMED_HGLOBAL.0 as u32,
        };
        let mut files = Vec::new();
        if let Some(d) = data.as_ref() {
            unsafe {
                if let Ok(mut m) = d.GetData(&format) {
                    files = read_drop(HDROP(m.u.hGlobal.0));
                    ReleaseStgMedium(&mut m);
                }
            }
        }
        *self.files.borrow_mut() = files;
        self.DragOver(keys, pt, out)
    }

    fn DragOver(&self, keys: MODIFIERKEYS_FLAGS, pt: &POINTL, out: *mut DROPEFFECT) -> Result<()> {
        let (r, _) = self.ask(keys, pt);
        unsafe { *out = effect(r, *out) };
        Ok(())
    }

    fn DragLeave(&self) -> Result<()> {
        self.files.borrow_mut().clear();
        (self.host.leave)();
        Ok(())
    }

    fn Drop(
        &self,
        _data: Ref<'_, IDataObject>,
        keys: MODIFIERKEYS_FLAGS,
        pt: &POINTL,
        out: *mut DROPEFFECT,
    ) -> Result<()> {
        let (r, p) = self.ask(keys, pt);
        let e = unsafe { effect(r, *out) };
        let files = self.files.take();
        (self.host.leave)();
        if e != DROPEFFECT_NONE {
            (self.host.drop)(files, p.x, p.y, e == DROPEFFECT_MOVE);
        }
        // We move the files ourselves: the source must not delete anything.
        unsafe {
            *out = if e == DROPEFFECT_MOVE {
                DROPEFFECT_NONE
            } else {
                e
            }
        };
        Ok(())
    }
}
