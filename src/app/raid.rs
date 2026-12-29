//! Вкладка «Рейд»: які мапи пріоритетні, що взяти з собою, які ключі потрібні.
//! Також тут — синхронізація квестів з логів гри.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use eframe::egui::{self, RichText};

use super::collect::{counter, icon};
use super::steps::{self, StepAction, StepCtx};
use crate::store::Progress;
use super::{theme, App, GOLD, GREEN, Msg, Payload, RED, Tab, name_matches};
use crate::api::{ItemRef, MapInfo, Objective, Task};
use crate::gamelog::{self, LogUpdate, QuestEvent};
use crate::i18n::{fold, tr};
use crate::quests::{self, State};

#[derive(Default)]
pub struct LogState {
    stop: Option<Arc<AtomicBool>>,
    ctx: Option<egui::Context>,
    pub game_dir: Option<String>,
    pub error: Option<String>,
    pub location: Option<String>,
    pub session_mode: Option<String>,
    pub account_id: Option<String>,
    pub recent: Vec<String>,
    dir_input: String,
}

#[derive(Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(super) enum Source {
    Active,
    Available,
    /// Квести, які користувач сам вибрав для рейду.
    Picked,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum PlanView {
    /// Квести з кроками.
    Todo,
    /// Предмети й ключі.
    Bring,
}

pub struct RaidState {
    pub plan_view: PlanView,
    pub(super) source: Source,
    pub(super) kappa_only: bool,
    selected_map: Option<String>,
    /// Користувач сам обрав мапу — тоді не перемикаємо на поточну.
    manual: bool,
    /// Мапа з логів, яку ми бачили востаннє: новий рейд знову вмикає слідування.
    last_current: Option<String>,
    /// Пошук квесту, щоб додати його в план.
    pick_query: String,
}

impl Default for RaidState {
    fn default() -> Self {
        Self {
            plan_view: PlanView::Todo,
            source: Source::Active,
            kappa_only: false,
            selected_map: None,
            manual: false,
            last_current: None,
            pick_query: String::new(),
        }
    }
}

/// Чи стосується квест цієї мапи (обов'язкові цілі на ній або мапа квесту).
pub(super) fn touches(task: &Task, map_id: &str) -> bool {
    task.map.as_ref().is_some_and(|m| m.id == map_id)
        || task
            .objectives
            .iter()
            .any(|o| !o.optional && o.on_map(map_id))
}

/// Квест без кроків, які гравець уже позначив виконаними.
pub(super) fn undone(task: &Task, p: &Progress) -> Task {
    let mut t = task.clone();
    let mut i = 0;
    t.objectives.retain(|_| {
        i += 1;
        !p.step_done(task, i - 1)
    });
    t
}

/// Чи лишилося в квесті щось на цій мапі: там не всі обов'язкові кроки позначено виконаними.
pub(super) fn left_on(task: &Task, map_id: &str, p: &Progress) -> bool {
    let mut here = task.objectives.iter().enumerate().filter(|(_, o)| !o.optional && o.on_map(map_id)).peekable();
    touches(task, map_id) && (here.peek().is_none() || here.any(|(i, _)| !p.step_done(task, i)))
}

/// Локації, потрібні квесту: (базова назва, назва). День і ніч Завода чи обидва Епіцентри —
/// одна локація; цілі без мапи (здати, прокачати) не рахуються.
fn places(task: &Task, maps: &[MapInfo]) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    let goals = task.objectives.iter().filter(|o| !o.optional).flat_map(|o| &o.maps);
    for m in task.map.iter().chain(goals) {
        let known = maps.iter().find(|x| x.id == m.id);
        let key = known.map_or(m.id.as_str(), |x| crate::exit_notes::base_map(&x.normalized_name)).to_string();
        if !out.iter().any(|p| p.0 == key) {
            let base = maps.iter().find(|x| x.normalized_name == key);
            out.push((key, base.map_or(&m.name, |x| &x.name).clone()));
        }
    }
    out
}

/// Предмет, який треба взяти з собою.
pub(super) struct Bring {
    pub(super) item: ItemRef,
    pub(super) count: i64,
    pub(super) why: BTreeSet<String>,
}

/// Що потрібно квестам: ключі, предмети з собою і предмети, які треба знайти.
#[derive(Default)]
pub(super) struct Needs {
    pub(super) keys: BTreeMap<Vec<String>, (Vec<ItemRef>, BTreeSet<String>)>,
    pub(super) bring: BTreeMap<String, Bring>,
    pub(super) find: BTreeMap<String, (ItemRef, BTreeSet<String>)>,
}

/// `on` — чи виконується ціль на потрібній мапі.
pub(super) fn needs(tasks: &[Task], on: &dyn Fn(&Objective) -> bool) -> Needs {
    let Needs { mut keys, mut bring, mut find } = Needs::default();
    for t in tasks {
        for o in t.objectives.iter().filter(|o| on(o) || o.maps.is_empty()) {
            for opt in o.key_options() {
                let mut ids: Vec<String> = opt.iter().map(|k| k.id.clone()).collect();
                ids.sort();
                let e = keys
                    .entry(ids)
                    .or_insert_with(|| (opt.iter().map(|k| (*k).clone()).collect(), BTreeSet::new()));
                e.1.insert(t.name.clone());
            }
            if !on(o) {
                continue;
            }
            let mut add = |item: &ItemRef, n: i64| {
                let b = bring.entry(item.id.clone()).or_insert_with(|| Bring {
                    item: item.clone(),
                    count: 0,
                    why: BTreeSet::new(),
                });
                b.count += n.max(1);
                b.why.insert(t.name.clone());
            };
            match o.r#type.as_str() {
                "plantItem" => {
                    if let Some(i) = o.items().next() {
                        add(i, o.count);
                    }
                }
                "mark" => {
                    if let Some(i) = &o.marker_item {
                        add(i, 1);
                    }
                }
                "useItem" => {
                    if let Some(i) = o.use_any.iter().flatten().next() {
                        add(i, o.count);
                    }
                }
                "findQuestItem" => {
                    if let Some(i) = &o.quest_item {
                        find.entry(i.id.clone())
                            .or_insert_with(|| (i.clone(), BTreeSet::new()))
                            .1
                            .insert(t.name.clone());
                    }
                }
                _ => {}
            }
        }
    }
    Needs { keys, bring, find }
}

