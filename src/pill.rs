//! The "pliegue": a small fold hanging from the top-right corner with the time and date.
//! It redraws once a minute, right when the minute changes.

use crate::gfx::*;
use crate::winutil::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::Graphics::Gdi::HMONITOR;
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::UI::WindowsAndMessaging::*;

pub const TIMER_MINUTE: usize = 1;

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
    /// Height in pixels, used to reserve the top band.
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

    fn fonts(&self, gfx: &Gfx) -> Option<(IDWriteTextFormat, IDWriteTextFormat)> {
        Some((
            gfx.text_format(self.px(13.0), DWRITE_FONT_WEIGHT_SEMI_BOLD)
                .ok()?,
            gfx.text_format(self.px(13.0), DWRITE_FONT_WEIGHT_NORMAL)
                .ok()?,
        ))
    }

    /// Sizes, positions and draws the pill, then schedules the next minute tick.
    pub fn update(&mut self, gfx: &Gfx) {
        let Some((bold, normal)) = self.fonts(gfx) else {
            return;
        };
        let (time, date) = now_texts();
        let (pad, gap) = (self.px(14.0), self.px(8.0));
        let tw = gfx.text_width(&time, &bold).ceil();
        let dw = gfx.text_width(&date, &normal).ceil();
        let w = (pad * 2.0 + tw + gap + dw) as i32;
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
        if let Some(s) = &self.surface {
            let res = gfx.draw(s, |dc| unsafe {
                let r = self.px(16.0);
                let Ok(bg) = gfx.brush(color(0.071, 0.078, 0.102, op)) else {
                    return;
                };
                let Ok(border) = gfx.brush(color(1.0, 1.0, 1.0, 0.07)) else {
                    return;
                };
                let Ok(strong) = gfx.brush(color(0.914, 0.922, 0.945, 1.0)) else {
                    return;
                };
                let Ok(soft) = gfx.brush(color(0.914, 0.922, 0.945, 0.7)) else {
                    return;
                };
                // Rounded only at the bottom: the top corners are pushed outside the window.
                let shape = rrect(rect(0.5, -r, wf - 0.5, hf - 0.5), r);
                dc.FillRoundedRectangle(&shape, &bg);
                dc.DrawRoundedRectangle(&shape, &border, 1.0, None);
                let t: Vec<u16> = time.encode_utf16().collect();
                let d: Vec<u16> = date.encode_utf16().collect();
                dc.DrawText(
                    &t,
                    &bold,
                    &rect(pad, 0.0, pad + tw + 1.0, hf),
                    &strong,
                    D2D1_DRAW_TEXT_OPTIONS_NONE,
                    DWRITE_MEASURING_MODE_NATURAL,
                );
                dc.DrawText(
                    &d,
                    &normal,
                    &rect(pad + tw + gap, 0.0, wf, hf),
                    &soft,
                    D2D1_DRAW_TEXT_OPTIONS_NONE,
                    DWRITE_MEASURING_MODE_NATURAL,
                );
            });
            if let Err(e) = res {
                crate::log!("Error al dibujar el pliegue: {e}");
            }
        }
        self.schedule();
    }

    fn schedule(&self) {
        let t = unsafe { GetLocalTime() };
        let ms = (60 - t.wSecond as u32) * 1000 - t.wMilliseconds as u32 + 50;
        unsafe {
            SetTimer(Some(self.hwnd), TIMER_MINUTE, ms, None);
        }
    }

    pub fn sleep(&mut self) {
        unsafe {
            let _ = KillTimer(Some(self.hwnd), TIMER_MINUTE);
            let _ = ShowWindow(self.hwnd, SW_HIDE);
        }
        self.surface = None;
    }

    pub fn is_awake(&self) -> bool {
        self.surface.is_some()
    }
}
