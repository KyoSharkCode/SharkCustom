//! Calendar beside the bar's clock: today's date and a month grid with arrows.
//! Drawn only when opened or when the month changes.

use crate::calendar;
use crate::gfx::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::Result;

const W: f32 = 300.0;
const H: f32 = 404.0;
const PAD: f32 = 16.0;
const CELL: f32 = 34.0;

const DAYS: [&str; 7] = [
    "Domingo",
    "Lunes",
    "Martes",
    "Miércoles",
    "Jueves",
    "Viernes",
    "Sábado",
];

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Act {
    Previous,
    Next,
    Today,
}

pub struct CalPanel {
    pub hwnd: HWND,
    surface: Option<Surface>,
    scale: f32,
    accent: (f32, f32, f32),
    /// Month shown: (year, month 1..=12).
    shown: (i32, u32),
    hits: Vec<(D2D_RECT_F, Act)>,
    hover: Option<Act>,
}

impl CalPanel {
    pub fn new(hwnd: HWND) -> CalPanel {
        CalPanel {
            hwnd,
            surface: None,
            scale: 1.0,
            accent: (0.486, 0.776, 0.996),
            shown: (2026, 1),
            hits: Vec::new(),
            hover: None,
        }
    }

    pub fn is_open(&self) -> bool {
        self.surface.is_some()
    }

    /// Opens beside the clock: `left` is the panel's left edge, `bottom` its bottom.
    pub fn open(&mut self, gfx: &Gfx, left: i32, bottom: i32, scale: f32, accent: (f32, f32, f32)) {
        self.scale = scale;
        self.accent = accent;
        let t = unsafe { GetLocalTime() };
        self.shown = (t.wYear as i32, t.wMonth as u32);
        let (w, h) = ((W * scale).round() as i32, (H * scale).round() as i32);
        unsafe {
            let _ = SetWindowPos(
                self.hwnd,
                Some(HWND_TOPMOST),
                left,
                bottom - h,
                w,
                h,
                SWP_NOACTIVATE,
            );
        }
        match gfx.surface(self.hwnd, w as u32, h as u32) {
            Ok(s) => self.surface = Some(s),
            Err(e) => {
                crate::log!("No pude crear el calendario: {e}");
                return;
            }
        }
        self.hover = None;
        self.draw(gfx);
        unsafe {
            let _ = ShowWindow(self.hwnd, SW_SHOW);
            crate::launcher::take_focus(self.hwnd);
        }
    }

    pub fn close(&mut self) {
        if self.surface.take().is_some() {
            unsafe {
                let _ = ShowWindow(self.hwnd, SW_HIDE);
            }
        }
        self.hits.clear();
        self.hover = None;
    }

    pub fn act(&mut self, gfx: &Gfx, act: Act) {
        self.shown = match act {
            Act::Previous => calendar::add_months(self.shown.0, self.shown.1, -1),
            Act::Next => calendar::add_months(self.shown.0, self.shown.1, 1),
            Act::Today => {
                let t = unsafe { GetLocalTime() };
                (t.wYear as i32, t.wMonth as u32)
            }
        };
        self.draw(gfx);
    }

    /// Mouse wheel: changes month.
    pub fn wheel(&mut self, gfx: &Gfx, delta: i32) {
        self.act(gfx, if delta > 0 { Act::Previous } else { Act::Next });
    }

    pub fn act_at(&self, x: i32, y: i32) -> Option<Act> {
        let (x, y) = (x as f32, y as f32);
        self.hits
            .iter()
            .find(|(r, _)| x >= r.left && x < r.right && y >= r.top && y < r.bottom)
            .map(|h| h.1)
    }

    pub fn hover(&mut self, gfx: &Gfx, x: i32, y: i32) {
        let h = self.act_at(x, y);
        if h != self.hover {
            self.hover = h;
            self.draw(gfx);
        }
    }

