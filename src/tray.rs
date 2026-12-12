//! Значок у треї, згортання вікна в трей, автозапуск разом з Windows і сповіщення Windows.
//!
//! Вікно ховаємо й показуємо напряму через Win32 (ShowWindow): поки вікно сховане,
//! egui не малює кадрів, тож події трею обробляємо в їхньому власному обробнику.

use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};

use eframe::egui;

/// HWND головного вікна.
static HWND: AtomicIsize = AtomicIsize::new(0);
/// Користувач обрав «Вийти» в треї — закриття більше не перехоплюємо.
pub static QUIT: AtomicBool = AtomicBool::new(false);
/// Вікно зараз сховане в трей.
pub static HIDDEN: AtomicBool = AtomicBool::new(false);

const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const RUN_VALUE: &str = "EFT Helper";

/// Значок програми: золотий квадрат із темною мішенню (RGBA, `size`×`size`).
pub fn icon_rgba(size: u32) -> Vec<u8> {
    let s = size as f32;
    let mut out = Vec::with_capacity((size * size * 4) as usize);
    let gold = [226u8, 190, 102];
    let dark = [14u8, 16, 18];
    let r_corner = s * 0.22;
    for y in 0..size {
        for x in 0..size {
            let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5);
            // Заокруглені кути.
            let cx = fx.clamp(r_corner, s - r_corner);
            let cy = fy.clamp(r_corner, s - r_corner);
            let corner = ((fx - cx).powi(2) + (fy - cy).powi(2)).sqrt();
            let alpha = (r_corner + 0.5 - corner).clamp(0.0, 1.0);
            // Мішень: два кільця й центр.
            let d = ((fx - s / 2.0).powi(2) + (fy - s / 2.0).powi(2)).sqrt() / (s / 2.0);
            let ring = (0.52..0.68).contains(&d) || (0.22..0.36).contains(&d) || d < 0.1;
            let c = if ring { dark } else { gold };
            out.extend_from_slice(&[c[0], c[1], c[2], (alpha * 255.0) as u8]);
        }
    }
    out
}

pub fn window_icon() -> egui::IconData {
    egui::IconData { rgba: icon_rgba(64), width: 64, height: 64 }
}

#[cfg(windows)]
mod win {
    use super::*;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        IsIconic, SW_HIDE, SW_RESTORE, SW_SHOW, SetForegroundWindow, ShowWindow,
    };

    pub fn show() {
        let h = HWND.load(Ordering::Relaxed);
        if h == 0 {
            return;
        }
        let hwnd = h as windows_sys::Win32::Foundation::HWND;
        unsafe {
            ShowWindow(hwnd, SW_SHOW);
            if IsIconic(hwnd) != 0 {
                ShowWindow(hwnd, SW_RESTORE);
            }
            SetForegroundWindow(hwnd);
        }
        HIDDEN.store(false, Ordering::Relaxed);
    }

    pub fn hide() {
        let h = HWND.load(Ordering::Relaxed);
        if h == 0 {
            return;
        }
        unsafe {
            ShowWindow(h as windows_sys::Win32::Foundation::HWND, SW_HIDE);
        }
        HIDDEN.store(true, Ordering::Relaxed);
    }
}

/// Значок у треї; поки живе цей об'єкт, значок видно.
pub struct Tray {
    #[cfg(windows)]
    _icon: tray_icon::TrayIcon,
}

