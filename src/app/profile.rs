//! Вкладка «Профіль»: рівень, навички, досягнення й спорядження з файлу tarkov.dev.

use std::collections::HashMap;
use std::path::Path;

use eframe::egui::{self, RichText};

use super::{App, GOLD, GREEN, Msg, Payload, RED, collect, fmt_rub, group_thousands, theme};
use crate::api::Item;
use crate::i18n::tr;
use crate::profile::{self, ELITE, Gear, Info, Names, Profile, Stats};
use crate::store;

#[derive(Default)]
pub(super) struct ProfileState {
    pub names: Names,
    /// Підсумок останнього завантаження: (вдалося, текст).
    note: Option<(bool, String)>,
}

fn slot_name(slot: &str) -> Option<&'static str> {
    Some(match slot {
        "FirstPrimaryWeapon" => tr("Зброя на ремені"),
        "SecondPrimaryWeapon" => tr("Зброя за спиною"),
        "Holster" => tr("Кобура"),
        "Scabbard" => tr("Ніж"),
        "Headwear" => tr("Голова"),
        "Earpiece" => tr("Навушники"),
        "FaceCover" => tr("Обличчя"),
        "Eyewear" => tr("Окуляри"),
        "ArmorVest" => tr("Бронежилет"),
        "TacticalVest" => tr("Розвантаження"),
        "Backpack" => tr("Рюкзак"),
        "SecuredContainer" => tr("Захищений контейнер"),
        "ArmBand" => tr("Пов'язка"),
        // Кишені та інше службове.
        _ => return None,
    })
}

fn mode_name(mode: &str) -> &'static str {
    match mode {
        "pve" => "PvE",
        "seasonal" => tr("Сезон"),
        _ => "PvP",
    }
}

fn bar(ui: &mut egui::Ui, part: f32, color: egui::Color32) {
    ui.add(egui::ProgressBar::new(part.clamp(0.0, 1.0)).desired_width(ui.available_width()).desired_height(4.0).fill(color));
}

impl App {
    /// Назви навичок і досягнень — у фоні разом з рештою даних.
    pub(super) fn load_profile_names(&self, ctx: &egui::Context) {
        let (tx, ctx, lang) = (self.tx.clone(), ctx.clone(), self.progress.lang.clone());
        std::thread::spawn(move || {
            if let Ok(names) = crate::snapshot::profile_names(&lang) {
                store::save_json(&profile::cache_file(&lang), &names);
                let _ = tx.send(Msg { tag: String::new(), payload: Payload::ProfileNames(lang, names) });
                ctx.request_repaint();
            }
        });
    }

    pub(super) fn profile_import(&mut self, path: &Path) {
        self.profile.note = Some(match self.profile_read(path) {
            Ok(text) => (true, text),
            Err(text) => (false, text),
        });
    }

    fn profile_read(&mut self, path: &Path) -> Result<String, String> {
        let text = std::fs::read_to_string(path).map_err(|e| tf!("Не вдалося прочитати файл: {}", e))?;
        let new = profile::parse(&text)?;
        if self.log.account_id.as_ref().is_some_and(|a| !new.account.is_empty() && *a != new.account) {
            return Err(tr("Це профіль іншого гравця: номер акаунта не збігається з логами гри.").into());
        }
        let mode = new.mode.map_or_else(|| self.progress.game_mode.clone(), str::to_string);
        if self.progress.profiles.get(&mode).is_some_and(|old| old.updated > new.profile.updated) {
            return Err(tr("У застосунку вже новіший профіль. Збережіть файл на сайті ще раз.").into());
        }
        let level = new.profile.level();
        self.progress.player_level.insert(mode.clone(), level);
        if !new.profile.faction.is_empty() {
            self.progress.faction = new.profile.faction.clone();
        }
        self.progress.profiles.insert(mode.clone(), new.profile);
        self.progress.save();
        self.implied_sig = Default::default();
        Ok(tf!("Профіль завантажено: {}, рівень {}", mode_name(&mode), level))
    }

