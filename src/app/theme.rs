//! Оформлення в дусі інтерфейсу гри: майже чорні панелі з тонкими сірими рамками,
//! хакі-текст, гострі кути, заголовки великими літерами; світла плашка — вибране.
//! Спільні елементи: картки, рядки списків, вкладки, перемикачі, значки.

use eframe::egui::{
    self, Align, Color32, CornerRadius, FontFamily, FontId, Layout, Margin, Response, RichText,
    Sense, Stroke, TextStyle, Ui, Vec2,
};

// ---------------------------------------------------------------- палітра

pub const BG: Color32 = Color32::from_rgb(13, 14, 14);
pub const NAV: Color32 = Color32::from_rgb(9, 10, 10);
pub const PANEL: Color32 = Color32::from_rgb(17, 18, 18);
pub const CARD: Color32 = Color32::from_rgb(23, 24, 23);
pub const CARD_HI: Color32 = Color32::from_rgb(32, 33, 31);
pub const FIELD: Color32 = Color32::from_rgb(8, 9, 9);
pub const BORDER: Color32 = Color32::from_rgb(58, 59, 55);
pub const HOVER: Color32 = Color32::from_rgb(38, 39, 36);
/// Лінії сітки таблиць.
pub const GRID: Color32 = Color32::from_rgb(36, 37, 34);
/// Вибраний пункт меню й головна кнопка: світла плашка з темним текстом, як у грі.
pub const SELECT: Color32 = Color32::from_rgb(196, 194, 178);
pub const SELECT_TEXT: Color32 = Color32::from_rgb(14, 14, 13);
/// Заокруглення кутів (майже гострі).
pub const R: u8 = 2;
pub const RF: f32 = 2.0;
pub const TEXT: Color32 = Color32::from_rgb(200, 198, 181);
pub const MUTED: Color32 = Color32::from_rgb(128, 127, 116);
pub const ACCENT: Color32 = Color32::from_rgb(214, 190, 112);
pub const ACCENT_BG: Color32 = Color32::from_rgb(42, 39, 26);
pub const GREEN: Color32 = Color32::from_rgb(150, 186, 92);
pub const GREEN_BG: Color32 = Color32::from_rgb(30, 38, 22);
pub const RED: Color32 = Color32::from_rgb(204, 96, 80);
pub const RED_BG: Color32 = Color32::from_rgb(48, 24, 21);
pub const BLUE: Color32 = Color32::from_rgb(122, 160, 190);
pub const BLUE_BG: Color32 = Color32::from_rgb(24, 32, 38);

// ---------------------------------------------------------------- піктограми (Segoe Fluent Icons)

pub const I_PRICES: &str = "\u{E8EC}";
pub const I_QUESTS: &str = "\u{E9D5}";
pub const I_RAID: &str = "\u{E7C1}";
pub const I_COLLECT: &str = "\u{E7B8}";
pub const I_HIDEOUT: &str = "\u{E80F}";
pub const I_MAPS: &str = "\u{E81E}";
pub const I_SQUAD: &str = "\u{E716}";
pub const I_SEARCH: &str = "\u{E721}";
pub const I_REFRESH: &str = "\u{E72C}";
pub const I_CLOSE: &str = "\u{E711}";
pub const I_CHECK: &str = "\u{E73E}";
pub const I_DONE: &str = "\u{E930}";
pub const I_DOT: &str = "\u{EA3A}";
pub const I_KEY: &str = "\u{E8D7}";
pub const I_STAR: &str = "\u{E735}";
pub const I_WARN: &str = "\u{E7BA}";
pub const I_INFO: &str = "\u{E946}";
pub const I_CLOUD: &str = "\u{E753}";
pub const I_PHOTO: &str = "\u{E91B}";
pub const I_LINK: &str = "\u{E8A7}";
pub const I_PIN: &str = "\u{E81D}";
pub const I_CLOCK: &str = "\u{E823}";
pub const I_DOWNLOAD: &str = "\u{E896}";
pub const I_TARGET: &str = "\u{F272}";
pub const I_GAME: &str = "\u{E7FC}";
pub const I_CHEVRON: &str = "\u{E76C}";
pub const I_PLUS: &str = "\u{E710}";
pub const I_MINUS: &str = "\u{E738}";
pub const I_TROPHY: &str = "\u{EC27}";
pub const I_GLOBE: &str = "\u{E774}";
pub const I_LOCK: &str = "\u{E72E}";
pub const I_TREE: &str = "\u{EBD2}";
pub const I_FIT: &str = "\u{E740}";
pub const I_TRADE: &str = "\u{E8C7}";
pub const I_COLLAPSE: &str = "\u{E76B}";
pub const I_SETTINGS: &str = "\u{E713}";
pub const I_BOSS: &str = "\u{E7EF}";
pub const I_AMMO: &str = "\u{E945}";
pub const I_BOOK: &str = "\u{E8F1}";
pub const I_SHIELD: &str = "\u{EA18}";
pub const I_CHART: &str = "\u{E9D2}";
pub const I_CRAFT: &str = "\u{E90F}";

