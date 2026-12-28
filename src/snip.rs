//! "Copy text from the screen" (Win+Shift+T): the screen dims, you drag over the text,
//! and that area is captured for the OCR (`ocr.rs`). The dimming is a plain layered
//! window with a hole cut where you select (no GPU surface, nothing redrawn while you
//! drag but its shape). It only exists while selecting.
//!
//! Also the small card that shows what was read, with "Quitar saltos de línea" and
//! "Otra zona".

use crate::gfx::*;
use crate::winutil::*;
use std::sync::Mutex;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::Input::KeyboardAndMouse::{ReleaseCapture, SetCapture};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{Result, w};

/// Captured area: screen rectangle and its top-down BGRA pixels.
pub struct Shot {
    pub rect: RECT,
    pub w: u32,
    pub h: u32,
    pub bgra: Vec<u8>,
}

struct State {
    hwnd: isize,
    target: isize,
    msg: u32,
    virt: RECT,
    from: Option<(i32, i32)>,
    sel: RECT,
    /// Hiding to take the picture: losing the focus then is expected.
    capturing: bool,
}

static STATE: Mutex<Option<State>> = Mutex::new(None);
static RESULT: Mutex<Option<Shot>> = Mutex::new(None);

/// Starts selecting. When done, `msg` is posted to `target` with wParam 1 (take the
/// shot with `take`) or 0 (cancelled).
pub fn start(target: HWND, msg: u32) {
    if STATE.lock().map(|s| s.is_some()).unwrap_or(true) {
        return;
    }
    unsafe {
        let virt = RECT {
            left: GetSystemMetrics(SM_XVIRTUALSCREEN),
            top: GetSystemMetrics(SM_YVIRTUALSCREEN),
            right: GetSystemMetrics(SM_XVIRTUALSCREEN) + GetSystemMetrics(SM_CXVIRTUALSCREEN),
            bottom: GetSystemMetrics(SM_YVIRTUALSCREEN) + GetSystemMetrics(SM_CYVIRTUALSCREEN),
        };
        static REGISTERED: std::sync::Once = std::sync::Once::new();
        REGISTERED.call_once(|| {
            let hinst =
                windows::Win32::System::LibraryLoader::GetModuleHandleW(None).unwrap_or_default();
            let wc = WNDCLASSW {
                lpfnWndProc: Some(proc_),
                hInstance: hinst.into(),
                lpszClassName: w!("SharkCustomZona"),
                hCursor: LoadCursorW(None, IDC_CROSS).unwrap_or_default(),
                hbrBackground: HBRUSH(GetStockObject(BLACK_BRUSH).0),
                ..Default::default()
            };
            RegisterClassW(&wc);
        });
        let hinst = windows::Win32::System::LibraryLoader::GetModuleHandleW(None).ok();
        let Ok(hwnd) = CreateWindowExW(
            WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_LAYERED,
            w!("SharkCustomZona"),
            w!("SharkCustom: elegir zona"),
            WS_POPUP,
            virt.left,
            virt.top,
            virt.right - virt.left,
            virt.bottom - virt.top,
            None,
            None,
            hinst.map(|h| h.into()),
            None,
        ) else {
            crate::log!("No pude oscurecer la pantalla para elegir la zona");
            return;
        };
        let _ = SetLayeredWindowAttributes(hwnd, COLORREF(0), 115, LWA_ALPHA);
        if let Ok(mut g) = STATE.lock() {
            *g = Some(State {
                hwnd: hwnd.0 as isize,
                target: target.0 as isize,
                msg,
                virt,
                from: None,
                sel: RECT::default(),
                capturing: false,
            });
        }
        let _ = ShowWindow(hwnd, SW_SHOW);
        crate::launcher::take_focus(hwnd);
    }
}

/// The captured area, once.
pub fn take() -> Option<Shot> {
    RESULT.lock().ok()?.take()
}

