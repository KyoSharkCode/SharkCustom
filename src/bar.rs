//! "Ola" bar: it grows out of a screen edge with inward curves where it meets the edge.
//! When a window is maximized on its monitor the wave rises to cover the whole edge.
//! On the main monitor the bar ends with the tray button and a stacked clock. Bars on secondary monitors can
//! hide behind a small tab and come out on hover.
//!
//! Everything is laid out in "canonical" coordinates (x = distance from the edge,
//! y = position along the edge) and mapped to the real edge when drawing.

use crate::apps::{self, PinnedApp, Running};
use crate::gamemode::Level;
use crate::gfx::*;
use crate::layout::{Edge, Mode};
use crate::winutil::*;
use std::time::Instant;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::Graphics::Gdi::{
    CombineRgn, CreateRectRgn, DeleteObject, HMONITOR, HRGN, RGN_OR, SetWindowRgn,
};
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::UI::Input::KeyboardAndMouse::{TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::Result;
use windows_numerics::{Matrix3x2, Vector2};

/// The tray panel is open (the bar's "^" button then points down).
pub static TRAY_OPEN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Volume shown on the bar's speaker (0-100; above 100 = no output device).
pub static VOLUME: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(101);
pub static MUTED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// Network shown on the bar: 0 offline, 1 cable, 2 Wi-Fi.
pub static NETWORK: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);

pub const TIMER_ANIM: usize = 7;
pub const TIMER_COLLAPSE: usize = 8;
const ANIM_MS: f32 = 220.0;

/// Shared data every bar needs to draw.
pub struct Ctx<'a> {
    pub gfx: &'a Gfx,
    pub logo: &'a crate::logo::Logo,
    pub apps: &'a [PinnedApp],
    pub running: &'a Running,
    /// Windows asking for attention.
    pub attention: &'a std::collections::HashSet<isize>,
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Logo,
    Sep,
    App(usize),
    /// Gamepad that lights up in performance (light) mode.
    Perf,
    /// Waves that light up while "En directo" is on.
    Live,
    /// Speaker: opens the audio panel; the wheel changes the volume.
    Volume,
    /// Network status: opens Windows' network panel.
    Net,
    /// "^" button that opens the tray panel (foot of the main bar).
    Tray,
    /// Stacked clock (foot of the main bar).
    Clock,
    /// Notifications (above the clock).
    Bell,
    /// Thin strip at the very foot: shows the desktop, like Windows' corner.
    Desktop,
}

pub enum Click {
    None,
    Menu(i32, i32),
    /// The tray button: screen point beside it (left, bottom) for the panel.
    Tray(i32, i32),
    /// The speaker: same anchor for the audio panel.
    Volume(i32, i32),
    /// The network icon: same anchor for the network panel.
    Net(i32, i32),
    /// The clock: same anchor for the calendar.
    Clock(i32, i32),
    /// The bell: Windows' notification centre.
    Bell,
    /// The space at the top where the island rests while docked.
    Island,
}

pub struct Bar {
    pub hwnd: HWND,
    surface: Option<Surface>,
    pub monitor: HMONITOR,
    pub edge: Edge,
    pub mode: Mode,
    pub primary: bool,
    mon: RECT,
    scale: f32,
    opacity: f32,
    show_status: bool,
    /// Always covers its whole edge (no wave).
    full: bool,
    /// Tray button and clock at the foot (visible bar on the main monitor).
    foot: bool,
    /// The island rests at the top of this bar: keep that space free.
    island_slot: bool,
    pub level: Level,
    /// "En directo" is on.
    live: bool,
    /// Pinned and other apps, to lay out again when a status icon comes or goes.
    n_apps: (usize, usize),
    elems: Vec<(Kind, D2D_RECT_F)>,
    content: f32,
    rise: f32,
    rise_from: f32,
    rise_target: f32,
    expand: f32,
    expand_from: f32,
    expand_target: f32,
    anim_start: Option<Instant>,
    hover: Option<usize>,
    tracking: bool,
}

fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

fn v(x: f32, y: f32) -> Vector2 {
    Vector2 { X: x, Y: y }
}

impl Bar {
    pub fn new(
        hwnd: HWND,
        cfg: &crate::config::Config,
        monitor: HMONITOR,
        mode: Mode,
        edge: Edge,
        primary: bool,
        (n_pinned, n_extra): (usize, usize),
    ) -> Bar {
        let (mon, _) = monitor_rects(monitor);
        let hidden = mode == Mode::Hidden;
        // Visible bars always cover their whole edge (the floating "wave" is gone).
        let full = mode == Mode::Visible;
        let r0 = if full { 1.0 } else { 0.0 };
        let mut b = Bar {
            hwnd,
            surface: None,
            monitor,
            edge,
            mode,
            primary,
            mon,
            scale: monitor_scale(monitor),
            opacity: cfg.opacity(),
            show_status: cfg.apariencia.mostrar_estado && primary,
            full,
            // Every visible bar is the same full bar, foot included.
            foot: mode == Mode::Visible,
            island_slot: primary && full && edge == Edge::Left && cfg.isla.mostrar,
            level: Level::Normal,
            live: false,
            n_apps: (n_pinned, n_extra),
            elems: Vec::new(),
            content: 0.0,
            rise: r0,
            rise_from: r0,
            rise_target: r0,
            expand: if hidden { 0.0 } else { 1.0 },
            expand_from: 0.0,
            expand_target: if hidden { 0.0 } else { 1.0 },
            anim_start: None,
            hover: None,
            tracking: false,
        };
        b.layout(n_pinned, n_extra);
        b
    }

    /// The list of apps changed (a program opened or closed): lay out again and redraw.
    pub fn set_apps(&mut self, n_pinned: usize, n_extra: usize, ctx: &Ctx) {
        self.hover = None;
        self.layout(n_pinned, n_extra);
        if self.surface.is_some() {
            self.update_region();
            self.draw(ctx);
        }
    }

    /// This bar carries the tray button and clock at its foot.
    pub fn foot(&self) -> bool {
        self.foot
    }

    /// DPI this bar was laid out for.
    pub fn dpi(&self) -> u32 {
        (self.scale * 96.0).round() as u32
    }

