//! Мова інтерфейсу: українська, англійська, російська.
//!
//! Тексти в коді пишуться українською й обгортаються в `tr("…")` або
//! `tf!("… {} …", значення)`. Український рядок — це ключ: для англійської та
//! російської переклад шукається в таблиці [`STRINGS`]. Тест нижче перевіряє,
//! що кожен ключ із коду має переклад.

use std::collections::HashMap;
use std::fmt::Display;
use std::sync::LazyLock;
use std::sync::atomic::{AtomicU8, Ordering};

mod strings;
use strings::STRINGS;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Lang {
    Uk,
    En,
    Ru,
}

impl Lang {
    pub const ALL: [Lang; 3] = [Lang::Uk, Lang::En, Lang::Ru];

    pub fn code(self) -> &'static str {
        match self {
            Lang::Uk => "uk",
            Lang::En => "en",
            Lang::Ru => "ru",
        }
    }

    pub fn from_code(code: &str) -> Lang {
        match code {
            "en" => Lang::En,
            "ru" => Lang::Ru,
            _ => Lang::Uk,
        }
    }

    /// Назва мови її ж мовою (для меню).
    pub fn native_name(self) -> &'static str {
        match self {
            Lang::Uk => "Українська",
            Lang::En => "English",
            Lang::Ru => "Русский",
        }
    }

    /// Коротка позначка для кнопки.
    pub fn short(self) -> &'static str {
        match self {
            Lang::Uk => "UA",
            Lang::En => "EN",
            Lang::Ru => "RU",
        }
    }
}

static CURRENT: AtomicU8 = AtomicU8::new(0);

pub fn set(lang: Lang) {
    CURRENT.store(lang as u8, Ordering::Relaxed);
}

pub fn current() -> Lang {
    match CURRENT.load(Ordering::Relaxed) {
        1 => Lang::En,
        2 => Lang::Ru,
        _ => Lang::Uk,
    }
}

static TABLE: LazyLock<HashMap<&'static str, (&'static str, &'static str)>> =
    LazyLock::new(|| STRINGS.iter().map(|(uk, en, ru)| (*uk, (*en, *ru))).collect());

/// Переклад рядка інтерфейсу. Якщо перекладу немає — повертає ключ як є.
pub fn tr(uk: &str) -> &str {
    match current() {
        Lang::Uk => uk,
        lang => match TABLE.get(uk) {
            Some((en, ru)) => {
                if lang == Lang::En {
                    en
                } else {
                    ru
                }
            }
            None => uk,
        },
    }
}

/// Підставляє значення замість `{}` по черзі.
pub fn fill(template: &str, args: &[&dyn Display]) -> String {
    let mut out = String::with_capacity(template.len() + 16);
    let mut rest = template;
    let mut args = args.iter();
    while let Some(i) = rest.find("{}") {
        out.push_str(&rest[..i]);
        match args.next() {
            Some(a) => out.push_str(&a.to_string()),
            None => out.push_str("{}"),
        }
        rest = &rest[i + 2..];
    }
    out.push_str(rest);
    out
}

/// `tf!("Квестів: {}", n)` — переклад шаблону й підстановка значень.
macro_rules! tf {
    ($key:literal $(, $arg:expr)* $(,)?) => {
        $crate::i18n::fill($crate::i18n::tr($key), &[$(&$arg as &dyn ::std::fmt::Display),*])
    };
}

/// Рядок для пошуку: нижній регістр і однакові літери для схожих розкладок
/// (ё→е; ы, э, ъ → і, є, ї — ті самі клавіші в українській розкладці).
pub fn fold(s: &str) -> String {
    s.chars()
        .flat_map(char::to_lowercase)
        .map(|c| match c {
            'ё' => 'е',
            'ы' => 'і',
            'э' => 'є',
            'ъ' => 'ї',
            c => c,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Усі ключі `tr("…")` і `tf!("…")` у коді.
    fn keys_in_sources() -> Vec<(String, String)> {
        let root = concat!(env!("CARGO_MANIFEST_DIR"), "/src");
        let mut files = Vec::new();
        let mut stack = vec![std::path::PathBuf::from(root)];
        while let Some(dir) = stack.pop() {
            for e in std::fs::read_dir(dir).unwrap().flatten() {
                let p = e.path();
                if p.is_dir() {
                    stack.push(p);
                } else if p.extension().is_some_and(|x| x == "rs") && !p.ends_with("i18n.rs") && !p.ends_with("strings.rs") {
                    files.push(p);
                }
            }
        }
        let mut out = Vec::new();
        for f in files {
            let text = std::fs::read_to_string(&f).unwrap();
            for marker in ["tr(", "tf!("] {
                let mut from = 0;
                while let Some(i) = text[from..].find(marker) {
                    let after = from + i + marker.len();
                    // ключ може стояти на наступному рядку
                    let quote = after + (text[after..].len() - text[after..].trim_start().len());
                    if !text[quote..].starts_with('"') {
                        from = after;
                        continue;
                    }
                    let start = quote + 1;
                    // ідентифікатор, що закінчується на `tr(` (наприклад `items_tr(`), — не наш виклик
                    let before = text[..from + i].chars().last();
                    let mut end = start;
                    let bytes = text.as_bytes();
                    while end < bytes.len() && !(bytes[end] == b'"' && bytes[end - 1] != b'\\') {
                        end += 1;
                    }
                    if !before.is_some_and(|c| c.is_alphanumeric() || c == '_') {
                        let key = text[start..end].replace("\\\"", "\"").replace("\\n", "\n");
                        out.push((f.file_name().unwrap().to_string_lossy().into_owned(), key));
                    }
                    from = end;
                }
            }
        }
        out
    }

    #[test]
    fn every_key_is_translated() {
        let missing: Vec<String> = keys_in_sources()
            .into_iter()
            .filter(|(_, k)| !TABLE.contains_key(k.as_str()))
            .map(|(f, k)| format!("{f}: {k:?}"))
            .collect();
        assert!(missing.is_empty(), "немає перекладу ({}):\n{}", missing.len(), missing.join("\n"));
    }

    #[test]
    fn placeholders_match() {
        for (uk, en, ru) in STRINGS {
            let n = uk.matches("{}").count();
            assert_eq!(n, en.matches("{}").count(), "en: {uk}");
            assert_eq!(n, ru.matches("{}").count(), "ru: {uk}");
        }
    }

    #[test]
    fn no_duplicate_keys() {
        let mut seen = std::collections::HashSet::new();
        for (uk, _, _) in STRINGS {
            assert!(seen.insert(*uk), "дубль: {uk}");
        }
    }

    #[test]
    fn fill_and_fold() {
        assert_eq!(fill("a {} b {}", &[&1, &"x"]), "a 1 b x");
        assert_eq!(fold("Сыворотка Ёж"), fold("СІВОРОТКА еж"));
    }
}
