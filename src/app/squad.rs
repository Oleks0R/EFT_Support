//! Вкладка «Загін»: команда з TarkovTracker, спільні квести, синхронізація позначок «Виконано».

use std::collections::BTreeSet;
use std::time::{Duration, Instant};

use eframe::egui::{self, RichText};

use super::{theme, App, GOLD, GREEN, Msg, Payload, RED, Tab};
use crate::api::Task;
use crate::i18n::{fold, tr};
use crate::tracker::{self, Member, TaskStatus, Team, TokenInfo};

/// Як часто автоматично оновлювати загін, поки відкрита вкладка (API просить ≥ 60 с).
const TEAM_REFRESH: Duration = Duration::from_secs(120);

pub enum TrackerMsg {
    Connected(Result<(TokenInfo, Option<Team>), String>),
    Team(Result<Team, String>),
    Mine(Result<Member, String>),
    Written(Result<(), String>),
}

pub struct TrackerState {
    token_input: String,
    info: Option<TokenInfo>,
    team: Option<Team>,
    busy: bool,
    error: Option<String>,
    notice: Option<String>,
    last_team_fetch: Option<Instant>,
    // фільтри таблиці
    query: String,
    map: String,
    only_active: bool,
    min_members: usize,
}

impl Default for TrackerState {
    fn default() -> Self {
        Self {
            token_input: String::new(),
            info: None,
            team: None,
            busy: false,
            error: None,
            notice: None,
            last_team_fetch: None,
            query: String::new(),
            map: String::new(),
            only_active: true,
            min_members: 1,
        }
    }
}

enum SquadAction {
    Connect(String),
    Disconnect,
    RefreshTeam,
    Import,
    OpenTask(String),
    SetSync(bool),
    FilterMap(String),
}

pub fn status_badge(ui: &mut egui::Ui, st: TaskStatus) {
    match st {
        TaskStatus::Done => ui.colored_label(GREEN, "✔").on_hover_text(tr("виконано")),
        TaskStatus::Active => ui.colored_label(GOLD, "●").on_hover_text(tr("прийнято, в процесі")),
        TaskStatus::Failed => ui.colored_label(RED, "✖").on_hover_text(tr("провалено")),
        TaskStatus::None => ui.weak("·").on_hover_text(tr("не прийнято")),
    };
}

fn task_maps(task: &Task) -> String {
    let mut names: BTreeSet<&str> = BTreeSet::new();
    if let Some(m) = &task.map {
        names.insert(&m.name);
    }
    for o in &task.objectives {
        for m in &o.maps {
            names.insert(&m.name);
        }
    }
    if names.is_empty() {
        tr("будь-яка").into()
    } else {
        names.into_iter().collect::<Vec<_>>().join(", ")
    }
}

impl App {
    fn spawn_tracker(&self, ctx: &egui::Context, job: impl FnOnce() -> TrackerMsg + Send + 'static) {
        let tx = self.tx.clone();
        let ctx = ctx.clone();
        let tag = self.tag();
        std::thread::spawn(move || {
            let msg = job();
            let _ = tx.send(Msg {
                tag,
                payload: Payload::Tracker(msg),
            });
            ctx.request_repaint();
        });
    }

    /// Підключитися збереженим токеном поточного режиму (якщо він є).
    pub(super) fn tracker_connect(&mut self, ctx: &egui::Context) {
        let Some(token) = self.progress.token().map(str::to_string) else {
            return;
        };
        self.tt.busy = true;
        self.tt.error = None;
        self.tt.notice = None;
        self.tt.last_team_fetch = Some(Instant::now());
        self.spawn_tracker(ctx, move || {
            TrackerMsg::Connected(tracker::token_info(&token).and_then(|info| {
                let team = if info.can("TP") {
                    Some(tracker::team_progress(&token)?)
                } else {
                    None
                };
                Ok((info, team))
            }))
        });
    }

    fn tracker_refresh_team(&mut self, ctx: &egui::Context) {
        let Some(token) = self.progress.token().map(str::to_string) else {
            return;
        };
        self.tt.busy = true;
        self.tt.last_team_fetch = Some(Instant::now());
        self.spawn_tracker(ctx, move || TrackerMsg::Team(tracker::team_progress(&token)));
    }

