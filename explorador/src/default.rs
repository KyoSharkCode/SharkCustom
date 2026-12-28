//! Makes SharkFiles open folders and Win+E, and undoes it. Only for this user
//! (HKEY_CURRENT_USER), and what was there before is kept to put it back.
//!
//! The registry never points at the downloaded file, which may be moved or
//! deleted, but at the copy that `install.rs` keeps in %LOCALAPPDATA%.

use crate::install::{self, OURS};
use crate::registry::{delete_empty, delete_tree, delete_value, get, put};
use windows::Win32::UI::Shell::{SHCNE_ASSOCCHANGED, SHCNF_IDLIST, SHChangeNotify};
use windows::core::{Error, Result};

const VERB: &str = "SharkFiles";
const FOLDERS: &str = r"Software\Classes\Directory\shell";
const DRIVES: &str = r"Software\Classes\Drive\shell";
/// What Windows runs for Win+E: a new window of its explorer.
const EXPLORER: &str = r"Software\Classes\CLSID\{52205fd8-5dfb-447d-801a-d0b52f2e83e1}";
const EXPLORER_COMMAND: &str =
    r"Software\Classes\CLSID\{52205fd8-5dfb-447d-801a-d0b52f2e83e1}\shell\opennewwindow\command";

/// Whether folders open with SharkFiles.
pub fn is_on() -> bool {
    get(FOLDERS, "").as_deref() == Some(VERB)
}

fn is_win_e() -> bool {
    get(EXPLORER_COMMAND, "").is_some_and(|c| c.ends_with("SharkFiles.exe\""))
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
    let exe = install::place().map_err(Error::from)?;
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
    for name in ["Carpetas", "Discos", "WinE", "WinEDelegado"] {
        delete_value(OURS, name)?;
    }
    install::forget_if_unused();
    Ok(())
}
