//! Вкладка «Броня»: бронежилети, розвантажки з бронею, шоломи, пластини й навісне —
//! клас захисту, міцність, матеріал, штрафи, вага і де купити.

use eframe::egui::{self, Color32, RichText};

use super::ammo::{best_price, best_trader, roman};
use super::{App, GOLD, GREEN, RED, collect, fmt_rub, theme};
use crate::api::{ArmorKind, Item};
use crate::i18n::{fold, tr};

#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub(super) enum ArmorSort {
    Name,
    #[default]
    Class,
    Durability,
    Ergo,
    Speed,
    Weight,
    Price,
}

#[derive(Default)]
pub(super) struct ArmorState {
    query: String,
    kind: Option<ArmorKind>,
    /// Мінімальний клас захисту (0 — будь-який).
    min_class: i64,
    sort: ArmorSort,
    asc: bool,
}

fn kind_name(k: ArmorKind) -> &'static str {
    match k {
        ArmorKind::Vest => tr("Бронежилети"),
        ArmorKind::Rig => tr("Розвантажки з бронею"),
        ArmorKind::Helmet => tr("Шоломи"),
        ArmorKind::Plate => tr("Бронепластини"),
        ArmorKind::Attachment => tr("Навісне на шолом"),
        ArmorKind::Glasses => tr("Окуляри"),
    }
}

/// Назва матеріалу: у знімках — внутрішній ідентифікатор.
fn material_name(m: &str) -> String {
    match m {
        "Aramid" => tr("Арамід").into(),
        "UHMWPE" => "UHMWPE".into(),
        "Combined" => tr("Комбінований").into(),
        "Titan" => tr("Титан").into(),
        "Aluminium" => tr("Алюміній").into(),
        "ArmoredSteel" => tr("Бронесталь").into(),
        "Ceramic" => tr("Кераміка").into(),
        "Glass" => tr("Скло").into(),
        other => other.to_string(),
    }
}

/// Колір класу захисту: вищий клас — тепліший.
fn class_color(c: i64) -> (Color32, Color32) {
    match c {
        ..=2 => (theme::CARD_HI, theme::MUTED),
        3 => (theme::BLUE_BG, theme::BLUE),
        4 => (theme::GREEN_BG, GREEN),
        5 => (Color32::from_rgb(52, 46, 22), GOLD),
        _ => (theme::RED_BG, RED),
    }
}

/// Штраф у відсотках («-7%»), нуль — «—».
fn penalty(v: f64) -> (String, Color32) {
    let p = (v * 100.0).round() as i64;
    if p == 0 { ("—".into(), theme::MUTED) } else { (format!("{p}%"), RED) }
}

