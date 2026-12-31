//! Інтерактивна мапа локації: тайли (вид зверху) або SVG з поверхами, виходи, переходи, точки квестів.
//!
//! Геометрія мап (зображення та перетворення координат) береться з відкритого репозиторію tarkov.dev:
//! https://github.com/the-hideout/tarkov-dev/blob/main/src/data/maps.json

use eframe::egui::{self, Color32, Pos2, Rect, RichText, Sense, Stroke, Vec2};
use serde::{Deserialize, Serialize};

use crate::api::{MapInfo, Pos, Task};
use crate::i18n::tr;
use crate::images::ImageCache;
use crate::mapicons::{Icons, LootKind, MapIcon};
use crate::store::{self, Cached};

pub const META_URL: &str =
    "https://raw.githubusercontent.com/the-hideout/tarkov-dev/main/src/data/maps.json";
// v2: з межами поверхів (extents).
const META_FILE: &str = "cache_mapmeta_v2.json";

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Layer {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub svg_layer: Option<String>,
    #[serde(default)]
    pub tile_path: Option<String>,
    /// Де цей поверх: діапазон висот і прямокутники `[[x, z], [x, z], "назва"]`.
    #[serde(default)]
    pub extents: Vec<Extent>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Extent {
    #[serde(default)]
    pub height: Vec<f64>,
    #[serde(default)]
    pub bounds: serde_json::Value,
}

impl Extent {
    fn contains(&self, p: Pos) -> bool {
        if self.height.len() >= 2 && !(self.height[0]..=self.height[1]).contains(&p.y) {
            return false;
        }
        let Some(rects) = self.bounds.as_array() else { return true };
        rects.iter().any(|r| {
            let c = |i: usize| -> Option<(f64, f64)> {
                let a = r.get(i)?.as_array()?;
                Some((a.first()?.as_f64()?, a.get(1)?.as_f64()?))
            };
            match (c(0), c(1)) {
                (Some((x1, z1)), Some((x2, z2))) => {
                    (x1.min(x2)..=x1.max(x2)).contains(&p.x) && (z1.min(z2)..=z1.max(z2)).contains(&p.z)
                }
                _ => false,
            }
        })
    }
}

impl Layer {
    pub fn contains(&self, p: Pos) -> bool {
        self.extents.iter().any(|e| e.contains(p))
    }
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

    /// Поверх, на якому лежить точка; `None` — основний рівень.
    pub fn floor_of(&self, p: Pos) -> Option<usize> {
        self.layers.iter().position(|l| l.contains(p))
    }

    /// Які групи SVG сховати, щоб лишився тільки цей поверх; `None` — поверху на схемі немає.
    fn only_floor(&self, layer: usize) -> Option<Vec<String>> {
        self.layers.get(layer)?.svg_layer.as_ref().filter(|s| !s.is_empty())?;
        let mut hide = self.svg_hidden(Some(layer));
        hide.push(self.svg_layer.clone()?);
        Some(hide)
    }

    /// Групи SVG усіх поверхів, крім `keep`.
    fn svg_hidden(&self, keep: Option<usize>) -> Vec<String> {
        self.layers
            .iter()
            .enumerate()
            .filter(|(i, _)| Some(*i) != keep)
            .filter_map(|(_, l)| l.svg_layer.clone())
            .filter(|s| !s.is_empty())
            .collect()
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

#[derive(Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum QuestPoints {
    /// Лише прийняті квести.
    Mine,
    /// Прийняті й ті, що можна взяти.
    Available,
}

/// Шари мапи, які можна вмикати.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug, serde::Serialize, serde::Deserialize)]
pub enum LayerKind {
    ExitPmc,
    ExitScav,
    ExitShared,
    Transit,
    Switch,
    SpawnPmc,
    SpawnScav,
    Quest,
    Lock,
    Hazard,
    Stationary,
    Btr,
    BtrRoute,
    Loot,
}

impl LayerKind {
    pub fn label(self) -> &'static str {
        match self {
            LayerKind::ExitPmc => tr("Виходи ЧВК"),
            LayerKind::ExitScav => tr("Виходи Дикого"),
            LayerKind::ExitShared => tr("Спільні виходи"),
            LayerKind::Transit => tr("Переходи"),
            LayerKind::Switch => tr("Рубильники"),
            LayerKind::SpawnPmc => tr("Спавни ЧВК"),
            LayerKind::SpawnScav => tr("Спавни диких"),
            LayerKind::Quest => tr("Точки квестів"),
            LayerKind::Lock => tr("Замкнені двері"),
            LayerKind::Hazard => tr("Мінні поля й снайпери"),
            LayerKind::Stationary => tr("Стаціонарна зброя"),
            LayerKind::Btr => tr("Зупинки БТР"),
            LayerKind::BtrRoute => tr("Маршрут БТР"),
            LayerKind::Loot => tr("Контейнери з лутом"),
        }
    }

    /// Хто виходить: для пошуку умов. `None` — це не вихід.
    fn exit_side(self) -> Option<&'static str> {
        match self {
            LayerKind::ExitPmc => Some("pmc"),
            LayerKind::ExitScav => Some("scav"),
            LayerKind::ExitShared => Some("shared"),
            LayerKind::Transit => Some("transit"),
            _ => None,
        }
    }

    /// Підпис сторони у віконці виходу.
    fn exit_label(self) -> &'static str {
        match self {
            LayerKind::ExitPmc => tr("ЧВК"),
            LayerKind::ExitScav => tr("Дикий"),
            LayerKind::Transit => tr("Перехід"),
            _ => tr("Вихід"),
        }
    }

    pub fn color(self) -> Color32 {
        match self {
            LayerKind::ExitPmc | LayerKind::SpawnPmc => PMC,
            LayerKind::ExitScav | LayerKind::SpawnScav => SCAV,
            LayerKind::ExitShared => SHARED,
            LayerKind::Transit => TRANSIT,
            LayerKind::Switch => Color32::from_rgb(250, 220, 80),
            LayerKind::Quest => QUEST,
            LayerKind::Lock => Color32::from_rgb(226, 190, 102),
            LayerKind::Hazard => Color32::from_rgb(230, 70, 60),
            LayerKind::Stationary => Color32::from_rgb(170, 175, 185),
            LayerKind::Btr | LayerKind::BtrRoute => Color32::from_rgb(90, 215, 225),
            LayerKind::Loot => Color32::from_rgb(150, 140, 120),
        }
    }

    /// Групи для бічної панелі.
    pub fn groups() -> [(&'static str, &'static [LayerKind]); 6] {
        use LayerKind::*;
        [
            (tr("Виходи й переходи"), &[ExitPmc, ExitScav, ExitShared, Transit, Switch]),
            (tr("Спавни"), &[SpawnPmc, SpawnScav]),
            (tr("Завдання"), &[Quest]),
            (tr("Ключі"), &[Lock]),
            (tr("БТР"), &[Btr, BtrRoute]),
            (tr("Інше"), &[Hazard, Stationary, Loot]),
        ]
    }

    fn icon(self) -> MapIcon {
        match self {
            LayerKind::ExitPmc | LayerKind::ExitScav | LayerKind::ExitShared => MapIcon::Exit,
            LayerKind::Transit => MapIcon::Transit,
            LayerKind::SpawnPmc | LayerKind::SpawnScav => MapIcon::Spawn,
            LayerKind::Quest => MapIcon::Quest,
            LayerKind::Lock => MapIcon::Lock,
            LayerKind::Switch => MapIcon::Switch,
            LayerKind::Hazard => MapIcon::Danger,
            LayerKind::Stationary => MapIcon::Gun,
            LayerKind::Btr | LayerKind::BtrRoute => MapIcon::Btr,
            LayerKind::Loot => MapIcon::Loot(LootKind::Crate),
        }
    }
}

