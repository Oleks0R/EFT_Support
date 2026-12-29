//! «Усі ключі»: повний список з цінами, квестами й місцями дверей.

use std::cmp::Reverse;

use eframe::egui::{self, RichText};

use super::photo_view::PhotoView;
use super::{App, GOLD, GREEN, collect, fmt_rub, keys, name_matches, theme};
use crate::api::{Item, Lock, MapInfo, Pos, Task};
use crate::i18n::{fold, tr};
use crate::key_places::{self, KeyPlace};
use crate::mapview::{self, MapMeta, MapPin};
use crate::story::Chapter;
use crate::{place_notes, quests, story_guide};

/// Далі цієї відстані (м) назва району вже не підказує, де двері.
const NEAR_LABEL: f64 = 90.0;

#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub(super) enum AllSort {
    #[default]
    Price,
    Name,
    Map,
}

#[derive(Default)]
pub(super) struct AllKeys {
    pub selected: Option<String>,
    sort: AllSort,
    quest_only: bool,
    cached_for: String,
    rows: Vec<FullKey>,
}

/// Для чого ключ у квесті.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Role {
    /// Відмикає двері на шляху до цілі.
    Open,
    /// Сам ключ треба здати або закласти.
    Give,
    /// Знайти ключ.
    Find,
}

impl Role {
    fn label(self) -> &'static str {
        match self {
            Role::Open => tr("відкрити двері"),
            Role::Give => tr("здати"),
            Role::Find => tr("знайти"),
        }
    }
}

struct KeyQuest {
    id: String,
    name: String,
    trader: String,
    role: Role,
    kappa: bool,
}

/// Двері ключа на одній мапі (варіанти тієї самої мапи — разом).
struct KeyMap {
    id: String,
    name: String,
    /// Місце і скільки там дверей.
    places: Vec<(String, usize)>,
    points: Vec<Pos>,
}

struct FullKey {
    id: String,
    name: String,
    short: String,
    icon: Option<String>,
    wiki: Option<String>,
    /// Барахолка зараз і в середньому за добу.
    flea: Option<i64>,
    avg: Option<i64>,
    no_flea: bool,
    /// Кому з торговців продати найдорожче.
    trader: Option<(String, i64)>,
    /// У кого з торговців купити.
    buy: Option<(String, i64)>,
    maps: Vec<KeyMap>,
    /// Місце з вікі, коли точок немає.
    note: Option<&'static KeyPlace>,
    quests: Vec<KeyQuest>,
    /// Кроки сюжету: (id цілі, назва розділу, для чого ключ).
    story: Vec<(String, String, story_guide::Need)>,
}

impl FullKey {
    fn map_names(&self) -> String {
        self.maps.iter().map(|m| m.name.as_str()).collect::<Vec<_>>().join(", ")
    }

    /// Одним рядком: де двері.
    fn where_short(&self) -> String {
        let names = self.map_names();
        let first = self.maps.iter().flat_map(|m| &m.places).map(|p| p.0.as_str()).find(|p| !p.is_empty());
        match (self.note, first) {
            (Some(n), _) if names.is_empty() => n.text().to_string(),
            (Some(n), _) => format!("{names} · {}", n.text()),
            (None, Some(p)) => format!("{names} · {p}"),
            (None, None) if names.is_empty() => tr("Замків на мапах tarkov.dev не знає.").to_string(),
            (None, None) => names,
        }
    }
}