    fn profile_pick(&mut self) {
        let mut dialog = rfd::FileDialog::new().add_filter("JSON", &["json"]);
        if let Some(d) = std::env::var_os("USERPROFILE").map(|h| Path::new(&h).join("Downloads")).filter(|d| d.is_dir()) {
            dialog = dialog.set_directory(d);
        }
        if let Some(path) = dialog.pick_file() {
            self.profile_import(&path);
        }
    }

    pub(super) fn profile_tab(&mut self, ui: &mut egui::Ui) {
        egui::CentralPanel::default().frame(egui::Frame::new().fill(theme::PANEL).inner_margin(egui::Margin::same(16))).show(ui, |ui| {
            let mode = self.progress.game_mode.clone();
            ui.horizontal(|ui| {
                ui.label(theme::title(tr("Профіль")));
                theme::chip(ui, mode_name(&mode), theme::BLUE, theme::BLUE_BG);
                if ui.add(theme::primary(theme::with_icon(theme::I_DOWNLOAD, tr("Завантажити файл…")))).clicked() {
                    self.profile_pick();
                }
                let url = match &self.log.account_id {
                    Some(aid) => format!("https://tarkov.dev/players/{}/{aid}", if mode == "seasonal" { "regular" } else { &mode }),
                    None => "https://tarkov.dev/players".into(),
                };
                if ui
                    .button(theme::with_icon(theme::I_LINK, tr("Мій профіль на tarkov.dev")))
                    .on_hover_text(tr("Відкрити сторінку в браузері. Номер акаунта взято з логів гри; сама програма туди нічого не надсилає."))
                    .clicked()
                {
                    let _ = open::that(&url);
                }
                if let Some(p) = self.progress.profiles.get(&mode).filter(|p| p.updated > 0) {
                    ui.label(theme::small(tf!("дані від {}", crate::market::fmt_time(p.updated, crate::market::utc_offset()))));
                }
            });
            if let Some((ok, text)) = &self.profile.note {
                ui.colored_label(if *ok { GREEN } else { RED }, text);
            }
            ui.add_space(8.0);
            let Self { progress, profile: st, items, images, .. } = self;
            let Some(p) = progress.profiles.get(&mode) else {
                theme::section(ui, theme::I_INFO, tr("Як додати профіль"), |ui| {
                    for (n, step) in [
                        tr("Відкрийте «Мій профіль на tarkov.dev» і виберіть там свій режим гри."),
                        tr("Дочекайтеся, поки сторінка завантажиться, і натисніть «Save profile» — збережеться файл .json."),
                        tr("Натисніть тут «Завантажити файл…» і виберіть його."),
                    ]
                    .iter()
                    .enumerate()
                    {
                        ui.add(egui::Label::new(format!("{}. {step}", n + 1)).wrap());
                    }
                    ui.add_space(4.0);
                    ui.add(egui::Label::new(theme::small(tr("Застосунок покаже точний рівень, навички, досягнення й спорядження, а у схованці — яких навичок бракує. Файл лишається на вашому комп'ютері."))).wrap());
                });
                return;
            };
            egui::ScrollArea::vertical().id_salt("profile").auto_shrink([false, false]).show(ui, |ui| {
                summary(ui, p);
                ui.add_space(8.0);
                ui.columns(2, |cols| {
                    skills(&mut cols[0], images, p, &st.names);
                    cols[0].add_space(8.0);
                    mastering(&mut cols[0], p, &st.names);
                    fights(&mut cols[1], p);
                    cols[1].add_space(8.0);
                    equipment(&mut cols[1], images, &p.gear, &items.data);
                    cols[1].add_space(8.0);
                    achievements(&mut cols[1], images, p, &st.names);
                });
            });
        });
    }
}

