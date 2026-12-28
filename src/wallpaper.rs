//! Reads the desktop wallpaper once, very small, to take an accent colour from
//! it, and the Windows light/dark setting. Nothing polls: the main window reads
//! them again only when Windows broadcasts that the wallpaper or theme changed.

use crate::theme::{self, Rgb};
use windows::Win32::Foundation::{GENERIC_READ, HWND, LPARAM, WPARAM};
use windows::Win32::Graphics::Gdi::{COLOR_DESKTOP, GetSysColor};
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize,
};
use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};
use windows::Win32::UI::WindowsAndMessaging::{
    PostMessageW, SPI_GETDESKWALLPAPER, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SystemParametersInfoW,
};
use windows::core::{HSTRING, w};

/// Side of the thumbnail the colour is read from.
const THUMB: u32 = 64;

/// Whether Windows uses light mode for the taskbar and shell.
pub fn windows_light() -> bool {
    let mut v = 0u32;
    let mut size = 4u32;
    unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize"),
            w!("SystemUsesLightTheme"),
            RRF_RT_REG_DWORD,
            None,
            Some(&mut v as *mut u32 as *mut _),
            Some(&mut size),
        )
        .is_ok()
            && v != 0
    }
}

/// Reads the wallpaper colour in a background thread, stores it with
/// `theme::set_wallpaper` and posts `msg` to `notify` when done.
pub fn read_async(notify: HWND, msg: u32) {
    let target = notify.0 as isize;
    std::thread::spawn(move || {
        let c = read();
        match c {
            Some(c) => crate::log!("Color del fondo de pantalla: {}", theme::hex(c)),
            None => crate::log!("El fondo de pantalla no tiene un color vivo: uso el de siempre"),
        }
        theme::set_wallpaper(c);
        unsafe {
            let _ = PostMessageW(Some(HWND(target as *mut _)), msg, WPARAM(0), LPARAM(0));
        }
    });
}

fn read() -> Option<Rgb> {
    let path = wallpaper_path();
    let pixels = path.and_then(|p| unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let px = thumbnail(&p).ok();
        CoUninitialize();
        px
    });
    match pixels {
        Some(px) => theme::vivid_color(&px),
        None => {
            // Solid colour background.
            let c = unsafe { GetSysColor(COLOR_DESKTOP) };
            let px = [[
                (c & 0xff) as u8,
                (c >> 8 & 0xff) as u8,
                (c >> 16 & 0xff) as u8,
            ]];
            theme::vivid_color(&px)
        }
    }
}

fn wallpaper_path() -> Option<String> {
    let mut buf = [0u16; 520];
    unsafe {
        let _ = SystemParametersInfoW(
            SPI_GETDESKWALLPAPER,
            buf.len() as u32,
            Some(buf.as_mut_ptr() as *mut _),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        );
    }
    let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    let path = String::from_utf16_lossy(&buf[..len]);
    if !path.is_empty() && std::path::Path::new(&path).exists() {
        return Some(path);
    }
    // Slideshows and Spotlight leave the current picture here.
    let cached =
        std::env::var("APPDATA").ok()? + "\\Microsoft\\Windows\\Themes\\TranscodedWallpaper";
    std::path::Path::new(&cached).exists().then_some(cached)
}

/// Decodes the picture scaled down to a small thumbnail, as RGB pixels.
unsafe fn thumbnail(path: &str) -> windows::core::Result<Vec<[u8; 3]>> {
    unsafe {
        let wic: IWICImagingFactory =
            CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
        let decoder = wic.CreateDecoderFromFilename(
            &HSTRING::from(path),
            None,
            GENERIC_READ,
            WICDecodeMetadataCacheOnDemand,
        )?;
        let frame = decoder.GetFrame(0)?;
        let (mut w, mut h) = (0u32, 0u32);
        frame.GetSize(&mut w, &mut h)?;
        let k = (THUMB as f32 / w.max(h).max(1) as f32).min(1.0);
        let (tw, th) = (
            ((w as f32 * k) as u32).max(1),
            ((h as f32 * k) as u32).max(1),
        );
        let scaler = wic.CreateBitmapScaler()?;
        scaler.Initialize(&frame, tw, th, WICBitmapInterpolationModeFant)?;
        let conv = wic.CreateFormatConverter()?;
        conv.Initialize(
            &scaler,
            &GUID_WICPixelFormat32bppBGRA,
            WICBitmapDitherTypeNone,
            None,
            0.0,
            WICBitmapPaletteTypeMedianCut,
        )?;
        let mut buf = vec![0u8; (tw * th * 4) as usize];
        conv.CopyPixels(std::ptr::null(), tw * 4, &mut buf)?;
        Ok(buf
            .as_chunks::<4>()
            .0
            .iter()
            .map(|p| [p[2], p[1], p[0]])
            .collect())
    }
}
