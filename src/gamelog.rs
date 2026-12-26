//! Автосинхронізація квестів з логів гри.
//!
//! Гра пише у `<папка гри>/Logs/log_<дата>/… push-notifications_000.log` повідомлення торговців.
//! Для квестів `templateId` має вигляд `<id квесту> description` (прийнято),
//! `<id> successMessageText` (виконано) або `<id> failMessageText` (провалено; надійніша ознака — `"type": 11`).
//! Режим сесії (PvP/PvE) береться з рядка `Session mode: …` у `application_*.log` тієї ж папки.

use std::collections::{BTreeMap, HashMap};
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use regex::Regex;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QuestEvent {
    Started,
    Finished,
    Failed,
}

#[derive(Debug, Clone)]
pub struct LogEvent {
    pub mode: String,
    pub task_id: String,
    pub kind: QuestEvent,
    /// Початок сесії гри, з якої подія: `РРРРММДДггххсс`.
    pub at: u64,
}

#[derive(Debug, Clone, Default)]
pub struct LogUpdate {
    pub game_dir: Option<String>,
    pub events: Vec<LogEvent>,
    pub offsets: Vec<(String, u64)>,
    /// Початок найновішої сесії (як `LogEvent::at`; 0 — логів немає).
    pub newest: u64,
    /// Внутрішня назва локації останнього рейду (напр. `RezervBase`).
    pub location: Option<String>,
    /// Режим поточної (останньої) сесії гри.
    pub session_mode: Option<String>,
    /// Номер акаунта гравця (`AccountId:` у application-лозі) — лише для посилання на профіль.
    pub account_id: Option<String>,
    /// `false` для першого проходу (історія), `true` — для нових подій під час роботи.
    pub live: bool,
    /// З'явився запис про новий рейд (мапа — у `location`).
    pub raid_started: bool,
    /// Коли прочитано (unix-час).
    pub at: u64,
    pub error: Option<String>,
}

pub fn find_game_dir(custom: &str) -> Option<PathBuf> {
    let custom = custom.trim();
    if !custom.is_empty() {
        let p = PathBuf::from(custom);
        return p.join("Logs").is_dir().then_some(p);
    }
    #[cfg(windows)]
    {
        use winreg::RegKey;
        use winreg::enums::HKEY_LOCAL_MACHINE;
        for key in [
            r"SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall\EscapeFromTarkov",
            r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\EscapeFromTarkov",
        ] {
            if let Ok(k) = RegKey::predef(HKEY_LOCAL_MACHINE).open_subkey(key)
                && let Ok(loc) = k.get_value::<String, _>("InstallLocation")
            {
                let p = PathBuf::from(loc);
                if p.join("Logs").is_dir() {
                    return Some(p);
                }
            }
        }
    }
    [r"C:\Battlestate Games\EFT", r"C:\Battlestate Games\Escape from Tarkov"]
        .into_iter()
        .map(PathBuf::from)
        .find(|p| p.join("Logs").is_dir())
}

/// Тип повідомлення «квест провалено» (10 — взято, 12 — здано).
const TYPE_FAILED: &str = "11";

/// Впізнає події квестів у push-лозі рядок за рядком: тип повідомлення йде перед `templateId`.
pub(crate) struct QuestLines {
    re_type: Regex,
    re_task: Regex,
}

