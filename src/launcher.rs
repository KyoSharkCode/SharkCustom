//! The launcher: a centered search window opened with the Windows key (or a click on
//! the SharkCustom button). It searches every installed app, the same list Start uses
//! (desktop and Store apps), and shows the pinned apps and the last ones opened.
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

const W: f32 = 400.0;
const H: f32 = 500.0;
const PAD: f32 = 14.0;
const MAX_RESULTS: usize = 7;
const REFRESH: Duration = Duration::from_secs(600);
const MAX_RECENTS: usize = 6;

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
    App(String, String),
    Settings,
    Lock,
    Sleep,
    Restart,
    Shutdown,
}

struct Item {
    r: D2D_RECT_F,
    act: Act,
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
    /// Number of `items` that are list entries (the rest are footer buttons).
    n_list: usize,
    icons: HashMap<String, Option<ID2D1Bitmap1>>,
    index: Arc<Mutex<Option<Vec<Entry>>>>,
    loaded_at: Option<Instant>,
    loading: Arc<std::sync::atomic::AtomicBool>,
    recents: Vec<Entry>,
    user: String,
}

fn v(x: f32, y: f32) -> Vector2 {
    Vector2 { X: x, Y: y }
}

fn recents_path() -> std::path::PathBuf {
    crate::config::data_dir().join("recientes.txt")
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

fn short(name: &str, max: usize) -> String {
    if name.chars().count() <= max {
        name.to_string()
    } else {
        let mut s: String = name.chars().take(max - 1).collect();
        s.push('…');
        s
    }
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
            icons: HashMap::new(),
            index: Arc::new(Mutex::new(None)),
            loaded_at: None,
            loading: Arc::new(std::sync::atomic::AtomicBool::new(false)),
            recents: load_recents(),
            user: std::env::var("USERNAME").unwrap_or_default(),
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

    /// Shows the launcher centered on the monitor under the mouse and takes the keyboard.
    pub fn show(&mut self, gfx: &Gfx, pinned: &[PinnedApp]) {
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
        unsafe {
            let _ = SetWindowPos(self.hwnd, Some(HWND_TOPMOST), x, y, w, h, SWP_NOACTIVATE);
        }
        match &mut self.surface {
            Some(s) => {
                let _ = s.resize(w as u32, h as u32);
            }
            None => match gfx.surface(self.hwnd, w as u32, h as u32) {
                Ok(s) => {
                    gfx.pop_in(&s);
                    self.surface = Some(s);
                }
                Err(e) => {
                    crate::log!("No pude crear la superficie del lanzador: {e}");
                    return;
                }
            },
        }
        self.open = true;
        self.draw(gfx, pinned);
        unsafe {
            let _ = ShowWindow(self.hwnd, SW_SHOW);
            take_focus(self.hwnd);
        }
    }

    /// Hides the launcher and frees its GPU surface.
    pub fn hide(&mut self, gfx: &Gfx) {
        if !self.open {
            return;
        }
        self.open = false;
        if let Some(s) = self.surface.take() {
            gfx.retire(self.hwnd, s);
        }
        if self.icons.len() > 40 {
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

    pub fn on_char(&mut self, c: u32, gfx: &Gfx, pinned: &[PinnedApp]) {
        match c {
            0x08 => {
                self.query.pop();
            }
            0x7F => self.query.clear(),
            c if c >= 0x20 => {
                if let Some(ch) = char::from_u32(c) {
                    self.query.push(ch);
                }
            }
            _ => return,
        }
        self.confirm = None;
        self.sel = if self.query.trim().is_empty() {
            None
        } else {
            Some(0)
        };
        self.draw(gfx, pinned);
    }

    /// Arrow keys, Enter and Escape. Returns what to do, if anything.
    pub fn on_key(&mut self, vk: u16, gfx: &Gfx, pinned: &[PinnedApp]) -> Option<Act> {
        let n = self.n_list;
        match VIRTUAL_KEY(vk) {
            VK_ESCAPE => {
                self.hide(gfx);
                None
            }
            VK_RETURN => {
                let i = self
                    .sel
                    .or((n > 0 && !self.query.trim().is_empty()).then_some(0))?;
                self.items.get(i).map(|it| it.act.clone())
            }
            VK_DOWN | VK_RIGHT if n > 0 => {
                self.sel = Some(self.sel.map_or(0, |s| (s + 1).min(n - 1)));
                self.draw(gfx, pinned);
                None
            }
            VK_UP | VK_LEFT if n > 0 => {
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
        let h = self.hit(x, y);
        if h != self.hover {
            self.hover = h;
            self.draw(gfx, pinned);
        }
    }

    /// The list entry under the point (for the right-click menu).
    pub fn act_at(&self, x: i32, y: i32) -> Option<Act> {
        let i = self.hit(x, y)?;
        (i < self.n_list).then(|| self.items[i].act.clone())
    }

    /// A click: returns what to do. Restart and shut down ask for a second click.
    pub fn click(&mut self, x: i32, y: i32, gfx: &Gfx, pinned: &[PinnedApp]) -> Option<Act> {
        let act = self.items.get(self.hit(x, y)?)?.act.clone();
        if matches!(act, Act::Restart | Act::Shutdown) && self.confirm.as_ref() != Some(&act) {
            self.confirm = Some(act);
            self.draw(gfx, pinned);
            return None;
        }
        Some(act)
    }

    fn icon_for(&mut self, gfx: &Gfx, id: &str) -> Option<ID2D1Bitmap1> {
        // Ask the shell for a large image and let the GPU scale it down smoothly:
        // small sizes from the shell are often blocky resamples of big icons.
        let size = 128;
        self.icons
            .entry(id.to_string())
            .or_insert_with(|| app_icon(gfx, id, size))
            .clone()
    }

    /// Lays out the current content into `items` and paints it.
    pub fn draw(&mut self, gfx: &Gfx, pinned: &[PinnedApp]) {
        if !self.open || self.surface.is_none() {
            return;
        }
        // What the list shows: search results, or pinned + recent apps.
        let searching = !self.query.trim().is_empty();
        let index = self.index.lock().ok().and_then(|g| g.clone());
        let mut rows: Vec<(Act, String, Option<ID2D1Bitmap1>)> = Vec::new();
        let mut grid: Vec<(Act, String, Option<ID2D1Bitmap1>)> = Vec::new();
        if searching {
            if let Some(entries) = &index {
                let names: Vec<&str> = entries.iter().map(|e| e.name.as_str()).collect();
                for i in search::rank(&names, &self.query, MAX_RESULTS) {
                    let e = &entries[i];
                    let icon = self.icon_for(gfx, &e.id);
                    rows.push((Act::App(e.id.clone(), e.name.clone()), e.name.clone(), icon));
                }
            }
        } else {
            for (i, p) in pinned.iter().take(8).enumerate() {
                grid.push((Act::Pinned(i), p.name.clone(), p.icon.clone()));
            }
            let recents: Vec<Entry> = self
                .recents
                .iter()
                .filter(|e| {
                    index
                        .as_ref()
                        .is_none_or(|ix| ix.iter().any(|x| x.id == e.id))
                })
                .take(3)
                .cloned()
                .collect();
            for e in recents {
                let icon = self.icon_for(gfx, &e.id);
                rows.push((Act::App(e.id.clone(), e.name.clone()), e.name, icon));
            }
        }

        let p = |v: f32| (v * self.scale).round();
        let (w, h) = (p(W), p(H));
        let mut items: Vec<Item> = Vec::new();
        let mut labels: Vec<(String, f32)> = Vec::new();
        let mut y = p(PAD + 44.0 + 12.0);
        let (l, r) = (p(PAD), w - p(PAD));
        if searching {
            labels.push(("RESULTADOS".into(), y));
            y += p(22.0);
            for (act, _, _) in &rows {
                items.push(Item {
                    r: rect(l, y, r, y + p(44.0)),
                    act: act.clone(),
                });
                y += p(46.0);
            }
        } else {
            if !grid.is_empty() {
                labels.push(("FIJADAS".into(), y));
                y += p(22.0);
                let cw = (r - l - p(12.0)) / 4.0;
                for (i, (act, _, _)) in grid.iter().enumerate() {
                    let (cx, cy) = ((i % 4) as f32, (i / 4) as f32);
                    let x0 = l + cx * (cw + p(4.0));
                    let y0 = y + cy * p(76.0);
                    items.push(Item {
                        r: rect(x0, y0, x0 + cw, y0 + p(72.0)),
                        act: act.clone(),
                    });
                }
                y += p(76.0) * grid.len().div_ceil(4) as f32 + p(6.0);
            }
            if !rows.is_empty() {
                labels.push(("RECIENTES".into(), y));
                y += p(22.0);
                for (act, _, _) in &rows {
                    items.push(Item {
                        r: rect(l, y, r, y + p(38.0)),
                        act: act.clone(),
                    });
                    y += p(40.0);
                }
            }
        }
        self.n_list = items.len();
        let foot = h - p(PAD) - p(36.0);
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
        self.items = items;
        if self.sel.is_some_and(|s| s >= self.n_list) {
            self.sel = self.n_list.checked_sub(1);
        }
        if self.hover.is_some_and(|s| s >= self.items.len()) {
            self.hover = None;
        }

        let Some(s) = &self.surface else { return };
        let res = gfx.draw(s, |dc| {
            if let Err(e) = self.paint(gfx, dc, w, h, searching, &index, &grid, &rows, &labels) {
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
        index: &Option<Vec<Entry>>,
        grid: &[(Act, String, Option<ID2D1Bitmap1>)],
        rows: &[(Act, String, Option<ID2D1Bitmap1>)],
        labels: &[(String, f32)],
    ) -> Result<()> {
        let p = |v: f32| (v * self.scale).round();
        let (ar, ag, ab) = crate::theme::get().accent;
        let text = gfx.brush(th::text(1.0))?;
        let dim = gfx.brush(th::soft(1.0))?;
        let hover = gfx.brush(th::ink(0.07))?;
        let selected = gfx.brush(color(ar, ag, ab, 0.16))?;
        let draw_text =
            |s: &str, f: &IDWriteTextFormat, r: D2D_RECT_F, b: &ID2D1SolidColorBrush| {
                let t: Vec<u16> = s.encode_utf16().collect();
                unsafe {
                    dc.DrawText(
                        &t,
                        f,
                        &r,
                        b,
                        D2D1_DRAW_TEXT_OPTIONS_CLIP,
                        DWRITE_MEASURING_MODE_NATURAL,
                    );
                }
            };
        let draw_icon = |bmp: &Option<ID2D1Bitmap1>, name: &str, r: D2D_RECT_F| -> Result<()> {
            unsafe {
                match bmp {
                    Some(b) => dc.DrawBitmap(
                        b,
                        Some(&r),
                        1.0,
                        D2D1_INTERPOLATION_MODE_HIGH_QUALITY_CUBIC,
                        None,
                        None,
                    ),
                    None => {
                        dc.FillRoundedRectangle(&rrect(r, (r.right - r.left) / 4.0), &hover);
                        let f = gfx
                            .text_format((r.right - r.left) * 0.45, DWRITE_FONT_WEIGHT_SEMI_BOLD)?;
                        f.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;
                        let letter: String =
                            name.chars().take(1).collect::<String>().to_uppercase();
                        draw_text(&letter, &f, r, &text);
                    }
                }
            }
            Ok(())
        };

        unsafe {
            // Panel.
            let panel = rect(0.5, 0.5, w - 0.5, h - 0.5);
            dc.FillRoundedRectangle(&rrect(panel, p(16.0)), &gfx.brush(th::surface(0.98))?);
            dc.DrawRoundedRectangle(
                &rrect(panel, p(16.0)),
                &gfx.brush(th::ink(0.08))?,
                1.0,
                None,
            );

            // Search box.
            let sb = rect(p(PAD), p(PAD), w - p(PAD), p(PAD + 44.0));
            dc.FillRoundedRectangle(&rrect(sb, p(12.0)), &gfx.brush(th::ink(0.06))?);
            dc.DrawRoundedRectangle(
                &rrect(sb, p(12.0)),
                &gfx.brush(color(ar, ag, ab, 0.45))?,
                1.0,
                None,
            );
            let (mx, my) = (sb.left + p(21.0), (sb.top + sb.bottom) / 2.0 - p(1.0));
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
            let f15 = gfx.text_format(p(15.0), DWRITE_FONT_WEIGHT_NORMAL)?;
            let tx = sb.left + p(40.0);
            let box_r = rect(tx, sb.top, sb.right - p(12.0), sb.bottom);
            if self.query.is_empty() {
                draw_text("Buscar apps", &f15, box_r, &dim);
            } else {
                draw_text(&self.query, &f15, box_r, &text);
            }
            let cx = (tx + gfx.text_width(&self.query, &f15)).min(box_r.right);
            dc.DrawLine(
                v(cx + 1.0, my - p(9.0)),
                v(cx + 1.0, my + p(10.0)),
                &gfx.brush(color(ar, ag, ab, 0.9))?,
                p(1.5),
                None,
            );

            // Section labels.
            let f11 = gfx.text_format(p(11.0), DWRITE_FONT_WEIGHT_SEMI_BOLD)?;
            for (t, y) in labels {
                draw_text(
                    t,
                    &f11,
                    rect(p(PAD + 6.0), *y, w - p(PAD), *y + p(18.0)),
                    &dim,
                );
            }

            // List items.
            let f14 = gfx.text_format(p(14.0), DWRITE_FONT_WEIGHT_NORMAL)?;
            let f13 = gfx.text_format(p(13.0), DWRITE_FONT_WEIGHT_NORMAL)?;
            let f12 = gfx.text_format(p(12.0), DWRITE_FONT_WEIGHT_NORMAL)?;
            let fname = gfx.text_format(p(11.0), DWRITE_FONT_WEIGHT_NORMAL)?;
            fname.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;
            let hint = gfx.text_format(p(11.0), DWRITE_FONT_WEIGHT_NORMAL)?;
            hint.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_TRAILING)?;
            let mut row_i = 0;
            for (i, it) in self.items.iter().take(self.n_list).enumerate() {
                let r = it.r;
                let is_sel = self.sel == Some(i);
                if is_sel {
                    dc.FillRoundedRectangle(&rrect(r, p(9.0)), &selected);
                } else if self.hover == Some(i) {
                    dc.FillRoundedRectangle(&rrect(r, p(9.0)), &hover);
                }
                let in_grid = !searching && i < grid.len();
                if in_grid {
                    let (_, name, icon) = &grid[i];
                    let s = p(34.0);
                    let cx = (r.left + r.right) / 2.0;
                    let ir = rect(
                        cx - s / 2.0,
                        r.top + p(8.0),
                        cx + s / 2.0,
                        r.top + p(8.0) + s,
                    );
                    draw_icon(icon, name, ir)?;
                    draw_text(
                        &short(name, 13),
                        &fname,
                        rect(
                            r.left + p(2.0),
                            ir.bottom + p(4.0),
                            r.right - p(2.0),
                            r.bottom - p(4.0),
                        ),
                        &text,
                    );
                } else {
                    let (_, name, icon) = &rows[row_i];
                    row_i += 1;
                    let s = if searching { p(28.0) } else { p(24.0) };
                    let cy = (r.top + r.bottom) / 2.0;
                    let ir = rect(
                        r.left + p(8.0),
                        cy - s / 2.0,
                        r.left + p(8.0) + s,
                        cy + s / 2.0,
                    );
                    draw_icon(icon, name, ir)?;
                    let f = if searching { &f14 } else { &f13 };
                    draw_text(
                        name,
                        f,
                        rect(ir.right + p(10.0), r.top, r.right - p(56.0), r.bottom),
                        &text,
                    );
                    if is_sel && searching {
                        draw_text(
                            "Intro",
                            &hint,
                            rect(r.right - p(60.0), r.top, r.right - p(10.0), r.bottom),
                            &dim,
                        );
                    }
                }
            }
            if searching && self.n_list == 0 {
                let msg = if index.is_none() {
                    "Cargando apps…"
                } else {
                    "No hay ninguna app con ese nombre."
                };
                let y = p(PAD + 44.0 + 12.0 + 22.0);
                draw_text(
                    msg,
                    &f13,
                    rect(p(PAD + 8.0), y, w - p(PAD), y + p(40.0)),
                    &dim,
                );
            }

            // Footer.
            let foot = h - p(PAD) - p(36.0);
            dc.DrawLine(
                v(p(PAD), foot - p(10.0)),
                v(w - p(PAD), foot - p(10.0)),
                &gfx.brush(th::ink(0.08))?,
                1.0,
                None,
            );
            let (msg, brush) = match self.confirm {
                Some(Act::Restart) => ("Pulsa otra vez para reiniciar", gfx.brush(th::warn(1.0))?),
                Some(Act::Shutdown) => ("Pulsa otra vez para apagar", gfx.brush(th::warn(1.0))?),
                _ => (self.user.as_str(), dim.clone()),
            };
            draw_text(
                msg,
                &f12,
                rect(p(PAD + 6.0), foot, w - p(PAD + 210.0), foot + p(36.0)),
                &brush,
            );
            let stroke = gfx.brush(th::soft(1.0))?;
            let warn = gfx.brush(th::bad(0.35))?;
            for (i, it) in self.items.iter().enumerate().skip(self.n_list) {
                let r = it.r;
                if self.confirm.as_ref() == Some(&it.act) {
                    dc.FillRoundedRectangle(&rrect(r, p(9.0)), &warn);
                } else if self.hover == Some(i) {
                    dc.FillRoundedRectangle(&rrect(r, p(9.0)), &hover);
                }
                let (cx, cy) = ((r.left + r.right) / 2.0, (r.top + r.bottom) / 2.0);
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
