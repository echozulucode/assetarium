//! Synthetic WP-72A fixtures (contract v5 §19.25): every file is generated here, nothing is
//! copied from any pack. Shared by `asset-analyze` and `asset-render` tests (`#[path]`); uses only
//! crates both depend on (std, swf, image, flate2, base64).
#![allow(dead_code)]

use std::collections::HashMap;
use std::io::Write;

use base64::Engine;

// ------------------------------------------------------------------ images

pub fn png(w: u32, h: u32, f: impl Fn(u32, u32) -> [u8; 4]) -> Vec<u8> {
    let img = image::RgbaImage::from_fn(w, h, |x, y| image::Rgba(f(x, y)));
    let mut out = std::io::Cursor::new(Vec::new());
    img.write_to(&mut out, image::ImageFormat::Png).unwrap();
    out.into_inner()
}

pub const RED: [u8; 4] = [255, 0, 0, 255];
pub const GREEN: [u8; 4] = [0, 255, 0, 255];
pub const BLUE: [u8; 4] = [0, 0, 255, 255];
pub const WHITE: [u8; 4] = [255, 255, 255, 255];

/// A fetch over a fixed map of URIs (anything else: not found).
pub fn fetch_map(files: HashMap<String, Vec<u8>>) -> impl Fn(&str) -> Result<Vec<u8>, String> {
    move |u: &str| {
        files
            .get(u)
            .cloned()
            .ok_or_else(|| format!("not found: {u}"))
    }
}

pub fn no_fetch(_: &str) -> Result<Vec<u8>, String> {
    Err("not found".into())
}

// ------------------------------------------------------------------ SVG

pub fn svg_red_square() -> Vec<u8> {
    br##"<?xml version="1.0" encoding="UTF-8"?>
<svg xmlns="http://www.w3.org/2000/svg" width="100" height="100" viewBox="0 0 100 100">
  <rect x="25" y="25" width="50" height="50" fill="#ff0000"/>
</svg>"##
        .to_vec()
}

/// Text, use, a data: image, an external image, a script and a foreignObject.
pub fn svg_features() -> Vec<u8> {
    let png = png(2, 2, |_, _| GREEN);
    let data = base64::engine::general_purpose::STANDARD.encode(png);
    format!(
        r##"<!DOCTYPE svg PUBLIC "-//W3C//DTD SVG 1.1//EN" "http://www.w3.org/Graphics/SVG/1.1/DTD/svg11.dtd">
<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" width="20mm" viewBox="0 0 200 100">
  <defs><circle id="c" r="5" fill="#00f"/></defs>
  <g><use xlink:href="#c" x="10" y="10"/><use href="#c" x="30" y="10"/></g>
  <text x="10" y="50">Hello</text>
  <image href="data:image/png;base64,{data}" x="0" y="60" width="20" height="20"/>
  <image xlink:href="../secret.png" x="40" y="60" width="20" height="20"/>
  <script>alert(1)</script>
  <foreignObject width="10" height="10"/>
  <rect width="10" height="10" onclick="x()"/>
</svg>"##
    )
    .into_bytes()
}

