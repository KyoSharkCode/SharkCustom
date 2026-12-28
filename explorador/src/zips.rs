//! Zip files: what they hold, extracting them and making them.
//!
//! Extracting never writes on the user's files: everything goes first to a hidden
//! folder of ours next to the destination, and Windows' own file operation moves it
//! from there, asking before it replaces anything.

use crate::model::{self, Kind};
use std::fs::File;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use zip::result::ZipError;
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

/// Lines of the quick view.
const LISTED: usize = 400;

#[derive(Debug)]
pub enum Fail {
    Cancelled,
    Password,
    Damaged,
    Empty,
    /// Nothing in it had a path we accept.
    Unsafe,
    NoRoom(u64),
    Io(io::Error),
}

impl From<io::Error> for Fail {
    fn from(e: io::Error) -> Fail {
        match e.kind() {
            // How a file whose contents do not match arrives.
            io::ErrorKind::InvalidData | io::ErrorKind::InvalidInput => Fail::Damaged,
            io::ErrorKind::UnexpectedEof => Fail::Damaged,
            _ => Fail::Io(e),
        }
    }
}

impl From<ZipError> for Fail {
    fn from(e: ZipError) -> Fail {
        match e {
            ZipError::Io(e) => e.into(),
            ZipError::InvalidPassword
            | ZipError::UnsupportedArchive(ZipError::PASSWORD_REQUIRED) => Fail::Password,
            _ => Fail::Damaged,
        }
    }
}

impl Fail {
    pub fn text(&self) -> String {
        match self {
            Fail::Cancelled => "Cancelado".into(),
            Fail::Password => "Este zip tiene contraseña: ábrelo con «Abrir»".into(),
            Fail::Damaged => "Este zip está dañado o es de un tipo que no conozco".into(),
            Fail::Empty => "Este zip está vacío".into(),
            Fail::Unsafe => "No extraje nada: este zip solo trae enlaces o rutas no seguras".into(),
            Fail::NoRoom(n) => format!("No cabe en este disco: ocupa {}", model::size_text(*n)),
            Fail::Io(e) => format!("No se pudo completar: {e}"),
        }
    }
}

/// Told how many bytes are done, and out of how many; false stops the work.
pub type Tick<'a> = &'a mut dyn FnMut(u64, u64) -> bool;

/// A name that Windows accepts and that means nothing special to it.
pub fn clean_name(s: &str) -> String {
    let bad = |c: char| c.is_control() || "<>:\"|?*/\\".contains(c);
    let s: String = s.chars().map(|c| if bad(c) { '_' } else { c }).collect();
    let s = s.trim_end_matches(['.', ' ']);
    let base = s.split('.').next().unwrap_or("").trim_end().to_uppercase();
    let numbered = |p: &str| {
        base.strip_prefix(p)
            .is_some_and(|n| n.chars().count() == 1 && n.chars().all(char::is_numeric))
    };
    let device = ["CON", "PRN", "AUX", "NUL", "CONIN$", "CONOUT$"].contains(&base.as_str());
    if s.is_empty() || device || numbered("COM") || numbered("LPT") {
        return format!("_{s}");
    }
    s.into()
}

/// Where an entry goes, always inside the destination. `None` if it tries to leave it.
pub fn safe_path(name: &str) -> Option<PathBuf> {
    let mut p = PathBuf::new();
    for part in name.split(['/', '\\']) {
        match part {
            "" | "." => {}
            ".." => return None,
            s => p.push(clean_name(s)),
        }
    }
    Some(p)
}

/// The name of an entry. Old programs write it in the system's own encoding.
fn entry_name(raw: &[u8]) -> String {
    match std::str::from_utf8(raw) {
        Ok(s) => s.into(),
        #[cfg(windows)]
        Err(_) => unsafe {
            use windows::Win32::Globalization::*;
            let mut b = vec![0u16; raw.len() * 2];
            let n = MultiByteToWideChar(
                CP_OEMCP,
                MULTI_BYTE_TO_WIDE_CHAR_FLAGS(0),
                raw,
                Some(&mut b),
            );
            String::from_utf16_lossy(&b[..n.max(0) as usize])
        },
        #[cfg(not(windows))]
        Err(_) => String::from_utf8_lossy(raw).into_owned(),
    }
}

