//! Стан квестів (що вже доступне, а що ще закрите) і розкладка дерева квестів.

use std::collections::HashMap;

use crate::api::{Task, TaskRequirement, TaskTraderReq};
use crate::gamelog::{LogEvent, QuestEvent};
use crate::i18n::tr;
use crate::store::Progress;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum State {
    Done,
    Active,
    /// Можна взяти: попередні квести виконано й рівня вистачає.
    Available,
    Locked,
    /// Провалено в грі або закрито іншим квестом.
    Failed,
}

/// Чи виконано одну умову «попередній квест».
pub fn requirement_met(r: &TaskRequirement, p: &Progress) -> bool {
    if r.task.id.is_empty() {
        return true;
    }
    let done = p.is_done(&r.task.id);
    if r.status.is_empty() {
        return done;
    }
    r.status.iter().any(|s| match s.as_str() {
        "complete" => done,
        "active" => done || p.is_active(&r.task.id),
        "failed" => p.is_failed(&r.task.id),
        _ => false,
    })
}

/// Квест більше не робити: виконано або провалено без права взяти ще раз.
pub fn closed(t: &Task, p: &Progress) -> bool {
    p.is_done(&t.id) || (p.is_failed(&t.id) && !t.restartable)
}

/// Квести, які гра провалила мовчки: здано взаємовиключний з ними (у логах про це нічого немає).
/// Лише ті, до яких гравець уже дійшов; інший варіант того самого квесту — не провал.
pub fn lost(tasks: &[Task], p: &Progress) -> std::collections::BTreeSet<String> {
    let mut out = std::collections::BTreeSet::new();
    let rivals: Vec<&Task> = tasks
        .iter()
        .filter(|t| !p.is_done(&t.id))
        .filter(|t| t.excluded_by.iter().any(|x| p.is_done(x) && crate::tiers::twin(&t.id) != Some(x.as_str())))
        .collect();
    // Попередник міг і сам провалитися через той самий вибір, тому йдемо, поки щось додається.
    loop {
        let before = out.len();
        for t in &rivals {
            let reached = |r: &TaskRequirement| {
                requirement_met(r, p) || (out.contains(&r.task.id) && r.status.iter().any(|s| s != "complete"))
            };
            if p.is_active(&t.id) || t.task_requirements.iter().all(reached) {
                out.insert(t.id.clone());
            }
        }
        if out.len() == before {
            return out;
        }
    }
}

/// Чи стосується квест фракції гравця (квести іншої фракції не показуємо зовсім).
pub fn for_faction(t: &Task, p: &Progress) -> bool {
    let f = t.faction_name.as_str();
    p.faction.is_empty() || f.is_empty() || f.eq_ignore_ascii_case("any") || f.eq_ignore_ascii_case(&p.faction)
}

/// Чи вистачає рівня довіри або репутації, які вказав гравець; `None` — він їх не вказав.
pub fn trust_met(r: &TaskTraderReq, p: &Progress) -> Option<bool> {
    let t = p.trust(&r.trader.id);
    let have = match r.kind.as_str() {
        "level" if t.level > 0 => t.level as f64,
        "reputation" => t.reputation?,
        _ => return None,
    };
    Some(match r.compare.as_str() {
        "<" => have < r.value,
        "<=" => have <= r.value,
        ">" => have > r.value,
        _ => have >= r.value,
    })
}

/// Якому рівню торговця відповідають узяті квести: гра не дала б їх раніше.
fn proven_level(all: &[Task], p: &Progress, trader: &str) -> f64 {
    all.iter()
        .filter(|x| p.is_done(&x.id) || p.is_active(&x.id))
        .flat_map(|x| {
            let own = (x.trader.id == trader).then_some(x.tier as f64);
            let req = x.trader_requirements.iter().filter(|r| r.kind == "level" && r.trader.id == trader).map(|r| r.value);
            req.chain(own)
        })
        .fold(1.0, f64::max)
}

/// Вказаний колись рівень торговця застарів: узято квест вищого. `true` — щось піднято.
pub fn raise_trust(all: &[Task], p: &mut Progress) -> bool {
    let known: Vec<String> = p.trust.get(&p.game_mode).into_iter().flatten().filter(|(_, t)| t.level > 0).map(|(id, _)| id.clone()).collect();
    let mut raised = false;
    for id in known {
        let (mut t, proven) = (p.trust(&id), proven_level(all, p, &id) as i64);
        if proven > t.level {
            t.level = proven;
            p.set_trust(&id, t);
            raised = true;
        }
    }
    raised
}

