//! The "pliegue": a fold that hangs from the top edge of the main monitor with the
//! time and date, joined to the edge with inward curves (same gesture as the bar).

use crate::gfx::*;
use crate::winutil::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::Graphics::Gdi::HMONITOR;
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::Result;
use windows_numerics::Vector2;

const DAYS: [&str; 7] = ["dom", "lun", "mar", "mié", "jue", "vie", "sáb"];
const MONTHS: [&str; 12] = [
    "ene", "feb", "mar", "abr", "may", "jun", "jul", "ago", "sep", "oct", "nov", "dic",
];

/// A tray icon's identity: (app window, icon id).
type IconKey = (u32, u32);

pub struct Pill {
    pub hwnd: HWND,
    /// Tray icon bitmaps: (app window, icon id), picture revision, bitmap.
    icons: Vec<((u32, u32), u32, ID2D1Bitmap1)>,
    /// Horizontal span of each tray icon (or of the group button, key None), for clicks.
    hits: Vec<(i32, i32, Option<IconKey>)>,
    /// Tray icons grouped behind one button that opens `panel`.
    grouped: bool,
    pub panel: Option<TrayPanel>,
    surface: Option<Surface>,
    scale: f32,
    opacity: f32,
    pub monitor: HMONITOR,
    pub height: i32,
}

fn now_texts() -> (String, String) {
    let t = unsafe { GetLocalTime() };
    let time = format!("{:02}:{:02}", t.wHour, t.wMinute);
    let date = format!(
        "{} {} {}",
        DAYS[(t.wDayOfWeek as usize) % 7],
        t.wDay,
        MONTHS[(t.wMonth as usize).saturating_sub(1) % 12]
    );
    (time, date)
}

/// Milliseconds until the next minute starts (plus a small margin).
pub fn ms_to_next_minute() -> u32 {
    let t = unsafe { GetLocalTime() };
    (60 - t.wSecond as u32) * 1000 - t.wMilliseconds as u32 + 50
}

fn v(x: f32, y: f32) -> Vector2 {
    Vector2 { X: x, Y: y }
}

impl Pill {
    pub fn new(hwnd: HWND, cfg: &crate::config::Config, monitor: HMONITOR) -> Pill {
        let scale = monitor_scale(monitor);
        Pill {
            hwnd,
            icons: Vec::new(),
            hits: Vec::new(),
            grouped: cfg.pliegue.bandeja_agrupada,
            panel: None,
            surface: None,
            scale,
            opacity: cfg.opacity(),
            monitor,
            height: (34.0 * scale).round() as i32,
        }
    }

    fn px(&self, v: f32) -> f32 {
        (v * self.scale).round()
    }

    /// Keeps a bitmap for each tray icon, converting only new or changed pictures.
    fn sync_icons(&mut self, gfx: &Gfx, tray: &[crate::tray::Visible]) {
        let mut next = Vec::with_capacity(tray.len());
        for t in tray {
            let cached = self
                .icons
                .iter()
                .position(|(k, rev, _)| *k == t.key && *rev == t.rev);
            if let Some(i) = cached {
                next.push(self.icons.swap_remove(i));
            } else if let Ok(copy) = unsafe { CopyIcon(t.picture) }
                && let Some(bmp) = gfx.icon_bitmap(copy)
            {
                next.push((t.key, t.rev, bmp));
            }
        }
        self.icons = next;
    }

    /// What is under client x: Some(Some(icon)), Some(None) for the group button.
    pub fn icon_at(&self, x: i32) -> Option<Option<(u32, u32)>> {
        self.hits
            .iter()
            .find(|(a, b, _)| x >= *a && x < *b)
            .map(|h| h.2)
    }

    pub fn panel_open(&self) -> bool {
        self.panel.as_ref().is_some_and(|p| p.is_open())
    }

    /// Opens or closes the panel with the grouped tray icons.
    pub fn toggle_panel(&mut self, gfx: &Gfx, panel_hwnd: impl FnOnce() -> Option<HWND>) {
        if self.panel_open() {
            if let Some(p) = &mut self.panel {
                p.close();
            }
            return;
        }
        if self.panel.is_none() {
            let Some(h) = panel_hwnd() else { return };
            self.panel = Some(TrayPanel::new(h, self.scale));
        }
        let mut wr = RECT::default();
        unsafe {
            let _ = GetWindowRect(self.hwnd, &mut wr);
        }
        let right = wr.right - self.px(16.0) as i32;
        let top = wr.bottom + self.px(6.0) as i32;
        let icons = &self.icons;
        if let Some(p) = &mut self.panel {
            p.open(gfx, icons, right, top);
        }
    }

