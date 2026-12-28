//! Calendar beside the bar's clock: the month on the left (a dot on days with events)
//! and, on the right, the chosen day's agenda by hours, the form to create or change an
//! event and the AI bar. Drawn only when something changes.

use crate::calendar;
use crate::events::{self, Date, Event, Events};
use crate::gfx::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::Result;
use windows_numerics::Vector2;

const W: f32 = 640.0;
const H: f32 = 470.0;
const PAD: f32 = 16.0;
const LEFT_W: f32 = 270.0;
const CELL: f32 = 32.0;
/// Where the agenda starts, below the day title and the AI bar.
const AGENDA_TOP: f32 = 114.0;
const STEP: u32 = 30;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Act {
    Previous,
    Next,
    Today,
    Day(u32),
    New,
    Ask,
    AskSend,
    Event(u32),
    /// Empty agenda: a new event at this minute of the day.
    Slot(u32),
    Title,
    StartDown,
    StartUp,
    EndDown,
    EndUp,
    Color(usize),
    Remind,
    Cancel,
    Save,
    Delete,
}

/// What the app has to do after an action.
#[derive(Debug, PartialEq)]
pub enum Outcome {
    None,
    /// The events changed: save them.
    Changed,
    /// Send this to Claude (the AI bar).
    Ask(String),
    Close,
}

#[derive(Clone, Copy, PartialEq)]
enum Focus {
    None,
    Ask,
    Title,
}

struct Form {
    id: u32,
    title: String,
    date: Date,
    start: u32,
    end: u32,
    color: usize,
    remind: bool,
    /// Claude's note when the form holds its proposal.
    note: String,
    /// Claude proposes deleting this event: the form only confirms.
    delete_only: bool,
    /// "Borrar" was pressed once: the next press deletes.
    confirm_delete: bool,
}

pub struct CalPanel {
    /// Button the calendar grows out of (screen pixels).
    origin: (i32, i32),
    pub hwnd: HWND,
    surface: Option<Surface>,
    scale: f32,
    /// Month shown: (year, month 1..=12).
    shown: (i32, u32),
    selected: Date,
    form: Option<Form>,
    focus: Focus,
    ask: String,
    pub busy: bool,
    ai_note: String,
    hits: Vec<(D2D_RECT_F, Act)>,
    hover: Option<Act>,
    /// Agenda geometry for clicks on empty hours: (top, bottom, first hour, px per hour).
    agenda: (f32, f32, u32, f32),
}

fn today() -> (Date, u32) {
    let t = unsafe { GetLocalTime() };
    (
        (t.wYear as i32, t.wMonth as u32, t.wDay as u32),
        t.wHour as u32 * 60 + t.wMinute as u32,
    )
}

fn v(x: f32, y: f32) -> Vector2 {
    Vector2 { X: x, Y: y }
}

/// "6 p. m." for the agenda's hour labels.
fn hour_label(h: u32) -> String {
    let hh = if h.is_multiple_of(12) { 12 } else { h % 12 };
    format!("{hh} {}", if h % 24 < 12 { "a. m." } else { "p. m." })
}

fn day_title(d: Date, now: Date) -> String {
    let wd = events::WEEKDAYS[calendar::weekday(d.0, d.1, d.2) as usize % 7];
    let diff = events::days_from_civil(d) - events::days_from_civil(now);
    let month = calendar::MONTHS[(d.1 as usize).saturating_sub(1) % 12].to_lowercase();
    match diff {
        0 => format!("Hoy, {wd} {}", d.2),
        1 => format!("Mañana, {wd} {}", d.2),
        _ => format!("{wd} {} de {month}", d.2),
    }
}

impl CalPanel {
    pub fn new(hwnd: HWND) -> CalPanel {
        let (now, _) = today();
        CalPanel {
            hwnd,
            surface: None,
            scale: 1.0,
            shown: (now.0, now.1),
            selected: now,
            form: None,
            focus: Focus::None,
            ask: String::new(),
            busy: false,
            ai_note: String::new(),
            hits: Vec::new(),
            hover: None,
            origin: (0, 0),
            agenda: (0.0, 0.0, 8, 1.0),
        }
    }

    pub fn is_open(&self) -> bool {
        self.surface.is_some()
    }