pub fn semibold() -> FontFamily {
    FontFamily::Name("semibold".into())
}

/// Шрифт заголовків: вузький «технічний» (Bahnschrift), як написи в грі.
pub fn heading() -> FontFamily {
    FontFamily::Name("heading".into())
}

/// Заголовок розділу — великими літерами.
pub fn title(text: impl Into<String>) -> RichText {
    RichText::new(text.into().to_uppercase()).family(heading()).size(21.0).color(TEXT)
}

pub fn subtitle(text: impl Into<String>) -> RichText {
    RichText::new(text.into().to_uppercase()).family(heading()).size(15.0).color(TEXT)
}

pub fn muted(text: impl Into<String>) -> RichText {
    RichText::new(text).color(MUTED)
}

pub fn small(text: impl Into<String>) -> RichText {
    RichText::new(text).size(12.5).color(MUTED)
}

/// Піктограма з підписом.
pub fn with_icon(icon: &str, text: &str) -> String {
    format!("{icon}  {text}")
}

// ---------------------------------------------------------------- налаштування

pub fn apply(ctx: &egui::Context) {
    setup_fonts(ctx);
    ctx.set_theme(egui::ThemePreference::Dark);
    ctx.style_mut_of(egui::Theme::Dark, style);
}

fn setup_fonts(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    let read = |paths: &[&str]| paths.iter().find_map(|p| std::fs::read(p).ok());
    let mut prop: Vec<String> = Vec::new();

    if let Some(b) = read(&[r"C:\Windows\Fonts\segoeui.ttf", "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf"]) {
        fonts.font_data.insert("ui".into(), egui::FontData::from_owned(b).into());
        prop.push("ui".into());
    }
    // Піктограми — у приватній області Unicode, тож не заважають звичайному тексту.
    if let Some(b) = read(&[r"C:\Windows\Fonts\SegoeIcons.ttf", r"C:\Windows\Fonts\segmdl2.ttf"]) {
        let mut data = egui::FontData::from_owned(b);
        data.tweak.y_offset_factor = 0.08;
        fonts.font_data.insert("icons".into(), data.into());
        prop.push("icons".into());
    }
    let defaults = fonts.families.get(&FontFamily::Proportional).cloned().unwrap_or_default();

    let mut semi = Vec::new();
    if let Some(b) = read(&[r"C:\Windows\Fonts\seguisb.ttf"]) {
        fonts.font_data.insert("ui_semibold".into(), egui::FontData::from_owned(b).into());
        semi.push("ui_semibold".to_string());
    }
    semi.extend(prop.iter().cloned());
    semi.extend(defaults.iter().cloned());
    prop.extend(defaults);

    // Заголовки: Bahnschrift (є у Windows 10/11), інакше — напівжирний.
    let mut head = Vec::new();
    if let Some(b) = read(&[r"C:\Windows\Fonts\bahnschrift.ttf"]) {
        fonts.font_data.insert("heading".into(), egui::FontData::from_owned(b).into());
        head.push("heading".to_string());
    }
    head.extend(semi.iter().cloned());

    fonts.families.insert(FontFamily::Proportional, prop);
    fonts.families.insert(semibold(), semi);
    fonts.families.insert(heading(), head);
    ctx.set_fonts(fonts);
}

