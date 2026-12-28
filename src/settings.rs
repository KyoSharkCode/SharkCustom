//! Settings app: a normal window (it only exists while open) that edits config.toml.
//! Every change is saved at once and applied by reloading the configuration.

use crate::config::{Config, Value};
use crate::gfx::*;
use crate::settingsmodel::{self as model, Add, EDGES, Key, Kind, MODES, SECTIONS, Section};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::Result;

pub const W: f32 = 1080.0;
pub const H: f32 = 760.0;
const NAV_W: f32 = 220.0;
const TITLE_H: f32 = 40.0;
const FOOT_H: f32 = 44.0;
const ROW_H: f32 = 62.0;
const CHIPS_W: f32 = 440.0;

/// One monitor as the settings app shows it.
#[derive(Clone, Debug, PartialEq)]
pub struct MonView {
    pub name: String,
    pub rect: (i32, i32, i32, i32),
    pub primary: bool,
    pub tablet: bool,
    /// "visible", "oculta" or "sin_barra".
    pub mode: &'static str,
    /// "izquierda", "derecha" or "abajo".
    pub edge: &'static str,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Act {
    Close,
    Minimize,
    Section(usize),
    Set(Key, Value),
    Slider {
        key: Key,
        min: i64,
        max: i64,
        step: i64,
        x0: f32,
        x1: f32,
    },
    ChipRemove(Key, usize),
    ChipAdd(Key, Add),
    Autostart,
    /// Paste a key from the clipboard / forget it.
    KeyPaste(model::Secret),
    KeyClear(model::Secret),
    /// Choose a picture for the launcher icon: (style key, picture key).
    PickLogo(Key, Key),
    Monitor(usize),
    /// Field of the selected monitor ("modo" or "posicion") and its new value.
    MonSet(&'static str, &'static str),
    OpenFolder,
    Restore,
}

struct Drag {
    key: Key,
    min: i64,
    max: i64,
    step: i64,
    x0: f32,
    x1: f32,
    value: i64,
}

pub struct Settings {
    pub hwnd: HWND,
    surface: Option<Surface>,
    scale: f32,
    section: usize,
    scroll: f32,
    max_scroll: f32,
    pub monitor: usize,
    hits: Vec<(D2D_RECT_F, Act)>,
    hover: Option<Act>,
    drag: Option<Drag>,
    cfg: Config,
    mons: Vec<MonView>,
    /// Text at the bottom: (message, is an error).
    status: (String, bool),
    /// The launcher icon's picture, for its preview: (path, picture).
    logo_image: Option<(String, ID2D1Bitmap1)>,
}

fn inside(r: &D2D_RECT_F, x: f32, y: f32) -> bool {
    x >= r.left && x < r.right && y >= r.top && y < r.bottom
}

impl Settings {
    pub fn new(hwnd: HWND, scale: f32) -> Settings {
        Settings {
            hwnd,
            surface: None,
            scale,
            section: 0,
            scroll: 0.0,
            max_scroll: 0.0,
            monitor: 0,
            hits: Vec::new(),
            hover: None,
            drag: None,
            cfg: Config::default(),
            mons: Vec::new(),
            status: ("Los cambios se aplican al momento".into(), false),
            logo_image: None,
        }
    }

    pub fn size(scale: f32) -> (i32, i32) {
        ((W * scale).round() as i32, (H * scale).round() as i32)
    }

    fn px(&self, v: f32) -> f32 {
        (v * self.scale).round()
    }

    /// New configuration or monitors (after a change): redraw.
    pub fn update(&mut self, gfx: &Gfx, cfg: &Config, mons: Vec<MonView>) {
        self.cfg = cfg.clone();
        let path = cfg.apariencia.icono_imagen.clone();
        if self.logo_image.as_ref().map(|l| &l.0) != Some(&path) {
            self.logo_image = crate::logo::load_image(gfx, &path).map(|b| (path, b));
        }
        if self.monitor >= mons.len() {
            self.monitor = mons.iter().position(|m| m.primary).unwrap_or(0);
        }
        self.mons = mons;
        self.draw(gfx);
    }

    pub fn set_status(&mut self, gfx: &Gfx, text: &str, error: bool) {
        self.status = (text.to_string(), error);
        self.draw(gfx);
    }

    pub fn selected_monitor(&self) -> Option<&MonView> {
        self.mons.get(self.monitor)
    }

    pub fn show(&mut self, gfx: &Gfx) {
        let (w, h) = Settings::size(self.scale);
        match gfx.surface(self.hwnd, w as u32, h as u32) {
            Ok(s) => self.surface = Some(s),
            Err(e) => {
                crate::log!("No pude crear la ventana de ajustes: {e}");
                return;
            }
        }
        self.draw(gfx);
        unsafe {
            let _ = ShowWindow(self.hwnd, SW_SHOW);
            crate::launcher::take_focus(self.hwnd);
        }
    }

    /// True over the title bar (outside its buttons): the window is dragged from there.
    pub fn is_caption(&self, x: i32, y: i32) -> bool {
        (y as f32) < self.px(TITLE_H) && (x as f32) < self.px(W - 92.0)
    }

