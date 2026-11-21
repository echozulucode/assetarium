//! WP-76C2 synthetic files (contract v5 §19.26): ASCII FBX 7.4 scenes, legacy `.blend` files with
//! and without a `TEST` thumbnail, a 10-frame SWF, an isometric TMX and an OBJ whose MTL names a
//! texture by its DOS 8.3 alias. Std only, so the catalog, app and CLI tests can all include it
//! with `#[path]`. Everything is generated; no asset file is read from anywhere.
#![allow(dead_code)]

// ------------------------------------------------------------------ PNG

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

pub fn flat(w: u32, h: u32, c: [u8; 4]) -> Vec<u8> {
    png(w, h, move |_, _| c)
}

// ------------------------------------------------------------------ FBX

/// An ASCII FBX 7.4 quad facing +Z (`[-1, 1]²`, UVs over the whole texture) with a white
/// material and, when `texture` is given, a texture connected `OP ... "DiffuseColor"` whose
/// `RelativeFilename` is `texture` (its `FileName` an absolute path on another machine).
pub fn fbx_quad(texture: Option<&str>) -> Vec<u8> {
    let mut objects = String::from(
        "\tGeometry: 2000, \"Geometry::g2000\", \"Mesh\" {\n\
         \t\tVertices: *12 {\n\t\t\ta: -1,-1,0,1,-1,0,1,1,0,-1,1,0\n\t\t}\n\
         \t\tPolygonVertexIndex: *4 {\n\t\t\ta: 0,1,2,-4\n\t\t}\n\
         \t\tGeometryVersion: 124\n\
         \t\tLayerElementUV: 0 {\n\t\t\tVersion: 101\n\t\t\tName: \"UVMap\"\n\
         \t\t\tMappingInformationType: \"ByVertice\"\n\t\t\tReferenceInformationType: \"Direct\"\n\
         \t\t\tUV: *8 {\n\t\t\t\ta: 0,0,1,0,1,1,0,1\n\t\t\t}\n\t\t}\n\
         \t}\n\
         \tModel: 1000, \"Model::Mesh\", \"Mesh\" {\n\t\tVersion: 232\n\
         \t\tProperties70:  {\n\t\t}\n\t}\n\
         \tMaterial: 3000, \"Material::m3000\", \"\" {\n\t\tVersion: 102\n\
         \t\tShadingModel: \"phong\"\n\t\tProperties70:  {\n\
         \t\t\tP: \"DiffuseColor\", \"Color\", \"\", \"A\", 1, 1, 1\n\t\t}\n\t}\n",
    );
    let mut conns =
        String::from("\tC: \"OO\", 1000, 0\n\tC: \"OO\", 2000, 1000\n\tC: \"OO\", 3000, 1000\n");
    if let Some(t) = texture {
        let base = t.rsplit(['/', '\\']).next().unwrap_or(t);
        objects.push_str(&format!(
            "\tTexture: 4000, \"Texture::t4000\", \"\" {{\n\t\tType: \"TextureVideoClip\"\n\
             \t\tFileName: \"C:/Users/artist/maps/{base}\"\n\t\tRelativeFilename: \"{t}\"\n\t}}\n"
        ));
        conns.push_str("\tC: \"OP\", 4000, 3000, \"DiffuseColor\"\n");
    }
    format!(
        "; FBX 7.4.0 project file\n; ----------------------------------------------------\n\n\
         FBXHeaderExtension:  {{\n\tFBXHeaderVersion: 1003\n\tFBXVersion: 7400\n}}\n\
         GlobalSettings:  {{\n\tVersion: 1000\n\tProperties70:  {{\n\t}}\n}}\n\
         Objects:  {{\n{objects}}}\nConnections:  {{\n{conns}}}\n"
    )
    .into_bytes()
}

// ------------------------------------------------------------------ .blend