    /// Opens beside the clock: `left` is the panel's left edge, `bottom` its bottom.
    pub fn open(&mut self, gfx: &Gfx, left: i32, bottom: i32, scale: f32, ev: &Events) {
        self.scale = scale;
        let (now, _) = today();
        self.shown = (now.0, now.1);
        self.selected = now;
        self.form = None;
        self.focus = Focus::None;
        self.ai_note.clear();
        let (w, h) = ((W * scale).round() as i32, (H * scale).round() as i32);
        let (x, y) = crate::winutil::beside(left, bottom, w, h);
        // The clock is tall: grow out of its middle.
        self.origin = (left, bottom - (40.0 * scale).round() as i32);
        unsafe {
            let _ = SetWindowPos(self.hwnd, Some(HWND_TOPMOST), x, y, w, h, SWP_NOACTIVATE);
        }
        match gfx.surface(self.hwnd, w as u32, h as u32) {
            Ok(s) => {
                gfx.grow_in(&s, self.hwnd, self.origin);
                self.surface = Some(s);
            }
            Err(e) => {
                crate::log!("No pude crear el calendario: {e}");
                return;
            }
        }
        self.hover = None;
        self.draw(gfx, ev);
        unsafe {
            let _ = ShowWindow(self.hwnd, SW_SHOW);
            crate::launcher::take_focus(self.hwnd);
        }
    }

    pub fn close(&mut self, gfx: &Gfx) {
        if let Some(s) = self.surface.take() {
            gfx.retire_into(self.hwnd, s, self.origin);
        }
        self.hits.clear();
        self.hover = None;
    }

    fn new_form(&mut self, start: u32) {
        let start = start.min(23 * 60);
        self.form = Some(Form {
            id: 0,
            title: String::new(),
            date: self.selected,
            start,
            end: (start + 60).min(24 * 60),
            color: 0,
            remind: true,
            note: String::new(),
            delete_only: false,
            confirm_delete: false,
        });
        self.focus = Focus::Title;
    }

    fn edit_form(&mut self, e: &Event, note: String, delete_only: bool) {
        self.selected = e.date;
        self.shown = (e.date.0, e.date.1);
        self.form = Some(Form {
            id: e.id,
            title: e.title.clone(),
            date: e.date,
            start: e.start,
            end: e.end,
            color: e.color,
            remind: e.remind,
            note,
            delete_only,
            confirm_delete: delete_only,
        });
        self.focus = if delete_only {
            Focus::None
        } else {
            Focus::Title
        };
    }

    /// Claude's answer to the AI bar: shown in the form, nothing is saved yet.
    pub fn ai_result(
        &mut self,
        gfx: &Gfx,
        result: std::result::Result<String, String>,
        ev: &Events,
    ) {
        self.busy = false;
        match result {
            Err(msg) => self.ai_note = msg,
            Ok(json) => match events::parse_ai(&json, ev) {
                events::Proposal::Nothing(note) => self.ai_note = note,
                events::Proposal::Create(e) | events::Proposal::Update(e) => {
                    self.ask.clear();
                    self.ai_note.clear();
                    let note = "Propuesta de Claude: revísala y pulsa Guardar.".to_string();
                    self.edit_form(&e, note, false);
                }
                events::Proposal::Delete(id) => {
                    if let Some(e) = ev.get(id).cloned() {
                        self.ask.clear();
                        self.ai_note.clear();
                        self.edit_form(&e, "Claude propone borrar este evento.".into(), true);
                    }
                }
            },
        }
        self.draw(gfx, ev);
    }

    pub fn act(&mut self, gfx: &Gfx, act: Act, ev: &mut Events) -> Outcome {
        let mut out = Outcome::None;
        if !matches!(act, Act::Delete)
            && let Some(f) = &mut self.form
        {
            f.confirm_delete = f.delete_only;
        }
        match act {
            Act::Previous => self.shown = calendar::add_months(self.shown.0, self.shown.1, -1),
            Act::Next => self.shown = calendar::add_months(self.shown.0, self.shown.1, 1),
            Act::Today => {
                let (now, _) = today();
                self.shown = (now.0, now.1);
                self.selected = now;
                if let Some(f) = &mut self.form {
                    f.date = now;
                }
            }
            Act::Day(d) => {
                self.selected = (self.shown.0, self.shown.1, d);
                // With the form open, picking a day moves the event there.
                if let Some(f) = &mut self.form
                    && !f.delete_only
                {
                    f.date = self.selected;
                }
            }
            Act::New => {
                let (now, minute) = today();
                let start = if self.selected == now && minute < 23 * 60 {
                    (minute / 60 + 1) * 60
                } else {
                    18 * 60
                };
                self.new_form(start);
            }
            Act::Slot(m) => self.new_form(m),
            Act::Event(id) => {
                if let Some(e) = ev.get(id).cloned() {
                    self.edit_form(&e, String::new(), false);
                }
            }
            Act::Ask => self.focus = Focus::Ask,
            Act::AskSend => out = self.send_ask(),
            Act::Title => self.focus = Focus::Title,
            Act::StartDown | Act::StartUp | Act::EndDown | Act::EndUp => {
                if let Some(f) = &mut self.form {
                    let up = matches!(act, Act::StartUp | Act::EndUp);
                    let step = |t: u32| -> u32 {
                        if up {
                            (t / STEP * STEP + STEP).min(24 * 60)
                        } else {
                            t.saturating_sub(1) / STEP * STEP
                        }
                    };
                    if matches!(act, Act::StartDown | Act::StartUp) {
                        let len = f.end.saturating_sub(f.start);
                        f.start = step(f.start).min(24 * 60 - STEP);
                        f.end = (f.start + len).min(24 * 60);
                    } else {
                        f.end = step(f.end).max(f.start + STEP).min(24 * 60);
                    }
                }
            }
            Act::Color(c) => {
                if let Some(f) = &mut self.form {
                    f.color = c;
                }
            }
            Act::Remind => {
                if let Some(f) = &mut self.form {
                    f.remind = !f.remind;
                }
            }
            Act::Cancel => {
                self.form = None;
                self.focus = Focus::None;
            }
            Act::Save => out = self.save(ev),
            Act::Delete => {
                if let Some(f) = &mut self.form {
                    if f.id == 0 {
                        self.form = None;
                    } else if f.confirm_delete {
                        ev.remove(f.id);
                        crate::log!("Evento borrado del calendario");
                        self.form = None;
                        out = Outcome::Changed;
                    } else {
                        f.confirm_delete = true;
                    }
                }
            }
        }
        self.draw(gfx, ev);
        out
    }