    /// Redraws the open panel (icons changed or the mouse moved).
    pub fn redraw_panel(&mut self, gfx: &Gfx) {
        let icons = &self.icons;
        if let Some(p) = &mut self.panel
            && p.is_open()
        {
            p.draw(gfx, icons);
        }
    }

    /// Sizes, positions and draws the pill.
    pub fn update(&mut self, gfx: &Gfx, tray: &[crate::tray::Visible]) {
        self.sync_icons(gfx, tray);
        let (Ok(bold), Ok(normal)) = (
            gfx.text_format(self.px(13.0), DWRITE_FONT_WEIGHT_SEMI_BOLD),
            gfx.text_format(self.px(13.0), DWRITE_FONT_WEIGHT_NORMAL),
        ) else {
            return;
        };
        let (time, date) = now_texts();
        let (pad, gap, r) = (self.px(14.0), self.px(8.0), self.px(16.0));
        let tw = gfx.text_width(&time, &bold).ceil();
        let dw = gfx.text_width(&date, &normal).ceil();
        let (isz, igap) = (self.px(16.0), self.px(10.0));
        let n = if self.grouped && !self.icons.is_empty() {
            1.0
        } else {
            self.icons.len() as f32
        };
        let tray_w = if n > 0.0 {
            n * isz + n * igap + self.px(4.0)
        } else {
            0.0
        };
        let body = pad * 2.0 + tray_w + tw + gap + dw;
        let w = (body + r * 2.0) as i32;
        let h = self.height;
        let (mon, _) = monitor_rects(self.monitor);
        let x = mon.right - self.px(28.0) as i32 - w;
        unsafe {
            let _ = SetWindowPos(
                self.hwnd,
                Some(HWND_TOPMOST),
                x,
                mon.top,
                w,
                h,
                SWP_NOACTIVATE,
            );
        }
        match &mut self.surface {
            Some(s) => {
                let _ = s.resize(w as u32, h as u32);
            }
            None => match gfx.surface(self.hwnd, w as u32, h as u32) {
                Ok(s) => self.surface = Some(s),
                Err(e) => {
                    crate::log!("No pude crear la superficie del pliegue: {e}");
                    return;
                }
            },
        }
        unsafe {
            let _ = ShowWindow(self.hwnd, SW_SHOWNOACTIVATE);
        }
        let (wf, hf, op) = (w as f32, h as f32, self.opacity);
        let x_icons = r + pad;
        let grouped = self.grouped && !self.icons.is_empty();
        self.hits = if grouped {
            vec![(
                (x_icons - igap / 2.0) as i32,
                (x_icons + isz + igap / 2.0) as i32,
                None,
            )]
        } else {
            self.icons
                .iter()
                .enumerate()
                .map(|(i, (k, _, _))| {
                    let x = x_icons + i as f32 * (isz + igap);
                    (
                        (x - igap / 2.0) as i32,
                        (x + isz + igap / 2.0) as i32,
                        Some(*k),
                    )
                })
                .collect()
        };
        let icons: &[_] = if grouped { &[] } else { &self.icons };
        let chevron_open = self.panel_open();
        let lw = self.px(1.6).max(1.0);
        let Some(s) = &self.surface else { return };
        let res = gfx.draw(s, |dc| {
            let paint = || -> Result<()> {
                let shape = fold(gfx, wf, hf, r, self.px(14.0))?;
                let strong = gfx.brush(color(0.914, 0.922, 0.945, 1.0))?;
                let soft = gfx.brush(color(0.914, 0.922, 0.945, 0.7))?;
                unsafe {
                    dc.FillGeometry(&shape, &gfx.brush(color(0.071, 0.078, 0.102, op))?, None);
                    let t: Vec<u16> = time.encode_utf16().collect();
                    let d: Vec<u16> = date.encode_utf16().collect();
                    let iy = ((hf - isz) / 2.0).round();
                    for (i, (_, _, bmp)) in icons.iter().enumerate() {
                        let x = x_icons + i as f32 * (isz + igap);
                        dc.DrawBitmap(
                            bmp,
                            Some(&rect(x, iy, x + isz, iy + isz)),
                            1.0,
                            D2D1_INTERPOLATION_MODE_HIGH_QUALITY_CUBIC,
                            None,
                            None,
                        );
                    }
                    if grouped {
                        // "^" (or "v" while the panel is open).
                        let cx = x_icons + isz / 2.0;
                        let cy = hf / 2.0;
                        let (dx, dy) = (isz * 0.28, isz * 0.16);
                        let dir = if chevron_open { -1.0 } else { 1.0 };
                        let a = v(cx - dx, cy + dy * dir);
                        let b = v(cx, cy - dy * dir);
                        let c = v(cx + dx, cy + dy * dir);
                        dc.DrawLine(a, b, &strong, lw, None);
                        dc.DrawLine(b, c, &strong, lw, None);
                    }
                    let x0 = r + pad + tray_w;
                    dc.DrawText(
                        &t,
                        &bold,
                        &rect(x0, 0.0, x0 + tw + 1.0, hf),
                        &strong,
                        D2D1_DRAW_TEXT_OPTIONS_NONE,
                        DWRITE_MEASURING_MODE_NATURAL,
                    );
                    dc.DrawText(
                        &d,
                        &normal,
                        &rect(x0 + tw + gap, 0.0, wf - r, hf),
                        &soft,
                        D2D1_DRAW_TEXT_OPTIONS_NONE,
                        DWRITE_MEASURING_MODE_NATURAL,
                    );
                }
                Ok(())
            };
            if let Err(e) = paint() {
                crate::log!("Error al pintar el pliegue: {e}");
            }
        });
        if let Err(e) = res {
            crate::log!("Error al dibujar el pliegue: {e}");
        }
    }

