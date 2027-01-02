//! Інтерфейс помічника: вкладки «Ціни», «Квести», «Схованка», «Мапи», «Загін».

mod backups;
mod check;
mod circle;
mod collect;
mod crafts;
mod kappa;
mod profile;
mod all_keys;
mod doors;
mod keys;
mod livemap;
mod quest_tree;
mod raid;
mod squad;
mod stats;
pub(crate) mod theme;
mod ammo;
mod bosses;
mod history;
mod intro;
mod settings;
mod storyline;
mod armor;
mod overlay;
mod search;
pub(crate) mod session;
mod hideout;
mod photo_view;
mod steps;
mod trade;
mod traders;
mod update;
mod wiki;
mod wipe;

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::mpsc::{Receiver, Sender, channel};

use eframe::egui::{self, Color32, RichText};
use serde::Serialize;
use serde::de::DeserializeOwned;

use crate::api::{self, GoonReport, Item, Kind, MapInfo, Station, Task};
use crate::i18n::{self, Lang, fold, tr};
use crate::quests::{self, State};
use crate::store::{self, Cached, Progress};

const GREEN: Color32 = theme::GREEN;
const RED: Color32 = theme::RED;
const GOLD: Color32 = theme::ACCENT;

#[derive(Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
enum Tab {
    Prices,
    Trade,
    Ammo,
    Bosses,
    Settings,
    Story,
    Wiki,
    Armor,
    Quests,
    Raid,
    /// `Collect` — колишня вкладка «Збір», може бути в збереженому стані вікна.
    #[serde(alias = "Collect")]
    Hideout,
    Maps,
    Squad,
    Stats,
    Crafts,
    Keys,
    Profile,
}

#[derive(Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
enum QuestView {
    Details,
    Tree,
    Kappa,
    /// Звірка зданих раніше квестів з грою.
    Check,
    /// Збирач фото місць.
    Photos,
    /// Рівні довіри й репутація торговців.
    Trust,
}

#[derive(Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
enum ItemSort {
    Name,
    Flea,
    Trader,
    PerSlot,
}

impl ItemSort {
    fn label(self) -> &'static str {
        match self {
            ItemSort::Name => tr("за назвою"),
            ItemSort::Flea => tr("ціна на барахолці"),
            ItemSort::Trader => tr("ціна у торговця"),
            ItemSort::PerSlot => tr("₽ за слот"),
        }
    }
}

// ---------------------------------------------------------------- дані

struct Dataset<T> {
    data: Vec<T>,
    fetched_at: Option<u64>,
    loading: bool,
    error: Option<String>,
}

impl<T: DeserializeOwned> Dataset<T> {
    fn from_cache(kind: Kind, tag: &str) -> Self {
        let cached: Option<Cached<Vec<T>>> = store::load_json(&store::cache_name(kind.key(), tag));
        match cached {
            Some(c) => Self {
                data: c.data,
                fetched_at: Some(c.fetched_at),
                loading: false,
                error: None,
            },
            None => Self {
                data: Vec::new(),
                fetched_at: None,
                loading: false,
                error: None,
            },
        }
    }

    fn apply(&mut self, result: Result<Cached<Vec<T>>, String>) {
        self.loading = false;
        match result {
            Ok(c) => {
                self.data = c.data;
                self.fetched_at = Some(c.fetched_at);
                self.error = None;
            }
            Err(e) => self.error = Some(e),
        }
    }
}

type Res<T> = Result<Cached<Vec<T>>, String>;

enum Payload {
    Items(Res<Item>),
    Tasks(Res<Task>),
    Hideout(Res<Station>),
    Maps(Res<MapInfo>),
    Goons(Res<GoonReport>),
    Traders(Res<api::Trader>),
    Bosses(Res<api::Boss>),
    Crafts(Res<api::Craft>),
    Barters(Res<api::Barter>),
    /// Назви навичок і досягнень: (мова, дані).
    ProfileNames(String, crate::profile::Names),
    /// Найновіші квести з вікі.
    WikiQuests(Vec<crate::wiki_quests::Page>),
    Story(Result<crate::store::Cached<Vec<crate::story::Chapter>>, String>),
    Tracker(squad::TrackerMsg),
    Log(crate::gamelog::LogUpdate),
    /// Уся історія квестів з логів — для скидання після вайпу.
    WipeLog(crate::gamelog::LogUpdate),
    MapMeta(Result<Vec<crate::mapview::MapMeta>, String>),
    /// Назви іншою мовою для пошуку: (що, мова, результат).
    Names(Kind, &'static str, Result<Vec<api::NameRow>, String>),
    Update(update::UpdateMsg),
    /// Історія цін з диска: (режим, дані).
    History(String, crate::market::History),
    /// Список фото з вікі.
    Photos(crate::photos::Pages),
    /// Перечитані логи рейдів (`None` — папку гри не знайдено).
    Raids(Option<crate::raidlog::RaidLog>),
}

struct Msg {
    tag: String,
    payload: Payload,
}

fn spawn_fetch<T>(
    tx: &Sender<Msg>,
    ctx: &egui::Context,
    kind: Kind,
    lang: &str,
    mode: &str,
    wrap: fn(Res<T>) -> Payload,
) where
    T: DeserializeOwned + Serialize + Send + 'static,
{
    let tx = tx.clone();
    let ctx = ctx.clone();
    let (lang, mode) = (lang.to_string(), mode.to_string());
    let tag = format!("{lang}_{mode}");
    std::thread::spawn(move || {
        let result = api::fetch::<Vec<T>>(kind, &lang, &mode).map(|data| {
            let cached = Cached {
                fetched_at: store::now(),
                data,
            };
            store::save_json(&store::cache_name(kind.key(), &tag), &cached);
            cached
        });
        let _ = tx.send(Msg {
            tag,
            payload: wrap(result),
        });
        ctx.request_repaint();
    });
}

// ---------------------------------------------------------------- застосунок

pub struct App {
    tab: Tab,
    progress: Progress,
    tx: Sender<Msg>,
    rx: Receiver<Msg>,

    items: Dataset<Item>,
    tasks: Dataset<Task>,
    stations: Dataset<Station>,
    maps: Dataset<MapInfo>,

    // Ціни
    item_query: String,
    item_sort: ItemSort,
    selected_item: Option<String>,

    // Квести
    task_query: String,
    task_trader: String,
    task_map: String,
    kappa_only: bool,
    selected_task: Option<String>,
    /// Прокрутити список до вибраного квесту.
    reveal_task: bool,
    quest_view: QuestView,
    tree: quest_tree::TreeState,

    // Схованка
    selected_station: Option<String>,

    // Мапи
    selected_map: Option<String>,

    // Загін (TarkovTracker)
    tt: squad::TrackerState,

    goons: Dataset<GoonReport>,
    /// Коли востаннє просили звіти про Goons (час egui).
    goons_asked: f64,
    traders: Dataset<api::Trader>,
    bosses: Dataset<api::Boss>,
    crafts: Dataset<api::Craft>,
    barters: Dataset<api::Barter>,
    craft_view: crafts::CraftState,
    circle: circle::CircleState,
    profile: profile::ProfileState,
    wiki_quests: Vec<crate::wiki_quests::Page>,
    key_view: keys::KeyState,
    check: check::CheckState,
    check_auto: bool,
    ammo: ammo::AmmoState,
    boss_view: bosses::BossState,
    /// Історія переходів для кнопок «назад/вперед».
    history: history::History,
    story: storyline::StoryState,
    armor: armor::ArmorState,
    search: search::SearchState,
    overlay: overlay::OverlayState,
    raids: crate::raidlog::RaidLog,
    stats: stats::StatsState,
    /// Коли востаннє просили свіжі дані торговців (щоб після оновлення асортименту взяти новий час).
    traders_asked: f64,
    /// Що бачили востаннє, коли виводили виконані квести з наступних (режим, квестів, виконано, активних).
    implied_sig: (String, usize, usize, usize, usize),
    /// Значок у треї (поки він живе, його видно).
    tray: Option<crate::tray::Tray>,
    start_hidden: bool,
    session: session::SessionState,
    intro: intro::Intro,
    backups: backups::BackupState,
    /// Відкрите вікно «Почати спочатку».
    wipe: Option<wipe::WipeState>,
    /// Прогрес до скидання (режим, усе як було).
    wipe_undo: Option<(String, Box<Progress>)>,
    settings: settings::SettingsState,
    images: crate::images::ImageCache,
    photos: crate::photos::Index,
    photo_view: Option<photo_view::PhotoView>,
    gather: photo_view::Gather,
    photo_args_done: bool,
    live: livemap::LiveMapState,
    log: raid::LogState,
    raid: raid::RaidState,
    hideout: hideout::HideoutState,
    upd: update::UpdateState,
    trade: trade::TradeState,
    wiki: wiki::WikiState,
    /// `--screenshot <файл>`: зберегти знімок вікна й закритися (для README).
    shot: Option<(String, bool)>,
    /// `--click "x,y;x,y"` разом із `--screenshot`: натиснути там перед знімком (для перевірки).
    /// Третє число — прокрутити коліщатком замість натискання.
    clicks: std::collections::VecDeque<(f64, egui::Event)>,

