//! Інтерактивна мапа локації: тайли (вид зверху) або SVG з поверхами, виходи, переходи, точки квестів.
//!
//! Геометрія мап (зображення та перетворення координат) береться з відкритого репозиторію tarkov.dev:
//! https://github.com/the-hideout/tarkov-dev/blob/main/src/data/maps.json

use eframe::egui::{self, Color32, Pos2, Rect, RichText, Sense, Stroke, Vec2};
use serde::{Deserialize, Serialize};

use crate::api::{MapInfo, Pos, Task};
use crate::i18n::tr;
use crate::images::ImageCache;
use crate::store::{self, Cached};

pub const META_URL: &str =
    "https://raw.githubusercontent.com/the-hideout/tarkov-dev/main/src/data/maps.json";
const META_FILE: &str = "cache_mapmeta.json";

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Layer {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub svg_layer: Option<String>,
    #[serde(default)]
    pub tile_path: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MapMeta {
    pub key: String,
    #[serde(default)]
    pub projection: String,
    #[serde(default)]
    pub transform: Vec<f64>,
    #[serde(default)]
    pub coordinate_rotation: f64,
    #[serde(default)]
    pub bounds: Vec<Vec<f64>>,
    #[serde(default)]
    pub svg_path: Option<String>,
    #[serde(default)]
    pub svg_layer: Option<String>,
    #[serde(default)]
    pub tile_path: Option<String>,
    #[serde(default)]
    pub tile_size: Option<f64>,
    #[serde(default)]
    pub min_zoom: Option<i32>,
    #[serde(default)]
    pub max_zoom: Option<i32>,
    #[serde(default)]
    pub layers: Vec<Layer>,
    #[serde(default)]
    pub labels: Vec<PlaceLabel>,
}

/// Число, яке в maps.json іноді записане рядком ("6").
fn lenient<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<f64>, D::Error> {
    let v = Option::<serde_json::Value>::deserialize(d)?;
    Ok(v.and_then(|v| v.as_f64().or_else(|| v.as_str().and_then(|s| s.trim().parse().ok()))))
}

/// Назва району на мапі; `position` = [x, z(, y)].
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct PlaceLabel {
    #[serde(default)]
    pub position: Vec<f64>,
    #[serde(default)]
    pub text: String,
    #[serde(default, deserialize_with = "lenient")]
    pub rotation: Option<f64>,
    #[serde(default, deserialize_with = "lenient")]
    pub size: Option<f64>,
}

#[derive(Debug, Clone, Deserialize)]
struct MapGroup {
    #[serde(default)]
    maps: Vec<MapMeta>,
}

impl MapMeta {
    /// Ігрові координати → площина мапи (як CRS Leaflet на tarkov.dev, масштаб zoom 0).
    pub fn project(&self, p: Pos) -> Vec2 {
        let (lat, lng) = (p.z, p.x);
        let r = self.coordinate_rotation.to_radians();
        let (c, s) = (r.cos(), r.sin());
        let x = lng * c - lat * s;
        let y = lng * s + lat * c;
        let t = |i: usize, d: f64| self.transform.get(i).copied().unwrap_or(d);
        let (a, b, cc, d) = (t(0, 1.0), t(1, 0.0), -t(2, 1.0), t(3, 0.0));
        Vec2::new((a * x + b) as f32, (cc * y + d) as f32)
    }

    /// Прямокутник зображення на площині мапи.
    pub fn image_rect(&self) -> Option<Rect> {
        if self.bounds.len() < 2 || self.bounds[0].len() < 2 || self.bounds[1].len() < 2 {
            return None;
        }
        // У maps.json межі записані як [x, z] (див. getBounds на tarkov.dev).
        let corner = |b: &Vec<f64>| self.project(Pos { x: b[0], y: 0.0, z: b[1] });
        let (p1, p2) = (corner(&self.bounds[0]), corner(&self.bounds[1]));
        Some(Rect::from_two_pos(p1.to_pos2(), p2.to_pos2()))
    }

    fn tile_size(&self) -> f32 {
        self.tile_size.unwrap_or(256.0) as f32
    }
}

/// Метадані мап: з кешу або з GitHub (оновлюються раз на тиждень).
pub fn load_meta(force: bool) -> Result<Vec<MapMeta>, String> {
    if !force
        && let Some(c) = store::load_json::<Cached<Vec<MapMeta>>>(META_FILE)
        && store::now().saturating_sub(c.fetched_at) < 7 * 86400
    {
        return Ok(c.data);
    }
    let fetched = (|| -> Result<Vec<MapMeta>, String> {
        let client = reqwest::blocking::Client::builder()
            .timeout(std::time::Duration::from_secs(30))
            .user_agent(concat!("eft-helper/", env!("CARGO_PKG_VERSION")))
            .build()
            .map_err(|e| e.to_string())?;
        let text = client
            .get(META_URL)
            .send()
            .and_then(|r| r.text())
            .map_err(|e| tf!("мережа: {}", e))?;
        let groups: Vec<MapGroup> =
            serde_json::from_str(&text).map_err(|e| tf!("розбір {}: {}", "maps.json", e))?;
        Ok(groups
            .into_iter()
            .flat_map(|g| g.maps)
            .filter(|m| m.projection == "interactive")
            .collect())
    })();
    match fetched {
        Ok(data) => {
            store::save_json(META_FILE, &Cached { fetched_at: store::now(), data: data.clone() });
            Ok(data)
        }
        // Мережа недоступна — використовуємо навіть застарілий кеш.
        Err(e) => store::load_json::<Cached<Vec<MapMeta>>>(META_FILE)
            .map(|c| c.data)
            .ok_or(e),
    }
}

/// Пошук метаданих для мапи з API (night-factory → factory, ground-zero-21 → ground-zero).
pub fn meta_for<'a>(metas: &'a [MapMeta], map: &MapInfo) -> Option<&'a MapMeta> {
    let n = map.normalized_name.as_str();
    metas.iter().find(|m| m.key == n).or_else(|| {
        metas
            .iter()
            .filter(|m| n.contains(m.key.as_str()))
            .max_by_key(|m| m.key.len())
    })
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum QuestPoints {
    Mine,
    AllOpen,
    Off,
}

