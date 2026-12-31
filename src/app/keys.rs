//! Вкладка «Ключі»: які ключі брати на локацію. Оцінка луту — за контейнерами
//! біля дверей, які відкриває ключ (tarkov.dev знає, де стоять замки й контейнери).

use std::collections::{BTreeMap, HashMap};

use eframe::egui::{self, RichText};

use super::{App, GREEN, collect, fmt_rub, name_matches, theme};
use crate::api::{MapInfo, MapObject, Pos};
use crate::i18n::{fold, tr};
use crate::quests;

/// Контейнер вважається «за дверима», якщо він ближче за стільки метрів по горизонталі
/// і на тому ж поверсі.
const RADIUS: f64 = 8.0;
const FLOOR: f64 = 2.5;

#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub(super) enum KeySort {
    /// Ключі, які гравці беруть на фарм.
    #[default]
    Farm,
    Loot,
    Price,
}

/// Ключі, які гравці беруть заради заробітку, у порядку вигідності на кожній мапі.
/// Сума — середній лут за одне відкриття з raidsignal.com/best-keys (PvP, грудень 2026);
/// `None` — ключ радять гайди (timesaver.gg, eft-ammo.com), але заміру немає.
const FARM: &[(&str, Option<i64>)] = &[
    // Customs
    ("5780cf7f2459777de4559322", Some(1_451_643)), // Dorm room 314 marked key
    ("6761a6f90575f25e020816a4", Some(629_246)),   // Company director's room key
    ("664d4b0103ef2c61246afb56", Some(456_086)),   // Dorm overseer key
    // Streets of Tarkov
    ("63a3a93f8a56922e82001f5d", Some(2_207_972)), // Abandoned factory marked key
    ("64ccc25f95763a1ae376e447", Some(919_002)),   // Mysterious room marked key
    ("6582dbf0b8d7830efc45016f", Some(776_789)),   // Relaxation room key
    // Reserve
    ("5d80c62a86f7744036212b3f", Some(1_375_922)), // RB-VO marked key
    ("5ede7a8229445733cb4c18e2", Some(829_558)),   // RB-PKPM marked key
    ("5d80c60f86f77440373c4ece", Some(797_488)),   // RB-BK marked key
    ("5d80cb3886f77440556dbf09", None),            // RB-PSP1 key
    ("5d80ca9086f774403a401e40", None),            // RB-MP21 key
    ("5d95d6fa86f77424484aa5e9", None),            // RB-PSP2 key
    // Shoreline
    ("664d3ddfdda2e85aca370d75", Some(988_282)),   // Voron's hideout key
    ("5a13ef7e86f7741290491063", Some(471_315)),   // Health Resort west wing room 301 key
    ("5a13f24186f77410e57c5626", Some(464_184)),   // Health Resort east wing room 222 key
    ("5a13f35286f77413ef1436b0", Some(464_184)),   // Health Resort east wing room 226 key
    // Interchange
    ("5e42c71586f7747f245e1343", Some(687_465)),   // ULTRA medical storage key
    ("5e42c83786f7742a021fdf3c", Some(469_303)),   // Object #21WS keycard
    ("5ad5d64486f774079b080af8", Some(423_053)),   // NecrusPharm pharmacy key
    ("5e42c81886f7742a01529f57", None),            // Object #11SR keycard
    // Lighthouse
    ("664d3de85f2355673b09aed5", Some(596_174)),   // Leon's hideout key
    ("61aa5b518f5e7a39b41416e2", Some(113_533)),   // Merin car trunk key
    // Woods
    ("664d3db6db5dea2bad286955", Some(621_574)),   // Shatun's hideout key
    ("6761a6ccd9bbb27ad703c48a", Some(403_881)),   // Old house room key
    // The Lab
    ("5c1d0efb86f7744baf2e7b7b", None),            // TerraGroup Labs keycard (Red)
    ("5c1e495a86f7743109743dfb", None),            // TerraGroup Labs keycard (Violet)
    ("5c1d0f4986f7744bb01837fa", None),            // TerraGroup Labs keycard (Black)
];

