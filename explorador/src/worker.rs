//! Background work: reading folders, thumbnails and previews. The window never
//! waits for a disk; results arrive as `Done` values plus a posted message.

use crate::model::{self, Entry, Kind};
use std::path::{Path, PathBuf};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Condvar, Mutex};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::{DeleteObject, HBITMAP, HPALETTE};
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::Storage::FileSystem::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::Threading::{
    CreateEventW, SetEvent, WaitForMultipleObjects, WaitForSingleObject,
};
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_APP};
use windows::core::{HSTRING, Interface, Result};

/// Posted to the window when there is a `Done` to read.
pub const WM_DONE: u32 = WM_APP + 1;

/// Text shown by the quick view; longer files show their start.
const TEXT_MAX: usize = 256 * 1024;

/// A picture as 32-bit BGRA with premultiplied alpha.
pub struct Pixels {
    pub w: u32,
    pub h: u32,
    pub data: Vec<u8>,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ThumbKey {
    pub path: PathBuf,
    pub modified: u64,
    pub px: u32,
}

/// What peeks out of a folder.
#[derive(Default)]
pub struct Peek {
    pub count: usize,
    pub pictures: Vec<Pixels>,
}

pub enum Preview {
    Image { pixels: Pixels, w: u32, h: u32 },
    Text { text: String, cut: bool },
    Thumb(Pixels),
    Nothing,
}

#[derive(Clone, Debug)]
pub struct Drive {
    pub path: PathBuf,
    pub free: u64,
    pub total: u64,
}

pub enum Done {
    List {
        pane: usize,
        seq: u64,
        result: std::io::Result<Vec<Entry>>,
    },
    Changed {
        pane: usize,
        seq: u64,
    },
    Thumb(ThumbKey, Option<Pixels>),
    Peek(ThumbKey, Peek),
    Preview(u64, Preview),
    /// Full-size picture (or an error) to put in the clipboard.
    CopyImage(PathBuf, Option<Pixels>),
    CopyText(Option<String>),
    Drives(Vec<Drive>),
    /// A copy, move, rename or delete ended.
    Op(crate::ops::Outcome),
    /// A zip was extracted or made.
    Zip(crate::zips::Finished),
}

#[derive(Clone)]
pub struct Mail {
    hwnd: isize,
    tx: Sender<Done>,
}

impl Mail {
    pub fn new(hwnd: HWND, tx: Sender<Done>) -> Mail {
        Mail {
            hwnd: hwnd.0 as isize,
            tx,
        }
    }
    pub fn hwnd(&self) -> HWND {
        HWND(self.hwnd as *mut _)
    }
    pub fn send(&self, d: Done) {
        if self.tx.send(d).is_ok() {
            unsafe {
                let _ = PostMessageW(Some(self.hwnd()), WM_DONE, WPARAM(0), LPARAM(0));
            }
        }
    }
}

/// Runs `f` in its own thread with COM ready.
fn spawn(f: impl FnOnce() + Send + 'static) {
    std::thread::spawn(move || unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        f();
        CoUninitialize();
    });
}

pub fn list(dir: &Path, hidden: bool) -> std::io::Result<Vec<Entry>> {
    use std::os::windows::fs::MetadataExt;
    let mut out = Vec::new();
    for e in std::fs::read_dir(dir)?.flatten() {
        let Ok(m) = e.metadata() else { continue };
        let a = m.file_attributes();
        let is = |f: FILE_FLAGS_AND_ATTRIBUTES| a & f.0 != 0;
        if (is(FILE_ATTRIBUTE_HIDDEN) && !hidden)
            || (is(FILE_ATTRIBUTE_HIDDEN) && is(FILE_ATTRIBUTE_SYSTEM))
        {
            continue;
        }
        let name = e.file_name().to_string_lossy().into_owned();
        let dir = is(FILE_ATTRIBUTE_DIRECTORY);
        out.push(Entry {
            kind: if dir {
                Kind::Folder
            } else {
                model::kind_of(&name)
            },
            path: e.path(),
            size: if dir { 0 } else { m.file_size() },
            modified: m.last_write_time(),
            name,
        });
    }
    Ok(out)
}

