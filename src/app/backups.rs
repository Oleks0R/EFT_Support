//! Відновлення прогресу з резервної копії та вікно, якщо файл прогресу був пошкоджений.

use eframe::egui::{self, RichText};

use super::{App, GOLD, GREEN, intro, theme};
use crate::backup::{self, Notice};
use crate::i18n::tr;
use crate::store::Progress;

#[derive(Default)]
pub(super) struct BackupState {
    pub notice: Option<Notice>,
    /// Вибрана копія: чекаємо підтвердження.
    chosen: Option<(String, Box<Progress>)>,
}

/// (виконано, прийнято) у режимі `mode`.
fn totals(p: &Progress, mode: &str) -> (usize, usize) {
    (p.completed_tasks.get(mode).map_or(0, |s| s.len()), p.active_tasks.get(mode).map_or(0, |s| s.len()))
}

impl App {
    pub(super) fn backup_ui(&mut self, ctx: &egui::Context) {
        if let Some(n) = &self.backups.notice {
            let mut close = false;
            let out = intro::window(ctx, "backup_notice", |ui| {
                ui.label(theme::title(tr("Файл прогресу пошкоджено")));
                ui.add_space(6.0);
                let text = match &n.from {
                    Some(name) => tf!("Прогрес відновлено з резервної копії за {}. Квести, зроблені після неї, програма дочитає з логів гри; решту позначок перевірте.", backup::label(name)),
                    None => tr("Резервних копій ще немає, тому прогрес почато з нуля.").to_string(),
                };
                ui.add(egui::Label::new(text).wrap());
                ui.add_space(4.0);
                ui.add(egui::Label::new(theme::small(tr("Пошкоджений файл не видалено: він у папці backups."))).wrap());
                ui.add_space(12.0);
                ui.horizontal(|ui| {
                    close = ui.add(theme::primary(tr("Зрозуміло"))).clicked();
                    if ui.button(tr("Відкрити папку копій")).clicked() {
                        let _ = open::that(backup::dir());
                    }
                });
            });
            if close || out {
                self.backups.notice = None;
            }
            return;
        }
        let Some((name, old)) = self.backups.chosen.take() else { return };
        let mode = self.progress.game_mode.clone();
        let (mut yes, mut no) = (false, false);
        let out = intro::window(ctx, "backup_restore", |ui| {
            ui.label(theme::title(tf!("Відновити прогрес за {}?", backup::label(&name))));
            ui.add_space(6.0);
            let (now, then) = (totals(&self.progress, &mode), totals(&old, &mode));
            ui.label(tf!("Зараз — виконано квестів: {} · прийнято: {}", now.0, now.1));
            ui.label(RichText::new(tf!("У копії — виконано квестів: {} · прийнято: {}", then.0, then.1)).color(GREEN));
            ui.add_space(4.0);
            ui.add(egui::Label::new(theme::muted(tr("Повернуться квести, схованка, предмети, ключі, рівні й покупки всіх режимів. Налаштування залишаться. Квести, зроблені після копії, програма дочитає з логів гри."))).wrap());
            ui.add(egui::Label::new(theme::muted(tr("Теперішній прогрес теж збережеться як копія, тож усе можна повернути."))).wrap());
            ui.add_space(14.0);
            ui.horizontal(|ui| {
                yes = ui.add(theme::primary(tr("Відновити"))).clicked();
                no = ui.button(tr("Закрити")).clicked();
            });
        });
        if yes {
            self.backup_restore(ctx, &name, &old);
        } else if !no && !out {
            self.backups.chosen = Some((name, old));
        }
    }

    fn backup_restore(&mut self, ctx: &egui::Context, name: &str, old: &Progress) {
        self.progress.save();
        if !backup::before() {
            self.settings.status = Some((tr("Не вдалося зберегти теперішній прогрес, тому нічого не змінено.").into(), false));
            return;
        }
        for mode in ["regular", "pve", "seasonal"] {
            self.progress.copy_mode(old, mode);
        }
        // Звідти ж дочитуємо логи: квести, зроблені після копії, повернуться самі.
        self.progress.log_offsets = old.log_offsets.clone();
        self.progress.save();
        self.wipe_undo = None;
        self.implied_sig = Default::default();
        self.start_log_watcher(ctx);
        self.settings.status = Some((tf!("Прогрес відновлено з копії за {}.", backup::label(name)), true));
    }

    pub(super) fn settings_backups(&mut self, ui: &mut egui::Ui) {
        theme::section(ui, theme::I_CLOCK, tr("Резервні копії прогресу"), |ui| {
            let dir = backup::dir();
            let list = backup::list(&dir);
            ui.add(egui::Label::new(theme::small(tr("Програма щодня зберігає копію прогресу на цьому комп’ютері й тримає останні 14. Якщо файл прогресу пошкодиться, вона відновить його сама."))).wrap());
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                if list.is_empty() {
                    ui.label(theme::muted(tr("Копій ще немає.")));
                } else {
                    let mut pick = None;
                    egui::ComboBox::from_id_salt("backup_pick").width(240.0).selected_text(tr("Відновити з копії…")).show_ui(ui, |ui| {
                        for n in &list {
                            let day = backup::label(n);
                            let text = if backup::is_before(n) { tf!("{} — перед скиданням чи відновленням", day) } else { day };
                            if ui.selectable_label(false, text).clicked() {
                                pick = Some(n.clone());
                            }
                        }
                    });
                    if let Some(n) = pick {
                        match backup::read(&dir, &n) {
                            Some(p) => self.backups.chosen = Some((n, Box::new(p))),
                            None => self.settings.status = Some((tr("Ця копія не читається. Виберіть іншу.").into(), false)),
                        }
                    }
                    ui.label(RichText::new(tf!("копій: {}", list.len())).color(GOLD).size(12.0));
                }
                if ui.button(tr("Відкрити папку копій")).clicked() {
                    let _ = std::fs::create_dir_all(&dir);
                    let _ = open::that(&dir);
                }
            });
        });
    }

    /// Для знімків: `--restore-first` одразу відкриває підтвердження для найновішої копії.
    pub(super) fn backup_args(&mut self) {
        if std::env::args().any(|a| a == "--restore-first") {
            let dir = backup::dir();
            self.backups.chosen = backup::list(&dir).into_iter().find_map(|n| Some((n.clone(), Box::new(backup::read(&dir, &n)?))));
        }
    }
}