    pub fn sleep(&mut self) {
        unsafe {
            let _ = ShowWindow(self.hwnd, SW_HIDE);
        }
        self.surface = None;
        self.icons.clear();
        self.hits.clear();
        if let Some(p) = &mut self.panel {
            p.close();
        }
    }

    pub fn is_awake(&self) -> bool {
        self.surface.is_some()
    }
}

/// Body hanging from the top edge with round bottom corners (radius `rb`) and inward
/// curves (radius `r`) where it meets the edge on both sides.
fn fold(gfx: &Gfx, w: f32, h: f32, r: f32, rb: f32) -> Result<ID2D1PathGeometry1> {
    let arc = |to: Vector2, rad: f32, dir| D2D1_ARC_SEGMENT {
        point: to,
        size: D2D_SIZE_F {
            width: rad,
            height: rad,
        },
        rotationAngle: 0.0,
        sweepDirection: dir,
        arcSize: D2D1_ARC_SIZE_SMALL,
    };
    unsafe {
        let geo = gfx.factory.CreatePathGeometry()?;
        let s = geo.Open()?;
        s.BeginFigure(v(0.0, 0.0), D2D1_FIGURE_BEGIN_FILLED);
        s.AddLine(v(w, 0.0));
        s.AddArc(&arc(v(w - r, r), r, D2D1_SWEEP_DIRECTION_COUNTER_CLOCKWISE));
        s.AddLine(v(w - r, h - rb));
        s.AddArc(&arc(v(w - r - rb, h), rb, D2D1_SWEEP_DIRECTION_CLOCKWISE));
        s.AddLine(v(r + rb, h));
        s.AddArc(&arc(v(r, h - rb), rb, D2D1_SWEEP_DIRECTION_CLOCKWISE));
        s.AddLine(v(r, r));
        s.AddArc(&arc(v(0.0, 0.0), r, D2D1_SWEEP_DIRECTION_COUNTER_CLOCKWISE));
        s.EndFigure(D2D1_FIGURE_END_CLOSED);
        s.Close()?;
        Ok(geo)
    }
}

const COLS: usize = 6;

/// The small panel under the pill with the grouped tray icons.
pub struct TrayPanel {
    pub hwnd: HWND,
    surface: Option<Surface>,
    scale: f32,
    /// Cell rectangles (client pixels) and their icon.
    cells: Vec<(D2D_RECT_F, (u32, u32))>,
    hover: Option<usize>,
}

impl TrayPanel {
    fn new(hwnd: HWND, scale: f32) -> TrayPanel {
        TrayPanel {
            hwnd,
            surface: None,
            scale,
            cells: Vec::new(),
            hover: None,
        }
    }

    fn px(&self, v: f32) -> f32 {
        (v * self.scale).round()
    }

    pub fn is_open(&self) -> bool {
        self.surface.is_some()
    }

    fn size(&self, n: usize) -> (i32, i32) {
        let cols = n.clamp(1, COLS);
        let rows = n.div_ceil(COLS).max(1);
        let (pad, cell) = (self.px(8.0), self.px(36.0));
        (
            (pad * 2.0 + cell * cols as f32) as i32,
            (pad * 2.0 + cell * rows as f32) as i32,
        )
    }

