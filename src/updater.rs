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

#[derive(Deserialize)]
struct Release {
    tag_name: String,
    #[serde(default)]
    body: Option<String>,
    #[serde(default)]
    html_url: String,
    #[serde(default)]
    assets: Vec<Asset>,
}

#[derive(Deserialize)]
struct Asset {
    name: String,
    browser_download_url: String,
    #[serde(default)]
    size: u64,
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

fn client(timeout: u64) -> Result<reqwest::blocking::Client, String> {
    reqwest::blocking::Client::builder()
        .user_agent(concat!("EFT-Helper/", env!("CARGO_PKG_VERSION")))
        .timeout(Duration::from_secs(timeout))
        .build()
        .map_err(|e| e.to_string())
}

/// `Ok(None)` — оновлень немає.
pub fn check() -> Result<Option<Update>, String> {
    let repo = repo().ok_or(crate::i18n::tr("у цій збірці не вказано репозиторій GitHub"))?;
    let resp = client(20)?
        .get(format!("https://api.github.com/repos/{repo}/releases/latest"))
        .header("Accept", "application/vnd.github+json")
        .send()
        .map_err(|e| tf!("немає зв'язку з GitHub: {}", e))?;
    match resp.status().as_u16() {
        200 => {}
        404 => return Ok(None), // релізів ще немає (або репозиторій приватний)
        403 | 429 => return Err(crate::i18n::tr("GitHub тимчасово обмежив запити — спробуйте пізніше").into()),
        s => return Err(tf!("GitHub відповів {}", s)),
    }
    let rel: Release = resp.json().map_err(|e| tf!("незрозуміла відповідь GitHub: {}", e))?;
    if !is_newer(&rel.tag_name, CURRENT) {
        return Ok(None);
    }
    let asset = rel
        .assets
        .iter()
        .find(|a| a.name.eq_ignore_ascii_case(ASSET))
        .or_else(|| rel.assets.iter().find(|a| a.name.to_lowercase().ends_with(".exe")))
        .ok_or_else(|| tf!("у релізі {} немає файлу {}", rel.tag_name, ASSET))?;
    Ok(Some(Update {
        version: rel.tag_name.clone(),
        notes: rel.body.clone().unwrap_or_default().trim().to_string(),
        page: rel.html_url.clone(),
        url: asset.browser_download_url.clone(),
        size: asset.size,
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