impl QuestLines {
    pub fn new() -> Self {
        Self {
            re_type: Regex::new(r#""type"\s*:\s*(\d+)"#).unwrap(),
            re_task: Regex::new(r#""templateId"\s*:\s*"([0-9a-f]{24}) (\w+)"#).unwrap(),
        }
    }

    /// `kind` — тип останнього повідомлення; між рядками його зберігає той, хто викликає.
    pub fn read(&self, line: &str, kind: &mut String) -> Option<(String, QuestEvent)> {
        if let Some(c) = self.re_type.captures(line) {
            *kind = c[1].to_string();
        }
        let c = self.re_task.captures(line)?;
        let event = match &c[2] {
            _ if kind == TYPE_FAILED => QuestEvent::Failed,
            "failMessageText" => QuestEvent::Failed,
            "description" => QuestEvent::Started,
            "successMessageText" => QuestEvent::Finished,
            _ => return None,
        };
        Some((c[1].to_string(), event))
    }
}

pub(crate) fn normalize_mode(raw: &str) -> String {
    let m = raw.to_lowercase();
    if m.contains("pve") {
        "pve".into()
    } else if m.contains("season") {
        "seasonal".into()
    } else {
        "regular".into()
    }
}

/// Ключ сортування папки `log_2026.12.05_0-05-08_…` (години без провідного нуля).
fn folder_key(name: &str, re: &Regex) -> (u32, u32, u32, u32, u32, u32) {
    re.captures(name)
        .map(|c| {
            let n = |i: usize| c.get(i).and_then(|m| m.as_str().parse().ok()).unwrap_or(0);
            (n(1), n(2), n(3), n(4), n(5), n(6))
        })
        .unwrap_or_default()
}

/// Та сама дата одним числом: `РРРРММДДггххсс`.
fn folder_stamp(dir: &Path, re: &Regex) -> u64 {
    let (y, mo, d, h, mi, s) = folder_key(&dir.file_name().unwrap_or_default().to_string_lossy(), re);
    [mo, d, h, mi, s].iter().fold(y as u64, |a, n| a * 100 + *n as u64)
}

pub(crate) fn files_with(dir: &Path, needle: &str) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.contains(needle) && n.ends_with(".log"))
        })
        .collect();
    v.sort();
    v
}

/// Читає новий шматок файлу від `offset` до останнього повного рядка.
fn read_new(path: &Path, offset: u64) -> Option<(String, u64)> {
    let mut f = File::open(path).ok()?;
    let len = f.metadata().ok()?.len();
    let start = if len < offset { 0 } else { offset };
    if len == start {
        return None;
    }
    f.seek(SeekFrom::Start(start)).ok()?;
    let mut buf = Vec::with_capacity((len - start) as usize);
    f.take(len - start).read_to_end(&mut buf).ok()?;
    let cut = buf.iter().rposition(|b| *b == b'\n').map(|i| i + 1)?;
    buf.truncate(cut);
    Some((String::from_utf8_lossy(&buf).into_owned(), start + cut as u64))
}

struct Watcher {
    re_folder: Regex,
    quests: QuestLines,
    re_mode: Regex,
    re_loc: Regex,
    re_account: Regex,
    account_id: Option<String>,
    folder_modes: HashMap<PathBuf, String>,
    app_offsets: HashMap<PathBuf, u64>,
    location: Option<String>,
}

impl Watcher {
    fn new() -> Self {
        Self {
            re_folder: Regex::new(r"log_(\d+)\.(\d+)\.(\d+)_(\d+)-(\d+)-(\d+)").unwrap(),
            quests: QuestLines::new(),
            re_mode: Regex::new(r"Session mode:\s*(\w+)").unwrap(),
            re_loc: Regex::new(r"Location:\s*(\w+)").unwrap(),
            re_account: Regex::new(r"AccountId:\s*(\d+)").unwrap(),
            account_id: None,
            folder_modes: HashMap::new(),
            app_offsets: HashMap::new(),
            location: None,
        }
    }

    /// Режим сесії з application-логу папки (кешується).
    fn folder_mode(&mut self, dir: &Path) -> Option<String> {
        if let Some(m) = self.folder_modes.get(dir) {
            return Some(m.clone());
        }
        for f in files_with(dir, "application") {
            let mut text = String::new();
            if File::open(&f)
                .and_then(|mut h| h.read_to_string(&mut text))
                .is_err()
            {
                // Файл може містити не-UTF8 — читаємо байти.
                text = std::fs::read(&f)
                    .map(|b| String::from_utf8_lossy(&b).into_owned())
                    .unwrap_or_default();
            }
            if let Some(c) = self.re_mode.captures(&text) {
                let m = normalize_mode(&c[1]);
                self.folder_modes.insert(dir.to_path_buf(), m.clone());
                return Some(m);
            }
        }
        None
    }

