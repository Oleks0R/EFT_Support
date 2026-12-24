//! Статистика рейдів з логів гри.
//!
//! `application_*.log` кожної сесії гри: `Session mode`, `PrepareSelectedProfileLocally ProfileId:`
//! (профіль ЧВК), `MatchingCompleted … real:` (очікування матчу), рядок `profileStatus: '…
//! Location: …, Sid: …'` (мапа й сервер; інший ProfileId — рейд за Дикого), `GameStarted` (початок)
//! і перше після нього `GC mode switched to Enabled` (кінець рейду).
//! `push-notifications_*.log`: квести (взято / здано / провалено) і продажі на барахолці.
//!
//! Чи вижив гравець, кілли й досвід гра в логи не пише — результат позначається вручну.

use std::collections::HashSet;
use std::path::Path;

use regex::Regex;
use serde::{Deserialize, Serialize};

use crate::gamelog::{QuestEvent, QuestLines, files_with, normalize_mode};
use crate::store;

const FILE: &str = "raids.json";

pub const ROUBLES: &str = "5449016a4bdc2d6f028b456f";

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Raid {
    /// Ідентифікатор сесії рейду (Sid) або папка логу + час початку.
    pub id: String,
    /// `regular`, `pve` чи `seasonal`.
    pub mode: String,
    /// Unix-час початку.
    pub start: u64,
    /// Unix-час кінця (`None` — рейд ще йде або гру закрили посеред рейду).
    pub end: Option<u64>,
    /// Внутрішня назва локації (`RezervBase`).
    pub location: String,
    pub scav: bool,
    /// Сервер, напр. `DE-BER01`.
    pub server: String,
    /// Скільки чекали на матч, с.
    pub wait_secs: u32,
    /// Ручна позначка: `survived`, `killed`, `mia` або порожньо.
    pub outcome: String,
}

/// Продаж на барахолці.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Sale {
    pub at: u64,
    pub mode: String,
    pub item: String,
    pub count: i64,
    /// Шаблон валюти (рублі, долари чи євро).
    pub currency: String,
    pub amount: i64,
}

/// Подія квесту: 0 — взято, 1 — здано, 2 — провалено.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct QuestEv {
    pub at: u64,
    pub mode: String,
    pub task: String,
    pub kind: u8,
}

/// Повідомлення страховика: застраховані речі лишилися в рейді (гравець загинув або MIA).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Insurance {
    pub at: u64,
    pub mode: String,
    /// Внутрішня назва локації (`bigmap`, `Woods`).
    pub location: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct RaidLog {
    pub raids: Vec<Raid>,
    pub sales: Vec<Sale>,
    pub quests: Vec<QuestEv>,
    pub insurance: Vec<Insurance>,
}

impl RaidLog {
    pub fn load() -> Self {
        store::load_json(FILE).unwrap_or_default()
    }

    pub fn save(&self) {
        store::save_json(FILE, self);
    }

    /// Чи прийшло після цього рейду повідомлення страховика (тобто ЧВК не вийшов з рейду).
    pub fn insured_death(&self, r: &Raid) -> bool {
        let until = r.end.map_or(r.start + 3 * 3600, |e| e + 30 * 60);
        !r.scav
            && self.insurance.iter().any(|i| {
                i.mode == r.mode && i.location.eq_ignore_ascii_case(&r.location) && i.at + 300 >= r.start && i.at <= until
            })
    }

