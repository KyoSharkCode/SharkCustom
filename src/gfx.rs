//! GPU drawing: one shared Direct3D 11 / Direct2D device, and a DirectComposition
//! swap chain per window so each window gets real per-pixel transparency.
//! Nothing is drawn on a timer: windows redraw only when something changes.

use windows::Win32::Foundation::{HMODULE, HWND};
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::Direct3D::*;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::DirectComposition::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::*;
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::Win32::UI::WindowsAndMessaging::{DestroyIcon, HICON};
use windows::core::*;

pub struct Gfx {
    d3d: ID3D11Device,
    dxgi_factory: IDXGIFactory2,
    pub factory: ID2D1Factory1,
    pub dc: ID2D1DeviceContext,
    dcomp: IDCompositionDevice,
    pub dwrite: IDWriteFactory,
    wic: IWICImagingFactory,
    /// Panels fading out: hidden and freed once their animation ends.
    retiring: std::cell::RefCell<Vec<(HWND, Surface, std::time::Instant)>>,
    /// Window that gets `RETIRE_TIMER` to finish fading panels.
    notify: std::cell::Cell<HWND>,
}

/// Timer id (on the `notify` window) that finishes fading panels.
pub const RETIRE_TIMER: usize = 0x5C01;
const POP_IN: f32 = 0.18;
const POP_OUT: f32 = 0.12;
const SLIDE: f32 = 0.22;
/// Growing out of a button: the zoom (with its small overshoot) and the fade.
const GROW_IN: f32 = 0.30;
const GROW_FADE: f32 = 0.14;
const GROW_OUT: f32 = 0.16;
/// Size a growing panel starts from (and shrinks back to).
const GROW_FROM: f32 = 0.55;

fn out_time(m: Motion) -> std::time::Duration {
    std::time::Duration::from_secs_f32(match m {
        Motion::Pop => POP_OUT,
        Motion::Slide(..) => SLIDE,
        Motion::Grow(..) => GROW_OUT,
    })
}

/// How a surface comes in or goes away.
#[derive(Clone, Copy)]
pub enum Motion {
    /// Fade with a slight zoom (panels).
    Pop,
    /// Slide by (dx, dy) px while fading (bars and island into the screen edge).
    Slide(f32, f32),
    /// Grow out of (and shrink back into) a point, in the surface's own pixels:
    /// panels coming out of the button that opened them.
    Grow(f32, f32),
}

pub struct Surface {
    swap: IDXGISwapChain1,
    _target: IDCompositionTarget,
    visual: IDCompositionVisual,
    pub w: u32,
    pub h: u32,
}

pub fn color(r: f32, g: f32, b: f32, a: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F { r, g, b, a }
}

pub fn rect(l: f32, t: f32, r: f32, b: f32) -> D2D_RECT_F {
    D2D_RECT_F {
        left: l,
        top: t,
        right: r,
        bottom: b,
    }
}

pub fn rrect(r: D2D_RECT_F, radius: f32) -> D2D1_ROUNDED_RECT {
    D2D1_ROUNDED_RECT {
        rect: r,
        radiusX: radius,
        radiusY: radius,
    }
}

impl Gfx {
    pub fn new() -> Result<Gfx> {
        unsafe {
            let d3d = create_d3d(D3D_DRIVER_TYPE_HARDWARE)
                .or_else(|_| create_d3d(D3D_DRIVER_TYPE_WARP))?;
            let dxgi_device: IDXGIDevice = d3d.cast()?;
            let factory: ID2D1Factory1 = D2D1CreateFactory(
                D2D1_FACTORY_TYPE_SINGLE_THREADED,
                Some(&D2D1_FACTORY_OPTIONS::default()),
            )?;
            let d2d_device = factory.CreateDevice(&dxgi_device)?;
            let dc = d2d_device.CreateDeviceContext(D2D1_DEVICE_CONTEXT_OPTIONS_NONE)?;
            dc.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
            let dxgi_factory: IDXGIFactory2 = CreateDXGIFactory2(DXGI_CREATE_FACTORY_FLAGS(0))?;
            let dcomp: IDCompositionDevice = DCompositionCreateDevice(&dxgi_device)?;
            let dwrite: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            let wic: IWICImagingFactory =
                CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
            Ok(Gfx {
                d3d,
                dxgi_factory,
                factory,
                dc,
                dcomp,
                dwrite,
                wic,
                retiring: Default::default(),
                notify: Default::default(),
            })
        }
    }

