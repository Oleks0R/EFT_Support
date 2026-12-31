//! Вкладка «Мапи»: жива мапа локації та довідка.

use eframe::egui::{self, RichText};

use super::{App, GOLD, GREEN, Msg, Payload, RED, State, Tab, collect, map_details, quests, raid, theme};
use crate::api::{MapInfo, Task};
use crate::i18n::tr;
use crate::mapview::{self, MapMeta, MapView, QuestMark, QuestPoints};
use crate::store;
use super::photo_view::PhotoView;

pub struct LiveMapState {
    pub(super) metas: Vec<MapMeta>,
    loading: bool,
    error: Option<String>,
    pub view: MapView,
    pub(super) show_info: bool,
    /// Екран рейду: поруч з мапою прийняті квести, ключі й предмети саме для неї.
    pub(super) raid: bool,
}

impl Default for LiveMapState {
    fn default() -> Self {
        Self {
            metas: Vec::new(),
            loading: false,
            error: None,
            view: MapView::default(),
            show_info: false,
            raid: false,
        }
    }
}

impl LiveMapState {
    /// Список локацій з геометрії мап — коли tarkov.dev API недоступне.
    pub fn fallback_maps(&self) -> Vec<MapInfo> {
        let mut seen = std::collections::BTreeSet::new();
        self.metas
            .iter()
            .filter(|m| seen.insert(m.key.clone()))
            .map(|m| MapInfo {
                id: m.key.clone(),
                name: m
                    .key
                    .split('-')
                    .map(|w| {
                        let mut c = w.chars();
                        c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default()
                    })
                    .collect::<Vec<_>>()
                    .join(" "),
                normalized_name: m.key.clone(),
                ..Default::default()
            })
            .collect()
    }

    pub fn apply_meta(&mut self, r: Result<Vec<MapMeta>, String>) {
        self.loading = false;
        match r {
            Ok(m) => {
                self.metas = m;
                self.error = None;
            }
            Err(e) => self.error = Some(e),
        }
    }
}

/// Кружечок з номером квесту в його кольорі — як шпилька на мапі.
fn quest_badge(ui: &mut egui::Ui, number: usize, color: egui::Color32, on_map: bool, active: bool) {
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(26.0, 26.0), egui::Sense::hover());
    let c = rect.center();
    // Прийнятий квест — золоте кільце навколо номера.
    if active {
        ui.painter().circle_stroke(c, 12.5, egui::Stroke::new(1.8, GOLD));
    }
    resp.on_hover_text(if active { tr("Прийнятий квест") } else { tr("Доступний квест") });
    if on_map {
        ui.painter().circle(c, 10.0, color, egui::Stroke::new(1.5, egui::Color32::from_rgb(12, 12, 14)));
        ui.painter().text(c, egui::Align2::CENTER_CENTER, number.to_string(), egui::FontId::new(11.5, theme::semibold()), egui::Color32::from_rgb(16, 16, 18));
    } else {
        // Квест без точок: лише контур, номер не займаємо кольором.
        ui.painter().circle_stroke(c, 9.5, egui::Stroke::new(1.5, theme::MUTED));
        ui.painter().text(c, egui::Align2::CENTER_CENTER, number.to_string(), egui::FontId::new(11.0, theme::semibold()), theme::MUTED);
    }
}

/// Найсвіжіший звіт про Goons: (назва мапи, скільки секунд тому).
pub fn latest_goons(app: &App) -> Option<(String, u64)> {
    app.goons
        .data
        .iter()
        .filter_map(|g| Some((g.map.as_ref()?.name.clone(), g.unix_secs()?)))
        .max_by_key(|(_, t)| *t)
        .map(|(name, t)| (name, store::now().saturating_sub(t)))
}

pub fn fmt_ago(secs: u64) -> String {
    match secs {
        0..60 => tr("щойно").into(),
        60..3600 => tf!("{} хв тому", secs / 60),
        3600..86400 => tf!("{} год тому", secs / 3600),
        _ => tf!("{} дн тому", secs / 86400),
    }
}

/// Чи це хтось із Goons.
pub(super) fn is_goon(normalized_name: &str) -> bool {
    ["knight", "big-pipe", "birdeye"].contains(&normalized_name)
}