pub fn list_async(mail: &Mail, pane: usize, seq: u64, dir: PathBuf, hidden: bool) {
    let mail = mail.clone();
    spawn(move || {
        let result = list(&dir, hidden);
        mail.send(Done::List { pane, seq, result });
    });
}

pub fn drives_async(mail: &Mail) {
    let mail = mail.clone();
    spawn(move || {
        let mut v = Vec::new();
        let mask = unsafe { GetLogicalDrives() };
        for i in 0..26u8 {
            if mask & (1 << i) == 0 {
                continue;
            }
            let path = format!("{}:\\", (b'A' + i) as char);
            let (mut free, mut total) = (0u64, 0u64);
            let ok = unsafe {
                GetDiskFreeSpaceExW(
                    &HSTRING::from(&path),
                    Some(&mut free),
                    Some(&mut total),
                    None,
                )
            };
            if ok.is_ok() && total > 0 {
                v.push(Drive {
                    path: path.into(),
                    free,
                    total,
                });
            }
        }
        mail.send(Done::Drives(v));
    });
}

/// Tells the window when a folder changes, until dropped. The thread sleeps in
/// Windows meanwhile: nothing polls.
pub struct Watch(isize);

impl Watch {
    pub fn new(mail: &Mail, pane: usize, seq: u64, dir: &Path) -> Option<Watch> {
        let stop = unsafe { CreateEventW(None, true, false, None) }.ok()?;
        let (raw, mail, dir) = (stop.0 as isize, mail.clone(), HSTRING::from(dir));
        std::thread::spawn(move || unsafe {
            let stop = HANDLE(raw as *mut _);
            let what = FILE_NOTIFY_CHANGE_FILE_NAME
                | FILE_NOTIFY_CHANGE_DIR_NAME
                | FILE_NOTIFY_CHANGE_SIZE
                | FILE_NOTIFY_CHANGE_LAST_WRITE;
            if let Ok(h) = FindFirstChangeNotificationW(&dir, false, what) {
                while WaitForMultipleObjects(&[stop, h], false, u32::MAX) == WAIT_EVENT(1) {
                    // Many changes at once (a big copy) become one refresh.
                    if WaitForSingleObject(stop, 250) == WAIT_OBJECT_0 {
                        break;
                    }
                    mail.send(Done::Changed { pane, seq });
                    if FindNextChangeNotification(h).is_err() {
                        break;
                    }
                }
                let _ = FindCloseChangeNotification(h);
            } else {
                WaitForSingleObject(stop, u32::MAX);
            }
            let _ = CloseHandle(stop);
        });
        Some(Watch(raw))
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        unsafe {
            let _ = SetEvent(HANDLE(self.0 as *mut _));
        }
    }
}

enum Job {
    Thumb(ThumbKey, Kind),
    Peek(ThumbKey),
}

/// Two threads for thumbnails; the last ones asked for go first.
pub struct Pool(Arc<(Mutex<Vec<Job>>, Condvar)>);

impl Pool {
    pub fn new(mail: &Mail) -> Pool {
        let q: Arc<(Mutex<Vec<Job>>, Condvar)> = Default::default();
        for _ in 0..2 {
            let (q, mail) = (q.clone(), mail.clone());
            spawn(move || {
                loop {
                    let job = {
                        let Ok(mut v) = q.0.lock() else { return };
                        loop {
                            if let Some(j) = v.pop() {
                                break j;
                            }
                            v = match q.1.wait(v) {
                                Ok(v) => v,
                                Err(_) => return,
                            };
                        }
                    };
                    match job {
                        Job::Thumb(k, kind) => {
                            let p = thumbnail(&k.path, k.px, kind == Kind::App);
                            mail.send(Done::Thumb(k, p));
                        }
                        Job::Peek(k) => {
                            let p = peek(&k.path, k.px);
                            mail.send(Done::Peek(k, p));
                        }
                    }
                }
            });
        }
        Pool(q)
    }
    pub fn thumb(&self, k: ThumbKey, kind: Kind) {
        self.push(Job::Thumb(k, kind));
    }
    pub fn peek(&self, k: ThumbKey) {
        self.push(Job::Peek(k));
    }
    fn push(&self, j: Job) {
        if let Ok(mut v) = self.0.0.lock() {
            v.push(j);
            self.0.1.notify_one();
        }
    }
    /// Forgets what nobody will look at (another folder was opened).
    pub fn clear(&self) {
        if let Ok(mut v) = self.0.0.lock() {
            v.clear();
        }
    }
}

