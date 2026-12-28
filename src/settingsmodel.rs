//! What the settings app shows: sections, rows and how each row reads and writes
//! config.toml. Pure logic (tested on Linux); the window lives in `settings.rs`.

use crate::config::{Config, Value};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Section {
    General,
    Appearance,
    Bar,
    Monitors,
    TrayIsland,
    Game,
    Shortcuts,
}

/// Section, label, icon glyph (Segoe Fluent Icons) and subtitle.
pub const SECTIONS: [(Section, &str, &str, &str); 7] = [
    (
        Section::General,
        "General",
        "\u{E713}",
        "Lo básico de SharkCustom.",
    ),
    (
        Section::Appearance,
        "Apariencia",
        "\u{E790}",
        "Colores y transparencia.",
    ),
    (
        Section::Bar,
        "Barra",
        "\u{E8A0}",
        "La barra del monitor principal.",
    ),
    (
        Section::Monitors,
        "Monitores",
        "\u{E7F4}",
        "Pulsa un monitor para cambiar su barra.",
    ),
    (
        Section::TrayIsland,
        "Bandeja e isla",
        "\u{E70E}",
        "Iconos en segundo plano y la isla de arriba.",
    ),
    (
        Section::Game,
        "Modo juego",
        "\u{E7FC}",
        "Cuándo SharkCustom se duerme o se aligera.",
    ),
    (
        Section::Shortcuts,
        "Atajos y directo",
        "\u{E765}",
        "Alt+Tab, el portapapeles y el modo «En directo».",
    ),
];

/// A key of config.toml: `[table] key`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Key {
    pub table: &'static str,
    pub key: &'static str,
}

const fn k(table: &'static str, key: &'static str) -> Key {
    Key { table, key }
}

/// How "+ Añadir" turns the chosen file into a list entry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Add {
    /// Full path (pinned apps).
    Path,
    /// File name only, e.g. "vrchat.exe".
    FileName,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Kind {
    Toggle(Key),
    /// Options: (label, value written to the file).
    Seg(Key, &'static [(&'static str, &'static str)]),
    Slider {
        key: Key,
        min: i64,
        max: i64,
        step: i64,
        unit: &'static str,
        /// Text shown for 0 (e.g. "No"), if any.
        zero: Option<&'static str>,
    },
    Chips(Key, Add),
    Color(Key),
    /// Launcher icon: style key and picture key.
    Logo(Key, Key),
    /// Start with Windows (registry, not config.toml).
    Autostart,
    /// A key or password pasted from the clipboard and kept encrypted by Windows,
    /// never in config.toml.
    Secret(Secret),
}

/// Which secret a `Kind::Secret` row keeps.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Secret {
    /// The Claude API key.
    Claude,
    /// The password of OBS's WebSocket server.
    Obs,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub label: &'static str,
    pub hint: &'static str,
    pub kind: Kind,
}

fn row(label: &'static str, hint: &'static str, kind: Kind) -> Row {
    Row { label, hint, kind }
}

/// Accent colours offered.
pub const SWATCHES: [&str; 6] = [
    "#7CC6FE", "#9B8CFF", "#7FD89B", "#FFB86B", "#FF8FAB", "#E9EBF1",
];

pub const THEMES: &[(&str, &str)] = &[
    ("Oscuro", "oscuro"),
    ("Claro", "claro"),
    ("Como Windows", "windows"),
];

pub const EDGES: &[(&str, &str)] = &[
    ("Izquierda", "izquierda"),
    ("Derecha", "derecha"),
    ("Abajo", "abajo"),
];

pub const MODES: &[(&str, &str)] = &[
    ("Visible", "visible"),
    ("Oculta", "oculta"),
    ("Sin barra", "sin_barra"),
];

