//! Changes to files. Everything goes through Windows' own file operation, so
//! conflicts, permissions and progress show its usual dialogs, nothing is ever
//! overwritten without asking, and deleting always means the recycle bin.

use crate::batch;
use crate::worker::{Done, Mail};
use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use windows::Win32::Foundation::HWND;
use windows::Win32::System::Com::*;
use windows::Win32::UI::Shell::*;
use windows::core::{HRESULT, HSTRING, PCWSTR, Ref, Result, implement, s};

#[derive(Clone, Debug, PartialEq)]
pub enum Op {
    Copy(Vec<PathBuf>, PathBuf),
    Move(Vec<PathBuf>, PathBuf),
    Rename(PathBuf, String),
    RenameMany(Vec<(PathBuf, String)>),
    Trash(Vec<PathBuf>),
    Undo(Undo),
}

/// What it takes to leave things as they were before an operation.
#[derive(Clone, Debug, PartialEq)]
pub enum Undo {
    /// Where each one is now and the name it had.
    Names(Vec<(PathBuf, String)>),
    /// Where each one is now and where it was.
    Places(Vec<(PathBuf, PathBuf)>),
    /// Where each one was and where the recycle bin keeps it.
    Bin(Vec<(PathBuf, PathBuf)>),
    /// Copies, that go to the recycle bin.
    Copies(Vec<PathBuf>),
}

impl Undo {
    pub fn len(&self) -> usize {
        match self {
            Undo::Names(v) => v.len(),
            Undo::Places(v) | Undo::Bin(v) => v.len(),
            Undo::Copies(v) => v.len(),
        }
    }

    /// Leaves only what is still where the operation put it.
    pub fn still_there(self) -> Undo {
        fn left<T>(v: Vec<T>, p: impl Fn(&T) -> &PathBuf) -> Vec<T> {
            v.into_iter().filter(|x| p(x).exists()).collect()
        }
        match self {
            Undo::Names(v) => Undo::Names(left(v, |x| &x.0)),
            Undo::Places(v) => Undo::Places(left(v, |x| &x.0)),
            Undo::Bin(v) => Undo::Bin(left(v, |x| &x.1)),
            Undo::Copies(v) => Undo::Copies(left(v, |x| x)),
        }
    }
}

#[derive(Debug)]
pub struct Outcome {
    pub op: Op,
    /// Cancelled, in whole or in part.
    pub cancelled: bool,
    pub error: Option<String>,
    /// How to undo what was done, if anything was.
    pub undo: Option<Undo>,
}

pub fn run_async(mail: &Mail, op: Op) {
    let mail = mail.clone();
    std::thread::spawn(move || {
        let (r, undo) = unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            let r = run_noted(Some(mail.hwnd()), &op, false);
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
            undo,
        }));
    });
}

/// COPYENGINE_E_USER_CANCELLED and ERROR_CANCELLED are not failures.
pub fn was_cancelled(e: &windows::core::Error) -> bool {
    matches!(e.code().0 as u32, 0x8027_0000 | 0x8007_04C7)
}

/// What Windows says it did with each file.
#[derive(Default)]
struct Notes {
    /// From where and to where.
    done: Vec<(PathBuf, PathBuf)>,
    /// Ones that found something with their name: they were mixed with it, or
    /// replaced it, so taking them back would take what was there too.
    mixed: Vec<PathBuf>,
}

impl Notes {
    /// Whole folders only once, without what was inside.
    fn whole(&self) -> Vec<(PathBuf, PathBuf)> {
        let clean: Vec<_> = self
            .done
            .iter()
            .filter(|d| !self.mixed.contains(&d.0))
            .collect();
        clean
            .iter()
            .filter(|d| {
                let mut up = d.0.ancestors().skip(1);
                !up.any(|a| clean.iter().any(|c| c.0 == a))
            })
            .map(|d| (*d).clone())
            .collect()
    }
}

fn path_of(i: &Ref<'_, IShellItem>) -> Option<PathBuf> {
    unsafe {
        let t = i.as_ref()?.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        let p = t.to_string().ok();
        CoTaskMemFree(Some(t.0 as *const _));
        p.map(PathBuf::from)
    }
}