fn peek(dir: &Path, px: u32) -> Peek {
    use std::os::windows::fs::MetadataExt;
    let mut p = Peek::default();
    let Ok(rd) = std::fs::read_dir(dir) else {
        return p;
    };
    let mut found = Vec::new();
    for e in rd.flatten() {
        let Ok(m) = e.metadata() else { continue };
        let a = m.file_attributes();
        if a & FILE_ATTRIBUTE_HIDDEN.0 != 0 {
            continue;
        }
        p.count += 1;
        // Files that live only in the cloud are not downloaded for this.
        let cloud = a & (FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS.0 | FILE_ATTRIBUTE_OFFLINE.0) != 0;
        let kind = model::kind_of(&e.file_name().to_string_lossy());
        if found.len() < 6 && !cloud && m.is_file() && matches!(kind, Kind::Image | Kind::Video) {
            found.push(e.path());
        }
    }
    p.pictures = found
        .iter()
        .filter_map(|f| thumbnail(f, px, false))
        .take(2)
        .collect();
    p
}

/// The thumbnail Windows has (or makes) for a file; apps give their icon.
pub fn thumbnail(path: &Path, px: u32, icon: bool) -> Option<Pixels> {
    unsafe {
        let f: IShellItemImageFactory =
            SHCreateItemFromParsingName(&HSTRING::from(path), None).ok()?;
        let flags = if icon {
            SIIGBF_ICONONLY
        } else {
            SIIGBF_THUMBNAILONLY
        };
        let hbm = f
            .GetImage(
                SIZE {
                    cx: px as i32,
                    cy: px as i32,
                },
                flags | SIIGBF_BIGGERSIZEOK,
            )
            .ok()?;
        let r = from_hbitmap(hbm);
        let _ = DeleteObject(hbm.into());
        r.ok()
    }
}

fn wic() -> Result<IWICImagingFactory> {
    unsafe { CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER) }
}

fn pixels(src: &IWICBitmapSource, format: *const windows::core::GUID) -> Result<Pixels> {
    unsafe {
        let conv = wic()?.CreateFormatConverter()?;
        conv.Initialize(
            src,
            format,
            WICBitmapDitherTypeNone,
            None,
            0.0,
            WICBitmapPaletteTypeMedianCut,
        )?;
        let (mut w, mut h) = (0, 0);
        conv.GetSize(&mut w, &mut h)?;
        let len = w as usize * h as usize * 4;
        if len == 0 || len > 1 << 30 {
            return Err(E_OUTOFMEMORY.into());
        }
        let mut data = vec![0u8; len];
        conv.CopyPixels(std::ptr::null(), w * 4, &mut data)?;
        Ok(Pixels { w, h, data })
    }
}

fn from_hbitmap(h: HBITMAP) -> Result<Pixels> {
    unsafe {
        let b = wic()?.CreateBitmapFromHBITMAP(
            h,
            HPALETTE::default(),
            WICBitmapUsePremultipliedAlpha,
        )?;
        let mut p = pixels(&b.cast()?, &GUID_WICPixelFormat32bppPBGRA)?;
        // Some thumbnails come with the alpha channel empty: they are opaque.
        if p.data.iter().skip(3).step_by(4).all(|&a| a == 0) {
            p.data.iter_mut().skip(3).step_by(4).for_each(|a| *a = 255);
        }
        Ok(p)
    }
}

