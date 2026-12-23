//! «Звірити з грою»: квести, здані до появи логів, програма вважає доступними.
//! Гравець позначає ті, що бачить у торговця в грі, а решта після перегляду стає виконаною.

use std::collections::BTreeSet;

use eframe::egui::{self, RichText};

use super::{App, GOLD, GREEN, theme};
use crate::api::Task;
use crate::i18n::tr;
use crate::quests;

#[derive(Default)]
pub(super) struct CheckState {
    trader: Option<String>,
    /// Позначені «бачу в грі».
    visible: BTreeSet<String>,
    /// Позначені «здано» серед тих, що можуть бути ще закриті.
    done: BTreeSet<String>,
    /// Перегляд перед збереженням: (квест, назва, позначити виконаним).
    confirm: Option<Vec<(String, String, bool)>>,
    /// Останні збережені — щоб можна було скасувати: (виконані, підтверджені доступними).
    last: Option<(Vec<String>, Vec<String>)>,
}

struct Quest {
    id: String,
    name: String,
    info: String,
    goals: String,
}

impl Quest {
    fn new(t: &Task, all: &[Task], p: &crate::store::Progress) -> Self {
        let mut info = Vec::new();
        if t.min_player_level > 0 {
            info.push(tf!("рівень {}", t.min_player_level));
        }
        if let Some(m) = &t.map {
            info.push(m.name.clone());
        }
        for r in t.trader_requirements.iter().filter(|r| r.kind == "level") {
            info.push(format!("{} LL{}", r.trader.name, r.value));
        }
        if let Some((text, _)) = quests::gate_text(t, all, p) {
            info.push(text);
        }
        Self {
            id: t.id.clone(),
            name: t.name.clone(),
            info: info.join(" · "),
            goals: t.objectives.iter().take(5).map(|o| format!("• {}", o.description)).collect::<Vec<_>>().join("\n"),
        }
    }
}

impl App {
    /// Скільки квестів варто звірити з грою.
    pub(super) fn check_count(&self) -> usize {
        quests::unsure(&self.tasks.data, &self.progress, self.progress.level()).0.len()
    }

