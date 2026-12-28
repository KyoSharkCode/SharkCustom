//! One-line text field (search and rename): text, caret and selection only.

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Field {
    text: Vec<char>,
    pub caret: usize,
    pub anchor: usize,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Move {
    Left,
    Right,
    WordLeft,
    WordRight,
    Home,
    End,
}

impl Field {
    pub fn new(text: &str, select: usize) -> Field {
        let text: Vec<char> = text.chars().collect();
        let caret = select.min(text.len());
        Field {
            text,
            caret,
            anchor: 0,
        }
    }
    pub fn text(&self) -> String {
        self.text.iter().collect()
    }
    pub fn is_empty(&self) -> bool {
        self.text.is_empty()
    }
    pub fn range(&self) -> std::ops::Range<usize> {
        self.caret.min(self.anchor)..self.caret.max(self.anchor)
    }
    pub fn selected(&self) -> String {
        self.text[self.range()].iter().collect()
    }
    /// Character position for a UTF-16 position.
    pub fn index_at(&self, u: u32) -> usize {
        let mut n = 0;
        for (i, c) in self.text.iter().enumerate() {
            if n >= u {
                return i;
            }
            n += c.len_utf16() as u32;
        }
        self.text.len()
    }
    pub fn insert(&mut self, s: &str) {
        let r = self.range();
        let new: Vec<char> = s.chars().filter(|c| !c.is_control()).collect();
        self.caret = r.start + new.len();
        self.anchor = self.caret;
        self.text.splice(r, new);
    }
    pub fn backspace(&mut self, word: bool) {
        if self.caret == self.anchor {
            self.go(if word { Move::WordLeft } else { Move::Left }, true);
        }
        self.insert("");
    }
    pub fn delete(&mut self) {
        if self.caret == self.anchor {
            self.go(Move::Right, true);
        }
        self.insert("");
    }
    pub fn select_all(&mut self) {
        self.anchor = 0;
        self.caret = self.text.len();
    }
    pub fn place(&mut self, i: usize, extend: bool) {
        self.caret = i.min(self.text.len());
        if !extend {
            self.anchor = self.caret;
        }
    }
    pub fn go(&mut self, m: Move, extend: bool) {
        let r = self.range();
        let i = match m {
            Move::Left if !extend && !r.is_empty() => r.start,
            Move::Right if !extend && !r.is_empty() => r.end,
            Move::Left => self.caret.saturating_sub(1),
            Move::Right => self.caret + 1,
            Move::Home => 0,
            Move::End => self.text.len(),
            Move::WordLeft => {
                let mut i = self.caret;
                while i > 0 && !self.text[i - 1].is_alphanumeric() {
                    i -= 1;
                }
                while i > 0 && self.text[i - 1].is_alphanumeric() {
                    i -= 1;
                }
                i
            }
            Move::WordRight => {
                let mut i = self.caret;
                while i < self.text.len() && self.text[i].is_alphanumeric() {
                    i += 1;
                }
                while i < self.text.len() && !self.text[i].is_alphanumeric() {
                    i += 1;
                }
                i
            }
        };
        self.place(i, extend);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typing_replaces_the_selection() {
        let mut f = Field::new("guion.txt", 5);
        assert_eq!(f.selected(), "guion");
        f.insert("voz");
        assert_eq!(f.text(), "voz.txt");
        f.backspace(false);
        assert_eq!(f.text(), "vo.txt");
        f.delete();
        assert_eq!(f.text(), "votxt");
    }

    #[test]
    fn moving_and_words() {
        let mut f = Field::new("caso del flan", 13);
        f.go(Move::End, false);
        f.backspace(true);
        assert_eq!(f.text(), "caso del ");
        f.go(Move::Home, true);
        f.insert("x\n");
        assert_eq!(f.text(), "x");
        f.go(Move::Right, false);
        assert_eq!(f.caret, 1);
    }

    #[test]
    fn utf16_positions() {
        let f = Field::new("a🦈b", 0);
        assert_eq!(f.index_at(3), 2);
    }
}
