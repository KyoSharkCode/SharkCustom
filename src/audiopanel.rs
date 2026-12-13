//! Panel beside the bar's speaker: volume slider, outputs, microphones and a button
//! to mute the microphone.

use crate::audio::{Device, Snapshot};
use crate::gfx::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::Graphics::Gdi::{MONITOR_DEFAULTTONEAREST, MonitorFromPoint};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::Result;

const W: f32 = 320.0;
const PAD: f32 = 14.0;
const TOP: f32 = 36.0;
const LABEL: f32 = 26.0;
const ROW: f32 = 36.0;
const GAP: f32 = 4.0;
/// Rows of an open list shown at once (the rest scroll with the wheel).
const MAX_ROWS: usize = 7;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Section {
    Output,
    Input,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Act {
    Mute,
    Slider,
    Output(String),
    Input(String),
    Mic,
    /// Open or close a section's device list.
    Expand(Section),
    /// Show or hide the devices the user hid.
    ShowHidden,
}

enum Item {
    Label(&'static str),
    /// The device in use, with an arrow to open the list.
    Current(String, bool),
    Device {
        name: String,
        act: Act,
        selected: bool,
        hidden: bool,
    },
    Empty,
    More(String),
    /// Arrows beside the section label when its list scrolls (more above, more below).
    Scroll(bool, bool),
}

pub struct AudioPanel {
    pub hwnd: HWND,
    surface: Option<Surface>,
    scale: f32,
    snap: Snapshot,
    hits: Vec<(D2D_RECT_F, Act)>,
    hover: Option<usize>,
    pub dragging: bool,
    left: i32,
    bottom: i32,
    open: Option<Section>,
    scroll: usize,
    max_rows: usize,
    show_hidden: bool,
    /// Device ids the user hid with a right click (`audio_ocultos.txt`).
    hidden: Vec<String>,
}

fn hidden_path() -> std::path::PathBuf {
    crate::config::data_dir().join("audio_ocultos.txt")
}

fn load_hidden() -> Vec<String> {
    std::fs::read_to_string(hidden_path())
        .unwrap_or_default()
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .map(String::from)
        .collect()
}

/// Segoe Fluent Icons / MDL2 glyph for a volume level.
pub fn volume_glyph(volume: Option<u32>, muted: bool) -> &'static str {
    match volume {
        None => "\u{E74F}",
        Some(_) if muted => "\u{E74F}",
        Some(0) => "\u{E992}",
        Some(v) if v < 34 => "\u{E993}",
        Some(v) if v < 67 => "\u{E994}",
        Some(_) => "\u{E995}",
    }
}

impl AudioPanel {
    pub fn new(hwnd: HWND) -> AudioPanel {
        AudioPanel {
            hwnd,
            surface: None,
            scale: 1.0,
            snap: Snapshot::default(),
            hits: Vec::new(),
            hover: None,
            dragging: false,
            left: 0,
            bottom: 0,
            open: None,
            scroll: 0,
            max_rows: MAX_ROWS,
            show_hidden: false,
            hidden: load_hidden(),
        }
    }

    fn px(&self, v: f32) -> f32 {
        (v * self.scale).round()
    }

    pub fn is_open(&self) -> bool {
        self.surface.is_some()
    }

    /// Devices listed for a section (hidden ones only when asked), and how many are hidden.
    fn devices(&self, section: Section) -> (Vec<&Device>, usize) {
        let list = match section {
            Section::Output => &self.snap.outputs,
            Section::Input => &self.snap.inputs,
        };
        let def = self.default_id(section);
        let is_hidden = |d: &Device| self.hidden.contains(&d.id) && def != Some(d.id.as_str());
        let count = list.iter().filter(|d| is_hidden(d)).count();
        let shown = list
            .iter()
            .filter(|d| self.show_hidden || !is_hidden(d))
            .collect();
        (shown, count)
    }

    fn default_id(&self, section: Section) -> Option<&str> {
        match section {
            Section::Output => self.snap.default_output.as_deref(),
            Section::Input => self.snap.default_input.as_deref(),
        }
    }

    fn default_name(&self, section: Section) -> Option<String> {
        let id = self.default_id(section)?;
        let list = match section {
            Section::Output => &self.snap.outputs,
            Section::Input => &self.snap.inputs,
        };
        list.iter().find(|d| d.id == id).map(|d| d.name.clone())
    }

    /// Items top to bottom with their y and height (in DIPs, before scaling).
    fn layout(&self) -> (Vec<(f32, f32, Item)>, f32) {
        let mut items = Vec::new();
        let mut y = PAD + TOP;
        for (section, label) in [(Section::Output, "SALIDA"), (Section::Input, "MICRÓFONO")] {
            items.push((y, LABEL, Item::Label(label)));
            y += LABEL;
            let open = self.open == Some(section);
            match self.default_name(section) {
                Some(name) => items.push((y, ROW, Item::Current(name, open))),
                None => items.push((y, ROW, Item::Empty)),
            }
            y += ROW + GAP;
            if !open {
                continue;
            }
            let (list, hidden) = self.devices(section);
            let visible = list.len().min(self.max_rows);
            let first = self.scroll.min(list.len() - visible);
            let def = self.default_id(section);
            if list.len() > visible {
                items.push((
                    y,
                    0.0,
                    Item::Scroll(first > 0, first + visible < list.len()),
                ));
            }
            for d in list.iter().skip(first).take(visible) {
                let act = match section {
                    Section::Output => Act::Output(d.id.clone()),
                    Section::Input => Act::Input(d.id.clone()),
                };
                let item = Item::Device {
                    name: d.name.clone(),
                    act,
                    selected: def == Some(d.id.as_str()),
                    hidden: self.hidden.contains(&d.id),
                };
                items.push((y, ROW, item));
                y += ROW + GAP;
            }
            if hidden > 0 {
                let text = if self.show_hidden {
                    "Esconder los ocultos".to_string()
                } else {
                    format!("Mostrar ocultos ({hidden})")
                };
                items.push((y, ROW - 8.0, Item::More(text)));
                y += ROW - 8.0 + GAP;
            }
        }
        y += 4.0;
        (items, y + ROW + PAD)
    }

    fn height(&self) -> f32 {
        self.layout().1
    }

    fn size(&self) -> (i32, i32) {
        (self.px(W) as i32, self.px(self.height()) as i32)
    }

    fn place(&self) {
        let (w, h) = self.size();
        unsafe {
            let _ = SetWindowPos(
                self.hwnd,
                Some(HWND_TOPMOST),
                self.left,
                self.bottom - h,
                w,
                h,
                SWP_NOACTIVATE,
            );
        }
    }

    /// Sizes the window and surface for the current content and redraws.
    fn relayout(&mut self, gfx: &Gfx) {
        self.place();
        let (w, h) = self.size();
        if let Some(s) = &mut self.surface {
            let _ = s.resize(w as u32, h as u32);
        }
        self.draw(gfx);
    }

    /// How many list rows fit between `bottom` and the top of the work area.
    fn fit_rows(&mut self) {
        let pt = POINT {
            x: self.left,
            y: self.bottom - 1,
        };
        let m = unsafe { MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST) };
        let (_, work) = crate::winutil::monitor_rects(m);
        let room = (self.bottom - work.top) as f32 / self.scale;
        // Everything but the open list: top, two sections, "show hidden", mic, padding.
        let fixed = PAD * 2.0 + TOP + 2.0 * (LABEL + ROW + GAP) + (ROW - 8.0 + GAP) + 4.0 + ROW;
        let rows = ((room - fixed - 8.0) / (ROW + GAP)).floor().max(2.0) as usize;
        self.max_rows = rows.min(MAX_ROWS);
    }

    pub fn open(&mut self, gfx: &Gfx, snap: Snapshot, left: i32, bottom: i32, scale: f32) {
        self.snap = snap;
        self.scale = scale;
        self.left = left;
        self.bottom = bottom;
        self.open = None;
        self.scroll = 0;
        self.show_hidden = false;
        self.fit_rows();
        self.place();
        let (w, h) = self.size();
        match gfx.surface(self.hwnd, w as u32, h as u32) {
            Ok(s) => self.surface = Some(s),
            Err(e) => {
                crate::log!("No pude crear el panel de audio: {e}");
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
        self.dragging = false;
    }

    /// New data from Windows while open.
    pub fn refresh(&mut self, gfx: &Gfx, snap: Snapshot) {
        if !self.is_open() || snap == self.snap {
            return;
        }
        self.snap = snap;
        self.relayout(gfx);
    }

    /// Only the volume changed (cheap path while dragging).
    pub fn set_level(&mut self, gfx: &Gfx, volume: Option<u32>, muted: bool) {
        if self.is_open() && (self.snap.volume, self.snap.muted) != (volume, muted) {
            self.snap.volume = volume;
            self.snap.muted = muted;
            self.draw(gfx);
        }
    }

    /// Opens or closes a section's list (only one open at a time).
    pub fn expand(&mut self, gfx: &Gfx, section: Section) {
        self.open = if self.open == Some(section) {
            None
        } else {
            Some(section)
        };
        self.scroll = 0;
        self.hover = None;
        self.relayout(gfx);
    }

    /// After choosing a device the list closes.
    pub fn collapse(&mut self, gfx: &Gfx) {
        if self.open.take().is_some() {
            self.hover = None;
            self.relayout(gfx);
        }
    }

    pub fn toggle_show_hidden(&mut self, gfx: &Gfx) {
        self.show_hidden = !self.show_hidden;
        self.scroll = 0;
        self.hover = None;
        self.relayout(gfx);
    }

    /// Right click on a device: hide it from the lists, or show it again.
    pub fn toggle_hidden(&mut self, gfx: &Gfx, id: &str) {
        if let Some(i) = self.hidden.iter().position(|h| h == id) {
            self.hidden.remove(i);
        } else {
            self.hidden.push(id.to_string());
        }
        let _ = std::fs::create_dir_all(crate::config::data_dir());
        if let Err(e) = std::fs::write(hidden_path(), self.hidden.join("\n")) {
            crate::log!("No pude guardar los dispositivos de audio ocultos: {e}");
        }
        self.hover = None;
        self.relayout(gfx);
    }

    /// Wheel over the open list scrolls it. Returns false if there is nothing to scroll.
    pub fn scroll_list(&mut self, gfx: &Gfx, down: bool) -> bool {
        let Some(section) = self.open else {
            return false;
        };
        let n = self.devices(section).0.len();
        if n <= self.max_rows {
            return false;
        }
        let max = n - self.max_rows;
        let next = if down {
            (self.scroll + 1).min(max)
        } else {
            self.scroll.saturating_sub(1)
        };
        if next != self.scroll {
            self.scroll = next;
            self.hover = None;
            self.draw(gfx);
        }
        true
    }

    /// True if a client y is on the volume row at the top.
    pub fn over_volume(&self, y: i32) -> bool {
        (y as f32) < self.px(PAD + TOP)
    }

    fn slider_rect(&self) -> D2D_RECT_F {
        let p = |v| self.px(v);
        rect(
            p(PAD + 34.0 + 12.0),
            p(PAD),
            p(W - PAD - 40.0),
            p(PAD + 34.0),
        )
    }

    /// Volume (0-100) for a client x on the slider.
    pub fn volume_at(&self, x: i32) -> u32 {
        let r = self.slider_rect();
        let t = ((x as f32 - r.left) / (r.right - r.left)).clamp(0.0, 1.0);
        (t * 100.0).round() as u32
    }

    pub fn act_at(&self, x: i32, y: i32) -> Option<Act> {
        let (x, y) = (x as f32, y as f32);
        self.hits
            .iter()
            .find(|(r, _)| x >= r.left && x < r.right && y >= r.top && y < r.bottom)
            .map(|h| h.1.clone())
    }

    pub fn hover(&mut self, gfx: &Gfx, x: i32, y: i32) {
        let (xf, yf) = (x as f32, y as f32);
        let h = self.hits.iter().position(|(r, a)| {
            *a != Act::Slider && xf >= r.left && xf < r.right && yf >= r.top && yf < r.bottom
        });
        if h != self.hover {
            self.hover = h;
            self.draw(gfx);
        }
    }

    fn draw(&mut self, gfx: &Gfx) {
        let (w, h) = self.size();
        let p = |v: f32| (v * self.scale).round();
        let (items, height) = self.layout();
        let mut hits = Vec::new();
        let mute_r = rect(p(PAD), p(PAD), p(PAD + 34.0), p(PAD + 34.0));
        hits.push((mute_r, Act::Mute));
        let slider = self.slider_rect();
        hits.push((
            rect(
                slider.left - p(6.0),
                slider.top,
                slider.right + p(6.0),
                slider.bottom,
            ),
            Act::Slider,
        ));
        let row_rect = |y: f32, h: f32| rect(p(PAD), p(y), p(W - PAD), p(y + h));
        let section_of = |label: &str| {
            if label == "SALIDA" {
                Section::Output
            } else {
                Section::Input
            }
        };
        let mut section = Section::Output;
        for (y, ih, item) in &items {
            match item {
                Item::Label(l) => section = section_of(l),
                Item::Current(..) => hits.push((row_rect(*y, *ih), Act::Expand(section))),
                Item::Device { act, .. } => hits.push((row_rect(*y, *ih), act.clone())),
                Item::More(_) => hits.push((row_rect(*y, *ih), Act::ShowHidden)),
                _ => {}
            }
        }
        let mic_r = row_rect(height - PAD - ROW, ROW);
        if self.snap.mic_muted.is_some() {
            hits.push((mic_r, Act::Mic));
        }
        self.hits = hits;
        let hits = &self.hits;
        let hover = self.hover.and_then(|i| hits.get(i)).map(|h| h.1.clone());
        let snap = &self.snap;
        let (wf, hf) = (w as f32, h as f32);
        let Some(s) = &self.surface else { return };
        let res = gfx.draw(s, |dc| {
            let paint = || -> Result<()> {
                let fg = gfx.brush(color(0.914, 0.922, 0.945, 1.0))?;
                let soft = gfx.brush(color(0.914, 0.922, 0.945, 0.7))?;
                let faint = gfx.brush(color(0.914, 0.922, 0.945, 0.45))?;
                let accent = gfx.brush(color(0.486, 0.776, 0.996, 1.0))?;
                let sel = gfx.brush(color(0.486, 0.776, 0.996, 0.14))?;
                let hov = gfx.brush(color(1.0, 1.0, 1.0, 0.07))?;
                let well = gfx.brush(color(1.0, 1.0, 1.0, 0.04))?;
                let text = gfx.text_format(p(13.0), DWRITE_FONT_WEIGHT_NORMAL)?;
                let small = gfx.text_format(p(12.0), DWRITE_FONT_WEIGHT_NORMAL)?;
                let label = gfx.text_format(p(11.0), DWRITE_FONT_WEIGHT_SEMI_BOLD)?;
                let icons = gfx.icon_format(p(15.0))?;
                let tiny_icons = gfx.icon_format(p(10.0))?;
                let num = gfx.text_format(p(13.0), DWRITE_FONT_WEIGHT_NORMAL)?;
                let ellipsis = |f: &IDWriteTextFormat| -> Result<()> {
                    unsafe {
                        f.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
                        let sign = gfx.dwrite.CreateEllipsisTrimmingSign(f)?;
                        let trim = DWRITE_TRIMMING {
                            granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
                            ..Default::default()
                        };
                        f.SetTrimming(&trim, &sign)
                    }
                };
                ellipsis(&text)?;
                unsafe {
                    num.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_TRAILING)?;
                }
                let txt = |s: &str| s.encode_utf16().collect::<Vec<u16>>();
                let is_hover = |a: &Act| hover.as_ref() == Some(a);
                let panel = rect(0.5, 0.5, wf - 0.5, hf - 0.5);
                let draw = |s: &str,
                            f: &IDWriteTextFormat,
                            r: D2D_RECT_F,
                            b: &ID2D1SolidColorBrush| unsafe {
                    dc.DrawText(
                        &txt(s),
                        f,
                        &r,
                        b,
                        D2D1_DRAW_TEXT_OPTIONS_CLIP,
                        DWRITE_MEASURING_MODE_NATURAL,
                    );
                };
                unsafe {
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
                    // Mute button + slider + number.
                    dc.FillRoundedRectangle(
                        &rrect(mute_r, p(10.0)),
                        if is_hover(&Act::Mute) { &hov } else { &well },
                    );
                    draw(volume_glyph(snap.volume, snap.muted), &icons, mute_r, &fg);
                    let cy = (slider.top + slider.bottom) / 2.0;
                    let track = rect(slider.left, cy - p(2.0), slider.right, cy + p(2.0));
                    dc.FillRoundedRectangle(
                        &rrect(track, p(2.0)),
                        &gfx.brush(color(1.0, 1.0, 1.0, 0.14))?,
                    );
                    let v = snap.volume.unwrap_or(0) as f32 / 100.0;
                    let kx = slider.left + (slider.right - slider.left) * v;
                    let fill = rect(slider.left, cy - p(2.0), kx, cy + p(2.0));
                    let on = if snap.muted { &soft } else { &accent };
                    dc.FillRoundedRectangle(&rrect(fill, p(2.0)), on);
                    dc.FillEllipse(
                        &D2D1_ELLIPSE {
                            point: windows_numerics::Vector2 { X: kx, Y: cy },
                            radiusX: p(7.0),
                            radiusY: p(7.0),
                        },
                        &fg,
                    );
                    let n = snap
                        .volume
                        .map(|v| v.to_string())
                        .unwrap_or_else(|| "–".into());
                    draw(
                        &n,
                        &num,
                        rect(
                            slider.right + p(6.0),
                            slider.top,
                            wf - p(PAD),
                            slider.bottom,
                        ),
                        &soft,
                    );
                    let mut section = Section::Output;
                    for (y, ih, item) in &items {
                        let r = row_rect(*y, *ih);
                        match item {
                            Item::Label(l) => {
                                section = section_of(l);
                                draw(
                                    l,
                                    &label,
                                    rect(r.left + p(2.0), r.top + p(6.0), r.right, r.bottom),
                                    &accent,
                                );
                            }
                            Item::Current(name, open) => {
                                let bg = if is_hover(&Act::Expand(section)) {
                                    &hov
                                } else {
                                    &well
                                };
                                dc.FillRoundedRectangle(&rrect(r, p(9.0)), bg);
                                draw(
                                    name,
                                    &text,
                                    rect(r.left + p(12.0), r.top, r.right - p(34.0), r.bottom),
                                    &fg,
                                );
                                // Chevron: down when closed, up when open.
                                let glyph = if *open { "\u{E70E}" } else { "\u{E70D}" };
                                draw(
                                    glyph,
                                    &tiny_icons,
                                    rect(r.right - p(32.0), r.top, r.right - p(8.0), r.bottom),
                                    &soft,
                                );
                            }
                            Item::Device {
                                name,
                                act,
                                selected,
                                hidden,
                            } => {
                                let inner = rect(r.left + p(10.0), r.top, r.right, r.bottom);
                                let bg = if *selected {
                                    &sel
                                } else if is_hover(act) {
                                    &hov
                                } else {
                                    &well
                                };
                                dc.FillRoundedRectangle(&rrect(inner, p(9.0)), bg);
                                let color = if *hidden { &faint } else { &fg };
                                draw(
                                    name,
                                    &text,
                                    rect(inner.left + p(12.0), r.top, r.right - p(30.0), r.bottom),
                                    color,
                                );
                                if *selected {
                                    draw(
                                        "\u{E73E}",
                                        &icons,
                                        rect(r.right - p(30.0), r.top, r.right - p(6.0), r.bottom),
                                        &accent,
                                    );
                                }
                            }
                            Item::Empty => draw(
                                "Ninguno",
                                &text,
                                rect(r.left + p(12.0), r.top, r.right, r.bottom),
                                &soft,
                            ),
                            Item::More(t) => {
                                let b = if is_hover(&Act::ShowHidden) {
                                    &fg
                                } else {
                                    &soft
                                };
                                draw(
                                    t,
                                    &small,
                                    rect(r.left + p(22.0), r.top, r.right, r.bottom),
                                    b,
                                );
                            }
                            Item::Scroll(up, down) => {
                                // Small arrows at the right of the label row above the list.
                                let ry = r.top - p(ROW + GAP + LABEL);
                                let ar = rect(
                                    r.right - p(44.0),
                                    ry + p(4.0),
                                    r.right - p(4.0),
                                    ry + p(LABEL),
                                );
                                let s = match (up, down) {
                                    (true, true) => "\u{E70E} \u{E70D}",
                                    (true, false) => "\u{E70E}",
                                    _ => "\u{E70D}",
                                };
                                let f = gfx.icon_format(p(9.0))?;
                                f.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_TRAILING)?;
                                draw(s, &f, ar, &faint);
                            }
                        }
                    }
                    // Microphone mute.
                    if let Some(muted) = snap.mic_muted {
                        let (border, bg, label) = if muted {
                            (
                                color(0.949, 0.769, 0.427, 1.0),
                                color(0.949, 0.769, 0.427, 0.14),
                                "Micrófono silenciado (clic para activarlo)",
                            )
                        } else {
                            (
                                color(1.0, 1.0, 1.0, 0.12),
                                color(1.0, 1.0, 1.0, if is_hover(&Act::Mic) { 0.07 } else { 0.0 }),
                                "Silenciar micrófono",
                            )
                        };
                        let inner = rect(
                            mic_r.left + 0.5,
                            mic_r.top + 0.5,
                            mic_r.right - 0.5,
                            mic_r.bottom - 0.5,
                        );
                        dc.FillRoundedRectangle(&rrect(inner, p(9.0)), &gfx.brush(bg)?);
                        dc.DrawRoundedRectangle(
                            &rrect(inner, p(9.0)),
                            &gfx.brush(border)?,
                            1.0,
                            None,
                        );
                        let center = gfx.text_format(p(13.0), DWRITE_FONT_WEIGHT_NORMAL)?;
                        center.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;
                        draw(label, &center, mic_r, &fg);
                    }
                }
                Ok(())
            };
            if let Err(e) = paint() {
                crate::log!("Error al pintar el panel de audio: {e}");
            }
        });
        if let Err(e) = res {
            crate::log!("Error al dibujar el panel de audio: {e}");
        }
    }
}
