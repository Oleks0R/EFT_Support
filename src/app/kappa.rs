//! «Шлях до Каппи»: що лишилось зробити, щоб здати «Collector» і отримати контейнер Kappa.
//! Вимоги беруться з даних tarkov.dev, тож після змін у грі екран оновлюється сам.

use eframe::egui::{self, RichText};

use super::{App, GOLD, GREEN, QuestAction, Tab, collect, state_look, theme};
use crate::api::{ItemRef, Task};
use crate::i18n::tr;
use crate::quests::{self, State};

/// Квест «Collector»: його нагорода — контейнер Kappa.
const COLLECTOR: &str = "5c51aac186f77432ea65c552";

struct Step {
    id: String,
    name: String,
    trader: String,
    map: Option<String>,
    state: State,
    /// Скільки ще невиконаних квестів шляху чекають на цей.
    blocks: usize,
    /// Чому квест ще закритий.
    why: String,
    /// Попередні квести виконано: чекати лишилось лише на рівень або сюжет гри.
    next: bool,
}

impl App {
    fn kappa_steps(&self) -> Vec<Step> {
        let level = self.progress.level();
        quests::kappa_path(&self.tasks.data, &self.progress)
            .into_iter()
            .map(|(i, blocks)| {
                let t = &self.tasks.data[i];
                let state = quests::state(t, &self.progress, level);
                let unmet: Vec<&str> = t
                    .task_requirements
                    .iter()
                    .filter(|r| !quests::requirement_met(r, &self.progress))
                    .map(|r| r.task.name.as_str())
                    .collect();
                let mut why = Vec::new();
                if state == State::Locked {
                    if !unmet.is_empty() {
                        why.push(tf!("після: {}", unmet.join(", ")));
                    }
                    if level > 0 && t.min_player_level > level {
                        why.push(tf!("потрібен рівень {}", t.min_player_level));
                    }
                    if let Some((text, false)) = quests::gate_text(t, &self.tasks.data, &self.progress) {
                        why.push(text);
                    }
                }
                if state == State::Failed {
                    why.push(if t.restartable { tr("можна взяти ще раз у торговця").to_string() } else { tr("провалено").to_string() });
                }
                Step {
                    id: t.id.clone(),
                    name: t.name.clone(),
                    trader: t.trader.name.clone(),
                    map: t.map.as_ref().map(|m| m.name.clone()),
                    state,
                    blocks,
                    why: why.join(" · "),
                    next: unmet.is_empty(),
                }
            })
            .collect()
    }

