//! Іконки точок на мапі. Намальовані тут же (SVG) і зібрані в одну текстуру,
//! щоб сотні точок малювалися разом; колір дає відтінок.

use eframe::egui::{self, Color32, ColorImage, Pos2, Rect, Vec2};

use crate::i18n::tr;

/// Вид контейнера з лутом.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub enum LootKind {
    Safe,
    Cash,
    Weapon,
    Ammo,
    Grenade,
    Medical,
    Tech,
    Tools,
    Stash,
    Bag,
    Clothes,
    Drawer,
    Crate,
    Food,
    Body,
}

impl LootKind {
    pub const ALL: [LootKind; 15] = {
        use LootKind::*;
        [Safe, Cash, Weapon, Ammo, Grenade, Medical, Tech, Tools, Stash, Bag, Clothes, Drawer, Crate, Food, Body]
    };

    /// За типом контейнера tarkov.dev (`weapon-box`, `medcase`…).
    pub fn from_slug(slug: &str) -> Self {
        let has = |w: &str| slug.contains(w);
        match slug {
            _ if has("cash-register") => Self::Cash,
            _ if has("safe") => Self::Safe,
            _ if has("stash") || has("cache") => Self::Stash,
            _ if has("ammo") => Self::Ammo,
            _ if has("grenade") => Self::Grenade,
            _ if has("weapon") => Self::Weapon,
            _ if has("med") => Self::Medical,
            _ if has("ration") => Self::Food,
            _ if has("pc-") || has("technical-supply") => Self::Tech,
            _ if has("toolbox") => Self::Tools,
            _ if has("bag") || has("suitcase") => Self::Bag,
            _ if has("jacket") => Self::Clothes,
            _ if has("drawer") => Self::Drawer,
            _ if has("body") || has("dead") => Self::Body,
            _ => Self::Crate,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Safe => tr("Сейфи"),
            Self::Cash => tr("Каси"),
            Self::Weapon => tr("Ящики зі зброєю"),
            Self::Ammo => tr("Ящики з набоями"),
            Self::Grenade => tr("Ящики з гранатами"),
            Self::Medical => tr("Медицина"),
            Self::Tech => tr("Техніка"),
            Self::Tools => tr("Інструменти"),
            Self::Stash => tr("Схрони"),
            Self::Bag => tr("Сумки й валізи"),
            Self::Clothes => tr("Куртки"),
            Self::Drawer => tr("Шухляди"),
            Self::Crate => tr("Дерев'яні ящики"),
            Self::Food => tr("Ящики з їжею"),
            Self::Body => tr("Тіла"),
        }
    }

