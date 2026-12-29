//! Кроки квесту: що зробити, на якій мапі, що для цього треба, і кнопки «На мапі» та «Фото».
//! Однаковий вигляд в описі квесту й у плані рейду.

use eframe::egui::{self, RichText};

use super::{App, GOLD, GREEN, RED, collect, fmt_count, theme};
use crate::api::{ItemRef, MapInfo, Named, Objective, Task};
use crate::i18n::tr;
use crate::images::ImageCache;
use crate::mapview::{self, MapMeta};
use crate::photos::Index;
use crate::place_notes;
use super::photo_view::PhotoView;

pub(super) struct StepCtx<'a> {
    pub photos: &'a Index,
    pub maps: &'a [MapInfo],
    pub metas: &'a [MapMeta],
    pub has_key: &'a dyn Fn(&str) -> bool,
    pub progress: &'a crate::store::Progress,
}

pub(super) enum StepAction {
    /// Показати ціль квесту на мапі: (id мапи, номер цілі).
    Map(String, usize),
    Photos(PhotoView),
    /// Позначити крок виконаним або зняти позначку: (номер цілі, виконано).
    Done(usize, bool),
    /// Скільки вже зроблено в кроці: (номер цілі, число).
    Count(usize, i64),
    /// Ще раз завантажити фото квесту з eft.su.
    RetrySite,
}

/// Предмет кроку: (предмет, скільки, що з ним зробити, скільки ще варіантів).
fn step_item(o: &Objective) -> Option<(&ItemRef, i64, &'static str, usize)> {
    let first = |what| Some((o.items().next()?, o.count.max(1), what, o.items().count() - 1));
    match o.r#type.as_str() {
        "giveItem" => first("здати"),
        "findItem" => first("знайти"),
        "plantItem" => first("закласти"),
        "mark" => Some((o.marker_item.as_ref()?, 1, "позначити", 0)),
        "useItem" => {
            Some((o.use_any.iter().flatten().next()?, o.count.max(1), "використати", o.use_any.iter().flatten().count() - 1))
        }
        "findQuestItem" => Some((o.quest_item.as_ref()?, o.count.max(1), "знайти", 0)),
        _ => None,
    }
}

/// Чи є сенс показувати фото для цілі: треба кудись прийти чи щось знайти.
pub(super) fn has_place(o: &Objective, maps: &[&Named]) -> bool {
    !matches!(o.r#type.as_str(), "giveItem" | "giveQuestItem" | "shoot" | "skill" | "traderLevel" | "buildWeapon" | "extract" | "findItem")
        || maps.iter().any(|m| !o.points_on(&m.id).is_empty())
}

/// Де саме місце: підказка (будівля, поверх, кімната) або хоча б поверх з координат.
fn place(task: &Task, number: usize, o: &Objective, maps: &[&Named], ctx: &StepCtx) -> Option<String> {
    if let Some(n) = place_notes::note(&task.id, number) {
        return Some(n.into());
    }
    let [m] = maps else { return None };
    floor(o, ctx.maps.iter().find(|i| i.id == m.id)?, ctx.metas).map(Into::into)
}

/// Поверх, якщо всі точки кроку на ньому.
fn floor<'a>(o: &Objective, map: &MapInfo, metas: &'a [MapMeta]) -> Option<&'a str> {
    let meta = mapview::meta_for(metas, map)?;
    let mut floors = o.points_on(&map.id).into_iter().map(|p| meta.floor_of(p));
    let first = floors.next()??;
    let name = meta.layers[first].name.as_str();
    (floors.all(|f| f == Some(first)) && !name.is_empty()).then(|| place_notes::floor_name(&meta.key, name))
}

/// Рядок «де саме» під кроком; клік відкриває сторінку квесту у вікі.
fn place_row(ui: &mut egui::Ui, task: &Task, number: usize, text: &str) {
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        ui.label(RichText::new(theme::I_PIN).size(13.0).color(GOLD));
        let label = egui::Label::new(RichText::new(text).size(13.0).color(GOLD)).wrap();
        let link = task.wiki_link.as_deref().filter(|_| place_notes::note(&task.id, number).is_some());
        let Some(link) = link else {
            ui.add(label);
            return;
        };
        let r = ui.add(label.sense(egui::Sense::click())).on_hover_cursor(egui::CursorIcon::PointingHand);
        if r.on_hover_text(tr("За Escape from Tarkov Wiki (CC BY-NC-SA). Клік — відкрити сторінку квесту.")).clicked() {
            let _ = open::that(link);
        }
    });
}

