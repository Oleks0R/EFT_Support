//! Локальне збереження: кеш даних API та прогрес гравця (поряд з .exe у папці `eft_data`).

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use crate::api::Task;
use crate::gamelog::{LogEvent, QuestEvent};

pub fn data_dir() -> PathBuf {
    let base = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|p| p.to_path_buf()))
        .unwrap_or_else(|| PathBuf::from("."));
    let dir = base.join("eft_data");
    let _ = std::fs::create_dir_all(&dir);
    dir
}

pub fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

pub fn load_json<T: DeserializeOwned>(name: &str) -> Option<T> {
    let text = std::fs::read_to_string(data_dir().join(name)).ok()?;
    serde_json::from_str(&text).ok()
}

pub fn save_json<T: Serialize>(name: &str, value: &T) {
    let path = data_dir().join(name);
    let tmp = path.with_extension("tmp");
    if let Ok(text) = serde_json::to_string(value)
        && std::fs::write(&tmp, text).is_ok()
    {
        let _ = std::fs::rename(&tmp, &path);
    }
}

pub fn cache_name(kind: &str, tag: &str) -> String {
    format!("cache_{kind}_{tag}.json")
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Cached<T> {
    pub fetched_at: u64,
    pub data: T,
}

/// Налаштування та прогрес гравця. Прогрес окремий для PvP і PvE.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Progress {
    /// Мова назв з гри (предмети, квести, мапи): en або ru.
    pub lang: String,
    /// Мова інтерфейсу: uk, en або ru.
    pub ui_lang: String,
    pub game_mode: String,
    pub completed_tasks: BTreeMap<String, BTreeSet<String>>,
    pub hideout_levels: BTreeMap<String, BTreeMap<String, i64>>,
    /// Токени TarkovTracker для кожного режиму (regular/pve). Зберігаються лише локально.
    pub tracker_tokens: BTreeMap<String, String>,
    /// Надсилати позначки «Виконано» у TarkovTracker.
    pub tracker_sync: bool,
    /// Прийняті (активні) квести — з логів гри або TarkovTracker.
    pub active_tasks: BTreeMap<String, BTreeSet<String>>,
    /// Скільки предметів уже зібрано (кнопки «+»/«−»).
    pub collected: BTreeMap<String, BTreeMap<String, i64>>,
    /// Ключі, які є в наявності.
    pub owned_keys: BTreeMap<String, BTreeSet<String>>,
    /// Читати логи гри для автосинхронізації квестів.
    pub log_sync: bool,
    /// Папка гри (якщо не знайдено автоматично).
    pub game_dir: String,
    /// Скільки байтів кожного лог-файлу вже прочитано.
    pub log_offsets: BTreeMap<String, u64>,
    /// Сесія гри, з якої почався прогрес після вайпу (для кожного режиму): старіші логи не враховуємо.
    pub wipes: BTreeMap<String, u64>,
    /// Посилання-запрошення в команду TarkovTracker (для QR-коду).
    pub squad_invite: String,
    /// Рівень гравця для кожного режиму (0 — невідомо).
    pub player_level: BTreeMap<String, i64>,
    /// Профіль з файлу tarkov.dev (для кожного режиму).
    pub profiles: BTreeMap<String, crate::profile::Profile>,
    /// Фракція ЧВК: «BEAR», «USEC» або порожньо (невідомо — показуємо квести обох).
    pub faction: String,
    /// Бічне меню згорнуте до значків.
    pub nav_compact: bool,
    /// Хрестик вікна згортає програму в трей, а не закриває.
    pub close_to_tray: bool,
    /// Сповіщення Windows, коли куплений предмет час продавати.
    pub notify_toast: bool,
    /// Зроблені одноразові ритуали Кола сектантів (за режимом гри).
    pub circle: BTreeMap<String, BTreeSet<String>>,
    /// Виконані кроки ще не зданих квестів: режим → квест → кроки.
    pub steps: BTreeMap<String, BTreeMap<String, BTreeSet<String>>>,
    /// Виконані цілі сюжетних розділів (за режимом гри).
    pub story: BTreeMap<String, BTreeSet<String>>,
    /// Показувати всі квести, а не лише доступні зараз.
    pub quests_all: bool,
    /// Показувати виконані квести у списку.
    pub show_done_quests: bool,
    /// Куплені на барахолці предмети, які чекають вигідного продажу (для кожного режиму).
    pub trades: BTreeMap<String, Vec<Trade>>,
    /// Вікно цін поверх гри: гаряча клавіша увімкнена.
    pub overlay_enabled: bool,
    /// Комбінація для вікна цін, напр. «Ctrl+Shift+F».
    pub overlay_hotkey: String,
    /// Непрозорість фону вікна цін (0.5–1.0).
    pub overlay_opacity: f32,
    /// Ховати вікно цін, коли клацнули в інше вікно.
    pub overlay_hide_on_blur: bool,
    pub overlay_pos: Option<[f32; 2]>,
    pub overlay_size: Option<[f32; 2]>,
    /// Останні запити у вікні цін.
    pub overlay_recent: Vec<String>,
    /// Квести, вибрані для спільного плану рейду.
    pub raid_picked: Vec<String>,
    /// Квести, про які гравець підтвердив: вони справді ще не виконані.
    pub seen_quests: BTreeMap<String, BTreeSet<String>>,
    /// Провалені квести: з логів гри, TarkovTracker або позначені вручну.
    pub failed_tasks: BTreeMap<String, BTreeSet<String>>,
    /// Провалені, бо здано взаємовиключний квест (поточний режим). Не зберігається:
    /// рахується заново з виконаних, тож зняли позначку там — зник провал і тут.
    #[serde(skip)]
    pub lost_tasks: BTreeSet<String>,
    /// Масштаб інтерфейсу (0.8–1.5).
    pub ui_zoom: f32,
    /// Коли починається рейд, відкривати екран рейду.
    pub auto_raid_screen: bool,
    /// Завантажувати фото місць з eft.su для відкритого квесту.
    pub site_photos: bool,
    /// Кроки першого запуску пройдено або пропущено.
    pub onboarded: bool,
    /// Версія, зміни якої користувач уже бачив.
    pub last_version: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Trade {
    pub item_id: String,
    /// За скільки купили.
    pub buy: i64,
    /// За скільки треба продати, щоб отримати бажаний прибуток.
    pub target: i64,
    pub at: u64,
    /// Чи вже сповіщали, що ціна дійшла до цілі.
    pub notified: bool,
}

impl Default for Progress {
    fn default() -> Self {
        Self {
            lang: "en".into(),
            ui_lang: "uk".into(),
            game_mode: "regular".into(),
            completed_tasks: BTreeMap::new(),
            hideout_levels: BTreeMap::new(),
            tracker_tokens: BTreeMap::new(),
            tracker_sync: true,
            active_tasks: BTreeMap::new(),
            collected: BTreeMap::new(),
            owned_keys: BTreeMap::new(),
            log_sync: true,
            game_dir: String::new(),
            log_offsets: BTreeMap::new(),
            wipes: BTreeMap::new(),
            squad_invite: String::new(),
            player_level: BTreeMap::new(),
            profiles: BTreeMap::new(),
            quests_all: false,
            show_done_quests: false,
            trades: BTreeMap::new(),
            overlay_enabled: true,
            overlay_hotkey: "Ctrl+Shift+F".into(),
            overlay_opacity: 0.94,
            overlay_hide_on_blur: true,
            overlay_pos: None,
            overlay_size: None,
            overlay_recent: Vec::new(),
            raid_picked: Vec::new(),
            seen_quests: BTreeMap::new(),
            failed_tasks: BTreeMap::new(),
            lost_tasks: BTreeSet::new(),
            ui_zoom: 1.0,
            auto_raid_screen: true,
            site_photos: false,
            onboarded: false,
            last_version: String::new(),
            faction: String::new(),
            nav_compact: false,
            close_to_tray: true,
            notify_toast: true,
            circle: BTreeMap::new(),
            steps: BTreeMap::new(),
            story: BTreeMap::new(),
        }
    }
}

fn set_flag(map: &mut BTreeMap<String, BTreeSet<String>>, mode: &str, id: &str, on: bool) {
    let set = map.entry(mode.to_string()).or_default();
    if on {
        set.insert(id.to_string());
    } else {
        set.remove(id);
    }
}

/// Один режим узяти з іншого прогресу (немає там — прибрати й тут).
fn copy_key<T: Clone>(to: &mut BTreeMap<String, T>, from: &BTreeMap<String, T>, mode: &str) {
    match from.get(mode) {
        Some(v) => to.insert(mode.to_string(), v.clone()),
        None => to.remove(mode),
    };
}

impl Progress {
    /// Подія квесту з логів гри.
    pub fn apply_event(&mut self, e: &LogEvent) {
        match e.kind {
            QuestEvent::Started => self.set_active_in(&e.mode, &e.task_id, true),
            QuestEvent::Finished => {
                self.set_done_in(&e.mode, &e.task_id, true);
                self.set_active_in(&e.mode, &e.task_id, false);
            }
            QuestEvent::Failed => self.set_failed_in(&e.mode, &e.task_id, true),
        }
    }

    /// Замінити все, що стирає вайп, прогресом `from`; інші режими й налаштування не чіпаємо.
    pub fn copy_mode(&mut self, from: &Progress, mode: &str) {
        copy_key(&mut self.completed_tasks, &from.completed_tasks, mode);
        copy_key(&mut self.active_tasks, &from.active_tasks, mode);
        copy_key(&mut self.failed_tasks, &from.failed_tasks, mode);
        copy_key(&mut self.seen_quests, &from.seen_quests, mode);
        copy_key(&mut self.story, &from.story, mode);
        copy_key(&mut self.circle, &from.circle, mode);
        copy_key(&mut self.steps, &from.steps, mode);
        copy_key(&mut self.hideout_levels, &from.hideout_levels, mode);
        copy_key(&mut self.collected, &from.collected, mode);
        copy_key(&mut self.owned_keys, &from.owned_keys, mode);
        copy_key(&mut self.player_level, &from.player_level, mode);
        copy_key(&mut self.profiles, &from.profiles, mode);
        copy_key(&mut self.trades, &from.trades, mode);
        copy_key(&mut self.wipes, &from.wipes, mode);
        self.raid_picked = from.raid_picked.clone();
        self.faction = from.faction.clone();
    }

    pub fn is_active(&self, task_id: &str) -> bool {
        self.active_tasks
            .get(&self.game_mode)
            .is_some_and(|s| s.contains(task_id))
    }

    pub fn set_active_in(&mut self, mode: &str, task_id: &str, on: bool) {
        set_flag(&mut self.active_tasks, mode, task_id, on);
        if on {
            // Проваленим квестом гра дає зайнятися знову — тоді це вже не провал.
            set_flag(&mut self.failed_tasks, mode, task_id, false);
        }
    }

    pub fn set_done_in(&mut self, mode: &str, task_id: &str, on: bool) {
        set_flag(&mut self.completed_tasks, mode, task_id, on);
        if on {
            set_flag(&mut self.failed_tasks, mode, task_id, false);
        }
    }

    pub fn set_failed_in(&mut self, mode: &str, task_id: &str, on: bool) {
        set_flag(&mut self.failed_tasks, mode, task_id, on);
        if on {
            set_flag(&mut self.active_tasks, mode, task_id, false);
            set_flag(&mut self.completed_tasks, mode, task_id, false);
            // Узятий удруге квест починається з нуля.
            if let Some(m) = self.steps.get_mut(mode) {
                m.remove(task_id);
            }
        }
    }

    /// Чи позначено крок `i` квесту виконаним.
    pub fn step_done(&self, task: &Task, i: usize) -> bool {
        let Some(set) = self.steps.get(&self.game_mode).and_then(|m| m.get(&task.id)) else { return false };
        task.objectives.get(i).is_some_and(|o| !o.id.is_empty() && set.contains(&o.id)) || set.contains(&format!("#{i}"))
    }

    pub fn set_step(&mut self, task: &Task, i: usize, on: bool) {
        let Some(o) = task.objectives.get(i) else { return };
        let mode = self.steps.entry(self.game_mode.clone()).or_default();
        let set = mode.entry(task.id.clone()).or_default();
        // Поки дані зі старого кешу, id кроку невідомий — тоді тримаємось його номера.
        let by_number = format!("#{i}");
        if on {
            set.insert(if o.id.is_empty() { by_number } else { o.id.clone() });
        } else {
            set.remove(&o.id);
            set.remove(&by_number);
        }
        if set.is_empty() {
            mode.remove(&task.id);
        }
    }

    /// Провал записано (з логів, TarkovTracker чи вручну), а не виведено з іншого квесту.
    pub fn failed_recorded(&self, task_id: &str) -> bool {
        self.failed_tasks.get(&self.game_mode).is_some_and(|s| s.contains(task_id))
    }

    pub fn is_failed(&self, task_id: &str) -> bool {
        !self.is_done(task_id) && (self.failed_recorded(task_id) || self.lost_tasks.contains(task_id))
    }

    pub fn replace_failed(&mut self, ids: BTreeSet<String>) {
        self.failed_tasks.insert(self.game_mode.clone(), ids);
    }

    pub fn is_seen(&self, task_id: &str) -> bool {
        self.seen_quests.get(&self.game_mode).is_some_and(|s| s.contains(task_id))
    }

    pub fn set_seen(&mut self, task_id: &str, on: bool) {
        let mode = self.game_mode.clone();
        set_flag(&mut self.seen_quests, &mode, task_id, on);
    }

    pub fn replace_active(&mut self, ids: BTreeSet<String>) {
        self.active_tasks.insert(self.game_mode.clone(), ids);
    }

    pub fn collected(&self, item_id: &str) -> i64 {
        self.collected
            .get(&self.game_mode)
            .and_then(|m| m.get(item_id))
            .copied()
            .unwrap_or(0)
    }

    pub fn set_collected(&mut self, item_id: &str, n: i64) {
        let m = self.collected.entry(self.game_mode.clone()).or_default();
        if n <= 0 {
            m.remove(item_id);
        } else {
            m.insert(item_id.to_string(), n);
        }
    }

    pub fn has_key(&self, item_id: &str) -> bool {
        self.owned_keys
            .get(&self.game_mode)
            .is_some_and(|s| s.contains(item_id))
    }

    pub fn set_key(&mut self, item_id: &str, on: bool) {
        let mode = self.game_mode.clone();
        set_flag(&mut self.owned_keys, &mode, item_id, on);
    }

    pub fn token(&self) -> Option<&str> {
        self.tracker_tokens
            .get(&self.game_mode)
            .map(String::as_str)
            .filter(|t| !t.trim().is_empty())
    }

    pub fn set_token(&mut self, token: Option<String>) {
        match token {
            Some(t) => self.tracker_tokens.insert(self.game_mode.clone(), t),
            None => self.tracker_tokens.remove(&self.game_mode),
        };
    }

    pub fn replace_done(&mut self, ids: BTreeSet<String>) {
        self.completed_tasks.insert(self.game_mode.clone(), ids);
    }

    pub fn is_done(&self, task_id: &str) -> bool {
        self.completed_tasks
            .get(&self.game_mode)
            .is_some_and(|s| s.contains(task_id))
    }

    pub fn set_done(&mut self, task_id: &str, done: bool) {
        let mode = self.game_mode.clone();
        self.set_done_in(&mode, task_id, done);
    }

    pub fn story_done(&self, objective_id: &str) -> bool {
        self.story.get(&self.game_mode).is_some_and(|s| s.contains(objective_id))
    }

    pub fn set_story(&mut self, objective_id: &str, on: bool) {
        let mode = self.game_mode.clone();
        set_flag(&mut self.story, &mode, objective_id, on);
    }

    pub fn circle_done(&self, key: &str) -> bool {
        self.circle.get(&self.game_mode).is_some_and(|s| s.contains(key))
    }

    pub fn set_circle_done(&mut self, key: &str, on: bool) {
        let mode = self.game_mode.clone();
        set_flag(&mut self.circle, &mode, key, on);
    }

    fn task_sets(&mut self) -> impl Iterator<Item = &mut BTreeSet<String>> {
        [&mut self.completed_tasks, &mut self.active_tasks, &mut self.failed_tasks, &mut self.seen_quests]
            .into_iter()
            .flat_map(|m| m.values_mut())
    }

    /// Чи є серед позначених квестів такі, що підходять під `test`.
    pub fn has_tasks(&mut self, test: impl Fn(&str) -> bool) -> bool {
        self.raid_picked.iter().any(|id| test(id)) || self.task_sets().any(|s| s.iter().any(|id| test(id)))
    }

    /// Замінити id квестів у всіх позначках; `true` — щось змінилося.
    pub fn rename_tasks(&mut self, new_id: impl Fn(&str) -> Option<String>) -> bool {
        let mut changed = false;
        for set in self.task_sets() {
            let moved: Vec<(String, String)> = set.iter().filter_map(|id| Some((id.clone(), new_id(id)?))).collect();
            for (old, new) in moved {
                set.remove(&old);
                set.insert(new);
                changed = true;
            }
        }
        for id in &mut self.raid_picked {
            if let Some(new) = new_id(id) {
                *id = new;
                changed = true;
            }
        }
        changed
    }

    pub fn level(&self) -> i64 {
        self.player_level.get(&self.game_mode).copied().unwrap_or(0)
    }

    /// Профіль поточного режиму.
    pub fn profile(&self) -> Option<&crate::profile::Profile> {
        self.profiles.get(&self.game_mode)
    }

    pub fn set_level(&mut self, level: i64) {
        self.player_level.insert(self.game_mode.clone(), level.max(0));
    }

    pub fn trades(&self) -> &[Trade] {
        self.trades.get(&self.game_mode).map_or(&[], Vec::as_slice)
    }

    pub fn trades_mut(&mut self) -> &mut Vec<Trade> {
        self.trades.entry(self.game_mode.clone()).or_default()
    }

    pub fn station_level(&self, station_id: &str) -> i64 {
        self.hideout_levels
            .get(&self.game_mode)
            .and_then(|m| m.get(station_id))
            .copied()
            .unwrap_or(0)
    }

    pub fn set_station_level(&mut self, station_id: &str, level: i64) {
        self.hideout_levels
            .entry(self.game_mode.clone())
            .or_default()
            .insert(station_id.to_string(), level);
    }

    pub fn save(&self) {
        save_json("progress.json", self);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::Objective;

    #[test]
    fn marks_steps_of_a_quest() {
        let step = |id: &str| Objective { id: id.into(), ..Default::default() };
        let old = Task { id: "t".into(), objectives: vec![step(""), step("")], ..Default::default() };
        let new = Task { id: "t".into(), objectives: vec![step("a"), step("b")], ..Default::default() };
        let mut p = Progress::default();
        p.set_step(&old, 1, true);
        assert!(p.step_done(&new, 1) && !p.step_done(&new, 0), "позначка зі старого кешу лишається");
        p.set_step(&new, 1, false);
        assert!(!p.step_done(&new, 1) && p.steps["regular"].is_empty());
        p.set_step(&new, 0, true);
        let moved = Task { objectives: vec![step("b"), step("a")], ..new.clone() };
        assert!(p.step_done(&moved, 1), "порядок кроків у даних може змінитися");
        p.game_mode = "pve".into();
        assert!(!p.step_done(&new, 0));
        p.game_mode = "regular".into();
        p.set_failed_in("regular", "t", true);
        assert!(!p.step_done(&new, 0), "провалений квест починають спочатку");
    }
}
