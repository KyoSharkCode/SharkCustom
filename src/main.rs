//! SharkCustom: a lightweight personalization layer for Windows.
#![cfg_attr(windows, windows_subsystem = "windows")]

mod alttab;
mod calendar;
mod cliphist;
mod config;
mod drawer;
mod events;
mod gamemode;
mod layout;
mod log;
mod obsws;
mod quick;
mod search;
mod settingsmodel;
mod theme;
mod traydata;

#[cfg(windows)]
mod ai;
#[cfg(windows)]
mod appbar;
#[cfg(windows)]
mod apps;
#[cfg(windows)]
mod audio;
#[cfg(windows)]
mod audiopanel;
#[cfg(windows)]
mod autostart;
#[cfg(windows)]
mod bar;
#[cfg(windows)]
mod calpanel;
#[cfg(windows)]
mod clipboard;
#[cfg(windows)]
mod clippanel;
#[cfg(windows)]
mod dashpanel;
#[cfg(windows)]
mod gfx;
#[cfg(windows)]
mod island;
#[cfg(windows)]
mod jumplist;
#[cfg(windows)]
mod launcher;
#[cfg(windows)]
mod live;
#[cfg(windows)]
mod logo;
#[cfg(windows)]
mod media;
#[cfg(windows)]
mod monitors;
#[cfg(windows)]
mod net;
#[cfg(windows)]
mod netpanel;
#[cfg(windows)]
mod ocr;
#[cfg(windows)]
mod pill;
#[cfg(windows)]
mod previewpanel;
#[cfg(windows)]
mod secret;
#[cfg(windows)]
mod sensors;
#[cfg(windows)]
mod settings;
#[cfg(windows)]
mod snip;
#[cfg(windows)]
mod switcher;
#[cfg(windows)]
mod sysinfo;
#[cfg(windows)]
mod taskbar;
#[cfg(windows)]
mod tray;
#[cfg(windows)]
mod traypanel;
#[cfg(windows)]
mod wallpaper;
#[cfg(windows)]
mod wifi;
#[cfg(windows)]
mod winkey;
#[cfg(windows)]
mod winutil;

#[cfg(not(windows))]
fn main() {
    eprintln!("SharkCustom solo funciona en Windows.");
}

#[cfg(windows)]
fn main() {
    let args: Vec<String> = std::env::args().collect();
    match args.get(1).map(String::as_str) {
        Some("--vigilante") => {
            if let Some(pid) = args.get(2).and_then(|p| p.parse().ok()) {
                taskbar::run_watchdog(pid);
            }
        }
        Some("--restaurar") => taskbar::restore(),
        _ => app::run(),
    }
}

