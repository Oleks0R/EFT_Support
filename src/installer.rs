//! Перший запуск: програма сама себе встановлює.
//!
//! Якщо поряд з exe немає папки даних `eft_data`, це щойно завантажений файл:
//! показуємо вікно установника — вибір папки, ярлики, копіювання й перезапуск
//! уже встановленої копії. Хто запускав програму раніше, має `eft_data` поряд
//! з exe, тож у них нічого не змінюється.

use std::path::{Path, PathBuf};

use eframe::egui::{self, RichText};

use crate::app::theme;
use crate::i18n::{self, Lang, tr};

/// Назва папки програми всередині вибраної теки.
pub const APP_FOLDER: &str = "EFT Helper";
/// Назва exe у встановленій копії.
pub const EXE_NAME: &str = "EFT Helper.exe";
const DATA_DIR: &str = "eft_data";

fn exe_dir() -> Option<PathBuf> {
    std::env::current_exe().ok()?.parent().map(Path::to_path_buf)
}

/// Чи програму вже встановлено (або вже запускали з цієї папки).
pub fn is_installed() -> bool {
    exe_dir().is_none_or(|d| d.join(DATA_DIR).exists())
}

/// Мова установника за регіональними налаштуваннями Windows.
pub fn system_lang() -> Lang {
    #[cfg(windows)]
    {
        use winreg::{RegKey, enums::HKEY_CURRENT_USER};
        let name: String = RegKey::predef(HKEY_CURRENT_USER)
            .open_subkey(r"Control Panel\International")
            .and_then(|k| k.get_value("LocaleName"))
            .unwrap_or_default();
        match name.get(..2) {
            Some("uk") => Lang::Uk,
            Some("ru") => Lang::Ru,
            _ => Lang::En,
        }
    }
    #[cfg(not(windows))]
    Lang::En
}

/// Тека за замовчуванням: %LOCALAPPDATA%\Programs — туди можна писати без прав адміністратора,
/// тож і оновлення працюватимуть.
pub fn default_base() -> PathBuf {
    std::env::var_os("LOCALAPPDATA")
        .map(|p| PathBuf::from(p).join("Programs"))
        .or_else(|| std::env::var_os("USERPROFILE").map(PathBuf::from))
        .unwrap_or_else(|| PathBuf::from("C:\\"))
}

/// Куди саме ляже програма: `<тека>\EFT Helper` (якщо тека вже так зветься — у неї ж).
pub fn target_dir(base: &Path) -> PathBuf {
    if base.file_name().is_some_and(|n| n.eq_ignore_ascii_case(APP_FOLDER)) {
        base.to_path_buf()
    } else {
        base.join(APP_FOLDER)
    }
}

#[derive(Clone, Copy)]
pub struct Shortcuts {
    pub desktop: bool,
    pub start_menu: bool,
}

/// Встановити: створити папку, скопіювати exe, створити папку даних і ярлики.
/// Повертає шлях до встановленого exe.
pub fn install(base: &Path, shortcuts: Shortcuts) -> Result<PathBuf, String> {
    let dir = target_dir(base);
    std::fs::create_dir_all(&dir).map_err(|e| access_error(&dir, e))?;
    // Перевірка запису: у Program Files без прав адміністратора не вийде, а оновлення
    // потім теж не змогли б замінити файл.
    let probe = dir.join(".write_test");
    std::fs::write(&probe, b"ok").map_err(|e| access_error(&dir, e))?;
    let _ = std::fs::remove_file(&probe);

    let src = std::env::current_exe().map_err(|e| e.to_string())?;
    let dst = dir.join(EXE_NAME);
    let same = std::fs::canonicalize(&src).ok() == std::fs::canonicalize(&dst).ok();
    if !same {
        std::fs::copy(&src, &dst).map_err(|e| tf!("не вдалося скопіювати програму: {}", e))?;
    }
    let data = dir.join(DATA_DIR);
    std::fs::create_dir_all(&data).map_err(|e| access_error(&dir, e))?;
    // Мова, вибрана в установнику, — і для встановленої програми.
    let progress = data.join("progress.json");
    if !progress.exists() {
        let lang = i18n::current();
        let p = crate::store::Progress {
            ui_lang: lang.code().into(),
            lang: if lang == Lang::Ru { "ru" } else { "en" }.into(),
            ..Default::default()
        };
        if let Ok(s) = serde_json::to_string_pretty(&p) {
            let _ = std::fs::write(&progress, s);
        }
    }

    if shortcuts.desktop || shortcuts.start_menu {
        create_shortcuts(&dst, shortcuts)?;
    }
    Ok(dst)
}

