//! Вкладка «Рейд»: які мапи пріоритетні, що взяти з собою, які ключі потрібні.
//! Також тут — синхронізація квестів з логів гри.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use eframe::egui::{self, RichText};

use super::collect::{counter, icon};
use super::livemap::{fmt_ago, latest_goons};
use super::{App, GOLD, GREEN, Msg, Payload, RED, Tab};
use crate::api::{ItemRef, MapInfo, Task};
use crate::gamelog::{self, LogUpdate, QuestEvent};

#[derive(Default)]
pub struct LogState {
    stop: Option<Arc<AtomicBool>>,
    ctx: Option<egui::Context>,
    pub game_dir: Option<String>,
    pub error: Option<String>,
    pub location: Option<String>,
    pub session_mode: Option<String>,
    pub recent: Vec<String>,
    dir_input: String,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Source {
    Active,
    Available,
}

pub struct RaidState {
    source: Source,
    kappa_only: bool,
    selected_map: Option<String>,
}

impl Default for RaidState {
    fn default() -> Self {
        Self {
            source: Source::Active,
            kappa_only: false,
            selected_map: None,
        }
    }
}

/// Чи стосується квест цієї мапи (обов'язкові цілі на ній або мапа квесту).
fn touches(task: &Task, map_id: &str) -> bool {
    task.map.as_ref().is_some_and(|m| m.id == map_id)
        || task
            .objectives
            .iter()
            .any(|o| !o.optional && o.on_map(map_id))
}

/// Предмет, який треба взяти з собою.
struct Bring {
    item: ItemRef,
    count: i64,
    why: BTreeSet<String>,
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