fn style(s: &mut egui::Style) {
    use TextStyle::*;
    s.text_styles = [
        (Heading, FontId::new(20.0, heading())),
        (Body, FontId::proportional(14.5)),
        (Button, FontId::proportional(14.5)),
        (Small, FontId::proportional(12.5)),
        (Monospace, FontId::monospace(13.5)),
    ]
    .into();

    let sp = &mut s.spacing;
    sp.item_spacing = Vec2::new(8.0, 6.0);
    sp.button_padding = Vec2::new(10.0, 4.0);
    sp.interact_size = Vec2::new(40.0, 26.0);
    sp.window_margin = Margin::same(12);
    sp.menu_margin = Margin::same(6);
    sp.indent = 16.0;
    sp.combo_width = 120.0;
    sp.icon_width = 16.0;
    sp.icon_spacing = 6.0;
    sp.scroll.bar_width = 8.0;
    sp.scroll.floating = true;

    let v = &mut s.visuals;
    let r = CornerRadius::same(R);
    v.dark_mode = true;
    v.override_text_color = None;
    v.panel_fill = PANEL;
    v.window_fill = CARD;
    v.window_stroke = Stroke::new(1.0, BORDER);
    v.window_corner_radius = CornerRadius::same(R);
    v.menu_corner_radius = CornerRadius::same(R);
    v.extreme_bg_color = FIELD;
    v.faint_bg_color = Color32::from_rgb(21, 22, 21);
    v.code_bg_color = FIELD;
    v.hyperlink_color = BLUE;
    v.warn_fg_color = ACCENT;
    v.error_fg_color = RED;
    v.selection.bg_fill = ACCENT_BG;
    v.selection.stroke = Stroke::new(1.0, ACCENT);
    v.striped = false;

    let w = &mut v.widgets;
    w.noninteractive.bg_fill = PANEL;
    w.noninteractive.weak_bg_fill = PANEL;
    w.noninteractive.bg_stroke = Stroke::new(1.0, BORDER);
    w.noninteractive.fg_stroke = Stroke::new(1.0, TEXT);
    w.noninteractive.corner_radius = r;

    w.inactive.bg_fill = CARD_HI;
    w.inactive.weak_bg_fill = CARD_HI;
    w.inactive.bg_stroke = Stroke::new(1.0, BORDER);
    w.inactive.fg_stroke = Stroke::new(1.0, TEXT);
    w.inactive.corner_radius = r;

    w.hovered.bg_fill = Color32::from_rgb(48, 49, 46);
    w.hovered.weak_bg_fill = Color32::from_rgb(48, 49, 46);
    w.hovered.bg_stroke = Stroke::new(1.0, Color32::from_rgb(120, 119, 108));
    w.hovered.fg_stroke = Stroke::new(1.5, Color32::from_rgb(232, 230, 214));
    w.hovered.corner_radius = r;
    w.hovered.expansion = 0.0;

    // Від цього кольору egui бере й «жирний» текст, тож він має лишатися світлим.
    w.active.bg_fill = Color32::from_rgb(74, 74, 67);
    w.active.weak_bg_fill = Color32::from_rgb(74, 74, 67);
    w.active.bg_stroke = Stroke::new(1.0, SELECT);
    w.active.fg_stroke = Stroke::new(1.5, Color32::from_rgb(236, 234, 220));
    w.active.corner_radius = r;
    w.active.expansion = 0.0;

    w.open.bg_fill = CARD_HI;
    w.open.weak_bg_fill = CARD_HI;
    w.open.bg_stroke = Stroke::new(1.0, ACCENT);
    w.open.fg_stroke = Stroke::new(1.0, TEXT);
    w.open.corner_radius = r;
}

