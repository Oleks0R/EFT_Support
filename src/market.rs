//! Торгівля на барахолці: локальна історія цін, комісія, статистика й прогноз.
//!
//! tarkov.dev віддає лише поточні ціни, тож історію записуємо самі: кожні ~30 хвилин,
//! поки програма відкрита, у `eft_data/prices_<режим>.bin` (окремо для PvP і PvE).

use std::collections::HashMap;
use std::io::{Read, Write};
use std::path::PathBuf;

use crate::api::Item;

/// Скільки днів історії тримати.
pub const KEEP_DAYS: u64 = 8;
/// Не частіше, ніж раз на стільки секунд.
pub const RECORD_EVERY: u64 = 30 * 60;
const MAGIC: &[u8; 4] = b"EPH1";

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Sample {
    /// Unix-час, секунди.
    pub t: u64,
    /// Найнижча ціна пропозиції.
    pub low: u32,
    /// Середня за 24 години.
    pub avg: u32,
    pub offers: u16,
}

#[derive(Default)]
pub struct History {
    pub items: HashMap<String, Vec<Sample>>,
    /// Час першого й останнього знімка.
    pub first: u64,
    pub last: u64,
    pub snapshots: usize,
}

impl History {
    /// Додати свіжий знімок у пам'ять (той самий, що щойно записано у файл).
    pub fn push(&mut self, t: u64, items: &[Item]) {
        let mut bytes = MAGIC.to_vec();
        bytes.extend(encode(t, items));
        let (fresh, _) = decode(&bytes, 0);
        for (id, mut v) in fresh.items {
            self.items.entry(id).or_default().append(&mut v);
        }
        if self.first == 0 {
            self.first = t;
        }
        self.last = self.last.max(t);
        self.snapshots += 1;
    }
}

fn path(mode: &str) -> PathBuf {
    crate::store::data_dir().join(format!("prices_{mode}.bin"))
}

fn id_bytes(id: &str) -> Option<[u8; 12]> {
    if id.len() != 24 {
        return None;
    }
    let mut out = [0u8; 12];
    for (i, b) in out.iter_mut().enumerate() {
        *b = u8::from_str_radix(&id[i * 2..i * 2 + 2], 16).ok()?;
    }
    Some(out)
}