    fn px(&self, v: f32) -> f32 {
        (v * self.scale).round()
    }

    /// Width of the bar body (across the edge).
    pub fn body(&self) -> f32 {
        self.px(48.0)
    }

    fn radius(&self) -> f32 {
        self.px(18.0)
    }

    fn across(&self) -> f32 {
        self.body() + self.radius()
    }

    fn along(&self) -> f32 {
        match self.edge {
            Edge::Bottom => (self.mon.right - self.mon.left) as f32,
            _ => (self.mon.bottom - self.mon.top) as f32,
        }
    }

    /// Thickness to reserve on the edge so maximized windows lean on the bar.
    pub fn reserve(&self) -> i32 {
        self.body() as i32
    }

    /// Status icons shown now, top to bottom (only those that are on).
    fn status_icons(&self) -> Vec<Kind> {
        if !self.show_status {
            return Vec::new();
        }
        let mut v = Vec::new();
        if self.level == Level::Light {
            v.push(Kind::Perf);
        }
        if self.live {
            v.push(Kind::Live);
        }
        v
    }

    fn layout(&mut self, n_pinned: usize, n_extra: usize) {
        self.n_apps = (n_pinned, n_extra);
        let (pad, item, gap, sep) = (self.px(6.0), self.px(36.0), self.px(4.0), self.px(13.0));
        let mut kinds = vec![Kind::Logo, Kind::Sep];
        kinds.extend((0..n_pinned).map(Kind::App));
        if n_pinned > 0 && n_extra > 0 {
            kinds.push(Kind::Sep);
        }
        kinds.extend((n_pinned..n_pinned + n_extra).map(Kind::App));
        // Status icons go after the apps, unless the foot (below) carries them.
        if !(self.foot && self.full) {
            kinds.extend(self.status_icons());
        }
        // Wave bar: the tray button and clock close the block. Full bar: they sit at
        // the foot of the edge (added below).
        if self.foot && !self.full {
            kinds.extend([
                Kind::Sep,
                Kind::Volume,
                Kind::Net,
                Kind::Tray,
                Kind::Bell,
                Kind::Clock,
            ]);
        }
        // The docked island sits at the top (10 px down, 44 px tall): start below it.
        let mut pos = if self.island_slot {
            self.px(10.0 + 44.0 + 8.0)
        } else {
            pad
        };
        let mut raw = Vec::new();
        for (i, k) in kinds.iter().enumerate() {
            if i > 0 && *k != Kind::Sep && kinds[i - 1] != Kind::Sep {
                pos += gap;
            }
            let len = match k {
                Kind::Sep => sep,
                Kind::Tray | Kind::Perf | Kind::Live | Kind::Volume | Kind::Net | Kind::Bell => {
                    self.px(28.0)
                }
                Kind::Clock => {
                    if crate::config::CLOCK_12H.load(std::sync::atomic::Ordering::Relaxed) {
                        self.px(88.0)
                    } else {
                        self.px(76.0)
                    }
                }
                _ => item,
            };
            raw.push((*k, pos, len));
            pos += len;
        }
        self.content = pos + pad;
        let start = if self.full {
            0.0
        } else {
            ((self.along() - self.content) / 2.0).round()
        };
        self.elems = raw
            .into_iter()
            .map(|(k, p, len)| (k, rect(pad, start + p, pad + item, start + p + len)))
            .collect();
        if self.foot && self.full {
            let (clock, tray) = (self.px(76.0), self.px(28.0));
            let desk = self.px(10.0);
            let desk_top = self.along() - pad - desk;
            self.elems.push((
                Kind::Desktop,
                rect(pad, desk_top, pad + item, desk_top + desk),
            ));
            let clock_top = desk_top - gap - clock;
            let bell_top = clock_top - gap - tray;
            let tray_top = bell_top - gap - tray;
            let net_top = tray_top - gap - tray;
            let vol_top = net_top - gap - tray;
            let sep_top = vol_top - sep;
            // Status icons right above the speaker and the network.
            let mut y = sep_top;
            for k in self.status_icons().into_iter().rev() {
                y -= gap + tray;
                self.elems.push((k, rect(pad, y, pad + item, y + tray)));
            }
            self.elems
                .push((Kind::Volume, rect(pad, vol_top, pad + item, vol_top + tray)));
            self.elems
                .push((Kind::Net, rect(pad, net_top, pad + item, net_top + tray)));
            self.elems
                .push((Kind::Sep, rect(pad, sep_top, pad + item, sep_top + sep)));
            self.elems
                .push((Kind::Tray, rect(pad, tray_top, pad + item, tray_top + tray)));
            self.elems
                .push((Kind::Bell, rect(pad, bell_top, pad + item, bell_top + tray)));
            self.elems.push((
                Kind::Clock,
                rect(pad, clock_top, pad + item, clock_top + clock),
            ));
        }
    }

    /// Canonical rect -> window rect.
    fn map(&self, r: D2D_RECT_F) -> D2D_RECT_F {
        let a = self.across();
        match self.edge {
            Edge::Left => r,
            Edge::Right => rect(a - r.right, r.top, a - r.left, r.bottom),
            Edge::Bottom => rect(r.top, a - r.right, r.bottom, a - r.left),
        }
    }

    fn transform(&self) -> Matrix3x2 {
        let a = self.across();
        match self.edge {
            Edge::Left => Matrix3x2 {
                M11: 1.0,
                M12: 0.0,
                M21: 0.0,
                M22: 1.0,
                M31: 0.0,
                M32: 0.0,
            },
            Edge::Right => Matrix3x2 {
                M11: -1.0,
                M12: 0.0,
                M21: 0.0,
                M22: 1.0,
                M31: a,
                M32: 0.0,
            },
            Edge::Bottom => Matrix3x2 {
                M11: 0.0,
                M12: -1.0,
                M21: 1.0,
                M22: 0.0,
                M31: 0.0,
                M32: a,
            },
        }
    }

    fn window_size(&self) -> (i32, i32) {
        let (a, l) = (self.across() as i32, self.along() as i32);
        match self.edge {
            Edge::Bottom => (l, a),
            _ => (a, l),
        }
    }

