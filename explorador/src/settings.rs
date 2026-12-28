//! Settings in %APPDATA%\KyoSumiVT\SharkFiles\ajustes.toml. Theme and accent come
//! from SharkCustom's config.toml unless they are chosen here.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// "sharkcustom", "oscuro" or "claro".
    pub tema: String,
    /// "sharkcustom", "fondo" or "#RRGGBB".
    pub color: String,
    /// "asoman", "cristal" or "cajon".
    pub carpetas: String,
    /// "cuadricula" or "lista".
    pub vista: String,
    /// "nombre", "fecha", "tamano" or "tipo", and whether it is backwards.
    pub orden: String,
    pub al_reves: bool,
    /// Size of the pictures in the grid, in percent (see `icon_size`).
    pub iconos: u32,
    pub dos_carpetas: bool,
    /// Of the videos and songs in the quick view, in percent.
    pub volumen: u32,
    pub ver_ocultos: bool,
    pub ultima: String,
    /// Open tabs (when there are several) and which one is in front.
    pub pestanas: Vec<PathBuf>,
    pub pestana: usize,
    /// x, y, width, height in pixels.
    pub ventana: Option<[i32; 4]>,
    pub maximizada: bool,
    /// "Ahora no" to installing it: not asked again (it is still in Ajustes).
    pub sin_instalar: bool,
    pub fijadas: Vec<PathBuf>,
    pub de_paso: Vec<PathBuf>,
    /// Folder looks, by lower-case path.
    pub aspecto: BTreeMap<String, Look>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Look {
    pub color: Option<usize>,
    pub simbolo: Option<String>,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            tema: "sharkcustom".into(),
            color: "sharkcustom".into(),
            carpetas: "asoman".into(),
            vista: "cuadricula".into(),
            orden: "nombre".into(),
            al_reves: false,
            iconos: 70,
            dos_carpetas: false,
            volumen: 70,
            ver_ocultos: false,
            ultima: String::new(),
            pestanas: Vec::new(),
            pestana: 0,
            ventana: None,
            maximizada: false,
            sin_instalar: false,
            fijadas: Vec::new(),
            de_paso: Vec::new(),
            aspecto: BTreeMap::new(),
        }
    }
}

/// Smallest and biggest grid pictures, in percent.
pub const ICONS: (u32, u32) = (40, 140);

/// A size inside the limits, in steps of 5.
pub fn icon_size(percent: f32) -> u32 {
    ((percent / 5.0).round() * 5.0).clamp(ICONS.0 as f32, ICONS.1 as f32) as u32
}

fn base() -> PathBuf {
    std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join("KyoSumiVT")
}

pub fn folder() -> PathBuf {
    base().join("SharkFiles")
}

pub fn key(p: &Path) -> String {
    p.to_string_lossy().to_lowercase()
}

impl Settings {
    pub fn load_from(file: &Path) -> Settings {
        let Ok(text) = std::fs::read_to_string(file) else {
            return Settings::default();
        };
        toml::from_str(&text).unwrap_or_else(|_| {
            // Damaged file: keep a copy before it is written again.
            let _ = std::fs::copy(file, file.with_extension("danado.toml"));
            Settings::default()
        })
    }

    pub fn load() -> Settings {
        Self::load_from(&folder().join("ajustes.toml"))
    }

    /// Writes a new file and swaps it in, so a crash never leaves half a file.
    pub fn save_to(&self, file: &Path) -> std::io::Result<()> {
        if let Some(d) = file.parent() {
            std::fs::create_dir_all(d)?;
        }
        let text = toml::to_string(self).map_err(std::io::Error::other)?;
        let tmp = file.with_extension(format!("{}.tmp", std::process::id()));
        std::fs::write(&tmp, text)?;
        std::fs::rename(&tmp, file)
    }

    pub fn save(&self) {
        if let Err(e) = self.save_to(&folder().join("ajustes.toml")) {
            crate::log!("No pude guardar los ajustes: {e}");
        }
    }
}

/// (theme, accent) as SharkCustom has them, or its defaults.
pub fn sharkcustom() -> (String, String) {
    #[derive(Deserialize, Default)]
    #[serde(default)]
    struct File {
        apariencia: Look,
    }
    #[derive(Deserialize, Default)]
    #[serde(default)]
    struct Look {
        tema: Option<String>,
        color_acento: Option<String>,
    }
    let f: File = std::fs::read_to_string(base().join("SharkCustom").join("config.toml"))
        .ok()
        .and_then(|t| toml::from_str(&t).ok())
        .unwrap_or_default();
    (
        f.apariencia.tema.unwrap_or_else(|| "oscuro".into()),
        f.apariencia.color_acento.unwrap_or_else(|| "fondo".into()),
    )
}

pub fn parse_hex(s: &str) -> Option<(f32, f32, f32)> {
    let h = s.strip_prefix('#').filter(|h| h.len() == 6)?;
    u32::from_str_radix(h, 16).ok().map(rgb)
}

pub fn rgb(v: u32) -> (f32, f32, f32) {
    let c = |s: u32| ((v >> s) & 255) as f32 / 255.0;
    (c(16), c(8), c(0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn icon_sizes_stay_in_range() {
        assert_eq!(icon_size(71.9), 70);
        assert_eq!(icon_size(73.0), 75);
        assert_eq!(icon_size(-10.0), ICONS.0);
        assert_eq!(icon_size(900.0), ICONS.1);
    }

    #[test]
    fn round_trip() {
        let dir = std::env::temp_dir().join(format!("sharkfiles-{}", std::process::id()));
        let f = dir.join("ajustes.toml");
        let mut s = Settings {
            de_paso: vec!["R:\\Videos\\á.png".into()],
            ventana: Some([1, 2, 3, 4]),
            ..Default::default()
        };
        s.aspecto.insert(
            "r:\\videos".into(),
            Look {
                color: Some(2),
                simbolo: None,
            },
        );
        s.save_to(&f).unwrap();
        s.save_to(&f).unwrap();
        assert_eq!(Settings::load_from(&f), s);
        std::fs::write(&f, "esto no es = = toml").unwrap();
        assert_eq!(Settings::load_from(&f), Settings::default());
        assert!(dir.join("ajustes.danado.toml").exists());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn colours() {
        assert_eq!(parse_hex("#FF0000"), Some((1.0, 0.0, 0.0)));
        assert_eq!(parse_hex("fondo"), None);
    }
}