impl App {
    /// Рядок «Goons: мапа · коли бачили». За наведенням — попередні звіти.
    pub(super) fn goons_line(&self, ui: &mut egui::Ui) {
        let Some((map, ago)) = latest_goons(self) else { return };
        let r = ui.horizontal_wrapped(|ui| {
            theme::chip(ui, theme::with_icon(theme::I_WARN, "Goons"), super::RED, theme::RED_BG);
            ui.label(RichText::new(map).family(theme::semibold()));
            ui.label(theme::small(fmt_ago(ago)));
        });
        let now = store::now();
        let mut seen: Vec<(u64, &str)> =
            self.goons.data.iter().filter_map(|g| Some((now.saturating_sub(g.unix_secs()?), g.map.as_ref()?.name.as_str()))).collect();
        seen.sort();
        let list: Vec<String> = seen.iter().take(6).map(|(t, m)| format!("{m} · {}", fmt_ago(*t))).collect();
        r.response.on_hover_text(format!("{}\n{}", tr("Де гравці бачили Goons останнім часом:"), list.join("\n")));
    }

    pub(super) fn load_map_meta(&mut self, ctx: &egui::Context, force: bool) {
        self.live.loading = true;
        let tx = self.tx.clone();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let r = mapview::load_meta(force);
            let _ = tx.send(Msg {
                tag: String::new(),
                payload: Payload::MapMeta(r),
            });
            ctx.request_repaint();
        });
    }

    pub(super) fn live_map_central(&mut self, ui: &mut egui::Ui, map: &MapInfo) {
        ui.horizontal_wrapped(|ui| {
            ui.heading(RichText::new(&map.name).strong());
            ui.separator();
            ui.selectable_value(&mut self.live.show_info, false, tr("Мапа"));
            ui.selectable_value(&mut self.live.show_info, true, tr("Інформація"));
            ui.toggle_value(&mut self.live.raid, theme::with_icon(theme::I_RAID, tr("Екран рейду")))
                .on_hover_text(tr("Ваші прийняті квести, ключі й предмети для цієї мапи. Відкривається сам, коли починається рейд."));
            if let Some((gmap, ago)) = latest_goons(self) {
                ui.separator();
                let here = gmap == map.name;
                let text = format!("Goons: {gmap} ({})", fmt_ago(ago));
                if here {
                    ui.colored_label(RED, RichText::new(text).strong());
                } else {
                    ui.weak(text);
                }
            }
        });

        if self.live.show_info {
            map_details(ui, map);
            return;
        }

        let Some(meta) = mapview::meta_for(&self.live.metas, map).cloned() else {
            ui.add_space(10.0);
            if self.live.loading {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(tr("Завантаження геометрії мап…"));
                });
            } else if let Some(e) = &self.live.error {
                ui.colored_label(RED, tf!("Не вдалося завантажити мапи: {}", e));
                if ui.button(tr("Спробувати ще")).clicked() {
                    let ctx = ui.ctx().clone();
                    self.load_map_meta(&ctx, true);
                }
            } else {
                ui.weak(tr("Для цієї локації немає інтерактивної мапи."));
                map_details(ui, map);
            }
            return;
        };

        self.live.view.controls(ui, &meta);
        if map.extracts.iter().all(|e| e.position.is_none()) {
            ui.colored_label(
                GOLD,
                tr("Координати виходів ще не завантажені з tarkov.dev — натисніть «Оновити дані», коли API буде доступне."),
            );
        }

        // Номер і колір квесту — за його місцем у списку праворуч.
        let order: Vec<String> = self.map_quests(map).iter().map(|(t, _)| t.id.clone()).collect();
        let App { live, images, progress, tasks, items, .. } = self;
        let marks: Vec<QuestMark> = order
            .iter()
            .enumerate()
            .filter_map(|(i, id)| {
                let task = tasks.data.iter().find(|t| &t.id == id)?;
                let done = (0..task.objectives.len()).map(|s| progress.step_done(task, s)).collect();
                Some(QuestMark { task, number: i + 1, color: mapview::quest_color(i), done })
            })
            .collect();
        let has_key = |id: &str| progress.has_key(id);
        // Правила виходів сезон змінив лише на цих локаціях.
        const SEASON: [&str; 8] =
            ["ground-zero", "ground-zero-21", "interchange", "customs", "woods", "shoreline", "lighthouse", "streets-of-tarkov"];
        live.view.seasonal = progress.game_mode == "seasonal" && SEASON.contains(&map.normalized_name.as_str());
        let doors = super::doors::Doors { map, items: &items.data, tasks: &tasks.data, progress };
        let door = |ui: &mut egui::Ui, images: &mut crate::images::ImageCache, l: &crate::api::Lock| doors.show(ui, images, l);
        match live.view.show(ui, images, &meta, map, &marks, &has_key, &door) {
            Some(mapview::MapAction::OwnKey(id, on)) => {
                self.progress.set_key(&id, on);
                self.progress.save();
            }
            Some(mapview::MapAction::OpenKey(id)) => self.open_key(id),
            Some(mapview::MapAction::CloseDoor) => {}
            Some(mapview::MapAction::OpenTask(id)) => {
                self.open_task(id);
            }
            Some(mapview::MapAction::Step(id, step, on)) => self.set_step(&id, step, on),
            Some(mapview::MapAction::Done(id)) => {
                self.progress.set_done(&id, true);
                self.progress.save();
                let ctx = ui.ctx().clone();
                self.tracker_write(&ctx, &id, true);
                if self.live.view.highlight_task.as_deref() == Some(id.as_str()) {
                    self.live.view.highlight_task = None;
                }
            }
            None => {}
        }
    }

    /// Невиконані квести цієї мапи, які зараз варто показувати (з кількістю точок).
    fn map_quests(&self, map: &MapInfo) -> Vec<(&Task, usize)> {
        let level = self.progress.level();
        let mine_only = self.live.raid || self.live.view.quest_points == QuestPoints::Mine;
        let mut out: Vec<(&Task, usize)> = self
            .tasks
            .data
            .iter()
            .filter(|t| quests::for_faction(t, &self.progress))
            .filter(|t| {
                // Квест, відкритий кнопкою «Показати на мапі», видно в будь-якому стані.
                self.live.view.highlight_task.as_deref() == Some(t.id.as_str())
                    || match quests::state(t, &self.progress, level) {
                        State::Active => true,
                        State::Available => !mine_only,
                        _ => false,
                    }
            })
            .filter_map(|t| {
                let n: usize = t
                    .objectives
                    .iter()
                    .enumerate()
                    .filter(|(i, _)| !self.progress.step_done(t, *i))
                    .map(|(_, o)| o.points_on(&map.id).len())
                    .sum();
                // Ціль «убити на цій локації» точок не має, але виконують її саме тут.
                let here = n > 0 || raid::left_on(t, &map.id, &self.progress);
                here.then_some((t, n))
            })
            .collect();
        out.sort_by(|a, b| {
            let active = |t: &Task| !self.progress.is_active(&t.id);
            // Квести з точками — вище: їх видно на мапі.
            active(a.0).cmp(&active(b.0)).then((a.1 == 0).cmp(&(b.1 == 0))).then(a.0.name.cmp(&b.0.name))
        });
        out
    }

    /// Ліва панель вкладки «Мапи»: шари поточної мапи.
    pub(super) fn map_layers_panel(&mut self, ui: &mut egui::Ui, map: &MapInfo) {
        let n: usize = self.map_quests(map).iter().map(|(_, n)| n).sum();
        self.live.view.layers_panel(ui, map, n);
    }

    /// Права панель: актуальні квести на цій мапі.
    pub(super) fn map_quests_panel(&mut self, ui: &mut egui::Ui, map: &MapInfo) {
        ui.label(theme::subtitle(tr("Актуальні квести")));
        ui.label(theme::small(if self.live.view.quest_points == QuestPoints::Mine {
            tr("Прийняті квести на цій мапі")
        } else {
            tr("Прийняті й доступні квести на цій мапі")
        }));
        ui.add_space(6.0);
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| self.map_quest_rows(ui, map, false));
    }

    /// Рядки квестів мапи; `goals` — ще й що саме тут зробити.
    fn map_quest_rows(&mut self, ui: &mut egui::Ui, map: &MapInfo, goals: bool) {
        let meta = mapview::meta_for(&self.live.metas, map).cloned();
        let list: Vec<(Task, usize, bool)> = self
            .map_quests(map)
            .into_iter()
            .map(|(t, n)| (t.clone(), n, self.progress.is_active(&t.id)))
            .collect();
        if list.is_empty() {
            ui.label(theme::muted(tr("Тут немає квестів, які можна виконати зараз.")));
            return;
        }
        let mut done: Option<String> = None;
        let mut open: Option<String> = None;
        let mut photos = None;
        let mut step: Option<(String, usize, bool)> = None;
        let mut count: Option<(String, usize, i64)> = None;
        ui.scope(|ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            for (i, (t, n, active)) in list.iter().enumerate() {
                let selected = self.live.view.highlight_task.as_deref() == Some(t.id.as_str());
                let resp = theme::row(ui, selected, 44.0, |ui| {
                    quest_badge(ui, i + 1, mapview::quest_color(i), *n > 0, *active);
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 0.0;
                        ui.set_max_width(ui.available_width() - 34.0);
                        ui.add(egui::Label::new(&t.name).truncate());
                        let pts = if *n > 0 { tf!("точок: {}", n) } else { tr("без точок на мапі").into() };
                        ui.add(egui::Label::new(theme::small(format!("{} · {}", t.trader.name, pts))).truncate());
                    });
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if theme::icon_button(ui, theme::I_CHECK, tr("Позначити виконаним")).clicked() {
                            done = Some(t.id.clone());
                        }
                    });
                });
                if resp.double_clicked() {
                    open = Some(t.id.clone());
                } else if resp.clicked() {
                    if selected {
                        self.live.view.highlight_task = None;
                    } else {
                        self.live.view.highlight_task = Some(t.id.clone());
                        if let Some(m) = &meta {
                            let left = raid::undone(t, &self.progress);
                            self.live.view.focus = MapView::task_center(m, map, &left);
                            let first = left.objectives.iter().flat_map(|o| o.points_on(&map.id)).next();
                            self.live.view.layer = first.and_then(|p| m.floor_of(p));
                        }
                    }
                }
                resp.on_hover_text(tr("Клік — показати на мапі, подвійний клік — відкрити квест"));
                if goals {
                    let here = |o: &crate::api::Objective| o.on_map(&map.id) || (o.maps.is_empty() && !o.optional);
                    for (si, o) in t.objectives.iter().enumerate().filter(|(_, o)| here(o)) {
                        let ready = self.progress.step_done(t, si);
                        ui.horizontal_top(|ui| {
                            ui.add_space(34.0);
                            ui.vertical(|ui| {
                                ui.set_width((ui.available_width() - 44.0).max(80.0));
                                ui.add(egui::Label::new(super::steps::step_text(o, ready).size(13.0)).wrap());
                                if !ready && let Some(n) = super::steps::count_row(ui, t, si, &self.progress) {
                                    count = Some((t.id.clone(), si, n));
                                }
                            });
                            if super::steps::done_button(ui, ready) {
                                step = Some((t.id.clone(), si, !ready));
                            }
                        });
                        if ready {
                            continue;
                        }
                        ui.horizontal_top(|ui| {
                            ui.add_space(34.0);
                            super::steps::place_on(ui, t, o, map, &self.live.metas);
                        });
                        if super::steps::has_place(o, &o.maps.iter().collect::<Vec<_>>())
                            && let Some(r) = PhotoView::new(t, o, &self.photos, Some(map), &[&map.id])
                            && r.count() > 0
                        {
                            ui.horizontal(|ui| {
                                ui.add_space(34.0);
                                if ui.link(theme::with_icon(theme::I_PHOTO, &tf!("Фото ({})", r.count()))).clicked() {
                                    photos = Some(r);
                                }
                            });
                        }
                    }
                    ui.add_space(6.0);
                }
            }
        });
        if photos.is_some() {
            self.photo_view = photos;
        }
        if let Some((id, i, on)) = step {
            self.set_step(&id, i, on);
        }
        if let Some((id, i, n)) = count {
            self.set_step_count(&id, i, n);
        }
        if let Some(id) = done {
            self.progress.set_done(&id, true);
            self.progress.save();
            let ctx = ui.ctx().clone();
            self.tracker_write(&ctx, &id, true);
            if self.live.view.highlight_task.as_deref() == Some(id.as_str()) {
                self.live.view.highlight_task = None;
            }
        }
        if let Some(id) = open {
            self.open_task(id);
        }
    }

    /// Права панель екрана рейду: квести з цілями, ключі та предмети для цієї мапи.
    pub(super) fn raid_screen_panel(&mut self, ui: &mut egui::Ui, map: &MapInfo) {
        let tasks: Vec<Task> = self
            .tasks
            .data
            .iter()
            .filter(|t| self.progress.is_active(&t.id) && !self.progress.is_done(&t.id) && raid::left_on(t, &map.id, &self.progress))
            .map(|t| raid::undone(t, &self.progress))
            .collect();
        let need = raid::needs(&tasks, &|o| o.on_map(&map.id));
        let farm: Vec<_> = super::keys::farm_keys(map).into_iter().filter(|(k, _)| self.progress.has_key(&k.id)).collect();
        let why = |w: &std::collections::BTreeSet<String>| w.iter().cloned().collect::<Vec<_>>().join(", ");
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            self.mode_warning(ui);
            theme::section(ui, theme::I_QUESTS, tr("Ваші квести тут"), |ui| self.map_quest_rows(ui, map, true));
            let doubt = self.maybe_taken(&map.id);
            if !doubt.is_empty() {
                ui.add_space(8.0);
            }
            if let Some(id) = raid::doubt_list(ui, &doubt) {
                let ctx = ui.ctx().clone();
                self.set_taken(&ctx, &id, true);
            }
            if !need.keys.is_empty() || !farm.is_empty() {
                ui.add_space(8.0);
                theme::section(ui, theme::I_KEY, tr("Ключі"), |ui| {
                    for (opts, w) in need.keys.values() {
                        let has = opts.iter().any(|k| self.progress.has_key(&k.id));
                        for (i, k) in opts.iter().enumerate() {
                            ui.horizontal(|ui| {
                                collect::icon(&mut self.images, ui, k.icon_link.as_deref(), 28.0);
                                if i > 0 {
                                    ui.label(theme::small(tr("або")));
                                }
                                if self.progress.has_key(&k.id) {
                                    theme::chip(ui, tr("є"), GREEN, theme::GREEN_BG);
                                } else if !has && i == 0 {
                                    theme::chip(ui, tr("немає"), RED, theme::RED_BG);
                                }
                                ui.add(egui::Label::new(&k.name).truncate());
                            });
                        }
                        ui.label(theme::small(why(w)));
                    }
                    if !farm.is_empty() {
                        ui.add_space(4.0);
                        ui.label(theme::small(tr("Ваші ключі для фарму")));
                        for (k, _) in &farm {
                            ui.horizontal(|ui| {
                                collect::icon(&mut self.images, ui, k.icon_link.as_deref(), 28.0);
                                ui.add(egui::Label::new(&k.name).truncate());
                            });
                        }
                    }
                });
            }
            if !need.bring.is_empty() {
                ui.add_space(8.0);
                theme::section(ui, theme::I_COLLECT, tr("Взяти з собою"), |ui| {
                    for b in need.bring.values() {
                        ui.horizontal(|ui| {
                            collect::icon(&mut self.images, ui, b.item.icon_link.as_deref(), 28.0);
                            ui.label(RichText::new(format!("×{}", b.count)).color(GOLD));
                            ui.add(egui::Label::new(&b.item.name).truncate());
                        })
                        .response
                        .on_hover_text(why(&b.why));
                    }
                });
            }
            if !need.find.is_empty() {
                ui.add_space(8.0);
                theme::section(ui, theme::I_SEARCH, tr("Знайти на локації"), |ui| {
                    for (item, w) in need.find.values() {
                        ui.horizontal(|ui| {
                            collect::icon(&mut self.images, ui, item.icon_link.as_deref(), 28.0);
                            ui.add(egui::Label::new(&item.name).truncate());
                        })
                        .response
                        .on_hover_text(why(w));
                    }
                });
            }
        });
    }

    /// Відкрити мапу у вкладці «Мапи» з точками квестів.
    pub(super) fn open_live_map(&mut self, map_id: &str) {
        self.selected_map = Some(map_id.to_string());
        self.live.show_info = false;
        self.tab = Tab::Maps;
    }
}
