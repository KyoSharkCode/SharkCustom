//! User configuration, stored as TOML in %APPDATA%\KyoSumiVT\SharkCustom\config.toml.
//! Keys are in Spanish because the user edits this file by hand.

use serde::Deserialize;
use std::collections::HashMap;
use std::path::PathBuf;

#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
#[derive(Default)]
pub struct Config {
    pub apariencia: Appearance,
    pub barra: BarConfig,
    pub pliegue: PillConfig,
    pub isla: IslandConfig,
    pub lanzador: LauncherConfig,
    pub modo_juego: GameModeConfig,
    pub alt_tab: AltTabConfig,
    pub portapapeles: ClipConfig,
    pub en_directo: LiveConfig,
    /// Per-monitor overrides, keyed by Windows' display name (e.g. "\\\\.\\DISPLAY1").
    pub monitores: HashMap<String, MonitorOverride>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct LauncherConfig {
    /// The Windows key opens our launcher instead of Start.
    pub tecla_windows: bool,
}

impl Default for LauncherConfig {
    fn default() -> Self {
        Self {
            tecla_windows: true,
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct AltTabConfig {
    /// Alt+Tab opens our switcher instead of Windows' one.
    pub activo: bool,
    /// Only the windows of the monitor under the mouse.
    pub solo_este_monitor: bool,
}

impl Default for AltTabConfig {
    fn default() -> Self {
        Self {
            activo: true,
            solo_este_monitor: false,
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct ClipConfig {
    /// Win+V opens our clipboard history instead of Windows' one.
    pub activo: bool,
    /// Days unpinned entries are kept (0 = until deleted by hand).
    pub dias: u32,
    /// Win+Shift+T copies the text of a screen area.
    pub texto_de_pantalla: bool,
}

impl Default for ClipConfig {
    fn default() -> Self {
        Self {
            activo: true,
            dias: 7,
            texto_de_pantalla: true,
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct LiveConfig {
    /// Turns "En directo" on by itself while OBS streams (OBS WebSocket server).
    pub automatico: bool,
    /// Port of OBS's WebSocket server.
    pub puerto: u16,
}

impl Default for LiveConfig {
    fn default() -> Self {
        Self {
            automatico: true,
            puerto: 4455,
        }
    }
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct MonitorOverride {
    /// "visible", "oculta" or "sin_barra".
    pub modo: Option<String>,
    /// "izquierda", "derecha" or "abajo".
    pub posicion: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct Appearance {
    /// Accent colour as "#RRGGBB", or "fondo" to take it from the wallpaper.
    pub color_acento: String,
    /// "oscuro", "claro" or "windows" (follows the Windows light/dark mode).
    pub tema: String,
    /// Panel opacity, 40..=100 (percent).
    pub opacidad: u32,
    /// Shows small status icons on the bar when performance mode or "En directo" is on.
    pub mostrar_estado: bool,
    /// 12-hour clock (1:05 p. m.) instead of 24-hour (13:05).
    pub reloj_12_horas: bool,
    /// Launcher button icon: "cuadricula", "relieve", "cristal", "agua" or "imagen".
    pub icono_lanzador: String,
    /// Picture for `icono_lanzador = "imagen"` (PNG path).
    pub icono_imagen: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct BarConfig {
    /// Edge of the main monitor: "izquierda", "derecha" or "abajo".
    pub posicion: String,
    /// Hides the Windows taskbar while SharkCustom runs.
    pub ocultar_barra_windows: bool,
    /// Reserves screen space so maximized windows never go under the bar.
    pub reservar_espacio: bool,
    /// Pinned apps: paths to .exe or .lnk files. Empty = reuse the Windows taskbar pins.
    pub apps: Vec<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct PillConfig {
    /// The pill never reserves screen space: it hides while a window is maximized
    /// on its monitor. (`reservar_espacio` from 0.1 files is ignored.)
    pub mostrar: bool,
    /// Shows the notification-area icons of background apps in the pill.
    pub bandeja: bool,
    /// Groups the tray icons behind one button that opens a small panel.
    pub bandeja_agrupada: bool,
    /// Executable names whose tray icons are not shown (e.g. "OneDrive.exe").
    pub bandeja_ocultar: Vec<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct IslandConfig {
    /// The island at the top centre of the main monitor.
    pub mostrar: bool,
}

impl Default for IslandConfig {
    fn default() -> Self {
        Self { mostrar: true }
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct GameModeConfig {
    pub activo: bool,
    pub espera_entrar_seg: u64,
    pub espera_salir_seg: u64,
    /// Extra executables (file names) that always count as games.
    pub juegos: Vec<String>,
    /// Executables that never count as games, even fullscreen (browsers, video players).
    pub no_juegos: Vec<String>,
    /// Executables that switch SharkCustom to light mode while they are open.
    pub apps_pesadas: Vec<String>,
    /// Light mode when another process uses more than this GPU percentage... (0 = off)
    pub umbral_gpu: u32,
    /// ...for this many seconds in a row.
    pub umbral_gpu_seg: u64,
    /// Hide SharkCustom from screen capture while OBS is open.
    pub ocultar_en_captura_con_obs: bool,
}

impl Default for Appearance {
    fn default() -> Self {
        Self {
            color_acento: "fondo".into(),
            tema: "oscuro".into(),
            opacidad: 72,
            mostrar_estado: true,
            reloj_12_horas: true,
            icono_lanzador: "cuadricula".into(),
            icono_imagen: String::new(),
        }
    }
}

impl Default for BarConfig {
    fn default() -> Self {
        Self {
            posicion: "izquierda".into(),
            reservar_espacio: true,
            apps: Vec::new(),
            ocultar_barra_windows: true,
        }
    }
}

impl Default for PillConfig {
    fn default() -> Self {
        Self {
            mostrar: true,
            bandeja: true,
            bandeja_agrupada: true,
            bandeja_ocultar: Vec::new(),
        }
    }
}

impl Default for GameModeConfig {
    fn default() -> Self {
        Self {
            activo: true,
            espera_entrar_seg: 2,
            espera_salir_seg: 5,
            juegos: Vec::new(),
            no_juegos: DEFAULT_NOT_GAMES.iter().map(|s| s.to_string()).collect(),
            apps_pesadas: DEFAULT_HEAVY.iter().map(|s| s.to_string()).collect(),
            umbral_gpu: 70,
            umbral_gpu_seg: 10,
            ocultar_en_captura_con_obs: true,
        }
    }
}

impl Config {
    /// The fixed accent colour, or `None` when it comes from the wallpaper.
    pub fn accent_fixed(&self) -> Option<(f32, f32, f32)> {
        let c = self.apariencia.color_acento.trim();
        if c.eq_ignore_ascii_case("fondo") {
            None
        } else {
            Some(parse_hex(c).unwrap_or(crate::theme::DEFAULT_ACCENT))
        }
    }

    /// Whether to use the light theme; `windows_light` is the Windows setting.
    pub fn light_theme(&self, windows_light: bool) -> bool {
        match self.apariencia.tema.trim().to_lowercase().as_str() {
            "claro" => true,
            "windows" | "como windows" => windows_light,
            _ => false,
        }
    }

    pub fn opacity(&self) -> f32 {
        self.apariencia.opacidad.clamp(40, 100) as f32 / 100.0
    }

    /// Loads the config file, creating it with defaults on first run.
    /// Returns the config and an optional error message to log.
    pub fn load() -> (Config, Option<String>) {
        let path = config_path();
        if !path.exists() {
            if let Some(dir) = path.parent() {
                let _ = std::fs::create_dir_all(dir);
            }
            let _ = std::fs::write(&path, DEFAULT_FILE);
        }
        match std::fs::read_to_string(&path) {
            Ok(text) => match toml::from_str::<Config>(&text) {
                Ok(cfg) => (cfg.normalized(), None),
                Err(e) => (
                    Config::default(),
                    Some(format!(
                        "config.toml tiene un error, uso los valores por defecto: {e}"
                    )),
                ),
            },
            Err(e) => (
                Config::default(),
                Some(format!("No pude leer config.toml: {e}")),
            ),
        }
    }

    fn normalized(mut self) -> Self {
        let lower = |v: &mut Vec<String>| v.iter_mut().for_each(|s| *s = s.trim().to_lowercase());
        lower(&mut self.modo_juego.juegos);
        lower(&mut self.modo_juego.no_juegos);
        lower(&mut self.modo_juego.apps_pesadas);
        self
    }
}

/// Clock format in use (set from `apariencia.reloj_12_horas` on load).
pub static CLOCK_12H: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);

/// Hour text and, for the 12-hour clock, "a. m." / "p. m.".
pub fn clock_hour(hour: u16, h12: bool) -> (String, Option<&'static str>) {
    if !h12 {
        return (format!("{hour:02}"), None);
    }
    let h = match hour % 12 {
        0 => 12,
        h => h,
    };
    (
        h.to_string(),
        Some(if hour < 12 { "a. m." } else { "p. m." }),
    )
}

/// "1:05 p. m." or "13:05".
pub fn clock_text(hour: u16, minute: u16, h12: bool) -> String {
    match clock_hour(hour, h12) {
        (h, Some(suffix)) => format!("{h}:{minute:02} {suffix}"),
        (h, None) => format!("{h}:{minute:02}"),
    }
}

pub fn data_dir() -> PathBuf {
    let base = std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    base.join("KyoSumiVT").join("SharkCustom")
}

pub fn config_path() -> PathBuf {
    data_dir().join("config.toml")
}

fn parse_hex(s: &str) -> Option<(f32, f32, f32)> {
    let s = s.trim().trim_start_matches('#');
    if s.len() != 6 {
        return None;
    }
    let v = u32::from_str_radix(s, 16).ok()?;
    Some((
        ((v >> 16) & 0xff) as f32 / 255.0,
        ((v >> 8) & 0xff) as f32 / 255.0,
        (v & 0xff) as f32 / 255.0,
    ))
}

const DEFAULT_NOT_GAMES: [&str; 11] = [
    "chrome.exe",
    "msedge.exe",
    "firefox.exe",
    "opera.exe",
    "opera_gx.exe",
    "brave.exe",
    "vlc.exe",
    "mpc-hc64.exe",
    "mpv.exe",
    "potplayermini64.exe",
    "applicationframehost.exe",
];
const DEFAULT_HEAVY: [&str; 6] = [
    "blender.exe",
    "resolve.exe",
    "vrserver.exe",
    "vrmonitor.exe",
    "unity.exe",
    "unrealeditor.exe",
];

pub const DEFAULT_FILE: &str = r##"# Configuración de SharkCustom (0.2)
# Cambia lo que quieras, guarda y elige "Recargar configuración"
# en el menú del logo (clic en el botón de arriba de la barra).

[apariencia]
color_acento = "fondo"     # "fondo" = sacado de tu fondo de pantalla, o un color #RRGGBB
tema = "oscuro"            # "oscuro", "claro" o "windows" (sigue el modo claro u oscuro de Windows)
opacidad = 72              # de 40 (muy transparente) a 100 (opaca)
mostrar_estado = true      # iconitos en la barra: mando = modo rendimiento, ondas = en directo
reloj_12_horas = true      # true: 1:05 p. m.; false: 13:05
icono_lanzador = "cuadricula"  # icono del botón de arriba: "cuadricula", "relieve", "cristal", "agua" o "imagen"
icono_imagen = ""          # con "imagen": ruta a tu PNG, p. ej. 'C:\Users\tu\icono.png'

[barra]
posicion = "izquierda"     # borde del monitor principal: "izquierda", "derecha" o "abajo"
ocultar_barra_windows = true   # oculta la barra de tareas de Windows mientras SharkCustom está abierto
reservar_espacio = true    # las ventanas maximizadas se apoyan en la barra, sin meterse debajo
# Apps fijadas: rutas a .exe o accesos directos .lnk.
# Si lo dejas vacío, se usan las mismas que tienes fijadas en la barra de Windows.
apps = []

[pliegue]
mostrar = true             # hora y fecha arriba a la derecha, solo si la barra del monitor principal está
                           # oculta o desactivada (si no, la hora y la bandeja van al pie de la barra).
                           # Se esconde solo al maximizar una ventana y la hora baja al pie de la barra.
bandeja = true             # iconos de las apps en segundo plano (clic: abrir; clic derecho: su menú).
bandeja_agrupada = true    # true: un botón «^» abre un panel con los iconos; false: todos en el pliegue.
bandeja_ocultar = []       # programas cuyo icono no quieres ver, p. ej. ["OneDrive.exe"]

[isla]
mostrar = true             # pastilla arriba en el centro: canción o hora; con el ratón encima se abre
                           # el panel. Con una ventana maximizada se pasa a la barra y se abre con clic.

[lanzador]
tecla_windows = true       # la tecla Windows abre el lanzador de SharkCustom en vez del menú Inicio.
                           # Las combinaciones (Win+E, Win+Shift+S...) siguen igual. Con un juego en
                           # pantalla completa la tecla vuelve a funcionar como siempre.

[modo_juego]
activo = true
espera_entrar_seg = 2      # segundos que tiene que durar la pantalla completa antes de dormirse
espera_salir_seg = 5       # segundos antes de despertar
# Programas extra que cuentan como juego (nombre del .exe), por ejemplo "vrchat.exe".
juegos = []
# Programas que nunca cuentan como juego aunque estén a pantalla completa.
no_juegos = ["chrome.exe", "msedge.exe", "firefox.exe", "opera.exe", "opera_gx.exe", "brave.exe", "vlc.exe", "mpc-hc64.exe", "mpv.exe", "potplayermini64.exe", "applicationframehost.exe"]
# Programas pesados que ponen SharkCustom en modo ligero mientras están abiertos.
apps_pesadas = ["blender.exe", "resolve.exe", "vrserver.exe", "vrmonitor.exe", "unity.exe", "unrealeditor.exe"]
umbral_gpu = 70            # modo ligero si otro programa usa más de este % de la GPU... (0 = desactivado)
umbral_gpu_seg = 10        # ...durante estos segundos seguidos
ocultar_en_captura_con_obs = true   # con OBS abierto, SharkCustom no sale en la captura de pantalla

[alt_tab]
activo = true              # Alt+Tab abre el de SharkCustom (miniaturas grandes). Con un juego en
                           # pantalla completa vuelve a ser el de Windows.
solo_este_monitor = false  # true: solo las ventanas del monitor donde está el ratón

[portapapeles]
activo = true              # Win+V abre el historial de SharkCustom (solo en este PC)
dias = 7                   # lo no fijado se borra a los X días (0 = nunca)
texto_de_pantalla = true   # Win+Mayús+T: arrastra sobre la pantalla y copia el texto de esa zona

[en_directo]
automatico = true          # se enciende solo cuando OBS transmite. Necesita el servidor WebSocket de
                           # OBS: Herramientas > Ajustes del servidor WebSocket > Habilitar.
puerto = 4455              # el puerto de ese servidor (4455 si no lo cambiaste)

# Monitores: SharkCustom los coloca solo (el principal visible, los demás ocultos con
# pestaña en su borde exterior y las tabletas con pantalla sin barra). Para cambiar uno,
# mira su nombre en el registro y añade una sección así:
#
# [monitores.'\\.\DISPLAY1']
# modo = "oculta"          # "visible", "oculta" o "sin_barra"
# posicion = "derecha"     # "izquierda", "derecha" o "abajo"
"##;

/// A value written by the settings app.
#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Bool(bool),
    Int(i64),
    Str(String),
    List(Vec<String>),
}

/// Sets `table.key` (`table` may be nested, e.g. `["monitores", "\\.\DISPLAY1"]`) in the
/// TOML text, keeping the user's comments and layout. Returns the new text.
pub fn edit_text(text: &str, table: &[&str], key: &str, value: &Value) -> Result<String, String> {
    use toml_edit::{DocumentMut, Item, Table, value as v};
    let mut doc: DocumentMut = text.parse().map_err(|e| format!("{e}"))?;
    let mut t: &mut Table = doc.as_table_mut();
    for name in table {
        if !t.contains_key(name) {
            let mut nt = Table::new();
            nt.set_implicit(true);
            t.insert(name, Item::Table(nt));
        }
        t = t[name]
            .as_table_mut()
            .ok_or_else(|| format!("«{name}» no es una sección"))?;
    }
    let mut new = match value {
        Value::Bool(b) => v(*b),
        Value::Int(i) => v(*i),
        Value::Str(s) => v(s.as_str()),
        Value::List(l) => {
            let mut a = toml_edit::Array::new();
            for s in l {
                a.push(s.as_str());
            }
            v(a)
        }
    };
    // Keep the comment written after the old value on the same line.
    if let (Some(old), Some(nv)) = (t.get(key).and_then(|i| i.as_value()), new.as_value_mut()) {
        let suffix = old.decor().suffix().cloned();
        let prefix = old.decor().prefix().cloned();
        if let Some(sx) = suffix {
            nv.decor_mut().set_suffix(sx);
        }
        if let Some(px) = prefix {
            nv.decor_mut().set_prefix(px);
        }
    }
    t.insert(key, new);
    Ok(doc.to_string())
}

/// Writes one setting to config.toml (creating the file if needed).
pub fn save_value(table: &[&str], key: &str, value: &Value) -> Result<(), String> {
    let path = config_path();
    let text = std::fs::read_to_string(&path).unwrap_or_else(|_| DEFAULT_FILE.to_string());
    let new = edit_text(&text, table, key, value)?;
    // Never write a file we could not read back.
    toml::from_str::<Config>(&new).map_err(|e| format!("{e}"))?;
    std::fs::write(&path, new).map_err(|e| format!("{e}"))
}

/// Puts back the original config.toml.
pub fn restore_defaults() -> Result<(), String> {
    std::fs::write(config_path(), DEFAULT_FILE).map_err(|e| format!("{e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_file_parses() {
        let c: Config = toml::from_str(DEFAULT_FILE).unwrap();
        assert_eq!(c.modo_juego.no_juegos.len(), DEFAULT_NOT_GAMES.len());
        assert_eq!(c.modo_juego.umbral_gpu, 70);
        assert_eq!(c.barra.posicion, "izquierda");
        assert!(c.modo_juego.no_juegos.contains(&"chrome.exe".to_string()));
    }

    #[test]
    fn old_pill_option_is_ignored() {
        let cfg: Config =
            toml::from_str("[pliegue]\nmostrar = true\nreservar_espacio = true\n").unwrap();
        assert!(cfg.pliegue.mostrar);
        assert!(cfg.lanzador.tecla_windows);
        assert!(cfg.pliegue.bandeja);
    }

    #[test]
    fn partial_file_uses_defaults() {
        let c: Config = toml::from_str("[barra]\nposicion = \"abajo\"").unwrap();
        assert_eq!(c.barra.posicion, "abajo");
        assert!(c.barra.ocultar_barra_windows);
        assert_eq!(c.modo_juego.espera_salir_seg, 5);
    }

    #[test]
    fn monitor_override_parses() {
        let c: Config = toml::from_str(
            "[monitores.'\\\\.\\DISPLAY1']\nmodo = \"oculta\"\nposicion = \"derecha\"",
        )
        .unwrap();
        let o = &c.monitores["\\\\.\\DISPLAY1"];
        assert_eq!(o.modo.as_deref(), Some("oculta"));
        assert_eq!(o.posicion.as_deref(), Some("derecha"));
    }

    #[test]
    fn hex_parsing() {
        assert_eq!(parse_hex("#FF0000"), Some((1.0, 0.0, 0.0)));
        assert_eq!(parse_hex("nope"), None);
    }

    #[test]
    fn twelve_hour_clock() {
        assert_eq!(clock_text(0, 5, true), "12:05 a. m.");
        assert_eq!(clock_text(12, 0, true), "12:00 p. m.");
        assert_eq!(clock_text(23, 41, true), "11:41 p. m.");
        assert_eq!(clock_text(9, 7, false), "09:07");
    }

    #[test]
    fn editing_keeps_comments() {
        let t = edit_text(DEFAULT_FILE, &["apariencia"], "opacidad", &Value::Int(90)).unwrap();
        assert!(t.contains("opacidad = 90              # de 40"));
        assert!(t.contains("# Configuración de SharkCustom"));
        let c: Config = toml::from_str(&t).unwrap();
        assert_eq!(c.apariencia.opacidad, 90);
        let t = edit_text(&t, &["barra"], "posicion", &Value::Str("abajo".into())).unwrap();
        let t = edit_text(&t, &["isla"], "mostrar", &Value::Bool(false)).unwrap();
        let t = edit_text(
            &t,
            &["modo_juego"],
            "juegos",
            &Value::List(vec!["vrchat.exe".into()]),
        )
        .unwrap();
        let c: Config = toml::from_str(&t).unwrap();
        assert_eq!(c.barra.posicion, "abajo");
        assert!(!c.isla.mostrar);
        assert_eq!(c.modo_juego.juegos, vec!["vrchat.exe"]);
    }

    #[test]
    fn editing_adds_monitor_sections() {
        let name = "\\\\.\\DISPLAY2";
        let t = edit_text(
            DEFAULT_FILE,
            &["monitores", name],
            "modo",
            &Value::Str("oculta".into()),
        )
        .unwrap();
        let t = edit_text(
            &t,
            &["monitores", name],
            "posicion",
            &Value::Str("derecha".into()),
        )
        .unwrap();
        let c: Config = toml::from_str(&t).unwrap();
        assert_eq!(c.monitores[name].modo.as_deref(), Some("oculta"));
        assert_eq!(c.monitores[name].posicion.as_deref(), Some("derecha"));
    }
}
