//! Panel beside the bar's network icon: connection, live speed while open, Wi-Fi
//! networks (if the PC has Wi-Fi), network settings and copying the local IP.

use crate::gfx::*;
use crate::net::{Info, Link};
use crate::wifi::Network;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::Result;

const W: f32 = 300.0;
const PAD: f32 = 16.0;
const HEAD: f32 = 42.0;
const STATS: f32 = 50.0;
const DETAIL: f32 = 18.0;
const LABEL: f32 = 26.0;
const ROW: f32 = 34.0;
const ASK: f32 = 40.0;
const GAP: f32 = 12.0;
const BUTTONS: f32 = 34.0;
const MAX_ROWS: usize = 6;

#[derive(Clone, Debug, PartialEq)]
pub enum Act {
    Settings,
    CopyIp,
    /// A Wi-Fi network (index in the list).
    Network(usize),
    Connect,
    Password,
}

pub struct NetPanel {
    pub hwnd: HWND,
    surface: Option<Surface>,
    scale: f32,
    left: i32,
    bottom: i32,
    info: Info,
    internet: bool,
    /// Bits per second (down, up), once two readings exist.
    rates: Option<(f64, f64)>,
    pub has_wifi: bool,
    nets: Vec<Network>,
    scroll: usize,
    /// Network asking for its password, and what was typed.
    asking: Option<usize>,
    password: String,
    /// Network we asked Windows to join (shown as "Conectando…").
    pub connecting: Option<String>,
    copied: bool,
    hits: Vec<(D2D_RECT_F, Act)>,
    hover: Option<Act>,
}

fn link_glyph(link: Option<Link>) -> &'static str {
    match link {
        Some(Link::Ethernet) => "\u{E839}",
        Some(Link::Wifi) => "\u{E701}",
        _ => "\u{EB55}",
    }
}

impl NetPanel {
    pub fn new(hwnd: HWND) -> NetPanel {
        NetPanel {
            hwnd,
            surface: None,
            scale: 1.0,
            left: 0,
            bottom: 0,
            info: Info::default(),
            internet: false,
            rates: None,
            has_wifi: false,
            nets: Vec::new(),
            scroll: 0,
            asking: None,
            password: String::new(),
            connecting: None,
            copied: false,
            hits: Vec::new(),
            hover: None,
        }
    }

    fn px(&self, v: f32) -> f32 {
        (v * self.scale).round()
    }

    pub fn is_open(&self) -> bool {
        self.surface.is_some()
    }

    pub fn info(&self) -> &Info {
        &self.info
    }

    pub fn network(&self, i: usize) -> Option<&Network> {
        self.nets.get(i)
    }

    fn visible_rows(&self) -> usize {
        self.nets.len().min(MAX_ROWS)
    }

