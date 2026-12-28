//! Reads the text of a screen area, a picture or a PDF with Windows' own OCR
//! (Windows.Media.Ocr): on this PC, without internet. Runs on a thread of its own and
//! posts the result to the main window. PDF pages are drawn by Windows.Data.Pdf.
//!
//! Japanese needs Windows' Japanese language (its OCR part) installed.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use windows::Data::Pdf::{PdfDocument, PdfPageRenderOptions};
use windows::Globalization::Language;
use windows::Graphics::Imaging::{BitmapDecoder, BitmapPixelFormat, SoftwareBitmap};
use windows::Media::Ocr::OcrEngine;
use windows::Storage::Streams::{DataWriter, IRandomAccessStream, InMemoryRandomAccessStream};
use windows::Storage::{FileAccessMode, StorageFile};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;
use windows::core::{HSTRING, Interface};

/// PDF pages read at most.
const MAX_PAGES: u32 = 60;

pub enum Job {
    /// A screen area: top-down BGRA pixels.
    Pixels { w: u32, h: u32, bgra: Vec<u8> },
    /// A picture or a PDF.
    File(PathBuf),
}

#[derive(Default, Debug)]
pub struct Outcome {
    pub text: String,
    /// Language it was read in ("Japonés", "Español"...).
    pub language: String,
    pub pages: u32,
    pub error: Option<String>,
    /// Windows has no Japanese OCR installed.
    pub no_japanese: bool,
}

pub type Slot = Arc<Mutex<Option<Outcome>>>;

/// lParam of the posted message: the result is in the slot.
pub const DONE: isize = 0;
/// lParam of the posted message: reading page wParam >> 16 of wParam & 0xFFFF.
pub const PROGRESS: isize = 1;

pub fn start(hwnd: HWND, msg: u32, job: Job, slot: Slot) {
    let target = hwnd.0 as isize;
    std::thread::spawn(move || {
        use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        }
        let post = |wp: usize, lp: isize| unsafe {
            let _ = PostMessageW(Some(HWND(target as *mut _)), msg, WPARAM(wp), LPARAM(lp));
        };
        let out = run(job, &|page, total| {
            post((page as usize) << 16 | total as usize, PROGRESS)
        });
        if let Ok(mut g) = slot.lock() {
            *g = Some(out);
        }
        post(0, DONE);
    });
}

fn has_japanese() -> bool {
    Language::CreateLanguage(&HSTRING::from("ja"))
        .and_then(|l| OcrEngine::IsLanguageSupported(&l))
        .unwrap_or(false)
}

struct Engines {
    user: Option<OcrEngine>,
    ja: Option<OcrEngine>,
}

impl Engines {
    fn new() -> Engines {
        let ja = has_japanese()
            .then(|| {
                Language::CreateLanguage(&HSTRING::from("ja"))
                    .and_then(|l| OcrEngine::TryCreateFromLanguage(&l))
                    .ok()
            })
            .flatten();
        Engines {
            user: OcrEngine::TryCreateFromUserProfileLanguages().ok(),
            ja,
        }
    }

    /// Reads with the Japanese engine when the text looks Japanese, else with the
    /// user's languages (which keep Spanish accents).
    fn read(&self, bmp: &SoftwareBitmap) -> Option<(String, String)> {
        let name = |e: &OcrEngine| {
            e.RecognizerLanguage()
                .and_then(|l| l.DisplayName())
                .map(|s| s.to_string())
                .unwrap_or_default()
        };
        let text = |e: &OcrEngine| -> Option<String> {
            let r = e.RecognizeAsync(bmp).ok()?.get().ok()?;
            let lines = r.Lines().ok()?;
            let mut out = Vec::new();
            for l in lines {
                out.push(l.Text().ok()?.to_string());
            }
            Some(out.join("\n"))
        };
        if let Some(ja) = &self.ja
            && let Some(t) = text(ja)
            && looks_japanese(&t)
        {
            return Some((japanese_spacing(&t), name(ja)));
        }
        let e = self.user.as_ref().or(self.ja.as_ref())?;
        Some((text(e)?, name(e)))
    }
}

fn is_cjk(c: char) -> bool {
    matches!(c as u32, 0x3040..=0x30FF | 0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0xFF66..=0xFF9F)
}

fn looks_japanese(t: &str) -> bool {
    let all = t.chars().filter(|c| !c.is_whitespace()).count();
    let cjk = t.chars().filter(|&c| is_cjk(c)).count();
    cjk >= 2 && cjk * 10 >= all * 3
}

