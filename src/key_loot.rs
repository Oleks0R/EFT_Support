//! Що лежить за дверима, які відкриває ключ. Дані — у `key_loot.txt`.

use std::collections::HashMap;
use std::sync::LazyLock;

use crate::i18n::{self, Lang, tr};

const TEXT: &str = include_str!("key_loot.txt");

type Text3 = [&'static str; 3];

fn say(t: &Text3) -> &'static str {
    match i18n::current() {
        Lang::Uk => t[0],
        Lang::En => t[1],
        Lang::Ru => t[2],
    }
}

#[derive(Default)]
struct Table {
    /// Код → (чи це контейнер, назва).
    codes: HashMap<&'static str, (bool, Text3)>,
    rows: HashMap<&'static str, &'static str>,
    notes: HashMap<&'static str, Text3>,
}

static TABLE: LazyLock<Table> = LazyLock::new(|| {
    let mut t = Table::default();
    for l in TEXT.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')) {
        let p: Vec<&'static str> = l.split('|').collect();
        match (l.as_bytes()[0], &p[..]) {
            (b'=', [code, kind, uk, en, ru]) => {
                t.codes.insert(&code[1..], (*kind == "c", [uk, en, ru]));
            }
            (b'!', [id, uk, en, ru]) => {
                t.notes.insert(&id[1..], [uk, en, ru]);
            }
            (_, [id, row]) => {
                t.rows.insert(id, row);
            }
            _ => {}
        }
    }
    t
});

/// Що є в одній кімнаті за дверима.
#[derive(Default, Debug)]
pub struct Room {
    /// Порожньо, якщо кімната одна.
    pub title: String,
    /// Контейнери: (назва, скільки).
    pub boxes: Vec<(&'static str, usize)>,
    /// Види луту, що лежить відкрито.
    pub loot: Vec<&'static str>,
    /// id предметів, які можуть тут з'явитися.
    pub items: Vec<&'static str>,
}

fn room_title(code: &str) -> String {
    match code {
        "balcony" => tr("Спільний балкон").into(),
        "room" => tr("Суміжна підсобка").into(),
        "bedroom" => tr("Замкнена спальня").into(),
        _ => match code.strip_prefix('~') {
            Some(n) => tf!("Поруч із кімнатою {}", n),
            None => tf!("Кімната {}", code),
        },
    }
}

pub fn note(key: &str) -> Option<&'static str> {
    TABLE.notes.get(key).map(say)
}

/// Кімнати за дверима ключа; порожньо — невідомо.
pub fn rooms(key: &str) -> Vec<Room> {
    let Some(row) = TABLE.rows.get(key) else { return Vec::new() };
    let mut out = vec![Room::default()];
    for tok in row.split(' ') {
        if let Some(code) = tok.strip_prefix(':') {
            out.push(Room { title: room_title(code), ..Default::default() });
            continue;
        }
        let Some(r) = out.last_mut() else { continue };
        if let Some(id) = tok.strip_prefix('#') {
            r.items.push(id);
            continue;
        }
        let (n, code) = tok.split_once('*').map_or((1, tok), |(n, c)| (n.parse().unwrap_or(1), c));
        match TABLE.codes.get(code) {
            Some((true, name)) => r.boxes.push((say(name), n)),
            Some((false, name)) => r.loot.push(say(name)),
            None => {}
        }
    }
    out.retain(|r| !(r.boxes.is_empty() && r.loot.is_empty() && r.items.is_empty()));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn table_is_complete() {
        let lines = TEXT.lines().filter(|l| !l.is_empty() && !l.starts_with('#')).count();
        assert_eq!(lines, TABLE.codes.len() + TABLE.rows.len() + TABLE.notes.len(), "зайвий або зіпсований рядок");
        assert!(TABLE.rows.len() > 180);
        for (id, row) in &TABLE.rows {
            assert_eq!(id.len(), 24, "{id}");
            for tok in row.split(' ').filter(|t| !t.starts_with(':')) {
                let code = tok.split_once('*').map_or(tok, |x| x.1);
                let ok = code.strip_prefix('#').map_or(TABLE.codes.contains_key(code), |i| i.len() == 24);
                assert!(ok, "{id}: {tok}");
            }
        }
        let texts = TABLE.notes.values().chain(TABLE.codes.values().map(|c| &c.1));
        assert!(texts.flatten().all(|t| !t.trim().is_empty()));
    }

    #[test]
    fn splits_rooms() {
        // Санаторій, східне крило, 222: дві кімнати зі спільним балконом.
        let r = rooms("5a13f24186f77410e57c5626");
        assert!(r.len() >= 2 && r[0].title.contains("222") && r[1].title.contains("226"));
        assert!(!r[0].items.is_empty() && !r[0].boxes.is_empty());
        assert!(rooms("nope").is_empty());
    }
}