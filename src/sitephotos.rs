//! Фото місць з eft.su: завантажуємо лише для квесту, який відкрили, і зберігаємо на цьому комп'ютері.
//!
//! Запити йдуть по одному й з паузою. Якщо сайт відмовив (403 або 429), до перезапуску більше не питаємо.

use std::cell::RefCell;
use std::collections::HashMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use crate::i18n::tr;
use crate::api::Task;
use crate::photo_steps::{self, Links};
use crate::photos::{self, Shown};
use crate::store::{self, Cached};

const API: &str = "https://api.eft.su/api/quest-image/by-quest/";
const FILES: &str = "https://eft.su/uploads/quests/";
/// Скільки збережений список вважати свіжим (секунди).
const FRESH: u64 = 30 * 86_400;
/// Квест має побути відкритим стільки, перш ніж питати сайт: інакше гортання списку дає зайві запити.
const SETTLE: Duration = Duration::from_millis(500);
const PAUSE: Duration = Duration::from_millis(300);
const MAX_BYTES: u64 = 10_000_000;
const MAX_PHOTOS: usize = 30;

/// Запис у списку сайту.
#[derive(Debug, Deserialize)]
struct Row {
    #[serde(rename = "imagePath")]
    image: String,
    description: Option<String>,
    /// Так, з одруківкою, поле називається на сайті.
    #[serde(default, rename = "posotoin")]
    position: i64,
}

/// Збережене фото: назва файлу в папці квесту й підпис.
#[derive(Clone, Debug, Serialize, Deserialize)]
struct Saved {
    file: String,
    caption: String,
}

#[derive(Default)]
pub struct Status {
    pub photos: Vec<Shown>,
    pub loading: bool,
    pub error: Option<String>,
}

struct Update {
    task: String,
    photos: Vec<Shown>,
    done: bool,
    error: Option<String>,
    blocked: bool,
}

#[derive(Default)]
pub struct Site {
    pub enabled: bool,
    scanned: bool,
    pub links: Links,
    list: HashMap<String, Status>,
    /// Квест, який зараз на екрані, і відколи.
    want: RefCell<Option<(String, Instant)>>,
    link: Option<(Sender<String>, Receiver<Update>)>,
    blocked: bool,
}

/// Папка квесту. `None` — це не id квесту.
fn folder(task: &str) -> Option<PathBuf> {
    let ok = task.len() == 24 && task.bytes().all(|b| b.is_ascii_hexdigit());
    ok.then(|| store::data_dir().join("photos_site").join(task))
}

/// Назва файлу з відповіді сайту стає частиною адреси й шляху на диску, тож приймаємо лише просту.
fn safe_name(name: &str) -> bool {
    let simple = name.bytes().all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b));
    simple && !name.starts_with('.') && photos::is_image(Path::new(name))
}

fn order(mut rows: Vec<Row>) -> Vec<Row> {
    rows.retain(|r| safe_name(&r.image));
    rows.sort_by_key(|r| r.position);
    rows.truncate(MAX_PHOTOS);
    rows
}

fn shown(dir: &Path, list: &[Saved]) -> Vec<Shown> {
    list.iter()
        .map(|s| Shown { path: dir.join(&s.file), caption: s.caption.clone(), group: String::new(), site: true })
        .filter(|s| s.path.is_file())
        .collect()
}

fn read_saved(dir: &Path) -> Option<Cached<Vec<Saved>>> {
    serde_json::from_str(&std::fs::read_to_string(dir.join("list.json")).ok()?).ok()
}

enum Fail {
    /// Сайт відмовляє: далі не питаємо.
    Refused,
    Other(String),
}