/// Windows' Japanese OCR puts a space between every character.
fn japanese_spacing(t: &str) -> String {
    t.lines()
        .map(|l| {
            let chars: Vec<char> = l.chars().collect();
            let mut out = String::new();
            for (i, &c) in chars.iter().enumerate() {
                if c == ' ' {
                    let prev = i.checked_sub(1).map(|j| chars[j]);
                    let next = chars.get(i + 1).copied();
                    if prev.is_some_and(is_cjk) || next.is_some_and(is_cjk) {
                        continue;
                    }
                }
                out.push(c);
            }
            out
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn run(job: Job, progress: &dyn Fn(u32, u32)) -> Outcome {
    let engines = Engines::new();
    let mut out = Outcome {
        no_japanese: engines.ja.is_none(),
        ..Default::default()
    };
    if engines.user.is_none() && engines.ja.is_none() {
        out.error = Some("Windows no tiene lector de texto para tus idiomas".into());
        return out;
    }
    let res = match job {
        Job::Pixels { w, h, bgra } => pixels_bitmap(w, h, &bgra).map(|b| vec![b]),
        Job::File(path) => file_bitmaps(&path, progress),
    };
    let bitmaps = match res {
        Ok(b) => b,
        Err(e) => {
            out.error = Some(e);
            return out;
        }
    };
    let mut parts = Vec::new();
    for b in &bitmaps {
        if let Some((t, lang)) = engines.read(b) {
            if !t.trim().is_empty() {
                parts.push(t);
            }
            if out.language.is_empty() {
                out.language = lang;
            }
        }
    }
    out.pages = bitmaps.len() as u32;
    out.text = parts.join("\n\n");
    out
}

fn pixels_bitmap(w: u32, h: u32, bgra: &[u8]) -> Result<SoftwareBitmap, String> {
    // Small areas read better at twice the size.
    let (w2, h2, data) = if w < 1200 && h < 1200 {
        (w * 2, h * 2, double(w, h, bgra))
    } else {
        (w, h, bgra.to_vec())
    };
    let max = OcrEngine::MaxImageDimension().unwrap_or(10_000);
    if w2 > max || h2 > max {
        return Err("La zona es demasiado grande".into());
    }
    let wr = DataWriter::new().map_err(|e| e.to_string())?;
    wr.WriteBytes(&data).map_err(|e| e.to_string())?;
    let buf = wr.DetachBuffer().map_err(|e| e.to_string())?;
    SoftwareBitmap::CreateCopyFromBuffer(&buf, BitmapPixelFormat::Bgra8, w2 as i32, h2 as i32)
        .map_err(|e| e.to_string())
}

fn double(w: u32, h: u32, src: &[u8]) -> Vec<u8> {
    let (w, h) = (w as usize, h as usize);
    let mut out = vec![0u8; w * h * 16];
    for y in 0..h * 2 {
        for x in 0..w * 2 {
            let s = ((y / 2) * w + x / 2) * 4;
            let d = (y * w * 2 + x) * 4;
            out[d..d + 4].copy_from_slice(&src[s..s + 4]);
        }
    }
    out
}

fn decode(stream: &IRandomAccessStream) -> Result<SoftwareBitmap, String> {
    let e = |e: windows::core::Error| e.to_string();
    let dec = BitmapDecoder::CreateAsync(stream)
        .map_err(e)?
        .get()
        .map_err(e)?;
    let bmp = dec.GetSoftwareBitmapAsync().map_err(e)?.get().map_err(e)?;
    let max = OcrEngine::MaxImageDimension().unwrap_or(10_000) as i32;
    if bmp.PixelWidth().map_err(e)? > max || bmp.PixelHeight().map_err(e)? > max {
        return Err("La imagen es demasiado grande para leerla".into());
    }
    SoftwareBitmap::Convert(&bmp, BitmapPixelFormat::Bgra8).map_err(e)
}

fn file_bitmaps(
    path: &std::path::Path,
    progress: &dyn Fn(u32, u32),
) -> Result<Vec<SoftwareBitmap>, String> {
    let e = |e: windows::core::Error| e.to_string();
    let file = StorageFile::GetFileFromPathAsync(&HSTRING::from(path.as_os_str()))
        .map_err(e)?
        .get()
        .map_err(|_| "No pude abrir el archivo".to_string())?;
    let is_pdf = path
        .extension()
        .is_some_and(|x| x.eq_ignore_ascii_case("pdf"));
    if !is_pdf {
        let stream = file
            .OpenAsync(FileAccessMode::Read)
            .map_err(e)?
            .get()
            .map_err(e)?;
        return decode(&stream)
            .map(|b| vec![b])
            .map_err(|_| "No es una imagen que pueda leer".to_string());
    }
    let doc = PdfDocument::LoadFromFileAsync(&file)
        .map_err(e)?
        .get()
        .map_err(|_| "No pude abrir el PDF (¿tiene contraseña?)".to_string())?;
    let total = doc.PageCount().map_err(e)?.min(MAX_PAGES);
    let mut out = Vec::new();
    for i in 0..total {
        progress(i + 1, total);
        let page = doc.GetPage(i).map_err(e)?;
        let size = page.Size().map_err(e)?;
        // Twice the page's own size reads small print well.
        let opts = PdfPageRenderOptions::new().map_err(e)?;
        let width = ((size.Width * 2.0) as u32).clamp(800, 2600);
        opts.SetDestinationWidth(width).map_err(e)?;
        let mem = InMemoryRandomAccessStream::new().map_err(e)?;
        page.RenderWithOptionsToStreamAsync(&mem, &opts)
            .map_err(e)?
            .get()
            .map_err(e)?;
        mem.Seek(0).map_err(e)?;
        let stream: IRandomAccessStream = mem.cast().map_err(e)?;
        out.push(decode(&stream)?);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn japanese_detection_and_spacing() {
        assert!(looks_japanese("ミ レ イ"));
        assert!(!looks_japanese("Hola Kyo"));
        assert_eq!(japanese_spacing("今 日 も 一 緒"), "今日も一緒");
        assert_eq!(japanese_spacing("Kyo の 本"), "Kyoの本");
    }
}