// ---------------------------------------------------------------- елементи

/// Картка: заокруглений блок на тлі панелі.
pub fn card<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    egui::Frame::new()
        .fill(CARD)
        .stroke(Stroke::new(1.0, BORDER))
        .corner_radius(R)
        .inner_margin(Margin::same(14))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            add(ui)
        })
        .inner
}

/// Розділ з заголовком і вмістом у картці.
pub fn section<R>(ui: &mut Ui, icon: &str, heading: &str, add: impl FnOnce(&mut Ui) -> R) -> R {
    card(ui, |ui| {
        ui.label(subtitle(with_icon(icon, heading)).color(ACCENT));
        // Тонка лінія під заголовком, як у вікнах гри.
        let r = ui.available_rect_before_wrap();
        ui.painter().hline(r.x_range(), r.top() + 2.0, Stroke::new(1.0, GRID));
        ui.add_space(8.0);
        add(ui)
    })
}

/// Рядок списку: підсвічується під мишею, клікабельний.
pub fn row(ui: &mut Ui, selected: bool, height: f32, add: impl FnOnce(&mut Ui)) -> Response {
    let width = ui.available_width();
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(width, height), Sense::click());
    if ui.is_rect_visible(rect) {
        let fill = if selected {
            ACCENT_BG
        } else if resp.hovered() {
            HOVER
        } else {
            Color32::TRANSPARENT
        };
        ui.painter().rect_filled(rect, RF, fill);
        if selected {
            ui.painter().rect_stroke(rect, RF, Stroke::new(1.0, ACCENT.gamma_multiply(0.45)), egui::StrokeKind::Inside);
            let bar = egui::Rect::from_min_size(rect.min, Vec2::new(3.0, rect.height()));
            ui.painter().rect_filled(bar, 0.0, ACCENT);
        }
        let inner = rect.shrink2(Vec2::new(10.0, 4.0));
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(inner).layout(Layout::left_to_right(Align::Center)));
        // Текст у рядку не виділяється і не забирає клік у самого рядка.
        child.style_mut().interaction.selectable_labels = false;
        let flag = egui::Id::new("theme_row_has_cells");
        ui.ctx().data_mut(|d| d.insert_temp(flag, false));
        add(&mut child);
        // Рядок таблиці (з комірками) — лінія-межа під ним.
        if ui.ctx().data(|d| d.get_temp::<bool>(flag)).unwrap_or(false) {
            let y = rect.bottom() + ui.spacing().item_spacing.y / 2.0;
            ui.painter().hline(rect.x_range(), y, Stroke::new(1.0, GRID));
        }
    }
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    resp
}

/// Комірка фіксованої ширини (для рівних колонок у рядках).
pub fn cell<R>(ui: &mut Ui, width: f32, align: Align, add: impl FnOnce(&mut Ui) -> R) -> R {
    let h = ui.available_height().max(ui.spacing().interact_size.y);
    let layout = if align == Align::Max {
        Layout::right_to_left(Align::Center)
    } else {
        Layout::left_to_right(Align::Center)
    };
    let r = ui.allocate_ui_with_layout(Vec2::new(width, h), layout, |ui| {
        ui.set_width(width);
        add(ui)
    });
    // Вертикальних меж між колонками немає: рядки розділяє лише тонка горизонтальна лінія.
    ui.ctx().data_mut(|d| d.insert_temp(egui::Id::new("theme_row_has_cells"), true));
    r.inner
}

/// Дворядкова комірка: назва й дрібний підпис під нею.
pub fn two_lines(ui: &mut Ui, width: f32, top: RichText, bottom: RichText) {
    cell(ui, width, Align::Min, |ui| {
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 1.0;
            ui.add(egui::Label::new(top).truncate());
            ui.add(egui::Label::new(bottom).truncate());
        });
    });
}