    pub(super) fn apply_log(&mut self, u: LogUpdate) {
        if u.game_dir.is_some() {
            self.log.game_dir = u.game_dir;
        }
        self.log.error = u.error;
        if u.location.is_some() {
            self.log.location = u.location;
        }
        if u.session_mode.is_some() {
            self.log.session_mode = u.session_mode;
        }
        let changed = !u.offsets.is_empty() || !u.events.is_empty();
        for (k, v) in u.offsets {
            self.progress.log_offsets.insert(k, v);
        }
        for e in &u.events {
            match e.kind {
                QuestEvent::Started => self.progress.set_active_in(&e.mode, &e.task_id, true),
                QuestEvent::Finished => {
                    self.progress.set_done_in(&e.mode, &e.task_id, true);
                    self.progress.set_active_in(&e.mode, &e.task_id, false);
                }
                QuestEvent::Failed => self.progress.set_active_in(&e.mode, &e.task_id, false),
            }
            if u.live {
                let name = self
                    .tasks
                    .data
                    .iter()
                    .find(|t| t.id == e.task_id)
                    .map(|t| t.name.clone())
                    .unwrap_or_else(|| e.task_id.clone());
                let what = match e.kind {
                    QuestEvent::Started => "прийнято",
                    QuestEvent::Finished => "виконано",
                    QuestEvent::Failed => "провалено",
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

    fn plan_tasks(&self) -> Vec<&Task> {
        self.tasks
            .data
            .iter()
            .filter(|t| !self.progress.is_done(&t.id))
            .filter(|t| !self.raid.kappa_only || t.kappa_required)
            .filter(|t| match self.raid.source {
                Source::Active => self.progress.is_active(&t.id),
                Source::Available => t
                    .task_requirements
                    .iter()
                    .all(|r| r.task.id.is_empty() || self.progress.is_done(&r.task.id)),
            })
            .collect()
    }

    fn current_map(&self) -> Option<&MapInfo> {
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
            .default_size(330.0)
            .show(ui, |ui| {
                ui.add_space(4.0);
                self.log_panel(ui, &mut actions);
                ui.separator();

                ui.horizontal(|ui| {
                    ui.selectable_value(&mut self.raid.source, Source::Active, "Прийняті квести");
                    ui.selectable_value(&mut self.raid.source, Source::Available, "Доступні");
                });
                ui.checkbox(&mut self.raid.kappa_only, "Лише для Kappa");
                if let Some((gmap, ago)) = latest_goons(self) {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(RichText::new("Goons:").strong().color(RED));
                        ui.label(format!("{gmap} · {}", fmt_ago(ago)));
                    });
                }
                ui.separator();

                if self.tasks.data.is_empty() || self.maps.data.is_empty() {
                    super::empty_state(ui, self.tasks.loading || self.maps.loading, "квестів і мап");
                    return;
                }
                let plan = self.plan_tasks();
                if plan.is_empty() {
                    ui.weak(match self.raid.source {
                        Source::Active => "Прийнятих квестів не знайдено. Увімкніть читання логів гри, візьміть прогрес з TarkovTracker (вкладка «Загін») або перемкніться на «Доступні».",
                        Source::Available => "Усі доступні квести виконано.",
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
                        let ts: Vec<&&Task> = plan.iter().filter(|t| touches(t, &m.id)).collect();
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

                ui.label(RichText::new("Пріоритет мап").strong().size(16.0));
                let current = self.current_map().map(|m| m.id.clone());
                egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                    for (i, (m, n, kappa)) in rows.iter().enumerate() {
                        let selected = self.raid.selected_map.as_deref() == Some(m.id.as_str());
                        let mut text = format!("{}. {} — квестів: {n}", i + 1, m.name);
                        if *kappa > 0 {
                            text.push_str(&format!(" (Kappa: {kappa})"));
                        }
                        if current.as_deref() == Some(m.id.as_str()) {
                            text.push_str("  ← ви тут");
                        }
                        let mut rt = RichText::new(text);
                        if i == 0 {
                            rt = rt.strong().color(GOLD);
                        }
                        if ui.selectable_label(selected, rt).clicked() {
                            select = Some(m.id.clone());
                        }
                    }
                    if anywhere > 0 {
                        ui.add_space(4.0);
                        ui.weak(format!("Ще {anywhere} квестів можна виконати на будь-якій мапі."));
                    }
                });
                if self.raid.selected_map.is_none()
                    && let Some((m, _, _)) = rows.first()
                {
                    select = Some(current.clone().unwrap_or_else(|| m.id.clone()));
                }
            });

        if select.is_some() {
            self.raid.selected_map = select;
        }

        egui::CentralPanel::default().show(ui, |ui| {
            let Some(map) = self
                .raid
                .selected_map
                .as_ref()
                .and_then(|id| self.maps.data.iter().find(|m| &m.id == id))
                .cloned()
            else {
                ui.centered_and_justified(|ui| {
                    ui.weak("Оберіть мапу ліворуч");
                });
                return;
            };
            self.raid_plan(ui, &map, &mut actions);
        });

        for a in actions {
            match a {
                RaidAction::OpenTask(id) => {
                    self.selected_task = Some(id);
                    self.tab = Tab::Quests;
                }
                RaidAction::OpenMap(id) => self.open_live_map(&id),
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

    fn log_panel(&mut self, ui: &mut egui::Ui, actions: &mut Vec<RaidAction>) {
        let mut on = self.progress.log_sync;
        if ui
            .checkbox(&mut on, RichText::new("Синхронізувати квести з гри").strong())
            .on_hover_text("Програма читає логи гри: прийняті й виконані квести позначаються самі")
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
                ui.weak(format!("Гра: {d}"));
            }
            (None, None) => {
                ui.weak("Пошук папки гри…");
            }
        }
        if self.log.error.is_some() || !self.progress.game_dir.is_empty() {
            ui.horizontal(|ui| {
                if self.log.dir_input.is_empty() {
                    self.log.dir_input = self.progress.game_dir.clone();
                }
                ui.add(
                    egui::TextEdit::singleline(&mut self.log.dir_input)
                        .hint_text(r"напр. G:\BSG")
                        .desired_width(200.0),
                );
                if ui.button("Застосувати").clicked() {
                    actions.push(RaidAction::SetGameDir(self.log.dir_input.trim().to_string()));
                }
            });
        }
        if let Some(m) = self.current_map() {
            ui.label(format!("Останній рейд: {}", m.name));
        }
        if let Some(mode) = &self.log.session_mode
            && *mode != self.progress.game_mode
        {
            let name = match mode.as_str() {
                "pve" => "PvE",
                "seasonal" => "Сезон",
                _ => "PvP",
            };
            ui.colored_label(GOLD, format!("Гра зараз у режимі {name} — перемкніть режим угорі, щоб бачити ці квести."));
        }
        for r in self.log.recent.iter().rev().take(3) {
            ui.colored_label(GREEN, r);
        }
    }

    fn raid_plan(&mut self, ui: &mut egui::Ui, map: &MapInfo, actions: &mut Vec<RaidAction>) {
        let tasks: Vec<Task> = self
            .plan_tasks()
            .into_iter()
            .filter(|t| touches(t, &map.id))
            .cloned()
            .collect();

        ui.horizontal(|ui| {
            ui.heading(RichText::new(format!("План рейду: {}", map.name)).strong());
            if ui.button("Відкрити на мапі").clicked() {
                actions.push(RaidAction::OpenMap(map.id.clone()));
            }
        });
        ui.separator();

        // Ключі та предмети з цілей на цій мапі.
        let mut keys: BTreeMap<Vec<String>, (Vec<ItemRef>, BTreeSet<String>)> = BTreeMap::new();
        let mut bring: BTreeMap<String, Bring> = BTreeMap::new();
        let mut find: BTreeMap<String, (ItemRef, BTreeSet<String>)> = BTreeMap::new();
        for t in &tasks {
            for o in t.objectives.iter().filter(|o| o.on_map(&map.id) || o.maps.is_empty()) {
                for opt in o.key_options() {
                    let mut ids: Vec<String> = opt.iter().map(|k| k.id.clone()).collect();
                    ids.sort();
                    let e = keys
                        .entry(ids)
                        .or_insert_with(|| (opt.iter().map(|k| (*k).clone()).collect(), BTreeSet::new()));
                    e.1.insert(t.name.clone());
                }
                if !o.on_map(&map.id) {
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

        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            // --- що взяти
            ui.label(RichText::new("Взяти з собою").strong().size(16.0));
            if bring.is_empty() {
                ui.weak("Нічого закладати чи використовувати не потрібно.");
            } else {
                egui::Grid::new("raid_bring").striped(true).num_columns(4).spacing([12.0, 6.0]).show(ui, |ui| {
                    for b in bring.values() {
                        icon(&mut self.images, ui, b.item.icon_link.as_deref(), 32.0);
                        ui.vertical(|ui| {
                            ui.label(RichText::new(&b.item.name).strong());
                            ui.weak(b.why.iter().cloned().collect::<Vec<_>>().join(", "));
                        });
                        let have = self.progress.collected(&b.item.id);
                        let txt = format!("потрібно {}", b.count);
                        if have >= b.count {
                            ui.colored_label(GREEN, txt);
                        } else {
                            ui.colored_label(RED, format!("{txt}, бракує {}", b.count - have));
                        }
                        if let Some(n) = counter(ui, &format!("raid_have_{}", b.item.id), have) {
                            actions.push(RaidAction::SetHave(b.item.id.clone(), n));
                        }
                        ui.end_row();
                    }
                });
            }

            // --- ключі
            ui.add_space(10.0);
            ui.label(RichText::new("Ключі").strong().size(16.0));
            if keys.is_empty() {
                ui.weak("Ключі для цих квестів не потрібні.");
            }
            let missing = keys
                .values()
                .filter(|(opts, _)| !opts.iter().any(|k| self.progress.has_key(&k.id)))
                .count();
            if missing > 0 {
                ui.colored_label(RED, format!("Бракує ключів: {missing}. Позначте ті, що вже є."));
            }
            for (opts, why) in keys.values() {
                ui.horizontal_wrapped(|ui| {
                    if opts.len() > 1 {
                        ui.label("Одне з:");
                    }
                    for k in opts {
                        icon(&mut self.images, ui, k.icon_link.as_deref(), 24.0);
                        let mut has = self.progress.has_key(&k.id);
                        if ui.checkbox(&mut has, &k.name).changed() {
                            actions.push(RaidAction::SetKey(k.id.clone(), has));
                        }
                    }
                    ui.weak(format!("— {}", why.iter().cloned().collect::<Vec<_>>().join(", ")));
                });
            }

            // --- знайти
            if !find.is_empty() {
                ui.add_space(10.0);
                ui.label(RichText::new("Знайти на локації").strong().size(16.0));
                for (item, why) in find.values() {
                    ui.horizontal(|ui| {
                        icon(&mut self.images, ui, item.icon_link.as_deref(), 24.0);
                        ui.label(&item.name);
                        ui.weak(format!("— {}", why.iter().cloned().collect::<Vec<_>>().join(", ")));
                    });
                }
            }

            // --- квести
            ui.add_space(10.0);
            ui.label(RichText::new(format!("Квести на цій мапі ({})", tasks.len())).strong().size(16.0));
            for t in &tasks {
                ui.horizontal(|ui| {
                    let mut name = RichText::new(&t.name).strong();
                    if t.kappa_required {
                        name = name.color(GOLD);
                    }
                    if ui.link(name).clicked() {
                        actions.push(RaidAction::OpenTask(t.id.clone()));
                    }
                    ui.weak(&t.trader.name);
                });
                for o in t.objectives.iter().filter(|o| o.on_map(&map.id) || (o.maps.is_empty() && !o.optional)) {
                    ui.horizontal_wrapped(|ui| {
                        ui.add_space(16.0);
                        ui.label(format!("• {}", o.description));
                        if o.optional {
                            ui.weak("(необов'язково)");
                        }
                    });
                }
            }
        });
    }
}

enum RaidAction {
    OpenTask(String),
    OpenMap(String),
    SetKey(String, bool),
    SetHave(String, i64),
    ToggleLogs(bool),
    SetGameDir(String),
}
