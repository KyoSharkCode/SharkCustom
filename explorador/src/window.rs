//! The window: a borderless frame with Windows' own shadow, corners and resizing.

use crate::app::{Act, App, Effect, PLAY_TIMER, Panel, TOAST_TIMER};
use crate::gfx::{Gfx, RETIRE_TIMER};
use crate::media::WM_MEDIA;
use crate::paint;
use crate::shell::{self, DropHost};
use crate::worker::{Mail, WM_DONE};
use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Ole::{OleInitialize, RevokeDragDrop};
use windows::Win32::System::Threading::{GetCurrentProcess, TerminateProcess};
use windows::Win32::UI::Controls::{MARGINS, WM_MOUSELEAVE};
use windows::Win32::UI::HiDpi::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{HSTRING, PCWSTR, Result, w};

const CLASS: PCWSTR = w!("KyoSumiVT.SharkFiles");
const WM_WALLPAPER: u32 = WM_APP + 2;
const MIN_SIZE: (f32, f32) = (680.0, 540.0);

thread_local! {
    static APP: RefCell<Option<App>> = const { RefCell::new(None) };
    static TRACKING: Cell<bool> = const { Cell::new(false) };
    /// First half of a character that comes in two messages (emoji).
    static HIGH: Cell<u16> = const { Cell::new(0) };
}

/// Runs `f` on the app and then what it left pending. `None` if the app is
/// busy (a message that arrived while drawing or inside a dialog).
fn with<R>(f: impl FnOnce(&mut App) -> R) -> Option<R> {
    let (r, effects, hwnd) = APP.with(|a| {
        let mut a = a.try_borrow_mut().ok()?;
        let a = a.as_mut()?;
        let r = f(a);
        Some((r, std::mem::take(&mut a.effects), a.hwnd))
    })?;
    for e in effects {
        run(hwnd, e);
    }
    Some(r)
}

fn run(hwnd: HWND, e: Effect) {
    unsafe {
        match e {
            Effect::Open(p) => {
                if !shell::run_verb(hwnd, PCWSTR::null(), &p) {
                    with(|a| a.say("Windows no pudo abrir este archivo", true));
                }
            }
            Effect::OpenWith(p) => {
                shell::run_verb(hwnd, w!("openas"), &p);
            }
            Effect::Properties(p) => shell::properties(hwnd, &p),
            Effect::RecycleBin => shell::open_recycle_bin(hwnd),
            Effect::Drag(v) => {
                let _ = ReleaseCapture();
                shell::drag(hwnd, &v);
                with(|a| {
                    a.drop_hint = None;
                    a.mouse_up();
                });
            }
            Effect::ShellMenu(v, x, y) => {
                let k = scale(hwnd);
                let mut p = POINT {
                    x: (x * k) as i32,
                    y: (y * k) as i32,
                };
                let _ = ClientToScreen(hwnd, &mut p);
                if let Err(e) = shell::shell_menu(hwnd, &v, p.x, p.y) {
                    crate::log!("No pude abrir el menú de Windows: {e}");
                }
            }
            Effect::Minimize => {
                let _ = ShowWindow(hwnd, SW_MINIMIZE);
            }
            Effect::Maximize => {
                let zoomed = IsZoomed(hwnd).as_bool();
                let _ = ShowWindow(hwnd, if zoomed { SW_RESTORE } else { SW_MAXIMIZE });
            }
            Effect::Close => {
                let _ = PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
            }
        }
    }
}

fn scale(hwnd: HWND) -> f32 {
    unsafe { GetDpiForWindow(hwnd) as f32 / 96.0 }
}

