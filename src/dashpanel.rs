//! Dashboard beside the bar's clock: big clock and date, PC usage and the music
//! that is playing. Updated once a second, only while it is open.

use crate::gfx::*;
use crate::media::Track;
use crate::sysinfo::Usage;
use std::sync::Arc;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::Result;

const W: f32 = 500.0;
const H: f32 = 196.0;
const PAD: f32 = 22.0;
const COL2: f32 = 196.0;
const COL3: f32 = 352.0;

/// Timer on the panel window that checks, while it was opened by hovering the
/// island, whether the cursor has left it.
pub const HOVER_TIMER: usize = 1;
const HOVER_CHECK_MS: u32 = 150;

/// Timer on the panel window for the fade from placeholders to content.
pub const REVEAL_TIMER: usize = 2;
const REVEAL: std::time::Duration = std::time::Duration::from_millis(260);

/// Grey placeholders where the content goes, in panel units: (left, top, right,
/// bottom, radius). The island draws them while it grows; the panel fades from
/// them to the real content.
fn skeleton() -> Vec<(f32, f32, f32, f32, f32)> {
    let mut v = vec![
        // Clock column.
        (PAD, PAD + 6.0, PAD + 130.0, PAD + 50.0, 8.0),
        (PAD, PAD + 64.0, PAD + 120.0, PAD + 74.0, 5.0),
        (PAD, PAD + 92.0, PAD + 150.0, PAD + 100.0, 4.0),
        // Music column.
        (COL3, PAD, W - PAD, PAD + 78.0, 10.0),
        (COL3, PAD + 86.0, COL3 + 100.0, PAD + 96.0, 5.0),
        (COL3, PAD + 102.0, COL3 + 80.0, PAD + 110.0, 4.0),
        (COL3, PAD + 122.0, W - PAD, PAD + 126.0, 2.0),
    ];
    let row_h = (H - PAD * 2.0) / 4.0;
    for i in 0..4 {
        let y = PAD + i as f32 * row_h;
        v.push((COL2, y + 4.0, COL2 + 56.0, y + 12.0, 4.0));
        v.push((COL3 - 50.0, y + 4.0, COL3 - 16.0, y + 12.0, 4.0));
        v.push((COL2, y + 22.0, COL3 - 16.0, y + 26.0, 2.0));
    }
    let bw = (W - PAD - COL3) / 3.0;
    let cy = H - PAD - 13.0;
    for i in 0..3 {
        let cx = COL3 + bw * (i as f32 + 0.5);
        v.push((cx - 8.0, cy - 8.0, cx + 8.0, cy + 8.0, 8.0));
    }
    v
}

/// Draws the placeholders. `sx`, `sy`: pixels per panel unit.
pub fn draw_skeleton(dc: &ID2D1DeviceContext, gfx: &Gfx, sx: f32, sy: f32, alpha: f32) {
    if alpha <= 0.0 {
        return;
    }
    let Ok(b) = gfx.brush(color(1.0, 1.0, 1.0, 0.07 * alpha.min(1.0))) else {
        return;
    };
    for (l, t, r, bo, rad) in skeleton() {
        let k = sx.min(sy);
        unsafe {
            dc.FillRoundedRectangle(&rrect(rect(l * sx, t * sy, r * sx, bo * sy), rad * k), &b);
        }
    }
}

/// Panel size in panel units, for the island that grows into it.
pub const PANEL_UNITS: (f32, f32) = (W, H);

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Act {
    Previous,
    Toggle,
    Next,
}

pub struct DashPanel {
    pub hwnd: HWND,
    surface: Option<Surface>,
    scale: f32,
    usage: Usage,
    track: Option<Track>,
    cover: Option<(Arc<Vec<u8>>, ID2D1Bitmap1)>,
    hits: Vec<(D2D_RECT_F, Act)>,
    hover: Option<Act>,
    /// Opened from the island by the mouse: closes when the mouse leaves, never
    /// takes the keyboard focus.
    pub hover_mode: bool,
    /// Fading from the placeholders to the content (opened from the island).
    reveal: Option<std::time::Instant>,
}