/// Запам'ятати вікно й показати значок у треї. `None`, якщо трей недоступний.
#[cfg(windows)]
pub fn init(cc: &eframe::CreationContext<'_>) -> Option<Tray> {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use tray_icon::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem};
    use tray_icon::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};

    let handle = cc.window_handle().ok()?;
    if let RawWindowHandle::Win32(h) = handle.as_raw() {
        HWND.store(h.hwnd.get(), Ordering::Relaxed);
    }

    let open = MenuItem::new(crate::i18n::tr("Відкрити EFT Помічник"), true, None);
    let quit = MenuItem::new(crate::i18n::tr("Вийти"), true, None);
    let menu = Menu::new();
    menu.append(&open).ok()?;
    menu.append(&PredefinedMenuItem::separator()).ok()?;
    menu.append(&quit).ok()?;
    let icon = tray_icon::Icon::from_rgba(icon_rgba(32), 32, 32).ok()?;
    let tray = TrayIconBuilder::new()
        .with_menu(Box::new(menu))
        .with_menu_on_left_click(false)
        .with_tooltip(crate::i18n::tr("EFT Помічник"))
        .with_icon(icon)
        .build()
        .ok()?;

    let ctx = cc.egui_ctx.clone();
    TrayIconEvent::set_event_handler(Some(move |e: TrayIconEvent| {
        let open = matches!(
            e,
            TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. }
                | TrayIconEvent::DoubleClick { .. }
        );
        if open {
            win::show();
            ctx.request_repaint();
        }
    }));
    let ctx = cc.egui_ctx.clone();
    let (open_id, quit_id) = (open.id().clone(), quit.id().clone());
    MenuEvent::set_event_handler(Some(std::sync::Arc::new(move |e: MenuEvent| {
        if e.id == open_id {
            win::show();
            ctx.request_repaint();
        } else if e.id == quit_id {
            QUIT.store(true, Ordering::Relaxed);
            // Кадри малюються лише для видимого вікна — показуємо, і воно одразу закриється.
            win::show();
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            ctx.request_repaint();
        }
    })));
    Some(Tray { _icon: tray })
}

#[cfg(not(windows))]
pub fn init(_cc: &eframe::CreationContext<'_>) -> Option<Tray> {
    None
}

/// Справді закрити програму (а не сховати в трей).
pub fn quit(ctx: &egui::Context) {
    QUIT.store(true, Ordering::Relaxed);
    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
}

pub fn hide() {
    #[cfg(windows)]
    win::hide();
}

/// Шлях запуску для автозапуску: `"…\EFT Helper.exe" --tray`.
fn run_command() -> Option<String> {
    let exe = std::env::current_exe().ok()?;
    Some(format!("\"{}\" --tray", exe.display()))
}

/// Чи увімкнено автозапуск саме цієї копії програми.
pub fn autostart_enabled() -> bool {
    #[cfg(windows)]
    {
        use winreg::{RegKey, enums::HKEY_CURRENT_USER};
        let v: Option<String> = RegKey::predef(HKEY_CURRENT_USER)
            .open_subkey(RUN_KEY)
            .and_then(|k| k.get_value(RUN_VALUE))
            .ok();
        return v.is_some_and(|v| Some(v) == run_command());
    }
    #[allow(unreachable_code)]
    false
}

pub fn set_autostart(on: bool) -> Result<(), String> {
    #[cfg(windows)]
    {
        use winreg::{RegKey, enums::{HKEY_CURRENT_USER, KEY_SET_VALUE}};
        let key = RegKey::predef(HKEY_CURRENT_USER)
            .open_subkey_with_flags(RUN_KEY, KEY_SET_VALUE)
            .map_err(|e| e.to_string())?;
        return if on {
            let cmd = run_command().ok_or("exe")?;
            key.set_value(RUN_VALUE, &cmd).map_err(|e| e.to_string())
        } else {
            match key.delete_value(RUN_VALUE) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.to_string()),
                _ => Ok(()),
            }
        };
    }
    #[allow(unreachable_code)]
    {
        let _ = on;
        Err("unsupported".into())
    }
}

/// Сповіщення Windows (у центрі сповіщень).
pub fn notify(title: &str, text: &str) -> Result<(), String> {
    #[cfg(windows)]
    {
        use tauri_winrt_notification::Toast;
        return Toast::new(Toast::POWERSHELL_APP_ID)
            .title(title)
            .text1(text)
            .show()
            .map_err(|e| e.to_string());
    }
    #[allow(unreachable_code)]
    {
        let _ = (title, text);
        Err("unsupported".into())
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn icon_has_transparent_corners() {
        let px = super::icon_rgba(32);
        assert_eq!(px.len(), 32 * 32 * 4);
        assert_eq!(px[3], 0, "кут прозорий");
        let mid = ((16 * 32 + 2) * 4) as usize;
        assert_eq!(&px[mid..mid + 4], &[226, 190, 102, 255], "край — золотий");
    }
}