impl App {
    pub(super) fn start_log_watcher(&mut self, ctx: &egui::Context) {
        if let Some(s) = self.log.stop.take() {
            s.store(true, Ordering::Relaxed);
        }
        self.log.ctx = Some(ctx.clone());
        if !self.progress.log_sync {
            return;
        }
        let stop = Arc::new(AtomicBool::new(false));
        self.log.stop = Some(stop.clone());
        let tx = self.tx.clone();
        let ctx = ctx.clone();
        gamelog::spawn_watcher(
            self.progress.game_dir.clone(),
            self.progress.log_offsets.clone(),
            stop,
            move |u| {
                let _ = tx.send(Msg {
                    tag: String::new(),
                    payload: Payload::Log(u),
                });
                ctx.request_repaint();
            },
        );
    }

    pub(super) fn apply_log(&mut self, mut u: LogUpdate) {
        // Сесії до вайпу вже не наш прогрес.
        u.events.retain(|e| self.progress.wipes.get(&e.mode).is_none_or(|w| e.at >= *w));
        if u.game_dir.is_some() {
            self.log.game_dir = u.game_dir;
        }
        self.log.error = u.error;
        if u.location.is_some() {
            self.log.location = u.location;
        }
        // Почався рейд: на другому моніторі одразу його мапа. Давні події (вікно довго було
        // в треї) не перемикають вкладку.
        if u.live
            && u.raid_started
            && self.progress.auto_raid_screen
            && crate::store::now().saturating_sub(u.at) < 1800
            && let Some(id) = self.current_map().map(|m| m.id.clone())
        {
            self.open_live_map(&id);
            self.live.raid = true;
        }
        if u.session_mode.is_some() {
            self.log.session_mode = u.session_mode;
        }
        if u.account_id.is_some() {
            self.log.account_id = u.account_id;
        }
        let changed = !u.offsets.is_empty() || !u.events.is_empty();
        for (k, v) in u.offsets {
            self.progress.log_offsets.insert(k, v);
        }
        for e in &u.events {
            self.progress.apply_event(e);
            if u.live {
                let name = self
                    .tasks
                    .data
                    .iter()
                    .find(|t| t.id == e.task_id)
                    .map(|t| t.name.clone())
                    .unwrap_or_else(|| e.task_id.clone());
                let what = match e.kind {
                    QuestEvent::Started => tr("прийнято"),
                    QuestEvent::Finished => tr("виконано"),
                    QuestEvent::Failed => tr("провалено"),
                };
                self.log.recent.push(format!("{name} — {what}"));
                if self.log.recent.len() > 8 {
                    self.log.recent.remove(0);
                }
                // Нові події під час гри — одразу в TarkovTracker (якщо увімкнено).
                if e.mode == self.progress.game_mode
                    && let Some(ctx) = self.log.ctx.clone()
                {
                    let state = match e.kind {
                        QuestEvent::Started => "active",
                        QuestEvent::Finished => "completed",
                        QuestEvent::Failed => "failed",
                    };
                    self.tracker_push(&ctx, &e.task_id, state);
                }
            }
        }
        if changed {
            self.progress.save();
        }
    }

    /// Квести мапи, які могли бути взяті ще до найдавніших логів: гра вже дає їх узяти,
    /// а запису «прийнято» немає. Без них план рейду мовчки пропускав би справжні завдання.
    pub(super) fn maybe_taken(&self, map_id: &str) -> Vec<Task> {
        let level = self.progress.level();
        let mut out: Vec<Task> = self
            .tasks
            .data
            .iter()
            .filter(|t| quests::for_faction(t, &self.progress) && touches(t, map_id))
            .filter(|t| quests::state(t, &self.progress, level) == State::Available)
            .cloned()
            .collect();
        // Спершу ті, що мають точне місце: туди треба йти й, можливо, щось нести.
        let vague = |t: &Task| t.objectives.iter().all(|o| o.points_on(map_id).is_empty());
        out.sort_by(|a, b| vague(a).cmp(&vague(b)).then(a.name.cmp(&b.name)));
        out
    }

    /// Гравець підтвердив, що квест узято (або що це не так).
    pub(super) fn set_taken(&mut self, ctx: &egui::Context, id: &str, on: bool) {
        let mode = self.progress.game_mode.clone();
        self.progress.set_active_in(&mode, id, on);
        self.progress.save();
        self.tracker_push(ctx, id, if on { "active" } else { "uncompleted" });
    }

    fn plan_tasks(&self) -> Vec<&Task> {
        self.tasks
            .data
            .iter()
            .filter(|t| !quests::closed(t, &self.progress))
            .filter(|t| self.raid.source == Source::Picked || !self.raid.kappa_only || t.kappa_required)
            .filter(|t| match self.raid.source {
                Source::Picked => self.progress.raid_picked.contains(&t.id),
                Source::Active => self.progress.is_active(&t.id),
                Source::Available => t
                    .task_requirements
                    .iter()
                    .all(|r| r.task.id.is_empty() || self.progress.is_done(&r.task.id)),
            })
            .collect()
    }

    pub(super) fn current_map_name(&self) -> Option<String> {
        self.current_map().map(|m| m.name.clone())
    }

    pub(super) fn current_map(&self) -> Option<&MapInfo> {
        let loc = self.log.location.as_deref()?;
        self.maps
            .data
            .iter()
            .find(|m| !m.name_id.is_empty() && m.name_id.eq_ignore_ascii_case(loc))
    }

