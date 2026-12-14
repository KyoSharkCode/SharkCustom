//! Colour theme: dark or light surfaces, and an accent that can be taken from
//! the wallpaper. Pure logic (no Windows calls) so it can be tested anywhere;
//! `wallpaper.rs` feeds it the pixels.

use std::sync::RwLock;

pub type Rgb = (f32, f32, f32);

/// Every colour the UI draws with, resolved for the current theme.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Palette {
    pub light: bool,
    /// Panel and bar background.
    pub surface: Rgb,
    /// Slightly deeper background (cards, inputs).
    pub surface2: Rgb,
    /// Deepest background (island body).
    pub surface3: Rgb,
    /// Main text.
    pub text: Rgb,
    /// Secondary text.
    pub soft: Rgb,
    /// Hints and disabled text.
    pub faint: Rgb,
    /// Colour for translucent overlays (hover, lines, tracks): white on dark, black on light.
    pub ink: Rgb,
    pub accent: Rgb,
    /// Text drawn on top of the accent colour.
    pub on_accent: Rgb,
    pub warn: Rgb,
    pub ok: Rgb,
    pub bad: Rgb,
}

pub const DEFAULT_ACCENT: Rgb = (0.486, 0.776, 0.996);

const DARK_SURFACE: Rgb = (0.071, 0.078, 0.102);
const LIGHT_SURFACE: Rgb = (0.957, 0.961, 0.969);
/// How much of the wallpaper accent tints the surfaces.
const TINT: f32 = 0.05;

impl Palette {
    /// Builds the palette for a theme. `accent` is the wanted accent (fixed or
    /// from the wallpaper); it is adjusted so it stays readable. `tint` gives
    /// the surfaces a faint touch of the accent.
    pub fn new(light: bool, accent: Rgb, tint: bool) -> Self {
        let accent = fit_accent(accent, light);
        let base = if light { LIGHT_SURFACE } else { DARK_SURFACE };
        let surface = if tint { mix(base, accent, TINT) } else { base };
        let shade = |k: f32| mix(surface, (0.0, 0.0, 0.0), k);
        let (surface2, surface3) = if light {
            (shade(0.035), shade(0.06))
        } else {
            (shade(0.22), shade(0.4))
        };
        let on_accent = if luminance(accent) > 0.35 {
            (0.07, 0.08, 0.10)
        } else {
            (1.0, 1.0, 1.0)
        };
        if light {
            Palette {
                light,
                surface,
                surface2,
                surface3,
                text: (0.102, 0.110, 0.133),
                soft: (0.353, 0.376, 0.439),
                faint: (0.52, 0.54, 0.59),
                ink: (0.0, 0.0, 0.0),
                accent,
                on_accent,
                warn: (0.70, 0.46, 0.06),
                ok: (0.16, 0.54, 0.30),
                bad: (0.78, 0.18, 0.18),
            }
        } else {
            Palette {
                light,
                surface,
                surface2,
                surface3,
                text: (0.914, 0.922, 0.945),
                soft: (0.663, 0.686, 0.741),
                faint: (0.435, 0.459, 0.518),
                ink: (1.0, 1.0, 1.0),
                accent,
                on_accent,
                warn: (0.949, 0.769, 0.427),
                ok: (0.498, 0.847, 0.608),
                bad: (1.0, 0.55, 0.55),
            }
        }
    }
}

impl Default for Palette {
    fn default() -> Self {
        Palette::new(false, DEFAULT_ACCENT, false)
    }
}

static CURRENT: RwLock<Option<Palette>> = RwLock::new(None);

/// The palette in use.
pub fn get() -> Palette {
    CURRENT.read().ok().and_then(|p| *p).unwrap_or_default()
}

pub fn set(p: Palette) {
    if let Ok(mut c) = CURRENT.write() {
        *c = Some(p);
    }
}

static WALLPAPER: RwLock<Option<Rgb>> = RwLock::new(None);