    fn save(&mut self, ev: &mut Events) -> Outcome {
        let Some(f) = &self.form else {
            return Outcome::None;
        };
        if f.delete_only {
            return Outcome::None;
        }
        let title = if f.title.trim().is_empty() {
            "Evento".to_string()
        } else {
            f.title.trim().to_string()
        };
        let e = Event {
            id: f.id,
            title,
            date: f.date,
            start: f.start,
            end: f.end.max(f.start),
            color: f.color,
            remind: f.remind,
        };
        self.selected = e.date;
        ev.upsert(e);
        crate::log!("Evento guardado en el calendario");
        self.form = None;
        self.focus = Focus::None;
        Outcome::Changed
    }

    fn send_ask(&mut self) -> Outcome {
        let text = self.ask.trim().to_string();
        if text.is_empty() || self.busy {
            return Outcome::None;
        }
        self.busy = true;
        self.ai_note.clear();
        Outcome::Ask(text)
    }

    /// Shown under the AI bar (a missing key, an error...).
    pub fn set_note(&mut self, gfx: &Gfx, note: &str, ev: &Events) {
        self.busy = false;
        self.ai_note = note.to_string();
        self.draw(gfx, ev);
    }

    pub fn on_char(&mut self, gfx: &Gfx, c: u32, ev: &Events) {
        let text = match self.focus {
            Focus::Ask => &mut self.ask,
            Focus::Title => match &mut self.form {
                Some(f) if !f.delete_only => &mut f.title,
                _ => return,
            },
            Focus::None => return,
        };
        match c {
            0x08 => {
                text.pop();
            }
            0x7F => text.clear(),
            0x16 => {
                if let Some(p) = crate::winutil::paste_text() {
                    text.extend(p.chars().filter(|c| !c.is_control()));
                }
            }
            c if c >= 0x20 => {
                if let Some(ch) = char::from_u32(c) {
                    text.push(ch);
                }
            }
            _ => return,
        }
        let max = if self.focus == Focus::Ask { 200 } else { 80 };
        if text.chars().count() > max {
            *text = text.chars().take(max).collect();
        }
        self.draw(gfx, ev);
    }

    /// Enter and Escape. Escape closes the form first, then the calendar.
    pub fn on_key(&mut self, gfx: &Gfx, vk: u16, ev: &mut Events) -> Outcome {
        match VIRTUAL_KEY(vk) {
            VK_ESCAPE => {
                if self.form.is_some() {
                    self.form = None;
                    self.focus = Focus::None;
                    self.draw(gfx, ev);
                    Outcome::None
                } else if self.focus == Focus::Ask && !self.ask.is_empty() {
                    self.ask.clear();
                    self.draw(gfx, ev);
                    Outcome::None
                } else {
                    Outcome::Close
                }
            }
            VK_RETURN => match self.focus {
                Focus::Ask if self.form.is_none() => {
                    let out = self.send_ask();
                    self.draw(gfx, ev);
                    out
                }
                _ if self.form.is_some() => self.act(gfx, Act::Save, ev),
                _ => Outcome::None,
            },
            _ => Outcome::None,
        }
    }

    /// Mouse wheel: changes month over the month, the time over the time fields.
    pub fn wheel(&mut self, gfx: &Gfx, x: i32, y: i32, delta: i32, ev: &mut Events) {
        let up = delta > 0;
        match self.act_at(x, y) {
            Some(Act::StartDown | Act::StartUp) => {
                self.act(gfx, if up { Act::StartUp } else { Act::StartDown }, ev);
            }
            Some(Act::EndDown | Act::EndUp) => {
                self.act(gfx, if up { Act::EndUp } else { Act::EndDown }, ev);
            }
            _ if (x as f32) < (PAD + LEFT_W) * self.scale => {
                self.act(gfx, if up { Act::Previous } else { Act::Next }, ev);
            }
            _ => {}
        }
    }

