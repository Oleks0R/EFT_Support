//! Маршрути БТР: у якому порядку він об'їжджає зупинки і якими дорогами.
//! Дані в `btr.txt`; діють лише маршрути, чиї зупинки збігаються з живими даними tarkov.dev.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::LazyLock;

use crate::api::Pos;

/// Кільцевий маршрут.
#[derive(Debug, Clone)]
pub struct Route {
    /// Зупинки по черзі.
    pub stops: Vec<Pos>,
    /// Шлях дорогами; кінець збігається з початком.
    pub path: Vec<Pos>,
}

#[derive(Default)]
struct MapRoutes {
    stops: BTreeMap<u32, Pos>,
    /// Маршрути, які в грі діють разом, і всі їхні зупинки.
    sets: Vec<(BTreeSet<u32>, Vec<Route>)>,
}

/// Зупинка з даних і з `btr.txt` — та сама, якщо вони ближче ніж стільки метрів.
const SAME: f64 = 30.0;

pub fn same_stop(a: &Pos, b: &Pos) -> bool {
    (a.x - b.x).hypot(a.z - b.z) < SAME
}

static DATA: LazyLock<HashMap<&'static str, MapRoutes>> = LazyLock::new(|| parse(include_str!("btr.txt")));

/// Чинні маршрути мапи. Порожньо, якщо зупинки в грі змінилися і маршрут невідомий.
pub fn routes(map: &str, live: &[Pos]) -> &'static [Route] {
    let Some(m) = DATA.get(map) else { return &[] };
    let ids: Option<BTreeSet<u32>> =
        live.iter().map(|p| m.stops.iter().find(|(_, s)| same_stop(s, p)).map(|(id, _)| *id)).collect();
    m.sets.iter().find(|(all, _)| Some(all) == ids.as_ref()).map_or(&[], |(_, r)| r.as_slice())
}

fn pos(x: &str, z: &str) -> Pos {
    Pos { x: x.parse().expect("btr.txt: x"), y: 0.0, z: z.parse().expect("btr.txt: z") }
}

fn num(s: Option<&str>) -> u32 {
    s.and_then(|n| n.parse().ok()).expect("btr.txt: номер зупинки")
}

fn parse(text: &'static str) -> HashMap<&'static str, MapRoutes> {
    let mut out = HashMap::new();
    for block in text.split("\nmap ").skip(1) {
        // Git на Windows може віддати файл із CRLF, а останній рядок блоку лишає собі «\r».
        let mut lines = block.lines().map(str::trim_end);
        let name = lines.next().unwrap_or_default();
        let mut m = MapRoutes::default();
        let mut legs: HashMap<(u32, u32), Vec<Pos>> = HashMap::new();
        let mut sets: Vec<Vec<Vec<u32>>> = Vec::new();
        for line in lines {
            let mut w = line.split(' ');
            match w.next() {
                Some("stop") => {
                    let n = num(w.next());
                    let (x, z) = (w.next().unwrap_or_default(), w.next().unwrap_or_default());
                    m.stops.insert(n, pos(x, z));
                }
                Some("leg") => {
                    let key = (num(w.next()), num(w.next()));
                    legs.insert(key, w.filter_map(|p| p.split_once(',')).map(|(x, z)| pos(x, z)).collect());
                }
                Some("set") => sets.push(w.map(|r| r.split(',').map(|n| num(Some(n))).collect()).collect()),
                _ => {}
            }
        }
        for set in sets {
            let all = set.iter().flatten().copied().collect();
            let list = set
                .iter()
                .map(|order| {
                    let mut path: Vec<Pos> = Vec::new();
                    for (i, a) in order.iter().enumerate() {
                        let b = order[(i + 1) % order.len()];
                        let leg = &legs[&(*a.min(&b), *a.max(&b))];
                        if *a < b {
                            path.extend(leg.iter().copied());
                        } else {
                            path.extend(leg.iter().rev().copied());
                        }
                    }
                    Route { stops: order.iter().map(|n| m.stops[n]).collect(), path }
                })
                .collect();
            m.sets.push((all, list));
        }
        out.insert(name, m);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn routes_follow_live_stops() {
        for (map, m) in DATA.iter() {
            for (all, list) in &m.sets {
                let live: Vec<Pos> = all.iter().map(|n| m.stops[n]).collect();
                assert_eq!(routes(map, &live).len(), list.len());
                for r in list {
                    // Шлях проходить через кожну зупинку й замикається.
                    assert!(r.stops.iter().all(|s| r.path.iter().any(|p| (p.x - s.x).hypot(p.z - s.z) < 3.0)), "{map}");
                    let (a, b) = (r.path[0], r.path[r.path.len() - 1]);
                    assert!((a.x - b.x).hypot(a.z - b.z) < 3.0, "{map}");
                }
            }
        }
        let woods = &DATA["woods"];
        let five: Vec<Pos> = [1, 3, 7, 8, 2].iter().map(|n| woods.stops[n]).collect();
        assert_eq!(routes("woods", &five).len(), 1);
        // Невідомий набір зупинок — маршрут не вигадуємо.
        assert!(routes("woods", &five[..4]).is_empty());
        assert!(routes("customs", &five).is_empty());
    }

    #[test]
    fn reads_windows_line_ends() {
        let text: &'static str = "# x\r\nmap m\r\nstop 1 0 0\r\nstop 2 50 0\r\nset 1,2\r\nleg 1 2 0,0 50,0\r\nmap n\r\nstop 1 0 0\r\n";
        let m = parse(text);
        assert_eq!(m["m"].sets[0].1[0].path.len(), 4);
        assert!(m.contains_key("n"));
    }
}
