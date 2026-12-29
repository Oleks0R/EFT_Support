//! Резервні копії прогресу: щодня одна, у `eft_data/backups`. Якщо `progress.json` не читається,
//! прогрес береться з останньої цілої копії, а пошкоджений файл відкладається, не стирається.

use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;

use crate::market;
use crate::store::{self, Progress};

const FILE: &str = "progress.json";
const DAILY: &str = "progress_";
/// Копія перед скиданням або відновленням.
const BEFORE: &str = "before_";
const BROKEN: &str = "broken_";
/// Скільки файлів кожного виду зберігати.
const KEEP: [(&str, usize); 3] = [(DAILY, 14), (BEFORE, 5), (BROKEN, 3)];

/// День останньої перевірки, щоб не чіпати диск на кожному збереженні.
static CHECKED: Mutex<String> = Mutex::new(String::new());
/// Що сталося під час запуску; забирає вікно програми.
static NOTICE: Mutex<Option<Notice>> = Mutex::new(None);

#[derive(Debug, Clone, PartialEq)]
pub struct Notice {
    /// Копія, з якої відновлено; `None` — цілих копій не було.
    pub from: Option<String>,
}

pub fn dir() -> PathBuf {
    store::data_dir().join("backups")
}

/// «2026-12-30» і «2026-12-30_153005» за місцевим часом. Секунди — щоб дві копії поспіль не затерли одна одну.
fn stamps() -> (String, String) {
    let now = store::now();
    let (y, m, d, hh, mm) = market::civil(now, market::utc_offset());
    let day = format!("{y}-{m:02}-{d:02}");
    let full = format!("{day}_{hh:02}{mm:02}{:02}", now % 60);
    (day, full)
}

/// «progress_2026-12-30.json» → «30.12.2026», «before_2026-12-30_153005.json» → «30.12.2026 15:30».
pub fn label(name: &str) -> String {
    let s = name.trim_start_matches(DAILY).trim_start_matches(BEFORE).trim_end_matches(".json");
    let (day, time) = s.split_once('_').unwrap_or((s, ""));
    let day = day.split('-').rev().collect::<Vec<_>>().join(".");
    match (time.get(..2), time.get(2..4)) {
        (Some(h), Some(m)) => format!("{day} {h}:{m}"),
        _ => day,
    }
}

pub fn is_before(name: &str) -> bool {
    name.starts_with(BEFORE)
}

fn parse(bytes: &[u8]) -> Option<Progress> {
    serde_json::from_slice(bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes)).ok()
}

pub fn read(dir: &Path, name: &str) -> Option<Progress> {
    parse(&std::fs::read(dir.join(name)).ok()?)
}

fn names(dir: &Path, prefix: &str) -> Vec<String> {
    let mut out: Vec<String> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| n.starts_with(prefix) && n.ends_with(".json"))
        .collect();
    out.sort();
    out.reverse();
    out
}

/// Копії, з яких можна відновити, від найновішої.
pub fn list(dir: &Path) -> Vec<String> {
    let mut out = names(dir, DAILY);
    out.extend(names(dir, BEFORE));
    out.sort_by_key(|n| std::cmp::Reverse(n.trim_start_matches(DAILY).trim_start_matches(BEFORE).to_string()));
    out
}

fn prune(dir: &Path) {
    for (prefix, keep) in KEEP {
        for old in names(dir, prefix).into_iter().skip(keep) {
            let _ = std::fs::remove_file(dir.join(old));
        }
    }
}

/// Скопіювати файл прогресу, якщо він цілий.
fn copy(data: &Path, name: &str) -> bool {
    let Ok(bytes) = std::fs::read(data.join(FILE)) else { return false };
    if parse(&bytes).is_none() {
        return false;
    }
    let dir = data.join("backups");
    let tmp = dir.join("copy.tmp");
    let ok = std::fs::create_dir_all(&dir).is_ok()
        && std::fs::write(&tmp, &bytes).is_ok()
        && std::fs::rename(&tmp, dir.join(name)).is_ok();
    prune(&dir);
    ok
}

fn daily_in(data: &Path, day: &str) -> bool {
    let name = format!("{DAILY}{day}.json");
    data.join("backups").join(&name).exists() || copy(data, &name)
}

/// Перша за день копія. Викликається перед збереженням, тож програма, що тижнями сидить у треї, теж їх робить.
pub fn daily() {
    let (day, _) = stamps();
    if let Ok(mut last) = CHECKED.lock()
        && *last != day
        && daily_in(&store::data_dir(), &day)
    {
        *last = day;
    }
}

