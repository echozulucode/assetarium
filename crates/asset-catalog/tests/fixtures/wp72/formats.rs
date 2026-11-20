//! WP-72C synthetic files for the §19.25.1 display formats: SVG, SWF, STL (ASCII and binary), 3DS,
//! DXF, Tiled TMX/TSX, Unity MAT with `.meta` files, and PNG. Every byte is generated here; no
//! asset file is copied from anywhere.
#![allow(dead_code)]

/// A 64 x 48 SVG with a red rectangle in the middle.
pub fn svg() -> Vec<u8> {
    br##"<svg xmlns="http://www.w3.org/2000/svg" width="64" height="48" viewBox="0 0 64 48"><rect x="16" y="12" width="32" height="24" fill="#ff0000"/></svg>"##.to_vec()
}

/// An SVG whose image points outside the pack (never resolved, contract v5 §19.25.3).
pub fn svg_external() -> Vec<u8> {
    br##"<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" width="32" height="32"><rect width="32" height="32" fill="#00f"/><image href="../../outside/secret.png" width="8" height="8"/></svg>"##.to_vec()
}

struct Bits {
    out: Vec<u8>,
    acc: u8,
    n: u8,
}

impl Bits {
    fn new() -> Bits {
        Bits {
            out: Vec::new(),
            acc: 0,
            n: 0,
        }
    }
    fn bit(&mut self, b: bool) {
        self.acc = (self.acc << 1) | u8::from(b);
        self.n += 1;
        if self.n == 8 {
            self.out.push(self.acc);
            self.acc = 0;
            self.n = 0;
        }
    }
    fn ub(&mut self, v: u32, bits: u32) {
        for i in (0..bits).rev() {
            self.bit((v >> i) & 1 == 1);
        }
    }
    fn sb(&mut self, v: i32, bits: u32) {
        let mask = if bits >= 32 {
            u32::MAX
        } else {
            (1u32 << bits) - 1
        };
        self.ub((v as u32) & mask, bits);
    }
    fn align(mut self) -> Vec<u8> {
        if self.n > 0 {
            self.acc <<= 8 - self.n;
            self.out.push(self.acc);
        }
        self.out
    }
}

fn rect(bits: &mut Bits, x0: i32, x1: i32, y0: i32, y1: i32) {
    bits.ub(14, 5);
    for v in [x0, x1, y0, y1] {
        bits.sb(v, 14);
    }
}

fn tag(code: u16, body: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    if body.len() < 0x3f {
        out.extend(((code << 6) | body.len() as u16).to_le_bytes());
    } else {
        out.extend(((code << 6) | 0x3f).to_le_bytes());
        out.extend((body.len() as u32).to_le_bytes());
    }
    out.extend(body);
    out
}

