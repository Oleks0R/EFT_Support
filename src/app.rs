//! Інтерфейс помічника: вкладки «Ціни», «Квести», «Схованка», «Мапи», «Загін».

mod collect;
mod livemap;
mod raid;
mod squad;
mod update;

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::mpsc::{Receiver, Sender, channel};

use eframe::egui::{self, Color32, RichText};
use serde::Serialize;
use serde::de::DeserializeOwned;

use crate::api::{self, GoonReport, Item, Kind, MapInfo, Station, Task};
use crate::store::{self, Cached, Progress};

const GREEN: Color32 = Color32::from_rgb(110, 200, 120);
const RED: Color32 = Color32::from_rgb(230, 95, 85);
const GOLD: Color32 = Color32::from_rgb(220, 185, 90);
const MAX_ROWS: usize = 400;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tab {
    Prices,
    Quests,
    Raid,
    Collect,
    Hideout,
    Maps,
    Squad,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ItemSort {
    Name,
    Flea,
    Trader,
    PerSlot,
}

impl ItemSort {
    fn label(self) -> &'static str {
        match self {
            ItemSort::Name => "за назвою",
            ItemSort::Flea => "ціна на барахолці",
            ItemSort::Trader => "ціна у торговця",
            ItemSort::PerSlot => "₽ за слот",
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
    Tracker(squad::TrackerMsg),
    Log(crate::gamelog::LogUpdate),
    MapMeta(Result<Vec<crate::mapview::MapMeta>, String>),
    Update(update::UpdateMsg),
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
    hide_done: bool,
    selected_task: Option<String>,

    // Схованка
    selected_station: Option<String>,

    // Мапи
    selected_map: Option<String>,

    // Загін (TarkovTracker)
    tt: squad::TrackerState,

    goons: Dataset<GoonReport>,
    images: crate::images::ImageCache,
    live: livemap::LiveMapState,
    log: raid::LogState,
    raid: raid::RaidState,
    collect: collect::CollectState,
    upd: update::UpdateState,
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        setup_fonts(&cc.egui_ctx);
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
            hide_done: false,
            selected_task: None,
            selected_station: None,
            selected_map: None,
            tt: squad::TrackerState::default(),
            goons: Dataset::from_cache(Kind::Goons, &tag),
            images: Default::default(),
            live: Default::default(),
            log: Default::default(),
            raid: Default::default(),
            collect: Default::default(),
            upd: Default::default(),
        };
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
                "raid" => Tab::Raid,
                "collect" => Tab::Collect,
                "hideout" => Tab::Hideout,
                "maps" => Tab::Maps,
                "squad" => Tab::Squad,
                _ => Tab::Prices,
            };
        }
        app.selected_map = arg("--map");
        app
    }

    fn tag(&self) -> String {
        format!("{}_{}", self.progress.lang, api::api_mode(&self.progress.game_mode))
    }

    fn any_loading(&self) -> bool {
        self.items.loading || self.tasks.loading || self.stations.loading || self.maps.loading
    }

    fn reload_caches(&mut self) {
        let tag = self.tag();
        self.items = Dataset::from_cache(Kind::Items, &tag);
        self.tasks = Dataset::from_cache(Kind::Tasks, &tag);
        self.stations = Dataset::from_cache(Kind::Hideout, &tag);
        self.maps = Dataset::from_cache(Kind::Maps, &tag);
        self.goons = Dataset::from_cache(Kind::Goons, &tag);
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
    }

    fn poll(&mut self, ctx: &egui::Context) {
        let tag = self.tag();
        while let Ok(msg) = self.rx.try_recv() {
            if !msg.tag.is_empty() && msg.tag != tag {
                continue; // відповідь для іншої мови/режиму — ігноруємо
            }
            match msg.payload {
                Payload::Items(r) => self.items.apply(r),
                Payload::Tasks(r) => self.tasks.apply(r),
                Payload::Hideout(r) => self.stations.apply(r),
                Payload::Maps(r) => self.maps.apply(r),
                Payload::Tracker(m) => self.tracker_apply(m),
                Payload::Goons(r) => self.goons.apply(r),
                Payload::Log(u) => self.apply_log(u),
                Payload::MapMeta(r) => self.live.apply_meta(r),
                Payload::Update(m) => self.update_apply(ctx, m),
            }
        }
    }

    // ------------------------------------------------------------ верхня панель

    fn top_bar(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        let mut do_refresh = false;
        let mut settings_changed = false;

        egui::Panel::top("top").show(ui, |ui| {
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.label(RichText::new("EFT Помічник").strong().size(20.0).color(GOLD));
                ui.separator();
                ui.selectable_value(&mut self.tab, Tab::Prices, RichText::new("Ціни").size(16.0));
                ui.selectable_value(&mut self.tab, Tab::Quests, RichText::new("Квести").size(16.0));
                ui.selectable_value(&mut self.tab, Tab::Raid, RichText::new("Рейд").size(16.0));
                ui.selectable_value(&mut self.tab, Tab::Collect, RichText::new("Збір").size(16.0));
                ui.selectable_value(&mut self.tab, Tab::Hideout, RichText::new("Схованка").size(16.0));
                ui.selectable_value(&mut self.tab, Tab::Maps, RichText::new("Мапи").size(16.0));
                ui.selectable_value(&mut self.tab, Tab::Squad, RichText::new("Загін").size(16.0));

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let loading = self.any_loading();
                    if ui
                        .add_enabled(!loading, egui::Button::new("Оновити дані"))
                        .clicked()
                    {
                        do_refresh = true;
                    }
                    self.update_widget(ui);

                    let mut lang = self.progress.lang.clone();
                    egui::ComboBox::from_id_salt("lang")
                        .selected_text(if lang == "ru" { "Дані: RU" } else { "Дані: EN" })
                        .show_ui(ui, |ui| {
                            ui.selectable_value(&mut lang, "en".to_string(), "English");
                            ui.selectable_value(&mut lang, "ru".to_string(), "Русский");
                        });

                    let mut mode = self.progress.game_mode.clone();
                    egui::ComboBox::from_id_salt("mode")
                        .selected_text(match mode.as_str() { "pve" => "PvE", "seasonal" => "Сезон", _ => "PvP" })
                        .show_ui(ui, |ui| {
                            ui.selectable_value(&mut mode, "regular".to_string(), "PvP");
                            ui.selectable_value(&mut mode, "pve".to_string(), "PvE");
                            ui.selectable_value(&mut mode, "seasonal".to_string(), "Сезон");
                        });

                    if lang != self.progress.lang || mode != self.progress.game_mode {
                        self.progress.lang = lang;
                        self.progress.game_mode = mode;
                        settings_changed = true;
                    }

                    if loading {
                        ui.spinner();
                        ui.label("Завантаження…");
                    } else if let Some(t) = self.items.fetched_at {
                        ui.weak(format!("оновлено {}", ago(t)));
                    }
                });
            });

            let errors: Vec<(&str, &String)> = [
                ("ціни", self.items.error.as_ref()),
                ("квести", self.tasks.error.as_ref()),
                ("схованка", self.stations.error.as_ref()),
                ("мапи", self.maps.error.as_ref()),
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
                    .join("\n");
                ui.colored_label(
                    RED,
                    format!(
                        "Не вдалося оновити ({}) — показано збережені дані, якщо вони є. Наведіть, щоб побачити деталі.",
                        names.join(", ")
                    ),
                )
                .on_hover_text(details);
            }
            ui.add_space(2.0);
        });

        if settings_changed {
            self.progress.save();
            self.reload_caches();
            self.tt = squad::TrackerState::default();
            self.tracker_connect(&ctx);
            do_refresh = true;
        }
        if do_refresh {
            self.refresh(&ctx);
        }
    }

    // ------------------------------------------------------------ ЦІНИ

    fn prices_tab(&mut self, ui: &mut egui::Ui) {
        if let Some(id) = self.selected_item.clone() {
            let mut close = false;
            if let Some(item) = self.items.data.iter().find(|i| i.id == id) {
                egui::Panel::right("item_details")
                    .resizable(true)
                    .default_size(380.0)
                    .show(ui, |ui| {
                        close = item_details(ui, item);
                    });
            } else {
                close = true;
            }
            if close {
                self.selected_item = None;
            }
        }

        let mut clicked: Option<String> = None;
        egui::CentralPanel::default().show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label("Пошук:");
                ui.add(
                    egui::TextEdit::singleline(&mut self.item_query)
                        .hint_text("назва або скорочення, напр. LEDX, Salewa")
                        .desired_width(320.0),
                );
                ui.label("Сортування:");
                egui::ComboBox::from_id_salt("item_sort")
                    .selected_text(self.item_sort.label())
                    .show_ui(ui, |ui| {
                        for s in [ItemSort::Flea, ItemSort::Trader, ItemSort::PerSlot, ItemSort::Name] {
                            ui.selectable_value(&mut self.item_sort, s, s.label());
                        }
                    });
            });
            ui.separator();

            if self.items.data.is_empty() {
                empty_state(ui, self.items.loading, "цін");
                return;
            }

            let q = self.item_query.trim().to_lowercase();
            let mut list: Vec<&Item> = self
                .items
                .data
                .iter()
                .filter(|i| {
                    q.is_empty()
                        || i.name.to_lowercase().contains(&q)
                        || i.short_name.to_lowercase().contains(&q)
                })
                .collect();
            match self.item_sort {
                ItemSort::Name => list.sort_by(|a, b| a.name.cmp(&b.name)),
                ItemSort::Flea => list.sort_by_key(|i| std::cmp::Reverse(i.flea().unwrap_or(0))),
                ItemSort::Trader => list.sort_by_key(|i| {
                    std::cmp::Reverse(i.best_trader().and_then(|p| p.price_rub).unwrap_or(0))
                }),
                ItemSort::PerSlot => list.sort_by_key(|i| std::cmp::Reverse(i.per_slot())),
            }

            let total = list.len();
            ui.weak(if total > MAX_ROWS {
                format!("Знайдено {total}, показано перші {MAX_ROWS}. Уточніть пошук.")
            } else {
                format!("Знайдено: {total}")
            });

            egui::ScrollArea::vertical()
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    egui::Grid::new("items_grid")
                        .striped(true)
                        .num_columns(6)
                        .spacing([18.0, 6.0])
                        .show(ui, |ui| {
                            for h in ["Предмет", "Барахолка (24г)", "Зміна 48г", "Найкращий торговець", "₽ / слот", "Розмір"] {
                                ui.label(RichText::new(h).strong());
                            }
                            ui.end_row();

                            for item in list.iter().take(MAX_ROWS) {
                                let text = format!("{}  ({})", item.name, item.short_name);
                                if ui.link(text).clicked() {
                                    clicked = Some(item.id.clone());
                                }
                                ui.label(item.flea().map(fmt_rub).unwrap_or_else(|| "—".into()));
                                match item.change_last48h_percent {
                                    Some(c) if c.abs() > 0.01 => {
                                        let color = if c > 0.0 { GREEN } else { RED };
                                        ui.colored_label(color, format!("{c:+.1}%"));
                                    }
                                    _ => {
                                        ui.weak("—");
                                    }
                                }
                                match item.best_trader() {
                                    Some(p) => ui.label(format!(
                                        "{} — {}",
                                        p.vendor.name,
                                        fmt_rub(p.price_rub.unwrap_or(0))
                                    )),
                                    None => ui.weak("—"),
                                };
                                ui.label(fmt_rub(item.per_slot()));
                                ui.weak(format!("{}×{}", item.width, item.height));
                                ui.end_row();
                            }
                        });
                });
        });
        if clicked.is_some() {
            self.selected_item = clicked;
        }
    }

    // ------------------------------------------------------------ КВЕСТИ

    fn quests_tab(&mut self, ui: &mut egui::Ui) {
        let mut clicked: Option<String> = None;

        egui::Panel::left("quest_list")
            .resizable(true)
            .default_size(400.0)
            .show(ui, |ui| {
                ui.add_space(4.0);
                ui.add(
                    egui::TextEdit::singleline(&mut self.task_query)
                        .hint_text("Пошук квесту…")
                        .desired_width(f32::INFINITY),
                );

                let mut traders: Vec<&str> = Vec::new();
                let mut maps: BTreeSet<&str> = BTreeSet::new();
                for t in &self.tasks.data {
                    if !t.trader.name.is_empty() && !traders.contains(&t.trader.name.as_str()) {
                        traders.push(&t.trader.name);
                    }
                    if let Some(m) = &t.map {
                        maps.insert(&m.name);
                    }
                }

                ui.horizontal(|ui| {
                    egui::ComboBox::from_id_salt("trader")
                        .selected_text(if self.task_trader.is_empty() {
                            "Усі торговці"
                        } else {
                            &self.task_trader
                        })
                        .show_ui(ui, |ui| {
                            ui.selectable_value(&mut self.task_trader, String::new(), "Усі торговці");
                            for t in &traders {
                                ui.selectable_value(&mut self.task_trader, t.to_string(), *t);
                            }
                        });
                    egui::ComboBox::from_id_salt("task_map")
                        .selected_text(if self.task_map.is_empty() {
                            "Усі мапи"
                        } else {
                            &self.task_map
                        })
                        .show_ui(ui, |ui| {
                            ui.selectable_value(&mut self.task_map, String::new(), "Усі мапи");
                            for m in &maps {
                                ui.selectable_value(&mut self.task_map, m.to_string(), *m);
                            }
                        });
                });
                ui.horizontal(|ui| {
                    ui.checkbox(&mut self.kappa_only, "Тільки для Kappa");
                    ui.checkbox(&mut self.hide_done, "Сховати виконані");
                });

                let kappa_total = self.tasks.data.iter().filter(|t| t.kappa_required).count();
                let kappa_done = self
                    .tasks
                    .data
                    .iter()
                    .filter(|t| t.kappa_required && self.progress.is_done(&t.id))
                    .count();
                let all_done = self
                    .tasks
                    .data
                    .iter()
                    .filter(|t| self.progress.is_done(&t.id))
                    .count();
                if kappa_total > 0 {
                    ui.add(
                        egui::ProgressBar::new(kappa_done as f32 / kappa_total as f32)
                            .text(format!("Kappa: {kappa_done}/{kappa_total}  ·  усього виконано {all_done}")),
                    );
                }
                ui.separator();

                if self.tasks.data.is_empty() {
                    empty_state(ui, self.tasks.loading, "квестів");
                    return;
                }

                let q = self.task_query.trim().to_lowercase();
                let list: Vec<&Task> = self
                    .tasks
                    .data
                    .iter()
                    .filter(|t| q.is_empty() || t.name.to_lowercase().contains(&q))
                    .filter(|t| self.task_trader.is_empty() || t.trader.name == self.task_trader)
                    .filter(|t| {
                        self.task_map.is_empty()
                            || t.map.as_ref().is_some_and(|m| m.name == self.task_map)
                            || t.objectives
                                .iter()
                                .any(|o| o.maps.iter().any(|m| m.name == self.task_map))
                    })
                    .filter(|t| !self.kappa_only || t.kappa_required)
                    .filter(|t| !self.hide_done || !self.progress.is_done(&t.id))
                    .collect();

                ui.weak(format!("Квестів: {}", list.len()));
                egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        for t in list {
                            let done = self.progress.is_done(&t.id);
                            let active = !done && self.progress.is_active(&t.id);
                            let mut text = RichText::new(format!(
                                "{}{}   · {} · рів. {}",
                                if done { "✔ " } else if active { "● " } else { "" },
                                t.name,
                                t.trader.name,
                                t.min_player_level
                            ));
                            if done {
                                text = text.color(GREEN);
                            } else if t.kappa_required {
                                text = text.color(GOLD);
                            }
                            let selected = self.selected_task.as_deref() == Some(t.id.as_str());
                            if ui.selectable_label(selected, text).clicked() {
                                clicked = Some(t.id.clone());
                            }
                        }
                    });
            });

        let mut action: Option<QuestAction> = None;
        egui::CentralPanel::default().show(ui, |ui| {
            let task = self
                .selected_task
                .as_ref()
                .and_then(|id| self.tasks.data.iter().find(|t| &t.id == id));
            match task {
                Some(task) => {
                    let squad = self.squad_statuses(&task.id);
                    action = task_details(ui, task, &self.tasks.data, self.progress.is_done(&task.id), self.progress.is_active(&task.id), &squad);
                }
                None => {
                    ui.centered_and_justified(|ui| {
                        ui.weak("Оберіть квест у списку ліворуч");
                    });
                }
            }
        });

        if clicked.is_some() {
            self.selected_task = clicked;
        }
        match action {
            Some(QuestAction::Select(id)) => self.selected_task = Some(id),
            Some(QuestAction::SetDone(id, done)) => {
                self.progress.set_done(&id, done);
                self.progress.save();
                self.tracker_write(ui.ctx(), &id, done);
            }
            None => {}
        }
    }

    // ------------------------------------------------------------ СХОВАНКА

    fn hideout_tab(&mut self, ui: &mut egui::Ui) {
        egui::Panel::left("stations")
            .resizable(true)
            .default_size(300.0)
            .show(ui, |ui| {
                ui.add_space(4.0);
                if ui
                    .selectable_label(
                        self.selected_station.is_none(),
                        RichText::new("Усі потрібні предмети").strong(),
                    )
                    .clicked()
                {
                    self.selected_station = None;
                }
                ui.separator();
                if self.stations.data.is_empty() {
                    empty_state(ui, self.stations.loading, "схованки");
                    return;
                }
                let mut stations: Vec<&Station> = self.stations.data.iter().collect();
                stations.sort_by(|a, b| a.name.cmp(&b.name));
                egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        for s in stations {
                            let cur = self.progress.station_level(&s.id);
                            let max = s.max_level();
                            let mut text = RichText::new(format!("{}   {cur}/{max}", s.name));
                            if cur >= max {
                                text = text.color(GREEN);
                            }
                            let selected = self.selected_station.as_deref() == Some(s.id.as_str());
                            if ui.selectable_label(selected, text).clicked() {
                                self.selected_station = Some(s.id.clone());
                            }
                        }
                    });
            });

        let mut new_level: Option<(String, i64)> = None;
        egui::CentralPanel::default().show(ui, |ui| {
            let station = self
                .selected_station
                .as_ref()
                .and_then(|id| self.stations.data.iter().find(|s| &s.id == id));
            match station {
                Some(s) => {
                    let cur = self.progress.station_level(&s.id);
                    ui.heading(RichText::new(&s.name).strong());
                    ui.horizontal(|ui| {
                        ui.label("Мій поточний рівень:");
                        let mut lvl = cur;
                        egui::ComboBox::from_id_salt("station_level")
                            .selected_text(lvl.to_string())
                            .show_ui(ui, |ui| {
                                for l in 0..=s.max_level() {
                                    ui.selectable_value(&mut lvl, l, l.to_string());
                                }
                            });
                        if lvl != cur {
                            new_level = Some((s.id.clone(), lvl));
                        }
                    });
                    ui.separator();
                    egui::ScrollArea::vertical()
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            let mut levels: Vec<_> = s.levels.iter().collect();
                            levels.sort_by_key(|l| l.level);
                            for lvl in levels {
                                station_level_ui(ui, &s.id, lvl, lvl.level <= cur);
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

    fn hideout_summary(&self, ui: &mut egui::Ui) {
        ui.heading("Що ще потрібно зібрати для схованки");
        ui.weak("Враховуються лише рівні, вищі за ваш поточний (вкажіть рівні у кожному модулі ліворуч).");
        ui.separator();
        if self.stations.data.is_empty() {
            empty_state(ui, self.stations.loading, "схованки");
            return;
        }

        let mut need: BTreeMap<String, (String, f64)> = BTreeMap::new();
        for s in &self.stations.data {
            let cur = self.progress.station_level(&s.id);
            for lvl in s.levels.iter().filter(|l| l.level > cur) {
                for req in &lvl.item_requirements {
                    let e = need
                        .entry(req.item.id.clone())
                        .or_insert_with(|| (req.item.name.clone(), 0.0));
                    e.1 += req.count;
                }
            }
        }
        if need.is_empty() {
            ui.colored_label(GREEN, "Схованку повністю збудовано!");
            return;
        }

        let prices: HashMap<&str, &Item> =
            self.items.data.iter().map(|i| (i.id.as_str(), i)).collect();
        let mut rows: Vec<(&String, f64, Option<i64>)> = need
            .iter()
            .map(|(id, (name, count))| {
                let cost = prices
                    .get(id.as_str())
                    .and_then(|i| i.buy_cost())
                    .map(|c| (c as f64 * count) as i64);
                (name, *count, cost)
            })
            .collect();
        rows.sort_by_key(|r| std::cmp::Reverse(r.2.unwrap_or(0)));
        let total: i64 = rows.iter().filter_map(|r| r.2).sum();

        ui.label(
            RichText::new(format!("Орієнтовна вартість усього: {}", fmt_rub(total)))
                .strong()
                .color(GOLD),
        );
        ui.add_space(4.0);
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                egui::Grid::new("hideout_need")
                    .striped(true)
                    .num_columns(3)
                    .spacing([24.0, 6.0])
                    .show(ui, |ui| {
                        ui.label(RichText::new("Предмет").strong());
                        ui.label(RichText::new("Кількість").strong());
                        ui.label(RichText::new("≈ Вартість").strong());
                        ui.end_row();
                        for (name, count, cost) in rows {
                            ui.label(name);
                            ui.label(fmt_count(count));
                            ui.label(cost.map(fmt_rub).unwrap_or_else(|| "—".into()));
                            ui.end_row();
                        }
                    });
            });
    }

    // ------------------------------------------------------------ МАПИ

    fn maps_tab(&mut self, ui: &mut egui::Ui) {
        let all_maps: Vec<MapInfo> = if self.maps.data.is_empty() {
            self.live.fallback_maps()
        } else {
            self.maps.data.clone()
        };
        egui::Panel::left("maps_list")
            .resizable(true)
            .default_size(240.0)
            .show(ui, |ui| {
                ui.add_space(4.0);
                if all_maps.is_empty() {
                    empty_state(ui, self.maps.loading, "мап");
                    return;
                }
                if self.maps.data.is_empty() {
                    ui.weak("API недоступне: показано лише мапи без виходів і квестів.");
                }
                let mut maps: Vec<&MapInfo> = all_maps.iter().collect();
                maps.sort_by(|a, b| a.name.cmp(&b.name));
                egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        for m in maps {
                            let selected = self.selected_map.as_deref() == Some(m.id.as_str());
                            if ui
                                .selectable_label(selected, RichText::new(&m.name).size(16.0))
                                .clicked()
                            {
                                self.selected_map = Some(m.id.clone());
                            }
                        }
                    });
            });

        egui::CentralPanel::default().show(ui, |ui| {
            let map = self
                .selected_map
                .as_ref()
                .and_then(|id| all_maps.iter().find(|m| &m.id == id));
            match map {
                Some(m) => {
                    let m = m.clone();
                    self.live_map_central(ui, &m);
                }
                None => {
                    ui.centered_and_justified(|ui| {
                        ui.weak("Оберіть локацію у списку ліворуч");
                    });
                }
            }
        });
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.poll(&ctx);
        let ctx = ui.ctx().clone();
        self.images.pump(&ctx);
        self.top_bar(ui);
        match self.tab {
            Tab::Prices => self.prices_tab(ui),
            Tab::Quests => self.quests_tab(ui),
            Tab::Raid => self.raid_tab(ui),
            Tab::Collect => self.collect_tab(ui),
            Tab::Hideout => self.hideout_tab(ui),
            Tab::Maps => self.maps_tab(ui),
            Tab::Squad => self.squad_tab(ui),
        }
    }
}

