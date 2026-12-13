//! Вкладка «Статистика»: рейди з логів гри — порейдово й за днями.
//! Час, мапа, ЧВК чи Дикий, сервер, квести після рейду й продажі на барахолці збираються самі,
//! а результат рейду (вижив / загинув / MIA) гравець позначає одним кліком.

use std::collections::BTreeMap;

use eframe::egui::{self, RichText};

use super::{App, GOLD, GREEN, Msg, Payload, RED, fmt_duration, fmt_rub, theme};
use crate::i18n::tr;
use crate::market::civil;
use crate::raidlog::{self, Raid, RaidLog};

/// Як часто перечитувати логи: на вкладці — частіше.
const SCAN_TAB: f64 = 15.0;
const SCAN_BG: f64 = 120.0;
const MAX_ROWS: usize = 300;

pub(super) struct StatsState {
    /// Вибраний день `РРРР-ММ-ДД`; `None` — усі дні.
    pub(super) day: Option<String>,
    scanning: bool,
    last_scan: f64,
    offset: i64,
}

impl Default for StatsState {
    fn default() -> Self {
        Self { day: None, scanning: false, last_scan: f64::NEG_INFINITY, offset: crate::market::utc_offset() }
    }
}

/// Підсумок за набір рейдів.
#[derive(Default)]
struct Summary {
    raids: usize,
    scav: usize,
    secs: i64,
    survived: usize,
    marked: usize,
    sold: i64,
    quests_done: usize,
}

fn weekday(y: i64, m: u32, d: u32) -> &'static str {
    // Алгоритм Сакамото: 0 — неділя.
    let t = [0, 3, 2, 5, 0, 3, 5, 1, 4, 6, 2, 4];
    let y = if m < 3 { y - 1 } else { y };
    let w = (y + y / 4 - y / 100 + y / 400 + t[(m - 1) as usize] + d as i64).rem_euclid(7);
    [tr("нд"), tr("пн"), tr("вт"), tr("ср"), tr("чт"), tr("пт"), tr("сб")][w as usize]
}

impl App {
    /// Перечитати логи у фоні (раз на кілька хвилин, а на вкладці — частіше).
    pub(super) fn stats_tick(&mut self, ctx: &egui::Context) {
        if !self.progress.log_sync || self.stats.scanning {
            return;
        }
        let t = ctx.input(|i| i.time);
        let every = if self.tab == super::Tab::Stats { SCAN_TAB } else { SCAN_BG };
        if t - self.stats.last_scan < every {
            return;
        }
        self.stats.last_scan = t;
        self.stats.scanning = true;
        let (tx, ctx, custom, offset) = (self.tx.clone(), ctx.clone(), self.progress.game_dir.clone(), self.stats.offset);
        std::thread::spawn(move || {
            let log = crate::gamelog::find_game_dir(&custom).map(|d| raidlog::scan(&d, offset));
            let _ = tx.send(Msg { tag: String::new(), payload: Payload::Raids(log) });
            ctx.request_repaint();
        });
    }

    pub(super) fn stats_apply(&mut self, log: Option<RaidLog>) {
        self.stats.scanning = false;
        if let Some(log) = log
            && self.raids.merge(log)
        {
            self.raids.save();
        }
    }

    fn day_key(&self, t: u64) -> String {
        let (y, m, d, _, _) = civil(t, self.stats.offset);
        format!("{y}-{m:02}-{d:02}")
    }

    fn day_label(&self, key: &str) -> String {
        let n = |a: usize, b: usize| key.get(a..b).and_then(|s| s.parse::<i64>().ok()).unwrap_or(0);
        let (y, m, d) = (n(0, 4), n(5, 7) as u32, n(8, 10) as u32);
        format!("{d:02}.{m:02} · {}", weekday(y, m, d))
    }

    fn hm(&self, t: u64) -> String {
        let (_, _, _, h, m) = civil(t, self.stats.offset);
        format!("{h:02}:{m:02}")
    }

    fn map_name(&self, location: &str) -> String {
        self.maps
            .data
            .iter()
            .find(|m| m.name_id.eq_ignore_ascii_case(location))
            .map(|m| m.name.clone())
            .unwrap_or_else(|| if location.is_empty() { tr("невідома мапа").into() } else { location.to_string() })
    }

    /// Ціна продажу в рублях (долари й євро — за курсом торговця).
    fn sale_rub(&self, s: &raidlog::Sale) -> i64 {
        if s.currency == raidlog::ROUBLES {
            return s.amount;
        }
        let rate = self.items.data.iter().find(|i| i.id == s.currency).and_then(|i| i.buy_cost()).unwrap_or(1);
        s.amount * rate
    }

