//! Вкладка «Збір»: усі предмети для схованки та квестів, з картинками, FIR і лічильниками «+»/«−».

use std::collections::BTreeMap;

use eframe::egui::{self, RichText, Vec2};

use super::{App, GOLD, GREEN, RED};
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
            if ui.small_button("−").clicked() && value > 0 {
                out = Some(value - 1);
            }
            let mut v = value;
            if ui
                .add(egui::DragValue::new(&mut v).range(0..=99_999).speed(0.2))
                .changed()
            {
                out = Some(v);
            }
            if ui.small_button("+").clicked() {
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
        egui::CentralPanel::default().show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.heading(RichText::new("Що зібрати").strong());
                ui.separator();
                ui.selectable_value(&mut self.collect.filter, Filter::All, "Усе");
                ui.selectable_value(&mut self.collect.filter, Filter::Hideout, "Схованка");
                ui.selectable_value(&mut self.collect.filter, Filter::Quests, "Квести");
                ui.separator();
                ui.add(
                    egui::TextEdit::singleline(&mut self.collect.query)
                        .hint_text("Пошук предмета…")
                        .desired_width(200.0),
                );
                ui.checkbox(&mut self.collect.fir_only, "Лише «знайдено в рейді»");
                ui.checkbox(&mut self.collect.hide_done, "Сховати зібране");
                ui.checkbox(&mut self.collect.kappa_only, "Квести лише для Kappa");
            });
            ui.weak("Рівні схованки враховуються з вкладки «Схованка», виконані квести — з вкладки «Квести».");
            ui.separator();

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

            let total_left: i64 = needs
                .iter()
                .map(|n| (n.total - self.progress.collected(&n.item.id)).max(0))
                .sum();
            ui.label(format!("Позицій: {} · ще потрібно штук: {total_left}", needs.len()));

            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                egui::Grid::new("collect_grid")
                    .striped(true)
                    .num_columns(5)
                    .spacing([14.0, 6.0])
                    .show(ui, |ui| {
                        for h in ["", "Предмет", "Потрібно", "Зібрано", "Для чого"] {
                            ui.label(RichText::new(h).strong());
                        }
                        ui.end_row();
                        for n in &needs {
                            let have = self.progress.collected(&n.item.id);
                            icon(&mut self.images, ui, n.item.icon_link.as_deref(), 40.0);
                            ui.vertical(|ui| {
                                let mut name = RichText::new(&n.item.name).strong();
                                if have >= n.total {
                                    name = name.color(GREEN);
                                }
                                ui.label(name);
                                if !n.item.short_name.is_empty() {
                                    ui.weak(&n.item.short_name);
                                }
                            });
                            ui.vertical(|ui| {
                                ui.label(RichText::new(n.total.to_string()).size(16.0));
                                if n.fir > 0 {
                                    ui.colored_label(GOLD, format!("FIR: {}", n.fir))
                                        .on_hover_text("Потрібно «знайдене в рейді»");
                                }
                            });
                            ui.vertical(|ui| {
                                if let Some(v) = counter(ui, &format!("col_{}", n.item.id), have) {
                                    changes.push((n.item.id.clone(), v));
                                }
                                let left = n.total - have;
                                if left > 0 {
                                    ui.colored_label(RED, format!("бракує {left}"));
                                } else {
                                    ui.colored_label(GREEN, "готово");
                                }
                            });
                            ui.vertical(|ui| {
                                let mut lines: Vec<String> = Vec::new();
                                if !n.hideout.is_empty() {
                                    lines.push(format!("Схованка: {}", n.hideout.join(", ")));
                                }
                                if !n.quests.is_empty() {
                                    lines.push(format!("Квести: {}", n.quests.join(", ")));
                                }
                                let full = lines.join("\n");
                                let short: String = full.chars().take(140).collect();
                                let resp = ui.label(if short.len() < full.len() { format!("{short}…") } else { full.clone() });
                                if short.len() < full.len() {
                                    resp.on_hover_text(full);
                                }
                            });
                            ui.end_row();
                        }
                    });
            });
        });
        if !changes.is_empty() {
            for (id, v) in changes {
                self.progress.set_collected(&id, v);
            }
            self.progress.save();
        }
    }
}
