//! Installs SharkFiles for this user, without an installer: a copy of the program
//! in %LOCALAPPDATA%, a shortcut in the Start menu and an entry in Windows' list of
//! installed apps, which is also how it is removed.

use crate::default;
use crate::registry::{delete_empty, delete_tree, delete_value, get, put, put_number};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, CoCreateInstance, CoTaskMemFree, IPersistFile,
};
use windows::Win32::UI::Shell::*;
use windows::core::{Error, HSTRING, Interface, Result};

/// The version of the copy, and what `default.rs` found before its changes.
pub const OURS: &str = r"Software\KyoSumiVT\SharkFiles";
const APPS: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\SharkFiles";

/// Set when the installed copy has to take over from the downloaded one.
static RESTART: AtomicBool = AtomicBool::new(false);

/// Grows with every build made by GitHub; 0 for the others.
fn build() -> u32 {
    option_env!("GITHUB_RUN_NUMBER")
        .and_then(|n| n.parse().ok())
        .unwrap_or(0)
}

fn known_build() -> u32 {
    get(OURS, "Compilacion")
        .and_then(|n| n.parse().ok())
        .unwrap_or(0)
}

fn copy_path() -> Option<PathBuf> {
    let base = std::env::var_os("LOCALAPPDATA")?;
    Some(PathBuf::from(base).join(r"KyoSumiVT\SharkFiles\SharkFiles.exe"))
}

fn shortcut() -> Option<PathBuf> {
    unsafe {
        let p = SHGetKnownFolderPath(&FOLDERID_Programs, KF_FLAG_DEFAULT, None).ok()?;
        let s = p.to_string().ok();
        CoTaskMemFree(Some(p.0 as *const _));
        Some(PathBuf::from(s?).join("SharkFiles.lnk"))
    }
}

fn is_me(copy: &Path) -> bool {
    std::env::current_exe().is_ok_and(|me| crate::model::same_path(&me, copy))
}

pub fn is_installed() -> bool {
    get(APPS, "UninstallString").is_some()
}

/// Puts this program in its fixed place, unless a newer one is there. It is written
/// as a new file and then swapped, so there is never half a program there.
pub fn place() -> std::io::Result<PathBuf> {
    let none = || std::io::Error::other("Windows no dice dónde guardar los programas");
    let to = copy_path().ok_or_else(none)?;
    if to.exists() && known_build() > build() {
        return Ok(to);
    }
    if !is_me(&to) {
        let (new, old) = (to.with_extension("nuevo"), to.with_extension("viejo"));
        if let Some(d) = to.parent() {
            std::fs::create_dir_all(d)?;
        }
        std::fs::write(&new, std::fs::read(std::env::current_exe()?)?)?;
        // A running program can be renamed, but not replaced.
        let _ = std::fs::remove_file(&old);
        if to.exists() {
            std::fs::rename(&to, &old)?;
        }
        if let Err(e) = std::fs::rename(&new, &to) {
            let _ = std::fs::rename(&old, &to);
            return Err(e);
        }
        let _ = std::fs::remove_file(&old);
    }
    let _ = put(OURS, "Compilacion", &build().to_string());
    Ok(to)
}

/// At start: a newer version replaces the copy, and a missing copy comes back.
/// True if the copy changed.
pub fn refresh() -> bool {
    let installed = is_installed();
    let there = copy_path().is_some_and(|p| p.exists());
    if !(installed || default::is_on()) || (there && known_build() >= build()) {
        return false;
    }
    let r = place().map_err(Error::from).and_then(|exe| {
        if installed {
            list(&exe)?;
        }
        Ok(!is_me(&exe))
    });
    r.unwrap_or_else(|e| {
        crate::log!("No pude actualizar la copia del programa: {e}");
        false
    })
}

/// Starts the installed copy instead of this program. False if this is the copy,
/// or there is none.
pub fn hand_to_copy(args: &[String]) -> bool {
    let Some(exe) = copy_path().filter(|p| is_installed() && p.exists() && !is_me(p)) else {
        return false;
    };
    let mut c = std::process::Command::new(exe);
    for a in args {
        // Quoted by hand: a drive arrives as `C:"` and leaves as `"C:\"`, as from Windows.
        c.raw_arg(format!("\"{}\"", a.trim_end_matches('"')));
    }
    c.spawn().is_ok()
}

pub fn install() -> Result<()> {
    let r = place().map_err(Error::from).and_then(|exe| {
        link(&exe)?;
        list(&exe)?;
        if !is_me(&exe) {
            RESTART.store(true, Ordering::Relaxed);
        }
        Ok(())
    });
    if r.is_err() {
        let _ = undo();
    }
    r
}

pub fn restarts() -> bool {
    RESTART.load(Ordering::Relaxed)
}

/// The shortcut in the Start menu.
fn link(exe: &Path) -> Result<()> {
    let none = || Error::from(std::io::Error::other("Windows no dice dónde está Inicio"));
    let file = shortcut().ok_or_else(none)?;
    unsafe {
        let l: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
        l.SetPath(&HSTRING::from(exe))?;
        l.SetDescription(&HSTRING::from("Explorador de archivos"))?;
        l.cast::<IPersistFile>()?
            .Save(&HSTRING::from(file.as_path()), true)
    }
}

/// The entry in Windows' list of installed apps.
fn list(exe: &Path) -> Result<()> {
    let path = exe.to_string_lossy();
    let folder = exe.parent().unwrap_or(exe).to_string_lossy();
    let version = format!("{}.{}", env!("CARGO_PKG_VERSION"), build());
    put(APPS, "DisplayName", "SharkFiles")?;
    put(APPS, "DisplayIcon", &path)?;
    put(APPS, "DisplayVersion", &version)?;
    put(APPS, "Publisher", "KyoSumiVT")?;
    put(APPS, "InstallLocation", &folder)?;
    put_number(APPS, "NoModify", 1)?;
    put_number(APPS, "NoRepair", 1)?;
    let size = std::fs::metadata(exe).map_or(0, |m| m.len() / 1024);
    put_number(APPS, "EstimatedSize", size as u32)?;
    put(
        APPS,
        "UninstallString",
        &format!("\"{path}\" --desinstalar"),
    )
}

/// Takes the shortcut and the entry away.
fn undo() -> Result<()> {
    if let Some(f) = shortcut().filter(|f| f.exists()) {
        std::fs::remove_file(f)?;
    }
    delete_tree(APPS)?;
    forget_if_unused();
    Ok(())
}

/// The version of the copy only matters while something uses it.
pub fn forget_if_unused() {
    if !is_installed() && !default::is_on() {
        let _ = delete_value(OURS, "Compilacion");
        delete_empty(OURS);
        delete_empty(OURS.trim_end_matches(r"\SharkFiles"));
    }
}

/// Removes everything except the settings. The window must be closed.
pub fn uninstall() -> Result<()> {
    default::set(false)?;
    undo()?;
    let Some(exe) = copy_path().filter(|p| p.exists()) else {
        return Ok(());
    };
    if is_me(&exe) {
        // A running program cannot be deleted, but it can be moved: Windows empties
        // its temporary folder by itself.
        let to = format!("SharkFiles-{}.viejo", std::process::id());
        std::fs::rename(&exe, std::env::temp_dir().join(to))?;
    } else {
        std::fs::remove_file(&exe)?;
    }
    let _ = std::fs::remove_file(exe.with_extension("viejo"));
    if let Some(d) = exe.parent() {
        // Only if it is empty.
        let _ = std::fs::remove_dir(d);
    }
    Ok(())
}
