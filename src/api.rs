//! Клієнт до відкритого GraphQL API https://api.tarkov.dev та моделі даних.

use std::time::Duration;

use serde::de::DeserializeOwned;
use serde::{Deserialize, Deserializer, Serialize};

pub const API_URL: &str = "https://api.tarkov.dev/graphql";

/// GraphQL може повертати `null` для списків і рядків — перетворюємо на значення за замовчуванням.
fn nn<'de, D, T>(d: D) -> Result<T, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de> + Default,
{
    Ok(Option::<T>::deserialize(d)?.unwrap_or_default())
}

// ---------------------------------------------------------------- загальне

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Named {
    #[serde(default, deserialize_with = "nn")]
    pub id: String,
    #[serde(default, deserialize_with = "nn")]
    pub name: String,
}

/// Короткий опис предмета (з іконкою) — для вимог квестів і схованки.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ItemRef {
    #[serde(default, deserialize_with = "nn")]
    pub id: String,
    #[serde(default, deserialize_with = "nn")]
    pub name: String,
    #[serde(default, deserialize_with = "nn")]
    pub short_name: String,
    #[serde(default)]
    pub icon_link: Option<String>,
}

/// Ігрові координати (x, y — висота, z).
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize)]
pub struct Pos {
    #[serde(default, deserialize_with = "nn")]
    pub x: f64,
    #[serde(default, deserialize_with = "nn")]
    pub y: f64,
    #[serde(default, deserialize_with = "nn")]
    pub z: f64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Zone {
    #[serde(default)]
    pub map: Option<Named>,
    #[serde(default)]
    pub position: Option<Pos>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PossibleLocation {
    #[serde(default)]
    pub map: Option<Named>,
    #[serde(default, deserialize_with = "nn")]
    pub positions: Vec<Option<Pos>>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Attribute {
    #[serde(default, deserialize_with = "nn")]
    pub r#type: String,
    #[serde(default, deserialize_with = "nn")]
    pub name: String,
    #[serde(default)]
    pub value: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Vendor {
    #[serde(default, deserialize_with = "nn")]
    pub name: String,
    #[serde(default, deserialize_with = "nn")]
    pub normalized_name: String,
    /// Рівень лояльності торговця, з якого він продає предмет.
    #[serde(default)]
    pub min_trader_level: Option<i64>,
}

// ---------------------------------------------------------------- предмети / ціни

/// Характеристики набою (а для зброї — лише калібр).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ItemProps {
    #[serde(deserialize_with = "nn")]
    pub caliber: String,
    #[serde(deserialize_with = "nn")]
    pub damage: i64,
    #[serde(deserialize_with = "nn")]
    pub armor_damage: i64,
    #[serde(deserialize_with = "nn")]
    pub penetration_power: i64,
    #[serde(deserialize_with = "nn")]
    pub fragmentation_chance: f64,
    #[serde(deserialize_with = "nn")]
    pub projectile_count: i64,
    #[serde(deserialize_with = "nn")]
    pub initial_speed: f64,
    #[serde(deserialize_with = "nn")]
    pub tracer: bool,
    #[serde(deserialize_with = "nn")]
    pub ammo_type: String,
    /// Тип властивостей (ItemPropertiesArmor, …Helmet, …ChestRig, …ArmorAttachment, …Glasses).
    #[serde(alias = "__typename", deserialize_with = "nn")]
    pub properties_type: String,
    /// Клас броні (0 — не броня).
    #[serde(deserialize_with = "nn")]
    pub class: i64,
    #[serde(deserialize_with = "nn")]
    pub durability: f64,
    #[serde(deserialize_with = "material")]
    pub material: String,
    #[serde(deserialize_with = "nn")]
    pub zones: Vec<String>,
    #[serde(deserialize_with = "nn")]
    pub ergo_penalty: f64,
    #[serde(deserialize_with = "nn")]
    pub speed_penalty: f64,
    #[serde(deserialize_with = "nn")]
    pub turn_penalty: f64,
}

/// Матеріал броні: рядок (знімки) або `{ name }` (GraphQL).
fn material<'de, D: serde::Deserializer<'de>>(d: D) -> Result<String, D::Error> {
    Ok(match serde_json::Value::deserialize(d)? {
        serde_json::Value::String(s) => s,
        serde_json::Value::Object(o) => o.get("name").and_then(|v| v.as_str()).unwrap_or_default().to_string(),
        _ => String::new(),
    })
}

/// Вид броні для списку в «Арсеналі».
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash, PartialOrd, Ord)]
pub enum ArmorKind {
    Vest,
    Rig,
    Helmet,
    Plate,
    Attachment,
    Glasses,
}

impl ArmorKind {
    pub const ALL: [ArmorKind; 6] = [Self::Vest, Self::Rig, Self::Helmet, Self::Plate, Self::Attachment, Self::Glasses];
}

/// «Caliber556x45NATO» → «5.56x45 NATO», «Caliber762x54R» → «7.62x54R».
pub fn caliber_name(raw: &str) -> String {
    let s = raw.strip_prefix("Caliber").unwrap_or(raw);
    let digits: String = s.chars().take_while(|c| c.is_ascii_digit()).collect();
    let rest = &s[digits.len()..];
    let x = rest.starts_with('x');
    let d = digits.as_str();
    let mm = match d.len() {
        2 if !x || ["20", "23", "26", "30", "40"].contains(&d) => d.to_string(),
        2 => format!("{}.{}", &d[..1], &d[1..]),
        3 if !x => format!(".{d}"),
        3 if d.starts_with('1') => format!("{}.{}", &d[..2], &d[2..]),
        3 => format!("{}.{}", &d[..1], &d[1..]),
        4 => format!("{}.{}", &d[..2], &d[2..]),
        _ => d.to_string(),
    };
    // Літерний хвіст з двох і більше букв відокремлюємо пробілом: «45NATO» → «45 NATO».
    let mut out = mm;
    let rest = match rest.strip_prefix("mm") {
        Some(r) if !x => {
            out.push_str("mm");
            r
        }
        _ => rest,
    };
    let chars: Vec<char> = rest.chars().collect();
    for (i, &c) in chars.iter().enumerate() {
        let starts_word = c.is_ascii_alphabetic()
            && !(i == 0 && c == 'x')
            && (i == 0 || chars[i - 1].is_ascii_digit())
            && chars.get(i + 1).is_some_and(|n| n.is_ascii_alphabetic());
        if starts_word && !out.is_empty() {
            out.push(' ');
        }
        out.push(c);
    }
    out
}
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ItemPrice {
    #[serde(default, deserialize_with = "nn")]
    pub vendor: Vendor,
    #[serde(rename = "priceRUB", default)]
    pub price_rub: Option<i64>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Item {
    pub id: String,
    #[serde(default, deserialize_with = "nn")]
    pub name: String,
    #[serde(default, deserialize_with = "nn")]
    pub short_name: String,
    #[serde(default)]
    pub avg24h_price: Option<i64>,
    #[serde(default)]
    pub low24h_price: Option<i64>,
    #[serde(default)]
    pub last_low_price: Option<i64>,
    #[serde(default)]
    pub change_last48h_percent: Option<f64>,
    #[serde(default)]
    pub high24h_price: Option<i64>,
    #[serde(default)]
    pub last_offer_count: Option<i64>,
    /// Коли ціну востаннє оновлено (ISO-час).
    #[serde(default)]
    pub updated: Option<String>,
    #[serde(default, deserialize_with = "nn")]
    pub base_price: i64,
    #[serde(default, deserialize_with = "nn")]
    pub width: i64,
    #[serde(default, deserialize_with = "nn")]
    pub height: i64,
    #[serde(default)]
    pub wiki_link: Option<String>,
    #[serde(default)]
    pub link: Option<String>,
    #[serde(default)]
    pub icon_link: Option<String>,
    #[serde(default, deserialize_with = "nn")]
    pub types: Vec<String>,
    #[serde(default, deserialize_with = "nn")]
    pub sell_for: Vec<ItemPrice>,
    #[serde(default, deserialize_with = "nn")]
    pub buy_for: Vec<ItemPrice>,
    #[serde(default)]
    pub properties: Option<ItemProps>,
    /// Вага, кг.
    #[serde(default, deserialize_with = "nn")]
    pub weight: f64,
}

pub const ROUBLES_ID: &str = "5449016a4bdc2d6f028b456f";

impl Item {
    /// Ціна на барахолці зараз: найнижча пропозиція з останньої перевірки (як у списку
    /// барахолки в грі), а якщо її немає — середня за 24 год.
    pub fn flea(&self) -> Option<i64> {
        self.last_low_price
            .filter(|v| *v > 0)
            .or(self.avg24h_price.filter(|v| *v > 0))
    }

    /// Коли ціну перевіряли востаннє (Unix-час).
    pub fn price_time(&self) -> Option<u64> {
        self.updated.as_deref().and_then(crate::market::parse_iso)
    }

    /// Найвигідніший торговець для продажу (без барахолки).
    pub fn best_trader(&self) -> Option<&ItemPrice> {
        self.sell_for
            .iter()
            .filter(|p| p.vendor.normalized_name != "flea-market")
            .max_by_key(|p| p.price_rub.unwrap_or(0))
    }

    /// Характеристики, якщо це набій.
    pub fn ammo(&self) -> Option<&ItemProps> {
        self.properties
            .as_ref()
            .filter(|p| !p.caliber.is_empty() && self.types.iter().any(|t| t == "ammo"))
    }

    /// Броня: вид і властивості (лише предмети з класом захисту).
    pub fn armor(&self) -> Option<(ArmorKind, &ItemProps)> {
        let p = self.properties.as_ref().filter(|p| p.class > 0)?;
        let has = |t: &str| self.types.iter().any(|x| x == t);
        let kind = match p.properties_type.as_str() {
            "ItemPropertiesArmor" => ArmorKind::Vest,
            "ItemPropertiesChestRig" => ArmorKind::Rig,
            "ItemPropertiesHelmet" if has("helmet") => ArmorKind::Helmet,
            "ItemPropertiesArmorAttachment" if has("armorPlate") => ArmorKind::Plate,
            "ItemPropertiesGlasses" => ArmorKind::Glasses,
            _ if has("glasses") => ArmorKind::Glasses,
            "ItemPropertiesHelmet" | "ItemPropertiesArmorAttachment" => ArmorKind::Attachment,
            _ => return None,
        };
        Some((kind, p))
    }

    /// Калібр зброї (для фільтра набоїв за зброєю).
    pub fn gun_caliber(&self) -> Option<&str> {
        self.properties
            .as_ref()
            .filter(|p| !p.caliber.is_empty() && self.types.iter().any(|t| t == "gun"))
            .map(|p| p.caliber.as_str())
    }

    pub fn slots(&self) -> i64 {
        self.width.max(1) * self.height.max(1)
    }

    /// Найкраща ціна продажу (барахолка або торговець).
    pub fn best_value(&self) -> i64 {
        let trader = self.best_trader().and_then(|p| p.price_rub).unwrap_or(0);
        self.flea().unwrap_or(0).max(trader)
    }

    pub fn per_slot(&self) -> i64 {
        self.best_value() / self.slots()
    }

    /// Приблизна вартість купівлі однієї штуки (для підрахунку витрат на схованку).
    pub fn buy_cost(&self) -> Option<i64> {
        if self.id == ROUBLES_ID {
            return Some(1);
        }
        self.buy_for
            .iter()
            .filter_map(|p| p.price_rub)
            .filter(|v| *v > 0)
            .min()
            .or(self.flea())
    }
}

// ---------------------------------------------------------------- квести

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Objective {
    /// Порожньо в кеші старих версій: він оновиться з першим завантаженням даних.
    #[serde(default, deserialize_with = "nn")]
    pub id: String,
    #[serde(default, deserialize_with = "nn")]
    pub r#type: String,
    #[serde(default, deserialize_with = "nn")]
    pub description: String,
    #[serde(default, deserialize_with = "nn")]
    pub optional: bool,
    #[serde(default, deserialize_with = "nn")]
    pub maps: Vec<Named>,
    // Поля з конкретних типів цілей (можуть бути відсутні).
    #[serde(default, deserialize_with = "nn")]
    pub items: Vec<Option<ItemRef>>,
    #[serde(default, deserialize_with = "nn")]
    pub count: i64,
    #[serde(default, deserialize_with = "nn")]
    pub found_in_raid: bool,
    #[serde(default)]
    pub marker_item: Option<ItemRef>,
    #[serde(default)]
    pub quest_item: Option<ItemRef>,
    #[serde(default, deserialize_with = "nn")]
    pub use_any: Vec<Option<ItemRef>>,
    #[serde(default, deserialize_with = "nn")]
    pub zones: Vec<Option<Zone>>,
    #[serde(default, deserialize_with = "nn")]
    pub possible_locations: Vec<Option<PossibleLocation>>,
    /// Варіанти ключів: кожен внутрішній список — взаємозамінні ключі.
    #[serde(default, deserialize_with = "nn")]
    pub required_keys: Vec<Option<Vec<Option<ItemRef>>>>,
}

impl Objective {
    /// Текст кроку разом із кількістю: гра показує число окремо, тож в описі його немає.
    pub fn text(&self) -> String {
        let d = &self.description;
        // В описах з вікі число вже є в тексті; «globalVariable» — внутрішня змінна гри.
        let digits: String = d.chars().filter(char::is_ascii_digit).collect();
        let said = d.split_whitespace().any(|w| w.replace(',', "").parse() == Ok(self.count))
            // «1 000 000 рублей»
            || (self.count >= 1000 && digits == self.count.to_string());
        if self.count <= 1 || said || self.r#type == "globalVariable" {
            return d.clone();
        }
        // Нерозривні пробіли: число не лишається саме на новому рядку.
        format!("{d}\u{a0}—\u{a0}{}", crate::app::fmt_count(self.count as f64))
    }

    /// Чи є що рахувати кнопками «+» і «−» (суму грошей поштучно не рахують).
    pub fn countable(&self) -> bool {
        (2..=9_999).contains(&self.count) && self.r#type != "globalVariable"
    }

    pub fn items(&self) -> impl Iterator<Item = &ItemRef> {
        self.items.iter().flatten()
    }

    pub fn key_options(&self) -> impl Iterator<Item = Vec<&ItemRef>> {
        self.required_keys
            .iter()
            .flatten()
            .map(|alts| alts.iter().flatten().collect::<Vec<_>>())
            .filter(|v| !v.is_empty())
    }

    pub fn on_map(&self, map_id: &str) -> bool {
        self.maps.iter().any(|m| m.id == map_id)
    }

    /// Точки на мапі (зони та можливі місця предметів).
    pub fn points_on(&self, map_id: &str) -> Vec<Pos> {
        let mut out = Vec::new();
        for z in self.zones.iter().flatten() {
            if z.map.as_ref().is_some_and(|m| m.id == map_id)
                && let Some(p) = z.position
            {
                out.push(p);
            }
        }
        for l in self.possible_locations.iter().flatten() {
            if l.map.as_ref().is_some_and(|m| m.id == map_id) {
                out.extend(l.positions.iter().flatten().copied());
            }
        }
        out
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskRequirement {
    #[serde(default, deserialize_with = "nn")]
    pub task: Named,
    /// Яким має бути попередній квест: complete, active або failed.
    #[serde(default, deserialize_with = "nn")]
    pub status: Vec<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CountedItem {
    #[serde(default, deserialize_with = "nn")]
    pub count: f64,
    #[serde(default, deserialize_with = "nn")]
    pub item: ItemRef,
    #[serde(default, deserialize_with = "nn")]
    pub attributes: Vec<Option<Attribute>>,
}

impl CountedItem {
    /// Чи потрібен предмет «знайденим у рейді».
    pub fn found_in_raid(&self) -> bool {
        self.attributes.iter().flatten().any(|a| {
            let key = format!("{} {}", a.r#type, a.name).to_lowercase();
            (key.contains("foundinraid") || key.contains("found_in_raid") || key.contains("found in raid"))
                && a.value.as_deref().is_none_or(|v| v != "false")
        })
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Rewards {
    #[serde(default, deserialize_with = "nn")]
    pub items: Vec<CountedItem>,
}

/// Умова торговця для квесту: рівень довіри (`level`) або репутація (`reputation`).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct TaskTraderReq {
    #[serde(default, deserialize_with = "nn")]
    pub trader: Named,
    #[serde(default, deserialize_with = "nn")]
    pub kind: String,
    #[serde(default, deserialize_with = "nn")]
    pub value: f64,
    /// «>=», «<=» тощо.
    #[serde(default, deserialize_with = "nn")]
    pub compare: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Task {
    pub id: String,
    #[serde(default, deserialize_with = "nn")]
    pub name: String,
    #[serde(default, deserialize_with = "nn")]
    pub min_player_level: i64,
    #[serde(default, deserialize_with = "nn")]
    pub experience: i64,
    #[serde(default, deserialize_with = "nn")]
    pub kappa_required: bool,
    /// «Any», «BEAR» або «USEC»: деякі квести є лише для однієї фракції.
    #[serde(default, deserialize_with = "nn")]
    pub faction_name: String,
    /// Квест відкривається сюжетним прогресом гри (внутрішні змінні гри чи діалог),
    /// який ми не бачимо: доступним вважаємо лише тоді, коли гра його вже видала.
    #[serde(default, deserialize_with = "nn")]
    pub story_gated: bool,
    /// З ким треба поговорити, щоб отримати квест.
    #[serde(default, deserialize_with = "nn")]
    pub talk_to: Vec<Named>,
    /// Скільки квестів торговця рівня `tier` треба виконати (0 — такої умови немає).
    #[serde(default, deserialize_with = "nn")]
    pub tier_need: i64,
    /// Рівень довіри торговця, до якого належить квест (0 — невідомо).
    #[serde(default, deserialize_with = "nn")]
    pub tier: i64,
    /// Умова з вікі, якої немає в даних («boreas», «eod»).
    #[serde(default, deserialize_with = "nn")]
    pub extra: String,
    /// Потрібний рівень престижу.
    #[serde(default, deserialize_with = "nn")]
    pub prestige: i64,
    /// Квести, після здачі яких цей уже не взяти (взаємовиключні).
    #[serde(default, deserialize_with = "nn")]
    pub excluded_by: Vec<String>,
    /// Після провалу квест можна взяти ще раз.
    #[serde(default, deserialize_with = "nn")]
    pub restartable: bool,
    /// Лічильник квестів уже набрано (рахує застосунок з прогресу гравця).
    #[serde(skip)]
    pub gate_open: bool,
    /// Опис узято з вікі: у даних tarkov.dev квесту ще немає.
    #[serde(skip)]
    pub from_wiki: bool,
    #[serde(default, deserialize_with = "nn")]
    pub lightkeeper_required: bool,
    #[serde(default)]
    pub wiki_link: Option<String>,
    #[serde(default, deserialize_with = "nn")]
    pub trader: Named,
    #[serde(default)]
    pub map: Option<Named>,
    #[serde(default, deserialize_with = "nn")]
    pub task_requirements: Vec<TaskRequirement>,
    /// Лише з json.tarkov.dev.
    #[serde(default, deserialize_with = "nn")]
    pub trader_requirements: Vec<TaskTraderReq>,
    #[serde(default, deserialize_with = "nn")]
    pub objectives: Vec<Objective>,
    #[serde(default, deserialize_with = "nn")]
    pub finish_rewards: Rewards,
}

// ---------------------------------------------------------------- схованка

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StationLevelReq {
    #[serde(default, deserialize_with = "nn")]
    pub level: i64,
    #[serde(default, deserialize_with = "nn")]
    pub station: Named,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TraderReq {
    #[serde(default, deserialize_with = "nn")]
    pub level: i64,
    #[serde(default, deserialize_with = "nn")]
    pub trader: Named,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SkillReq {
    /// Внутрішня назва навички, як у профілі гравця.
    #[serde(default, deserialize_with = "nn")]
    pub id: String,
    #[serde(default, deserialize_with = "nn")]
    pub name: String,
    #[serde(default, deserialize_with = "nn")]
    pub level: i64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StationLevel {
    #[serde(default, deserialize_with = "nn")]
    pub level: i64,
    #[serde(default, deserialize_with = "nn")]
    pub construction_time: i64,
    #[serde(default, deserialize_with = "nn")]
    pub description: String,
    #[serde(default, deserialize_with = "nn")]
    pub item_requirements: Vec<CountedItem>,
    #[serde(default, deserialize_with = "nn")]
    pub station_level_requirements: Vec<StationLevelReq>,
    #[serde(default, deserialize_with = "nn")]
    pub trader_requirements: Vec<TraderReq>,
    #[serde(default, deserialize_with = "nn")]
    pub skill_requirements: Vec<SkillReq>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Station {
    pub id: String,
    #[serde(default, deserialize_with = "nn")]
    pub name: String,
    #[serde(default, deserialize_with = "nn")]
    pub levels: Vec<StationLevel>,
}

impl Station {
    pub fn max_level(&self) -> i64 {
        self.levels.iter().map(|l| l.level).max().unwrap_or(0)
    }
}

// ---------------------------------------------------------------- мапи

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SpawnLocation {
    #[serde(default, deserialize_with = "nn")]
    pub name: String,
    #[serde(default, deserialize_with = "nn")]
    pub chance: f64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BossSpawn {
    #[serde(default, deserialize_with = "nn")]
    pub boss: Named,
    #[serde(default, deserialize_with = "nn")]
    pub spawn_chance: f64,
    #[serde(default, deserialize_with = "nn")]
    pub spawn_locations: Vec<SpawnLocation>,
    #[serde(default, deserialize_with = "nn")]
    pub escorts: Vec<Escort>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Escort {
    #[serde(default, deserialize_with = "nn")]
    pub boss: Named,
    #[serde(default, deserialize_with = "nn")]
    pub amount: Vec<EscortAmount>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct EscortAmount {
    #[serde(default, deserialize_with = "nn")]
    pub count: i64,
    #[serde(default, deserialize_with = "nn")]
    pub chance: f64,
}

// ---------------------------------------------------------------- торговці й боси

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Trader {
    pub id: String,
    #[serde(default, deserialize_with = "nn")]
    pub name: String,
    #[serde(default, deserialize_with = "nn")]
    pub normalized_name: String,
    /// Коли торговець оновить асортимент (ISO-час).
    #[serde(default)]
    pub reset_time: Option<String>,
    #[serde(default)]
    pub image_link: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct BodyPart {
    #[serde(default, deserialize_with = "nn")]
    pub id: String,
    #[serde(default, deserialize_with = "nn")]
    pub max: i64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct BossLoot {
    pub id: String,
    /// Як часто трапляється, %.
    #[serde(default)]
    pub prevalence: Option<f64>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Boss {
    #[serde(default, deserialize_with = "nn")]
    pub id: String,
    #[serde(default, deserialize_with = "nn")]
    pub name: String,
    #[serde(default, deserialize_with = "nn")]
    pub normalized_name: String,
    #[serde(default)]
    pub image_portrait_link: Option<String>,
    #[serde(default, deserialize_with = "nn")]
    pub health: Vec<BodyPart>,
    #[serde(default, deserialize_with = "nn")]
    pub items: Vec<BossLoot>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Extract {
    #[serde(default, deserialize_with = "nn")]
    pub name: String,
    #[serde(default, deserialize_with = "nn")]
    pub faction: String,
    #[serde(default)]
    pub position: Option<Pos>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Transit {
    #[serde(default, deserialize_with = "nn")]
    pub description: String,
    #[serde(default)]
    pub position: Option<Pos>,
}

/// Звіт спільноти про те, на якій мапі бачили Goons (Knight, Big Pipe, Birdeye).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GoonReport {
    #[serde(default)]
    pub map: Option<Named>,
    #[serde(default, deserialize_with = "nn")]
    pub timestamp: String,
}

impl GoonReport {
    /// Unix-час у секундах (API віддає мілісекунди рядком).
    pub fn unix_secs(&self) -> Option<u64> {
        let v: u64 = self.timestamp.trim().parse().ok()?;
        Some(if v > 10_000_000_000 { v / 1000 } else { v })
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MapInfo {
    pub id: String,
    #[serde(default, deserialize_with = "nn")]
    pub name: String,
    #[serde(default, deserialize_with = "nn")]
    pub normalized_name: String,
    /// Внутрішня назва локації в грі (як у логах, напр. `RezervBase`).
    #[serde(default, deserialize_with = "nn")]
    pub name_id: String,
    #[serde(default, deserialize_with = "nn")]
    pub description: String,
    #[serde(default)]
    pub wiki: Option<String>,
    #[serde(default, deserialize_with = "nn")]
    pub players: String,
    #[serde(default, deserialize_with = "nn")]
    pub raid_duration: i64,
    #[serde(default, deserialize_with = "nn")]
    pub enemies: Vec<String>,
    #[serde(default, deserialize_with = "nn")]
    pub bosses: Vec<BossSpawn>,
    #[serde(default, deserialize_with = "nn")]
    pub extracts: Vec<Extract>,
    #[serde(default, deserialize_with = "nn")]
    pub transits: Vec<Transit>,
    #[serde(default, deserialize_with = "nn")]
    pub spawns: Vec<Spawn>,
    #[serde(default, deserialize_with = "nn")]
    pub locks: Vec<Lock>,
    #[serde(default, deserialize_with = "nn")]
    pub switches: Vec<Switch>,
    #[serde(default, deserialize_with = "nn")]
    pub hazards: Vec<Hazard>,
    #[serde(default, deserialize_with = "nn")]
    pub stationary_weapons: Vec<MapObject>,
    #[serde(default, deserialize_with = "nn")]
    pub loot_containers: Vec<MapObject>,
    #[serde(default, deserialize_with = "nn")]
    pub btr_stops: Vec<MapObject>,
}

/// Точка появи гравця або ботів.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Spawn {
    #[serde(default)]
    pub position: Option<Pos>,
    #[serde(default, deserialize_with = "nn")]
    pub sides: Vec<String>,
    #[serde(default, deserialize_with = "nn")]
    pub categories: Vec<String>,
    #[serde(default, deserialize_with = "nn")]
    pub zone_name: String,
}

impl Spawn {
    fn is_player(&self) -> bool {
        self.categories.iter().any(|c| c == "player")
    }
    pub fn is_pmc(&self) -> bool {
        self.is_player() && self.sides.iter().any(|s| s == "pmc" || s == "all")
    }
    pub fn is_scav(&self) -> bool {
        self.is_player() && self.sides.iter().any(|s| s == "scav")
    }
}

/// Замкнені двері чи контейнер і ключ до них.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Lock {
    #[serde(default, deserialize_with = "nn")]
    pub lock_type: String,
    #[serde(default)]
    pub key: Option<ItemRef>,
    #[serde(default, deserialize_with = "nn")]
    pub needs_power: bool,
    #[serde(default)]
    pub position: Option<Pos>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Switch {
    #[serde(default, deserialize_with = "nn")]
    pub name: String,
    #[serde(default)]
    pub position: Option<Pos>,
}

/// Небезпечна зона: мінне поле, снайпер тощо; `outline` — межа зони.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Hazard {
    #[serde(default, deserialize_with = "nn")]
    pub hazard_type: String,
    #[serde(default, deserialize_with = "nn")]
    pub name: String,
    #[serde(default)]
    pub position: Option<Pos>,
    #[serde(default, deserialize_with = "nn")]
    pub outline: Vec<Pos>,
}

/// Об'єкт на мапі з назвою: стаціонарна зброя, контейнер, зупинка БТР.
/// GraphQL віддає назву вкладеною, а координати БТР — без `position`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MapObject {
    #[serde(default, deserialize_with = "nn")]
    pub name: String,
    #[serde(default)]
    pub stationary_weapon: Option<Named>,
    #[serde(default)]
    pub loot_container: Option<Named>,
    /// Тип контейнера незалежно від мови (`weapon-box`, `safe`…); лише з json.tarkov.dev.
    #[serde(default, deserialize_with = "nn")]
    pub normalized_name: String,
    #[serde(default)]
    pub position: Option<Pos>,
    #[serde(default)]
    pub x: Option<f64>,
    #[serde(default)]
    pub y: Option<f64>,
    #[serde(default)]
    pub z: Option<f64>,
}

impl MapObject {
    pub fn label(&self) -> &str {
        [&self.name, self.stationary_weapon.as_ref().map_or(&self.name, |n| &n.name), self.loot_container.as_ref().map_or(&self.name, |n| &n.name)]
            .into_iter()
            .find(|s| !s.is_empty())
            .map_or("", String::as_str)
    }
    pub fn pos(&self) -> Option<Pos> {
        self.position.or(match (self.x, self.z) {
            (Some(x), Some(z)) => Some(Pos { x, y: self.y.unwrap_or(0.0), z }),
            _ => None,
        })
    }
}

// ---------------------------------------------------------------- крафт і бартер

impl CountedItem {
    /// Інструмент: потрібен для крафту, але не витрачається.
    pub fn is_tool(&self) -> bool {
        self.attributes.iter().flatten().any(|a| {
            (a.r#type == "tool" || a.name == "tool") && a.value.as_deref().is_none_or(|v| v != "false")
        })
    }
}

/// Крафт у схованці.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Craft {
    #[serde(default, deserialize_with = "nn")]
    pub id: String,
    #[serde(default, deserialize_with = "nn")]
    pub station: Named,
    #[serde(default, deserialize_with = "nn")]
    pub level: i64,
    /// Тривалість у секундах.
    #[serde(default, deserialize_with = "nn")]
    pub duration: i64,
    #[serde(default, deserialize_with = "nn")]
    pub required_items: Vec<CountedItem>,
    #[serde(default, deserialize_with = "nn")]
    pub reward_items: Vec<CountedItem>,
    #[serde(default)]
    pub task_unlock: Option<Named>,
}

/// Бартер у торговця.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Barter {
    #[serde(default, deserialize_with = "nn")]
    pub id: String,
    #[serde(default, deserialize_with = "nn")]
    pub trader: Named,
    #[serde(default, deserialize_with = "nn")]
    pub level: i64,
    #[serde(default, deserialize_with = "nn")]
    pub required_items: Vec<CountedItem>,
    #[serde(default, deserialize_with = "nn")]
    pub reward_items: Vec<CountedItem>,
    #[serde(default)]
    pub task_unlock: Option<Named>,
    #[serde(default, deserialize_with = "nn")]
    pub buy_limit: i64,
}

// ---------------------------------------------------------------- запити

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Items,
    Tasks,
    Hideout,
    Maps,
    Goons,
    Traders,
    Bosses,
    Crafts,
    Barters,
}

const IREF: &str = "{ id name shortName iconLink }";
const POS: &str = "{ x y z }";

impl Kind {
    pub fn key(self) -> &'static str {
        match self {
            Kind::Items => "items",
            Kind::Tasks => "tasks",
            Kind::Hideout => "hideoutStations",
            Kind::Maps => "maps",
            Kind::Goons => "goonReports",
            Kind::Traders => "traders",
            Kind::Bosses => "bosses",
            Kind::Crafts => "crafts",
            Kind::Barters => "barters",
        }
    }

    /// Варіанти набору полів: від найповнішого до найпростішого (якщо API щось не підтримує).
    fn field_variants(self) -> Vec<String> {
        match self {
            Kind::Items => vec![
                "{ id name shortName avg24hPrice low24hPrice lastLowPrice changeLast48hPercent \
                 high24hPrice lastOfferCount updated \
                 basePrice width height weight wikiLink link iconLink types \
                 sellFor { priceRUB vendor { name normalizedName } } \
                 buyFor { priceRUB vendor { name normalizedName ... on TraderOffer { minTraderLevel } } } \
                 properties { __typename \
                   ... on ItemPropertiesAmmo { caliber damage armorDamage penetrationPower \
                   fragmentationChance projectileCount initialSpeed tracer ammoType } \
                   ... on ItemPropertiesWeapon { caliber } \
                   ... on ItemPropertiesArmor { class durability material { name } zones ergoPenalty speedPenalty turnPenalty } \
                   ... on ItemPropertiesChestRig { class durability material { name } zones ergoPenalty speedPenalty turnPenalty } \
                   ... on ItemPropertiesHelmet { class durability material { name } ergoPenalty speedPenalty turnPenalty } \
                   ... on ItemPropertiesArmorAttachment { class durability material { name } } \
                   ... on ItemPropertiesGlasses { class durability material { name } } } }"
                    .into(),
                "{ id name shortName avg24hPrice low24hPrice lastLowPrice changeLast48hPercent \
                 high24hPrice lastOfferCount updated \
                 basePrice width height wikiLink link iconLink types \
                 sellFor { priceRUB vendor { name normalizedName } } \
                 buyFor { priceRUB vendor { name normalizedName } } }"
                    .into(),
            ],
            Kind::Tasks => {
                let geo = format!("zones {{ map {{ id }} position {POS} }} requiredKeys {IREF}");
                let detailed = format!(
                    "{{ id name minPlayerLevel experience kappaRequired lightkeeperRequired wikiLink factionName \
                     trader {{ id name }} map {{ id name }} \
                     taskRequirements {{ task {{ id name }} status }} \
                     objectives {{ id type description optional maps {{ id name }} \
                       ... on TaskObjectiveBasic {{ {geo} }} \
                       ... on TaskObjectiveItem {{ items {IREF} count foundInRaid {geo} }} \
                       ... on TaskObjectiveMark {{ markerItem {IREF} {geo} }} \
                       ... on TaskObjectiveQuestItem {{ questItem {IREF} count {geo} \
                             possibleLocations {{ map {{ id }} positions {POS} }} }} \
                       ... on TaskObjectiveShoot {{ count {geo} }} \
                       ... on TaskObjectiveUseItem {{ useAny {IREF} count {geo} }} }} \
                     finishRewards {{ items {{ count item {IREF} }} }} }}"
                );
                let basic = "{ id name minPlayerLevel experience kappaRequired lightkeeperRequired wikiLink factionName \
                     trader { id name } map { id name } \
                     taskRequirements { task { id name } status } \
                     objectives { id type description optional maps { id name } } \
                     finishRewards { items { count item { id name } } } }"
                    .to_string();
                vec![detailed, basic]
            }
            Kind::Hideout => vec![
                format!(
                    "{{ id name levels {{ level constructionTime description \
                     itemRequirements {{ count item {IREF} attributes {{ type name value }} }} \
                     stationLevelRequirements {{ level station {{ id name }} }} \
                     traderRequirements {{ level trader {{ id name }} }} \
                     skillRequirements {{ name level }} }} }}"
                ),
                "{ id name levels { level constructionTime description \
                 itemRequirements { count item { id name } } \
                 stationLevelRequirements { level station { id name } } \
                 traderRequirements { level trader { id name } } \
                 skillRequirements { name level } } }"
                    .into(),
            ],
            Kind::Maps => vec![
                format!(
                    "{{ id name normalizedName nameId description wiki players raidDuration enemies \
                     bosses {{ boss {{ id name }} spawnChance spawnLocations {{ name chance }} \
                       escorts {{ boss {{ id name }} amount {{ count chance }} }} }} \
                     extracts {{ name faction position {POS} }} \
                     transits {{ description position {POS} }} \
                     spawns {{ zoneName position {POS} sides categories }} \
                     locks {{ lockType needsPower key {IREF} position {POS} }} \
                     switches {{ name position {POS} }} \
                     hazards {{ hazardType name position {POS} outline {POS} }} \
                     stationaryWeapons {{ stationaryWeapon {{ name }} position {POS} }} \
                     lootContainers {{ lootContainer {{ name }} position {POS} }} \
                     btrStops {{ name x y z }} }}"
                ),
                format!(
                    "{{ id name normalizedName nameId description wiki players raidDuration enemies \
                     bosses {{ boss {{ id name }} spawnChance spawnLocations {{ name chance }} }} \
                     extracts {{ name faction position {POS} }} \
                     transits {{ description position {POS} }} }}"
                ),
                "{ id name normalizedName description wiki players raidDuration enemies \
                 bosses { boss { id name } spawnChance spawnLocations { name chance } } \
                 extracts { name faction } }"
                    .into(),
            ],
            Kind::Goons => vec!["{ map { id name } timestamp }".into()],
            Kind::Traders => vec!["{ id name normalizedName resetTime imageLink }".into()],
            Kind::Bosses => vec!["{ id name normalizedName imagePortraitLink health { id max } items { id } }".into()],
            Kind::Crafts => vec![format!(
                "{{ id station {{ id name }} level duration taskUnlock {{ id name }} \
                 requiredItems {{ count item {IREF} attributes {{ type name value }} }} \
                 rewardItems {{ count item {IREF} }} }}"
            )],
            Kind::Barters => vec![format!(
                "{{ id trader {{ id name }} level buyLimit taskUnlock {{ id name }} \
                 requiredItems {{ count item {IREF} }} \
                 rewardItems {{ count item {IREF} }} }}"
            )],
        }
    }
}

/// Режим для tarkov.dev: «Сезон» використовує дані PvP.
pub fn api_mode(game_mode: &str) -> &'static str {
    if game_mode == "pve" { "pve" } else { "regular" }
}

fn client() -> Result<reqwest::blocking::Client, String> {
    reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(90))
        .user_agent(concat!("eft-helper/", env!("CARGO_PKG_VERSION")))
        .build()
        .map_err(|e| e.to_string())
}

/// Завантажує дані одного типу. `lang` — en/ru/…, `mode` — regular (PvP) або pve.
/// Якщо GraphQL-сервер не відповідає, бере ті самі дані зі знімків json.tarkov.dev.
pub fn fetch<T: DeserializeOwned>(kind: Kind, lang: &str, mode: &str) -> Result<T, String> {
    use std::sync::atomic::Ordering;
    match fetch_graphql(kind, lang, mode) {
        Ok(v) => {
            USED_FALLBACK.store(false, Ordering::Relaxed);
            Ok(v)
        }
        Err(e) => {
            let fallback = crate::snapshot::fetch(kind, lang, mode).and_then(|v| {
                serde_json::from_value(v).map_err(|e| tf!("розбір «{}»: {}", kind.key(), e))
            });
            if fallback.is_ok() {
                USED_FALLBACK.store(true, Ordering::Relaxed);
            }
            fallback.map_err(|e2| format!("{e}\n{}: {e2}", crate::i18n::tr("запасне джерело json.tarkov.dev")))
        }
    }
}

/// Назва предмета або квесту іншою мовою — щоб шукати і англійською, і російською.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NameRow {
    pub id: String,
    #[serde(default, deserialize_with = "nn")]
    pub name: String,
    #[serde(default, deserialize_with = "nn")]
    pub short_name: String,
}

/// Лише id і назви предметів (`Kind::Items`) або квестів (`Kind::Tasks`) мовою `lang`.
pub fn fetch_names(kind: Kind, lang: &str) -> Result<Vec<NameRow>, String> {
    let fields = if kind == Kind::Items { "{ id name shortName }" } else { "{ id name }" };
    let key = kind.key();
    let query = format!("{{ {key}(lang: {lang}) {fields} }}");
    match client().and_then(|c| run(&c, &query, key)) {
        Ok(v) => Ok(v),
        Err(e) => crate::snapshot::names(kind, lang)
            .map_err(|e2| format!("{e}\n{}: {e2}", crate::i18n::tr("запасне джерело json.tarkov.dev"))),
    }
}

/// Чи останні дані прийшли із запасного джерела (для рядка стану).
pub static USED_FALLBACK: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

fn fetch_graphql<T: DeserializeOwned>(kind: Kind, lang: &str, mode: &str) -> Result<T, String> {
    let client = client()?;
    let key = kind.key();
    let mut last_err = String::new();
    for fields in kind.field_variants() {
        // Деякі запити можуть не підтримувати gameMode — тоді пробуємо без нього.
        let attempts = [
            format!("{{ {key}(lang: {lang}, gameMode: {mode}) {fields} }}"),
            format!("{{ {key}(lang: {lang}) {fields} }}"),
        ];
        for q in &attempts {
            match run(&client, q, key) {
                Ok(v) => return Ok(v),
                Err(e) => {
                    // Сервер недоступний — інші варіанти запиту не допоможуть.
                    let fatal = e.contains(crate::i18n::tr("мережа")) || e.contains("unavailable");
                    last_err = e;
                    if fatal {
                        return Err(last_err);
                    }
                }
            }
        }
    }
    Err(last_err)
}

fn run<T: DeserializeOwned>(
    client: &reqwest::blocking::Client,
    query: &str,
    key: &str,
) -> Result<T, String> {
    let resp = client
        .post(API_URL)
        .json(&serde_json::json!({ "query": query }))
        .send()
        .map_err(|e| tf!("мережа: {}", e))?;
    let status = resp.status();
    let body: serde_json::Value = resp
        .json()
        .map_err(|e| tf!("некоректна відповідь (HTTP {}): {}", status, e))?;

    if let Some(data) = body.get("data").and_then(|d| d.get(key))
        && !data.is_null()
    {
        return serde_json::from_value(data.clone()).map_err(|e| tf!("розбір «{}»: {}", key, e));
    }
    let errs = body
        .get("errors")
        .map(|e| e.to_string())
        .unwrap_or_else(|| format!("HTTP {status}"));
    Err(format!("API ({key}): {errs}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn step_text_has_the_count() {
        let step = |kind: &str, text: &str, count| Objective { r#type: kind.into(), description: text.into(), count, ..Default::default() };
        assert_eq!(step("shoot", "Устранить Диких", 15).text(), "Устранить Диких\u{a0}—\u{a0}15");
        assert_eq!(step("giveItem", "Передать предметы", 3).text(), "Передать предметы\u{a0}—\u{a0}3");
        assert_eq!(step("shoot", "Устранить Решалу", 1).text(), "Устранить Решалу");
        assert_eq!(step("giveItem", "Hand over 1,000,000 RUB", 1_000_000).text(), "Hand over 1,000,000 RUB");
        assert_eq!(step("globalVariable", "Поговорить", 2).text(), "Поговорить");
    }

    #[test]
    fn parses_items_with_nulls() {
        let json = r#"[{"id":"a","name":"Salewa","shortName":"Salewa","avg24hPrice":null,
            "lastLowPrice":25000,"changeLast48hPercent":-3.5,"basePrice":15000,"width":1,"height":2,
            "wikiLink":null,"link":"https://tarkov.dev/item/salewa","types":null,
            "sellFor":[{"priceRUB":9000,"vendor":{"name":"Therapist","normalizedName":"therapist"}},
                       {"priceRUB":25000,"vendor":{"name":"Flea Market","normalizedName":"flea-market"}}],
            "buyFor":null}]"#;
        let items: Vec<Item> = serde_json::from_str(json).unwrap();
        let it = &items[0];
        assert_eq!(it.flea(), Some(25000));
        assert_eq!(it.best_trader().unwrap().vendor.name, "Therapist");
        assert_eq!(it.per_slot(), 12500);
        assert!(it.buy_for.is_empty());
    }

    #[test]
    fn caliber_names() {
        assert_eq!(caliber_name("Caliber556x45NATO"), "5.56x45 NATO");
        assert_eq!(caliber_name("Caliber762x54R"), "7.62x54R");
        assert_eq!(caliber_name("Caliber9x19PARA"), "9x19 PARA");
        assert_eq!(caliber_name("Caliber127x55"), "12.7x55");
        assert_eq!(caliber_name("Caliber1143x23ACP"), "11.43x23 ACP");
        assert_eq!(caliber_name("Caliber57x28"), "5.7x28");
        assert_eq!(caliber_name("Caliber12g"), "12g");
        assert_eq!(caliber_name("Caliber366TKM"), ".366 TKM");
        assert_eq!(caliber_name("Caliber40x46"), "40x46");
        assert_eq!(caliber_name("Caliber40mmRU"), "40mm RU");
    }

    #[test]
    fn parses_tasks_hideout_maps() {
        let t: Vec<Task> = serde_json::from_str(r#"[{"id":"t","name":"Debut","minPlayerLevel":null,
            "experience":1700,"kappaRequired":true,"lightkeeperRequired":null,"wikiLink":null,
            "trader":{"id":"p","name":"Prapor"},"map":null,"taskRequirements":[],
            "objectives":[{"type":"shoot","description":"Kill Scavs","optional":false,"maps":[{"id":"c","name":"Customs"}]}],
            "finishRewards":{"items":[{"count":15000,"item":{"id":"r","name":"Roubles"}}]}}]"#).unwrap();
        assert_eq!(t[0].objectives[0].maps[0].name, "Customs");
        let s: Vec<Station> = serde_json::from_str(r#"[{"id":"s","name":"Medstation","levels":[{"level":1,
            "constructionTime":3600,"description":null,"itemRequirements":[{"count":2,"item":{"id":"x","name":"Bandage"}}],
            "stationLevelRequirements":null,"traderRequirements":[{"level":1,"trader":{"id":"t","name":"Therapist"}}],
            "skillRequirements":[]}]}]"#).unwrap();
        assert_eq!(s[0].max_level(), 1);
        let m: Vec<MapInfo> = serde_json::from_str(r#"[{"id":"m","name":"Customs","normalizedName":"customs",
            "description":"x","wiki":null,"players":"8-12","raidDuration":40,"enemies":["Reshala"],
            "bosses":[{"boss":{"id":"b","name":"Reshala"},"spawnChance":0.38,"spawnLocations":[{"name":"Dorms","chance":0.5}]}],
            "extracts":[{"name":"ZB-1011","faction":"pmc"}]}]"#).unwrap();
        assert_eq!(m[0].bosses[0].boss.name, "Reshala");
    }
}
