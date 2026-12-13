//! Вкладка «Сюжет»: розділи сюжету Tarkov з цілями, прогресом і тим, що вони відкривають.

use eframe::egui::{self, Color32, RichText};

use super::{App, GOLD, GREEN, Msg, Payload, theme};
use crate::i18n::tr;
use crate::store::Cached;
use crate::story::{self, Chapter};
use crate::story_tr::tr_story;

#[derive(Default)]
pub(super) struct StoryState {
    pub(super) data: Option<Cached<Vec<Chapter>>>,
    loading: bool,
    error: Option<String>,
    pub(super) selected: Option<String>,
}

impl StoryState {
    pub(super) fn from_cache() -> Self {
        Self { data: story::load_cached(), ..Default::default() }
    }

    pub(super) fn apply(&mut self, r: Result<Cached<Vec<Chapter>>, String>) {
        self.loading = false;
        match r {
            Ok(c) => {
                self.data = Some(c);
                self.error = None;
            }
            Err(e) => self.error = Some(e),
        }
    }
}

impl App {
    /// Завантажити розділи, якщо кеш застарів (`force` — завжди).
    pub(super) fn story_refresh(&mut self, ctx: &egui::Context, force: bool) {
        if self.story.loading || !(force || story::stale(&self.story.data)) {
            return;
        }
        self.story.loading = true;
        let (tx, ctx) = (self.tx.clone(), ctx.clone());
        std::thread::spawn(move || {
            let _ = tx.send(Msg { tag: String::new(), payload: Payload::Story(story::fetch()) });
            ctx.request_repaint();
        });
    }

    /// Назва мапи чи торговця мовою даних (у джерелі — англійською).
    fn unlock_name(&self, r: &story::Ref) -> String {
        self.maps
            .data
            .iter()
            .find(|m| m.id == r.id)
            .map(|m| m.name.clone())
            .or_else(|| self.traders.data.iter().find(|t| t.id == r.id).map(|t| t.name.clone()))
            .unwrap_or_else(|| r.name.clone())
    }

