//! Інтерфейс помічника: вкладки «Ціни», «Квести», «Схованка», «Мапи», «Загін».

mod check;
mod collect;
mod crafts;
mod kappa;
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
mod trade;
mod traders;
mod update;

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
    Armor,
    Quests,
    Raid,
    Collect,
    Hideout,
    Maps,
    Squad,
    Stats,
    Crafts,
    Keys,
}

#[derive(Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
enum QuestView {
    Details,
    Tree,
    Kappa,
    /// Звірка зданих раніше квестів з грою.
    Check,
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
    Story(Result<crate::store::Cached<Vec<crate::story::Chapter>>, String>),
    Tracker(squad::TrackerMsg),
    Log(crate::gamelog::LogUpdate),
    MapMeta(Result<Vec<crate::mapview::MapMeta>, String>),
    /// Назви іншою мовою для пошуку: (що, мова, результат).
    Names(Kind, &'static str, Result<Vec<api::NameRow>, String>),
    Update(update::UpdateMsg),
    /// Історія цін з диска: (режим, дані).
    History(String, crate::market::History),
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
    quest_view: QuestView,
    tree: quest_tree::TreeState,

    // Схованка
    selected_station: Option<String>,

    // Мапи
    selected_map: Option<String>,

    // Загін (TarkovTracker)
    tt: squad::TrackerState,

    goons: Dataset<GoonReport>,
    traders: Dataset<api::Trader>,
    bosses: Dataset<api::Boss>,
    crafts: Dataset<api::Craft>,
    barters: Dataset<api::Barter>,
    craft_view: crafts::CraftState,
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
    implied_sig: (String, usize, usize, usize),
    /// Значок у треї (поки він живе, його видно).
    tray: Option<crate::tray::Tray>,
    start_hidden: bool,
    session: session::SessionState,
    intro: intro::Intro,
    settings: settings::SettingsState,
    images: crate::images::ImageCache,
    live: livemap::LiveMapState,
    log: raid::LogState,
    raid: raid::RaidState,
    collect: collect::CollectState,
    upd: update::UpdateState,
    trade: trade::TradeState,
    /// `--screenshot <файл>`: зберегти знімок вікна й закритися (для README).
    shot: Option<(String, bool)>,

    /// Назви предметів і квестів другою мовою (id → рядок для пошуку).
    alt_items: HashMap<String, String>,
    alt_tasks: HashMap<String, String>,
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        theme::apply(&cc.egui_ctx);
        let progress: Progress = store::load_json("progress.json").unwrap_or_default();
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
            quest_view: QuestView::Details,
            tree: Default::default(),
            selected_station: None,
            selected_map: None,
            tt: squad::TrackerState::default(),
            goons: Dataset::from_cache(Kind::Goons, &tag),
            traders: Dataset::from_cache(Kind::Traders, &tag),
            bosses: Dataset::from_cache(Kind::Bosses, &tag),
            crafts: Dataset::from_cache(Kind::Crafts, &tag),
            barters: Dataset::from_cache(Kind::Barters, &tag),
            craft_view: Default::default(),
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
            settings: Default::default(),
            images: Default::default(),
            live: Default::default(),
            log: Default::default(),
            raid: Default::default(),
            collect: Default::default(),
            upd: Default::default(),
            trade: Default::default(),
            shot: None,
            alt_items: HashMap::new(),
            alt_tasks: HashMap::new(),
        };
        i18n::set(Lang::from_code(&app.progress.ui_lang));
        cc.egui_ctx.set_zoom_factor(app.progress.ui_zoom);
        app.session_restore();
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
                "armor" => Tab::Armor,
                "raid" => Tab::Raid,
                "collect" => Tab::Collect,
                "hideout" => Tab::Hideout,
                "maps" => Tab::Maps,
                "squad" => Tab::Squad,
                "stats" => Tab::Stats,
                "crafts" => Tab::Crafts,
                "keys" => Tab::Keys,
                _ => Tab::Prices,
            };
        }
        if let Some(m) = arg("--map") {
            app.selected_map = Some(m);
        }
        app.live.raid = args.iter().any(|a| a == "--raid-screen");
        app.stats.day = arg("--stats-day");
        app.live.view.open_popup = arg("--quest-popup");
        // Для перевірки: мова інтерфейсу на цей запуск і текст у пошуку цін.
        if let Some(l) = arg("--ui-lang") {
            i18n::set(Lang::from_code(&l));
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
        if let Some(q) = arg("--global-search") {
            app.search_preset(&q);
        }
        if let Some(q) = arg("--item") {
            app.selected_item = find(&q, app.items.data.iter().map(|i| (i.id.as_str(), i.short_name.as_str())));
        }
        app.shot = arg("--screenshot").map(|p| (p, false));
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
        if app.tab == Tab::Trade {
            app.trade.selected = app.selected_item.take();
        }
        if let Some(q) = arg("--task") {
            app.selected_task = find(&q, app.tasks.data.iter().map(|t| (t.id.as_str(), t.name.as_str())));
        }
        if args.iter().any(|a| a == "--quest-tree") {
            app.quest_view = QuestView::Tree;
            app.tree.focus = app.selected_task.clone();
        }
        if std::env::args().any(|a| a.starts_with("--verify")) {
            app.quest_view = QuestView::Check;
            app.check_auto = std::env::args().any(|a| a == "--verify-confirm");
        }
        if std::env::args().any(|a| a == "--kappa") {
            app.quest_view = QuestView::Kappa;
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
        // Незавершена звірка й скасування стосуються попереднього режиму гри.
        self.check = Default::default();
        self.stations = Dataset::from_cache(Kind::Hideout, &tag);
        self.maps = Dataset::from_cache(Kind::Maps, &tag);
        self.goons = Dataset::from_cache(Kind::Goons, &tag);
        self.traders = Dataset::from_cache(Kind::Traders, &tag);
        self.bosses = Dataset::from_cache(Kind::Bosses, &tag);
        self.crafts = Dataset::from_cache(Kind::Crafts, &tag);
        self.barters = Dataset::from_cache(Kind::Barters, &tag);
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
        let sig = (mode.clone(), self.tasks.data.len(), count(&self.progress.completed_tasks), count(&self.progress.active_tasks));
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
        if !implied.is_empty() || raised {
            self.progress.save();
        }
        let (done, active) = (count(&self.progress.completed_tasks), count(&self.progress.active_tasks));
        self.implied_sig = (mode, self.tasks.data.len(), done, active);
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
                    }
                }
                Payload::History(mode, h) => self.trade_history_loaded(mode, h),
                Payload::Tasks(r) => self.tasks.apply(r),
                Payload::Hideout(r) => self.stations.apply(r),
                Payload::Maps(r) => self.maps.apply(r),
                Payload::Tracker(m) => self.tracker_apply(m),
                Payload::Goons(r) => self.goons.apply(r),
                Payload::Traders(r) => self.traders.apply(r),
                Payload::Bosses(r) => self.bosses.apply(r),
                Payload::Crafts(r) => self.crafts.apply(r),
                Payload::Barters(r) => self.barters.apply(r),
                Payload::Story(r) => self.story.apply(r),
                Payload::Log(u) => self.apply_log(u),
                Payload::Raids(r) => self.stats_apply(r),
                Payload::MapMeta(r) => self.live.apply_meta(r),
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
                            (Tab::Collect, theme::I_COLLECT, tr("Збір")),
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
                    (tr("Арсенал"), &[(Tab::Ammo, theme::I_AMMO, tr("Набої")), (Tab::Armor, theme::I_SHIELD, tr("Броня"))]),
                ];
                // Пункти меню прокручуються, якщо низьке вікно: інакше нижній блок налазить на них.
                let bottom_h = ctx.data(|d| d.get_temp::<f32>(egui::Id::new("nav_bottom_h"))).unwrap_or(230.0);
                egui::ScrollArea::vertical()
                    .id_salt("nav_scroll")
                    .max_height((ui.available_height() - bottom_h - 8.0).max(60.0))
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
                        if theme::nav_item(ui, self.tab == t, icon, label, compact).clicked() {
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
                    if theme::nav_item(ui, self.tab == Tab::Settings, theme::I_SETTINGS, tr("Налаштування"), compact).clicked() {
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
        let hint = tr("Визначається автоматично: з TarkovTracker (якщо підключено) і з квестів, які гра записує в логи — зданий квест показує, що рівень уже не нижчий за його вимогу, а квести лише для BEAR чи USEC — вашу фракцію. Клік — уточнити у вкладці «Квести».");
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
            self.tab = Tab::Quests;
        }
        // Точний рівень видно на сторінці профілю tarkov.dev. Програма сама туди нічого не
        // надсилає: сторінку відкриває браузер лише після кліку.
        if let Some(aid) = self.log.account_id.clone() {
            let mode = self.log.session_mode.clone().unwrap_or_else(|| self.progress.game_mode.clone());
            let mode = if mode == "pve" { "pve" } else { "regular" };
            let url = format!("https://tarkov.dev/players/{mode}/{aid}");
            let text = if compact {
                theme::I_LINK.to_string()
            } else {
                theme::with_icon(theme::I_LINK, tr("Мій профіль на tarkov.dev"))
            };
            let r = ui
                .add(egui::Button::new(RichText::new(text).size(11.5).color(theme::MUTED)).frame(false))
                .on_hover_text(tr("Відкрити ваш профіль на tarkov.dev у браузері — там видно точний рівень. Номер акаунта взято з логів гри."));
            if r.hovered() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            }
            if r.clicked() {
                let _ = open::that(&url);
            }
        }
    }

    /// Змінити мову інтерфейсу. Повертає мову назв, яку варто поставити разом з нею.
    pub(crate) fn set_ui_lang(&mut self, ctx: &egui::Context, l: Lang) -> Option<&'static str> {
        i18n::set(l);
        self.progress.ui_lang = l.code().to_string();
        ctx.send_viewport_cmd(egui::ViewportCommand::Title(tr("EFT Помічник").into()));
        self.progress.save();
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
                            self.selected_task = Some(id);
                            self.quest_view = QuestView::Details;
                            self.tab = Tab::Quests;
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
                        (flea_w, egui::Align::Max, tr("Барахолка, 24 год")),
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
        for t in self.tasks.data.iter().filter(|t| !self.progress.is_done(&t.id)) {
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
                    if ui.checkbox(&mut self.progress.show_done_quests, tr("Показати виконані")).changed() {
                        self.progress.save();
                    }
                });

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
                let list: Vec<&Task> = self
                    .tasks
                    .data
                    .iter()
                    .filter(|t| quests::for_faction(t, &self.progress))
                    .filter(|t| name_matches(&q, &t.id, &t.name, "", &self.alt_tasks))
                    .filter(|t| self.task_trader.is_empty() || t.trader.name == self.task_trader)
                    .filter(|t| {
                        self.task_map.is_empty()
                            || t.map.as_ref().is_some_and(|m| m.name == self.task_map)
                            || t.objectives
                                .iter()
                                .any(|o| o.maps.iter().any(|m| m.name == self.task_map))
                    })
                    .filter(|t| !self.kappa_only || t.kappa_required)
                    .filter(|t| {
                        match quests::state(t, &self.progress, level) {
                            State::Done => self.progress.show_done_quests,
                            State::Active | State::Available => true,
                            State::Locked => show_all,
                        }
                    })
                    .collect();

                ui.label(theme::small(tf!("Квестів: {}", list.len())));
                if list.is_empty() && !show_all {
                    ui.add_space(6.0);
                    ui.label(theme::muted(tr("Немає доступних квестів. Позначте виконані квести або перемкніться на «Усі».")));
                }
                let progress = &self.progress;
                let selected_task = self.selected_task.clone();
                egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show_rows(ui, 42.0, list.len(), |ui, range| {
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
                                    if matches!(st, State::Done | State::Locked) {
                                        name = name.color(theme::MUTED);
                                    }
                                    ui.add(egui::Label::new(name).truncate());
                                    ui.label(theme::small(if t.min_player_level > 0 {
                                        tf!("{} · рівень {}", t.trader.name, t.min_player_level)
                                    } else {
                                        t.trader.name.clone()
                                    }));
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
                theme::segmented(
                    ui,
                    &mut self.quest_view,
                    &[(QuestView::Details, details.as_str()), (QuestView::Tree, tree.as_str()), (QuestView::Kappa, kappa.as_str())],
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
                            &|id| self.progress.has_key(id),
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
            if matches!(self.quest_view, QuestView::Kappa | QuestView::Check) {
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
            Some(QuestAction::TogglePlan(id)) => {
                if self.progress.raid_picked.contains(&id) {
                    self.progress.raid_picked.retain(|t| *t != id);
                } else {
                    self.progress.raid_picked.push(id);
                }
                self.progress.save();
            }
            Some(QuestAction::ShowOnMap(id, map)) => {
                self.live.view.highlight_task = Some(id.clone());
                self.live.view.open_popup = Some(id);
                self.open_live_map(&map);
            }
            None => {}
        }
    }

    // ------------------------------------------------------------ СХОВАНКА

    fn hideout_tab(&mut self, ui: &mut egui::Ui) {
        egui::Panel::left("stations")
            .resizable(true)
            .default_size(300.0)
            .min_size(240.0)
            .frame(egui::Frame::new().fill(theme::BG).inner_margin(egui::Margin::same(12)))
            .show(ui, |ui| {
                if theme::row(ui, self.selected_station.is_none(), 36.0, |ui| {
                    ui.label(RichText::new(theme::with_icon(theme::I_COLLECT, tr("Усі потрібні предмети"))).family(theme::semibold()));
                })
                .clicked()
                {
                    self.selected_station = None;
                }
                ui.add_space(6.0);
                ui.label(theme::subtitle(tr("Модулі")));
                if self.stations.data.is_empty() {
                    empty_state(ui, self.stations.loading, tr("схованки"));
                    return;
                }
                let mut stations: Vec<&Station> = self.stations.data.iter().collect();
                stations.sort_by(|a, b| a.name.cmp(&b.name));
                egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 2.0;
                        for s in stations {
                            let cur = self.progress.station_level(&s.id);
                            let max = s.max_level();
                            let selected = self.selected_station.as_deref() == Some(s.id.as_str());
                            let resp = theme::row(ui, selected, 32.0, |ui| {
                                let name = RichText::new(&s.name);
                                ui.label(if cur >= max { name.color(theme::MUTED) } else { name });
                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                    if cur >= max {
                                        theme::chip(ui, theme::with_icon(theme::I_CHECK, &format!("{cur}/{max}")), GREEN, theme::GREEN_BG);
                                    } else {
                                        theme::chip(ui, format!("{cur}/{max}"), theme::TEXT, theme::CARD_HI);
                                    }
                                });
                            });
                            if resp.clicked() {
                                self.selected_station = Some(s.id.clone());
                            }
                        }
                    });
            });

        let mut new_level: Option<(String, i64)> = None;
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(theme::PANEL).inner_margin(egui::Margin::same(14)))
            .show(ui, |ui| {
                let station = self
                    .selected_station
                    .as_ref()
                    .and_then(|id| self.stations.data.iter().find(|s| &s.id == id))
                    .cloned();
                match station {
                    Some(s) => {
                        let cur = self.progress.station_level(&s.id);
                        ui.horizontal(|ui| {
                            ui.label(theme::title(&s.name));
                            ui.add_space(12.0);
                            ui.label(theme::muted(tr("Мій рівень:")));
                            let mut lvl = cur;
                            let opts: Vec<(i64, String)> = (0..=s.max_level()).map(|l| (l, l.to_string())).collect();
                            let opts: Vec<(i64, &str)> = opts.iter().map(|(l, s)| (*l, s.as_str())).collect();
                            theme::segmented(ui, &mut lvl, &opts);
                            if lvl != cur {
                                new_level = Some((s.id.clone(), lvl));
                            }
                        });
                        ui.add_space(6.0);
                        egui::ScrollArea::vertical()
                            .auto_shrink([false, false])
                            .show(ui, |ui| {
                                let mut levels: Vec<_> = s.levels.iter().collect();
                                levels.sort_by_key(|l| l.level);
                                for lvl in levels {
                                    station_level_ui(ui, &mut self.images, &s.id, lvl, lvl.level <= cur);
                                    ui.add_space(8.0);
                                }
                            });
                    }
                    None => self.hideout_summary(ui),
                }
            });

        if let Some((id, lvl)) = new_level {
            self.progress.set_station_level(&id, lvl);
            self.progress.save();
        }
    }

    fn hideout_summary(&mut self, ui: &mut egui::Ui) {
        ui.label(theme::title(tr("Що ще потрібно для схованки")));
        ui.label(theme::small(theme::with_icon(
            theme::I_INFO,
            tr("Враховуються лише рівні, вищі за ваш поточний. Рівні вказуються в кожному модулі ліворуч."),
        )));
        ui.add_space(6.0);
        if self.stations.data.is_empty() {
            empty_state(ui, self.stations.loading, tr("схованки"));
            return;
        }

        let mut need: BTreeMap<String, (api::ItemRef, f64)> = BTreeMap::new();
        for s in &self.stations.data {
            let cur = self.progress.station_level(&s.id);
            for lvl in s.levels.iter().filter(|l| l.level > cur) {
                for req in &lvl.item_requirements {
                    let e = need
                        .entry(req.item.id.clone())
                        .or_insert_with(|| (req.item.clone(), 0.0));
                    e.1 += req.count;
                }
            }
        }
        if need.is_empty() {
            theme::empty(ui, theme::I_DONE, tr("Схованку повністю збудовано!"), tr("Більше нічого збирати не потрібно."));
            return;
        }

        let prices: HashMap<&str, &Item> =
            self.items.data.iter().map(|i| (i.id.as_str(), i)).collect();
        let mut rows: Vec<(api::ItemRef, f64, Option<i64>)> = need
            .into_values()
            .map(|(item, count)| {
                let cost = prices
                    .get(item.id.as_str())
                    .and_then(|i| i.buy_cost())
                    .map(|c| (c as f64 * count) as i64);
                (item, count, cost)
            })
            .collect();
        rows.sort_by_key(|r| std::cmp::Reverse(r.2.unwrap_or(0)));
        let total: i64 = rows.iter().filter_map(|r| r.2).sum();

        ui.horizontal(|ui| {
            theme::stat(ui, 220.0, tr("Орієнтовна вартість усього"), RichText::new(fmt_rub(total)).color(GOLD));
            theme::stat(ui, 160.0, tr("Різних предметів"), RichText::new(rows.len().to_string()));
        });
        ui.add_space(6.0);

        let (icon_w, count_w, cost_w) = (40.0, 100.0, 150.0);
        let name_w = (ui.available_width() - icon_w - count_w - cost_w - 3.0 * 8.0 - 24.0).max(180.0);
        theme::header_row(
            ui,
            &[
                (icon_w, egui::Align::Min, ""),
                (name_w, egui::Align::Min, tr("Предмет")),
                (count_w, egui::Align::Max, tr("Кількість")),
                (cost_w, egui::Align::Max, tr("≈ Вартість")),
            ],
        );
        let images = &mut self.images;
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show_rows(ui, 40.0, rows.len(), |ui, range| {
                ui.spacing_mut().item_spacing.y = 2.0;
                for (item, count, cost) in &rows[range] {
                    theme::row(ui, false, 40.0, |ui| {
                        theme::cell(ui, icon_w, egui::Align::Min, |ui| {
                            collect::icon(images, ui, item.icon_link.as_deref(), 32.0)
                        });
                        theme::cell(ui, name_w, egui::Align::Min, |ui| {
                            ui.add(egui::Label::new(&item.name).truncate())
                        });
                        theme::cell(ui, count_w, egui::Align::Max, |ui| {
                            ui.label(RichText::new(format!("×{}", fmt_count(*count))).family(theme::semibold()))
                        });
                        theme::cell(ui, cost_w, egui::Align::Max, |ui| {
                            ui.label(cost.map(fmt_rub).map(RichText::new).unwrap_or_else(|| theme::muted("—")))
                        });
                    });
                }
            });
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
        if self.live.raid
            && let Some(m) = &map
        {
            egui::Panel::right("raid_screen")
                .resizable(true)
                .default_size(400.0)
                .min_size(280.0)
                .frame(egui::Frame::new().fill(theme::BG).inner_margin(egui::Margin::same(12)))
                .show(ui, |ui| self.raid_screen_panel(ui, m));
            egui::CentralPanel::default()
                .frame(egui::Frame::new().fill(theme::PANEL).inner_margin(egui::Margin::same(8)))
                .show(ui, |ui| self.live_map_central(ui, m));
            return;
        }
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

        if let Some(m) = &map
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
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.overlay_logic(ctx);
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.poll(&ctx);
        let ctx = ui.ctx().clone();
        self.images.pump(&ctx);
        self.take_screenshot(&ctx);
        self.session_tick(&ctx);
        self.handle_close(&ctx);
        self.intro_ui(&ctx);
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
            Tab::Armor => self.armor_tab(ui),
            Tab::Quests => self.quests_tab(ui),
            Tab::Raid => self.raid_tab(ui),
            Tab::Collect => self.collect_tab(ui),
            Tab::Hideout => self.hideout_tab(ui),
            Tab::Maps => self.maps_tab(ui),
            Tab::Squad => self.squad_tab(ui),
            Tab::Stats => self.stats_tab(ui),
        }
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
    /// Відкрити мапу з точками квесту: (квест, мапа).
    ShowOnMap(String, String),
    /// Додати квест у план рейду або прибрати з нього.
    TogglePlan(String),
}