    pub fn set_notify(&self, hwnd: HWND) {
        self.notify.set(hwnd);
    }

    /// Opening animation for a panel: fades in while growing slightly from 96 %.
    /// Runs on the compositor (no redraws). Call before the first draw.
    // Not used by the shell any more (panels grow from their button), but kept for
    // the file explorer, which shares this file.
    #[allow(dead_code)]
    pub fn pop_in(&self, s: &Surface) {
        let _ = self.pop(s, true, Motion::Pop);
    }

    /// Comes in from (dx, dy) px away (e.g. from behind the screen edge).
    pub fn slide_in(&self, s: &Surface, dx: f32, dy: f32) {
        let _ = self.pop(s, true, Motion::Slide(dx, dy));
    }

    /// Grows out of the screen point `from` (the button that opened the panel).
    pub fn grow_in(&self, s: &Surface, hwnd: HWND, from: (i32, i32)) {
        let _ = self.pop(s, true, grow_motion(s, hwnd, from));
    }

    /// Shrinks back into the screen point `to` while fading out.
    pub fn retire_into(&self, hwnd: HWND, s: Surface, to: (i32, i32)) {
        let m = grow_motion(&s, hwnd, to);
        self.retire_with(hwnd, s, m);
    }

    /// Closes a panel with a short fade; the window is hidden and the surface
    /// freed when it ends (`flush_retired`).
    pub fn retire(&self, hwnd: HWND, s: Surface) {
        self.retire_with(hwnd, s, Motion::Pop);
    }

    pub fn retire_with(&self, hwnd: HWND, s: Surface, motion: Motion) {
        if self.pop(&s, false, motion).is_err() {
            unsafe {
                let _ = windows::Win32::UI::WindowsAndMessaging::ShowWindow(
                    hwnd,
                    windows::Win32::UI::WindowsAndMessaging::SW_HIDE,
                );
            }
            return;
        }
        self.retiring
            .borrow_mut()
            .push((hwnd, s, std::time::Instant::now() + out_time(motion)));
        unsafe {
            let n = self.notify.get();
            if !n.is_invalid() {
                windows::Win32::UI::WindowsAndMessaging::SetTimer(
                    Some(n),
                    RETIRE_TIMER,
                    out_time(motion).as_millis() as u32 + 20,
                    None,
                );
            }
        }
    }

    /// Hides the panels whose fade ended. Returns whether some are still fading.
    pub fn flush_retired(&self) -> bool {
        let now = std::time::Instant::now();
        let mut list = self.retiring.borrow_mut();
        list.retain(|(h, _, end)| {
            if now >= *end {
                unsafe {
                    let _ = windows::Win32::UI::WindowsAndMessaging::ShowWindow(
                        *h,
                        windows::Win32::UI::WindowsAndMessaging::SW_HIDE,
                    );
                }
                false
            } else {
                true
            }
        });
        !list.is_empty()
    }

    /// The window is fading out (still visible on purpose for a moment).
    pub fn is_retiring(&self, hwnd: HWND) -> bool {
        self.retiring.borrow().iter().any(|(h, ..)| *h == hwnd)
    }

    /// A fading panel is opened again: drop its old surface right away.
    fn unretire(&self, hwnd: HWND) {
        let mut list = self.retiring.borrow_mut();
        let before = list.len();
        list.retain(|(h, ..)| *h != hwnd);
        if list.len() != before {
            unsafe {
                let _ = self.dcomp.Commit();
            }
        }
    }

