//! Game mode decisions. This file is pure logic (no Windows calls) so it can be tested;
//! `sensors.rs` gathers the inputs from Windows.
//!
//! States:
//! - Normal: everything on.
//! - Light: no animations, frozen widgets (OBS open or streaming, a game or heavy app
//!   open, or GPU busy).
//! - Sleeping (per monitor): nothing drawn on the monitor that shows a fullscreen app.

use crate::config::GameModeConfig;
use std::time::{Duration, Instant};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Level {
    Normal,
    Light,
}

#[derive(Clone, Debug)]
pub struct Fullscreen {
    /// Monitor handle as an integer.
    pub monitor: isize,
    /// Lowercase executable path (or name if the path is unavailable).
    pub exe: String,
    /// Windows reports an exclusive Direct3D fullscreen app.
    pub exclusive: bool,
}

#[derive(Default)]
pub struct Inputs {
    pub fullscreen: Option<Fullscreen>,
    /// Running processes: lowercase full paths, or bare exe names when the path is unavailable.
    pub processes: Vec<String>,
    /// Highest GPU usage by another process: (percent, exe name).
    pub gpu_top: Option<(f64, String)>,
    /// "En directo" is on (OBS streaming, or turned on by hand).
    pub live: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Status {
    pub level: Level,
    pub sleeping_monitor: Option<isize>,
    pub obs: bool,
    pub reasons: Vec<String>,
}

pub struct Detector {
    cfg: GameModeConfig,
    /// (monitor, is_game, exe)
    active: Option<(isize, bool, String)>,
    pending: Option<((isize, bool, String), Instant)>,
    clear_since: Option<Instant>,
    gpu_over_since: Option<Instant>,
    gpu_under_since: Option<Instant>,
    gpu_light: bool,
}

const OBS: [&str; 3] = ["obs64.exe", "obs32.exe", "obs.exe"];

/// Launchers and helpers that live next to games but are not games.
const NOT_GAME_HELPERS: [&str; 16] = [
    "leagueclient.exe",
    "leagueclientux.exe",
    "leagueclientuxrender.exe",
    "riotclientservices.exe",
    "riotclientux.exe",
    "riotclientuxrender.exe",
    "riotclientcrashhandler.exe",
    "epicgameslauncher.exe",
    "epicwebhelper.exe",
    "steam.exe",
    "steamwebhelper.exe",
    "steamservice.exe",
    "gameoverlayui.exe",
    "crashreportclient.exe",
    "unrealcefsubprocess.exe",
    "easyanticheat.exe",
];

/// Folders where game launchers install their games.
const GAME_FOLDERS: [&str; 7] = [
    "\\steamapps\\common\\",
    "\\riot games\\",
    "\\epic games\\",
    "\\xboxgames\\",
    "\\gog galaxy\\games\\",
    "\\ea games\\",
    "\\ubisoft game launcher\\games\\",
];

const NOT_GAME_FOLDERS: [&str; 3] = [
    "\\riot games\\riot client\\",
    "\\epic games\\launcher\\",
    "\\steamapps\\common\\steamworks shared\\",
];

pub fn exe_name(path: &str) -> &str {
    path.rsplit(['\\', '/']).next().unwrap_or(path)
}

pub fn is_game(path: &str, cfg: &GameModeConfig) -> bool {
    let name = exe_name(path);
    if cfg.no_juegos.iter().any(|n| n == name) || NOT_GAME_HELPERS.contains(&name) {
        return false;
    }
    if cfg.juegos.iter().any(|n| n == name) {
        return true;
    }
    GAME_FOLDERS.iter().any(|f| path.contains(f))
        && !NOT_GAME_FOLDERS.iter().any(|f| path.contains(f))
}

impl Detector {
    pub fn new(cfg: GameModeConfig) -> Detector {
        Detector {
            cfg,
            active: None,
            pending: None,
            clear_since: None,
            gpu_over_since: None,
            gpu_under_since: None,
            gpu_light: false,
        }
    }

