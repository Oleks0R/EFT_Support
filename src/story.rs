//! Сюжетні розділи Tarkov: цілі кожного розділу, що вони відкривають і від чого залежать.
//!
//! tarkov.dev сюжету не віддає, тож беремо публічний збірний файл спільноти
//! (tarkov-data-overlay, ним користується й TarkovTracker) під час роботи і кешуємо його.
//! Описи цілей — англійською, як у джерелі.

use std::collections::BTreeSet;
use std::time::Duration;

use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;

use crate::store::{self, Cached, Progress};

pub const SOURCE: &str = "https://raw.githubusercontent.com/Wilsman/tarkov-data-overlay/main/dist/overlay.json";
const CACHE: &str = "cache_story.json";
/// Як часто перевіряти джерело (дані змінюються рідко).
const REFRESH: u64 = 24 * 3600;

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct Ref {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub name: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct StoryObjective {
    pub id: String,
    /// `main` або `optional`.
    #[serde(rename = "type")]
    pub kind: String,
    pub description: String,
    #[serde(deserialize_with = "opt_text")]
    pub notes: String,
}

impl StoryObjective {
    pub fn optional(&self) -> bool {
        self.kind == "optional"
    }

    /// Ціль основного шляху (не необов'язкова і не з окремої кінцівки).
    pub fn main(&self) -> bool {
        self.kind == "main"
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Chapter {
    pub id: String,
    pub name: String,
    pub wiki_link: Option<String>,
    pub order: i64,
    pub auto_start: bool,
    #[serde(deserialize_with = "refs")]
    pub chapter_requirements: Vec<Ref>,
    #[serde(deserialize_with = "opt_text")]
    pub description: String,
    #[serde(deserialize_with = "opt_text")]
    pub notes: String,
    pub objectives: Vec<StoryObjective>,
    #[serde(deserialize_with = "reward_text")]
    pub rewards: String,
    #[serde(deserialize_with = "refs")]
    pub map_unlocks: Vec<Ref>,
    #[serde(deserialize_with = "refs")]
    pub trader_unlocks: Vec<Ref>,
}

/// `null` → порожній рядок.
fn opt_text<'de, D: Deserializer<'de>>(d: D) -> Result<String, D::Error> {
    Ok(Option::<String>::deserialize(d)?.unwrap_or_default())
}

/// Список посилань або одне посилання (у джерелі трапляється і так, і так).
fn refs<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<Ref>, D::Error> {
    Ok(match Value::deserialize(d)? {
        Value::Array(a) => a.into_iter().filter_map(|v| serde_json::from_value(v).ok()).collect(),
        v @ Value::Object(_) => serde_json::from_value(v).into_iter().collect(),
        _ => Vec::new(),
    })
}

/// Нагорода — рядок або `{ description }`.
fn reward_text<'de, D: Deserializer<'de>>(d: D) -> Result<String, D::Error> {
    Ok(match Value::deserialize(d)? {
        Value::String(s) => s,
        Value::Object(o) => o.get("description").and_then(Value::as_str).unwrap_or_default().to_string(),
        _ => String::new(),
    })
}

/// Розділи з файлу джерела, за порядком.
pub fn parse(text: &str) -> Result<Vec<Chapter>, String> {
    let v: Value = serde_json::from_str(text).map_err(|e| e.to_string())?;
    let map = v.get("storyChapters").and_then(Value::as_object).ok_or("storyChapters")?;
    let mut out: Vec<Chapter> = map
        .values()
        .filter_map(|c| serde_json::from_value::<Chapter>(c.clone()).ok())
        .filter(|c| !c.id.is_empty())
        .collect();
    out.sort_by_key(|c| c.order);
    if out.is_empty() {
        return Err("no chapters".into());
    }
    Ok(out)
}

pub fn load_cached() -> Option<Cached<Vec<Chapter>>> {
    store::load_json(CACHE)
}

pub fn stale(c: &Option<Cached<Vec<Chapter>>>) -> bool {
    c.as_ref().is_none_or(|c| store::now().saturating_sub(c.fetched_at) >= REFRESH)
}

/// Завантажити свіжі розділи й закешувати.
pub fn fetch() -> Result<Cached<Vec<Chapter>>, String> {
    let client = reqwest::blocking::Client::builder()
        .user_agent(concat!("EFT-Helper/", env!("CARGO_PKG_VERSION")))
        .timeout(Duration::from_secs(30))
        .build()
        .map_err(|e| e.to_string())?;
    let resp = client.get(SOURCE).send().map_err(|e| e.to_string())?;
    if !resp.status().is_success() {
        return Err(format!("HTTP {}", resp.status()));
    }
    let data = parse(&resp.text().map_err(|e| e.to_string())?)?;
    let cached = Cached { fetched_at: store::now(), data };
    store::save_json(CACHE, &cached);
    Ok(cached)
}

/// Скільки основних цілей розділу виконано і скільки їх усього.
pub fn main_progress(c: &Chapter, p: &Progress) -> (usize, usize) {
    let main: Vec<&StoryObjective> = c.objectives.iter().filter(|o| o.main()).collect();
    (main.iter().filter(|o| p.story_done(&o.id)).count(), main.len())
}

pub fn chapter_done(c: &Chapter, p: &Progress) -> bool {
    let (done, total) = main_progress(c, p);
    total > 0 && done == total
}

/// Розділ ще закритий: не виконано розділ, від якого він залежить.
pub fn locked(c: &Chapter, all: &[Chapter], p: &Progress) -> bool {
    c.chapter_requirements
        .iter()
        .any(|r| all.iter().find(|x| x.id == r.id).is_some_and(|x| !chapter_done(x, p)))
}

/// Позначити або зняти всі основні цілі розділу.
pub fn set_chapter(c: &Chapter, p: &mut Progress, on: bool) {
    let ids: BTreeSet<String> = c.objectives.iter().filter(|o| o.main()).map(|o| o.id.clone()).collect();
    for id in ids {
        p.set_story(&id, on);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"{ "storyChapters": {
        "b": { "id": "b", "name": "Second", "order": 2,
               "chapterRequirements": [{ "id": "a", "name": "First" }],
               "objectives": [{ "id": "b1", "type": "main", "description": "x" }],
               "mapUnlocks": { "id": "m", "name": "The Labyrinth" }, "rewards": null },
        "a": { "id": "a", "name": "First", "order": 1, "autoStart": true, "notes": null,
               "objectives": [
                 { "id": "a1", "type": "main", "description": "one" },
                 { "id": "a2", "type": "main", "description": "two", "notes": "hint" },
                 { "id": "a3", "type": "optional", "description": "extra" } ],
               "mapUnlocks": [], "traderUnlocks": [{ "id": "t", "name": "Skier" }],
               "rewards": { "description": "Achievement" } }
    } }"#;

    #[test]
    fn parses_and_tracks_chapters() {
        let ch = parse(SAMPLE).unwrap();
        assert_eq!(ch.iter().map(|c| c.id.as_str()).collect::<Vec<_>>(), ["a", "b"]);
        assert_eq!(ch[0].rewards, "Achievement");
        assert_eq!(ch[0].trader_unlocks[0].name, "Skier");
        assert_eq!(ch[1].map_unlocks[0].name, "The Labyrinth", "одне посилання замість списку");
        assert_eq!(ch[0].objectives[1].notes, "hint");

        let mut p = Progress::default();
        assert_eq!(main_progress(&ch[0], &p), (0, 2), "необов'язкові не рахуються");
        assert!(locked(&ch[1], &ch, &p));
        p.set_story("a1", true);
        p.set_story("a3", true);
        assert_eq!(main_progress(&ch[0], &p), (1, 2));
        set_chapter(&ch[0], &mut p, true);
        assert!(chapter_done(&ch[0], &p));
        assert!(!locked(&ch[1], &ch, &p));
        set_chapter(&ch[0], &mut p, false);
        assert!(!chapter_done(&ch[0], &p));
        assert!(p.story_done("a3"), "необов'язкову ціль розділ не чіпає");
    }
}