    /// Назви предметів і квестів другою мовою (id → рядок для пошуку).
    alt_items: HashMap<String, String>,
    alt_tasks: HashMap<String, String>,
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        theme::apply(&cc.egui_ctx);
        let progress = crate::backup::load();
        let (tx, rx) = channel();
        let tag = format!("{}_{}", progress.lang, api::api_mode(&progress.game_mode));
        let mut app = Self {
            tab: Tab::Prices,
            progress,
            tx,
            rx,
            items: Dataset::from_cache(Kind::Items, &tag),
            tasks: Dataset::from_cache(Kind::Tasks, &tag),
            stations: Dataset::from_cache(Kind::Hideout, &tag),
            maps: Dataset::from_cache(Kind::Maps, &tag),
            item_query: String::new(),
            item_sort: ItemSort::Flea,
            selected_item: None,
            task_query: String::new(),
            task_trader: String::new(),
            task_map: String::new(),
            kappa_only: false,
            selected_task: None,
            reveal_task: false,
            quest_view: QuestView::Details,
            tree: Default::default(),
            selected_station: None,
            selected_map: None,
            tt: squad::TrackerState::default(),
            goons: Dataset::from_cache(Kind::Goons, &tag),
            goons_asked: 0.0,
            traders: Dataset::from_cache(Kind::Traders, &tag),
            bosses: Dataset::from_cache(Kind::Bosses, &tag),
            crafts: Dataset::from_cache(Kind::Crafts, &tag),
            barters: Dataset::from_cache(Kind::Barters, &tag),
            craft_view: Default::default(),
            circle: Default::default(),
            profile: Default::default(),
            wiki_quests: crate::wiki_quests::cached(),
            key_view: Default::default(),
            check: Default::default(),
            check_auto: false,
            ammo: Default::default(),
            boss_view: Default::default(),
            history: Default::default(),
            story: storyline::StoryState::from_cache(),
            armor: Default::default(),
            search: Default::default(),
            overlay: Default::default(),
            raids: crate::raidlog::RaidLog::load(),
            stats: Default::default(),
            traders_asked: 0.0,
            implied_sig: Default::default(),
            tray: crate::tray::init(cc),
            start_hidden: false,
            session: Default::default(),
            intro: Default::default(),
            backups: Default::default(),
            wipe: None,
            wipe_undo: None,
            settings: Default::default(),
            images: Default::default(),
            photos: Default::default(),
            photo_view: None,
            gather: Default::default(),
            photo_args_done: false,
            live: Default::default(),
            log: Default::default(),
            raid: Default::default(),
            hideout: Default::default(),
            upd: Default::default(),
            trade: Default::default(),
            wiki: Default::default(),
            clicks: Default::default(),
            shot: None,
            alt_items: HashMap::new(),
            alt_tasks: HashMap::new(),
        };
        i18n::set(Lang::from_code(&app.progress.ui_lang));
        cc.egui_ctx.set_zoom_factor(app.progress.ui_zoom);
        app.session_restore();
        app.backups.notice = crate::backup::take_notice();
        app.backup_args();
        app.profile.names = crate::profile::cached_names(&app.progress.lang);
        app.wiki_merge();
        app.load_alt_names(&cc.egui_ctx);
        app.load_map_meta(&cc.egui_ctx, false);
        app.start_log_watcher(&cc.egui_ctx);
        app.refresh(&cc.egui_ctx);
        app.tracker_connect(&cc.egui_ctx);
        crate::updater::cleanup();
        app.update_check(&cc.egui_ctx, false);
        // Відкрити одразу потрібну вкладку: `--tab maps --map customs`.
        let args: Vec<String> = std::env::args().collect();
        let arg = |name: &str| {
            args.iter()
                .position(|a| a == name)
                .and_then(|i| args.get(i + 1).cloned())
        };
        if let Some(tab) = arg("--tab") {
            app.tab = match tab.as_str() {
                "quests" => Tab::Quests,
                "trade" => Tab::Trade,
                "ammo" => Tab::Ammo,
                "bosses" => Tab::Bosses,
                "settings" => Tab::Settings,
                "story" => Tab::Story,
                "wiki" => Tab::Wiki,
                "armor" => Tab::Armor,
                "raid" => Tab::Raid,
                "hideout" => Tab::Hideout,
                "maps" => Tab::Maps,
                "squad" => Tab::Squad,
                "stats" => Tab::Stats,
                "crafts" => Tab::Crafts,
                "keys" => Tab::Keys,
                "profile" => Tab::Profile,
                _ => Tab::Prices,
            };
        }
        if let Some(m) = arg("--map") {
            app.selected_map = Some(m);
        }
        // `--wiki "Customs"` — стаття, `--wiki-search "..."` — пошук (для перевірки).
        if let Some(t) = arg("--wiki") {
            let key = if t.get(2..3).is_some_and(|c| c == ":" || c == "!") { t } else { format!("en:{t}") };
            app.wiki_open(key, arg("--wiki-anchor").unwrap_or_default());
        }
        if let Some(q) = arg("--wiki-search") {
            app.wiki_search(&q);
        }
        if let Some(q) = arg("--quest-query") {
            app.task_query = q;
        }
        app.live.raid = args.iter().any(|a| a == "--raid-screen");
        if args.iter().any(|a| a == "--loot") {
            app.live.view.shown.insert(crate::mapview::LayerKind::Loot);
        }
        app.stats.day = arg("--stats-day");
        if let Some(f) = arg("--profile-file") {
            app.profile_import(std::path::Path::new(&f));
        }
        if args.iter().any(|a| a.starts_with("--circle")) {
            app.craft_view.kind = crafts::CraftKind::Circle;
            if args.iter().any(|a| a == "--circle-cheap") {
                app.circle.view = circle::View::Cheap;
            }
        }
        app.live.view.open_popup = arg("--quest-popup");
        app.live.view.open_exit = arg("--exit-popup");
        app.live.view.open_door = arg("--door-popup");
        app.live.view.open_floor = arg("--floor").and_then(|n| n.parse().ok());
        if args.iter().any(|a| a == "--wipe") {
            app.wipe_open(&cc.egui_ctx);
        }
        // Для перевірки: мова інтерфейсу на цей запуск і текст у пошуку цін.
        if let Some(l) = arg("--ui-lang") {
            i18n::set(Lang::from_code(&l));
            app.wiki_merge();
        }
        if let Some(q) = arg("--search") {
            app.item_query = q;
        }
        if let Some(q) = arg("--quest-search") {
            app.task_query = q;
        }
        // Для перевірки: одразу відкрити картку (`--item Salewa`, `--task "Debut"`, `--station Medstation`).
        fn find<'a>(q: &str, names: impl Iterator<Item = (&'a str, &'a str)>) -> Option<String> {
            let q = q.to_lowercase();
            let names: Vec<(&str, &str)> = names.collect();
            names
                .iter()
                .find(|(id, n)| *id == q || n.to_lowercase() == q)
                .or_else(|| names.iter().find(|(_, n)| n.to_lowercase().contains(&q)))
                .map(|(id, _)| id.to_string())
        }
        // Квести з вікі видно одразу, не чекаючи свіжих даних.
        app.wiki_merge();
        if let Some(q) = arg("--global-search") {
            app.search_preset(&q);
        }
        if let Some(q) = arg("--item") {
            app.selected_item = find(&q, app.items.data.iter().map(|i| (i.id.as_str(), i.short_name.as_str())));
        }
        if args.iter().any(|a| a == "--all-keys") {
            app.key_view.map = Some(keys::ALL.into());
            app.key_view.all.selected = arg("--key");
        }
        app.shot = arg("--screenshot").map(|p| (p, false));
        if let Some(list) = arg("--click").filter(|_| app.shot.is_some()) {
            for (i, c) in list.split(';').enumerate() {
                let n: Vec<f32> = c.split(',').filter_map(|x| x.parse().ok()).collect();
                let (t, Some(&[x, y])) = (6.0 + i as f64, n.first_chunk::<2>()) else { continue };
                let pos = egui::pos2(x, y);
                app.clicks.push_back((t, egui::Event::PointerMoved(pos)));
                if let Some(d) = n.get(2) {
                    app.clicks.push_back((
                        t + 0.2,
                        egui::Event::MouseWheel { unit: egui::MouseWheelUnit::Point, delta: egui::vec2(0.0, *d), phase: egui::TouchPhase::Move, modifiers: Default::default() },
                    ));
                    continue;
                }
                for (dt, pressed) in [(0.2, true), (0.3, false)] {
                    app.clicks.push_back((t + dt, egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() }));
                }
            }
        }
        app.overlay_apply_hotkey(&cc.egui_ctx);
        // Для перевірки: `--overlay ledx` одразу відкриває вікно цін з цим запитом.
        if let Some(q) = arg("--overlay") {
            app.overlay_open(&cc.egui_ctx, Some(&q));
        }
        app.start_hidden = args.iter().any(|a| a == "--tray");
        app.start_price_worker(&cc.egui_ctx);
        if args.iter().any(|a| a == "--raid-available") {
            app.raid.source = raid::Source::Available;
        }
        if args.iter().any(|a| a == "--raid-picked") {
            app.raid.source = raid::Source::Picked;
        }
        if args.iter().any(|a| a == "--raid-bring") {
            app.raid.plan_view = raid::PlanView::Bring;
        }
        if app.tab == Tab::Trade {
            app.trade.selected = app.selected_item.take();
        }
        if let Some(q) = arg("--task") {
            app.selected_task = find(&q, app.tasks.data.iter().map(|t| (t.id.as_str(), t.name.as_str())));
        }
        if args.iter().any(|a| a == "--quest-trust") {
            app.quest_view = QuestView::Trust;
        }
        // Для перевірки: перехід до квесту з іншої вкладки, коли лишились чужі фільтри й екран.
        if args.iter().any(|a| a == "--open-task")
            && let Some(id) = app.selected_task.take()
        {
            app.quest_view = QuestView::Trust;
            app.kappa_only = true;
            app.task_query = "xyz".into();
            app.open_task(id);
        }
        if args.iter().any(|a| a == "--quest-tree") {
            app.quest_view = QuestView::Tree;
            app.tree.focus = app.selected_task.clone();
        }
        if std::env::args().any(|a| a.starts_with("--verify")) {
            app.quest_view = QuestView::Check;
            app.check_auto = std::env::args().any(|a| a == "--verify-confirm");
        }
        if std::env::args().any(|a| a == "--collect-photos") {
            app.quest_view = QuestView::Photos;
        }
        if std::env::args().any(|a| a == "--kappa") {
            app.quest_view = QuestView::Kappa;
        }
        if let Some(q) = arg("--story") {
            app.story.selected = Some(q);
            app.story.open_step = arg("--story-step").and_then(|n| n.parse().ok());
        }
        if let Some(q) = arg("--station") {
            app.selected_station = find(&q, app.stations.data.iter().map(|s| (s.id.as_str(), s.name.as_str())));
        }
        app.intro_start();
        app
    }

    fn tag(&self) -> String {
        format!("{}_{}", self.progress.lang, api::api_mode(&self.progress.game_mode))
    }

    /// Мова, якою підтягуємо назви для пошуку: та, що не показується.
    fn alt_lang(&self) -> &'static str {
        if self.progress.lang == "ru" { "en" } else { "ru" }
    }

    /// Назви другою мовою: з кешу, а раз на добу — свіжі з tarkov.dev.
    fn load_alt_names(&mut self, ctx: &egui::Context) {
        let lang = self.alt_lang();
        for kind in [Kind::Items, Kind::Tasks] {
            let file = store::cache_name(&format!("names_{}", kind.key()), lang);
            let cached: Option<Cached<Vec<api::NameRow>>> = store::load_json(&file);
            let fresh = cached
                .as_ref()
                .is_some_and(|c| store::now().saturating_sub(c.fetched_at) < 86_400);
            if let Some(c) = cached {
                self.set_alt_names(kind, &c.data);
            }
            if fresh {
                continue;
            }
            let (tx, ctx) = (self.tx.clone(), ctx.clone());
            std::thread::spawn(move || {
                let result = api::fetch_names(kind, lang);
                if let Ok(data) = &result {
                    store::save_json(&file, &Cached { fetched_at: store::now(), data: data.clone() });
                }
                let _ = tx.send(Msg {
                    tag: String::new(),
                    payload: Payload::Names(kind, lang, result),
                });
                ctx.request_repaint();
            });
        }
    }

    fn set_alt_names(&mut self, kind: Kind, rows: &[api::NameRow]) {
        let map = rows
            .iter()
            .map(|r| (r.id.clone(), fold(&format!("{} {}", r.name, r.short_name))))
            .collect();
        if kind == Kind::Items {
            self.alt_items = map;
        } else {
            self.alt_tasks = map;
        }
    }

    fn any_loading(&self) -> bool {
        self.items.loading || self.tasks.loading || self.stations.loading || self.maps.loading
    }

    fn reload_caches(&mut self) {
        let tag = self.tag();
        self.items = Dataset::from_cache(Kind::Items, &tag);
        self.tasks = Dataset::from_cache(Kind::Tasks, &tag);
        self.implied_sig = Default::default();
        // Незавершена звірка й скасування стосуються попереднього режиму гри.
        self.check = Default::default();
        self.stations = Dataset::from_cache(Kind::Hideout, &tag);
        self.maps = Dataset::from_cache(Kind::Maps, &tag);
        self.goons = Dataset::from_cache(Kind::Goons, &tag);
        self.traders = Dataset::from_cache(Kind::Traders, &tag);
        self.bosses = Dataset::from_cache(Kind::Bosses, &tag);
        self.crafts = Dataset::from_cache(Kind::Crafts, &tag);
        self.barters = Dataset::from_cache(Kind::Barters, &tag);
        self.profile.names = crate::profile::cached_names(&self.progress.lang);
        self.wiki_merge();
    }

    /// Додати до квестів ті, що є поки лише на вікі.
    fn wiki_merge(&mut self) {
        use crate::wiki_quests as wiki;
        self.tasks.data.retain(|t| !t.from_wiki);
        if self.tasks.data.is_empty() {
            return;
        }
        crate::quest_fixes::apply(&mut self.tasks.data, &self.progress.lang);
        let new = wiki::build(&self.wiki_quests, &self.tasks.data, &self.maps.data, &self.traders.data, &self.items.data, &self.progress.game_mode, &self.progress.lang);
        if wiki::migrate(&mut self.progress, &self.tasks.data, &self.wiki_quests) {
            self.progress.save();
        }
        self.tasks.data.extend(new);
        self.implied_sig = Default::default();
    }

    fn refresh(&mut self, ctx: &egui::Context) {
        let (lang, mode) = (self.progress.lang.clone(), api::api_mode(&self.progress.game_mode).to_string());
        self.goons.loading = true;
        spawn_fetch(&self.tx, ctx, Kind::Goons, &lang, &mode, Payload::Goons);
        self.items.loading = true;
        self.tasks.loading = true;
        self.stations.loading = true;
        self.maps.loading = true;
        spawn_fetch(&self.tx, ctx, Kind::Items, &lang, &mode, Payload::Items);
        spawn_fetch(&self.tx, ctx, Kind::Tasks, &lang, &mode, Payload::Tasks);
        spawn_fetch(&self.tx, ctx, Kind::Hideout, &lang, &mode, Payload::Hideout);
        spawn_fetch(&self.tx, ctx, Kind::Maps, &lang, &mode, Payload::Maps);
        self.traders.loading = true;
        self.bosses.loading = true;
        spawn_fetch(&self.tx, ctx, Kind::Traders, &lang, &mode, Payload::Traders);
        spawn_fetch(&self.tx, ctx, Kind::Bosses, &lang, &mode, Payload::Bosses);
        self.crafts.loading = true;
        self.barters.loading = true;
        spawn_fetch(&self.tx, ctx, Kind::Crafts, &lang, &mode, Payload::Crafts);
        spawn_fetch(&self.tx, ctx, Kind::Barters, &lang, &mode, Payload::Barters);
        self.load_profile_names(ctx);
        let (tx, ctx) = (self.tx.clone(), ctx.clone());
        std::thread::spawn(move || {
            if let Some(pages) = crate::wiki_quests::update() {
                let _ = tx.send(Msg { tag: String::new(), payload: Payload::WikiQuests(pages) });
                ctx.request_repaint();
            }
        });
    }

    /// Goons переходять з мапи на мапу — раз на 10 хвилин просимо свіжі звіти.
    fn refresh_goons_if_stale(&mut self, ctx: &egui::Context) {
        let t = ctx.input(|i| i.time);
        if !self.goons.loading && t - self.goons_asked > 600.0 {
            self.goons_asked = t;
            let (lang, mode) = (self.progress.lang.clone(), api::api_mode(&self.progress.game_mode).to_string());
            self.goons.loading = true;
            spawn_fetch(&self.tx, ctx, Kind::Goons, &lang, &mode, Payload::Goons);
        }
    }

    /// Час оновлення асортименту вже минув — раз на 2 хвилини просимо новий.
    pub(crate) fn refresh_traders_if_stale(&mut self, ctx: &egui::Context) {
        let now = store::now();
        let stale = self.traders.data.iter().any(|t| {
            t.reset_time.as_deref().and_then(crate::market::parse_iso).is_some_and(|r| r + 30 < now)
        });
        let t = ctx.input(|i| i.time);
        if stale && !self.traders.loading && t - self.traders_asked > 120.0 {
            self.traders_asked = t;
            let (lang, mode) = (self.progress.lang.clone(), api::api_mode(&self.progress.game_mode).to_string());
            self.traders.loading = true;
            spawn_fetch(&self.tx, ctx, Kind::Traders, &lang, &mode, Payload::Traders);
        }
    }

    /// Службове: через 12 с після запуску зберегти знімок вікна в PNG і закритися.
    fn take_screenshot(&mut self, ctx: &egui::Context) {
        let Some((path, requested)) = &mut self.shot else { return };
        let shot = ctx.input(|i| {
            i.raw.events.iter().find_map(|e| match e {
                egui::Event::Screenshot { image, .. } => Some(image.clone()),
                _ => None,
            })
        });
        if let Some(img) = shot {
            let [w, h] = img.size;
            let rgba: Vec<u8> = img.pixels.iter().flat_map(|c| c.to_array()).collect();
            if let Some(buf) = image::RgbaImage::from_raw(w as u32, h as u32, rgba) {
                let _ = buf.save(path.as_str());
            }
            crate::tray::quit(ctx);
            return;
        }
        let t = ctx.input(|i| i.time);
        if !*requested && t > 12.0 {
            *requested = true;
            ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(Default::default()));
        }
        ctx.request_repaint_after(std::time::Duration::from_millis(200));
    }

    /// Позначити виконаними квести, після яких уже взято або здано наступні,
    /// і підняти рівень гравця до найвищої вимоги серед зданих квестів.
    fn sync_implied_progress(&mut self) {
        let mode = self.progress.game_mode.clone();
        let count = |m: &BTreeMap<String, BTreeSet<String>>| m.get(&mode).map_or(0, |s| s.len());
        let sig = (mode.clone(), self.tasks.data.len(), count(&self.progress.completed_tasks), count(&self.progress.active_tasks), count(&self.progress.failed_tasks));
        if sig == self.implied_sig || self.tasks.data.is_empty() {
            return;
        }
        let implied = quests::implied_done(&self.tasks.data, &self.progress);
        for id in &implied {
            self.progress.set_done(id, true);
            self.progress.set_active_in(&mode, id, false);
        }
        let floor = quests::level_floor(&self.tasks.data, &self.progress);
        let mut raised = floor > self.progress.level();
        if raised {
            self.progress.set_level(floor);
        }
        // Фракція — з квестів, які гравець узяв чи здав (з логів гри, TarkovTracker чи вручну).
        if let Some(f) = quests::implied_faction(&self.tasks.data, &self.progress)
            && self.progress.faction != f
        {
            self.progress.faction = f.to_string();
            raised = true;
        }
        raised |= quests::raise_trust(&self.tasks.data, &mut self.progress);
        if !implied.is_empty() || raised {
            self.progress.save();
        }
        self.progress.lost_tasks = quests::lost(&self.tasks.data, &self.progress);
        let p = &self.progress;
        let (done, active, failed) = (count(&p.completed_tasks), count(&p.active_tasks), count(&p.failed_tasks));
        quests::open_gates(&mut self.tasks.data, &self.progress);
        self.implied_sig = (mode, self.tasks.data.len(), done, active, failed);
    }

    /// Хрестик вікна: згорнути в трей (якщо так налаштовано) або вийти.
    /// `--tray` (автозапуск) — сховати вікно одразу після старту.
    fn handle_close(&mut self, ctx: &egui::Context) {
        // eframe показує вікно після перших кадрів — ховаємо вже після цього.
        if self.start_hidden && self.tray.is_some() {
            if ctx.cumulative_frame_nr() >= 3 {
                self.start_hidden = false;
                crate::tray::hide();
            } else {
                ctx.request_repaint();
            }
        }
        if ctx.input(|i| i.viewport().close_requested()) {
            self.session_flush();
        }
        let quit = crate::tray::QUIT.load(std::sync::atomic::Ordering::Relaxed);
        if ctx.input(|i| i.viewport().close_requested()) && !quit && self.progress.close_to_tray && self.tray.is_some() {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            crate::tray::hide();
        }
    }

    fn poll(&mut self, ctx: &egui::Context) {
        let tag = self.tag();
        while let Ok(msg) = self.rx.try_recv() {
            if !msg.tag.is_empty() && msg.tag != tag {
                continue; // відповідь для іншої мови/режиму — ігноруємо
            }
            match msg.payload {
                Payload::Items(r) => {
                    let ok = r.is_ok();
                    self.items.apply(r);
                    if ok {
                        self.trade_on_prices(ctx);
                        self.wiki_merge();
                    }
                }
                Payload::History(mode, h) => self.trade_history_loaded(mode, h),
                Payload::Tasks(r) => {
                    self.tasks.apply(r);
                    self.wiki_merge();
                }
                Payload::Hideout(r) => self.stations.apply(r),
                Payload::Maps(r) => {
                    self.maps.apply(r);
                    self.wiki_merge();
                }
                Payload::ProfileNames(lang, names) => {
                    if lang == self.progress.lang {
                        self.profile.names = names;
                    }
                }
                Payload::WikiQuests(p) => {
                    self.wiki_quests = p;
                    self.wiki_merge();
                }
                Payload::Tracker(m) => self.tracker_apply(m),
                Payload::Goons(r) => self.goons.apply(r),
                Payload::Traders(r) => {
                    self.traders.apply(r);
                    self.wiki_merge();
                }
                Payload::Bosses(r) => self.bosses.apply(r),
                Payload::Crafts(r) => self.crafts.apply(r),
                Payload::Barters(r) => self.barters.apply(r),
                Payload::Story(r) => self.story.apply(r),
                Payload::Log(u) => self.apply_log(u),
                Payload::WipeLog(u) => self.wipe_log(u),
                Payload::Raids(r) => self.stats_apply(r),
                Payload::MapMeta(r) => self.live.apply_meta(r),
                Payload::Photos(p) => self.photos.pages = p,
                Payload::Update(m) => self.update_apply(ctx, m),
                Payload::Names(kind, lang, r) => {
                    if lang == self.alt_lang()
                        && let Ok(rows) = r
                    {
                        self.set_alt_names(kind, &rows);
                    }
                }
            }
        }
    }

    // ------------------------------------------------------------ верхня панель

    /// Бічна панель навігації: логотип, розділи за групами, а внизу режим гри, мова й оновлення.
    fn top_bar(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        let mut do_refresh = false;
        let mut settings_changed = false;
        let compact = self.progress.nav_compact;

        egui::Panel::left("nav")
            .resizable(false)
            .exact_size(if compact { 60.0 } else { 214.0 })
            .frame(
                egui::Frame::new()
                    .fill(theme::NAV)
                    .inner_margin(egui::Margin::symmetric(if compact { 8 } else { 10 }, 12))
                    .stroke(egui::Stroke::new(1.0, theme::BORDER)),
            )
            .show(ui, |ui| {
                // Логотип.
                ui.horizontal(|ui| {
                    let (r, _) = ui.allocate_exact_size(egui::Vec2::splat(36.0), egui::Sense::hover());
                    // Той самий значок, що в exe і треї (текстура створюється раз).
                    let id = egui::Id::new("app_logo_texture");
                    let tex = ctx.data(|d| d.get_temp::<egui::TextureHandle>(id)).unwrap_or_else(|| {
                        let px = (36.0 * ctx.pixels_per_point()).ceil().max(36.0) as u32 * 2;
                        let img = egui::ColorImage::from_rgba_unmultiplied([px as usize, px as usize], &crate::icon_art::icon_rgba(px));
                        let t = ctx.load_texture("app_logo", img, egui::TextureOptions::LINEAR);
                        ctx.data_mut(|d| d.insert_temp(id, t.clone()));
                        t
                    });
                    ui.painter().image(tex.id(), r, egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)), egui::Color32::WHITE);
                    if !compact {
                        ui.vertical(|ui| {
                            ui.spacing_mut().item_spacing.y = 0.0;
                            ui.label(RichText::new(tr("EFT Помічник").to_uppercase()).family(theme::heading()).size(16.0).color(theme::TEXT));
                            ui.label(RichText::new(tr("помічник у рейдах").to_uppercase()).size(9.5).color(GOLD));
                        });
                    }
                });
                ui.add_space(10.0);
                self.profile_badge(ui, compact);

                let groups: [(&str, &[(Tab, &str, &str)]); 4] = [
                    (
                        tr("Рейд"),
                        &[
                            (Tab::Raid, theme::I_RAID, tr("План рейду")),
                            (Tab::Stats, theme::I_CHART, tr("Статистика")),
                            (Tab::Maps, theme::I_MAPS, tr("Мапи")),
                            (Tab::Keys, theme::I_KEY, tr("Ключі")),
                            (Tab::Bosses, theme::I_BOSS, tr("Боси")),
                            (Tab::Squad, theme::I_SQUAD, tr("Загін")),
                        ],
                    ),
                    (
                        tr("Прогрес"),
                        &[
                            (Tab::Quests, theme::I_QUESTS, tr("Квести")),
                            (Tab::Story, theme::I_BOOK, tr("Сюжет")),
                            (Tab::Hideout, theme::I_HIDEOUT, tr("Схованка")),
                        ],
                    ),
                    (
                        tr("Економіка"),
                        &[
                            (Tab::Prices, theme::I_PRICES, tr("Ціни")),
                            (Tab::Trade, theme::I_TRADE, tr("Торгівля")),
                            (Tab::Crafts, theme::I_CRAFT, tr("Крафт і бартер")),
                        ],
                    ),
                    (
                        tr("Довідник"),
                        &[
                            (Tab::Ammo, theme::I_AMMO, tr("Набої")),
                            (Tab::Armor, theme::I_SHIELD, tr("Броня")),
                            (Tab::Wiki, theme::I_GLOBE, tr("Вікі")),
                        ],
                    ),
                ];
                // Пункти меню прокручуються, якщо низьке вікно: інакше нижній блок налазить на них.
                let bottom_h = ctx.data(|d| d.get_temp::<f32>(egui::Id::new("nav_bottom_h"))).unwrap_or(230.0);
                let room = (ui.available_height() - bottom_h - 8.0).max(60.0);
                // У нижчому вікні пункти трохи тісніші, щоб останні не ховались.
                let count: usize = groups.iter().map(|g| g.1.len()).sum();
                let item_h = ((room - groups.len() as f32 * 28.0) / count as f32 - 2.0).clamp(25.0, 34.0);
                egui::ScrollArea::vertical()
                    .id_salt("nav_scroll")
                    .max_height(room)
                    .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
                    .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                for (head, tabs) in groups {
                    ui.add_space(6.0);
                    if compact {
                        ui.separator();
                    } else {
                        ui.label(RichText::new(head.to_uppercase()).size(10.5).color(theme::MUTED).family(theme::semibold()));
                        ui.add_space(2.0);
                    }
                    for &(t, icon, label) in tabs {
                        if theme::nav_item(ui, self.tab == t, icon, label, compact, item_h).clicked() {
                            self.tab = t;
                        }
                    }
                }
                    });

                // Низ панелі.
                ui.with_layout(egui::Layout::bottom_up(egui::Align::Min), |ui| {
                    ui.spacing_mut().item_spacing.y = 6.0;
                    let top = ui.max_rect().bottom();
                    let (icon, hint) = if compact {
                        (theme::I_CHEVRON, tr("Розгорнути меню"))
                    } else {
                        (theme::I_COLLAPSE, tr("Згорнути меню"))
                    };
                    ui.horizontal(|ui| {
                        if theme::icon_button(ui, icon, hint).clicked() {
                            self.progress.nav_compact = !compact;
                            self.progress.save();
                        }
                    });
                    if theme::nav_item(ui, self.tab == Tab::Settings, theme::I_SETTINGS, tr("Налаштування"), compact, 34.0).clicked() {
                        self.tab = Tab::Settings;
                    }
                    ui.separator();

                    let mut lang = self.progress.lang.clone();
                    let mut mode = self.progress.game_mode.clone();
                    ui.horizontal(|ui| {
                        if self.any_loading() {
                            ui.add(egui::Spinner::new().size(18.0)).on_hover_text(tr("Завантаження даних…"));
                        } else if theme::icon_button(ui, theme::I_REFRESH, tr("Оновити дані")).clicked() {
                            do_refresh = true;
                        }
                        if compact {
                            return;
                        }
                        let ui_lang = i18n::current();
                        let mut new_ui: Option<Lang> = None;
                        ui.menu_button(theme::with_icon(theme::I_GLOBE, ui_lang.short()), |ui| {
                            ui.set_min_width(230.0);
                            ui.label(theme::small(tr("Мова інтерфейсу")));
                            for l in Lang::ALL {
                                if ui.selectable_label(l == ui_lang, l.native_name()).clicked() {
                                    new_ui = Some(l);
                                }
                            }
                            ui.separator();
                            ui.label(theme::small(tr("Назви предметів і квестів")));
                            for (code, name) in [("en", "English"), ("ru", "Русский")] {
                                if ui.selectable_label(lang == code, name).clicked() {
                                    lang = code.to_string();
                                }
                            }
                            ui.label(theme::small(tr("Як у вашій грі. Шукати можна обома мовами.")));
                        })
                        .response
                        .on_hover_text(tr("Мова"));
                        if let Some(l) = new_ui {
                            if let Some(code) = self.set_ui_lang(&ctx, l) {
                                lang = code.into();
                            }
                        }
                    });

                    let modes = [
                        ("regular".to_string(), "PvP"),
                        ("pve".to_string(), "PvE"),
                        ("seasonal".to_string(), tr("Сезон")),
                    ];
                    if compact {
                        // У вузькій панелі — кнопка з назвою режиму, клік перемикає далі по колу.
                        let i = modes.iter().position(|(m, _)| *m == mode).unwrap_or(0);
                        let label = if modes[i].0 == "seasonal" { "S" } else { modes[i].1 };
                        if ui
                            .add(egui::Button::new(RichText::new(label).color(GOLD).size(12.0)).min_size(egui::Vec2::new(44.0, 26.0)))
                            .on_hover_text(tr("Режим гри: клік перемикає PvP → PvE → Сезон"))
                            .clicked()
                        {
                            mode = modes[(i + 1) % modes.len()].0.clone();
                        }
                    } else {
                        theme::segmented(ui, &mut mode, &modes);
                        ui.label(RichText::new(tr("Режим гри").to_uppercase()).size(10.5).color(theme::MUTED).family(theme::semibold()));
                    }
                    self.update_button(ui);

                    if lang != self.progress.lang || mode != self.progress.game_mode {
                        self.progress.lang = lang;
                        self.progress.game_mode = mode;
                        settings_changed = true;
                    }
                    // Висота нижнього блоку — щоб наступного кадру залишити під нього місце.
                    let h = top - ui.min_rect().top();
                    ctx.data_mut(|d| d.insert_temp(egui::Id::new("nav_bottom_h"), h));
                });
            });

        if settings_changed {
            self.data_settings_changed(&ctx);
        } else if do_refresh {
            self.refresh(&ctx);
        }
    }

    /// Фракція й рівень гравця під логотипом. Беруться самі: з TarkovTracker і з квестів
    /// (взяті квести показують мінімальний рівень, квести BEAR/USEC — фракцію).
    fn profile_badge(&mut self, ui: &mut egui::Ui, compact: bool) {
        let level = self.progress.level();
        let faction = self.progress.faction.clone();
        let (fc, fbg) = match faction.as_str() {
            "USEC" => (theme::BLUE, theme::BLUE_BG),
            "BEAR" => (theme::RED, theme::RED_BG),
            _ => (theme::MUTED, theme::CARD),
        };
        let hint = tr("Визначається автоматично: з TarkovTracker (якщо підключено) і з квестів, які гра записує в логи — зданий квест показує, що рівень уже не нижчий за його вимогу, а квести лише для BEAR чи USEC — вашу фракцію. Клік — відкрити профіль.");
        let frame = egui::Frame::new()
            .fill(theme::CARD)
            .stroke(egui::Stroke::new(1.0, theme::BORDER))
            .corner_radius(theme::R)
            .inner_margin(egui::Margin::symmetric(if compact { 4 } else { 8 }, 6));
        let resp = frame
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                if compact {
                    ui.vertical_centered(|ui| {
                        let f = if faction.is_empty() { "?" } else { &faction[..1] };
                        ui.label(RichText::new(f).color(fc).family(theme::heading()).size(13.0));
                        ui.label(RichText::new(if level > 0 { level.to_string() } else { "—".into() }).color(theme::TEXT).size(13.0));
                    });
                    return;
                }
                ui.horizontal(|ui| {
                    let label = if faction.is_empty() { tr("фракція ?").to_string() } else { faction.clone() };
                    egui::Frame::new()
                        .fill(fbg)
                        .corner_radius(theme::R)
                        .inner_margin(egui::Margin::symmetric(6, 2))
                        .show(ui, |ui| ui.label(RichText::new(label).color(fc).family(theme::heading()).size(12.0)));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if level > 0 {
                            ui.label(RichText::new(level.to_string()).color(GOLD).family(theme::heading()).size(17.0));
                            ui.label(RichText::new(tr("рівень").to_uppercase()).color(theme::MUTED).size(10.5));
                        } else {
                            ui.label(RichText::new(tr("рівень ?")).color(theme::MUTED).size(12.0));
                        }
                    });
                });
            })
            .response;
        let resp = ui.interact(resp.rect, egui::Id::new("profile_badge"), egui::Sense::click()).on_hover_text(hint);
        if resp.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        if resp.clicked() {
            self.tab = Tab::Profile;
        }
    }

    /// Змінити мову інтерфейсу. Повертає мову назв, яку варто поставити разом з нею.
    pub(crate) fn set_ui_lang(&mut self, ctx: &egui::Context, l: Lang) -> Option<&'static str> {
        i18n::set(l);
        self.progress.ui_lang = l.code().to_string();
        ctx.send_viewport_cmd(egui::ViewportCommand::Title(tr("EFT Помічник").into()));
        self.progress.save();
        // Кроки квестів з вікі перекладено мовою інтерфейсу.
        self.wiki_merge();
        // Англійський чи російський інтерфейс — назви з гри тією ж мовою.
        match l {
            Lang::En => Some("en"),
            Lang::Ru => Some("ru"),
            Lang::Uk => None,
        }
    }

    /// Змінилась мова назв або режим гри: перечитати кеш і взяти свіжі дані.
    pub(crate) fn data_settings_changed(&mut self, ctx: &egui::Context) {
        self.progress.save();
        self.reload_caches();
        self.alt_items.clear();
        self.alt_tasks.clear();
        self.load_alt_names(ctx);
        self.tt = squad::TrackerState::default();
        self.tracker_connect(ctx);
        self.refresh(ctx);
    }
    /// Рядок стану внизу: звідки дані, коли оновлено, помилки, версія.
    fn status_bar(&mut self, ui: &mut egui::Ui) {
        egui::Panel::bottom("status")
            .frame(
                egui::Frame::new()
                    .fill(theme::BG)
                    .inner_margin(egui::Margin::symmetric(12, 4)),
            )
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    let fallback = api::USED_FALLBACK.load(std::sync::atomic::Ordering::Relaxed);
                    let source = if fallback {
                        tr("Дані: запасне джерело json.tarkov.dev")
                    } else {
                        tr("Дані: tarkov.dev")
                    };
                    let mut src = ui.label(theme::small(theme::with_icon(theme::I_CLOUD, source)));
                    if fallback {
                        src = src.on_hover_text(tr("Основний сервер tarkov.dev не відповідає, тож дані беруться з його знімків. Вони оновлюються кожні кілька хвилин."));
                    }
                    let _ = src;
                    if self.any_loading() {
                        ui.label(theme::small(tr("· оновлюю…")));
                    } else if let Some(t) = self.items.fetched_at.or(self.tasks.fetched_at) {
                        ui.label(theme::small(tf!("· оновлено {}", ago(t))));
                    }

                    let errors: Vec<(&str, &String)> = [
                        (tr("ціни"), self.items.error.as_ref()),
                        (tr("квести"), self.tasks.error.as_ref()),
                        (tr("схованка"), self.stations.error.as_ref()),
                        (tr("мапи"), self.maps.error.as_ref()),
                    ]
                    .into_iter()
                    .filter_map(|(n, e)| e.map(|e| (n, e)))
                    .collect();
                    if !errors.is_empty() {
                        let names: Vec<&str> = errors.iter().map(|(n, _)| *n).collect();
                        let details: String = errors
                            .iter()
                            .map(|(n, e)| format!("{n}: {e}"))
                            .collect::<Vec<_>>()
                            .join("\n\n");
                        ui.add_space(8.0);
                        ui.label(
                            RichText::new(theme::with_icon(
                                theme::I_WARN,
                                &tf!("Не вдалося оновити: {} (показано збережене)", names.join(", ")),
                            ))
                            .size(12.5)
                            .color(RED),
                        )
                        .on_hover_text(details);
                    }

                    if self.progress.log_sync
                        && let Some(m) = self.current_map_name()
                    {
                        ui.add_space(8.0);
                        ui.label(theme::small(theme::with_icon(theme::I_GAME, &tf!("Останній рейд: {}", m))));
                    }

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        self.version_widget(ui);
                    });
                });
            });
    }
    // ------------------------------------------------------------ ЦІНИ

    /// Перейти до квесту з будь-якої вкладки: його опис праворуч, а сам він видимий у списку.
    fn open_task(&mut self, id: String) {
        if let Some(t) = self.tasks.data.iter().find(|t| t.id == id) {
            // Фільтри, що сховали б цей квест, скидаємо.
            if !name_matches(&fold(self.task_query.trim()), &t.id, &t.name, "", &self.alt_tasks) {
                self.task_query.clear();
            }
            if self.task_trader != t.trader.name {
                self.task_trader.clear();
            }
            if !on_map(t, &self.task_map) {
                self.task_map.clear();
            }
            self.kappa_only &= t.kappa_required;
        }
        self.selected_task = Some(id);
        self.reveal_task = true;
        self.quest_view = QuestView::Details;
        self.tab = Tab::Quests;
    }

    fn prices_tab(&mut self, ui: &mut egui::Ui) {
        if let Some(id) = self.selected_item.clone() {
            match self.items.data.iter().find(|i| i.id == id).cloned() {
                Some(item) => {
                    let uses = self.item_uses(&item.id);
                    let locks = self.key_locks(&item.id);
                    let has_key = self.progress.has_key(&item.id);
                    let mut act = None;
                    egui::Panel::right("item_details")
                        .resizable(true)
                        .default_size(390.0)
                        .min_size(320.0)
                        .frame(egui::Frame::new().fill(theme::PANEL).inner_margin(egui::Margin::same(12)))
                        .show(ui, |ui| {
                            act = item_details(ui, &mut self.images, &item, &uses, &locks, has_key);
                        });
                    match act {
                        Some(ItemAction::Close) => self.selected_item = None,
                        Some(ItemAction::Quest(id)) => {
                            self.open_task(id);
                        }
                        Some(ItemAction::Map(map)) => {
                            self.live.view.search = item.name.clone();
                            self.live.view.shown.insert(crate::mapview::LayerKind::Lock);
                            self.open_live_map(&map);
                        }
                        Some(ItemAction::OwnKey(on)) => {
                            self.progress.set_key(&item.id, on);
                            self.progress.save();
                        }
                        None => {}
                    }
                }
                None => self.selected_item = None,
            }
        }

        let mut clicked: Option<String> = None;
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(theme::PANEL).inner_margin(egui::Margin::same(12)))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    theme::search(ui, &mut self.item_query, tr("Назва або скорочення: LEDX, Salewa, ключ…"), 380.0);
                    ui.add_space(8.0);
                    ui.label(theme::muted(tr("Сортувати:")));
                    egui::ComboBox::from_id_salt("item_sort")
                        .width(150.0)
                        .selected_text(self.item_sort.label())
                        .show_ui(ui, |ui| {
                            for s in [ItemSort::Flea, ItemSort::Trader, ItemSort::PerSlot, ItemSort::Name] {
                                ui.selectable_value(&mut self.item_sort, s, s.label());
                            }
                        });
                });
                ui.add_space(8.0);

                if self.items.data.is_empty() {
                    empty_state(ui, self.items.loading, tr("цін"));
                    return;
                }

                let q = fold(self.item_query.trim());
                let alt = &self.alt_items;
                let mut list: Vec<&Item> = self
                    .items
                    .data
                    .iter()
                    .filter(|i| name_matches(&q, &i.id, &i.name, &i.short_name, alt))
                    .collect();
                match self.item_sort {
                    ItemSort::Name => list.sort_by(|a, b| a.name.cmp(&b.name)),
                    ItemSort::Flea => list.sort_by_key(|i| std::cmp::Reverse(i.flea().unwrap_or(0))),
                    ItemSort::Trader => list.sort_by_key(|i| {
                        std::cmp::Reverse(i.best_trader().and_then(|p| p.price_rub).unwrap_or(0))
                    }),
                    ItemSort::PerSlot => list.sort_by_key(|i| std::cmp::Reverse(i.per_slot())),
                }
                if list.is_empty() {
                    theme::empty(ui, theme::I_SEARCH, tr("Нічого не знайдено"), tr("Спробуйте коротшу назву або скорочення, наприклад «GPU»."));
                    return;
                }

                let (icon_w, flea_w, change_w, trader_w) = (36.0, 120.0, 84.0, 190.0);
                let name_w = (ui.available_width() - icon_w - flea_w - change_w - trader_w - 4.0 * 8.0 - 24.0).max(160.0);
                ui.label(theme::small(tf!("Предметів: {}", list.len())));
                theme::header_row(
                    ui,
                    &[
                        (icon_w, egui::Align::Min, ""),
                        (name_w, egui::Align::Min, tr("Предмет")),
                        (flea_w, egui::Align::Max, tr("Барахолка зараз")),
                        (change_w, egui::Align::Max, tr("48 год")),
                        (trader_w, egui::Align::Max, tr("Торговцю")),
                    ],
                );
                let selected = self.selected_item.clone();
                let images = &mut self.images;
                egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show_rows(ui, 44.0, list.len(), |ui, range| {
                        ui.spacing_mut().item_spacing.y = 2.0;
                        for item in &list[range] {
                            let resp = theme::row(ui, selected.as_deref() == Some(item.id.as_str()), 44.0, |ui| {
                                theme::cell(ui, icon_w, egui::Align::Min, |ui| {
                                    collect::icon(images, ui, item.icon_link.as_deref(), 34.0)
                                });
                                theme::two_lines(
                                    ui,
                                    name_w,
                                    RichText::new(&item.name),
                                    theme::small(tf!(
                                        "{} · {}×{} · {} за слот",
                                        item.short_name,
                                        item.width,
                                        item.height,
                                        fmt_rub(item.per_slot())
                                    )),
                                );
                                theme::cell(ui, flea_w, egui::Align::Max, |ui| match item.flea() {
                                    Some(v) => ui.label(RichText::new(fmt_rub(v)).family(theme::semibold()).color(GOLD)),
                                    None => ui.label(theme::muted(tr("немає"))),
                                });
                                theme::cell(ui, change_w, egui::Align::Max, |ui| match item.change_last48h_percent {
                                    Some(c) if c.abs() > 0.05 => {
                                        ui.label(RichText::new(format!("{c:+.1}%")).color(if c > 0.0 { GREEN } else { RED }))
                                    }
                                    _ => ui.label(theme::muted("—")),
                                });
                                theme::cell(ui, trader_w, egui::Align::Max, |ui| match item.best_trader() {
                                    Some(p) => {
                                        ui.label(fmt_rub(p.price_rub.unwrap_or(0)));
                                        ui.label(theme::small(&p.vendor.name))
                                    }
                                    None => ui.label(theme::muted("—")),
                                });
                            });
                            if resp.clicked() {
                                clicked = Some(item.id.clone());
                            }
                        }
                    });
            });
        if clicked.is_some() {
            self.selected_item = clicked;
        }
    }

    /// Де ще потрібен предмет: незбудовані рівні схованки й невиконані квести.
    fn item_uses(&self, id: &str) -> Vec<ItemUse> {
        let mut out = Vec::new();
        for s in &self.stations.data {
            let cur = self.progress.station_level(&s.id);
            for lvl in s.levels.iter().filter(|l| l.level > cur) {
                for r in lvl.item_requirements.iter().filter(|r| r.item.id == id) {
                    out.push(ItemUse {
                        task_id: None,
                        key: false,
                        hideout: true,
                        label: tf!("{} · рівень {}", s.name, lvl.level),
                        count: r.count as i64,
                        fir: r.found_in_raid(),
                        kappa: false,
                    });
                }
            }
        }
        for t in self.tasks.data.iter().filter(|t| !quests::closed(t, &self.progress)) {
            for o in &t.objectives {
                let hit = match o.r#type.as_str() {
                    "giveItem" | "plantItem" => o.items().any(|i| i.id == id),
                    "mark" => o.marker_item.as_ref().is_some_and(|i| i.id == id),
                    "useItem" => o.use_any.iter().flatten().any(|i| i.id == id),
                    _ => false,
                };
                if hit {
                    out.push(ItemUse {
                        task_id: Some(t.id.clone()),
                        key: false,
                        hideout: false,
                        label: t.name.clone(),
                        count: o.count.max(1),
                        fir: o.found_in_raid,
                        kappa: t.kappa_required,
                    });
                }
            }
            // Ключ для цілі: один рядок на квест.
            let key_for = t.objectives.iter().any(|o| o.key_options().any(|opt| opt.iter().any(|k| k.id == id)));
            if key_for && quests::for_faction(t, &self.progress) {
                out.push(ItemUse {
                    task_id: Some(t.id.clone()),
                    key: true,
                    hideout: false,
                    label: t.name.clone(),
                    count: 1,
                    fir: false,
                    kappa: t.kappa_required,
                });
            }
        }
        out
    }

    /// Що відкриває ключ: (id мапи, назва мапи, скільки замків).
    fn key_locks(&self, id: &str) -> Vec<(String, String, usize)> {
        self.maps
            .data
            .iter()
            .filter_map(|m| {
                let n = m.locks.iter().filter(|l| l.key.as_ref().is_some_and(|k| k.id == id)).count();
                (n > 0).then(|| (m.id.clone(), m.name.clone(), n))
            })
            .collect()
    }

    // ------------------------------------------------------------ КВЕСТИ

    fn quests_tab(&mut self, ui: &mut egui::Ui) {
        let mut clicked: Option<String> = None;

        if !self.tasks.data.is_empty() {
            egui::Panel::top("quest_traders")
                .frame(egui::Frame::new().fill(theme::BG).inner_margin(egui::Margin::symmetric(12, 10)))
                .show(ui, |ui| self.trader_strip(ui));
        }

        egui::Panel::left("quest_list")
            .resizable(true)
            .default_size(400.0)
            .min_size(300.0)
            .frame(egui::Frame::new().fill(theme::BG).inner_margin(egui::Margin::same(12)))
            .show(ui, |ui| {
                let w = ui.available_width();
                theme::search(ui, &mut self.task_query, tr("Пошук квесту…"), w);

                let mut maps: BTreeSet<&str> = BTreeSet::new();
                for t in &self.tasks.data {
                    if let Some(m) = &t.map {
                        maps.insert(&m.name);
                    }
                }

                ui.horizontal(|ui| {
                    egui::ComboBox::from_id_salt("task_map")
                        .width(ui.available_width() - 20.0)
                        .selected_text(if self.task_map.is_empty() {
                            tr("Усі мапи")
                        } else {
                            &self.task_map
                        })
                        .show_ui(ui, |ui| {
                            ui.selectable_value(&mut self.task_map, String::new(), tr("Усі мапи"));
                            for m in &maps {
                                ui.selectable_value(&mut self.task_map, m.to_string(), *m);
                            }
                        });
                });
                ui.horizontal(|ui| {
                    let mut all = self.progress.quests_all;
                    if theme::segmented(ui, &mut all, &[(false, tr("Доступні")), (true, tr("Усі"))]) {
                        self.progress.quests_all = all;
                        self.progress.save();
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let mut lvl = self.progress.level();
                        let r = ui
                            .add(
                                egui::DragValue::new(&mut lvl)
                                    .range(0..=79)
                                    .custom_formatter(|v, _| if v <= 0.0 { "—".into() } else { format!("{v}") }),
                            )
                            .on_hover_text(tr("Ваш рівень: квести вищого рівня вважаються ще недоступними. «—» — не враховувати рівень."));
                        ui.label(theme::small(tr("Рівень")));
                        if r.changed() {
                            self.progress.set_level(lvl);
                            self.progress.save();
                        }
                        ui.add_space(6.0);
                        let shown = if self.progress.faction.is_empty() { "—" } else { self.progress.faction.as_str() };
                        let mut changed = false;
                        egui::ComboBox::from_id_salt("faction")
                            .width(56.0)
                            .selected_text(shown)
                            .show_ui(ui, |ui| {
                                for (v, l) in [("", "—"), ("BEAR", "BEAR"), ("USEC", "USEC")] {
                                    changed |= ui.selectable_value(&mut self.progress.faction, v.to_string(), l).changed();
                                }
                            })
                            .response
                            .on_hover_text(tr("Ваша фракція: квести іншої фракції не показуються. «—» — показувати квести обох."));
                        ui.label(theme::small(tr("Фракція")));
                        if changed {
                            self.progress.save();
                        }
                    });
                });
                ui.horizontal(|ui| {
                    ui.checkbox(&mut self.kappa_only, tr("Тільки для Kappa"));
                    if ui.checkbox(&mut self.progress.show_done_quests, tr("Показати завершені")).changed() {
                        self.progress.save();
                    }
                });

                self.goons_line(ui);
                let unsure = self.check_count();
                if unsure > 0 || self.quest_view == QuestView::Check {
                    let label = theme::with_icon(theme::I_CHECK, &tf!("Звірити з грою ({})", unsure));
                    if ui
                        .button(label)
                        .on_hover_text(tr("Програма не бачить квести, здані раніше за логи гри. Звірте список — це кілька хвилин."))
                        .clicked()
                    {
                        self.quest_view = QuestView::Check;
                    }
                }

                if ui
                    .button(theme::with_icon(theme::I_TRADE, tr("Рівні торговців")))
                    .on_hover_text(tr("Вкажіть рівень довіри й репутацію, щоб «Доступні» показували саме те, що дадуть торговці."))
                    .clicked()
                {
                    self.quest_view = QuestView::Trust;
                }

                if ui
                    .button(theme::with_icon(theme::I_PHOTO, tr("Зібрати фото місць")))
                    .on_hover_text(tr("Додати до квестів фото з вікі: зберігаєте їх у браузері, а програма розкладає за квестами."))
                    .clicked()
                {
                    self.quest_view = QuestView::Photos;
                }

                let mine = |t: &&Task| quests::for_faction(t, &self.progress);
                let kappa_total = self.tasks.data.iter().filter(mine).filter(|t| t.kappa_required).count();
                let kappa_done = self
                    .tasks
                    .data
                    .iter()
                    .filter(mine)
                    .filter(|t| t.kappa_required && self.progress.is_done(&t.id))
                    .count();
                let all_done = self
                    .tasks
                    .data
                    .iter()
                    .filter(|t| self.progress.is_done(&t.id))
                    .count();
                if kappa_total > 0 {
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(theme::with_icon(theme::I_TROPHY, "Kappa")).color(GOLD));
                        ui.label(RichText::new(format!("{kappa_done}/{kappa_total}")).family(theme::semibold()));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.label(theme::small(tf!("усього виконано {}", all_done)));
                        });
                    });
                    ui.add(
                        egui::ProgressBar::new(kappa_done as f32 / kappa_total as f32)
                            .desired_height(6.0)
                            .fill(GOLD)
                            .corner_radius(theme::R),
                    );
                }
                ui.add_space(6.0);

                if self.tasks.data.is_empty() {
                    empty_state(ui, self.tasks.loading, tr("квестів"));
                    return;
                }

                let q = fold(self.task_query.trim());
                let level = self.progress.level();
                let show_all = self.progress.quests_all;
                let mut list: Vec<&Task> = self
                    .tasks
                    .data
                    .iter()
                    // Пошук за назвою знаходить будь-який квест: і виконаний, і закритий, і іншої фракції.
                    .filter(|t| !q.is_empty() || quests::for_faction(t, &self.progress))
                    .filter(|t| name_matches(&q, &t.id, &t.name, "", &self.alt_tasks))
                    .filter(|t| self.task_trader.is_empty() || t.trader.name == self.task_trader)
                    .filter(|t| self.task_map.is_empty() || on_map(t, &self.task_map))
                    .filter(|t| !self.kappa_only || t.kappa_required)
                    .filter(|t| {
                        if !q.is_empty() {
                            return true;
                        }
                        match quests::state(t, &self.progress, level) {
                            State::Done => self.progress.show_done_quests,
                            State::Active | State::Available => true,
                            State::Locked => show_all,
                            State::Failed => t.restartable || show_all || self.progress.show_done_quests,
                        }
                    })
                    .collect();

                if !q.is_empty() {
                    list.sort_by_key(|t| {
                        let open = matches!(quests::state(t, &self.progress, level), State::Active | State::Available);
                        (!quests::for_faction(t, &self.progress), !open)
                    });
                }
                ui.label(theme::small(tf!("Квестів: {}", list.len())));
                let known: BTreeSet<&str> = self.tasks.data.iter().map(|t| t.id.as_str()).collect();
                let unknown = self
                    .progress
                    .active_tasks
                    .get(&self.progress.game_mode)
                    .map_or(0, |a| a.iter().filter(|id| !known.contains(id.as_str())).count());
                if unknown > 0 {
                    ui.label(theme::small(tf!("Ще квестів, узятих у грі, яких немає в базі tarkov.dev: {}", unknown)));
                }
                if list.is_empty() && !show_all {
                    ui.add_space(6.0);
                    ui.label(theme::muted(tr("Немає доступних квестів. Позначте виконані квести або перемкніться на «Усі».")));
                }
                let progress = &self.progress;
                let all_tasks = &self.tasks.data;
                let selected_task = self.selected_task.clone();
                let mut area = egui::ScrollArea::vertical().auto_shrink([false, false]);
                if std::mem::take(&mut self.reveal_task)
                    && let Some(n) = list.iter().position(|t| Some(&t.id) == selected_task.as_ref())
                {
                    let row = 42.0 + ui.spacing().item_spacing.y;
                    area = area.vertical_scroll_offset((n as f32 * row - (ui.available_height() - row) / 2.0).max(0.0));
                }
                area.show_rows(ui, 42.0, list.len(), |ui, range| {
                        ui.spacing_mut().item_spacing.y = 2.0;
                        for t in &list[range] {
                            let st = quests::state(t, progress, level);
                            let selected = selected_task.as_deref() == Some(t.id.as_str());
                            let resp = theme::row(ui, selected, 42.0, |ui| {
                                let (ic, col, tip) = state_look(st);
                                ui.label(RichText::new(ic).color(col)).on_hover_text(tip);
                                ui.vertical(|ui| {
                                    ui.spacing_mut().item_spacing.y = 0.0;
                                    let mut name = RichText::new(&t.name);
                                    if matches!(st, State::Done | State::Locked | State::Failed) || !quests::for_faction(t, progress) {
                                        name = name.color(theme::MUTED);
                                    }
                                    ui.add(egui::Label::new(name).truncate());
                                    let mut info = if t.min_player_level > 0 {
                                        tf!("{} · рівень {}", t.trader.name, t.min_player_level)
                                    } else {
                                        t.trader.name.clone()
                                    };
                                    if !quests::for_faction(t, progress) {
                                        info = format!("{info} · {}", tf!("лише для {}", t.faction_name.to_uppercase()));
                                    }
                                    let trust = if st == State::Available { quests::unproven_trust(t, all_tasks, progress) } else { Vec::new() };
                                    if !trust.is_empty() {
                                        info = format!("{info} · {}", tr("звірте довіру"));
                                    }
                                    let r = ui.add(egui::Label::new(theme::small(info)).truncate());
                                    if !trust.is_empty() {
                                        r.on_hover_text(trust.join("\n"));
                                    }
                                });
                                if t.kappa_required {
                                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                        ui.label(RichText::new(theme::I_STAR).color(GOLD).size(12.0))
                                            .on_hover_text(tr("Потрібен для Kappa"));
                                    });
                                }
                            });
                            if resp.clicked() {
                                clicked = Some(t.id.clone());
                            }
                        }
                    });
            });

        let mut action: Option<QuestAction> = None;
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(theme::PANEL).inner_margin(egui::Margin::same(14)))
            .show(ui, |ui| {
                let details = theme::with_icon(theme::I_INFO, tr("Опис квесту"));
                let tree = theme::with_icon(theme::I_TREE, tr("Дерево квестів"));
                let kappa = theme::with_icon(theme::I_TROPHY, tr("Шлях до Каппи"));
                let mut labels = [details.as_str(), tree.as_str(), kappa.as_str()];
                // У вузькому вікні — без значків, інакше ряд розпирає панель.
                if theme::segmented_width(ui, labels.into_iter()) > ui.available_width() {
                    labels = [tr("Опис квесту"), tr("Дерево квестів"), tr("Шлях до Каппи")];
                }
                theme::segmented(
                    ui,
                    &mut self.quest_view,
                    &[(QuestView::Details, labels[0]), (QuestView::Tree, labels[1]), (QuestView::Kappa, labels[2])],
                );
                ui.add_space(8.0);
                if self.quest_view == QuestView::Tree {
                    action = self.quest_tree(ui);
                    return;
                }
                if self.quest_view == QuestView::Kappa {
                    action = self.kappa_view(ui);
                    return;
                }
                if self.quest_view == QuestView::Check {
                    self.check_view(ui);
                    return;
                }
                if self.quest_view == QuestView::Photos {
                    self.gather_view(ui);
                    return;
                }
                if self.quest_view == QuestView::Trust {
                    self.trust_view(ui);
                    return;
                }
                let task = self
                    .selected_task
                    .as_ref()
                    .and_then(|id| self.tasks.data.iter().find(|t| &t.id == id));
                match task {
                    Some(task) => {
                        let squad = self.squad_statuses(&task.id);
                        action = task_details(
                            ui,
                            &mut self.images,
                            task,
                            &self.tasks.data,
                            quests::state(task, &self.progress, self.progress.level()),
                            &squad,
                            &steps::StepCtx { photos: &self.photos, maps: &self.maps.data, metas: &self.live.metas, has_key: &|id| self.progress.has_key(id), progress: &self.progress },
                            &self.progress,
                            self.progress.raid_picked.contains(&task.id),
                            false,
                        );
                    }
                    None => theme::empty(
                        ui,
                        theme::I_QUESTS,
                        tr("Оберіть квест у списку ліворуч"),
                        tr("Тут будуть цілі, нагороди, ланцюжок квестів і прогрес загону."),
                    ),
                }
            });

        if clicked.is_some() {
            // У дереві вибраний у списку квест ще й показуємо на полотні.
            if self.quest_view == QuestView::Tree {
                self.tree.focus = clicked.clone();
                self.tree.hidden = false;
            }
            self.selected_task = clicked;
            // На екранах Каппи й звірки вибраний квест не видно — показуємо його опис.
            if matches!(self.quest_view, QuestView::Kappa | QuestView::Check | QuestView::Photos | QuestView::Trust) {
                self.quest_view = QuestView::Details;
            }
        }
        match action {
            Some(QuestAction::Select(id)) => self.selected_task = Some(id),
            Some(QuestAction::Open(id)) => {
                self.selected_task = Some(id);
                self.quest_view = QuestView::Details;
            }
            Some(QuestAction::ShowTree(id)) => {
                self.selected_task = Some(id.clone());
                self.quest_view = QuestView::Tree;
                self.tree.hidden = false;
                self.tree.focus = Some(id);
            }
            Some(QuestAction::SetDone(id, done)) => {
                self.progress.set_done(&id, done);
                self.progress.save();
                self.tracker_write(ui.ctx(), &id, done);
            }
            Some(QuestAction::SetActive(id, on)) => {
                let ctx = ui.ctx().clone();
                self.set_taken(&ctx, &id, on);
            }
            Some(QuestAction::SetFailed(id, failed)) => {
                let mode = self.progress.game_mode.clone();
                self.progress.set_failed_in(&mode, &id, failed);
                self.progress.save();
                self.tracker_push(ui.ctx(), &id, if failed { "failed" } else { "uncompleted" });
            }
            Some(QuestAction::TogglePlan(id)) => {
                if self.progress.raid_picked.contains(&id) {
                    self.progress.raid_picked.retain(|t| *t != id);
                } else {
                    self.progress.raid_picked.push(id);
                }
                self.progress.save();
            }
            Some(QuestAction::Step(id, a)) => self.step_action(&id, a),
            None => {}
        }
    }

    // ------------------------------------------------------------ МАПИ

    fn maps_tab(&mut self, ui: &mut egui::Ui) {
        let all_maps: Vec<MapInfo> = if self.maps.data.is_empty() {
            self.live.fallback_maps()
        } else {
            self.maps.data.clone()
        };
        let current = self.current_map().map(|m| m.id.clone());
        let map = self
            .selected_map
            .as_ref()
            .and_then(|id| all_maps.iter().find(|m| &m.id == id))
            .cloned();
        egui::Panel::left("maps_list")
            .resizable(true)
            .default_size(240.0)
            .frame(egui::Frame::new().fill(theme::BG).inner_margin(egui::Margin::same(12)))
            .show(ui, |ui| {
                egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                    ui.label(theme::subtitle(tr("Локації")));
                    if all_maps.is_empty() {
                        empty_state(ui, self.maps.loading, tr("мап"));
                        return;
                    }
                    if self.maps.data.is_empty() {
                        ui.label(theme::small(tr("Дані недоступні: показано лише мапи без виходів і квестів.")));
                    }
                    let mut maps: Vec<&MapInfo> = all_maps.iter().collect();
                    maps.sort_by(|a, b| a.name.cmp(&b.name));
                    ui.spacing_mut().item_spacing.y = 2.0;
                    for m in maps {
                        let selected = self.selected_map.as_deref() == Some(m.id.as_str());
                        let resp = theme::row(ui, selected, 28.0, |ui| {
                            ui.label(&m.name);
                            if current.as_deref() == Some(m.id.as_str()) {
                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                    ui.label(RichText::new(theme::I_PIN).color(GREEN))
                                        .on_hover_text(tr("Остання локація з логів гри"));
                                });
                            }
                        });
                        if resp.clicked() {
                            self.selected_map = Some(m.id.clone());
                        }
                    }
                    if let Some(m) = &map {
                        ui.spacing_mut().item_spacing.y = 6.0;
                        ui.add_space(10.0);
                        ui.separator();
                        ui.label(theme::subtitle(tr("Точки на мапі")));
                        self.map_layers_panel(ui, m);
                    }
                });
            });

        if self.live.raid
            && let Some(m) = &map
        {
            // У вузькому вікні мапі лишаємо більше половини місця.
            let most = (ui.available_width() * 0.45).max(260.0);
            egui::Panel::right("raid_screen")
                .resizable(true)
                .default_size(400.0f32.min(most))
                .min_size(260.0)
                .max_size(most)
                .frame(egui::Frame::new().fill(theme::BG).inner_margin(egui::Margin::same(12)))
                .show(ui, |ui| self.raid_screen_panel(ui, m));
        } else if let Some(m) = &map
            && !self.live.show_info
        {
            egui::Panel::right("map_quests")
                .resizable(true)
                .default_size(270.0)
                .min_size(220.0)
                .frame(egui::Frame::new().fill(theme::BG).inner_margin(egui::Margin::same(12)))
                .show(ui, |ui| self.map_quests_panel(ui, m));
        }

        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(theme::PANEL).inner_margin(egui::Margin::same(8)))
            .show(ui, |ui| match &map {
                Some(m) => self.live_map_central(ui, m),
                None => theme::empty(
                    ui,
                    theme::I_MAPS,
                    tr("Оберіть локацію ліворуч"),
                    tr("Покажемо мапу з виходами, босами та точками квестів."),
                ),
            });
    }
}
impl eframe::App for App {
    fn raw_input_hook(&mut self, ctx: &egui::Context, input: &mut egui::RawInput) {
        if let Some((at, _)) = self.clicks.front() {
            if ctx.input(|i| i.time) >= *at {
                input.events.extend(self.clicks.pop_front().map(|c| c.1));
            }
            ctx.request_repaint_after(std::time::Duration::from_millis(50));
        }
    }

    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.overlay_logic(ctx);
        self.gather_tick();
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.poll(&ctx);
        let ctx = ui.ctx().clone();
        self.images.pump(&ctx);
        let (tx, c) = (self.tx.clone(), ctx.clone());
        self.photos.update(&self.tasks.data, move |pages| {
            let _ = tx.send(Msg { tag: String::new(), payload: Payload::Photos(pages) });
            c.request_repaint();
        });
        self.photos.site.enabled = self.progress.site_photos;
        self.photos.site.tick(&ctx);
        self.refresh_goons_if_stale(&ctx);
        self.take_screenshot(&ctx);
        self.session_tick(&ctx);
        self.handle_close(&ctx);
        self.backup_ui(&ctx);
        self.intro_ui(&ctx);
        self.wipe_ui(&ctx);
        self.photo_ui(&ctx);
        self.sync_implied_progress();
        self.stats_tick(&ctx);
        self.navigation(&ctx);
        self.top_bar(ui);
        self.global_search(ui);
        self.trade_banner(ui);
        self.status_bar(ui);
        match self.tab {
            Tab::Prices => self.prices_tab(ui),
            Tab::Trade => self.trade_tab(ui),
            Tab::Crafts => self.crafts_tab(ui),
            Tab::Keys => self.keys_tab(ui),
            Tab::Ammo => self.ammo_tab(ui),
            Tab::Bosses => self.bosses_tab(ui),
            Tab::Settings => self.settings_tab(ui),
            Tab::Story => self.story_tab(ui),
            Tab::Wiki => self.wiki_tab(ui),
            Tab::Armor => self.armor_tab(ui),
            Tab::Quests => self.quests_tab(ui),
            Tab::Raid => self.raid_tab(ui),
            Tab::Hideout => self.hideout_tab(ui),
            Tab::Maps => self.maps_tab(ui),
            Tab::Squad => self.squad_tab(ui),
            Tab::Stats => self.stats_tab(ui),
            Tab::Profile => self.profile_tab(ui),
        }
        self.wiki_asked(&ctx);
    }
}

