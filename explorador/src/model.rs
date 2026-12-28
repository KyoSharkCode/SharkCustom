//! Pure logic of the file manager: kinds of file, sorting, dates, selection,
//! grid layout and safety checks. No Windows calls, so it is tested anywhere.

use std::cmp::Ordering;
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Folder,
    Image,
    Video,
    Audio,
    Text,
    Pdf,
    Archive,
    App,
    Other,
}

impl Kind {
    pub fn label(self) -> &'static str {
        match self {
            Kind::Folder => "Carpeta",
            Kind::Image => "Imagen",
            Kind::Video => "Video",
            Kind::Audio => "Audio",
            Kind::Text => "Texto",
            Kind::Pdf => "PDF",
            Kind::Archive => "Comprimido",
            Kind::App => "Aplicación",
            Kind::Other => "Archivo",
        }
    }

    pub fn plural(self) -> &'static str {
        match self {
            Kind::Folder => "Carpetas",
            Kind::Image => "Imágenes",
            Kind::Video => "Videos",
            Kind::Audio => "Audio",
            Kind::Text => "Textos",
            Kind::Pdf => "PDF",
            Kind::Archive => "Comprimidos",
            Kind::App => "Aplicaciones",
            Kind::Other => "Otros archivos",
        }
    }

    /// Whether the quick view can play it.
    pub fn plays(self) -> bool {
        matches!(self, Kind::Video | Kind::Audio)
    }
}

/// The kind of file the app itself extracts.
pub fn is_zip(name: &str) -> bool {
    extension(name) == "zip"
}

pub fn extension(name: &str) -> String {
    match name.rfind('.') {
        Some(i) if i > 0 => name[i + 1..].to_lowercase(),
        _ => String::new(),
    }
}

pub fn kind_of(name: &str) -> Kind {
    match extension(name).as_str() {
        "png" | "jpg" | "jpeg" | "jfif" | "webp" | "gif" | "bmp" | "tif" | "tiff" | "ico"
        | "heic" | "avif" => Kind::Image,
        "mp4" | "mov" | "mkv" | "webm" | "avi" | "m4v" | "wmv" | "flv" | "ts" => Kind::Video,
        "mp3" | "wav" | "flac" | "ogg" | "m4a" | "aac" | "opus" | "wma" => Kind::Audio,
        "txt" | "md" | "log" | "srt" | "vtt" | "ass" | "csv" | "json" | "toml" | "yaml" | "yml"
        | "ini" | "cfg" | "xml" | "html" | "htm" | "css" | "js" | "jsx" | "tsx" | "py" | "rs"
        | "cs" | "cpp" | "c" | "h" | "hpp" | "java" | "gd" | "sh" | "bat" | "ps1" | "sql"
        | "reg" | "gitignore" => Kind::Text,
        "pdf" => Kind::Pdf,
        "zip" | "7z" | "rar" | "tar" | "gz" | "xz" | "zst" => Kind::Archive,
        "exe" | "msi" | "lnk" | "url" => Kind::App,
        _ => Kind::Other,
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub name: String,
    pub path: PathBuf,
    pub kind: Kind,
    pub size: u64,
    /// Last write as a Windows FILETIME (100 ns since 1601, UTC); 0 if unknown.
    pub modified: u64,
}

impl Entry {
    pub fn is_dir(&self) -> bool {
        self.kind == Kind::Folder
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Sort {
    #[default]
    Name,
    Date,
    Size,
    Kind,
}

impl Sort {
    /// For the buttons, the menu and the settings file.
    pub const ALL: [(Sort, &str, &str); 4] = [
        (Sort::Name, "Nombre", "nombre"),
        (Sort::Date, "Fecha", "fecha"),
        (Sort::Size, "Tamaño", "tamano"),
        (Sort::Kind, "Tipo", "tipo"),
    ];

    pub fn label(self) -> &'static str {
        Self::ALL.iter().find(|s| s.0 == self).map_or("", |s| s.1)
    }

    pub fn id(self) -> &'static str {
        Self::ALL.iter().find(|s| s.0 == self).map_or("", |s| s.2)
    }

    pub fn from_id(id: &str) -> Sort {
        Self::ALL
            .iter()
            .find(|s| s.2 == id)
            .map_or(Sort::Name, |s| s.0)
    }

    /// Down when it goes from more to less: newest or biggest first.
    pub fn arrow(self, reverse: bool) -> &'static str {
        if matches!(self, Sort::Date | Sort::Size) == reverse {
            "↑"
        } else {
            "↓"
        }
    }

    /// The order in words.
    pub fn order_text(self, reverse: bool) -> &'static str {
        match (self, reverse) {
            (Sort::Name, false) => "Por nombre: de la A a la Z",
            (Sort::Name, true) => "Por nombre: de la Z a la A",
            (Sort::Date, false) => "Por fecha: lo más nuevo primero",
            (Sort::Date, true) => "Por fecha: lo más antiguo primero",
            (Sort::Size, false) => "Por tamaño: lo más grande primero",
            (Sort::Size, true) => "Por tamaño: lo más pequeño primero",
            (Sort::Kind, _) => "Por tipo de archivo",
        }
    }
}

