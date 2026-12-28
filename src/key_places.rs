//! Що відкривають ключі, замків яких tarkov.dev не знає: переказ за Escape from Tarkov Wiki.
//! Тексти — у `key_places.txt`.

use std::collections::HashMap;
use std::sync::LazyLock;

use crate::i18n::{self, Lang};

const TEXT: &str = include_str!("key_places.txt");

pub struct KeyPlace {
    /// `normalizedName` мап; порожньо — ключ нічого не відкриває.
    pub maps: Vec<&'static str>,
    text: [&'static str; 3],
}

impl KeyPlace {
    pub fn text(&self) -> &'static str {
        match i18n::current() {
            Lang::Uk => self.text[0],
            Lang::En => self.text[1],
            Lang::Ru => self.text[2],
        }
    }
}

fn lines() -> impl Iterator<Item = &'static str> {
    TEXT.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#'))
}

static PLACES: LazyLock<HashMap<&'static str, KeyPlace>> = LazyLock::new(|| {
    lines()
        .filter_map(|l| l.split('|').collect::<Vec<_>>().try_into().ok())
        .map(|[id, maps, uk, en, ru]: [&str; 5]| {
            (id, KeyPlace { maps: maps.split(',').filter(|m| *m != "-").collect(), text: [uk, en, ru] })
        })
        .collect()
});

pub fn place(key: &str) -> Option<&'static KeyPlace> {
    let all: &'static HashMap<&'static str, KeyPlace> = &PLACES;
    all.get(key)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_line_is_complete() {
        assert_eq!(PLACES.len(), lines().count(), "зайве поле або ключ двічі");
        for (id, p) in PLACES.iter() {
            assert_eq!(id.len(), 24, "{id}");
            assert!(p.text.iter().all(|t| !t.trim().is_empty()), "{id}");
        }
        assert_eq!(place("590de4a286f77423d9312a32").unwrap().maps, ["customs"]);
        assert!(place("59148f8286f7741b951ea113").unwrap().maps.is_empty());
    }
}