    fn pop(&self, s: &Surface, show: bool, motion: Motion) -> Result<()> {
        unsafe {
            let d = &self.dcomp;
            // value(t) = c + l·t + q·t² + k·t³ over `secs`, then `to`.
            let curve = |from: f32, to: f32, secs: f32| -> Result<IDCompositionAnimation> {
                let a = d.CreateAnimation()?;
                let dv = to - from;
                if show {
                    // Ease-out cubic: 1 - (1 - u)³.
                    a.AddCubic(
                        0.0,
                        from,
                        3.0 * dv / secs,
                        -3.0 * dv / (secs * secs),
                        dv / (secs * secs * secs),
                    )?;
                } else {
                    // Ease-in: u².
                    a.AddCubic(0.0, from, 0.0, dv / (secs * secs), 0.0)?;
                }
                a.End(secs as f64, to)?;
                Ok(a)
            };
            if let Motion::Slide(dx, dy) = motion {
                let (a, b) = if show { (1.0, 0.0) } else { (0.0, 1.0) };
                let fx = d.CreateEffectGroup()?;
                fx.SetOpacity(&curve(1.0 - a, 1.0 - b, SLIDE)?)?;
                s.visual.SetEffect(&fx)?;
                s.visual.SetTransform(None::<&IDCompositionTransform>)?;
                s.visual.SetOffsetX(&curve(dx * a, dx * b, SLIDE)?)?;
                s.visual.SetOffsetY(&curve(dy * a, dy * b, SLIDE)?)?;
                return d.Commit();
            }
            if let Motion::Grow(ox, oy) = motion {
                let fx = d.CreateEffectGroup()?;
                let scale = d.CreateScaleTransform()?;
                scale.SetCenterX2(ox)?;
                scale.SetCenterY2(oy)?;
                let k = d.CreateAnimation()?;
                if show {
                    fx.SetOpacity(&curve(0.0, 1.0, GROW_FADE)?)?;
                    // Ease out a little past full size, then settle: a soft bounce.
                    let (over, t1) = (1.025, GROW_IN * 0.65);
                    let dv = over - GROW_FROM;
                    k.AddCubic(
                        0.0,
                        GROW_FROM,
                        3.0 * dv / t1,
                        -3.0 * dv / (t1 * t1),
                        dv / (t1 * t1 * t1),
                    )?;
                    let (dv2, t2) = (1.0 - over, GROW_IN - t1);
                    // Smoothstep from the overshoot back to 1.
                    k.AddCubic(
                        t1 as f64,
                        over,
                        0.0,
                        3.0 * dv2 / (t2 * t2),
                        -2.0 * dv2 / (t2 * t2 * t2),
                    )?;
                    k.End(GROW_IN as f64, 1.0)?;
                } else {
                    fx.SetOpacity(&curve(1.0, 0.0, GROW_OUT)?)?;
                    let dv = GROW_FROM - 1.0;
                    let t = GROW_OUT;
                    k.AddCubic(0.0, 1.0, 0.0, dv / (t * t), 0.0)?;
                    k.End(t as f64, GROW_FROM)?;
                }
                scale.SetScaleX(&k)?;
                scale.SetScaleY(&k)?;
                s.visual.SetEffect(&fx)?;
                s.visual.SetTransform(&scale)?;
                s.visual.SetOffsetX2(0.0)?;
                s.visual.SetOffsetY2(0.0)?;
                return d.Commit();
            }
            let secs = if show { POP_IN } else { POP_OUT };
            let (o0, o1, s0, s1) = if show {
                (0.0, 1.0, 0.96, 1.0)
            } else {
                (1.0, 0.0, 1.0, 0.97)
            };
            let fx = d.CreateEffectGroup()?;
            fx.SetOpacity(&curve(o0, o1, secs)?)?;
            let scale = d.CreateScaleTransform()?;
            scale.SetCenterX2(s.w as f32 / 2.0)?;
            scale.SetCenterY2(s.h as f32 / 2.0)?;
            let k = curve(s0, s1, secs)?;
            scale.SetScaleX(&k)?;
            scale.SetScaleY(&k)?;
            s.visual.SetEffect(&fx)?;
            s.visual.SetTransform(&scale)?;
            d.Commit()
        }
    }

