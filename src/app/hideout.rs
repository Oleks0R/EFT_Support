//! Вкладка «Схованка»: модулі, рівні з лічильниками «−»/«+» і праворуч усе, що ще треба.

use std::collections::{BTreeMap, HashMap};

use eframe::egui::{self, RichText};

use super::collect::{counter, icon};
use super::{App, GOLD, GREEN, RED, empty_state, fmt_count, fmt_duration, fmt_rub, theme};
use crate::api::{ItemRef, Station, StationLevel};
use crate::i18n::tr;
use crate::images::ImageCache;
use crate::store::Progress;

/// Гроші не рахують поштучно — їх показуємо сумою.
const CURRENCIES: [&str; 3] = [
    "5449016a4bdc2d6f028b456f", // рублі
    "5696686a4bdc2da3298b456a", // долари
    "569668774bdc2da2298b4568", // євро
];

fn is_money(id: &str) -> bool {
    CURRENCIES.contains(&id)
}

#[derive(Default)]
pub(super) struct HideoutState {
    show_ready: bool,
    /// Що списано за щойно збудовані рівні: якщо рівень натиснули помилково, повернемо.
    /// (режим, модуль, рівень) → предмети.
    spent: HashMap<(String, String, i64), Vec<(String, i64)>>,
}

/// Предмет, потрібний для ще не збудованих рівнів.
struct Need {
    item: ItemRef,
    total: i64,
    fir: i64,
    /// «Верстак 2 ×5»
    why: Vec<String>,
}

fn needs(stations: &[Station], p: &Progress) -> Vec<Need> {
    let mut map: BTreeMap<&str, Need> = BTreeMap::new();
    for s in stations {
        let cur = p.station_level(&s.id);
        for lvl in s.levels.iter().filter(|l| l.level > cur) {
            for r in lvl.item_requirements.iter().filter(|r| !r.item.id.is_empty()) {
                let n = map.entry(&r.item.id).or_insert_with(|| Need { item: r.item.clone(), total: 0, fir: 0, why: Vec::new() });
                let c = (r.count as i64).max(1);
                n.total += c;
                if r.found_in_raid() {
                    n.fir += c;
                }
                n.why.push(format!("{} {} ×{}", s.name, lvl.level, fmt_count(c as f64)));
            }
        }
    }
    map.into_values().collect()
}

/// Змінити рівень модуля. Предмети збудованого рівня вже витрачено — віднімаємо їх від зібраного.
fn set_level(p: &mut Progress, st: &mut HideoutState, s: &Station, level: i64) {
    let cur = p.station_level(&s.id);
    for lvl in &s.levels {
        let key = (p.game_mode.clone(), s.id.clone(), lvl.level);
        if lvl.level > cur && lvl.level <= level {
            let mut spent = Vec::new();
            for r in lvl.item_requirements.iter().filter(|r| !is_money(&r.item.id)) {
                let have = p.collected(&r.item.id);
                let n = have.min((r.count as i64).max(1));
                if n > 0 {
                    p.set_collected(&r.item.id, have - n);
                    spent.push((r.item.id.clone(), n));
                }
            }
            st.spent.insert(key, spent);
        } else if lvl.level > level && lvl.level <= cur {
            for (id, n) in st.spent.remove(&key).unwrap_or_default() {
                p.set_collected(&id, p.collected(&id) + n);
            }
        }
    }
    p.set_station_level(&s.id, level);
}

