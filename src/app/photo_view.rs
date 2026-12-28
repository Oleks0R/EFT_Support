//! Фото місць у самій програмі: мініатюра біля кроку, перегляд поверх вікна і збирач фото.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, channel};

use eframe::egui::{self, Align2, Color32, Rect, RichText, Sense, Vec2};

use super::{App, GOLD, GREEN, RED, theme};
use crate::api::{MapInfo, Objective, Pos, Task};
use crate::i18n::tr;
use crate::images::ImageCache;
use crate::mapview::{self, MapMeta, MapView};
use crate::photos::{self, Found, Shown, Wanted};
use crate::photo_steps;
use crate::sitephotos::Status;
use super::steps::StepAction;

const THUMB: Vec2 = Vec2::new(214.0, 120.0);
const SOURCE: &str = "Escape from Tarkov Wiki · CC BY-NC-SA";

/// Що показати для кроку: збережені фото, а наприкінці — шматок мапи з точкою.
#[derive(Clone)]
pub(super) struct PhotoView {
    title: String,
    goal: String,
    photos: Vec<Shown>,
    index: usize,
    /// Мапа (id) і точки на ній.
    map: Option<(String, Vec<Pos>)>,
    /// Скільки фото на вікі і де вони.
    wiki: Option<(usize, String)>,
    /// Центр і масштаб відкритої мапи; `None` — видно всю.
    camera: Option<(Vec2, f32)>,
    /// Сторінка eft.su, якщо фото звідти.
    site: Option<String>,
    /// id квесту: для вибору кроку.
    task: String,
    /// Під кроком уже написано, де місце: поверх на мініатюрі зайвий (мапа рахує поверхи інакше).
    noted: bool,
}

impl PhotoView {
    /// `None` — показати нічого: ні фото, ні точок на мапі.
    pub(super) fn new(task: &Task, o: &Objective, index: &photos::Index, map_info: Option<&MapInfo>, map_ids: &[&str]) -> Option<Self> {
        let found: Option<Found> = index.find(task, map_info, &o.description);
        let number = task.objectives.iter().position(|x| std::ptr::eq(x, o)).unwrap_or(usize::MAX);
        let mut site = index.site.of_step(task, number);
        let map = map_ids.iter().map(|id| (id.to_string(), o.points_on(id))).find(|(_, p)| !p.is_empty());
        let (photos, index, wiki) = match found {
            Some(f) => (f.photos, f.index, Some((f.total, f.url))),
            None => (Vec::new(), 0, None),
        };
        // Спершу фото з eft.su, за ними — збережені з вікі.
        let page = (!site.is_empty()).then(|| photos::site_url(task));
        let index = if site.is_empty() { index } else { 0 };
        site.extend(photos);
        let photos = site;
        if photos.is_empty() && map.is_none() {
            return None;
        }
        Some(Self { title: task.name.clone(), goal: o.description.clone(), photos, index, map, wiki, camera: None, site: page, task: task.id.clone(), noted: crate::place_notes::note(&task.id, number).is_some() })
    }

    /// Лише місце на мапі, без фото (цілі сюжету).
    pub(super) fn spot(title: &str, goal: &str, map: &str, pos: Pos) -> Self {
        Self::spots(title, goal, map, vec![pos])
    }

    /// Кілька місць на одній мапі (двері ключа).
    pub(super) fn spots(title: &str, goal: &str, map: &str, points: Vec<Pos>) -> Self {
        Self {
            title: title.into(),
            goal: goal.into(),
            photos: Vec::new(),
            index: 0,
            // Поверх підписуємо лише для одного місця: у кількох він може бути різний.
            noted: points.len() > 1,
            map: Some((map.into(), points)),
            wiki: None,
            camera: None,
            site: None,
            task: String::new(),
        }
    }

    /// Фото з eft.su: вони стосуються квесту загалом, а не окремого кроку.
    fn from_site(task: &Task, photos: &[Shown], index: usize) -> Self {
        Self {
            title: task.name.clone(),
            goal: tr("Фото місць").into(),
            photos: photos.to_vec(),
            index,
            map: None,
            wiki: None,
            camera: None,
            site: Some(photos::site_url(task)),
            task: task.id.clone(),
            noted: false,
        }
    }