pub fn rows(section: Section) -> Vec<Row> {
    use Kind::*;
    match section {
        Section::General => vec![
            row(
                "Iniciar con Windows",
                "Se abre solo al encender el PC.",
                Autostart,
            ),
            row(
                "La tecla Windows abre el lanzador",
                "En vez del menú Inicio. Con un juego a pantalla completa se desactiva sola.",
                Toggle(k("lanzador", "tecla_windows")),
            ),
            row(
                "Reloj de 12 horas",
                "1:05 p. m. en vez de 13:05.",
                Toggle(k("apariencia", "reloj_12_horas")),
            ),
            row(
                "Clave de Claude (IA)",
                "Para la barra ✨ del calendario y el dato del día. Cópiala y pulsa «Pegar»: \
                 se guarda cifrada por Windows solo en este PC y se borra del portapapeles.",
                Secret(self::Secret::Claude),
            ),
        ],
        Section::Appearance => vec![
            row(
                "Icono del lanzador",
                "El botón de arriba de la barra. Toma tu color de acento.",
                Logo(
                    k("apariencia", "icono_lanzador"),
                    k("apariencia", "icono_imagen"),
                ),
            ),
            row(
                "Color de acento",
                "«Fondo» lo saca de tu fondo de pantalla. Se ajusta para leerse bien.",
                Color(k("apariencia", "color_acento")),
            ),
            row(
                "Opacidad de la barra",
                "Cuánto se ve el fondo a través de la barra.",
                Slider {
                    key: k("apariencia", "opacidad"),
                    min: 40,
                    max: 100,
                    step: 2,
                    unit: " %",
                    zero: None,
                },
            ),
            row(
                "Tema",
                "«Como Windows» sigue el modo claro u oscuro de Windows.",
                Seg(k("apariencia", "tema"), THEMES),
            ),
            row(
                "Iconos de estado",
                "En la barra: un mando ámbar con el modo rendimiento y ondas rojas en directo.",
                Toggle(k("apariencia", "mostrar_estado")),
            ),
        ],
        Section::Bar => vec![
            row(
                "Posición",
                "Borde de la pantalla donde va.",
                Seg(k("barra", "posicion"), EDGES),
            ),
            row(
                "Ocultar la barra de Windows",
                "Mientras SharkCustom está abierto.",
                Toggle(k("barra", "ocultar_barra_windows")),
            ),
            row(
                "Reservar espacio",
                "Las ventanas maximizadas se apoyan en la barra sin meterse debajo.",
                Toggle(k("barra", "reservar_espacio")),
            ),
            row(
                "Apps fijadas",
                "Vacío: las mismas que en la barra de Windows.",
                Chips(k("barra", "apps"), Add::Path),
            ),
        ],
        Section::Monitors => Vec::new(),
        Section::TrayIsland => vec![
            row(
                "Bandeja en la barra",
                "Iconos de las apps en segundo plano.",
                Toggle(k("pliegue", "bandeja")),
            ),
            row(
                "Agruparlos tras un botón",
                "Un botón › abre un panel con todos.",
                Toggle(k("pliegue", "bandeja_agrupada")),
            ),
            row(
                "Iconos que no quieres ver",
                "Nombre del programa, por ejemplo onedrive.exe.",
                Chips(k("pliegue", "bandeja_ocultar"), Add::FileName),
            ),
            row(
                "Isla arriba en el centro",
                "Canción u hora; con el ratón encima se abre el panel.",
                Toggle(k("isla", "mostrar")),
            ),
        ],
        Section::Game => vec![
            row(
                "Modo juego activado",
                "Se duerme con juegos a pantalla completa.",
                Toggle(k("modo_juego", "activo")),
            ),
            row(
                "Esperar antes de dormirse",
                "Segundos a pantalla completa.",
                Slider {
                    key: k("modo_juego", "espera_entrar_seg"),
                    min: 1,
                    max: 10,
                    step: 1,
                    unit: " s",
                    zero: None,
                },
            ),
            row(
                "Esperar antes de despertar",
                "Segundos tras salir del juego.",
                Slider {
                    key: k("modo_juego", "espera_salir_seg"),
                    min: 1,
                    max: 15,
                    step: 1,
                    unit: " s",
                    zero: None,
                },
            ),
            row(
                "Juegos extra",
                "Cuentan como juego aunque no lo parezcan.",
                Chips(k("modo_juego", "juegos"), Add::FileName),
            ),
            row(
                "Nunca son juegos",
                "Navegadores y reproductores de vídeo a pantalla completa.",
                Chips(k("modo_juego", "no_juegos"), Add::FileName),
            ),
            row(
                "Apps pesadas",
                "Ponen SharkCustom en modo ligero.",
                Chips(k("modo_juego", "apps_pesadas"), Add::FileName),
            ),
            row(
                "Ligero si la GPU pasa de",
                "Durante 10 s seguidos. 0 = desactivado.",
                Slider {
                    key: k("modo_juego", "umbral_gpu"),
                    min: 0,
                    max: 100,
                    step: 5,
                    unit: " %",
                    zero: Some("No"),
                },
            ),
            row(
                "No salir en la captura de OBS",
                "Con OBS abierto, SharkCustom es invisible en el directo.",
                Toggle(k("modo_juego", "ocultar_en_captura_con_obs")),
            ),
        ],
        Section::Shortcuts => vec![
            row(
                "Alt+Tab de SharkCustom",
                "Miniaturas grandes. Con un juego a pantalla completa vuelve el de Windows.",
                Toggle(k("alt_tab", "activo")),
            ),
            row(
                "Solo ventanas de este monitor",
                "Alt+Tab enseña las del monitor donde tienes el ratón.",
                Toggle(k("alt_tab", "solo_este_monitor")),
            ),
            row(
                "Historial del portapapeles (Win+V)",
                "Textos, imágenes y colores. Solo en este PC.",
                Toggle(k("portapapeles", "activo")),
            ),
            row(
                "Borrar lo no fijado a los",
                "Lo fijado se queda siempre. 0 = no borrar.",
                Slider {
                    key: k("portapapeles", "dias"),
                    min: 0,
                    max: 30,
                    step: 1,
                    unit: " días",
                    zero: Some("Nunca"),
                },
            ),
            row(
                "Copiar texto de la pantalla (Win+Mayús+T)",
                "Arrastra sobre la zona y su texto queda copiado. Sin internet.",
                Toggle(k("portapapeles", "texto_de_pantalla")),
            ),
            row(
                "En directo solo con OBS",
                "Se enciende al transmitir. En OBS: Herramientas › Ajustes del servidor \
                 WebSocket › Habilitar.",
                Toggle(k("en_directo", "automatico")),
            ),
            row(
                "Contraseña del servidor de OBS",
                "En esa misma ventana, «Mostrar información de conexión»: copia la \
                 contraseña y pulsa «Pegar». Se guarda cifrada solo en este PC.",
                Secret(self::Secret::Obs),
            ),
        ],
    }
}

