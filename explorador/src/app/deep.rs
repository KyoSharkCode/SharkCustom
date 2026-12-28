//! What looks inside the folders of a folder: the search and the sizes. Both run
//! only while somebody waits for them, and leaving the folder stops them.

use super::*;
use crate::scan::{self, Leash, Sizes};

/// A search in the folders inside.
pub struct Hunt {
    pub seq: u64,
    /// While it runs.
    pub leash: Option<Leash>,
    /// There were too many.
    pub cut: bool,
}

/// What everything takes.
pub struct Weigh {
    /// The folder that was added up; going into one inside keeps the sums.
    root: PathBuf,
    pub seq: u64,
    pub leash: Option<Leash>,
    /// By lower-case path.
    sizes: HashMap<String, u64>,
    pub unread: usize,
}

impl Weigh {
    pub fn of(&self, p: &Path) -> Option<u64> {
        self.sizes.get(&settings::key(p)).copied()
    }

    /// Whether the folders in `p` have been added up already.
    fn knows(&self, p: &Path) -> bool {
        let under = p.strip_prefix(&self.root);
        self.leash.is_none() && under.is_ok_and(|u| u.components().count() < scan::DEPTH)
    }
}

impl App {
    /// The search field changed: filters now and looks further on its own.
    pub fn search_changed(&mut self) {
        let i = self.active;
        let id = self.next_seq();
        let hidden = self.set.ver_ocultos;
        let p = &mut self.panes[i];
        p.scroll = 0.0;
        p.deep.clear();
        p.hunt = None;
        let query = p.query.text().trim().to_string();
        if !query.is_empty() {
            p.weigh = None;
        }
        // One letter would find almost everything.
        if query.chars().count() > 1 {
            let mut roots = vec![p.path.clone()];
            if p.everywhere {
                roots.extend(self.drives.iter().map(|d| d.path.clone()));
                roots.dedup_by(|a, b| model::same_path(a, b));
                // The folder on screen is in one of the drives.
                if roots.len() > 1 {
                    roots.remove(0);
                }
            }
            let at = (i, id);
            let leash = worker::search_async(&self.mail, at, roots, p.path.clone(), query, hidden);
            p.hunt = Some(Hunt {
                seq: id,
                leash: Some(leash),
                cut: false,
            });
        }
        self.arrange(i);
        self.redraw();
    }

    pub fn search_everywhere(&mut self, pane: usize, on: bool) {
        self.active = pane;
        self.panes[pane].everywhere = on;
        self.search_changed();
    }

    pub fn found(&mut self, pane: usize, seq: u64, mut v: Vec<Entry>, end: Option<bool>) {
        let p = &mut self.panes[pane];
        let Some(h) = p.hunt.as_mut().filter(|h| h.seq == seq) else {
            return;
        };
        if let Some(cut) = end {
            h.leash = None;
            h.cut = cut;
        }
        if !v.is_empty() {
            p.deep.append(&mut v);
            self.arrange(pane);
        }
    }

    /// Where a result of the search is, if it is not right in the folder.
    pub fn place_of(&self, pane: usize, e: &Entry) -> Option<String> {
        let (here, dir) = (&self.panes[pane].path, e.path.parent()?);
        if self.panes[pane].deep.is_empty() || model::same_path(dir, here) {
            return None;
        }
        let near = dir.strip_prefix(here).unwrap_or(dir);
        Some(near.to_string_lossy().into_owned())
    }

    /// Goes to the folder of a file and leaves it selected.
    pub fn reveal_file(&mut self, p: PathBuf) {
        if let Some(d) = p.parent().map(Path::to_path_buf) {
            self.go(self.active, d, true);
            self.pane().select = Some((p, false));
        }
    }

    /// Shows what takes the most space in a folder.
    pub fn weigh(&mut self, pane: usize, path: PathBuf) {
        self.active = pane;
        let id = self.next_seq();
        let p = &mut self.panes[pane];
        let leash = worker::sizes_async(&self.mail, pane, id, path.clone());
        p.weigh = Some(Weigh {
            root: path.clone(),
            seq: id,
            leash: Some(leash),
            sizes: HashMap::new(),
            unread: 0,
        });
        p.scroll = 0.0;
        if model::same_path(&p.path, &path) {
            if !p.query.is_empty() {
                self.panes[pane].query = Field::default();
                self.panes[pane].deep.clear();
                self.panes[pane].hunt = None;
            }
            self.arrange(pane);
        } else {
            self.go(pane, path, true);
        }
        self.redraw();
    }

    /// The pane went to another folder with the sizes in sight.
    pub fn weigh_again(&mut self, pane: usize) {
        let p = &self.panes[pane];
        let Some(w) = &p.weigh else { return };
        if !w.knows(&p.path) && !model::same_path(&w.root, &p.path) {
            self.weigh(pane, p.path.clone());
        }
    }

    pub fn end_weigh(&mut self, pane: usize) {
        self.panes[pane].weigh = None;
        self.arrange(pane);
    }

    pub fn weighed(&mut self, pane: usize, seq: u64, s: Sizes, end: bool) {
        let p = &mut self.panes[pane];
        let Some(w) = p.weigh.as_mut().filter(|w| w.seq == seq) else {
            return;
        };
        w.unread = s.unread;
        w.sizes
            .extend(s.folders.iter().map(|f| (settings::key(&f.0), f.1)));
        if end {
            w.leash = None;
        }
        self.arrange(pane);
    }
}