// ---------------------------------------------------------------- допоміжні віджети

enum QuestAction {
    Select(String),
    /// Вибрати й показати опис.
    Open(String),
    /// Вибрати й показати в дереві.
    ShowTree(String),
    SetDone(String, bool),
    /// Кнопка кроку квесту: точки на мапі або фото.
    Step(String, steps::StepAction),
    /// Позначити квест прийнятим або зняти позначку.
    SetActive(String, bool),
    /// Позначити квест проваленим або зняти позначку.
    SetFailed(String, bool),
    /// Додати квест у план рейду або прибрати з нього.
    TogglePlan(String),
}

/// Піктограма, колір і підказка для стану квесту.
fn state_look(st: State) -> (&'static str, Color32, &'static str) {
    match st {
        State::Done => (theme::I_DONE, GREEN, tr("Виконано")),
        State::Active => (theme::I_DOT, GOLD, tr("Прийнято")),
        State::Available => (theme::I_DOT, theme::BLUE, tr("Доступний")),
        State::Locked => (theme::I_LOCK, theme::MUTED, tr("Ще недоступний")),
        State::Failed => (theme::I_CLOSE, RED, tr("Провалено")),
    }
}

struct ItemUse {
    /// Квест, якщо це квест.
    task_id: Option<String>,
    /// Ключ для цілі квесту (не здається).
    key: bool,
    hideout: bool,
    label: String,
    count: i64,
    fir: bool,
    /// Квест потрібен для Kappa.
    kappa: bool,
}

