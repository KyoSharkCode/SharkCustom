//! State of the window and what each click or key does. Drawing is in `paint.rs`.
//! Anything that opens another window or runs its own message loop is left in
//! `effects`, and `main.rs` runs it once this state is free again.

use crate::batch::Mode;
use crate::field::{Field, Move};
use crate::gfx::{Gfx, Surface};
use crate::kit::{Kit, Rect, inside};
use crate::media::{Media, Stage};
use crate::model::{self, Dir, Entry, Grid, Kind, Selection, Sort};
use crate::ops::{self, Op, Undo};
use crate::settings::{self, Look, Settings};
use crate::shell;
use crate::theme;
use crate::worker::{self, Done, Drive, Mail, Pool, Preview, ThumbKey, Watch};
use crate::zips::{self, Job};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Direct2D::ID2D1Bitmap1;
use windows::Win32::Graphics::DirectWrite::IDWriteTextLayout;
use windows::Win32::Graphics::Gdi::InvalidateRect;
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::SetTimer;
use windows::core::HRESULT;

mod deep;
mod many;
mod tabs;

pub use deep::{Hunt, Weigh};
pub use many::Many;
pub use tabs::Tab;

pub const TOAST_TIMER: usize = 1;
pub const PLAY_TIMER: usize = 0x5F01;

pub const INSTALLED: &str = "Listo: SharkFiles ya está en tu menú Inicio";

