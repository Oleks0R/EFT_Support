//! Виправлення до даних tarkov.dev, які відстали від гри.

use std::collections::HashSet;
use std::sync::LazyLock;

use crate::api::Task;

/// Старі вимоги рівня гравця: (id квесту, рівень).
static OLD_LEVELS: LazyLock<HashSet<(&str, i64)>> = LazyLock::new(|| {
    include_str!("old_levels.txt")
        .lines()
        .filter(|l| !l.starts_with('#'))
        .filter_map(|l| l.trim().split_once(' '))
        .filter_map(|(id, level)| Some((id, level.parse().ok()?)))
        .collect()
});

pub fn apply(tasks: &mut [Task], lang: &str) {
    for t in tasks.iter_mut().filter(|t| !t.from_wiki) {
        if OLD_LEVELS.contains(&(t.id.as_str(), t.min_player_level)) {
            t.min_player_level = 0;
        }
        // Квести різних престижів у даних звуться однаково: «Новое начало».
        if !t.name.contains('(')
            && let Some(n) = t.wiki_link.as_deref().and_then(|l| l.split_once("(Prestige_")).and_then(|(_, x)| x.split(')').next())
        {
            t.name = format!("{} ({} {n})", t.name, if lang == "ru" { "Престиж" } else { "Prestige" });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drops_old_levels_and_names_prestige() {
        let quest = |id: &str, level, link: &str| Task {
            id: id.into(),
            name: "Новое начало".into(),
            min_player_level: level,
            wiki_link: Some(format!("https://escapefromtarkov.fandom.com/wiki/{link}")),
            ..Default::default()
        };
        let mut t = vec![
            quest("60e71b62a0beca400d69efc4", 46, "Escort"),
            quest("60e71b62a0beca400d69efc4", 30, "Escort"),
            quest("6761ff17cdc36bd66102e9d0", 30, "New_Beginning_(Prestige_2)"),
        ];
        apply(&mut t, "ru");
        apply(&mut t, "ru");
        assert_eq!(t[0].min_player_level, 0);
        assert_eq!(t[1].min_player_level, 30, "нове число з tarkov.dev діє");
        assert_eq!((t[2].name.as_str(), t[2].min_player_level), ("Новое начало (Престиж 2)", 30));
        assert!(OLD_LEVELS.len() > 200);
    }
}