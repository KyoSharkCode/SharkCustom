//! Preview beside a bar app when the mouse rests on it: the app's name and, for
//! each of its windows, a live thumbnail (drawn by DWM, so it costs us nothing
//! while it is open) with its title and a button to close it.

use crate::gfx::*;
use crate::layout::Edge;
use crate::winutil::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::Graphics::Gdi::{MONITOR_DEFAULTTONEAREST, MonitorFromRect};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::Result;

const PAD: f32 = 10.0;
const HEADER: f32 = 26.0;
const CARD_W: f32 = 208.0;
const THUMB_H: f32 = 118.0;
const TITLE_H: f32 = 28.0;
const GAP: f32 = 8.0;
const PER_ROW: usize = 4;
/// Live pictures wait for the grow animation: DWM draws them outside our surface,
/// so they would not follow its zoom.
pub const TIMER_THUMBS: usize = 1;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Act {
    Activate(HWND),
    Close(HWND),
}

pub struct Preview {
    pub hwnd: HWND,
    surface: Option<Surface>,
    scale: f32,
    /// Index of the app in the bar's list, and the bar it belongs to.
    pub app: Option<(HWND, usize)>,
    name: String,
    icon: Option<ID2D1Bitmap1>,
    wins: Vec<(HWND, String)>,
    thumbs: Vec<isize>,
    hits: Vec<(D2D_RECT_F, Act)>,
    hover: Option<Act>,
    /// Centre of the app icon it grows out of (screen pixels).
    origin: (i32, i32),
}

impl Preview {
    pub fn new(hwnd: HWND) -> Preview {
        Preview {
            hwnd,
            surface: None,
            scale: 1.0,
            app: None,
            name: String::new(),
            icon: None,
            wins: Vec::new(),
            thumbs: Vec::new(),
            hits: Vec::new(),
            hover: None,
            origin: (0, 0),
        }
    }

    pub fn is_open(&self) -> bool {
        self.surface.is_some()
    }

    fn px(&self, v: f32) -> f32 {
        (v * self.scale).round()
    }

    fn size(&self) -> (f32, f32) {
        if self.wins.is_empty() {
            // Just the name, like a tooltip.
            return (0.0, self.px(32.0));
        }
        let n = self.wins.len();
        let cols = n.min(PER_ROW) as f32;
        let rows = n.div_ceil(PER_ROW) as f32;
        (
            self.px(PAD * 2.0 + cols * CARD_W + (cols - 1.0) * GAP),
            self.px(PAD * 2.0 + HEADER + rows * (THUMB_H + TITLE_H) + (rows - 1.0) * GAP),
        )
    }

    /// Shows the preview for an app. `anchor` is the app icon's screen rectangle.
    #[allow(clippy::too_many_arguments)]
    pub fn open(
        &mut self,
        gfx: &Gfx,
        bar: HWND,
        idx: usize,
        name: &str,
        icon: Option<ID2D1Bitmap1>,
        wins: &[HWND],
        anchor: RECT,
        edge: Edge,
    ) {
        let mon = unsafe { MonitorFromRect(&anchor, MONITOR_DEFAULTTONEAREST) };
        self.scale = monitor_scale(mon);
        self.app = Some((bar, idx));
        self.name = name.to_string();
        self.icon = icon;
        self.wins = wins
            .iter()
            .take(12)
            .map(|&h| (h, window_title(h)))
            .collect();
        self.hover = None;
        let (mut w, h) = self.size();
        if self.wins.is_empty() {
            let f = gfx.text_format(self.px(13.0), DWRITE_FONT_WEIGHT_SEMI_BOLD);
            let tw = f
                .map(|f| gfx.text_width(name, &f))
                .unwrap_or(self.px(120.0));
            w = (tw + self.px(24.0)).ceil();
        }
        let (wi, hi) = (w as i32, h as i32);
        let (_, work) = monitor_rects(mon);
        let gap = self.px(12.0) as i32;
        let (cx, cy) = (
            (anchor.left + anchor.right) / 2,
            (anchor.top + anchor.bottom) / 2,
        );
        self.origin = (cx, cy);
        let (mut x, mut y) = match edge {
            Edge::Left => (anchor.right + gap, cy - hi / 2),
            Edge::Right => (anchor.left - gap - wi, cy - hi / 2),
            Edge::Bottom => (cx - wi / 2, anchor.top - gap - hi),
        };
        x = x.clamp(work.left, (work.right - wi).max(work.left));
        y = y.clamp(work.top, (work.bottom - hi).max(work.top));
        self.unregister();
        unsafe {
            let _ = SetWindowPos(self.hwnd, Some(HWND_TOPMOST), x, y, wi, hi, SWP_NOACTIVATE);
        }
        let fresh = self.surface.is_none();
        match &mut self.surface {
            Some(s) => {
                let _ = s.resize(wi as u32, hi as u32);
            }
            None => match gfx.surface(self.hwnd, wi as u32, hi as u32) {
                Ok(s) => {
                    gfx.grow_in(&s, self.hwnd, self.origin);
                    self.surface = Some(s);
                }
                Err(e) => {
                    crate::log!("No pude crear la vista previa: {e}");
                    return;
                }
            },
        }
        self.draw(gfx);
        if fresh {
            unsafe {
                SetTimer(Some(self.hwnd), TIMER_THUMBS, 260, None);
            }
        } else {
            self.register();
        }
        unsafe {
            let _ = ShowWindow(self.hwnd, SW_SHOWNOACTIVATE);
        }
    }

