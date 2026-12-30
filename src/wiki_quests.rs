//! Квести з Escape from Tarkov Wiki (CC BY-NC-SA), яких немає в даних tarkov.dev.
//!
//! Нові квести з'являються на вікі за кілька годин, а в даних tarkov.dev — пізніше, іноді
//! через місяці. Тому звіряємо весь список чинних квестів вікі. Доки їх там немає, беремо опис зі сторінок вікі.
//! Справжній id і назву російською дає російська вікі (поле `node`). Якщо сторінки там ще немає, id має
//! вигляд `wiki:<назва сторінки>`, і з логів гри такий квест не позначається.
//! Переклад кроків і точки на мапі — у `wiki_steps.txt`.

use std::collections::{HashMap, HashSet};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::api::{Item, ItemRef, MapInfo, Named, Objective, Pos, Task, TaskRequirement, TaskTraderReq, Trader, Zone};
use crate::i18n::{self, Lang};
use crate::photos::{self, encode, page_title, plain};
use crate::store::{self, Cached, Progress};

const FILE: &str = "cache_wiki_quests.json";
/// Як часто перечитувати вікі (секунди).
const FRESH: u64 = 3600;
const PREFIX: &str = "wiki:";
/// Російська вікі: лише там записано id квестів з гри.
const API_RU: &str = "https://escapefromtarkov.fandom.com/ru/api.php";
const STEPS: &str = include_str!("wiki_steps.txt");
/// Назви з гри для квестів, у яких ще немає сторінки в російській вікі.
const TITLES: &[(&str, &str)] = &[
    ("Cheer Up (2026)", "Точка опоры"),
    ("Christmas Dinner (2026)", "Новогодний стол"),
    ("Holiday Beyond the Means (2026)", "Праздник не по средствам"),
    ("No One Walks Away from This Business", "Из этого бизнеса не уходят"),
    ("The Guiding Hand - Failed Retreat", "На поводу. Сорванный отход"),
    ("The Guiding Hand - Trails", "На поводу. Тропы"),
];

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Page {
    pub title: String,
    trader: String,
    maps: Vec<String>,
    previous: Vec<String>,
    next: Vec<String>,
    /// Попередній квест досить узяти, а не здати.
    accept: bool,
    /// Умова відкриття словами вікі, якщо це не просто попередній квест.
    condition: String,
    /// Квести, з яких можна виконати лише один.
    rivals: Vec<String>,
    /// Рівень гравця: PvP і PvE.
    level: [i64; 2],
    /// Потрібний престиж.
    prestige: i64,
    /// Рівень довіри торговця (0 — не вказано).
    loyalty: i64,
    experience: i64,
    /// Лише для сезонного режиму.
    season: bool,
    steps: Vec<Step>,
    /// Id квесту в грі з російської вікі (порожньо — невідомо).
    node: String,
    title_ru: String,
    /// Кроки російською, якщо їх там стільки ж.
    steps_ru: Vec<String>,
}

/// Переклад і точки кроку: текст вікі, українською, російською, точки.
struct Row {
    en: &'static str,
    uk: &'static str,
    ru: &'static str,
    points: Vec<(&'static str, Pos)>,
}

fn point(s: &'static str) -> Option<(&'static str, Pos)> {
    let (map, at) = s.trim().split_once(':')?;
    let mut n = at.split(',').map(|x| x.trim().parse::<f64>());
    Some((map, Pos { x: n.next()?.ok()?, y: n.next()?.ok()?, z: n.next()?.ok()? }))
}

fn rows() -> &'static Vec<Row> {
    static ROWS: std::sync::LazyLock<Vec<Row>> = std::sync::LazyLock::new(|| {
        STEPS
            .lines()
            .filter(|l| !l.starts_with('#') && !l.trim().is_empty())
            .filter_map(|l| {
                let mut c = l.split('|').map(str::trim);
                let (en, uk, ru) = (c.next()?, c.next()?, c.next()?);
                Some(Row { en, uk, ru, points: c.next().unwrap_or("").split(';').filter_map(point).collect() })
            })
            .collect()
    });
    &ROWS
}

fn row(text: &str) -> Option<&'static Row> {
    rows().iter().find(|r| r.en == text)
}

/// Текст вікі зрозумілою мовою: українською — для українського інтерфейсу, російською — для назв з гри російською.
fn say(text: &str, ru: Option<&String>, lang: &str) -> String {
    let row = row(text);
    match row {
        Some(r) if i18n::current() == Lang::Uk => r.uk.to_string(),
        _ if lang == "ru" => ru.cloned().or_else(|| row.map(|r| r.ru.to_string())).unwrap_or_else(|| text.to_string()),
        _ => text.to_string(),
    }
}