const DAYS: [&str; 7] = [
    "Domingo",
    "Lunes",
    "Martes",
    "Miércoles",
    "Jueves",
    "Viernes",
    "Sábado",
];
const MONTHS: [&str; 12] = [
    "enero",
    "febrero",
    "marzo",
    "abril",
    "mayo",
    "junio",
    "julio",
    "agosto",
    "septiembre",
    "octubre",
    "noviembre",
    "diciembre",
];

fn mmss(secs: f64) -> String {
    let s = secs.max(0.0) as u64;
    format!("{}:{:02}", s / 60, s % 60)
}

impl DashPanel {
    pub fn new(hwnd: HWND) -> DashPanel {
        DashPanel {
            hwnd,
            surface: None,
            scale: 1.0,
            usage: Usage::default(),
            track: None,
            cover: None,
            hits: Vec::new(),
            hover: None,
            hover_mode: false,
            reveal: None,
        }
    }

    /// Size in pixels at a scale.
    pub fn size(scale: f32) -> (i32, i32) {
        ((W * scale).round() as i32, (H * scale).round() as i32)
    }

    pub fn rect(&self) -> RECT {
        let mut r = RECT::default();
        unsafe {
            let _ = GetWindowRect(self.hwnd, &mut r);
        }
        r
    }

    fn px(&self, v: f32) -> f32 {
        (v * self.scale).round()
    }

    pub fn is_open(&self) -> bool {
        self.surface.is_some()
    }

    pub fn open(&mut self, gfx: &Gfx, usage: Usage, left: i32, bottom: i32, scale: f32) {
        let (_, h) = DashPanel::size(scale);
        self.open_at(gfx, usage, left, bottom - h, scale, false);
    }

    /// Opens with its top-left corner at (x, y). `hover_mode`: see the field.
    pub fn open_at(
        &mut self,
        gfx: &Gfx,
        usage: Usage,
        x: i32,
        y: i32,
        scale: f32,
        hover_mode: bool,
    ) {
        self.scale = scale;
        self.usage = usage;
        self.hover_mode = hover_mode;
        let (w, h) = DashPanel::size(scale);
        unsafe {
            let _ = SetWindowPos(self.hwnd, Some(HWND_TOPMOST), x, y, w, h, SWP_NOACTIVATE);
        }
        match gfx.surface(self.hwnd, w as u32, h as u32) {
            Ok(s) => self.surface = Some(s),
            Err(e) => {
                crate::log!("No pude crear el panel de la hora: {e}");
                return;
            }
        }
        self.hover = None;
        self.reveal = Some(std::time::Instant::now());
        self.draw(gfx);
        unsafe {
            SetTimer(Some(self.hwnd), REVEAL_TIMER, 15, None);
            if hover_mode {
                let _ = ShowWindow(self.hwnd, SW_SHOWNOACTIVATE);
                SetTimer(Some(self.hwnd), HOVER_TIMER, HOVER_CHECK_MS, None);
            } else {
                let _ = ShowWindow(self.hwnd, SW_SHOW);
                crate::launcher::take_focus(self.hwnd);
            }
        }
    }

    /// True while the cursor is over the panel. Used by the hover check: a timer
    /// (only while the panel was opened by hovering the island) instead of
    /// WM_MOUSELEAVE, which Windows sends at once when the panel appears under a
    /// cursor that has not moved yet, and which made the island open and close in a loop.
    pub fn cursor_inside(&self) -> bool {
        let mut p = POINT::default();
        let r = self.rect();
        unsafe {
            if GetCursorPos(&mut p).is_err() {
                return true;
            }
        }
        p.x >= r.left && p.x < r.right && p.y >= r.top && p.y < r.bottom
    }

    pub fn close(&mut self) {
        unsafe {
            let _ = KillTimer(Some(self.hwnd), HOVER_TIMER);
            let _ = KillTimer(Some(self.hwnd), REVEAL_TIMER);
        }
        self.reveal = None;
        if self.surface.take().is_some() {
            unsafe {
                let _ = ShowWindow(self.hwnd, SW_HIDE);
            }
        }
        self.hits.clear();
        self.hover = None;
        self.track = None;
        self.cover = None;
    }