    pub fn hit(&self, x: i32, y: i32) -> Option<Act> {
        let (x, y) = (x as f32, y as f32);
        self.hits
            .iter()
            .rev()
            .find(|(r, _)| inside(r, x, y))
            .map(|h| h.1.clone())
    }

    pub fn select_section(&mut self, gfx: &Gfx, i: usize) {
        self.section = i.min(SECTIONS.len() - 1);
        self.scroll = 0.0;
        self.draw(gfx);
    }

    pub fn select_monitor(&mut self, gfx: &Gfx, i: usize) {
        self.monitor = i;
        self.draw(gfx);
    }

    /// Mouse pressed: starts dragging a slider. Returns true if it did.
    pub fn mouse_down(&mut self, gfx: &Gfx, x: i32, y: i32) -> bool {
        if let Some(Act::Slider {
            key,
            min,
            max,
            step,
            x0,
            x1,
        }) = self.hit(x, y)
        {
            let value = model::slider_value(min, max, step, (x as f32 - x0) / (x1 - x0));
            self.drag = Some(Drag {
                key,
                min,
                max,
                step,
                x0,
                x1,
                value,
            });
            self.draw(gfx);
            return true;
        }
        false
    }

    pub fn mouse_move(&mut self, gfx: &Gfx, x: i32, y: i32) {
        if let Some(d) = &mut self.drag {
            let v = model::slider_value(d.min, d.max, d.step, (x as f32 - d.x0) / (d.x1 - d.x0));
            if v != d.value {
                d.value = v;
                self.draw(gfx);
            }
            return;
        }
        let hover = self.hit(x, y).filter(|a| {
            matches!(
                a,
                Act::Close
                    | Act::Minimize
                    | Act::Section(_)
                    | Act::OpenFolder
                    | Act::Restore
                    | Act::KeyPaste(_)
                    | Act::KeyClear(_)
                    | Act::ChipAdd(..)
                    | Act::ChipRemove(..)
                    | Act::Monitor(_)
                    | Act::PickLogo(..)
                    | Act::Set(..)
            )
        });
        if hover != self.hover {
            self.hover = hover;
            self.draw(gfx);
        }
    }

    pub fn mouse_leave(&mut self, gfx: &Gfx) {
        if self.hover.take().is_some() {
            self.draw(gfx);
        }
    }

    /// Mouse released: the slider being dragged gives its final value.
    pub fn end_drag(&mut self) -> Option<Act> {
        let d = self.drag.take()?;
        Some(Act::Set(d.key, Value::Int(d.value)))
    }

    pub fn dragging(&self) -> bool {
        self.drag.is_some()
    }

    pub fn wheel(&mut self, gfx: &Gfx, delta: i32) {
        let new = (self.scroll - delta as f32 / 120.0 * self.px(56.0)).clamp(0.0, self.max_scroll);
        if new != self.scroll {
            self.scroll = new;
            self.draw(gfx);
        }
    }

    pub fn draw(&mut self, gfx: &Gfx) {
        let Some(s) = &self.surface else { return };
        let mut hits: Vec<(D2D_RECT_F, Act)> = Vec::new();
        let mut content_bottom = 0.0f32;
        let res = gfx.draw(s, |dc| {
            if let Err(e) = self.paint(dc, gfx, &mut hits, &mut content_bottom) {
                crate::log!("Error al pintar los ajustes: {e}");
            }
        });
        if let Err(e) = res {
            crate::log!("Error al dibujar los ajustes: {e}");
        }
        self.hits = hits;
        let view = self.px(H - TITLE_H - FOOT_H);
        let content = content_bottom + self.scroll - self.px(TITLE_H);
        self.max_scroll = (content - view).max(0.0);
    }