/// Що зробити після кліку в картці предмета.
enum ItemAction {
    Close,
    Quest(String),
    /// Показати замки цього ключа на мапі.
    Map(String),
    /// Позначити, що ключ є (чи немає).
    OwnKey(bool),
}

/// Картка предмета.
fn item_details(
    ui: &mut egui::Ui,
    images: &mut crate::images::ImageCache,
    item: &Item,
    uses: &[ItemUse],
    locks: &[(String, String, usize)],
    has_key: bool,
) -> Option<ItemAction> {
    let mut action = None;
    egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
        theme::card(ui, |ui| {
            ui.horizontal(|ui| {
                collect::icon(images, ui, item.icon_link.as_deref(), 60.0);
                ui.vertical(|ui| {
                    ui.set_max_width(ui.available_width() - 40.0);
                    ui.add(egui::Label::new(theme::subtitle(&item.name)).wrap());
                    ui.label(theme::small(tf!("{} · розмір {}×{}", item.short_name, item.width, item.height)));
                });
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Min), |ui| {
                    if theme::icon_button(ui, theme::I_CLOSE, tr("Закрити")).clicked() {
                        action = Some(ItemAction::Close);
                    }
                });
            });
            ui.add_space(8.0);
            let half = (ui.available_width() - 8.0) / 2.0;
            let opt = |v: Option<i64>| v.filter(|v| *v > 0).map(fmt_rub).unwrap_or_else(|| "—".into());
            ui.horizontal(|ui| {
                theme::stat(ui, half, tr("Барахолка зараз"), RichText::new(opt(item.flea())).color(GOLD));
                let trader = item.best_trader();
                theme::stat(
                    ui,
                    half,
                    &format!("{}{}", tr("Торговцю"), trader.map(|p| format!(" · {}", p.vendor.name)).unwrap_or_default()),
                    RichText::new(opt(trader.and_then(|p| p.price_rub))),
                );
            });
            ui.horizontal(|ui| {
                theme::stat(ui, half, tr("Середня за 24 год"), RichText::new(opt(item.avg24h_price)));
                theme::stat(ui, half, tr("За слот"), RichText::new(fmt_rub(item.per_slot())));
            });
            ui.horizontal(|ui| {
                let (txt, col) = match item.change_last48h_percent {
                    Some(c) if c.abs() > 0.05 => (format!("{c:+.1}%"), if c > 0.0 { GREEN } else { RED }),
                    _ => ("—".into(), theme::TEXT),
                };
                theme::stat(ui, half, tr("Зміна за 48 год"), RichText::new(txt).color(col));
                theme::stat(ui, half, tr("Пропозицій"), RichText::new(item.last_offer_count.map_or("—".into(), |n| n.to_string())));
            });
            if let Some(t) = item.price_time().filter(|_| item.flea().is_some()) {
                ui.add_space(4.0);
                ui.add(egui::Label::new(theme::small(tf!("Найнижчу ціну tarkov.dev перевірив {}. Між перевірками вона могла змінитися.", ago(t)))).wrap());
            }
        });

        ui.add_space(8.0);
        let is_key = item.types.iter().any(|t| t == "keys") || !locks.is_empty() || uses.iter().any(|u| u.key);
        if is_key {
            theme::section(ui, theme::I_KEY, tr("Ключ"), |ui| {
                let mut own = has_key;
                if ui.checkbox(&mut own, tr("У мене є цей ключ")).changed() {
                    action = Some(ItemAction::OwnKey(own));
                }
                ui.add_space(4.0);
                ui.label(theme::small(tr("Що відкриває")));
                if locks.is_empty() {
                    ui.label(theme::muted(tr("Замків на мапах tarkov.dev не знає.")));
                }
                for (id, name, n) in locks {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(theme::with_icon(theme::I_MAPS, name)).family(theme::semibold()));
                        ui.label(theme::small(tf!("замків: {}", n)));
                        if ui.button(tr("Показати на мапі")).clicked() {
                            action = Some(ItemAction::Map(id.clone()));
                        }
                    });
                }
                let quests: Vec<&ItemUse> = uses.iter().filter(|u| u.key).collect();
                ui.add_space(4.0);
                ui.label(theme::small(tr("Потрібен для квестів")));
                if quests.is_empty() {
                    ui.label(theme::muted(tr("для невиконаних квестів не потрібен")));
                }
                for u in quests {
                    ui.horizontal(|ui| {
                        ui.label(theme::muted(theme::I_QUESTS));
                        if ui.link(&u.label).clicked()
                            && let Some(id) = &u.task_id
                        {
                            action = Some(ItemAction::Quest(id.clone()));
                        }
                        if u.kappa {
                            ui.label(RichText::new(theme::I_STAR).color(GOLD).size(12.0)).on_hover_text(tr("Потрібен для Kappa"));
                        }
                    });
                }
            });
            ui.add_space(8.0);
        }
        if uses.iter().any(|u| !u.key) {
            theme::section(ui, theme::I_COLLECT, tr("Потрібно для"), |ui| {
                for u in uses.iter().filter(|u| !u.key) {
                    ui.horizontal(|ui| {
                        ui.label(theme::muted(if u.hideout { theme::I_HIDEOUT } else { theme::I_QUESTS }));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.label(RichText::new(format!("×{}", u.count)).family(theme::semibold()));
                            if u.fir {
                                theme::chip(ui, "FIR", GOLD, theme::ACCENT_BG)
                                    .on_hover_text(tr("Потрібно «знайдене в рейді»"));
                            }
                            ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                                match &u.task_id {
                                    Some(id) => {
                                        if ui.add(egui::Link::new(&u.label)).on_hover_text(tr("Відкрити квест")).clicked() {
                                            action = Some(ItemAction::Quest(id.clone()));
                                        }
                                    }
                                    None => {
                                        ui.add(egui::Label::new(&u.label).truncate());
                                    }
                                }
                            });
                        });
                    });
                }
            });
            ui.add_space(8.0);
        }

        let mut sell: Vec<_> = item.sell_for.iter().collect();
        sell.sort_by_key(|p| std::cmp::Reverse(p.price_rub.unwrap_or(0)));
        theme::section(ui, theme::I_PRICES, tr("Продати"), |ui| {
            if sell.is_empty() {
                ui.label(theme::muted(tr("Ніхто не купує")));
            }
            price_list(ui, &sell);
        });
        ui.add_space(8.0);
        let mut buy: Vec<_> = item.buy_for.iter().collect();
        buy.sort_by_key(|p| p.price_rub.unwrap_or(0));
        theme::section(ui, theme::I_DOWNLOAD, tr("Купити"), |ui| {
            if buy.is_empty() {
                ui.label(theme::muted(tr("Ніхто не продає")));
            }
            price_list(ui, &buy);
        });

        ui.add_space(8.0);
        ui.horizontal(|ui| {
            if let Some(w) = &item.wiki_link
                && ui.button(theme::with_icon(theme::I_LINK, "Wiki")).clicked()
            {
                crate::wiki::open(w);
            }
            if let Some(l) = &item.link
                && ui.button(theme::with_icon(theme::I_LINK, "tarkov.dev")).clicked()
            {
                let _ = open::that(l);
            }
        });
    });
    action
}

