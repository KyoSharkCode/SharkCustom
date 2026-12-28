//! Pinned apps: where they come from, their icons, and which ones are running.

use crate::winutil::*;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use windows::Win32::Foundation::{HWND, LPARAM};
use windows::Win32::Graphics::Direct2D::ID2D1Bitmap1;
use windows::Win32::Graphics::Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute};
use windows::Win32::Storage::FileSystem::FILE_FLAGS_AND_ATTRIBUTES;
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, CoCreateInstance, IPersistFile, STGM_READ,
};
use windows::Win32::UI::Controls::{IImageList, ILD_TRANSPARENT};
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{BOOL, Interface, PCWSTR};

pub struct PinnedApp {
    pub name: String,
    /// What we open on click (.lnk or .exe), as given.
    pub launch: String,
    /// Lowercase executable path used to match running windows (empty if unknown, e.g. store apps).
    pub target: String,
    pub icon: Option<ID2D1Bitmap1>,
    /// Set for apps pinned from the launcher: their id in shell:AppsFolder.
    pub app_id: Option<String>,
}

/// One entry of the user's own pinned list (`fijadas.txt`).
#[derive(Clone, PartialEq, Debug)]
pub enum Pin {
    /// A file: shortcut or program.
    Path(String),
    /// An app from the launcher (shell:AppsFolder id) and its name.
    App(String, String),
}

fn pins_path() -> PathBuf {
    crate::config::data_dir().join("fijadas.txt")
}

fn launcher_pins_path() -> PathBuf {
    crate::config::data_dir().join("fijadas_lanzador.txt")
}

fn read_pins(path: &Path) -> Option<Vec<Pin>> {
    let text = std::fs::read_to_string(path).ok()?;
    Some(
        text.lines()
            .filter_map(|l| {
                let mut parts = l.split('\t');
                match (parts.next(), parts.next(), parts.next()) {
                    (Some("ruta"), Some(p), _) => Some(Pin::Path(p.to_string())),
                    (Some("app"), Some(id), Some(name)) => {
                        Some(Pin::App(id.to_string(), name.to_string()))
                    }
                    _ => None,
                }
            })
            .collect(),
    )
}

fn write_pins(path: &Path, pins: &[Pin]) {
    let text: String = pins
        .iter()
        .map(|p| match p {
            Pin::Path(path) => format!("ruta\t{path}\n"),
            Pin::App(id, name) => format!("app\t{id}\t{name}\n"),
        })
        .collect();
    if let Err(e) = std::fs::write(path, text) {
        crate::log!("No pude guardar las apps fijadas: {e}");
    }
}

/// The launcher's own pinned list (`fijadas_lanzador.txt`); until the user changes
/// it, a copy of the bar's.
pub fn load_launcher_pins(bar: &[Pin]) -> Vec<Pin> {
    read_pins(&launcher_pins_path()).unwrap_or_else(|| bar.to_vec())
}

pub fn save_launcher_pins(pins: &[Pin]) {
    write_pins(&launcher_pins_path(), pins);
}

/// The pinned list. Until the user pins or unpins something from SharkCustom, it is
/// `[barra] apps` from the config, or else the same apps pinned on the Windows taskbar.
pub fn load_pins(configured: &[String]) -> Vec<Pin> {
    if let Some(pins) = read_pins(&pins_path()) {
        return pins;
    }
    let paths: Vec<PathBuf> = if configured.is_empty() {
        taskbar_pins()
    } else {
        configured.iter().map(PathBuf::from).collect()
    };
    paths
        .into_iter()
        .map(|p| Pin::Path(p.to_string_lossy().to_string()))
        .collect()
}

pub fn save_pins(pins: &[Pin]) {
    write_pins(&pins_path(), pins);
}

