#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod api;
mod app;
mod store;
mod tracker;
mod gamelog;
mod images;
mod mapview;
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
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("EFT Помічник")
            .with_inner_size([1280.0, 820.0])
            .with_min_inner_size([900.0, 560.0]),
        ..Default::default()
    };
    eframe::run_native(
        "EFT Помічник",
        options,
        Box::new(|cc| Ok(Box::new(app::App::new(cc)))),
    )
}