pub fn main() {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        if OleInitialize(None).is_err() {
            return;
        }
        if args.first().is_some_and(|a| a == "--predeterminado") {
            let on = args.get(1).is_none_or(|a| a != "no");
            std::process::exit(crate::default::set(on).is_err() as i32);
        }
        if args.first().is_some_and(|a| a == "--desinstalar") {
            let quiet = args.get(1).is_some_and(|a| a == "--silencio");
            std::process::exit(uninstall(quiet) as i32);
        }
        // The copy that has just been installed says so.
        let fresh = args.first().is_some_and(|a| a == "--instalado");
        if fresh {
            args.remove(0);
        }
        if args.first().is_some_and(|a| a.starts_with("--")) {
            std::process::exit(crate::check::main(&args));
        }
        if crate::install::refresh() {
            // An older version may be open: this one takes its place.
            close_other();
        }
        if crate::install::hand_to_copy(&args) {
            return;
        }
        let start = args
            .first()
            .map(|a| crate::model::folder_arg(a))
            .filter(|p| p.is_dir());
        if hand_over(start.as_ref()) {
            return;
        }
        if let Err(e) = open(start, fresh) {
            crate::log!("No pude abrir la ventana: {e}");
            MessageBoxW(
                None,
                &HSTRING::from(format!("SharkFiles no pudo abrirse.\n\n{e}")),
                w!("SharkFiles"),
                MB_ICONERROR,
            );
            return;
        }
        let mut m = MSG::default();
        while GetMessageW(&mut m, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&m);
            DispatchMessageW(&m);
        }
        if crate::install::restarts() {
            crate::install::hand_to_copy(&["--instalado".into()]);
        }
        // Everything is saved and no file is half done. Leaving the usual way waits
        // for the libraries that the shell loaded, and once in a while one of them
        // never answers: the window was gone but the program stayed.
        let _ = TerminateProcess(GetCurrentProcess(), 0);
    }
}