pub struct MapView {
    map_id: String,
    zoom: f32,
    center: Vec2,
    fitted: bool,
    /// Обраний поверх (індекс у `layers`), `None` — земля.
    pub layer: Option<usize>,
    pub use_svg: bool,
    pub show_pmc: bool,
    pub show_scav: bool,
    pub show_shared: bool,
    pub show_transits: bool,
    pub quest_points: QuestPoints,
    pub show_labels: bool,
}

impl Default for MapView {
    fn default() -> Self {
        Self {
            map_id: String::new(),
            zoom: 1.0,
            center: Vec2::ZERO,
            fitted: false,
            layer: None,
            use_svg: false,
            show_pmc: true,
            show_scav: true,
            show_shared: true,
            show_transits: true,
            quest_points: QuestPoints::Mine,
            show_labels: true,
        }
    }
}

/// Маркер на мапі.
struct Marker {
    pos: Vec2,
    color: Color32,
    label: String,
    detail: String,
    task_id: Option<String>,
    diamond: bool,
}

const PMC: Color32 = Color32::from_rgb(90, 200, 110);
const SCAV: Color32 = Color32::from_rgb(235, 170, 60);
const SHARED: Color32 = Color32::from_rgb(90, 170, 240);
const TRANSIT: Color32 = Color32::from_rgb(190, 120, 240);
const QUEST: Color32 = Color32::from_rgb(240, 80, 80);

impl MapView {
    /// Панель налаштувань шарів.
    pub fn controls(&mut self, ui: &mut egui::Ui, meta: &MapMeta) {
        ui.horizontal_wrapped(|ui| {
            let has_tiles = meta.tile_path.is_some();
            let has_svg = meta.svg_path.is_some();
            if has_tiles && has_svg {
                ui.selectable_value(&mut self.use_svg, false, tr("Вид зверху"));
                ui.selectable_value(&mut self.use_svg, true, tr("Схема"));
                ui.separator();
            }
            if !meta.layers.is_empty() {
                ui.label(tr("Поверх:"));
                ui.selectable_value(&mut self.layer, None, tr("Земля"));
                for (i, l) in meta.layers.iter().enumerate() {
                    if !l.name.is_empty() {
                        ui.selectable_value(&mut self.layer, Some(i), &l.name);
                    }
                }
                ui.separator();
            }
            ui.checkbox(&mut self.show_pmc, RichText::new(tr("Виходи ЧВК")).color(PMC));
            ui.checkbox(&mut self.show_scav, RichText::new(tr("Виходи Дикого")).color(SCAV));
            ui.checkbox(&mut self.show_shared, RichText::new(tr("Спільні")).color(SHARED));
            ui.checkbox(&mut self.show_transits, RichText::new(tr("Переходи")).color(TRANSIT));
            ui.separator();
            ui.label(RichText::new(tr("Квести:")).color(QUEST));
            ui.selectable_value(&mut self.quest_points, QuestPoints::Mine, tr("мої прийняті"));
            ui.selectable_value(&mut self.quest_points, QuestPoints::AllOpen, tr("усі невиконані"));
            ui.selectable_value(&mut self.quest_points, QuestPoints::Off, tr("сховати"));
            ui.separator();
            ui.checkbox(&mut self.show_labels, tr("Підписи"));
            if ui.button(tr("Вмістити")).clicked() {
                self.fitted = false;
            }
        });
    }