/// Опис місця дверей: найближча назва на мапі, поверх, багажник.
fn door_place(l: &Lock, meta: Option<&MapMeta>) -> String {
    let mut out: Vec<String> = Vec::new();
    if let (Some(p), Some(m)) = (l.position, meta) {
        let near = m
            .labels
            .iter()
            .filter(|x| x.position.len() >= 2 && !x.text.is_empty())
            .map(|x| ((x.position[0] - p.x).hypot(x.position[1] - p.z), &x.text))
            .min_by(|a, b| a.0.total_cmp(&b.0));
        if let Some((_, text)) = near.filter(|n| n.0 <= NEAR_LABEL) {
            out.push(tf!("біля «{}»", text));
        }
        if let Some(f) = m.floor_of(p).map(|i| m.layers[i].name.as_str()).filter(|n| !n.is_empty()) {
            out.push(place_notes::floor_name(&m.key, f).to_string());
        }
    }
    if l.lock_type == "trunk" {
        out.push(tr("багажник").into());
    }
    if l.needs_power {
        out.push(tr("потрібне живлення").into());
    }
    out.join(" · ")
}

/// Двері ключа по мапах. Нічний Завод і Епіцентр 21+ — ті самі двері, тож рядок спільний.
fn doors(id: &str, maps: &[MapInfo], metas: &[MapMeta]) -> Vec<KeyMap> {
    let mut out: Vec<(String, KeyMap)> = Vec::new();
    for m in maps {
        let locks: Vec<&Lock> = m.locks.iter().filter(|l| l.key.as_ref().is_some_and(|k| k.id == id)).collect();
        if locks.is_empty() {
            continue;
        }
        let meta = mapview::meta_for(metas, m);
        let group = meta.map_or(m.normalized_name.clone(), |x| x.key.clone());
        if let Some((_, k)) = out.iter_mut().find(|(g, _)| *g == group) {
            k.name.push_str(" / ");
            k.name.push_str(&m.name);
            continue;
        }
        let mut places: Vec<(String, usize)> = Vec::new();
        for l in &locks {
            let text = door_place(l, meta);
            match places.iter_mut().find(|p| p.0 == text) {
                Some(p) => p.1 += 1,
                None => places.push((text, 1)),
            }
        }
        let points = locks.iter().filter_map(|l| l.position).collect();
        out.push((group, KeyMap { id: m.id.clone(), name: m.name.clone(), places, points }));
    }
    out.into_iter().map(|x| x.1).collect()
}