impl App {
    pub(super) fn hideout_tab(&mut self, ui: &mut egui::Ui) {
        let mut stations: Vec<Station> = self.stations.data.clone();
        stations.sort_by(|a, b| a.name.cmp(&b.name));
        if !stations.iter().any(|s| Some(&s.id) == self.selected_station.as_ref()) {
            // Спершу модуль, для наступного рівня якого треба предмети.
            let next = stations
                .iter()
                .find(|s| {
                    let next = self.progress.station_level(&s.id) + 1;
                    s.levels.iter().any(|l| l.level == next && !l.item_requirements.is_empty())
                })
                .or(stations.first());
            self.selected_station = next.map(|s| s.id.clone());
        }
        let mut changes: Vec<(String, i64)> = Vec::new();

        egui::Panel::left("stations")
            .resizable(true)
            .default_size(230.0)
            .min_size(190.0)
            .frame(egui::Frame::new().fill(theme::BG).inner_margin(egui::Margin::same(12)))
            .show(ui, |ui| {
                ui.label(theme::subtitle(tr("Модулі")));
                if stations.is_empty() {
                    empty_state(ui, self.stations.loading, tr("схованки"));
                    return;
                }
                egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    for s in &stations {
                        let cur = self.progress.station_level(&s.id);
                        let max = s.max_level();
                        let selected = self.selected_station.as_ref() == Some(&s.id);
                        let resp = theme::row(ui, selected, 32.0, |ui| {
                            let name = RichText::new(&s.name);
                            theme::cell(ui, ui.available_width() - 60.0, egui::Align::Min, |ui| {
                                ui.add(egui::Label::new(if cur >= max { name.color(theme::MUTED) } else { name }).truncate())
                            });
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

        // У вузькому вікні колонка поступається місцем модулю.
        let max = (ui.available_width() - 320.0).max(330.0);
        egui::Panel::right("hideout_needs")
            .resizable(true)
            .default_size(430.0f32.min(max))
            .size_range(330.0..=max)
            .frame(egui::Frame::new().fill(theme::BG).inner_margin(egui::Margin::same(12)))
            .show(ui, |ui| self.hideout_needs(ui, &mut changes));

        let mut new_level = None;
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(theme::PANEL).inner_margin(egui::Margin::same(14)))
            .show(ui, |ui| {
                let Some(s) = stations.iter().find(|s| Some(&s.id) == self.selected_station.as_ref()) else { return };
                let cur = self.progress.station_level(&s.id);
                // У вузькому вікні рівні — окремим рядком: перемикач сам не переноситься.
                let narrow = ui.available_width() < 480.0;
                if narrow {
                    ui.label(theme::title(&s.name));
                }
                ui.horizontal(|ui| {
                    if !narrow {
                        ui.label(theme::title(&s.name));
                        ui.add_space(12.0);
                    }
                    ui.label(theme::muted(tr("Мій рівень:")));
                    let mut lvl = cur;
                    let opts: Vec<(i64, String)> = (0..=s.max_level()).map(|l| (l, l.to_string())).collect();
                    let opts: Vec<(i64, &str)> = opts.iter().map(|(l, s)| (*l, s.as_str())).collect();
                    theme::segmented(ui, &mut lvl, &opts);
                    if lvl != cur {
                        new_level = Some((s, lvl));
                    }
                });
                ui.add_space(6.0);
                egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                    let mut levels: Vec<_> = s.levels.iter().collect();
                    levels.sort_by_key(|l| l.level);
                    for lvl in levels {
                        level_ui(ui, &mut self.images, &self.progress, &s.id, lvl, lvl.level <= cur, &mut changes);
                        ui.add_space(8.0);
                    }
                });
            });

        if changes.is_empty() && new_level.is_none() {
            return;
        }
        for (id, v) in changes {
            self.progress.set_collected(&id, v);
        }
        if let Some((s, lvl)) = new_level {
            set_level(&mut self.progress, &mut self.hideout, s, lvl);
        }
        self.progress.save();
    }

    /// Права колонка: усе, що ще треба для всіх модулів.
    fn hideout_needs(&mut self, ui: &mut egui::Ui, changes: &mut Vec<(String, i64)>) {
        ui.label(theme::title(tr("Що ще потрібно")));
        if self.stations.data.is_empty() {
            return;
        }
        let (money, items): (Vec<Need>, Vec<Need>) = needs(&self.stations.data, &self.progress).into_iter().partition(|n| is_money(&n.item.id));
        if items.is_empty() && money.is_empty() {
            theme::empty(ui, theme::I_DONE, tr("Схованку повністю збудовано!"), tr("Більше нічого збирати не потрібно."));
            return;
        }
        let prices: HashMap<&str, i64> =
            self.items.data.iter().filter_map(|i| Some((i.id.as_str(), i.buy_cost()?))).collect();
        // (предмет, скільки бракує, ціна того, що бракує)
        let mut rows: Vec<(Need, i64, Option<i64>)> = items
            .into_iter()
            .map(|n| {
                let left = (n.total - self.progress.collected(&n.item.id)).max(0);
                let cost = prices.get(n.item.id.as_str()).map(|c| c * left);
                (n, left, cost)
            })
            .collect();
        let ready = rows.iter().filter(|r| r.1 == 0).count();
        let cost: i64 = rows.iter().filter_map(|r| r.2).sum();
        ui.label(theme::small(tf!("Бракує предметів: {} · купити все ≈ {}", rows.len() - ready, fmt_rub(cost))));
        for m in &money {
            let sum = format!("{} · {}", m.item.name, fmt_count(m.total as f64));
            ui.label(theme::small(theme::with_icon(theme::I_PRICES, &sum))).on_hover_text(m.why.join("\n"));
        }
        ui.checkbox(&mut self.hideout.show_ready, tf!("Показати зібране ({})", ready));
        ui.add_space(4.0);
        if !self.hideout.show_ready {
            rows.retain(|r| r.1 > 0);
        }
        if rows.is_empty() {
            theme::empty(ui, theme::I_DONE, tr("Усе зібрано"), tr("Можна будувати!"));
            return;
        }
        // Порядок не залежить від зібраного: рядок не має тікати з-під миші, коли тиснеш «+».
        let full = |n: &Need| prices.get(n.item.id.as_str()).map_or(0, |c| c * n.total);
        rows.sort_by(|a, b| full(&b.0).cmp(&full(&a.0)).then_with(|| a.0.item.name.cmp(&b.0.item.name)));

        let images = &mut self.images;
        let progress = &self.progress;
        egui::ScrollArea::vertical().auto_shrink([false, false]).show_rows(ui, 46.0, rows.len(), |ui, range| {
            ui.spacing_mut().item_spacing.y = 2.0;
            let count_w = 160.0;
            for (n, left, cost) in &rows[range] {
                let hint = n.why.join("\n");
                theme::row(ui, false, 46.0, |ui| {
                    icon(images, ui, n.item.icon_link.as_deref(), 34.0);
                    let name_w = (ui.available_width() - count_w - 8.0).max(60.0);
                    let name = RichText::new(&n.item.name);
                    let mut sub = cost.filter(|c| *c > 0).map_or(String::new(), |c| format!("≈ {}", fmt_rub(c)));
                    if n.fir > 0 {
                        sub = if sub.is_empty() { format!("FIR {}", n.fir) } else { format!("FIR {} · {sub}", n.fir) };
                    }
                    theme::two_lines(ui, name_w, if *left == 0 { name.color(GREEN) } else { name }, theme::small(sub));
                    theme::cell(ui, count_w, egui::Align::Min, |ui| count_ui(ui, "need", &n.item.id, progress, n.total, changes));
                })
                .on_hover_text(hint);
            }
        });
    }
}

/// «− N + / скільки треба»: зелений, коли вистачає.
fn count_ui(ui: &mut egui::Ui, place: &str, id: &str, p: &Progress, total: i64, changes: &mut Vec<(String, i64)>) {
    let have = p.collected(id);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        if let Some(v) = counter(ui, &format!("{place}_{id}"), have) {
            changes.push((id.to_string(), v));
        }
        let color = if have >= total { GREEN } else { RED };
        ui.label(RichText::new(format!("/ {}", fmt_count(total as f64))).color(color).family(theme::semibold()))
            .on_hover_text(if have >= total { tr("Зібрано").to_string() } else { tf!("Бракує: {}", total - have) });
    });
}

