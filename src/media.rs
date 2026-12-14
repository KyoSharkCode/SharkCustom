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
    /// Times the cover was read for this song (it may arrive after the title).
    pub cover_tries: u8,
}

#[derive(Clone, Copy, Debug)]
pub enum Cmd {
    Toggle,
    Next,
    Previous,
}

enum Msg {
    Cmd(Cmd),
    /// Windows says something changed.
    Wake,
    /// The dashboard is open: also follow the progress every second.
    Live(bool),
    Quit,
}

pub struct Media {
    tx: Sender<Msg>,
    pub current: Arc<Mutex<Option<Track>>>,
}

impl Media {
    /// Starts watching; `msg` is posted to `hwnd` when the track changes (and, while
    /// live, when its progress moves). Windows tells us about changes: no polling.
    pub fn start(hwnd: HWND, msg: u32) -> Media {
        let (tx, rx) = channel();
        let current = Arc::new(Mutex::new(None));
        let shared = current.clone();
        let target = hwnd.0 as isize;
        let wake = tx.clone();
        let _ = std::thread::Builder::new()
            .name("musica".into())
            .spawn(move || run(rx, wake, shared, target, msg));
        Media { tx, current }
    }

    pub fn send(&self, cmd: Cmd) {
        let _ = self.tx.send(Msg::Cmd(cmd));
    }

    pub fn set_live(&self, live: bool) {
        let _ = self.tx.send(Msg::Live(live));
    }
}

impl Drop for Media {
    fn drop(&mut self) {
        let _ = self.tx.send(Msg::Quit);
    }
}

/// 100 ns ticks since 1601, now.
fn now_ticks() -> i64 {
    let ft = unsafe { windows::Win32::System::SystemInformation::GetSystemTimeAsFileTime() };
    (((ft.dwHighDateTime as u64) << 32) | ft.dwLowDateTime as u64) as i64
}

const COVER_TRIES: u8 = 6;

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
    // Some players (browsers, Spotify) announce the song first and its cover a moment
    // later: while the same song has no cover, try again, a few times at most.
    let (cover, cover_tries) = match previous {
        Some(p) if same && (p.cover.is_some() || p.cover_tries >= COVER_TRIES) => {
            (p.cover.clone(), p.cover_tries)
        }
        Some(p) if same => (read_cover(&props).map(Arc::new), p.cover_tries + 1),
        _ => (read_cover(&props).map(Arc::new), 1),
    };
    Some(Track {
        title,
        artist,
        playing,
        position,
        duration,
        cover,
        cover_tries,
    })
}

/// Change handlers on the current session, removed when it changes.
struct Hooks {
    session: GlobalSystemMediaTransportControlsSession,
    props: i64,
    playback: i64,
}

impl Drop for Hooks {
    fn drop(&mut self) {
        let _ = self.session.RemoveMediaPropertiesChanged(self.props);
        let _ = self.session.RemovePlaybackInfoChanged(self.playback);
    }
}

fn hook(session: GlobalSystemMediaTransportControlsSession, wake: &Sender<Msg>) -> Option<Hooks> {
    use windows::Foundation::TypedEventHandler;
    let w1 = wake.clone();
    let props = session
        .MediaPropertiesChanged(&TypedEventHandler::new(move |_, _| {
            let _ = w1.send(Msg::Wake);
            Ok(())
        }))
        .ok()?;
    let w2 = wake.clone();
    let playback = session
        .PlaybackInfoChanged(&TypedEventHandler::new(move |_, _| {
            let _ = w2.send(Msg::Wake);
            Ok(())
        }))
        .ok()?;
    Some(Hooks {
        session,
        props,
        playback,
    })
}

fn run(
    rx: Receiver<Msg>,
    wake: Sender<Msg>,
    shared: Arc<Mutex<Option<Track>>>,
    target: isize,
    msg: u32,
) {
    use windows::Foundation::TypedEventHandler;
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
    let w = wake.clone();
    let session_token = manager
        .CurrentSessionChanged(&TypedEventHandler::new(move |_, _| {
            let _ = w.send(Msg::Wake);
            Ok(())
        }))
        .ok();
    let post = || unsafe {
        let _ = PostMessageW(Some(HWND(target as *mut _)), msg, WPARAM(0), LPARAM(0));
    };
    let mut hooks: Option<Hooks> = None;
    let mut last: Option<Track> = None;
    let mut live = false;
    let mut first = true;
    loop {
        let playing = last.as_ref().is_some_and(|t| t.playing);
        let got = if first {
            first = false;
            Ok(Msg::Wake)
        } else if live && playing {
            rx.recv_timeout(Duration::from_secs(1))
        } else {
            rx.recv()
                .map_err(|_| std::sync::mpsc::RecvTimeoutError::Disconnected)
        };
        match got {
            Ok(Msg::Quit) | Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
            Ok(Msg::Live(on)) => live = on,
            Ok(Msg::Cmd(cmd)) => {
                if let Ok(s) = manager.GetCurrentSession() {
                    let op = match cmd {
                        Cmd::Toggle => s.TryTogglePlayPauseAsync(),
                        Cmd::Next => s.TrySkipNextAsync(),
                        Cmd::Previous => s.TrySkipPreviousAsync(),
                    };
                    let _ = op.and_then(|o| o.get());
                }
            }
            Ok(Msg::Wake) | Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
        }
        // Follow the current session's own changes.
        let current = manager.GetCurrentSession().ok();
        let same = match (&hooks, &current) {
            (Some(h), Some(c)) => h.session == *c,
            (None, None) => true,
            _ => false,
        };
        if !same {
            hooks = current.and_then(|c| hook(c, &wake));
        }
        let now = read(&manager, last.as_ref());
        if now != last {
            if let Ok(mut g) = shared.lock() {
                *g = now.clone();
            }
            last = now;
            post();
        }
    }
    drop(hooks);
    if let Some(t) = session_token {
        let _ = manager.RemoveCurrentSessionChanged(t);
    }
}
