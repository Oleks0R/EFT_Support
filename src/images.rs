//! Завантаження картинок (іконки, тайли мап, SVG-мапи) у фоні з кешем на диску.

use std::collections::{HashMap, HashSet, VecDeque};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::Duration;

use eframe::egui::{self, ColorImage, TextureHandle, TextureOptions};

use crate::store;

const MAX_INFLIGHT: usize = 8;
/// Найбільша сторона растеризованої SVG-мапи.
const SVG_MAX_SIDE: f32 = 4096.0;

enum State {
    Pending,
    Ready(TextureHandle),
    Failed,
}

/// Що завантажувати: звичайну картинку або SVG з прихованими шарами.
#[derive(Clone)]
enum Job {
    Raster(String),
    Svg { url: String, hide: Vec<String> },
    /// Файл на диску, зменшений до max за більшою стороною.
    File { path: String, max: u32 },
}

impl Job {
    fn url(&self) -> &str {
        match self {
            Job::Raster(u) | Job::Svg { url: u, .. } | Job::File { path: u, .. } => u,
        }
    }
}

pub struct ImageCache {
    states: HashMap<String, State>,
    queue: VecDeque<(String, Job)>,
    inflight: usize,
    tx: Sender<(String, Option<ColorImage>)>,
    rx: Receiver<(String, Option<ColorImage>)>,
    missing: HashSet<String>,
}

impl Default for ImageCache {
    fn default() -> Self {
        let (tx, rx) = channel();
        Self {
            states: HashMap::new(),
            queue: VecDeque::new(),
            inflight: 0,
            tx,
            rx,
            missing: HashSet::new(),
        }
    }
}

fn cache_dir() -> PathBuf {
    let d = store::data_dir().join("img");
    let _ = std::fs::create_dir_all(&d);
    d
}

fn cache_path(url: &str) -> PathBuf {
    let mut h = DefaultHasher::new();
    url.hash(&mut h);
    let ext = url
        .rsplit('.')
        .next()
        .filter(|e| e.len() <= 4 && e.chars().all(|c| c.is_ascii_alphanumeric()))
        .unwrap_or("bin");
    cache_dir().join(format!("{:016x}.{ext}", h.finish()))
}

/// Байти з диску або з мережі (з подальшим збереженням).
fn fetch_bytes(url: &str) -> Option<Vec<u8>> {
    let path = cache_path(url);
    let miss_marker = path.with_extension("404");
    if let Ok(b) = std::fs::read(&path) {
        return Some(b);
    }
    if miss_marker.exists() {
        return None;
    }
    let client = reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(30))
        .user_agent(concat!("eft-helper/", env!("CARGO_PKG_VERSION")))
        .build()
        .ok()?;
    let resp = client.get(url).send().ok()?;
    if resp.status() == reqwest::StatusCode::NOT_FOUND {
        let _ = std::fs::write(&miss_marker, b"");
        return None;
    }
    if !resp.status().is_success() {
        return None;
    }
    let bytes = resp.bytes().ok()?.to_vec();
    let _ = std::fs::write(&path, &bytes);
    Some(bytes)
}

fn decode_raster(bytes: &[u8], max: Option<u32>) -> Option<ColorImage> {
    let img = image::load_from_memory(bytes).ok()?;
    let img = match max {
        Some(m) if img.width().max(img.height()) > m => img.thumbnail(m, m),
        _ => img,
    };
    let img = img.to_rgba8();
    let size = [img.width() as usize, img.height() as usize];
    Some(ColorImage::from_rgba_unmultiplied(size, img.as_raw()))
}

/// Ховає групи-шари SVG (`<g id="Second_Floor">` → `display="none"`).
fn hide_layers(svg: &str, hide: &[String]) -> String {
    let mut out = svg.to_string();
    for id in hide {
        out = out.replace(&format!("id=\"{id}\""), &format!("id=\"{id}\" display=\"none\""));
    }
    out
}

