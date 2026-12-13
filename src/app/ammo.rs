//! Вкладка «Набої»: таблиця патронів (урон, пробиття, швидкість, ціна, у кого купити)
//! з фільтром за калібром або за назвою вашої зброї.

use std::collections::BTreeMap;

use eframe::egui::{self, Color32, RichText};

use super::{App, GOLD, GREEN, RED, collect, fmt_rub, theme};
use crate::api::{self, Item, ItemPrice};
use crate::i18n::{fold, tr};

#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub(super) enum AmmoSort {
    Name,
    Damage,
    #[default]
    Pen,
    ArmorDamage,
    Frag,
    Speed,
    Price,
}

#[derive(Default)]
pub(super) struct AmmoState {
    query: String,
    caliber: Option<String>,
    sort: AmmoSort,
    /// Сортування за зростанням (за замовчуванням — найкращі зверху).
    asc: bool,
}

const YELLOW: Color32 = Color32::from_rgb(222, 196, 96);

/// Найдешевша пропозиція торговця (не барахолки).
pub(super) fn best_trader(i: &Item) -> Option<&ItemPrice> {
    i.buy_for
        .iter()
        .filter(|p| p.vendor.normalized_name != "flea-market" && p.price_rub.unwrap_or(0) > 0)
        .min_by_key(|p| p.price_rub.unwrap_or(i64::MAX))
}

/// Найдешевша ціна за штуку: у торговця або на барахолці.
pub(super) fn best_price(i: &Item) -> Option<i64> {
    let trader = best_trader(i).and_then(|p| p.price_rub);
    let flea = i.last_low_price.filter(|v| *v > 0);
    match (trader, flea) {
        (Some(a), Some(b)) => Some(a.min(b)),
        (a, b) => a.or(b),
    }
}

/// Наскільки впевнено набій пробиває клас броні: 2 — так, 1 — інколи, 0 — майже ні.
fn pen_rating(pen: i64, class: i64) -> u8 {
    let need = class * 10;
    if pen >= need {
        2
    } else if pen >= need - 7 {
        1
    } else {
        0
    }
}

