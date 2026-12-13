//! Sound devices through Core Audio: volume and mute of the default output, the
//! list of outputs and microphones, switching the default one and muting the mic.
//!
//! Windows calls us back when the volume or a device changes (no polling): the
//! callbacks only post a message to the main window.

use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_FriendlyName;
use windows::Win32::Foundation::*;
use windows::Win32::Media::Audio::Endpoints::*;
use windows::Win32::Media::Audio::*;
use windows::Win32::System::Com::StructuredStorage::PropVariantToStringAlloc;
use windows::Win32::System::Com::*;
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;
use windows::core::{GUID, HRESULT, PCWSTR, Result, implement, interface};

/// Undocumented but stable interface every audio switcher uses to change the
/// default device (Windows offers no public API for it).
#[interface("f8679f50-850a-41cf-9c72-430f290290c8")]
unsafe trait IPolicyConfig: windows::core::IUnknown {
    fn get_mix_format(&self) -> HRESULT;
    fn get_device_format(&self) -> HRESULT;
    fn reset_device_format(&self) -> HRESULT;
    fn set_device_format(&self) -> HRESULT;
    fn get_processing_period(&self) -> HRESULT;
    fn set_processing_period(&self) -> HRESULT;
    fn get_share_mode(&self) -> HRESULT;
    fn set_share_mode(&self) -> HRESULT;
    fn get_property_value(&self) -> HRESULT;
    fn set_property_value(&self) -> HRESULT;
    fn set_default_endpoint(&self, id: PCWSTR, role: ERole) -> HRESULT;
}

const CLSID_POLICY_CONFIG: GUID = GUID::from_u128(0x870af99c_171d_4f9e_af0d_e63df40c2bc9);

#[derive(Clone, Copy)]
struct Notify {
    hwnd: isize,
    msg: u32,
    /// wParam: 0 = volume changed, 1 = a device changed.
    kind: usize,
}

impl Notify {
    fn post(&self) {
        unsafe {
            let _ = PostMessageW(
                Some(HWND(self.hwnd as *mut _)),
                self.msg,
                WPARAM(self.kind),
                LPARAM(0),
            );
        }
    }
}

#[implement(IAudioEndpointVolumeCallback)]
struct VolumeWatch(Notify);

impl IAudioEndpointVolumeCallback_Impl for VolumeWatch_Impl {
    fn OnNotify(&self, _data: *mut AUDIO_VOLUME_NOTIFICATION_DATA) -> Result<()> {
        self.0.post();
        Ok(())
    }
}

#[implement(IMMNotificationClient)]
struct DeviceWatch(Notify);

impl IMMNotificationClient_Impl for DeviceWatch_Impl {
    fn OnDeviceStateChanged(&self, _id: &PCWSTR, _state: DEVICE_STATE) -> Result<()> {
        self.0.post();
        Ok(())
    }
    fn OnDeviceAdded(&self, _id: &PCWSTR) -> Result<()> {
        self.0.post();
        Ok(())
    }
    fn OnDeviceRemoved(&self, _id: &PCWSTR) -> Result<()> {
        self.0.post();
        Ok(())
    }
    fn OnDefaultDeviceChanged(&self, _flow: EDataFlow, _role: ERole, _id: &PCWSTR) -> Result<()> {
        self.0.post();
        Ok(())
    }
    fn OnPropertyValueChanged(&self, _id: &PCWSTR, _key: &PROPERTYKEY) -> Result<()> {
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Device {
    pub id: String,
    pub name: String,
}

/// What the bar and the panel show.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Snapshot {
    /// 0-100, None if there is no output device.
    pub volume: Option<u32>,
    pub muted: bool,
    pub outputs: Vec<Device>,
    pub inputs: Vec<Device>,
    pub default_output: Option<String>,
    pub default_input: Option<String>,
    /// None if there is no microphone.
    pub mic_muted: Option<bool>,
}

pub struct Audio {
    enumerator: IMMDeviceEnumerator,
    device_watch: IMMNotificationClient,
    volume_watch: IAudioEndpointVolumeCallback,
    /// Volume of the default output, with our callback registered on it.
    out: Option<IAudioEndpointVolume>,
}

fn endpoint_volume(dev: &IMMDevice) -> Option<IAudioEndpointVolume> {
    unsafe { dev.Activate::<IAudioEndpointVolume>(CLSCTX_ALL, None).ok() }
}

fn device_id(dev: &IMMDevice) -> Option<String> {
    unsafe {
        let p = dev.GetId().ok()?;
        let s = p.to_string().ok();
        CoTaskMemFree(Some(p.0 as *const _));
        s
    }
}

fn device_name(dev: &IMMDevice) -> String {
    unsafe {
        let Ok(store) = dev.OpenPropertyStore(STGM_READ) else {
            return String::new();
        };
        let Ok(v) = store.GetValue(&PKEY_Device_FriendlyName) else {
            return String::new();
        };
        match PropVariantToStringAlloc(&v) {
            Ok(p) => {
                let s = p.to_string().unwrap_or_default();
                CoTaskMemFree(Some(p.0 as *const _));
                s
            }
            Err(_) => String::new(),
        }
    }
}

impl Audio {
    pub fn new(hwnd: HWND, msg: u32) -> Option<Audio> {
        let notify = Notify {
            hwnd: hwnd.0 as isize,
            msg,
            kind: 1,
        };
        unsafe {
            let enumerator: IMMDeviceEnumerator =
                CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).ok()?;
            let device_watch: IMMNotificationClient = DeviceWatch(notify).into();
            let _ = enumerator.RegisterEndpointNotificationCallback(&device_watch);
            let volume_watch: IAudioEndpointVolumeCallback =
                VolumeWatch(Notify { kind: 0, ..notify }).into();
            let mut a = Audio {
                enumerator,
                device_watch,
                volume_watch,
                out: None,
            };
            a.follow_default();
            Some(a)
        }
    }