fn finish(shot: Option<Shot>) {
    let Some(st) = STATE.lock().ok().and_then(|mut g| g.take()) else {
        return;
    };
    let ok = shot.is_some();
    if let Ok(mut g) = RESULT.lock() {
        *g = shot;
    }
    unsafe {
        let _ = DestroyWindow(HWND(st.hwnd as *mut _));
        let _ = PostMessageW(
            Some(HWND(st.target as *mut _)),
            st.msg,
            WPARAM(ok as usize),
            LPARAM(0),
        );
    }
}

fn norm(a: (i32, i32), b: (i32, i32)) -> RECT {
    RECT {
        left: a.0.min(b.0),
        top: a.1.min(b.1),
        right: a.0.max(b.0),
        bottom: a.1.max(b.1),
    }
}

/// Cuts the selection out of the dimming (client coordinates).
fn set_hole(hwnd: HWND, virt: RECT, sel: Option<RECT>) {
    unsafe {
        let full = CreateRectRgn(0, 0, virt.right - virt.left, virt.bottom - virt.top);
        if let Some(r) = sel {
            let hole = CreateRectRgn(r.left, r.top, r.right, r.bottom);
            CombineRgn(Some(full), Some(full), Some(hole), RGN_DIFF);
            let _ = DeleteObject(hole.into());
        }
        // The window owns the region from here on.
        SetWindowRgn(hwnd, Some(full), true);
    }
}

/// Copies a screen rectangle.
pub fn capture(r: RECT) -> Option<Shot> {
    let (w, h) = (r.right - r.left, r.bottom - r.top);
    if w <= 0 || h <= 0 {
        return None;
    }
    unsafe {
        let screen = GetDC(None);
        let mem = CreateCompatibleDC(Some(screen));
        let bmp = CreateCompatibleBitmap(screen, w, h);
        let old = SelectObject(mem, bmp.into());
        let ok = BitBlt(mem, 0, 0, w, h, Some(screen), r.left, r.top, SRCCOPY).is_ok();
        let mut info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                biHeight: -h,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut buf = vec![0u8; (w * h * 4) as usize];
        let lines = GetDIBits(
            mem,
            bmp,
            0,
            h as u32,
            Some(buf.as_mut_ptr() as *mut _),
            &mut info,
            DIB_RGB_COLORS,
        );
        SelectObject(mem, old);
        let _ = DeleteObject(bmp.into());
        let _ = DeleteDC(mem);
        ReleaseDC(None, screen);
        if !ok || lines == 0 {
            return None;
        }
        buf.iter_mut().skip(3).step_by(4).for_each(|a| *a = 255);
        Some(Shot {
            rect: r,
            w: w as u32,
            h: h as u32,
            bgra: buf,
        })
    }
}

