//! The "pliegue": a fold that hangs from the top edge of the main monitor with the
//! time and date, joined to the edge with inward curves (same gesture as the bar).

use crate::gfx::*;
use crate::winutil::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::Graphics::Gdi::HMONITOR;
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::Result;
use windows_numerics::Vector2;

const DAYS: [&str; 7] = ["dom", "lun", "mar", "mié", "jue", "vie", "sáb"];
const MONTHS: [&str; 12] = [
    "ene", "feb", "mar", "abr", "may", "jun", "jul", "ago", "sep", "oct", "nov", "dic",
];

pub struct Pill {
    pub hwnd: HWND,
    surface: Option<Surface>,
    scale: f32,
    opacity: f32,
    pub monitor: HMONITOR,
    pub height: i32,
}

fn now_texts() -> (String, String) {
    let t = unsafe { GetLocalTime() };
    let time = format!("{:02}:{:02}", t.wHour, t.wMinute);
    let date = format!(
        "{} {} {}",
        DAYS[(t.wDayOfWeek as usize) % 7],
        t.wDay,
        MONTHS[(t.wMonth as usize).saturating_sub(1) % 12]
    );
    (time, date)
}

/// Milliseconds until the next minute starts (plus a small margin).
pub fn ms_to_next_minute() -> u32 {
    let t = unsafe { GetLocalTime() };
    (60 - t.wSecond as u32) * 1000 - t.wMilliseconds as u32 + 50
}

fn v(x: f32, y: f32) -> Vector2 {
    Vector2 { X: x, Y: y }
}

impl Pill {
    pub fn new(hwnd: HWND, cfg: &crate::config::Config, monitor: HMONITOR) -> Pill {
        let scale = monitor_scale(monitor);
        Pill {
            hwnd,
            surface: None,
            scale,
            opacity: cfg.opacity(),
            monitor,
            height: (34.0 * scale).round() as i32,
        }
    }

    fn px(&self, v: f32) -> f32 {
        (v * self.scale).round()
    }

    /// Sizes, positions and draws the pill.
    pub fn update(&mut self, gfx: &Gfx) {
        let (Ok(bold), Ok(normal)) = (
            gfx.text_format(self.px(13.0), DWRITE_FONT_WEIGHT_SEMI_BOLD),
            gfx.text_format(self.px(13.0), DWRITE_FONT_WEIGHT_NORMAL),
        ) else {
            return;
        };
        let (time, date) = now_texts();
        let (pad, gap, r) = (self.px(14.0), self.px(8.0), self.px(16.0));
        let tw = gfx.text_width(&time, &bold).ceil();
        let dw = gfx.text_width(&date, &normal).ceil();
        let body = pad * 2.0 + tw + gap + dw;
        let w = (body + r * 2.0) as i32;
        let h = self.height;
        let (mon, _) = monitor_rects(self.monitor);
        let x = mon.right - self.px(28.0) as i32 - w;
        unsafe {
            let _ = SetWindowPos(
                self.hwnd,
                Some(HWND_TOPMOST),
                x,
                mon.top,
                w,
                h,
                SWP_NOACTIVATE,
            );
        }
        match &mut self.surface {
            Some(s) => {
                let _ = s.resize(w as u32, h as u32);
            }
            None => match gfx.surface(self.hwnd, w as u32, h as u32) {
                Ok(s) => self.surface = Some(s),
                Err(e) => {
                    crate::log!("No pude crear la superficie del pliegue: {e}");
                    return;
                }
            },
        }
        unsafe {
            let _ = ShowWindow(self.hwnd, SW_SHOWNOACTIVATE);
        }
        let (wf, hf, op) = (w as f32, h as f32, self.opacity);
        let Some(s) = &self.surface else { return };
        let res = gfx.draw(s, |dc| {
            let paint = || -> Result<()> {
                let shape = fold(gfx, wf, hf, r, self.px(14.0))?;
                let strong = gfx.brush(color(0.914, 0.922, 0.945, 1.0))?;
                let soft = gfx.brush(color(0.914, 0.922, 0.945, 0.7))?;
                unsafe {
                    dc.FillGeometry(&shape, &gfx.brush(color(0.071, 0.078, 0.102, op))?, None);
                    let t: Vec<u16> = time.encode_utf16().collect();
                    let d: Vec<u16> = date.encode_utf16().collect();
                    let x0 = r + pad;
                    dc.DrawText(
                        &t,
                        &bold,
                        &rect(x0, 0.0, x0 + tw + 1.0, hf),
                        &strong,
                        D2D1_DRAW_TEXT_OPTIONS_NONE,
                        DWRITE_MEASURING_MODE_NATURAL,
                    );
                    dc.DrawText(
                        &d,
                        &normal,
                        &rect(x0 + tw + gap, 0.0, wf - r, hf),
                        &soft,
                        D2D1_DRAW_TEXT_OPTIONS_NONE,
                        DWRITE_MEASURING_MODE_NATURAL,
                    );
                }
                Ok(())
            };
            if let Err(e) = paint() {
                crate::log!("Error al pintar el pliegue: {e}");
            }
        });
        if let Err(e) = res {
            crate::log!("Error al dibujar el pliegue: {e}");
        }
    }

    pub fn sleep(&mut self) {
        unsafe {
            let _ = ShowWindow(self.hwnd, SW_HIDE);
        }
        self.surface = None;
    }

    pub fn is_awake(&self) -> bool {
        self.surface.is_some()
    }
}

/// Body hanging from the top edge with round bottom corners (radius `rb`) and inward
/// curves (radius `r`) where it meets the edge on both sides.
fn fold(gfx: &Gfx, w: f32, h: f32, r: f32, rb: f32) -> Result<ID2D1PathGeometry1> {
    let arc = |to: Vector2, rad: f32, dir| D2D1_ARC_SEGMENT {
        point: to,
        size: D2D_SIZE_F {
            width: rad,
            height: rad,
        },
        rotationAngle: 0.0,
        sweepDirection: dir,
        arcSize: D2D1_ARC_SIZE_SMALL,
    };
    unsafe {
        let geo = gfx.factory.CreatePathGeometry()?;
        let s = geo.Open()?;
        s.BeginFigure(v(0.0, 0.0), D2D1_FIGURE_BEGIN_FILLED);
        s.AddLine(v(w, 0.0));
        s.AddArc(&arc(v(w - r, r), r, D2D1_SWEEP_DIRECTION_COUNTER_CLOCKWISE));
        s.AddLine(v(w - r, h - rb));
        s.AddArc(&arc(v(w - r - rb, h), rb, D2D1_SWEEP_DIRECTION_CLOCKWISE));
        s.AddLine(v(r + rb, h));
        s.AddArc(&arc(v(r, h - rb), rb, D2D1_SWEEP_DIRECTION_CLOCKWISE));
        s.AddLine(v(r, r));
        s.AddArc(&arc(v(0.0, 0.0), r, D2D1_SWEEP_DIRECTION_COUNTER_CLOCKWISE));
        s.EndFigure(D2D1_FIGURE_END_CLOSED);
        s.Close()?;
        Ok(geo)
    }
}
