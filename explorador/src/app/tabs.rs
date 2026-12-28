//! Tabs: each pane keeps the folders of the ones that are not in front.

use super::*;

/// More than these do not fit in a pane.
pub const MOST: usize = 12;

/// A tab that is not in front. The one that is lives in its pane.
#[derive(Default)]
pub struct Tab {
    pub path: PathBuf,
    back: Vec<PathBuf>,
    forward: Vec<PathBuf>,
    scroll: f32,
}

impl Pane {
    /// The folders of all its tabs, in order.
    pub fn tab_paths(&self) -> Vec<PathBuf> {
        if self.tabs.is_empty() {
            return vec![self.path.clone()];
        }
        let each = self.tabs.iter().enumerate();
        each.map(|(i, t)| if i == self.tab { &self.path } else { &t.path })
            .cloned()
            .collect()
    }
}

impl App {
    /// Opens a folder in a new tab, in front or behind.
    pub fn new_tab(&mut self, pane: usize, path: PathBuf, front: bool) {
        let p = &mut self.panes[pane];
        if p.tabs.is_empty() {
            p.tabs.push(Tab::default());
            p.tab = 0;
        }
        if p.tabs.len() >= MOST {
            self.say("Ya no caben más pestañas: cierra alguna", false);
            return;
        }
        p.tabs.push(Tab {
            path,
            ..Default::default()
        });
        if front {
            let last = p.tabs.len() - 1;
            self.show_tab(pane, last);
        }
        self.redraw();
    }

    pub fn show_tab(&mut self, pane: usize, i: usize) {
        self.active = pane;
        let p = &mut self.panes[pane];
        if i == p.tab || i >= p.tabs.len() {
            return;
        }
        p.tabs[p.tab] = Tab {
            path: p.path.clone(),
            back: std::mem::take(&mut p.back),
            forward: std::mem::take(&mut p.forward),
            scroll: p.scroll,
        };
        self.bring(pane, i);
    }

    /// Puts the folder of a tab in its pane.
    fn bring(&mut self, pane: usize, i: usize) {
        let p = &mut self.panes[pane];
        let t = std::mem::take(&mut p.tabs[i]);
        p.tab = i;
        p.weigh = None;
        self.go(pane, t.path, false);
        let p = &mut self.panes[pane];
        (p.back, p.forward) = (t.back, t.forward);
        p.then_scroll = Some(t.scroll);
    }

    pub fn close_tab(&mut self, pane: usize, i: usize) {
        let p = &mut self.panes[pane];
        if p.tabs.len() < 2 || i >= p.tabs.len() {
            return;
        }
        p.tabs.remove(i);
        if i < p.tab {
            p.tab -= 1;
        } else if i == p.tab {
            let next = i.min(p.tabs.len() - 1);
            self.bring(pane, next);
        }
        self.redraw();
    }

    /// The next one, or the one before, going round.
    pub fn turn_tab(&mut self, back: bool) {
        let p = self.pane();
        let (i, n) = (p.tab, p.tabs.len());
        if n > 1 {
            let i = if back { i + n - 1 } else { i + 1 } % n;
            self.show_tab(self.active, i);
        }
    }

    /// A folder that comes from outside: its tab, if it is open, or a new one.
    pub fn open_outside(&mut self, path: PathBuf) {
        let pane = self.active;
        self.quick = None;
        self.panel = Panel::None;
        let open = self.panes[pane].tab_paths();
        match open.iter().position(|p| model::same_path(p, &path)) {
            Some(i) => self.show_tab(pane, i),
            None if open.len() >= MOST => self.go(pane, path, true),
            None => self.new_tab(pane, path, true),
        }
    }

    /// For the next time. Only the main pane keeps them.
    pub fn remember_tabs(&mut self) {
        let p = &self.panes[0];
        let v = p.tab_paths();
        self.set.pestana = p.tab;
        self.set.pestanas = if v.len() > 1 { v } else { Vec::new() };
    }

    pub fn restore_tabs(&mut self) {
        let (v, front) = (self.set.pestanas.clone(), self.set.pestana);
        if v.len() < 2 || front >= v.len() {
            return;
        }
        let p = &mut self.panes[0];
        p.tabs = v
            .into_iter()
            .take(MOST)
            .map(|path| Tab {
                path,
                ..Default::default()
            })
            .collect();
        p.tab = front.min(p.tabs.len() - 1);
    }

    /// A drive is going away, or has gone: nothing of ours stays on it.
    pub fn leave_drive(&mut self, drive: &Path) {
        let on = |p: &Path| model::same_path(p, drive) || model::is_inside(p, drive);
        let home = self.places.iter().map(|p| p.2.clone());
        let home = home
            .chain(["C:\\".into()])
            .find(|p| !on(p))
            .unwrap_or_default();
        for i in 0..2 {
            let p = &mut self.panes[i];
            for t in 0..p.tabs.len() {
                if t != p.tab && on(&p.tabs[t].path) {
                    p.tabs[t] = Tab {
                        path: home.clone(),
                        ..Default::default()
                    };
                }
            }
            p.back.retain(|x| !on(x));
            p.forward.retain(|x| !on(x));
            if on(&p.path) {
                p.weigh = None;
                self.go(i, home.clone(), false);
            }
        }
        if self.quick.as_ref().is_some_and(|q| on(&q.entry.path)) {
            self.quick = None;
        }
    }
}
