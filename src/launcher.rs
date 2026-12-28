//! The app drawer: a centered window opened with the Windows key (or a click on the
//! SharkCustom button). It greets, shows the next event and the note of the day, the
//! pinned apps (with groups and names of one's own), recent apps and files, every
//! installed app A–Z (the same list Start uses), and searches apps, files, Windows
//! settings and sums.
//!
//! Closed, it costs nothing: the window is hidden and has no GPU surface. The app list
//! is read on a background thread and refreshed at most every ten minutes.

use crate::apps::PinnedApp;
use crate::gfx::*;
use crate::search;
use crate::winutil::*;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::Graphics::Gdi::{MONITOR_DEFAULTTONEAREST, MonitorFromPoint};
use windows::Win32::System::Com::{
    COINIT_APARTMENTTHREADED, CoInitializeEx, CoTaskMemFree, CoUninitialize,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::{AttachThreadInput, GetCurrentThreadId};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{PCWSTR, PWSTR, Result};
use windows_numerics::Vector2;

const W: f32 = 560.0;
const H: f32 = 640.0;
const PAD: f32 = 18.0;
const MAX_RESULTS: usize = 8;
const REFRESH: Duration = Duration::from_secs(600);
const MAX_RECENTS: usize = 6;
const COLS: usize = 5;
const TILE_H: f32 = 86.0;
const ROW_H: f32 = 36.0;
/// Where the content starts, below the greeting and the search box.
const CONTENT_TOP: f32 = 140.0;
/// Pixels the mouse must move with the button down before a tile is being dragged.
const DRAG_START: i32 = 6;

/// Launcher entry that opens SharkCustom's own settings.
pub const SETTINGS_ID: &str = "sharkcustom:ajustes";

#[derive(Clone)]
pub struct Entry {
    pub name: String,
    /// Parsing name inside shell:AppsFolder (an app id or a path).
    pub id: String,
}

#[derive(Clone, PartialEq, Debug)]
pub enum Act {
    Pinned(usize),
    /// A group's "Abrir las N": these pinned apps.
    PinnedMany(Vec<usize>),
    App(String, String),
    /// A recent file (its shortcut in Windows' Recent folder).
    File(String),
    /// A Windows settings page (URI).
    Setting(&'static str),
    /// A sum's result, to the clipboard.
    Copy(String),
    Settings,
    Lock,
    Sleep,
    Restart,
    Shutdown,
    // Handled inside the drawer:
    Group(usize),
    Tab,
    Letter(char),
}

struct Item {
    r: D2D_RECT_F,
    act: Act,
}

/// A file Windows lists as recently opened.
#[derive(Clone)]
struct RecentFile {
    name: String,
    /// The shortcut in the Recent folder (opening it opens the file).
    path: String,
    age: Duration,
}

/// Typing goes to a new name instead of the search.
#[derive(Clone)]
enum Edit {
    App { key: String, shown: String },
    Group(usize),
}

/// What a row of the list shows.
enum Icon {
    Bitmap(Option<ID2D1Bitmap1>),
    Glyph(&'static str),
    Calc,
}

struct Row {
    /// The row's whole rectangle, when its item is clipped (A–Z list).
    at: Option<D2D_RECT_F>,
    act: Act,
    title: String,
    kind: &'static str,
    hint: String,
    icon: Icon,
}

pub struct Launcher {
    pub hwnd: HWND,
    surface: Option<Surface>,
    scale: f32,
    open: bool,
    query: String,
    sel: Option<usize>,
    hover: Option<usize>,
    confirm: Option<Act>,
    items: Vec<Item>,
    /// Number of `items` that the keyboard can select.
    n_list: usize,
    /// Number of `items` that are content (the rest are the tab and footer buttons).
    n_content: usize,
    icons: HashMap<String, Option<ID2D1Bitmap1>>,
    index: Arc<Mutex<Option<Vec<Entry>>>>,
    loaded_at: Option<Instant>,
    loading: Arc<std::sync::atomic::AtomicBool>,
    recents: Vec<Entry>,
    files: Vec<RecentFile>,
    user: String,
    prefs: crate::drawer::Prefs,
    tab_all: bool,
    scroll: f32,
    max_scroll: f32,
    /// Where each letter starts in the "all apps" list (px from its top).
    letters: Vec<(char, f32)>,
    open_group: Option<usize>,
    edit: Option<Edit>,
    edit_text: String,
    /// Pressed on a pinned tile: (item index, press point).
    press: Option<(usize, i32, i32)>,
    dragging: bool,
    drop_on: Option<usize>,
    /// The screen point the drawer grows out of and goes back into.
    origin: Option<(i32, i32)>,
    /// The note of the day (Claude), if there is one.
    pub note: Option<String>,
    /// "Stream de LoL a las 6:00 p. m." for the greeting.
    pub agenda: Option<String>,
}

fn v(x: f32, y: f32) -> Vector2 {
    Vector2 { X: x, Y: y }
}

fn recents_path() -> std::path::PathBuf {
    crate::config::data_dir().join("recientes.txt")
}

fn prefs_path() -> std::path::PathBuf {
    crate::config::data_dir().join("cajon.toml")
}

fn load_recents() -> Vec<Entry> {
    std::fs::read_to_string(recents_path())
        .unwrap_or_default()
        .lines()
        .filter_map(|l| {
            let (id, name) = l.split_once('\t')?;
            Some(Entry {
                name: name.to_string(),
                id: id.to_string(),
            })
        })
        .take(MAX_RECENTS)
        .collect()
}

/// The newest shortcuts of Windows' Recent folder (files and folders opened lately).
fn load_recent_files(max: usize) -> Vec<RecentFile> {
    let Ok(appdata) = std::env::var("APPDATA") else {
        return Vec::new();
    };
    let dir = std::path::Path::new(&appdata).join("Microsoft\\Windows\\Recent");
    let Ok(rd) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let now = std::time::SystemTime::now();
    let mut v: Vec<RecentFile> = rd
        .flatten()
        .filter_map(|e| {
            let path = e.path();
            if !path
                .extension()
                .is_some_and(|x| x.eq_ignore_ascii_case("lnk"))
            {
                return None;
            }
            let modified = e.metadata().ok()?.modified().ok()?;
            let name = path.file_stem()?.to_string_lossy().to_string();
            Some(RecentFile {
                name,
                path: path.to_string_lossy().to_string(),
                age: now.duration_since(modified).unwrap_or_default(),
            })
        })
        .collect();
    v.sort_by_key(|f| f.age);
    v.truncate(max);
    v
}

/// "hace 12 min", "hace 3 h", "ayer", "hace 4 días".
fn age_text(d: Duration) -> String {
    let m = d.as_secs() / 60;
    match m {
        0 => "ahora".into(),
        1..=59 => format!("hace {m} min"),
        60..=1439 => format!("hace {} h", m / 60),
        1440..=2879 => "ayer".into(),
        _ => format!("hace {} días", m / 1440),
    }
}

/// Image of any file or folder (recent files).
fn path_icon(gfx: &Gfx, path: &str, size: i32) -> Option<ID2D1Bitmap1> {
    unsafe {
        let p = wide(path);
        let item: IShellItemImageFactory =
            SHCreateItemFromParsingName(PCWSTR(p.as_ptr()), None).ok()?;
        let hbm = item
            .GetImage(SIZE { cx: size, cy: size }, SIIGBF_BIGGERSIZEOK)
            .ok()?;
        gfx.hbitmap_bitmap(hbm)
    }
}

/// Opens a file, folder, shortcut or URI with its default program.
pub fn open_path(path: &str) {
    let p = wide(path);
    unsafe {
        let r = ShellExecuteW(
            None,
            windows::core::w!("open"),
            PCWSTR(p.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        );
        if (r.0 as isize) <= 32 {
            crate::log!(
                "No pude abrir un archivo reciente (código {})",
                r.0 as isize
            );
        }
    }
}

/// The drawer's key for a pinned app: its shell id, or its path.
pub fn pin_key(app: &PinnedApp) -> String {
    app.app_id
        .clone()
        .unwrap_or_else(|| app.launch.to_lowercase())
}

/// First letter for the A–Z list ("#" for digits and symbols).
fn letter_of(name: &str) -> char {
    search::normalize(name)
        .chars()
        .next()
        .filter(|c| c.is_alphabetic())
        .map(|c| c.to_ascii_uppercase())
        .unwrap_or('#')
}

fn greeting(hour: u16) -> &'static str {
    match hour {
        5..=11 => "Buenos días",
        12..=19 => "Buenas tardes",
        _ => "Buenas noches",
    }
}

/// Every app Start knows about (shell:AppsFolder), sorted by name. Runs on a worker
/// thread with its own COM apartment.
fn enumerate_apps() -> Vec<Entry> {
    let mut out = Vec::new();
    unsafe {
        let Ok(folder) =
            SHGetKnownFolderItem::<IShellItem>(&FOLDERID_AppsFolder, KF_FLAG_DEFAULT, None)
        else {
            return out;
        };
        let Ok(items) = folder.BindToHandler::<_, IEnumShellItems>(None, &BHID_EnumItems) else {
            return out;
        };
        let take = |p: PWSTR| -> String {
            let s = p.to_string().unwrap_or_default();
            CoTaskMemFree(Some(p.0 as *const _));
            s
        };
        loop {
            let mut one = [None];
            let mut fetched = 0u32;
            if items.Next(&mut one, Some(&mut fetched)).is_err() || fetched == 0 {
                break;
            }
            let Some(item) = one[0].take() else { break };
            let (Ok(name), Ok(id)) = (
                item.GetDisplayName(SIGDN_NORMALDISPLAY),
                item.GetDisplayName(SIGDN_PARENTRELATIVEPARSING),
            ) else {
                continue;
            };
            let (name, id) = (take(name), take(id));
            if name.is_empty() || id.is_empty() || search::is_noise(&name) {
                continue;
            }
            out.push(Entry { name, id });
        }
    }
    out.sort_by_key(|e| search::normalize(&e.name));
    out.dedup_by(|a, b| a.name == b.name);
    out
}

pub fn app_icon(gfx: &Gfx, id: &str, size: i32) -> Option<ID2D1Bitmap1> {
    unsafe {
        let path = wide(&format!("shell:AppsFolder\\{id}"));
        let item: IShellItemImageFactory =
            SHCreateItemFromParsingName(PCWSTR(path.as_ptr()), None).ok()?;
        let hbm = item
            .GetImage(
                SIZE { cx: size, cy: size },
                SIIGBF_ICONONLY | SIIGBF_BIGGERSIZEOK,
            )
            .ok()?;
        gfx.hbitmap_bitmap(hbm)
    }
}

/// Opens an entry of shell:AppsFolder (desktop or Store app).
pub fn launch(id: &str) {
    let path = wide(&format!("shell:AppsFolder\\{id}"));
    unsafe {
        let r = ShellExecuteW(
            None,
            windows::core::w!("open"),
            PCWSTR(path.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        );
        if (r.0 as isize) <= 32 {
            crate::log!("No pude abrir {id} (código {})", r.0 as isize);
        }
    }
}

/// One line of the A–Z list.
enum Line {
    Letter(char),
    App {
        id: String,
        name: String,
        shown: String,
    },
}

/// What `draw` laid out, for `paint`.
#[derive(Default)]
struct View {
    /// Section titles: text, y, and an optional hint on the right.
    labels: Vec<(String, f32, Option<&'static str>)>,
    /// Titles of the right column: text, x, y.
    labels_right: Vec<(String, f32, f32)>,
    /// Rows of the search results or of the A–Z list, in item order.
    rows: Vec<Row>,
    /// Recent apps and files, in item order.
    side_rows: Vec<Row>,
    tiles: Vec<crate::drawer::Tile>,
    group_bar: Option<(usize, D2D_RECT_F)>,
    group_members: Vec<usize>,
    /// The A–Z list scrolls between these two heights.
    list_clip: Option<(f32, f32)>,
    empty: Option<&'static str>,
    /// Items before this are content; then comes the tab button, then the footer.
    n_content: usize,
}

impl Launcher {
    /// Shell id of the indexed app whose id ends with this file name (an exe's
    /// implicit AppUserModelID), once the index is ready.
    pub fn id_for_exe(&self, file: &str) -> Option<String> {
        let file = format!("\\{}", file.to_lowercase());
        let index = self.index.lock().ok()?;
        index
            .as_ref()?
            .iter()
            .find(|e| e.id.to_lowercase().ends_with(&file))
            .map(|e| e.id.clone())
    }

    pub fn new(class: PCWSTR) -> Option<Launcher> {
        let hwnd = unsafe {
            let hinst = GetModuleHandleW(None).ok()?;
            CreateWindowExW(
                WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOREDIRECTIONBITMAP,
                class,
                windows::core::w!("SharkCustom lanzador"),
                WS_POPUP,
                0,
                0,
                10,
                10,
                None,
                None,
                Some(hinst.into()),
                None,
            )
            .ok()?
        };
        let user = std::env::var("USERNAME").unwrap_or_default();
        let mut chars = user.chars();
        let user = match chars.next() {
            Some(c) => c.to_uppercase().chain(chars).collect(),
            None => user,
        };
        Some(Launcher {
            hwnd,
            surface: None,
            scale: 1.0,
            open: false,
            query: String::new(),
            sel: None,
            hover: None,
            confirm: None,
            items: Vec::new(),
            n_list: 0,
            n_content: 0,
            icons: HashMap::new(),
            index: Arc::new(Mutex::new(None)),
            loaded_at: None,
            loading: Arc::new(std::sync::atomic::AtomicBool::new(false)),
            recents: load_recents(),
            files: Vec::new(),
            user,
            prefs: crate::drawer::Prefs::from_toml(
                &std::fs::read_to_string(prefs_path()).unwrap_or_default(),
            ),
            tab_all: false,
            scroll: 0.0,
            max_scroll: 0.0,
            letters: Vec::new(),
            open_group: None,
            edit: None,
            edit_text: String::new(),
            press: None,
            dragging: false,
            drop_on: None,
            origin: None,
            note: None,
            agenda: None,
        })
    }

    /// Reads the app list in the background if it is missing or old. `notify` gets
    /// `msg` posted when it is ready.
    pub fn refresh_index(&mut self, notify: HWND, msg: u32) {
        use std::sync::atomic::Ordering;
        if self.loaded_at.is_some_and(|t| t.elapsed() < REFRESH)
            || self.loading.swap(true, Ordering::Relaxed)
        {
            return;
        }
        self.loaded_at = Some(Instant::now());
        let (index, loading) = (self.index.clone(), self.loading.clone());
        let target = notify.0 as isize;
        std::thread::spawn(move || {
            unsafe {
                let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            }
            let mut apps = enumerate_apps();
            apps.push(Entry {
                name: "Ajustes de SharkCustom".into(),
                id: SETTINGS_ID.into(),
            });
            let n = apps.len();
            if let Ok(mut g) = index.lock() {
                *g = Some(apps);
            }
            unsafe {
                CoUninitialize();
            }
            loading.store(false, Ordering::Relaxed);
            crate::log!("Lanzador: {n} apps encontradas");
            unsafe {
                let _ = PostMessageW(Some(HWND(target as *mut _)), msg, WPARAM(0), LPARAM(0));
            }
        });
    }

    pub fn is_open(&self) -> bool {
        self.open
    }

    fn px(&self, v: f32) -> f32 {
        (v * self.scale).round()
    }

    /// The name shown for an app: the person's own, a Spanish one for Windows' apps,
    /// or its name.
    fn shown_name(&self, key: &str, name: &str) -> String {
        let base = crate::quick::spanish_name(name).unwrap_or(name);
        self.prefs.name_for(key, base).to_string()
    }

    fn save_prefs(&self) {
        let _ = std::fs::write(prefs_path(), self.prefs.to_toml());
    }

    /// Shows the drawer centered on the monitor under the mouse and takes the keyboard.
    /// It grows out of `from` (the bar's button) or, opened with the Windows key, rises
    /// from its own bottom edge.
    pub fn show(&mut self, gfx: &Gfx, pinned: &[PinnedApp], from: Option<(i32, i32)>) {
        let mut pt = POINT::default();
        unsafe {
            let _ = GetCursorPos(&mut pt);
        }
        let mon = unsafe { MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST) };
        let (mr, _) = monitor_rects(mon);
        self.scale = monitor_scale(mon);
        let (w, h) = (self.px(W) as i32, self.px(H) as i32);
        let x = mr.left + (mr.right - mr.left - w) / 2;
        let y = mr.top + (mr.bottom - mr.top - h) / 2;
        self.query.clear();
        self.sel = None;
        self.hover = None;
        self.confirm = None;
        self.tab_all = false;
        self.scroll = 0.0;
        self.open_group = None;
        self.edit = None;
        self.press = None;
        self.dragging = false;
        self.files = load_recent_files(60);
        self.origin = Some(from.unwrap_or((x + w / 2, y + h)));
        unsafe {
            let _ = SetWindowPos(self.hwnd, Some(HWND_TOPMOST), x, y, w, h, SWP_NOACTIVATE);
        }
        if let Some(s) = self.surface.take() {
            // Still closing: start again.
            drop(s);
        }
        match gfx.surface(self.hwnd, w as u32, h as u32) {
            Ok(s) => {
                if let Some(o) = self.origin {
                    gfx.grow_in(&s, self.hwnd, o);
                }
                self.surface = Some(s);
            }
            Err(e) => {
                crate::log!("No pude crear la superficie del lanzador: {e}");
                return;
            }
        }
        self.open = true;
        self.draw(gfx, pinned);
        unsafe {
            let _ = ShowWindow(self.hwnd, SW_SHOW);
            take_focus(self.hwnd);
        }
    }

    /// Hides the drawer (back into where it came from) and frees its GPU surface.
    pub fn hide(&mut self, gfx: &Gfx) {
        if !self.open {
            return;
        }
        self.open = false;
        self.press = None;
        self.dragging = false;
        unsafe {
            let _ = ReleaseCapture();
        }
        if let Some(s) = self.surface.take() {
            match self.origin {
                Some(o) => gfx.retire_into(self.hwnd, s, o),
                None => gfx.retire(self.hwnd, s),
            }
        }
        if self.icons.len() > 80 {
            self.icons.clear();
        }
    }

    pub fn remember(&mut self, id: &str, name: &str) {
        self.recents.retain(|e| e.id != id);
        self.recents.insert(
            0,
            Entry {
                name: name.to_string(),
                id: id.to_string(),
            },
        );
        self.recents.truncate(MAX_RECENTS);
        let text: String = self
            .recents
            .iter()
            .map(|e| format!("{}\t{}\n", e.id, e.name))
            .collect();
        let _ = std::fs::write(recents_path(), text);
    }

    /// Right click "Cambiar nombre": typing now names the app.
    pub fn start_rename(&mut self, gfx: &Gfx, pinned: &[PinnedApp], key: String, shown: String) {
        self.edit_text = shown.clone();
        self.edit = Some(Edit::App { key, shown });
        self.draw(gfx, pinned);
    }

    pub fn start_rename_group(&mut self, gfx: &Gfx, pinned: &[PinnedApp], g: usize) {
        let Some(group) = self.prefs.grupos.get(g) else {
            return;
        };
        self.edit_text = group.nombre.clone();
        self.edit = Some(Edit::Group(g));
        self.draw(gfx, pinned);
    }

    pub fn leave_group(&mut self, gfx: &Gfx, pinned: &[PinnedApp], key: &str) {
        self.prefs.leave(key);
        self.save_prefs();
        self.open_group = None;
        self.draw(gfx, pinned);
    }

    pub fn ungroup(&mut self, gfx: &Gfx, pinned: &[PinnedApp], g: usize) {
        self.prefs.ungroup(g);
        self.save_prefs();
        self.open_group = None;
        self.draw(gfx, pinned);
    }

    pub fn in_group(&self, key: &str) -> bool {
        self.prefs.group_of(key).is_some()
    }

    /// Key and shown name of an app entry (for the right-click menu).
    pub fn key_of(&self, act: &Act, pinned: &[PinnedApp]) -> Option<(String, String)> {
        match act {
            Act::Pinned(i) => {
                let app = pinned.get(*i)?;
                let key = pin_key(app);
                let shown = self.shown_name(&key, &app.name);
                Some((key, shown))
            }
            Act::App(id, name) => Some((id.clone(), self.shown_name(id, name))),
            _ => None,
        }
    }

    pub fn on_char(&mut self, c: u32, gfx: &Gfx, pinned: &[PinnedApp]) {
        let text = if self.edit.is_some() {
            &mut self.edit_text
        } else {
            &mut self.query
        };
        match c {
            0x08 => {
                text.pop();
            }
            0x7F => text.clear(),
            0x16 => {
                if let Some(p) = crate::winutil::paste_text() {
                    text.extend(p.chars().filter(|c| !c.is_control()));
                }
            }
            c if c >= 0x20 => {
                if let Some(ch) = char::from_u32(c) {
                    text.push(ch);
                }
            }
            _ => return,
        }
        if self.edit.is_none() {
            self.confirm = None;
            self.sel = if self.query.trim().is_empty() {
                None
            } else {
                Some(0)
            };
        }
        self.draw(gfx, pinned);
    }

    /// Arrow keys, Enter and Escape. Returns what to do, if anything.
    pub fn on_key(&mut self, vk: u16, gfx: &Gfx, pinned: &[PinnedApp]) -> Option<Act> {
        let n = self.n_list;
        let searching = !self.query.trim().is_empty();
        match VIRTUAL_KEY(vk) {
            VK_ESCAPE => {
                if self.edit.take().is_some() {
                    self.draw(gfx, pinned);
                } else if !self.query.is_empty() {
                    self.query.clear();
                    self.sel = None;
                    self.draw(gfx, pinned);
                } else if self.tab_all || self.open_group.is_some() {
                    self.tab_all = false;
                    self.open_group = None;
                    self.draw(gfx, pinned);
                } else {
                    self.hide(gfx);
                }
                None
            }
            VK_RETURN => {
                if let Some(edit) = self.edit.take() {
                    match edit {
                        Edit::App { key, .. } => self.prefs.rename(&key, &self.edit_text),
                        Edit::Group(g) => self.prefs.rename_group(g, &self.edit_text),
                    }
                    self.save_prefs();
                    crate::log!("Cajón: nombre cambiado");
                    self.draw(gfx, pinned);
                    return None;
                }
                let i = self.sel.or((n > 0 && searching).then_some(0))?;
                self.items.get(i).map(|it| it.act.clone())
            }
            VK_DOWN | VK_RIGHT if n > 0 && searching => {
                self.sel = Some(self.sel.map_or(0, |s| (s + 1).min(n - 1)));
                self.draw(gfx, pinned);
                None
            }
            VK_UP | VK_LEFT if n > 0 && searching => {
                self.sel = Some(self.sel.map_or(0, |s| s.saturating_sub(1)));
                self.draw(gfx, pinned);
                None
            }
            _ => None,
        }
    }

    fn hit(&self, x: i32, y: i32) -> Option<usize> {
        let (x, y) = (x as f32, y as f32);
        self.items
            .iter()
            .position(|it| x >= it.r.left && x < it.r.right && y >= it.r.top && y < it.r.bottom)
    }

    pub fn mouse_move(&mut self, x: i32, y: i32, gfx: &Gfx, pinned: &[PinnedApp]) {
        if let Some((i, px, py)) = self.press {
            if !self.dragging && ((x - px).abs() > DRAG_START || (y - py).abs() > DRAG_START) {
                self.dragging = true;
            }
            if self.dragging {
                let target = self.hit(x, y).filter(|&t| {
                    t != i && matches!(self.items[t].act, Act::Pinned(_) | Act::Group(_))
                });
                if target != self.drop_on {
                    self.drop_on = target;
                    self.draw(gfx, pinned);
                }
                return;
            }
        }
        let h = self.hit(x, y);
        if h != self.hover {
            self.hover = h;
            self.draw(gfx, pinned);
        }
    }

    /// Button down: a pinned app may be about to be dragged onto another.
    pub fn press(&mut self, x: i32, y: i32) {
        self.press = self
            .hit(x, y)
            .filter(|&i| matches!(self.items[i].act, Act::Pinned(_)))
            .map(|i| (i, x, y));
        self.dragging = false;
        self.drop_on = None;
        if self.press.is_some() {
            unsafe {
                let _ = SetCapture(self.hwnd);
            }
        }
    }

    /// Mouse wheel: scrolls the A–Z list.
    pub fn wheel(&mut self, delta: i32, gfx: &Gfx, pinned: &[PinnedApp]) {
        if !self.tab_all || !self.query.trim().is_empty() {
            return;
        }
        let step = self.px(ROW_H) * 3.0 * (delta as f32 / 120.0);
        let s = (self.scroll - step).clamp(0.0, self.max_scroll);
        if s != self.scroll {
            self.scroll = s;
            self.draw(gfx, pinned);
        }
    }

    /// The entry under the point (for the right-click menu).
    pub fn act_at(&self, x: i32, y: i32) -> Option<Act> {
        let i = self.hit(x, y)?;
        let act = &self.items.get(i)?.act;
        (i < self.n_content && !matches!(act, Act::Letter(_) | Act::PinnedMany(_)))
            .then(|| act.clone())
    }

    /// A click: returns what to do. Restart and shut down ask for a second click.
    pub fn click(&mut self, x: i32, y: i32, gfx: &Gfx, pinned: &[PinnedApp]) -> Option<Act> {
        unsafe {
            let _ = ReleaseCapture();
        }
        let pressed = self.press.take();
        if std::mem::take(&mut self.dragging) {
            let drop_on = self.drop_on.take();
            if let (Some((from, ..)), Some(to)) = (pressed, drop_on) {
                let what = match &self.items[from].act {
                    Act::Pinned(i) => pinned.get(*i).map(pin_key),
                    _ => None,
                };
                if let Some(what) = what {
                    match self.items[to].act.clone() {
                        Act::Pinned(j) => {
                            if let Some(onto) = pinned.get(j).map(pin_key) {
                                self.open_group = self.prefs.drop_on(&what, &onto);
                            }
                        }
                        Act::Group(g) => {
                            self.prefs.drop_on_group(&what, g);
                            self.open_group = self.prefs.group_of(&what);
                        }
                        _ => {}
                    }
                    self.save_prefs();
                    crate::log!("Cajón: grupo actualizado");
                }
            }
            self.draw(gfx, pinned);
            return None;
        }
        let act = self.items.get(self.hit(x, y)?)?.act.clone();
        match act {
            Act::Group(g) => {
                self.open_group = if self.open_group == Some(g) {
                    None
                } else {
                    Some(g)
                };
                self.draw(gfx, pinned);
                return None;
            }
            Act::Tab => {
                self.tab_all = !self.tab_all;
                self.scroll = 0.0;
                self.query.clear();
                self.sel = None;
                self.draw(gfx, pinned);
                return None;
            }
            Act::Letter(c) => {
                if let Some((_, y)) = self.letters.iter().find(|(l, _)| *l == c) {
                    self.scroll = y.min(self.max_scroll);
                    self.draw(gfx, pinned);
                }
                return None;
            }
            _ => {}
        }
        if matches!(act, Act::Restart | Act::Shutdown) && self.confirm.as_ref() != Some(&act) {
            self.confirm = Some(act);
            self.draw(gfx, pinned);
            return None;
        }
        Some(act)
    }

    fn icon_for(&mut self, gfx: &Gfx, id: &str) -> Option<ID2D1Bitmap1> {
        // Ask the shell for a larger image and let the GPU scale it down smoothly:
        // small sizes from the shell are often blocky resamples of big icons.
        self.icons
            .entry(id.to_string())
            .or_insert_with(|| app_icon(gfx, id, 64))
            .clone()
    }

    fn file_icon(&mut self, gfx: &Gfx, path: &str) -> Option<ID2D1Bitmap1> {
        self.icons
            .entry(format!("file:{path}"))
            .or_insert_with(|| path_icon(gfx, path, 64))
            .clone()
    }

    /// The search results: a sum, apps, Windows settings and recent files.
    fn results(&mut self, gfx: &Gfx, index: &Option<Vec<Entry>>) -> Vec<Row> {
        let q = self.query.clone();
        let mut rows = Vec::new();
        if let Some(v) = crate::quick::calc(&q) {
            let text = crate::quick::format_number(v);
            rows.push(Row {
                at: None,
                act: Act::Copy(text.clone()),
                title: format!("= {text}"),
                kind: "Intro copia el resultado",
                hint: String::new(),
                icon: Icon::Calc,
            });
            return rows;
        }
        if let Some(entries) = index {
            let names: Vec<String> = entries
                .iter()
                .map(|e| self.shown_name(&e.id, &e.name))
                .collect();
            let refs: Vec<&str> = names.iter().map(String::as_str).collect();
            for i in search::rank(&refs, &q, 5) {
                let e = &entries[i];
                let icon = self.icon_for(gfx, &e.id);
                rows.push(Row {
                    at: None,
                    act: Act::App(e.id.clone(), e.name.clone()),
                    title: names[i].clone(),
                    kind: "App",
                    hint: String::new(),
                    icon: Icon::Bitmap(icon),
                });
            }
        }
        for i in crate::quick::settings_matching(&q, 2) {
            let (name, _, uri) = crate::quick::SETTINGS[i];
            rows.push(Row {
                at: None,
                act: Act::Setting(uri),
                title: name.to_string(),
                kind: "Ajuste de Windows",
                hint: String::new(),
                icon: Icon::Glyph("\u{E713}"),
            });
        }
        let names: Vec<&str> = self.files.iter().map(|f| f.name.as_str()).collect();
        let hits = search::rank(&names, &q, 3);
        for i in hits {
            let f = self.files[i].clone();
            let icon = self.file_icon(gfx, &f.path);
            rows.push(Row {
                at: None,
                act: Act::File(f.path.clone()),
                title: f.name.clone(),
                kind: "Archivo reciente",
                hint: age_text(f.age),
                icon: Icon::Bitmap(icon),
            });
        }
        rows.truncate(MAX_RESULTS);
        rows
    }

    /// Lays out the current content into `items` and paints it.
    pub fn draw(&mut self, gfx: &Gfx, pinned: &[PinnedApp]) {
        if !self.open || self.surface.is_none() {
            return;
        }
        let searching = !self.query.trim().is_empty() && self.edit.is_none();
        let index = self.index.lock().ok().and_then(|g| g.clone());
        let scale = self.scale;
        let p = move |v: f32| (v * scale).round();
        let (w, h) = (p(W), p(H));
        let (l, r) = (p(PAD), w - p(PAD));
        let foot = h - p(PAD) - p(36.0);
        let mut items: Vec<Item> = Vec::new();
        let mut view = View::default();
        let keys: Vec<String> = pinned.iter().map(pin_key).collect();

        // Header toggle: "Todas las apps" / "Inicio".
        let tab_r = rect(r - p(118.0), p(PAD + 6.0), r, p(PAD + 34.0));
        if searching {
            let rows = self.results(gfx, &index);
            let mut y = p(CONTENT_TOP);
            view.labels.push(("RESULTADOS".into(), y, None));
            y += p(22.0);
            for row in rows {
                items.push(Item {
                    r: rect(l, y, r, y + p(48.0)),
                    act: row.act.clone(),
                });
                view.rows.push(row);
                y += p(50.0);
            }
            if items.is_empty() {
                view.empty = Some(if index.is_none() {
                    "Cargando apps…"
                } else {
                    "Nada con ese nombre."
                });
            }
            self.n_list = items.len();
        } else if self.tab_all {
            // Letters to jump, then the whole list.
            let entries = index.clone().unwrap_or_default();
            let mut named: Vec<(String, &Entry)> = entries
                .iter()
                .map(|e| (self.shown_name(&e.id, &e.name), e))
                .collect();
            named.sort_by_key(|(n, _)| search::normalize(n));
            let mut letters: Vec<(char, f32)> = Vec::new();
            let row_h = p(ROW_H);
            let mut list_y = 0.0;
            let mut list: Vec<Line> = Vec::new();
            for (name, e) in &named {
                let c = letter_of(name);
                if letters.last().is_none_or(|(x, _)| *x != c) {
                    letters.push((c, list_y));
                    list.push(Line::Letter(c));
                    list_y += p(26.0);
                }
                list.push(Line::App {
                    id: e.id.clone(),
                    name: e.name.clone(),
                    shown: name.clone(),
                });
                list_y += row_h;
            }
            // Letter buttons.
            let (bs, gap) = (p(22.0), p(4.0));
            let mut bx = l;
            let mut by = p(CONTENT_TOP);
            for (c, _) in &letters {
                if bx + bs > r {
                    bx = l;
                    by += bs + gap;
                }
                items.push(Item {
                    r: rect(bx, by, bx + bs, by + bs),
                    act: Act::Letter(*c),
                });
                bx += bs + gap;
            }
            let top = by + bs + p(10.0);
            let bottom = foot - p(12.0);
            self.max_scroll = (list_y - (bottom - top)).max(0.0);
            self.scroll = self.scroll.min(self.max_scroll);
            self.letters = letters;
            view.list_clip = Some((top, bottom));
            let mut y = top - self.scroll;
            for line in list {
                match line {
                    Line::Letter(c) => {
                        if y + p(26.0) > top && y < bottom {
                            view.labels.push((c.to_string(), y + p(4.0), None));
                        }
                        y += p(26.0);
                    }
                    Line::App { id, name, shown } => {
                        if y + row_h > top && y < bottom {
                            let icon = self.icon_for(gfx, &id);
                            items.push(Item {
                                // Clipped, so a half-hidden row can't take clicks
                                // meant for the letters or the footer.
                                r: rect(l, y.max(top), r, (y + row_h - p(2.0)).min(bottom)),
                                act: Act::App(id, name),
                            });
                            view.rows.push(Row {
                                at: Some(rect(l, y, r, y + row_h - p(2.0))),
                                act: Act::Tab,
                                title: shown,
                                kind: "",
                                hint: String::new(),
                                icon: Icon::Bitmap(icon),
                            });
                        }
                        y += row_h;
                    }
                }
            }
            if entries.is_empty() {
                view.empty = Some("Cargando apps…");
            }
            self.n_list = items.len();
        } else {
            // Home: pinned tiles (and groups), an open group, recent apps and files.
            let tiles = self.prefs.tiles(&keys);
            let mut y = p(CONTENT_TOP);
            if !tiles.is_empty() {
                view.labels.push((
                    "FIJADAS".into(),
                    y,
                    Some("Suelta una app sobre otra para agruparlas"),
                ));
                y += p(22.0);
                let cw = (r - l) / COLS as f32;
                for (i, t) in tiles.iter().take(COLS * 2).enumerate() {
                    let (cx, cy) = ((i % COLS) as f32, (i / COLS) as f32);
                    let x0 = l + cx * cw;
                    let y0 = y + cy * p(TILE_H + 4.0);
                    let act = match t {
                        crate::drawer::Tile::App(i) => Act::Pinned(*i),
                        crate::drawer::Tile::Group(g, _) => Act::Group(*g),
                    };
                    items.push(Item {
                        r: rect(x0 + p(2.0), y0, x0 + cw - p(2.0), y0 + p(TILE_H)),
                        act,
                    });
                }
                view.tiles = tiles.into_iter().take(COLS * 2).collect();
                y += p(TILE_H + 4.0) * view.tiles.len().div_ceil(COLS) as f32 + p(4.0);
            }
            // The open group: its apps and "Abrir las N".
            if let Some(g) = self.open_group
                && let Some(members) = view.tiles.iter().find_map(|t| match t {
                    crate::drawer::Tile::Group(x, m) if *x == g => Some(m.clone()),
                    _ => None,
                })
            {
                let bar = rect(l, y, r, y + p(50.0));
                view.group_bar = Some((g, bar));
                let mut x = bar.left + p(12.0) + p(100.0);
                for &m in &members {
                    if x + p(32.0) > bar.right - p(120.0) {
                        break;
                    }
                    items.push(Item {
                        r: rect(x, bar.top + p(9.0), x + p(32.0), bar.top + p(41.0)),
                        act: Act::Pinned(m),
                    });
                    x += p(38.0);
                }
                items.push(Item {
                    r: rect(
                        bar.right - p(110.0),
                        bar.top + p(11.0),
                        bar.right - p(10.0),
                        bar.bottom - p(11.0),
                    ),
                    act: Act::PinnedMany(members.clone()),
                });
                view.group_members = members;
                y = bar.bottom + p(12.0);
            }
            // Recent apps (left) and recent files (right).
            let rows_fit = (((foot - p(12.0)) - (y + p(22.0))) / p(ROW_H))
                .floor()
                .max(0.0) as usize;
            let rows_fit = rows_fit.min(4);
            if rows_fit > 0 {
                let mid = (l + r) / 2.0;
                let recents: Vec<Entry> = self
                    .recents
                    .iter()
                    .filter(|e| {
                        index
                            .as_ref()
                            .is_none_or(|ix| ix.iter().any(|x| x.id == e.id))
                    })
                    .take(rows_fit)
                    .cloned()
                    .collect();
                let files: Vec<RecentFile> = self.files.iter().take(rows_fit).cloned().collect();
                if !recents.is_empty() {
                    view.labels.push(("APPS RECIENTES".into(), y, None));
                }
                if !files.is_empty() {
                    view.labels_right
                        .push(("ARCHIVOS RECIENTES".into(), mid + p(7.0), y));
                }
                let ry = y + p(22.0);
                for (i, e) in recents.into_iter().enumerate() {
                    let yy = ry + p(ROW_H) * i as f32;
                    let icon = self.icon_for(gfx, &e.id);
                    items.push(Item {
                        r: rect(l, yy, mid - p(7.0), yy + p(ROW_H - 2.0)),
                        act: Act::App(e.id.clone(), e.name.clone()),
                    });
                    view.side_rows.push(Row {
                        at: None,
                        act: Act::Tab,
                        title: self.shown_name(&e.id, &e.name),
                        kind: "",
                        hint: String::new(),
                        icon: Icon::Bitmap(icon),
                    });
                }
                for (i, f) in files.into_iter().enumerate() {
                    let yy = ry + p(ROW_H) * i as f32;
                    let icon = self.file_icon(gfx, &f.path);
                    items.push(Item {
                        r: rect(mid + p(7.0), yy, r, yy + p(ROW_H - 2.0)),
                        act: Act::File(f.path.clone()),
                    });
                    view.side_rows.push(Row {
                        at: None,
                        act: Act::Tab,
                        title: f.name.clone(),
                        kind: "",
                        hint: age_text(f.age),
                        icon: Icon::Bitmap(icon),
                    });
                }
            }
            self.n_list = 0;
        }
        let n_content = items.len();
        items.push(Item {
            r: tab_r,
            act: Act::Tab,
        });
        let acts = [
            Act::Shutdown,
            Act::Restart,
            Act::Sleep,
            Act::Lock,
            Act::Settings,
        ];
        for (i, act) in acts.iter().enumerate() {
            let x1 = r - i as f32 * p(40.0);
            items.push(Item {
                r: rect(x1 - p(36.0), foot, x1, foot + p(36.0)),
                act: act.clone(),
            });
        }
        if !searching {
            // Content items are clickable but not keyboard-selectable.
            self.n_list = if self.tab_all { n_content } else { 0 };
        }
        self.items = items;
        self.n_content = n_content;
        view.n_content = n_content;
        if self.sel.is_some_and(|s| s >= self.n_list) {
            self.sel = self.n_list.checked_sub(1);
        }
        if self.hover.is_some_and(|s| s >= self.items.len()) {
            self.hover = None;
        }

        let Some(s) = &self.surface else { return };
        let res = gfx.draw(s, |dc| {
            if let Err(e) = self.paint(gfx, dc, w, h, searching, pinned, &view) {
                crate::log!("Error al pintar el lanzador: {e}");
            }
        });
        if let Err(e) = res {
            crate::log!("Error al dibujar el lanzador: {e}");
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn paint(
        &self,
        gfx: &Gfx,
        dc: &ID2D1DeviceContext,
        w: f32,
        h: f32,
        searching: bool,
        pinned: &[PinnedApp],
        view: &View,
    ) -> Result<()> {
        let p = |v: f32| (v * self.scale).round();
        let text = gfx.brush(th::text(1.0))?;
        let dim = gfx.brush(th::soft(1.0))?;
        let faint = gfx.brush(th::faint(1.0))?;
        let hover = gfx.brush(th::ink(0.07))?;
        let well = gfx.brush(th::ink(0.05))?;
        let selected = gfx.brush(th::accent(0.16))?;
        let accent = gfx.brush(th::accent(1.0))?;
        let on_accent = gfx.brush(th::on_accent(1.0))?;
        let draw_text =
            |s: &str, f: &IDWriteTextFormat, r: D2D_RECT_F, b: &ID2D1SolidColorBrush| {
                let t: Vec<u16> = s.encode_utf16().collect();
                unsafe {
                    dc.DrawText(
                        &t,
                        f,
                        &r,
                        b,
                        D2D1_DRAW_TEXT_OPTIONS_CLIP | D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT,
                        DWRITE_MEASURING_MODE_NATURAL,
                    );
                }
            };
        let trimmed = |size: f32, weight: DWRITE_FONT_WEIGHT| -> Result<IDWriteTextFormat> {
            let f = gfx.text_format(size, weight)?;
            unsafe {
                let sign = gfx.dwrite.CreateEllipsisTrimmingSign(&f)?;
                let trim = DWRITE_TRIMMING {
                    granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
                    ..Default::default()
                };
                f.SetTrimming(&trim, &sign)?;
            }
            Ok(f)
        };
        let draw_icon_a =
            |bmp: &Option<ID2D1Bitmap1>, name: &str, r: D2D_RECT_F, alpha: f32| -> Result<()> {
                unsafe {
                    match bmp {
                        Some(b) => dc.DrawBitmap(
                            b,
                            Some(&r),
                            alpha,
                            D2D1_INTERPOLATION_MODE_HIGH_QUALITY_CUBIC,
                            None,
                            None,
                        ),
                        None => {
                            dc.FillRoundedRectangle(&rrect(r, (r.right - r.left) / 4.0), &hover);
                            let f = gfx.text_format(
                                (r.right - r.left) * 0.45,
                                DWRITE_FONT_WEIGHT_SEMI_BOLD,
                            )?;
                            f.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;
                            let letter: String =
                                name.chars().take(1).collect::<String>().to_uppercase();
                            draw_text(&letter, &f, r, &text);
                        }
                    }
                }
                Ok(())
            };
        let draw_icon =
            |bmp: &Option<ID2D1Bitmap1>, name: &str, r: D2D_RECT_F| draw_icon_a(bmp, name, r, 1.0);
        let (l, r) = (p(PAD), w - p(PAD));
        let t = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };

        unsafe {
            // Panel.
            let panel = rect(0.5, 0.5, w - 0.5, h - 0.5);
            dc.FillRoundedRectangle(&rrect(panel, p(18.0)), &gfx.brush(th::surface(0.98))?);
            // A soft glow of the accent (the wallpaper's colour) behind the greeting.
            let rt: &ID2D1RenderTarget = dc;
            let stops = rt.CreateGradientStopCollection(
                &[
                    D2D1_GRADIENT_STOP {
                        position: 0.0,
                        color: th::accent(0.26),
                    },
                    D2D1_GRADIENT_STOP {
                        position: 1.0,
                        color: th::accent(0.0),
                    },
                ],
                D2D1_GAMMA_2_2,
                D2D1_EXTEND_MODE_CLAMP,
            )?;
            let glow = dc.CreateRadialGradientBrush(
                &D2D1_RADIAL_GRADIENT_BRUSH_PROPERTIES {
                    center: v(p(90.0), p(20.0)),
                    gradientOriginOffset: v(0.0, 0.0),
                    radiusX: p(220.0),
                    radiusY: p(130.0),
                },
                None,
                &stops,
            )?;
            dc.FillRoundedRectangle(&rrect(panel, p(18.0)), &glow);
            dc.DrawRoundedRectangle(
                &rrect(panel, p(18.0)),
                &gfx.brush(th::ink(0.08))?,
                1.0,
                None,
            );

            // Greeting: initial, hello, date, time and the next event.
            let ar = rect(l, p(PAD), l + p(40.0), p(PAD + 40.0));
            dc.FillEllipse(
                &D2D1_ELLIPSE {
                    point: v((ar.left + ar.right) / 2.0, (ar.top + ar.bottom) / 2.0),
                    radiusX: p(20.0),
                    radiusY: p(20.0),
                },
                &accent,
            );
            let initial_f = gfx.text_format(p(17.0), DWRITE_FONT_WEIGHT_BOLD)?;
            initial_f.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;
            let initial: String = self.user.chars().take(1).collect::<String>().to_uppercase();
            draw_text(
                if initial.is_empty() { "☺" } else { &initial },
                &initial_f,
                ar,
                &on_accent,
            );
            let hello_f = trimmed(p(17.0), DWRITE_FONT_WEIGHT_SEMI_BOLD)?;
            let hello = if self.user.is_empty() {
                greeting(t.wHour).to_string()
            } else {
                format!("{}, {}", greeting(t.wHour), self.user)
            };
            let tx = ar.right + p(12.0);
            draw_text(
                &hello,
                &hello_f,
                rect(tx, p(PAD - 1.0), r - p(128.0), p(PAD + 22.0)),
                &text,
            );
            let sub_f = trimmed(p(12.0), DWRITE_FONT_WEIGHT_NORMAL)?;
            let today = (t.wYear as i32, t.wMonth as u32, t.wDay as u32);
            let wd = crate::events::WEEKDAYS
                [crate::calendar::weekday(today.0, today.1, today.2) as usize % 7];
            let month: String = crate::calendar::MONTHS[(today.1 as usize).saturating_sub(1) % 12]
                .chars()
                .take(3)
                .collect::<String>()
                .to_lowercase();
            let mut wd_cap = wd.chars();
            let wd: String = match wd_cap.next() {
                Some(c) => c.to_uppercase().chain(wd_cap).collect(),
                None => String::new(),
            };
            let mut sub = format!(
                "{wd} {} de {month} · {}",
                today.2,
                crate::events::time_12(t.wHour as u32 * 60 + t.wMinute as u32)
            );
            if let Some(a) = &self.agenda {
                sub.push_str(&format!(" · Próximo: {a}"));
            }
            draw_text(
                &sub,
                &sub_f,
                rect(tx, p(PAD + 21.0), r - p(128.0), p(PAD + 40.0)),
                &dim,
            );

            // "Todas las apps" / "Inicio".
            let tab_i = view.n_content;
            let tab_r = self.items[tab_i].r;
            if self.tab_all || self.hover == Some(tab_i) {
                dc.FillRoundedRectangle(&rrect(tab_r, p(9.0)), &selected);
            } else {
                dc.FillRoundedRectangle(&rrect(tab_r, p(9.0)), &well);
            }
            let tab_f = gfx.text_format(p(12.0), DWRITE_FONT_WEIGHT_SEMI_BOLD)?;
            tab_f.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;
            draw_text(
                if self.tab_all {
                    "‹ Inicio"
                } else {
                    "Todas las apps"
                },
                &tab_f,
                tab_r,
                &text,
            );

            // Note of the day.
            let note_y = p(PAD + 46.0);
            if let Some(n) = &self.note {
                let nf = trimmed(p(12.0), DWRITE_FONT_WEIGHT_NORMAL)?;
                draw_text(
                    "✨",
                    &nf,
                    rect(l + p(2.0), note_y, l + p(22.0), note_y + p(20.0)),
                    &text,
                );
                draw_text(n, &nf, rect(l + p(24.0), note_y, r, note_y + p(20.0)), &dim);
            }

            // Search box (or the new name being typed).
            let sb = rect(l, p(PAD + 72.0), r, p(PAD + 114.0));
            dc.FillRoundedRectangle(&rrect(sb, p(12.0)), &gfx.brush(th::ink(0.06))?);
            dc.DrawRoundedRectangle(
                &rrect(sb, p(12.0)),
                &gfx.brush(th::accent(0.45))?,
                1.0,
                None,
            );
            let (mx, my) = (sb.left + p(21.0), (sb.top + sb.bottom) / 2.0 - p(1.0));
            if self.edit.is_some() {
                let icons = gfx.icon_format(p(13.0))?;
                draw_text(
                    "\u{E70F}",
                    &icons,
                    rect(sb.left + p(10.0), sb.top, sb.left + p(32.0), sb.bottom),
                    &dim,
                );
            } else {
                dc.DrawEllipse(
                    &D2D1_ELLIPSE {
                        point: v(mx, my),
                        radiusX: p(5.5),
                        radiusY: p(5.5),
                    },
                    &dim,
                    p(1.6),
                    None,
                );
                dc.DrawLine(
                    v(mx + p(4.0), my + p(4.0)),
                    v(mx + p(8.0), my + p(8.0)),
                    &dim,
                    p(1.6),
                    None,
                );
            }
            let f15 = gfx.text_format(p(15.0), DWRITE_FONT_WEIGHT_NORMAL)?;
            let tx = sb.left + p(40.0);
            let box_r = rect(tx, sb.top, sb.right - p(12.0), sb.bottom);
            let (typed, placeholder) = match &self.edit {
                Some(Edit::App { shown, .. }) => (
                    &self.edit_text,
                    format!("Nombre para «{shown}» (vacío = el de siempre)"),
                ),
                Some(Edit::Group(_)) => (&self.edit_text, "Nombre del grupo".to_string()),
                None => (
                    &self.query,
                    "Busca apps, archivos, ajustes o haz cuentas".to_string(),
                ),
            };
            if typed.is_empty() {
                draw_text(&placeholder, &f15, box_r, &dim);
            } else {
                draw_text(typed, &f15, box_r, &text);
            }
            let cx = (tx + gfx.text_width(typed, &f15)).min(box_r.right);
            dc.DrawLine(
                v(cx + 1.0, my - p(9.0)),
                v(cx + 1.0, my + p(10.0)),
                &accent,
                p(1.5),
                None,
            );
            if self.edit.is_some() {
                let hint_f = gfx.text_format(p(11.0), DWRITE_FONT_WEIGHT_NORMAL)?;
                hint_f.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_TRAILING)?;
                draw_text(
                    "Intro guarda · Esc cancela",
                    &hint_f,
                    rect(tx, sb.top, sb.right - p(12.0), sb.bottom),
                    &faint,
                );
            }

            // Section labels.
            let f11 = gfx.text_format(p(11.0), DWRITE_FONT_WEIGHT_SEMI_BOLD)?;
            let f11r = gfx.text_format(p(11.0), DWRITE_FONT_WEIGHT_NORMAL)?;
            f11r.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_TRAILING)?;
            if let Some((top, bottom)) = view.list_clip {
                dc.PushAxisAlignedClip(&rect(0.0, top, w, bottom), D2D1_ANTIALIAS_MODE_ALIASED);
            }
            for (t, y, right) in &view.labels {
                draw_text(t, &f11, rect(l + p(6.0), *y, r, *y + p(18.0)), &dim);
                if let Some(rt) = right {
                    draw_text(rt, &f11r, rect(l, *y, r - p(4.0), *y + p(18.0)), &faint);
                }
            }
            for (t, x, y) in &view.labels_right {
                draw_text(t, &f11, rect(*x + p(6.0), *y, r, *y + p(18.0)), &dim);
            }

            let f13 = trimmed(p(13.0), DWRITE_FONT_WEIGHT_NORMAL)?;
            let f14 = trimmed(p(14.0), DWRITE_FONT_WEIGHT_SEMI_BOLD)?;
            let f11k = trimmed(p(11.0), DWRITE_FONT_WEIGHT_NORMAL)?;
            let fname = gfx.text_format(p(11.0), DWRITE_FONT_WEIGHT_NORMAL)?;
            fname.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;
            let when_f = gfx.text_format(p(10.0), DWRITE_FONT_WEIGHT_NORMAL)?;
            when_f.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_TRAILING)?;
            let glyphs = gfx.icon_format(p(15.0))?;
            let calc_f = gfx.text_format(p(20.0), DWRITE_FONT_WEIGHT_SEMI_BOLD)?;
            calc_f.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;

            let mut list_row = 0;
            let mut side_row = 0;
            let mut tile_i = 0;
            for (i, it) in self.items.iter().take(view.n_content).enumerate() {
                let rr = it.r;
                let is_sel = searching && self.sel == Some(i);
                let is_drop = self.drop_on == Some(i);
                let is_src = self.dragging && self.press.is_some_and(|(s, ..)| s == i);
                if is_sel {
                    dc.FillRoundedRectangle(&rrect(rr, p(10.0)), &selected);
                } else if is_drop {
                    dc.FillRoundedRectangle(&rrect(rr, p(12.0)), &selected);
                    dc.DrawRoundedRectangle(&rrect(rr, p(12.0)), &accent, p(1.5), None);
                } else if self.hover == Some(i)
                    && !self.dragging
                    && !matches!(it.act, Act::Letter(_))
                {
                    dc.FillRoundedRectangle(&rrect(rr, p(10.0)), &hover);
                }
                match &it.act {
                    Act::Letter(c) => {
                        let b = if self.hover == Some(i) {
                            &selected
                        } else {
                            &well
                        };
                        dc.FillRoundedRectangle(&rrect(rr, p(6.0)), b);
                        draw_text(&c.to_string(), &fname, rr, &text);
                    }
                    _ if searching || self.tab_all => {
                        let Some(row) = view.rows.get(list_row) else {
                            continue;
                        };
                        list_row += 1;
                        let rr = row.at.unwrap_or(rr);
                        let big = searching;
                        let s = if big { p(32.0) } else { p(24.0) };
                        let cy = (rr.top + rr.bottom) / 2.0;
                        let ir = rect(
                            rr.left + p(10.0),
                            cy - s / 2.0,
                            rr.left + p(10.0) + s,
                            cy + s / 2.0,
                        );
                        match &row.icon {
                            Icon::Bitmap(b) => draw_icon(b, &row.title, ir)?,
                            Icon::Glyph(g) => {
                                dc.FillRoundedRectangle(&rrect(ir, s / 3.5), &well);
                                draw_text(g, &glyphs, ir, &text);
                            }
                            Icon::Calc => {
                                dc.FillRoundedRectangle(&rrect(ir, s / 3.5), &selected);
                                draw_text("=", &calc_f, ir, &accent);
                            }
                        }
                        let tx = ir.right + p(12.0);
                        if big {
                            draw_text(
                                &row.title,
                                &f14,
                                rect(tx, rr.top + p(6.0), rr.right - p(70.0), cy + p(2.0)),
                                &text,
                            );
                            draw_text(
                                row.kind,
                                &f11k,
                                rect(tx, cy, rr.right - p(70.0), rr.bottom - p(5.0)),
                                &faint,
                            );
                            let hint = if is_sel { "Intro" } else { row.hint.as_str() };
                            draw_text(
                                hint,
                                &when_f,
                                rect(rr.right - p(90.0), rr.top, rr.right - p(12.0), rr.bottom),
                                &dim,
                            );
                        } else {
                            draw_text(
                                &row.title,
                                &f13,
                                rect(tx, rr.top, rr.right - p(10.0), rr.bottom),
                                &text,
                            );
                        }
                    }
                    Act::Pinned(_) | Act::Group(_)
                        if tile_i < view.tiles.len() && rr.bottom - rr.top > p(60.0) =>
                    {
                        let tile = &view.tiles[tile_i];
                        tile_i += 1;
                        let alpha = if is_src { 0.4 } else { 1.0 };
                        let s = p(40.0);
                        let cx = (rr.left + rr.right) / 2.0;
                        let ir = rect(
                            cx - s / 2.0,
                            rr.top + p(8.0),
                            cx + s / 2.0,
                            rr.top + p(8.0) + s,
                        );
                        let name = match tile {
                            crate::drawer::Tile::App(k) => {
                                let app = &pinned[*k];
                                draw_icon_a(&app.icon, &app.name, ir, alpha)?;
                                self.shown_name(&pin_key(app), &app.name)
                            }
                            crate::drawer::Tile::Group(g, members) => {
                                let open = self.open_group == Some(*g);
                                dc.FillRoundedRectangle(
                                    &rrect(ir, p(12.0)),
                                    if open { &selected } else { &well },
                                );
                                let ms = p(15.0);
                                for (k, m) in members.iter().take(4).enumerate() {
                                    let (gx, gy) = ((k % 2) as f32, (k / 2) as f32);
                                    let mr = rect(
                                        ir.left + p(4.0) + gx * (ms + p(2.0)),
                                        ir.top + p(4.0) + gy * (ms + p(2.0)),
                                        ir.left + p(4.0) + gx * (ms + p(2.0)) + ms,
                                        ir.top + p(4.0) + gy * (ms + p(2.0)) + ms,
                                    );
                                    if let Some(app) = pinned.get(*m) {
                                        draw_icon(&app.icon, &app.name, mr)?;
                                    }
                                }
                                self.prefs
                                    .grupos
                                    .get(*g)
                                    .map(|x| x.nombre.clone())
                                    .unwrap_or_default()
                            }
                        };
                        let (a, b) = crate::quick::two_lines(&name, 14);
                        let ty = ir.bottom + p(5.0);
                        draw_text(
                            &a,
                            &fname,
                            rect(rr.left + p(2.0), ty, rr.right - p(2.0), ty + p(14.0)),
                            &text,
                        );
                        if !b.is_empty() {
                            draw_text(
                                &b,
                                &fname,
                                rect(
                                    rr.left + p(2.0),
                                    ty + p(14.0),
                                    rr.right - p(2.0),
                                    ty + p(28.0),
                                ),
                                &text,
                            );
                        }
                    }
                    Act::Pinned(m)
                        if view.group_bar.is_some() && view.group_members.contains(m) =>
                    {
                        if let Some(app) = pinned.get(*m) {
                            let k = p(2.0);
                            draw_icon(
                                &app.icon,
                                &app.name,
                                rect(rr.left + k, rr.top + k, rr.right - k, rr.bottom - k),
                            )?;
                        }
                    }
                    Act::PinnedMany(m) => {
                        dc.FillRoundedRectangle(&rrect(rr, p(8.0)), &accent);
                        let bf = gfx.text_format(p(12.0), DWRITE_FONT_WEIGHT_SEMI_BOLD)?;
                        bf.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;
                        let label = if m.len() == 2 {
                            "Abrir las 2".to_string()
                        } else {
                            format!("Abrir las {}", m.len())
                        };
                        draw_text(&label, &bf, rr, &on_accent);
                    }
                    _ => {
                        // Recent apps and files.
                        let Some(row) = view.side_rows.get(side_row) else {
                            continue;
                        };
                        side_row += 1;
                        let s = p(24.0);
                        let cy = (rr.top + rr.bottom) / 2.0;
                        let ir = rect(
                            rr.left + p(8.0),
                            cy - s / 2.0,
                            rr.left + p(8.0) + s,
                            cy + s / 2.0,
                        );
                        if let Icon::Bitmap(b) = &row.icon {
                            draw_icon(b, &row.title, ir)?;
                        }
                        let right = if row.hint.is_empty() {
                            rr.right - p(8.0)
                        } else {
                            rr.right - p(70.0)
                        };
                        draw_text(
                            &row.title,
                            &f13,
                            rect(ir.right + p(10.0), rr.top, right, rr.bottom),
                            &text,
                        );
                        if !row.hint.is_empty() {
                            draw_text(
                                &row.hint,
                                &when_f,
                                rect(right, rr.top, rr.right - p(8.0), rr.bottom),
                                &faint,
                            );
                        }
                    }
                }
            }
            if let Some((g, bar)) = view.group_bar {
                // Drawn after the items would cover them: draw the frame and the name only.
                let name = self
                    .prefs
                    .grupos
                    .get(g)
                    .map(|x| x.nombre.clone())
                    .unwrap_or_default();
                dc.DrawRoundedRectangle(
                    &rrect(bar, p(12.0)),
                    &gfx.brush(th::ink(0.10))?,
                    1.0,
                    None,
                );
                let gf = trimmed(p(12.0), DWRITE_FONT_WEIGHT_SEMI_BOLD)?;
                draw_text(
                    &name,
                    &gf,
                    rect(bar.left + p(14.0), bar.top, bar.left + p(108.0), bar.bottom),
                    &text,
                );
            }
            if let Some(msg) = view.empty {
                let y = p(CONTENT_TOP + 26.0);
                draw_text(msg, &f13, rect(l + p(8.0), y, r, y + p(40.0)), &dim);
            }
            if view.list_clip.is_some() {
                dc.PopAxisAlignedClip();
            }

            // Footer.
            let foot = h - p(PAD) - p(36.0);
            dc.DrawLine(
                v(l, foot - p(10.0)),
                v(r, foot - p(10.0)),
                &gfx.brush(th::ink(0.08))?,
                1.0,
                None,
            );
            let f12 = trimmed(p(12.0), DWRITE_FONT_WEIGHT_NORMAL)?;
            let (msg, brush) = match self.confirm {
                Some(Act::Restart) => ("Pulsa otra vez para reiniciar", gfx.brush(th::warn(1.0))?),
                Some(Act::Shutdown) => ("Pulsa otra vez para apagar", gfx.brush(th::warn(1.0))?),
                _ => ("Tip: escribe «=» para hacer cuentas", faint.clone()),
            };
            draw_text(
                msg,
                &f12,
                rect(l + p(6.0), foot, w - p(PAD + 210.0), foot + p(36.0)),
                &brush,
            );
            let stroke = gfx.brush(th::soft(1.0))?;
            let warn = gfx.brush(th::bad(0.35))?;
            for (i, it) in self.items.iter().enumerate().skip(view.n_content + 1) {
                let rr = it.r;
                if self.confirm.as_ref() == Some(&it.act) {
                    dc.FillRoundedRectangle(&rrect(rr, p(9.0)), &warn);
                } else if self.hover == Some(i) {
                    dc.FillRoundedRectangle(&rrect(rr, p(9.0)), &hover);
                }
                let (cx, cy) = ((rr.left + rr.right) / 2.0, (rr.top + rr.bottom) / 2.0);
                self.footer_icon(gfx, dc, &it.act, cx, cy, &stroke)?;
            }
        }
        Ok(())
    }

    fn footer_icon(
        &self,
        gfx: &Gfx,
        dc: &ID2D1DeviceContext,
        act: &Act,
        cx: f32,
        cy: f32,
        b: &ID2D1SolidColorBrush,
    ) -> Result<()> {
        let p = |v: f32| v * self.scale;
        let sw = p(1.6);
        let circle = |r: f32| D2D1_ELLIPSE {
            point: v(cx, cy),
            radiusX: r,
            radiusY: r,
        };
        unsafe {
            match act {
                Act::Settings => {
                    dc.DrawEllipse(&circle(p(6.0)), b, sw, None);
                    dc.DrawEllipse(&circle(p(2.2)), b, sw, None);
                    for k in 0..8 {
                        let a = k as f32 * std::f32::consts::FRAC_PI_4;
                        let (s, c) = a.sin_cos();
                        dc.DrawLine(
                            v(cx + c * p(6.0), cy + s * p(6.0)),
                            v(cx + c * p(8.0), cy + s * p(8.0)),
                            b,
                            sw,
                            None,
                        );
                    }
                }
                Act::Lock => {
                    let body = rect(cx - p(5.5), cy - p(1.0), cx + p(5.5), cy + p(7.0));
                    dc.DrawRoundedRectangle(&rrect(body, p(1.5)), b, sw, None);
                    let g = arc_path(gfx, cx, cy - p(3.0), p(3.5), 180.0, 360.0)?;
                    dc.DrawGeometry(&g, b, sw, None);
                    dc.DrawLine(
                        v(cx - p(3.5), cy - p(3.0)),
                        v(cx - p(3.5), cy - p(1.0)),
                        b,
                        sw,
                        None,
                    );
                    dc.DrawLine(
                        v(cx + p(3.5), cy - p(3.0)),
                        v(cx + p(3.5), cy - p(1.0)),
                        b,
                        sw,
                        None,
                    );
                }
                Act::Sleep => {
                    // Crescent moon: two arcs.
                    let g = arc_path(gfx, cx, cy, p(7.0), 60.0, 300.0)?;
                    dc.DrawGeometry(&g, b, sw, None);
                    let r = p(7.0);
                    let (s1, c1) = 60f32.to_radians().sin_cos();
                    let (s2, c2) = 300f32.to_radians().sin_cos();
                    let a = v(cx + c1 * r, cy + s1 * r);
                    let z = v(cx + c2 * r, cy + s2 * r);
                    let inner = quad_path(gfx, a, v(cx - p(1.0), cy), z)?;
                    dc.DrawGeometry(&inner, b, sw, None);
                }
                Act::Restart => {
                    let g = arc_path(gfx, cx, cy, p(6.5), 300.0, 600.0)?;
                    dc.DrawGeometry(&g, b, sw, None);
                    let (s, c) = 300f32.to_radians().sin_cos();
                    let tip = v(cx + c * p(6.5), cy + s * p(6.5));
                    dc.DrawLine(tip, v(tip.X - p(4.5), tip.Y - p(0.5)), b, sw, None);
                    dc.DrawLine(tip, v(tip.X + p(0.5), tip.Y + p(4.5)), b, sw, None);
                }
                Act::Shutdown => {
                    let g = arc_path(gfx, cx, cy + p(1.0), p(6.5), 300.0, 600.0)?;
                    dc.DrawGeometry(&g, b, sw, None);
                    dc.DrawLine(v(cx, cy - p(8.0)), v(cx, cy - p(1.0)), b, sw, None);
                }
                _ => {}
            }
        }
        Ok(())
    }
}

/// Circular arc from `a0` to `a1` degrees (clockwise on screen, 0 = right).
fn arc_path(gfx: &Gfx, cx: f32, cy: f32, r: f32, a0: f32, a1: f32) -> Result<ID2D1PathGeometry1> {
    let pt = |a: f32| {
        let (s, c) = a.to_radians().sin_cos();
        v(cx + c * r, cy + s * r)
    };
    unsafe {
        let geo = gfx.factory.CreatePathGeometry()?;
        let sink = geo.Open()?;
        sink.BeginFigure(pt(a0), D2D1_FIGURE_BEGIN_HOLLOW);
        sink.AddArc(&D2D1_ARC_SEGMENT {
            point: pt(a1),
            size: D2D_SIZE_F {
                width: r,
                height: r,
            },
            rotationAngle: 0.0,
            sweepDirection: D2D1_SWEEP_DIRECTION_CLOCKWISE,
            arcSize: if a1 - a0 > 180.0 {
                D2D1_ARC_SIZE_LARGE
            } else {
                D2D1_ARC_SIZE_SMALL
            },
        });
        sink.EndFigure(D2D1_FIGURE_END_OPEN);
        sink.Close()?;
        Ok(geo)
    }
}

fn quad_path(gfx: &Gfx, a: Vector2, ctrl: Vector2, z: Vector2) -> Result<ID2D1PathGeometry1> {
    unsafe {
        let geo = gfx.factory.CreatePathGeometry()?;
        let sink = geo.Open()?;
        sink.BeginFigure(a, D2D1_FIGURE_BEGIN_HOLLOW);
        sink.AddQuadraticBezier(&D2D1_QUADRATIC_BEZIER_SEGMENT {
            point1: ctrl,
            point2: z,
        });
        sink.EndFigure(D2D1_FIGURE_END_OPEN);
        sink.Close()?;
        Ok(geo)
    }
}

/// Brings `hwnd` to the front with keyboard focus. Windows only allows this to the
/// process that received the last input; if that fails, borrow the foreground
/// thread's input for a moment.
pub unsafe fn take_focus(hwnd: HWND) {
    unsafe {
        if SetForegroundWindow(hwnd).as_bool() {
            let _ = SetFocus(Some(hwnd));
            return;
        }
        let fg = GetForegroundWindow();
        let fg_thread = GetWindowThreadProcessId(fg, None);
        let me = GetCurrentThreadId();
        if fg_thread != 0 && fg_thread != me {
            let _ = AttachThreadInput(me, fg_thread, true);
            let _ = SetForegroundWindow(hwnd);
            let _ = SetFocus(Some(hwnd));
            let _ = AttachThreadInput(me, fg_thread, false);
        }
    }
}
