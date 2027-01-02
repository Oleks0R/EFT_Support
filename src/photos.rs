//! Фото місць для квестів з Escape from Tarkov Wiki.
//!
//! Через відкрите API вікі беремо лише список: які фото є на сторінці квесту і як вони підписані
//! (CC BY-NC-SA). Самі файли сайт віддає тільки браузеру, тому програма їх не качає: людина
//! зберігає фото у своєму браузері в папку `photos_new`, а програма впізнає його й кладе в `photos`.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use serde::{Deserialize, Serialize};

use crate::api::{MapInfo, Task};
use crate::store::{self, Cached};

pub(crate) const API: &str = "https://escapefromtarkov.fandom.com/api.php";
const WIKI: &str = "https://escapefromtarkov.fandom.com/wiki/";
const FILE: &str = "cache_wiki_photos.json";
/// Як часто оновлювати список (секунди).
const FRESH: u64 = 7 * 86_400;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Photo {
    pub file: String,
    pub caption: String,
}

/// Галерея під одним заголовком сторінки, напр. «Woods stashing location».
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Group {
    pub title: String,
    pub photos: Vec<Photo>,
}

/// Сторінка вікі (назва з посилання квесту) → галереї.
pub type Pages = HashMap<String, Vec<Group>>;

#[derive(Default)]
pub struct Index {
    pub pages: Pages,
    /// Збережені фото: ключ (назва файлу на вікі) → файл на диску.
    pub have: HashMap<String, PathBuf>,
    asked: bool,
    /// Фото з eft.su для квесту загалом.
    pub site: crate::sitephotos::Site,
}

/// Збережене фото кроку.
#[derive(Clone, Debug)]
pub struct Shown {
    pub path: PathBuf,
    pub caption: String,
    pub group: String,
    /// З eft.su, а не з вікі.
    pub site: bool,
}

/// Фото кроку квесту: що вже збережено і скільки їх усього на вікі.
#[derive(Clone, Debug)]
pub struct Found {
    pub photos: Vec<Shown>,
    /// Яке показати першим.
    pub index: usize,
    pub total: usize,
    /// Сторінка вікі з найдоречнішим фото.
    pub url: String,
}

/// Фото зі списку вікі, яке можна зберегти.
#[derive(Clone, Debug)]
pub struct Wanted {
    pub task: String,
    pub group: String,
    pub caption: String,
    pub key: String,
    pub url: String,
}

/// Найбільша ширина збереженого фото.
const MAX_WIDTH: u32 = 1600;
/// Менше — це іконка чи мініатюра, а не фото місця.
const MIN_WIDTH: u32 = 400;

/// Готові фото.
fn dir() -> PathBuf {
    store::data_dir().join("photos")
}

/// Папка, куди людина зберігає фото з браузера.
pub fn inbox() -> PathBuf {
    let d = store::data_dir().join("photos_new");
    let _ = std::fs::create_dir_all(&d);
    d
}

/// Назва файлу на вікі → ключ, придатний для назви файлу у Windows.
pub(crate) fn key_of(file: &str) -> String {
    let mut out = String::new();
    for (i, c) in file.chars().enumerate() {
        match c {
            ' ' => out.push('_'),
            '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*' => out.push('_'),
            _ if i == 0 => out.extend(c.to_uppercase()),
            _ => out.push(c),
        }
    }
    out
}

/// Назва без розширення, регістру й розділових знаків — для впізнавання збережених файлів.
fn plain_name(name: &str) -> String {
    let stem = name.rsplit_once('.').map_or(name, |x| x.0);
    // Браузер дописує « (1)», якщо така назва вже є.
    let stem = match stem.rsplit_once(" (") {
        Some((a, n)) if n.trim_end_matches(')').parse::<u32>().is_ok() => a,
        _ => stem,
    };
    stem.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()
}

/// Яке це фото: за назвою файлу, а якщо браузер дав технічну ("1000.webp") — те, що щойно відкрили.
pub fn recognize<'a>(list: &'a [Wanted], file: &str, opened: Option<&str>) -> Option<&'a Wanted> {
    let name = plain_name(file);
    list.iter().find(|w| plain_name(&w.key) == name).or_else(|| list.iter().find(|w| Some(w.key.as_str()) == opened))
}

