//! Changes to files. Everything goes through Windows' own file operation, so
//! conflicts, permissions and progress show its usual dialogs, nothing is ever
//! overwritten without asking, and deleting always means the recycle bin.

use crate::worker::{Done, Mail};
use std::path::PathBuf;
use windows::Win32::Foundation::HWND;
use windows::Win32::System::Com::*;
use windows::Win32::UI::Shell::*;
use windows::core::{HSTRING, Result};

#[derive(Clone, Debug, PartialEq)]
pub enum Op {
    Copy(Vec<PathBuf>, PathBuf),
    Move(Vec<PathBuf>, PathBuf),
    Rename(PathBuf, String),
    Trash(Vec<PathBuf>),
}

#[derive(Debug)]
pub struct Outcome {
    pub op: Op,
    /// Cancelled, in whole or in part.
    pub cancelled: bool,
    pub error: Option<String>,
}

pub fn run_async(mail: &Mail, op: Op) {
    let mail = mail.clone();
    std::thread::spawn(move || {
        let r = unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            let r = run(Some(mail.hwnd()), &op, false);
            CoUninitialize();
            r
        };
        let (cancelled, error) = match r {
            Ok(c) => (c, None),
            Err(e) if was_cancelled(&e) => (true, None),
            Err(e) => (false, Some(e.message())),
        };
        mail.send(Done::Op(Outcome {
            op,
            cancelled,
            error,
        }));
    });
}

/// COPYENGINE_E_USER_CANCELLED and ERROR_CANCELLED are not failures.
pub fn was_cancelled(e: &windows::core::Error) -> bool {
    matches!(e.code().0 as u32, 0x8027_0000 | 0x8007_04C7)
}

/// Returns whether something was cancelled. `quiet` shows no windows (tests).
pub fn run(owner: Option<HWND>, op: &Op, quiet: bool) -> Result<bool> {
    unsafe {
        let f: IFileOperation = CoCreateInstance(&FileOperation, None, CLSCTX_ALL)?;
        let mut flags = FOF_ALLOWUNDO | FOF_NOCONFIRMMKDIR | FOF_WANTNUKEWARNING;
        if quiet {
            flags |= FOF_SILENT | FOF_NOCONFIRMATION | FOF_NOERRORUI;
        }
        let item = |p: &PathBuf| -> Result<IShellItem> {
            SHCreateItemFromParsingName(&HSTRING::from(p.as_path()), None)
        };
        match op {
            Op::Copy(v, to) => {
                // Next to the original, a copy gets its own name.
                if v.iter()
                    .any(|p| p.parent().is_some_and(|d| crate::model::same_path(d, to)))
                {
                    flags |= FOF_RENAMEONCOLLISION;
                }
                let dest = item(to)?;
                for p in v {
                    f.CopyItem(&item(p)?, &dest, None, None)?;
                }
            }
            Op::Move(v, to) => {
                let dest = item(to)?;
                for p in v {
                    f.MoveItem(&item(p)?, &dest, None, None)?;
                }
            }
            Op::Rename(p, name) => f.RenameItem(&item(p)?, &HSTRING::from(name), None)?,
            Op::Trash(v) => {
                flags |= FOFX_RECYCLEONDELETE;
                for p in v {
                    f.DeleteItem(&item(p)?, None)?;
                }
            }
        }
        f.SetOperationFlags(flags)?;
        if let Some(h) = owner {
            f.SetOwnerWindow(h)?;
        }
        f.PerformOperations()?;
        Ok(f.GetAnyOperationsAborted()?.as_bool())
    }
}

/// Creates "Nueva carpeta" (or "Nueva carpeta (2)"...) and returns its path.
pub fn new_folder(dir: &std::path::Path) -> std::io::Result<PathBuf> {
    for n in 1..1000 {
        let p = dir.join(if n == 1 {
            "Nueva carpeta".to_string()
        } else {
            format!("Nueva carpeta ({n})")
        });
        match std::fs::create_dir(&p) {
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            r => return r.map(|_| p),
        }
    }
    Err(std::io::ErrorKind::AlreadyExists.into())
}
