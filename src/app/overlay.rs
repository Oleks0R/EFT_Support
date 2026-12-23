//! Компактне вікно цін поверх гри. Відкривається глобальною гарячою клавішею (за замовчуванням
//! Ctrl+Shift+F), навіть коли програма згорнута в трей. Esc або та сама клавіша — сховати.
//!
//! Це звичайне вікно Windows «завжди поверх інших»: програма не читає пам'ять гри, нічого
//! в неї не впроваджує й не знімає екран. Поверх гри його видно лише в режимі «Без рамки».

use std::sync::atomic::{AtomicU32, Ordering};

use eframe::egui::{self, Key, Modifiers, RichText};
use global_hotkey::hotkey::HotKey;
use global_hotkey::{GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState};

use super::{App, GOLD, collect, fmt_rub, search, theme};
use crate::i18n::{fold, tr};

pub const DEFAULT_HOTKEY: &str = "Ctrl+Shift+F";
/// Скільки останніх запитів пам'ятати.
const RECENT: usize = 6;
const MAX_HITS: usize = 20;

/// Скільки разів натиснули гарячу клавішу (лічильник з обробника Windows).
static PRESSED: AtomicU32 = AtomicU32::new(0);

fn viewport_id() -> egui::ViewportId {
    egui::ViewportId::from_hash_of("price_overlay")
}

#[derive(Default)]
pub(super) struct OverlayState {
    manager: Option<GlobalHotKeyManager>,
    registered: Option<HotKey>,
    /// Помилка реєстрації гарячої клавіші (напр. зайнята іншою програмою).
    pub(super) error: Option<String>,
    /// Налаштування чекає, поки користувач натисне нову комбінацію.
    pub(super) capturing: bool,
    open: bool,
    focus_field: bool,
    seen_pressed: u32,
    /// Вікно вже отримувало фокус (щоб ховати його, коли фокус піде).
    had_focus: bool,
    /// Вікно, яке було активним до появи (гра) — повертаємо йому фокус.
    prev_foreground: isize,
    /// Положення й розмір вікна на екрані (щоб запам'ятати при закритті).
    last_rect: Option<egui::Rect>,
    query: String,
    cached_for: String,
    hits: Vec<usize>,
    sel: usize,
}

/// Комбінація з події клавіатури, напр. «Ctrl+Shift+F». `None` — без модифікатора (крім F1–F24).
pub(super) fn combo_from(key: Key, m: Modifiers) -> Option<String> {
    let name = key.name();
    let f_key = name.len() > 1 && name.starts_with('F') && name[1..].chars().all(|c| c.is_ascii_digit());
    if !(m.ctrl || m.alt || m.shift || f_key) {
        return None;
    }
    let mut s = String::new();
    if m.ctrl {
        s.push_str("Ctrl+");
    }
    if m.alt {
        s.push_str("Alt+");
    }
    if m.shift {
        s.push_str("Shift+");
    }
    s.push_str(name);
    s.parse::<HotKey>().is_ok().then_some(s)
}

#[cfg(windows)]
fn foreground() -> isize {
    unsafe { windows_sys::Win32::UI::WindowsAndMessaging::GetForegroundWindow() as isize }
}
#[cfg(not(windows))]
fn foreground() -> isize {
    0
}

#[cfg(windows)]
fn set_foreground(h: isize) {
    if h != 0 {
        unsafe {
            windows_sys::Win32::UI::WindowsAndMessaging::SetForegroundWindow(h as _);
        }
    }
}
#[cfg(not(windows))]
fn set_foreground(_h: isize) {}

impl App {
    /// Зареєструвати (або зняти) гарячу клавішу за налаштуваннями. Викликати з головного потоку.
    pub(super) fn overlay_apply_hotkey(&mut self, ctx: &egui::Context) {
        let o = &mut self.overlay;
        if o.manager.is_none() {
            match GlobalHotKeyManager::new() {
                Ok(m) => {
                    let ctx = ctx.clone();
                    GlobalHotKeyEvent::set_event_handler(Some(move |e: GlobalHotKeyEvent| {
                        if e.state() == HotKeyState::Pressed {
                            PRESSED.fetch_add(1, Ordering::Relaxed);
                            ctx.request_repaint();
                        }
                    }));
                    o.manager = Some(m);
                }
                Err(e) => {
                    o.error = Some(e.to_string());
                    return;
                }
            }
        }
        let Some(m) = &o.manager else { return };
        if let Some(old) = o.registered.take() {
            let _ = m.unregister(old);
        }
        o.error = None;
        if !self.progress.overlay_enabled || o.capturing {
            return;
        }
        let combo = &self.progress.overlay_hotkey;
        match combo.parse::<HotKey>() {
            Ok(hk) => match m.register(hk) {
                Ok(()) => o.registered = Some(hk),
                Err(_) => o.error = Some(tf!("Комбінація {} уже зайнята іншою програмою — оберіть іншу.", combo)),
            },
            Err(_) => o.error = Some(tf!("Не вдалося розпізнати комбінацію {}", combo)),
        }
    }