    pub fn set_usage(&mut self, gfx: &Gfx, usage: Usage) {
        self.usage = usage;
        self.draw(gfx);
    }

    pub fn set_track(&mut self, gfx: &Gfx, track: Option<Track>) {
        let new_cover = track.as_ref().and_then(|t| t.cover.clone());
        let same = match (&self.cover, &new_cover) {
            (Some((a, _)), Some(b)) => Arc::ptr_eq(a, b),
            (None, None) => true,
            _ => false,
        };
        if !same {
            self.cover = new_cover.and_then(|bytes| {
                let max = self.px(160.0) as u32;
                gfx.image_bitmap(&bytes, max).map(|b| (bytes, b))
            });
        }
        if self.track != track {
            self.track = track;
            self.draw(gfx);
        }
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

    /// One frame of the fade from placeholders to content.
    pub fn reveal_step(&mut self, gfx: &Gfx) {
        if self.reveal.is_some_and(|s| s.elapsed() >= REVEAL) {
            self.reveal = None;
            unsafe {
                let _ = KillTimer(Some(self.hwnd), REVEAL_TIMER);
            }
        }
        self.draw(gfx);
    }

    fn draw(&mut self, gfx: &Gfx) {
        if !self.is_open() {
            return;
        }
        // Content opacity: fades in over the placeholders after opening.
        let k = self
            .reveal
            .map(|s| {
                let t = (s.elapsed().as_secs_f32() / REVEAL.as_secs_f32()).min(1.0);
                1.0 - (1.0 - t).powi(3)
            })
            .unwrap_or(1.0);
        let p = |v: f32| (v * self.scale).round();
        let (wf, hf) = (p(W), p(H));
        // Music column geometry and buttons.
        let cover_r = rect(p(COL3), p(PAD), p(W - PAD), p(PAD + 78.0));
        let ctrl_y = H - PAD - 26.0;
        let bw = (W - PAD - COL3) / 3.0;
        let buttons = [Act::Previous, Act::Toggle, Act::Next];
        let mut hits: Vec<(D2D_RECT_F, Act)> = Vec::new();
        if self.track.is_some() {
            for (i, a) in buttons.iter().enumerate() {
                let x0 = COL3 + i as f32 * bw;
                hits.push((rect(p(x0), p(ctrl_y), p(x0 + bw), p(ctrl_y + 26.0)), *a));
            }
            hits.push((cover_r, Act::Toggle));
        }
        self.hits = hits;
        let hits = &self.hits;
        let hover = self.hover;
        let usage = &self.usage;
        let track = self.track.as_ref();
        let cover = self.cover.as_ref().map(|c| &c.1);
        let t = unsafe { GetLocalTime() };
        let h12 = crate::config::CLOCK_12H.load(std::sync::atomic::Ordering::Relaxed);
        let (hour, suffix) = crate::config::clock_hour(t.wHour, h12);
        let hour = if h12 { hour } else { format!("{:02}", t.wHour) };
        let time = format!("{hour}:{:02}", t.wMinute);
        let date = format!(
            "{}, {} de {}",
            DAYS[(t.wDayOfWeek as usize) % 7],
            t.wDay,
            MONTHS[(t.wMonth as usize).saturating_sub(1) % 12]
        );
        let uptime = format!("Encendido desde hace {}", crate::sysinfo::uptime_text());
        let Some(s) = &self.surface else { return };
        let res = gfx.draw(s, |dc| {
            let paint = || -> Result<()> {
                let fg = gfx.brush(color(0.914, 0.922, 0.945, k))?;
                let soft = gfx.brush(color(0.663, 0.686, 0.741, k))?;
                let faint = gfx.brush(color(0.663, 0.686, 0.741, 0.75 * k))?;
                let accent = gfx.brush(color(0.486, 0.776, 0.996, k))?;
                let track_b = gfx.brush(color(1.0, 1.0, 1.0, 0.10 * k))?;
                let well = gfx.brush(color(1.0, 1.0, 1.0, 0.05 * k))?;
                let hov = gfx.brush(color(1.0, 1.0, 1.0, 0.08 * k))?;
                let big = gfx.text_format(p(44.0), DWRITE_FONT_WEIGHT_SEMI_BOLD)?;
                let ampm = gfx.text_format(p(14.0), DWRITE_FONT_WEIGHT_SEMI_BOLD)?;
                let text = gfx.text_format(p(13.0), DWRITE_FONT_WEIGHT_NORMAL)?;
                let small = gfx.text_format(p(11.0), DWRITE_FONT_WEIGHT_NORMAL)?;
                let small_bold = gfx.text_format(p(11.0), DWRITE_FONT_WEIGHT_SEMI_BOLD)?;
                let title_f = gfx.text_format(p(12.0), DWRITE_FONT_WEIGHT_SEMI_BOLD)?;
                let icons = gfx.icon_format(p(13.0))?;
                let note = gfx.icon_format(p(22.0))?;
                unsafe {
                    small_bold.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_TRAILING)?;
                    for f in [&title_f, &small, &text] {
                        let sign = gfx.dwrite.CreateEllipsisTrimmingSign(f)?;
                        let trim = DWRITE_TRIMMING {
                            granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
                            ..Default::default()
                        };
                        f.SetTrimming(&trim, &sign)?;
                    }
                }
                let draw = |s: &str,
                            f: &IDWriteTextFormat,
                            r: D2D_RECT_F,
                            b: &ID2D1SolidColorBrush| unsafe {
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
                let bar = |x0: f32, x1: f32, y: f32, frac: f32| -> Result<()> {
                    unsafe {
                        let r = rect(p(x0), p(y), p(x1), p(y) + p(4.0));
                        dc.FillRoundedRectangle(&rrect(r, p(2.0)), &track_b);
                        // Bars grow from empty while the content fades in.
                        let f = frac.clamp(0.0, 1.0) * k;
                        if f > 0.0 {
                            let fr = rect(r.left, r.top, r.left + (r.right - r.left) * f, r.bottom);
                            dc.FillRoundedRectangle(&rrect(fr, p(2.0)), &accent);
                        }
                    }
                    Ok(())
                };
                unsafe {
                    let panel = rect(0.5, 0.5, wf - 0.5, hf - 0.5);
                    dc.FillRoundedRectangle(
                        &rrect(panel, p(16.0)),
                        &gfx.brush(color(0.071, 0.078, 0.102, 0.98))?,
                    );
                    dc.DrawRoundedRectangle(
                        &rrect(panel, p(16.0)),
                        &gfx.brush(color(1.0, 1.0, 1.0, 0.08))?,
                        1.0,
                        None,
                    );
                }
                if k < 1.0 {
                    draw_skeleton(dc, gfx, self.scale, self.scale, 1.0 - k);
                }
                // Clock column.
                let time_r = rect(p(PAD), p(PAD), p(COL2 - 12.0), p(PAD + 56.0));
                draw(&time, &big, time_r, &fg);
                if let Some(sfx) = suffix {
                    let tw = gfx.text_width(&time, &big);
                    let x = time_r.left + tw + p(6.0);
                    draw(
                        sfx,
                        &ampm,
                        rect(x, time_r.top + p(18.0), p(COL2), time_r.bottom),
                        &soft,
                    );
                }
                draw(
                    &date,
                    &text,
                    rect(p(PAD), p(PAD + 60.0), p(COL2 - 8.0), p(PAD + 80.0)),
                    &fg,
                );
                draw(
                    &uptime,
                    &small,
                    rect(p(PAD), p(PAD + 88.0), p(COL2 - 8.0), p(PAD + 104.0)),
                    &faint,
                );
                // Usage column.
                let pct =
                    |v: Option<f64>| v.map(|v| format!("{v:.0} %")).unwrap_or_else(|| "–".into());
                let (used, total) = usage.ram;
                let rows: [(&str, String, f32); 4] = [
                    (
                        "CPU",
                        pct(usage.cpu),
                        usage.cpu.unwrap_or(0.0) as f32 / 100.0,
                    ),
                    (
                        "GPU",
                        pct(usage.gpu),
                        usage.gpu.unwrap_or(0.0) as f32 / 100.0,
                    ),
                    (
                        "RAM",
                        format!(
                            "{} / {:.0} GB",
                            crate::sysinfo::gb(used),
                            total as f64 / 1024f64.powi(3)
                        ),
                        if total > 0 {
                            used as f32 / total as f32
                        } else {
                            0.0
                        },
                    ),
                    (
                        "Temperatura GPU",
                        usage
                            .gpu_temp
                            .map(|t| format!("{t} °C"))
                            .unwrap_or_else(|| "–".into()),
                        usage.gpu_temp.map(|t| t as f32 / 100.0).unwrap_or(0.0),
                    ),
                ];
                let row_h = (H - PAD * 2.0) / 4.0;
                for (i, (label, value, frac)) in rows.iter().enumerate() {
                    let y = PAD + i as f32 * row_h;
                    draw(
                        label,
                        &small,
                        rect(p(COL2), p(y), p(COL3 - 16.0), p(y + 18.0)),
                        &soft,
                    );
                    draw(
                        value,
                        &small_bold,
                        rect(p(COL2), p(y), p(COL3 - 16.0), p(y + 18.0)),
                        &fg,
                    );
                    bar(COL2, COL3 - 16.0, y + 22.0, *frac)?;
                }
                // Music column.
                unsafe {
                    dc.FillRoundedRectangle(&rrect(cover_r, p(10.0)), &well);
                    match cover {
                        Some(bmp) => {
                            let sz = bmp.GetSize();
                            let (cw, ch) =
                                (cover_r.right - cover_r.left, cover_r.bottom - cover_r.top);
                            let k = (cw / sz.width).min(ch / sz.height);
                            let (dw, dh) = (sz.width * k, sz.height * k);
                            let x = cover_r.left + (cw - dw) / 2.0;
                            let y = cover_r.top + (ch - dh) / 2.0;
                            dc.DrawBitmap(
                                bmp,
                                Some(&rect(x, y, x + dw, y + dh)),
                                k,
                                D2D1_INTERPOLATION_MODE_HIGH_QUALITY_CUBIC,
                                None,
                                None,
                            );
                        }
                        None => draw("\u{E8D6}", &note, cover_r, &accent),
                    }
                }
                let (title, artist, frac, times, playing) = match track {
                    Some(t) => (
                        t.title.as_str(),
                        t.artist.as_str(),
                        if t.duration > 0.0 {
                            (t.position / t.duration) as f32
                        } else {
                            0.0
                        },
                        (t.duration > 0.0)
                            .then(|| format!("{} / {}", mmss(t.position), mmss(t.duration))),
                        t.playing,
                    ),
                    None => ("Nada sonando", "", 0.0, None, false),
                };
                let ty = PAD + 84.0;
                draw(
                    title,
                    &title_f,
                    rect(p(COL3), p(ty), p(W - PAD), p(ty + 17.0)),
                    &fg,
                );
                let sub = match (&times, artist.is_empty()) {
                    (Some(t), false) => format!("{artist} · {t}"),
                    (Some(t), true) => t.clone(),
                    (None, _) => artist.to_string(),
                };
                draw(
                    &sub,
                    &small,
                    rect(p(COL3), p(ty + 17.0), p(W - PAD), p(ty + 32.0)),
                    &soft,
                );
                bar(COL3, W - PAD, ty + 38.0, frac)?;
                if track.is_some() {
                    let play_glyph = if playing { "\u{E769}" } else { "\u{E768}" };
                    for (r, a) in hits.iter().take(3) {
                        if hover == Some(*a) {
                            unsafe { dc.FillRoundedRectangle(&rrect(*r, p(8.0)), &hov) };
                        }
                        let g = match a {
                            Act::Previous => "\u{E892}",
                            Act::Toggle => play_glyph,
                            Act::Next => "\u{E893}",
                        };
                        draw(g, &icons, *r, &fg);
                    }
                }
                Ok(())
            };
            if let Err(e) = paint() {
                crate::log!("Error al pintar el panel de la hora: {e}");
            }
        });
        if let Err(e) = res {
            crate::log!("Error al dibujar el panel de la hora: {e}");
        }
    }
}