/// Що треба для квесту: предмети, ключі й мапи, зібрані з усіх цілей.
#[derive(Default)]
struct QuestNeeds {
    /// (предмет, скільки, FIR, що зробити, інші варіанти)
    items: Vec<(api::ItemRef, i64, bool, &'static str, usize)>,
    /// Взаємозамінні ключі для однієї цілі.
    keys: Vec<Vec<api::ItemRef>>,
    /// (id, назва, точок на мапі)
    maps: Vec<(String, String, usize)>,
}

fn quest_needs(task: &Task) -> QuestNeeds {
    let mut n = QuestNeeds::default();
    let add = |n: &mut QuestNeeds, i: &api::ItemRef, count: i64, fir: bool, what: &'static str, alts: usize| {
        if let Some(e) = n.items.iter_mut().find(|e| e.0.id == i.id && e.3 == what) {
            e.1 += count.max(1);
            e.2 |= fir;
        } else {
            n.items.push((i.clone(), count.max(1), fir, what, alts));
        }
    };
    for o in task.objectives.iter().filter(|o| !o.optional) {
        match o.r#type.as_str() {
            "giveItem" => {
                if let Some(i) = o.items().next() {
                    add(&mut n, i, o.count, o.found_in_raid, "здати", o.items().count() - 1);
                }
            }
            "plantItem" => {
                if let Some(i) = o.items().next() {
                    add(&mut n, i, o.count, false, "закласти", o.items().count() - 1);
                }
            }
            "mark" => {
                if let Some(i) = &o.marker_item {
                    add(&mut n, i, 1, false, "позначити", 0);
                }
            }
            "useItem" => {
                if let Some(i) = o.use_any.iter().flatten().next() {
                    add(&mut n, i, o.count, false, "використати", o.use_any.iter().flatten().count() - 1);
                }
            }
            "findQuestItem" => {
                if let Some(i) = &o.quest_item {
                    add(&mut n, i, o.count, false, "знайти", 0);
                }
            }
            _ => {}
        }
        for opt in o.key_options() {
            let mut ids: Vec<&str> = opt.iter().map(|k| k.id.as_str()).collect();
            ids.sort();
            let seen = n.keys.iter().any(|k| {
                let mut o: Vec<&str> = k.iter().map(|k| k.id.as_str()).collect();
                o.sort();
                o == ids
            });
            if !seen {
                n.keys.push(opt.into_iter().cloned().collect());
            }
        }
    }
    let mut maps: Vec<&api::Named> = task.map.iter().collect();
    for o in &task.objectives {
        maps.extend(o.maps.iter());
    }
    for m in maps {
        if !n.maps.iter().any(|(id, _, _)| *id == m.id) {
            let pts = task.objectives.iter().map(|o| o.points_on(&m.id).len()).sum();
            n.maps.push((m.id.clone(), m.name.clone(), pts));
        }
    }
    n
}

