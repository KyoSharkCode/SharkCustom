//! Launcher search: ranks app names against what the user typed. Pure logic, tested.

/// Lowercase and without accents, so "configuracion" finds "Configuración".
pub fn normalize(s: &str) -> String {
    s.chars()
        .flat_map(char::to_lowercase)
        .map(|c| match c {
            'á' | 'à' | 'ä' | 'â' | 'ã' => 'a',
            'é' | 'è' | 'ë' | 'ê' => 'e',
            'í' | 'ì' | 'ï' | 'î' => 'i',
            'ó' | 'ò' | 'ö' | 'ô' | 'õ' => 'o',
            'ú' | 'ù' | 'ü' | 'û' => 'u',
            'ç' => 'c',
            other => other,
        })
        .collect()
}

/// 0 = no match. Higher is better: whole name starts with the query, then a word
/// does, then the initials do ("os" -> "OBS Studio"), then it appears anywhere.
pub fn score(name: &str, query: &str) -> u8 {
    let q = normalize(query.trim());
    if q.is_empty() {
        return 0;
    }
    let n = normalize(name);
    if n.starts_with(&q) {
        return 4;
    }
    let words: Vec<&str> = n
        .split(|c: char| c.is_whitespace() || c == '-' || c == '_' || c == '.')
        .filter(|w| !w.is_empty())
        .collect();
    if words.iter().any(|w| w.starts_with(&q)) {
        return 3;
    }
    let initials: String = words.iter().filter_map(|w| w.chars().next()).collect();
    if initials.starts_with(&q) {
        return 2;
    }
    if n.contains(&q) {
        return 1;
    }
    0
}

/// Indices of the best matches in `names`, best first, at most `limit`.
pub fn rank(names: &[&str], query: &str, limit: usize) -> Vec<usize> {
    let mut hits: Vec<(u8, usize)> = names
        .iter()
        .enumerate()
        .filter_map(|(i, n)| {
            let s = score(n, query);
            (s > 0).then_some((s, i))
        })
        .collect();
    hits.sort_by(|a, b| {
        b.0.cmp(&a.0)
            .then_with(|| names[a.1].len().cmp(&names[b.1].len()))
            .then_with(|| normalize(names[a.1]).cmp(&normalize(names[b.1])))
    });
    hits.into_iter().take(limit).map(|(_, i)| i).collect()
}

/// Shortcuts that should never show up as apps in the launcher.
pub fn is_noise(name: &str) -> bool {
    let n = normalize(name);
    [
        "uninstall",
        "desinstalar",
        "readme",
        "leame",
        "release notes",
    ]
    .iter()
    .any(|w| n.contains(w))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ranks_prefix_word_initials_then_substring() {
        let names = [
            "Microsoft Store",
            "OBS Studio",
            "Spotify",
            "Steam",
            "Discord",
        ];
        assert_eq!(names[rank(&names, "st", 5)[0]], "Steam");
        assert_eq!(names[rank(&names, "os", 5)[0]], "OBS Studio");
        assert_eq!(names[rank(&names, "studio", 5)[0]], "OBS Studio");
        assert!(rank(&names, "zzz", 5).is_empty());
        assert!(rank(&names, "  ", 5).is_empty());
    }

    #[test]
    fn ignores_accents_and_case() {
        assert_eq!(score("Configuración", "configuracion"), 4);
        assert_eq!(score("Explorador de archivos", "ARCH"), 3);
    }

    #[test]
    fn hides_uninstallers() {
        assert!(is_noise("Desinstalar Blender"));
        assert!(is_noise("Uninstall OBS"));
        assert!(!is_noise("Blender"));
    }
}