/// Навіщо ключ цьому квесту.
fn role(t: &Task, id: &str) -> Option<Role> {
    let has = |kinds: &[&str]| t.objectives.iter().any(|o| kinds.contains(&o.r#type.as_str()) && o.items().any(|i| i.id == id));
    if t.objectives.iter().any(|o| {
        o.key_options().any(|opt| opt.iter().any(|k| k.id == id)) || o.use_any.iter().flatten().any(|k| k.id == id)
    }) {
        Some(Role::Open)
    } else if has(&["giveItem", "plantItem"]) {
        Some(Role::Give)
    } else {
        has(&["findItem"]).then_some(Role::Find)
    }
}

fn full_key(it: &Item, maps: &[MapInfo], metas: &[MapMeta], tasks: &[&Task], story: &[Chapter]) -> FullKey {
    let note = key_places::place(&it.id);
    let mut found = doors(&it.id, maps, metas);
    if found.is_empty()
        && let Some(n) = note
    {
        let known = maps.iter().filter(|m| n.maps.contains(&m.normalized_name.as_str()));
        found.extend(known.map(|m| KeyMap { id: m.id.clone(), name: m.name.clone(), places: vec![], points: vec![] }));
    }
    let need = |o: &crate::story::StoryObjective| story_guide::hint(&o.id)?.items.iter().find(|n| n.id == it.id).map(|n| n.need);
    FullKey {
        id: it.id.clone(),
        name: it.name.clone(),
        short: it.short_name.clone(),
        icon: it.icon_link.clone(),
        wiki: it.wiki_link.clone(),
        flea: it.flea(),
        avg: it.avg24h_price.filter(|v| *v > 0),
        no_flea: it.types.iter().any(|t| t == "noFlea"),
        trader: it.best_trader().and_then(|p| Some((p.vendor.name.clone(), p.price_rub.filter(|v| *v > 0)?))),
        buy: it
            .buy_for
            .iter()
            .filter(|p| p.vendor.normalized_name != "flea-market")
            .filter_map(|p| Some((p.vendor.name.clone(), p.price_rub.filter(|v| *v > 0)?)))
            .min_by_key(|p| p.1),
        maps: found,
        note,
        quests: tasks
            .iter()
            .filter_map(|t| {
                Some(KeyQuest {
                    role: role(t, &it.id)?,
                    id: t.id.clone(),
                    name: t.name.clone(),
                    trader: t.trader.name.clone(),
                    kappa: t.kappa_required,
                })
            })
            .collect(),
        story: story.iter().flat_map(|c| c.objectives.iter().filter_map(|o| Some((o.id.clone(), c.name.clone(), need(o)?)))).collect(),
    }
}

enum Act {
    Close,
    Own(String, bool),
    Quest(String),
    Story,
    Item(String),
    Map { map: String, key: String, pos: Option<Pos> },
    Photo(PhotoView),
}

impl App {
    fn all_keys_recompute(&mut self) {
        let cache = format!(
            "{:?}|{:?}|{:?}|{}|{}|{}|{:?}|{}",
            self.maps.fetched_at,
            self.items.fetched_at,
            self.tasks.fetched_at,
            self.progress.game_mode,
            self.progress.faction,
            self.live.metas.len(),
            crate::i18n::current(),
            self.story.data.as_ref().map_or(0, |c| c.fetched_at),
        );
        if self.key_view.all.cached_for == cache {
            return;
        }
        let tasks: Vec<&Task> = self.tasks.data.iter().filter(|t| quests::for_faction(t, &self.progress)).collect();
        let story: &[Chapter] = self.story.data.as_ref().map_or(&[], |c| &c.data);
        let is_lock = |id: &str| self.maps.data.iter().any(|m| m.locks.iter().any(|l| l.key.as_ref().is_some_and(|k| k.id == id)));
        let rows = self
            .items
            .data
            .iter()
            .filter(|i| i.types.iter().any(|t| t == "keys") || is_lock(&i.id))
            .map(|i| full_key(i, &self.maps.data, &self.live.metas, &tasks, story))
            .collect();
        self.key_view.all.rows = rows;
        self.key_view.all.cached_for = cache;
    }

    pub(super) fn all_keys_body(&mut self, ui: &mut egui::Ui) {
        if self.items.data.is_empty() {
            super::empty_state(ui, self.items.loading, tr("предметів"));
            return;
        }
        self.all_keys_recompute();
        let mut act: Option<Act> = None;
        if self.key_view.all.selected.is_some() {
            egui::Panel::right("key_details")
                .resizable(true)
                .default_size(400.0f32.min(ui.available_width() * 0.48))
                .min_size(300.0)
                .frame(egui::Frame::new().fill(theme::PANEL).inner_margin(egui::Margin::same(12)))
                .show(ui, |ui| self.key_details(ui, &mut act));
        }
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(theme::PANEL).inner_margin(egui::Margin::same(12)))
            .show(ui, |ui| self.all_keys_list(ui, &mut act));
        match act {
            Some(Act::Close) => self.key_view.all.selected = None,
            Some(Act::Own(id, on)) => {
                self.progress.set_key(&id, on);
                self.progress.save();
            }
            Some(Act::Quest(id)) => {
                self.selected_task = Some(id);
                self.quest_view = super::QuestView::Details;
                self.tab = super::Tab::Quests;
            }
            Some(Act::Story) => self.tab = super::Tab::Story,
            Some(Act::Item(id)) => {
                self.selected_item = Some(id);
                self.tab = super::Tab::Prices;
            }
            Some(Act::Map { map, key, pos }) => {
                match pos {
                    // Одні двері — одразу до них, і поверх вмикається сам.
                    Some(p) => {
                        self.live.view.search.clear();
                        self.live.view.pin = Some(MapPin::new(&map, p, key));
                    }
                    None => self.live.view.search = key,
                }
                self.live.view.shown.insert(mapview::LayerKind::Lock);
                self.open_live_map(&map);
            }
            Some(Act::Photo(v)) => self.photo_view = Some(v),
            None => {}
        }
    }

    fn all_keys_list(&mut self, ui: &mut egui::Ui, act: &mut Option<Act>) {
        let App { key_view, progress, alt_items, images, .. } = self;
        let keys::KeyState { query, mine_only, all, .. } = key_view;
        // Перемикач сортування не переноситься сам і розпирав би список, тож у вузькому вікні — окремий рядок.
        let sort_row = |ui: &mut egui::Ui, sort: &mut AllSort, title: bool| {
            if title {
                ui.label(theme::muted(tr("Сортувати:")));
            }
            theme::segmented(
                ui,
                sort,
                &[(AllSort::Price, tr("за ціною")), (AllSort::Name, tr("за назвою")), (AllSort::Map, tr("за локацією"))],
            );
        };
        let width = ui.available_width();
        ui.horizontal_wrapped(|ui| {
            theme::search(ui, query, tr("Ключ, локація або квест…"), 260.0f32.min(width));
            ui.checkbox(mine_only, tr("Лише мої ключі"));
            ui.checkbox(&mut all.quest_only, tr("Потрібні для квестів"))
                .on_hover_text(tr("Ключі для квестів і сюжету, яких ви ще не виконали"));
            if width >= 920.0 {
                sort_row(ui, &mut all.sort, true);
            }
        });
        if width < 920.0 {
            ui.horizontal(|ui| sort_row(ui, &mut all.sort, width >= 380.0));
        }
        let closed = |id: &str| progress.is_done(id) || progress.is_failed(id);
        let q = fold(query.trim());
        let mut rows: Vec<&FullKey> = all
            .rows
            .iter()
            .filter(|k| {
                q.is_empty()
                    || name_matches(&q, &k.id, &k.name, &k.short, alt_items)
                    || fold(&k.where_short()).contains(&q)
                    || k.quests.iter().any(|t| fold(&t.name).contains(&q))
            })
            .filter(|k| !*mine_only || progress.has_key(&k.id))
            .filter(|k| {
                !all.quest_only || k.quests.iter().any(|t| !closed(&t.id)) || k.story.iter().any(|s| !progress.story_done(&s.0))
            })
            .collect();
        let price = |k: &FullKey| Reverse(k.flea.or(k.buy.as_ref().map(|b| b.1)).unwrap_or(0));
        match all.sort {
            AllSort::Price => rows.sort_by_key(|k| price(k)),
            AllSort::Name => rows.sort_by_cached_key(|k| fold(&k.name)),
            AllSort::Map => rows.sort_by_cached_key(|k| (k.maps.is_empty(), fold(&k.map_names()), price(k))),
        }
        ui.add_space(4.0);
        ui.label(theme::small(tf!("Ключів: {}", rows.len())));
        if rows.is_empty() {
            theme::empty(ui, theme::I_SEARCH, tr("Нічого не знайдено"), tr("Спробуйте іншу назву або зніміть фільтри."));
            return;
        }
        let mut pick = None;
        egui::ScrollArea::vertical().auto_shrink([false, false]).show_rows(ui, 66.0, rows.len(), |ui, range| {
            ui.spacing_mut().item_spacing.y = 4.0;
            // У вузькому списку ціна йде в другий рядок, щоб назва вміщалася.
            let narrow = ui.available_width() < 430.0;
            for k in &rows[range] {
                let sel = all.selected.as_ref() == Some(&k.id);
                let resp = theme::row(ui, sel, 66.0, |ui| {
                    collect::icon(images, ui, k.icon.as_deref(), if narrow { 32.0 } else { 44.0 });
                    let mid = (ui.available_width() - if narrow { 4.0 } else { 135.0 }).max(60.0);
                    ui.allocate_ui(egui::vec2(mid, 62.0), |ui| {
                        ui.vertical(|ui| {
                            ui.spacing_mut().item_spacing.y = 2.0;
                            let own = progress.has_key(&k.id);
                            let name = if own { format!("{}  {}", k.name, theme::I_DONE) } else { k.name.clone() };
                            let col = if own { GREEN } else { theme::TEXT };
                            ui.add(egui::Label::new(RichText::new(name).family(theme::semibold()).color(col)).truncate().selectable(false));
                            if narrow {
                                let price = k.flea.map_or_else(|| tr(if k.no_flea { "не для барахолки" } else { "ключ без ціни" }).to_string(), fmt_rub);
                                ui.add(egui::Label::new(RichText::new(format!("{price} · {}", k.where_short())).size(12.5).color(GOLD)).truncate().selectable(false));
                            } else {
                                ui.add(egui::Label::new(theme::small(k.where_short())).truncate().selectable(false));
                            }
                            let (text, open) = quest_line(k, &closed, &|s| progress.story_done(s));
                            let col = if open { GOLD } else { theme::MUTED };
                            ui.add(egui::Label::new(RichText::new(text).size(12.5).color(col)).truncate().selectable(false));
                        });
                    });
                    if narrow {
                        return;
                    }
                    ui.with_layout(egui::Layout::top_down(egui::Align::Max), |ui| {
                        ui.spacing_mut().item_spacing.y = 2.0;
                        ui.add_space(8.0);
                        ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Extend);
                        match k.flea {
                            Some(p) => {
                                ui.label(RichText::new(fmt_rub(p)).size(16.0).family(theme::semibold()).color(GOLD));
                            }
                            None => {
                                ui.label(theme::small(if k.no_flea { tr("не для барахолки") } else { tr("ключ без ціни") }));
                            }
                        }
                        if let Some((who, p)) = &k.trader {
                            ui.label(theme::small(format!("{who} {}", fmt_rub(*p))));
                        }
                    });
                });
                if resp.on_hover_text(&k.name).clicked() {
                    pick = Some(k.id.clone());
                }
            }
        });
        if let Some(id) = pick {
            // Повторний клік закриває картку.
            if all.selected.as_ref() == Some(&id) {
                *act = Some(Act::Close);
            } else {
                all.selected = Some(id);
            }
        }
    }

    fn key_details(&mut self, ui: &mut egui::Ui, act: &mut Option<Act>) {
        let App { key_view, progress, images, maps, live, .. } = self;
        let all = &key_view.all;
        let Some(k) = all.rows.iter().find(|k| Some(&k.id) == all.selected.as_ref()) else {
            *act = Some(Act::Close);
            return;
        };
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            theme::card(ui, |ui| {
                ui.horizontal(|ui| {
                    collect::icon(images, ui, k.icon.as_deref(), 56.0);
                    ui.vertical(|ui| {
                        ui.set_max_width(ui.available_width() - 40.0);
                        ui.add(egui::Label::new(theme::subtitle(&k.name)).wrap());
                    });
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Min), |ui| {
                        if theme::icon_button(ui, theme::I_CLOSE, tr("Закрити")).clicked() {
                            *act = Some(Act::Close);
                        }
                    });
                });
                let mut own = progress.has_key(&k.id);
                if ui.checkbox(&mut own, tr("У мене є цей ключ")).changed() {
                    *act = Some(Act::Own(k.id.clone(), own));
                }
                if keys::farm(&k.id).is_some() {
                    ui.label(RichText::new(theme::with_icon(theme::I_STAR, tr("для фарму"))).size(12.5).color(theme::ACCENT))
                        .on_hover_text(tr("Гравці зазвичай беруть цей ключ заради заробітку"));
                }
            });
            ui.add_space(8.0);

            theme::section(ui, theme::I_PRICES, tr("Ціни"), |ui| {
                let half = (ui.available_width() - 8.0) / 2.0;
                let opt = |v: Option<i64>| v.map_or("—".to_string(), fmt_rub);
                ui.horizontal(|ui| {
                    theme::stat(ui, half, tr("Барахолка зараз"), RichText::new(opt(k.flea)).color(GOLD));
                    theme::stat(ui, half, tr("Середня за 24 год"), RichText::new(opt(k.avg)));
                });
                if k.no_flea {
                    ui.label(theme::small(tr("На барахолці цей ключ не продається.")));
                }
                if let Some((who, p)) = &k.trader {
                    ui.label(tf!("Продати торговцю: {} · {}", who, fmt_rub(*p)));
                }
                if let Some((who, p)) = &k.buy {
                    ui.label(tf!("Купити в торговця: {} · {}", who, fmt_rub(*p)));
                }
                ui.horizontal(|ui| {
                    if ui.button(tr("Ціни й де використовується")).clicked() {
                        *act = Some(Act::Item(k.id.clone()));
                    }
                    if let Some(w) = &k.wiki {
                        ui.hyperlink_to("Wiki", w);
                    }
                });
            });
            ui.add_space(8.0);

            theme::section(ui, theme::I_MAPS, tr("Що відкриває"), |ui| {
                if let Some(n) = k.note {
                    ui.add(egui::Label::new(n.text()).wrap());
                } else if k.maps.is_empty() {
                    ui.label(theme::muted(tr("Замків на мапах tarkov.dev не знає.")));
                }
                for (i, m) in k.maps.iter().enumerate() {
                    if i > 0 {
                        ui.add_space(8.0);
                    }
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(&m.name).family(theme::semibold()));
                        if m.points.len() > 1 {
                            ui.label(theme::small(tf!("дверей: {}", m.points.len())));
                        }
                        if !m.points.is_empty() && ui.button(theme::with_icon(theme::I_MAPS, tr("На мапі"))).clicked() {
                            let pos = if let [p] = m.points[..] { Some(p) } else { None };
                            *act = Some(Act::Map { map: m.id.clone(), key: k.name.clone(), pos });
                        }
                    });
                    for (text, n) in m.places.iter().filter(|p| !p.0.is_empty()) {
                        let line = if *n > 1 { format!("{text} ×{n}") } else { text.clone() };
                        ui.add(egui::Label::new(line).wrap());
                    }
                    if !m.points.is_empty() {
                        let v = PhotoView::spots(&k.name, &m.name, &m.id, m.points.clone());
                        if v.thumb(ui, images, &maps.data, &live.metas) {
                            *act = Some(Act::Photo(v));
                        }
                    }
                }
            });
            ui.add_space(8.0);

            theme::section(ui, theme::I_QUESTS, tr("Потрібен для квестів"), |ui| {
                if k.quests.is_empty() && k.story.is_empty() {
                    ui.label(theme::muted(tr("Для квестів не потрібен")));
                }
                let mut list: Vec<&KeyQuest> = k.quests.iter().collect();
                list.sort_by_key(|t| progress.is_done(&t.id));
                for t in list {
                    let done = progress.is_done(&t.id);
                    ui.horizontal_wrapped(|ui| {
                        ui.label(if done { RichText::new(theme::I_DONE).color(GREEN) } else { theme::muted(theme::I_QUESTS) });
                        let name = RichText::new(&t.name);
                        let name = if done { name.color(theme::MUTED) } else { name };
                        if ui.link(name).on_hover_text(tr("Відкрити квест")).clicked() {
                            *act = Some(Act::Quest(t.id.clone()));
                        }
                        let mut sub = format!("{} · {}", t.trader, t.role.label());
                        if done {
                            sub.push_str(" · ");
                            sub.push_str(tr("виконано"));
                        }
                        ui.label(theme::small(sub));
                        if t.kappa {
                            ui.label(RichText::new(theme::I_STAR).color(GOLD).size(12.0)).on_hover_text(tr("Потрібен для Kappa"));
                        }
                    });
                }
                for (step, chapter, need) in &k.story {
                    let done = progress.story_done(step);
                    ui.horizontal_wrapped(|ui| {
                        ui.label(if done { RichText::new(theme::I_DONE).color(GREEN) } else { theme::muted(theme::I_BOOK) });
                        if ui.link(chapter).clicked() {
                            *act = Some(Act::Story);
                        }
                        ui.label(theme::small(format!("{} · {}", tr("сюжет"), need.label())));
                    });
                }
            });
        });
    }
}