/// Запускати з поточної папки без встановлення.
pub fn make_portable() -> Result<(), String> {
    let dir = exe_dir().ok_or("exe")?;
    std::fs::create_dir_all(dir.join(DATA_DIR)).map_err(|e| access_error(&dir, e))
}

fn access_error(dir: &Path, e: std::io::Error) -> String {
    if e.kind() == std::io::ErrorKind::PermissionDenied {
        tf!(
            "Немає доступу до папки {}. Оберіть іншу, наприклад у своїй папці користувача.",
            dir.display()
        )
    } else {
        tf!("Не вдалося створити папку {}: {}", dir.display(), e)
    }
}

/// Системна тека користувача з реєстру (`Desktop`, `Programs`): її можуть перенести,
/// наприклад, в OneDrive, тож шлях не вгадуємо.
#[cfg(windows)]
fn shell_folder(name: &str) -> Option<PathBuf> {
    use winreg::{RegKey, enums::HKEY_CURRENT_USER};
    let key = RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey(r"Software\Microsoft\Windows\CurrentVersion\Explorer\User Shell Folders")
        .ok()?;
    let raw: String = key.get_value(name).ok()?;
    Some(PathBuf::from(expand_env(&raw)))
}

/// Розгорнути `%ЗМІННА%` у шляху.
fn expand_env(s: &str) -> String {
    let mut out = String::new();
    let mut rest = s;
    while let Some(a) = rest.find('%') {
        out.push_str(&rest[..a]);
        let after = &rest[a + 1..];
        match after.find('%') {
            Some(b) => {
                let name = &after[..b];
                match std::env::var(name) {
                    Ok(v) => out.push_str(&v),
                    Err(_) => out.push_str(&rest[a..a + b + 2]),
                }
                rest = &after[b + 1..];
            }
            None => {
                out.push_str(&rest[a..]);
                rest = "";
            }
        }
    }
    out.push_str(rest);
    out
}

/// Ярлики на робочому столі й у меню «Пуск». Файл .lnk пишемо самі (Unicode),
/// бо WScript.Shell псує кириличні назви й шляхи.
#[cfg(windows)]
fn create_shortcuts(exe: &Path, s: Shortcuts) -> Result<(), String> {
    let mut folders = Vec::new();
    if s.desktop {
        folders.extend(shell_folder("Desktop"));
    }
    if s.start_menu {
        folders.extend(shell_folder("Programs"));
    }
    for dir in folders {
        write_shortcut(exe, &dir)?;
    }
    Ok(())
}

#[cfg(windows)]
fn write_shortcut(exe: &Path, dir: &Path) -> Result<(), String> {
    let err = |e: &dyn std::fmt::Display| tf!("не вдалося створити ярлики: {}", e);
    let mut link = mslnk::ShellLink::new(exe).map_err(|e| err(&e))?;
    link.set_icon_location(Some(exe.to_string_lossy().to_string()));
    link.set_name(Some(tr("EFT Помічник").to_string()));
    let lnk = dir.join(format!("{}.lnk", tr("EFT Помічник")));
    link.create_lnk(&lnk).map_err(|e| err(&e))
}
#[cfg(not(windows))]
fn create_shortcuts(_exe: &Path, _s: Shortcuts) -> Result<(), String> {
    Ok(())
}

/// Запустити копію програми й закрити установник.
fn launch(exe: &Path) -> Result<(), String> {
    std::process::Command::new(exe)
        .current_dir(exe.parent().unwrap_or(Path::new(".")))
        .spawn()
        .map(|_| ())
        .map_err(|e| tf!("не вдалося запустити програму: {}", e))
}

// ---------------------------------------------------------------- вікно

pub struct Installer {
    base: String,
    shortcuts: Shortcuts,
    error: Option<String>,
}

impl Installer {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        theme::apply(&cc.egui_ctx);
        Self {
            base: default_base().to_string_lossy().to_string(),
            shortcuts: Shortcuts { desktop: true, start_menu: true },
            error: None,
        }
    }
}