    pub fn act_at(&self, x: i32, y: i32) -> Option<Act> {
        let (x, y) = (x as f32, y as f32);
        let hit = self
            .hits
            .iter()
            .find(|(r, _)| x >= r.left && x < r.right && y >= r.top && y < r.bottom)
            .map(|h| h.1)?;
        if let Act::Slot(_) = hit {
            let (top, _, h0, per_hour) = self.agenda;
            let hour = h0 + ((y - top) / per_hour).max(0.0) as u32;
            return Some(Act::Slot(hour.min(23) * 60));
        }
        Some(hit)
    }

    pub fn hover(&mut self, gfx: &Gfx, x: i32, y: i32, ev: &Events) {
        let h = self.act_at(x, y).map(|a| match a {
            Act::Slot(_) => Act::Slot(0),
            a => a,
        });
        if h != self.hover {
            self.hover = h;
            self.draw(gfx, ev);
        }
    }

    pub fn draw(&mut self, gfx: &Gfx, ev: &Events) {
        let Some(s) = &self.surface else { return };
        let mut hits: Vec<(D2D_RECT_F, Act)> = Vec::new();
        let mut agenda = self.agenda;
        let res = gfx.draw(s, |dc| {
            if let Err(e) = self.paint(gfx, dc, ev, &mut hits, &mut agenda) {
                crate::log!("Error al pintar el calendario: {e}");
            }
        });
        if let Err(e) = res {
            crate::log!("Error al dibujar el calendario: {e}");
        }
        self.hits = hits;
        self.agenda = agenda;
    }

    fn paint(
        &self,
        gfx: &Gfx,
        dc: &ID2D1DeviceContext,
        ev: &Events,
        hits: &mut Vec<(D2D_RECT_F, Act)>,
        agenda: &mut (f32, f32, u32, f32),
    ) -> Result<()> {
        let p = |v: f32| (v * self.scale).round();
        let (wf, hf) = (p(W), p(H));
        let t = unsafe { GetLocalTime() };
        let (now, minute) = today();
        let (year, month) = self.shown;
        let on_today = (year, month) == (now.0, now.1);
        let hover = self.hover;
        let fg = gfx.brush(th::text(1.0))?;
        let soft = gfx.brush(th::soft(1.0))?;
        let faint = gfx.brush(th::faint(1.0))?;
        let well = gfx.brush(th::ink(0.05))?;
        let hov = gfx.brush(th::ink(0.10))?;
        let line = gfx.brush(th::ink(0.08))?;
        let border = gfx.brush(th::ink(0.12))?;
        let accent = gfx.brush(th::accent(1.0))?;
        let accent_soft = gfx.brush(th::accent(0.18))?;
        let accent_line = gfx.brush(th::accent(0.55))?;
        let on_accent = gfx.brush(th::on_accent(1.0))?;
        let red = gfx.brush(color(1.0, 0.478, 0.478, 1.0))?;
        // Event blocks are pastel: dark text reads on them in both themes.
        let on_event = gfx.brush(color(0.08, 0.07, 0.12, 1.0))?;
        let small = gfx.text_format(p(13.0), DWRITE_FONT_WEIGHT_NORMAL)?;
        let big = gfx.text_format(p(20.0), DWRITE_FONT_WEIGHT_SEMI_BOLD)?;
        let title_f = gfx.text_format(p(14.0), DWRITE_FONT_WEIGHT_SEMI_BOLD)?;
        let head = gfx.text_format(p(11.0), DWRITE_FONT_WEIGHT_NORMAL)?;
        let tiny = gfx.text_format(p(11.0), DWRITE_FONT_WEIGHT_NORMAL)?;
        let day_f = gfx.text_format(p(12.0), DWRITE_FONT_WEIGHT_NORMAL)?;
        let day_bold = gfx.text_format(p(12.0), DWRITE_FONT_WEIGHT_BOLD)?;
        let button = gfx.text_format(p(12.0), DWRITE_FONT_WEIGHT_SEMI_BOLD)?;
        let field = gfx.text_format(p(13.0), DWRITE_FONT_WEIGHT_NORMAL)?;
        let event_f = gfx.text_format(p(12.0), DWRITE_FONT_WEIGHT_SEMI_BOLD)?;
        let event_time = gfx.text_format(p(11.0), DWRITE_FONT_WEIGHT_NORMAL)?;
        let icons = gfx.icon_format(p(11.0))?;
        let label_r = gfx.text_format(p(10.0), DWRITE_FONT_WEIGHT_NORMAL)?;
        unsafe {
            for f in [&head, &day_f, &day_bold, &button] {
                f.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;
            }
            label_r.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_TRAILING)?;
            for f in [&event_f, &field, &small, &tiny] {
                let sign = gfx.dwrite.CreateEllipsisTrimmingSign(f)?;
                let trim = DWRITE_TRIMMING {
                    granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
                    ..Default::default()
                };
                f.SetTrimming(&trim, &sign)?;
            }
        }
        let text = |s: &str, f: &IDWriteTextFormat, r: D2D_RECT_F, b: &ID2D1SolidColorBrush| unsafe {
            let w: Vec<u16> = s.encode_utf16().collect();
            dc.DrawText(
                &w,
                f,
                &r,
                b,
                D2D1_DRAW_TEXT_OPTIONS_CLIP | D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT,
                DWRITE_MEASURING_MODE_NATURAL,
            );
        };
        let fill = |r: D2D_RECT_F, radius: f32, b: &ID2D1SolidColorBrush| unsafe {
            dc.FillRoundedRectangle(&rrect(r, radius), b);
        };
        let stroke = |r: D2D_RECT_F, radius: f32, b: &ID2D1SolidColorBrush| unsafe {
            dc.DrawRoundedRectangle(&rrect(r, radius), b, 1.0, None);
        };
        // A plain button; `primary` uses the accent colour.
        let button_at = |hits: &mut Vec<(D2D_RECT_F, Act)>,
                         r: D2D_RECT_F,
                         label: &str,
                         act: Act,
                         primary: bool,
                         danger: bool| {
            if primary {
                fill(r, p(8.0), &accent);
                text(label, &button, r, &on_accent);
            } else {
                if hover == Some(act) {
                    fill(r, p(8.0), &hov);
                }
                stroke(r, p(8.0), &border);
                text(label, &button, r, if danger { &red } else { &fg });
            }
            hits.push((r, act));
        };

