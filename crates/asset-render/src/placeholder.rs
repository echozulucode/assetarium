//! Placeholder thumbnails (§19.3.4): a neutral tile with a media pictogram and a badge (`FBX`,
//! `WAV`, `ZIP`, `ERR`). Used for FBX-only models, sources, documents, archives and every failed
//! render. Deterministic; cached under the key `ph:<media>:<badge>`. Owner: WP-42.

use crate::glyphs::{draw_text, text_height, text_width};
use crate::Raster;

const INK: [u8; 4] = [196, 202, 212, 255];

pub fn placeholder(media: &str, badge: &str, size: u32) -> Raster {
    let s = size.max(16);
    let si = s as i32;
    let mut r = Raster::new(s, s);
    let is_err = badge.eq_ignore_ascii_case("ERR");
    let (bg, edge, ink) = if is_err {
        ([74, 40, 40, 255], [150, 80, 80, 255], [236, 170, 170, 255])
    } else {
        ([48, 52, 60, 255], [84, 90, 102, 255], INK)
    };
    r.fill_rect(0, 0, si, si, edge);
    let b = (si / 32).max(1);
    r.fill_rect(b, b, si - 2 * b, si - 2 * b, bg);

    // Pictogram in the upper ~60 % of the tile.
    let cx = si / 2;
    let cy = si * 9 / 20;
    let u = (si / 8).max(2); // pictogram unit
    match media {
        "model" => {
            // Isometric cube: a hexagon split into a light top and two darker sides.
            let k = u * 2;
            let shade = |f: u32| {
                [
                    (ink[0] as u32 * f / 100) as u8,
                    (ink[1] as u32 * f / 100) as u8,
                    (ink[2] as u32 * f / 100) as u8,
                    255,
                ]
            };
            for dy in -k..=k {
                for dx in -k..=k {
                    // hexagon with vertices at (0,-k), (k*.87,-k/2), (k*.87,k/2), (0,k), ...
                    let ax = dx.abs() * 100;
                    let inside = ax <= k * 87 && dy.abs() * 100 <= k * 100 - ax * 577 / 1000;
                    if !inside {
                        continue;
                    }
                    let top = dy < 0 && (-dy) * 100 >= ax * 577 / 1000;
                    let col = if top {
                        ink
                    } else if dx < 0 {
                        shade(60)
                    } else {
                        shade(80)
                    };
                    r.put(cx + dx, cy + dy, col);
                }
            }
        }
        "image" => {
            let (w, h) = (u * 5, u * 4);
            r.fill_rect(cx - w / 2, cy - h / 2, w, h, ink);
            r.fill_rect(cx - w / 2 + b, cy - h / 2 + b, w - 2 * b, h - 2 * b, bg);
            // sun and mountain
            r.fill_rect(cx + w / 6, cy - h / 3, u / 2 + 1, u / 2 + 1, ink);
            for i in 0..(h / 2) {
                let half = i;
                r.fill_rect(
                    cx - w / 4 - half,
                    cy + h / 2 - b - 1 - i,
                    2 * half + 1,
                    1,
                    ink,
                );
            }
        }
        "audio" => {
            let bars = [1, 2, 4, 3, 5, 3, 2, 4, 1];
            let bw = (u / 2).max(1);
            let total = bars.len() as i32 * bw * 2;
            for (i, v) in bars.iter().enumerate() {
                let hh = v * u / 2 + 1;
                r.fill_rect(cx - total / 2 + i as i32 * bw * 2, cy - hh, bw, hh * 2, ink);
            }
        }
        "font" => {
            let sc = ((u * 4) / 7).max(1) as u32;
            let tw = text_width("AA", sc) as i32;
            draw_text(
                &mut r,
                cx - tw / 2,
                cy - (text_height(sc) as i32) / 2,
                sc,
                ink,
                "AA",
            );
        }
        "document" | "source" => {
            let (w, h) = (u * 3, u * 4);
            r.fill_rect(cx - w / 2, cy - h / 2, w, h, ink);
            for i in 0..4 {
                r.fill_rect(
                    cx - w / 2 + u / 2,
                    cy - h / 2 + u / 2 + i * (u * 3 / 4).max(2),
                    w - u,
                    (u / 4).max(1),
                    bg,
                );
            }
        }
        "archive" => {
            let (w, h) = (u * 4, u * 3);
            r.fill_rect(cx - w / 2, cy - h / 2, w, h, ink);
            r.fill_rect(cx - w / 2, cy - h / 2, w, (u / 2).max(2), edge);
            r.fill_rect(cx - (u / 4).max(1), cy - h / 2, (u / 2).max(2), h, bg);
        }
        _ => {
            // generic: ring
            let rad = u * 2;
            for dy in -rad..=rad {
                for dx in -rad..=rad {
                    let d2 = dx * dx + dy * dy;
                    if d2 <= rad * rad && d2 >= (rad - b - 1) * (rad - b - 1) {
                        r.put(cx + dx, cy + dy, ink);
                    }
                }
            }
        }
    }

    // Badge text, largest integer scale that fits 80 % of the width and a fifth of the height.
    let badge = if badge.is_empty() { "?" } else { badge };
    let mut sc = 1u32;
    while text_width(badge, sc + 1) as i32 <= si * 4 / 5 && text_height(sc + 1) as i32 <= si / 5 {
        sc += 1;
    }
    let tw = text_width(badge, sc) as i32;
    let ty = si * 3 / 4 - text_height(sc) as i32 / 2;
    draw_text(&mut r, (si - tw) / 2, ty, sc, ink, badge);
    r
}
