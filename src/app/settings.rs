//! Вкладка «Налаштування»: мова, режим гри, трей і автозапуск, сповіщення, дані та версія.

use eframe::egui::{self, RichText};

use super::{App, GOLD, GREEN, RED, overlay, session, theme};
use crate::i18n::{self, Lang, tr};
use crate::{market, store, tray};

#[derive(Default)]
pub(super) struct SettingsState {
    /// Результат останньої дії (текст, успіх).
    pub status: Option<(String, bool)>,
    /// Стан автозапуску читаємо з реєстру один раз.
    autostart: Option<bool>,
    /// Масштаб, поки повзунок тягнуть: застосовуємо, коли відпустять.
    zoom: Option<f32>,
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
                    self.settings_zoom(ui, &ctx);
                    ui.add_space(8.0);
                    self.settings_background(ui);
                    ui.add_space(8.0);
                    self.settings_overlay(ui, &ctx);
                    ui.add_space(8.0);
                    self.settings_game(ui, &ctx);
                    ui.add_space(8.0);
                    self.settings_data(ui, &ctx);
                    ui.add_space(8.0);
                    self.settings_backups(ui);
                    ui.add_space(8.0);
                    theme::section(ui, theme::I_INFO, tr("Про програму"), |ui| {
                        self.update_settings(ui);
                        if ui.button(tr("Що нового")).clicked() {
                            self.intro_news();
                        }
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

    fn settings_zoom(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        theme::section(ui, theme::I_SEARCH, tr("Масштаб інтерфейсу"), |ui| {
            let current = self.progress.ui_zoom;
            ui.horizontal(|ui| {
                let mut z = self.settings.zoom.unwrap_or(current);
                let r = ui.add(
                    egui::Slider::new(&mut z, session::ZOOM_MIN..=session::ZOOM_MAX)
                        .step_by(0.05)
                        .custom_formatter(|v, _| format!("{:.0}%", v * 100.0))
                        .custom_parser(|s| s.trim().trim_end_matches('%').parse::<f64>().ok().map(|v| v / 100.0)),
                );
                if r.changed() {
                    self.settings.zoom = Some(z);
                }
                // Під час перетягування масштаб не міняємо: повзунок тікав би з-під миші.
                if !r.is_pointer_button_down_on()
                    && let Some(z) = self.settings.zoom.take()
                {
                    ctx.set_zoom_factor(z);
                }
                if (current - 1.0).abs() > 0.001 && ui.button("100%").clicked() {
                    ctx.set_zoom_factor(1.0);
                }
            });
            ui.label(theme::small(tr("Також Ctrl і + / −, а Ctrl і 0 повертає 100%.")));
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

    fn settings_overlay(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        theme::section(ui, theme::I_PRICES, tr("Вікно цін поверх гри"), |ui| {
            let mut on = self.progress.overlay_enabled;
            if ui.checkbox(&mut on, tr("Відкривати гарячою клавішею (працює й коли програма в треї)")).changed() {
                self.progress.overlay_enabled = on;
                self.progress.save();
                self.overlay_apply_hotkey(ctx);
            }
            ui.add_enabled_ui(on, |ui| {
                ui.horizontal(|ui| {
                    ui.label(theme::small(tr("Гаряча клавіша")));
                    if self.overlay.capturing {
                        theme::chip(ui, tr("Натисніть комбінацію… (Esc — скасувати)"), GOLD, theme::ACCENT_BG);
                        let got = ui.input_mut(|i| {
                            let mut got = None;
                            i.events.retain(|e| match e {
                                egui::Event::Key { key, pressed: true, modifiers, .. } if got.is_none() => {
                                    got = Some((*key, *modifiers));
                                    false
                                }
                                _ => true,
                            });
                            got
                        });
                        match got {
                            Some((egui::Key::Escape, _)) => {
                                self.overlay.capturing = false;
                                self.overlay_apply_hotkey(ctx);
                            }
                            Some((key, m)) => {
                                if let Some(combo) = overlay::combo_from(key, m) {
                                    self.progress.overlay_hotkey = combo;
                                    self.progress.save();
                                    self.overlay.capturing = false;
                                    self.overlay_apply_hotkey(ctx);
                                }
                            }
                            None => {}
                        }
                    } else {
                        theme::chip(ui, &self.progress.overlay_hotkey, theme::TEXT, theme::CARD_HI);
                        if ui.small_button(tr("Змінити")).clicked() {
                            // Поки чекаємо нову комбінацію, стара не повинна відкривати вікно.
                            self.overlay.capturing = true;
                            self.overlay_apply_hotkey(ctx);
                        }
                        if self.progress.overlay_hotkey != overlay::DEFAULT_HOTKEY && ui.small_button(tr("Як було")).clicked() {
                            self.progress.overlay_hotkey = overlay::DEFAULT_HOTKEY.into();
                            self.progress.save();
                            self.overlay_apply_hotkey(ctx);
                        }
                        if ui.small_button(tr("Відкрити зараз")).clicked() {
                            self.overlay_open(ctx, None);
                        }
                    }
                });
                if let Some(e) = &self.overlay.error {
                    ui.label(RichText::new(e).color(RED));
                }
                ui.horizontal(|ui| {
                    ui.label(theme::small(tr("Непрозорість фону")));
                    let mut op = self.progress.overlay_opacity;
                    let r = ui.add(egui::Slider::new(&mut op, 0.5..=1.0).custom_formatter(|v, _| format!("{:.0}%", v * 100.0)));
                    if r.changed() {
                        self.progress.overlay_opacity = op;
                    }
                    if r.drag_stopped() || r.lost_focus() {
                        self.progress.save();
                    }
                });
                let mut blur = self.progress.overlay_hide_on_blur;
                if ui.checkbox(&mut blur, tr("Ховати, коли клацаю в гру чи інше вікно")).changed() {
                    self.progress.overlay_hide_on_blur = blur;
                    self.progress.save();
                }
            });
            ui.label(theme::small(tr("Поверх гри вікно видно, лише якщо в налаштуваннях графіки гри обрано режим «Без рамки» (Borderless). У повноекранному режимі Windows не показує інші вікна над грою. Програма не читає пам’ять гри й нічого в неї не впроваджує.")));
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
            let mut auto = self.progress.auto_raid_screen;
            if ui.add_enabled(on, egui::Checkbox::new(&mut auto, tr("Відкривати екран рейду, коли починається рейд"))).changed() {
                self.progress.auto_raid_screen = auto;
                self.progress.save();
            }
            ui.label(theme::small(tr("Читає лише логи гри на цьому комп’ютері, нічого нікуди не надсилає.")));
            ui.add_space(6.0);
            self.wipe_buttons(ui);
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
            if ui.checkbox(&mut self.progress.site_photos, tr("Показувати фото місць з eft.su (тест)")).changed() {
                self.progress.save();
            }
            ui.add(egui::Label::new(theme::small(tr("Фото завантажуються, коли ви відкриваєте квест, і зберігаються на цьому комп’ютері."))).wrap());
        });
    }
}
