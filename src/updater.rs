//! Оновлення програми з GitHub Releases.
//!
//! Програма питає GitHub про останній реліз репозиторію, порівнює його тег
//! (`v0.2.0`) зі своєю версією з Cargo.toml і, якщо він новіший, завантажує
//! `eft_helper.exe` з релізу. Запущений .exe у Windows не можна перезаписати,
//! але можна перейменувати, тому старий файл стає `eft_helper.old`, новий стає
//! на його місце, і програма перезапускається. `eft_helper.old` видаляється
//! під час наступного запуску.

use serde::Deserialize;
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

pub const CURRENT: &str = env!("CARGO_PKG_VERSION");
const ASSET: &str = "eft_helper.exe";

/// Репозиторій `власник/назва`. Збірка на GitHub Actions підставляє його сама
/// (змінна `GITHUB_REPOSITORY`); для локальної збірки можна задати `EFT_REPO`.
pub fn repo() -> Option<&'static str> {
    option_env!("EFT_REPO")
        .or(option_env!("GITHUB_REPOSITORY"))
        .filter(|r| r.contains('/'))
}

/// Відповідь API: потрібен лише опис.
#[derive(Deserialize)]
struct Release {
    #[serde(default)]
    body: Option<String>,
}

#[derive(Clone, Debug)]
pub struct Update {
    pub version: String,
    pub notes: String,
    pub page: String,
    pub url: String,
    pub size: u64,
}

/// `v1.2.3` / `1.2.3-beta` → [1, 2, 3].
pub fn parse_version(s: &str) -> Vec<u64> {
    s.trim()
        .trim_start_matches(['v', 'V'])
        .split(['-', '+'])
        .next()
        .unwrap_or("")
        .split('.')
        .map(|p| p.parse().unwrap_or(0))
        .collect()
}

/// Чи `candidate` новіша за `current`.
pub fn is_newer(candidate: &str, current: &str) -> bool {
    let (mut a, mut b) = (parse_version(candidate), parse_version(current));
    let n = a.len().max(b.len());
    a.resize(n, 0);
    b.resize(n, 0);
    a > b
}

fn builder(timeout: u64) -> reqwest::blocking::ClientBuilder {
    reqwest::blocking::Client::builder()
        .user_agent(concat!("EFT-Helper/", env!("CARGO_PKG_VERSION")))
        .timeout(Duration::from_secs(timeout))
}

fn client(timeout: u64) -> Result<reqwest::blocking::Client, String> {
    builder(timeout).build().map_err(|e| e.to_string())
}

/// Тег з адреси `…/releases/tag/v1.2.3`, куди веде `/releases/latest`.
fn tag_from_location(location: &str) -> Option<&str> {
    let tag = location.split_once("/releases/tag/")?.1.split(['?', '#', '/']).next()?;
    (!tag.is_empty()).then_some(tag)
}

/// `Ok(None)` — оновлень немає.
///
/// Останню версію беремо зі сторінки релізів, а не з API: API дозволяє лише 60 запитів
/// на годину з однієї IP-адреси. До нього йдемо тільки по опис уже знайденої нової версії,
/// і якщо він недоступний, оновлення працює й без опису.
pub fn check() -> Result<Option<Update>, String> {
    let repo = repo().ok_or(crate::i18n::tr("у цій збірці не вказано репозиторій GitHub"))?;
    let offline = |e: reqwest::Error| tf!("немає зв'язку з GitHub: {}", e);
    let resp = builder(20)
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .map_err(|e| e.to_string())?
        .get(format!("https://github.com/{repo}/releases/latest"))
        .send()
        .map_err(offline)?;
    match resp.status().as_u16() {
        300..=399 => {}
        404 => return Ok(None), // репозиторій приватний
        403 | 429 => return Err(crate::i18n::tr("GitHub тимчасово обмежив запити — спробуйте пізніше").into()),
        s => return Err(tf!("GitHub відповів {}", s)),
    }
    let location = resp.headers().get("location").and_then(|l| l.to_str().ok()).unwrap_or("");
    // Без релізів GitHub веде просто на `/releases`.
    let Some(tag) = tag_from_location(location) else { return Ok(None) };
    if !is_newer(tag, CURRENT) {
        return Ok(None);
    }
    let client = client(20)?;
    // Реліз з'являється трохи раніше за файл: без файлу оновлення не пропонуємо.
    let url = format!("https://github.com/{repo}/releases/download/{tag}/{ASSET}");
    // Разовий збій мережі не має ставати помилкою, тому пробуємо двічі.
    let file = client.head(&url).send().or_else(|_| client.head(&url).send()).map_err(offline)?;
    if !file.status().is_success() {
        return Err(tf!("у релізі {} немає файлу {}", tag, ASSET));
    }
    let size = file.headers().get("content-length").and_then(|l| l.to_str().ok()?.parse().ok()).unwrap_or(0);
    let notes = client
        .get(format!("https://api.github.com/repos/{repo}/releases/tags/{tag}"))
        .header("Accept", "application/vnd.github+json")
        .send()
        .and_then(|r| r.error_for_status())
        .and_then(|r| r.json::<Release>())
        .ok()
        .and_then(|r| r.body)
        .unwrap_or_default();
    Ok(Some(Update {
        version: tag.to_string(),
        notes: notes.trim().to_string(),
        page: format!("https://github.com/{repo}/releases/tag/{tag}"),
        url,
        size,
    }))
}