    fn paint(
        &self,
        dc: &ID2D1DeviceContext,
        gfx: &Gfx,
        hits: &mut Vec<(D2D_RECT_F, Act)>,
        content_bottom: &mut f32,
    ) -> Result<()> {
        let p = |v: f32| self.px(v);
        let (wf, hf) = (p(W), p(H));
        let (ar, ag, ab) = crate::theme::get().accent;
        let bg = gfx.brush(th::surface(1.0))?;
        let fg = gfx.brush(th::text(1.0))?;
        let soft = gfx.brush(th::soft(1.0))?;
        let faint = gfx.brush(th::faint(1.0))?;
        let line = gfx.brush(th::ink(0.06))?;
        let well = gfx.brush(th::ink(0.03))?;
        let border = gfx.brush(th::ink(0.12))?;
        let hov = gfx.brush(th::ink(0.06))?;
        let off = gfx.brush(th::ink(0.14))?;
        let dark = gfx.brush(th::surface2(1.0))?;
        let accent = gfx.brush(color(ar, ag, ab, 1.0))?;
        let accent_soft = gfx.brush(color(ar, ag, ab, 0.18))?;
        let accent_half = gfx.brush(color(ar, ag, ab, 0.55))?;
        let red = gfx.brush(color(0.77, 0.17, 0.11, 1.0))?;
        let green = gfx.brush(th::ok(1.0))?;
        let red_text = gfx.brush(th::bad(1.0))?;
        let title_f = gfx.text_format(p(22.0), DWRITE_FONT_WEIGHT_SEMI_BOLD)?;
        let label_f = gfx.text_format(p(14.0), DWRITE_FONT_WEIGHT_NORMAL)?;
        let text_f = gfx.text_format(p(13.0), DWRITE_FONT_WEIGHT_NORMAL)?;
        let small_f = gfx.text_format(p(12.0), DWRITE_FONT_WEIGHT_NORMAL)?;
        let tiny_f = gfx.text_format(p(11.0), DWRITE_FONT_WEIGHT_NORMAL)?;
        let center_f = gfx.text_format(p(12.0), DWRITE_FONT_WEIGHT_NORMAL)?;
        let num_f = gfx.text_format(p(18.0), DWRITE_FONT_WEIGHT_SEMI_BOLD)?;
        let hint_f = gfx.text_format(p(12.0), DWRITE_FONT_WEIGHT_NORMAL)?;
        let icons = gfx.icon_format(p(14.0))?;
        let small_icons = gfx.icon_format(p(10.0))?;
        unsafe {
            center_f.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;
            num_f.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;
            tiny_f.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;
            hint_f.SetWordWrapping(DWRITE_WORD_WRAPPING_WRAP)?;
            hint_f.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_NEAR)?;
            for f in [&label_f, &text_f, &small_f, &title_f] {
                let sign = gfx.dwrite.CreateEllipsisTrimmingSign(f)?;
                let trim = DWRITE_TRIMMING {
                    granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
                    ..Default::default()
                };
                f.SetTrimming(&trim, &sign)?;
            }
        }
        let text = |s: &str, f: &IDWriteTextFormat, r: D2D_RECT_F, b: &ID2D1SolidColorBrush| unsafe {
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
        let fill = |r: D2D_RECT_F, radius: f32, b: &ID2D1SolidColorBrush| unsafe {
            dc.FillRoundedRectangle(&rrect(r, radius), b);
        };
        let stroke = |r: D2D_RECT_F, radius: f32, b: &ID2D1SolidColorBrush| unsafe {
            dc.DrawRoundedRectangle(&rrect(r, radius), b, 1.0, None);
        };
        let hline = |x0: f32, x1: f32, y: f32| unsafe {
            dc.FillRectangle(&rect(x0, y, x1, y + 1.0), &line);
        };
        let hovered = |a: &Act| self.hover.as_ref() == Some(a);

        unsafe { dc.FillRectangle(&rect(0.0, 0.0, wf, hf), &bg) };

        // Title bar.
        fill(
            rect(p(14.0), p(11.0), p(32.0), p(29.0)),
            p(6.0),
            &accent_soft,
        );
        text(
            "Ajustes de SharkCustom",
            &text_f,
            rect(p(42.0), 0.0, p(W - 100.0), p(TITLE_H)),
            &soft,
        );
        let min_r = rect(p(W - 92.0), 0.0, p(W - 46.0), p(TITLE_H));
        let close_r = rect(p(W - 46.0), 0.0, wf, p(TITLE_H));
        if hovered(&Act::Minimize) {
            unsafe { dc.FillRectangle(&min_r, &hov) };
        }
        if hovered(&Act::Close) {
            unsafe { dc.FillRectangle(&close_r, &red) };
        }
        text("\u{E921}", &small_icons, min_r, &soft);
        if hovered(&Act::Close) {
            text(
                "\u{E8BB}",
                &small_icons,
                close_r,
                &gfx.brush(color(1.0, 1.0, 1.0, 1.0))?,
            );
        } else {
            text("\u{E8BB}", &small_icons, close_r, &fg);
        }
        hits.push((min_r, Act::Minimize));
        hits.push((close_r, Act::Close));
        hline(0.0, wf, p(TITLE_H));

        // Navigation.
        let mut y = p(TITLE_H + 16.0);
        for (i, (_, label, icon, _)) in SECTIONS.iter().enumerate() {
            let r = rect(p(10.0), y, p(NAV_W - 10.0), y + p(38.0));
            if i == self.section {
                fill(r, p(9.0), &accent_soft);
            } else if hovered(&Act::Section(i)) {
                fill(r, p(9.0), &hov);
            }
            text(
                icon,
                &icons,
                rect(r.left + p(10.0), r.top, r.left + p(34.0), r.bottom),
                &fg,
            );
            text(
                label,
                &text_f,
                rect(r.left + p(44.0), r.top, r.right - p(8.0), r.bottom),
                &fg,
            );
            hits.push((r, Act::Section(i)));
            y += p(42.0);
        }
        let ver = format!("SharkCustom {}", env!("CARGO_PKG_VERSION"));
        text(
            &ver,
            &small_f,
            rect(
                p(22.0),
                p(H - FOOT_H - 40.0),
                p(NAV_W - 10.0),
                p(H - FOOT_H - 20.0),
            ),
            &faint,
        );
        unsafe {
            dc.FillRectangle(
                &rect(p(NAV_W), p(TITLE_H), p(NAV_W) + 1.0, p(H - FOOT_H)),
                &line,
            )
        };

        // Footer.
        hline(0.0, wf, p(H - FOOT_H));
        let fy = p(H - FOOT_H);
        let (msg, error) = &self.status;
        text(
            "●",
            &small_f,
            rect(p(20.0), fy, p(34.0), hf),
            if *error { &red_text } else { &green },
        );
        text(
            msg,
            &small_f,
            rect(p(38.0), fy, p(W - 360.0), hf),
            if *error { &red_text } else { &soft },
        );
        let mut bx = wf - p(20.0);
        for (label, act) in [
            ("Restaurar valores", Act::Restore),
            ("Abrir carpeta de datos", Act::OpenFolder),
        ] {
            let w = gfx.text_width(label, &center_f) + p(24.0);
            let r = rect(bx - w, fy + p(8.0), bx, hf - p(8.0));
            if hovered(&act) {
                fill(r, p(8.0), &hov);
            }
            stroke(r, p(8.0), &border);
            text(label, &center_f, r, &fg);
            hits.push((r, act));
            bx -= w + p(10.0);
        }

        // Content (scrolls, clipped between the title bar and the footer).
        let clip = rect(p(NAV_W) + 1.0, p(TITLE_H) + 1.0, wf, p(H - FOOT_H));
        unsafe { dc.PushAxisAlignedClip(&clip, D2D1_ANTIALIAS_MODE_ALIASED) };
        let content_hits_from = hits.len();
        let x0 = p(NAV_W + 32.0);
        let x1 = wf - p(32.0);
        let mut y = p(TITLE_H + 24.0) - self.scroll;
        let (section, title, _, subtitle) = SECTIONS[self.section];
        text(title, &title_f, rect(x0, y, x1, y + p(30.0)), &fg);
        text(
            subtitle,
            &text_f,
            rect(x0, y + p(30.0), x1, y + p(50.0)),
            &soft,
        );
        y += p(68.0);

        // A row: background, label and hint; returns the right edge for the label.
        let row_frame = |y: f32, h: f32, control_w: f32, label: &str, hint: &str| {
            fill(rect(x0, y, x1, y + h), p(10.0), &well);
            let lr = x1 - p(16.0) - control_w - p(20.0);
            text(
                label,
                &label_f,
                rect(x0 + p(16.0), y + p(10.0), lr, y + p(30.0)),
                &fg,
            );
            text(
                hint,
                &hint_f,
                rect(x0 + p(16.0), y + p(31.0), lr, y + h - p(6.0)),
                &soft,
            );
        };
        // Segmented control at the right of a row; returns the hit rects.
        let seg = |y: f32,
                   h: f32,
                   opts: &[(&str, &str)],
                   current: &str,
                   enabled: bool|
         -> Vec<(D2D_RECT_F, usize)> {
            let widths: Vec<f32> = opts
                .iter()
                .map(|(l, _)| gfx.text_width(l, &center_f) + p(24.0))
                .collect();
            let total = widths.iter().sum::<f32>() + p(6.0) + p(4.0) * (opts.len() as f32 - 1.0);
            let cy = y + h / 2.0;
            let box_r = rect(
                x1 - p(16.0) - total,
                cy - p(17.0),
                x1 - p(16.0),
                cy + p(17.0),
            );
            fill(box_r, p(9.0), &dark);
            let mut x = box_r.left + p(3.0);
            let mut out = Vec::new();
            for (idx, ((label, value), w)) in opts.iter().zip(&widths).enumerate() {
                let r = rect(x, box_r.top + p(3.0), x + w, box_r.bottom - p(3.0));
                let on = *value == current;
                if on {
                    fill(r, p(7.0), &accent_soft);
                }
                let b = if enabled || on { &fg } else { &faint };
                text(label, &center_f, r, b);
                out.push((r, idx));
                x += w + p(4.0);
            }
            out
        };

        if section == Section::Monitors {
            y = self.paint_monitors(
                dc,
                gfx,
                hits,
                (x0, x1, y),
                (&fg, &soft, &accent, &accent_soft, &off, &hov, &well),
                (&num_f, &tiny_f, &label_f, &text_f),
            )?;
            if let Some(m) = self.selected_monitor() {
                for (label, hint, field, opts, current) in [
                    (
                        "Barra en este monitor",
                        "Oculta: aparece al acercar el ratón a la pestaña del borde.",
                        "modo",
                        MODES,
                        m.mode,
                    ),
                    (
                        "Borde",
                        "Dónde va la barra o la pestaña.",
                        "posicion",
                        EDGES,
                        m.edge,
                    ),
                ] {
                    let probe: f32 = opts
                        .iter()
                        .map(|(l, _)| gfx.text_width(l, &center_f) + p(28.0))
                        .sum();
                    row_frame(y, p(ROW_H), probe, label, hint);
                    for (r, i) in seg(y, p(ROW_H), opts, current, true) {
                        hits.push((r, Act::MonSet(field, opts[i].1)));
                    }
                    y += p(ROW_H + 6.0);
                }
            }
        }

        for r in model::rows(section) {
            match &r.kind {
                Kind::Toggle(_) | Kind::Autostart => {
                    let on = match &r.kind {
                        Kind::Toggle(k) => model::read_bool(&self.cfg, *k),
                        _ => crate::autostart::is_enabled(),
                    };
                    let h = p(ROW_H);
                    row_frame(y, h, p(44.0), r.label, r.hint);
                    let cy = y + h / 2.0;
                    let tr = rect(x1 - p(60.0), cy - p(12.0), x1 - p(16.0), cy + p(12.0));
                    fill(tr, p(12.0), if on { &accent } else { &off });
                    let kx = if on {
                        tr.right - p(12.0)
                    } else {
                        tr.left + p(12.0)
                    };
                    unsafe {
                        dc.FillEllipse(
                            &D2D1_ELLIPSE {
                                point: windows_numerics::Vector2 { X: kx, Y: cy },
                                radiusX: p(9.0),
                                radiusY: p(9.0),
                            },
                            if on { &dark } else { &fg },
                        )
                    };
                    let act = match &r.kind {
                        Kind::Toggle(k) => Act::Set(*k, Value::Bool(!on)),
                        _ => Act::Autostart,
                    };
                    hits.push((rect(x0, y, x1, y + h), act));
                    y += h + p(6.0);
                }
                Kind::Secret(which) => {
                    let saved = crate::secret::has(*which);
                    let h = p(ROW_H + 8.0);
                    let label = if saved { "Quitar" } else { "Pegar" };
                    let act = if saved {
                        Act::KeyClear(*which)
                    } else {
                        Act::KeyPaste(*which)
                    };
                    let bw = gfx.text_width(label, &center_f) + p(28.0);
                    let state = match (saved, which) {
                        (true, _) => "Guardada",
                        (false, model::Secret::Claude) => "Sin clave",
                        (false, model::Secret::Obs) => "Sin contraseña",
                    };
                    let sw = gfx.text_width(state, &small_f) + p(12.0);
                    row_frame(y, h, bw + sw, r.label, r.hint);
                    let cy = y + h / 2.0;
                    let br = rect(x1 - p(16.0) - bw, cy - p(15.0), x1 - p(16.0), cy + p(15.0));
                    if saved {
                        if hovered(&act) {
                            fill(br, p(8.0), &hov);
                        }
                        stroke(br, p(8.0), &border);
                        text(label, &center_f, br, &fg);
                    } else {
                        fill(br, p(8.0), &accent);
                        text(label, &center_f, br, &gfx.brush(th::on_accent(1.0))?);
                    }
                    text(
                        state,
                        &small_f,
                        rect(br.left - sw, y, br.left - p(4.0), y + h),
                        if saved { &accent } else { &soft },
                    );
                    hits.push((br, act));
                    y += h + p(6.0);
                }
                Kind::Logo(style_key, image_key) => {
                    let current = crate::logo::parse(&model::read_str(&self.cfg, *style_key));
                    let n = crate::logo::STYLES.len() as f32;
                    let (tw, gap) = (p(40.0), p(8.0));
                    let cw = n * tw + (n - 1.0) * gap;
                    let h = p(ROW_H + 8.0);
                    row_frame(y, h, cw, r.label, r.hint);
                    let cy = y + h / 2.0;
                    let mut x = x1 - p(16.0) - cw;
                    for (value, _, style) in crate::logo::STYLES {
                        let tr = rect(x, cy - tw / 2.0, x + tw, cy + tw / 2.0);
                        let act = if style == crate::logo::Style::Image {
                            Act::PickLogo(*style_key, *image_key)
                        } else {
                            Act::Set(*style_key, Value::Str(value.to_string()))
                        };
                        if style == current {
                            fill(tr, p(10.0), &accent_soft);
                            unsafe {
                                dc.DrawRoundedRectangle(&rrect(tr, p(10.0)), &accent, p(2.0), None)
                            };
                        } else if hovered(&act) {
                            fill(tr, p(10.0), &hov);
                        }
                        let k = p(6.0);
                        let _ = crate::logo::draw(
                            dc,
                            gfx,
                            rect(tr.left + k, tr.top + k, tr.right - k, tr.bottom - k),
                            style,
                            self.logo_image.as_ref().map(|l| &l.1),
                            (ar, ag, ab),
                            1.0,
                        );
                        hits.push((tr, act));
                        x += tw + gap;
                    }
                    y += h + p(6.0);
                }
                Kind::Seg(k, opts) => {
                    let current = model::read_str(&self.cfg, *k).to_lowercase();
                    let probe: f32 = opts
                        .iter()
                        .map(|(l, _)| gfx.text_width(l, &center_f) + p(28.0))
                        .sum();
                    row_frame(y, p(ROW_H), probe, r.label, r.hint);
                    for (rr, i) in seg(y, p(ROW_H), opts, &current, true) {
                        hits.push((rr, Act::Set(*k, Value::Str(opts[i].1.to_string()))));
                    }
                    y += p(ROW_H + 6.0);
                }
                Kind::Slider {
                    key,
                    min,
                    max,
                    step,
                    unit,
                    zero,
                } => {
                    let value = match &self.drag {
                        Some(d) if d.key == *key => d.value,
                        _ => model::read_int(&self.cfg, *key),
                    };
                    let h = p(ROW_H);
                    row_frame(y, h, p(250.0), r.label, r.hint);
                    let cy = y + h / 2.0;
                    let (t0, t1) = (x1 - p(16.0) - p(66.0) - p(180.0), x1 - p(16.0) - p(66.0));
                    let frac = ((value - min) as f32 / (max - min).max(1) as f32).clamp(0.0, 1.0);
                    let kx = t0 + (t1 - t0) * frac;
                    fill(rect(t0, cy - p(2.0), t1, cy + p(2.0)), p(2.0), &off);
                    fill(rect(t0, cy - p(2.0), kx, cy + p(2.0)), p(2.0), &accent);
                    unsafe {
                        dc.FillEllipse(
                            &D2D1_ELLIPSE {
                                point: windows_numerics::Vector2 { X: kx, Y: cy },
                                radiusX: p(8.0),
                                radiusY: p(8.0),
                            },
                            &accent,
                        )
                    };
                    let shown = match zero {
                        Some(z) if value == 0 => z.to_string(),
                        _ => format!("{value}{unit}"),
                    };
                    let vf = &small_f;
                    unsafe { vf.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_TRAILING)? };
                    text(&shown, vf, rect(t1, y, x1 - p(16.0), y + h), &fg);
                    unsafe { vf.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_LEADING)? };
                    hits.push((
                        rect(t0 - p(10.0), cy - p(14.0), t1 + p(10.0), cy + p(14.0)),
                        Act::Slider {
                            key: *key,
                            min: *min,
                            max: *max,
                            step: *step,
                            x0: t0,
                            x1: t1,
                        },
                    ));
                    y += h + p(6.0);
                }
                Kind::Color(k) => {
                    let current = model::read_str(&self.cfg, *k).to_uppercase();
                    let h = p(ROW_H);
                    let n = model::SWATCHES.len() as f32 + 1.0;
                    let cw = n * p(26.0) + (n - 1.0) * p(8.0);
                    row_frame(y, h, cw, r.label, r.hint);
                    let cy = y + h / 2.0;
                    let mut x = x1 - p(16.0) - cw;
                    for hex in std::iter::once("FONDO").chain(model::SWATCHES) {
                        let wall = hex == "FONDO";
                        let (cr, cg, cb) = if wall {
                            crate::theme::wallpaper()
                                .map(|c| crate::theme::fit_accent(c, crate::theme::get().light))
                                .unwrap_or(crate::theme::get().soft)
                        } else {
                            parse_rgb(hex)
                        };
                        let b = gfx.brush(color(cr, cg, cb, 1.0))?;
                        let center = windows_numerics::Vector2 {
                            X: x + p(13.0),
                            Y: cy,
                        };
                        unsafe {
                            dc.FillEllipse(
                                &D2D1_ELLIPSE {
                                    point: center,
                                    radiusX: p(10.0),
                                    radiusY: p(10.0),
                                },
                                &b,
                            );
                            if current == hex {
                                dc.DrawEllipse(
                                    &D2D1_ELLIPSE {
                                        point: center,
                                        radiusX: p(13.0),
                                        radiusY: p(13.0),
                                    },
                                    &fg,
                                    p(2.0),
                                    None,
                                );
                            }
                        }
                        let sr = rect(x, cy - p(13.0), x + p(26.0), cy + p(13.0));
                        if wall {
                            // Picture glyph: this swatch takes the colour from the wallpaper.
                            let on = if crate::theme::luminance((cr, cg, cb)) > 0.35 {
                                color(0.07, 0.08, 0.10, 1.0)
                            } else {
                                color(1.0, 1.0, 1.0, 1.0)
                            };
                            text("\u{E91B}", &small_icons, sr, &gfx.brush(on)?);
                        }
                        let value = if wall {
                            "fondo".to_string()
                        } else {
                            hex.to_string()
                        };
                        hits.push((sr, Act::Set(*k, Value::Str(value))));
                        x += p(34.0);
                    }
                    y += h + p(6.0);
                }
                Kind::Chips(k, add) => {
                    let list = model::read_list(&self.cfg, *k);
                    // Lay the chips out first to know the row height.
                    let area0 = x1 - p(16.0) - p(CHIPS_W);
                    let area1 = x1 - p(16.0);
                    let mut items: Vec<(String, f32, Option<usize>)> = list
                        .iter()
                        .enumerate()
                        .map(|(i, e)| {
                            let t = model::chip_text(e);
                            let w = gfx.text_width(&t, &small_f) + p(40.0);
                            (t, w, Some(i))
                        })
                        .collect();
                    let add_label = "+ Añadir".to_string();
                    let add_w = gfx.text_width(&add_label, &center_f) + p(24.0);
                    items.push((add_label, add_w, None));
                    let mut placed = Vec::new();
                    let (mut cx, mut cy) = (area0, 0.0);
                    for (t, w, i) in items {
                        let w = w.min(p(CHIPS_W));
                        if cx + w > area1 && cx > area0 {
                            cx = area0;
                            cy += p(32.0);
                        }
                        placed.push((t, cx, cy, w, i));
                        cx += w + p(6.0);
                    }
                    let chips_h = cy + p(26.0);
                    let h = (chips_h + p(24.0)).max(p(ROW_H));
                    row_frame(y, h, p(CHIPS_W), r.label, r.hint);
                    let top = y + (h - chips_h) / 2.0;
                    for (t, cx, cy, w, i) in placed {
                        let cr = rect(cx, top + cy, cx + w, top + cy + p(26.0));
                        match i {
                            Some(i) => {
                                fill(cr, p(13.0), &hov);
                                text(
                                    &t,
                                    &small_f,
                                    rect(cr.left + p(10.0), cr.top, cr.right - p(24.0), cr.bottom),
                                    &fg,
                                );
                                let xr =
                                    rect(cr.right - p(24.0), cr.top, cr.right - p(4.0), cr.bottom);
                                let act = Act::ChipRemove(*k, i);
                                if hovered(&act) {
                                    fill(xr, p(10.0), &off);
                                }
                                text("\u{E711}", &small_icons, xr, &soft);
                                hits.push((xr, act));
                            }
                            None => {
                                let act = Act::ChipAdd(*k, *add);
                                if hovered(&act) {
                                    fill(cr, p(13.0), &accent_soft);
                                }
                                stroke(cr, p(13.0), &accent_half);
                                text(&t, &center_f, cr, &accent);
                                hits.push((cr, act));
                            }
                        }
                    }
                    y += h + p(6.0);
                }
            }
        }
        unsafe { dc.PopAxisAlignedClip() };
        *content_bottom = y + p(18.0);
        // Content controls scrolled out of view are not clickable.
        let visible = |r: &D2D_RECT_F| r.bottom > clip.top && r.top < clip.bottom;
        let mut i = content_hits_from;
        while i < hits.len() {
            if visible(&hits[i].0) {
                i += 1;
            } else {
                hits.remove(i);
            }
        }
        Ok(())
    }

    /// Map of the monitors (as they are placed) and the selected one's name.
    /// Returns the y below it.
    #[allow(clippy::too_many_arguments, clippy::type_complexity)]
    fn paint_monitors(
        &self,
        dc: &ID2D1DeviceContext,
        gfx: &Gfx,
        hits: &mut Vec<(D2D_RECT_F, Act)>,
        (x0, x1, y): (f32, f32, f32),
        (fg, soft, accent, accent_soft, off, hov, well): (
            &ID2D1SolidColorBrush,
            &ID2D1SolidColorBrush,
            &ID2D1SolidColorBrush,
            &ID2D1SolidColorBrush,
            &ID2D1SolidColorBrush,
            &ID2D1SolidColorBrush,
            &ID2D1SolidColorBrush,
        ),
        (num_f, tiny_f, label_f, text_f): (
            &IDWriteTextFormat,
            &IDWriteTextFormat,
            &IDWriteTextFormat,
            &IDWriteTextFormat,
        ),
    ) -> Result<f32> {
        let p = |v: f32| self.px(v);
        let _ = gfx;
        let map = rect(x0, y, x0 + p(360.0), y + p(250.0));
        unsafe { dc.FillRoundedRectangle(&rrect(map, p(12.0)), well) };
        if !self.mons.is_empty() {
            let l = self.mons.iter().map(|m| m.rect.0).min().unwrap_or(0) as f32;
            let t = self.mons.iter().map(|m| m.rect.1).min().unwrap_or(0) as f32;
            let r = self.mons.iter().map(|m| m.rect.2).max().unwrap_or(1) as f32;
            let b = self.mons.iter().map(|m| m.rect.3).max().unwrap_or(1) as f32;
            let pad = p(18.0);
            let k = ((map.right - map.left - pad * 2.0) / (r - l).max(1.0))
                .min((map.bottom - map.top - pad * 2.0) / (b - t).max(1.0));
            let ox = map.left + (map.right - map.left - (r - l) * k) / 2.0;
            let oy = map.top + (map.bottom - map.top - (b - t) * k) / 2.0;
            for (i, m) in self.mons.iter().enumerate() {
                let mr = rect(
                    ox + (m.rect.0 as f32 - l) * k + p(2.0),
                    oy + (m.rect.1 as f32 - t) * k + p(2.0),
                    ox + (m.rect.2 as f32 - l) * k - p(2.0),
                    oy + (m.rect.3 as f32 - t) * k - p(2.0),
                );
                let on = i == self.monitor;
                unsafe {
                    let fillb = if on {
                        accent_soft
                    } else if self.hover == Some(Act::Monitor(i)) {
                        hov
                    } else {
                        off
                    };
                    dc.FillRoundedRectangle(&rrect(mr, p(6.0)), fillb);
                    dc.DrawRoundedRectangle(
                        &rrect(mr, p(6.0)),
                        if on { accent } else { off },
                        if on { p(2.0) } else { 1.0 },
                        None,
                    );
                }
                let cy = (mr.top + mr.bottom) / 2.0;
                let draw = |s: &str,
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
                draw(
                    &model::monitor_number(&m.name),
                    num_f,
                    rect(mr.left, cy - p(16.0), mr.right, cy + p(6.0)),
                    fg,
                );
                draw(
                    mode_label(m.mode),
                    tiny_f,
                    rect(mr.left, cy + p(5.0), mr.right, cy + p(20.0)),
                    soft,
                );
                hits.push((mr, Act::Monitor(i)));
            }
        }
        if let Some(m) = self.selected_monitor() {
            let tx = map.right + p(24.0);
            let mut name = format!("Monitor {}", model::monitor_number(&m.name));
            if m.primary {
                name.push_str(" · principal");
            }
            if m.tablet {
                name.push_str(" · tableta");
            }
            let w = m.rect.2 - m.rect.0;
            let h = m.rect.3 - m.rect.1;
            let now = format!(
                "{w} × {h}. Ahora: {}, {}.",
                mode_label(m.mode).to_lowercase(),
                m.edge
            );
            unsafe {
                let t: Vec<u16> = name.encode_utf16().collect();
                dc.DrawText(
                    &t,
                    label_f,
                    &rect(tx, y + p(4.0), x1, y + p(26.0)),
                    fg,
                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                    DWRITE_MEASURING_MODE_NATURAL,
                );
                let t: Vec<u16> = now.encode_utf16().collect();
                dc.DrawText(
                    &t,
                    text_f,
                    &rect(tx, y + p(28.0), x1, y + p(48.0)),
                    soft,
                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                    DWRITE_MEASURING_MODE_NATURAL,
                );
            }
        }
        Ok(y + p(266.0))
    }
}