    /// Body span along the edge for the current rise.
    fn span(&self) -> (f32, f32) {
        let c = self.along() / 2.0;
        let (top, bottom) = (c - self.content / 2.0, c + self.content / 2.0);
        (
            lerp(top, 0.0, self.rise),
            lerp(bottom, self.along(), self.rise),
        )
    }

    fn slide(&self) -> f32 {
        if self.mode == Mode::Hidden {
            -(1.0 - self.expand) * (self.body() + 2.0)
        } else {
            0.0
        }
    }

    fn update_region(&self) {
        let c = self.along() / 2.0;
        // Canonical rects that make up the clickable area.
        let mut parts = Vec::with_capacity(3);
        if self.mode == Mode::Hidden && self.expand <= 0.001 {
            parts.push(rect(
                0.0,
                c - self.px(40.0),
                self.px(10.0),
                c + self.px(40.0),
            ));
        } else {
            let (t, b) = self.span();
            let r = self.radius();
            parts.push(rect(
                0.0,
                (t - r).max(0.0),
                self.body(),
                (b + r).min(self.along()),
            ));
            if self.rise > 0.5 {
                // Risen: the inward curves only exist at both ends, so only those
                // corners may catch clicks; the rest of the strip belongs to the
                // window underneath.
                let (x1, x2) = (self.body(), self.across());
                parts.push(rect(x1, t, x2, (t + r).min(b)));
                parts.push(rect(x1, (b - r).max(t), x2, b));
            }
        }
        unsafe {
            let mut rgn: Option<HRGN> = None;
            for p in parts {
                let m = self.map(p);
                let part = CreateRectRgn(
                    m.left as i32,
                    m.top as i32,
                    m.right.ceil() as i32,
                    m.bottom.ceil() as i32,
                );
                rgn = Some(match rgn {
                    None => part,
                    Some(acc) => {
                        CombineRgn(Some(acc), Some(acc), Some(part), RGN_OR);
                        let _ = DeleteObject(part.into());
                        acc
                    }
                });
            }
            SetWindowRgn(self.hwnd, rgn, true);
        }
    }

    /// Positions the window on its edge, creates its surface and draws it.
    pub fn wake(&mut self, ctx: &Ctx) {
        let (w, h) = self.window_size();
        let (x, y) = match self.edge {
            Edge::Left => (self.mon.left, self.mon.top),
            Edge::Right => (self.mon.right - w, self.mon.top),
            Edge::Bottom => (self.mon.left, self.mon.bottom - h),
        };
        unsafe {
            let _ = SetWindowPos(self.hwnd, Some(HWND_TOPMOST), x, y, w, h, SWP_NOACTIVATE);
        }
        if self.surface.is_none() {
            match ctx.gfx.surface(self.hwnd, w as u32, h as u32) {
                Ok(s) => {
                    // Comes out of the screen edge.
                    if let Motion::Slide(dx, dy) = self.edge_motion() {
                        ctx.gfx.slide_in(&s, dx, dy);
                    }
                    self.surface = Some(s);
                }
                Err(e) => crate::log!("No pude crear la superficie de la barra: {e}"),
            }
        }
        self.update_region();
        unsafe {
            let _ = ShowWindow(self.hwnd, SW_SHOWNOACTIVATE);
        }
        self.draw(ctx);
    }

    /// Direction into the screen edge.
    fn edge_motion(&self) -> Motion {
        let a = self.across();
        match self.edge {
            Edge::Left => Motion::Slide(-a, 0.0),
            Edge::Right => Motion::Slide(a, 0.0),
            Edge::Bottom => Motion::Slide(0.0, a),
        }
    }

    /// Slides the bar into the screen edge, then hides it and frees its GPU buffers.
    pub fn sleep(&mut self, gfx: &Gfx) {
        unsafe {
            let _ = KillTimer(Some(self.hwnd), TIMER_ANIM);
        }
        if let Some(s) = self.surface.take() {
            gfx.retire_with(self.hwnd, s, self.edge_motion());
        }
        self.hover = None;
        self.anim_start = None;
        self.rise = self.rise_target;
        self.expand = self.expand_target;
    }

    pub fn is_awake(&self) -> bool {
        self.surface.is_some()
    }

    pub fn is_risen(&self) -> bool {
        self.rise_target >= 1.0
    }

    pub fn set_level(&mut self, level: Level, ctx: &Ctx) {
        if self.level != level {
            self.level = level;
            self.relayout(ctx);
        }
    }

    pub fn set_live(&mut self, live: bool, ctx: &Ctx) {
        if self.live != live {
            self.live = live;
            self.relayout(ctx);
        }
    }

    fn relayout(&mut self, ctx: &Ctx) {
        let (p, e) = self.n_apps;
        self.set_apps(p, e, ctx);
    }

    /// A window got maximized (or stopped being maximized) on this monitor.
    pub fn set_risen(&mut self, risen: bool, ctx: &Ctx) {
        if self.mode != Mode::Visible || self.full {
            return;
        }
        let t = if risen { 1.0 } else { 0.0 };
        if self.rise_target != t {
            self.rise_target = t;
            self.start_anim(ctx);
        }
    }

    fn set_expanded(&mut self, on: bool, ctx: &Ctx) {
        let t = if on { 1.0 } else { 0.0 };
        if self.expand_target != t {
            self.expand_target = t;
            self.start_anim(ctx);
        }
    }

    fn start_anim(&mut self, ctx: &Ctx) {
        if !self.is_awake() || self.level == Level::Light {
            // No animations in light mode: jump to the end.
            self.rise = self.rise_target;
            self.expand = self.expand_target;
            self.update_region();
            self.draw(ctx);
            return;
        }
        self.rise_from = self.rise;
        self.expand_from = self.expand;
        self.anim_start = Some(Instant::now());
        // Grow the hit region first so the shape is never clipped while it moves.
        let (r, e) = (self.rise, self.expand);
        self.rise = self.rise.max(self.rise_target);
        self.expand = self.expand.max(self.expand_target);
        self.update_region();
        self.rise = r;
        self.expand = e;
        unsafe {
            SetTimer(Some(self.hwnd), TIMER_ANIM, 10, None);
        }
    }

