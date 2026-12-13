//! SharkCustom: a lightweight personalization layer for Windows.
//! Prototype 0.1: floating bar, time/date fold and game mode detector.
#![cfg_attr(windows, windows_subsystem = "windows")]

mod config;
mod gamemode;
mod log;

#[cfg(windows)]
mod appbar;
#[cfg(windows)]
mod apps;
#[cfg(windows)]
mod autostart;
#[cfg(windows)]
mod bar;
#[cfg(windows)]
mod gfx;
#[cfg(windows)]
mod pill;
#[cfg(windows)]
mod sensors;
#[cfg(windows)]
mod winutil;

#[cfg(not(windows))]
fn main() {
    eprintln!("SharkCustom solo funciona en Windows.");
}

#[cfg(windows)]
fn main() {
    app::run();
}

#[cfg(windows)]
mod app {
    use crate::appbar::{AppBar, Edge};
    use crate::bar::{Bar, Click};
    use crate::config::{self, Config};
    use crate::gamemode::{Detector, Inputs, Status};
    use crate::gfx::Gfx;
    use crate::pill::{self, Pill};
    use crate::sensors::{self, GpuSampler, ProcessScanner};
    use crate::winutil::*;
    use std::cell::RefCell;
    use std::sync::atomic::{AtomicIsize, Ordering};
    use std::time::Instant;
    use windows::Win32::Foundation::*;
    use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::System::ProcessStatus::{
        EmptyWorkingSet, GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX,
    };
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
    const WM_MOUSELEAVE: u32 = 0x02A3;
    const TIMER_TICK: usize = 1;
    const TIMER_RUNNING: usize = 2;
    const TIMER_REBUILD: usize = 3;

    const CMD_RELOAD: i32 = 1;
    const CMD_EDIT: i32 = 2;
    const CMD_FOLDER: i32 = 3;
    const CMD_USAGE: i32 = 4;
    const CMD_LOG: i32 = 5;
    const CMD_AUTOSTART: i32 = 6;
    const CMD_EXIT: i32 = 9;

    static MAIN_HWND: AtomicIsize = AtomicIsize::new(0);
    static SHELLHOOK_MSG: AtomicIsize = AtomicIsize::new(0);

    thread_local! {
        static APP: RefCell<Option<App>> = const { RefCell::new(None) };
    }

    struct App {
        cfg: Config,
        gfx: Gfx,
        main: HWND,
        bar: Option<Bar>,
        pill: Option<Pill>,
        reserves: Vec<AppBar>,
        detector: Detector,
        scanner: ProcessScanner,
        gpu: Option<GpuSampler>,
        processes: Vec<String>,
        gpu_top: Option<(f64, String)>,
        status: Option<Status>,
        tick: u64,
        own_pid: u32,
        started: Instant,
    }