unsafe extern "system" fn proc_(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let virt = || STATE.lock().ok().and_then(|g| g.as_ref().map(|s| s.virt));
    match msg {
        WM_KEYDOWN if wp.0 as u16 == windows::Win32::UI::Input::KeyboardAndMouse::VK_ESCAPE.0 => {
            finish(None);
            LRESULT(0)
        }
        WM_ACTIVATE if (wp.0 & 0xFFFF) as u32 == WA_INACTIVE => {
            // Another window came to the front: give up quietly.
            let capturing = STATE
                .lock()
                .ok()
                .and_then(|g| g.as_ref().map(|s| s.capturing))
                .unwrap_or(true);
            if !capturing {
                finish(None);
            }
            LRESULT(0)
        }
        WM_RBUTTONUP => {
            finish(None);
            LRESULT(0)
        }
        WM_LBUTTONDOWN => {
            let p = lparam_point(lp.0);
            if let Ok(mut g) = STATE.lock()
                && let Some(s) = g.as_mut()
            {
                s.from = Some(p);
                s.sel = norm(p, p);
            }
            unsafe {
                SetCapture(hwnd);
            }
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            let p = lparam_point(lp.0);
            let changed = STATE.lock().ok().and_then(|mut g| {
                let s = g.as_mut()?;
                let from = s.from?;
                s.sel = norm(from, p);
                Some((s.virt, s.sel))
            });
            if let Some((v, sel)) = changed {
                set_hole(hwnd, v, Some(sel));
            }
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            unsafe {
                let _ = ReleaseCapture();
            }
            let got = STATE
                .lock()
                .ok()
                .and_then(|g| g.as_ref().map(|s| (s.virt, s.sel)));
            let Some((v, sel)) = got else {
                return LRESULT(0);
            };
            if sel.right - sel.left < 6 || sel.bottom - sel.top < 6 {
                // A click without dragging: choose again.
                if let Ok(mut g) = STATE.lock()
                    && let Some(s) = g.as_mut()
                {
                    s.from = None;
                }
                set_hole(hwnd, v, None);
                return LRESULT(0);
            }
            // Out of the way first, then take the picture of what is below.
            if let Ok(mut g) = STATE.lock()
                && let Some(s) = g.as_mut()
            {
                s.capturing = true;
            }
            unsafe {
                let _ = ShowWindow(hwnd, SW_HIDE);
                let _ = windows::Win32::Graphics::Dwm::DwmFlush();
            }
            let screen = RECT {
                left: v.left + sel.left,
                top: v.top + sel.top,
                right: v.left + sel.right,
                bottom: v.top + sel.bottom,
            };
            finish(capture(screen));
            LRESULT(0)
        }
        WM_PAINT => {
            unsafe {
                let mut ps = PAINTSTRUCT::default();
                let dc = BeginPaint(hwnd, &mut ps);
                FillRect(dc, &ps.rcPaint, HBRUSH(GetStockObject(BLACK_BRUSH).0));
                // The hint, at the top of the monitor under the mouse.
                if let Some(v) = virt() {
                    let mut pt = POINT::default();
                    let _ = GetCursorPos(&mut pt);
                    let mon = MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST);
                    let (m, _) = monitor_rects(mon);
                    let scale = monitor_scale(mon);
                    let font = CreateFontW(
                        (-20.0 * scale) as i32,
                        0,
                        0,
                        0,
                        FW_SEMIBOLD.0 as i32,
                        0,
                        0,
                        0,
                        DEFAULT_CHARSET,
                        OUT_DEFAULT_PRECIS,
                        CLIP_DEFAULT_PRECIS,
                        CLEARTYPE_QUALITY,
                        0,
                        w!("Segoe UI"),
                    );
                    let old = SelectObject(dc, font.into());
                    SetBkMode(dc, TRANSPARENT);
                    SetTextColor(dc, COLORREF(0x00FFFFFF));
                    let mut r = RECT {
                        left: m.left - v.left,
                        top: m.top - v.top + (60.0 * scale) as i32,
                        right: m.right - v.left,
                        bottom: m.top - v.top + (100.0 * scale) as i32,
                    };
                    let mut t = wide("Arrastra sobre el texto que quieres copiar · Esc cancela");
                    t.pop();
                    DrawTextW(dc, &mut t, &mut r, DT_CENTER | DT_SINGLELINE | DT_VCENTER);
                    SelectObject(dc, old);
                    let _ = DeleteObject(font.into());
                }
                let _ = EndPaint(hwnd, &ps);
            }
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
    }
}

// ---------------------------------------------------------------------------
// Result card

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum CardAct {
    OneLine,
    Again,
    Close,
    /// Opens Windows' language settings (to add Japanese).
    Languages,
}

pub enum CardState {
    Reading(String),
    Done {
        text: String,
        language: String,
        no_japanese: bool,
    },
    Failed(String),
}

pub const TIMER_CLOSE: usize = 1;
const CARD_W: f32 = 380.0;

pub struct Card {
    pub hwnd: HWND,
    surface: Option<Surface>,
    scale: f32,
    /// Screen point it sits next to.
    anchor: (i32, i32),
    pub state: CardState,
    /// The text was joined into one line.
    pub joined: bool,
    hits: Vec<(D2D_RECT_F, CardAct)>,
    hover: Option<CardAct>,
}

impl Card {
    pub fn new(hwnd: HWND) -> Card {
        Card {
            hwnd,
            surface: None,
            scale: 1.0,
            anchor: (0, 0),
            state: CardState::Reading(String::new()),
            joined: false,
            hits: Vec::new(),
            hover: None,
        }
    }