#[implement(IFileOperationProgressSink)]
struct Sink(Rc<RefCell<Notes>>);

impl Sink {
    fn before(&self, item: &Ref<'_, IShellItem>, to: &Ref<'_, IShellItem>, name: &PCWSTR) {
        let (Some(from), Some(to)) = (path_of(item), path_of(to)) else {
            return;
        };
        let name = match name.is_null() {
            true => String::new(),
            false => unsafe { name.to_string() }.unwrap_or_default(),
        };
        let to = match (name.is_empty(), from.file_name()) {
            (true, Some(n)) => to.join(n),
            _ => to.join(name),
        };
        if to.exists() {
            self.0.borrow_mut().mixed.push(from);
        }
    }

    fn after(&self, item: &Ref<'_, IShellItem>, hr: HRESULT, new: &Ref<'_, IShellItem>) {
        // Some successes mean "skipped": those bring nothing new.
        if hr.is_ok()
            && let (Some(from), Some(to)) = (path_of(item), path_of(new))
        {
            self.0.borrow_mut().done.push((from, to));
        }
    }
}

#[allow(non_snake_case)]
impl IFileOperationProgressSink_Impl for Sink_Impl {
    fn StartOperations(&self) -> Result<()> {
        Ok(())
    }
    fn FinishOperations(&self, _: HRESULT) -> Result<()> {
        Ok(())
    }
    fn PreRenameItem(&self, _: u32, _: Ref<'_, IShellItem>, _: &PCWSTR) -> Result<()> {
        Ok(())
    }
    fn PostRenameItem(
        &self,
        _: u32,
        item: Ref<'_, IShellItem>,
        _: &PCWSTR,
        hr: HRESULT,
        new: Ref<'_, IShellItem>,
    ) -> Result<()> {
        self.after(&item, hr, &new);
        Ok(())
    }
    fn PreMoveItem(
        &self,
        _: u32,
        item: Ref<'_, IShellItem>,
        to: Ref<'_, IShellItem>,
        name: &PCWSTR,
    ) -> Result<()> {
        self.before(&item, &to, name);
        Ok(())
    }
    fn PostMoveItem(
        &self,
        _: u32,
        item: Ref<'_, IShellItem>,
        _: Ref<'_, IShellItem>,
        _: &PCWSTR,
        hr: HRESULT,
        new: Ref<'_, IShellItem>,
    ) -> Result<()> {
        self.after(&item, hr, &new);
        Ok(())
    }
    fn PreCopyItem(
        &self,
        _: u32,
        item: Ref<'_, IShellItem>,
        to: Ref<'_, IShellItem>,
        name: &PCWSTR,
    ) -> Result<()> {
        self.before(&item, &to, name);
        Ok(())
    }
    fn PostCopyItem(
        &self,
        _: u32,
        item: Ref<'_, IShellItem>,
        _: Ref<'_, IShellItem>,
        _: &PCWSTR,
        hr: HRESULT,
        new: Ref<'_, IShellItem>,
    ) -> Result<()> {
        self.after(&item, hr, &new);
        Ok(())
    }
    fn PreDeleteItem(&self, _: u32, _: Ref<'_, IShellItem>) -> Result<()> {
        Ok(())
    }
    fn PostDeleteItem(
        &self,
        _: u32,
        item: Ref<'_, IShellItem>,
        hr: HRESULT,
        new: Ref<'_, IShellItem>,
    ) -> Result<()> {
        self.after(&item, hr, &new);
        Ok(())
    }
    fn PreNewItem(&self, _: u32, _: Ref<'_, IShellItem>, _: &PCWSTR) -> Result<()> {
        Ok(())
    }
    fn PostNewItem(
        &self,
        _: u32,
        _: Ref<'_, IShellItem>,
        _: &PCWSTR,
        _: &PCWSTR,
        _: u32,
        _: HRESULT,
        _: Ref<'_, IShellItem>,
    ) -> Result<()> {
        Ok(())
    }
    fn UpdateProgress(&self, _: u32, _: u32) -> Result<()> {
        Ok(())
    }
    fn ResetTimer(&self) -> Result<()> {
        Ok(())
    }
    fn PauseTimer(&self) -> Result<()> {
        Ok(())
    }
    fn ResumeTimer(&self) -> Result<()> {
        Ok(())
    }
}