impl App {
    pub(super) fn armor_tab(&mut self, ui: &mut egui::Ui) {
        let armor: Vec<Item> = self.items.data.iter().filter(|i| i.armor().is_some()).cloned().collect();
        let count = |k: ArmorKind| armor.iter().filter(|i| i.armor().is_some_and(|(x, _)| x == k)).count();

        let mut pick: Option<Option<ArmorKind>> = None;
        egui::Panel::left("armor_kinds")
            .resizable(true)
            .default_size(220.0)
            .frame(egui::Frame::new().fill(theme::BG).inner_margin(egui::Margin::same(12)))
            .show(ui, |ui| {
                let w = ui.available_width();
                theme::search(ui, &mut self.armor.query, tr("Назва броні…"), w);
                ui.add_space(8.0);
                ui.label(theme::subtitle(tr("Вид")));
                ui.spacing_mut().item_spacing.y = 2.0;
                let entry = |ui: &mut egui::Ui, sel: bool, label: &str, n: usize| {
                    theme::row(ui, sel, 26.0, |ui| {
                        ui.label(label);
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.label(theme::small(n.to_string()));
                        });
                    })
                    .clicked()
                };
                if entry(ui, self.armor.kind.is_none(), tr("Уся броня"), armor.len()) {
                    pick = Some(None);
                }
                for k in ArmorKind::ALL {
                    let n = count(k);
                    if n > 0 && entry(ui, self.armor.kind == Some(k), kind_name(k), n) {
                        pick = Some(Some(k));
                    }
                }
                ui.add_space(10.0);
                ui.label(theme::subtitle(tr("Клас захисту від")));
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing.x = 2.0;
                    for c in 0..=6 {
                        let label = if c == 0 { tr("усі").to_string() } else { c.to_string() };
                        if ui.selectable_label(self.armor.min_class == c, label).clicked() {
                            self.armor.min_class = c;
                        }
                    }
                });
            });
        if let Some(p) = pick {
            self.armor.kind = p;
        }

        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(theme::PANEL).inner_margin(egui::Margin::same(12)))
            .show(ui, |ui| self.armor_table(ui, &armor));
    }

    fn armor_table(&mut self, ui: &mut egui::Ui, armor: &[Item]) {
        if armor.is_empty() {
            super::empty_state(ui, self.items.loading, tr("броні"));
            return;
        }
        let q = fold(self.armor.query.trim());
        let st = &self.armor;
        let mut list: Vec<&Item> = armor
            .iter()
            .filter(|i| {
                let (k, p) = i.armor().unwrap();
                st.kind.is_none_or(|x| x == k)
                    && p.class >= st.min_class
                    && (q.is_empty() || fold(&i.name).contains(&q) || fold(&i.short_name).contains(&q))
            })
            .collect();
        let a = |i: &Item| i.armor().map(|(_, p)| p.clone()).unwrap_or_default();
        list.sort_by(|x, y| {
            let (ax, ay) = (a(x), a(y));
            let ord = match st.sort {
                ArmorSort::Name => x.name.cmp(&y.name),
                ArmorSort::Class => ax.class.cmp(&ay.class).then(ax.durability.total_cmp(&ay.durability)),
                ArmorSort::Durability => ax.durability.total_cmp(&ay.durability),
                // Штрафи від'ємні: за спаданням — спершу без штрафу.
                ArmorSort::Ergo => ax.ergo_penalty.total_cmp(&ay.ergo_penalty),
                ArmorSort::Speed => ax.speed_penalty.total_cmp(&ay.speed_penalty),
                ArmorSort::Weight => x.weight.total_cmp(&y.weight),
                // Без ціни — завжди в кінці.
                ArmorSort::Price => best_price(x).unwrap_or(i64::MAX).cmp(&best_price(y).unwrap_or(i64::MAX)),
            };
            if st.asc { ord } else { ord.reverse() }
        });

        let title = self.armor.kind.map(kind_name).unwrap_or(tr("Уся броня"));
        ui.horizontal(|ui| {
            ui.label(theme::title(title));
            ui.label(theme::small(tf!("предметів: {}", list.len())));
        });
        ui.label(theme::small(tr("Штрафи — до ергономіки й швидкості руху. Клік по заголовку сортує.")));
        ui.add_space(6.0);

        let (icon_w, cls_w, num_w, mat_w, price_w) = (36.0, 50.0, 62.0, 90.0, 112.0);
        let name_w = (ui.available_width() - icon_w - cls_w - num_w * 4.0 - mat_w - price_w - 8.0 * 9.0 - 28.0).max(140.0);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            ui.add_space(10.0);
            ui.allocate_exact_size(egui::vec2(icon_w, 18.0), egui::Sense::hover());
            self.armor_header(ui, ArmorSort::Name, name_w, egui::Align::Min, tr("Назва"));
            self.armor_header(ui, ArmorSort::Class, cls_w, egui::Align::Center, tr("Клас"));
            self.armor_header(ui, ArmorSort::Durability, num_w, egui::Align::Max, tr("Міцність"));
            theme::cell(ui, mat_w, egui::Align::Min, |ui| ui.label(RichText::new(tr("Матеріал")).size(11.5).color(theme::MUTED)));
            self.armor_header(ui, ArmorSort::Ergo, num_w, egui::Align::Max, tr("Ергоном."));
            self.armor_header(ui, ArmorSort::Speed, num_w, egui::Align::Max, tr("Швидк."));
            self.armor_header(ui, ArmorSort::Weight, num_w, egui::Align::Max, tr("Вага"));
            self.armor_header(ui, ArmorSort::Price, price_w, egui::Align::Max, tr("Ціна"));
        });
        ui.separator();

        let images = &mut self.images;
        egui::ScrollArea::vertical().auto_shrink([false, false]).show_rows(ui, 44.0, list.len(), |ui, range| {
            ui.spacing_mut().item_spacing.y = 2.0;
            for item in &list[range] {
                let (kind, p) = item.armor().unwrap();
                theme::row(ui, false, 44.0, |ui| {
                    theme::cell(ui, icon_w, egui::Align::Min, |ui| collect::icon(images, ui, item.icon_link.as_deref(), 34.0));
                    theme::two_lines(ui, name_w, RichText::new(&item.name), theme::small(kind_name(kind)));
                    theme::cell(ui, cls_w, egui::Align::Center, |ui| {
                        let (bg, fg) = class_color(p.class);
                        let (r, _) = ui.allocate_exact_size(egui::vec2(26.0, 22.0), egui::Sense::hover());
                        ui.painter().rect_filled(r, theme::RF, bg);
                        ui.painter().text(r.center(), egui::Align2::CENTER_CENTER, p.class.to_string(), egui::FontId::new(13.0, theme::semibold()), fg);
                    });
                    theme::cell(ui, num_w, egui::Align::Max, |ui| ui.label(format!("{:.0}", p.durability)));
                    theme::cell(ui, mat_w, egui::Align::Min, |ui| {
                        ui.add(egui::Label::new(theme::small(material_name(&p.material))).truncate())
                    });
                    for v in [p.ergo_penalty, p.speed_penalty] {
                        let (t, c) = penalty(v);
                        theme::cell(ui, num_w, egui::Align::Max, |ui| ui.label(RichText::new(t).color(c)));
                    }
                    theme::cell(ui, num_w, egui::Align::Max, |ui| {
                        ui.label(RichText::new(tf!("{} кг", format!("{:.1}", item.weight))).color(theme::MUTED))
                    });
                    theme::cell(ui, price_w, egui::Align::Max, |ui| {
                        ui.with_layout(egui::Layout::top_down(egui::Align::Max), |ui| {
                            ui.spacing_mut().item_spacing.y = 0.0;
                            let flea = item.last_low_price.filter(|v| *v > 0);
                            match (best_trader(item), flea) {
                                (Some(t), _) => {
                                    ui.label(RichText::new(fmt_rub(t.price_rub.unwrap_or(0))).color(GOLD));
                                    let lvl = t.vendor.min_trader_level.map(|l| format!(" {}", roman(l))).unwrap_or_default();
                                    ui.label(theme::small(format!("{}{lvl}", t.vendor.name)));
                                }
                                (None, Some(f)) => {
                                    ui.label(RichText::new(fmt_rub(f)).color(GOLD));
                                    ui.label(theme::small(tr("барахолка")));
                                }
                                (None, None) => {
                                    ui.add_space(9.0);
                                    ui.label(theme::muted(tr("не продається")));
                                }
                            }
                        });
                    });
                })
                .on_hover_ui(|ui| {
                    ui.label(RichText::new(&item.name).strong());
                    let (t, _) = penalty(p.turn_penalty);
                    ui.label(tf!("Штраф до повороту: {}", t));
                });
            }
        });
    }

    fn armor_header(&mut self, ui: &mut egui::Ui, s: ArmorSort, w: f32, align: egui::Align, label: &str) {
        let active = self.armor.sort == s;
        let arrow = match (active, self.armor.asc) {
            (false, _) => "",
            (true, true) => " ▲",
            (true, false) => " ▼",
        };
        theme::cell(ui, w, align, |ui| {
            let text = RichText::new(format!("{label}{arrow}")).size(11.5).color(if active { GOLD } else { theme::MUTED });
            if ui.add(egui::Button::new(text).frame(false)).clicked() {
                if active {
                    self.armor.asc = !self.armor.asc;
                } else {
                    self.armor.sort = s;
                    // Найкращі зверху: назва А–Я, легші й дешевші, решта — за спаданням.
                    self.armor.asc = matches!(s, ArmorSort::Name | ArmorSort::Weight | ArmorSort::Price);
                }
            }
        });
    }
}
