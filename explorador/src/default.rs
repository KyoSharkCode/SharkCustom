//! Makes SharkFiles open folders and Win+E, and undoes it. Only for this user
//! (HKEY_CURRENT_USER), and what was there before is kept to put it back.
//!
//! The registry never points at the downloaded file, which may be moved or
//! deleted, but at a copy in %LOCALAPPDATA% that newer versions keep up to date.

use std::path::PathBuf;
use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS};
use windows::Win32::System::Registry::*;
use windows::Win32::UI::Shell::{SHCNE_ASSOCCHANGED, SHCNF_IDLIST, SHChangeNotify};
use windows::core::{Error, HSTRING, Result};

const VERB: &str = "SharkFiles";
const FOLDERS: &str = r"Software\Classes\Directory\shell";
const DRIVES: &str = r"Software\Classes\Drive\shell";
/// What Windows runs for Win+E: a new window of its explorer.
const EXPLORER: &str = r"Software\Classes\CLSID\{52205fd8-5dfb-447d-801a-d0b52f2e83e1}";
const EXPLORER_COMMAND: &str =
    r"Software\Classes\CLSID\{52205fd8-5dfb-447d-801a-d0b52f2e83e1}\shell\opennewwindow\command";
/// The values that were there before, and the version of the copy.
const OURS: &str = r"Software\KyoSumiVT\SharkFiles";

/// Grows with every build made by GitHub; 0 for the others.
fn build() -> u32 {
    option_env!("GITHUB_RUN_NUMBER")
        .and_then(|n| n.parse().ok())
        .unwrap_or(0)
}

fn copy_path() -> Option<PathBuf> {
    let base = std::env::var_os("LOCALAPPDATA")?;
    Some(PathBuf::from(base).join(r"KyoSumiVT\SharkFiles\SharkFiles.exe"))
}

fn get(key: &str, name: &str) -> Option<String> {
    let (key, name) = (HSTRING::from(key), HSTRING::from(name));
    let mut b = vec![0u16; 2048];
    let mut size = (b.len() * 2) as u32;
    let r = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            &key,
            &name,
            RRF_RT_REG_SZ | RRF_RT_REG_EXPAND_SZ | RRF_NOEXPAND,
            None,
            Some(b.as_mut_ptr() as *mut _),
            Some(&mut size),
        )
    };
    let end = b.iter().position(|&c| c == 0)?;
    (r == ERROR_SUCCESS).then(|| String::from_utf16_lossy(&b[..end]))
}

fn put(key: &str, name: &str, value: &str) -> Result<()> {
    let (key, name) = (HSTRING::from(key), HSTRING::from(name));
    let v: Vec<u16> = value.encode_utf16().chain([0]).collect();
    unsafe {
        RegSetKeyValueW(
            HKEY_CURRENT_USER,
            &key,
            &name,
            REG_SZ.0,
            Some(v.as_ptr() as *const _),
            (v.len() * 2) as u32,
        )
        .ok()
    }
}

fn delete_value(key: &str, name: &str) -> Result<()> {
    let (key, name) = (HSTRING::from(key), HSTRING::from(name));
    let r = unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, &key, &name) };
    if r == ERROR_FILE_NOT_FOUND {
        return Ok(());
    }
    r.ok()
}

fn delete_tree(key: &str) -> Result<()> {
    let r = unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, &HSTRING::from(key)) };
    if r == ERROR_FILE_NOT_FOUND {
        return Ok(());
    }
    r.ok()
}

/// Deletes a key only if nothing is left in it.
fn delete_empty(key: &str) {
    let key = HSTRING::from(key);
    let mut h = HKEY::default();
    let (mut keys, mut values) = (1u32, 1u32);
    unsafe {
        if RegOpenKeyExW(HKEY_CURRENT_USER, &key, None, KEY_READ, &mut h).is_err() {
            return;
        }
        let r = RegQueryInfoKeyW(
            h,
            None,
            None,
            None,
            Some(&mut keys),
            None,
            None,
            Some(&mut values),
            None,
            None,
            None,
            None,
        );
        let _ = RegCloseKey(h);
        if r.is_ok() && keys == 0 && values == 0 {
            let _ = RegDeleteKeyW(HKEY_CURRENT_USER, &key);
        }
    }
}

