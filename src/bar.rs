//! The floating bar: SharkCustom button, pinned/running apps and the status dot.

use crate::apps::{self, PinnedApp, Running};
use crate::gamemode::Level;
use crate::gfx::*;
use crate::winutil::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::Graphics::Gdi::HMONITOR;
use windows::Win32::UI::Input::KeyboardAndMouse::{TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::Result;
use windows_numerics::Vector2;

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Logo,
    Sep,
    App(usize),
    Status,
}

struct Elem {
    kind: Kind,
    r: D2D_RECT_F,
}

pub enum Click {
    None,
    Menu(i32, i32),
}

pub struct Bar {
    pub hwnd: HWND,
    surface: Option<Surface>,
    pub apps: Vec<PinnedApp>,
    pub running: Running,
    hover: Option<usize>,
    tracking: bool,
    elems: Vec<Elem>,
    scale: f32,
    vertical: bool,
    size: (i32, i32),
    accent: (f32, f32, f32),
    opacity: f32,
    show_status: bool,
    pub level: Level,
    pub monitor: HMONITOR,
    /// Thickness of the strip this bar needs, for space reservation (pixels).
    pub strip: i32,
}

impl Bar {
    pub fn new(hwnd: HWND, cfg: &crate::config::Config, gfx: &Gfx, monitor: HMONITOR) -> Bar {
        let apps = apps::load_pinned(&cfg.barra.apps, gfx);
        crate::log!("Barra: {} apps fijadas", apps.len());
        let mut bar = Bar {
            hwnd,
            surface: None,
            apps,
            running: apps::running_windows(),
            hover: None,
            tracking: false,
            elems: Vec::new(),
            scale: monitor_scale(monitor),
            vertical: cfg.bar_is_vertical(),
            size: (0, 0),
            accent: cfg.accent_rgb(),
            opacity: cfg.opacity(),
            show_status: cfg.apariencia.mostrar_estado,
            level: Level::Normal,
            monitor,
            strip: 0,
        };
        bar.layout();
        bar
    }

    fn px(&self, v: f32) -> f32 {
        (v * self.scale).round()
    }

    fn layout(&mut self) {
        let (pad, item, gap, sep, dot) = (
            self.px(8.0),
            self.px(44.0),
            self.px(6.0),
            self.px(13.0),
            self.px(16.0),
        );
        let mut kinds = vec![Kind::Logo, Kind::Sep];
        kinds.extend((0..self.apps.len()).map(Kind::App));
        if self.show_status {
            kinds.push(Kind::Status);
        }
        let mut pos = pad;
        self.elems.clear();
        for (i, k) in kinds.iter().enumerate() {
            if i > 0 && !matches!(k, Kind::Sep) && !matches!(kinds[i - 1], Kind::Sep) {
                pos += gap;
            }
            let len = match k {
                Kind::Sep => sep,
                Kind::Status => dot,
                _ => item,
            };
            let r = if self.vertical {
                rect(pad, pos, pad + item, pos + len)
            } else {
                rect(pos, pad, pos + len, pad + item)
            };
            self.elems.push(Elem { kind: *k, r });
            pos += len;
        }
        let along = (pos + pad) as i32;
        let across = (item + pad * 2.0) as i32;
        self.size = if self.vertical {
            (across, along)
        } else {
            (along, across)
        };
        let margin = self.px(10.0) as i32;
        self.strip = across + margin * 2;
    }

    /// Moves the window to its place on the monitor and makes sure it is visible.
    pub fn place(&mut self, gfx: &Gfx) {
        let (mon, work) = monitor_rects(self.monitor);
        let margin = self.px(10.0) as i32;
        let (w, h) = self.size;
        let (x, y) = if self.vertical {
            (
                mon.left + margin,
                work.top + ((work.bottom - work.top) - h) / 2,
            )
        } else {
            (
                mon.left + margin,
                work.bottom.max(mon.bottom - self.strip) - margin - h,
            )
        };
        unsafe {
            let _ = SetWindowPos(self.hwnd, Some(HWND_TOPMOST), x, y, w, h, SWP_NOACTIVATE);
        }
        self.wake(gfx);
    }

    pub fn wake(&mut self, gfx: &Gfx) {
        let (w, h) = (self.size.0 as u32, self.size.1 as u32);
        match &mut self.surface {
            Some(s) => {
                let _ = s.resize(w, h);
            }
            None => match gfx.surface(self.hwnd, w, h) {
                Ok(s) => self.surface = Some(s),
                Err(e) => crate::log!("No pude crear la superficie de la barra: {e}"),
            },
        }
        unsafe {
            let _ = ShowWindow(self.hwnd, SW_SHOWNOACTIVATE);
        }
        self.draw(gfx);
    }