/// What macOS adds for itself.
fn is_noise(name: &str) -> bool {
    name.starts_with("__MACOSX/") || name.ends_with("/.DS_Store") || name == ".DS_Store"
}

/// What a zip holds, to read it in the quick view.
pub fn listing(file: &Path) -> Option<String> {
    let mut z = ZipArchive::new(io::BufReader::new(File::open(file).ok()?)).ok()?;
    let (mut lines, mut count, mut size, mut locked) = (Vec::new(), 0, 0u64, false);
    for i in 0..z.len() {
        let e = z.by_index_raw(i).ok()?;
        let name = entry_name(e.name_raw());
        if e.is_dir() || is_noise(&name) {
            continue;
        }
        count += 1;
        size = size.saturating_add(e.size());
        locked |= e.encrypted();
        if count <= LISTED {
            lines.push(format!("{name}  ·  {}", model::size_text(e.size())));
        }
    }
    let mut t = format!(
        "{} · {} al extraer\n",
        model::count_text(count, "archivo", "archivos"),
        model::size_text(size)
    );
    if locked {
        t += "Tiene contraseña: para extraerlo, usa «Abrir».\n";
    }
    t += "\n";
    t += &lines.join("\n");
    if count > LISTED {
        t += &format!("\n… y {} más", count - LISTED);
    }
    Some(t)
}

/// Bytes a zip takes once extracted, as it says itself.
fn full_size<R: Read + io::Seek>(z: &mut ZipArchive<R>) -> Result<u64, Fail> {
    let mut n = 0u64;
    for i in 0..z.len() {
        n = n.saturating_add(z.by_index_raw(i)?.size());
    }
    Ok(n)
}

/// Extracts everything into `into`, a new folder of ours. Returns how many entries
/// were left out: links, and names that lead out of the folder or are repeated.
pub fn unpack(file: &Path, into: &Path, room: u64, tick: Tick) -> Result<usize, Fail> {
    let mut z = ZipArchive::new(io::BufReader::new(File::open(file)?))?;
    let total = full_size(&mut z)?;
    if total > room {
        return Err(Fail::NoRoom(total));
    }
    let mark = origin_mark(file);
    let (mut done, mut skipped) = (0u64, 0);
    let mut buffer = vec![0u8; 256 << 10];
    for i in 0..z.len() {
        let (name, dir, link) = {
            let e = z.by_index_raw(i)?;
            (entry_name(e.name_raw()), e.is_dir(), e.is_symlink())
        };
        if is_noise(&name) {
            continue;
        }
        let Some(to) = safe_path(&name).filter(|_| !link) else {
            skipped += 1;
            continue;
        };
        if to.as_os_str().is_empty() {
            continue;
        }
        let to = into.join(to);
        let folder = if dir { Some(to.as_path()) } else { to.parent() };
        if let Some(d) = folder {
            match std::fs::create_dir_all(d) {
                // A file has that name already.
                Err(e)
                    if matches!(
                        e.kind(),
                        io::ErrorKind::AlreadyExists | io::ErrorKind::NotADirectory
                    ) =>
                {
                    skipped += 1;
                    continue;
                }
                r => r?,
            }
        }
        if dir {
            continue;
        }
        let mut e = z.by_index(i)?;
        let mut out = match File::options().write(true).create_new(true).open(&to) {
            Err(_) if to.exists() => {
                skipped += 1;
                continue;
            }
            r => r?,
        };
        // A zip that lies about its sizes could fill the disk.
        let mut left = e.size();
        loop {
            let n = e.read(&mut buffer)?;
            if n == 0 {
                break;
            }
            left = left.checked_sub(n as u64).ok_or(Fail::Damaged)?;
            out.write_all(&buffer[..n])?;
            done += n as u64;
            if !tick(done, total) {
                return Err(Fail::Cancelled);
            }
        }
        // Before the date, which this would change.
        if let Some(m) = &mark {
            let _ = std::fs::write(stream(&to), m);
        }
        if let Some(t) = e.last_modified() {
            set_time(&out, t);
        }
    }
    Ok(skipped)
}

/// The note Windows leaves on downloaded files, which makes it warn before running
/// them. What comes out of a downloaded zip carries it too.
fn origin_mark(file: &Path) -> Option<Vec<u8>> {
    cfg!(windows).then(|| std::fs::read(stream(file)).ok())?
}

