//! Line icons as SVG path data (24×24) and the small parser that reads them.

pub const FOLDER: &str =
    "M3 7a2 2 0 0 1 2-2h4l2 2.5h8a2 2 0 0 1 2 2V17a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2Z";
pub const HOME: &str = "M4 11l8-7 8 7v8a1 1 0 0 1-1 1h-4v-6H9v6H5a1 1 0 0 1-1-1Z";
pub const DESK: &str = "M3 5h18v11H3ZM9 20h6M12 16v4";
pub const DOWN: &str = "M12 4v11M7 11l5 5 5-5M5 20h14";
pub const DOC: &str = "M7 3h7l4 4v14H7ZM14 3v4h4M10 12h5M10 16h5";
pub const IMAGE: &str = "M4 5h16v14H4ZM4 16l5-5 4 4 3-3 4 4M15.5 9h.01";
pub const VIDEO: &str = "M4 6h11v12H4ZM15 10l5-3v10l-5-3";
pub const AUDIO: &str = "M9 18V6l10-2v12M9 18a2.5 2.5 0 1 1-5 0 2.5 2.5 0 0 1 5 0ZM19 16a2.5 2.5 0 1 1-5 0 2.5 2.5 0 0 1 5 0Z";
pub const FILM: &str = "M4 5h16v14H4ZM8 5v14M16 5v14M4 12h4M16 12h4";
pub const STAR: &str = "M12 4l2.4 5 5.6.7-4.1 3.8 1.1 5.5-5-2.8-5 2.8 1.1-5.5L4 9.7l5.6-.7Z";
pub const LIVE: &str = "M12 12h.01M8.5 8.5a5 5 0 0 0 0 7M15.5 8.5a5 5 0 0 1 0 7M5.6 5.6a9 9 0 0 0 0 12.8M18.4 5.6a9 9 0 0 1 0 12.8";
pub const DAGGER: &str = "M19 4l-9 9M19 4l-1 5-7 6-3-3 6-7ZM6 12l6 6M8.5 15.5L5 19";
pub const BOOK: &str = "M12 7c-2-2-5-2-8-2v13c3 0 6 0 8 2 2-2 5-2 8-2V5c-3 0-6 0-8 2ZM12 7v13";
pub const GAME: &str = "M7 8h10a4 4 0 0 1 4 4v2a3 3 0 0 1-5.4 1.8L15 15H9l-.6.8A3 3 0 0 1 3 14v-2a4 4 0 0 1 4-4ZM8 10.5v3M6.5 12h3M16 11h.01M17.5 13h.01";
pub const HEART: &str = "M12 20C5 15 4 12 4 9.5A4 4 0 0 1 12 8a4 4 0 0 1 8 1.5C20 12 19 15 12 20Z";
pub const PIN: &str = "M9 4h6l-1 6 3 3H7l3-3ZM12 13v7";
pub const TRASH: &str = "M5 7h14M9 7V4h6v3M7 7l1 13h8l1-13M10.5 11v5M13.5 11v5";
pub const ZIP: &str = "M6 3h12v18H6ZM12 3v2M12 7v2M12 11v2M10.5 15h3v3h-3Z";
pub const FILE: &str = "M7 3h7l4 4v14H7ZM14 3v4h4";
pub const APP: &str = "M4 5h16v14H4ZM4 9h16M7 7h.01";
pub const BACK: &str = "M15 5l-7 7 7 7";
pub const FORWARD: &str = "M9 5l7 7-7 7";
pub const SEARCH: &str = "M17.5 11a6.5 6.5 0 1 1-13 0 6.5 6.5 0 0 1 13 0ZM16 16l4.5 4.5";
pub const GRID: &str = "M4 4h6v6H4ZM14 4h6v6h-6ZM4 14h6v6H4ZM14 14h6v6h-6Z";
pub const LIST: &str = "M4 6h16M4 12h16M4 18h16";
pub const DUAL: &str = "M4 5h16v14H4ZM12 5v14";
pub const MIN: &str = "M5 12h14";
pub const MAX: &str = "M5 5h14v14H5Z";
pub const RESTORE: &str = "M5 8h11v11H5ZM8 8V5h11v11h-3";
pub const CLOSE: &str = "M6 6l12 12M18 6L6 18";
pub const ADD: &str = "M12 5v14M5 12h14";
pub const EJECT: &str = "M12 5l7 8H5ZM5 18h14";
pub const CHECK: &str = "M5 12.500l4.5 4.500L19 7.5";
pub const PAUSE: &str = "M7.5 6h3v12h-3ZM13.5 6h3v12h-3Z";
pub const SPEAKER: &str =
    "M4 9.5v5h3.5l4.5 4v-13l-4.5 4ZM15.5 9a4.2 4.2 0 0 1 0 6M18 6.5a8 8 0 0 1 0 11";
pub const MUTE: &str = "M4 9.5v5h3.5l4.5 4v-13l-4.5 4ZM16 9.5l5 5M21 9.5l-5 5";
pub const PLAY: &str = "M9 6l10 6-10 6Z";

