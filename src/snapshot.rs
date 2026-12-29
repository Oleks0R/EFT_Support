//! Запасне джерело даних: статичні знімки https://json.tarkov.dev.
//!
//! Коли GraphQL-сервер tarkov.dev лежить («GraphQL server unavailable»), його
//! сирі дані все одно лежать тут, оновлюються кожні кілька хвилин і саме з них
//! сервер будує відповіді. Записи посилаються одне на одного за id, а назви
//! винесено в окремі файли перекладів (`items_en`, `tasks_ru`…). Цей модуль
//! збирає з них JSON такої ж форми, як відповідь GraphQL, тож решта програми
//! не помічає різниці.

use serde::Deserialize;
use serde_json::{Map, Value, json};
use std::collections::HashMap;
use std::sync::{Arc, LazyLock, Mutex};
use std::time::{Duration, Instant};

use crate::tiers;
use crate::api::Kind;

const BASE: &str = "https://json.tarkov.dev";
/// Скільки тримати завантажене в пам'яті: щоб три паралельні запити
/// (ціни, квести, схованка) не тягнули 17 МБ предметів тричі.
const TTL: Duration = Duration::from_secs(300);

// ---------------------------------------------------------------- завантаження

fn client() -> Result<reqwest::blocking::Client, String> {
    reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(120))
        .user_agent(concat!("eft-helper/", env!("CARGO_PKG_VERSION")))
        .build()
        .map_err(|e| e.to_string())
}

fn download<T: serde::de::DeserializeOwned>(path: &str) -> Result<T, String> {
    let url = format!("{BASE}/{path}");
    let resp = client()?
        .get(&url)
        .send()
        .map_err(|e| tf!("мережа ({}): {}", path, e))?;
    let status = resp.status();
    if !status.is_success() {
        return Err(format!("{path}: HTTP {status}"));
    }
    let bytes = resp.bytes().map_err(|e| format!("{path}: {e}"))?;
    serde_json::from_slice(&bytes).map_err(|e| tf!("розбір {}: {}", path, e))
}

type Slot = Arc<Mutex<Option<(Instant, Arc<dyn std::any::Any + Send + Sync>)>>>;
static CACHE: LazyLock<Mutex<HashMap<String, Slot>>> = LazyLock::new(Default::default);

/// Завантажити файл один раз на `TTL`; паралельні виклики чекають на перший.
fn cached<T: Send + Sync + 'static>(key: &str, load: impl FnOnce() -> Result<T, String>) -> Result<Arc<T>, String> {
    let slot = CACHE.lock().unwrap().entry(key.to_string()).or_default().clone();
    let mut guard = slot.lock().unwrap();
    if let Some((at, v)) = guard.as_ref()
        && at.elapsed() < TTL
        && let Ok(v) = v.clone().downcast::<T>()
    {
        return Ok(v);
    }
    let v = Arc::new(load()?);
    *guard = Some((Instant::now(), v.clone()));
    Ok(v)
}

fn file(mode: &str, name: &str) -> Result<Arc<Value>, String> {
    cached(&format!("{mode}/{name}"), || download::<Value>(&format!("{mode}/{name}")))
}

/// Переклади: ключ → текст. Для не-англійської мови недостатні ключі беруться з англійської.
struct Tr(HashMap<String, String>);

impl Tr {
    fn t(&self, key: &str) -> String {
        self.0.get(key).cloned().unwrap_or_else(|| key.to_string())
    }
    fn tv(&self, v: &Value) -> String {
        v.as_str().map(|s| self.t(s)).unwrap_or_default()
    }
}

fn tr(mode: &str, base: &str, lang: &str) -> Result<Arc<Tr>, String> {
    cached(&format!("{mode}/{base}_{lang}#tr"), || {
        let read = |l: &str| -> Result<HashMap<String, String>, String> {
            let v = file(mode, &format!("{base}_{l}"))?;
            Ok(v.get("data")
                .and_then(Value::as_object)
                .map(|m| {
                    m.iter()
                        .filter_map(|(k, v)| v.as_str().map(|s| (k.clone(), s.to_string())))
                        .collect()
                })
                .unwrap_or_default())
        };
        let mut out = read("en")?;
        if lang != "en"
            && let Ok(local) = read(lang)
        {
            out.extend(local);
        }
        // Новий бос, імені якого tarkov.dev ще не переклав.
        let boss = out.entry("bossPovadyr".into()).or_default();
        if boss.is_empty() || boss == "bossPovadyr" {
            *boss = if lang == "ru" { "Поводырь" } else { "Povodyr" }.into();
        }
        Ok(Tr(out))
    })
}

// ---------------------------------------------------------------- предмети

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
struct RawPrice {
    trader: String,
    #[serde(rename = "priceRUB")]
    price_rub: Option<i64>,
    min_trader_level: Option<i64>,
}

