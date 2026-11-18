//! Synthetic fixture writers for the WP-41 tests. Nothing here reads a file outside
//! `tests/fixtures/wp41/` and nothing comes from a commercial pack.
#![allow(dead_code)]

use std::cell::RefCell;
use std::collections::HashMap;

use asset_analyze::{AnalysisEnvelope, AnalysisStatus, Limits};
use serde_json::{json, Value};

pub fn fixture(name: &str) -> Vec<u8> {
    let p = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/wp41")
        .join(name);
    std::fs::read(&p).unwrap_or_else(|e| panic!("{}: {e}", p.display()))
}

/// A fetch that serves a fixed set of files and records every request.
pub struct Files {
    pub files: HashMap<String, Vec<u8>>,
    pub log: RefCell<Vec<String>>,
}

impl Files {
    pub fn new(files: &[(&str, Vec<u8>)]) -> Files {
        Files {
            files: files
                .iter()
                .map(|(k, v)| (k.to_string(), v.clone()))
                .collect(),
            log: RefCell::new(Vec::new()),
        }
    }
    pub fn get(&self, uri: &str) -> Result<Vec<u8>, String> {
        self.log.borrow_mut().push(uri.to_owned());
        self.files
            .get(uri)
            .cloned()
            .ok_or_else(|| "not found".to_owned())
    }
    pub fn requested(&self) -> Vec<String> {
        self.log.borrow().clone()
    }
}

pub fn run(ext: &str, name: &str, bytes: &[u8], files: &Files) -> AnalysisEnvelope {
    let f = |u: &str| files.get(u);
    asset_analyze::analyze(ext, name, bytes, &f, &Limits::default()).expect("analyzer exists")
}

pub fn facts(e: &AnalysisEnvelope) -> &Value {
    &e.facts
}

pub fn assert_ok(e: &AnalysisEnvelope) {
    assert_eq!(e.status, AnalysisStatus::Ok, "{:?} {:?}", e.reason, e.facts);
}

// ------------------------------------------------------------------ glTF

fn f32s(v: &[f32]) -> Vec<u8> {
    v.iter().flat_map(|x| x.to_le_bytes()).collect()
}

/// Buffer: primitive A positions (4 verts, 48 B), A indices (6 x u16, 12 B), primitive B
/// positions (5 verts, 60 B).
pub fn geo_bin() -> Vec<u8> {
    let mut b = f32s(&[0., 0., 0., 1., 0., 0., 1., 1., 0., 0., 1., 0.]);
    for i in [0u16, 1, 2, 0, 2, 3] {
        b.extend(i.to_le_bytes());
    }
    b.extend(f32s(&[
        0., 0., 0., 1., 0., 0., 0., 1., 0., 1., 1., 0., 0.5, 0.5, 2.,
    ]));
    assert_eq!(b.len(), 120);
    b
}

/// Strip + indexed primitives under a node translated by (10, 0, 0). A declares min/max, B does
/// not (its bounds must be read from the buffer).
pub fn geo_json(buffer_uri: Option<&str>) -> Value {
    let mut buffer = json!({"byteLength": 120});
    if let Some(u) = buffer_uri {
        buffer["uri"] = json!(u);
    }
    json!({
        "asset": {"version": "2.0"},
        "scene": 0,
        "scenes": [{"nodes": [0]}],
        "nodes": [
            {"name": "parent", "translation": [10.0, 0.0, 0.0], "children": [1]},
            {"name": "child", "mesh": 0}
        ],
        "meshes": [{"name": "m", "primitives": [
            {"attributes": {"POSITION": 0}, "indices": 1, "mode": 4},
            {"attributes": {"POSITION": 2}, "mode": 5}
        ]}],
        "accessors": [
            {"bufferView": 0, "componentType": 5126, "count": 4, "type": "VEC3",
             "min": [0.0, 0.0, 0.0], "max": [1.0, 1.0, 0.0]},
            {"bufferView": 1, "componentType": 5123, "count": 6, "type": "SCALAR"},
            {"bufferView": 2, "componentType": 5126, "count": 5, "type": "VEC3"}
        ],
        "bufferViews": [
            {"buffer": 0, "byteOffset": 0, "byteLength": 48},
            {"buffer": 0, "byteOffset": 48, "byteLength": 12},
            {"buffer": 0, "byteOffset": 60, "byteLength": 60}
        ],
        "buffers": [buffer]
    })
}