    pub fn surface(&self, hwnd: HWND, w: u32, h: u32) -> Result<Surface> {
        self.unretire(hwnd);
        unsafe {
            let desc = DXGI_SWAP_CHAIN_DESC1 {
                Width: w.max(1),
                Height: h.max(1),
                Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                SampleDesc: DXGI_SAMPLE_DESC {
                    Count: 1,
                    Quality: 0,
                },
                BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
                BufferCount: 2,
                SwapEffect: DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL,
                AlphaMode: DXGI_ALPHA_MODE_PREMULTIPLIED,
                ..Default::default()
            };
            let swap = self
                .dxgi_factory
                .CreateSwapChainForComposition(&self.d3d, &desc, None)?;
            let target = self.dcomp.CreateTargetForHwnd(hwnd, true)?;
            let visual = self.dcomp.CreateVisual()?;
            visual.SetContent(&swap)?;
            target.SetRoot(&visual)?;
            self.dcomp.Commit()?;
            Ok(Surface {
                swap,
                _target: target,
                visual,
                w: w.max(1),
                h: h.max(1),
            })
        }
    }

    /// Draws one frame into `s`. The closure receives the device context already cleared.
    pub fn draw(&self, s: &Surface, f: impl FnOnce(&ID2D1DeviceContext)) -> Result<()> {
        unsafe {
            let buffer: IDXGISurface = s.swap.GetBuffer(0)?;
            let props = D2D1_BITMAP_PROPERTIES1 {
                pixelFormat: D2D1_PIXEL_FORMAT {
                    format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                },
                dpiX: 96.0,
                dpiY: 96.0,
                bitmapOptions: D2D1_BITMAP_OPTIONS_TARGET | D2D1_BITMAP_OPTIONS_CANNOT_DRAW,
                colorContext: std::mem::ManuallyDrop::new(None),
            };
            let bmp = self.dc.CreateBitmapFromDxgiSurface(&buffer, Some(&props))?;
            self.dc.SetTarget(&bmp);
            self.dc.BeginDraw();
            self.dc.Clear(Some(&color(0.0, 0.0, 0.0, 0.0)));
            f(&self.dc);
            let res = self.dc.EndDraw(None, None);
            self.dc.SetTarget(None);
            res?;
            s.swap.Present(1, DXGI_PRESENT(0)).ok()
        }
    }

    pub fn brush(&self, c: D2D1_COLOR_F) -> Result<ID2D1SolidColorBrush> {
        unsafe { self.dc.CreateSolidColorBrush(&c, None) }
    }

    pub fn text_format(&self, size: f32, weight: DWRITE_FONT_WEIGHT) -> Result<IDWriteTextFormat> {
        unsafe {
            let f = self.dwrite.CreateTextFormat(
                w!("Segoe UI Variable Text"),
                None,
                weight,
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                size,
                w!("es-es"),
            )?;
            f.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
            f.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
            Ok(f)
        }
    }

    /// Width in pixels of `text` laid out with `format`.
    /// Glyph font for system icons (volume, network...): Segoe Fluent Icons on
    /// Windows 11, Segoe MDL2 Assets on Windows 10. Centered both ways.
    pub fn icon_format(&self, size: f32) -> Result<IDWriteTextFormat> {
        unsafe {
            let f = self
                .dwrite
                .CreateTextFormat(
                    w!("Segoe Fluent Icons"),
                    None,
                    DWRITE_FONT_WEIGHT_NORMAL,
                    DWRITE_FONT_STYLE_NORMAL,
                    DWRITE_FONT_STRETCH_NORMAL,
                    size,
                    w!("es-es"),
                )
                .or_else(|_| {
                    self.dwrite.CreateTextFormat(
                        w!("Segoe MDL2 Assets"),
                        None,
                        DWRITE_FONT_WEIGHT_NORMAL,
                        DWRITE_FONT_STYLE_NORMAL,
                        DWRITE_FONT_STRETCH_NORMAL,
                        size,
                        w!("es-es"),
                    )
                })?;
            f.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;
            f.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
            f.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
            Ok(f)
        }
    }

