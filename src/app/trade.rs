//! Вкладка «Торгівля»: історія цін на барахолці, прогноз, калькулятор прибутку
//! та сповіщення, коли куплений предмет час продавати.

use eframe::egui::{self, Color32, Pos2, Rect, RichText, Stroke, Vec2};

use super::{App, GOLD, GREEN, Msg, Payload, RED, collect, fmt_rub, name_matches, theme};
use crate::api::{self, Item};
use crate::i18n::{fold, tr};
use crate::market::{self, History, Sample};
use crate::store::{self, Trade};

/// Як часто брати свіжі ціни, с (історія пишеться рідше — див. `market::RECORD_EVERY`).
const PRICES_EVERY: u64 = 15 * 60;

#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub(super) enum TradeSort {
    /// Найбільше подешевшали за 48 годин — можна купити.
    #[default]
    Cheaper,
    /// Найбільше подорожчали — можна продати.
    Pricier,
    /// Куплені й відстежувані.
    Mine,
}

#[derive(Default)]
pub(super) struct TradeState {
    pub sort: TradeSort,
    pub query: String,
    pub selected: Option<String>,
    /// Історія цін поточного режиму (режим, дані).
    history: Option<(String, History)>,
    loading: bool,
    /// Калькулятор: для якого предмета введено купівлю, ціна купівлі й бажаний прибуток.
    calc_item: String,
    buy: i64,
    profit: i64,
    /// Предмети, які дійшли до цілі (для банера).
    pub alerts: Vec<String>,
    offset: Option<i64>,
}

impl TradeState {
    fn offset(&mut self) -> i64 {
        *self.offset.get_or_insert_with(market::utc_offset)
    }
}

impl App {
    fn trade_mode(&self) -> String {
        api::api_mode(&self.progress.game_mode).to_string()
    }

    /// Підвантажити історію цін режиму у фоні (файл може бути кілька десятків МБ).
    fn trade_load_history(&mut self, ctx: &egui::Context) {
        let mode = self.trade_mode();
        if self.trade.loading || self.trade.history.as_ref().is_some_and(|(m, _)| *m == mode) {
            return;
        }
        self.trade.loading = true;
        let (tx, ctx) = (self.tx.clone(), ctx.clone());
        std::thread::spawn(move || {
            let h = market::load(&mode, store::now());
            let _ = tx.send(Msg { tag: String::new(), payload: Payload::History(mode, h) });
            ctx.request_repaint();
        });
    }

    pub(super) fn trade_history_loaded(&mut self, mode: String, h: History) {
        self.trade.loading = false;
        if mode == self.trade_mode() {
            self.trade.history = Some((mode, h));
        }
    }

    /// Свіжі ціни прийшли: записати знімок і перевірити покупки.
    pub(super) fn trade_on_prices(&mut self, ctx: &egui::Context) {
        let mode = self.trade_mode();
        let now = store::now();
        if let Err(e) = market::record(&mode, &self.items.data, now) {
            eprintln!("price history: {e}");
        }
        // Знімок міг записати і фоновий потік — додаємо його в пам'ять, якщо там його ще немає.
        let t = market::last_recorded(&mode);
        if let Some((m, h)) = &mut self.trade.history
            && *m == mode
            && t > h.last + 60
        {
            h.push(t, &self.items.data);
        }
        self.trade_check_alerts(ctx);
    }

