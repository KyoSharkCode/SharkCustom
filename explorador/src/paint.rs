//! Draws the whole window from the state in `app.rs`, in logical pixels, and
//! leaves in `hits` what can be clicked and where.

use crate::app::{Act, App, Cached, Many, Panel, Shown, has_picture, thumb_key};
use crate::batch::Mode;
use crate::gfx::{color, rect, th};
use crate::icons;
use crate::kit::{Align, Color, Kit, Rect, Weight, blend, inset, xywh};
use crate::model::{self, Entry, Grid, Kind, Local, Sort};
use crate::settings;
use crate::shell;
use crate::theme;
use std::path::Path;
use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Direct2D::ID2D1Bitmap1;
use windows::Win32::Graphics::DirectWrite::DWRITE_HIT_TEST_METRICS;
use windows::core::{PCWSTR, w};
use windows_numerics::Matrix3x2;

pub const FONT: PCWSTR = w!("Segoe UI Variable Text");
const MONO: PCWSTR = w!("Consolas");
pub const HEADER: f32 = 54.0;
const SIDE: f32 = 208.0;
const INFO: f32 = 296.0;
const GAP: f32 = 12.0;
const SHELF: f32 = 68.0;
const ROW: f32 = 40.0;
/// Below this width the details panel makes room for the files.
const INFO_MIN: f32 = 980.0;

// Folder drawn in a 132×104 box, as in the approved design.
const FOLDER_BACK: &str =
    "M8 22a9 9 0 0 1 9-9h30c4 0 6 2 8 5l3 5h57a9 9 0 0 1 9 9v58a9 9 0 0 1-9 9H17a9 9 0 0 1-9-9Z";
const FOLDER_FRONT: &str =
    "M8 46a8 8 0 0 1 8-8h100a8 8 0 0 1 8 8v44a9 9 0 0 1-9 9H17a9 9 0 0 1-9-9Z";
const FOLDER_LINE: &str = "M8 42h116";
const HILLS: &str = "M64 40l16-12 14 10 16-14v35a5 5 0 0 1-5 5H69a5 5 0 0 1-5-5Z";
const WAVE: &str =
    "M28 56v0.1M38 46v20M48 36v40M58 50v12M68 30v52M78 44v24M88 38v36M98 50v12M106 56v0.1";
const LINES: &str = "M28 34h64M28 50h76M28 66h56M28 82h70";

fn card() -> Color {
    if theme::get().light {
        color(1.0, 1.0, 1.0, 1.0)
    } else {
        th::surface2(1.0)
    }
}

fn tint(k: f32) -> Color {
    blend(card(), th::accent(1.0), k)
}

fn at(x: f32, y: f32) -> Matrix3x2 {
    Matrix3x2::translation(x, y)
}

fn scaled(k: f32, x: f32, y: f32) -> Matrix3x2 {
    Matrix3x2 {
        M11: k,
        M12: 0.0,
        M21: 0.0,
        M22: k,
        M31: x,
        M32: y,
    }
}

/// Rotation (degrees) around a point.
fn turned(deg: f32, x: f32, y: f32) -> Matrix3x2 {
    let (s, c) = deg.to_radians().sin_cos();
    Matrix3x2 {
        M11: c,
        M12: s,
        M21: -s,
        M22: c,
        M31: x - x * c + y * s,
        M32: y - x * s - y * c,
    }
}

pub fn folder_color(i: usize) -> Color {
    let (r, g, b) = settings::rgb(model::COLORS[i].1);
    let c = color(r, g, b, 1.0);
    if theme::get().light {
        blend(c, color(0.2, 0.25, 0.35, 1.0), 0.12)
    } else {
        c
    }
}

fn kind_icon(k: Kind) -> &'static str {
    match k {
        Kind::Folder => icons::FOLDER,
        Kind::Image => icons::IMAGE,
        Kind::Video => icons::VIDEO,
        Kind::Audio => icons::AUDIO,
        Kind::Text | Kind::Pdf => icons::DOC,
        Kind::Archive => icons::ZIP,
        Kind::App => icons::APP,
        Kind::Other => icons::FILE,
    }
}

/// A folder in a 132×104 box at the origin.
fn folder(
    k: &Kit,
    style: &str,
    c: Color,
    symbol: &'static str,
    count: usize,
    pics: &[ID2D1Bitmap1],
) {
    let dark = blend(c, color(0.04, 0.06, 0.125, 1.0), 0.42);
    let ink = color(0.071, 0.078, 0.102, 1.0);
    let mut mark = ink;
    match style {
        "cristal" => {
            k.fill_shape(FOLDER_BACK, Color { a: 0.16, ..c });
            k.stroke_shape(FOLDER_BACK, 2.0, c);
            k.stroke_shape(FOLDER_LINE, 2.0, Color { a: 0.6, ..c });
            mark = if theme::get().light {
                blend(c, ink, 0.5)
            } else {
                c
            };
        }
        "cajon" => {
            k.fill(xywh(8.0, 10.0, 116.0, 89.0), 14.0, dark);
            k.fill(xywh(14.0, 26.0, 104.0, 67.0), 9.0, c);
            k.fill(xywh(50.0, 80.0, 32.0, 5.0), 2.5, dark);
        }
        _ => {
            k.fill_shape(FOLDER_BACK, dark);
            let paper = blend(c, color(1.0, 1.0, 1.0, 1.0), 0.72);
            let sketch = blend(c, color(1.0, 1.0, 1.0, 1.0), 0.3);
            if count > 0 {
                k.with(turned(-7.0, 48.0, 40.0), || {
                    let r = xywh(24.0, 14.0, 46.0, 50.0);
                    match pics.get(1) {
                        Some(b) => k.image(b, r, 5.0, true),
                        None => {
                            k.fill(r, 5.0, paper);
                            k.line((31.0, 23.0), (60.0, 23.0), 2.5, sketch);
                            k.line((31.0, 30.0), (53.0, 30.0), 2.5, sketch);
                        }
                    }
                });
            }
            if count > 1 || !pics.is_empty() {
                k.with(turned(5.0, 86.0, 40.0), || {
                    let r = xywh(64.0, 10.0, 46.0, 54.0);
                    match pics.first() {
                        Some(b) => k.image(b, r, 5.0, true),
                        None => {
                            k.fill(r, 5.0, blend(paper, sketch, 0.35));
                            k.fill_shape(HILLS, sketch);
                        }
                    }
                });
            }
            k.fill_shape(FOLDER_FRONT, c);
        }
    }
    // The drawer has its handle below the symbol.
    let y = if style == "cajon" { 43.0 } else { 53.0 };
    k.with(scaled(1.25, 51.0, y), || k.stroke_shape(symbol, 1.8, mark));
}

fn play(k: &Kit, x: f32, y: f32, r: f32) {
    k.circle(x, y, r, color(0.04, 0.05, 0.07, 0.78));
    k.with(
        scaled(r / 15.0, x - 12.0 * r / 15.0, y - 12.0 * r / 15.0),
        || k.fill_shape(icons::PLAY, color(1.0, 1.0, 1.0, 1.0)),
    );
}

impl App {
    /// Scale of the grid's pictures (1 = as in the design).
    fn zoom_level(&self) -> f32 {
        self.set.iconos as f32 / 100.0
    }

    fn hot(&self, a: &Act) -> bool {
        self.hover.as_ref() == Some(a)
    }

    fn hit_area(&mut self, r: Rect, a: Act) {
        self.hits.push((r, a));
    }

    /// Button with text; `strong` uses the accent.
    fn button(&mut self, r: Rect, label: &str, strong: bool, a: Act) {
        let k = self.kit.clone();
        let (bg, fg) = if strong {
            (th::accent(1.0), th::on_accent(1.0))
        } else {
            (th::ink(0.08), th::text(1.0))
        };
        k.fill(r, 11.0, bg);
        if self.hot(&a) {
            k.fill(r, 11.0, th::ink(0.10));
        }
        k.text(label, 14.0, Weight::Bold, Align::Center, r, fg);
        self.hit_area(r, a);
    }

    fn icon_button(&mut self, r: Rect, icon: &'static str, size: f32, on: bool, a: Act) {
        let k = self.kit.clone();
        if self.hot(&a) && on {
            k.fill(r, 10.0, th::ink(0.10));
        }
        k.icon(
            icon,
            r,
            size,
            if on { th::text(1.0) } else { th::faint(0.7) },
        );
        self.hit_area(r, a);
    }

    /// The line and the knob of a slider, at `part` (0 to 1) of its way.
    fn slider(&self, track: Rect, part: f32, a: Act) {
        let k = &self.kit;
        let knob = track.left + (track.right - track.left) * part.clamp(0.0, 1.0);
        k.fill(track, 2.0, th::ink(0.16));
        let done = rect(track.left, track.top, knob, track.bottom);
        k.fill(done, 2.0, th::accent(1.0));
        let grown = if self.hot(&a) { 1.0 } else { 0.0 };
        // The big sliders have a big knob.
        let size = if a == Act::IconSize { 9.0 } else { 7.0 };
        let y = (track.top + track.bottom) / 2.0;
        k.circle(knob, y, size + grown, th::accent(1.0));
    }

    fn pill(&mut self, r: Rect, label: &str, dot: Option<Color>, on: bool, a: Act) {
        let k = self.kit.clone();
        k.fill(r, 10.0, if on { tint(0.24) } else { th::ink(0.06) });
        if self.hot(&a) {
            k.fill(r, 10.0, th::ink(0.06));
        }
        if on {
            k.stroke(r, 10.0, 1.5, th::accent(1.0));
        }
        let mut t = rect(r.left + 12.0, r.top, r.right - 8.0, r.bottom);
        if let Some(c) = dot {
            k.circle(r.left + 18.0, (r.top + r.bottom) / 2.0, 7.0, c);
            t.left += 22.0;
        }
        k.text(label, 13.0, Weight::Medium, Align::Left, t, th::text(1.0));
        self.hit_area(r, a);
    }

    /// Asks for the thumbnail if it is not there yet.
    fn thumb(&mut self, e: &Entry, px: u32) -> Option<ID2D1Bitmap1> {
        let key = thumb_key(e, px);
        let frame = self.frame;
        if let Some((c, f)) = self.thumbs.get_mut(&key) {
            *f = frame;
            return match c {
                Cached::Ready(b) => b.clone(),
                Cached::Waiting => None,
            };
        }
        self.thumbs.insert(key.clone(), (Cached::Waiting, frame));
        self.pool.thumb(key, e.kind);
        None
    }

    fn peek(&mut self, e: &Entry) -> (Option<usize>, Vec<ID2D1Bitmap1>) {
        let key = thumb_key(e, 96);
        let frame = self.frame;
        if let Some((c, f)) = self.peeks.get_mut(&key) {
            *f = frame;
            return match c {
                Cached::Ready(p) => (Some(p.count), p.pictures.clone()),
                Cached::Waiting => (None, Vec::new()),
            };
        }
        self.peeks.insert(key.clone(), (Cached::Waiting, frame));
        self.pool.peek(key);
        (None, Vec::new())
    }