fn old_path(exe: &Path) -> PathBuf {
    exe.with_extension("old")
}

/// Прибрати файл, що лишився від попереднього оновлення.
pub fn cleanup() {
    if let Ok(exe) = std::env::current_exe() {
        let _ = fs::remove_file(old_path(&exe));
        let _ = fs::remove_file(exe.with_extension("new"));
    }
}

/// Завантажити й поставити нову версію. Повертає шлях до .exe для перезапуску.
pub fn install(u: &Update, done: &AtomicU64) -> Result<PathBuf, String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let new = exe.with_extension("new");

    let mut resp = client(600)?
        .get(&u.url)
        .send()
        .and_then(|r| r.error_for_status())
        .map_err(|e| tf!("не вдалося завантажити: {}", e))?;
    let mut write = || -> Result<u64, String> {
        let mut file = fs::File::create(&new).map_err(|e| tf!("не вдалося створити файл: {}", e))?;
        let mut buf = vec![0u8; 64 * 1024];
        let mut total = 0u64;
        let mut head = [0u8; 2];
        loop {
            let n = resp.read(&mut buf).map_err(|e| tf!("завантаження перервалося: {}", e))?;
            if n == 0 {
                break;
            }
            if total == 0 && n >= 2 {
                head = [buf[0], buf[1]];
            }
            file.write_all(&buf[..n]).map_err(|e| e.to_string())?;
            total += n as u64;
            done.store(total, Ordering::Relaxed);
        }
        file.sync_all().map_err(|e| e.to_string())?;
        if &head != b"MZ" {
            return Err(crate::i18n::tr("завантажений файл не схожий на програму Windows").into());
        }
        Ok(total)
    };
    let total = write().inspect_err(|_| {
        let _ = fs::remove_file(&new);
    })?;
    if u.size > 0 && total != u.size {
        let _ = fs::remove_file(&new);
        return Err(tf!("файл завантажився не повністю ({} з {} байт)", total, u.size));
    }

    let old = old_path(&exe);
    let _ = fs::remove_file(&old);
    fs::rename(&exe, &old).map_err(|e| tf!("не вдалося замінити програму: {}", e))?;
    if let Err(e) = fs::rename(&new, &exe) {
        let _ = fs::rename(&old, &exe); // повернути як було
        return Err(tf!("не вдалося замінити програму: {}", e));
    }
    Ok(exe)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tag_is_read_from_the_redirect() {
        assert_eq!(tag_from_location("https://github.com/a/b/releases/tag/v0.4.17"), Some("v0.4.17"));
        assert_eq!(tag_from_location("https://github.com/a/b/releases"), None, "релізів ще немає");
    }

    #[test]
    fn versions() {
        assert_eq!(parse_version("v1.2.3"), vec![1, 2, 3]);
        assert_eq!(parse_version("0.10.0-beta"), vec![0, 10, 0]);
        assert!(is_newer("v0.2.0", "0.1.0"));
        assert!(is_newer("v0.10.0", "0.9.9"));
        assert!(is_newer("1.0", "0.9.9"));
        assert!(!is_newer("v0.1.0", "0.1.0"));
        assert!(!is_newer("0.1", "0.1.0"));
        assert!(!is_newer("v0.0.9", "0.1.0"));
    }
}
