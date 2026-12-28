//! Our Alt+Tab: a panel in the middle of the monitor under the mouse with a large live
//! thumbnail of every window (drawn by DWM, so they cost us nothing), the last used
//! first. The keys come from the keyboard hook (`winkey.rs`), so the panel never takes
//! the focus. It only exists while Alt is held.

use crate::alttab::{self, Move};
use crate::gfx::*;
use crate::winutil::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::Graphics::Gdi::{
    HMONITOR, MONITOR_DEFAULTTONEAREST, MonitorFromPoint, MonitorFromWindow,
};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::Result;

const PAD: f32 = 20.0;
const HEADER: f32 = 30.0;
const FOOTER: f32 = 34.0;
const CARD_W: f32 = 232.0;
const THUMB_H: f32 = 140.0;
const TITLE_H: f32 = 34.0;
const GAP: f32 = 12.0;
/// A quick Alt+Tab switches without the panel ever showing (like Windows).
pub const TIMER_SHOW: usize = 1;
const SHOW_DELAY_MS: u32 = 110;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Act {
    Pick(usize),
    Close(usize),
}

struct Card {
    hwnd: HWND,
    title: String,
    icon: Option<ID2D1Bitmap1>,
}

pub struct Switcher {
    pub hwnd: HWND,
    surface: Option<Surface>,
    scale: f32,
    monitor: HMONITOR,
    cards: Vec<Card>,
    sel: usize,
    /// Alt is held: keys still come (false once it was committed or cancelled).
    pub active: bool,
    only_monitor: bool,
    thumbs: Vec<isize>,
    hits: Vec<(D2D_RECT_F, Act)>,
    hover: Option<Act>,
}

impl Switcher {
    pub fn new(hwnd: HWND) -> Switcher {
        Switcher {
            hwnd,
            surface: None,
            scale: 1.0,
            monitor: HMONITOR::default(),
            cards: Vec::new(),
            sel: 0,
            active: false,
            only_monitor: false,
            thumbs: Vec::new(),
            hits: Vec::new(),
            hover: None,
        }
    }

    pub fn is_shown(&self) -> bool {
        self.surface.is_some()
    }

    fn px(&self, v: f32) -> f32 {
        (v * self.scale).round()
    }