fn price_list(ui: &mut egui::Ui, prices: &[&api::ItemPrice]) {
    for (i, p) in prices.iter().enumerate() {
        ui.horizontal(|ui| {
            ui.label(if i == 0 { RichText::new(&p.vendor.name).color(theme::TEXT) } else { theme::muted(&p.vendor.name) });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let price = RichText::new(fmt_rub(p.price_rub.unwrap_or(0)));
                ui.label(if i == 0 { price.family(theme::semibold()).color(GOLD) } else { price });
            });
        });
    }
}

/// Кнопки квесту: виконано і план рейду.
fn task_buttons(ui: &mut egui::Ui, task: &Task, state: State, progress: &Progress, in_plan: bool, action: &mut Option<QuestAction>) {
    let done = state == State::Done;
    let (label, fill, fg) = if done {
        (theme::with_icon(theme::I_DONE, tr("Виконано")), theme::GREEN_BG, GREEN)
    } else {
        (theme::with_icon(theme::I_CHECK, tr("Позначити виконаним")), theme::CARD_HI, theme::TEXT)
    };
    let btn = egui::Button::new(RichText::new(label).color(fg))
        .fill(fill)
        .min_size(egui::vec2(0.0, 32.0));
    let hint = if done { tr("Натисніть, щоб зняти позначку") } else { tr("Квест виконано") };
    if ui.add(btn).on_hover_text(hint).clicked() {
        *action = Some(QuestAction::SetDone(task.id.clone(), !done));
    }
    if matches!(state, State::Active | State::Available) {
        let on = state == State::Active;
        let (label, fill, fg, hint) = if on {
            (tr("Прийнято"), theme::ACCENT_BG, GOLD, tr("Натисніть, щоб зняти позначку"))
        } else {
            (tr("Позначити прийнятим"), theme::CARD_HI, theme::TEXT, tr("Квест уже взято в грі, але в логах цього немає"))
        };
        let b = egui::Button::new(RichText::new(theme::with_icon(theme::I_DOT, label)).color(fg)).fill(fill).min_size(egui::vec2(0.0, 32.0));
        if ui.add(b).on_hover_text(hint).clicked() {
            *action = Some(QuestAction::SetActive(task.id.clone(), !on));
        }
    }
    // Провал через інший квест рахується сам: тут його не зняти.
    let recorded = progress.failed_recorded(&task.id);
    if matches!(state, State::Active | State::Available) || (state == State::Failed && recorded) {
        let (label, fill, fg) = if recorded {
            (tr("Провалено"), theme::RED_BG, RED)
        } else {
            (tr("Провалено?"), theme::CARD_HI, theme::TEXT)
        };
        let b = egui::Button::new(RichText::new(theme::with_icon(theme::I_CLOSE, label)).color(fg)).fill(fill).min_size(egui::vec2(0.0, 32.0));
        let hint = if recorded {
            tr("Натисніть, щоб зняти позначку")
        } else {
            tr("Позначити проваленим. Гра не завжди пише про провал у логи, тоді квест можна позначити тут.")
        };
        if ui.add(b).on_hover_text(hint).clicked() {
            *action = Some(QuestAction::SetFailed(task.id.clone(), !recorded));
        }
    }
    if !quests::closed(task, progress) {
        let (label, fill, fg) = if in_plan {
            (theme::with_icon(theme::I_DONE, tr("У плані рейду")), theme::ACCENT_BG, GOLD)
        } else {
            (theme::with_icon(theme::I_RAID, tr("В план рейду")), theme::CARD_HI, theme::TEXT)
        };
        let b = egui::Button::new(RichText::new(label).color(fg)).fill(fill).min_size(egui::vec2(0.0, 32.0));
        let hint = if in_plan {
            tr("Квест у спільному плані рейду («План рейду» → «Вибрані»). Натисніть, щоб прибрати.")
        } else {
            tr("Додати квест у спільний план рейду: ключі й предмети для кількох квестів одним списком.")
        };
        if ui.add(b).on_hover_text(hint).clicked() {
            *action = Some(QuestAction::TogglePlan(task.id.clone()));
        }
    }
}

