//! Оновлення програми: кнопка «Оновити» і перевірка нової версії.

use super::{App, GOLD, GREEN, Msg, Payload, RED, theme};
use crate::i18n::tr;
use crate::updater::{self, Update};
use eframe::egui::{self, RichText};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

pub enum UpdateMsg {
    Checked { manual: bool, result: Result<Option<Update>, String> },
    Installed(Result<PathBuf, String>),
}

#[derive(Default)]
pub struct UpdateState {
    checking: bool,
    available: Option<Update>,
    /// Що показати поряд з версією після ручної перевірки або помилки.
    status: Option<(String, bool)>,
    /// Скільки байтів уже завантажено.
    installing: Option<Arc<AtomicU64>>,
}

impl App {
    pub(crate) fn update_check(&mut self, ctx: &egui::Context, manual: bool) {
        if self.upd.checking || updater::repo().is_none() {
            return;
        }
        self.upd.checking = true;
        self.upd.status = None;
        let (tx, ctx) = (self.tx.clone(), ctx.clone());
        std::thread::spawn(move || {
            let result = updater::check();
            let _ = tx.send(Msg {
                tag: String::new(),
                payload: Payload::Update(UpdateMsg::Checked { manual, result }),
            });
            ctx.request_repaint();
        });
    }

    fn update_install(&mut self, ctx: &egui::Context, u: Update) {
        let done = Arc::new(AtomicU64::new(0));
        self.upd.installing = Some(done.clone());
        self.upd.status = None;
        let (tx, ctx) = (self.tx.clone(), ctx.clone());
        std::thread::spawn(move || {
            let result = updater::install(&u, &done);
            let _ = tx.send(Msg {
                tag: String::new(),
                payload: Payload::Update(UpdateMsg::Installed(result)),
            });
            ctx.request_repaint();
        });
    }

    pub(crate) fn update_apply(&mut self, ctx: &egui::Context, msg: UpdateMsg) {
        match msg {
            UpdateMsg::Checked { manual, result } => {
                self.upd.checking = false;
                match result {
                    Ok(Some(u)) => {
                        self.upd.available = Some(u);
                        self.upd.status = None;
                    }
                    Ok(None) => {
                        self.upd.available = None;
                        if manual {
                            self.upd.status = Some((theme::with_icon(theme::I_DONE, tr("Це остання версія")), false));
                        }
                    }
                    // Тиха перевірка під час запуску не лякає помилками без мережі.
                    Err(e) if manual => self.upd.status = Some((e, true)),
                    Err(_) => {}
                }
            }
            UpdateMsg::Installed(Ok(exe)) => {
                self.progress.save();
                match std::process::Command::new(&exe).spawn() {
                    Ok(_) => crate::tray::quit(&ctx),
                    Err(e) => {
                        self.upd.installing = None;
                        self.upd.available = None;
                        self.upd.status = Some((
                            tf!("Оновлено, але не вдалося перезапустити ({}) — запустіть програму вручну.", e),
                            true,
                        ));
                    }
                }
            }
            UpdateMsg::Installed(Err(e)) => {
                self.upd.installing = None;
                self.upd.status = Some((e, true));
            }
        }
    }

    /// Кнопка «Оновити до vX» або хід завантаження (верхня панель, справа наліво).
    pub(crate) fn update_button(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        if let Some(done) = &self.upd.installing {
            let mb = |b: u64| b as f64 / 1_048_576.0;
            let got = done.load(Ordering::Relaxed);
            let total = self.upd.available.as_ref().map_or(0, |u| u.size);
            let text = if total > 0 {
                tf!("Оновлення… {} / {} МБ", format!("{:.1}", mb(got)), format!("{:.1}", mb(total)))
            } else {
                tf!("Оновлення… {} МБ", format!("{:.1}", mb(got)))
            };
            ui.label(theme::small(text));
            ui.spinner();
            ctx.request_repaint_after(std::time::Duration::from_millis(200));
            return;
        }
        let Some(u) = self.upd.available.clone() else { return };
        let mut hover = tf!("Зараз у вас v{}. Програма завантажить нову версію й перезапуститься.", updater::CURRENT);
        if !u.notes.is_empty() {
            hover.push_str(&format!("\n\n{}\n", tr("Що нового:")));
            hover.push_str(&u.notes);
        }
        let resp = ui
            .add(theme::primary(theme::with_icon(theme::I_DOWNLOAD, &tf!("Оновити до {}", u.version))))
            .on_hover_text(hover);
        if resp.clicked() {
            self.update_install(&ctx, u);
        }
        resp.context_menu(|ui| {
            if ui.button(tr("Відкрити сторінку релізу")).clicked() {
                let _ = open::that(&self.upd.available.as_ref().map(|u| u.page.clone()).unwrap_or_default());
                ui.close();
            }
        });
    }

    fn check_hint() -> String {
        match updater::repo() {
            Some(repo) => tf!("Натисніть, щоб перевірити оновлення ({})", repo),
            None => tr("Ця збірка не прив'язана до GitHub — оновлення вимкнені.").to_string(),
        }
    }

    /// Хід і результат перевірки: крутилка, «є нова версія» або помилка.
    fn check_result(&self, ui: &mut egui::Ui) {
        if self.upd.checking {
            ui.add(egui::Spinner::new().size(12.0));
        } else if let Some((text, err)) = &self.upd.status {
            ui.label(RichText::new(text).size(12.5).color(if *err { RED } else { GREEN }));
        } else if let Some(u) = &self.upd.available {
            ui.label(RichText::new(tf!("Доступна {}", u.version)).size(12.5).color(GOLD));
        }
    }

    /// Рядок стану, справа наліво: версія, значок перевірки, результат.
    pub(crate) fn version_widget(&mut self, ui: &mut egui::Ui) {
        ui.label(theme::small(format!("v{}", updater::CURRENT)));
        let icon = egui::Button::new(RichText::new(theme::I_REFRESH).size(12.0).color(theme::MUTED)).frame(false);
        let ready = updater::repo().is_some() && !self.upd.checking && self.upd.installing.is_none();
        let hint = Self::check_hint();
        if ui.add_enabled(ready, icon).on_hover_text(&hint).on_disabled_hover_text(&hint).clicked() {
            self.update_check(&ui.ctx().clone(), true);
        }
        self.check_result(ui);
    }

    /// «Налаштування» → «Про програму»: версія, перевірка й саме оновлення.
    pub(crate) fn update_settings(&mut self, ui: &mut egui::Ui) {
        ui.label(tf!("Версія {}", updater::CURRENT));
        ui.horizontal(|ui| {
            let ready = updater::repo().is_some() && !self.upd.checking && self.upd.installing.is_none();
            let text = theme::with_icon(theme::I_REFRESH, tr("Перевірити оновлення"));
            let hint = Self::check_hint();
            if ui.add_enabled(ready, egui::Button::new(text)).on_disabled_hover_text(&hint).clicked() {
                self.update_check(&ui.ctx().clone(), true);
            }
            self.update_button(ui);
            if self.upd.available.is_none() || self.upd.checking || self.upd.status.is_some() {
                self.check_result(ui);
            }
        });
    }
}