    /// Alt+Tab pressed: list the windows and mark the previous one (or the last one
    /// with Shift). `icon_for` gives a window's app icon.
    pub fn open(
        &mut self,
        back: bool,
        only_monitor: bool,
        icon_for: impl Fn(HWND) -> Option<ID2D1Bitmap1>,
    ) {
        let mut pt = POINT::default();
        unsafe {
            let _ = GetCursorPos(&mut pt);
        }
        self.monitor = unsafe { MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST) };
        self.scale = monitor_scale(self.monitor);
        self.only_monitor = only_monitor;
        let own = self.hwnd;
        self.cards = crate::apps::windows_in_z_order()
            .into_iter()
            .filter(|&h| h != own)
            .filter(|&h| {
                !only_monitor
                    || unsafe { MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST) } == self.monitor
            })
            .take(self.max_cards())
            .map(|h| Card {
                hwnd: h,
                title: window_title(h),
                icon: icon_for(h),
            })
            .collect();
        self.sel = alttab::first(self.cards.len(), back);
        self.hover = None;
        self.active = true;
        unsafe {
            SetTimer(Some(self.hwnd), TIMER_SHOW, SHOW_DELAY_MS, None);
        }
    }

    /// Cards that fit on the monitor.
    fn max_cards(&self) -> usize {
        let (_, work) = monitor_rects(self.monitor);
        let h = (work.bottom - work.top) as f32 - self.px(PAD * 2.0 + HEADER + FOOTER + 80.0);
        let rows = (h / self.px(THUMB_H + TITLE_H + GAP)).floor().max(1.0) as usize;
        rows.min(5) * alttab::COLS
    }

    fn size(&self) -> (f32, f32) {
        let (cols, rows) = alttab::grid(self.cards.len());
        let (cols, rows) = (cols as f32, rows as f32);
        (
            self.px(PAD * 2.0 + cols * CARD_W + (cols - 1.0) * GAP),
            self.px(PAD * 2.0 + HEADER + FOOTER + rows * (THUMB_H + TITLE_H) + (rows - 1.0) * GAP),
        )
    }

    /// The delay passed and Alt is still held: show the panel.
    pub fn show(&mut self, gfx: &Gfx) {
        unsafe {
            let _ = KillTimer(Some(self.hwnd), TIMER_SHOW);
        }
        if !self.active || self.cards.is_empty() {
            return;
        }
        self.place(gfx);
    }

    fn place(&mut self, gfx: &Gfx) {
        let (w, h) = self.size();
        let (wi, hi) = (w as i32, h as i32);
        let (_, work) = monitor_rects(self.monitor);
        let x = work.left + ((work.right - work.left) - wi) / 2;
        let y = work.top + ((work.bottom - work.top) - hi) / 2;
        self.unregister();
        unsafe {
            let _ = SetWindowPos(self.hwnd, Some(HWND_TOPMOST), x, y, wi, hi, SWP_NOACTIVATE);
        }
        match &mut self.surface {
            Some(s) => {
                let _ = s.resize(wi as u32, hi as u32);
            }
            None => match gfx.surface(self.hwnd, wi as u32, hi as u32) {
                Ok(s) => self.surface = Some(s),
                Err(e) => {
                    // Never leave an empty window up: it would catch the clicks.
                    crate::log!("No pude crear el Alt+Tab: {e}");
                    unsafe {
                        let _ = ShowWindow(self.hwnd, SW_HIDE);
                    }
                    return;
                }
            },
        }
        self.draw(gfx);
        unsafe {
            let _ = ShowWindow(self.hwnd, SW_SHOWNOACTIVATE);
        }
        self.register();
    }

    /// Hides the panel (or forgets it, if it never showed).
    pub fn hide(&mut self, _gfx: &Gfx) {
        unsafe {
            let _ = KillTimer(Some(self.hwnd), TIMER_SHOW);
        }
        self.active = false;
        self.unregister();
        // Gone at once, like Windows' own: the window must not linger over the
        // middle of the screen, where it would catch clicks meant for others.
        self.surface = None;
        unsafe {
            let _ = ShowWindow(self.hwnd, SW_HIDE);
        }
        self.cards.clear();
        self.hits.clear();
        self.hover = None;
    }

    pub fn key(&mut self, gfx: &Gfx, m: Move) {
        self.sel = alttab::step(self.sel, self.cards.len(), m);
        if self.is_shown() {
            self.draw(gfx);
        }
    }

    /// Goes to the marked window (or `pick`) and closes the panel.
    pub fn commit(&mut self, gfx: &Gfx, pick: Option<usize>) {
        let target = self.cards.get(pick.unwrap_or(self.sel)).map(|c| c.hwnd);
        self.hide(gfx);
        if let Some(h) = target {
            activate(h);
        }
    }

    /// Closes the marked window (or `which`); the panel stays open with the rest.
    pub fn close_window(&mut self, gfx: &Gfx, which: Option<usize>) {
        let i = which.unwrap_or(self.sel);
        if i >= self.cards.len() {
            return;
        }
        let c = self.cards.remove(i);
        unsafe {
            let _ = PostMessageW(Some(c.hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
        }
        if self.cards.is_empty() {
            self.hide(gfx);
            return;
        }
        self.sel = alttab::after_close(self.sel, self.cards.len());
        self.hover = None;
        if self.is_shown() {
            self.place(gfx);
        }
    }

    /// Card rectangles (client pixels): whole card, thumbnail area, title row.
    fn card_rects(&self) -> Vec<(D2D_RECT_F, D2D_RECT_F, D2D_RECT_F)> {
        let (cols, _) = alttab::grid(self.cards.len());
        (0..self.cards.len())
            .map(|i| {
                let (c, r) = ((i % cols) as f32, (i / cols) as f32);
                let x = self.px(PAD + c * (CARD_W + GAP));
                let y = self.px(PAD + HEADER + r * (THUMB_H + TITLE_H + GAP));
                let (w, th, tt) = (self.px(CARD_W), self.px(THUMB_H), self.px(TITLE_H));
                (
                    rect(x, y, x + w, y + th + tt),
                    rect(
                        x + self.px(8.0),
                        y + self.px(8.0),
                        x + w - self.px(8.0),
                        y + th,
                    ),
                    rect(x, y + th, x + w, y + th + tt),
                )
            })
            .collect()
    }

    fn register(&mut self) {
        let rects = self.card_rects();
        for (card, (_, area, _)) in self.cards.iter().zip(rects) {
            unsafe {
                let Ok(t) = DwmRegisterThumbnail(self.hwnd, card.hwnd) else {
                    continue;
                };
                let size = DwmQueryThumbnailSourceSize(t).unwrap_or_default();
                let (aw, ah) = (area.right - area.left, area.bottom - area.top);
                let k = if size.cx > 0 && size.cy > 0 {
                    (aw / size.cx as f32).min(ah / size.cy as f32)
                } else {
                    1.0
                };
                let (tw, th) = (size.cx as f32 * k, size.cy as f32 * k);
                let l = area.left + (aw - tw) / 2.0;
                let tp = area.top + (ah - th) / 2.0;
                let props = DWM_THUMBNAIL_PROPERTIES {
                    dwFlags: DWM_TNP_RECTDESTINATION
                        | DWM_TNP_VISIBLE
                        | DWM_TNP_SOURCECLIENTAREAONLY,
                    rcDestination: RECT {
                        left: l as i32,
                        top: tp as i32,
                        right: (l + tw) as i32,
                        bottom: (tp + th) as i32,
                    },
                    fVisible: true.into(),
                    fSourceClientAreaOnly: false.into(),
                    ..Default::default()
                };
                let _ = DwmUpdateThumbnailProperties(t, &props);
                self.thumbs.push(t);
            }
        }
    }

    fn unregister(&mut self) {
        for t in self.thumbs.drain(..) {
            unsafe {
                let _ = DwmUnregisterThumbnail(t);
            }
        }
    }

    fn draw(&mut self, gfx: &Gfx) {
        let Some(s) = &self.surface else { return };
        let (w, h) = (s.w as f32, s.h as f32);
        let rects = self.card_rects();
        let mut hits = Vec::new();
        let p = |v: f32| (v * self.scale).round();
        let (cards, sel, hover) = (&self.cards, self.sel, self.hover);
        let scope = if self.only_monitor {
            "Este monitor"
        } else {
            "Todas las ventanas"
        };
        let count = match cards.len() {
            1 => "1 ventana".to_string(),
            n => format!("{n} ventanas"),
        };
        let res = gfx.draw(s, |dc| {
            let mut paint = || -> Result<()> {
                let panel = rect(0.5, 0.5, w - 0.5, h - 0.5);
                let fg = gfx.brush(th::text(1.0))?;
                let soft = gfx.brush(th::soft(1.0))?;
                let faint = gfx.brush(th::faint(1.0))?;
                let accent = gfx.brush(th::accent(1.0))?;
                unsafe {
                    dc.FillRoundedRectangle(&rrect(panel, p(18.0)), &gfx.brush(th::surface(0.97))?);
                    dc.DrawRoundedRectangle(
                        &rrect(panel, p(18.0)),
                        &gfx.brush(th::ink(0.10))?,
                        1.0,
                        None,
                    );
                    let text = |s: &str,
                                f: &IDWriteTextFormat,
                                r: D2D_RECT_F,
                                b: &ID2D1SolidColorBrush| {
                        let t: Vec<u16> = s.encode_utf16().collect();
                        dc.DrawText(
                            &t,
                            f,
                            &r,
                            b,
                            D2D1_DRAW_TEXT_OPTIONS_CLIP,
                            DWRITE_MEASURING_MODE_NATURAL,
                        );
                    };
                    let head = gfx.text_format(p(13.0), DWRITE_FONT_WEIGHT_SEMI_BOLD)?;
                    let small = gfx.text_format(p(12.0), DWRITE_FONT_WEIGHT_NORMAL)?;
                    let tiny = gfx.text_format(p(11.0), DWRITE_FONT_WEIGHT_NORMAL)?;
                    let hw = gfx.text_width(scope, &head);
                    text(
                        scope,
                        &head,
                        rect(
                            p(PAD),
                            p(PAD - 6.0),
                            p(PAD) + hw + p(4.0),
                            p(PAD + HEADER - 8.0),
                        ),
                        &fg,
                    );
                    text(
                        &count,
                        &small,
                        rect(
                            p(PAD) + hw + p(12.0),
                            p(PAD - 6.0),
                            w - p(PAD),
                            p(PAD + HEADER - 8.0),
                        ),
                        &faint,
                    );
                    // Footer with the keys.
                    let fy = h - p(PAD) - p(FOOTER) + p(10.0);
                    dc.FillRectangle(
                        &rect(p(PAD), fy - p(6.0), w - p(PAD), fy - p(5.0)),
                        &gfx.brush(th::ink(0.06))?,
                    );
                    let mut fx = p(PAD);
                    for t in [
                        "Suelta Alt para cambiar",
                        "Tab avanza · Mayús+Tab vuelve",
                        "Supr cierra la marcada",
                    ] {
                        let tw = gfx.text_width(t, &tiny);
                        if fx + tw > w - p(PAD + 90.0) {
                            break;
                        }
                        text(t, &tiny, rect(fx, fy, fx + tw + p(2.0), h - p(PAD)), &faint);
                        fx += tw + p(16.0);
                    }
                    tiny.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_TRAILING)?;
                    text(
                        "Esc cancela",
                        &tiny,
                        rect(w - p(PAD + 120.0), fy, w - p(PAD), h - p(PAD)),
                        &faint,
                    );

                    small.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
                    let sign = gfx.dwrite.CreateEllipsisTrimmingSign(&small)?;
                    small.SetTrimming(
                        &DWRITE_TRIMMING {
                            granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
                            ..Default::default()
                        },
                        &sign,
                    )?;
                    let icons = gfx.icon_format(p(10.0))?;
                    for (i, (c, (card, area, tr))) in cards.iter().zip(&rects).enumerate() {
                        let on = i == sel;
                        let hov = matches!(hover, Some(Act::Pick(j) | Act::Close(j)) if j == i);
                        if on {
                            dc.FillRoundedRectangle(
                                &rrect(*card, p(12.0)),
                                &gfx.brush(th::accent(0.14))?,
                            );
                            let inner = rect(
                                card.left + p(1.0),
                                card.top + p(1.0),
                                card.right - p(1.0),
                                card.bottom - p(1.0),
                            );
                            dc.DrawRoundedRectangle(&rrect(inner, p(11.0)), &accent, p(2.0), None);
                        } else if hov {
                            dc.FillRoundedRectangle(
                                &rrect(*card, p(12.0)),
                                &gfx.brush(th::ink(0.06))?,
                            );
                        } else {
                            dc.FillRoundedRectangle(
                                &rrect(*card, p(12.0)),
                                &gfx.brush(th::ink(0.03))?,
                            );
                        }
                        // Under the live picture: the app icon, seen while a window
                        // has none (minimized).
                        dc.FillRoundedRectangle(&rrect(*area, p(8.0)), &gfx.brush(th::ink(0.04))?);
                        if let Some(bmp) = &c.icon {
                            let s = p(40.0);
                            let (x, y) = (
                                (area.left + area.right - s) / 2.0,
                                (area.top + area.bottom - s) / 2.0,
                            );
                            dc.DrawBitmap(
                                bmp,
                                Some(&rect(x, y, x + s, y + s)),
                                0.6,
                                D2D1_INTERPOLATION_MODE_HIGH_QUALITY_CUBIC,
                                None,
                                None,
                            );
                        }
                        let mut left = tr.left + p(10.0);
                        if let Some(bmp) = &c.icon {
                            let s = p(18.0);
                            let y = (tr.top + tr.bottom - s) / 2.0;
                            dc.DrawBitmap(
                                bmp,
                                Some(&rect(left, y, left + s, y + s)),
                                1.0,
                                D2D1_INTERPOLATION_MODE_HIGH_QUALITY_CUBIC,
                                None,
                                None,
                            );
                            left += s + p(8.0);
                        }
                        let close = rect(
                            tr.right - p(30.0),
                            tr.top + p(6.0),
                            tr.right - p(8.0),
                            tr.bottom - p(6.0),
                        );
                        text(
                            &c.title,
                            &small,
                            rect(left, tr.top, close.left - p(4.0), tr.bottom),
                            if on { &fg } else { &soft },
                        );
                        if on || hov {
                            let over = hover == Some(Act::Close(i));
                            if over {
                                dc.FillRoundedRectangle(
                                    &rrect(close, p(6.0)),
                                    &gfx.brush(color(0.77, 0.17, 0.11, 1.0))?,
                                );
                            }
                            let b = if over {
                                gfx.brush(color(1.0, 1.0, 1.0, 1.0))?
                            } else {
                                fg.clone()
                            };
                            text("\u{E8BB}", &icons, close, &b);
                        }
                        hits.push((close, Act::Close(i)));
                        hits.push((*card, Act::Pick(i)));
                    }
                }
                Ok(())
            };
            if let Err(e) = paint() {
                crate::log!("Error al pintar el Alt+Tab: {e}");
            }
        });
        if let Err(e) = res {
            crate::log!("Error al dibujar el Alt+Tab: {e}");
        }
        self.hits = hits;
    }

    pub fn act_at(&self, x: i32, y: i32) -> Option<Act> {
        let (x, y) = (x as f32, y as f32);
        self.hits
            .iter()
            .find(|(r, _)| x >= r.left && x < r.right && y >= r.top && y < r.bottom)
            .map(|(_, a)| *a)
    }

    pub fn hover(&mut self, gfx: &Gfx, x: i32, y: i32) {
        let h = self.act_at(x, y);
        if h != self.hover {
            self.hover = h;
            self.draw(gfx);
        }
    }
}

fn window_title(h: HWND) -> String {
    let mut buf = [0u16; 256];
    let n = unsafe { GetWindowTextW(h, &mut buf) } as usize;
    String::from_utf16_lossy(&buf[..n])
}

/// Brings a window to the front (restoring it if minimized). Windows lets only the
/// process that got the last input do this; if it refuses, borrow the foreground
/// thread's input for a moment, as `launcher::take_focus` does.
pub fn activate(h: HWND) {
    unsafe {
        if IsIconic(h).as_bool() {
            let _ = ShowWindowAsync(h, SW_RESTORE);
        }
        if SetForegroundWindow(h).as_bool() && GetForegroundWindow() == h {
            return;
        }
        let fg = GetForegroundWindow();
        let fg_thread = GetWindowThreadProcessId(fg, None);
        use windows::Win32::System::Threading::{AttachThreadInput, GetCurrentThreadId};
        let me = GetCurrentThreadId();
        if fg_thread != 0 && fg_thread != me {
            let _ = AttachThreadInput(me, fg_thread, true);
            let _ = BringWindowToTop(h);
            let _ = SetForegroundWindow(h);
            let _ = AttachThreadInput(me, fg_thread, false);
        }
    }
}