fn id_string(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

/// Один знімок цін у байтах.
fn encode(t: u64, items: &[Item]) -> Vec<u8> {
    let rows: Vec<([u8; 12], u32, u32, u16)> = items
        .iter()
        .filter(|i| !i.types.iter().any(|t| t == "noFlea"))
        .filter_map(|i| {
            let low = i.last_low_price.unwrap_or(0).clamp(0, u32::MAX as i64) as u32;
            let avg = i.avg24h_price.unwrap_or(0).clamp(0, u32::MAX as i64) as u32;
            if low == 0 && avg == 0 {
                return None;
            }
            let offers = i.last_offer_count.unwrap_or(0).clamp(0, u16::MAX as i64) as u16;
            Some((id_bytes(&i.id)?, low, avg, offers))
        })
        .collect();
    let mut out = Vec::with_capacity(12 + rows.len() * 22);
    out.extend_from_slice(&t.to_le_bytes());
    out.extend_from_slice(&(rows.len() as u32).to_le_bytes());
    for (id, low, avg, offers) in rows {
        out.extend_from_slice(&id);
        out.extend_from_slice(&low.to_le_bytes());
        out.extend_from_slice(&avg.to_le_bytes());
        out.extend_from_slice(&offers.to_le_bytes());
    }
    out
}

/// Розібрати файл; повертає історію й кількість знімків, старших за `since`.
fn decode(bytes: &[u8], since: u64) -> (History, usize) {
    let mut h = History::default();
    let mut dropped = 0;
    if bytes.len() < 4 || &bytes[..4] != MAGIC {
        return (h, 0);
    }
    let mut i = 4;
    while i + 12 <= bytes.len() {
        let t = u64::from_le_bytes(bytes[i..i + 8].try_into().unwrap());
        let n = u32::from_le_bytes(bytes[i + 8..i + 12].try_into().unwrap()) as usize;
        i += 12;
        if i + n * 22 > bytes.len() {
            break; // недописаний хвіст
        }
        if t < since {
            dropped += 1;
            i += n * 22;
            continue;
        }
        for r in bytes[i..i + n * 22].chunks_exact(22) {
            let s = Sample {
                t,
                low: u32::from_le_bytes(r[12..16].try_into().unwrap()),
                avg: u32::from_le_bytes(r[16..20].try_into().unwrap()),
                offers: u16::from_le_bytes(r[20..22].try_into().unwrap()),
            };
            h.items.entry(id_string(&r[..12])).or_default().push(s);
        }
        i += n * 22;
        if h.first == 0 {
            h.first = t;
        }
        h.last = h.last.max(t);
        h.snapshots += 1;
    }
    (h, dropped)
}

/// Завантажити історію режиму; старі знімки викидаємо з файлу.
pub fn load(mode: &str, now: u64) -> History {
    let p = path(mode);
    let mut bytes = Vec::new();
    if std::fs::File::open(&p).and_then(|mut f| f.read_to_end(&mut bytes)).is_err() {
        return History::default();
    }
    let since = now.saturating_sub(KEEP_DAYS * 86400);
    let (h, dropped) = decode(&bytes, since);
    if dropped > 0 {
        // Переписати без старих знімків.
        let mut out = MAGIC.to_vec();
        let mut i = 4;
        while i + 12 <= bytes.len() {
            let t = u64::from_le_bytes(bytes[i..i + 8].try_into().unwrap());
            let n = u32::from_le_bytes(bytes[i + 8..i + 12].try_into().unwrap()) as usize;
            let end = i + 12 + n * 22;
            if end > bytes.len() {
                break;
            }
            if t >= since {
                out.extend_from_slice(&bytes[i..end]);
            }
            i = end;
        }
        let tmp = p.with_extension("tmp");
        if std::fs::write(&tmp, &out).is_ok() {
            let _ = std::fs::rename(&tmp, &p);
        }
    }
    h
}

/// Коли востаннє записано знімок цін режиму (час зміни файлу), 0 — ще ні разу.
pub fn last_recorded(mode: &str) -> u64 {
    std::fs::metadata(path(mode))
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_secs())
}

/// Чи час записати новий знімок.
pub fn due(mode: &str, now: u64) -> bool {
    now.saturating_sub(last_recorded(mode)) >= RECORD_EVERY
}

/// Дописати знімок цін, якщо від попереднього минуло досить часу. Повертає, чи записано.
pub fn record(mode: &str, items: &[Item], now: u64) -> std::io::Result<bool> {
    let p = path(mode);
    let last = last_recorded(mode);
    if last > 0 && now.saturating_sub(last) < RECORD_EVERY {
        return Ok(false);
    }
    let fresh = !p.exists();
    let mut f = std::fs::OpenOptions::new().create(true).append(true).open(&p)?;
    if fresh {
        f.write_all(MAGIC)?;
    }
    f.write_all(&encode(now, items))?;
    Ok(true)
}

// ---------------------------------------------------------------- час

/// Зсув місцевого часу від UTC у секундах (з налаштувань Windows).
pub fn utc_offset() -> i64 {
    #[cfg(windows)]
    {
        use winreg::{RegKey, enums::HKEY_LOCAL_MACHINE};
        let bias: Option<u32> = RegKey::predef(HKEY_LOCAL_MACHINE)
            .open_subkey(r"SYSTEM\CurrentControlSet\Control\TimeZoneInformation")
            .and_then(|k| k.get_value("ActiveTimeBias"))
            .ok();
        // Bias — хвилини, які треба додати до місцевого часу, щоб отримати UTC (DWORD зі знаком).
        if let Some(b) = bias {
            return -(b as i32 as i64) * 60;
        }
    }
    0
}

