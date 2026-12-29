//! Вікна поверх програми: кроки першого запуску та «Що нового» після оновлення.

use eframe::egui::{self, RichText};

use super::{App, GOLD, GREEN, QuestView, RED, Tab, theme};
use crate::changelog::{self, Release};
use crate::i18n::tr;
use crate::updater;

const STEPS: usize = 3;

#[derive(Default)]
pub(super) enum Intro {
    #[default]
    None,
    /// Перший запуск, крок 0–2.
    Welcome(usize),
    News(Vec<&'static Release>),
}

pub(super) fn window(ctx: &egui::Context, id: &str, add: impl FnOnce(&mut egui::Ui)) -> bool {
    let frame = egui::Frame::new()
        .fill(theme::PANEL)
        .stroke(egui::Stroke::new(1.0, theme::BORDER))
        .corner_radius(theme::R)
        .inner_margin(egui::Margin::same(20));
    egui::Modal::new(egui::Id::new(id))
        .frame(frame)
        .show(ctx, |ui| {
            ui.set_width(540.0f32.min(ctx.content_rect().width() - 80.0));
            add(ui);
        })
        .should_close()
}

impl App {
    /// Що показати після запуску.
    pub(super) fn intro_start(&mut self) {
        let has = |name: &str| std::env::args().any(|a| a == name);
        if has("--welcome") {
            self.intro = Intro::Welcome(0);
            return;
        }
        if has("--whats-new") {
            self.intro_news();
            return;
        }
        if has("--screenshot") {
            return;
        }
        let p = &mut self.progress;
        let seen = std::mem::replace(&mut p.last_version, updater::CURRENT.to_string());
        if !p.onboarded {
            // Порожній прогрес — нова людина; `seen` без `onboarded` — кроки минулого разу не завершили.
            let fresh = p.log_offsets.is_empty()
                && p.completed_tasks.is_empty()
                && p.active_tasks.is_empty()
                && p.hideout_levels.is_empty()
                && p.tracker_tokens.is_empty();
            if fresh || !seen.is_empty() {
                p.save();
                self.intro = Intro::Welcome(0);
                return;
            }
            p.onboarded = true;
        } else if seen == updater::CURRENT {
            return;
        }
        let news = changelog::since(&seen, updater::CURRENT);
        if news.is_empty() {
            self.progress.save();
        } else {
            // Версію запишемо, коли вікно закриють: інакше його можна не побачити.
            self.intro = Intro::News(news);
        }
    }

    /// Показати зміни поточної версії (кнопка в налаштуваннях).
    pub(super) fn intro_news(&mut self) {
        self.intro = Intro::News(changelog::since("", updater::CURRENT));
    }

    pub(super) fn intro_ui(&mut self, ctx: &egui::Context) {
        // Вікно «Почати спочатку» відкривають і з кроків: поки воно є, кроки чекають.
        if self.wipe.is_some() || self.backups.notice.is_some() {
            return;
        }
        match std::mem::take(&mut self.intro) {
            Intro::None => {}
            Intro::Welcome(step) => self.welcome(ctx, step),
            Intro::News(list) => {
                let mut close = false;
                let out = window(ctx, "whats_new", |ui| {
                    ui.label(theme::title(tr("Що нового")));
                    ui.add_space(4.0);
                    egui::ScrollArea::vertical().max_height(ctx.content_rect().height() * 0.6).show(ui, |ui| {
                        for r in &list {
                            ui.add_space(6.0);
                            ui.label(theme::subtitle(format!("v{}", r.version)).color(GOLD));
                            for line in r.lines() {
                                ui.horizontal_top(|ui| {
                                    ui.label(RichText::new(theme::I_CHECK).color(GREEN).size(12.0));
                                    ui.add(egui::Label::new(line).wrap());
                                });
                            }
                        }
                    });
                    ui.add_space(12.0);
                    close = ui.add(theme::primary(tr("Зрозуміло"))).clicked();
                });
                if close || out {
                    self.progress.last_version = updater::CURRENT.to_string();
                    self.progress.save();
                } else {
                    self.intro = Intro::News(list);
                }
            }
        }
    }