/// Symbols a folder can wear: (id, name, icon).
pub const SYMBOLS: [(&str, &str, &str); 14] = [
    ("", "Ninguno", ""),
    ("film", "Película", FILM),
    ("image", "Imagen", IMAGE),
    ("audio", "Música", AUDIO),
    ("live", "Directo", LIVE),
    ("star", "Estrella", STAR),
    ("heart", "Corazón", HEART),
    ("game", "Mando", GAME),
    ("dagger", "Puñal", DAGGER),
    ("book", "Libro", BOOK),
    ("doc", "Hoja", DOC),
    ("down", "Descarga", DOWN),
    ("home", "Casa", HOME),
    ("pin", "Chincheta", PIN),
];

pub fn symbol(id: &str) -> &'static str {
    SYMBOLS.iter().find(|s| s.0 == id).map_or("", |s| s.2)
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Cmd {
    Move(f32, f32),
    Line(f32, f32),
    Cubic([f32; 6]),
    /// rx, ry, rotation, large arc, clockwise, x, y.
    Arc(f32, f32, f32, bool, bool, f32, f32),
    Close,
}

/// Reads SVG path data (M L H V C A Z, absolute and relative).
pub fn parse(d: &str) -> Vec<Cmd> {
    let b = d.as_bytes();
    let mut i = 0;
    let mut out = Vec::new();
    let (mut x, mut y, mut sx, mut sy) = (0.0f32, 0.0f32, 0.0f32, 0.0f32);
    let mut op = b'M';
    let skip = |i: &mut usize| {
        while *i < b.len() && (b[*i] == b' ' || b[*i] == b',') {
            *i += 1;
        }
    };
    let num = |i: &mut usize, flag: bool| -> f32 {
        skip(i);
        let start = *i;
        if flag {
            *i += 1;
        } else {
            let mut dot = false;
            if *i < b.len() && b[*i] == b'-' {
                *i += 1;
            }
            while *i < b.len() && (b[*i].is_ascii_digit() || (b[*i] == b'.' && !dot)) {
                dot |= b[*i] == b'.';
                *i += 1;
            }
        }
        d.get(start..*i).and_then(|s| s.parse().ok()).unwrap_or(0.0)
    };
    loop {
        skip(&mut i);
        if i >= b.len() {
            return out;
        }
        if b[i].is_ascii_alphabetic() {
            op = b[i];
            i += 1;
        }
        let start = i;
        let rel = op.is_ascii_lowercase();
        let (ox, oy) = if rel { (x, y) } else { (0.0, 0.0) };
        match op.to_ascii_uppercase() {
            b'M' => {
                (x, y) = (ox + num(&mut i, false), oy + num(&mut i, false));
                (sx, sy) = (x, y);
                out.push(Cmd::Move(x, y));
                op = if rel { b'l' } else { b'L' };
            }
            b'L' => {
                (x, y) = (ox + num(&mut i, false), oy + num(&mut i, false));
                out.push(Cmd::Line(x, y));
            }
            b'H' => {
                x = ox + num(&mut i, false);
                out.push(Cmd::Line(x, y));
            }
            b'V' => {
                y = oy + num(&mut i, false);
                out.push(Cmd::Line(x, y));
            }
            b'C' => {
                let mut v = [0.0; 6];
                for (k, p) in v.iter_mut().enumerate() {
                    *p = num(&mut i, false) + if k % 2 == 0 { ox } else { oy };
                }
                (x, y) = (v[4], v[5]);
                out.push(Cmd::Cubic(v));
            }
            b'A' => {
                let (rx, ry, rot) = (num(&mut i, false), num(&mut i, false), num(&mut i, false));
                let (large, sweep) = (num(&mut i, true) != 0.0, num(&mut i, true) != 0.0);
                (x, y) = (ox + num(&mut i, false), oy + num(&mut i, false));
                out.push(Cmd::Arc(rx, ry, rot, large, sweep, x, y));
            }
            b'Z' => {
                (x, y) = (sx, sy);
                out.push(Cmd::Close);
                continue;
            }
            _ => return out,
        }
        if i == start {
            return out; // Malformed data: never loop forever.
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn relative_and_compact_numbers() {
        assert_eq!(
            parse("M12 4l2.4 5 5.6.7Z"),
            [
                Cmd::Move(12.0, 4.0),
                Cmd::Line(14.4, 9.0),
                Cmd::Line(20.0, 9.7),
                Cmd::Close
            ]
        );
        assert_eq!(
            parse("M3 7a2 2 0 0 1 2-2")[1],
            Cmd::Arc(2.0, 2.0, 0.0, false, true, 5.0, 5.0)
        );
    }

    #[test]
    fn every_icon_stays_in_its_box() {
        let all = [
            FOLDER, DESK, VIDEO, TRASH, ZIP, FILE, APP, BACK, FORWARD, SEARCH, GRID, LIST, DUAL,
            MIN, MAX, RESTORE, CLOSE, CHECK, PLAY,
        ];
        for d in all.into_iter().chain(SYMBOLS.iter().map(|s| s.2)) {
            let v = parse(d);
            assert!(d.is_empty() || v.len() > 1, "{d}");
            for c in v {
                let (x, y) = match c {
                    Cmd::Move(x, y) | Cmd::Line(x, y) | Cmd::Arc(.., x, y) => (x, y),
                    Cmd::Cubic(p) => (p[4], p[5]),
                    Cmd::Close => continue,
                };
                assert!(
                    (0.0..=24.0).contains(&x) && (0.0..=24.0).contains(&y),
                    "{d}"
                );
            }
        }
    }

    #[test]
    fn bad_data_ends() {
        parse("M x y");
        parse("L");
        parse("M1 1 Q3");
    }
}
