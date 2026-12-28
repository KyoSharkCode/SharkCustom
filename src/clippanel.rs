//! Clipboard history panel (Win+V): search, tabs, pins and a click that pastes into the
//! window you were typing in. It takes the keyboard while open (for the search) and
//! gives it back on paste. Exists only while open.

use crate::cliphist::{self, History, TABS, Tab};
use crate::gfx::*;
use crate::winutil::*;
use std::collections::HashMap;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::Graphics::Gdi::{MONITOR_DEFAULTTONEAREST, MonitorFromPoint};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::Result;

const W: f32 = 420.0;
const H: f32 = 580.0;
const PAD: f32 = 16.0;
const ROW_H: f32 = 56.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Act {
    Paste(u64),
    Pin(u64),
    Tab(usize),
    ClearAll,
    /// "Abrir archivo…": read the text of a PDF or picture.
    OpenFile,
    /// "Texto de la pantalla" (Win+Shift+T).
    Snip,
}

/// What the panel shows, from the app.
pub struct View<'a> {
    pub hist: &'a History,
    pub now: i64,
    pub days: u32,
    /// Copies left out because they were private, since the panel was last opened.
    pub private: u32,
    pub live: bool,
}

pub struct ClipPanel {
    pub hwnd: HWND,
    surface: Option<Surface>,
    scale: f32,
    /// The window that was in front before: pastes go there.
    pub prev: HWND,
    query: String,
    tab: usize,
    /// Marked row (keyboard), as an index in the shown list.
    sel: usize,
    scroll: f32,
    max_scroll: f32,
    shown: Vec<u64>,
    thumbs: HashMap<u64, Option<ID2D1Bitmap1>>,
    hits: Vec<(D2D_RECT_F, Act)>,
    hover: Option<Act>,
}

impl ClipPanel {
    pub fn new(hwnd: HWND) -> ClipPanel {
        unsafe {
            // Files dropped on the panel: their text is read (PDF or picture).
            windows::Win32::UI::Shell::DragAcceptFiles(hwnd, true);
        }
        ClipPanel {
            hwnd,
            surface: None,
            scale: 1.0,
            prev: HWND::default(),
            query: String::new(),
            tab: 0,
            sel: 0,
            scroll: 0.0,
            max_scroll: 0.0,
            shown: Vec::new(),
            thumbs: HashMap::new(),
            hits: Vec::new(),
            hover: None,
        }
    }

    pub fn is_open(&self) -> bool {
        self.surface.is_some()
    }

    fn px(&self, v: f32) -> f32 {
        (v * self.scale).round()
    }