/// Executable behind a shell:AppsFolder entry (empty for Store apps).
pub fn app_target(id: &str) -> String {
    use windows::Win32::Foundation::PROPERTYKEY;
    // PKEY_Link_TargetParsingPath
    const KEY: PROPERTYKEY = PROPERTYKEY {
        fmtid: windows::core::GUID::from_u128(0xb9b4b3fc_2b51_4a42_b5d8_324146afcf25),
        pid: 2,
    };
    unsafe {
        let path = wide(&format!("shell:AppsFolder\\{id}"));
        let Ok(item) =
            SHCreateItemFromParsingName::<_, _, IShellItem2>(PCWSTR(path.as_ptr()), None)
        else {
            return String::new();
        };
        match item.GetString(&KEY) {
            Ok(p) => {
                let s = p.to_string().unwrap_or_default().to_lowercase();
                windows::Win32::System::Com::CoTaskMemFree(Some(p.0 as *const _));
                s
            }
            Err(_) => String::new(),
        }
    }
}

/// Loads the pinned apps. Returns the pins that could be loaded (a deleted shortcut
/// drops out) and their apps, in the same order.
pub fn load_pinned(pins: &[Pin], gfx: &crate::gfx::Gfx) -> (Vec<Pin>, Vec<PinnedApp>) {
    let mut kept = Vec::new();
    let mut apps = Vec::new();
    for pin in pins {
        let app = match pin {
            Pin::Path(p) => from_path(Path::new(p), gfx),
            Pin::App(id, name) => Some(PinnedApp {
                name: name.clone(),
                launch: String::new(),
                target: {
                    let t = app_target(id);
                    if t.is_empty() || t.contains("\\windowsapps\\") {
                        format!("{APP_KEY}{}", id.to_lowercase())
                    } else {
                        t
                    }
                },
                icon: crate::launcher::app_icon(gfx, id, 128),
                app_id: Some(id.clone()),
            }),
        };
        if let Some(a) = app {
            kept.push(pin.clone());
            apps.push(a);
        }
    }
    (kept, apps)
}

/// Executable path -> first visible top-level window of that program.
/// App windows by program key, in Z order (the frontmost first).
pub type Running = HashMap<String, Vec<HWND>>;

fn from_path(p: &Path, gfx: &crate::gfx::Gfx) -> Option<PinnedApp> {
    if !p.exists() {
        return None;
    }
    let launch = p.to_string_lossy().to_string();
    let is_lnk = p.extension().is_some_and(|e| e.eq_ignore_ascii_case("lnk"));
    let target = if is_lnk {
        resolve_lnk(p)
            .filter(|t| !t.contains("\\windowsapps\\"))
            .or_else(|| lnk_app_id(p).map(|id| format!("{APP_KEY}{}", id.to_lowercase())))
            .unwrap_or_default()
    } else {
        launch.to_lowercase()
    };
    let name = p
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_default();
    let icon = file_icon(&launch).and_then(|h| gfx.icon_bitmap(h));
    Some(PinnedApp {
        name,
        launch,
        target,
        icon,
        app_id: None,
    })
}

/// An entry for a running program that is not pinned (shown after the pinned ones).
pub fn app_for_exe(path: &str, gfx: &crate::gfx::Gfx) -> PinnedApp {
    let name = Path::new(path)
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_default();
    PinnedApp {
        name,
        launch: path.to_string(),
        target: path.to_string(),
        icon: file_icon(path).and_then(|h| gfx.icon_bitmap(h)),
        app_id: None,
    }
}

/// Programs whose windows we don't list as their own app: hosts that run other apps
/// (their icon and launch path would be wrong).
pub fn is_host_process(path: &str) -> bool {
    matches!(
        file_name(path),
        "applicationframehost.exe" | "shellexperiencehost.exe" | "startmenuexperiencehost.exe"
    )
}

