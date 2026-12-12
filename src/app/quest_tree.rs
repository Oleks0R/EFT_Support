//! Дерево квестів: ланцюжки «попередній → наступний» з кольором за станом.

use eframe::egui::{
    self, Align2, Color32, FontId, Pos2, Rect, RichText, Sense, Stroke, StrokeKind, Vec2,
    epaint::CubicBezierShape,
    text::{LayoutJob, TextFormat, TextWrapping},
};

use super::{App, GOLD, GREEN, QuestAction, State, quests, state_look, theme};
use crate::api::Task;
use crate::i18n::tr;

const NODE_W: f32 = 220.0;
const NODE_H: f32 = 46.0;
const COL_W: f32 = 290.0;
const ROW_H: f32 = 60.0;

pub(super) struct TreeState {
    /// Видима ділянка дерева (змінюється під час руху й масштабування).
    rect: Rect,
    /// Що зараз показано; коли змінюється — вид скидається.
    key: String,
    /// Показати все дерево цілком на наступному кадрі.
    fit: bool,
    /// Квест, на якому центрувати вид.
    pub focus: Option<String>,
}

impl Default for TreeState {
    fn default() -> Self {
        Self { rect: Rect::ZERO, key: String::new(), fit: false, focus: None }
    }
}

impl App {
    pub(super) fn quest_tree(&mut self, ui: &mut egui::Ui) -> Option<QuestAction> {
        if self.tasks.data.is_empty() {
            super::empty_state(ui, self.tasks.loading, tr("квестів"));
            return None;
        }

        // Квест, який треба показати, може бути в іншого торговця — тоді перемикаємо фільтр.
        if let Some(id) = &self.tree.focus
            && let Some(t) = self.tasks.data.iter().find(|t| &t.id == id)
            && !self.task_trader.is_empty()
            && t.trader.name != self.task_trader
        {
            self.task_trader = t.trader.name.clone();
        }

        let tasks: Vec<&Task> = self
            .tasks
            .data
            .iter()
            .filter(|t| self.task_trader.is_empty() || t.trader.name == self.task_trader)
            .filter(|t| !self.kappa_only || t.kappa_required)
            .filter(|t| crate::quests::for_faction(t, &self.progress))
            .collect();

        let mut action = None;
        ui.horizontal_wrapped(|ui| {
            for st in [State::Available, State::Active, State::Done, State::Locked] {
                let (ic, col, label) = state_look(st);
                ui.label(RichText::new(theme::with_icon(ic, label)).color(col).size(12.5));
                ui.add_space(4.0);
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if theme::icon_button(ui, theme::I_FIT, tr("Показати все дерево")).clicked() {
                    self.tree.fit = true;
                }
                ui.label(theme::small(tf!("Квестів: {}", tasks.len())));
            });
        });
        ui.label(theme::small(tr(
            "Перетягування або коліщатко — рух, Ctrl + коліщатко — масштаб. Клік виділяє ланцюжок, подвійний клік відкриває опис. Фільтри торговця й Kappa зі списку діють і тут.",
        )));
        ui.add_space(4.0);

        if tasks.is_empty() {
            ui.label(theme::muted(tr("нічого")));
            return None;
        }

        let lay = quests::layout(&tasks);
        let rects: Vec<Rect> = lay
            .pos
            .iter()
            .map(|&(c, r)| Rect::from_min_size(Pos2::new(c as f32 * COL_W, r as f32 * ROW_H), Vec2::new(NODE_W, NODE_H)))
            .collect();
        let bounds = rects.iter().fold(Rect::NOTHING, |a, r| a.union(*r)).expand(30.0);

        // Виділений квест і весь його ланцюжок (попередні й наступні).
        let sel = self
            .selected_task
            .as_ref()
            .and_then(|id| tasks.iter().position(|t| &t.id == id));
        let mut chain = vec![false; tasks.len()];
        if let Some(s) = sel {
            chain[s] = true;
            for forward in [false, true] {
                let mut stack = vec![s];
                while let Some(i) = stack.pop() {
                    for &(p, c) in &lay.edges {
                        let (from, to) = if forward { (p, c) } else { (c, p) };
                        if from == i && !chain[to] {
                            chain[to] = true;
                            stack.push(to);
                        }
                    }
                }
            }
        }

        // Початковий вид: усе дерево, якщо воно читається; інакше — лівий верхній кут.
        let avail = ui.available_size();
        // Поки вікно ще не розкладене, вид не задаємо — інакше він скинеться на «усе дерево».
        let ready = avail.x > 200.0 && avail.y > 150.0;
        let key = format!("{}|{}|{}", self.task_trader, self.kappa_only, self.progress.game_mode);
        if ready && (key != self.tree.key || self.tree.fit) {
            let scale = (avail.x / bounds.width()).min(avail.y / bounds.height());
            self.tree.rect = if self.tree.fit || scale >= 0.6 {
                bounds
            } else {
                Rect::from_min_size(bounds.min, avail / 0.8)
            };
            self.tree.key = key;
            self.tree.fit = false;
        }
        if ready
            && let Some(id) = self.tree.focus.take()
            && let Some(i) = tasks.iter().position(|t| t.id == id)
        {
            self.tree.rect = Rect::from_center_size(rects[i].center(), avail);
        }