/// Lower case without accents, for searching and sorting.
pub fn fold(s: &str) -> String {
    s.chars()
        .flat_map(char::to_lowercase)
        .map(|c| match c {
            'á' | 'à' | 'ä' | 'â' | 'ã' => 'a',
            'é' | 'è' | 'ë' | 'ê' => 'e',
            'í' | 'ì' | 'ï' | 'î' => 'i',
            'ó' | 'ò' | 'ö' | 'ô' | 'õ' => 'o',
            'ú' | 'ù' | 'ü' | 'û' => 'u',
            c => c,
        })
        .collect()
}

/// Compares names the way people expect: "clip 2" before "clip 10".
pub fn natural(a: &str, b: &str) -> Ordering {
    let (x, y): (Vec<char>, Vec<char>) = (fold(a).chars().collect(), fold(b).chars().collect());
    let (mut i, mut j) = (0, 0);
    while i < x.len() && j < y.len() {
        if x[i].is_ascii_digit() && y[j].is_ascii_digit() {
            let run = |v: &[char], mut k: usize| {
                while k < v.len() && v[k] == '0' {
                    k += 1;
                }
                let start = k;
                while k < v.len() && v[k].is_ascii_digit() {
                    k += 1;
                }
                (start, k)
            };
            let ((si, ei), (sj, ej)) = (run(&x, i), run(&y, j));
            let c = (ei - si)
                .cmp(&(ej - sj))
                .then_with(|| x[si..ei].cmp(&y[sj..ej]));
            if c != Ordering::Equal {
                return c;
            }
            (i, j) = (ei, ej);
        } else {
            let c = x[i].cmp(&y[j]);
            if c != Ordering::Equal {
                return c;
            }
            i += 1;
            j += 1;
        }
    }
    (x.len() - i).cmp(&(y.len() - j)).then_with(|| a.cmp(b))
}

/// Folders first, then by `by`; dates and sizes start with the biggest. By date,
/// folders go with the rest, so what was touched last is always on top.
pub fn sort(v: &mut [Entry], by: Sort, reverse: bool) {
    v.sort_by(|a, b| {
        let dirs = match by {
            Sort::Date => Ordering::Equal,
            _ => b.is_dir().cmp(&a.is_dir()),
        };
        dirs.then_with(|| {
            let c = match by {
                Sort::Name => natural(&a.name, &b.name),
                Sort::Date => b.modified.cmp(&a.modified),
                Sort::Size => b.size.cmp(&a.size),
                Sort::Kind => (a.kind as u8).cmp(&(b.kind as u8)),
            };
            let c = if reverse { c.reverse() } else { c };
            c.then_with(|| natural(&a.name, &b.name))
        })
    });
}

pub fn matches(name: &str, query: &str) -> bool {
    let n = fold(name);
    fold(query).split_whitespace().all(|w| n.contains(w))
}

pub fn size_text(bytes: u64) -> String {
    const U: [&str; 5] = ["bytes", "KB", "MB", "GB", "TB"];
    if bytes < 1024 {
        return format!("{bytes} bytes");
    }
    let mut v = bytes as f64;
    let mut u = 0;
    while v >= 1024.0 && u < 4 {
        v /= 1024.0;
        u += 1;
    }
    if v < 10.0 {
        format!("{v:.1} {}", U[u]).replace('.', ",")
    } else {
        format!("{v:.0} {}", U[u])
    }
}

/// "0:07", "12:30" or "1:02:03".
pub fn time_text(seconds: f64) -> String {
    let s = if seconds.is_finite() {
        seconds as u64
    } else {
        0
    };
    let (h, m, s) = (s / 3600, s / 60 % 60, s % 60);
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m}:{s:02}")
    }
}