impl App {
    pub(super) fn ammo_tab(&mut self, ui: &mut egui::Ui) {
        let ammo: Vec<Item> = self
            .items
            .data
            .iter()
            .filter(|i| i.ammo().is_some_and(|a| a.damage > 0 || a.penetration_power > 0))
            .cloned()
            .collect();

        let mut calibers: BTreeMap<String, usize> = BTreeMap::new();
        for i in &ammo {
            *calibers.entry(i.ammo().unwrap().caliber.clone()).or_default() += 1;
        }
        let q = fold(self.ammo.query.trim());
        let guns: Vec<(&str, &str)> = if q.chars().count() >= 2 {
            self.items
                .data
                .iter()
                .filter_map(|i| Some((i.name.as_str(), i.gun_caliber()?)))
                .filter(|(n, c)| calibers.contains_key(*c) && fold(n).contains(&q))
                .take(8)
                .collect()
        } else {
            Vec::new()
        };

        let mut pick: Option<Option<String>> = None;
        egui::Panel::left("ammo_calibers")
            .resizable(true)
            .default_size(210.0)
            .frame(egui::Frame::new().fill(theme::BG).inner_margin(egui::Margin::same(12)))
            .show(ui, |ui| {
                let w = ui.available_width();
                theme::search(ui, &mut self.ammo.query, tr("Зброя, калібр або набій…"), w);
                ui.add_space(6.0);
                if !guns.is_empty() {
                    ui.label(theme::subtitle(tr("Зброя")));
                    for (name, cal) in &guns {
                        let resp = ui
                            .add(egui::Button::new(RichText::new(*name).size(13.0)).frame(false).truncate())
                            .on_hover_text(tf!("Калібр {}", api::caliber_name(cal)));
                        if resp.clicked() {
                            pick = Some(Some(cal.to_string()));
                        }
                    }
                    ui.add_space(6.0);
                }
                ui.label(theme::subtitle(tr("Калібри")));
                egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    let all = self.ammo.caliber.is_none();
                    if theme::row(ui, all, 26.0, |ui| {
                        ui.label(tr("Усі калібри"));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.label(theme::small(ammo.len().to_string()));
                        });
                    })
                    .clicked()
                    {
                        pick = Some(None);
                    }
                    let mut list: Vec<(String, &String, usize)> =
                        calibers.iter().map(|(c, n)| (api::caliber_name(c), c, *n)).collect();
                    list.sort_by(|a, b| a.0.cmp(&b.0));
                    for (pretty, raw, n) in list {
                        let sel = self.ammo.caliber.as_deref() == Some(raw.as_str());
                        if theme::row(ui, sel, 26.0, |ui| {
                            ui.label(&pretty);
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                ui.label(theme::small(n.to_string()));
                            });
                        })
                        .clicked()
                        {
                            pick = Some(Some(raw.clone()));
                        }
                    }
                });
            });
        if let Some(p) = pick {
            if p.is_some() && !guns.is_empty() {
                self.ammo.query.clear();
            }
            self.ammo.caliber = p;
        }

        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(theme::PANEL).inner_margin(egui::Margin::same(12)))
            .show(ui, |ui| self.ammo_table(ui, &ammo));
    }

    fn ammo_table(&mut self, ui: &mut egui::Ui, ammo: &[Item]) {
        if ammo.is_empty() {
            super::empty_state(ui, self.items.loading, tr("набоїв"));
            return;
        }
        let q = fold(self.ammo.query.trim());
        let mut list: Vec<&Item> = ammo
            .iter()
            .filter(|i| self.ammo.caliber.as_ref().is_none_or(|c| i.ammo().unwrap().caliber == *c))
            .filter(|i| {
                q.is_empty()
                    || fold(&i.name).contains(&q)
                    || fold(&i.short_name).contains(&q)
                    || fold(&api::caliber_name(&i.ammo().unwrap().caliber)).contains(&q)
            })
            .collect();
        let a = |i: &Item| i.ammo().cloned().unwrap_or_default();
        list.sort_by(|x, y| {
            let (ax, ay) = (a(x), a(y));
            let ord = match self.ammo.sort {
                AmmoSort::Name => x.name.cmp(&y.name),
                AmmoSort::Damage => (ax.damage * ax.projectile_count.max(1)).cmp(&(ay.damage * ay.projectile_count.max(1))),
                AmmoSort::Pen => ax.penetration_power.cmp(&ay.penetration_power),
                AmmoSort::ArmorDamage => ax.armor_damage.cmp(&ay.armor_damage),
                AmmoSort::Frag => ax.fragmentation_chance.total_cmp(&ay.fragmentation_chance),
                AmmoSort::Speed => ax.initial_speed.total_cmp(&ay.initial_speed),
                // Без ціни — завжди в кінці.
                AmmoSort::Price => best_price(x).unwrap_or(i64::MAX).cmp(&best_price(y).unwrap_or(i64::MAX)),
            };
            if self.ammo.asc { ord } else { ord.reverse() }
        });

        let title = match &self.ammo.caliber {
            Some(c) => api::caliber_name(c),
            None => tr("Усі набої").to_string(),
        };
        ui.horizontal(|ui| {
            ui.label(theme::title(title));
            ui.label(theme::small(tf!("набоїв: {}", list.len())));
        });
        ui.label(theme::small(tr(
            "Клас броні: зелений — пробиває впевнено, жовтий — інколи, червоний — майже ні. Клік по заголовку сортує.",
        )));
        ui.add_space(6.0);

        let (icon_w, num_w, cls_w, price_w) = (36.0, 60.0, 100.0, 130.0);
        let name_w = (ui.available_width() - icon_w - num_w * 5.0 - cls_w - price_w - 8.0 * 9.0 - 28.0).max(140.0);
        // Заголовок з сортуванням.
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            ui.add_space(10.0);
            ui.allocate_exact_size(egui::vec2(icon_w, 18.0), egui::Sense::hover());
            let cols = [
                (AmmoSort::Name, name_w, egui::Align::Min, tr("Набій")),
                (AmmoSort::Damage, num_w, egui::Align::Max, tr("Урон")),
                (AmmoSort::Pen, num_w, egui::Align::Max, tr("Пробиття")),
                (AmmoSort::ArmorDamage, num_w, egui::Align::Max, tr("По броні")),
                (AmmoSort::Frag, num_w, egui::Align::Max, tr("Фрагм.")),
                (AmmoSort::Speed, num_w, egui::Align::Max, tr("м/с")),
            ];
            for (s, w, align, label) in cols {
                self.sort_header(ui, s, w, align, label);
            }
            theme::cell(ui, cls_w, egui::Align::Center, |ui| ui.label(theme::small(tr("Клас броні 1–6"))));
            self.sort_header(ui, AmmoSort::Price, price_w, egui::Align::Max, tr("Ціна за шт."));
        });
        ui.separator();

        let images = &mut self.images;
        egui::ScrollArea::vertical().auto_shrink([false, false]).show_rows(ui, 44.0, list.len(), |ui, range| {
            ui.spacing_mut().item_spacing.y = 2.0;
            for item in &list[range] {
                let p = a(item);
                theme::row(ui, false, 44.0, |ui| {
                    theme::cell(ui, icon_w, egui::Align::Min, |ui| collect::icon(images, ui, item.icon_link.as_deref(), 34.0));
                    let mut sub = api::caliber_name(&p.caliber);
                    if p.tracer {
                        sub.push_str(&format!(" · {}", tr("трасер")));
                    }
                    theme::two_lines(ui, name_w, RichText::new(&item.name), theme::small(sub));
                    let num = |ui: &mut egui::Ui, text: String, col: Color32| {
                        theme::cell(ui, num_w, egui::Align::Max, |ui| ui.label(RichText::new(text).color(col)));
                    };
                    let dmg = if p.projectile_count > 1 {
                        format!("{}×{}", p.projectile_count, p.damage)
                    } else {
                        p.damage.to_string()
                    };
                    num(ui, dmg, theme::TEXT);
                    num(ui, p.penetration_power.to_string(), GOLD);
                    num(ui, format!("{}%", p.armor_damage), theme::TEXT);
                    num(ui, format!("{:.0}%", p.fragmentation_chance * 100.0), theme::MUTED);
                    num(ui, format!("{:.0}", p.initial_speed), theme::MUTED);
                    theme::cell(ui, cls_w, egui::Align::Center, |ui| {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 2.0;
                            for class in 1..=6 {
                                let (bg, fg) = match pen_rating(p.penetration_power, class) {
                                    2 => (theme::GREEN_BG, GREEN),
                                    1 => (Color32::from_rgb(52, 46, 22), YELLOW),
                                    _ => (theme::RED_BG, RED),
                                };
                                let (r, _) = ui.allocate_exact_size(egui::vec2(15.0, 20.0), egui::Sense::hover());
                                ui.painter().rect_filled(r, theme::RF, bg);
                                ui.painter().text(
                                    r.center(),
                                    egui::Align2::CENTER_CENTER,
                                    class.to_string(),
                                    egui::FontId::proportional(11.0),
                                    fg,
                                );
                            }
                        });
                    });
                    theme::cell(ui, price_w, egui::Align::Max, |ui| {
                        ui.with_layout(egui::Layout::top_down(egui::Align::Max), |ui| {
                        ui.spacing_mut().item_spacing.y = 0.0;
                        let trader = best_trader(item);
                        let flea = item.last_low_price.filter(|v| *v > 0);
                        match (trader, flea) {
                            (Some(t), _) => {
                                ui.label(RichText::new(fmt_rub(t.price_rub.unwrap_or(0))).color(GOLD));
                                let lvl = t.vendor.min_trader_level.map(|l| format!(" {}", roman(l))).unwrap_or_default();
                                ui.label(theme::small(format!("{}{lvl}", t.vendor.name)))
                            }
                            (None, Some(f)) => {
                                ui.label(RichText::new(fmt_rub(f)).color(GOLD));
                                ui.label(theme::small(tr("барахолка")))
                            }
                            (None, None) => {
                                ui.add_space(9.0);
                                ui.label(theme::muted(tr("не продається")))
                            }
                        }
                        })
                        .inner
                    });
                })
                .on_hover_ui(|ui| {
                    ui.label(RichText::new(&item.name).strong());
                    if let Some(t) = best_trader(item) {
                        ui.label(tf!(
                            "{} (рівень {}): {}",
                            t.vendor.name,
                            t.vendor.min_trader_level.unwrap_or(1),
                            fmt_rub(t.price_rub.unwrap_or(0))
                        ));
                    }
                    if let Some(f) = item.last_low_price.filter(|v| *v > 0) {
                        ui.label(tf!("Барахолка: {}", fmt_rub(f)));
                    }
                });
            }
        });
    }

    fn sort_header(&mut self, ui: &mut egui::Ui, s: AmmoSort, w: f32, align: egui::Align, label: &str) {
        let active = self.ammo.sort == s;
        let arrow = if !active {
            ""
        } else if self.ammo.asc {
            " ▲"
        } else {
            " ▼"
        };
        theme::cell(ui, w, align, |ui| {
            let text = RichText::new(format!("{label}{arrow}")).size(11.5).color(if active { GOLD } else { theme::MUTED });
            if ui.add(egui::Button::new(text).frame(false)).clicked() {
                if active {
                    self.ammo.asc = !self.ammo.asc;
                } else {
                    self.ammo.sort = s;
                    // Назва й ціна — за зростанням (А–Я, дешевші), решта — найкращі зверху.
                    self.ammo.asc = matches!(s, AmmoSort::Name | AmmoSort::Price);
                }
            }
        });
    }
}

/// Рівень лояльності римською цифрою, як у грі.
pub(super) fn roman(level: i64) -> &'static str {
    match level {
        1 => "I",
        2 => "II",
        3 => "III",
        4 => "IV",
        _ => "",
    }
}
