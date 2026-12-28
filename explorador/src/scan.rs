//! Walks through a whole folder: looking for names and adding up sizes. It runs in
//! its own thread, says what it finds little by little and stops when nobody wants
//! the answer any more.

use crate::model::{self, Entry, Kind};
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

/// Most results of a search. More than this is not a search any more.
pub const MOST: usize = 2000;
/// How deep the size of each folder is kept, so going into it is immediate.
pub const DEPTH: usize = 4;
/// Between one report and the next.
const PACE: Duration = Duration::from_millis(250);

/// Whoever asked for a walk keeps this: dropping it stops the walk.
pub struct Leash(Arc<AtomicBool>);

/// The end of the leash that the walk looks at.
#[derive(Clone)]
pub struct Loose(Arc<AtomicBool>);

pub fn leash() -> (Leash, Loose) {
    let a = Arc::new(AtomicBool::new(false));
    (Leash(a.clone()), Loose(a))
}

impl Drop for Leash {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Relaxed);
    }
}

impl Loose {
    pub fn stopped(&self) -> bool {
        self.0.load(Ordering::Relaxed)
    }
}

/// A file or folder on the disk, with what decides whether it is seen.
pub struct Found {
    pub entry: Entry,
    pub hidden: bool,
    /// Hidden and of the system: never shown.
    pub system: bool,
    /// Leads somewhere else: following it could go round for ever.
    pub link: bool,
    /// Its contents are in the cloud and take no space here.
    pub away: bool,
}

pub fn found(e: &std::fs::DirEntry) -> Option<Found> {
    let m = e.metadata().ok()?;
    #[cfg(windows)]
    let (a, modified) = {
        use std::os::windows::fs::MetadataExt;
        (m.file_attributes(), m.last_write_time())
    };
    #[cfg(not(windows))]
    let (a, modified) = (if m.is_dir() { 0x10u32 } else { 0 }, 0u64);
    // FILE_ATTRIBUTE_*: HIDDEN 2, SYSTEM 4, DIRECTORY 0x10, REPARSE_POINT 0x400,
    // OFFLINE 0x1000, RECALL_ON_DATA_ACCESS 0x400000.
    let is = |f: u32| a & f != 0;
    let name = e.file_name().to_string_lossy().into_owned();
    let dir = is(0x10);
    // OneDrive's folders are reparse points too, but not links.
    let link = m.is_symlink() || (is(0x400) && e.file_type().is_ok_and(|t| t.is_symlink()));
    Some(Found {
        hidden: is(2),
        system: is(2) && is(4),
        link,
        away: is(0x1000) || is(0x40_0000),
        entry: Entry {
            kind: if dir {
                Kind::Folder
            } else {
                model::kind_of(&name)
            },
            path: e.path(),
            size: if dir { 0 } else { m.len() },
            modified,
            name,
        },
    })
}

/// Windows' own folder, full of names that nobody looks for.
fn is_windows(p: &Path) -> bool {
    p.file_name()
        .is_some_and(|n| n.eq_ignore_ascii_case("Windows"))
        && p.parent().is_some_and(|d| d.parent().is_none())
}

/// Looks for `query` under `roots`, nearest first, leaving out what is right in
/// `home` (already on screen). True if there were too many.
pub fn search(
    roots: &[PathBuf],
    home: &Path,
    query: &str,
    hidden: bool,
    stop: &Loose,
    tell: &mut dyn FnMut(Vec<Entry>),
) -> bool {
    let mut todo: VecDeque<PathBuf> = roots.iter().cloned().collect();
    let (mut batch, mut count, mut last) = (Vec::new(), 0, Instant::now());
    while let Some(dir) = todo.pop_front() {
        let Ok(rd) = std::fs::read_dir(&dir) else {
            continue;
        };
        let here = model::same_path(&dir, home);
        for e in rd.flatten() {
            if stop.stopped() {
                return false;
            }
            let Some(f) = found(&e) else { continue };
            if f.system || (f.hidden && !hidden) {
                continue;
            }
            if f.entry.is_dir() && !f.link && !is_windows(&f.entry.path) {
                todo.push_back(f.entry.path.clone());
            }
            if !here && model::matches(&f.entry.name, query) {
                batch.push(f.entry);
                count += 1;
                if count == MOST {
                    tell(batch);
                    return true;
                }
            }
        }
        if last.elapsed() > PACE && !batch.is_empty() {
            tell(std::mem::take(&mut batch));
            last = Instant::now();
        }
    }
    if !batch.is_empty() {
        tell(batch);
    }
    false
}