    pub fn is_open(&self) -> bool {
        self.surface.is_some()
    }

    fn px(&self, v: f32) -> f32 {
        (v * self.scale).round()
    }

    /// Shows the card below `anchor` (a screen point: the corner of the selection, or
    /// the middle of the screen for files).
    pub fn show(&mut self, gfx: &Gfx, anchor: (i32, i32), state: CardState) {
        self.anchor = anchor;
        self.state = state;
        self.joined = false;
        self.hover = None;
        self.place(gfx);
    }

    pub fn set_state(&mut self, gfx: &Gfx, state: CardState) {
        self.state = state;
        self.place(gfx);
    }

    fn lines(&self) -> Vec<String> {
        let text = match &self.state {
            CardState::Done { text, .. } => text.clone(),
            CardState::Reading(t) | CardState::Failed(t) => t.clone(),
        };
        let mut out: Vec<String> = text
            .lines()
            .filter(|l| !l.trim().is_empty())
            .take(7)
            .map(|l| crate::cliphist::preview(l, 60))
            .collect();
        if text.lines().filter(|l| !l.trim().is_empty()).count() > 7 {
            out.push("…".into());
        }
        out
    }

    fn height(&self) -> f32 {
        let n = self.lines().len().max(1) as f32;
        match &self.state {
            CardState::Reading(_) => 64.0,
            CardState::Failed(_) => 64.0 + 20.0 * n,
            CardState::Done {
                text, no_japanese, ..
            } => {
                let empty = text.trim().is_empty();
                let hint = if empty && *no_japanese { 46.0 } else { 0.0 };
                48.0 + 20.0 * n + 14.0 + 34.0 + 30.0 + hint
            }
        }
    }

    fn place(&mut self, gfx: &Gfx) {
        let mon = unsafe {
            MonitorFromPoint(
                POINT {
                    x: self.anchor.0,
                    y: self.anchor.1,
                },
                MONITOR_DEFAULTTONEAREST,
            )
        };
        self.scale = monitor_scale(mon);
        let (w, h) = (self.px(CARD_W) as i32, self.px(self.height()) as i32);
        let (_, work) = monitor_rects(mon);
        let x = (self.anchor.0 - w).clamp(work.left, (work.right - w).max(work.left));
        let mut y = self.anchor.1 + self.px(10.0) as i32;
        if y + h > work.bottom {
            y = work.bottom - h - self.px(10.0) as i32;
        }
        let y = y.max(work.top);
        unsafe {
            let _ = SetWindowPos(self.hwnd, Some(HWND_TOPMOST), x, y, w, h, SWP_NOACTIVATE);
        }
        match &mut self.surface {
            Some(s) => {
                let _ = s.resize(w as u32, h as u32);
            }
            None => match gfx.surface(self.hwnd, w as u32, h as u32) {
                Ok(s) => {
                    gfx.pop_in(&s);
                    self.surface = Some(s);
                }
                Err(e) => {
                    crate::log!("No pude enseñar el texto copiado: {e}");
                    return;
                }
            },
        }
        self.draw(gfx);
        unsafe {
            let _ = ShowWindow(self.hwnd, SW_SHOWNOACTIVATE);
            // It goes away by itself unless the mouse is on it.
            SetTimer(Some(self.hwnd), TIMER_CLOSE, 12_000, None);
        }
    }

    pub fn hide(&mut self, gfx: &Gfx) {
        unsafe {
            let _ = KillTimer(Some(self.hwnd), TIMER_CLOSE);
        }
        if let Some(s) = self.surface.take() {
            gfx.retire(self.hwnd, s);
        }
        self.hits.clear();
    }

    /// The mouse is on the card: wait again before closing.
    pub fn touch(&self) {
        unsafe {
            SetTimer(Some(self.hwnd), TIMER_CLOSE, 12_000, None);
        }
    }