/// A legacy little-endian `.blend` with 8-byte pointers (`BLENDER-v300`): `REND`, an optional
/// `TEST` thumbnail (`w x h` RGBA given top-down, stored bottom-up), `GLOB`, `DNA1`, `ENDB`.
pub fn blend(test: Option<(i32, i32, &[u8])>) -> Vec<u8> {
    fn block(code: &[u8; 4], data: &[u8]) -> Vec<u8> {
        let mut v = code.to_vec();
        v.extend((data.len() as i32).to_le_bytes());
        v.extend(0x1000u64.to_le_bytes()); // old pointer
        v.extend(0i32.to_le_bytes()); // SDNAnr
        v.extend(1i32.to_le_bytes()); // nr
        v.extend(data);
        v
    }
    let mut v = b"BLENDER-v300".to_vec();
    v.extend(block(b"REND", &[1u8; 72]));
    if let Some((w, h, px)) = test {
        let mut data = Vec::new();
        data.extend(w.to_le_bytes());
        data.extend(h.to_le_bytes());
        for row in px.chunks(w as usize * 4).rev() {
            data.extend(row);
        }
        v.extend(block(b"TEST", &data));
    }
    v.extend(block(b"GLOB", &[2u8; 1104]));
    v.extend(block(b"DNA1", &[6u8; 300]));
    v.extend(block(b"ENDB", &[]));
    v
}

/// `w x h` RGBA, top-down: top-left red, top-right green, bottom-left blue, bottom-right white,
/// the rest grey.
pub fn corners(w: usize, h: usize) -> Vec<u8> {
    let mut px = vec![128u8; w * h * 4];
    for p in px.chunks_mut(4) {
        p[3] = 255;
    }
    let mut put = |x: usize, y: usize, c: [u8; 4]| {
        let i = (y * w + x) * 4;
        px[i..i + 4].copy_from_slice(&c);
    };
    put(0, 0, [255, 0, 0, 255]);
    put(w - 1, 0, [0, 255, 0, 255]);
    put(0, h - 1, [0, 0, 255, 255]);
    put(w - 1, h - 1, [255, 255, 255, 255]);
    px
}

// ------------------------------------------------------------------ SWF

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

/// A translate-only MATRIX.
fn matrix(tx: i32, ty: i32) -> Vec<u8> {
    let mut b = Bits::new();
    b.ub(0, 1); // HasScale
    b.ub(0, 1); // HasRotate
    b.ub(14, 5); // NTranslateBits
    b.sb(tx, 14);
    b.sb(ty, 14);
    b.align()
}

