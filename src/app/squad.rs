//! Вкладка «Загін»: команда з TarkovTracker, спільні квести, синхронізація позначок «Виконано».

use std::collections::BTreeSet;
use std::time::{Duration, Instant};

use eframe::egui::{self, RichText};

use super::{App, GOLD, GREEN, Msg, Payload, RED, Tab};
use crate::api::Task;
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
        TaskStatus::Done => ui.colored_label(GREEN, "✔").on_hover_text("виконано"),
        TaskStatus::Active => ui.colored_label(GOLD, "●").on_hover_text("прийнято, в процесі"),
        TaskStatus::Failed => ui.colored_label(RED, "✖").on_hover_text("провалено"),
        TaskStatus::None => ui.weak("·").on_hover_text("не прийнято"),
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
        "будь-яка".into()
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

    /// Відправити стан квесту (`completed`/`uncompleted`/`active`/`failed`).
    pub(super) fn tracker_push(&mut self, ctx: &egui::Context, task_id: &str, state: &'static str) {
        let can_write = self.tt.info.as_ref().is_some_and(|i| i.can("WP"));
        if !self.progress.tracker_sync || !can_write {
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
                    self.tt.notice = Some(format!(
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
                self.tt.error = Some(format!("Не вдалося підключитися: {e}"));
            }
            TrackerMsg::Team(r) => {
                self.tt.busy = false;
                match r {
                    Ok(t) => {
                        self.tt.team = Some(t);
                        self.tt.error = None;
                    }
                    Err(e) => self.tt.error = Some(format!("Не вдалося оновити загін: {e}")),
                }
            }
            TrackerMsg::Mine(r) => {
                self.tt.busy = false;
                match r {
                    Ok(m) => {
                        let ids: BTreeSet<String> = m
                            .tasks_progress
                            .iter()
                            .filter(|t| t.complete)
                            .map(|t| t.id.clone())
                            .collect();
                        let n = ids.len();
                        let active: BTreeSet<String> = m
                            .tasks_progress
                            .iter()
                            .filter(|t| t.active && !t.complete)
                            .map(|t| t.id.clone())
                            .collect();
                        self.progress.replace_done(ids);
                        self.progress.replace_active(active);
                        self.progress.save();
                        self.tt.notice = Some(format!(
                            "Прогрес взято з TarkovTracker: виконаних квестів — {n}."
                        ));
                    }
                    Err(e) => self.tt.error = Some(format!("Не вдалося отримати прогрес: {e}")),
                }
            }
            TrackerMsg::Written(Ok(())) => {}
            TrackerMsg::Written(Err(e)) => {
                self.tt.error = Some(format!("Позначку не відправлено в TarkovTracker: {e}"));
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
        egui::CentralPanel::default().show(ui, |ui| {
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
        let mode_name = match self.progress.game_mode.as_str() { "pve" => "PvE", "seasonal" => "Сезон", _ => "PvP" };
        let prefix = tracker::expected_prefix(&self.progress.game_mode);
        ui.heading(RichText::new(format!("Загін · {mode_name}")).strong());

        let connected = self.progress.token().is_some();
        if !connected {
            ui.add_space(4.0);
            ui.label("Загін працює через TarkovTracker: учасники бачать квести один одного.");
            ui.label(RichText::new("Як під'єднатися:").strong());
            ui.horizontal(|ui| {
                ui.label("1. Увійдіть на");
                ui.hyperlink_to("tarkovtracker.org", tracker::SITE);
                ui.label("(можна через Discord/Twitch/Google).");
            });
            ui.label("2. У розділі команди (Team) створіть команду або вступіть у команду друга за його посиланням-запрошенням.");
            ui.label(format!(
                "3. У налаштуваннях акаунта створіть API-токен для режиму {mode_name} (починається з {prefix}) \
                 з дозволами на читання прогресу, читання прогресу команди та, за бажанням, запис прогресу."
            ));
            ui.label("4. Вставте токен нижче. Кожен учасник загону робить те саме у своїй програмі.");
            ui.weak("Токен зберігається лише на цьому комп'ютері (eft_data/progress.json). Нікому його не показуйте.");
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.label("API-токен:");
                ui.add(
                    egui::TextEdit::singleline(&mut self.tt.token_input)
                        .password(true)
                        .hint_text(format!("{prefix}…"))
                        .desired_width(360.0),
                );
                let ok = !self.tt.token_input.trim().is_empty() && !self.tt.busy;
                if ui.add_enabled(ok, egui::Button::new("Підключити")).clicked() {
                    actions.push(SquadAction::Connect(self.tt.token_input.clone()));
                }
            });
            let t = self.tt.token_input.trim();
            if !t.is_empty() && !t.starts_with(prefix) {
                ui.colored_label(
                    GOLD,
                    format!("Токен для режиму {mode_name} має починатися з {prefix}. Режим перемикається вгорі справа."),
                );
            }
        }

        ui.horizontal_wrapped(|ui| {
            if self.tt.busy {
                ui.spinner();
                ui.label("Зв'язок з TarkovTracker…");
            }
            if let Some(info) = &self.tt.info {
                let perms: Vec<&str> = [("GP", "мій прогрес"), ("TP", "загін"), ("WP", "запис")]
                    .iter()
                    .filter(|(p, _)| info.can(p))
                    .map(|(_, n)| *n)
                    .collect();
                ui.colored_label(GREEN, "Підключено");
                ui.weak(format!("· дозволи: {}", perms.join(", ")));
                if !info.note.is_empty() {
                    ui.weak(format!("· «{}»", info.note));
                }
            }
            if connected {
                if ui.add_enabled(!self.tt.busy && self.tt.info.as_ref().is_some_and(|i| i.can("TP")), egui::Button::new("Оновити загін")).clicked() {
                    actions.push(SquadAction::RefreshTeam);
                }
                if ui
                    .add_enabled(
                        !self.tt.busy && self.tt.info.as_ref().is_some_and(|i| i.can("GP")),
                        egui::Button::new("Взяти мій прогрес з TarkovTracker"),
                    )
                    .on_hover_text("Замінить локальні позначки «Виконано» для цього режиму на дані з TarkovTracker")
                    .clicked()
                {
                    actions.push(SquadAction::Import);
                }
                if ui.button("Відключити").clicked() {
                    actions.push(SquadAction::Disconnect);
                }
                if self.tt.info.is_none() && !self.tt.busy && ui.button("Повторити").clicked() {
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
                egui::Checkbox::new(&mut sync, "Відправляти мої позначки «Виконано» у TarkovTracker"),
            );
            if !info.can("WP") {
                resp.on_disabled_hover_text("Токен без дозволу на запис");
            } else if sync != self.progress.tracker_sync {
                actions.push(SquadAction::SetSync(sync));
            }
            if !info.can("TP") {
                ui.colored_label(GOLD, "Токен без дозволу на прогрес команди — створіть токен з цим дозволом, щоб бачити загін.");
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

        ui.label(RichText::new("Спільні квести").strong().size(16.0));
        ui.horizontal_wrapped(|ui| {
            ui.add(
                egui::TextEdit::singleline(&mut self.tt.query)
                    .hint_text("Пошук квесту…")
                    .desired_width(200.0),
            );
            egui::ComboBox::from_id_salt("squad_map")
                .selected_text(if self.tt.map.is_empty() { "Усі мапи" } else { &self.tt.map })
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut self.tt.map, String::new(), "Усі мапи");
                    for m in &maps {
                        ui.selectable_value(&mut self.tt.map, m.clone(), m);
                    }
                });
            ui.checkbox(&mut self.tt.only_active, "Лише прийняті");
            ui.label("Потрібен щонайменше");
            ui.add(egui::Slider::new(&mut self.tt.min_members, 1..=n));
            ui.label("учасникам");
        });

        if self.tasks.data.is_empty() {
            ui.weak("Список квестів ще не завантажено з tarkov.dev — назви з'являться після оновлення даних.");
            return;
        }

        let q = self.tt.query.trim().to_lowercase();
        let mut rows: Vec<(&Task, Vec<TaskStatus>, usize)> = self
            .tasks
            .data
            .iter()
            .filter(|t| q.is_empty() || t.name.to_lowercase().contains(&q))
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

        ui.weak(format!(
            "Квестів: {} · ✔ виконано · ● прийнято · ✖ провалено · · не прийнято. Клік по назві відкриває квест.",
            rows.len()
        ));

        egui::ScrollArea::both().auto_shrink([false, false]).show(ui, |ui| {
            egui::Grid::new("squad_grid")
                .striped(true)
                .num_columns(4 + team.members.len())
                .spacing([16.0, 6.0])
                .show(ui, |ui| {
                    ui.label(RichText::new("Квест").strong());
                    ui.label(RichText::new("Торговець").strong());
                    ui.label(RichText::new("Мапа").strong());
                    for m in &team.members {
                        ui.label(RichText::new(m.name()).strong());
                    }
                    ui.label(RichText::new("Потрібно").strong());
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
    ui.label(RichText::new(format!("Учасники ({})", team.members.len())).strong().size(16.0));
    ui.horizontal_wrapped(|ui| {
        for m in &team.members {
            egui::Frame::group(ui.style()).show(ui, |ui| {
                ui.vertical(|ui| {
                    let me = !team.self_id.is_empty() && m.user_id == team.self_id;
                    ui.label(
                        RichText::new(format!("{}{}", m.name(), if me { " (ви)" } else { "" }))
                            .strong()
                            .color(if me { GOLD } else { ui.visuals().text_color() }),
                    );
                    ui.weak(format!(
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

        egui::CollapsingHeader::new(RichText::new("Квести по мапах").strong().size(16.0))
            .default_open(true)
            .show(ui, |ui| {
                if rows.is_empty() {
                    ui.weak("Ніхто з загону ще не прийняв квестів на конкретних мапах.");
                    return;
                }
                let best = &rows[0];
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new("Почніть разом з:").strong());
                    ui.label(RichText::new(best.0).strong().size(16.0).color(GOLD));
                    ui.weak(format!(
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
                                ui.label(RichText::new("Мапа").strong());
                                for m in &team.members {
                                    ui.label(RichText::new(m.name()).strong());
                                }
                                ui.label(RichText::new("Спільні").strong());
                                ui.end_row();
                                for (name, per, shared) in &rows {
                                    if ui.link(*name).on_hover_text("Показати квести цієї мапи в таблиці нижче").clicked() {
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
    egui::CollapsingHeader::new("Запросити друзів (посилання або QR-код)")
        .default_open(false)
        .show(ui, |ui| {
            ui.weak("Скопіюйте посилання-запрошення зі сторінки команди на tarkovtracker.org і вставте сюди — друзі зможуть відсканувати QR-код телефоном.");
            ui.horizontal(|ui| {
                ui.add(
                    egui::TextEdit::singleline(invite)
                        .hint_text("https://tarkovtracker.org/…")
                        .desired_width(420.0),
                );
                if ui.button("Копіювати").clicked() {
                    ui.ctx().copy_text(invite.clone());
                }
                ui.hyperlink_to("Сторінка команди", tracker::SITE);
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
                    p.rect_filled(rect, 4.0, egui::Color32::WHITE);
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
                    ui.colored_label(RED, format!("Не вдалося створити QR-код: {e}"));
                }
            }
        });
}