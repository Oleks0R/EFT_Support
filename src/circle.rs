//! Коло сектантів: ритуали з відомим результатом (`circle.txt`) і межі вартості для звичайних жертв.

use std::sync::LazyLock;

const TEXT: &str = include_str!("circle.txt");

/// Скільки предметів приймає Коло.
pub const SLOTS: i64 = 5;
/// Від цієї базової вартості є шанс отримати потрібне для квестів і схованки.
pub const QUEST_VALUE: i64 = 400_000;

#[derive(Debug, PartialEq)]
pub enum Outcome {
    /// Усі предмети разом.
    All,
    /// Щось одне зі списку.
    One,
    /// Стільки предметів навмання зі списку.
    Any(i64),
    /// Випадкова нагорода Arena (без списку).
    Arena,
}

pub struct Ritual {
    /// Можна повторювати скільки завгодно; решту — лише раз.
    pub again: bool,
    pub secs: i64,
    /// Як записано у файлі — ключ для позначки «зроблено».
    pub key: &'static str,
    pub give: Vec<(&'static str, i64)>,
    pub outcome: Outcome,
    pub get: Vec<(&'static str, i64)>,
}

fn items(s: &'static str) -> Option<Vec<(&'static str, i64)>> {
    s.split('+')
        .filter(|x| !x.is_empty())
        .map(|x| x.split_once('*').and_then(|(id, n)| Some((id, n.parse().ok()?))))
        .collect()
}

fn parse(line: &'static str) -> Option<Ritual> {
    let [kind, secs, give, how, get] = line.split('|').collect::<Vec<_>>()[..] else { return None };
    Some(Ritual {
        again: kind == "again",
        secs: secs.parse().ok()?,
        key: give,
        give: items(give)?,
        outcome: match how {
            "all" => Outcome::All,
            "one" => Outcome::One,
            "arena" => Outcome::Arena,
            n => Outcome::Any(n.parse().ok()?),
        },
        get: items(get)?,
    })
}

pub static RITUALS: LazyLock<Vec<Ritual>> =
    LazyLock::new(|| TEXT.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')).filter_map(parse).collect());

/// Скільки однакових предметів треба, щоб набрати `QUEST_VALUE` (`None` — не влізуть).
pub fn needed(base_price: i64, slots: i64) -> Option<i64> {
    if base_price <= 0 {
        return None;
    }
    let n = (QUEST_VALUE + base_price - 1) / base_price;
    // Поле Кола — 9×6 клітинок.
    (n <= SLOTS && n * slots <= 54).then_some(n)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_ritual_is_read() {
        let lines = TEXT.lines().filter(|l| !l.is_empty() && !l.starts_with('#')).count();
        assert_eq!(RITUALS.len(), lines);
        assert!(lines > 60);
        let mut keys = std::collections::HashSet::new();
        for r in RITUALS.iter() {
            assert!(keys.insert(r.key), "{}", r.key);
            assert!(r.secs > 0 && !r.give.is_empty());
            assert_eq!(r.get.is_empty(), r.outcome == Outcome::Arena, "{}", r.key);
            assert!(r.give.iter().map(|g| g.1).sum::<i64>() <= SLOTS, "{}", r.key);
            assert!(r.give.iter().chain(&r.get).all(|(id, n)| id.len() == 24 && *n > 0), "{}", r.key);
        }
    }

    #[test]
    fn counts_items_for_the_threshold() {
        assert_eq!(needed(400_000, 1), Some(1));
        assert_eq!(needed(399_999, 1), Some(2));
        assert_eq!(needed(80_000, 4), Some(5));
        assert_eq!(needed(79_999, 1), None);
        assert_eq!(needed(80_000, 12), None, "не влізуть у поле");
        assert_eq!(needed(0, 1), None);
    }
}
