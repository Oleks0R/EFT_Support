//! «Коло сектантів» у вкладці «Крафт і бартер»: ритуали з відомим результатом
//! і найдешевші набори, щоб дотягнути до 400 000 ₽ базової вартості.

use std::collections::HashMap;

use eframe::egui::{self, RichText};

use super::crafts::sell_value;
use super::{App, GOLD, GREEN, RED, collect, fmt_duration, fmt_rub, name_matches, theme};
use crate::api::Item;
use crate::circle::{self, Outcome, RITUALS};
use crate::i18n::{fold, tr};

#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub(super) enum View {
    #[default]
    Rituals,
    Cheap,
}

#[derive(Default)]
pub(super) struct CircleState {
    pub view: View,
    hide_done: bool,
    /// Де в списку предметів лежить кожен предмет ритуалів.
    by_id: HashMap<&'static str, usize>,
    /// Витрати й вартість результату для кожного ритуалу.
    money: Vec<(Option<i64>, Option<i64>)>,
    /// Найдешевші набори: (предмет, скільки, витрати).
    cheap: Vec<(usize, i64, i64)>,
}

impl CircleState {
    pub fn recompute(&mut self, items: &[Item], rates: (f64, f64)) {
        let all: HashMap<&str, usize> = items.iter().enumerate().map(|(i, x)| (x.id.as_str(), i)).collect();
        self.by_id = RITUALS
            .iter()
            .flat_map(|r| r.give.iter().chain(&r.get))
            .filter_map(|(id, _)| Some((*id, *all.get(id)?)))
            .collect();
        let item = |id: &str| self.by_id.get(id).map(|i| &items[*i]);
        self.money = RITUALS
            .iter()
            .map(|r| {
                let cost = r.give.iter().map(|(id, n)| Some(item(id)?.buy_cost()? * n)).sum::<Option<i64>>();
                let value = (r.outcome == Outcome::All)
                    .then(|| r.get.iter().map(|(id, n)| Some(sell_value(item(id)?, *n as f64, rates))).sum::<Option<i64>>())
                    .flatten();
                (cost, value)
            })
            .collect();
        // Предмети з власним ритуалом дадуть його результат, а не випадковий подарунок.
        self.cheap = items
            .iter()
            .enumerate()
            .filter(|(_, x)| !x.types.iter().any(|t| t == "preset") && !RITUALS.iter().any(|r| r.give.iter().any(|g| g.0 == x.id)))
            .filter_map(|(i, x)| {
                let n = circle::needed(x.base_price, x.slots())?;
                Some((i, n, x.buy_cost()? * n))
            })
            .collect();
        self.cheap.sort_by_key(|c| c.2);
        self.cheap.truncate(40);
    }
}

