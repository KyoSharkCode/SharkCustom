//! PC usage for the dashboard: CPU, RAM, GPU and its temperature, uptime. Only read
//! while the dashboard is open (once a second).

use windows::Win32::Foundation::FILETIME;
use windows::Win32::Foundation::FreeLibrary;
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
use windows::Win32::System::SystemInformation::{
    GetTickCount64, GlobalMemoryStatusEx, MEMORYSTATUSEX,
};
use windows::Win32::System::Threading::GetSystemTimes;
use windows::core::{s, w};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Usage {
    /// 0-100.
    pub cpu: Option<f64>,
    pub gpu: Option<f64>,
    /// °C.
    pub gpu_temp: Option<u32>,
    /// Used and total, in bytes.
    pub ram: (u64, u64),
}

fn ft(t: FILETIME) -> u64 {
    ((t.dwHighDateTime as u64) << 32) | t.dwLowDateTime as u64
}

/// NVIDIA's management library (ships with the driver). Read-only queries.
struct Nvml {
    lib: windows::Win32::Foundation::HMODULE,
    device: *mut core::ffi::c_void,
    temp: unsafe extern "C" fn(*mut core::ffi::c_void, u32, *mut u32) -> i32,
    util: unsafe extern "C" fn(*mut core::ffi::c_void, *mut [u32; 2]) -> i32,
    shutdown: unsafe extern "C" fn() -> i32,
}

impl Nvml {
    fn load() -> Option<Nvml> {
        unsafe {
            let lib = LoadLibraryW(w!("nvml.dll")).ok()?;
            let get = |name| GetProcAddress(lib, name);
            let (Some(init), Some(handle), Some(temp), Some(util), Some(shutdown)) = (
                get(s!("nvmlInit_v2")),
                get(s!("nvmlDeviceGetHandleByIndex_v2")),
                get(s!("nvmlDeviceGetTemperature")),
                get(s!("nvmlDeviceGetUtilizationRates")),
                get(s!("nvmlShutdown")),
            ) else {
                let _ = FreeLibrary(lib);
                return None;
            };
            let init: unsafe extern "C" fn() -> i32 = std::mem::transmute(init);
            let handle: unsafe extern "C" fn(u32, *mut *mut core::ffi::c_void) -> i32 =
                std::mem::transmute(handle);
            if init() != 0 {
                let _ = FreeLibrary(lib);
                return None;
            }
            let shutdown: unsafe extern "C" fn() -> i32 = std::mem::transmute(shutdown);
            let mut device = std::ptr::null_mut();
            if handle(0, &mut device) != 0 {
                shutdown();
                let _ = FreeLibrary(lib);
                return None;
            }
            type TempFn = unsafe extern "C" fn(*mut core::ffi::c_void, u32, *mut u32) -> i32;
            type UtilFn = unsafe extern "C" fn(*mut core::ffi::c_void, *mut [u32; 2]) -> i32;
            Some(Nvml {
                lib,
                device,
                temp: std::mem::transmute::<unsafe extern "system" fn() -> isize, TempFn>(temp),
                util: std::mem::transmute::<unsafe extern "system" fn() -> isize, UtilFn>(util),
                shutdown,
            })
        }
    }
}

impl Drop for Nvml {
    fn drop(&mut self) {
        unsafe {
            (self.shutdown)();
            let _ = FreeLibrary(self.lib);
        }
    }
}

pub struct Sampler {
    last_cpu: Option<(u64, u64)>,
    nvml: Option<Nvml>,
}

impl Sampler {
    pub fn new() -> Sampler {
        let nvml = Nvml::load();
        if nvml.is_none() {
            crate::log!("Sin datos de la GPU NVIDIA (nvml.dll no disponible)");
        }
        Sampler {
            last_cpu: None,
            nvml,
        }
    }

    pub fn sample(&mut self) -> Usage {
        let mut u = Usage::default();
        unsafe {
            let (mut idle, mut kernel, mut user) = Default::default();
            if GetSystemTimes(Some(&mut idle), Some(&mut kernel), Some(&mut user)).is_ok() {
                // Kernel time includes idle time.
                let busy_total = (ft(kernel) + ft(user), ft(idle));
                if let Some((t0, i0)) = self.last_cpu {
                    let total = busy_total.0.saturating_sub(t0);
                    let idle = busy_total.1.saturating_sub(i0);
                    if total > 0 {
                        u.cpu = Some((1.0 - idle as f64 / total as f64).clamp(0.0, 1.0) * 100.0);
                    }
                }
                self.last_cpu = Some(busy_total);
            }
            let mut mem = MEMORYSTATUSEX {
                dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32,
                ..Default::default()
            };
            if GlobalMemoryStatusEx(&mut mem).is_ok() {
                u.ram = (mem.ullTotalPhys - mem.ullAvailPhys, mem.ullTotalPhys);
            }
            if let Some(n) = &self.nvml {
                let mut t = 0u32;
                if (n.temp)(n.device, 0, &mut t) == 0 {
                    u.gpu_temp = Some(t);
                }
                let mut r = [0u32; 2];
                if (n.util)(n.device, &mut r) == 0 {
                    u.gpu = Some(r[0].min(100) as f64);
                }
            }
        }
        u
    }
}

/// "4 h 12 min" since Windows started.
pub fn uptime_text() -> String {
    let mins = unsafe { GetTickCount64() } / 60_000;
    let (d, h, m) = (mins / 1440, (mins / 60) % 24, mins % 60);
    if d > 0 {
        // Minutes would not fit beside days, and matter little by then.
        format!("{d} d {h} h")
    } else if h > 0 {
        format!("{h} h {m} min")
    } else {
        format!("{m} min")
    }
}

/// "11,2" for a size in GB.
pub fn gb(bytes: u64) -> String {
    format!("{:.1}", bytes as f64 / 1024f64.powi(3)).replace('.', ",")
}