        // Panel.
        let panel = rect(0.5, 0.5, wf - 0.5, hf - 0.5);
        fill(panel, p(14.0), &gfx.brush(th::surface(0.98))?);
        stroke(panel, p(14.0), &line);

        // Left: today and the month.
        let (x0, x1) = (p(PAD), p(PAD + LEFT_W));
        let mut y = p(PAD);
        let weekday = [
            "Domingo",
            "Lunes",
            "Martes",
            "Miércoles",
            "Jueves",
            "Viernes",
            "Sábado",
        ][(t.wDayOfWeek as usize) % 7];
        text(weekday, &small, rect(x0, y, x1, y + p(18.0)), &soft);
        let date = format!(
            "{} de {} de {}",
            now.2,
            calendar::MONTHS[(now.1 as usize).saturating_sub(1) % 12].to_lowercase(),
            now.0
        );
        text(&date, &big, rect(x0, y + p(18.0), x1, y + p(46.0)), &fg);
        y += p(58.0);
        let title = format!(
            "{} {}",
            calendar::MONTHS[(month as usize).saturating_sub(1) % 12],
            year
        );
        text(
            &title,
            &title_f,
            rect(x0, y, x1 - p(66.0), y + p(28.0)),
            &fg,
        );
        for (i, (glyph, act)) in [("\u{E76B}", Act::Previous), ("\u{E76C}", Act::Next)]
            .into_iter()
            .enumerate()
        {
            let bx = x1 - p(28.0) * (2 - i) as f32 - p(4.0) * (1 - i) as f32;
            let r = rect(bx, y, bx + p(28.0), y + p(28.0));
            fill(r, p(8.0), if hover == Some(act) { &hov } else { &well });
            text(glyph, &icons, r, &fg);
            hits.push((r, act));
        }
        y += p(38.0);
        let cw = (x1 - x0) / 7.0;
        for (i, d) in calendar::WEEK.iter().enumerate() {
            let cx = x0 + cw * i as f32;
            text(d, &head, rect(cx, y, cx + cw, y + p(20.0)), &soft);
        }
        y += p(24.0);
        let with_events = ev.days_in_month(year, month);
        let weeks = calendar::weeks(year, month) as usize;
        for (i, (n, inside)) in calendar::grid(year, month)
            .into_iter()
            .take(weeks * 7)
            .enumerate()
        {
            let cx = x0 + cw * (i % 7) as f32;
            let cy = y + p(CELL) * (i / 7) as f32;
            let r = rect(
                cx + p(2.0),
                cy + p(1.0),
                cx + cw - p(2.0),
                cy + p(CELL) - p(1.0),
            );
            let is_today = inside && on_today && n == now.2;
            let is_sel = inside && (year, month, n) == self.selected;
            if is_sel {
                fill(r, p(8.0), &accent);
            } else if is_today {
                fill(r, p(8.0), &accent_soft);
            } else if inside && hover == Some(Act::Day(n)) {
                fill(r, p(8.0), &hov);
            }
            let (f, b) = if is_sel {
                (&day_bold, &on_accent)
            } else if is_today {
                (&day_bold, &fg)
            } else if inside {
                (&day_f, &fg)
            } else {
                (&day_f, &faint)
            };
            text(
                &n.to_string(),
                f,
                rect(r.left, r.top, r.right, r.bottom - p(4.0)),
                b,
            );
            if inside && with_events & (1u64 << n) != 0 {
                let c = (r.left + r.right) / 2.0;
                let dot = D2D1_ELLIPSE {
                    point: v(c, r.bottom - p(5.0)),
                    radiusX: p(2.0),
                    radiusY: p(2.0),
                };
                unsafe { dc.FillEllipse(&dot, if is_sel { &on_accent } else { &accent }) };
            }
            if inside {
                hits.push((r, Act::Day(n)));
            }
        }
        let grid_bottom = y + p(CELL) * weeks as f32;
        if !on_today {
            let r = rect(x0, grid_bottom + p(10.0), x1, grid_bottom + p(42.0));
            button_at(hits, r, "Volver a hoy", Act::Today, false, false);
        }
        text(
            "Los días con un puntito tienen eventos.",
            &tiny,
            rect(x0, hf - p(PAD) - p(18.0), x1, hf - p(PAD)),
            &faint,
        );

