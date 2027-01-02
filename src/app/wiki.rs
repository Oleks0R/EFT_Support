//! Вкладка «Вікі»: пошук і читання статей Escape from Tarkov Wiki прямо в застосунку.

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};

use eframe::egui::{self, Align, Color32, RichText, Sense, Vec2};

use super::livemap::fmt_ago;
use super::search::Target;
use super::{App, GOLD, Tab, theme};
use crate::i18n::tr;
use crate::images::ImageCache;
use crate::photos::page_title;
use crate::wiki::{self, Article, Found, Mark, Saved};
use crate::wiki_page::{Block, Cell, Img, InfoRow, Inline, Line, Link, Style, Table, resolve};

/// Розділи ліворуч: піктограма, назва, статті (підпис — англійська назва сторінки).
const SECTIONS: &[(&str, &str, &[(&str, &str)])] = &[
    (
        theme::I_TARGET,
        "Зброя й спорядження",
        &[
            ("Зброя", "Weapons"),
            ("Боєприпаси", "Ammunition"),
            ("Модулі зброї", "Weapon mods"),
            ("Бронежилети", "Armor vests"),
            ("Шоломи й головні убори", "Headwear"),
            ("Розвантаження", "Chest rigs"),
            ("Рюкзаки", "Backpacks"),
        ],
    ),
    (
        theme::I_COLLECT,
        "Предмети",
        &[
            ("Предмети для бартеру", "Loot"),
            ("Ключі й документи", "Keys & Intel"),
            ("Медицина", "Medical"),
            ("Їжа й напої", "Provisions"),
            ("Контейнери й кейси", "Containers"),
        ],
    ),
    (
        theme::I_MAPS,
        "Локації",
        &[
            ("Усі локації", "Map of Tarkov"),
            ("Берег", "Shoreline"),
            ("Вулиці Таркова", "Streets of Tarkov"),
            ("Епіцентр", "Ground Zero"),
            ("Завод", "Factory"),
            ("Криголам", "Icebreaker"),
            ("Лабораторія", "The Lab"),
            ("Лабіринт", "The Labyrinth"),
            ("Ліс", "Woods"),
            ("Маяк", "Lighthouse"),
            ("Митниця", "Customs"),
            ("Резерв", "Reserve"),
            ("Розв'язка", "Interchange"),
            ("Термінал", "Terminal"),
            ("Переходи між локаціями", "Transits"),
        ],
    ),
    (
        theme::I_BOSS,
        "Боси й фракції",
        &[
            ("Усі боси", "Bosses"),
            ("Глухар", "Glukhar"),
            ("Зрячий", "Zryachiy"),
            ("Кабан", "Kaban"),
            ("Кілла", "Killa"),
            ("Колонтай", "Kollontay"),
            ("Партизан", "Partisan"),
            ("Решала", "Reshala"),
            ("Санітар", "Sanitar"),
            ("Тагілла", "Tagilla"),
            ("Штурман", "Shturman"),
            ("Гуни", "The Goons"),
            ("Культисти", "Cultists"),
            ("Відступники", "Rogues"),
            ("Рейдери", "Scav Raiders"),
            ("Дикі", "Scavs"),
            ("Фракції", "Factions"),
        ],
    ),
    (
        theme::I_QUESTS,
        "Квести й сюжет",
        &[
            ("Усі квести", "en!Quests"),
            ("Сюжетні розділи", "Story chapters"),
            ("Кінцівки", "Endings"),
            ("Сезон 2", "Season 2: UNTAR Control"),
            ("Події", "Events"),
            ("Досягнення", "Achievements"),
        ],
    ),
    (
        theme::I_HIDEOUT,
        "Схованка й торгівля",
        &[("Схованка", "Hideout"), ("Крафти", "Crafts"), ("Бартер", "Barter trades"), ("Торговці й барахолка", "Trading"), ("Страхування", "Insurance")],
    ),
    (
        theme::I_INFO,
        "Механіки",
        &[
            ("Здоров'я й поранення", "Health system"),
            ("Балістика", "Ballistics"),
            ("Навички", "Character skills"),
            ("Досвід і рівні", "Experience"),
            ("Престиж", "Prestige"),
            ("Знайдено в рейді", "Found in raid"),
            ("Керування", "Controls"),
            ("Історія змін гри", "Changelog"),
        ],
    ),
];

/// Російська вікі не має спільної сторінки квестів: вони розкладені за торговцями.
const RU_QUESTS: &[&str] = &[
    "Квесты Прапора",
    "Квесты Терапевта",
    "Квесты Скупщика",
    "Квесты Лыжника",
    "Квесты Миротворца",
    "Квесты Механика",
    "Квесты Барахольщика",
    "Квесты Егеря",
    "Квесты Рефа",
    "Квесты Смотрителя",
    "Квесты Водителя БТР",
];

/// Скільки секунд тиші в полі пошуку чекати перед запитом.
const PAUSE: f64 = 0.35;
const SOURCE: &str = "Escape from Tarkov Wiki · CC BY-NC-SA";

#[derive(Clone, Copy, PartialEq)]
enum List {
    Sections,
    Marks,
    Recent,
}

enum Reply {
    /// Ключ, стаття, чи це остання відповідь.
    Article(String, Result<Article, String>, bool),
    Found(String, Result<Vec<Found>, String>),
}

/// Відкрите фото: (адреса, підпис) і котре з них.
struct Zoom {
    photos: Vec<(String, String)>,
    index: usize,
}