    /// Forgets the oldest pictures when there are many.
    fn trim(&mut self) {
        if self.thumbs.len() > 400 {
            let mut v: Vec<u64> = self.thumbs.values().map(|t| t.1).collect();
            v.sort_unstable();
            let old = v[v.len() - 250];
            let now = self.frame;
            self.thumbs.retain(|_, t| t.1 >= old || t.1 == now);
        }
        if self.peeks.len() > 300 {
            let now = self.frame;
            self.peeks.retain(|_, t| t.1 == now);
        }
    }

    /// Draws everything. Returns whether an animation needs another frame.
    pub fn paint(&mut self) -> bool {
        self.frame += 1;
        self.hits.clear();
        let k = self.kit.clone();
        let (w, h) = self.size;
        k.fill(rect(0.0, 0.0, w, h), 0.0, th::surface(1.0));
        let now = shell::now();
        if self.day != now.day {
            // "Hoy" is "Ayer" since midnight.
            self.arrange(0);
            self.arrange(1);
        }
        self.header(w);
        self.sidebar(h);

        let area = rect(SIDE + 2.0 * GAP - 4.0, HEADER, w - GAP, h - GAP);
        if self.set.dos_carpetas {
            let bottom = area.bottom - SHELF - GAP;
            let half = (area.right - area.left - GAP) / 2.0;
            for i in 0..2 {
                let x = area.left + i as f32 * (half + GAP);
                self.pane_card(i, rect(x, area.top, x + half, bottom), 0.0, &now);
            }
            self.shelf(rect(area.left, bottom + GAP, area.right, area.bottom));
        } else {
            let mut c = area;
            if w >= INFO_MIN {
                c.right -= INFO + GAP;
                self.info(rect(c.right + GAP, area.top, area.right, area.bottom), &now);
            }
            self.pane_card(0, c, SHELF + GAP, &now);
            self.shelf(rect(
                c.left + GAP,
                c.bottom - GAP - SHELF,
                c.right - GAP,
                c.bottom - GAP,
            ));
        }
        self.drop_outline();
        self.panels(w, h);
        let moving = self.quick_view(w, h);
        self.toast_view(w, h);
        self.trim();
        moving
    }

    // ---------- Header ----------

    fn header(&mut self, w: f32) {
        let k = self.kit.clone();
        let y = 9.0;
        let (back, fwd) = (self.can_back(), self.can_forward());
        self.icon_button(
            xywh(14.0, y, 36.0, 36.0),
            icons::BACK,
            18.0,
            back,
            Act::Back,
        );
        self.icon_button(
            xywh(52.0, y, 36.0, 36.0),
            icons::FORWARD,
            18.0,
            fwd,
            Act::Forward,
        );
        // From the right: window buttons, look, views, search.
        let mut x = w - 12.0;
        let max = if self.maximized {
            icons::RESTORE
        } else {
            icons::MAX
        };
        for (i, a) in [
            (icons::CLOSE, Act::Close),
            (max, Act::Maximize),
            (icons::MIN, Act::Minimize),
        ] {
            x -= 34.0;
            self.icon_button(xywh(x, 10.0, 34.0, 34.0), i, 14.0, true, a);
            x -= 2.0;
        }
        x -= 6.0 + 82.0;
        let r = xywh(x, y, 82.0, 36.0);
        let open = matches!(self.panel, Panel::Look);
        k.fill(r, 10.0, if open { tint(0.24) } else { th::ink(0.06) });
        if self.hot(&Act::LookMenu) {
            k.fill(r, 10.0, th::ink(0.06));
        }
        k.text(
            "Ajustes",
            14.0,
            Weight::Medium,
            Align::Center,
            r,
            th::text(1.0),
        );
        self.hit_area(r, Act::LookMenu);
        x -= 10.0 + 118.0;
        k.fill(xywh(x, y, 118.0, 36.0), 11.0, card());
        let dual = self.set.dos_carpetas;
        for (i, (icon, id)) in [
            (icons::GRID, "cuadricula"),
            (icons::LIST, "lista"),
            (icons::DUAL, "dos"),
        ]
        .into_iter()
        .enumerate()
        {
            let r = xywh(x + 3.0 + i as f32 * 38.0, y + 3.0, 36.0, 30.0);
            let on = if id == "dos" {
                dual
            } else {
                self.set.vista == id
            };
            let a = Act::View(id);
            if on {
                k.fill(r, 8.0, th::accent(1.0));
            } else if self.hot(&a) {
                k.fill(r, 8.0, th::ink(0.10));
            }
            k.icon(
                icon,
                r,
                18.0,
                if on {
                    th::on_accent(1.0)
                } else {
                    th::text(1.0)
                },
            );
            self.hit_area(r, a);
        }
        let sw = match w {
            w if w < 780.0 => 112.0,
            w if w < 960.0 => 160.0,
            _ => 230.0,
        };
        x -= 10.0 + sw;
        self.search(xywh(x, y, sw, 36.0));
        x -= 40.0;
        let a = Act::TabNew(self.active);
        self.icon_button(xywh(x, y, 36.0, 36.0), icons::ADD, 16.0, true, a);
        self.crumbs(98.0, x - 6.0, y);
    }

    fn search(&mut self, r: Rect) {
        let k = self.kit.clone();
        let q = self.panes[self.active].query.clone();
        k.fill(r, 10.0, card());
        if self.search_focus {
            k.stroke(r, 10.0, 1.5, th::accent(1.0));
        }
        k.icon(
            icons::SEARCH,
            xywh(r.left + 10.0, r.top, 16.0, 36.0),
            16.0,
            th::soft(1.0),
        );
        self.hit_area(r, Act::Search);
        let t = rect(r.left + 35.0, r.top, r.right - 30.0, r.bottom);
        if q.is_empty() && !self.search_focus {
            k.text(
                "Buscar aquí",
                14.0,
                Weight::Normal,
                Align::Left,
                t,
                th::soft(1.0),
            );
        } else {
            self.edit_text(&q, t, self.search_focus);
        }
        if !q.is_empty() {
            let x = xywh(r.right - 30.0, r.top + 5.0, 26.0, 26.0);
            self.icon_button(x, icons::CLOSE, 12.0, true, Act::ClearSearch);
        }
    }

    /// Text of a field with its selection and caret, scrolled to the caret.
    fn edit_text(&self, f: &crate::field::Field, r: Rect, focus: bool) {
        let k = &self.kit;
        let caret = self.caret_x(f);
        let shift = (caret - (r.right - r.left) + 2.0).max(0.0);
        k.clip(r, || {
            let x = r.left - shift;
            let mid = (r.top + r.bottom) / 2.0;
            if focus && !f.range().is_empty() {
                let edge = |i: usize| {
                    let mut g = f.clone();
                    g.place(i, false);
                    x + self.caret_x(&g)
                };
                let s = rect(
                    edge(f.range().start),
                    mid - 9.0,
                    edge(f.range().end),
                    mid + 9.0,
                );
                k.fill(s, 2.0, th::accent(0.4));
            }
            k.text(
                &f.text(),
                13.0,
                Weight::Normal,
                Align::Left,
                rect(x, r.top, x + 1.0e4, r.bottom),
                th::text(1.0),
            );
            if focus {
                k.fill(xywh(x + caret, mid - 9.0, 1.5, 18.0), 0.0, th::text(1.0));
            }
        });
    }

    fn crumbs(&mut self, x0: f32, x1: f32, y: f32) {
        let k = self.kit.clone();
        let all = model::crumbs(&self.panes[self.active].path);
        let last = all.len().saturating_sub(1);
        let width = |i: usize, s: &str| {
            let w = if i == last {
                Weight::Bold
            } else {
                Weight::Normal
            };
            (k.width(s, 14.0, w) + 28.0).min(220.0)
        };
        // The last ones that fit.
        let mut first = last;
        let mut total = all.last().map_or(0.0, |c| width(last, &c.0));
        while first > 0 {
            let more = width(first - 1, &all[first - 1].0) + 4.0;
            if total + more > x1 - x0 - 30.0 {
                break;
            }
            total += more;
            first -= 1;
        }
        let mut x = x0;
        if first > 0 {
            k.text(
                "…",
                14.0,
                Weight::Bold,
                Align::Center,
                xywh(x, y, 22.0, 36.0),
                th::soft(1.0),
            );
            x += 24.0;
        }
        for (i, (name, path)) in all.into_iter().enumerate().skip(first) {
            let w = width(i, &name).min(x1 - x);
            if w < 30.0 {
                break;
            }
            let r = xywh(x, y, w, 36.0);
            let a = Act::Crumb(path);
            k.fill(r, 10.0, if i == last { tint(0.2) } else { th::ink(0.05) });
            if self.hot(&a) {
                k.fill(r, 10.0, th::ink(0.07));
            }
            let (weight, c) = if i == last {
                (Weight::Bold, th::text(1.0))
            } else {
                (Weight::Normal, th::soft(1.0))
            };
            k.text(
                &name,
                14.0,
                weight,
                Align::Left,
                rect(x + 14.0, y, x + w - 8.0, y + 36.0),
                c,
            );
            self.hit_area(r, a);
            x += w + 4.0;
        }
    }

    // ---------- Sidebar ----------

