//! Скидання прогресу після вайпу: старі квести прибираємо, а взяті й здані після нього беремо з логів гри.

use std::collections::BTreeSet;

use eframe::egui::{self, RichText};

use super::{App, GOLD, GREEN, Msg, Payload, intro, theme};
use crate::gamelog::{self, LogEvent, LogUpdate};
use crate::i18n::tr;
use crate::quests;
use crate::store::Progress;

/// Мітка сесії гри `РРРРММДДггххсс` → день `РРРРММДД`.
const DAY: u64 = 1_000_000;

#[derive(Clone, Copy, PartialEq)]
enum Choice {
    /// День вайпу, знайдений у логах.
    Found,
    /// День вибрав гравець.
    Day,
    /// Нічого з логів не брати.
    Clean,
}

pub(super) struct WipeState {
    /// Уся історія квестів з логів (`None` — ще читаємо).
    log: Option<LogUpdate>,
    /// Сесія, з якої почався новий прогрес (зовнішній `None` — ще не шукали).
    found: Option<Option<u64>>,
    choice: Choice,
    day: u64,
}

/// Квести, прийняті й здані в цьому режимі від сесії `since`.
fn replay(events: &[LogEvent], mode: &str, since: u64) -> Progress {
    let mut p = Progress { game_mode: mode.to_string(), ..Default::default() };
    for e in events.iter().filter(|e| e.mode == mode && e.at >= since) {
        p.apply_event(e);
    }
    p
}

fn day_label(day: u64) -> String {
    format!("{:02}.{:02}.{}", day % 100, day / 100 % 100, day / 10_000)
}

impl App {
    pub(super) fn wipe_open(&mut self, ctx: &egui::Context) {
        self.wipe = Some(WipeState { log: None, found: None, choice: Choice::Clean, day: 0 });
        let (tx, ctx, dir) = (self.tx.clone(), ctx.clone(), self.progress.game_dir.clone());
        std::thread::spawn(move || {
            let _ = tx.send(Msg { tag: String::new(), payload: Payload::WipeLog(gamelog::history(&dir)) });
            ctx.request_repaint();
        });
    }

    pub(super) fn wipe_log(&mut self, log: LogUpdate) {
        if let Some(w) = &mut self.wipe {
            w.log = Some(log);
        }
    }