    pub fn draw(&mut self, gfx: &Gfx) {
        let Some(s) = &self.surface else { return };
        let p = |v: f32| (v * self.scale).round();
        let (wf, hf) = (p(W), p(H));
        let t = unsafe { GetLocalTime() };
        let today = (t.wYear as i32, t.wMonth as u32, t.wDay as u32);
        let (year, month) = self.shown;
        let on_today = (year, month) == (today.0, today.1);
        let mut hits: Vec<(D2D_RECT_F, Act)> = Vec::new();
        let hover = self.hover;
        let (ar, ag, ab) = self.accent;
        let res = gfx.draw(s, |dc| {
            let mut paint = || -> Result<()> {
                let fg = gfx.brush(color(0.914, 0.922, 0.945, 1.0))?;
                let soft = gfx.brush(color(0.663, 0.686, 0.741, 1.0))?;
                let faint = gfx.brush(color(0.435, 0.459, 0.518, 1.0))?;
                let well = gfx.brush(color(1.0, 1.0, 1.0, 0.05))?;
                let hov = gfx.brush(color(1.0, 1.0, 1.0, 0.10))?;
                let border = gfx.brush(color(1.0, 1.0, 1.0, 0.12))?;
                let accent = gfx.brush(color(ar, ag, ab, 1.0))?;
                let on_accent = gfx.brush(color(0.055, 0.063, 0.082, 1.0))?;
                let small = gfx.text_format(p(13.0), DWRITE_FONT_WEIGHT_NORMAL)?;
                let big = gfx.text_format(p(20.0), DWRITE_FONT_WEIGHT_SEMI_BOLD)?;
                let month_f = gfx.text_format(p(14.0), DWRITE_FONT_WEIGHT_SEMI_BOLD)?;
                let head = gfx.text_format(p(11.0), DWRITE_FONT_WEIGHT_NORMAL)?;
                let day_f = gfx.text_format(p(13.0), DWRITE_FONT_WEIGHT_NORMAL)?;
                let day_bold = gfx.text_format(p(13.0), DWRITE_FONT_WEIGHT_BOLD)?;
                let button = gfx.text_format(p(12.0), DWRITE_FONT_WEIGHT_NORMAL)?;
                let icons = gfx.icon_format(p(11.0))?;
                unsafe {
                    for f in [&head, &day_f, &day_bold, &button] {
                        f.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;
                    }
                }
                let text = |s: &str,
                            f: &IDWriteTextFormat,
                            r: D2D_RECT_F,
                            b: &ID2D1SolidColorBrush| unsafe {
                    let w: Vec<u16> = s.encode_utf16().collect();
                    dc.DrawText(
                        &w,
                        f,
                        &r,
                        b,
                        D2D1_DRAW_TEXT_OPTIONS_CLIP,
                        DWRITE_MEASURING_MODE_NATURAL,
                    );
                };
                unsafe {
                    let panel = rect(0.5, 0.5, wf - 0.5, hf - 0.5);
                    dc.FillRoundedRectangle(
                        &rrect(panel, p(14.0)),
                        &gfx.brush(color(0.071, 0.078, 0.102, 0.98))?,
                    );
                    dc.DrawRoundedRectangle(
                        &rrect(panel, p(14.0)),
                        &gfx.brush(color(1.0, 1.0, 1.0, 0.08))?,
                        1.0,
                        None,
                    );
                }
                let (x0, x1) = (p(PAD), wf - p(PAD));
                let mut y = p(PAD);
                let weekday = DAYS[(t.wDayOfWeek as usize) % 7];
                text(weekday, &small, rect(x0, y, x1, y + p(18.0)), &soft);
                let date = format!(
                    "{} de {} de {}",
                    today.2,
                    calendar::MONTHS[(today.1 as usize).saturating_sub(1) % 12].to_lowercase(),
                    today.0
                );
                text(&date, &big, rect(x0, y + p(18.0), x1, y + p(46.0)), &fg);
                y += p(58.0);
                // Month name and arrows.
                let title = format!(
                    "{} {}",
                    calendar::MONTHS[(month as usize).saturating_sub(1) % 12],
                    year
                );
                text(
                    &title,
                    &month_f,
                    rect(x0, y, x1 - p(66.0), y + p(28.0)),
                    &fg,
                );
                for (i, (glyph, act)) in [("\u{E76B}", Act::Previous), ("\u{E76C}", Act::Next)]
                    .into_iter()
                    .enumerate()
                {
                    let bx = x1 - p(28.0) * (2 - i) as f32 - p(4.0) * (1 - i) as f32;
                    let r = rect(bx, y, bx + p(28.0), y + p(28.0));
                    unsafe {
                        dc.FillRoundedRectangle(
                            &rrect(r, p(8.0)),
                            if hover == Some(act) { &hov } else { &well },
                        )
                    };
                    text(glyph, &icons, r, &fg);
                    hits.push((r, act));
                }
                y += p(40.0);
                // Week day initials and the days.
                let cw = (x1 - x0) / 7.0;
                for (i, d) in calendar::WEEK.iter().enumerate() {
                    let cx = x0 + cw * i as f32;
                    text(d, &head, rect(cx, y, cx + cw, y + p(22.0)), &soft);
                }
                y += p(26.0);
                let weeks = calendar::weeks(year, month) as usize;
                for (i, (n, inside)) in calendar::grid(year, month)
                    .into_iter()
                    .take(weeks * 7)
                    .enumerate()
                {
                    let cx = x0 + cw * (i % 7) as f32;
                    let cy = y + p(CELL) * (i / 7) as f32;
                    let r = rect(
                        cx + p(2.0),
                        cy + p(1.0),
                        cx + cw - p(2.0),
                        cy + p(CELL) - p(1.0),
                    );
                    let is_today = inside && on_today && n == today.2;
                    if is_today {
                        unsafe { dc.FillRoundedRectangle(&rrect(r, p(8.0)), &accent) };
                    }
                    let (f, b) = if is_today {
                        (&day_bold, &on_accent)
                    } else if inside {
                        (&day_f, &fg)
                    } else {
                        (&day_f, &faint)
                    };
                    text(&n.to_string(), f, r, b);
                }
                // "Back to today", only away from the current month.
                if !on_today {
                    let r = rect(x0, hf - p(PAD) - p(32.0), x1, hf - p(PAD));
                    unsafe {
                        if hover == Some(Act::Today) {
                            dc.FillRoundedRectangle(&rrect(r, p(9.0)), &hov);
                        }
                        dc.DrawRoundedRectangle(&rrect(r, p(9.0)), &border, 1.0, None);
                    }
                    text("Volver a hoy", &button, r, &fg);
                    hits.push((r, Act::Today));
                }
                Ok(())
            };
            if let Err(e) = paint() {
                crate::log!("Error al pintar el calendario: {e}");
            }
        });
        if let Err(e) = res {
            crate::log!("Error al dibujar el calendario: {e}");
        }
        self.hits = hits;
    }
}