    pub(super) fn check_view(&mut self, ui: &mut egui::Ui) {
        let (ask, maybe) = quests::unsure(&self.tasks.data, &self.progress, self.progress.level());
        let left = ask.len();
        // Торговці: скільки питань і чи є «можливо закриті».
        let mut traders: Vec<(String, usize, usize)> = Vec::new();
        for (t, sure) in ask.iter().map(|t| (t, true)).chain(maybe.iter().map(|t| (t, false))) {
            let i = traders.iter().position(|x| x.0 == t.trader.name).unwrap_or_else(|| {
                traders.push((t.trader.name.clone(), 0, 0));
                traders.len() - 1
            });
            if sure { traders[i].1 += 1 } else { traders[i].2 += 1 }
        }
        traders.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        // Поточний торговець скінчився — беремо наступного, у кого ще є питання.
        if self.check.trader.as_ref().is_none_or(|n| !traders.iter().any(|t| &t.0 == n)) {
            self.check.trader = traders.first().map(|t| t.0.clone());
        }
        let of = |list: &[&Task], name: &Option<String>| -> Vec<Quest> {
            list.iter().filter(|t| name.as_ref() == Some(&t.trader.name)).map(|t| Quest::new(t, &self.tasks.data, &self.progress)).collect()
        };
        let ask_now = of(&ask, &self.check.trader);
        let maybe_now = of(&maybe, &self.check.trader);

        ui.label(theme::title(tr("Звірити з грою")));
        ui.label(theme::small(tr(
            "Програма бачить лише те, що є в логах гри. Квести, здані раніше, виглядають доступними — тут їх можна швидко виправити.",
        )));
        ui.add_space(6.0);
        if self.tasks.data.is_empty() {
            super::empty_state(ui, self.tasks.loading, tr("квестів"));
            return;
        }

        let mut save = false;
        let mut undo = false;
        if let Some((done, _)) = &self.check.last
            && self.check.confirm.is_none()
        {
            ui.horizontal(|ui| {
                ui.label(RichText::new(theme::with_icon(theme::I_CHECK, &tf!("Позначено виконаними: {}", done.len()))).color(GREEN));
                undo = ui.button(tr("Скасувати")).clicked();
            });
            ui.add_space(4.0);
        }

        if let Some(list) = &mut self.check.confirm {
            let n = list.iter().filter(|q| q.2).count();
            let mut back = false;
            egui::Panel::bottom("check_confirm_buttons")
                .frame(egui::Frame::new().inner_margin(egui::Margin::symmetric(0, 8)))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        save = ui.button(RichText::new(tf!("Позначити виконаними ({})", n)).family(theme::semibold()).color(GOLD)).clicked();
                        back = ui.button(tr("Назад")).clicked();
                    });
                });
            theme::section(ui, theme::I_DONE, tr("Перевірте перед збереженням"), |ui| {
                ui.label(theme::small(tr("Ці квести буде позначено виконаними. Зніміть галочку з тих, які ви не здавали або провалили.")));
                egui::ScrollArea::vertical().id_salt("check_confirm").auto_shrink([false, false]).show(ui, |ui| {
                    if list.is_empty() {
                        ui.label(theme::muted(tr("Нічого позначати: усі квести цього торговця ще у вас у грі.")));
                    }
                    for (_, name, on) in list.iter_mut() {
                        ui.checkbox(on, name.as_str());
                    }
                });
            });
            if back {
                self.check.confirm = None;
            }
        } else if traders.is_empty() {
            theme::empty(ui, theme::I_DONE, tr("Усе звірено"), tr("Сумнівних квестів не лишилось."));
        } else {
            ui.horizontal_wrapped(|ui| {
                for (name, sure, _) in &traders {
                    let label = if *sure > 0 { format!("{name} · {sure}") } else { name.clone() };
                    let on = self.check.trader.as_ref() == Some(name);
                    if ui.selectable_label(on, label).clicked() {
                        self.check.trader = Some(name.clone());
                    }
                }
            });
            ui.label(theme::small(if left > 0 {
                tf!("Лишилось звірити: {}", left)
            } else {
                tr("Усі доступні квести звірено. Лишились тільки ті, що можуть бути ще закриті.").to_string()
            }));
            ui.add_space(4.0);

            let trader = self.check.trader.clone().unwrap_or_default();
            let extra = maybe_now.iter().filter(|q| self.check.done.contains(&q.id)).count();
            let mut next = false;
            egui::Panel::bottom("check_buttons")
                .frame(egui::Frame::new().inner_margin(egui::Margin::symmetric(0, 8)))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        let ready = !ask_now.is_empty() || extra > 0;
                        next = ui.add_enabled(ready, egui::Button::new(RichText::new(tr("Далі: переглянути")).family(theme::semibold()))).clicked();
                        ui.label(theme::small(tr("Поки що нічого не змінюється.")));
                    });
                });
            next |= self.check_autoconfirm();
            egui::ScrollArea::vertical().id_salt(("check", &trader)).auto_shrink([false, false]).show(ui, |ui| {
                if !ask_now.is_empty() {
                    theme::section(ui, theme::I_QUESTS, &tf!("Що ви бачите в грі у {}?", trader), |ui| {
                        ui.label(theme::small(tr("Відкрийте торговця в грі, вкладку завдань. Позначте тут ті квести, які є в його списку. Решту програма запропонує позначити виконаними.")));
                        ui.add_space(4.0);
                        quest_checks(ui, &ask_now, &mut self.check.visible);
                    });
                    ui.add_space(8.0);
                }
                if !maybe_now.is_empty() {
                    theme::section(ui, theme::I_LOCK, tr("Можуть бути ще закриті"), |ui| {
                        ui.label(theme::small(tr("Ці квести залежать від рівня довіри або сюжету гри, тому їх може не бути в списку й тоді, коли ви їх не робили. Позначте лише ті, які точно здали.")));
                        ui.add_space(4.0);
                        quest_checks(ui, &maybe_now, &mut self.check.done);
                    });
                }
            });
            if next {
                let list: Vec<(String, String, bool)> = ask_now
                    .iter()
                    .filter(|q| !self.check.visible.contains(&q.id))
                    .chain(maybe_now.iter().filter(|q| self.check.done.contains(&q.id)))
                    .map(|q| (q.id.clone(), q.name.clone(), true))
                    .collect();
                self.check.confirm = Some(list);
            }
        }

        if save && let Some(list) = self.check.confirm.take() {
            let (done, not_done): (Vec<_>, Vec<_>) = list.into_iter().partition(|q| q.2);
            let done: Vec<String> = done.into_iter().map(|q| q.0).collect();
            // «Бачу в грі» і зняті з перегляду — справді не виконані: більше про них не питаємо.
            let mut open: Vec<String> = not_done.into_iter().map(|q| q.0).collect();
            open.extend(ask_now.iter().filter(|q| self.check.visible.contains(&q.id)).map(|q| q.id.clone()));
            for id in &done {
                self.progress.set_done(id, true);
            }
            for id in &open {
                self.progress.set_seen(id, true);
            }
            self.progress.save();
            self.tracker_push_many(ui.ctx(), done.clone(), "completed");
            self.check.visible.clear();
            self.check.done.clear();
            self.check.last = Some((done, open));
        }
        if undo && let Some((done, open)) = self.check.last.take() {
            for id in &done {
                self.progress.set_done(id, false);
            }
            for id in &open {
                self.progress.set_seen(id, false);
            }
            self.progress.save();
            self.tracker_push_many(ui.ctx(), done, "uncompleted");
        }
    }

    /// Для перевірки: `--verify-confirm` одразу відкриває перегляд (один раз).
    fn check_autoconfirm(&mut self) -> bool {
        std::mem::take(&mut self.check_auto)
    }
}

/// Список квестів із галочками.
fn quest_checks(ui: &mut egui::Ui, list: &[Quest], picked: &mut BTreeSet<String>) {
    for q in list {
        ui.horizontal(|ui| {
            let mut on = picked.contains(&q.id);
            let r = ui.checkbox(&mut on, &q.name);
            let changed = r.changed();
            if !q.goals.is_empty() {
                r.on_hover_text(&q.goals);
            }
            if changed {
                if on {
                    picked.insert(q.id.clone());
                } else {
                    picked.remove(&q.id);
                }
            }
            ui.add(egui::Label::new(theme::small(&q.info)).truncate());
        });
    }
}