/// Accent read from the wallpaper last time (before fitting it to the theme).
pub fn wallpaper() -> Option<Rgb> {
    WALLPAPER.read().ok().and_then(|w| *w)
}

pub fn set_wallpaper(c: Option<Rgb>) {
    if let Ok(mut w) = WALLPAPER.write() {
        *w = c;
    }
}

/// Picks the most vivid colour of a picture: pixels are grouped by hue,
/// weighted by how saturated and bright they are, and the strongest group
/// wins. Returns `None` for grey or nearly black pictures.
pub fn vivid_color(pixels: &[[u8; 3]]) -> Option<Rgb> {
    const BINS: usize = 36;
    let mut weight = [0.0f32; BINS];
    let mut sum = [(0.0f32, 0.0f32, 0.0f32); BINS];
    for p in pixels {
        let c = (
            p[0] as f32 / 255.0,
            p[1] as f32 / 255.0,
            p[2] as f32 / 255.0,
        );
        let (h, s, v) = hsv(c);
        if s < 0.25 || v < 0.2 {
            continue;
        }
        let w = s * s * v;
        let b = ((h / 360.0) * BINS as f32) as usize % BINS;
        weight[b] += w;
        sum[b].0 += c.0 * w;
        sum[b].1 += c.1 * w;
        sum[b].2 += c.2 * w;
    }
    // Smooth with the neighbours so a hue split over two bins still wins.
    let score = |i: usize| weight[(i + BINS - 1) % BINS] + 2.0 * weight[i] + weight[(i + 1) % BINS];
    let best = (0..BINS).max_by(|&a, &b| score(a).total_cmp(&score(b)))?;
    let total: f32 = weight.iter().sum();
    if pixels.is_empty() || total < pixels.len() as f32 * 0.01 || weight[best] <= 0.0 {
        return None;
    }
    let w = weight[best];
    Some((sum[best].0 / w, sum[best].1 / w, sum[best].2 / w))
}

/// Adjusts an accent so text and icons in that colour read well on the theme:
/// light enough on dark surfaces, dark enough on light ones, and never grey.
pub fn fit_accent(c: Rgb, light: bool) -> Rgb {
    let (h, s, l) = hsl(c);
    let s = s.max(0.45);
    let (lo, hi) = if light { (0.30, 0.48) } else { (0.60, 0.80) };
    let mut l = l.clamp(lo, hi);
    let bg = if light { LIGHT_SURFACE } else { DARK_SURFACE };
    let mut out = from_hsl(h, s, l);
    // Some hues (yellow, cyan) are very bright for their lightness: keep
    // stepping until the contrast is enough for icons and text.
    for _ in 0..20 {
        if contrast(out, bg) >= 4.0 {
            break;
        }
        l = if light { l - 0.02 } else { l + 0.02 }.clamp(0.0, 1.0);
        out = from_hsl(h, s, l);
    }
    out
}

pub fn mix(a: Rgb, b: Rgb, k: f32) -> Rgb {
    (
        a.0 + (b.0 - a.0) * k,
        a.1 + (b.1 - a.1) * k,
        a.2 + (b.2 - a.2) * k,
    )
}