fn stream(file: &Path) -> PathBuf {
    let mut s = file.as_os_str().to_owned();
    s.push(":Zone.Identifier");
    s.into()
}

/// A path, its name in the zip and its size; folders have none.
type Found = (PathBuf, String, Option<u64>);

/// Every file and folder under `items`, and how many links were left out.
fn walk(items: &[PathBuf]) -> io::Result<(Vec<Found>, usize)> {
    let (mut found, mut links) = (Vec::new(), 0);
    let mut todo: Vec<(PathBuf, String)> = items
        .iter()
        .rev()
        .filter_map(|p| Some((p.clone(), p.file_name()?.to_string_lossy().into_owned())))
        .collect();
    while let Some((p, name)) = todo.pop() {
        let m = std::fs::symlink_metadata(&p)?;
        if m.is_symlink() {
            links += 1;
        } else if m.is_dir() {
            let mut inside = std::fs::read_dir(&p)?.collect::<io::Result<Vec<_>>>()?;
            // Backwards: the last one added is the first one written.
            inside.sort_by_key(|e| std::cmp::Reverse(e.file_name()));
            for e in inside {
                let inner = format!("{name}/{}", e.file_name().to_string_lossy());
                todo.push((e.path(), inner));
            }
            found.push((p, name, None));
        } else {
            found.push((p, name, Some(m.len())));
        }
    }
    Ok((found, links))
}

/// Writes `items` in a zip. Returns how many links were left out.
pub fn pack(items: &[PathBuf], out: &File, tick: Tick) -> Result<usize, Fail> {
    let (found, links) = walk(items)?;
    let total = found.iter().filter_map(|f| f.2).sum();
    let mut z = ZipWriter::new(io::BufWriter::new(out));
    let mut done = 0u64;
    let mut buffer = vec![0u8; 256 << 10];
    for (path, name, size) in found {
        let mut o = SimpleFileOptions::default();
        if let Some(t) = file_time(&path) {
            o = o.last_modified_time(t);
        }
        let Some(size) = size else {
            z.add_directory(name, o)?;
            continue;
        };
        // Videos and pictures are compressed already: squeezing them again only takes time.
        let squeezed = matches!(
            model::kind_of(&name),
            Kind::Video | Kind::Audio | Kind::Image | Kind::Archive
        ) && !name.to_lowercase().ends_with(".bmp")
            && !name.to_lowercase().ends_with(".wav");
        o = o
            .compression_method(if squeezed {
                CompressionMethod::Stored
            } else {
                CompressionMethod::Deflated
            })
            .large_file(size >= u32::MAX as u64 / 2);
        let mut f = File::open(&path)?;
        z.start_file(name, o)?;
        loop {
            let n = f.read(&mut buffer)?;
            if n == 0 {
                break;
            }
            z.write_all(&buffer[..n])?;
            done += n as u64;
            if !tick(done, total) {
                return Err(Fail::Cancelled);
            }
        }
    }
    z.finish()?.flush()?;
    Ok(links)
}

/// Creates "Nombre.zip", or "Nombre (2).zip"... next to what goes in it.
pub fn new_zip(dir: &Path, name: &str) -> io::Result<(PathBuf, File)> {
    for n in 1..1000 {
        let p = dir.join(if n == 1 {
            format!("{name}.zip")
        } else {
            format!("{name} ({n}).zip")
        });
        match File::options().write(true).create_new(true).open(&p) {
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
            r => return r.map(|f| (p, f)),
        }
    }
    Err(io::ErrorKind::AlreadyExists.into())
}

#[cfg(not(windows))]
fn set_time(_: &File, _: zip::DateTime) {}

#[cfg(not(windows))]
fn file_time(_: &Path) -> Option<zip::DateTime> {
    None
}

#[cfg(windows)]
pub use win::*;

#[cfg(windows)]
mod win {
    use super::*;
    use crate::ops::{self, Op};
    use crate::worker::{Done, Mail};
    use std::os::windows::fs::MetadataExt;
    use std::os::windows::io::AsRawHandle;
    use std::time::{Duration, Instant};
    use windows::Win32::Foundation::{FILETIME, HANDLE, HWND, SYSTEMTIME};
    use windows::Win32::Storage::FileSystem::*;
    use windows::Win32::System::Com::*;
    use windows::Win32::System::Time::*;
    use windows::Win32::UI::Shell::*;
    use windows::core::{GUID, HSTRING, IUnknown, w};