// ---------------------------------------------------------------- допоміжні віджети

enum QuestAction {
    Select(String),
    SetDone(String, bool),
}

/// Повертає `true`, якщо панель треба закрити.
fn item_details(ui: &mut egui::Ui, item: &Item) -> bool {
    let mut close = false;
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        ui.heading(RichText::new(&item.name).strong());
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui.button("✖").clicked() {
                close = true;
            }
        });
    });
    ui.weak(format!("{} · розмір {}×{}", item.short_name, item.width, item.height));
    ui.separator();

    egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
        egui::Grid::new("item_info").num_columns(2).spacing([16.0, 6.0]).show(ui, |ui| {
            let opt = |v: Option<i64>| v.filter(|v| *v > 0).map(fmt_rub).unwrap_or_else(|| "—".into());
            ui.label("Барахолка, середня 24г:");
            ui.label(RichText::new(opt(item.avg24h_price)).strong().color(GOLD));
            ui.end_row();
            ui.label("Мінімальна за 24г:");
            ui.label(opt(item.low24h_price));
            ui.end_row();
            ui.label("Остання найнижча:");
            ui.label(opt(item.last_low_price));
            ui.end_row();
            ui.label("Базова ціна:");
            ui.label(fmt_rub(item.base_price));
            ui.end_row();
            ui.label("Найкраще за слот:");
            ui.label(fmt_rub(item.per_slot()));
            ui.end_row();
        });

        ui.add_space(8.0);
        ui.label(RichText::new("Продати").strong());
        let mut sell: Vec<_> = item.sell_for.iter().collect();
        sell.sort_by_key(|p| std::cmp::Reverse(p.price_rub.unwrap_or(0)));
        price_list(ui, "sell", &sell);

        ui.add_space(8.0);
        ui.label(RichText::new("Купити").strong());
        let mut buy: Vec<_> = item.buy_for.iter().collect();
        buy.sort_by_key(|p| p.price_rub.unwrap_or(0));
        if buy.is_empty() {
            ui.weak("Ніхто не продає");
        } else {
            price_list(ui, "buy", &buy);
        }

        ui.add_space(8.0);
        ui.horizontal(|ui| {
            if let Some(w) = &item.wiki_link {
                ui.hyperlink_to("Wiki", w);
            }
            if let Some(l) = &item.link {
                ui.hyperlink_to("tarkov.dev", l);
            }
        });
    });
    close
}