pub fn glb(json: &Value, bin: Option<&[u8]>) -> Vec<u8> {
    let mut j = serde_json::to_vec(json).unwrap();
    while !j.len().is_multiple_of(4) {
        j.push(b' ');
    }
    let mut out = Vec::new();
    let total = 12 + 8 + j.len() + bin.map(|b| 8 + ((b.len() + 3) & !3)).unwrap_or(0);
    out.extend(b"glTF");
    out.extend(2u32.to_le_bytes());
    out.extend((total as u32).to_le_bytes());
    out.extend((j.len() as u32).to_le_bytes());
    out.extend(0x4E4F534Au32.to_le_bytes());
    out.extend(&j);
    if let Some(b) = bin {
        let padded = (b.len() + 3) & !3;
        out.extend((padded as u32).to_le_bytes());
        out.extend(0x004E4942u32.to_le_bytes());
        out.extend(b);
        out.resize(out.len() + padded - b.len(), 0);
    }
    out
}

/// Skinned model: joints `Root`, `upperarm.l`, `mixamorig:Hand`; clip `Idle` with one channel
/// and an empty clip with none.
pub fn skinned_json() -> Value {
    json!({
        "asset": {"version": "2.0"},
        "scene": 0,
        "scenes": [{"nodes": [0, 3]}],
        "nodes": [
            {"name": "Root", "children": [1]},
            {"name": "upperarm.l", "children": [2]},
            {"name": "mixamorig:Hand"},
            {"name": "body", "mesh": 0, "skin": 0}
        ],
        "meshes": [{"primitives": [{"attributes": {"POSITION": 0}}]}],
        "skins": [{"joints": [0, 1, 2]}],
        "accessors": [
            {"bufferView": 0, "componentType": 5126, "count": 4, "type": "VEC3",
             "min": [0.0, 0.0, 0.0], "max": [1.0, 1.0, 0.0]},
            {"bufferView": 1, "componentType": 5126, "count": 2, "type": "SCALAR",
             "min": [0.0], "max": [1.5]},
            {"bufferView": 2, "componentType": 5126, "count": 2, "type": "VEC3"}
        ],
        "bufferViews": [
            {"buffer": 0, "byteOffset": 0, "byteLength": 48},
            {"buffer": 0, "byteOffset": 48, "byteLength": 8},
            {"buffer": 0, "byteOffset": 56, "byteLength": 24}
        ],
        "buffers": [{"uri": "skin.bin", "byteLength": 80}],
        "animations": [
            {"name": "Idle",
             "samplers": [{"input": 1, "output": 2}],
             "channels": [{"sampler": 0, "target": {"node": 1, "path": "translation"}}]},
            {"name": "Empty", "samplers": [], "channels": []}
        ]
    })
}

// ------------------------------------------------------------------ FBX

pub enum P {
    I32(i32),
    I64(i64),
    F64(f64),
    Str(String),
    /// Uncompressed `d` array.
    ArrD(Vec<f64>),
    /// Uncompressed `i` array.
    ArrI(Vec<i32>),
    /// A `d` array stored with encoding 1: header says `len` elements, data is junk bytes.
    Compressed {
        len: u32,
        junk: usize,
    },
}

pub struct N {
    pub name: String,
    pub props: Vec<P>,
    pub kids: Vec<N>,
}

pub fn n(name: &str, props: Vec<P>, kids: Vec<N>) -> N {
    N {
        name: name.into(),
        props,
        kids,
    }
}

pub fn s(x: &str) -> P {
    P::Str(x.into())
}