/// Місце ключа у списку фарму і середній лут за відкриття.
pub(super) fn farm(id: &str) -> Option<(usize, Option<i64>)> {
    FARM.iter().position(|(k, _)| *k == id).map(|i| (i, FARM[i].1))
}

/// Рядок «Усі ключі» замість id мапи.
pub(super) const ALL: &str = "all";

/// Ключ на вибраній мапі.
#[derive(Clone)]
struct KeyRow {
    id: String,
    name: String,
    short: String,
    icon: Option<String>,
    doors: usize,
    score: f64,
    /// Контейнери поруч: (назва, скільки, вага одного), від найціннішого.
    loot: Vec<(String, usize, f64)>,
    price: Option<i64>,
    /// Скільки невиконаних квестів потребують ключ.
    quests: usize,
    /// Ключ для фарму: місце в списку й середній лут за відкриття.
    farm: Option<(usize, Option<i64>)>,
}

#[derive(Default)]
pub(super) struct KeyState {
    pub map: Option<String>,
    pub sort: KeySort,
    pub query: String,
    pub mine_only: bool,
    pub all: super::all_keys::AllKeys,
    cached_for: String,
    rows: Vec<KeyRow>,
    /// Старий кеш мап без типів контейнерів — попросили свіжі дані один раз.
    asked_refresh: bool,
}

/// Наскільки цінний контейнер: сейф і збройовий ящик — так, шухляда — ледве.
fn weight(o: &MapObject) -> f64 {
    let n = if o.normalized_name.is_empty() {
        o.label().to_lowercase().replace(' ', "-")
    } else {
        o.normalized_name.to_lowercase()
    };
    let has = |s: &str| n.contains(s);
    if has("bank-safe") {
        12.0
    } else if has("safe") {
        10.0
    } else if has("bank-cash") {
        4.0
    } else if has("weapon-box") || has("technical-supply") || has("medcase") {
        4.0
    } else if has("suitcase") || has("pc-block") || has("medical-supply") {
        3.0
    } else if has("jacket") || has("toolbox") || has("grenade") || has("ammo-box") || has("medbag") || has("cash-register") || has("ration") {
        2.0
    } else if has("duffle") || has("wooden-crate") {
        1.0
    } else if has("drawer") {
        0.5
    } else {
        // Тіла, схрони в землі та інше, що не стоїть за дверима.
        0.0
    }
}

fn near(a: &Pos, b: &Pos) -> bool {
    let (dx, dz) = (a.x - b.x, a.z - b.z);
    dx * dx + dz * dz <= RADIUS * RADIUS && (a.y - b.y).abs() <= FLOOR
}

/// Контейнери біля дверей: (назва, скільки), від найціннішого.
pub(super) fn boxes_near(map: &MapInfo, door: &Pos) -> Vec<(String, usize)> {
    let mut out: Vec<(String, usize, f64)> = Vec::new();
    for c in map.loot_containers.iter().filter(|c| c.pos().is_some_and(|p| near(&p, door))) {
        let w = weight(c);
        match out.iter_mut().find(|x| x.0 == c.label()) {
            Some(x) => x.1 += 1,
            None if w > 0.0 => out.push((c.label().to_string(), 1, w)),
            None => {}
        }
    }
    out.sort_by(|a, b| b.2.total_cmp(&a.2));
    out.into_iter().map(|(n, c, _)| (n, c)).collect()
}