    pub fn update(&mut self, now: Instant, inp: &Inputs) -> Status {
        let obs = inp.processes.iter().any(|p| OBS.contains(&exe_name(p)));
        if !self.cfg.activo {
            return Status {
                level: Level::Normal,
                sleeping_monitor: None,
                obs,
                reasons: vec!["modo juego desactivado".into()],
            };
        }
        self.update_fullscreen(now, inp);
        self.update_gpu(now, inp);

        let mut reasons = Vec::new();
        if inp.live {
            reasons.push("en directo".to_string());
        } else if obs {
            reasons.push("OBS abierto".to_string());
        }
        if let Some(g) = inp.processes.iter().find(|p| is_game(p, &self.cfg)) {
            reasons.push(format!("juego abierto: {}", exe_name(g)));
        }
        if let Some(h) = inp
            .processes
            .iter()
            .find(|p| self.cfg.apps_pesadas.iter().any(|a| a == exe_name(p)))
        {
            reasons.push(format!("app pesada: {}", exe_name(h)));
        }
        if self.gpu_light {
            reasons.push(format!("GPU por encima del {} %", self.cfg.umbral_gpu));
        }
        if let Some((_, true, exe)) = &self.active {
            reasons.push(format!("juego a pantalla completa: {}", exe_name(exe)));
        }
        let level = if reasons.is_empty() {
            Level::Normal
        } else {
            Level::Light
        };
        let sleeping_monitor = self.active.as_ref().map(|a| a.0);
        if let Some((_, false, exe)) = &self.active {
            reasons.push(format!(
                "pantalla completa (no es juego): {}",
                exe_name(exe)
            ));
        }
        Status {
            level,
            sleeping_monitor,
            obs,
            reasons,
        }
    }

    fn update_fullscreen(&mut self, now: Instant, inp: &Inputs) {
        let candidate = inp.fullscreen.as_ref().map(|f| {
            (
                f.monitor,
                f.exclusive || is_game(&f.exe, &self.cfg),
                f.exe.clone(),
            )
        });
        let key = |c: &(isize, bool, String)| (c.0, c.1);
        let enter = Duration::from_secs(self.cfg.espera_entrar_seg);
        let exit = Duration::from_secs(self.cfg.espera_salir_seg);
        match (&candidate, &self.active) {
            (Some(c), Some(a)) if key(c) == key(a) => {
                self.pending = None;
                self.clear_since = None;
            }
            (Some(c), _) => {
                self.clear_since = None;
                match &self.pending {
                    Some((p, since)) if key(p) == key(c) => {
                        if now.duration_since(*since) >= enter {
                            self.active = candidate.clone();
                            self.pending = None;
                        }
                    }
                    _ => self.pending = Some((c.clone(), now)),
                }
            }
            (None, Some(a)) => {
                self.pending = None;
                // Games get a grace period (alt-tab, loading screens); anything else
                // (a video player) gives the screen back right away.
                let exit = if a.1 { exit } else { Duration::ZERO };
                let since = *self.clear_since.get_or_insert(now);
                if now.duration_since(since) >= exit {
                    self.active = None;
                    self.clear_since = None;
                }
            }
            (None, None) => {
                self.pending = None;
                self.clear_since = None;
            }
        }
    }