/// The shortcuts Windows keeps for the apps pinned to its own taskbar.
fn taskbar_pins() -> Vec<PathBuf> {
    let Some(appdata) = std::env::var_os("APPDATA") else {
        return Vec::new();
    };
    let dir =
        Path::new(&appdata).join(r"Microsoft\Internet Explorer\Quick Launch\User Pinned\TaskBar");
    let mut v: Vec<PathBuf> = std::fs::read_dir(dir)
        .map(|rd| {
            rd.filter_map(|e| e.ok().map(|e| e.path()))
                .filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("lnk")))
                .collect()
        })
        .unwrap_or_default();
    v.sort();
    v
}

/// App id stored in a shortcut (Store apps pinned to the Windows taskbar have no path).
fn lnk_app_id(path: &Path) -> Option<String> {
    use windows::Win32::Foundation::PROPERTYKEY;
    use windows::Win32::System::Com::StructuredStorage::PropVariantToStringAlloc;
    use windows::Win32::UI::Shell::PropertiesSystem::IPropertyStore;
    const KEY: PROPERTYKEY = PROPERTYKEY {
        fmtid: windows::core::GUID::from_u128(0x9f4c2855_9f79_4b39_a8d0_e1d42de1d5f3),
        pid: 5,
    };
    unsafe {
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).ok()?;
        let file: IPersistFile = link.cast().ok()?;
        let wpath = wide(&path.to_string_lossy());
        file.Load(PCWSTR(wpath.as_ptr()), STGM_READ).ok()?;
        let store: IPropertyStore = link.cast().ok()?;
        let v = store.GetValue(&KEY).ok()?;
        let p = PropVariantToStringAlloc(&v).ok()?;
        let s = p.to_string().unwrap_or_default();
        windows::Win32::System::Com::CoTaskMemFree(Some(p.0 as *const _));
        (!s.is_empty()).then_some(s)
    }
}

fn resolve_lnk(path: &Path) -> Option<String> {
    unsafe {
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).ok()?;
        let file: IPersistFile = link.cast().ok()?;
        let wpath = wide(&path.to_string_lossy());
        file.Load(PCWSTR(wpath.as_ptr()), STGM_READ).ok()?;
        let mut buf = [0u16; 1024];
        link.GetPath(&mut buf, std::ptr::null_mut(), 0).ok()?;
        let s = from_wide(&buf).to_lowercase();
        (!s.is_empty()).then_some(s)
    }
}

/// 48 px shell icon for a file (falls back to 32 px).
fn file_icon(path: &str) -> Option<HICON> {
    unsafe {
        let wpath = wide(path);
        let mut info = SHFILEINFOW::default();
        let r = SHGetFileInfoW(
            PCWSTR(wpath.as_ptr()),
            FILE_FLAGS_AND_ATTRIBUTES(0),
            Some(&mut info),
            std::mem::size_of::<SHFILEINFOW>() as u32,
            SHGFI_SYSICONINDEX,
        );
        if r != 0
            && let Ok(list) = SHGetImageList::<IImageList>(SHIL_EXTRALARGE as i32)
            && let Ok(icon) = list.GetIcon(info.iIcon, ILD_TRANSPARENT.0)
            && !icon.is_invalid()
        {
            return Some(icon);
        }
        let mut info = SHFILEINFOW::default();
        SHGetFileInfoW(
            PCWSTR(wpath.as_ptr()),
            FILE_FLAGS_AND_ATTRIBUTES(0),
            Some(&mut info),
            std::mem::size_of::<SHFILEINFOW>() as u32,
            SHGFI_ICON | SHGFI_LARGEICON,
        );
        (!info.hIcon.is_invalid()).then_some(info.hIcon)
    }
}

/// Visible top-level app windows (what a taskbar would show), by executable path.
pub fn running_windows() -> Running {
    let mut map: Running = HashMap::new();
    unsafe {
        let _ = EnumWindows(Some(enum_proc), LPARAM(&mut map as *mut Running as isize));
    }
    map
}

