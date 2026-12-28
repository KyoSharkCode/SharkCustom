//! Reads and writes the Windows clipboard for the history (`cliphist.rs`): texts and
//! pictures. Windows tells the main window each time something is copied
//! (`AddClipboardFormatListener`), so nothing is watched in a loop.
//!
//! What password managers mark as private (the formats Windows' own history respects)
//! is never read.

use crate::winutil::wide;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::Win32::System::DataExchange::*;
use windows::Win32::System::Memory::*;
use windows::core::PCWSTR;

const CF_UNICODETEXT: u32 = 13;
const CF_DIB: u32 = 8;
const CF_DIBV5: u32 = 17;
/// Pictures larger than this (pixels per side) are not kept.
const MAX_SIDE: u32 = 8192;

pub enum Copied {
    Text(String),
    /// Top-down BGRA pixels.
    Image {
        w: u32,
        h: u32,
        bgra: Vec<u8>,
    },
    /// Marked as private (a password manager): not kept.
    Private,
    Nothing,
}

pub fn listen(hwnd: HWND, on: bool) {
    unsafe {
        if on {
            let _ = AddClipboardFormatListener(hwnd);
        } else {
            let _ = RemoveClipboardFormatListener(hwnd);
        }
    }
}

fn format(name: &str) -> u32 {
    let w = wide(name);
    unsafe { RegisterClipboardFormatW(PCWSTR(w.as_ptr())) }
}

/// The clipboard can be held for a moment by the app that is writing it.
fn open() -> bool {
    for _ in 0..6 {
        if unsafe { OpenClipboard(None) }.is_ok() {
            return true;
        }
        std::thread::sleep(std::time::Duration::from_millis(15));
    }
    false
}

/// What was just copied.
pub fn read() -> Copied {
    unsafe {
        let private = [
            "ExcludeClipboardContentFromMonitorProcessing",
            "Clipboard Viewer Ignore",
        ];
        if private
            .iter()
            .any(|f| IsClipboardFormatAvailable(format(f)).is_ok())
        {
            return Copied::Private;
        }
        if !open() {
            return Copied::Nothing;
        }
        let out = (|| {
            // "CanIncludeInClipboardHistory" = 0: the app asks to stay out of histories.
            let can = format("CanIncludeInClipboardHistory");
            if let Ok(h) = GetClipboardData(can) {
                let mem = HGLOBAL(h.0);
                let p = GlobalLock(mem) as *const u32;
                let allowed = p.is_null() || *p != 0;
                let _ = GlobalUnlock(mem);
                if !allowed {
                    return Copied::Private;
                }
            }
            if let Ok(h) = GetClipboardData(CF_UNICODETEXT) {
                let mem = HGLOBAL(h.0);
                let ptr = GlobalLock(mem) as *const u16;
                if !ptr.is_null() {
                    let max = GlobalSize(mem) / 2;
                    let mut n = 0;
                    while n < max && *ptr.add(n) != 0 {
                        n += 1;
                    }
                    let s = String::from_utf16_lossy(std::slice::from_raw_parts(ptr, n));
                    let _ = GlobalUnlock(mem);
                    return Copied::Text(s);
                }
            }
            for f in [CF_DIBV5, CF_DIB] {
                if let Ok(h) = GetClipboardData(f) {
                    let mem = HGLOBAL(h.0);
                    let ptr = GlobalLock(mem) as *const u8;
                    if ptr.is_null() {
                        continue;
                    }
                    let bytes = std::slice::from_raw_parts(ptr, GlobalSize(mem));
                    let img = dib_to_bgra(bytes);
                    let _ = GlobalUnlock(mem);
                    if let Some((w, h, bgra)) = img {
                        return Copied::Image { w, h, bgra };
                    }
                }
            }
            Copied::Nothing
        })();
        let _ = CloseClipboard();
        out
    }
}

fn u32_at(b: &[u8], i: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(i..i + 4)?.try_into().ok()?))
}