    /// Остання локація з application-логу найновішої сесії (читаємо лише нове).
    /// Повертає `true`, якщо з'явився новий рейд.
    fn update_location(&mut self, dir: &Path) -> bool {
        let mut started = false;
        for f in files_with(dir, "application") {
            let off = self.app_offsets.get(&f).copied().unwrap_or(0);
            if let Some((text, new_off)) = read_new(&f, off) {
                if let Some(c) = self.re_loc.captures_iter(&text).last() {
                    self.location = Some(c[1].to_string());
                    started = true;
                }
                if let Some(c) = self.re_account.captures_iter(&text).last() {
                    self.account_id = Some(c[1].to_string());
                }
                self.app_offsets.insert(f, new_off);
            }
        }
        started
    }

    fn scan(&mut self, game_dir: &Path, offsets: &mut BTreeMap<String, u64>) -> LogUpdate {
        let mut up = LogUpdate {
            game_dir: Some(game_dir.display().to_string()),
            ..Default::default()
        };
        let logs = game_dir.join("Logs");
        let mut dirs: Vec<PathBuf> = match std::fs::read_dir(&logs) {
            Ok(rd) => rd.flatten().map(|e| e.path()).filter(|p| p.is_dir()).collect(),
            Err(e) => {
                up.error = Some(tf!("не вдалося відкрити {}: {}", logs.display(), e));
                return up;
            }
        };
        let re = self.re_folder.clone();
        dirs.sort_by_key(|d| folder_key(&d.file_name().unwrap_or_default().to_string_lossy(), &re));

        let newest = dirs.last().cloned();
        up.newest = newest.as_deref().map_or(0, |d| folder_stamp(d, &re));
        for dir in &dirs {
            let at = folder_stamp(dir, &re);
            let is_newest = Some(dir) == newest.as_ref();
            for file in files_with(dir, "push-notifications") {
                let key = file.display().to_string();
                let off = offsets.get(&key).copied().unwrap_or(0);
                let Some((text, new_off)) = read_new(&file, off) else {
                    continue;
                };
                let mut kind = String::new();
                let found: Vec<(String, QuestEvent)> = text.lines().filter_map(|l| self.quests.read(l, &mut kind)).collect();
                if !found.is_empty() {
                    let mode = match self.folder_mode(dir) {
                        Some(m) => m,
                        // Сесія ще стартує — дочитаємо пізніше.
                        None if is_newest => continue,
                        None => "regular".into(),
                    };
                    up.events.extend(found.into_iter().map(|(task_id, kind)| LogEvent {
                        mode: mode.clone(),
                        task_id,
                        kind,
                        at,
                    }));
                }
                offsets.insert(key.clone(), new_off);
                up.offsets.push((key, new_off));
            }
        }
        if let Some(dir) = &newest {
            up.raid_started = self.update_location(dir);
            up.session_mode = self.folder_mode(dir);
        }
        if self.account_id.is_none() {
            // У найновішій сесії ще не було входу — шукаємо в попередніх.
            for dir in dirs.iter().rev().skip(1).take(10) {
                if let Some(id) = files_with(dir, "application").iter().find_map(|f| {
                    let b = std::fs::read(f).ok()?;
                    let text = String::from_utf8_lossy(&b);
                    self.re_account.captures_iter(&text).last().map(|c| c[1].to_string())
                }) {
                    self.account_id = Some(id);
                    break;
                }
            }
        }
        up.account_id = self.account_id.clone();
        up.location = self.location.clone();
        up
    }
}

/// Усі події квестів, які ще є в логах, від найстаріших (порожньо, якщо гри не знайдено).
pub fn history(custom_dir: &str) -> LogUpdate {
    find_game_dir(custom_dir).map(|d| Watcher::new().scan(&d, &mut BTreeMap::new())).unwrap_or_default()
}

