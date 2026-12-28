//! New names for several files at once: what each will be called, what is wrong with
//! it and in which order to change them so that no name is ever taken.

use crate::model;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Mode {
    /// "Clip 1", "Clip 2"...
    Number,
    Replace,
    Add,
}

impl Mode {
    pub const ALL: [(Mode, &str); 3] = [
        (Mode::Number, "Numerar"),
        (Mode::Replace, "Cambiar texto"),
        (Mode::Add, "Añadir texto"),
    ];

    /// What its two fields are for.
    pub fn fields(self) -> [&'static str; 2] {
        match self {
            Mode::Number => ["Nombre", "Empezar en"],
            Mode::Replace => ["Buscar", "Cambiar por"],
            Mode::Add => ["Antes del nombre", "Después del nombre"],
        }
    }
}

/// Name and extension (with its dot); folders have none.
fn split(name: &str, dir: bool) -> (&str, &str) {
    match name.rfind('.') {
        Some(i) if i > 0 && !dir => name.split_at(i),
        _ => (name, ""),
    }
}

/// Changes every `a`, in capitals or not, for `b`.
fn replace(s: &str, a: &str, b: &str) -> String {
    let low = |c: char| c.to_lowercase().next().unwrap_or(c);
    let (s, a): (Vec<char>, Vec<char>) = (s.chars().collect(), a.chars().map(low).collect());
    let (mut out, mut i) = (String::new(), 0);
    while i < s.len() {
        let here = !a.is_empty()
            && i + a.len() <= s.len()
            && s[i..i + a.len()].iter().zip(&a).all(|(x, y)| low(*x) == *y);
        if here {
            out += b;
            i += a.len();
        } else {
            out.push(s[i]);
            i += 1;
        }
    }
    out
}

/// The new name of each (name, is it a folder). Extensions never change.
pub fn new_names(old: &[(String, bool)], mode: Mode, a: &str, b: &str) -> Vec<String> {
    // "01" asks for two figures; if not, all have as many as the last one.
    let b_number = b.trim();
    let first: u64 = b_number.parse().unwrap_or(1);
    let last = first.saturating_add(old.len().saturating_sub(1) as u64);
    let figures = last.to_string().len().max(b_number.len()).min(12);
    old.iter()
        .enumerate()
        .map(|(i, (name, dir))| {
            let (stem, ext) = split(name, *dir);
            let n = first.saturating_add(i as u64);
            match mode {
                Mode::Number if a.trim().is_empty() => format!("{n:0figures$}{ext}"),
                Mode::Number => format!("{} {n:0figures$}{ext}", a.trim()),
                Mode::Replace => format!("{}{ext}", replace(stem, a, b).trim()),
                Mode::Add => format!("{a}{stem}{b}{ext}").trim().to_string(),
            }
        })
        .collect()
}

fn key(p: &Path) -> String {
    p.to_string_lossy().to_lowercase()
}

/// Why each new name cannot be, if it cannot.
pub fn problems(
    pairs: &[(PathBuf, String)],
    exists: impl Fn(&Path) -> bool,
) -> Vec<Option<&'static str>> {
    let old: HashSet<String> = pairs.iter().map(|p| key(&p.0)).collect();
    let mut times: HashMap<String, usize> = HashMap::new();
    for (p, n) in pairs {
        *times.entry(key(&p.with_file_name(n))).or_default() += 1;
    }
    pairs
        .iter()
        .map(|(p, n)| {
            let to = p.with_file_name(n);
            let k = key(&to);
            // With a bad name, the rest makes no sense.
            model::name_problem(n)
                .or_else(|| (times[&k] > 1).then_some("Dos quedarían con el mismo nombre"))
                .or_else(|| {
                    (!old.contains(&k) && exists(&to)).then_some("Ya hay otro con este nombre")
                })
        })
        .collect()
}

