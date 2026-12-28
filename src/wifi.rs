//! Wi-Fi through the native WLAN API: list networks, connect to a known one, or save
//! a new one with its password. Opened only while the network panel is open.

use windows::Win32::Foundation::*;
use windows::Win32::NetworkManagement::WiFi::*;
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;
use windows::core::{GUID, PCWSTR};

#[derive(Clone, Debug, PartialEq)]
pub struct Network {
    pub ssid: String,
    /// 0-100.
    pub signal: u32,
    pub secure: bool,
    /// Saved profile name, if Windows already knows this network.
    pub profile: Option<String>,
    pub connected: bool,
    /// WPA3 networks need another profile; we leave new ones of those to Windows.
    pub wpa3: bool,
}

pub struct Wifi {
    handle: HANDLE,
    iface: GUID,
}

static TARGET: std::sync::atomic::AtomicIsize = std::sync::atomic::AtomicIsize::new(0);
static MSG: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

unsafe extern "system" fn notified(data: *mut L2_NOTIFICATION_DATA, _ctx: *mut core::ffi::c_void) {
    use std::sync::atomic::Ordering;
    let Some(d) = (unsafe { data.as_ref() }) else {
        return;
    };
    if d.NotificationSource != WLAN_NOTIFICATION_SOURCE_ACM {
        return;
    }
    let code = d.NotificationCode as i32;
    // Scan finished or failed, connection completed, disconnected.
    let wanted = [
        wlan_notification_acm_scan_complete.0,
        wlan_notification_acm_scan_fail.0,
        wlan_notification_acm_connection_complete.0,
        wlan_notification_acm_disconnected.0,
    ];
    let h = TARGET.load(Ordering::Relaxed);
    if wanted.contains(&code) && h != 0 {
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

fn wide_str(buf: &[u16]) -> String {
    let n = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..n])
}

fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

impl Wifi {
    /// None if this PC has no Wi-Fi adapter.
    pub fn open(hwnd: HWND, msg: u32) -> Option<Wifi> {
        unsafe {
            let mut version = 0u32;
            let mut handle = HANDLE::default();
            if WlanOpenHandle(2, None, &mut version, &mut handle) != 0 {
                return None;
            }
            let mut list: *mut WLAN_INTERFACE_INFO_LIST = std::ptr::null_mut();
            if WlanEnumInterfaces(handle, None, &mut list) != 0 || list.is_null() {
                WlanCloseHandle(handle, None);
                return None;
            }
            let l = &*list;
            let iface = if l.dwNumberOfItems > 0 {
                Some(l.InterfaceInfo[0].InterfaceGuid)
            } else {
                None
            };
            WlanFreeMemory(list as *const _);
            let Some(iface) = iface else {
                WlanCloseHandle(handle, None);
                return None;
            };
            use std::sync::atomic::Ordering;
            TARGET.store(hwnd.0 as isize, Ordering::Relaxed);
            MSG.store(msg, Ordering::Relaxed);
            let _ = WlanRegisterNotification(
                handle,
                WLAN_NOTIFICATION_SOURCE_ACM,
                false,
                Some(notified),
                None,
                None,
                None,
            );
            Some(Wifi { handle, iface })
        }
    }

    /// Asks the adapter for a fresh list; a notification arrives when it is done.
    pub fn scan(&self) {
        unsafe {
            let _ = WlanScan(self.handle, &self.iface, None, None, None);
        }
    }