/// Relative luminance (WCAG).
pub fn luminance(c: Rgb) -> f32 {
    let f = |v: f32| {
        if v <= 0.03928 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * f(c.0) + 0.7152 * f(c.1) + 0.0722 * f(c.2)
}

pub fn contrast(a: Rgb, b: Rgb) -> f32 {
    let (x, y) = (luminance(a), luminance(b));
    (x.max(y) + 0.05) / (x.min(y) + 0.05)
}

/// "#RRGGBB" for a colour.
pub fn hex(c: Rgb) -> String {
    let b = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    format!("#{:02X}{:02X}{:02X}", b(c.0), b(c.1), b(c.2))
}

fn hsv(c: Rgb) -> (f32, f32, f32) {
    let max = c.0.max(c.1).max(c.2);
    let min = c.0.min(c.1).min(c.2);
    let d = max - min;
    let s = if max > 0.0 { d / max } else { 0.0 };
    (hue(c, max, d), s, max)
}

fn hsl(c: Rgb) -> (f32, f32, f32) {
    let max = c.0.max(c.1).max(c.2);
    let min = c.0.min(c.1).min(c.2);
    let d = max - min;
    let l = (max + min) / 2.0;
    let s = if d == 0.0 {
        0.0
    } else {
        d / (1.0 - (2.0 * l - 1.0).abs())
    };
    (hue(c, max, d), s.min(1.0), l)
}

fn hue(c: Rgb, max: f32, d: f32) -> f32 {
    if d == 0.0 {
        return 0.0;
    }
    let h = if max == c.0 {
        60.0 * (((c.1 - c.2) / d) % 6.0)
    } else if max == c.1 {
        60.0 * ((c.2 - c.0) / d + 2.0)
    } else {
        60.0 * ((c.0 - c.1) / d + 4.0)
    };
    if h < 0.0 { h + 360.0 } else { h }
}

fn from_hsl(h: f32, s: f32, l: f32) -> Rgb {
    let c = (1.0 - (2.0 * l - 1.0).abs()) * s;
    let x = c * (1.0 - ((h / 60.0) % 2.0 - 1.0).abs());
    let m = l - c / 2.0;
    let (r, g, b) = match (h / 60.0) as u32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    (r + m, g + m, b + m)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: Rgb, b: Rgb) -> bool {
        (a.0 - b.0).abs() < 0.02 && (a.1 - b.1).abs() < 0.02 && (a.2 - b.2).abs() < 0.02
    }

    #[test]
    fn hsl_round_trip() {
        for c in [(0.2, 0.5, 0.9), (0.9, 0.3, 0.4), (0.4, 0.8, 0.5)] {
            let (h, s, l) = hsl(c);
            assert!(close(from_hsl(h, s, l), c), "{c:?}");
        }
    }

    #[test]
    fn vivid_wins_over_grey() {
        let mut px = vec![[40u8, 40, 48]; 900];
        px.extend(std::iter::repeat_n([30u8, 110, 230], 100));
        let c = vivid_color(&px).unwrap();
        assert!(c.2 > c.0 && c.2 > c.1, "{c:?}");
    }

    #[test]
    fn grey_picture_has_no_accent() {
        let px = vec![[90u8, 90, 95]; 400];
        assert_eq!(vivid_color(&px), None);
        assert_eq!(vivid_color(&[]), None);
    }

    #[test]
    fn biggest_vivid_area_wins() {
        let mut px = vec![[220u8, 60, 80]; 300];
        px.extend(std::iter::repeat_n([60u8, 200, 90], 100));
        let c = vivid_color(&px).unwrap();
        assert!(c.0 > c.1, "{c:?}");
    }

    #[test]
    fn accent_is_readable_in_both_themes() {
        for c in [
            (0.05, 0.05, 0.3),
            (1.0, 1.0, 0.2),
            (0.3, 0.9, 1.0),
            DEFAULT_ACCENT,
        ] {
            assert!(contrast(fit_accent(c, false), DARK_SURFACE) >= 4.0, "{c:?}");
            assert!(contrast(fit_accent(c, true), LIGHT_SURFACE) >= 4.0, "{c:?}");
        }
    }

    #[test]
    fn default_accent_unchanged_on_dark() {
        assert!(close(fit_accent(DEFAULT_ACCENT, false), DEFAULT_ACCENT));
    }

    #[test]
    fn text_on_accent_is_readable() {
        for light in [false, true] {
            let p = Palette::new(light, (0.3, 0.5, 0.9), true);
            assert!(contrast(p.on_accent, p.accent) >= 3.0);
            assert!(contrast(p.text, p.surface) >= 7.0);
        }
    }

    #[test]
    fn hex_format() {
        assert_eq!(hex((1.0, 0.0, 0.5)), "#FF0080");
    }
}