impl eframe::App for Installer {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(theme::BG).inner_margin(egui::Margin::same(24)))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(theme::title(theme::with_icon(theme::I_DOWNLOAD, tr("Встановлення"))));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let mut lang = i18n::current();
                        let opts: Vec<(Lang, &str)> = Lang::ALL.iter().map(|l| (*l, l.short())).collect();
                        if theme::segmented(ui, &mut lang, &opts) {
                            i18n::set(lang);
                            ui.ctx().send_viewport_cmd(egui::ViewportCommand::Title(tr("Встановлення EFT Помічника").into()));
                        }
                    });
                });
                ui.label(theme::muted(tf!("EFT Помічник v{}", env!("CARGO_PKG_VERSION"))));
                ui.add_space(14.0);

                theme::card(ui, |ui| {
                    ui.label(theme::subtitle(tr("Куди встановити")));
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        let browse_w = 100.0;
                        ui.add(
                            egui::TextEdit::singleline(&mut self.base)
                                .desired_width(ui.available_width() - browse_w - 8.0),
                        );
                        #[cfg(windows)]
                        if ui.add_sized([browse_w, 26.0], egui::Button::new(tr("Огляд…"))).clicked()
                            && let Some(p) = rfd::FileDialog::new()
                                .set_title(tr("Оберіть папку для встановлення"))
                                .set_directory(&self.base)
                                .pick_folder()
                        {
                            self.base = p.to_string_lossy().to_string();
                            self.error = None;
                        }
                    });
                    let target = target_dir(Path::new(self.base.trim()));
                    ui.add_space(2.0);
                    ui.label(theme::small(tf!("Програму буде встановлено в папку: {}", target.display())));
                    ui.add_space(10.0);
                    ui.checkbox(&mut self.shortcuts.desktop, tr("Ярлик на робочому столі"));
                    ui.checkbox(&mut self.shortcuts.start_menu, tr("Ярлик у меню «Пуск»"));
                });

                if let Some(e) = &self.error {
                    ui.add_space(8.0);
                    ui.label(RichText::new(theme::with_icon(theme::I_WARN, e)).color(theme::RED));
                }

                ui.with_layout(egui::Layout::bottom_up(egui::Align::Max), |ui| {
                    ui.horizontal(|ui| {
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.add(theme::primary(tr("Встановити")).min_size(egui::vec2(130.0, 32.0))).clicked() {
                                let base = PathBuf::from(self.base.trim());
                                if self.base.trim().is_empty() || !base.is_absolute() {
                                    self.error = Some(tf!("Вкажіть повний шлях до папки, наприклад {}.", r"D:\Games"));
                                } else {
                                    match install(&base, self.shortcuts).and_then(|exe| launch(&exe)) {
                                        Ok(()) => ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close),
                                        Err(e) => self.error = Some(e),
                                    }
                                }
                            }
                            if ui
                                .button(tr("Запускати без встановлення"))
                                .on_hover_text(tr("Програма працюватиме з цієї папки, а дані зберігатиме поруч із нею."))
                                .clicked()
                            {
                                match make_portable().and_then(|_| {
                                    launch(&std::env::current_exe().map_err(|e| e.to_string())?)
                                }) {
                                    Ok(()) => ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close),
                                    Err(e) => self.error = Some(e),
                                }
                            }
                        });
                    });
                });
            });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn target_folder() {
        assert_eq!(target_dir(Path::new(r"D:\Games")), PathBuf::from(r"D:\Games\EFT Helper"));
        assert_eq!(target_dir(Path::new(r"D:\Games\eft helper")), PathBuf::from(r"D:\Games\eft helper"));
        unsafe { std::env::set_var("EFT_TEST_HOME", r"C:\Users\Тест") };
        assert_eq!(expand_env(r"%EFT_TEST_HOME%\Desktop"), r"C:\Users\Тест\Desktop");
        assert_eq!(expand_env("%NOPE_EFT%\\x"), "%NOPE_EFT%\\x");
    }

    /// Справжній ярлик у теці з кириличною назвою (лишається для перевірки):
    /// `cargo test -- --ignored shortcut`.
    #[cfg(windows)]
    #[test]
    #[ignore]
    fn shortcut() {
        let dir = std::env::temp_dir().join("eft_helper_ярлик");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let exe = dir.join(EXE_NAME);
        std::fs::copy(std::env::current_exe().unwrap(), &exe).unwrap();
        write_shortcut(&exe, &dir).unwrap();
        let lnk = dir.join(format!("{}.lnk", tr("EFT Помічник")));
        assert!(lnk.exists(), "{}", lnk.display());
    }
}
