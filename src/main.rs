#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

#[macro_use]
mod i18n;
mod api;
mod app;
mod changelog;
mod store;
mod story;
mod story_tr;
mod icon_art;
mod tracker;
mod gamelog;
mod images;
mod installer;
mod mapview;
#[cfg(windows)]
mod photo_window;
mod photos;
mod market;
mod tray;
mod quests;
mod raidlog;
mod snapshot;
mod updater;

use eframe::egui;

/// `eft_helper --check` — перевірити доступність API без вікна.
fn check() {
    use api::Kind;
    fn one<T: serde::de::DeserializeOwned>(kind: Kind) {
        match api::fetch::<Vec<T>>(kind, "en", "regular") {
            Ok(v) => println!("OK   {:<16} {} записів", kind.key(), v.len()),
            Err(e) => println!("FAIL {:<16} {e}", kind.key()),
        }
    }
    one::<api::Item>(Kind::Items);
    one::<api::Task>(Kind::Tasks);
    one::<api::Station>(Kind::Hideout);
    one::<api::MapInfo>(Kind::Maps);

    // Зразки вмісту (`--check ru pve`), щоб побачити, що назви й поля на місці.
    let args: Vec<String> = std::env::args().collect();
    if !args.iter().any(|a| a == "--samples") {
        return;
    }
    let lang = if args.iter().any(|a| a == "ru") { "ru" } else { "en" };
    let mode = if args.iter().any(|a| a == "pve") { "pve" } else { "regular" };
    if let Ok(items) = api::fetch::<Vec<api::Item>>(Kind::Items, lang, mode)
        && let Some(it) = items.iter().find(|i| i.short_name == "Salewa" || i.id == "544fb45d4bdc2dee738b4568")
    {
        println!(
            "\nпредмет: {} [{}] flea={:?} 48h={:?}% торговець={:?} купити={:?} слотів={} іконка={}",
            it.name,
            it.short_name,
            it.flea(),
            it.change_last48h_percent,
            it.best_trader().map(|p| (&p.vendor.name, p.price_rub)),
            it.buy_cost(),
            it.slots(),
            it.icon_link.is_some()
        );
    }
    if let Ok(tasks) = api::fetch::<Vec<api::Task>>(Kind::Tasks, lang, mode) {
        let with = |f: &dyn Fn(&api::Objective) -> bool| tasks.iter().find(|t| t.objectives.iter().any(f));
        for t in [
            with(&|o| o.r#type == "plantItem" && !o.zones.is_empty()),
            with(&|o| !o.required_keys.is_empty()),
            with(&|o| o.quest_item.is_some() && !o.possible_locations.is_empty()),
        ]
        .into_iter()
        .flatten()
        {
            println!(
                "\nквест: {} — {} (мапа {:?}), рівень {}, kappa={}, до нього: {:?}",
                t.name,
                t.trader.name,
                t.map.as_ref().map(|m| &m.name),
                t.min_player_level,
                t.kappa_required,
                t.task_requirements.iter().map(|r| &r.task.name).collect::<Vec<_>>()
            );
            for o in &t.objectives {
                println!(
                    "   [{}] {} | мапи {:?} | предмети {:?} x{} FIR={} | квест-предмет {:?} | ключі {:?} | точок на мапі {}",
                    o.r#type,
                    o.description,
                    o.maps.iter().map(|m| &m.name).collect::<Vec<_>>(),
                    o.items().map(|i| &i.name).take(3).collect::<Vec<_>>(),
                    o.count,
                    o.found_in_raid,
                    o.quest_item.as_ref().map(|i| &i.name),
                    o.key_options().map(|k| k.iter().map(|i| i.short_name.clone()).collect::<Vec<_>>()).collect::<Vec<_>>(),
                    o.maps.first().map_or(0, |m| o.points_on(&m.id).len())
                );
            }
            println!("   нагороди: {:?}", t.finish_rewards.items.iter().map(|r| (&r.item.name, r.count)).collect::<Vec<_>>());
        }
    }
    if let Ok(st) = api::fetch::<Vec<api::Station>>(Kind::Hideout, lang, mode)
        && let Some(s) = st.iter().find(|s| s.levels.len() > 1)
        && let Some(l) = s.levels.get(1)
    {
        println!(
            "\nсхованка: {} рів.{} ({} с) «{}»\n   предмети: {:?}\n   модулі: {:?}\n   торговці: {:?}\n   навички: {:?}",
            s.name,
            l.level,
            l.construction_time,
            l.description,
            l.item_requirements.iter().map(|r| (&r.item.name, r.count, r.found_in_raid())).collect::<Vec<_>>(),
            l.station_level_requirements.iter().map(|r| (&r.station.name, r.level)).collect::<Vec<_>>(),
            l.trader_requirements.iter().map(|r| (&r.trader.name, r.level)).collect::<Vec<_>>(),
            l.skill_requirements.iter().map(|r| (&r.name, r.level)).collect::<Vec<_>>()
        );
    }
    if let Ok(maps) = api::fetch::<Vec<api::MapInfo>>(Kind::Maps, lang, mode)
        && let Some(m) = maps.iter().find(|m| m.normalized_name == "customs")
    {
        println!(
            "\nмапа: {} ({}) {} хв, {} гравців\n   вороги: {:?}\n   боси: {:?}\n   виходи: {:?}\n   переходи: {:?}",
            m.name,
            m.name_id,
            m.raid_duration,
            m.players,
            m.enemies,
            m.bosses.iter().map(|b| (&b.boss.name, b.spawn_chance, b.spawn_locations.iter().map(|l| &l.name).collect::<Vec<_>>())).collect::<Vec<_>>(),
            m.extracts.iter().map(|e| (&e.name, &e.faction, e.position.is_some())).take(6).collect::<Vec<_>>(),
            m.transits.iter().map(|t| (&t.description, t.position.is_some())).collect::<Vec<_>>()
        );
    }
}

/// `eft_helper --render-map customs out.png` — склеїти тайли й позначити підписи (перевірка проєкції).
fn render_map(key: &str, out: &str) -> Result<(), String> {
    let metas = mapview::load_meta(false)?;
    let m = metas.iter().find(|m| m.key == key).ok_or("немає такої мапи")?;
    let tp = m.tile_path.as_ref().ok_or("у мапи немає тайлів")?;
    let z = m.min_zoom.unwrap_or(2) + 1;
    let ts = m.tile_size.unwrap_or(256.0);
    let units = ts / 2f64.powi(z);
    let r = m.image_rect().ok_or("немає меж")?;
    let (x0, y0) = ((r.min.x as f64 / units).floor() as i32, (r.min.y as f64 / units).floor() as i32);
    let (x1, y1) = ((r.max.x as f64 / units).floor() as i32, (r.max.y as f64 / units).floor() as i32);
    let (w, h) = (((x1 - x0 + 1) as f64 * ts) as u32, ((y1 - y0 + 1) as f64 * ts) as u32);
    let mut canvas = image::RgbaImage::new(w, h);
    let client = reqwest::blocking::Client::new();
    for ty in y0.max(0)..=y1 {
        for tx in x0.max(0)..=x1 {
            let url = tp.replace("{z}", &z.to_string()).replace("{x}", &tx.to_string()).replace("{y}", &ty.to_string());
            if let Ok(b) = client.get(&url).send().and_then(|r| r.bytes())
                && let Ok(img) = image::load_from_memory(&b)
            {
                image::imageops::overlay(&mut canvas, &img.to_rgba8(), ((tx - x0) as f64 * ts) as i64, ((ty - y0) as f64 * ts) as i64);
            }
        }
    }
    let to_px = |v: eframe::egui::Vec2| (((v.x as f64 / units) - x0 as f64) * ts, ((v.y as f64 / units) - y0 as f64) * ts);
    for l in &m.labels {
        if l.position.len() < 2 {
            continue;
        }
        let (px, py) = to_px(m.project(api::Pos { x: l.position[0], y: 0.0, z: l.position[1] }));
        println!("{:>6.0} {:>6.0}  {}", px, py, l.text);
        for dy in -5i64..=5 {
            for dx in -5i64..=5 {
                let (x, y) = (px as i64 + dx, py as i64 + dy);
                if x >= 0 && y >= 0 && (x as u32) < w && (y as u32) < h {
                    canvas.put_pixel(x as u32, y as u32, image::Rgba([255, 0, 0, 255]));
                }
            }
        }
    }
    canvas.save(out).map_err(|e| e.to_string())
}

fn main() -> eframe::Result<()> {
    let args: Vec<String> = std::env::args().collect();
    // Вікно «Фото» — окремий процес, його запускає сама програма.
    #[cfg(windows)]
    if args.iter().any(|a| a == "--photos") {
        photo_window::run();
        return Ok(());
    }
    if args.iter().any(|a| a == "--check") {
        check();
        return Ok(());
    }
    if args.iter().any(|a| a == "--check-update") {
        println!("версія: {}, репозиторій: {:?}", updater::CURRENT, updater::repo());
        match updater::check() {
            Ok(Some(u)) => println!("є оновлення {} ({} байт): {}", u.version, u.size, u.url),
            Ok(None) => println!("оновлень немає"),
            Err(e) => println!("помилка: {e}"),
        }
        return Ok(());
    }
    if args.iter().any(|a| a == "--self-update") {
        // Оновитися без вікна (якщо кнопка в програмі чомусь не працює).
        match updater::check() {
            Ok(Some(u)) => {
                println!("завантажую {}…", u.version);
                match updater::install(&u, &Default::default()) {
                    Ok(p) => println!("готово: {}", p.display()),
                    Err(e) => println!("помилка: {e}"),
                }
            }
            Ok(None) => println!("оновлень немає (v{})", updater::CURRENT),
            Err(e) => println!("помилка: {e}"),
        }
        return Ok(());
    }
    if args.iter().any(|a| a == "--scan-logs") {
        // Один прохід по логах гри: скільки подій квестів знайдено.
        let (tx, rx) = std::sync::mpsc::channel();
        let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        gamelog::spawn_watcher(String::new(), Default::default(), stop.clone(), move |u| {
            let _ = tx.send(u);
        });
        if let Ok(u) = rx.recv_timeout(std::time::Duration::from_secs(60)) {
            stop.store(true, std::sync::atomic::Ordering::Relaxed);
            println!("папка гри: {:?}", u.game_dir);
            println!("помилка: {:?}", u.error);
            println!("файлів прочитано: {}", u.offsets.len());
            println!("режим поточної сесії: {:?}, остання локація: {:?}", u.session_mode, u.location);
            let mut by: std::collections::BTreeMap<(String, String), usize> = Default::default();
            for e in &u.events {
                *by.entry((e.mode.clone(), format!("{:?}", e.kind))).or_default() += 1;
            }
            for ((m, k), n) in by {
                println!("  {m:<8} {k:<9} {n}");
            }
        }
        return Ok(());
    }
    if let Some(i) = args.iter().position(|a| a == "--render-map") {
        let key = args.get(i + 1).map(String::as_str).unwrap_or("customs");
        let out = args.get(i + 2).map(String::as_str).unwrap_or("map.png");
        if let Err(e) = render_map(key, out) {
            eprintln!("помилка: {e}");
        }
        return Ok(());
    }
    // `--install-to D:\Games [--no-shortcuts]` — встановити без вікна.
    if let Some(i) = args.iter().position(|a| a == "--install-to") {
        let base = std::path::PathBuf::from(args.get(i + 1).map(String::as_str).unwrap_or_default());
        let s = !args.iter().any(|a| a == "--no-shortcuts");
        match installer::install(&base, installer::Shortcuts { desktop: s, start_menu: s }) {
            Ok(p) => println!("встановлено: {}", p.display()),
            Err(e) => println!("помилка: {e}"),
        }
        return Ok(());
    }
    // Перший запуск щойно завантаженого exe — установник (до будь-якого звернення до папки даних).
    if args.iter().any(|a| a == "--installer") || !installer::is_installed() {
        i18n::set(installer::system_lang());
        let options = eframe::NativeOptions {
            viewport: egui::ViewportBuilder::default()
                .with_title(i18n::tr("Встановлення EFT Помічника"))
                .with_inner_size([640.0, 400.0])
                .with_resizable(false),
            ..Default::default()
        };
        return eframe::run_native(
            "EFT Помічник — встановлення",
            options,
            Box::new(|cc| Ok(Box::new(installer::Installer::new(cc)))),
        );
    }
    let progress: store::Progress = store::load_json("progress.json").unwrap_or_default();
    i18n::set(i18n::Lang::from_code(&progress.ui_lang));
    // `--window-size 900x560` — розмір вікна (для перевірки вигляду на малому вікні).
    let size = args
        .iter()
        .position(|a| a == "--window-size")
        .and_then(|i| args.get(i + 1))
        .and_then(|s| s.split_once('x'))
        .and_then(|(w, h)| Some([w.parse::<f32>().ok()?, h.parse::<f32>().ok()?]));
    let options = eframe::NativeOptions {
        viewport: app::session::restore_window(
            egui::ViewportBuilder::default()
                .with_title(i18n::tr("EFT Помічник"))
                .with_icon(std::sync::Arc::new(tray::window_icon()))
                .with_min_inner_size([900.0, 560.0]),
            size,
        ),
        ..Default::default()
    };
    eframe::run_native(
        "EFT Помічник",
        options,
        Box::new(|cc| Ok(Box::new(app::App::new(cc)))),
    )
}