    pub fn act_at(&self, x: i32, y: i32) -> Option<CardAct> {
        let (x, y) = (x as f32, y as f32);
        self.hits
            .iter()
            .find(|(r, _)| x >= r.left && x < r.right && y >= r.top && y < r.bottom)
            .map(|(_, a)| *a)
    }

    pub fn hover(&mut self, gfx: &Gfx, x: i32, y: i32) {
        self.touch();
        let h = self.act_at(x, y);
        if h != self.hover {
            self.hover = h;
            self.draw(gfx);
        }
    }

    pub fn draw(&mut self, gfx: &Gfx) {
        let Some(s) = &self.surface else { return };
        let (w, h) = (s.w as f32, s.h as f32);
        let p = |v: f32| (v * self.scale).round();
        let lines = self.lines();
        let mut hits = Vec::new();
        let (state, joined, hover) = (&self.state, self.joined, self.hover);
        let res = gfx.draw(s, |dc| {
            let mut paint = || -> Result<()> {
                let fg = gfx.brush(th::text(1.0))?;
                let soft = gfx.brush(th::soft(1.0))?;
                let faint = gfx.brush(th::faint(1.0))?;
                let panel = rect(0.5, 0.5, w - 0.5, h - 0.5);
                unsafe {
                    dc.FillRoundedRectangle(&rrect(panel, p(14.0)), &gfx.brush(th::surface(0.98))?);
                    dc.DrawRoundedRectangle(&rrect(panel, p(14.0)), &gfx.brush(th::ink(0.10))?, 1.0, None);
                    let text = |s: &str, f: &IDWriteTextFormat, r: D2D_RECT_F, b: &ID2D1SolidColorBrush| {
                        let t: Vec<u16> = s.encode_utf16().collect();
                        dc.DrawText(&t, f, &r, b, D2D1_DRAW_TEXT_OPTIONS_CLIP, DWRITE_MEASURING_MODE_NATURAL);
                    };
                    let head = gfx.text_format(p(14.0), DWRITE_FONT_WEIGHT_SEMI_BOLD)?;
                    let body = gfx.text_format(p(13.0), DWRITE_FONT_WEIGHT_NORMAL)?;
                    let small = gfx.text_format(p(11.0), DWRITE_FONT_WEIGHT_NORMAL)?;
                    let center = gfx.text_format(p(12.0), DWRITE_FONT_WEIGHT_SEMI_BOLD)?;
                    center.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;
                    let icons = gfx.icon_format(p(12.0))?;
                    let pad = p(16.0);
                    // Close button.
                    let xr = rect(w - p(36.0), p(10.0), w - p(10.0), p(34.0));
                    if hover == Some(CardAct::Close) {
                        dc.FillRoundedRectangle(&rrect(xr, p(6.0)), &gfx.brush(th::ink(0.08))?);
                    }
                    text("\u{E8BB}", &icons, xr, &soft);
                    hits.push((xr, CardAct::Close));
                    let hy = p(12.0);
                    match state {
                        CardState::Reading(msg) => {
                            let m = if msg.is_empty() { "Leyendo el texto…" } else { msg.as_str() };
                            text("\u{E721}", &icons, rect(pad, hy, pad + p(18.0), hy + p(22.0)), &gfx.brush(th::accent(1.0))?);
                            text(m, &head, rect(pad + p(26.0), hy, xr.left, hy + p(22.0)), &fg);
                            text("Con el lector de Windows, sin internet.", &small, rect(pad, hy + p(26.0), w - pad, hy + p(44.0)), &faint);
                        }
                        CardState::Failed(msg) => {
                            text("\u{E783}", &icons, rect(pad, hy, pad + p(18.0), hy + p(22.0)), &gfx.brush(th::warn(1.0))?);
                            text("No pude leer el texto", &head, rect(pad + p(26.0), hy, xr.left, hy + p(22.0)), &fg);
                            let mut y = hy + p(30.0);
                            for l in msg.lines() {
                                text(l, &body, rect(pad, y, w - pad, y + p(20.0)), &soft);
                                y += p(20.0);
                            }
                        }
                        CardState::Done { text: t, language, no_japanese } => {
                            let empty = t.trim().is_empty();
                            let (glyph, title, col) = if empty {
                                ("\u{E783}", "No encontré texto en esa zona", th::warn(1.0))
                            } else {
                                ("\u{E73E}", "Texto copiado", th::ok(1.0))
                            };
                            text(glyph, &icons, rect(pad, hy, pad + p(18.0), hy + p(22.0)), &gfx.brush(col)?);
                            let tw = gfx.text_width(title, &head);
                            text(title, &head, rect(pad + p(26.0), hy, pad + p(26.0) + tw + p(4.0), hy + p(22.0)), &fg);
                            if !empty && !language.is_empty() {
                                let lw = gfx.text_width(language, &small) + p(14.0);
                                let lx = pad + p(34.0) + tw;
                                let lr = rect(lx, hy + p(1.0), lx + lw, hy + p(21.0));
                                if lr.right < xr.left {
                                    dc.FillRoundedRectangle(&rrect(lr, p(6.0)), &gfx.brush(th::ink(0.07))?);
                                    small.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;
                                    text(language, &small, lr, &soft);
                                    small.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_LEADING)?;
                                }
                            }
                            let mut y = p(48.0);
                            let box_h = p(20.0) * lines.len().max(1) as f32 + p(14.0);
                            let br = rect(pad, y, w - pad, y + box_h);
                            dc.FillRoundedRectangle(&rrect(br, p(8.0)), &gfx.brush(th::ink(0.05))?);
                            y += p(7.0);
                            if empty {
                                text("Prueba con una zona más grande o con más contraste.", &body, rect(br.left + p(10.0), y, br.right - p(10.0), y + p(20.0)), &soft);
                            }
                            for l in &lines {
                                text(l, &body, rect(br.left + p(10.0), y, br.right - p(10.0), y + p(20.0)), &fg);
                                y += p(20.0);
                            }
                            y = br.bottom + p(10.0);
                            if empty && *no_japanese {
                                text("¿Era japonés? Windows necesita el idioma japonés instalado.", &small, rect(pad, y, w - pad, y + p(18.0)), &soft);
                                let label = "Abrir ajustes de idioma";
                                let bw = gfx.text_width(label, &center) + p(22.0);
                                let r = rect(pad, y + p(18.0), pad + bw, y + p(42.0));
                                dc.FillRoundedRectangle(&rrect(r, p(8.0)), &gfx.brush(th::ink(if hover == Some(CardAct::Languages) { 0.10 } else { 0.05 }))?);
                                text(label, &center, r, &fg);
                                hits.push((r, CardAct::Languages));
                                y += p(46.0);
                            }
                            let mut bx = pad;
                            let mut buttons = vec![("Otra zona", CardAct::Again)];
                            if !empty && !joined && t.lines().count() > 1 {
                                buttons.insert(0, ("Quitar saltos de línea", CardAct::OneLine));
                            }
                            for (label, act) in buttons {
                                let bw = gfx.text_width(label, &center) + p(22.0);
                                let r = rect(bx, y, bx + bw, y + p(30.0));
                                let a = if hover == Some(act) { 0.10 } else { 0.05 };
                                dc.FillRoundedRectangle(&rrect(r, p(8.0)), &gfx.brush(th::ink(a))?);
                                text(label, &center, r, &fg);
                                hits.push((r, act));
                                bx = r.right + p(8.0);
                            }
                            if !empty {
                                let note = if joined {
                                    "Copiado en una sola línea. También está en tu historial (Win+V)."
                                } else {
                                    "También quedó en tu historial (Win+V)."
                                };
                                text(note, &small, rect(pad, y + p(36.0), w - pad, y + p(54.0)), &faint);
                            }
                        }
                    }
                }
                Ok(())
            };
            if let Err(e) = paint() {
                crate::log!("Error al pintar el texto copiado: {e}");
            }
        });
        if let Err(e) = res {
            crate::log!("Error al dibujar el texto copiado: {e}");
        }
        self.hits = hits;
    }
}