    fn tracker_import(&mut self, ctx: &egui::Context) {
        let Some(token) = self.progress.token().map(str::to_string) else {
            return;
        };
        self.tt.busy = true;
        self.spawn_tracker(ctx, move || TrackerMsg::Mine(tracker::my_progress(&token)));
    }

    /// Відправити позначку «Виконано» у TarkovTracker, якщо синхронізацію увімкнено.
    pub(super) fn tracker_write(&mut self, ctx: &egui::Context, task_id: &str, done: bool) {
        self.tracker_push(ctx, task_id, if done { "completed" } else { "uncompleted" });
    }

    /// Відправити той самий стан для багатьох квестів: по черзі, щоб не впертися в ліміт запитів.
    pub(super) fn tracker_push_many(&mut self, ctx: &egui::Context, ids: Vec<String>, state: &'static str) {
        let can_write = self.tt.info.as_ref().is_some_and(|i| i.can("WP"));
        // Квестів з вікі TarkovTracker ще не знає.
        let ids: Vec<String> = ids.into_iter().filter(|id| !self.only_on_wiki(id)).collect();
        if !self.progress.tracker_sync || !can_write || ids.is_empty() {
            return;
        }
        let Some(token) = self.progress.token().map(str::to_string) else {
            return;
        };
        self.spawn_tracker(ctx, move || {
            let send = |id: &String| {
                std::thread::sleep(std::time::Duration::from_millis(300));
                tracker::set_task(&token, id, state)
            };
            TrackerMsg::Written(ids.iter().try_for_each(send))
        });
    }

    fn only_on_wiki(&self, id: &str) -> bool {
        crate::wiki_quests::is_wiki(id) || self.tasks.data.iter().any(|t| t.from_wiki && t.id == id)
    }

    /// Відправити стан квесту (`completed`/`uncompleted`/`active`/`failed`).
    pub(super) fn tracker_push(&mut self, ctx: &egui::Context, task_id: &str, state: &'static str) {
        let can_write = self.tt.info.as_ref().is_some_and(|i| i.can("WP"));
        if !self.progress.tracker_sync || !can_write || self.only_on_wiki(task_id) {
            return;
        }
        let Some(token) = self.progress.token().map(str::to_string) else {
            return;
        };
        let id = task_id.to_string();
        self.spawn_tracker(ctx, move || TrackerMsg::Written(tracker::set_task(&token, &id, state)));
    }

    pub(super) fn tracker_apply(&mut self, msg: TrackerMsg) {
        match msg {
            TrackerMsg::Connected(Ok((info, team))) => {
                self.tt.busy = false;
                self.tt.error = None;
                let want = match self.progress.game_mode.as_str() {
                    "pve" => "pve",
                    "seasonal" => "seasonal",
                    _ => "pvp",
                };
                if info.game_mode != want {
                    self.tt.notice = Some(tf!(
                        "Увага: токен для режиму «{}», а в програмі обрано «{}».",
                        info.game_mode, want
                    ));
                }
                self.tt.info = Some(info);
                self.tt.team = team;
            }
            TrackerMsg::Connected(Err(e)) => {
                self.tt.busy = false;
                self.tt.info = None;
                self.tt.team = None;
                self.tt.error = Some(tf!("Не вдалося підключитися: {}", e));
            }
            TrackerMsg::Team(r) => {
                self.tt.busy = false;
                match r {
                    Ok(t) => {
                        self.tt.team = Some(t);
                        self.tt.error = None;
                    }
                    Err(e) => self.tt.error = Some(tf!("Не вдалося оновити загін: {}", e)),
                }
            }
            TrackerMsg::Mine(r) => {
                self.tt.busy = false;
                match r {
                    Ok(m) => {
                        let mut ids: BTreeSet<String> = m
                            .tasks_progress
                            .iter()
                            .filter(|t| t.complete && !t.failed)
                            .map(|t| t.id.clone())
                            .collect();
                        let mut failed: BTreeSet<String> =
                            m.tasks_progress.iter().filter(|t| t.failed).map(|t| t.id.clone()).collect();
                        let n = ids.len();
                        let mut active: BTreeSet<String> = m
                            .tasks_progress
                            .iter()
                            .filter(|t| t.active && !t.complete && !t.failed)
                            .map(|t| t.id.clone())
                            .collect();
                        // Квестів з вікі TarkovTracker не знає: їхні позначки лишаємо.
                        for t in self.tasks.data.iter().filter(|t| t.from_wiki) {
                            let p = &self.progress;
                            for (set, on) in [(&mut ids, p.is_done(&t.id)), (&mut active, p.is_active(&t.id)), (&mut failed, p.failed_recorded(&t.id))] {
                                if on {
                                    set.insert(t.id.clone());
                                }
                            }
                        }
                        self.progress.replace_done(ids);
                        self.progress.replace_active(active);
                        self.progress.replace_failed(failed);
                        if m.player_level > 0 {
                            // У TarkovTracker рівень вписують вручну; профіль гри точніший.
                            let known = self.progress.profile().map_or(0, |p| p.level());
                            self.progress.set_level(m.player_level.max(known));
                        }
                        if matches!(m.pmc_faction.to_uppercase().as_str(), "BEAR" | "USEC") {
                            self.progress.faction = m.pmc_faction.to_uppercase();
                        }
                        self.progress.save();
                        self.tt.notice = Some(tf!(
                            "Прогрес взято з TarkovTracker: виконаних квестів — {}.",
                            n
                        ));
                    }
                    Err(e) => self.tt.error = Some(tf!("Не вдалося отримати прогрес: {}", e)),
                }
            }
            TrackerMsg::Written(Ok(())) => {}
            TrackerMsg::Written(Err(e)) => {
                self.tt.error = Some(tf!("Позначку не відправлено в TarkovTracker: {}", e));
            }
        }
    }