#[derive(Clone, Debug, PartialEq)]
pub enum Act {
    Back,
    Forward,
    Crumb(PathBuf),
    Search,
    ClearSearch,
    View(&'static str),
    LookMenu,
    Minimize,
    Maximize,
    Close,
    Place(PathBuf),
    RecycleBin,
    Item(usize, usize),
    Blank(usize),
    Scroll(usize),
    SortBy(Sort),
    /// The orders in a menu, where the buttons do not fit.
    SortMenu,
    RenameField,
    /// Pane and tab.
    Tab(usize, usize),
    TabClose(usize, usize),
    TabNew(usize),
    Eject(PathBuf),
    /// Whether to look in the whole computer.
    Everywhere(usize, bool),
    Weigh(usize),
    WeighEnd(usize),
    ManyMode(Mode),
    ManyField(usize),
    ManyApply,
    Shelf,
    ShelfRemove(usize),
    ShelfMove,
    ShelfCopy,
    ToShelf,
    OpenQuick,
    /// Click outside a menu or panel.
    Dismiss,
    /// Inside a panel, on nothing in particular.
    Inert,
    Menu(usize),
    Theme(&'static str),
    Accent(&'static str),
    Folders(&'static str),
    /// Whether SharkFiles opens folders and Win+E.
    Default(bool),
    Install,
    /// "Ahora no" to installing it.
    NotNow,
    /// The slider for the size of the grid's pictures.
    IconSize,
    FolderColor(usize),
    FolderSymbol(&'static str),
    QuickText,
    /// Plays or pauses what the quick view shows.
    Play,
    /// Opens the quick view playing.
    PlayItem,
    /// The slider for the position, and the one for the volume.
    Seek,
    Volume,
    Mute,
    QuickCopy,
    QuickOpen,
    QuickExtract,
    QuickClose,
}

/// Things that need the window free (they open menus or dialogs).
pub enum Effect {
    Open(PathBuf),
    OpenWith(PathBuf),
    Properties(PathBuf),
    RecycleBin,
    Drag(Vec<PathBuf>),
    ShellMenu(Vec<PathBuf>, f32, f32),
    Minimize,
    Maximize,
    Close,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Cmd {
    Open,
    OpenWith,
    OpenOther,
    OpenTab,
    /// Goes to the folder of a result.
    Reveal,
    Weigh,
    Eject,
    Unpin,
    Undo,
    Quick,
    Cut,
    Copy,
    CopyPath,
    Paste,
    Rename,
    Shelf,
    ExtractHere,
    ExtractFolder,
    Pack,
    Pin,
    FolderLook,
    Trash,
    Properties,
    Shell,
    NewFolder,
    Refresh,
    Hidden,
    Sort(Sort),
}

pub struct MenuItem {
    pub label: &'static str,
    pub key: &'static str,
    pub cmd: Cmd,
    pub enabled: bool,
    pub checked: bool,
    /// Draws a line above it.
    pub group: bool,
}

pub enum Panel {
    None,
    Menu {
        items: Vec<MenuItem>,
        x: f32,
        y: f32,
    },
    Look,
    FolderLook(PathBuf),
    /// New names for several files.
    Many(Box<Many>),
    /// The first start: whether to install it.
    Install,
}

#[derive(Default)]
pub struct Pane {
    pub path: PathBuf,
    all: Vec<Entry>,
    /// What is on screen: filtered by the search and sorted.
    pub shown: Vec<Entry>,
    pub sel: Selection,
    pub scroll: f32,
    /// Titles between the files (by date or type) and the item each is before.
    pub sections: Vec<(usize, String)>,
    /// The tabs, if there are several, and which one is in front.
    pub tabs: Vec<Tab>,
    pub tab: usize,
    /// What the search found in the folders inside.
    pub deep: Vec<Entry>,
    pub hunt: Option<Hunt>,
    pub everywhere: bool,
    pub weigh: Option<Weigh>,
    /// Where to scroll once the folder is read.
    then_scroll: Option<f32>,
    /// Item to leave on top when the grid changes shape.
    pub keep: Option<usize>,
    pub loading: bool,
    pub error: Option<String>,
    pub query: Field,
    back: Vec<PathBuf>,
    forward: Vec<PathBuf>,
    seq: u64,
    watch: Option<Watch>,
    /// Item to select once the folder is read, and whether to rename it.
    select: Option<(PathBuf, bool)>,
    /// Set by the drawing code: view, grid (or rows) and content height.
    pub view: Rect,
    pub grid: Option<Grid>,
    pub content_h: f32,
}

pub struct Rename {
    pub pane: usize,
    pub path: PathBuf,
    pub field: Field,
}

pub enum Shown {
    Loading,
    Image(Option<ID2D1Bitmap1>, u32, u32),
    Text,
    Thumb(Option<ID2D1Bitmap1>),
    Nothing,
}

/// The quick view (space bar).
pub struct Quick {
    pub entry: Entry,
    pub shown: Shown,
    pub opened: Instant,
    seq: u64,
    pub text: Vec<u16>,
    pub cut: bool,
    pub layout: Option<(f32, IDWriteTextLayout)>,
    pub text_h: f32,
    pub view: Rect,
    pub scroll: f32,
    pub sel: (u32, u32),
    pub media: Option<Media>,
}

pub enum Cached<T> {
    Waiting,
    Ready(T),
}

pub struct PeekView {
    pub count: usize,
    pub pictures: Vec<ID2D1Bitmap1>,
}

enum Press {
    None,
    /// On an item: becomes a drag when the mouse moves.
    Item {
        x: f32,
        y: f32,
        /// It was already selected: a plain click leaves only it.
        single: Option<(usize, usize)>,
    },
    Band {
        pane: usize,
        keep: std::collections::BTreeSet<usize>,
    },
    Text,
    Field,
    IconSize,
    Seek,
    Volume,
    Scroll {
        pane: usize,
        y: f32,
        from: f32,
    },
}

pub struct App {
    pub hwnd: HWND,
    pub kit: Rc<Kit>,
    pub surface: Option<Surface>,
    pub scale: f32,
    /// Size in logical pixels.
    pub size: (f32, f32),
    pub maximized: bool,
    pub set: Settings,
    pub panes: [Pane; 2],
    pub active: usize,
    pub places: Vec<(&'static str, &'static str, PathBuf)>,
    pub drives: Vec<Drive>,
    pub mail: Mail,
    rx: Receiver<Done>,
    pub pool: Pool,
    pub thumbs: HashMap<ThumbKey, (Cached<Option<ID2D1Bitmap1>>, u64)>,
    pub peeks: HashMap<ThumbKey, (Cached<PeekView>, u64)>,
    pub frame: u64,
    pub hits: Vec<(Rect, Act)>,
    pub hover: Option<Act>,
    press: Press,
    /// Rubber band in the content of a pane: start and end.
    pub band: Option<(usize, f32, f32, f32, f32)>,
    /// Folders and Win+E open here.
    pub is_default: bool,
    pub installed: bool,
    pub search_focus: bool,
    pub rename: Option<Rename>,
    pub rename_box: Rect,
    /// Where the size slider runs, set by the drawing code.
    pub size_track: Rect,
    pub seek_track: Rect,
    pub volume_track: Rect,
    pub muted: bool,
    /// Where the video shows, until nothing is drawn over it any more.
    pub stage: Option<Rc<Stage>>,
    pub panel: Panel,
    pub quick: Option<Quick>,
    pub toast: Option<(String, bool)>,
    pub effects: Vec<Effect>,
    typed: (String, Instant),
    /// How to undo the last operations.
    past: Vec<Undo>,
    /// The folder a menu is about, when it is not the selection.
    target: PathBuf,
    /// Day the sections by date were made on.
    pub day: u32,
    /// Where the files being dragged would land.
    pub drop_hint: Option<Act>,
    seq: u64,
    /// Copies, moves... still going, and whether to close when they end.
    pub running: usize,
    pub closing: bool,
    /// Settings are not written while taking screenshots.
    pub test: bool,
}

/// How far along a slider `x` is, from 0 to 1.
fn along(track: &Rect, x: f32) -> f32 {
    ((x - track.left) / (track.right - track.left).max(1.0)).clamp(0.0, 1.0)
}

fn down(k: VIRTUAL_KEY) -> bool {
    unsafe { GetKeyState(k.0 as i32) < 0 }
}

pub fn thumb_key(e: &Entry, px: u32) -> ThumbKey {
    ThumbKey {
        path: e.path.clone(),
        modified: e.modified,
        px,
    }
}

impl App {
    pub fn new(
        hwnd: HWND,
        gfx: Rc<Gfx>,
        scale: f32,
        mail: Mail,
        rx: Receiver<Done>,
    ) -> windows::core::Result<App> {
        let set = Settings::load();
        let a = App {
            hwnd,
            kit: Rc::new(Kit::new(gfx)?),
            surface: None,
            scale,
            size: (1200.0, 760.0),
            maximized: false,
            set,
            panes: Default::default(),
            active: 0,
            places: shell::places(),
            drives: Vec::new(),
            pool: Pool::new(&mail),
            mail,
            rx,
            thumbs: HashMap::new(),
            peeks: HashMap::new(),
            frame: 0,
            hits: Vec::new(),
            hover: None,
            press: Press::None,
            band: None,
            is_default: crate::default::is_on(),
            installed: crate::install::is_installed(),
            search_focus: false,
            rename: None,
            rename_box: Rect::default(),
            size_track: Rect::default(),
            seek_track: Rect::default(),
            volume_track: Rect::default(),
            muted: false,
            stage: None,
            panel: Panel::None,
            quick: None,
            toast: None,
            effects: Vec::new(),
            typed: (String::new(), Instant::now()),
            past: Vec::new(),
            target: PathBuf::new(),
            day: 0,
            drop_hint: None,
            seq: 0,
            running: 0,
            closing: false,
            test: false,
        };
        a.apply_theme();
        worker::drives_async(&a.mail);
        Ok(a)
    }

    pub fn save(&self) {
        if !self.test {
            self.set.save();
        }
    }

    pub fn redraw(&self) {
        unsafe {
            let _ = InvalidateRect(Some(self.hwnd), None, false);
        }
    }

    pub fn say(&mut self, text: impl Into<String>, error: bool) {
        self.toast = Some((text.into(), error));
        unsafe { SetTimer(Some(self.hwnd), TOAST_TIMER, 4500, None) };
        self.redraw();
    }

    /// Theme and accent: ours if chosen, else SharkCustom's.
    pub fn apply_theme(&self) {
        let (mut tema, mut color) = settings::sharkcustom();
        if self.set.tema != "sharkcustom" {
            tema = self.set.tema.clone();
        }
        if self.set.color != "sharkcustom" {
            color = self.set.color.clone();
        }
        let light = match tema.as_str() {
            "claro" => true,
            "windows" => crate::wallpaper::windows_light(),
            _ => false,
        };
        let fixed = settings::parse_hex(&color);
        let accent = fixed
            .or_else(theme::wallpaper)
            .unwrap_or(theme::DEFAULT_ACCENT);
        theme::set(theme::Palette::new(light, accent, true));
    }

    // ---------- Folders ----------

    pub fn pane(&mut self) -> &mut Pane {
        &mut self.panes[self.active]
    }

    fn next_seq(&mut self) -> u64 {
        self.seq += 1;
        self.seq
    }

    /// Goes to a folder; `record` keeps the current one for "back".
    pub fn go(&mut self, pane: usize, path: PathBuf, record: bool) {
        let p = &mut self.panes[pane];
        if record && !p.path.as_os_str().is_empty() && !model::same_path(&p.path, &path) {
            p.back.push(std::mem::take(&mut p.path));
            p.forward.clear();
        }
        p.path = path;
        p.all.clear();
        p.shown.clear();
        p.sel = Selection::default();
        p.scroll = 0.0;
        p.query = Field::default();
        p.deep.clear();
        p.hunt = None;
        p.then_scroll = None;
        p.error = None;
        p.loading = true;
        self.search_focus = false;
        self.rename = None;
        self.pool.clear();
        self.thumbs.retain(|_, v| matches!(v.0, Cached::Ready(_)));
        self.peeks.retain(|_, v| matches!(v.0, Cached::Ready(_)));
        let seq = self.next_seq();
        let p = &mut self.panes[pane];
        p.seq = seq;
        p.watch = Watch::new(&self.mail, pane, seq, &p.path);
        if pane == 0 {
            self.set.ultima = p.path.to_string_lossy().into_owned();
        }
        self.read(pane);
        self.weigh_again(pane);
        self.redraw();
    }

    fn read(&self, pane: usize) {
        let p = &self.panes[pane];
        worker::list_async(
            &self.mail,
            pane,
            p.seq,
            p.path.clone(),
            self.set.ver_ocultos,
        );
    }

    pub fn can_back(&self) -> bool {
        !self.panes[self.active].back.is_empty()
    }
    pub fn can_forward(&self) -> bool {
        !self.panes[self.active].forward.is_empty()
    }

    fn history(&mut self, back: bool) {
        let i = self.active;
        let p = &mut self.panes[i];
        let to = if back { p.back.pop() } else { p.forward.pop() };
        if let Some(to) = to {
            let from = p.path.clone();
            p.select = Some((from.clone(), false));
            if back { &mut p.forward } else { &mut p.back }.push(from);
            self.go(i, to, false);
        }
    }

    fn go_up(&mut self) {
        let i = self.active;
        if let Some(up) = self.panes[i].path.parent().map(Path::to_path_buf) {
            self.panes[i].select = Some((self.panes[i].path.clone(), false));
            self.go(i, up, true);
        }
    }

    /// Filters and sorts again, keeping what was selected.
    pub fn arrange(&mut self, pane: usize) {
        let now = shell::now();
        self.day = now.day;
        let (by, rev) = self.sort();
        let p = &mut self.panes[pane];
        let keep: Vec<PathBuf> = p
            .sel
            .items
            .iter()
            .filter_map(|&i| p.shown.get(i).map(|e| e.path.clone()))
            .collect();
        let q = p.query.text();
        p.shown = p
            .all
            .iter()
            .filter(|e| model::matches(&e.name, &q))
            .cloned()
            .collect();
        p.shown.extend(p.deep.iter().cloned());
        if let Some(w) = &p.weigh {
            for e in p.shown.iter_mut().filter(|e| e.is_dir()) {
                e.size = w.of(&e.path).unwrap_or(0);
            }
            p.shown.sort_by_key(|e| std::cmp::Reverse(e.size));
        } else {
            model::sort(&mut p.shown, by, rev);
        }
        let near = |e: &Entry| {
            e.path
                .parent()
                .is_some_and(|d| model::same_path(d, &p.path))
        };
        // First what is right here, unless dates or types already divide it.
        let split = !p.deep.is_empty() && matches!(by, Sort::Name | Sort::Size);
        if split {
            p.shown.sort_by_key(|e| !near(e));
        }
        let files = p.shown.iter();
        p.sections = match by {
            _ if p.weigh.is_some() => Vec::new(),
            _ if split => model::sections(files.map(|e| {
                match near(e) {
                    true => "En esta carpeta",
                    false if p.everywhere => "En el resto del PC",
                    false => "En las carpetas de dentro",
                }
                .to_string()
            })),
            Sort::Date => model::sections(
                files.map(|e| model::period(shell::local_time(e.modified).as_ref(), &now)),
            ),
            Sort::Kind => model::sections(files.map(|e| e.kind.plural().to_string())),
            _ => Vec::new(),
        };
        p.sel = Selection::default();
        for (i, e) in p.shown.iter().enumerate() {
            if keep.contains(&e.path) {
                p.sel.items.insert(i);
                p.sel.focus = Some(i);
                p.sel.anchor = i;
            }
        }
    }

    pub fn sort(&self) -> (Sort, bool) {
        (Sort::from_id(&self.set.orden), self.set.al_reves)
    }

    pub fn selected(&self) -> Vec<Entry> {
        let p = &self.panes[self.active];
        p.sel
            .items
            .iter()
            .filter_map(|&i| p.shown.get(i).cloned())
            .collect()
    }

    fn selected_paths(&self) -> Vec<PathBuf> {
        self.selected().into_iter().map(|e| e.path).collect()
    }

    fn reveal(&mut self) {
        let p = &mut self.panes[self.active];
        let (Some(i), Some(g)) = (p.sel.focus, &p.grid) else {
            return;
        };
        let y = g.pos(i).1;
        let view = p.view.bottom - p.view.top;
        // With the title of the section, if it is right above.
        let head = g.heads.iter().any(|h| h.1 + model::HEAD == y);
        let top = if head { y - model::HEAD } else { y };
        p.scroll = model::reveal(p.scroll, view, top, y + g.cell_h + 8.0).max(0.0);
    }

    fn open(&mut self, e: Entry) {
        if e.is_dir() {
            self.go(self.active, e.path, true);
        } else {
            self.effects.push(Effect::Open(e.path));
        }
    }

    // ---------- Results from the workers ----------

    pub fn receive(&mut self) {
        while let Ok(d) = self.rx.try_recv() {
            self.done(d);
        }
        self.redraw();
    }

    fn done(&mut self, d: Done) {
        match d {
            Done::List { pane, seq, result } if self.panes[pane].seq == seq => {
                let p = &mut self.panes[pane];
                p.loading = false;
                match result {
                    Ok(v) => {
                        p.all = v;
                        p.error = None;
                    }
                    Err(e) => {
                        p.all.clear();
                        p.error = Some(match e.kind() {
                            std::io::ErrorKind::PermissionDenied => {
                                "Windows no deja ver esta carpeta con tu usuario.".into()
                            }
                            std::io::ErrorKind::NotFound => "Esta carpeta ya no existe.".into(),
                            _ => format!("No pude abrir esta carpeta: {e}"),
                        });
                    }
                }
                self.arrange(pane);
                let p = &mut self.panes[pane];
                if let Some(y) = p.then_scroll.take() {
                    p.scroll = y;
                }
                if let Some((path, rename)) = p.select.take()
                    && let Some(i) = p
                        .shown
                        .iter()
                        .position(|e| model::same_path(&e.path, &path))
                {
                    p.sel.only(i);
                    if pane == self.active {
                        self.reveal();
                        if rename {
                            self.start_rename();
                        }
                    }
                }
            }
            Done::Changed { pane, seq } if self.panes[pane].seq == seq => self.read(pane),
            Done::List { .. } | Done::Changed { .. } => {}
            Done::Thumb(k, p) => {
                let b = p.and_then(|p| self.kit.bitmap(&p));
                self.thumbs.insert(k, (Cached::Ready(b), self.frame));
            }
            Done::Peek(k, p) => {
                let v = PeekView {
                    count: p.count,
                    pictures: p
                        .pictures
                        .iter()
                        .filter_map(|p| self.kit.bitmap(p))
                        .collect(),
                };
                self.peeks.insert(k, (Cached::Ready(v), self.frame));
            }
            Done::Preview(seq, p) => {
                let Some(q) = self.quick.as_mut().filter(|q| q.seq == seq) else {
                    return;
                };
                q.shown = match p {
                    Preview::Image { pixels, w, h } => Shown::Image(self.kit.bitmap(&pixels), w, h),
                    Preview::Text { text, cut } => {
                        q.text = text.encode_utf16().collect();
                        q.cut = cut;
                        Shown::Text
                    }
                    Preview::Thumb(p) => Shown::Thumb(self.kit.bitmap(&p)),
                    Preview::Nothing => Shown::Nothing,
                };
            }
            Done::CopyImage(path, Some(p)) => {
                let png = (model::extension(&path.to_string_lossy()) == "png")
                    .then(|| std::fs::read(&path).ok())
                    .flatten();
                let ok = shell::copy_image(self.hwnd, &p, png);
                self.copied(ok, "Imagen copiada: ya puedes pegarla");
            }
            Done::CopyImage(_, None) => self.say("No pude leer esta imagen para copiarla", true),
            Done::CopyText(t) => {
                let ok = t.is_some_and(|t| shell::copy_text(self.hwnd, &t));
                self.copied(ok, "Texto copiado");
            }
            Done::Drives(v) => {
                let old = std::mem::replace(&mut self.drives, v);
                for d in old {
                    if !self.drives.iter().any(|n| n.path == d.path) && !d.path.exists() {
                        self.leave_drive(&d.path);
                    }
                }
            }
            Done::Ejected(p, gone) => {
                worker::drives_async(&self.mail);
                let name = p.to_string_lossy().trim_end_matches('\\').to_string();
                if gone {
                    self.say(format!("Ya puedes quitar {name}"), false);
                } else {
                    let text = format!("Windows no soltó {name}: cierra lo que la esté usando");
                    self.say(text, true);
                }
            }
            Done::Found {
                pane,
                seq,
                found,
                end,
            } => self.found(pane, seq, found, end),
            Done::Sizes {
                pane,
                seq,
                sizes,
                end,
            } => self.weighed(pane, seq, sizes, end),
            Done::Op(o) => self.op_done(o),
            Done::Zip(z) => self.zip_done(z),
        }
    }

    fn copied(&mut self, ok: bool, text: &str) {
        if ok {
            self.say(text, false);
        } else {
            self.say(
                "No pude copiar: otro programa está usando el portapapeles",
                true,
            );
        }
    }

    /// One of the operations in the background is over.
    fn ended(&mut self) {
        self.running = self.running.saturating_sub(1);
        if self.running == 0 && self.closing {
            self.effects.push(Effect::Close);
        }
    }

    fn reread(&mut self) {
        worker::drives_async(&self.mail);
        self.read(0);
        if self.set.dos_carpetas {
            self.read(1);
        }
        // What was found or added up may not be there any more.
        for i in 0..2 {
            let active = self.active;
            if self.panes[i].hunt.is_some() {
                let y = self.panes[i].scroll;
                self.active = i;
                self.search_changed();
                self.panes[i].scroll = y;
            } else if self.panes[i].weigh.is_some() {
                self.weigh(i, self.panes[i].path.clone());
            }
            self.active = active;
        }
    }

    fn zip_done(&mut self, z: zips::Finished) {
        self.ended();
        if let Some(p) = z.made.filter(|p| p.exists()) {
            for pane in &mut self.panes {
                if p.parent().is_some_and(|d| model::same_path(d, &pane.path)) {
                    pane.select = Some((p.clone(), false));
                }
            }
        }
        self.reread();
        if let Some(e) = z.error {
            // Without the text: it could carry a name.
            crate::log!("Un zip no se pudo completar");
            self.say(e.text(), true);
            return;
        }
        if z.cancelled {
            self.say("Cancelado: lo que ya tenías se quedó como estaba", false);
            return;
        }
        let extract = matches!(z.job, Job::Extract { .. });
        let done = if extract {
            "Zip extraído"
        } else {
            "Zip creado"
        };
        if z.skipped == 0 {
            self.say(done, false);
            return;
        }
        let n = model::count_text(z.skipped, "elemento", "elementos");
        self.say(
            if extract {
                format!("{done}, sin {n} con enlaces o rutas no seguras")
            } else {
                format!("{done}, sin {n} que eran enlaces a otro sitio")
            },
            true,
        );
    }

    fn op_done(&mut self, o: ops::Outcome) {
        self.ended();
        if let Op::Move(..) | Op::Rename(..) | Op::Trash(..) = &o.op {
            // Whatever left its place leaves the shelf too.
            let before = self.set.de_paso.len();
            self.set.de_paso.retain(|p| p.exists());
            if before != self.set.de_paso.len() {
                self.save();
            }
        }
        self.reread();
        let undoing = matches!(o.op, Op::Undo(_));
        let left = o.undo.as_ref().map_or(0, Undo::len);
        if let Some(u) = o.undo
            && (!undoing || o.cancelled || o.error.is_some())
        {
            self.past.push(u);
            // Enough to go back a whole afternoon.
            if self.past.len() > 50 {
                self.past.remove(0);
            }
        }
        if let Some(e) = o.error {
            crate::log!("Una operación con archivos falló: {e}");
            self.say(format!("No se pudo completar: {e}"), true);
            return;
        }
        if o.cancelled {
            self.say(
                "Cancelado: algunos archivos se quedaron como estaban",
                false,
            );
            return;
        }
        let hint = if left > 0 {
            " · Ctrl+Z lo deshace"
        } else {
            ""
        };
        match &o.op {
            Op::Undo(u) => {
                let n = model::count_text(u.len(), "elemento", "elementos");
                let what = match u {
                    Undo::Names(_) => "con su nombre de antes",
                    Undo::Places(_) => "de vuelta en su sitio",
                    Undo::Bin(_) => "fuera de la papelera",
                    Undo::Copies(_) => "a la papelera (eran copias)",
                };
                self.say(format!("Deshecho: {n} {what}"), false);
            }
            Op::RenameMany(_) => {
                let n = model::count_text(left, "nombre cambiado", "nombres cambiados");
                self.say(format!("{n}{hint}"), false);
            }
            Op::Trash(v) => {
                let n = model::count_text(v.len(), "elemento", "elementos");
                self.say(format!("{n} a la papelera{hint}"), false);
            }
            Op::Copy(v, _) => {
                let n = model::count_text(v.len(), "elemento copiado", "elementos copiados");
                self.say(format!("{n}{hint}"), false);
            }
            Op::Move(v, _) => {
                let n = model::count_text(v.len(), "elemento movido", "elementos movidos");
                self.say(format!("{n}{hint}"), false);
            }
            Op::Rename(..) => {}
        }
    }

    // ---------- Changes to files ----------

    fn start(&mut self, op: Op) {
        self.running += 1;
        ops::run_async(&self.mail, op);
    }

    fn zip(&mut self, job: Job) {
        self.running += 1;
        zips::run_async(&self.mail, job);
    }

    fn extract(&mut self, folder: bool) {
        let zips = self.selected_paths();
        self.zip(Job::Extract { zips, folder });
    }

    /// The selection in a zip next to it.
    fn pack(&mut self) {
        let v = self.selected();
        let dir = self.panes[self.active].path.clone();
        let name = match &v[..] {
            [] => return,
            [e] => e
                .name
                .chars()
                .take(model::stem_len(&e.name, e.is_dir()))
                .collect(),
            _ => dir.file_name().map_or_else(
                || "Comprimido".to_string(),
                |n| n.to_string_lossy().into_owned(),
            ),
        };
        let mut names: Vec<_> = v.iter().map(|e| e.name.to_lowercase()).collect();
        names.sort();
        // Results of a search, from several folders.
        if names.windows(2).any(|n| n[0] == n[1]) {
            let text = "Hay dos con el mismo nombre: comprímelos por separado";
            return self.say(text, true);
        }
        let items = v.into_iter().map(|e| e.path).collect();
        self.zip(Job::Pack { items, dir, name });
    }

    /// Undoes the last operation with files.
    pub fn undo(&mut self) {
        if self.running > 0 {
            self.say("Espera a que termine lo que está en marcha", false);
            return;
        }
        let Some(u) = self.past.pop() else {
            self.say("No hay nada que deshacer", false);
            return;
        };
        let u = u.still_there();
        if u.len() == 0 {
            self.say(
                "Ya no se puede deshacer: esos archivos cambiaron de sitio",
                true,
            );
            return;
        }
        self.start(Op::Undo(u));
    }

    fn eject(&mut self, drive: PathBuf) {
        self.leave_drive(&drive);
        self.say("Expulsando… espera al aviso para quitarla", false);
        worker::eject_async(&self.mail, drive);
    }

    /// Copies or moves, leaving out what makes no sense.
    pub fn transfer(&mut self, files: &[PathBuf], to: &Path, moving: bool) {
        let v: Vec<PathBuf> = model::transferable(files, to, moving)
            .into_iter()
            .filter(|p| p.exists())
            .collect();
        if v.is_empty() {
            self.say("No hay nada que llevar a esta carpeta", false);
            return;
        }
        let to = to.to_path_buf();
        self.start(if moving {
            Op::Move(v, to)
        } else {
            Op::Copy(v, to)
        });
    }

    fn trash(&mut self) {
        let v = self.selected_paths();
        if !v.is_empty() {
            self.start(Op::Trash(v));
        }
    }

    fn copy_files(&mut self, cut: bool) {
        let v = self.selected_paths();
        if v.is_empty() {
            return;
        }
        let ok = shell::copy_files(self.hwnd, &v, cut);
        let n = model::count_text(v.len(), "elemento", "elementos");
        self.copied(
            ok,
            &if cut {
                format!("{n} listo para mover").replace("elementos listo", "elementos listos")
            } else {
                format!("{n} en el portapapeles")
            },
        );
    }

    fn paste(&mut self) {
        let Some((v, cut)) = shell::paste_files(self.hwnd) else {
            self.say("No hay archivos en el portapapeles", false);
            return;
        };
        let to = self.panes[self.active].path.clone();
        self.transfer(&v, &to, cut);
        if cut {
            shell::clear_clipboard(self.hwnd);
        }
    }

    fn new_folder(&mut self) {
        let i = self.active;
        match ops::new_folder(&self.panes[i].path) {
            Ok(p) => {
                self.panes[i].query = Field::default();
                self.panes[i].select = Some((p, true));
                self.read(i);
            }
            Err(e) => self.say(format!("No pude crear la carpeta: {e}"), true),
        }
    }

    fn start_rename(&mut self) {
        let v = self.selected();
        if v.len() > 1 {
            self.rename_many();
        } else if let [e] = &v[..] {
            self.rename = Some(Rename {
                pane: self.active,
                path: e.path.clone(),
                field: Field::new(&e.name, model::stem_len(&e.name, e.is_dir())),
            });
            self.search_focus = false;
        }
    }

    fn end_rename(&mut self, keep: bool) {
        let Some(r) = self.rename.take() else { return };
        self.redraw();
        let name = r.field.text().trim().to_string();
        let old = r.path.file_name().map(|n| n.to_string_lossy().into_owned());
        if !keep || old.as_deref() == Some(&name) {
            return;
        }
        if let Some(problem) = model::name_problem(&name) {
            self.say(problem, true);
            return;
        }
        self.panes[r.pane].select = Some((r.path.with_file_name(&name), false));
        self.start(Op::Rename(r.path, name));
    }

    pub fn shelve(&mut self, v: Vec<PathBuf>) {
        for p in v {
            if !self.set.de_paso.iter().any(|x| model::same_path(x, &p)) {
                self.set.de_paso.push(p);
            }
        }
        self.save();
        self.redraw();
    }

    fn unload_shelf(&mut self, moving: bool) {
        let v = self.set.de_paso.clone();
        let to = self.panes[self.active].path.clone();
        self.transfer(&v, &to, moving);
        if !moving {
            self.set.de_paso.clear();
            self.save();
        }
    }

    // ---------- Quick view ----------

    pub fn open_quick(&mut self) {
        let p = &self.panes[self.active];
        let Some(e) = p
            .sel
            .focus
            .filter(|i| p.sel.items.contains(i))
            .and_then(|i| p.shown.get(i).cloned())
            .or_else(|| self.selected().into_iter().next())
        else {
            return;
        };
        let seq = self.next_seq();
        // Moving to another file keeps the panel open, without the entrance.
        let opened = self.quick.as_ref().map_or_else(Instant::now, |q| q.opened);
        if !e.is_dir() {
            let max = (self.size.0.max(self.size.1) * self.scale) as u32;
            worker::preview_async(&self.mail, seq, e.clone(), max.max(256));
        }
        self.quick = Some(Quick {
            shown: if e.is_dir() {
                Shown::Nothing
            } else {
                Shown::Loading
            },
            entry: e,
            opened,
            seq,
            text: Vec::new(),
            cut: false,
            layout: None,
            text_h: 0.0,
            view: Rect::default(),
            scroll: 0.0,
            sel: (0, 0),
            media: None,
        });
        self.redraw();
    }

    // ---------- Playing ----------

    pub fn playing(&self) -> bool {
        self.quick
            .as_ref()
            .and_then(|q| q.media.as_ref())
            .is_some_and(Media::playing)
    }

    pub fn redraw_if_playing(&self) -> bool {
        let on = self.playing();
        if on {
            self.redraw();
        }
        on
    }

    /// Starts, pauses or goes on.
    fn play(&mut self) {
        let id = self.next_seq();
        let Some(q) = self.quick.as_mut().filter(|q| q.entry.kind.plays()) else {
            return;
        };
        let r = match &q.media {
            Some(m) => m.toggle(),
            None => {
                self.stage = None;
                let video = q.entry.kind == Kind::Video;
                Media::open(self.hwnd, id, &q.entry.path, video).and_then(|m| {
                    m.volume(self.set.volumen, self.muted);
                    m.play()?;
                    self.stage = m.stage.clone();
                    q.media = Some(m);
                    Ok(())
                })
            }
        };
        if let Err(e) = r {
            self.cannot_play(e.code());
        }
        unsafe { SetTimer(Some(self.hwnd), PLAY_TIMER, 200, None) };
        self.redraw();
    }

    fn cannot_play(&mut self, e: HRESULT) {
        crate::log!("No pude reproducir el archivo: {e:?} {}", e.message());
        if let Some(q) = &mut self.quick {
            q.media = None;
        }
        // The second one is what a song gives when there are no speakers at all.
        let silent = [MF_E_NO_AUDIO_PLAYBACK_DEVICE, MF_E_CANNOT_CREATE_SINK];
        let text = if silent.contains(&e) {
            "No hay ninguna salida de sonido"
        } else {
            "Windows no puede reproducir este archivo aquí. Prueba con «Abrir»"
        };
        self.say(text, true);
    }

    /// An event of the player `id`.
    pub fn media_event(&mut self, event: i32, id: u64) {
        let media = self.quick.as_mut().and_then(|q| q.media.as_mut());
        let Some(m) = media.filter(|m| m.id == id) else {
            return;
        };
        let bad = match MF_MEDIA_ENGINE_EVENT(event) {
            MF_MEDIA_ENGINE_EVENT_ERROR => Some(m.error()),
            MF_MEDIA_ENGINE_EVENT_FIRSTFRAMEREADY => m.first_frame().err().map(|e| e.code()),
            MF_MEDIA_ENGINE_EVENT_SEEKED => {
                // The mouse went on while the player was jumping.
                if let Some(to) = m.drag {
                    m.seek(to);
                }
                None
            }
            _ => None,
        };
        if let Some(e) = bad {
            self.cannot_play(e);
        }
        self.redraw();
    }

    fn jump(&mut self, seconds: f64) {
        if let Some(m) = self.quick.as_ref().and_then(|q| q.media.as_ref()) {
            m.seek(m.position() + seconds);
            self.redraw();
        }
    }

    fn slide_seek(&mut self, x: f32) {
        let k = along(&self.seek_track, x);
        if let Some(m) = self.quick.as_mut().and_then(|q| q.media.as_mut())
            && let Some(d) = m.length()
        {
            m.drag_to(d * k as f64);
            self.redraw();
        }
    }

    fn set_volume(&mut self, percent: f32) {
        self.set.volumen = percent.round().clamp(0.0, 100.0) as u32;
        self.muted = false;
        self.volume_changed();
    }

    fn volume_changed(&mut self) {
        if let Some(m) = self.quick.as_ref().and_then(|q| q.media.as_ref()) {
            m.volume(self.set.volumen, self.muted);
        }
        self.redraw();
    }

    pub fn quick_copy(&mut self) {
        let Some(q) = &self.quick else { return };
        match &q.shown {
            Shown::Image(..) => {
                worker::copy_image_async(&self.mail, q.entry.path.clone());
            }
            Shown::Text => {
                let (a, b) = (q.sel.0.min(q.sel.1) as usize, q.sel.0.max(q.sel.1) as usize);
                if a == b && q.cut {
                    worker::copy_text_async(&self.mail, q.entry.path.clone());
                    return;
                }
                let part = if a == b { &q.text[..] } else { &q.text[a..b] };
                let ok = shell::copy_text(self.hwnd, &String::from_utf16_lossy(part));
                self.copied(
                    ok,
                    if a == b {
                        "Texto copiado"
                    } else {
                        "Selección copiada"
                    },
                );
            }
            _ => self.copy_files(false),
        }
    }

    /// Text position under a point, for selecting with the mouse.
    fn text_at(&self, x: f32, y: f32) -> Option<u32> {
        let q = self.quick.as_ref()?;
        let (_, l) = q.layout.as_ref()?;
        let (mut trailing, mut in_it) = (false.into(), false.into());
        let mut m = Default::default();
        unsafe {
            l.HitTestPoint(
                x - q.view.left,
                y - q.view.top + q.scroll,
                &mut trailing,
                &mut in_it,
                &mut m,
            )
            .ok()?;
        }
        let end = if trailing.as_bool() { m.length } else { 0 };
        Some((m.textPosition + end).min(q.text.len() as u32))
    }

    fn quick_scroll(&mut self, dy: f32) {
        if let Some(q) = &mut self.quick {
            let max = (q.text_h - (q.view.bottom - q.view.top)).max(0.0);
            q.scroll = (q.scroll + dy).clamp(0.0, max);
            self.redraw();
        }
    }

    // ---------- Menus ----------

    fn open_menu(&mut self, x: f32, y: f32, on_item: bool) {
        let item = |label, key, cmd| MenuItem {
            label,
            key,
            cmd,
            enabled: true,
            checked: false,
            group: false,
        };
        let group = |mut m: MenuItem| {
            m.group = true;
            m
        };
        let sel = self.selected();
        let one = sel.len() == 1;
        let mut v = Vec::new();
        if on_item && !sel.is_empty() {
            let dir = one && sel[0].is_dir();
            v.push(item("Abrir", "Enter", Cmd::Open));
            if dir && self.set.dos_carpetas {
                v.push(item("Abrir en la otra carpeta", "", Cmd::OpenOther));
            }
            if dir {
                self.target = sel[0].path.clone();
                v.push(item("Abrir en otra pestaña", "", Cmd::OpenTab));
            }
            if one && self.place_of(self.active, &sel[0]).is_some() {
                v.push(item("Ir a su carpeta", "", Cmd::Reveal));
            }
            if one && !dir {
                v.push(item("Abrir con…", "", Cmd::OpenWith));
            }
            v.push(item("Vista rápida", "Espacio", Cmd::Quick));
            if sel.iter().all(|e| !e.is_dir() && model::is_zip(&e.name)) {
                v.push(group(item("Extraer aquí", "", Cmd::ExtractHere)));
                let label = if one {
                    "Extraer en su carpeta"
                } else {
                    "Extraer cada uno en su carpeta"
                };
                v.push(item(label, "", Cmd::ExtractFolder));
            }
            v.push(group(item("Dejar de paso", "Ctrl+D", Cmd::Shelf)));
            v.push(item("Cortar", "Ctrl+X", Cmd::Cut));
            v.push(item("Copiar", "Ctrl+C", Cmd::Copy));
            v.push(item("Copiar la ruta", "", Cmd::CopyPath));
            let label = if one {
                "Cambiar nombre"
            } else {
                "Cambiar los nombres…"
            };
            v.push(group(item(label, "F2", Cmd::Rename)));
            if dir {
                v.push(item("Qué ocupa más espacio", "", Cmd::Weigh));
                v.push(item("Color y símbolo…", "", Cmd::FolderLook));
                let pinned = self.pinned(&sel[0].path);
                v.push(item(
                    if pinned {
                        "Quitar del lateral"
                    } else {
                        "Fijar en el lateral"
                    },
                    "",
                    Cmd::Pin,
                ));
            }
            v.push(item("Comprimir en zip", "", Cmd::Pack));
            v.push(item("Enviar a la papelera", "Supr", Cmd::Trash));
            if one {
                v.push(group(item("Propiedades", "", Cmd::Properties)));
            }
            v.push(item("Más opciones de Windows…", "", Cmd::Shell));
        } else {
            v.push(item("Nueva carpeta", "Ctrl+Shift+N", Cmd::NewFolder));
            let mut paste = item("Pegar", "Ctrl+V", Cmd::Paste);
            paste.enabled = shell::has_files();
            v.push(paste);
            let mut undo = item("Deshacer", "Ctrl+Z", Cmd::Undo);
            undo.enabled = !self.past.is_empty();
            v.push(undo);
            self.target = self.panes[self.active].path.clone();
            v.push(group(item("Qué ocupa más espacio", "", Cmd::Weigh)));
            let mut orders = self.sort_items();
            orders[0].group = true;
            v.append(&mut orders);
            let mut h = group(item("Ver archivos ocultos", "", Cmd::Hidden));
            h.checked = self.set.ver_ocultos;
            v.push(h);
            v.push(item("Actualizar", "F5", Cmd::Refresh));
        }
        self.panel = Panel::Menu { items: v, x, y };
        self.redraw();
    }

    /// The menu of a place of the sidebar.
    fn place_menu(&mut self, p: PathBuf, x: f32, y: f32) {
        let item = |label, cmd, group| MenuItem {
            label,
            key: "",
            cmd,
            enabled: true,
            checked: false,
            group,
        };
        let mut v = vec![
            item("Abrir en otra pestaña", Cmd::OpenTab, false),
            item("Qué ocupa más espacio", Cmd::Weigh, false),
        ];
        if self.pinned(&p) {
            v.push(item("Quitar del lateral", Cmd::Unpin, true));
        }
        if self.drives.iter().any(|d| d.eject && d.path == p) {
            v.push(item("Expulsar", Cmd::Eject, true));
        }
        self.target = p;
        self.panel = Panel::Menu { items: v, x, y };
        self.redraw();
    }

    fn sort_items(&self) -> Vec<MenuItem> {
        let (by, _) = self.sort();
        [
            ("Ordenar por nombre", Sort::Name),
            ("Ordenar por fecha", Sort::Date),
            ("Ordenar por tamaño", Sort::Size),
            ("Ordenar por tipo", Sort::Kind),
        ]
        .map(|(label, s)| MenuItem {
            label,
            key: "",
            cmd: Cmd::Sort(s),
            enabled: true,
            checked: by == s,
            group: false,
        })
        .into()
    }

    fn pinned(&self, p: &Path) -> bool {
        self.set.fijadas.iter().any(|x| model::same_path(x, p))
    }

    fn command(&mut self, c: Cmd, x: f32, y: f32) {
        let first = self.selected().into_iter().next();
        match c {
            Cmd::Open => {
                let v = self.selected();
                if v.len() == 1 {
                    self.open(v[0].clone());
                } else {
                    for e in v.into_iter().filter(|e| !e.is_dir()).take(20) {
                        self.effects.push(Effect::Open(e.path));
                    }
                }
            }
            Cmd::OpenOther => {
                if let Some(e) = first {
                    self.go(1 - self.active, e.path, true);
                }
            }
            Cmd::OpenTab => self.new_tab(self.active, self.target.clone(), true),
            Cmd::Reveal => {
                if let Some(e) = first {
                    self.reveal_file(e.path);
                }
            }
            Cmd::Weigh => self.weigh(self.active, self.target.clone()),
            Cmd::Eject => self.eject(self.target.clone()),
            Cmd::Unpin => {
                let p = self.target.clone();
                self.set.fijadas.retain(|x| !model::same_path(x, &p));
                self.save();
                self.say("Quitada del lateral (la carpeta sigue en su sitio)", false);
            }
            Cmd::Undo => self.undo(),
            Cmd::OpenWith => self.effects.extend(first.map(|e| Effect::OpenWith(e.path))),
            Cmd::Properties => self
                .effects
                .extend(first.map(|e| Effect::Properties(e.path))),
            Cmd::Shell => {
                let v = self.selected_paths();
                self.effects.push(Effect::ShellMenu(v, x, y));
            }
            Cmd::Quick => self.open_quick(),
            Cmd::Cut => self.copy_files(true),
            Cmd::Copy => self.copy_files(false),
            Cmd::CopyPath => {
                let t: Vec<String> = self
                    .selected_paths()
                    .iter()
                    .map(|p| p.to_string_lossy().into_owned())
                    .collect();
                let ok = shell::copy_text(self.hwnd, &t.join("\n"));
                self.copied(ok, "Ruta copiada");
            }
            Cmd::Paste => self.paste(),
            Cmd::Rename => self.start_rename(),
            Cmd::Shelf => {
                let v = self.selected_paths();
                self.shelve(v);
            }
            Cmd::ExtractHere => self.extract(false),
            Cmd::ExtractFolder => self.extract(true),
            Cmd::Pack => self.pack(),
            Cmd::Pin => {
                if let Some(e) = first {
                    if self.pinned(&e.path) {
                        self.set.fijadas.retain(|x| !model::same_path(x, &e.path));
                    } else {
                        self.set.fijadas.push(e.path);
                    }
                    self.save();
                }
            }
            Cmd::FolderLook => {
                if let Some(e) = first {
                    self.panel = Panel::FolderLook(e.path);
                }
            }
            Cmd::Trash => self.trash(),
            Cmd::NewFolder => self.new_folder(),
            Cmd::Refresh => self.refresh(),
            Cmd::Hidden => {
                self.set.ver_ocultos = !self.set.ver_ocultos;
                self.save();
                self.refresh();
            }
            Cmd::Sort(s) => self.set_sort(s),
        }
        self.redraw();
    }

    fn refresh(&mut self) {
        self.thumbs.clear();
        self.peeks.clear();
        self.read(0);
        if self.set.dos_carpetas {
            self.read(1);
        }
        worker::drives_async(&self.mail);
    }

    fn set_sort(&mut self, s: Sort) {
        let (by, rev) = self.sort();
        let rev = by == s && !rev;
        self.set.orden = s.id().into();
        self.set.al_reves = rev;
        self.save();
        for i in 0..2 {
            self.panes[i].weigh = None;
            self.arrange(i);
            self.panes[i].scroll = 0.0;
        }
        self.say(s.order_text(rev), false);
    }

    /// Colour and symbol of a folder: chosen, or from its name.
    pub fn folder_look(&self, p: &Path) -> (usize, &str) {
        let name = p.file_name().unwrap_or_default().to_string_lossy();
        let l = self.set.aspecto.get(&settings::key(p));
        (
            l.and_then(|l| l.color)
                .filter(|&c| c < model::COLORS.len())
                .unwrap_or_else(|| model::default_color(&name)),
            l.and_then(|l| l.simbolo.as_deref())
                .unwrap_or_else(|| model::default_symbol(&name)),
        )
    }

    fn change_look(&mut self, f: impl FnOnce(&mut Look)) {
        if let Panel::FolderLook(p) = &self.panel {
            f(self.set.aspecto.entry(settings::key(p)).or_default());
            self.save();
        }
    }

    pub fn set_dual(&mut self, on: bool) {
        self.set.dos_carpetas = on;
        if on && self.panes[1].path.as_os_str().is_empty() {
            let start = self
                .places
                .iter()
                .map(|p| p.2.clone())
                .find(|p| p.ends_with("Downloads"))
                .unwrap_or_else(|| self.panes[0].path.clone());
            self.go(1, start, false);
        } else if !on && self.active == 1 {
            self.active = 0;
        }
    }

    // ---------- Mouse ----------

    pub fn hit(&self, x: f32, y: f32) -> Option<Act> {
        self.hits
            .iter()
            .rev()
            .find(|(r, _)| inside(r, x, y))
            .map(|h| h.1.clone())
    }

    fn content(&self, pane: usize, x: f32, y: f32) -> (f32, f32) {
        let p = &self.panes[pane];
        (x - p.view.left, y - p.view.top + p.scroll)
    }

    pub fn mouse_down(&mut self, x: f32, y: f32) {
        let hit = self.hit(x, y);
        if self.rename.is_some() && hit != Some(Act::RenameField) {
            self.end_rename(true);
        }
        if hit != Some(Act::Search) {
            self.search_focus = false;
        }
        self.redraw();
        let Some(act) = hit else { return };
        let (ctrl, shift) = (down(VK_CONTROL), down(VK_SHIFT));
        match act {
            Act::Item(p, i) => {
                self.active = p;
                let sel = &mut self.panes[p].sel;
                let held = sel.items.contains(&i) && !ctrl && !shift;
                if !held {
                    sel.click(i, ctrl, shift);
                }
                self.press = Press::Item {
                    x,
                    y,
                    single: held.then_some((p, i)),
                };
            }
            Act::Blank(p) => {
                self.active = p;
                let sel = &mut self.panes[p].sel;
                if !ctrl {
                    sel.clear();
                }
                let keep = sel.items.clone();
                let (cx, cy) = self.content(p, x, y);
                self.band = Some((p, cx, cy, cx, cy));
                self.press = Press::Band { pane: p, keep };
            }
            Act::Scroll(pane) => {
                let from = self.panes[pane].scroll;
                self.press = Press::Scroll { pane, y, from };
            }
            Act::IconSize => {
                self.press = Press::IconSize;
                self.slide_size(x);
            }
            Act::Seek => {
                self.press = Press::Seek;
                self.slide_seek(x);
            }
            Act::Volume => {
                self.press = Press::Volume;
                self.set_volume(along(&self.volume_track, x) * 100.0);
            }
            Act::RenameField => {
                if let (Some(i), Some(r)) = (self.rename_at(x), self.rename.as_mut()) {
                    r.field.place(i, shift);
                    self.press = Press::Field;
                }
            }
            Act::ManyField(i) => {
                let at = match &self.panel {
                    Panel::Many(m) => self.char_at(&m.fields[i], &m.boxes[i], x),
                    _ => None,
                };
                if let (Some(at), Some(m)) = (at, self.many()) {
                    m.focus = i;
                    m.fields[i].place(at, shift);
                    self.press = Press::Field;
                }
            }
            Act::QuickText => {
                if let (Some(t), Some(q)) = (self.text_at(x, y), self.quick.as_mut()) {
                    q.sel = (if shift { q.sel.0 } else { t }, t);
                    self.press = Press::Text;
                }
            }
            a => self.act(a, x, y),
        }
    }

    fn rename_at(&self, x: f32) -> Option<usize> {
        self.char_at(&self.rename.as_ref()?.field, &self.rename_box, x)
    }

    /// The character of a field, drawn in a box, under the mouse.
    fn char_at(&self, f: &Field, b: &Rect, x: f32) -> Option<usize> {
        let t: Vec<u16> = f.text().encode_utf16().collect();
        let l = self.kit.layout(&t, crate::paint::FONT, 13.0, 1.0e5).ok()?;
        let (mut trailing, mut in_it) = (false.into(), false.into());
        let mut m = Default::default();
        // Long texts are moved so that the caret shows.
        let shift = (self.caret_x(f) - (b.right - b.left - 16.0)).max(0.0);
        let dx = x - b.left - 8.0 + shift;
        unsafe { l.HitTestPoint(dx, 5.0, &mut trailing, &mut in_it, &mut m) }.ok()?;
        let end = if trailing.as_bool() { m.length } else { 0 };
        Some(f.index_at(m.textPosition + end))
    }

    pub fn caret_x(&self, f: &Field) -> f32 {
        let t: String = f.text().chars().take(f.caret).collect();
        self.kit.width(&t, 13.0, crate::kit::Weight::Normal)
    }

    pub fn mouse_move(&mut self, x: f32, y: f32) {
        match &self.press {
            Press::Item { x: x0, y: y0, .. } => {
                if (x - x0).abs().max((y - y0).abs()) > 5.0 {
                    self.press = Press::None;
                    let v = self.selected_paths();
                    if !v.is_empty() {
                        self.effects.push(Effect::Drag(v));
                    }
                }
            }
            Press::Band { pane, keep } => {
                let (pane, keep) = (*pane, keep.clone());
                let p = &mut self.panes[pane];
                // Near the edges, the content follows the mouse.
                let max = (p.content_h - (p.view.bottom - p.view.top)).max(0.0);
                if y > p.view.bottom - 12.0 {
                    p.scroll = (p.scroll + 18.0).min(max);
                } else if y < p.view.top + 12.0 {
                    p.scroll = (p.scroll - 18.0).max(0.0);
                }
                let (cx, cy) = self.content(pane, x, y);
                if let Some(b) = &mut self.band {
                    (b.3, b.4) = (cx, cy);
                    let r = (b.1.min(cx), b.2.min(cy), b.1.max(cx), b.2.max(cy));
                    let p = &mut self.panes[pane];
                    if let Some(g) = &p.grid {
                        p.sel.items = keep;
                        p.sel.items.extend(g.in_rect(p.shown.len(), r));
                        p.sel.focus = p.sel.items.last().copied();
                    }
                }
                self.redraw();
            }
            Press::IconSize => self.slide_size(x),
            Press::Seek => self.slide_seek(x),
            Press::Volume => self.set_volume(along(&self.volume_track, x) * 100.0),
            Press::Scroll { pane, y: y0, from } => {
                let p = &mut self.panes[*pane];
                let view = p.view.bottom - p.view.top;
                let max = (p.content_h - view).max(0.0);
                let track = (view - (view * view / p.content_h).max(36.0)).max(1.0);
                p.scroll = (from + (y - y0) * max / track).clamp(0.0, max);
                self.redraw();
            }
            Press::Text => {
                if let (Some(t), Some(q)) = (self.text_at(x, y), self.quick.as_mut()) {
                    q.sel.1 = t;
                    let (top, bottom) = (q.view.top, q.view.bottom);
                    if y > bottom {
                        self.quick_scroll(24.0);
                    } else if y < top {
                        self.quick_scroll(-24.0);
                    }
                    self.redraw();
                }
            }
            Press::Field if matches!(self.panel, Panel::Many(_)) => {
                let at = match &self.panel {
                    Panel::Many(m) => self.char_at(&m.fields[m.focus], &m.boxes[m.focus], x),
                    _ => None,
                };
                if let (Some(at), Some(m)) = (at, self.many()) {
                    m.fields[m.focus].place(at, true);
                    self.redraw();
                }
            }
            Press::Field => {
                if let (Some(i), Some(r)) = (self.rename_at(x), self.rename.as_mut()) {
                    r.field.place(i, true);
                    self.redraw();
                }
            }
            Press::None => {
                let h = self.hit(x, y);
                if h != self.hover {
                    self.hover = h;
                    self.redraw();
                }
            }
        }
    }

    pub fn mouse_up(&mut self) {
        if matches!(self.press, Press::IconSize | Press::Volume) {
            self.save();
        }
        if matches!(self.press, Press::Seek)
            && let Some(m) = self.quick.as_mut().and_then(|q| q.media.as_mut())
            && let Some(to) = m.drag.take()
        {
            m.seek(to);
        }
        if let Press::Item {
            single: Some((p, i)),
            ..
        } = std::mem::replace(&mut self.press, Press::None)
        {
            self.panes[p].sel.only(i);
        }
        self.band = None;
        self.redraw();
    }

    pub fn mouse_leave(&mut self) {
        if self.hover.take().is_some() {
            self.redraw();
        }
    }

    pub fn double_click(&mut self, x: f32, y: f32) {
        match self.hit(x, y) {
            Some(Act::Item(p, i)) => {
                self.press = Press::None;
                self.active = p;
                if let Some(e) = self.panes[p].shown.get(i).cloned() {
                    self.open(e);
                }
            }
            Some(Act::QuickText) => {
                // Selects the word.
                if let (Some(t), Some(q)) = (self.text_at(x, y), self.quick.as_mut()) {
                    let word = |c: u16| char::from_u32(c as u32).is_none_or(char::is_alphanumeric);
                    let (mut a, mut b) = (t as usize, t as usize);
                    while a > 0 && word(q.text[a - 1]) {
                        a -= 1;
                    }
                    while b < q.text.len() && word(q.text[b]) {
                        b += 1;
                    }
                    q.sel = (a as u32, b as u32);
                    self.redraw();
                }
            }
            _ => self.mouse_down(x, y),
        }
    }

    pub fn right_click(&mut self, x: f32, y: f32) {
        self.end_rename(true);
        if self.quick.is_some() {
            return;
        }
        if !matches!(self.panel, Panel::None) {
            // A second right click moves the menu: look under it.
            self.panel = Panel::None;
            self.hits
                .retain(|h| !matches!(h.1, Act::Dismiss | Act::Inert | Act::Menu(_)));
        }
        match self.hit(x, y) {
            Some(Act::Item(p, i)) => {
                self.active = p;
                let s = &mut self.panes[p].sel;
                if !s.items.contains(&i) {
                    s.only(i);
                }
                self.open_menu(x, y, true);
            }
            Some(Act::Blank(p)) => {
                self.active = p;
                self.panes[p].sel.clear();
                self.open_menu(x, y, false);
            }
            Some(Act::Place(p) | Act::Eject(p)) => self.place_menu(p, x, y),
            _ => self.redraw(),
        }
    }

    fn install(&mut self) {
        self.panel = Panel::None;
        match crate::install::install() {
            // The installed copy opens when this window closes.
            Ok(()) if crate::install::restarts() => {
                self.save();
                self.effects.push(Effect::Close);
            }
            Ok(()) => self.say(INSTALLED, false),
            Err(e) => {
                crate::log!("No pude instalar el programa: {e}");
                self.say(format!("No pude instalarlo: {}", e.message()), true);
            }
        }
        self.installed = crate::install::is_installed();
    }

    fn make_default(&mut self, on: bool) {
        if on == self.is_default {
            return;
        }
        let r = crate::default::set(on);
        self.is_default = crate::default::is_on();
        match r {
            Ok(()) if on => self.say("Tus carpetas y Win+E ahora se abren aquí", false),
            Ok(()) => self.say(
                "Las carpetas y Win+E vuelven al Explorador de Windows",
                false,
            ),
            Err(e) => {
                crate::log!("No pude cambiar el explorador predeterminado: {e}");
                self.say(format!("No pude hacer el cambio: {}", e.message()), true);
            }
        }
    }

    /// Changes the size of the grid's pictures, keeping the place.
    pub fn set_icons(&mut self, percent: f32) {
        let new = settings::icon_size(percent);
        if new == self.set.iconos {
            return;
        }
        self.set.iconos = new;
        for p in &mut self.panes {
            if let (Some(g), None) = (&p.grid, p.keep)
                && p.scroll > 0.0
            {
                let middle = p.scroll + g.cell_h / 2.0;
                p.keep = Some(g.visible(p.shown.len(), middle, f32::MAX).start);
            }
        }
        self.redraw();
    }

    fn slide_size(&mut self, x: f32) {
        let (t, (min, max)) = (self.size_track, settings::ICONS);
        let k = along(&t, x);
        self.set_icons(min as f32 + k * (max - min) as f32);
    }

    /// Bigger (or smaller) by a few steps, and remembered.
    pub fn zoom(&mut self, steps: f32) {
        if self.quick.is_none() && self.set.vista != "lista" {
            self.set_icons(self.set.iconos as f32 + steps * 10.0);
            self.save();
        }
    }

    pub fn wheel(&mut self, x: f32, y: f32, notches: f32) {
        let dy = -notches * 90.0;
        if self.quick.as_ref().is_some_and(|q| q.entry.kind.plays()) {
            self.set_volume(self.set.volumen as f32 + notches * 5.0);
            return self.save();
        }
        if self.quick.is_some() {
            return self.quick_scroll(dy);
        }
        if let Some(m) = self.many() {
            // The drawing code keeps it inside.
            m.scroll = (m.scroll + dy).max(0.0);
            return self.redraw();
        }
        if !matches!(self.panel, Panel::None) {
            return;
        }
        for (i, p) in self.panes.iter_mut().enumerate() {
            if (i == 0 || self.set.dos_carpetas) && inside(&p.view, x, y) {
                let max = (p.content_h - (p.view.bottom - p.view.top)).max(0.0);
                p.scroll = (p.scroll + dy).clamp(0.0, max);
            }
        }
        self.redraw();
    }

    fn act(&mut self, a: Act, x: f32, y: f32) {
        match a {
            Act::Back => self.history(true),
            Act::Forward => self.history(false),
            Act::Crumb(p) | Act::Place(p) => self.go(self.active, p, true),
            Act::Search => self.search_focus = true,
            Act::ClearSearch => {
                self.pane().query = Field::default();
                self.search_changed();
            }
            Act::View("dos") => {
                self.set_dual(!self.set.dos_carpetas);
                self.save();
            }
            Act::View(v) => {
                self.set.vista = v.into();
                self.panes.iter_mut().for_each(|p| p.scroll = 0.0);
                self.save();
            }
            Act::LookMenu => {
                self.is_default = crate::default::is_on();
                self.installed = crate::install::is_installed();
                self.panel = Panel::Look;
            }
            Act::Default(on) => self.make_default(on),
            Act::Install => self.install(),
            Act::NotNow => {
                self.panel = Panel::None;
                self.set.sin_instalar = true;
                self.save();
                self.say("Cuando quieras, está en Ajustes", false);
            }
            Act::Tab(p, i) => self.show_tab(p, i),
            Act::TabClose(p, i) => self.close_tab(p, i),
            Act::TabNew(p) => {
                self.active = p;
                self.new_tab(p, self.panes[p].path.clone(), true);
            }
            Act::Eject(p) => self.eject(p),
            Act::Everywhere(p, on) => self.search_everywhere(p, on),
            Act::Weigh(p) => self.weigh(p, self.panes[p].path.clone()),
            Act::WeighEnd(p) => self.end_weigh(p),
            Act::ManyMode(m) => self.many_mode(m),
            Act::ManyApply => self.many_apply(),
            Act::Minimize => self.effects.push(Effect::Minimize),
            Act::Maximize => self.effects.push(Effect::Maximize),
            Act::Close => self.effects.push(Effect::Close),
            Act::RecycleBin => self.effects.push(Effect::RecycleBin),
            Act::SortBy(s) => self.set_sort(s),
            Act::SortMenu => {
                let items = self.sort_items();
                self.panel = Panel::Menu { items, x, y };
            }
            Act::ShelfRemove(i) => {
                if i < self.set.de_paso.len() {
                    self.set.de_paso.remove(i);
                    self.save();
                }
            }
            Act::ShelfMove => self.unload_shelf(true),
            Act::ShelfCopy => self.unload_shelf(false),
            Act::ToShelf => {
                let v = self.selected_paths();
                self.shelve(v);
            }
            Act::OpenQuick => self.open_quick(),
            Act::Dismiss => {
                self.panel = Panel::None;
                self.quick = None;
            }
            Act::Menu(i) => {
                let cmd = match &self.panel {
                    Panel::Menu { items, .. } => items.get(i).filter(|m| m.enabled).map(|m| m.cmd),
                    _ => None,
                };
                if let Some(c) = cmd {
                    self.panel = Panel::None;
                    self.command(c, x, y);
                }
            }
            Act::Theme(v) => {
                self.set.tema = v.into();
                self.apply_theme();
                self.save();
            }
            Act::Accent(v) => {
                self.set.color = v.into();
                self.apply_theme();
                self.save();
            }
            Act::Folders(v) => {
                self.set.carpetas = v.into();
                self.save();
            }
            Act::FolderColor(c) => self.change_look(|l| l.color = Some(c)),
            Act::FolderSymbol(s) => self.change_look(|l| l.simbolo = Some(s.into())),
            Act::Play => self.play(),
            Act::PlayItem => {
                self.open_quick();
                self.play();
            }
            Act::Mute => {
                self.muted = !self.muted;
                self.volume_changed();
            }
            Act::QuickCopy => self.quick_copy(),
            Act::QuickOpen => {
                if let Some(q) = self.quick.take() {
                    self.open(q.entry);
                }
            }
            Act::QuickExtract => {
                if let Some(q) = self.quick.take() {
                    self.zip(Job::Extract {
                        zips: vec![q.entry.path],
                        folder: true,
                    });
                }
            }
            Act::QuickClose => self.quick = None,
            Act::Item(..)
            | Act::Blank(_)
            | Act::Scroll(_)
            | Act::RenameField
            | Act::ManyField(_)
            | Act::IconSize
            | Act::Seek
            | Act::Volume
            | Act::QuickText
            | Act::Shelf
            | Act::Inert => {}
        }
        self.redraw();
    }

    // ---------- Files dragged over the window ----------

    /// Where files dropped at a point go: a folder, or `None` for the shelf.
    fn landing(&self, x: f32, y: f32) -> Option<(Act, Option<PathBuf>)> {
        if self.quick.is_some() || !matches!(self.panel, Panel::None) {
            return None;
        }
        let a = self.hit(x, y)?;
        let to = match &a {
            Act::Item(p, i) => {
                let e = self.panes[*p].shown.get(*i)?;
                if !e.is_dir() {
                    return Some((Act::Blank(*p), Some(self.panes[*p].path.clone())));
                }
                e.path.clone()
            }
            Act::Blank(p) => self.panes[*p].path.clone(),
            Act::Place(p) | Act::Crumb(p) => p.clone(),
            Act::Tab(p, i) => self.panes[*p].tab_paths().get(*i)?.clone(),
            Act::Shelf | Act::ShelfRemove(_) | Act::ShelfMove | Act::ShelfCopy => {
                return Some((Act::Shelf, None));
            }
            _ => return None,
        };
        Some((a, Some(to)))
    }

    pub fn drag_over(
        &mut self,
        files: &[PathBuf],
        x: f32,
        y: f32,
        ctrl: bool,
        shift: bool,
    ) -> Option<bool> {
        let l = self.landing(x, y).filter(|_| !files.is_empty());
        let r = match &l {
            None => None,
            Some((_, None)) => Some(false),
            Some((_, Some(to))) => {
                let drive = |p: &Path| {
                    p.components()
                        .next()
                        .map(|c| c.as_os_str().to_ascii_lowercase())
                };
                let same = files.iter().all(|f| drive(f) == drive(to));
                let moving = shift || (same && !ctrl);
                (!model::transferable(files, to, moving).is_empty()).then_some(moving)
            }
        };
        let hint = l.map(|l| l.0).filter(|_| r.is_some());
        if hint != self.drop_hint {
            self.drop_hint = hint;
            self.redraw();
        }
        r
    }

    pub fn dropped(&mut self, files: Vec<PathBuf>, x: f32, y: f32, moving: bool) {
        match self.landing(x, y) {
            Some((_, Some(to))) => self.transfer(&files, &to, moving),
            Some((_, None)) => self.shelve(files),
            None => {}
        }
    }

    // ---------- Keyboard ----------

    /// Returns whether the key was used.
    pub fn key(&mut self, vk: VIRTUAL_KEY, alt: bool) -> bool {
        let (ctrl, shift) = (down(VK_CONTROL), down(VK_SHIFT));
        self.press_key(vk, ctrl, shift, alt)
    }

    pub fn press_key(&mut self, vk: VIRTUAL_KEY, ctrl: bool, shift: bool, alt: bool) -> bool {
        self.redraw();
        let many = matches!(self.panel, Panel::Many(_));
        if ctrl && !alt && self.quick.is_none() && !many && self.tab_key(vk, shift) {
            // A menu left open would be about the folder of before.
            self.panel = Panel::None;
            self.search_focus = false;
            return true;
        }
        if self.rename.is_some() || self.search_focus || many {
            return self.field_key(vk, ctrl, shift);
        }
        if self.quick.is_some() {
            return self.quick_key(vk, ctrl, shift);
        }
        if !matches!(self.panel, Panel::None) {
            if vk == VK_RETURN && matches!(self.panel, Panel::Install) {
                self.install();
                return true;
            }
            if vk == VK_ESCAPE {
                self.panel = Panel::None;
            }
            return vk == VK_ESCAPE;
        }
        if alt {
            match vk {
                VK_LEFT => self.history(true),
                VK_RIGHT => self.history(false),
                VK_UP => self.go_up(),
                VK_RETURN => self.command(Cmd::Properties, 0.0, 0.0),
                _ => return false,
            }
            return true;
        }
        let arrow = match vk {
            VK_LEFT => Some(Dir::Left),
            VK_RIGHT => Some(Dir::Right),
            VK_UP => Some(Dir::Up),
            VK_DOWN => Some(Dir::Down),
            VK_HOME => Some(Dir::Home),
            VK_END => Some(Dir::End),
            _ => None,
        };
        if let Some(d) = arrow {
            self.step(d, shift);
            return true;
        }
        match vk {
            VK_RETURN => self.command(Cmd::Open, 0.0, 0.0),
            VK_SPACE if !ctrl => self.open_quick(),
            VK_BACK => self.go_up(),
            VK_DELETE if !shift => self.trash(),
            VK_F2 => self.start_rename(),
            VK_F3 => self.search_focus = true,
            VK_F5 => self.refresh(),
            VK_TAB if self.set.dos_carpetas => self.active = 1 - self.active,
            VK_ESCAPE => {
                if !self.pane().query.is_empty() {
                    self.act(Act::ClearSearch, 0.0, 0.0);
                } else if self.pane().weigh.is_some() {
                    self.end_weigh(self.active);
                } else {
                    self.pane().sel.clear();
                }
            }
            VK_A if ctrl => {
                let p = self.pane();
                p.sel.all(p.shown.len());
            }
            VK_C if ctrl => self.copy_files(false),
            VK_X if ctrl => self.copy_files(true),
            VK_V if ctrl => self.paste(),
            VK_ADD | VK_OEM_PLUS if ctrl => self.zoom(1.0),
            VK_SUBTRACT | VK_OEM_MINUS if ctrl => self.zoom(-1.0),
            VK_D if ctrl => self.command(Cmd::Shelf, 0.0, 0.0),
            VK_F if ctrl => self.search_focus = true,
            VK_Z if ctrl => self.undo(),
            VK_N if ctrl && shift => self.new_folder(),
            _ => return false,
        }
        true
    }

    /// Ctrl and a key: the tabs.
    fn tab_key(&mut self, vk: VIRTUAL_KEY, shift: bool) -> bool {
        let i = self.active;
        match vk {
            VK_TAB => self.turn_tab(shift),
            VK_T => self.new_tab(i, self.panes[i].path.clone(), true),
            VK_W => self.close_tab(i, self.panes[i].tab),
            _ => return false,
        }
        true
    }

    fn step(&mut self, d: Dir, shift: bool) {
        let p = self.pane();
        let Some(g) = &p.grid else { return };
        if let Some(i) = g.step(p.sel.focus, p.shown.len(), d) {
            p.sel.click(i, false, shift);
            self.reveal();
        }
    }

    fn quick_key(&mut self, vk: VIRTUAL_KEY, ctrl: bool, shift: bool) -> bool {
        let text = matches!(self.quick.as_ref().map(|q| &q.shown), Some(Shown::Text));
        let page = self
            .quick
            .as_ref()
            .map_or(0.0, |q| q.view.bottom - q.view.top - 40.0);
        match vk {
            VK_SPACE | VK_ESCAPE => self.quick = None,
            VK_RETURN => self.act(Act::QuickOpen, 0.0, 0.0),
            // Space closes, as in the other files.
            VK_P | VK_MEDIA_PLAY_PAUSE => self.play(),
            VK_LEFT if shift => self.jump(-5.0),
            VK_RIGHT if shift => self.jump(5.0),
            VK_C if ctrl => self.quick_copy(),
            VK_A if ctrl && text => {
                if let Some(q) = &mut self.quick {
                    q.sel = (0, q.text.len() as u32);
                }
            }
            VK_UP if text => self.quick_scroll(-60.0),
            VK_DOWN if text => self.quick_scroll(60.0),
            VK_PRIOR if text => self.quick_scroll(-page),
            VK_NEXT if text => self.quick_scroll(page),
            VK_LEFT | VK_UP => self.quick_step(if vk == VK_LEFT { Dir::Left } else { Dir::Up }),
            VK_RIGHT | VK_DOWN => self.quick_step(if vk == VK_RIGHT {
                Dir::Right
            } else {
                Dir::Down
            }),
            _ => return false,
        }
        true
    }

    fn quick_step(&mut self, d: Dir) {
        let before = self.pane().sel.focus;
        self.step(d, false);
        if self.pane().sel.focus != before {
            self.open_quick();
        }
    }

    fn field_key(&mut self, vk: VIRTUAL_KEY, ctrl: bool, shift: bool) -> bool {
        let renaming = self.rename.is_some();
        let many = matches!(self.panel, Panel::Many(_));
        let hwnd = self.hwnd;
        if many {
            match vk {
                VK_RETURN => self.many_apply(),
                VK_ESCAPE => self.panel = Panel::None,
                VK_TAB | VK_UP | VK_DOWN => {
                    if let Some(m) = self.many() {
                        m.focus = 1 - m.focus;
                        m.fields[m.focus].select_all();
                    }
                }
                _ => {}
            }
            if matches!(vk, VK_RETURN | VK_ESCAPE | VK_TAB | VK_UP | VK_DOWN) {
                return true;
            }
        }
        let f = match (&mut self.panel, &mut self.rename) {
            (Panel::Many(m), _) => &mut m.fields[m.focus],
            (_, Some(r)) => &mut r.field,
            _ => &mut self.panes[self.active].query,
        };
        let mut changed = false;
        match vk {
            VK_RETURN | VK_DOWN if !renaming => {
                self.search_focus = false;
                self.step(Dir::Home, false);
                return true;
            }
            VK_RETURN => {
                self.end_rename(true);
                return true;
            }
            VK_ESCAPE if renaming => {
                self.end_rename(false);
                return true;
            }
            VK_ESCAPE => {
                self.search_focus = false;
                self.act(Act::ClearSearch, 0.0, 0.0);
                return true;
            }
            VK_LEFT => f.go(if ctrl { Move::WordLeft } else { Move::Left }, shift),
            VK_RIGHT => f.go(if ctrl { Move::WordRight } else { Move::Right }, shift),
            VK_HOME => f.go(Move::Home, shift),
            VK_END => f.go(Move::End, shift),
            VK_BACK => {
                f.backspace(ctrl);
                changed = true;
            }
            VK_DELETE => {
                f.delete();
                changed = true;
            }
            VK_A if ctrl => f.select_all(),
            VK_C | VK_X if ctrl => {
                let t = f.selected();
                if !t.is_empty() && shell::copy_text(hwnd, &t) && vk == VK_X {
                    f.insert("");
                    changed = true;
                }
            }
            VK_V if ctrl => {
                if let Some(t) = shell::paste_text(hwnd) {
                    f.insert(&t);
                    changed = true;
                }
            }
            _ => return false,
        }
        if changed && many {
            self.many_changed();
        } else if changed && !renaming {
            self.search_changed();
        }
        true
    }

    /// A typed character: goes to the field being edited, or jumps to a file.
    pub fn typed(&mut self, c: char) {
        if c.is_control() {
            return;
        }
        self.redraw();
        if let Some(m) = self.many() {
            m.fields[m.focus].insert(&c.to_string());
            self.many_changed();
        } else if let Some(r) = &mut self.rename {
            r.field.insert(&c.to_string());
        } else if self.search_focus {
            self.pane().query.insert(&c.to_string());
            self.search_changed();
        } else if c != ' ' && self.quick.is_none() && matches!(self.panel, Panel::None) {
            if self.typed.1.elapsed() > Duration::from_millis(900) {
                self.typed.0.clear();
            }
            self.typed.0.push(c);
            self.typed.1 = Instant::now();
            let q = model::fold(&self.typed.0);
            let p = self.pane();
            if let Some(i) = p
                .shown
                .iter()
                .position(|e| model::fold(&e.name).starts_with(&q))
            {
                p.sel.only(i);
                self.reveal();
            }
        }
    }

    /// The wheel's button: a folder in another tab, or closes a tab.
    pub fn middle_click(&mut self, x: f32, y: f32) {
        if self.quick.is_some() || !matches!(self.panel, Panel::None) {
            return;
        }
        match self.hit(x, y) {
            Some(Act::Item(p, i)) => {
                if let Some(e) = self.panes[p].shown.get(i).filter(|e| e.is_dir()) {
                    self.new_tab(p, e.path.clone(), false);
                }
            }
            Some(Act::Place(p) | Act::Crumb(p)) => self.new_tab(self.active, p, false),
            Some(Act::Tab(p, i) | Act::TabClose(p, i)) => self.close_tab(p, i),
            _ => {}
        }
    }

    pub fn mouse_button(&mut self, back: bool) {
        self.quick = None;
        self.history(back);
    }

    /// The graphics device was lost (driver update, sleep): starts again.
    pub fn rebuild(&mut self, gfx: Rc<Gfx>) -> windows::core::Result<()> {
        self.surface = None;
        self.kit = Rc::new(Kit::new(gfx)?);
        self.thumbs.clear();
        self.peeks.clear();
        if self.quick.is_some() {
            self.open_quick();
        }
        Ok(())
    }

    /// Whether everything asked for has arrived (used for screenshots).
    pub fn settled(&self) -> bool {
        let far = |p: &Pane| {
            p.hunt.as_ref().is_some_and(|h| h.leash.is_some())
                || p.weigh.as_ref().is_some_and(|w| w.leash.is_some())
        };
        !self.panes.iter().any(|p| p.loading || far(p))
            && !self.thumbs.values().any(|t| matches!(t.0, Cached::Waiting))
            && !self.peeks.values().any(|t| matches!(t.0, Cached::Waiting))
            && !matches!(self.quick.as_ref().map(|q| &q.shown), Some(Shown::Loading))
    }
}

pub fn has_picture(k: Kind) -> bool {
    !matches!(k, Kind::Folder | Kind::Audio | Kind::Text | Kind::Archive)
}