    fn height(&self) -> f32 {
        let mut h = PAD + HEAD + GAP + STATS + 10.0 + DETAIL + GAP;
        if self.has_wifi {
            h += LABEL + self.visible_rows().max(1) as f32 * (ROW + 4.0);
            if self.asking.is_some() {
                h += ASK;
            }
            h += 8.0;
        }
        h + BUTTONS + PAD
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

    fn relayout(&mut self, gfx: &Gfx) {
        if !self.is_open() {
            return;
        }
        self.place();
        let (w, h) = self.size();
        if let Some(s) = &mut self.surface {
            let _ = s.resize(w as u32, h as u32);
        }
        self.draw(gfx);
    }

    pub fn open(
        &mut self,
        gfx: &Gfx,
        info: Info,
        internet: bool,
        left: i32,
        bottom: i32,
        scale: f32,
    ) {
        self.info = info;
        self.internet = internet;
        self.scale = scale;
        self.left = left;
        self.bottom = bottom;
        self.rates = None;
        self.scroll = 0;
        self.asking = None;
        self.password.clear();
        self.copied = false;
        self.hover = None;
        self.place();
        let (w, h) = self.size();
        match gfx.surface(self.hwnd, w as u32, h as u32) {
            Ok(s) => self.surface = Some(s),
            Err(e) => {
                crate::log!("No pude crear el panel de red: {e}");
                return;
            }
        }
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
        self.password.clear();
        self.asking = None;
        self.connecting = None;
        self.nets.clear();
        self.has_wifi = false;
    }

    pub fn set_info(&mut self, gfx: &Gfx, info: Info, internet: bool) {
        if (&self.info, self.internet) != (&info, internet) {
            self.info = info;
            self.internet = internet;
            self.draw(gfx);
        }
    }

    pub fn set_rates(&mut self, gfx: &Gfx, down: f64, up: f64) {
        self.rates = Some((down, up));
        self.draw(gfx);
    }

    pub fn set_networks(&mut self, gfx: &Gfx, nets: Vec<Network>) {
        // Keep the password row on the same network if it is still listed.
        let asked = self
            .asking
            .and_then(|i| self.nets.get(i))
            .map(|n| n.ssid.clone());
        if nets
            .iter()
            .any(|n| n.connected && Some(&n.ssid) == self.connecting.as_ref())
        {
            self.connecting = None;
        }
        self.nets = nets;
        self.asking = asked.and_then(|s| self.nets.iter().position(|n| n.ssid == s));
        self.scroll = self.scroll.min(self.nets.len().saturating_sub(MAX_ROWS));
        self.relayout(gfx);
    }

    /// Shows the password row under a network (or hides it if it was open).
    pub fn ask(&mut self, gfx: &Gfx, i: usize) {
        self.asking = if self.asking == Some(i) {
            None
        } else {
            Some(i)
        };
        self.password.clear();
        self.relayout(gfx);
    }

    /// The typed password, and the network it is for; clears the row.
    pub fn take_password(&mut self, gfx: &Gfx) -> Option<(Network, String)> {
        let net = self.nets.get(self.asking?)?.clone();
        if self.password.is_empty() {
            return None;
        }
        let pw = std::mem::take(&mut self.password);
        self.asking = None;
        self.connecting = Some(net.ssid.clone());
        self.relayout(gfx);
        Some((net, pw))
    }

    pub fn on_char(&mut self, gfx: &Gfx, c: u32) {
        if self.asking.is_none() {
            return;
        }
        match c {
            8 => {
                self.password.pop();
            }
            c if c >= 32 => {
                if let Some(ch) = char::from_u32(c)
                    && self.password.chars().count() < 63
                {
                    self.password.push(ch);
                }
            }
            _ => return,
        }
        self.draw(gfx);
    }

    pub fn mark_copied(&mut self, gfx: &Gfx) {
        self.copied = true;
        self.draw(gfx);
    }

    pub fn mark_connecting(&mut self, gfx: &Gfx, ssid: &str) {
        self.connecting = Some(ssid.to_string());
        self.asking = None;
        self.relayout(gfx);
    }

    /// Wheel over the Wi-Fi list.
    pub fn scroll_list(&mut self, gfx: &Gfx, down: bool) {
        let max = self.nets.len().saturating_sub(MAX_ROWS);
        let next = if down {
            (self.scroll + 1).min(max)
        } else {
            self.scroll.saturating_sub(1)
        };
        if next != self.scroll {
            self.scroll = next;
            self.asking = None;
            self.hover = None;
            self.relayout(gfx);
        }
    }

    pub fn act_at(&self, x: i32, y: i32) -> Option<Act> {
        let (x, y) = (x as f32, y as f32);
        self.hits
            .iter()
            .find(|(r, _)| x >= r.left && x < r.right && y >= r.top && y < r.bottom)
            .map(|h| h.1.clone())
    }

    pub fn hover(&mut self, gfx: &Gfx, x: i32, y: i32) {
        let h = self.act_at(x, y);
        if h != self.hover {
            self.hover = h;
            self.draw(gfx);
        }
    }

    fn draw(&mut self, gfx: &Gfx) {
        if !self.is_open() {
            return;
        }
        let (w, h) = self.size();
        let p = |v: f32| (v * self.scale).round();
        let row = |y: f32, h: f32| rect(p(PAD), p(y), p(W - PAD), p(y + h));
        // Layout and hit areas.
        let mut hits = Vec::new();
        let head_y = PAD;
        let stats_y = head_y + HEAD + GAP;
        let detail_y = stats_y + STATS + 10.0;
        let mut y = detail_y + DETAIL + GAP;
        let mut net_rows = Vec::new(); // (rect, index)
        let mut ask_rect = None;
        let label_y = y;
        if self.has_wifi {
            y += LABEL;
            for i in self.scroll..self.scroll + self.visible_rows() {
                let r = row(y, ROW);
                hits.push((r, Act::Network(i)));
                net_rows.push((r, i));
                y += ROW + 4.0;
                if self.asking == Some(i) {
                    ask_rect = Some(row(y, ASK - 6.0));
                    y += ASK;
                }
            }
            if self.nets.is_empty() {
                y += ROW + 4.0;
            }
            y += 8.0;
        }
        let half = (W - PAD * 2.0 - 8.0) / 2.0;
        let settings_r = rect(p(PAD), p(y), p(PAD + half), p(y + BUTTONS));
        let copy_r = rect(p(PAD + half + 8.0), p(y), p(W - PAD), p(y + BUTTONS));
        hits.push((settings_r, Act::Settings));
        if self.info.ip.is_some() {
            hits.push((copy_r, Act::CopyIp));
        }
        let (field_r, connect_r) = match ask_rect {
            Some(r) => {
                let c = rect(
                    r.right - p(86.0),
                    r.top + p(2.0),
                    r.right,
                    r.bottom - p(2.0),
                );
                let f = rect(
                    r.left + p(24.0),
                    r.top + p(2.0),
                    c.left - p(6.0),
                    r.bottom - p(2.0),
                );
                hits.push((c, Act::Connect));
                hits.push((f, Act::Password));
                (Some(f), Some(c))
            }
            None => (None, None),
        };
        // Act::Connect / Password come after the rows in the list but must win:
        // put them first so act_at finds them before anything else.
        hits.reverse();
        self.hits = hits;

        let info = &self.info;
        let title = match info.link {
            Some(Link::Ethernet) => {
                if info.speed > 0 {
                    format!("{} · {}", info.name, crate::net::speed_text(info.speed))
                } else {
                    info.name.clone()
                }
            }
            Some(Link::Wifi) => match self.nets.iter().find(|n| n.connected) {
                Some(n) => format!("Wi-Fi · {}", n.ssid),
                None => info.name.clone(),
            },
            _ => "Sin conexión".to_string(),
        };
        let (status, ok) = match (info.link, self.internet) {
            (None | Some(Link::Offline), _) => ("Sin red", false),
            (Some(_), true) => ("● Conectado a internet", true),
            (Some(_), false) => ("● Sin acceso a internet", false),
        };
        let (down, up) = match self.rates {
            Some((d, u)) => (crate::net::rate_text(d), crate::net::rate_text(u)),
            None => ("…".to_string(), "…".to_string()),
        };
        let detail = match &info.ip {
            // Never on screen (streams): "Copiar IP" still copies it.
            Some(_) => "IP local: oculta (puedes copiarla)".to_string(),
            None => "Sin IP local".to_string(),
        };
        let hover = self.hover.clone();
        let nets = &self.nets;
        let asking = self.asking;
        let dots = "•".repeat(self.password.chars().count());
        let connecting = self.connecting.as_deref();
        let copied = self.copied;
        let has_wifi = self.has_wifi;
        let has_ip = info.ip.is_some();
        let (wf, hf) = (w as f32, h as f32);
        let Some(s) = &self.surface else { return };
        let res = gfx.draw(s, |dc| {
            let paint = || -> Result<()> {
                let fg = gfx.brush(color(0.914, 0.922, 0.945, 1.0))?;
                let soft = gfx.brush(color(0.663, 0.686, 0.741, 1.0))?;
                let faint = gfx.brush(color(1.0, 1.0, 1.0, 0.18))?;
                let accent = gfx.brush(color(0.486, 0.776, 0.996, 1.0))?;
                let sel = gfx.brush(color(0.486, 0.776, 0.996, 0.14))?;
                let hov = gfx.brush(color(1.0, 1.0, 1.0, 0.07))?;
                let well = gfx.brush(color(1.0, 1.0, 1.0, 0.04))?;
                let green = gfx.brush(color(0.498, 0.847, 0.608, 1.0))?;
                let amber = gfx.brush(color(0.949, 0.769, 0.427, 1.0))?;
                let line = gfx.brush(color(1.0, 1.0, 1.0, 0.12))?;
                let bold = gfx.text_format(p(14.0), DWRITE_FONT_WEIGHT_SEMI_BOLD)?;
                let text = gfx.text_format(p(13.0), DWRITE_FONT_WEIGHT_NORMAL)?;
                let small = gfx.text_format(p(12.0), DWRITE_FONT_WEIGHT_NORMAL)?;
                let tiny = gfx.text_format(p(11.0), DWRITE_FONT_WEIGHT_NORMAL)?;
                let label = gfx.text_format(p(11.0), DWRITE_FONT_WEIGHT_SEMI_BOLD)?;
                let big = gfx.text_format(p(15.0), DWRITE_FONT_WEIGHT_SEMI_BOLD)?;
                let icons = gfx.icon_format(p(18.0))?;
                let small_icons = gfx.icon_format(p(11.0))?;
                let center = gfx.text_format(p(12.0), DWRITE_FONT_WEIGHT_NORMAL)?;
                let btn_text = gfx.text_format(p(13.0), DWRITE_FONT_WEIGHT_SEMI_BOLD)?;
                unsafe {
                    center.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;
                    btn_text.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;
                    for f in [&bold, &text] {
                        f.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
                        let sign = gfx.dwrite.CreateEllipsisTrimmingSign(f)?;
                        let trim = DWRITE_TRIMMING {
                            granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
                            ..Default::default()
                        };
                        f.SetTrimming(&trim, &sign)?;
                    }
                }
                let is_hover = |a: &Act| hover.as_ref() == Some(a);
                let draw = |s: &str,
                            f: &IDWriteTextFormat,
                            r: D2D_RECT_F,
                            b: &ID2D1SolidColorBrush| unsafe {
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
                unsafe {
                    let panel = rect(0.5, 0.5, wf - 0.5, hf - 0.5);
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
                    // Header: icon, title, internet status.
                    let ib = rect(p(PAD), p(head_y), p(PAD + 40.0), p(head_y + 40.0));
                    dc.FillRoundedRectangle(&rrect(ib, p(12.0)), &sel);
                    draw(link_glyph(info.link), &icons, ib, &fg);
                    let tx = p(PAD + 52.0);
                    draw(
                        &title,
                        &bold,
                        rect(tx, p(head_y + 2.0), p(W - PAD), p(head_y + 22.0)),
                        &fg,
                    );
                    draw(
                        status,
                        &small,
                        rect(tx, p(head_y + 22.0), p(W - PAD), p(head_y + 40.0)),
                        if ok { &green } else { &amber },
                    );
                    // Speed cards.
                    for (i, (name, value)) in
                        [("Bajada", &down), ("Subida", &up)].iter().enumerate()
                    {
                        let x0 = PAD + i as f32 * (half + 8.0);
                        let r = rect(p(x0), p(stats_y), p(x0 + half), p(stats_y + STATS));
                        dc.FillRoundedRectangle(&rrect(r, p(10.0)), &well);
                        draw(
                            name,
                            &tiny,
                            rect(r.left + p(10.0), r.top + p(7.0), r.right, r.top + p(22.0)),
                            &soft,
                        );
                        draw(
                            value,
                            &big,
                            rect(r.left + p(10.0), r.top + p(22.0), r.right, r.bottom),
                            &fg,
                        );
                    }
                    draw(
                        &detail,
                        &small,
                        rect(p(PAD), p(detail_y), p(W - PAD), p(detail_y + DETAIL)),
                        &soft,
                    );
                    // Wi-Fi list.
                    if has_wifi {
                        draw(
                            "REDES WI-FI",
                            &label,
                            rect(
                                p(PAD + 2.0),
                                p(label_y + 6.0),
                                p(W - PAD),
                                p(label_y + LABEL),
                            ),
                            &accent,
                        );
                        if nets.is_empty() {
                            draw(
                                "Buscando redes…",
                                &text,
                                rect(
                                    p(PAD + 10.0),
                                    p(label_y + LABEL),
                                    p(W - PAD),
                                    p(label_y + LABEL + ROW),
                                ),
                                &soft,
                            );
                        }
                        for (r, i) in &net_rows {
                            let Some(n) = nets.get(*i) else { continue };
                            let bg = if n.connected {
                                &sel
                            } else if is_hover(&Act::Network(*i)) || asking == Some(*i) {
                                &hov
                            } else {
                                &well
                            };
                            dc.FillRoundedRectangle(&rrect(*r, p(9.0)), bg);
                            // Signal: three bars, lit by quality.
                            let lit = if n.signal >= 70 {
                                3
                            } else if n.signal >= 40 {
                                2
                            } else {
                                1
                            };
                            let cy = (r.top + r.bottom) / 2.0;
                            for b in 0..3 {
                                let bh = p(4.0 + b as f32 * 3.0);
                                let bx = r.left + p(10.0 + b as f32 * 5.0);
                                let br = rect(bx, cy + p(5.0) - bh, bx + p(3.0), cy + p(5.0));
                                dc.FillRectangle(&br, if b < lit { &fg } else { &faint });
                            }
                            let name_r = rect(r.left + p(32.0), r.top, r.right - p(46.0), r.bottom);
                            let label_text = if connecting == Some(n.ssid.as_str()) && !n.connected
                            {
                                format!("{} · Conectando…", n.ssid)
                            } else {
                                n.ssid.clone()
                            };
                            draw(&label_text, &text, name_r, &fg);
                            if n.secure {
                                draw(
                                    "\u{E72E}",
                                    &small_icons,
                                    rect(r.right - p(44.0), r.top, r.right - p(26.0), r.bottom),
                                    &soft,
                                );
                            }
                            if n.connected {
                                draw(
                                    "\u{E73E}",
                                    &small_icons,
                                    rect(r.right - p(24.0), r.top, r.right - p(6.0), r.bottom),
                                    &accent,
                                );
                            }
                        }
                        if let (Some(f), Some(c)) = (field_r, connect_r) {
                            dc.FillRoundedRectangle(&rrect(f, p(8.0)), &well);
                            dc.DrawRoundedRectangle(&rrect(f, p(8.0)), &line, 1.0, None);
                            let fr = rect(f.left + p(10.0), f.top, f.right - p(6.0), f.bottom);
                            if dots.is_empty() {
                                draw("Contraseña", &text, fr, &soft);
                            } else {
                                draw(&dots, &text, fr, &fg);
                            }
                            let cb = if is_hover(&Act::Connect) {
                                gfx.brush(color(0.6, 0.83, 1.0, 1.0))?
                            } else {
                                accent.clone()
                            };
                            dc.FillRoundedRectangle(&rrect(c, p(8.0)), &cb);
                            draw(
                                "Conectar",
                                &btn_text,
                                c,
                                &gfx.brush(color(0.055, 0.063, 0.082, 1.0))?,
                            );
                        }
                    }
                    // Buttons.
                    let copy_label = if copied { "¡IP copiada!" } else { "Copiar IP" };
                    for (r, t, a, on) in [
                        (settings_r, "Ajustes de red", Act::Settings, true),
                        (copy_r, copy_label, Act::CopyIp, has_ip),
                    ] {
                        let inner = rect(r.left + 0.5, r.top + 0.5, r.right - 0.5, r.bottom - 0.5);
                        if is_hover(&a) {
                            dc.FillRoundedRectangle(&rrect(inner, p(9.0)), &hov);
                        }
                        dc.DrawRoundedRectangle(&rrect(inner, p(9.0)), &line, 1.0, None);
                        draw(t, &center, r, if on { &fg } else { &soft });
                    }
                }
                Ok(())
            };
            if let Err(e) = paint() {
                crate::log!("Error al pintar el panel de red: {e}");
            }
        });
        if let Err(e) = res {
            crate::log!("Error al dibujar el panel de red: {e}");
        }
    }
}