/// Returns whether something was cancelled. `quiet` shows no windows (tests).
pub fn run(owner: Option<HWND>, op: &Op, quiet: bool) -> Result<bool> {
    run_noted(owner, op, quiet).0
}

/// The same, and how to undo it.
pub fn run_noted(owner: Option<HWND>, op: &Op, quiet: bool) -> (Result<bool>, Option<Undo>) {
    let notes: Rc<RefCell<Notes>> = Default::default();
    let once = |op: &Op| perform(owner, op, quiet, &notes);
    let r = match op {
        Op::RenameMany(v) => rename_many(v, once),
        Op::Undo(Undo::Names(v)) => rename_many(v, once),
        Op::Undo(Undo::Bin(v)) => {
            let v: Vec<&PathBuf> = v.iter().map(|x| &x.1).collect();
            unsafe { restore(owner, &v, quiet) }.map(|_| false)
        }
        Op::Undo(Undo::Copies(v)) => once(&Op::Trash(v.clone())),
        op => once(op),
    };
    let notes = notes.borrow();
    let undo = match op {
        Op::Copy(..) => Undo::Copies(notes.whole().into_iter().map(|d| d.1).collect()),
        Op::Move(..) => Undo::Places(notes.whole().into_iter().map(|d| (d.1, d.0)).collect()),
        Op::Trash(_) => Undo::Bin(notes.whole()),
        Op::Rename(p, _) => Undo::Names(renamed(&[p], &notes.done)),
        Op::RenameMany(v) => {
            let v: Vec<&PathBuf> = v.iter().map(|x| &x.0).collect();
            Undo::Names(renamed(&v, &notes.done))
        }
        // What could not be undone can be tried again.
        Op::Undo(u) => u.clone().still_there(),
    };
    (r, (undo.len() > 0).then_some(undo))
}

/// Where each file ended after all its changes of name, and the name it had.
fn renamed(v: &[&PathBuf], done: &[(PathBuf, PathBuf)]) -> Vec<(PathBuf, String)> {
    // Windows may write a folder in another way (short names, capitals), so the
    // folders are compared as they really are.
    let mut known: HashMap<PathBuf, PathBuf> = HashMap::new();
    let mut real = |p: &Path| {
        let dir = p.parent().unwrap_or(p);
        let dir = known
            .entry(dir.to_path_buf())
            .or_insert_with(|| dir.canonicalize().unwrap_or_else(|_| dir.to_path_buf()));
        dir.join(p.file_name().unwrap_or_default())
    };
    let mut now: Vec<PathBuf> = v.iter().map(|p| (*p).clone()).collect();
    let mut at: HashMap<PathBuf, usize> =
        now.iter().enumerate().map(|(i, p)| (real(p), i)).collect();
    for (from, to) in done {
        if let Some(i) = at.remove(&real(from)) {
            now[i] = now[i].with_file_name(to.file_name().unwrap_or_default());
            at.insert(real(to), i);
        }
    }
    now.into_iter()
        .zip(v)
        .filter(|(now, old)| now != **old)
        .filter_map(|(now, old)| Some((now, old.file_name()?.to_string_lossy().into_owned())))
        .collect()
}

fn rename_many(v: &[(PathBuf, String)], mut once: impl FnMut(&Op) -> Result<bool>) -> Result<bool> {
    let rounds = batch::rounds(v);
    let mut r = Ok(false);
    for round in &rounds {
        r = once(&Op::RenameMany(round.clone()));
        if !matches!(r, Ok(false)) {
            break;
        }
    }
    // Nothing keeps a name of ours if it stopped halfway.
    if rounds.len() > 1 && !matches!(r, Ok(false)) {
        let back = rounds[0].iter().filter_map(|(p, n)| {
            let now = p.with_file_name(n);
            let old = p.file_name()?.to_string_lossy().into_owned();
            (now.exists() && !p.exists()).then_some((now, old))
        });
        let back: Vec<_> = back.collect();
        if !back.is_empty() {
            let _ = once(&Op::RenameMany(back));
        }
    }
    r
}