/// A 64 x 48 px SWF 10 (uncompressed) of `frames` frames at 24 fps: a red 32 x 24 px rectangle
/// on white that moves right by 2 px per frame (frame 1 at x = 0). `frames == 1` is a
/// single-frame file.
pub fn swf_frames(frames: u16) -> Vec<u8> {
    let mut stage = Bits::new();
    rect(&mut stage, 0, 1280, 0, 960);
    let stage = stage.align();

    let mut shape = Vec::new();
    shape.extend(1u16.to_le_bytes()); // ShapeId
    let mut b = Bits::new();
    rect(&mut b, 0, 640, 240, 720);
    shape.extend(b.align());
    shape.push(1); // FillStyleCount
    shape.extend([0x00, 0xff, 0x00, 0x00]); // solid red
    shape.push(0); // LineStyleCount
    let mut r = Bits::new();
    r.ub(1, 4); // NumFillBits
    r.ub(0, 4); // NumLineBits
    r.ub(0, 1); // TypeFlag
    r.ub(0, 1); // StateNewStyles
    r.ub(0, 1); // StateLineStyle
    r.ub(1, 1); // StateFillStyle1
    r.ub(0, 1); // StateFillStyle0
    r.ub(1, 1); // StateMoveTo
    r.ub(12, 5);
    r.sb(0, 12);
    r.sb(240, 12);
    r.ub(1, 1); // FillStyle1
    for (vertical, d) in [(false, 640), (true, 480), (false, -640), (true, -480)] {
        r.ub(1, 1); // edge
        r.ub(1, 1); // straight
        r.ub(12 - 2, 4);
        r.ub(0, 1); // GeneralLineFlag
        r.ub(u32::from(vertical), 1);
        r.sb(d, 12);
    }
    r.ub(0, 1);
    r.ub(0, 5);
    shape.extend(r.align());

    let mut body = Vec::new();
    body.extend(stage);
    body.extend([0x00, 24]); // 24.0 fps
    body.extend(frames.to_le_bytes());
    body.extend(tag(9, &[0xff, 0xff, 0xff])); // SetBackgroundColor
    body.extend(tag(2, &shape)); // DefineShape
    for k in 0..frames {
        let x = 40 * i32::from(k);
        let mut place = Vec::new();
        if k == 0 {
            place.push(0x06); // HasMatrix | HasCharacter
            place.extend(1u16.to_le_bytes()); // Depth
            place.extend(1u16.to_le_bytes()); // CharacterId
        } else {
            place.push(0x05); // HasMatrix | Move
            place.extend(1u16.to_le_bytes()); // Depth
        }
        place.extend(matrix(x, 0));
        body.extend(tag(26, &place)); // PlaceObject2
        body.extend(tag(1, &[])); // ShowFrame
    }
    body.extend(tag(0, &[])); // End

    let mut out = b"FWS".to_vec();
    out.push(10);
    out.extend(((8 + body.len()) as u32).to_le_bytes());
    out.extend(body);
    out
}

// ------------------------------------------------------------------ TMX

/// An isometric 3 x 2 map of 64 x 32 tiles (`map_rect` 160 x 80, contract v5 §19.26.6) using
/// `tiles.tsx`.
pub fn tmx_isometric() -> Vec<u8> {
    br#"<?xml version="1.0" encoding="UTF-8"?>
<map version="1.10" tiledversion="1.10.2" orientation="isometric" renderorder="right-down" width="3" height="2" tilewidth="64" tileheight="32" infinite="0" nextlayerid="2" nextobjectid="1">
 <tileset firstgid="1" source="tiles.tsx"/>
 <layer id="1" name="ground" width="3" height="2">
  <data encoding="csv">
1,1,1,
1,1,1
</data>
 </layer>
</map>
"#
    .to_vec()
}

/// One 64 x 32 tile in `tiles.png`.
pub fn tsx_iso() -> Vec<u8> {
    br#"<?xml version="1.0" encoding="UTF-8"?>
<tileset version="1.10" tiledversion="1.10.2" name="iso" tilewidth="64" tileheight="32" tilecount="1" columns="1">
 <image source="tiles.png" width="64" height="32"/>
</tileset>
"#
    .to_vec()
}

// ------------------------------------------------------------------ OBJ

/// An OBJ whose MTL names its diffuse map `WOODTE~1.PNG`, the DOS 8.3 alias of
/// `wood texture.png` beside it (`dir/crate.obj`, `dir/crate.mtl`, `dir/wood texture.png`).
pub fn obj_short(dir: &str) -> Vec<(String, Vec<u8>)> {
    vec![
        (
            format!("{dir}/crate.obj"),
            b"mtllib crate.mtl\nv 0 0 0\nv 1 0 0\nv 1 1 0\nvt 0 0\nvt 1 0\nvt 1 1\n\
              usemtl wood\nf 1/1 2/2 3/3\n"
                .to_vec(),
        ),
        (
            format!("{dir}/crate.mtl"),
            b"newmtl wood\nKd 1 1 1\nmap_Kd WOODTE~1.PNG\n".to_vec(),
        ),
        (
            format!("{dir}/wood texture.png"),
            flat(4, 4, [120, 80, 40, 255]),
        ),
    ]
}