/// A 64 x 48 px SWF 10 (uncompressed): frame 1 places one solid red rectangle (32 x 24 px) in
/// the middle of a white stage.
pub fn swf() -> Vec<u8> {
    // Stage and shape in twips (20 per px).
    let mut stage = Bits::new();
    rect(&mut stage, 0, 1280, 0, 960);
    let stage = stage.align();

    let mut shape = Vec::new();
    shape.extend(1u16.to_le_bytes()); // ShapeId
    let mut b = Bits::new();
    rect(&mut b, 320, 960, 240, 720);
    shape.extend(b.align());
    shape.push(1); // FillStyleCount
    shape.extend([0x00, 0xff, 0x00, 0x00]); // solid fill, RGB red
    shape.push(0); // LineStyleCount
    let mut r = Bits::new();
    r.ub(1, 4); // NumFillBits
    r.ub(0, 4); // NumLineBits
                // StyleChangeRecord: moveTo (320, 240), FillStyle1 = 1.
    r.ub(0, 1); // TypeFlag
    r.ub(0, 1); // StateNewStyles
    r.ub(0, 1); // StateLineStyle
    r.ub(1, 1); // StateFillStyle1
    r.ub(0, 1); // StateFillStyle0
    r.ub(1, 1); // StateMoveTo
    r.ub(12, 5);
    r.sb(320, 12);
    r.sb(240, 12);
    r.ub(1, 1); // FillStyle1
                // Four straight edges: +x, +y, -x, -y.
    for (vertical, d) in [(false, 640), (true, 480), (false, -640), (true, -480)] {
        r.ub(1, 1); // TypeFlag: edge
        r.ub(1, 1); // StraightFlag
        r.ub(12 - 2, 4); // NumBits - 2
        r.ub(0, 1); // GeneralLineFlag
        r.ub(u32::from(vertical), 1); // VertLineFlag
        r.sb(d, 12);
    }
    r.ub(0, 1); // EndShapeRecord: TypeFlag
    r.ub(0, 5); // EndOfShape
    shape.extend(r.align());

    let mut body = Vec::new();
    body.extend(stage);
    body.extend([0x00, 24]); // 24.0 fps (8.8)
    body.extend(1u16.to_le_bytes()); // frames
    body.extend(tag(9, &[0xff, 0xff, 0xff])); // SetBackgroundColor
    body.extend(tag(2, &shape)); // DefineShape
    let mut place = vec![0x02]; // PlaceObject2: HasCharacter
    place.extend(1u16.to_le_bytes()); // Depth
    place.extend(1u16.to_le_bytes()); // CharacterId
    body.extend(tag(26, &place));
    body.extend(tag(1, &[])); // ShowFrame
    body.extend(tag(0, &[])); // End

    let mut out = b"FWS".to_vec();
    out.push(10);
    out.extend(((8 + body.len()) as u32).to_le_bytes());
    out.extend(body);
    out
}

/// The unit cube's 12 triangles (counter-clockwise from outside), scaled by `s`.
pub fn cube_tris(s: f32) -> Vec<[[f32; 3]; 3]> {
    let v = |i: usize| -> [f32; 3] {
        [
            if i & 1 == 1 { s } else { -s },
            if i & 2 == 2 { s } else { -s },
            if i & 4 == 4 { s } else { -s },
        ]
    };
    let quads: [[usize; 4]; 6] = [
        [0, 2, 3, 1],
        [4, 5, 7, 6],
        [0, 1, 5, 4],
        [2, 6, 7, 3],
        [0, 4, 6, 2],
        [1, 3, 7, 5],
    ];
    let mut out = Vec::new();
    for q in quads {
        out.push([v(q[0]), v(q[1]), v(q[2])]);
        out.push([v(q[0]), v(q[2]), v(q[3])]);
    }
    out
}

/// An ASCII STL cube.
pub fn stl_ascii() -> Vec<u8> {
    let mut s = String::from("solid cube\n");
    for t in cube_tris(1.0) {
        s.push_str("  facet normal 0 0 0\n    outer loop\n");
        for p in t {
            s.push_str(&format!("      vertex {} {} {}\n", p[0], p[1], p[2]));
        }
        s.push_str("    endloop\n  endfacet\n");
    }
    s.push_str("endsolid cube\n");
    s.into_bytes()
}

/// A binary STL cube (84 + 50 n bytes).
pub fn stl_binary() -> Vec<u8> {
    let tris = cube_tris(2.0);
    let mut out = vec![b' '; 80];
    out.extend((tris.len() as u32).to_le_bytes());
    for t in tris {
        out.extend([0u8; 12]);
        for p in t {
            for c in p {
                out.extend(c.to_le_bytes());
            }
        }
        out.extend([0u8; 2]);
    }
    out
}

fn chunk3ds(id: u16, body: &[u8]) -> Vec<u8> {
    let mut out = id.to_le_bytes().to_vec();
    out.extend(((6 + body.len()) as u32).to_le_bytes());
    out.extend(body);
    out
}

