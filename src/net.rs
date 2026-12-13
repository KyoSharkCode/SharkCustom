//! Network status for the bar: cable, Wi-Fi or offline. Windows calls us back when
//! an interface changes (no polling); the callback only posts a message.

use windows::Win32::Foundation::*;
use windows::Win32::NetworkManagement::IpHelper::*;
use windows::Win32::NetworkManagement::Ndis::IfOperStatusUp;
use windows::Win32::Networking::WinSock::{AF_INET, AF_UNSPEC, SOCKADDR_IN};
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

/// The connection in use, for the network panel.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Info {
    pub link: Option<Link>,
    /// Adapter name ("Ethernet", "Wi-Fi"...).
    pub name: String,
    /// Link speed in bits per second.
    pub speed: u64,
    pub ip: Option<String>,
    /// Interface index, to read its traffic counters.
    pub index: u32,
}

/// The best active connection: one that is up and has a gateway (internet route).
pub fn link() -> Link {
    info().link.unwrap_or(Link::Offline)
}

pub fn info() -> Info {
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
                return Info::default();
            }
            break;
        }
        let mut best = Info::default();
        let mut p = buf.as_ptr() as *const IP_ADAPTER_ADDRESSES_LH;
        while let Some(a) = p.as_ref() {
            let up = a.OperStatus == IfOperStatusUp;
            let real = a.IfType != IF_TYPE_SOFTWARE_LOOPBACK && a.IfType != IF_TYPE_TUNNEL;
            if up && real && !a.FirstGatewayAddress.is_null() {
                let kind = if a.IfType == IF_TYPE_IEEE80211 {
                    Link::Wifi
                } else {
                    Link::Ethernet
                };
                // A cable wins over Wi-Fi: Windows prefers it too.
                if best.link.is_none() || (kind == Link::Ethernet && best.link == Some(Link::Wifi))
                {
                    best = Info {
                        link: Some(kind),
                        name: a.FriendlyName.to_string().unwrap_or_default(),
                        speed: a.TransmitLinkSpeed.max(a.ReceiveLinkSpeed),
                        ip: ipv4(a),
                        index: a.Anonymous1.Anonymous.IfIndex,
                    };
                }
            }
            p = a.Next;
        }
        best
    }
}

/// First IPv4 address of an adapter, as text.
unsafe fn ipv4(a: &IP_ADAPTER_ADDRESSES_LH) -> Option<String> {
    let mut u = a.FirstUnicastAddress;
    unsafe {
        while let Some(addr) = u.as_ref() {
            let sa = addr.Address.lpSockaddr;
            if !sa.is_null() && (*sa).sa_family == AF_INET {
                let sin = &*(sa as *const SOCKADDR_IN);
                let b = sin.sin_addr.S_un.S_addr.to_ne_bytes();
                return Some(format!("{}.{}.{}.{}", b[0], b[1], b[2], b[3]));
            }
            u = addr.Next;
        }
    }
    None
}

/// Bytes received and sent so far on an interface.
pub fn counters(index: u32) -> Option<(u64, u64)> {
    let mut row = MIB_IF_ROW2 {
        InterfaceIndex: index,
        ..Default::default()
    };
    unsafe { GetIfEntry2(&mut row).ok().ok()? };
    Some((row.InOctets, row.OutOctets))
}

/// True if Windows says there is internet (not just a local network).
pub fn internet() -> bool {
    use windows::Win32::Networking::NetworkListManager::*;
    use windows::Win32::System::Com::{CLSCTX_ALL, CoCreateInstance};
    unsafe {
        let Ok(nlm) =
            CoCreateInstance::<_, INetworkListManager>(&NetworkListManager, None, CLSCTX_ALL)
        else {
            return true;
        };
        match nlm.GetConnectivity() {
            Ok(c) => {
                c.0 & (NLM_CONNECTIVITY_IPV4_INTERNET.0 | NLM_CONNECTIVITY_IPV6_INTERNET.0) != 0
            }
            Err(_) => true,
        }
    }
}

/// "18,4 Mb/s" style text for bits per second.
pub fn rate_text(bits: f64) -> String {
    let (v, unit) = if bits >= 1e9 {
        (bits / 1e9, "Gb/s")
    } else if bits >= 1e6 {
        (bits / 1e6, "Mb/s")
    } else {
        (bits / 1e3, "kb/s")
    };
    let s = if v >= 100.0 {
        format!("{v:.0}")
    } else {
        format!("{v:.1}")
    };
    format!("{} {unit}", s.replace('.', ","))
}

/// "1 Gbps" style text for a link speed.
pub fn speed_text(bits: u64) -> String {
    if bits >= 1_000_000_000 {
        let g = bits as f64 / 1e9;
        let s = if g.fract() == 0.0 {
            format!("{g:.0}")
        } else {
            format!("{g:.1}").replace('.', ",")
        };
        format!("{s} Gbps")
    } else {
        format!("{} Mbps", bits / 1_000_000)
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