/// What each folder takes, everything inside included.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Sizes {
    /// First the folder asked for and then the ones inside.
    pub folders: Vec<(PathBuf, u64)>,
    /// Folders that Windows does not let us read.
    pub unread: usize,
}

/// Adds up a folder. Along the way it tells the sizes of the folders right in it.
pub fn sizes(root: &Path, stop: &Loose, tell: &mut dyn FnMut(Sizes)) -> Option<Sizes> {
    let mut out = Sizes {
        folders: vec![(root.to_path_buf(), 0)],
        unread: 0,
    };
    // Which one holds each, and how deep it is.
    let mut up = vec![(0usize, 0usize)];
    let mut todo = vec![(root.to_path_buf(), 0usize)];
    let mut last = Instant::now();
    while let Some((dir, at)) = todo.pop() {
        let Ok(rd) = std::fs::read_dir(&dir) else {
            out.unread += 1;
            continue;
        };
        let mut sum = 0;
        for e in rd.flatten() {
            if stop.stopped() {
                return None;
            }
            let Some(f) = found(&e).filter(|f| !f.link) else {
                continue;
            };
            if !f.entry.is_dir() {
                sum += if f.away { 0 } else { f.entry.size };
                continue;
            }
            let depth = up[at].1 + 1;
            let mut own = at;
            // Deeper ones only count for the folder that is kept.
            let direct = out.folders[at].0 == dir;
            if depth <= DEPTH && direct {
                own = out.folders.len();
                out.folders.push((f.entry.path.clone(), 0));
                up.push((at, depth));
            }
            todo.push((f.entry.path, own));
        }
        let mut i = at;
        loop {
            out.folders[i].1 += sum;
            if i == 0 {
                break;
            }
            i = up[i].0;
        }
        if last.elapsed() > PACE {
            last = Instant::now();
            let near = out.folders.iter().zip(&up).filter(|x| x.1.1 <= 1);
            tell(Sizes {
                folders: near.map(|x| x.0.clone()).collect(),
                unread: out.unread,
            });
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tree() -> PathBuf {
        static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let n = N.fetch_add(1, Ordering::Relaxed);
        let d = std::env::temp_dir().join(format!("sharkfiles-scan-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("a/b/c/d/e/f")).unwrap();
        std::fs::create_dir_all(d.join("otra")).unwrap();
        std::fs::write(d.join("Clip uno.txt"), [0; 10]).unwrap();
        std::fs::write(d.join("a/clip dos.txt"), [0; 20]).unwrap();
        std::fs::write(d.join("a/b/c/d/e/f/clip hondo.txt"), [0; 300]).unwrap();
        std::fs::write(d.join("otra/nada.txt"), [0; 5]).unwrap();
        d
    }

    #[test]
    fn finds_in_folders_inside() {
        let d = tree();
        let (keep, loose) = leash();
        let mut v = Vec::new();
        let cut = search(
            std::slice::from_ref(&d),
            &d,
            "clip",
            false,
            &loose,
            &mut |b| v.extend(b.into_iter().map(|e| e.name)),
        );
        assert!(!cut);
        assert_eq!(v, ["clip dos.txt", "clip hondo.txt"]);
        drop(keep);
        v.clear();
        search(
            std::slice::from_ref(&d),
            &d,
            "clip",
            false,
            &loose,
            &mut |b| v.extend(b.into_iter().map(|e| e.name)),
        );
        assert!(v.is_empty() && sizes(&d, &loose, &mut |_| {}).is_none());
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn adds_up() {
        let d = tree();
        let (_keep, loose) = leash();
        let s = sizes(&d, &loose, &mut |_| {}).unwrap();
        let of = |p: &str| {
            let p = d.join(p);
            s.folders.iter().find(|f| f.0 == p).map(|f| f.1)
        };
        assert_eq!(s.folders[0], (d.clone(), 335));
        assert_eq!(of("a"), Some(320));
        assert_eq!(of("a/b/c/d"), Some(300));
        assert_eq!(of("a/b/c/d/e"), None);
        assert_eq!(of("otra"), Some(5));
        std::fs::remove_dir_all(d).unwrap();
    }
}
