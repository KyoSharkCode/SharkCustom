//! Panel beside the bar's speaker: volume slider, outputs, microphones and a button
//! to mute the microphone.

use crate::audio::Snapshot;
use crate::gfx::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::Result;

const W: f32 = 320.0;
const PAD: f32 = 14.0;
const TOP: f32 = 36.0;
const LABEL: f32 = 26.0;
const ROW: f32 = 36.0;
const GAP: f32 = 4.0;

#[derive(Clone, Debug, PartialEq)]
pub enum Act {
    Mute,
    Slider,
    Output(String),
    Input(String),
    Mic,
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
        }
    }

    fn px(&self, v: f32) -> f32 {
        (v * self.scale).round()
    }

    pub fn is_open(&self) -> bool {
        self.surface.is_some()
    }

    fn height(&self) -> f32 {
        let rows = |n: usize| n as f32 * (ROW + GAP);
        PAD * 2.0
            + TOP
            + LABEL
            + rows(self.snap.outputs.len().max(1))
            + LABEL
            + rows(self.snap.inputs.len().max(1))
            + ROW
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

    pub fn open(&mut self, gfx: &Gfx, snap: Snapshot, left: i32, bottom: i32, scale: f32) {
        self.snap = snap;
        self.scale = scale;
        self.left = left;
        self.bottom = bottom;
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
        let before = self.size();
        self.snap = snap;
        if self.size() != before {
            self.place();
            let (w, h) = self.size();
            if let Some(s) = &mut self.surface {
                let _ = s.resize(w as u32, h as u32);
            }
        }
        self.draw(gfx);
    }

    /// Only the volume changed (cheap path while dragging).
    pub fn set_level(&mut self, gfx: &Gfx, volume: Option<u32>, muted: bool) {
        if self.is_open() && (self.snap.volume, self.snap.muted) != (volume, muted) {
            self.snap.volume = volume;
            self.snap.muted = muted;
            self.draw(gfx);
        }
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
        let snap = &self.snap;
        let mut hits = Vec::new();
        let mut rows: Vec<(D2D_RECT_F, String, bool, bool)> = Vec::new(); // rect, text, selected, label
        let mut y = PAD;
        let mute_r = rect(p(PAD), p(y), p(PAD + 34.0), p(y + 34.0));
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
        y += TOP;
        for (label, list, def, input) in [
            ("SALIDA", &snap.outputs, &snap.default_output, false),
            ("MICRÓFONO", &snap.inputs, &snap.default_input, true),
        ] {
            rows.push((
                rect(p(PAD), p(y), p(W - PAD), p(y + LABEL)),
                label.into(),
                false,
                true,
            ));
            y += LABEL;
            if list.is_empty() {
                rows.push((
                    rect(p(PAD), p(y), p(W - PAD), p(y + ROW)),
                    "Ninguno".into(),
                    false,
                    false,
                ));
                y += ROW + GAP;
            }
            for d in list.iter() {
                let r = rect(p(PAD), p(y), p(W - PAD), p(y + ROW));
                let on = def.as_deref() == Some(d.id.as_str());
                rows.push((r, d.name.clone(), on, false));
                hits.push((
                    r,
                    if input {
                        Act::Input(d.id.clone())
                    } else {
                        Act::Output(d.id.clone())
                    },
                ));
                y += ROW + GAP;
            }
        }
        let mic_r = rect(p(PAD), p(y), p(W - PAD), p(y + ROW));
        if snap.mic_muted.is_some() {
            hits.push((mic_r, Act::Mic));
        }
        self.hits = hits;
        let hits = &self.hits;
        let hover = self.hover;
        let (wf, hf) = (w as f32, h as f32);
        let Some(s) = &self.surface else { return };
        let res = gfx.draw(s, |dc| {
            let paint = || -> Result<()> {
                let fg = gfx.brush(color(0.914, 0.922, 0.945, 1.0))?;
                let soft = gfx.brush(color(0.914, 0.922, 0.945, 0.7))?;
                let accent = gfx.brush(color(0.486, 0.776, 0.996, 1.0))?;
                let sel = gfx.brush(color(0.486, 0.776, 0.996, 0.14))?;
                let hov = gfx.brush(color(1.0, 1.0, 1.0, 0.07))?;
                let well = gfx.brush(color(1.0, 1.0, 1.0, 0.04))?;
                let text = gfx.text_format(p(13.0), DWRITE_FONT_WEIGHT_NORMAL)?;
                let label = gfx.text_format(p(11.0), DWRITE_FONT_WEIGHT_SEMI_BOLD)?;
                let icons = gfx.icon_format(p(15.0))?;
                let num = gfx.text_format(p(13.0), DWRITE_FONT_WEIGHT_NORMAL)?;
                unsafe {
                    num.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_TRAILING)?;
                }
                let txt = |s: &str| s.encode_utf16().collect::<Vec<u16>>();
                let panel = rect(0.5, 0.5, wf - 0.5, hf - 0.5);
                let is_hover =
                    |a: &Act| hover.and_then(|i| hits.get(i)).is_some_and(|(_, h)| h == a);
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
                    dc.DrawText(
                        &txt(volume_glyph(snap.volume, snap.muted)),
                        &icons,
                        &mute_r,
                        &fg,
                        D2D1_DRAW_TEXT_OPTIONS_NONE,
                        DWRITE_MEASURING_MODE_NATURAL,
                    );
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
                    dc.DrawText(
                        &txt(&n),
                        &num,
                        &rect(
                            slider.right + p(6.0),
                            slider.top,
                            wf - p(PAD),
                            slider.bottom,
                        ),
                        &soft,
                        D2D1_DRAW_TEXT_OPTIONS_NONE,
                        DWRITE_MEASURING_MODE_NATURAL,
                    );
                    // Device rows.
                    for (r, name, selected, is_label) in &rows {
                        if *is_label {
                            dc.DrawText(
                                &txt(name),
                                &label,
                                &rect(r.left + p(2.0), r.top + p(6.0), r.right, r.bottom),
                                &accent,
                                D2D1_DRAW_TEXT_OPTIONS_NONE,
                                DWRITE_MEASURING_MODE_NATURAL,
                            );
                            continue;
                        }
                        let hovered = hover
                            .and_then(|i| hits.get(i))
                            .is_some_and(|(hr, _)| hr.top == r.top && hr.left == r.left);
                        let bg = if *selected {
                            &sel
                        } else if hovered {
                            &hov
                        } else {
                            &well
                        };
                        dc.FillRoundedRectangle(&rrect(*r, p(9.0)), bg);
                        dc.DrawText(
                            &txt(name),
                            &text,
                            &rect(r.left + p(12.0), r.top, r.right - p(30.0), r.bottom),
                            &fg,
                            D2D1_DRAW_TEXT_OPTIONS_CLIP,
                            DWRITE_MEASURING_MODE_NATURAL,
                        );
                        if *selected {
                            dc.DrawText(
                                &txt("\u{E73E}"),
                                &icons,
                                &rect(r.right - p(30.0), r.top, r.right - p(6.0), r.bottom),
                                &accent,
                                D2D1_DRAW_TEXT_OPTIONS_NONE,
                                DWRITE_MEASURING_MODE_NATURAL,
                            );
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
                        dc.DrawText(
                            &txt(label),
                            &center,
                            &mic_r,
                            &fg,
                            D2D1_DRAW_TEXT_OPTIONS_NONE,
                            DWRITE_MEASURING_MODE_NATURAL,
                        );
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