fn cstr(s: &str) -> Vec<u8> {
    let mut v = s.as_bytes().to_vec();
    v.push(0);
    v
}

/// A textured 3DS cube: one material `Tex` whose texture map is `texture` (as written in the
/// file, e.g. an 8.3 upper-case name), white diffuse.
pub fn tds(texture: &str) -> Vec<u8> {
    let verts: Vec<[f32; 3]> = (0..8)
        .map(|i| {
            [
                if i & 1 == 1 { 1.0 } else { -1.0 },
                if i & 2 == 2 { 1.0 } else { -1.0 },
                if i & 4 == 4 { 1.0 } else { -1.0 },
            ]
        })
        .collect();
    let quads: [[u16; 4]; 6] = [
        [0, 2, 3, 1],
        [4, 5, 7, 6],
        [0, 1, 5, 4],
        [2, 6, 7, 3],
        [0, 4, 6, 2],
        [1, 3, 7, 5],
    ];
    let mut faces: Vec<[u16; 3]> = Vec::new();
    for q in quads {
        faces.push([q[0], q[1], q[2]]);
        faces.push([q[0], q[2], q[3]]);
    }
    let mut vl = (verts.len() as u16).to_le_bytes().to_vec();
    for v in &verts {
        for c in v {
            vl.extend(c.to_le_bytes());
        }
    }
    let mut uv = (verts.len() as u16).to_le_bytes().to_vec();
    for i in 0..verts.len() {
        uv.extend((if i & 1 == 1 { 1.0f32 } else { 0.0 }).to_le_bytes());
        uv.extend((if i & 2 == 2 { 1.0f32 } else { 0.0 }).to_le_bytes());
    }
    let mut group = cstr("Tex");
    group.extend((faces.len() as u16).to_le_bytes());
    for i in 0..faces.len() as u16 {
        group.extend(i.to_le_bytes());
    }
    let mut fl = (faces.len() as u16).to_le_bytes().to_vec();
    for f in &faces {
        for i in f {
            fl.extend(i.to_le_bytes());
        }
        fl.extend(0u16.to_le_bytes());
    }
    fl.extend(chunk3ds(0x4130, &group));
    let mut tri = chunk3ds(0x4110, &vl);
    tri.extend(chunk3ds(0x4140, &uv));
    tri.extend(chunk3ds(0x4120, &fl));
    let mut obj = cstr("cube");
    obj.extend(chunk3ds(0x4100, &tri));

    let mut mat = chunk3ds(0xA000, &cstr("Tex"));
    mat.extend(chunk3ds(0xA020, &chunk3ds(0x0011, &[255, 255, 255])));
    mat.extend(chunk3ds(0xA200, &chunk3ds(0xA300, &cstr(texture))));

    let mut edit = chunk3ds(0x3D3E, &3u32.to_le_bytes());
    edit.extend(chunk3ds(0xAFFF, &mat));
    edit.extend(chunk3ds(0x4000, &obj));
    let mut main = chunk3ds(0x0002, &3u32.to_le_bytes());
    main.extend(chunk3ds(0x3D3D, &edit));
    chunk3ds(0x4D4D, &main)
}