/// Current value of a key in the loaded configuration.
pub fn read(cfg: &Config, key: Key) -> Option<Value> {
    use Value::*;
    let a = &cfg.apariencia;
    let b = &cfg.barra;
    let p = &cfg.pliegue;
    let g = &cfg.modo_juego;
    Some(match (key.table, key.key) {
        ("apariencia", "color_acento") => Str(a.color_acento.clone()),
        ("apariencia", "tema") => Str(a.tema.clone()),
        ("apariencia", "opacidad") => Int(a.opacidad as i64),
        ("apariencia", "mostrar_estado") => Bool(a.mostrar_estado),
        ("apariencia", "reloj_12_horas") => Bool(a.reloj_12_horas),
        ("apariencia", "icono_lanzador") => Str(a.icono_lanzador.clone()),
        ("apariencia", "icono_imagen") => Str(a.icono_imagen.clone()),
        ("barra", "posicion") => Str(b.posicion.clone()),
        ("barra", "ocultar_barra_windows") => Bool(b.ocultar_barra_windows),
        ("barra", "reservar_espacio") => Bool(b.reservar_espacio),
        ("barra", "apps") => List(b.apps.clone()),
        ("pliegue", "bandeja") => Bool(p.bandeja),
        ("pliegue", "bandeja_agrupada") => Bool(p.bandeja_agrupada),
        ("pliegue", "bandeja_ocultar") => List(p.bandeja_ocultar.clone()),
        ("isla", "mostrar") => Bool(cfg.isla.mostrar),
        ("lanzador", "tecla_windows") => Bool(cfg.lanzador.tecla_windows),
        ("modo_juego", "activo") => Bool(g.activo),
        ("modo_juego", "espera_entrar_seg") => Int(g.espera_entrar_seg as i64),
        ("modo_juego", "espera_salir_seg") => Int(g.espera_salir_seg as i64),
        ("modo_juego", "juegos") => List(g.juegos.clone()),
        ("modo_juego", "no_juegos") => List(g.no_juegos.clone()),
        ("modo_juego", "apps_pesadas") => List(g.apps_pesadas.clone()),
        ("modo_juego", "umbral_gpu") => Int(g.umbral_gpu as i64),
        ("modo_juego", "ocultar_en_captura_con_obs") => Bool(g.ocultar_en_captura_con_obs),
        ("alt_tab", "activo") => Bool(cfg.alt_tab.activo),
        ("alt_tab", "solo_este_monitor") => Bool(cfg.alt_tab.solo_este_monitor),
        ("portapapeles", "activo") => Bool(cfg.portapapeles.activo),
        ("portapapeles", "dias") => Int(cfg.portapapeles.dias as i64),
        ("portapapeles", "texto_de_pantalla") => Bool(cfg.portapapeles.texto_de_pantalla),
        ("en_directo", "automatico") => Bool(cfg.en_directo.automatico),
        _ => return None,
    })
}