fn price_list(ui: &mut egui::Ui, id: &str, prices: &[&api::ItemPrice]) {
    egui::Grid::new(format!("prices_{id}"))
        .striped(true)
        .num_columns(2)
        .spacing([16.0, 4.0])
        .show(ui, |ui| {
            for p in prices {
                ui.label(&p.vendor.name);
                ui.label(fmt_rub(p.price_rub.unwrap_or(0)));
                ui.end_row();
            }
        });
}

fn task_details(
    ui: &mut egui::Ui,
    task: &Task,
    all: &[Task],
    done: bool,
    active: bool,
    squad: &[(String, crate::tracker::TaskStatus)],
) -> Option<QuestAction> {
    let mut action = None;
    egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
        ui.heading(RichText::new(&task.name).strong());
        ui.horizontal_wrapped(|ui| {
            ui.label(format!("Торговець: {}", task.trader.name));
            ui.separator();
            ui.label(format!("Мін. рівень: {}", task.min_player_level));
            ui.separator();
            ui.label(format!("Досвід: {}", task.experience));
            if let Some(m) = &task.map {
                ui.separator();
                ui.label(format!("Мапа: {}", m.name));
            }
        });
        ui.horizontal(|ui| {
            if task.kappa_required {
                ui.colored_label(GOLD, "Потрібен для Kappa");
            }
            if task.lightkeeper_required {
                ui.colored_label(Color32::LIGHT_BLUE, "Потрібен для Маяка");
            }
            if active && !done {
                ui.colored_label(GOLD, "● Прийнято");
            }
        });

        let mut d = done;
        if ui.checkbox(&mut d, "Виконано").changed() {
            action = Some(QuestAction::SetDone(task.id.clone(), d));
        }
        if !squad.is_empty() {
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new("Загін:").strong());
                for (name, st) in squad {
                    squad::status_badge(ui, *st);
                    ui.label(name);
                    ui.add_space(8.0);
                }
            });
        }
        ui.separator();

        ui.label(RichText::new("Завдання").strong().size(16.0));
        for o in &task.objectives {
            ui.horizontal_wrapped(|ui| {
                ui.label("•");
                ui.label(&o.description);
                if o.optional {
                    ui.weak("(необов'язково)");
                }
                if !o.maps.is_empty() {
                    let names: Vec<&str> = o.maps.iter().map(|m| m.name.as_str()).collect();
                    ui.weak(format!("[{}]", names.join(", ")));
                }
            });
        }

        if !task.finish_rewards.items.is_empty() {
            ui.add_space(8.0);
            ui.label(RichText::new("Нагороди").strong().size(16.0));
            for r in &task.finish_rewards.items {
                ui.label(format!("• {} × {}", r.item.name, fmt_count(r.count)));
            }
        }

        ui.add_space(8.0);
        ui.label(RichText::new("Попередні квести").strong().size(16.0));
        if task.task_requirements.is_empty() {
            ui.weak("немає");
        }
        for r in &task.task_requirements {
            if ui.link(&r.task.name).clicked() {
                action = Some(QuestAction::Select(r.task.id.clone()));
            }
        }

        let next: Vec<&Task> = all
            .iter()
            .filter(|t| t.task_requirements.iter().any(|r| r.task.id == task.id))
            .collect();
        if !next.is_empty() {
            ui.add_space(8.0);
            ui.label(RichText::new("Відкриває квести").strong().size(16.0));
            for t in next {
                if ui.link(format!("{} ({})", t.name, t.trader.name)).clicked() {
                    action = Some(QuestAction::Select(t.id.clone()));
                }
            }
        }

        if let Some(w) = &task.wiki_link {
            ui.add_space(8.0);
            ui.hyperlink_to("Відкрити у Wiki", w);
        }
    });
    action
}