    /// Watches the volume of the current default output (call after it changes).
    pub fn follow_default(&mut self) {
        unsafe {
            if let Some(old) = self.out.take() {
                let _ = old.UnregisterControlChangeNotify(&self.volume_watch);
            }
            let dev = self
                .enumerator
                .GetDefaultAudioEndpoint(eRender, eConsole)
                .ok();
            self.out = dev.as_ref().and_then(endpoint_volume);
            if let Some(v) = &self.out {
                let _ = v.RegisterControlChangeNotify(&self.volume_watch);
            }
        }
    }

    fn list(&self, flow: EDataFlow) -> Vec<Device> {
        let mut v = Vec::new();
        unsafe {
            let Ok(col) = self
                .enumerator
                .EnumAudioEndpoints(flow, DEVICE_STATE_ACTIVE)
            else {
                return v;
            };
            let n = col.GetCount().unwrap_or(0);
            for i in 0..n {
                if let Ok(dev) = col.Item(i)
                    && let Some(id) = device_id(&dev)
                {
                    v.push(Device {
                        id,
                        name: device_name(&dev),
                    });
                }
            }
        }
        v
    }

    fn default_device(&self, flow: EDataFlow) -> Option<IMMDevice> {
        unsafe { self.enumerator.GetDefaultAudioEndpoint(flow, eConsole).ok() }
    }

    pub fn snapshot(&self) -> Snapshot {
        let (volume, muted) = match &self.out {
            Some(v) => unsafe {
                (
                    v.GetMasterVolumeLevelScalar()
                        .ok()
                        .map(|x| (x * 100.0).round() as u32),
                    v.GetMute().map(|b| b.as_bool()).unwrap_or(false),
                )
            },
            None => (None, false),
        };
        let mic = self.default_device(eCapture);
        let mic_muted = mic
            .as_ref()
            .and_then(endpoint_volume)
            .and_then(|v| unsafe { v.GetMute().ok() })
            .map(|b| b.as_bool());
        Snapshot {
            volume,
            muted,
            outputs: self.list(eRender),
            inputs: self.list(eCapture),
            default_output: self.default_device(eRender).as_ref().and_then(device_id),
            default_input: mic.as_ref().and_then(device_id),
            mic_muted,
        }
    }

    /// Only volume and mute (cheap: for the bar icon).
    pub fn level(&self) -> (Option<u32>, bool) {
        match &self.out {
            Some(v) => unsafe {
                (
                    v.GetMasterVolumeLevelScalar()
                        .ok()
                        .map(|x| (x * 100.0).round() as u32),
                    v.GetMute().map(|b| b.as_bool()).unwrap_or(false),
                )
            },
            None => (None, false),
        }
    }

    pub fn set_volume(&self, percent: u32) {
        if let Some(v) = &self.out {
            unsafe {
                let _ =
                    v.SetMasterVolumeLevelScalar(percent.min(100) as f32 / 100.0, &GUID::zeroed());
                if percent > 0 {
                    let _ = v.SetMute(false, &GUID::zeroed());
                }
            }
        }
    }

    pub fn step(&self, delta: i32) {
        if let (Some(cur), _) = self.level() {
            self.set_volume((cur as i32 + delta).clamp(0, 100) as u32);
        }
    }

    pub fn toggle_mute(&self) {
        if let Some(v) = &self.out {
            unsafe {
                let m = v.GetMute().map(|b| b.as_bool()).unwrap_or(false);
                let _ = v.SetMute(!m, &GUID::zeroed());
            }
        }
    }

    pub fn toggle_mic(&self) {
        if let Some(v) = self
            .default_device(eCapture)
            .as_ref()
            .and_then(endpoint_volume)
        {
            unsafe {
                let m = v.GetMute().map(|b| b.as_bool()).unwrap_or(false);
                let _ = v.SetMute(!m, &GUID::zeroed());
            }
        }
    }

    /// Makes a device the default for every role (as the Windows sound settings do).
    pub fn set_default(&self, id: &str) {
        let wide: Vec<u16> = id.encode_utf16().chain(Some(0)).collect();
        unsafe {
            let Ok(policy) =
                CoCreateInstance::<_, IPolicyConfig>(&CLSID_POLICY_CONFIG, None, CLSCTX_ALL)
            else {
                crate::log!("No pude cambiar el dispositivo de audio");
                return;
            };
            for role in [eConsole, eMultimedia, eCommunications] {
                let _ = policy.set_default_endpoint(PCWSTR(wide.as_ptr()), role);
            }
        }
    }
}

impl Drop for Audio {
    fn drop(&mut self) {
        unsafe {
            if let Some(v) = self.out.take() {
                let _ = v.UnregisterControlChangeNotify(&self.volume_watch);
            }
            let _ = self
                .enumerator
                .UnregisterEndpointNotificationCallback(&self.device_watch);
        }
    }
}
