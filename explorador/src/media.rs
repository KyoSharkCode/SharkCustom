//! Plays a video or a song in the quick view, with Windows' own player (Media
//! Foundation). Everything here is created when something starts playing and freed
//! when the view closes, so the file is not held and nothing runs meanwhile.
//!
//! The picture does not go through our drawing: Windows puts each frame on a layer
//! under the window's drawing, which leaves a hole where the video shows.

use std::cell::Cell;
use std::path::Path;
use std::rc::Rc;
use windows::Win32::Foundation::{E_FAIL, HMODULE, HWND, LPARAM, RECT, WPARAM};
use windows::Win32::Graphics::Direct3D::{
    D3D_DRIVER_TYPE, D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP,
};
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::DirectComposition::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Dxgi::IDXGIDevice;
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_APP};
use windows::core::{BSTR, Error, HRESULT, HSTRING, IUnknown, Interface, Result, implement};

/// Something happened in the player: wparam = which event, lparam = `Media::id`.
pub const WM_MEDIA: u32 = WM_APP + 3;

/// Passes the player's events, which come in its own threads, to the window.
#[implement(IMFMediaEngineNotify)]
struct Notify {
    hwnd: isize,
    id: u64,
}

impl IMFMediaEngineNotify_Impl for Notify_Impl {
    fn EventNotify(&self, event: u32, _: usize, _: u32) -> Result<()> {
        let wanted = [
            MF_MEDIA_ENGINE_EVENT_LOADEDMETADATA,
            MF_MEDIA_ENGINE_EVENT_FIRSTFRAMEREADY,
            MF_MEDIA_ENGINE_EVENT_PLAYING,
            MF_MEDIA_ENGINE_EVENT_PAUSE,
            MF_MEDIA_ENGINE_EVENT_SEEKED,
            MF_MEDIA_ENGINE_EVENT_ENDED,
            MF_MEDIA_ENGINE_EVENT_ERROR,
        ];
        if wanted.iter().any(|e| e.0 as u32 == event) {
            let to = HWND(self.hwnd as *mut _);
            let (w, l) = (WPARAM(event as usize), LPARAM(self.id as isize));
            unsafe { PostMessageW(Some(to), WM_MEDIA, w, l) }?;
        }
        Ok(())
    }
}

/// The layer under the window's drawing. It outlives the player by one frame, so
/// the desktop never shows through the hole.
pub struct Stage {
    dcomp: IDCompositionDevice,
    _target: IDCompositionTarget,
    visual: IDCompositionVisual,
}

pub struct Media {
    pub id: u64,
    engine: IMFMediaEngineEx,
    stream: IMFByteStream,
    pub stage: Option<Rc<Stage>>,
    /// Width and height as they look, once there is a frame to show.
    pub size: Option<(u32, u32)>,
    place: Cell<RECT>,
    /// Where the user is dragging the position to.
    pub drag: Option<f64>,
    _player: Player,
}

/// Keeps Windows' player loaded; the last field of `Media`, so it goes last.
struct Player;

impl Player {
    fn start() -> Result<Player> {
        unsafe { MFStartup(MF_VERSION, MFSTARTUP_FULL)? };
        Ok(Player)
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        unsafe {
            let _ = MFShutdown();
        }
    }
}

fn device(kind: D3D_DRIVER_TYPE, flags: D3D11_CREATE_DEVICE_FLAG) -> Result<ID3D11Device> {
    let mut d = None;
    unsafe {
        D3D11CreateDevice(
            None,
            kind,
            HMODULE::default(),
            D3D11_CREATE_DEVICE_BGRA_SUPPORT | flags,
            None,
            D3D11_SDK_VERSION,
            Some(&mut d),
            None,
            None,
        )?;
    }
    d.ok_or_else(|| Error::from(E_FAIL))
}

impl Media {
    pub fn open(hwnd: HWND, id: u64, file: &Path, video: bool) -> Result<Media> {
        unsafe {
            let player = Player::start()?;
            let stream = MFCreateFile(
                MF_ACCESSMODE_READ,
                MF_OPENMODE_FAIL_IF_NOT_EXIST,
                MF_FILEFLAGS_NONE,
                &HSTRING::from(file),
            )?;
            let notify: IMFMediaEngineNotify = Notify {
                hwnd: hwnd.0 as isize,
                id,
            }
            .into();
            let mut attributes = None;
            MFCreateAttributes(&mut attributes, 3)?;
            let attributes = attributes.ok_or_else(|| Error::from(E_FAIL))?;
            attributes.SetUnknown(&MF_MEDIA_ENGINE_CALLBACK, &notify)?;
            let (mut stage, mut flags) = (None, MF_MEDIA_ENGINE_AUDIOONLY.0 as u32);
            if video {
                // Its own device: the player uses it from other threads.
                let d3d = device(D3D_DRIVER_TYPE_HARDWARE, D3D11_CREATE_DEVICE_VIDEO_SUPPORT)
                    .or_else(|_| device(D3D_DRIVER_TYPE_HARDWARE, Default::default()))
                    .or_else(|_| device(D3D_DRIVER_TYPE_WARP, Default::default()))?;
                let _ = d3d
                    .cast::<ID3D11Multithread>()?
                    .SetMultithreadProtected(true);
                let (mut token, mut manager) = (0, None);
                MFCreateDXGIDeviceManager(&mut token, &mut manager)?;
                let manager = manager.ok_or_else(|| Error::from(E_FAIL))?;
                manager.ResetDevice(&d3d, token)?;
                attributes.SetUnknown(&MF_MEDIA_ENGINE_DXGI_MANAGER, &manager)?;
                attributes.SetUINT32(
                    &MF_MEDIA_ENGINE_VIDEO_OUTPUT_FORMAT,
                    DXGI_FORMAT_B8G8R8A8_UNORM.0 as u32,
                )?;
                let dcomp: IDCompositionDevice =
                    DCompositionCreateDevice(&d3d.cast::<IDXGIDevice>()?)?;
                // Not topmost: under the window's own layer.
                let target = dcomp.CreateTargetForHwnd(hwnd, false)?;
                let visual = dcomp.CreateVisual()?;
                target.SetRoot(&visual)?;
                stage = Some(Rc::new(Stage {
                    dcomp,
                    _target: target,
                    visual,
                }));
                flags = 0;
            }
            let factory: IMFMediaEngineClassFactory =
                CoCreateInstance(&CLSID_MFMediaEngineClassFactory, None, CLSCTX_INPROC_SERVER)?;
            let engine: IMFMediaEngineEx = factory.CreateInstance(flags, &attributes)?.cast()?;
            // From here on `Drop` shuts it down, also when something below fails.
            let m = Media {
                id,
                engine,
                stream,
                stage,
                size: None,
                place: Default::default(),
                drag: None,
                _player: player,
            };
            if video {
                m.engine.EnableWindowlessSwapchainMode(true)?;
            }
            // The name only tells the player the kind of file.
            let name = BSTR::from(file.to_string_lossy().as_ref());
            m.engine.SetSourceFromByteStream(&m.stream, &name)?;
            Ok(m)
        }
    }