fn station_level_ui(ui: &mut egui::Ui, station_id: &str, lvl: &api::StationLevel, built: bool) {
    let title = if built {
        RichText::new(format!("Рівень {} — збудовано", lvl.level)).color(GREEN)
    } else {
        RichText::new(format!("Рівень {}", lvl.level)).strong()
    };
    egui::CollapsingHeader::new(title)
        .id_salt(format!("{station_id}_{}", lvl.level))
        .default_open(!built)
        .show(ui, |ui| {
            ui.weak(format!("Час будівництва: {}", fmt_duration(lvl.construction_time)));
            if !lvl.item_requirements.is_empty() {
                ui.label(RichText::new("Предмети:").strong());
                for r in &lvl.item_requirements {
                    ui.label(format!("  • {} × {}", r.item.name, fmt_count(r.count)));
                }
            }
            if !lvl.station_level_requirements.is_empty() {
                ui.label(RichText::new("Модулі:").strong());
                for r in &lvl.station_level_requirements {
                    ui.label(format!("  • {} рівень {}", r.station.name, r.level));
                }
            }
            if !lvl.trader_requirements.is_empty() {
                ui.label(RichText::new("Торговці:").strong());
                for r in &lvl.trader_requirements {
                    ui.label(format!("  • {} LL{}", r.trader.name, r.level));
                }
            }
            if !lvl.skill_requirements.is_empty() {
                ui.label(RichText::new("Навички:").strong());
                for r in &lvl.skill_requirements {
                    ui.label(format!("  • {} рівень {}", r.name, r.level));
                }
            }
            if !lvl.description.is_empty() {
                ui.add_space(4.0);
                ui.weak(&lvl.description);
            }
        });
}