pub fn count_text(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

/// A date and time already in the user's time zone.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Local {
    pub year: i32,
    pub month: u32,
    pub day: u32,
    pub hour: u32,
    pub minute: u32,
}

/// Days since 1970-01-01 (civil calendar).
fn day_number(d: &Local) -> i64 {
    let y = d.year as i64 - (d.month <= 2) as i64;
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let m = d.month as i64;
    let doy = (153 * (m + if m > 2 { -3 } else { 9 }) + 2) / 5 + d.day as i64 - 1;
    era * 146097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719468
}

/// "hoy, 3:40 p. m.", "ayer, 9:20 p. m.", "22 dic, 8:10 p. m." or "22 dic 2025".
pub fn date_text(d: &Local, now: &Local) -> String {
    const M: [&str; 12] = [
        "ene", "feb", "mar", "abr", "may", "jun", "jul", "ago", "sep", "oct", "nov", "dic",
    ];
    let time = format!(
        "{}:{:02} {}",
        if d.hour.is_multiple_of(12) {
            12
        } else {
            d.hour % 12
        },
        d.minute,
        if d.hour < 12 { "a. m." } else { "p. m." }
    );
    let month = M[(d.month.clamp(1, 12) - 1) as usize];
    match day_number(now) - day_number(d) {
        0 => format!("hoy, {time}"),
        1 => format!("ayer, {time}"),
        _ if d.year == now.year => format!("{} {month}, {time}", d.day),
        _ => format!("{} {month} {}", d.day, d.year),
    }
}

/// The part of the calendar a date is in: "Hoy", "Ayer", "Esta semana"...
/// Weeks start on Monday.
pub fn period(d: Option<&Local>, now: &Local) -> String {
    const M: [&str; 12] = [
        "Enero",
        "Febrero",
        "Marzo",
        "Abril",
        "Mayo",
        "Junio",
        "Julio",
        "Agosto",
        "Septiembre",
        "Octubre",
        "Noviembre",
        "Diciembre",
    ];
    let Some(d) = d else {
        return "Sin fecha".into();
    };
    let (day, today) = (day_number(d), day_number(now));
    // 1970-01-01 was a Thursday.
    let monday = today - (today + 3).rem_euclid(7);
    match today - day {
        ..0 => "Con fecha futura".into(),
        0 => "Hoy".into(),
        1 => "Ayer".into(),
        _ if day >= monday => "Esta semana".into(),
        _ if day >= monday - 7 => "La semana pasada".into(),
        _ if (d.year, d.month) == (now.year, now.month) => "Este mes".into(),
        _ => {
            let m = M[(d.month.clamp(1, 12) - 1) as usize];
            if d.year == now.year {
                m.into()
            } else {
                format!("{m} de {}", d.year)
            }
        }
    }
}

/// Where each run of equal labels starts.
pub fn sections(labels: impl Iterator<Item = String>) -> Vec<(usize, String)> {
    let mut v: Vec<(usize, String)> = Vec::new();
    for (i, l) in labels.enumerate() {
        if v.last().is_none_or(|x| x.1 != l) {
            v.push((i, l));
        }
    }
    v
}

/// Why a name cannot be used for a file, if it cannot.
pub fn name_problem(name: &str) -> Option<&'static str> {
    let t = name.trim();
    if t.is_empty() {
        return Some("El nombre no puede estar vacío");
    }
    if t.chars()
        .any(|c| matches!(c, '\\' | '/' | ':' | '*' | '?' | '"' | '<' | '>' | '|') || c < ' ')
    {
        return Some("Un nombre no puede llevar \\ / : * ? \" < > |");
    }
    if t.ends_with('.') {
        return Some("El nombre no puede terminar en punto");
    }
    let stem = t.split('.').next().unwrap_or("").trim().to_uppercase();
    let reserved = matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || ((stem.starts_with("COM") || stem.starts_with("LPT"))
            && stem.len() == 4
            && stem.as_bytes()[3].is_ascii_digit()
            && stem.as_bytes()[3] != b'0');
    reserved.then_some("Windows se reserva ese nombre")
}

/// How much of a name to select when renaming: all but the extension.
pub fn stem_len(name: &str, dir: bool) -> usize {
    match name.rfind('.') {
        Some(i) if i > 0 && !dir => name[..i].chars().count(),
        _ => name.chars().count(),
    }
}