    /// Стан квесту в кожного учасника загону (для картки квесту).
    pub(super) fn squad_statuses(&self, task_id: &str) -> Vec<(String, TaskStatus)> {
        let Some(team) = &self.tt.team else {
            return Vec::new();
        };
        team.members
            .iter()
            .map(|m| (m.name().to_string(), m.status(task_id)))
            .collect()
    }

    pub(super) fn squad_tab(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();

        // Автооновлення загону, поки вкладка відкрита.
        let can_team = self.tt.info.as_ref().is_some_and(|i| i.can("TP"));
        if can_team
            && !self.tt.busy
            && self
                .tt
                .last_team_fetch
                .is_none_or(|t| t.elapsed() >= TEAM_REFRESH)
        {
            self.tracker_refresh_team(&ctx);
        }
        ctx.request_repaint_after(TEAM_REFRESH);

        let mut actions: Vec<SquadAction> = Vec::new();
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(theme::PANEL).inner_margin(egui::Margin::same(14)))
            .show(ui, |ui| {
            self.squad_header(ui, &mut actions);
            if let Some(team) = &self.tt.team {
                ui.separator();
                squad_members(ui, team);
                ui.separator();
                self.squad_maps(ui, &mut actions);
                ui.separator();
                self.squad_table(ui, &mut actions);
            }
        });