    pub(super) fn raid_tab(&mut self, ui: &mut egui::Ui) {
        let mut select: Option<String> = None;
        let mut actions: Vec<RaidAction> = Vec::new();

        egui::Panel::left("raid_maps")
            .resizable(true)
            .default_size(340.0)
            .frame(egui::Frame::new().fill(theme::BG).inner_margin(egui::Margin::same(12)))
            .show(ui, |ui| {
                ui.add_space(4.0);
                self.log_panel(ui, &mut actions);
                ui.separator();

                let picked = tf!("Вибрані ({})", self.progress.raid_picked.len());
                theme::segmented(
                    ui,
                    &mut self.raid.source,
                    &[(Source::Active, tr("Прийняті")), (Source::Available, tr("Доступні")), (Source::Picked, &picked)],
                );
                if self.raid.source == Source::Picked {
                    self.raid_picker(ui, &mut actions);
                    return;
                }
                ui.checkbox(&mut self.raid.kappa_only, tr("Лише для Kappa"));
                self.goons_line(ui);
                ui.separator();

                if self.tasks.data.is_empty() || self.maps.data.is_empty() {
                    super::empty_state(ui, self.tasks.loading || self.maps.loading, tr("квестів і мап"));
                    return;
                }
                let plan = self.plan_tasks();
                if plan.is_empty() {
                    ui.weak(match self.raid.source {
                        Source::Active => tr("Прийнятих квестів не знайдено. Увімкніть читання логів гри, візьміть прогрес з TarkovTracker (вкладка «Загін») або перемкніться на «Доступні»."),
                        Source::Available | Source::Picked => tr("Усі доступні квести виконано."),
                    });
                    return;
                }

                let mut seen = BTreeSet::new();
                let mut rows: Vec<(&MapInfo, usize, usize)> = self
                    .maps
                    .data
                    .iter()
                    .filter(|m| seen.insert(m.id.clone()))
                    .map(|m| {
                        let ts: Vec<&&Task> = plan.iter().filter(|t| left_on(t, &m.id, &self.progress)).collect();
                        let kappa = ts.iter().filter(|t| t.kappa_required).count();
                        (m, ts.len(), kappa)
                    })
                    .filter(|r| r.1 > 0)
                    .collect();
                rows.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.name.cmp(&b.0.name)));
                let anywhere = plan
                    .iter()
                    .filter(|t| self.maps.data.iter().all(|m| !touches(t, &m.id)))
                    .count();

                ui.label(theme::subtitle(tr("Пріоритет мап")));
                let current = self.current_map().map(|m| m.id.clone());
                egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    for (i, (m, n, kappa)) in rows.iter().enumerate() {
                        let selected = self.raid.selected_map.as_deref() == Some(m.id.as_str());
                        let here = current.as_deref() == Some(m.id.as_str());
                        let resp = theme::row(ui, selected, 40.0, |ui| {
                            ui.label(theme::small(format!("{}", i + 1)));
                            ui.vertical(|ui| {
                                ui.spacing_mut().item_spacing.y = 0.0;
                                let name = RichText::new(&m.name).family(theme::semibold());
                                ui.label(if i == 0 { name.color(GOLD) } else { name });
                                let mut sub = tf!("квестів: {}", n);
                                if *kappa > 0 {
                                    sub.push_str(&format!(" · Kappa: {kappa}"));
                                }
                                ui.label(theme::small(sub));
                            });
                            if here {
                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                    theme::chip(ui, theme::with_icon(theme::I_PIN, tr("ви тут")), theme::GREEN, theme::GREEN_BG)
                                        .on_hover_text(tr("Остання локація з логів гри"));
                                });
                            }
                        });
                        if resp.clicked() {
                            select = Some(m.id.clone());
                            self.raid.manual = true;
                        }
                    }
                    if anywhere > 0 {
                        ui.add_space(4.0);
                        ui.weak(tf!("Ще {} квестів можна виконати на будь-якій мапі.", anywhere));
                    }
                });
                // Новий рейд у логах — знову показуємо поточну мапу.
                if current.is_some() && current != self.raid.last_current {
                    self.raid.last_current = current.clone();
                    self.raid.manual = false;
                }
                if !self.raid.manual
                    && let Some((m, _, _)) = rows.first()
                {
                    let want = current.clone().unwrap_or_else(|| m.id.clone());
                    if self.raid.selected_map.as_deref() != Some(want.as_str()) {
                        select = Some(want);
                    }
                }
            });

        if select.is_some() {
            self.raid.selected_map = select;
        }

        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(theme::PANEL).inner_margin(egui::Margin::same(14)))
            .show(ui, |ui| {
            if self.raid.source == Source::Picked {
                let tasks: Vec<Task> = self.plan_tasks().into_iter().cloned().collect();
                if tasks.is_empty() {
                    theme::empty(
                        ui,
                        theme::I_RAID,
                        tr("Виберіть квести ліворуч"),
                        tr("Знайдіть квести в пошуку ліворуч або натисніть «В план рейду» в описі квесту. Тут буде спільний список: що взяти, які ключі й що здати."),
                    );
                    return;
                }
                self.raid_plan(ui, None, tasks, Vec::new(), &mut actions);
                return;
            }
            let Some(map) = self
                .raid
                .selected_map
                .as_ref()
                .and_then(|id| self.maps.data.iter().find(|m| &m.id == id))
                .cloned()
            else {
                theme::empty(ui, theme::I_RAID, tr("Оберіть мапу ліворуч"), tr("Тут з'явиться план рейду: що взяти, які ключі й квести."));
                return;
            };
            let tasks: Vec<Task> = self.plan_tasks().into_iter().filter(|t| left_on(t, &map.id, &self.progress)).cloned().collect();
            let doubt = if self.raid.source == Source::Active { self.maybe_taken(&map.id) } else { Vec::new() };
            self.raid_plan(ui, Some(&map), tasks, doubt, &mut actions);
        });

        for a in actions {
            match a {
                RaidAction::OpenTask(id) => {
                    self.selected_task = Some(id);
                    self.tab = Tab::Quests;
                }
                RaidAction::OpenMap(id) => self.open_live_map(&id),
                RaidAction::Step(id, a) => self.step_action(&id, a),
                RaidAction::Take(id) => {
                    let ctx = ui.ctx().clone();
                    self.set_taken(&ctx, &id, true);
                }
                RaidAction::Pick(id) => {
                    if !self.progress.raid_picked.contains(&id) {
                        self.progress.raid_picked.push(id);
                        self.progress.save();
                    }
                }
                RaidAction::Unpick(id) => {
                    self.progress.raid_picked.retain(|t| *t != id);
                    self.progress.save();
                }
                RaidAction::ClearPicked => {
                    self.progress.raid_picked.clear();
                    self.progress.save();
                }
                RaidAction::SetKey(id, on) => {
                    self.progress.set_key(&id, on);
                    self.progress.save();
                }
                RaidAction::SetHave(id, n) => {
                    self.progress.set_collected(&id, n);
                    self.progress.save();
                }
                RaidAction::ToggleLogs(on) => {
                    self.progress.log_sync = on;
                    self.progress.save();
                    let ctx = ui.ctx().clone();
                    self.start_log_watcher(&ctx);
                }
                RaidAction::SetGameDir(dir) => {
                    self.progress.game_dir = dir;
                    self.progress.save();
                    let ctx = ui.ctx().clone();
                    self.start_log_watcher(&ctx);
                }
            }
        }
    }

    /// Ліва панель режиму «Вибрані»: пошук квестів і список вибраних.
    fn raid_picker(&mut self, ui: &mut egui::Ui, actions: &mut Vec<RaidAction>) {
        ui.add_space(4.0);
        ui.label(theme::small(tr("Виберіть квести, які хочете зробити за рейд, і отримайте один список: що взяти, які ключі потрібні й що здати.")));
        ui.add_space(4.0);
        let w = ui.available_width();
        theme::search(ui, &mut self.raid.pick_query, tr("Додати квест…"), w);
        let q = fold(self.raid.pick_query.trim());
        let level = self.progress.level();
        if !q.is_empty() {
            let mut found: Vec<&Task> = self
                .tasks
                .data
                .iter()
                .filter(|t| quests::for_faction(t, &self.progress) && !quests::closed(t, &self.progress))
                .filter(|t| !self.progress.raid_picked.contains(&t.id))
                .filter(|t| name_matches(&q, &t.id, &t.name, "", &self.alt_tasks))
                .collect();
            // Спершу прийняті, потім доступні, потім решта.
            found.sort_by_key(|t| match quests::state(t, &self.progress, level) {
                State::Active => 0,
                State::Available => 1,
                _ => 2,
            });
            if found.is_empty() {
                ui.label(theme::muted(tr("Нічого не знайдено")));
            }
            ui.spacing_mut().item_spacing.y = 2.0;
            for t in found.into_iter().take(10) {
                let st = quests::state(t, &self.progress, level);
                let resp = theme::row(ui, false, 36.0, |ui| {
                    ui.label(RichText::new(theme::I_PLUS).color(GREEN));
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 0.0;
                        ui.add(egui::Label::new(&t.name).truncate());
                        let s = match st {
                            State::Active => tr("прийнято"),
                            State::Available => tr("доступний"),
                            State::Failed => tr("провалено"),
                            _ => tr("ще недоступний"),
                        };
                        ui.label(theme::small(format!("{} · {}", t.trader.name, s)));
                    });
                });
                if resp.on_hover_text(tr("Додати в план")).clicked() {
                    actions.push(RaidAction::Pick(t.id.clone()));
                }
            }
            ui.separator();
        }

        let picked: Vec<&Task> = self
            .progress
            .raid_picked
            .iter()
            .filter_map(|id| self.tasks.data.iter().find(|t| &t.id == id))
            .collect();
        ui.label(theme::subtitle(tf!("У плані: {}", picked.len())));
        if picked.is_empty() {
            ui.label(theme::muted(tr("Поки порожньо. Знайдіть квест вище або натисніть «В план рейду» в описі квесту.")));
            return;
        }
        egui::ScrollArea::vertical().id_salt("raid_picked").auto_shrink([false, false]).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            for t in picked {
                let done = self.progress.is_done(&t.id);
                theme::row(ui, false, 36.0, |ui| {
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 0.0;
                        ui.set_max_width(ui.available_width() - 30.0);
                        let mut name = RichText::new(&t.name);
                        if done {
                            name = name.color(theme::MUTED).strikethrough();
                        }
                        if ui.add(egui::Link::new(name)).on_hover_text(tr("Відкрити квест")).clicked() {
                            actions.push(RaidAction::OpenTask(t.id.clone()));
                        }
                        let map = t.map.as_ref().map_or_else(|| tr("будь-яка мапа").to_string(), |m| m.name.clone());
                        ui.label(theme::small(if done { tf!("{} · виконано", map) } else { map }));
                    });
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if theme::icon_button(ui, theme::I_CLOSE, tr("Прибрати з плану")).clicked() {
                            actions.push(RaidAction::Unpick(t.id.clone()));
                        }
                    });
                });
            }
        });
    }

    fn log_panel(&mut self, ui: &mut egui::Ui, actions: &mut Vec<RaidAction>) {
        let mut on = self.progress.log_sync;
        if ui
            .checkbox(&mut on, RichText::new(tr("Синхронізувати квести з гри")).strong())
            .on_hover_text(tr("Програма читає логи гри: прийняті й виконані квести позначаються самі"))
            .changed()
        {
            actions.push(RaidAction::ToggleLogs(on));
        }
        if !self.progress.log_sync {
            return;
        }
        match (&self.log.game_dir, &self.log.error) {
            (_, Some(e)) => {
                ui.colored_label(RED, e);
            }
            (Some(d), None) => {
                ui.weak(tf!("Гра: {}", d));
            }
            (None, None) => {
                ui.weak(tr("Пошук папки гри…"));
            }
        }
        if self.log.error.is_some() || !self.progress.game_dir.is_empty() {
            ui.horizontal(|ui| {
                if self.log.dir_input.is_empty() {
                    self.log.dir_input = self.progress.game_dir.clone();
                }
                ui.add(
                    egui::TextEdit::singleline(&mut self.log.dir_input)
                        .hint_text(tf!("напр. {}", r"G:\BSG"))
                        .desired_width(200.0),
                );
                if ui.button(tr("Застосувати")).clicked() {
                    actions.push(RaidAction::SetGameDir(self.log.dir_input.trim().to_string()));
                }
            });
        }
        if let Some(m) = self.current_map() {
            ui.label(tf!("Останній рейд: {}", m.name));
        }
        self.mode_warning(ui);
        for r in self.log.recent.iter().rev().take(3) {
            ui.colored_label(GREEN, r);
        }
    }

    /// Гра запущена в іншому режимі, ніж обрано в програмі.
    pub(super) fn mode_warning(&self, ui: &mut egui::Ui) {
        if let Some(mode) = &self.log.session_mode
            && *mode != self.progress.game_mode
        {
            let name = match mode.as_str() {
                "pve" => "PvE",
                "seasonal" => tr("Сезон"),
                _ => "PvP",
            };
            ui.colored_label(GOLD, tf!("Гра зараз у режимі {} — перемкніть режим угорі, щоб бачити ці квести.", name));
        }
    }

    /// Ключі для фарму на мапах плану: ваші — списком, решта — згорнуто.
    fn farm_section(&mut self, ui: &mut egui::Ui, plan_maps: &[String], show_map: bool, actions: &mut Vec<RaidAction>) {
        let (mut mine, mut rest) = (Vec::new(), Vec::new());
        for m in plan_maps.iter().filter_map(|id| self.maps.data.iter().find(|m| &m.id == id)) {
            for (key, avg) in super::keys::farm_keys(m) {
                let has = self.progress.has_key(&key.id);
                if has { &mut mine } else { &mut rest }.push((key, avg, m.name.clone()));
            }
        }
        if mine.is_empty() && rest.is_empty() {
            return;
        }
        ui.add_space(8.0);
        theme::section(ui, theme::I_STAR, tr("Ключі для фарму"), |ui| {
            let mut line = |ui: &mut egui::Ui, (key, avg, map): &(ItemRef, Option<i64>, String), mut has: bool| {
                ui.horizontal(|ui| {
                    icon(&mut self.images, ui, key.icon_link.as_deref(), 28.0);
                    if ui.checkbox(&mut has, &key.name).changed() {
                        actions.push(RaidAction::SetKey(key.id.clone(), has));
                    }
                    if let Some(v) = avg {
                        ui.label(RichText::new(format!("≈ {}", super::fmt_rub(*v))).color(GREEN))
                            .on_hover_text(tr("Середній лут за одне відкриття (raidsignal.com, PvP)"));
                    }
                    if show_map {
                        ui.label(theme::small(format!("{}  {map}", theme::I_MAPS)));
                    }
                });
            };
            if mine.is_empty() {
                ui.label(theme::muted(tr("З ваших ключів для фарму тут нічого немає. Позначте ті, що маєте.")));
            }
            for k in &mine {
                line(ui, k, true);
            }
            if !rest.is_empty() {
                egui::CollapsingHeader::new(tf!("Ще немає у вас: {}", rest.len())).id_salt("farm_rest").show(ui, |ui| {
                    for k in &rest {
                        line(ui, k, false);
                    }
                });
            }
        });
    }

    /// План рейду: для однієї мапи або (`map` = `None`) для вибраних квестів на всіх мапах.
    fn raid_plan(&mut self, ui: &mut egui::Ui, map: Option<&MapInfo>, tasks: Vec<Task>, doubt: Vec<Task>, actions: &mut Vec<RaidAction>) {
        let on = |o: &Objective| map.is_none_or(|m| o.on_map(&m.id));
        let picked = map.is_none();
        // Для списків «що взяти» і «на яких мапах» виконані кроки вже не рахуються.
        let todo_tasks: Vec<Task> = tasks.iter().map(|t| undone(t, &self.progress)).collect();
        // Мапи плану: на них шукаємо ключі для фарму.
        let mut plan_maps: Vec<String> = map.iter().map(|m| m.id.clone()).collect();

        match map {
            Some(map) => {
                title_row(ui, &tf!("План рейду: {}", map.name), |ui| {
                    if ui.button(theme::with_icon(theme::I_MAPS, tr("Відкрити на мапі"))).clicked() {
                        actions.push(RaidAction::OpenMap(map.id.clone()));
                    }
                });
            }
            None => {
                title_row(ui, tr("План на вибрані квести"), |ui| {
                    if ui.button(tr("Очистити план")).clicked() {
                        actions.push(RaidAction::ClearPicked);
                    }
                });
                // Мапи вибраних квестів: скільки квестів на кожній.
                let mut maps: Vec<(String, String, usize)> = Vec::new();
                for (t, full) in todo_tasks.iter().zip(&tasks) {
                    let mut ids: BTreeSet<(String, String)> = BTreeSet::new();
                    if let Some(m) = t.map.as_ref().filter(|m| left_on(full, &m.id, &self.progress)) {
                        ids.insert((m.id.clone(), m.name.clone()));
                    }
                    for o in t.objectives.iter().filter(|o| !o.optional) {
                        for m in &o.maps {
                            ids.insert((m.id.clone(), m.name.clone()));
                        }
                    }
                    for (id, name) in ids {
                        match maps.iter_mut().find(|m| m.0 == id) {
                            Some(m) => m.2 += 1,
                            None => maps.push((id, name, 1)),
                        }
                    }
                }
                maps.sort_by(|a, b| b.2.cmp(&a.2).then_with(|| a.1.cmp(&b.1)));
                plan_maps = maps.iter().map(|m| m.0.clone()).collect();
                if !maps.is_empty() {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(theme::small(tr("Мапи:")));
                        for (id, name, n) in &maps {
                            let txt = format!("{}  {} · {}", theme::I_MAPS, name, n);
                            if ui.button(txt).on_hover_text(tr("Відкрити на мапі")).clicked() {
                                actions.push(RaidAction::OpenMap(id.clone()));
                            }
                        }
                    });
                    if maps.len() > 1 {
                        ui.label(theme::small(tr("Квести на різних мапах: за один рейд усе не виконати.")));
                    }
                }
            }
        }
        ui.add_space(6.0);

        // Ключі та предмети з цілей.
        let Needs { keys, bring, find } = needs(&todo_tasks, &on);
        // Що здати торговцю: (предмет, скільки, FIR, для чого).
        let mut give: BTreeMap<String, (ItemRef, i64, bool, BTreeSet<String>)> = BTreeMap::new();
        for t in &todo_tasks {
            for o in t.objectives.iter().filter(|o| picked && o.r#type == "giveItem" && !o.optional) {
                if let Some(i) = o.items().next() {
                    let e = give.entry(i.id.clone()).or_insert_with(|| (i.clone(), 0, false, BTreeSet::new()));
                    e.1 += o.count.max(1);
                    e.2 |= o.found_in_raid;
                    e.3.insert(t.name.clone());
                }
            }
        }

        // Ключі, які були на початку кадру: позначка не має одразу ховати рядок з-під миші.
        let have: BTreeSet<String> = keys.values().flat_map(|k| &k.0).filter(|k| self.progress.has_key(&k.id)).map(|k| k.id.clone()).collect();
        let owned = |k: &(Vec<ItemRef>, BTreeSet<String>)| k.0.iter().any(|k| have.contains(&k.id));
        let missing = keys.values().filter(|k| !owned(k)).count();
        let todo = tf!("Що зробити ({})", tasks.len());
        let take = if missing > 0 { tf!("Що взяти · бракує ключів: {}", missing) } else { tr("Що взяти").to_string() };
        if let Some(id) = doubt_list(ui, &doubt) {
            actions.push(RaidAction::Take(id));
        }
        theme::segmented(ui, &mut self.raid.plan_view, &[(PlanView::Todo, todo.as_str()), (PlanView::Bring, take.as_str())]);
        ui.add_space(8.0);
        if self.raid.plan_view == PlanView::Todo {
            self.plan_steps(ui, map, &tasks, actions);
            return;
        }

        egui::ScrollArea::vertical().id_salt("plan_bring").auto_shrink([false, false]).show(ui, |ui| {
            // --- що взяти
            theme::section(ui, theme::I_COLLECT, tr("Взяти з собою"), |ui| {
                if bring.is_empty() {
                    ui.label(theme::muted(tr("Нічого закладати чи використовувати не потрібно.")));
                    return;
                }
                let (icon_w, need_w, have_w) = (40.0, 150.0, 120.0);
                let name_w = (ui.available_width() - icon_w - need_w - have_w - 3.0 * 8.0 - 24.0).max(180.0);
                ui.spacing_mut().item_spacing.y = 2.0;
                for b in bring.values() {
                    let have = self.progress.collected(&b.item.id);
                    let images = &mut self.images;
                    theme::row(ui, false, 44.0, |ui| {
                        theme::cell(ui, icon_w, egui::Align::Min, |ui| {
                            icon(images, ui, b.item.icon_link.as_deref(), 34.0)
                        });
                        theme::two_lines(
                            ui,
                            name_w,
                            RichText::new(&b.item.name),
                            theme::small(b.why.iter().cloned().collect::<Vec<_>>().join(", ")),
                        );
                        theme::cell(ui, need_w, egui::Align::Min, |ui| {
                            if have >= b.count {
                                ui.label(RichText::new(theme::with_icon(theme::I_CHECK, &tf!("є {}", b.count))).color(GREEN));
                            } else {
                                ui.label(tf!("потрібно {}", b.count));
                                ui.label(RichText::new(format!("−{}", b.count - have)).color(RED));
                            }
                        });
                        theme::cell(ui, have_w, egui::Align::Min, |ui| {
                            if let Some(n) = counter(ui, &format!("raid_have_{}", b.item.id), have) {
                                actions.push(RaidAction::SetHave(b.item.id.clone(), n));
                            }
                        });
                    });
                }
            });

            // --- ключі
            ui.add_space(8.0);
            theme::section(ui, theme::I_KEY, tr("Ключі для квестів"), |ui| {
                if keys.is_empty() {
                    ui.label(theme::muted(tr("Ключі для цих квестів не потрібні.")));
                    return;
                }
                if missing > 0 {
                    ui.label(
                        RichText::new(theme::with_icon(theme::I_WARN, &tf!("Бракує ключів: {}. Позначте ті, що вже є.", missing)))
                            .color(RED),
                    );
                }
                let mut line = |ui: &mut egui::Ui, (opts, why): &(Vec<ItemRef>, BTreeSet<String>)| {
                    ui.horizontal_wrapped(|ui| {
                        if opts.len() > 1 {
                            ui.label(theme::muted(tr("Одне з:")));
                        }
                        for k in opts {
                            icon(&mut self.images, ui, k.icon_link.as_deref(), 28.0);
                            let mut has = self.progress.has_key(&k.id);
                            if ui.checkbox(&mut has, &k.name).changed() {
                                actions.push(RaidAction::SetKey(k.id.clone(), has));
                            }
                        }
                        ui.label(theme::small(format!("· {}", why.iter().cloned().collect::<Vec<_>>().join(", "))));
                    });
                };
                for k in keys.values().filter(|k| !owned(k)) {
                    line(ui, k);
                }
                if missing < keys.len() {
                    egui::CollapsingHeader::new(tf!("Уже є у вас: {}", keys.len() - missing)).id_salt("keys_owned").show(ui, |ui| {
                        for k in keys.values().filter(|k| owned(k)) {
                            line(ui, k);
                        }
                    });
                }
            });

            self.farm_section(ui, &plan_maps, picked, actions);

            // --- знайти
            if !find.is_empty() {
                ui.add_space(8.0);
                theme::section(ui, theme::I_SEARCH, tr("Знайти на локації"), |ui| {
                    for (item, why) in find.values() {
                        ui.horizontal(|ui| {
                            icon(&mut self.images, ui, item.icon_link.as_deref(), 28.0);
                            ui.label(&item.name);
                            ui.label(theme::small(format!("· {}", why.iter().cloned().collect::<Vec<_>>().join(", "))));
                        });
                    }
                });
            }

            // --- здати торговцям
            if !give.is_empty() {
                ui.add_space(8.0);
                theme::section(ui, theme::I_TRADE, tr("Здати торговцям"), |ui| {
                    ui.label(theme::small(tr("Не обов’язково брати в рейд: здаються після нього. FIR — треба знайти в рейді.")));
                    for (item, count, fir, why) in give.values() {
                        let have = self.progress.collected(&item.id);
                        ui.horizontal(|ui| {
                            icon(&mut self.images, ui, item.icon_link.as_deref(), 28.0);
                            ui.label(&item.name);
                            ui.label(RichText::new(format!("×{count}")).color(GOLD));
                            if *fir {
                                theme::chip(ui, "FIR", GOLD, theme::ACCENT_BG);
                            }
                            if have >= *count {
                                ui.label(RichText::new(theme::with_icon(theme::I_CHECK, &tf!("є {}", count))).color(GREEN));
                            } else if have > 0 {
                                ui.label(theme::small(tf!("є {} з {}", have, count)));
                            }
                            ui.label(theme::small(format!("· {}", why.iter().cloned().collect::<Vec<_>>().join(", "))));
                        });
                    }
                });
            }

        });
    }

    /// Квести плану з кроками: що зробити, де саме, на мапі й на фото.
    fn plan_steps(&mut self, ui: &mut egui::Ui, map: Option<&MapInfo>, tasks: &[Task], actions: &mut Vec<RaidAction>) {
        let App { images, photos, maps, live, progress, .. } = self;
        let has_key = |id: &str| progress.has_key(id);
        let ctx = StepCtx { photos, maps: &maps.data, metas: &live.metas, has_key: &has_key, progress };
        if tasks.is_empty() {
            ui.label(theme::muted(tr("Тут немає квестів, які можна виконати зараз.")));
            return;
        }
        let (single, several): (Vec<_>, Vec<_>) =
            tasks.iter().map(|t| (t, places(t, ctx.maps))).partition(|(_, p)| p.len() == 1);
        let first = match map {
            Some(m) => tf!("Лише {}", m.name),
            None => tr("Одна локація").to_string(),
        };
        let groups = [(first, single), (tr("Різні локації").to_string(), several)];
        let mut group = |ui: &mut egui::Ui, title: &str, list: &[(&Task, Vec<(String, String)>)]| {
            ui.label(theme::subtitle(format!("{title} ({})", list.len())));
            ui.add_space(4.0);
            if list.is_empty() {
                ui.label(theme::muted(tr("Таких квестів немає.")));
            }
            // Квести без точок на цій мапі («убити», «знайти») — одним рядком, який розгортається.
            let (shown, brief): (Vec<_>, Vec<_>) = list.iter().partition(|(t, _)| map.is_none_or(|m| has_points(t, &m.id, progress)));
            for (t, places) in shown {
                theme::card(ui, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        let name = RichText::new(&t.name).family(theme::semibold()).size(16.0);
                        if ui.link(name).on_hover_text(tr("Відкрити квест")).clicked() {
                            actions.push(RaidAction::OpenTask(t.id.clone()));
                        }
                        ui.label(theme::small(&t.trader.name));
                        if t.kappa_required {
                            theme::chip(ui, "Kappa", GOLD, theme::ACCENT_BG);
                        }
                        if map.is_none() && theme::icon_button(ui, theme::I_CLOSE, tr("Прибрати з плану")).clicked() {
                            actions.push(RaidAction::Unpick(t.id.clone()));
                        }
                    });
                    if places.len() > 1 {
                        let names: Vec<&str> = places.iter().map(|p| p.1.as_str()).collect();
                        ui.add(egui::Label::new(theme::small(theme::with_icon(theme::I_MAPS, &names.join(", ")))).wrap());
                    }
                    ui.add_space(4.0);
                    let step = ui.push_id(&t.id, |ui| steps::steps(ui, images, t, map.map(|m| m.id.as_str()), &ctx)).inner;
                    if let Some(a) = step {
                        actions.push(RaidAction::Step(t.id.clone(), a));
                    }
                });
                ui.add_space(8.0);
            }
            if brief.is_empty() {
                return;
            }
            theme::card(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(theme::small(tf!("Без точок на цій мапі: {}", brief.len())));
                for (t, _) in brief {
                    let head = RichText::new(format!("{} · {}", t.name, t.trader.name));
                    egui::CollapsingHeader::new(head).id_salt(("brief", &t.id)).show(ui, |ui| {
                        let step = ui.push_id(&t.id, |ui| steps::steps(ui, images, t, map.map(|m| m.id.as_str()), &ctx)).inner;
                        if let Some(a) = step {
                            actions.push(RaidAction::Step(t.id.clone(), a));
                        }
                        if ui.link(theme::with_icon(theme::I_INFO, tr("Відкрити квест"))).clicked() {
                            actions.push(RaidAction::OpenTask(t.id.clone()));
                        }
                    });
                }
            });
            ui.add_space(8.0);
        };
        // У вузькому вікні колонки були б нечитабельні — тоді групи одна під одною.
        if ui.available_width() < 620.0 {
            egui::ScrollArea::vertical().id_salt("plan_todo").auto_shrink([false, false]).show(ui, |ui| {
                for (title, list) in &groups {
                    group(ui, title, list);
                    ui.add_space(8.0);
                }
            });
            return;
        }
        ui.columns(2, |cols| {
            for (i, (title, list)) in groups.iter().enumerate() {
                egui::ScrollArea::vertical()
                    .id_salt(("plan_todo", i))
                    .auto_shrink([false, false])
                    .show(&mut cols[i], |ui| group(ui, title, list));
            }
        });
    }
}
/// Заголовок і кнопка праворуч; не вміщаються поруч — кнопка сама переноситься нижче.
fn title_row(ui: &mut egui::Ui, title: &str, button: impl FnOnce(&mut egui::Ui)) {
    let galley = egui::WidgetText::from(theme::title(title)).into_galley(ui, Some(egui::TextWrapMode::Extend), f32::INFINITY, egui::TextStyle::Heading);
    if ui.available_width() > galley.size().x + 200.0 {
        ui.horizontal(|ui| {
            ui.label(theme::title(title));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), button);
        });
    } else {
        ui.add(egui::Label::new(theme::title(title)).wrap());
        ui.horizontal(button);
    }
}