/// Піктограма, колір і підказка для стану квесту.
fn state_look(st: State) -> (&'static str, Color32, &'static str) {
    match st {
        State::Done => (theme::I_DONE, GREEN, tr("Виконано")),
        State::Active => (theme::I_DOT, GOLD, tr("Прийнято")),
        State::Available => (theme::I_DOT, theme::BLUE, tr("Доступний")),
        State::Locked => (theme::I_LOCK, theme::MUTED, tr("Ще недоступний")),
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
                theme::stat(ui, half, tr("Барахолка, 24 год"), RichText::new(opt(item.flea())).color(GOLD));
                let trader = item.best_trader();
                theme::stat(
                    ui,
                    half,
                    &format!("{}{}", tr("Торговцю"), trader.map(|p| format!(" · {}", p.vendor.name)).unwrap_or_default()),
                    RichText::new(opt(trader.and_then(|p| p.price_rub))),
                );
            });
            ui.horizontal(|ui| {
                theme::stat(ui, half, tr("За слот"), RichText::new(fmt_rub(item.per_slot())));
                let (txt, col) = match item.change_last48h_percent {
                    Some(c) if c.abs() > 0.05 => (format!("{c:+.1}%"), if c > 0.0 { GREEN } else { RED }),
                    _ => ("—".into(), theme::TEXT),
                };
                theme::stat(ui, half, tr("Зміна за 48 год"), RichText::new(txt).color(col));
            });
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
                let _ = open::that(w);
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
fn task_buttons(ui: &mut egui::Ui, task: &Task, done: bool, in_plan: bool, action: &mut Option<QuestAction>) {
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
    if !done {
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
    has_key: &dyn Fn(&str) -> bool,
    in_plan: bool,
    // Вузька панель у дереві: кнопки під назвою, ланцюжок видно на самому дереві.
    compact: bool,
) -> Option<QuestAction> {
    let done = state == State::Done;
    let mut action = None;
    egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
        theme::card(ui, |ui| {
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
                if !compact {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        task_buttons(ui, task, done, in_plan, &mut action);
                    });
                }
            });
            if compact {
                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| task_buttons(ui, task, done, in_plan, &mut action));
            }
            if !done || task.kappa_required || task.lightkeeper_required {
            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                match state {
                    State::Active => {
                        theme::chip(ui, theme::with_icon(theme::I_DOT, tr("Прийнято")), GOLD, theme::ACCENT_BG);
                    }
                    State::Available => {
                        theme::chip(ui, theme::with_icon(theme::I_DOT, tr("Доступний")), theme::BLUE, theme::BLUE_BG);
                    }
                    State::Locked => {
                        let chip = theme::chip(ui, theme::with_icon(theme::I_LOCK, tr("Ще недоступний")), theme::MUTED, theme::CARD_HI);
                        if task.story_gated {
                            chip.on_hover_text(tr("Цей квест відкривається з сюжетним прогресом гри. Він стане доступним тут, щойно ви візьмете його в грі."));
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

        let needs = quest_needs(task);
        ui.add_space(8.0);
        theme::section(ui, theme::I_COLLECT, tr("Що потрібно"), |ui| {
            if needs.items.is_empty() && needs.keys.is_empty() && needs.maps.is_empty() {
                ui.label(theme::muted(tr("Нічого особливого: дивіться цілі нижче.")));
            }
            if !needs.maps.is_empty() {
                ui.label(theme::small(tr("Де")));
                for (id, name, pts) in &needs.maps {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(theme::with_icon(theme::I_MAPS, name)).family(theme::semibold()));
                        ui.label(theme::small(if *pts > 0 { tf!("точок: {}", pts) } else { tr("без точок на мапі").into() }));
                        if ui.button(tr("Показати на мапі")).clicked() {
                            action = Some(QuestAction::ShowOnMap(task.id.clone(), id.clone()));
                        }
                    });
                }
                ui.add_space(4.0);
            }
            if !needs.items.is_empty() {
                ui.label(theme::small(tr("Предмети")));
                for (item, count, fir, what, alts) in &needs.items {
                    ui.horizontal(|ui| {
                        collect::icon(images, ui, item.icon_link.as_deref(), 28.0);
                        ui.add(egui::Label::new(&item.name).wrap());
                        ui.label(RichText::new(format!("×{}", fmt_count(*count as f64))).color(GOLD));
                        if *fir {
                            theme::chip(ui, "FIR", GOLD, theme::ACCENT_BG);
                        }
                        ui.label(theme::small(tr(what)));
                        if *alts > 0 {
                            ui.label(theme::small(tf!("або ще {} варіантів", alts)));
                        }
                    });
                }
                ui.add_space(4.0);
            }
            if !needs.keys.is_empty() {
                ui.label(theme::small(tr("Ключі")));
                for opt in &needs.keys {
                    ui.horizontal_wrapped(|ui| {
                        for (i, k) in opt.iter().enumerate() {
                            if i > 0 {
                                ui.label(theme::small(tr("або")));
                            }
                            collect::icon(images, ui, k.icon_link.as_deref(), 28.0);
                            ui.label(&k.name);
                            if has_key(&k.id) {
                                theme::chip(ui, theme::with_icon(theme::I_DONE, tr("є")), GREEN, theme::GREEN_BG);
                            }
                        }
                    });
                }
            }
        });

        ui.add_space(8.0);
        theme::section(ui, theme::I_TARGET, tr("Завдання"), |ui| {
            for o in &task.objectives {
                ui.horizontal(|ui| {
                    let first = o
                        .items()
                        .next()
                        .or(o.marker_item.as_ref())
                        .or(o.quest_item.as_ref())
                        .or_else(|| o.use_any.iter().flatten().next());
                    match first.and_then(|i| i.icon_link.as_deref()) {
                        Some(url) => collect::icon(images, ui, Some(url), 30.0),
                        None => {
                            ui.add_sized([30.0, 20.0], egui::Label::new(RichText::new(theme::I_CHEVRON).color(theme::MUTED).size(11.0)));
                        }
                    }
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 1.0;
                        let mut d = RichText::new(&o.description);
                        if o.optional {
                            d = d.color(theme::MUTED);
                        }
                        ui.add(egui::Label::new(d).wrap());
                        let mut meta: Vec<String> = Vec::new();
                        if o.optional {
                            meta.push(tr("необов'язково").into());
                        }
                        if o.found_in_raid {
                            meta.push(tr("знайдене в рейді").into());
                        }
                        if !o.maps.is_empty() {
                            let names: Vec<&str> = o.maps.iter().map(|m| m.name.as_str()).collect();
                            meta.push(names.join(", "));
                        }
                        if !meta.is_empty() {
                            ui.label(theme::small(meta.join(" · ")));
                        }
                    });
                });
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
                    if task.story_gated {
                        cols[0].label(RichText::new(theme::with_icon(theme::I_BOOK, tr("сюжетний прогрес у грі"))).color(theme::BLUE))
                            .on_hover_text(tr("Квест видає гра під час проходження сюжету, а не після іншого квесту."));
                    }
                    if task.task_requirements.is_empty() && task.min_player_level <= 1 && !task.story_gated {
                        cols[0].label(theme::muted(tr("нічого, доступний одразу")));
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
                let _ = open::that(w);
            }
        }
    });
    action
}