    pub(super) fn count(&self) -> usize {
        self.photos.len()
    }

    /// Мініатюра біля кроку; `true` — натиснули.
    pub(super) fn thumb(&self, ui: &mut egui::Ui, images: &mut ImageCache, maps: &[MapInfo], metas: &[MapMeta]) -> bool {
        let (rect, resp) = ui.allocate_exact_size(THUMB, Sense::click());
        if ui.is_rect_visible(rect) {
            let label = match self.photos.get(self.index) {
                Some(p) => {
                    ui.painter().rect_filled(rect, theme::R, theme::CARD_HI);
                    if let Some(tex) = images.get_file(&p.path, 480) {
                        cover(ui, rect, &tex);
                    }
                    tf!("Фото ({})", self.photos.len())
                }
                None => {
                    self.draw_map(ui, rect, images, maps, metas);
                    let floor = self.map.as_ref().and_then(|(id, _)| self.floor(maps.iter().find(|m| m.id == *id)?, metas));
                    floor.map_or(tr("Місце на мапі").to_string(), |f| format!("{} · {f}", tr("Місце на мапі")))
                }
            };
            let galley = ui.painter().layout_no_wrap(label, egui::FontId::proportional(12.0), theme::TEXT);
            let tag = Rect::from_min_size(rect.left_bottom() - Vec2::new(0.0, 20.0), galley.size() + Vec2::new(12.0, 5.0));
            ui.painter().rect_filled(tag, 0.0, Color32::from_black_alpha(190));
            ui.painter().galley(tag.min + Vec2::new(6.0, 2.0), galley, theme::TEXT);
            let edge = if resp.hovered() { GOLD } else { theme::BORDER };
            ui.painter().rect_stroke(rect, theme::R, egui::Stroke::new(1.0, edge), egui::StrokeKind::Inside);
        }
        resp.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(tr("Клік — збільшити")).clicked()
    }

    /// Назва поверху, якщо місце не на основному рівні.
    fn floor<'a>(&self, map: &MapInfo, metas: &'a [MapMeta]) -> Option<&'a str> {
        if self.noted {
            return None;
        }
        let p = self.map.as_ref()?.1.first()?;
        let meta = mapview::meta_for(metas, map)?;
        Some(meta.layers[meta.floor_of(*p)?].name.as_str()).filter(|n| !n.is_empty()).map(|n| crate::place_notes::floor_name(&meta.key, n))
    }

    fn draw_map(&self, ui: &egui::Ui, rect: Rect, images: &mut ImageCache, maps: &[MapInfo], metas: &[MapMeta]) {
        let Some((id, points)) = &self.map else { return };
        if let Some(meta) = maps.iter().find(|m| m.id == *id).and_then(|m| mapview::meta_for(metas, m)) {
            MapView::snippet(ui, rect, images, meta, points);
        }
    }
}

/// Вибір кроку для фото з eft.su: сайт не каже, про який воно крок.
fn step_picker(ui: &mut egui::Ui, task: &Task, path: &std::path::Path, links: &mut photo_steps::Links) {
    let choices = photo_steps::place_steps(task);
    if choices.is_empty() {
        return;
    }
    let key = photo_steps::key(path);
    let now = links.steps(task, key);
    let name = |i: usize| format!("{}. {}", i + 1, task.objectives[i].description);
    let text = match now[..] {
        [] => tr("квест загалом").to_string(),
        [i] => name(i),
        _ => tf!("кроки {}", now.iter().map(|i| (i + 1).to_string()).collect::<Vec<_>>().join(", ")),
    };
    ui.horizontal(|ui| {
        ui.label(theme::small(tr("Це фото про")));
        let width = (ui.available_width() - 20.0).min(560.0);
        egui::ComboBox::from_id_salt("photo_step").width(width).truncate().selected_text(text).show_ui(ui, |ui| {
            if ui.selectable_label(now.is_empty(), tr("квест загалом")).clicked() {
                links.set(key, None);
            }
            for i in choices {
                if ui.selectable_label(now == [i], name(i)).clicked() {
                    links.set(key, Some(i));
                }
            }
        });
    });
}