    /// Visible networks, one per name, connected first and then by signal.
    pub fn networks(&self) -> Vec<Network> {
        let mut out: Vec<Network> = Vec::new();
        unsafe {
            let mut list: *mut WLAN_AVAILABLE_NETWORK_LIST = std::ptr::null_mut();
            if WlanGetAvailableNetworkList(self.handle, &self.iface, 0, None, &mut list) != 0
                || list.is_null()
            {
                return out;
            }
            let l = &*list;
            let items = std::slice::from_raw_parts(l.Network.as_ptr(), l.dwNumberOfItems as usize);
            for n in items {
                let len = (n.dot11Ssid.uSSIDLength as usize).min(32);
                let ssid = String::from_utf8_lossy(&n.dot11Ssid.ucSSID[..len]).to_string();
                if ssid.is_empty() || n.dot11BssType != dot11_BSS_type_infrastructure {
                    continue;
                }
                let profile = wide_str(&n.strProfileName);
                let connected = n.dwFlags & WLAN_AVAILABLE_NETWORK_CONNECTED != 0;
                let wpa3 = matches!(
                    n.dot11DefaultAuthAlgorithm,
                    DOT11_AUTH_ALGO_WPA3_SAE | DOT11_AUTH_ALGO_WPA3_ENT | DOT11_AUTH_ALGO_WPA3
                );
                let net = Network {
                    ssid: ssid.clone(),
                    signal: n.wlanSignalQuality.min(100),
                    secure: n.bSecurityEnabled.as_bool(),
                    profile: (!profile.is_empty()).then_some(profile),
                    connected,
                    wpa3,
                };
                match out.iter_mut().find(|o| o.ssid == ssid) {
                    Some(o) => {
                        o.connected |= net.connected;
                        o.signal = o.signal.max(net.signal);
                        if o.profile.is_none() {
                            o.profile = net.profile;
                        }
                    }
                    None => out.push(net),
                }
            }
            WlanFreeMemory(list as *const _);
        }
        out.sort_by(|a, b| b.connected.cmp(&a.connected).then(b.signal.cmp(&a.signal)));
        out
    }

    fn connect_profile(&self, profile: &str) -> bool {
        let name: Vec<u16> = profile.encode_utf16().chain([0]).collect();
        let params = WLAN_CONNECTION_PARAMETERS {
            wlanConnectionMode: wlan_connection_mode_profile,
            strProfile: PCWSTR(name.as_ptr()),
            pDot11Ssid: std::ptr::null_mut(),
            pDesiredBssidList: std::ptr::null_mut(),
            dot11BssType: dot11_BSS_type_infrastructure,
            dwFlags: 0,
        };
        unsafe { WlanConnect(self.handle, &self.iface, &params, None) == 0 }
    }

    /// Connects to a known network, or saves a new one (open or WPA2 with `password`).
    pub fn connect(&self, net: &Network, password: Option<&str>) -> bool {
        if let Some(p) = &net.profile
            && password.is_none()
        {
            return self.connect_profile(p);
        }
        let hex: String = net.ssid.bytes().map(|b| format!("{b:02X}")).collect();
        let security = match (net.secure, password) {
            (false, _) => "<authEncryption><authentication>open</authentication><encryption>none</encryption><useOneX>false</useOneX></authEncryption>".to_string(),
            (true, Some(pw)) => format!(
                "<authEncryption><authentication>WPA2PSK</authentication><encryption>AES</encryption><useOneX>false</useOneX></authEncryption><sharedKey><keyType>passPhrase</keyType><protected>false</protected><keyMaterial>{}</keyMaterial></sharedKey>",
                xml_escape(pw)
            ),
            (true, None) => return false,
        };
        let xml = format!(
            "<?xml version=\"1.0\"?><WLANProfile xmlns=\"http://www.microsoft.com/networking/WLAN/profile/v1\"><name>{name}</name><SSIDConfig><SSID><hex>{hex}</hex><name>{name}</name></SSID></SSIDConfig><connectionType>ESS</connectionType><connectionMode>auto</connectionMode><MSM><security>{security}</security></MSM></WLANProfile>",
            name = xml_escape(&net.ssid)
        );
        let xml: Vec<u16> = xml.encode_utf16().chain([0]).collect();
        let mut reason = 0u32;
        let r = unsafe {
            WlanSetProfile(
                self.handle,
                &self.iface,
                0,
                PCWSTR(xml.as_ptr()),
                PCWSTR::null(),
                true,
                None,
                &mut reason,
            )
        };
        if r != 0 {
            crate::log!("No pude guardar la red Wi-Fi (código {r}, motivo {reason})");
            return false;
        }
        self.connect_profile(&net.ssid)
    }
}

impl Drop for Wifi {
    fn drop(&mut self) {
        unsafe {
            let _ = WlanRegisterNotification(
                self.handle,
                WLAN_NOTIFICATION_SOURCE_NONE,
                false,
                None,
                None,
                None,
                None,
            );
            WlanCloseHandle(self.handle, None);
        }
    }
}