fn task_details(
    ui: &mut egui::Ui,
    images: &mut crate::images::ImageCache,
    task: &Task,
    all: &[Task],
    state: State,
    squad: &[(String, crate::tracker::TaskStatus)],
    ctx: &steps::StepCtx,
    progress: &Progress,
    in_plan: bool,
    // Вузька панель у дереві: кнопки під назвою, ланцюжок видно на самому дереві.
    compact: bool,
) -> Option<QuestAction> {
    let mut action = None;
    egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
        theme::card(ui, |ui| {
            // Поруч із назвою всі кнопки вміщаються лише в широкому вікні.
            let below = compact || ui.available_width() < 1100.0;
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.label(theme::title(&task.name));
                    ui.horizontal_wrapped(|ui| {
                        ui.label(theme::muted(theme::with_icon(theme::I_SQUAD, &task.trader.name)));
                        if task.min_player_level > 0 {
                            ui.label(theme::muted(tf!("· рівень {}", task.min_player_level)));
                        }
                        if task.experience > 0 {
                            ui.label(theme::muted(tf!("· {} досвіду", group_thousands(task.experience))));
                        }
                        if let Some(m) = &task.map {
                            ui.label(theme::muted(format!("· {}  {}", theme::I_MAPS, m.name)));
                        }
                    });
                });
                if !below {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        task_buttons(ui, task, state, progress, in_plan, &mut action);
                    });
                }
            });
            if below {
                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| task_buttons(ui, task, state, progress, in_plan, &mut action));
            }
            if !matches!(state, State::Done | State::Active) || task.kappa_required || task.lightkeeper_required {
            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                match state {
                    State::Active => {}
                    State::Available => {
                        theme::chip(ui, theme::with_icon(theme::I_DOT, tr("Доступний")), theme::BLUE, theme::BLUE_BG);
                    }
                    State::Locked => {
                        let chip = theme::chip(ui, theme::with_icon(theme::I_LOCK, tr("Ще недоступний")), theme::MUTED, theme::CARD_HI);
                        if let Some((text, _)) = quests::gate_text(task, all, progress) {
                            chip.on_hover_text(format!("{text}\n{}", tr("Він стане доступним тут, щойно ви візьмете його в грі.")));
                        }
                    }
                    State::Failed => {
                        theme::chip(ui, theme::with_icon(theme::I_CLOSE, tr("Провалено")), RED, theme::RED_BG);
                        if task.restartable {
                            ui.label(theme::small(tr("можна взяти ще раз у торговця")));
                        } else if let Some(quests::Gate::Closed(name)) = quests::gate(task, all, progress) {
                            ui.label(theme::small(tf!("бо виконано «{}»", name)));
                        }
                    }
                    State::Done => {}
                }
                if task.kappa_required {
                    theme::chip(ui, theme::with_icon(theme::I_STAR, tr("Потрібен для Kappa")), GOLD, theme::ACCENT_BG);
                }
                if task.lightkeeper_required {
                    theme::chip(ui, tr("Потрібен для Маяка"), theme::BLUE, theme::BLUE_BG);
                }
            });
            }
            if !squad.is_empty() {
                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    ui.label(theme::muted(theme::with_icon(theme::I_SQUAD, tr("Загін:"))));
                    for (name, st) in squad {
                        squad::status_badge(ui, *st);
                        ui.label(name);
                        ui.add_space(8.0);
                    }
                });
            }
        });

        if task.from_wiki {
            ui.add_space(6.0);
            let text = if crate::wiki_quests::is_wiki(&task.id) {
                tr("Новий квест: опис узято з вікі, бо в даних tarkov.dev його ще немає. З логів гри він не позначиться — позначайте вручну.")
            } else {
                tr("Новий квест: опис узято з вікі, бо в даних tarkov.dev його ще немає.")
            };
            ui.add(egui::Label::new(RichText::new(theme::with_icon(theme::I_INFO, text)).size(12.5).color(GOLD)).wrap());
        }
        if ctx.photos.site.enabled
            && let Some(a) = photo_view::site_section(ui, images, task, ctx.photos)
        {
            action = Some(QuestAction::Step(task.id.clone(), a));
        }
        ui.add_space(8.0);
        theme::section(ui, theme::I_TARGET, tr("Що зробити"), |ui| {
            if let Some(a) = steps::steps(ui, images, task, None, ctx) {
                action = Some(QuestAction::Step(task.id.clone(), a));
            }
        });
        if !task.finish_rewards.items.is_empty() {
            ui.add_space(8.0);
            theme::section(ui, theme::I_TROPHY, tr("Нагороди"), |ui| {
                // По одній нагороді в рядку: довгі назви не вилазять за картку.
                ui.vertical(|ui| {
                    for r in &task.finish_rewards.items {
                        egui::Frame::new()
                            .fill(theme::CARD_HI)
                            .corner_radius(theme::R)
                            .inner_margin(egui::Margin::symmetric(8, 4))
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    collect::icon(images, ui, r.item.icon_link.as_deref(), 28.0);
                                    ui.add(egui::Label::new(&r.item.name).wrap());
                                    ui.label(RichText::new(format!("×{}", fmt_count(r.count))).color(GOLD));
                                });
                            });
                    }
                });
            });
        }

        if !compact {
            ui.add_space(8.0);
            let next: Vec<&Task> = all
                .iter()
                .filter(|t| t.task_requirements.iter().any(|r| r.task.id == task.id))
                .collect();
            theme::section(ui, theme::I_LINK, tr("Ланцюжок"), |ui| {
                if ui.button(theme::with_icon(theme::I_TREE, tr("Показати в дереві квестів"))).clicked() {
                    action = Some(QuestAction::ShowTree(task.id.clone()));
                }
                ui.add_space(4.0);
                ui.columns(2, |cols| {
                    cols[0].label(theme::small(tr("Щоб відкрити")));
                    if task.min_player_level > 1 {
                        cols[0].label(tf!("рівень {}", task.min_player_level));
                    }
                    if let Some((text, ok)) = quests::gate_text(task, all, progress) {
                        let (icon, color) = if ok { (theme::I_CHECK, GREEN) } else { (theme::I_BOOK, theme::BLUE) };
                        let r = cols[0].add(egui::Label::new(RichText::new(theme::with_icon(icon, &text)).color(color)).wrap());
                        if task.tier_need > 0 {
                            r.on_hover_text(tr("Рахуються квести, які позначено виконаними в застосунку. Гра цю умову не пояснює — її виведено з даних tarkov.dev і вікі."));
                        }
                        let helpers = quests::gate_helpers(task, all, progress, progress.level());
                        if !helpers.is_empty() {
                            cols[0].label(theme::small(tr("Підійдуть:")));
                        }
                        for t in helpers.iter().take(6) {
                            if cols[0].link(&t.name).clicked() {
                                action = Some(QuestAction::Select(t.id.clone()));
                            }
                        }
                        if helpers.len() > 6 {
                            cols[0].label(theme::small(tf!("і ще {}", helpers.len() - 6)));
                        }
                    }
                    if task.task_requirements.is_empty() && task.min_player_level <= 1 && !task.story_gated && task.trader_requirements.is_empty() {
                        cols[0].label(theme::muted(tr("нічого, доступний одразу")));
                    }
                    for text in quests::unproven_trust(task, all, progress) {
                        cols[0].label(text);
                    }
                    for r in &task.task_requirements {
                        if cols[0].link(&r.task.name).clicked() {
                            action = Some(QuestAction::Select(r.task.id.clone()));
                        }
                    }
                    cols[1].label(theme::small(tr("Відкриває")));
                    if next.is_empty() {
                        cols[1].label(theme::muted(tr("нічого")));
                    }
                    for t in &next {
                        if cols[1].link(format!("{} · {}", t.name, t.trader.name)).clicked() {
                            action = Some(QuestAction::Select(t.id.clone()));
                        }
                    }
                });
            });
        }

        if let Some(w) = &task.wiki_link {
            ui.add_space(8.0);
            if ui.button(theme::with_icon(theme::I_LINK, tr("Відкрити у Wiki"))).clicked() {
                crate::wiki::open(w);
            }
        }
    });
    action
}