/// App windows in Z order (the front one first), which is the order they were last
/// used in: what Alt+Tab lists.
pub fn windows_in_z_order() -> Vec<HWND> {
    let mut v: Vec<HWND> = Vec::new();
    unsafe extern "system" fn collect(hwnd: HWND, lp: LPARAM) -> BOOL {
        let v = unsafe { &mut *(lp.0 as *mut Vec<HWND>) };
        if is_app_window(hwnd) {
            v.push(hwnd);
        }
        true.into()
    }
    unsafe {
        let _ = EnumWindows(Some(collect), LPARAM(&mut v as *mut Vec<HWND> as isize));
    }
    v
}

unsafe extern "system" fn enum_proc(hwnd: HWND, lp: LPARAM) -> BOOL {
    let map = unsafe { &mut *(lp.0 as *mut Running) };
    if is_app_window(hwnd)
        && let Some(key) = window_key(hwnd)
    {
        map.entry(key).or_default().push(hwnd);
    }
    true.into()
}

/// Prefix of the keys for Store (packaged) apps: "app:" + their lowercase app id.
pub const APP_KEY: &str = "app:";

/// How a window is grouped on the bar: its program's path, or for Store apps (hosted
/// by ApplicationFrameHost or installed under WindowsApps) "app:" + their app id.
pub fn window_key(hwnd: HWND) -> Option<String> {
    let path = process_path(window_pid(hwnd))?;
    let host = is_host_process(&path);
    if host || path.contains("\\windowsapps\\") {
        let id = window_app_id(hwnd).or_else(|| process_app_id(window_pid(hwnd)));
        return match id {
            Some(id) => Some(format!("{APP_KEY}{}", id.to_lowercase())),
            // A packaged program without an id still shows as its program.
            None if !host => Some(path),
            None => None,
        };
    }
    Some(path)
}

/// The app id (AUMID) of a window: from its property store, or for a Store app
/// frame, from the process of the app window inside it.
pub fn window_app_id(hwnd: HWND) -> Option<String> {
    use windows::Win32::Foundation::PROPERTYKEY;
    use windows::Win32::System::Com::StructuredStorage::PropVariantToStringAlloc;
    use windows::Win32::UI::Shell::PropertiesSystem::{
        IPropertyStore, SHGetPropertyStoreForWindow,
    };
    // PKEY_AppUserModel_ID
    const KEY: PROPERTYKEY = PROPERTYKEY {
        fmtid: windows::core::GUID::from_u128(0x9f4c2855_9f79_4b39_a8d0_e1d42de1d5f3),
        pid: 5,
    };
    unsafe {
        if let Ok(store) = SHGetPropertyStoreForWindow::<IPropertyStore>(hwnd)
            && let Ok(v) = store.GetValue(&KEY)
            && let Ok(p) = PropVariantToStringAlloc(&v)
        {
            let s = p.to_string().unwrap_or_default();
            windows::Win32::System::Com::CoTaskMemFree(Some(p.0 as *const _));
            if !s.is_empty() {
                return Some(s);
            }
        }
        // ApplicationFrameWindow hosts a CoreWindow from the real app's process.
        let mut pid = 0u32;
        let _ = EnumChildWindows(
            Some(hwnd),
            Some(core_proc),
            LPARAM(&mut pid as *mut u32 as isize),
        );
        (pid != 0).then(|| process_app_id(pid)).flatten()
    }
}

unsafe extern "system" fn core_proc(hwnd: HWND, lp: LPARAM) -> BOOL {
    let mut class = [0u16; 64];
    let n = unsafe { GetClassNameW(hwnd, &mut class) } as usize;
    if String::from_utf16_lossy(&class[..n]) == "Windows.UI.Core.CoreWindow" {
        unsafe { *(lp.0 as *mut u32) = window_pid(hwnd) };
        return false.into();
    }
    true.into()
}

fn process_app_id(pid: u32) -> Option<String> {
    use windows::Win32::Storage::Packaging::Appx::GetApplicationUserModelId;
    use windows::Win32::System::Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut buf = [0u16; 256];
        let mut len = buf.len() as u32;
        let r =
            GetApplicationUserModelId(h, &mut len, Some(windows::core::PWSTR(buf.as_mut_ptr())));
        let _ = windows::Win32::Foundation::CloseHandle(h);
        (r.is_ok()).then(|| from_wide(&buf))
    }
}