    /// The grow animation ended: show the live pictures.
    pub fn show_thumbs(&mut self) {
        unsafe {
            let _ = KillTimer(Some(self.hwnd), TIMER_THUMBS);
        }
        if self.is_open() && self.thumbs.is_empty() {
            self.register();
        }
    }

    pub fn close(&mut self, gfx: &Gfx) {
        unsafe {
            let _ = KillTimer(Some(self.hwnd), TIMER_THUMBS);
        }
        self.unregister();
        if let Some(s) = self.surface.take() {
            gfx.retire_into(self.hwnd, s, self.origin);
        }
        self.app = None;
        self.wins.clear();
        self.hits.clear();
        self.hover = None;
    }

    /// Card rectangles (client pixels): whole card, thumbnail area, title area.
    fn cards(&self) -> Vec<(D2D_RECT_F, D2D_RECT_F, D2D_RECT_F)> {
        (0..self.wins.len())
            .map(|i| {
                let (c, r) = ((i % PER_ROW) as f32, (i / PER_ROW) as f32);
                let x = self.px(PAD + c * (CARD_W + GAP));
                let y = self.px(PAD + HEADER + r * (THUMB_H + TITLE_H + GAP));
                let (w, th, tt) = (self.px(CARD_W), self.px(THUMB_H), self.px(TITLE_H));
                (
                    rect(x, y, x + w, y + th + tt),
                    rect(
                        x + self.px(6.0),
                        y + self.px(6.0),
                        x + w - self.px(6.0),
                        y + th,
                    ),
                    rect(x, y + th, x + w, y + th + tt),
                )
            })
            .collect()
    }