/// The changes in an order in which every new name is free. When some swap their
/// names, a first round takes one of them out of the way.
pub fn rounds(pairs: &[(PathBuf, String)]) -> Vec<Vec<(PathBuf, String)>> {
    let todo: Vec<&(PathBuf, String)> = pairs
        .iter()
        .filter(|(p, n)| p.file_name().is_none_or(|o| o.to_string_lossy() != n[..]))
        .collect();
    let owner: HashMap<String, usize> = todo
        .iter()
        .enumerate()
        .map(|(i, p)| (key(&p.0), i))
        .collect();
    let next = |i: usize| {
        let to = key(&todo[i].0.with_file_name(&todo[i].1));
        owner.get(&to).copied().filter(|&j| j != i)
    };
    let mut done = vec![false; todo.len()];
    let (mut first, mut second) = (Vec::new(), Vec::new());
    for i in 0..todo.len() {
        if done[i] {
            continue;
        }
        // Each one waits for whoever has its new name.
        let mut chain = vec![i];
        done[i] = true;
        let mut circle = false;
        while let Some(j) = chain.last().and_then(|&l| next(l)) {
            if done[j] {
                circle = chain.contains(&j);
                break;
            }
            done[j] = true;
            chain.push(j);
        }
        let aside = if circle { chain.pop() } else { None };
        for &c in chain.iter().rev() {
            second.push(todo[c].clone());
        }
        if let Some(c) = aside {
            let (from, to) = todo[c];
            let name = format!(".sharkfiles-{}-{c}", std::process::id());
            first.push((from.clone(), name.clone()));
            second.push((from.with_file_name(name), to.clone()));
        }
    }
    [first, second]
        .into_iter()
        .filter(|r| !r.is_empty())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(mode: Mode, a: &str, b: &str) -> Vec<String> {
        let old = [
            ("Toma.final.MP4", false),
            ("toma 2.mov", false),
            ("v1.2", true),
        ];
        new_names(&old.map(|o| (o.0.to_string(), o.1)), mode, a, b)
    }

    #[test]
    fn new_ones() {
        assert_eq!(
            names(Mode::Number, "Clip", "1"),
            ["Clip 1.MP4", "Clip 2.mov", "Clip 3"]
        );
        assert_eq!(
            names(Mode::Number, "Clip", "01"),
            ["Clip 01.MP4", "Clip 02.mov", "Clip 03"]
        );
        assert_eq!(names(Mode::Number, "", "9"), ["09.MP4", "10.mov", "11"]);
        assert_eq!(
            names(Mode::Replace, "TOMA", "Año"),
            ["Año.final.MP4", "Año 2.mov", "v1.2"]
        );
        assert_eq!(names(Mode::Replace, "", "x")[0], "Toma.final.MP4");
        assert_eq!(
            names(Mode::Add, "A ", "_b"),
            ["A Toma.final_b.MP4", "A toma 2_b.mov", "A v1.2_b"]
        );
    }

    fn p(v: &[(&str, &str)]) -> Vec<(PathBuf, String)> {
        v.iter()
            .map(|(a, b)| (Path::new("/x").join(a), b.to_string()))
            .collect()
    }

    #[test]
    fn what_is_wrong() {
        let taken = |f: &Path| f.ends_with("c");
        let v = problems(
            &p(&[("a", "b"), ("b", "c"), ("d", "?"), ("e", "z"), ("f", "Z")]),
            taken,
        );
        assert!(v[0].is_none(), "b is moving away");
        assert!(v[1..].iter().all(Option::is_some), "{v:?}");
    }

    /// Runs the rounds on a pretend folder where a taken name is an error.
    fn play(pairs: &[(&str, &str)]) -> usize {
        let v = p(pairs);
        let mut disk: HashMap<PathBuf, PathBuf> =
            v.iter().map(|x| (x.0.clone(), x.0.clone())).collect();
        let r = rounds(&v);
        for (from, to) in r.iter().flatten() {
            let f = disk.remove(from).expect("it is there");
            assert!(disk.insert(from.with_file_name(to), f).is_none(), "taken");
        }
        for (old, new) in &v {
            assert_eq!(&disk[&old.with_file_name(new)], old);
        }
        r.len()
    }

    #[test]
    fn order() {
        assert_eq!(play(&[("1", "2"), ("2", "3"), ("3", "4")]), 1);
        assert_eq!(play(&[("4", "3"), ("3", "2"), ("2", "1")]), 1);
        assert_eq!(play(&[("a", "b"), ("b", "a")]), 2);
        assert_eq!(play(&[("a", "b"), ("b", "c"), ("c", "a"), ("d", "e")]), 2);
        assert_eq!(play(&[("a", "A")]), 1);
        assert_eq!(play(&[("a", "a")]), 0);
    }
}
