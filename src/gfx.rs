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
}

pub struct Surface {
    swap: IDXGISwapChain1,
    _target: IDCompositionTarget,
    _visual: IDCompositionVisual,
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
            })
        }
    }

    pub fn surface(&self, hwnd: HWND, w: u32, h: u32) -> Result<Surface> {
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
                _visual: visual,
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