/// Лише ті властивості, які потрібні (набої та калібр зброї).
#[derive(Deserialize, Default, Clone)]
#[serde(rename_all = "camelCase", default)]
struct RawProps {
    properties_type: String,
    caliber: String,
    damage: f64,
    armor_damage: f64,
    penetration_power: f64,
    fragmentation_chance: f64,
    projectile_count: f64,
    initial_speed: f64,
    tracer: bool,
    ammo_type: String,
    class: f64,
    durability: f64,
    material: String,
    zones: Vec<String>,
    ergo_penalty: f64,
    speed_penalty: f64,
    turn_penalty: f64,
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
struct RawItem {
    id: String,
    name: String,
    short_name: String,
    avg24h_price: Option<i64>,
    low24h_price: Option<i64>,
    last_low_price: Option<i64>,
    change_last48h_percent: Option<f64>,
    high24h_price: Option<i64>,
    last_offer_count: Option<i64>,
    updated: Option<String>,
    base_price: Option<i64>,
    width: Option<i64>,
    height: Option<i64>,
    weight: Option<f64>,
    wiki_link: Option<String>,
    link: Option<String>,
    icon_link: Option<String>,
    types: Vec<String>,
    buy_from_trader: Vec<RawPrice>,
    sell_to_trader: Vec<RawPrice>,
    properties: Option<RawProps>,
}

#[derive(Deserialize)]
struct RawItemsFile {
    data: RawItemsData,
}
#[derive(Deserialize)]
struct RawItemsData {
    items: HashMap<String, RawItem>,
    #[serde(default, rename = "fleaMarket")]
    flea_market: Option<RawFlea>,
}

#[derive(Deserialize, Default, Clone, Copy)]
#[serde(rename_all = "camelCase", default)]
struct RawFlea {
    sell_offer_fee_rate: f64,
    sell_requirement_fee_rate: f64,
}

/// Ставки комісії барахолки (Ti, Tr) з останнього завантаження; до того — типові.
static FLEA_RATES: Mutex<Option<(f64, f64)>> = Mutex::new(None);

pub fn flea_rates() -> (f64, f64) {
    FLEA_RATES.lock().unwrap().unwrap_or((0.05, 0.05))
}

fn raw_items(mode: &str) -> Result<Arc<HashMap<String, RawItem>>, String> {
    // 17 МБ: розбираємо одразу в компактні структури, а не в serde_json::Value.
    cached(&format!("{mode}/items#raw"), || {
        download::<RawItemsFile>(&format!("{mode}/items")).map(|f| {
            if let Some(r) = f.data.flea_market.filter(|r| r.sell_offer_fee_rate > 0.0) {
                *FLEA_RATES.lock().unwrap() = Some((r.sell_offer_fee_rate, r.sell_requirement_fee_rate));
            }
            f.data.items
        })
    })
}

/// Усе, що потрібно, щоб перетворити id на назви.
struct Ctx {
    items: Arc<HashMap<String, RawItem>>,
    items_tr: Arc<Tr>,
    traders: Arc<Value>,
    traders_tr: Arc<Tr>,
}

impl Ctx {
    fn load(mode: &str, lang: &str) -> Result<Self, String> {
        Ok(Self {
            items: raw_items(mode)?,
            items_tr: tr(mode, "items", lang)?,
            traders: file(mode, "traders")?,
            traders_tr: tr(mode, "traders", lang)?,
        })
    }

    fn item_ref(&self, id: &Value, quest_items: Option<&Value>, quest_tr: Option<&Tr>) -> Value {
        let Some(id) = id.as_str() else { return Value::Null };
        if let Some(it) = self.items.get(id) {
            return json!({
                "id": id,
                "name": self.items_tr.t(&it.name),
                "shortName": self.items_tr.t(&it.short_name),
                "iconLink": it.icon_link,
            });
        }
        if let (Some(q), Some(t)) = (quest_items.and_then(|q| q.get(id)), quest_tr) {
            return json!({
                "id": id,
                "name": t.tv(&q["name"]),
                "shortName": t.tv(&q["shortName"]),
                "iconLink": q.get("iconLink"),
            });
        }
        json!({ "id": id, "name": id, "shortName": "" })
    }

    fn trader(&self, id: &str) -> Value {
        let t = &self.traders["data"][id];
        json!({ "id": id, "name": self.traders_tr.tv(&t["name"]) })
    }

