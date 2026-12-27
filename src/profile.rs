//! Профіль гравця з файлу, який зберігає сторінка tarkov.dev/players (кнопка «Save profile»).
//! Файл читаємо лише локально; ні ніка, ні номера акаунта не зберігаємо.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::i18n::tr;

/// Досвід, потрібний для кожного рівня після попереднього (дані tarkov.dev).
const EXP: [i64; 79] = [0, 1000, 3017, 4415, 5824, 7221, 8546, 9913, 11268, 12519, 13840, 15716, 22023, 27951, 34084, 40548, 46547, 52419, 57549, 63065, 67696, 72817, 78369, 84803, 94916, 108067, 122126, 133164, 144320, 155595, 166982, 180344, 196685, 215087, 233690, 258091, 281805, 305744, 326065, 346570, 367261, 388137, 416600, 445333, 474331, 528224, 559155, 590350, 621815, 653537, 685522, 717765, 761235, 805078, 849297, 893877, 938823, 984131, 1029795, 1095775, 1225050, 1319453, 1431321, 1558177, 1748019, 2002313, 2480456, 3447343, 4924970, 6306999, 7640970, 8986198, 10341135, 11704613, 13075721, 14453730, 15838039, 18623623, 27091684];
/// З цього прогресу навичка елітна (51 рівень).
pub const ELITE: i64 = 51;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Profile {
    pub experience: i64,
    pub prestige: i64,
    pub faction: String,
    /// Коли профіль оновлено на сервері (Unix-час).
    pub updated: u64,
    /// Час у грі, секунди.
    pub played: i64,
    /// Навичка → прогрес (100 = рівень).
    pub skills: BTreeMap<String, f64>,
    pub mastering: BTreeMap<String, f64>,
    /// Досягнення → коли отримано (Unix-час).
    pub achievements: BTreeMap<String, u64>,
    pub gear: Vec<Gear>,
    pub pmc: Stats,
    pub scav: Stats,
}

/// Предмет у слоті персонажа разом з усім, що на ньому стоїть.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Gear {
    pub slot: String,
    pub item: String,
    pub parts: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Stats {
    pub raids: i64,
    pub survived: i64,
    pub killed: i64,
    pub runner: i64,
    pub transit: i64,
    pub kills: i64,
    pub pmc_kills: i64,
    pub deaths: i64,
    pub streak: i64,
}

/// (рівень, досвіду понад нього, досвіду до наступного; 0 — рівень найвищий).
pub fn level_of(experience: i64) -> (i64, i64, i64) {
    let mut left = experience.max(0);
    let mut level = 0;
    for need in EXP {
        if left < need {
            return (level, left, need);
        }
        left -= need;
        level += 1;
    }
    (level, left, 0)
}

pub fn skill_level(progress: f64) -> i64 {
    ((progress / 100.0).floor() as i64).clamp(0, ELITE)
}

impl Profile {
    pub fn level(&self) -> i64 {
        level_of(self.experience).0
    }

    pub fn skill(&self, id: &str) -> i64 {
        self.skills.get(id).map_or(0, |p| skill_level(*p))
    }
}

fn stats(v: &Value, side: &str) -> Stats {
    let list = v["eft"]["overAllCounters"]["Items"].as_array();
    let get = |path: &[&str]| {
        list.into_iter()
            .flatten()
            .find(|c| c["Key"].as_array().is_some_and(|k| k.len() == path.len() && k.iter().zip(path).all(|(a, b)| a == b)))
            .and_then(|c| c["Value"].as_i64())
            .unwrap_or(0)
    };
    Stats {
        raids: get(&["Sessions", side]),
        survived: get(&["ExitStatus", "Survived", side]),
        killed: get(&["ExitStatus", "Killed", side]),
        runner: get(&["ExitStatus", "Runner", side]),
        transit: get(&["ExitStatus", "Transit", side]),
        kills: get(&["Kills"]),
        pmc_kills: get(&["KilledPmc"]),
        deaths: get(&["Deaths"]),
        streak: get(&["LongestWinStreak", side]),
    }
}

fn gear(v: &Value) -> Vec<Gear> {
    let either = |a: &str, b: &str| if v[a].is_null() { &v[b] } else { &v[a] };
    let (root, items) = (either("Id", "id"), either("Items", "items"));
    let items = items.as_array().map_or(&[][..], Vec::as_slice);
    let text = |i: &Value, k: &str| i[k].as_str().unwrap_or("").to_string();
    items
        .iter()
        .filter(|i| root.is_string() && &i["parentId"] == root)
        .map(|top| {
            let mut inside = vec![&top["_id"]];
            let mut parts = Vec::new();
            let mut n = 0;
            while n < inside.len() {
                let parent = inside[n];
                for i in items.iter().filter(|i| i["_id"].is_string() && &i["parentId"] == parent) {
                    // Кожен предмет — лише раз, навіть якщо файл зіпсований і посилання йдуть по колу.
                    if !inside.contains(&&i["_id"]) {
                        inside.push(&i["_id"]);
                        parts.push(text(i, "_tpl"));
                    }
                }
                n += 1;
            }
            Gear { slot: text(top, "slotId"), item: text(top, "_tpl"), parts }
        })
        .collect()
}

