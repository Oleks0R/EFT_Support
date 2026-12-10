//! Вкладка «Мапи»: жива мапа локації та довідка.

use eframe::egui::{self, RichText};

use super::{App, GOLD, Msg, Payload, RED, Tab, map_details};
use crate::api::MapInfo;
use crate::i18n::tr;
use crate::mapview::{self, MapMeta, MapView};
use crate::store;

pub struct LiveMapState {
    metas: Vec<MapMeta>,
    loading: bool,
    error: Option<String>,
    pub view: MapView,
    show_info: bool,
}

impl Default for LiveMapState {
    fn default() -> Self {
        Self {
            metas: Vec::new(),
            loading: false,
            error: None,
            view: MapView::default(),
            show_info: false,
        }
    }
}

impl LiveMapState {
    /// Список локацій з геометрії мап — коли tarkov.dev API недоступне.
    pub fn fallback_maps(&self) -> Vec<MapInfo> {
        let mut seen = std::collections::BTreeSet::new();
        self.metas
            .iter()
            .filter(|m| seen.insert(m.key.clone()))
            .map(|m| MapInfo {
                id: m.key.clone(),
                name: m
                    .key
                    .split('-')
                    .map(|w| {
                        let mut c = w.chars();
                        c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default()
                    })
                    .collect::<Vec<_>>()
                    .join(" "),
                normalized_name: m.key.clone(),
                ..Default::default()
            })
            .collect()
    }

    pub fn apply_meta(&mut self, r: Result<Vec<MapMeta>, String>) {
        self.loading = false;
        match r {
            Ok(m) => {
                self.metas = m;
                self.error = None;
            }
            Err(e) => self.error = Some(e),
        }
    }
}

/// Найсвіжіший звіт про Goons: (назва мапи, скільки секунд тому).
pub fn latest_goons(app: &App) -> Option<(String, u64)> {
    app.goons
        .data
        .iter()
        .filter_map(|g| Some((g.map.as_ref()?.name.clone(), g.unix_secs()?)))
        .max_by_key(|(_, t)| *t)
        .map(|(name, t)| (name, store::now().saturating_sub(t)))
}

pub fn fmt_ago(secs: u64) -> String {
    match secs {
        0..60 => tr("щойно").into(),
        60..3600 => tf!("{} хв тому", secs / 60),
        3600..86400 => tf!("{} год тому", secs / 3600),
        _ => tf!("{} дн тому", secs / 86400),
    }
}

impl App {
    pub(super) fn load_map_meta(&mut self, ctx: &egui::Context, force: bool) {
        self.live.loading = true;
        let tx = self.tx.clone();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let r = mapview::load_meta(force);
            let _ = tx.send(Msg {
                tag: String::new(),
                payload: Payload::MapMeta(r),
            });
            ctx.request_repaint();
        });
    }

    pub(super) fn live_map_central(&mut self, ui: &mut egui::Ui, map: &MapInfo) {
        ui.horizontal(|ui| {
            ui.heading(RichText::new(&map.name).strong());
            ui.separator();
            ui.selectable_value(&mut self.live.show_info, false, tr("Мапа"));
            ui.selectable_value(&mut self.live.show_info, true, tr("Інформація"));
            if let Some((gmap, ago)) = latest_goons(self) {
                ui.separator();
                let here = gmap == map.name;
                let text = format!("Goons: {gmap} ({})", fmt_ago(ago));
                if here {
                    ui.colored_label(RED, RichText::new(text).strong());
                } else {
                    ui.weak(text);
                }
            }
        });

        if self.live.show_info {
            map_details(ui, map);
            return;
        }

        let Some(meta) = mapview::meta_for(&self.live.metas, map).cloned() else {
            ui.add_space(10.0);
            if self.live.loading {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(tr("Завантаження геометрії мап…"));
                });
            } else if let Some(e) = &self.live.error {
                ui.colored_label(RED, tf!("Не вдалося завантажити мапи: {}", e));
                if ui.button(tr("Спробувати ще")).clicked() {
                    let ctx = ui.ctx().clone();
                    self.load_map_meta(&ctx, true);
                }
            } else {
                ui.weak(tr("Для цієї локації немає інтерактивної мапи."));
            }
            return;
        };

        self.live.view.controls(ui, &meta);
        if map.extracts.iter().all(|e| e.position.is_none()) {
            ui.colored_label(
                GOLD,
                tr("Координати виходів ще не завантажені з tarkov.dev — натисніть «Оновити дані», коли API буде доступне."),
            );
        }

        let App {
            live,
            images,
            tasks,
            progress,
            ..
        } = self;
        let is_done = |id: &str| progress.is_done(id);
        let is_active = |id: &str| progress.is_active(id);
        let clicked = live
            .view
            .show(ui, images, &meta, map, &tasks.data, &is_done, &is_active);
        if let Some(id) = clicked {
            self.selected_task = Some(id);
            self.tab = Tab::Quests;
        }
    }

    /// Відкрити мапу у вкладці «Мапи» з точками квестів.
    pub(super) fn open_live_map(&mut self, map_id: &str) {
        self.selected_map = Some(map_id.to_string());
        self.live.show_info = false;
        self.tab = Tab::Maps;
    }
}