fn get(client: &reqwest::blocking::Client, url: &str) -> Result<Vec<u8>, Fail> {
    let other = |e: String| Fail::Other(e);
    let r = client.get(url).send().map_err(|_| other(tr("сайт не відповідає").into()))?;
    if matches!(r.status().as_u16(), 401 | 403 | 429) {
        return Err(Fail::Refused);
    }
    if !r.status().is_success() {
        return Err(other(format!("HTTP {}", r.status().as_u16())));
    }
    let mut bytes = Vec::new();
    r.take(MAX_BYTES + 1).read_to_end(&mut bytes).map_err(|_| other(tr("сайт не відповідає").into()))?;
    if bytes.len() as u64 > MAX_BYTES {
        return Err(other(tr("файл завеликий").into()));
    }
    Ok(bytes)
}

/// Завантажити фото квесту; після кожного — `step` з уже готовими.
fn load(client: &reqwest::blocking::Client, task: &str, step: impl Fn(Vec<Shown>)) -> Result<Vec<Shown>, Fail> {
    let dir = folder(task).ok_or_else(|| Fail::Other("id".into()))?;
    let io = |e: std::io::Error| Fail::Other(e.to_string());
    let rows: Vec<Row> = serde_json::from_slice(&get(client, &format!("{API}{task}"))?).map_err(|e| Fail::Other(e.to_string()))?;
    std::fs::create_dir_all(&dir).map_err(io)?;
    let old = read_saved(&dir).map(|c| c.data).unwrap_or_default();
    let mut saved: Vec<Saved> = Vec::new();
    for r in order(rows) {
        let stem = r.image.rsplit_once('.').map_or(r.image.as_str(), |x| x.0).to_string();
        let caption = r.description.unwrap_or_default().trim().to_string();
        let have = old.iter().find(|s| s.file.rsplit_once('.').is_some_and(|x| x.0 == stem) && dir.join(&s.file).is_file());
        let file = match have {
            Some(s) => s.file.clone(),
            None => {
                std::thread::sleep(PAUSE);
                // Пошкоджену чи надто малу картинку просто пропускаємо.
                let Ok((data, ext)) = photos::prepare(&get(client, &format!("{FILES}{}", r.image))?) else { continue };
                let file = format!("{stem}.{ext}");
                std::fs::write(dir.join(&file), data).map_err(io)?;
                file
            }
        };
        saved.push(Saved { file, caption });
        step(shown(&dir, &saved));
    }
    // Список пишемо наприкінці: обірване завантаження наступного разу почнеться знову.
    let text = serde_json::to_string(&Cached { fetched_at: store::now(), data: &saved }).unwrap_or_default();
    std::fs::write(dir.join("list.json"), text).map_err(io)?;
    Ok(shown(&dir, &saved))
}

fn worker(asked: Receiver<String>, out: Sender<Update>, wake: impl Fn()) {
    let client = reqwest::blocking::Client::builder()
        .user_agent(concat!("EFT-Helper/", env!("CARGO_PKG_VERSION")))
        .timeout(Duration::from_secs(30))
        .build();
    let Ok(client) = client else { return };
    for task in asked {
        let send = |photos: Vec<Shown>, done: bool, error: Option<String>, blocked: bool| {
            let _ = out.send(Update { task: task.clone(), photos, done, error, blocked });
            wake();
        };
        match load(&client, &task, |p| send(p, false, None, false)) {
            Ok(p) => send(p, true, None, false),
            Err(Fail::Refused) => send(Vec::new(), true, Some(tr("сайт відмовив у доступі").into()), true),
            Err(Fail::Other(e)) => send(Vec::new(), true, Some(e), false),
        }
        std::thread::sleep(PAUSE);
    }
}

impl Site {
    /// Фото відкритого квесту. Якщо їх ще немає, `tick` поставить квест у чергу.
    pub fn get(&self, task: &str) -> Option<&Status> {
        if !self.enabled {
            return None;
        }
        let mut want = self.want.borrow_mut();
        if want.as_ref().is_none_or(|w| w.0 != task) {
            *want = Some((task.to_string(), Instant::now()));
        }
        self.list.get(task)
    }

    /// Уже готові фото кроку, без запиту до сайту.
    pub fn of_step(&self, task: &Task, step: usize) -> Vec<Shown> {
        let all = self.list.get(&task.id).filter(|_| self.enabled).map_or(&[][..], |s| &s.photos);
        all.iter().filter(|p| self.links.steps(task, photo_steps::key(&p.path)).contains(&step)).cloned().collect()
    }

