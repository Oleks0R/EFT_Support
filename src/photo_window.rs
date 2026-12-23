//! Вікно «Фото» (`eft_helper --photos`): сторінка вікі у WebView2 і рядок із підписом та кнопками.
//! Запити (`photos::Request`, по одному JSON у рядку) надходять через stdin від програми.

use std::io::BufRead;

use serde::{Deserialize, Serialize};
use tao::dpi::{LogicalPosition, LogicalSize};
use tao::event::{Event, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoopBuilder};
use tao::window::{Icon, Window, WindowBuilder};
use wry::{NewWindowResponse, Rect, WebContext, WebView, WebViewBuilder};

use crate::photos::Request;
use crate::store;

const FILE: &str = "photo_window.json";
const BAR: f64 = 46.0;

enum Msg {
    Show(Request),
    Bar(String),
    Quit,
}

#[derive(Serialize, Deserialize)]
struct Place {
    size: [f64; 2],
    pos: [f64; 2],
}

/// Рядок керування. Підписи вставляються як текст, а не як HTML.
const BAR_HTML: &str = r#"<!DOCTYPE html><html><head><meta charset="utf-8"><style>
*{box-sizing:border-box}
body{margin:0;height:100vh;background:#121514;color:#d8d6c8;font:14px "Segoe UI",sans-serif;display:flex;align-items:center;gap:8px;padding:0 10px;overflow:hidden;user-select:none}
button{background:#1c201e;color:#d8d6c8;border:1px solid #3c413a;border-radius:3px;height:30px;padding:0 12px;font:inherit;white-space:nowrap;cursor:pointer}
button:hover{background:#2a2f2b}
button:disabled{opacity:.35;cursor:default}
#n{color:#d9bf62;white-space:nowrap}
#c{flex:1;min-width:0;overflow:hidden;text-overflow:ellipsis;white-space:nowrap}
#g{color:#96968a}
</style></head><body>
<button id="p">&#9664;</button><span id="n"></span><button id="x">&#9654;</button>
<div id="c"><span id="t"></span> <span id="g"></span></div>
<button id="a"></button><button id="b"></button>
<script>
const e=i=>document.getElementById(i),s=m=>window.ipc.postMessage(m);
e('p').onclick=()=>s('prev');e('x').onclick=()=>s('next');e('a').onclick=()=>s('page');e('b').onclick=()=>s('browser');
function show(d){e('n').textContent=d.n;e('t').textContent=d.caption;e('g').textContent=d.group;e('c').title=d.caption;
e('a').textContent=d.page;e('b').textContent=d.browser;e('p').disabled=e('x').disabled=d.single}
s('ready');
</script></body></html>"#;

fn is_web(url: &str) -> bool {
    url.starts_with("https://") || url.starts_with("http://")
}

fn bounds(win: &Window) -> (Rect, Rect) {
    let s: LogicalSize<f64> = win.inner_size().to_logical(win.scale_factor());
    let rect = |y: f64, h: f64| Rect {
        position: LogicalPosition::new(0.0, y).into(),
        size: LogicalSize::new(s.width, h.max(1.0)).into(),
    };
    (rect(0.0, BAR), rect(BAR, s.height - BAR))
}

fn save_place(win: &Window) {
    if win.is_minimized() || win.is_maximized() {
        return;
    }
    let k = win.scale_factor();
    let s: LogicalSize<f64> = win.inner_size().to_logical(k);
    if let Ok(p) = win.outer_position() {
        let p: LogicalPosition<f64> = p.to_logical(k);
        store::save_json(FILE, &Place { size: [s.width, s.height], pos: [p.x, p.y] });
    }
}

struct State {
    req: Request,
    /// Показано всю сторінку, а не окреме фото.
    whole: bool,
}

impl State {
    fn url(&self) -> &str {
        match self.req.items.get(self.req.index) {
            Some(i) if !self.whole => &i.url,
            _ => &self.req.page,
        }
    }

    fn bar(&self, bar: &WebView) {
        let n = self.req.items.len();
        let item = self.req.items.get(self.req.index);
        let d = serde_json::json!({
            "n": format!("{} / {n}", self.req.index + 1),
            "caption": item.map_or("", |i| &i.caption),
            "group": item.map_or("", |i| &i.group),
            "page": self.req.all_page,
            "browser": self.req.in_browser,
            "single": n < 2,
        });
        let _ = bar.evaluate_script(&format!("show({d})"));
    }
}

pub fn run() {
    // Перший запит уже чекає в stdin; без нього показувати нічого.
    let mut first = String::new();
    if std::io::stdin().read_line(&mut first).is_err() {
        return;
    }
    let Ok(req) = serde_json::from_str::<Request>(&first) else { return };
    let state = State { req, whole: false };
    let fallback = state.url().to_string();
    if let Err(e) = window(state) {
        // Немає WebView2 — покажемо у звичайному браузері.
        eprintln!("webview: {e}");
        if is_web(&fallback) {
            let _ = open::that(fallback);
        }
    }
}

fn window(mut state: State) -> Result<(), Box<dyn std::error::Error>> {
    let el = EventLoopBuilder::<Msg>::with_user_event().build();
    let place: Option<Place> = store::load_json(FILE);
    let size = place.as_ref().map_or([1100.0, 780.0], |p| p.size);
    let mut wb = WindowBuilder::new()
        .with_title(&state.req.title)
        .with_inner_size(LogicalSize::new(size[0], size[1]))
        .with_min_inner_size(LogicalSize::new(560.0, 400.0));
    if let Ok(icon) = Icon::from_rgba(crate::icon_art::icon_rgba(64), 64, 64) {
        wb = wb.with_window_icon(Some(icon));
    }
    if let Some(p) = place.filter(|p| crate::app::session::on_screen([p.pos[0] as f32, p.pos[1] as f32])) {
        wb = wb.with_position(LogicalPosition::new(p.pos[0], p.pos[1]));
    }
    let win = wb.build(&el)?;
    let mut web = WebContext::new(Some(store::data_dir().join("webview")));
    let (top, body) = bounds(&win);
    let proxy = el.create_proxy();
    let bar = WebViewBuilder::new_with_web_context(&mut web)
        .with_bounds(top)
        .with_background_color((18, 21, 20, 255))
        .with_html(BAR_HTML)
        .with_ipc_handler(move |r| {
            let _ = proxy.send_event(Msg::Bar(r.body().clone()));
        })
        .build_as_child(&win)?;
    // Сторінка сайту не має доступу до програми; нові вікна відкриває звичайний браузер.
    let view = WebViewBuilder::new_with_web_context(&mut web)
        .with_bounds(body)
        .with_background_color((18, 21, 20, 255))
        .with_url(state.url())
        .with_navigation_handler(|url| is_web(&url) || url.starts_with("about:"))
        .with_new_window_req_handler(|url, _| {
            if is_web(&url) {
                let _ = open::that(url);
            }
            NewWindowResponse::Deny
        })
        .build_as_child(&win)?;

    let proxy = el.create_proxy();
    std::thread::spawn(move || {
        for line in std::io::stdin().lock().lines().map_while(Result::ok) {
            if let Ok(r) = serde_json::from_str(&line) {
                let _ = proxy.send_event(Msg::Show(r));
            }
        }
        let _ = proxy.send_event(Msg::Quit);
    });

    el.run(move |event, _, flow| {
        *flow = ControlFlow::Wait;
        let _keep = &web;
        match event {
            Event::WindowEvent { event: WindowEvent::CloseRequested, .. } | Event::UserEvent(Msg::Quit) => {
                save_place(&win);
                *flow = ControlFlow::Exit;
            }
            Event::WindowEvent { event: WindowEvent::Resized(_) | WindowEvent::ScaleFactorChanged { .. }, .. } => {
                let (top, body) = bounds(&win);
                let _ = bar.set_bounds(top);
                let _ = view.set_bounds(body);
            }
            Event::UserEvent(Msg::Show(r)) => {
                state = State { req: r, whole: false };
                win.set_title(&state.req.title);
                win.set_minimized(false);
                win.set_focus();
                let _ = view.load_url(state.url());
                state.bar(&bar);
            }
            Event::UserEvent(Msg::Bar(cmd)) => {
                let n = state.req.items.len().max(1);
                match cmd.as_str() {
                    "prev" | "next" => {
                        let step = if cmd == "next" { 1 } else { n - 1 };
                        state.req.index = (state.req.index + step) % n;
                        state.whole = false;
                        let _ = view.load_url(state.url());
                    }
                    "page" => {
                        state.whole = true;
                        let _ = view.load_url(state.url());
                    }
                    "browser" => {
                        let _ = open::that(state.url());
                    }
                    _ => {}
                }
                state.bar(&bar);
            }
            _ => {}
        }
    })
}