    /// Відкрити вікно цін (кнопка в налаштуваннях і знімки екрана).
    pub(super) fn overlay_open(&mut self, ctx: &egui::Context, query: Option<&str>) {
        if !self.overlay.open {
            self.overlay.prev_foreground = foreground();
            self.overlay.open = true;
            self.overlay.had_focus = false;
        }
        // Щоразу новий пошук; останні запити — під полем.
        self.overlay.query = query.unwrap_or_default().to_string();
        self.overlay.focus_field = true;
        ctx.send_viewport_cmd_to(viewport_id(), egui::ViewportCommand::Focus);
        ctx.request_repaint();
    }

    fn overlay_close(&mut self, give_back_focus: bool) {
        let o = &mut self.overlay;
        if !o.open {
            return;
        }
        o.open = false;
        if let Some(r) = o.last_rect {
            self.progress.overlay_pos = Some([r.left(), r.top()]);
            self.progress.overlay_size = Some([r.width(), r.height()]);
        }
        let q = o.query.trim().to_string();
        if q.chars().count() >= 2 && !o.hits.is_empty() {
            self.progress.overlay_recent.retain(|r| fold(r) != fold(&q));
            self.progress.overlay_recent.insert(0, q);
            self.progress.overlay_recent.truncate(RECENT);
        }
        self.progress.save();
        if give_back_focus {
            set_foreground(o.prev_foreground);
        }
    }

    /// Щокадрово (і коли головне вікно сховане в трей): гаряча клавіша й саме вікно.
    pub(super) fn overlay_logic(&mut self, ctx: &egui::Context) {
        let n = PRESSED.load(Ordering::Relaxed);
        if n != self.overlay.seen_pressed {
            self.overlay.seen_pressed = n;
            let focused = ctx.input(|i| i.raw.viewports.get(&viewport_id()).and_then(|v| v.focused)) == Some(true);
            if self.overlay.open && focused {
                self.overlay_close(true);
            } else {
                self.overlay_open(ctx, None);
            }
        }
        // Вікно створюємо один раз, поки головне вікно видиме, а далі лише показуємо й ховаємо:
        // сховане чи згорнуте головне вікно eframe малює поза циклом подій, і створити нове
        // вікно тоді не можна (egui панікує).
        let exists = ctx.input(|i| i.raw.viewports.contains_key(&viewport_id()));
        let root_hidden = crate::tray::HIDDEN.load(Ordering::Relaxed) || ctx.input(|i| i.viewport().minimized) == Some(true);
        if !exists && (root_hidden || !self.progress.overlay_enabled) {
            return;
        }
        let size = self.progress.overlay_size.unwrap_or([460.0, 420.0]);
        let mut builder = egui::ViewportBuilder::default()
            .with_visible(self.overlay.open)
            .with_title(tr("EFT Помічник — ціни"))
            .with_inner_size(size)
            .with_min_inner_size([340.0, 220.0])
            .with_decorations(false)
            .with_transparent(true)
            .with_always_on_top()
            .with_taskbar(false)
            .with_resizable(true)
            .with_icon(std::sync::Arc::new(crate::tray::window_icon()));
        if let Some(p) = self.progress.overlay_pos {
            builder = builder.with_position(p);
        }
        ctx.show_viewport_immediate(viewport_id(), builder, |ui, _class| self.overlay_ui(ui));
    }

    fn overlay_hits(&self, q: &str) -> Vec<usize> {
        let mut v: Vec<(u8, usize, usize)> = self
            .items
            .data
            .iter()
            .enumerate()
            .filter_map(|(k, i)| {
                let s = search::score(q, &i.name, self.alt_items.get(&i.id)).or_else(|| {
                    let sh = fold(&i.short_name);
                    if sh == q {
                        Some(0)
                    } else {
                        sh.starts_with(q).then_some(1)
                    }
                })?;
                Some((s, i.name.len(), k))
            })
            .collect();
        v.sort();
        v.into_iter().take(MAX_HITS).map(|(_, _, k)| k).collect()
    }

