//! Вкладка «Налаштування»: мова, режим гри, трей і автозапуск, сповіщення, дані та версія.

use eframe::egui::{self, RichText};

use super::{App, GREEN, RED, theme};
use crate::i18n::{self, Lang, tr};
use crate::{market, store, tray};

#[derive(Default)]
pub(super) struct SettingsState {
    /// Результат останньої дії (текст, успіх).
    status: Option<(String, bool)>,
    /// Стан автозапуску читаємо з реєстру один раз.
    autostart: Option<bool>,
}

impl App {
    pub(super) fn settings_tab(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(theme::PANEL).inner_margin(egui::Margin::same(16)))
            .show(ui, |ui| {
                egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                    ui.set_max_width(720.0);
                    ui.label(theme::title(theme::with_icon(theme::I_SETTINGS, tr("Налаштування"))));
                    ui.add_space(8.0);
                    self.settings_language(ui, &ctx);
                    ui.add_space(8.0);
                    self.settings_background(ui);
                    ui.add_space(8.0);
                    self.settings_game(ui, &ctx);
                    ui.add_space(8.0);
                    self.settings_data(ui, &ctx);
                    ui.add_space(8.0);
                    theme::section(ui, theme::I_INFO, tr("Про програму"), |ui| {
                        ui.horizontal(|ui| self.version_widget(ui));
                        ui.label(theme::small(tr("Дані: tarkov.dev. Програма не пов’язана з Battlestate Games.")));
                    });
                    if let Some((text, ok)) = &self.settings.status {
                        ui.add_space(8.0);
                        ui.label(RichText::new(text).color(if *ok { GREEN } else { RED }));
                    }
                });
            });
    }

    fn settings_language(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        theme::section(ui, theme::I_GLOBE, tr("Мова"), |ui| {
            ui.label(theme::small(tr("Мова інтерфейсу")));
            let mut ui_lang = i18n::current();
            let opts: Vec<(Lang, &str)> = Lang::ALL.iter().map(|l| (*l, l.native_name())).collect();
            let mut lang = self.progress.lang.clone();
            if theme::segmented(ui, &mut ui_lang, &opts)
                && let Some(code) = self.set_ui_lang(ctx, ui_lang)
            {
                lang = code.to_string();
            }
            ui.add_space(6.0);
            ui.label(theme::small(tr("Назви предметів і квестів")));
            let names = [("en".to_string(), "English"), ("ru".to_string(), "Русский")];
            theme::segmented(ui, &mut lang, &names);
            ui.label(theme::small(tr("Як у вашій грі. Шукати можна обома мовами.")));

            ui.add_space(6.0);
            ui.label(theme::small(tr("Режим гри")));
            let mut mode = self.progress.game_mode.clone();
            let modes = [("regular".to_string(), "PvP"), ("pve".to_string(), "PvE"), ("seasonal".to_string(), tr("Сезон"))];
            theme::segmented(ui, &mut mode, &modes);
            if lang != self.progress.lang || mode != self.progress.game_mode {
                self.progress.lang = lang;
                self.progress.game_mode = mode;
                self.data_settings_changed(ctx);
            }
        });
    }

    fn settings_background(&mut self, ui: &mut egui::Ui) {
        theme::section(ui, theme::I_CLOCK, tr("Робота у фоні"), |ui| {
            let mut autostart = *self.settings.autostart.get_or_insert_with(tray::autostart_enabled);
            if ui.checkbox(&mut autostart, tr("Запускати разом з Windows (згорнутою в трей)")).changed() {
                match tray::set_autostart(autostart) {
                    Ok(()) => self.settings.autostart = Some(autostart),
                    Err(e) => self.settings.status = Some((tf!("Не вдалося змінити автозапуск: {}", e), false)),
                }
            }
            let tray_ok = self.tray.is_some();
            let mut close = self.progress.close_to_tray;
            if ui
                .add_enabled(tray_ok, egui::Checkbox::new(&mut close, tr("Хрестик згортає в трей, а не закриває")))
                .changed()
            {
                self.progress.close_to_tray = close;
                self.progress.save();
            }
            if !tray_ok {
                ui.label(theme::small(tr("Значок у треї недоступний.")));
            }
            let mut toast = self.progress.notify_toast;
            ui.horizontal(|ui| {
                if ui.checkbox(&mut toast, tr("Сповіщення Windows, коли час продавати")).changed() {
                    self.progress.notify_toast = toast;
                    self.progress.save();
                }
                if ui.small_button(tr("Перевірити")).clicked() {
                    self.settings.status = Some(match tray::notify(tr("EFT Помічник"), tr("Сповіщення працюють.")) {
                        Ok(()) => (tr("Сповіщення надіслано.").to_string(), true),
                        Err(e) => (tf!("Сповіщення не вдалося: {}", e), false),
                    });
                }
            });
            ui.add_space(4.0);
            let last = market::last_recorded(crate::api::api_mode(&self.progress.game_mode));
            let when = if last == 0 { tr("ще не записувалась").to_string() } else { market::fmt_time(last, market::utc_offset()) };
            ui.label(theme::small(tf!(
                "Поки програма працює (навіть у треї), ціни записуються кожні 30 хв для історії й сповіщень. Останній запис: {}",
                when
            )));
        });
    }

    fn settings_game(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        theme::section(ui, theme::I_GAME, tr("Гра"), |ui| {
            let mut on = self.progress.log_sync;
            if ui.checkbox(&mut on, tr("Синхронізувати квести з гри")).changed() {
                self.progress.log_sync = on;
                self.progress.save();
                self.start_log_watcher(ctx);
            }
            ui.label(theme::small(tr("Читає лише логи гри на цьому комп’ютері, нічого нікуди не надсилає.")));
        });
    }

    fn settings_data(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        theme::section(ui, theme::I_CLOUD, tr("Дані"), |ui| {
            ui.horizontal(|ui| {
                if ui.button(tr("Відкрити папку даних")).clicked() {
                    let _ = open::that(store::data_dir());
                }
                if ui
                    .button(tr("Очистити кеш"))
                    .on_hover_text(tr("Видалити збережені дані tarkov.dev і завантажити заново. Прогрес, покупки та історія цін залишаться."))
                    .clicked()
                {
                    let mut n = 0;
                    if let Ok(dir) = std::fs::read_dir(store::data_dir()) {
                        for e in dir.flatten() {
                            let name = e.file_name().to_string_lossy().to_string();
                            if name.starts_with("cache_") && name.ends_with(".json") && std::fs::remove_file(e.path()).is_ok() {
                                n += 1;
                            }
                        }
                    }
                    self.settings.status = Some((tf!("Видалено файлів кешу: {}. Завантажуємо заново…", n), true));
                    self.refresh(ctx);
                }
            });
        });
    }
}