    pub(super) fn kappa_view(&mut self, ui: &mut egui::Ui) -> Option<QuestAction> {
        let steps = self.kappa_steps();
        if steps.is_empty() {
            super::empty_state(ui, self.tasks.loading, tr("квестів"));
            return None;
        }
        let collector: Option<Task> = self.tasks.data.iter().find(|t| t.id == COLLECTOR).cloned();
        let items: Vec<(ItemRef, i64)> = collector
            .iter()
            .flat_map(|t| &t.objectives)
            .filter(|o| o.r#type == "giveItem" && !o.optional)
            .filter_map(|o| o.items().next().map(|i| (i.clone(), o.count.max(1))))
            .collect();
        let finished = collector.as_ref().is_some_and(|t| self.progress.is_done(&t.id));
        let have = items.iter().filter(|(i, n)| finished || self.progress.collected(&i.id) >= *n).count();
        let done = steps.iter().filter(|s| s.state == State::Done).count();

        let mut action = None;
        let mut open_item: Option<String> = None;
        let mut set_have: Option<(String, i64)> = None;
        egui::ScrollArea::vertical().id_salt("kappa").auto_shrink([false, false]).show(ui, |ui| {
            ui.horizontal(|ui| {
                theme::stat(ui, 150.0, tr("Квести"), RichText::new(format!("{done}/{}", steps.len())).color(GOLD));
                if !items.is_empty() {
                    theme::stat(ui, 150.0, tr("Предмети"), RichText::new(format!("{have}/{}", items.len())).color(GOLD));
                }
                if let Some(t) = collector.as_ref().filter(|t| t.min_player_level > 0) {
                    let level = self.progress.level();
                    let col = if level >= t.min_player_level { GREEN } else { GOLD };
                    let shown = if level > 0 { level.to_string() } else { "—".into() };
                    theme::stat(ui, 150.0, tr("Рівень"), RichText::new(format!("{shown}/{}", t.min_player_level)).color(col));
                }
            });
            ui.add_space(8.0);

            if finished {
                ui.label(RichText::new(theme::with_icon(theme::I_TROPHY, tr("Каппу отримано: Collector виконано."))).color(GREEN));
                ui.add_space(8.0);
            }

            // Спершу те, що можна робити зараз, — від квесту, який відкриває найбільше.
            let mut now: Vec<&Step> = steps.iter().filter(|s| s.state != State::Done && s.next).collect();
            now.sort_by_key(|s| (matches!(s.state, State::Locked | State::Failed), std::cmp::Reverse(s.blocks)));
            let later: Vec<&Step> = steps.iter().filter(|s| s.state != State::Done && !s.next).collect();
            for (icon, head, list) in [
                (theme::I_QUESTS, tr("Що робити далі"), &now),
                (theme::I_LOCK, tr("Потім"), &later),
            ] {
                if list.is_empty() {
                    continue;
                }
                theme::section(ui, icon, head, |ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    for s in list {
                        self.kappa_row(ui, s, &mut action);
                    }
                });
                ui.add_space(8.0);
            }

            if let Some(t) = collector.as_ref().filter(|t| !finished && !t.trader_requirements.is_empty()) {
                theme::section(ui, theme::I_TRADE, tr("Умови торговців для Collector"), |ui| {
                    ui.horizontal_wrapped(|ui| {
                        for r in &t.trader_requirements {
                            let txt = if r.kind == "level" {
                                format!("{} LL{}", r.trader.name, r.value)
                            } else {
                                tf!("{}: репутація {}", r.trader.name, r.value)
                            };
                            theme::chip(ui, txt, theme::TEXT, theme::CARD_HI);
                        }
                    });
                    ui.label(theme::small(tr("Ваших рівнів довіри програма не знає — звірте їх у грі.")));
                });
                ui.add_space(8.0);
            }

            if !items.is_empty() && !finished {
                theme::section(ui, theme::I_COLLECT, &tf!("Предмети для Collector ({}/{})", have, items.len()), |ui| {
                    ui.label(theme::small(tr("Усі мають бути знайдені в рейді. Позначайте ті, що вже є: позначки спільні зі «Схованкою» та планом рейду.")));
                    ui.add_space(4.0);
                    // Незібрані — першими.
                    let mut order: Vec<&(ItemRef, i64)> = items.iter().collect();
                    order.sort_by_key(|(i, n)| self.progress.collected(&i.id) >= *n);
                    let cols = ((ui.available_width() / 290.0) as usize).clamp(1, 4);
                    let w = ui.available_width() / cols as f32 - 8.0;
                    for line in order.chunks(cols) {
                        ui.horizontal(|ui| {
                            for (item, n) in line {
                                ui.allocate_ui_with_layout(egui::vec2(w, 34.0), egui::Layout::left_to_right(egui::Align::Center), |ui| {
                                    ui.set_width(w);
                                    let mut on = self.progress.collected(&item.id) >= *n;
                                    if ui.checkbox(&mut on, "").on_hover_text(tr("Уже є")).changed() {
                                        set_have = Some((item.id.clone(), if on { *n } else { 0 }));
                                    }
                                    collect::icon(&mut self.images, ui, item.icon_link.as_deref(), 30.0);
                                    let mut name = RichText::new(&item.name);
                                    if on {
                                        name = name.color(theme::MUTED);
                                    }
                                    let link = ui.add(egui::Label::new(name).truncate().sense(egui::Sense::click()));
                                    if link.on_hover_text(tr("Відкрити ціни предмета")).clicked() {
                                        open_item = Some(item.id.clone());
                                    }
                                });
                            }
                        });
                    }
                });
                ui.add_space(8.0);
            }

            if done > 0 {
                theme::section(ui, theme::I_DONE, tr("Уже виконано"), |ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    for s in steps.iter().filter(|s| s.state == State::Done) {
                        self.kappa_row(ui, s, &mut action);
                    }
                });
            }
        });

        if let Some((id, n)) = set_have {
            self.progress.set_collected(&id, n);
            self.progress.save();
        }
        if let Some(id) = open_item {
            self.selected_item = Some(id);
            self.tab = Tab::Prices;
        }
        action
    }

    fn kappa_row(&self, ui: &mut egui::Ui, s: &Step, action: &mut Option<QuestAction>) {
        theme::row(ui, false, 44.0, |ui| {
            let (ic, col, tip) = state_look(s.state);
            ui.label(RichText::new(ic).color(col)).on_hover_text(tip);
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                // Кнопка «В план рейду» є лише в тих, що вже можна робити.
                let right = if matches!(s.state, State::Active | State::Available) { 260.0 } else { 90.0 };
                ui.set_max_width((ui.available_width() - right).max(160.0));
                let mut name = RichText::new(&s.name).family(theme::semibold());
                if s.state == State::Done {
                    name = name.color(theme::MUTED);
                }
                if ui.link(name).on_hover_text(tr("Відкрити квест")).clicked() {
                    *action = Some(QuestAction::Open(s.id.clone()));
                }
                let mut sub = s.trader.clone();
                for part in [s.map.as_deref().unwrap_or_default(), s.why.as_str()] {
                    if !part.is_empty() {
                        sub.push_str(" · ");
                        sub.push_str(part);
                    }
                }
                ui.add(egui::Label::new(theme::small(sub)).truncate());
            });
            if s.state == State::Done {
                return;
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if matches!(s.state, State::Active | State::Available) {
                    let planned = self.progress.raid_picked.contains(&s.id);
                    let label = if planned { theme::with_icon(theme::I_CHECK, tr("У плані рейду")) } else { tr("В план рейду").to_string() };
                    if ui.button(label).clicked() {
                        *action = Some(QuestAction::TogglePlan(s.id.clone()));
                    }
                }
                if s.blocks > 0 {
                    ui.label(theme::small(tf!("блокує: {}", s.blocks)))
                        .on_hover_text(tr("Скільки квестів шляху відкриються лише після цього"));
                }
            });
        });
    }
}
