//! Дерево квестів: ланцюжки «попередній → наступний» зі стрілками, окремо — квести без ланцюжка.
//! На кожній картці видно, що її відкриває: рівень або сюжет; праворуч — опис вибраного квесту.

use eframe::egui::{
    self, Align2, Color32, FontId, Pos2, Rect, RichText, Sense, Shape, Stroke, StrokeKind, Vec2,
    epaint::CubicBezierShape,
    text::{LayoutJob, TextFormat, TextWrapping},
};

use super::{App, GOLD, GREEN, QuestAction, RED, State, quests, state_look, theme};
use crate::api::Task;
use crate::i18n::tr;
use crate::store::Progress;

const NODE_W: f32 = 236.0;
const NODE_H: f32 = 54.0;
const COL_W: f32 = 304.0;
const ROW_H: f32 = 68.0;
/// Місце над колонками під підписи.
const HEAD: f32 = 46.0;

pub(super) struct TreeState {
    /// Видима ділянка дерева (змінюється під час руху й масштабування).
    rect: Rect,
    /// Що зараз показано; коли змінюється — вид скидається.
    key: String,
    /// Показати все дерево цілком на наступному кадрі.
    fit: bool,
    /// Квест, на якому центрувати вид.
    pub focus: Option<String>,
    /// Панель з описом закрито: вибір лише виділяє ланцюжок.
    pub hidden: bool,
    /// Розмір полотна на минулому кадрі.
    size: Vec2,
}

impl Default for TreeState {
    fn default() -> Self {
        Self { rect: Rect::ZERO, key: String::new(), fit: false, focus: None, hidden: false, size: Vec2::ZERO }
    }
}

/// Значок у кутку картки: що відкриває квест (рівень чи сюжет) і чи цього вже досягнуто.
fn badge(t: &Task, all: &[Task], p: &Progress, st: State, level: i64) -> Option<(String, Color32, Color32)> {
    let open = matches!(st, State::Done | State::Active | State::Failed);
    if t.story_gated && !open {
        let text = match quests::gate(t, all, p) {
            Some(quests::Gate::Quests { need, have, .. }) => format!("{}/{need}", have.min(need)),
            Some(quests::Gate::Talk(_)) => tr("розмова").to_string(),
            _ => tr("сюжет").to_string(),
        };
        return Some((format!("{} {text}", theme::I_BOOK), theme::BLUE, theme::BLUE_BG));
    }
    if t.min_player_level > 1 {
        let short = level > 0 && t.min_player_level > level && !open;
        let (fg, bg) = if short { (RED, theme::RED_BG) } else { (theme::MUTED, theme::CARD_HI) };
        return Some((tf!("рів. {}", t.min_player_level), fg, bg));
    }
    None
}

/// Умови відкриття квесту: (текст, виконано, квест для переходу).
fn conditions(t: &Task, all: &[Task], p: &Progress, level: i64) -> Vec<(String, bool, Option<String>)> {
    let mut out = Vec::new();
    for r in &t.task_requirements {
        if r.task.id.is_empty() {
            continue;
        }
        let only_accept = !r.status.is_empty() && r.status.iter().all(|s| s == "active");
        let failed = r.status.iter().any(|s| s == "failed") && !r.status.iter().any(|s| s == "complete");
        let text = if failed {
            tf!("провалити «{}»", r.task.name)
        } else if only_accept {
            tf!("взяти «{}»", r.task.name)
        } else {
            tf!("виконати «{}»", r.task.name)
        };
        out.push((text, quests::requirement_met(r, p), Some(r.task.id.clone())));
    }
    if t.min_player_level > 1 {
        let ok = level == 0 || level >= t.min_player_level;
        out.push((tf!("рівень {}", t.min_player_level), ok, None));
    }
    if let Some((text, ok)) = quests::gate_text(t, all, p) {
        out.push((text, ok, None));
    }
    let taken = p.is_done(&t.id) || p.is_active(&t.id);
    out.extend(quests::unproven_trust(t, all, p).into_iter().map(|text| (text, taken, None)));
    out
}

