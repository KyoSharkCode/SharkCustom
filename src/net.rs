//! Network status for the bar: cable, Wi-Fi or offline. Windows calls us back when
//! an interface changes (no polling); the callback only posts a message.

use windows::Win32::Foundation::*;
use windows::Win32::NetworkManagement::IpHelper::*;
use windows::Win32::NetworkManagement::Ndis::IfOperStatusUp;
use windows::Win32::Networking::WinSock::AF_UNSPEC;
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Link {
    Offline,
    Ethernet,
    Wifi,
}

const IF_TYPE_IEEE80211: u32 = 71;
const IF_TYPE_SOFTWARE_LOOPBACK: u32 = 24;
const IF_TYPE_TUNNEL: u32 = 131;

/// The best active connection: one that is up and has a gateway (internet route).
pub fn link() -> Link {
    unsafe {
        let mut size = 16 * 1024u32;
        let mut buf: Vec<u64> = Vec::new();
        for _ in 0..3 {
            buf = vec![0u64; (size as usize).div_ceil(8)];
            let r = GetAdaptersAddresses(
                AF_UNSPEC.0 as u32,
                GAA_FLAG_INCLUDE_GATEWAYS | GAA_FLAG_SKIP_ANYCAST | GAA_FLAG_SKIP_MULTICAST,
                None,
                Some(buf.as_mut_ptr() as *mut IP_ADAPTER_ADDRESSES_LH),
                &mut size,
            );
            if r == ERROR_BUFFER_OVERFLOW.0 {
                continue;
            }
            if r != ERROR_SUCCESS.0 {
                return Link::Offline;
            }
            break;
        }
        let mut best = Link::Offline;
        let mut p = buf.as_ptr() as *const IP_ADAPTER_ADDRESSES_LH;
        while let Some(a) = p.as_ref() {
            let up = a.OperStatus == IfOperStatusUp;
            let real = a.IfType != IF_TYPE_SOFTWARE_LOOPBACK && a.IfType != IF_TYPE_TUNNEL;
            if up && real && !a.FirstGatewayAddress.is_null() {
                if a.IfType == IF_TYPE_IEEE80211 {
                    if best == Link::Offline {
                        best = Link::Wifi;
                    }
                } else {
                    // A cable wins over Wi-Fi: Windows prefers it too.
                    best = Link::Ethernet;
                }
            }
            p = a.Next;
        }
        best
    }
}

static TARGET: std::sync::atomic::AtomicIsize = std::sync::atomic::AtomicIsize::new(0);
static MSG: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

unsafe extern "system" fn changed(
    _ctx: *const core::ffi::c_void,
    _row: *const MIB_IPINTERFACE_ROW,
    _kind: MIB_NOTIFICATION_TYPE,
) {
    use std::sync::atomic::Ordering;
    let h = TARGET.load(Ordering::Relaxed);
    if h != 0 {
        unsafe {
            let _ = PostMessageW(
                Some(HWND(h as *mut _)),
                MSG.load(Ordering::Relaxed),
                WPARAM(0),
                LPARAM(0),
            );
        }
    }
}

pub struct Watch(HANDLE);

impl Watch {
    pub fn start(hwnd: HWND, msg: u32) -> Option<Watch> {
        use std::sync::atomic::Ordering;
        TARGET.store(hwnd.0 as isize, Ordering::Relaxed);
        MSG.store(msg, Ordering::Relaxed);
        let mut h = HANDLE::default();
        let r = unsafe { NotifyIpInterfaceChange(AF_UNSPEC, Some(changed), None, false, &mut h) };
        (r == ERROR_SUCCESS).then_some(Watch(h))
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        unsafe {
            let _ = CancelMibChangeNotify2(self.0);
        }
    }
}