/// (рік, місяць, день, година, хвилина) у місцевому часі.
pub fn civil(t: u64, offset: i64) -> (i64, u32, u32, u32, u32) {
    let secs = t as i64 + offset;
    let days = secs.div_euclid(86400);
    let rem = secs.rem_euclid(86400);
    // Алгоритм Говарда Хіннанта (days_from_civil навпаки).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let y = yoe + era * 400 + if m <= 2 { 1 } else { 0 };
    (y, m, d, (rem / 3600) as u32, (rem % 3600 / 60) as u32)
}

/// «2026-12-12T09:28:05.000Z» → Unix-час.
pub fn parse_iso(s: &str) -> Option<u64> {
    let n = |a: usize, b: usize| s.get(a..b)?.parse::<i64>().ok();
    let (y, m, d) = (n(0, 4)?, n(5, 7)?, n(8, 10)?);
    let (hh, mm, ss) = (n(11, 13).unwrap_or(0), n(14, 16).unwrap_or(0), n(17, 19).unwrap_or(0));
    // days_from_civil (Говард Хіннант).
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    u64::try_from(days * 86400 + hh * 3600 + mm * 60 + ss).ok()
}

/// «13.11 06:00».
pub fn fmt_time(t: u64, offset: i64) -> String {
    let (_, m, d, hh, mm) = civil(t, offset);
    format!("{d:02}.{m:02} {hh:02}:{mm:02}")
}

/// «13.11».
pub fn fmt_day(t: u64, offset: i64) -> String {
    let (_, m, d, _, _) = civil(t, offset);
    format!("{d:02}.{m:02}")
}

// ---------------------------------------------------------------- комісія

/// Комісія барахолки за формулою гри (без бонусів Розвідцентру й навичок).
/// `base` — базова ціна предмета, `price` — ціна, за яку виставляєте.
pub fn flea_fee(base: i64, price: i64, rates: (f64, f64)) -> i64 {
    if base <= 0 || price <= 0 {
        return 0;
    }
    let (ti, tr) = rates;
    let (v0, vr) = (base as f64, price as f64);
    let mut po = (v0 / vr).log10();
    if vr < v0 {
        po = po.powf(1.08);
    }
    let mut pr = (vr / v0).log10();
    if vr >= v0 {
        pr = pr.powf(1.08);
    }
    (v0 * ti * 4f64.powf(po) + vr * tr * 4f64.powf(pr)).round() as i64
}

/// Скільки отримаєте на руки, якщо продасте за `price`.
pub fn net(base: i64, price: i64, rates: (f64, f64)) -> i64 {
    price - flea_fee(base, price, rates)
}

/// Найменша ціна продажу, щоб після комісії отримати щонайменше `want` (≥ купівля + прибуток).
pub fn price_for_net(base: i64, want: i64, rates: (f64, f64)) -> i64 {
    if want <= 0 {
        return 1;
    }
    // Чистий дохід зростає з ціною, тож шукаємо двійковим пошуком.
    let (mut lo, mut hi) = (want, want.saturating_mul(4).max(want + 1_000));
    while net(base, hi, rates) < want && hi < i64::MAX / 4 {
        hi *= 2;
    }
    while lo < hi {
        let mid = lo + (hi - lo) / 2;
        if net(base, mid, rates) >= want {
            hi = mid;
        } else {
            lo = mid + 1;
        }
    }
    lo
}

// ---------------------------------------------------------------- статистика

pub struct Stats {
    pub min: Sample,
    pub max: Sample,
}

/// Мінімум, максимум і середнє найнижчої ціни за останні `days` днів.
pub fn stats(samples: &[Sample], now: u64, days: u64) -> Option<Stats> {
    let since = now.saturating_sub(days * 86400);
    let win: Vec<&Sample> = samples.iter().filter(|s| s.t >= since && s.low > 0).collect();
    let min = **win.iter().min_by_key(|s| s.low)?;
    let max = **win.iter().max_by_key(|s| s.low)?;
    Some(Stats { min, max })
}

