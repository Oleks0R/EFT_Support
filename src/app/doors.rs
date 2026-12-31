//! Віконце замкнених дверей на мапі: який ключ потрібен і що всередині.

use eframe::egui::{self, RichText};

use super::{GOLD, GREEN, collect, fmt_rub, keys, theme};
use crate::api::{Item, Lock, MapInfo, Task};
use crate::i18n::tr;
use crate::images::ImageCache;
use crate::key_loot;
use crate::mapview::MapAction;
use crate::quests;
use crate::store::Progress;

pub(super) struct Doors<'a> {
    pub map: &'a MapInfo,
    pub items: &'a [Item],
    pub tasks: &'a [Task],
    pub progress: &'a Progress,
}

fn row(ui: &mut egui::Ui, title: &str, text: String) {
    if !text.is_empty() {
        ui.add(egui::Label::new(theme::small(title)).wrap());
        ui.add(egui::Label::new(RichText::new(text).size(14.0)).wrap());
        ui.add_space(3.0);
    }
}

fn counted(list: impl IntoIterator<Item = (String, usize)>) -> String {
    let one = |(name, n): (String, usize)| if n > 1 { format!("{name} ×{n}") } else { name };
    list.into_iter().map(one).collect::<Vec<_>>().join(", ")
}

impl Doors<'_> {
    pub fn show(&self, ui: &mut egui::Ui, images: &mut ImageCache, lock: &Lock) -> Option<MapAction> {
        let mut act = None;
        let key = lock.key.as_ref().filter(|k| !k.id.is_empty());
        let item = key.and_then(|k| self.items.iter().find(|i| i.id == k.id));
        ui.horizontal_top(|ui| {
            let icon = item.and_then(|i| i.icon_link.as_deref()).or_else(|| key.and_then(|k| k.icon_link.as_deref()));
            collect::icon(images, ui, icon, 44.0);
            ui.vertical(|ui| {
                ui.set_width(ui.available_width() - 40.0);
                ui.spacing_mut().item_spacing.y = 2.0;
                ui.label(theme::small(if lock.lock_type == "trunk" { tr("Багажник. Потрібен ключ:") } else { tr("Двері. Потрібен ключ:") }));
                let name = key.map(|k| k.name.as_str()).filter(|n| !n.is_empty()).unwrap_or(tr("Який саме ключ, невідомо"));
                ui.add(egui::Label::new(RichText::new(name).strong().size(15.0)).wrap());
            });
            if theme::icon_button(ui, theme::I_CLOSE, tr("Закрити")).clicked() {
                act = Some(MapAction::CloseDoor);
            }
        });
        if lock.needs_power {
            ui.label(RichText::new(theme::with_icon(theme::I_WARN, tr("потрібне живлення"))).size(12.5).color(GOLD));
        }
        let Some(key) = key else { return act };
        ui.horizontal_wrapped(|ui| {
            let mut own = self.progress.has_key(&key.id);
            if ui.checkbox(&mut own, tr("У мене є цей ключ")).changed() {
                act = Some(MapAction::OwnKey(key.id.clone(), own));
            }
            if let Some(p) = item.and_then(|i| i.flea().or_else(|| i.buy_cost())) {
                ui.label(RichText::new(fmt_rub(p)).color(GOLD));
            }
        });
        ui.separator();

        egui::ScrollArea::vertical().max_height(300.0).show(ui, |ui| {
            ui.label(RichText::new(tr("Що всередині")).family(theme::semibold()).color(theme::ACCENT));
            self.inside(ui, &key.id, lock);
            if let Some((_, Some(avg))) = keys::farm(&key.id) {
                ui.label(tf!("Середній лут за відкриття: {}", fmt_rub(avg)));
            }
            let need: Vec<&Task> = self
                .tasks
                .iter()
                .filter(|t| quests::for_faction(t, self.progress) && !quests::closed(t, self.progress))
                .filter(|t| t.objectives.iter().any(|o| o.key_options().any(|opt| opt.iter().any(|k| k.id == key.id))))
                .collect();
            if !need.is_empty() {
                ui.add_space(4.0);
                ui.label(RichText::new(tr("Потрібен для квестів")).family(theme::semibold()).color(theme::ACCENT));
                for t in need {
                    if ui.link(&t.name).on_hover_text(tr("Відкрити квест")).clicked() {
                        act = Some(MapAction::OpenTask(t.id.clone()));
                    }
                }
            }
        });
        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            if ui.add(theme::primary(theme::with_icon(theme::I_KEY, tr("Докладніше про ключ")))).clicked() {
                act = Some(MapAction::OpenKey(key.id.clone()));
            }
            if let Some(w) = item.and_then(|i| i.wiki_link.as_ref())
                && ui
                    .button(theme::with_icon(theme::I_LINK, "Wiki"))
                    .on_hover_text(tr("За Escape from Tarkov Wiki (CC BY-NC-SA) і tarkov.dev"))
                    .clicked()
            {
                let _ = open::that(w);
            }
        });
        act
    }

    fn inside(&self, ui: &mut egui::Ui, key: &str, lock: &Lock) {
        let note = key_loot::note(key);
        if let Some(n) = note {
            ui.add(egui::Label::new(RichText::new(n).size(14.0)).wrap());
            ui.add_space(3.0);
        }
        let rooms = key_loot::rooms(key);
        for r in &rooms {
            if !r.title.is_empty() {
                ui.label(RichText::new(&r.title).strong().color(GREEN));
            }
            row(ui, tr("Контейнери"), counted(r.boxes.iter().map(|(n, c)| (n.to_string(), *c))));
            row(ui, tr("Лежить відкрито"), r.loot.join(", "));
            let names = r.items.iter().filter_map(|id| self.items.iter().find(|i| i.id == *id)).map(|i| i.name.as_str());
            row(ui, tr("Може з'явитися"), names.collect::<Vec<_>>().join(", "));
        }
        if rooms.is_empty() && note.is_none() {
            // На вікі про ці двері нічого немає: рахуємо контейнери поруч.
            let near = lock.position.map(|p| keys::boxes_near(self.map, &p)).unwrap_or_default();
            if near.is_empty() {
                ui.label(theme::muted(tr("Що за цими дверима, поки невідомо.")));
            } else {
                row(ui, tr("Контейнери поруч із дверима (приблизно)"), counted(near));
            }
        }
    }
}