/// Квести ключа одним рядком; `true` — є невиконані.
fn quest_line(k: &FullKey, closed: &dyn Fn(&str) -> bool, story_done: &dyn Fn(&str) -> bool) -> (String, bool) {
    if k.quests.is_empty() && k.story.is_empty() {
        return (tr("Для квестів не потрібен").to_string(), false);
    }
    let mut names: Vec<String> = Vec::new();
    let open = k.quests.iter().filter(|t| !closed(&t.id)).map(|t| t.name.clone());
    for n in open.chain(k.story.iter().filter(|s| !story_done(&s.0)).map(|s| format!("{} ({})", s.1, tr("сюжет")))) {
        if !names.contains(&n) {
            names.push(n);
        }
    }
    if names.is_empty() {
        return (tr("Квести з цим ключем уже виконано").to_string(), false);
    }
    (tf!("Квести: {}", names.join(", ")), true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::{ItemRef, Objective};

    fn lock(key: &str, x: f64) -> Lock {
        let key = ItemRef { id: key.into(), ..Default::default() };
        Lock { key: Some(key), lock_type: "door".into(), position: Some(Pos { x, y: 0.0, z: 0.0 }), ..Default::default() }
    }

    fn map(id: &str, name: &str, locks: Vec<Lock>) -> MapInfo {
        MapInfo { id: id.into(), name: id.into(), normalized_name: name.into(), locks, ..Default::default() }
    }

    #[test]
    fn doors_are_grouped_by_place_and_map() {
        let metas: Vec<MapMeta> = serde_json::from_value(serde_json::json!([
            { "key": "factory", "labels": [{ "position": [0.0, 0.0], "text": "Office" }] }
        ]))
        .unwrap();
        let maps = [
            map("day", "factory", vec![lock("k", 1.0), lock("k", 2.0), lock("k", 900.0), lock("other", 1.0)]),
            map("night", "night-factory", vec![lock("k", 1.0)]),
        ];
        let d = doors("k", &maps, &metas);
        assert_eq!(d.len(), 1, "день і ніч — та сама мапа");
        assert_eq!(d[0].name, "day / night");
        assert_eq!(d[0].points.len(), 3);
        assert_eq!(d[0].places[0].1, 2);
        assert!(d[0].places[0].0.contains("Office"));
        assert_eq!(d[0].places[1], (String::new(), 1), "далеко від назв — місце не вигадуємо");
    }

    #[test]
    fn role_of_a_key_in_a_quest() {
        let key = || Some(ItemRef { id: "k".into(), ..Default::default() });
        let task = |o: Objective| Task { objectives: vec![o], ..Default::default() };
        let open = task(Objective { required_keys: vec![Some(vec![key()])], ..Default::default() });
        let give = task(Objective { r#type: "giveItem".into(), items: vec![key()], ..Default::default() });
        let sell = task(Objective { r#type: "sellItem".into(), items: vec![key()], ..Default::default() });
        assert_eq!(role(&open, "k"), Some(Role::Open));
        assert_eq!(role(&give, "k"), Some(Role::Give));
        assert_eq!(role(&sell, "k"), None, "«продай будь-що» — не про ключ");
        assert_eq!(role(&open, "x"), None);
    }
}
