//! The "isla": a small black pill at the top centre of the main monitor (like a
//! phone notch). At rest it shows the song that is playing or the time; it grows for
//! a moment when the song or the volume changes; with the mouse over it, it grows
//! into the dashboard. While a window is maximized it slides to the top of the side
//! bar and only opens with a click. It only redraws when something changes; the
//! timer runs only during its short animations.

use crate::gfx::*;
use crate::winutil::*;
use std::sync::Arc;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::Graphics::Gdi::HMONITOR;
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::Result;

pub const TIMER_ANIM: usize = 1;
pub const TIMER_FLASH: usize = 2;
const ANIM: Duration = Duration::from_millis(340);
const FLASH_MS: u32 = 2000;
const REMINDER_MS: u32 = 7000;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Flash {
    Song,
    Volume(u32, bool),
    /// A calendar reminder (its text is in `reminder`); shows even when docked.
    Reminder,
}

/// What an animation step finished.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Done {
    /// Grown to the dashboard's place: show the dashboard now.
    Expanded,
    Settled,
}

type Rect = (f32, f32, f32, f32);

pub struct Island {
    pub hwnd: HWND,
    surface: Option<Surface>,
    pub monitor: HMONITOR,
    scale: f32,
    pub docked: bool,
    asleep: bool,
    /// Waking up: the next surface slides in from the edge.
    slide_in: bool,
    /// Animations off (light mode).
    still: bool,
    /// Hidden behind the open dashboard.
    pub expanded: bool,
    expanding: bool,
    title: String,
    artist: String,
    playing: bool,
    cover: Option<(Arc<Vec<u8>>, ID2D1Bitmap1)>,
    flash: Option<Flash>,
    reminder: String,
    cur: Rect,
    from: Rect,
    to: Rect,
    anim_start: Option<Instant>,
}

fn lerp(a: Rect, b: Rect, t: f32) -> Rect {
    (
        a.0 + (b.0 - a.0) * t,
        a.1 + (b.1 - a.1) * t,
        a.2 + (b.2 - a.2) * t,
        a.3 + (b.3 - a.3) * t,
    )
}

/// Ease out with a slight overshoot, like the mockup.
fn ease(t: f32) -> f32 {
    let c1 = 1.2;
    let c3 = c1 + 1.0;
    1.0 + c3 * (t - 1.0).powi(3) + c1 * (t - 1.0).powi(2)
}

impl Island {
    pub fn new(hwnd: HWND, monitor: HMONITOR) -> Island {
        let mut i = Island {
            hwnd,
            surface: None,
            monitor,
            scale: monitor_scale(monitor),
            docked: false,
            asleep: true,
            slide_in: false,
            still: false,
            expanded: false,
            expanding: false,
            title: String::new(),
            artist: String::new(),
            playing: false,
            cover: None,
            flash: None,
            reminder: String::new(),
            cur: (0.0, 0.0, 0.0, 0.0),
            from: (0.0, 0.0, 0.0, 0.0),
            to: (0.0, 0.0, 0.0, 0.0),
            anim_start: None,
        };
        i.cur = i.compact_rect();
        i
    }

    fn px(&self, v: f32) -> f32 {
        (v * self.scale).round()
    }

    pub fn scale(&self) -> f32 {
        self.scale
    }

    pub fn set_monitor(&mut self, gfx: &Gfx, monitor: HMONITOR) {
        self.monitor = monitor;
        self.scale = monitor_scale(monitor);
        self.anim_start = None;
        self.cur = self.compact_rect();
        if !self.asleep && !self.expanded {
            self.apply(gfx);
        }
    }

    pub fn set_still(&mut self, still: bool) {
        self.still = still;
    }

    /// Where the island rests now (physical pixels).
    fn compact_rect(&self) -> Rect {
        let (mon, _) = monitor_rects(self.monitor);
        if self.is_docked() {
            return (
                mon.left as f32 + self.px(4.0),
                mon.top as f32 + self.px(10.0),
                self.px(40.0),
                self.px(44.0),
            );
        }
        let w = match self.flash {
            Some(Flash::Song | Flash::Reminder) => 340.0,
            Some(Flash::Volume(..)) => 240.0,
            None if !self.title.is_empty() => 270.0,
            None => 150.0,
        };
        let (w, h) = (self.px(w), self.px(36.0));
        let x = ((mon.left + mon.right) as f32 - w) / 2.0;
        (x.round(), mon.top as f32, w, h)
    }

