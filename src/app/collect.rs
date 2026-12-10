//! Вкладка «Збір»: усі предмети для схованки та квестів, з картинками, FIR і лічильниками «+»/«−».

use std::collections::BTreeMap;

use eframe::egui::{self, RichText, Vec2};

use super::{App, GOLD, GREEN, RED, theme};
use crate::api::ItemRef;
use crate::images::ImageCache;

/// Гроші не «збирають» — їх не показуємо.
const CURRENCIES: [&str; 3] = [
    "5449016a4bdc2d6f028b456f", // рублі
    "5696686a4bdc2da3298b456a", // долари
    "569668774bdc2da2298b4568", // євро
];

/// Іконка предмета (поки вантажиться — порожнє місце того ж розміру).
pub fn icon(images: &mut ImageCache, ui: &mut egui::Ui, url: Option<&str>, size: f32) {
    let tex = url.and_then(|u| images.get(u));
    match tex {
        Some(t) => {
            let s = t.size_vec2();
            let k = size / s.x.max(s.y).max(1.0);
            ui.add(egui::Image::new(egui::load::SizedTexture::new(t.id(), s * k)));
        }
        None => {
            ui.allocate_exact_size(Vec2::splat(size), egui::Sense::hover());
        }
    }
}

/// Лічильник «−  N  +». Повертає нове значення, якщо його змінили.
pub fn counter(ui: &mut egui::Ui, id: &str, value: i64) -> Option<i64> {
    let mut out = None;
    ui.push_id(id, |ui| {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            ui.spacing_mut().interact_size.y = 22.0;
            let small = |t: &str| egui::Button::new(RichText::new(t).size(11.0)).min_size(Vec2::splat(22.0));
            if ui.add(small(theme::I_MINUS)).on_hover_text("Мінус один").clicked() && value > 0 {
                out = Some(value - 1);
            }
            let mut v = value;
            if ui
                .add(egui::DragValue::new(&mut v).range(0..=99_999).speed(0.2))
                .changed()
            {
                out = Some(v);
            }
            if ui.add(small(theme::I_PLUS)).on_hover_text("Плюс один").clicked() {
                out = Some(value + 1);
            }
        });
    });
    out
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Filter {
    All,
    Hideout,
    Quests,
}

pub struct CollectState {
    query: String,
    filter: Filter,
    fir_only: bool,
    hide_done: bool,
    kappa_only: bool,
}

impl Default for CollectState {
    fn default() -> Self {
        Self {
            query: String::new(),
            filter: Filter::All,
            fir_only: false,
            hide_done: true,
            kappa_only: false,
        }
    }
}

struct Need {
    item: ItemRef,
    total: i64,
    fir: i64,
    hideout: Vec<String>,
    quests: Vec<String>,
}