    /// Zips keep local time.
    pub(super) fn set_time(f: &File, t: zip::DateTime) {
        let local = SYSTEMTIME {
            wYear: t.year(),
            wMonth: t.month() as u16,
            wDay: t.day() as u16,
            wHour: t.hour() as u16,
            wMinute: t.minute() as u16,
            wSecond: t.second() as u16,
            ..Default::default()
        };
        let (mut utc, mut ft) = (SYSTEMTIME::default(), FILETIME::default());
        unsafe {
            if TzSpecificLocalTimeToSystemTime(None, &local, &mut utc).is_ok()
                && SystemTimeToFileTime(&utc, &mut ft).is_ok()
            {
                let _ = SetFileTime(HANDLE(f.as_raw_handle()), None, None, Some(&ft));
            }
        }
    }

    pub(super) fn file_time(p: &Path) -> Option<zip::DateTime> {
        let t = std::fs::metadata(p).ok()?.last_write_time();
        let ft = FILETIME {
            dwLowDateTime: t as u32,
            dwHighDateTime: (t >> 32) as u32,
        };
        let (mut utc, mut l) = (SYSTEMTIME::default(), SYSTEMTIME::default());
        unsafe {
            FileTimeToSystemTime(&ft, &mut utc).ok()?;
            SystemTimeToTzSpecificLocalTime(None, &utc, &mut l).ok()?;
        }
        zip::DateTime::from_date_and_time(
            l.wYear,
            l.wMonth as u8,
            l.wDay as u8,
            l.wHour as u8,
            l.wMinute as u8,
            l.wSecond as u8,
        )
        .ok()
    }

    #[derive(Clone, Debug)]
    pub enum Job {
        /// Each zip next to itself, in a folder with its name or not.
        Extract { zips: Vec<PathBuf>, folder: bool },
        Pack {
            items: Vec<PathBuf>,
            dir: PathBuf,
            name: String,
        },
    }

    pub struct Finished {
        pub job: Job,
        /// Something of what was made, to select it.
        pub made: Option<PathBuf>,
        pub skipped: usize,
        pub cancelled: bool,
        pub error: Option<Fail>,
    }

    /// CLSID_ProgressDialog, which the crate does not bring.
    const PROGRESS: GUID = GUID::from_u128(0xf8383852_fcd3_11d1_a6b9_006097df5bd4);

    /// Windows' own progress window; it only shows if the work takes a while.
    struct Progress {
        dialog: Option<IProgressDialog>,
        last: Instant,
    }

    impl Progress {
        fn new(owner: Option<HWND>, extract: bool) -> Progress {
            let dialog = owner.and_then(|h| unsafe {
                let d: IProgressDialog =
                    CoCreateInstance(&PROGRESS, None, CLSCTX_INPROC_SERVER).ok()?;
                let title = if extract {
                    w!("Extrayendo")
                } else {
                    w!("Comprimiendo")
                };
                d.SetTitle(title).ok()?;
                d.StartProgressDialog(Some(h), None::<&IUnknown>, PROGDLG_AUTOTIME, None)
                    .ok()?;
                Some(d)
            });
            Progress {
                dialog,
                last: Instant::now(),
            }
        }

        fn tick(&mut self, done: u64, total: u64) -> bool {
            let Some(d) = &self.dialog else { return true };
            if self.last.elapsed() < Duration::from_millis(100) {
                return true;
            }
            self.last = Instant::now();
            unsafe {
                let _ = d.SetProgress64(done, total.max(1));
                !d.HasUserCancelled().as_bool()
            }
        }
    }

    impl Drop for Progress {
        fn drop(&mut self) {
            if let Some(d) = &self.dialog {
                unsafe {
                    let _ = d.StopProgressDialog();
                }
            }
        }
    }

    /// Our hidden folder; it goes away with whatever was not moved out of it.
    struct Staging(PathBuf);

    impl Staging {
        fn new(dest: &Path) -> io::Result<Staging> {
            let t = std::time::UNIX_EPOCH.elapsed().map_or(0, |d| d.as_nanos());
            let p = dest.join(format!(".sharkfiles-{}-{t}", std::process::id()));
            std::fs::create_dir(&p)?;
            unsafe {
                let _ = SetFileAttributesW(&HSTRING::from(p.as_path()), FILE_ATTRIBUTE_HIDDEN);
            }
            Ok(Staging(p))
        }
    }