    fn vendor(&self, id: &str, min_level: Option<i64>) -> Value {
        let t = &self.traders["data"][id];
        json!({ "name": self.traders_tr.tv(&t["name"]), "normalizedName": t["normalizedName"], "minTraderLevel": min_level })
    }
}

fn items(mode: &str, lang: &str) -> Result<Value, String> {
    let c = Ctx::load(mode, lang)?;
    let flea_name = match c.items_tr.t("FleaMarket") {
        s if s == "FleaMarket" => "Flea Market".to_string(),
        s => s,
    };
    let flea = json!({ "name": flea_name, "normalizedName": "flea-market" });
    let price = |p: &RawPrice| json!({ "priceRUB": p.price_rub, "vendor": c.vendor(&p.trader, p.min_trader_level) });
    let out: Vec<Value> = c
        .items
        .values()
        .map(|it| {
            let on_flea = !it.types.iter().any(|t| t == "noFlea");
            let mut sell: Vec<Value> = it.sell_to_trader.iter().map(price).collect();
            let mut buy: Vec<Value> = it.buy_from_trader.iter().map(price).collect();
            // Продати можна приблизно за поточну найнижчу ціну, а не за середню за добу.
            if on_flea && let Some(p) = it.last_low_price.filter(|v| *v > 0).or(it.avg24h_price.filter(|v| *v > 0)) {
                sell.push(json!({ "priceRUB": p, "vendor": flea }));
            }
            if on_flea && let Some(p) = it.last_low_price.filter(|v| *v > 0) {
                buy.push(json!({ "priceRUB": p, "vendor": flea }));
            }
            json!({
                "id": it.id,
                "name": c.items_tr.t(&it.name),
                "shortName": c.items_tr.t(&it.short_name),
                "avg24hPrice": it.avg24h_price,
                "low24hPrice": it.low24h_price,
                "lastLowPrice": it.last_low_price,
                "changeLast48hPercent": it.change_last48h_percent,
                "high24hPrice": it.high24h_price,
                "lastOfferCount": it.last_offer_count,
                "updated": it.updated,
                "basePrice": it.base_price,
                "width": it.width,
                "weight": it.weight,
                "height": it.height,
                "wikiLink": it.wiki_link,
                "link": it.link,
                "iconLink": it.icon_link,
                "types": it.types,
                "sellFor": sell,
                "buyFor": buy,
                "properties": it.properties.as_ref().and_then(|p| match p.properties_type.as_str() {
                    "ItemPropertiesAmmo" => Some(json!({
                        "caliber": p.caliber,
                        "damage": p.damage.round() as i64,
                        "armorDamage": p.armor_damage.round() as i64,
                        "penetrationPower": p.penetration_power.round() as i64,
                        "fragmentationChance": p.fragmentation_chance,
                        "projectileCount": p.projectile_count.round() as i64,
                        "initialSpeed": p.initial_speed,
                        "tracer": p.tracer,
                        "ammoType": p.ammo_type,
                    })),
                    "ItemPropertiesWeapon" => Some(json!({ "caliber": p.caliber })),
                    t if p.class > 0.0 => Some(json!({
                        "propertiesType": t,
                        "class": p.class.round() as i64,
                        "durability": p.durability,
                        "material": p.material,
                        "zones": p.zones,
                        "ergoPenalty": p.ergo_penalty,
                        "speedPenalty": p.speed_penalty,
                        "turnPenalty": p.turn_penalty,
                    })),
                    _ => None,
                }),
            })
        })
        .collect();
    Ok(Value::Array(out))
}

// ---------------------------------------------------------------- квести

fn arr(v: &Value) -> &[Value] {
    v.as_array().map(Vec::as_slice).unwrap_or(&[])
}

fn named_map(maps: &Value, maps_tr: &Tr, id: &Value) -> Value {
    match id.as_str() {
        Some(id) => json!({ "id": id, "name": maps_tr.tv(&maps["data"]["maps"][id]["name"]) }),
        None => Value::Null,
    }
}

/// Сторінки вікі всіх квестів tarkov.dev: і PvP, і PvE (частина квестів є лише в одному режимі).
pub fn quest_pages() -> Result<std::collections::HashSet<String>, String> {
    let mut out = std::collections::HashSet::new();
    for mode in ["regular", "pve"] {
        // Без кешу в пам'яті: з 2 МБ потрібні самі посилання.
        let raw: Value = download(&format!("{mode}/tasks"))?;
        let all = raw["data"]["tasks"].as_object().ok_or("tasks: немає квестів")?;
        out.extend(all.values().filter_map(|t| crate::photos::page_title(t["wikiLink"].as_str()?)));
    }
    Ok(out)
}

/// Квести `other`, яких бракує в `own`: tarkov.dev часом додає новий квест спершу лише в один режим.
/// Справді різні для PvP і PvE квести мають позначку «[PVE ZONE]» або спільну сторінку вікі, престиж теж свій.
fn missing_tasks(own: &Value, other: &Value, names: &Tr) -> Vec<(String, Value)> {
    let list = |v: &Value| v["data"]["tasks"].as_object().cloned().unwrap_or_default();
    let page = |t: &Value| t["wikiLink"].as_str().and_then(crate::photos::page_title);
    let have = list(own);
    let pages: std::collections::HashSet<String> = have.values().filter_map(page).collect();
    list(other)
        .into_iter()
        .filter(|(id, t)| {
            !have.contains_key(id)
                && !t["requiredPrestige"].is_string()
                && !names.tv(&t["name"]).contains(" ZONE]")
                && page(t).is_some_and(|p| !pages.contains(&p))
        })
        .collect()
}

/// Дані квестів режиму разом з тими, що є поки лише в іншому.
fn all_tasks(mode: &str, lang: &str) -> Result<(Value, Tr), String> {
    let mut raw = (*file(mode, "tasks")?).clone();
    let mut names = Tr(tr(mode, "tasks", lang)?.0.clone());
    let other = if mode == "pve" { "regular" } else { "pve" };
    if let (Ok(o), Ok(t)) = (file(other, "tasks"), tr(other, "tasks", lang)) {
        let extra = missing_tasks(&raw, &o, &t);
        if !extra.is_empty() {
            for (k, v) in &t.0 {
                names.0.entry(k.clone()).or_insert_with(|| v.clone());
            }
            if let (Some(to), Some(from)) = (raw["data"]["questItems"].as_object_mut(), o["data"]["questItems"].as_object()) {
                for (k, v) in from {
                    to.entry(k.clone()).or_insert_with(|| v.clone());
                }
            }
            if let Some(to) = raw["data"]["tasks"].as_object_mut() {
                to.extend(extra);
            }
        }
    }
    Ok((raw, names))
}

fn tasks(mode: &str, lang: &str) -> Result<Value, String> {
    let c = Ctx::load(mode, lang)?;
    let (raw, ttr) = all_tasks(mode, lang)?;
    let maps = file(mode, "maps")?;
    let mtr = tr(mode, "maps", lang)?;
    let all = &raw["data"]["tasks"];
    let quest_items = &raw["data"]["questItems"];
    let iref = |v: &Value| c.item_ref(v, Some(quest_items), Some(&ttr));
    let mapn = |v: &Value| named_map(&maps, &mtr, v);
    let pos_list = |v: &Value| Value::Array(arr(v).to_vec());

    let objective = |o: &Value| {
        let mut items: Vec<Value> = arr(&o["items"]).iter().map(iref).collect();
        if items.is_empty() && o["item"].is_string() {
            items.push(iref(&o["item"])); // buildWeapon
        }
        json!({
            "id": o["id"],
            "type": o["type"],
            "description": ttr.tv(&o["description"]),
            "optional": o["optional"],
            "maps": arr(&o["maps"]).iter().map(mapn).collect::<Vec<_>>(),
            "items": items,
            "count": o["count"],
            "foundInRaid": o["foundInRaid"],
            "markerItem": iref(&o["markerItem"]),
            "questItem": iref(&o["questItem"]),
            "useAny": arr(&o["useAny"]).iter().map(iref).collect::<Vec<_>>(),
            "zones": arr(&o["zones"]).iter().map(|z| json!({
                "map": { "id": z["map"] },
                "position": z["position"],
            })).collect::<Vec<_>>(),
            "possibleLocations": arr(&o["possibleLocations"]).iter().map(|l| json!({
                "map": { "id": l["map"] },
                "positions": pos_list(&l["positions"]),
            })).collect::<Vec<_>>(),
            "requiredKeys": arr(&o["requiredKeys"]).iter().map(|alts| {
                arr(alts).iter().map(iref).collect::<Vec<_>>()
            }).collect::<Vec<_>>(),
        })
    };

    let out: Vec<Value> = all
        .as_object()
        .map(|m| m.values().collect::<Vec<_>>())
        .unwrap_or_default()
        .into_iter()
        .filter(|t| !tiers::is_removed(t["id"].as_str().unwrap_or_default()))
        .map(|t| {
            let other = arr(&t["otherRequirements"]);
            let counter = other.iter().find(|o| o["type"] == "globalVariable");
            let extra = tiers::extra(t["id"].as_str().unwrap_or_default());
            let prestige = arr(&raw["data"]["prestige"])
                .iter()
                .find(|p| t["requiredPrestige"].is_string() && p["id"] == t["requiredPrestige"])
                .map_or(0, |p| p["prestigeLevel"].as_i64().unwrap_or(0));
            // Такі квести дають лише за від'ємну репутацію.
            let bad_karma = arr(&t["traderRequirements"])
                .iter()
                .any(|r| r["requirementType"] == "reputation" && r["compareMethod"].as_str().is_some_and(|c| c.starts_with('<')));
            let own_level = arr(&t["traderRequirements"])
                .iter()
                .find(|r| r["requirementType"] == "level" && r["trader"] == t["trader"])
                .and_then(|r| r["value"].as_i64());
            let tier = match counter {
                Some(o) => tiers::of_counter(o["variableId"].as_str().unwrap_or_default()),
                // Квести, які дають після розмови, — стартові.
                None if !other.is_empty() => own_level.unwrap_or(1),
                None => own_level.unwrap_or_else(|| tiers::of_quest(t["id"].as_str().unwrap_or_default())),
            };
            json!({
                "id": t["id"],
                "name": ttr.tv(&t["name"]),
                "minPlayerLevel": t["minPlayerLevel"],
                "experience": t["experience"],
                "kappaRequired": t["kappaRequired"],
                "factionName": t["factionName"],
                "storyGated": !other.is_empty() || !extra.is_empty() || prestige > 0 || bad_karma,
                "extra": extra,
                "prestige": prestige,
                "restartable": t["restartable"],
                "excludedBy": arr(&t["failConditions"])
                    .iter()
                    .filter(|f| f["type"] == "taskStatus" && arr(&f["status"]).iter().any(|s| s == "complete"))
                    .filter_map(|f| f["task"].as_str())
                    .chain(tiers::twin(t["id"].as_str().unwrap_or_default()))
                    .chain(tiers::failed_after(t["id"].as_str().unwrap_or_default()))
                    .collect::<Vec<_>>(),
                "talkTo": other
                    .iter()
                    .flat_map(|o| arr(&o["traders"]))
                    .filter_map(Value::as_str)
                    .map(|id| c.trader(id))
                    .collect::<Vec<_>>(),
                "tierNeed": counter.map_or(0, |o| o["value"].as_i64().unwrap_or(0)),
                "tier": tier,
                "lightkeeperRequired": t["lightkeeperRequired"],
                "wikiLink": t["wikiLink"],
                "trader": t["trader"].as_str().map(|id| c.trader(id)),
                "map": mapn(&t["map"]),
                "taskRequirements": arr(&t["taskRequirements"]).iter().map(|r| {
                    let id = r["task"].as_str().unwrap_or_default();
                    json!({ "task": { "id": id, "name": ttr.tv(&all[id]["name"]) }, "status": r["status"] })
                }).collect::<Vec<_>>(),
                "traderRequirements": arr(&t["traderRequirements"]).iter().map(|r| json!({
                    "trader": r["trader"].as_str().map(|id| c.trader(id)),
                    "kind": r["requirementType"],
                    "value": r["value"],
                    "compare": r["compareMethod"],
                })).collect::<Vec<_>>(),
                "objectives": arr(&t["objectives"]).iter().map(objective).collect::<Vec<_>>(),
                "finishRewards": {
                    "items": arr(&t["finishRewards"]["items"]).iter().map(|r| json!({
                        "count": r["count"],
                        "item": iref(&r["item"]),
                    })).collect::<Vec<_>>(),
                },
            })
        })
        .collect();
    Ok(Value::Array(out))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn borrows_only_missing_quests() {
        let set = |list: &[(&str, &str, &str)]| {
            let tasks: serde_json::Map<String, Value> =
                list.iter().map(|(id, name, page)| (id.to_string(), json!({ "id": id, "name": name, "wikiLink": crate::photos::page_url(page) }))).collect();
            json!({ "data": { "tasks": tasks } })
        };
        let own = set(&[("a", "Debut", "Debut"), ("b", "Balance [PVP ZONE]", "Balance")]);
        let other = set(&[("a", "Debut", "Debut"), ("c", "To the Light", "To the Light"), ("d", "Balance [PVE ZONE]", "Balance"), ("e", "Other [PVE ZONE]", "Other")]);
        let got: Vec<String> = missing_tasks(&own, &other, &Tr(HashMap::new())).into_iter().map(|x| x.0).collect();
        assert_eq!(got, ["c"]);
    }

    /// Справжні дані: `cargo test live_missing -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn live_missing() {
        for mode in ["regular", "pve"] {
            let own = file(mode, "tasks").unwrap();
            let other = if mode == "pve" { "regular" } else { "pve" };
            let (raw, names) = all_tasks(mode, "ru").unwrap();
            let all = raw["data"]["tasks"].as_object().unwrap();
            println!("== {mode} + {}: {} -> {}", other, own["data"]["tasks"].as_object().unwrap().len(), all.len());
            for (id, t) in all.iter().filter(|(id, _)| own["data"]["tasks"].get(id.as_str()).is_none()) {
                let lost: Vec<&str> = arr(&t["taskRequirements"]).iter().filter_map(|r| r["task"].as_str()).filter(|r| !all.contains_key(*r)).collect();
                println!("{id} {} {:?}", names.tv(&t["name"]), lost);
            }
        }
    }
}