/// A packed DIB (header + pixels) as top-down BGRA.
fn dib_to_bgra(b: &[u8]) -> Option<(u32, u32, Vec<u8>)> {
    let header = u32_at(b, 0)? as usize;
    let w = u32_at(b, 4)? as i32;
    let hraw = u32_at(b, 8)? as i32;
    let bits = u16::from_le_bytes(b.get(14..16)?.try_into().ok()?);
    let compression = u32_at(b, 16)?;
    let colors = u32_at(b, 32).unwrap_or(0) as usize;
    let (w, h) = (w.unsigned_abs(), hraw.unsigned_abs());
    if w == 0 || h == 0 || w > MAX_SIDE || h > MAX_SIDE || !(bits == 24 || bits == 32) {
        return None;
    }
    // BI_RGB, or BI_BITFIELDS with its three masks after a plain header.
    let masks = if compression == 3 && header == 40 {
        12
    } else {
        0
    };
    if compression != 0 && compression != 3 {
        return None;
    }
    let start = header + masks + colors * 4;
    let stride = ((w * bits as u32).div_ceil(32) * 4) as usize;
    let pixels = b.get(start..start + stride * h as usize)?;
    let mut out = vec![0u8; (w * h * 4) as usize];
    let mut any_alpha = false;
    for y in 0..h as usize {
        let src_row = if hraw > 0 { h as usize - 1 - y } else { y };
        let row = &pixels[src_row * stride..];
        for x in 0..w as usize {
            let o = (y * w as usize + x) * 4;
            if bits == 32 {
                out[o..o + 4].copy_from_slice(&row[x * 4..x * 4 + 4]);
                any_alpha |= row[x * 4 + 3] != 0;
            } else {
                out[o..o + 3].copy_from_slice(&row[x * 3..x * 3 + 3]);
                out[o + 3] = 255;
            }
        }
    }
    if bits == 32 && !any_alpha {
        // Most apps leave the alpha byte empty: the picture is opaque.
        out.iter_mut().skip(3).step_by(4).for_each(|a| *a = 255);
    }
    Some((w, h, out))
}

fn wic() -> Option<IWICImagingFactory> {
    unsafe { CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).ok() }
}

/// Saves top-down BGRA pixels as a PNG file.
pub fn save_png(path: &std::path::Path, w: u32, h: u32, bgra: &[u8]) -> bool {
    let res = (|| -> windows::core::Result<()> {
        let f = wic().ok_or_else(|| windows::core::Error::from(E_FAIL))?;
        unsafe {
            let stream = f.CreateStream()?;
            let p = wide(&path.to_string_lossy());
            stream.InitializeFromFilename(PCWSTR(p.as_ptr()), GENERIC_WRITE.0)?;
            let enc = f.CreateEncoder(&GUID_ContainerFormatPng, std::ptr::null())?;
            enc.Initialize(&stream, WICBitmapEncoderNoCache)?;
            let mut frame = None;
            let mut props = None;
            enc.CreateNewFrame(&mut frame, &mut props)?;
            let frame = frame.ok_or_else(|| windows::core::Error::from(E_FAIL))?;
            frame.Initialize(props.as_ref())?;
            frame.SetSize(w, h)?;
            let mut fmt = GUID_WICPixelFormat32bppBGRA;
            frame.SetPixelFormat(&mut fmt)?;
            frame.WritePixels(h, w * 4, bgra)?;
            frame.Commit()?;
            enc.Commit()
        }
    })();
    if let Err(e) = &res {
        crate::log!("No pude guardar la imagen copiada: {e}");
    }
    res.is_ok()
}

