//! Умови виходів і переходів: що треба, щоб вийти саме тут. Тексти — у `exit_notes.txt`.

use std::collections::HashMap;
use std::sync::LazyLock;

use crate::i18n::{self, Lang, fold};

const TEXT: &str = include_str!("exit_notes.txt");
const SEP: &str = " // ";

struct Row {
    map: &'static str,
    /// `pmc`, `scav`, `transit` або `any` — будь-хто.
    side: &'static str,
    names: [String; 2],
    text: [&'static str; 3],
}

static ROWS: LazyLock<Vec<Row>> = LazyLock::new(|| {
    let lines = || TEXT.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#'));
    let shared: HashMap<&str, [&'static str; 3]> = lines()
        .filter(|l| l.starts_with('@'))
        .filter_map(|l| <[&str; 4]>::try_from(l.split('|').collect::<Vec<_>>()).ok())
        .map(|[name, uk, en, ru]| (name, [uk, en, ru]))
        .collect();
    lines()
        .filter(|l| !l.starts_with('@'))
        .filter_map(|l| {
            let (map, side, en, ru, text) = match l.split('|').collect::<Vec<_>>()[..] {
                [map, side, en, ru, t] => (map, side, en, ru, *shared.get(t)?),
                [map, side, en, ru, a, b, c] => (map, side, en, ru, [a, b, c]),
                _ => return None,
            };
            Some(Row { map, side, names: [fold(en), fold(ru)], text })
        })
        .collect()
});

/// Варіанти локації мають ті самі виходи.
pub(crate) fn base_map(map: &str) -> &str {
    match map {
        "night-factory" => "factory",
        "ground-zero-21" | "ground-zero-tutorial" => "ground-zero",
        "the-lab-dark" => "the-lab",
        other => other,
    }
}

/// Умови виходу по одній у рядку; `None` — невідомі. `side`: `pmc`, `scav`, `transit`,
/// інше — спільний вихід або сторона невідома.
pub fn conditions(map: &str, side: &str, name: &str) -> Option<Vec<&'static str>> {
    let (map, name, side) = (base_map(map), fold(name), side.to_lowercase());
    let known = matches!(side.as_str(), "pmc" | "scav" | "transit");
    let row = ROWS.iter().find(|r| {
        r.map == map
            && r.names.contains(&name)
            && (r.side == side || (side != "transit" && r.side == "any") || (!known && r.side != "transit"))
    })?;
    let text = match i18n::current() {
        Lang::Uk => row.text[0],
        Lang::En => row.text[1],
        Lang::Ru => row.text[2],
    };
    Some(text.split(SEP).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_exit_has_conditions_in_all_languages() {
        let lines = TEXT.lines().filter(|l| !l.is_empty() && !l.starts_with('#') && !l.starts_with('@')).count();
        assert_eq!(ROWS.len(), lines);
        let mut seen = std::collections::HashSet::new();
        for r in ROWS.iter() {
            assert!(matches!(r.side, "pmc" | "scav" | "transit" | "any"), "{:?}", r.names);
            assert!(r.text.iter().all(|t| !t.is_empty()));
            let n = r.text[0].split(SEP).count();
            assert!(r.text.iter().all(|t| t.split(SEP).count() == n), "{:?}", r.names);
            assert!(seen.insert((r.map, r.side, &r.names[0])), "{:?}", r.names);
        }
    }

    #[test]
    fn finds_by_side_and_by_either_name() {
        let pmc = conditions("customs", "pmc", "Старая заправка").unwrap();
        assert_eq!(pmc, conditions("customs", "PMC", "Old Gas Station").unwrap());
        assert_ne!(pmc, conditions("customs", "scav", "Old Gas Station").unwrap());
        // Нічний завод: сторона в даних порожня.
        assert!(conditions("night-factory", "", "Подвалы").is_some());
        // Вихід і перехід з однаковою назвою — різні речі.
        assert_ne!(conditions("lighthouse", "pmc", "Переход на Берег"), conditions("lighthouse", "transit", "Переход на Берег"));
        assert!(conditions("customs", "pmc", "Немає такого").is_none());
    }
}
