//! Фото місць для квестів з Escape from Tarkov Wiki.
//!
//! Через відкрите API вікі беремо лише список: які фото є на сторінці квесту і як вони підписані
//! (тексти вікі — CC BY-NC-SA). Самі файли сайт віддає тільки браузеру, тому фото показує окреме
//! вікно з WebView2 (`photo_window.rs`): там відкривається звичайна сторінка вікі.

use std::collections::HashMap;
use std::io::Write;
use std::process::{Child, Command, Stdio};
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::api::{MapInfo, Task};
use crate::i18n::tr;
use crate::store::{self, Cached};

const API: &str = "https://escapefromtarkov.fandom.com/api.php";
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
    asked: bool,
}

/// Що показати у вікні фото.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Request {
    pub title: String,
    pub page: String,
    pub items: Vec<Shown>,
    pub index: usize,
    pub all_page: String,
    pub in_browser: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Shown {
    pub url: String,
    pub caption: String,
    pub group: String,
}

/// Назва сторінки з посилання: `…/wiki/The_Courier` → `The Courier`.
fn page_title(link: &str) -> Option<String> {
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

fn encode(s: &str) -> String {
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

fn page_url(title: &str) -> String {
    format!("{WIKI}{}", encode(&title.replace(' ', "_")).replace("%2F", "/"))
}

/// Прибрати розмітку: `[[Factory|завод]] journal` → `завод journal`.
fn plain(s: &str) -> String {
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

    /// Фото для кроку квесту: спершу за мапою в заголовку, а перше — найближче до опису.
    pub fn request(&self, task: &Task, map: Option<&MapInfo>, goal: &str) -> Option<Request> {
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
        let page = page_url(&title);
        let index = groups[..best].iter().map(|g| g.photos.len()).sum();
        let items: Vec<Shown> = groups
            .iter()
            .flat_map(|g| g.photos.iter().map(move |p| (g, p)))
            .map(|(g, p)| Shown {
                url: format!("{page}?file={}", encode(&p.file.replace(' ', "_"))),
                caption: p.caption.clone(),
                group: g.title.clone(),
            })
            .collect();
        (!items.is_empty()).then(|| Request {
            title: task.name.clone(),
            page,
            items,
            index,
            all_page: tr("Уся сторінка").into(),
            in_browser: tr("Відкрити у браузері").into(),
        })
    }
}

/// Вікно фото — окремий процес цієї ж програми; нові запити йому йдуть через stdin.
/// Коли програма закривається, канал рветься, і вікно закривається теж.
#[derive(Default)]
pub struct Viewer {
    child: Option<Child>,
}

impl Viewer {
    pub fn open(&mut self, req: &Request) {
        let Ok(mut line) = serde_json::to_string(req) else { return };
        line.push('\n');
        if self.send(&line) {
            return;
        }
        self.child = std::env::current_exe()
            .and_then(|exe| Command::new(exe).arg("--photos").stdin(Stdio::piped()).spawn())
            .ok();
        if !self.send(&line) {
            let _ = open::that(req.items.get(req.index).map_or(&req.page, |i| &i.url));
        }
    }

    fn send(&mut self, line: &str) -> bool {
        let Some(c) = &mut self.child else { return false };
        if !matches!(c.try_wait(), Ok(None)) {
            return false;
        }
        c.stdin.as_mut().is_some_and(|i| i.write_all(line.as_bytes()).and_then(|_| i.flush()).is_ok())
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
        let r = ix.request(&task, Some(&map("woods")), "Stash it at the old sawmill").unwrap();
        assert_eq!(r.items.len(), 2);
        assert_eq!(r.items[1].url, "https://escapefromtarkov.fandom.com/wiki/It%27s_a_Test?file=B_Spot.png");
        assert_eq!(ix.request(&task, Some(&map("night-factory")), "").unwrap().items.len(), 2);
        // Мапи немає в заголовках — усі фото, а перше підбираємо за описом.
        let r = ix.request(&task, Some(&map("reserve")), "Stash it at the old sawmill").unwrap();
        assert_eq!((r.items.len(), r.index), (4, 2));
        assert!(ix.request(&Task::default(), None, "").is_none());
    }
}