pub fn same_path(a: &Path, b: &Path) -> bool {
    let n = |p: &Path| {
        p.to_string_lossy()
            .replace('/', "\\")
            .trim_end_matches('\\')
            .to_lowercase()
    };
    n(a) == n(b)
}

/// Whether `inner` is `outer` or lives inside it.
pub fn is_inside(inner: &Path, outer: &Path) -> bool {
    let n = |p: &Path| {
        p.to_string_lossy()
            .replace('/', "\\")
            .trim_end_matches('\\')
            .to_lowercase()
            + "\\"
    };
    n(inner).starts_with(&n(outer))
}

/// Splits what can go to `dest` from what cannot (a folder into itself, or a
/// move to where the file already is).
pub fn transferable(items: &[PathBuf], dest: &Path, moving: bool) -> Vec<PathBuf> {
    items
        .iter()
        .filter(|p| !is_inside(dest, p))
        .filter(|p| !(moving && p.parent().is_some_and(|d| same_path(d, dest))))
        .cloned()
        .collect()
}

/// The folder in a command line. Windows writes a drive as `"C:\"`, where the
/// last quote ends up inside the text.
pub fn folder_arg(s: &str) -> PathBuf {
    let s = s.trim_end_matches('"');
    if s.ends_with(':') {
        return format!("{s}\\").into();
    }
    s.into()
}

/// The path as clickable pieces: ("R:", R:\), ("Videos", R:\Videos)...
pub fn crumbs(path: &Path) -> Vec<(String, PathBuf)> {
    let mut v: Vec<(String, PathBuf)> = path
        .ancestors()
        .filter(|p| !p.as_os_str().is_empty())
        .map(|p| {
            let name = match p.file_name() {
                Some(n) => n.to_string_lossy().into_owned(),
                None => p
                    .to_string_lossy()
                    .trim_end_matches(['\\', '/'])
                    .to_string(),
            };
            (name, p.to_path_buf())
        })
        .collect();
    v.reverse();
    v
}

/// Selected items by position, with the anchor for Shift.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Selection {
    pub items: std::collections::BTreeSet<usize>,
    pub anchor: usize,
    pub focus: Option<usize>,
}