// ---------------------------------------------------------------- схованка

fn hideout(mode: &str, lang: &str) -> Result<Value, String> {
    let c = Ctx::load(mode, lang)?;
    let raw = file(mode, "hideout")?;
    let htr = tr(mode, "hideout", lang)?;
    let stations = raw["data"].as_object().cloned().unwrap_or_default();
    let station_name = |id: &str| htr.tv(&stations.get(id).map(|s| s["name"].clone()).unwrap_or_default());

    let out: Vec<Value> = stations
        .values()
        .map(|s| {
            let levels: Vec<Value> = arr(&s["levels"])
                .iter()
                .map(|l| {
                    json!({
                        "level": l["level"],
                        "constructionTime": l["constructionTime"],
                        "description": htr.tv(&l["description"]),
                        "itemRequirements": arr(&l["itemRequirements"]).iter().map(|r| {
                            let fir = r["attributes"]["foundInRaid"].as_bool().unwrap_or(false);
                            json!({
                                "count": r["count"],
                                "item": c.item_ref(&r["item"], None, None),
                                "attributes": if fir {
                                    json!([{ "type": "foundInRaid", "name": "foundInRaid", "value": "true" }])
                                } else {
                                    json!([])
                                },
                            })
                        }).collect::<Vec<_>>(),
                        "stationLevelRequirements": arr(&l["stationLevelRequirements"]).iter().map(|r| {
                            let id = r["station"].as_str().unwrap_or_default();
                            json!({ "level": r["level"], "station": { "id": id, "name": station_name(id) } })
                        }).collect::<Vec<_>>(),
                        "traderRequirements": arr(&l["traderRequirements"]).iter()
                            .filter(|r| r["requirementType"].as_str().is_none_or(|t| t == "level"))
                            .map(|r| json!({
                                "level": r["value"],
                                "trader": c.trader(r["trader"].as_str().unwrap_or_default()),
                            })).collect::<Vec<_>>(),
                        "skillRequirements": arr(&l["skillRequirements"]).iter().map(|r| json!({
                            "id": r["skill"],
                            "name": htr.tv(&r["skill"]),
                            "level": r["level"],
                        })).collect::<Vec<_>>(),
                    })
                })
                .collect();
            json!({ "id": s["id"], "name": htr.tv(&s["name"]), "levels": levels })
        })
        .collect();
    Ok(Value::Array(out))
}