    fn overlay_ui(&mut self, ui: &mut egui::Ui) {
        if !self.overlay.open {
            return;
        }
        let ctx = ui.ctx().clone();
        let (focused, close_req, rect) = ui.input(|i| {
            let v = i.viewport();
            (v.focused, v.close_requested(), v.outer_rect)
        });
        if rect.is_some() {
            self.overlay.last_rect = rect;
        }
        if close_req {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.overlay_close(true);
            return;
        }
        match focused {
            Some(true) => self.overlay.had_focus = true,
            Some(false) if self.overlay.had_focus && self.progress.overlay_hide_on_blur => {
                // Клацнули в гру чи інше вікно — ховаємось, фокус уже там.
                self.overlay_close(false);
                return;
            }
            _ => {}
        }
        if ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
            self.overlay_close(true);
            return;
        }

        let alpha = (self.progress.overlay_opacity.clamp(0.5, 1.0) * 255.0) as u8;
        let bg = egui::Color32::from_rgba_unmultiplied(13, 14, 14, alpha);
        egui::CentralPanel::default()
            .frame(
                egui::Frame::new()
                    .fill(bg)
                    .stroke(egui::Stroke::new(1.0, theme::BORDER))
                    .inner_margin(egui::Margin::same(10)),
            )
            .show(ui, |ui| {
                self.overlay_header(ui);
                ui.add_space(6.0);
                let w = ui.available_width();
                let edit = theme::search(ui, &mut self.overlay.query, tr("Назва або скорочення предмета…"), w);
                if self.overlay.focus_field {
                    // Щойно показане вікно — забрати фокус (гра його віддасть: клавішу натиснули нам).
                    ui.ctx().send_viewport_cmd(egui::ViewportCommand::Focus);
                    edit.request_focus();
                    self.overlay.focus_field = false;
                }
                let q = fold(self.overlay.query.trim());
                // Індекси дійсні лише для цього списку предметів: після оновлення даних — заново.
                let key = format!("{q}|{}|{:?}", self.items.data.len(), self.items.fetched_at);
                if key != self.overlay.cached_for {
                    self.overlay.hits = if q.chars().count() >= 2 { self.overlay_hits(&q) } else { Vec::new() };
                    self.overlay.cached_for = key;
                    self.overlay.sel = 0;
                }
                let (down, up) = ui.input_mut(|i| {
                    (i.consume_key(Modifiers::NONE, Key::ArrowDown), i.consume_key(Modifiers::NONE, Key::ArrowUp))
                });
                let n = self.overlay.hits.len();
                if down && n > 0 {
                    self.overlay.sel = (self.overlay.sel + 1).min(n - 1);
                }
                if up {
                    self.overlay.sel = self.overlay.sel.saturating_sub(1);
                }
                ui.add_space(6.0);
                if q.chars().count() < 2 {
                    self.overlay_recent(ui);
                } else if self.overlay.hits.is_empty() {
                    ui.label(theme::muted(tr("Нічого не знайдено")));
                } else {
                    self.overlay_list(ui, down || up);
                }
            });
    }

    /// Заголовок: за нього вікно можна перетягувати.
    fn overlay_header(&mut self, ui: &mut egui::Ui) {
        let resp = ui
            .horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                ui.label(RichText::new(theme::I_PRICES).color(GOLD).family(theme::heading()));
                ui.label(RichText::new(tr("Ціни")).family(theme::heading()).color(theme::TEXT));
                ui.label(theme::small(tf!("{} або Esc — сховати", self.progress.overlay_hotkey)));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let close = ui
                        .add(egui::Button::new(RichText::new(theme::I_CLOSE).size(12.0).color(theme::MUTED)).frame(false))
                        .on_hover_text(tr("Сховати"));
                    if close.clicked() {
                        self.overlay_close(true);
                    }
                });
            })
            .response;
        let drag = ui.interact(resp.rect, egui::Id::new("overlay_drag"), egui::Sense::drag());
        if drag.drag_started() {
            ui.ctx().send_viewport_cmd(egui::ViewportCommand::StartDrag);
        }
    }

    fn overlay_recent(&mut self, ui: &mut egui::Ui) {
        if self.progress.overlay_recent.is_empty() {
            ui.label(theme::small(tr("Введіть хоча б 2 літери. Стрілки — вибір, Esc — сховати. Вікно видно поверх гри, якщо в налаштуваннях гри режим «Без рамки».")));
            return;
        }
        ui.label(RichText::new(tr("Останні запити").to_uppercase()).size(11.0).color(theme::MUTED).family(theme::heading()));
        let mut pick = None;
        ui.horizontal_wrapped(|ui| {
            for r in &self.progress.overlay_recent {
                if theme::chip(ui, r, theme::TEXT, theme::CARD_HI).clicked() {
                    pick = Some(r.clone());
                }
            }
        });
        if let Some(q) = pick {
            self.overlay.query = q;
            self.overlay.focus_field = true;
        }
    }

    fn overlay_list(&mut self, ui: &mut egui::Ui, scroll_to_sel: bool) {
        let hits = self.overlay.hits.clone();
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            for (k, idx) in hits.into_iter().enumerate() {
                let Some(item) = self.items.data.get(idx).cloned() else { continue };
                let uses = self.item_uses(&item.id);
                let sel = k == self.overlay.sel;
                let resp = theme::row(ui, sel, 74.0, |ui| {
                    ui.spacing_mut().item_spacing.x = 10.0;
                    collect::icon(&mut self.images, ui, item.icon_link.as_deref(), 44.0);
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 2.0;
                        ui.spacing_mut().interact_size.y = 16.0;
                        ui.add(egui::Label::new(RichText::new(&item.name).color(theme::TEXT)).truncate());
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 4.0;
                            match item.flea() {
                                Some(p) => {
                                    ui.label(theme::small(tr("Барахолка")));
                                    ui.label(RichText::new(fmt_rub(p)).color(GOLD).size(12.5));
                                    if let Some(t) = item.price_time() {
                                        ui.label(theme::small(format!("({})", super::ago(t))));
                                    }
                                    ui.label(theme::small(tf!("· {} за клітинку", fmt_rub(item.per_slot()))));
                                }
                                None => {
                                    ui.label(theme::small(tr("не продається на барахолці")));
                                }
                            }
                        });
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 4.0;
                            if let Some(t) = item.best_trader().filter(|t| t.price_rub.unwrap_or(0) > 0) {
                                ui.label(theme::small(&t.vendor.name));
                                ui.label(RichText::new(fmt_rub(t.price_rub.unwrap_or(0))).color(theme::TEXT).size(12.0));
                            }
                            overlay_need_chips(ui, &uses);
                        });
                    });
                });
                if sel && scroll_to_sel {
                    resp.scroll_to_me(None);
                }
                if resp.hovered() {
                    self.overlay.sel = k;
                }
            }
        });
    }
}