    /// Фоновий потік: кожні 15 хв бере свіжі ціни, записує історію й сповіщає про продаж —
    /// навіть коли вікно сховане в трей (тоді egui не малює кадрів).
    pub(super) fn start_price_worker(&self, ctx: &egui::Context) {
        let (tx, ctx) = (self.tx.clone(), ctx.clone());
        std::thread::spawn(move || {
            let mut told: std::collections::HashSet<(String, i64)> = Default::default();
            // Під час запуску дані оновлює сам інтерфейс.
            let mut asked = store::now();
            loop {
                std::thread::sleep(std::time::Duration::from_secs(60));
                // Налаштування й покупки беремо з диска: їх щоразу зберігає інтерфейс.
                let Some(p) = store::load_json::<store::Progress>("progress.json") else { continue };
                let mode = api::api_mode(&p.game_mode).to_string();
                if store::now().saturating_sub(asked) < PRICES_EVERY {
                    continue;
                }
                asked = store::now();
                let Ok(items) = api::fetch::<Vec<Item>>(api::Kind::Items, &p.lang, &mode) else { continue };
                let now = store::now();
                let tag = format!("{}_{}", p.lang, mode);
                let cached = store::Cached { fetched_at: now, data: items };
                store::save_json(&store::cache_name(api::Kind::Items.key(), &tag), &cached);
                let _ = market::record(&mode, &cached.data, now);
                if p.notify_toast {
                    for t in p.trades().iter().filter(|t| !t.notified) {
                        let Some(item) = cached.data.iter().find(|i| i.id == t.item_id) else { continue };
                        let price = item.last_low_price.unwrap_or(0);
                        if price >= t.target && told.insert((t.item_id.clone(), t.target)) {
                            let _ = crate::tray::notify(
                                tr("Час продавати"),
                                &tf!("{}: зараз {} (ціль {})", item.name, fmt_rub(price), fmt_rub(t.target)),
                            );
                        }
                    }
                }
                let _ = tx.send(Msg { tag, payload: Payload::Items(Ok(cached)) });
                ctx.request_repaint();
            }
        });
    }

    fn trade_check_alerts(&mut self, ctx: &egui::Context) {
        let mut hit = Vec::new();
        let items = &self.items.data;
        for t in self.progress.trades_mut().iter_mut().filter(|t| !t.notified) {
            let Some(item) = items.iter().find(|i| i.id == t.item_id) else { continue };
            if item.last_low_price.unwrap_or(0) >= t.target {
                t.notified = true;
                hit.push(t.item_id.clone());
            }
        }
        if !hit.is_empty() {
            self.progress.save();
            for id in hit {
                if !self.trade.alerts.contains(&id) {
                    self.trade.alerts.push(id);
                }
            }
            ctx.send_viewport_cmd(egui::ViewportCommand::RequestUserAttention(
                egui::UserAttentionType::Informational,
            ));
        }
    }