fn put_node(out: &mut Vec<u8>, node: &N, wide: bool) {
    let start = out.len();
    let hdr = if wide { 25 } else { 13 };
    out.resize(start + hdr, 0);
    out.extend(node.name.as_bytes());
    let props_start = out.len();
    for p in &node.props {
        match p {
            P::I32(v) => {
                out.push(b'I');
                out.extend(v.to_le_bytes());
            }
            P::I64(v) => {
                out.push(b'L');
                out.extend(v.to_le_bytes());
            }
            P::F64(v) => {
                out.push(b'D');
                out.extend(v.to_le_bytes());
            }
            P::Str(v) => {
                out.push(b'S');
                out.extend((v.len() as u32).to_le_bytes());
                out.extend(v.as_bytes());
            }
            P::ArrD(v) => {
                out.push(b'd');
                out.extend((v.len() as u32).to_le_bytes());
                out.extend(0u32.to_le_bytes());
                out.extend((v.len() as u32 * 8).to_le_bytes());
                for x in v {
                    out.extend(x.to_le_bytes());
                }
            }
            P::ArrI(v) => {
                out.push(b'i');
                out.extend((v.len() as u32).to_le_bytes());
                out.extend(0u32.to_le_bytes());
                out.extend((v.len() as u32 * 4).to_le_bytes());
                for x in v {
                    out.extend(x.to_le_bytes());
                }
            }
            P::Compressed { len, junk } => {
                out.push(b'd');
                out.extend(len.to_le_bytes());
                out.extend(1u32.to_le_bytes());
                out.extend((*junk as u32).to_le_bytes());
                out.extend(std::iter::repeat_n(0x78u8, *junk));
            }
        }
    }
    let props_len = out.len() - props_start;
    for k in &node.kids {
        put_node(out, k, wide);
    }
    if !node.kids.is_empty() {
        out.resize(out.len() + hdr, 0); // null record
    }
    let end = out.len() as u64;
    if wide {
        out[start..start + 8].copy_from_slice(&end.to_le_bytes());
        out[start + 8..start + 16].copy_from_slice(&(node.props.len() as u64).to_le_bytes());
        out[start + 16..start + 24].copy_from_slice(&(props_len as u64).to_le_bytes());
        out[start + 24] = node.name.len() as u8;
    } else {
        out[start..start + 4].copy_from_slice(&(end as u32).to_le_bytes());
        out[start + 4..start + 8].copy_from_slice(&(node.props.len() as u32).to_le_bytes());
        out[start + 8..start + 12].copy_from_slice(&(props_len as u32).to_le_bytes());
        out[start + 12] = node.name.len() as u8;
    }
}

pub fn fbx_binary(version: u32, top: &[N]) -> Vec<u8> {
    let wide = version >= 7500;
    let mut out = b"Kaydara FBX Binary  \0\x1a\0".to_vec();
    out.extend(version.to_le_bytes());
    for node in top {
        put_node(&mut out, node, wide);
    }
    out.resize(out.len() + if wide { 25 } else { 13 }, 0);
    out
}

fn obj_name(name: &str, class: &str) -> P {
    P::Str(format!("{name}\0\u{1}{class}"))
}

