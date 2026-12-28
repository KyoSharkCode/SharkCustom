//! Drawing helpers in logical pixels: the device context is scaled once per
//! frame, so nothing else needs to know the monitor's scale. Text formats,
//! icon shapes and the brush are created once and reused.

use crate::gfx::{Gfx, color, rect, rrect};
use crate::icons::{self, Cmd};
use crate::worker::Pixels;
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::core::{Interface, Result};
use windows_numerics::{Matrix3x2, Vector2};

pub type Rect = D2D_RECT_F;
pub type Color = D2D1_COLOR_F;

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub enum Align {
    Left,
    Center,
    Right,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub enum Weight {
    Normal,
    Medium,
    Bold,
}

pub struct Kit {
    pub gfx: Rc<Gfx>,
    pub dc: ID2D1DeviceContext,
    brush: ID2D1SolidColorBrush,
    round: ID2D1StrokeStyle,
    formats: RefCell<HashMap<(u32, Weight, Align), IDWriteTextFormat>>,
    shapes: RefCell<HashMap<&'static str, ID2D1PathGeometry>>,
}

pub fn inside(r: &Rect, x: f32, y: f32) -> bool {
    x >= r.left && x < r.right && y >= r.top && y < r.bottom
}

/// Rectangle from position and size.
pub fn xywh(x: f32, y: f32, w: f32, h: f32) -> Rect {
    rect(x, y, x + w, y + h)
}

pub fn inset(r: Rect, d: f32) -> Rect {
    rect(r.left + d, r.top + d, r.right - d, r.bottom - d)
}

/// `a` with some of `b` (k = 0..1).
pub fn blend(a: Color, b: Color, k: f32) -> Color {
    let m = |x: f32, y: f32| x + (y - x) * k;
    color(m(a.r, b.r), m(a.g, b.g), m(a.b, b.b), a.a)
}

impl Kit {
    pub fn new(gfx: Rc<Gfx>) -> Result<Kit> {
        let dc = gfx.dc.clone();
        let round = unsafe {
            let f: ID2D1Factory = gfx.factory.cast()?;
            f.CreateStrokeStyle(
                &D2D1_STROKE_STYLE_PROPERTIES {
                    startCap: D2D1_CAP_STYLE_ROUND,
                    endCap: D2D1_CAP_STYLE_ROUND,
                    dashCap: D2D1_CAP_STYLE_ROUND,
                    lineJoin: D2D1_LINE_JOIN_ROUND,
                    miterLimit: 10.0,
                    ..Default::default()
                },
                None,
            )?
        };
        Ok(Kit {
            brush: gfx.brush(color(1.0, 1.0, 1.0, 1.0))?,
            dc,
            gfx,
            round,
            formats: Default::default(),
            shapes: Default::default(),
        })
    }

    fn ink(&self, c: Color) -> &ID2D1SolidColorBrush {
        unsafe { self.brush.SetColor(&c) };
        &self.brush
    }

    pub fn fill(&self, r: Rect, radius: f32, c: Color) {
        unsafe {
            if radius > 0.0 {
                self.dc.FillRoundedRectangle(&rrect(r, radius), self.ink(c));
            } else {
                self.dc.FillRectangle(&r, self.ink(c));
            }
        }
    }

    pub fn stroke(&self, r: Rect, radius: f32, width: f32, c: Color) {
        let r = inset(r, width / 2.0);
        unsafe {
            self.dc
                .DrawRoundedRectangle(&rrect(r, radius), self.ink(c), width, None)
        };
    }

    /// Erases what is drawn, down to the layer under the window.
    pub fn hole(&self, r: Rect, radius: f32) {
        unsafe {
            self.dc.SetPrimitiveBlend(D2D1_PRIMITIVE_BLEND_COPY);
            self.fill(r, radius, color(0.0, 0.0, 0.0, 0.0));
            self.dc.SetPrimitiveBlend(D2D1_PRIMITIVE_BLEND_SOURCE_OVER);
        }
    }

    pub fn circle(&self, x: f32, y: f32, radius: f32, c: Color) {
        unsafe {
            self.dc.FillEllipse(
                &D2D1_ELLIPSE {
                    point: Vector2 { X: x, Y: y },
                    radiusX: radius,
                    radiusY: radius,
                },
                self.ink(c),
            )
        };
    }

    pub fn line(&self, a: (f32, f32), b: (f32, f32), width: f32, c: Color) {
        unsafe {
            self.dc.DrawLine(
                Vector2 { X: a.0, Y: a.1 },
                Vector2 { X: b.0, Y: b.1 },
                self.ink(c),
                width,
                &self.round,
            )
        };
    }

    /// A soft shadow under a floating panel, as a few translucent layers.
    pub fn shadow(&self, r: Rect, radius: f32) {
        for i in (1..=8).rev() {
            let d = i as f32 * 2.5;
            self.fill(
                rect(r.left - d, r.top - d + 6.0, r.right + d, r.bottom + d + 6.0),
                radius + d,
                color(0.0, 0.0, 0.0, 0.035),
            );
        }
    }

    pub fn format(&self, size: f32, weight: Weight, align: Align) -> IDWriteTextFormat {
        let key = ((size * 10.0) as u32, weight, align);
        if let Some(f) = self.formats.borrow().get(&key) {
            return f.clone();
        }
        let w = match weight {
            Weight::Normal => DWRITE_FONT_WEIGHT_NORMAL,
            Weight::Medium => DWRITE_FONT_WEIGHT_MEDIUM,
            Weight::Bold => DWRITE_FONT_WEIGHT_SEMI_BOLD,
        };
        // Without a text format there is no app: this only fails with no fonts at all.
        let f = self
            .gfx
            .text_format(size, w)
            .expect("no hay fuentes instaladas");
        unsafe {
            let _ = f.SetTextAlignment(match align {
                Align::Left => DWRITE_TEXT_ALIGNMENT_LEADING,
                Align::Center => DWRITE_TEXT_ALIGNMENT_CENTER,
                Align::Right => DWRITE_TEXT_ALIGNMENT_TRAILING,
            });
            if let Ok(sign) = self.gfx.dwrite.CreateEllipsisTrimmingSign(&f) {
                let _ = f.SetTrimming(
                    &DWRITE_TRIMMING {
                        granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
                        ..Default::default()
                    },
                    &sign,
                );
            }
        }
        self.formats.borrow_mut().insert(key, f.clone());
        f
    }

    /// One line of text, centred vertically in `r` and cut with "…".
    pub fn text(&self, s: &str, size: f32, weight: Weight, align: Align, r: Rect, c: Color) {
        let t: Vec<u16> = s.encode_utf16().collect();
        unsafe {
            self.dc.DrawText(
                &t,
                &self.format(size, weight, align),
                &r,
                self.ink(c),
                D2D1_DRAW_TEXT_OPTIONS_CLIP | D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT,
                DWRITE_MEASURING_MODE_NATURAL,
            )
        };
    }

    /// A centred name in up to two lines, cut with "…" if it needs more.
    pub fn two_lines(&self, s: &str, size: f32, weight: Weight, r: Rect, c: Color) {
        let t: Vec<u16> = s.encode_utf16().collect();
        let f = self.format(size, weight, Align::Center);
        unsafe {
            let (w, h) = (r.right - r.left, r.bottom - r.top);
            let Ok(l) = self.gfx.dwrite.CreateTextLayout(&t, &f, w, h) else {
                return;
            };
            let _ = l.SetWordWrapping(DWRITE_WORD_WRAPPING_WRAP);
            let _ = l.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_NEAR);
            self.draw_layout(&l, r.left, r.top, c);
        }
    }

    pub fn width(&self, s: &str, size: f32, weight: Weight) -> f32 {
        self.gfx
            .text_width(s, &self.format(size, weight, Align::Left))
            .ceil()
    }

    /// Text that wraps, for measuring, hit-testing and drawing long texts.
    pub fn layout(
        &self,
        s: &[u16],
        font: windows::core::PCWSTR,
        size: f32,
        w: f32,
    ) -> Result<IDWriteTextLayout> {
        unsafe {
            let f = self.gfx.dwrite.CreateTextFormat(
                font,
                None,
                DWRITE_FONT_WEIGHT_NORMAL,
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                size,
                windows::core::w!("es-es"),
            )?;
            f.SetWordWrapping(DWRITE_WORD_WRAPPING_WRAP)?;
            self.gfx.dwrite.CreateTextLayout(s, &f, w, 1.0e7)
        }
    }

    pub fn draw_layout(&self, l: &IDWriteTextLayout, x: f32, y: f32, c: Color) {
        unsafe {
            self.dc.DrawTextLayout(
                Vector2 { X: x, Y: y },
                l,
                self.ink(c),
                D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT,
            )
        };
    }

    fn shape(&self, d: &'static str) -> Option<ID2D1PathGeometry> {
        if let Some(g) = self.shapes.borrow().get(d) {
            return Some(g.clone());
        }
        let g = self.geometry(d).ok()?;
        self.shapes.borrow_mut().insert(d, g.clone());
        Some(g)
    }

    fn geometry(&self, d: &str) -> Result<ID2D1PathGeometry> {
        let v = |x: f32, y: f32| Vector2 { X: x, Y: y };
        unsafe {
            let f: ID2D1Factory = self.gfx.factory.cast()?;
            let g = f.CreatePathGeometry()?;
            let sink = g.Open()?;
            let mut open = false;
            for c in icons::parse(d) {
                match c {
                    Cmd::Move(x, y) => {
                        if open {
                            sink.EndFigure(D2D1_FIGURE_END_OPEN);
                        }
                        sink.BeginFigure(v(x, y), D2D1_FIGURE_BEGIN_FILLED);
                        open = true;
                    }
                    Cmd::Close => {
                        if open {
                            sink.EndFigure(D2D1_FIGURE_END_CLOSED);
                        }
                        open = false;
                    }
                    _ if !open => {}
                    Cmd::Line(x, y) => sink.AddLine(v(x, y)),
                    Cmd::Cubic(p) => sink.AddBezier(&D2D1_BEZIER_SEGMENT {
                        point1: v(p[0], p[1]),
                        point2: v(p[2], p[3]),
                        point3: v(p[4], p[5]),
                    }),
                    Cmd::Arc(rx, ry, rot, large, sweep, x, y) => sink.AddArc(&D2D1_ARC_SEGMENT {
                        point: v(x, y),
                        size: D2D_SIZE_F {
                            width: rx,
                            height: ry,
                        },
                        rotationAngle: rot,
                        sweepDirection: if sweep {
                            D2D1_SWEEP_DIRECTION_CLOCKWISE
                        } else {
                            D2D1_SWEEP_DIRECTION_COUNTER_CLOCKWISE
                        },
                        arcSize: if large {
                            D2D1_ARC_SIZE_LARGE
                        } else {
                            D2D1_ARC_SIZE_SMALL
                        },
                    }),
                }
            }
            if open {
                sink.EndFigure(D2D1_FIGURE_END_OPEN);
            }
            sink.Close()?;
            Ok(g)
        }
    }

    /// Runs `f` with an extra transform on top of the current one.
    pub fn with(&self, m: Matrix3x2, f: impl FnOnce()) {
        unsafe {
            let mut old = Matrix3x2::identity();
            self.dc.GetTransform(&mut old);
            self.dc.SetTransform(&(m * old));
            f();
            self.dc.SetTransform(&old);
        }
    }

    pub fn clip(&self, r: Rect, f: impl FnOnce()) {
        unsafe {
            self.dc
                .PushAxisAlignedClip(&r, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
            f();
            self.dc.PopAxisAlignedClip();
        }
    }

    /// Fades everything `f` draws.
    pub fn fade(&self, alpha: f32, f: impl FnOnce()) {
        if alpha >= 0.999 {
            return f();
        }
        unsafe {
            let inf = 1.0e6;
            self.dc.PushLayer(
                &D2D1_LAYER_PARAMETERS1 {
                    contentBounds: rect(-inf, -inf, inf, inf),
                    maskAntialiasMode: D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
                    maskTransform: Matrix3x2::identity(),
                    opacity: alpha,
                    ..Default::default()
                },
                None,
            );
            f();
            self.dc.PopLayer();
        }
    }

    pub fn fill_shape(&self, d: &'static str, c: Color) {
        if let Some(g) = self.shape(d) {
            unsafe { self.dc.FillGeometry(&g, self.ink(c), None) };
        }
    }

    pub fn stroke_shape(&self, d: &'static str, width: f32, c: Color) {
        if let Some(g) = self.shape(d) {
            unsafe { self.dc.DrawGeometry(&g, self.ink(c), width, &self.round) };
        }
    }

    /// A 24×24 line icon drawn `size` px big, centred in `r`.
    pub fn icon(&self, d: &'static str, r: Rect, size: f32, c: Color) {
        if d.is_empty() {
            return;
        }
        let k = size / 24.0;
        let x = (r.left + r.right - size) / 2.0;
        let y = (r.top + r.bottom - size) / 2.0;
        self.with(
            Matrix3x2 {
                M11: k,
                M12: 0.0,
                M21: 0.0,
                M22: k,
                M31: x,
                M32: y,
            },
            || self.stroke_shape(d, 1.8, c),
        );
    }

    pub fn bitmap(&self, p: &Pixels) -> Option<ID2D1Bitmap1> {
        if p.w == 0 || p.h == 0 || p.data.len() < (p.w * p.h * 4) as usize {
            return None;
        }
        unsafe {
            self.dc
                .CreateBitmap(
                    D2D_SIZE_U {
                        width: p.w,
                        height: p.h,
                    },
                    Some(p.data.as_ptr() as *const _),
                    p.w * 4,
                    &D2D1_BITMAP_PROPERTIES1 {
                        pixelFormat: D2D1_PIXEL_FORMAT {
                            format: DXGI_FORMAT_B8G8R8A8_UNORM,
                            alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                        },
                        dpiX: 96.0,
                        dpiY: 96.0,
                        ..Default::default()
                    },
                )
                .ok()
        }
    }

    /// The picture filling `r` with round corners: `cover` crops it to fill,
    /// otherwise it fits inside, centred.
    pub fn image(&self, b: &ID2D1Bitmap1, r: Rect, radius: f32, cover: bool) {
        unsafe {
            let s = b.GetSize();
            if s.width <= 0.0 || s.height <= 0.0 {
                return;
            }
            let (w, h) = (r.right - r.left, r.bottom - r.top);
            let (kx, ky) = (w / s.width, h / s.height);
            let k = if cover { kx.max(ky) } else { kx.min(ky) };
            let (dw, dh) = (s.width * k, s.height * k);
            // Cropped portraits keep their upper part, where faces are.
            let up = if cover { 0.2 } else { 0.5 };
            let (x, y) = (r.left + (w - dw) / 2.0, r.top + (h - dh) * up);
            let props = D2D1_BITMAP_BRUSH_PROPERTIES1 {
                extendModeX: D2D1_EXTEND_MODE_CLAMP,
                extendModeY: D2D1_EXTEND_MODE_CLAMP,
                interpolationMode: D2D1_INTERPOLATION_MODE_HIGH_QUALITY_CUBIC,
            };
            let m = Matrix3x2 {
                M11: k,
                M12: 0.0,
                M21: 0.0,
                M22: k,
                M31: x,
                M32: y,
            };
            let brush = self.dc.CreateBitmapBrush(
                b,
                Some(&props),
                Some(&D2D1_BRUSH_PROPERTIES {
                    opacity: 1.0,
                    transform: m,
                }),
            );
            if let Ok(brush) = brush {
                let area = if cover { r } else { xywh(x, y, dw, dh) };
                self.dc
                    .FillRoundedRectangle(&rrect(area, radius.min(dw / 2.0)), &brush);
            }
        }
    }
}