/// Пункт бічного меню: значок і назва на всю ширину; у вузькому режимі — лише значок.
pub fn nav_item(ui: &mut Ui, selected: bool, icon: &str, label: &str, compact: bool, height: f32) -> Response {
    let w = ui.available_width();
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, height), egui::Sense::click());
    let p = ui.painter();
    // Вибраний пункт — світла плашка з темним текстом, як кнопки меню в грі.
    if selected {
        p.rect_filled(rect, RF, SELECT);
    } else if resp.hovered() {
        p.rect_filled(rect, RF, HOVER);
        p.rect_stroke(rect, RF, Stroke::new(1.0, BORDER), egui::StrokeKind::Inside);
    }
    let col = if selected {
        SELECT_TEXT
    } else if resp.hovered() {
        TEXT
    } else {
        MUTED
    };
    if compact {
        p.text(rect.center(), egui::Align2::CENTER_CENTER, icon, egui::FontId::proportional(17.0), col);
        return resp.on_hover_text(label);
    }
    p.text(rect.left_center() + Vec2::new(14.0, 0.0), egui::Align2::LEFT_CENTER, icon, egui::FontId::proportional(16.0), col);
    p.text(
        rect.left_center() + Vec2::new(42.0, 0.0),
        egui::Align2::LEFT_CENTER,
        label.to_uppercase(),
        egui::FontId::new(14.0, heading()),
        if selected { SELECT_TEXT } else if resp.hovered() { TEXT } else { Color32::from_rgb(178, 176, 162) },
    );
    resp
}

/// Скільки місця займе `segmented` з такими підписами.
pub fn segmented_width<'a>(ui: &Ui, labels: impl Iterator<Item = &'a str>) -> f32 {
    let pad = ui.spacing().button_padding.x * 2.0 + 2.0;
    let text = |s: &str| ui.painter().layout_no_wrap(s.to_string(), FontId::proportional(13.5), TEXT).size().x;
    labels.map(|l| text(l) + pad).sum::<f32>() + 8.0
}

/// Перемикач з кількох варіантів (сегментований).
pub fn segmented<T: PartialEq + Clone>(ui: &mut Ui, value: &mut T, options: &[(T, &str)]) -> bool {
    let mut changed = false;
    // У розкладці справа наліво ряд іде у зворотному порядку — тоді й варіанти перевертаємо.
    let rtl = ui.layout().prefer_right_to_left();
    let ordered: Vec<&(T, &str)> = if rtl { options.iter().rev().collect() } else { options.iter().collect() };
    egui::Frame::new()
        .fill(FIELD)
        .stroke(Stroke::new(1.0, BORDER))
        .corner_radius(R)
        .inner_margin(Margin::same(2))
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            ui.horizontal(|ui| {
                for (v, label) in ordered {
                    let on = value == v;
                    let btn = egui::Button::new(RichText::new(*label).size(13.5).color(if on { SELECT_TEXT } else { MUTED }))
                        .fill(if on { SELECT } else { Color32::TRANSPARENT })
                        .stroke(Stroke::NONE)
                        .corner_radius(R)
                        .min_size(Vec2::new(0.0, 22.0));
                    if ui.add(btn).clicked() && !on {
                        *value = v.clone();
                        changed = true;
                    }
                }
            });
        });
    changed
}

/// Невеликий значок з тлом.
pub fn chip(ui: &mut Ui, text: impl Into<String>, fg: Color32, bg: Color32) -> Response {
    let galley = ui.painter().layout_no_wrap(text.into(), FontId::proportional(12.5), fg);
    let size = galley.size() + Vec2::new(14.0, 4.0);
    let (rect, resp) = ui.allocate_exact_size(size, Sense::hover());
    if ui.is_rect_visible(rect) {
        ui.painter().rect_filled(rect, RF, bg);
        ui.painter().galley(rect.center() - galley.size() / 2.0, galley, fg);
    }
    resp
}