fn mode_label(mode: &str) -> &'static str {
    match mode {
        "visible" => "Visible",
        "oculta" => "Oculta",
        _ => "Sin barra",
    }
}

fn parse_rgb(hex: &str) -> (f32, f32, f32) {
    let v = u32::from_str_radix(hex.trim_start_matches('#'), 16).unwrap_or(0xFFFFFF);
    (
        ((v >> 16) & 0xff) as f32 / 255.0,
        ((v >> 8) & 0xff) as f32 / 255.0,
        (v & 0xff) as f32 / 255.0,
    )
}

/// Asks for a program or shortcut. `Add::Path` keeps the full path (and does not
/// follow shortcuts); `Add::FileName` keeps only the file name of the program.
pub fn pick_file(owner: HWND, add: Add) -> Option<String> {
    use windows::core::w;
    let path = open_dialog(
        owner,
        w!("Elige un programa"),
        w!("Programas y accesos directos"),
        w!("*.exe;*.lnk"),
        add == Add::Path,
    )?;
    Some(match add {
        Add::Path => path,
        Add::FileName => crate::winutil::file_name(&path).to_lowercase(),
    })
}

/// Asks for a picture for the launcher icon.
pub fn pick_image(owner: HWND) -> Option<String> {
    use windows::core::w;
    open_dialog(
        owner,
        w!("Elige una imagen para el icono"),
        w!("Imágenes"),
        w!("*.png;*.jpg;*.jpeg;*.bmp;*.ico;*.webp"),
        false,
    )
}

