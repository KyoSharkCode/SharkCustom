//! Alt+Tab choices: which card is marked as keys are pressed, and the grid's shape.
//! Pure logic (tested on Linux); the panel lives in `switcher.rs`.

/// Cards per row at most.
pub const COLS: usize = 4;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Move {
    /// Tab.
    Next,
    /// Shift+Tab.
    Prev,
    Left,
    Right,
    Up,
    Down,
}

/// Card marked when the panel opens: the window used before the current one.
pub fn first(n: usize, back: bool) -> usize {
    match (n, back) {
        (0 | 1, _) => 0,
        (_, false) => 1,
        (_, true) => n - 1,
    }
}

/// (columns, rows) for `n` cards.
pub fn grid(n: usize) -> (usize, usize) {
    let cols = n.clamp(1, COLS);
    (cols, n.div_ceil(cols).max(1))
}

/// The marked card after a key. Tab and Shift+Tab wrap around; the arrows move on
/// the grid (and wrap along a row or a column).
pub fn step(sel: usize, n: usize, m: Move) -> usize {
    if n == 0 {
        return 0;
    }
    let sel = sel.min(n - 1);
    let (cols, rows) = grid(n);
    let (r, c) = (sel / cols, sel % cols);
    match m {
        Move::Next | Move::Right => (sel + 1) % n,
        Move::Prev | Move::Left => (sel + n - 1) % n,
        Move::Down => {
            let below = (r + 1) * cols + c;
            if below < n { below } else { c }
        }
        Move::Up => {
            if r > 0 {
                sel - cols
            } else {
                // Last row that has this column.
                let mut last = (rows - 1) * cols + c;
                if last >= n {
                    last -= cols;
                }
                last
            }
        }
    }
}

/// The marked card after the marked window was closed and `n` are left.
pub fn after_close(sel: usize, n: usize) -> usize {
    if n == 0 { 0 } else { sel.min(n - 1) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn opens_on_the_previous_window() {
        assert_eq!(first(0, false), 0);
        assert_eq!(first(1, false), 0);
        assert_eq!(first(5, false), 1);
        assert_eq!(first(5, true), 4);
    }

    #[test]
    fn tab_wraps() {
        assert_eq!(step(4, 5, Move::Next), 0);
        assert_eq!(step(0, 5, Move::Prev), 4);
        assert_eq!(step(9, 5, Move::Next), 0);
        assert_eq!(step(0, 0, Move::Next), 0);
    }

    #[test]
    fn arrows_move_on_the_grid() {
        // 6 cards: row 0 = 0..4, row 1 = 4, 5.
        assert_eq!(grid(6), (4, 2));
        assert_eq!(grid(2), (2, 1));
        assert_eq!(step(1, 6, Move::Down), 5);
        assert_eq!(step(2, 6, Move::Down), 2);
        assert_eq!(step(5, 6, Move::Up), 1);
        assert_eq!(step(1, 6, Move::Up), 5);
        assert_eq!(step(3, 6, Move::Up), 3);
    }

    #[test]
    fn closing_keeps_a_card_marked() {
        assert_eq!(after_close(4, 4), 3);
        assert_eq!(after_close(1, 4), 1);
        assert_eq!(after_close(0, 0), 0);
    }
}
