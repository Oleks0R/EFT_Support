//! Вкладка «Крафт і бартер»: що вигідніше скрафтити в схованці або виміняти
//! у торговця, ніж купити чи продати.

use std::collections::HashMap;

use eframe::egui::{self, RichText};

use super::{App, GREEN, RED, collect, fmt_duration, fmt_rub, name_matches, theme};
use crate::api::{CountedItem, Item};
use crate::i18n::{fold, tr};
use crate::market;

#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub(super) enum CraftKind {
    #[default]
    Craft,
    Barter,
    Circle,
}

#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub(super) enum CraftSort {
    /// Найбільший прибуток за годину (для бартерів — просто прибуток).
    #[default]
    PerHour,
    Profit,
}

/// Порахований рецепт: індекс у списку крафтів чи бартерів і гроші.
#[derive(Clone)]
struct Row {
    idx: usize,
    /// Скільки коштує купити все потрібне (без інструментів); `None` — щось не має ціни.
    cost: Option<i64>,
    /// Скільки дадуть за результат (барахолка з комісією або торговець).
    value: i64,
    /// Тривалість крафту, с.
    secs: i64,
}

impl Row {
    fn profit(&self) -> Option<i64> {
        self.cost.map(|c| self.value - c)
    }
    fn per_hour(&self) -> Option<f64> {
        let p = self.profit()?;
        // Крафт коротший за годину рахуємо як годинний: його обмежує купівля інгредієнтів, а не час.
        Some(p as f64 * 3600.0 / self.secs.max(3600) as f64)
    }
}

#[derive(Default)]
pub(super) struct CraftState {
    pub kind: CraftKind,
    pub sort: CraftSort,
    pub query: String,
    /// Лише те, що вже доступне (рівень станції, квест).
    pub mine_only: bool,
    /// Ховати збиткові.
    pub profit_only: bool,
    /// Ключ кешу: розміри й час оновлення даних.
    cached_for: String,
    crafts: Vec<Row>,
    barters: Vec<Row>,
}

/// Скільки отримаємо, продавши `n` штук: краще з барахолки (після комісії) чи торговця.
pub(super) fn sell_value(item: &Item, n: f64, rates: (f64, f64)) -> i64 {
    let trader = item.best_trader().and_then(|p| p.price_rub).unwrap_or(0);
    let flea = if item.types.iter().any(|t| t == "noFlea") {
        0
    } else {
        item.flea().map_or(0, |p| market::net(item.base_price, p, rates))
    };
    (trader.max(flea) as f64 * n) as i64
}

fn compute(req: &[CountedItem], out: &[CountedItem], items: &HashMap<&str, &Item>, rates: (f64, f64)) -> (Option<i64>, i64) {
    let mut cost = Some(0i64);
    for r in req.iter().filter(|r| !r.is_tool()) {
        let one = items.get(r.item.id.as_str()).and_then(|i| i.buy_cost());
        cost = match (cost, one) {
            (Some(c), Some(p)) => Some(c + (p as f64 * r.count) as i64),
            _ => None,
        };
    }
    let value = out
        .iter()
        .map(|o| items.get(o.item.id.as_str()).map_or(0, |i| sell_value(i, o.count, rates)))
        .sum();
    (cost, value)
}

impl App {
    fn crafts_recompute(&mut self) {
        let key = format!(
            "{}|{:?}|{}|{:?}|{}|{:?}",
            self.items.data.len(),
            self.items.fetched_at,
            self.crafts.data.len(),
            self.crafts.fetched_at,
            self.barters.data.len(),
            self.barters.fetched_at
        );
        if self.craft_view.cached_for == key {
            return;
        }
        let rates = crate::snapshot::flea_rates();
        let items: HashMap<&str, &Item> = self.items.data.iter().map(|i| (i.id.as_str(), i)).collect();
        self.craft_view.crafts = self
            .crafts
            .data
            .iter()
            .enumerate()
            .map(|(idx, c)| {
                let (cost, value) = compute(&c.required_items, &c.reward_items, &items, rates);
                Row { idx, cost, value, secs: c.duration }
            })
            .collect();
        self.craft_view.barters = self
            .barters
            .data
            .iter()
            .enumerate()
            .map(|(idx, b)| {
                let (cost, value) = compute(&b.required_items, &b.reward_items, &items, rates);
                Row { idx, cost, value, secs: 0 }
            })
            .collect();
        self.circle.recompute(&self.items.data, rates);
        self.craft_view.cached_for = key;
    }