pub(super) struct WikiState {
    /// Ключ відкритої статті (для історії переходів).
    pub(super) selected: Option<String>,
    /// Для якого ключа вже просили статтю.
    asked: Option<String>,
    article: Option<Arc<Article>>,
    jumps: Vec<(&'static str, String, Jump)>,
    loading: bool,
    error: Option<String>,
    anchor: Option<String>,
    sizes: Sizes,
    list: List,
    query: String,
    typed_at: f64,
    /// Запит, на який чекаємо або вже маємо відповідь.
    sent: String,
    found: Option<Result<Vec<Found>, String>>,
    saved: Saved,
    zoom: Option<Zoom>,
    tx: Sender<Reply>,
    rx: Receiver<Reply>,
}

impl Default for WikiState {
    fn default() -> Self {
        let (tx, rx) = channel();
        Self {
            selected: None,
            asked: None,
            article: None,
            jumps: Vec::new(),
            loading: false,
            error: None,
            anchor: None,
            sizes: Sizes::default(),
            list: List::Sections,
            query: String::new(),
            typed_at: 0.0,
            sent: String::new(),
            found: None,
            saved: Saved::load(),
            zoom: None,
            tx,
            rx,
        }
    }
}

#[derive(Clone)]
enum Jump {
    To(Target),
    Key(String),
}

impl App {
    /// Відкрити статтю за ключем (`en:Customs`), одразу на розділі `anchor`.
    pub(super) fn wiki_open(&mut self, key: String, anchor: String) {
        self.tab = Tab::Wiki;
        self.wiki.anchor = (!anchor.is_empty()).then_some(anchor);
        self.wiki.selected = Some(key);
    }

    /// Натиснуті десь кнопки «Wiki».
    pub(super) fn wiki_asked(&mut self, ctx: &egui::Context) {
        if let Some((key, anchor)) = wiki::asked() {
            self.wiki_open(key, anchor);
            self.photo_view = None;
            ctx.request_repaint();
        }
    }

    pub(super) fn wiki_search(&mut self, q: &str) {
        self.wiki.query = q.to_string();
    }

    fn wiki_load(&mut self, ctx: &egui::Context, key: String, force: bool) {
        let w = &mut self.wiki;
        w.asked = Some(key.clone());
        w.loading = true;
        w.error = None;
        if !force {
            w.article = None;
        }
        let russian = self.progress.lang == "ru";
        let (tx, ctx) = (w.tx.clone(), ctx.clone());
        std::thread::spawn(move || {
            wiki::load(&key, russian, force, |a, last| {
                let _ = tx.send(Reply::Article(key.clone(), a, last));
                ctx.request_repaint();
            });
        });
    }

    fn wiki_poll(&mut self, ctx: &egui::Context) {
        while let Ok(r) = self.wiki.rx.try_recv() {
            match r {
                Reply::Article(key, a, last) if self.wiki.asked.as_ref() == Some(&key) => {
                    self.wiki.loading = !last;
                    match a {
                        Ok(mut a) => {
                            self.wiki_pictures(&mut a);
                            self.wiki.jumps = self.wiki_jumps(&a, &key);
                            self.wiki.sizes = Sizes::default();
                            self.wiki.saved.visit(Mark { key: a.key(), title: a.title.clone() });
                            self.wiki.saved.save();
                            self.wiki.article = Some(Arc::new(a));
                        }
                        Err(e) => self.wiki.error = Some(e),
                    }
                }
                Reply::Found(q, r) if self.wiki.sent == q => self.wiki.found = Some(r),
                _ => {}
            }
        }
        if self.wiki.selected.is_some() && self.wiki.selected != self.wiki.asked {
            let key = self.wiki.selected.clone().unwrap_or_default();
            self.wiki_load(ctx, key, false);
        }
        // Пошук — коли перестали друкувати.
        let w = &mut self.wiki;
        let q = w.query.trim().to_string();
        if q.chars().count() < 2 {
            w.sent.clear();
            w.found = None;
        } else if q != w.sent {
            let wait = PAUSE - (ctx.input(|i| i.time) - w.typed_at);
            if wait > 0.0 {
                ctx.request_repaint_after_secs(wait as f32 + 0.02);
            } else {
                w.sent = q.clone();
                w.found = None;
                let (tx, ctx) = (w.tx.clone(), ctx.clone());
                std::thread::spawn(move || {
                    let r = wiki::search(&q);
                    let _ = tx.send(Reply::Found(q, r));
                    ctx.request_repaint();
                });
            }
        }
    }

    /// Картинки статті: сервер вікі віддає їх лише браузеру, тому іконки предметів і портрети
    /// босів беремо з tarkov.dev, а фото місць — ті, що людина вже зберегла.
    fn wiki_pictures(&self, a: &mut Article) {
        let mut known: HashMap<String, String> = HashMap::new();
        for b in &self.bosses.data {
            if let Some(u) = &b.image_portrait_link {
                known.insert(slim(&b.normalized_name), u.clone());
                known.insert(slim(&b.name), u.clone());
            }
        }
        // На сторінку зброї ведуть і збірки: стандартна виглядає краще за голу ствольну коробку.
        let mut items: Vec<_> = self.items.data.iter().collect();
        items.sort_by_key(|i| (!(i.name.ends_with("Стандарт") || i.name.ends_with("Default")), i.name.len()));
        for i in items {
            if let Some(u) = &i.icon_link {
                known.entry(slim(&i.name)).or_insert_with(|| u.clone());
                if let Some(t) = i.wiki_link.as_deref().and_then(page_title) {
                    known.entry(slim(&t)).or_insert_with(|| u.clone());
                }
            }
        }
        let have = &self.photos.have;
        let find = |i: &Img| {
            if let Some(p) = have.get(&crate::photos::key_of(&i.name)) {
                return Some(format!("file:{}", p.display()));
            }
            match &i.link {
                Some(Link::Page(_, t, _)) => known.get(&slim(t)).cloned(),
                _ => None,
            }
        };
        let main = known.get(&slim(a.english())).or_else(|| known.get(&slim(&a.title))).map(|u| large(u));
        resolve(&mut a.blocks, &find);
        for b in &mut a.blocks {
            if let Block::Info(_, Some(i), _) = b
                && i.src.is_empty()
                && let Some(u) = &main
            {
                i.src = u.clone();
            }
        }
    }