/// Фоновий потік: раз на кілька секунд перевіряє логи й надсилає оновлення.
pub fn spawn_watcher(
    custom_dir: String,
    mut offsets: BTreeMap<String, u64>,
    stop: Arc<AtomicBool>,
    mut send: impl FnMut(LogUpdate) + Send + 'static,
) {
    std::thread::spawn(move || {
        let mut w = Watcher::new();
        let mut first = true;
        let mut reported_missing = false;
        while !stop.load(Ordering::Relaxed) {
            match find_game_dir(&custom_dir) {
                Some(dir) => {
                    let mut up = w.scan(&dir, &mut offsets);
                    up.live = !first;
                    up.at = crate::store::now();
                    let changed = first
                        || up.raid_started
                        || !up.events.is_empty()
                        || up.error.is_some()
                        || !up.offsets.is_empty();
                    first = false;
                    reported_missing = false;
                    if changed {
                        send(up);
                    }
                }
                None => {
                    if !reported_missing {
                        send(LogUpdate {
                            error: Some(
                                crate::i18n::tr("папку гри не знайдено — вкажіть її вручну (де лежить папка Logs)")
                                    .into(),
                            ),
                            ..Default::default()
                        });
                        reported_missing = true;
                    }
                }
            }
            for _ in 0..10 {
                if stop.load(Ordering::Relaxed) {
                    return;
                }
                std::thread::sleep(Duration::from_millis(500));
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notices_a_new_raid_once() {
        let dir = std::env::temp_dir().join(format!("eft_helper_raid_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("application_000.log");
        let raid = |map: &str| format!("x|TRACE-NetworkGameCreate profileStatus: 'Profileid:a, Location: {map}, Sid: s'\n");
        std::fs::write(&file, raid("bigmap")).unwrap();
        let mut w = Watcher::new();
        assert!(w.update_location(&dir));
        assert!(!w.update_location(&dir), "той самий рейд удруге не рахуємо");
        std::fs::write(&file, raid("bigmap") + &raid("bigmap")).unwrap();
        assert!(w.update_location(&dir), "новий рейд на тій самій мапі");
        assert_eq!(w.location.as_deref(), Some("bigmap"));
        let _ = std::fs::remove_file(&file);
        let _ = std::fs::remove_dir(&dir);
    }

    #[test]
    fn parses_account_id() {
        let w = Watcher::new();
        let line = "2026-01-01 10:00:00.000|1.0|Info|application|CompleteSelectedProfile ProfileId:5f00aa AccountId:1234567";
        assert_eq!(&w.re_account.captures(line).unwrap()[1], "1234567");
    }

    #[test]
    fn parses_quest_messages_and_folder_order() {
        let w = Watcher::new();
        let text = r#"
    "type": 10,
    "text": "quest started",
    "templateId": "63a5cf262964a7488f5243ce description",
    "type": 12,
    "templateId": "59674cd986f7744ab26e32f2 successMessageText",
    "templateId": "5ac23c6186f7741247042bad 0",
    "type": 11,
    "templateId": "5a27d2af86f7744e1115b323 0",
    "type": 4,
    "templateId": "5bdabfb886f7743e152e867e 0","#;
        let mut kind = String::new();
        let got: Vec<_> = text.lines().filter_map(|l| w.quests.read(l, &mut kind)).collect();
        let want = |id: &str, e: QuestEvent| (id.to_string(), e);
        assert_eq!(
            got,
            [
                want("63a5cf262964a7488f5243ce", QuestEvent::Started),
                want("59674cd986f7744ab26e32f2", QuestEvent::Finished),
                want("5a27d2af86f7744e1115b323", QuestEvent::Failed),
            ],
            "провал впізнаємо за типом повідомлення"
        );

        let a = folder_key("log_2026.12.05_9-05-08_1.3.5", &w.re_folder);
        let b = folder_key("log_2026.12.05_11-56-19_1.3.5", &w.re_folder);
        assert!(a < b);
        assert_eq!(folder_stamp(Path::new("log_2026.12.05_9-05-08_1.3.5"), &w.re_folder), 20261205090508);
        assert_eq!(normalize_mode("Regular"), "regular");
        assert_eq!(normalize_mode("Pve"), "pve");
    }
}
