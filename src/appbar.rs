//! Reserves a strip of the screen (like the Windows taskbar does) so maximized
//! windows never end up under SharkCustom. Each reserved edge uses an invisible window.

use crate::winutil::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::HMONITOR;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::w;

const WM_APPBAR: u32 = WM_APP + 40;

#[derive(Clone, Copy, PartialEq)]
pub enum Edge {
    Left,
    Right,
    Top,
    Bottom,
}

struct Data {
    edge: Edge,
    thickness: i32,
    monitor: HMONITOR,
    applied: Option<RECT>,
}

pub struct AppBar {
    hwnd: HWND,
}

impl AppBar {
    pub fn new(edge: Edge, thickness: i32, monitor: HMONITOR) -> Option<AppBar> {
        static REGISTERED: std::sync::Once = std::sync::Once::new();
        REGISTERED.call_once(|| register_class(w!("SharkCustomReserva"), Some(wndproc)));
        unsafe {
            let hinst = windows::Win32::System::LibraryLoader::GetModuleHandleW(None).ok()?;
            let hwnd = CreateWindowExW(
                WS_EX_TOOLWINDOW,
                w!("SharkCustomReserva"),
                w!(""),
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
            .ok()?;
            let data = Box::new(Data {
                edge,
                thickness,
                monitor,
                applied: None,
            });
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, Box::into_raw(data) as isize);
            let mut abd = base(hwnd);
            abd.uCallbackMessage = WM_APPBAR;
            if SHAppBarMessage(ABM_NEW, &mut abd) == 0 {
                crate::log!("Windows no aceptó reservar espacio en el borde");
                let _ = DestroyWindow(hwnd);
                return None;
            }
            set_pos(hwnd);
            Some(AppBar { hwnd })
        }
    }
}

impl Drop for AppBar {
    fn drop(&mut self) {
        unsafe {
            let mut abd = base(self.hwnd);
            SHAppBarMessage(ABM_REMOVE, &mut abd);
            let p = GetWindowLongPtrW(self.hwnd, GWLP_USERDATA) as *mut Data;
            SetWindowLongPtrW(self.hwnd, GWLP_USERDATA, 0);
            if !p.is_null() {
                drop(Box::from_raw(p));
            }
            let _ = DestroyWindow(self.hwnd);
        }
    }
}

fn base(hwnd: HWND) -> APPBARDATA {
    APPBARDATA {
        cbSize: std::mem::size_of::<APPBARDATA>() as u32,
        hWnd: hwnd,
        ..Default::default()
    }
}

unsafe fn set_pos(hwnd: HWND) {
    let p = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *mut Data;
    if p.is_null() {
        return;
    }
    let d = unsafe { &mut *p };
    let (mon, _) = monitor_rects(d.monitor);
    let mut abd = base(hwnd);
    abd.rc = mon;
    abd.uEdge = match d.edge {
        Edge::Left => ABE_LEFT,
        Edge::Right => ABE_RIGHT,
        Edge::Top => ABE_TOP,
        Edge::Bottom => ABE_BOTTOM,
    };
    let fit = |rc: &mut RECT| match d.edge {
        Edge::Left => rc.right = rc.left + d.thickness,
        Edge::Right => rc.left = rc.right - d.thickness,
        Edge::Top => rc.bottom = rc.top + d.thickness,
        Edge::Bottom => rc.top = rc.bottom - d.thickness,
    };
    fit(&mut abd.rc);
    unsafe { SHAppBarMessage(ABM_QUERYPOS, &mut abd) };
    fit(&mut abd.rc);
    // Setting the same position again makes Windows notify every app bar, which
    // then answers by setting theirs: skip it to avoid that ping-pong.
    if d.applied == Some(abd.rc) {
        return;
    }
    unsafe { SHAppBarMessage(ABM_SETPOS, &mut abd) };
    d.applied = Some(abd.rc);
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if msg == WM_APPBAR && wp.0 as u32 == ABN_POSCHANGED {
        unsafe { set_pos(hwnd) };
        return LRESULT(0);
    }
    unsafe { DefWindowProcW(hwnd, msg, wp, lp) }
}
