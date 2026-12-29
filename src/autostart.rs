//! "Start with Windows" through the per-user Run key (no administrator rights needed).
//!
//! Two things can quietly break it: the entry may point at an older copy of the
//! program (each new version is usually unpacked somewhere else), and Windows may
//! have it switched off under Settings › Apps › Startup or in the Task Manager
//! (`StartupApproved\Run`). `repair` fixes the first at every start; turning the
//! option on from SharkCustom also clears the second.

use crate::winutil::{from_wide, wide};
use windows::Win32::System::Registry::*;
use windows::core::{PCWSTR, w};

const RUN_KEY: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
const APPROVED_KEY: PCWSTR =
    w!("Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\StartupApproved\\Run");
const VALUE: PCWSTR = w!("SharkCustom");

/// The command line in the Run key, if there is one.
fn registered() -> Option<String> {
    let mut buf = [0u16; 1024];
    let mut size = (buf.len() * 2) as u32;
    unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            RUN_KEY,
            VALUE,
            RRF_RT_REG_SZ,
            None,
            Some(buf.as_mut_ptr() as *mut _),
            Some(&mut size),
        )
        .ok()
        .ok()?;
    }
    Some(from_wide(&buf))
}

/// Windows' own switch for startup apps: the first byte is odd (3) when it is off.
fn switched_off_by_windows() -> bool {
    let mut buf = [0u8; 12];
    let mut size = buf.len() as u32;
    let ok = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            APPROVED_KEY,
            VALUE,
            RRF_RT_REG_BINARY,
            None,
            Some(buf.as_mut_ptr() as *mut _),
            Some(&mut size),
        )
        .is_ok()
    };
    ok && size > 0 && buf[0] & 1 == 1
}

fn command() -> Option<String> {
    let exe = std::env::current_exe().ok()?;
    Some(format!("\"{}\"", exe.display()))
}

pub fn is_enabled() -> bool {
    registered().is_some() && !switched_off_by_windows()
}

fn write_run(cmd: &str) -> windows::core::Result<()> {
    let data = wide(cmd);
    unsafe {
        let bytes = std::slice::from_raw_parts(data.as_ptr() as *const u8, data.len() * 2);
        RegSetKeyValueW(
            HKEY_CURRENT_USER,
            RUN_KEY,
            VALUE,
            REG_SZ.0,
            Some(bytes.as_ptr() as *const _),
            bytes.len() as u32,
        )
        .ok()
    }
}

/// Running from the temp folder (e.g. opened straight from inside a .zip, which
/// Windows unpacks there and deletes later).
fn in_temp() -> bool {
    let (Ok(exe), temp) = (std::env::current_exe(), std::env::temp_dir()) else {
        return false;
    };
    let exe = exe.to_string_lossy().to_lowercase();
    let temp = temp.to_string_lossy().to_lowercase();
    !temp.is_empty() && exe.starts_with(temp.trim_end_matches('\\'))
}

pub fn set(enabled: bool) {
    if enabled {
        if in_temp() {
            crate::log!(
                "Iniciar con Windows: SharkCustom está en una carpeta temporal (¿abierto desde el .zip?); sácalo del .zip primero"
            );
        }
        let Some(cmd) = command() else { return };
        let r = write_run(&cmd);
        // Turned on here: Windows' own "off" switch must not keep it from starting.
        unsafe {
            let _ = RegDeleteKeyValueW(HKEY_CURRENT_USER, APPROVED_KEY, VALUE);
        }
        crate::log!("Iniciar con Windows activado ({:?})", r);
    } else {
        let r = unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, RUN_KEY, VALUE) };
        crate::log!("Iniciar con Windows desactivado ({:?})", r);
    }
}

/// At every start: if starting with Windows is on but points at another copy of the
/// program (an older version somewhere else), point it at this one.
pub fn repair() {
    let Some(old) = registered() else { return };
    let Some(cmd) = command() else { return };
    if in_temp() {
        crate::log!(
            "SharkCustom se abrió desde una carpeta temporal (¿dentro del .zip?): Iniciar con Windows no se cambia"
        );
        return;
    }
    if old.trim().eq_ignore_ascii_case(&cmd) {
        if switched_off_by_windows() {
            crate::log!(
                "Iniciar con Windows está apagado en Windows (Configuración › Aplicaciones › Inicio)"
            );
        }
        return;
    }
    match write_run(&cmd) {
        Ok(()) => crate::log!("Iniciar con Windows apuntaba a otra copia ({old}); ahora a esta"),
        Err(e) => crate::log!("No pude actualizar Iniciar con Windows: {e}"),
    }
}