    pub fn text_width(&self, text: &str, format: &IDWriteTextFormat) -> f32 {
        let wide: Vec<u16> = text.encode_utf16().collect();
        unsafe {
            match self.dwrite.CreateTextLayout(&wide, format, 10_000.0, 100.0) {
                Ok(layout) => {
                    let mut m = DWRITE_TEXT_METRICS::default();
                    if layout.GetMetrics(&mut m).is_ok() {
                        m.widthIncludingTrailingWhitespace
                    } else {
                        0.0
                    }
                }
                Err(_) => 0.0,
            }
        }
    }

    /// Converts an icon into a GPU bitmap and destroys the icon handle.
    pub fn icon_bitmap(&self, icon: HICON) -> Option<ID2D1Bitmap1> {
        unsafe {
            let result = (|| -> Result<ID2D1Bitmap1> {
                let wic_bmp = self.wic.CreateBitmapFromHICON(icon)?;
                let conv = self.wic.CreateFormatConverter()?;
                conv.Initialize(
                    &wic_bmp,
                    &GUID_WICPixelFormat32bppPBGRA,
                    WICBitmapDitherTypeNone,
                    None,
                    0.0,
                    WICBitmapPaletteTypeMedianCut,
                )?;
                self.dc.CreateBitmapFromWicBitmap(&conv, None)
            })();
            let _ = DestroyIcon(icon);
            result.ok()
        }
    }

    /// Decodes an image file in memory (PNG, JPEG...), scaled to fit `max` px, into a
    /// GPU bitmap.
    pub fn image_bitmap(&self, bytes: &[u8], max: u32) -> Option<ID2D1Bitmap1> {
        unsafe {
            (|| -> Result<ID2D1Bitmap1> {
                let stream = self.wic.CreateStream()?;
                stream.InitializeFromMemory(bytes)?;
                let decoder = self.wic.CreateDecoderFromStream(
                    &stream,
                    std::ptr::null(),
                    WICDecodeMetadataCacheOnDemand,
                )?;
                let frame = decoder.GetFrame(0)?;
                let (mut w, mut h) = (0u32, 0u32);
                frame.GetSize(&mut w, &mut h)?;
                let k = (max as f32 / w.max(h).max(1) as f32).min(1.0);
                let scaler = self.wic.CreateBitmapScaler()?;
                scaler.Initialize(
                    &frame,
                    ((w as f32 * k) as u32).max(1),
                    ((h as f32 * k) as u32).max(1),
                    WICBitmapInterpolationModeFant,
                )?;
                let conv = self.wic.CreateFormatConverter()?;
                conv.Initialize(
                    &scaler,
                    &GUID_WICPixelFormat32bppPBGRA,
                    WICBitmapDitherTypeNone,
                    None,
                    0.0,
                    WICBitmapPaletteTypeMedianCut,
                )?;
                self.dc.CreateBitmapFromWicBitmap(&conv, None)
            })()
            .ok()
        }
    }

