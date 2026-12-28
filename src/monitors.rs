//! Lists the monitors Windows knows about, with their position and whether a pen
//! or touch screen is attached to them (pen displays get no bar by default).

use crate::layout::MonInfo;
use crate::winutil::from_wide;
use std::collections::HashSet;
use windows::Win32::Foundation::{LPARAM, RECT};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::Controls::{
    POINTER_DEVICE_INFO, POINTER_DEVICE_TYPE_INTEGRATED_PEN, POINTER_DEVICE_TYPE_TOUCH,
};
use windows::Win32::UI::Input::Pointer::GetPointerDevices;
use windows::Win32::UI::WindowsAndMessaging::MONITORINFOF_PRIMARY;
use windows::core::BOOL;

pub struct Monitor {
    pub handle: HMONITOR,
    pub info: MonInfo,
}

pub fn list() -> Vec<Monitor> {
    let mut handles: Vec<HMONITOR> = Vec::new();
    unsafe {
        let _ = EnumDisplayMonitors(
            None,
            None,
            Some(enum_proc),
            LPARAM(&mut handles as *mut _ as isize),
        );
    }
    let pens = pen_monitors();
    handles
        .into_iter()
        .filter_map(|h| {
            let mut mi = MONITORINFOEXW::default();
            mi.monitorInfo.cbSize = std::mem::size_of::<MONITORINFOEXW>() as u32;
            unsafe { GetMonitorInfoW(h, &mut mi as *mut _ as *mut MONITORINFO) }
                .as_bool()
                .then(|| {
                    let r = mi.monitorInfo.rcMonitor;
                    Monitor {
                        handle: h,
                        info: MonInfo {
                            name: from_wide(&mi.szDevice),
                            rect: (r.left, r.top, r.right, r.bottom),
                            primary: mi.monitorInfo.dwFlags & MONITORINFOF_PRIMARY != 0,
                            tablet: pens.contains(&(h.0 as isize)),
                        },
                    }
                })
        })
        .collect()
}

unsafe extern "system" fn enum_proc(h: HMONITOR, _: HDC, _: *mut RECT, lp: LPARAM) -> BOOL {
    let v = unsafe { &mut *(lp.0 as *mut Vec<HMONITOR>) };
    v.push(h);
    true.into()
}

/// Monitors that have a pen or touch digitizer built into the screen.
fn pen_monitors() -> HashSet<isize> {
    let mut set = HashSet::new();
    unsafe {
        let mut count = 0u32;
        if GetPointerDevices(&mut count, None).is_err() || count == 0 {
            return set;
        }
        let mut devs = vec![POINTER_DEVICE_INFO::default(); count as usize];
        if GetPointerDevices(&mut count, Some(devs.as_mut_ptr())).is_err() {
            return set;
        }
        for d in devs.iter().take(count as usize) {
            if d.pointerDeviceType == POINTER_DEVICE_TYPE_INTEGRATED_PEN
                || d.pointerDeviceType == POINTER_DEVICE_TYPE_TOUCH
            {
                set.insert(d.monitor.0 as isize);
            }
        }
    }
    set
}