    /// Opens beside the mouse and takes the keyboard.
    pub fn open(&mut self, gfx: &Gfx, v: &View) {
        let prev = unsafe { GetForegroundWindow() };
        if prev != self.hwnd {
            self.prev = prev;
        }
        let mut pt = POINT::default();
        unsafe {
            let _ = GetCursorPos(&mut pt);
        }
        let mon = unsafe { MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST) };
        self.scale = monitor_scale(mon);
        let (w, h) = (self.px(W) as i32, self.px(H) as i32);
        let (_, work) = monitor_rects(mon);
        let gap = self.px(16.0) as i32;
        let mut x = pt.x + gap;
        if x + w > work.right {
            x = pt.x - gap - w;
        }
        let x = x.clamp(work.left, (work.right - w).max(work.left));
        let y = (pt.y - h / 3).clamp(work.top, (work.bottom - h).max(work.top));
        self.query.clear();
        self.tab = 0;
        self.sel = 0;
        self.scroll = 0.0;
        self.hover = None;
        unsafe {
            let _ = SetWindowPos(self.hwnd, Some(HWND_TOPMOST), x, y, w, h, SWP_NOACTIVATE);
        }
        if self.surface.is_none() {
            match gfx.surface(self.hwnd, w as u32, h as u32) {
                Ok(s) => {
                    gfx.grow_in(&s, self.hwnd, (pt.x, pt.y));
                    self.surface = Some(s);
                }
                Err(e) => {
                    crate::log!("No pude abrir el portapapeles: {e}");
                    return;
                }
            }
        }
        self.draw(gfx, v);
        unsafe {
            let _ = ShowWindow(self.hwnd, SW_SHOW);
            crate::launcher::take_focus(self.hwnd);
        }
    }

    pub fn hide(&mut self, gfx: &Gfx) {
        if let Some(s) = self.surface.take() {
            gfx.retire(self.hwnd, s);
        }
        self.thumbs.clear();
        self.hits.clear();
    }

    fn tab(&self) -> Tab {
        TABS[self.tab.min(TABS.len() - 1)].0
    }

    pub fn on_char(&mut self, c: u32, gfx: &Gfx, v: &View) {
        match c {
            0x08 => {
                self.query.pop();
            }
            0x7F => self.query.clear(),
            c if c >= 0x20 => {
                if let Some(ch) = char::from_u32(c) {
                    self.query.push(ch);
                }
            }
            _ => return,
        }
        self.sel = 0;
        self.scroll = 0.0;
        self.draw(gfx, v);
    }

    /// Arrows, Enter, Esc, Supr and Tab. Returns what to do, if anything; `Some(None)`
    /// asks to remove the marked entry.
    pub fn on_key(&mut self, vk: u16, gfx: &Gfx, v: &View) -> Key {
        let n = self.shown.len();
        match VIRTUAL_KEY(vk) {
            VK_ESCAPE => {
                if self.query.is_empty() {
                    return Key::Close;
                }
                self.query.clear();
                self.sel = 0;
            }
            VK_RETURN => {
                if let Some(id) = self.shown.get(self.sel) {
                    return Key::Act(Act::Paste(*id));
                }
            }
            VK_DELETE => {
                if let Some(id) = self.shown.get(self.sel) {
                    return Key::Remove(*id);
                }
            }
            VK_DOWN if n > 0 => self.sel = (self.sel + 1).min(n - 1),
            VK_UP => self.sel = self.sel.saturating_sub(1),
            VK_TAB => {
                let back = unsafe { GetKeyState(VK_SHIFT.0 as i32) } < 0;
                self.tab = if back {
                    (self.tab + TABS.len() - 1) % TABS.len()
                } else {
                    (self.tab + 1) % TABS.len()
                };
                self.sel = 0;
                self.scroll = 0.0;
            }
            _ => return Key::None,
        }
        self.keep_sel_visible();
        self.draw(gfx, v);
        Key::None
    }

    fn list_top(&self) -> f32 {
        self.px(PAD + 30.0 + 44.0 + 40.0)
    }

    fn list_bottom(&self, v: &View) -> f32 {
        let foot = if v.private > 0 || v.live { 118.0 } else { 92.0 };
        self.px(H) - self.px(foot)
    }

    fn keep_sel_visible(&mut self) {
        let row = self.px(ROW_H);
        let top = self.sel as f32 * row;
        let view_h = self.px(H) - self.list_top() - self.px(118.0);
        if top < self.scroll {
            self.scroll = top;
        } else if top + row > self.scroll + view_h {
            self.scroll = top + row - view_h;
        }
    }

    pub fn wheel(&mut self, delta: i32, gfx: &Gfx, v: &View) {
        self.scroll =
            (self.scroll - delta as f32 * self.px(ROW_H) / 120.0).clamp(0.0, self.max_scroll);
        self.draw(gfx, v);
    }

    pub fn act_at(&self, x: i32, y: i32) -> Option<Act> {
        let (x, y) = (x as f32, y as f32);
        self.hits
            .iter()
            .find(|(r, _)| x >= r.left && x < r.right && y >= r.top && y < r.bottom)
            .map(|(_, a)| *a)
    }

    pub fn hover(&mut self, x: i32, y: i32, gfx: &Gfx, v: &View) {
        let h = self.act_at(x, y);
        if h != self.hover {
            self.hover = h;
            self.draw(gfx, v);
        }
    }

    pub fn click(&mut self, x: i32, y: i32, gfx: &Gfx, v: &View) -> Option<Act> {
        let act = self.act_at(x, y)?;
        if let Act::Tab(i) = act {
            self.tab = i;
            self.sel = 0;
            self.scroll = 0.0;
            self.draw(gfx, v);
            return None;
        }
        Some(act)
    }

    fn thumb(&mut self, gfx: &Gfx, id: u64, file: &str) -> Option<ID2D1Bitmap1> {
        self.thumbs
            .entry(id)
            .or_insert_with(|| {
                let path = crate::config::data_dir().join("portapapeles").join(file);
                std::fs::read(path)
                    .ok()
                    .and_then(|b| gfx.image_bitmap(&b, (88.0 * self.scale) as u32))
            })
            .clone()
    }

    pub fn draw(&mut self, gfx: &Gfx, v: &View) {
        if self.surface.is_none() {
            return;
        }
        let idx = v.hist.view(self.tab(), &self.query);
        self.shown = idx.iter().map(|&i| v.hist.entradas[i].id).collect();
        self.sel = self.sel.min(self.shown.len().saturating_sub(1));
        // Pictures of the rows in view only.
        let (top, bottom) = (self.list_top(), self.list_bottom(v));
        let row = self.px(ROW_H);
        let first = (self.scroll / row).floor() as usize;
        let count = ((bottom - top) / row).ceil() as usize + 1;
        let mut pics: HashMap<u64, ID2D1Bitmap1> = HashMap::new();
        for &i in idx.iter().skip(first).take(count) {
            let e = &v.hist.entradas[i];
            if let Some(f) = e.image_file()
                && let Some(b) = self.thumb(gfx, e.id, f)
            {
                pics.insert(e.id, b);
            }
        }
        self.max_scroll = (idx.len() as f32 * row - (bottom - top)).max(0.0);
        self.scroll = self.scroll.min(self.max_scroll);
        let Some(s) = &self.surface else { return };
        let (w, h) = (s.w as f32, s.h as f32);
        let p = |x: f32| (x * self.scale).round();
        let mut hits = Vec::new();
        let (query, tab, sel, scroll, hover) =
            (&self.query, self.tab, self.sel, self.scroll, self.hover);
        let res = gfx.draw(s, |dc| {
            let mut paint = || -> Result<()> {
                let fg = gfx.brush(th::text(1.0))?;
                let soft = gfx.brush(th::soft(1.0))?;
                let faint = gfx.brush(th::faint(1.0))?;
                let accent = gfx.brush(th::accent(1.0))?;
                let line = gfx.brush(th::ink(0.08))?;
                let panel = rect(0.5, 0.5, w - 0.5, h - 0.5);
                unsafe {
                    dc.FillRoundedRectangle(&rrect(panel, p(14.0)), &gfx.brush(th::surface(0.98))?);
                    dc.DrawRoundedRectangle(
                        &rrect(panel, p(14.0)),
                        &gfx.brush(th::ink(0.10))?,
                        1.0,
                        None,
                    );
                    let text = |s: &str,
                                f: &IDWriteTextFormat,
                                r: D2D_RECT_F,
                                b: &ID2D1SolidColorBrush| {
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
                    let title = gfx.text_format(p(15.0), DWRITE_FONT_WEIGHT_SEMI_BOLD)?;
                    let body = gfx.text_format(p(13.0), DWRITE_FONT_WEIGHT_NORMAL)?;
                    let small = gfx.text_format(p(11.0), DWRITE_FONT_WEIGHT_NORMAL)?;
                    let center = gfx.text_format(p(12.0), DWRITE_FONT_WEIGHT_SEMI_BOLD)?;
                    center.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;
                    let icons = gfx.icon_format(p(13.0))?;
                    for f in [&body, &small] {
                        let sign = gfx.dwrite.CreateEllipsisTrimmingSign(f)?;
                        f.SetTrimming(
                            &DWRITE_TRIMMING {
                                granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
                                ..Default::default()
                            },
                            &sign,
                        )?;
                    }
                    // Title and the shortcut.
                    let ty = p(PAD);
                    text(
                        "Portapapeles",
                        &title,
                        rect(p(PAD), ty, w - p(PAD), ty + p(26.0)),
                        &fg,
                    );
                    let kw = gfx.text_width("Win+V", &small) + p(12.0);
                    let kr = rect(w - p(PAD) - kw, ty + p(3.0), w - p(PAD), ty + p(23.0));
                    dc.FillRoundedRectangle(&rrect(kr, p(6.0)), &gfx.brush(th::ink(0.07))?);
                    small.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;
                    text("Win+V", &small, kr, &soft);
                    small.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_LEADING)?;
                    // Search box.
                    let sy = ty + p(34.0);
                    let sr = rect(p(PAD), sy, w - p(PAD), sy + p(36.0));
                    dc.FillRoundedRectangle(&rrect(sr, p(10.0)), &gfx.brush(th::ink(0.05))?);
                    dc.DrawRoundedRectangle(&rrect(sr, p(10.0)), &accent, 1.0, None);
                    text(
                        "\u{E721}",
                        &icons,
                        rect(sr.left + p(4.0), sr.top, sr.left + p(30.0), sr.bottom),
                        &soft,
                    );
                    let tr = rect(sr.left + p(32.0), sr.top, sr.right - p(10.0), sr.bottom);
                    if query.is_empty() {
                        text("Buscar en lo que copiaste", &body, tr, &faint);
                    } else {
                        text(&format!("{query}|"), &body, tr, &fg);
                    }
                    // Tabs.
                    let tab_y = sy + p(46.0);
                    let tab_w = (w - p(PAD * 2.0) - p(6.0 * 3.0)) / TABS.len() as f32;
                    for (i, (_, name)) in TABS.iter().enumerate() {
                        let x = p(PAD) + i as f32 * (tab_w + p(6.0));
                        let r = rect(x, tab_y, x + tab_w, tab_y + p(28.0));
                        if i == tab {
                            dc.FillRoundedRectangle(
                                &rrect(r, p(8.0)),
                                &gfx.brush(th::accent(0.20))?,
                            );
                        } else if hover == Some(Act::Tab(i)) {
                            dc.FillRoundedRectangle(&rrect(r, p(8.0)), &gfx.brush(th::ink(0.06))?);
                        }
                        text(name, &center, r, if i == tab { &fg } else { &soft });
                        hits.push((r, Act::Tab(i)));
                    }
                    // List.
                    let clip = rect(0.0, top, w, bottom);
                    dc.PushAxisAlignedClip(&clip, D2D1_ANTIALIAS_MODE_ALIASED);
                    if idx.is_empty() {
                        let msg = if !query.is_empty() {
                            "Nada con ese texto."
                        } else if v.hist.entradas.is_empty() {
                            "Lo que copies aparecerá aquí."
                        } else {
                            "Nada en esta pestaña."
                        };
                        center.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
                        text(
                            msg,
                            &center,
                            rect(p(PAD), top + p(20.0), w - p(PAD), top + p(60.0)),
                            &faint,
                        );
                    }
                    for (n, &i) in idx.iter().enumerate().skip(first).take(count) {
                        let e = &v.hist.entradas[i];
                        let y = top + n as f32 * row - scroll;
                        let r = rect(p(PAD - 6.0), y + p(2.0), w - p(PAD - 6.0), y + row - p(2.0));
                        let pin = rect(
                            r.right - p(36.0),
                            r.top + p(10.0),
                            r.right - p(8.0),
                            r.bottom - p(10.0),
                        );
                        if n == sel {
                            dc.FillRoundedRectangle(
                                &rrect(r, p(10.0)),
                                &gfx.brush(th::accent(0.14))?,
                            );
                        } else if hover == Some(Act::Paste(e.id)) || hover == Some(Act::Pin(e.id)) {
                            dc.FillRoundedRectangle(&rrect(r, p(10.0)), &gfx.brush(th::ink(0.06))?);
                        }
                        let mut left = r.left + p(10.0);
                        let (main, meta) = match (&e.content, e.color()) {
                            (_, Some(c)) => {
                                let sw =
                                    rect(left, r.top + p(10.0), left + p(32.0), r.bottom - p(10.0));
                                let col = color(
                                    c.0 as f32 / 255.0,
                                    c.1 as f32 / 255.0,
                                    c.2 as f32 / 255.0,
                                    1.0,
                                );
                                dc.FillRoundedRectangle(&rrect(sw, p(6.0)), &gfx.brush(col)?);
                                dc.DrawRoundedRectangle(&rrect(sw, p(6.0)), &line, 1.0, None);
                                left = sw.right + p(10.0);
                                (
                                    cliphist::color_text(c),
                                    format!("Color · {}", cliphist::ago(v.now, e.cuando)),
                                )
                            }
                            (cliphist::Content::Imagen { ancho, alto, .. }, _) => {
                                let box_r =
                                    rect(left, r.top + p(6.0), left + p(64.0), r.bottom - p(6.0));
                                dc.FillRoundedRectangle(
                                    &rrect(box_r, p(6.0)),
                                    &gfx.brush(th::ink(0.05))?,
                                );
                                if let Some(b) = pics.get(&e.id) {
                                    let sz = b.GetSize();
                                    let (bw, bh) =
                                        (box_r.right - box_r.left, box_r.bottom - box_r.top);
                                    let k = (bw / sz.width.max(1.0)).min(bh / sz.height.max(1.0));
                                    let (dw, dh) = (sz.width * k, sz.height * k);
                                    let (dx, dy) =
                                        (box_r.left + (bw - dw) / 2.0, box_r.top + (bh - dh) / 2.0);
                                    dc.DrawBitmap(
                                        b,
                                        Some(&rect(dx, dy, dx + dw, dy + dh)),
                                        1.0,
                                        D2D1_INTERPOLATION_MODE_HIGH_QUALITY_CUBIC,
                                        None,
                                        None,
                                    );
                                }
                                left = box_r.right + p(10.0);
                                (
                                    format!("Imagen {ancho} × {alto}"),
                                    cliphist::ago(v.now, e.cuando),
                                )
                            }
                            (cliphist::Content::Texto { texto }, _) => {
                                let lines = texto.lines().filter(|l| !l.trim().is_empty()).count();
                                let meta = if lines > 1 {
                                    format!("{lines} líneas · {}", cliphist::ago(v.now, e.cuando))
                                } else {
                                    cliphist::ago(v.now, e.cuando)
                                };
                                (cliphist::preview(texto, 120), meta)
                            }
                        };
                        let mid = (r.top + r.bottom) / 2.0;
                        text(
                            &main,
                            &body,
                            rect(left, r.top + p(6.0), pin.left - p(6.0), mid + p(2.0)),
                            &fg,
                        );
                        text(
                            &meta,
                            &small,
                            rect(left, mid, pin.left - p(6.0), r.bottom - p(6.0)),
                            &faint,
                        );
                        // Thumbtack: filled with the accent when pinned.
                        let pinned = e.fijado;
                        if pinned
                            || hover == Some(Act::Pin(e.id))
                            || n == sel
                            || hover == Some(Act::Paste(e.id))
                        {
                            if hover == Some(Act::Pin(e.id)) {
                                dc.FillRoundedRectangle(
                                    &rrect(pin, p(6.0)),
                                    &gfx.brush(th::ink(0.08))?,
                                );
                            }
                            let glyph = if pinned { "\u{E841}" } else { "\u{E718}" };
                            text(glyph, &icons, pin, if pinned { &accent } else { &soft });
                        }
                        hits.push((pin, Act::Pin(e.id)));
                        hits.push((r, Act::Paste(e.id)));
                    }
                    dc.PopAxisAlignedClip();
                    // Footer.
                    let mut fy = bottom + p(8.0);
                    dc.FillRectangle(&rect(p(PAD), fy - p(4.0), w - p(PAD), fy - p(3.0)), &line);
                    if v.live {
                        text(
                            "\u{E93E}",
                            &icons,
                            rect(p(PAD), fy, p(PAD + 18.0), fy + p(22.0)),
                            &gfx.brush(th::bad(1.0))?,
                        );
                        text(
                            "En directo: no se guarda nada nuevo.",
                            &small,
                            rect(p(PAD + 24.0), fy, w - p(PAD), fy + p(22.0)),
                            &soft,
                        );
                        fy += p(26.0);
                    } else if v.private > 0 {
                        let msg = if v.private == 1 {
                            "1 copia privada (gestor de contraseñas) no se guardó.".to_string()
                        } else {
                            format!(
                                "{} copias privadas (gestor de contraseñas) no se guardaron.",
                                v.private
                            )
                        };
                        text(
                            "\u{E72E}",
                            &icons,
                            rect(p(PAD), fy, p(PAD + 18.0), fy + p(22.0)),
                            &accent,
                        );
                        text(
                            &msg,
                            &small,
                            rect(p(PAD + 24.0), fy, w - p(PAD), fy + p(22.0)),
                            &soft,
                        );
                        fy += p(26.0);
                    }
                    let keep = match v.days {
                        0 => "Solo en este PC".to_string(),
                        1 => "Solo en este PC · se guarda 1 día".to_string(),
                        d => format!("Solo en este PC · se guarda {d} días"),
                    };
                    text(
                        &keep,
                        &small,
                        rect(p(PAD), fy, w - p(PAD), fy + p(22.0)),
                        &faint,
                    );
                    let label = "Borrar lo no fijado";
                    let lw = gfx.text_width(label, &small) + p(12.0);
                    let lr = rect(
                        w - p(PAD) - lw,
                        fy - p(2.0),
                        w - p(PAD) + p(4.0),
                        fy + p(24.0),
                    );
                    if hover == Some(Act::ClearAll) {
                        dc.FillRoundedRectangle(&rrect(lr, p(6.0)), &gfx.brush(th::ink(0.08))?);
                    }
                    small.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;
                    text(label, &small, lr, &soft);
                    hits.push((lr, Act::ClearAll));
                    // Buttons.
                    let by = h - p(PAD) - p(30.0);
                    let mut bx = p(PAD);
                    for (label, act) in [
                        ("Texto de la pantalla", Act::Snip),
                        ("Abrir PDF o imagen…", Act::OpenFile),
                    ] {
                        let bw = gfx.text_width(label, &center) + p(22.0);
                        let br = rect(bx, by, bx + bw, by + p(30.0));
                        dc.FillRoundedRectangle(
                            &rrect(br, p(8.0)),
                            &gfx.brush(th::ink(if hover == Some(act) { 0.10 } else { 0.05 }))?,
                        );
                        text(label, &center, br, &fg);
                        hits.push((br, act));
                        bx = br.right + p(8.0);
                    }
                }
                Ok(())
            };
            if let Err(e) = paint() {
                crate::log!("Error al pintar el portapapeles: {e}");
            }
        });
        if let Err(e) = res {
            crate::log!("Error al dibujar el portapapeles: {e}");
        }
        self.hits = hits;
    }
}

/// What a key in the panel asks for.
pub enum Key {
    None,
    Close,
    Act(Act),
    Remove(u64),
}