    /// Банер «час продавати» над будь-якою вкладкою.
    pub(super) fn trade_banner(&mut self, ui: &mut egui::Ui) {
        if self.trade.alerts.is_empty() {
            return;
        }
        let names: Vec<(String, String)> = self
            .trade
            .alerts
            .iter()
            .map(|id| {
                let name = self.items.data.iter().find(|i| &i.id == id).map_or(id.clone(), |i| i.name.clone());
                (id.clone(), name)
            })
            .collect();
        let mut open = None;
        let mut dismiss = false;
        egui::Panel::top("trade_alert")
            .frame(egui::Frame::new().fill(theme::GREEN_BG).inner_margin(egui::Margin::symmetric(12, 6)))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(theme::with_icon(theme::I_PRICES, tr("Час продавати:"))).color(GREEN).strong());
                    for (id, name) in &names {
                        if ui.link(name).clicked() {
                            open = Some(id.clone());
                        }
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if theme::icon_button(ui, theme::I_CLOSE, tr("Сховати")).clicked() {
                            dismiss = true;
                        }
                    });
                });
            });
        if let Some(id) = open {
            self.tab = super::Tab::Trade;
            self.trade.selected = Some(id);
            self.trade.sort = TradeSort::Mine;
            dismiss = true;
        }
        if dismiss {
            self.trade.alerts.clear();
        }
    }

    pub(super) fn trade_tab(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        self.trade_load_history(&ctx);

        egui::Panel::left("trade_list")
            .resizable(true)
            .default_size(420.0)
            .min_size(320.0)
            .frame(egui::Frame::new().fill(theme::BG).inner_margin(egui::Margin::same(12)))
            .show(ui, |ui| self.trade_list(ui));

        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(theme::PANEL).inner_margin(egui::Margin::same(12)))
            .show(ui, |ui| {
                let item = self
                    .trade
                    .selected
                    .as_ref()
                    .and_then(|id| self.items.data.iter().find(|i| &i.id == id))
                    .cloned();
                match item {
                    Some(item) => {
                        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| self.trade_details(ui, &item));
                    }
                    None => theme::empty(
                        ui,
                        theme::I_PRICES,
                        tr("Оберіть предмет ліворуч"),
                        tr("Покажемо графік ціни за тиждень, прогноз і скільки можна заробити."),
                    ),
                }
            });
    }

    fn trade_list(&mut self, ui: &mut egui::Ui) {
        let w = ui.available_width();
        theme::search(ui, &mut self.trade.query, tr("Пошук предмета…"), w);
        ui.add_space(4.0);
        let mut sort = self.trade.sort;
        let mine = tf!("Мої покупки ({})", self.progress.trades().len());
        theme::segmented(
            ui,
            &mut sort,
            &[(TradeSort::Cheaper, tr("Подешевшали")), (TradeSort::Pricier, tr("Подорожчали")), (TradeSort::Mine, &mine)],
        );
        self.trade.sort = sort;
        ui.label(theme::small(match sort {
            TradeSort::Cheaper => tr("Зміна найнижчої ціни за 48 годин — дешевше звичайного, можна купувати."),
            TradeSort::Pricier => tr("Подорожчали за 48 годин — вигідний момент продати."),
            TradeSort::Mine => tr("Що ви купили й за скільки треба продати."),
        }));
        let hist = match &self.trade.history {
            Some((_, h)) if h.snapshots > 0 => tf!(
                "Історія цін: {} знімків, з {}",
                h.snapshots,
                market::fmt_time(h.first, self.trade.offset.unwrap_or(0))
            ),
            _ if self.trade.loading => tr("Завантажую історію цін…").to_string(),
            _ => tr("Історію цін записуємо кожні 30 хв, поки програма відкрита.").to_string(),
        };
        ui.label(theme::small(theme::with_icon(theme::I_CLOCK, &hist)));
        ui.add_space(6.0);

        if self.items.data.is_empty() {
            super::empty_state(ui, self.items.loading, tr("цін"));
            return;
        }

        let q = fold(self.trade.query.trim());
        let alt = &self.alt_items;
        let flea_ok = |i: &&Item| i.last_low_price.unwrap_or(0) > 0 && !i.types.iter().any(|t| t == "noFlea");
        // (предмет, покупка)
        let mut rows: Vec<(&Item, Option<(usize, &Trade)>)> = match sort {
            TradeSort::Mine => self
                .progress
                .trades()
                .iter()
                .enumerate()
                .filter_map(|(n, t)| Some((self.items.data.iter().find(|i| i.id == t.item_id)?, Some((n, t)))))
                .filter(|(i, _)| name_matches(&q, &i.id, &i.name, &i.short_name, alt))
                .collect(),
            _ => {
                let mut v: Vec<&Item> = self
                    .items
                    .data
                    .iter()
                    .filter(flea_ok)
                    // Дешеві й рідкісні предмети дають шумні відсотки.
                    .filter(|i| !q.is_empty() || (i.last_offer_count.unwrap_or(10) >= 5 && i.last_low_price.unwrap_or(0) >= 5_000))
                    .filter(|i| name_matches(&q, &i.id, &i.name, &i.short_name, alt))
                    .collect();
                let ch = |i: &Item| i.change_last48h_percent.unwrap_or(0.0);
                if sort == TradeSort::Cheaper {
                    v.sort_by(|a, b| ch(a).total_cmp(&ch(b)));
                } else {
                    v.sort_by(|a, b| ch(b).total_cmp(&ch(a)));
                }
                v.into_iter().map(|i| (i, None)).collect()
            }
        };
        if rows.is_empty() {
            let (head, hint) = if sort == TradeSort::Mine {
                (tr("Покупок ще немає"), tr("Оберіть предмет, введіть ціну купівлі й натисніть «Купив»."))
            } else {
                (tr("Нічого не знайдено"), tr("Спробуйте коротшу назву або скорочення, наприклад «GPU»."))
            };
            theme::empty(ui, theme::I_SEARCH, head, hint);
            return;
        }
        rows.truncate(400);

        let selected = self.trade.selected.clone();
        let images = &mut self.images;
        let mut clicked = None;
        let mut remove = None;
        egui::ScrollArea::vertical().auto_shrink([false, false]).show_rows(ui, 44.0, rows.len(), |ui, range| {
            ui.spacing_mut().item_spacing.y = 2.0;
            for (item, trade) in &rows[range] {
                let now = item.last_low_price.unwrap_or(0);
                let resp = theme::row(ui, selected.as_deref() == Some(item.id.as_str()), 44.0, |ui| {
                    theme::cell(ui, 36.0, egui::Align::Min, |ui| collect::icon(images, ui, item.icon_link.as_deref(), 34.0));
                    let right = if trade.is_some() { 150.0 } else { 120.0 };
                    let name_w = (ui.available_width() - right - 8.0).max(100.0);
                    let sub = match trade {
                        Some((_, t)) => tf!("купили за {} · ціль {}", fmt_rub(t.buy), fmt_rub(t.target)),
                        None => item.short_name.clone(),
                    };
                    theme::two_lines(ui, name_w, RichText::new(&item.name), theme::small(sub));
                    theme::cell(ui, right, egui::Align::Max, |ui| {
                        ui.label(RichText::new(fmt_rub(now)).family(theme::semibold()).color(GOLD));
                        match trade {
                            Some((n, t)) => {
                                if theme::icon_button(ui, theme::I_CLOSE, tr("Прибрати покупку")).clicked() {
                                    remove = Some(*n);
                                }
                                if now >= t.target {
                                    ui.label(RichText::new(tr("продавати")).color(GREEN).size(12.0))
                                } else {
                                    ui.label(theme::small(tf!("ще {}", fmt_rub(t.target - now))))
                                }
                            }
                            None => match item.change_last48h_percent {
                                Some(c) => ui.label(RichText::new(format!("{c:+.1}%")).size(12.0).color(if c > 0.0 { GREEN } else { RED })),
                                None => ui.label(theme::muted("—")),
                            },
                        }
                    });
                });
                if resp.clicked() {
                    clicked = Some(item.id.clone());
                }
            }
        });
        if let Some(id) = clicked {
            self.trade.selected = Some(id);
        }
        if let Some(n) = remove {
            self.progress.trades_mut().remove(n);
            self.progress.save();
        }
    }

    fn trade_details(&mut self, ui: &mut egui::Ui, item: &Item) {
        let offset = self.trade.offset();
        let now_t = store::now();
        let rates = crate::snapshot::flea_rates();
        let samples: Vec<Sample> = self
            .trade
            .history
            .as_ref()
            .and_then(|(_, h)| h.items.get(&item.id))
            .cloned()
            .unwrap_or_default();
        let week = market::stats(&samples, now_t, 7);
        let current = item.last_low_price.unwrap_or(0);

        // Заголовок.
        ui.horizontal(|ui| {
            collect::icon(&mut self.images, ui, item.icon_link.as_deref(), 56.0);
            ui.vertical(|ui| {
                ui.label(theme::subtitle(&item.name));
                let mut sub = vec![item.short_name.clone()];
                if let Some(n) = item.last_offer_count {
                    sub.push(tf!("пропозицій: {}", n));
                }
                if let Some(t) = item.updated.as_deref().and_then(market::parse_iso) {
                    sub.push(tf!("ціну оновлено {}", super::ago(t)));
                }
                ui.label(theme::small(sub.join(" · ")));
            });
        });
        ui.add_space(8.0);

        // Плитки з цифрами.
        let tiles: Vec<(&str, RichText)> = vec![
            (tr("Зараз (найнижча)"), RichText::new(fmt_rub(current)).color(GOLD)),
            (tr("Середня за 24 год"), RichText::new(opt(item.avg24h_price))),
            (
                tr("Мін за тиждень"),
                RichText::new(week.as_ref().map_or("—".into(), |s| fmt_rub(s.min.low as i64))).color(GREEN),
            ),
            (
                tr("Макс за тиждень"),
                RichText::new(week.as_ref().map_or("—".into(), |s| fmt_rub(s.max.low as i64))).color(RED),
            ),
            (
                tr("Зміна за 48 год"),
                match item.change_last48h_percent {
                    Some(c) => RichText::new(format!("{c:+.1}%")).color(if c > 0.0 { GREEN } else { RED }),
                    None => RichText::new("—"),
                },
            ),
        ];
        let tile_w = ((ui.available_width() - 8.0 * 4.0) / 5.0).max(110.0);
        ui.horizontal_wrapped(|ui| {
            for (label, value) in tiles {
                theme::stat(ui, tile_w, label, value);
            }
        });
        if week.is_none() {
            ui.label(theme::small(tr(
                "Тижневі мінімум і максимум з’являться, коли програма збере історію цін (записуємо кожні 30 хв, поки вона відкрита).",
            )));
        }
        ui.add_space(8.0);
        if current <= 0 {
            ui.label(theme::muted(tr("Цього предмета зараз немає на барахолці.")));
            return;
        }

        // Калькулятор.
        if self.trade.calc_item != item.id {
            self.trade.calc_item = item.id.clone();
            self.trade.buy = current.max(1);
            self.trade.profit = (current / 10).max(1_000);
        }
        let buy = self.trade.buy.max(1);
        let target = market::price_for_net(item.base_price, buy + self.trade.profit, rates);
        let forecast = market::forecast(&samples, now_t, offset, 24);

        theme::section(ui, theme::I_CLOCK, tr("Ціна за тиждень і прогноз на добу"), |ui| {
            if samples.len() < 2 {
                ui.label(theme::muted(tr(
                    "Ще замало даних для графіка. Залиште програму відкритою — ціни записуються кожні 30 хвилин; за добу з’явиться графік, за півтори — прогноз.",
                )));
            } else {
                price_chart(ui, &samples, &forecast, now_t, offset, buy, target);
                let profile = market::Profile::build(&samples, offset);
                let hours = profile.best_hours();
                if samples.len() >= 24 && !hours.is_empty() {
                    let h: Vec<String> = hours.iter().map(|h| format!("{h:02}:00")).collect();
                    ui.label(theme::small(tf!("Найвища ціна зазвичай близько {}", h.join(", "))));
                }
            }
        });

        theme::section(ui, theme::I_PRICES, tr("Скільки можна заробити"), |ui| {
            egui::Grid::new("trade_calc").num_columns(2).spacing([16.0, 8.0]).show(ui, |ui| {
                ui.label(tr("За скільки купили"));
                ui.add(
                    egui::DragValue::new(&mut self.trade.buy)
                        .range(1..=100_000_000)
                        .speed((current as f64 / 200.0).max(10.0))
                        .custom_formatter(|v, _| fmt_rub(v as i64)),
                );
                ui.end_row();
                ui.label(tr("Скільки хочете заробити"));
                ui.horizontal(|ui| {
                    let max = (buy as f64 * 1.0).max(10_000.0) as i64;
                    ui.add(
                        egui::Slider::new(&mut self.trade.profit, 0..=max)
                            .show_value(false)
                            .step_by(((max / 200).max(100)) as f64),
                    );
                    ui.label(RichText::new(fmt_rub(self.trade.profit)).color(GREEN));
                    ui.label(theme::small(format!("{:+.0}%", self.trade.profit as f64 * 100.0 / buy as f64)));
                });
                ui.end_row();
            });
            ui.add_space(6.0);
            let fee = market::flea_fee(item.base_price, target, rates);
            ui.horizontal_wrapped(|ui| {
                ui.label(tr("Виставляйте за"));
                ui.label(RichText::new(fmt_rub(target)).size(20.0).color(GOLD).family(theme::semibold()));
                ui.label(theme::small(tf!("комісія барахолки {} · на руки {}", fmt_rub(fee), fmt_rub(target - fee))));
            });
            let profit_at = |price: i64| market::net(item.base_price, price, rates) - buy;
            let line = |ui: &mut egui::Ui, label: &str, price: i64| {
                let p = profit_at(price);
                ui.horizontal(|ui| {
                    ui.label(label);
                    ui.label(theme::muted(fmt_rub(price)));
                    ui.label(
                        RichText::new(format!("{}{}", if p >= 0 { "+" } else { "" }, fmt_rub(p)))
                            .color(if p >= 0 { GREEN } else { RED }),
                    );
                });
            };
            line(ui, tr("Якщо продати зараз:"), current);
            if let Some(w) = &week {
                line(
                    ui,
                    &tf!("На тижневому максимумі ({}):", market::fmt_time(w.max.t, offset)),
                    w.max.low as i64,
                );
                let (hit, days) = market::reach_rate(&samples, target, offset);
                if days > 0 {
                    ui.label(theme::small(tf!("Ціна доходила до {} у {} з {} днів", fmt_rub(target), hit, days)));
                }
            }
            if let Some(best) = forecast.iter().max_by(|a, b| a.1.total_cmp(&b.1)) {
                line(ui, &tf!("За прогнозом найвища ({}):", market::fmt_time(best.0, offset)), best.1 as i64);
            }
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                if ui
                    .add(theme::primary(theme::with_icon(theme::I_CHECK, tr("Купив"))))
                    .on_hover_text(tr("Запам’ятати покупку — сповістимо, коли ціна дійде до цілі"))
                    .clicked()
                {
                    self.progress.trades_mut().push(Trade {
                        item_id: item.id.clone(),
                        buy,
                        target,
                        at: now_t,
                        notified: current >= target,
                    });
                    self.progress.save();
                }
                ui.label(theme::small(tr("Комісія — за формулою гри, без бонусів Розвідцентру.")));
            });
        });

        let mine: Vec<(usize, Trade)> = self
            .progress
            .trades()
            .iter()
            .enumerate()
            .filter(|(_, t)| t.item_id == item.id)
            .map(|(n, t)| (n, t.clone()))
            .collect();
        if !mine.is_empty() {
            let mut remove = None;
            theme::section(ui, theme::I_STAR, tr("Ваші покупки"), |ui| {
                for (n, t) in &mine {
                    ui.horizontal(|ui| {
                        let p = market::net(item.base_price, current, rates) - t.buy;
                        ui.label(tf!(
                            "{} · купили за {} · ціль {}",
                            market::fmt_time(t.at, offset),
                            fmt_rub(t.buy),
                            fmt_rub(t.target)
                        ));
                        ui.label(
                            RichText::new(tf!("зараз {}{}", if p >= 0 { "+" } else { "" }, fmt_rub(p)))
                                .color(if p >= 0 { GREEN } else { RED }),
                        );
                        if current >= t.target {
                            theme::chip(ui, tr("час продавати"), GREEN, theme::GREEN_BG);
                        }
                        if ui.small_button(tr("Продав")).clicked() {
                            remove = Some(*n);
                        }
                    });
                }
            });
            if let Some(n) = remove {
                self.progress.trades_mut().remove(n);
                self.progress.save();
            }
        }
    }
}