/// Година тижня (0..168) у місцевому часі: `offset` — зсув від UTC у секундах.
fn hour_of_week(t: u64, offset: i64) -> usize {
    let local = t as i64 + offset;
    // 1 січня 1970 — четвер; зсуваємо, щоб 0 був понеділок.
    (((local.div_euclid(3600)) + 3 * 24).rem_euclid(168)) as usize
}

/// Профіль ціни: як ціна в кожну годину тижня відноситься до середньої за свою добу.
/// Якщо для години тижня немає даних — береться та сама година доби.
pub struct Profile {
    week: [Option<(f64, f64)>; 168],
    day: [Option<(f64, f64)>; 24],
}

impl Profile {
    pub fn build(samples: &[Sample], offset: i64) -> Self {
        // Середня ціна за кожну добу.
        let mut days: HashMap<i64, (f64, usize)> = HashMap::new();
        for s in samples.iter().filter(|s| s.low > 0) {
            let d = (s.t as i64 + offset).div_euclid(86400);
            let e = days.entry(d).or_default();
            e.0 += s.low as f64;
            e.1 += 1;
        }
        let mut week: Vec<Vec<f64>> = vec![Vec::new(); 168];
        let mut day: Vec<Vec<f64>> = vec![Vec::new(); 24];
        for s in samples.iter().filter(|s| s.low > 0) {
            let d = (s.t as i64 + offset).div_euclid(86400);
            let (sum, n) = days[&d];
            let ratio = s.low as f64 / (sum / n as f64);
            let h = hour_of_week(s.t, offset);
            week[h].push(ratio);
            day[h % 24].push(ratio);
        }
        let stat = |v: &Vec<f64>| -> Option<(f64, f64)> {
            if v.is_empty() {
                return None;
            }
            let m = v.iter().sum::<f64>() / v.len() as f64;
            let var = v.iter().map(|x| (x - m).powi(2)).sum::<f64>() / v.len() as f64;
            Some((m, var.sqrt()))
        };
        Self {
            week: std::array::from_fn(|i| stat(&week[i])),
            day: std::array::from_fn(|i| stat(&day[i])),
        }
    }

    /// (множник, розкид) для моменту `t`.
    pub fn at(&self, t: u64, offset: i64) -> (f64, f64) {
        let h = hour_of_week(t, offset);
        self.week[h].or(self.day[h % 24]).unwrap_or((1.0, 0.0))
    }

    /// Години доби, коли ціна зазвичай найвища (до трьох), — для підказки «коли продавати».
    pub fn best_hours(&self) -> Vec<usize> {
        let mut hours: Vec<(usize, f64)> = self.day.iter().enumerate().filter_map(|(h, s)| s.map(|s| (h, s.0))).collect();
        hours.sort_by(|a, b| b.1.total_cmp(&a.1));
        let mut out: Vec<usize> = hours.into_iter().take(3).map(|(h, _)| h).collect();
        out.sort_unstable();
        out
    }
}

/// Точка прогнозу: час, очікувана ціна, нижня й верхня межа.
pub type ForecastPoint = (u64, f64, f64, f64);

/// Прогноз на `hours` годин уперед: середня ціна останньої доби × профіль години.
pub fn forecast(samples: &[Sample], now: u64, offset: i64, hours: u64) -> Vec<ForecastPoint> {
    let recent: Vec<f64> = samples
        .iter()
        .filter(|s| s.t + 86400 >= now && s.low > 0)
        .map(|s| s.low as f64)
        .collect();
    // Прогноз має сенс, лише коли історії хоча б на півтори доби.
    let span = samples.last().map(|l| l.t).unwrap_or(0).saturating_sub(samples.first().map(|f| f.t).unwrap_or(0));
    if recent.is_empty() || span < 36 * 3600 {
        return Vec::new();
    }
    let base = recent.iter().sum::<f64>() / recent.len() as f64;
    let profile = Profile::build(samples, offset);
    (1..=hours)
        .map(|h| {
            let t = now + h * 3600;
            let (k, sd) = profile.at(t, offset);
            (t, base * k, base * (k - sd).max(0.0), base * (k + sd))
        })
        .collect()
}