    fn open(&mut self, gfx: &Gfx, icons: &[((u32, u32), u32, ID2D1Bitmap1)], right: i32, top: i32) {
        let (w, h) = self.size(icons.len());
        unsafe {
            let _ = SetWindowPos(
                self.hwnd,
                Some(HWND_TOPMOST),
                right - w,
                top,
                w,
                h,
                SWP_NOACTIVATE,
            );
        }
        match gfx.surface(self.hwnd, w as u32, h as u32) {
            Ok(s) => self.surface = Some(s),
            Err(e) => {
                crate::log!("No pude crear el panel de la bandeja: {e}");
                return;
            }
        }
        self.hover = None;
        self.draw(gfx, icons);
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
        self.cells.clear();
        self.hover = None;
    }

    fn draw(&mut self, gfx: &Gfx, icons: &[((u32, u32), u32, ID2D1Bitmap1)]) {
        if icons.is_empty() {
            self.close();
            return;
        }
        let (w, h) = self.size(icons.len());
        let mut wr = RECT::default();
        unsafe {
            let _ = GetWindowRect(self.hwnd, &mut wr);
        }
        if wr.right - wr.left != w || wr.bottom - wr.top != h {
            unsafe {
                let _ = SetWindowPos(
                    self.hwnd,
                    Some(HWND_TOPMOST),
                    wr.right - w,
                    wr.top,
                    w,
                    h,
                    SWP_NOACTIVATE,
                );
            }
            if let Some(s) = &mut self.surface {
                let _ = s.resize(w as u32, h as u32);
            }
        }
        let (pad, cell, isz) = (self.px(8.0), self.px(36.0), self.px(20.0));
        self.cells = icons
            .iter()
            .enumerate()
            .map(|(i, (k, _, _))| {
                let (c, r) = ((i % COLS) as f32, (i / COLS) as f32);
                let x = pad + c * cell;
                let y = pad + r * cell;
                (rect(x, y, x + cell, y + cell), *k)
            })
            .collect();
        let (wf, hf) = (w as f32, h as f32);
        let (cells, hover, radius, cr) = (&self.cells, self.hover, self.px(12.0), self.px(8.0));
        let Some(s) = &self.surface else { return };
        let res = gfx.draw(s, |dc| {
            let paint = || -> Result<()> {
                let panel = rect(0.5, 0.5, wf - 0.5, hf - 0.5);
                unsafe {
                    dc.FillRoundedRectangle(
                        &rrect(panel, radius),
                        &gfx.brush(color(0.071, 0.078, 0.102, 0.98))?,
                    );
                    dc.DrawRoundedRectangle(
                        &rrect(panel, radius),
                        &gfx.brush(color(1.0, 1.0, 1.0, 0.08))?,
                        1.0,
                        None,
                    );
                    if let Some(hv) = hover
                        && let Some((r, _)) = cells.get(hv)
                    {
                        dc.FillRoundedRectangle(
                            &rrect(*r, cr),
                            &gfx.brush(color(1.0, 1.0, 1.0, 0.08))?,
                        );
                    }
                    for ((r, _), (_, _, bmp)) in cells.iter().zip(icons) {
                        let x = ((r.left + r.right - isz) / 2.0).round();
                        let y = ((r.top + r.bottom - isz) / 2.0).round();
                        dc.DrawBitmap(
                            bmp,
                            Some(&rect(x, y, x + isz, y + isz)),
                            1.0,
                            D2D1_INTERPOLATION_MODE_HIGH_QUALITY_CUBIC,
                            None,
                            None,
                        );
                    }
                }
                Ok(())
            };
            if let Err(e) = paint() {
                crate::log!("Error al pintar el panel de la bandeja: {e}");
            }
        });
        if let Err(e) = res {
            crate::log!("Error al dibujar el panel de la bandeja: {e}");
        }
    }

    fn cell_at(&self, x: i32, y: i32) -> Option<usize> {
        let (x, y) = (x as f32, y as f32);
        self.cells
            .iter()
            .position(|(r, _)| x >= r.left && x < r.right && y >= r.top && y < r.bottom)
    }

    pub fn icon_at(&self, x: i32, y: i32) -> Option<(u32, u32)> {
        self.cell_at(x, y).map(|i| self.cells[i].1)
    }

    /// Updates the hover highlight; true if it changed (needs a redraw).
    pub fn hover(&mut self, x: i32, y: i32) -> bool {
        let h = self.cell_at(x, y);
        let changed = h != self.hover;
        self.hover = h;
        changed
    }
}