/// Перевірити картинку, завелику — зменшити. Повертає дані для запису й розширення.
pub fn prepare(bytes: &[u8]) -> Result<(Vec<u8>, &'static str), String> {
    let img = image::load_from_memory(bytes).map_err(|e| e.to_string())?;
    if img.width() < MIN_WIDTH {
        return Err(tf!("картинка замала: {}×{}", img.width(), img.height()));
    }
    let raw = image::guess_format(bytes).ok().and_then(|f| f.extensions_str().first().copied());
    Ok(match raw {
        Some(ext) if img.width() <= MAX_WIDTH && bytes.len() <= 500_000 => (bytes.to_vec(), ext),
        _ => {
            let img = if img.width() > MAX_WIDTH { img.resize(MAX_WIDTH, u32::MAX, image::imageops::FilterType::Triangle) } else { img };
            let mut out = Vec::new();
            image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 85)
                .encode_image(&img.to_rgb8())
                .map_err(|e| e.to_string())?;
            (out, "jpg")
        }
    })
}

/// Перевірити картинку і покласти в папку фото.
pub fn save(key: &str, bytes: &[u8]) -> Result<PathBuf, String> {
    let (data, ext) = prepare(bytes)?;
    std::fs::create_dir_all(dir()).map_err(|e| e.to_string())?;
    let path = dir().join(format!("{key}.{ext}"));
    std::fs::write(&path, data).map_err(|e| e.to_string())?;
    Ok(path)
}

/// Стежити за папкою нових фото: `found` отримує файл, коли браузер його дописав.
pub fn watch(found: impl Fn(PathBuf) -> bool + Send + 'static) {
    let dir = inbox();
    std::thread::spawn(move || {
        let mut sizes: HashMap<PathBuf, u64> = HashMap::new();
        let mut sent: HashSet<(PathBuf, SystemTime)> = HashSet::new();
        loop {
            let mut now = HashMap::new();
            for e in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
                let (path, Ok(meta)) = (e.path(), e.metadata()) else { continue };
                if !is_image(&path) || meta.len() == 0 {
                    continue;
                }
                let id = (path.clone(), meta.modified().unwrap_or(SystemTime::UNIX_EPOCH));
                if sizes.get(&path) == Some(&meta.len()) && sent.insert(id) && !found(path.clone()) {
                    return;
                }
                now.insert(path, meta.len());
            }
            sizes = now;
            std::thread::sleep(Duration::from_millis(600));
        }
    });
}

pub fn is_image(p: &Path) -> bool {
    let ext = p.extension().and_then(|e| e.to_str()).unwrap_or("").to_lowercase();
    ["png", "jpg", "jpeg", "webp"].contains(&ext.as_str())
}
/// Назва сторінки з посилання: `…/wiki/The_Courier` → `The Courier`.
pub(crate) fn page_title(link: &str) -> Option<String> {
    let raw = link.split_once("/wiki/")?.1.split(['#', '?']).next()?;
    let (bytes, mut out, mut i) = (raw.as_bytes(), Vec::new(), 0);
    while i < bytes.len() {
        let hex = (bytes[i] == b'%')
            .then(|| raw.get(i + 1..i + 3).and_then(|h| u8::from_str_radix(h, 16).ok()))
            .flatten();
        match hex {
            Some(b) => {
                out.push(b);
                i += 3;
            }
            None => {
                out.push(bytes[i]);
                i += 1;
            }
        }
    }
    let title = String::from_utf8(out).ok()?.replace('_', " ").trim().to_string();
    (!title.is_empty()).then_some(title)
}