/// Whether folders open with SharkFiles.
pub fn is_on() -> bool {
    get(FOLDERS, "").as_deref() == Some(VERB)
}

fn is_win_e() -> bool {
    get(EXPLORER_COMMAND, "").is_some_and(|c| c.ends_with("SharkFiles.exe\""))
}

/// Puts this program in its fixed place. It is written as a new file and then
/// swapped, so there is never half a program there.
fn install() -> std::io::Result<PathBuf> {
    let none = || std::io::Error::other("Windows no dice dónde guardar los programas");
    let to = copy_path().ok_or_else(none)?;
    let me = std::env::current_exe()?;
    if !crate::model::same_path(&me, &to) {
        let (new, old) = (to.with_extension("nuevo"), to.with_extension("viejo"));
        if let Some(d) = to.parent() {
            std::fs::create_dir_all(d)?;
        }
        std::fs::write(&new, std::fs::read(&me)?)?;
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
pub fn refresh() {
    if !is_on() {
        return;
    }
    let there = copy_path().is_some_and(|p| p.exists());
    let known = get(OURS, "Compilacion").and_then(|n| n.parse().ok());
    if (!there || known.unwrap_or(0) < build())
        && let Err(e) = install()
    {
        crate::log!("No pude actualizar la copia del programa: {e}");
    }
}

fn notify() {
    unsafe { SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, None, None) };
}

pub fn set(on: bool) -> Result<()> {
    let r = if on {
        let r = turn_on();
        if r.is_err() {
            let _ = turn_off();
        }
        r
    } else {
        turn_off()
    };
    notify();
    r
}

fn turn_on() -> Result<()> {
    let exe = install().map_err(Error::from)?;
    let exe = exe.to_string_lossy();
    for (key, saved) in [(FOLDERS, "Carpetas"), (DRIVES, "Discos")] {
        if let Some(v) = get(key, "").filter(|v| v != VERB) {
            put(OURS, saved, &v)?;
        }
        let verb = format!(r"{key}\{VERB}");
        put(&verb, "", "Abrir en SharkFiles")?;
        put(&verb, "Icon", &exe)?;
        put(
            &format!(r"{verb}\command"),
            "",
            &format!("\"{exe}\" \"%1\""),
        )?;
    }
    if !is_win_e() {
        for (name, saved) in [("", "WinE"), ("DelegateExecute", "WinEDelegado")] {
            if let Some(v) = get(EXPLORER_COMMAND, name) {
                put(OURS, saved, &v)?;
            }
        }
    }
    // Empty on purpose: it hides Windows' own handler for this user.
    put(EXPLORER_COMMAND, "DelegateExecute", "")?;
    put(EXPLORER_COMMAND, "", &format!("\"{exe}\""))?;
    // Last, once everything they point to exists.
    put(DRIVES, "", VERB)?;
    put(FOLDERS, "", VERB)
}

/// Puts back what was there. What another program changed later stays.
fn turn_off() -> Result<()> {
    let back = |key: &str, name: &str, saved: &str| match get(OURS, saved) {
        Some(v) => put(key, name, &v),
        None => delete_value(key, name),
    };
    for (key, saved) in [(FOLDERS, "Carpetas"), (DRIVES, "Discos")] {
        if get(key, "").as_deref() == Some(VERB) {
            back(key, "", saved)?;
        }
        delete_tree(&format!(r"{key}\{VERB}"))?;
        delete_empty(key);
        delete_empty(key.trim_end_matches(r"\shell"));
    }
    if is_win_e() {
        back(EXPLORER_COMMAND, "", "WinE")?;
        back(EXPLORER_COMMAND, "DelegateExecute", "WinEDelegado")?;
        for k in [
            r"\shell\opennewwindow\command",
            r"\shell\opennewwindow",
            r"\shell",
            "",
        ] {
            delete_empty(&format!("{EXPLORER}{k}"));
        }
    }
    for name in ["Carpetas", "Discos", "WinE", "WinEDelegado", "Compilacion"] {
        delete_value(OURS, name)?;
    }
    delete_empty(OURS);
    delete_empty(OURS.trim_end_matches(r"\SharkFiles"));
    Ok(())
}