fn opt(v: Option<i64>) -> String {
    v.filter(|v| *v > 0).map(fmt_rub).unwrap_or_else(|| "—".into())
}

/// Графік: найнижча ціна за тиждень, прогноз зі смугою розкиду, лінії купівлі й цілі.
fn price_chart(
    ui: &mut egui::Ui,
    samples: &[Sample],
    forecast: &[market::ForecastPoint],
    now: u64,
    offset: i64,
    buy: i64,
    target: i64,
) {
    let width = ui.available_width();
    let (resp, painter) = ui.allocate_painter(Vec2::new(width, 240.0), egui::Sense::hover());
    let full = resp.rect;
    painter.rect_filled(full, theme::RF, theme::FIELD);
    let plot = Rect::from_min_max(full.min + Vec2::new(70.0, 10.0), full.max - Vec2::new(10.0, 24.0));

    let t0 = samples.first().map_or(now, |s| s.t).max(now.saturating_sub(7 * 86400));
    let t1 = forecast.last().map_or(now, |f| f.0).max(now);
    let pts: Vec<&Sample> = samples.iter().filter(|s| s.t >= t0 && s.low > 0).collect();
    let mut lo = pts.iter().map(|s| s.low as f64).fold(f64::MAX, f64::min);
    let mut hi = pts.iter().map(|s| s.low as f64).fold(0.0, f64::max);
    for f in forecast {
        lo = lo.min(f.2);
        hi = hi.max(f.3);
    }
    for v in [buy as f64, target as f64] {
        // Лінії купівлі й цілі показуємо, лише якщо вони недалеко від графіка.
        if v > lo * 0.7 && v < hi * 1.3 {
            lo = lo.min(v);
            hi = hi.max(v);
        }
    }
    if lo >= hi {
        lo *= 0.95;
        hi = hi * 1.05 + 1.0;
    }
    let pad = (hi - lo) * 0.08;
    let (lo, hi) = (lo - pad, hi + pad);
    let x = |t: u64| plot.left() + (t.saturating_sub(t0)) as f32 / (t1 - t0).max(1) as f32 * plot.width();
    let y = |v: f64| plot.bottom() - ((v - lo) / (hi - lo)) as f32 * plot.height();
    let grid = Stroke::new(1.0, theme::BORDER);
    let font = egui::FontId::proportional(11.0);

    // Горизонтальна сітка з цінами.
    for i in 0..=4 {
        let v = lo + (hi - lo) * i as f64 / 4.0;
        let yy = y(v);
        painter.hline(plot.x_range(), yy, grid);
        painter.text(Pos2::new(plot.left() - 6.0, yy), egui::Align2::RIGHT_CENTER, fmt_rub(v as i64), font.clone(), theme::MUTED);
    }
    // Вертикальні лінії — опівночі кожної доби.
    let mut day = ((t0 as i64 + offset).div_euclid(86400) + 1) * 86400 - offset;
    while (day as u64) < t1 {
        let xx = x(day as u64);
        painter.vline(xx, plot.y_range(), Stroke::new(1.0, theme::BORDER.gamma_multiply(0.6)));
        painter.text(
            Pos2::new(xx + 3.0, plot.bottom() + 4.0),
            egui::Align2::LEFT_TOP,
            market::fmt_day(day as u64, offset),
            font.clone(),
            theme::MUTED,
        );
        day += 86400;
    }

    // Купівля й ціль.
    let dashed = |v: i64, col: Color32, label: String| {
        let yy = y(v as f64);
        if plot.y_range().contains(yy) {
            painter.add(egui::Shape::dashed_line(
                &[Pos2::new(plot.left(), yy), Pos2::new(plot.right(), yy)],
                Stroke::new(1.0, col),
                6.0,
                4.0,
            ));
            painter.text(Pos2::new(plot.right() - 4.0, yy - 2.0), egui::Align2::RIGHT_BOTTOM, label, font.clone(), col);
        }
    };
    dashed(buy, theme::MUTED, tf!("купівля {}", fmt_rub(buy)));
    dashed(target, GREEN, tf!("ціль {}", fmt_rub(target)));

    // Прогноз: смуга й пунктир.
    if !forecast.is_empty() {
        // Смуга не опукла, тож малюємо її стовпчиками.
        for w in forecast.windows(2) {
            let quad = vec![
                Pos2::new(x(w[0].0), y(w[0].3)),
                Pos2::new(x(w[1].0), y(w[1].3)),
                Pos2::new(x(w[1].0), y(w[1].2)),
                Pos2::new(x(w[0].0), y(w[0].2)),
            ];
            painter.add(egui::Shape::convex_polygon(quad, theme::BLUE.gamma_multiply(0.18), Stroke::NONE));
        }
        let line: Vec<Pos2> = forecast.iter().map(|f| Pos2::new(x(f.0), y(f.1))).collect();
        painter.add(egui::Shape::dashed_line(&line, Stroke::new(1.5, theme::BLUE), 5.0, 3.0));
        let xn = x(now);
        painter.vline(xn, plot.y_range(), Stroke::new(1.0, theme::BLUE.gamma_multiply(0.5)));
        painter.text(Pos2::new(xn + 4.0, plot.top() + 2.0), egui::Align2::LEFT_TOP, tr("прогноз"), font.clone(), theme::BLUE);
    }

    // Ціна. Розриви понад 2 год (програма була закрита) не з’єднуємо.
    let mut seg: Vec<Pos2> = Vec::new();
    let mut prev = 0u64;
    for s in &pts {
        if prev > 0 && s.t - prev > 2 * 3600 && seg.len() > 1 {
            painter.add(egui::Shape::line(std::mem::take(&mut seg), Stroke::new(2.0, GOLD)));
        } else if prev > 0 && s.t - prev > 2 * 3600 {
            seg.clear();
        }
        seg.push(Pos2::new(x(s.t), y(s.low as f64)));
        prev = s.t;
    }
    if seg.len() > 1 {
        painter.add(egui::Shape::line(seg, Stroke::new(2.0, GOLD)));
    } else if let Some(p) = seg.first() {
        painter.circle_filled(*p, 3.0, GOLD);
    }

    // Підказка під курсором.
    if let Some(h) = resp.hover_pos()
        && plot.x_range().contains(h.x)
    {
        let near = pts.iter().min_by_key(|s| (x(s.t) - h.x).abs() as i64);
        let fc = forecast.iter().min_by_key(|f| (x(f.0) - h.x).abs() as i64);
        let (t, text) = match (near, fc) {
            (Some(s), Some(f)) if (x(f.0) - h.x).abs() < (x(s.t) - h.x).abs() => (
                f.0,
                tf!("{} · прогноз {} ({}–{})", market::fmt_time(f.0, offset), fmt_rub(f.1 as i64), fmt_rub(f.2 as i64), fmt_rub(f.3 as i64)),
            ),
            (Some(s), _) => (s.t, format!("{} · {}", market::fmt_time(s.t, offset), fmt_rub(s.low as i64))),
            (None, Some(f)) => (
                f.0,
                tf!("{} · прогноз {} ({}–{})", market::fmt_time(f.0, offset), fmt_rub(f.1 as i64), fmt_rub(f.2 as i64), fmt_rub(f.3 as i64)),
            ),
            (None, None) => return,
        };
        painter.vline(x(t), plot.y_range(), Stroke::new(1.0, theme::TEXT.gamma_multiply(0.4)));
        resp.on_hover_text_at_pointer(text);
    }
}