/// Closes the window of another copy, which first finishes with its files. False if
/// it is still open after a few seconds.
fn close_other() -> bool {
    unsafe {
        let Ok(old) = FindWindowW(CLASS, None) else {
            return true;
        };
        let _ = PostMessageW(Some(old), WM_CLOSE, WPARAM(0), LPARAM(0));
        for _ in 0..50 {
            if !IsWindow(Some(old)).as_bool() {
                return true;
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        false
    }
}

/// From Windows' list of apps. True if it could not be removed.
fn uninstall(quiet: bool) -> bool {
    let ask = |text: &str, style: MESSAGEBOX_STYLE| {
        let style = style | MB_SETFOREGROUND;
        quiet
            || unsafe { MessageBoxW(None, &HSTRING::from(text), w!("SharkFiles"), style) } == IDYES
    };
    let question = "¿Desinstalar SharkFiles?\n\nTus archivos no se tocan. Si las carpetas se \
        abrían con SharkFiles, volverán al Explorador de Windows.";
    if !ask(question, MB_YESNO | MB_ICONQUESTION) {
        return false;
    }
    if !close_other() {
        ask("Cierra SharkFiles y vuelve a intentarlo.", MB_ICONWARNING);
        return true;
    }
    match crate::install::uninstall() {
        Ok(()) => {
            ask("SharkFiles se desinstaló.", MB_ICONINFORMATION);
            false
        }
        Err(e) => {
            crate::log!("No pude desinstalar el programa: {e}");
            let text = format!("No pude desinstalarlo del todo.\n\n{}", e.message());
            ask(&text, MB_ICONERROR);
            true
        }
    }
}

/// Only one copy runs, so the shelf and the settings have one owner. A second
/// start brings the first one to the front, on the folder it was given.
fn hand_over(folder: Option<&PathBuf>) -> bool {
    unsafe {
        let Ok(old) = FindWindowW(CLASS, None) else {
            return false;
        };
        let mut pid = 0;
        GetWindowThreadProcessId(old, Some(&mut pid));
        let _ = AllowSetForegroundWindow(pid);
        let text: Vec<u16> = folder
            .map(|p| HSTRING::from(p.as_path()).to_vec())
            .unwrap_or_default();
        let data = COPYDATASTRUCT {
            dwData: 1,
            cbData: (text.len() * 2) as u32,
            lpData: text.as_ptr() as *mut _,
        };
        SendMessageTimeoutW(
            old,
            WM_COPYDATA,
            WPARAM(0),
            LPARAM(&data as *const _ as isize),
            SMTO_ABORTIFHUNG,
            3000,
            None,
        );
        true
    }
}

/// Registers the class and creates the (hidden) window.
pub fn create() -> Result<HWND> {
    unsafe {
        let inst: HINSTANCE = GetModuleHandleW(None)?.into();
        RegisterClassExW(&WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            style: CS_DBLCLKS,
            lpfnWndProc: Some(wndproc),
            hInstance: inst,
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            // Icon number 1 of the program (see build.rs).
            hIcon: LoadIconW(Some(inst), PCWSTR(std::ptr::without_provenance(1)))
                .unwrap_or_default(),
            lpszClassName: CLASS,
            ..Default::default()
        });
        CreateWindowExW(
            WS_EX_NOREDIRECTIONBITMAP,
            CLASS,
            w!("SharkFiles"),
            WS_OVERLAPPEDWINDOW,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            1280,
            800,
            None,
            None,
            Some(inst),
            None,
        )
    }
}

fn open(start: Option<PathBuf>, fresh: bool) -> Result<()> {
    unsafe {
        let hwnd = create()?;
        let (tx, rx) = std::sync::mpsc::channel();
        let gfx = Rc::new(Gfx::new()?);
        let mut a = App::new(hwnd, gfx, scale(hwnd), Mail::new(hwnd, tx), rx)?;
        let last = PathBuf::from(&a.set.ultima);
        let outside = start;
        let first = last
            .is_dir()
            .then_some(last)
            .or_else(|| a.places.iter().map(|p| p.2.clone()).find(|p| p.is_dir()))
            .unwrap_or_else(|| "C:\\".into());
        let several = a.set.pestanas.len() > 1;
        match outside {
            Some(p) if several => {
                a.restore_tabs();
                a.go(0, first, false);
                a.open_outside(p);
            }
            Some(p) => a.go(0, p, false),
            None => {
                a.restore_tabs();
                a.go(0, first, false);
            }
        }
        if a.set.dos_carpetas {
            a.set_dual(true);
        }
        if fresh {
            a.say(crate::app::INSTALLED, false);
        } else if !a.installed && !a.set.sin_instalar {
            a.panel = Panel::Install;
        }
        let (place, max) = (a.set.ventana, a.set.maximizada);
        APP.with(|c| *c.borrow_mut() = Some(a));

        let round = DWMWCP_ROUND;
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE,
            &round as *const _ as *const _,
            size_of_val(&round) as u32,
        );
        let _ = DwmExtendFrameIntoClientArea(
            hwnd,
            &MARGINS {
                cyTopHeight: 1,
                ..Default::default()
            },
        );
        let k = scale(hwnd);
        let r = place
            .map(|[x, y, w, h]| RECT {
                left: x,
                top: y,
                right: x + w,
                bottom: y + h,
            })
            // A monitor that is not there any more: start in the usual place.
            .filter(|r| !MonitorFromRect(r, MONITOR_DEFAULTTONULL).is_invalid());
        match r {
            Some(r) => SetWindowPos(
                hwnd,
                None,
                r.left,
                r.top,
                r.right - r.left,
                r.bottom - r.top,
                SWP_NOZORDER | SWP_FRAMECHANGED,
            )?,
            None => SetWindowPos(
                hwnd,
                None,
                0,
                0,
                (1280.0 * k) as i32,
                (800.0 * k) as i32,
                SWP_NOMOVE | SWP_NOZORDER | SWP_FRAMECHANGED,
            )?,
        }
        resized(hwnd);
        shell::accept_drops(
            hwnd,
            DropHost {
                over: |v, x, y, ctrl, shift| {
                    with(|a| a.drag_over(v, x as f32 / a.scale, y as f32 / a.scale, ctrl, shift))
                        .flatten()
                },
                leave: || {
                    with(|a| {
                        a.drop_hint = None;
                        a.redraw();
                    });
                },
                drop: |v, x, y, moving| {
                    with(|a| a.dropped(v, x as f32 / a.scale, y as f32 / a.scale, moving));
                },
            },
        );
        crate::wallpaper::read_async(hwnd, WM_WALLPAPER);
        let _ = ShowWindow(hwnd, if max { SW_SHOWMAXIMIZED } else { SW_SHOWNORMAL });
        Ok(())
    }
}

/// Fits the drawing to the window's current size.
fn resized(hwnd: HWND) {
    unsafe {
        let mut r = RECT::default();
        let _ = GetClientRect(hwnd, &mut r);
        let (w, h) = (r.right, r.bottom);
        if w <= 0 || h <= 0 || IsIconic(hwnd).as_bool() {
            return;
        }
        with(|a| {
            a.scale = scale(hwnd);
            a.size = (w as f32 / a.scale, h as f32 / a.scale);
            a.maximized = IsZoomed(hwnd).as_bool();
            let ok = match &mut a.surface {
                Some(s) => s.resize(w as u32, h as u32).is_ok(),
                None => false,
            };
            if !ok {
                a.surface = None;
                a.surface = a.kit.gfx.surface(hwnd, w as u32, h as u32).ok();
            }
        });
        draw(hwnd);
    }
}