/// An ASCII DXF: a square of LINEs, a CIRCLE and an ARC.
pub fn dxf() -> Vec<u8> {
    let mut pairs: Vec<(i32, String)> = vec![
        (0, "SECTION".into()),
        (2, "HEADER".into()),
        (9, "$ACADVER".into()),
        (1, "AC1015".into()),
        (9, "$INSUNITS".into()),
        (70, "4".into()),
        (0, "ENDSEC".into()),
        (0, "SECTION".into()),
        (2, "ENTITIES".into()),
    ];
    let line = |p: &mut Vec<(i32, String)>, a: (f64, f64), b: (f64, f64)| {
        p.push((0, "LINE".into()));
        p.push((8, "0".into()));
        p.push((62, "1".into()));
        p.push((10, a.0.to_string()));
        p.push((20, a.1.to_string()));
        p.push((30, "0".into()));
        p.push((11, b.0.to_string()));
        p.push((21, b.1.to_string()));
        p.push((31, "0".into()));
    };
    line(&mut pairs, (0.0, 0.0), (100.0, 0.0));
    line(&mut pairs, (100.0, 0.0), (100.0, 100.0));
    line(&mut pairs, (100.0, 100.0), (0.0, 100.0));
    line(&mut pairs, (0.0, 100.0), (0.0, 0.0));
    for (k, v) in [
        (0, "CIRCLE"),
        (8, "0"),
        (10, "50"),
        (20, "50"),
        (30, "0"),
        (40, "25"),
        (0, "ARC"),
        (8, "0"),
        (10, "50"),
        (20, "50"),
        (30, "0"),
        (40, "40"),
        (50, "0"),
        (51, "90"),
        (0, "ENDSEC"),
        (0, "EOF"),
    ] {
        pairs.push((k, v.into()));
    }
    let mut s = String::new();
    for (k, v) in pairs {
        s.push_str(&format!("{k:>3}\n{v}\n"));
    }
    s.into_bytes()
}

/// A 4 x 4 orthogonal TMX (8 px tiles, CSV) using the external tileset `tsx`.
pub fn tmx(tsx: &str) -> Vec<u8> {
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<map version="1.10" tiledversion="1.10.2" orientation="orthogonal" renderorder="right-down" width="4" height="4" tilewidth="8" tileheight="8" infinite="0" nextlayerid="2" nextobjectid="1">
 <tileset firstgid="1" source="{tsx}"/>
 <layer id="1" name="ground" width="4" height="4">
  <data encoding="csv">
1,2,1,2,
2,1,2,1,
1,2,1,2,
2,1,2,1
</data>
 </layer>
</map>
"#
    )
    .into_bytes()
}

/// A TSX of two 8 px tiles in one row of `image` (16 x 8 px).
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

/// A Unity material (new layout): red `_Color`, `_MainTex` by `guid`.
pub fn unity_mat(name: &str, guid: &str) -> Vec<u8> {
    format!(
        "%YAML 1.1\n%TAG !u! tag:unity3d.com,2011:\n--- !u!21 &2100000\nMaterial:\n  serializedVersion: 6\n  m_ObjectHideFlags: 0\n  m_Name: {name}\n  m_Shader: {{fileID: 46, guid: 0000000000000000f000000000000000, type: 0}}\n  m_ShaderKeywords: \n  m_SavedProperties:\n    serializedVersion: 3\n    m_TexEnvs:\n    - _MainTex:\n        m_Texture: {{fileID: 2800000, guid: {guid}, type: 3}}\n        m_Scale: {{x: 1, y: 1}}\n        m_Offset: {{x: 0, y: 0}}\n    m_Floats:\n    - _Glossiness: 0.5\n    - _Metallic: 0\n    m_Colors:\n    - _Color: {{r: 1, g: 0, b: 0, a: 1}}\n"
    )
    .into_bytes()
}

/// A Unity `.meta` file naming `guid`.
pub fn unity_meta(guid: &str) -> Vec<u8> {
    format!("fileFormatVersion: 2\nguid: {guid}\nTextureImporter:\n  serializedVersion: 11\n")
        .into_bytes()
}

pub const RED_GUID: &str = "0123456789abcdef0123456789abcdef";

fn crc32(data: &[u8]) -> u32 {
    let mut c = 0xffff_ffffu32;
    for &b in data {
        c ^= u32::from(b);
        for _ in 0..8 {
            c = if c & 1 == 1 {
                0xedb8_8320 ^ (c >> 1)
            } else {
                c >> 1
            };
        }
    }
    !c
}