fn level_ui(
    ui: &mut egui::Ui,
    images: &mut ImageCache,
    progress: &Progress,
    station_id: &str,
    lvl: &StationLevel,
    built: bool,
    changes: &mut Vec<(String, i64)>,
) {
    theme::card(ui, |ui| {
        let title = if built {
            theme::subtitle(theme::with_icon(theme::I_DONE, &tf!("Рівень {} · збудовано", lvl.level))).color(GREEN)
        } else {
            theme::subtitle(tf!("Рівень {}", lvl.level))
        };
        egui::CollapsingHeader::new(title)
            .id_salt(format!("{station_id}_{}_{built}", lvl.level))
            .default_open(!built)
            .show(ui, |ui| {
                ui.label(theme::small(theme::with_icon(
                    theme::I_CLOCK,
                    &tf!("Будівництво: {}", fmt_duration(lvl.construction_time)),
                )));
                if !lvl.item_requirements.is_empty() {
                    ui.add_space(4.0);
                    // Плитки однакової ширини, рядками: рамки самі на новий рядок не переносяться.
                    const TILE_W: f32 = 236.0;
                    let gap = ui.spacing().item_spacing.x;
                    let per_row = (((ui.available_width() + gap) / (TILE_W + gap)).floor() as usize).max(1);
                    for chunk in lvl.item_requirements.chunks(per_row) {
                        ui.horizontal_top(|ui| {
                            for r in chunk {
                                egui::Frame::new()
                                    .fill(theme::CARD_HI)
                                    .stroke(egui::Stroke::new(1.0, theme::GRID))
                                    .corner_radius(theme::R)
                                    .inner_margin(egui::Margin::symmetric(8, 6))
                                    .show(ui, |ui| {
                                        ui.set_width(TILE_W - 16.0);
                                        ui.set_min_height(48.0);
                                        ui.horizontal(|ui| {
                                            icon(images, ui, r.item.icon_link.as_deref(), 36.0);
                                            ui.vertical(|ui| {
                                                ui.spacing_mut().item_spacing.y = 3.0;
                                                ui.add(egui::Label::new(&r.item.name).truncate()).on_hover_text(&r.item.name);
                                                ui.horizontal(|ui| {
                                                    // Збудований рівень уже оплачено, а гроші поштучно не рахують.
                                                    if built || is_money(&r.item.id) {
                                                        ui.label(RichText::new(format!("×{}", fmt_count(r.count))).color(GOLD));
                                                    } else {
                                                        let place = format!("{station_id}_{}", lvl.level);
                                                        count_ui(ui, &place, &r.item.id, progress, (r.count as i64).max(1), changes);
                                                    }
                                                    if r.found_in_raid() {
                                                        theme::chip(ui, "FIR", GOLD, theme::ACCENT_BG).on_hover_text(tr("знайдене в рейді"));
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
                let mut skills: Vec<(String, Option<bool>)> = Vec::new();
                for r in &lvl.station_level_requirements {
                    reqs.push(format!("{} {}", theme::I_HIDEOUT, tf!("{} рів. {}", r.station.name, r.level)));
                }
                for r in &lvl.trader_requirements {
                    reqs.push(format!("{} {} LL{}", theme::I_SQUAD, r.trader.name, r.level));
                }
                for r in &lvl.skill_requirements {
                    let need = tf!("{} рів. {}", r.name, r.level);
                    // Скільки є зараз — з профілю гравця, якщо його завантажено.
                    skills.push(match progress.profile().filter(|_| !r.id.is_empty()).map(|p| p.skill(&r.id)) {
                        Some(have) if have >= r.level => (theme::with_icon(theme::I_CHECK, &need), Some(true)),
                        Some(have) => (theme::with_icon(theme::I_TARGET, &tf!("{} (у вас {})", need, have)), Some(false)),
                        None => (theme::with_icon(theme::I_TARGET, &need), None),
                    });
                }
                if !reqs.is_empty() || !skills.is_empty() {
                    ui.add_space(4.0);
                    ui.horizontal_wrapped(|ui| {
                        ui.label(theme::small(tr("Вимоги:")));
                        for r in reqs {
                            theme::chip(ui, r.trim().to_string(), theme::TEXT, theme::CARD_HI);
                        }
                        for (text, ok) in skills {
                            let color = match ok {
                                Some(true) => super::GREEN,
                                Some(false) => super::RED,
                                None => theme::TEXT,
                            };
                            theme::chip(ui, text, color, theme::CARD_HI);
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

#[cfg(test)]
mod tests {
    use super::*;

    fn station() -> Station {
        serde_json::from_value(serde_json::json!({
            "id": "bench", "name": "Bench",
            "levels": [
                { "level": 1, "itemRequirements": [{ "item": { "id": "bolts", "name": "Bolts" }, "count": 2 }] },
                { "level": 2, "itemRequirements": [
                    { "item": { "id": "bolts", "name": "Bolts" }, "count": 5 },
                    { "item": { "id": "5449016a4bdc2d6f028b456f", "name": "Roubles" }, "count": 1000 }
                ] }
            ]
        }))
        .unwrap()
    }

    #[test]
    fn needs_sum_only_unbuilt_levels() {
        let mut p = Progress::default();
        let total = |p: &Progress| needs(&[station()], p).iter().find(|n| n.item.id == "bolts").map(|n| n.total);
        assert_eq!(total(&p), Some(7));
        p.set_station_level("bench", 1);
        assert_eq!(total(&p), Some(5));
        p.set_station_level("bench", 2);
        assert_eq!(total(&p), None);
    }

    #[test]
    fn building_spends_items_and_undo_returns_them() {
        let (mut p, mut st, s) = (Progress::default(), HideoutState::default(), station());
        p.set_collected("bolts", 4);
        set_level(&mut p, &mut st, &s, 1);
        assert_eq!((p.station_level("bench"), p.collected("bolts")), (1, 2));
        // Зібрано менше, ніж треба, — у мінус не йдемо, а повертаємо рівно списане.
        set_level(&mut p, &mut st, &s, 2);
        assert_eq!(p.collected("bolts"), 0);
        set_level(&mut p, &mut st, &s, 0);
        assert_eq!((p.station_level("bench"), p.collected("bolts")), (0, 4));
    }
}