// ---------------------------------------------------------------- мапи

/// Назва з перекладу; якщо перекладу немає — з `normalizedName` («pmc-body» → «Pmc body»).
fn obj_name(t: &Tr, obj: &Value) -> String {
    let s = t.tv(&obj["name"]);
    if !s.is_empty() && !s.ends_with(" Name") {
        return s;
    }
    let n = obj["normalizedName"].as_str().unwrap_or_default().replace('-', " ");
    let mut c = n.chars();
    c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default()
}

fn maps(mode: &str, lang: &str) -> Result<Value, String> {
    let raw = file(mode, "maps")?;
    let mtr = tr(mode, "maps", lang)?;
    // Ключі до дверей — це предмети; без них мапа однаково показується.
    let ctx = Ctx::load(mode, lang).ok();
    let key_ref = |v: &Value| match &ctx {
        Some(c) => c.item_ref(v, None, None),
        None => v.as_str().map(|id| json!({ "id": id, "name": id })).unwrap_or(Value::Null),
    };
    let containers = &raw["data"]["lootContainers"];
    let weapons = &raw["data"]["stationaryWeapons"];
    let named_obj = |table: &Value, id: &Value, pos: &Value| {
        let obj = id.as_str().map(|id| &table[id]).unwrap_or(&Value::Null);
        json!({ "name": obj_name(&mtr, obj), "normalizedName": obj["normalizedName"], "position": pos })
    };
    let out: Vec<Value> = raw["data"]["maps"]
        .as_object()
        .map(|m| m.values().collect::<Vec<_>>())
        .unwrap_or_default()
        .into_iter()
        .map(|m| {
            json!({
                "id": m["id"],
                "name": mtr.tv(&m["name"]),
                "normalizedName": m["normalizedName"],
                "nameId": m["nameId"],
                "description": mtr.tv(&m["description"]),
                "wiki": m["wiki"],
                "players": m["players"],
                "raidDuration": m["raidDuration"],
                "enemies": arr(&m["enemies"]).iter().map(|e| mtr.tv(e)).collect::<Vec<_>>(),
                "bosses": arr(&m["bosses"]).iter().map(|b| json!({
                    "boss": { "id": b["mob"], "name": mtr.tv(&b["mob"]) },
                    "spawnChance": b["spawnChance"],
                    "spawnLocations": arr(&b["spawnLocations"]).iter().map(|l| json!({
                        "name": mtr.tv(&l["name"]),
                        "chance": l["chance"],
                    })).collect::<Vec<_>>(),
                    "escorts": arr(&b["escorts"]).iter().map(|e| json!({
                        "boss": { "id": e["mob"], "name": mtr.tv(&e["mob"]) },
                        "amount": e["amount"],
                    })).collect::<Vec<_>>(),
                })).collect::<Vec<_>>(),
                "extracts": arr(&m["extracts"]).iter().map(|e| json!({
                    "name": mtr.tv(&e["name"]),
                    "faction": e["faction"],
                    "position": e["position"],
                })).collect::<Vec<_>>(),
                "transits": arr(&m["transits"]).iter().map(|t| json!({
                    "description": match mtr.tv(&t["description"]) {
                        // Перехід ще без перекладу — хоча б назва локації, куди він веде.
                        s if s.ends_with("_DESC") => mtr.tv(&raw["data"]["maps"][t["map"].as_str().unwrap_or_default()]["name"]),
                        s => s,
                    },
                    "position": t["position"],
                })).collect::<Vec<_>>(),
                "spawns": arr(&m["spawns"]).iter().map(|s| json!({
                    "zoneName": s["zoneName"],
                    "position": s["position"],
                    "sides": s["sides"],
                    "categories": s["categories"],
                })).collect::<Vec<_>>(),
                "locks": arr(&m["locks"]).iter().map(|l| json!({
                    "lockType": l["lockType"],
                    "needsPower": l["needsPower"],
                    "key": key_ref(&l["key"]),
                    "position": l["position"],
                })).collect::<Vec<_>>(),
                "switches": arr(&m["switches"]).iter().map(|s| json!({
                    "name": mtr.tv(&s["name"]),
                    "position": s["position"],
                })).collect::<Vec<_>>(),
                "hazards": arr(&m["hazards"]).iter().map(|h| json!({
                    "hazardType": h["hazardType"],
                    "name": mtr.tv(&h["name"]),
                    "position": h["position"],
                    "outline": h["outline"],
                })).collect::<Vec<_>>(),
                "stationaryWeapons": arr(&m["stationaryWeapons"]).iter()
                    .map(|w| named_obj(weapons, &w["stationaryWeapon"], &w["position"]))
                    .collect::<Vec<_>>(),
                "lootContainers": arr(&m["lootContainers"]).iter()
                    .map(|c| named_obj(containers, &c["lootContainer"], &c["position"]))
                    .collect::<Vec<_>>(),
                "btrStops": arr(&m["btrStops"]).iter().map(|b| json!({
                    "name": mtr.tv(&b["name"]),
                    "position": { "x": b["x"], "y": b["y"], "z": b["z"] },
                })).collect::<Vec<_>>(),
            })
        })
        .collect();
    Ok(Value::Array(out))
}