/// Фото з eft.su, про які невідомо, до якого вони кроку: один рядок, який гортається вбік.
pub(super) fn site_section(ui: &mut egui::Ui, images: &mut ImageCache, task: &Task, index: &photos::Index) -> Option<StepAction> {
    // Квест щойно відкрили, до черги він ще не потрапив: для людини це вже завантаження.
    let waiting = Status { loading: true, ..Default::default() };
    let st = index.site.get(&task.id).unwrap_or(&waiting);
    let rest: Vec<Shown> =
        st.photos.iter().filter(|p| index.site.links.steps(task, photo_steps::key(&p.path)).is_empty()).cloned().collect();
    // Усі фото вже стоять біля своїх кроків.
    if rest.is_empty() && !st.photos.is_empty() && !st.loading && st.error.is_none() {
        return None;
    }
    let mut action = None;
    ui.add_space(8.0);
    // Фото немає — кажемо про це одним рядком, щоб не здавалося, що вони не завантажились.
    if st.photos.is_empty() && !st.loading && st.error.is_none() {
        ui.horizontal_wrapped(|ui| {
            ui.label(theme::small(theme::with_icon(theme::I_PHOTO, tr("На eft.su немає фото для цього квесту."))));
            if let Some(f) = index.find(task, None, "")
                && ui.link(theme::small(tf!("Усі фото на вікі ({})", f.total))).on_hover_text(tr("Відкрити у браузері")).clicked()
            {
                let _ = open::that(&f.url);
            }
        });
        return None;
    }
    theme::section(ui, theme::I_PHOTO, tr("Фото місць"), |ui| {
        egui::ScrollArea::horizontal().id_salt("site_photos").show(ui, |ui| ui.horizontal(|ui| {
            for (i, p) in rest.iter().enumerate() {
                let (rect, resp) = ui.allocate_exact_size(THUMB, Sense::click());
                if ui.is_rect_visible(rect) {
                    ui.painter().rect_filled(rect, theme::R, theme::CARD_HI);
                    if let Some(tex) = images.get_file(&p.path, 480) {
                        cover(ui, rect, &tex);
                    }
                    let edge = if resp.hovered() { GOLD } else { theme::BORDER };
                    ui.painter().rect_stroke(rect, theme::R, egui::Stroke::new(1.0, edge), egui::StrokeKind::Inside);
                }
                if resp.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(tr("Клік — збільшити")).clicked() {
                    action = Some(StepAction::Photos(PhotoView::from_site(task, &rest, i)));
                }
            }
        }));
        if !rest.is_empty() && !photo_steps::place_steps(task).is_empty() {
            ui.add(egui::Label::new(theme::small(tr("До якого кроку ці фото, невідомо. Відкрийте фото, і крок можна вибрати під ним."))).wrap());
        }
        if st.loading {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(theme::muted(tr("Завантаження…")));
            });
        }
        if let Some(e) = &st.error {
            ui.horizontal_wrapped(|ui| {
                ui.label(theme::muted(tf!("Не вдалося завантажити фото: {}", e)));
                if ui.button(tr("Повторити")).clicked() {
                    action = Some(StepAction::RetrySite);
                }
            });
        }
        if ui.link(theme::small(tr("Джерело: eft.su"))).on_hover_text(tr("Відкрити у браузері")).clicked() {
            let _ = open::that(photos::site_url(task));
        }
    });
    action
}

/// Картинка на весь прямокутник, зайве по краях обрізано.
fn cover(ui: &egui::Ui, rect: Rect, tex: &egui::TextureHandle) {
    let (s, r) = (tex.size_vec2(), rect.size());
    let k = (r.x / s.x).max(r.y / s.y);
    let uv = Rect::from_center_size(egui::pos2(0.5, 0.5), Vec2::new(r.x / (s.x * k), r.y / (s.y * k)));
    ui.painter().image(tex.id(), rect, uv, Color32::WHITE);
}