fn render_svg(bytes: &[u8], hide: &[String]) -> Option<ColorImage> {
    use resvg::{tiny_skia, usvg};
    let text = String::from_utf8_lossy(bytes);
    let text = hide_layers(&text, hide);
    // Системні шрифти для підписів на SVG-мапах (завантажуються один раз).
    static FONTS: std::sync::LazyLock<usvg::FontdbResolver> =
        std::sync::LazyLock::new(usvg::FontdbResolver::system);
    let opt = usvg::Options::default();
    let resolvers = usvg::Resolvers {
        font: &*FONTS,
        ..Default::default()
    };
    let tree = usvg::Tree::from_str(&text, &opt, &resolvers).ok()?;
    let size = tree.size();
    let scale = SVG_MAX_SIDE / size.width().max(size.height());
    let (w, h) = (
        (size.width() * scale).ceil() as u32,
        (size.height() * scale).ceil() as u32,
    );
    let mut pixmap = tiny_skia::Pixmap::new(w, h)?;
    resvg::render(
        &tree,
        tiny_skia::Transform::from_scale(scale, scale),
        &mut pixmap.as_mut(),
    );
    Some(ColorImage::from_rgba_premultiplied(
        [w as usize, h as usize],
        pixmap.data(),
    ))
}

impl ImageCache {
    /// Текстура за URL; якщо ще не готова — ставить у чергу й повертає `None`.
    pub fn get(&mut self, url: &str) -> Option<TextureHandle> {
        self.request(url.to_string(), Job::Raster(url.to_string()))
    }

    /// SVG-мапа з прихованими шарами `hide`.
    pub fn get_svg(&mut self, url: &str, hide: &[String]) -> Option<TextureHandle> {
        let key = format!("{url}#{}", hide.join(","));
        self.request(
            key,
            Job::Svg {
                url: url.to_string(),
                hide: hide.to_vec(),
            },
        )
    }

    /// Картинка з диска, зменшена до `max`.
    pub fn get_file(&mut self, path: &std::path::Path, max: u32) -> Option<TextureHandle> {
        let path = path.display().to_string();
        self.request(format!("{path}#{max}"), Job::File { path, max })
    }

    /// Забути картинку з диска: файл змінився.
    pub fn forget_file(&mut self, path: &std::path::Path) {
        let prefix = format!("{}#", path.display());
        self.states.retain(|k, _| !k.starts_with(&prefix));
    }

    /// Лише перевірити, чи текстура вже є (без завантаження).
    pub fn peek(&self, url: &str) -> Option<TextureHandle> {
        match self.states.get(url) {
            Some(State::Ready(t)) => Some(t.clone()),
            _ => None,
        }
    }

    fn request(&mut self, key: String, job: Job) -> Option<TextureHandle> {
        match self.states.get(&key) {
            Some(State::Ready(t)) => Some(t.clone()),
            Some(_) => None,
            None => {
                if self.missing.contains(job.url()) {
                    return None;
                }
                self.states.insert(key.clone(), State::Pending);
                self.queue.push_back((key, job));
                None
            }
        }
    }

    /// Викликати щокадру: приймає готові картинки й запускає нові завантаження.
    pub fn pump(&mut self, ctx: &egui::Context) {
        while let Ok((key, img)) = self.rx.try_recv() {
            self.inflight = self.inflight.saturating_sub(1);
            let state = match img {
                Some(img) => State::Ready(ctx.load_texture(&key, img, TextureOptions::LINEAR)),
                None => State::Failed,
            };
            self.states.insert(key, state);
        }
        // Спершу найсвіжіші запити (те, що видно зараз).
        while self.inflight < MAX_INFLIGHT {
            let Some((key, job)) = self.queue.pop_back() else {
                break;
            };
            self.inflight += 1;
            let tx = self.tx.clone();
            let ctx = ctx.clone();
            std::thread::spawn(move || {
                let bytes = match &job {
                    Job::File { path, .. } => std::fs::read(path).ok(),
                    _ => fetch_bytes(job.url()),
                };
                let img = bytes.and_then(|b| match &job {
                    Job::Raster(_) => decode_raster(&b, None),
                    Job::File { max, .. } => decode_raster(&b, Some(*max)),
                    Job::Svg { hide, .. } => render_svg(&b, hide),
                });
                let _ = tx.send((key, img));
                ctx.request_repaint();
            });
        }
        if self.queue.len() > 300 {
            // Старі запити (вже не видно) — відкидаємо, щоб не качати зайве.
            let drop = self.queue.len() - 300;
            for (key, _) in self.queue.drain(..drop) {
                self.states.remove(&key);
            }
        }
    }
}