fn goons(mode: &str, lang: &str) -> Result<Value, String> {
    let raw = file(mode, "maps")?;
    let mtr = tr(mode, "maps", lang)?;
    let out: Vec<Value> = arr(&raw["data"]["goonReports"])
        .iter()
        .map(|g| {
            // Мапа може бути id-рядком або вже об'єктом.
            let map = match &g["map"] {
                Value::String(id) => named_map(&raw, &mtr, &Value::String(id.clone())),
                other => other.clone(),
            };
            let ts = match &g["timestamp"] {
                Value::Number(n) => Value::String(n.to_string()),
                other => other.clone(),
            };
            let mut o = Map::new();
            o.insert("map".into(), map);
            o.insert("timestamp".into(), ts);
            Value::Object(o)
        })
        .collect();
    Ok(Value::Array(out))
}

/// Торговці: назва, портрет і час наступного оновлення асортименту.
fn traders(mode: &str, lang: &str) -> Result<Value, String> {
    let raw = file(mode, "traders")?;
    let t = tr(mode, "traders", lang)?;
    let out: Vec<Value> = raw["data"]
        .as_object()
        .map(|m| m.values().collect::<Vec<_>>())
        .unwrap_or_default()
        .into_iter()
        .map(|v| {
            json!({
                "id": v["id"],
                "name": t.tv(&v["name"]),
                "normalizedName": v["normalizedName"],
                "resetTime": v["resetTime"],
                "imageLink": v["imageLink"],
            })
        })
        .collect();
    Ok(Value::Array(out))
}

