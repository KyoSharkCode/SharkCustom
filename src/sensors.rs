//! Reads what game mode needs from Windows: the foreground fullscreen window, the
//! running processes and per-process GPU usage. Nothing here touches another
//! process' memory, so it is safe next to anti-cheat software.

use crate::gamemode::Fullscreen;
use crate::winutil::*;
use std::collections::HashMap;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::{MONITOR_DEFAULTTONEAREST, MonitorFromWindow};
use windows::Win32::System::Diagnostics::ToolHelp::*;
use windows::Win32::System::Performance::*;
use windows::Win32::UI::Shell::{QUNS_RUNNING_D3D_FULL_SCREEN, SHQueryUserNotificationState};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::w;

const SHELL_CLASSES: [&str; 4] = [
    "Progman",
    "WorkerW",
    "Shell_TrayWnd",
    "Shell_SecondaryTrayWnd",
];

const OVERLAYS: &[&str] = &[
    "screenclippinghost.exe",
    "snippingtool.exe",
    "gamebar.exe",
    "sharex.exe",
    "lightshot.exe",
    "greenshot.exe",
];

/// True while a screenshot or overlay tool is in front (Win+Shift+S and similar).
pub fn overlay_in_front() -> bool {
    unsafe {
        let hwnd = GetForegroundWindow();
        if hwnd.is_invalid() {
            return false;
        }
        let exe = process_path(window_pid(hwnd)).unwrap_or_default();
        let name = exe.rsplit('\\').next().unwrap_or("").to_lowercase();
        OVERLAYS.contains(&name.as_str())
    }
}

/// The foreground window, if it is an exclusive fullscreen app or a borderless
/// window that covers its whole monitor.
pub fn foreground_fullscreen(own_pid: u32) -> Option<Fullscreen> {
    unsafe {
        let hwnd = GetForegroundWindow();
        if hwnd.is_invalid() || IsIconic(hwnd).as_bool() {
            return None;
        }
        let pid = window_pid(hwnd);
        if pid == own_pid {
            return None;
        }
        let mut cls = [0u16; 64];
        let n = GetClassNameW(hwnd, &mut cls) as usize;
        let class = String::from_utf16_lossy(&cls[..n]);
        if SHELL_CLASSES.contains(&class.as_str()) {
            return None;
        }
        let exclusive =
            SHQueryUserNotificationState().is_ok_and(|s| s == QUNS_RUNNING_D3D_FULL_SCREEN);
        let monitor = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
        let (mon, _) = monitor_rects(monitor);
        let mut r = RECT::default();
        let _ = GetWindowRect(hwnd, &mut r);
        let covers = r.left <= mon.left
            && r.top <= mon.top
            && r.right >= mon.right
            && r.bottom >= mon.bottom;
        let style = GetWindowLongW(hwnd, GWL_STYLE) as u32;
        let borderless = style & WS_CAPTION.0 != WS_CAPTION.0 && style & WS_THICKFRAME.0 == 0;
        // A maximized window can also cover the monitor where nothing reserves space,
        // so a covering window counts only if it has no frame or is not maximized
        // (some apps keep a resize frame in fullscreen, e.g. video players).
        let fills = covers && (borderless || !IsZoomed(hwnd).as_bool());
        if !(exclusive || fills) {
            return None;
        }
        let exe = process_path(pid).unwrap_or_default();
        // Screenshot and overlay tools cover the screen for a moment: not fullscreen apps.
        let name = exe.rsplit('\\').next().unwrap_or("").to_lowercase();
        if OVERLAYS.contains(&name.as_str()) {
            return None;
        }
        Some(Fullscreen {
            monitor: monitor.0 as isize,
            exe,
            exclusive,
        })
    }
}

/// The foreground window, when it belongs to `exe` (a game seen in fullscreen
/// before), has no frame and was pushed beside a bar instead of covering its
/// monitor. Restoring a window places it in work-area coordinates, so a game that
/// comes back from Alt+Tab can land shifted by the bar's width (or shrunk to the
/// work area), and then it no longer counts as fullscreen. Returns the window and
/// its monitor's rectangle.
pub fn game_pushed_aside(own_pid: u32, exe: &str) -> Option<(HWND, RECT)> {
    if exe.is_empty() {
        return None;
    }
    unsafe {
        let hwnd = GetForegroundWindow();
        if hwnd.is_invalid() || IsIconic(hwnd).as_bool() || IsZoomed(hwnd).as_bool() {
            return None;
        }
        let pid = window_pid(hwnd);
        if pid == own_pid {
            return None;
        }
        let style = GetWindowLongW(hwnd, GWL_STYLE) as u32;
        let borderless = style & WS_CAPTION.0 != WS_CAPTION.0 && style & WS_THICKFRAME.0 == 0;
        if !borderless {
            return None;
        }
        let monitor = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
        let (mon, work) = monitor_rects(monitor);
        if work == mon {
            return None;
        }
        let mut r = RECT::default();
        GetWindowRect(hwnd, &mut r).ok()?;
        let covers = r.left <= mon.left
            && r.top <= mon.top
            && r.right >= mon.right
            && r.bottom >= mon.bottom;
        let big = r.right - r.left >= work.right - work.left - 2
            && r.bottom - r.top >= work.bottom - work.top - 2;
        if covers || !big {
            return None;
        }
        if process_path(pid).as_deref() != Some(exe) {
            return None;
        }
        Some((hwnd, mon))
    }
}

