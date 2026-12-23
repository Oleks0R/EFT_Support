//! Вкладка «Боси»: де кожен з'являється і з яким шансом, охорона, здоров'я та що з нього падає.

use eframe::egui::{self, RichText};

use super::livemap::{fmt_ago, is_goon, latest_goons};
use super::{App, GOLD, RED, collect, fmt_rub, theme};
use crate::api::{Boss, BossSpawn, Item, MapInfo};
use crate::i18n::tr;

#[derive(Default)]
pub(super) struct BossState {
    pub(super) selected: Option<String>,
}

fn part_name(id: &str) -> &'static str {
    match id {
        "Head" => tr("Голова"),
        "Chest" => tr("Груди"),
        "Stomach" => tr("Живіт"),
        "LeftArm" => tr("Ліва рука"),
        "RightArm" => tr("Права рука"),
        "LeftLeg" => tr("Ліва нога"),
        "RightLeg" => tr("Права нога"),
        _ => "",
    }
}

/// Де з'являється бос: (мапа, запис про появу).
fn spawns_of<'a>(boss: &Boss, maps: &'a [MapInfo]) -> Vec<(&'a MapInfo, &'a BossSpawn)> {
    let mut out: Vec<(&MapInfo, &BossSpawn)> = maps
        .iter()
        .flat_map(|m| {
            m.bosses
                .iter()
                .filter(|b| (!b.boss.id.is_empty() && b.boss.id == boss.id) || b.boss.name == boss.name)
                .map(move |b| (m, b))
        })
        .collect();
    out.sort_by(|a, b| b.1.spawn_chance.total_cmp(&a.1.spawn_chance).then(a.0.name.cmp(&b.0.name)));
    out
}

/// Появи боса, зібрані по мапах: найбільший шанс, усі місця й охорона без повторів.
struct MapSpawn {
    map: String,
    chance: f64,
    places: Vec<String>,
    /// Охоронець → (мін., макс. кількість).
    guards: Vec<(String, i64, i64)>,
}

fn by_map(spawns: &[(&MapInfo, &BossSpawn)]) -> Vec<MapSpawn> {
    let mut out: Vec<MapSpawn> = Vec::new();
    for (m, s) in spawns {
        let i = match out.iter().position(|x| x.map == m.name) {
            Some(i) => i,
            None => {
                out.push(MapSpawn { map: m.name.clone(), chance: 0.0, places: Vec::new(), guards: Vec::new() });
                out.len() - 1
            }
        };
        let e = &mut out[i];
        e.chance = e.chance.max(s.spawn_chance);
        for l in &s.spawn_locations {
            if readable_place(&l.name) && !e.places.contains(&l.name) {
                e.places.push(l.name.clone());
            }
        }
        for g in &s.escorts {
            let counts: Vec<i64> = g.amount.iter().map(|a| a.count).filter(|c| *c > 0).collect();
            let (lo, hi) = (counts.iter().min().copied().unwrap_or(0), counts.iter().max().copied().unwrap_or(0));
            match e.guards.iter_mut().find(|x| x.0 == g.boss.name) {
                Some(x) => {
                    x.1 = x.1.min(lo);
                    x.2 = x.2.max(hi);
                }
                None => e.guards.push((g.boss.name.clone(), lo, hi)),
            }
        }
    }
    out.sort_by(|a, b| b.chance.total_cmp(&a.chance).then(a.map.cmp(&b.map)));
    out
}

/// Службові назви точок («1BD1PortAmbush1», «Outside_t3», «SternTop») не показуємо.
fn readable_place(name: &str) -> bool {
    if name.is_empty() {
        return false;
    }
    if name.contains(' ') || !name.is_ascii() {
        return true;
    }
    let camel = name.chars().skip(1).any(|c| c.is_ascii_uppercase());
    !(camel || name.contains('_') || name.chars().any(|c| c.is_ascii_digit()))
}

fn pct(v: f64) -> String {
    format!("{:.0}%", v * 100.0)
}