    /// Hides the bar and frees its GPU buffers.
    pub fn sleep(&mut self) {
        unsafe {
            let _ = ShowWindow(self.hwnd, SW_HIDE);
        }
        self.surface = None;
        self.hover = None;
    }

    pub fn is_awake(&self) -> bool {
        self.surface.is_some()
    }

    pub fn refresh_running(&mut self, gfx: &Gfx) {
        let new = apps::running_windows();
        let changed = self
            .apps
            .iter()
            .any(|a| self.running.contains_key(&a.target) != new.contains_key(&a.target));
        self.running = new;
        if changed {
            self.draw(gfx);
        }
    }

    pub fn set_level(&mut self, level: Level, gfx: &Gfx) {
        if self.level != level {
            self.level = level;
            self.draw(gfx);
        }
    }

    pub fn draw(&self, gfx: &Gfx) {
        let Some(s) = &self.surface else { return };
        if let Err(e) = gfx.draw(s, |dc| {
            let _ = self.paint(gfx, dc);
        }) {
            crate::log!("Error al dibujar la barra: {e}");
        }
    }

    fn paint(&self, gfx: &Gfx, dc: &ID2D1DeviceContext) -> Result<()> {
        let (w, h) = (self.size.0 as f32, self.size.1 as f32);
        let (ar, ag, ab) = self.accent;
        let bg = gfx.brush(color(0.071, 0.078, 0.102, self.opacity))?;
        let border = gfx.brush(color(1.0, 1.0, 1.0, 0.07))?;
        let hover = gfx.brush(color(1.0, 1.0, 1.0, 0.08))?;
        let accent = gfx.brush(color(ar, ag, ab, 1.0))?;
        let accent_soft = gfx.brush(color(ar, ag, ab, 0.2))?;
        let line = gfx.brush(color(1.0, 1.0, 1.0, 0.14))?;
        let text = gfx.brush(color(0.914, 0.922, 0.945, 1.0))?;
        let radius = self.px(18.0);
        unsafe {
            let half = 0.5;
            let outer = rect(half, half, w - half, h - half);
            dc.FillRoundedRectangle(&rrect(outer, radius), &bg);
            dc.DrawRoundedRectangle(&rrect(outer, radius), &border, 1.0, None);
        }
        let item_r = self.px(12.0);
        for (i, e) in self.elems.iter().enumerate() {
            let r = e.r;
            match e.kind {
                Kind::Sep => unsafe {
                    let (cx, cy) = ((r.left + r.right) / 2.0, (r.top + r.bottom) / 2.0);
                    let len = self.px(12.0);
                    let (a, b) = if self.vertical {
                        (
                            Vector2 { X: cx - len, Y: cy },
                            Vector2 { X: cx + len, Y: cy },
                        )
                    } else {
                        (
                            Vector2 { X: cx, Y: cy - len },
                            Vector2 { X: cx, Y: cy + len },
                        )
                    };
                    dc.DrawLine(a, b, &line, 1.0, None);
                },
                Kind::Logo => unsafe {
                    dc.FillRoundedRectangle(&rrect(r, item_r), &accent_soft);
                    if self.hover == Some(i) {
                        dc.FillRoundedRectangle(&rrect(r, item_r), &hover);
                    }
                    if let Ok(fin) = self.fin(gfx, r) {
                        dc.FillGeometry(&fin, &accent, None);
                    }
                },
                Kind::App(idx) => unsafe {
                    if self.hover == Some(i) {
                        dc.FillRoundedRectangle(&rrect(r, item_r), &hover);
                    }
                    let app = &self.apps[idx];
                    let icon = self.px(28.0);
                    let (cx, cy) = ((r.left + r.right) / 2.0, (r.top + r.bottom) / 2.0);
                    let ir = rect(
                        cx - icon / 2.0,
                        cy - icon / 2.0,
                        cx + icon / 2.0,
                        cy + icon / 2.0,
                    );
                    match &app.icon {
                        Some(bmp) => dc.DrawBitmap(
                            bmp,
                            Some(&ir),
                            1.0,
                            D2D1_INTERPOLATION_MODE_HIGH_QUALITY_CUBIC,
                            None,
                            None,
                        ),
                        None => {
                            dc.FillRoundedRectangle(&rrect(ir, self.px(8.0)), &hover);
                            if let Ok(fmt) =
                                gfx.text_format(self.px(14.0), DWRITE_FONT_WEIGHT_SEMI_BOLD)
                            {
                                let _ = fmt.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER);
                                let letter: Vec<u16> = app
                                    .name
                                    .chars()
                                    .take(1)
                                    .collect::<String>()
                                    .to_uppercase()
                                    .encode_utf16()
                                    .collect();
                                dc.DrawText(
                                    &letter,
                                    &fmt,
                                    &ir,
                                    &text,
                                    D2D1_DRAW_TEXT_OPTIONS_NONE,
                                    DWRITE_MEASURING_MODE_NATURAL,
                                );
                            }
                        }
                    }
                    if !app.target.is_empty() && self.running.contains_key(&app.target) {
                        let (t, l) = (self.px(3.0), self.px(10.0));
                        let ind = if self.vertical {
                            rect(
                                r.left - self.px(6.0),
                                cy - l / 2.0,
                                r.left - self.px(6.0) + t,
                                cy + l / 2.0,
                            )
                        } else {
                            rect(
                                cx - l / 2.0,
                                r.bottom + self.px(3.0),
                                cx + l / 2.0,
                                r.bottom + self.px(3.0) + t,
                            )
                        };
                        dc.FillRoundedRectangle(&rrect(ind, t / 2.0), &accent);
                    }
                },
                Kind::Status => unsafe {
                    let c = match self.level {
                        Level::Normal => color(ar, ag, ab, 0.9),
                        Level::Light => color(0.949, 0.769, 0.427, 0.9),
                    };
                    let b = gfx.brush(c)?;
                    let (cx, cy) = ((r.left + r.right) / 2.0, (r.top + r.bottom) / 2.0);
                    let d = self.px(3.0);
                    dc.FillEllipse(
                        &D2D1_ELLIPSE {
                            point: Vector2 { X: cx, Y: cy },
                            radiusX: d,
                            radiusY: d,
                        },
                        &b,
                    );
                },
            }
        }
        Ok(())
    }

    /// The SharkCustom mark: a shark fin over a waterline.
    fn fin(&self, gfx: &Gfx, r: D2D_RECT_F) -> Result<ID2D1PathGeometry1> {
        let s = (r.right - r.left) / 44.0;
        let (ox, oy) = (r.left, r.top);
        let p = |x: f32, y: f32| Vector2 {
            X: ox + x * s,
            Y: oy + y * s,
        };
        unsafe {
            let geo = gfx.factory.CreatePathGeometry()?;
            let sink = geo.Open()?;
            sink.BeginFigure(p(12.0, 30.0), D2D1_FIGURE_BEGIN_FILLED);
            sink.AddBezier(&D2D1_BEZIER_SEGMENT {
                point1: p(17.0, 26.0),
                point2: p(21.0, 18.0),
                point3: p(24.0, 11.0),
            });
            sink.AddBezier(&D2D1_BEZIER_SEGMENT {
                point1: p(27.0, 19.0),
                point2: p(29.0, 25.0),
                point3: p(33.0, 30.0),
            });
            sink.EndFigure(D2D1_FIGURE_END_CLOSED);
            sink.BeginFigure(p(9.0, 31.5), D2D1_FIGURE_BEGIN_FILLED);
            sink.AddLine(p(35.0, 31.5));
            sink.AddLine(p(35.0, 33.5));
            sink.AddLine(p(9.0, 33.5));
            sink.EndFigure(D2D1_FIGURE_END_CLOSED);
            sink.Close()?;
            Ok(geo)
        }
    }

    fn hit(&self, x: i32, y: i32) -> Option<usize> {
        let (x, y) = (x as f32, y as f32);
        self.elems.iter().position(|e| {
            matches!(e.kind, Kind::Logo | Kind::App(_))
                && x >= e.r.left
                && x < e.r.right
                && y >= e.r.top
                && y < e.r.bottom
        })
    }

    pub fn mouse_move(&mut self, x: i32, y: i32, gfx: &Gfx) {
        if !self.tracking {
            let mut tme = TRACKMOUSEEVENT {
                cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                dwFlags: TME_LEAVE,
                hwndTrack: self.hwnd,
                dwHoverTime: 0,
            };
            unsafe {
                let _ = TrackMouseEvent(&mut tme);
            }
            self.tracking = true;
        }
        let h = self.hit(x, y);
        if h != self.hover {
            self.hover = h;
            self.draw(gfx);
        }
    }

    pub fn mouse_leave(&mut self, gfx: &Gfx) {
        self.tracking = false;
        if self.hover.take().is_some() {
            self.draw(gfx);
        }
    }

    pub fn click(&mut self, x: i32, y: i32) -> Click {
        match self.hit(x, y).map(|i| self.elems[i].kind) {
            Some(Kind::Logo) => {
                let mut pt = POINT { x, y };
                unsafe {
                    let _ = windows::Win32::Graphics::Gdi::ClientToScreen(self.hwnd, &mut pt);
                }
                Click::Menu(pt.x, pt.y)
            }
            Some(Kind::App(i)) => {
                apps::activate_or_launch(&self.apps[i], &self.running);
                Click::None
            }
            _ => Click::None,
        }
    }
}