/// Стан збирача фото.
#[derive(Default)]
pub(super) struct Gather {
    rx: Option<Receiver<PathBuf>>,
    /// Фото, яке зараз зберігаємо.
    current: Option<String>,
    /// Його сторінку вже відкрито: новий файл без знайомої назви — це воно.
    opened: bool,
    /// Після збереження відкривати наступне.
    auto: bool,
    skipped: HashSet<String>,
    /// Останнє додане: (ключ, квест).
    last: Option<(String, String)>,
    note: Option<String>,
}

impl App {
    /// `--photo N` — одразу відкрити фото N-го кроку вибраного квесту (для знімків екрана).
    fn photo_from_args(&mut self) {
        let mut args = std::env::args().skip_while(|a| a != "--photo").skip(1);
        let Some(n) = args.next().and_then(|n| n.parse::<usize>().ok()) else { return };
        let Some(t) = self.selected_task.as_ref().and_then(|id| self.tasks.data.iter().find(|t| t.id == *id)) else { return };
        // `--site` — фото з eft.su, а не кроку.
        if std::env::args().any(|a| a == "--site") {
            let list = self.photos.site.get(&t.id).filter(|s| !s.loading).map_or(&[][..], |s| &s.photos);
            if n > 0 && n <= list.len() {
                self.photo_view = Some(PhotoView::from_site(t, list, n - 1));
                self.photo_args_done = true;
            }
            return;
        }
        let Some(o) = t.objectives.get(n.saturating_sub(1)) else { return };
        let map = o.maps.first().and_then(|m| self.maps.data.iter().find(|i| i.id == m.id));
        let ids: Vec<&str> = o.maps.iter().map(|m| m.id.as_str()).collect();
        self.photo_view = PhotoView::new(t, o, &self.photos, map, &ids);
        self.photo_args_done = self.photo_view.is_some();
    }

