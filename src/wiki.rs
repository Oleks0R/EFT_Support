//! Статті Escape from Tarkov Wiki (CC BY-NC-SA): завантаження, пошук і збережені копії на диску.
//!
//! Ключ статті — рядок: `en:Назва` (показати переклад, якщо він є), `en!Назва` (саме англійська)
//! або `ru!Назва`.

use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::PathBuf;
use std::sync::{LazyLock, Mutex};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::photos::encode;
use crate::store;
use crate::wiki_page::{self, Block, Link};

const SAVED: &str = "wiki.json";
/// Через скільки секунд збережену статтю перевіряти наново.
const FRESH: u64 = 24 * 3600;
const RECENT: usize = 25;

/// Стаття на диску.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct Stored {
    /// Це лише вказівка на іншу статтю (переклад чи перенаправлення).
    to: String,
    title: String,
    lang: String,
    /// Та сама стаття іншою мовою.
    other: String,
    html: String,
    at: u64,
}

pub struct Article {
    pub title: String,
    pub lang: String,
    pub other: String,
    pub at: u64,
    pub blocks: Vec<Block>,
}

impl Article {
    /// Англійська назва — за нею шукаємо те саме в даних гри.
    pub fn english(&self) -> &str {
        if self.lang == "en" { &self.title } else { &self.other }
    }

    pub fn url(&self) -> String {
        let prefix = if self.lang == "ru" { "/ru" } else { "" };
        format!("{}{prefix}/wiki/{}", wiki_page::HOST, encode(&self.title.replace(' ', "_")).replace("%2F", "/"))
    }

    pub fn key(&self) -> String {
        // Без перекладу лишаємо шанс, що він з'явиться.
        let sep = if self.lang == "en" && self.other.is_empty() { ':' } else { '!' };
        format!("{}{sep}{}", self.lang, self.title)
    }
}

impl From<Stored> for Article {
    fn from(s: Stored) -> Self {
        Self { blocks: wiki_page::parse(&s.html), title: s.title, lang: s.lang, other: s.other, at: s.at }
    }
}

/// Ключ статті за посиланням і розділ у ній.
pub fn key_of(l: &Link) -> Option<(String, String)> {
    match l {
        Link::Page(lang, title, anchor) => Some((format!("{lang}{}{title}", if lang == "ru" { '!' } else { ':' }), anchor.clone())),
        _ => None,
    }
}

fn split(key: &str) -> (&str, bool, &str) {
    let lang = key.get(..2).unwrap_or("en");
    (lang, key.as_bytes().get(2) == Some(&b'!'), key.get(3..).unwrap_or_default())
}

// ---------------------------------------------------------------- Диск

fn path(key: &str) -> PathBuf {
    let mut h = DefaultHasher::new();
    key.hash(&mut h);
    let dir = store::data_dir().join("wiki");
    let _ = std::fs::create_dir_all(&dir);
    dir.join(format!("{:016x}.json", h.finish()))
}

fn read(key: &str) -> Option<Stored> {
    serde_json::from_str(&std::fs::read_to_string(path(key)).ok()?).ok()
}

fn write(key: &str, s: &Stored) {
    let (to, tmp) = (path(key), path(key).with_extension("tmp"));
    if let Ok(text) = serde_json::to_string(s)
        && std::fs::write(&tmp, text).is_ok()
    {
        let _ = std::fs::rename(&tmp, &to);
    }
}

fn cached(key: &str) -> Option<Stored> {
    let s = read(key)?;
    if s.to.is_empty() { Some(s) } else { read(&s.to).filter(|s| s.to.is_empty()) }
}

// ---------------------------------------------------------------- Мережа

static CLIENT: LazyLock<Option<reqwest::blocking::Client>> = LazyLock::new(|| {
    reqwest::blocking::Client::builder()
        .user_agent(concat!("EFT-Helper/", env!("CARGO_PKG_VERSION")))
        .timeout(Duration::from_secs(40))
        .build()
        .ok()
});

fn ask(lang: &str, params: &str) -> Result<Value, String> {
    let prefix = if lang == "ru" { "/ru" } else { "" };
    CLIENT
        .as_ref()
        .ok_or("HTTP")?
        .get(format!("{}{prefix}/api.php?format=json&formatversion=2&{params}", wiki_page::HOST))
        .send()
        .and_then(|r| r.error_for_status())
        .and_then(|r| r.json())
        .map_err(|e| e.without_url().to_string())
}

