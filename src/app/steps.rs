//! Кроки квесту: що зробити, на якій мапі, що для цього треба, і кнопки «На мапі» та «Фото».
//! Однаковий вигляд в описі квесту й у плані рейду.

use eframe::egui::{self, RichText};

use super::{App, GOLD, GREEN, RED, collect, fmt_count, theme};
use crate::api::{ItemRef, MapInfo, Named, Objective, Task};
use crate::i18n::tr;
use crate::images::ImageCache;
use crate::mapview::MapMeta;
use crate::photos::Index;
use super::photo_view::PhotoView;

/// Місце для кнопки мапи й фото праворуч від кроку.
const BUTTONS_W: f32 = 230.0;

pub(super) struct StepCtx<'a> {
    pub photos: &'a Index,
    pub maps: &'a [MapInfo],
    pub metas: &'a [MapMeta],
    pub has_key: &'a dyn Fn(&str) -> bool,
}

pub(super) enum StepAction {
    /// Показати ціль квесту на мапі: (id мапи, номер цілі).
    Map(String, usize),
    Photos(PhotoView),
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

fn step_side(
    ui: &mut egui::Ui,
    images: &mut ImageCache,
    task: &Task,
    o: &Objective,
    maps: &[&Named],
    ctx: &StepCtx,
    action: &mut Option<StepAction>,
) {
    let number = task.objectives.iter().position(|x| std::ptr::eq(x, o)).unwrap_or(0);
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
    if let Some(v) = PhotoView::new(task, o, ctx.photos.find(task, map, &o.description), &ids)
        && v.thumb(ui, images, ctx.maps, ctx.metas)
    {
        *action = Some(StepAction::Photos(v));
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
        let wide = ui.available_width() > 560.0 && maps.len() < 2;
        ui.horizontal_top(|ui| {
            let (rect, _) = ui.allocate_exact_size(egui::vec2(24.0, 24.0), egui::Sense::hover());
            let color = if o.optional { theme::MUTED } else { GOLD };
            ui.painter().circle_stroke(rect.center(), 11.0, egui::Stroke::new(1.2, color));
            ui.painter().text(
                rect.center(),
                egui::Align2::CENTER_CENTER,
                (i + 1).to_string(),
                egui::FontId::new(12.0, theme::semibold()),
                color,
            );
            let width = ui.available_width() - if wide { BUTTONS_W } else { 0.0 };
            ui.vertical(|ui| {
                ui.set_width(width.max(120.0));
                ui.spacing_mut().item_spacing.y = 3.0;
                let text = RichText::new(&o.description);
                ui.add(egui::Label::new(if o.optional { text.color(theme::MUTED) } else { text }).wrap());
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
                if !wide {
                    step_side(ui, images, task, o, &maps, ctx, &mut action);
                }
            });
            if wide {
                ui.vertical(|ui| step_side(ui, images, task, o, &maps, ctx, &mut action));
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

    pub(super) fn step_action(&mut self, task: &str, a: StepAction) {
        match a {
            StepAction::Map(map, objective) => self.show_task_on_map(task, &map, objective),
            StepAction::Photos(v) => self.photo_view = Some(v),
        }
    }
}
