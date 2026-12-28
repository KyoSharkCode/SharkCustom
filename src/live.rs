//! Follows OBS's stream state on a thread of its own (see `obsws.rs`) and tells the
//! main window. It only runs while OBS is open and "En directo" is automatic.

use crate::obsws::{self, End};
use std::net::TcpStream;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;

/// lParam of the posted message: wParam is 1 (streaming) or 0.
pub const STATE: isize = 0;
/// lParam of the posted message: the connection ended; wParam is `end_code`.
pub const ENDED: isize = 1;

pub struct ObsWatch {
    stop: Arc<AtomicBool>,
    sock: Arc<Mutex<Option<TcpStream>>>,
}

pub fn end_code(e: &End) -> usize {
    match e {
        End::Closed => 0,
        End::NoServer => 1,
        End::NeedPassword => 2,
        End::BadPassword => 3,
        End::Stopped => 4,
        End::Error(_) => 5,
    }
}

impl ObsWatch {
    pub fn start(hwnd: HWND, msg: u32, port: u16, password: Option<String>) -> ObsWatch {
        let stop = Arc::new(AtomicBool::new(false));
        let sock: Arc<Mutex<Option<TcpStream>>> = Arc::new(Mutex::new(None));
        let (stop2, sock2) = (stop.clone(), sock.clone());
        let target = hwnd.0 as isize;
        std::thread::spawn(move || {
            let post = |wp: usize, lp: isize| unsafe {
                let _ = PostMessageW(Some(HWND(target as *mut _)), msg, WPARAM(wp), LPARAM(lp));
            };
            let end = obsws::run(
                port,
                password.as_deref(),
                |s| {
                    if let Ok(mut g) = sock2.lock() {
                        *g = Some(s);
                    }
                },
                |live| post(live as usize, STATE),
                || stop2.load(Ordering::Relaxed),
            );
            if let End::Error(e) = &end {
                crate::log!("Conexión con OBS: {e}");
            }
            if !stop2.load(Ordering::Relaxed) {
                post(end_code(&end), ENDED);
            }
        });
        ObsWatch { stop, sock }
    }
}

impl Drop for ObsWatch {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Ok(g) = self.sock.lock()
            && let Some(s) = g.as_ref()
        {
            let _ = s.shutdown(std::net::Shutdown::Both);
        }
    }
}