    pub fn playing(&self) -> bool {
        unsafe { !self.engine.IsPaused().as_bool() && !self.engine.IsEnded().as_bool() }
    }

    pub fn play(&self) -> Result<()> {
        unsafe {
            if self.engine.IsEnded().as_bool() {
                self.engine.SetCurrentTime(0.0)?;
            }
            self.engine.Play()
        }
    }

    pub fn toggle(&self) -> Result<()> {
        if self.playing() {
            unsafe { self.engine.Pause() }
        } else {
            self.play()
        }
    }

    /// Length in seconds, once known.
    pub fn length(&self) -> Option<f64> {
        let d = unsafe { self.engine.GetDuration() };
        (d.is_finite() && d > 0.0).then_some(d)
    }

    pub fn position(&self) -> f64 {
        self.drag
            .unwrap_or_else(|| unsafe { self.engine.GetCurrentTime() })
    }

    pub fn seek(&self, to: f64) {
        let to = to.clamp(0.0, self.length().unwrap_or(0.0));
        unsafe {
            let _ = self.engine.SetCurrentTime(to);
        }
    }

    /// Follows the mouse: a new jump only when the last one has ended.
    pub fn drag_to(&mut self, to: f64) {
        self.drag = Some(to);
        if !unsafe { self.engine.IsSeeking() }.as_bool() {
            self.seek(to);
        }
    }

    pub fn volume(&self, percent: u32, muted: bool) {
        // Loudness is not linear: this makes the slider feel even.
        let v = (percent as f64 / 100.0).powi(2);
        unsafe {
            let _ = self.engine.SetVolume(v);
            let _ = self.engine.SetMuted(muted);
        }
    }

    /// The first frame is there: show the player's pictures on our layer.
    pub fn first_frame(&mut self) -> Result<()> {
        let Some(s) = &self.stage else { return Ok(()) };
        let (mut w, mut h, mut ax, mut ay) = (0, 0, 0, 0);
        unsafe {
            self.engine.GetNativeVideoSize(Some(&mut w), Some(&mut h))?;
            // Some videos are stored narrower than they look.
            if self
                .engine
                .GetVideoAspectRatio(Some(&mut ax), Some(&mut ay))
                .is_ok()
                && ax > 0
                && ay > 0
            {
                w = (h as u64 * ax as u64 / ay as u64) as u32;
            }
            let handle = self.engine.GetVideoSwapchainHandle()?;
            let content: IUnknown = s.dcomp.CreateSurfaceFromHandle(handle)?;
            s.visual.SetContent(&content)?;
            s.dcomp.Commit()?;
        }
        self.size = Some((w.max(1), h.max(1)));
        Ok(())
    }

    /// Puts the picture at `r`, in pixels of the window.
    pub fn put_at(&self, r: RECT) {
        let Some(s) = &self.stage else { return };
        if self.place.replace(r) == r {
            return;
        }
        let size = RECT {
            left: 0,
            top: 0,
            right: r.right - r.left,
            bottom: r.bottom - r.top,
        };
        let done = unsafe {
            self.engine
                .UpdateVideoStream(None, Some(&size), None)
                .and_then(|_| s.visual.SetOffsetX2(r.left as f32))
                .and_then(|_| s.visual.SetOffsetY2(r.top as f32))
                .and_then(|_| s.dcomp.Commit())
        };
        if let Err(e) = done {
            crate::log!("No pude colocar el video: {e}");
        }
    }

    pub fn error(&self) -> HRESULT {
        unsafe {
            self.engine
                .GetError()
                .and_then(|e| e.GetExtendedErrorCode())
                .map_or_else(|e| e.code(), |_| E_FAIL)
        }
    }
}

impl Drop for Media {
    fn drop(&mut self) {
        unsafe {
            let _ = self.engine.Shutdown();
            let _ = self.stream.Close();
        }
    }
}