/// Боси, які з'являються хоч на одній мапі: портрет, здоров'я і що з них падає.
fn bosses(mode: &str, lang: &str) -> Result<Value, String> {
    let raw = file(mode, "maps")?;
    let mtr = tr(mode, "maps", lang)?;
    let mut ids: Vec<String> = Vec::new();
    for m in raw["data"]["maps"].as_object().map(|m| m.values().collect::<Vec<_>>()).unwrap_or_default() {
        for b in arr(&m["bosses"]) {
            if let Some(id) = b["mob"].as_str()
                && !ids.iter().any(|i| i == id)
            {
                ids.push(id.to_string());
            }
        }
    }
    let mobs = &raw["data"]["mobs"];
    let out: Vec<Value> = ids
        .iter()
        .map(|id| {
            let m = &mobs[id.as_str()];
            json!({
                "id": id,
                "name": mtr.t(id),
                "normalizedName": m["normalizedName"],
                "imagePortraitLink": m["imagePortraitLink"],
                "health": arr(&m["health"]).iter().map(|h| json!({ "id": h["id"], "max": h["max"] })).collect::<Vec<_>>(),
                "items": arr(&m["items"]).iter().map(|i| json!({
                    "id": i["id"],
                    "prevalence": i["attributes"]["prevalence"],
                })).collect::<Vec<_>>(),
            })
        })
        .collect();
    Ok(Value::Array(out))
}

/// Предмет із кількістю; `attributes` — у формі GraphQL ({type, name, value}).
fn counted(c: &Ctx, r: &Value) -> Value {
    let attrs: Vec<Value> = r["attributes"]
        .as_object()
        .map(|m| {
            m.iter()
                .map(|(k, v)| {
                    let v = match v {
                        Value::String(s) => s.clone(),
                        other => other.to_string(),
                    };
                    json!({ "type": k, "name": k, "value": v })
                })
                .collect()
        })
        .unwrap_or_default();
    json!({ "count": r["count"], "item": c.item_ref(&r["item"], None, None), "attributes": attrs })
}

/// Квест, що відкриває крафт чи бартер: id і назва.
fn task_ref(tasks: &Value, t: &Tr, id: &Value) -> Value {
    match id.as_str() {
        Some(id) => json!({ "id": id, "name": t.tv(&tasks["data"]["tasks"][id]["name"]) }),
        None => Value::Null,
    }
}

/// Крафти схованки.
fn crafts(mode: &str, lang: &str) -> Result<Value, String> {
    let c = Ctx::load(mode, lang)?;
    let raw = file(mode, "crafts")?;
    let hideout = file(mode, "hideout")?;
    let htr = tr(mode, "hideout", lang)?;
    let tasks = file(mode, "tasks")?;
    let ttr = tr(mode, "tasks", lang)?;
    let out: Vec<Value> = arr(&raw["data"])
        .iter()
        .map(|k| {
            let sid = k["station"].as_str().unwrap_or_default();
            json!({
                "id": k["id"],
                "station": { "id": sid, "name": htr.tv(&hideout["data"][sid]["name"]) },
                "level": k["level"],
                "duration": k["duration"],
                "taskUnlock": task_ref(&tasks, &ttr, &k["taskUnlock"]),
                "requiredItems": arr(&k["requiredItems"]).iter().map(|r| counted(&c, r)).collect::<Vec<_>>(),
                "rewardItems": [counted(&c, &k["productItem"])],
            })
        })
        .collect();
    Ok(Value::Array(out))
}

