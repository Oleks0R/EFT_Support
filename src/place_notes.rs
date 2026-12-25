//! Підказки «будівля, поверх, кімната» до кроків квестів: переказ за Escape from Tarkov Wiki.
//! Тексти — у `place_notes.txt`. Де підказки немає, поверх беремо з координат (`floor_name`).

use std::collections::HashMap;
use std::sync::LazyLock;

use crate::i18n::{self, Lang, tr};

const TEXT: &str = include_str!("place_notes.txt");

/// (квест, номер кроку з 0) → текст українською, англійською, російською.
static NOTES: LazyLock<HashMap<(&'static str, usize), [&'static str; 3]>> = LazyLock::new(|| rows().collect());

fn rows() -> impl Iterator<Item = ((&'static str, usize), [&'static str; 3])> {
    let lines = TEXT.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#'));
    lines.filter_map(|l| l.split('|').collect::<Vec<_>>().try_into().ok()).flat_map(|[id, steps, uk, en, ru]: [&str; 5]| {
        steps.split(',').filter_map(|s| s.parse::<usize>().ok()?.checked_sub(1)).map(move |s| ((id, s), [uk, en, ru]))
    })
}

/// Де саме місце кроку.
pub fn note(task: &str, step: usize) -> Option<&'static str> {
    let notes: &HashMap<(&str, usize), [&'static str; 3]> = &NOTES;
    let t = notes.get(&(task, step))?;
    Some(match i18n::current() {
        Lang::Uk => t[0],
        Lang::En => t[1],
        Lang::Ru => t[2],
    })
}

/// Назва поверху з даних tarkov.dev мовою інтерфейсу. На «Развязке» там перший поверх — паркінг,
/// а вивіски й описи квестів рахують від першого поверху ТРЦ.
pub fn floor_name<'a>(map: &str, name: &'a str) -> &'a str {
    match name {
        "2nd Floor" if map == "interchange" => tr("1 поверх"),
        "3rd Floor" if map == "interchange" => tr("2 поверх"),
        "2nd Floor" => tr("2 поверх"),
        "3rd Floor" => tr("3 поверх"),
        "4th Floor" => tr("4 поверх"),
        "5th Floor" => tr("5 поверх"),
        "Second Level" => tr("2 рівень"),
        "Underground" => tr("під землею"),
        "Bunkers" => tr("бункер"),
        "Tunnels" => tr("тунелі"),
        "Garage" => tr("паркінг"),
        "Basement" => tr("підвал"),
        other => other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_line_is_complete() {
        for l in TEXT.lines().filter(|l| !l.trim().is_empty() && !l.starts_with('#')) {
            let f: Vec<&str> = l.split('|').collect();
            assert_eq!(f.len(), 5, "{l}");
            assert!(f[0].len() == 24 && f[0].bytes().all(|b| b.is_ascii_hexdigit()), "{l}");
            assert!(f[1].split(',').all(|s| s.parse::<usize>().is_ok_and(|n| n > 0)), "{l}");
            assert!(f[2..].iter().all(|t| !t.trim().is_empty() && t.chars().count() <= 170), "{l}");
        }
        assert_eq!(floor_name("interchange", "2nd Floor"), "1 поверх");
        assert_eq!(floor_name("customs", "2nd Floor"), "2 поверх");
        // Один крок — одна підказка.
        assert_eq!(rows().count(), NOTES.len());
        assert!(note("597a0b2986f77426d66c0633", 0).is_some() && note("597a0b2986f77426d66c0633", 9).is_none());
    }
}
