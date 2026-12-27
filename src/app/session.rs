//! Пам'ять вікна між запусками (`window.json`): розмір, місце на екрані, вкладка й фільтри,
//! а також масштаб інтерфейсу.

use std::collections::BTreeSet;

use eframe::egui;
use serde::{Deserialize, Serialize};

use super::{App, ItemSort, QuestView, Tab, raid};
use crate::mapview::{LayerKind, MapView, QuestPoints};
use crate::store;

const FILE: &str = "window.json";
/// Через скільки секунд після останньої зміни записувати файл.
const DELAY: f64 = 1.0;

pub(super) const ZOOM_MIN: f32 = 0.8;
pub(super) const ZOOM_MAX: f32 = 1.5;

/// Розмір і місце — у логічних одиницях Windows, тож не залежать від масштабу інтерфейсу.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct Session {
    size: Option<[f32; 2]>,
    pos: Option<[f32; 2]>,
    maximized: bool,
    tab: Tab,
    item_sort: ItemSort,
    quest_view: QuestView,
    task_trader: String,
    task_map: String,
    kappa_only: bool,
    selected_map: Option<String>,
    raid_source: raid::Source,
    raid_kappa: bool,
    quest_points: QuestPoints,
    layers: BTreeSet<LayerKind>,
    /// Для яких нових шарів уже вирішено, чи вмикати їх (0 — файл старої версії).
    #[serde(default = "zero")]
    layers_rev: u8,
    labels: bool,
}

impl Default for Session {
    fn default() -> Self {
        let view = MapView::default();
        Self {
            size: None,
            pos: None,
            maximized: false,
            tab: Tab::Prices,
            item_sort: ItemSort::Flea,
            quest_view: QuestView::Details,
            task_trader: String::new(),
            task_map: String::new(),
            kappa_only: false,
            selected_map: None,
            raid_source: raid::Source::Active,
            raid_kappa: false,
            quest_points: view.quest_points,
            layers: view.shown.into_iter().collect(),
            layers_rev: LAYERS_REV,
            labels: view.show_labels,
        }
    }
}

/// 1 — з'явилися маршрути БТР.
const LAYERS_REV: u8 = 1;

fn zero() -> u8 {
    0
}

#[derive(Default)]
pub(super) struct SessionState {
    last: Session,
    changed_at: Option<f64>,
    /// Перевірковий запуск (`--window-size`, `--screenshot`) нічого не запам'ятовує.
    frozen: bool,
    min_size_for: f32,
}

/// Чи потрапляє заголовок вікна на якийсь з екранів (монітор могли відключити).
#[cfg(windows)]
fn on_screen(pos: [f32; 2]) -> bool {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GetSystemMetrics, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN,
    };
    let (x, y, w, h) = unsafe {
        (
            GetSystemMetrics(SM_XVIRTUALSCREEN),
            GetSystemMetrics(SM_YVIRTUALSCREEN),
            GetSystemMetrics(SM_CXVIRTUALSCREEN),
            GetSystemMetrics(SM_CYVIRTUALSCREEN),
        )
    };
    inside(pos, [x as f32, y as f32, w as f32, h as f32])
}
#[cfg(not(windows))]
fn on_screen(_pos: [f32; 2]) -> bool {
    true
}

fn inside(pos: [f32; 2], [x, y, w, h]: [f32; 4]) -> bool {
    // Ліворуч вікно може трохи виступати за край (невидима рамка Windows).
    pos[0] >= x - 200.0 && pos[0] <= x + w - 200.0 && pos[1] >= y - 20.0 && pos[1] <= y + h - 100.0
}

/// Вікно, яким його залишили минулого разу. `size` з командного рядка важливіший.
pub(crate) fn restore_window(builder: egui::ViewportBuilder, size: Option<[f32; 2]>) -> egui::ViewportBuilder {
    if let Some(s) = size {
        return builder.with_inner_size(s);
    }
    let s: Session = store::load_json(FILE).unwrap_or_default();
    let size = s.size.filter(|s| s[0] >= 200.0 && s[1] >= 200.0).unwrap_or([1280.0, 820.0]);
    let mut b = builder.with_inner_size(size).with_maximized(s.maximized);
    if let Some(p) = s.pos.filter(|p| on_screen(*p)) {
        b = b.with_position(p);
    }
    b
}

impl App {
    /// Вкладка й фільтри минулого запуску.
    pub(super) fn session_restore(&mut self) {
        self.session.frozen = std::env::args().any(|a| a == "--window-size" || a == "--screenshot");
        if self.session.frozen {
            return;
        }
        let mut s: Session = store::load_json(FILE).unwrap_or_default();
        if s.layers_rev < LAYERS_REV {
            s.layers.extend([LayerKind::Btr, LayerKind::BtrRoute]);
            s.layers_rev = LAYERS_REV;
        }
        self.tab = s.tab;
        self.item_sort = s.item_sort;
        self.quest_view = s.quest_view;
        self.kappa_only = s.kappa_only;
        self.selected_map = s.selected_map.clone();
        self.raid.source = s.raid_source;
        self.raid.kappa_only = s.raid_kappa;
        self.live.view.quest_points = s.quest_points;
        self.live.view.shown = s.layers.iter().copied().collect();
        self.live.view.show_labels = s.labels;
        // Фільтри за назвою лишаємо, тільки якщо така назва ще є (могли змінити мову назв).
        if self.tasks.data.iter().any(|t| t.trader.name == s.task_trader) {
            self.task_trader = s.task_trader.clone();
        }
        if self.tasks.data.iter().any(|t| t.map.as_ref().is_some_and(|m| m.name == s.task_map)) {
            self.task_map = s.task_map.clone();
        }
        self.session.last = s;
    }