/// A small but complete scene: 2 geometries (one with a compressed Vertices/index array), a
/// material, a texture + video naming the same file (absolute `FileName`), 2 bones, 2 stacks of
/// which only one reaches a curve.
pub fn fbx_scene() -> Vec<N> {
    let abs = "C:\\Users\\artist\\Export Files\\textures\\knight_texture.png";
    vec![
        n(
            "GlobalSettings",
            vec![],
            vec![n(
                "Properties70",
                vec![],
                vec![
                    n(
                        "P",
                        vec![s("UpAxis"), s("int"), s("Integer"), s(""), P::I32(1)],
                        vec![],
                    ),
                    n(
                        "P",
                        vec![
                            s("UnitScaleFactor"),
                            s("double"),
                            s("Number"),
                            s(""),
                            P::F64(2.5),
                        ],
                        vec![],
                    ),
                ],
            )],
        ),
        n(
            "Objects",
            vec![],
            vec![
                n(
                    "Geometry",
                    vec![P::I64(1), obj_name("Cube", "Geometry"), s("Mesh")],
                    vec![
                        n("Vertices", vec![P::ArrD(vec![0.0; 24])], vec![]),
                        n(
                            "PolygonVertexIndex",
                            vec![P::ArrI(vec![0, 1, 2, -4, 4, 5, 6, -8])],
                            vec![],
                        ),
                    ],
                ),
                n(
                    "Geometry",
                    vec![P::I64(2), obj_name("Big", "Geometry"), s("Mesh")],
                    vec![
                        n(
                            "Vertices",
                            vec![P::Compressed { len: 300, junk: 40 }],
                            vec![],
                        ),
                        n(
                            "PolygonVertexIndex",
                            vec![P::Compressed { len: 300, junk: 40 }],
                            vec![],
                        ),
                    ],
                ),
                n(
                    "Geometry",
                    vec![P::I64(9), obj_name("Shape", "Geometry"), s("Shape")],
                    vec![n("Vertices", vec![P::ArrD(vec![0.0; 3000])], vec![])],
                ),
                n(
                    "Material",
                    vec![P::I64(10), obj_name("Metal", "Material"), s("")],
                    vec![],
                ),
                n(
                    "Texture",
                    vec![P::I64(11), obj_name("Tex", "Texture"), s("")],
                    vec![
                        n("FileName", vec![s(abs)], vec![]),
                        n("RelativeFilename", vec![s("knight_texture.png")], vec![]),
                    ],
                ),
                n(
                    "Video",
                    vec![P::I64(12), obj_name("Vid", "Video"), s("Clip")],
                    vec![
                        n("FileName", vec![s(abs)], vec![]),
                        n("RelativeFilename", vec![s("knight_texture.png")], vec![]),
                    ],
                ),
                n(
                    "Texture",
                    vec![P::I64(13), obj_name("Only abs", "Texture"), s("")],
                    vec![n("FileName", vec![s("D:/art/only_abs.png")], vec![])],
                ),
                n(
                    "Model",
                    vec![
                        P::I64(20),
                        obj_name("mixamorig:Hips", "Model"),
                        s("LimbNode"),
                    ],
                    vec![],
                ),
                n(
                    "Model",
                    vec![P::I64(21), obj_name("upperarm.l", "Model"), s("LimbNode")],
                    vec![],
                ),
                n(
                    "Model",
                    vec![P::I64(22), obj_name("Mesh", "Model"), s("Mesh")],
                    vec![],
                ),
                n(
                    "AnimationStack",
                    vec![P::I64(100), obj_name("Idle", "AnimStack"), s("")],
                    vec![],
                ),
                n(
                    "AnimationStack",
                    vec![P::I64(101), obj_name("NoCurves", "AnimStack"), s("")],
                    vec![],
                ),
                n(
                    "AnimationLayer",
                    vec![P::I64(200), obj_name("L", "AnimLayer"), s("")],
                    vec![],
                ),
                n(
                    "AnimationCurveNode",
                    vec![P::I64(300), obj_name("T", "AnimCurveNode"), s("")],
                    vec![],
                ),
                n(
                    "AnimationCurve",
                    vec![P::I64(400), obj_name("", "AnimCurve"), s("")],
                    vec![],
                ),
            ],
        ),
        n(
            "Connections",
            vec![],
            vec![
                n(
                    "C",
                    vec![s("OP"), P::I64(400), P::I64(300), s("d|X")],
                    vec![],
                ),
                n("C", vec![s("OO"), P::I64(300), P::I64(200)], vec![]),
                n("C", vec![s("OO"), P::I64(200), P::I64(100)], vec![]),
                n("C", vec![s("OO"), P::I64(11), P::I64(10)], vec![]),
            ],
        ),
    ]
}

pub fn fbx_ascii_scene() -> String {
    let abs = "C:\\\\Users\\\\artist\\\\Export Files\\\\textures\\\\knight_texture.png";
    format!(
        r#"; FBX 7.4.0 project file
; ----------------------------------------------------
FBXHeaderExtension:  {{
	FBXHeaderVersion: 1003
	FBXVersion: 7400
}}
GlobalSettings:  {{
	Version: 1000
	Properties70:  {{
		P: "UpAxis", "int", "Integer", "",1
		P: "UnitScaleFactor", "double", "Number", "",2.5
	}}
}}
Objects:  {{
	Geometry: 1, "Geometry::Cube", "Mesh" {{
		Vertices: *24 {{
			a: 0,0,0,0,0,0,0,0,0,0,0,0,
			0,0,0,0,0,0,0,0,0,0,0,0
		}}
		PolygonVertexIndex: *8 {{
			a: 0,1,2,-4,4,5,6,-8
		}}
	}}
	Geometry: 2, "Geometry::Big", "Mesh" {{
		Vertices: *300 {{
			a: 0
		}}
		PolygonVertexIndex: *300 {{
			a: 0
		}}
	}}
	Material: 10, "Material::Metal", "" {{
		Version: 102
	}}
	Texture: 11, "Texture::Tex", "" {{
		Type: "TextureVideoClip"
		FileName: "{abs}"
		RelativeFilename: "knight_texture.png"
	}}
	Video: 12, "Video::Vid", "Clip" {{
		FileName: "{abs}"
		RelativeFilename: "knight_texture.png"
	}}
	Texture: 13, "Texture::Only abs", "" {{
		FileName: "D:/art/only_abs.png"
	}}
	Model: 20, "Model::mixamorig:Hips", "LimbNode" {{
		Version: 232
	}}
	Model: 21, "Model::upperarm.l", "LimbNode" {{
	}}
	Model: 22, "Model::Mesh", "Mesh" {{
	}}
	AnimationStack: 100, "AnimStack::Idle", "" {{
	}}
	AnimationStack: 101, "AnimStack::NoCurves", "" {{
	}}
	AnimationLayer: 200, "AnimLayer::L", "" {{
	}}
	AnimationCurveNode: 300, "AnimCurveNode::T", "" {{
	}}
	AnimationCurve: 400, "AnimCurve::", "" {{
	}}
}}
Connections:  {{
	C: "OP",400,300, "d|X"
	C: "OO",300,200
	C: "OO",200,100
}}
"#
    )
}