/// Decodes a picture, turned the way the camera says. `max` limits its longest
/// side (0 = full size). Also returns the original size.
pub fn decode(path: &Path, max: u32, premultiplied: bool) -> Result<(Pixels, u32, u32)> {
    unsafe {
        let f = wic()?;
        let dec = f.CreateDecoderFromFilename(
            &HSTRING::from(path),
            None,
            GENERIC_READ,
            WICDecodeMetadataCacheOnDemand,
        )?;
        let frame = dec.GetFrame(0)?;
        let (mut w, mut h) = (0u32, 0u32);
        frame.GetSize(&mut w, &mut h)?;
        let turn = match orientation(&frame) {
            2 => WICBitmapTransformFlipHorizontal,
            3 => WICBitmapTransformRotate180,
            4 => WICBitmapTransformFlipVertical,
            5 => WICBitmapTransformOptions(
                WICBitmapTransformRotate90.0 | WICBitmapTransformFlipHorizontal.0,
            ),
            6 => WICBitmapTransformRotate90,
            7 => WICBitmapTransformOptions(
                WICBitmapTransformRotate270.0 | WICBitmapTransformFlipHorizontal.0,
            ),
            8 => WICBitmapTransformRotate270,
            _ => WICBitmapTransformRotate0,
        };
        let mut src: IWICBitmapSource = frame.cast()?;
        if max > 0 && w.max(h) > max {
            let k = max as f64 / w.max(h) as f64;
            let s = f.CreateBitmapScaler()?;
            s.Initialize(
                &src,
                ((w as f64 * k) as u32).max(1),
                ((h as f64 * k) as u32).max(1),
                WICBitmapInterpolationModeFant,
            )?;
            src = s.cast()?;
        }
        if turn != WICBitmapTransformRotate0 {
            // The rotator reads its source out of order: give it a decoded copy.
            let copy = f.CreateBitmapFromSource(&src, WICBitmapCacheOnLoad)?;
            let r = f.CreateBitmapFlipRotator()?;
            r.Initialize(&copy, turn)?;
            src = r.cast()?;
            if turn.0 & 1 == 1 {
                std::mem::swap(&mut w, &mut h);
            }
        }
        let format = if premultiplied {
            &GUID_WICPixelFormat32bppPBGRA
        } else {
            &GUID_WICPixelFormat32bppBGRA
        };
        Ok((pixels(&src, format)?, w, h))
    }
}

unsafe fn orientation(frame: &IWICBitmapFrameDecode) -> u16 {
    use windows::Win32::System::Com::StructuredStorage::{PROPVARIANT, PropVariantToUInt16};
    unsafe {
        let Ok(r) = frame.GetMetadataQueryReader() else {
            return 1;
        };
        let mut v = PROPVARIANT::default();
        if r.GetMetadataByName(windows::core::w!("System.Photo.Orientation"), &mut v)
            .is_err()
        {
            return 1;
        }
        PropVariantToUInt16(&v).unwrap_or(1)
    }
}

pub fn preview_async(mail: &Mail, seq: u64, e: Entry, max: u32) {
    let mail = mail.clone();
    spawn(move || mail.send(Done::Preview(seq, preview(&e, max))));
}

pub fn preview(e: &Entry, max: u32) -> Preview {
    if e.kind == Kind::Image
        && let Ok((pixels, w, h)) = decode(&e.path, max, true)
    {
        return Preview::Image { pixels, w, h };
    }
    if matches!(e.kind, Kind::Text | Kind::Other)
        && let Some((text, cut)) = read_text(&e.path, TEXT_MAX)
    {
        return Preview::Text { text, cut };
    }
    if model::is_zip(&e.name)
        && let Some(text) = crate::zips::listing(&e.path)
    {
        return Preview::Text { text, cut: false };
    }
    match thumbnail(&e.path, max.min(1024), e.kind == Kind::App) {
        Some(p) => Preview::Thumb(p),
        None => Preview::Nothing,
    }
}

fn read_text(path: &Path, max: usize) -> Option<(String, bool)> {
    use std::io::Read;
    let mut b = Vec::new();
    std::fs::File::open(path)
        .ok()?
        .take(max as u64 + 1)
        .read_to_end(&mut b)
        .ok()?;
    let cut = b.len() > max;
    b.truncate(max);
    model::decode_text(&b).map(|t| (t, cut))
}

pub fn copy_image_async(mail: &Mail, path: PathBuf) {
    let mail = mail.clone();
    spawn(move || {
        let p = decode(&path, 0, false).ok().map(|d| d.0);
        mail.send(Done::CopyImage(path, p));
    });
}

/// The whole text of a file, for copying one whose preview was cut.
pub fn copy_text_async(mail: &Mail, path: PathBuf) {
    let mail = mail.clone();
    spawn(move || {
        let t = read_text(&path, 64 << 20).filter(|t| !t.1).map(|t| t.0);
        mail.send(Done::CopyText(t));
    });
}