impl App {
    pub(super) fn circle_body(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            theme::segmented(ui, &mut self.circle.view, &[(View::Rituals, tr("Точні рецепти")), (View::Cheap, tr("Набрати 400 000 ₽"))]);
            if self.circle.view == View::Rituals {
                ui.checkbox(&mut self.circle.hide_done, tr("Сховати зроблені"));
            }
        });
        ui.add(egui::Label::new(theme::small(if self.circle.view == View::Rituals {
            tr("Покладіть рівно ці предмети — результат відомий наперед. Більшість ритуалів спрацьовує лише раз: позначайте зроблені. За даними Escape from Tarkov Wiki (CC BY-NC-SA).")
        } else {
            tr("Для решти предметів важить базова вартість, а не ціна на барахолці. Від 350 001 ₽ — більше шансів на рідкісне (14 год). Від 400 000 ₽ — ще й 25% шанс на предмет для ваших квестів чи схованки (тоді 6 год). Sacred Amulet додає 15% вартості.")
        })).wrap());
        ui.add_space(6.0);
        if self.items.data.is_empty() {
            super::empty_state(ui, self.items.loading, tr("предметів"));
            return;
        }
        let q = fold(self.craft_view.query.trim());
        match self.circle.view {
            View::Rituals => self.circle_rituals(ui, &q),
            View::Cheap => self.circle_cheap(ui, &q),
        }
    }

    fn circle_rituals(&mut self, ui: &mut egui::Ui, q: &str) {
        let Self { circle: st, items, images, alt_items, progress, .. } = self;
        let item = |id: &str| st.by_id.get(id).map(|i| &items.data[*i]);
        let done = |key: &str| progress.circle_done(key);
        let rows: Vec<usize> = (0..RITUALS.len())
            .filter(|i| {
                let r = &RITUALS[*i];
                !(st.hide_done && done(r.key))
                    && (q.is_empty()
                        || r.give.iter().chain(&r.get).filter_map(|(id, _)| item(id)).any(|x| name_matches(q, &x.id, &x.name, &x.short_name, alt_items)))
            })
            .collect();
        ui.label(theme::small(tf!("Рецептів: {}", rows.len())));
        if rows.is_empty() {
            theme::empty(ui, theme::I_SEARCH, tr("Нічого не знайдено"), tr("Спробуйте іншу назву або зніміть фільтри."));
            return;
        }
        let mut open: Option<String> = None;
        let mut mark: Option<(&'static str, bool)> = None;
        egui::ScrollArea::vertical().id_salt("circle").auto_shrink([false, false]).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 4.0;
            for i in rows {
                let r = &RITUALS[i];
                let is_done = done(r.key);
                let lines = r.give.len().max(r.get.len() + usize::from(r.outcome != Outcome::All));
                theme::row(ui, false, (lines as f32 * 30.0 + 18.0).max(72.0), |ui| {
                    let right = 190.0;
                    let col = ((ui.available_width() - right - 60.0) / 2.0).max(150.0);
                    let mut list = |ui: &mut egui::Ui, head: Option<String>, what: &[(&'static str, i64)], count: bool| {
                        ui.allocate_ui_with_layout(egui::vec2(col, lines as f32 * 30.0), egui::Layout::top_down(egui::Align::Min), |ui| {
                            ui.set_width(col);
                            ui.spacing_mut().item_spacing.y = 2.0;
                            if let Some(h) = head {
                                ui.label(theme::small(h));
                            }
                            for (id, n) in what {
                                ui.horizontal(|ui| {
                                    let x = item(id);
                                    collect::icon(images, ui, x.and_then(|x| x.icon_link.as_deref()), 26.0);
                                    if count {
                                        ui.label(RichText::new(format!("×{n}")).color(GOLD));
                                    }
                                    let name = x.map_or(*id, |x| x.name.as_str());
                                    if ui.add(egui::Label::new(name).truncate().sense(egui::Sense::click())).on_hover_text(name).clicked() {
                                        open = Some(id.to_string());
                                    }
                                });
                            }
                        });
                    };
                    list(ui, None, &r.give, true);
                    ui.label(RichText::new("→").size(18.0).color(theme::MUTED));
                    let (head, count) = match r.outcome {
                        Outcome::All => (None, true),
                        Outcome::One => (Some(tr("Щось одне:").to_string()), true),
                        Outcome::Any(n) => (Some(tf!("Разом {} з цього списку:", n)), false),
                        Outcome::Arena => (Some(tr("Один предмет з BattlePass Arena, Customs Tactical Map або Ref's Drop I").to_string()), false),
                    };
                    list(ui, head, &r.get, count);
                    ui.with_layout(egui::Layout::top_down(egui::Align::Max), |ui| {
                        ui.spacing_mut().item_spacing.y = 1.0;
                        ui.label(theme::small(theme::with_icon(theme::I_CLOCK, &fmt_duration(r.secs))));
                        let (cost, value) = st.money[i];
                        if let (Some(c), Some(v)) = (cost, value) {
                            let color = if v >= c { GREEN } else { RED };
                            ui.label(RichText::new(format!("{} → {}", fmt_rub(c), fmt_rub(v))).size(12.5).color(color))
                                .on_hover_text(tr("Скільки коштує купити предмети → за скільки продати результат"));
                        }
                        if r.again {
                            ui.label(theme::small(tr("можна повторювати")));
                        } else {
                            let mut on = is_done;
                            if ui.checkbox(&mut on, tr("Зроблено")).changed() {
                                mark = Some((r.key, on));
                            }
                        }
                    });
                });
            }
        });
        if let Some((key, on)) = mark {
            progress.set_circle_done(key, on);
            progress.save();
        }
        if let Some(id) = open {
            self.selected_item = Some(id);
            self.tab = super::Tab::Prices;
        }
    }

    fn circle_cheap(&mut self, ui: &mut egui::Ui, q: &str) {
        let Self { circle: st, items, images, alt_items, .. } = self;
        ui.add(egui::Label::new(theme::small(tr("Найдешевші однакові предмети, яких вистачить до 400 000 ₽. Ціна — найнижча в торговців чи на барахолці; товар торговця може вимагати рівня довіри. Беріть цілі: пошкоджене й частково використане рахується дешевше."))).wrap());
        ui.add_space(4.0);
        let mut open: Option<String> = None;
        egui::ScrollArea::vertical().id_salt("circle_cheap").auto_shrink([false, false]).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 4.0;
            for (i, n, cost) in &st.cheap {
                let x = &items.data[*i];
                if !q.is_empty() && !name_matches(q, &x.id, &x.name, &x.short_name, alt_items) {
                    continue;
                }
                theme::row(ui, false, 48.0, |ui| {
                    collect::icon(images, ui, x.icon_link.as_deref(), 36.0);
                    ui.label(RichText::new(format!("×{n}")).size(16.0).color(GOLD));
                    let w = (ui.available_width() - 200.0).max(150.0);
                    ui.allocate_ui(egui::vec2(w, 40.0), |ui| {
                        ui.vertical(|ui| {
                            ui.set_width(w);
                            ui.spacing_mut().item_spacing.y = 1.0;
                            if ui.add(egui::Label::new(&x.name).truncate().sense(egui::Sense::click())).on_hover_text(tr("Відкрити ціни предмета")).clicked() {
                                open = Some(x.id.clone());
                            }
                            ui.label(theme::small(tf!("базова вартість {}", fmt_rub(x.base_price * n))));
                        });
                    });
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(RichText::new(fmt_rub(*cost)).size(16.0).family(theme::semibold()));
                    });
                });
            }
        });
        if let Some(id) = open {
            self.selected_item = Some(id);
            self.tab = super::Tab::Prices;
        }
    }
}