        let level = self.progress.level();
        let progress = &self.progress;
        let mut view = self.tree.rect;
        egui::Frame::new().fill(theme::BG).corner_radius(8).show(ui, |ui| {
            egui::Scene::new().zoom_range(0.05..=1.25).show(ui, &mut view, |ui| {
                let painter = ui.painter().clone();
                let has_sel = sel.is_some();

                for &(p, c) in &lay.edges {
                    let a = rects[p].right_center();
                    let b = rects[c].left_center();
                    let dx = ((b.x - a.x) * 0.5).max(20.0);
                    let hl = has_sel && chain[p] && chain[c];
                    let (w, col) = if hl {
                        (2.2, GOLD)
                    } else if has_sel {
                        (1.0, Color32::from_rgb(44, 48, 54))
                    } else {
                        (1.2, Color32::from_rgb(78, 84, 92))
                    };
                    painter.add(CubicBezierShape::from_points_stroke(
                        [a, a + Vec2::new(dx, 0.0), b - Vec2::new(dx, 0.0), b],
                        false,
                        Color32::TRANSPARENT,
                        Stroke::new(w, col),
                    ));
                }

                for (i, t) in tasks.iter().enumerate() {
                    let r = rects[i];
                    let resp = ui.interact(r, ui.id().with(("quest_node", &t.id)), Sense::click());
                    if !ui.is_rect_visible(r) {
                        continue;
                    }
                    let st = quests::state(t, progress, level);
                    let (ic, col, label) = state_look(st);
                    let (fill, edge) = match st {
                        State::Done => (theme::GREEN_BG, GREEN.gamma_multiply(0.55)),
                        State::Active => (theme::ACCENT_BG, GOLD),
                        State::Available => (theme::BLUE_BG, theme::BLUE),
                        State::Locked => (theme::CARD, theme::BORDER),
                    };
                    let a = if has_sel && !chain[i] { 0.35 } else { 1.0 };
                    let selected = sel == Some(i);
                    let stroke = if selected {
                        Stroke::new(2.5, GOLD)
                    } else if resp.hovered() {
                        Stroke::new(2.0, theme::TEXT.gamma_multiply(a))
                    } else {
                        Stroke::new(1.2, edge.gamma_multiply(a))
                    };
                    painter.rect(r, 8.0, fill.gamma_multiply(a), stroke, StrokeKind::Inside);
                    painter.text(
                        r.left_center() + Vec2::new(12.0, 0.0),
                        Align2::LEFT_CENTER,
                        ic,
                        FontId::proportional(13.0),
                        col.gamma_multiply(a),
                    );
                    let name_col = if st == State::Locked { theme::MUTED } else { theme::TEXT };
                    let mut job = LayoutJob::single_section(
                        t.name.clone(),
                        TextFormat::simple(FontId::new(13.5, theme::semibold()), name_col.gamma_multiply(a)),
                    );
                    job.wrap = TextWrapping::truncate_at_width(NODE_W - 50.0);
                    let galley = painter.layout_job(job);
                    painter.galley(r.min + Vec2::new(32.0, 6.0), galley, name_col);
                    painter.text(
                        r.left_bottom() + Vec2::new(32.0, -6.0),
                        Align2::LEFT_BOTTOM,
                        level_line(t),
                        FontId::proportional(11.5),
                        theme::MUTED.gamma_multiply(a),
                    );
                    if t.kappa_required {
                        painter.text(
                            r.right_top() + Vec2::new(-10.0, 8.0),
                            Align2::RIGHT_TOP,
                            theme::I_STAR,
                            FontId::proportional(11.0),
                            GOLD.gamma_multiply(a),
                        );
                    }

                    let resp = resp.on_hover_ui(|ui| {
                        ui.label(RichText::new(&t.name).family(theme::semibold()));
                        ui.label(theme::small(level_line(t)));
                        ui.label(RichText::new(theme::with_icon(ic, label)).color(col));
                    });
                    if resp.hovered() {
                        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                    }
                    if resp.double_clicked() {
                        action = Some(QuestAction::Open(t.id.clone()));
                    } else if resp.clicked() {
                        action = Some(QuestAction::Select(t.id.clone()));
                    }
                }
            });
        });
        self.tree.rect = view;
        action
    }
}

/// «Прапор · рівень 8» або просто «Прапор», якщо рівень не потрібен.
fn level_line(t: &crate::api::Task) -> String {
    if t.min_player_level > 0 {
        tf!("{} · рівень {}", t.trader.name, t.min_player_level)
    } else {
        t.trader.name.clone()
    }
}