        for a in actions {
            match a {
                SquadAction::Connect(token) => {
                    self.progress.set_token(Some(token.trim().to_string()));
                    self.progress.save();
                    self.tt.token_input.clear();
                    self.tracker_connect(&ctx);
                }
                SquadAction::Disconnect => {
                    self.progress.set_token(None);
                    self.progress.save();
                    self.tt = TrackerState::default();
                }
                SquadAction::RefreshTeam => self.tracker_refresh_team(&ctx),
                SquadAction::Import => self.tracker_import(&ctx),
                SquadAction::OpenTask(id) => {
                    self.selected_task = Some(id);
                    self.tab = Tab::Quests;
                }
                SquadAction::SetSync(on) => {
                    self.progress.tracker_sync = on;
                    self.progress.save();
                }
                SquadAction::FilterMap(name) => self.tt.map = name,
            }
        }
    }

    fn squad_header(&mut self, ui: &mut egui::Ui, actions: &mut Vec<SquadAction>) {
        let mode_name = match self.progress.game_mode.as_str() { "pve" => "PvE", "seasonal" => tr("Сезон"), _ => "PvP" };
        let prefix = tracker::expected_prefix(&self.progress.game_mode);
        ui.label(theme::title(theme::with_icon(theme::I_SQUAD, &tf!("Загін · {}", mode_name))));

        let connected = self.progress.token().is_some();
        if !connected {
            ui.add_space(6.0);
            ui.label(theme::muted(tr("Загін працює через TarkovTracker: учасники бачать квести один одного й спільні цілі на мапах.")));
            ui.add_space(8.0);
            let step = |ui: &mut egui::Ui, n: u32, add: &mut dyn FnMut(&mut egui::Ui)| {
                ui.horizontal(|ui| {
                    let (rect, _) = ui.allocate_exact_size(egui::vec2(26.0, 26.0), egui::Sense::hover());
                    ui.painter().circle_filled(rect.center(), 13.0, theme::ACCENT_BG);
                    ui.painter().text(
                        rect.center(),
                        egui::Align2::CENTER_CENTER,
                        n.to_string(),
                        egui::FontId::new(14.0, theme::semibold()),
                        GOLD,
                    );
                    ui.add_space(4.0);
                    ui.vertical(|ui| add(ui));
                });
                ui.add_space(6.0);
            };
            theme::card(ui, |ui| {
                ui.set_max_width(720.0);
                ui.label(theme::subtitle(tr("Як під'єднатися")));
                ui.add_space(8.0);
                step(ui, 1, &mut |ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(tr("Увійдіть на"));
                        ui.hyperlink_to("tarkovtracker.org", tracker::SITE);
                        ui.label(theme::muted(tr("(через Discord, Twitch або Google)")));
                    });
                });
                step(ui, 2, &mut |ui| {
                    ui.label(tr("У розділі Team створіть команду або вступіть у команду друга за його запрошенням."));
                });
                step(ui, 3, &mut |ui| {
                    ui.label(tf!("У налаштуваннях акаунта створіть API-токен для режиму {}.", mode_name));
                    ui.label(theme::small(tf!(
                        "Він починається з {}. Увімкніть дозволи: читання прогресу, прогрес команди, за бажанням — запис.",
                        prefix
                    )));
                });
                step(ui, 4, &mut |ui| {
                    ui.label(tr("Вставте токен сюди. Кожен учасник загону робить те саме у своїй програмі."));
                });
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    egui::Frame::new()
                        .fill(theme::FIELD)
                        .stroke(egui::Stroke::new(1.0, theme::BORDER))
                        .corner_radius(theme::R)
                        .inner_margin(egui::Margin::symmetric(9, 5))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.label(RichText::new(theme::I_KEY).color(theme::MUTED));
                                ui.add(
                                    egui::TextEdit::singleline(&mut self.tt.token_input)
                                        .password(true)
                                        .frame(egui::Frame::NONE)
                                        .hint_text(tf!("API-токен {}…", prefix))
                                        .desired_width(380.0),
                                );
                            });
                        });
                    let ok = !self.tt.token_input.trim().is_empty() && !self.tt.busy;
                    if ui.add_enabled(ok, theme::primary(tr("Підключити"))).clicked() {
                        actions.push(SquadAction::Connect(self.tt.token_input.clone()));
                    }
                });
                let t = self.tt.token_input.trim();
                if !t.is_empty() && !t.starts_with(prefix) {
                    ui.label(
                        RichText::new(theme::with_icon(
                            theme::I_WARN,
                            &tf!("Токен для режиму {} має починатися з {}. Режим перемикається вгорі справа.", mode_name, prefix),
                        ))
                        .color(GOLD),
                    );
                }
                ui.add_space(4.0);
                ui.label(theme::small(theme::with_icon(
                    theme::I_INFO,
                    tr("Токен зберігається лише на цьому комп'ютері. Нікому його не показуйте."),
                )));
            });
        }
        ui.horizontal_wrapped(|ui| {
            if self.tt.busy {
                ui.spinner();
                ui.label(tr("Зв'язок з TarkovTracker…"));
            }
            if let Some(info) = &self.tt.info {
                let perms: Vec<&str> = [("GP", tr("мій прогрес")), ("TP", tr("загін")), ("WP", tr("запис"))]
                    .iter()
                    .filter(|(p, _)| info.can(p))
                    .map(|(_, n)| *n)
                    .collect();
                ui.colored_label(GREEN, tr("Підключено"));
                ui.weak(tf!("· дозволи: {}", perms.join(", ")));
                if !info.note.is_empty() {
                    ui.weak(format!("· «{}»", info.note));
                }
            }
            if connected {
                if ui.add_enabled(!self.tt.busy && self.tt.info.as_ref().is_some_and(|i| i.can("TP")), egui::Button::new(tr("Оновити загін"))).clicked() {
                    actions.push(SquadAction::RefreshTeam);
                }
                if ui
                    .add_enabled(
                        !self.tt.busy && self.tt.info.as_ref().is_some_and(|i| i.can("GP")),
                        egui::Button::new(tr("Взяти мій прогрес з TarkovTracker")),
                    )
                    .on_hover_text(tr("Замінить локальні позначки «Виконано» для цього режиму на дані з TarkovTracker"))
                    .clicked()
                {
                    actions.push(SquadAction::Import);
                }
                if ui.button(tr("Відключити")).clicked() {
                    actions.push(SquadAction::Disconnect);
                }
                if self.tt.info.is_none() && !self.tt.busy && ui.button(tr("Повторити")).clicked() {
                    // повторна спроба з тим самим токеном
                    if let Some(t) = self.progress.token() {
                        actions.push(SquadAction::Connect(t.to_string()));
                    }
                }
            }
        });

        if let Some(info) = &self.tt.info {
            let mut sync = self.progress.tracker_sync;
            let resp = ui.add_enabled(
                info.can("WP"),
                egui::Checkbox::new(&mut sync, tr("Відправляти мої позначки «Виконано» у TarkovTracker")),
            );
            if !info.can("WP") {
                resp.on_disabled_hover_text(tr("Токен без дозволу на запис"));
            } else if sync != self.progress.tracker_sync {
                actions.push(SquadAction::SetSync(sync));
            }
            if !info.can("TP") {
                ui.colored_label(GOLD, tr("Токен без дозволу на прогрес команди — створіть токен з цим дозволом, щоб бачити загін."));
            }
        }
        if connected {
            invite_qr(ui, &mut self.progress.squad_invite);
        }
        if let Some(e) = &self.tt.error {
            ui.colored_label(RED, e);
        }
        if let Some(n) = &self.tt.notice {
            ui.colored_label(GOLD, n);
        }
    }

    fn squad_table(&mut self, ui: &mut egui::Ui, actions: &mut Vec<SquadAction>) {
        let Some(team) = &self.tt.team else { return };
        let n = team.members.len().max(1);
        self.tt.min_members = self.tt.min_members.clamp(1, n);

        let mut maps: BTreeSet<String> = BTreeSet::new();
        for t in &self.tasks.data {
            if let Some(m) = &t.map {
                maps.insert(m.name.clone());
            }
        }

        ui.label(RichText::new(tr("Спільні квести")).strong().size(16.0));
        ui.horizontal_wrapped(|ui| {
            ui.add(
                egui::TextEdit::singleline(&mut self.tt.query)
                    .hint_text(tr("Пошук квесту…"))
                    .desired_width(200.0),
            );
            egui::ComboBox::from_id_salt("squad_map")
                .selected_text(if self.tt.map.is_empty() { tr("Усі мапи") } else { &self.tt.map })
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut self.tt.map, String::new(), tr("Усі мапи"));
                    for m in &maps {
                        ui.selectable_value(&mut self.tt.map, m.clone(), m);
                    }
                });
            ui.checkbox(&mut self.tt.only_active, tr("Лише прийняті"));
            ui.label(tr("Потрібен щонайменше"));
            ui.add(egui::Slider::new(&mut self.tt.min_members, 1..=n));
            ui.label(tr("учасникам"));
        });

        if self.tasks.data.is_empty() {
            ui.weak(tr("Список квестів ще не завантажено з tarkov.dev — назви з'являться після оновлення даних."));
            return;
        }

        let q = fold(self.tt.query.trim());
        let mut rows: Vec<(&Task, Vec<TaskStatus>, usize)> = self
            .tasks
            .data
            .iter()
            .filter(|t| super::name_matches(&q, &t.id, &t.name, "", &self.alt_tasks))
            .filter(|t| {
                self.tt.map.is_empty()
                    || t.map.as_ref().is_some_and(|m| m.name == self.tt.map)
                    || t.objectives
                        .iter()
                        .any(|o| o.maps.iter().any(|m| m.name == self.tt.map))
            })
            .filter_map(|t| {
                let st: Vec<TaskStatus> = team.members.iter().map(|m| m.status(&t.id)).collect();
                let need = st
                    .iter()
                    .filter(|s| match s {
                        TaskStatus::Active => true,
                        TaskStatus::None => !self.tt.only_active,
                        _ => false,
                    })
                    .count();
                (need >= self.tt.min_members).then_some((t, st, need))
            })
            .collect();
        rows.sort_by(|a, b| b.2.cmp(&a.2).then_with(|| a.0.name.cmp(&b.0.name)));

        ui.weak(tf!(
            "Квестів: {} · ✔ виконано · ● прийнято · ✖ провалено · · не прийнято. Клік по назві відкриває квест.",
            rows.len()
        ));

        egui::ScrollArea::both().auto_shrink([false, false]).show(ui, |ui| {
            egui::Grid::new("squad_grid")
                .striped(true)
                .num_columns(4 + team.members.len())
                .spacing([16.0, 6.0])
                .show(ui, |ui| {
                    ui.label(RichText::new(tr("Квест")).strong());
                    ui.label(RichText::new(tr("Торговець")).strong());
                    ui.label(RichText::new(tr("Мапа")).strong());
                    for m in &team.members {
                        ui.label(RichText::new(m.name()).strong());
                    }
                    ui.label(RichText::new(tr("Потрібно")).strong());
                    ui.end_row();

                    for (task, st, need) in &rows {
                        let mut name = RichText::new(&task.name);
                        if task.kappa_required {
                            name = name.color(GOLD);
                        }
                        if ui.link(name).clicked() {
                            actions.push(SquadAction::OpenTask(task.id.clone()));
                        }
                        ui.label(&task.trader.name);
                        ui.weak(task_maps(task));
                        for s in st {
                            status_badge(ui, *s);
                        }
                        ui.label(need.to_string());
                        ui.end_row();
                    }
                });
        });
    }
}