/// Те саме для екрана рейду: крок на відомій мапі.
pub(super) fn place_on(ui: &mut egui::Ui, task: &Task, o: &Objective, map: &MapInfo, metas: &[MapMeta]) {
    let number = number(task, o);
    let text = place_notes::note(&task.id, number).or_else(|| floor(o, map, metas));
    if let Some(t) = text {
        place_row(ui, task, number, t);
    }
}

/// Номер кроку у квесті: у списку можуть бути не всі кроки.
fn number(task: &Task, o: &Objective) -> usize {
    task.objectives.iter().position(|x| std::ptr::eq(x, o)).unwrap_or(0)
}

/// Кнопки мап і фото під текстом кроку.
fn step_side(
    ui: &mut egui::Ui,
    images: &mut ImageCache,
    task: &Task,
    o: &Objective,
    maps: &[&Named],
    ctx: &StepCtx,
    action: &mut Option<StepAction>,
) {
    let number = number(task, o);
    ui.horizontal_wrapped(|ui| {
        for m in maps {
            let n = o.points_on(&m.id).len();
            // Кілька мап — на кнопці назва кожної.
            let text = if maps.len() > 1 { m.name.as_str() } else { tr("На мапі") };
            let hint = if n > 0 { tf!("точок: {}", n) } else { tr("без точок на мапі").into() };
            if ui.button(theme::with_icon(theme::I_MAPS, text)).on_hover_text(hint).clicked() {
                *action = Some(StepAction::Map(m.id.clone(), number));
            }
        }
    });
    if !has_place(o, maps) {
        return;
    }
    let map = match maps {
        [m] => ctx.maps.iter().find(|i| i.id == m.id),
        _ => None,
    };
    let ids: Vec<&str> = maps.iter().map(|m| m.id.as_str()).collect();
    if let Some(v) = PhotoView::new(task, o, ctx.photos, map, &ids)
        && v.thumb(ui, images, ctx.maps, ctx.metas)
    {
        *action = Some(StepAction::Photos(v));
    }
}

/// Кнопка «крок виконано» або «зняти позначку». `true` — натиснули.
pub(super) fn done_button(ui: &mut egui::Ui, done: bool) -> bool {
    if done {
        theme::icon_button(ui, theme::I_CLOSE, tr("Зняти позначку")).clicked()
    } else {
        theme::icon_button(ui, theme::I_CHECK, tr("Крок виконано: його точки зникнуть з мапи")).clicked()
    }
}

/// Лічильник «Зроблено: − 7 + з 15» під кроком. Повертає нове число.
pub(super) fn count_row(ui: &mut egui::Ui, task: &Task, number: usize, progress: &crate::store::Progress) -> Option<i64> {
    let o = task.objectives.get(number).filter(|o| o.countable())?;
    let have = progress.step_count(task, number);
    // У вузькій панелі екрана рейду — без підпису, інакше ряд розпирає її під мапу.
    let narrow = ui.available_width() < 210.0;
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        if !narrow {
            ui.label(theme::small(tr("Зроблено:")));
        }
        let new = collect::counter(ui, &format!("{}#{number}", task.id), have);
        ui.label(theme::small(tf!("з {}", o.count)));
        new
    })
    .inner
}

/// Текст кроку: виконаний — сірий і закреслений.
pub(super) fn step_text(o: &Objective, done: bool) -> RichText {
    let text = RichText::new(o.text());
    match (done, o.optional) {
        (true, _) => text.color(theme::MUTED).strikethrough(),
        (false, true) => text.color(theme::MUTED),
        (false, false) => text,
    }
}

