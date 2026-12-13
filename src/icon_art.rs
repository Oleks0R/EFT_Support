// Значок програми: темний квадрат із золотою рамкою, приціл і червона точка в центрі.
// Цей файл без залежностей: його підключає і програма (`mod icon_art`), і build.rs
// (`include!`) — щоб вбудувати той самий малюнок у exe як .ico.
// Тому тут лише звичайні коментарі: внутрішні doc-коментарі ламають `include!`.

const ICON_BG: [u8; 3] = [23, 24, 26];
const ICON_GOLD: [u8; 3] = [214, 190, 112];
const ICON_RED: [u8; 3] = [204, 96, 80];

// Відстань до заокругленого прямокутника (центр 32,32; півширина `half`; радіус `r`).
fn icon_rrect(x: f32, y: f32, half: f32, r: f32) -> f32 {
    let qx = (x - 32.0).abs() - (half - r);
    let qy = (y - 32.0).abs() - (half - r);
    let out = (qx.max(0.0).powi(2) + qy.max(0.0).powi(2)).sqrt();
    out + qx.max(qy).min(0.0) - r
}

// Колір точки в координатах 0..64; `px` — скільки одиниць у пікселі (щоб тонкі лінії
// на 16×16 не зникали, вони не тонші за ~1 піксель).
fn icon_sample(x: f32, y: f32, px: f32) -> Option<[u8; 3]> {
    if icon_rrect(x, y, 32.0, 12.0) > 0.0 {
        return None;
    }
    let w = |t: f32| t.max(px * 1.1);
    let d = ((x - 32.0).powi(2) + (y - 32.0).powi(2)).sqrt();
    if d <= w(2.6) {
        return Some(ICON_RED);
    }
    let border = icon_rrect(x, y, 30.0, 10.0).abs() <= w(2.0) / 2.0;
    let ring = (d - 16.0).abs() <= w(3.5) / 2.0;
    let half = w(3.5) / 2.0;
    let arm = |a: f32, b: f32| (a - 32.0).abs() <= half && ((8.0..=22.0).contains(&b) || (42.0..=56.0).contains(&b));
    if border || ring || arm(x, y) || arm(y, x) {
        return Some(ICON_GOLD);
    }
    Some(ICON_BG)
}

// RGBA `size`×`size`, згладжено (4×4 вибірки на піксель).
pub fn icon_rgba(size: u32) -> Vec<u8> {
    const N: u32 = 4;
    let unit = 64.0 / size as f32;
    let mut out = Vec::with_capacity((size * size * 4) as usize);
    for py in 0..size {
        for pxl in 0..size {
            let (mut r, mut g, mut b, mut a) = (0u32, 0u32, 0u32, 0u32);
            for sy in 0..N {
                for sx in 0..N {
                    let x = (pxl as f32 + (sx as f32 + 0.5) / N as f32) * unit;
                    let y = (py as f32 + (sy as f32 + 0.5) / N as f32) * unit;
                    if let Some(c) = icon_sample(x, y, unit) {
                        r += c[0] as u32;
                        g += c[1] as u32;
                        b += c[2] as u32;
                        a += 1;
                    }
                }
            }
            if a == 0 {
                out.extend_from_slice(&[0, 0, 0, 0]);
            } else {
                out.extend_from_slice(&[
                    (r / a) as u8,
                    (g / a) as u8,
                    (b / a) as u8,
                    (a * 255 / (N * N)) as u8,
                ]);
            }
        }
    }
    out
}

// Файл .ico з кількома розмірами (кожен — 32-бітний BMP з альфою).
#[allow(dead_code)]
pub fn icon_ico(sizes: &[u32]) -> Vec<u8> {
    let images: Vec<Vec<u8>> = sizes
        .iter()
        .map(|&s| {
            let rgba = icon_rgba(s);
            let mask_row = s.div_ceil(32) * 4;
            let mut v = Vec::new();
            for n in [40u32, s, s * 2] {
                v.extend_from_slice(&n.to_le_bytes());
            }
            v.extend_from_slice(&1u16.to_le_bytes());
            v.extend_from_slice(&32u16.to_le_bytes());
            v.extend_from_slice(&0u32.to_le_bytes());
            v.extend_from_slice(&(s * s * 4 + mask_row * s).to_le_bytes());
            v.extend_from_slice(&[0u8; 16]);
            // Рядки знизу догори, BGRA.
            for y in (0..s).rev() {
                for x in 0..s {
                    let i = ((y * s + x) * 4) as usize;
                    v.extend_from_slice(&[rgba[i + 2], rgba[i + 1], rgba[i], rgba[i + 3]]);
                }
            }
            v.extend(std::iter::repeat_n(0u8, (mask_row * s) as usize));
            v
        })
        .collect();
    let mut out = Vec::new();
    out.extend_from_slice(&[0, 0, 1, 0]);
    out.extend_from_slice(&(sizes.len() as u16).to_le_bytes());
    let mut offset = 6 + 16 * sizes.len() as u32;
    for (&s, img) in sizes.iter().zip(&images) {
        let b = if s >= 256 { 0 } else { s as u8 };
        out.extend_from_slice(&[b, b, 0, 0]);
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&32u16.to_le_bytes());
        out.extend_from_slice(&(img.len() as u32).to_le_bytes());
        out.extend_from_slice(&offset.to_le_bytes());
        offset += img.len() as u32;
    }
    for img in images {
        out.extend(img);
    }
    out
}
