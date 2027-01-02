//! Розбір статті вікі: з HTML, який віддає MediaWiki, у прості блоки, що їх малює вкладка «Вікі».

use std::collections::HashMap;

#[derive(Debug, Clone, PartialEq)]
pub enum Link {
    /// Стаття: мова (`en`, `ru`), назва, розділ у ній.
    Page(String, String, String),
    /// Розділ цієї ж статті.
    Anchor(String),
    Url(String),
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Style {
    pub bold: bool,
    pub italic: bool,
    pub strike: bool,
    pub small: bool,
    pub color: Option<[u8; 3]>,
    pub link: Option<Link>,
}

#[derive(Debug, Clone)]
pub struct Img {
    /// Назва файлу на вікі.
    pub name: String,
    /// Звідки взяти картинку (див. `resolve`); порожньо — лише у браузері.
    pub src: String,
    pub w: f32,
    pub h: f32,
    pub link: Option<Link>,
}

#[derive(Debug, Clone)]
pub enum Inline {
    Text(String, Style),
    Img(Img),
    Break,
}

pub type Line = Vec<Inline>;

#[derive(Debug, Clone)]
pub struct Cell {
    pub row: usize,
    pub col: usize,
    pub rows: usize,
    pub cols: usize,
    pub head: bool,
    pub body: Vec<Block>,
}

#[derive(Debug, Clone, Default)]
pub struct Table {
    pub cells: Vec<Cell>,
    pub rows: usize,
    /// Найменша й бажана ширина кожного стовпця.
    pub cols: Vec<(f32, f32)>,
}

#[derive(Debug, Clone)]
pub enum InfoRow {
    Head(String),
    Pair(Line, Vec<Block>),
}

#[derive(Debug, Clone)]
pub enum Block {
    /// Рівень, текст, якір.
    Heading(u8, String, String),
    Para(Line),
    /// Пункт списку: глибина, позначка («•», «1.»), текст.
    Item(u8, String, Line),
    Table(Table),
    Gallery(Vec<(Img, Line)>),
    Tabs(Vec<(String, Vec<Block>)>),
    /// Згорнутий блок (навігація внизу статті).
    Fold(String, Vec<Block>),
    /// Картка статті: назва, картинка, рядки.
    Info(String, Option<Img>, Vec<InfoRow>),
}

// ---------------------------------------------------------------- HTML

#[derive(Debug)]
enum Node {
    Text(String),
    El(El),
}

#[derive(Debug, Default)]
struct El {
    tag: String,
    attrs: HashMap<String, String>,
    kids: Vec<Node>,
}

impl El {
    fn attr(&self, name: &str) -> &str {
        self.attrs.get(name).map_or("", String::as_str)
    }

    fn is(&self, class: &str) -> bool {
        self.attr("class").split_whitespace().any(|c| c == class)
    }

    fn els(&self) -> impl Iterator<Item = &El> {
        self.kids.iter().filter_map(|n| if let Node::El(e) = n { Some(e) } else { None })
    }

    /// Перший нащадок, що підходить.
    fn find(&self, ok: &dyn Fn(&El) -> bool) -> Option<&El> {
        self.els().find_map(|e| if ok(e) { Some(e) } else { e.find(ok) })
    }

