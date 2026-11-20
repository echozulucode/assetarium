//! WP-73 (contract v5 §19.25.8 item 2): DXF lines are `max(1, round(max_side / 512))` px wide.
//! Synthetic drawing only.

use asset_render::{drawing, Raster};

/// A 100 x 100 square outline and one horizontal line across the middle (y = 50).
fn drawing_text() -> Vec<u8> {
    let mut s = String::from("  0\nSECTION\n  2\nENTITIES\n");
    let mut line = |a: (f64, f64), b: (f64, f64)| {
        s.push_str(&format!(
            "  0\nLINE\n  8\n0\n 10\n{}\n 20\n{}\n 30\n0\n 11\n{}\n 21\n{}\n 31\n0\n",
            a.0, a.1, b.0, b.1
        ));
    };
    line((0.0, 0.0), (100.0, 0.0));
    line((100.0, 0.0), (100.0, 100.0));
    line((100.0, 100.0), (0.0, 100.0));
    line((0.0, 100.0), (0.0, 0.0));
    line((0.0, 50.0), (100.0, 50.0));
    s.push_str("  0\nENDSEC\n  0\nEOF\n");
    s.into_bytes()
}

/// Ink across the middle line in column `x`: the summed alpha of the rows between 25 % and 75 %
/// of the height (the outline is far from there), in pixels.
fn ink_across(r: &Raster, x: u32) -> f64 {
    (r.height / 4..r.height * 3 / 4)
        .map(|y| f64::from(r.rgba[((y * r.width + x) * 4 + 3) as usize]) / 255.0)
        .sum()
}

/// Rows of column `x` (same range) with any ink.
fn rows_touched(r: &Raster, x: u32) -> usize {
    (r.height / 4..r.height * 3 / 4)
        .filter(|y| r.rgba[((y * r.width + x) * 4 + 3) as usize] > 0)
        .count()
}

#[test]
fn width_rule() {
    for (side, w) in [
        (64, 1),
        (128, 1),
        (256, 1),
        (512, 1),
        (767, 1),
        (768, 2),
        (1024, 2),
        (2048, 4),
    ] {
        assert_eq!(drawing::line_width(side), w, "{side}");
    }
}

#[test]
fn a_1024_view_draws_about_two_pixels_and_thumbnails_one() {
    let dxf = drawing_text();
    for (side, want) in [
        (1024u32, 2.0f64),
        (2048, 4.0),
        (512, 1.0),
        (256, 1.0),
        (64, 1.0),
    ] {
        let r = drawing::render_dxf(&dxf, side).unwrap();
        assert_eq!((r.width, r.height), (side, side), "{side}");
        for x in [r.width / 3, r.width / 2, r.width * 2 / 3] {
            let ink = ink_across(&r, x);
            assert!(
                (ink - want).abs() <= 0.15,
                "{side}: column {x} has {ink:.2} px of ink, want about {want}"
            );
            assert!(
                rows_touched(&r, x) <= want as usize + 1,
                "{side}: column {x} touches {} rows",
                rows_touched(&r, x)
            );
        }
    }
}

#[test]
fn outline_stays_inside_the_raster_at_view_sizes() {
    let dxf = drawing_text();
    for side in [1024u32, 2048] {
        let r = drawing::render_dxf(&dxf, side).unwrap();
        let w = drawing::line_width(side);
        // The left edge's band is fully inside: column 0 .. w carries the whole width.
        let y = r.height / 3;
        let ink: f64 = (0..w + 2)
            .map(|x| f64::from(r.rgba[((y * r.width + x) * 4 + 3) as usize]) / 255.0)
            .sum();
        assert!(
            (ink - f64::from(w)).abs() <= 0.15,
            "{side}: left edge has {ink:.2} px, want {w}"
        );
    }
}

/// Thumbnails are exactly the 1 px drawing they were before WP-73 (same cache keys, same
/// pixels): a 1 px horizontal line puts its whole ink in one or two rows.
#[test]
fn thumbnails_keep_the_thin_line() {
    let r = drawing::render_dxf(&drawing_text(), 512).unwrap();
    let x = r.width / 2;
    assert!(rows_touched(&r, x) <= 2);
}