    /// Live thumbnails, fitted inside each card's thumbnail area.
    fn register(&mut self) {
        let cards = self.cards();
        for ((src, _), (_, area, _)) in self.wins.iter().zip(cards) {
            unsafe {
                let Ok(t) = DwmRegisterThumbnail(self.hwnd, *src) else {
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
        let cards = self.cards();
        let mut hits = Vec::new();
        let p = |v: f32| (v * self.scale).round();
        let (name, icon, wins, hover) = (&self.name, &self.icon, &self.wins, self.hover);
        let res = gfx.draw(s, |dc| {
            let mut paint = || -> Result<()> {
                let panel = rect(0.5, 0.5, w - 0.5, h - 0.5);
                let fg = gfx.brush(th::text(1.0))?;
                let soft = gfx.brush(th::soft(1.0))?;
                let hov = gfx.brush(th::ink(0.08))?;
                unsafe {
                    dc.FillRoundedRectangle(&rrect(panel, p(12.0)), &gfx.brush(th::surface(0.98))?);
                    dc.DrawRoundedRectangle(
                        &rrect(panel, p(12.0)),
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
                    let title_f = gfx.text_format(p(13.0), DWRITE_FONT_WEIGHT_SEMI_BOLD)?;
                    title_f.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
                    if wins.is_empty() {
                        title_f.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;
                        text(name, &title_f, rect(0.0, 0.0, w, h), &fg);
                        return Ok(());
                    }
                    let header = if wins.len() > 1 {
                        format!("{name} · {} ventanas", wins.len())
                    } else {
                        name.clone()
                    };
                    text(
                        &header,
                        &title_f,
                        rect(
                            p(PAD + 2.0),
                            p(PAD - 4.0),
                            w - p(PAD),
                            p(PAD + HEADER - 4.0),
                        ),
                        &soft,
                    );
                    let small = gfx.text_format(p(12.0), DWRITE_FONT_WEIGHT_NORMAL)?;
                    small.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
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
                    for ((hw, title), (card, area, tr)) in wins.iter().zip(&cards) {
                        let on =
                            hover == Some(Act::Activate(*hw)) || hover == Some(Act::Close(*hw));
                        if on {
                            dc.FillRoundedRectangle(&rrect(*card, p(10.0)), &hov);
                        }
                        // Under the thumbnail: the app icon, seen while a window has no
                        // live picture (e.g. minimized).
                        dc.FillRoundedRectangle(&rrect(*area, p(6.0)), &gfx.brush(th::ink(0.04))?);
                        if let Some(bmp) = icon {
                            let s = p(32.0);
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
                        let close = rect(
                            tr.right - p(28.0),
                            tr.top + p(4.0),
                            tr.right - p(6.0),
                            tr.bottom - p(2.0),
                        );
                        text(
                            title,
                            &small,
                            rect(tr.left + p(8.0), tr.top, close.left - p(4.0), tr.bottom),
                            &fg,
                        );
                        if on {
                            if hover == Some(Act::Close(*hw)) {
                                dc.FillRoundedRectangle(
                                    &rrect(close, p(6.0)),
                                    &gfx.brush(color(0.77, 0.17, 0.11, 1.0))?,
                                );
                            }
                            icons.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;
                            icons.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
                            let b = if hover == Some(Act::Close(*hw)) {
                                gfx.brush(color(1.0, 1.0, 1.0, 1.0))?
                            } else {
                                fg.clone()
                            };
                            text("\u{E8BB}", &icons, close, &b);
                        }
                        hits.push((close, Act::Close(*hw)));
                        hits.push((*card, Act::Activate(*hw)));
                    }
                }
                Ok(())
            };
            if let Err(e) = paint() {
                crate::log!("Error al pintar la vista previa: {e}");
            }
        });
        if let Err(e) = res {
            crate::log!("Error al dibujar la vista previa: {e}");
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

    /// The cursor is over the preview window.
    pub fn cursor_inside(&self) -> bool {
        let mut pt = POINT::default();
        let mut r = RECT::default();
        unsafe {
            let _ = GetCursorPos(&mut pt);
            let _ = GetWindowRect(self.hwnd, &mut r);
        }
        // A margin covers the gap between the bar and the preview.
        let m = self.px(16.0) as i32;
        self.is_open()
            && pt.x >= r.left - m
            && pt.x < r.right + m
            && pt.y >= r.top - m
            && pt.y < r.bottom + m
    }
}

fn window_title(h: HWND) -> String {
    let mut buf = [0u16; 256];
    let n = unsafe { GetWindowTextW(h, &mut buf) } as usize;
    String::from_utf16_lossy(&buf[..n])
}

/// What a click on the preview does.
pub fn run(act: Act) {
    unsafe {
        match act {
            Act::Activate(h) => {
                if IsIconic(h).as_bool() {
                    let _ = ShowWindowAsync(h, SW_RESTORE);
                }
                let _ = SetForegroundWindow(h);
            }
            Act::Close(h) => {
                let _ = PostMessageW(Some(h), WM_CLOSE, WPARAM(0), LPARAM(0));
            }
        }
    }
}
