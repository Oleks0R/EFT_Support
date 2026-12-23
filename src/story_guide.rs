//! Підказки до сюжету: що й де знайти, які предмети й ключі потрібні.
//!
//! Джерело сюжету дає лише короткі назви цілей, а частини кроків і розділу «Борей» у ньому
//! немає. Тут — власні тексти трьома мовами за фактами Escape from Tarkov Wiki
//! (CC BY-NC-SA) у файлі `story_guide.txt`. Рядки файлу:
//!
//! - `@ id` — підказка до цілі джерела; `- id` — сховати застарілу ціль;
//! - `+ id вид розділ після` — власна ціль (`end` — у кінець); вид — `main` або назва кінцівки;
//! - `tu/te/tr` — її назва; `u/e/r` — текст підказки (укр., англ., рос.);
//! - `p мапа місце |укр|англ|рос` — місце: `x,y,z`, `~x,y,z` (приблизно), `key:id` (двері
//!   ключа) або `-` (точки не знаємо);
//! - `i дія id кількість` — предмет.

use std::collections::HashMap;
use std::sync::LazyLock;

use crate::api::{MapInfo, Pos};
use crate::i18n::{Lang, current, tr};
use crate::story::{Chapter, StoryObjective};

const SOURCE: &str = include_str!("story_guide.txt");
pub const BOREAS: &str = "boreas";
const BOREAS_ABOUT: &str = "A distress signal from the icebreaker Boreas, Paradigm Shipping's cargo and the code to the captain's bridge. The common source has no such chapter yet, so its steps come from the wiki.";