fn summary(ui: &mut egui::Ui, p: &Profile) {
    let (level, into, need) = profile::level_of(p.experience);
    theme::card(ui, |ui| {
        ui.horizontal_wrapped(|ui| {
            theme::stat(ui, 110.0, tr("Рівень"), RichText::new(level.to_string()).color(GOLD));
            theme::stat(ui, 110.0, tr("Престиж"), RichText::new(p.prestige.to_string()));
            theme::stat(ui, 150.0, tr("Досвід"), RichText::new(group_thousands(p.experience)));
            theme::stat(ui, 130.0, tr("Час у грі"), RichText::new(tf!("{} год", group_thousands(p.played / 3600))));
        });
        if need > 0 {
            ui.add_space(4.0);
            bar(ui, into as f32 / need as f32, GOLD);
            ui.label(theme::small(tf!("до рівня {} ще {} досвіду", level + 1, group_thousands(need - into))));
        }
    });
}

fn skills(ui: &mut egui::Ui, images: &mut crate::images::ImageCache, p: &Profile, names: &Names) {
    let known: HashMap<&str, &Info> = names.skills.iter().map(|s| (s.id.as_str(), s)).collect();
    // Службові навички ботів у даних без назви — їх не показуємо.
    let mut list: Vec<(&Info, f64)> = p.skills.iter().filter_map(|(id, v)| Some((*known.get(id.as_str())?, *v))).collect();
    list.sort_by(|a, b| b.1.total_cmp(&a.1));
    theme::section(ui, theme::I_CHART, tr("Навички"), |ui| {
        if list.is_empty() {
            ui.label(theme::muted(tr("Назви навичок ще завантажуються…")));
        }
        for (s, v) in list {
            let level = profile::skill_level(v);
            ui.horizontal(|ui| {
                collect::icon(images, ui, Some(s.image.as_str()), 30.0);
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    ui.horizontal(|ui| {
                        ui.label(&s.name);
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if level >= ELITE {
                                ui.label(RichText::new(tr("еліта")).color(GOLD));
                            } else {
                                ui.label(RichText::new(level.to_string()).color(GOLD));
                            }
                        });
                    });
                    let part = if level >= ELITE { 1.0 } else { (v % 100.0) as f32 / 100.0 };
                    bar(ui, part, theme::BLUE);
                });
            });
        }
    });
}

fn mastering(ui: &mut egui::Ui, p: &Profile, names: &Names) {
    let mut list: Vec<(&Info, i64)> = names.weapons.iter().filter_map(|w| Some((w, *p.mastering.get(&w.id)? as i64))).collect();
    if list.is_empty() {
        return;
    }
    list.sort_by_key(|x| -x.1);
    theme::section(ui, theme::I_TARGET, tr("Володіння зброєю"), |ui| {
        for (w, v) in list.iter().take(12) {
            let (level, goal) = match w.need {
                [two, _] if *v < two => (1, two),
                [two, three] if *v < two + three => (2, two + three),
                [two, three] => (3, two + three),
            };
            ui.horizontal(|ui| {
                ui.label(&w.name);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(RichText::new(tf!("рів. {}", level)).color(GOLD));
                    if level < 3 {
                        ui.label(theme::small(format!("{v}/{goal}")));
                    }
                });
            });
        }
        if list.len() > 12 {
            ui.label(theme::small(tf!("і ще {}", list.len() - 12)));
        }
    });
}

fn fights(ui: &mut egui::Ui, p: &Profile) {
    theme::section(ui, theme::I_SQUAD, tr("Рейди"), |ui| {
        let share = |s: &Stats| if s.raids > 0 { format!("{} ({}%)", s.survived, s.survived * 100 / s.raids) } else { "0".into() };
        let kd = |s: &Stats| if s.deaths > 0 { format!("{:.2}", s.kills as f64 / s.deaths as f64) } else { "—".into() };
        let rows: [(&str, String, String); 9] = [
            (tr("Рейдів"), p.pmc.raids.to_string(), p.scav.raids.to_string()),
            (tr("Вижив"), share(&p.pmc), share(&p.scav)),
            (tr("Загинув"), p.pmc.killed.to_string(), p.scav.killed.to_string()),
            (tr("Втік"), p.pmc.runner.to_string(), p.scav.runner.to_string()),
            (tr("Переходів"), p.pmc.transit.to_string(), p.scav.transit.to_string()),
            (tr("Убивств"), p.pmc.kills.to_string(), p.scav.kills.to_string()),
            (tr("Убито ЧВК"), p.pmc.pmc_kills.to_string(), p.scav.pmc_kills.to_string()),
            (tr("Убивств на смерть"), kd(&p.pmc), kd(&p.scav)),
            (tr("Найдовша серія виживань"), p.pmc.streak.to_string(), p.scav.streak.to_string()),
        ];
        egui::Grid::new("profile_fights").num_columns(3).spacing([24.0, 5.0]).show(ui, |ui| {
            ui.label("");
            ui.label(theme::small(tr("ЧВК")));
            ui.label(theme::small(tr("Дикий")));
            ui.end_row();
            for (name, pmc, scav) in rows {
                ui.label(theme::muted(name));
                ui.label(pmc);
                ui.label(scav);
                ui.end_row();
            }
        });
    });
}