fn draw(hwnd: HWND) {
    let state = with(|a| {
        let Some(s) = a.surface.take() else {
            return Ok(false);
        };
        let kit = a.kit.clone();
        let mut moving = false;
        let r = kit.gfx.draw(&s, |dc| {
            unsafe { dc.SetTransform(&windows_numerics::Matrix3x2::scale(a.scale, a.scale)) };
            moving = a.paint();
        });
        a.surface = Some(s);
        if a.quick.as_ref().is_none_or(|q| q.media.is_none()) {
            // The hole is closed now.
            a.stage = None;
        }
        r.map(|_| moving)
    });
    match state {
        Some(Ok(true)) => unsafe {
            let _ = InvalidateRect(Some(hwnd), None, false);
        },
        Some(Err(e)) => {
            // The graphics device went away: build everything again, once.
            crate::log!("Se perdió el dispositivo gráfico ({e}); lo vuelvo a crear");
            let ok = with(|a| {
                let gfx = Rc::new(Gfx::new()?);
                a.rebuild(gfx)?;
                let (w, h) = (a.size.0 * a.scale, a.size.1 * a.scale);
                a.surface = Some(
                    a.kit
                        .gfx
                        .surface(hwnd, w.round() as u32, h.round() as u32)?,
                );
                Result::Ok(())
            });
            if let Some(Ok(())) = ok {
                unsafe {
                    let _ = InvalidateRect(Some(hwnd), None, false);
                }
            }
        }
        _ => {}
    }
}

fn point(lp: LPARAM) -> (i32, i32) {
    (
        (lp.0 & 0xFFFF) as i16 as i32,
        ((lp.0 >> 16) & 0xFFFF) as i16 as i32,
    )
}

/// Mouse position of a message, in logical pixels.
fn mouse(a: &App, lp: LPARAM) -> (f32, f32) {
    let (x, y) = point(lp);
    (x as f32 / a.scale, y as f32 / a.scale)
}

fn hit_test(hwnd: HWND, lp: LPARAM) -> u32 {
    unsafe {
        let (x, y) = point(lp);
        let mut p = POINT { x, y };
        let _ = ScreenToClient(hwnd, &mut p);
        let mut r = RECT::default();
        let _ = GetClientRect(hwnd, &mut r);
        let k = scale(hwnd);
        if !IsZoomed(hwnd).as_bool() {
            let b = (6.0 * k) as i32;
            let (l, t) = (p.x < b, p.y < b);
            let (rt, bt) = (p.x >= r.right - b, p.y >= r.bottom - b);
            let edge = match (l, t, rt, bt) {
                (true, true, ..) => HTTOPLEFT,
                (_, true, true, _) => HTTOPRIGHT,
                (true, _, _, true) => HTBOTTOMLEFT,
                (_, _, true, true) => HTBOTTOMRIGHT,
                (true, ..) => HTLEFT,
                (_, true, ..) => HTTOP,
                (_, _, true, _) => HTRIGHT,
                (.., true) => HTBOTTOM,
                _ => HTCLIENT,
            };
            if edge != HTCLIENT {
                return edge;
            }
        }
        let (x, y) = (p.x as f32 / k, p.y as f32 / k);
        let free = with(|a| y < paint::HEADER && a.hit(x, y).is_none()).unwrap_or(false);
        if free { HTCAPTION } else { HTCLIENT }
    }
}

fn save_place(hwnd: HWND) {
    unsafe {
        let mut p = WINDOWPLACEMENT {
            length: size_of::<WINDOWPLACEMENT>() as u32,
            ..Default::default()
        };
        if GetWindowPlacement(hwnd, &mut p).is_err() {
            return;
        }
        // Workspace coordinates: move them to the screen's.
        let mut r = p.rcNormalPosition;
        let m = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
        let mut i = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if GetMonitorInfoW(m, &mut i).as_bool() {
            let _ = OffsetRect(
                &mut r,
                i.rcWork.left - i.rcMonitor.left,
                i.rcWork.top - i.rcMonitor.top,
            );
        }
        with(|a| {
            a.set.ventana = Some([r.left, r.top, r.right - r.left, r.bottom - r.top]);
            a.remember_tabs();
            a.set.maximizada = p.showCmd == SW_SHOWMAXIMIZED.0 as u32;
            a.save();
        });
    }
}

extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        if shell::menu_message(msg, wp, lp) {
            return LRESULT(0);
        }
        match msg {
            // No frame: the whole window is ours. Maximized, it is the work area.
            WM_NCCALCSIZE if wp.0 != 0 => {
                if IsZoomed(hwnd).as_bool() {
                    let p = &mut *(lp.0 as *mut NCCALCSIZE_PARAMS);
                    let m = MonitorFromRect(&p.rgrc[0], MONITOR_DEFAULTTONEAREST);
                    let mut i = MONITORINFO {
                        cbSize: size_of::<MONITORINFO>() as u32,
                        ..Default::default()
                    };
                    if GetMonitorInfoW(m, &mut i).as_bool() {
                        p.rgrc[0] = i.rcWork;
                    }
                }
                return LRESULT(0);
            }
            WM_NCHITTEST => return LRESULT(hit_test(hwnd, lp) as isize),
            // Keeps Windows from drawing its old title bar over ours.
            WM_NCACTIVATE => return DefWindowProcW(hwnd, msg, wp, LPARAM(-1)),
            WM_GETMINMAXINFO => {
                let k = scale(hwnd);
                let i = &mut *(lp.0 as *mut MINMAXINFO);
                i.ptMinTrackSize = POINT {
                    x: (MIN_SIZE.0 * k) as i32,
                    y: (MIN_SIZE.1 * k) as i32,
                };
                return LRESULT(0);
            }
            WM_ERASEBKGND => return LRESULT(1),
            WM_PAINT => {
                let _ = ValidateRect(Some(hwnd), None);
                draw(hwnd);
                return LRESULT(0);
            }
            WM_SIZE => {
                resized(hwnd);
                return LRESULT(0);
            }
            WM_DPICHANGED => {
                let r = *(lp.0 as *const RECT);
                let _ = SetWindowPos(
                    hwnd,
                    None,
                    r.left,
                    r.top,
                    r.right - r.left,
                    r.bottom - r.top,
                    SWP_NOZORDER | SWP_NOACTIVATE,
                );
                resized(hwnd);
                return LRESULT(0);
            }
            WM_ACTIVATE => {
                with(|a| {
                    if wp.0 & 0xFFFF != 0 {
                        // SharkCustom's colours may have changed meanwhile.
                        a.apply_theme();
                    } else if matches!(a.panel, crate::app::Panel::Menu { .. }) {
                        a.panel = crate::app::Panel::None;
                    }
                    a.redraw();
                });
            }
            WM_SETTINGCHANGE => crate::wallpaper::read_async(hwnd, WM_WALLPAPER),
            WM_WALLPAPER => {
                with(|a| {
                    a.apply_theme();
                    a.redraw();
                });
                return LRESULT(0);
            }
            WM_DONE => {
                with(App::receive);
                return LRESULT(0);
            }
            WM_TIMER if wp.0 == TOAST_TIMER => {
                let _ = KillTimer(Some(hwnd), TOAST_TIMER);
                with(|a| {
                    a.toast = None;
                    a.redraw();
                });
                return LRESULT(0);
            }
            WM_MEDIA => {
                with(|a| a.media_event(wp.0 as i32, lp.0 as u64));
                return LRESULT(0);
            }
            // Moves the position along, only while something plays.
            WM_TIMER if wp.0 == PLAY_TIMER => {
                if with(|a| a.redraw_if_playing()) == Some(false) {
                    let _ = KillTimer(Some(hwnd), PLAY_TIMER);
                }
                return LRESULT(0);
            }
            WM_TIMER if wp.0 == RETIRE_TIMER => return LRESULT(0),
            WM_SETCURSOR if (lp.0 & 0xFFFF) as u32 == HTCLIENT => {
                let text = with(|a| {
                    matches!(
                        a.hover,
                        Some(Act::QuickText | Act::Search | Act::RenameField | Act::ManyField(_))
                    )
                });
                let c = if text == Some(true) {
                    IDC_IBEAM
                } else {
                    IDC_ARROW
                };
                if let Ok(c) = LoadCursorW(None, c) {
                    SetCursor(Some(c));
                }
                return LRESULT(1);
            }
            WM_MOUSEMOVE => {
                if !TRACKING.get() {
                    TRACKING.set(true);
                    let _ = TrackMouseEvent(&mut TRACKMOUSEEVENT {
                        cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                        dwFlags: TME_LEAVE,
                        hwndTrack: hwnd,
                        dwHoverTime: 0,
                    });
                }
                with(|a| {
                    let (x, y) = mouse(a, lp);
                    a.mouse_move(x, y);
                });
                return LRESULT(0);
            }
            WM_MOUSELEAVE => {
                TRACKING.set(false);
                with(App::mouse_leave);
                return LRESULT(0);
            }
            WM_LBUTTONDOWN => {
                SetCapture(hwnd);
                with(|a| {
                    let (x, y) = mouse(a, lp);
                    a.mouse_down(x, y);
                });
                return LRESULT(0);
            }
            WM_LBUTTONDBLCLK => {
                with(|a| {
                    let (x, y) = mouse(a, lp);
                    a.double_click(x, y);
                });
                return LRESULT(0);
            }
            WM_LBUTTONUP => {
                let _ = ReleaseCapture();
                with(App::mouse_up);
                return LRESULT(0);
            }
            WM_RBUTTONUP => {
                with(|a| {
                    let (x, y) = mouse(a, lp);
                    a.right_click(x, y);
                });
                return LRESULT(0);
            }
            WM_MBUTTONUP => {
                with(|a| {
                    let (x, y) = mouse(a, lp);
                    a.middle_click(x, y);
                });
                return LRESULT(0);
            }
            // Something was plugged in or taken out: arrival and removal of volumes.
            WM_DEVICECHANGE
                if matches!(wp.0 as u32, DBT_DEVICEARRIVAL | DBT_DEVICEREMOVECOMPLETE) =>
            {
                with(|a| crate::worker::drives_async(&a.mail));
                return LRESULT(1);
            }
            WM_XBUTTONUP => {
                with(|a| a.mouse_button((wp.0 >> 16) & 0xFFFF == 1));
                return LRESULT(1);
            }
            WM_MOUSEWHEEL => {
                let (x, y) = point(lp);
                let mut p = POINT { x, y };
                let _ = ScreenToClient(hwnd, &mut p);
                let n = ((wp.0 >> 16) & 0xFFFF) as i16 as f32 / WHEEL_DELTA as f32;
                with(|a| {
                    // MK_CONTROL: the size of the icons, as in Windows' explorer.
                    if wp.0 & 8 != 0 {
                        a.zoom(n);
                    } else {
                        a.wheel(p.x as f32 / a.scale, p.y as f32 / a.scale, n);
                    }
                });
                return LRESULT(0);
            }
            WM_KEYDOWN | WM_SYSKEYDOWN => {
                let alt = msg == WM_SYSKEYDOWN && lp.0 & (1 << 29) != 0;
                if with(|a| a.key(VIRTUAL_KEY(wp.0 as u16), alt)) == Some(true) {
                    return LRESULT(0);
                }
            }
            WM_CHAR => {
                let u = wp.0 as u16;
                let c = match u {
                    0xD800..=0xDBFF => {
                        HIGH.set(u);
                        None
                    }
                    0xDC00..=0xDFFF => char::decode_utf16([HIGH.replace(0), u])
                        .next()
                        .and_then(|c| c.ok()),
                    _ => char::from_u32(u as u32),
                };
                if let Some(c) = c {
                    with(|a| a.typed(c));
                }
                return LRESULT(0);
            }
            WM_COPYDATA => {
                let d = &*(lp.0 as *const COPYDATASTRUCT);
                if d.dwData == 1 {
                    if d.cbData > 0 && !d.lpData.is_null() {
                        use std::os::windows::ffi::OsStringExt;
                        let t = std::slice::from_raw_parts(
                            d.lpData as *const u16,
                            d.cbData as usize / 2,
                        );
                        let p = PathBuf::from(std::ffi::OsString::from_wide(t));
                        with(|a| a.open_outside(p));
                    }
                    if IsIconic(hwnd).as_bool() {
                        let _ = ShowWindow(hwnd, SW_RESTORE);
                    }
                    let _ = SetForegroundWindow(hwnd);
                }
                return LRESULT(1);
            }
            WM_CLOSE => {
                // Closing now would cut a copy in half.
                let busy = with(|a| {
                    a.closing = a.running > 0;
                    if a.closing {
                        a.say("Termino con tus archivos y me cierro", false);
                    }
                    a.closing
                });
                if busy != Some(false) {
                    return LRESULT(0);
                }
                save_place(hwnd);
                let _ = DestroyWindow(hwnd);
                return LRESULT(0);
            }
            WM_DESTROY => {
                let _ = RevokeDragDrop(hwnd);
                PostQuitMessage(0);
                return LRESULT(0);
            }
            _ => {}
        }
        DefWindowProcW(hwnd, msg, wp, lp)
    }
}