fn squad_members(ui: &mut egui::Ui, team: &Team) {
    ui.label(RichText::new(tf!("Учасники ({})", team.members.len())).strong().size(16.0));
    ui.horizontal_wrapped(|ui| {
        for m in &team.members {
            egui::Frame::group(ui.style()).show(ui, |ui| {
                ui.vertical(|ui| {
                    let me = !team.self_id.is_empty() && m.user_id == team.self_id;
                    ui.label(
                        RichText::new(format!("{}{}", m.name(), if me { tr(" (ви)") } else { "" }))
                            .strong()
                            .color(if me { GOLD } else { ui.visuals().text_color() }),
                    );
                    ui.weak(tf!(
                        "рів. {} · {} · виконано {}",
                        m.player_level,
                        if m.pmc_faction.is_empty() { "—" } else { &m.pmc_faction },
                        m.completed_count()
                    ));
                });
            });
        }
    });
}

/// Чи стосується квест мапи (обов'язкові цілі на ній або мапа квесту).
fn touches(task: &Task, map_id: &str) -> bool {
    task.map.as_ref().is_some_and(|m| m.id == map_id)
        || task.objectives.iter().any(|o| !o.optional && o.on_map(map_id))
}

impl App {
    /// Скільки прийнятих квестів у кожного учасника на кожній мапі, спільні квести і з чого почати.
    fn squad_maps(&self, ui: &mut egui::Ui, actions: &mut Vec<SquadAction>) {
        let Some(team) = &self.tt.team else { return };
        if self.tasks.data.is_empty() || self.maps.data.is_empty() {
            return;
        }
        let mut seen = BTreeSet::new();
        // (мапа, кількість на учасника, спільних)
        let mut rows: Vec<(&str, Vec<usize>, usize)> = Vec::new();
        for m in self.maps.data.iter().filter(|m| seen.insert(m.name.clone())) {
            let on_map: Vec<&Task> = self.tasks.data.iter().filter(|t| touches(t, &m.id)).collect();
            let per: Vec<usize> = team
                .members
                .iter()
                .map(|mem| on_map.iter().filter(|t| mem.status(&t.id) == TaskStatus::Active).count())
                .collect();
            let shared = on_map
                .iter()
                .filter(|t| {
                    team.members
                        .iter()
                        .filter(|mem| mem.status(&t.id) == TaskStatus::Active)
                        .count()
                        >= 2
                })
                .count();
            if per.iter().any(|n| *n > 0) {
                rows.push((&m.name, per, shared));
            }
        }
        let score = |r: &(&str, Vec<usize>, usize)| r.2 * 3 + r.1.iter().sum::<usize>();
        rows.sort_by(|a, b| score(b).cmp(&score(a)).then_with(|| a.0.cmp(b.0)));

        egui::CollapsingHeader::new(RichText::new(tr("Квести по мапах")).strong().size(16.0))
            .default_open(true)
            .show(ui, |ui| {
                if rows.is_empty() {
                    ui.weak(tr("Ніхто з загону ще не прийняв квестів на конкретних мапах."));
                    return;
                }
                let best = &rows[0];
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new(tr("Почніть разом з:")).strong());
                    ui.label(RichText::new(best.0).strong().size(16.0).color(GOLD));
                    ui.weak(tf!(
                        "— спільних квестів: {}, усього прийнятих у загону: {}",
                        best.2,
                        best.1.iter().sum::<usize>()
                    ));
                });
                egui::ScrollArea::vertical()
                    .id_salt("squad_maps_scroll")
                    .max_height(230.0)
                    .show(ui, |ui| {
                        egui::Grid::new("squad_maps_grid")
                            .striped(true)
                            .num_columns(2 + team.members.len())
                            .spacing([16.0, 4.0])
                            .show(ui, |ui| {
                                ui.label(RichText::new(tr("Мапа")).strong());
                                for m in &team.members {
                                    ui.label(RichText::new(m.name()).strong());
                                }
                                ui.label(RichText::new(tr("Спільні")).strong());
                                ui.end_row();
                                for (name, per, shared) in &rows {
                                    if ui.link(*name).on_hover_text(tr("Показати квести цієї мапи в таблиці нижче")).clicked() {
                                        actions.push(SquadAction::FilterMap(name.to_string()));
                                    }
                                    for n in per {
                                        if *n > 0 {
                                            ui.label(n.to_string());
                                        } else {
                                            ui.weak("—");
                                        }
                                    }
                                    if *shared > 0 {
                                        ui.colored_label(GREEN, RichText::new(shared.to_string()).strong());
                                    } else {
                                        ui.weak("0");
                                    }
                                    ui.end_row();
                                }
                            });
                    });
            });
    }
}