        // Separator.
        let sx = p(PAD + LEFT_W + 8.0);
        unsafe {
            dc.DrawLine(v(sx, p(PAD)), v(sx, hf - p(PAD)), &line, 1.0, None);
        }

        // Right column.
        let (rx0, rx1) = (p(PAD + LEFT_W + 16.0), wf - p(PAD));
        let caret = |x: f32, cy: f32| unsafe {
            dc.DrawLine(
                v(x + 1.0, cy - p(8.0)),
                v(x + 1.0, cy + p(8.0)),
                &accent,
                p(1.5),
                None,
            );
        };
        if let Some(f) = &self.form {
            let mut y = p(PAD);
            let header = if f.delete_only {
                "Borrar evento"
            } else if f.id == 0 {
                "Nuevo evento"
            } else {
                "Editar evento"
            };
            text(header, &title_f, rect(rx0, y, rx1, y + p(28.0)), &fg);
            y += p(30.0);
            if !f.note.is_empty() {
                text(&f.note, &tiny, rect(rx0, y, rx1, y + p(18.0)), &accent);
            }
            y += p(26.0);
            // Title.
            text("Título", &tiny, rect(rx0, y, rx1, y + p(16.0)), &soft);
            y += p(18.0);
            let fr = rect(rx0, y, rx1, y + p(34.0));
            fill(fr, p(9.0), &well);
            stroke(
                fr,
                p(9.0),
                if self.focus == Focus::Title {
                    &accent_line
                } else {
                    &border
                },
            );
            let tr = rect(fr.left + p(12.0), fr.top, fr.right - p(12.0), fr.bottom);
            if f.title.is_empty() && self.focus != Focus::Title {
                text("Stream, clase, cita…", &field, tr, &faint);
            } else {
                text(&f.title, &field, tr, &fg);
            }
            if self.focus == Focus::Title {
                let cx = (tr.left + gfx.text_width(&f.title, &field)).min(tr.right);
                caret(cx, (fr.top + fr.bottom) / 2.0);
            }
            if !f.delete_only {
                hits.push((fr, Act::Title));
            }
            y += p(46.0);
            // Day.
            text(
                "Día",
                &tiny,
                rect(rx0, y, rx0 + p(40.0), y + p(28.0)),
                &soft,
            );
            let wd = events::WEEKDAYS[calendar::weekday(f.date.0, f.date.1, f.date.2) as usize % 7];
            let dm = calendar::MONTHS[(f.date.1 as usize).saturating_sub(1) % 12].to_lowercase();
            text(
                &format!("{wd} {} de {dm}", f.date.2),
                &field,
                rect(rx0 + p(44.0), y, rx1, y + p(28.0)),
                &fg,
            );
            y += p(28.0);
            if !f.delete_only {
                text(
                    "Para cambiarlo, elige otro día en el mes.",
                    &tiny,
                    rect(rx0 + p(44.0), y - p(4.0), rx1, y + p(12.0)),
                    &faint,
                );
            }
            y += p(20.0);
            // Times.
            let stepper = |x: f32, value: u32, down: Act, up: Act, hits: &mut Vec<_>| {
                let r = rect(x, y, x + p(132.0), y + p(30.0));
                fill(r, p(8.0), &well);
                let l = rect(r.left, r.top, r.left + p(26.0), r.bottom);
                let rr = rect(r.right - p(26.0), r.top, r.right, r.bottom);
                if !f.delete_only {
                    for (b, act, glyph) in [(l, down, "\u{E76B}"), (rr, up, "\u{E76C}")] {
                        if hover == Some(act) {
                            fill(b, p(8.0), &hov);
                        }
                        text(glyph, &icons, b, &soft);
                        hits.push((b, act));
                    }
                }
                text(
                    &events::time_12(value),
                    &button,
                    rect(l.right, r.top, rr.left, r.bottom),
                    &fg,
                );
            };
            text("De", &tiny, rect(rx0, y, rx0 + p(40.0), y + p(30.0)), &soft);
            stepper(rx0 + p(44.0), f.start, Act::StartDown, Act::StartUp, hits);
            let ax = rx0 + p(44.0 + 132.0);
            text("a", &tiny, rect(ax, y, ax + p(22.0), y + p(30.0)), &soft);
            stepper(
                ax + p(22.0),
                f.end.max(f.start),
                Act::EndDown,
                Act::EndUp,
                hits,
            );
            y += p(44.0);
            // Colour.
            text(
                "Color",
                &tiny,
                rect(rx0, y, rx0 + p(44.0), y + p(24.0)),
                &soft,
            );
            for (i, (_, (r, g, b))) in events::COLORS.iter().enumerate() {
                let cx = rx0 + p(56.0) + p(30.0) * i as f32;
                let cy = y + p(12.0);
                let brush = gfx.brush(color(
                    *r as f32 / 255.0,
                    *g as f32 / 255.0,
                    *b as f32 / 255.0,
                    1.0,
                ))?;
                let dot = D2D1_ELLIPSE {
                    point: v(cx, cy),
                    radiusX: p(10.0),
                    radiusY: p(10.0),
                };
                unsafe {
                    dc.FillEllipse(&dot, &brush);
                    if f.color == i {
                        let ring = D2D1_ELLIPSE {
                            point: v(cx, cy),
                            radiusX: p(13.0),
                            radiusY: p(13.0),
                        };
                        dc.DrawEllipse(&ring, &fg, p(2.0), None);
                    }
                }
                if !f.delete_only {
                    hits.push((
                        rect(cx - p(14.0), cy - p(14.0), cx + p(14.0), cy + p(14.0)),
                        Act::Color(i),
                    ));
                }
            }
            y += p(40.0);
            // Reminder switch.
            let row = rect(rx0, y, rx1, y + p(30.0));
            text("Avisar 10 min antes", &field, row, &fg);
            let sw = rect(rx1 - p(40.0), y + p(6.0), rx1, y + p(24.0));
            fill(sw, p(9.0), if f.remind { &accent } else { &border });
            let kx = if f.remind {
                sw.right - p(9.0)
            } else {
                sw.left + p(9.0)
            };
            let knob = D2D1_ELLIPSE {
                point: v(kx, (sw.top + sw.bottom) / 2.0),
                radiusX: p(7.0),
                radiusY: p(7.0),
            };
            unsafe {
                dc.FillEllipse(&knob, if f.remind { &on_accent } else { &fg });
            }
            if !f.delete_only {
                hits.push((row, Act::Remind));
            }
            // Buttons.
            let by = hf - p(PAD) - p(32.0);
            let save = rect(rx1 - p(96.0), by, rx1, by + p(32.0));
            let cancel = rect(save.left - p(104.0), by, save.left - p(8.0), by + p(32.0));
            if f.delete_only {
                let label = "Borrar";
                fill(save, p(8.0), &gfx.brush(th::bad(0.9))?);
                text(label, &button, save, &on_event);
                hits.push((save, Act::Delete));
            } else {
                button_at(hits, save, "Guardar", Act::Save, true, false);
            }
            button_at(hits, cancel, "Cancelar", Act::Cancel, false, false);
            if f.id != 0 && !f.delete_only {
                let del = rect(rx0, by, rx0 + p(118.0), by + p(32.0));
                let label = if f.confirm_delete {
                    "¿Seguro? Borrar"
                } else {
                    "Borrar"
                };
                button_at(hits, del, label, Act::Delete, false, true);
            }
            return Ok(());
        }