    pub(super) fn story_tab(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        self.story_refresh(&ctx, false);
        let chapters: Vec<Chapter> = self.story.data.as_ref().map(|c| c.data.clone()).unwrap_or_default();
        if chapters.is_empty() {
            egui::CentralPanel::default().frame(egui::Frame::new().fill(theme::PANEL)).show(ui, |ui| {
                if self.story.loading {
                    super::empty_state(ui, true, tr("сюжету"));
                } else {
                    theme::empty(
                        ui,
                        theme::I_BOOK,
                        tr("Не вдалося завантажити сюжет"),
                        &self.story.error.clone().unwrap_or_default(),
                    );
                    ui.vertical_centered(|ui| {
                        if ui.button(tr("Спробувати ще")).clicked() {
                            self.story_refresh(&ctx, true);
                        }
                    });
                }
            });
            return;
        }
        if self.story.selected.as_ref().is_none_or(|s| !chapters.iter().any(|c| &c.id == s)) {
            // Спершу — перший незавершений відкритий розділ.
            self.story.selected = chapters
                .iter()
                .find(|c| !story::chapter_done(c, &self.progress) && !story::locked(c, &chapters, &self.progress))
                .or(chapters.first())
                .map(|c| c.id.clone());
        }

        let mut pick = None;
        egui::Panel::left("story_chapters")
            .resizable(false)
            .exact_size(250.0)
            .frame(egui::Frame::new().fill(theme::BG).inner_margin(egui::Margin::same(12)))
            .show(ui, |ui| {
                let done = chapters.iter().filter(|c| story::chapter_done(c, &self.progress)).count();
                ui.label(theme::title(theme::with_icon(theme::I_BOOK, tr("Сюжет"))));
                ui.label(theme::small(tf!("Розділів завершено: {} з {}", done, chapters.len())));
                ui.add(egui::ProgressBar::new(done as f32 / chapters.len().max(1) as f32).desired_height(6.0).fill(GOLD));
                ui.add_space(8.0);
                egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 3.0;
                    for c in &chapters {
                        let sel = self.story.selected.as_deref() == Some(c.id.as_str());
                        let (d, t) = story::main_progress(c, &self.progress);
                        let finished = story::chapter_done(c, &self.progress);
                        let locked = story::locked(c, &chapters, &self.progress);
                        let resp = theme::row(ui, sel, 50.0, |ui| {
                            let (col, glyph) = if finished {
                                (GREEN, theme::I_CHECK.to_string())
                            } else if locked {
                                (theme::MUTED, theme::I_LOCK.to_string())
                            } else {
                                (GOLD, c.order.to_string())
                            };
                            let (r, _) = ui.allocate_exact_size(egui::vec2(28.0, 28.0), egui::Sense::hover());
                            ui.painter().circle_stroke(r.center(), 12.5, egui::Stroke::new(1.5, col));
                            ui.painter().text(r.center(), egui::Align2::CENTER_CENTER, glyph, egui::FontId::new(13.0, theme::semibold()), col);
                            ui.vertical(|ui| {
                                ui.spacing_mut().item_spacing.y = 2.0;
                                let name = RichText::new(tr_story(&c.name)).family(theme::semibold());
                                ui.add(egui::Label::new(if locked { name.color(theme::MUTED) } else { name }).truncate());
                                ui.add(egui::ProgressBar::new(d as f32 / t.max(1) as f32).desired_height(4.0).desired_width(150.0).fill(if finished { GREEN } else { GOLD }));
                                ui.label(theme::small(format!("{d}/{t}")));
                            });
                        });
                        if resp.clicked() {
                            pick = Some(c.id.clone());
                        }
                    }
                    ui.add_space(8.0);
                    ui.label(theme::small(tr("Дані спільноти tarkov-data-overlay (як у TarkovTracker). Нові тексти, яких ще немає в перекладі, показуються англійською.")));
                });
            });
        if pick.is_some() {
            self.story.selected = pick;
        }

        let chapter = self.story.selected.as_ref().and_then(|s| chapters.iter().find(|c| &c.id == s)).cloned();
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(theme::PANEL).inner_margin(egui::Margin::same(16)))
            .show(ui, |ui| {
                if let Some(c) = chapter {
                    egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| self.chapter_view(ui, &c, &chapters));
                }
            });
    }

    fn chapter_view(&mut self, ui: &mut egui::Ui, c: &Chapter, all: &[Chapter]) {
        let finished = story::chapter_done(c, &self.progress);
        let locked = story::locked(c, all, &self.progress);

        // Шапка розділу.
        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                ui.label(RichText::new(tf!("РОЗДІЛ {}", c.order)).size(11.0).color(theme::MUTED).family(theme::semibold()));
                ui.horizontal(|ui| {
                    ui.label(theme::title(tr_story(&c.name)).size(22.0));
                    if let Some(w) = &c.wiki_link
                        && theme::icon_button(ui, theme::I_LINK, tr("Відкрити у Wiki")).clicked()
                    {
                        let _ = open::that(w);
                    }
                });
                ui.horizontal_wrapped(|ui| {
                    if finished {
                        theme::chip(ui, theme::with_icon(theme::I_DONE, tr("Завершено")), GREEN, theme::GREEN_BG);
                    } else if locked {
                        theme::chip(ui, theme::with_icon(theme::I_LOCK, tr("Ще закрито")), theme::MUTED, theme::CARD_HI);
                    }
                    if c.auto_start {
                        theme::chip(ui, tr("Автозапуск"), theme::BLUE, theme::BLUE_BG);
                    }
                    for r in &c.chapter_requirements {
                        theme::chip(ui, tf!("Після: {}", tr_story(&r.name)), theme::TEXT, theme::CARD_HI);
                    }
                });
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Min), |ui| {
                let label = if finished { tr("Зняти позначки") } else { tr("Позначити розділ виконаним") };
                let button = if finished {
                    egui::Button::new(theme::with_icon(theme::I_CLOSE, label))
                } else {
                    theme::primary(theme::with_icon(theme::I_CHECK, label))
                };
                if ui.add(button).clicked() {
                    story::set_chapter(c, &mut self.progress, !finished);
                    self.progress.save();
                }
            });
        });
        ui.add_space(6.0);

        // Що відкриває розділ.
        if !c.trader_unlocks.is_empty() || !c.map_unlocks.is_empty() || !c.rewards.is_empty() {
            ui.horizontal_wrapped(|ui| {
                ui.label(theme::small(tr("Відкриває:")));
                for t in &c.trader_unlocks {
                    theme::chip(ui, theme::with_icon(theme::I_SQUAD, &self.unlock_name(t)), GOLD, theme::ACCENT_BG);
                }
                for m in &c.map_unlocks {
                    theme::chip(ui, theme::with_icon(theme::I_MAPS, &self.unlock_name(m)), GOLD, theme::ACCENT_BG);
                }
            });
            if !c.rewards.is_empty() {
                ui.label(RichText::new(theme::with_icon(theme::I_TROPHY, tr_story(&c.rewards))).color(GREEN).size(12.5));
            }
            ui.add_space(4.0);
        }
        if !c.description.is_empty() || !c.notes.is_empty() {
            theme::card(ui, |ui| {
                ui.set_width(ui.available_width());
                if !c.description.is_empty() {
                    ui.add(egui::Label::new(tr_story(&c.description)).wrap());
                }
                if !c.notes.is_empty() {
                    ui.label(RichText::new(theme::with_icon(theme::I_INFO, tr_story(&c.notes))).color(theme::MUTED).size(12.5));
                }
            });
            ui.add_space(6.0);
        }

        let (d, t) = story::main_progress(c, &self.progress);
        ui.horizontal(|ui| {
            ui.label(theme::subtitle(tr("Основні цілі")));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(RichText::new(format!("{d}/{t}")).family(theme::semibold()));
            });
        });
        ui.add(egui::ProgressBar::new(d as f32 / t.max(1) as f32).desired_height(5.0).fill(if d == t { GREEN } else { GOLD }));
        ui.add_space(6.0);
        let mains: Vec<_> = c.objectives.iter().filter(|o| !o.optional()).collect();
        for (i, o) in mains.iter().enumerate() {
            self.story_objective(ui, Some(i + 1), o);
        }
        let opts: Vec<_> = c.objectives.iter().filter(|o| o.optional()).collect();
        if !opts.is_empty() {
            ui.add_space(10.0);
            ui.label(theme::subtitle(tr("Необов'язкові цілі")));
            ui.add_space(4.0);
            for o in opts {
                self.story_objective(ui, None, o);
            }
        }
    }

    /// Рядок цілі: номер, позначка, опис і підказка. Клік по рядку перемикає позначку.
    fn story_objective(&mut self, ui: &mut egui::Ui, number: Option<usize>, o: &story::StoryObjective) {
        let done = self.progress.story_done(&o.id);
        let (desc, notes) = (tr_story(&o.description), tr_story(&o.notes));
        // Висота під перенесений текст (переклади бувають довшими за оригінал).
        let text_w = ui.available_width() - 70.0;
        let measure = |t: RichText| {
            egui::WidgetText::from(t)
                .into_galley(ui, Some(egui::TextWrapMode::Wrap), text_w, egui::TextStyle::Body)
                .size()
                .y
        };
        let mut height = measure(RichText::new(desc)) + 16.0;
        if !notes.is_empty() {
            height += measure(RichText::new(notes).size(12.0)) + 1.0;
        }
        let height = height.max(34.0);
        let resp = theme::row(ui, false, height, |ui| {
            let (r, _) = ui.allocate_exact_size(egui::vec2(26.0, 26.0), egui::Sense::hover());
            let c = r.center();
            if done {
                ui.painter().circle(c, 11.0, theme::GREEN_BG, egui::Stroke::new(1.5, GREEN));
                ui.painter().text(c, egui::Align2::CENTER_CENTER, theme::I_CHECK, egui::FontId::proportional(12.0), GREEN);
            } else {
                ui.painter().circle_stroke(c, 11.0, egui::Stroke::new(1.3, theme::MUTED));
                let label = number.map(|n| n.to_string()).unwrap_or_else(|| "+".into());
                ui.painter().text(c, egui::Align2::CENTER_CENTER, label, egui::FontId::new(11.5, theme::semibold()), theme::TEXT);
            }
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 1.0;
                let mut text = RichText::new(desc);
                if done {
                    text = text.color(theme::MUTED).strikethrough();
                }
                ui.add(egui::Label::new(text).wrap());
                if !notes.is_empty() {
                    ui.add(egui::Label::new(RichText::new(notes).size(12.0).color(Color32::from_rgb(150, 160, 175))).wrap());
                }
            });
        });
        if resp.on_hover_text(tr("Клік — позначити або зняти")).clicked() {
            self.progress.set_story(&o.id, !done);
            self.progress.save();
        }
    }
}