/// Бартери торговців.
fn barters(mode: &str, lang: &str) -> Result<Value, String> {
    let c = Ctx::load(mode, lang)?;
    let raw = file(mode, "barters")?;
    let tasks = file(mode, "tasks")?;
    let ttr = tr(mode, "tasks", lang)?;
    let out: Vec<Value> = arr(&raw["data"])
        .iter()
        .map(|b| {
            json!({
                "id": b["id"],
                "trader": c.trader(b["trader"].as_str().unwrap_or_default()),
                "level": b["minTraderLevel"],
                "buyLimit": b["buyLimit"],
                "taskUnlock": task_ref(&tasks, &ttr, &b["taskUnlock"]),
                "requiredItems": arr(&b["requiredItems"]).iter().map(|r| counted(&c, r)).collect::<Vec<_>>(),
                "rewardItems": [counted(&c, &b["offeredItem"])],
            })
        })
        .collect();
    Ok(Value::Array(out))
}

/// Лише назви предметів або квестів мовою `lang` (для пошуку двома мовами).
pub fn names(kind: Kind, lang: &str) -> Result<Vec<crate::api::NameRow>, String> {
    use crate::api::NameRow;
    let mode = "regular";
    match kind {
        Kind::Items => {
            let items = raw_items(mode)?;
            let t = tr(mode, "items", lang)?;
            Ok(items
                .values()
                .map(|it| NameRow { id: it.id.clone(), name: t.t(&it.name), short_name: t.t(&it.short_name) })
                .collect())
        }
        Kind::Tasks => {
            let raw = file(mode, "tasks")?;
            let t = tr(mode, "tasks", lang)?;
            Ok(raw["data"]["tasks"]
                .as_object()
                .map(|m| {
                    m.values()
                        .map(|v| NameRow {
                            id: v["id"].as_str().unwrap_or_default().to_string(),
                            name: t.tv(&v["name"]),
                            short_name: String::new(),
                        })
                        .collect()
                })
                .unwrap_or_default())
        }
        _ => Ok(Vec::new()),
    }
}

/// Дані одного типу у формі відповіді GraphQL. `mode` — regular або pve.
/// Назви й картинки навичок, груп зброї та досягнень для вкладки «Профіль».
pub fn profile_names(lang: &str) -> Result<crate::profile::Names, String> {
    use crate::profile::{Info, Names};
    let mode = "regular";
    let (raw, itr) = (file(mode, "items")?, tr(mode, "items", lang)?);
    let (tasks, ttr) = (file(mode, "tasks")?, tr(mode, "tasks", lang)?);
    let c = Ctx::load(mode, lang)?;
    // Списки бувають і масивами, і об'єктами за id.
    let list = |v: &Value| -> Vec<Value> {
        v.as_array().cloned().or_else(|| v.as_object().map(|m| m.values().cloned().collect())).unwrap_or_default()
    };
    let s = |v: &Value| v.as_str().unwrap_or("").to_string();
    Ok(Names {
        skills: list(&raw["data"]["skills"])
            .iter()
            .map(|k| Info { id: s(&k["id"]), name: itr.tv(&k["name"]), image: s(&k["imageLink"]), ..Default::default() })
            .collect(),
        weapons: list(&raw["data"]["mastering"])
            .iter()
            .map(|w| {
                let first = c.item_ref(&w["weapons"][0], None, None);
                Info {
                    id: s(&w["id"]),
                    name: first["shortName"].as_str().unwrap_or(w["id"].as_str().unwrap_or("")).to_string(),
                    need: [w["level2"].as_i64().unwrap_or(0), w["level3"].as_i64().unwrap_or(0)],
                    ..Default::default()
                }
            })
            .collect(),
        achievements: list(&tasks["data"]["achievements"])
            .iter()
            .map(|a| Info {
                id: s(&a["id"]),
                name: ttr.tv(&a["name"]),
                text: ttr.tv(&a["description"]),
                image: s(&a["imageLink"]),
                rarity: s(&a["normalizedRarity"]),
                percent: a["playersCompletedPercent"].as_f64().unwrap_or(0.0),
                ..Default::default()
            })
            .collect(),
    })
}

pub fn fetch(kind: Kind, lang: &str, mode: &str) -> Result<Value, String> {
    match kind {
        Kind::Items => items(mode, lang),
        Kind::Tasks => tasks(mode, lang),
        Kind::Hideout => hideout(mode, lang),
        Kind::Maps => maps(mode, lang),
        Kind::Goons => goons(mode, lang),
        Kind::Traders => traders(mode, lang),
        Kind::Bosses => bosses(mode, lang),
        Kind::Crafts => crafts(mode, lang),
        Kind::Barters => barters(mode, lang),
    }
}
