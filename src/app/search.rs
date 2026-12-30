//! Загальний пошук над усіма вкладками: предмети, квести, мапи, боси, модулі схованки й сюжет.
//! Ctrl+K — до поля пошуку, стрілки — вибір, Enter — відкрити, Esc — закрити.

use eframe::egui::{self, Key, Modifiers, RichText};

use super::{App, GOLD, QuestView, Tab, fmt_rub, quests, state_look, theme};
use crate::i18n::{fold, tr};
use crate::story_tr::tr_story;

/// Скільки результатів показувати в кожній групі.
const PER_GROUP: usize = 6;

#[derive(Clone, PartialEq)]
enum Target {
    Item(String),
    Quest(String),
    Map(String),
    Boss(String),
    Station(String),
    Chapter(String),
}

#[derive(Clone)]
struct Hit {
    target: Target,
    name: String,
    detail: String,
}

#[derive(Default)]
pub(super) struct SearchState {
    query: String,
    open: bool,
    focus: bool,
    sel: usize,
    /// Результати для `cached_for` (щоб не перераховувати тисячі назв щокадру).
    cached_for: String,
    groups: Vec<(&'static str, &'static str, Vec<Hit>)>,
}

/// Наскільки добре назва збігається з запитом: менше — краще; `None` — не збігається.
pub(super) fn score(q: &str, name: &str, alt: Option<&String>) -> Option<u8> {
    let n = fold(name);
    if n == q {
        Some(0)
    } else if n.starts_with(q) {
        Some(1)
    } else if n.split(|c: char| !c.is_alphanumeric()).any(|w| w.starts_with(q)) {
        Some(2)
    } else if alt.is_some_and(|a| a.split(|c: char| !c.is_alphanumeric()).any(|w| w.starts_with(q))) {
        // Слово з назви другою мовою (чи скорочення, напр. «GPU») — не гірше за слово з основної.
        Some(2)
    } else if n.contains(q) {
        Some(3)
    } else if alt.is_some_and(|a| a.contains(q)) {
        Some(4)
    } else {
        None
    }
}

/// Найкращі збіги: за якістю, потім коротші назви.
fn best(mut v: Vec<(u8, Hit)>) -> Vec<Hit> {
    v.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.name.len().cmp(&b.1.name.len())).then(a.1.name.cmp(&b.1.name)));
    v.into_iter().take(PER_GROUP).map(|(_, h)| h).collect()
}

impl App {
    fn search_groups(&self, q: &str) -> Vec<(&'static str, &'static str, Vec<Hit>)> {
        let level = self.progress.level();
        let items = best(
            self.items
                .data
                .iter()
                .filter_map(|i| {
                    let s = score(q, &i.name, self.alt_items.get(&i.id)).or_else(|| {
                        let sh = fold(&i.short_name);
                        (sh == q || sh.starts_with(q)).then_some(1)
                    })?;
                    let price = i.flea().or_else(|| i.best_trader().and_then(|p| p.price_rub)).filter(|v| *v > 0);
                    let detail = match price {
                        Some(p) => format!("{} · {}", i.short_name, fmt_rub(p)),
                        None => i.short_name.clone(),
                    };
                    Some((s, Hit { target: Target::Item(i.id.clone()), name: i.name.clone(), detail }))
                })
                .collect(),
        );
        let quests = best(
            self.tasks
                .data
                .iter()
                .filter_map(|t| {
                    let s = score(q, &t.name, self.alt_tasks.get(&t.id))?;
                    let (_, _, label) = state_look(quests::state(t, &self.progress, level));
                    let mut detail = format!("{} · {}", t.trader.name, label);
                    if !quests::for_faction(t, &self.progress) {
                        detail = format!("{detail} · {}", tf!("лише для {}", t.faction_name.to_uppercase()));
                    }
                    Some((s, Hit { target: Target::Quest(t.id.clone()), name: t.name.clone(), detail }))
                })
                .collect(),
        );
        let maps = best(
            self.maps
                .data
                .iter()
                .filter_map(|m| {
                    let s = score(q, &m.name, None)?;
                    Some((s, Hit { target: Target::Map(m.id.clone()), name: m.name.clone(), detail: tr("мапа").into() }))
                })
                .collect(),
        );
        let mut seen = std::collections::HashSet::new();
        let bosses = best(
            self.bosses
                .data
                .iter()
                .filter(|b| !b.name.is_empty() && seen.insert(b.name.clone()))
                .filter_map(|b| {
                    let s = score(q, &b.name, None)?;
                    Some((s, Hit { target: Target::Boss(b.id.clone()), name: b.name.clone(), detail: tr("бос").into() }))
                })
                .collect(),
        );
        let stations = best(
            self.stations
                .data
                .iter()
                .filter_map(|st| {
                    let s = score(q, &st.name, None)?;
                    let detail = tr("модуль схованки").into();
                    Some((s, Hit { target: Target::Station(st.id.clone()), name: st.name.clone(), detail }))
                })
                .collect(),
        );
        let chapters = best(
            self.story
                .data
                .iter()
                .flat_map(|c| c.data.iter())
                .filter_map(|c| {
                    let name = tr_story(&c.name).to_string();
                    let s = score(q, &name, None).or_else(|| score(q, &c.name, None))?;
                    let detail = tf!("сюжет · розділ {}", c.order);
                    Some((s, Hit { target: Target::Chapter(c.id.clone()), name, detail }))
                })
                .collect(),
        );
        [
            (theme::I_PRICES, tr("Предмети"), items),
            (theme::I_QUESTS, tr("Квести"), quests),
            (theme::I_MAPS, tr("Мапи"), maps),
            (theme::I_BOSS, tr("Боси"), bosses),
            (theme::I_HIDEOUT, tr("Схованка"), stations),
            (theme::I_BOOK, tr("Сюжет"), chapters),
        ]
        .into_iter()
        .filter(|g| !g.2.is_empty())
        .collect()
    }

