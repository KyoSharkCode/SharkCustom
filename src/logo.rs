//! The launcher button's icon (top of the bar): a few drawn designs that take the
//! accent colour, or an image chosen by the user. Drawn in a 32×32 design box
//! scaled into the button's rectangle, so it stays sharp at any scale.

use crate::gfx::*;
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::core::Result;
use windows_numerics::Vector2;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Style {
    Grid,
    Relief,
    Glass,
    Water,
    Image,
}

/// Value in config.toml, label in the settings app, style.
pub const STYLES: [(&str, &str, Style); 5] = [
    ("cuadricula", "Cuadrícula", Style::Grid),
    ("relieve", "Aleta con relieve", Style::Relief),
    ("cristal", "Cristal", Style::Glass),
    ("agua", "Aleta en el agua", Style::Water),
    ("imagen", "Imagen propia", Style::Image),
];

pub fn parse(s: &str) -> Style {
    let s = s.trim().to_lowercase();
    STYLES
        .iter()
        .find(|(v, ..)| *v == s)
        .map(|t| t.2)
        .unwrap_or(Style::Grid)
}

/// The style in use and, for `Style::Image`, the loaded picture.
pub struct Logo {
    pub style: Style,
    pub image: Option<ID2D1Bitmap1>,
}

impl Logo {
    pub fn load(gfx: &Gfx, cfg: &crate::config::Config) -> Logo {
        let style = parse(&cfg.apariencia.icono_lanzador);
        let image = load_image(gfx, &cfg.apariencia.icono_imagen);
        if style == Style::Image && image.is_none() {
            crate::log!(
                "No pude cargar la imagen del icono del lanzador: {}",
                cfg.apariencia.icono_imagen
            );
        }
        Logo { style, image }
    }
}

pub fn load_image(gfx: &Gfx, path: &str) -> Option<ID2D1Bitmap1> {
    if path.trim().is_empty() {
        return None;
    }
    let bytes = std::fs::read(path.trim()).ok()?;
    gfx.image_bitmap(&bytes, 256)
}

/// Accent mixed towards white (`to_white`) or black by `t`.
fn mix((r, g, b): (f32, f32, f32), t: f32, to_white: bool) -> (f32, f32, f32) {
    let d = if to_white { 1.0 } else { 0.0 };
    (r + (d - r) * t, g + (d - g) * t, b + (d - b) * t)
}