fn equipment(ui: &mut egui::Ui, images: &mut crate::images::ImageCache, gear: &[Gear], items: &[Item]) {
    let by_id: HashMap<&str, &Item> = items.iter().map(|i| (i.id.as_str(), i)).collect();
    let price = |id: &String| by_id.get(id.as_str()).map_or(0, |i| i.best_value());
    let rows: Vec<(&'static str, &Item, i64)> = gear
        .iter()
        .filter_map(|g| Some((slot_name(&g.slot)?, *by_id.get(g.item.as_str())?, price(&g.item) + g.parts.iter().map(price).sum::<i64>())))
        .collect();
    theme::section(ui, theme::I_SHIELD, tr("Спорядження"), |ui| {
        if rows.is_empty() {
            ui.label(theme::muted(tr("У профілі немає спорядження.")));
            return;
        }
        for (slot, item, value) in &rows {
            ui.horizontal(|ui| {
                collect::icon(images, ui, item.icon_link.as_deref(), 34.0);
                let w = (ui.available_width() - 100.0).max(80.0);
                ui.allocate_ui(egui::vec2(w, 36.0), |ui| {
                    ui.vertical(|ui| {
                        ui.set_width(w);
                        ui.spacing_mut().item_spacing.y = 1.0;
                        ui.add(egui::Label::new(&item.name).truncate());
                        ui.label(theme::small(*slot));
                    });
                });
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(if *value > 0 { fmt_rub(*value) } else { "—".into() });
                });
            });
        }
        ui.separator();
        ui.label(tf!("Разом приблизно {}", fmt_rub(rows.iter().map(|r| r.2).sum())))
            .on_hover_text(tr("Предмети разом з модулями за найкращою ціною продажу. Вмісту рюкзака, розвантаження та схрону в профілі немає."));
    });
}

fn achievements(ui: &mut egui::Ui, images: &mut crate::images::ImageCache, p: &Profile, names: &Names) {
    let mut list: Vec<(&Info, u64)> = names.achievements.iter().filter_map(|a| Some((a, *p.achievements.get(&a.id)?))).collect();
    list.sort_by_key(|x| std::cmp::Reverse(x.1));
    let offset = crate::market::utc_offset();
    let day = |t: u64| {
        let (y, m, d, _, _) = crate::market::civil(t, offset);
        format!("{d:02}.{m:02}.{y}")
    };
    theme::section(ui, theme::I_TROPHY, tr("Досягнення"), |ui| {
        ui.label(theme::small(tf!("отримано {} з {}", p.achievements.len(), names.achievements.len().max(p.achievements.len()))));
        for (a, at) in &list {
            let color = match a.rarity.as_str() {
                "legendary" => GOLD,
                "rare" => theme::BLUE,
                _ => theme::TEXT,
            };
            ui.horizontal(|ui| {
                collect::icon(images, ui, Some(a.image.as_str()), 34.0);
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 1.0;
                    ui.add(egui::Label::new(RichText::new(&a.name).color(color)).truncate()).on_hover_text(&a.text);
                    ui.label(theme::small(tf!("{} · є в {}% гравців", day(*at), a.percent)));
                });
            });
        }
        if p.achievements.len() > list.len() {
            ui.label(theme::small(tf!("і ще {}", p.achievements.len() - list.len())));
        }
    });
}