    impl Drop for Staging {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn room(dir: &Path) -> u64 {
        let mut free = 0;
        let ok = unsafe { GetDiskFreeSpaceExW(&HSTRING::from(dir), Some(&mut free), None, None) };
        if ok.is_ok() { free } else { u64::MAX }
    }

    /// Returns something of what came out, what was left out and whether it was cancelled.
    fn extract(
        owner: Option<HWND>,
        file: &Path,
        folder: bool,
    ) -> Result<(Option<PathBuf>, usize, bool), Fail> {
        let dest = file.parent().ok_or(Fail::Damaged)?;
        let stem = file.file_stem().unwrap_or_default().to_string_lossy();
        let stem = clean_name(&stem);
        let staging = Staging::new(dest)?;
        let inner = if folder {
            staging.0.join(&stem)
        } else {
            staging.0.clone()
        };
        if folder {
            std::fs::create_dir(&inner)?;
        }
        let skipped = {
            let mut p = Progress::new(owner, true);
            unpack(file, &inner, room(dest), &mut |a, b| p.tick(a, b))?
        };
        let mut tops = Vec::new();
        for e in std::fs::read_dir(&inner)? {
            tops.push(e?.path());
        }
        if tops.is_empty() {
            return Err(if skipped == 0 {
                Fail::Empty
            } else {
                Fail::Unsafe
            });
        }
        if folder {
            // A zip with just a folder of its own name does not need another one.
            let same = |p: &PathBuf| p.is_dir() && p.ends_with(&stem);
            if !(tops.len() == 1 && same(&tops[0])) {
                tops = vec![inner];
            }
        }
        let made = tops[0].file_name().map(|n| dest.join(n));
        let op = Op::Move(tops, dest.to_path_buf());
        let cancelled = match ops::run(owner, &op, owner.is_none()) {
            Ok(c) => c,
            Err(e) if ops::was_cancelled(&e) => true,
            Err(e) => return Err(Fail::Io(io::Error::other(e.message()))),
        };
        Ok((made, skipped, cancelled))
    }

    fn make(
        owner: Option<HWND>,
        items: &[PathBuf],
        dir: &Path,
        name: &str,
    ) -> Result<(PathBuf, usize), Fail> {
        let (path, file) = new_zip(dir, name)?;
        let r = {
            let mut p = Progress::new(owner, false);
            pack(items, &file, &mut |a, b| p.tick(a, b))
        };
        drop(file);
        if r.is_err() {
            // Half a zip, which we have just created.
            let _ = std::fs::remove_file(&path);
        }
        r.map(|n| (path, n))
    }

    /// Without an owner, it shows no windows (tests).
    pub fn run(owner: Option<HWND>, job: Job) -> Finished {
        let (mut made, mut skipped, mut cancelled, mut error) = (None, 0, false, None);
        match &job {
            Job::Extract { zips, folder } => {
                for z in zips {
                    match extract(owner, z, *folder) {
                        Ok((m, s, c)) => {
                            made = made.or(m);
                            skipped += s;
                            cancelled |= c;
                        }
                        Err(e) => error = Some(e),
                    }
                    if cancelled || error.is_some() {
                        break;
                    }
                }
            }
            Job::Pack { items, dir, name } => match make(owner, items, dir, name) {
                Ok((p, s)) => (made, skipped) = (Some(p), s),
                Err(e) => error = Some(e),
            },
        }
        if matches!(error, Some(Fail::Cancelled)) {
            (cancelled, error) = (true, None);
        }
        Finished {
            job,
            made,
            skipped,
            cancelled,
            error,
        }
    }

    pub fn run_async(mail: &Mail, job: Job) {
        let mail = mail.clone();
        std::thread::spawn(move || {
            let r = unsafe {
                let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
                let r = run(Some(mail.hwnd()), job);
                CoUninitialize();
                r
            };
            mail.send(Done::Zip(r));
        });
    }
}

#[cfg(windows)]
use win::{file_time, set_time};

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("sharkfiles-zip-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn write_zip(p: &Path, entries: &[(&str, &[u8])]) {
        let mut z = ZipWriter::new(File::create(p).unwrap());
        for (n, b) in entries {
            z.start_file(*n, SimpleFileOptions::default()).unwrap();
            z.write_all(b).unwrap();
        }
        z.finish().unwrap();
    }

