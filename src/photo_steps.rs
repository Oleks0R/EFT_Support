//! До якого кроку квесту належить фото з eft.su. Сам сайт цього не каже.
//!
//! За порядком: вибір людини; місце, яке ми впізнали на знімку; квест, де місце лише одне.
//! В інших випадках не вгадуємо: фото лишається за квестом загалом.

use std::collections::HashMap;
use std::path::Path;

use crate::api::{Objective, Pos, Task};
use crate::store;

const FILE: &str = "photo_steps.json";
/// Точки, ближчі за це (метри), — одне місце.
const SAME: f64 = 12.0;

/// Фото (назва файлу без розширення) → координати x, z місця, яке на ньому видно.
const PLACES: &[(&str, f64, f64)] = &[
    // Горячая доставка: сцена надворі, магазин одягу.
    ("0_1698318339", 180.0, -41.0),
    ("0_1698318347", -50.0, 25.0),
    // Слава КПСС: музей.
    ("0_1697108856", 247.0, 55.0),
    ("0_1697108843", 247.0, 55.0),
    ("0_1697108849", 247.0, 55.0),
    ("0_1697108863", 247.0, 55.0),
    // Подчистить хвосты: лабораторія на Заводі, лісопилка в Лісі.
    ("0_1748443399", 29.0, -18.0),
    ("0_1748443403", 29.0, -18.0),
    ("0_1748443406", 29.0, -18.0),
    ("0_1748443410", 29.0, -18.0),
    ("0_1748443414", 29.0, -18.0),
    ("0_1748443418", -511.0, -178.0),
    ("0_1748443421", -511.0, -178.0),
    // Путь охотника. Администратор: мапа з виділеною територією.
    ("926f9257-27fb-44fa-8d93-1acc35a143de", -6.0, -872.0),
    // Гуманитарка: вантажівка біля санаторію, вантажівка біля синього паркану.
    ("0_1697986018", -234.0, -164.0),
    ("0_1697986012", -596.0, 476.0),
    // Ищейка: кімната з резервуарами.
    ("0_1746357847", -341.0, -89.0),
    ("0_1746357852", -341.0, -89.0),
    // Ревизия. Резерв: БМП в окопі та БМП біля скель.
    ("0_1695900721", -100.0, -156.0),
    ("0_1695900698", 54.0, 122.0),
];

/// Усі точки цілі на всіх мапах.
fn points(o: &Objective) -> Vec<(&str, Pos)> {
    let zones = o.zones.iter().flatten().filter_map(|z| Some((z.map.as_ref()?.id.as_str(), z.position?)));
    let items = o.possible_locations.iter().flatten().filter_map(|l| Some((l.map.as_ref()?.id.as_str(), l)));
    zones.chain(items.flat_map(|(m, l)| l.positions.iter().flatten().map(move |p| (m, *p)))).collect()
}

fn near(a: Pos, x: f64, z: f64) -> bool {
    (a.x - x).abs() < SAME && (a.z - z).abs() < SAME
}

/// Номери кроків, для яких треба кудись прийти.
pub fn place_steps(task: &Task) -> Vec<usize> {
    let no_place =
        ["giveItem", "giveQuestItem", "shoot", "skill", "traderLevel", "buildWeapon", "extract", "findItem", "globalVariable"];
    let ok = |o: &Objective| !no_place.contains(&o.r#type.as_str()) || !points(o).is_empty();
    task.objectives.iter().enumerate().filter(|(_, o)| ok(o)).map(|(i, _)| i).collect()
}

/// Назва файлу без розширення — ключ фото.
pub fn key(path: &Path) -> &str {
    path.file_stem().and_then(|s| s.to_str()).unwrap_or("")
}

/// Вибір людини: фото → номер кроку, або `None` — квест загалом.
#[derive(Default)]
pub struct Links {
    own: HashMap<String, Option<usize>>,
}

impl Links {
    pub fn load() -> Self {
        Self { own: store::load_json(FILE).unwrap_or_default() }
    }

    pub fn set(&mut self, key: &str, step: Option<usize>) {
        self.own.insert(key.to_string(), step);
        store::save_json(FILE, &self.own);
    }

    /// Кроки цього фото. Порожньо — воно про квест загалом або ми не знаємо, про який крок.
    pub fn steps(&self, task: &Task, key: &str) -> Vec<usize> {
        if let Some(own) = self.own.get(key) {
            return own.iter().copied().filter(|i| *i < task.objectives.len()).collect();
        }
        let steps = place_steps(task);
        if let Some((_, x, z)) = PLACES.iter().find(|p| p.0 == key) {
            let here: Vec<usize> =
                steps.iter().copied().filter(|i| points(&task.objectives[*i]).iter().any(|p| near(p.1, *x, *z))).collect();
            if !here.is_empty() {
                return here;
            }
        }
        // Одне місце на весь квест: іншого кроку фото стосуватися не може.
        let Some((first, rest)) = steps.split_first() else { return Vec::new() };
        let home = points(&task.objectives[*first]);
        let same = |i: &usize| {
            points(&task.objectives[*i]).iter().any(|p| home.iter().any(|h| h.0 == p.0 && near(p.1, h.1.x, h.1.z)))
        };
        if rest.iter().all(same) { steps } else { Vec::new() }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn step(kind: &str, at: Option<(f64, f64)>) -> serde_json::Value {
        let zones: Vec<_> = at.iter().map(|(x, z)| json!({"map": {"id": "m", "name": "M"}, "position": {"x": x, "y": 0.0, "z": z}})).collect();
        json!({"type": kind, "description": kind, "zones": zones})
    }

    fn task(steps: Vec<serde_json::Value>) -> Task {
        Task { objectives: serde_json::from_value(json!(steps)).unwrap(), ..Default::default() }
    }

    #[test]
    fn one_place_takes_every_photo() {
        let l = Links::default();
        // Знайти й закласти в тому самому місці, а потім здати: фото про перші два кроки.
        let t = task(vec![step("visit", Some((10.0, 10.0))), step("plantItem", Some((12.0, 9.0))), step("giveItem", None)]);
        assert_eq!(l.steps(&t, "a"), [0, 1]);
        // Без точки, але прийти треба лише в одне місце.
        assert_eq!(l.steps(&task(vec![step("shoot", None), step("visit", None)]), "a"), [1]);
        assert!(l.steps(&task(vec![step("shoot", None)]), "a").is_empty());
    }

    #[test]
    fn several_places_are_not_guessed() {
        let mut l = Links::default();
        let t = task(vec![step("visit", Some((180.0, -41.0))), step("visit", Some((-50.0, 25.0)))]);
        assert!(l.steps(&t, "a").is_empty());
        assert_eq!(l.steps(&t, "0_1698318339"), [0]);
        assert_eq!(l.steps(&t, "0_1698318347"), [1]);
        // Крок без точки: де він, невідомо.
        assert!(l.steps(&task(vec![step("visit", Some((1.0, 1.0))), step("visit", None)]), "a").is_empty());
        // Вибір людини важить більше.
        l.own.insert("0_1698318339".into(), Some(1));
        l.own.insert("0_1698318347".into(), None);
        assert_eq!(l.steps(&t, "0_1698318339"), [1]);
        assert!(l.steps(&t, "0_1698318347").is_empty());
        l.own.insert("a".into(), Some(9));
        assert!(l.steps(&t, "a").is_empty());
    }
}
