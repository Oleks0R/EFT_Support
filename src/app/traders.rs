//! Смуга торговців над вкладкою «Квести», як у грі: портрет, кількість доступних квестів
//! і прогрес. Клік відбирає квести торговця, повторний клік знімає відбір.

use std::collections::BTreeMap;

use eframe::egui::{self, Align2, Color32, FontId, Pos2, Rect, Sense, Stroke, StrokeKind, Vec2};

use super::{App, GOLD, theme};
use crate::i18n::tr;
use crate::quests::{self, State};
use crate::store::Trust;

/// Порядок торговців як у грі; невідомі — після них, за кількістю квестів.
const ORDER: &[&str] = &[
    "54cb50c76803fa8b248b4571", // Прапор
    "54cb57776803fa99248b456e", // Терапевт
    "579dc571d53a0658a154fbec", // Скупщик
    "58330581ace78e27b8b10cee", // Лижник
    "5935c25fb3acc3127c3d8cd9", // Миротворець
    "5a7c2eca46aef81a7ca2145d", // Механік
    "5ac3b934156ae10c4430e83c", // Барахольник
    "5c0647fdd443bc2504c2d371", // Єгер
    "6617beeaa9cfa777ca915b7c", // Реф
    "638f541a29ffd1183d187f57", // Смотритель
    "656f0f98d80a697f855d34b1", // БТР
];

const CARD_W: f32 = 96.0;
const PHOTO: f32 = 80.0;
const CARD_H: f32 = 154.0;

struct Card {
    id: String,
    name: String,
    /// Доступні + прийняті (без виконаних).
    open: usize,
    active: usize,
    done: usize,
    total: usize,
    /// Коли торговець оновить асортимент (Unix-час).
    reset: Option<u64>,
}

/// «01:46:25» до оновлення асортименту.
fn countdown(secs: u64) -> String {
    format!("{:02}:{:02}:{:02}", secs / 3600, secs / 60 % 60, secs % 60)
}

fn portrait(id: &str) -> String {
    format!("https://assets.tarkov.dev/{id}.webp")
}

