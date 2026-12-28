//! Clipboard history: entries, pins, search, ageing and colour detection. Pure logic
//! (tested on Linux); `clipboard.rs` talks to Windows and `clippanel.rs` draws it.
//!
//! Lives only on this PC, in `portapapeles.json` (images as PNG files next to it).

use serde::{Deserialize, Serialize};

/// Unpinned entries kept at most (the oldest go first).
pub const MAX_ENTRIES: usize = 300;
/// Longer texts are not kept (a whole file copied as text).
pub const MAX_TEXT: usize = 200_000;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "tipo", rename_all = "lowercase")]
pub enum Content {
    Texto {
        texto: String,
    },
    /// Picture saved as a PNG file in the history folder.
    Imagen {
        archivo: String,
        ancho: u32,
        alto: u32,
        /// Hash of the pixels, so the same picture copied twice is kept once.
        huella: u64,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Entry {
    pub id: u64,
    #[serde(flatten)]
    pub content: Content,
    #[serde(default)]
    pub fijado: bool,
    /// Unix seconds of the last copy.
    pub cuando: i64,
}

impl Entry {
    pub fn text(&self) -> Option<&str> {
        match &self.content {
            Content::Texto { texto } => Some(texto),
            Content::Imagen { .. } => None,
        }
    }

    pub fn image_file(&self) -> Option<&str> {
        match &self.content {
            Content::Imagen { archivo, .. } => Some(archivo),
            Content::Texto { .. } => None,
        }
    }

    pub fn color(&self) -> Option<(u8, u8, u8)> {
        self.text().and_then(parse_color)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tab {
    All,
    Texts,
    Images,
    Pinned,
}

pub const TABS: [(Tab, &str); 4] = [
    (Tab::All, "Todo"),
    (Tab::Texts, "Textos"),
    (Tab::Images, "Imágenes"),
    (Tab::Pinned, "Fijados"),
];

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct History {
    /// Newest first.
    #[serde(default)]
    pub entradas: Vec<Entry>,
    #[serde(default)]
    pub siguiente: u64,
}

impl History {
    pub fn from_json(text: &str) -> History {
        serde_json::from_str(text).unwrap_or_default()
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).unwrap_or_default()
    }

    fn new_id(&mut self) -> u64 {
        self.siguiente += 1;
        self.siguiente
    }

    /// Adds a copied text (or brings it back to the top). Returns false when it is
    /// not kept (empty, huge or looks like a secret key) and the image files that
    /// fell out of the history.
    pub fn add_text(&mut self, text: &str, now: i64) -> (bool, Vec<String>) {
        if text.trim().is_empty() || text.len() > MAX_TEXT || looks_secret(text) {
            return (false, Vec::new());
        }
        if let Some(i) = self.entradas.iter().position(|e| e.text() == Some(text)) {
            let mut e = self.entradas.remove(i);
            e.cuando = now;
            self.entradas.insert(0, e);
            return (true, Vec::new());
        }
        let id = self.new_id();
        self.entradas.insert(
            0,
            Entry {
                id,
                content: Content::Texto {
                    texto: text.to_string(),
                },
                fijado: false,
                cuando: now,
            },
        );
        (true, self.trim())
    }

    /// Adds a copied picture already saved as `file`. Returns whether it is new (when
    /// false the caller deletes `file`: the same picture was already there) and the
    /// files that fell out.
    pub fn add_image(
        &mut self,
        file: &str,
        (w, h): (u32, u32),
        hash: u64,
        now: i64,
    ) -> (bool, Vec<String>) {
        let same = self
            .entradas
            .iter()
            .position(|e| matches!(&e.content, Content::Imagen { huella, .. } if *huella == hash));
        if let Some(i) = same {
            let mut e = self.entradas.remove(i);
            e.cuando = now;
            self.entradas.insert(0, e);
            return (false, Vec::new());
        }
        let id = self.new_id();
        self.entradas.insert(
            0,
            Entry {
                id,
                content: Content::Imagen {
                    archivo: file.to_string(),
                    ancho: w,
                    alto: h,
                    huella: hash,
                },
                fijado: false,
                cuando: now,
            },
        );
        (true, self.trim())
    }

    /// Keeps at most `MAX_ENTRIES` unpinned entries.
    fn trim(&mut self) -> Vec<String> {
        let mut seen = 0;
        let mut gone = Vec::new();
        self.entradas.retain(|e| {
            if e.fijado {
                return true;
            }
            seen += 1;
            if seen > MAX_ENTRIES {
                gone.extend(e.image_file().map(str::to_string));
                false
            } else {
                true
            }
        });
        gone
    }

    /// Removes unpinned entries older than `days` (0 = keep them). Returns the image
    /// files to delete.
    pub fn prune(&mut self, now: i64, days: u32) -> Vec<String> {
        if days == 0 {
            return Vec::new();
        }
        let limit = now - days as i64 * 86_400;
        let mut gone = Vec::new();
        self.entradas.retain(|e| {
            let keep = e.fijado || e.cuando >= limit;
            if !keep {
                gone.extend(e.image_file().map(str::to_string));
            }
            keep
        });
        gone
    }

    pub fn toggle_pin(&mut self, id: u64) {
        if let Some(e) = self.entradas.iter_mut().find(|e| e.id == id) {
            e.fijado = !e.fijado;
        }
    }

    /// Removes one entry; returns its image file, if any.
    pub fn remove(&mut self, id: u64) -> Option<String> {
        let i = self.entradas.iter().position(|e| e.id == id)?;
        self.entradas.remove(i).image_file().map(str::to_string)
    }

    /// Removes an entry holding exactly this text (a key pasted into Ajustes).
    pub fn forget_text(&mut self, text: &str) {
        self.entradas.retain(|e| e.text() != Some(text));
    }

    /// "Borrar lo no fijado".
    pub fn clear_unpinned(&mut self) -> Vec<String> {
        let gone = self
            .entradas
            .iter()
            .filter(|e| !e.fijado)
            .filter_map(|e| e.image_file().map(str::to_string))
            .collect();
        self.entradas.retain(|e| e.fijado);
        gone
    }

    /// Indexes of the entries shown for a tab and a search, in order.
    pub fn view(&self, tab: Tab, query: &str) -> Vec<usize> {
        let q = fold(query.trim());
        self.entradas
            .iter()
            .enumerate()
            .filter(|(_, e)| match tab {
                Tab::All => true,
                Tab::Texts => e.text().is_some(),
                Tab::Images => e.image_file().is_some(),
                Tab::Pinned => e.fijado,
            })
            .filter(|(_, e)| q.is_empty() || e.text().is_some_and(|t| fold(t).contains(&q)))
            .map(|(i, _)| i)
            .collect()
    }
}

/// Lowercase without accents, for searching.
pub fn fold(s: &str) -> String {
    s.chars()
        .flat_map(char::to_lowercase)
        .map(|c| match c {
            'á' | 'à' | 'ä' | 'â' => 'a',
            'é' | 'è' | 'ë' | 'ê' => 'e',
            'í' | 'ì' | 'ï' | 'î' => 'i',
            'ó' | 'ò' | 'ö' | 'ô' => 'o',
            'ú' | 'ù' | 'ü' | 'û' => 'u',
            other => other,
        })
        .collect()
}

/// Tokens of password managers and API keys: never kept, even if the app that
/// copied them did not mark them as private.
pub fn looks_secret(text: &str) -> bool {
    let t = text.trim();
    if t.len() < 20 || t.chars().any(char::is_whitespace) {
        return false;
    }
    const PREFIXES: [&str; 7] = [
        "sk-ant-",
        "sk-proj-",
        "ghp_",
        "gho_",
        "github_pat_",
        "xoxb-",
        "xoxp-",
    ];
    PREFIXES.iter().any(|p| t.starts_with(p))
}

/// A text that is just a colour: "#9B8CFF", "#FFF", "rgb(155, 140, 255)" or
/// "rgba(155,140,255,.5)".
pub fn parse_color(text: &str) -> Option<(u8, u8, u8)> {
    let t = text.trim();
    if let Some(hex) = t.strip_prefix('#') {
        if !hex.chars().all(|c| c.is_ascii_hexdigit()) {
            return None;
        }
        let v = u32::from_str_radix(hex, 16).ok()?;
        return match hex.len() {
            6 => Some(((v >> 16) as u8, (v >> 8) as u8, v as u8)),
            3 => {
                let d = |n: u32| ((n & 0xF) * 17) as u8;
                Some((d(v >> 8), d(v >> 4), d(v)))
            }
            _ => None,
        };
    }
    let lower = t.to_ascii_lowercase();
    let inner = lower
        .strip_prefix("rgba(")
        .or_else(|| lower.strip_prefix("rgb("))?
        .strip_suffix(')')?;
    let parts: Vec<&str> = inner.split(',').map(str::trim).collect();
    if parts.len() != 3 && parts.len() != 4 {
        return None;
    }
    let n = |s: &str| s.parse::<u8>().ok();
    Some((n(parts[0])?, n(parts[1])?, n(parts[2])?))
}

/// "#9B8CFF · RGB 155, 140, 255".
pub fn color_text((r, g, b): (u8, u8, u8)) -> String {
    format!("#{r:02X}{g:02X}{b:02X} · RGB {r}, {g}, {b}")
}

/// The first part of a text on one line, for the list.
pub fn preview(text: &str, max_chars: usize) -> String {
    let mut out = String::new();
    for (i, w) in text.split_whitespace().enumerate() {
        if i > 0 {
            out.push(' ');
        }
        out.push_str(w);
        if out.chars().count() >= max_chars {
            break;
        }
    }
    if out.chars().count() > max_chars {
        out = out.chars().take(max_chars).collect::<String>() + "…";
    }
    out
}

fn is_cjk(c: char) -> bool {
    matches!(c as u32,
        0x3000..=0x30FF | 0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0xF900..=0xFAFF | 0xFF00..=0xFFEF)
}

/// "Quitar saltos de línea": joins the lines with spaces, except between Japanese
/// characters, which never take one.
pub fn one_line(text: &str) -> String {
    let mut out = String::new();
    for line in text.lines().map(str::trim).filter(|l| !l.is_empty()) {
        if let (Some(a), Some(b)) = (out.chars().last(), line.chars().next())
            && !(is_cjk(a) && is_cjk(b))
        {
            out.push(' ');
        }
        out.push_str(line);
    }
    out
}

/// "ahora", "hace 5 min", "hace 2 h", "ayer", "hace 3 días".
pub fn ago(now: i64, then: i64) -> String {
    let s = (now - then).max(0);
    match s {
        0..60 => "ahora".into(),
        60..3600 => format!("hace {} min", s / 60),
        3600..86_400 => format!("hace {} h", s / 3600),
        86_400..172_800 => "ayer".into(),
        _ => format!("hace {} días", s / 86_400),
    }
}

/// FNV-1a, for picture fingerprints.
pub fn hash(bytes: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in bytes {
        h ^= *b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn texts_move_to_top_and_secrets_are_skipped() {
        let mut h = History::default();
        assert!(h.add_text("hola", 10).0);
        assert!(h.add_text("adiós", 20).0);
        assert!(h.add_text("hola", 30).0);
        assert_eq!(h.entradas.len(), 2);
        assert_eq!(h.entradas[0].text(), Some("hola"));
        assert_eq!(h.entradas[0].cuando, 30);
        assert!(!h.add_text("   ", 40).0);
        assert!(!h.add_text("sk-ant-api03-abcdefghijklmnopqrstuvwxyz", 40).0);
        assert_eq!(h.entradas.len(), 2);
    }

    #[test]
    fn old_unpinned_entries_go_and_images_are_returned() {
        let mut h = History::default();
        h.add_image("1.png", (10, 10), 7, 0);
        h.add_text("viejo", 0);
        h.add_text("fijado", 0);
        let id = h.entradas[0].id;
        h.toggle_pin(id);
        h.add_text("nuevo", 9 * 86_400);
        let gone = h.prune(9 * 86_400, 7);
        assert_eq!(gone, vec!["1.png".to_string()]);
        let texts: Vec<_> = h.entradas.iter().filter_map(|e| e.text()).collect();
        assert_eq!(texts, vec!["nuevo", "fijado"]);
        assert!(h.prune(100 * 86_400, 0).is_empty());
    }

    #[test]
    fn same_image_is_kept_once() {
        let mut h = History::default();
        assert!(h.add_image("a.png", (5, 5), 99, 0).0);
        h.add_text("x", 1);
        assert!(!h.add_image("b.png", (5, 5), 99, 2).0);
        assert_eq!(h.entradas.len(), 2);
        assert_eq!(h.entradas[0].image_file(), Some("a.png"));
    }

    #[test]
    fn history_is_capped() {
        let mut h = History::default();
        h.add_text("fijo", 0);
        let id = h.entradas[0].id;
        h.toggle_pin(id);
        for i in 0..MAX_ENTRIES + 5 {
            h.add_text(&format!("t{i}"), i as i64);
        }
        assert_eq!(h.entradas.len(), MAX_ENTRIES + 1);
        assert!(h.entradas.iter().any(|e| e.fijado));
    }

    #[test]
    fn tabs_and_search() {
        let mut h = History::default();
        h.add_text("twitch.tv/kyosumivt", 0);
        h.add_image("i.png", (1, 1), 1, 1);
        h.add_text("Canción", 2);
        h.toggle_pin(h.entradas[0].id);
        assert_eq!(h.view(Tab::All, "").len(), 3);
        assert_eq!(h.view(Tab::Texts, "").len(), 2);
        assert_eq!(h.view(Tab::Images, "").len(), 1);
        assert_eq!(h.view(Tab::Pinned, "").len(), 1);
        assert_eq!(h.view(Tab::All, "TWITCH"), vec![2]);
        assert_eq!(h.view(Tab::All, "cancion"), vec![0]);
    }

    #[test]
    fn colours() {
        assert_eq!(parse_color("#9B8CFF"), Some((155, 140, 255)));
        assert_eq!(parse_color(" #fff "), Some((255, 255, 255)));
        assert_eq!(parse_color("rgb(155, 140, 255)"), Some((155, 140, 255)));
        assert_eq!(parse_color("RGBA(1,2,3,.5)"), Some((1, 2, 3)));
        assert_eq!(parse_color("#12345"), None);
        assert_eq!(parse_color("hola #fff"), None);
        assert_eq!(parse_color("rgb(300, 0, 0)"), None);
        assert_eq!(color_text((155, 140, 255)), "#9B8CFF · RGB 155, 140, 255");
    }

    #[test]
    fn one_line_keeps_japanese_together() {
        assert_eq!(one_line("Hola\n  mundo\n\nfin"), "Hola mundo fin");
        assert_eq!(one_line("ミレイ\n今日も"), "ミレイ今日も");
        assert_eq!(one_line("Kyo\nミレイ"), "Kyo ミレイ");
    }

    #[test]
    fn previews_and_ages() {
        assert_eq!(preview("a\nb   c", 10), "a b c");
        assert_eq!(preview("abcdefghijkl", 5), "abcde…");
        assert_eq!(ago(100, 90), "ahora");
        assert_eq!(ago(1000, 400), "hace 10 min");
        assert_eq!(ago(10_000, 0), "hace 2 h");
        assert_eq!(ago(100_000, 0), "ayer");
        assert_eq!(ago(400_000, 0), "hace 4 días");
    }

    #[test]
    fn saves_and_loads() {
        let mut h = History::default();
        h.add_text("uno", 5);
        h.add_image("x.png", (3, 4), 8, 6);
        let back = History::from_json(&h.to_json());
        assert_eq!(back, h);
        assert_eq!(History::from_json("no es json"), History::default());
    }
}