    /// Те саме в застосунку: ціна предмета, опис квесту, бос, мапа, двері ключа.
    fn wiki_jumps(&self, a: &Article, key: &str) -> Vec<(&'static str, String, Jump)> {
        let asked = key.get(3..).unwrap_or_default();
        let same = |link: Option<&String>, name: &str| {
            link.and_then(|l| page_title(l)).is_some_and(|t| t == a.english() || t == asked) || (!name.is_empty() && name == a.title)
        };
        let mut out = Vec::new();
        if let Some(t) = self.tasks.data.iter().find(|t| same(t.wiki_link.as_ref(), &t.name)) {
            out.push((theme::I_QUESTS, tr("Квест у застосунку").to_string(), Jump::To(Target::Quest(t.id.clone()))));
        }
        // У зброї на одну сторінку ведуть і готові збірки: найкоротша назва — сама зброя.
        if let Some(i) = self.items.data.iter().filter(|i| same(i.wiki_link.as_ref(), &i.name)).min_by_key(|i| i.name.len()) {
            out.push((theme::I_PRICES, tr("Ціна й де використовується").to_string(), Jump::To(Target::Item(i.id.clone()))));
            if !self.key_locks(&i.id).is_empty() {
                out.push((theme::I_KEY, tr("Двері на мапі").to_string(), Jump::Key(i.id.clone())));
            }
        }
        if let Some(m) = self.maps.data.iter().filter(|m| same(m.wiki.as_ref(), &m.name)).min_by_key(|m| m.name.len()) {
            out.push((theme::I_MAPS, tr("Відкрити мапу").to_string(), Jump::To(Target::Map(m.id.clone()))));
        }
        let boss = match a.english() {
            "Cultists" => "cultist-priest".to_string(),
            "Scav Raiders" => "raider".to_string(),
            "Rogues" => "rogue".to_string(),
            "The Goons" => "knight".to_string(),
            "Black Division" => "black-div".to_string(),
            t => t.to_lowercase().replace(' ', "-"),
        };
        if let Some(b) = self.bosses.data.iter().find(|b| !b.normalized_name.is_empty() && b.normalized_name == boss) {
            out.push((theme::I_BOSS, tr("Де з'являється і що падає").to_string(), Jump::To(Target::Boss(b.id.clone()))));
        }
        if let Some(c) = self.story.data.iter().flat_map(|c| c.data.iter()).find(|c| same(c.wiki_link.as_ref(), "")) {
            out.push((theme::I_BOOK, tr("Розділ сюжету").to_string(), Jump::To(Target::Chapter(c.id.clone()))));
        }
        if a.english() == "Hideout" {
            out.push((theme::I_HIDEOUT, tr("Моя схованка").to_string(), Jump::To(Target::Station(self.selected_station.clone().unwrap_or_default()))));
        }
        out
    }

    pub(super) fn wiki_tab(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        self.wiki_poll(&ctx);
        egui::Panel::left("wiki_list")
            .resizable(true)
            .default_size(270.0)
            .size_range(220.0..=420.0)
            .frame(egui::Frame::new().fill(theme::BG).inner_margin(egui::Margin::same(12)))
            .show(ui, |ui| self.wiki_list(ui));
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(theme::PANEL).inner_margin(egui::Margin::same(14)))
            .show(ui, |ui| self.wiki_article(ui));
        self.wiki_zoom(&ctx);
    }