    /// Результат рейду: ручна позначка, а без неї — `killed`, якщо прийшла страховка.
    /// Другий елемент — `true`, якщо результат визначено автоматично.
    pub fn outcome<'a>(&self, r: &'a Raid) -> (&'a str, bool) {
        if !r.outcome.is_empty() {
            (&r.outcome, false)
        } else if self.insured_death(r) {
            ("killed", true)
        } else {
            ("", false)
        }
    }

    /// Додати знайдене в логах. Логи гра з часом видаляє, тож старе лишається, а ручні
    /// позначки не губляться. Повертає `true`, якщо щось змінилося.
    pub fn merge(&mut self, fresh: RaidLog) -> bool {
        let mut changed = false;
        for r in fresh.raids {
            match self.raids.iter_mut().find(|o| o.id == r.id) {
                Some(o) => {
                    let updated = Raid { outcome: o.outcome.clone(), ..r };
                    if *o != updated {
                        *o = updated;
                        changed = true;
                    }
                }
                None => {
                    self.raids.push(r);
                    changed = true;
                }
            }
        }
        for s in fresh.sales {
            if !self.sales.iter().any(|o| o.at == s.at && o.item == s.item && o.count == s.count) {
                self.sales.push(s);
                changed = true;
            }
        }
        for q in fresh.quests {
            if !self.quests.iter().any(|o| o.task == q.task && o.kind == q.kind && o.at.abs_diff(q.at) < 120) {
                self.quests.push(q);
                changed = true;
            }
        }
        for i in fresh.insurance {
            if !self.insurance.contains(&i) {
                self.insurance.push(i);
                changed = true;
            }
        }
        if changed {
            self.raids.sort_by_key(|r| r.start);
            self.sales.sort_by_key(|s| s.at);
            self.quests.sort_by_key(|q| q.at);
        }
        changed
    }
}

/// «2026-12-13 17:20:50.123|…» → Unix-час (час у логах місцевий).
fn line_time(line: &str, offset: i64) -> Option<u64> {
    let s = line.get(..19)?;
    if s.as_bytes().get(4) != Some(&b'-') {
        return None;
    }
    let local = crate::market::parse_iso(s)? as i64;
    u64::try_from(local - offset).ok()
}

/// Текст повідомлення рядка лога (після четвертої `|`).
fn message(line: &str) -> &str {
    line.splitn(5, '|').nth(4).unwrap_or("")
}

fn read_lossy(path: &Path) -> String {
    std::fs::read(path).map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default()
}

/// `de-ber01lgs008_…` → `DE-BER01`.
fn server_name(sid: &str) -> String {
    let head = sid.split('_').next().unwrap_or("");
    head.split("lgs").next().unwrap_or(head).to_uppercase()
}

struct Parser {
    re_status: Regex,
    re_real: Regex,
    quests: QuestLines,
    re_sale: Regex,
    re_insurance: Regex,
}

impl Parser {
    fn new() -> Self {
        Self {
            re_status: Regex::new(r"Profileid:\s*(\w+).*?Location:\s*(\w+),\s*Sid:\s*([^,']+)").unwrap(),
            re_real: Regex::new(r"real:\s*([\d.]+)").unwrap(),
            quests: QuestLines::new(),
            re_sale: Regex::new(
                r#"(?s)"dt":\s*(\d+).{0,400}?"soldItem":\s*"([0-9a-f]{24})",\s*"itemCount":\s*(\d+).{0,800}?"_tpl":\s*"([0-9a-f]{24})".{0,300}?"StackObjectsCount":\s*(\d+)"#,
            )
            .unwrap(),
            re_insurance: Regex::new(
                r#"(?s)"type":\s*2,\s*"dt":\s*(\d+).{0,300}?"systemData":\s*\{\s*"date":\s*"[^"]*",\s*"time":\s*"[^"]*",\s*"location":\s*"(\w+)""#,
            )
            .unwrap(),
        }
    }