/// Lists running processes, remembering each executable path so that only new
/// processes are looked up.
#[derive(Default)]
pub struct ProcessScanner {
    cache: HashMap<u32, String>,
}

impl ProcessScanner {
    pub fn scan(&mut self) -> Vec<String> {
        let mut seen = HashMap::new();
        unsafe {
            let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
                return Vec::new();
            };
            let mut e = PROCESSENTRY32W {
                dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
                ..Default::default()
            };
            if Process32FirstW(snap, &mut e).is_ok() {
                loop {
                    let pid = e.th32ProcessID;
                    let path = match self.cache.remove(&pid) {
                        Some(p) => p,
                        None => process_path(pid)
                            .unwrap_or_else(|| from_wide(&e.szExeFile).to_lowercase()),
                    };
                    seen.insert(pid, path);
                    if Process32NextW(snap, &mut e).is_err() {
                        break;
                    }
                }
            }
            let _ = CloseHandle(snap);
        }
        self.cache = seen;
        self.cache.values().cloned().collect()
    }

    pub fn name_of(&self, pid: u32) -> String {
        self.cache
            .get(&pid)
            .map(|p| file_name(p).to_string())
            .unwrap_or_else(|| format!("pid {pid}"))
    }
}

/// Per-process 3D engine usage from the "GPU Engine" performance counters
/// (the same data Task Manager shows).
pub struct GpuSampler {
    query: PDH_HQUERY,
    counter: PDH_HCOUNTER,
    samples: u32,
}

impl GpuSampler {
    pub fn new() -> Option<GpuSampler> {
        unsafe {
            let mut query = PDH_HQUERY::default();
            if PdhOpenQueryW(None, 0, &mut query) != 0 {
                return None;
            }
            let mut counter = PDH_HCOUNTER::default();
            if PdhAddEnglishCounterW(
                query,
                w!("\\GPU Engine(*engtype_3D)\\Utilization Percentage"),
                0,
                &mut counter,
            ) != 0
            {
                let _ = PdhCloseQuery(query);
                return None;
            }
            let _ = PdhCollectQueryData(query);
            Some(GpuSampler {
                query,
                counter,
                samples: 0,
            })
        }
    }

    /// Highest usage of a single process other than `own_pid`: (percent, pid).
    pub fn sample(&mut self, own_pid: u32) -> Option<(f64, u32)> {
        self.samples += 1;
        // Wildcard instances are refreshed by rebuilding the query now and then,
        // so games started later are seen too.
        if self.samples.is_multiple_of(30)
            && let Some(fresh) = GpuSampler::new()
        {
            *self = fresh;
            return None;
        }
        unsafe {
            if PdhCollectQueryData(self.query) != 0 {
                return None;
            }
            let (mut size, mut count) = (0u32, 0u32);
            let r = PdhGetFormattedCounterArrayW(
                self.counter,
                PDH_FMT_DOUBLE,
                &mut size,
                &mut count,
                None,
            );
            if r != PDH_MORE_DATA || size == 0 {
                return None;
            }
            let mut buf = vec![0u64; (size as usize).div_ceil(8)];
            let items = buf.as_mut_ptr() as *mut PDH_FMT_COUNTERVALUE_ITEM_W;
            if PdhGetFormattedCounterArrayW(
                self.counter,
                PDH_FMT_DOUBLE,
                &mut size,
                &mut count,
                Some(items),
            ) != 0
            {
                return None;
            }
            let mut per_pid: HashMap<u32, f64> = HashMap::new();
            for item in std::slice::from_raw_parts(items, count as usize) {
                let name = item.szName.to_string().unwrap_or_default();
                let Some(pid) = name
                    .strip_prefix("pid_")
                    .and_then(|s| s.split('_').next())
                    .and_then(|s| s.parse::<u32>().ok())
                else {
                    continue;
                };
                if pid == own_pid || item.FmtValue.CStatus != 0 {
                    continue;
                }
                *per_pid.entry(pid).or_default() += item.FmtValue.Anonymous.doubleValue;
            }
            per_pid
                .into_iter()
                .max_by(|a, b| a.1.total_cmp(&b.1))
                .map(|(pid, v)| (v.min(100.0), pid))
        }
    }
}

impl Drop for GpuSampler {
    fn drop(&mut self) {
        unsafe {
            let _ = PdhCloseQuery(self.query);
        }
    }
}

/// Whether the window in front covers monitor `m` entirely. Windows tells every
/// appbar about a full-screen app, whatever its monitor: this says which one it is.
pub fn front_covers_monitor(m: isize) -> bool {
    unsafe {
        let hwnd = GetForegroundWindow();
        if hwnd.is_invalid() || IsIconic(hwnd).as_bool() {
            return false;
        }
        let monitor = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
        if monitor.0 as isize != m {
            return false;
        }
        let (mon, _) = monitor_rects(monitor);
        let mut r = RECT::default();
        let _ = GetWindowRect(hwnd, &mut r);
        r.left <= mon.left && r.top <= mon.top && r.right >= mon.right && r.bottom >= mon.bottom
    }
}