impl App {
    pub(super) fn trader_strip(&mut self, ui: &mut egui::Ui) {
        let level = self.progress.level();
        let mut cards: Vec<Card> = Vec::new();
        for t in self.tasks.data.iter().filter(|t| quests::for_faction(t, &self.progress)) {
            if t.trader.id.is_empty() {
                continue;
            }
            let i = match cards.iter().position(|c| c.id == t.trader.id) {
                Some(i) => i,
                None => {
                    cards.push(Card {
                        id: t.trader.id.clone(),
                        name: t.trader.name.clone(),
                        open: 0,
                        active: 0,
                        done: 0,
                        total: 0,
                        reset: None,
                    });
                    cards.len() - 1
                }
            };
            let c = &mut cards[i];
            c.total += 1;
            match quests::state(t, &self.progress, level) {
                State::Done => c.done += 1,
                State::Active => {
                    c.active += 1;
                    c.open += 1;
                }
                State::Available => c.open += 1,
                State::Failed if t.restartable => c.open += 1,
                State::Locked | State::Failed => {}
            }
        }
        if cards.is_empty() {
            return;
        }
        for c in &mut cards {
            c.reset = self
                .traders
                .data
                .iter()
                .find(|t| t.id == c.id)
                .and_then(|t| t.reset_time.as_deref())
                .and_then(crate::market::parse_iso);
        }
        // Відлік іде щосекунди; коли час минув — беремо новий.
        let ctx = ui.ctx().clone();
        ctx.request_repaint_after(std::time::Duration::from_secs(1));
        self.refresh_traders_if_stale(&ctx);
        let rank = |id: &str| ORDER.iter().position(|o| *o == id).unwrap_or(ORDER.len());
        cards.sort_by(|a, b| rank(&a.id).cmp(&rank(&b.id)).then(b.total.cmp(&a.total)));

        let total = Card {
            id: String::new(),
            name: tr("Усі торговці").into(),
            open: cards.iter().map(|c| c.open).sum(),
            active: cards.iter().map(|c| c.active).sum(),
            done: cards.iter().map(|c| c.done).sum(),
            total: cards.iter().map(|c| c.total).sum(),
            reset: None,
        };

        let mut pick: Option<String> = None;
        egui::ScrollArea::horizontal().auto_shrink([false, true]).show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                for c in std::iter::once(&total).chain(cards.iter()) {
                    let selected = if c.id.is_empty() {
                        self.task_trader.is_empty()
                    } else {
                        self.task_trader == c.name
                    };
                    if self.trader_card(ui, c, selected).clicked() {
                        pick = Some(if c.id.is_empty() || selected { String::new() } else { c.name.clone() });
                    }
                }
            });
        });
        if let Some(name) = pick {
            self.task_trader = name;
        }
    }

    /// Рівні довіри й репутація торговців: гравець вказує їх раз, бо логи гри їх не містять.
    pub(super) fn trust_view(&mut self, ui: &mut egui::Ui) {
        struct Row {
            name: String,
            level: bool,
            reputation: bool,
            /// Скільки квестів закрито лише через це ставлення.
            blocked: usize,
        }
        let mut rows: BTreeMap<String, Row> = BTreeMap::new();
        for t in self.tasks.data.iter().filter(|t| quests::for_faction(t, &self.progress)) {
            for r in &t.trader_requirements {
                let row = rows.entry(r.trader.id.clone()).or_insert_with(|| Row { name: r.trader.name.clone(), level: false, reputation: false, blocked: 0 });
                row.level |= r.kind == "level";
                row.reputation |= r.kind == "reputation";
                row.blocked += usize::from(!quests::closed(t, &self.progress) && quests::trust_met(r, &self.progress) == Some(false));
            }
        }
        let rank = |id: &str| ORDER.iter().position(|o| *o == id).unwrap_or(ORDER.len());
        let mut rows: Vec<(String, Row)> = rows.into_iter().filter(|(id, r)| !id.is_empty() && (r.level || r.reputation)).collect();
        rows.sort_by_key(|(id, _)| rank(id));

        ui.label(theme::title(tr("Рівні торговців")));
        ui.add(egui::Label::new(theme::muted(tr("Гра не пише рівень довіри й репутацію в логи. Вкажіть їх раз — і квести, до яких ще не вистачає, зникнуть з «Доступних». Рівень піднімається сам, коли ви берете квест вищого рівня."))).wrap());
        ui.add_space(8.0);
        let mut set: Option<(String, Trust)> = None;
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            for (id, r) in &rows {
                let now = self.progress.trust(id);
                let mut t = now;
                theme::card(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal_wrapped(|ui| {
                        super::collect::icon(&mut self.images, ui, Some(&portrait(id)), 40.0);
                        ui.add_sized([120.0, 20.0], egui::Label::new(egui::RichText::new(&r.name).family(theme::semibold())).truncate());
                        if r.level {
                            ui.label(theme::small(tr("Рівень довіри")));
                            theme::segmented(ui, &mut t.level, &[(0, "—"), (1, "1"), (2, "2"), (3, "3"), (4, "4")]);
                            ui.add_space(8.0);
                        }
                        if r.reputation {
                            ui.label(theme::small(tr("Репутація")));
                            let mut v = t.reputation.unwrap_or(0.0);
                            let known = t.reputation.is_some();
                            let drag = egui::DragValue::new(&mut v)
                                .range(-20.0..=20.0)
                                .speed(0.01)
                                .fixed_decimals(2)
                                .custom_formatter(move |v, _| if known || v != 0.0 { format!("{v:.2}") } else { "—".into() });
                            if ui.add(drag).on_hover_text(tr("Клацніть і введіть число, як у грі, напр. 0.35")).changed() {
                                t.reputation = Some(v);
                            }
                            if known && theme::icon_button(ui, theme::I_CLOSE, tr("Не враховувати")).clicked() {
                                t.reputation = None;
                            }
                        }
                        if r.blocked > 0 {
                            ui.label(theme::small(tf!("ще закрито квестів: {}", r.blocked)));
                        }
                    });
                });
                if t != now {
                    set = Some((id.clone(), t));
                }
                ui.add_space(6.0);
            }
        });
        if let Some((id, t)) = set {
            self.progress.set_trust(&id, t);
            // Рівень не може бути нижчим за той, що видно з узятих квестів.
            quests::raise_trust(&self.tasks.data, &mut self.progress);
            self.progress.save();
            self.implied_sig = Default::default();
        }
    }

    fn trader_card(&mut self, ui: &mut egui::Ui, c: &Card, selected: bool) -> egui::Response {
        let (rect, resp) = ui.allocate_exact_size(Vec2::new(CARD_W, CARD_H), Sense::click());
        let p = ui.painter_at(rect);
        let hovered = resp.hovered();
        let bg = if selected {
            theme::ACCENT_BG
        } else if hovered {
            theme::HOVER
        } else {
            theme::CARD
        };
        p.rect_filled(rect, theme::RF, bg);
        let border = if selected { Stroke::new(2.0, GOLD) } else { Stroke::new(1.0, theme::BORDER) };
        p.rect_stroke(rect, theme::RF, border, StrokeKind::Inside);

        // Портрет (або значок для «Усі»).
        let photo = Rect::from_min_size(rect.min + Vec2::new((CARD_W - PHOTO) / 2.0, 8.0), Vec2::splat(PHOTO));
        let nothing = c.open == 0 && !c.id.is_empty();
        let tint = if nothing && !selected { Color32::from_gray(110) } else { Color32::WHITE };
        if c.id.is_empty() {
            p.rect_filled(photo, theme::RF, theme::FIELD);
            p.text(photo.center(), Align2::CENTER_CENTER, theme::I_QUESTS, FontId::proportional(34.0), GOLD);
        } else {
            let url = portrait(&c.id);
            match self.images.get(&url) {
                Some(tex) => {
                    p.image(
                        tex.id(),
                        photo,
                        Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                        tint,
                    );
                }
                None => {
                    p.rect_filled(photo, theme::RF, theme::FIELD);
                }
            }
            p.rect_stroke(photo, theme::RF, Stroke::new(1.0, Color32::from_black_alpha(160)), StrokeKind::Inside);
        }

        // Значок: скільки квестів можна виконувати зараз.
        if c.open > 0 {
            let text = c.open.to_string();
            let font = FontId::new(12.0, theme::semibold());
            let w = ui.fonts_mut(|f| f.layout_no_wrap(text.clone(), font.clone(), Color32::BLACK).size().x) + 10.0;
            let badge = Rect::from_min_size(Pos2::new(photo.right() - w + 4.0, photo.top() - 4.0), Vec2::new(w, 18.0));
            p.rect_filled(badge, theme::RF, GOLD);
            p.text(badge.center(), Align2::CENTER_CENTER, text, font, Color32::BLACK);
        }

        // Ім'я.
        let name_y = photo.bottom() + 12.0;
        let name_col = if selected { GOLD } else if nothing { theme::MUTED } else { theme::TEXT };
        let mut job = egui::text::LayoutJob::simple_singleline(
            c.name.clone(),
            FontId::new(13.0, theme::semibold()),
            name_col,
        );
        job.wrap = egui::text::TextWrapping::truncate_at_width(CARD_W - 8.0);
        job.halign = egui::Align::Center;
        let galley = ui.fonts_mut(|f| f.layout_job(job));
        p.galley(Pos2::new(rect.center().x, name_y - galley.size().y / 2.0), galley, name_col);

        // Прогрес: виконано з усіх.
        let bar = Rect::from_min_size(Pos2::new(rect.left() + 10.0, rect.bottom() - 40.0), Vec2::new(CARD_W - 20.0, 4.0));
        p.rect_filled(bar, 2.0, theme::FIELD);
        if c.total > 0 && c.done > 0 {
            let k = c.done as f32 / c.total as f32;
            p.rect_filled(Rect::from_min_size(bar.min, Vec2::new(bar.width() * k, bar.height())), 2.0, theme::GREEN);
        }
        p.text(
            Pos2::new(rect.center().x, rect.bottom() - 27.0),
            Align2::CENTER_CENTER,
            format!("{}/{}", c.done, c.total),
            FontId::proportional(11.0),
            theme::MUTED,
        );
        // Відлік до оновлення асортименту, як у грі.
        let now = crate::store::now();
        let restock = match c.reset {
            Some(r) if r > now => Some(countdown(r - now)),
            Some(_) => Some(tr("оновлення…").to_string()),
            None => None,
        };
        if let Some(text) = &restock {
            let soon = c.reset.is_some_and(|r| r <= now + 600);
            // Текст не ширший за картку: довгий обрізається з «…».
            let mut job = egui::text::LayoutJob::single_section(
                format!("{} {}", theme::I_CLOCK, text),
                egui::text::TextFormat::simple(FontId::proportional(11.5), if soon { theme::GREEN } else { theme::TEXT }),
            );
            job.wrap = egui::text::TextWrapping::truncate_at_width(CARD_W - 8.0);
            let g = p.layout_job(job);
            p.galley(Pos2::new(rect.center().x - g.size().x / 2.0, rect.bottom() - 10.0 - g.size().y / 2.0), g, theme::TEXT);
        }

        resp.on_hover_ui(|ui| {
            ui.label(egui::RichText::new(&c.name).strong());
            ui.label(tf!("Можна виконувати зараз: {}", c.open));
            if c.active > 0 {
                ui.label(tf!("з них прийнято: {}", c.active));
            }
            ui.label(tf!("Виконано: {} з {}", c.done, c.total));
            if let Some(text) = &restock {
                ui.label(tf!("Оновлення асортименту через {}", text));
            }
        })
    }
}