    fn session_capture(&self, ctx: &egui::Context) -> Session {
        let mut s = Session {
            tab: self.tab,
            item_sort: self.item_sort,
            quest_view: if self.quest_view == QuestView::Check { QuestView::Details } else { self.quest_view },
            task_trader: self.task_trader.clone(),
            task_map: self.task_map.clone(),
            kappa_only: self.kappa_only,
            selected_map: self.selected_map.clone(),
            raid_source: self.raid.source,
            raid_kappa: self.raid.kappa_only,
            quest_points: self.live.view.quest_points,
            layers: self.live.view.shown.iter().copied().collect(),
            labels: self.live.view.show_labels,
            ..self.session.last.clone()
        };
        if crate::tray::HIDDEN.load(std::sync::atomic::Ordering::Relaxed) {
            return s;
        }
        let zoom = ctx.zoom_factor();
        ctx.input(|i| {
            let v = i.viewport();
            if v.minimized == Some(true) {
                return;
            }
            let (Some(inner), Some(outer)) = (v.inner_rect, v.outer_rect) else { return };
            s.maximized = v.maximized == Some(true) || v.fullscreen == Some(true);
            let r = |x: f32| (x * zoom).round();
            if !s.maximized {
                s.size = Some([r(inner.width()), r(inner.height())]);
                s.pos = Some([r(outer.left()), r(outer.top())]);
            } else {
                // Розгорнуте вікно: звичайний розмір лишаємо, але пам'ятаємо, на якому екрані воно.
                let screen = [r(outer.left()), r(outer.top()), r(outer.width()), r(outer.height())];
                if s.pos.is_none_or(|p| !inside(p, screen)) {
                    s.pos = Some([screen[0] + 60.0, screen[1] + 60.0]);
                }
            }
        });
        s
    }

    /// Раз на кадр: запам'ятати зміни вікна, вкладки, фільтрів і масштабу.
    pub(super) fn session_tick(&mut self, ctx: &egui::Context) {
        self.zoom_tick(ctx);
        if self.session.frozen {
            return;
        }
        let now = ctx.input(|i| i.time);
        let s = self.session_capture(ctx);
        if s != self.session.last {
            self.session.last = s;
            self.session.changed_at = Some(now);
        }
        if let Some(t) = self.session.changed_at {
            if now - t >= DELAY {
                self.session_flush();
            } else {
                ctx.request_repaint_after(std::time::Duration::from_secs_f64(DELAY));
            }
        }
    }

    /// Записати одразу (перед закриттям чи згортанням у трей).
    pub(super) fn session_flush(&mut self) {
        if self.session.changed_at.take().is_some() {
            store::save_json(FILE, &self.session.last);
        }
    }

    /// Масштаб міняють і повзунком, і клавішами Ctrl + «+»/«−»: джерело правди — сам egui.
    fn zoom_tick(&mut self, ctx: &egui::Context) {
        let z = ctx.zoom_factor();
        let ok = ((z * 100.0).round() / 100.0).clamp(ZOOM_MIN, ZOOM_MAX);
        if (z - ok).abs() > 0.0001 {
            ctx.set_zoom_factor(ok);
            return;
        }
        let old = self.progress.ui_zoom;
        if (old - ok).abs() > 0.001 {
            // Місце й розмір вікна цін збережено в одиницях інтерфейсу — перераховуємо.
            let k = old / ok;
            for v in [&mut self.progress.overlay_pos, &mut self.progress.overlay_size].into_iter().flatten() {
                *v = [v[0] * k, v[1] * k];
            }
            self.progress.ui_zoom = ok;
            self.progress.save();
        }
        if self.session.min_size_for != ok {
            self.session.min_size_for = ok;
            // Більший масштаб потребує ширшого вікна, але воно має влазити на екран ноутбука.
            let min = egui::vec2(900.0f32.min(1280.0 / ok), 560.0f32.min(700.0 / ok));
            ctx.send_viewport_cmd(egui::ViewportCommand::MinInnerSize(min));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn window_is_restored_only_on_a_visible_screen() {
        // Два монітори поруч: другий праворуч.
        let two = [0.0, 0.0, 5120.0, 1440.0];
        let one = [0.0, 0.0, 2560.0, 1440.0];
        assert!(inside([2700.0, 40.0], two));
        assert!(!inside([2700.0, 40.0], one), "другий монітор відключили");
        assert!(inside([-8.0, 0.0], one), "вікно біля лівого краю");
        assert!(!inside([-32000.0, -32000.0], one), "згорнуте вікно");
    }

    #[test]
    fn session_survives_a_round_trip() {
        let s = Session { size: Some([1500.0, 900.0]), tab: Tab::Maps, kappa_only: true, ..Default::default() };
        let back: Session = serde_json::from_str(&serde_json::to_string(&s).unwrap()).unwrap();
        assert!(back == s);
        // Файл старішої версії без нових полів теж читається.
        let gone: Session = serde_json::from_str(r#"{"tab":"Collect"}"#).unwrap();
        assert!(gone.tab == Tab::Hideout);
        let old: Session = serde_json::from_str(r#"{"tab":"Quests"}"#).unwrap();
        assert!(old.tab == Tab::Quests && !old.layers.is_empty());
    }
}