/// Блок показника: дрібний підпис над великим числом.
pub fn stat(ui: &mut Ui, width: f32, label: &str, value: RichText) {
    egui::Frame::new()
        .fill(CARD_HI)
        .stroke(Stroke::new(1.0, GRID))
        .corner_radius(R)
        .inner_margin(Margin::symmetric(10, 7))
        .show(ui, |ui| {
            // Вміст = ширина мінус поля (2×10) і рамка (2×1): інакше блок ширший за відведене
            // місце, і панель, що підлаштовується під вміст, розширюється з кожним кадром.
            ui.set_width(width - 22.0);
            // Завжди підпис над числом, навіть у горизонтальному ряду з перенесенням.
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 1.0;
                ui.label(small(label.to_uppercase()).size(11.0));
                ui.label(value.size(17.0).family(heading()));
            });
        });
}

/// Основна кнопка (акцентна).
pub fn primary(text: impl Into<String>) -> egui::Button<'static> {
    egui::Button::new(RichText::new(text.into().to_uppercase()).color(SELECT_TEXT).family(heading()))
        .fill(SELECT)
        .stroke(Stroke::NONE)
        .min_size(Vec2::new(0.0, 28.0))
}

/// Тиха кнопка з піктограмою.
pub fn icon_button(ui: &mut Ui, icon: &str, hint: &str) -> Response {
    ui.add(egui::Button::new(RichText::new(icon).size(15.0)).fill(Color32::TRANSPARENT).min_size(Vec2::splat(28.0)))
        .on_hover_text(hint)
}

/// Поле пошуку з піктограмою.
pub fn search(ui: &mut Ui, text: &mut String, hint: &str, width: f32) -> Response {
    egui::Frame::new()
        .fill(FIELD)
        .stroke(Stroke::new(1.0, BORDER))
        .corner_radius(R)
        .inner_margin(Margin::symmetric(9, 3))
        .show(ui, |ui| {
            // Ширина поля не залежить від того, чи видно кнопку «Очистити»: інакше панель,
            // яка підлаштовується під вміст, розширювалася б з кожним кадром.
            const CLEAR_W: f32 = 24.0;
            ui.set_max_width((width - 20.0).max(80.0));
            ui.horizontal(|ui| {
                ui.label(RichText::new(I_SEARCH).color(MUTED));
                let text_w = (ui.available_width() - CLEAR_W - ui.spacing().item_spacing.x).max(40.0);
                let resp = ui.add(
                    egui::TextEdit::singleline(text)
                        .hint_text(hint)
                        .frame(egui::Frame::NONE)
                        .desired_width(text_w),
                );
                if !text.is_empty()
                    && ui
                        .add_sized([CLEAR_W, 20.0], egui::Button::new(RichText::new(I_CLOSE).size(12.0)).frame(false))
                        .on_hover_text(crate::i18n::tr("Очистити"))
                        .clicked()
                {
                    text.clear();
                }
                resp
            })
            .inner
        })
        .inner
}

/// Порожній стан по центру: піктограма, заголовок, підказка.
pub fn empty(ui: &mut Ui, icon: &str, heading: &str, hint: &str) {
    ui.vertical_centered(|ui| {
        ui.add_space((ui.available_height() * 0.3).min(160.0));
        ui.label(RichText::new(icon).size(36.0).color(BORDER));
        ui.add_space(6.0);
        ui.label(subtitle(heading));
        ui.label(muted(hint));
    });
}

/// Заголовки колонок для рядків-списків.
pub fn header_row(ui: &mut Ui, cols: &[(f32, Align, &str)]) {
    ui.horizontal(|ui| {
        ui.add_space(10.0);
        for (w, a, t) in cols {
            cell(ui, *w, *a, |ui| ui.label(small(*t)));
        }
    });
    let r = ui.available_rect_before_wrap();
    ui.painter().hline(r.x_range(), r.top(), Stroke::new(1.0, BORDER));
    ui.add_space(2.0);
}