    /// Малює мапу; повертає id квесту, якщо клікнули по його точці.
    #[allow(clippy::too_many_arguments)]
    pub fn show(
        &mut self,
        ui: &mut egui::Ui,
        images: &mut ImageCache,
        meta: &MapMeta,
        map: &MapInfo,
        tasks: &[Task],
        is_done: &dyn Fn(&str) -> bool,
        is_active: &dyn Fn(&str) -> bool,
    ) -> Option<String> {
        if self.map_id != map.id {
            self.map_id = map.id.clone();
            self.fitted = false;
            self.layer = None;
            self.use_svg = meta.tile_path.is_none();
        }
        if meta.tile_path.is_none() {
            self.use_svg = true;
        }
        if meta.svg_path.is_none() {
            self.use_svg = false;
        }

        let (resp, painter) = ui.allocate_painter(ui.available_size(), Sense::click_and_drag());
        let rect = resp.rect;
        let painter = painter.with_clip_rect(rect);
        painter.rect_filled(rect, 0.0, Color32::from_rgb(18, 20, 24));

        let img_rect = meta.image_rect().unwrap_or(Rect::from_min_size(Pos2::ZERO, Vec2::splat(256.0)));
        if !self.fitted && rect.width() > 10.0 {
            self.zoom = (rect.width() / img_rect.width()).min(rect.height() / img_rect.height()) * 0.95;
            self.center = img_rect.center().to_vec2();
            self.fitted = true;
        }

        // Панорамування та масштаб.
        if resp.dragged() {
            self.center -= resp.drag_delta() / self.zoom;
        }
        if let Some(hover) = resp.hover_pos() {
            let scroll = ui.input(|i| i.smooth_scroll_delta.y);
            let pinch = ui.input(|i| i.zoom_delta());
            let factor = (scroll * 0.0025).exp() * pinch;
            if (factor - 1.0).abs() > 1e-4 {
                let before = self.to_world(rect, hover);
                self.zoom = (self.zoom * factor).clamp(0.2, 400.0);
                self.center = before - (hover - rect.center()) / self.zoom;
            }
        }

        // Підкладка.
        if self.use_svg {
            self.draw_svg(&painter, rect, images, meta, img_rect);
        } else {
            self.draw_tiles(&painter, rect, images, meta);
        }

        // Назви районів.
        if self.show_labels {
            for l in &meta.labels {
                if l.position.len() < 2 || l.text.is_empty() {
                    continue;
                }
                let p = self.to_screen(rect, meta.project(Pos { x: l.position[0], y: 0.0, z: l.position[1] }));
                if !rect.contains(p) {
                    continue;
                }
                let size = (11.0 + self.zoom.log2().max(0.0) * 2.0) * (l.size.unwrap_or(100.0) as f32 / 100.0).clamp(0.6, 1.6);
                for (d, c) in [(Vec2::new(1.0, 1.0), Color32::BLACK), (Vec2::ZERO, Color32::from_rgb(235, 225, 190))] {
                    painter.text(
                        p + d,
                        egui::Align2::CENTER_CENTER,
                        &l.text,
                        egui::FontId::proportional(size.min(26.0)),
                        c,
                    );
                }
            }
        }

        // Маркери.
        let markers = self.collect_markers(meta, map, tasks, is_done, is_active);
        let hover = resp.hover_pos();
        let mut hovered: Option<&Marker> = None;
        let mut best = 12.0f32;
        for m in &markers {
            let p = self.to_screen(rect, m.pos);
            if !rect.expand(20.0).contains(p) {
                continue;
            }
            let r = 6.0;
            if m.diamond {
                let pts = vec![
                    p + Vec2::new(0.0, -r - 1.0),
                    p + Vec2::new(r + 1.0, 0.0),
                    p + Vec2::new(0.0, r + 1.0),
                    p + Vec2::new(-r - 1.0, 0.0),
                ];
                painter.add(egui::Shape::convex_polygon(pts, m.color, Stroke::new(1.5, Color32::BLACK)));
            } else {
                painter.circle(p, r, m.color, Stroke::new(1.5, Color32::BLACK));
            }
            if self.show_labels && !m.diamond && self.zoom > 1.2 {
                painter.text(
                    p + Vec2::new(9.0, 0.0),
                    egui::Align2::LEFT_CENTER,
                    &m.label,
                    egui::FontId::proportional(13.0),
                    Color32::WHITE,
                );
            }
            if let Some(h) = hover {
                let d = h.distance(p);
                if d < best {
                    best = d;
                    hovered = Some(m);
                }
            }
        }

        let mut clicked = None;
        if let Some(m) = hovered {
            let label = m.label.clone();
            let detail = m.detail.clone();
            let has_task = m.task_id.is_some();
            resp.clone().on_hover_ui_at_pointer(|ui| {
                ui.label(RichText::new(&label).strong());
                if !detail.is_empty() {
                    ui.label(&detail);
                }
                if has_task {
                    ui.weak(tr("Клік — відкрити квест"));
                }
            });
            if resp.clicked() {
                clicked = m.task_id.clone();
            }
        }

        painter.text(
            rect.left_bottom() + Vec2::new(8.0, -8.0),
            egui::Align2::LEFT_BOTTOM,
            tr("Коліщатко — масштаб, перетягування — рух. Мапи: tarkov.dev"),
            egui::FontId::proportional(12.0),
            Color32::from_gray(150),
        );
        clicked
    }