    /// Where the dashboard goes when the island opens: (x, y) of its top-left corner.
    pub fn dash_origin(&self, w: i32) -> (i32, i32) {
        let (mon, _) = monitor_rects(self.monitor);
        if self.docked {
            (
                mon.left + self.px(58.0) as i32,
                mon.top + self.px(10.0) as i32,
            )
        } else {
            ((mon.left + mon.right - w) / 2, mon.top)
        }
    }

    fn go_to(&mut self, gfx: &Gfx, target: Rect) {
        if self.still || self.asleep {
            self.cur = target;
            self.anim_start = None;
            if !self.asleep {
                self.apply(gfx);
            }
            if self.expanding {
                // No animation: the caller checks `finish_now`.
                self.anim_start = None;
            }
            return;
        }
        self.from = self.cur;
        self.to = target;
        self.anim_start = Some(Instant::now());
        unsafe {
            SetTimer(Some(self.hwnd), TIMER_ANIM, 15, None);
        }
        self.apply(gfx);
    }

    /// One animation frame; returns what finished, if anything.
    pub fn step(&mut self, gfx: &Gfx) -> Option<Done> {
        let start = self.anim_start?;
        let t = (start.elapsed().as_secs_f32() / ANIM.as_secs_f32()).min(1.0);
        self.cur = lerp(self.from, self.to, ease(t));
        // The overshoot of the easing must never cross into a neighbouring monitor.
        let (mon, _) = monitor_rects(self.monitor);
        let (l, t0, r, b) = (
            mon.left as f32,
            mon.top as f32,
            mon.right as f32,
            mon.bottom as f32,
        );
        let (mut x, mut y, w, h) = self.cur;
        let (w, h) = (w.min(r - l), h.min(b - t0));
        x = x.clamp(l, r - w);
        y = y.clamp(t0, b - h);
        self.cur = (x, y, w, h);
        if t >= 1.0 {
            self.cur = self.to;
            self.anim_start = None;
            unsafe {
                let _ = KillTimer(Some(self.hwnd), TIMER_ANIM);
            }
        }
        self.apply(gfx);
        if self.anim_start.is_none() {
            return Some(self.finish());
        }
        None
    }

    fn finish(&mut self) -> Done {
        if self.expanding {
            self.expanding = false;
            self.expanded = true;
            // Stays visible until the dashboard is on screen (see `hide_under_dash`).
            Done::Expanded
        } else {
            Done::Settled
        }
    }

    /// Awake and resting: hovering or clicking it may grow it into the dashboard.
    pub fn can_expand(&self) -> bool {
        !self.asleep && !self.expanding && !self.expanded
    }

    /// The dashboard grows out of the island (a compositor animation) and the island
    /// stays where it is, quiet while the dashboard is open.
    pub fn set_open(&mut self, open: bool) {
        self.expanding = false;
        self.expanded = open;
    }

    /// Screen centre of the island: where the dashboard grows from and goes back to.
    pub fn center(&self) -> (i32, i32) {
        let mut r = windows::Win32::Foundation::RECT::default();
        unsafe {
            let _ = GetWindowRect(self.hwnd, &mut r);
        }
        ((r.left + r.right) / 2, (r.top + r.bottom) / 2)
    }

    /// Moves to wherever it should rest now (after a change of state).
    fn settle(&mut self, gfx: &Gfx) {
        if self.asleep || self.expanded || self.expanding {
            return;
        }
        let target = self.compact_rect();
        if self.anim_start.is_some() {
            self.to = target;
            return;
        }
        if target != self.cur {
            self.go_to(gfx, target);
        } else {
            self.draw(gfx);
        }
    }

    pub fn set_docked(&mut self, gfx: &Gfx, docked: bool) {
        if self.docked != docked {
            self.docked = docked;
            self.settle(gfx);
        }
    }

    pub fn set_asleep(&mut self, gfx: &Gfx, asleep: bool) {
        if self.asleep == asleep {
            return;
        }
        self.asleep = asleep;
        if asleep {
            self.anim_start = None;
            self.expanding = false;
            unsafe {
                let _ = KillTimer(Some(self.hwnd), TIMER_ANIM);
            }
            // Slide into the edge, then the window hides and the GPU memory is freed.
            if let Some(s) = self.surface.take() {
                gfx.retire_with(self.hwnd, s, self.edge_motion());
            }
        } else if !self.expanded {
            self.slide_in = true;
            self.cur = self.compact_rect();
            self.apply(gfx);
        }
    }

