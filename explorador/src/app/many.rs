//! New names for several files at once, seen before they are used.

use super::*;
use crate::batch::{self, Mode};

pub struct Many {
    pub mode: Mode,
    pub fields: [Field; 2],
    pub focus: usize,
    /// Set by the drawing code.
    pub boxes: [Rect; 2],
    pub scroll: f32,
    pub old: Vec<PathBuf>,
    kinds: Vec<bool>,
    pub new: Vec<String>,
    pub bad: Vec<Option<&'static str>>,
}

impl Many {
    fn start(mode: Mode) -> [Field; 2] {
        match mode {
            Mode::Number => [Field::default(), Field::new("1", 1)],
            _ => Default::default(),
        }
    }

    pub fn name(p: &Path) -> String {
        p.file_name().unwrap_or_default().to_string_lossy().into()
    }

    fn update(&mut self) {
        let old = self.old.iter().zip(&self.kinds);
        let old: Vec<(String, bool)> = old.map(|(p, d)| (Many::name(p), *d)).collect();
        let [a, b] = [self.fields[0].text(), self.fields[1].text()];
        self.new = if self.mode == Mode::Number && a.trim().is_empty() {
            // Nothing written yet.
            old.into_iter().map(|o| o.0).collect()
        } else {
            batch::new_names(&old, self.mode, &a, &b)
        };
        self.bad = batch::problems(&self.pairs(), |p| p.exists());
    }

    fn pairs(&self) -> Vec<(PathBuf, String)> {
        self.old.iter().cloned().zip(self.new.clone()).collect()
    }

    pub fn changes(&self) -> usize {
        let each = self.old.iter().zip(&self.new);
        each.filter(|(p, n)| Many::name(p) != **n).count()
    }

    pub fn ready(&self) -> bool {
        self.changes() > 0 && self.bad.iter().all(Option::is_none)
    }
}

impl App {
    pub fn rename_many(&mut self) {
        let v = self.selected();
        let mut m = Many {
            mode: Mode::Number,
            fields: Many::start(Mode::Number),
            focus: 0,
            boxes: Default::default(),
            scroll: 0.0,
            kinds: v.iter().map(Entry::is_dir).collect(),
            old: v.into_iter().map(|e| e.path).collect(),
            new: Vec::new(),
            bad: Vec::new(),
        };
        m.update();
        self.search_focus = false;
        self.panel = Panel::Many(Box::new(m));
    }

    pub fn many(&mut self) -> Option<&mut Many> {
        match &mut self.panel {
            Panel::Many(m) => Some(m),
            _ => None,
        }
    }

    pub fn many_mode(&mut self, mode: Mode) {
        if let Some(m) = self.many()
            && m.mode != mode
        {
            m.mode = mode;
            m.fields = Many::start(mode);
            m.focus = 0;
            m.update();
        }
    }

    pub fn many_changed(&mut self) {
        if let Some(m) = self.many() {
            m.update();
        }
    }

    pub fn many_apply(&mut self) {
        let Some(m) = self.many().filter(|m| m.ready()) else {
            return;
        };
        let v = m.pairs();
        self.panel = Panel::None;
        self.start(Op::RenameMany(v));
    }
}