pub fn read_bool(cfg: &Config, key: Key) -> bool {
    matches!(read(cfg, key), Some(Value::Bool(true)))
}

pub fn read_int(cfg: &Config, key: Key) -> i64 {
    match read(cfg, key) {
        Some(Value::Int(i)) => i,
        _ => 0,
    }
}

pub fn read_str(cfg: &Config, key: Key) -> String {
    match read(cfg, key) {
        Some(Value::Str(s)) => s,
        _ => String::new(),
    }
}

pub fn read_list(cfg: &Config, key: Key) -> Vec<String> {
    match read(cfg, key) {
        Some(Value::List(l)) => l,
        _ => Vec::new(),
    }
}

/// Slider value for a position `frac` (0..=1) along its track, on its steps.
pub fn slider_value(min: i64, max: i64, step: i64, frac: f32) -> i64 {
    let raw = min as f32 + (max - min) as f32 * frac.clamp(0.0, 1.0);
    let steps = ((raw - min as f32) / step.max(1) as f32).round() as i64;
    (min + steps * step.max(1)).clamp(min, max)
}

/// Text shown for a chip: the file name without ".lnk" for paths, as is otherwise.
pub fn chip_text(entry: &str) -> String {
    let name = entry.rsplit(['\\', '/']).next().unwrap_or(entry);
    name.strip_suffix(".lnk")
        .or_else(|| name.strip_suffix(".LNK"))
        .unwrap_or(name)
        .to_string()
}

/// "\\.\DISPLAY3" -> "3".
pub fn monitor_number(name: &str) -> String {
    let digits: String = name
        .chars()
        .rev()
        .take_while(|c| c.is_ascii_digit())
        .collect();
    if digits.is_empty() {
        name.to_string()
    } else {
        digits.chars().rev().collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_row_reads_a_real_key() {
        let cfg: Config = toml::from_str(crate::config::DEFAULT_FILE).unwrap();
        for (s, ..) in SECTIONS {
            for r in rows(s) {
                let key = match r.kind {
                    Kind::Toggle(k) | Kind::Seg(k, _) | Kind::Chips(k, _) | Kind::Color(k) => k,
                    Kind::Slider { key, .. } => key,
                    Kind::Logo(a, b) => {
                        assert!(read(&cfg, b).is_some());
                        a
                    }
                    Kind::Autostart | Kind::Secret(_) => continue,
                };
                assert!(read(&cfg, key).is_some(), "{key:?}");
                // The key is in the default file, under its section.
                let section = format!("[{}]", key.table);
                let start = crate::config::DEFAULT_FILE.find(&section).unwrap();
                assert!(
                    crate::config::DEFAULT_FILE[start..].contains(&format!("\n{} =", key.key)),
                    "{key:?}"
                );
            }
        }
    }

    #[test]
    fn sliders_snap_to_steps() {
        assert_eq!(slider_value(40, 100, 2, 0.0), 40);
        assert_eq!(slider_value(40, 100, 2, 1.0), 100);
        assert_eq!(slider_value(40, 100, 2, 0.51), 70);
        assert_eq!(slider_value(0, 100, 5, 0.33), 35);
        assert_eq!(slider_value(1, 10, 1, 2.0), 10);
    }

    #[test]
    fn chip_and_monitor_names() {
        assert_eq!(chip_text("C:\\Apps\\Discord.lnk"), "Discord");
        assert_eq!(chip_text("vrchat.exe"), "vrchat.exe");
        assert_eq!(monitor_number("\\\\.\\DISPLAY3"), "3");
    }
}