/// Позначки «потрібно»: схованка, квести (скільки штук) і Kappa.
fn overlay_need_chips(ui: &mut egui::Ui, uses: &[super::ItemUse]) {
    let hideout: i64 = uses.iter().filter(|u| u.hideout).map(|u| u.count).sum();
    let quest: i64 = uses.iter().filter(|u| !u.hideout && !u.key).map(|u| u.count).sum();
    let kappa = uses.iter().any(|u| u.kappa);
    let fir = uses.iter().any(|u| u.fir);
    if hideout == 0 && quest == 0 {
        return;
    }
    ui.add_space(4.0);
    if quest > 0 {
        theme::chip(ui, tf!("квести ×{}", quest), theme::BLUE, theme::BLUE_BG);
    }
    if hideout > 0 {
        theme::chip(ui, tf!("схованка ×{}", hideout), theme::GREEN, theme::GREEN_BG);
    }
    if kappa {
        theme::chip(ui, "Kappa", GOLD, theme::ACCENT_BG);
    }
    if fir {
        theme::chip(ui, "FIR", theme::RED, theme::RED_BG);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn combos_need_a_modifier_and_parse() {
        let ctrl_shift = Modifiers { ctrl: true, shift: true, ..Default::default() };
        assert_eq!(combo_from(Key::F, ctrl_shift).as_deref(), Some("Ctrl+Shift+F"));
        assert_eq!(combo_from(Key::F, Modifiers::NONE), None);
        assert_eq!(combo_from(Key::F9, Modifiers::NONE).as_deref(), Some("F9"));
        assert!(DEFAULT_HOTKEY.parse::<HotKey>().is_ok());
    }
}
