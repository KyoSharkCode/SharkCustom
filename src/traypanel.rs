//! The small panel with the grouped tray icons, opened from the bar's "^" button
//! (or from the pill's).

use crate::gfx::*;
use crate::tray::Visible;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::Result;

const COLS: usize = 6;

type IconKey = (u32, u32);

/// Where the panel goes, in screen pixels.
#[derive(Clone, Copy)]
pub enum Anchor {
    /// Under a point, aligned to its right (the pill's button).
    Below { right: i32, top: i32 },
    /// Beside a point, its bottom aligned to it (the bar's button).
    Beside { left: i32, bottom: i32 },
}

pub struct TrayPanel {
    pub hwnd: HWND,
    surface: Option<Surface>,
    scale: f32,
    icons: Vec<(IconKey, u32, ID2D1Bitmap1)>,
    /// Cell rectangles (client pixels) and their icon.
    cells: Vec<(D2D_RECT_F, IconKey)>,
    hover: Option<usize>,
    anchor: Anchor,
}

impl TrayPanel {
    pub fn new(hwnd: HWND) -> TrayPanel {
        TrayPanel {
            hwnd,
            surface: None,
            scale: 1.0,
            icons: Vec::new(),
            cells: Vec::new(),
            hover: None,
            anchor: Anchor::Below { right: 0, top: 0 },
        }
    }

    fn px(&self, v: f32) -> f32 {
        (v * self.scale).round()
    }

    pub fn is_open(&self) -> bool {
        self.surface.is_some()
    }

    /// Keeps a bitmap per icon, converting only new or changed pictures.
    fn sync(&mut self, gfx: &Gfx, tray: &[Visible]) {
        let mut next = Vec::with_capacity(tray.len());
        for t in tray {
            if let Some(i) = self
                .icons
                .iter()
                .position(|(k, rev, _)| *k == t.key && *rev == t.rev)
            {
                next.push(self.icons.swap_remove(i));
            } else if let Ok(copy) = unsafe { CopyIcon(t.picture) }
                && let Some(bmp) = gfx.icon_bitmap(copy)
            {
                next.push((t.key, t.rev, bmp));
            }
        }
        self.icons = next;
    }

    fn size(&self) -> (i32, i32) {
        let n = self.icons.len();
        let cols = n.clamp(1, COLS);
        let rows = n.div_ceil(COLS).max(1);
        let (pad, cell) = (self.px(8.0), self.px(36.0));
        (
            (pad * 2.0 + cell * cols as f32) as i32,
            (pad * 2.0 + cell * rows as f32) as i32,
        )
    }

    fn place(&self) {
        let (w, h) = self.size();
        let (x, y) = match self.anchor {
            Anchor::Below { right, top } => (right - w, top),
            Anchor::Beside { left, bottom } => crate::winutil::beside(left, bottom, w, h),
        };
        unsafe {
            let _ = SetWindowPos(self.hwnd, Some(HWND_TOPMOST), x, y, w, h, SWP_NOACTIVATE);
        }
    }

    /// The button the panel grows out of.
    fn origin(&self) -> (i32, i32) {
        match self.anchor {
            Anchor::Below { right, top } => (right - (14.0 * self.scale).round() as i32, top),
            Anchor::Beside { left, bottom } => {
                crate::winutil::button_point(left, bottom, self.scale)
            }
        }
    }

    pub fn open(&mut self, gfx: &Gfx, tray: &[Visible], anchor: Anchor, scale: f32) {
        self.anchor = anchor;
        self.scale = scale;
        self.sync(gfx, tray);
        if self.icons.is_empty() {
            return;
        }
        self.place();
        let (w, h) = self.size();
        match gfx.surface(self.hwnd, w as u32, h as u32) {
            Ok(s) => {
                gfx.grow_in(&s, self.hwnd, self.origin());
                self.surface = Some(s);
            }
            Err(e) => {
                crate::log!("No pude crear el panel de la bandeja: {e}");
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

    pub fn close(&mut self, gfx: &Gfx) {
        if let Some(s) = self.surface.take() {
            gfx.retire_into(self.hwnd, s, self.origin());
        }
        self.icons.clear();
        self.cells.clear();
        self.hover = None;
    }

    /// The icons changed while the panel is open.
    pub fn refresh(&mut self, gfx: &Gfx, tray: &[Visible]) {
        if !self.is_open() {
            return;
        }
        let before = self.size();
        self.sync(gfx, tray);
        if self.icons.is_empty() {
            self.close(gfx);
            return;
        }
        if self.size() != before {
            self.place();
            let (w, h) = self.size();
            if let Some(s) = &mut self.surface {
                let _ = s.resize(w as u32, h as u32);
            }
        }
        self.draw(gfx);
    }

    fn draw(&mut self, gfx: &Gfx) {
        let (w, h) = self.size();
        // Tray icons are made for 16 px (at 100 %): draw them at that size so they stay
        // sharp instead of being stretched.
        let (pad, cell, isz) = (self.px(8.0), self.px(36.0), self.px(16.0));
        self.cells = self
            .icons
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
        let (cells, icons, hover) = (&self.cells, &self.icons, self.hover);
        let (radius, cr) = (self.px(12.0), self.px(8.0));
        let Some(s) = &self.surface else { return };
        let res = gfx.draw(s, |dc| {
            let paint = || -> Result<()> {
                let panel = rect(0.5, 0.5, wf - 0.5, hf - 0.5);
                unsafe {
                    dc.FillRoundedRectangle(&rrect(panel, radius), &gfx.brush(th::surface(0.98))?);
                    dc.DrawRoundedRectangle(
                        &rrect(panel, radius),
                        &gfx.brush(th::ink(0.08))?,
                        1.0,
                        None,
                    );
                    if let Some(hv) = hover
                        && let Some((r, _)) = cells.get(hv)
                    {
                        dc.FillRoundedRectangle(&rrect(*r, cr), &gfx.brush(th::ink(0.08))?);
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

    pub fn icon_at(&self, x: i32, y: i32) -> Option<IconKey> {
        self.cell_at(x, y).map(|i| self.cells[i].1)
    }

    /// Moves the hover highlight; redraws only if it changed.
    pub fn hover(&mut self, gfx: &Gfx, x: i32, y: i32) {
        let h = self.cell_at(x, y);
        if h != self.hover {
            self.hover = h;
            self.draw(gfx);
        }
    }
}