/// Кроки зі сторінки або шаблону російської вікі.
fn list_ru(text: &str) -> Vec<String> {
    text.lines()
        .map(str::trim)
        .take_while(|l| !l.starts_with("<noinclude") && !l.starts_with("{{navbar"))
        .filter_map(|l| l.strip_prefix('*'))
        .map(|l| plain(l.trim_start_matches('*').trim()))
        .filter(|l| !l.is_empty())
        .collect()
}

/// Id квесту й кроки зі сторінки російської вікі.
fn parse_ru(text: &str) -> (String, Vec<String>) {
    let node = text
        .lines()
        .filter_map(|l| l.trim().strip_prefix('|')?.split_once('='))
        .find(|(k, _)| k.trim() == "node")
        .map(|(_, v)| v.trim().to_lowercase())
        .filter(|v| v.len() == 24 && v.chars().all(|c| c.is_ascii_hexdigit()))
        .unwrap_or_default();
    let mut on = false;
    let mut body = String::new();
    for l in text.lines() {
        if l.trim().starts_with("==") {
            on = l.trim_matches([' ', '=']).starts_with("Цел");
        } else if on {
            body.push_str(l);
            body.push('\n');
        }
    }
    (node, list_ru(&body))
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
struct Step {
    text: String,
    links: Vec<String>,
    optional: bool,
    /// Скільки треба в сезонному режимі, якщо не стільки ж (0 — так само).
    seasonal: i64,
}

/// «Hand over 5 (2 in PvP S) found…» → («Hand over 5 found…», 2).
fn split_seasonal(text: &str) -> (String, i64) {
    let cut = || {
        let (head, rest) = text.split_once(" (")?;
        let (inside, tail) = rest.split_once(")")?;
        Some((format!("{head}{tail}"), inside.strip_suffix(" in PvP S")?.trim().parse().ok()?))
    };
    cut().unwrap_or_else(|| (text.to_string(), 0))
}

/// Рік у назві потрібен лише вікі: «Точка опоры (2026)».
fn without_year(title: &str) -> &str {
    match title.rsplit_once(" (") {
        Some((name, y)) if y.len() == 5 && y.starts_with("20") => name,
        _ => title,
    }
}

pub fn is_wiki(id: &str) -> bool {
    id.starts_with(PREFIX)
}

/// Сторінки, на які посилається текст: `[[Scavs|Диких]]` → `Scavs`.
fn links(s: &str) -> Vec<String> {
    s.split("[[")
        .skip(1)
        .filter_map(|x| x.split_once("]]"))
        .map(|(x, _)| x.split(['|', '#']).next().unwrap_or("").trim().replace('_', " "))
        .filter(|x| !x.is_empty() && !x.contains(':') || x.starts_with("UNTAR Control:"))
        .collect()
}

fn number(s: &str) -> Option<i64> {
    s.split(|c: char| !c.is_ascii_digit() && c != ',').map(|w| w.replace(',', "")).find(|w| !w.is_empty())?.parse().ok()
}

/// Кількість у тексті кроку: лише окреме число, а не «V3» чи «7.62x39».
fn amount(s: &str) -> Option<i64> {
    s.split_whitespace().find(|w| w.chars().all(|c| c.is_ascii_digit() || c == ',')).and_then(number)
}

/// Квест зі сторінки вікі; `None` — це не квест EFT або його вже немає в грі.
fn parse(title: &str, text: &str) -> Option<Page> {
    // Непарні лапки в назві — помилково створений дублікат сторінки.
    if text.contains("{{Historical") || title.matches('"').count() % 2 == 1 {
        return None;
    }
    // Квести подій: лише цьогорічні (з роком у назві) та сезонні, решта — недоглянуті старі сторінки й Arena.
    let season = text.contains("Must be playing in the [[Season");
    if text.contains("{{Event content") && !season && without_year(title) == title {
        return None;
    }
    let body = &text[text.find("{{Infobox quest")?..];
    let mut fields: HashMap<String, String> = HashMap::new();
    let mut key = String::new();
    for line in body.lines().skip(1) {
        let line = line.trim();
        if line.starts_with("}}") {
            break;
        }
        if let Some((k, v)) = line.strip_prefix('|').and_then(|l| l.split_once('=')) {
            key = k.trim().to_lowercase();
            fields.insert(key.clone(), v.to_string());
        } else if let Some(v) = fields.get_mut(&key) {
            v.push(' ');
            v.push_str(line);
        }
    }
    let field = |k: &str| fields.get(k).map(String::as_str).unwrap_or("");
    let maps = links(field("location"));
    if maps.iter().any(|m| m == "Arena") {
        return None;
    }
    let mut section = String::new();
    let (mut steps, mut experience, mut needs) = (Vec::new(), 0, Vec::new());
    for line in body.lines().map(str::trim) {
        if line.starts_with("==") && line.ends_with("==") {
            section = line.trim_matches(['=', ' ']).to_lowercase();
        } else if let Some(item) = line.strip_prefix('*') {
            let item = item.trim_start_matches('*').trim();
            if section == "objectives" && !item.is_empty() {
                let text = plain(item);
                let short = text.trim_start_matches("(Optional)").trim();
                let optional = short.len() < text.len();
                let (text, seasonal) = split_seasonal(short);
                steps.push(Step { optional, text, links: links(item), seasonal });
            } else if section == "requirements" && !item.contains("Must be playing in the [[Season") {
                needs.push(plain(item).trim_end_matches('.').to_string());
            } else if section == "rewards" && experience == 0 && (item.contains("[[EXP]]") || item.contains("[[Experience]]")) {
                experience = number(item).unwrap_or(0);
            }
        }
    }
    let before = field("previous");
    let mut previous = links(before);
    // «See requirements» веде на цю саму сторінку.
    previous.retain(|t| t != title);
    if before.contains(">or<") {
        previous.clear();
        needs.push(plain(&before.replace("<br/>", " ").replace("<br>", " ")));
    }
    let level = field("pmc level");
    let pvp = number(level).unwrap_or(0);
    let pve = level.split_once("PvE").and_then(|(_, x)| number(x)).unwrap_or(pvp);
    let prestige = title.split_once("(Prestige ").and_then(|(_, x)| number(x)).map_or(0, |n| n - 1);
    let rivals = text.split_once("{{Multiple choice").and_then(|(_, x)| x.split_once("}}")).map(|(x, _)| links(x)).unwrap_or_default();
    Some(Page {
        title: title.to_string(),
        trader: links(field("given by")).into_iter().next()?,
        maps,
        previous,
        accept: before.trim_start().starts_with("Accept"),
        condition: needs.join("; "),
        rivals,
        level: [pvp, pve],
        prestige,
        next: links(field("leads to")),
        loyalty: number(field("ll requirement")).unwrap_or(0),
        experience,
        season,
        steps,
        ..Default::default()
    })
    .filter(|p| !p.steps.is_empty())
}

fn query(client: &reqwest::blocking::Client, params: &str) -> Result<Value, String> {
    ask(client, photos::API, params)
}

fn ask(client: &reqwest::blocking::Client, api: &str, params: &str) -> Result<Value, String> {
    client
        .get(format!("{api}?format=json&formatversion=2&action=query&{params}"))
        .send()
        .and_then(|r| r.error_for_status())
        .and_then(|r| r.json())
        .map_err(|e| e.to_string())
}

/// Усі сторінки категорії вікі.
fn category(client: &reqwest::blocking::Client, name: &str) -> Result<Vec<String>, String> {
    let (mut out, mut next) = (Vec::new(), String::new());
    loop {
        let v = query(client, &format!("list=categorymembers&cmtitle=Category:{name}&cmnamespace=0&cmlimit=500&cmprop=title{next}"))?;
        // Без списку не можна вирішити, яких квестів бракує.
        let list = v["query"]["categorymembers"].as_array().ok_or("вікі: немає списку")?;
        out.extend(list.iter().filter_map(|x| x["title"].as_str()).map(str::to_string));
        match v["continue"]["cmcontinue"].as_str() {
            Some(c) => next = format!("&cmcontinue={}", encode(c)),
            None => return Ok(out),
        }
    }
}

/// Чи є сторінка серед відомих: «Immunity (quest)» — це квест «Immunity».
fn known(title: &str, real: &HashSet<String>) -> bool {
    real.contains(title) || title.strip_suffix(" (quest)").is_some_and(|t| real.contains(t))
}

/// Доповнити квести id, назвою і кроками з російської вікі. Немає її — лишається англійська.
fn add_russian(client: &reqwest::blocking::Client, pages: &mut [Page]) {
    let mut names: Vec<String> = Vec::new();
    for p in pages.iter().filter(|p| !p.title_ru.is_empty()) {
        names.push(p.title_ru.clone());
        names.push(format!("Шаблон:{} (цель квеста)", p.title_ru));
    }
    let mut texts: HashMap<String, String> = HashMap::new();
    for chunk in names.chunks(20) {
        let Ok(v) = ask(client, API_RU, &format!("prop=revisions&rvprop=content&rvslots=main&titles={}", encode(&chunk.join("|")))) else { return };
        for p in v["query"]["pages"].as_array().into_iter().flatten() {
            if let (Some(t), Some(text)) = (p["title"].as_str(), p["revisions"][0]["slots"]["main"]["content"].as_str()) {
                texts.insert(t.to_string(), text.to_string());
            }
        }
    }
    for p in pages.iter_mut() {
        let Some(text) = texts.get(&p.title_ru) else {
            p.title_ru.clear();
            continue;
        };
        let (node, mut steps) = parse_ru(text);
        if steps.is_empty() {
            steps = texts.get(&format!("Шаблон:{} (цель квеста)", p.title_ru)).map(|t| list_ru(t)).unwrap_or_default();
        }
        p.node = node;
        if steps.len() == p.steps.len() {
            p.steps_ru = steps;
        }
    }
}

fn fetch() -> Result<Vec<Page>, String> {
    let client = reqwest::blocking::Client::builder()
        .user_agent(concat!("EFT-Helper/", env!("CARGO_PKG_VERSION")))
        .timeout(Duration::from_secs(40))
        .build()
        .map_err(|e| e.to_string())?;
    let real = crate::snapshot::quest_pages()?;
    let old: HashSet<String> = category(&client, "Historical_content")?.into_iter().collect();
    let mut wanted = category(&client, "Quests")?;
    let mut asked: HashSet<String> = HashSet::new();
    let mut out: Vec<Page> = Vec::new();
    // Не кожну нову сторінку встигли додати в категорію — йдемо ще й за посиланнями «відкриває».
    for _ in 0..4 {
        wanted.retain(|t| !known(t, &real) && !old.contains(t) && asked.insert(t.clone()));
        if wanted.is_empty() {
            break;
        }
        let mut next = Vec::new();
        for chunk in wanted.chunks(40) {
            let v = query(&client, &format!("redirects=1&prop=revisions%7Clanglinks&lllang=ru&lllimit=500&rvprop=content&rvslots=main&titles={}", encode(&chunk.join("|"))))?;
            for p in v["query"]["pages"].as_array().into_iter().flatten() {
                let (Some(title), Some(text)) = (p["title"].as_str(), p["revisions"][0]["slots"]["main"]["content"].as_str()) else { continue };
                if let Some(mut page) = parse(title, text)
                    && !out.iter().any(|x| x.title == page.title)
                {
                    page.title_ru = p["langlinks"][0]["title"].as_str().unwrap_or_default().to_string();
                    next.extend(page.next.iter().cloned());
                    out.push(page);
                }
            }
        }
        wanted = next;
    }
    add_russian(&client, &mut out);
    Ok(out)
}

pub fn cached() -> Vec<Page> {
    store::load_json::<Cached<Vec<Page>>>(FILE).map(|c| c.data).unwrap_or_default()
}

/// Свіжий список, якщо збережений застарів (`None` — міняти нічого).
pub fn update() -> Option<Vec<Page>> {
    let old: Option<Cached<Vec<Page>>> = store::load_json(FILE);
    if old.is_some_and(|c| store::now().saturating_sub(c.fetched_at) < FRESH) {
        return None;
    }
    let data = fetch().ok()?;
    store::save_json(FILE, &Cached { fetched_at: store::now(), data: &data });
    Some(data)
}

/// Квести вікі, яких ще немає серед справжніх (`tasks` — лише справжні).
pub fn build(pages: &[Page], tasks: &[Task], maps: &[MapInfo], traders: &[Trader], items: &[Item], mode: &str, lang: &str) -> Vec<Task> {
    let season = mode == "seasonal";
    let real = by_title(tasks);
    let ids: HashSet<&str> = tasks.iter().filter(|t| !t.from_wiki).map(|t| t.id.as_str()).collect();
    let pages: Vec<&Page> =
        pages.iter().filter(|p| !real.contains_key(&p.title) && !ids.contains(p.node.as_str()) && (season || !p.season)).collect();
    let slug = |s: &str| s.to_lowercase().replace(' ', "-");
    let map = |title: &str| {
        let s = slug(title);
        maps.iter().find(|m| m.normalized_name == s).map(|m| Named { id: m.id.clone(), name: m.name.clone() })
    };
    // Предмети шукаємо лише для посилань з цих квестів.
    let linked: HashSet<&str> = pages.iter().flat_map(|p| &p.steps).flat_map(|s| &s.links).map(String::as_str).collect();
    let mut stuff: HashMap<String, ItemRef> = HashMap::new();
    for i in items {
        if let Some(t) = i.wiki_link.as_deref().and_then(page_title)
            && linked.contains(t.as_str())
        {
            stuff.entry(t).or_insert_with(|| ItemRef {
                id: i.id.clone(),
                name: i.name.clone(),
                short_name: i.short_name.clone(),
                icon_link: i.icon_link.clone(),
            });
        }
    }
    let objective = |p: &Page, n: usize, s: &Step| {
        let low = s.text.to_lowercase();
        let kind = match low.split_whitespace().next().unwrap_or("") {
            "eliminate" | "neutralize" => "shoot",
            "locate" if low.contains("neutralize") => "shoot",
            "hand" => "giveItem",
            "stash" | "plant" | "hide" | "place" => "plantItem",
            "find" | "obtain" => "findItem",
            _ => "visit",
        };
        let mut on: Vec<Named> = s.links.iter().filter_map(|l| map(l)).collect();
        if on.is_empty() && kind != "giveItem" {
            on = p.maps.iter().filter_map(|l| map(l)).collect();
        }
        let found: Vec<&ItemRef> = s.links.iter().filter_map(|l| stuff.get(l)).collect();
        let give = matches!(kind, "giveItem" | "plantItem") && found.len() == 1;
        let zones: Vec<Option<Zone>> = row(&s.text)
            .iter()
            .flat_map(|r| &r.points)
            .filter_map(|(m, at)| Some(Some(Zone { map: Some(map(m)?), position: Some(*at) })))
            .collect();
        for m in zones.iter().flatten().filter_map(|z| z.map.as_ref()) {
            if !on.iter().any(|x| x.id == m.id) {
                on.push(m.clone());
            }
        }
        Objective {
            // Власного id вікі не має: текст кроку в межах квесту — досить сталий ключ.
            id: s.text.clone(),
            r#type: kind.into(),
            description: match (season && s.seasonal > 0, amount(&s.text)) {
                (true, Some(all)) => say(&s.text, p.steps_ru.get(n), lang).replacen(&all.to_string(), &s.seasonal.to_string(), 1),
                _ => say(&s.text, p.steps_ru.get(n), lang),
            },
            zones,
            optional: s.optional,
            maps: on,
            count: match amount(&s.text) {
                Some(n) if give || matches!(kind, "shoot" | "findItem") => if season && s.seasonal > 0 { s.seasonal } else { n },
                _ => i64::from(give),
            },
            found_in_raid: give && low.contains("in raid"),
            items: if give { found.into_iter().cloned().map(Some).collect() } else { Vec::new() },
            ..Default::default()
        }
    };
    let id = |p: &Page| if p.node.is_empty() { format!("{PREFIX}{}", p.title) } else { p.node.clone() };
    let name = |p: &Page| {
        let known = || TITLES.iter().find(|x| x.0 == p.title).map(|x| x.1);
        let ru = (lang == "ru").then(|| Some(p.title_ru.as_str()).filter(|t| !t.is_empty()).or_else(known)).flatten();
        without_year(ru.unwrap_or(&p.title)).to_string()
    };
    let ours: HashMap<&str, Named> = pages.iter().map(|p| (p.title.as_str(), Named { id: id(p), name: name(p) })).collect();
    pages
        .iter()
        .map(|p| {
            let who = traders
                .iter()
                .find(|t| t.normalized_name == slug(&p.trader))
                .map(|t| Named { id: t.id.clone(), name: t.name.clone() })
                .unwrap_or_else(|| Named { id: String::new(), name: p.trader.clone() });
            let named = |t: &String| match real.get(t) {
                Some((id, name)) => Some(Named { id: id.to_string(), name: name.to_string() }),
                None => ours.get(t.as_str()).cloned(),
            };
            let mut objectives: Vec<Objective> = p.steps.iter().enumerate().map(|(n, s)| objective(p, n, s)).collect();
            // Однакові кроки («Hand over the item») мають позначатися окремо.
            let mut seen: HashMap<String, usize> = HashMap::new();
            for o in &mut objectives {
                let n = seen.entry(o.id.clone()).or_default();
                *n += 1;
                if *n > 1 {
                    o.id = format!("{} #{n}", o.id);
                }
            }
            Task {
                id: id(p),
                name: name(p),
                from_wiki: true,
                experience: p.experience,
                faction_name: "Any".into(),
                min_player_level: p.level[usize::from(mode == "pve")],
                story_gated: p.prestige > 0 || !p.condition.is_empty(),
                extra: match p.condition.as_str() {
                    "" => String::new(),
                    text => format!("{PREFIX}{}", say(text, None, lang)),
                },
                prestige: p.prestige,
                excluded_by: p.rivals.iter().filter_map(named).map(|t| t.id).collect(),
                wiki_link: Some(photos::page_url(&p.title)),
                map: if p.maps.len() == 1 { map(&p.maps[0]) } else { None },
                task_requirements: p
                    .previous
                    .iter()
                    .filter_map(named)
                    .map(|task| TaskRequirement { task, status: vec![if p.accept { "active" } else { "complete" }.into()] })
                    .collect(),
                trader_requirements: (p.loyalty > 1)
                    .then(|| TaskTraderReq { trader: who.clone(), kind: "level".into(), value: p.loyalty as f64, compare: ">=".into() })
                    .into_iter()
                    .collect(),
                trader: who,
                objectives,
                ..Default::default()
            }
        })
        .collect()
}

/// Сторінка вікі → (id, назва) справжнього квесту.
fn by_title(tasks: &[Task]) -> HashMap<String, (&str, &str)> {
    tasks
        .iter()
        .filter(|t| !t.from_wiki)
        .filter_map(|t| Some((page_title(t.wiki_link.as_deref()?)?, (t.id.as_str(), t.name.as_str()))))
        .collect()
}

/// Квест з'явився в даних tarkov.dev або вікі дізналася його id — перенести ручні позначки на справжній id.
pub fn migrate(progress: &mut Progress, tasks: &[Task], pages: &[Page]) -> bool {
    if !progress.has_tasks(is_wiki) {
        return false;
    }
    let real = by_title(tasks);
    progress.rename_tasks(|id| {
        let title = id.strip_prefix(PREFIX)?;
        let node = || pages.iter().find(|p| p.title == title && !p.node.is_empty()).map(|p| p.node.clone());
        real.get(title).map(|(id, _)| id.to_string()).or_else(node)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const LAY: &str = "{{Infobox quest\n|given by        =[[Peacekeeper]]\n|location        =[[Customs]], [[Interchange]]\n|LL requirement  =2\n|previous        =[[Peace Begins with Me]]\n|leads to        = [[Rerouting...]],\n[[UNTAR Control: In and Out]]\n}}\n==Requirements==\n* Must be playing in the [[Season 2: UNTAR Control|Seasonal mode]].\n==Objectives==\n* Stash a [[Killer's knife]] in the shack on [[Customs]]\n* Hand over 5 found [[Found in raid|<font color=\"red\">in raid</font>]] items: [[Can of green peas]]\n** (''Optional'') Do not attack [[UNTAR]] officers\n\n==Rewards==\n* +13,000 [[EXP]]\n* 750 Euros";

    fn pages() -> Vec<Page> {
        let first = "{{Infobox quest\n|given by = [[Peacekeeper]]\n|location =\n}}\n== Objectives ==\n* Eliminate 5 [[Scavs]]";
        vec![parse("Lay the Cable", LAY).unwrap(), parse("Peace Begins with Me", first).unwrap()]
    }

    #[test]
    fn reads_a_quest_page() {
        let p = &pages()[0];
        assert_eq!((p.trader.as_str(), p.loyalty, p.experience, p.season), ("Peacekeeper", 2, 13_000, true));
        assert_eq!(p.next, ["Rerouting...", "UNTAR Control: In and Out"]);
        assert_eq!(p.steps[1].text, "Hand over 5 found in raid items: Can of green peas");
        assert!(p.steps[2].optional && p.steps[2].text.starts_with("Do not"));
        assert!(parse("Old", &format!("{{{{Historical content}}}}\n{LAY}")).is_none());
        assert!(parse("Arena", &LAY.replace("[[Customs]]", "[[Arena]]")).is_none());
        assert!(parse("Not a quest", "text").is_none());
        assert!(parse("Lay the Cable\"", LAY).is_none(), "дублікат сторінки");
    }

    fn quest(title: &str, head: &str, previous: &str, rest: &str) -> Page {
        parse(title, &format!("{head}\n{{{{Infobox quest\n|given by =[[Mechanic]]\n|PMC level =PvP: 47<br/>PvE: 45\n|previous ={previous}\n}}}}\n{rest}")).unwrap()
    }

    #[test]
    fn reads_unusual_conditions() {
        let steps = "==Objectives==\n* Hand over the [[A|item]]\n* Hand over the [[B|item]]\n* Hand over the [[C|V3 Flash drive]]";
        let need = format!("==Requirements==\n* Getting it <font color=\"red\">decoded</font> twice.\n{steps}");
        let choice = "{{Multiple choice|Either this or [[Other]] from [[Jaeger]].}}";
        let pages = [
            quest("Security", "", "[[Security#Requirements|See requirements]]", &need),
            quest("Amends", "", "[[Security]]<br/>or<br/>[[Other]]", steps),
            quest("Valuable", choice, "Accept [[Other]]", steps),
            quest("Other", "", "[[Security]] (+10-30min)", steps),
            quest("New Beginning (Prestige 5)", "", "", steps),
        ];
        let t = build(&pages, &[], &[], &[], &[], "pve", "en");
        assert!(t[0].task_requirements.is_empty() && t[0].story_gated);
        assert_eq!(t[0].extra, "wiki:Getting it decoded twice");
        assert!(t[1].task_requirements.is_empty(), "досить одного з кількох");
        assert_eq!(t[1].extra, "wiki:Security or Other");
        assert_eq!(t[2].excluded_by, ["wiki:Other"]);
        assert_eq!(t[2].task_requirements[0].status, ["active"]);
        assert_eq!(t[3].task_requirements[0].task.id, "wiki:Security");
        assert!(!t[3].story_gated);
        assert_eq!((t[4].prestige, t[4].story_gated, t[4].min_player_level), (4, true, 45));
        assert_ne!(t[0].objectives[0].id, t[0].objectives[1].id, "однакові кроки позначаються окремо");
        assert_eq!((amount("Hand over the V3 drive"), amount("Hand over 1,000,000 RUB")), (None, Some(1_000_000)));
        let real = HashSet::from(["Immunity".to_string()]);
        assert!(known("Immunity (quest)", &real) && !known("Honest Review", &real));
        assert!(parse("Event", &format!("{{{{Event content}}}}\n{}", LAY.replace("Must be playing", ""))).is_none());
    }

    /// Справжня вікі: `cargo test live_wiki -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn live_wiki() {
        let pages = fetch().unwrap();
        for t in build(&pages, &[], &[], &[], &[], "seasonal", "ru") {
            let req: Vec<_> = t.task_requirements.iter().map(|r| format!("{} {:?}", r.task.name, r.status)).collect();
            println!("{} {} | {} | {} кроків | {} | {} | {:?}", t.id, t.name, t.trader.name, t.objectives.len(), req.join(", "), t.extra, t.excluded_by);
        }
        // Нові сторінки, яких ще немає в `wiki_steps.txt`.
        for p in &pages {
            for s in p.steps.iter().filter(|s| row(&s.text).is_none()) {
                println!("без перекладу: {} | {}", p.title, s.text);
            }
        }
        assert!(pages.iter().any(|p| !p.node.is_empty()), "російська вікі дає id");
    }

    #[test]
    fn reads_russian_wiki() {
        let page = "{{Infobox quest\n|given by = [[Миротворец]]\n|node         = 6b13ebdbf644adbfe16e57c1\n}}\n== Цель(и) ==\n* Заложить [[Нож|нож]]\n* Передать предметы\n== Награда ==\n* +15 000 EXP";
        let (node, steps) = parse_ru(page);
        assert_eq!(node, "6b13ebdbf644adbfe16e57c1");
        assert_eq!(steps, ["Заложить нож", "Передать предметы"]);
        assert_eq!(parse_ru("|node = \n==Цель(и)==\n{{Шаблон}}"), (String::new(), vec![]));
        assert_eq!(list_ru("* Передать 4 [[СВДС]]\n{{navbar2|x}}\n<noinclude>\n* зайве"), ["Передать 4 СВДС"]);

        // Справжній id: квест позначається з логів, а ручні позначки переходять на нього.
        let mut pages = pages();
        pages[0].node = node.clone();
        pages[0].title_ru = "Протянуть кабель".into();
        let got = build(&pages, &[], &[], &[], &[], "seasonal", "ru");
        assert_eq!((got[0].id.as_str(), got[0].name.as_str(), got[0].from_wiki), (node.as_str(), "Протянуть кабель", true));
        let mut p = Progress::default();
        p.set_done("wiki:Lay the Cable", true);
        assert!(migrate(&mut p, &[], &pages) && p.is_done(&node));
        let known = [Task { id: node, ..Default::default() }];
        assert_eq!(build(&pages, &known, &[], &[], &[], "seasonal", "ru").len(), 1, "tarkov.dev уже має цей квест");
    }

    #[test]
    fn reads_event_quests() {
        let page = "{{Event content}}\n{{Infobox quest\n|given by =[[Prapor]]\n}}\n==Objectives==\n* Hand over 5 (2 in PvP S) found in raid items: [[Can of green peas]]";
        let p = parse("Christmas Dinner (2026)", page).unwrap();
        assert_eq!((p.steps[0].text.as_str(), p.steps[0].seasonal), ("Hand over 5 found in raid items: Can of green peas", 2));
        assert!(parse("Afterparty", page).is_none(), "стара сторінка події");
        assert!(parse("Christmas Dinner (2024)", &format!("{{{{Historical content}}}}{page}")).is_none());
        let pages = [p];
        let one = |mode: &str, lang: &str| build(&pages, &[], &[], &[], &[], mode, lang).remove(0);
        assert_eq!(one("regular", "ru").name, "Новогодний стол");
        assert_eq!(one("regular", "en").name, "Christmas Dinner");
        let text = one("seasonal", "en").objectives[0].description.clone();
        assert!(text.contains(" 2 ") && !text.contains('5'), "{text}");
        assert_eq!(split_seasonal("Fuel tank (100% resource)").1, 0);
    }

    #[test]
    fn step_table_is_complete() {
        let mut seen = HashSet::new();
        for l in STEPS.lines().filter(|l| !l.starts_with('#') && !l.trim().is_empty()) {
            let c: Vec<&str> = l.split('|').collect();
            assert_eq!(c.len(), 4, "{l}");
            assert!(c[..3].iter().all(|x| !x.trim().is_empty()) && seen.insert(c[0]), "{l}");
            assert!(c[3].trim().is_empty() || c[3].split(';').all(|p| p.split_once(':').is_some_and(|(_, at)| at.split(',').count() == 3)), "{l}");
        }
        let maps = [MapInfo { id: "l".into(), name: "Маяк".into(), normalized_name: "lighthouse".into(), ..Default::default() }];
        let text = "{{Infobox quest\n|given by =[[BTR Driver]]\n|location =[[Lighthouse]]\n}}\n==Objectives==\n* Scout the UN checkpoint at the main road on [[Lighthouse]]\n* Eliminate 15 [[Scavs]] with any 7.62x54R caliber weapon on [[Lighthouse]]";
        let t = build(&[parse("Review", text).unwrap()], &[], &maps, &[], &[], "regular", "ru").remove(0);
        assert_eq!(t.objectives[0].points_on("l").len(), 1);
        assert!(!t.objectives[0].description.starts_with("Scout"));
        assert_eq!(t.objectives[1].count, 15);
        assert!(t.objectives[1].countable());
    }

    #[test]
    fn builds_until_real_data_arrives() {
        let maps = [MapInfo { id: "m".into(), name: "Таможня".into(), normalized_name: "customs".into(), ..Default::default() }];
        let pages = pages();
        assert_eq!(build(&pages, &[], &maps, &[], &[], "regular", "ru").len(), 1, "сезонний квест — лише в сезоні");
        let got = build(&pages, &[], &maps, &[], &[], "seasonal", "ru");
        assert_eq!(got[0].id, "wiki:Lay the Cable");
        assert_eq!(got[0].task_requirements[0].task.id, "wiki:Peace Begins with Me");
        assert_eq!(got[0].objectives[0].maps[0].name, "Таможня");
        assert!(got[0].objectives[1].maps.is_empty(), "здати можна будь-де");

        let mut p = Progress::default();
        p.set_done("wiki:Lay the Cable", true);
        let real = [Task { id: "abc".into(), wiki_link: Some(photos::page_url("Lay the Cable")), ..Default::default() }];
        assert_eq!(build(&pages, &real, &maps, &[], &[], "seasonal", "ru").len(), 1);
        assert!(migrate(&mut p, &real, &[]));
        assert!(p.is_done("abc") && !p.is_done("wiki:Lay the Cable"));
        assert!(!migrate(&mut p, &real, &[]));
    }
}
