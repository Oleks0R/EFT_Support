//! Вкладка «Мапи»: жива мапа локації та довідка.

use eframe::egui::{self, RichText};

use super::{App, GOLD, Msg, Payload, RED, State, Tab, map_details, quests, theme};
use crate::api::{MapInfo, Task};
use crate::i18n::tr;
use crate::mapview::{self, MapMeta, MapView, QuestMark, QuestPoints};
use crate::store;

pub struct LiveMapState {
    metas: Vec<MapMeta>,
    loading: bool,
    error: Option<String>,
    pub view: MapView,
    pub(super) show_info: bool,
}

impl Default for LiveMapState {
    fn default() -> Self {
        Self {
            metas: Vec::new(),
            loading: false,
            error: None,
            view: MapView::default(),
            show_info: false,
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

impl App {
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
        ui.horizontal(|ui| {
            ui.heading(RichText::new(&map.name).strong());
            ui.separator();
            ui.selectable_value(&mut self.live.show_info, false, tr("Мапа"));
            ui.selectable_value(&mut self.live.show_info, true, tr("Інформація"));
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
        let App { live, images, progress, tasks, .. } = self;
        let marks: Vec<QuestMark> = order
            .iter()
            .enumerate()
            .filter_map(|(i, id)| {
                let task = tasks.data.iter().find(|t| &t.id == id)?;
                Some(QuestMark { task, number: i + 1, color: mapview::quest_color(i) })
            })
            .collect();
        let has_key = |id: &str| progress.has_key(id);
        match live.view.show(ui, images, &meta, map, &marks, &has_key) {
            Some(mapview::MapAction::OpenTask(id)) => {
                self.selected_task = Some(id);
                self.tab = Tab::Quests;
            }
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
        let mine_only = self.live.view.quest_points == QuestPoints::Mine;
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
                let n: usize = t.objectives.iter().map(|o| o.points_on(&map.id).len()).sum();
                let here = n > 0 || t.map.as_ref().is_some_and(|m| m.id == map.id);
                here.then_some((t, n))
            })
            .collect();
        out.sort_by(|a, b| {
            let active = |t: &Task| !self.progress.is_active(&t.id);
            active(a.0).cmp(&active(b.0)).then(a.0.name.cmp(&b.0.name))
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
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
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
                        ui.label(theme::small(format!("{} · {}", t.trader.name, pts)));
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
                            self.live.view.focus = MapView::task_center(m, map, t);
                        }
                    }
                }
                resp.on_hover_text(tr("Клік — показати на мапі, подвійний клік — відкрити квест"));
            }
        });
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
            self.selected_task = Some(id);
            self.tab = Tab::Quests;
        }
    }
    /// Відкрити мапу у вкладці «Мапи» з точками квестів.
    pub(super) fn open_live_map(&mut self, map_id: &str) {
        self.selected_map = Some(map_id.to_string());
        self.live.show_info = false;
        self.tab = Tab::Maps;
    }
}