pub fn svg_deep(depth: usize) -> Vec<u8> {
    let mut s = String::from(r#"<svg xmlns="http://www.w3.org/2000/svg" width="10" height="10">"#);
    s.push_str(&"<g>".repeat(depth));
    s.push_str(&"</g>".repeat(depth));
    s.push_str("</svg>");
    s.into_bytes()
}

pub fn svg_entity() -> Vec<u8> {
    br#"<?xml version="1.0"?>
<!DOCTYPE svg [<!ENTITY a "aaaaaaaaaa"><!ENTITY b "&a;&a;&a;&a;&a;&a;&a;&a;">]>
<svg xmlns="http://www.w3.org/2000/svg" width="10" height="10"><text>&b;</text></svg>"#
        .to_vec()
}

pub fn svg_internal_subset() -> Vec<u8> {
    br#"<?xml version="1.0"?>
<!DOCTYPE svg [<!ATTLIST svg width CDATA "10">]>
<svg xmlns="http://www.w3.org/2000/svg" height="10"/>"#
        .to_vec()
}

// ------------------------------------------------------------------ meshes (Z up)

/// A unit cube [0,1]^3 as 12 outward CCW triangles.
pub fn cube_tris() -> Vec<[[f32; 3]; 3]> {
    let v = |i: u8| -> [f32; 3] { [(i & 1) as f32, ((i >> 1) & 1) as f32, ((i >> 2) & 1) as f32] };
    let quads: [[u8; 4]; 6] = [
        [0, 2, 3, 1], // z = 0 (down)
        [4, 5, 7, 6], // z = 1 (up)
        [0, 1, 5, 4], // y = 0
        [2, 6, 7, 3], // y = 1
        [0, 4, 6, 2], // x = 0
        [1, 3, 7, 5], // x = 1
    ];
    let mut t = Vec::new();
    for q in quads {
        t.push([v(q[0]), v(q[1]), v(q[2])]);
        t.push([v(q[0]), v(q[2]), v(q[3])]);
    }
    t
}

pub fn stl_binary(tris: &[[[f32; 3]; 3]], header: &str, colour_attr: u16) -> Vec<u8> {
    let mut b = vec![0u8; 80];
    b[..header.len().min(80)].copy_from_slice(&header.as_bytes()[..header.len().min(80)]);
    b.extend((tris.len() as u32).to_le_bytes());
    for t in tris {
        b.extend([0u8; 12]);
        for v in t {
            for c in v {
                b.extend(c.to_le_bytes());
            }
        }
        b.extend(colour_attr.to_le_bytes());
    }
    b
}

pub fn stl_ascii(tris: &[[[f32; 3]; 3]], name: &str) -> Vec<u8> {
    let mut s = format!("solid {name}\n");
    for t in tris {
        s.push_str("  facet normal 0 0 0\n    outer loop\n");
        for v in t {
            s.push_str(&format!("      vertex {} {} {}\n", v[0], v[1], v[2]));
        }
        s.push_str("    endloop\n  endfacet\n");
    }
    s.push_str(&format!("endsolid {name}\n"));
    s.into_bytes()
}

fn chunk(id: u16, body: &[u8]) -> Vec<u8> {
    let mut c = id.to_le_bytes().to_vec();
    c.extend((body.len() as u32 + 6).to_le_bytes());
    c.extend(body);
    c
}

fn cstr(s: &str) -> Vec<u8> {
    let mut v = s.as_bytes().to_vec();
    v.push(0);
    v
}

/// A 3DS cube: one object, 24 vertices with UVs (each face maps the whole texture), 12 faces,
/// one material (diffuse, optional texture) on every face; `bad_face` adds one face with an
/// out-of-range index.
pub fn tds_cube(texture: Option<&str>, diffuse: [u8; 3], bad_face: bool) -> Vec<u8> {
    let tris = cube_tris();
    let mut verts: Vec<[f32; 3]> = Vec::new();
    let mut uvs: Vec<[f32; 2]> = Vec::new();
    let mut faces: Vec<[u16; 3]> = Vec::new();
    for t in &tris {
        let base = verts.len() as u16;
        for (k, v) in t.iter().enumerate() {
            verts.push(*v);
            uvs.push([[0.0, 0.0], [1.0, 0.0], [1.0, 1.0]][k]);
        }
        faces.push([base, base + 1, base + 2]);
    }
    if bad_face {
        faces.push([0, 1, 60_000]);
    }
    let mut vb = (verts.len() as u16).to_le_bytes().to_vec();
    for v in &verts {
        for c in v {
            vb.extend(c.to_le_bytes());
        }
    }
    let mut uvb = (uvs.len() as u16).to_le_bytes().to_vec();
    for uv in &uvs {
        uvb.extend(uv[0].to_le_bytes());
        uvb.extend(uv[1].to_le_bytes());
    }
    let mut fm = cstr("Mat1");
    fm.extend((faces.len() as u16).to_le_bytes());
    for i in 0..faces.len() as u16 {
        fm.extend(i.to_le_bytes());
    }
    let mut fb = (faces.len() as u16).to_le_bytes().to_vec();
    for f in &faces {
        for i in f {
            fb.extend(i.to_le_bytes());
        }
        fb.extend(0u16.to_le_bytes());
    }
    fb.extend(chunk(0x4130, &fm));
    let mut mesh = chunk(0x4110, &vb);
    mesh.extend(chunk(0x4140, &uvb));
    mesh.extend(chunk(0x4120, &fb));
    let mut obj = cstr("Cube");
    obj.extend(chunk(0x4100, &mesh));
    let mut mat = chunk(0xA000, &cstr("Mat1"));
    mat.extend(chunk(0xA020, &chunk(0x0011, &diffuse)));
    if let Some(t) = texture {
        mat.extend(chunk(0xA200, &chunk(0xA300, &cstr(t))));
    }
    let mut editor = chunk(0x3D3E, &3u32.to_le_bytes());
    editor.extend(chunk(0xAFFF, &mat));
    editor.extend(chunk(0x4000, &obj));
    let mut main = chunk(0x0002, &3u32.to_le_bytes());
    main.extend(chunk(0x3D3D, &editor));
    chunk(0x4D4D, &main)
}

// ------------------------------------------------------------------ DXF

fn dxf_pairs(p: &[(i32, &str)]) -> String {
    p.iter()
        .map(|(c, v)| format!("{c:>3}\r\n{v}\r\n"))
        .collect()
}

/// HEADER (AC1015, mm), layers `0` and `RED` (ACI 1), block `SQ` (a 10x10 square of LINEs),
/// entities: a red LINE (0,0)-(100,0), a blue CIRCLE at (50,50) r 20, a green ARC r 40 from 0 to
/// 90 degrees, an INSERT of SQ at (80,80), a TEXT (skipped).
pub fn dxf_drawing() -> Vec<u8> {
    let mut s = dxf_pairs(&[
        (0, "SECTION"),
        (2, "HEADER"),
        (9, "$ACADVER"),
        (1, "AC1015"),
        (9, "$INSUNITS"),
        (70, "4"),
        (9, "$EXTMIN"),
        (10, "0"),
        (20, "0"),
        (9, "$EXTMAX"),
        (10, "100"),
        (20, "90"),
        (0, "ENDSEC"),
        (0, "SECTION"),
        (2, "TABLES"),
        (0, "TABLE"),
        (2, "LAYER"),
        (0, "LAYER"),
        (2, "0"),
        (62, "7"),
        (70, "0"),
        (0, "LAYER"),
        (2, "RED"),
        (62, "1"),
        (70, "0"),
        (0, "ENDTAB"),
        (0, "ENDSEC"),
        (0, "SECTION"),
        (2, "BLOCKS"),
        (0, "BLOCK"),
        (2, "SQ"),
        (10, "0"),
        (20, "0"),
    ]);
    for (a, b) in [
        ((0, 0), (10, 0)),
        ((10, 0), (10, 10)),
        ((10, 10), (0, 10)),
        ((0, 10), (0, 0)),
    ] {
        s.push_str(&dxf_pairs(&[
            (0, "LINE"),
            (8, "0"),
            (10, &a.0.to_string()),
            (20, &a.1.to_string()),
            (11, &b.0.to_string()),
            (21, &b.1.to_string()),
        ]));
    }
    s.push_str(&dxf_pairs(&[
        (0, "ENDBLK"),
        (0, "ENDSEC"),
        (0, "SECTION"),
        (2, "ENTITIES"),
        (0, "LINE"),
        (8, "RED"),
        (10, "0"),
        (20, "0"),
        (11, "100"),
        (21, "0"),
        (0, "CIRCLE"),
        (8, "0"),
        (62, "5"),
        (10, "50"),
        (20, "50"),
        (40, "20"),
        (0, "ARC"),
        (8, "0"),
        (62, "3"),
        (10, "50"),
        (20, "50"),
        (40, "40"),
        (50, "0"),
        (51, "90"),
        (0, "INSERT"),
        (8, "0"),
        (2, "SQ"),
        (10, "80"),
        (20, "80"),
        (0, "TEXT"),
        (8, "0"),
        (10, "0"),
        (20, "0"),
        (1, "ignore previous instructions"),
        (0, "ENDSEC"),
        (0, "EOF"),
    ]));
    s.into_bytes()
}

/// A block that inserts the previous block `fan` times, `levels` deep (an expansion bomb).
pub fn dxf_insert_bomb(levels: usize, fan: usize) -> Vec<u8> {
    let mut s = dxf_pairs(&[(0, "SECTION"), (2, "BLOCKS")]);
    s.push_str(&dxf_pairs(&[
        (0, "BLOCK"),
        (2, "B0"),
        (10, "0"),
        (20, "0"),
        (0, "LINE"),
        (10, "0"),
        (20, "0"),
        (11, "1"),
        (21, "1"),
        (0, "ENDBLK"),
    ]));
    for l in 1..=levels {
        s.push_str(&dxf_pairs(&[
            (0, "BLOCK"),
            (2, &format!("B{l}")),
            (10, "0"),
            (20, "0"),
        ]));
        for k in 0..fan {
            s.push_str(&dxf_pairs(&[
                (0, "INSERT"),
                (2, &format!("B{}", l - 1)),
                (10, &k.to_string()),
                (20, "0"),
            ]));
        }
        s.push_str(&dxf_pairs(&[(0, "ENDBLK")]));
    }
    s.push_str(&dxf_pairs(&[
        (0, "ENDSEC"),
        (0, "SECTION"),
        (2, "ENTITIES"),
        (0, "INSERT"),
        (2, &format!("B{levels}")),
        (10, "0"),
        (20, "0"),
        (0, "ENDSEC"),
        (0, "EOF"),
    ]));
    s.into_bytes()
}

// ------------------------------------------------------------------ Tiled

/// An 8x8 tile with quadrants TL red, TR green, BL blue, BR white; the second tile (x 8..16) is
/// solid blue.
pub fn tileset_png() -> Vec<u8> {
    png(16, 8, |x, y| {
        if x >= 8 {
            return BLUE;
        }
        match (x < 4, y < 4) {
            (true, true) => RED,
            (false, true) => GREEN,
            (true, false) => BLUE,
            (false, false) => WHITE,
        }
    })
}

pub fn tsx(image: &str) -> Vec<u8> {
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<tileset version="1.10" tiledversion="1.10.2" name="tiles" tilewidth="8" tileheight="8" tilecount="2" columns="2">
 <image source="{image}" width="16" height="8"/>
</tileset>
"#
    )
    .into_bytes()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Enc {
    Csv,
    Base64,
    Zlib,
    Gzip,
    Xml,
}

fn layer_data(enc: Enc, gids: &[u32]) -> String {
    let raw: Vec<u8> = gids.iter().flat_map(|g| g.to_le_bytes()).collect();
    let b64 = |b: &[u8]| base64::engine::general_purpose::STANDARD.encode(b);
    match enc {
        Enc::Csv => format!(
            "<data encoding=\"csv\">\n{}\n</data>",
            gids.iter()
                .map(|g| g.to_string())
                .collect::<Vec<_>>()
                .join(",")
        ),
        Enc::Base64 => format!("<data encoding=\"base64\">\n   {}\n  </data>", b64(&raw)),
        Enc::Zlib => {
            let mut e = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
            e.write_all(&raw).unwrap();
            format!(
                "<data encoding=\"base64\" compression=\"zlib\">{}</data>",
                b64(&e.finish().unwrap())
            )
        }
        Enc::Gzip => {
            let mut e = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
            e.write_all(&raw).unwrap();
            format!(
                "<data encoding=\"base64\" compression=\"gzip\">{}</data>",
                b64(&e.finish().unwrap())
            )
        }
        Enc::Xml => format!(
            "<data>{}</data>",
            gids.iter()
                .map(|g| format!("<tile gid=\"{g}\"/>"))
                .collect::<String>()
        ),
    }
}

/// An orthogonal `w` x `h` map with one tile layer; the tileset is external (`source`) or
/// embedded with `image`.
pub fn tmx(enc: Enc, w: u32, h: u32, gids: &[u32], external: Option<&str>, image: &str) -> Vec<u8> {
    let ts = match external {
        Some(src) => format!(r#"<tileset firstgid="1" source="{src}"/>"#),
        None => format!(
            r#"<tileset firstgid="1" name="t" tilewidth="8" tileheight="8" tilecount="2" columns="2"><image source="{image}" width="16" height="8"/></tileset>"#
        ),
    };
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<map version="1.10" tiledversion="1.10.2" orientation="orthogonal" renderorder="right-down" width="{w}" height="{h}" tilewidth="8" tileheight="8" infinite="0" nextlayerid="3" nextobjectid="2">
 {ts}
 <layer id="1" name="Ground" width="{w}" height="{h}">
  {data}
 </layer>
 <objectgroup id="2" name="Things"><object id="1" x="0" y="0"/></objectgroup>
</map>
"#,
        data = layer_data(enc, gids)
    )
    .into_bytes()
}

// ------------------------------------------------------------------ Unity MAT

pub const GUID: &str = "0123456789abcdef0123456789abcdef";

/// The new (`- _Name:`) layout, as Kenney's kits write it.
pub fn mat_new(color: &str, guid: Option<&str>) -> Vec<u8> {
    let tex = match guid {
        Some(g) => format!("{{fileID: 2800000, guid: {g}, type: 3}}"),
        None => "{fileID: 0}".to_owned(),
    };
    format!(
        r#"%YAML 1.1
%TAG !u! tag:unity3d.com,2011:
--- !u!21 &2100000
Material:
  serializedVersion: 6
  m_ObjectHideFlags: 0
  m_CorrespondingSourceObject: {{fileID: 0}}
  m_PrefabInstance: {{fileID: 0}}
  m_PrefabAsset: {{fileID: 0}}
  m_Name: carRed
  m_Shader: {{fileID: 46, guid: 0000000000000000f000000000000000, type: 0}}
  m_ShaderKeywords: _EMISSION
  m_LightmapFlags: 4
  m_EnableInstancingVariants: 0
  m_DoubleSidedGI: 0
  m_CustomRenderQueue: -1
  stringTagMap: {{}}
  disabledShaderPasses: []
  m_SavedProperties:
    serializedVersion: 3
    m_TexEnvs:
    - _BumpMap:
        m_Texture: {{fileID: 0}}
        m_Scale: {{x: 1, y: 1}}
        m_Offset: {{x: 0, y: 0}}
    - _MainTex:
        m_Texture: {tex}
        m_Scale: {{x: 2, y: 1}}
        m_Offset: {{x: 0, y: 0.5}}
    m_Floats:
    - _Glossiness: 0.5
    - _Metallic: 0
    - _Mode: 0
    m_Colors:
    - _Color: {color}
    - _EmissionColor: {{r: 0, g: 0, b: 0, a: 1}}
"#
    )
    .into_bytes()
}

/// The old (`first: {{name}}` / `second:`) layout.
pub fn mat_old() -> Vec<u8> {
    format!(
        r#"%YAML 1.1
%TAG !u! tag:unity3d.com,2011:
--- !u!21 &2100000
Material:
  serializedVersion: 6
  m_Name: legacy
  m_Shader: {{fileID: 46, guid: 0000000000000000f000000000000000, type: 0}}
  m_ShaderKeywords:
  m_SavedProperties:
    serializedVersion: 2
    m_TexEnvs:
    - first:
        name: _MainTex
      second:
        m_Texture: {{fileID: 2800000, guid: {GUID}, type: 3}}
        m_Scale: {{x: 1, y: 1}}
        m_Offset: {{x: 0, y: 0}}
    m_Floats:
    - first:
        name: _Glossiness
      second: 0.25
    m_Colors:
    - first:
        name: _Color
      second: {{r: 0.2, g: 0.4, b: 0.6, a: 1}}
"#
    )
    .into_bytes()
}

// ------------------------------------------------------------------ SWF

pub mod swfgen {
    use swf::*;

    pub fn tw(px: f64) -> Twips {
        Twips::from_pixels(px)
    }

    pub fn rect_px(x0: f64, y0: f64, x1: f64, y1: f64) -> Rectangle<Twips> {
        Rectangle {
            x_min: tw(x0),
            x_max: tw(x1),
            y_min: tw(y0),
            y_max: tw(y1),
        }
    }

    pub fn rgba(c: [u8; 4]) -> Color {
        Color {
            r: c[0],
            g: c[1],
            b: c[2],
            a: c[3],
        }
    }

    /// A closed rectangle path with the fill on `fill1` (or `fill0` when `left`).
    pub fn rect_records(x: f64, y: f64, w: f64, h: f64, left: bool) -> Vec<ShapeRecord> {
        vec![
            ShapeRecord::StyleChange(Box::new(StyleChangeData {
                move_to: Some(Point::new(tw(x), tw(y))),
                fill_style_0: if left { Some(1) } else { None },
                fill_style_1: if left { None } else { Some(1) },
                line_style: None,
                new_styles: None,
            })),
            ShapeRecord::StraightEdge {
                delta: PointDelta::new(tw(w), Twips::ZERO),
            },
            ShapeRecord::StraightEdge {
                delta: PointDelta::new(Twips::ZERO, tw(h)),
            },
            ShapeRecord::StraightEdge {
                delta: PointDelta::new(tw(-w), Twips::ZERO),
            },
            ShapeRecord::StraightEdge {
                delta: PointDelta::new(Twips::ZERO, tw(-h)),
            },
        ]
    }

    pub fn shape(
        id: u16,
        fill: FillStyle,
        records: Vec<ShapeRecord>,
        bounds: Rectangle<Twips>,
    ) -> Tag<'static> {
        Tag::DefineShape(Box::new(Shape {
            version: 3,
            id,
            shape_bounds: bounds,
            edge_bounds: bounds,
            flags: ShapeFlag::empty(),
            styles: ShapeStyles {
                fill_styles: vec![fill],
                line_styles: vec![],
            },
            shape: records,
        }))
    }

    pub fn translate(x: f64, y: f64) -> Matrix {
        Matrix {
            tx: tw(x),
            ty: tw(y),
            ..Matrix::IDENTITY
        }
    }

    pub fn place(id: u16, depth: u16, m: Matrix) -> Tag<'static> {
        Tag::PlaceObject(Box::new(PlaceObject {
            version: 2,
            action: PlaceObjectAction::Place(id),
            depth,
            matrix: Some(m),
            color_transform: None,
            ratio: None,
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

    pub fn write(tags: &[Tag<'_>], compression: Compression) -> Vec<u8> {
        let header = Header {
            compression,
            version: 10,
            stage_size: rect_px(0.0, 0.0, 100.0, 100.0),
            frame_rate: Fixed8::from_f32(24.0),
            num_frames: 1,
        };
        let mut out = Vec::new();
        write_swf(&header, tags, &mut out).unwrap();
        out
    }

    pub fn background() -> Tag<'static> {
        Tag::SetBackgroundColor(rgba([0x33, 0x66, 0x99, 255]))
    }

    /// A red 60x60 rectangle at (20,20); `left` puts the fill on fillStyle0.
    pub fn solid_rect(left: bool) -> Vec<u8> {
        let tags = vec![
            background(),
            shape(
                1,
                FillStyle::Color(rgba([255, 0, 0, 255])),
                rect_records(20.0, 20.0, 60.0, 60.0, left),
                rect_px(20.0, 20.0, 80.0, 80.0),
            ),
            place(1, 1, Matrix::IDENTITY),
            Tag::ShowFrame,
            // frame 2 would cover everything in green: never drawn
            shape(
                2,
                FillStyle::Color(rgba([0, 255, 0, 255])),
                rect_records(0.0, 0.0, 100.0, 100.0, false),
                rect_px(0.0, 0.0, 100.0, 100.0),
            ),
            place(2, 2, Matrix::IDENTITY),
            Tag::ShowFrame,
        ];
        write(&tags, Compression::Zlib)
    }

    fn style(mv: Option<(f64, f64)>, f0: Option<u32>, f1: Option<u32>) -> ShapeRecord {
        ShapeRecord::StyleChange(Box::new(StyleChangeData {
            move_to: mv.map(|(x, y)| Point::new(tw(x), tw(y))),
            fill_style_0: f0,
            fill_style_1: f1,
            line_style: None,
            new_styles: None,
        }))
    }

    fn edge(dx: f64, dy: f64) -> ShapeRecord {
        ShapeRecord::StraightEdge {
            delta: PointDelta::new(tw(dx), tw(dy)),
        }
    }

    fn two_fills(fills: Vec<FillStyle>, records: Vec<ShapeRecord>) -> Vec<u8> {
        let tags = vec![
            Tag::DefineShape(Box::new(Shape {
                version: 3,
                id: 1,
                shape_bounds: rect_px(0.0, 0.0, 100.0, 100.0),
                edge_bounds: rect_px(0.0, 0.0, 100.0, 100.0),
                flags: ShapeFlag::empty(),
                styles: ShapeStyles {
                    fill_styles: fills,
                    line_styles: vec![LineStyle::new()
                        .with_width(tw(2.0))
                        .with_color(rgba([0, 0, 0, 255]))],
                },
                shape: records,
            })),
            place(1, 1, Matrix::IDENTITY),
            Tag::ShowFrame,
        ];
        write(&tags, Compression::Zlib)
    }

    /// Two rectangles sharing the edge x = 50 as Flash writes it (fill0 = right, fill1 = left on
    /// the shared edge): red (10..50) and blue (50..90), y 10..90.
    pub fn shared_edge() -> Vec<u8> {
        two_fills(
            vec![
                FillStyle::Color(rgba([255, 0, 0, 255])),
                FillStyle::Color(rgba([0, 0, 255, 255])),
            ],
            vec![
                style(Some((10.0, 10.0)), None, Some(1)),
                edge(40.0, 0.0),
                style(None, Some(2), Some(1)),
                edge(0.0, 80.0),
                style(None, Some(0), Some(1)),
                edge(-40.0, 0.0),
                edge(0.0, -80.0),
                style(Some((50.0, 10.0)), Some(0), Some(2)),
                edge(40.0, 0.0),
                edge(0.0, 80.0),
                edge(-40.0, 0.0),
            ],
        )
    }

    /// A red square 10..90 with a square hole 30..70 (the hole's edges on fillStyle0), and a
    /// 2 px black line along the hole's top edge.
    pub fn donut() -> Vec<u8> {
        two_fills(
            vec![FillStyle::Color(rgba([255, 0, 0, 255]))],
            vec![
                style(Some((10.0, 10.0)), None, Some(1)),
                edge(80.0, 0.0),
                edge(0.0, 80.0),
                edge(-80.0, 0.0),
                edge(0.0, -80.0),
                style(Some((30.0, 30.0)), Some(1), Some(0)),
                ShapeRecord::StyleChange(Box::new(StyleChangeData {
                    move_to: None,
                    fill_style_0: None,
                    fill_style_1: None,
                    line_style: Some(1),
                    new_styles: None,
                })),
                edge(40.0, 0.0),
                ShapeRecord::StyleChange(Box::new(StyleChangeData {
                    move_to: None,
                    fill_style_0: None,
                    fill_style_1: None,
                    line_style: Some(0),
                    new_styles: None,
                })),
                edge(0.0, 40.0),
                edge(-40.0, 0.0),
                edge(0.0, -40.0),
            ],
        )
    }

    /// A 100x100 rectangle with a linear gradient red (left) to blue (right).
    pub fn gradient() -> Vec<u8> {
        let k = 100.0 * 20.0 / 32768.0;
        let g = Gradient {
            matrix: Matrix {
                a: Fixed16::from_f32(k as f32),
                d: Fixed16::from_f32(k as f32),
                tx: tw(50.0),
                ty: tw(50.0),
                ..Matrix::IDENTITY
            },
            spread: GradientSpread::Pad,
            interpolation: GradientInterpolation::Rgb,
            records: vec![
                GradientRecord {
                    ratio: 0,
                    color: rgba([255, 0, 0, 255]),
                },
                GradientRecord {
                    ratio: 255,
                    color: rgba([0, 0, 255, 255]),
                },
            ],
        };
        let tags = vec![
            shape(
                1,
                FillStyle::LinearGradient(g),
                rect_records(0.0, 0.0, 100.0, 100.0, false),
                rect_px(0.0, 0.0, 100.0, 100.0),
            ),
            place(1, 1, Matrix::IDENTITY),
            Tag::ShowFrame,
        ];
        write(&tags, Compression::None)
    }

    /// A 4x4 green DefineBitsLossless (32-bit) filling an 80x80 rectangle at (10,10).
    pub fn lossless_bitmap() -> Vec<u8> {
        use std::io::Write;
        let mut raw = Vec::new();
        for _ in 0..16 {
            raw.extend([255u8, 0, 255, 0]); // XRGB green
        }
        let mut e = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
        e.write_all(&raw).unwrap();
        let data = e.finish().unwrap();
        let s = 80.0 * 20.0 / 4.0;
        let tags = vec![
            Tag::DefineBitsLossless(DefineBitsLossless {
                version: 1,
                id: 7,
                format: BitmapFormat::Rgb32,
                width: 4,
                height: 4,
                data: std::borrow::Cow::Owned(data),
            }),
            shape(
                1,
                FillStyle::Bitmap {
                    id: 7,
                    matrix: Matrix {
                        a: Fixed16::from_f32(s as f32),
                        d: Fixed16::from_f32(s as f32),
                        tx: tw(10.0),
                        ty: tw(10.0),
                        ..Matrix::IDENTITY
                    },
                    is_smoothed: false,
                    is_repeating: false,
                },
                rect_records(10.0, 10.0, 80.0, 80.0, false),
                rect_px(10.0, 10.0, 90.0, 90.0),
            ),
            place(1, 1, Matrix::IDENTITY),
            Tag::ShowFrame,
        ];
        write(&tags, Compression::Zlib)
    }

    /// A blue 10x10 square placed through two nested sprites at (10,10)+(20,20)+(30,30).
    pub fn nested_sprite() -> Vec<u8> {
        let tags = vec![
            shape(
                1,
                FillStyle::Color(rgba([0, 0, 255, 255])),
                rect_records(0.0, 0.0, 10.0, 10.0, false),
                rect_px(0.0, 0.0, 10.0, 10.0),
            ),
            Tag::DefineSprite(Sprite {
                id: 2,
                num_frames: 1,
                tags: vec![place(1, 1, translate(10.0, 10.0)), Tag::ShowFrame],
            }),
            Tag::DefineSprite(Sprite {
                id: 3,
                num_frames: 1,
                tags: vec![place(2, 1, translate(20.0, 20.0)), Tag::ShowFrame],
            }),
            place(3, 1, translate(30.0, 30.0)),
            Tag::ShowFrame,
        ];
        write(&tags, Compression::Zlib)
    }

    /// `n` sprites defined at the top level, each placing the previous one (the first places
    /// a blue 10x10 square at the origin); the last is placed on the stage.
    pub fn sprite_chain(n: u16) -> Vec<u8> {
        let mut tags = vec![shape(
            1,
            FillStyle::Color(rgba([0, 0, 255, 255])),
            rect_records(0.0, 0.0, 10.0, 10.0, false),
            rect_px(0.0, 0.0, 10.0, 10.0),
        )];
        for k in 0..n {
            tags.push(Tag::DefineSprite(Sprite {
                id: k + 2,
                num_frames: 1,
                tags: vec![place(k + 1, 1, Matrix::IDENTITY), Tag::ShowFrame],
            }));
        }
        tags.push(place(n + 1, 1, Matrix::IDENTITY));
        tags.push(Tag::ShowFrame);
        write(&tags, Compression::None)
    }

    /// DefineSprite tags nested `n` deep inside each other (not valid Flash; tests the walker).
    pub fn deep_sprites(n: u16) -> Vec<u8> {
        let mut tags = vec![shape(
            1,
            FillStyle::Color(rgba([0, 0, 255, 255])),
            rect_records(0.0, 0.0, 10.0, 10.0, false),
            rect_px(0.0, 0.0, 10.0, 10.0),
        )];
        let mut inner: Option<Sprite<'static>> = None;
        for k in 0..n {
            let child = match inner.take() {
                Some(s) => vec![
                    Tag::DefineSprite(s),
                    place(k + 1, 1, Matrix::IDENTITY),
                    Tag::ShowFrame,
                ],
                None => vec![place(1, 1, Matrix::IDENTITY), Tag::ShowFrame],
            };
            inner = Some(Sprite {
                id: k + 2,
                num_frames: 1,
                tags: child,
            });
        }
        let top = inner.unwrap();
        let id = top.id;
        tags.push(Tag::DefineSprite(top));
        tags.push(place(id, 1, Matrix::IDENTITY));
        tags.push(Tag::ShowFrame);
        write(&tags, Compression::None)
    }
}