    pub fn color(self) -> Color32 {
        match self {
            Self::Safe | Self::Cash => Color32::from_rgb(245, 205, 90),
            Self::Weapon | Self::Ammo | Self::Grenade => Color32::from_rgb(240, 135, 95),
            Self::Medical => Color32::from_rgb(120, 220, 130),
            Self::Tech | Self::Tools => Color32::from_rgb(110, 185, 240),
            Self::Stash => Color32::from_rgb(205, 150, 245),
            Self::Food => Color32::from_rgb(230, 215, 130),
            Self::Bag | Self::Clothes | Self::Drawer | Self::Crate => Color32::from_rgb(205, 185, 150),
            Self::Body => Color32::from_rgb(185, 190, 195),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum MapIcon {
    Exit,
    Transit,
    Switch,
    Spawn,
    Lock,
    Danger,
    Sniper,
    Gun,
    Btr,
    Quest,
    Loot(LootKind),
}

const PLAIN: [MapIcon; 10] = {
    use MapIcon::*;
    [Exit, Transit, Switch, Spawn, Lock, Danger, Sniper, Gun, Btr, Quest]
};

const COLS: usize = 5;
const ROWS: usize = (PLAIN.len() + LootKind::ALL.len()).div_ceil(COLS);
/// Клітинка: 24 одиниці малюнка, 48 пікселів.
const UNIT: f32 = 24.0;
const SCALE: f32 = 2.0;
/// Радіус кружечка в клітинці (з обідком).
const DISC: f32 = 11.6;

impl MapIcon {
    fn cell(self) -> usize {
        match self {
            Self::Loot(k) => PLAIN.len() + LootKind::ALL.iter().position(|x| *x == k).unwrap_or(0),
            _ => PLAIN.iter().position(|x| *x == self).unwrap_or(0),
        }
    }

    /// Малюнок у полі 24×24. `F` — залити кольором лінії, `BG` — кольором кружечка.
    fn glyph(self) -> &'static str {
        match self {
            Self::Exit => r#"<path d="M12.5 6.5h5v11h-5"/><path d="M5.8 12h8M11 9l3 3-3 3"/>"#,
            Self::Transit => r#"<path d="M7 9.2h10M14.3 6.5L17 9.2l-2.7 2.7M17 14.8H7M9.7 12.1L7 14.8l2.7 2.7"/>"#,
            Self::Switch => r#"<path F stroke-width=".8" d="M13.2 5.5L7.5 13H11.6l-1 5.5L16.5 11h-4.2z"/>"#,
            Self::Spawn => r#"<circle F cx="12" cy="8.6" r="2.3"/><path F d="M7 17.2c.3-3 2.2-4.2 5-4.2s4.7 1.2 5 4.2z"/>"#,
            Self::Lock => r#"<rect F x="7.6" y="11.2" width="8.8" height="6" rx=".6"/><path d="M9.2 11V9.2a2.8 2.8 0 0 1 5.6 0V11"/>"#,
            Self::Danger => r#"<path d="M12 6L18 16.6H6z"/><path d="M12 10.2v2.8M12 14.7v.1"/>"#,
            Self::Sniper => r#"<circle cx="12" cy="12" r="4"/><path d="M12 5.6v4M12 14.4v4M5.6 12h4M14.4 12h4"/>"#,
            Self::Gun => r#"<path stroke-width="3" d="M6.5 9.5h6"/><path d="M13 9.5h5.5M10.5 11v2.6M10.5 13.6L7.3 17.6M10.5 13.6l3.2 4"/>"#,
            Self::Btr => {
                r#"<path F stroke-width="1" d="M5 13.8l1.6-3.4h9.8l2.6 2v1.4z"/><path d="M9.3 9.6V8h3.6v1.6M13 8.6h4.6"/><circle F stroke-width=".6" cx="7.6" cy="16" r="1.4"/><circle F stroke-width=".6" cx="12" cy="16" r="1.4"/><circle F stroke-width=".6" cx="16.4" cy="16" r="1.4"/>"#
            }
            Self::Quest => r#"<path F d="M12 6l5.5 6-5.5 6-5.5-6z"/>"#,
            Self::Loot(k) => match k {
                LootKind::Safe => {
                    r#"<rect x="6.4" y="6.4" width="11.2" height="11.2" rx="1"/><circle cx="12" cy="12" r="2.4"/><path d="M12 9.6V8.8M14.4 12h.8"/>"#
                }
                LootKind::Cash => r#"<rect x="5.4" y="8" width="13.2" height="8" rx="1"/><circle F cx="12" cy="12" r="1.5"/>"#,
                LootKind::Weapon => r#"<rect x="5" y="8.6" width="14" height="7.4" rx=".8"/><path d="M5 12h14M9 12v1.6M15 12v1.6"/>"#,
                LootKind::Ammo => {
                    r#"<path F stroke-width=".8" d="M7 17.4v-6c0-2 .8-3.5 1.8-4.8 1 1.3 1.8 2.8 1.8 4.8v6zM13.4 17.4v-6c0-2 .8-3.5 1.8-4.8 1 1.3 1.8 2.8 1.8 4.8v6z"/>"#
                }
                LootKind::Grenade => r#"<circle F cx="11.6" cy="14" r="3.6"/><path d="M11.6 10V7.2M9.8 7h4.4l2.4 2.2v2"/>"#,
                LootKind::Medical => r#"<path stroke-width="3.6" stroke-linecap="butt" d="M12 6.6v10.8M6.6 12h10.8"/>"#,
                LootKind::Tech => r#"<rect x="5.8" y="6.8" width="12.4" height="7.8" rx="1"/><path d="M12 14.6v2.6M9 17.4h6"/>"#,
                LootKind::Tools => r#"<rect x="5.4" y="10" width="13.2" height="7" rx="1"/><path d="M9.4 10V7.8h5.2V10M5.4 13.2h13.2"/>"#,
                LootKind::Stash => {
                    r#"<path d="M5.6 11.4h12.8M12 5.4v3.8M10.2 7.6l1.8 1.8 1.8-1.8"/><rect F x="8.4" y="13.8" width="7.2" height="3.4" rx=".5"/>"#
                }
                LootKind::Bag => {
                    r#"<path F stroke-width="1" d="M6.4 11h11.2l1.2 5.8H5.2z"/><path d="M9.2 10.8V9.4a2.8 2.8 0 0 1 5.6 0v1.4"/>"#
                }
                LootKind::Clothes => {
                    r#"<path F stroke-width="1" d="M9.6 6.6L6 8.8l1 3.2 1.7-.6v6h6.6v-6l1.7.6 1-3.2-3.6-2.2c-.7 1.3-4.1 1.3-4.8 0z"/>"#
                }
                LootKind::Drawer => {
                    r#"<rect x="6.4" y="6.4" width="11.2" height="11.2" rx=".8"/><path d="M6.4 12h11.2M11 9.2h2M11 14.8h2"/>"#
                }
                LootKind::Crate => r#"<rect x="6.4" y="6.4" width="11.2" height="11.2"/><path d="M6.4 6.4l11.2 11.2M17.6 6.4L6.4 17.6"/>"#,
                LootKind::Food => r#"<ellipse cx="12" cy="8" rx="4.2" ry="1.7"/><path d="M7.8 8v8c0 2.2 8.4 2.2 8.4 0V8"/>"#,
                LootKind::Body => {
                    r#"<path F stroke-width="1" d="M12 6.2c-3.2 0-5.2 2.1-5.2 4.8 0 1.7.8 2.9 2 3.6v2.6h6.4v-2.6c1.2-.7 2-1.9 2-3.6 0-2.7-2-4.8-5.2-4.8z"/><circle fill="BG" stroke="none" cx="9.9" cy="11.2" r="1.35"/><circle fill="BG" stroke="none" cx="14.1" cy="11.2" r="1.35"/>"#
                }
            },
        }
    }

    /// Виходи, переходи й БТР — суцільні, щоб було видно серед решти.
    fn solid(self) -> bool {
        matches!(self, Self::Exit | Self::Transit | Self::Btr)
    }
}

fn atlas_svg() -> String {
    const DARK: &str = "#0c0e10";
    let (w, h) = (COLS as f32 * UNIT, ROWS as f32 * UNIT);
    let mut s = format!(r#"<svg xmlns="http://www.w3.org/2000/svg" width="{w}" height="{h}" viewBox="0 0 {w} {h}">"#);
    for icon in PLAIN.into_iter().chain(LootKind::ALL.map(MapIcon::Loot)) {
        let i = icon.cell();
        let (x, y) = ((i % COLS) as f32 * UNIT, (i / COLS) as f32 * UNIT);
        let (disc, ink, ring) = if icon.solid() { ("#fff", DARK, DARK) } else { (DARK, "#fff", "#fff") };
        let glyph = icon.glyph().replace(" F ", &format!(" fill=\"{ink}\" ")).replace("BG", disc);
        s.push_str(&format!(
            r#"<g transform="translate({x} {y})"><circle cx="12" cy="12" r="11" fill="{disc}" stroke="{ring}" stroke-width="1.2"/>"#
        ));
        s.push_str(&format!(
            r#"<g fill="none" stroke="{ink}" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round">{glyph}</g></g>"#
        ));
    }
    s.push_str("</svg>");
    s
}

fn atlas() -> Option<ColorImage> {
    use resvg::{tiny_skia, usvg};
    let tree = usvg::Tree::from_str(&atlas_svg(), &usvg::Options::default(), &usvg::Resolvers::default()).ok()?;
    let (w, h) = ((COLS as f32 * UNIT * SCALE) as u32, (ROWS as f32 * UNIT * SCALE) as u32);
    let mut px = tiny_skia::Pixmap::new(w, h)?;
    resvg::render(&tree, tiny_skia::Transform::from_scale(SCALE, SCALE), &mut px.as_mut());
    Some(ColorImage::from_rgba_premultiplied([w as usize, h as usize], px.data()))
}

/// Готова текстура з іконками.
#[derive(Clone)]
pub struct Icons(egui::TextureHandle);

impl Icons {
    pub fn new(ctx: &egui::Context) -> Self {
        let img = atlas().unwrap_or_else(|| ColorImage::filled([1, 1], Color32::WHITE));
        Self(ctx.load_texture("map_icons", img, egui::TextureOptions::LINEAR))
    }

    /// Іконка радіусом `r` із центром у `p`.
    pub fn paint(&self, painter: &egui::Painter, icon: MapIcon, p: Pos2, r: f32, color: Color32) {
        let i = icon.cell();
        let cell = Vec2::new(1.0 / COLS as f32, 1.0 / ROWS as f32);
        let uv = Rect::from_min_size(Pos2::new((i % COLS) as f32 * cell.x, (i / COLS) as f32 * cell.y), cell);
        let side = r * UNIT / DISC;
        painter.image(self.0.id(), Rect::from_center_size(p, Vec2::splat(side)), uv, color);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_icon_is_drawn() {
        let img = atlas().expect("SVG з іконками читається");
        let side = (UNIT * SCALE) as usize;
        for icon in PLAIN.into_iter().chain(LootKind::ALL.map(MapIcon::Loot)) {
            let i = icon.cell();
            let (x0, y0) = ((i % COLS) * side, (i / COLS) * side);
            // У середині клітинки є і світле, і темне: малюнок на кружечку.
            let mid = (side / 4..side * 3 / 4).flat_map(|y| (side / 4..side * 3 / 4).map(move |x| (x, y)));
            let px: Vec<u8> = mid.map(|(x, y)| img.pixels[(y0 + y) * img.size[0] + x0 + x].r()).collect();
            assert!(px.iter().any(|v| *v > 200) && px.iter().any(|v| *v < 60), "{icon:?}");
        }
    }

    #[test]
    fn container_kinds() {
        for (slug, kind) in [
            ("weapon-box", LootKind::Weapon),
            ("wooden-ammo-box", LootKind::Ammo),
            ("bank-cash-register", LootKind::Cash),
            ("bank-safe", LootKind::Safe),
            ("medical-supply-crate", LootKind::Medical),
            ("ration-supply-crate", LootKind::Food),
            ("technical-supply-crate", LootKind::Tech),
            ("buried-barrel-cache", LootKind::Stash),
            ("duffle-bag", LootKind::Bag),
            ("medbag", LootKind::Medical),
            ("dead-scav", LootKind::Body),
            ("wooden-crate", LootKind::Crate),
        ] {
            assert_eq!(LootKind::from_slug(slug), kind, "{slug}");
        }
    }
}
