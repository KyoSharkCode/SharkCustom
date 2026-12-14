//! What is playing (Spotify, browser, any app that tells Windows), with play/pause,
//! next and previous. Runs on its own thread only while the dashboard is open.

use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use windows::Media::Control::*;
use windows::Storage::Streams::DataReader;
use windows::Win32::Foundation::*;
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Track {
    pub title: String,
    pub artist: String,
    pub playing: bool,
    /// Seconds.
    pub position: f64,
    pub duration: f64,
    /// Cover image file (PNG/JPEG), read when the song changes.
    pub cover: Option<Arc<Vec<u8>>>,
}

#[derive(Clone, Copy, Debug)]
pub enum Cmd {
    Toggle,
    Next,
    Previous,
}

pub struct Media {
    tx: Sender<Option<Cmd>>,
    pub current: Arc<Mutex<Option<Track>>>,
}

impl Media {
    /// Starts watching; `msg` is posted to `hwnd` when the track or its progress changes.
    pub fn start(hwnd: HWND, msg: u32) -> Media {
        let (tx, rx) = channel();
        let current = Arc::new(Mutex::new(None));
        let shared = current.clone();
        let target = hwnd.0 as isize;
        let _ = std::thread::Builder::new()
            .name("musica".into())
            .spawn(move || run(rx, shared, target, msg));
        Media { tx, current }
    }

    pub fn send(&self, cmd: Cmd) {
        let _ = self.tx.send(Some(cmd));
    }
}

impl Drop for Media {
    fn drop(&mut self) {
        let _ = self.tx.send(None);
    }
}

/// 100 ns ticks since 1601, now.
fn now_ticks() -> i64 {
    let ft = unsafe { windows::Win32::System::SystemInformation::GetSystemTimeAsFileTime() };
    (((ft.dwHighDateTime as u64) << 32) | ft.dwLowDateTime as u64) as i64
}

fn read_cover(props: &GlobalSystemMediaTransportControlsSessionMediaProperties) -> Option<Vec<u8>> {
    let thumb = props.Thumbnail().ok()?;
    let stream = thumb.OpenReadAsync().ok()?.get().ok()?;
    let size = stream.Size().ok()?.min(8 * 1024 * 1024) as u32;
    if size == 0 {
        return None;
    }
    let reader = DataReader::CreateDataReader(&stream).ok()?;
    let got = reader.LoadAsync(size).ok()?.get().ok()?;
    let mut buf = vec![0u8; got as usize];
    reader.ReadBytes(&mut buf).ok()?;
    Some(buf)
}

fn read(
    manager: &GlobalSystemMediaTransportControlsSessionManager,
    previous: Option<&Track>,
) -> Option<Track> {
    let session = manager.GetCurrentSession().ok()?;
    let props = session.TryGetMediaPropertiesAsync().ok()?.get().ok()?;
    let title = props.Title().map(|s| s.to_string()).unwrap_or_default();
    let artist = props.Artist().map(|s| s.to_string()).unwrap_or_default();
    if title.is_empty() && artist.is_empty() {
        return None;
    }
    let playing = session
        .GetPlaybackInfo()
        .and_then(|i| i.PlaybackStatus())
        .is_ok_and(|s| s == GlobalSystemMediaTransportControlsSessionPlaybackStatus::Playing);
    let (mut position, mut duration) = (0.0, 0.0);
    if let Ok(tl) = session.GetTimelineProperties() {
        let pos = tl.Position().map(|t| t.Duration).unwrap_or(0);
        let end = tl.EndTime().map(|t| t.Duration).unwrap_or(0);
        let start = tl.StartTime().map(|t| t.Duration).unwrap_or(0);
        let updated = tl.LastUpdatedTime().map(|t| t.UniversalTime).unwrap_or(0);
        // Windows gives the position as of its last update: add the time since then.
        let extra = if playing && updated > 0 {
            (now_ticks() - updated).max(0)
        } else {
            0
        };
        duration = (end - start).max(0) as f64 / 1e7;
        position = ((pos - start + extra) as f64 / 1e7).clamp(0.0, duration.max(0.0));
    }
    // Same song: keep the cover we already read.
    let same = previous.is_some_and(|p| p.title == title && p.artist == artist);
    let cover = if same {
        previous.and_then(|p| p.cover.clone())
    } else {
        read_cover(&props).map(Arc::new)
    };
    Some(Track {
        title,
        artist,
        playing,
        position,
        duration,
        cover,
    })
}

fn run(rx: Receiver<Option<Cmd>>, shared: Arc<Mutex<Option<Track>>>, target: isize, msg: u32) {
    use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
    }
    let manager = match GlobalSystemMediaTransportControlsSessionManager::RequestAsync()
        .and_then(|op| op.get())
    {
        Ok(m) => m,
        Err(e) => {
            crate::log!("No pude leer la música que suena: {e}");
            return;
        }
    };
    let post = || unsafe {
        let _ = PostMessageW(Some(HWND(target as *mut _)), msg, WPARAM(0), LPARAM(0));
    };
    let mut last: Option<Track> = None;
    let mut wait = Duration::ZERO;
    loop {
        match rx.recv_timeout(wait) {
            Ok(None) | Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => return,
            Ok(Some(cmd)) => {
                if let Ok(s) = manager.GetCurrentSession() {
                    let op = match cmd {
                        Cmd::Toggle => s.TryTogglePlayPauseAsync(),
                        Cmd::Next => s.TrySkipNextAsync(),
                        Cmd::Previous => s.TrySkipPreviousAsync(),
                    };
                    let _ = op.and_then(|o| o.get());
                }
                // Give the player a moment before reading again.
                std::thread::sleep(Duration::from_millis(250));
            }
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
        }
        wait = Duration::from_secs(1);
        let now = read(&manager, last.as_ref());
        // Progress moves every second while playing; otherwise only real changes.
        if now != last {
            if let Ok(mut g) = shared.lock() {
                *g = now.clone();
            }
            last = now;
            post();
        }
    }
}