    fn update_gpu(&mut self, now: Instant, inp: &Inputs) {
        if self.cfg.umbral_gpu == 0 {
            self.gpu_light = false;
            return;
        }
        let hold = Duration::from_secs(self.cfg.umbral_gpu_seg);
        let over = inp
            .gpu_top
            .as_ref()
            .is_some_and(|(p, _)| *p > self.cfg.umbral_gpu as f64);
        if over {
            self.gpu_under_since = None;
            let since = *self.gpu_over_since.get_or_insert(now);
            if now.duration_since(since) >= hold {
                self.gpu_light = true;
            }
        } else {
            self.gpu_over_since = None;
            if self.gpu_light {
                let since = *self.gpu_under_since.get_or_insert(now);
                if now.duration_since(since) >= hold {
                    self.gpu_light = false;
                    self.gpu_under_since = None;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Config;

    fn cfg() -> GameModeConfig {
        Config::default().modo_juego
    }

    fn secs(base: Instant, s: u64) -> Instant {
        base + Duration::from_secs(s)
    }

    const LOL: &str = "c:\\riot games\\league of legends\\game\\league of legends.exe";

    #[test]
    fn classifies_games_and_launchers() {
        let c = cfg();
        assert!(is_game(LOL, &c));
        assert!(!is_game(
            "c:\\riot games\\league of legends\\leagueclient.exe",
            &c
        ));
        assert!(!is_game(
            "c:\\riot games\\riot client\\riotclientservices.exe",
            &c
        ));
        assert!(is_game(
            "d:\\steam\\steamapps\\common\\hades\\hades.exe",
            &c
        ));
        assert!(!is_game(
            "c:\\program files\\google\\chrome\\application\\chrome.exe",
            &c
        ));
        assert!(!is_game(
            "c:\\program files\\epic games\\launcher\\portal\\binaries\\win64\\epicgameslauncher.exe",
            &c
        ));
        let mut c2 = c.clone();
        c2.juegos.push("vrchat.exe".into());
        assert!(is_game("vrchat.exe", &c2));
    }

    #[test]
    fn borderless_game_sleeps_after_delay_and_wakes_after_exit_delay() {
        let mut d = Detector::new(cfg());
        let t0 = Instant::now();
        let fs = Inputs {
            fullscreen: Some(Fullscreen {
                monitor: 1,
                exe: LOL.into(),
                exclusive: false,
            }),
            processes: vec![LOL.into()],
            gpu_top: None,
            live: false,
        };
        assert_eq!(d.update(t0, &fs).sleeping_monitor, None);
        assert_eq!(d.update(secs(t0, 1), &fs).sleeping_monitor, None);
        let s = d.update(secs(t0, 2), &fs);
        assert_eq!(s.sleeping_monitor, Some(1));
        assert_eq!(s.level, Level::Light);
        // Alt+Tab: game still open, not fullscreen any more.
        let out = Inputs {
            fullscreen: None,
            processes: vec![LOL.into()],
            gpu_top: None,
            live: false,
        };
        assert_eq!(d.update(secs(t0, 3), &out).sleeping_monitor, Some(1));
        assert_eq!(d.update(secs(t0, 7), &out).sleeping_monitor, Some(1));
        let s = d.update(secs(t0, 8), &out);
        assert_eq!(s.sleeping_monitor, None);
        assert_eq!(s.level, Level::Light, "game still open keeps light mode");
    }

    #[test]
    fn fullscreen_video_hides_only_that_monitor() {
        let mut d = Detector::new(cfg());
        let t0 = Instant::now();
        let chrome = "c:\\program files\\google\\chrome\\application\\chrome.exe";
        let inp = Inputs {
            fullscreen: Some(Fullscreen {
                monitor: 2,
                exe: chrome.into(),
                exclusive: false,
            }),
            processes: vec![chrome.into()],
            gpu_top: None,
            live: false,
        };
        d.update(t0, &inp);
        let s = d.update(secs(t0, 2), &inp);
        assert_eq!(s.sleeping_monitor, Some(2));
        assert_eq!(s.level, Level::Normal);
        // Leaving fullscreen gives the screen back at once (no game grace period).
        let out = Inputs {
            processes: vec![chrome.into()],
            ..Default::default()
        };
        assert_eq!(d.update(secs(t0, 3), &out).sleeping_monitor, None);
    }

    #[test]
    fn obs_and_heavy_apps_mean_light() {
        let mut d = Detector::new(cfg());
        let s = d.update(
            Instant::now(),
            &Inputs {
                processes: vec!["c:\\program files\\obs-studio\\bin\\64bit\\obs64.exe".into()],
                ..Default::default()
            },
        );
        assert!(s.obs);
        assert_eq!(s.level, Level::Light);
        let mut d = Detector::new(cfg());
        let s = d.update(
            Instant::now(),
            &Inputs {
                processes: vec!["c:\\blender\\blender.exe".into()],
                ..Default::default()
            },
        );
        assert_eq!(s.level, Level::Light);
    }

    #[test]
    fn gpu_threshold_needs_ten_seconds_both_ways() {
        let mut d = Detector::new(cfg());
        let t0 = Instant::now();
        let busy = Inputs {
            gpu_top: Some((85.0, "python.exe".into())),
            ..Default::default()
        };
        let idle = Inputs {
            gpu_top: Some((5.0, "python.exe".into())),
            ..Default::default()
        };
        assert_eq!(d.update(t0, &busy).level, Level::Normal);
        assert_eq!(d.update(secs(t0, 9), &busy).level, Level::Normal);
        assert_eq!(d.update(secs(t0, 10), &busy).level, Level::Light);
        assert_eq!(d.update(secs(t0, 15), &idle).level, Level::Light);
        assert_eq!(d.update(secs(t0, 25), &idle).level, Level::Normal);
    }

    #[test]
    fn disabled_game_mode_is_always_normal() {
        let mut c = cfg();
        c.activo = false;
        let mut d = Detector::new(c);
        let s = d.update(
            Instant::now(),
            &Inputs {
                processes: vec!["obs64.exe".into()],
                ..Default::default()
            },
        );
        assert_eq!(s.level, Level::Normal);
        assert!(s.obs);
    }

    #[test]
    fn streaming_is_light() {
        let mut d = Detector::new(cfg());
        let s = d.update(
            Instant::now(),
            &Inputs {
                live: true,
                ..Default::default()
            },
        );
        assert_eq!(s.level, Level::Light);
        assert_eq!(s.reasons, vec!["en directo".to_string()]);
    }
}