/// Сторінки немає (на відміну від «немає мережі»).
pub const MISSING: &str = "missing";

fn page(lang: &str, title: &str) -> Result<Stored, String> {
    let v = ask(lang, &format!("action=parse&redirects=1&disableeditsection=1&disabletoc=1&prop=text%7Clanglinks&page={}", encode(title)))?;
    let p = &v["parse"];
    let (Some(title), Some(html)) = (p["title"].as_str(), p["text"].as_str()) else {
        return Err(MISSING.into());
    };
    let want = if lang == "ru" { "en" } else { "ru" };
    let other = p["langlinks"].as_array().into_iter().flatten().find(|l| l["lang"] == want).and_then(|l| l["title"].as_str());
    Ok(Stored { title: title.into(), lang: lang.into(), other: other.unwrap_or_default().into(), html: html.into(), at: store::now(), ..Default::default() })
}

fn fetch(key: &str, russian: bool) -> Result<Stored, String> {
    let (lang, exact, title) = split(key);
    if lang == "en" && !exact && russian {
        let v = ask("en", &format!("action=query&redirects=1&prop=langlinks&lllang=ru&titles={}", encode(title)))?;
        if let Some(ru) = v["query"]["pages"][0]["langlinks"][0]["title"].as_str() {
            match page("ru", ru) {
                // Посилання на переклад є, а самої сторінки може й не бути.
                Err(e) if e == MISSING => {}
                r => return r,
            }
        }
    }
    page(lang, title)
}

/// Завантажити статтю; `done` викликається для збереженої копії, а потім для свіжої.
/// `force` — оновити, навіть якщо копія свіжа.
pub fn load(key: &str, russian: bool, force: bool, done: impl Fn(Result<Article, String>, bool)) {
    // Вказівка на переклад чинна лише для тієї мови, з якою її записано.
    let name = if split(key).1 || russian { key.to_string() } else { key.replacen(':', "=", 1) };
    let old = cached(&name);
    let fresh = old.as_ref().is_some_and(|s| !force && store::now().saturating_sub(s.at) < FRESH);
    if let Some(s) = old {
        done(Ok(s.into()), fresh);
    }
    if fresh {
        return;
    }
    done(
        fetch(key, russian).map(|s| {
            let real = format!("{}!{}", s.lang, s.title);
            write(&real, &s);
            if real != name {
                write(&name, &Stored { to: real, ..Default::default() });
            }
            s.into()
        }),
        true,
    );
}

// ---------------------------------------------------------------- Пошук

#[derive(Debug, Clone, PartialEq)]
pub struct Found {
    pub key: String,
    pub title: String,
    /// Назва іншою мовою.
    pub sub: String,
}

fn hits(lang: &str, generator: &str) -> Result<Vec<(i64, Found)>, String> {
    let want = if lang == "ru" { "en" } else { "ru" };
    let v = ask(lang, &format!("action=query&{generator}&prop=langlinks&lllang={want}&lllimit=100"))?;
    let mut out: Vec<(i64, Found)> = v["query"]["pages"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|p| {
            let title = p["title"].as_str()?.to_string();
            let sub = p["langlinks"][0]["title"].as_str().unwrap_or_default().to_string();
            Some((p["index"].as_i64().unwrap_or(99), Found { key: format!("{lang}{}{title}", if lang == "ru" { '!' } else { ':' }), title, sub }))
        })
        .collect();
    out.sort_by_key(|x| x.0);
    Ok(out)
}

/// Кирилицею шукаємо в російській вікі, латиницею — в англійській.
pub fn search(q: &str) -> Result<Vec<Found>, String> {
    let lang = if q.chars().any(|c| ('\u{400}'..='\u{52f}').contains(&c)) { "ru" } else { "en" };
    let q = encode(q);
    let (a, b) = std::thread::scope(|s| {
        let a = s.spawn(|| hits(lang, &format!("generator=prefixsearch&gpssearch={q}&gpslimit=12")));
        let b = hits(lang, &format!("generator=search&gsrsearch={q}&gsrlimit=20"));
        (a.join().unwrap_or_else(|_| Err("thread".into())), b)
    });
    if let (Err(e), Err(_)) = (&a, &b) {
        return Err(e.clone());
    }
    let mut out: Vec<Found> = Vec::new();
    for (_, f) in a.unwrap_or_default().into_iter().chain(b.unwrap_or_default()) {
        if !out.iter().any(|x| x.title == f.title) {
            out.push(f);
        }
    }
    Ok(out)
}

