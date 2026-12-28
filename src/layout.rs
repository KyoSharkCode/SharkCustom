//! Decides, for every monitor, whether it gets a bar and on which edge.
//! Pure logic so it can be tested with real monitor arrangements.

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mode {
    Visible,
    Hidden,
    Off,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Edge {
    Left,
    Right,
    Bottom,
}

#[derive(Clone, Debug)]
pub struct MonInfo {
    pub name: String,
    /// left, top, right, bottom
    pub rect: (i32, i32, i32, i32),
    pub primary: bool,
    pub tablet: bool,
}

pub fn parse_edge(s: &str) -> Option<Edge> {
    match s.trim().to_lowercase().as_str() {
        "izquierda" => Some(Edge::Left),
        "derecha" => Some(Edge::Right),
        "abajo" => Some(Edge::Bottom),
        _ => None,
    }
}

pub fn parse_mode(s: &str) -> Option<Mode> {
    match s.trim().to_lowercase().as_str() {
        "visible" => Some(Mode::Visible),
        "oculta" => Some(Mode::Hidden),
        "sin_barra" | "sin barra" | "ninguna" => Some(Mode::Off),
        _ => None,
    }
}

pub fn edge_name(e: Edge) -> &'static str {
    match e {
        Edge::Left => "izquierda",
        Edge::Right => "derecha",
        Edge::Bottom => "abajo",
    }
}

pub fn mode_name(m: Mode) -> &'static str {
    match m {
        Mode::Visible => "visible",
        Mode::Hidden => "oculta",
        Mode::Off => "sin_barra",
    }
}

/// True when another monitor touches `m` along `edge`, so the mouse would cross
/// over instead of stopping there.
pub fn edge_shared(m: &MonInfo, all: &[MonInfo], edge: Edge) -> bool {
    let (l, t, r, b) = m.rect;
    all.iter().filter(|o| o.name != m.name).any(|o| {
        let (ol, ot, or, ob) = o.rect;
        match edge {
            Edge::Left => or == l && ot < b && ob > t,
            Edge::Right => ol == r && ot < b && ob > t,
            Edge::Bottom => ot == b && ol < r && or > l,
        }
    })
}

/// Automatic choice: main monitor visible on the preferred edge; tablets without a bar;
/// the rest visible too, on their first outer edge (left, then right, then bottom).
/// Only a monitor with no outer edge at all gets the hidden bar with a tab.
pub fn auto_layout(mons: &[MonInfo], main_edge: Edge) -> Vec<(Mode, Edge)> {
    mons.iter()
        .map(|m| {
            if m.primary {
                (Mode::Visible, main_edge)
            } else if m.tablet {
                (Mode::Off, Edge::Left)
            } else {
                [Edge::Left, Edge::Right, Edge::Bottom]
                    .into_iter()
                    .find(|e| !edge_shared(m, mons, *e))
                    .map(|e| (Mode::Visible, e))
                    .unwrap_or((Mode::Off, Edge::Left))
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mon(name: &str, rect: (i32, i32, i32, i32), primary: bool, tablet: bool) -> MonInfo {
        MonInfo {
            name: name.into(),
            rect,
            primary,
            tablet,
        }
    }

    /// Kyo's desk: 2 portrait on the left (higher), 3 main in the middle,
    /// 1 on the right, 4 a pen display under the main one.
    #[test]
    fn kyos_three_monitors_and_tablet() {
        let mons = vec![
            mon("1", (2560, 0, 4480, 1080), false, false),
            mon("2", (-1080, -900, 0, 1020), false, false),
            mon("3", (0, 0, 2560, 1440), true, false),
            mon("4", (0, 1440, 2560, 2880), false, true),
        ];
        let l = auto_layout(&mons, Edge::Left);
        assert_eq!(
            l[0],
            (Mode::Visible, Edge::Right),
            "right monitor uses its outer edge"
        );
        assert_eq!(
            l[1],
            (Mode::Visible, Edge::Left),
            "portrait monitor keeps the left edge"
        );
        assert_eq!(
            l[2],
            (Mode::Visible, Edge::Left),
            "main monitor stays visible on the left"
        );
        assert_eq!(l[3].0, Mode::Off, "pen display gets no bar");
    }

    #[test]
    fn shared_edges_need_overlap() {
        let a = mon("a", (0, 0, 100, 100), true, false);
        let b = mon("b", (100, 200, 200, 300), false, false);
        assert!(
            !edge_shared(&b, &[a.clone(), b.clone()], Edge::Left),
            "corner-only contact is not a shared edge"
        );
        let c = mon("c", (100, 50, 200, 150), false, false);
        assert!(edge_shared(&c, &[a, c.clone()], Edge::Left));
    }

    #[test]
    fn names_parse() {
        assert_eq!(parse_edge("Derecha"), Some(Edge::Right));
        assert_eq!(parse_mode("oculta"), Some(Mode::Hidden));
        assert_eq!(parse_mode("x"), None);
    }
}