    fn text(&self) -> String {
        fn add(nodes: &[Node], out: &mut String) {
            for n in nodes {
                match n {
                    Node::Text(t) => out.push_str(t),
                    Node::El(e) if e.tag == "br" => out.push(' '),
                    Node::El(e) => add(&e.kids, out),
                }
            }
        }
        let mut s = String::new();
        add(&self.kids, &mut s);
        s.split_whitespace().collect::<Vec<_>>().join(" ")
    }
}

fn entities(s: &str) -> String {
    if !s.contains('&') {
        return s.to_string();
    }
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        rest = &rest[i..];
        let end = rest.char_indices().take(12).find(|(_, c)| *c == ';').map(|x| x.0);
        let ch = end.and_then(|e| match &rest[1..e] {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            "nbsp" => Some('\u{a0}'),
            "ndash" => Some('–'),
            "mdash" => Some('—'),
            "times" => Some('×'),
            n => {
                let n = n.strip_prefix('#')?;
                let code = match n.strip_prefix(['x', 'X']) {
                    Some(h) => u32::from_str_radix(h, 16).ok()?,
                    None => n.parse().ok()?,
                };
                char::from_u32(code)
            }
        });
        match (ch, end) {
            (Some(c), Some(e)) => {
                out.push(c);
                rest = &rest[e + 1..];
            }
            _ => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

fn attributes(mut s: &str) -> HashMap<String, String> {
    let mut out = HashMap::new();
    loop {
        s = s.trim_start_matches(|c: char| c.is_whitespace() || c == '/');
        let n = s.find(|c: char| c == '=' || c.is_whitespace() || c == '/').unwrap_or(s.len());
        if n == 0 {
            // Зайвий символ: пропускаємо, щоб не застрягти.
            match s.chars().next() {
                Some(c) => s = &s[c.len_utf8()..],
                None => return out,
            }
            continue;
        }
        let name = s[..n].to_ascii_lowercase();
        s = s[n..].trim_start();
        let Some(v) = s.strip_prefix('=') else {
            out.insert(name, String::new());
            continue;
        };
        let v = v.trim_start();
        let (value, rest) = match v.chars().next() {
            Some(q @ ('"' | '\'')) => v[1..].split_once(q).unwrap_or((&v[1..], "")),
            _ => v.split_at(v.find(char::is_whitespace).unwrap_or(v.len())),
        };
        out.insert(name, entities(value));
        s = rest;
    }
}

/// Кінець тега `>` поза лапками.
fn tag_end(s: &str) -> Option<usize> {
    let mut quote = None;
    for (i, c) in s.char_indices() {
        match (quote, c) {
            (Some(q), c) if q == c => quote = None,
            (Some(_), _) => {}
            (None, '"' | '\'') => quote = Some(c),
            (None, '>') => return Some(i),
            _ => {}
        }
    }
    None
}

fn dom(html: &str) -> El {
    const VOID: [&str; 9] = ["br", "img", "hr", "input", "source", "wbr", "link", "meta", "col"];
    let mut stack = vec![El::default()];
    let mut rest = html;
    while !rest.is_empty() {
        let lt = rest.find('<').unwrap_or(rest.len());
        if lt > 0 {
            let text = entities(&rest[..lt]);
            if let Some(top) = stack.last_mut() {
                top.kids.push(Node::Text(text));
            }
            rest = &rest[lt..];
            continue;
        }
        if let Some(r) = rest.strip_prefix("<!--") {
            rest = r.find("-->").map_or("", |i| &r[i + 3..]);
            continue;
        }
        let Some(end) = tag_end(rest) else { break };
        let inner = &rest[1..end];
        rest = &rest[end + 1..];
        if let Some(name) = inner.strip_prefix('/') {
            let name = name.trim().to_ascii_lowercase();
            if let Some(at) = stack.iter().rposition(|e| e.tag == name).filter(|i| *i > 0) {
                while stack.len() > at {
                    let done = stack.pop().unwrap_or_default();
                    if let Some(top) = stack.last_mut() {
                        top.kids.push(Node::El(done));
                    }
                }
            }
            continue;
        }
        let n = inner.find(|c: char| c.is_whitespace() || c == '/').unwrap_or(inner.len());
        let el = El { tag: inner[..n].to_ascii_lowercase(), attrs: attributes(&inner[n..]), kids: Vec::new() };
        if matches!(el.tag.as_str(), "script" | "style") {
            let close = format!("</{}>", el.tag);
            rest = rest.find(&close).map_or("", |i| &rest[i + close.len()..]);
        } else if VOID.contains(&el.tag.as_str()) || inner.ends_with('/') {
            if let Some(top) = stack.last_mut() {
                top.kids.push(Node::El(el));
            }
        } else {
            stack.push(el);
        }
    }
    while stack.len() > 1 {
        let done = stack.pop().unwrap_or_default();
        if let Some(top) = stack.last_mut() {
            top.kids.push(Node::El(done));
        }
    }
    stack.pop().unwrap_or_default()
}

// ---------------------------------------------------------------- Посилання й картинки

pub const HOST: &str = "https://escapefromtarkov.fandom.com";

pub fn decode(s: &str) -> String {
    let b = s.as_bytes();
    let (mut out, mut i) = (Vec::with_capacity(b.len()), 0);
    while i < b.len() {
        let hex = (b[i] == b'%').then(|| s.get(i + 1..i + 3)).flatten().and_then(|h| u8::from_str_radix(h, 16).ok());
        out.push(hex.unwrap_or(b[i]));
        i += if hex.is_some() { 3 } else { 1 };
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Посилання статті; `None` — нікуди не веде (сторінку ще не створено).
pub fn link(href: &str) -> Option<Link> {
    if let Some(a) = href.strip_prefix('#') {
        return (!a.is_empty()).then(|| Link::Anchor(decode(a)));
    }
    let full = if href.starts_with("//") {
        format!("https:{href}")
    } else if href.starts_with('/') {
        format!("{HOST}{href}")
    } else {
        href.to_string()
    };
    if !full.starts_with("http") || full.contains("redlink=1") {
        return None;
    }
    let path = full.strip_prefix(HOST).unwrap_or_default();
    let page = match (path.strip_prefix("/wiki/"), path.strip_prefix("/ru/wiki/")) {
        (Some(p), _) => Some(("en", p)),
        (_, Some(p)) => Some(("ru", p)),
        _ => None,
    };
    if let Some((lang, p)) = page.filter(|(_, p)| !p.contains('?')) {
        let (title, anchor) = p.split_once('#').unwrap_or((p, ""));
        let title = decode(title).replace('_', " ");
        // Службові сторінки (категорії, файли, учасники) відкриває браузер.
        let space = title.split_once(':').is_some_and(|(s, rest)| !rest.starts_with(' ') && ["File", "Файл", "Category", "Категория", "Special", "Служебная", "User", "Участник", "Template", "Шаблон", "Talk", "Help"].contains(&s));
        if !space && !title.is_empty() {
            return Some(Link::Page(lang.into(), title, decode(anchor)));
        }
    }
    Some(Link::Url(full))
}

/// Самі файли вікі віддає лише браузеру, тож беремо тільки назву й розмір.
fn image(e: &El, link: Option<Link>) -> Option<Img> {
    let name = [e.attr("data-image-name"), e.attr("alt")].into_iter().find(|s| !s.is_empty())?;
    let num = |n: &str| e.attr(n).trim_end_matches("px").parse::<f32>().unwrap_or(0.0);
    Some(Img { name: name.into(), src: String::new(), w: num("width"), h: num("height"), link })
}

/// Заповнити `src` картинок, які є деінде (іконки предметів, портрети, збережені фото).
pub fn resolve(list: &mut [Block], find: &dyn Fn(&Img) -> Option<String>) {
    let img = |i: &mut Img| {
        i.src = find(i).unwrap_or_default();
        if i.w < 1.0 || i.h < 1.0 {
            (i.w, i.h) = (64.0, 64.0);
        }
    };
    let line = |l: &mut Line| {
        for i in l {
            if let Inline::Img(i) = i {
                img(i);
            }
        }
    };
    for b in list {
        match b {
            Block::Heading(..) => {}
            Block::Para(l) | Block::Item(_, _, l) => line(l),
            Block::Table(t) => {
                // Іконка в першому стовпці веде на файл, а на статтю — назва праворуч від неї.
                for n in 1..t.cells.len() {
                    let to = match t.cells[n].body.first() {
                        Some(Block::Para(l)) => match l.first() {
                            Some(Inline::Text(_, s)) => s.link.clone(),
                            _ => None,
                        },
                        _ => None,
                    };
                    if t.cells[n - 1].col == 0
                        && matches!(to, Some(Link::Page(..)))
                        && let [Block::Para(l)] = &mut t.cells[n - 1].body[..]
                        && let [Inline::Img(i)] = &mut l[..]
                        && i.link.is_none()
                    {
                        i.link = to;
                    }
                }
                t.cells.iter_mut().for_each(|c| resolve(&mut c.body, find));
                measure(t);
            }
            Block::Gallery(g) => g.iter_mut().for_each(|(i, l)| {
                img(i);
                line(l);
            }),
            Block::Tabs(t) => t.iter_mut().for_each(|t| resolve(&mut t.1, find)),
            Block::Fold(_, b) => resolve(b, find),
            Block::Info(_, i, rows) => {
                i.iter_mut().for_each(&img);
                for r in rows {
                    if let InfoRow::Pair(l, b) = r {
                        line(l);
                        resolve(b, find);
                    }
                }
            }
        }
    }
}

fn color(s: &str) -> Option<[u8; 3]> {
    let s = s.trim().trim_matches('"').to_ascii_lowercase();
    if let Some(h) = s.strip_prefix('#') {
        let h = if h.len() == 3 { h.chars().flat_map(|c| [c, c]).collect() } else { h.to_string() };
        let part = |i: usize| h.get(i..i + 2).and_then(|x| u8::from_str_radix(x, 16).ok());
        return Some([part(0)?, part(2)?, part(4)?]);
    }
    Some(match s.as_str() {
        "red" => [224, 80, 70],
        "green" => [110, 180, 80],
        "lime" | "limegreen" | "lightgreen" => [140, 220, 90],
        "yellow" | "gold" => [230, 205, 90],
        "orange" | "darkorange" => [232, 150, 60],
        "blue" | "lightblue" | "deepskyblue" => [110, 170, 230],
        "gray" | "grey" => [150, 150, 145],
        "purple" | "violet" => [185, 130, 225],
        _ => return None,
    })
}

// ---------------------------------------------------------------- Блоки

#[derive(Default)]
struct Out {
    blocks: Vec<Block>,
    line: Line,
}

fn tidy(mut line: Line) -> Line {
    let blank = |i: &Inline| matches!(i, Inline::Break) || matches!(i, Inline::Text(t, _) if t.trim().is_empty());
    while line.last().is_some_and(blank) {
        line.pop();
    }
    if let Some(Inline::Text(t, _)) = line.last_mut() {
        *t = t.trim_end().to_string();
    }
    let start = line.iter().position(|i| !blank(i)).unwrap_or(line.len());
    line.drain(..start);
    if let Some(Inline::Text(t, _)) = line.first_mut() {
        *t = t.trim_start().to_string();
    }
    line
}

impl Out {
    fn flush(&mut self) {
        let line = tidy(std::mem::take(&mut self.line));
        if !line.is_empty() {
            self.blocks.push(Block::Para(line));
        }
    }

    fn text(&mut self, raw: &str, st: &Style) {
        let mut t = String::with_capacity(raw.len());
        // Помилки розмітки на самій вікі: «[[Прапор]]».
        let raw = raw.replace("[[", "").replace("]]", "");
        let fresh = match self.line.last() {
            None | Some(Inline::Break) => true,
            Some(Inline::Text(p, _)) => p.ends_with(' '),
            Some(Inline::Img(_)) => false,
        };
        let mut space = fresh;
        for c in raw.chars() {
            if c.is_ascii_whitespace() {
                if !space {
                    t.push(' ');
                }
                space = true;
            } else {
                t.push(c);
                space = false;
            }
        }
        if t.is_empty() {
            return;
        }
        match self.line.last_mut() {
            Some(Inline::Text(p, s)) if s == st => p.push_str(&t),
            _ => self.line.push(Inline::Text(t, st.clone())),
        }
    }
}

fn blocks(nodes: &[Node], st: &Style, depth: u8) -> Vec<Block> {
    let mut out = Out::default();
    walk(nodes, st, depth, &mut out);
    out.flush();
    out.blocks
}

/// Лише рядок тексту (підписи, заголовки рядків картки).
fn line(nodes: &[Node], st: &Style) -> Line {
    let mut all = Line::new();
    for b in blocks(nodes, st, 0) {
        let l = match b {
            Block::Para(l) | Block::Item(_, _, l) => l,
            _ => continue,
        };
        if !all.is_empty() {
            all.push(Inline::Break);
        }
        all.extend(l);
    }
    all
}

fn walk(nodes: &[Node], st: &Style, depth: u8, out: &mut Out) {
    for n in nodes {
        match n {
            Node::Text(t) => out.text(t, st),
            Node::El(e) => element(e, st, depth, out),
        }
    }
}

fn element(e: &El, st: &Style, depth: u8, out: &mut Out) {
    if ["mw-empty-elt", "mw-editsection", "toc", "noprint", "mw-broken-media"].iter().any(|c| e.is(c)) {
        return;
    }
    let mut s = st.clone();
    if let Some(c) = e.attr("style").split(';').find_map(|p| p.trim().strip_prefix("color:")).and_then(color) {
        s.color = Some(c);
    }
    match e.tag.as_str() {
        "audio" | "video" | "svg" | "noscript" | "iframe" | "button" => {}
        "hr" => out.flush(),
        "br" => out.line.push(Inline::Break),
        "b" | "strong" | "big" => {
            s.bold = true;
            walk(&e.kids, &s, depth, out);
        }
        "i" | "em" => {
            s.italic = true;
            walk(&e.kids, &s, depth, out);
        }
        "s" | "del" | "strike" => {
            s.strike = true;
            walk(&e.kids, &s, depth, out);
        }
        "sup" | "sub" | "small" => {
            s.small = true;
            walk(&e.kids, &s, depth, out);
        }
        "font" => {
            s.color = color(e.attr("color")).or(s.color);
            walk(&e.kids, &s, depth, out);
        }
        "a" => {
            let href = e.attr("href");
            let picture = e.is("image") || e.is("mw-file-description") || href.contains("static.wikia");
            if let Some(img) = e.find(&|x| x.tag == "img") {
                let to = if picture { None } else { link(href) };
                out.line.extend(image(img, to).map(Inline::Img));
            }
            if !picture {
                s.link = if e.is("new") { None } else { link(href) };
                let text = e.text();
                if !text.is_empty() {
                    // Пробіли на краях посилання лишаємо: вони відділяють слова.
                    walk(&e.kids.iter().filter_map(|k| if let Node::Text(t) = k { Some(Node::Text(t.clone())) } else { None }).collect::<Vec<_>>(), &s, depth, out);
                    for k in e.els().filter(|k| k.tag != "img") {
                        element(k, &s, depth, out);
                    }
                }
            }
        }
        "img" => out.line.extend(image(e, None).map(Inline::Img)),
        "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
            out.flush();
            let id = e.find(&|x| x.is("mw-headline")).map_or(e.attr("id"), |x| x.attr("id")).to_string();
            let text = e.text();
            if !text.is_empty() {
                out.blocks.push(Block::Heading(e.tag.as_bytes()[1] - b'0', text, id));
            }
        }
        "ul" if e.is("gallery") => {
            out.flush();
            let items: Vec<(Img, Line)> = e
                .els()
                .filter_map(|li| {
                    let img = image(li.find(&|x| x.tag == "img")?, None)?;
                    Some((img, li.find(&|x| x.is("gallerytext")).map_or(Line::new(), |x| line(&x.kids, st))))
                })
                .collect();
            if !items.is_empty() {
                out.blocks.push(Block::Gallery(items));
            }
        }
        "figure" => {
            out.flush();
            let cap = e.find(&|x| x.tag == "figcaption").map_or(Line::new(), |x| line(&x.kids, st));
            let mut pic = Out::default();
            for k in e.els().filter(|k| k.tag != "figcaption") {
                element(k, st, depth, &mut pic);
            }
            let mut l = tidy(pic.line);
            if !cap.is_empty() {
                l.push(Inline::Break);
                l.extend(cap);
            }
            if !l.is_empty() {
                out.blocks.push(Block::Para(l));
            }
        }
        "ul" | "ol" => {
            out.flush();
            for (i, li) in e.els().filter(|x| x.tag == "li").enumerate() {
                let mark = if e.tag == "ol" { format!("{}.", i + 1) } else { "•".into() };
                let mut inner = blocks(&li.kids, st, depth + 1).into_iter().peekable();
                if let Some(Block::Para(l)) = inner.next_if(|b| matches!(b, Block::Para(_))) {
                    out.blocks.push(Block::Item(depth, mark, l));
                }
                out.blocks.extend(inner);
            }
        }
        "dt" => {
            out.flush();
            s.bold = true;
            walk(&e.kids, &s, depth, out);
            out.flush();
        }
        "dd" => {
            out.flush();
            out.blocks.extend(blocks(&e.kids, st, depth).into_iter().map(|b| match b {
                Block::Para(l) => Block::Item(depth, String::new(), l),
                b => b,
            }));
        }
        "table" => {
            out.flush();
            if e.is("va-infobox") {
                out.blocks.push(infobox(e, st));
            } else if e.attr("class").contains("navbox") {
                out.blocks.extend(navbox(e, st));
            } else {
                if let Some(c) = e.els().find(|x| x.tag == "caption") {
                    s.bold = true;
                    walk(&c.kids, &s, depth, out);
                    out.flush();
                }
                let t = table(e, st);
                match t.cells.len() {
                    0 => {}
                    // Таблиця з однієї клітинки — лише обгортка.
                    1 => out.blocks.extend(t.cells.into_iter().flat_map(|c| c.body)),
                    _ => out.blocks.push(Block::Table(t)),
                }
            }
        }
        "aside" if e.is("portable-infobox") => {
            out.flush();
            out.blocks.push(infobox(e, st));
        }
        "div" if e.is("tabber") => {
            out.flush();
            let mut names = Vec::new();
            collect(e, &|x| x.is("wds-tabs__tab"), &mut names);
            let bodies = e.els().filter(|x| x.is("wds-tab__content"));
            let tabs: Vec<(String, Vec<Block>)> = names.iter().map(|n| n.text()).zip(bodies.map(|b| blocks(&b.kids, st, 0))).collect();
            if !tabs.is_empty() {
                out.blocks.push(Block::Tabs(tabs));
            }
        }
        "p" | "div" | "center" | "section" | "blockquote" | "pre" | "dl" | "aside" | "tr" | "td" | "th" | "tbody" | "li" => {
            out.flush();
            walk(&e.kids, &s, depth, out);
            out.flush();
        }
        _ => walk(&e.kids, &s, depth, out),
    }
}

/// Усі нащадки, що підходять, по порядку (всередину знайдених не заходимо).
fn collect<'a>(e: &'a El, ok: &dyn Fn(&El) -> bool, out: &mut Vec<&'a El>) {
    for k in e.els() {
        if ok(k) {
            out.push(k);
        } else {
            collect(k, ok, out);
        }
    }
}

fn infobox(e: &El, st: &Style) -> Block {
    let title = ["va-infobox-title-main", "va-infobox-title", "pi-title"].iter().find_map(|c| e.find(&|x| x.is(c))).map_or(String::new(), El::text);
    let pic = e.find(&|x| x.is("va-infobox-mainimage") || x.is("pi-image"));
    let img = pic.and_then(|p| image(p.find(&|x| x.tag == "img")?, None));
    let mut parts = Vec::new();
    const PARTS: [&str; 6] = ["va-infobox-header", "va-infobox-label", "va-infobox-content", "pi-header", "pi-data-label", "pi-data-value"];
    collect(e, &|x| PARTS.iter().any(|c| x.is(c)), &mut parts);
    let mut rows = Vec::new();
    let mut label = Line::new();
    for p in parts {
        if p.is("va-infobox-header") || p.is("pi-header") {
            rows.push(InfoRow::Head(p.text().trim_end_matches(['•', ' ']).into()));
        } else if p.is("va-infobox-label") || p.is("pi-data-label") {
            label = line(&p.kids, st);
        } else {
            let body = blocks(&p.kids, st, 0);
            if !body.is_empty() {
                rows.push(InfoRow::Pair(std::mem::take(&mut label), body));
            }
            label.clear();
        }
    }
    Block::Info(title, img, rows)
}

fn navbox(e: &El, st: &Style) -> Option<Block> {
    let title = e.find(&|x| x.is("va-navbox-title")).map_or(String::new(), El::text);
    let is_cell = |x: &El| x.is("va-navbox-cell") && x.find(&|y| y.is("va-navbox-cell")).is_none();
    let mut parts = Vec::new();
    collect(e, &|x| x.is("va-navbox-group") || x.is("va-navbox-subgroup") || is_cell(x), &mut parts);
    let mut out = Out::default();
    for p in parts {
        if is_cell(p) {
            walk(&p.kids, st, 0, &mut out);
            out.flush();
        } else {
            out.flush();
            let bold = Style { bold: true, ..st.clone() };
            out.text(&format!("{}: ", p.text()), &bold);
        }
    }
    out.flush();
    (!out.blocks.is_empty()).then_some(Block::Fold(title, out.blocks))
}

fn table(e: &El, st: &Style) -> Table {
    let mut trs = Vec::new();
    for k in e.els() {
        match k.tag.as_str() {
            "tr" => trs.push(k),
            "tbody" | "thead" | "tfoot" => trs.extend(k.els().filter(|x| x.tag == "tr")),
            _ => {}
        }
    }
    let mut t = Table::default();
    // До якого рядка зайнято кожен стовпець (клітинками з rowspan).
    let mut busy: Vec<usize> = Vec::new();
    let mut row = 0;
    for tr in trs {
        let mut col = 0;
        let before = t.cells.len();
        for c in tr.els().filter(|c| c.tag == "td" || c.tag == "th") {
            let num = |n: &str| c.attr(n).parse::<usize>().unwrap_or(1).clamp(1, 200);
            let (rows, cols) = (num("rowspan"), num("colspan").min(40));
            while busy.get(col).is_some_and(|b| *b > row) {
                col += 1;
            }
            let head = c.tag == "th";
            let style = Style { bold: head || st.bold, ..st.clone() };
            if busy.len() < col + cols {
                busy.resize(col + cols, 0);
            }
            busy[col..col + cols].iter_mut().for_each(|b| *b = row + rows);
            t.cells.push(Cell { row, col, rows, cols, head, body: blocks(&c.kids, &style, 0) });
            col += cols;
        }
        if t.cells.len() > before {
            row += 1;
        }
    }
    t.rows = row;
    for c in &mut t.cells {
        c.rows = c.rows.min(row - c.row);
    }
    t.cols = vec![(24.0, 24.0); busy.len()];
    measure(&mut t);
    t
}

/// Ширини стовпців за вмістом.
fn measure(t: &mut Table) {
    t.cols.fill((24.0, 24.0));
    // Спершу звичайні клітинки, потім широкі: їм додаємо те, чого бракує.
    let mut order: Vec<&Cell> = t.cells.iter().collect();
    order.sort_by_key(|c| c.cols);
    for c in order {
        let (min, max) = size(&c.body);
        let span = &mut t.cols[c.col..c.col + c.cols];
        let have = span.iter().fold((0.0, 0.0), |a, x| (a.0 + x.0, a.1 + x.1));
        let n = span.len() as f32;
        for x in span.iter_mut() {
            x.0 += (min + 14.0 - have.0).max(0.0) / n;
            x.1 = (x.1 + (max + 14.0 - have.1).max(0.0) / n).max(x.0);
        }
    }
}

/// Середня ширина літери в таблиці: звичайної й жирної.
fn letter(s: &Style) -> f32 {
    if s.bold { 8.9 } else { 7.7 }
}

/// Найменша й бажана ширина вмісту (на око, за кількістю літер).
fn size(body: &[Block]) -> (f32, f32) {
    let text = |l: &Line| {
        let (mut min, mut max, mut now): (f32, f32, f32) = (0.0, 0.0, 0.0);
        for i in l {
            match i {
                Inline::Text(t, s) => {
                    now += t.chars().count() as f32 * letter(s);
                    let word = t.split(' ').map(|w| w.chars().count()).max().unwrap_or(0);
                    min = min.max(word.min(24) as f32 * letter(s) + 3.0);
                }
                Inline::Img(i) => {
                    let w = match &i.link {
                        _ if !i.src.is_empty() => i.w,
                        // Замість картинки — назва статті.
                        Some(Link::Page(_, t, _)) => t.chars().count() as f32 * 7.0,
                        _ if i.w >= 100.0 => 65.0,
                        _ => 22.0,
                    };
                    now += w;
                    min = min.max(w.min(if i.src.is_empty() { 90.0 } else { 160.0 }));
                }
                Inline::Break => now = 0.0,
            }
            max = max.max(now);
        }
        (min, max)
    };
    let mut out: (f32, f32) = (0.0, 0.0);
    for b in body {
        let s = match b {
            Block::Para(l) => text(l),
            Block::Item(d, _, l) => {
                let s = text(l);
                let pad = 18.0 * f32::from(d + 1);
                (s.0 + pad, s.1 + pad)
            }
            Block::Heading(_, t, _) => (60.0, t.chars().count() as f32 * 9.0),
            Block::Table(t) => t.cols.iter().fold((0.0, 0.0), |a, c| (a.0 + c.0, a.1 + c.1)),
            Block::Tabs(t) => t.iter().map(|x| size(&x.1)).fold((0.0f32, 0.0f32), |a, c| (a.0.max(c.0), a.1.max(c.1))),
            Block::Gallery(_) | Block::Info(..) => (210.0, 420.0),
            Block::Fold(..) => (120.0, 200.0),
        };
        out = (out.0.max(s.0), out.1.max(s.1));
    }
    (out.0, out.1.min(560.0).max(out.0))
}

pub fn parse(html: &str) -> Vec<Block> {
    blocks(&dom(html).kids, &Style::default(), 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(l: &Line) -> String {
        l.iter().map(|i| if let Inline::Text(t, _) = i { t.as_str() } else { "|" }).collect()
    }

    #[test]
    fn text_links_and_lists() {
        let b = parse(
            "<div class=\"x\"><h2><span class=\"mw-headline\" id=\"Notes\">Notes</span></h2>\n<p><b>Reshala</b> is a <a href=\"/wiki/Bosses#All\" title=\"Boss\">Boss</a> &amp; more<br />next</p>\
             <ul><li>one<ul><li>deep</li></ul></li><li>two <a href=\"/wiki/X?action=edit&amp;redlink=1\" class=\"new\">X</a></li></ul></div>",
        );
        assert!(matches!(&b[0], Block::Heading(2, t, id) if t == "Notes" && id == "Notes"));
        let Block::Para(p) = &b[1] else { panic!("{b:?}") };
        assert_eq!(words(p), "Reshala is a Boss & more|next");
        assert!(p.iter().any(|i| matches!(i, Inline::Text(t, s) if t == "Boss" && s.link == Some(Link::Page("en".into(), "Bosses".into(), "All".into())))));
        let items: Vec<(u8, String)> = b.iter().filter_map(|x| if let Block::Item(d, _, l) = x { Some((*d, words(l))) } else { None }).collect();
        assert_eq!(items, [(0, "one".into()), (1, "deep".into()), (0, "two X".into())]);
    }

    #[test]
    fn spans_in_tables() {
        let b = parse("<table class=\"wikitable\"><tbody><tr><th rowspan=\"2\">A</th><td>1</td></tr><tr><td>2</td></tr><tr><td colspan=\"2\">all</td></tr></tbody></table>");
        let [Block::Table(t)] = &b[..] else { panic!("{b:?}") };
        let at: Vec<(usize, usize)> = t.cells.iter().map(|c| (c.row, c.col)).collect();
        assert_eq!((at, t.rows, t.cols.len()), (vec![(0, 0), (0, 1), (1, 1), (2, 0)], 3, 2));
    }

    #[test]
    fn links_and_images() {
        assert_eq!(link("/ru/wiki/%D0%9B%D0%B5%D1%81"), Some(Link::Page("ru".into(), "Лес".into(), String::new())));
        assert_eq!(link("https://escapefromtarkov.fandom.com/wiki/It%27s_a_Test"), Some(Link::Page("en".into(), "It's a Test".into(), String::new())));
        assert_eq!(link("/wiki/Season_2:_UNTAR_Control"), Some(Link::Page("en".into(), "Season 2: UNTAR Control".into(), String::new())));
        assert!(matches!(link("/wiki/Category:Keys"), Some(Link::Url(_))));
        assert_eq!(link("javascript:alert(1)"), None);
        let mut b = parse("<table><tr><td><a href=\"/wiki/Bolts\"><img src=\"data:image/gif;base64,R\" data-image-name=\"Bolts icon.png\" width=\"120\" height=\"60\" /></a></td><td>x</td></tr></table>");
        let narrow = |b: &[Block]| if let [Block::Table(t)] = b { t.cols[0].0 } else { panic!("{b:?}") };
        assert!(narrow(&b) < 50.0);
        // Іконка-файл у першому стовпці отримує посилання з назви поруч.
        let mut k = parse("<table><tr><td><a href=\"https://static.wikia.nocookie.net/k.png\" class=\"image\"><img alt=\"k.png\" width=\"64\" height=\"64\" /></a></td><td><a href=\"/wiki/Key\">Key&#160;</a></td></tr></table>");
        resolve(&mut k, &|i| i.link.as_ref().map(|_| "https://x/k.webp".into()));
        assert!(matches!(&k[0], Block::Table(t) if matches!(&t.cells[0].body[0], Block::Para(l) if matches!(&l[0], Inline::Img(i) if !i.src.is_empty()))), "{k:?}");
        // Знайдена картинка потребує місця в таблиці.
        resolve(&mut b, &|i| (i.name == "Bolts icon.png" && i.link == Some(Link::Page("en".into(), "Bolts".into(), String::new()))).then(|| "https://x/y.webp".into()));
        assert!(narrow(&b) > 120.0);
    }

    #[test]
    fn broken_markup_does_not_hang() {
        for s in ["<p", "<p =\"\">a", "</div>x<b>y", "&#xZZ; & &amp", "<a href='x", "<table><tr><td rowspan=\"9\">a</td></tr></table>", "<!-- x", "<script>1<2"] {
            parse(s);
        }
    }
}