    fn to_screen(&self, rect: Rect, w: Vec2) -> Pos2 {
        rect.center() + (w - self.center) * self.zoom
    }

    fn to_world(&self, rect: Rect, s: Pos2) -> Vec2 {
        self.center + (s - rect.center()) / self.zoom
    }

    fn draw_tiles(&self, painter: &egui::Painter, rect: Rect, images: &mut ImageCache, meta: &MapMeta) {
        let Some(base) = &meta.tile_path else { return };
        let min_z = meta.min_zoom.unwrap_or(0).max(0);
        let max_z = meta.max_zoom.unwrap_or(5).max(min_z);
        let z = (self.zoom.max(0.01).log2().round() as i32).clamp(min_z, max_z);
        let mut paths = vec![base.clone()];
        if let Some(l) = self.layer.and_then(|i| meta.layers.get(i))
            && let Some(tp) = &l.tile_path
        {
            paths.push(tp.clone());
        }
        let ts = meta.tile_size();
        let units = ts / 2f32.powi(z); // скільки одиниць мапи в одному тайлі
        let tl = self.to_world(rect, rect.min);
        let br = self.to_world(rect, rect.max);
        let n = 2i32.pow(z as u32).max(1) * 4; // межа індексів (з запасом)
        let x0 = ((tl.x / units).floor() as i32).max(0);
        let x1 = ((br.x / units).floor() as i32).min(n);
        let y0 = ((tl.y / units).floor() as i32).max(0);
        let y1 = ((br.y / units).floor() as i32).min(n);
        if (x1 - x0 + 1) * (y1 - y0 + 1) > 600 {
            return;
        }
        for path in &paths {
            for ty in y0..=y1 {
                for tx in x0..=x1 {
                    let wmin = Vec2::new(tx as f32 * units, ty as f32 * units);
                    let srect = Rect::from_min_max(
                        self.to_screen(rect, wmin),
                        self.to_screen(rect, wmin + Vec2::splat(units)),
                    );
                    let url = tile_url(path, z, tx, ty);
                    if let Some(tex) = images.get(&url) {
                        painter.image(tex.id(), srect, full_uv(), Color32::WHITE);
                    } else {
                        // Поки тайл вантажиться — показуємо збільшений батьківський.
                        draw_parent(painter, images, path, z, tx, ty, srect, min_z);
                    }
                }
            }
        }
    }