/// Reads a picture file (PNG, JPEG...) as top-down BGRA pixels.
pub fn load_bgra(path: &std::path::Path) -> Option<(u32, u32, Vec<u8>)> {
    let f = wic()?;
    unsafe {
        let p = wide(&path.to_string_lossy());
        let dec = f
            .CreateDecoderFromFilename(
                PCWSTR(p.as_ptr()),
                None,
                GENERIC_READ,
                WICDecodeMetadataCacheOnDemand,
            )
            .ok()?;
        let frame = dec.GetFrame(0).ok()?;
        let conv = f.CreateFormatConverter().ok()?;
        conv.Initialize(
            &frame,
            &GUID_WICPixelFormat32bppBGRA,
            WICBitmapDitherTypeNone,
            None,
            0.0,
            WICBitmapPaletteTypeMedianCut,
        )
        .ok()?;
        let (mut w, mut h) = (0, 0);
        conv.GetSize(&mut w, &mut h).ok()?;
        if w == 0 || h == 0 || w > MAX_SIDE || h > MAX_SIDE {
            return None;
        }
        let mut buf = vec![0u8; (w * h * 4) as usize];
        conv.CopyPixels(std::ptr::null(), w * 4, &mut buf).ok()?;
        Some((w, h, buf))
    }
}

unsafe fn global(bytes: &[u8]) -> Option<HANDLE> {
    unsafe {
        let mem = GlobalAlloc(GMEM_MOVEABLE, bytes.len()).ok()?;
        let p = GlobalLock(mem) as *mut u8;
        if p.is_null() {
            let _ = GlobalFree(Some(mem));
            return None;
        }
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), p, bytes.len());
        let _ = GlobalUnlock(mem);
        Some(HANDLE(mem.0))
    }
}

/// Puts a text on the clipboard.
pub fn write_text(text: &str) -> bool {
    let mut w: Vec<u16> = text.encode_utf16().collect();
    w.push(0);
    let bytes: Vec<u8> = w.iter().flat_map(|c| c.to_le_bytes()).collect();
    unsafe {
        if !open() {
            return false;
        }
        let _ = EmptyClipboard();
        let ok = global(&bytes)
            .map(|h| SetClipboardData(CF_UNICODETEXT, Some(h)).is_ok())
            .unwrap_or(false);
        let _ = CloseClipboard();
        ok
    }
}

/// Puts a picture on the clipboard: as a bitmap every app reads, plus the PNG file
/// itself (browsers and chat apps prefer it, transparency included).
pub fn write_image(w: u32, h: u32, bgra: &[u8], png: Option<&[u8]>) -> bool {
    let mut dib = Vec::with_capacity(40 + bgra.len());
    dib.extend_from_slice(&40u32.to_le_bytes());
    dib.extend_from_slice(&(w as i32).to_le_bytes());
    dib.extend_from_slice(&(h as i32).to_le_bytes()); // bottom-up
    dib.extend_from_slice(&1u16.to_le_bytes());
    dib.extend_from_slice(&32u16.to_le_bytes());
    dib.extend_from_slice(&0u32.to_le_bytes()); // BI_RGB
    dib.extend_from_slice(&(w * h * 4).to_le_bytes());
    dib.extend_from_slice(&[0u8; 16]);
    for y in (0..h as usize).rev() {
        dib.extend_from_slice(&bgra[y * w as usize * 4..(y + 1) * w as usize * 4]);
    }
    unsafe {
        if !open() {
            return false;
        }
        let _ = EmptyClipboard();
        let ok = global(&dib)
            .map(|hm| SetClipboardData(CF_DIB, Some(hm)).is_ok())
            .unwrap_or(false);
        if let Some(png) = png
            && let Some(hm) = global(png)
        {
            let _ = SetClipboardData(format("PNG"), Some(hm));
        }
        let _ = CloseClipboard();
        ok
    }
}

/// Ctrl+V for the window in front (after a click in the history).
pub fn send_paste() {
    use windows::Win32::UI::Input::KeyboardAndMouse::*;
    let key = |vk: VIRTUAL_KEY, flags| INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: vk,
                dwFlags: flags,
                ..Default::default()
            },
        },
    };
    let up = KEYEVENTF_KEYUP;
    let inputs = [
        key(VK_CONTROL, KEYBD_EVENT_FLAGS(0)),
        key(VK_V, KEYBD_EVENT_FLAGS(0)),
        key(VK_V, up),
        key(VK_CONTROL, up),
    ];
    unsafe {
        SendInput(&inputs, std::mem::size_of::<INPUT>() as i32);
    }
}
