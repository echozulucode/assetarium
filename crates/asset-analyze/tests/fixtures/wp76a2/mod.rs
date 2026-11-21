//! Synthetic WP-76A2 fixtures (contract v5 §19.26.4-§19.26.7): SWF timelines and morph shapes,
//! ZWS twins, TMX projections and binary DXF twins. Generated here, nothing copied. Shared by the
//! `asset-analyze` and `asset-render` WP-76A2 tests (`#[path]`); uses std, swf, flate2,
//! lzma-rs and image (through the WP-72 fixtures).
#![allow(dead_code)]

use std::io::Read;

use swf::*;

// ------------------------------------------------------------------ SWF

pub fn rgba(c: [u8; 4]) -> Color {
    Color {
        r: c[0],
        g: c[1],
        b: c[2],
        a: c[3],
    }
}

fn tw(px: f64) -> Twips {
    Twips::from_pixels(px)
}

fn rect_px(x0: f64, y0: f64, x1: f64, y1: f64) -> Rectangle<Twips> {
    Rectangle {
        x_min: tw(x0),
        x_max: tw(x1),
        y_min: tw(y0),
        y_max: tw(y1),
    }
}

/// A closed rectangle path at (x, y), `w` x `h`, filled with fill style 1.
pub fn rect_records(x: f64, y: f64, w: f64, h: f64) -> Vec<ShapeRecord> {
    let e = |dx: f64, dy: f64| ShapeRecord::StraightEdge {
        delta: PointDelta::new(tw(dx), tw(dy)),
    };
    vec![
        ShapeRecord::StyleChange(Box::new(StyleChangeData {
            move_to: Some(Point::new(tw(x), tw(y))),
            fill_style_0: None,
            fill_style_1: Some(1),
            line_style: None,
            new_styles: None,
        })),
        e(w, 0.0),
        e(0.0, h),
        e(-w, 0.0),
        e(0.0, -h),
    ]
}

/// A 10 x 10 px square at the origin in `c`.
pub fn square(id: u16, c: [u8; 4]) -> Tag<'static> {
    Tag::DefineShape(Box::new(Shape {
        version: 3,
        id,
        shape_bounds: rect_px(0.0, 0.0, 10.0, 10.0),
        edge_bounds: rect_px(0.0, 0.0, 10.0, 10.0),
        flags: ShapeFlag::empty(),
        styles: ShapeStyles {
            fill_styles: vec![FillStyle::Color(rgba(c))],
            line_styles: vec![],
        },
        shape: rect_records(0.0, 0.0, 10.0, 10.0),
    }))
}

pub fn at(x: f64, y: f64) -> Matrix {
    Matrix {
        tx: tw(x),
        ty: tw(y),
        ..Matrix::IDENTITY
    }
}

/// A PlaceObject2 (version 2) or PlaceObject3 (`version` 3).
pub fn place(
    version: u8,
    action: PlaceObjectAction,
    depth: u16,
    matrix: Option<Matrix>,
    cx: Option<ColorTransform>,
    ratio: Option<u16>,
) -> Tag<'static> {
    Tag::PlaceObject(Box::new(PlaceObject {
        version,
        action,
        depth,
        matrix,
        color_transform: cx,
        ratio,
        name: None,
        clip_depth: None,
        class_name: None,
        filters: None,
        background_color: None,
        blend_mode: None,
        clip_actions: None,
        has_image: false,
        is_bitmap_cached: None,
        is_visible: None,
        amf_data: None,
    }))
}