    /// Runs `f` on the app state if it is not already in use (re-entrant messages are skipped).
    fn with_app<R>(f: impl FnOnce(&mut App) -> R) -> Option<R> {
        APP.with(|a| a.try_borrow_mut().ok().and_then(|mut g| g.as_mut().map(f)))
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
        let (cfg, err) = Config::load();
        if let Some(e) = err {
            crate::log!("{e}");
        }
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

        let detector = Detector::new(cfg.modo_juego.clone());
        let mut app = App {
            cfg,
            gfx,
            main,
            bar: None,
            pill: None,
            reserves: Vec::new(),
            detector,
            scanner: ProcessScanner::default(),
            gpu: None,
            processes: Vec::new(),
            gpu_top: None,
            status: None,
            tick: 0,
            own_pid: unsafe { GetCurrentProcessId() },
            started: Instant::now(),
        };
        app.build();
        app.gpu = if app.cfg.modo_juego.umbral_gpu > 0 {
            GpuSampler::new()
        } else {
            None
        };
        if app.cfg.modo_juego.umbral_gpu > 0 && app.gpu.is_none() {
            crate::log!("No pude leer el uso de la GPU: el umbral de GPU queda desactivado");
        }
        app.processes = app.scanner.scan();
        APP.with(|a| *a.borrow_mut() = Some(app));

        let hook: HWINEVENTHOOK;
        unsafe {
            SetTimer(Some(main), TIMER_TICK, 1000, None);
            let shell_msg = RegisterWindowMessageW(w!("SHELLHOOK"));
            SHELLHOOK_MSG.store(shell_msg as isize, Ordering::Relaxed);
            let _ = RegisterShellHookWindow(main);
            hook = SetWinEventHook(
                EVENT_SYSTEM_FOREGROUND,
                EVENT_SYSTEM_FOREGROUND,
                None,
                Some(on_foreground),
                0,
                0,
                WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
            );
            with_app(|a| a.evaluate(true));

            let mut msg = MSG::default();
            while GetMessageW(&mut msg, None, 0, 0).as_bool() {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
            let _ = UnhookWinEvent(hook);
        }
        // Dropping the app releases the reserved screen space.
        APP.with(|a| a.borrow_mut().take());
        crate::log!("SharkCustom cerrado");
    }

    impl App {
        /// (Re)creates the bar, the pill and the reserved screen strips.
        fn build(&mut self) {
            self.teardown();
            let monitor = primary_monitor();
            unsafe {
                if let Ok(h) = create_overlay(w!("SharkCustomBarra"), w!("SharkCustom barra")) {
                    let bar = Bar::new(h, &self.cfg, &self.gfx, monitor);
                    if self.cfg.barra.reservar_espacio {
                        let edge = if self.cfg.bar_is_vertical() {
                            Edge::Left
                        } else {
                            Edge::Bottom
                        };
                        self.reserves.extend(AppBar::new(edge, bar.strip, monitor));
                    }
                    self.bar = Some(bar);
                }
                if self.cfg.pliegue.mostrar
                    && let Ok(h) =
                        create_overlay(w!("SharkCustomPliegue"), w!("SharkCustom pliegue"))
                {
                    let pill = Pill::new(h, &self.cfg, monitor);
                    if self.cfg.pliegue.reservar_espacio {
                        self.reserves
                            .extend(AppBar::new(Edge::Top, pill.height, monitor));
                    }
                    self.pill = Some(pill);
                }
                let _ = SetWindowPos(
                    self.main,
                    None,
                    0,
                    0,
                    0,
                    0,
                    SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER,
                );
            }
            let sleeping =
                self.status.as_ref().and_then(|s| s.sleeping_monitor) == Some(monitor.0 as isize);
            if !sleeping {
                if let Some(b) = &mut self.bar {
                    b.place(&self.gfx);
                }
                if let Some(p) = &mut self.pill {
                    p.update(&self.gfx);
                }
            }
            if let Some(s) = self.status.clone() {
                self.apply(&s);
            }
        }

        fn teardown(&mut self) {
            self.reserves.clear();
            if let Some(b) = self.bar.take() {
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

        fn reload(&mut self) {
            let (cfg, err) = Config::load();
            if let Some(e) = &err {
                crate::log!("{e}");
                message_box(e);
            }
            self.cfg = cfg;
            self.detector = Detector::new(self.cfg.modo_juego.clone());
            self.gpu = if self.cfg.modo_juego.umbral_gpu > 0 {
                GpuSampler::new()
            } else {
                None
            };
            self.status = None;
            self.build();
            self.evaluate(true);
            crate::log!("Configuración recargada");
        }

        /// Gathers inputs and updates game mode. `full` also rescans processes and GPU.
        fn evaluate(&mut self, full: bool) {
            self.tick += 1;
            if full && self.tick.is_multiple_of(3) {
                self.processes = self.scanner.scan();
            }
            if full
                && self.tick.is_multiple_of(2)
                && let Some(g) = &mut self.gpu
            {
                self.gpu_top = g
                    .sample(self.own_pid)
                    .map(|(v, pid)| (v, self.scanner.name_of(pid)));
            }
            let inputs = Inputs {
                fullscreen: sensors::foreground_fullscreen(self.own_pid),
                processes: std::mem::take(&mut self.processes),
                gpu_top: self.gpu_top.clone(),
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
            }
        }

        fn apply(&mut self, s: &Status) {
            let gfx = &self.gfx;
            if let Some(bar) = &mut self.bar {
                let asleep = s.sleeping_monitor == Some(bar.monitor.0 as isize);
                if asleep && bar.is_awake() {
                    bar.sleep();
                    if let Some(p) = &mut self.pill {
                        p.sleep();
                    }
                    unsafe {
                        let _ = EmptyWorkingSet(GetCurrentProcess());
                    }
                } else if !asleep && !bar.is_awake() {
                    bar.place(gfx);
                    if let Some(p) = &mut self.pill {
                        p.update(gfx);
                    }
                }
                bar.set_level(s.level, gfx);
            }
            let hide = s.obs && self.cfg.modo_juego.ocultar_en_captura_con_obs;
            let affinity = if hide {
                WDA_EXCLUDEFROMCAPTURE
            } else {
                WDA_NONE
            };
            for h in self
                .bar
                .iter()
                .map(|b| b.hwnd)
                .chain(self.pill.iter().map(|p| p.hwnd))
            {
                unsafe {
                    let _ = SetWindowDisplayAffinity(h, affinity);
                }
            }
        }

        fn command(&mut self, cmd: i32) {
            let dir = config::data_dir();
            match cmd {
                CMD_RELOAD => self.reload(),
                CMD_EDIT => open_with_notepad(&config::config_path().to_string_lossy()),
                CMD_LOG => open_with_notepad(&dir.join("registro.log").to_string_lossy()),
                CMD_FOLDER => shell_open(&dir.to_string_lossy()),
                CMD_USAGE => message_box(&self.usage_report()),
                CMD_AUTOSTART => crate::autostart::set(!crate::autostart::is_enabled()),
                CMD_EXIT => unsafe { PostQuitMessage(0) },
                _ => {}
            }
        }

        fn usage_report(&self) -> String {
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
                let cpu = ft(k) + ft(u);
                let up = self.started.elapsed().as_secs_f64().max(1.0);
                let level = self
                    .status
                    .as_ref()
                    .map(|s| format!("{:?}", s.level))
                    .unwrap_or_else(|| "-".into());
                format!(
                    "Consumo de SharkCustom\n\nRAM en uso: {:.1} MB\nRAM privada: {:.1} MB\nCPU usada: {:.2} s en {:.0} min (media {:.2} % de un núcleo)\nEstado del modo juego: {}",
                    pmc.WorkingSetSize as f64 / 1_048_576.0,
                    pmc.PrivateUsage as f64 / 1_048_576.0,
                    cpu,
                    up / 60.0,
                    cpu / up * 100.0,
                    level
                )
            }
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

    fn show_menu(owner: HWND, x: i32, y: i32) -> i32 {
        unsafe {
            let Ok(menu) = CreatePopupMenu() else {
                return 0;
            };
            let _ = AppendMenuW(
                menu,
                MF_STRING,
                CMD_RELOAD as usize,
                w!("Recargar configuración"),
            );
            let _ = AppendMenuW(
                menu,
                MF_STRING,
                CMD_EDIT as usize,
                w!("Editar configuración"),
            );
            let _ = AppendMenuW(
                menu,
                MF_STRING,
                CMD_FOLDER as usize,
                w!("Abrir carpeta de SharkCustom"),
            );
            let auto = if crate::autostart::is_enabled() {
                MF_CHECKED
            } else {
                MF_UNCHECKED
            };
            let _ = AppendMenuW(
                menu,
                MF_STRING | auto,
                CMD_AUTOSTART as usize,
                w!("Iniciar con Windows"),
            );
            let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
            let _ = AppendMenuW(menu, MF_STRING, CMD_USAGE as usize, w!("Ver consumo"));
            let _ = AppendMenuW(menu, MF_STRING, CMD_LOG as usize, w!("Ver registro"));
            let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
            let _ = AppendMenuW(
                menu,
                MF_STRING,
                CMD_EXIT as usize,
                w!("Salir de SharkCustom"),
            );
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

    unsafe extern "system" fn on_foreground(
        _: HWINEVENTHOOK,
        _: u32,
        _: HWND,
        _: i32,
        _: i32,
        _: u32,
        _: u32,
    ) {
        let main = HWND(MAIN_HWND.load(Ordering::Relaxed) as *mut _);
        unsafe {
            let _ = PostMessageW(Some(main), WM_APP_EVAL, WPARAM(0), LPARAM(0));
        }
    }

    unsafe extern "system" fn main_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
        let shell = SHELLHOOK_MSG.load(Ordering::Relaxed) as u32;
        match msg {
            WM_TIMER => {
                match wp.0 {
                    TIMER_TICK => {
                        with_app(|a| a.evaluate(true));
                    }
                    TIMER_RUNNING => unsafe {
                        let _ = KillTimer(Some(hwnd), TIMER_RUNNING);
                        with_app(|a| {
                            if let Some(b) = &mut a.bar {
                                b.refresh_running(&a.gfx);
                            }
                        });
                    },
                    TIMER_REBUILD => unsafe {
                        let _ = KillTimer(Some(hwnd), TIMER_REBUILD);
                        with_app(|a| a.build());
                    },
                    _ => {}
                }
                LRESULT(0)
            }
            WM_APP_EVAL => {
                with_app(|a| a.evaluate(false));
                LRESULT(0)
            }
            WM_DISPLAYCHANGE => unsafe {
                SetTimer(Some(hwnd), TIMER_REBUILD, 1000, None);
                LRESULT(0)
            },
            WM_ENDSESSION => {
                APP.with(|a| a.try_borrow_mut().map(|mut g| g.take()).ok());
                LRESULT(0)
            }
            m if m == shell && shell != 0 => {
                // A window was created, destroyed or activated: refresh "running" dots soon.
                unsafe { SetTimer(Some(hwnd), TIMER_RUNNING, 300, None) };
                LRESULT(0)
            }
            _ => unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
        }
    }

    unsafe extern "system" fn bar_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
        match msg {
            WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
            WM_MOUSEMOVE => {
                let (x, y) = lparam_point(lp.0);
                with_app(|a| {
                    if let Some(b) = &mut a.bar {
                        b.mouse_move(x, y, &a.gfx);
                    }
                });
                LRESULT(0)
            }
            WM_MOUSELEAVE => {
                with_app(|a| {
                    if let Some(b) = &mut a.bar {
                        b.mouse_leave(&a.gfx);
                    }
                });
                LRESULT(0)
            }
            WM_LBUTTONUP | WM_RBUTTONUP => {
                let (x, y) = lparam_point(lp.0);
                let click = with_app(|a| a.bar.as_mut().map(|b| b.click(x, y))).flatten();
                if let Some(Click::Menu(sx, sy)) = click {
                    let cmd = show_menu(hwnd, sx, sy);
                    if cmd != 0 {
                        with_app(|a| a.command(cmd));
                    }
                }
                LRESULT(0)
            }
            WM_DPICHANGED => {
                let main = HWND(MAIN_HWND.load(Ordering::Relaxed) as *mut _);
                unsafe { SetTimer(Some(main), TIMER_REBUILD, 500, None) };
                LRESULT(0)
            }
            _ => unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
        }
    }

    unsafe extern "system" fn pill_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
        match msg {
            WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
            WM_TIMER if wp.0 == pill::TIMER_MINUTE => {
                with_app(|a| {
                    if let Some(p) = &mut a.pill
                        && p.is_awake()
                    {
                        p.update(&a.gfx);
                    }
                });
                LRESULT(0)
            }
            _ => unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
        }
    }
}