fn station_level_ui(
    ui: &mut egui::Ui,
    images: &mut crate::images::ImageCache,
    station_id: &str,
    lvl: &api::StationLevel,
    built: bool,
) {
    theme::card(ui, |ui| {
        let title = if built {
            theme::subtitle(theme::with_icon(theme::I_DONE, &tf!("Рівень {} · збудовано", lvl.level))).color(GREEN)
        } else {
            theme::subtitle(tf!("Рівень {}", lvl.level))
        };
        egui::CollapsingHeader::new(title)
            .id_salt(format!("{station_id}_{}", lvl.level))
            .default_open(!built)
            .show(ui, |ui| {
                ui.label(theme::small(theme::with_icon(
                    theme::I_CLOCK,
                    &tf!("Будівництво: {}", fmt_duration(lvl.construction_time)),
                )));
                if !lvl.item_requirements.is_empty() {
                    ui.add_space(4.0);
                    // Плитки однакової ширини, рядками: рамки самі на новий рядок не переносяться.
                    const TILE_W: f32 = 210.0;
                    let gap = ui.spacing().item_spacing.x;
                    let per_row = (((ui.available_width() + gap) / (TILE_W + gap)).floor() as usize).max(1);
                    for chunk in lvl.item_requirements.chunks(per_row) {
                    ui.horizontal(|ui| {
                        for r in chunk {
                            egui::Frame::new()
                                .fill(theme::CARD_HI)
                                .stroke(egui::Stroke::new(1.0, theme::GRID))
                                .corner_radius(theme::R)
                                .inner_margin(egui::Margin::symmetric(8, 4))
                                .show(ui, |ui| {
                                    ui.set_width(TILE_W - 16.0);
                                    ui.horizontal(|ui| {
                                        collect::icon(images, ui, r.item.icon_link.as_deref(), 30.0);
                                        ui.vertical(|ui| {
                                            ui.spacing_mut().item_spacing.y = 0.0;
                                            ui.add(egui::Label::new(&r.item.name).truncate()).on_hover_text(&r.item.name);
                                            ui.horizontal(|ui| {
                                                ui.label(RichText::new(format!("×{}", fmt_count(r.count))).color(GOLD));
                                                if r.found_in_raid() {
                                                    theme::chip(ui, "FIR", GOLD, theme::ACCENT_BG);
                                                }
                                            });
                                        });
                                    });
                                });
                        }
                    });
                    }
                }
                let mut reqs: Vec<String> = Vec::new();
                for r in &lvl.station_level_requirements {
                    reqs.push(format!("{}  {}", theme::I_HIDEOUT, tf!("{} рів. {}", r.station.name, r.level)));
                }
                for r in &lvl.trader_requirements {
                    reqs.push(format!("{}  {} LL{}", theme::I_SQUAD, r.trader.name, r.level));
                }
                for r in &lvl.skill_requirements {
                    reqs.push(format!("{}  {}", theme::I_TARGET, tf!("{} рів. {}", r.name, r.level)));
                }
                if !reqs.is_empty() {
                    ui.add_space(4.0);
                    ui.horizontal_wrapped(|ui| {
                        ui.label(theme::small(tr("Вимоги:")));
                        for r in reqs {
                            theme::chip(ui, r.replace("  ", " ").trim().to_string(), theme::TEXT, theme::CARD_HI);
                        }
                    });
                }
                if !lvl.description.is_empty() {
                    ui.add_space(4.0);
                    ui.label(theme::small(&lvl.description));
                }
            });
    });
}

pub(crate) fn map_details(ui: &mut egui::Ui, m: &MapInfo) {
    egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
        ui.heading(RichText::new(&m.name).strong());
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
                ui.hyperlink_to("Wiki", w);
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
                    col.label(format!("• {n}"));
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

fn fmt_count(c: f64) -> String {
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
fn name_matches(q: &str, id: &str, name: &str, short: &str, alt: &HashMap<String, String>) -> bool {
    q.is_empty()
        || fold(name).contains(q)
        || fold(short).contains(q)
        || alt.get(id).is_some_and(|a| a.contains(q))
}