/// `level` — рівень гравця; 0 означає «невідомо», тоді рівень не перевіряємо.
pub fn state(t: &Task, p: &Progress, level: i64) -> State {
    if p.is_done(&t.id) {
        State::Done
    } else if p.is_failed(&t.id) {
        State::Failed
    } else if p.is_active(&t.id) {
        State::Active
    } else if (t.story_gated && !t.gate_open)
        || t.excluded_by.iter().any(|x| p.is_done(x))
        || (level > 0 && t.min_player_level > level)
        || t.trader_requirements.iter().any(|r| trust_met(r, p) == Some(false))
        || !t.task_requirements.iter().all(|r| requirement_met(r, p))
    {
        State::Locked
    } else {
        State::Available
    }
}

/// Що саме відкриває квест, крім рівня гравця й попередніх квестів.
#[derive(Debug, PartialEq)]
pub enum Gate<'a> {
    /// Розмова з одним із торговців.
    Talk(Vec<&'a str>),
    /// Виконати `need` будь-яких квестів торговця з рівнем довіри `tier`; `have` вже виконано.
    Quests { need: usize, have: usize, tier: i64 },
    /// Репутація торговця нижча за вказану.
    BadKarma { trader: &'a str, value: f64 },
    Prestige(i64),
    /// Здано взаємовиключний квест.
    Closed(&'a str),
    /// Сюжетний розділ.
    Chapter(&'static str),
    /// Лише для видання гри.
    Edition(&'static str),
    /// Умова словами вікі (англійською).
    Wiki(&'a str),
    /// У даних немає подробиць.
    Unknown,
}

fn same_tier(a: &Task, b: &Task) -> bool {
    a.tier > 0 && a.tier == b.tier && a.trader.id == b.trader.id && a.id != b.id
}

pub fn gate<'a>(t: &'a Task, all: &'a [Task], p: &Progress) -> Option<Gate<'a>> {
    if let Some(id) = t.excluded_by.iter().find(|x| p.is_done(x)) {
        return Some(Gate::Closed(all.iter().find(|x| &x.id == id).map_or("", |x| x.name.as_str())));
    }
    if !t.story_gated {
        return None;
    }
    if !t.talk_to.is_empty() {
        return Some(Gate::Talk(t.talk_to.iter().map(|x| x.name.as_str()).collect()));
    }
    if let Some(text) = t.extra.strip_prefix("wiki:") {
        return Some(Gate::Wiki(text));
    }
    match t.extra.as_str() {
        "boreas" => return Some(Gate::Chapter("Boreas")),
        "tour" => return Some(Gate::Chapter("Tour")),
        "eod" => return Some(Gate::Edition("Edge of Darkness")),
        _ => {}
    }
    if t.prestige > 0 {
        return Some(Gate::Prestige(t.prestige));
    }
    if let Some(r) = t.trader_requirements.iter().find(|r| r.kind == "reputation" && r.compare.starts_with('<')) {
        return Some(Gate::BadKarma { trader: &r.trader.name, value: r.value });
    }
    if t.tier_need <= 0 || t.tier <= 0 {
        return Some(Gate::Unknown);
    }
    let have = all.iter().filter(|x| same_tier(t, x) && p.is_done(&x.id)).count();
    Some(Gate::Quests { need: t.tier_need as usize, have, tier: t.tier })
}

/// Умова одним рядком: (текст, чи виконано).
pub fn gate_text(t: &Task, all: &[Task], p: &Progress) -> Option<(String, bool)> {
    let taken = p.is_done(&t.id) || p.is_active(&t.id);
    Some(match gate(t, all, p)? {
        Gate::Talk(who) => (tf!("розмова з торговцем у грі: {}", who.join(", ")), taken),
        Gate::Quests { need, have, tier } => (
            tf!("будь-які квести торговця {} з рівнем довіри {}: виконано {} з {}", t.trader.name, tier, have.min(need), need),
            taken || have >= need,
        ),
        Gate::BadKarma { trader, value } => (tf!("репутація {} нижча за {}", trader, value), taken),
        Gate::Closed(name) => (tf!("вже не взяти: виконано «{}»", name), taken),
        Gate::Prestige(n) => (tf!("престиж {}", n), taken),
        Gate::Chapter(name) => (tf!("сюжетний розділ {}", name), taken),
        Gate::Edition(name) => (tf!("лише для видання {}", name), taken),
        Gate::Wiki(text) => (text.to_string(), taken),
        Gate::Unknown => (tr("сюжетний прогрес у грі").to_string(), taken),
    })
}

/// Позначити квести, для яких уже набрано потрібну кількість (або репутація досить низька): гра їх уже показує в торговця.
pub fn open_gates(tasks: &mut [Task], p: &Progress) {
    let open: Vec<bool> = tasks
        .iter()
        .map(|t| match gate(t, tasks, p) {
            Some(Gate::Quests { need, have, .. }) => have >= need,
            Some(Gate::BadKarma { .. }) => t.trader_requirements.iter().all(|r| trust_met(r, p) == Some(true)),
            _ => false,
        })
        .collect();
    for (t, o) in tasks.iter_mut().zip(open) {
        t.gate_open = o;
    }
}

/// Умови торговців, яких програма не може підтвердити: рівень довіри вищий за той,
/// що видно з узятих квестів, або репутація.
pub fn unproven_trust(t: &Task, all: &[Task], p: &Progress) -> Vec<String> {
    t.trader_requirements
        .iter()
        .filter(|r| !r.compare.starts_with('<') && trust_met(r, p) != Some(true))
        .filter_map(|r| match r.kind.as_str() {
            "level" if proven_level(all, p, &r.trader.id) < r.value => Some(tf!("{}: рівень довіри {}", r.trader.name, r.value)),
            "reputation" => Some(tf!("{}: репутація від {}", r.trader.name, r.value)),
            _ => None,
        })
        .collect()
}

/// Невиконані квести, які наблизять до відкриття `t`: спершу ті, які можна робити вже зараз.
pub fn gate_helpers<'a>(t: &Task, all: &'a [Task], p: &Progress, level: i64) -> Vec<&'a Task> {
    match gate(t, all, p) {
        Some(Gate::Quests { need, have, .. }) if have < need && !p.is_done(&t.id) && !p.is_active(&t.id) => {}
        _ => return Vec::new(),
    }
    let mut out: Vec<(u8, &Task)> = all
        .iter()
        .filter(|x| same_tier(t, x) && for_faction(x, p))
        .filter_map(|x| match state(x, p, level) {
            State::Active => Some((0, x)),
            State::Available => Some((1, x)),
            State::Locked => Some((2, x)),
            State::Failed if x.restartable => Some((1, x)),
            State::Done | State::Failed => None,
        })
        .collect();
    out.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.name.cmp(&b.1.name)));
    out.into_iter().map(|x| x.1).collect()
}

/// Квести, які точно виконано, хоч їх і не позначено: наступний квест уже взято або здано,
/// а він вимагає саме виконання цього. Логи гри бачать лише те, що сталося при відкритій програмі,
/// тож без цього старі квести ланцюжка висіли б «доступними», а гілки після них — закритими.
pub fn implied_done(tasks: &[Task], p: &Progress) -> Vec<String> {
    let by_id: HashMap<&str, &Task> = tasks.iter().map(|t| (t.id.as_str(), t)).collect();
    let mut stack: Vec<&str> = tasks.iter().filter(|t| p.is_done(&t.id) || p.is_active(&t.id)).map(|t| t.id.as_str()).collect();
    let mut found: Vec<String> = Vec::new();
    let mut seen: std::collections::HashSet<&str> = stack.iter().copied().collect();
    while let Some(id) = stack.pop() {
        let Some(t) = by_id.get(id) else { continue };
        for r in &t.task_requirements {
            // Достатньо, щоб попередній був лише «прийнятий» або «провалений», — тоді нічого не знаємо.
            let needs_done = r.status.is_empty() || r.status.iter().all(|s| s == "complete");
            let rid = r.task.id.as_str();
            if !needs_done || rid.is_empty() || !by_id.contains_key(rid) || !seen.insert(rid) {
                continue;
            }
            if !p.is_done(rid) {
                found.push(rid.to_string());
            }
            stack.push(rid);
        }
    }
    found
}

/// Сесія, з якої прогрес почався заново: гра видала квест, який уже було здано
/// (або здано судячи з наступних). Двічі той самий квест без вайпу не беруть.
pub fn last_wipe(tasks: &[Task], events: &[LogEvent], mode: &str) -> Option<u64> {
    let fresh = || Progress { game_mode: mode.to_string(), ..Default::default() };
    let once: std::collections::HashSet<&str> = tasks.iter().filter(|t| !t.restartable).map(|t| t.id.as_str()).collect();
    let events: Vec<&LogEvent> = events.iter().filter(|e| e.mode == mode && once.contains(e.task_id.as_str())).collect();
    // Після справжнього вайпу все йде з нуля: видно, як узято кожен зданий квест і як здано кожен
    // попередній. Багато «здано раніше» — отже прогрес той самий, а в ланцюжку просто неточність.
    let from_scratch = |at: u64| {
        let mut p = fresh();
        let (mut started, mut gaps) = (std::collections::HashSet::new(), 0);
        for e in events.iter().filter(|e| e.at >= at) {
            match e.kind {
                QuestEvent::Started => _ = started.insert(e.task_id.as_str()),
                _ => gaps += usize::from(!started.contains(e.task_id.as_str())),
            }
            p.apply_event(e);
        }
        gaps += implied_done(tasks, &p).len();
        gaps * 5 <= started.len()
    };
    let mut p = fresh();
    let mut wipe = None;
    for e in &events {
        if e.kind == QuestEvent::Started && p.is_done(&e.task_id) && wipe != Some(e.at) && from_scratch(e.at) {
            wipe = Some(e.at);
            p = fresh();
        }
        p.apply_event(e);
        for id in implied_done(tasks, &p) {
            p.set_done(&id, true);
        }
    }
    wipe
}

/// Невиконані квести, про які варто спитати гравця: логи могли початися вже після їх здачі.
/// Перші мають бути видимі в грі, якщо їх не здано; другі може ховати рівень довіри чи сюжет.
pub fn unsure<'a>(tasks: &'a [Task], p: &Progress, level: i64) -> (Vec<&'a Task>, Vec<&'a Task>) {
    tasks
        .iter()
        .filter(|t| for_faction(t, p) && !p.is_done(&t.id) && !p.is_failed(&t.id) && !p.is_active(&t.id) && !p.is_seen(&t.id))
        .filter(|t| level <= 0 || t.min_player_level <= level)
        .filter(|t| !t.trader_requirements.iter().any(|r| trust_met(r, p) == Some(false)))
        .filter(|t| t.task_requirements.iter().all(|r| requirement_met(r, p)) && !t.excluded_by.iter().any(|x| p.is_done(x)))
        .partition(|t| (!t.story_gated || t.gate_open) && t.trader_requirements.is_empty())
}