/// Що відкриває квест і що він відкриває далі. Повертає квест, на який натиснули.
fn links(ui: &mut egui::Ui, t: &Task, all: &[Task], p: &Progress, level: i64) -> Option<String> {
    let conds = conditions(t, all, p, level);
    let next: Vec<&Task> = all.iter().filter(|x| x.task_requirements.iter().any(|r| r.task.id == t.id)).collect();
    let mut picked = None;
    theme::card(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.spacing_mut().item_spacing.y = 3.0;
        ui.label(theme::small(tr("Щоб відкрити:")));
        if conds.is_empty() {
            ui.label(RichText::new(tr("нічого, доступний одразу")).color(GREEN).size(12.5));
        }
        for (text, ok, id) in &conds {
            let (ic, col) = if *ok { (theme::I_CHECK, GREEN) } else { (theme::I_CLOSE, RED) };
            let label = RichText::new(theme::with_icon(ic, text)).color(col).size(12.5);
            match id {
                Some(id) => {
                    if ui.add(egui::Button::new(label).frame(false).wrap()).clicked() {
                        picked = Some(id.clone());
                    }
                }
                None => {
                    ui.label(label);
                }
            }
        }
        let helpers = quests::gate_helpers(t, all, p, level);
        if !helpers.is_empty() {
            ui.label(theme::small(tr("Підійдуть:")));
        }
        for x in helpers.iter().take(4) {
            let text = RichText::new(&x.name).size(12.5).color(theme::BLUE);
            if ui.add(egui::Button::new(text).frame(false).wrap()).clicked() {
                picked = Some(x.id.clone());
            }
        }
        if helpers.len() > 4 {
            ui.label(theme::small(tf!("і ще {}", helpers.len() - 4)));
        }
        ui.add_space(4.0);
        ui.label(theme::small(tr("Відкриває далі:")));
        if next.is_empty() {
            ui.label(theme::muted(tr("нічого")));
        }
        for x in next.iter().take(6) {
            let text = RichText::new(format!("{} · {}", x.name, x.trader.name)).size(12.5).color(theme::BLUE);
            if ui.add(egui::Button::new(text).frame(false).wrap()).clicked() {
                picked = Some(x.id.clone());
            }
        }
        if next.len() > 6 {
            ui.label(theme::small(tf!("і ще {}", next.len() - 6)));
        }
    });
    picked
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
        let level = self.progress.level();
        let squad = self.selected_task.as_ref().map(|id| self.squad_statuses(id)).unwrap_or_default();

        let mut action = None;
        ui.horizontal_wrapped(|ui| {
            for st in [State::Available, State::Active, State::Done, State::Failed, State::Locked] {
                let (ic, col, label) = state_look(st);
                ui.label(RichText::new(theme::with_icon(ic, label)).color(col).size(12.5));
                ui.add_space(4.0);
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if theme::icon_button(ui, theme::I_FIT, tr("Показати все дерево"))
                    .on_hover_text(tr("Клік виділяє ланцюжок квесту, перетягування рухає дерево."))
                    .clicked()
                {
                    self.tree.fit = true;
                }
                ui.label(theme::small(tf!("Квестів: {}", tasks.len())));
            });
        });
        ui.label(theme::small(tr(
            "Стрілка веде до квесту, який відкривається далі. У кутку — потрібний рівень (червоний — ще не досягнуто) або сюжет. Клік — опис збоку, Ctrl + коліщатко — масштаб.",
        )));
        ui.add_space(4.0);

        if tasks.is_empty() {
            ui.label(theme::muted(tr("нічого")));
            return None;
        }

        // Ланцюжки окремо від квестів, які ні від чого не залежать і нічого не відкривають.
        let n = tasks.len();
        let full = quests::layout(&tasks);
        let mut linked = vec![false; n];
        for &(p, c) in &full.edges {
            linked[p] = true;
            linked[c] = true;
        }
        let chained: Vec<usize> = (0..n).filter(|&i| linked[i]).collect();
        let mut solo: Vec<usize> = (0..n).filter(|&i| !linked[i]).collect();
        solo.sort_by(|&a, &b| {
            let (x, y) = (tasks[a], tasks[b]);
            x.story_gated
                .cmp(&y.story_gated)
                .then(x.min_player_level.cmp(&y.min_player_level))
                .then(x.name.cmp(&y.name))
        });
        let sub: Vec<&Task> = chained.iter().map(|&i| tasks[i]).collect();
        let lay = quests::layout(&sub);
        let mut rects = vec![Rect::NOTHING; n];
        let (mut cols, mut rows) = (0usize, 0usize);
        for (k, &(c, r)) in lay.pos.iter().enumerate() {
            rects[chained[k]] =
                Rect::from_min_size(Pos2::new(c as f32 * COL_W, HEAD + r as f32 * ROW_H), Vec2::new(NODE_W, NODE_H));
            cols = cols.max(c + 1);
            rows = rows.max(r + 1);
        }
        let edges: Vec<(usize, usize)> = lay.edges.iter().map(|&(p, c)| (chained[p], chained[c])).collect();
        let solo_top = if chained.is_empty() { 0.0 } else { HEAD + rows as f32 * ROW_H + 50.0 };
        let solo_cols = cols.clamp(4, 6);
        for (k, &i) in solo.iter().enumerate() {
            let (c, r) = (k % solo_cols, k / solo_cols);
            rects[i] = Rect::from_min_size(
                Pos2::new(c as f32 * COL_W, solo_top + HEAD + r as f32 * ROW_H),
                Vec2::new(NODE_W, NODE_H),
            );
        }
        // Разом із заголовками розділів, щоб вони не обрізались.
        let bounds = rects
            .iter()
            .fold(Rect::from_min_size(Pos2::ZERO, Vec2::splat(1.0)), |a, r| a.union(*r))
            .expand(30.0);

        // Виділений квест і весь його ланцюжок (попередні й наступні).
        let sel = self.selected_task.as_ref().and_then(|id| tasks.iter().position(|t| &t.id == id));
        let mut chain = vec![false; n];
        if let Some(s) = sel {
            chain[s] = true;
            for forward in [false, true] {
                let mut stack = vec![s];
                while let Some(i) = stack.pop() {
                    for &(p, c) in &edges {
                        let (from, to) = if forward { (p, c) } else { (c, p) };
                        if from == i && !chain[to] {
                            chain[to] = true;
                            stack.push(to);
                        }
                    }
                }
            }
        }

        // Панель з описом праворуч: дерево займає місце, що лишилось.
        if let Some(s) = sel.filter(|_| !self.tree.hidden) {
            let t = tasks[s];
            let width = ui.available_width();
            egui::Panel::right("tree_details")
                .resizable(true)
                .default_size((width * 0.42).clamp(280.0, 420.0))
                .size_range(260.0..=(width - 180.0).max(280.0))
                .frame(egui::Frame::new().inner_margin(egui::Margin { left: 10, ..Default::default() }))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(theme::subtitle(tr("Опис квесту")));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if theme::icon_button(ui, theme::I_CLOSE, tr("Закрити")).clicked() {
                                self.tree.hidden = true;
                            }
                            if theme::icon_button(ui, theme::I_FIT, tr("Відкрити на всю ширину")).clicked() {
                                action = Some(QuestAction::Open(t.id.clone()));
                            }
                        });
                    });
                    let picked = links(ui, t, &self.tasks.data, &self.progress, level);
                    ui.add_space(6.0);
                    let details = ui
                        .push_id(&t.id, |ui| {
                            super::task_details(
                                ui,
                                &mut self.images,
                                t,
                                &self.tasks.data,
                                quests::state(t, &self.progress, level),
                                &squad,
                                &super::steps::StepCtx { photos: &self.photos, maps: &self.maps.data, metas: &self.live.metas, has_key: &|id| self.progress.has_key(id), progress: &self.progress },
                                &self.progress,
                                self.progress.raid_picked.contains(&t.id),
                                true,
                            )
                        })
                        .inner;
                    // Перехід до сусіднього квесту ще й показує його на дереві.
                    if let Some(id) = picked {
                        action = Some(QuestAction::ShowTree(id));
                    } else if details.is_some() {
                        action = details;
                    }
                });
        }

        // Початковий вид: усе дерево, якщо воно читається; інакше — лівий верхній кут.
        let avail = ui.available_size();
        // Панель відкрилась, закрилась або змінила ширину: масштаб і лівий край лишаємо на місці.
        let old = std::mem::replace(&mut self.tree.size, avail);
        if old.x > 1.0 && (old - avail).length() > 0.5 && self.tree.rect.width() > 1.0 {
            let k = self.tree.rect.width() / old.x;
            self.tree.rect = Rect::from_min_size(self.tree.rect.min, avail * k);
            // Вибраний квест не має сховатися під панеллю.
            if let Some(s) = sel {
                let hide = rects[s].right() + 16.0 - self.tree.rect.right();
                if hide > 0.0 && old.x > avail.x {
                    self.tree.rect = self.tree.rect.translate(Vec2::new(hide, 0.0));
                }
            }
        }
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

        let progress = &self.progress;
        let mut view = self.tree.rect;
        egui::Frame::new().fill(theme::BG).corner_radius(theme::R).show(ui, |ui| {
            egui::Scene::new().zoom_range(0.05..=1.25).show(ui, &mut view, |ui| {
                let painter = ui.painter().clone();
                let has_sel = sel.is_some();
                let head_font = FontId::new(13.0, theme::semibold());

                // Підписи розділів і колонок.
                if !chained.is_empty() {
                    painter.text(
                        Pos2::new(0.0, 0.0),
                        Align2::LEFT_TOP,
                        tr("Ланцюжки квестів"),
                        FontId::new(16.0, theme::semibold()),
                        GOLD,
                    );
                    for c in 0..cols {
                        let label = if c == 0 { tr("Початок").to_string() } else { tf!("Крок {}", c + 1) };
                        painter.text(
                            Pos2::new(c as f32 * COL_W + 4.0, HEAD - 8.0),
                            Align2::LEFT_BOTTOM,
                            label,
                            head_font.clone(),
                            theme::MUTED,
                        );
                    }
                }
                if !solo.is_empty() {
                    painter.text(
                        Pos2::new(0.0, solo_top),
                        Align2::LEFT_TOP,
                        tr("Окремі квести"),
                        FontId::new(16.0, theme::semibold()),
                        GOLD,
                    );
                    painter.text(
                        Pos2::new(0.0, solo_top + HEAD - 8.0),
                        Align2::LEFT_BOTTOM,
                        tr("Не залежать від інших квестів: відкриваються рівнем або сюжетом. Відсортовано за рівнем."),
                        head_font.clone(),
                        theme::MUTED,
                    );
                }

                for &(p, c) in &edges {
                    let a = rects[p].right_center();
                    let b = rects[c].left_center() - Vec2::new(6.0, 0.0);
                    let dx = ((b.x - a.x) * 0.5).max(20.0);
                    let hl = has_sel && chain[p] && chain[c];
                    let parent_done = progress.is_done(&tasks[p].id);
                    let (w, col) = if hl {
                        (2.2, GOLD)
                    } else if has_sel {
                        (1.0, Color32::from_rgb(44, 48, 54))
                    } else if parent_done {
                        (1.4, GREEN.gamma_multiply(0.6))
                    } else {
                        (1.3, Color32::from_rgb(88, 94, 102))
                    };
                    painter.add(CubicBezierShape::from_points_stroke(
                        [a, a + Vec2::new(dx, 0.0), b - Vec2::new(dx, 0.0), b],
                        false,
                        Color32::TRANSPARENT,
                        Stroke::new(w, col),
                    ));
                    // Наконечник стрілки біля наступного квесту.
                    let tip = b + Vec2::new(6.0, 0.0);
                    painter.add(Shape::convex_polygon(
                        vec![tip, tip + Vec2::new(-8.0, -4.5), tip + Vec2::new(-8.0, 4.5)],
                        col,
                        Stroke::NONE,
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
                        State::Failed => (theme::RED_BG, RED.gamma_multiply(0.55)),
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
                    painter.rect(r, theme::RF, fill.gamma_multiply(a), stroke, StrokeKind::Inside);
                    painter.text(
                        Pos2::new(r.left() + 16.0, r.top() + 18.0),
                        Align2::CENTER_CENTER,
                        ic,
                        FontId::proportional(13.0),
                        col.gamma_multiply(a),
                    );

                    // Значок рівня чи сюжету в правому верхньому куті.
                    let mut name_w = NODE_W - 40.0;
                    if let Some((text, fg, bg)) = badge(t, &self.tasks.data, progress, st, level) {
                        let g = painter.layout_no_wrap(text, FontId::new(11.0, theme::semibold()), fg.gamma_multiply(a));
                        let br = Rect::from_min_size(
                            Pos2::new(r.right() - 8.0 - g.size().x - 10.0, r.top() + 8.0),
                            Vec2::new(g.size().x + 10.0, 18.0),
                        );
                        painter.rect_filled(br, theme::RF, bg.gamma_multiply(a));
                        painter.galley(br.center() - g.size() / 2.0, g, fg);
                        name_w -= br.width() + 6.0;
                    }

                    let name_col = if matches!(st, State::Locked | State::Failed) { theme::MUTED } else { theme::TEXT };
                    let mut job = LayoutJob::single_section(
                        t.name.clone(),
                        TextFormat::simple(FontId::new(13.5, theme::semibold()), name_col.gamma_multiply(a)),
                    );
                    job.wrap = TextWrapping::truncate_at_width(name_w);
                    let galley = painter.layout_job(job);
                    painter.galley(Pos2::new(r.left() + 30.0, r.top() + 9.0), galley, name_col);
                    painter.text(
                        Pos2::new(r.left() + 30.0, r.bottom() - 9.0),
                        Align2::LEFT_BOTTOM,
                        &t.trader.name,
                        FontId::proportional(11.5),
                        theme::MUTED.gamma_multiply(a),
                    );
                    if t.kappa_required {
                        painter.text(
                            Pos2::new(r.right() - 10.0, r.bottom() - 9.0),
                            Align2::RIGHT_BOTTOM,
                            format!("{} Kappa", theme::I_STAR),
                            FontId::proportional(11.0),
                            GOLD.gamma_multiply(a),
                        );
                    }

                    let resp = resp.on_hover_ui(|ui| {
                        ui.label(RichText::new(&t.name).family(theme::semibold()));
                        ui.label(theme::small(&t.trader.name));
                        ui.label(RichText::new(theme::with_icon(ic, label)).color(col));
                        let conds = conditions(t, &self.tasks.data, progress, level);
                        if !conds.is_empty() {
                            ui.add_space(2.0);
                            ui.label(theme::small(tr("Щоб відкрити:")));
                            for (text, ok, _) in conds {
                                let (ic, c) = if ok { (theme::I_CHECK, GREEN) } else { (theme::I_CLOSE, RED) };
                                ui.label(RichText::new(theme::with_icon(ic, &text)).color(c).size(12.5));
                            }
                        }
                    });
                    if resp.hovered() {
                        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                    }
                    if resp.double_clicked() {
                        action = Some(QuestAction::Open(t.id.clone()));
                    } else if resp.clicked() {
                        self.tree.hidden = false;
                        action = Some(QuestAction::Select(t.id.clone()));
                    }
                }
            });
        });
        self.tree.rect = view;
        action
    }
}