    /// Converts a 32-bit bitmap with alpha (as the shell gives app icons) into a GPU
    /// bitmap and deletes the bitmap handle.
    pub fn hbitmap_bitmap(
        &self,
        hbm: windows::Win32::Graphics::Gdi::HBITMAP,
    ) -> Option<ID2D1Bitmap1> {
        use windows::Win32::Graphics::Gdi::{DeleteObject, HPALETTE};
        unsafe {
            let result = (|| -> Result<ID2D1Bitmap1> {
                let wic_bmp = self.wic.CreateBitmapFromHBITMAP(
                    hbm,
                    HPALETTE::default(),
                    WICBitmapUsePremultipliedAlpha,
                )?;
                let conv = self.wic.CreateFormatConverter()?;
                conv.Initialize(
                    &wic_bmp,
                    &GUID_WICPixelFormat32bppPBGRA,
                    WICBitmapDitherTypeNone,
                    None,
                    0.0,
                    WICBitmapPaletteTypeMedianCut,
                )?;
                self.dc.CreateBitmapFromWicBitmap(&conv, None)
            })();
            let _ = DeleteObject(hbm.into());
            result.ok()
        }
    }
}

impl Surface {
    pub fn resize(&mut self, w: u32, h: u32) -> Result<()> {
        let (w, h) = (w.max(1), h.max(1));
        if w == self.w && h == self.h {
            return Ok(());
        }
        unsafe {
            self.swap
                .ResizeBuffers(2, w, h, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SWAP_CHAIN_FLAG(0))?
        };
        self.w = w;
        self.h = h;
        Ok(())
    }
}

unsafe fn create_d3d(kind: D3D_DRIVER_TYPE) -> Result<ID3D11Device> {
    let mut device = None;
    unsafe {
        D3D11CreateDevice(
            None,
            kind,
            HMODULE::default(),
            D3D11_CREATE_DEVICE_BGRA_SUPPORT,
            None,
            D3D11_SDK_VERSION,
            Some(&mut device),
            None,
            None,
        )?;
    }
    device.ok_or_else(|| Error::from(windows::Win32::Foundation::E_FAIL))
}

/// Theme colours (see `theme.rs`), ready for Direct2D.
pub mod th {
    use super::color;
    use crate::theme::{self, Rgb};
    use windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F;

    fn c((r, g, b): Rgb, a: f32) -> D2D1_COLOR_F {
        color(r, g, b, a)
    }
    pub fn surface(a: f32) -> D2D1_COLOR_F {
        c(theme::get().surface, a)
    }
    pub fn surface2(a: f32) -> D2D1_COLOR_F {
        c(theme::get().surface2, a)
    }
    pub fn surface3(a: f32) -> D2D1_COLOR_F {
        c(theme::get().surface3, a)
    }
    pub fn text(a: f32) -> D2D1_COLOR_F {
        c(theme::get().text, a)
    }
    pub fn soft(a: f32) -> D2D1_COLOR_F {
        c(theme::get().soft, a)
    }
    pub fn faint(a: f32) -> D2D1_COLOR_F {
        c(theme::get().faint, a)
    }
    pub fn ink(a: f32) -> D2D1_COLOR_F {
        c(theme::get().ink, a)
    }
    pub fn accent(a: f32) -> D2D1_COLOR_F {
        c(theme::get().accent, a)
    }
    pub fn on_accent(a: f32) -> D2D1_COLOR_F {
        c(theme::get().on_accent, a)
    }
    pub fn warn(a: f32) -> D2D1_COLOR_F {
        c(theme::get().warn, a)
    }
    pub fn ok(a: f32) -> D2D1_COLOR_F {
        c(theme::get().ok, a)
    }
    pub fn bad(a: f32) -> D2D1_COLOR_F {
        c(theme::get().bad, a)
    }
}

/// The screen point `p` in `hwnd`'s client pixels, kept on the surface.
fn grow_motion(s: &Surface, hwnd: HWND, p: (i32, i32)) -> Motion {
    let mut r = windows::Win32::Foundation::RECT::default();
    unsafe {
        let _ = windows::Win32::UI::WindowsAndMessaging::GetWindowRect(hwnd, &mut r);
    }
    Motion::Grow(
        ((p.0 - r.left) as f32).clamp(0.0, s.w as f32),
        ((p.1 - r.top) as f32).clamp(0.0, s.h as f32),
    )
}