    /// Перегляд фото поверх програми.
    pub(super) fn photo_ui(&mut self, ctx: &egui::Context) {
        if !self.photo_args_done {
            self.photo_from_args();
        }
        let Some(mut v) = self.photo_view.take() else { return };
        let n = v.photos.len() + v.map.is_some() as usize;
        let mut step = 0;
        ctx.input(|i| {
            if i.key_pressed(egui::Key::ArrowLeft) {
                step = n - 1;
            }
            if i.key_pressed(egui::Key::ArrowRight) {
                step = 1;
            }
        });
        // На OLED-екранах зі змінною частотою (FreeSync, G-Sync) яскрава картинка блимає, коли кадри
        // малюються лише під час руху мишки. Поки вікно активне, малюємо їх рівномірно.
        if ctx.input(|i| i.focused) {
            ctx.request_repaint();
        }
        let screen = ctx.content_rect().size();
        let mut close = false;
        let frame = egui::Frame::new()
            .fill(theme::PANEL)
            .stroke(egui::Stroke::new(1.0, theme::BORDER))
            .corner_radius(theme::R)
            .inner_margin(egui::Margin::same(16));
        let out = egui::Modal::new(egui::Id::new("photo_view")).frame(frame).show(ctx, |ui| {
            // Фото 16:9 має вміститися разом із підписами.
            let h = (screen.y - 210.0).max(160.0);
            let w = (h * 16.0 / 9.0).min(screen.x - 90.0).max(420.0);
            ui.set_width(w);
            ui.horizontal(|ui| {
                ui.label(theme::title(&v.title));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    close = theme::icon_button(ui, theme::I_CLOSE, tr("Закрити")).clicked();
                });
            });
            ui.add(egui::Label::new(theme::muted(&v.goal)).wrap());
            ui.add_space(6.0);
            let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, h.min(w * 9.0 / 16.0)), Sense::click_and_drag());
            ui.painter().rect_filled(rect, 0.0, Color32::BLACK);
            let photo = v.photos.get(v.index).cloned();
            match &photo {
                Some(p) => match self.images.get_file(&p.path, 1600) {
                    Some(tex) => {
                        let s = tex.size_vec2();
                        let k = (rect.width() / s.x).min(rect.height() / s.y);
                        let full = Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0));
                        ui.painter().image(tex.id(), Rect::from_center_size(rect.center(), s * k), full, Color32::WHITE);
                    }
                    None => {
                        let font = egui::FontId::proportional(16.0);
                        ui.painter().text(rect.center(), Align2::CENTER_CENTER, tr("Завантаження…"), font, theme::MUTED);
                    }
                },
                None => {
                    if let Some((id, points)) = &v.map
                        && let Some(meta) = self.maps.data.iter().find(|m| m.id == *id).and_then(|m| mapview::meta_for(&self.live.metas, m))
                    {
                        MapView::whole(ui, &resp, &mut self.images, meta, points, &mut v.camera);
                    }
                }
            }
            if n > 1 && photo.is_some() && resp.clicked() {
                step = 1;
            }
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if n > 1 {
                    if theme::icon_button(ui, theme::I_COLLAPSE, tr("Попереднє (←)")).clicked() {
                        step = n - 1;
                    }
                    ui.label(RichText::new(format!("{} / {n}", v.index + 1)).color(GOLD));
                    if theme::icon_button(ui, theme::I_CHEVRON, tr("Наступне (→)")).clicked() {
                        step = 1;
                    }
                }
                match (&photo, &v.map) {
                    (Some(p), _) => {
                        let text = if p.caption.is_empty() { &p.group } else { &p.caption };
                        ui.add(egui::Label::new(text).wrap());
                    }
                    (None, Some((id, _))) => {
                        let name = self.maps.data.iter().find(|m| m.id == *id).map_or("", |m| m.name.as_str());
                        let floor = self.maps.data.iter().find(|m| m.id == *id).and_then(|m| v.floor(m, &self.live.metas));
                        ui.label(match floor {
                            Some(f) => tf!("Місце на мапі: {}", format!("{name} · {f}")),
                            None => tf!("Місце на мапі: {}", name),
                        });
                    }
                    _ => {}
                }
            });
            if let Some(p) = photo.as_ref().filter(|p| p.site)
                && let Some(t) = self.tasks.data.iter().find(|t| t.id == v.task)
            {
                step_picker(ui, t, &p.path, &mut self.photos.site.links);
            }
            ui.horizontal(|ui| {
                if photo.is_none() {
                    if ui.button(theme::with_icon(theme::I_FIT, tr("Уся мапа"))).clicked() {
                        v.camera = None;
                    }
                    ui.label(theme::small(tr("Коліщатко — масштаб, перетягування — рух. Мапи: tarkov.dev")));
                } else if let Some(url) = v.site.as_ref().filter(|_| photo.as_ref().is_some_and(|p| p.site)) {
                    if ui.link(theme::small(tr("Джерело: eft.su"))).on_hover_text(tr("Відкрити у браузері")).clicked() {
                        let _ = open::that(url);
                    }
                } else {
                    ui.label(theme::small(SOURCE));
                }
                if let Some((total, url)) = &v.wiki
                    && ui.link(theme::small(tf!("Усі фото на вікі ({})", total))).on_hover_text(tr("Відкрити у браузері")).clicked()
                {
                    let _ = open::that(url);
                }
            });
        });
        if step > 0 && n > 0 {
            v.index = (v.index + step) % n;
        }
        if !close && !out.should_close() {
            self.photo_view = Some(v);
        }
    }

    /// Нові файли з папки: приймаємо навіть тоді, коли збирач не на екрані.
    pub(super) fn gather_tick(&mut self) {
        let new: Vec<PathBuf> = self.gather.rx.iter().flat_map(|rx| rx.try_iter()).collect();
        for path in new {
            self.gather_import(path);
        }
    }

    fn gather_import(&mut self, path: PathBuf) {
        let name = path.file_name().unwrap_or_default().to_string_lossy().to_string();
        let list = self.photos.wanted(&self.tasks.data);
        let current = self.gather.current.clone().filter(|_| self.gather.opened);
        let Some(w) = photos::recognize(&list, &name, current.as_deref()) else {
            self.gather.note = Some(tf!("Незрозуміло, що це за фото: {}. Спершу відкрийте його кнопкою нижче.", name));
            return;
        };
        let saved = std::fs::read(&path).map_err(|e| e.to_string()).and_then(|b| photos::save(&w.key, &b));
        let file = match saved {
            Ok(f) => f,
            Err(e) => {
                self.gather.note = Some(tf!("Не вдалося додати {}: {}", name, e));
                return;
            }
        };
        let _ = std::fs::remove_file(&path);
        self.gather.note = None;
        self.images.forget_file(&file);
        // Раніше збережене з іншим розширенням більше не потрібне.
        if let Some(old) = self.photos.have.insert(w.key.clone(), file.clone())
            && old != file
        {
            let _ = std::fs::remove_file(old);
        }
        self.gather.last = Some((w.key.clone(), w.task.clone()));
        if self.gather.current.as_ref() == Some(&w.key) {
            self.gather.opened = false;
            self.gather_next(&list);
            if self.gather.auto {
                self.gather_open(&list);
            }
        }
    }

    /// Перейти до наступного фото, якого ще немає.
    fn gather_next(&mut self, list: &[Wanted]) {
        let c = &mut self.gather;
        let at = c.current.as_ref().and_then(|k| list.iter().position(|w| w.key == *k)).map_or(0, |i| i + 1);
        let next = (0..list.len())
            .map(|i| &list[(at + i) % list.len()])
            .find(|w| !self.photos.have.contains_key(&w.key) && !c.skipped.contains(&w.key));
        c.current = next.map(|w| w.key.clone());
        c.opened = false;
    }

    fn gather_open(&mut self, list: &[Wanted]) {
        if let Some(w) = list.iter().find(|w| Some(&w.key) == self.gather.current.as_ref()) {
            self.gather.opened = open::that(&w.url).is_ok();
        }
    }

    /// Збирач: список усіх фото з вікі й те, яке зараз зберігаємо.
    pub(super) fn gather_view(&mut self, ui: &mut egui::Ui) {
        let list = self.photos.wanted(&self.tasks.data);
        if list.is_empty() {
            theme::empty(ui, theme::I_PHOTO, tr("Завантажуємо список фото"), tr("Потрібен інтернет. Це займе кілька секунд."));
            return;
        }
        if self.gather.rx.is_none() {
            let (tx, rx) = channel();
            let ctx = ui.ctx().clone();
            photos::watch(move |p| {
                let ok = tx.send(p).is_ok();
                ctx.request_repaint();
                ok
            });
            self.gather.rx = Some(rx);
        }
        if self.gather.current.as_ref().is_none_or(|k| !list.iter().any(|w| w.key == *k)) {
            self.gather_next(&list);
        }
        let have = list.iter().filter(|w| self.photos.have.contains_key(&w.key)).count();
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            theme::section(ui, theme::I_PHOTO, tr("Фото місць для квестів"), |ui| {
                ui.add(egui::ProgressBar::new(have as f32 / list.len() as f32).desired_height(6.0).fill(GOLD));
                ui.label(tf!("Збережено {} з {}", have, list.len()));
                ui.add_space(4.0);
                for (i, line) in [
                    tr("Натисніть «Відкрити фото»: у браузері з’явиться сторінка вікі з цим знімком."),
                    tr("Клацніть по знімку правою кнопкою → «Зберегти зображення як…» → папка для фото (перший раз скопіюйте її адресу)."),
                    tr("Назву не міняйте: програма сама додасть фото до квесту й покаже наступне."),
                ]
                .iter()
                .enumerate()
                {
                    ui.horizontal_top(|ui| {
                        ui.label(RichText::new(format!("{}.", i + 1)).color(GOLD));
                        ui.add(egui::Label::new(*line).wrap());
                    });
                }
                ui.horizontal_wrapped(|ui| {
                    let dir = photos::inbox();
                    if ui.button(theme::with_icon(theme::I_LINK, tr("Скопіювати адресу папки"))).on_hover_text(dir.display().to_string()).clicked() {
                        ui.ctx().copy_text(dir.display().to_string());
                    }
                    if ui.button(tr("Відкрити папку")).clicked() {
                        let _ = open::that(dir);
                    }
                });
            });
            ui.add_space(8.0);
            self.gather_current(ui, &list);
            ui.add_space(8.0);
            self.gather_list(ui, &list);
        });
    }

    fn gather_current(&mut self, ui: &mut egui::Ui, list: &[Wanted]) {
        theme::section(ui, theme::I_TARGET, tr("Зараз"), |ui| {
            match list.iter().position(|w| Some(&w.key) == self.gather.current.as_ref()) {
                Some(i) => {
                    let w = &list[i];
                    ui.label(theme::subtitle(&w.task));
                    ui.label(theme::small(&w.group));
                    ui.add(egui::Label::new(if w.caption.is_empty() { &w.key } else { &w.caption }).wrap());
                    ui.add_space(4.0);
                    ui.horizontal_wrapped(|ui| {
                        if ui.add(theme::primary(tr("Відкрити фото"))).clicked() {
                            self.gather_open(list);
                        }
                        if ui.button(tr("Пропустити")).clicked() {
                            self.gather.skipped.insert(w.key.clone());
                            self.gather_next(list);
                        }
                        ui.checkbox(&mut self.gather.auto, tr("Після збереження одразу відкривати наступне"));
                    });
                    if self.gather.opened {
                        ui.horizontal(|ui| {
                            ui.spinner();
                            ui.label(theme::muted(tr("Чекаємо, поки ви збережете фото в папку…")));
                        });
                    }
                }
                None => {
                    ui.label(RichText::new(theme::with_icon(theme::I_DONE, tr("Усі фото зібрано або пропущено."))).color(GREEN));
                    if !self.gather.skipped.is_empty() && ui.button(tr("Повернутися до пропущених")).clicked() {
                        self.gather.skipped.clear();
                    }
                }
            }
            if let Some(e) = &self.gather.note {
                ui.label(RichText::new(theme::with_icon(theme::I_WARN, e)).color(RED));
            }
            if let Some((key, task)) = self.gather.last.clone()
                && let Some(path) = self.photos.have.get(&key).cloned()
            {
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    let (rect, _) = ui.allocate_exact_size(Vec2::new(142.0, 80.0), Sense::hover());
                    if let Some(tex) = self.images.get_file(&path, 480) {
                        cover(ui, rect, &tex);
                    }
                    ui.vertical(|ui| {
                        ui.label(RichText::new(theme::with_icon(theme::I_DONE, tr("Щойно додано"))).color(GREEN));
                        ui.label(&task);
                        if ui.small_button(tr("Не те фото — прибрати")).clicked() && std::fs::remove_file(&path).is_ok() {
                            self.photos.have.remove(&key);
                            self.images.forget_file(&path);
                            self.gather.current = Some(key);
                            self.gather.opened = false;
                            self.gather.last = None;
                        }
                    });
                });
            }
        });
    }

    fn gather_list(&mut self, ui: &mut egui::Ui, list: &[Wanted]) {
        // Квест → (збережено, усього), за порядком списку.
        let mut order: Vec<&str> = Vec::new();
        let mut counts: HashMap<&str, (usize, usize)> = HashMap::new();
        for w in list {
            let c = counts.entry(&w.task).or_insert_with(|| {
                order.push(&w.task);
                (0, 0)
            });
            c.0 += self.photos.have.contains_key(&w.key) as usize;
            c.1 += 1;
        }
        let now = list.iter().find(|w| Some(&w.key) == self.gather.current.as_ref()).map(|w| w.task.as_str());
        let mut pick = None;
        theme::section(ui, theme::I_QUESTS, &tf!("Усі квести з фото: {}", order.len()), |ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            for name in order {
                let (have, total) = counts[name];
                let resp = theme::row(ui, now == Some(name), 28.0, |ui| {
                    ui.label(name);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let text = RichText::new(format!("{have} / {total}"));
                        ui.label(text.color(if have == total { GREEN } else { theme::MUTED }));
                    });
                });
                if resp.clicked() {
                    pick = list.iter().find(|w| w.task == name && !self.photos.have.contains_key(&w.key));
                }
            }
        });
        if let Some(w) = pick {
            self.gather.skipped.remove(&w.key);
            self.gather.current = Some(w.key.clone());
            self.gather.opened = false;
        }
    }
}