/// Усі квести на шляху до Каппи (позначені нею й усе, що їм передує) від перших до останніх:
/// (індекс у `tasks`, скільки невиконаних квестів шляху чекають на цей).
pub fn kappa_path(tasks: &[Task], p: &Progress) -> Vec<(usize, usize)> {
    let index: HashMap<&str, usize> = tasks.iter().enumerate().map(|(i, t)| (t.id.as_str(), i)).collect();
    // Попередні квести, які треба виконати або хоч прийняти (гілки «провалити» не ведуть до мети).
    let before = |i: usize| {
        tasks[i]
            .task_requirements
            .iter()
            .filter(|r| r.status.is_empty() || r.status.iter().any(|s| s != "failed"))
            .filter_map(|r| index.get(r.task.id.as_str()).copied())
            .collect::<Vec<_>>()
    };
    // Кожен квест разом з усіма попередніми.
    let chain = |start: usize| {
        let mut seen = std::collections::BTreeSet::from([start]);
        let mut stack = vec![start];
        while let Some(i) = stack.pop() {
            stack.extend(before(i).into_iter().filter(|b| seen.insert(*b)));
        }
        seen
    };
    let mut path = std::collections::BTreeSet::new();
    for (i, t) in tasks.iter().enumerate() {
        if t.kappa_required && for_faction(t, p) {
            path.extend(chain(i));
        }
    }
    let chains: Vec<(usize, std::collections::BTreeSet<usize>)> = path.into_iter().map(|i| (i, chain(i))).collect();
    let mut out: Vec<(usize, usize, usize)> = chains
        .iter()
        .map(|(i, own)| {
            let blocks = chains.iter().filter(|(j, c)| j != i && !p.is_done(&tasks[*j].id) && c.contains(i)).count();
            (own.len(), *i, blocks)
        })
        .collect();
    out.sort_unstable();
    out.into_iter().map(|(_, i, blocks)| (i, blocks)).collect()
}