    #[test]
    fn names_stay_inside() {
        let ok = |s: &str| safe_path(s).map(|p| p.to_string_lossy().replace('\\', "/"));
        assert_eq!(ok("fotos/a.png").as_deref(), Some("fotos/a.png"));
        assert_eq!(ok("../fuera.txt"), None);
        assert_eq!(ok("a/..\\..\\fuera.txt"), None);
        assert_eq!(ok("/etc/x").as_deref(), Some("etc/x"));
        assert_eq!(
            ok("C:\\Windows\\x.dll").as_deref(),
            Some("C_/Windows/x.dll")
        );
        assert_eq!(ok("a.txt:oculto").as_deref(), Some("a.txt_oculto"));
        assert_eq!(ok("nul.txt").as_deref(), Some("_nul.txt"));
        assert_eq!(ok("com1").as_deref(), Some("_com1"));
        assert_eq!(ok("comida").as_deref(), Some("comida"));
        assert_eq!(ok("punto. ").as_deref(), Some("punto"));
        assert_eq!(ok("... ").as_deref(), Some("_"));
    }

    #[test]
    fn there_and_back() {
        let d = folder("ida");
        std::fs::create_dir_all(d.join("Año/vacía")).unwrap();
        std::fs::write(d.join("Año/guion.txt"), "hola ".repeat(5000)).unwrap();
        std::fs::write(d.join("foto.png"), [7u8; 900]).unwrap();
        let (p, f) = new_zip(&d, "Todo").unwrap();
        pack(&[d.join("Año"), d.join("foto.png")], &f, &mut |_, _| true).unwrap();
        assert_eq!(new_zip(&d, "Todo").unwrap().0, d.join("Todo (2).zip"));
        let out = d.join("fuera");
        std::fs::create_dir(&out).unwrap();
        assert_eq!(unpack(&p, &out, u64::MAX, &mut |_, _| true).unwrap(), 0);
        assert_eq!(std::fs::read(out.join("foto.png")).unwrap(), [7u8; 900]);
        assert_eq!(
            std::fs::read(out.join("Año/guion.txt")).unwrap().len(),
            25000
        );
        assert!(out.join("Año/vacía").is_dir());
        let l = listing(&p).unwrap();
        assert!(
            l.starts_with("2 archivos") && l.contains("Año/guion.txt"),
            "{l}"
        );
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn odd_zips() {
        let d = folder("raros");
        let (p, out) = (d.join("malo.zip"), d.join("dentro/salida"));
        std::fs::create_dir_all(&out).unwrap();
        write_zip(
            &p,
            &[
                ("../../fuera.txt", b"x"),
                ("bien.txt", b"si"),
                ("BIEN.TXT/x", b"y"),
            ],
        );
        let n = unpack(&p, &out, u64::MAX, &mut |_, _| true).unwrap();
        // Only Windows takes the last two for the same name.
        assert_eq!(n, if cfg!(windows) { 2 } else { 1 });
        assert!(!d.join("fuera.txt").exists() && out.join("bien.txt").exists());

        let r = unpack(&p, &out, 1, &mut |_, _| true);
        assert!(matches!(r, Err(Fail::NoRoom(_))));
        std::fs::write(&p, vec![1u8; 4000]).unwrap();
        let r = unpack(&p, &out, u64::MAX, &mut |_, _| true);
        assert!(matches!(r, Err(Fail::Damaged)), "{r:?}");
        assert!(listing(&p).is_none());

        // One changed byte in the contents.
        write_zip(&p, &[("a.txt", &[b'a'; 3000])]);
        let mut b = std::fs::read(&p).unwrap();
        b[40] ^= 0x55;
        std::fs::write(&p, b).unwrap();
        let r = unpack(&p, &out, u64::MAX, &mut |_, _| true);
        assert!(matches!(r, Err(Fail::Damaged)), "{r:?}");
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn stops_when_told() {
        let d = folder("alto");
        write_zip(&d.join("a.zip"), &[("a.txt", b"hola")]);
        let out = d.join("salida");
        std::fs::create_dir(&out).unwrap();
        let r = unpack(&d.join("a.zip"), &out, u64::MAX, &mut |_, _| false);
        assert!(matches!(r, Err(Fail::Cancelled)));
        std::fs::remove_dir_all(d).unwrap();
    }
}
