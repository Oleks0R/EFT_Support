//! Вкладка «Сюжет»: розділи сюжету Tarkov з цілями, прогресом і тим, що вони відкривають.

use eframe::egui::{self, Color32, RichText};

use super::photo_view::PhotoView;
use super::{App, GOLD, GREEN, Msg, Payload, Tab, collect, fmt_count, fmt_rub, theme};
use crate::api::Pos;
use crate::i18n::tr;
use crate::mapview::{self, MapPin};
use crate::store::Cached;
use crate::story::{self, Chapter};
use crate::story_guide;
use crate::story_tr::tr_story;

#[derive(Default)]
pub(super) struct StoryState {
    pub(super) data: Option<Cached<Vec<Chapter>>>,
    loading: bool,
    error: Option<String>,
    pub(super) selected: Option<String>,
    pub(super) open_step: Option<usize>,
}

impl StoryState {
    pub(super) fn from_cache() -> Self {
        let mut data = story::load_cached();
        if let Some(c) = &mut data {
            story_guide::complete(&mut c.data);
        }
        Self { data, ..Default::default() }
    }

    pub(super) fn apply(&mut self, r: Result<Cached<Vec<Chapter>>, String>) {
        self.loading = false;
        match r {
            Ok(mut c) => {
                story_guide::complete(&mut c.data);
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

        // Шапка розділу. У вузькому вікні кнопка йде під назвою, щоб не накривати її.
        let mut toggle = false;
        let mut button = |ui: &mut egui::Ui| {
            let label = if finished { tr("Зняти позначки") } else { tr("Позначити розділ виконаним") };
            let button = if finished {
                egui::Button::new(theme::with_icon(theme::I_CLOSE, label))
            } else {
                theme::primary(theme::with_icon(theme::I_CHECK, label))
            };
            toggle |= ui.add(button).clicked();
        };
        let wide = ui.available_width() > 640.0;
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
            if wide {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Min), &mut button);
            }
        });
        if !wide {
            button(ui);
        }
        if toggle {
            story::set_chapter(c, &mut self.progress, !finished);
            self.progress.save();
        }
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
        let mut action = None;
        for (i, o) in c.objectives.iter().filter(|o| o.main()).enumerate() {
            self.story_objective(ui, Some(i + 1), o, &mut action);
        }
        // Кроки кінцівок: потрібна лише одна з них, тож у загальний поступ не йдуть.
        for (kind, title) in story_guide::routes() {
            let list: Vec<_> = c.objectives.iter().filter(|o| o.kind == kind).collect();
            if list.is_empty() {
                continue;
            }
            ui.add_space(10.0);
            ui.label(theme::subtitle(title));
            ui.add_space(4.0);
            for (i, o) in list.into_iter().enumerate() {
                self.story_objective(ui, Some(i + 1), o, &mut action);
            }
        }
        let opts: Vec<_> = c.objectives.iter().filter(|o| o.optional()).collect();
        if !opts.is_empty() {
            ui.add_space(10.0);
            ui.label(theme::subtitle(tr("Необов'язкові цілі")));
            ui.add_space(4.0);
            for o in opts {
                self.story_objective(ui, None, o, &mut action);
            }
        }
        ui.add_space(10.0);
        ui.label(theme::small(tr("Місця й предмети — за даними Escape from Tarkov Wiki (CC BY-NC-SA) і tarkov.dev. «Приблизно» означає район, а не точне місце.")));
        match action {
            Some(StoryAction::Item(id)) => {
                self.selected_item = Some(id);
                self.tab = Tab::Prices;
            }
            Some(StoryAction::Map { map, pin }) => {
                self.live.view.pin = pin.map(|(pos, label)| MapPin::new(&map, pos, label));
                self.open_live_map(&map);
            }
            Some(StoryAction::Snippet(v)) => self.photo_view = Some(v),
            None => {}
        }
    }

    /// Ціль: номер-позначка, назва, що зробити, де саме й що для цього треба.
    /// Клік по номеру чи назві перемикає позначку; у виконаних лишається тільки назва.
    fn story_objective(&mut self, ui: &mut egui::Ui, number: Option<usize>, o: &story::StoryObjective, action: &mut Option<StoryAction>) {
        let done = self.progress.story_done(&o.id);
        let title = story_guide::own_title(&o.id).unwrap_or_else(|| tr_story(&o.description));
        let hint = story_guide::hint(&o.id).filter(|_| !done);
        let App { images, items, maps, live, progress, story, .. } = self;
        let place_map = |p: &story_guide::Place| maps.data.iter().find(|m| m.normalized_name == p.map);
        // Шматок мапи праворуч — перше місце з відомою точкою.
        let spot = hint.and_then(|h| {
            h.places.iter().find_map(|p| {
                let m = place_map(p)?;
                mapview::meta_for(&live.metas, m)?;
                Some((m, p.point(m)?, p))
            })
        });
        // Службове: `--story-step N` одразу відкриває місце N-го кроку на мапі.
        if number.is_some() && number == story.open_step
            && let Some((m, pos, p)) = spot
        {
            story.open_step = None;
            *action = Some(StoryAction::Map { map: m.id.clone(), pin: Some((pos, p.text.get().to_string())) });
        }
        let mut toggle = false;
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 10.0;
            let (r, circle) = ui.allocate_exact_size(egui::vec2(26.0, 26.0), egui::Sense::click());
            let c = r.center();
            if done {
                ui.painter().circle(c, 11.0, theme::GREEN_BG, egui::Stroke::new(1.5, GREEN));
                ui.painter().text(c, egui::Align2::CENTER_CENTER, theme::I_CHECK, egui::FontId::proportional(12.0), GREEN);
            } else {
                let edge = if circle.hovered() { GOLD } else { theme::MUTED };
                ui.painter().circle_stroke(c, 11.0, egui::Stroke::new(1.3, edge));
                let label = number.map(|n| n.to_string()).unwrap_or_else(|| "+".into());
                ui.painter().text(c, egui::Align2::CENTER_CENTER, label, egui::FontId::new(11.5, theme::semibold()), theme::TEXT);
            }
            toggle |= circle.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(tr("Клік — позначити або зняти")).clicked();

            let wide = spot.is_some() && ui.available_width() > 560.0;
            let width = ui.available_width() - if wide { SPOT.x + 10.0 } else { 0.0 };
            ui.vertical(|ui| {
                ui.set_width(width);
                ui.spacing_mut().item_spacing.y = 4.0;
                ui.add_space(3.0);
                let mut text = RichText::new(title);
                if done {
                    text = text.color(theme::MUTED).strikethrough();
                } else if hint.is_some() {
                    text = text.family(theme::semibold());
                }
                let label = ui.add(egui::Label::new(text).wrap().selectable(false).sense(egui::Sense::click()));
                toggle |= label.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(tr("Клік — позначити або зняти")).clicked();
                if !o.notes.is_empty() && !done {
                    ui.add(egui::Label::new(theme::small(tr_story(&o.notes))).wrap());
                }
                let Some(h) = hint else { return };
                if !h.text.get().is_empty() {
                    ui.add(egui::Label::new(RichText::new(h.text.get()).size(13.0).color(Color32::from_rgb(190, 197, 207))).wrap());
                }
                for p in &h.places {
                    let Some(m) = place_map(p) else { continue };
                    let point = p.point(m);
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        let tip = if point.is_some() { tr("Показати це місце на мапі") } else { tr("Відкрити мапу: точного місця на ній немає") };
                        if ui.button(theme::with_icon(theme::I_MAPS, &m.name)).on_hover_text(tip).clicked() {
                            let label = if p.text.get().is_empty() { title } else { p.text.get() };
                            *action = Some(StoryAction::Map { map: m.id.clone(), pin: point.map(|pos| (pos, label.to_string())) });
                        }
                        if !p.text.get().is_empty() {
                            ui.add(egui::Label::new(p.text.get()).wrap());
                        }
                        if point.is_some() && p.rough() {
                            ui.label(theme::small(tr("(приблизно)")));
                        }
                    });
                }
                for n in &h.items {
                    let Some(item) = items.data.iter().find(|i| i.id == n.id) else { continue };
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        collect::icon(images, ui, item.icon_link.as_deref(), 24.0);
                        ui.label(theme::small(n.need.label()));
                        if ui.link(&item.name).on_hover_text(tr("Ціни й де використовується")).clicked() {
                            *action = Some(StoryAction::Item(item.id.clone()));
                        }
                        if n.count > 1 {
                            ui.label(RichText::new(format!("×{}", fmt_count(n.count as f64))).color(GOLD));
                        }
                        if n.fir {
                            theme::chip(ui, "FIR", GOLD, theme::ACCENT_BG).on_hover_text(tr("знайдене в рейді"));
                        }
                        if n.need == story_guide::Need::Key {
                            if progress.has_key(&item.id) {
                                theme::chip(ui, theme::with_icon(theme::I_DONE, tr("є")), GREEN, theme::GREEN_BG);
                            } else if let Some(p) = item.flea() {
                                ui.label(theme::small(fmt_rub(p)));
                            }
                        }
                    });
                }
            });
            if wide && let Some((m, pos, p)) = spot {
                let v = PhotoView::spot(title, if p.text.get().is_empty() { h_text(hint) } else { p.text.get() }, &m.id, pos);
                if v.thumb_sized(ui, SPOT, images, &maps.data, &live.metas) {
                    *action = Some(StoryAction::Snippet(v));
                }
            }
        });
        ui.add_space(if hint.is_some() { 12.0 } else { 4.0 });
        if toggle {
            self.progress.set_story(&o.id, !done);
            self.progress.save();
        }
    }
}

/// Розмір шматка мапи біля цілі.
const SPOT: egui::Vec2 = egui::vec2(190.0, 108.0);

enum StoryAction {
    Item(String),
    Map { map: String, pin: Option<(Pos, String)> },
    Snippet(PhotoView),
}

fn h_text(h: Option<&'static story_guide::Hint>) -> &'static str {
    h.map_or("", |h| h.text.get())
}
