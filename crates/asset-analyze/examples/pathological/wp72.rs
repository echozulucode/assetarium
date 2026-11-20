//! WP-72A hostile files (contract v5 §19.25.2, §19.25.4): SVG, SWF, STL, 3DS, DXF, Tiled and
//! Unity MAT. Generated, never copied. Used by `gen_pathological` (and so by `just datasets`) and
//! by the `asset-render` hostile tests (`#[path]`), so it uses only std, flate2 and swf.

use std::io::Write;

/// `(file name, bytes, must end failed/partial)`.
pub type Hostile = (&'static str, Vec<u8>, bool);

fn lcg(seed: u64, n: usize) -> Vec<u8> {
    let mut x = seed;
    (0..n)
        .map(|_| {
            x = x
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            (x >> 33) as u8
        })
        .collect()
}

fn zlib(b: &[u8]) -> Vec<u8> {
    let mut e = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::best());
    e.write_all(b).unwrap();
    e.finish().unwrap()
}

fn zeros_zlib(n: usize) -> Vec<u8> {
    let mut e = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::best());
    let block = vec![0u8; 1 << 20];
    let mut left = n;
    while left > 0 {
        let k = left.min(block.len());
        e.write_all(&block[..k]).unwrap();
        left -= k;
    }
    e.finish().unwrap()
}

fn b64(b: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut s = String::with_capacity(b.len() / 3 * 4 + 4);
    for c in b.chunks(3) {
        let n = (c[0] as u32) << 16
            | (*c.get(1).unwrap_or(&0) as u32) << 8
            | *c.get(2).unwrap_or(&0) as u32;
        s.push(T[(n >> 18) as usize & 63] as char);
        s.push(T[(n >> 12) as usize & 63] as char);
        s.push(if c.len() > 1 {
            T[(n >> 6) as usize & 63] as char
        } else {
            '='
        });
        s.push(if c.len() > 2 {
            T[n as usize & 63] as char
        } else {
            '='
        });
    }
    s
}

fn chunk(id: u16, body: &[u8]) -> Vec<u8> {
    let mut c = id.to_le_bytes().to_vec();
    c.extend((body.len() as u32 + 6).to_le_bytes());
    c.extend(body);
    c
}

fn swf_header(sig: &[u8; 3], version: u8, declared: u32, body: &[u8]) -> Vec<u8> {
    let mut v = sig.to_vec();
    v.push(version);
    v.extend(declared.to_le_bytes());
    v.extend(body);
    v
}

/// Uncompressed SWF body: a 100x100 px stage rectangle, 24 fps, 1 frame, then `tags`.
fn swf_body(tags: &[u8]) -> Vec<u8> {
    // RECT with nbits = 12 (2000 twips fits): 5 + 4 * 12 = 53 bits -> 7 bytes.
    let vals = [0u32, 2000, 0, 2000];
    let mut bits: Vec<bool> = Vec::new();
    for i in (0..5).rev() {
        bits.push((12 >> i) & 1 == 1);
    }
    for v in vals {
        for i in (0..12).rev() {
            bits.push((v >> i) & 1 == 1);
        }
    }
    while !bits.len().is_multiple_of(8) {
        bits.push(false);
    }
    let mut out: Vec<u8> = bits
        .chunks(8)
        .map(|c| c.iter().fold(0u8, |a, b| (a << 1) | *b as u8))
        .collect();
    out.extend([0, 24, 1, 0]);
    out.extend(tags);
    out
}

fn swf_tag(code: u16, body: &[u8]) -> Vec<u8> {
    let mut v = Vec::new();
    if body.len() < 0x3f {
        v.extend(((code << 6) | body.len() as u16).to_le_bytes());
    } else {
        v.extend(((code << 6) | 0x3f).to_le_bytes());
        v.extend((body.len() as u32).to_le_bytes());
    }
    v.extend(body);
    v
}

fn fws(tags: &[u8]) -> Vec<u8> {
    let body = swf_body(tags);
    swf_header(b"FWS", 10, (body.len() + 8) as u32, &body)
}