/// Список кроків. `only` — лише те, що робиться на цій мапі.
pub(super) fn steps(
    ui: &mut egui::Ui,
    images: &mut ImageCache,
    task: &Task,
    only: Option<&str>,
    ctx: &StepCtx,
) -> Option<StepAction> {
    let mut action = None;
    // У зданому квесті позначати кроки вже нема чого.
    let closed = ctx.progress.is_done(&task.id);
    let list = task
        .objectives
        .iter()
        .filter(|o| only.is_none_or(|id| o.on_map(id) || (o.maps.is_empty() && !o.optional)));
    for (i, o) in list.enumerate() {
        if i > 0 {
            ui.add_space(6.0);
        }
        let maps: Vec<&Named> = match only {
            Some(id) => o.maps.iter().filter(|m| m.id == id).collect(),
            None => o.maps.iter().collect(),
        };
        let number = number(task, o);
        let done = ctx.progress.step_done(task, number);
        ui.horizontal_top(|ui| {
            let (rect, _) = ui.allocate_exact_size(egui::vec2(24.0, 24.0), egui::Sense::hover());
            let color = if o.optional { theme::MUTED } else { GOLD };
            let color = if done { GREEN } else { color };
            ui.painter().circle_stroke(rect.center(), 11.0, egui::Stroke::new(1.2, color));
            ui.painter().text(
                rect.center(),
                egui::Align2::CENTER_CENTER,
                if done { theme::I_CHECK.to_string() } else { (i + 1).to_string() },
                egui::FontId::new(12.0, theme::semibold()),
                color,
            );
            // Праворуч — місце для кнопки «крок виконано».
            let width = ui.available_width() - if closed { 0.0 } else { 46.0 };
            ui.vertical(|ui| {
                ui.set_width(width.max(120.0));
                ui.spacing_mut().item_spacing.y = 3.0;
                ui.add(egui::Label::new(step_text(o, done)).wrap());
                // Деталі виконаного кроку вже не потрібні.
                if done {
                    return;
                }
                if !closed && let Some(n) = count_row(ui, task, number, ctx.progress) {
                    action = Some(StepAction::Count(number, n));
                }
                let mut meta: Vec<&str> = Vec::new();
                if only.is_none() {
                    meta.extend(o.maps.iter().map(|m| m.name.as_str()));
                }
                if o.optional {
                    meta.push(tr("необов'язково"));
                }
                if !meta.is_empty() {
                    ui.label(theme::small(meta.join(" · ")));
                }
                if let Some(t) = place(task, number, o, &maps, ctx) {
                    place_row(ui, task, number, &t);
                }
                if let Some((item, count, what, alts)) = step_item(o) {
                    ui.horizontal_wrapped(|ui| {
                        collect::icon(images, ui, item.icon_link.as_deref(), 26.0);
                        ui.label(theme::small(tr(what)));
                        ui.label(&item.name);
                        ui.label(RichText::new(format!("×{}", fmt_count(count as f64))).color(GOLD));
                        if o.found_in_raid {
                            theme::chip(ui, "FIR", GOLD, theme::ACCENT_BG).on_hover_text(tr("знайдене в рейді"));
                        }
                        if alts > 0 {
                            ui.label(theme::small(tf!("або ще {} варіантів", alts)));
                        }
                    });
                }
                for opt in o.key_options() {
                    let owned = opt.iter().any(|k| (ctx.has_key)(&k.id));
                    ui.horizontal_wrapped(|ui| {
                        for (n, k) in opt.iter().enumerate() {
                            if n > 0 {
                                ui.label(theme::small(tr("або")));
                            }
                            collect::icon(images, ui, k.icon_link.as_deref(), 26.0);
                            ui.label(&k.name);
                            if (ctx.has_key)(&k.id) {
                                theme::chip(ui, theme::with_icon(theme::I_DONE, tr("є")), GREEN, theme::GREEN_BG);
                            }
                        }
                        if !owned {
                            theme::chip(ui, theme::with_icon(theme::I_KEY, tr("немає")), RED, theme::RED_BG);
                        }
                    });
                }
                step_side(ui, images, task, o, &maps, ctx, &mut action);
            });
            if !closed && done_button(ui, done) {
                action = Some(StepAction::Done(number, !done));
            }
        });
    }
    action
}

impl App {
    /// Відкрити мапу з виділеними точками квесту.
    pub(super) fn show_task_on_map(&mut self, task: &str, map: &str, objective: usize) {
        self.live.view.highlight_task = Some(task.to_string());
        self.live.view.open_popup = Some(task.to_string());
        self.live.view.open_objective = Some(objective);
        self.open_live_map(map);
    }

    /// Позначка окремого кроку: лише в застосунку, у TarkovTracker не надсилаємо.
    pub(super) fn set_step(&mut self, task: &str, step: usize, on: bool) {
        if let Some(t) = self.tasks.data.iter().find(|t| t.id == task) {
            self.progress.set_step(t, step, on);
            self.progress.save();
        }
    }

    pub(super) fn set_step_count(&mut self, task: &str, step: usize, n: i64) {
        if let Some(t) = self.tasks.data.iter().find(|t| t.id == task) {
            self.progress.set_step_count(t, step, n);
            self.progress.save();
        }
    }

    pub(super) fn step_action(&mut self, task: &str, a: StepAction) {
        match a {
            StepAction::Map(map, objective) => self.show_task_on_map(task, &map, objective),
            StepAction::Photos(v) => self.photo_view = Some(v),
            StepAction::Done(step, on) => self.set_step(task, step, on),
            StepAction::Count(step, n) => self.set_step_count(task, step, n),
            StepAction::RetrySite => self.photos.site.retry(task),
        }
    }
}