/// Entry for a running Store app that is not pinned.
pub fn app_for_id(key: &str, gfx: &crate::gfx::Gfx) -> Option<PinnedApp> {
    let lower = key.strip_prefix(APP_KEY)?;
    // The key is lowercase; shell:AppsFolder ignores case, but keep the real id
    // from a running window for launching.
    let id = lower.to_string();
    let name = app_name(&id).unwrap_or_else(|| id.clone());
    Some(PinnedApp {
        name,
        launch: String::new(),
        target: key.to_string(),
        icon: crate::launcher::app_icon(gfx, &id, 128),
        app_id: Some(id),
    })
}

/// Display name of a shell:AppsFolder entry.
fn app_name(id: &str) -> Option<String> {
    unsafe {
        let path = wide(&format!("shell:AppsFolder\\{id}"));
        let item: IShellItem = SHCreateItemFromParsingName(PCWSTR(path.as_ptr()), None).ok()?;
        let p = item.GetDisplayName(SIGDN_NORMALDISPLAY).ok()?;
        let s = p.to_string().ok();
        windows::Win32::System::Com::CoTaskMemFree(Some(p.0 as *const _));
        s
    }
}

fn is_app_window(hwnd: HWND) -> bool {
    unsafe {
        if !IsWindowVisible(hwnd).as_bool() {
            return false;
        }
        if GetWindow(hwnd, GW_OWNER).is_ok_and(|o| !o.is_invalid()) {
            return false;
        }
        let ex = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
        if ex & WS_EX_TOOLWINDOW.0 != 0 {
            return false;
        }
        if GetWindowTextLengthW(hwnd) == 0 {
            return false;
        }
        // The desktop itself ("Program Manager") is not an app window.
        let mut class = [0u16; 32];
        let n = GetClassNameW(hwnd, &mut class) as usize;
        let class = String::from_utf16_lossy(&class[..n]);
        if class == "Progman" || class == "WorkerW" {
            return false;
        }
        let mut cloaked = 0u32;
        let _ = DwmGetWindowAttribute(hwnd, DWMWA_CLOAKED, &mut cloaked as *mut u32 as *mut _, 4);
        cloaked == 0
    }
}

/// Taskbar-like click: focus the app, minimize it if it is already in front, or start it.
pub fn activate_or_launch(app: &PinnedApp, running: &Running) {
    unsafe {
        if let Some(wins) = (!app.target.is_empty())
            .then(|| running.get(&app.target))
            .flatten()
            .filter(|w| !w.is_empty())
        {
            let fg = GetForegroundWindow();
            // Several windows: each click brings the next one (the frontmost is first,
            // so the one at the back comes forward), like Windows does.
            let hwnd = if wins.len() > 1 && wins.contains(&fg) {
                *wins.last().unwrap_or(&wins[0])
            } else {
                wins[0]
            };
            // Async: the window's own thread minimizes or restores it, so Windows can
            // ask us (HSHELL_GETMINRECT) where to animate once we are free to answer.
            if GetForegroundWindow() == hwnd && !IsIconic(hwnd).as_bool() {
                let _ = ShowWindowAsync(hwnd, SW_MINIMIZE);
            } else {
                if IsIconic(hwnd).as_bool() {
                    let _ = ShowWindowAsync(hwnd, SW_RESTORE);
                }
                let _ = SetForegroundWindow(hwnd);
            }
            return;
        }
    }
    launch_new(app);
}