/// Найменший можливий рівень гравця: найвища вимога до рівня серед зданих квестів.
/// Взяті не враховуються: «прийнятим» квест буває й до потрібного рівня (напр., «Путь охотника»).
pub fn level_floor(tasks: &[Task], p: &Progress) -> i64 {
    tasks.iter().filter(|t| p.is_done(&t.id)).map(|t| t.min_player_level).max().unwrap_or(0)
}

/// Фракція з квестів: гравець бере й здає лише квести своєї фракції (BEAR чи USEC).
/// Якщо трапились обидві (напр., позначено вручну помилково) — береться та, якої більше.
pub fn implied_faction(tasks: &[Task], p: &Progress) -> Option<&'static str> {
    let (mut bear, mut usec) = (0, 0);
    for t in tasks.iter().filter(|t| p.is_done(&t.id) || p.is_active(&t.id)) {
        match t.faction_name.to_uppercase().as_str() {
            "BEAR" => bear += 1,
            "USEC" => usec += 1,
            _ => {}
        }
    }
    match (bear, usec) {
        (0, 0) => None,
        (b, u) if b > u => Some("BEAR"),
        (b, u) if u > b => Some("USEC"),
        _ => None,
    }
}

/// Розкладка дерева: колонка — глибина в ланцюжку, рядок — місце в колонці.
pub struct TreeLayout {
    /// (колонка, рядок) для кожного квесту, у тому ж порядку, що й на вході.
    pub pos: Vec<(usize, usize)>,
    /// Зв'язки «попередній → наступний» (індекси у вхідному списку).
    pub edges: Vec<(usize, usize)>,
}