/// Поле для посилання-запрошення в команду TarkovTracker і QR-код до нього.
fn invite_qr(ui: &mut egui::Ui, invite: &mut String) {
    egui::CollapsingHeader::new(tr("Запросити друзів (посилання або QR-код)"))
        .default_open(false)
        .show(ui, |ui| {
            ui.weak(tr("Скопіюйте посилання-запрошення зі сторінки команди на tarkovtracker.org і вставте сюди — друзі зможуть відсканувати QR-код телефоном."));
            ui.horizontal(|ui| {
                ui.add(
                    egui::TextEdit::singleline(invite)
                        .hint_text("https://tarkovtracker.org/…")
                        .desired_width(420.0),
                );
                if ui.button(tr("Копіювати")).clicked() {
                    ui.ctx().copy_text(invite.clone());
                }
                ui.hyperlink_to(tr("Сторінка команди"), tracker::SITE);
            });
            let link = invite.trim();
            if link.is_empty() {
                return;
            }
            match qrcode::QrCode::new(link.as_bytes()) {
                Ok(code) => {
                    let n = code.width();
                    let colors = code.to_colors();
                    let cell = 5.0;
                    let quiet = 4.0 * cell;
                    let side = n as f32 * cell + quiet * 2.0;
                    let (rect, _) = ui.allocate_exact_size(egui::Vec2::splat(side), egui::Sense::hover());
                    let p = ui.painter();
                    p.rect_filled(rect, theme::RF, egui::Color32::WHITE);
                    for y in 0..n {
                        for x in 0..n {
                            if colors[y * n + x] == qrcode::Color::Dark {
                                let min = rect.min + egui::Vec2::new(quiet + x as f32 * cell, quiet + y as f32 * cell);
                                p.rect_filled(egui::Rect::from_min_size(min, egui::Vec2::splat(cell)), 0.0, egui::Color32::BLACK);
                            }
                        }
                    }
                }
                Err(e) => {
                    ui.colored_label(RED, tf!("Не вдалося створити QR-код: {}", e));
                }
            }
        });
}