// ---------------------------------------------------------------- Закладки й нещодавні

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Mark {
    pub key: String,
    pub title: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Saved {
    pub marks: Vec<Mark>,
    pub recent: Vec<Mark>,
}

impl Saved {
    pub fn load() -> Self {
        store::load_json(SAVED).unwrap_or_default()
    }

    pub fn save(&self) {
        store::save_json(SAVED, self);
    }

    pub fn visit(&mut self, m: Mark) {
        if self.recent.first() == Some(&m) {
            return;
        }
        self.recent.retain(|x| x.key != m.key);
        self.recent.insert(0, m);
        self.recent.truncate(RECENT);
    }

    pub fn marked(&self, key: &str) -> bool {
        self.marks.iter().any(|m| m.key == key)
    }

    pub fn toggle(&mut self, m: Mark) {
        if self.marked(&m.key) {
            self.marks.retain(|x| x.key != m.key);
        } else {
            self.marks.push(m);
        }
    }
}

// ---------------------------------------------------------------- Кнопки «Wiki»

static ASKED: Mutex<Option<String>> = Mutex::new(None);

/// Відкрити адресу вікі у вкладці (з будь-якого місця інтерфейсу); інші адреси — у браузері.
pub fn open(url: &str) {
    match wiki_page::link(url).as_ref().and_then(key_of) {
        Some(_) => *ASKED.lock().unwrap_or_else(|e| e.into_inner()) = Some(url.to_string()),
        None => {
            let _ = open::that(url);
        }
    }
}

pub fn asked() -> Option<(String, String)> {
    let url = ASKED.lock().unwrap_or_else(|e| e.into_inner()).take()?;
    wiki_page::link(&url).as_ref().and_then(key_of)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_marks_and_recent() {
        let l = wiki_page::link("https://escapefromtarkov.fandom.com/wiki/Lay_the_Cable#Guide").unwrap();
        assert_eq!(key_of(&l), Some(("en:Lay the Cable".into(), "Guide".into())));
        assert_eq!(split("ru!Лес"), ("ru", true, "Лес"));
        let mark = |n: usize| Mark { key: format!("en!{n}"), title: n.to_string() };
        let mut s = Saved::default();
        for n in 0..40 {
            s.visit(mark(n));
        }
        s.visit(mark(38));
        assert_eq!((s.recent.len(), s.recent[0].title.as_str(), s.recent[1].title.as_str()), (RECENT, "38", "39"));
        s.toggle(mark(1));
        assert!(s.marked("en!1"));
        s.toggle(mark(1));
        assert!(s.marks.is_empty());
    }

    /// Справжні статті: `cargo test live_wiki_pages -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn live_wiki_pages() {
        for (key, least) in [("en:Customs", 20), ("en!Reshala", 15), ("ru!Решала", 10), ("en:Weapons", 10), ("en!Hideout", 20), ("en:Delivery From the Past", 8), ("en!Health system", 10)] {
            let s = fetch(key, true).unwrap();
            let t = std::time::Instant::now();
            let a = Article::from(s);
            let count = |f: fn(&Block) -> bool| a.blocks.iter().filter(|b| f(b)).count();
            println!(
                "{key} -> {} [{}] / {}: блоків {}, таблиць {}, карток {}, вкладок {}, галерей {}, {} мс",
                a.title,
                a.lang,
                a.other,
                a.blocks.len(),
                count(|b| matches!(b, Block::Table(_))),
                count(|b| matches!(b, Block::Info(..))),
                count(|b| matches!(b, Block::Tabs(_))),
                count(|b| matches!(b, Block::Gallery(_))),
                t.elapsed().as_millis()
            );
            assert!(a.blocks.len() >= least, "{key}");
        }
        assert_eq!(fetch("en!No such page 123", true).unwrap_err(), MISSING);
        let ru = search("тамож").unwrap();
        assert_eq!((ru[0].title.as_str(), ru[0].sub.as_str()), ("Таможня", "Customs"));
        assert!(search("salewa").unwrap().iter().any(|f| f.title.contains("Salewa") && f.sub.contains("Salewa")));
    }
}