impl App {
    fn collect_needs(&self) -> Vec<Need> {
        let mut map: BTreeMap<String, Need> = BTreeMap::new();
        let mut add = |item: &ItemRef, count: i64, fir: bool, label: String, from_hideout: bool| {
            if item.id.is_empty() || CURRENCIES.contains(&item.id.as_str()) {
                return;
            }
            let n = map.entry(item.id.clone()).or_insert_with(|| Need {
                item: item.clone(),
                total: 0,
                fir: 0,
                hideout: Vec::new(),
                quests: Vec::new(),
            });
            let c = count.max(1);
            n.total += c;
            if fir {
                n.fir += c;
            }
            let label = format!("{label} ×{c}{}", if fir { " (FIR)" } else { "" });
            if from_hideout {
                n.hideout.push(label);
            } else {
                n.quests.push(label);
            }
        };

        if self.collect.filter != Filter::Quests {
            for s in &self.stations.data {
                let cur = self.progress.station_level(&s.id);
                for lvl in s.levels.iter().filter(|l| l.level > cur) {
                    for r in &lvl.item_requirements {
                        add(&r.item, r.count as i64, r.found_in_raid(), format!("{} {}", s.name, lvl.level), true);
                    }
                }
            }
        }
        if self.collect.filter != Filter::Hideout {
            for t in &self.tasks.data {
                if self.progress.is_done(&t.id) || (self.collect.kappa_only && !t.kappa_required) {
                    continue;
                }
                for o in &t.objectives {
                    match o.r#type.as_str() {
                        "giveItem" => {
                            if let Some(i) = o.items().next() {
                                add(i, o.count, o.found_in_raid, t.name.clone(), false);
                            }
                        }
                        "plantItem" => {
                            if let Some(i) = o.items().next() {
                                add(i, o.count, false, format!("{} (закласти)", t.name), false);
                            }
                        }
                        "mark" => {
                            if let Some(i) = &o.marker_item {
                                add(i, 1, false, format!("{} (позначити)", t.name), false);
                            }
                        }
                        _ => {}
                    }
                }
            }
        }
        map.into_values().collect()
    }

    pub(super) fn collect_tab(&mut self, ui: &mut egui::Ui) {
        let mut changes: Vec<(String, i64)> = Vec::new();
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(theme::PANEL).inner_margin(egui::Margin::same(12)))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(theme::title("Що зібрати"));
                    ui.add_space(8.0);
                    theme::segmented(
                        ui,
                        &mut self.collect.filter,
                        &[(Filter::All, "Усе"), (Filter::Hideout, "Схованка"), (Filter::Quests, "Квести")],
                    );
                    ui.add_space(4.0);
                    theme::search(ui, &mut self.collect.query, "Пошук предмета…", 240.0);
                });
                ui.horizontal(|ui| {
                    ui.checkbox(&mut self.collect.fir_only, "Лише «знайдено в рейді»");
                    ui.checkbox(&mut self.collect.hide_done, "Сховати зібране");
                    ui.checkbox(&mut self.collect.kappa_only, "Квести лише для Kappa");
                });
                ui.label(theme::small(theme::with_icon(
                    theme::I_INFO,
                    "Рівні схованки беруться з вкладки «Схованка», виконані квести — з «Квестів».",
                )));
                ui.add_space(6.0);

                if self.tasks.data.is_empty() && self.stations.data.is_empty() {
                    super::empty_state(ui, self.tasks.loading || self.stations.loading, "квестів і схованки");
                    return;
                }

                let q = self.collect.query.trim().to_lowercase();
                let mut needs: Vec<Need> = self
                    .collect_needs()
                    .into_iter()
                    .filter(|n| !self.collect.fir_only || n.fir > 0)
                    .filter(|n| {
                        q.is_empty()
                            || n.item.name.to_lowercase().contains(&q)
                            || n.item.short_name.to_lowercase().contains(&q)
                    })
                    .filter(|n| !self.collect.hide_done || self.progress.collected(&n.item.id) < n.total)
                    .collect();
                needs.sort_by(|a, b| {
                    let ra = a.total - self.progress.collected(&a.item.id);
                    let rb = b.total - self.progress.collected(&b.item.id);
                    rb.cmp(&ra).then_with(|| a.item.name.cmp(&b.item.name))
                });
                if needs.is_empty() {
                    theme::empty(ui, theme::I_DONE, "Усе зібрано", "Для обраних фільтрів більше нічого не потрібно.");
                    return;
                }

                let total_left: i64 = needs
                    .iter()
                    .map(|n| (n.total - self.progress.collected(&n.item.id)).max(0))
                    .sum();
                ui.label(theme::small(format!("Позицій: {} · ще потрібно штук: {total_left}", needs.len())));

                let (icon_w, need_w, have_w) = (44.0, 110.0, 150.0);
                let rest = ui.available_width() - icon_w - need_w - have_w - 4.0 * 8.0 - 24.0;
                let name_w = (rest * 0.45).max(180.0);
                let why_w = (rest - name_w).max(160.0);
                theme::header_row(
                    ui,
                    &[
                        (icon_w, egui::Align::Min, ""),
                        (name_w, egui::Align::Min, "Предмет"),
                        (need_w, egui::Align::Min, "Потрібно"),
                        (have_w, egui::Align::Min, "Зібрано"),
                        (why_w, egui::Align::Min, "Для чого"),
                    ],
                );
                let images = &mut self.images;
                let progress = &self.progress;
                egui::ScrollArea::vertical().auto_shrink([false, false]).show_rows(
                    ui,
                    50.0,
                    needs.len(),
                    |ui, range| {
                        ui.spacing_mut().item_spacing.y = 2.0;
                        for n in &needs[range] {
                            let have = progress.collected(&n.item.id);
                            let done = have >= n.total;
                            theme::row(ui, false, 50.0, |ui| {
                                theme::cell(ui, icon_w, egui::Align::Min, |ui| {
                                    icon(images, ui, n.item.icon_link.as_deref(), 40.0)
                                });
                                let mut name = RichText::new(&n.item.name);
                                if done {
                                    name = name.color(GREEN);
                                }
                                theme::two_lines(ui, name_w, name, theme::small(&n.item.short_name));
                                theme::cell(ui, need_w, egui::Align::Min, |ui| {
                                    ui.label(RichText::new(n.total.to_string()).family(theme::semibold()).size(16.0));
                                    if n.fir > 0 {
                                        theme::chip(ui, format!("FIR {}", n.fir), GOLD, theme::ACCENT_BG)
                                            .on_hover_text("Потрібно «знайдене в рейді»");
                                    }
                                });
                                theme::cell(ui, have_w, egui::Align::Min, |ui| {
                                    if let Some(v) = counter(ui, &format!("col_{}", n.item.id), have) {
                                        changes.push((n.item.id.clone(), v));
                                    }
                                    if done {
                                        ui.label(RichText::new(theme::I_CHECK).color(GREEN)).on_hover_text("Зібрано");
                                    } else {
                                        ui.label(RichText::new(format!("−{}", n.total - have)).color(RED))
                                            .on_hover_text("Скільки ще бракує");
                                    }
                                });
                                let mut parts: Vec<String> = Vec::new();
                                if !n.hideout.is_empty() {
                                    parts.push(format!("{}  {}", theme::I_HIDEOUT, n.hideout.join(", ")));
                                }
                                if !n.quests.is_empty() {
                                    parts.push(format!("{}  {}", theme::I_QUESTS, n.quests.join(", ")));
                                }
                                let full = parts.join("\n");
                                theme::cell(ui, why_w, egui::Align::Min, |ui| {
                                    ui.vertical(|ui| {
                                        ui.spacing_mut().item_spacing.y = 1.0;
                                        for p in &parts {
                                            ui.add(egui::Label::new(theme::small(p).color(theme::TEXT)).truncate());
                                        }
                                    })
                                    .response
                                    .on_hover_text(full);
                                });
                            });
                        }
                    },
                );
            });
        if !changes.is_empty() {
            for (id, v) in changes {
                self.progress.set_collected(&id, v);
            }
            self.progress.save();
        }
    }
}