    fn wiki_list(&mut self, ui: &mut egui::Ui) {
        let mut open: Option<String> = None;
        let now = ui.input(|i| i.time);
        let russian = self.progress.lang == "ru";
        let w = &mut self.wiki;
        let width = ui.available_width();
        if theme::search(ui, &mut w.query, tr("Пошук у вікі"), width).changed() {
            w.typed_at = now;
        }
        ui.add_space(4.0);
        if w.query.trim().chars().count() >= 2 {
            match &w.found {
                None => {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label(theme::muted(tr("Шукаю…")));
                    });
                }
                Some(Err(_)) => {
                    ui.add(egui::Label::new(theme::muted(tr("Пошук працює лише з інтернетом. Відкриті раніше статті — у «Нещодавніх»."))).wrap());
                }
                Some(Ok(list)) if list.is_empty() => {
                    ui.label(theme::muted(tr("Нічого не знайдено")));
                }
                Some(Ok(list)) => {
                    egui::ScrollArea::vertical().id_salt("wiki_found").auto_shrink([false, false]).show(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 2.0;
                        for f in list {
                            let on = w.selected.as_ref() == Some(&f.key);
                            let r = theme::row(ui, on, if f.sub.is_empty() { 28.0 } else { 42.0 }, |ui| {
                                ui.vertical(|ui| {
                                    ui.spacing_mut().item_spacing.y = 0.0;
                                    ui.add(egui::Label::new(&f.title).truncate());
                                    if !f.sub.is_empty() {
                                        ui.add(egui::Label::new(theme::small(&f.sub)).truncate());
                                    }
                                });
                            });
                            if r.on_hover_text(&f.title).clicked() {
                                open = Some(f.key.clone());
                            }
                        }
                    });
                }
            }
        } else {
            ui.horizontal_wrapped(|ui| {
                theme::segmented(ui, &mut w.list, &[(List::Sections, tr("Розділи")), (List::Marks, tr("Закладки")), (List::Recent, tr("Нещодавні"))]);
            });
            ui.add_space(4.0);
            let list = w.list;
            egui::ScrollArea::vertical().id_salt(("wiki_side", list as u8)).auto_shrink([false, false]).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                if list == List::Sections {
                    for (i, (icon, head, pages)) in SECTIONS.iter().enumerate() {
                        let title = RichText::new(theme::with_icon(icon, tr(head))).size(14.5).family(theme::semibold()).color(theme::TEXT);
                        egui::CollapsingHeader::new(title).id_salt(i).default_open(i == 0).show(ui, |ui| {
                            let traders = RU_QUESTS.iter().filter(|_| russian && *icon == theme::I_QUESTS).map(|p| (*p, format!("ru!{p}")));
                            let pages = pages.iter().map(|(name, page)| (tr(name), if page.starts_with("en!") { page.to_string() } else { format!("en:{page}") }));
                            for (name, key) in pages.chain(traders) {
                                let r = theme::row(ui, w.selected.as_ref() == Some(&key), 27.0, |ui| {
                                    ui.add(egui::Label::new(name).truncate());
                                });
                                if r.clicked() {
                                    open = Some(key);
                                }
                            }
                        });
                    }
                    return;
                }
                let marks = list == List::Marks;
                let items = if marks { w.saved.marks.clone() } else { w.saved.recent.clone() };
                if items.is_empty() {
                    let hint = if marks { tr("Натисніть зірочку біля назви статті — і вона буде тут.") } else { tr("Тут будуть відкриті статті. Вони зберігаються й читаються без інтернету.") };
                    ui.add(egui::Label::new(theme::muted(hint)).wrap());
                }
                for m in items {
                    let r = theme::row(ui, w.selected.as_ref() == Some(&m.key), 28.0, |ui| {
                        ui.add(egui::Label::new(&m.title).truncate());
                    });
                    if r.on_hover_text(&m.title).clicked() {
                        open = Some(m.key);
                    }
                }
            });
        }
        if let Some(key) = open {
            self.wiki_open(key, String::new());
        }
    }

    fn wiki_article(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        let Some(key) = self.wiki.selected.clone() else {
            theme::empty(ui, theme::I_GLOBE, tr("Escape from Tarkov Wiki"), tr("Оберіть розділ ліворуч або знайдіть статтю: предмет, квест, боса, локацію."));
            return;
        };
        // Ліворуч щойно обрали іншу статтю — стара вже не показується.
        let article = self.wiki.article.clone().filter(|_| self.wiki.asked.as_ref() == Some(&key));
        let Some(a) = article else {
            match self.wiki.error.clone().filter(|_| self.wiki.asked.as_ref() == Some(&key)) {
                Some(e) => {
                    let (head, hint) = if e == wiki::MISSING {
                        (tr("Такої статті у вікі немає"), tr("Спробуйте знайти її пошуком ліворуч."))
                    } else {
                        (tr("Не вдалося завантажити статтю"), tr("Перевірте інтернет. Відкриті раніше статті читаються і без нього."))
                    };
                    theme::empty(ui, theme::I_WARN, head, hint);
                    ui.vertical_centered(|ui| {
                        ui.add_space(8.0);
                        if e != wiki::MISSING && ui.button(theme::with_icon(theme::I_REFRESH, tr("Спробувати ще раз"))).clicked() {
                            self.wiki_load(&ctx, key, false);
                        }
                    });
                }
                None => {
                    ui.vertical_centered(|ui| {
                        ui.add_space((ui.available_height() * 0.35).min(200.0));
                        ui.spinner();
                        ui.label(theme::muted(tr("Завантаження…")));
                    });
                }
            }
            return;
        };

        let mut go: Option<Jump> = None;
        ui.horizontal(|ui| {
            if theme::icon_button(ui, theme::I_COLLAPSE, tr("Назад (Alt+←)")).clicked() {
                self.history.go(false);
            }
            ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                if theme::icon_button(ui, theme::I_LINK, tr("Відкрити у браузері")).clicked() {
                    let _ = open::that(a.url());
                }
                if self.wiki.loading {
                    ui.add_sized([28.0, 20.0], egui::Spinner::new().size(16.0));
                } else if theme::icon_button(ui, theme::I_REFRESH, tr("Оновити статтю")).clicked() {
                    self.wiki_load(&ctx, key.clone(), true);
                }
                let mark = Mark { key: a.key(), title: a.title.clone() };
                let on = self.wiki.saved.marked(&mark.key);
                let star = RichText::new(theme::I_STAR).size(15.0).color(if on { GOLD } else { theme::MUTED });
                let hint = if on { tr("Прибрати із закладок") } else { tr("Додати в закладки") };
                if ui.add(egui::Button::new(star).fill(Color32::TRANSPARENT).min_size(Vec2::splat(28.0))).on_hover_text(hint).clicked() {
                    self.wiki.saved.toggle(mark);
                    self.wiki.saved.save();
                }
                if !a.other.is_empty() {
                    let mut lang = a.lang.clone();
                    if theme::segmented(ui, &mut lang, &[("ru".to_string(), "RU"), ("en".to_string(), "EN")]) {
                        self.wiki.selected = Some(format!("{lang}!{}", a.other));
                    }
                }
                ui.menu_button(tr("Зміст"), |ui| {
                    egui::ScrollArea::vertical().max_height(420.0).show(ui, |ui| {
                        ui.set_min_width(220.0);
                        for b in &a.blocks {
                            if let Block::Heading(level, text, id) = b {
                                let pad = "    ".repeat(level.saturating_sub(2) as usize);
                                if ui.button(format!("{pad}{text}")).clicked() {
                                    self.wiki.anchor = Some(id.clone());
                                    ui.close();
                                }
                            }
                        }
                    });
                });
                ui.with_layout(egui::Layout::left_to_right(Align::Center), |ui| {
                    ui.add(egui::Label::new(theme::title(&a.title)).truncate()).on_hover_text(&a.title);
                });
            });
        });
        if !self.wiki.jumps.is_empty() {
            ui.horizontal_wrapped(|ui| {
                for (icon, label, to) in &self.wiki.jumps {
                    if ui.button(theme::with_icon(icon, label)).clicked() {
                        go = Some(to.clone());
                    }
                }
            });
        }
        if self.wiki.error.is_some() {
            let ago = fmt_ago(crate::store::now().saturating_sub(a.at));
            ui.label(theme::small(theme::with_icon(theme::I_CLOUD, &tf!("Немає зв'язку з вікі. Це збережена копія: {}", ago))));
        }
        ui.add_space(4.0);
        ui.separator();

        let mut v = View { images: &mut self.images, page: a.url(), sizes: &mut self.wiki.sizes, anchor: self.wiki.anchor.take(), act: None };
        let out = egui::ScrollArea::vertical().id_salt(("wiki", a.lang.as_str(), a.title.as_str())).auto_shrink([false, false]).show(ui, |ui| {
            v.blocks(ui, &a.blocks);
            ui.add_space(12.0);
            ui.label(theme::small(format!("{SOURCE} · {}", tr("іконки: tarkov.dev"))));
        });
        let act = v.act.take();
        // Клік повз — фокус на статті, щоб PageUp/PageDown гортали її.
        let page = out.inner_rect.height() * 0.9;
        if ui.memory(|m| m.focused().is_none()) {
            let d = ui.input(|i| i.num_presses(egui::Key::PageDown) as f32 - i.num_presses(egui::Key::PageUp) as f32);
            if d != 0.0 {
                let mut st = out.state;
                st.offset.y = (st.offset.y + d * page).clamp(0.0, (out.content_size.y - out.inner_rect.height()).max(0.0));
                st.store(&ctx, out.id);
                ctx.request_repaint();
            }
        }
        match act {
            Some(Act::Link(Link::Url(u))) => {
                let _ = open::that(u);
            }
            Some(Act::Link(Link::Anchor(x))) => {
                self.wiki.anchor = Some(x);
                ctx.request_repaint();
            }
            Some(Act::Link(l)) => {
                if let Some((mut next, anchor)) = wiki::key_of(&l) {
                    // Перемкнули на англійську — далі теж англійською.
                    if key.starts_with("en!") {
                        next = next.replacen("en:", "en!", 1);
                    }
                    self.wiki_open(next, anchor);
                }
            }
            Some(Act::Photos(photos, index)) => self.wiki.zoom = Some(Zoom { photos, index }),
            None => {}
        }
        match go {
            Some(Jump::To(Target::Station(_))) => self.tab = Tab::Hideout,
            Some(Jump::To(t)) => self.search_go(t),
            Some(Jump::Key(id)) => self.open_key(id),
            None => {}
        }
    }

    /// Фото на весь екран.
    fn wiki_zoom(&mut self, ctx: &egui::Context) {
        let Some(mut z) = self.wiki.zoom.take() else { return };
        let n = z.photos.len();
        let mut step = ctx.input(|i| if i.key_pressed(egui::Key::ArrowLeft) { n - 1 } else { i.key_pressed(egui::Key::ArrowRight) as usize });
        let screen = ctx.content_rect().size();
        let mut close = false;
        let frame = egui::Frame::new().fill(theme::PANEL).stroke(egui::Stroke::new(1.0, theme::BORDER)).corner_radius(theme::R).inner_margin(egui::Margin::same(14));
        let out = egui::Modal::new(egui::Id::new("wiki_photo")).frame(frame).show(ctx, |ui| {
            let most = Vec2::new((screen.x - 90.0).max(300.0), (screen.y - 150.0).max(160.0));
            let (url, caption) = &z.photos[z.index];
            let tex = texture(&mut self.images, url, 1600);
            // Дрібні картинки не розтягуємо понад удвічі, а вікно — за розміром картинки.
            let size = tex.as_ref().map_or(Vec2::new(480.0, 320.0), |t| {
                let s = t.size_vec2();
                s * (most.x / s.x).min(most.y / s.y).min(2.0)
            });
            let (rect, resp) = ui.allocate_exact_size(size.max(Vec2::new(360.0, 160.0)).min(most), Sense::click());
            ui.set_max_width(rect.width());
            match tex {
                Some(tex) => {
                    ui.painter().image(tex.id(), egui::Rect::from_center_size(rect.center(), size), FULL, Color32::WHITE);
                }
                None => {
                    ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, tr("Завантаження…"), egui::FontId::proportional(16.0), theme::MUTED);
                }
            }
            if resp.clicked() {
                if n > 1 { step = 1 } else { close = true }
            }
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                if n > 1 {
                    if theme::icon_button(ui, theme::I_COLLAPSE, tr("Попереднє (←)")).clicked() {
                        step = n - 1;
                    }
                    ui.label(RichText::new(format!("{} / {n}", z.index + 1)).color(GOLD));
                    if theme::icon_button(ui, theme::I_CHEVRON, tr("Наступне (→)")).clicked() {
                        step = 1;
                    }
                }
                ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                    close |= theme::icon_button(ui, theme::I_CLOSE, tr("Закрити")).clicked();
                    ui.label(theme::small(if url.starts_with("file:") { SOURCE } else { "tarkov.dev" }));
                    ui.with_layout(egui::Layout::left_to_right(Align::Center), |ui| ui.add(egui::Label::new(caption).truncate()));
                });
            });
        });
        z.index = (z.index + step) % n;
        if !close && !out.should_close() {
            self.wiki.zoom = Some(z);
        }
    }
}