/// An RGBA PNG (stored deflate blocks), each pixel from `f(x, y)`.
pub fn png(w: u32, h: u32, f: impl Fn(u32, u32) -> [u8; 4]) -> Vec<u8> {
    fn chunk(out: &mut Vec<u8>, kind: &[u8; 4], body: &[u8]) {
        out.extend((body.len() as u32).to_be_bytes());
        let mut t = kind.to_vec();
        t.extend(body);
        out.extend(&t);
        out.extend(crc32(&t).to_be_bytes());
    }
    let mut raw = Vec::new();
    for y in 0..h {
        raw.push(0);
        for x in 0..w {
            raw.extend(f(x, y));
        }
    }
    let mut z = vec![0x78, 0x01];
    let mut chunks = raw.chunks(65535).peekable();
    while let Some(c) = chunks.next() {
        z.push(u8::from(chunks.peek().is_none()));
        z.extend((c.len() as u16).to_le_bytes());
        z.extend((!(c.len() as u16)).to_le_bytes());
        z.extend(c);
    }
    let (mut a, mut b) = (1u32, 0u32);
    for &v in &raw {
        a = (a + u32::from(v)) % 65521;
        b = (b + a) % 65521;
    }
    z.extend(((b << 16) | a).to_be_bytes());
    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut ihdr = Vec::new();
    ihdr.extend(w.to_be_bytes());
    ihdr.extend(h.to_be_bytes());
    ihdr.extend([8, 6, 0, 0, 0]);
    chunk(&mut out, b"IHDR", &ihdr);
    chunk(&mut out, b"IDAT", &z);
    chunk(&mut out, b"IEND", &[]);
    out
}

/// The 16 x 8 tileset image: left tile `a`, right tile `b`.
pub fn tilesheet(a: [u8; 4], b: [u8; 4]) -> Vec<u8> {
    png(16, 8, move |x, _| if x < 8 { a } else { b })
}

/// A flat colour PNG.
pub fn flat(w: u32, h: u32, c: [u8; 4]) -> Vec<u8> {
    png(w, h, move |_, _| c)
}

/// The mixed-format pack every WP-72C test starts from: one asset per display format, their
/// dependencies, and an SVG next to an FBX of the same name.
pub fn mixed_pack() -> Vec<(&'static str, Vec<u8>)> {
    vec![
        ("Vector/icon.svg", svg()),
        ("Vector/anim.swf", swf()),
        ("Mesh/cube.stl", stl_ascii()),
        ("Mesh/brick.stl", stl_binary()),
        ("Mesh/box.3ds", tds("TEX.PNG")),
        ("Mesh/tex.png", flat(8, 8, [40, 160, 40, 255])),
        ("Cad/plan.dxf", dxf()),
        ("Maps/level.tmx", tmx("tiles.tsx")),
        ("Maps/tiles.tsx", tsx("tilesheet.png")),
        (
            "Maps/tilesheet.png",
            tilesheet([200, 30, 30, 255], [30, 30, 200, 255]),
        ),
        ("Materials/Red.mat", unity_mat("Red", RED_GUID)),
        ("Textures/red.png", flat(8, 8, [255, 255, 255, 255])),
        ("Textures/red.png.meta", unity_meta(RED_GUID)),
        (
            "Misc/crate.fbx",
            b"Kaydara FBX Binary  \x00synthetic".to_vec(),
        ),
        ("Misc/crate.svg", svg()),
    ]
}

/// (asset name, index media, Tier-0 kind) the §19.25.1 table gives the mixed pack's assets.
pub const EXPECTED: [(&str, &str, &str); 11] = [
    ("icon", "image", "vector"),
    ("anim", "image", "vector"),
    ("cube", "model", "model"),
    ("brick", "model", "model"),
    ("box", "model", "model"),
    ("plan", "image", "drawing"),
    ("level", "other", "tilemap"),
    ("tiles", "other", "tileset"),
    ("Red", "other", "material"),
    ("tilesheet", "image", "image"),
    ("tex", "image", "image"),
];