pub fn layout(tasks: &[&Task]) -> TreeLayout {
    let index: HashMap<&str, usize> = tasks.iter().enumerate().map(|(i, t)| (t.id.as_str(), i)).collect();
    let parents: Vec<Vec<usize>> = tasks
        .iter()
        .map(|t| {
            let mut v: Vec<usize> = t
                .task_requirements
                .iter()
                .filter_map(|r| index.get(r.task.id.as_str()).copied())
                .collect();
            v.sort_unstable();
            v.dedup();
            v
        })
        .collect();
    let edges = parents
        .iter()
        .enumerate()
        .flat_map(|(c, ps)| ps.iter().map(move |&p| (p, c)))
        .collect();

    // Глибина = найдовший ланцюжок попередніх квестів (з захистом від циклів).
    fn depth(i: usize, parents: &[Vec<usize>], memo: &mut [Option<usize>], visiting: &mut [bool]) -> usize {
        if let Some(d) = memo[i] {
            return d;
        }
        if visiting[i] {
            return 0;
        }
        visiting[i] = true;
        let d = parents[i]
            .iter()
            .map(|&p| depth(p, parents, memo, visiting) + 1)
            .max()
            .unwrap_or(0);
        visiting[i] = false;
        memo[i] = Some(d);
        d
    }
    let n = tasks.len();
    let mut memo = vec![None; n];
    let mut visiting = vec![false; n];
    let depths: Vec<usize> = (0..n).map(|i| depth(i, &parents, &mut memo, &mut visiting)).collect();
    let max_depth = depths.iter().copied().max().unwrap_or(0);

    let mut row = vec![0usize; n];
    for d in 0..=max_depth {
        let mut col: Vec<(f32, usize)> = (0..n)
            .filter(|&i| depths[i] == d)
            .map(|i| {
                // Ставимо квест навпроти його попередніх, щоб ланцюжки йшли прямо.
                let key = if parents[i].is_empty() {
                    i as f32
                } else {
                    parents[i].iter().map(|&p| row[p] as f32).sum::<f32>() / parents[i].len() as f32
                };
                (key, i)
            })
            .collect();
        col.sort_by(|a, b| {
            a.0.total_cmp(&b.0)
                .then(tasks[a.1].min_player_level.cmp(&tasks[b.1].min_player_level))
                .then(a.1.cmp(&b.1))
        });
        let mut next = 0usize;
        for (k, (key, i)) in col.into_iter().enumerate() {
            let want = if d == 0 { k } else { key.round().max(0.0) as usize };
            row[i] = want.max(next);
            next = row[i] + 1;
        }
    }
    TreeLayout { pos: (0..n).map(|i| (depths[i], row[i])).collect(), edges }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::Named;

    fn task(id: &str, level: i64, reqs: &[(&str, &[&str])]) -> Task {
        Task {
            id: id.into(),
            name: id.into(),
            min_player_level: level,
            task_requirements: reqs
                .iter()
                .map(|(r, st)| TaskRequirement {
                    task: Named { id: r.to_string(), name: r.to_string() },
                    status: st.iter().map(|s| s.to_string()).collect(),
                })
                .collect(),
            ..Default::default()
        }
    }

    #[test]
    fn story_gate_counts_quests_of_the_same_trader_tier() {
        let tiered = |id: &str, trader: &str, tier: i64| {
            let mut t = task(id, 1, &[]);
            t.trader.id = trader.into();
            t.tier = tier;
            t
        };
        let mut goal = tiered("goal", "prapor", 2);
        goal.story_gated = true;
        goal.tier_need = 2;
        let mut all = vec![tiered("a", "prapor", 2), tiered("b", "prapor", 2), tiered("low", "prapor", 1), tiered("other", "skier", 2)];
        all.push(goal.clone());
        let mut p = Progress::default();
        for id in ["a", "low", "other"] {
            p.set_done(id, true);
        }
        assert_eq!(gate(&goal, &all, &p), Some(Gate::Quests { need: 2, have: 1, tier: 2 }));
        assert_eq!(gate_helpers(&goal, &all, &p, 0).iter().map(|t| t.id.as_str()).collect::<Vec<_>>(), ["b"]);
        assert_eq!(state(&goal, &p, 0), State::Locked);
        p.set_done("b", true);
        open_gates(&mut all, &p);
        assert_eq!(state(all.last().unwrap(), &p, 0), State::Available, "лічильник набрано — гра вже дає квест");
        assert!(gate_text(&goal, &all, &p).unwrap().1);
        assert!(gate_helpers(&goal, &all, &p, 0).is_empty());

        goal.tier = 0;
        assert_eq!(gate(&goal, &all, &p), Some(Gate::Unknown), "невідомий лічильник не вигадуємо");
        goal.talk_to = vec![crate::api::Named { name: "Прапор".into(), ..Default::default() }];
        assert_eq!(gate(&goal, &all, &p), Some(Gate::Talk(vec!["Прапор"])));
        assert_eq!(gate(&all[0], &all, &p), None);
    }

    #[test]
    fn trader_conditions_we_cannot_prove() {
        let req = |kind: &str, compare: &str, value: f64| crate::api::TaskTraderReq {
            trader: crate::api::Named { id: "skier".into(), name: "Лижник".into(), ..Default::default() },
            kind: kind.into(),
            value,
            compare: compare.into(),
        };
        let mut goal = task("goal", 1, &[]);
        goal.trader_requirements = vec![req("level", ">=", 3.0)];
        let mut other = task("other", 1, &[]);
        other.trader.id = "skier".into();
        other.tier = 3;
        let all = vec![goal.clone(), other];
        let mut p = Progress::default();
        assert_eq!(unproven_trust(&goal, &all, &p).len(), 1);
        p.set_active_in("regular", "other", true);
        assert!(unproven_trust(&goal, &all, &p).is_empty(), "взято квест того ж рівня довіри");

        // Рівень і репутація, які вказав гравець.
        use crate::store::Trust;
        p.set_trust("skier", Trust { level: 2, reputation: Some(-2.0) });
        assert_eq!(state(&goal, &p, 0), State::Locked, "рівня торговця замало");
        assert!(raise_trust(&all, &mut p) && p.trust("skier").level == 3, "узято квест третього рівня");
        assert_eq!(state(&goal, &p, 0), State::Available);
        goal.trader_requirements = vec![req("reputation", ">=", 0.2)];
        assert_eq!(unproven_trust(&goal, &all, &p).len(), 1);
        p.set_trust("skier", Trust { level: 3, reputation: Some(0.2) });
        assert!(unproven_trust(&goal, &all, &p).is_empty() && state(&goal, &p, 0) == State::Available);

        goal.story_gated = true;
        goal.trader_requirements = vec![req("reputation", "<=", -1.0)];
        assert!(matches!(gate(&goal, &all, &p), Some(Gate::BadKarma { .. })));
        assert_eq!(state(&goal, &p, 0), State::Locked);
        p.set_trust("skier", Trust { level: 3, reputation: Some(-1.5) });
        let mut one = vec![goal.clone()];
        open_gates(&mut one, &p);
        assert_eq!(state(&one[0], &p, 0), State::Available, "репутація досить низька");
        p.set_trust("skier", Trust::default());
        goal.prestige = 2;
        assert_eq!(gate(&goal, &all, &p), Some(Gate::Prestige(2)));

        // Здано взаємовиключний квест — цей уже не взяти.
        let mut rival = task("rival", 1, &[]);
        rival.excluded_by = vec!["other".into()];
        assert_eq!(state(&rival, &p, 0), State::Available);
        p.set_done("other", true);
        assert_eq!(state(&rival, &p, 0), State::Locked);
        assert!(matches!(gate(&rival, &all, &p), Some(Gate::Closed(_))));
    }

    #[test]
    fn availability() {
        let mut p = Progress::default();
        let a = task("a", 1, &[]);
        let b = task("b", 5, &[("a", &["complete"])]);
        let c = task("c", 1, &[("a", &["active"])]);
        let f = task("f", 1, &[("a", &["failed"])]);
        assert_eq!(state(&a, &p, 0), State::Available);
        assert_eq!(state(&b, &p, 0), State::Locked);
        assert_eq!(state(&c, &p, 0), State::Locked);

        p.set_active_in("regular", "a", true);
        assert_eq!(state(&a, &p, 0), State::Active);
        assert_eq!(state(&c, &p, 0), State::Available);
        assert_eq!(state(&b, &p, 0), State::Locked);

        p.set_done("a", true);
        assert_eq!(state(&a, &p, 0), State::Done);
        assert_eq!(state(&b, &p, 0), State::Available);
        assert_eq!(state(&b, &p, 3), State::Locked, "рівня замало");
        assert_eq!(state(&b, &p, 5), State::Available);
        assert_eq!(state(&c, &p, 0), State::Available);
        assert_eq!(state(&f, &p, 0), State::Locked);

        // Квест, який відкриває сюжет гри, доступний лише після того, як гра його видала.
        let mut g = task("g", 1, &[]);
        g.story_gated = true;
        assert_eq!(state(&g, &p, 0), State::Locked);
        p.set_active_in("regular", "g", true);
        assert_eq!(state(&g, &p, 0), State::Active);

        let mut bear = task("h", 1, &[]);
        bear.faction_name = "BEAR".into();
        assert!(for_faction(&bear, &p), "фракція невідома — показуємо");
        p.faction = "USEC".into();
        assert!(!for_faction(&bear, &p));
        assert_eq!(implied_faction(&[a.clone(), bear.clone()], &p), None, "нічого не взято");
        let mode = p.game_mode.clone();
        p.set_active_in(&mode, &bear.id, true);
        assert_eq!(implied_faction(&[a.clone(), bear.clone()], &p), Some("BEAR"));
        assert!(for_faction(&a, &p));
    }

    #[test]
    fn failed_quests() {
        let mut p = Progress::default();
        let mode = p.game_mode.clone();
        let a = task("a", 1, &[]);
        let only_failed = task("f", 1, &[("a", &["failed"])]);
        let any_end = task("e", 1, &[("a", &["complete", "failed"])]);
        let only_done = task("d", 1, &[("a", &["complete"])]);
        p.set_active_in(&mode, "a", true);
        p.set_failed_in(&mode, "a", true);
        assert_eq!(state(&a, &p, 0), State::Failed);
        assert!(!p.is_active("a") && closed(&a, &p));
        assert_eq!(state(&only_failed, &p, 0), State::Available, "провал відкриває наступний квест");
        assert_eq!(state(&any_end, &p, 0), State::Available);
        assert_eq!(state(&only_done, &p, 0), State::Locked);
        assert!(unsure(std::slice::from_ref(&a), &p, 0).0.is_empty(), "про провалений не питаємо");
        // Узяли знову або здали — провал знято.
        p.set_active_in(&mode, "a", true);
        assert_eq!(state(&a, &p, 0), State::Active);
        p.set_failed_in(&mode, "a", true);
        p.set_done("a", true);
        assert_eq!(state(&a, &p, 0), State::Done);
        let again = Task { restartable: true, ..task("r", 1, &[]) };
        p.set_failed_in(&mode, "r", true);
        assert!(!closed(&again, &p), "такий квест можна взяти ще раз");
    }

    #[test]
    fn rival_quest_fails_silently() {
        let rival = |id: &str, by: &str, reqs: &[(&str, &[&str])]| Task { excluded_by: vec![by.into()], ..task(id, 1, reqs) };
        let tasks = vec![
            task("root", 1, &[]),
            task("won", 1, &[("root", &["complete"])]),
            rival("lose", "won", &[("root", &["complete"])]),
            rival("far", "won", &[("never", &["complete"])]),
            rival("also", "won", &[("lose", &["active"])]),
            // Два варіанти «Тарковського стрільця 5»: гра дає один, другий — не провал.
            rival("5bc4826c86f774106d22d88b", "5bc4836986f7740c0152911c", &[]),
        ];
        let mut p = Progress::default();
        for id in ["root", "won", "5bc4836986f7740c0152911c"] {
            p.set_done(id, true);
        }
        p.lost_tasks = lost(&tasks, &p);
        assert_eq!(p.lost_tasks.iter().map(String::as_str).collect::<Vec<_>>(), ["also", "lose"]);
        assert_eq!(state(&tasks[2], &p, 0), State::Failed);
        assert_eq!(state(&tasks[3], &p, 0), State::Locked);
        assert_eq!(state(&tasks[5], &p, 0), State::Locked);
        p.set_done("won", false);
        assert!(lost(&tasks, &p).is_empty(), "зняли позначку — провалу немає");
    }

    #[test]
    fn infers_done_from_later_quests() {
        let a = task("a", 5, &[]);
        let b = task("b", 10, &[("a", &["complete"])]);
        let c = task("c", 20, &[("b", &[])]);
        let d = task("d", 1, &[("x", &["active"])]);
        let x = task("x", 1, &[]);
        let tasks = vec![a, b, c, d, x];
        let mut p = Progress::default();
        assert!(implied_done(&tasks, &p).is_empty());

        // Взято «c» — отже «b» і «a» вже здано.
        p.set_active_in("regular", "c", true);
        let mut got = implied_done(&tasks, &p);
        got.sort();
        assert_eq!(got, vec!["a", "b"]);

        // «d» вимагає лише прийнятого «x» — про виконання «x» нічого не відомо.
        p.set_active_in("regular", "d", true);
        assert!(!implied_done(&tasks, &p).contains(&"x".to_string()));

        assert_eq!(level_floor(&tasks, &p), 0, "активні квести рівень не підказують");
        p.set_done("b", true);
        assert_eq!(level_floor(&tasks, &p), 10);
    }

    #[test]
    fn finds_the_last_wipe() {
        let mut daily = task("daily", 1, &[]);
        daily.restartable = true;
        let tasks = vec![task("a", 1, &[]), task("b", 1, &[("a", &["complete"])]), task("c", 1, &[("b", &["complete"])]), daily];
        let ev = |at: u64, id: &str, kind: QuestEvent| LogEvent { mode: "regular".into(), task_id: id.into(), kind, at };
        use QuestEvent::*;
        // Перших логів уже немає: «a» здано давно, видно лише «c».
        let mut log = vec![ev(1, "daily", Started), ev(1, "daily", Finished), ev(2, "daily", Started), ev(2, "c", Started), ev(3, "c", Finished)];
        assert_eq!(last_wipe(&tasks, &log, "regular"), None);
        log.push(ev(5, "a", Started));
        log.push(ev(5, "a", Finished));
        log.push(ev(6, "b", Started));
        assert_eq!(last_wipe(&tasks, &log, "regular"), Some(5));
        assert_eq!(last_wipe(&tasks, &log, "pve"), None, "вайп лише в одному режимі");
        log.push(ev(9, "a", Started));
        assert_eq!(last_wipe(&tasks, &log, "regular"), Some(9), "беремо останній");
        // Одна неточність у ланцюжку, а далі йдуть пізні квести — вайпу не було.
        let same = [ev(1, "c", Finished), ev(2, "a", Started), ev(2, "c", Started)];
        assert_eq!(last_wipe(&tasks, &same, "regular"), None);
    }

    #[test]
    fn reset_touches_one_mode() {
        let mut p = Progress::default();
        p.set_done("old", true);
        p.set_level(42);
        p.set_done_in("pve", "other", true);
        p.set_token(Some("t".into()));
        let before = p.clone();
        p.copy_mode(&Progress::default(), "regular");
        assert!(!p.is_done("old") && p.level() == 0);
        assert!(p.completed_tasks["pve"].contains("other") && p.token().is_some());
        p.copy_mode(&before, "regular");
        assert!(p.is_done("old") && p.level() == 42, "можна повернути як було");
    }

    #[test]
    fn kappa_path_orders_and_counts_blocks() {
        let mut end = task("end", 1, &[("b", &["complete"]), ("x", &["complete"])]);
        end.kappa_required = true;
        let b = task("b", 1, &[("a", &["complete"]), ("bad", &["failed"])]);
        let tasks = vec![end, b, task("a", 1, &[]), task("x", 1, &[]), task("bad", 1, &[]), task("other", 1, &[])];
        let mut p = Progress::default();
        let ids = |v: Vec<(usize, usize)>| v.into_iter().map(|(i, n)| (tasks[i].id.clone(), n)).collect::<Vec<_>>();
        let want = |v: &[(&str, usize)]| v.iter().map(|(s, n)| (s.to_string(), *n)).collect::<Vec<_>>();
        assert_eq!(ids(kappa_path(&tasks, &p)), want(&[("a", 2), ("x", 1), ("b", 1), ("end", 0)]));
        p.set_done("b", true);
        assert_eq!(ids(kappa_path(&tasks, &p))[0], ("a".to_string(), 1), "виконані не рахуються");
    }

    #[test]
    fn unsure_asks_only_about_open_quests() {
        let mut gated = task("gated", 1, &[]);
        gated.story_gated = true;
        let mut ll = task("ll", 1, &[]);
        ll.trader_requirements = vec![Default::default()];
        let tasks = vec![task("a", 1, &[]), task("b", 1, &[("a", &["complete"])]), task("high", 30, &[]), task("act", 1, &[]), gated, ll];
        let mut p = Progress::default();
        p.set_active_in("regular", "act", true);
        let ids = |v: Vec<&Task>| v.iter().map(|t| t.id.clone()).collect::<Vec<_>>();
        let (ask, maybe) = unsure(&tasks, &p, 10);
        assert_eq!(ids(ask), ["a"]);
        assert_eq!(ids(maybe), ["gated", "ll"]);
        // Позначили виконаним — далі питаємо про наступний у ланцюжку.
        p.set_done("a", true);
        assert_eq!(ids(unsure(&tasks, &p, 10).0), ["b"]);
        // Підтвердили, що він справді ще в грі, — більше не питаємо.
        p.set_seen("b", true);
        assert!(unsure(&tasks, &p, 10).0.is_empty());
    }

    #[test]
    fn layout_columns() {
        let a = task("a", 1, &[]);
        let b = task("b", 1, &[("a", &[])]);
        let c = task("c", 1, &[("a", &[]), ("b", &[])]);
        let x = task("x", 1, &[("missing", &[])]);
        let l = layout(&[&a, &b, &c, &x]);
        assert_eq!(l.pos[0].0, 0);
        assert_eq!(l.pos[1].0, 1);
        assert_eq!(l.pos[2].0, 2, "c іде після найдовшого ланцюжка");
        assert_eq!(l.pos[3].0, 0, "попередній квест поза списком не рахується");
        assert_eq!(l.edges.len(), 3);
        // У кожній колонці рядки не повторюються.
        let mut seen = std::collections::HashSet::new();
        assert!(l.pos.iter().all(|p| seen.insert(*p)));
    }
}