    fn sidebar(&mut self, h: f32) {
        let k = self.kit.clone();
        let x = 12.0;
        let here = self.panes[self.active].path.clone();
        let mut drives = self.drives.clone();
        // If they do not all fit, what was just plugged in stays.
        while drives.len() > 6 {
            let i = drives.iter().rposition(|d| !d.eject);
            drives.remove(i.unwrap_or(drives.len() - 1));
        }
        let dh = if h < 620.0 { 32.0 } else { 46.0 };
        let mut y = h - GAP - dh * drives.len() as f32;
        let bottom = y - 8.0;
        for d in drives {
            let r = xywh(x, y, SIDE - 8.0, dh - 2.0);
            let a = Act::Place(d.path.clone());
            if self.hot(&a) {
                k.fill(r, 10.0, th::ink(0.06));
            }
            let mut name = d.path.to_string_lossy().trim_end_matches('\\').to_string();
            if !d.name.is_empty() && d.eject {
                name = format!("{name} {}", d.name);
            }
            let right = r.right - if d.eject { 40.0 } else { 12.0 };
            let line = rect(r.left + 12.0, y + 4.0, right, y + 24.0);
            let free = format!("{} libres", model::size_text(d.free));
            let mut t = line;
            t.right -= k.width(&free, 12.0, Weight::Normal) + 6.0;
            k.text(&name, 13.0, Weight::Bold, Align::Left, t, th::text(1.0));
            k.text(
                &free,
                12.0,
                Weight::Normal,
                Align::Right,
                line,
                th::soft(1.0),
            );
            if dh > 40.0 {
                let t = xywh(line.left, y + 29.0, line.right - line.left, 6.0);
                let used = 1.0 - d.free as f32 / d.total.max(1) as f32;
                k.fill(t, 3.0, th::ink(0.12));
                let full = xywh(
                    t.left,
                    t.top,
                    (t.right - t.left) * used.clamp(0.02, 1.0),
                    6.0,
                );
                k.fill(
                    full,
                    3.0,
                    if used > 0.93 {
                        th::bad(1.0)
                    } else {
                        th::accent(1.0)
                    },
                );
            }
            self.hit_area(r, a);
            if d.eject {
                let b = rect(r.right - 36.0, y + 1.0, r.right - 2.0, r.bottom - 1.0);
                self.icon_button(b, icons::EJECT, 16.0, true, Act::Eject(d.path));
            }
            y += dh;
        }

        let mut rows: Vec<(String, &'static str, Color, Act)> = self
            .places
            .iter()
            .map(|p| (p.0.to_string(), p.1, th::soft(1.0), Act::Place(p.2.clone())))
            .collect();
        let known = rows.len();
        for p in &self.set.fijadas {
            let (c, s) = self.folder_look(p);
            let icon = icons::symbol(s);
            let name = p.file_name().unwrap_or(p.as_os_str()).to_string_lossy();
            rows.push((
                name.into_owned(),
                if icon.is_empty() { icons::FOLDER } else { icon },
                folder_color(c),
                Act::Place(p.clone()),
            ));
        }
        rows.push((
            "Papelera".into(),
            icons::TRASH,
            th::soft(1.0),
            Act::RecycleBin,
        ));
        let step = ((bottom - HEADER - 12.0) / rows.len() as f32).clamp(26.0, 40.0);
        let mut y = HEADER + 4.0;
        for (i, (name, icon, c, a)) in rows.into_iter().enumerate() {
            if y + step > bottom {
                break;
            }
            if i == known && !self.set.fijadas.is_empty() {
                k.fill(
                    xywh(x + 12.0, y + 2.0, SIDE - 32.0, 1.0),
                    0.0,
                    th::ink(0.10),
                );
                y += 5.0;
            }
            let r = xywh(x, y, SIDE - 8.0, step - 2.0);
            let on = matches!(&a, Act::Place(p) if model::same_path(p, &here));
            if on {
                k.fill(r, 11.0, tint(0.2));
            }
            if self.hot(&a) {
                k.fill(r, 11.0, th::ink(0.06));
            }
            k.icon(
                icon,
                xywh(x + 10.0, y, 22.0, step - 2.0),
                18.0,
                if on { th::accent(1.0) } else { c },
            );
            k.text(
                &name,
                14.0,
                if on { Weight::Bold } else { Weight::Normal },
                Align::Left,
                rect(x + 42.0, y, r.right - 8.0, r.bottom),
                th::text(1.0),
            );
            self.hit_area(r, a);
            y += step;
        }
    }

    // ---------- Files ----------

    /// The tabs of a pane, when there are several.
    fn tab_strip(&mut self, i: usize, r: Rect) {
        let k = self.kit.clone();
        let v = self.panes[i].tab_paths();
        let front = self.panes[i].tab;
        let w = ((r.right - r.left - 34.0) / v.len() as f32).min(190.0);
        for (n, path) in v.iter().enumerate() {
            let b = xywh(r.left + n as f32 * w, r.top, w - 4.0, r.bottom - r.top);
            let (a, x) = (Act::Tab(i, n), Act::TabClose(i, n));
            let on = n == front;
            let hot = self.hot(&a) || self.hot(&x);
            k.fill(b, 9.0, if on { tint(0.2) } else { th::ink(0.05) });
            if hot {
                k.fill(b, 9.0, th::ink(0.06));
            }
            if on {
                let line = xywh(b.left + 12.0, b.bottom - 3.0, b.right - b.left - 24.0, 2.5);
                k.fill(line, 1.0, th::accent(1.0));
            }
            let close = w > 76.0 && (on || hot);
            let name = self.folder_name(path);
            let right = b.right - if close { 28.0 } else { 8.0 };
            let (weight, c) = if on {
                (Weight::Bold, th::text(1.0))
            } else {
                (Weight::Normal, th::soft(1.0))
            };
            let t = rect(b.left + 11.0, b.top, right, b.bottom);
            k.text(&name, 13.0, weight, Align::Left, t, c);
            self.hit_area(b, a);
            if close {
                let c = xywh(b.right - 27.0, b.top + 3.0, 24.0, 24.0);
                self.icon_button(c, icons::CLOSE, 11.0, true, x);
            }
        }
        let plus = xywh(r.left + v.len() as f32 * w, r.top, 30.0, r.bottom - r.top);
        self.icon_button(plus, icons::ADD, 14.0, true, Act::TabNew(i));
    }

    /// Its name, or the one of the sidebar.
    fn folder_name(&self, path: &Path) -> String {
        let place = self.places.iter().find(|p| model::same_path(&p.2, path));
        let last = || model::crumbs(path).pop().map(|c| c.0).unwrap_or_default();
        place.map_or_else(last, |p| p.0.to_string())
    }

    /// What the search or the sizes are doing, under the title. Says whether it
    /// is there.
    fn status(&mut self, i: usize, r: Rect, shown: &[Entry]) -> bool {
        let p = &self.panes[i];
        let (pills, text): (Vec<(&str, Act, bool)>, String) = if let Some(w) = &p.weigh {
            let total = w.of(&p.path);
            let mut parts = vec![format!(
                "En total {}",
                model::size_text(total.unwrap_or_default())
            )];
            if w.leash.is_some() {
                parts = vec!["Calculando…".into()];
                if let Some(t) = total {
                    parts.push(format!("{} hasta ahora", model::size_text(t)));
                }
            } else {
                let seen: u64 = shown.iter().map(|e| e.size).sum();
                let rest = total.unwrap_or(0).saturating_sub(seen);
                if rest > 0 {
                    parts.push(format!("{} en ocultos", model::size_text(rest)));
                }
                if w.unread > 0 {
                    let n = model::count_text(w.unread, "carpeta", "carpetas");
                    parts.push(format!("{n} sin permiso para mirar"));
                }
            }
            (
                vec![("Dejar de medir", Act::WeighEnd(i), false)],
                parts.join(" · "),
            )
        } else if !p.query.text().trim().is_empty() {
            let n = model::count_text(shown.len(), "encontrado", "encontrados");
            let text = match &p.hunt {
                Some(h) if h.leash.is_some() => format!("Buscando… {n}"),
                Some(h) if h.cut => format!("{n}. Hay más: escribe algo más del nombre"),
                None if p.everywhere => "Escribe al menos dos letras".into(),
                _ => n,
            };
            let all = p.everywhere;
            (
                vec![
                    (
                        "Esta carpeta y las de dentro",
                        Act::Everywhere(i, false),
                        !all,
                    ),
                    ("Todo el PC", Act::Everywhere(i, true), all),
                ],
                text,
            )
        } else if self.sort().0 == Sort::Size && shown.iter().any(Entry::is_dir) {
            let a = Act::Weigh(i);
            (
                vec![("Medir también las carpetas", a, false)],
                String::new(),
            )
        } else {
            return false;
        };
        let mut x = r.left;
        for (label, a, on) in pills {
            let w = self.kit.width(label, 13.0, Weight::Medium) + 24.0;
            self.pill(xywh(x, r.top, w, r.bottom - r.top), label, None, on, a);
            x += w + 6.0;
        }
        let t = rect(x + 8.0, r.top, r.right, r.bottom);
        let c = th::soft(1.0);
        self.kit
            .text(&text, 13.0, Weight::Normal, Align::Left, t, c);
        true
    }

    fn pane_card(&mut self, i: usize, r: Rect, foot: f32, now: &Local) {
        let k = self.kit.clone();
        k.fill(r, 16.0, card());
        if self.set.dos_carpetas && self.active == i {
            k.stroke(r, 16.0, 2.0, th::accent(0.8));
        }
        self.hit_area(r, Act::Blank(i));
        let mut r = r;
        if self.panes[i].tabs.len() > 1 {
            let t = rect(r.left + 14.0, r.top + 10.0, r.right - 12.0, r.top + 40.0);
            self.tab_strip(i, t);
            r.top += 32.0;
        }
        let shown = std::mem::take(&mut self.panes[i].shown);
        let name = self.folder_name(&self.panes[i].path);
        let dirs = shown.iter().filter(|e| e.is_dir()).count();
        let mut parts = Vec::new();
        if dirs > 0 {
            parts.push(model::count_text(dirs, "carpeta", "carpetas"));
        }
        if shown.len() > dirs {
            parts.push(model::count_text(shown.len() - dirs, "archivo", "archivos"));
        }
        let count = parts.join(", ");
        let mut cw = k.width(&count, 13.0, Weight::Normal);
        let full = k.width(&name, 24.0, Weight::Bold);
        // One button per order if they fit; if not, one that opens them.
        let (by, rev) = self.sort();
        let weighing = self.panes[i].weigh.is_some();
        let label = |s: Sort| match s == by && !weighing {
            true => format!("{} {}", s.label(), s.arrow(rev)),
            false => s.label().to_string(),
        };
        let mut orders: Vec<(String, Act, bool)> = Sort::ALL
            .iter()
            .map(|s| (label(s.0), Act::SortBy(s.0), s.0 == by && !weighing))
            .collect();
        let wide_of = |t: &str| k.width(t, 13.0, Weight::Medium) + 24.0;
        let sum = |v: &[(String, Act, bool)]| v.iter().map(|o| wide_of(&o.0) + 6.0).sum::<f32>();
        let room = r.right - r.left - 24.0 - 14.0 - 16.0;
        if sum(&orders) + full + cw + 16.0 > room {
            orders = vec![(format!("Orden: {}", label(by)), Act::SortMenu, false)];
        }
        let bw = sum(&orders);
        if bw + cw + full.min(140.0) + 16.0 > room {
            cw = 0.0;
        }
        let tw = full.min((room - bw - cw - 16.0).max(60.0));
        let mut x = r.right - 10.0 - bw;
        for (text, act, on) in orders {
            let w = wide_of(&text);
            self.pill(xywh(x, r.top + 19.0, w, 30.0), &text, None, on, act);
            x += w + 6.0;
        }
        k.text(
            &name,
            24.0,
            Weight::Bold,
            Align::Left,
            xywh(r.left + 24.0, r.top + 16.0, tw + 2.0, 34.0),
            th::text(1.0),
        );
        let count = if cw > 0.0 { &count[..] } else { "" };
        k.text(
            count,
            13.0,
            Weight::Normal,
            Align::Left,
            xywh(r.left + 38.0 + tw, r.top + 20.0, cw + 4.0, 30.0),
            th::soft(1.0),
        );

        let list = self.set.vista == "lista" || weighing;
        let mut view = rect(
            r.left + 16.0,
            r.top + 62.0,
            r.right - 16.0,
            r.bottom - foot - 6.0,
        );
        let strip = xywh(
            view.left + 8.0,
            view.top - 4.0,
            view.right - view.left - 16.0,
            30.0,
        );
        if self.status(i, strip, &shown) {
            view.top += 36.0;
        }
        let wide = view.right - view.left > 480.0;
        if list {
            self.columns(
                weighing,
                rect(view.left, view.top - 4.0, view.right, view.top + 22.0),
                wide,
            );
            view.top += 24.0;
        }
        let vw = view.right - view.left;
        let grid = if list {
            Grid::new(vw, vw, ROW)
        } else {
            {
                let z = self.zoom_level();
                // Names stay readable however small the pictures are.
                Grid::new(vw, (132.0 * z + 20.0).max(108.0), 104.0 * z + 60.0)
            }
        };
        let grid = grid.split(self.panes[i].sections.iter().map(|s| s.0));
        let n = shown.len();
        let vh = view.bottom - view.top;
        let p = &mut self.panes[i];
        p.view = view;
        p.grid = Some(grid.clone());
        p.content_h = grid.height(n) + 8.0;
        if let Some(j) = p.keep.take() {
            p.scroll = grid.pos(j).1;
        }
        p.scroll = p.scroll.clamp(0.0, (p.content_h - vh).max(0.0));
        let scroll = p.scroll;

        if n == 0 && !self.panes[i].loading {
            let text = match &self.panes[i].error {
                Some(e) => e.clone(),
                None if !self.panes[i].query.is_empty() => {
                    let p = &self.panes[i];
                    match &p.hunt {
                        Some(h) if h.leash.is_some() => "Buscando…".into(),
                        None => "Nada con ese nombre en esta carpeta.".into(),
                        _ if p.everywhere => "Nada con ese nombre en todo el PC.".into(),
                        _ => "Nada con ese nombre aquí ni en las carpetas de dentro.".into(),
                    }
                }
                None => "Esta carpeta está vacía.".into(),
            };
            k.text(
                &text,
                14.0,
                Weight::Normal,
                Align::Center,
                xywh(view.left, view.top + 80.0, vw, 30.0),
                th::soft(1.0),
            );
        }

        // Everything's size, to draw how much of it each one is.
        let whole = self.panes[i].weigh.as_ref().map(|w| {
            let seen: u64 = shown.iter().map(|e| e.size).sum();
            w.of(&self.panes[i].path).unwrap_or(0).max(seen)
        });
        let mut boxes = Vec::new();
        k.clip(view, || {
            for (s, (_, title)) in self.panes[i].sections.iter().enumerate() {
                let (from, y) = grid.heads[s];
                let y = view.top + y - scroll;
                if y + model::HEAD < view.top || y > view.bottom {
                    continue;
                }
                let to = grid.heads.get(s + 1).map_or(n, |h| h.0);
                let t = xywh(view.left + 10.0, y + 4.0, vw - 20.0, 26.0);
                k.text(title, 14.0, Weight::Bold, Align::Left, t, th::text(1.0));
                let x = t.left + k.width(title, 14.0, Weight::Bold) + 8.0;
                let many = (to - from).to_string();
                let c = rect(x, t.top, t.right, t.bottom);
                k.text(&many, 12.0, Weight::Normal, Align::Left, c, th::soft(1.0));
                let x = x + k.width(&many, 12.0, Weight::Normal) + 12.0;
                k.fill(rect(x, y + 17.0, t.right, y + 18.0), 0.0, th::ink(0.12));
            }
            for j in grid.visible(n, scroll, scroll + vh) {
                let (x, y) = grid.pos(j);
                let c = xywh(
                    view.left + x,
                    view.top + y - scroll,
                    grid.cell_w,
                    grid.cell_h,
                );
                let hot = self.hot(&Act::Item(i, j));
                let on = self.panes[i].sel.items.contains(&j);
                if list {
                    self.row(i, &shown[j], c, (on, hot, wide), whole, now);
                } else {
                    self.cell(i, &shown[j], c, on, hot, now);
                }
                boxes.push((
                    rect(
                        c.left,
                        c.top.max(view.top),
                        c.right,
                        c.bottom.min(view.bottom),
                    ),
                    Act::Item(i, j),
                ));
            }
            if let Some((p, x0, y0, x1, y1)) = self.band
                && p == i
            {
                let b = rect(
                    view.left + x0.min(x1),
                    view.top + y0.min(y1) - scroll,
                    view.left + x0.max(x1),
                    view.top + y0.max(y1) - scroll,
                );
                k.fill(b, 3.0, th::accent(0.16));
                k.stroke(b, 3.0, 1.0, th::accent(0.8));
            }
        });
        self.hits.append(&mut boxes);
        if let Some(rn) = self.rename.as_ref().filter(|r| r.pane == i) {
            let (f, path) = (rn.field.clone(), rn.path.clone());
            if let Some(j) = shown.iter().position(|e| e.path == path) {
                let (x, y) = grid.pos(j);
                let (x, y) = (view.left + x, view.top + y - scroll);
                let b = if list {
                    xywh(x + 38.0, y + 5.0, (vw * 0.52).max(200.0) - 44.0, 30.0)
                } else {
                    xywh(
                        x + 4.0,
                        y + 104.0 * self.zoom_level() + 13.0,
                        grid.cell_w - 8.0,
                        28.0,
                    )
                };
                self.rename_box = b;
                k.fill(b, 7.0, th::surface(1.0));
                k.stroke(b, 7.0, 1.5, th::accent(1.0));
                self.edit_text(&f, rect(b.left + 8.0, b.top, b.right - 8.0, b.bottom), true);
                self.hit_area(b, Act::RenameField);
            }
        }
        let total = self.panes[i].content_h;
        if total > vh {
            let th_ = (vh * vh / total).max(36.0);
            let y = view.top + (vh - th_) * scroll / (total - vh);
            let bar = xywh(r.right - 11.0, y, 6.0, th_);
            let a = Act::Scroll(i);
            k.fill(bar, 3.0, th::ink(if self.hot(&a) { 0.4 } else { 0.2 }));
            self.hit_area(rect(r.right - 15.0, y, r.right - 1.0, y + th_), a);
        }
        self.panes[i].shown = shown;
    }

    fn columns(&mut self, weighing: bool, r: Rect, wide: bool) {
        let k = self.kit.clone();
        let (by, rev) = self.sort();
        let w = r.right - r.left;
        let cols: &[(&str, Sort, f32, f32, Align)] = if wide {
            &[
                ("Nombre", Sort::Name, 0.0, 0.52, Align::Left),
                ("Modificado", Sort::Date, 0.52, 0.28, Align::Left),
                ("Tamaño", Sort::Size, 0.8, 0.2, Align::Right),
            ]
        } else {
            &[
                ("Nombre", Sort::Name, 0.0, 0.7, Align::Left),
                ("Tamaño", Sort::Size, 0.7, 0.3, Align::Right),
            ]
        };
        for &(name, s, x, cw, align) in cols {
            let c = xywh(r.left + x * w, r.top, cw * w, r.bottom - r.top);
            let a = Act::SortBy(s);
            let name = if weighing && s == Sort::Date {
                "Cuánto del total"
            } else {
                name
            };
            let label = match by == s && !weighing {
                true => format!("{name} {}", s.arrow(rev)),
                false => name.to_string(),
            };
            let hot = self.hot(&a) || (by == s && !weighing);
            k.text(
                &label,
                12.0,
                Weight::Medium,
                align,
                inset_x(c, 10.0),
                if hot { th::text(1.0) } else { th::soft(1.0) },
            );
            if !weighing {
                self.hit_area(c, a);
            }
        }
    }

    /// A line of the list; `whole` is the size of everything, when it is shown.
    fn row(
        &mut self,
        pane: usize,
        e: &Entry,
        r: Rect,
        (on, hot, wide): (bool, bool, bool),
        whole: Option<u64>,
        now: &Local,
    ) {
        let k = self.kit.clone();
        let b = rect(r.left, r.top + 1.0, r.right, r.bottom - 1.0);
        if on {
            k.fill(b, 9.0, tint(0.18));
            k.stroke(b, 9.0, 1.5, th::accent(0.9));
        } else if hot {
            k.fill(b, 9.0, th::ink(0.05));
        }
        let w = r.right - r.left;
        let (icon, c) = if e.is_dir() {
            let (c, s) = self.folder_look(&e.path);
            let s = icons::symbol(s);
            (
                if s.is_empty() { icons::FOLDER } else { s },
                folder_color(c),
            )
        } else {
            (kind_icon(e.kind), th::soft(1.0))
        };
        k.icon(icon, xywh(r.left + 10.0, r.top, 20.0, ROW), 20.0, c);
        let name_w = if wide { 0.52 } else { 0.7 } * w;
        let t = rect(r.left + 42.0, r.top, r.left + name_w - 8.0, r.bottom);
        k.text(&e.name, 14.0, Weight::Medium, Align::Left, t, th::text(1.0));
        if let Some(place) = self.place_of(pane, e) {
            let x = t.left + k.width(&e.name, 14.0, Weight::Medium) + 10.0;
            if t.right - x > 40.0 {
                let t = rect(x, t.top, t.right, t.bottom);
                let c = th::soft(1.0);
                k.text(&place, 12.0, Weight::Normal, Align::Left, t, c);
            }
        }
        if let Some(whole) = whole
            && wide
        {
            let part = e.size as f32 / whole.max(1) as f32;
            let x = r.left + 0.52 * w + 10.0;
            let bar = xywh(x, r.top + 16.0, 0.28 * w - 62.0, 8.0);
            k.fill(bar, 4.0, th::ink(0.10));
            if e.size > 0 {
                let long = ((bar.right - bar.left) * part).max(4.0);
                k.fill(xywh(x, bar.top, long, 8.0), 4.0, th::accent(1.0));
            }
            let t = xywh(bar.right + 8.0, r.top, 44.0, ROW);
            let text = match part * 100.0 {
                p if p < 1.0 && e.size > 0 => "<1 %".to_string(),
                p => format!("{p:.0} %"),
            };
            k.text(&text, 12.0, Weight::Normal, Align::Left, t, th::soft(1.0));
        } else if wide {
            let d = xywh(r.left + 0.52 * w + 10.0, r.top, 0.28 * w - 14.0, ROW);
            let date = shell::date_text(e.modified, now);
            k.text(&date, 13.0, Weight::Normal, Align::Left, d, th::soft(1.0));
        }
        if !e.is_dir() || whole.is_some() {
            let s = rect(r.left + 0.7 * w, r.top, r.right - 10.0, r.bottom);
            let sized = self.panes[pane].weigh.as_ref();
            let size = match sized.filter(|_| e.is_dir()).map(|w| w.of(&e.path)) {
                Some(None) => "…".into(),
                _ => model::size_text(e.size),
            };
            k.text(&size, 13.0, Weight::Normal, Align::Right, s, th::soft(1.0));
        }
    }

    fn cell(&mut self, pane: usize, e: &Entry, r: Rect, on: bool, hot: bool, now: &Local) {
        let k = self.kit.clone();
        let b = inset(r, 3.0);
        if on {
            k.fill(b, 14.0, tint(0.14));
            k.stroke(b, 14.0, 2.0, th::accent(1.0));
        } else if hot {
            k.fill(b, 14.0, th::ink(0.05));
        }
        let z = self.zoom_level();
        let x = (r.left + r.right) / 2.0 - 66.0 * z;
        let y = r.top + 11.0;
        let small = if e.is_dir() {
            let count = self.folder_art(e, x, y, z);
            count.map_or(String::new(), |n| match n {
                0 => "Vacía".into(),
                n => model::count_text(n, "elemento", "elementos"),
            })
        } else {
            let art = xywh(x + 8.0 * z, y + 13.0 * z, 116.0 * z, 86.0 * z);
            self.file_art(e, art, 10.0 * z.min(1.0), z);
            format!("{} · {}", e.kind.label(), model::size_text(e.size))
        };
        let small = if self.sort().0 == Sort::Date {
            shell::date_text(e.modified, now)
        } else {
            small
        };
        let place = self.place_of(pane, e);
        let far = place.is_some();
        let small = place.unwrap_or(small);
        let renaming = self
            .rename
            .as_ref()
            .is_some_and(|n| n.pane == pane && n.path == e.path);
        if renaming {
            return;
        }
        let size = if z < 0.85 { 13.0 } else { 14.0 };
        let y = y + 104.0 * z + 4.0;
        let (left, w) = (r.left + 8.0, r.right - r.left - 16.0);
        let (bold, c) = (Weight::Medium, th::text(1.0));
        // A long name takes the line of the details, which are in the panel too.
        // Where a result is matters more.
        if k.width(&e.name, size, bold) > w && !far {
            k.two_lines(&e.name, size, bold, xywh(left, y, w, 38.0), c);
        } else {
            k.text(
                &e.name,
                size,
                bold,
                Align::Center,
                xywh(left, y, w, 20.0),
                c,
            );
            let line = xywh(left, y + 19.0, w, 17.0);
            k.text(
                &small,
                12.0,
                Weight::Normal,
                Align::Center,
                line,
                th::soft(1.0),
            );
        }
    }

    /// Folder at a position and scale; gives how many things it holds.
    fn folder_art(&mut self, e: &Entry, x: f32, y: f32, zoom: f32) -> Option<usize> {
        let k = self.kit.clone();
        let (count, pics) = self.peek(e);
        let (c, s) = self.folder_look(&e.path);
        let (c, s) = (folder_color(c), icons::symbol(s));
        let style = &self.set.carpetas;
        k.with(scaled(zoom, x, y), || {
            folder(&k, style, c, s, count.unwrap_or(0), &pics)
        });
        count
    }

    /// Picture of a file, or a drawing of what it is.
    fn file_art(&mut self, e: &Entry, r: Rect, radius: f32, zoom: f32) {
        let k = self.kit.clone();
        let (w, h) = (r.right - r.left, r.bottom - r.top);
        let (cx, cy) = ((r.left + r.right) / 2.0, (r.top + r.bottom) / 2.0);
        k.fill(
            r,
            radius,
            tint(if theme::get().light { 0.16 } else { 0.12 }),
        );
        if has_picture(e.kind) {
            let want = w.max(h) * self.scale;
            let px = [128, 192, 256, 384, 512]
                .into_iter()
                .find(|&p| p as f32 >= want)
                .unwrap_or(768);
            if let Some(b) = self.thumb(e, px) {
                match e.kind {
                    Kind::Image | Kind::Video => k.image(&b, r, radius, true),
                    Kind::Pdf => k.image(&b, inset(r, 6.0), 3.0, false),
                    _ => {
                        let s = 52.0 * zoom;
                        k.image(&b, xywh(cx - s / 2.0, cy - s / 2.0, s, s), 0.0, false);
                    }
                }
                if e.kind == Kind::Video {
                    play(&k, cx, cy, 15.0 * zoom);
                }
                return;
            }
        }
        match e.kind {
            Kind::Audio | Kind::Text => {
                // Drawn in the same 116×86 box as the pictures.
                let z = (w / 116.0).min(h / 86.0);
                let art = if e.kind == Kind::Audio { WAVE } else { LINES };
                k.with(scaled(z, cx - 66.0 * z, cy - 57.0 * z), || {
                    k.stroke_shape(art, 4.0, th::accent(1.0))
                });
            }
            _ => {
                let s = 36.0 * zoom;
                k.icon(kind_icon(e.kind), r, s, th::accent(0.9));
            }
        }
    }

    // ---------- Shelf and details ----------

    fn shelf(&mut self, r: Rect) {
        let k = self.kit.clone();
        k.fill(r, 14.0, tint(0.1));
        k.stroke(r, 14.0, 1.0, tint(0.26));
        self.hit_area(r, Act::Shelf);
        let v = self.set.de_paso.clone();
        let mut right = r.right - 14.0;
        if !v.is_empty() {
            right -= 116.0;
            self.button(
                xywh(right, r.top + 14.0, 116.0, 40.0),
                "Mover aquí",
                true,
                Act::ShelfMove,
            );
            if r.right - r.left > 620.0 {
                right -= 8.0 + 120.0;
                self.button(
                    xywh(right, r.top + 14.0, 120.0, 40.0),
                    "Copiar aquí",
                    false,
                    Act::ShelfCopy,
                );
            }
        }
        let hint = if v.is_empty() {
            "Arrastra aquí lo que quieras llevar a otra carpeta".to_string()
        } else {
            model::count_text(v.len(), "elemento", "elementos")
        };
        let hw = k.width(&hint, 12.0, Weight::Normal).max(56.0) + 4.0;
        let x = r.left + 18.0;
        k.text(
            "De paso",
            13.0,
            Weight::Bold,
            Align::Left,
            xywh(x, r.top + 14.0, hw, 20.0),
            th::text(1.0),
        );
        k.text(
            &hint,
            12.0,
            Weight::Normal,
            Align::Left,
            xywh(x, r.top + 34.0, hw.min(r.right - x - 14.0), 18.0),
            th::soft(1.0),
        );
        let mut x = x + hw + 16.0;
        for (i, p) in v.iter().enumerate() {
            let name = p.file_name().unwrap_or_default().to_string_lossy();
            let w = k.width(&name, 13.0, Weight::Normal).min(150.0) + 68.0;
            let more = i + 1 < v.len();
            if x + w > right - if more { 46.0 } else { 8.0 } {
                let rest = format!("+{}", v.len() - i);
                let c = xywh(x, r.top + 14.0, 44.0, 40.0);
                k.text(&rest, 13.0, Weight::Bold, Align::Center, c, th::soft(1.0));
                break;
            }
            let c = xywh(x, r.top + 14.0, w, 40.0);
            k.fill(c, 11.0, th::ink(0.08));
            // Folders have no extension; the disk is not asked while drawing.
            let icon = kind_icon(if model::extension(&name).is_empty() {
                Kind::Folder
            } else {
                model::kind_of(&name)
            });
            k.icon(
                icon,
                xywh(x + 10.0, c.top, 18.0, 40.0),
                16.0,
                th::accent(1.0),
            );
            k.text(
                &name,
                13.0,
                Weight::Normal,
                Align::Left,
                rect(x + 34.0, c.top, c.right - 32.0, c.bottom),
                th::text(1.0),
            );
            let close = xywh(c.right - 32.0, c.top + 7.0, 26.0, 26.0);
            self.icon_button(close, icons::CLOSE, 11.0, true, Act::ShelfRemove(i));
            x += w + 8.0;
        }
    }

    fn info(&mut self, r: Rect, now: &Local) {
        let k = self.kit.clone();
        k.fill(r, 16.0, card());
        self.hit_area(r, Act::Inert);
        let sel = self.selected();
        let art = xywh(r.left + 14.0, r.top + 14.0, INFO - 28.0, 168.0);
        let mut y = art.bottom + 14.0;
        let (title, rows): (String, Vec<(&str, String)>) = match &sel[..] {
            [] => {
                k.fill(art, 12.0, tint(0.08));
                k.icon(icons::FOLDER, art, 48.0, th::faint(1.0));
                ("Nada seleccionado".into(), Vec::new())
            }
            [e] => {
                let mut rows = vec![("Tipo", e.kind.label().to_string())];
                if e.is_dir() {
                    k.fill(art, 12.0, tint(0.08));
                    let n = self.folder_art(e, art.left + 35.0, art.top + 3.0, 1.5);
                    if let Some(n) = n {
                        rows.push(("Contiene", model::count_text(n, "elemento", "elementos")));
                    }
                } else {
                    self.file_art(e, art, 12.0, 1.8);
                    if e.kind == Kind::Video {
                        self.hit_area(art, Act::PlayItem);
                    }
                    rows.push(("Tamaño", model::size_text(e.size)));
                }
                if e.is_dir() && e.size > 0 {
                    rows.push(("Tamaño", model::size_text(e.size)));
                }
                rows.push(("Modificado", shell::date_text(e.modified, now)));
                (e.name.clone(), rows)
            }
            v => {
                k.fill(art, 12.0, tint(0.12));
                k.text(
                    &v.len().to_string(),
                    56.0,
                    Weight::Bold,
                    Align::Center,
                    art,
                    th::accent(1.0),
                );
                let dirs = v.iter().filter(|e| e.is_dir()).count();
                let size = v.iter().map(|e| e.size).sum();
                let mut rows = Vec::new();
                if dirs > 0 {
                    rows.push(("Carpetas", dirs.to_string()));
                }
                if v.len() > dirs {
                    rows.push(("Archivos", (v.len() - dirs).to_string()));
                    rows.push(("Tamaño", model::size_text(size)));
                }
                (
                    model::count_text(v.len(), "elemento elegido", "elementos elegidos"),
                    rows,
                )
            }
        };
        // Long names wrap here, so they can be read whole.
        let t: Vec<u16> = title.encode_utf16().collect();
        let tw = art.right - art.left;
        if let Ok(l) = k.layout(&t, FONT, 16.0, tw) {
            let mut m = Default::default();
            let h = unsafe { l.GetMetrics(&mut m) }
                .map_or(22.0, |_| m.height)
                .min(88.0);
            unsafe {
                let _ = l.SetFontWeight(
                    windows::Win32::Graphics::DirectWrite::DWRITE_FONT_WEIGHT_SEMI_BOLD,
                    windows::Win32::Graphics::DirectWrite::DWRITE_TEXT_RANGE {
                        startPosition: 0,
                        length: t.len() as u32,
                    },
                );
            }
            k.clip(xywh(art.left, y, tw, h), || {
                k.draw_layout(&l, art.left, y, th::text(1.0))
            });
            y += h + 12.0;
        }
        for (name, value) in rows {
            let line = xywh(art.left, y, tw, 20.0);
            k.text(name, 13.0, Weight::Normal, Align::Left, line, th::soft(1.0));
            k.text(
                &value,
                13.0,
                Weight::Normal,
                Align::Right,
                line,
                th::text(1.0),
            );
            y += 28.0;
        }
        if !sel.is_empty() && y < r.bottom - 118.0 {
            let b = xywh(art.left, r.bottom - 102.0, tw, 40.0);
            self.button(b, "Dejar de paso", true, Act::ToShelf);
            let b = xywh(art.left, r.bottom - 54.0, tw, 40.0);
            self.button(b, "Vista rápida (Espacio)", false, Act::OpenQuick);
        }
    }

    /// Outline of the place where dragged files would land.
    fn drop_outline(&mut self) {
        let Some(a) = &self.drop_hint else { return };
        if let Some((r, _)) = self.hits.iter().find(|h| &h.1 == a) {
            self.kit.fill(*r, 14.0, th::accent(0.12));
            self.kit.stroke(*r, 14.0, 2.5, th::accent(1.0));
        }
    }

    // ---------- Panels ----------

    fn panels(&mut self, w: f32, h: f32) {
        let k = self.kit.clone();
        let bg = if theme::get().light {
            blend(th::surface(1.0), color(1.0, 1.0, 1.0, 1.0), 0.6)
        } else {
            blend(th::surface(1.0), color(0.165, 0.19, 0.25, 1.0), 0.45)
        };
        if matches!(self.panel, Panel::None) {
            return;
        }
        self.hit_area(rect(0.0, 0.0, w, h), Act::Dismiss);
        let base = |r: Rect| {
            k.shadow(r, 14.0);
            k.fill(r, 14.0, bg);
            k.stroke(r, 14.0, 1.0, th::ink(0.12));
        };
        match std::mem::replace(&mut self.panel, Panel::None) {
            Panel::None => {}
            Panel::Menu { items, x, y } => {
                let height = |m: &crate::app::MenuItem| if m.group { 41.0 } else { 32.0 };
                let mh = items.iter().map(height).sum::<f32>() + 12.0;
                let mw = 268.0;
                let r = xywh(
                    x.min(w - mw - 8.0).max(8.0),
                    y.min(h - mh - 8.0).max(8.0),
                    mw,
                    mh,
                );
                base(r);
                self.hit_area(r, Act::Inert);
                let mut y = r.top + 6.0;
                for (i, m) in items.iter().enumerate() {
                    if m.group {
                        k.fill(
                            xywh(r.left + 14.0, y + 4.0, mw - 28.0, 1.0),
                            0.0,
                            th::ink(0.12),
                        );
                        y += 9.0;
                    }
                    let b = xywh(r.left + 6.0, y, mw - 12.0, 32.0);
                    let a = Act::Menu(i);
                    if self.hot(&a) && m.enabled {
                        k.fill(b, 8.0, th::ink(0.10));
                    }
                    let c = if m.enabled {
                        th::text(1.0)
                    } else {
                        th::faint(1.0)
                    };
                    let mut t = rect(b.left + 12.0, y, b.right - 12.0, y + 32.0);
                    if m.checked {
                        let tick = xywh(b.right - 32.0, y, 20.0, 32.0);
                        k.icon(icons::CHECK, tick, 16.0, th::accent(1.0));
                    }
                    if !m.key.is_empty() {
                        k.text(m.key, 12.0, Weight::Normal, Align::Right, t, th::soft(1.0));
                        t.right -= 20.0;
                    }
                    k.text(m.label, 13.5, Weight::Normal, Align::Left, t, c);
                    self.hit_area(b, a);
                    y += 32.0;
                }
                self.panel = Panel::Menu { items, x, y: r.top };
            }
            Panel::Look => {
                let r = xywh((w - 18.0 - 412.0).max(8.0), 58.0, 412.0, 444.0);
                base(r);
                self.hit_area(r, Act::Inert);
                self.panel = Panel::Look;
                let x = r.left + 18.0;
                let head = |s: &str, y: f32| {
                    let t = xywh(x, y, 376.0, 20.0);
                    k.text(s, 13.0, Weight::Normal, Align::Left, t, th::soft(1.0));
                };
                let t = xywh(x, r.top + 14.0, 300.0, 22.0);
                k.text("Ajustes", 14.0, Weight::Bold, Align::Left, t, th::text(1.0));
                if !self.installed {
                    let b = xywh(r.right - 160.0, r.top + 10.0, 142.0, 30.0);
                    self.button(b, "Instalar la app", true, Act::Install);
                }
                let mut y = r.top + 46.0;
                head("Carpetas", y);
                y += 24.0;
                let mut px = x;
                for (id, label) in [
                    ("asoman", "Se asoman"),
                    ("cristal", "Cristal"),
                    ("cajon", "Cajón"),
                ] {
                    let on = self.set.carpetas == id;
                    self.pill(xywh(px, y, 120.0, 34.0), label, None, on, Act::Folders(id));
                    px += 128.0;
                }
                y += 48.0;
                head("Tamaño de los iconos", y);
                let t = xywh(x, y, 376.0, 20.0);
                let v = format!("{} %", self.set.iconos);
                k.text(&v, 13.0, Weight::Medium, Align::Right, t, th::text(1.0));
                y += 36.0;
                let track = xywh(x + 9.0, y - 2.0, 358.0, 4.0);
                self.size_track = track;
                let (min, max) = settings::ICONS;
                let part = (self.set.iconos.saturating_sub(min)) as f32 / (max - min) as f32;
                self.slider(track, part, Act::IconSize);
                self.hit_area(xywh(x, y - 14.0, 376.0, 28.0), Act::IconSize);
                y += 26.0;
                head("Tema", y);
                y += 24.0;
                px = x;
                for (id, label, pw) in [
                    ("sharkcustom", "Como SharkCustom", 148.0),
                    ("oscuro", "Oscuro", 106.0),
                    ("claro", "Claro", 106.0),
                ] {
                    let on = self.set.tema == id;
                    self.pill(xywh(px, y, pw, 34.0), label, None, on, Act::Theme(id));
                    px += pw + 8.0;
                }
                y += 48.0;
                head("Color", y);
                y += 24.0;
                px = x;
                for (id, label, pw) in [
                    ("sharkcustom", "Como SharkCustom", 180.0),
                    ("fondo", "Fondo", 188.0),
                    ("#7CC6FE", "Cielo", 88.0),
                    ("#B8A5FF", "Lila", 88.0),
                    ("#F2B36D", "Ámbar", 88.0),
                    ("#7FD8B0", "Menta", 88.0),
                ] {
                    if px + pw > r.right - 10.0 {
                        px = x;
                        y += 42.0;
                    }
                    let c = match settings::parse_hex(id) {
                        Some((r, g, b)) => Some(color(r, g, b, 1.0)),
                        None if id == "fondo" => {
                            theme::wallpaper().map(|(r, g, b)| color(r, g, b, 1.0))
                        }
                        None => None,
                    };
                    let label = if id == "fondo" {
                        "De tu fondo de pantalla"
                    } else {
                        label
                    };
                    let on = self.set.color == id;
                    self.pill(xywh(px, y, pw, 34.0), label, c, on, Act::Accent(id));
                    px += pw + 8.0;
                }
                y += 48.0;
                head("Abrir las carpetas y Win+E con", y);
                y += 24.0;
                let on = self.is_default;
                let b = xywh(x, y, 180.0, 34.0);
                self.pill(b, "Explorador de Windows", None, !on, Act::Default(false));
                let b = xywh(x + 188.0, y, 188.0, 34.0);
                self.pill(b, "SharkFiles", None, on, Act::Default(true));
            }
            Panel::FolderLook(path) => self.folder_look_panel(path, w, h, base),
            Panel::Install => self.install_panel(w, h, base),
            Panel::Many(m) => self.many_panel(m, w, h, base),
        }
    }

    /// The new names of several files, next to the ones they have.
    fn many_panel(&mut self, mut m: Box<Many>, w: f32, h: f32, base: impl Fn(Rect)) {
        let k = self.kit.clone();
        let (pw, ph) = ((w - 24.0).min(660.0), (h - 16.0).min(540.0));
        let r = xywh((w - pw) / 2.0, (h - ph) / 2.0, pw, ph);
        k.fill(rect(0.0, 0.0, w, h), 0.0, color(0.0, 0.0, 0.0, 0.35));
        base(r);
        self.hit_area(r, Act::Inert);
        let (x, right) = (r.left + 20.0, r.right - 20.0);
        let text = |s: &str, size, weight, align, r: Rect, c: Color| {
            k.text(s, size, weight, align, r, c);
        };
        let (soft, ink) = (th::soft(1.0), th::text(1.0));
        let title = format!("Cambiar el nombre de {} elementos", m.old.len());
        let t = rect(x, r.top + 14.0, right, r.top + 40.0);
        text(&title, 16.0, Weight::Bold, Align::Left, t, ink);
        let mut px = x;
        for (mode, label) in Mode::ALL {
            let pw = k.width(label, 13.0, Weight::Medium) + 24.0;
            let b = xywh(px, r.top + 50.0, pw, 34.0);
            self.pill(b, label, None, m.mode == mode, Act::ManyMode(mode));
            px += pw + 8.0;
        }
        let half = (right - x - 12.0) / 2.0;
        for (i, label) in m.mode.fields().into_iter().enumerate() {
            let x = x + i as f32 * (half + 12.0);
            let t = xywh(x, r.top + 94.0, half, 18.0);
            text(label, 12.0, Weight::Normal, Align::Left, t, soft);
            let b = xywh(x, r.top + 114.0, half, 34.0);
            m.boxes[i] = b;
            let on = m.focus == i;
            k.fill(b, 8.0, th::ink(0.06));
            let line = if on { th::accent(1.0) } else { th::ink(0.16) };
            k.stroke(b, 8.0, if on { 1.5 } else { 1.0 }, line);
            let t = rect(b.left + 8.0, b.top, b.right - 8.0, b.bottom);
            self.edit_text(&m.fields[i], t, on);
            self.hit_area(b, Act::ManyField(i));
        }
        // Only the ones that show are drawn.
        let view = rect(x, r.top + 160.0, right, r.bottom - 66.0);
        let vh = view.bottom - view.top;
        let total = m.old.len() as f32 * 28.0;
        m.scroll = m.scroll.min(total - vh).max(0.0);
        let first = (m.scroll / 28.0) as usize;
        k.fill(view, 10.0, th::ink(0.04));
        k.clip(view, || {
            for i in first..m.old.len().min(first + (vh / 28.0) as usize + 2) {
                let y = view.top + i as f32 * 28.0 - m.scroll;
                let mid = (view.left + view.right) / 2.0;
                let old = Many::name(&m.old[i]);
                let same = old == m.new[i];
                let t = rect(view.left + 10.0, y, mid - 18.0, y + 28.0);
                text(&old, 13.0, Weight::Normal, Align::Left, t, soft);
                let t = rect(mid - 16.0, y, mid + 8.0, y + 28.0);
                text("→", 13.0, Weight::Normal, Align::Center, t, soft);
                let mut t = rect(mid + 14.0, y, view.right - 14.0, y + 28.0);
                if let Some(bad) = m.bad[i] {
                    let bw = k.width(bad, 12.0, Weight::Bold) + 2.0;
                    let b = rect(t.right - bw, y, t.right, y + 28.0);
                    text(bad, 12.0, Weight::Bold, Align::Left, b, th::bad(1.0));
                    t.right -= bw + 8.0;
                }
                let (weight, c) = if same {
                    (Weight::Normal, soft)
                } else {
                    (Weight::Medium, ink)
                };
                text(&m.new[i], 13.0, weight, Align::Left, t, c);
            }
        });
        if total > vh {
            let bar = (vh * vh / total).max(24.0);
            let y = view.top + (vh - bar) * m.scroll / (total - vh);
            k.fill(xywh(view.right - 6.0, y, 4.0, bar), 2.0, th::ink(0.3));
        }
        let y = r.bottom - 54.0;
        let (n, wrong) = (m.changes(), m.bad.iter().flatten().count());
        let note = match (wrong, n) {
            (0, 0) => "Escribe arriba y mira cómo quedan".into(),
            (0, _) => "Se puede deshacer con Ctrl+Z".into(),
            _ => model::count_text(wrong, "nombre por arreglar", "nombres por arreglar"),
        };
        let t = rect(x, y, right - 300.0, y + 40.0);
        text(&note, 13.0, Weight::Normal, Align::Left, t, soft);
        let b = xywh(right - 180.0, y, 180.0, 40.0);
        let label = match n {
            0 => "Cambiar nombres".to_string(),
            n => format!("Cambiar {}", model::count_text(n, "nombre", "nombres")),
        };
        if m.ready() {
            self.button(b, &label, true, Act::ManyApply);
        } else {
            k.fill(b, 11.0, th::ink(0.05));
            let c = th::faint(1.0);
            text(&label, 14.0, Weight::Bold, Align::Center, b, c);
        }
        let b = xywh(right - 290.0, y, 100.0, 40.0);
        self.button(b, "Cancelar", false, Act::Dismiss);
        self.panel = Panel::Many(m);
    }

    fn install_panel(&mut self, w: f32, h: f32, base: impl Fn(Rect)) {
        let k = self.kit.clone();
        let (pw, ph) = (440.0, 330.0);
        let r = xywh((w - pw) / 2.0, ((h - ph) / 2.0).max(4.0), pw, ph);
        k.fill(rect(0.0, 0.0, w, h), 0.0, color(0.0, 0.0, 0.0, 0.35));
        base(r);
        self.hit_area(r, Act::Inert);
        let style = self.set.carpetas.clone();
        k.with(at(r.left + pw / 2.0 - 66.0, r.top + 18.0), || {
            folder(&k, &style, th::accent(1.0), icons::symbol(""), 2, &[])
        });
        let line = |s: &str, y: f32, size: f32, weight: Weight, c: Color| {
            let t = xywh(r.left + 20.0, r.top + y, pw - 40.0, 26.0);
            k.text(s, size, weight, Align::Center, t, c);
        };
        let (soft, normal) = (th::soft(1.0), Weight::Normal);
        line(
            "¿Instalar SharkFiles?",
            132.0,
            18.0,
            Weight::Bold,
            th::text(1.0),
        );
        line(
            "Estará en el menú Inicio, en tu cajón de apps",
            168.0,
            13.5,
            normal,
            soft,
        );
        line(
            "y en la búsqueda, como cualquier otra app.",
            188.0,
            13.5,
            normal,
            soft,
        );
        line(
            "Después puedes borrar el archivo que descargaste.",
            218.0,
            13.5,
            normal,
            soft,
        );
        let b = xywh(r.left + 20.0, r.bottom - 60.0, 194.0, 42.0);
        self.button(b, "Ahora no", false, Act::NotNow);
        let b = xywh(r.right - 214.0, r.bottom - 60.0, 194.0, 42.0);
        self.button(b, "Instalar", true, Act::Install);
        self.panel = Panel::Install;
    }

    fn folder_look_panel(&mut self, path: std::path::PathBuf, w: f32, h: f32, base: impl Fn(Rect)) {
        let k = self.kit.clone();
        let (pw, ph) = (452.0, 448.0);
        let r = xywh((w - pw) / 2.0, ((h - ph) / 2.0).max(4.0), pw, ph);
        k.fill(rect(0.0, 0.0, w, h), 0.0, color(0.0, 0.0, 0.0, 0.35));
        base(r);
        self.hit_area(r, Act::Inert);
        let (c, s) = self.folder_look(&path);
        let s = s.to_string();
        let name = file_name(&path);
        let style = self.set.carpetas.clone();
        k.with(at(r.left + pw / 2.0 - 66.0, r.top + 12.0), || {
            folder(&k, &style, folder_color(c), icons::symbol(&s), 2, &[])
        });
        k.text(
            &name,
            15.0,
            Weight::Bold,
            Align::Center,
            xywh(r.left + 20.0, r.top + 118.0, pw - 40.0, 24.0),
            th::text(1.0),
        );
        let x = r.left + 18.0;
        let mut y = r.top + 150.0;
        for (i, (label, _)) in model::COLORS.iter().enumerate() {
            let b = xywh(
                x + (i % 4) as f32 * 105.0,
                y + (i / 4) as f32 * 42.0,
                99.0,
                34.0,
            );
            self.pill(b, label, Some(folder_color(i)), i == c, Act::FolderColor(i));
        }
        y += 96.0;
        for (i, (id, label, icon)) in icons::SYMBOLS.iter().enumerate() {
            let b = xywh(
                x + (i % 7) as f32 * 60.0,
                y + (i / 7) as f32 * 62.0,
                54.0,
                56.0,
            );
            let a = Act::FolderSymbol(id);
            let on = *id == s;
            k.fill(b, 10.0, if on { tint(0.24) } else { th::ink(0.06) });
            if self.hot(&a) {
                k.fill(b, 10.0, th::ink(0.06));
            }
            if on {
                k.stroke(b, 10.0, 1.5, th::accent(1.0));
            }
            k.icon(
                icon,
                xywh(b.left, b.top + 6.0, 54.0, 26.0),
                22.0,
                th::text(1.0),
            );
            k.text(
                label,
                10.5,
                Weight::Normal,
                Align::Center,
                xywh(b.left + 1.0, b.top + 35.0, 52.0, 16.0),
                th::soft(1.0),
            );
            self.hit_area(b, a);
        }
        let b = xywh(r.right - 118.0, r.bottom - 54.0, 100.0, 40.0);
        self.button(b, "Listo", true, Act::Dismiss);
        self.panel = Panel::FolderLook(path);
    }

    // ---------- Quick view ----------

    fn quick_view(&mut self, w: f32, h: f32) -> bool {
        let Some(mut q) = self.quick.take() else {
            return false;
        };
        let k = self.kit.clone();
        let t = if self.test {
            1.0
        } else {
            (q.opened.elapsed().as_secs_f32() / 0.15).min(1.0)
        };
        let ease = 1.0 - (1.0 - t).powi(3);
        k.fill(
            rect(0.0, 0.0, w, h),
            0.0,
            color(0.02, 0.03, 0.05, 0.72 * ease),
        );
        self.hit_area(rect(0.0, 0.0, w, h), Act::Dismiss);

        const PAD: f32 = 18.0;
        const FOOT: f32 = 66.0;
        // The row of the player, over the name.
        let bar = if q.entry.kind.plays() { 50.0 } else { 0.0 };
        let (max_w, max_h) = (w - 80.0 - 2.0 * PAD, h - 48.0 - PAD - FOOT - bar);
        let now = shell::now();
        let mut detail = format!(
            "{} · {} · {}",
            q.entry.kind.label(),
            model::size_text(q.entry.size),
            shell::date_text(q.entry.modified, &now)
        );
        let video = q.media.as_ref().and_then(|m| m.size);
        let (mut cw, mut ch) = match &q.shown {
            Shown::Image(_, iw, ih) => {
                detail = format!("{iw} × {ih} · {detail}");
                model::fit(*iw as f32, *ih as f32, max_w, max_h, 2.0 / self.scale)
            }
            Shown::Text => {
                let tw = max_w.min(860.0);
                self.lay_out(&mut q, tw - 42.0);
                (tw, (q.text_h + 34.0).clamp(160.0f32.min(max_h), max_h))
            }
            Shown::Thumb(Some(b)) if matches!(q.entry.kind, Kind::Video | Kind::Pdf) => {
                let s = unsafe { b.GetSize() };
                model::fit(s.width, s.height, max_w, max_h, 1.5 / self.scale)
            }
            _ => (max_w.min(560.0), max_h.min(300.0)),
        };
        if let Some((vw, vh)) = video {
            detail = format!("{vw} × {vh} · {detail}");
            (cw, ch) = model::fit(vw as f32, vh as f32, max_w, max_h, 1.5 / self.scale);
        }
        let pw = cw.max(max_w.min(620.0)) + 2.0 * PAD;
        let ph = ch.max(120.0f32.min(max_h)) + PAD + FOOT + bar;
        let r = xywh((w - pw) / 2.0, (h - ph) / 2.0, pw, ph);
        self.hit_area(r, Act::Inert);
        let body = rect(
            r.left + PAD,
            r.top + PAD,
            r.right - PAD,
            r.bottom - FOOT - bar,
        );
        let (cx, cy) = (
            (body.left + body.right) / 2.0,
            (body.top + body.bottom) / 2.0,
        );
        let pic = xywh(cx - cw / 2.0, cy - ch / 2.0, cw, ch);

        let zoom = 0.95 + 0.05 * ease;
        let grow = scaled(zoom, w / 2.0 * (1.0 - zoom), h / 2.0 * (1.0 - zoom));
        k.fade(ease, || {
            k.with(grow, || {
                k.fill(r, 20.0, th::surface(1.0));
                k.stroke(r, 20.0, 1.0, th::ink(0.12));
                match &q.shown {
                    // The player puts it there: see below.
                    _ if video.is_some() => {}
                    Shown::Loading => {
                        if t >= 1.0 {
                            let l = "Abriendo…";
                            k.text(l, 14.0, Weight::Normal, Align::Center, body, th::soft(1.0));
                        }
                    }
                    Shown::Image(Some(b), ..) => k.image(b, pic, 8.0, false),
                    Shown::Text => {
                        k.fill(body, 12.0, card());
                        self.quick_text(&mut q, inset(body, 16.0));
                    }
                    Shown::Thumb(Some(b)) => {
                        if matches!(q.entry.kind, Kind::Video | Kind::Pdf) {
                            k.image(b, pic, 8.0, false);
                        } else {
                            let s = 128.0;
                            let i = xywh(cx - s / 2.0, cy - s / 2.0, s, s);
                            k.image(b, i, 0.0, false);
                        }
                    }
                    _ if q.entry.is_dir() => {
                        let z = (ch / 130.0).min(2.0);
                        let n = self.folder_art(&q.entry, cx - 66.0 * z, cy - 56.0 * z, z);
                        detail = match n {
                            Some(0) => "Carpeta vacía".into(),
                            Some(n) => {
                                format!(
                                    "Carpeta · {}",
                                    model::count_text(n, "elemento", "elementos")
                                )
                            }
                            None => "Carpeta".into(),
                        };
                    }
                    _ => {
                        let i = xywh(body.left, cy - 70.0, body.right - body.left, 90.0);
                        k.icon(kind_icon(q.entry.kind), i, 72.0, th::accent(1.0));
                        if !q.entry.kind.plays() {
                            let l = "Este tipo de archivo no tiene vista previa";
                            let i = xywh(body.left, cy + 34.0, body.right - body.left, 24.0);
                            k.text(l, 14.0, Weight::Normal, Align::Center, i, th::soft(1.0));
                        }
                    }
                }

                if bar > 0.0 {
                    let on = q.media.as_ref().is_some_and(|m| m.playing());
                    if q.entry.kind == Kind::Video {
                        if let (Some(_), Some(m)) = (video, &q.media) {
                            let px = |v: f32| (v * self.scale).round() as i32;
                            m.put_at(RECT {
                                left: px(pic.left),
                                top: px(pic.top),
                                right: px(pic.right),
                                bottom: px(pic.bottom),
                            });
                            k.hole(inset(pic, 0.5), 8.0);
                        }
                        // While it starts, neither the button nor the pause show.
                        if !on {
                            play(&k, cx, cy, 30.0);
                        }
                    }
                    self.hit_area(body, Act::Play);
                    let row = rect(body.left, body.bottom, body.right, body.bottom + bar);
                    self.player_row(q.media.as_ref(), on, row);
                }

                // Name, details and buttons.
                let y = r.bottom - FOOT + 13.0;
                let mut x = r.right - PAD;
                x -= 36.0;
                let b = xywh(x, y + 2.0, 36.0, 36.0);
                self.icon_button(b, icons::CLOSE, 14.0, true, Act::QuickClose);
                x -= 8.0 + 84.0;
                self.button(xywh(x, y, 84.0, 40.0), "Abrir", false, Act::QuickOpen);
                let zip = model::is_zip(&q.entry.name);
                let main = match &q.shown {
                    Shown::Text if zip => Some("Extraer"),
                    Shown::Image(..) => Some("Copiar imagen"),
                    Shown::Text if q.sel.0 != q.sel.1 => Some("Copiar selección"),
                    Shown::Text => Some("Copiar todo"),
                    _ => None,
                };
                if let Some(c) = main {
                    x -= 8.0 + 152.0;
                    let act = if zip {
                        Act::QuickExtract
                    } else {
                        Act::QuickCopy
                    };
                    self.button(xywh(x, y, 152.0, 40.0), c, true, act);
                }
                let line = rect(r.left + PAD + 2.0, y, x - 14.0, y + 22.0);
                k.text(
                    &q.entry.name,
                    15.0,
                    Weight::Bold,
                    Align::Left,
                    line,
                    th::text(1.0),
                );
                let line = rect(line.left, y + 21.0, line.right, y + 39.0);
                k.text(
                    &detail,
                    12.0,
                    Weight::Normal,
                    Align::Left,
                    line,
                    th::soft(1.0),
                );
            })
        });
        self.quick = Some(q);
        t < 1.0
    }

    /// Lays out the text for a width, once.
    fn lay_out(&self, q: &mut crate::app::Quick, w: f32) {
        if q.layout.as_ref().is_some_and(|l| (l.0 - w).abs() < 0.5) {
            return;
        }
        let prose = matches!(
            model::extension(&q.entry.name).as_str(),
            "txt" | "md" | "srt" | "vtt" | "rtf" | "zip"
        );
        let (font, size) = if prose { (FONT, 15.0) } else { (MONO, 14.0) };
        q.layout = self.kit.layout(&q.text, font, size, w).ok().map(|l| (w, l));
        let mut m = Default::default();
        q.text_h = q
            .layout
            .as_ref()
            .and_then(|l| unsafe { l.1.GetMetrics(&mut m) }.ok())
            .map_or(0.0, |_| m.height);
        if q.cut {
            q.text_h += 34.0;
        }
    }

    /// Play, position and volume.
    fn player_row(&mut self, m: Option<&crate::media::Media>, on: bool, r: Rect) {
        let k = self.kit.clone();
        let y = (r.top + r.bottom) / 2.0 + 4.0;
        let button = |x: f32| xywh(x, y - 18.0, 36.0, 36.0);
        let icon = if on { icons::PAUSE } else { icons::PLAY };
        self.icon_button(button(r.left), icon, 22.0, true, Act::Play);
        let (at, length) = (
            m.map_or(0.0, |m| m.position()),
            m.and_then(|m| m.length()).unwrap_or(0.0),
        );
        let time = |s: f64, x: f32, a: Align| {
            let t = xywh(x, y - 10.0, 54.0, 20.0);
            k.text(
                &model::time_text(s),
                12.5,
                Weight::Medium,
                a,
                t,
                th::soft(1.0),
            );
        };
        time(at, r.left + 38.0, Align::Right);
        let volume = xywh(r.right - 84.0, y - 2.0, 76.0, 4.0);
        let track = rect(r.left + 108.0, y - 2.0, volume.left - 108.0, y + 2.0);
        if length > 0.0 {
            time(length, track.right + 14.0, Align::Left);
        }
        let part = if length > 0.0 { at / length } else { 0.0 };
        self.slider(track, part as f32, Act::Seek);
        self.hit_area(grown(track), Act::Seek);
        self.seek_track = track;

        let quiet = self.muted || self.set.volumen == 0;
        let icon = if quiet { icons::MUTE } else { icons::SPEAKER };
        self.icon_button(button(volume.left - 46.0), icon, 20.0, true, Act::Mute);
        let part = if self.muted {
            0.0
        } else {
            self.set.volumen as f32 / 100.0
        };
        self.slider(volume, part, Act::Volume);
        self.hit_area(grown(volume), Act::Volume);
        self.volume_track = volume;
    }

    fn quick_text(&mut self, q: &mut crate::app::Quick, view: Rect) {
        let k = self.kit.clone();
        let w = view.right - view.left - 10.0;
        q.view = view;
        let vh = view.bottom - view.top;
        q.scroll = q.scroll.clamp(0.0, (q.text_h - vh).max(0.0));
        let (scroll, text_h) = (q.scroll, q.text_h);
        self.hit_area(inset(view, -12.0), Act::QuickText);
        let Some((_, l)) = &q.layout else { return };
        let (a, b) = (q.sel.0.min(q.sel.1), q.sel.0.max(q.sel.1));
        k.clip(view, || {
            for m in range_boxes(l, a, b - a) {
                let y = view.top + m.top - scroll;
                if y < view.bottom && y + m.height > view.top {
                    // Empty lines show a sliver, so the selection has no holes.
                    let mw = m.width.max(5.0);
                    k.fill(
                        xywh(view.left + m.left, y, mw, m.height),
                        0.0,
                        th::accent(0.38),
                    );
                }
            }
            k.draw_layout(l, view.left, view.top - scroll, th::text(1.0));
            if q.cut {
                let y = view.top + text_h - scroll - 26.0;
                let note = "Aquí se ve solo el principio. «Copiar todo» copia el archivo entero.";
                let r = xywh(view.left, y, w, 24.0);
                k.text(note, 12.0, Weight::Medium, Align::Left, r, th::accent(1.0));
            }
        });
        if text_h > vh {
            let bar = (vh * vh / text_h).max(30.0);
            let y = view.top + (vh - bar) * scroll / (text_h - vh);
            k.fill(xywh(view.right + 3.0, y, 5.0, bar), 2.5, th::ink(0.25));
        }
    }

    fn toast_view(&mut self, w: f32, h: f32) {
        let Some((text, error)) = &self.toast else {
            return;
        };
        let k = &self.kit;
        let tw = (k.width(text, 14.0, Weight::Medium) + 66.0).min(w - 40.0);
        let up = if self.quick.is_some() { 20.0 } else { 104.0 };
        let r = xywh((w - tw) / 2.0, h - up - 44.0, tw, 44.0);
        k.shadow(r, 14.0);
        k.fill(r, 14.0, blend(th::surface(1.0), th::ink(1.0), 0.1));
        let (icon, c) = if *error {
            (icons::CLOSE, th::bad(1.0))
        } else {
            (icons::CHECK, th::accent(1.0))
        };
        k.stroke(r, 14.0, 1.5, c);
        k.icon(icon, xywh(r.left + 14.0, r.top, 20.0, 44.0), 16.0, c);
        k.text(
            text,
            14.0,
            Weight::Medium,
            Align::Left,
            rect(r.left + 44.0, r.top, r.right - 14.0, r.bottom),
            th::text(1.0),
        );
    }
}

/// The area of a slider that takes the mouse.
fn grown(track: Rect) -> Rect {
    inset(track, -10.0)
}

fn inset_x(r: Rect, d: f32) -> Rect {
    rect(r.left + d, r.top, r.right - d, r.bottom)
}

fn file_name(p: &Path) -> String {
    p.file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned()
}

/// Boxes that cover a stretch of text, one per line.
fn range_boxes(
    l: &windows::Win32::Graphics::DirectWrite::IDWriteTextLayout,
    start: u32,
    len: u32,
) -> Vec<DWRITE_HIT_TEST_METRICS> {
    if len == 0 {
        return Vec::new();
    }
    unsafe {
        let mut n = 0;
        // The first call only says how many there are (it "fails" for lack of room).
        let _ = l.HitTestTextRange(start, len, 0.0, 0.0, None, &mut n);
        let mut v = vec![DWRITE_HIT_TEST_METRICS::default(); n as usize];
        match l.HitTestTextRange(start, len, 0.0, 0.0, Some(&mut v), &mut n) {
            Ok(()) => v,
            Err(_) => Vec::new(),
        }
    }
}