/// Asks for a PDF or a picture to read its text.
pub fn pick_document(owner: HWND) -> Option<String> {
    use windows::core::w;
    open_dialog(
        owner,
        w!("Elige un PDF o una imagen"),
        w!("PDF e imágenes"),
        w!("*.pdf;*.png;*.jpg;*.jpeg;*.bmp;*.gif;*.tif;*.tiff;*.webp"),
        false,
    )
}

fn open_dialog(
    owner: HWND,
    title: windows::core::PCWSTR,
    filter_name: windows::core::PCWSTR,
    filter: windows::core::PCWSTR,
    keep_links: bool,
) -> Option<String> {
    use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, CoTaskMemFree};
    use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
    use windows::Win32::UI::Shell::{
        FOS_NODEREFERENCELINKS, FileOpenDialog, IFileOpenDialog, SIGDN_FILESYSPATH,
    };
    unsafe {
        let dlg: IFileOpenDialog =
            CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?;
        let filters = [COMDLG_FILTERSPEC {
            pszName: filter_name,
            pszSpec: filter,
        }];
        let _ = dlg.SetFileTypes(&filters);
        let _ = dlg.SetTitle(title);
        if keep_links && let Ok(o) = dlg.GetOptions() {
            let _ = dlg.SetOptions(o | FOS_NODEREFERENCELINKS);
        }
        dlg.Show(Some(owner)).ok()?;
        let item = dlg.GetResult().ok()?;
        let name = item.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        let path = name.to_string().ok();
        CoTaskMemFree(Some(name.0 as *const _));
        path
    }
}