pub(crate) fn map_details(ui: &mut egui::Ui, m: &MapInfo) {
    egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
        ui.horizontal_wrapped(|ui| {
            if !m.players.is_empty() {
                ui.label(tf!("Гравців: {}", m.players));
                ui.separator();
            }
            if m.raid_duration > 0 {
                ui.label(tf!("Тривалість рейду: {} хв", m.raid_duration));
                ui.separator();
            }
            if !m.normalized_name.is_empty() {
                let url = format!("https://tarkov.dev/map/{}", m.normalized_name);
                if ui.button(tr("Інтерактивна мапа")).on_hover_text(&url).clicked() {
                    let _ = open::that(&url);
                }
            }
            if let Some(w) = &m.wiki {
                if ui.link("Wiki").clicked() {
                    crate::wiki::open(w);
                }
            }
        });
        if !m.description.is_empty() {
            ui.add_space(4.0);
            ui.label(&m.description);
        }
        if !m.enemies.is_empty() {
            ui.add_space(6.0);
            ui.label(tf!("Противники: {}", m.enemies.join(", ")));
        }

        ui.add_space(10.0);
        ui.label(RichText::new(tr("Боси")).strong().size(16.0));
        if m.bosses.is_empty() {
            ui.weak(tr("немає"));
        }
        let mut bosses: Vec<_> = m.bosses.iter().collect();
        bosses.sort_by(|a, b| b.spawn_chance.total_cmp(&a.spawn_chance));
        for b in bosses {
            let locs: Vec<String> = b
                .spawn_locations
                .iter()
                .map(|l| format!("{} ({:.0}%)", l.name, l.chance * 100.0))
                .collect();
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new(&b.boss.name).color(RED).strong());
                ui.label(tf!("— шанс {}%", format!("{:.0}", b.spawn_chance * 100.0)));
                if !locs.is_empty() {
                    ui.weak(locs.join(", "));
                }
            });
        }

        ui.add_space(10.0);
        ui.label(RichText::new(tr("Виходи")).strong().size(16.0));
        let groups = [("pmc", tr("ЧВК")), ("scav", tr("Дикий")), ("shared", tr("Спільні"))];
        ui.columns(groups.len(), |cols| {
            for (col, (faction, title)) in cols.iter_mut().zip(groups) {
                col.label(RichText::new(title).strong().color(GOLD));
                let mut names: Vec<&str> = m
                    .extracts
                    .iter()
                    .filter(|e| e.faction.eq_ignore_ascii_case(faction))
                    .map(|e| e.name.as_str())
                    .collect();
                names.sort();
                names.dedup();
                if names.is_empty() {
                    col.weak("—");
                }
                for n in names {
                    let r = col.label(format!("• {n}"));
                    if let Some(lines) = crate::exit_notes::conditions(&m.normalized_name, faction, n) {
                        r.on_hover_text(lines.join("\n"));
                    }
                }
            }
        });
    });
}