/// Копія просто зараз — перед скиданням чи відновленням.
pub fn before() -> bool {
    copy(&store::data_dir(), &format!("{BEFORE}{}.json", stamps().1))
}

/// Прочитати прогрес під час запуску.
pub fn load() -> Progress {
    let (p, notice) = load_in(&store::data_dir(), &stamps().1);
    if notice.is_some()
        && let Ok(mut n) = NOTICE.lock()
    {
        *n = notice;
    }
    daily();
    p
}

pub fn take_notice() -> Option<Notice> {
    NOTICE.lock().ok()?.take()
}

fn load_in(data: &Path, stamp: &str) -> (Progress, Option<Notice>) {
    let path = data.join(FILE);
    // Антивірус чи синхронізація папки можуть ненадовго зайняти файл.
    let mut got = std::fs::read(&path);
    for _ in 0..5 {
        match &got {
            Err(e) if e.kind() != ErrorKind::NotFound => std::thread::sleep(Duration::from_millis(150)),
            _ => break,
        }
        got = std::fs::read(&path);
    }
    match &got {
        Err(e) if e.kind() == ErrorKind::NotFound => return (Progress::default(), None),
        Ok(bytes) => {
            if let Some(p) = parse(bytes) {
                return (p, None);
            }
        }
        Err(_) => {}
    }
    let dir = data.join("backups");
    let _ = std::fs::create_dir_all(&dir);
    let _ = std::fs::rename(&path, dir.join(format!("{BROKEN}{stamp}.json")));
    let found = list(&dir).into_iter().find_map(|n| Some((read(&dir, &n)?, n)));
    prune(&dir);
    match found {
        Some((p, name)) => {
            let _ = std::fs::copy(dir.join(&name), &path);
            (p, Some(Notice { from: Some(name) }))
        }
        None => (Progress::default(), Some(Notice { from: None })),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("eft_backup_{name}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn put(d: &Path, level: i64) {
        let mut p = Progress::default();
        p.set_station_level("s", level);
        std::fs::write(d.join(FILE), serde_json::to_string(&p).unwrap()).unwrap();
    }

    #[test]
    fn broken_progress_comes_back_from_a_copy() {
        let d = temp("broken");
        assert_eq!(load_in(&d, "x").1, None, "перший запуск — не помилка");
        put(&d, 1);
        assert!(daily_in(&d, "2026-12-29"));
        put(&d, 2);
        assert!(daily_in(&d, "2026-12-30"));
        put(&d, 3);
        assert!(daily_in(&d, "2026-12-30"), "друга копія за день не потрібна");
        assert_eq!(load_in(&d, "x").0.station_level("s"), 3);

        std::fs::write(d.join(FILE), b"{\"lang\":\"ru\",").unwrap();
        assert!(!daily_in(&d, "2026-12-31"), "пошкоджений файл не стає копією");
        // Найновіша копія теж зіпсована — береться попередня.
        std::fs::write(d.join("backups/progress_2026-12-30.json"), [0u8; 40]).unwrap();
        let (p, n) = load_in(&d, "2026-12-31_1000");
        assert_eq!(p.station_level("s"), 1);
        assert_eq!(n.unwrap().from.as_deref(), Some("progress_2026-12-29.json"));
        assert!(d.join("backups/broken_2026-12-31_1000.json").exists(), "пошкоджений файл збережено");
        assert_eq!(load_in(&d, "x").0.station_level("s"), 1, "відновлене записано на диск");
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn without_copies_starts_clean_but_keeps_the_file() {
        let d = temp("none");
        std::fs::write(d.join(FILE), b"oops").unwrap();
        assert_eq!(load_in(&d, "x").1, Some(Notice { from: None }));
        assert_eq!(std::fs::read(d.join("backups/broken_x.json")).unwrap(), b"oops");
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn keeps_only_recent_copies() {
        let d = temp("prune");
        put(&d, 1);
        for i in 1..=20 {
            daily_in(&d, &format!("2026-12-{i:02}"));
        }
        assert!(copy(&d, "before_2026-12-20_1530.json"));
        let l = list(&d.join("backups"));
        assert_eq!(l.len(), 15);
        assert_eq!(l[0], "before_2026-12-20_1530.json");
        assert_eq!((label(&l[0]).as_str(), label(&l[1]).as_str()), ("20.12.2026 15:30", "20.12.2026"));
        std::fs::remove_dir_all(&d).unwrap();
    }
}