// ---------------------------------------------------------------- Малювання статті

const FULL: egui::Rect = egui::Rect { min: egui::Pos2::ZERO, max: egui::pos2(1.0, 1.0) };
const SIZE: f32 = 14.5;
const PAD: Vec2 = Vec2::new(7.0, 4.0);

enum Act {
    Link(Link),
    Photos(Vec<(String, String)>, usize),
}

/// Виміряні розміри: невидиме не малюємо, лише лишаємо під нього місце. Ключ — адреса блоку
/// в статті (вона незмінна, поки статтю відкрито).
#[derive(Default)]
struct Sizes {
    /// Блок → (ширина, масштаб, висота).
    blocks: HashMap<usize, (f32, f32, f32)>,
    /// Таблиця → (ширина, масштаб, висоти рядків).
    tables: HashMap<usize, (f32, f32, Vec<f32>)>,
    /// Вибрана вкладка в блоках з вкладками.
    tabs: HashMap<usize, usize>,
}

struct View<'a> {
    images: &'a mut ImageCache,
    /// Адреса статті: для фото, що відкриваються у браузері.
    page: String,
    sizes: &'a mut Sizes,
    anchor: Option<String>,
    act: Option<Act>,
}

fn plain(l: &Line) -> String {
    l.iter().map(|i| if let Inline::Text(t, _) = i { t.as_str() } else { " " }).collect::<String>().trim().to_string()
}