    pub(super) fn wipe_ui(&mut self, ctx: &egui::Context) {
        let Some(mut w) = self.wipe.take() else { return };
        let mode = self.progress.game_mode.clone();
        let days: Vec<u64> = w
            .log
            .iter()
            .flat_map(|l| &l.events)
            .filter(|e| e.mode == mode)
            .map(|e| e.at / DAY)
            .collect::<BTreeSet<_>>()
            .into_iter()
            .rev()
            .collect();
        if let Some(log) = &w.log
            && w.found.is_none()
            && !self.tasks.data.is_empty()
        {
            let found = quests::last_wipe(&self.tasks.data, &log.events, &mode);
            if found.is_some() {
                w.choice = Choice::Found;
            }
            w.day = found.map(|f| f / DAY).or(days.first().copied()).unwrap_or(0);
            w.found = Some(found);
        }
        let ready = w.found.is_some();
        let mut close = false;
        let mut reset = false;
        let out = intro::window(ctx, "wipe", |ui| {
            let name = match mode.as_str() {
                "pve" => "PvE",
                "seasonal" => tr("Сезон"),
                _ => "PvP",
            };
            ui.label(theme::title(tf!("Почати спочатку · {}", name)));
            ui.add_space(6.0);
            ui.add(egui::Label::new(tr("Гра зберігає логи й після вайпу, тому програма бачить старі квести та рівень. Скидання прибере їх лише в програмі, у грі нічого не зміниться.")).wrap());
            ui.add_space(4.0);
            ui.add(egui::Label::new(theme::muted(tr("Буде очищено: квести, рівень, сюжет, схованку, зібрані предмети, ключі й покупки цього режиму. Статистика рейдів залишиться."))).wrap());
            ui.add_space(10.0);
            if ready {
                ui.label(theme::subtitle(tr("Коли був вайп?")));
                ui.add_space(4.0);
                if let Some(Some(f)) = w.found {
                    ui.radio_value(&mut w.choice, Choice::Found, tf!("{} — знайдено в логах: квести почалися заново", day_label(f / DAY)));
                }
                if !days.is_empty() {
                    ui.horizontal(|ui| {
                        ui.radio_value(&mut w.choice, Choice::Day, tr("Інший день:"));
                        egui::ComboBox::from_id_salt("wipe_day").selected_text(day_label(w.day)).show_ui(ui, |ui| {
                            for d in &days {
                                if ui.selectable_value(&mut w.day, *d, day_label(*d)).clicked() {
                                    w.choice = Choice::Day;
                                }
                            }
                        });
                    });
                }
                ui.radio_value(&mut w.choice, Choice::Clean, tr("Щойно: почати з порожнього списку"));
                ui.add_space(6.0);
                let (active, done) = match &w.log {
                    Some(log) if w.choice != Choice::Clean => {
                        let p = replay(&log.events, &mode, w.since());
                        let n = |m: &std::collections::BTreeMap<String, BTreeSet<String>>| m.get(&mode).map_or(0, |s| s.len());
                        (n(&p.active_tasks), n(&p.completed_tasks))
                    }
                    _ => (0, 0),
                };
                ui.label(RichText::new(tf!("Після скидання — прийнято квестів: {} · виконано: {}", active, done)).color(GREEN));
            } else {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(theme::muted(tr("Читаємо логи гри…")));
                });
            }
            if self.progress.token().is_some() {
                ui.add_space(6.0);
                ui.add(
                    egui::Label::new(
                        RichText::new(theme::with_icon(theme::I_WARN, tr("У TarkovTracker старий прогрес залишиться: скиньте його й на сайті, інакше імпорт поверне старі квести."))).color(GOLD),
                    )
                    .wrap(),
                );
            }
            ui.add_space(14.0);
            ui.horizontal(|ui| {
                reset = ui.add_enabled(ready, theme::primary(tr("Скинути прогрес"))).clicked();
                close = ui.button(tr("Закрити")).clicked();
            });
        });
        if reset {
            self.wipe_apply(&w, &mode);
        } else if !close && !out {
            self.wipe = Some(w);
        }
    }

    fn wipe_apply(&mut self, w: &WipeState, mode: &str) {
        self.progress.save();
        crate::backup::before();
        self.wipe_undo = Some((mode.to_string(), Box::new(self.progress.clone())));
        let (events, newest) = w.log.as_ref().map_or((&[][..], 0), |l| (l.events.as_slice(), l.newest));
        let clean = w.choice == Choice::Clean;
        let fresh = if clean { Progress::default() } else { replay(events, mode, w.since()) };
        self.progress.copy_mode(&fresh, mode);
        // Старіші сесії більше не враховуємо, навіть якщо логи доведеться перечитати.
        let since = if clean { newest } else { w.since() };
        if since > 0 {
            self.progress.wipes.insert(mode.to_string(), since);
        }
        self.progress.save();
        self.implied_sig = Default::default();
    }

    /// Кнопки в налаштуваннях: почати спочатку й передумати.
    pub(super) fn wipe_buttons(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            if ui.button(tr("Був вайп? Почати спочатку…")).clicked() {
                self.wipe_open(&ui.ctx().clone());
            }
            if let Some((mode, _)) = &self.wipe_undo
                && *mode == self.progress.game_mode
                && ui.button(tr("Повернути як було")).on_hover_text(tr("Повернути прогрес, який був до скидання. Можна, доки програму не закрито.")).clicked()
                && let Some((mode, old)) = self.wipe_undo.take()
            {
                self.progress.copy_mode(&old, &mode);
                self.progress.save();
                self.implied_sig = Default::default();
            }
        });
    }
}

impl WipeState {
    /// Від якої сесії брати квести.
    fn since(&self) -> u64 {
        match (self.choice, self.found) {
            (Choice::Found, Some(Some(f))) => f,
            _ => self.day * DAY,
        }
    }
}