    fn welcome(&mut self, ctx: &egui::Context, step: usize) {
        let mut next = Some(step);
        window(ctx, "welcome", |ui| {
            ui.horizontal(|ui| {
                ui.label(theme::title(tr("Вітаємо в EFT Помічнику")));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(theme::small(tf!("Крок {} з {}", step + 1, STEPS)));
                });
            });
            ui.add_space(10.0);
            match step {
                0 => self.welcome_mode(ui),
                1 => self.welcome_sync(ui),
                _ => self.welcome_check(ui),
            }
            ui.add_space(16.0);
            ui.horizontal(|ui| {
                if step > 0 && ui.button(tr("Назад")).clicked() {
                    next = Some(step - 1);
                }
                if step + 1 < STEPS {
                    if ui.add(theme::primary(tr("Далі"))).clicked() {
                        next = Some(step + 1);
                    }
                    if ui.button(tr("Пропустити")).clicked() {
                        next = None;
                    }
                    return;
                }
                let n = self.check_count();
                if n > 0 {
                    if ui.add(theme::primary(tf!("Звірити з грою ({})", n))).clicked() {
                        self.tab = Tab::Quests;
                        self.quest_view = QuestView::Check;
                        next = None;
                    }
                    if ui.button(tr("Пізніше")).clicked() {
                        next = None;
                    }
                } else if ui.add(theme::primary(tr("Готово"))).clicked() {
                    next = None;
                }
            });
        });
        match next {
            Some(s) => self.intro = Intro::Welcome(s),
            None => {
                self.progress.onboarded = true;
                self.progress.last_version = updater::CURRENT.to_string();
                self.progress.save();
            }
        }
    }

    fn welcome_mode(&mut self, ui: &mut egui::Ui) {
        ui.label(theme::subtitle(tr("У якому режимі ви граєте?")));
        ui.add_space(4.0);
        let mut mode = self.progress.game_mode.clone();
        let modes = [("regular".to_string(), "PvP"), ("pve".to_string(), "PvE"), ("seasonal".to_string(), tr("Сезон"))];
        theme::segmented(ui, &mut mode, &modes);
        ui.add_space(4.0);
        ui.label(theme::muted(tr("Для кожного режиму окремий прогрес і ціни. Змінити можна будь-коли в меню ліворуч.")));
        if mode != self.progress.game_mode {
            self.progress.game_mode = mode;
            self.data_settings_changed(&ui.ctx().clone());
        }
    }

    fn welcome_sync(&mut self, ui: &mut egui::Ui) {
        ui.label(theme::subtitle(tr("Квести позначаються самі")));
        ui.add_space(4.0);
        let ctx = ui.ctx().clone();
        let mut on = self.progress.log_sync;
        if ui.checkbox(&mut on, tr("Синхронізувати квести з гри")).changed() {
            self.progress.log_sync = on;
            self.progress.save();
            self.start_log_watcher(&ctx);
        }
        ui.label(theme::muted(tr("Програма лише читає логи, які гра записує на диск. Файлів і пам'яті гри вона не змінює.")));
        if !on {
            return;
        }
        ui.add_space(8.0);
        if let Some(e) = &self.log.error {
            ui.label(RichText::new(theme::with_icon(theme::I_WARN, e)).color(RED));
            if ui.button(tr("Вибрати папку гри…")).clicked()
                && let Some(dir) = rfd::FileDialog::new().pick_folder()
            {
                self.progress.game_dir = dir.display().to_string();
                self.progress.save();
                self.start_log_watcher(&ctx);
            }
        } else if let Some(dir) = &self.log.game_dir {
            ui.label(RichText::new(theme::with_icon(theme::I_DONE, &tf!("Гру знайдено: {}", dir))).color(GREEN));
            let mode = &self.progress.game_mode;
            let count = |m: &std::collections::BTreeMap<String, std::collections::BTreeSet<String>>| m.get(mode).map_or(0, |s| s.len());
            let (active, done) = (count(&self.progress.active_tasks), count(&self.progress.completed_tasks));
            ui.label(tf!("Прийнято квестів: {} · виконано: {}", active, done));
            ui.add_space(6.0);
            ui.label(theme::muted(tr("Тут старі квести, а гру ви почали заново? Скиньте їх:")));
            self.wipe_buttons(ui);
        } else {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(theme::muted(tr("Пошук папки гри…")));
            });
        }
    }

    fn welcome_check(&mut self, ui: &mut egui::Ui) {
        ui.label(theme::subtitle(tr("Квести, здані раніше")));
        ui.add_space(4.0);
        if self.tasks.data.is_empty() {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(theme::muted(tr("Завантаження даних…")));
            });
            return;
        }
        if self.check_count() == 0 {
            ui.label(RichText::new(theme::with_icon(theme::I_DONE, tr("Звіряти нічого: усе готово до роботи."))).color(GREEN));
            return;
        }
        ui.label(tr("Гра зберігає логи лише за останній час, тому квести, які ви здали давно, програма вважає ще доступними."));
        ui.label(tr("Звірте список торговців з грою: це займе кілька хвилин. Зробити це можна й пізніше у вкладці «Квести»."));
    }
}