pub struct MapView {
    map_id: String,
    zoom: f32,
    center: Vec2,
    fitted: bool,
    /// Обраний поверх (індекс у `layers`), `None` — земля.
    pub layer: Option<usize>,
    pub use_svg: bool,
    /// Увімкнені шари.
    pub shown: std::collections::HashSet<LayerKind>,
    pub quest_points: QuestPoints,
    pub show_labels: bool,
    /// Пошук точки на мапі.
    pub search: String,
    /// Куди перемістити вид на наступному кадрі (координати мапи).
    pub focus: Option<Vec2>,
    /// Квест, точки якого виділено.
    pub highlight_task: Option<String>,
    /// Відкрите віконце квесту біля його шпильки.
    popup: Option<QuestPopup>,
    /// Сезонний режим: частина виходів працює за іншими правилами.
    pub seasonal: bool,
    /// Відкрите віконце виходу.
    exit_popup: Option<ExitPopup>,
    /// Відкрити віконце виходу з цією назвою (для `--exit-popup`).
    pub open_exit: Option<String>,
    /// Відкриті віконцем двері: номер замка на мапі й де він.
    door: Option<(usize, Vec2)>,
    /// Відкрити віконце дверей з цим ключем (для `--door-popup`).
    pub open_door: Option<String>,
    /// Для перевірки: поверх, який обрати, щойно мапа відкриється.
    pub open_floor: Option<usize>,
    /// Відкрити віконце цього квесту, щойно його точки з'являться (для `--quest-popup`).
    pub open_popup: Option<String>,
    /// Яку саме ціль квесту відкрити (номер у списку цілей).
    pub open_objective: Option<usize>,
    /// Місце сюжетної цілі.
    pub pin: Option<MapPin>,
    /// Який маршрут БТР показувати: 0 — усі, далі за номером.
    btr_route: usize,
    /// Сховані види контейнерів.
    loot_off: std::collections::HashSet<LootKind>,
    icons: Option<Icons>,
}

/// Одна позначка поверх мапи (місце сюжетної цілі).
pub struct MapPin {
    map: String,
    pos: Pos,
    label: String,
    /// Мапу вже підведено до точки.
    shown: bool,
}

impl MapPin {
    pub fn new(map: &str, pos: Pos, label: String) -> Self {
        Self { map: map.into(), pos, label, shown: false }
    }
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
            shown: [
                LayerKind::ExitPmc,
                LayerKind::ExitScav,
                LayerKind::ExitShared,
                LayerKind::Transit,
                LayerKind::Switch,
                LayerKind::Quest,
                LayerKind::Lock,
                LayerKind::Hazard,
                LayerKind::Btr,
                LayerKind::BtrRoute,
            ]
            .into_iter()
            .collect(),
            quest_points: QuestPoints::Available,
            show_labels: true,
            search: String::new(),
            focus: None,
            highlight_task: None,
            popup: None,
            seasonal: false,
            exit_popup: None,
            open_exit: None,
            door: None,
            open_door: None,
            open_floor: None,
            open_popup: None,
            open_objective: None,
            pin: None,
            btr_route: 0,
            loot_off: Default::default(),
            icons: None,
        }
    }
}

/// Чинні маршрути БТР на мапі.
fn btr_routes(map: &MapInfo) -> &'static [crate::btr::Route] {
    let live: Vec<Pos> = map.btr_stops.iter().filter_map(|s| s.pos()).collect();
    crate::btr::routes(&map.normalized_name, &live)
}

/// Маркер на мапі.
struct Marker {
    pos: Vec2,
    /// Ігрові координати (для поверхів).
    game: Pos,
    kind: LayerKind,
    icon: MapIcon,
    color: Color32,
    label: String,
    detail: String,
    task_id: Option<String>,
    /// Для точки квесту: номер квесту в списку, тип цілі та її індекс у квесті.
    quest: Option<(usize, ObjectiveKind, usize)>,
}

/// Віконце квесту, відкрите кліком по шпильці.
struct QuestPopup {
    task_id: String,
    objective: usize,
    /// Де шпилька (координати мапи) — віконце рухається разом з мапою.
    pos: Vec2,
}

/// Віконце виходу чи переходу: умови для кожної сторони.
struct ExitPopup {
    title: String,
    pos: Vec2,
    /// Хто виходить і що для цього треба (`None` — умови невідомі).
    parts: Vec<(Vec<LayerKind>, Option<Vec<&'static str>>)>,
}

impl ExitPopup {
    /// Вихід ЧВК і Дикого в одному місці — дві точки, але віконце одне.
    fn new(at: &Marker, markers: &[Marker], map: &str) -> Self {
        let mut parts: Vec<(Vec<LayerKind>, Option<Vec<&'static str>>)> = Vec::new();
        let near = |m: &Marker| (m.game.x - at.game.x).hypot(m.game.z - at.game.z) < 15.0;
        for m in markers.iter().filter(|m| m.label == at.label && near(m)) {
            let Some(side) = m.kind.exit_side() else { continue };
            // Перехід і вихід з однаковою назвою — різні речі.
            if (side == "transit") != (at.kind == LayerKind::Transit) {
                continue;
            }
            let text = crate::exit_notes::conditions(map, side, &m.label);
            match parts.iter_mut().find(|p| p.1 == text) {
                Some(p) if p.0.contains(&m.kind) => {}
                Some(p) => p.0.push(m.kind),
                None => parts.push((vec![m.kind], text)),
            }
        }
        Self { title: at.label.clone(), pos: at.pos, parts }
    }
}

/// Де поставити віконце: праворуч від точки, а якщо не влазить — ліворуч; у межах мапи.
fn popup_spot(rect: Rect, pin: Pos2, width: f32) -> Pos2 {
    let mut x = pin.x + 18.0;
    if x + width > rect.right() - 8.0 {
        x = pin.x - 18.0 - width;
    }
    let x = x.clamp(rect.left() + 8.0, (rect.right() - width - 8.0).max(rect.left() + 8.0));
    let y = (pin.y - 40.0).clamp(rect.top() + 8.0, (rect.bottom() - 240.0).max(rect.top() + 8.0));
    Pos2::new(x, y)
}

/// Що зробити після кліку у віконці квесту.
pub enum MapAction {
    OpenTask(String),
    Done(String),
    /// Позначити крок квесту: (квест, номер цілі, виконано).
    Step(String, usize, bool),
    /// Позначити, чи є ключ.
    OwnKey(String, bool),
    OpenKey(String),
    CloseDoor,
}

/// Малює вміст віконця дверей.
pub type DoorBody<'a> = dyn Fn(&mut egui::Ui, &mut ImageCache, &crate::api::Lock) -> Option<MapAction> + 'a;

/// Номер замка, якому належить позначка.
fn lock_of(m: &Marker, map: &MapInfo) -> Option<usize> {
    let same = |p: Pos| p.x == m.game.x && p.y == m.game.y && p.z == m.game.z;
    let at = |l: &crate::api::Lock| l.position.is_some_and(same);
    let named = |l: &crate::api::Lock| l.key.as_ref().is_some_and(|k| k.name == m.label);
    if m.kind != LayerKind::Lock {
        return None;
    }
    map.locks.iter().position(|l| at(l) && named(l)).or_else(|| map.locks.iter().position(at))
}

/// Квест, чиї точки малюємо: номер і колір — такі самі, як у списку праворуч.
pub struct QuestMark<'a> {
    pub task: &'a Task,
    pub number: usize,
    pub color: Color32,
    /// Які кроки вже виконано: їхніх точок не малюємо.
    pub done: Vec<bool>,
}

/// Кольори квестів по черзі (без червоного — він для небезпек).
const QUEST_COLORS: [Color32; 10] = [
    Color32::from_rgb(255, 196, 64),
    Color32::from_rgb(64, 200, 255),
    Color32::from_rgb(255, 110, 190),
    Color32::from_rgb(150, 230, 80),
    Color32::from_rgb(190, 150, 255),
    Color32::from_rgb(255, 150, 90),
    Color32::from_rgb(70, 225, 190),
    Color32::from_rgb(245, 240, 120),
    Color32::from_rgb(120, 160, 255),
    Color32::from_rgb(230, 230, 230),
];

/// Колір квесту за його місцем у списку (з нуля).
pub fn quest_color(i: usize) -> Color32 {
    QUEST_COLORS[i % QUEST_COLORS.len()]
}

/// Що треба зробити в точці квесту.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ObjectiveKind {
    Visit,
    FindItem,
    PlantItem,
    Mark,
    Shoot,
    UseItem,
    Other,
}