/// Частка діб, коли ціна хоча б раз доходила до `target`, і скільки таких діб.
pub fn reach_rate(samples: &[Sample], target: i64, offset: i64) -> (usize, usize) {
    let mut days: HashMap<i64, bool> = HashMap::new();
    for s in samples.iter().filter(|s| s.low > 0) {
        let d = (s.t as i64 + offset).div_euclid(86400);
        let hit = s.low as i64 >= target;
        let e = days.entry(d).or_insert(false);
        *e |= hit;
    }
    (days.values().filter(|v| **v).count(), days.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fee_matches_game_formula() {
        let r = (0.05, 0.05);
        // За базовою ціною комісія = V0·Ti + VR·Tr.
        assert_eq!(flea_fee(10_000, 10_000, r), 1_000);
        // Дорожче за базову — комісія росте швидше за ціну.
        assert!(flea_fee(10_000, 40_000, r) > 4 * 1_000);
        assert!(flea_fee(10_000, 5_000, r) < 1_000);
        // Ціна під бажаний чистий дохід справді його дає, і на 1 ₽ менше — вже ні.
        let p = price_for_net(67_397, 150_000, r);
        assert!(net(67_397, p, r) >= 150_000);
        assert!(net(67_397, p - 1, r) < 150_000);
    }

    #[test]
    fn roundtrip_and_stats() {
        let item = |id: &str, low: i64| Item {
            id: id.into(),
            last_low_price: Some(low),
            avg24h_price: Some(low + 10),
            last_offer_count: Some(7),
            ..Default::default()
        };
        let mut bytes = MAGIC.to_vec();
        bytes.extend(encode(1_000, &[item("5c0e874186f7745dc7616606", 100), item("bad", 5)]));
        bytes.extend(encode(5_000, &[item("5c0e874186f7745dc7616606", 300)]));
        bytes.extend_from_slice(&[1, 2, 3]); // обірваний хвіст
        let (h, dropped) = decode(&bytes, 2_000);
        assert_eq!(dropped, 1);
        let s = &h.items["5c0e874186f7745dc7616606"];
        assert_eq!(s, &vec![Sample { t: 5_000, low: 300, avg: 310, offers: 7 }]);
        assert!(!h.items.contains_key("bad"));

        let samples: Vec<Sample> = (0..48u64).map(|i| Sample { t: i * 3600, low: 100 + i as u32, avg: 0, offers: 0 }).collect();
        let st = stats(&samples, 47 * 3600, 7).unwrap();
        assert_eq!((st.min.low, st.max.low), (100, 147));
        assert_eq!(reach_rate(&samples, 140, 0), (1, 2));
        let f = forecast(&samples, 47 * 3600, 0, 24);
        assert_eq!(f.len(), 24);
        assert!(f.iter().all(|p| p.2 <= p.1 && p.1 <= p.3));
    }

    #[test]
    fn civil_dates() {
        assert_eq!(civil(0, 0), (1970, 1, 1, 0, 0));
        // 12.12.2026 13:06 UTC+2 = 11:06 UTC.
        let t = 1_797_073_560; // 2026-12-12 11:06:00 UTC
        assert_eq!(civil(t, 7200), (2026, 12, 12, 13, 6));
        assert_eq!(fmt_time(t, 7200), "12.12 13:06");
        assert_eq!(parse_iso("2026-12-12T11:06:00.000Z"), Some(t));
        assert_eq!(parse_iso("bad"), None);
        assert_eq!(civil(951_782_400, 0).1..=civil(951_782_400, 0).2, 2..=29); // 29.02.2000
    }

    #[test]
    fn hour_of_week_starts_monday() {
        // 5 січня 1970 — понеділок, 00:00 UTC.
        assert_eq!(hour_of_week(4 * 86400, 0), 0);
        assert_eq!(hour_of_week(4 * 86400 + 3600, 0), 1);
        assert_eq!(hour_of_week(3 * 86400, 0), 144); // неділя
    }
}