/// Opens one more window or copy of the app (middle click, Shift+click).
pub fn launch_new(app: &PinnedApp) {
    unsafe {
        if let Some(id) = &app.app_id {
            crate::launcher::launch(id);
            return;
        }
        if app.launch.is_empty() {
            return;
        }
        let w = wide(&app.launch);
        let r = ShellExecuteW(
            None,
            windows::core::w!("open"),
            PCWSTR(w.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        );
        if (r.0 as isize) <= 32 {
            crate::log!("No pude abrir {} (código {})", app.launch, r.0 as isize);
        }
    }
}

/// Monitors that currently show a maximized app window.
pub fn maximized_monitors() -> std::collections::HashSet<isize> {
    let mut set = std::collections::HashSet::new();
    unsafe {
        let _ = EnumWindows(Some(max_proc), LPARAM(&mut set as *mut _ as isize));
    }
    set
}

unsafe extern "system" fn max_proc(hwnd: HWND, lp: LPARAM) -> BOOL {
    let set = unsafe { &mut *(lp.0 as *mut std::collections::HashSet<isize>) };
    unsafe {
        if IsZoomed(hwnd).as_bool()
            && !IsIconic(hwnd).as_bool()
            && is_app_window(hwnd)
            && window_pid(hwnd) != std::process::id()
        {
            let m = windows::Win32::Graphics::Gdi::MonitorFromWindow(
                hwnd,
                windows::Win32::Graphics::Gdi::MONITOR_DEFAULTTONEAREST,
            );
            set.insert(m.0 as isize);
        }
    }
    true.into()
}

/// A new ordinary window that pokes out of its monitor's work area (under one of
/// our bars) is moved inside it, and shrunk if it is too big and can be resized,
/// as Windows does with its own taskbar. Maximized, minimized, full-screen and
/// caption-less windows are left alone. Returns the monitor it was fitted on.
pub fn fit_into_work(h: HWND) -> Option<windows::Win32::Graphics::Gdi::HMONITOR> {
    use windows::Win32::Foundation::RECT;
    use windows::Win32::Graphics::Dwm::DWMWA_EXTENDED_FRAME_BOUNDS;
    use windows::Win32::Graphics::Gdi::{MONITOR_DEFAULTTONEAREST, MonitorFromWindow};
    unsafe {
        if !IsWindowVisible(h).as_bool() || IsZoomed(h).as_bool() || IsIconic(h).as_bool() {
            return None;
        }
        let style = GetWindowLongW(h, GWL_STYLE) as u32;
        let ex = GetWindowLongW(h, GWL_EXSTYLE) as u32;
        if style & WS_CAPTION.0 != WS_CAPTION.0 || ex & WS_EX_TOOLWINDOW.0 != 0 {
            return None;
        }
        let mon = MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST);
        let (_, work) = monitor_rects(mon);
        let mut outer = RECT::default();
        GetWindowRect(h, &mut outer).ok()?;
        // What is seen: the window without its invisible resize borders.
        let mut seen = outer;
        let _ = DwmGetWindowAttribute(
            h,
            DWMWA_EXTENDED_FRAME_BOUNDS,
            &mut seen as *mut _ as *mut _,
            std::mem::size_of::<RECT>() as u32,
        );
        if seen.left >= work.left
            && seen.top >= work.top
            && seen.right <= work.right
            && seen.bottom <= work.bottom
        {
            return None;
        }
        // Invisible borders on each side, kept around the new visible rectangle.
        let (bl, bt, br, bb) = (
            seen.left - outer.left,
            seen.top - outer.top,
            outer.right - seen.right,
            outer.bottom - seen.bottom,
        );
        let resizable = style & WS_THICKFRAME.0 != 0;
        let (mut w, mut hh) = (seen.right - seen.left, seen.bottom - seen.top);
        if resizable {
            w = w.min(work.right - work.left);
            hh = hh.min(work.bottom - work.top);
        }
        let x = seen.left.clamp(work.left, (work.right - w).max(work.left));
        let y = seen.top.clamp(work.top, (work.bottom - hh).max(work.top));
        SetWindowPos(
            h,
            None,
            x - bl,
            y - bt,
            w + bl + br,
            hh + bt + bb,
            SWP_NOZORDER | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS,
        )
        .ok()?;
        Some(mon)
    }
}