    pub fn anim_step(&mut self, ctx: &Ctx) {
        let Some(start) = self.anim_start else {
            unsafe {
                let _ = KillTimer(Some(self.hwnd), TIMER_ANIM);
            }
            return;
        };
        let p = (start.elapsed().as_secs_f32() * 1000.0 / ANIM_MS).min(1.0);
        let e = 1.0 - (1.0 - p).powi(3);
        self.rise = lerp(self.rise_from, self.rise_target, e);
        self.expand = lerp(self.expand_from, self.expand_target, e);
        if p >= 1.0 {
            self.anim_start = None;
            unsafe {
                let _ = KillTimer(Some(self.hwnd), TIMER_ANIM);
            }
            self.update_region();
        }
        self.draw(ctx);
    }

    pub fn draw(&self, ctx: &Ctx) {
        let Some(s) = &self.surface else { return };
        if let Err(e) = ctx.gfx.draw(s, |dc| {
            if let Err(e) = self.paint(ctx, dc) {
                crate::log!("Error al pintar la barra: {e}");
            }
        }) {
            crate::log!("Error al dibujar la barra: {e}");
        }
    }

    fn paint(&self, ctx: &Ctx, dc: &ID2D1DeviceContext) -> Result<()> {
        let gfx = ctx.gfx;
        let (ar, ag, ab) = crate::theme::get().accent;
        let base = |a: f32| th::surface(a);
        let dx = self.slide();
        let (top, bottom) = self.span();
        let c = self.along() / 2.0;
        unsafe {
            dc.SetTransform(&self.transform());
            if self.rise < 1.0 && (self.mode != Mode::Hidden || self.expand > 0.0) {
                let g = self.grown(gfx, top, bottom, dx)?;
                dc.FillGeometry(&g, &gfx.brush(base(self.opacity))?, None);
            }
            if self.rise > 0.85 {
                let a = ((self.rise - 0.85) / 0.15).min(1.0);
                // Opaque when risen: a see-through bar would take the colour of
                // whatever is behind it (wallpaper beside it, the window under the
                // curves) and the curves would look like a dark gap.
                let g = self.risen(gfx)?;
                let o = lerp(self.opacity, 1.0, a);
                dc.FillGeometry(&g, &gfx.brush(base(o * a))?, None);
            }
            if self.mode == Mode::Hidden && self.expand < 1.0 {
                let k = 1.0 - self.expand;
                let tab = rect(
                    -self.px(7.0),
                    c - self.px(28.0),
                    self.px(7.0),
                    c + self.px(28.0),
                );
                dc.FillRoundedRectangle(&rrect(tab, self.px(7.0)), &gfx.brush(base(0.9 * k))?);
                dc.DrawRoundedRectangle(
                    &rrect(tab, self.px(7.0)),
                    &gfx.brush(th::ink(0.25 * k))?,
                    1.0,
                    None,
                );
            }
            dc.SetTransform(&Matrix3x2 {
                M11: 1.0,
                M12: 0.0,
                M21: 0.0,
                M22: 1.0,
                M31: 0.0,
                M32: 0.0,
            });
        }

        let alpha = if self.mode == Mode::Hidden {
            self.expand
        } else {
            1.0
        };
        if alpha < 0.05 {
            return Ok(());
        }
        let hover = gfx.brush(th::ink(0.08 * alpha))?;
        let accent = gfx.brush(color(ar, ag, ab, alpha))?;
        let accent_soft = gfx.brush(color(ar, ag, ab, 0.2 * alpha))?;
        let line = gfx.brush(th::ink(0.14 * alpha))?;
        let text = gfx.brush(th::text(alpha))?;
        let item_r = self.px(10.0);
        let shift = |r: D2D_RECT_F| self.map(rect(r.left + dx, r.top, r.right + dx, r.bottom));
        for (i, (kind, cr)) in self.elems.iter().enumerate() {
            let r = shift(*cr);
            let (cx, cy) = ((r.left + r.right) / 2.0, (r.top + r.bottom) / 2.0);
            unsafe {
                match kind {
                    Kind::Sep => {
                        let len = self.px(12.0);
                        let (a, b) = if self.edge == Edge::Bottom {
                            (v(cx, cy - len), v(cx, cy + len))
                        } else {
                            (v(cx - len, cy), v(cx + len, cy))
                        };
                        dc.DrawLine(a, b, &line, 1.0, None);
                    }
                    Kind::Logo => {
                        if self.hover == Some(i) {
                            dc.FillRoundedRectangle(&rrect(r, item_r), &hover);
                        }
                        // The icon a bit smaller than the button, so the hover shows.
                        let k = (r.right - r.left) * 0.09;
                        let ir = rect(r.left + k, r.top + k, r.right - k, r.bottom - k);
                        let _ = crate::logo::draw(
                            dc,
                            gfx,
                            ir,
                            ctx.logo.style,
                            ctx.logo.image.as_ref(),
                            (ar, ag, ab),
                            alpha,
                        );
                    }
                    Kind::App(idx) => {
                        let Some(app) = ctx.apps.get(*idx) else {
                            continue;
                        };
                        if self.hover == Some(i) {
                            dc.FillRoundedRectangle(&rrect(r, item_r), &hover);
                        }
                        let icon = self.px(24.0);
                        let ir = rect(
                            cx - icon / 2.0,
                            cy - icon / 2.0,
                            cx + icon / 2.0,
                            cy + icon / 2.0,
                        );
                        match &app.icon {
                            Some(bmp) => dc.DrawBitmap(
                                bmp,
                                Some(&ir),
                                alpha,
                                D2D1_INTERPOLATION_MODE_HIGH_QUALITY_CUBIC,
                                None,
                                None,
                            ),
                            None => {
                                dc.FillRoundedRectangle(&rrect(ir, self.px(8.0)), &hover);
                                if let Ok(fmt) =
                                    gfx.text_format(self.px(14.0), DWRITE_FONT_WEIGHT_SEMI_BOLD)
                                {
                                    let _ = fmt.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER);
                                    let letter: Vec<u16> = app
                                        .name
                                        .chars()
                                        .take(1)
                                        .collect::<String>()
                                        .to_uppercase()
                                        .encode_utf16()
                                        .collect();
                                    dc.DrawText(
                                        &letter,
                                        &fmt,
                                        &ir,
                                        &text,
                                        D2D1_DRAW_TEXT_OPTIONS_NONE,
                                        DWRITE_MEASURING_MODE_NATURAL,
                                    );
                                }
                            }
                        }
                        let wins = (!app.target.is_empty())
                            .then(|| ctx.running.get(&app.target))
                            .flatten()
                            .map(|w| w.as_slice())
                            .unwrap_or(&[]);
                        let calling = wins.iter().any(|h| ctx.attention.contains(&(h.0 as isize)));
                        if calling {
                            // Asking for attention: warm ring around the icon.
                            dc.DrawRoundedRectangle(
                                &rrect(r, item_r),
                                &gfx.brush(th::warn(alpha))?,
                                self.px(2.0),
                                None,
                            );
                        }
                        if wins.len() > 1 {
                            // Window count, small, in the corner away from the edge.
                            let n: Vec<u16> =
                                wins.len().min(9).to_string().encode_utf16().collect();
                            let d = self.px(13.0);
                            let br = rect(
                                ir.right - d * 0.6,
                                ir.bottom - d * 0.6,
                                ir.right + d * 0.4,
                                ir.bottom + d * 0.4,
                            );
                            dc.FillRoundedRectangle(&rrect(br, d / 2.0), &text);
                            let f = gfx.text_format(self.px(9.0), DWRITE_FONT_WEIGHT_BOLD)?;
                            f.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;
                            f.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
                            dc.DrawText(
                                &n,
                                &f,
                                &br,
                                &gfx.brush(th::surface(alpha))?,
                                D2D1_DRAW_TEXT_OPTIONS_NONE,
                                DWRITE_MEASURING_MODE_NATURAL,
                            );
                        }
                        if !wins.is_empty() {
                            // Running indicator on the side facing the screen edge.
                            let (t, l) = (
                                self.px(3.0),
                                self.px(if wins.len() > 1 { 14.0 } else { 10.0 }),
                            );
                            let o = cr.left + dx - self.px(6.0);
                            let ind = self.map(rect(
                                o,
                                (cr.top + cr.bottom) / 2.0 - l / 2.0,
                                o + t,
                                (cr.top + cr.bottom) / 2.0 + l / 2.0,
                            ));
                            dc.FillRoundedRectangle(&rrect(ind, t / 2.0), &accent);
                        }
                    }
                    Kind::Tray => {
                        let open = TRAY_OPEN.load(std::sync::atomic::Ordering::Relaxed);
                        if open {
                            dc.FillRoundedRectangle(&rrect(r, self.px(8.0)), &accent_soft);
                        } else if self.hover == Some(i) {
                            dc.FillRoundedRectangle(&rrect(r, self.px(8.0)), &hover);
                        }
                        // ">" pointing away from the edge, towards where the panel opens.
                        let (ox, oy) = match self.edge {
                            Edge::Left => (1.0, 0.0),
                            Edge::Right => (-1.0, 0.0),
                            Edge::Bottom => (0.0, -1.0),
                        };
                        let (d, w) = (self.px(2.5), self.px(5.0));
                        let tip = v(cx + ox * d, cy + oy * d);
                        let a = v(cx - ox * d - oy * w, cy - oy * d - ox * w);
                        let b = v(cx - ox * d + oy * w, cy - oy * d + ox * w);
                        let lw = self.px(1.8).max(1.0);
                        let pen = if open { &accent } else { &text };
                        dc.DrawLine(a, tip, pen, lw, None);
                        dc.DrawLine(tip, b, pen, lw, None);
                    }
                    Kind::Clock => {
                        self.paint_clock(gfx, dc, r, alpha)?;
                    }
                    Kind::Desktop => {
                        let on = self.hover == Some(i);
                        if on {
                            dc.FillRoundedRectangle(&rrect(r, self.px(4.0)), &hover);
                        }
                        // A short line across the strip, stronger on hover.
                        let l = self.px(if on { 14.0 } else { 10.0 });
                        let (a, b) = match self.edge {
                            Edge::Bottom => (v(cx, cy - l / 2.0), v(cx, cy + l / 2.0)),
                            _ => (v(cx - l / 2.0, cy), v(cx + l / 2.0, cy)),
                        };
                        let pen = gfx.brush(th::text(if on { 0.8 } else { 0.25 } * alpha))?;
                        dc.DrawLine(a, b, &pen, self.px(2.0).max(1.0), None);
                    }
                    Kind::Bell => {
                        if self.hover == Some(i) {
                            dc.FillRoundedRectangle(&rrect(r, self.px(8.0)), &hover);
                        }
                        let q = |x: f32, y: f32| v(cx + self.px(x), cy + self.px(y));
                        let geo = gfx.factory.CreatePathGeometry()?;
                        let sink = geo.Open()?;
                        sink.BeginFigure(q(-5.0, 3.5), D2D1_FIGURE_BEGIN_HOLLOW);
                        sink.AddLine(q(-5.0, -1.0));
                        sink.AddBezier(&D2D1_BEZIER_SEGMENT {
                            point1: q(-5.0, -4.5),
                            point2: q(-2.5, -6.0),
                            point3: q(0.0, -6.0),
                        });
                        sink.AddBezier(&D2D1_BEZIER_SEGMENT {
                            point1: q(2.5, -6.0),
                            point2: q(5.0, -4.5),
                            point3: q(5.0, -1.0),
                        });
                        sink.AddLine(q(5.0, 3.5));
                        sink.AddLine(q(6.3, 5.0));
                        sink.AddLine(q(-6.3, 5.0));
                        sink.EndFigure(D2D1_FIGURE_END_CLOSED);
                        sink.BeginFigure(q(-1.8, 6.8), D2D1_FIGURE_BEGIN_HOLLOW);
                        sink.AddBezier(&D2D1_BEZIER_SEGMENT {
                            point1: q(-1.3, 8.6),
                            point2: q(1.3, 8.6),
                            point3: q(1.8, 6.8),
                        });
                        sink.EndFigure(D2D1_FIGURE_END_OPEN);
                        sink.Close()?;
                        let b = gfx.brush(th::text(0.9 * alpha))?;
                        dc.DrawGeometry(&geo, &b, self.px(1.4).max(1.0), None);
                    }
                    Kind::Volume | Kind::Net => {
                        use std::sync::atomic::Ordering::Relaxed;
                        if self.hover == Some(i) {
                            dc.FillRoundedRectangle(&rrect(r, self.px(8.0)), &hover);
                        }
                        let (glyph, dim) = if *kind == Kind::Volume {
                            let v = VOLUME.load(Relaxed);
                            let vol = (v <= 100).then_some(v);
                            (
                                crate::audiopanel::volume_glyph(vol, MUTED.load(Relaxed)),
                                vol.is_none(),
                            )
                        } else {
                            match NETWORK.load(Relaxed) {
                                1 => ("\u{E839}", false),
                                2 => ("\u{E701}", false),
                                _ => ("\u{EB55}", true),
                            }
                        };
                        let f = gfx.icon_format(self.px(15.0))?;
                        let b = gfx.brush(th::text(if dim { 0.45 } else { 0.9 } * alpha))?;
                        let g: Vec<u16> = glyph.encode_utf16().collect();
                        dc.DrawText(
                            &g,
                            &f,
                            &rect(
                                r.left - self.px(6.0),
                                r.top,
                                r.right + self.px(6.0),
                                r.bottom,
                            ),
                            &b,
                            D2D1_DRAW_TEXT_OPTIONS_NONE,
                            DWRITE_MEASURING_MODE_NATURAL,
                        );
                    }
                    Kind::Perf => {
                        let f = gfx.icon_format(self.px(16.0))?;
                        let b = gfx.brush(th::warn(alpha))?;
                        let g: Vec<u16> = "\u{E7FC}".encode_utf16().collect();
                        dc.DrawText(
                            &g,
                            &f,
                            &rect(
                                r.left - self.px(6.0),
                                r.top,
                                r.right + self.px(6.0),
                                r.bottom,
                            ),
                            &b,
                            D2D1_DRAW_TEXT_OPTIONS_NONE,
                            DWRITE_MEASURING_MODE_NATURAL,
                        );
                    }
                    Kind::Live => {
                        self.paint_waves(gfx, dc, cx, cy, &gfx.brush(th::bad(alpha))?)?;
                    }
                }
            }
        }

