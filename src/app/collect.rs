//! Іконка предмета й лічильник «−»/«+» — спільні для вкладок.

use eframe::egui::{self, RichText, Vec2};

use super::theme;
use crate::i18n::tr;
use crate::images::ImageCache;

/// Іконка предмета (поки вантажиться — порожнє місце того ж розміру).
pub fn icon(images: &mut ImageCache, ui: &mut egui::Ui, url: Option<&str>, size: f32) {
    let tex = url.and_then(|u| images.get(u));
    match tex {
        Some(t) => {
            let s = t.size_vec2();
            let k = size / s.x.max(s.y).max(1.0);
            ui.add(egui::Image::new(egui::load::SizedTexture::new(t.id(), s * k)));
        }
        None => {
            ui.allocate_exact_size(Vec2::splat(size), egui::Sense::hover());
        }
    }
}

/// Лічильник «−  N  +». Повертає нове значення, якщо його змінили.
pub fn counter(ui: &mut egui::Ui, id: &str, value: i64) -> Option<i64> {
    let mut out = None;
    ui.push_id(id, |ui| {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            ui.spacing_mut().interact_size.y = 22.0;
            let small = |t: &str| egui::Button::new(RichText::new(t).size(11.0)).min_size(Vec2::splat(22.0));
            if ui.add(small(theme::I_MINUS)).on_hover_text(tr("Мінус один")).clicked() && value > 0 {
                out = Some(value - 1);
            }
            let mut v = value;
            if ui
                .add(egui::DragValue::new(&mut v).range(0..=99_999).speed(0.2))
                .changed()
            {
                out = Some(v);
            }
            if ui.add(small(theme::I_PLUS)).on_hover_text(tr("Плюс один")).clicked() {
                out = Some(value + 1);
            }
        });
    });
    out
}