pub(crate) fn encode(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// Квести, адреса яких на eft.su відрізняється від англійської назви.
const SITE_PAGES: &[(&str, &str)] = &[
    ("5bc4836986f7740c0152911c", "the-tarkov-shooter-part-5-2"),
    ("66058cb22cee99303f1ba067", "easy-money-part-1-pvp-zone"),
    ("66058cb5ae4719735349b9e8", "easy-money-part-2-pvp-zone"),
    ("66058cb7c7f3584787181476", "balancing-part-1-pvp-zone"),
    ("66058cb9e8e4f17985230805", "balancing-part-2-pvp-zone"),
    ("66058cbb06ef1d50a60c1f46", "surprise-pvp-zone"),
    ("66058cbd9f59e625462acc8e", "create-a-distraction-part-1-pvp-zone"),
    ("66058cbf2f19c31a5a1337ec", "create-a-distraction-part-2-pvp-zone"),
    ("66058cc1da30b620a34e6e86", "to-great-heights-part-1-pvp-zone"),
    ("66058cc208308761cf390993", "to-great-heights-part-2-pvp-zone"),
    ("66058cc5bb83da7ba474aba9", "to-great-heights-part-3-pvp-zone"),
    ("66058cc72cee99303f1ba069", "to-great-heights-part-4-pvp-zone"),
    ("66058cc9ae4719735349b9ea", "to-great-heights-part-5-pvp-zone"),
    ("66058ccbc7f3584787181478", "against-the-conscience-part-1-pvp-zone"),
    ("66058ccde8e4f17985230807", "against-the-conscience-part-2-pvp-zone"),
    ("66058ccf06ef1d50a60c1f48", "between-two-fires-pvp-zone"),
    ("66058cd19f59e625462acc90", "decisions-decisions-pvp-zone"),
    ("6744a9dfef61d56e020b5c4a", "battery-change-2"),
    ("6745cbee909d2013670a4a55", "the-price-of-independence-2"),
    ("6761ff17cdc36bd66102e9d0", "new-beginning-2"),
    ("67e993b1ac26bf29380a320b", "surprise-gift-pvp-zone"),
    ("67e993f5ed537409f009da75", "postponed-reward-pvp-zone"),
    ("6848100b00afffa81f09e365", "new-beginning-3"),
    ("68481881f43abfdda2058369", "new-beginning-4"),
    ("697877e0c639962b2e0cf24f", "arena-business-pvp-zone"),
    ("69788c2bac719606e40b4e77", "professional-fitness-part-1-pvp-zone"),
    ("69788db3878a4385d10c0718", "professional-fitness-part-2-pvp-zone"),
    ("69789418b2187365e70bb947", "to-great-heights-part-6-pvp-zone"),
    ("697895b6c639962b2e0cf268", "hold-the-lead-pvp-zone"),
];

/// Сторінка квесту на eft.su. Адреси там — англійські назви: `Hot Delivery` → `hot-delivery`.
pub fn site_url(task: &Task) -> String {
    if let Some((_, page)) = SITE_PAGES.iter().find(|p| p.0 == task.id) {
        return format!("https://eft.su/q/{page}");
    }
    let title = task.wiki_link.as_deref().and_then(page_title).unwrap_or_default();
    let title = title.split(" (").next().unwrap_or("").to_lowercase();
    let plain: String = title.chars().filter(|c| c.is_ascii_alphanumeric() || " -".contains(*c)).collect();
    let mut slug = plain.split([' ', '-']).filter(|w| !w.is_empty()).collect::<Vec<_>>().join("-");
    // Однакові квести різних фракцій там мають окремі сторінки.
    let side = task.faction_name.to_lowercase();
    if !slug.is_empty() && matches!(side.as_str(), "bear" | "usec") && !slug.ends_with(&side) {
        slug = format!("{slug}-{side}");
    }
    if slug.is_empty() { "https://eft.su/quests".into() } else { format!("https://eft.su/q/{slug}") }
}

pub(crate) fn page_url(title: &str) -> String {
    format!("{WIKI}{}", encode(&title.replace(' ', "_")).replace("%2F", "/"))
}

/// Сторінка квесту, відкрита одразу на цьому фото.
fn photo_url(title: &str, file: &str) -> String {
    format!("{}?file={}", page_url(title), encode(&file.replace(' ', "_")))
}

/// Прибрати розмітку: `[[Factory|завод]] journal` → `завод journal`.
pub(crate) fn plain(s: &str) -> String {
    let mut out = String::new();
    let mut rest = s;
    while let Some(i) = rest.find("[[") {
        out.push_str(&rest[..i]);
        let Some(j) = rest[i..].find("]]") else {
            rest = &rest[i + 2..];
            continue;
        };
        let inner = &rest[i + 2..i + j];
        out.push_str(inner.rsplit('|').next().unwrap_or(inner));
        rest = &rest[i + j + 2..];
    }
    out.push_str(rest);
    // Теги на зразок <br/> чи <b>.
    let mut text = String::new();
    let mut tag = false;
    for c in out.chars() {
        match c {
            '<' => tag = true,
            '>' if tag => {
                tag = false;
                text.push(' ');
            }
            _ if !tag => text.push(c),
            _ => {}
        }
    }
    let text = text.replace("'''", "").replace("''", "").replace("&nbsp;", " ").replace("&amp;", "&");
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Галереї з вікітексту сторінки.
fn parse(text: &str) -> Vec<Group> {
    let mut out: Vec<Group> = Vec::new();
    let mut heading = String::new();
    let mut inside = false;
    for line in text.lines() {
        let line = line.trim();
        if !inside && line.starts_with("==") && line.trim_end_matches('=').len() > 2 && line.ends_with("==") {
            heading = plain(line.trim_matches('='));
            continue;
        }
        let mut body = line;
        if let Some(i) = body.find("<gallery") {
            inside = true;
            body = body[i..].split_once('>').map_or("", |x| x.1);
        }
        if !inside {
            continue;
        }
        let end = body.find("</gallery");
        let entry = body[..end.unwrap_or(body.len())].trim();
        let (file, caption) = entry.split_once('|').unwrap_or((entry, ""));
        let file = file.trim();
        let file = file.strip_prefix("File:").or_else(|| file.strip_prefix("Image:")).unwrap_or(file).trim();
        let ext = file.rsplit('.').next().unwrap_or("").to_lowercase();
        if file.contains('.') && ["png", "jpg", "jpeg", "webp", "gif"].contains(&ext.as_str()) {
            let photo = Photo { file: file.to_string(), caption: plain(caption) };
            match out.last_mut().filter(|g| g.title == heading) {
                Some(g) => g.photos.push(photo),
                None => out.push(Group { title: heading.clone(), photos: vec![photo] }),
            }
        }
        if end.is_some() {
            inside = false;
        }
    }
    out
}

/// Завантажити списки фото для сторінок: по 50 назв у запиті.
fn fetch(titles: &[String]) -> Result<Pages, String> {
    let client = reqwest::blocking::Client::builder()
        .user_agent(concat!("EFT-Helper/", env!("CARGO_PKG_VERSION")))
        .timeout(Duration::from_secs(40))
        .build()
        .map_err(|e| e.to_string())?;
    let mut pages = Pages::new();
    for chunk in titles.chunks(50) {
        let mut more: Vec<(String, String)> = Vec::new();
        // Довгу відповідь API віддає частинами (`continue`).
        for _ in 0..10 {
            let mut body = format!(
                "action=query&format=json&formatversion=2&redirects=1&prop=revisions&rvprop=content&rvslots=main&titles={}",
                encode(&chunk.join("|"))
            );
            for (k, v) in &more {
                body.push_str(&format!("&{}={}", encode(k), encode(v)));
            }
            let v: serde_json::Value = client
                .post(API)
                .header("Content-Type", "application/x-www-form-urlencoded")
                .body(body)
                .send()
                .and_then(|r| r.error_for_status())
                .and_then(|r| r.json())
                .map_err(|e| e.to_string())?;
            let list = |name: &str| v["query"][name].as_array().cloned().unwrap_or_default();
            let mut names: HashMap<String, Vec<String>> = HashMap::new();
            for t in chunk {
                // Назва могла змінитись (нормалізація, перенаправлення).
                let mut now = t.clone();
                for kind in ["normalized", "redirects"] {
                    if let Some(r) = list(kind).iter().find(|r| r["from"].as_str() == Some(&now)) {
                        now = r["to"].as_str().unwrap_or(&now).to_string();
                    }
                }
                names.entry(now).or_default().push(t.clone());
            }
            for p in list("pages") {
                let Some(text) = p["revisions"][0]["slots"]["main"]["content"].as_str() else { continue };
                let groups = parse(text);
                if groups.is_empty() {
                    continue;
                }
                for t in names.get(p["title"].as_str().unwrap_or("")).into_iter().flatten() {
                    pages.insert(t.clone(), groups.clone());
                }
            }
            more = v["continue"]
                .as_object()
                .map(|c| c.iter().map(|(k, v)| (k.clone(), v.as_str().unwrap_or("").to_string())).collect())
                .unwrap_or_default();
            if more.is_empty() {
                break;
            }
        }
    }
    Ok(pages)
}

fn words(s: &str) -> Vec<String> {
    s.to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| w.chars().count() >= 4)
        .map(str::to_string)
        .collect()
}

/// Назва мапи англійською, як у заголовках вікі: `night-factory` → `factory`.
fn map_words(m: &MapInfo) -> String {
    let n = m.normalized_name.replace('-', " ");
    let n = n.trim_start_matches("night ").trim_start_matches("the ");
    n.split(" 21").next().unwrap_or(n).to_string()
}

impl Index {
    /// Список із диска одразу, а застарілий — ще й оновити у фоні.
    pub fn update(&mut self, tasks: &[Task], done: impl FnOnce(Pages) + Send + 'static) {
        if self.asked || tasks.is_empty() {
            return;
        }
        self.asked = true;
        for e in std::fs::read_dir(dir()).into_iter().flatten().flatten() {
            let path = e.path();
            if is_image(&path)
                && let Some(key) = path.file_stem().and_then(|s| s.to_str())
            {
                self.have.insert(key.to_string(), path.clone());
            }
        }
        let cached: Option<Cached<Pages>> = store::load_json(FILE);
        let fresh = cached.as_ref().is_some_and(|c| store::now().saturating_sub(c.fetched_at) < FRESH);
        self.pages = cached.map(|c| c.data).unwrap_or_default();
        if fresh {
            return;
        }
        let mut titles: Vec<String> = tasks.iter().filter_map(|t| page_title(t.wiki_link.as_deref()?)).collect();
        titles.sort();
        titles.dedup();
        std::thread::spawn(move || {
            if let Ok(pages) = fetch(&titles)
                && !pages.is_empty()
            {
                store::save_json(FILE, &Cached { fetched_at: store::now(), data: &pages });
                done(pages);
            }
        });
    }

    /// Усі фото з вікі за порядком квестів, без повторів.
    pub fn wanted(&self, tasks: &[Task]) -> Vec<Wanted> {
        let mut seen = HashSet::new();
        let mut out = Vec::new();
        for t in tasks {
            let Some(title) = t.wiki_link.as_deref().and_then(page_title) else { continue };
            for g in self.pages.get(&title).into_iter().flatten() {
                for p in &g.photos {
                    let key = key_of(&p.file);
                    if seen.insert(key.clone()) {
                        out.push(Wanted {
                            task: t.name.clone(),
                            group: g.title.clone(),
                            caption: p.caption.clone(),
                            url: photo_url(&title, &p.file),
                            key,
                        });
                    }
                }
            }
        }
        out
    }

    /// Фото для кроку квесту: спершу за мапою в заголовку, а перше — найближче до опису.
    pub fn find(&self, task: &Task, map: Option<&MapInfo>, goal: &str) -> Option<Found> {
        let title = page_title(task.wiki_link.as_deref()?)?;
        let all = self.pages.get(&title)?;
        let here: Vec<&Group> = match map.map(map_words).filter(|m| !m.is_empty()) {
            Some(m) => all.iter().filter(|g| g.title.to_lowercase().contains(&m)).collect(),
            None => Vec::new(),
        };
        let groups = if here.is_empty() { all.iter().collect() } else { here };
        let want = words(goal);
        let score = |g: &Group| {
            let text = format!("{} {}", g.title, g.photos.iter().map(|p| p.caption.as_str()).collect::<Vec<_>>().join(" "));
            let have = words(&text);
            want.iter().filter(|w| have.contains(w)).count()
        };
        let mut best = 0;
        for (i, g) in groups.iter().enumerate() {
            if score(g) > score(groups[best]) {
                best = i;
            }
        }
        let first = groups.get(best)?.photos.first()?;
        let mut found = Found {
            photos: Vec::new(),
            index: 0,
            total: groups.iter().map(|g| g.photos.len()).sum(),
            url: photo_url(&title, &first.file),
        };
        for (i, g) in groups.iter().enumerate() {
            if i == best {
                found.index = found.photos.len();
            }
            found.photos.extend(g.photos.iter().filter_map(|p| {
                Some(Shown { path: self.have.get(&key_of(&p.file))?.clone(), caption: p.caption.clone(), group: g.title.clone(), site: false })
            }));
        }
        if found.index >= found.photos.len() {
            found.index = 0;
        }
        Some(found)
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    const TEXT: &str = "==Guide==\n|[[File:Lab journal Icon.png|64px]]\n===[[Factory]] journal location===\n\
        <li style=\"x\"><gallery widths=\"300\">\nFile:A Map.png|Laboratory marked on '''map'''\nFile:A 1.png|Spawn #1: on the [[Trolley|trolley]]<br/>left\n\
        </gallery></li>\n===[[Woods]] stashing location===\n<gallery>\nB House.jpg\nFile:B Spot.png|Stashing spot at the old sawmill\n</gallery>\n";

    fn map(name: &str) -> MapInfo {
        MapInfo { normalized_name: name.into(), ..Default::default() }
    }

    #[test]
    fn galleries_are_read_with_headings_and_captions() {
        let g = parse(TEXT);
        assert_eq!(g.iter().map(|g| g.title.as_str()).collect::<Vec<_>>(), ["Factory journal location", "Woods stashing location"]);
        assert_eq!(g[0].photos[0].caption, "Laboratory marked on map");
        assert_eq!(g[0].photos[1].caption, "Spawn #1: on the trolley left");
        assert_eq!(g[1].photos[0], Photo { file: "B House.jpg".into(), caption: String::new() });
    }

    #[test]
    fn step_gets_photos_of_its_map() {
        let mut ix = Index::default();
        ix.pages.insert("It's a Test".into(), parse(TEXT));
        let task = Task { wiki_link: Some("https://escapefromtarkov.fandom.com/wiki/It%27s_a_Test".into()), ..Default::default() };
        let r = ix.find(&task, Some(&map("woods")), "Stash it at the old sawmill").unwrap();
        assert_eq!((r.photos.len(), r.total), (0, 2));
        assert_eq!(r.url, "https://escapefromtarkov.fandom.com/wiki/It%27s_a_Test?file=B_House.jpg");
        assert_eq!(ix.find(&task, Some(&map("night-factory")), "").unwrap().total, 2);
        for key in ["A_1.png", "B_Spot.png"] {
            ix.have.insert(key.into(), key.into());
        }
        let r = ix.find(&task, Some(&map("woods")), "").unwrap();
        assert_eq!(r.photos[0].caption, "Stashing spot at the old sawmill");
        // Мапи немає в заголовках — усі фото, а перше підбираємо за описом.
        let r = ix.find(&task, Some(&map("reserve")), "Stash it at the old sawmill").unwrap();
        assert_eq!((r.photos.len(), r.index, r.total), (2, 1, 4));
        assert!(ix.find(&Task::default(), None, "").is_none());
    }

    #[test]
    fn site_page_address() {
        let task = |wiki: &str, side: &str| Task {
            wiki_link: Some(format!("https://escapefromtarkov.fandom.com/wiki/{wiki}")),
            faction_name: side.into(),
            ..Default::default()
        };
        assert_eq!(site_url(&task("Broadcast_-_Part_1", "Any")), "https://eft.su/q/broadcast-part-1");
        assert_eq!(site_url(&task("Oil_Run", "BEAR")), "https://eft.su/q/oil-run-bear");
        assert_eq!(site_url(&task("Textile_-_Part_1_(BEAR)", "BEAR")), "https://eft.su/q/textile-part-1-bear");
        let new = Task { id: "6761ff17cdc36bd66102e9d0".into(), ..task("New_Beginning", "Any") };
        assert_eq!(site_url(&new), "https://eft.su/q/new-beginning-2");
        assert_eq!(site_url(&Task::default()), "https://eft.su/quests");
    }

    #[test]
    fn saved_files_are_recognized_by_name() {
        let mut ix = Index::default();
        ix.pages.insert("T".into(), parse(TEXT));
        let task = Task { wiki_link: Some("https://escapefromtarkov.fandom.com/wiki/T".into()), ..Default::default() };
        // Та сама сторінка у двох квестів — фото у списку один раз.
        let list = ix.wanted(&[task.clone(), task]);
        assert_eq!(list.len(), 4);
        assert_eq!(recognize(&list, "B_Spot (1).webp", Some("A_1.png")).unwrap().key, "B_Spot.png");
        assert_eq!(recognize(&list, "b spot.png", None).unwrap().key, "B_Spot.png");
        assert_eq!(recognize(&list, "1000 (2).webp", Some("A_1.png")).unwrap().key, "A_1.png");
        assert!(recognize(&list, "1000.webp", None).is_none());
        assert_eq!(key_of("what? \"x\".png"), "What___x_.png");
    }
}