    fn draw_svg(
        &self,
        painter: &egui::Painter,
        rect: Rect,
        images: &mut ImageCache,
        meta: &MapMeta,
        img_rect: Rect,
    ) {
        let Some(url) = &meta.svg_path else { return };
        let hide: Vec<String> = meta
            .layers
            .iter()
            .enumerate()
            .filter(|(i, _)| Some(*i) != self.layer)
            .filter_map(|(_, l)| l.svg_layer.clone())
            .filter(|s| !s.is_empty())
            .collect();
        let srect = Rect::from_min_max(
            self.to_screen(rect, img_rect.min.to_vec2()),
            self.to_screen(rect, img_rect.max.to_vec2()),
        );
        match images.get_svg(url, &hide) {
            Some(tex) => {
                painter.image(tex.id(), srect, full_uv(), Color32::WHITE);
            }
            None => {
                painter.text(
                    rect.center(),
                    egui::Align2::CENTER_CENTER,
                    tr("Завантаження мапи…"),
                    egui::FontId::proportional(18.0),
                    Color32::GRAY,
                );
            }
        }
    }

    fn collect_markers(
        &self,
        meta: &MapMeta,
        map: &MapInfo,
        tasks: &[Task],
        is_done: &dyn Fn(&str) -> bool,
        is_active: &dyn Fn(&str) -> bool,
    ) -> Vec<Marker> {
        let mut out = Vec::new();
        for e in &map.extracts {
            let Some(p) = e.position else { continue };
            let (show, color, who) = match e.faction.to_lowercase().as_str() {
                "pmc" => (self.show_pmc, PMC, tr("ЧВК")),
                "scav" => (self.show_scav, SCAV, tr("Дикий")),
                _ => (self.show_shared, SHARED, tr("Спільний")),
            };
            if show {
                out.push(Marker {
                    pos: meta.project(p),
                    color,
                    label: e.name.clone(),
                    detail: tf!("Вихід: {}", who),
                    task_id: None,
                    diamond: false,
                });
            }
        }
        if self.show_transits {
            for t in &map.transits {
                let Some(p) = t.position else { continue };
                out.push(Marker {
                    pos: meta.project(p),
                    color: TRANSIT,
                    label: if t.description.is_empty() { tr("Перехід").into() } else { t.description.clone() },
                    detail: tr("Перехід на іншу локацію").into(),
                    task_id: None,
                    diamond: false,
                });
            }
        }
        if self.quest_points != QuestPoints::Off {
            for task in tasks {
                if is_done(&task.id) {
                    continue;
                }
                if self.quest_points == QuestPoints::Mine && !is_active(&task.id) {
                    continue;
                }
                for o in &task.objectives {
                    for p in o.points_on(&map.id) {
                        out.push(Marker {
                            pos: meta.project(p),
                            color: QUEST,
                            label: task.name.clone(),
                            detail: o.description.clone(),
                            task_id: Some(task.id.clone()),
                            diamond: true,
                        });
                    }
                }
            }
        }
        out
    }
}

fn tile_url(path: &str, z: i32, x: i32, y: i32) -> String {
    path.replace("{z}", &z.to_string())
        .replace("{x}", &x.to_string())
        .replace("{y}", &y.to_string())
}

fn full_uv() -> Rect {
    Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0))
}

#[allow(clippy::too_many_arguments)]
fn draw_parent(
    painter: &egui::Painter,
    images: &ImageCache,
    path: &str,
    z: i32,
    tx: i32,
    ty: i32,
    srect: Rect,
    min_z: i32,
) {
    let mut level = 1;
    while z - level >= min_z && level <= 4 {
        let f = 2i32.pow(level as u32);
        let (px, py) = (tx.div_euclid(f), ty.div_euclid(f));
        if let Some(tex) = images.peek(&tile_url(path, z - level, px, py)) {
            let (sx, sy) = (tx.rem_euclid(f) as f32 / f as f32, ty.rem_euclid(f) as f32 / f as f32);
            let s = 1.0 / f as f32;
            let uv = Rect::from_min_size(Pos2::new(sx, sy), Vec2::splat(s));
            painter.image(tex.id(), srect, uv, Color32::WHITE);
            return;
        }
        level += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn customs_projection_inside_image() {
        let m = MapMeta {
            key: "customs".into(),
            projection: "interactive".into(),
            transform: vec![0.239, 168.65, 0.239, 136.35],
            coordinate_rotation: 180.0,
            bounds: vec![vec![698.0, -307.0], vec![-372.0, 237.0]],
            labels: vec![],
            ..Default::default()
        };
        let r = m.image_rect().unwrap();
        // Центр локації (0,0) лежить усередині зображення.
        assert!(r.contains(m.project(Pos::default()).to_pos2()));
        assert!(r.width() > 100.0 && r.height() > 100.0);
    }
}