// ------------------------------------------------------------------ audio

pub fn wav_pcm16(rate: u32, ch: u16, samples: &[i16], smpl: Option<(u32, u32)>) -> Vec<u8> {
    let data_len = samples.len() * 2;
    let mut out = Vec::new();
    out.extend(b"RIFF");
    out.extend(0u32.to_le_bytes());
    out.extend(b"WAVE");
    out.extend(b"fmt ");
    out.extend(16u32.to_le_bytes());
    out.extend(1u16.to_le_bytes());
    out.extend(ch.to_le_bytes());
    out.extend(rate.to_le_bytes());
    out.extend((rate * ch as u32 * 2).to_le_bytes());
    out.extend((ch * 2).to_le_bytes());
    out.extend(16u16.to_le_bytes());
    if let Some((a, b)) = smpl {
        out.extend(b"smpl");
        out.extend(60u32.to_le_bytes());
        let mut body = vec![0u8; 60];
        body[28..32].copy_from_slice(&1u32.to_le_bytes());
        body[44..48].copy_from_slice(&a.to_le_bytes());
        body[48..52].copy_from_slice(&b.to_le_bytes());
        out.extend(body);
    }
    out.extend(b"data");
    out.extend((data_len as u32).to_le_bytes());
    for x in samples {
        out.extend(x.to_le_bytes());
    }
    let total = (out.len() - 8) as u32;
    out[4..8].copy_from_slice(&total.to_le_bytes());
    out
}

pub fn sine(rate: u32, secs: f32) -> Vec<i16> {
    (0..(rate as f32 * secs) as usize)
        .map(|i| ((i as f32 * 440.0 * std::f32::consts::TAU / rate as f32).sin() * 16000.0) as i16)
        .collect()
}

// ------------------------------------------------------------------ images

pub fn encode(img: &image::DynamicImage, fmt: image::ImageFormat) -> Vec<u8> {
    let mut c = std::io::Cursor::new(Vec::new());
    img.write_to(&mut c, fmt).unwrap();
    c.into_inner()
}

pub fn rgba_img(w: u32, h: u32, f: impl Fn(u32, u32) -> [u8; 4]) -> image::RgbaImage {
    image::RgbaImage::from_fn(w, h, |x, y| image::Rgba(f(x, y)))
}

pub fn crc32(data: &[u8]) -> u32 {
    let mut c = 0xFFFF_FFFFu32;
    for &b in data {
        c ^= b as u32;
        for _ in 0..8 {
            c = if c & 1 != 0 {
                0xEDB8_8320 ^ (c >> 1)
            } else {
                c >> 1
            };
        }
    }
    !c
}

pub fn png_chunk(out: &mut Vec<u8>, ty: &[u8; 4], data: &[u8]) {
    out.extend((data.len() as u32).to_be_bytes());
    let mut body = ty.to_vec();
    body.extend(data);
    out.extend(&body);
    out.extend(crc32(&body).to_be_bytes());
}

/// PNG with an IHDR of the given size and an 8-byte (invalid) IDAT.
pub fn png_header_only(w: u32, h: u32) -> Vec<u8> {
    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut ihdr = Vec::new();
    ihdr.extend(w.to_be_bytes());
    ihdr.extend(h.to_be_bytes());
    ihdr.extend([8, 6, 0, 0, 0]);
    png_chunk(&mut out, b"IHDR", &ihdr);
    png_chunk(&mut out, b"IDAT", &[0x78, 0x9c, 0, 0, 0, 0, 0, 0]);
    png_chunk(&mut out, b"IEND", &[]);
    out
}