fn perform(owner: Option<HWND>, op: &Op, quiet: bool, notes: &Rc<RefCell<Notes>>) -> Result<bool> {
    unsafe {
        let f: IFileOperation = CoCreateInstance(&FileOperation, None, CLSCTX_ALL)?;
        let mut flags = FOF_ALLOWUNDO | FOF_NOCONFIRMMKDIR | FOF_WANTNUKEWARNING;
        if quiet {
            flags |= FOF_SILENT | FOF_NOCONFIRMATION | FOF_NOERRORUI;
        }
        let item = |p: &Path| -> Result<IShellItem> {
            SHCreateItemFromParsingName(&HSTRING::from(p), None)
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
            Op::RenameMany(v) => {
                for (p, name) in v {
                    f.RenameItem(&item(p)?, &HSTRING::from(name), None)?;
                }
            }
            Op::Trash(v) => {
                flags |= FOFX_RECYCLEONDELETE;
                for p in v {
                    f.DeleteItem(&item(p)?, None)?;
                }
            }
            Op::Undo(Undo::Places(v)) => {
                for (now, old) in v {
                    if let (Some(dir), Some(name)) = (old.parent(), old.file_name()) {
                        f.MoveItem(&item(now)?, &item(dir)?, &HSTRING::from(name), None)?;
                    }
                }
            }
            // These are made of the others.
            Op::Undo(_) => {}
        }
        f.SetOperationFlags(flags)?;
        if let Some(h) = owner {
            f.SetOwnerWindow(h)?;
        }
        let sink: IFileOperationProgressSink = Sink(notes.clone()).into();
        let id = f.Advise(&sink)?;
        let r = f.PerformOperations();
        let _ = f.Unadvise(id);
        r?;
        Ok(f.GetAnyOperationsAborted()?.as_bool())
    }
}

/// Windows' own "Restore" of the recycle bin, for the files kept there as `v`.
unsafe fn restore(owner: Option<HWND>, v: &[&PathBuf], quiet: bool) -> Result<()> {
    unsafe {
        let bin: IShellItem =
            SHGetKnownFolderItem(&FOLDERID_RecycleBinFolder, KF_FLAG_DEFAULT, None)?;
        let all: IEnumShellItems = bin.BindToHandler(None, &BHID_EnumItems)?;
        let mut ids = Vec::new();
        loop {
            let mut one = [None];
            if all.Next(&mut one, None).is_err() {
                break;
            }
            let Some(i) = one[0].take() else { break };
            let Ok(t) = i.GetDisplayName(SIGDN_FILESYSPATH) else {
                continue;
            };
            let p = PathBuf::from(t.to_string().unwrap_or_default());
            CoTaskMemFree(Some(t.0 as *const _));
            if v.iter().any(|x| crate::model::same_path(x, &p)) {
                ids.push(SHGetIDListFromObject(&i)?);
            }
        }
        let list: Vec<*const _> = ids.iter().map(|i| *i as *const _).collect();
        let r = if list.is_empty() {
            Ok(())
        } else {
            SHCreateShellItemArrayFromIDLists(&list)
                .and_then(|a| a.BindToHandler::<_, IContextMenu>(None, &BHID_SFUIObject))
                .and_then(|m| {
                    let silent = if quiet { 0x400 } else { 0 }; // CMIC_MASK_FLAG_NO_UI
                    m.InvokeCommand(&CMINVOKECOMMANDINFO {
                        cbSize: size_of::<CMINVOKECOMMANDINFO>() as u32,
                        fMask: 0x100 | silent, // CMIC_MASK_NOASYNC
                        hwnd: owner.unwrap_or_default(),
                        lpVerb: s!("undelete"),
                        ..Default::default()
                    })
                })
        };
        for i in ids {
            CoTaskMemFree(Some(i as *const _));
        }
        r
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