        // Clock at the foot of the risen bar on the main monitor (wave bars only:
        // full bars have their own stacked clock).
        if self.primary && !self.foot && self.rise > 0.5 {
            let a = ((self.rise - 0.5) * 2.0).min(1.0) * alpha;
            let (pad, item, h) = (self.px(6.0), self.px(36.0), self.px(40.0));
            let foot = bottom - pad - h;
            let r = self.map(rect(pad, foot, pad + item, foot + h));
            let t = unsafe { GetLocalTime() };
            const DAYS: [&str; 7] = ["dom", "lun", "mar", "mié", "jue", "vie", "sáb"];
            // Narrow spot: the hour without "a. m."/"p. m." here.
            let h12 = crate::config::CLOCK_12H.load(std::sync::atomic::Ordering::Relaxed);
            let (hour, _) = crate::config::clock_hour(t.wHour, h12);
            let time: Vec<u16> = format!("{hour}:{:02}", t.wMinute).encode_utf16().collect();
            let day: Vec<u16> = format!("{} {}", DAYS[(t.wDayOfWeek as usize) % 7], t.wDay)
                .encode_utf16()
                .collect();
            let b1 = gfx.brush(th::text(a))?;
            let b2 = gfx.brush(th::text(0.7 * a))?;
            let f1 = gfx.text_format(self.px(13.0), DWRITE_FONT_WEIGHT_SEMI_BOLD)?;
            let f2 = gfx.text_format(self.px(10.0), DWRITE_FONT_WEIGHT_NORMAL)?;
            unsafe {
                f1.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;
                f2.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;
                let mid = (r.top + r.bottom) / 2.0;
                let (l, rr) = (r.left - self.px(6.0), r.right + self.px(6.0));
                dc.DrawText(
                    &time,
                    &f1,
                    &rect(l, r.top, rr, mid + self.px(2.0)),
                    &b1,
                    D2D1_DRAW_TEXT_OPTIONS_NONE,
                    DWRITE_MEASURING_MODE_NATURAL,
                );
                dc.DrawText(
                    &day,
                    &f2,
                    &rect(l, mid, rr, r.bottom),
                    &b2,
                    D2D1_DRAW_TEXT_OPTIONS_NONE,
                    DWRITE_MEASURING_MODE_NATURAL,
                );
            }
        }
        Ok(())
    }

    /// Body that stands out from the edge: inward curves at the edge, round outer corners.
    fn grown(&self, gfx: &Gfx, top: f32, bottom: f32, dx: f32) -> Result<ID2D1PathGeometry1> {
        let (r, bw) = (self.radius(), self.body());
        let p = |x: f32, y: f32| v(x + dx, y);
        unsafe {
            let geo = gfx.factory.CreatePathGeometry()?;
            let s = geo.Open()?;
            s.BeginFigure(p(0.0, top - r), D2D1_FIGURE_BEGIN_FILLED);
            s.AddLine(p(0.0, bottom + r));
            s.AddArc(&arc(p(r, bottom), r, D2D1_SWEEP_DIRECTION_CLOCKWISE));
            s.AddLine(p(bw - r, bottom));
            s.AddArc(&arc(
                p(bw, bottom - r),
                r,
                D2D1_SWEEP_DIRECTION_COUNTER_CLOCKWISE,
            ));
            s.AddLine(p(bw, top + r));
            s.AddArc(&arc(
                p(bw - r, top),
                r,
                D2D1_SWEEP_DIRECTION_COUNTER_CLOCKWISE,
            ));
            s.AddLine(p(r, top));
            s.AddArc(&arc(p(0.0, top - r), r, D2D1_SWEEP_DIRECTION_CLOCKWISE));
            s.EndFigure(D2D1_FIGURE_END_CLOSED);
            s.Close()?;
            Ok(geo)
        }
    }

    /// Body covering the whole edge, with inward curves towards the maximized window.
    fn risen(&self, gfx: &Gfx) -> Result<ID2D1PathGeometry1> {
        let (r, bw, l) = (self.radius(), self.body(), self.along());
        unsafe {
            let geo = gfx.factory.CreatePathGeometry()?;
            let s = geo.Open()?;
            s.BeginFigure(v(0.0, 0.0), D2D1_FIGURE_BEGIN_FILLED);
            s.AddLine(v(bw + r, 0.0));
            s.AddArc(&arc(v(bw, r), r, D2D1_SWEEP_DIRECTION_COUNTER_CLOCKWISE));
            s.AddLine(v(bw, l - r));
            s.AddArc(&arc(
                v(bw + r, l),
                r,
                D2D1_SWEEP_DIRECTION_COUNTER_CLOCKWISE,
            ));
            s.AddLine(v(0.0, l));
            s.EndFigure(D2D1_FIGURE_END_CLOSED);
            s.Close()?;
            Ok(geo)
        }
    }

    fn hit(&self, x: i32, y: i32) -> Option<usize> {
        if self.mode == Mode::Hidden && self.expand < 0.99 {
            return None;
        }
        let (x, y) = (x as f32, y as f32);
        self.elems.iter().position(|(k, cr)| {
            let r = self.map(*cr);
            matches!(
                k,
                Kind::Logo
                    | Kind::App(_)
                    | Kind::Tray
                    | Kind::Volume
                    | Kind::Net
                    | Kind::Clock
                    | Kind::Bell
                    | Kind::Desktop
            ) && x >= r.left
                && x < r.right
                && y >= r.top
                && y < r.bottom
        })
    }

    pub fn mouse_move(&mut self, x: i32, y: i32, ctx: &Ctx) {
        if !self.tracking {
            let mut tme = TRACKMOUSEEVENT {
                cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                dwFlags: TME_LEAVE,
                hwndTrack: self.hwnd,
                dwHoverTime: 0,
            };
            unsafe {
                let _ = TrackMouseEvent(&mut tme);
            }
            self.tracking = true;
        }
        if self.mode == Mode::Hidden {
            unsafe {
                let _ = KillTimer(Some(self.hwnd), TIMER_COLLAPSE);
            }
            self.set_expanded(true, ctx);
        }
        let h = self.hit(x, y);
        if h != self.hover {
            self.hover = h;
            self.draw(ctx);
        }
    }

    pub fn mouse_leave(&mut self, ctx: &Ctx) {
        self.tracking = false;
        if self.hover.take().is_some() {
            self.draw(ctx);
        }
        if self.mode == Mode::Hidden {
            unsafe {
                SetTimer(Some(self.hwnd), TIMER_COLLAPSE, 700, None);
            }
        }
    }

    pub fn collapse(&mut self, ctx: &Ctx) {
        unsafe {
            let _ = KillTimer(Some(self.hwnd), TIMER_COLLAPSE);
        }
        if self.hover.is_none() {
            self.set_expanded(false, ctx);
        }
    }

    /// True if the point is on the speaker (for the mouse wheel).
    pub fn volume_at(&self, x: i32, y: i32) -> bool {
        matches!(self.hit(x, y).map(|i| self.elems[i].0), Some(Kind::Volume))
    }

    /// Redraws only if this bar shows the speaker and network (main bar).
    pub fn redraw_status(&self, ctx: &Ctx) {
        if self.foot {
            self.draw(ctx);
        }
    }

    /// Screen rectangle of an app's icon (visible, awake bars only), where minimized
    /// windows of that app should fly to.
    pub fn app_screen_rect(&self, idx: usize) -> Option<RECT> {
        if self.mode != Mode::Visible || !self.is_awake() {
            return None;
        }
        let (_, cr) = self.elems.iter().find(|(k, _)| *k == Kind::App(idx))?;
        let r = self.map(*cr);
        let mut wr = RECT::default();
        unsafe {
            let _ = GetWindowRect(self.hwnd, &mut wr);
        }
        Some(RECT {
            left: wr.left + r.left as i32,
            top: wr.top + r.top as i32,
            right: wr.left + r.right as i32,
            bottom: wr.top + r.bottom as i32,
        })
    }

    /// Index (in the app list) of the app under the point, if any.
    pub fn app_at(&self, x: i32, y: i32) -> Option<usize> {
        match self.hit(x, y).map(|i| self.elems[i].0) {
            Some(Kind::App(i)) => Some(i),
            _ => None,
        }
    }

    /// True when (x, y), in window coordinates, falls on the docked island's space.
    fn on_island_slot(&self, x: i32, y: i32) -> bool {
        if !self.island_slot || self.mode == Mode::Hidden {
            return false;
        }
        let r = self.map(rect(0.0, 0.0, self.body(), self.px(10.0 + 44.0 + 4.0)));
        let (x, y) = (x as f32, y as f32);
        x >= r.left && x < r.right && y >= r.top && y < r.bottom
    }

    pub fn click(&mut self, x: i32, y: i32, ctx: &Ctx) -> Click {
        if self.on_island_slot(x, y) {
            return Click::Island;
        }
        match self.hit(x, y).map(|i| self.elems[i].0) {
            Some(Kind::Logo) => {
                let mut pt = POINT { x, y };
                unsafe {
                    let _ = windows::Win32::Graphics::Gdi::ClientToScreen(self.hwnd, &mut pt);
                }
                Click::Menu(pt.x, pt.y)
            }
            Some(Kind::App(i)) => {
                if let Some(app) = ctx.apps.get(i) {
                    apps::activate_or_launch(app, ctx.running);
                }
                Click::None
            }
            Some(Kind::Bell) => Click::Bell,
            Some(Kind::Desktop) => {
                crate::winkey::show_desktop();
                Click::None
            }
            Some(k @ (Kind::Tray | Kind::Volume | Kind::Net | Kind::Clock)) => {
                let Some((_, cr)) = self.elems.iter().find(|(e, _)| *e == k) else {
                    return Click::None;
                };
                let r = self.map(*cr);
                let mut wr = RECT::default();
                unsafe {
                    let _ = GetWindowRect(self.hwnd, &mut wr);
                }
                let gap = self.px(10.0) as i32;
                let (left, bottom) = match self.edge {
                    Edge::Left => (wr.left + self.body() as i32 + gap, wr.top + r.bottom as i32),
                    Edge::Right => (
                        wr.right - self.body() as i32 - gap,
                        wr.top + r.bottom as i32,
                    ),
                    Edge::Bottom => (
                        wr.left + r.left as i32,
                        wr.bottom - self.body() as i32 - gap,
                    ),
                };
                if k == Kind::Volume {
                    Click::Volume(left, bottom)
                } else if k == Kind::Net {
                    Click::Net(left, bottom)
                } else if k == Kind::Clock {
                    Click::Clock(left, bottom)
                } else {
                    Click::Tray(left, bottom)
                }
            }
            _ => Click::None,
        }
    }

    /// Broadcast waves: a dot with two arcs on each side ("En directo").
    fn paint_waves(
        &self,
        gfx: &Gfx,
        dc: &ID2D1DeviceContext,
        cx: f32,
        cy: f32,
        brush: &ID2D1SolidColorBrush,
    ) -> Result<()> {
        let k = self.px(18.0) / 24.0;
        let lw = (1.8 * k).max(1.0);
        unsafe {
            dc.FillEllipse(
                &D2D1_ELLIPSE {
                    point: v(cx, cy),
                    radiusX: 2.2 * k,
                    radiusY: 2.2 * k,
                },
                brush,
            );
            for r in [5.0 * k, 9.0 * k] {
                // 90° arcs centred on the left and the right.
                let d = r * std::f32::consts::FRAC_1_SQRT_2;
                for side in [-1.0f32, 1.0] {
                    let geo = gfx.factory.CreatePathGeometry()?;
                    let sink = geo.Open()?;
                    sink.BeginFigure(v(cx + side * d, cy - d), D2D1_FIGURE_BEGIN_HOLLOW);
                    sink.AddArc(&D2D1_ARC_SEGMENT {
                        point: v(cx + side * d, cy + d),
                        size: D2D_SIZE_F {
                            width: r,
                            height: r,
                        },
                        rotationAngle: 0.0,
                        sweepDirection: if side > 0.0 {
                            D2D1_SWEEP_DIRECTION_CLOCKWISE
                        } else {
                            D2D1_SWEEP_DIRECTION_COUNTER_CLOCKWISE
                        },
                        arcSize: D2D1_ARC_SIZE_SMALL,
                    });
                    sink.EndFigure(D2D1_FIGURE_END_OPEN);
                    sink.Close()?;
                    dc.DrawGeometry(&geo, brush, lw, None);
                }
            }
        }
        Ok(())
    }

    /// Day, hours, minutes and date stacked in the bar's width.
    fn paint_clock(
        &self,
        gfx: &Gfx,
        dc: &ID2D1DeviceContext,
        r: D2D_RECT_F,
        alpha: f32,
    ) -> Result<()> {
        const DAYS: [&str; 7] = ["DOM", "LUN", "MAR", "MIÉ", "JUE", "VIE", "SÁB"];
        const MONTHS: [&str; 12] = [
            "ene", "feb", "mar", "abr", "may", "jun", "jul", "ago", "sep", "oct", "nov", "dic",
        ];
        let t = unsafe { GetLocalTime() };
        let h12 = crate::config::CLOCK_12H.load(std::sync::atomic::Ordering::Relaxed);
        let (hour, suffix) = crate::config::clock_hour(t.wHour, h12);
        let lines = vec![
            (
                DAYS[(t.wDayOfWeek as usize) % 7].to_string(),
                self.px(9.0),
                DWRITE_FONT_WEIGHT_SEMI_BOLD,
                0.6,
                self.px(13.0),
            ),
            (
                hour,
                self.px(17.0),
                DWRITE_FONT_WEIGHT_BOLD,
                1.0,
                self.px(20.0),
            ),
            (
                format!("{:02}", t.wMinute),
                self.px(17.0),
                DWRITE_FONT_WEIGHT_NORMAL,
                0.8,
                self.px(20.0),
            ),
            (
                suffix.unwrap_or_default().to_string(),
                self.px(9.0),
                DWRITE_FONT_WEIGHT_SEMI_BOLD,
                0.7,
                if suffix.is_some() { self.px(13.0) } else { 0.0 },
            ),
            (
                format!(
                    "{} {}",
                    t.wDay,
                    MONTHS[(t.wMonth as usize).saturating_sub(1) % 12]
                ),
                self.px(9.0),
                DWRITE_FONT_WEIGHT_NORMAL,
                0.6,
                self.px(14.0),
            ),
        ];
        let total: f32 = lines.iter().map(|l| l.4).sum();
        let mut y = ((r.top + r.bottom - total) / 2.0).round();
        let (l, rr) = (r.left - self.px(6.0), r.right + self.px(6.0));
        for (txt, size, weight, op, h) in lines {
            let f = gfx.text_format(size, weight)?;
            let b = gfx.brush(th::text(op * alpha))?;
            let w: Vec<u16> = txt.encode_utf16().collect();
            unsafe {
                f.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;
                f.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
                dc.DrawText(
                    &w,
                    &f,
                    &rect(l, y, rr, y + h),
                    &b,
                    D2D1_DRAW_TEXT_OPTIONS_NONE,
                    DWRITE_MEASURING_MODE_NATURAL,
                );
            }
            y += h;
        }
        Ok(())
    }
}

fn arc(to: Vector2, r: f32, dir: D2D1_SWEEP_DIRECTION) -> D2D1_ARC_SEGMENT {
    D2D1_ARC_SEGMENT {
        point: to,
        size: D2D_SIZE_F {
            width: r,
            height: r,
        },
        rotationAngle: 0.0,
        sweepDirection: dir,
        arcSize: D2D1_ARC_SIZE_SMALL,
    }
}