fn rich(t: &str, s: &Style) -> RichText {
    let mut r = RichText::new(t).size(if s.small { SIZE - 3.0 } else { SIZE });
    if s.bold {
        r = r.family(theme::semibold());
    }
    if s.italic {
        r = r.italics();
    }
    if s.strike {
        r = r.strikethrough();
    }
    match (s.color, s.bold) {
        (Some([a, b, c]), _) => r.color(Color32::from_rgb(a, b, c)),
        (None, true) => r.color(theme::TEXT),
        _ => r,
    }
}

fn link_hint(l: &Link) -> String {
    match l {
        Link::Page(_, t, _) => t.clone(),
        Link::Anchor(a) => a.replace('_', " "),
        Link::Url(u) => u.clone(),
    }
}

impl View<'_> {
    fn blocks(&mut self, ui: &mut egui::Ui, list: &[Block]) {
        ui.spacing_mut().item_spacing.y = 7.0;
        // Висота рядка — за текстом, а не за кнопками.
        ui.spacing_mut().interact_size.y = 18.0;
        let (width, scale) = (ui.available_width(), ui.ctx().pixels_per_point());
        for (i, b) in list.iter().enumerate() {
            let id = std::ptr::from_ref(b) as usize;
            let top = ui.cursor().min;
            let known = self.sizes.blocks.get(&id).filter(|s| s.0 == width && s.1 == scale).map(|s| s.2);
            if let Block::Heading(_, _, h) = b
                && self.anchor.as_ref() == Some(h)
            {
                self.anchor = None;
                ui.scroll_to_rect(egui::Rect::from_min_size(top, Vec2::new(10.0, 20.0)), Some(Align::TOP));
            }
            match known {
                Some(h) if !ui.is_rect_visible(egui::Rect::from_min_size(top, Vec2::new(width, h))) => {
                    ui.allocate_space(Vec2::new(width, h));
                }
                _ => {
                    let h = ui.push_id(i, |ui| self.block(ui, b)).response.rect.height();
                    self.sizes.blocks.insert(id, (width, scale, h));
                }
            }
        }
    }

    fn block(&mut self, ui: &mut egui::Ui, b: &Block) {
        match b {
            Block::Heading(level, text, _) => {
                ui.add_space(if *level <= 2 { 12.0 } else { 6.0 });
                if *level <= 2 {
                    ui.add(egui::Label::new(theme::title(text).size(19.0).color(GOLD)).wrap());
                    let r = ui.available_rect_before_wrap();
                    ui.painter().hline(r.x_range(), r.top() - 3.0, egui::Stroke::new(1.0, theme::BORDER));
                } else {
                    ui.add(egui::Label::new(theme::subtitle(text)).wrap());
                }
            }
            Block::Para(l) => self.line(ui, l),
            Block::Item(depth, mark, l) => {
                ui.horizontal_top(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    ui.add_space(6.0 + 16.0 * f32::from(*depth));
                    if !mark.is_empty() {
                        ui.label(RichText::new(mark).size(SIZE).color(GOLD));
                    }
                    ui.vertical(|ui| self.line(ui, l));
                });
            }
            Block::Table(t) => self.table(ui, t),
            Block::Gallery(items) => {
                let have: Vec<&(Img, Line)> = items.iter().filter(|x| !x.0.src.is_empty()).collect();
                let photos: Vec<(String, String)> = have.iter().map(|(i, c)| (i.src.clone(), plain(c))).collect();
                if !have.is_empty() {
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = Vec2::new(8.0, 8.0);
                        for (n, (img, cap)) in have.iter().enumerate() {
                            ui.allocate_ui_with_layout(Vec2::new(170.0, 96.0), egui::Layout::top_down(Align::Min), |ui| {
                                ui.set_width(170.0);
                                ui.spacing_mut().item_spacing.y = 2.0;
                                let (rect, r) = ui.allocate_exact_size(Vec2::new(170.0, 96.0), Sense::click());
                                self.paint(ui, rect, &img.src);
                                if r.hovered() {
                                    ui.painter().rect_stroke(rect, theme::R, egui::Stroke::new(1.0, GOLD), egui::StrokeKind::Inside);
                                }
                                if r.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                                    self.act = Some(Act::Photos(photos.clone(), n));
                                }
                                if !cap.is_empty() {
                                    self.line(ui, cap);
                                }
                            });
                        }
                    });
                }
                // Решта — кнопками: підпис каже, що на фото, саме воно відкриється у браузері.
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = Vec2::splat(5.0);
                    for (n, (img, cap)) in items.iter().enumerate().filter(|x| x.1.0.src.is_empty()) {
                        let text = match plain(cap) {
                            c if c.is_empty() => tf!("Фото {}", n + 1),
                            c if c.chars().count() > 60 => c.chars().take(58).collect::<String>() + "…",
                            c => c,
                        };
                        let b = egui::Button::new(RichText::new(theme::with_icon(theme::I_PHOTO, &text)).size(13.0));
                        if ui.add(b).on_hover_text(self.photo_hint(img)).clicked() {
                            self.act = Some(Act::Link(Link::Url(self.photo_url(img))));
                        }
                    }
                });
            }            Block::Tabs(tabs) => {
                let id = std::ptr::from_ref(b) as usize;
                let mut on = self.sizes.tabs.get(&id).copied().unwrap_or(0).min(tabs.len() - 1);
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = Vec2::splat(4.0);
                    for (i, (name, _)) in tabs.iter().enumerate() {
                        let text = RichText::new(name).size(13.5).color(if i == on { theme::SELECT_TEXT } else { theme::MUTED });
                        let fill = if i == on { theme::SELECT } else { theme::CARD_HI };
                        if ui.add(egui::Button::new(text).fill(fill)).clicked() && i != on {
                            on = i;
                            self.sizes.tabs.insert(id, i);
                            // Висота вмісту змінилась.
                            self.sizes.tables.clear();
                        }
                    }
                });
                ui.push_id(on, |ui| self.blocks(ui, &tabs[on].1));
            }
            Block::Fold(title, body) => {
                let head = RichText::new(if title.is_empty() { tr("Дивіться також") } else { title }).family(theme::semibold());
                egui::CollapsingHeader::new(head).show(ui, |ui| self.blocks(ui, body));
            }
            Block::Info(title, img, rows) => self.info(ui, title, img.as_ref(), rows),
        }
    }

    fn info(&mut self, ui: &mut egui::Ui, title: &str, img: Option<&Img>, rows: &[InfoRow]) {
        ui.set_max_width(ui.available_width().min(760.0));
        theme::card(ui, |ui| {
            if !title.is_empty() {
                ui.label(theme::subtitle(title).color(GOLD));
            }
            let wide = ui.available_width() > 480.0;
            let body = |v: &mut Self, ui: &mut egui::Ui| {
                ui.spacing_mut().item_spacing.y = 5.0;
                for (i, r) in rows.iter().enumerate() {
                    match r {
                        InfoRow::Head(t) => {
                            ui.add_space(3.0);
                            ui.label(RichText::new(t).size(13.0).family(theme::semibold()).color(GOLD));
                        }
                        InfoRow::Pair(l, b) => {
                            ui.push_id(i, |ui| {
                                ui.horizontal_top(|ui| {
                                    let w = (ui.available_width() * 0.4).min(170.0);
                                    if !l.is_empty() {
                                        ui.allocate_ui_with_layout(Vec2::new(w, 10.0), egui::Layout::top_down(Align::Min), |ui| {
                                            ui.set_width(w);
                                            ui.add(egui::Label::new(theme::muted(plain(l)).size(13.5)).wrap());
                                        });
                                    }
                                    ui.vertical(|ui| v.blocks(ui, b));
                                });
                            });
                        }
                    }
                }
            };
            match img {
                Some(i) if i.src.is_empty() => {
                    body(self, ui);
                    self.image(ui, i, 100.0);
                }
                Some(i) if wide => {
                    ui.horizontal_top(|ui| {
                        self.image(ui, i, 260.0);
                        ui.add_space(8.0);
                        ui.vertical(|ui| body(self, ui));
                    });
                }
                _ => {
                    if let Some(i) = img {
                        self.image(ui, i, ui.available_width());
                    }
                    body(self, ui);
                }
            }
        });
    }

    fn line(&mut self, ui: &mut egui::Ui, l: &Line) {
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(0.0, 2.0);
            let width = ui.max_rect().width();
            // Дрібний значок, якого немає, поруч із підписом не потрібен.
            let text = l.iter().any(|i| matches!(i, Inline::Text(t, _) if !t.trim().is_empty()));
            for i in l {
                match i {
                    Inline::Img(i) if text && i.src.is_empty() && i.w < 100.0 => {}
                    Inline::Break => ui.end_row(),
                    Inline::Img(i) => self.image(ui, i, width),
                    Inline::Text(t, s) => match &s.link {
                        Some(to) => {
                            let text = rich(t, s);
                            let r = ui.add(egui::Link::new(if s.color.is_none() { text.color(theme::BLUE) } else { text }));
                            if r.on_hover_text(link_hint(to)).clicked() {
                                self.act = Some(Act::Link(to.clone()));
                            }
                        }
                        None => {
                            ui.add(egui::Label::new(rich(t, s)).wrap());
                        }
                    },
                }
            }
        });
    }

    /// Картинка в тексті. Якої в застосунку немає, ту замінює значок: клік відкриває її у браузері.
    fn image(&mut self, ui: &mut egui::Ui, i: &Img, most: f32) {
        if i.src.is_empty() {
            // Значок-посилання: назва статті зрозуміліша за порожню картинку.
            if let Some(l) = &i.link {
                if ui.add(egui::Link::new(RichText::new(link_hint(l) + "  ").size(13.0).color(theme::BLUE))).clicked() {
                    self.act = Some(Act::Link(l.clone()));
                }
                return;
            }
            let text = RichText::new(if i.w >= 100.0 { theme::with_icon(theme::I_PHOTO, tr("Фото")) } else { theme::I_PHOTO.to_string() });
            let r = ui.add(egui::Label::new(text.size(13.0).color(theme::MUTED)).selectable(false).sense(Sense::click())).on_hover_cursor(egui::CursorIcon::PointingHand);
            if r.on_hover_text(self.photo_hint(i)).clicked() {
                self.act = Some(Act::Link(Link::Url(self.photo_url(i))));
            }
            return;
        }
        // Трохи вужче за клітинку, інакше картинка переноситься на новий рядок.
        let size = Vec2::new(i.w, i.h) * ((most - 1.0) / i.w).min(1.0);
        let (rect, r) = ui.allocate_exact_size(size, Sense::click());
        self.paint(ui, rect, &i.src);
        let r = r.on_hover_cursor(egui::CursorIcon::PointingHand);
        if let Some(l) = &i.link {
            if r.on_hover_text(link_hint(l)).clicked() {
                self.act = Some(Act::Link(l.clone()));
            }
        } else if r.clicked() {
            self.act = Some(Act::Photos(vec![(i.src.clone(), String::new())], 0));
        }
    }

    fn photo_url(&self, i: &Img) -> String {
        format!("{}?file={}", self.page, crate::photos::encode(&i.name.replace(' ', "_")))
    }

    fn photo_hint(&self, i: &Img) -> String {
        tf!("{}. Фото вікі віддає лише браузеру: клік — відкрити там", i.name)
    }

    /// Картинка всередині прямокутника; поки вантажиться — сіре місце.
    fn paint(&mut self, ui: &egui::Ui, rect: egui::Rect, src: &str) {
        if !ui.is_rect_visible(rect) {
            return;
        }
        match texture(self.images, src, 480) {
            Some(t) => {
                let s = t.size_vec2();
                let k = (rect.width() / s.x).min(rect.height() / s.y);
                ui.painter().image(t.id(), egui::Rect::from_center_size(rect.center(), s * k), FULL, Color32::WHITE);
            }
            None => {
                ui.painter().rect_filled(rect, theme::R, theme::CARD_HI);
            }
        }
    }
    fn table(&mut self, ui: &mut egui::Ui, t: &Table) {
        let avail = ui.available_width() - 2.0;
        let widths = widths(&t.cols, avail);
        let total: f32 = widths.iter().sum();
        if total > avail + 1.0 {
            egui::ScrollArea::horizontal().id_salt("table").auto_shrink([false, true]).show(ui, |ui| self.cells(ui, t, &widths, total));
        } else {
            self.cells(ui, t, &widths, total);
        }
    }

    fn cells(&mut self, ui: &mut egui::Ui, t: &Table, widths: &[f32], total: f32) {
        let (id, scale) = (std::ptr::from_ref(t) as usize, ui.ctx().pixels_per_point());
        let origin = ui.cursor().min;
        let xs: Vec<f32> = std::iter::once(0.0)
            .chain(widths.iter().scan(0.0, |x, w| {
                *x += w;
                Some(*x)
            }))
            .collect();
        let known = self.sizes.tables.get(&id).filter(|s| s.0 == total && s.1 == scale).map(|s| s.2.clone());
        let mut ys = vec![0.0f32; t.rows + 1];
        if let Some(h) = &known {
            for (r, h) in h.iter().enumerate() {
                ys[r + 1] = ys[r] + h;
            }
        }
        let rect_of = |c: &Cell, ys: &[f32]| egui::Rect::from_min_max(origin + Vec2::new(xs[c.col], ys[c.row]), origin + Vec2::new(xs[c.col + c.cols], ys[c.row + c.rows]));
        let back = ui.painter().add(egui::Shape::Noop);
        let mut need: Vec<(usize, f32)> = Vec::new();
        let mut stale = false;
        let mut row = 0;
        // Висота рядка — найвища клітинка; клітинка на кілька рядків розтягує останній з них.
        let close = |upto: usize, ys: &mut Vec<f32>, need: &[(usize, f32)]| {
            for r in upto.saturating_sub(1)..upto {
                let low = need.iter().filter(|n| n.0 == r + 1).map(|n| n.1).fold(ys[r] + 20.0, f32::max);
                ys[r + 1] = low;
            }
        };
        for (n, c) in t.cells.iter().enumerate() {
            if known.is_none() {
                while row < c.row {
                    row += 1;
                    close(row, &mut ys, &need);
                }
            } else if !ui.is_rect_visible(rect_of(c, &ys)) {
                continue;
            }
            let min = origin + Vec2::new(xs[c.col], ys[c.row]) + PAD;
            let w = xs[c.col + c.cols] - xs[c.col] - PAD.x * 2.0;
            let mut cell = ui.new_child(egui::UiBuilder::new().id_salt(n).max_rect(egui::Rect::from_min_size(min, Vec2::new(w, 10_000.0))).layout(egui::Layout::top_down(Align::Min)));
            self.blocks(&mut cell, &c.body);
            let bottom = ys[c.row] + cell.min_rect().height() + PAD.y * 2.0;
            if known.is_none() {
                need.push((c.row + c.rows, bottom));
            } else if bottom > ys[c.row + c.rows] + 0.5 {
                stale = true;
            }
        }
        if known.is_none() {
            while row < t.rows {
                row += 1;
                close(row, &mut ys, &need);
            }
            let h = ys.windows(2).map(|y| y[1] - y[0]).collect();
            self.sizes.tables.insert(id, (total, scale, h));
        } else if stale {
            self.sizes.tables.remove(&id);
            ui.ctx().request_repaint();
        }
        // Тло заголовків — під текстом, межі — поверх.
        let line = egui::Stroke::new(1.0, theme::GRID);
        let mut heads = Vec::new();
        for c in &t.cells {
            let r = rect_of(c, &ys);
            if ui.is_rect_visible(r) {
                if c.head {
                    heads.push(egui::Shape::rect_filled(r, 0.0, theme::CARD_HI));
                }
                ui.painter().rect_stroke(r, 0.0, line, egui::StrokeKind::Middle);
            }
        }
        ui.painter().set(back, egui::Shape::Vec(heads));
        ui.allocate_rect(egui::Rect::from_min_size(origin, Vec2::new(total, ys[t.rows])), Sense::hover());
    }
}