    /// Рейди однієї сесії гри (папки логу).
    fn raids(&self, folder: &str, text: &str, offset: i64) -> (String, Vec<Raid>) {
        let mut mode = String::from("regular");
        let mut pmc = String::new();
        let mut wait = 0u32;
        let mut pending: Option<Raid> = None;
        let mut current: Option<Raid> = None;
        let mut out = Vec::new();
        for line in text.lines() {
            let msg = message(line);
            let Some(ts) = line_time(line, offset) else { continue };
            if let Some(m) = msg.strip_prefix("Session mode:") {
                mode = normalize_mode(m.trim());
            } else if pmc.is_empty()
                && let Some(rest) = msg.split("PrepareSelectedProfileLocally ProfileId:").nth(1)
            {
                pmc = rest.split_whitespace().next().unwrap_or("").to_string();
            } else if msg.starts_with("MatchingCompleted:") {
                wait = self.re_real.captures(msg).and_then(|c| c[1].parse::<f32>().ok()).map_or(0, |v| v.round() as u32);
            } else if msg.contains("profileStatus:")
                && let Some(c) = self.re_status.captures(msg)
            {
                pending = Some(Raid {
                    id: c[3].trim().to_string(),
                    mode: mode.clone(),
                    location: c[2].to_string(),
                    scav: !pmc.is_empty() && c[1] != *pmc,
                    server: server_name(&c[3]),
                    wait_secs: wait,
                    ..Default::default()
                });
            } else if msg.starts_with("GameStarted:") {
                if let Some(r) = current.take() {
                    out.push(r);
                }
                let mut r = pending.take().unwrap_or_else(|| Raid {
                    id: format!("{folder}@{ts}"),
                    mode: mode.clone(),
                    wait_secs: wait,
                    ..Default::default()
                });
                r.start = ts;
                current = Some(r);
                wait = 0;
            } else if msg.starts_with("GC mode switched to Enabled")
                && let Some(mut r) = current.take()
            {
                r.end = Some(ts);
                out.push(r);
            }
        }
        out.extend(current);
        (mode, out)
    }

    fn notifications(&self, text: &str, mode: &str, offset: i64, out: &mut RaidLog) {
        let mut ts = 0u64;
        let mut msg_type = String::new();
        for line in text.lines() {
            if let Some(t) = line_time(line, offset) {
                ts = t;
            }
            if let Some((task, event)) = self.quests.read(line, &mut msg_type) {
                let kind = match event {
                    QuestEvent::Started => 0,
                    QuestEvent::Finished => 1,
                    QuestEvent::Failed => 2,
                };
                let ev = QuestEv { at: ts, mode: mode.to_string(), task, kind };
                if !out.quests.iter().any(|o| o.task == ev.task && o.kind == ev.kind && o.at.abs_diff(ev.at) < 120) {
                    out.quests.push(ev);
                }
            }
        }
        for c in self.re_insurance.captures_iter(text) {
            let i = Insurance { at: c[1].parse().unwrap_or(0), mode: mode.to_string(), location: c[2].to_string() };
            if !out.insurance.contains(&i) {
                out.insurance.push(i);
            }
        }
        for c in self.re_sale.captures_iter(text) {
            let num = |i: usize| c[i].parse::<i64>().unwrap_or(0);
            let s = Sale {
                at: num(1) as u64,
                mode: mode.to_string(),
                item: c[2].to_string(),
                count: num(3),
                currency: c[4].to_string(),
                amount: num(5),
            };
            if !out.sales.iter().any(|o| o.at == s.at && o.item == s.item && o.count == s.count) {
                out.sales.push(s);
            }
        }
    }
}