impl App {
    pub(super) fn bosses_tab(&mut self, ui: &mut egui::Ui) {
        let maps = self.maps.data.clone();
        let mut bosses: Vec<(Boss, f64, usize)> = self
            .bosses
            .data
            .iter()
            .filter(|b| !b.name.is_empty())
            .map(|b| {
                let s = by_map(&spawns_of(b, &maps));
                let best = s.iter().map(|m| m.chance).fold(0.0, f64::max);
                (b.clone(), best, s.len())
            })
            .filter(|(_, _, n)| *n > 0)
            .collect();
        bosses.sort_by(|a, b| a.0.name.cmp(&b.0.name));
        // Один бос може мати кілька id (різні варіанти) — показуємо одного, з портретом і лутом.
        bosses.sort_by_key(|b| (b.0.name.clone(), b.0.image_portrait_link.is_none(), std::cmp::Reverse(b.0.items.len())));
        bosses.dedup_by(|a, b| a.0.name == b.0.name);
        // Вибраний id може бути іншим варіантом того ж боса (напр., із загального пошуку).
        if let Some(s) = self.boss_view.selected.clone()
            && !bosses.iter().any(|b| b.0.id == s)
        {
            let name = self.bosses.data.iter().find(|b| b.id == s).map(|b| b.name.clone());
            self.boss_view.selected = name.and_then(|n| bosses.iter().find(|b| b.0.name == n)).map(|b| b.0.id.clone());
        }
        if self.boss_view.selected.is_none() {
            self.boss_view.selected = bosses.first().map(|b| b.0.id.clone());
        }

        let mut pick = None;
        egui::Panel::left("boss_list")
            .resizable(true)
            .default_size(260.0)
            .frame(egui::Frame::new().fill(theme::BG).inner_margin(egui::Margin::same(12)))
            .show(ui, |ui| {
                ui.label(theme::subtitle(tr("Боси")));
                if bosses.is_empty() {
                    super::empty_state(ui, self.bosses.loading || self.maps.loading, tr("босів"));
                    return;
                }
                self.goons_line(ui);
                ui.add_space(4.0);
                egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    for (b, best, n) in &bosses {
                        let sel = self.boss_view.selected.as_deref() == Some(b.id.as_str());
                        let resp = theme::row(ui, sel, 52.0, |ui| {
                            collect::icon(&mut self.images, ui, b.image_portrait_link.as_deref(), 44.0);
                            ui.vertical(|ui| {
                                ui.spacing_mut().item_spacing.y = 0.0;
                                ui.add(egui::Label::new(RichText::new(&b.name).family(theme::semibold())).truncate());
                                ui.label(theme::small(tf!("мап: {} · до {}", n, pct(*best))));
                            });
                        });
                        if resp.clicked() {
                            pick = Some(b.id.clone());
                        }
                    }
                });
            });
        if pick.is_some() {
            self.boss_view.selected = pick;
        }

        let boss = self
            .boss_view
            .selected
            .as_ref()
            .and_then(|id| bosses.iter().find(|b| &b.0.id == id))
            .map(|b| b.0.clone());
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(theme::PANEL).inner_margin(egui::Margin::same(14)))
            .show(ui, |ui| match boss {
                Some(b) => {
                    egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| self.boss_details(ui, &b, &maps));
                }
                None => theme::empty(ui, theme::I_BOSS, tr("Оберіть боса ліворуч"), tr("Покажемо, де він з’являється, його охорону й лут.")),
            });
    }

    fn boss_details(&mut self, ui: &mut egui::Ui, b: &Boss, maps: &[MapInfo]) {
        let spawns = by_map(&spawns_of(b, maps));
        ui.horizontal(|ui| {
            collect::icon(&mut self.images, ui, b.image_portrait_link.as_deref(), 96.0);
            ui.vertical(|ui| {
                ui.label(theme::title(&b.name));
                let hp: i64 = b.health.iter().map(|h| h.max).sum();
                if hp > 0 {
                    ui.label(RichText::new(tf!("Здоров’я: {}", hp)).color(RED).size(15.0));
                    let parts: Vec<String> = b
                        .health
                        .iter()
                        .filter(|h| !part_name(&h.id).is_empty())
                        .map(|h| format!("{} {}", part_name(&h.id), h.max))
                        .collect();
                    ui.label(theme::small(parts.join(" · ")));
                }
            });
        });
        ui.add_space(8.0);

        theme::section(ui, theme::I_MAPS, tr("Де з’являється"), |ui| {
            if spawns.is_empty() {
                ui.label(theme::muted(tr("Немає даних про появу.")));
            }
            let seen = if is_goon(&b.normalized_name) { latest_goons(self) } else { None };
            for s in &spawns {
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new(&s.map).family(theme::semibold()));
                    ui.label(RichText::new(pct(s.chance)).color(GOLD).family(theme::semibold()));
                    if let Some((_, ago)) = seen.as_ref().filter(|(m, _)| *m == s.map) {
                        theme::chip(ui, theme::with_icon(theme::I_WARN, &tf!("бачили {}", fmt_ago(*ago))), RED, theme::RED_BG);
                    }
                    if !s.places.is_empty() {
                        ui.label(theme::small(s.places.join(", ")));
                    }
                });
                if !s.guards.is_empty() {
                    let guards: Vec<String> = s
                        .guards
                        .iter()
                        .map(|(name, lo, hi)| {
                            let n = if lo == hi { lo.to_string() } else { format!("{lo}–{hi}") };
                            format!("{name} ×{n}")
                        })
                        .collect();
                    ui.label(theme::small(tf!("Охорона: {}", guards.join(", "))));
                }
                ui.add_space(4.0);
            }
        });

        // Лут: найчастіші предмети.
        let mut loot: Vec<(&Item, f64)> = b
            .items
            .iter()
            .filter_map(|l| Some((self.items.data.iter().find(|i| i.id == l.id)?, l.prevalence.unwrap_or(0.0))))
            .collect();
        // Той самий предмет трапляється в кількох слотах — лишаємо найчастіший запис.
        loot.sort_by(|a, b| a.0.id.cmp(&b.0.id).then(b.1.total_cmp(&a.1)));
        loot.dedup_by(|a, b| a.0.id == b.0.id);
        loot.sort_by(|a, b| b.1.total_cmp(&a.1).then(b.0.best_value().cmp(&a.0.best_value())));
        loot.truncate(40);
        let loot: Vec<(Item, f64)> = loot.into_iter().map(|(i, p)| (i.clone(), p)).collect();
        theme::section(ui, theme::I_COLLECT, tr("Що з нього падає"), |ui| {
            if loot.is_empty() {
                ui.label(theme::muted(tr("Немає даних про лут.")));
                return;
            }
            ui.label(theme::small(tr("Найчастіші предмети в спорядженні й кишенях; відсоток — як часто трапляється.")));
            ui.add_space(4.0);
            let col_w = ((ui.available_width() - 8.0) / 2.0).max(260.0);
            egui::Grid::new("boss_loot").num_columns(2).spacing([8.0, 4.0]).show(ui, |ui| {
                for (n, (item, p)) in loot.iter().enumerate() {
                    ui.allocate_ui(egui::vec2(col_w, 36.0), |ui| {
                        ui.horizontal(|ui| {
                            ui.set_width(col_w);
                            collect::icon(&mut self.images, ui, item.icon_link.as_deref(), 32.0);
                            ui.vertical(|ui| {
                                ui.spacing_mut().item_spacing.y = 0.0;
                                ui.add(egui::Label::new(&item.name).truncate());
                                let mut sub = Vec::new();
                                if *p > 0.0 {
                                    sub.push(format!("{p:.0}%"));
                                }
                                if item.best_value() > 0 {
                                    sub.push(fmt_rub(item.best_value()));
                                }
                                ui.label(theme::small(sub.join(" · ")));
                            });
                        });
                    });
                    if n % 2 == 1 {
                        ui.end_row();
                    }
                }
            });
        });
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn hides_internal_place_names() {
        for bad in ["1BD1PortAmbush1", "Outside_t3", "SternTop", "EngineHide", ""] {
            assert!(!super::readable_place(bad), "{bad}");
        }
        for good in ["Второй этаж", "Dorms", "Second floor", "Stern"] {
            assert!(super::readable_place(good), "{good}");
        }
    }
}