    /// New song information. A new song (not the first one) shows for a moment.
    pub fn set_track(&mut self, gfx: &Gfx, track: Option<&crate::media::Track>) {
        let (title, artist, playing, cover) = match track {
            Some(t) => (
                t.title.clone(),
                t.artist.clone(),
                t.playing,
                t.cover.clone(),
            ),
            None => (String::new(), String::new(), false, None),
        };
        let new_song = !title.is_empty() && title != self.title;
        let had_song = !self.title.is_empty();
        let same_cover = match (&self.cover, &cover) {
            (Some((a, _)), Some(b)) => Arc::ptr_eq(a, b),
            (None, None) => true,
            _ => false,
        };
        if !same_cover {
            let max = self.px(48.0) as u32;
            self.cover = cover.and_then(|bytes| gfx.image_bitmap(&bytes, max).map(|b| (bytes, b)));
        }
        let changed = title != self.title || artist != self.artist || playing != self.playing;
        self.title = title;
        self.artist = artist;
        self.playing = playing;
        if new_song && had_song && !self.docked {
            self.start_flash(Flash::Song);
        }
        if changed || !same_cover {
            self.settle(gfx);
        }
    }

    pub fn flash_volume(&mut self, gfx: &Gfx, volume: u32, muted: bool) {
        if self.docked {
            return;
        }
        self.start_flash(Flash::Volume(volume, muted));
        self.settle(gfx);
    }

    fn start_flash(&mut self, f: Flash) {
        // A reminder is not cut short by a song or a volume change.
        if self.flash == Some(Flash::Reminder) && f != Flash::Reminder {
            return;
        }
        let ms = if f == Flash::Reminder {
            REMINDER_MS
        } else {
            FLASH_MS
        };
        self.flash = Some(f);
        unsafe {
            SetTimer(Some(self.hwnd), TIMER_FLASH, ms, None);
        }
    }

    /// Docked on the bar, unless a reminder brings it out for a moment.
    fn is_docked(&self) -> bool {
        self.docked && self.flash != Some(Flash::Reminder)
    }

    /// A calendar reminder: the island comes out to the top centre for a few seconds,
    /// also when it rests on the bar.
    pub fn flash_reminder(&mut self, gfx: &Gfx, text: String) {
        if self.asleep || self.expanded || self.expanding {
            return;
        }
        self.reminder = text;
        self.start_flash(Flash::Reminder);
        self.settle(gfx);
    }

    pub fn end_flash(&mut self, gfx: &Gfx) {
        unsafe {
            let _ = KillTimer(Some(self.hwnd), TIMER_FLASH);
        }
        if self.flash.take().is_some() {
            self.settle(gfx);
        }
    }

    /// Once a minute: the time may be showing.
    pub fn minute(&mut self, gfx: &Gfx) {
        if !self.asleep && !self.expanded && self.anim_start.is_none() {
            self.draw(gfx);
        }
    }

    fn apply(&mut self, gfx: &Gfx) {
        let (x, y, w, h) = self.cur;
        let (w, h) = (w.round().max(1.0) as i32, h.round().max(1.0) as i32);
        unsafe {
            let _ = SetWindowPos(
                self.hwnd,
                Some(HWND_TOPMOST),
                x.round() as i32,
                y.round() as i32,
                w,
                h,
                SWP_NOACTIVATE | SWP_SHOWWINDOW,
            );
        }
        match &mut self.surface {
            Some(s) => {
                let _ = s.resize(w as u32, h as u32);
            }
            None => match gfx.surface(self.hwnd, w as u32, h as u32) {
                Ok(s) => {
                    if std::mem::take(&mut self.slide_in)
                        && let Motion::Slide(dx, dy) = self.edge_motion()
                    {
                        gfx.slide_in(&s, dx, dy);
                    }
                    self.surface = Some(s);
                }
                Err(e) => {
                    crate::log!("No pude crear la superficie de la isla: {e}");
                    return;
                }
            },
        }
        self.draw(gfx);
    }