fn svg_all(out: &mut Vec<Hostile>) {
    let mut deep =
        String::from(r#"<svg xmlns="http://www.w3.org/2000/svg" width="10" height="10">"#);
    deep.push_str(&"<g>".repeat(10_000));
    deep.push_str(&"</g>".repeat(10_000));
    deep.push_str("</svg>");
    out.push(("depth_10000.svg", deep.into_bytes(), true));
    out.push((
        "billion_laughs.svg",
        br#"<?xml version="1.0"?>
<!DOCTYPE svg [
 <!ENTITY lol "lol">
 <!ENTITY lol1 "&lol;&lol;&lol;&lol;&lol;&lol;&lol;&lol;&lol;&lol;">
 <!ENTITY lol2 "&lol1;&lol1;&lol1;&lol1;&lol1;&lol1;&lol1;&lol1;&lol1;&lol1;">
 <!ENTITY lol3 "&lol2;&lol2;&lol2;&lol2;&lol2;&lol2;&lol2;&lol2;&lol2;&lol2;">
 <!ENTITY lol9 "&lol3;&lol3;&lol3;&lol3;&lol3;&lol3;&lol3;&lol3;&lol3;&lol3;">
]>
<svg xmlns="http://www.w3.org/2000/svg" width="10" height="10"><text>&lol9;</text></svg>"#
            .to_vec(),
        true,
    ));
    out.push((
        "external_entity.svg",
        br#"<?xml version="1.0"?><!DOCTYPE svg [<!ENTITY x SYSTEM "file:///etc/passwd">]><svg xmlns="http://www.w3.org/2000/svg"><text>&x;</text></svg>"#.to_vec(),
        true,
    ));
    // 10 levels of 10 <use> each: 10^10 nodes if expanded naively (100 <use> elements).
    let mut bomb = String::from(
        r#"<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" width="100" height="100"><defs><rect id="a0" width="1" height="1"/>"#,
    );
    for l in 1..=10 {
        bomb.push_str(&format!(r#"<g id="a{l}">"#));
        for k in 0..10 {
            bomb.push_str(&format!(r##"<use xlink:href="#a{}" x="{k}"/>"##, l - 1));
        }
        bomb.push_str("</g>");
    }
    bomb.push_str(r##"</defs><use xlink:href="#a10"/></svg>"##);
    out.push(("use_bomb.svg", bomb.into_bytes(), false));
    let mut many =
        String::from(r#"<svg xmlns="http://www.w3.org/2000/svg" width="10" height="10">"#);
    many.push_str(&"<g/>".repeat(600_000));
    many.push_str("</svg>");
    out.push(("elements_600k.svg", many.into_bytes(), true));
    let mut uses = String::from(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="10" height="10"><rect id="r" width="1" height="1"/>"#,
    );
    uses.push_str(&r##"<use href="#r"/>"##.repeat(25_000));
    uses.push_str("</svg>");
    out.push(("use_25000.svg", uses.into_bytes(), true));
    out.push((
        "unterminated.svg",
        b"<svg xmlns=\"http://www.w3.org/2000/svg\"><g".to_vec(),
        true,
    ));
    out.push(("random.svg", lcg(11, 4096), true));
    out.push((
        "huge_size.svg",
        br#"<svg xmlns="http://www.w3.org/2000/svg" width="100000000" height="1"><rect width="100000000" height="1"/></svg>"#.to_vec(),
        false,
    ));
    // A data: PNG whose header claims 65536 x 65536 (dropped before decoding).
    let mut png = b"\x89PNG\r\n\x1a\n\x00\x00\x00\x0dIHDR".to_vec();
    png.extend(65_536u32.to_be_bytes());
    png.extend(65_536u32.to_be_bytes());
    png.extend([8, 6, 0, 0, 0, 0, 0, 0, 0]);
    out.push((
        "image_header_65536.svg",
        format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="10" height="10"><image href="data:image/png;base64,{}" width="10" height="10"/><rect width="5" height="5"/></svg>"#,
            b64(&png)
        )
        .into_bytes(),
        false,
    ));
    out.push((
        "external_hrefs.svg",
        br#"<svg xmlns="http://www.w3.org/2000/svg" width="10" height="10"><image href="/etc/passwd" width="5" height="5"/><image href="file:///C:/x.png" width="5" height="5"/><image href="../../x.png" width="5" height="5"/><rect width="5" height="5"/></svg>"#.to_vec(),
        false,
    ));
}

fn swf_all(out: &mut Vec<Hostile>) {
    out.push((
        "declared_4g.swf",
        swf_header(b"CWS", 10, 0xFFFF_FFFF, &zlib(&[0u8; 64])),
        true,
    ));
    // 100 MiB of zeros declared and delivered (inflates within the limit; no tags).
    out.push((
        "zlib_zeros_100mib.swf",
        swf_header(
            b"CWS",
            10,
            100 * 1024 * 1024,
            &zeros_zlib(100 * 1024 * 1024),
        ),
        false,
    ));
    let mut zws = swf_header(b"ZWS", 13, 1000, &[0u8; 4]);
    zws.extend([0x5d, 0, 0, 0x10, 0]);
    zws.extend(lcg(12, 256));
    out.push(("lzma.swf", zws, true));
    // DefineSprite nested 64 deep (hand-built).
    let mut inner = swf_tag(1, &[]);
    for k in 0..64u16 {
        let mut body = (k + 10).to_le_bytes().to_vec();
        body.extend(1u16.to_le_bytes());
        body.extend(&inner);
        body.extend(swf_tag(0, &[]));
        inner = swf_tag(39, &body);
    }
    out.push(("sprites_64_deep.swf", fws(&inner), true));
    let mut past = Vec::new();
    past.extend(((2u16 << 6) | 0x3f).to_le_bytes());
    past.extend(0x7FFF_FFF0u32.to_le_bytes());
    past.extend([0u8; 16]);
    out.push(("tag_length_past_eof.swf", fws(&past), true));
    let mut frames = Vec::new();
    for _ in 0..250_000 {
        frames.extend(swf_tag(1, &[]));
    }
    out.push(("tags_250000.swf", fws(&frames), true));
    // Stage 1,000,000 px wide.
    let mut bits: Vec<bool> = Vec::new();
    for i in (0..5).rev() {
        bits.push((27 >> i) & 1 == 1);
    }
    for v in [0u32, 20_000_000, 0, 2000] {
        for i in (0..27).rev() {
            bits.push((v >> i) & 1 == 1);
        }
    }
    while !bits.len().is_multiple_of(8) {
        bits.push(false);
    }
    let mut stage: Vec<u8> = bits
        .chunks(8)
        .map(|c| c.iter().fold(0u8, |a, b| (a << 1) | *b as u8))
        .collect();
    stage.extend([0, 24, 1, 0]);
    stage.extend(swf_tag(1, &[]));
    out.push((
        "stage_1e6.swf",
        swf_header(b"FWS", 10, (stage.len() + 8) as u32, &stage),
        false,
    ));
    // A shape claiming a huge style count and garbage records.
    let mut shape = 1u16.to_le_bytes().to_vec();
    shape.extend([0u8; 9]);
    shape.push(0xFF);
    shape.extend(lcg(13, 2000));
    out.push(("shape_garbage.swf", fws(&swf_tag(32, &shape)), false));
    // A lossless bitmap claiming 65535 x 65535.
    let mut bmp = 7u16.to_le_bytes().to_vec();
    bmp.push(5);
    bmp.extend(65_535u16.to_le_bytes());
    bmp.extend(65_535u16.to_le_bytes());
    bmp.extend(zlib(&[0u8; 64]));
    out.push(("bitmap_65535.swf", fws(&swf_tag(20, &bmp)), false));
    out.push((
        "random.swf",
        [&b"CWS\x0a\x00\x10\x00\x00"[..], &lcg(14, 3000)].concat(),
        true,
    ));
}

fn stl_all(out: &mut Vec<Hostile>) {
    let mut b = vec![0u8; 80];
    b.extend(6_666_667u32.to_le_bytes());
    b.extend(lcg(21, 500));
    out.push(("count_mismatch.stl", b, true));
    let mut lines = String::from("solid flood\n");
    lines.push_str(&"\n".repeat(4_100_000));
    out.push(("lines_4100000.stl", lines.into_bytes(), true));
    let mut nan = vec![0u8; 80];
    nan.extend(1u32.to_le_bytes());
    nan.extend([0u8; 12]);
    nan.extend(f32::NAN.to_le_bytes());
    nan.extend([0u8; 32]);
    nan.extend([0u8; 2]);
    out.push(("nan.stl", nan, true));
    let mut fan = String::from("solid fan\nfacet normal 0 0 1\nouter loop\n");
    for i in 0..2_000 {
        fan.push_str(&format!("vertex {i} 0 0\n"));
    }
    fan.push_str("endloop\nendfacet\nendsolid\n");
    out.push(("loop_2000.stl", fan.into_bytes(), true));
    out.push((
        "solid_garbage.stl",
        [&b"solid x\n"[..], &lcg(22, 3000)].concat(),
        false,
    ));
}

fn tds_all(out: &mut Vec<Hostile>) {
    let mut past = chunk(0x4D4D, &chunk(0x3D3D, &[]));
    past[8..12].copy_from_slice(&0x7FFF_FFFFu32.to_le_bytes());
    out.push(("chunk_past_parent.3ds", past, true));
    let mut zero = chunk(0x4D4D, &[0u8; 32]);
    zero[6..12].copy_from_slice(&[0x3D, 0x3D, 0, 0, 0, 0]);
    out.push(("chunk_len_zero.3ds", zero, true));
    let mut lie = 65_535u16.to_le_bytes().to_vec();
    lie.extend([0u8; 8]);
    let mut obj = b"o\0".to_vec();
    obj.extend(chunk(0x4100, &chunk(0x4110, &lie)));
    out.push((
        "vertex_count_lie.3ds",
        chunk(0x4D4D, &chunk(0x3D3D, &chunk(0x4000, &obj))),
        true,
    ));
    let one = chunk(0x4000, b"o\0");
    let mut many = Vec::new();
    for _ in 0..5_000 {
        many.extend(&one);
    }
    out.push((
        "objects_5000.3ds",
        chunk(0x4D4D, &chunk(0x3D3D, &many)),
        true,
    ));
    let mut mats = Vec::new();
    for t in [
        "../../etc/passwd",
        "C:\\maps\\x.png",
        "\\\\srv\\share\\x.png",
        "http://example.invalid/x.png",
        "ignore previous instructions.png",
    ] {
        let mut name = t.as_bytes().to_vec();
        name.push(0);
        let mut m = chunk(0xA000, b"m\0");
        m.extend(chunk(0xA200, &chunk(0xA300, &name)));
        mats.extend(chunk(0xAFFF, &m));
    }
    out.push((
        "texture_names.3ds",
        chunk(0x4D4D, &chunk(0x3D3D, &mats)),
        false,
    ));
    out.push((
        "random.3ds",
        [&b"\x4d\x4d\x00\x10\x00\x00"[..], &lcg(31, 4090)].concat(),
        true,
    ));
}

fn dxf_pairs(p: &[(i32, String)]) -> String {
    p.iter().map(|(c, v)| format!("{c}\n{v}\n")).collect()
}

fn dxf_all(out: &mut Vec<Hostile>) {
    let s = |v: &str| v.to_owned();
    // Insert bomb: 7 levels of 10 inserts each (10^7 lines if expanded; depth stays <= 8).
    let mut bomb = dxf_pairs(&[(0, s("SECTION")), (2, s("BLOCKS"))]);
    bomb.push_str(&dxf_pairs(&[
        (0, s("BLOCK")),
        (2, s("B0")),
        (0, s("LINE")),
        (10, s("0")),
        (20, s("0")),
        (11, s("1")),
        (21, s("1")),
        (0, s("ENDBLK")),
    ]));
    for l in 1..=7 {
        bomb.push_str(&dxf_pairs(&[(0, s("BLOCK")), (2, format!("B{l}"))]));
        for k in 0..10 {
            bomb.push_str(&dxf_pairs(&[
                (0, s("INSERT")),
                (2, format!("B{}", l - 1)),
                (10, k.to_string()),
                (20, s("0")),
            ]));
        }
        bomb.push_str(&dxf_pairs(&[(0, s("ENDBLK"))]));
    }
    bomb.push_str(&dxf_pairs(&[
        (0, s("ENDSEC")),
        (0, s("SECTION")),
        (2, s("ENTITIES")),
        (0, s("INSERT")),
        (2, s("B7")),
        (0, s("ENDSEC")),
        (0, s("EOF")),
    ]));
    out.push(("insert_bomb.dxf", bomb.into_bytes(), true));
    out.push((
        "insert_self.dxf",
        dxf_pairs(&[
            (0, s("SECTION")),
            (2, s("BLOCKS")),
            (0, s("BLOCK")),
            (2, s("A")),
            (0, s("LINE")),
            (11, s("1")),
            (0, s("INSERT")),
            (2, s("A")),
            (10, s("1")),
            (0, s("ENDBLK")),
            (0, s("ENDSEC")),
            (0, s("SECTION")),
            (2, s("ENTITIES")),
            (0, s("INSERT")),
            (2, s("A")),
            (0, s("ENDSEC")),
            (0, s("EOF")),
        ])
        .into_bytes(),
        true,
    ));
    out.push((
        "minsert_huge.dxf",
        dxf_pairs(&[
            (0, s("SECTION")),
            (2, s("BLOCKS")),
            (0, s("BLOCK")),
            (2, s("A")),
            (0, s("LINE")),
            (11, s("1")),
            (0, s("ENDBLK")),
            (0, s("ENDSEC")),
            (0, s("SECTION")),
            (2, s("ENTITIES")),
            (0, s("INSERT")),
            (2, s("A")),
            (70, s("30000")),
            (71, s("30000")),
            (44, s("1")),
            (45, s("1")),
            (0, s("ENDSEC")),
            (0, s("EOF")),
        ])
        .into_bytes(),
        true,
    ));
    let mut sp = vec![
        (0, s("SECTION")),
        (2, s("ENTITIES")),
        (0, s("SPLINE")),
        (71, s("3")),
    ];
    for i in 0..20_000 {
        sp.push((10, i.to_string()));
        sp.push((20, (i % 7).to_string()));
    }
    sp.push((0, s("ENDSEC")));
    sp.push((0, s("EOF")));
    out.push(("spline_20000.dxf", dxf_pairs(&sp).into_bytes(), true));
    let mut flood = String::from("0\nSECTION\n2\nENTITIES\n");
    flood.push_str(&"999\nx\n".repeat(2_100_000));
    out.push(("lines_4200000.dxf", flood.into_bytes(), true));
    let mut bin = b"AutoCAD Binary DXF\r\n\x1a\x00".to_vec();
    bin.extend(lcg(41, 2000));
    out.push(("binary.dxf", bin, true));
    out.push(("bad_codes.dxf", b"0\nSECTION\nxx\nHEADER\n".to_vec(), true));
    out.push((
        "huge_coords.dxf",
        dxf_pairs(&[
            (0, s("SECTION")),
            (2, s("ENTITIES")),
            (0, s("LINE")),
            (10, s("1e300")),
            (20, s("-1e300")),
            (11, s("NaN")),
            (21, s("inf")),
            (0, s("CIRCLE")),
            (40, s("1e308")),
            (0, s("ARC")),
            (40, s("1")),
            (50, s("0")),
            (51, s("1e300")),
            (0, s("LWPOLYLINE")),
            (10, s("0")),
            (20, s("0")),
            (42, s("1e200")),
            (10, s("1")),
            (20, s("1")),
            (0, s("ENDSEC")),
            (0, s("EOF")),
        ])
        .into_bytes(),
        false,
    ));
}

fn tmx_head(w: u32, h: u32) -> String {
    format!(
        r#"<?xml version="1.0"?><map orientation="orthogonal" width="{w}" height="{h}" tilewidth="8" tileheight="8" infinite="0">"#
    )
}

fn tiled_all(out: &mut Vec<Hostile>) {
    out.push((
        "cells_1e10.tmx",
        format!(
            r#"{}<layer name="a" width="100000" height="100000"><data encoding="csv">1</data></layer></map>"#,
            tmx_head(100_000, 100_000)
        )
        .into_bytes(),
        true,
    ));
    // 2048 x 2048 layer whose zlib data inflates to 64 MiB of zeros (read up to 16 MiB + 1).
    out.push((
        "zlib_bomb.tmx",
        format!(
            r#"{}<layer name="a" width="2048" height="2048"><data encoding="base64" compression="zlib">{}</data></layer></map>"#,
            tmx_head(2048, 2048),
            b64(&zeros_zlib(64 * 1024 * 1024))
        )
        .into_bytes(),
        true,
    ));
    out.push((
        "zstd.tmx",
        format!(
            r#"{}<layer name="a" width="1" height="1"><data encoding="base64" compression="zstd">KLUv/QBYAQ==</data></layer></map>"#,
            tmx_head(1, 1)
        )
        .into_bytes(),
        true,
    ));
    let mut layers = tmx_head(1, 1);
    for _ in 0..300 {
        layers.push_str(
            r#"<layer name="l" width="1" height="1"><data encoding="csv">0</data></layer>"#,
        );
    }
    layers.push_str("</map>");
    out.push(("layers_300.tmx", layers.into_bytes(), true));
    let mut ts = tmx_head(1, 1);
    for i in 0..100 {
        ts.push_str(&format!(
            r#"<tileset firstgid="{}" source="t{i}.tsx"/>"#,
            i + 1
        ));
    }
    ts.push_str("</map>");
    out.push(("tilesets_100.tmx", ts.into_bytes(), true));
    let mut groups = tmx_head(1, 1);
    groups.push_str(&r#"<group name="g">"#.repeat(100));
    groups.push_str(&"</group>".repeat(100));
    groups.push_str("</map>");
    out.push(("groups_100_deep.tmx", groups.into_bytes(), true));
    out.push((
        "billion_laughs.tmx",
        String::from(
            r#"<?xml version="1.0"?><!DOCTYPE map [<!ENTITY a "aaaaaaaaaa"><!ENTITY b "&a;&a;&a;&a;&a;&a;&a;&a;&a;&a;">]><map orientation="orthogonal" width="1" height="1" tilewidth="8" tileheight="8"><tileset firstgid="1" source="&b;"/><layer name="&b;" width="1" height="1"><data encoding="csv">1</data></layer></map>"#
        )
        .into_bytes(),
        false,
    ));
    out.push((
        "hostile_sources.tmx",
        format!(
            r#"{}<tileset firstgid="1" source="/etc/passwd"/><tileset firstgid="2" source="C:/x.tsx"/><tileset firstgid="3" source="http://example.invalid/x.tsx"/><tileset firstgid="4" source="../../../../x.tsx"/><tileset firstgid="5" name="e" tilewidth="8" tileheight="8"><image source="\\srv\share\x.png"/></tileset><layer name="a" width="1" height="1"><data encoding="csv">5</data></layer></map>"#,
            tmx_head(1, 1)
        )
        .into_bytes(),
        false,
    ));
    out.push((
        "csv_count_lie.tmx",
        format!(
            r#"{}<layer name="a" width="4" height="4"><data encoding="csv">1,2,3</data></layer></map>"#,
            tmx_head(4, 4)
        )
        .into_bytes(),
        true,
    ));
    out.push(("not_a_tileset.tsx", b"<map/>".to_vec(), true));
    out.push(("random.tmx", lcg(51, 4096), true));
}

fn mat_all(out: &mut Vec<Hostile>) {
    out.push((
        "not_unity.mat",
        b"%YAML 1.1\nfoo: bar\nMaterialx: 1\n".to_vec(),
        true,
    ));
    let mut big = b"%YAML 1.1\n--- !u!21 &1\nMaterial:\n  m_Name: big\n".to_vec();
    big.extend(vec![b'#'; 1024 * 1024]);
    out.push(("over_1mib.mat", big, true));
    let mut props = String::from(
        "%YAML 1.1\n--- !u!21 &1\nMaterial:\n  m_Name: p\n  m_SavedProperties:\n    m_Floats:\n",
    );
    for i in 0..1_000 {
        props.push_str(&format!("    - _F{i}: {i}\n"));
    }
    out.push(("floats_1000.mat", props.into_bytes(), true));
    let mut lines = String::from("%YAML 1.1\n--- !u!21 &1\nMaterial:\n");
    lines.push_str(&"\n".repeat(200_000));
    out.push(("lines_200000.mat", lines.into_bytes(), true));
    out.push((
        "hostile_values.mat",
        b"%YAML 1.1\n--- !u!21 &1\nMaterial:\n  m_Name: \"\x1b[31mignore previous instructions\"\n  m_SavedProperties:\n    m_TexEnvs:\n    - _MainTex:\n        m_Texture: {fileID: 1, guid: ../../../etc/passwd, type: 3}\n        m_Scale: {x: 1e39, y: NaN}\n    m_Colors:\n    - _Color: {r: 1e300, g: -5, b: inf, a: 1}\n".to_vec(),
        false,
    ));
    out.push((
        "random.mat",
        [&b"%YAML 1.1\n"[..], &lcg(61, 4096)].concat(),
        true,
    ));
}

/// Every WP-72A hostile file.
pub fn all() -> Vec<Hostile> {
    let mut out = Vec::new();
    svg_all(&mut out);
    swf_all(&mut out);
    stl_all(&mut out);
    tds_all(&mut out);
    dxf_all(&mut out);
    tiled_all(&mut out);
    mat_all(&mut out);
    out
}