    /// Раніше збережене — у пам'ять, щоб фото були й у плані рейду, а не лише у відкритому квесті.
    fn scan(&mut self) {
        self.links = Links::load();
        for e in std::fs::read_dir(store::data_dir().join("photos_site")).into_iter().flatten().flatten() {
            let name = e.file_name().to_string_lossy().to_string();
            let Some(dir) = folder(&name) else { continue };
            // Застаріле пропускаємо: коли квест відкриють, список оновиться.
            if let Some(c) = read_saved(&dir).filter(|c| store::now().saturating_sub(c.fetched_at) < FRESH) {
                self.list.insert(name, Status { photos: shown(&dir, &c.data), ..Default::default() });
            }
        }
    }

    pub fn retry(&mut self, task: &str) {
        self.list.remove(task);
    }

    /// Прийняти завантажене і, якщо треба, запитати фото відкритого квесту.
    pub fn tick(&mut self, ctx: &eframe::egui::Context) {
        let news: Vec<Update> = self.link.iter().flat_map(|l| l.1.try_iter()).collect();
        for u in news {
            self.blocked |= u.blocked;
            let s = self.list.entry(u.task).or_default();
            // Невдале оновлення не ховає того, що вже є.
            if u.error.is_none() {
                s.photos = u.photos;
            }
            s.loading = !u.done;
            s.error = u.error;
        }
        if !self.enabled {
            return;
        }
        if !std::mem::replace(&mut self.scanned, true) {
            self.scan();
        }
        let Some((task, since)) = self.want.borrow().clone() else { return };
        let Some(dir) = folder(&task) else { return };
        if !self.list.contains_key(&task) {
            let saved = read_saved(&dir);
            let fresh = saved.as_ref().is_some_and(|c| store::now().saturating_sub(c.fetched_at) < FRESH);
            let photos = saved.map(|c| shown(&dir, &c.data)).unwrap_or_default();
            if !fresh && !self.blocked && since.elapsed() < SETTLE {
                ctx.request_repaint_after(SETTLE);
                return;
            }
            let ask = !fresh && !self.blocked;
            let error = (!fresh && self.blocked).then(|| tr("сайт відмовив у доступі").to_string());
            self.list.insert(task.clone(), Status { photos, loading: ask, error });
            if ask {
                let ctx = ctx.clone();
                let link = self.link.get_or_insert_with(|| {
                    let ((tx, asked), (out, rx)) = (channel(), channel());
                    std::thread::spawn(move || worker(asked, out, move || ctx.request_repaint()));
                    (tx, rx)
                });
                let _ = link.0.send(task);
            }
            ctx.request_repaint();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_plain_file_names_are_accepted() {
        assert!(safe_name("0_1698593462.webp") && safe_name("2fdae598-9336.webp"));
        for bad in ["../a.webp", "a/b.webp", "a\\b.webp", "C:x.webp", ".webp", "a.exe", "a.webp?x=1", "", "a b.webp"] {
            assert!(!safe_name(bad), "{bad}");
        }
        assert!(folder("626bd75e47ea7f506e5493c5").is_some());
        assert!(folder("../../../../../../etc12345").is_none() && folder("").is_none());
    }

    #[test]
    fn list_is_sorted_by_position() {
        let text = r#"[{"id":1,"questId":"x","imagePath":"b.webp","description":null,"posotoin":1},
            {"id":2,"questId":"x","imagePath":"../c.webp","description":null,"posotoin":2},
            {"id":3,"questId":"x","imagePath":"a.webp","description":"Двері","posotoin":0}]"#;
        let rows = order(serde_json::from_str(text).unwrap());
        assert_eq!(rows.iter().map(|r| r.image.as_str()).collect::<Vec<_>>(), ["a.webp", "b.webp"]);
        assert_eq!(rows[0].description.as_deref(), Some("Двері"));
    }
}