/// Текстура: з мережі або збережене фото з диска (`file:…`).
fn texture(images: &mut ImageCache, src: &str, max: u32) -> Option<egui::TextureHandle> {
    match src.strip_prefix("file:") {
        Some(p) => images.get_file(std::path::Path::new(p), max),
        None => images.get(src),
    }
}

/// Назва без розділових знаків і регістру: лапки й тире на вікі та в грі різні.
fn slim(s: &str) -> String {
    crate::i18n::fold(s).chars().filter(|c| c.is_alphanumeric()).collect()
}

/// Велика картинка предмета замість іконки.
fn large(icon: &str) -> String {
    icon.replace("-icon.webp", "-512.webp")
}

/// Ширини стовпців: бажані, якщо вміщаються; інакше стискаємо, але не вужче за найменші.
fn widths(cols: &[(f32, f32)], avail: f32) -> Vec<f32> {
    let (min, max) = cols.iter().fold((0.0, 0.0), |a, c| (a.0 + c.0, a.1 + c.1));
    if max <= avail {
        return cols.iter().map(|c| c.1).collect();
    }
    let k = if max > min { ((avail - min) / (max - min)).clamp(0.0, 1.0) } else { 0.0 };
    cols.iter().map(|c| c.0 + (c.1 - c.0) * k).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn columns_fit() {
        let c = [(50.0, 100.0), (50.0, 300.0)];
        assert_eq!(widths(&c, 500.0), [100.0, 300.0]);
        assert_eq!(widths(&c, 250.0).iter().sum::<f32>(), 250.0);
        assert_eq!(widths(&c, 80.0), [50.0, 50.0]);
    }

    #[test]
    fn sections_are_translated() {
        crate::i18n::set(crate::i18n::Lang::from_code("en"));
        let bad: Vec<&str> = SECTIONS.iter().flat_map(|s| std::iter::once(s.1).chain(s.2.iter().map(|p| p.0))).filter(|k| tr(k) == *k).collect();
        crate::i18n::set(crate::i18n::Lang::from_code("uk"));
        assert!(bad.is_empty(), "без перекладу: {bad:?}");
    }
}