/// Перечитати всі папки логів (вони невеликі: без `output_*.log`).
pub fn scan(game_dir: &Path, offset: i64) -> RaidLog {
    let p = Parser::new();
    let mut out = RaidLog::default();
    let Ok(rd) = std::fs::read_dir(game_dir.join("Logs")) else { return out };
    let mut seen = HashSet::new();
    for dir in rd.flatten().map(|e| e.path()).filter(|d| d.is_dir()) {
        let folder = dir.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let mut mode = String::from("regular");
        for f in files_with(&dir, "application") {
            let (m, raids) = p.raids(&folder, &read_lossy(&f), offset);
            mode = m;
            out.raids.extend(raids.into_iter().filter(|r| seen.insert(r.id.clone())));
        }
        for f in files_with(&dir, "push-notifications") {
            p.notifications(&read_lossy(&f), &mode, offset, &mut out);
        }
    }
    out.raids.sort_by_key(|r| r.start);
    out.sales.sort_by_key(|s| s.at);
    out.quests.sort_by_key(|q| q.at);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const APP: &str = "\
2026-12-13 17:20:55.000|1.3|Info|application|Session mode: Regular
2026-12-13 17:21:07.000|1.3|Info|application|PrepareSelectedProfileLocally ProfileId:pmc1 AccountId:1
2026-12-13 17:23:12.000|1.3|Info|application|MatchingCompleted:5.03 real:8.52 diff:3.49
2026-12-13 17:23:14.000|1.3|Info|application|TRACE-NetworkGameCreate profileStatus: 'Profileid:pmc1, Status: Busy, RaidMode: Online, Ip: 0.0.0.0, Port: 1, Location: RezervBase, Sid: de-ber01lgs008_abc_13.12.26_18-03-38, GameMode: deathmatch, shortId: X'
2026-12-13 17:24:08.000|1.3|Info|application|GameStarted:53.36(53.36) real:64.12(64.12) diff:10.76
2026-12-13 17:37:27.000|1.3|Info|application|GC mode switched to Enabled
2026-12-13 18:51:05.000|1.3|Info|application|TRACE-NetworkGameCreate profileStatus: 'Profileid:scav9, Status: Busy, RaidMode: Online, Ip: 0.0.0.0, Port: 1, Location: Shoreline, Sid: hr-zag01lgs008_def_13.12.26_19-31-38, GameMode: deathmatch, shortId: Y'
2026-12-13 18:52:08.000|1.3|Info|application|GameStarted:53.36(53.36) real:64.12(64.12) diff:10.76
";

    #[test]
    fn parses_raids() {
        let (mode, raids) = Parser::new().raids("log_x", APP, 0);
        assert_eq!(mode, "regular");
        assert_eq!(raids.len(), 2);
        let r = &raids[0];
        assert_eq!(r.location, "RezervBase");
        assert_eq!(r.server, "DE-BER01");
        assert_eq!(r.wait_secs, 9);
        assert!(!r.scav);
        assert_eq!(r.end.unwrap() - r.start, 13 * 60 + 19);
        assert!(raids[1].scav, "інший профіль — Дикий");
        assert_eq!(raids[1].end, None, "рейд ще йде");
    }

    #[test]
    fn parses_sales_and_quests() {
        let text = r#"2026-12-11 02:09:43.763|1|Info|push-notifications|Got notification | new_message
    "type": 4,
    "dt": 1765418983,
    "templateId": "5bdabfb886f7743e152e867e 0",
    "systemData": {
      "soldItem": "619cbfccbedcde2f5b3f7bdd",
      "itemCount": 3
    },
    "items": { "data": [ { "_id": "a", "_tpl": "5449016a4bdc2d6f028b456f", "upd": { "StackObjectsCount": 195000 } } ] }
2026-12-11 02:15:00.000|1|Info|push-notifications|Got notification | new_message
    "templateId": "59674cd986f7744ab26e32f2 successMessageText",
    "templateId": "59674cd986f7744ab26e32f2 successMessageText","#;
        let text = format!(
            "{text}\n{}",
            r#"    "type": 2,
    "dt": 1765000000,
    "text": "",
    "templateId": "5914450f86f7744bb83be8a2 0",
    "systemData": {
      "date": "05.12.2026",
      "time": "20:30",
      "location": "bigmap"
    },"#
        );
        let text = text.as_str();
        let mut out = RaidLog::default();
        Parser::new().notifications(text, "regular", 0, &mut out);
        assert_eq!(out.insurance.len(), 1);
        let pmc = Raid { mode: "regular".into(), location: "bigmap".into(), start: 1_764_999_000, end: Some(1_765_000_100), ..Default::default() };
        assert_eq!(out.outcome(&pmc), ("killed", true), "страховка після рейду — загинув");
        let other = Raid { location: "Woods".into(), ..pmc.clone() };
        assert_eq!(out.outcome(&other), ("", false));
        assert_eq!(out.sales.len(), 1);
        assert_eq!((out.sales[0].count, out.sales[0].amount), (3, 195_000));
        assert_eq!(out.sales[0].currency, ROUBLES);
        assert_eq!(out.quests.len(), 1, "повтор того самого повідомлення не дублюється");

        let mut log = RaidLog { raids: vec![Raid { id: "s".into(), outcome: "killed".into(), ..Default::default() }], ..Default::default() };
        let fresh = RaidLog { raids: vec![Raid { id: "s".into(), end: Some(5), ..Default::default() }], ..out };
        assert!(log.merge(fresh.clone()));
        assert_eq!(log.raids[0].outcome, "killed", "ручна позначка лишається");
        assert_eq!(log.raids[0].end, Some(5));
        assert!(!log.merge(fresh), "вдруге нічого нового");
    }
}