impl Selection {
    pub fn only(&mut self, i: usize) {
        self.items.clear();
        self.items.insert(i);
        self.anchor = i;
        self.focus = Some(i);
    }
    pub fn clear(&mut self) {
        self.items.clear();
        self.focus = None;
    }
    pub fn click(&mut self, i: usize, ctrl: bool, shift: bool) {
        if shift && self.focus.is_some() {
            if !ctrl {
                self.items.clear();
            }
            self.items.extend(self.anchor.min(i)..=self.anchor.max(i));
            self.focus = Some(i);
        } else if ctrl {
            if !self.items.remove(&i) {
                self.items.insert(i);
            }
            self.anchor = i;
            self.focus = Some(i);
        } else {
            self.only(i);
        }
    }
    pub fn all(&mut self, n: usize) {
        self.items = (0..n).collect();
        self.focus = self.focus.or((n > 0).then_some(0));
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Dir {
    Left,
    Right,
    Up,
    Down,
    Home,
    End,
}

/// Height of the title of a section.
pub const HEAD: f32 = 34.0;

/// Grid of equal cells filling a width, in one piece or in sections with a title.
#[derive(Clone, Debug, PartialEq)]
pub struct Grid {
    pub cols: usize,
    pub cell_w: f32,
    pub cell_h: f32,
    /// First item of each section and where its title goes.
    pub heads: Vec<(usize, f32)>,
}

impl Grid {
    pub fn new(width: f32, min_w: f32, cell_h: f32) -> Grid {
        let cols = ((width / min_w).floor() as usize).max(1);
        Grid {
            cols,
            cell_w: width / cols as f32,
            cell_h,
            heads: Vec::new(),
        }
    }

    /// Divides it at the items in `starts`, which begins with 0.
    pub fn split(mut self, starts: impl Iterator<Item = usize>) -> Grid {
        for i in starts {
            let y = match self.heads.last() {
                Some(&(a, y)) => y + HEAD + (i - a).div_ceil(self.cols) as f32 * self.cell_h,
                None => 0.0,
            };
            self.heads.push((i, y));
        }
        self
    }

    /// First item and top of the cells of the section of `i`.
    fn section(&self, i: usize) -> (usize, f32) {
        match self.heads.partition_point(|h| h.0 <= i) {
            0 => (0, 0.0),
            k => (self.heads[k - 1].0, self.heads[k - 1].1 + HEAD),
        }
    }

    pub fn height(&self, n: usize) -> f32 {
        match n {
            0 => 0.0,
            n => self.pos(n - 1).1 + self.cell_h,
        }
    }

    /// (x, y) of item `i`, relative to the content.
    pub fn pos(&self, i: usize) -> (f32, f32) {
        let (a, y) = self.section(i);
        let i = i - a;
        (
            (i % self.cols) as f32 * self.cell_w,
            y + (i / self.cols) as f32 * self.cell_h,
        )
    }

    /// The first item whose row is at `y` or lower.
    fn first_from(&self, n: usize, y: f32) -> usize {
        let (mut a, mut b) = (0, n);
        while a < b {
            let m = (a + b) / 2;
            if self.pos(m).1 >= y {
                b = m;
            } else {
                a = m + 1;
            }
        }
        a
    }

    /// Items that touch the rows between `top` and `bottom`.
    pub fn visible(&self, n: usize, top: f32, bottom: f32) -> std::ops::Range<usize> {
        // A hair more, so a row that ends at `top` is out.
        let a = self.first_from(n, top - self.cell_h + 0.01);
        a..self.first_from(n, bottom).max(a)
    }

    /// Where the focus goes with an arrow key.
    pub fn step(&self, from: Option<usize>, n: usize, d: Dir) -> Option<usize> {
        if n == 0 {
            return None;
        }
        let Some(i) = from else {
            return Some(if d == Dir::End { n - 1 } else { 0 });
        };
        let i = i.min(n - 1);
        // Rows can be shorter than the others: then, their last item.
        let col = |i: usize| (i - self.section(i).0) % self.cols;
        Some(match d {
            Dir::Left => i.saturating_sub(1),
            Dir::Right => (i + 1).min(n - 1),
            Dir::Up => match i - col(i) {
                0 => i,
                row => {
                    let last = row - 1;
                    (last - col(last) + col(i)).min(last)
                }
            },
            Dir::Down => match self.first_from(n, self.pos(i).1 + 1.0) {
                row if row == n => i,
                row => {
                    let next = self.first_from(n, self.pos(row).1 + 1.0);
                    (row + col(i)).min(next - 1)
                }
            },
            Dir::Home => 0,
            Dir::End => n - 1,
        })
    }

    /// Items touched by a rectangle (rubber band), in content coordinates.
    pub fn in_rect(&self, n: usize, r: (f32, f32, f32, f32)) -> Vec<usize> {
        self.visible(n, r.1, r.3)
            .filter(|&i| {
                let (x, y) = self.pos(i);
                let m = 8.0f32.min(self.cell_h / 4.0);
                x + m < r.2 && x + self.cell_w - m > r.0 && y + m < r.3 && y + self.cell_h - m > r.1
            })
            .collect()
    }
}

/// Scroll needed so that `top..bottom` is inside a view of `view` px.
pub fn reveal(scroll: f32, view: f32, top: f32, bottom: f32) -> f32 {
    if top < scroll {
        top
    } else if bottom > scroll + view {
        bottom - view
    } else {
        scroll
    }
}

/// A size that fits in `max` keeping proportions, never enlarged over `zoom`.
pub fn fit(w: f32, h: f32, max_w: f32, max_h: f32, zoom: f32) -> (f32, f32) {
    let k = (max_w / w.max(1.0)).min(max_h / h.max(1.0)).min(zoom);
    (w * k, h * k)
}

/// Text of a file: UTF-8 (with or without BOM), UTF-16 with BOM, or the old
/// Western encoding. `None` when it looks like binary data.
pub fn decode_text(b: &[u8]) -> Option<String> {
    let clean = |s: String| s.replace("\r\n", "\n").replace('\r', "\n");
    let wide = |b: &[u8], f: fn([u8; 2]) -> u16| {
        let v: Vec<u16> = b
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| f([c[0], c[1]]))
            .collect();
        String::from_utf16_lossy(&v)
    };
    match b {
        [0xEF, 0xBB, 0xBF, r @ ..] => return Some(clean(String::from_utf8_lossy(r).into_owned())),
        [0xFF, 0xFE, r @ ..] => return Some(clean(wide(r, u16::from_le_bytes))),
        [0xFE, 0xFF, r @ ..] => return Some(clean(wide(r, u16::from_be_bytes))),
        _ => {}
    }
    if b.iter().take(8192).any(|&c| c == 0) {
        return None;
    }
    match std::str::from_utf8(b) {
        Ok(s) => Some(clean(s.to_string())),
        // Cut in the middle of a character because only the start was read.
        Err(e) if e.error_len().is_none() => Some(clean(
            String::from_utf8_lossy(&b[..e.valid_up_to()]).into_owned(),
        )),
        Err(_) => Some(clean(
            b.iter()
                .map(|&c| match c {
                    0x80 => '€',
                    0x85 => '…',
                    0x91 => '‘',
                    0x92 => '’',
                    0x93 => '“',
                    0x94 => '”',
                    0x96 => '–',
                    0x97 => '—',
                    c => c as char,
                })
                .collect(),
        )),
    }
}

/// Folder colours: (name, colour). The name goes in the menu, so nobody has to
/// tell them apart by colour alone.
pub const COLORS: [(&str, u32); 8] = [
    ("Ámbar", 0xF2B36D),
    ("Lila", 0xB8A5FF),
    ("Cielo", 0x7CC6FE),
    ("Menta", 0x7FD8B0),
    ("Rosa", 0xE79AC0),
    ("Coral", 0xE98585),
    ("Acero", 0x9FB4D8),
    ("Arena", 0xD9C7A0),
];

/// Colour a folder gets until its owner picks one: always the same for a name.
pub fn default_color(name: &str) -> usize {
    let h = fold(name).bytes().fold(0x811C_9DC5u32, |h, b| {
        (h ^ b as u32).wrapping_mul(0x0100_0193)
    });
    ((h >> 8) as usize) % COLORS.len()
}

/// Symbol a folder gets from its name, or "" for none.
pub fn default_symbol(name: &str) -> &'static str {
    let n = fold(name);
    let has = |w: &[&str]| w.iter().any(|w| n.contains(w));
    if has(&["musica", "music", "audio", "sonido", "voces"]) {
        "audio"
    } else if has(&["video", "clip", "pelicula", "corto"]) {
        "film"
    } else if has(&["imagen", "picture", "foto", "miniatura", "arte", "captura"]) {
        "image"
    } else if has(&["descarga", "download"]) {
        "down"
    } else if has(&["document", "guion", "notas"]) {
        "doc"
    } else if has(&["clase", "curso", "class", "escuela"]) {
        "book"
    } else if has(&["stream", "twitch", "directo"]) {
        "live"
    } else if has(&["juego", "game"]) {
        "game"
    } else {
        ""
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn e(name: &str, dir: bool, size: u64, modified: u64) -> Entry {
        Entry {
            name: name.into(),
            path: name.into(),
            kind: if dir { Kind::Folder } else { kind_of(name) },
            size,
            modified,
        }
    }
    fn at(year: i32, month: u32, day: u32, hour: u32, minute: u32) -> Local {
        Local {
            year,
            month,
            day,
            hour,
            minute,
        }
    }

    #[test]
    fn times() {
        assert_eq!(time_text(7.9), "0:07");
        assert_eq!(time_text(750.0), "12:30");
        assert_eq!(time_text(3723.0), "1:02:03");
        assert_eq!(time_text(f64::NAN), "0:00");
    }

    #[test]
    fn folders_from_the_command_line() {
        assert_eq!(folder_arg("C:\""), PathBuf::from("C:\\"));
        assert_eq!(folder_arg("R:\\"), PathBuf::from("R:\\"));
        assert_eq!(folder_arg("C:\\Mis cosas"), PathBuf::from("C:\\Mis cosas"));
    }

    #[test]
    fn kinds() {
        assert_eq!(kind_of("Foto.PNG"), Kind::Image);
        assert_eq!(kind_of("a.b.mp4"), Kind::Video);
        assert_eq!(kind_of(".gitignore"), Kind::Other);
        assert_eq!(kind_of("sin extension"), Kind::Other);
    }

    #[test]
    fn natural_order() {
        let mut v = ["clip 10", "Clip 2", "ábaco", "clip 02b", "beta"];
        v.sort_by(|a, b| natural(a, b));
        assert_eq!(v, ["ábaco", "beta", "Clip 2", "clip 02b", "clip 10"]);
    }

    #[test]
    fn orders() {
        let mut v = vec![
            e("b.txt", false, 9, 5),
            e("z", true, 0, 1),
            e("a.txt", false, 1, 9),
        ];
        for (by, want) in [
            (Sort::Name, ["z", "a.txt", "b.txt"]),
            // By date, a folder goes where its date says.
            (Sort::Date, ["a.txt", "b.txt", "z"]),
            (Sort::Size, ["z", "b.txt", "a.txt"]),
        ] {
            sort(&mut v, by, false);
            assert_eq!(v.iter().map(|x| &x.name[..]).collect::<Vec<_>>(), want);
        }
        for (by, _, id) in Sort::ALL {
            assert_eq!(Sort::from_id(id), by);
        }
        assert_eq!(Sort::Date.arrow(false), "↓");
        assert_eq!(Sort::Name.arrow(false), "↑");
        sort(&mut v, Sort::Name, true);
        assert_eq!(v[0].name, "z");
        assert_eq!(v[1].name, "b.txt");
    }

    #[test]
    fn dates_in_12_hours() {
        let now = at(2027, 1, 1, 9, 0);
        assert_eq!(date_text(&at(2027, 1, 1, 0, 5), &now), "hoy, 12:05 a. m.");
        assert_eq!(
            date_text(&at(2026, 12, 31, 12, 0), &now),
            "ayer, 12:00 p. m."
        );
        assert_eq!(date_text(&at(2026, 12, 30, 13, 0), &now), "30 dic 2026");
        let now = at(2028, 3, 1, 9, 0);
        assert_eq!(date_text(&at(2028, 2, 29, 15, 7), &now), "ayer, 3:07 p. m.");
        assert_eq!(
            date_text(&at(2028, 2, 28, 15, 7), &now),
            "28 feb, 3:07 p. m."
        );
    }

    #[test]
    fn sizes() {
        assert_eq!(size_text(12), "12 bytes");
        assert_eq!(size_text(2_500_000), "2,4 MB");
        assert_eq!(size_text(18 << 20), "18 MB");
    }

    #[test]
    fn names() {
        for bad in ["", "  ", "a/b", "a?", "fin.", "con", "LPT1.txt"] {
            assert!(name_problem(bad).is_some(), "{bad}");
        }
        for ok in ["guion.txt", "común", "Puñalada (2)", ".env", "company"] {
            assert!(name_problem(ok).is_none(), "{ok}");
        }
        assert_eq!(stem_len("guion.final.txt", false), 11);
        assert_eq!(stem_len("v1.2", true), 4);
    }

    #[test]
    fn a_folder_never_goes_into_itself() {
        let p = |s: &str| PathBuf::from(s);
        assert!(is_inside(&p("R:\\Videos\\Flan"), &p("r:\\videos")));
        assert!(!is_inside(&p("R:\\Videos2"), &p("R:\\Videos")));
        let v = [p("R:\\Videos"), p("R:\\b.txt")];
        assert_eq!(
            transferable(&v, &p("R:\\Videos\\Flan"), true),
            [p("R:\\b.txt")]
        );
        assert_eq!(transferable(&v, &p("R:\\Videos"), false), [p("R:\\b.txt")]);
    }

    #[cfg(windows)]
    #[test]
    fn moving_to_the_same_place_does_nothing() {
        let v = [PathBuf::from("R:\\b.txt")];
        assert!(transferable(&v, Path::new("R:\\"), true).is_empty());
        assert_eq!(transferable(&v, Path::new("R:\\"), false).len(), 1);
    }

    #[test]
    fn selection_clicks() {
        let mut s = Selection::default();
        s.click(2, false, false);
        s.click(5, false, true);
        assert_eq!(s.items.len(), 4);
        s.click(3, true, false);
        assert_eq!(s.items.len(), 3);
        s.click(1, false, false);
        assert_eq!(s.items.iter().copied().collect::<Vec<_>>(), [1]);
    }

    #[test]
    fn arrows() {
        let g = Grid::new(300.0, 100.0, 50.0);
        assert_eq!(g.step(None, 7, Dir::Down), Some(0));
        assert_eq!(g.step(Some(1), 7, Dir::Down), Some(4));
        assert_eq!(g.step(Some(5), 7, Dir::Down), Some(6));
        assert_eq!(g.step(Some(6), 7, Dir::Down), Some(6));
        assert_eq!(g.step(Some(1), 7, Dir::Up), Some(1));
        assert_eq!(g.step(Some(0), 0, Dir::Up), None);
    }

    #[test]
    fn grid_in_sections() {
        // Rows: 0 1 / 2 3 4 / 5 / 6 7
        let g = Grid::new(300.0, 100.0, 50.0).split([0, 2, 6].into_iter());
        let (a, b) = (50.0 + HEAD, 150.0 + 2.0 * HEAD);
        assert_eq!(g.heads, [(0, 0.0), (2, a), (6, b)]);
        assert_eq!(g.pos(1), (100.0, HEAD));
        assert_eq!(g.pos(5), (0.0, a + HEAD + 50.0));
        assert_eq!(g.height(8), b + HEAD + 50.0);
        assert_eq!(g.visible(8, a + HEAD, a + HEAD + 50.0), 2..5);
        assert_eq!(g.visible(8, 0.0, 1000.0), 0..8);
        let go = |i, d| g.step(Some(i), 8, d).unwrap();
        assert_eq!((go(1, Dir::Down), go(4, Dir::Down)), (3, 5));
        assert_eq!((go(5, Dir::Down), go(7, Dir::Down)), (6, 7));
        assert_eq!((go(7, Dir::Up), go(4, Dir::Up), go(3, Dir::Up)), (5, 1, 1));
        assert_eq!(go(0, Dir::Up), 0);
    }

    #[test]
    fn periods() {
        // A Wednesday.
        let now = at(2026, 12, 16, 9, 0);
        let p = |y, m, d| period(Some(&at(y, m, d, 12, 0)), &now);
        assert_eq!(p(2026, 12, 16), "Hoy");
        assert_eq!(p(2026, 12, 15), "Ayer");
        assert_eq!(p(2026, 12, 14), "Esta semana");
        assert_eq!(p(2026, 12, 13), "La semana pasada");
        assert_eq!(p(2026, 12, 7), "La semana pasada");
        assert_eq!(p(2026, 12, 6), "Este mes");
        assert_eq!(p(2026, 11, 30), "Noviembre");
        assert_eq!(p(2025, 12, 16), "Diciembre de 2025");
        assert_eq!(p(2026, 12, 17), "Con fecha futura");
        assert_eq!(period(None, &now), "Sin fecha");
        let l = ["Hoy", "Hoy", "Ayer"].map(String::from);
        assert_eq!(
            sections(l.into_iter()),
            [(0, "Hoy".to_string()), (2, "Ayer".to_string())]
        );
    }

    #[test]
    fn grid() {
        let g = Grid::new(800.0, 150.0, 160.0);
        assert_eq!(g.cols, 5);
        assert_eq!(g.pos(6), (160.0, 160.0));
        assert_eq!(g.height(11), 480.0);
        assert_eq!(g.visible(11, 170.0, 300.0), 5..10);
        assert_eq!(g.in_rect(11, (10.0, 10.0, 200.0, 200.0)), [0, 1, 5, 6]);
    }

    #[test]
    fn text_encodings() {
        assert_eq!(
            decode_text("¡Hola!\r\nKyo".as_bytes()).unwrap(),
            "¡Hola!\nKyo"
        );
        assert_eq!(decode_text(&[0xFF, 0xFE, b'a', 0, 0xF1, 0]).unwrap(), "añ");
        assert_eq!(decode_text(&[b'a', 0xF1, b'o']).unwrap(), "año");
        assert_eq!(decode_text(&"añ".as_bytes()[..2]).unwrap(), "a");
        assert_eq!(decode_text(&[b'P', b'K', 0, 3]), None);
    }

    #[test]
    fn folder_looks_are_stable() {
        assert_eq!(default_color("Clases"), default_color("clases"));
        assert_eq!(default_symbol("Música 2026"), "audio");
        assert_eq!(default_symbol("Varios"), "");
    }

    #[test]
    fn scroll_and_fit() {
        assert_eq!(reveal(0.0, 100.0, 150.0, 180.0), 80.0);
        assert_eq!(reveal(50.0, 100.0, 20.0, 40.0), 20.0);
        assert_eq!(fit(400.0, 200.0, 200.0, 200.0, 1.0), (200.0, 100.0));
        assert_eq!(fit(10.0, 10.0, 200.0, 200.0, 1.0), (10.0, 10.0));
    }
}