        // Agenda: title and "new event".
        let mut y = p(PAD);
        text(
            &day_title(self.selected, now),
            &title_f,
            rect(rx0, y, rx1 - p(124.0), y + p(28.0)),
            &fg,
        );
        button_at(
            hits,
            rect(rx1 - p(118.0), y, rx1, y + p(28.0)),
            "+ Nuevo evento",
            Act::New,
            true,
            false,
        );
        y += p(36.0);
        // AI bar.
        let ab = rect(rx0, y, rx1, y + p(34.0));
        fill(ab, p(10.0), &well);
        stroke(
            ab,
            p(10.0),
            if self.focus == Focus::Ask {
                &accent_line
            } else {
                &border
            },
        );
        text(
            "✨",
            &field,
            rect(ab.left + p(10.0), ab.top, ab.left + p(30.0), ab.bottom),
            &fg,
        );
        let has_text = !self.ask.trim().is_empty();
        let send = rect(
            ab.right - p(66.0),
            ab.top + p(4.0),
            ab.right - p(4.0),
            ab.bottom - p(4.0),
        );
        let tr = rect(
            ab.left + p(36.0),
            ab.top,
            if has_text && !self.busy {
                send.left - p(6.0)
            } else {
                ab.right - p(10.0)
            },
            ab.bottom,
        );
        if self.busy {
            text("Pensando…", &field, tr, &soft);
        } else if self.ask.is_empty() && self.focus != Focus::Ask {
            text(
                "Escribe como hablas: «clase el miércoles a las 3»",
                &field,
                tr,
                &faint,
            );
        } else {
            text(&self.ask, &field, tr, &fg);
        }
        if self.focus == Focus::Ask && !self.busy {
            let cx = (tr.left + gfx.text_width(&self.ask, &field)).min(tr.right);
            caret(cx, (ab.top + ab.bottom) / 2.0);
        }
        hits.push((ab, Act::Ask));
        if has_text && !self.busy {
            fill(send, p(7.0), &accent);
            text("Enviar", &button, send, &on_accent);
            // Pushed before the bar's own hit would be found first: put it in front.
            hits.insert(hits.len() - 1, (send, Act::AskSend));
        }
        y += p(38.0);
        if !self.ai_note.is_empty() {
            text(
                &self.ai_note,
                &tiny,
                rect(rx0 + p(4.0), y, rx1, y + p(18.0)),
                &soft,
            );
        }