#[cfg(windows)]
mod app {
    use crate::appbar::{self, AppBar};
    use crate::apps::{self, Pin, PinnedApp, Running};
    use crate::audiopanel::{Act as AudioAct, AudioPanel};
    use crate::bar::{self, Bar, Click, Ctx};
    use crate::config::{self, Config};
    use crate::dashpanel::{Act as DashAct, DashPanel};
    use crate::gamemode::{Detector, Inputs, Status};
    use crate::gfx::Gfx;
    use crate::launcher::{self, Act, Launcher};
    use crate::layout::{self, Edge, Mode};
    use crate::netpanel::{Act as NetAct, NetPanel};
    use crate::pill::{self, Pill};
    use crate::sensors::{self, GpuSampler, ProcessScanner};
    use crate::traypanel::{Anchor, TrayPanel};
    use crate::{monitors, taskbar, tray, winutil::*};
    use std::cell::RefCell;
    use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
    use std::time::{Duration, Instant};
    use windows::Win32::Foundation::*;
    use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::System::ProcessStatus::{
        EmptyWorkingSet, GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX,
    };
    use windows::Win32::System::SystemInformation::GetTickCount64;
    use windows::Win32::System::Threading::{
        CreateMutexW, GetCurrentProcess, GetCurrentProcessId, GetProcessTimes,
    };
    use windows::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent};
    use windows::Win32::UI::HiDpi::{
        DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext,
    };
    use windows::Win32::UI::Shell::ShellExecuteW;
    use windows::Win32::UI::WindowsAndMessaging::*;
    use windows::core::{PCWSTR, w};

    const WM_APP_EVAL: u32 = WM_APP + 1;
    const WM_APP_WINDOWS: u32 = WM_APP + 2;
    const WM_APP_TASKBAR: u32 = WM_APP + 3;
    const WM_APP_LAUNCHER: u32 = WM_APP + 4;
    const WM_APP_INDEX: u32 = WM_APP + 5;
    const WM_APP_TRAY: u32 = WM_APP + 6;
    const WM_APP_FULLSCREEN: u32 = WM_APP + 7;
    const WM_APP_AUDIO: u32 = WM_APP + 8;
    const WM_APP_NET: u32 = WM_APP + 9;
    const WM_APP_WIFI: u32 = WM_APP + 10;
    const WM_APP_MEDIA: u32 = WM_APP + 11;
    const WM_APP_WALLPAPER: u32 = WM_APP + 12;
    const WM_APP_MENU_DONE: u32 = WM_APP + 13;
    /// Claude answered the calendar's AI bar.
    const WM_APP_AI: u32 = WM_APP + 14;
    /// Claude wrote the drawer's note of the day.
    const WM_APP_NOTE: u32 = WM_APP + 15;
    /// OBS streaming state, from `live::ObsWatch`.
    const WM_APP_OBS: u32 = WM_APP + 16;
    /// The screen area for "Texto de la pantalla" was chosen (or cancelled).
    const WM_APP_SNIP: u32 = WM_APP + 17;
    /// Text recognition finished, or moved to another page.
    const WM_APP_OCR: u32 = WM_APP + 18;
    /// Ask for a PDF or a picture (the dialog runs outside the app borrow).
    const WM_APP_PICK_DOC: u32 = WM_APP + 19;
    /// Mirrors "taskbar hidden and not peeking" for the event hook, which can't borrow the app.
    static TASKBAR_HIDDEN: std::sync::atomic::AtomicBool =
        std::sync::atomic::AtomicBool::new(false);
    const WM_MOUSELEAVE: u32 = 0x02A3;
    const WM_CLIPBOARDUPDATE_: u32 = 0x031D;
    const TIMER_TICK: usize = 1;
    const TIMER_RUNNING: usize = 2;
    const TIMER_REBUILD: usize = 3;
    const TIMER_MINUTE: usize = 4;
    const TIMER_TRAY: usize = 5;
    const TIMER_NET: usize = 6;
    const TIMER_NETRATE: usize = 7;
    const TIMER_DASH: usize = 8;
    const TIMER_RECORD: usize = 9;
    /// The mouse rested on a bar app: show its preview.
    const TIMER_PREVIEW: usize = 10;
    /// Preview open: close it once the mouse is neither on it nor on its app.
    const TIMER_PREVIEW_CHECK: usize = 11;
    /// New windows settle their own size and place first; then we check them.
    const TIMER_FIT: usize = 12;
    /// A history entry went to the clipboard: paste it once the window is in front.
    const TIMER_PASTE: usize = 13;
    /// Try OBS's WebSocket server again.
    const TIMER_OBS: usize = 14;
    /// Seconds between tries while OBS is open but its server does not answer.
    const OBS_RETRY_MS: u32 = 15_000;
    /// Minutes between usage samples while recording.
    const RECORD_EVERY_MS: u32 = 60_000;

    const CMD_RELOAD: i32 = 1;
    const CMD_EDIT: i32 = 2;
    const CMD_FOLDER: i32 = 3;
    const CMD_USAGE: i32 = 4;
    const CMD_LOG: i32 = 5;
    const CMD_AUTOSTART: i32 = 6;
    const CMD_TASKBAR: i32 = 7;
    const CMD_EXIT: i32 = 9;
    const CMD_SETTINGS: i32 = 10;
    const CMD_RECORD: i32 = 11;
    const CMD_LIVE: i32 = 12;
    /// Usage recording is on (mirrored for the menu check mark).
    static RECORDING: AtomicBool = AtomicBool::new(false);
    /// "En directo" for the menu: 0 off, 1 on by hand, 2 on because OBS is streaming.
    static LIVE_MENU: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);

    static MAIN_HWND: AtomicIsize = AtomicIsize::new(0);
    static SHELLHOOK_MSG: AtomicIsize = AtomicIsize::new(0);
    static TASKBAR_CREATED_MSG: AtomicIsize = AtomicIsize::new(0);
    static WINDOWS_PENDING: AtomicBool = AtomicBool::new(false);

    thread_local! {
        static APP: RefCell<Option<App>> = const { RefCell::new(None) };
    }

    struct App {
        cfg: Config,
        gfx: Gfx,
        apps: Vec<PinnedApp>,
        running: Running,
        /// Windows asking for attention (flashing), until they are activated.
        attention: std::collections::HashSet<isize>,
        bars: Vec<Bar>,
        pill: Option<Pill>,
        tray: Option<tray::TrayHost>,
        panel: Option<TrayPanel>,
        audio: Option<crate::audio::Audio>,
        apanel: Option<AudioPanel>,
        _net: Option<crate::net::Watch>,
        npanel: Option<NetPanel>,
        wifi: Option<crate::wifi::Wifi>,
        /// Last traffic reading for the network panel's speeds.
        net_last: Option<(Instant, u64, u64)>,
        dash: Option<DashPanel>,
        island: Option<crate::island::Island>,
        /// Only while the dashboard is open.
        sampler: Option<crate::sysinfo::Sampler>,
        media: Option<crate::media::Media>,
        /// The dashboard being opened from the island was asked by the mouse (not a click).
        island_hover: bool,
        /// When the island's panel last closed (a click right after must not reopen it).
        dash_closed_at: Option<std::time::Instant>,
        settings: Option<crate::settings::Settings>,
        logo: crate::logo::Logo,
        calendar: Option<crate::calpanel::CalPanel>,
        preview: Option<crate::previewpanel::Preview>,
        /// App under the mouse waiting for its preview: (bar window, app index).
        preview_want: Option<(HWND, usize)>,
        /// Pinned app held down on a bar: (bar, app index now, press point, moved).
        drag: Option<(HWND, usize, (i32, i32), bool)>,
        /// Tray button pressed while no icon had arrived yet: open once they do.
        tray_pending: Option<(Anchor, f32, std::time::Instant)>,
        /// New windows to keep out from under the bars.
        fit_pending: Vec<isize>,
        /// Monitors where Windows reports a fullscreen app (same signal as the taskbar).
        fullscreen: std::collections::HashSet<isize>,
        reserves: Vec<AppBar>,
        detector: Detector,
        scanner: ProcessScanner,
        gpu: Option<GpuSampler>,
        processes: Vec<String>,
        gpu_top: Option<(f64, String)>,
        status: Option<Status>,
        taskbar_hidden: bool,
        taskbar_peek: bool,
        peek_since: Instant,
        tick: u64,
        own_pid: u32,
        /// `apps` holds the pinned apps first, then running programs that are not pinned.
        pinned: usize,
        started: Instant,
        /// While recording usage: CPU seconds and time at the last sample.
        rec_last: Option<(f64, Instant)>,
        rebuilds: Vec<Instant>,
        rebuilds_stopped: bool,
        launcher: Option<Launcher>,
        /// The user's pinned list; `apps[..pinned]` are these, loaded.
        pins: Vec<Pin>,
        /// The launcher's own pinned list and its loaded apps.
        lpins: Vec<Pin>,
        lapps: Vec<PinnedApp>,
        /// Calendar events (`eventos.toml`).
        events: crate::events::Events,
        /// Last minute (absolute, local) checked for reminders.
        remind_checked: i64,
        ai_slot: crate::ai::Slot,
        note_slot: crate::ai::Slot,
        /// The day the note of the day was last asked for ("YYYY-MM-DD"): once a day.
        note_day: String,
        /// Last game seen in fullscreen (its executable), to put it back if it returns
        /// from Alt+Tab pushed beside the bar.
        last_game: Option<String>,
        /// Window put back, how many times and since when (to never fight a game).
        regrow: Option<(isize, u8, Instant)>,
        /// Our own Alt+Tab.
        switcher: Option<crate::switcher::Switcher>,
        /// Clipboard history (`portapapeles.json`).
        clip: crate::cliphist::History,
        clip_listening: bool,
        /// Copies left out because a password manager marked them private.
        clip_private: u32,
        cpanel: Option<crate::clippanel::ClipPanel>,
        /// The card with the text read from the screen or a file.
        card: Option<crate::snip::Card>,
        ocr_slot: crate::ocr::Slot,
        ocr_busy: bool,
        /// OBS says it is streaming.
        live_obs: bool,
        /// "En directo" turned on by hand from the menu.
        live_manual: bool,
        /// When "En directo" started (None = not live).
        live_since: Option<Instant>,
        obs: Option<crate::live::ObsWatch>,
        /// Waiting to try OBS again.
        obs_waiting: bool,
        /// OBS asked for a password we don't have (or ours is wrong): wait for a new one.
        obs_blocked: bool,
        /// The "server not answering" note was already written this OBS session.
        obs_noted: bool,
    }

    impl Drop for App {
        fn drop(&mut self) {
            crate::winkey::disable();
            if self.clip_listening {
                crate::clipboard::listen(main_hwnd(), false);
            }
            self.reserves.clear();
            if self.taskbar_hidden {
                taskbar::restore();
            }
        }
    }

    /// Runs `f` on the app state if it is not already in use (re-entrant messages are skipped).
    fn with_app<R>(f: impl FnOnce(&mut App) -> R) -> Option<R> {
        APP.with(|a| a.try_borrow_mut().ok().and_then(|mut g| g.as_mut().map(f)))
    }

    fn main_hwnd() -> HWND {
        HWND(MAIN_HWND.load(Ordering::Relaxed) as *mut _)
    }

    pub fn run() {
        unsafe {
            let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
            let _mutex = CreateMutexW(None, true, w!("Local\\KyoSumiVT.SharkCustom"));
            if GetLastError() == ERROR_ALREADY_EXISTS {
                return;
            }
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        }
        crate::log!("SharkCustom {} iniciado", env!("CARGO_PKG_VERSION"));
        crate::autostart::repair();
        let (cfg, err) = Config::load();
        if let Some(e) = err {
            crate::log!("{e}");
        }
        config::CLOCK_12H.store(cfg.apariencia.reloj_12_horas, Ordering::Relaxed);
        let gfx = match Gfx::new() {
            Ok(g) => g,
            Err(e) => {
                crate::log!("No pude iniciar Direct2D: {e}");
                message_box(&format!("SharkCustom no pudo iniciar los gráficos:\n{e}"));
                return;
            }
        };
        register_class(w!("SharkCustomMain"), Some(main_proc));
        register_class(w!("SharkCustomBarra"), Some(bar_proc));
        register_class(w!("SharkCustomPliegue"), Some(pill_proc));
        register_class(w!("SharkCustomLanzador"), Some(launcher_proc));
        register_class(w!("SharkCustomBandeja"), Some(panel_proc));
        register_class(w!("SharkCustomAudio"), Some(audio_panel_proc));
        register_class(w!("SharkCustomRed"), Some(net_panel_proc));
        register_class(w!("SharkCustomHora"), Some(dash_proc));
        register_class(w!("SharkCustomIsla"), Some(island_proc));
        register_class(w!("SharkCustomAjustes"), Some(settings_proc));
        register_class(w!("SharkCustomCalendario"), Some(calendar_proc));
        register_class(w!("SharkCustomVista"), Some(preview_proc));
        register_class(w!("SharkCustomAltTab"), Some(switcher_proc));
        register_class(w!("SharkCustomPortapapeles"), Some(clip_proc));
        register_class(w!("SharkCustomTexto"), Some(card_proc));
        let main = unsafe {
            let hinst = GetModuleHandleW(None).unwrap_or_default();
            match CreateWindowExW(
                WS_EX_TOOLWINDOW,
                w!("SharkCustomMain"),
                w!("SharkCustom"),
                WS_POPUP,
                0,
                0,
                0,
                0,
                None,
                None,
                Some(hinst.into()),
                None,
            ) {
                Ok(h) => h,
                Err(e) => {
                    crate::log!("No pude crear la ventana principal: {e}");
                    return;
                }
            }
        };
        MAIN_HWND.store(main.0 as isize, Ordering::Relaxed);
        appbar::notify_fullscreen(main, WM_APP_FULLSCREEN);

        // Our own tray goes first, so even our appbar messages pass through it.
        let tray_host = if cfg.pliegue.bandeja {
            tray::TrayHost::start(main, WM_APP_TRAY)
        } else {
            None
        };

        // Taskbar: recover from a previous crash, or hide it with a watchdog behind us.
        let mut taskbar_hidden = false;
        if cfg.barra.ocultar_barra_windows {
            taskbar::spawn_watchdog();
            taskbar::hide();
            taskbar_hidden = true;
        } else if taskbar::needs_recovery() {
            taskbar::restore();
        }

        let (pins, apps) = apps::load_pinned(&apps::load_pins(&cfg.barra.apps), &gfx);
        let (lpins, lapps) = apps::load_pinned(&apps::load_launcher_pins(&pins), &gfx);
        crate::log!("{} apps fijadas", apps.len());
        let detector = Detector::new(cfg.modo_juego.clone());
        gfx.set_notify(main);
        let mut app = App {
            cfg,
            gfx,
            apps,
            running: apps::running_windows(),
            attention: Default::default(),
            bars: Vec::new(),
            pill: None,
            tray: tray_host,
            panel: None,
            audio: crate::audio::Audio::new(main, WM_APP_AUDIO),
            apanel: None,
            _net: crate::net::Watch::start(main, WM_APP_NET),
            npanel: None,
            wifi: None,
            net_last: None,
            dash: None,
            island: None,
            sampler: None,
            media: Some(crate::media::Media::start(main, WM_APP_MEDIA)),
            island_hover: false,
            dash_closed_at: None,
            settings: None,
            calendar: None,
            preview: None,
            preview_want: None,
            drag: None,
            tray_pending: None,
            fit_pending: Vec::new(),
            logo: crate::logo::Logo {
                style: crate::logo::Style::Grid,
                image: None,
            },
            fullscreen: std::collections::HashSet::new(),
            reserves: Vec::new(),
            detector,
            scanner: ProcessScanner::default(),
            gpu: None,
            processes: Vec::new(),
            gpu_top: None,
            status: None,
            taskbar_hidden,
            taskbar_peek: false,
            peek_since: Instant::now(),
            tick: 0,
            own_pid: unsafe { GetCurrentProcessId() },
            pinned: 0,
            started: Instant::now(),
            rec_last: None,
            rebuilds: Vec::new(),
            rebuilds_stopped: false,
            launcher: None,
            pins,
            lpins,
            lapps,
            events: load_events(),
            remind_checked: now_abs(),
            ai_slot: Default::default(),
            note_slot: Default::default(),
            note_day: String::new(),
            last_game: None,
            regrow: None,
            switcher: None,
            clip: load_clip(),
            clip_listening: false,
            clip_private: 0,
            cpanel: None,
            card: None,
            ocr_slot: Default::default(),
            ocr_busy: false,
            live_obs: false,
            live_manual: false,
            live_since: None,
            obs: None,
            obs_waiting: false,
            obs_blocked: false,
            obs_noted: false,
        };
        app.gpu = if app.cfg.modo_juego.umbral_gpu > 0 {
            GpuSampler::new()
        } else {
            None
        };
        if app.cfg.modo_juego.umbral_gpu > 0 && app.gpu.is_none() {
            crate::log!("No pude leer el uso de la GPU: el umbral de GPU queda desactivado");
        }
        app.processes = app.scanner.scan();
        app.pinned = app.apps.len();
        app.sync_extras();
        app.apply_theme();
        crate::wallpaper::read_async(main, WM_APP_WALLPAPER);
        app.build();
        app.sync_taskbar_flag();
        app.launcher = Launcher::new(w!("SharkCustomLanzador"));
        if let Some(l) = &mut app.launcher {
            l.refresh_index(main, WM_APP_INDEX);
        }
        app.update_winkey();
        app.prune_clip();
        app.sync_clip_listener();
        app.sync_volume();
        app.sync_network();
        APP.with(|a| *a.borrow_mut() = Some(app));

        let hooks: Vec<HWINEVENTHOOK>;
        unsafe {
            SetTimer(Some(main), TIMER_TICK, 1000, None);
            SetTimer(Some(main), TIMER_MINUTE, pill::ms_to_next_minute(), None);
            let shell_msg = RegisterWindowMessageW(w!("SHELLHOOK"));
            SHELLHOOK_MSG.store(shell_msg as isize, Ordering::Relaxed);
            TASKBAR_CREATED_MSG.store(taskbar::taskbar_created_msg() as isize, Ordering::Relaxed);
            let _ = RegisterShellHookWindow(main);
            let flags = WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS;
            hooks = vec![
                SetWinEventHook(
                    EVENT_SYSTEM_FOREGROUND,
                    EVENT_SYSTEM_FOREGROUND,
                    None,
                    Some(on_foreground),
                    0,
                    0,
                    flags,
                ),
                SetWinEventHook(
                    EVENT_SYSTEM_MENUPOPUPSTART,
                    EVENT_SYSTEM_MENUPOPUPEND,
                    None,
                    Some(on_menu),
                    0,
                    0,
                    WINEVENT_OUTOFCONTEXT,
                ),
                SetWinEventHook(
                    EVENT_SYSTEM_MINIMIZESTART,
                    EVENT_SYSTEM_MINIMIZEEND,
                    None,
                    Some(on_window_change),
                    0,
                    0,
                    flags,
                ),
                SetWinEventHook(
                    EVENT_OBJECT_LOCATIONCHANGE,
                    EVENT_OBJECT_LOCATIONCHANGE,
                    None,
                    Some(on_window_change),
                    0,
                    0,
                    flags,
                ),
                SetWinEventHook(
                    EVENT_OBJECT_DESTROY,
                    EVENT_OBJECT_HIDE,
                    None,
                    Some(on_window_change),
                    0,
                    0,
                    flags,
                ),
            ];
            with_app(|a| {
                a.evaluate(true);
                a.update_maximized();
            });

            let mut msg = MSG::default();
            while GetMessageW(&mut msg, None, 0, 0).as_bool() {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
            for h in hooks {
                let _ = UnhookWinEvent(h);
            }
        }
        // Dropping the app releases the reserved screen space and gives the taskbar back.
        APP.with(|a| a.borrow_mut().take());
        crate::log!("SharkCustom cerrado");
    }

    impl App {
        fn ctx(&self) -> Ctx<'_> {
            Ctx {
                gfx: &self.gfx,
                logo: &self.logo,
                apps: &self.apps,
                running: &self.running,
                attention: &self.attention,
            }
        }

        /// The monitors as the settings app shows them, with the bar each one gets.
        fn monitor_views(&self) -> Vec<crate::settings::MonView> {
            let infos: Vec<layout::MonInfo> =
                monitors::list().into_iter().map(|m| m.info).collect();
            let resolved = resolve_layout(&self.cfg, &infos);
            infos
                .into_iter()
                .zip(resolved)
                .map(|(i, (mode, edge))| crate::settings::MonView {
                    name: i.name,
                    rect: i.rect,
                    primary: i.primary,
                    tablet: i.tablet,
                    mode: layout::mode_name(mode),
                    edge: layout::edge_name(edge),
                })
                .collect()
        }

        fn open_settings(&mut self) {
            if let Some(s) = &self.settings {
                unsafe {
                    let _ = ShowWindow(s.hwnd, SW_RESTORE);
                    crate::launcher::take_focus(s.hwnd);
                }
                return;
            }
            let primary = monitors::list()
                .into_iter()
                .find(|m| m.info.primary)
                .map(|m| m.handle);
            let Some(primary) = primary else { return };
            let scale = crate::winutil::monitor_scale(primary);
            let (_, work) = crate::winutil::monitor_rects(primary);
            let (w, h) = crate::settings::Settings::size(scale);
            let x = work.left + ((work.right - work.left) - w).max(0) / 2;
            let y = work.top + ((work.bottom - work.top) - h).max(0) / 2;
            let hwnd = unsafe {
                CreateWindowExW(
                    WS_EX_APPWINDOW | WS_EX_NOREDIRECTIONBITMAP,
                    w!("SharkCustomAjustes"),
                    w!("Ajustes de SharkCustom"),
                    WS_POPUP | WS_MINIMIZEBOX | WS_SYSMENU,
                    x,
                    y,
                    w,
                    h,
                    None,
                    None,
                    GetModuleHandleW(None).ok().map(|h| h.into()),
                    None,
                )
            };
            let Ok(hwnd) = hwnd else {
                crate::log!("No pude abrir la ventana de ajustes");
                return;
            };
            unsafe {
                // Windows 11 rounds the corners of the window.
                let pref: i32 = 2;
                let _ = windows::Win32::Graphics::Dwm::DwmSetWindowAttribute(
                    hwnd,
                    windows::Win32::Graphics::Dwm::DWMWA_WINDOW_CORNER_PREFERENCE,
                    &pref as *const i32 as *const _,
                    4,
                );
            }
            let mut s = crate::settings::Settings::new(hwnd, scale);
            s.update(&self.gfx, &self.cfg, self.monitor_views());
            s.show(&self.gfx);
            self.settings = Some(s);
        }

        fn close_settings(&mut self) {
            if let Some(s) = self.settings.take() {
                unsafe {
                    let _ = DestroyWindow(s.hwnd);
                }
            }
        }

        /// Shows the reloaded configuration in the settings window, if it is open.
        /// Works out the palette from the settings, the wallpaper colour and the
        /// Windows light/dark mode. Returns whether it changed.
        fn apply_theme(&mut self) -> bool {
            let light = self.cfg.light_theme(crate::wallpaper::windows_light());
            let (accent, tint) = match self.cfg.accent_fixed() {
                Some(c) => (c, false),
                None => match crate::theme::wallpaper() {
                    Some(c) => (c, true),
                    None => (crate::theme::DEFAULT_ACCENT, false),
                },
            };
            let p = crate::theme::Palette::new(light, accent, tint);
            let changed = p != crate::theme::get();
            crate::theme::set(p);
            changed
        }

        /// The wallpaper or the Windows theme changed: redraw only if our colours did.
        fn theme_changed(&mut self) {
            if self.apply_theme() {
                crate::log!("Colores actualizados");
                self.build();
                self.refresh_settings();
            }
        }

        fn refresh_settings(&mut self) {
            if self.settings.is_none() {
                return;
            }
            let mons = self.monitor_views();
            if let Some(s) = &mut self.settings {
                s.update(&self.gfx, &self.cfg, mons);
            }
        }

        /// Writes one setting and applies it.
        fn save_setting(&mut self, table: &[&str], key: &str, value: &crate::config::Value) {
            match config::save_value(table, key, value) {
                Ok(()) => {
                    self.reload();
                    if let Some(s) = &mut self.settings {
                        s.set_status(&self.gfx, "Cambios aplicados", false);
                    }
                }
                Err(e) => {
                    crate::log!("No pude guardar el ajuste {key}: {e}");
                    if let Some(s) = &mut self.settings {
                        s.set_status(&self.gfx, &format!("No pude guardar: {e}"), true);
                    }
                }
            }
        }

        fn settings_act(&mut self, act: crate::settings::Act) {
            use crate::config::Value;
            use crate::settings::Act as S;
            match act {
                S::Close => self.close_settings(),
                S::Minimize => {
                    if let Some(s) = &self.settings {
                        unsafe {
                            let _ = ShowWindowAsync(s.hwnd, SW_MINIMIZE);
                        }
                    }
                }
                S::Section(i) => {
                    if let Some(s) = &mut self.settings {
                        s.select_section(&self.gfx, i);
                    }
                }
                S::Monitor(i) => {
                    if let Some(s) = &mut self.settings {
                        s.select_monitor(&self.gfx, i);
                    }
                }
                S::Set(k, v) => self.save_setting(&[k.table], k.key, &v),
                S::Slider { .. } => {}
                S::ChipRemove(k, i) => {
                    let mut list = crate::settingsmodel::read_list(&self.cfg, k);
                    if i < list.len() {
                        list.remove(i);
                        self.save_setting(&[k.table], k.key, &Value::List(list));
                    }
                }
                S::ChipAdd(..) | S::Restore | S::PickLogo(..) => {}
                S::Autostart => {
                    crate::autostart::set(!crate::autostart::is_enabled());
                    if let Some(s) = &mut self.settings {
                        s.set_status(&self.gfx, "Cambios aplicados", false);
                    }
                }
                S::MonSet(field, value) => {
                    let Some(name) = self
                        .settings
                        .as_ref()
                        .and_then(|s| s.selected_monitor())
                        .map(|m| m.name.clone())
                    else {
                        return;
                    };
                    self.save_setting(&["monitores", &name], field, &Value::Str(value.to_string()));
                }
                S::OpenFolder => shell_open(&config::data_dir().to_string_lossy()),
                S::KeyPaste(which) => {
                    use crate::settingsmodel::Secret;
                    let pasted = crate::winutil::paste_text().unwrap_or_default();
                    let (msg, error) = if !crate::secret::plausible_for(which, &pasted) {
                        (
                            match which {
                                Secret::Claude => {
                                    "En el portapapeles no hay una clave de Claude (empieza por sk-ant-)."
                                }
                                Secret::Obs => {
                                    "En el portapapeles no hay una contraseña: cópiala en OBS y vuelve a pulsar «Pegar»."
                                }
                            },
                            true,
                        )
                    } else if crate::secret::save_to(which, pasted.trim()) {
                        crate::winutil::clear_clipboard();
                        // Never keep it in our own history either.
                        self.clip_forget(&pasted);
                        match which {
                            Secret::Claude => {
                                crate::log!("Clave de Claude guardada (cifrada)");
                                ("Clave guardada y borrada del portapapeles", false)
                            }
                            Secret::Obs => {
                                crate::log!("Contraseña de OBS guardada (cifrada)");
                                self.restart_obs_watch();
                                ("Contraseña guardada y borrada del portapapeles", false)
                            }
                        }
                    } else {
                        ("No pude guardarla", true)
                    };
                    if let Some(s) = &mut self.settings {
                        s.set_status(&self.gfx, msg, error);
                    }
                }
                S::KeyClear(which) => {
                    use crate::settingsmodel::Secret;
                    crate::secret::clear(which);
                    let msg = match which {
                        Secret::Claude => {
                            let _ =
                                std::fs::remove_file(config::data_dir().join("dato_del_dia.txt"));
                            crate::log!("Clave de Claude quitada");
                            "Clave quitada de este PC"
                        }
                        Secret::Obs => {
                            crate::log!("Contraseña de OBS quitada");
                            self.restart_obs_watch();
                            "Contraseña quitada de este PC"
                        }
                    };
                    if let Some(s) = &mut self.settings {
                        s.set_status(&self.gfx, msg, false);
                    }
                }
            }
        }

        fn add_chip(&mut self, k: crate::settingsmodel::Key, entry: String) {
            let mut list = crate::settingsmodel::read_list(&self.cfg, k);
            if !list.iter().any(|e| e.eq_ignore_ascii_case(&entry)) {
                list.push(entry);
                self.save_setting(&[k.table], k.key, &crate::config::Value::List(list));
            }
        }

        fn set_logo_image(
            &mut self,
            style_key: crate::settingsmodel::Key,
            image_key: crate::settingsmodel::Key,
            path: String,
        ) {
            use crate::config::Value;
            if crate::logo::load_image(&self.gfx, &path).is_none() {
                if let Some(s) = &mut self.settings {
                    s.set_status(&self.gfx, "No pude abrir esa imagen", true);
                }
                return;
            }
            if let Err(e) = config::save_value(&[image_key.table], image_key.key, &Value::Str(path))
            {
                if let Some(s) = &mut self.settings {
                    s.set_status(&self.gfx, &format!("No pude guardar: {e}"), true);
                }
                return;
            }
            self.save_setting(
                &[style_key.table],
                style_key.key,
                &Value::Str("imagen".into()),
            );
        }

        fn restore_settings(&mut self) {
            match config::restore_defaults() {
                Ok(()) => {
                    self.reload();
                    if let Some(s) = &mut self.settings {
                        s.set_status(&self.gfx, "Valores de fábrica restaurados", false);
                    }
                }
                Err(e) => {
                    if let Some(s) = &mut self.settings {
                        s.set_status(&self.gfx, &format!("No pude restaurar: {e}"), true);
                    }
                }
            }
        }

        /// (Re)creates one bar per monitor, the pill and the reserved screen strips.
        fn build(&mut self) {
            self.teardown();
            let mons = monitors::list();
            let infos: Vec<layout::MonInfo> = mons.iter().map(|m| m.info.clone()).collect();
            for (m, (mode, edge)) in mons.iter().zip(resolve_layout(&self.cfg, &infos)) {
                let (l, t, r, b) = m.info.rect;
                crate::log!(
                    "Monitor {}: {}x{} en ({}, {}){}{} -> barra {} en {}",
                    m.info.name,
                    r - l,
                    b - t,
                    l,
                    t,
                    if m.info.primary { ", principal" } else { "" },
                    if m.info.tablet {
                        ", pantalla con lápiz o táctil"
                    } else {
                        ""
                    },
                    layout::mode_name(mode),
                    layout::edge_name(edge)
                );
                if mode == Mode::Off {
                    continue;
                }
                let Ok(h) = create_overlay(w!("SharkCustomBarra"), w!("SharkCustom barra")) else {
                    continue;
                };
                let bar = Bar::new(
                    h,
                    &self.cfg,
                    m.handle,
                    mode,
                    edge,
                    m.info.primary,
                    (self.pinned, self.apps.len() - self.pinned),
                );
                if mode == Mode::Visible && self.cfg.barra.reservar_espacio {
                    let e = match edge {
                        Edge::Left => appbar::Edge::Left,
                        Edge::Right => appbar::Edge::Right,
                        Edge::Bottom => appbar::Edge::Bottom,
                    };
                    self.reserves
                        .extend(AppBar::new(e, bar.reserve(), m.handle));
                }
                self.bars.push(bar);
            }
            if self.live_since.is_some() {
                let ctx = Ctx {
                    gfx: &self.gfx,
                    logo: &self.logo,
                    apps: &self.apps,
                    running: &self.running,
                    attention: &self.attention,
                };
                for b in &mut self.bars {
                    b.set_live(true, &ctx);
                }
            }
            // A visible main bar carries the clock and tray at its foot: no pill.
            let full_main = self
                .bars
                .iter()
                .any(|b| b.primary && b.mode == Mode::Visible);
            if self.cfg.pliegue.mostrar
                && !full_main
                && let Some(primary) = mons.iter().find(|m| m.info.primary)
                && let Ok(h) = create_overlay(w!("SharkCustomPliegue"), w!("SharkCustom pliegue"))
            {
                self.pill = Some(Pill::new(h, &self.cfg, primary.handle));
            }
            let sleeping = self.status.as_ref().and_then(|s| s.sleeping_monitor);
            let ctx = Ctx {
                gfx: &self.gfx,
                logo: &self.logo,
                apps: &self.apps,
                running: &self.running,
                attention: &self.attention,
            };
            for b in &mut self.bars {
                if Some(b.monitor.0 as isize) != sleeping {
                    b.wake(&ctx);
                }
            }
            self.refresh_pill();
            if let Some(s) = self.status.clone() {
                self.apply(&s);
            }
            self.update_maximized();
        }

        /// Keeps the unpinned running programs after the pinned apps, in the order
        /// they were opened. Returns true if that list changed.
        fn sync_extras(&mut self) -> bool {
            let own = std::env::current_exe()
                .map(|p| p.to_string_lossy().to_lowercase())
                .unwrap_or_default();
            let pinned: std::collections::HashSet<String> = self.apps[..self.pinned]
                .iter()
                .map(|a| a.target.clone())
                .filter(|t| !t.is_empty())
                .collect();
            let old: Vec<PinnedApp> = self.apps.drain(self.pinned..).collect();
            let before = old.len();
            let mut extras: Vec<PinnedApp> = old
                .into_iter()
                .filter(|a| self.running.contains_key(&a.target))
                .collect();
            let removed = extras.len() != before;
            let mut new: Vec<&String> = self
                .running
                .keys()
                .filter(|p| {
                    !pinned.contains(*p)
                        && **p != own
                        && !apps::is_host_process(p)
                        && !extras.iter().any(|a| &a.target == *p)
                })
                .collect();
            new.sort();
            let added = !new.is_empty();
            for p in new {
                if p.starts_with(apps::APP_KEY) {
                    if let Some(a) = apps::app_for_id(p, &self.gfx) {
                        extras.push(a);
                    }
                } else {
                    extras.push(apps::app_for_exe(p, &self.gfx));
                }
            }
            self.apps.extend(extras);
            added || removed
        }

        /// Safety net: if automatic rebuilds keep firing (more than 5 in 30 s), stop
        /// them and give the Windows taskbar back so the user is never left without one.
        fn too_many_rebuilds(&mut self) -> bool {
            if self.rebuilds_stopped {
                return true;
            }
            let now = Instant::now();
            self.rebuilds
                .retain(|t| now.duration_since(*t) < Duration::from_secs(30));
            self.rebuilds.push(now);
            if self.rebuilds.len() > 5 {
                self.rebuilds_stopped = true;
                if self.taskbar_hidden {
                    taskbar::restore();
                    self.taskbar_hidden = false;
                }
                self.sync_taskbar_flag();
                crate::log!(
                    "Demasiadas recolocaciones seguidas: las detengo y devuelvo la barra de Windows. Usa «Recargar configuración» para volver a intentarlo"
                );
                return true;
            }
            false
        }

        fn teardown(&mut self) {
            self.reserves.clear();
            for b in self.bars.drain(..) {
                unsafe {
                    let _ = DestroyWindow(b.hwnd);
                }
            }
            if let Some(p) = self.pill.take() {
                unsafe {
                    let _ = DestroyWindow(p.hwnd);
                }
            }
        }

        /// The mouse is over a bar app (or not): open, switch or plan the preview.
        fn preview_hover(&mut self, bar: HWND, idx: Option<usize>) {
            let open = self.preview.as_ref().and_then(|p| p.app);
            match idx {
                Some(i) if open == Some((bar, i)) => {}
                Some(i) if open.is_some() => self.open_preview(bar, i),
                Some(i) => {
                    if self.preview_want != Some((bar, i)) {
                        self.preview_want = Some((bar, i));
                        unsafe {
                            SetTimer(Some(main_hwnd()), TIMER_PREVIEW, 450, None);
                        }
                    }
                }
                None => {
                    self.preview_want = None;
                    unsafe {
                        let _ = KillTimer(Some(main_hwnd()), TIMER_PREVIEW);
                    }
                }
            }
        }

        fn open_preview(&mut self, bar: HWND, idx: usize) {
            let Some(b) = self.bar_index(bar).map(|i| &self.bars[i]) else {
                return;
            };
            let (Some(anchor), Some(app)) = (b.app_screen_rect(idx), self.apps.get(idx)) else {
                return;
            };
            let edge = b.edge;
            let wins: Vec<HWND> = (!app.target.is_empty())
                .then(|| self.running.get(&app.target).cloned())
                .flatten()
                .unwrap_or_default();
            if self.preview.is_none() {
                self.preview =
                    create_overlay(w!("SharkCustomVista"), w!("SharkCustom vista previa"))
                        .ok()
                        .map(crate::previewpanel::Preview::new);
            }
            let (name, icon) = (app.name.clone(), app.icon.clone());
            if let Some(p) = &mut self.preview {
                p.open(&self.gfx, bar, idx, &name, icon, &wins, anchor, edge);
                unsafe {
                    SetTimer(Some(main_hwnd()), TIMER_PREVIEW_CHECK, 150, None);
                }
            }
        }

        fn close_preview(&mut self) {
            self.preview_want = None;
            if let Some(p) = &mut self.preview
                && p.is_open()
            {
                p.close(&self.gfx);
            }
            unsafe {
                let _ = KillTimer(Some(main_hwnd()), TIMER_PREVIEW_CHECK);
            }
        }

        /// Dragging a pinned app: it swaps places live as the mouse passes others.
        fn drag_to(&mut self, bar: HWND, x: i32, y: i32) {
            let Some((b, from, (px, py), moved)) = self.drag else {
                return;
            };
            if b != bar {
                return;
            }
            if !moved {
                let far = (x - px).abs().max((y - py).abs()) > 6;
                if !far {
                    return;
                }
                self.close_preview();
            }
            let to = self
                .bar_index(bar)
                .and_then(|i| self.bars[i].app_at(x, y))
                .filter(|&i| i < self.pinned && i < self.pins.len());
            let mut now = from;
            if let Some(to) = to
                && to != from
                && from < self.pins.len()
            {
                let pin = self.pins.remove(from);
                self.pins.insert(to, pin);
                let app = self.apps.remove(from);
                self.apps.insert(to, app);
                now = to;
                let ctx = Ctx {
                    gfx: &self.gfx,
                    logo: &self.logo,
                    apps: &self.apps,
                    running: &self.running,
                    attention: &self.attention,
                };
                for b in &mut self.bars {
                    b.draw(&ctx);
                }
            }
            self.drag = Some((b, now, (px, py), true));
        }

        /// The AppUserModelID behind bar app `i`, to find its recent files: its own
        /// app id, the one its window declares, or the exe's implicit id.
        fn app_aumid(&self, i: usize) -> Option<String> {
            let app = self.apps.get(i)?;
            if let Some(id) = &app.app_id {
                return Some(id.clone());
            }
            if let Some(id) = self
                .running
                .get(&app.target)
                .and_then(|w| w.first())
                .and_then(|&h| crate::jumplist::window_aumid(h))
            {
                return Some(id);
            }
            let file = std::path::Path::new(&app.target).file_name()?.to_str()?;
            self.launcher.as_ref()?.id_for_exe(file)
        }

        /// Whether the cursor is on bar `bar`'s app `idx`.
        fn cursor_on_app(&self, bar: HWND, idx: usize) -> bool {
            let mut pt = POINT::default();
            unsafe {
                let _ = GetCursorPos(&mut pt);
                let _ = windows::Win32::Graphics::Gdi::ScreenToClient(bar, &mut pt);
            }
            self.bar_index(bar)
                .and_then(|i| self.bars[i].app_at(pt.x, pt.y))
                == Some(idx)
        }

        fn primary_bar(&self) -> Option<&Bar> {
            self.bars.iter().find(|b| b.primary)
        }

        /// Shows the pill unless its monitor sleeps or the wave there has risen.
        fn refresh_pill(&mut self) {
            self.refresh_island();
            let icons = self.tray_icons();
            let sleeping = self.status.as_ref().and_then(|s| s.sleeping_monitor);
            let risen = self.primary_bar().is_some_and(|b| b.is_risen());
            let Some(p) = &mut self.pill else { return };
            let hide = risen || Some(p.monitor.0 as isize) == sleeping;
            if hide {
                if p.is_awake() {
                    p.sleep();
                }
            } else {
                p.chevron_open = self.panel.as_ref().is_some_and(|t| t.is_open());
                p.update(&self.gfx, &icons);
            }
        }

        /// The tray icons changed: redraw the pill and the open panel.
        fn tray_changed(&mut self) {
            self.refresh_pill();
            if let Some((anchor, scale, since)) = self.tray_pending
                && !self.tray_icons().is_empty()
            {
                self.tray_pending = None;
                if since.elapsed() < Duration::from_secs(3) {
                    self.toggle_tray_panel(anchor, scale);
                }
            }
            let icons = self.tray_icons();
            if let Some(t) = &mut self.panel {
                t.refresh(&self.gfx, &icons);
            }
            self.sync_tray_button();
        }

        /// Keeps the "^" buttons pointing the right way.
        fn sync_tray_button(&mut self) {
            let open = self.panel.as_ref().is_some_and(|t| t.is_open());
            if bar::TRAY_OPEN.swap(open, Ordering::Relaxed) != open {
                let ctx = self.ctx();
                for b in self.bars.iter().filter(|b| b.foot()) {
                    b.draw(&ctx);
                }
                self.refresh_pill();
            }
        }

        fn close_tray_panel(&mut self) {
            if let Some(t) = &mut self.panel {
                t.close(&self.gfx);
            }
            self.sync_tray_button();
        }

        /// Shows the current volume on the bar and in the open panel.
        fn sync_volume(&mut self) {
            let (vol, muted) = self
                .audio
                .as_ref()
                .map(|a| a.level())
                .unwrap_or((None, false));
            let v = vol.unwrap_or(101);
            let old_v = bar::VOLUME.swap(v, Ordering::Relaxed);
            let old_m = bar::MUTED.swap(muted, Ordering::Relaxed);
            if old_v != v || old_m != muted {
                let ctx = self.ctx();
                self.bars.iter().for_each(|b| b.redraw_status(&ctx));
                // A real change (not the first reading): the island shows it a moment.
                if old_v != 101
                    && v != 101
                    && let Some(i) = &mut self.island
                {
                    i.flash_volume(&self.gfx, v, muted);
                }
            }
            if let Some(p) = &mut self.apanel {
                p.set_level(&self.gfx, vol, muted);
            }
        }

        /// A device was added, removed or became the default.
        fn audio_devices_changed(&mut self) {
            if let Some(a) = &mut self.audio {
                a.follow_default();
            }
            self.sync_volume();
            self.refresh_audio_panel();
        }

        fn refresh_audio_panel(&mut self) {
            if let (Some(p), Some(a)) = (&mut self.apanel, &self.audio)
                && p.is_open()
            {
                p.refresh(&self.gfx, a.snapshot());
            }
        }

        fn sync_network(&mut self) {
            let n = match crate::net::link() {
                crate::net::Link::Offline => 0,
                crate::net::Link::Ethernet => 1,
                crate::net::Link::Wifi => 2,
            };
            if bar::NETWORK.swap(n, Ordering::Relaxed) != n {
                let ctx = self.ctx();
                self.bars.iter().for_each(|b| b.redraw_status(&ctx));
            }
            if let Some(p) = &mut self.npanel
                && p.is_open()
            {
                let info = crate::net::info();
                if info.index != p.info().index {
                    self.net_last = None;
                }
                p.set_info(&self.gfx, info, crate::net::internet());
            }
        }

        fn close_audio_panel(&mut self) {
            if let Some(p) = &mut self.apanel {
                p.close(&self.gfx);
            }
        }

        fn toggle_audio_panel(&mut self, left: i32, bottom: i32, scale: f32) {
            if self.apanel.as_ref().is_some_and(|p| p.is_open()) {
                self.close_audio_panel();
                return;
            }
            let Some(snap) = self.audio.as_ref().map(|a| a.snapshot()) else {
                return;
            };
            self.close_tray_panel();
            self.close_net_panel();
            self.close_dash();
            self.close_calendar();
            if self.apanel.is_none() {
                let hide = self.capture_hidden();
                self.apanel = create_panel_window(w!("SharkCustomAudio")).map(|h| {
                    if hide {
                        unsafe {
                            let _ = SetWindowDisplayAffinity(h, WDA_EXCLUDEFROMCAPTURE);
                        }
                    }
                    AudioPanel::new(h)
                });
            }
            if let Some(p) = &mut self.apanel {
                p.open(&self.gfx, snap, left, bottom, scale);
            }
        }

        /// Closes the panels unless `fg` (the window in front) is one of them.
        fn close_panels_except(&mut self, fg: HWND) {
            // The launcher also closes here: its own WM_ACTIVATE can arrive while
            // the app is busy (e.g. during a bar click) and get lost.
            if let Some(l) = &mut self.launcher
                && l.is_open()
                && l.hwnd != fg
            {
                l.hide(&self.gfx);
            }
            if self
                .panel
                .as_ref()
                .is_some_and(|t| t.is_open() && t.hwnd != fg)
                && !tray_menu_guard()
            {
                self.close_tray_panel();
            }
            if self
                .apanel
                .as_ref()
                .is_some_and(|p| p.is_open() && p.hwnd != fg && !p.dragging)
            {
                self.close_audio_panel();
            }
            if self
                .npanel
                .as_ref()
                .is_some_and(|p| p.is_open() && p.hwnd != fg)
            {
                self.close_net_panel();
            }
            if self
                .dash
                .as_ref()
                .is_some_and(|p| p.is_open() && p.hwnd != fg && !p.hover_mode)
            {
                self.close_dash();
            }
            if self
                .calendar
                .as_ref()
                .is_some_and(|p| p.is_open() && p.hwnd != fg)
            {
                self.close_calendar();
            }
            self.close_preview();
        }

        fn close_calendar(&mut self) {
            if let Some(c) = &mut self.calendar {
                c.close(&self.gfx);
            }
        }

        fn toggle_calendar(&mut self, left: i32, bottom: i32, scale: f32) {
            if self.calendar.as_ref().is_some_and(|c| c.is_open()) {
                self.close_calendar();
                return;
            }
            self.close_tray_panel();
            self.close_audio_panel();
            self.close_net_panel();
            self.close_dash();
            if self.calendar.is_none() {
                let hide = self.capture_hidden();
                self.calendar = create_panel_window(w!("SharkCustomCalendario")).map(|h| {
                    if hide {
                        unsafe {
                            let _ = SetWindowDisplayAffinity(h, WDA_EXCLUDEFROMCAPTURE);
                        }
                    }
                    crate::calpanel::CalPanel::new(h)
                });
            }
            if let Some(c) = &mut self.calendar {
                c.open(&self.gfx, left, bottom, scale, &self.events);
            }
        }

        fn close_dash(&mut self) {
            if self.dash.as_ref().is_some_and(|d| d.is_open()) {
                self.dash_closed_at = Some(std::time::Instant::now());
            }
            let to = self.island.as_ref().map(|i| i.center()).unwrap_or_default();
            if let Some(d) = &mut self.dash {
                d.close(&self.gfx, to);
                d.hover_mode = false;
            }
            if let Some(i) = &mut self.island {
                i.set_open(false);
            }
            self.sampler = None;
            if let Some(m) = &self.media {
                m.set_live(false);
            }
            unsafe {
                let _ = KillTimer(Some(main_hwnd()), TIMER_DASH);
            }
        }

        /// Closes the other panels and makes sure the dashboard window exists.
        fn prepare_dash(&mut self) {
            self.close_tray_panel();
            self.close_audio_panel();
            self.close_net_panel();
            self.close_calendar();
            if self.dash.is_none() {
                let hide = self.capture_hidden();
                self.dash = create_panel_window(w!("SharkCustomHora")).map(|h| {
                    if hide {
                        unsafe {
                            let _ = SetWindowDisplayAffinity(h, WDA_EXCLUDEFROMCAPTURE);
                        }
                    }
                    DashPanel::new(h)
                });
            }
        }

        /// Starts the once-a-second readings and the music progress for the dashboard.
        fn start_dash_data(&mut self) -> crate::sysinfo::Usage {
            let mut sampler = crate::sysinfo::Sampler::new();
            let usage = sampler.sample();
            self.sampler = Some(sampler);
            if let Some(m) = &self.media {
                m.set_live(true);
            }
            unsafe {
                SetTimer(Some(main_hwnd()), TIMER_DASH, 1000, None);
            }
            // The dashboard starts with the music we already know.
            let track = self
                .media
                .as_ref()
                .and_then(|m| m.current.lock().ok().and_then(|g| g.clone()));
            if let Some(d) = &mut self.dash {
                d.set_track(&self.gfx, track);
            }
            usage
        }

        /// The island was hovered (or clicked while docked): grow it into the dashboard.
        fn open_from_island(&mut self, hover: bool) {
            if self.dash.as_ref().is_some_and(|d| d.is_open()) {
                if !hover {
                    self.close_dash();
                }
                return;
            }
            // The click that closed the panel (it lost the focus a moment ago) must not
            // open it again: a click on the island always toggles.
            if !hover
                && self
                    .dash_closed_at
                    .is_some_and(|t| t.elapsed() < std::time::Duration::from_millis(400))
            {
                return;
            }
            if !self.island.as_ref().is_some_and(|i| i.can_expand()) {
                return;
            }
            // Load everything the dashboard needs (GPU library, cover) before the island
            // starts growing, so the swap at the end is instant.
            if self.sampler.is_none() {
                self.prepare_dash();
                self.start_dash_data();
            }
            // The dashboard grows straight out of the island, animated by the
            // compositor (smoother than resizing the island window frame by frame).
            let Some(i) = &mut self.island else { return };
            i.set_open(true);
            self.island_hover = hover;
            self.show_island_dash();
        }

        /// The island finished growing: the real dashboard takes its place.
        fn show_island_dash(&mut self) {
            let hover = self.island_hover;
            let Some((x, y, scale)) = self.island.as_ref().map(|i| {
                let (w, _) = DashPanel::size(i.scale());
                let (x, y) = i.dash_origin(w);
                (x, y, i.scale())
            }) else {
                return;
            };
            self.prepare_dash();
            // The readings started when the island began to grow: this second sample
            // already has a CPU value.
            let usage = match &mut self.sampler {
                Some(s) => s.sample(),
                None => self.start_dash_data(),
            };
            let from = self.island.as_ref().map(|i| i.center()).unwrap_or_default();
            if let Some(d) = &mut self.dash {
                d.open_at(&self.gfx, usage, x, y, scale, hover, from);
            }
        }

        /// Puts the island where it belongs: asleep in games, docked on the bar while
        /// a window is maximized.
        fn refresh_island(&mut self) {
            let Some(primary) = self
                .primary_bar()
                .map(|b| b.monitor)
                .or_else(|| self.island.as_ref().map(|i| i.monitor))
            else {
                return;
            };
            let m = primary.0 as isize;
            let sleeping = self.status.as_ref().and_then(|s| s.sleeping_monitor) == Some(m)
                || self.fullscreen.contains(&m)
                || !self.cfg.isla.mostrar;
            let light = self
                .status
                .as_ref()
                .is_some_and(|s| s.level == crate::gamemode::Level::Light);
            let docked = self
                .primary_bar()
                .is_some_and(|b| b.mode == Mode::Visible && b.edge == Edge::Left && b.is_risen());
            if self.island.is_none() && self.cfg.isla.mostrar {
                self.island = create_overlay(w!("SharkCustomIsla"), w!("SharkCustom isla"))
                    .ok()
                    .map(|h| crate::island::Island::new(h, primary));
                let track = self
                    .media
                    .as_ref()
                    .and_then(|m| m.current.lock().ok().and_then(|g| g.clone()));
                if let Some(i) = &mut self.island {
                    i.set_track(&self.gfx, track.as_ref());
                }
            }
            let Some(i) = &mut self.island else { return };
            if i.monitor != primary {
                i.set_monitor(&self.gfx, primary);
            }
            i.set_still(light);
            i.set_docked(&self.gfx, docked);
            i.set_asleep(&self.gfx, sleeping);
            // Asleep: close a dashboard opened from the island, and stop the readings
            // started for one that was still growing.
            let dash_open = self.dash.as_ref().is_some_and(|d| d.is_open());
            let hover_open = self
                .dash
                .as_ref()
                .is_some_and(|d| d.hover_mode && d.is_open());
            if sleeping && (hover_open || (!dash_open && self.sampler.is_some())) {
                self.close_dash();
            }
        }

        fn dash_tick(&mut self) {
            if let (Some(d), Some(s)) = (&mut self.dash, &mut self.sampler)
                && d.is_open()
            {
                d.set_usage(&self.gfx, s.sample());
            }
        }

        fn media_changed(&mut self) {
            let track = self
                .media
                .as_ref()
                .and_then(|m| m.current.lock().ok().and_then(|g| g.clone()));
            if let Some(i) = &mut self.island {
                i.set_track(&self.gfx, track.as_ref());
            }
            if let Some(d) = &mut self.dash
                && d.is_open()
            {
                d.set_track(&self.gfx, track);
            }
        }

        fn close_net_panel(&mut self) {
            if let Some(p) = &mut self.npanel {
                p.close(&self.gfx);
            }
            self.wifi = None;
            self.net_last = None;
            unsafe {
                let _ = KillTimer(Some(main_hwnd()), TIMER_NETRATE);
            }
        }

        fn toggle_net_panel(&mut self, left: i32, bottom: i32, scale: f32) {
            if self.npanel.as_ref().is_some_and(|p| p.is_open()) {
                self.close_net_panel();
                return;
            }
            self.close_tray_panel();
            self.close_calendar();
            self.close_audio_panel();
            self.close_dash();
            if self.npanel.is_none() {
                let hide = self.capture_hidden();
                self.npanel = create_panel_window(w!("SharkCustomRed")).map(|h| {
                    if hide {
                        unsafe {
                            let _ = SetWindowDisplayAffinity(h, WDA_EXCLUDEFROMCAPTURE);
                        }
                    }
                    NetPanel::new(h)
                });
            }
            let Some(p) = &mut self.npanel else { return };
            let main = main_hwnd();
            self.wifi = crate::wifi::Wifi::open(main, WM_APP_WIFI);
            p.has_wifi = self.wifi.is_some();
            let info = crate::net::info();
            self.net_last = crate::net::counters(info.index).map(|(d, u)| (Instant::now(), d, u));
            p.open(&self.gfx, info, crate::net::internet(), left, bottom, scale);
            if let Some(w) = &self.wifi {
                p.set_networks(&self.gfx, w.networks());
                w.scan();
            }
            unsafe {
                SetTimer(Some(main), TIMER_NETRATE, 1000, None);
            }
        }

        /// Once a second while the network panel is open: download and upload speed.
        fn net_rates(&mut self) {
            let Some(p) = &mut self.npanel else { return };
            if !p.is_open() {
                return;
            }
            let Some((d, u)) = crate::net::counters(p.info().index) else {
                return;
            };
            let now = Instant::now();
            if let Some((t, d0, u0)) = self.net_last {
                let secs = now.duration_since(t).as_secs_f64().max(0.001);
                let down = d.saturating_sub(d0) as f64 * 8.0 / secs;
                let up = u.saturating_sub(u0) as f64 * 8.0 / secs;
                p.set_rates(&self.gfx, down, up);
            }
            self.net_last = Some((now, d, u));
        }

        fn wifi_changed(&mut self) {
            if let (Some(w), Some(p)) = (&self.wifi, &mut self.npanel)
                && p.is_open()
            {
                p.set_networks(&self.gfx, w.networks());
            }
        }

        fn toggle_tray_panel(&mut self, anchor: Anchor, scale: f32) {
            if self.panel.as_ref().is_some_and(|t| t.is_open()) {
                self.close_tray_panel();
                return;
            }
            self.close_audio_panel();
            self.close_net_panel();
            self.close_dash();
            self.close_calendar();
            if self.panel.is_none() {
                let hide = self.capture_hidden();
                self.panel = create_panel_window(w!("SharkCustomBandeja")).map(|h| {
                    if hide {
                        unsafe {
                            let _ = SetWindowDisplayAffinity(h, WDA_EXCLUDEFROMCAPTURE);
                        }
                    }
                    TrayPanel::new(h)
                });
            }
            let icons = self.tray_icons();
            if icons.is_empty() {
                // Nothing to show yet: ask the apps to send their icons again and open
                // as soon as they arrive.
                crate::log!(
                    "Bandeja: sin iconos al abrir (bandeja propia {}); pido a las apps que los reenvíen",
                    if self.tray.is_some() {
                        "activa"
                    } else {
                        "apagada"
                    }
                );
                if let Some(t) = &self.tray {
                    t.announce();
                } else {
                    self.sync_tray();
                }
                self.tray_pending = Some((anchor, scale, std::time::Instant::now()));
                return;
            }
            if let Some(t) = &mut self.panel {
                t.open(&self.gfx, &icons, anchor, scale);
            }
            self.sync_tray_button();
        }

        fn update_maximized(&mut self) {
            let max = apps::maximized_monitors();
            let ctx = Ctx {
                gfx: &self.gfx,
                logo: &self.logo,
                apps: &self.apps,
                running: &self.running,
                attention: &self.attention,
            };
            let mut changed = false;
            for b in &mut self.bars {
                let r = max.contains(&(b.monitor.0 as isize));
                if r != b.is_risen() {
                    changed = true;
                }
                b.set_risen(r, &ctx);
            }
            if changed {
                self.refresh_pill();
            }
        }

        fn reload(&mut self) {
            self.rebuilds.clear();
            self.rebuilds_stopped = false;
            let (cfg, err) = Config::load();
            if let Some(e) = &err {
                crate::log!("{e}");
                message_box(e);
            }
            config::CLOCK_12H.store(cfg.apariencia.reloj_12_horas, Ordering::Relaxed);
            if cfg.barra.ocultar_barra_windows && !self.taskbar_hidden {
                taskbar::spawn_watchdog();
                taskbar::hide();
                self.taskbar_hidden = true;
            } else if !cfg.barra.ocultar_barra_windows && self.taskbar_hidden {
                taskbar::restore();
                self.taskbar_hidden = false;
            }
            self.sync_taskbar_flag();
            let (pins, loaded) = apps::load_pinned(&apps::load_pins(&cfg.barra.apps), &self.gfx);
            let (lpins, lapps) = apps::load_pinned(&apps::load_launcher_pins(&pins), &self.gfx);
            self.lpins = lpins;
            self.lapps = lapps;
            self.pins = pins;
            self.apps = loaded;
            self.pinned = self.apps.len();
            self.sync_extras();
            let old_port = self.cfg.en_directo.puerto;
            self.cfg = cfg;
            self.logo = crate::logo::Logo::load(&self.gfx, &self.cfg);
            self.sync_tray();
            self.detector = Detector::new(self.cfg.modo_juego.clone());
            self.gpu = if self.cfg.modo_juego.umbral_gpu > 0 {
                GpuSampler::new()
            } else {
                None
            };
            self.status = None;
            self.apply_theme();
            self.build();
            self.evaluate(true);
            if old_port != self.cfg.en_directo.puerto {
                self.restart_obs_watch();
            }
            self.sync_clip_listener();
            self.prune_clip();
            self.update_winkey();
            self.refresh_settings();
            crate::log!("Configuración recargada");
        }

        /// Gathers inputs and updates game mode. `full` also rescans processes and GPU.
        fn evaluate(&mut self, full: bool) {
            self.tick += 1;
            // While a game keeps us Light or asleep, look less often: leaving that
            // state is not urgent (full screen exits arrive as events anyway).
            let calm = self.status.as_ref().is_some_and(|s| {
                s.level != crate::gamemode::Level::Normal || s.sleeping_monitor.is_some()
            });
            let (scan_every, gpu_every) = if calm { (6, 6) } else { (3, 2) };
            if full && self.tick.is_multiple_of(scan_every) {
                self.processes = self.scanner.scan();
            }
            if full
                && self.tick.is_multiple_of(gpu_every)
                && let Some(g) = &mut self.gpu
            {
                self.gpu_top = g
                    .sample(self.own_pid)
                    .map(|(v, pid)| (v, self.scanner.name_of(pid)));
            }
            let fullscreen = sensors::foreground_fullscreen(self.own_pid);
            match &fullscreen {
                Some(f)
                    if f.exclusive || crate::gamemode::is_game(&f.exe, &self.cfg.modo_juego) =>
                {
                    self.last_game = Some(f.exe.clone());
                }
                None => self.regrow_game(),
                _ => {}
            }
            let inputs = Inputs {
                fullscreen,
                processes: std::mem::take(&mut self.processes),
                gpu_top: self.gpu_top.clone(),
                live: self.is_live(),
            };
            let status = self.detector.update(Instant::now(), &inputs);
            self.processes = inputs.processes;
            if self.status.as_ref() != Some(&status) {
                let changed_state = self.status.as_ref().is_none_or(|s| {
                    s.level != status.level
                        || s.sleeping_monitor != status.sleeping_monitor
                        || s.obs != status.obs
                });
                if changed_state {
                    let sleep = if status.sleeping_monitor.is_some() {
                        ", un monitor dormido"
                    } else {
                        ""
                    };
                    let why = if status.reasons.is_empty() {
                        "nada especial".to_string()
                    } else {
                        status.reasons.join("; ")
                    };
                    crate::log!("Estado: {:?}{} ({})", status.level, sleep, why);
                }
                self.apply(&status);
                self.status = Some(status);
                self.apply_capture();
                self.sync_obs_watch();
                self.update_winkey();
                self.refresh_pill();
            }
        }

        /// A game that was fullscreen came back from Alt+Tab shifted beside the bar:
        /// give it its whole monitor again, so it is fullscreen and the bar sleeps.
        /// At most twice per window in half a minute, in case the game wants it so.
        fn regrow_game(&mut self) {
            let Some(exe) = &self.last_game else { return };
            let Some((h, mon)) = sensors::game_pushed_aside(self.own_pid, exe) else {
                return;
            };
            let key = h.0 as isize;
            let tries = match self.regrow {
                Some((k, n, since)) if k == key && since.elapsed() < Duration::from_secs(30) => n,
                _ => 0,
            };
            if tries >= 2 {
                return;
            }
            self.regrow = Some((
                key,
                tries + 1,
                match self.regrow {
                    Some((k, _, since)) if tries > 0 && k == key => since,
                    _ => Instant::now(),
                },
            ));
            let name = crate::gamemode::exe_name(exe).to_string();
            crate::log!(
                "Juego desplazado junto a la barra al volver: lo devuelvo a pantalla completa ({name})"
            );
            unsafe {
                let _ = SetWindowPos(
                    h,
                    None,
                    mon.left,
                    mon.top,
                    mon.right - mon.left,
                    mon.bottom - mon.top,
                    SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOOWNERZORDER,
                );
            }
        }

        fn apply(&mut self, s: &Status) {
            let ctx = Ctx {
                gfx: &self.gfx,
                logo: &self.logo,
                apps: &self.apps,
                running: &self.running,
                attention: &self.attention,
            };
            let mut slept = false;
            for b in &mut self.bars {
                let m = b.monitor.0 as isize;
                let asleep = s.sleeping_monitor == Some(m) || self.fullscreen.contains(&m);
                if asleep && b.is_awake() {
                    b.sleep(&self.gfx);
                    slept = true;
                } else if !asleep && !b.is_awake() {
                    b.wake(&ctx);
                }
                b.set_level(s.level, &ctx);
            }
            if slept {
                unsafe {
                    let _ = EmptyWorkingSet(GetCurrentProcess());
                }
            }
        }

        /// Our windows stay out of screen captures while OBS is open (if the setting
        /// asks for it) and always while "En directo" is on.
        fn capture_hidden(&self) -> bool {
            (self.status.as_ref().is_some_and(|s| s.obs)
                && self.cfg.modo_juego.ocultar_en_captura_con_obs)
                || self.is_live()
        }

        fn apply_capture(&self) {
            let affinity = if self.capture_hidden() {
                WDA_EXCLUDEFROMCAPTURE
            } else {
                WDA_NONE
            };
            for h in self
                .bars
                .iter()
                .map(|b| b.hwnd)
                .chain(self.pill.iter().map(|p| p.hwnd))
                .chain(self.panel.iter().map(|t| t.hwnd))
                .chain(self.apanel.iter().map(|t| t.hwnd))
                .chain(self.npanel.iter().map(|t| t.hwnd))
                .chain(self.dash.iter().map(|t| t.hwnd))
                .chain(self.island.iter().map(|t| t.hwnd))
                .chain(self.launcher.iter().map(|l| l.hwnd))
                .chain(self.calendar.iter().map(|c| c.hwnd))
                .chain(self.preview.iter().map(|p| p.hwnd))
                .chain(self.switcher.iter().map(|p| p.hwnd))
                .chain(self.cpanel.iter().map(|p| p.hwnd))
                .chain(self.card.iter().map(|p| p.hwnd))
            {
                unsafe {
                    let _ = SetWindowDisplayAffinity(h, affinity);
                }
            }
        }

        /// Safety net, once a second: a panel window that shows nothing must not
        /// stay up, or it silently eats the clicks of whatever is under it. Also ends
        /// an Alt+Tab whose Alt release was missed.
        fn hide_stray_windows(&mut self) {
            use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_MENU};
            if let Some(s) = &mut self.switcher
                && s.active
                && unsafe { GetAsyncKeyState(VK_MENU.0 as i32) } >= 0
            {
                crate::log!("Alt+Tab sin soltar Alt registrado: lo cierro");
                s.hide(&self.gfx);
                crate::winkey::switch_done();
            }
            let stray: Vec<HWND> = [
                self.switcher.as_ref().map(|p| (p.hwnd, p.is_shown())),
                self.cpanel.as_ref().map(|p| (p.hwnd, p.is_open())),
                self.card.as_ref().map(|p| (p.hwnd, p.is_open())),
                self.calendar.as_ref().map(|p| (p.hwnd, p.is_open())),
                self.dash.as_ref().map(|p| (p.hwnd, p.is_open())),
                self.panel.as_ref().map(|p| (p.hwnd, p.is_open())),
                self.apanel.as_ref().map(|p| (p.hwnd, p.is_open())),
                self.npanel.as_ref().map(|p| (p.hwnd, p.is_open())),
                self.launcher.as_ref().map(|p| (p.hwnd, p.is_open())),
            ]
            .into_iter()
            .flatten()
            .filter(|&(h, open)| {
                !open && unsafe { IsWindowVisible(h) }.as_bool() && !self.gfx.is_retiring(h)
            })
            .map(|(h, _)| h)
            .collect();
            for h in stray {
                let mut buf = [0u16; 64];
                let n = unsafe { GetClassNameW(h, &mut buf) }.max(0) as usize;
                crate::log!(
                    "Ventana vacía que seguía visible ({}): la oculto",
                    String::from_utf16_lossy(&buf[..n])
                );
                unsafe {
                    let _ = ShowWindow(h, SW_HIDE);
                }
            }
        }

        // ----- Alt+Tab -----

        fn switch_key(&mut self, k: crate::winkey::Switch) {
            use crate::winkey::Switch;
            if let Switch::Open { back } = k {
                self.close_preview();
                if let Some(l) = &mut self.launcher {
                    l.hide(&self.gfx);
                }
                if self.switcher.is_none() {
                    self.switcher = create_panel_window(w!("SharkCustomAltTab"))
                        .map(crate::switcher::Switcher::new);
                    self.apply_capture();
                }
                let only = self.cfg.alt_tab.solo_este_monitor;
                let (apps, running) = (&self.apps, &self.running);
                let icon_for = |h: HWND| {
                    let target = running
                        .iter()
                        .find(|(_, ws)| ws.contains(&h))
                        .map(|(t, _)| t)?;
                    apps.iter().find(|a| &a.target == target)?.icon.clone()
                };
                let Some(s) = &mut self.switcher else {
                    crate::winkey::switch_done();
                    return;
                };
                s.open(back, only, icon_for);
                return;
            }
            let Some(s) = &mut self.switcher else {
                crate::winkey::switch_done();
                return;
            };
            if !s.active {
                return;
            }
            match k {
                Switch::Move(m) => s.key(&self.gfx, m),
                Switch::Commit => {
                    s.commit(&self.gfx, None);
                    crate::winkey::switch_done();
                }
                Switch::Cancel => {
                    s.hide(&self.gfx);
                    crate::winkey::switch_done();
                }
                Switch::Close => {
                    s.close_window(&self.gfx, None);
                    if !s.active {
                        crate::winkey::switch_done();
                    }
                }
                Switch::Open { .. } => {}
            }
        }

        fn switcher_act(&mut self, act: crate::switcher::Act) {
            let Some(s) = &mut self.switcher else { return };
            match act {
                crate::switcher::Act::Pick(i) => {
                    s.commit(&self.gfx, Some(i));
                    crate::winkey::switch_done();
                }
                crate::switcher::Act::Close(i) => {
                    s.close_window(&self.gfx, Some(i));
                    if !s.active {
                        crate::winkey::switch_done();
                    }
                }
            }
        }

        // ----- Clipboard history -----

        fn sync_clip_listener(&mut self) {
            let want = self.cfg.portapapeles.activo;
            if want != self.clip_listening {
                crate::clipboard::listen(main_hwnd(), want);
                self.clip_listening = want;
            }
            if !want && let Some(p) = &mut self.cpanel {
                p.hide(&self.gfx);
            }
        }

        /// Drops entries older than the configured days.
        fn prune_clip(&mut self) {
            let gone = self.clip.prune(unix_now(), self.cfg.portapapeles.dias);
            if !gone.is_empty() {
                self.save_clip(gone);
            }
        }

        /// Writes `portapapeles.json` and deletes the pictures that left the history.
        fn save_clip(&self, gone: Vec<String>) {
            let dir = clip_dir();
            let _ = std::fs::create_dir_all(&dir);
            if let Err(e) = std::fs::write(dir.join("portapapeles.json"), self.clip.to_json()) {
                crate::log!("No pude guardar el historial del portapapeles: {e}");
            }
            for f in gone {
                let _ = std::fs::remove_file(dir.join(f));
            }
        }

        /// WM_CLIPBOARDUPDATE: something was copied.
        fn clip_copied(&mut self) {
            if !self.cfg.portapapeles.activo || self.is_live() {
                return;
            }
            let now = unix_now();
            match crate::clipboard::read() {
                crate::clipboard::Copied::Text(t) => {
                    let (kept, gone) = self.clip.add_text(&t, now);
                    if !kept {
                        return;
                    }
                    self.save_clip(gone);
                }
                crate::clipboard::Copied::Image { w, h, bgra } => {
                    // Huge pictures (beyond 8K) are not kept.
                    if (w as u64) * (h as u64) > 7680 * 4320 {
                        return;
                    }
                    let hash = crate::cliphist::hash(&bgra);
                    let file = format!("{hash:016x}.png");
                    let (new, gone) = self.clip.add_image(&file, (w, h), hash, now);
                    if new {
                        let dir = clip_dir();
                        let _ = std::fs::create_dir_all(&dir);
                        if !crate::clipboard::save_png(&dir.join(&file), w, h, &bgra) {
                            crate::log!("No pude guardar la imagen copiada");
                            if let Some(id) = self.clip.entradas.first().map(|e| e.id) {
                                self.clip.remove(id);
                            }
                            return;
                        }
                    }
                    self.save_clip(gone);
                }
                crate::clipboard::Copied::Private => {
                    self.clip_private += 1;
                }
                crate::clipboard::Copied::Nothing => return,
            }
            self.clip_redraw();
        }

        /// Removes a pasted secret from the history.
        fn clip_forget(&mut self, text: &str) {
            self.clip.forget_text(text);
            self.clip.forget_text(text.trim());
            self.save_clip(Vec::new());
            self.clip_redraw();
        }

        fn clip_redraw(&mut self) {
            let v = crate::clippanel::View {
                hist: &self.clip,
                now: unix_now(),
                days: self.cfg.portapapeles.dias,
                private: self.clip_private,
                live: self.live_since.is_some(),
            };
            if let Some(p) = &mut self.cpanel
                && p.is_open()
            {
                p.draw(&self.gfx, &v);
            }
        }

        fn toggle_clip_panel(&mut self) {
            if self.cpanel.as_ref().is_some_and(|p| p.is_open()) {
                self.hide_clip_panel();
                return;
            }
            self.close_tray_panel();
            self.close_audio_panel();
            self.close_net_panel();
            self.close_calendar();
            self.close_dash();
            self.close_preview();
            if let Some(l) = &mut self.launcher {
                l.hide(&self.gfx);
            }
            if self.cpanel.is_none() {
                self.cpanel = create_panel_window(w!("SharkCustomPortapapeles"))
                    .map(crate::clippanel::ClipPanel::new);
                self.apply_capture();
            }
            self.prune_clip();
            let v = crate::clippanel::View {
                hist: &self.clip,
                now: unix_now(),
                days: self.cfg.portapapeles.dias,
                private: self.clip_private,
                live: self.live_since.is_some(),
            };
            if let Some(p) = &mut self.cpanel {
                p.open(&self.gfx, &v);
            }
        }

        fn hide_clip_panel(&mut self) {
            if let Some(p) = &mut self.cpanel
                && p.is_open()
            {
                p.hide(&self.gfx);
                self.clip_private = 0;
            }
        }

        /// Runs `f` on the open clipboard panel with the current view.
        fn with_clip_panel<R>(
            &mut self,
            f: impl FnOnce(&mut crate::clippanel::ClipPanel, &Gfx, &crate::clippanel::View) -> R,
        ) -> Option<R> {
            let v = crate::clippanel::View {
                hist: &self.clip,
                now: unix_now(),
                days: self.cfg.portapapeles.dias,
                private: self.clip_private,
                live: self.live_since.is_some(),
            };
            let p = self.cpanel.as_mut()?;
            if !p.is_open() {
                return None;
            }
            Some(f(p, &self.gfx, &v))
        }

        fn clip_key(&mut self, k: crate::clippanel::Key) {
            use crate::clippanel::Key;
            match k {
                Key::None => {}
                Key::Close => self.hide_clip_panel(),
                Key::Act(a) => self.clip_act(a),
                Key::Remove(id) => {
                    let gone = self.clip.remove(id).into_iter().collect();
                    self.save_clip(gone);
                    self.clip_redraw();
                }
            }
        }

        fn clip_act(&mut self, act: crate::clippanel::Act) {
            use crate::clippanel::Act;
            match act {
                Act::Paste(id) => self.clip_paste(id),
                Act::Pin(id) => {
                    self.clip.toggle_pin(id);
                    self.save_clip(Vec::new());
                    self.clip_redraw();
                }
                Act::Tab(_) => {}
                Act::ClearAll => {
                    let gone = self.clip.clear_unpinned();
                    self.save_clip(gone);
                    self.clip_redraw();
                }
                Act::OpenFile => {
                    self.hide_clip_panel();
                    // The dialog runs its own message loop: open it from the message
                    // queue, not while the app is in use, so timers and keys still work.
                    unsafe {
                        let _ =
                            PostMessageW(Some(main_hwnd()), WM_APP_PICK_DOC, WPARAM(0), LPARAM(0));
                    }
                }
                Act::Snip => {
                    self.hide_clip_panel();
                    self.start_snip();
                }
            }
        }

        /// Puts an entry on the clipboard, goes back to the previous window and pastes.
        fn clip_paste(&mut self, id: u64) {
            let Some(e) = self.clip.entradas.iter().find(|e| e.id == id) else {
                return;
            };
            let ok = if let Some(t) = e.text() {
                crate::clipboard::write_text(t)
            } else if let Some(f) = e.image_file() {
                let path = clip_dir().join(f);
                let png = std::fs::read(&path).ok();
                match crate::clipboard::load_bgra(&path) {
                    Some((w, h, bgra)) => {
                        crate::clipboard::write_image(w, h, &bgra, png.as_deref())
                    }
                    None => false,
                }
            } else {
                false
            };
            let prev = self.cpanel.as_ref().map(|p| p.prev).unwrap_or_default();
            self.hide_clip_panel();
            if !ok {
                crate::log!("No pude poner la entrada en el portapapeles");
                return;
            }
            if !prev.is_invalid() {
                crate::switcher::activate(prev);
                unsafe {
                    SetTimer(Some(main_hwnd()), TIMER_PASTE, 80, None);
                }
            }
        }

        // ----- Text from the screen or a file -----

        fn start_snip(&mut self) {
            if self.ocr_busy {
                return;
            }
            self.hide_clip_panel();
            if let Some(c) = &mut self.card {
                c.hide(&self.gfx);
            }
            if let Some(l) = &mut self.launcher {
                l.hide(&self.gfx);
            }
            crate::snip::start(main_hwnd(), WM_APP_SNIP);
        }

        fn show_card(&mut self, anchor: (i32, i32), state: crate::snip::CardState) {
            if self.card.is_none() {
                self.card = create_panel_window(w!("SharkCustomTexto")).map(crate::snip::Card::new);
                self.apply_capture();
            }
            if let Some(c) = &mut self.card {
                c.show(&self.gfx, anchor, state);
            }
        }

        fn snip_done(&mut self, taken: bool) {
            if !taken {
                return;
            }
            let Some(shot) = crate::snip::take() else {
                return;
            };
            if shot.w < 4 || shot.h < 4 {
                return;
            }
            self.show_card(
                (shot.rect.left, shot.rect.bottom),
                crate::snip::CardState::Reading("Leyendo el texto…".into()),
            );
            self.ocr_busy = true;
            crate::ocr::start(
                main_hwnd(),
                WM_APP_OCR,
                crate::ocr::Job::Pixels {
                    w: shot.w,
                    h: shot.h,
                    bgra: shot.bgra,
                },
                self.ocr_slot.clone(),
            );
        }

        /// Reads the text of a PDF or a picture (chosen or dropped on the panel).
        fn ocr_file(&mut self, path: std::path::PathBuf) {
            if self.ocr_busy {
                return;
            }
            let mut pt = POINT::default();
            unsafe {
                let _ = GetCursorPos(&mut pt);
            }
            let mon = unsafe {
                windows::Win32::Graphics::Gdi::MonitorFromPoint(
                    pt,
                    windows::Win32::Graphics::Gdi::MONITOR_DEFAULTTONEAREST,
                )
            };
            let (_, work) = monitor_rects(mon);
            let anchor = (
                (work.left + work.right) / 2 - 190,
                work.top + (work.bottom - work.top) / 3,
            );
            let name = path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            self.show_card(
                anchor,
                crate::snip::CardState::Reading(format!("Leyendo «{name}»…")),
            );
            self.ocr_busy = true;
            crate::ocr::start(
                main_hwnd(),
                WM_APP_OCR,
                crate::ocr::Job::File(path),
                self.ocr_slot.clone(),
            );
        }

        fn ocr_message(&mut self, wp: usize, lp: isize) {
            use crate::snip::CardState;
            if lp == crate::ocr::PROGRESS {
                let (page, total) = (wp >> 16, wp & 0xFFFF);
                if let Some(c) = &mut self.card {
                    c.set_state(
                        &self.gfx,
                        CardState::Reading(format!("Leyendo la página {page} de {total}…")),
                    );
                }
                return;
            }
            self.ocr_busy = false;
            let Some(out) = self.ocr_slot.lock().ok().and_then(|mut g| g.take()) else {
                return;
            };
            let state = if let Some(e) = out.error {
                crate::log!("No pude leer el texto: {e}");
                CardState::Failed(e)
            } else if out.text.trim().is_empty() {
                CardState::Failed(if out.no_japanese {
                    "No encontré texto. Si era japonés, añade el japonés en los idiomas de Windows."
                        .into()
                } else {
                    "No encontré texto en esa zona.".into()
                })
            } else {
                crate::clipboard::write_text(&out.text);
                CardState::Done {
                    text: out.text,
                    language: out.language,
                    no_japanese: out.no_japanese,
                }
            };
            if let Some(c) = &mut self.card {
                c.set_state(&self.gfx, state);
            }
        }

        fn card_act(&mut self, act: crate::snip::CardAct) {
            use crate::snip::{CardAct, CardState};
            match act {
                CardAct::OneLine => {
                    if let Some(c) = &mut self.card
                        && let CardState::Done { text, .. } = &c.state
                    {
                        crate::clipboard::write_text(&crate::cliphist::one_line(text));
                        c.joined = true;
                        c.touch();
                        c.draw(&self.gfx);
                    }
                }
                CardAct::Again => self.start_snip(),
                CardAct::Close => {
                    if let Some(c) = &mut self.card {
                        c.hide(&self.gfx);
                    }
                }
                CardAct::Languages => open_uri(w!("ms-settings:regionlanguage")),
            }
        }

        // ----- "En directo" -----

        fn is_live(&self) -> bool {
            self.live_obs || self.live_manual
        }

        /// Starts or stops listening to OBS: only while OBS is open and the setting is on.
        fn sync_obs_watch(&mut self) {
            let obs_open = self.status.as_ref().is_some_and(|s| s.obs);
            if !obs_open {
                // A new OBS session gets a fresh try (and a fresh note in the log).
                self.obs_blocked = false;
                self.obs_noted = false;
            }
            let want = self.cfg.en_directo.automatico && obs_open && !self.obs_blocked;
            if want && self.obs.is_none() && !self.obs_waiting {
                let password = crate::secret::load_from(crate::settingsmodel::Secret::Obs);
                self.obs = Some(crate::live::ObsWatch::start(
                    main_hwnd(),
                    WM_APP_OBS,
                    self.cfg.en_directo.puerto,
                    password,
                ));
            } else if !want {
                self.obs = None;
                self.obs_waiting = false;
                unsafe {
                    let _ = KillTimer(Some(main_hwnd()), TIMER_OBS);
                }
                if self.live_obs {
                    self.live_obs = false;
                    self.live_changed();
                }
            }
        }

        /// New password or settings: connect again from scratch.
        fn restart_obs_watch(&mut self) {
            self.obs = None;
            self.obs_blocked = false;
            self.obs_waiting = false;
            unsafe {
                let _ = KillTimer(Some(main_hwnd()), TIMER_OBS);
            }
            self.sync_obs_watch();
        }

        fn obs_message(&mut self, wp: usize, lp: isize) {
            if lp == crate::live::STATE {
                let live = wp == 1;
                if live != self.live_obs {
                    self.live_obs = live;
                    self.live_changed();
                }
                return;
            }
            // The connection ended.
            self.obs = None;
            if self.live_obs {
                self.live_obs = false;
                self.live_changed();
            }
            match wp {
                // Closed, NoServer, Error: OBS may still be starting; try again later.
                0 | 1 | 5 => {
                    if wp == 1 && !self.obs_noted {
                        self.obs_noted = true;
                        crate::log!(
                            "OBS está abierto pero su servidor WebSocket no responde (en OBS: Herramientas › Ajustes del servidor WebSocket)"
                        );
                    }
                    if self.status.as_ref().is_some_and(|s| s.obs) {
                        self.obs_waiting = true;
                        unsafe {
                            SetTimer(Some(main_hwnd()), TIMER_OBS, OBS_RETRY_MS, None);
                        }
                    }
                }
                2 => {
                    self.obs_blocked = true;
                    crate::log!("OBS pide contraseña: pégala en Ajustes › Atajos y directo");
                }
                3 => {
                    self.obs_blocked = true;
                    crate::log!(
                        "La contraseña de OBS no es correcta: vuelve a pegarla en Ajustes › Atajos y directo"
                    );
                }
                _ => {}
            }
        }

        fn toggle_live(&mut self) {
            self.live_manual = !self.live_manual;
            self.live_changed();
        }

        /// "En directo" went on or off: icon on the bar, captures, game mode.
        fn live_changed(&mut self) {
            let live = self.is_live();
            LIVE_MENU.store(
                if self.live_obs {
                    2
                } else {
                    u8::from(self.live_manual)
                },
                Ordering::Relaxed,
            );
            if live == self.live_since.is_some() {
                return;
            }
            if live {
                let how = if self.live_obs { "OBS" } else { "a mano" };
                crate::log!("En directo ({how})");
                self.live_since = Some(Instant::now());
            } else {
                let mins = self
                    .live_since
                    .map(|t| t.elapsed().as_secs() / 60)
                    .unwrap_or(0);
                crate::log!("Fin del directo ({mins} min)");
                self.live_since = None;
            }
            let ctx = Ctx {
                gfx: &self.gfx,
                logo: &self.logo,
                apps: &self.apps,
                running: &self.running,
                attention: &self.attention,
            };
            for b in &mut self.bars {
                b.set_live(live, &ctx);
            }
            self.apply_capture();
            self.clip_redraw();
            unsafe {
                let _ = PostMessageW(Some(main_hwnd()), WM_APP_EVAL, WPARAM(0), LPARAM(0));
            }
        }

        fn tray_icons(&self) -> Vec<tray::Visible> {
            if self.tray.is_some() && self.cfg.pliegue.bandeja {
                tray::visible(&self.cfg.pliegue.bandeja_ocultar)
            } else {
                Vec::new()
            }
        }

        fn sync_tray(&mut self) {
            let want = self.cfg.pliegue.bandeja;
            if want && self.tray.is_none() {
                self.tray = tray::TrayHost::start(main_hwnd(), WM_APP_TRAY);
            } else if !want {
                self.tray = None;
            }
        }

        fn minute(&mut self) {
            let icons = self.tray_icons();
            if self.pill.as_ref().is_some_and(|p| p.is_awake())
                && let Some(p) = &mut self.pill
            {
                p.update(&self.gfx, &icons);
            }
            let ctx = self.ctx();
            for b in self.bars.iter().filter(|b| b.foot() && b.is_awake()) {
                b.draw(&ctx);
            }
            if let Some(i) = &mut self.island {
                i.minute(&self.gfx);
            }
            self.check_reminders();
            if let Some(c) = &mut self.calendar
                && c.is_open()
            {
                // The red "now" line moves.
                c.draw(&self.gfx, &self.events);
            }
            if let Some(l) = &mut self.launcher
                && l.is_open()
            {
                // The greeting shows the time and the next event.
                l.agenda = crate::events::next_line(&self.events, now_abs());
                l.draw(&self.gfx, &self.lapps);
            }
        }

        /// Shows the reminders due since the last check on the island (not while gaming
        /// or streaming: then nothing interrupts).
        fn check_reminders(&mut self) {
            let now = now_abs();
            let from = self.remind_checked.max(now - 30);
            self.remind_checked = now;
            let due: Vec<(String, i64)> = self
                .events
                .due(from, now)
                .into_iter()
                .map(|e| (e.title.clone(), e.start_abs() - now))
                .collect();
            let Some((title, mins)) = due.into_iter().next() else {
                return;
            };
            // With OBS the island is kept out of the capture, so only Kyo sees it; if
            // that setting is off, it would show on stream: stay quiet.
            let hidden_from_obs = self.cfg.modo_juego.ocultar_en_captura_con_obs;
            let quiet = self
                .status
                .as_ref()
                .is_some_and(|s| s.sleeping_monitor.is_some() || (s.obs && !hidden_from_obs));
            if quiet {
                crate::log!("Aviso del calendario sin mostrar (juego u OBS)");
                return;
            }
            let text = if mins <= 0 {
                format!("Ahora: {title}")
            } else {
                format!("En {mins} min: {title}")
            };
            if let Some(i) = &mut self.island {
                i.flash_reminder(&self.gfx, text);
            }
        }

        fn save_events(&mut self) {
            if let Err(e) = std::fs::write(events_path(), self.events.to_toml()) {
                crate::log!("No pude guardar los eventos: {e}");
            }
        }

        /// The calendar's AI bar sent something: ask Claude, if there is a key.
        fn ask_claude(&mut self, request: String) {
            let Some(key) = crate::secret::load() else {
                if let Some(c) = &mut self.calendar {
                    c.set_note(
                        &self.gfx,
                        "Para usar la IA, pon tu clave de Claude en Ajustes › General.",
                        &self.events,
                    );
                }
                return;
            };
            let t = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
            let today = (t.wYear as i32, t.wMonth as u32, t.wDay as u32);
            let user = crate::events::ai_user_message(
                today,
                t.wHour as u32 * 60 + t.wMinute as u32,
                &self.events,
                &request,
            );
            crate::ai::ask_calendar(key, user, self.ai_slot.clone(), main_hwnd(), WM_APP_AI);
        }

        fn calendar_outcome(&mut self, out: crate::calpanel::Outcome) {
            use crate::calpanel::Outcome;
            match out {
                Outcome::None => {}
                Outcome::Changed => {
                    self.save_events();
                    if let Some(l) = &mut self.launcher {
                        l.draw(&self.gfx, &self.lapps);
                    }
                }
                Outcome::Ask(text) => self.ask_claude(text),
                Outcome::Close => self.close_calendar(),
            }
        }

        fn toggle_taskbar_peek(&mut self) {
            if !self.taskbar_hidden {
                return;
            }
            self.taskbar_peek = !self.taskbar_peek;
            self.peek_since = Instant::now();
            self.sync_taskbar_flag();
            if self.taskbar_peek {
                taskbar::show_temporarily();
            } else {
                taskbar::keep_hidden();
            }
        }

        fn sync_taskbar_flag(&self) {
            TASKBAR_HIDDEN.store(self.taskbar_hidden && !self.taskbar_peek, Ordering::Relaxed);
        }

        /// The Windows key opens the launcher, except while a game is in full screen
        /// (then the hook is removed entirely).
        fn update_winkey(&self) {
            let gaming = self
                .status
                .as_ref()
                .is_some_and(|s| s.sleeping_monitor.is_some());
            use crate::winkey::*;
            let mut f = 0;
            if self.cfg.lanzador.tecla_windows && self.launcher.is_some() {
                f |= WINKEY;
            }
            if self.cfg.alt_tab.activo {
                f |= ALTTAB;
            }
            if self.cfg.portapapeles.activo {
                f |= CLIPBOARD;
            }
            if self.cfg.portapapeles.texto_de_pantalla {
                f |= SNIP;
            }
            set(main_hwnd(), WM_APP_LAUNCHER, if gaming { 0 } else { f });
        }

        /// Saves a new pinned list and refreshes the bars and the launcher.
        fn set_pins(&mut self, pins: Vec<Pin>) {
            apps::save_pins(&pins);
            let (pins, loaded) = apps::load_pinned(&pins, &self.gfx);
            self.pins = pins;
            self.apps = loaded;
            self.pinned = self.apps.len();
            self.sync_extras();
            let (p, e) = (self.pinned, self.apps.len() - self.pinned);
            let ctx = Ctx {
                gfx: &self.gfx,
                logo: &self.logo,
                apps: &self.apps,
                running: &self.running,
                attention: &self.attention,
            };
            for b in &mut self.bars {
                b.set_apps(p, e, &ctx);
            }
            if let Some(l) = &mut self.launcher {
                l.draw(&self.gfx, &self.lapps);
            }
        }

        /// Pins a launcher app or a running program, unless it is already pinned.
        fn pin(&mut self, pin: Pin) {
            let target = match &pin {
                Pin::App(id, _) => apps::app_target(id),
                Pin::Path(p) => p.to_lowercase(),
            };
            let dup = self.pins.contains(&pin)
                || (!target.is_empty()
                    && self.apps[..self.pinned].iter().any(|a| a.target == target));
            if dup {
                return;
            }
            let mut pins = self.pins.clone();
            pins.push(pin);
            crate::log!("App fijada");
            self.set_pins(pins);
        }

        fn unpin(&mut self, i: usize) {
            if i >= self.pins.len() {
                return;
            }
            let mut pins = self.pins.clone();
            pins.remove(i);
            crate::log!("App quitada de la barra");
            self.set_pins(pins);
        }

        /// Position of `pin` in the bar's list: the same entry, or the same program.
        fn bar_pin_index(&self, pin: &Pin) -> Option<usize> {
            if let Some(i) = self.pins.iter().position(|p| p == pin) {
                return Some(i);
            }
            let target = match pin {
                Pin::App(id, _) => apps::app_target(id),
                Pin::Path(p) => p.to_lowercase(),
            };
            if target.is_empty() {
                return None;
            }
            self.apps[..self.pinned]
                .iter()
                .position(|a| a.target == target)
        }

        fn toggle_bar_pin(&mut self, pin: Pin) {
            match self.bar_pin_index(&pin) {
                Some(i) => self.unpin(i),
                None => self.pin(pin),
            }
        }

        fn toggle_launcher_pin(&mut self, pin: Pin) {
            let mut pins = self.lpins.clone();
            match pins.iter().position(|p| *p == pin) {
                Some(i) => {
                    pins.remove(i);
                }
                None => pins.push(pin),
            }
            apps::save_launcher_pins(&pins);
            let (lpins, lapps) = apps::load_pinned(&pins, &self.gfx);
            self.lpins = lpins;
            self.lapps = lapps;
            if let Some(l) = &mut self.launcher {
                l.draw(&self.gfx, &self.lapps);
            }
        }

        /// Opens or closes the drawer. `from` is the button it grows out of (none when
        /// opened with the Windows key).
        fn toggle_launcher(&mut self, from: Option<(i32, i32)>) {
            if self.launcher.as_ref().is_some_and(|l| l.is_open()) {
                if let Some(l) = &mut self.launcher {
                    l.hide(&self.gfx);
                }
                return;
            }
            let note = self.note_of_today();
            let agenda = crate::events::next_line(&self.events, now_abs());
            let Some(l) = &mut self.launcher else { return };
            l.refresh_index(main_hwnd(), WM_APP_INDEX);
            l.note = note;
            l.agenda = agenda;
            l.show(&self.gfx, &self.lapps, from);
        }

        /// Today's note from `dato_del_dia.txt`. If it is missing and there is a Claude
        /// key, asks for one in the background (at most once a day, even if it fails).
        fn note_of_today(&mut self) -> Option<String> {
            let t = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
            let date = (t.wYear as i32, t.wMonth as u32, t.wDay as u32);
            let today = crate::events::format_date(date);
            let path = config::data_dir().join("dato_del_dia.txt");
            if let Ok(text) = std::fs::read_to_string(&path)
                && let Some((day, line)) = text.trim().split_once('\t')
                && day == today
            {
                return Some(line.to_string());
            }
            if self.note_day == today {
                return None;
            }
            let key = crate::secret::load()?;
            self.note_day = today;
            let events: Vec<String> = self
                .events
                .on_day(date)
                .iter()
                .map(|e| format!("{} a las {}", e.title, crate::events::time_12(e.start)))
                .collect();
            let context = format!(
                "Hoy es {}. Son las {}. Eventos de hoy: {}.",
                crate::events::long_date(date),
                crate::events::time_12(t.wHour as u32 * 60 + t.wMinute as u32),
                if events.is_empty() {
                    "ninguno".to_string()
                } else {
                    events.join("; ")
                }
            );
            crate::ai::daily_note(
                key,
                context,
                self.note_slot.clone(),
                main_hwnd(),
                WM_APP_NOTE,
            );
            None
        }

        /// The note of the day came back: keep it for today and show it.
        fn note_arrived(&mut self) {
            let result = self.note_slot.lock().ok().and_then(|mut g| g.take());
            match result {
                Some(Ok(text)) => {
                    let line = text
                        .lines()
                        .map(str::trim)
                        .find(|l| !l.is_empty())
                        .unwrap_or("")
                        .trim_matches('"')
                        .to_string();
                    if line.is_empty() {
                        return;
                    }
                    let path = config::data_dir().join("dato_del_dia.txt");
                    let _ = std::fs::write(path, format!("{}\t{line}\n", self.note_day));
                    if let Some(l) = &mut self.launcher {
                        l.note = Some(line);
                        l.draw(&self.gfx, &self.lapps);
                    }
                }
                Some(Err(e)) => crate::log!("Dato del día: {e}"),
                None => {}
            }
        }

        fn launcher_act(&mut self, act: Act) {
            if let Some(l) = &mut self.launcher {
                l.hide(&self.gfx);
            }
            match act {
                Act::Pinned(i) => {
                    if let Some(app) = self.lapps.get(i) {
                        apps::activate_or_launch(app, &self.running);
                    }
                }
                Act::App(id, name) => {
                    if let Some(l) = &mut self.launcher {
                        l.remember(&id, &name);
                    }
                    if id == launcher::SETTINGS_ID {
                        self.open_settings();
                    } else {
                        launcher::launch(&id);
                    }
                }
                Act::Lock => unsafe {
                    let _ = windows::Win32::System::Shutdown::LockWorkStation();
                },
                Act::Sleep => unsafe {
                    let _ = windows::Win32::System::Power::SetSuspendState(false, false, false);
                },
                Act::Restart => run_hidden("shutdown.exe", "/r /t 0"),
                Act::Shutdown => run_hidden("shutdown.exe", "/s /t 0"),
                Act::PinnedMany(list) => {
                    for i in list {
                        if let Some(app) = self.lapps.get(i) {
                            apps::activate_or_launch(app, &self.running);
                        }
                    }
                }
                Act::File(path) => launcher::open_path(&path),
                Act::Setting(uri) => launcher::open_path(uri),
                Act::Copy(text) => {
                    if copy_text(&text) {
                        crate::log!("Cajón: resultado copiado");
                    }
                }
                Act::Settings | Act::Group(_) | Act::Tab | Act::Letter(_) => {}
            }
        }

        fn command(&mut self, cmd: i32) {
            let dir = config::data_dir();
            match cmd {
                CMD_RELOAD => self.reload(),
                CMD_SETTINGS => self.open_settings(),
                CMD_EDIT => open_with_notepad(&config::config_path().to_string_lossy()),
                CMD_LOG => open_with_notepad(&dir.join("registro.log").to_string_lossy()),
                CMD_FOLDER => shell_open(&dir.to_string_lossy()),
                CMD_USAGE => message_box(&self.usage_report()),
                CMD_RECORD => self.toggle_recording(),
                CMD_LIVE => self.toggle_live(),
                CMD_AUTOSTART => crate::autostart::set(!crate::autostart::is_enabled()),
                CMD_TASKBAR => self.toggle_taskbar_peek(),
                CMD_EXIT => unsafe { PostQuitMessage(0) },
                _ => {}
            }
        }

        /// Starts or stops writing a usage sample every minute to `consumo.csv`.
        fn toggle_recording(&mut self) {
            let path = config::data_dir().join("consumo.csv");
            if self.rec_last.take().is_some() {
                RECORDING.store(false, Ordering::Relaxed);
                unsafe {
                    let _ = KillTimer(Some(main_hwnd()), TIMER_RECORD);
                }
                crate::log!("Grabación de consumo detenida");
                message_box(&format!(
                    "Grabación de consumo detenida.\n\nEl archivo está en:\n{}",
                    path.to_string_lossy()
                ));
                return;
            }
            if !path.exists() {
                let _ = std::fs::write(
                    &path,
                    "fecha;hora;cpu_%_de_un_nucleo;ram_mb;ram_privada_mb;modo_juego;paneles_abiertos;barras\n",
                );
            }
            self.rec_last = Some((process_usage().0, Instant::now()));
            RECORDING.store(true, Ordering::Relaxed);
            unsafe {
                SetTimer(Some(main_hwnd()), TIMER_RECORD, RECORD_EVERY_MS, None);
            }
            crate::log!("Grabación de consumo iniciada");
        }

        fn record_sample(&mut self) {
            let Some((last_cpu, last_at)) = self.rec_last else {
                return;
            };
            let (cpu, ws, private) = process_usage();
            let secs = last_at.elapsed().as_secs_f64().max(1.0);
            self.rec_last = Some((cpu, Instant::now()));
            let level = self
                .status
                .as_ref()
                .map(|s| format!("{:?}", s.level))
                .unwrap_or_else(|| "-".into());
            let panels = [
                self.panel.as_ref().is_some_and(|p| p.is_open()),
                self.apanel.as_ref().is_some_and(|p| p.is_open()),
                self.npanel.as_ref().is_some_and(|p| p.is_open()),
                self.calendar.as_ref().is_some_and(|p| p.is_open()),
                self.dash.as_ref().is_some_and(|p| p.is_open()),
                self.launcher.as_ref().is_some_and(|p| p.is_open()),
            ]
            .iter()
            .filter(|o| **o)
            .count();
            let t = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
            let (h, ampm) = config::clock_hour(t.wHour, true);
            // Decimal comma, so Excel in Spanish reads the numbers.
            let n = |v: f64, d: usize| format!("{v:.d$}").replace('.', ",");
            let line = format!(
                "{:04}-{:02}-{:02};{}:{:02} {};{};{};{};{};{};{}\n",
                t.wYear,
                t.wMonth,
                t.wDay,
                h,
                t.wMinute,
                ampm.unwrap_or(""),
                n((cpu - last_cpu) / secs * 100.0, 2),
                n(ws, 1),
                n(private, 1),
                level,
                panels,
                self.bars.len()
            );
            use std::io::Write;
            if let Ok(mut f) = std::fs::OpenOptions::new()
                .append(true)
                .open(config::data_dir().join("consumo.csv"))
            {
                let _ = f.write_all(line.as_bytes());
            }
        }

        fn usage_report(&self) -> String {
            {
                let (cpu, ws, private) = process_usage();
                let up = self.started.elapsed().as_secs_f64().max(1.0);
                let level = self
                    .status
                    .as_ref()
                    .map(|s| format!("{:?}", s.level))
                    .unwrap_or_else(|| "-".into());
                format!(
                    "Consumo de SharkCustom\n\nRAM en uso: {:.1} MB\nRAM privada: {:.1} MB\nCPU usada: {:.2} s en {:.0} min (media {:.2} % de un núcleo)\nBarras: {}\nEstado del modo juego: {}",
                    ws,
                    private,
                    cpu,
                    up / 60.0,
                    cpu / up * 100.0,
                    self.bars.len(),
                    level
                )
            }
        }

        fn bar_index(&self, hwnd: HWND) -> Option<usize> {
            self.bars.iter().position(|b| b.hwnd == hwnd)
        }

        /// Runs `f` on the bar that owns `hwnd`, with the shared drawing context.
        fn on_bar<R>(&mut self, hwnd: HWND, f: impl FnOnce(&mut Bar, &Ctx) -> R) -> Option<R> {
            let i = self.bar_index(hwnd)?;
            let ctx = Ctx {
                gfx: &self.gfx,
                logo: &self.logo,
                apps: &self.apps,
                running: &self.running,
                attention: &self.attention,
            };
            Some(f(&mut self.bars[i], &ctx))
        }
    }

    /// CPU seconds used so far, working set and private memory (MB) of this process.
    fn process_usage() -> (f64, f64, f64) {
        unsafe {
            let mut pmc = PROCESS_MEMORY_COUNTERS_EX {
                cb: std::mem::size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32,
                ..Default::default()
            };
            let _ = GetProcessMemoryInfo(
                GetCurrentProcess(),
                &mut pmc as *mut _ as *mut PROCESS_MEMORY_COUNTERS,
                pmc.cb,
            );
            let (mut c, mut e, mut k, mut u) = (
                FILETIME::default(),
                FILETIME::default(),
                FILETIME::default(),
                FILETIME::default(),
            );
            let _ = GetProcessTimes(GetCurrentProcess(), &mut c, &mut e, &mut k, &mut u);
            let ft = |f: FILETIME| {
                ((f.dwHighDateTime as u64) << 32 | f.dwLowDateTime as u64) as f64 / 10_000_000.0
            };
            (
                ft(k) + ft(u),
                pmc.WorkingSetSize as f64 / 1_048_576.0,
                pmc.PrivateUsage as f64 / 1_048_576.0,
            )
        }
    }

    fn message_box(text: &str) {
        let t = wide(text);
        unsafe {
            MessageBoxW(
                None,
                PCWSTR(t.as_ptr()),
                w!("SharkCustom"),
                MB_OK | MB_ICONINFORMATION,
            );
        }
    }

    fn shell_open(path: &str) {
        let p = wide(path);
        unsafe {
            ShellExecuteW(
                None,
                w!("open"),
                PCWSTR(p.as_ptr()),
                PCWSTR::null(),
                PCWSTR::null(),
                SW_SHOWNORMAL,
            );
        }
    }

    /// Small right-click menu for an app: pin or unpin. Returns true if chosen.
    enum AppMenu {
        Nothing,
        Pin,
        New,
        Close,
        Recent(usize),
    }

    /// Right-click menu of a bar app: recent files, new window, close, pin.
    fn app_menu(
        owner: HWND,
        pinned: bool,
        recent: &[crate::jumplist::Recent],
        open_windows: usize,
    ) -> AppMenu {
        unsafe {
            let Ok(menu) = CreatePopupMenu() else {
                return AppMenu::Nothing;
            };
            if !recent.is_empty() {
                let _ = AppendMenuW(menu, MF_STRING | MF_GRAYED, 0, w!("Recientes"));
                for (k, r) in recent.iter().enumerate() {
                    // A lone "&" would underline the next letter.
                    let name = windows::core::HSTRING::from(r.name.replace('&', "&&"));
                    let _ = AppendMenuW(menu, MF_STRING, 100 + k, &name);
                }
                let _ = AppendMenuW(menu, MF_SEPARATOR, 0, None);
            }
            let _ = AppendMenuW(menu, MF_STRING, 2, w!("Abrir otra ventana"));
            match open_windows {
                0 => {}
                1 => {
                    let _ = AppendMenuW(menu, MF_STRING, 3, w!("Cerrar ventana"));
                }
                _ => {
                    let _ = AppendMenuW(menu, MF_STRING, 3, w!("Cerrar todas las ventanas"));
                }
            }
            let text = if pinned {
                w!("Quitar de la barra")
            } else {
                w!("Fijar en la barra")
            };
            let _ = AppendMenuW(menu, MF_STRING, 1, text);
            let mut pt = POINT::default();
            let _ = GetCursorPos(&mut pt);
            let _ = SetForegroundWindow(owner);
            let cmd = TrackPopupMenu(
                menu,
                TPM_RETURNCMD | TPM_LEFTALIGN | TPM_TOPALIGN | TPM_RIGHTBUTTON,
                pt.x,
                pt.y,
                None,
                owner,
                None,
            )
            .0;
            let _ = DestroyMenu(menu);
            match cmd {
                1 => AppMenu::Pin,
                2 => AppMenu::New,
                3 => AppMenu::Close,
                k if k >= 100 => AppMenu::Recent((k - 100) as usize),
                _ => AppMenu::Nothing,
            }
        }
    }

    /// Shows a popup menu at the mouse and returns the chosen id (0 = nothing).
    fn popup(owner: HWND, entries: &[(usize, String)]) -> usize {
        unsafe {
            let Ok(menu) = CreatePopupMenu() else {
                return 0;
            };
            for (id, text) in entries {
                if *id == 0 {
                    let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
                } else {
                    let t = wide(text);
                    let _ = AppendMenuW(menu, MF_STRING, *id, PCWSTR(t.as_ptr()));
                }
            }
            let mut pt = POINT::default();
            let _ = GetCursorPos(&mut pt);
            let _ = SetForegroundWindow(owner);
            let cmd = TrackPopupMenu(
                menu,
                TPM_RETURNCMD | TPM_LEFTALIGN | TPM_TOPALIGN | TPM_RIGHTBUTTON,
                pt.x,
                pt.y,
                None,
                owner,
                None,
            )
            .0;
            let _ = DestroyMenu(menu);
            cmd as usize
        }
    }

    /// Right click in the drawer: pin, unpin, rename, and the group entries.
    fn drawer_right_click(hwnd: HWND, x: i32, y: i32) {
        let Some(act) = with_app(|a| a.launcher.as_ref()?.act_at(x, y)).flatten() else {
            return;
        };
        if let Act::Group(g) = act {
            let entries = [
                (5, "Cambiar nombre del grupo".to_string()),
                (6, "Deshacer grupo".to_string()),
            ];
            match popup(hwnd, &entries) {
                5 => with_app(|a| {
                    if let Some(l) = &mut a.launcher {
                        l.start_rename_group(&a.gfx, &a.lapps, g);
                    }
                }),
                6 => with_app(|a| {
                    if let Some(l) = &mut a.launcher {
                        l.ungroup(&a.gfx, &a.lapps, g);
                    }
                }),
                _ => None,
            };
            return;
        }
        let hit = with_app(|a| {
            let l = a.launcher.as_ref()?;
            let pin = match &act {
                Act::Pinned(i) => a.lpins.get(*i)?.clone(),
                Act::App(id, name) => Pin::App(id.clone(), name.clone()),
                _ => return None,
            };
            let (key, shown) = l.key_of(&act, &a.lapps)?;
            let grouped = l.in_group(&key);
            let in_bar = a.bar_pin_index(&pin).is_some();
            let in_launcher = a.lpins.contains(&pin);
            Some((pin, key, shown, grouped, in_bar, in_launcher))
        })
        .flatten();
        let Some((pin, key, shown, grouped, in_bar, in_launcher)) = hit else {
            return;
        };
        let mut entries = vec![
            (
                2,
                if in_launcher {
                    "Quitar del cajón"
                } else {
                    "Fijar en el cajón"
                }
                .to_string(),
            ),
            (
                1,
                if in_bar {
                    "Quitar de la barra"
                } else {
                    "Fijar en la barra"
                }
                .to_string(),
            ),
            (0, String::new()),
            (3, "Cambiar nombre".to_string()),
        ];
        if grouped {
            entries.push((4, "Sacar del grupo".to_string()));
        }
        match popup(hwnd, &entries) {
            1 => with_app(|a| a.toggle_bar_pin(pin)),
            2 => with_app(|a| a.toggle_launcher_pin(pin)),
            3 => with_app(|a| {
                if let Some(l) = &mut a.launcher {
                    l.start_rename(&a.gfx, &a.lapps, key, shown);
                }
            }),
            4 => with_app(|a| {
                if let Some(l) = &mut a.launcher {
                    l.leave_group(&a.gfx, &a.lapps, &key);
                }
            }),
            _ => None,
        };
    }

    fn run_hidden(exe: &str, args: &str) {
        let (e, a) = (wide(exe), wide(args));
        unsafe {
            ShellExecuteW(
                None,
                w!("open"),
                PCWSTR(e.as_ptr()),
                PCWSTR(a.as_ptr()),
                PCWSTR::null(),
                SW_HIDE,
            );
        }
    }

    /// Runs a launcher action. Settings opens the SharkCustom menu, which must run
    /// outside the app borrow (it has its own message loop).
    fn launcher_do(act: Act) {
        if act == Act::Settings {
            // The gear goes straight to the settings app (the full menu stays on
            // right-click over the bar).
            with_app(|a| {
                if let Some(l) = &mut a.launcher {
                    l.hide(&a.gfx);
                }
                a.open_settings();
            });
        } else {
            with_app(|a| a.launcher_act(act));
        }
    }

    fn open_with_notepad(path: &str) {
        let p = wide(&format!("\"{path}\""));
        unsafe {
            ShellExecuteW(
                None,
                w!("open"),
                w!("notepad.exe"),
                PCWSTR(p.as_ptr()),
                PCWSTR::null(),
                SW_SHOWNORMAL,
            );
        }
    }

    /// Bar mode and edge of each monitor: automatic choice, then the user's overrides.
    fn resolve_layout(cfg: &Config, infos: &[layout::MonInfo]) -> Vec<(Mode, Edge)> {
        let main_edge = layout::parse_edge(&cfg.barra.posicion).unwrap_or(Edge::Left);
        layout::auto_layout(infos, main_edge)
            .into_iter()
            .zip(infos)
            .map(|((mode, edge), m)| match cfg.monitores.get(&m.name) {
                Some(o) => (
                    o.modo
                        .as_deref()
                        .and_then(layout::parse_mode)
                        .unwrap_or(mode),
                    o.posicion
                        .as_deref()
                        .and_then(layout::parse_edge)
                        .unwrap_or(edge),
                ),
                None => (mode, edge),
            })
            .collect()
    }

    unsafe extern "system" fn settings_proc(
        hwnd: HWND,
        msg: u32,
        wp: WPARAM,
        lp: LPARAM,
    ) -> LRESULT {
        use windows::Win32::UI::Input::KeyboardAndMouse::{
            ReleaseCapture, SetCapture, TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent,
        };
        match msg {
            WM_NCHITTEST => {
                let mut pt = POINT {
                    x: (lp.0 & 0xffff) as i16 as i32,
                    y: ((lp.0 >> 16) & 0xffff) as i16 as i32,
                };
                unsafe {
                    let _ = windows::Win32::Graphics::Gdi::ScreenToClient(hwnd, &mut pt);
                }
                let caption = with_app(|a| {
                    a.settings
                        .as_ref()
                        .is_some_and(|s| s.is_caption(pt.x, pt.y))
                })
                .unwrap_or(false);
                LRESULT(if caption { HTCAPTION } else { HTCLIENT } as isize)
            }
            WM_CLOSE => {
                with_app(|a| a.close_settings());
                LRESULT(0)
            }
            WM_KEYDOWN if wp.0 == 0x1B => {
                with_app(|a| a.close_settings());
                LRESULT(0)
            }
            WM_LBUTTONDOWN => {
                let (x, y) = lparam_point(lp.0);
                let drag = with_app(|a| match &mut a.settings {
                    Some(s) => s.mouse_down(&a.gfx, x, y),
                    None => false,
                })
                .unwrap_or(false);
                if drag {
                    unsafe {
                        SetCapture(hwnd);
                    }
                }
                LRESULT(0)
            }
            WM_LBUTTONUP => {
                let (x, y) = lparam_point(lp.0);
                let act = with_app(|a| {
                    let s = a.settings.as_mut()?;
                    if s.dragging() {
                        s.end_drag()
                    } else {
                        s.hit(x, y)
                    }
                })
                .flatten();
                unsafe {
                    let _ = ReleaseCapture();
                }
                // The file picker and the question run their own message loop: they
                // must run outside `with_app`, or every other window would stop
                // answering while they are open.
                use crate::settings::Act as S;
                match act {
                    Some(S::ChipAdd(k, add)) => {
                        if let Some(entry) = crate::settings::pick_file(hwnd, add) {
                            with_app(|a| a.add_chip(k, entry));
                        }
                    }
                    Some(S::PickLogo(style_key, image_key)) => {
                        if let Some(path) = crate::settings::pick_image(hwnd) {
                            with_app(|a| a.set_logo_image(style_key, image_key, path));
                        }
                    }
                    Some(S::Restore) => {
                        let yes = unsafe {
                            MessageBoxW(
                                Some(hwnd),
                                w!(
                                    "¿Seguro que quieres volver a los valores de fábrica? Se perderán todos tus ajustes."
                                ),
                                w!("SharkCustom"),
                                MB_YESNO | MB_ICONQUESTION,
                            )
                        } == IDYES;
                        if yes {
                            with_app(|a| a.restore_settings());
                        }
                    }
                    Some(act) => {
                        with_app(|a| a.settings_act(act));
                    }
                    None => {}
                }
                LRESULT(0)
            }
            WM_MOUSEMOVE => {
                let (x, y) = lparam_point(lp.0);
                let mut t = TRACKMOUSEEVENT {
                    cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE,
                    hwndTrack: hwnd,
                    dwHoverTime: 0,
                };
                unsafe {
                    let _ = TrackMouseEvent(&mut t);
                }
                with_app(|a| {
                    if let Some(s) = &mut a.settings {
                        s.mouse_move(&a.gfx, x, y);
                    }
                });
                LRESULT(0)
            }
            WM_MOUSELEAVE => {
                with_app(|a| {
                    if let Some(s) = &mut a.settings {
                        s.mouse_leave(&a.gfx);
                    }
                });
                LRESULT(0)
            }
            WM_MOUSEWHEEL => {
                let delta = ((wp.0 >> 16) & 0xffff) as i16 as i32;
                with_app(|a| {
                    if let Some(s) = &mut a.settings {
                        s.wheel(&a.gfx, delta);
                    }
                });
                LRESULT(0)
            }
            _ => unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
        }
    }

    fn show_menu(owner: HWND, x: i32, y: i32, taskbar_hidden: bool) -> i32 {
        unsafe {
            let Ok(menu) = CreatePopupMenu() else {
                return 0;
            };
            let item = |id: i32, text: PCWSTR, flags: MENU_ITEM_FLAGS| {
                let _ = AppendMenuW(menu, MF_STRING | flags, id as usize, text);
            };
            item(CMD_SETTINGS, w!("Ajustes"), MF_STRING);
            let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
            item(CMD_RELOAD, w!("Recargar configuración"), MF_STRING);
            item(CMD_EDIT, w!("Editar configuración"), MF_STRING);
            item(CMD_FOLDER, w!("Abrir carpeta de SharkCustom"), MF_STRING);
            let auto = if crate::autostart::is_enabled() {
                MF_CHECKED
            } else {
                MF_UNCHECKED
            };
            item(CMD_AUTOSTART, w!("Iniciar con Windows"), auto);
            if taskbar_hidden {
                item(
                    CMD_TASKBAR,
                    w!("Mostrar u ocultar la barra de Windows"),
                    MF_STRING,
                );
            }
            let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
            item(CMD_USAGE, w!("Ver consumo"), MF_STRING);
            let rec = if RECORDING.load(Ordering::Relaxed) {
                MF_CHECKED
            } else {
                MF_UNCHECKED
            };
            item(CMD_RECORD, w!("Grabar consumo (cada minuto)"), rec);
            item(CMD_LOG, w!("Ver registro"), MF_STRING);
            let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
            match LIVE_MENU.load(Ordering::Relaxed) {
                2 => item(
                    CMD_LIVE,
                    w!("En directo (lo detecta OBS)"),
                    MF_CHECKED | MF_GRAYED,
                ),
                1 => item(CMD_LIVE, w!("En directo"), MF_CHECKED),
                _ => item(CMD_LIVE, w!("En directo"), MF_UNCHECKED),
            }
            let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
            item(CMD_EXIT, w!("Salir de SharkCustom"), MF_STRING);
            let _ = SetForegroundWindow(owner);
            let cmd = TrackPopupMenu(
                menu,
                TPM_RETURNCMD | TPM_LEFTALIGN | TPM_TOPALIGN | TPM_RIGHTBUTTON,
                x,
                y,
                None,
                owner,
                None,
            )
            .0;
            let _ = DestroyMenu(menu);
            cmd
        }
    }

    /// When a tray icon was right-clicked from our panel (tick count), and how many
    /// popup menus are open right now (any process).
    static TRAY_MENU_AT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    static MENUS_OPEN: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(0);

    /// The tray panel must stay open: an icon's menu is about to show or showing.
    fn tray_menu_guard() -> bool {
        let at = TRAY_MENU_AT.load(Ordering::Relaxed);
        at != 0
            && (MENUS_OPEN.load(Ordering::Relaxed) > 0
                || unsafe { GetTickCount64() }.saturating_sub(at) < 1500)
    }

    /// Popup menus opening and closing. When the last one closes after a tray
    /// right-click, the order is done and the tray panel can go.
    unsafe extern "system" fn on_menu(
        _: HWINEVENTHOOK,
        event: u32,
        _: HWND,
        _: i32,
        _: i32,
        _: u32,
        _: u32,
    ) {
        if event == EVENT_SYSTEM_MENUPOPUPSTART {
            MENUS_OPEN.fetch_add(1, Ordering::Relaxed);
        } else {
            let left = MENUS_OPEN.fetch_sub(1, Ordering::Relaxed) - 1;
            if left <= 0 {
                MENUS_OPEN.store(0, Ordering::Relaxed);
                if TRAY_MENU_AT.swap(0, Ordering::Relaxed) != 0 {
                    unsafe {
                        let _ =
                            PostMessageW(Some(main_hwnd()), WM_APP_MENU_DONE, WPARAM(0), LPARAM(0));
                    }
                }
            }
        }
    }

    unsafe extern "system" fn on_foreground(
        _: HWINEVENTHOOK,
        _: u32,
        _: HWND,
        _: i32,
        _: i32,
        _: u32,
        _: u32,
    ) {
        unsafe {
            let _ = PostMessageW(Some(main_hwnd()), WM_APP_EVAL, WPARAM(0), LPARAM(0));
        }
        post_window_change();
    }

    /// Window moved, resized, minimized, shown or destroyed: re-check maximized windows.
    /// Cursor and caret events are ignored right here, and at most one check is queued.
    unsafe extern "system" fn on_window_change(
        _: HWINEVENTHOOK,
        event: u32,
        hwnd: HWND,
        id_object: i32,
        id_child: i32,
        _: u32,
        _: u32,
    ) {
        if id_object != OBJID_WINDOW.0 || id_child != 0 || hwnd.is_invalid() {
            return;
        }
        // Explorer may reset the taskbar's style when it shows it again: make it
        // invisible again right away (unless the user asked to peek at it).
        if (event == EVENT_OBJECT_SHOW || event == EVENT_OBJECT_LOCATIONCHANGE)
            && TASKBAR_HIDDEN.load(Ordering::Relaxed)
            && taskbar::is_taskbar(hwnd)
        {
            unsafe {
                let _ = PostMessageW(Some(main_hwnd()), WM_APP_TASKBAR, WPARAM(0), LPARAM(0));
            }
            return;
        }
        post_window_change();
    }

    fn post_window_change() {
        if !WINDOWS_PENDING.swap(true, Ordering::Relaxed) {
            unsafe {
                let _ = PostMessageW(Some(main_hwnd()), WM_APP_WINDOWS, WPARAM(0), LPARAM(0));
            }
        }
    }

    unsafe extern "system" fn main_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
        let shell = SHELLHOOK_MSG.load(Ordering::Relaxed) as u32;
        let tb_created = TASKBAR_CREATED_MSG.load(Ordering::Relaxed) as u32;
        match msg {
            WM_TIMER => {
                match wp.0 {
                    crate::gfx::RETIRE_TIMER => {
                        let more = with_app(|a| a.gfx.flush_retired()).unwrap_or(true);
                        if !more {
                            unsafe {
                                let _ = KillTimer(Some(hwnd), crate::gfx::RETIRE_TIMER);
                            }
                        }
                    }
                    TIMER_PASTE => {
                        unsafe {
                            let _ = KillTimer(Some(hwnd), TIMER_PASTE);
                        }
                        crate::clipboard::send_paste();
                    }
                    TIMER_OBS => {
                        unsafe {
                            let _ = KillTimer(Some(hwnd), TIMER_OBS);
                        }
                        with_app(|a| {
                            a.obs_waiting = false;
                            a.sync_obs_watch();
                        });
                    }
                    TIMER_FIT => {
                        unsafe {
                            let _ = KillTimer(Some(hwnd), TIMER_FIT);
                        }
                        with_app(|a| {
                            for h in std::mem::take(&mut a.fit_pending) {
                                let h = HWND(h as *mut _);
                                let on_bar = |m: windows::Win32::Graphics::Gdi::HMONITOR| {
                                    a.bars
                                        .iter()
                                        .any(|b| b.monitor == m && b.mode == Mode::Visible)
                                };
                                let mon = unsafe {
                                    windows::Win32::Graphics::Gdi::MonitorFromWindow(
                                        h,
                                        windows::Win32::Graphics::Gdi::MONITOR_DEFAULTTONEAREST,
                                    )
                                };
                                if on_bar(mon) && apps::fit_into_work(h).is_some() {
                                    crate::log!(
                                        "Ventana nueva movida para que no quede bajo la barra"
                                    );
                                }
                            }
                        });
                    }
                    TIMER_PREVIEW => {
                        unsafe {
                            let _ = KillTimer(Some(hwnd), TIMER_PREVIEW);
                        }
                        with_app(|a| {
                            if let Some((bar, i)) = a.preview_want.take()
                                && a.cursor_on_app(bar, i)
                            {
                                a.open_preview(bar, i);
                            }
                        });
                    }
                    TIMER_PREVIEW_CHECK => {
                        with_app(|a| {
                            let keep = a.preview.as_ref().is_some_and(|p| {
                                p.is_open()
                                    && (p.cursor_inside()
                                        || p.app.is_some_and(|(b, i)| a.cursor_on_app(b, i)))
                            });
                            if !keep {
                                a.close_preview();
                            }
                        });
                    }
                    TIMER_RECORD => {
                        with_app(|a| a.record_sample());
                    }
                    TIMER_TICK => {
                        with_app(|a| {
                            a.evaluate(true);
                            a.hide_stray_windows();
                            // A peek ends by itself once the user is done with it.
                            if a.taskbar_peek
                                && a.peek_since.elapsed() > Duration::from_secs(4)
                                && !taskbar::in_use()
                            {
                                a.toggle_taskbar_peek();
                            }
                            if a.taskbar_hidden && !a.taskbar_peek {
                                taskbar::keep_hidden();
                            }
                            if let Some(t) = &a.tray {
                                t.keep_first();
                            }
                        });
                    }
                    TIMER_RUNNING => unsafe {
                        let _ = KillTimer(Some(hwnd), TIMER_RUNNING);
                        with_app(|a| {
                            let new = apps::running_windows();
                            let changed = a.apps.iter().any(|p| {
                                a.running.get(&p.target).map(|w| w.len())
                                    != new.get(&p.target).map(|w| w.len())
                            });
                            // Forget windows that are gone.
                            let alive: std::collections::HashSet<isize> =
                                new.values().flatten().map(|h| h.0 as isize).collect();
                            a.attention.retain(|h| alive.contains(h));
                            a.running = new;
                            // An open preview follows the app's windows (one was closed...).
                            if let Some((bar, i)) = a.preview.as_ref().and_then(|p| p.app) {
                                a.open_preview(bar, i);
                            }
                            if a.sync_extras() {
                                let (p, e) = (a.pinned, a.apps.len() - a.pinned);
                                let ctx = Ctx {
                                    gfx: &a.gfx,
                                    logo: &a.logo,
                                    apps: &a.apps,
                                    running: &a.running,
                                    attention: &a.attention,
                                };
                                a.bars.iter_mut().for_each(|b| b.set_apps(p, e, &ctx));
                            } else if changed {
                                let ctx = a.ctx();
                                a.bars.iter().for_each(|b| b.draw(&ctx));
                            }
                        });
                    },
                    TIMER_REBUILD => unsafe {
                        let _ = KillTimer(Some(hwnd), TIMER_REBUILD);
                        with_app(|a| {
                            if a.too_many_rebuilds() {
                                return;
                            }
                            if a.taskbar_hidden {
                                taskbar::hide();
                            }
                            a.build();
                        });
                    },
                    TIMER_DASH => {
                        with_app(|a| a.dash_tick());
                    }
                    TIMER_NETRATE => {
                        with_app(|a| a.net_rates());
                    }
                    TIMER_NET => unsafe {
                        let _ = KillTimer(Some(hwnd), TIMER_NET);
                        with_app(|a| a.sync_network());
                    },
                    TIMER_TRAY => unsafe {
                        let _ = KillTimer(Some(hwnd), TIMER_TRAY);
                        with_app(|a| a.tray_changed());
                    },
                    TIMER_MINUTE => unsafe {
                        SetTimer(Some(hwnd), TIMER_MINUTE, pill::ms_to_next_minute(), None);
                        with_app(|a| a.minute());
                    },
                    _ => {}
                }
                LRESULT(0)
            }
            WM_APP_FULLSCREEN => {
                with_app(|a| {
                    let m = wp.0 as isize;
                    // The screenshot overlay also counts as fullscreen for Windows:
                    // ignore it so the bar does not blink.
                    if lp.0 != 0 && sensors::overlay_in_front() {
                        return;
                    }
                    // Every bar hears about it: only the monitor that really holds the
                    // full-screen window lets its bar go to sleep.
                    if lp.0 != 0 && !sensors::front_covers_monitor(m) {
                        return;
                    }
                    let changed = if lp.0 != 0 {
                        a.fullscreen.insert(m)
                    } else {
                        a.fullscreen.remove(&m)
                    };
                    if changed {
                        if lp.0 != 0 {
                            a.close_panels_except(HWND::default());
                        }
                        crate::log!(
                            "Windows avisa: {} una app a pantalla completa",
                            if lp.0 != 0 { "hay" } else { "ya no hay" }
                        );
                        a.evaluate(false);
                        if let Some(st) = a.status.clone() {
                            a.apply(&st);
                        }
                    }
                });
                LRESULT(0)
            }
            WM_APP_AUDIO => {
                with_app(|a| {
                    if wp.0 == 1 {
                        a.audio_devices_changed();
                    } else {
                        a.sync_volume();
                    }
                });
                LRESULT(0)
            }
            WM_APP_MEDIA => {
                with_app(|a| a.media_changed());
                LRESULT(0)
            }
            WM_APP_WIFI => {
                with_app(|a| a.wifi_changed());
                LRESULT(0)
            }
            WM_APP_NET => unsafe {
                // Interfaces change in bursts: look once they settle.
                SetTimer(Some(hwnd), TIMER_NET, 500, None);
                LRESULT(0)
            },
            WM_APP_TRAY => unsafe {
                // Icons often change in bursts: redraw once they settle.
                SetTimer(Some(hwnd), TIMER_TRAY, 150, None);
                LRESULT(0)
            },
            WM_APP_EVAL => {
                with_app(|a| {
                    // Another app came to the front: the tray panel is done.
                    a.close_panels_except(unsafe { GetForegroundWindow() });
                    a.evaluate(false);
                });
                LRESULT(0)
            }
            WM_APP_TASKBAR => {
                if TASKBAR_HIDDEN.load(Ordering::Relaxed) {
                    taskbar::keep_hidden();
                }
                LRESULT(0)
            }
            WM_APP_LAUNCHER => {
                use crate::winkey::Shortcut;
                match crate::winkey::decode(wp, lp) {
                    Some(Shortcut::Launcher) => {
                        with_app(|a| a.toggle_launcher(None));
                    }
                    Some(Shortcut::App(i, new)) => {
                        // Win+1…9: that app on the bar (Shift: a new window).
                        with_app(|a| {
                            a.close_preview();
                            if let Some(app) = a.apps.get(i) {
                                if new {
                                    apps::launch_new(app);
                                } else {
                                    apps::activate_or_launch(app, &a.running);
                                }
                            }
                        });
                    }
                    Some(Shortcut::Switch(k)) => {
                        with_app(|a| a.switch_key(k));
                    }
                    Some(Shortcut::Clipboard) => {
                        with_app(|a| a.toggle_clip_panel());
                    }
                    Some(Shortcut::Snip) => {
                        with_app(|a| a.start_snip());
                    }
                    None => {}
                }
                LRESULT(0)
            }
            WM_APP_NOTE => {
                with_app(|a| a.note_arrived());
                LRESULT(0)
            }
            WM_CLIPBOARDUPDATE_ => {
                with_app(|a| a.clip_copied());
                LRESULT(0)
            }
            WM_APP_OBS => {
                with_app(|a| a.obs_message(wp.0, lp.0));
                LRESULT(0)
            }
            WM_APP_SNIP => {
                with_app(|a| a.snip_done(wp.0 == 1));
                LRESULT(0)
            }
            WM_APP_OCR => {
                with_app(|a| a.ocr_message(wp.0, lp.0));
                LRESULT(0)
            }
            WM_APP_PICK_DOC => {
                if let Some(path) = crate::settings::pick_document(hwnd) {
                    with_app(|a| a.ocr_file(std::path::PathBuf::from(path)));
                }
                LRESULT(0)
            }
            WM_APP_AI => {
                with_app(|a| {
                    let result = a.ai_slot.lock().ok().and_then(|mut g| g.take());
                    if let (Some(r), Some(c)) = (result, &mut a.calendar) {
                        c.ai_result(&a.gfx, r, &a.events);
                    }
                });
                LRESULT(0)
            }
            WM_APP_INDEX => {
                with_app(|a| {
                    if let Some(l) = &mut a.launcher {
                        l.draw(&a.gfx, &a.lapps);
                    }
                });
                LRESULT(0)
            }
            WM_APP_WINDOWS => {
                WINDOWS_PENDING.store(false, Ordering::Relaxed);
                with_app(|a| a.update_maximized());
                LRESULT(0)
            }
            WM_APP_MENU_DONE => {
                with_app(|a| a.close_tray_panel());
                LRESULT(0)
            }
            WM_APP_WALLPAPER => {
                with_app(|a| a.theme_changed());
                LRESULT(0)
            }
            WM_SETTINGCHANGE => {
                if wp.0 == SPI_SETDESKWALLPAPER.0 as usize {
                    crate::wallpaper::read_async(hwnd, WM_APP_WALLPAPER);
                } else if lp.0 != 0 {
                    let area =
                        unsafe { PCWSTR(lp.0 as *const u16).to_string() }.unwrap_or_default();
                    if area == "ImmersiveColorSet" {
                        with_app(|a| a.theme_changed());
                    }
                }
                unsafe { DefWindowProcW(hwnd, msg, wp, lp) }
            }
            WM_DISPLAYCHANGE => unsafe {
                SetTimer(Some(hwnd), TIMER_REBUILD, 1000, None);
                LRESULT(0)
            },
            WM_ENDSESSION => {
                APP.with(|a| a.try_borrow_mut().map(|mut g| g.take()).ok());
                LRESULT(0)
            }
            m if m == tb_created && tb_created != 0 && tray::announced_recently() => {
                // Our own request for tray icons, not Explorer restarting.
                LRESULT(0)
            }
            m if m == tb_created && tb_created != 0 => unsafe {
                // Explorer restarted: hide its new taskbar and redo our reservations.
                SetTimer(Some(hwnd), TIMER_REBUILD, 1500, None);
                LRESULT(0)
            },
            m if m == shell && shell != 0 && wp.0 == HSHELL_GETMINRECT => {
                // Windows asks where a minimizing window should fly to: our bar's icon.
                min_rect(lp)
            }
            m if m == shell && shell != 0 => {
                // Attention: a window flashes until it is brought to the front.
                const FLASH: usize = 0x8006;
                const RUDE_ACTIVATED: usize = 0x8004;
                let target = lp.0;
                if wp.0 == HSHELL_WINDOWCREATED as usize {
                    with_app(|a| a.fit_pending.push(target));
                    unsafe { SetTimer(Some(hwnd), TIMER_FIT, 400, None) };
                }
                let changed = with_app(|a| match wp.0 {
                    FLASH => a.attention.insert(target),
                    w if w == HSHELL_WINDOWACTIVATED as usize
                        || w == RUDE_ACTIVATED
                        || w == HSHELL_WINDOWDESTROYED as usize =>
                    {
                        a.attention.remove(&target)
                    }
                    _ => false,
                })
                .unwrap_or(false);
                if changed {
                    with_app(|a| {
                        let ctx = a.ctx();
                        a.bars.iter().for_each(|b| b.draw(&ctx));
                    });
                }
                unsafe { SetTimer(Some(hwnd), TIMER_RUNNING, 300, None) };
                LRESULT(0)
            }
            _ => unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
        }
    }

    unsafe extern "system" fn bar_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
        match msg {
            WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
            WM_LBUTTONDOWN => {
                // A pinned app may be dragged to a new place.
                let (x, y) = lparam_point(lp.0);
                let held = with_app(|a| {
                    let i = a.bar_index(hwnd).and_then(|b| a.bars[b].app_at(x, y))?;
                    (i < a.pinned).then(|| a.drag = Some((hwnd, i, (x, y), false)))
                })
                .flatten();
                if held.is_some() {
                    unsafe {
                        windows::Win32::UI::Input::KeyboardAndMouse::SetCapture(hwnd);
                    }
                }
                LRESULT(0)
            }
            WM_MOUSEMOVE if with_app(|a| a.drag.is_some()).unwrap_or(false) => {
                let (x, y) = lparam_point(lp.0);
                with_app(|a| a.drag_to(hwnd, x, y));
                LRESULT(0)
            }
            WM_MOUSEMOVE => {
                let (x, y) = lparam_point(lp.0);
                with_app(|a| {
                    a.on_bar(hwnd, |b, c| b.mouse_move(x, y, c));
                    let idx = a.bar_index(hwnd).and_then(|i| a.bars[i].app_at(x, y));
                    a.preview_hover(hwnd, idx);
                });
                LRESULT(0)
            }
            WM_MOUSELEAVE => {
                with_app(|a| a.on_bar(hwnd, |b, c| b.mouse_leave(c)));
                LRESULT(0)
            }
            WM_TIMER => {
                match wp.0 {
                    bar::TIMER_ANIM => with_app(|a| a.on_bar(hwnd, |b, c| b.anim_step(c))),
                    bar::TIMER_COLLAPSE => with_app(|a| a.on_bar(hwnd, |b, c| b.collapse(c))),
                    _ => None,
                };
                LRESULT(0)
            }
            WM_MBUTTONUP => {
                // Middle click on an app: one more window.
                let (x, y) = lparam_point(lp.0);
                with_app(|a| {
                    a.close_preview();
                    if let Some(app) = a
                        .bar_index(hwnd)
                        .and_then(|b| a.bars[b].app_at(x, y))
                        .and_then(|i| a.apps.get(i))
                    {
                        apps::launch_new(app);
                    }
                });
                LRESULT(0)
            }
            WM_LBUTTONUP | WM_RBUTTONUP => {
                let (x, y) = lparam_point(lp.0);
                with_app(|a| a.close_preview());
                if msg == WM_LBUTTONUP {
                    let drag = with_app(|a| a.drag.take()).flatten();
                    if drag.is_some() {
                        unsafe {
                            let _ = windows::Win32::UI::Input::KeyboardAndMouse::ReleaseCapture();
                        }
                    }
                    if let Some((_, _, _, true)) = drag {
                        // Dropped after moving: keep the new order, no click.
                        with_app(|a| a.set_pins(a.pins.clone()));
                        return LRESULT(0);
                    }
                }
                if msg == WM_LBUTTONUP && (wp.0 & 0x0004) != 0 {
                    // Shift+click on an app: one more window, like Windows.
                    let launched = with_app(|a| {
                        let app = a
                            .bar_index(hwnd)
                            .and_then(|b| a.bars[b].app_at(x, y))
                            .and_then(|i| a.apps.get(i))?;
                        apps::launch_new(app);
                        Some(())
                    })
                    .flatten();
                    if launched.is_some() {
                        return LRESULT(0);
                    }
                }
                if msg == WM_RBUTTONUP {
                    // Right click on an app: pin or unpin it.
                    let hit = with_app(|a| {
                        let i = a.bar_index(hwnd).and_then(|b| a.bars[b].app_at(x, y))?;
                        let target = a.apps.get(i)?.target.clone();
                        let wins = a.running.get(&target).cloned().unwrap_or_default();
                        Some((i, i < a.pinned, target, wins, a.app_aumid(i)))
                    })
                    .flatten();
                    if let Some((i, pinned, target, wins, aumid)) = hit {
                        let recent = aumid
                            .map(|id| crate::jumplist::recent(&id, 8))
                            .unwrap_or_default();
                        match app_menu(main_hwnd(), pinned, &recent, wins.len()) {
                            AppMenu::Pin => {
                                with_app(|a| {
                                    if pinned {
                                        a.unpin(i);
                                    } else if !target.is_empty() {
                                        a.pin(Pin::Path(target));
                                    }
                                });
                            }
                            AppMenu::New => {
                                with_app(|a| {
                                    if let Some(app) = a.apps.get(i) {
                                        apps::launch_new(app);
                                    }
                                });
                            }
                            AppMenu::Close => {
                                for w in wins {
                                    unsafe {
                                        let _ =
                                            PostMessageW(Some(w), WM_CLOSE, WPARAM(0), LPARAM(0));
                                    }
                                }
                            }
                            AppMenu::Recent(k) => {
                                if let Some(r) = recent.get(k) {
                                    crate::jumplist::open(r);
                                }
                            }
                            AppMenu::Nothing => {}
                        }
                        return LRESULT(0);
                    }
                }
                let res = with_app(|a| (a.on_bar(hwnd, |b, c| b.click(x, y, c)), a.taskbar_hidden));
                if !matches!(res, Some((Some(Click::Menu(..)), _))) {
                    // Any other click on the bar means "somewhere else" for the launcher.
                    with_app(|a| {
                        if let Some(l) = &mut a.launcher {
                            l.hide(&a.gfx);
                        }
                    });
                }
                if let Some((Some(Click::Clock(left, bottom)), _)) = res {
                    let scale =
                        with_app(|a| a.bar_index(hwnd).map(|i| monitor_scale(a.bars[i].monitor)))
                            .flatten()
                            .unwrap_or(1.0);
                    with_app(|a| a.toggle_calendar(left, bottom, scale));
                    return LRESULT(0);
                }
                if let Some((Some(Click::Island), _)) = res {
                    // The docked island's space on the bar: one click opens its
                    // panel, the next one closes it.
                    with_app(|a| {
                        if a.island.as_ref().is_some_and(|i| i.docked) {
                            a.open_from_island(false);
                        }
                    });
                    return LRESULT(0);
                }
                if let Some((Some(Click::Bell), _)) = res {
                    with_app(|a| {
                        a.close_calendar();
                        a.close_dash();
                    });
                    open_uri(w!("ms-actioncenter:"));
                    return LRESULT(0);
                }
                if let Some((Some(Click::Net(left, bottom)), _)) = res {
                    let scale =
                        with_app(|a| a.bar_index(hwnd).map(|i| monitor_scale(a.bars[i].monitor)))
                            .flatten()
                            .unwrap_or(1.0);
                    with_app(|a| a.toggle_net_panel(left, bottom, scale));
                    return LRESULT(0);
                }
                if let Some((Some(Click::Volume(left, bottom)), _)) = res {
                    let scale =
                        with_app(|a| a.bar_index(hwnd).map(|i| monitor_scale(a.bars[i].monitor)))
                            .flatten()
                            .unwrap_or(1.0);
                    with_app(|a| a.toggle_audio_panel(left, bottom, scale));
                    return LRESULT(0);
                }
                if let Some((Some(Click::Tray(left, bottom)), _)) = res {
                    let scale =
                        with_app(|a| a.bar_index(hwnd).map(|i| monitor_scale(a.bars[i].monitor)))
                            .flatten()
                            .unwrap_or(1.0);
                    with_app(|a| a.toggle_tray_panel(Anchor::Beside { left, bottom }, scale));
                    return LRESULT(0);
                }
                if let Some((Some(Click::Menu(sx, sy)), tb)) = res {
                    // Left click on the SharkCustom button: launcher. Right click: menu.
                    if msg == WM_LBUTTONUP {
                        with_app(|a| a.toggle_launcher(Some((sx, sy))));
                    } else {
                        let cmd = show_menu(hwnd, sx, sy, tb);
                        if cmd != 0 {
                            with_app(|a| a.command(cmd));
                        }
                    }
                }
                LRESULT(0)
            }
            WM_MOUSEWHEEL => {
                let mut pt = POINT {
                    x: (lp.0 & 0xFFFF) as i16 as i32,
                    y: ((lp.0 >> 16) & 0xFFFF) as i16 as i32,
                };
                unsafe {
                    let _ = windows::Win32::Graphics::Gdi::ScreenToClient(hwnd, &mut pt);
                }
                let delta = ((wp.0 >> 16) & 0xFFFF) as i16;
                with_app(|a| {
                    let on = a
                        .bar_index(hwnd)
                        .is_some_and(|i| a.bars[i].volume_at(pt.x, pt.y));
                    if let (true, Some(au)) = (on, &a.audio) {
                        au.step(if delta > 0 { 2 } else { -2 });
                    }
                });
                LRESULT(0)
            }
            WM_DPICHANGED => {
                // Windows sends this whenever we place a bar on a monitor with another
                // scale. Only rebuild when the scale really differs from the one the bar
                // was laid out for (the user changed it); otherwise building would trigger
                // itself forever.
                let new_dpi = (wp.0 & 0xFFFF) as u32;
                let built = with_app(|a| a.bar_index(hwnd).map(|i| a.bars[i].dpi())).flatten();
                if built.is_some_and(|d| d != new_dpi) {
                    unsafe { SetTimer(Some(main_hwnd()), TIMER_REBUILD, 500, None) };
                }
                LRESULT(0)
            }
            _ => unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
        }
    }

    unsafe extern "system" fn launcher_proc(
        hwnd: HWND,
        msg: u32,
        wp: WPARAM,
        lp: LPARAM,
    ) -> LRESULT {
        match msg {
            WM_ACTIVATE => {
                if (wp.0 & 0xFFFF) as u32 == WA_INACTIVE {
                    with_app(|a| {
                        if let Some(l) = &mut a.launcher {
                            l.hide(&a.gfx);
                        }
                    });
                }
                LRESULT(0)
            }
            WM_CLOSE => {
                with_app(|a| {
                    if let Some(l) = &mut a.launcher {
                        l.hide(&a.gfx);
                    }
                });
                LRESULT(0)
            }
            WM_CHAR => {
                with_app(|a| {
                    if let Some(l) = &mut a.launcher {
                        l.on_char(wp.0 as u32, &a.gfx, &a.lapps);
                    }
                });
                LRESULT(0)
            }
            WM_KEYDOWN => {
                let act = with_app(|a| {
                    a.launcher
                        .as_mut()
                        .and_then(|l| l.on_key(wp.0 as u16, &a.gfx, &a.lapps))
                })
                .flatten();
                if let Some(act) = act {
                    launcher_do(act);
                }
                LRESULT(0)
            }
            WM_MOUSEMOVE => {
                let (x, y) = lparam_point(lp.0);
                with_app(|a| {
                    if let Some(l) = &mut a.launcher {
                        l.mouse_move(x, y, &a.gfx, &a.lapps);
                    }
                });
                LRESULT(0)
            }
            WM_RBUTTONUP => {
                let (x, y) = lparam_point(lp.0);
                drawer_right_click(hwnd, x, y);
                LRESULT(0)
            }
            WM_LBUTTONDOWN => {
                let (x, y) = lparam_point(lp.0);
                with_app(|a| {
                    if let Some(l) = &mut a.launcher {
                        l.press(x, y);
                    }
                });
                LRESULT(0)
            }
            WM_MOUSEWHEEL => {
                let delta = ((wp.0 >> 16) & 0xFFFF) as u16 as i16 as i32;
                with_app(|a| {
                    if let Some(l) = &mut a.launcher {
                        l.wheel(delta, &a.gfx, &a.lapps);
                    }
                });
                LRESULT(0)
            }
            WM_LBUTTONUP => {
                let (x, y) = lparam_point(lp.0);
                let act = with_app(|a| {
                    a.launcher
                        .as_mut()
                        .and_then(|l| l.click(x, y, &a.gfx, &a.lapps))
                })
                .flatten();
                if let Some(act) = act {
                    launcher_do(act);
                }
                LRESULT(0)
            }
            _ => unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
        }
    }

    unsafe extern "system" fn switcher_proc(
        hwnd: HWND,
        msg: u32,
        wp: WPARAM,
        lp: LPARAM,
    ) -> LRESULT {
        match msg {
            WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
            WM_TIMER if wp.0 == crate::switcher::TIMER_SHOW => {
                with_app(|a| {
                    if let Some(s) = &mut a.switcher {
                        s.show(&a.gfx);
                    }
                });
                LRESULT(0)
            }
            WM_MOUSEMOVE => {
                let (x, y) = lparam_point(lp.0);
                with_app(|a| {
                    if let Some(s) = &mut a.switcher {
                        s.hover(&a.gfx, x, y);
                    }
                });
                LRESULT(0)
            }
            WM_LBUTTONUP => {
                let (x, y) = lparam_point(lp.0);
                with_app(|a| {
                    if let Some(act) = a.switcher.as_ref().and_then(|s| s.act_at(x, y)) {
                        a.switcher_act(act);
                    }
                });
                LRESULT(0)
            }
            _ => unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
        }
    }

    unsafe extern "system" fn clip_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
        match msg {
            WM_ACTIVATE => {
                if (wp.0 & 0xFFFF) as u32 == WA_INACTIVE {
                    with_app(|a| a.hide_clip_panel());
                }
                LRESULT(0)
            }
            WM_KEYDOWN => {
                let vk = wp.0 as u16;
                let k = with_app(|a| a.with_clip_panel(|p, g, v| p.on_key(vk, g, v))).flatten();
                if let Some(k) = k {
                    with_app(|a| a.clip_key(k));
                }
                LRESULT(0)
            }
            WM_CHAR => {
                let c = wp.0 as u32;
                with_app(|a| a.with_clip_panel(|p, g, v| p.on_char(c, g, v)));
                LRESULT(0)
            }
            WM_MOUSEWHEEL => {
                let delta = ((wp.0 >> 16) & 0xFFFF) as i16 as i32;
                with_app(|a| a.with_clip_panel(|p, g, v| p.wheel(delta, g, v)));
                LRESULT(0)
            }
            WM_MOUSEMOVE => {
                let (x, y) = lparam_point(lp.0);
                with_app(|a| a.with_clip_panel(|p, g, v| p.hover(x, y, g, v)));
                LRESULT(0)
            }
            WM_LBUTTONUP => {
                let (x, y) = lparam_point(lp.0);
                let act = with_app(|a| a.with_clip_panel(|p, g, v| p.click(x, y, g, v)))
                    .flatten()
                    .flatten();
                if let Some(act) = act {
                    with_app(|a| a.clip_act(act));
                }
                LRESULT(0)
            }
            WM_DROPFILES => {
                // A PDF or a picture dropped on the panel: read its text.
                use windows::Win32::UI::Shell::{DragFinish, DragQueryFileW, HDROP};
                let drop = HDROP(wp.0 as *mut _);
                let mut buf = [0u16; 1024];
                let n = unsafe { DragQueryFileW(drop, 0, Some(&mut buf)) } as usize;
                unsafe { DragFinish(drop) };
                if n > 0 {
                    let path = std::path::PathBuf::from(String::from_utf16_lossy(&buf[..n]));
                    with_app(|a| {
                        a.hide_clip_panel();
                        a.ocr_file(path);
                    });
                }
                LRESULT(0)
            }
            _ => unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
        }
    }

    unsafe extern "system" fn card_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
        match msg {
            WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
            WM_TIMER if wp.0 == crate::snip::TIMER_CLOSE => {
                with_app(|a| {
                    if let Some(c) = &mut a.card {
                        c.hide(&a.gfx);
                    }
                });
                LRESULT(0)
            }
            WM_MOUSEMOVE => {
                let (x, y) = lparam_point(lp.0);
                with_app(|a| {
                    if let Some(c) = &mut a.card {
                        c.touch();
                        c.hover(&a.gfx, x, y);
                    }
                });
                LRESULT(0)
            }
            WM_LBUTTONUP => {
                let (x, y) = lparam_point(lp.0);
                with_app(|a| {
                    if let Some(act) = a.card.as_ref().and_then(|c| c.act_at(x, y)) {
                        a.card_act(act);
                    }
                });
                LRESULT(0)
            }
            _ => unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
        }
    }

    unsafe extern "system" fn preview_proc(
        hwnd: HWND,
        msg: u32,
        wp: WPARAM,
        lp: LPARAM,
    ) -> LRESULT {
        match msg {
            WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
            WM_TIMER if wp.0 == crate::previewpanel::TIMER_THUMBS => {
                with_app(|a| {
                    if let Some(p) = &mut a.preview {
                        p.show_thumbs();
                    }
                });
                LRESULT(0)
            }
            WM_MOUSEMOVE => {
                let (x, y) = lparam_point(lp.0);
                with_app(|a| {
                    if let Some(p) = &mut a.preview {
                        p.hover(&a.gfx, x, y);
                    }
                });
                LRESULT(0)
            }
            WM_LBUTTONUP | WM_MBUTTONUP => {
                let (x, y) = lparam_point(lp.0);
                let act = with_app(|a| a.preview.as_ref().and_then(|p| p.act_at(x, y))).flatten();
                if let Some(act) = act {
                    use crate::previewpanel::Act;
                    // Middle click on a window closes it, as in Windows.
                    let act = match (msg, act) {
                        (WM_MBUTTONUP, Act::Activate(h)) => Act::Close(h),
                        (_, a) => a,
                    };
                    if matches!(act, Act::Activate(_)) {
                        with_app(|a| a.close_preview());
                    }
                    crate::previewpanel::run(act);
                }
                LRESULT(0)
            }
            _ => unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
        }
    }

    unsafe extern "system" fn pill_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
        match msg {
            WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
            WM_LBUTTONUP | WM_RBUTTONUP => {
                let x = (lp.0 & 0xFFFF) as i16 as i32;
                let icon = with_app(|a| a.pill.as_ref().and_then(|p| p.icon_at(x))).flatten();
                match (icon, msg == WM_RBUTTONUP) {
                    (Some(Some(k)), false) => tray::press(k, tray::Press::Open),
                    (Some(Some(k)), true) => tray::press(k, tray::Press::Menu),
                    (Some(None), _) => {
                        let mut wr = RECT::default();
                        unsafe {
                            let _ = GetWindowRect(hwnd, &mut wr);
                        }
                        let scale = monitor_scale(unsafe {
                            windows::Win32::Graphics::Gdi::MonitorFromWindow(
                                hwnd,
                                windows::Win32::Graphics::Gdi::MONITOR_DEFAULTTONEAREST,
                            )
                        });
                        let anchor = Anchor::Below {
                            right: wr.right - (16.0 * scale) as i32,
                            top: wr.bottom + (6.0 * scale) as i32,
                        };
                        with_app(|a| a.toggle_tray_panel(anchor, scale));
                    }
                    (None, false) => {
                        with_app(|a| a.toggle_taskbar_peek());
                    }
                    (None, true) => {}
                }
                LRESULT(0)
            }
            _ => unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
        }
    }

    fn create_panel_window(class: PCWSTR) -> Option<HWND> {
        unsafe {
            let hinst = GetModuleHandleW(None).ok()?;
            CreateWindowExW(
                WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOREDIRECTIONBITMAP,
                class,
                w!("SharkCustom bandeja"),
                WS_POPUP,
                0,
                0,
                10,
                10,
                None,
                None,
                Some(hinst.into()),
                None,
            )
            .ok()
        }
    }

    unsafe extern "system" fn panel_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
        let close = || {
            with_app(|a| a.close_tray_panel());
        };
        match msg {
            WM_ACTIVATE => {
                if (wp.0 & 0xFFFF) as u32 == WA_INACTIVE && !tray_menu_guard() {
                    close();
                }
                LRESULT(0)
            }
            WM_KEYDOWN if wp.0 == 0x1B => {
                close();
                LRESULT(0)
            }
            WM_MOUSEMOVE => {
                let (x, y) = lparam_point(lp.0);
                with_app(|a| {
                    if let Some(t) = &mut a.panel {
                        t.hover(&a.gfx, x, y);
                    }
                });
                LRESULT(0)
            }
            WM_LBUTTONUP | WM_RBUTTONUP => {
                let (x, y) = lparam_point(lp.0);
                let icon = with_app(|a| a.panel.as_ref().and_then(|t| t.icon_at(x, y))).flatten();
                if let Some(k) = icon {
                    let how = if msg == WM_RBUTTONUP {
                        tray::Press::Menu
                    } else {
                        tray::Press::Open
                    };
                    if how == tray::Press::Menu {
                        // The app shows its menu now: stay open until it is done
                        // (see `on_menu`), so the menu isn't left floating alone.
                        TRAY_MENU_AT.store(unsafe { GetTickCount64() }, Ordering::Relaxed);
                        tray::press(k, how);
                    } else {
                        tray::press(k, how);
                        close();
                    }
                }
                LRESULT(0)
            }
            _ => unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
        }
    }

    unsafe extern "system" fn audio_panel_proc(
        hwnd: HWND,
        msg: u32,
        wp: WPARAM,
        lp: LPARAM,
    ) -> LRESULT {
        match msg {
            WM_ACTIVATE => {
                if (wp.0 & 0xFFFF) as u32 == WA_INACTIVE {
                    with_app(|a| a.close_audio_panel());
                }
                LRESULT(0)
            }
            WM_KEYDOWN if wp.0 == 0x1B => {
                with_app(|a| a.close_audio_panel());
                LRESULT(0)
            }
            WM_LBUTTONDOWN => {
                let (x, y) = lparam_point(lp.0);
                with_app(|a| {
                    let Some(p) = &mut a.apanel else { return };
                    if p.act_at(x, y) == Some(AudioAct::Slider) {
                        p.dragging = true;
                        unsafe { windows::Win32::UI::Input::KeyboardAndMouse::SetCapture(hwnd) };
                        if let Some(au) = &a.audio {
                            au.set_volume(p.volume_at(x));
                        }
                    }
                });
                LRESULT(0)
            }
            WM_MOUSEMOVE => {
                let (x, y) = lparam_point(lp.0);
                with_app(|a| {
                    let Some(p) = &mut a.apanel else { return };
                    if p.dragging {
                        if let Some(au) = &a.audio {
                            au.set_volume(p.volume_at(x));
                        }
                    } else {
                        p.hover(&a.gfx, x, y);
                    }
                });
                LRESULT(0)
            }
            WM_LBUTTONUP => {
                let (x, y) = lparam_point(lp.0);
                let act = with_app(|a| {
                    let p = a.apanel.as_mut()?;
                    if p.dragging {
                        p.dragging = false;
                        unsafe {
                            let _ = windows::Win32::UI::Input::KeyboardAndMouse::ReleaseCapture();
                        }
                        return None;
                    }
                    p.act_at(x, y)
                })
                .flatten();
                if let Some(act) = act {
                    with_app(|a| {
                        let (Some(au), Some(p)) = (&a.audio, &mut a.apanel) else {
                            return;
                        };
                        match &act {
                            AudioAct::Mute => au.toggle_mute(),
                            AudioAct::Output(id) | AudioAct::Input(id) => {
                                au.set_default(id);
                                p.collapse(&a.gfx);
                            }
                            AudioAct::Mic => au.toggle_mic(),
                            AudioAct::Expand(section) => p.expand(&a.gfx, *section),
                            AudioAct::ShowHidden => p.toggle_show_hidden(&a.gfx),
                            AudioAct::Slider => {}
                        }
                        if matches!(act, AudioAct::Mic) {
                            a.refresh_audio_panel();
                        }
                    });
                }
                LRESULT(0)
            }
            WM_RBUTTONUP => {
                // Right click on a device: hide it from the list (or show it again).
                let (x, y) = lparam_point(lp.0);
                with_app(|a| {
                    let Some(p) = &mut a.apanel else { return };
                    if let Some(AudioAct::Output(id) | AudioAct::Input(id)) = p.act_at(x, y) {
                        p.toggle_hidden(&a.gfx, &id);
                    }
                });
                LRESULT(0)
            }
            WM_MOUSEWHEEL => {
                // Over an open list it scrolls; anywhere else it changes the volume.
                let down = ((wp.0 >> 16) & 0xFFFF) as i16 <= 0;
                let mut pt = POINT {
                    x: (lp.0 & 0xFFFF) as i16 as i32,
                    y: ((lp.0 >> 16) & 0xFFFF) as i16 as i32,
                };
                unsafe {
                    let _ = windows::Win32::Graphics::Gdi::ScreenToClient(hwnd, &mut pt);
                }
                with_app(|a| {
                    let scrolled = a
                        .apanel
                        .as_mut()
                        .is_some_and(|p| !p.over_volume(pt.y) && p.scroll_list(&a.gfx, down));
                    if !scrolled && let Some(au) = &a.audio {
                        au.step(if down { -2 } else { 2 });
                    }
                });
                LRESULT(0)
            }
            _ => unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
        }
    }

    const HSHELL_GETMINRECT: usize = 5;
    static MINRECT_LOGGED: AtomicBool = AtomicBool::new(false);

    /// Answers HSHELL_GETMINRECT. `lp` points to { HWND, rect }; depending on the
    /// Windows build the rect is a RECT or four 16-bit values (RECTS), so we look at
    /// what Windows put there to tell which one it is.
    fn min_rect(lp: LPARAM) -> LRESULT {
        #[repr(C)]
        struct Info {
            hwnd: HWND,
            rc: RECT,
        }
        if lp.0 == 0 {
            return LRESULT(0);
        }
        let info = unsafe { &mut *(lp.0 as *mut Info) };
        let target = info.hwnd;
        let Some(key) = apps::window_key(target) else {
            return LRESULT(0);
        };
        let rect = with_app(|a| {
            let i = a.apps.iter().position(|p| p.target == key)?;
            let m = unsafe {
                windows::Win32::Graphics::Gdi::MonitorFromWindow(
                    target,
                    windows::Win32::Graphics::Gdi::MONITOR_DEFAULTTONEAREST,
                )
            };
            let mut bars: Vec<&Bar> = a.bars.iter().collect();
            // The bar on the window's own monitor first, then the main one.
            bars.sort_by_key(|b| (b.monitor != m, !b.primary));
            bars.iter().find_map(|b| b.app_screen_rect(i))
        })
        .flatten();
        let Some(r) = rect else {
            return LRESULT(0);
        };
        // Read the rect both ways: as RECTS, the four 16-bit values sit in the first
        // 8 bytes, so `left` packs left/top and `top` packs right/bottom.
        let raw = info.rc;
        let as_rects = |v: i32| ((v & 0xFFFF) as i16 as i32, (v >> 16) as i16 as i32);
        let (sl, st) = as_rects(raw.left);
        let (sr, sb) = as_rects(raw.top);
        let plausible_rect = raw.right >= raw.left
            && raw.bottom >= raw.top
            && raw.right - raw.left < 4000
            && raw.bottom - raw.top < 4000;
        let looks_short = raw.right == 0 && raw.bottom == 0 && (raw.left != 0 || raw.top != 0);
        if !MINRECT_LOGGED.swap(true, Ordering::Relaxed) {
            crate::log!(
                "Minimizar: Windows pregunta el destino ({},{},{},{} / cortos {},{},{},{})",
                raw.left,
                raw.top,
                raw.right,
                raw.bottom,
                sl,
                st,
                sr,
                sb
            );
        }
        if looks_short || !plausible_rect {
            let pack = |lo: i32, hi: i32| (lo & 0xFFFF) | ((hi & 0xFFFF) << 16);
            info.rc.left = pack(r.left, r.top);
            info.rc.top = pack(r.right, r.bottom);
        } else {
            info.rc = r;
        }
        LRESULT(1)
    }

    fn events_path() -> std::path::PathBuf {
        config::data_dir().join("eventos.toml")
    }

    fn load_events() -> crate::events::Events {
        let text = std::fs::read_to_string(events_path()).unwrap_or_default();
        let ev = crate::events::Events::from_toml(&text);
        if !ev.list.is_empty() {
            crate::log!("Calendario: {} eventos", ev.list.len());
        }
        ev
    }

    /// Local time now, in minutes since 1970-01-01 (as events count it).
    /// Seconds since 1970 (UTC), for the clipboard history.
    fn unix_now() -> i64 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0)
    }

    /// Folder with the clipboard history and its pictures.
    fn clip_dir() -> std::path::PathBuf {
        config::data_dir().join("portapapeles")
    }

    fn load_clip() -> crate::cliphist::History {
        std::fs::read_to_string(clip_dir().join("portapapeles.json"))
            .map(|t| crate::cliphist::History::from_json(&t))
            .unwrap_or_default()
    }

    fn now_abs() -> i64 {
        let t = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
        crate::events::days_from_civil((t.wYear as i32, t.wMonth as u32, t.wDay as u32)) * 1440
            + t.wHour as i64 * 60
            + t.wMinute as i64
    }

    /// Puts text on the clipboard.
    fn copy_text(text: &str) -> bool {
        use windows::Win32::System::DataExchange::*;
        use windows::Win32::System::Memory::*;
        let wide: Vec<u16> = text.encode_utf16().chain([0]).collect();
        unsafe {
            if OpenClipboard(Some(main_hwnd())).is_err() {
                return false;
            }
            let _ = EmptyClipboard();
            let ok = (|| -> Option<()> {
                let mem = GlobalAlloc(GMEM_MOVEABLE, wide.len() * 2).ok()?;
                let ptr = GlobalLock(mem) as *mut u16;
                if ptr.is_null() {
                    return None;
                }
                std::ptr::copy_nonoverlapping(wide.as_ptr(), ptr, wide.len());
                let _ = GlobalUnlock(mem);
                // CF_UNICODETEXT
                SetClipboardData(13, Some(HANDLE(mem.0))).ok()?;
                Some(())
            })()
            .is_some();
            let _ = CloseClipboard();
            ok
        }
    }

    fn open_uri(uri: PCWSTR) {
        unsafe {
            ShellExecuteW(None, w!("open"), uri, None, None, SW_SHOWNORMAL);
        }
    }

    unsafe extern "system" fn net_panel_proc(
        hwnd: HWND,
        msg: u32,
        wp: WPARAM,
        lp: LPARAM,
    ) -> LRESULT {
        // Connects with the typed password (Enter or the button).
        let connect_typed = || {
            with_app(|a| {
                let Some(p) = &mut a.npanel else { return };
                if let (Some((net, pw)), Some(w)) = (p.take_password(&a.gfx), &a.wifi)
                    && !w.connect(&net, Some(&pw))
                {
                    crate::log!("No pude conectar a la red Wi-Fi «{}»", net.ssid);
                    p.connecting = None;
                }
            });
        };
        match msg {
            WM_ACTIVATE => {
                if (wp.0 & 0xFFFF) as u32 == WA_INACTIVE {
                    with_app(|a| a.close_net_panel());
                }
                LRESULT(0)
            }
            WM_KEYDOWN if wp.0 == 0x1B => {
                with_app(|a| a.close_net_panel());
                LRESULT(0)
            }
            WM_CHAR => {
                if wp.0 == 13 {
                    connect_typed();
                } else {
                    with_app(|a| {
                        if let Some(p) = &mut a.npanel {
                            p.on_char(&a.gfx, wp.0 as u32);
                        }
                    });
                }
                LRESULT(0)
            }
            WM_MOUSEMOVE => {
                let (x, y) = lparam_point(lp.0);
                with_app(|a| {
                    if let Some(p) = &mut a.npanel {
                        p.hover(&a.gfx, x, y);
                    }
                });
                LRESULT(0)
            }
            WM_MOUSEWHEEL => {
                let down = ((wp.0 >> 16) & 0xFFFF) as i16 <= 0;
                with_app(|a| {
                    if let Some(p) = &mut a.npanel {
                        p.scroll_list(&a.gfx, down);
                    }
                });
                LRESULT(0)
            }
            WM_LBUTTONUP => {
                let (x, y) = lparam_point(lp.0);
                let act = with_app(|a| a.npanel.as_ref().and_then(|p| p.act_at(x, y))).flatten();
                match act {
                    Some(NetAct::Settings) => {
                        with_app(|a| a.close_net_panel());
                        open_uri(w!("ms-settings:network"));
                    }
                    Some(NetAct::CopyIp) => {
                        with_app(|a| {
                            let Some(p) = &mut a.npanel else { return };
                            if let Some(ip) = p.info().ip.clone()
                                && copy_text(&ip)
                            {
                                p.mark_copied(&a.gfx);
                            }
                        });
                    }
                    Some(NetAct::Network(i)) => {
                        let windows_ui = with_app(|a| {
                            let (Some(p), Some(w)) = (&mut a.npanel, &a.wifi) else {
                                return false;
                            };
                            let Some(net) = p.network(i).cloned() else {
                                return false;
                            };
                            if net.connected {
                                return false;
                            }
                            if net.profile.is_some() || !net.secure {
                                if w.connect(&net, None) {
                                    p.mark_connecting(&a.gfx, &net.ssid);
                                }
                                false
                            } else if net.wpa3 {
                                // New WPA3 networks: Windows' own panel handles them.
                                true
                            } else {
                                p.ask(&a.gfx, i);
                                false
                            }
                        })
                        .unwrap_or(false);
                        if windows_ui {
                            with_app(|a| a.close_net_panel());
                            open_uri(w!("ms-availablenetworks:"));
                        }
                    }
                    Some(NetAct::Connect) => connect_typed(),
                    _ => {}
                }
                LRESULT(0)
            }
            _ => unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
        }
    }
    unsafe extern "system" fn calendar_proc(
        hwnd: HWND,
        msg: u32,
        wp: WPARAM,
        lp: LPARAM,
    ) -> LRESULT {
        use windows::Win32::UI::Input::KeyboardAndMouse::{
            TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent,
        };
        match msg {
            WM_ACTIVATE => {
                if (wp.0 & 0xFFFF) as u32 == WA_INACTIVE {
                    with_app(|a| a.close_calendar());
                }
                LRESULT(0)
            }
            WM_KEYDOWN => {
                let out = with_app(|a| {
                    a.calendar
                        .as_mut()
                        .map(|c| c.on_key(&a.gfx, wp.0 as u16, &mut a.events))
                })
                .flatten();
                if let Some(out) = out {
                    with_app(|a| a.calendar_outcome(out));
                }
                LRESULT(0)
            }
            WM_CHAR => {
                with_app(|a| {
                    if let Some(c) = &mut a.calendar {
                        c.on_char(&a.gfx, wp.0 as u32, &a.events);
                    }
                });
                LRESULT(0)
            }
            WM_MOUSEMOVE => {
                let (x, y) = lparam_point(lp.0);
                let mut t = TRACKMOUSEEVENT {
                    cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE,
                    hwndTrack: hwnd,
                    dwHoverTime: 0,
                };
                unsafe {
                    let _ = TrackMouseEvent(&mut t);
                }
                with_app(|a| {
                    if let Some(c) = &mut a.calendar {
                        c.hover(&a.gfx, x, y, &a.events);
                    }
                });
                LRESULT(0)
            }
            WM_MOUSELEAVE => {
                with_app(|a| {
                    if let Some(c) = &mut a.calendar {
                        c.hover(&a.gfx, -1, -1, &a.events);
                    }
                });
                LRESULT(0)
            }
            WM_MOUSEWHEEL => {
                let delta = ((wp.0 >> 16) & 0xffff) as i16 as i32;
                // The wheel comes with screen coordinates.
                let (sx, sy) = lparam_point(lp.0);
                let mut pt = POINT { x: sx, y: sy };
                unsafe {
                    let _ = windows::Win32::Graphics::Gdi::ScreenToClient(hwnd, &mut pt);
                }
                with_app(|a| {
                    if let Some(c) = &mut a.calendar {
                        c.wheel(&a.gfx, pt.x, pt.y, delta, &mut a.events);
                    }
                });
                LRESULT(0)
            }
            WM_LBUTTONUP => {
                let (x, y) = lparam_point(lp.0);
                let out = with_app(|a| {
                    let c = a.calendar.as_mut()?;
                    let act = c.act_at(x, y)?;
                    Some(c.act(&a.gfx, act, &mut a.events))
                })
                .flatten();
                if let Some(out) = out {
                    with_app(|a| a.calendar_outcome(out));
                }
                LRESULT(0)
            }
            _ => unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
        }
    }

    unsafe extern "system" fn dash_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
        match msg {
            WM_ACTIVATE => {
                if (wp.0 & 0xFFFF) as u32 == WA_INACTIVE {
                    with_app(|a| a.close_dash());
                }
                LRESULT(0)
            }
            WM_KEYDOWN if wp.0 == 0x1B => {
                with_app(|a| a.close_dash());
                LRESULT(0)
            }
            WM_MOUSEACTIVATE => {
                // Opened by the mouse from the island: never steal the focus.
                let hover =
                    with_app(|a| a.dash.as_ref().is_some_and(|d| d.hover_mode)).unwrap_or(false);
                if hover {
                    LRESULT(MA_NOACTIVATE as isize)
                } else {
                    unsafe { DefWindowProcW(hwnd, msg, wp, lp) }
                }
            }
            WM_TIMER if wp.0 == crate::dashpanel::REVEAL_TIMER => {
                with_app(|a| {
                    if let Some(d) = &mut a.dash {
                        d.reveal_step(&a.gfx);
                    }
                });
                LRESULT(0)
            }
            WM_TIMER if wp.0 == crate::dashpanel::HOVER_TIMER => {
                with_app(|a| {
                    if a.dash
                        .as_ref()
                        .is_some_and(|d| d.hover_mode && d.is_open() && !d.cursor_inside())
                    {
                        a.close_dash();
                    }
                });
                LRESULT(0)
            }
            WM_MOUSEMOVE => {
                let (x, y) = lparam_point(lp.0);
                with_app(|a| {
                    if let Some(d) = &mut a.dash {
                        d.hover(&a.gfx, x, y);
                    }
                });
                LRESULT(0)
            }
            WM_LBUTTONUP => {
                let (x, y) = lparam_point(lp.0);
                with_app(|a| {
                    let act = a.dash.as_ref().and_then(|d| d.act_at(x, y));
                    if let (Some(act), Some(m)) = (act, &a.media) {
                        m.send(match act {
                            DashAct::Previous => crate::media::Cmd::Previous,
                            DashAct::Toggle => crate::media::Cmd::Toggle,
                            DashAct::Next => crate::media::Cmd::Next,
                        });
                    }
                });
                LRESULT(0)
            }
            _ => unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
        }
    }
    unsafe extern "system" fn island_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
        match msg {
            WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
            WM_MOUSEMOVE => {
                // Not docked: the mouse alone opens it.
                with_app(|a| {
                    if a.island.as_ref().is_some_and(|i| !i.docked) {
                        a.open_from_island(true);
                    }
                });
                LRESULT(0)
            }
            WM_LBUTTONUP => {
                with_app(|a| a.open_from_island(false));
                LRESULT(0)
            }
            WM_TIMER => {
                match wp.0 {
                    crate::island::TIMER_ANIM => {
                        with_app(|a| {
                            let done = a.island.as_mut().and_then(|i| i.step(&a.gfx));
                            if done == Some(crate::island::Done::Expanded) {
                                a.show_island_dash();
                            }
                        });
                    }
                    crate::island::TIMER_FLASH => {
                        with_app(|a| {
                            if let Some(i) = &mut a.island {
                                i.end_flash(&a.gfx);
                            }
                        });
                    }
                    _ => {}
                }
                LRESULT(0)
            }
            _ => unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
        }
    }
}