    /// Для знімків екрана: відкрити пошук з готовим запитом.
    pub(super) fn search_preset(&mut self, q: &str) {
        self.search.query = q.to_string();
        self.search.open = true;
    }

    /// Перейти до знайденого.
    fn search_go(&mut self, t: Target) {
        match t {
            Target::Item(id) => {
                self.tab = Tab::Prices;
                self.selected_item = Some(id);
            }
            Target::Quest(id) => {
                self.tab = Tab::Quests;
                self.quest_view = QuestView::Details;
                self.selected_task = Some(id);
            }
            Target::Map(id) => {
                self.tab = Tab::Maps;
                self.selected_map = Some(id);
            }
            Target::Boss(id) => {
                self.tab = Tab::Bosses;
                self.boss_view.selected = Some(id);
            }
            Target::Station(id) => {
                self.tab = Tab::Hideout;
                self.selected_station = Some(id);
            }
            Target::Chapter(id) => {
                self.tab = Tab::Story;
                self.story.selected = Some(id);
            }
        }
        self.search.open = false;
        self.search.query.clear();
    }

    /// Смуга пошуку над вмістом вкладки.
    pub(super) fn global_search(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        if ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::K)) {
            self.search.focus = true;
            self.search.open = true;
        }

        let mut field = egui::Rect::NOTHING;
        let mut edit: Option<egui::Response> = None;
        egui::Panel::top("global_search")
            .exact_size(46.0)
            .frame(
                egui::Frame::new()
                    .fill(theme::NAV)
                    .inner_margin(egui::Margin::symmetric(14, 7))
                    .stroke(egui::Stroke::new(1.0, theme::BORDER)),
            )
            .show(ui, |ui| {
                ui.horizontal_centered(|ui| {
                    // Майже на всю ширину, але не безкінечно на широкому екрані.
                    let w = (ui.available_width() * 0.9).clamp(320.0_f32.min(ui.available_width()), 900.0);
                    ui.add_space(((ui.available_width() - w) / 2.0).max(0.0));
                    let r = ui.scope(|ui| {
                        theme::search(ui, &mut self.search.query, tr("Пошук усюди: предмети, квести, мапи, боси…   Ctrl+K"), w)
                    });
                    field = r.response.rect;
                    edit = Some(r.inner);
                });
            });
        let Some(edit) = edit else { return };
        if self.search.focus {
            edit.request_focus();
            self.search.focus = false;
        }
        if edit.has_focus() || edit.changed() {
            self.search.open = true;
        }

        let q = fold(self.search.query.trim());
        if q != self.search.cached_for {
            self.search.groups = if q.chars().count() >= 2 { self.search_groups(&q) } else { Vec::new() };
            self.search.cached_for = q.clone();
            self.search.sel = 0;
        }
        let flat: Vec<Target> = self.search.groups.iter().flat_map(|g| g.2.iter().map(|h| h.target.clone())).collect();

        // Клавіатура: стрілки — вибір, Enter — відкрити, Esc — закрити.
        if self.search.open {
            let (down, up, esc) = ctx.input_mut(|i| {
                (
                    i.consume_key(Modifiers::NONE, Key::ArrowDown),
                    i.consume_key(Modifiers::NONE, Key::ArrowUp),
                    i.consume_key(Modifiers::NONE, Key::Escape),
                )
            });
            if down && !flat.is_empty() {
                self.search.sel = (self.search.sel + 1).min(flat.len() - 1);
            }
            if up {
                self.search.sel = self.search.sel.saturating_sub(1);
            }
            if esc {
                self.search.open = false;
                edit.surrender_focus();
            }
            if edit.lost_focus()
                && ctx.input(|i| i.key_pressed(Key::Enter))
                && let Some(t) = flat.get(self.search.sel).cloned()
            {
                self.search_go(t);
                return;
            }
        }
        if !self.search.open {
            return;
        }

        // Список не вужчий за 560 і не нижчий за свій вміст (у межах вікна): інакше Area
        // бере розмір з попереднього кадру й показує ледь один рядок.
        let screen = ctx.content_rect();
        let popup_w = field.width().max(560.0).min(screen.right() - field.left() - 8.0);
        let max_h = (screen.bottom() - field.bottom() - 40.0).clamp(160.0, 620.0);
        let rows: usize = self.search.groups.iter().map(|g| g.2.len()).sum();
        let want_h = (rows as f32 * 31.0 + self.search.groups.len() as f32 * 24.0 + 6.0).min(max_h);
        let mut pick = None;
        let area = egui::Area::new(egui::Id::new("global_search_results"))
            .order(egui::Order::Foreground)
            .fixed_pos(field.left_bottom() + egui::vec2(0.0, 4.0))
            .show(&ctx, |ui| {
                egui::Frame::new()
                    .fill(theme::CARD)
                    .stroke(egui::Stroke::new(1.0, theme::BORDER))
                    .corner_radius(theme::R)
                    .inner_margin(egui::Margin::same(6))
                    .shadow(egui::epaint::Shadow { offset: [0, 6], blur: 18, spread: 0, color: egui::Color32::from_black_alpha(160) })
                    .show(ui, |ui| {
                        ui.set_width(popup_w - 14.0);
                        if q.chars().count() < 2 {
                            ui.label(theme::small(tr("Введіть хоча б 2 літери. Шукає предмети (і за скороченням), квести, мапи, босів, модулі схованки й розділи сюжету — російською та англійською.")));
                            return;
                        }
                        if self.search.groups.is_empty() {
                            ui.label(theme::muted(tr("Нічого не знайдено")));
                            return;
                        }
                        egui::ScrollArea::vertical().min_scrolled_height(want_h).max_height(max_h).show(ui, |ui| {
                            ui.spacing_mut().item_spacing.y = 1.0;
                            let mut k = 0usize;
                            for (icon, head, hits) in &self.search.groups {
                                ui.add_space(4.0);
                                ui.label(
                                    RichText::new(theme::with_icon(icon, &head.to_uppercase()))
                                        .size(11.0)
                                        .color(theme::MUTED)
                                        .family(theme::heading()),
                                );
                                for h in hits {
                                    let sel = k == self.search.sel;
                                    let resp = theme::row(ui, sel, 30.0, |ui| {
                                        ui.spacing_mut().item_spacing.x = 12.0;
                                        ui.add(egui::Label::new(RichText::new(&h.name)).truncate());
                                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                            let col = if matches!(h.target, Target::Item(_)) { GOLD } else { theme::MUTED };
                                            ui.label(RichText::new(&h.detail).size(12.0).color(col));
                                        });
                                    });
                                    if resp.hovered() {
                                        self.search.sel = k;
                                    }
                                    if resp.clicked() {
                                        pick = Some(h.target.clone());
                                    }
                                    k += 1;
                                }
                            }
                        });
                    });
            });

        // Клік повз поле й список — закрити.
        let outside = ctx.input(|i| i.pointer.any_pressed())
            && !area.response.contains_pointer()
            && !ctx.pointer_hover_pos().is_some_and(|p| field.contains(p));
        if let Some(t) = pick {
            self.search_go(t);
        } else if outside {
            self.search.open = false;
        }
    }
}