/// Draws the icon filling the square `r`.
pub fn draw(
    dc: &ID2D1DeviceContext,
    gfx: &Gfx,
    r: D2D_RECT_F,
    style: Style,
    image: Option<&ID2D1Bitmap1>,
    accent: (f32, f32, f32),
    alpha: f32,
) -> Result<()> {
    let size = (r.right - r.left).min(r.bottom - r.top);
    let u = size / 32.0;
    let (ox, oy) = (
        r.left + (r.right - r.left - size) / 2.0,
        r.top + (r.bottom - r.top - size) / 2.0,
    );
    let pt = |x: f32, y: f32| Vector2 {
        X: ox + x * u,
        Y: oy + y * u,
    };
    let box_r =
        |l: f32, t: f32, rr: f32, b: f32| rect(ox + l * u, oy + t * u, ox + rr * u, oy + b * u);
    let c = |(r, g, b): (f32, f32, f32), a: f32| color(r, g, b, a * alpha);
    let light = mix(accent, 0.35, true);
    let dark = mix(accent, 0.45, false);
    let deep = mix(accent, 0.7, false);
    let white = (1.0, 1.0, 1.0);
    let gradient = |from: Vector2,
                    to: Vector2,
                    a: D2D1_COLOR_F,
                    b: D2D1_COLOR_F|
     -> Result<ID2D1LinearGradientBrush> {
        unsafe {
            let rt: &ID2D1RenderTarget = dc;
            let stops = rt.CreateGradientStopCollection(
                &[
                    D2D1_GRADIENT_STOP {
                        position: 0.0,
                        color: a,
                    },
                    D2D1_GRADIENT_STOP {
                        position: 1.0,
                        color: b,
                    },
                ],
                D2D1_GAMMA_2_2,
                D2D1_EXTEND_MODE_CLAMP,
            )?;
            dc.CreateLinearGradientBrush(
                &D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                    startPoint: from,
                    endPoint: to,
                },
                None,
                &stops,
            )
        }
    };
    // Shark fin of the designs, moved by (dx, dy) design units.
    let fin = |dx: f32, dy: f32| -> Result<ID2D1PathGeometry1> {
        let q = |x: f32, y: f32| pt(x + dx, y + dy);
        unsafe {
            let geo = gfx.factory.CreatePathGeometry()?;
            let sink = geo.Open()?;
            sink.BeginFigure(q(9.0, 24.5), D2D1_FIGURE_BEGIN_FILLED);
            sink.AddBezier(&D2D1_BEZIER_SEGMENT {
                point1: q(11.5, 15.5),
                point2: q(16.5, 9.0),
                point3: q(24.5, 7.5),
            });
            sink.AddBezier(&D2D1_BEZIER_SEGMENT {
                point1: q(21.6, 12.5),
                point2: q(21.2, 18.6),
                point3: q(23.8, 24.5),
            });
            sink.EndFigure(D2D1_FIGURE_END_CLOSED);
            sink.Close()?;
            Ok(geo)
        }
    };
    let tile = rrect(box_r(1.0, 1.0, 31.0, 31.0), 9.0 * u);
    let diagonal = |a: (f32, f32, f32), b: (f32, f32, f32)| {
        gradient(pt(1.0, 1.0), pt(31.0, 31.0), c(a, 1.0), c(b, 1.0))
    };
    unsafe {
        match style {
            Style::Grid => {
                let g = diagonal(light, dark)?;
                let w = gfx.brush(c(white, 0.9))?;
                dc.FillRoundedRectangle(&rrect(box_r(4.0, 4.0, 15.0, 15.0), 3.6 * u), &g);
                dc.FillRoundedRectangle(&rrect(box_r(17.0, 4.0, 28.0, 15.0), 3.6 * u), &w);
                dc.FillRoundedRectangle(&rrect(box_r(4.0, 17.0, 15.0, 28.0), 3.6 * u), &w);
                let geo = gfx.factory.CreatePathGeometry()?;
                let sink = geo.Open()?;
                sink.BeginFigure(pt(17.5, 27.0), D2D1_FIGURE_BEGIN_FILLED);
                sink.AddBezier(&D2D1_BEZIER_SEGMENT {
                    point1: pt(18.5, 22.0),
                    point2: pt(21.0, 18.6),
                    point3: pt(27.5, 17.5),
                });
                sink.AddBezier(&D2D1_BEZIER_SEGMENT {
                    point1: pt(26.0, 20.3),
                    point2: pt(25.8, 23.6),
                    point3: pt(27.0, 27.0),
                });
                sink.EndFigure(D2D1_FIGURE_END_CLOSED);
                sink.Close()?;
                dc.FillGeometry(&geo, &g, None);
            }
            Style::Relief => {
                dc.FillRoundedRectangle(&tile, &diagonal(light, dark)?);
                let shine = gradient(pt(0.0, 1.5), pt(0.0, 15.5), c(white, 0.35), c(white, 0.0))?;
                dc.FillRoundedRectangle(&rrect(box_r(1.5, 1.5, 30.5, 15.5), 8.5 * u), &shine);
                dc.FillGeometry(
                    &fin(-0.6, 0.4)?,
                    &gfx.brush(color(0.0, 0.0, 0.0, 0.25 * alpha))?,
                    None,
                );
                dc.FillGeometry(&fin(-1.2, -0.8)?, &gfx.brush(c(white, 1.0))?, None);
                dc.DrawRoundedRectangle(&tile, &gfx.brush(c(white, 0.25))?, u.max(1.0), None);
            }
            Style::Glass => {
                let glass = gradient(pt(0.0, 1.0), pt(0.0, 31.0), c(white, 0.16), c(white, 0.04))?;
                dc.FillRoundedRectangle(&tile, &glass);
                dc.DrawRoundedRectangle(&tile, &gfx.brush(c(accent, 0.55))?, u.max(1.0), None);
                let f = fin(-1.2, -0.8)?;
                // Soft glow: the fin's own outline, wide and faint, under it.
                dc.DrawGeometry(&f, &gfx.brush(c(accent, 0.25))?, 3.0 * u, None);
                dc.FillGeometry(&f, &gfx.brush(c(accent, 1.0))?, None);
                let edge = gfx.factory.CreatePathGeometry()?;
                let sink = edge.Open()?;
                sink.BeginFigure(pt(7.8, 23.7), D2D1_FIGURE_BEGIN_HOLLOW);
                sink.AddBezier(&D2D1_BEZIER_SEGMENT {
                    point1: pt(10.3, 14.7),
                    point2: pt(15.3, 8.2),
                    point3: pt(23.3, 6.7),
                });
                sink.EndFigure(D2D1_FIGURE_END_OPEN);
                sink.Close()?;
                dc.DrawGeometry(&edge, &gfx.brush(c(white, 0.7))?, 0.8 * u, None);
            }
            Style::Water => {
                dc.FillRoundedRectangle(&tile, &diagonal(light, dark)?);
                // The fin goes down into the water: its base is hidden by the waves.
                let f = gfx.factory.CreatePathGeometry()?;
                let sink = f.Open()?;
                sink.BeginFigure(pt(10.0, 24.0), D2D1_FIGURE_BEGIN_FILLED);
                sink.AddBezier(&D2D1_BEZIER_SEGMENT {
                    point1: pt(12.0, 15.5),
                    point2: pt(16.3, 10.0),
                    point3: pt(22.5, 8.5),
                });
                sink.AddBezier(&D2D1_BEZIER_SEGMENT {
                    point1: pt(20.3, 12.6),
                    point2: pt(20.0, 17.8),
                    point3: pt(21.8, 24.0),
                });
                sink.EndFigure(D2D1_FIGURE_END_CLOSED);
                sink.Close()?;
                dc.FillGeometry(&f, &gfx.brush(c(white, 1.0))?, None);
                let wave = |sink: &ID2D1GeometrySink| {
                    sink.AddBezier(&D2D1_BEZIER_SEGMENT {
                        point1: pt(5.0, 19.5),
                        point2: pt(8.0, 23.5),
                        point3: pt(12.5, 21.5),
                    });
                    sink.AddBezier(&D2D1_BEZIER_SEGMENT {
                        point1: pt(17.0, 19.5),
                        point2: pt(20.5, 19.2),
                        point3: pt(25.0, 21.5),
                    });
                    sink.AddBezier(&D2D1_BEZIER_SEGMENT {
                        point1: pt(29.5, 23.8),
                        point2: pt(29.5, 22.3),
                        point3: pt(31.0, 21.4),
                    });
                };
                // Water body, cut to the rounded tile.
                let body = gfx.factory.CreatePathGeometry()?;
                let sink = body.Open()?;
                sink.BeginFigure(pt(1.0, 21.2), D2D1_FIGURE_BEGIN_FILLED);
                wave(&sink);
                sink.AddLine(pt(31.0, 31.0));
                sink.AddLine(pt(1.0, 31.0));
                sink.EndFigure(D2D1_FIGURE_END_CLOSED);
                sink.Close()?;
                let tile_geo = gfx.factory.CreateRoundedRectangleGeometry(&tile)?;
                let water = gfx.factory.CreatePathGeometry()?;
                let sink = water.Open()?;
                body.CombineWithGeometry(&tile_geo, D2D1_COMBINE_MODE_INTERSECT, None, 0.1, &sink)?;
                sink.Close()?;
                let wb = gradient(pt(0.0, 20.0), pt(0.0, 31.0), c(dark, 1.0), c(deep, 1.0))?;
                dc.FillGeometry(&water, &wb, None);
                let line = gfx.factory.CreatePathGeometry()?;
                let sink = line.Open()?;
                sink.BeginFigure(pt(1.0, 21.2), D2D1_FIGURE_BEGIN_HOLLOW);
                wave(&sink);
                sink.EndFigure(D2D1_FIGURE_END_OPEN);
                sink.Close()?;
                dc.DrawGeometry(&line, &gfx.brush(c(white, 0.85))?, 1.4 * u, None);
            }
            Style::Image => match image {
                Some(bmp) => {
                    let sz = bmp.GetSize();
                    let k = (size / sz.width).min(size / sz.height);
                    let (w, h) = (sz.width * k, sz.height * k);
                    let x = ox + (size - w) / 2.0;
                    let y = oy + (size - h) / 2.0;
                    dc.DrawBitmap(
                        bmp,
                        Some(&rect(x, y, x + w, y + h)),
                        alpha,
                        D2D1_INTERPOLATION_MODE_HIGH_QUALITY_CUBIC,
                        None,
                        None,
                    );
                }
                None => {
                    // No picture chosen (or it could not be read): an empty frame.
                    let b = gfx.brush(color(0.663, 0.686, 0.741, alpha))?;
                    dc.DrawRoundedRectangle(
                        &rrect(box_r(1.5, 1.5, 30.5, 30.5), 9.0 * u),
                        &b,
                        u.max(1.0),
                        None,
                    );
                    let geo = gfx.factory.CreatePathGeometry()?;
                    let sink = geo.Open()?;
                    sink.BeginFigure(pt(9.0, 21.0), D2D1_FIGURE_BEGIN_FILLED);
                    sink.AddLine(pt(14.0, 15.0));
                    sink.AddLine(pt(18.0, 19.0));
                    sink.AddLine(pt(21.0, 16.0));
                    sink.AddLine(pt(24.0, 21.0));
                    sink.EndFigure(D2D1_FIGURE_END_CLOSED);
                    sink.Close()?;
                    dc.FillGeometry(&geo, &b, None);
                    dc.FillEllipse(
                        &D2D1_ELLIPSE {
                            point: pt(12.0, 11.0),
                            radiusX: 2.0 * u,
                            radiusY: 2.0 * u,
                        },
                        &b,
                    );
                }
            },
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_styles() {
        assert_eq!(parse("Cristal"), Style::Glass);
        assert_eq!(parse("nada"), Style::Grid);
    }
}