/// Текст трьома мовами: українською, англійською, російською.
#[derive(Default, Clone, Copy)]
pub struct Text([&'static str; 3]);

impl Text {
    pub fn get(&self) -> &'static str {
        self.0[match current() {
            Lang::Uk => 0,
            Lang::En => 1,
            Lang::Ru => 2,
        }]
    }
}

#[derive(Clone, Copy)]
enum At {
    Point { pos: Pos, rough: bool },
    /// Двері, які відмикає цей ключ.
    Door(&'static str),
    Unknown,
}

pub struct Place {
    /// `normalizedName` мапи.
    pub map: &'static str,
    at: At,
    pub text: Text,
}

impl Place {
    /// Точка на мапі, якщо відома.
    pub fn point(&self, map: &MapInfo) -> Option<Pos> {
        match self.at {
            At::Point { pos, .. } => Some(pos),
            At::Door(key) => {
                map.locks.iter().find(|l| l.key.as_ref().is_some_and(|k| k.id == key)).and_then(|l| l.position)
            }
            At::Unknown => None,
        }
    }

    /// Точка позначає район, а не саме місце.
    pub fn rough(&self) -> bool {
        matches!(self.at, At::Point { rough: true, .. })
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Need {
    Find,
    Give,
    Use,
    Key,
    Craft,
}

impl Need {
    pub fn label(self) -> &'static str {
        match self {
            Need::Find => tr("знайти"),
            Need::Give => tr("здати"),
            Need::Use => tr("узяти з собою"),
            Need::Key => tr("ключ"),
            Need::Craft => tr("виготовити"),
        }
    }
}

pub struct ItemNeed {
    pub id: &'static str,
    pub count: i64,
    pub need: Need,
    pub fir: bool,
}

#[derive(Default)]
pub struct Hint {
    id: &'static str,
    title: Text,
    pub text: Text,
    pub places: Vec<Place>,
    pub items: Vec<ItemNeed>,
    /// Власна ціль: (вид, розділ, після якої цілі).
    own: Option<(&'static str, &'static str, &'static str)>,
}

struct Guide {
    hints: Vec<Hint>,
    index: HashMap<&'static str, usize>,
    hidden: Vec<&'static str>,
}

static GUIDE: LazyLock<Guide> = LazyLock::new(|| parse(SOURCE).expect("story_guide.txt"));

fn parse(text: &'static str) -> Result<Guide, String> {
    let mut hints: Vec<Hint> = Vec::new();
    let mut hidden = Vec::new();
    for line in text.lines().map(str::trim_end).filter(|l| !l.is_empty() && !l.starts_with(';')) {
        let bad = || format!("незрозумілий рядок: {line}");
        let (tag, rest) = line.split_once(' ').ok_or_else(bad)?;
        match tag {
            "-" => hidden.push(rest),
            "@" => hints.push(Hint { id: rest, ..Default::default() }),
            "+" => {
                let w: Vec<&'static str> = rest.split(' ').collect();
                let [id, kind, chapter, after] = w[..] else { return Err(bad()) };
                hints.push(Hint { id, own: Some((kind, chapter, after)), ..Default::default() });
            }
            _ => {
                let h = hints.last_mut().ok_or_else(bad)?;
                match tag {
                    "u" => h.text.0[0] = rest,
                    "e" => h.text.0[1] = rest,
                    "r" => h.text.0[2] = rest,
                    "tu" => h.title.0[0] = rest,
                    "te" => h.title.0[1] = rest,
                    "tr" => h.title.0[2] = rest,
                    "p" => h.places.push(place(rest).ok_or_else(bad)?),
                    "i" => h.items.push(item(rest).ok_or_else(bad)?),
                    _ => return Err(bad()),
                }
            }
        }
    }
    let index = hints.iter().enumerate().map(|(i, h)| (h.id, i)).collect();
    Ok(Guide { hints, index, hidden })
}

fn place(s: &'static str) -> Option<Place> {
    let mut parts = s.split('|');
    let (map, at) = parts.next()?.trim().split_once(' ')?;
    let text = Text([parts.next()?, parts.next()?, parts.next()?]);
    let at = if at == "-" {
        At::Unknown
    } else if let Some(key) = at.strip_prefix("key:") {
        At::Door(key)
    } else {
        let xyz: Vec<f64> = at.trim_start_matches('~').split(',').map(|v| v.parse().ok()).collect::<Option<_>>()?;
        let [x, y, z] = xyz[..] else { return None };
        At::Point { pos: Pos { x, y, z }, rough: at.starts_with('~') }
    };
    Some(Place { map, at, text })
}

fn item(s: &'static str) -> Option<ItemNeed> {
    let mut w = s.split(';').next()?.split_whitespace();
    let verb = w.next()?;
    let need = match verb {
        "find" => Need::Find,
        "give" | "fir" => Need::Give,
        "use" => Need::Use,
        "key" => Need::Key,
        "craft" => Need::Craft,
        _ => return None,
    };
    Some(ItemNeed { id: w.next()?, count: w.next()?.parse().ok()?, need, fir: verb == "fir" })
}

pub fn hint(objective: &str) -> Option<&'static Hint> {
    GUIDE.index.get(objective).map(|i| &GUIDE.hints[*i])
}

/// Назва власної цілі мовою інтерфейсу (`None` — ціль із джерела).
pub fn own_title(objective: &str) -> Option<&'static str> {
    hint(objective).filter(|h| h.own.is_some()).map(|h| h.title.get())
}

/// Групи цілей окремих кінцівок: (вид, заголовок).
pub fn routes() -> [(&'static str, &'static str); 5] {
    [
        ("savior", tr("Кінцівка «Рятівник»")),
        ("debtor", tr("Кінцівка «Боржник»")),
        ("survivor", tr("Кінцівка «Той, хто вижив»")),
        ("fallen", tr("Кінцівка «Занепалий»")),
        ("terminal", tr("Фінальний рейд на Термінал")),
    ]
}

/// Доповнити розділи джерела: сховати застарілі цілі, додати пропущені кроки й «Борей».
pub fn complete(chapters: &mut Vec<Chapter>) {
    let boreas_known = chapters.iter().any(|c| c.id == BOREAS);
    if !boreas_known {
        chapters.push(Chapter {
            id: BOREAS.into(),
            name: "Boreas".into(),
            wiki_link: Some("https://escapefromtarkov.fandom.com/wiki/Boreas".into()),
            order: chapters.iter().map(|c| c.order).max().unwrap_or(0) + 1,
            description: BOREAS_ABOUT.into(),
            rewards: "Unlocks achievement Cracks in the Ice".into(),
            ..Default::default()
        });
    }
    for c in chapters.iter_mut() {
        c.objectives.retain(|o| !GUIDE.hidden.contains(&o.id.as_str()));
        // Джерело й вікі називають різні боки ТЦ — у підказці є уточнення.
        if let Some(o) = c.objectives.iter_mut().find(|o| o.id == "batya-main-4") {
            o.notes.clear();
        }
    }
    for h in &GUIDE.hints {
        let Some((kind, chapter, after)) = h.own else { continue };
        if boreas_known && chapter == BOREAS {
            continue;
        }
        let Some(c) = chapters.iter_mut().find(|c| c.id == chapter) else { continue };
        if c.objectives.iter().any(|o| o.id == h.id) {
            continue;
        }
        let at = c.objectives.iter().position(|o| o.id == after).map_or(c.objectives.len(), |i| i + 1);
        c.objectives.insert(at, StoryObjective {
            id: h.id.into(),
            kind: kind.into(),
            description: h.title.0[1].into(),
            notes: String::new(),
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn guide_is_consistent() {
        let g = parse(SOURCE).unwrap();
        assert_eq!(g.index.len(), g.hints.len(), "повтор id");
        let kinds: HashSet<&str> = routes().iter().map(|r| r.0).chain(["main"]).collect();
        let ids: HashSet<&str> = g.index.keys().copied().collect();
        let full = |t: &Text| t.0.iter().all(|s| !s.is_empty());
        let blank = |t: &Text| t.0.iter().all(|s| s.is_empty());
        for h in &g.hints {
            assert!(full(&h.text) || blank(&h.text), "{}: текст не всіма мовами", h.id);
            assert!(!blank(&h.text) || !h.places.is_empty() || !h.items.is_empty() || h.own.is_some(), "{}: порожньо", h.id);
            for p in &h.places {
                assert!(full(&p.text) || blank(&p.text), "{}: місце не всіма мовами", h.id);
            }
            for i in &h.items {
                assert!(i.id.len() == 24 && i.count > 0, "{}: предмет {}", h.id, i.id);
            }
            if let Some((kind, _, after)) = h.own {
                assert!(full(&h.title), "{}: назва", h.id);
                assert!(kinds.contains(kind), "{}: вид {kind}", h.id);
                assert!(after == "end" || ids.contains(after), "{}: після {after}", h.id);
            }
        }
    }

    #[test]
    fn completes_chapters() {
        let o = |id: &str| StoryObjective { id: id.into(), kind: "main".into(), ..Default::default() };
        let mut ch = vec![
            Chapter { id: "batya".into(), order: 3, objectives: vec![o("batya-main-20"), o("batya-new")], ..Default::default() },
            Chapter { id: "the-labyrinth".into(), order: 8, objectives: vec![o("the-labyrinth-main-1")], ..Default::default() },
        ];
        complete(&mut ch);
        let ids: Vec<&str> = ch[0].objectives.iter().map(|o| o.id.as_str()).collect();
        assert_eq!(ids[..3], ["batya-main-20", "batya-x-1", "batya-x-2"], "кроки йдуть одразу після своєї цілі");
        assert_eq!(*ids.last().unwrap(), "batya-new");
        assert_eq!(ch[1].objectives[0].id, "the-labyrinth-x-1", "застарілу ціль сховано");
        let b = ch.last().unwrap();
        assert_eq!((b.id.as_str(), b.order, b.objectives.len()), (BOREAS, 9, 20));
        // Повторний виклик нічого не дублює.
        let n: usize = ch.iter().map(|c| c.objectives.len()).sum();
        complete(&mut ch);
        assert_eq!(n, ch.iter().map(|c| c.objectives.len()).sum::<usize>());
    }
}
