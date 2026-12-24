//! Клієнт API TarkovTracker (https://api.tarkovtracker.org) — загін (команда) і синхронізація квестів.
//!
//! Токени мають префікс режиму: `PVP_…` або `PVE_…`. Дозволи: GP — читати свій прогрес,
//! TP — читати прогрес команди, WP — записувати прогрес.

use std::time::Duration;

use reqwest::StatusCode;
use reqwest::blocking::{Client, RequestBuilder};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Deserializer};

pub const BASE: &str = "https://api.tarkovtracker.org";
pub const SITE: &str = "https://tarkovtracker.org";

fn nn<'de, D, T>(d: D) -> Result<T, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de> + Default,
{
    Ok(Option::<T>::deserialize(d)?.unwrap_or_default())
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TokenInfo {
    #[serde(default, deserialize_with = "nn")]
    pub permissions: Vec<String>,
    #[serde(default, deserialize_with = "nn")]
    pub game_mode: String,
    #[serde(default, deserialize_with = "nn")]
    pub note: String,
}

impl TokenInfo {
    pub fn can(&self, perm: &str) -> bool {
        self.permissions.iter().any(|p| p == perm)
    }
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskProgress {
    #[serde(default, deserialize_with = "nn")]
    pub id: String,
    #[serde(default, deserialize_with = "nn")]
    pub complete: bool,
    #[serde(default, deserialize_with = "nn")]
    pub active: bool,
    #[serde(default, deserialize_with = "nn")]
    pub failed: bool,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Member {
    #[serde(default, deserialize_with = "nn")]
    pub display_name: String,
    #[serde(default, deserialize_with = "nn")]
    pub user_id: String,
    #[serde(default, deserialize_with = "nn")]
    pub player_level: i64,
    #[serde(default, deserialize_with = "nn")]
    pub pmc_faction: String,
    #[serde(default, deserialize_with = "nn")]
    pub tasks_progress: Vec<TaskProgress>,
}

/// Стан квесту для одного учасника.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TaskStatus {
    Done,
    Active,
    Failed,
    None,
}

impl Member {
    pub fn status(&self, task_id: &str) -> TaskStatus {
        match self.tasks_progress.iter().find(|t| t.id == task_id) {
            // Провалений квест може бути позначений ще й завершеним — провал головніший.
            Some(t) if t.failed => TaskStatus::Failed,
            Some(t) if t.complete => TaskStatus::Done,
            Some(t) if t.active => TaskStatus::Active,
            _ => TaskStatus::None,
        }
    }

    pub fn completed_count(&self) -> usize {
        self.tasks_progress.iter().filter(|t| t.complete && !t.failed).count()
    }

    pub fn name(&self) -> &str {
        if self.display_name.is_empty() {
            crate::i18n::tr("Без імені")
        } else {
            &self.display_name
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct Team {
    pub members: Vec<Member>,
    pub self_id: String,
}

#[derive(Deserialize)]
struct Envelope<T> {
    data: T,
    #[serde(default)]
    meta: Option<serde_json::Value>,
}

fn client() -> Result<Client, String> {
    Client::builder()
        .timeout(Duration::from_secs(30))
        .user_agent(concat!(
            "EFT-Helper/",
            env!("CARGO_PKG_VERSION"),
            " (desktop app)"
        ))
        .build()
        .map_err(|e| e.to_string())
}

fn send<T: DeserializeOwned>(req: RequestBuilder) -> Result<Envelope<T>, String> {
    send_json(req)
}

fn send_json<T: DeserializeOwned>(req: RequestBuilder) -> Result<T, String> {
    let resp = req.send().map_err(|e| tf!("мережа: {}", e))?;
    let status = resp.status();
    let retry = resp
        .headers()
        .get("retry-after")
        .and_then(|v| v.to_str().ok())
        .map(str::to_string);
    let text = resp.text().unwrap_or_default();
    if status.is_success() {
        return serde_json::from_str(&text).map_err(|e| tf!("некоректна відповідь: {}", e));
    }
    let detail = serde_json::from_str::<serde_json::Value>(&text)
        .ok()
        .and_then(|v| {
            v.get("message")
                .or_else(|| v.get("error"))
                .and_then(|m| m.as_str().map(str::to_string))
        })
        .unwrap_or_default();
    let human = match status {
        StatusCode::UNAUTHORIZED => {
            crate::i18n::tr("токен недійсний, відкликаний або не для цього режиму (PvP/PvE)").to_string()
        }
        StatusCode::FORBIDDEN => crate::i18n::tr("токену бракує потрібного дозволу").to_string(),
        StatusCode::TOO_MANY_REQUESTS => format!(
            "{}{}",
            crate::i18n::tr("перевищено ліміт запитів TarkovTracker"),
            retry.map(|s| tf!(", спробуйте через {} с", s)).unwrap_or_default()
        ),
        StatusCode::CONFLICT => crate::i18n::tr("трекінг цього сезону призупинено").to_string(),
        _ => format!("HTTP {status}"),
    };
    Err(if detail.is_empty() {
        human
    } else {
        format!("{human} ({detail})")
    })
}

fn get(token: &str, path: &str) -> Result<RequestBuilder, String> {
    Ok(client()?
        .get(format!("{BASE}{path}"))
        .bearer_auth(token.trim()))
}

/// `/token` повертає поля на верхньому рівні, без обгортки `data`.
pub fn token_info(token: &str) -> Result<TokenInfo, String> {
    send_json(get(token, "/token")?)
}

pub fn my_progress(token: &str) -> Result<Member, String> {
    send::<Member>(get(token, "/progress")?).map(|e| e.data)
}

pub fn team_progress(token: &str) -> Result<Team, String> {
    let env = send::<Vec<Member>>(get(token, "/team/progress")?)?;
    let self_id = env
        .meta
        .as_ref()
        .and_then(|m| m.get("self"))
        .and_then(|s| s.as_str())
        .unwrap_or_default()
        .to_string();
    Ok(Team {
        members: env.data,
        self_id,
    })
}

/// `state`: `completed`, `uncompleted`, `active` або `failed`.
pub fn set_task(token: &str, task_id: &str, state: &str) -> Result<(), String> {
    let req = client()?
        .post(format!("{BASE}/progress/task/{task_id}"))
        .bearer_auth(token.trim())
        .json(&serde_json::json!({ "state": state }));
    send_json::<serde_json::Value>(req).map(|_| ())
}

/// Префікс токена, очікуваний для режиму застосунку (`regular`/`pve`).
pub fn expected_prefix(game_mode: &str) -> &'static str {
    match game_mode {
        "pve" => "PVE_",
        "seasonal" => "SZN_",
        _ => "PVP_",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_team() {
        let json = r#"{"success":true,"data":[{"tasksProgress":[{"id":"t1","complete":true},
            {"id":"t2","complete":false,"active":true},{"id":"t4","complete":true,"failed":true}],"taskObjectivesProgress":[],"hideoutModulesProgress":[],
            "hideoutPartsProgress":[],"tradersProgress":[],"displayName":"Rat","userId":"u1","playerLevel":20,
            "gameEdition":1,"pmcFaction":"USEC"}],"meta":{"self":"u1","hiddenTeammates":[]}}"#;
        let env: Envelope<Vec<Member>> = serde_json::from_str(json).unwrap();
        let m = &env.data[0];
        assert_eq!(m.status("t1"), TaskStatus::Done);
        assert_eq!(m.status("t2"), TaskStatus::Active);
        assert_eq!(m.status("t3"), TaskStatus::None);
        assert_eq!(m.status("t4"), TaskStatus::Failed);
        assert_eq!(m.completed_count(), 1);
        assert_eq!(env.meta.unwrap()["self"], "u1");
    }

    #[test]
    fn parses_token_info() {
        let json = r#"{"success":true,"permissions":["GP","TP"],"token":"PVP_x","owner":"u","note":"n","calls":1,"gameMode":"pvp"}"#;
        let t: TokenInfo = serde_json::from_str(json).unwrap();
        assert!(t.can("TP") && !t.can("WP"));
        assert_eq!(t.game_mode, "pvp");
    }
}
