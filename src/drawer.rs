//! The drawer's own choices (`cajon.toml`): names the person gave to apps, and groups
//! of pinned apps. Apps are named by a key (their shell id, or their path). Pure logic,
//! tested on Linux.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Group {
    pub nombre: String,
    pub apps: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Prefs {
    /// key -> name chosen with a right click.
    #[serde(default)]
    pub nombres: BTreeMap<String, String>,
    #[serde(default, rename = "grupo")]
    pub grupos: Vec<Group>,
}

/// One tile of the pinned grid: an app (index into the pinned list) or a group.
#[derive(Clone, Debug, PartialEq)]
pub enum Tile {
    App(usize),
    Group(usize, Vec<usize>),
}

impl Prefs {
    pub fn from_toml(text: &str) -> Prefs {
        let mut p: Prefs = toml::from_str(text).unwrap_or_default();
        p.tidy();
        p
    }

    pub fn to_toml(&self) -> String {
        format!(
            "# Cajón de apps de SharkCustom: nombres propios y grupos.\n\n{}",
            toml::to_string(self).unwrap_or_default()
        )
    }

    /// Groups need two apps, and an app belongs to one group only.
    fn tidy(&mut self) {
        let mut seen = std::collections::HashSet::new();
        for g in &mut self.grupos {
            g.apps.retain(|k| seen.insert(k.clone()));
        }
        self.grupos.retain(|g| g.apps.len() >= 2);
    }

    pub fn name_for<'a>(&'a self, key: &str, default: &'a str) -> &'a str {
        self.nombres
            .get(key)
            .map(String::as_str)
            .filter(|s| !s.trim().is_empty())
            .unwrap_or(default)
    }

    /// Empty name: back to the app's own name.
    pub fn rename(&mut self, key: &str, name: &str) {
        let name = name.trim();
        if name.is_empty() {
            self.nombres.remove(key);
        } else {
            self.nombres
                .insert(key.to_string(), name.chars().take(40).collect());
        }
    }

    pub fn group_of(&self, key: &str) -> Option<usize> {
        self.grupos
            .iter()
            .position(|g| g.apps.iter().any(|k| k == key))
    }

    /// Drops app `what` onto `onto`: joins its group, or makes a new one. Returns the group.
    pub fn drop_on(&mut self, what: &str, onto: &str) -> Option<usize> {
        if what == onto {
            return None;
        }
        self.leave(what);
        let g = match self.group_of(onto) {
            Some(g) => {
                self.grupos[g].apps.push(what.to_string());
                g
            }
            None => {
                let n = self.grupos.len() + 1;
                self.grupos.push(Group {
                    nombre: format!("Grupo {n}"),
                    apps: vec![onto.to_string(), what.to_string()],
                });
                self.grupos.len() - 1
            }
        };
        Some(g)
    }

    /// Drops app `what` onto group `g`.
    pub fn drop_on_group(&mut self, what: &str, g: usize) {
        if self
            .grupos
            .get(g)
            .is_none_or(|x| x.apps.iter().any(|k| k == what))
        {
            return;
        }
        let name = self.grupos[g].nombre.clone();
        self.leave(what);
        if let Some(i) = self.grupos.iter().position(|x| x.nombre == name) {
            self.grupos[i].apps.push(what.to_string());
        }
    }

    /// Takes an app out of its group; a group left with one app goes away.
    pub fn leave(&mut self, key: &str) {
        for g in &mut self.grupos {
            g.apps.retain(|k| k != key);
        }
        self.grupos.retain(|g| g.apps.len() >= 2);
    }

    pub fn ungroup(&mut self, g: usize) {
        if g < self.grupos.len() {
            self.grupos.remove(g);
        }
    }

    pub fn rename_group(&mut self, g: usize, name: &str) {
        if let Some(x) = self.grupos.get_mut(g)
            && !name.trim().is_empty()
        {
            x.nombre = name.trim().chars().take(30).collect();
        }
    }

    /// The pinned grid: apps in their order; a group sits where its first member is.
    /// Members that are no longer pinned are ignored.
    pub fn tiles(&self, keys: &[String]) -> Vec<Tile> {
        let mut out = Vec::new();
        let mut placed = std::collections::HashSet::new();
        for (i, k) in keys.iter().enumerate() {
            match self.group_of(k) {
                None => out.push(Tile::App(i)),
                Some(g) if placed.insert(g) => {
                    let members: Vec<usize> = self.grupos[g]
                        .apps
                        .iter()
                        .filter_map(|m| keys.iter().position(|x| x == m))
                        .collect();
                    if members.len() >= 2 {
                        out.push(Tile::Group(g, members));
                    } else {
                        out.extend(members.into_iter().map(Tile::App));
                    }
                }
                Some(_) => {}
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn keys(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn groups_from_drops() {
        let mut p = Prefs::default();
        let k = keys(&["obs", "edge", "discord", "spotify"]);
        assert_eq!(p.drop_on("discord", "obs"), Some(0));
        p.drop_on("spotify", "discord");
        assert_eq!(
            p.tiles(&k),
            vec![Tile::Group(0, vec![0, 2, 3]), Tile::App(1)]
        );
        p.leave("obs");
        p.leave("discord");
        assert!(p.grupos.is_empty());
        assert_eq!(p.tiles(&k).len(), 4);
    }

    #[test]
    fn names_and_file() {
        let mut p = Prefs::default();
        p.rename("obs", "  Directo ");
        p.drop_on("edge", "obs");
        p.rename_group(0, "Stream");
        let back = Prefs::from_toml(&p.to_toml());
        assert_eq!(back, p);
        assert_eq!(back.name_for("obs", "OBS Studio"), "Directo");
        assert_eq!(back.name_for("edge", "Edge"), "Edge");
        p.rename("obs", "");
        assert_eq!(p.name_for("obs", "OBS Studio"), "OBS Studio");
        // A group whose other members were unpinned shows the app alone.
        assert_eq!(back.tiles(&keys(&["obs"])), vec![Tile::App(0)]);
    }
}