    fn summary(&self, raids: &[&Raid], day: Option<&str>) -> Summary {
        let mode = &self.progress.game_mode;
        let in_day = |t: u64| day.is_none_or(|d| self.day_key(t) == d);
        Summary {
            raids: raids.len(),
            scav: raids.iter().filter(|r| r.scav).count(),
            secs: raids.iter().filter_map(|r| r.end.map(|e| e.saturating_sub(r.start) as i64)).sum(),
            survived: raids.iter().filter(|r| self.raids.outcome(r).0 == "survived").count(),
            marked: raids.iter().filter(|r| !self.raids.outcome(r).0.is_empty()).count(),
            sold: self.raids.sales.iter().filter(|s| &s.mode == mode && in_day(s.at)).map(|s| self.sale_rub(s)).sum(),
            quests_done: self.raids.quests.iter().filter(|q| &q.mode == mode && q.kind == 1 && in_day(q.at)).count(),
        }
    }

    pub(super) fn stats_tab(&mut self, ui: &mut egui::Ui) {
        let mode = self.progress.game_mode.clone();
        let raids: Vec<Raid> = self.raids.raids.iter().filter(|r| r.mode == mode).cloned().collect();
        let mut days: BTreeMap<String, Vec<Raid>> = BTreeMap::new();
        for r in &raids {
            days.entry(self.day_key(r.start)).or_default().push(r.clone());
        }
        // Дні з продажами без рейдів теж показуємо.
        for s in self.raids.sales.iter().filter(|s| s.mode == mode) {
            days.entry(self.day_key(s.at)).or_default();
        }

        egui::Panel::left("stats_days")
            .resizable(false)
            .exact_size(250.0)
            .frame(egui::Frame::new().fill(theme::PANEL).inner_margin(egui::Margin::same(12)).stroke(egui::Stroke::new(1.0, theme::BORDER)))
            .show(ui, |ui| {
                ui.label(theme::subtitle(theme::with_icon(theme::I_CHART, tr("Статистика"))));
                ui.label(theme::small(tr("Рейди з логів гри, поточний режим гри.")));
                ui.add_space(8.0);
                egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    let all: Vec<&Raid> = raids.iter().collect();
                    let s = self.summary(&all, None);
                    let sel = self.stats.day.is_none();
                    let r = theme::row(ui, sel, 44.0, |ui| {
                        theme::two_lines(
                            ui,
                            200.0,
                            RichText::new(tr("Усі дні")).color(theme::TEXT),
                            theme::small(tf!("{} рейдів · {}", s.raids, fmt_duration(s.secs))),
                        );
                    });
                    if r.clicked() {
                        self.stats.day = None;
                    }
                    for (key, list) in days.iter().rev() {
                        let refs: Vec<&Raid> = list.iter().collect();
                        let s = self.summary(&refs, Some(key));
                        let sel = self.stats.day.as_deref() == Some(key.as_str());
                        let mut sub = tf!("{} рейдів · {}", s.raids, fmt_duration(s.secs));
                        if s.sold > 0 {
                            sub.push_str(&format!(" · +{}", fmt_rub(s.sold)));
                        }
                        let r = theme::row(ui, sel, 44.0, |ui| {
                            theme::two_lines(ui, 200.0, RichText::new(self.day_label(key)).color(theme::TEXT), theme::small(sub));
                        });
                        if r.clicked() {
                            self.stats.day = Some(key.clone());
                        }
                    }
                });
            });

        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(theme::PANEL).inner_margin(egui::Margin::same(16)))
            .show(ui, |ui| {
                if !self.progress.log_sync {
                    theme::empty(ui, theme::I_CHART, tr("Читання логів вимкнено"), tr("Увімкніть «Синхронізувати квести з гри» в налаштуваннях — статистика береться з логів гри."));
                    return;
                }
                if days.is_empty() {
                    theme::empty(ui, theme::I_CHART, tr("Ще немає рейдів"), tr("Зіграйте рейд — він з’явиться тут сам. Беремо дані з логів гри, нічого не надсилаємо."));
                    return;
                }
                let day = self.stats.day.clone().filter(|d| days.contains_key(d));
                let list: Vec<Raid> = match &day {
                    Some(d) => days.get(d).cloned().unwrap_or_default(),
                    None => raids.clone(),
                };
                egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                    // Не ширше за панель: інакше рядки з елементами справа вилазять за край.
                    ui.set_max_width(ui.available_width().min(900.0));
                    let head = match &day {
                        Some(d) => self.day_label(d),
                        None => tr("Усі дні").into(),
                    };
                    ui.label(theme::title(head));
                    ui.add_space(8.0);
                    self.stats_cards(ui, &list, day.as_deref());
                    ui.add_space(10.0);
                    self.stats_maps(ui, &list);
                    ui.add_space(10.0);
                    self.stats_raids(ui, &list);
                    self.stats_sales(ui, day.as_deref());
                });
            });
    }

    fn stats_cards(&self, ui: &mut egui::Ui, list: &[Raid], day: Option<&str>) {
        let refs: Vec<&Raid> = list.iter().collect();
        let s = self.summary(&refs, day);
        let w = ((ui.available_width() - 4.0 * 8.0) / 5.0).clamp(110.0, 180.0);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = egui::vec2(8.0, 8.0);
            let raids = if s.scav > 0 { tf!("{} (Дикий: {})", s.raids, s.scav) } else { s.raids.to_string() };
            theme::stat(ui, w, tr("Рейдів"), RichText::new(raids));
            theme::stat(ui, w, tr("У рейдах"), RichText::new(fmt_duration(s.secs)));
            let surv = if s.marked == 0 {
                RichText::new("—").color(theme::MUTED)
            } else {
                let pct = s.survived * 100 / s.marked;
                RichText::new(format!("{pct}% · {}/{}", s.survived, s.marked)).color(if pct >= 50 { GREEN } else { RED })
            };
            theme::stat(ui, w, tr("Виживання"), surv);
            theme::stat(ui, w, tr("Барахолка"), RichText::new(if s.sold > 0 { format!("+{}", fmt_rub(s.sold)) } else { "—".into() }).color(GOLD));
            theme::stat(ui, w, tr("Квестів здано"), RichText::new(s.quests_done.to_string()));
        });
        if s.marked < s.raids {
            ui.label(theme::small(tr("Гра не пише результат рейду в логи. «Загинув» програма ставить сама, якщо після рейду прийшло повідомлення страховки; решту позначайте вручну — виживання рахується лише за позначеними рейдами.")));
        }
    }

    fn stats_maps(&self, ui: &mut egui::Ui, list: &[Raid]) {
        let mut by_map: BTreeMap<String, (usize, usize, usize)> = BTreeMap::new();
        for r in list {
            let e = by_map.entry(self.map_name(&r.location)).or_default();
            e.0 += 1;
            let (outcome, _) = self.raids.outcome(r);
            if outcome == "survived" {
                e.1 += 1;
            }
            if !outcome.is_empty() {
                e.2 += 1;
            }
        }
        if by_map.is_empty() {
            return;
        }
        let mut v: Vec<_> = by_map.into_iter().collect();
        v.sort_by(|a, b| b.1.0.cmp(&a.1.0).then(a.0.cmp(&b.0)));
        ui.label(RichText::new(tr("Мапи").to_uppercase()).size(11.0).color(theme::MUTED).family(theme::heading()));
        ui.horizontal_wrapped(|ui| {
            for (name, (n, surv, marked)) in v {
                let text = if marked > 0 { tf!("{} ×{} · вижив {}/{}", name, n, surv, marked) } else { format!("{name} ×{n}") };
                theme::chip(ui, text, theme::TEXT, theme::CARD_HI);
            }
        });
    }

    fn stats_raids(&mut self, ui: &mut egui::Ui, list: &[Raid]) {
        ui.label(RichText::new(tr("Рейди").to_uppercase()).size(11.0).color(theme::MUTED).family(theme::heading()));
        ui.add_space(2.0);
        let mut set: Option<(String, String)> = None;
        // Квести після рейду — до початку наступного.
        let all_starts: Vec<u64> = self.raids.raids.iter().filter(|r| r.mode == self.progress.game_mode).map(|r| r.start).collect();
        let latest = all_starts.iter().copied().max();
        let store_now = crate::store::now();
        for r in list.iter().rev().take(MAX_ROWS) {
            let next = all_starts.iter().copied().filter(|&s| s > r.start).min().unwrap_or(u64::MAX);
            let after: Vec<&raidlog::QuestEv> = self
                .raids
                .quests
                .iter()
                .filter(|q| q.mode == r.mode && q.at >= r.start && q.at < next)
                .collect();
            theme::card(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    let when = match r.end {
                        Some(e) => format!("{}–{}", self.hm(r.start), self.hm(e)),
                        // Кінця немає: або рейд іде зараз, або гру закрили посеред рейду.
                        None if Some(r.start) == latest && store_now.saturating_sub(r.start) < 3 * 3600 => tf!("{} – триває", self.hm(r.start)),
                        None => tf!("{} – кінець не записано", self.hm(r.start)),
                    };
                    ui.label(RichText::new(when).family(theme::semibold()).color(theme::TEXT));
                    if let Some(e) = r.end {
                        ui.label(RichText::new(fmt_duration(e.saturating_sub(r.start) as i64)).color(GOLD));
                    }
                    ui.label(RichText::new(self.map_name(&r.location)).color(theme::TEXT));
                    if r.scav {
                        theme::chip(ui, tr("Дикий"), theme::GREEN, theme::GREEN_BG);
                    } else {
                        theme::chip(ui, tr("ЧВК"), theme::BLUE, theme::BLUE_BG);
                    }
                    if self.stats.day.is_none() {
                        ui.label(theme::small(self.day_label(&self.day_key(r.start))));
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let (eff, auto) = self.raids.outcome(r);
                        let mut out = eff.to_string();
                        let opts = [
                            ("mia".to_string(), tr("MIA")),
                            ("killed".to_string(), tr("Загинув")),
                            ("survived".to_string(), tr("Вижив")),
                        ];
                        if theme::segmented(ui, &mut out, &opts) {
                            set = Some((r.id.clone(), out.clone()));
                        }
                        if !r.outcome.is_empty() && ui.small_button(theme::I_CLOSE).on_hover_text(tr("Зняти позначку")).clicked() {
                            set = Some((r.id.clone(), String::new()));
                        }
                        if auto {
                            ui.label(theme::small(tr("авто"))).on_hover_text(tr("Після рейду прийшло повідомлення страховки: застраховані речі лишилися в рейді, отже ЧВК не вийшов. Можна виправити вручну."));
                        }
                    });
                });
                let mut meta = Vec::new();
                if !r.server.is_empty() {
                    meta.push(tf!("сервер {}", r.server));
                }
                if r.wait_secs > 0 {
                    meta.push(tf!("очікування {}", fmt_wait(r.wait_secs)));
                }
                if !meta.is_empty() {
                    ui.label(theme::small(meta.join(" · ")));
                }
                if !after.is_empty() {
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = egui::vec2(4.0, 4.0);
                        ui.label(theme::small(tr("Після рейду:")));
                        for q in after {
                            let name = self.tasks.data.iter().find(|t| t.id == q.task).map_or(q.task.as_str(), |t| t.name.as_str());
                            let (label, fg, bg) = match q.kind {
                                0 => (tf!("взято: {}", name), theme::BLUE, theme::BLUE_BG),
                                1 => (tf!("здано: {}", name), theme::GREEN, theme::GREEN_BG),
                                _ => (tf!("провалено: {}", name), theme::RED, theme::RED_BG),
                            };
                            theme::chip(ui, label, fg, bg);
                        }
                    });
                }
            });
            ui.add_space(4.0);
        }
        if let Some((id, outcome)) = set
            && let Some(r) = self.raids.raids.iter_mut().find(|r| r.id == id)
        {
            r.outcome = outcome;
            self.raids.save();
        }
    }

    fn stats_sales(&self, ui: &mut egui::Ui, day: Option<&str>) {
        let mode = &self.progress.game_mode;
        let sales: Vec<&raidlog::Sale> = self
            .raids
            .sales
            .iter()
            .filter(|s| &s.mode == mode && day.is_none_or(|d| self.day_key(s.at) == d))
            .collect();
        if sales.is_empty() {
            return;
        }
        ui.add_space(8.0);
        ui.label(RichText::new(tr("Продано на барахолці").to_uppercase()).size(11.0).color(theme::MUTED).family(theme::heading()));
        ui.add_space(2.0);
        for s in sales.iter().rev().take(MAX_ROWS) {
            let name = self.items.data.iter().find(|i| i.id == s.item).map_or(s.item.as_str(), |i| i.name.as_str());
            theme::row(ui, false, 26.0, |ui| {
                ui.label(theme::small(if day.is_some() { self.hm(s.at) } else { crate::market::fmt_time(s.at, self.stats.offset) }));
                ui.add(egui::Label::new(RichText::new(format!("{name} ×{}", s.count)).color(theme::TEXT)).truncate());
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(RichText::new(format!("+{}", fmt_rub(self.sale_rub(s)))).color(GOLD));
                });
            });
        }
    }
}

fn fmt_wait(secs: u32) -> String {
    if secs < 60 { tf!("{} с", secs) } else { tf!("{} хв {} с", secs / 60, secs % 60) }
}