    /// Towards the edge it hangs from: up, or left when docked on the side bar.
    fn edge_motion(&self) -> Motion {
        let (_, _, w, h) = self.cur;
        if self.is_docked() {
            Motion::Slide(-w, 0.0)
        } else {
            Motion::Slide(0.0, -h)
        }
    }

    fn draw(&self, gfx: &Gfx) {
        let Some(s) = &self.surface else { return };
        let (_, _, w, h) = self.cur;
        let p = |v: f32| (v * self.scale).round();
        let animating = self.anim_start.is_some();
        let docked = self.is_docked();
        // Hanging from the top edge: only the lower corners are round.
        let hanging =
            !docked && !self.expanding && self.cur.1 <= monitor_rects(self.monitor).0.top as f32;
        let t = unsafe { GetLocalTime() };
        let h12 = crate::config::CLOCK_12H.load(std::sync::atomic::Ordering::Relaxed);
        let res = gfx.draw(s, |dc| {
            let paint = || -> Result<()> {
                // Growing into the dashboard: take its colour.
                let growing = self.expanding;
                let bg = if growing {
                    gfx.brush(th::surface(0.98))?
                } else if docked && !animating {
                    // Resting on the bar: a soft tint of it, not a separate box.
                    gfx.brush(th::ink(0.07))?
                } else {
                    gfx.brush(th::surface3(1.0))?
                };
                let fg = gfx.brush(th::text(1.0))?;
                let soft = gfx.brush(th::soft(1.0))?;
                let accent = gfx.brush(th::accent(1.0))?;
                let track_b = gfx.brush(th::ink(0.14))?;
                let radius = if docked || self.expanding || (animating && !hanging) {
                    p(14.0)
                } else {
                    h / 2.0
                };
                unsafe {
                    let body = if hanging {
                        rect(0.0, -radius, w, h)
                    } else {
                        rect(0.0, 0.0, w, h)
                    };
                    dc.FillRoundedRectangle(&rrect(body, radius), &bg);
                }
                if animating || growing {
                    if growing {
                        // Placeholders of the dashboard's content appear as it grows.
                        let (uw, uh) = crate::dashpanel::PANEL_UNITS;
                        let grown = (w / self.to.2.max(1.0)).min(h / self.to.3.max(1.0));
                        let alpha = ((grown - 0.55) / 0.45).clamp(0.0, 1.0);
                        crate::dashpanel::draw_skeleton(dc, gfx, w / uw, h / uh, alpha);
                    }
                    return Ok(());
                }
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
                // Equalizer-like bars (still: they show "playing", not the sound).
                let bars = |cx: f32, cy: f32, n: usize| {
                    let heights = [0.55, 1.0, 0.7, 0.85];
                    let (bw, gap, full) = (p(3.0), p(2.0), p(14.0));
                    let total = n as f32 * bw + (n - 1) as f32 * gap;
                    for (i, k) in heights.iter().take(n).enumerate() {
                        let bh = if self.playing { full * k } else { p(3.0) };
                        let x = cx - total / 2.0 + i as f32 * (bw + gap);
                        let r = rect(x, cy + full / 2.0 - bh, x + bw, cy + full / 2.0);
                        unsafe { dc.FillRoundedRectangle(&rrect(r, p(1.5)), &accent) };
                    }
                };
                let center = gfx.text_format(p(13.0), DWRITE_FONT_WEIGHT_SEMI_BOLD)?;
                unsafe { center.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)? };
                if docked {
                    if self.playing {
                        bars(w / 2.0, h / 2.0, 3);
                    } else {
                        let (hour, suffix) = crate::config::clock_hour(t.wHour, h12);
                        let f = gfx.text_format(p(11.0), DWRITE_FONT_WEIGHT_SEMI_BOLD)?;
                        let f2 = gfx.text_format(p(9.0), DWRITE_FONT_WEIGHT_NORMAL)?;
                        unsafe {
                            f.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;
                            f2.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;
                        }
                        let time = format!("{hour}:{:02}", t.wMinute);
                        match suffix {
                            Some(sfx) => {
                                draw(
                                    &time,
                                    &f,
                                    rect(0.0, h / 2.0 - p(13.0), w, h / 2.0 + p(1.0)),
                                    &fg,
                                );
                                draw(
                                    sfx,
                                    &f2,
                                    rect(0.0, h / 2.0 + p(1.0), w, h / 2.0 + p(13.0)),
                                    &soft,
                                );
                            }
                            None => draw(&time, &f, rect(0.0, 0.0, w, h), &fg),
                        }
                    }
                    return Ok(());
                }
                match self.flash {
                    Some(Flash::Reminder) => {
                        let icons = gfx.icon_format(p(14.0))?;
                        // Alarm clock glyph (Segoe Fluent Icons).
                        draw("\u{EA8F}", &icons, rect(p(12.0), 0.0, p(36.0), h), &accent);
                        let text = gfx.text_format(p(13.0), DWRITE_FONT_WEIGHT_SEMI_BOLD)?;
                        unsafe {
                            let sign = gfx.dwrite.CreateEllipsisTrimmingSign(&text)?;
                            let trim = DWRITE_TRIMMING {
                                granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
                                ..Default::default()
                            };
                            text.SetTrimming(&trim, &sign)?;
                        }
                        draw(
                            &self.reminder,
                            &text,
                            rect(p(40.0), 0.0, w - p(16.0), h),
                            &fg,
                        );
                    }
                    Some(Flash::Volume(v, muted)) => {
                        let icons = gfx.icon_format(p(14.0))?;
                        let glyph = crate::audiopanel::volume_glyph(Some(v), muted);
                        draw(glyph, &icons, rect(p(10.0), 0.0, p(36.0), h), &fg);
                        let (l, r) = (p(44.0), w - p(46.0));
                        let cy = h / 2.0;
                        unsafe {
                            let tr = rect(l, cy - p(2.0), r, cy + p(2.0));
                            dc.FillRoundedRectangle(&rrect(tr, p(2.0)), &track_b);
                            let fill = rect(l, tr.top, l + (r - l) * v as f32 / 100.0, tr.bottom);
                            dc.FillRoundedRectangle(
                                &rrect(fill, p(2.0)),
                                if muted { &soft } else { &accent },
                            );
                        }
                        let num = gfx.text_format(p(12.0), DWRITE_FONT_WEIGHT_NORMAL)?;
                        unsafe { num.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_TRAILING)? };
                        draw(&v.to_string(), &num, rect(r, 0.0, w - p(14.0), h), &soft);
                    }
                    _ if !self.title.is_empty() => {
                        // Cover, song (and artist while it is new), bars.
                        let cs = p(22.0);
                        let cr = rect(p(10.0), (h - cs) / 2.0, p(10.0) + cs, (h + cs) / 2.0);
                        unsafe {
                            match &self.cover {
                                Some((_, bmp)) => {
                                    dc.DrawBitmap(
                                        bmp,
                                        Some(&cr),
                                        1.0,
                                        D2D1_INTERPOLATION_MODE_HIGH_QUALITY_CUBIC,
                                        None,
                                        None,
                                    );
                                }
                                None => {
                                    dc.FillRoundedRectangle(&rrect(cr, p(6.0)), &track_b);
                                    let icons = gfx.icon_format(p(11.0))?;
                                    draw("\u{E8D6}", &icons, cr, &accent);
                                }
                            }
                        }
                        let text = gfx.text_format(p(13.0), DWRITE_FONT_WEIGHT_SEMI_BOLD)?;
                        unsafe {
                            let sign = gfx.dwrite.CreateEllipsisTrimmingSign(&text)?;
                            let trim = DWRITE_TRIMMING {
                                granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
                                ..Default::default()
                            };
                            text.SetTrimming(&trim, &sign)?;
                        }
                        let label = if self.flash == Some(Flash::Song) && !self.artist.is_empty() {
                            format!("{} · {}", self.title, self.artist)
                        } else {
                            self.title.clone()
                        };
                        draw(
                            &label,
                            &text,
                            rect(cr.right + p(10.0), 0.0, w - p(40.0), h),
                            &fg,
                        );
                        bars(w - p(22.0), h / 2.0, 4);
                    }
                    _ => {
                        let time = crate::config::clock_text(t.wHour, t.wMinute, h12);
                        draw(&time, &center, rect(0.0, 0.0, w, h), &fg);
                    }
                }
                Ok(())
            };
            if let Err(e) = paint() {
                crate::log!("Error al pintar la isla: {e}");
            }
        });
        if let Err(e) = res {
            crate::log!("Error al dibujar la isla: {e}");
        }
    }
}