/// Ключі мапи з оцінкою луту поруч з їхніми дверима.
fn score_keys(map: &MapInfo) -> Vec<KeyRow> {
    // id ключа → (ключ, дверей, індекси контейнерів поруч).
    let mut by_key: BTreeMap<String, (crate::api::ItemRef, usize, Vec<usize>)> = BTreeMap::new();
    for l in &map.locks {
        let Some(k) = &l.key else { continue };
        let e = by_key.entry(k.id.clone()).or_insert_with(|| (k.clone(), 0, Vec::new()));
        e.1 += 1;
        let Some(lp) = &l.position else { continue };
        for (i, c) in map.loot_containers.iter().enumerate() {
            if c.pos().is_some_and(|cp| near(&cp, lp)) && !e.2.contains(&i) {
                e.2.push(i);
            }
        }
    }
    by_key
        .into_values()
        .map(|(k, doors, idx)| {
            let mut kinds: HashMap<String, (usize, f64)> = HashMap::new();
            for i in idx {
                let c = &map.loot_containers[i];
                let w = weight(c);
                if w > 0.0 {
                    let e = kinds.entry(c.label().to_string()).or_insert((0, w));
                    e.0 += 1;
                }
            }
            let score = kinds.values().map(|(n, w)| *n as f64 * w).sum();
            let mut loot: Vec<_> = kinds.into_iter().map(|(name, (n, w))| (name, n, w)).collect();
            loot.sort_by(|a, b| b.2.total_cmp(&a.2).then(b.1.cmp(&a.1)));
            KeyRow {
                name: k.name,
                short: k.short_name,
                icon: k.icon_link,
                doors,
                score,
                loot,
                price: None,
                quests: 0,
                farm: farm(&k.id),
                id: k.id,
            }
        })
        .collect()
}

/// Ключі для фарму, які відкривають двері на мапі, найприбутковіші першими.
pub(super) fn farm_keys(map: &MapInfo) -> Vec<(crate::api::ItemRef, Option<i64>)> {
    let mut out: Vec<(usize, crate::api::ItemRef, Option<i64>)> = Vec::new();
    for k in map.locks.iter().filter_map(|l| l.key.as_ref()) {
        if let Some((rank, avg)) = farm(&k.id)
            && !out.iter().any(|(r, ..)| *r == rank)
        {
            out.push((rank, k.clone(), avg));
        }
    }
    out.sort_by_key(|(rank, _, avg)| (std::cmp::Reverse(avg.unwrap_or(0)), *rank));
    out.into_iter().map(|(_, k, avg)| (k, avg)).collect()
}

impl App {
    /// Відкрити опис ключа у вкладці «Ключі».
    pub(super) fn open_key(&mut self, id: String) {
        self.key_view.map = Some(ALL.into());
        self.key_view.all.selected = Some(id);
        self.tab = super::Tab::Keys;
    }

    /// Мапи, де є замки з ключами; дублікати (нічна Фабрика тощо) — окремо, як у грі.
    fn key_maps(&self) -> Vec<(String, String, usize, usize)> {
        self.maps
            .data
            .iter()
            .filter_map(|m| {
                let mut ids: Vec<&str> = m.locks.iter().filter_map(|l| l.key.as_ref().map(|k| k.id.as_str())).collect();
                ids.sort_unstable();
                ids.dedup();
                let farms = ids.iter().filter(|id| farm(id).is_some()).count();
                (!ids.is_empty()).then(|| (m.id.clone(), m.name.clone(), ids.len(), farms))
            })
            .collect()
    }

    fn keys_recompute(&mut self) {
        let Some(map_id) = self.key_view.map.clone() else { return };
        let cache = format!(
            "{map_id}|{:?}|{:?}|{:?}|{}",
            self.maps.fetched_at,
            self.items.fetched_at,
            self.tasks.fetched_at,
            self.progress.game_mode
        );
        if self.key_view.cached_for == cache {
            return;
        }
        let Some(map) = self.maps.data.iter().find(|m| m.id == map_id) else { return };
        let mut rows = score_keys(map);
        let items: HashMap<&str, &crate::api::Item> = self.items.data.iter().map(|i| (i.id.as_str(), i)).collect();
        for r in &mut rows {
            if let Some(it) = items.get(r.id.as_str()) {
                r.price = it.flea().or_else(|| it.buy_cost());
                if r.icon.is_none() {
                    r.icon = it.icon_link.clone();
                }
            }
            r.quests = self
                .tasks
                .data
                .iter()
                .filter(|t| {
                    quests::for_faction(t, &self.progress)
                        && !quests::closed(t, &self.progress)
                        && t.objectives.iter().any(|o| o.key_options().any(|opt| opt.iter().any(|k| k.id == r.id)))
                })
                .count();
        }
        self.key_view.rows = rows;
        self.key_view.cached_for = cache;
    }