impl ObjectiveKind {
    pub fn from_type(t: &str) -> Self {
        match t {
            "visit" => Self::Visit,
            "findQuestItem" | "findItem" => Self::FindItem,
            "plantItem" | "plantQuestItem" => Self::PlantItem,
            "mark" => Self::Mark,
            "shoot" => Self::Shoot,
            "useItem" => Self::UseItem,
            _ => Self::Other,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Visit => tr("Відвідати"),
            Self::FindItem => tr("Знайти предмет"),
            Self::PlantItem => tr("Залишити предмет"),
            Self::Mark => tr("Позначити маркером"),
            Self::Shoot => tr("Ліквідувати"),
            Self::UseItem => tr("Використати предмет"),
            Self::Other => tr("Ціль квесту"),
        }
    }

    pub fn glyph(self) -> &'static str {
        use crate::app::theme;
        match self {
            Self::Visit => theme::I_PIN,
            Self::FindItem => theme::I_SEARCH,
            Self::PlantItem => theme::I_COLLECT,
            Self::Mark => theme::I_RAID,
            Self::Shoot => theme::I_TARGET,
            Self::UseItem => theme::I_KEY,
            Self::Other => theme::I_DOT,
        }
    }
}

const PMC: Color32 = Color32::from_rgb(90, 200, 110);
const SCAV: Color32 = Color32::from_rgb(235, 170, 60);
const SHARED: Color32 = Color32::from_rgb(90, 170, 240);
const TRANSIT: Color32 = Color32::from_rgb(190, 120, 240);
const QUEST: Color32 = Color32::from_rgb(255, 196, 64);

impl MapView {
    /// Рядок над мапою: вид, поверхи, пошук точки, «Вмістити».
    pub fn controls(&mut self, ui: &mut egui::Ui, meta: &MapMeta) {
        use crate::app::theme;
        ui.horizontal_wrapped(|ui| {
            let has_tiles = meta.tile_path.is_some();
            let has_svg = meta.svg_path.is_some();
            if has_tiles && has_svg {
                theme::segmented(ui, &mut self.use_svg, &[(false, tr("Супутник")), (true, tr("Схема"))]);
            }
            if !meta.layers.is_empty() {
                // На Розв'язці внизу лише паркінг, магазини — вище.
                let ground = if meta.key == "interchange" { tr("Вулиця й паркінг") } else { tr("Основний") };
                let mut opts: Vec<(Option<usize>, &str)> = vec![(None, ground)];
                for (i, l) in meta.layers.iter().enumerate() {
                    if !l.name.is_empty() {
                        opts.push((Some(i), crate::place_notes::floor_name(&meta.key, &l.name)));
                    }
                }
                // Поверхи не вміщаються в ряд — переносимо; не вміщаються й так — список, який розгортається.
                let need = theme::segmented_width(ui, opts.iter().map(|o| o.1));
                if ui.available_size_before_wrap().x < need {
                    ui.end_row();
                }
                if ui.available_width() > need {
                    theme::segmented(ui, &mut self.layer, &opts);
                } else {
                    let now = opts.iter().find(|o| o.0 == self.layer).map_or(ground, |o| o.1);
                    egui::ComboBox::from_id_salt("map_layer").selected_text(now).show_ui(ui, |ui| {
                        for (v, label) in &opts {
                            ui.selectable_value(&mut self.layer, *v, *label);
                        }
                    });
                }
            }
            // Поле саме не переноситься й розпирало б мапу поверх сусідньої панелі.
            if ui.available_size_before_wrap().x < 270.0 {
                ui.end_row();
            }
            let width = 220.0f32.min(ui.available_width() - 50.0).max(120.0);
            theme::search(ui, &mut self.search, tr("Знайти точку…"), width);
            if theme::icon_button(ui, theme::I_FIT, tr("Вмістити")).clicked() {
                self.fitted = false;
            }
        });
    }