pub fn write(tags: &[Tag<'_>], frames: u16, rate: f32, compression: Compression) -> Vec<u8> {
    let header = Header {
        compression,
        version: 10,
        stage_size: rect_px(0.0, 0.0, 100.0, 100.0),
        frame_rate: Fixed8::from_f32(rate),
        num_frames: frames,
    };
    let mut out = Vec::new();
    write_swf(&header, tags, &mut out).unwrap();
    out
}

pub const YELLOW: [u8; 4] = [255, 255, 0, 255];

/// Ten frames on a 100 x 100 stage (all squares 10 x 10):
/// - depth 1: red A at (5 f, 0) in frame f (PlaceObject2 Modify each frame);
/// - depth 2: green B at (0, 20), removed (RemoveObject2) at frame 6;
/// - depth 3: blue C at (20, 20), replaced by yellow D at frame 8 (matrix kept);
/// - depth 4: a 3-frame sprite (red, green, blue square) placed at (40, 20) at frame 2;
/// - depth 5: a white square at (60, 20) with an alpha multiplier of 0.5 (PlaceObject3).
pub fn ten_frames(compression: Compression) -> Vec<u8> {
    use PlaceObjectAction::{Modify, Place, Replace};
    let sprite = Tag::DefineSprite(Sprite {
        id: 20,
        num_frames: 3,
        tags: vec![
            place(2, Place(10), 1, Some(Matrix::IDENTITY), None, None),
            Tag::ShowFrame,
            place(2, Replace(11), 1, None, None, None),
            Tag::ShowFrame,
            place(2, Replace(12), 1, None, None, None),
            Tag::ShowFrame,
        ],
    });
    let half = ColorTransform {
        a_multiply: Fixed8::from_f32(0.5),
        ..ColorTransform::IDENTITY
    };
    let mut tags = vec![
        square(1, [255, 0, 0, 255]),
        square(2, [0, 255, 0, 255]),
        square(3, [0, 0, 255, 255]),
        square(4, YELLOW),
        square(5, [255, 255, 255, 255]),
        square(10, [255, 0, 0, 255]),
        square(11, [0, 255, 0, 255]),
        square(12, [0, 0, 255, 255]),
        sprite,
        place(2, Place(1), 1, Some(at(5.0, 0.0)), None, None),
        place(2, Place(2), 2, Some(at(0.0, 20.0)), None, None),
        place(2, Place(3), 3, Some(at(20.0, 20.0)), None, None),
        place(3, Place(5), 5, Some(at(60.0, 20.0)), Some(half), None),
        Tag::ShowFrame,
    ];
    for f in 2..=10u16 {
        tags.push(place(
            2,
            Modify,
            1,
            Some(at(5.0 * f64::from(f), 0.0)),
            None,
            None,
        ));
        if f == 2 {
            tags.push(place(2, Place(20), 4, Some(at(40.0, 20.0)), None, None));
        }
        if f == 6 {
            tags.push(Tag::RemoveObject(RemoveObject {
                depth: 2,
                character_id: None,
            }));
        }
        if f == 8 {
            tags.push(place(2, Replace(4), 3, None, None, None));
        }
        tags.push(Tag::ShowFrame);
    }
    write(&tags, 10, 24.0, compression)
}

/// A morph shape from a red square (0..50) to a blue square (50..100), at ratio 0, 32768 and
/// 65535 in frames 1, 2 and 3.
pub fn morph() -> Vec<u8> {
    use PlaceObjectAction::{Modify, Place};
    let end_records = {
        let mut r = rect_records(50.0, 50.0, 50.0, 50.0);
        if let ShapeRecord::StyleChange(sc) = &mut r[0] {
            sc.fill_style_1 = None;
        }
        r
    };
    let m = Tag::DefineMorphShape(Box::new(DefineMorphShape {
        version: 1,
        id: 1,
        flags: DefineMorphShapeFlag::empty(),
        start: MorphShape {
            shape_bounds: rect_px(0.0, 0.0, 50.0, 50.0),
            edge_bounds: rect_px(0.0, 0.0, 50.0, 50.0),
            fill_styles: vec![FillStyle::Color(rgba([255, 0, 0, 255]))],
            line_styles: vec![],
            shape: rect_records(0.0, 0.0, 50.0, 50.0),
        },
        end: MorphShape {
            shape_bounds: rect_px(50.0, 50.0, 100.0, 100.0),
            edge_bounds: rect_px(50.0, 50.0, 100.0, 100.0),
            fill_styles: vec![FillStyle::Color(rgba([0, 0, 255, 255]))],
            line_styles: vec![],
            shape: end_records,
        },
    }));
    let tags = vec![
        m,
        place(2, Place(1), 1, Some(Matrix::IDENTITY), None, Some(0)),
        Tag::ShowFrame,
        place(2, Modify, 1, None, None, Some(32768)),
        Tag::ShowFrame,
        place(2, Modify, 1, None, None, Some(65535)),
        Tag::ShowFrame,
    ];
    write(&tags, 3, 24.0, Compression::None)
}

/// `n` empty frames at header rate `rate`.
pub fn empty_frames(n: u32, rate: f32) -> Vec<u8> {
    let mut tags = vec![
        square(1, [255, 0, 0, 255]),
        place(
            2,
            PlaceObjectAction::Place(1),
            1,
            Some(Matrix::IDENTITY),
            None,
            None,
        ),
    ];
    for _ in 0..n {
        tags.push(Tag::ShowFrame);
    }
    write(&tags, n.min(65535) as u16, rate, Compression::None)
}

/// The same movie as an LZMA (`ZWS`) file: the body compressed with `lzma_rs::lzma_compress`
/// and laid out as Flash writes it (properties, no size field).
pub fn as_zws(swf: &[u8]) -> Vec<u8> {
    let body: Vec<u8> = match &swf[..3] {
        b"CWS" => {
            let mut v = Vec::new();
            flate2::read::ZlibDecoder::new(&swf[8..])
                .read_to_end(&mut v)
                .unwrap();
            v
        }
        _ => swf[8..].to_vec(),
    };
    let mut lz = Vec::new();
    lzma_rs::lzma_compress(&mut &body[..], &mut lz).unwrap();
    // 5 property bytes, 8-byte size (dropped), then the stream
    let mut props_stream = lz[..5].to_vec();
    props_stream.extend(&lz[13..]);
    let mut v = b"ZWS".to_vec();
    v.push(swf[3]);
    v.extend(((body.len() + 8) as u32).to_le_bytes());
    v.extend(((props_stream.len() - 5) as u32).to_le_bytes());
    v.extend(props_stream);
    v
}

// ------------------------------------------------------------------ TMX

pub const PALETTE: [[u8; 4]; 9] = [
    [255, 0, 0, 255],
    [0, 255, 0, 255],
    [0, 0, 255, 255],
    [255, 255, 0, 255],
    [255, 0, 255, 255],
    [0, 255, 255, 255],
    [255, 128, 0, 255],
    [128, 0, 255, 255],
    [255, 255, 255, 255],
];

/// A tileset image of `n` tiles `w` x `h` stacked vertically (columns 1), tile i in
/// `PALETTE[i]`; `diamond` keeps only the inscribed diamond opaque.
pub fn tiles_png(n: u32, w: u32, h: u32, diamond: bool) -> Vec<u8> {
    super::fx::png(w, h * n, |x, y| {
        let (i, ly) = (y / h, y % h);
        if diamond {
            let dx = (f64::from(x) + 0.5 - f64::from(w) / 2.0).abs() / (f64::from(w) / 2.0);
            let dy = (f64::from(ly) + 0.5 - f64::from(h) / 2.0).abs() / (f64::from(h) / 2.0);
            if dx + dy > 1.0 {
                return [0, 0, 0, 0];
            }
        }
        PALETTE[i as usize]
    })
}

/// A map with one embedded tileset (`t.png`, `tile_w` x `tile_h`, `count` tiles, one column),
/// `map_attrs` on `<map>`, `extra` inside the tileset, and `layers` as written.
pub fn tmx_map(
    map_attrs: &str,
    tile: (u32, u32),
    count: u32,
    extra: &str,
    layers: &str,
) -> Vec<u8> {
    format!(
        r#"<map version="1.10" {map_attrs}><tileset firstgid="1" name="t" tilewidth="{w}" tileheight="{h}" tilecount="{count}" columns="1">{extra}<image source="t.png"/></tileset>{layers}</map>"#,
        w = tile.0,
        h = tile.1,
    )
    .into_bytes()
}

/// A CSV tile layer.
pub fn csv_layer(w: u32, h: u32, gids: &[u32], attrs: &str) -> String {
    let csv: Vec<String> = gids.iter().map(|g| g.to_string()).collect();
    format!(
        r#"<layer name="l" width="{w}" height="{h}" {attrs}><data encoding="csv">{}</data></layer>"#,
        csv.join(",")
    )
}

// ------------------------------------------------------------------ DXF

/// How a group code's value is stored in a binary DXF (the ASCII type ranges, written out
/// independently of the parser).
fn dxf_kind(code: i32) -> char {
    match code {
        0..=9
        | 100..=102
        | 105
        | 300..=309
        | 320..=369
        | 390..=399
        | 410..=419
        | 430..=439
        | 470..=481
        | 999
        | 1000..=1003
        | 1005..=1009 => 's',
        10..=59 | 110..=149 | 210..=239 | 460..=469 | 1010..=1059 => 'f',
        60..=79 | 170..=179 | 270..=289 | 370..=389 | 400..=409 | 1060..=1070 => 'h',
        90..=99 | 420..=429 | 440..=459 | 1071 => 'i',
        160..=169 => 'l',
        290..=299 => 'b',
        _ => panic!("code {code}"),
    }
}

/// An ASCII DXF rewritten as binary: `width` 2 (R2000, 2-byte codes) or 1 (R12, 1-byte codes,
/// 255 + u16 for codes past 254).
pub fn dxf_to_binary(ascii: &[u8], width: u8) -> Vec<u8> {
    let text = String::from_utf8(ascii.to_vec()).unwrap();
    let lines: Vec<&str> = text.lines().collect();
    let mut v = b"AutoCAD Binary DXF\r\n\x1a\0".to_vec();
    for p in lines.chunks(2) {
        let code: i32 = p[0].trim().parse().unwrap();
        let val = p[1].trim();
        if width == 2 {
            v.extend((code as u16).to_le_bytes());
        } else if code < 255 {
            v.push(code as u8);
        } else {
            v.push(255);
            v.extend((code as u16).to_le_bytes());
        }
        match dxf_kind(code) {
            's' => {
                v.extend(val.as_bytes());
                v.push(0);
            }
            'f' => v.extend(val.parse::<f64>().unwrap().to_le_bytes()),
            'h' => v.extend(val.parse::<i16>().unwrap().to_le_bytes()),
            'i' => v.extend(val.parse::<i32>().unwrap().to_le_bytes()),
            'l' => v.extend(val.parse::<i64>().unwrap().to_le_bytes()),
            _ => v.push(val.parse::<u8>().unwrap()),
        }
    }
    v
}

/// The WP-72 drawing with an extended-data 1071 pair (255-escaped in R12) on its red line.
pub fn dxf_drawing_1071() -> Vec<u8> {
    let s = String::from_utf8(super::fx::dxf_drawing()).unwrap();
    let marker = " 11\r\n100\r\n 21\r\n0\r\n";
    assert!(s.contains(marker));
    s.replacen(marker, &format!("{marker}1071\r\n123456\r\n"), 1)
        .into_bytes()
}