    pub(super) fn keys_tab(&mut self, ui: &mut egui::Ui) {
        let maps = self.key_maps();
        if self.key_view.map.as_ref().is_none_or(|id| id != ALL && !maps.iter().any(|m| &m.0 == id)) {
            self.key_view.map = maps.iter().max_by_key(|m| (m.3, m.2)).map(|m| m.0.clone());
        }
        // Кеш мап без типів контейнерів (до v0.4.13) оцінює лише англійські назви — оновити.
        let old = self.maps.data.iter().any(|m| !m.loot_containers.is_empty())
            && self.maps.data.iter().all(|m| m.loot_containers.iter().all(|c| c.normalized_name.is_empty()));
        if old && !self.maps.loading && !self.key_view.asked_refresh {
            self.key_view.asked_refresh = true;
            let (lang, mode) = (self.progress.lang.clone(), crate::api::api_mode(&self.progress.game_mode).to_string());
            self.maps.loading = true;
            super::spawn_fetch(&self.tx, ui.ctx(), crate::api::Kind::Maps, &lang, &mode, super::Payload::Maps);
        }
        self.keys_recompute();

        let mut pick: Option<String> = None;
        egui::Panel::left("keys_maps")
            .resizable(false)
            .exact_size(200.0)
            .frame(egui::Frame::new().fill(theme::PANEL).inner_margin(egui::Margin::same(12)))
            .show(ui, |ui| {
                ui.label(theme::title(tr("Локація")));
                ui.add_space(6.0);
                egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                    let farm_mode = self.key_view.sort == KeySort::Farm;
                    let all = self.key_view.map.as_deref() == Some(ALL);
                    if theme::row(ui, all, 34.0, |ui| {
                        let text = theme::with_icon(theme::I_KEY, tr("Усі ключі"));
                        ui.label(RichText::new(text).color(if all { theme::TEXT } else { theme::MUTED }));
                    })
                    .clicked()
                    {
                        pick = Some(ALL.into());
                    }
                    ui.add_space(6.0);
                    for (id, name, n, farms) in &maps {
                        let sel = self.key_view.map.as_deref() == Some(id.as_str());
                        if theme::row(ui, sel, 34.0, |ui| {
                            ui.label(RichText::new(name).color(if sel { theme::TEXT } else { theme::MUTED }));
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                ui.label(theme::small(if farm_mode { farms.to_string() } else { n.to_string() }));
                            });
                        })
                        .clicked()
                        {
                            pick = Some(id.clone());
                        }
                    }
                });
            });
        if let Some(id) = pick {
            self.key_view.map = Some(id);
            self.keys_recompute();
        }

        if self.key_view.map.as_deref() == Some(ALL) {
            self.all_keys_body(ui);
            return;
        }
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(theme::PANEL).inner_margin(egui::Margin::same(12)))
            .show(ui, |ui| self.keys_body(ui));
    }

    fn keys_body(&mut self, ui: &mut egui::Ui) {
        if self.maps.data.is_empty() || self.key_view.map.is_none() {
            super::empty_state(ui, self.maps.loading, tr("мап"));
            return;
        }
        let st = &mut self.key_view;
        ui.horizontal(|ui| {
            theme::search(ui, &mut st.query, tr("Назва ключа…"), 260.0);
            ui.add_space(8.0);
            ui.checkbox(&mut st.mine_only, tr("Лише мої ключі"));
            ui.add_space(8.0);
            ui.label(theme::muted(tr("Сортувати:")));
            let mut sort = st.sort;
            theme::segmented(
                ui,
                &mut sort,
                &[(KeySort::Farm, tr("для фарму")), (KeySort::Loot, tr("лут поруч")), (KeySort::Price, tr("ціна ключа"))],
            );
            st.sort = sort;
        });
        let farm_mode = st.sort == KeySort::Farm;
        ui.label(theme::small(if farm_mode {
            tr("Ключі, які гравці зазвичай беруть заради заробітку. Сума — середній лут за одне відкриття за замірами raidsignal.com (PvP); «радять гайди» — ключ є в гайдах, але заміру немає. Мічені кімнати мають обмежену кількість використань.")
        } else {
            tr("Оцінка луту — за контейнерами в радіусі 8 м від дверей на тому ж поверсі: сейф і збройовий ящик важать більше, шухляда — менше. Розсипаний лут tarkov.dev не знає, тож це орієнтир, а не гарантія.")
        }));
        ui.add_space(6.0);

        let q = fold(st.query.trim());
        let progress = &self.progress;
        let alt = &self.alt_items;
        let mut rows: Vec<&KeyRow> = st
            .rows
            .iter()
            .filter(|r| q.is_empty() || name_matches(&q, &r.id, &r.name, &r.short, alt))
            .filter(|r| !st.mine_only || progress.has_key(&r.id))
            .filter(|r| !farm_mode || r.farm.is_some())
            .collect();
        match st.sort {
            KeySort::Farm => rows.sort_by_key(|r| r.farm.map_or((true, 0, usize::MAX), |(i, v)| (v.is_none(), -v.unwrap_or(0), i))),
            KeySort::Loot => rows.sort_by(|a, b| b.score.total_cmp(&a.score)),
            KeySort::Price => rows.sort_by_key(|r| std::cmp::Reverse(r.price.unwrap_or(0))),
        }
        let best = st.rows.iter().map(|r| r.score).fold(0.0, f64::max).max(1.0);

        ui.label(theme::small(tf!("Ключів: {}", rows.len())));
        if rows.is_empty() {
            if farm_mode && q.is_empty() && !st.mine_only {
                theme::empty(
                    ui,
                    theme::I_KEY,
                    tr("Ключів для фарму тут немає"),
                    tr("На цю локацію зазвичай не беруть ключі заради заробітку. Перемкніть на «лут поруч», щоб побачити всі ключі."),
                );
            } else {
                theme::empty(ui, theme::I_SEARCH, tr("Нічого не знайдено"), tr("Спробуйте іншу назву або зніміть фільтри."));
            }
            return;
        }

        let images = &mut self.images;
        let map_id = st.map.clone().unwrap_or_default();
        let mut open_item: Option<String> = None;
        let mut show: Option<String> = None;
        let mut own: Option<(String, bool)> = None;
        egui::ScrollArea::vertical().auto_shrink([false, false]).show_rows(ui, 76.0, rows.len(), |ui, range| {
            ui.spacing_mut().item_spacing.y = 4.0;
            for r in &rows[range] {
                let has = progress.has_key(&r.id);
                theme::row(ui, false, 76.0, |ui| {
                    collect::icon(images, ui, r.icon.as_deref(), 44.0);
                    let right_w = 200.0;
                    let mid_w = (ui.available_width() - right_w - 16.0).max(200.0);
                    ui.allocate_ui(egui::vec2(mid_w, 72.0), |ui| {
                        ui.vertical(|ui| {
                            ui.spacing_mut().item_spacing.y = 2.0;
                            ui.horizontal(|ui| {
                                if ui.link(RichText::new(&r.name).family(theme::semibold())).on_hover_text(tr("Відкрити картку ключа")).clicked() {
                                    open_item = Some(r.id.clone());
                                }
                                if has {
                                    ui.label(RichText::new(theme::with_icon(theme::I_DONE, tr("є"))).size(12.0).color(GREEN));
                                }
                                if !farm_mode && r.farm.is_some() {
                                    ui.label(RichText::new(theme::with_icon(theme::I_STAR, tr("для фарму"))).size(12.0).color(theme::ACCENT))
                                        .on_hover_text(tr("Гравці зазвичай беруть цей ключ заради заробітку"));
                                }
                            });
                            let mut sub = tf!("дверей: {}", r.doors);
                            if r.quests > 0 {
                                sub.push_str(" · ");
                                sub.push_str(&tf!("потрібен для квестів: {}", r.quests));
                            }
                            ui.label(theme::small(sub));
                            // Цінність кімнат для фарму — у розсипаному луті, а не в контейнерах біля дверей.
                            if farm_mode {
                                return;
                            }
                            let loot = if r.loot.is_empty() {
                                tr("Цінних контейнерів поруч не видно").to_string()
                            } else {
                                r.loot.iter().take(5).map(|(n, c, _)| format!("{c}× {n}")).collect::<Vec<_>>().join(" · ")
                            };
                            ui.label(RichText::new(loot).size(12.0).color(theme::TEXT));
                        });
                    });
                    ui.with_layout(egui::Layout::top_down(egui::Align::Max), |ui| {
                        ui.spacing_mut().item_spacing.y = 2.0;
                        if farm_mode {
                            match r.farm.and_then(|f| f.1) {
                                Some(v) => {
                                    ui.label(RichText::new(format!("≈ {}", fmt_rub(v))).size(16.0).family(theme::semibold()).color(GREEN))
                                        .on_hover_text(tr("Середній лут за одне відкриття (raidsignal.com, PvP)"));
                                }
                                None => {
                                    ui.label(RichText::new(tr("радять гайди")).size(14.0).family(theme::semibold()).color(theme::ACCENT))
                                        .on_hover_text(tr("Ключ є в гайдах для заробітку, але заміру луту немає"));
                                }
                            }
                        } else {
                            let frac = (r.score / best).clamp(0.0, 1.0);
                            let col = if frac >= 0.6 { GREEN } else if frac >= 0.3 { theme::ACCENT } else { theme::MUTED };
                            ui.label(RichText::new(tf!("лут {}", r.score.round() as i64)).size(16.0).family(theme::semibold()).color(col))
                                .on_hover_text(tr("Сума ваг контейнерів поруч з дверима"));
                        }
                        ui.label(theme::small(match r.price {
                            Some(p) => tf!("ключ {}", fmt_rub(p)),
                            None => tr("ключ без ціни").to_string(),
                        }));
                        ui.horizontal(|ui| {
                            if ui.small_button(theme::with_icon(theme::I_MAPS, tr("На мапі"))).clicked() {
                                show = Some(r.name.clone());
                            }
                            let mut on = has;
                            if ui.checkbox(&mut on, tr("є")).on_hover_text(tr("У мене є цей ключ")).changed() {
                                own = Some((r.id.clone(), on));
                            }
                        });
                    });
                });
            }
        });
        if let Some(id) = open_item {
            self.key_view.all.selected = Some(id);
            self.key_view.query.clear();
            self.key_view.mine_only = false;
            self.key_view.map = Some(ALL.into());
        }
        if let Some((id, on)) = own {
            self.progress.set_key(&id, on);
            self.progress.save();
        }
        if let Some(name) = show {
            self.live.view.search = name;
            self.live.view.shown.insert(crate::mapview::LayerKind::Lock);
            self.open_live_map(&map_id);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::{ItemRef, Lock};

    fn obj(kind: &str, x: f64, y: f64) -> MapObject {
        MapObject { name: kind.into(), normalized_name: kind.into(), position: Some(Pos { x, y, z: 0.0 }), ..Default::default() }
    }

    #[test]
    fn counts_only_containers_behind_the_door() {
        let key = ItemRef { id: "k".into(), name: "Key".into(), ..Default::default() };
        let map = MapInfo {
            locks: vec![Lock { key: Some(key), position: Some(Pos { x: 0.0, y: 0.0, z: 0.0 }), ..Default::default() }],
            loot_containers: vec![
                obj("safe", 3.0, 0.0),
                obj("weapon-box", 0.0, 1.0),
                obj("drawer", 30.0, 0.0),        // далеко
                obj("weapon-box", 2.0, 6.0),     // інший поверх
                obj("dead-scav", 1.0, 0.0),      // не рахується
            ],
            ..Default::default()
        };
        let rows = score_keys(&map);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].doors, 1);
        assert_eq!(rows[0].score, 14.0);
        assert_eq!(rows[0].loot[0].0, "safe", "найцінніше першим");
    }
}