        // Hours.
        let day = ev.on_day(self.selected);
        let h0 = day.iter().map(|e| e.start / 60).min().unwrap_or(8).min(8);
        let h1 = day
            .iter()
            .map(|e| e.end.div_ceil(60))
            .max()
            .unwrap_or(23)
            .clamp(23, 24);
        let (top, bottom) = (p(AGENDA_TOP) + p(8.0), hf - p(PAD) - p(4.0));
        let per_hour = (bottom - top) / (h1 - h0).max(1) as f32;
        *agenda = (top, bottom, h0, per_hour);
        let lx = rx0 + p(52.0);
        hits.push((rect(lx, top, rx1, bottom), Act::Slot(0)));
        let every = if per_hour >= p(24.0) { 1 } else { 2 };
        for h in (h0..=h1).filter(|h| (h - h0) % every == 0) {
            let ly = top + per_hour * (h - h0) as f32;
            text(
                &hour_label(h),
                &label_r,
                rect(rx0, ly - p(8.0), lx - p(8.0), ly + p(8.0)),
                &faint,
            );
            unsafe { dc.DrawLine(v(lx, ly), v(rx1, ly), &line, 1.0, None) };
        }
        let lanes = events::lanes(&day);
        for (e, (lane, n)) in day.iter().zip(lanes) {
            let ey0 = top + per_hour * (e.start as f32 / 60.0 - h0 as f32);
            let ey1 = (top + per_hour * (e.end as f32 / 60.0 - h0 as f32)).max(ey0 + p(18.0));
            let lw = (rx1 - lx - p(4.0)) / n as f32;
            let r = rect(
                lx + p(4.0) + lw * lane as f32,
                ey0 + 1.0,
                lx + p(4.0) + lw * (lane + 1) as f32 - p(3.0),
                ey1 - 1.0,
            );
            let (cr, cg, cb) = events::COLORS[e.color % events::COLORS.len()].1;
            let alpha = if hover == Some(Act::Event(e.id)) {
                0.85
            } else {
                1.0
            };
            let b = gfx.brush(color(
                cr as f32 / 255.0,
                cg as f32 / 255.0,
                cb as f32 / 255.0,
                alpha,
            ))?;
            fill(r, p(7.0), &b);
            let inner = rect(
                r.left + p(8.0),
                r.top + p(2.0),
                r.right - p(6.0),
                r.bottom - p(2.0),
            );
            if r.bottom - r.top >= p(36.0) {
                text(
                    &e.title,
                    &event_f,
                    rect(inner.left, inner.top, inner.right, inner.top + p(17.0)),
                    &on_event,
                );
                text(
                    &e.time_range(),
                    &event_time,
                    rect(
                        inner.left,
                        inner.top + p(16.0),
                        inner.right,
                        inner.top + p(32.0),
                    ),
                    &on_event,
                );
            } else {
                text(
                    &format!("{} · {}", e.title, events::time_12(e.start)),
                    &event_f,
                    inner,
                    &on_event,
                );
            }
            // Event hits go before the agenda's own.
            hits.insert(hits.len() - 1, (r, Act::Event(e.id)));
        }
        if day.is_empty() {
            text(
                "Nada ese día. ¡Día libre!",
                &button,
                rect(lx, top, rx1, bottom),
                &faint,
            );
        }
        if self.selected == now && (h0 * 60..=h1 * 60).contains(&minute) {
            let ny = top + per_hour * (minute as f32 / 60.0 - h0 as f32);
            unsafe {
                dc.DrawLine(v(lx, ny), v(rx1, ny), &red, p(1.5), None);
                let dot = D2D1_ELLIPSE {
                    point: v(lx, ny),
                    radiusX: p(4.0),
                    radiusY: p(4.0),
                };
                dc.FillEllipse(&dot, &red);
            }
        }
        Ok(())
    }
}