/// Чи є в квесті ще не виконаний крок з точкою на цій мапі.
fn has_points(task: &Task, map_id: &str, p: &Progress) -> bool {
    task.objectives.iter().enumerate().any(|(i, o)| !p.step_done(task, i) && !o.points_on(map_id).is_empty())
}

/// Згортний список квестів, які могли бути взяті до появи логів. Повертає підтверджений.
pub(super) fn doubt_list(ui: &mut egui::Ui, doubt: &[Task]) -> Option<String> {
    if doubt.is_empty() {
        return None;
    }
    let mut take = None;
    let head = RichText::new(tf!("Можливо, ви їх уже взяли ({})", doubt.len())).color(GOLD);
    egui::CollapsingHeader::new(head).id_salt("doubt_quests").default_open(true).show(ui, |ui| {
        ui.add(egui::Label::new(theme::small(tr("У логах гри немає запису, що ці квести прийнято: можливо, ви взяли їх раніше, ніж почалися логи. Позначте взяті — вони та їхні предмети з'являться в плані."))).wrap());
        egui::ScrollArea::vertical().id_salt("doubt_scroll").max_height(180.0).auto_shrink([false, true]).show(ui, |ui| {
            for t in doubt {
                ui.horizontal(|ui| {
                    if theme::icon_button(ui, theme::I_CHECK, tr("Позначити прийнятим")).clicked() {
                        take = Some(t.id.clone());
                    }
                    let goals: Vec<String> = t.objectives.iter().map(|o| format!("• {}", o.text())).collect();
                    ui.add(egui::Label::new(format!("{} · {}", t.name, t.trader.name)).truncate()).on_hover_text(goals.join("\n"));
                });
            }
        });
    });
    ui.add_space(6.0);
    take
}