pub(crate) fn map_details(ui: &mut egui::Ui, m: &MapInfo) {
    egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
        ui.heading(RichText::new(&m.name).strong());
        ui.horizontal_wrapped(|ui| {
            if !m.players.is_empty() {
                ui.label(format!("Гравців: {}", m.players));
                ui.separator();
            }
            if m.raid_duration > 0 {
                ui.label(format!("Тривалість рейду: {} хв", m.raid_duration));
                ui.separator();
            }
            if !m.normalized_name.is_empty() {
                let url = format!("https://tarkov.dev/map/{}", m.normalized_name);
                if ui.button("Інтерактивна мапа").on_hover_text(&url).clicked() {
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
            ui.label(format!("Противники: {}", m.enemies.join(", ")));
        }

        ui.add_space(10.0);
        ui.label(RichText::new("Боси").strong().size(16.0));
        if m.bosses.is_empty() {
            ui.weak("немає");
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
                ui.label(format!("— шанс {:.0}%", b.spawn_chance * 100.0));
                if !locs.is_empty() {
                    ui.weak(locs.join(", "));
                }
            });
        }

        ui.add_space(10.0);
        ui.label(RichText::new("Виходи").strong().size(16.0));
        let groups = [("pmc", "ЧВК"), ("scav", "Дикий"), ("shared", "Спільні")];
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
            ui.label(format!("Завантаження {what}…"));
        });
    } else {
        ui.label(format!(
            "Немає даних {what}. Сервер tarkov.dev недоступний — натисніть «Оновити дані» пізніше."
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
        return "миттєво".into();
    }
    let (h, m) = (secs / 3600, (secs % 3600) / 60);
    match (h, m) {
        (0, m) => format!("{m} хв"),
        (h, 0) => format!("{h} год"),
        (h, m) => format!("{h} год {m} хв"),
    }
}

fn ago(ts: u64) -> String {
    let d = store::now().saturating_sub(ts);
    match d {
        0..60 => "щойно".into(),
        60..3600 => format!("{} хв тому", d / 60),
        3600..86400 => format!("{} год тому", d / 3600),
        _ => format!("{} дн тому", d / 86400),
    }
}

/// Шрифт Segoe UI (Windows) — гарна кирилиця і символ ₽. Якщо його немає — стандартні шрифти egui.
fn setup_fonts(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    let candidates = [
        r"C:\Windows\Fonts\segoeui.ttf",
        "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
    ];
    for path in candidates {
        if let Ok(bytes) = std::fs::read(path) {
            fonts
                .font_data
                .insert("system".into(), egui::FontData::from_owned(bytes).into());
            if let Some(f) = fonts.families.get_mut(&egui::FontFamily::Proportional) {
                f.insert(0, "system".into());
            }
            break;
        }
    }
    ctx.set_fonts(fonts);
}
