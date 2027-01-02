//! Історія переходів, як у браузері: бокові кнопки миші (або Alt+←/→) — назад і вперед.

use eframe::egui;

use super::{App, QuestView, Tab};

/// Що саме відкрито: вкладка і вибране в ній.
#[derive(Clone, PartialEq, Eq)]
pub(super) struct Page {
    tab: Tab,
    item: Option<String>,
    trade: Option<String>,
    task: Option<String>,
    quest_view: QuestView,
    station: Option<String>,
    map: Option<String>,
    boss: Option<String>,
    chapter: Option<String>,
    wiki: Option<String>,
}

pub(super) struct History {
    pages: Vec<Page>,
    pos: usize,
    /// Натиснута кнопка в інтерфейсі: 	rue — вперед.
    asked: Option<bool>,
}

impl Default for History {
    fn default() -> Self {
        Self { pages: Vec::new(), pos: 0, asked: None }
    }
}

/// Скільки сторінок пам'ятаємо.
const LIMIT: usize = 100;

impl History {
    /// Запам'ятати сторінку, якщо вона змінилась (як новий перехід: «вперед» забувається).
    fn visit(&mut self, page: Page) {
        if self.pages.get(self.pos) == Some(&page) {
            return;
        }
        if !self.pages.is_empty() {
            self.pages.truncate(self.pos + 1);
        }
        self.pages.push(page);
        if self.pages.len() > LIMIT {
            self.pages.remove(0);
        }
        self.pos = self.pages.len() - 1;
    }

    pub(super) fn go(&mut self, forward: bool) {
        self.asked = Some(forward);
    }

    fn back(&mut self) -> Option<Page> {
        (self.pos > 0).then(|| {
            self.pos -= 1;
            self.pages[self.pos].clone()
        })
    }

    fn forward(&mut self) -> Option<Page> {
        (self.pos + 1 < self.pages.len()).then(|| {
            self.pos += 1;
            self.pages[self.pos].clone()
        })
    }
}

impl App {
    fn current_page(&self) -> Page {
        Page {
            tab: self.tab,
            item: self.selected_item.clone(),
            trade: self.trade.selected.clone(),
            task: self.selected_task.clone(),
            quest_view: self.quest_view,
            station: self.selected_station.clone(),
            map: self.selected_map.clone(),
            boss: self.boss_view.selected.clone(),
            chapter: self.story.selected.clone(),
            wiki: self.wiki.selected.clone(),
        }
    }

    fn open_page(&mut self, p: Page) {
        self.tab = p.tab;
        self.selected_item = p.item;
        self.trade.selected = p.trade;
        self.selected_task = p.task;
        self.quest_view = p.quest_view;
        self.selected_station = p.station;
        self.selected_map = p.map;
        self.boss_view.selected = p.boss;
        self.story.selected = p.chapter;
        self.wiki.selected = p.wiki;
    }

    /// Викликати раз на кадр, після малювання: кнопки «назад/вперед» і запис переходів.
    pub(super) fn navigation(&mut self, ctx: &egui::Context) {
        let (back, forward) = ctx.input(|i| {
            let alt = i.modifiers.alt;
            (
                i.pointer.button_pressed(egui::PointerButton::Extra1) || (alt && i.key_pressed(egui::Key::ArrowLeft)),
                i.pointer.button_pressed(egui::PointerButton::Extra2) || (alt && i.key_pressed(egui::Key::ArrowRight)),
            )
        });
        let asked = self.history.asked.take();
        let (back, forward) = (back || asked == Some(false), forward || asked == Some(true));
        // Спершу записуємо те, що змінилось за цей кадр, потім ідемо назад чи вперед.
        let page = self.current_page();
        self.history.visit(page);
        let target = if back {
            self.history.back()
        } else if forward {
            self.history.forward()
        } else {
            None
        };
        if let Some(p) = target {
            self.open_page(p);
            ctx.request_repaint();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn page(tab: Tab, task: Option<&str>) -> Page {
        Page {
            tab,
            item: None,
            trade: None,
            task: task.map(String::from),
            quest_view: QuestView::Details,
            station: None,
            map: None,
            boss: None,
            chapter: None,
            wiki: None,
        }
    }

    #[test]
    fn back_and_forward_like_a_browser() {
        let mut h = History::default();
        let (a, b, c, d) = (page(Tab::Prices, None), page(Tab::Quests, None), page(Tab::Quests, Some("x")), page(Tab::Maps, None));
        h.visit(a.clone());
        h.visit(b.clone());
        h.visit(b.clone());
        h.visit(c.clone());
        assert!(h.back() == Some(b.clone()));
        assert!(h.back() == Some(a.clone()));
        assert!(h.back().is_none(), "далі назад нікуди");
        assert!(h.forward() == Some(b.clone()));
        // Новий перехід з середини історії забуває «вперед».
        h.visit(d.clone());
        assert!(h.forward().is_none());
        assert!(h.back() == Some(b));
    }
}