    /// Бічна панель шарів з кількістю точок.
    pub fn layers_panel(&mut self, ui: &mut egui::Ui, map: &MapInfo, quest_points: usize) {
        use crate::app::theme;
        let icons = self.icons(ui.ctx());
        let routes = btr_routes(map);
        let count = |k: LayerKind| -> usize {
            match k {
                LayerKind::ExitPmc => map.extracts.iter().filter(|e| e.faction.eq_ignore_ascii_case("pmc")).count(),
                LayerKind::ExitScav => map.extracts.iter().filter(|e| e.faction.eq_ignore_ascii_case("scav")).count(),
                LayerKind::ExitShared => map
                    .extracts
                    .iter()
                    .filter(|e| !e.faction.eq_ignore_ascii_case("pmc") && !e.faction.eq_ignore_ascii_case("scav"))
                    .count(),
                LayerKind::Transit => map.transits.len(),
                LayerKind::Switch => map.switches.len(),
                LayerKind::SpawnPmc => map.spawns.iter().filter(|s| s.is_pmc()).count(),
                LayerKind::SpawnScav => map.spawns.iter().filter(|s| s.is_scav()).count(),
                LayerKind::Quest => quest_points,
                LayerKind::Lock => map.locks.len(),
                LayerKind::Hazard => map.hazards.len(),
                LayerKind::Stationary => map.stationary_weapons.len(),
                LayerKind::Btr => map.btr_stops.len(),
                LayerKind::BtrRoute => routes.len(),
                LayerKind::Loot => map.loot_containers.len(),
            }
        };
        for (group, kinds) in LayerKind::groups() {
            if kinds.contains(&LayerKind::Btr) && map.btr_stops.is_empty() {
                continue;
            }
            ui.add_space(4.0);
            ui.label(theme::small(group));
            for &k in kinds {
                let n = count(k);
                // БТР їздить лише на кількох локаціях.
                if n == 0 && matches!(k, LayerKind::Btr | LayerKind::BtrRoute) {
                    continue;
                }
                let mut on = self.shown.contains(&k);
                let row = ui.horizontal(|ui| {
                    legend_icon(ui, &icons, k.icon(), if n == 0 { k.color().gamma_multiply(0.35) } else { k.color() });
                    let text = RichText::new(k.label()).color(if n == 0 { theme::MUTED } else { theme::TEXT });
                    if ui.add_enabled(n > 0, egui::Checkbox::new(&mut on, text)).changed() {
                        if on {
                            self.shown.insert(k);
                        } else {
                            self.shown.remove(&k);
                        }
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(RichText::new(n.to_string()).size(12.0).color(k.color().gamma_multiply(if n == 0 { 0.4 } else { 1.0 })));
                    });
                });
                if k == LayerKind::BtrRoute {
                    row.response.on_hover_text(tr("Порядок зупинок узято з файлів гри. Шлях між ними прокладено дорогами мапи, тож він приблизний."));
                    if on && routes.len() > 1 {
                        let names: Vec<String> = (1..=routes.len()).map(|i| i.to_string()).collect();
                        let mut opts = vec![(0, tr("усі"))];
                        opts.extend(names.iter().enumerate().map(|(i, n)| (i + 1, n.as_str())));
                        ui.horizontal(|ui| {
                            ui.add_space(22.0);
                            theme::segmented(ui, &mut self.btr_route, &opts);
                        });
                    }
                }
                if k == LayerKind::Loot && on {
                    self.loot_rows(ui, &icons, map);
                }
                if k == LayerKind::Quest && on {
                    ui.horizontal(|ui| {
                        ui.add_space(22.0);
                        theme::segmented(
                            ui,
                            &mut self.quest_points,
                            &[(QuestPoints::Mine, tr("прийняті")), (QuestPoints::Available, tr("доступні"))],
                        );
                    });
                }
            }
        }
        ui.add_space(6.0);
        ui.checkbox(&mut self.show_labels, tr("Назви районів"));
    }

    fn icons(&mut self, ctx: &egui::Context) -> Icons {
        self.icons.get_or_insert_with(|| Icons::new(ctx)).clone()
    }

    /// Види контейнерів: іконка, назва, кількість; кожен можна сховати.
    fn loot_rows(&mut self, ui: &mut egui::Ui, icons: &Icons, map: &MapInfo) {
        use crate::app::theme;
        let mut n = std::collections::BTreeMap::<LootKind, usize>::new();
        for c in &map.loot_containers {
            *n.entry(LootKind::from_slug(&c.normalized_name)).or_default() += 1;
        }
        for (kind, n) in n {
            let mut on = !self.loot_off.contains(&kind);
            ui.horizontal(|ui| {
                ui.add_space(18.0);
                legend_icon(ui, icons, MapIcon::Loot(kind), kind.color());
                if ui.checkbox(&mut on, kind.label()).changed() {
                    if on {
                        self.loot_off.remove(&kind);
                    } else {
                        self.loot_off.insert(kind);
                    }
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| ui.label(theme::small(n.to_string())));
            });
        }
    }

    /// Обраний маршрут БТР: єдиний на мапі або вибраний на панелі.
    fn btr_chosen<'a>(&self, routes: &'a [crate::btr::Route]) -> Option<&'a crate::btr::Route> {
        match routes {
            [one] => Some(one),
            many => self.btr_route.checked_sub(1).and_then(|i| many.get(i)),
        }
    }

    /// Шлях БТР; для одного маршруту — зі стрілками напрямку.
    fn draw_btr(&self, painter: &egui::Painter, rect: Rect, meta: &MapMeta, map: &MapInfo) {
        let routes = btr_routes(map);
        let col = LayerKind::BtrRoute.color();
        let chosen = self.btr_chosen(routes);
        let shown: Vec<&crate::btr::Route> = chosen.map_or_else(|| routes.iter().collect(), |r| vec![r]);
        let lines: Vec<Vec<Pos2>> =
            shown.iter().map(|r| r.path.iter().map(|p| self.to_screen(rect, meta.project(*p))).collect()).collect();
        for l in &lines {
            painter.add(egui::Shape::line(l.clone(), Stroke::new(6.0, Color32::from_black_alpha(150))));
        }
        for l in &lines {
            painter.add(egui::Shape::line(l.clone(), Stroke::new(3.0, col)));
        }
        if chosen.is_none() {
            return;
        }
        const STEP: f32 = 90.0;
        for l in &lines {
            let mut left = STEP / 2.0;
            for w in l.windows(2) {
                let d = w[1] - w[0];
                let len = d.length();
                if len < 0.01 {
                    continue;
                }
                let dir = d / len;
                while left < len {
                    let p = w[0] + dir * left;
                    if rect.contains(p) {
                        let tip = vec![p + dir * 8.0, p - dir * 5.0 + dir.rot90() * 6.5, p - dir * 5.0 - dir.rot90() * 6.5];
                        painter.add(egui::Shape::convex_polygon(tip, col, Stroke::new(1.5, Color32::BLACK)));
                    }
                    left += STEP;
                }
                left -= len;
            }
        }
    }

    /// Малює мапу; повертає id квесту, якщо клікнули по його точці.
    /// `quests` — квести, чиї точки показувати; `has_key` — чи є в гравця ключ.
    #[allow(clippy::too_many_arguments)]
    pub fn show(
        &mut self,
        ui: &mut egui::Ui,
        images: &mut ImageCache,
        meta: &MapMeta,
        map: &MapInfo,
        quests: &[QuestMark],
        has_key: &dyn Fn(&str) -> bool,
        door: &DoorBody,
    ) -> Option<MapAction> {
        if self.map_id != map.id {
            self.map_id = map.id.clone();
            self.fitted = false;
            self.layer = self.open_floor.take();
            self.use_svg = meta.tile_path.is_none();
            self.highlight_task = None;
            self.popup = None;
            self.exit_popup = None;
            self.door = None;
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
        if let Some(pin) = self.pin.as_mut().filter(|p| p.map == map.id && !p.shown) {
            pin.shown = true;
            self.focus = Some(meta.project(pin.pos));
            self.layer = meta.floor_of(pin.pos);
            self.highlight_task = None;
            self.popup = None;
        }
        if let Some(f) = self.focus.take() {
            self.center = f;
            let fit = (rect.width() / img_rect.width()).min(rect.height() / img_rect.height());
            self.zoom = self.zoom.max(fit * 3.0);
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

        // Мінні поля й снайперські зони — контуром.
        if self.shown.contains(&LayerKind::Hazard) {
            let col = LayerKind::Hazard.color();
            for h in &map.hazards {
                if h.outline.len() >= 3 {
                    let pts: Vec<Pos2> = h.outline.iter().map(|p| self.to_screen(rect, meta.project(*p))).collect();
                    painter.add(egui::Shape::closed_line(pts, Stroke::new(1.5, col)));
                }
            }
        }

        if self.shown.contains(&LayerKind::BtrRoute) {
            self.draw_btr(&painter, rect, meta, map);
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
        let icons = self.icons(ui.ctx());
        // Скільки пікселів в одному метрі: здалеку контейнери — просто крапки.
        let per_meter = self.zoom * meta.transform.first().map_or(1.0, |a| a.abs()) as f32;
        let markers = self.collect_markers(meta, map, quests, has_key);
        let query = crate::i18n::fold(self.search.trim());
        let matches = |m: &Marker| {
            !query.is_empty()
                && (crate::i18n::fold(&m.label).contains(&query) || crate::i18n::fold(&m.detail).contains(&query))
        };
        let floor = self.layer.and_then(|i| meta.layers.get(i));
        let on_floor = |m: &Marker| match floor {
            Some(l) => l.contains(m.game),
            // На основному рівні притіняємо те, що лежить на якомусь поверсі.
            None => !meta.layers.iter().any(|l| l.contains(m.game)),
        };
        let hover = resp.hover_pos();
        let mut hovered: Option<&Marker> = None;
        let mut best = 12.0f32;
        // Спершу звичайні, потім квести, потім виділені — щоб важливе було зверху.
        let mut order: Vec<(bool, &Marker)> = markers
            .iter()
            .map(|m| (matches(m) || (m.task_id.is_some() && m.task_id == self.highlight_task), m))
            .collect();
        order.sort_by_key(|(hl, m)| (*hl, m.quest.is_some()));
        for (hl, m) in order {
            let p = self.to_screen(rect, m.pos);
            if !rect.expand(20.0).contains(p) {
                continue;
            }
            let dim = !hl && (!on_floor(m) || (!query.is_empty()) || (self.highlight_task.is_some() && m.kind == LayerKind::Quest));
            let col = if dim { m.color.gamma_multiply(0.35) } else { m.color };
            if let Some((number, kind, _)) = m.quest {
                let head = draw_quest_pin(&painter, p, number, kind, col, dim, hl);
                if hl && self.show_labels {
                    painter.text(
                        head + Vec2::new(16.0, 0.0),
                        egui::Align2::LEFT_CENTER,
                        kind.label(),
                        egui::FontId::proportional(12.5),
                        Color32::WHITE,
                    );
                }
                if let Some(h) = hover {
                    let d = h.distance(head).min(h.distance(p));
                    if d < best.max(14.0) {
                        best = d;
                        hovered = Some(m);
                    }
                }
                continue;
            }
            let dot = m.kind == LayerKind::Loot && !hl && per_meter < 1.5;
            let r = match m.kind {
                _ if dot => 3.5,
                _ if hl => 12.0,
                _ if m.kind.exit_side().is_some() || m.kind == LayerKind::Btr => 11.0,
                // Мін і снайперів буває багато — хай не затуляють решту.
                LayerKind::Hazard => 7.5,
                _ => 9.0,
            };
            if hl {
                painter.circle_stroke(p, r + 5.0, Stroke::new(2.0, Color32::WHITE));
            }
            if dot {
                painter.circle_filled(p, r, col);
            } else {
                icons.paint(&painter, m.icon, p, r, col);
            }
            let named = m.kind.exit_side().is_some() || m.kind == LayerKind::Btr;
            if self.show_labels && (hl || (!dim && self.zoom > 1.2 && named)) {
                painter.text(
                    p + Vec2::new(r + 4.0, 0.0),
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

        if let Some(m) = hovered {
            let label = m.label.clone();
            let detail = m.detail.clone();
            let kind = m.kind;
            let has_task = m.task_id.is_some();
            let quest = m.quest;
            let color = m.color;
            resp.clone().on_hover_ui_at_pointer(|ui| {
                match quest {
                    Some((n, ok, _)) => {
                        ui.label(RichText::new(format!("{n}. {label}")).strong().color(color));
                        ui.label(RichText::new(crate::app::theme::with_icon(ok.glyph(), ok.label())).size(12.0));
                    }
                    None => {
                        ui.label(RichText::new(&label).strong());
                        ui.label(RichText::new(kind.label()).color(kind.color()).size(12.0));
                    }
                }
                if !detail.is_empty() {
                    ui.label(&detail);
                }
                if has_task {
                    ui.weak(tr("Клік — що треба зробити"));
                } else if kind.exit_side().is_some() {
                    ui.weak(tr("Клік — умови виходу"));
                } else if kind == LayerKind::Lock {
                    ui.weak(tr("Клік — який ключ потрібен і що всередині"));
                }
            });
            if resp.clicked() {
                self.popup = match (&m.task_id, m.quest) {
                    (Some(id), Some((_, _, objective))) => Some(QuestPopup { task_id: id.clone(), objective, pos: m.pos }),
                    _ => None,
                };
                self.exit_popup = m.kind.exit_side().map(|_| ExitPopup::new(m, &markers, &map.normalized_name));
                self.door = lock_of(m, map).map(|n| (n, m.pos));
            }
        } else if resp.clicked() {
            // Клік по порожньому місцю закриває віконце.
            self.popup = None;
            self.exit_popup = None;
            self.door = None;
            self.pin = None;
        }
        if let Some(pin) = self.pin.as_ref().filter(|p| p.map == map.id) {
            let p = self.to_screen(rect, meta.project(pin.pos));
            painter.circle_stroke(p, 17.0, Stroke::new(2.5, QUEST));
            painter.circle(p, 7.0, QUEST, Stroke::new(2.0, Color32::BLACK));
            let font = egui::FontId::new(14.0, crate::app::theme::semibold());
            let text = painter.layout(pin.label.clone(), font, Color32::WHITE, 280.0);
            let at = p + Vec2::new(26.0, -text.size().y / 2.0);
            painter.rect_filled(Rect::from_min_size(at, text.size()).expand2(Vec2::new(8.0, 5.0)), 4.0, Color32::from_black_alpha(215));
            painter.galley(at, text, Color32::WHITE);
        }
        if let Some(id) = &self.open_popup
            && let mut of_task = markers.iter().filter(|m| m.task_id.as_ref() == Some(id) && m.quest.is_some())
            && let Some(first) = of_task.clone().next()
        {
            let m = of_task.find(|m| m.quest.map(|q| q.2) == self.open_objective).unwrap_or(first);
            let objective = m.quest.map_or(0, |q| q.2);
            self.popup = Some(QuestPopup { task_id: id.clone(), objective, pos: m.pos });
            self.exit_popup = None;
            self.focus = Some(m.pos);
            self.layer = meta.floor_of(m.game);
            self.open_popup = None;
            self.open_objective = None;
        }
        if let Some(name) = &self.open_exit
            && let Some(m) = markers.iter().find(|m| m.kind.exit_side().is_some() && m.label.contains(name.as_str()))
        {
            self.exit_popup = Some(ExitPopup::new(m, &markers, &map.normalized_name));
            self.focus = Some(m.pos);
            self.open_exit = None;
        }
        if let Some(name) = &self.open_door
            && let Some(m) = markers.iter().find(|m| m.kind == LayerKind::Lock && m.label.contains(name.as_str()))
        {
            self.door = lock_of(m, map).map(|n| (n, m.pos));
            self.focus = Some(m.pos);
            self.open_door = None;
        }
        self.exit_window(ui, rect, map);
        let clicked = self.quest_popup(ui, rect, quests).or(self.door_window(ui, rect, map, images, door));

        if !query.is_empty() {
            let n = markers.iter().filter(|m| matches(m)).count();
            painter.text(
                rect.left_top() + Vec2::new(10.0, 10.0),
                egui::Align2::LEFT_TOP,
                tf!("Знайдено точок: {}", n),
                egui::FontId::proportional(13.0),
                Color32::WHITE,
            );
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

    /// Віконце дверей: який ключ потрібен і що всередині.
    fn door_window(&mut self, ui: &mut egui::Ui, rect: Rect, map: &MapInfo, images: &mut ImageCache, body: &DoorBody) -> Option<MapAction> {
        let (n, pos) = self.door?;
        let lock = map.locks.get(n).filter(|_| self.shown.contains(&LayerKind::Lock));
        let Some(lock) = lock.filter(|_| !ui.input(|i| i.key_pressed(egui::Key::Escape))) else {
            self.door = None;
            return None;
        };
        let pin = self.to_screen(rect, pos);
        let rect = rect.intersect(ui.clip_rect());
        let width = (rect.width() - 16.0).clamp(240.0, 350.0);
        let action = egui::Area::new(egui::Id::new("door_popup"))
            .order(egui::Order::Foreground)
            .fixed_pos(popup_spot(rect, pin, width))
            .constrain_to(rect.shrink(6.0))
            .show(ui.ctx(), |ui| {
                egui::Frame::popup(ui.style())
                    .fill(Color32::from_rgb(24, 26, 30))
                    .stroke(Stroke::new(1.5, LayerKind::Lock.color()))
                    .inner_margin(egui::Margin::same(12))
                    .show(ui, |ui| {
                        ui.set_width(width - 24.0);
                        body(ui, images, lock)
                    })
                    .inner
            })
            .inner;
        if matches!(action, Some(MapAction::CloseDoor)) {
            self.door = None;
        }
        action
    }

    /// Віконце виходу: хто може вийти і що для цього треба.
    fn exit_window(&mut self, ui: &mut egui::Ui, rect: Rect, map: &MapInfo) {
        use crate::app::theme;
        let Some(p) = &self.exit_popup else { return };
        if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.exit_popup = None;
            return;
        }
        let pin = self.to_screen(rect, p.pos);
        let rect = rect.intersect(ui.clip_rect());
        const W: f32 = 340.0;
        let color = p.parts.first().map_or(PMC, |p| p.0[0].color());
        let transit = p.parts.iter().any(|p| p.0.contains(&LayerKind::Transit));
        let mut close = false;
        egui::Area::new(egui::Id::new("exit_popup"))
            .order(egui::Order::Foreground)
            .fixed_pos(popup_spot(rect, pin, W))
            .constrain_to(rect.shrink(6.0))
            .show(ui.ctx(), |ui| {
                egui::Frame::popup(ui.style())
                    .fill(Color32::from_rgb(24, 26, 30))
                    .stroke(Stroke::new(1.5, color))
                    .inner_margin(egui::Margin::same(12))
                    .show(ui, |ui| {
                        ui.set_width(W - 24.0);
                        ui.horizontal_top(|ui| {
                            ui.vertical(|ui| {
                                ui.set_width(W - 24.0 - 42.0);
                                ui.add(egui::Label::new(RichText::new(&p.title).strong().size(15.0)).wrap());
                            });
                            close = theme::icon_button(ui, theme::I_CLOSE, tr("Закрити")).clicked();
                        });
                        for (kinds, text) in &p.parts {
                            ui.add_space(4.0);
                            ui.horizontal_wrapped(|ui| {
                                for k in kinds {
                                    ui.label(RichText::new(theme::with_icon(theme::I_DOT, k.exit_label())).color(k.color()).size(12.5));
                                }
                            });
                            let Some(lines) = text else {
                                ui.label(theme::muted(tr("Умови невідомі: на вікі цього виходу немає. Він або новий, або його вже прибрали з гри.")));
                                continue;
                            };
                            for line in lines {
                                ui.horizontal_top(|ui| {
                                    ui.spacing_mut().item_spacing.x = 6.0;
                                    ui.label(RichText::new("•").color(QUEST));
                                    ui.add(egui::Label::new(RichText::new(*line).size(14.0)).wrap());
                                });
                            }
                        }
                        ui.add_space(6.0);
                        if !transit && self.seasonal {
                            ui.add(egui::Label::new(RichText::new(theme::with_icon(theme::I_WARN, tr("Сезон 2 змінив частину виходів: одні контролює UNTAR, інші відкриваються пізніше, лише для соло, за рівнем навички або за спорядженням. Машини беруть євро."))).size(12.5).color(QUEST)).wrap());
                            ui.add_space(4.0);
                        }
                        if !transit {
                            ui.add(egui::Label::new(theme::small(tr("Які виходи доступні саме вам, гра показує в рейді: двічі натисніть «O»."))).wrap());
                        }
                        if let Some(w) = &map.wiki
                            && ui
                                .button(theme::with_icon(theme::I_LINK, "Wiki"))
                                .on_hover_text(tr("За Escape from Tarkov Wiki (CC BY-NC-SA) і tarkov.dev"))
                                .clicked()
                        {
                            let _ = open::that(w);
                        }
                    });
            });
        if close {
            self.exit_popup = None;
        }
    }

    /// Віконце біля шпильки: що треба зробити в цій точці й решта цілей квесту.
    fn quest_popup(&mut self, ui: &mut egui::Ui, rect: Rect, quests: &[QuestMark]) -> Option<MapAction> {
        use crate::app::theme;
        let p = self.popup.as_ref()?;
        let Some(q) = quests.iter().find(|q| q.task.id == p.task_id) else {
            self.popup = None;
            return None;
        };
        if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.popup = None;
            return None;
        }
        let task = q.task;
        let pin = self.to_screen(rect, p.pos);
        // Лише видима частина мапи (без панелей поруч).
        let rect = rect.intersect(ui.clip_rect());
        const W: f32 = 340.0;
        let mut action = None;
        let mut close = false;
        egui::Area::new(egui::Id::new("quest_popup"))
            .order(egui::Order::Foreground)
            .fixed_pos(popup_spot(rect, pin, W))
            .constrain_to(rect.shrink(6.0))
            .show(ui.ctx(), |ui| {
                egui::Frame::popup(ui.style())
                    .fill(Color32::from_rgb(24, 26, 30))
                    .stroke(Stroke::new(1.5, q.color))
                    .inner_margin(egui::Margin::same(12))
                    .show(ui, |ui| {
                        ui.set_width(W - 24.0);
                        ui.horizontal(|ui| {
                            let (r, _) = ui.allocate_exact_size(Vec2::splat(22.0), Sense::hover());
                            ui.painter().circle(r.center(), 10.5, q.color, Stroke::new(1.5, Color32::from_rgb(12, 12, 14)));
                            ui.painter().text(
                                r.center(),
                                egui::Align2::CENTER_CENTER,
                                q.number.to_string(),
                                egui::FontId::new(12.0, theme::semibold()),
                                Color32::from_rgb(16, 16, 18),
                            );
                            ui.vertical(|ui| {
                                ui.spacing_mut().item_spacing.y = 0.0;
                                ui.set_max_width(W - 24.0 - 64.0);
                                ui.label(RichText::new(&task.name).strong().size(15.0));
                                ui.label(theme::small(&task.trader.name));
                            });
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Min), |ui| {
                                if theme::icon_button(ui, theme::I_CLOSE, tr("Закрити")).clicked() {
                                    close = true;
                                }
                            });
                        });
                        ui.add_space(6.0);

                        // Що зробити саме в цій точці.
                        if let Some(o) = task.objectives.get(p.objective) {
                            let kind = ObjectiveKind::from_type(&o.r#type);
                            egui::Frame::new()
                                .fill(q.color.gamma_multiply(0.14))
                                .corner_radius(6.0)
                                .inner_margin(egui::Margin::same(8))
                                .show(ui, |ui| {
                                    ui.set_width(ui.available_width());
                                    ui.label(RichText::new(theme::with_icon(kind.glyph(), kind.label())).color(q.color).size(12.5));
                                    ui.label(RichText::new(&o.description).size(14.0));
                                    for line in objective_extras(o) {
                                        ui.label(theme::small(line));
                                    }
                                    let b = ui.button(theme::with_icon(theme::I_CHECK, tr("Крок виконано")));
                                    if b.on_hover_text(tr("Крок виконано: його точки зникнуть з мапи")).clicked() {
                                        action = Some(MapAction::Step(task.id.clone(), p.objective, true));
                                        close = true;
                                    }
                                });
                        }

                        // Решта цілей квесту.
                        let others: Vec<(usize, &crate::api::Objective)> =
                            task.objectives.iter().enumerate().filter(|(i, _)| *i != p.objective).collect();
                        if !others.is_empty() {
                            ui.add_space(6.0);
                            ui.label(theme::small(tr("Інші цілі квесту")));
                            egui::ScrollArea::vertical().max_height(130.0).show(ui, |ui| {
                                for (i, o) in others {
                                    let kind = ObjectiveKind::from_type(&o.r#type);
                                    let done = q.done[i];
                                    ui.horizontal_wrapped(|ui| {
                                        ui.spacing_mut().item_spacing.x = 4.0;
                                        let (glyph, color) = if done { (theme::I_DONE, theme::GREEN) } else { (kind.glyph(), theme::MUTED) };
                                        ui.label(RichText::new(glyph).color(color));
                                        let mut text = RichText::new(o.text()).size(13.0);
                                        if done {
                                            text = text.strikethrough();
                                        }
                                        if o.optional || done {
                                            text = text.color(theme::MUTED);
                                        }
                                        ui.label(text);
                                        if o.optional {
                                            ui.label(theme::small(tr("(необов'язково)")));
                                        }
                                    });
                                }
                            });
                        }

                        ui.add_space(8.0);
                        ui.horizontal_wrapped(|ui| {
                            if ui.add(theme::primary(theme::with_icon(theme::I_QUESTS, tr("Відкрити квест")))).clicked() {
                                action = Some(MapAction::OpenTask(task.id.clone()));
                            }
                            if ui.button(theme::with_icon(theme::I_CHECK, tr("Квест виконано"))).clicked() {
                                action = Some(MapAction::Done(task.id.clone()));
                                close = true;
                            }
                            if let Some(w) = &task.wiki_link
                                && ui.button(theme::with_icon(theme::I_LINK, "Wiki")).clicked()
                            {
                                let _ = open::that(w);
                            }
                        });
                    });
            });
        if close {
            self.popup = None;
        }
        action
    }

    /// Центр точок квесту на цій мапі (щоб показати їх).
    pub fn task_center(meta: &MapMeta, map: &MapInfo, task: &Task) -> Option<Vec2> {
        let pts: Vec<Vec2> = task.objectives.iter().flat_map(|o| o.points_on(&map.id)).map(|p| meta.project(p)).collect();
        if pts.is_empty() {
            return None;
        }
        Some(pts.iter().fold(Vec2::ZERO, |a, p| a + *p) / pts.len() as f32)
    }

    /// Шматок мапи навколо точок — коли фото місця немає.
    pub fn snippet(ui: &egui::Ui, rect: Rect, images: &mut ImageCache, meta: &MapMeta, points: &[Pos]) {
        let pts: Vec<Pos2> = points.iter().map(|p| meta.project(*p).to_pos2()).collect();
        let bb = Rect::from_points(&pts);
        // Щонайменше 120 м за висотою, щоб було видно, що довкола.
        let unit = meta.transform.first().map_or(1.0, |a| a.abs().max(1e-6)) as f32;
        let need = (bb.size() * 1.4).max(Vec2::splat(120.0 * unit));
        let zoom = (rect.width() / need.x).min(rect.height() / need.y);
        let layer = points.first().and_then(|p| meta.floor_of(*p));
        let view = MapView { center: bb.center().to_vec2(), zoom, layer, ..Default::default() };
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 0.0, Color32::from_rgb(18, 21, 20));
        if meta.tile_path.is_some() {
            view.draw_tiles(&painter, rect, images, meta);
        } else if let Some(r) = meta.image_rect() {
            view.draw_svg(&painter, rect, images, meta, r);
        }
        for p in pts {
            let p = view.to_screen(rect, p.to_vec2());
            painter.circle(p, 7.0, Color32::from_rgb(255, 196, 46), Stroke::new(2.0, Color32::BLACK));
        }
    }

    /// Уся мапа лише з цими точками; коліщатко наближає, перетягування рухає.
    /// `camera` — центр і масштаб; `None` — вмістити мапу цілком.
    pub fn whole(
        ui: &egui::Ui,
        resp: &egui::Response,
        images: &mut ImageCache,
        meta: &MapMeta,
        points: &[Pos],
        camera: &mut Option<(Vec2, f32)>,
    ) {
        let rect = resp.rect;
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 0.0, Color32::from_rgb(18, 20, 24));
        let Some(img) = meta.image_rect() else {
            return Self::snippet(ui, rect, images, meta, points);
        };
        let fit = (rect.width() / img.width()).min(rect.height() / img.height()) * 0.98;
        let (center, zoom) = camera.unwrap_or((img.center().to_vec2(), fit));
        let layer = points.first().and_then(|p| meta.floor_of(*p));
        let mut view = MapView { center, zoom, layer, ..Default::default() };
        if resp.dragged() {
            view.center -= resp.drag_delta() / view.zoom;
            *camera = Some((view.center, view.zoom));
        }
        if let Some(hover) = resp.hover_pos() {
            let factor = ui.input(|i| (i.smooth_scroll_delta.y * 0.0025).exp() * i.zoom_delta());
            if (factor - 1.0).abs() > 1e-4 {
                let before = view.to_world(rect, hover);
                view.zoom = (view.zoom * factor).clamp(fit, fit * 40.0);
                view.center = before - (hover - rect.center()) / view.zoom;
                *camera = Some((view.center, view.zoom));
            }
        }
        if meta.tile_path.is_some() {
            view.draw_tiles(&painter, rect, images, meta);
        } else {
            view.draw_svg(&painter, rect, images, meta, img);
        }
        for p in points {
            let p = view.to_screen(rect, meta.project(*p));
            painter.circle_stroke(p, 17.0, Stroke::new(2.5, QUEST));
            painter.circle(p, 7.0, QUEST, Stroke::new(2.0, Color32::BLACK));
        }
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
        let mut paths = vec![(base.clone(), Color32::WHITE)];
        if let Some(l) = self.layer.and_then(|i| meta.layers.get(i))
            && let Some(tp) = &l.tile_path
        {
            // Поверхню притіняємо, щоб обраний поверх було добре видно.
            paths[0].1 = DIMMED;
            paths.push((tp.clone(), Color32::WHITE));
        }
        // Знімка поверху немає (Розв'язка, Берег) — накладаємо його план зі схеми.
        let plan = self
            .layer
            .filter(|i| meta.layers.get(*i).is_some_and(|l| l.tile_path.is_none()))
            .and_then(|i| Some((meta.svg_path.as_ref()?, meta.only_floor(i)?, meta.image_rect()?)));
        if plan.is_some() {
            paths[0].1 = DIMMED;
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
        for (path, tint) in &paths {
            for ty in y0..=y1 {
                for tx in x0..=x1 {
                    let wmin = Vec2::new(tx as f32 * units, ty as f32 * units);
                    let srect = Rect::from_min_max(
                        self.to_screen(rect, wmin),
                        self.to_screen(rect, wmin + Vec2::splat(units)),
                    );
                    let url = tile_url(path, z, tx, ty);
                    if let Some(tex) = images.get(&url) {
                        painter.image(tex.id(), srect, full_uv(), *tint);
                    } else {
                        // Поки тайл вантажиться — показуємо збільшений батьківський.
                        draw_parent(painter, images, path, z, tx, ty, srect, min_z, *tint);
                    }
                }
            }
        }
        if let Some((url, hide, img)) = plan {
            match images.get_svg(url, &hide) {
                Some(tex) => {
                    let srect = Rect::from_min_max(self.to_screen(rect, img.min.to_vec2()), self.to_screen(rect, img.max.to_vec2()));
                    painter.image(tex.id(), srect, full_uv(), Color32::WHITE);
                }
                None => loading_text(painter, rect),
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
        let srect = Rect::from_min_max(
            self.to_screen(rect, img_rect.min.to_vec2()),
            self.to_screen(rect, img_rect.max.to_vec2()),
        );
        // Притінена поверхня окремо, а зверху — лише поверх.
        let floor = self.layer.and_then(|i| meta.only_floor(i));
        if floor.is_some()
            && let Some(tex) = images.get_svg(url, &meta.svg_hidden(None))
        {
            painter.image(tex.id(), srect, full_uv(), DIMMED);
        }
        let hidden = floor.unwrap_or_else(|| meta.svg_hidden(self.layer));
        match images.get_svg(url, &hidden) {
            Some(tex) => {
                painter.image(tex.id(), srect, full_uv(), Color32::WHITE);
            }
            None => loading_text(painter, rect),
        }
    }

    fn collect_markers(&self, meta: &MapMeta, map: &MapInfo, quests: &[QuestMark], has_key: &dyn Fn(&str) -> bool) -> Vec<Marker> {
        let mut out = Vec::new();
        let on = |k: LayerKind| self.shown.contains(&k);
        if on(LayerKind::Quest) {
            for q in quests {
                for (oi, o) in q.task.objectives.iter().enumerate().filter(|(i, _)| !q.done[*i]) {
                    let kind = ObjectiveKind::from_type(&o.r#type);
                    for p in o.points_on(&map.id) {
                        out.push(Marker {
                            pos: meta.project(p),
                            game: p,
                            kind: LayerKind::Quest,
                            icon: MapIcon::Quest,
                            color: q.color,
                            label: q.task.name.clone(),
                            detail: o.text(),
                            task_id: Some(q.task.id.clone()),
                            quest: Some((q.number, kind, oi)),
                        });
                    }
                }
            }
        }
        let mut push = |kind: LayerKind, icon: MapIcon, p: Pos, label: String, detail: String, task_id: Option<String>, color: Option<Color32>| {
            out.push(Marker { pos: meta.project(p), game: p, kind, icon, color: color.unwrap_or(kind.color()), label, detail, task_id, quest: None });
        };
        for e in &map.extracts {
            let Some(p) = e.position else { continue };
            let kind = match e.faction.to_lowercase().as_str() {
                "pmc" => LayerKind::ExitPmc,
                "scav" => LayerKind::ExitScav,
                _ => LayerKind::ExitShared,
            };
            if on(kind) {
                push(kind, kind.icon(), p, e.name.clone(), String::new(), None, None);
            }
        }
        if on(LayerKind::Transit) {
            for t in &map.transits {
                let Some(p) = t.position else { continue };
                let label = if t.description.is_empty() { tr("Перехід").into() } else { t.description.clone() };
                push(LayerKind::Transit, MapIcon::Transit, p, label, tr("Перехід на іншу локацію").into(), None, None);
            }
        }
        if on(LayerKind::Switch) {
            for s in &map.switches {
                let Some(p) = s.position else { continue };
                push(LayerKind::Switch, MapIcon::Switch, p, tr("Рубильник").into(), s.name.clone(), None, None);
            }
        }
        for s in &map.spawns {
            let Some(p) = s.position else { continue };
            for kind in [LayerKind::SpawnPmc, LayerKind::SpawnScav] {
                let fits = if kind == LayerKind::SpawnPmc { s.is_pmc() } else { s.is_scav() };
                if fits && on(kind) {
                    push(kind, kind.icon(), p, kind.label().into(), s.zone_name.clone(), None, None);
                }
            }
        }
        if on(LayerKind::Lock) {
            for l in &map.locks {
                let Some(p) = l.position else { continue };
                let key = l.key.as_ref();
                let label = key.map(|k| k.name.clone()).filter(|n| !n.is_empty()).unwrap_or_else(|| tr("Замкнено").into());
                let owned = key.is_some_and(|k| has_key(&k.id));
                let mut detail = vec![if owned { tr("Ключ є") } else { tr("Ключа немає") }.to_string()];
                if l.needs_power {
                    detail.push(tr("потрібне живлення").into());
                }
                let color = if owned { LayerKind::Lock.color() } else { Color32::from_rgb(150, 140, 120) };
                push(LayerKind::Lock, MapIcon::Lock, p, label, detail.join(" · "), None, Some(color));
            }
        }
        if on(LayerKind::Hazard) {
            for h in &map.hazards {
                let Some(p) = h.position else { continue };
                let label = match h.hazard_type.as_str() {
                    "minefield" => tr("Мінне поле").to_string(),
                    "sniper" => tr("Снайпер").to_string(),
                    _ => tr("Небезпека").to_string(),
                };
                let icon = if h.hazard_type == "sniper" { MapIcon::Sniper } else { MapIcon::Danger };
                push(LayerKind::Hazard, icon, p, label, h.name.clone(), None, None);
            }
        }
        // Номери зупинок — за порядком обраного маршруту.
        let route = if on(LayerKind::BtrRoute) { self.btr_chosen(btr_routes(map)) } else { None };
        for (kind, list) in [
            (LayerKind::Stationary, &map.stationary_weapons),
            (LayerKind::Btr, &map.btr_stops),
            (LayerKind::Loot, &map.loot_containers),
        ] {
            if !on(kind) {
                continue;
            }
            for o in list {
                let Some(p) = o.pos() else { continue };
                let mut label = if o.label().is_empty() { kind.label().to_string() } else { o.label().to_string() };
                let (mut icon, mut color) = (kind.icon(), None);
                if kind == LayerKind::Loot {
                    let loot = LootKind::from_slug(&o.normalized_name);
                    if self.loot_off.contains(&loot) {
                        continue;
                    }
                    (icon, color) = (MapIcon::Loot(loot), Some(loot.color()));
                }
                if kind == LayerKind::Btr
                    && let Some(i) = route.and_then(|r| r.stops.iter().position(|s| crate::btr::same_stop(s, &p)))
                {
                    label = format!("{}. {label}", i + 1);
                }
                push(kind, icon, p, label, String::new(), None, color);
            }
        }
        out
    }
}

/// Іконка шару в списку на бічній панелі.
fn legend_icon(ui: &mut egui::Ui, icons: &Icons, icon: MapIcon, color: Color32) {
    let (r, _) = ui.allocate_exact_size(Vec2::splat(18.0), Sense::hover());
    icons.paint(ui.painter(), icon, r.center(), 8.5, color);
}

/// Подробиці цілі, яких часто немає в описі: предмет і кількість, «знайдено в рейді», маркер, ключі.
fn objective_extras(o: &crate::api::Objective) -> Vec<String> {
    let mut out = Vec::new();
    let names = |list: &[Option<crate::api::ItemRef>]| -> Vec<String> {
        list.iter().flatten().map(|i| i.name.clone()).filter(|n| !n.is_empty()).collect()
    };
    let items = names(&o.items);
    if !items.is_empty() && items.len() <= 3 {
        let mut s = tf!("Предмет: {}", items.join(", "));
        if o.count > 1 {
            s.push_str(&format!(" ×{}", o.count));
        }
        if o.found_in_raid {
            s.push_str(&format!(" · {}", tr("знайдено в рейді")));
        }
        out.push(s);
    } else if o.count > 1 {
        out.push(tf!("Кількість: {}", o.count));
    }
    if let Some(m) = o.marker_item.as_ref().filter(|m| !m.name.is_empty()) {
        out.push(tf!("Потрібно: {}", m.name));
    }
    for variant in o.required_keys.iter().flatten() {
        let keys = names(variant);
        if !keys.is_empty() {
            out.push(tf!("Ключ: {}", keys.join(" / ")));
        }
    }
    out
}

/// Шпилька квесту: вістря в точці `p`, у голівці — номер квесту, збоку — значок типу цілі.
/// Повертає центр голівки.
fn draw_quest_pin(painter: &egui::Painter, p: Pos2, number: usize, kind: ObjectiveKind, col: Color32, dim: bool, hl: bool) -> Pos2 {
    let r = if hl { 12.5 } else { 10.5 };
    let head = p - Vec2::new(0.0, r + 6.0);
    let edge = Stroke::new(if hl { 2.0 } else { 1.5 }, if dim { Color32::from_black_alpha(90) } else { Color32::from_rgb(12, 12, 14) });
    // Тінь і хвостик.
    painter.circle_filled(head + Vec2::new(1.0, 1.5), r, Color32::from_black_alpha(if dim { 40 } else { 110 }));
    let tail = vec![head + Vec2::new(-r * 0.62, r * 0.62), head + Vec2::new(r * 0.62, r * 0.62), p];
    painter.add(egui::Shape::convex_polygon(tail, col, edge));
    painter.circle(head, r, col, edge);
    if hl {
        painter.circle_stroke(head, r + 4.0, Stroke::new(2.0, Color32::WHITE));
    }
    let text = if dim { Color32::from_black_alpha(140) } else { Color32::from_rgb(16, 16, 18) };
    painter.text(head, egui::Align2::CENTER_CENTER, number.to_string(), egui::FontId::new(r * 1.15, crate::app::theme::semibold()), text);
    // Значок типу цілі.
    let b = head + Vec2::new(r * 0.95, -r * 0.8);
    let br = r * 0.62;
    painter.circle(b, br, Color32::from_rgb(20, 22, 26).gamma_multiply(if dim { 0.5 } else { 1.0 }), Stroke::new(1.0, col));
    painter.text(b, egui::Align2::CENTER_CENTER, kind.glyph(), egui::FontId::proportional(br * 1.25), col);
    head
}

fn tile_url(path: &str, z: i32, x: i32, y: i32) -> String {
    path.replace("{z}", &z.to_string())
        .replace("{x}", &x.to_string())
        .replace("{y}", &y.to_string())
}

/// Відтінок поверхні під обраним поверхом.
const DIMMED: Color32 = Color32::from_gray(75);

fn loading_text(painter: &egui::Painter, rect: Rect) {
    painter.text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        tr("Завантаження мапи…"),
        egui::FontId::proportional(18.0),
        Color32::GRAY,
    );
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
    tint: Color32,
) {
    let mut level = 1;
    while z - level >= min_z && level <= 4 {
        let f = 2i32.pow(level as u32);
        let (px, py) = (tx.div_euclid(f), ty.div_euclid(f));
        if let Some(tex) = images.peek(&tile_url(path, z - level, px, py)) {
            let (sx, sy) = (tx.rem_euclid(f) as f32 / f as f32, ty.rem_euclid(f) as f32 / f as f32);
            let s = 1.0 / f as f32;
            let uv = Rect::from_min_size(Pos2::new(sx, sy), Vec2::splat(s));
            painter.image(tex.id(), srect, uv, tint);
            return;
        }
        level += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn point_height_picks_the_floor() {
        let m: MapMeta = serde_json::from_value(serde_json::json!({ "key": "reserve", "layers": [
            { "name": "2nd Floor", "extents": [{ "height": [22.1, 25.7], "bounds": [[[1, 164], [-17, 199]]] }] },
            { "name": "Bunkers", "extents": [{ "height": [-10000.0, -7.27], "bounds": [[[-46, -42], [-176, 127]]] }] }
        ] }))
        .unwrap();
        // Вхід у бункер із квесту «Бункер. Часть 1».
        assert_eq!(m.floor_of(Pos { x: -115.03, y: -11.86, z: 33.88 }), Some(1));
        assert_eq!(m.floor_of(Pos { x: -115.03, y: -5.0, z: 33.88 }), None);
    }

    #[test]
    fn floor_plan_leaves_one_layer() {
        let m: MapMeta = serde_json::from_value(serde_json::json!({ "key": "interchange", "svgLayer": "Ground_Level", "layers": [
            { "name": "2nd Floor", "svgLayer": "First_Floor" },
            { "name": "3rd Floor", "svgLayer": "Second_Floor" },
            { "name": "Roof" }
        ] }))
        .unwrap();
        assert_eq!(m.only_floor(0).unwrap(), ["Second_Floor", "Ground_Level"]);
        assert_eq!(m.only_floor(1).unwrap(), ["First_Floor", "Ground_Level"]);
        assert_eq!(m.only_floor(2), None);
        assert_eq!(m.svg_hidden(None), ["First_Floor", "Second_Floor"]);
    }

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