enum RaidAction {
    /// Кнопка кроку квесту: (квест, що зробити).
    Step(String, StepAction),
    OpenTask(String),
    OpenMap(String),
    Pick(String),
    /// Квест уже прийнято в грі, хоч у логах цього немає.
    Take(String),
    Unpick(String),
    ClearPicked,
    SetKey(String, bool),
    SetHave(String, i64),
    ToggleLogs(bool),
    SetGameDir(String),
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::Named;

    #[test]
    fn counts_places_of_a_quest() {
        let map = |id: &str, slug: &str| MapInfo { id: id.into(), name: slug.to_uppercase(), normalized_name: slug.into(), ..Default::default() };
        let maps = [map("n", "night-factory"), map("d", "factory"), map("w", "woods")];
        let goal = |ids: &[&str], optional: bool| Objective {
            optional,
            maps: ids.iter().map(|i| Named { id: i.to_string(), name: i.to_string() }).collect(),
            ..Default::default()
        };
        let count = |objectives: Vec<Objective>| places(&Task { objectives, ..Default::default() }, &maps);
        let one = count(vec![goal(&["n", "d"], false), goal(&[], false), goal(&["w"], true)]);
        assert_eq!(one, [("factory".to_string(), "FACTORY".to_string())]);
        assert_eq!(count(vec![goal(&["d"], false), goal(&["w"], false)]).len(), 2);
        assert!(count(vec![goal(&[], false)]).is_empty());
    }

    #[test]
    fn done_steps_leave_the_map() {
        let goal = |id: &str, map: &str| Objective {
            id: id.into(),
            maps: vec![Named { id: map.into(), name: map.into() }],
            ..Default::default()
        };
        let t = Task { id: "t".into(), objectives: vec![goal("a", "woods"), goal("b", "woods"), goal("c", "customs")], ..Default::default() };
        let mut p = Progress::default();
        p.set_step(&t, 0, true);
        assert!(left_on(&t, "woods", &p), "на Лісі ще є крок");
        let ids: Vec<String> = undone(&t, &p).objectives.into_iter().map(|o| o.id).collect();
        assert_eq!(ids, ["b", "c"]);
        p.set_step(&t, 1, true);
        assert!(!left_on(&t, "woods", &p) && left_on(&t, "customs", &p));
    }
}