fn empty_state(ui: &mut egui::Ui, loading: bool, what: &str) {
    ui.add_space(20.0);
    if loading {
        ui.horizontal(|ui| {
            ui.spinner();
            ui.label(tf!("Завантаження {}…", what));
        });
    } else {
        ui.label(tf!(
            "Немає даних {}. Сервер tarkov.dev недоступний — натисніть «Оновити дані» пізніше.",
            what
        ));
    }
}

// ---------------------------------------------------------------- форматування

fn fmt_rub(v: i64) -> String {
    format!("{} ₽", group_thousands(v))
}

fn group_thousands(v: i64) -> String {
    let s = v.abs().to_string();
    let mut out = String::new();
    for (i, ch) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 {
            out.push(' ');
        }
        out.push(ch);
    }
    if v < 0 { format!("-{out}") } else { out }
}

pub(crate) fn fmt_count(c: f64) -> String {
    if c.fract() == 0.0 {
        group_thousands(c as i64)
    } else {
        format!("{c}")
    }
}

fn fmt_duration(secs: i64) -> String {
    if secs <= 0 {
        return tr("миттєво").into();
    }
    let (h, m) = (secs / 3600, (secs % 3600) / 60);
    match (h, m) {
        (0, m) => tf!("{} хв", m),
        (h, 0) => tf!("{} год", h),
        (h, m) => tf!("{} год {} хв", h, m),
    }
}

fn ago(ts: u64) -> String {
    livemap::fmt_ago(store::now().saturating_sub(ts))
}

/// Пошук за назвою, скороченням і назвою другою мовою (`q` уже пропущено через `fold`).
/// Чи є в квесту щось на мапі з такою назвою.
fn on_map(t: &Task, map: &str) -> bool {
    t.map.as_ref().is_some_and(|m| m.name == map) || t.objectives.iter().any(|o| o.maps.iter().any(|m| m.name == map))
}

fn name_matches(q: &str, id: &str, name: &str, short: &str, alt: &HashMap<String, String>) -> bool {
    q.is_empty()
        || fold(name).contains(q)
        || fold(short).contains(q)
        || alt.get(id).is_some_and(|a| a.contains(q))
}