    pub(super) fn crafts_tab(&mut self, ui: &mut egui::Ui) {
        self.crafts_recompute();
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(theme::PANEL).inner_margin(egui::Margin::same(12)))
            .show(ui, |ui| self.crafts_body(ui));
    }

    fn crafts_body(&mut self, ui: &mut egui::Ui) {
        let st = &mut self.craft_view;
        ui.horizontal(|ui| {
            let mut kind = st.kind;
            theme::segmented(
                ui,
                &mut kind,
                &[(CraftKind::Craft, tr("Крафт у схованці")), (CraftKind::Barter, tr("Бартер у торговців")), (CraftKind::Circle, tr("Коло сектантів"))],
            );
            st.kind = kind;
            ui.add_space(8.0);
            theme::search(ui, &mut st.query, tr("Предмет: що отримати або що віддати…"), 300.0);
        });
        if st.kind == CraftKind::Circle {
            self.circle_body(ui);
            return;
        }
        ui.horizontal(|ui| {
            ui.checkbox(&mut st.mine_only, tr("Лише доступні мені"))
                .on_hover_text(if st.kind == CraftKind::Craft {
                    tr("Станція збудована до потрібного рівня, а квест, що відкриває рецепт, виконано.")
                } else {
                    tr("Квест, що відкриває бартер, виконано. Рівень довіри торговця не перевіряється.")
                });
            ui.checkbox(&mut st.profit_only, tr("Лише прибуткові"));
            if st.kind == CraftKind::Craft {
                ui.add_space(8.0);
                ui.label(theme::muted(tr("Сортувати:")));
                let mut sort = st.sort;
                theme::segmented(ui, &mut sort, &[(CraftSort::PerHour, tr("за годину")), (CraftSort::Profit, tr("прибуток"))]);
                st.sort = sort;
            }
        });
        ui.label(theme::small(if st.kind == CraftKind::Craft {
            tr("Витрати — найдешевша покупка в торговців або на барахолці; інструменти не рахуються. Без пального й бонусів схованки; крафт коротший за годину рахується як годинний. Скрафтоване вважається знайденим у рейді.")
        } else {
            tr("Витрати — найдешевша покупка в торговців або на барахолці. Вартість — найкращий продаж: барахолка після комісії або торговець.")
        }));
        ui.add_space(6.0);

        let craft = st.kind == CraftKind::Craft;
        let (loading, empty) = if craft {
            (self.crafts.loading, self.crafts.data.is_empty())
        } else {
            (self.barters.loading, self.barters.data.is_empty())
        };
        if empty || self.items.data.is_empty() {
            super::empty_state(ui, loading || self.items.loading, if craft { tr("крафтів") } else { tr("бартерів") });
            return;
        }

        let q = fold(st.query.trim());
        let alt = &self.alt_items;
        let progress = &self.progress;
        let matches = |list: &[CountedItem], out: &[CountedItem]| {
            q.is_empty() || list.iter().chain(out).any(|c| name_matches(&q, &c.item.id, &c.item.name, &c.item.short_name, alt))
        };
        let mut rows: Vec<Row> = if craft {
            st.crafts
                .iter()
                .filter(|r| {
                    let c = &self.crafts.data[r.idx];
                    matches(&c.required_items, &c.reward_items)
                        && (!st.mine_only
                            || (progress.station_level(&c.station.id) >= c.level
                                && c.task_unlock.as_ref().is_none_or(|t| progress.is_done(&t.id))))
                })
                .cloned()
                .collect()
        } else {
            st.barters
                .iter()
                .filter(|r| {
                    let b = &self.barters.data[r.idx];
                    matches(&b.required_items, &b.reward_items)
                        && (!st.mine_only || b.task_unlock.as_ref().is_none_or(|t| progress.is_done(&t.id)))
                })
                .cloned()
                .collect()
        };
        if st.profit_only {
            rows.retain(|r| r.profit().is_some_and(|p| p > 0));
        }
        let key = |r: &Row| -> f64 {
            if craft && st.sort == CraftSort::PerHour {
                r.per_hour().unwrap_or(f64::MIN)
            } else {
                r.profit().map_or(f64::MIN, |p| p as f64)
            }
        };
        rows.sort_by(|a, b| key(b).total_cmp(&key(a)));

        ui.label(theme::small(tf!("Рецептів: {}", rows.len())));
        if rows.is_empty() {
            theme::empty(ui, theme::I_SEARCH, tr("Нічого не знайдено"), tr("Спробуйте іншу назву або зніміть фільтри."));
            return;
        }

        let images = &mut self.images;
        let mut open_item: Option<String> = None;
        let mut open_quest: Option<String> = None;
        egui::ScrollArea::vertical().auto_shrink([false, false]).show_rows(ui, 82.0, rows.len(), |ui, range| {
            ui.spacing_mut().item_spacing.y = 4.0;
            for r in &rows[range] {
                let (req, out, place, unlock, limit) = if craft {
                    let c = &self.crafts.data[r.idx];
                    (
                        &c.required_items,
                        &c.reward_items,
                        tf!("{} · рів. {} · {}", c.station.name, c.level, fmt_duration(c.duration)),
                        c.task_unlock.as_ref(),
                        0,
                    )
                } else {
                    let b = &self.barters.data[r.idx];
                    (&b.required_items, &b.reward_items, format!("{} LL{}", b.trader.name, b.level), b.task_unlock.as_ref(), b.buy_limit)
                };
                theme::row(ui, false, 82.0, |ui| {
                    // Результат.
                    let Some(o) = out.first() else { return };
                    collect::icon(images, ui, o.item.icon_link.as_deref(), 44.0);
                    let right_w = 190.0;
                    let mid_w = (ui.available_width() - right_w - 16.0).max(200.0);
                    ui.allocate_ui(egui::vec2(mid_w, 78.0), |ui| {
                        ui.vertical(|ui| {
                            ui.spacing_mut().item_spacing.y = 2.0;
                            ui.horizontal(|ui| {
                                let name = if o.count > 1.0 { format!("{} ×{}", o.item.name, o.count) } else { o.item.name.clone() };
                                if ui.link(RichText::new(name).family(theme::semibold())).on_hover_text(tr("Відкрити ціни предмета")).clicked() {
                                    open_item = Some(o.item.id.clone());
                                }
                            });
                            let mut sub = place;
                            if limit > 0 {
                                sub.push_str(&tf!(" · ліміт {}", limit));
                            }
                            ui.horizontal(|ui| {
                                ui.label(theme::small(sub));
                                if let Some(t) = unlock {
                                    let done = progress.is_done(&t.id);
                                    let txt = theme::with_icon(if done { theme::I_DONE } else { theme::I_LOCK }, &t.name);
                                    let l = ui.link(RichText::new(txt).size(12.0).color(if done { GREEN } else { theme::MUTED }));
                                    if l.on_hover_text(tr("Квест, що відкриває рецепт")).clicked() {
                                        open_quest = Some(t.id.clone());
                                    }
                                }
                            });
                            // Що треба віддати.
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 4.0;
                                ui.label(theme::small(tr("Віддати:")));
                                for c in req.iter().take(7) {
                                    let tool = c.is_tool();
                                    collect::icon(images, ui, c.item.icon_link.as_deref(), 20.0);
                                    let label = if tool { tr("інстр.").to_string() } else { format!("×{}", c.count) };
                                    ui.label(RichText::new(label).size(11.5).color(if tool { theme::MUTED } else { theme::TEXT }))
                                        .on_hover_text(if tool {
                                            tf!("{} (інструмент, не витрачається)", c.item.name)
                                        } else {
                                            format!("{} ×{}", c.item.name, c.count)
                                        });
                                }
                                if req.len() > 7 {
                                    ui.label(theme::small(format!("+{}", req.len() - 7)));
                                }
                            });
                        });
                    });
                    ui.with_layout(egui::Layout::top_down(egui::Align::Max), |ui| {
                        ui.spacing_mut().item_spacing.y = 1.0;
                        match r.profit() {
                            Some(p) => {
                                let col = if p >= 0 { GREEN } else { RED };
                                let main = if craft && st.sort == CraftSort::PerHour && r.secs > 0 {
                                    tf!("{} /год", signed(r.per_hour().unwrap_or(0.0) as i64))
                                } else {
                                    signed(p)
                                };
                                ui.label(RichText::new(main).size(16.0).family(theme::semibold()).color(col));
                                if craft && st.sort == CraftSort::PerHour && r.secs > 0 {
                                    ui.label(theme::small(tf!("за крафт {}", signed(p))));
                                }
                                ui.label(theme::small(tf!("витрати {} → {}", fmt_rub(r.cost.unwrap_or(0)), fmt_rub(r.value))));
                            }
                            None => {
                                ui.label(theme::muted(tr("немає ціни")));
                                ui.label(theme::small(tf!("вартість {}", fmt_rub(r.value))));
                            }
                        }
                    });
                });
            }
        });
        if let Some(id) = open_item {
            self.selected_item = Some(id);
            self.tab = super::Tab::Prices;
        }
        if let Some(id) = open_quest {
            self.selected_task = Some(id);
            self.tab = super::Tab::Quests;
        }
    }
}

fn signed(v: i64) -> String {
    if v >= 0 { format!("+{}", fmt_rub(v)) } else { format!("−{}", fmt_rub(-v)) }
}