pub struct Loaded {
    pub profile: Profile,
    /// Номер акаунта — лише щоб звірити з логами гри.
    pub account: String,
    /// Режим гри, якщо його видно з файлу.
    pub mode: Option<&'static str>,
}

pub fn parse(text: &str) -> Result<Loaded, String> {
    let bad = || tr("Це не файл профілю з tarkov.dev.").to_string();
    let v: Value = serde_json::from_str(text.trim_start_matches('\u{feff}')).map_err(|_| bad())?;
    let info = &v["info"];
    let experience = info["experience"].as_i64().filter(|e| *e >= 0).ok_or_else(bad)?;
    if !v["skills"].is_object() || !v["pmcStats"].is_object() {
        return Err(bad());
    }
    let progress = |kind: &str| -> BTreeMap<String, f64> {
        v["skills"][kind]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|s| Some((s["Id"].as_str()?.to_string(), s["Progress"].as_f64()?)))
            .filter(|(_, p)| *p > 0.0)
            .collect()
    };
    let perks = v["selectedSeasonalPerkIds"].as_array().is_some_and(|p| !p.is_empty());
    let profile = Profile {
        experience,
        prestige: info["prestigeLevel"].as_i64().unwrap_or(0),
        faction: info["side"].as_str().map(str::to_uppercase).filter(|s| s == "BEAR" || s == "USEC").unwrap_or_default(),
        updated: v["updated"].as_u64().unwrap_or(0) / 1000,
        played: v["pmcStats"]["eft"]["totalInGameTime"].as_i64().unwrap_or(0),
        skills: progress("Common"),
        mastering: progress("Mastering"),
        achievements: v["achievements"]
            .as_object()
            .into_iter()
            .flatten()
            .map(|(id, t)| (id.clone(), t.as_u64().unwrap_or(0)))
            .collect(),
        gear: gear(&v["equipment"]),
        pmc: stats(&v["pmcStats"], "Pmc"),
        scav: stats(&v["scavStats"], "Scav"),
    };
    let account = match &v["aid"] {
        Value::String(s) => s.clone(),
        Value::Number(n) => n.to_string(),
        _ => String::new(),
    };
    let mode = match info["prestigeGameMode"].as_str() {
        _ if perks => Some("seasonal"),
        Some("pve") => Some("pve"),
        Some("regular") => Some("regular"),
        _ => None,
    };
    Ok(Loaded { profile, account, mode })
}

/// Назви й картинки навичок та досягнень (дані tarkov.dev).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Names {
    pub skills: Vec<Info>,
    /// Група зброї: `need` — прогрес до 2 і ще до 3 рівня.
    pub weapons: Vec<Info>,
    pub achievements: Vec<Info>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Info {
    pub id: String,
    pub name: String,
    pub text: String,
    pub image: String,
    pub rarity: String,
    /// Скільки відсотків гравців мають це досягнення.
    pub percent: f64,
    pub need: [i64; 2],
}

pub fn cache_file(lang: &str) -> String {
    crate::store::cache_name("profile", lang)
}

pub fn cached_names(lang: &str) -> Names {
    crate::store::load_json(&cache_file(lang)).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_the_level() {
        assert_eq!(level_of(0), (1, 0, 1000));
        assert_eq!(level_of(999).0, 1);
        assert_eq!(level_of(4017), (3, 0, 4415));
        assert_eq!(level_of(4_451_034).0, 41);
        assert_eq!(level_of(i64::MAX).0, 79);
    }

    #[test]
    fn reads_the_saved_file() {
        let text = r#"{"aid":7,"info":{"nickname":"x","side":"Usec","experience":4017,"prestigeLevel":1,"prestigeGameMode":"regular"},
            "skills":{"Common":[{"Id":"Strength","Progress":1667.4},{"Id":"HMG","Progress":0}],"Mastering":[{"Id":"AKM","Progress":354.1}]},
            "equipment":{"Id":"r","Items":[{"_id":"r","_tpl":"root"},{"_id":"g","_tpl":"gun","parentId":"r","slotId":"FirstPrimaryWeapon"},
              {"_id":"m","_tpl":"mag","parentId":"g","slotId":"mod_magazine"},{"_id":"p","_tpl":"ammo","parentId":"m","slotId":"cartridges"}]},
            "achievements":{"a":1703693517},"updated":1798391173756,
            "pmcStats":{"eft":{"totalInGameTime":60,"overAllCounters":{"Items":[{"Key":["Sessions","Pmc"],"Value":283},{"Key":["Kills"],"Value":5}]}}}}"#;
        let got = parse(text).unwrap();
        let p = &got.profile;
        assert_eq!((got.account.as_str(), got.mode, p.level(), p.faction.as_str()), ("7", Some("regular"), 3, "USEC"));
        assert_eq!((p.skill("Strength"), p.skill("HMG"), p.skills.len()), (16, 0, 1));
        assert_eq!(p.gear, [Gear { slot: "FirstPrimaryWeapon".into(), item: "gun".into(), parts: vec!["mag".into(), "ammo".into()] }]);
        assert_eq!((p.pmc.raids, p.pmc.kills, p.updated), (283, 5, 1_798_391_173));
        assert!(!serde_json::to_string(p).unwrap().contains("nickname"));
        assert!(parse("{}").is_err() && parse("не json").is_err());
    }
}
