//! WP-76A1 hostile files and writers: FBX and `.blend` (contract v5 §19.26.2-§19.26.4).
//! Generated, never copied. Used by `gen_pathological` (and so by `just datasets`) and by the
//! `asset-analyze` and `asset-render` WP-76A1 tests (`#[path]`), so it uses only std and flate2.
//!
//! - [`fbxw`]: a binary (7000-7999, raw or zlib arrays) and ASCII 7.x FBX node writer;
//! - [`scene`]: a small FBX scene builder (models, geometry, layer elements, materials,
//!   textures, videos, connections, deformers) over [`fbxw`];
//! - [`blendw`]: `.blend` headers (legacy 4/8-byte pointers, either byte order, and
//!   `BLENDER17-01v`), block heads, a `TEST` thumbnail, and gzip / zstd (Raw_Block) containers;
//! - [`all`]: the hostile set.
#![allow(dead_code)]

use std::io::Write;

/// `(file name, bytes, must end failed/partial)`.
pub type Hostile = (&'static str, Vec<u8>, bool);

fn zlib(b: &[u8]) -> Vec<u8> {
    let mut e = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::best());
    e.write_all(b).unwrap();
    e.finish().unwrap()
}

// ====================================================================== FBX writer

pub mod fbxw {
    /// One property. `Name` is an object name: `Name\0\x01Class` in binary, `"Class::Name"` in
    /// ASCII.
    #[derive(Clone, Debug)]
    pub enum P {
        I(i32),
        L(i64),
        D(f64),
        F(f32),
        Y(i16),
        C(u8),
        S(String),
        Name(String, String),
        R(Vec<u8>),
        ArrD(Vec<f64>),
        ArrF(Vec<f32>),
        ArrI(Vec<i32>),
        ArrL(Vec<i64>),
        /// A hand-made array header: type char, element count, encoding, the compressed-length
        /// field and the payload bytes, written as given (binary only).
        ArrRaw {
            kind: u8,
            len: u32,
            enc: u32,
            clen: u32,
            data: Vec<u8>,
        },
        /// ASCII only: an array whose `*N` count is `len` and whose payload line is `payload`.
        ArrAscii {
            len: u64,
            payload: String,
        },
    }

    #[derive(Clone, Debug)]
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
        P::S(x.into())
    }

    fn arr<T: Copy>(out: &mut Vec<u8>, kind: u8, v: &[T], zlib: bool, enc: impl Fn(T) -> Vec<u8>) {
        let raw: Vec<u8> = v.iter().flat_map(|x| enc(*x)).collect();
        out.push(kind);
        out.extend((v.len() as u32).to_le_bytes());
        if zlib {
            let z = super::zlib(&raw);
            out.extend(1u32.to_le_bytes());
            out.extend((z.len() as u32).to_le_bytes());
            out.extend(z);
        } else {
            out.extend(0u32.to_le_bytes());
            out.extend((raw.len() as u32).to_le_bytes());
            out.extend(raw);
        }
    }

    fn put_node(out: &mut Vec<u8>, node: &N, wide: bool, zlib: bool) {
        let start = out.len();
        let hdr = if wide { 25 } else { 13 };
        out.resize(start + hdr, 0);
        out.extend(node.name.as_bytes());
        let props_start = out.len();
        for p in &node.props {
            match p {
                P::I(v) => {
                    out.push(b'I');
                    out.extend(v.to_le_bytes());
                }
                P::L(v) => {
                    out.push(b'L');
                    out.extend(v.to_le_bytes());
                }
                P::D(v) => {
                    out.push(b'D');
                    out.extend(v.to_le_bytes());
                }
                P::F(v) => {
                    out.push(b'F');
                    out.extend(v.to_le_bytes());
                }
                P::Y(v) => {
                    out.push(b'Y');
                    out.extend(v.to_le_bytes());
                }
                P::C(v) => {
                    out.push(b'C');
                    out.push(*v);
                }
                P::S(v) => {
                    out.push(b'S');
                    out.extend((v.len() as u32).to_le_bytes());
                    out.extend(v.as_bytes());
                }
                P::Name(name, class) => {
                    let v = format!("{name}\0\u{1}{class}");
                    out.push(b'S');
                    out.extend((v.len() as u32).to_le_bytes());
                    out.extend(v.as_bytes());
                }
                P::R(v) => {
                    out.push(b'R');
                    out.extend((v.len() as u32).to_le_bytes());
                    out.extend(v);
                }
                P::ArrD(v) => arr(out, b'd', v, zlib, |x| x.to_le_bytes().to_vec()),
                P::ArrF(v) => arr(out, b'f', v, zlib, |x| x.to_le_bytes().to_vec()),
                P::ArrI(v) => arr(out, b'i', v, zlib, |x| x.to_le_bytes().to_vec()),
                P::ArrL(v) => arr(out, b'l', v, zlib, |x| x.to_le_bytes().to_vec()),
                P::ArrRaw {
                    kind,
                    len,
                    enc,
                    clen,
                    data,
                } => {
                    out.push(*kind);
                    out.extend(len.to_le_bytes());
                    out.extend(enc.to_le_bytes());
                    out.extend(clen.to_le_bytes());
                    out.extend(data);
                }
                P::ArrAscii { .. } => panic!("ArrAscii is ASCII only"),
            }
        }
        let props_len = out.len() - props_start;
        for k in &node.kids {
            put_node(out, k, wide, zlib);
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

    /// Binary FBX: 13-byte records below 7500, 25-byte from 7500; arrays zlib-compressed when
    /// `zlib` is set.
    pub fn binary(version: u32, zlib: bool, top: &[N]) -> Vec<u8> {
        let wide = version >= 7500;
        let mut out = b"Kaydara FBX Binary  \0\x1a\0".to_vec();
        out.extend(version.to_le_bytes());
        for node in top {
            put_node(&mut out, node, wide, zlib);
        }
        out.resize(out.len() + if wide { 25 } else { 13 }, 0);
        out
    }

    fn num(x: f64) -> String {
        format!("{x}")
    }

    fn join(it: impl Iterator<Item = String>) -> String {
        it.collect::<Vec<_>>().join(",")
    }

    fn put_ascii(out: &mut String, node: &N, depth: usize) {
        let ind = "\t".repeat(depth);
        // An array property is the node's only property, written as `*N { a: ... }`.
        let array: Option<(u64, String)> = match node.props.first() {
            Some(P::ArrD(v)) => Some((v.len() as u64, join(v.iter().map(|x| num(*x))))),
            Some(P::ArrF(v)) => Some((v.len() as u64, join(v.iter().map(|x| num(*x as f64))))),
            Some(P::ArrI(v)) => Some((v.len() as u64, join(v.iter().map(|x| x.to_string())))),
            Some(P::ArrL(v)) => Some((v.len() as u64, join(v.iter().map(|x| x.to_string())))),
            Some(P::ArrAscii { len, payload }) => Some((*len, payload.clone())),
            _ => None,
        };
        if let Some((len, payload)) = array {
            out.push_str(&format!(
                "{ind}{}: *{len} {{\n{ind}\ta: {payload}\n{ind}}}\n",
                node.name
            ));
            return;
        }
        let props: Vec<String> = node
            .props
            .iter()
            .map(|p| match p {
                P::I(v) => v.to_string(),
                P::L(v) => v.to_string(),
                P::D(v) => num(*v),
                P::F(v) => num(*v as f64),
                P::Y(v) => v.to_string(),
                P::C(v) => v.to_string(),
                P::S(v) => format!("\"{v}\""),
                P::Name(name, class) => format!("\"{class}::{name}\""),
                _ => String::new(),
            })
            .collect();
        let body = props.join(", ");
        if node.kids.is_empty() {
            if body.is_empty() {
                out.push_str(&format!("{ind}{}:  {{\n{ind}}}\n", node.name));
            } else {
                out.push_str(&format!("{ind}{}: {body}\n", node.name));
            }
        } else {
            out.push_str(&format!("{ind}{}: {body} {{\n", node.name));
            for k in &node.kids {
                put_ascii(out, k, depth + 1);
            }
            out.push_str(&format!("{ind}}}\n"));
        }
    }

    /// ASCII FBX (`; FBX a.b.0 project file`, `FBXVersion: version`).
    pub fn ascii(version: u32, top: &[N]) -> String {
        let mut out = format!(
            "; FBX {}.{}.0 project file\n; ----------------------------------------------------\n\nFBXHeaderExtension:  {{\n\tFBXHeaderVersion: 1003\n\tFBXVersion: {version}\n}}\n",
            version / 1000,
            (version % 1000) / 100
        );
        for node in top {
            put_ascii(&mut out, node, 0);
        }
        out
    }
}

// ====================================================================== FBX scenes

pub mod scene {
    use super::fbxw::{n, s, N, P};

    /// A layer element (`LayerElementNormal` / `LayerElementUV`).
    #[derive(Clone, Debug)]
    pub struct Layer {
        pub mapping: &'static str,
        pub reference: &'static str,
        pub data: Vec<f64>,
        pub index: Option<Vec<i32>>,
    }

    #[derive(Clone, Debug)]
    pub struct Geo {
        pub id: i64,
        pub verts: Vec<f64>,
        pub poly: Vec<i32>,
        pub normals: Option<Layer>,
        pub uvs: Option<Layer>,
        /// `LayerElementMaterial`: mapping and `Materials`.
        pub mats: Option<(&'static str, Vec<i32>)>,
        /// Vertices as `f` instead of `d`.
        pub f32_verts: bool,
    }

    #[derive(Clone, Debug)]
    pub struct Model {
        pub id: i64,
        pub name: String,
        pub ty: &'static str,
        /// `Properties70` vectors (`Lcl Translation`, `PreRotation`, ...).
        pub vecs: Vec<(&'static str, [f64; 3])>,
        pub rotation_order: Option<i32>,
    }

    #[derive(Clone, Debug)]
    pub struct Material {
        pub id: i64,
        pub diffuse: [f64; 3],
        /// Write `Diffuse` (Vector3D) instead of `DiffuseColor`.
        pub old_style: bool,
        pub factor: Option<f64>,
    }

    #[derive(Clone, Debug)]
    pub struct Tex {
        pub id: i64,
        pub rel: Option<String>,
        pub file: Option<String>,
    }

    #[derive(Clone, Debug)]
    pub struct Video {
        pub id: i64,
        pub rel: Option<String>,
        pub file: Option<String>,
        pub content: Option<Vec<u8>>,
    }

    #[derive(Clone, Debug, Default)]
    pub struct Scene {
        /// `(UpAxis, UpAxisSign)`.
        pub up: Option<(i32, i32)>,
        pub unit: Option<f64>,
        pub geos: Vec<Geo>,
        pub models: Vec<Model>,
        pub materials: Vec<Material>,
        pub textures: Vec<Tex>,
        pub videos: Vec<Video>,
        /// `(kind, child, parent, property)`.
        pub conns: Vec<(&'static str, i64, i64, Option<&'static str>)>,
        /// Adds a skin deformer, one cluster, a bind pose and a `LimbNode` bound to geometry
        /// `.0` and model `.1` (the renderer ignores all of it).
        pub skin: Option<(i64, i64)>,
    }

    fn p70_vec(name: &str, ty: &str, v: [f64; 3]) -> N {
        n(
            "P",
            vec![
                s(name),
                s(ty),
                s(""),
                s("A"),
                P::D(v[0]),
                P::D(v[1]),
                P::D(v[2]),
            ],
            vec![],
        )
    }

    fn p70_int(name: &str, v: i32) -> N {
        n(
            "P",
            vec![s(name), s("int"), s("Integer"), s(""), P::I(v)],
            vec![],
        )
    }

    fn layer(kind: &str, data_name: &str, index_name: &str, l: &Layer, uv: bool) -> N {
        let mut kids = vec![
            n("Version", vec![P::I(101)], vec![]),
            n("Name", vec![s(if uv { "UVMap" } else { "" })], vec![]),
            n("MappingInformationType", vec![s(l.mapping)], vec![]),
            n("ReferenceInformationType", vec![s(l.reference)], vec![]),
            n(data_name, vec![P::ArrD(l.data.clone())], vec![]),
        ];
        if let Some(ix) = &l.index {
            kids.push(n(index_name, vec![P::ArrI(ix.clone())], vec![]));
        }
        n(kind, vec![P::I(0)], kids)
    }

    impl Scene {
        pub fn nodes(&self) -> Vec<N> {
            let mut gs = Vec::new();
            if let Some((axis, sign)) = self.up {
                gs.push(p70_int("UpAxis", axis));
                gs.push(p70_int("UpAxisSign", sign));
            }
            if let Some(u) = self.unit {
                gs.push(n(
                    "P",
                    vec![
                        s("UnitScaleFactor"),
                        s("double"),
                        s("Number"),
                        s(""),
                        P::D(u),
                    ],
                    vec![],
                ));
            }
            let mut top = vec![n(
                "GlobalSettings",
                vec![],
                vec![
                    n("Version", vec![P::I(1000)], vec![]),
                    n("Properties70", vec![], gs),
                ],
            )];
            let mut objs = Vec::new();
            for g in &self.geos {
                let mut kids = vec![
                    n(
                        "Vertices",
                        vec![if g.f32_verts {
                            P::ArrF(g.verts.iter().map(|x| *x as f32).collect())
                        } else {
                            P::ArrD(g.verts.clone())
                        }],
                        vec![],
                    ),
                    n("PolygonVertexIndex", vec![P::ArrI(g.poly.clone())], vec![]),
                    n("GeometryVersion", vec![P::I(124)], vec![]),
                ];
                if let Some(l) = &g.normals {
                    kids.push(layer(
                        "LayerElementNormal",
                        "Normals",
                        "NormalsIndex",
                        l,
                        false,
                    ));
                }
                if let Some(l) = &g.uvs {
                    kids.push(layer("LayerElementUV", "UV", "UVIndex", l, true));
                }
                if let Some((mapping, m)) = &g.mats {
                    kids.push(n(
                        "LayerElementMaterial",
                        vec![P::I(0)],
                        vec![
                            n("Version", vec![P::I(101)], vec![]),
                            n("MappingInformationType", vec![s(mapping)], vec![]),
                            n("ReferenceInformationType", vec![s("IndexToDirect")], vec![]),
                            n("Materials", vec![P::ArrI(m.clone())], vec![]),
                        ],
                    ));
                }
                objs.push(n(
                    "Geometry",
                    vec![
                        P::L(g.id),
                        P::Name(format!("g{}", g.id), "Geometry".into()),
                        s("Mesh"),
                    ],
                    kids,
                ));
            }
            for m in &self.models {
                let mut ps: Vec<N> = m
                    .vecs
                    .iter()
                    .map(|(name, v)| {
                        let ty = if name.starts_with("Lcl ") {
                            *name
                        } else {
                            "Vector3D"
                        };
                        p70_vec(name, ty, *v)
                    })
                    .collect();
                if let Some(o) = m.rotation_order {
                    ps.push(n(
                        "P",
                        vec![s("RotationOrder"), s("enum"), s(""), s(""), P::I(o)],
                        vec![],
                    ));
                }
                objs.push(n(
                    "Model",
                    vec![P::L(m.id), P::Name(m.name.clone(), "Model".into()), s(m.ty)],
                    vec![
                        n("Version", vec![P::I(232)], vec![]),
                        n("Properties70", vec![], ps),
                        n("Shading", vec![P::C(b'T')], vec![]),
                    ],
                ));
            }
            for m in &self.materials {
                let mut ps = vec![if m.old_style {
                    n(
                        "P",
                        vec![
                            s("Diffuse"),
                            s("Vector3D"),
                            s("Vector"),
                            s(""),
                            P::D(m.diffuse[0]),
                            P::D(m.diffuse[1]),
                            P::D(m.diffuse[2]),
                        ],
                        vec![],
                    )
                } else {
                    p70_vec("DiffuseColor", "Color", m.diffuse)
                }];
                if let Some(f) = m.factor {
                    ps.push(n(
                        "P",
                        vec![s("DiffuseFactor"), s("Number"), s(""), s("A"), P::D(f)],
                        vec![],
                    ));
                }
                objs.push(n(
                    "Material",
                    vec![
                        P::L(m.id),
                        P::Name(format!("m{}", m.id), "Material".into()),
                        s(""),
                    ],
                    vec![
                        n("Version", vec![P::I(102)], vec![]),
                        n("ShadingModel", vec![s("phong")], vec![]),
                        n("Properties70", vec![], ps),
                    ],
                ));
            }
            for t in &self.textures {
                let mut kids = vec![n("Type", vec![s("TextureVideoClip")], vec![])];
                if let Some(f) = &t.file {
                    kids.push(n("FileName", vec![s(f)], vec![]));
                }
                if let Some(r) = &t.rel {
                    kids.push(n("RelativeFilename", vec![s(r)], vec![]));
                }
                objs.push(n(
                    "Texture",
                    vec![
                        P::L(t.id),
                        P::Name(format!("t{}", t.id), "Texture".into()),
                        s(""),
                    ],
                    kids,
                ));
            }
            for v in &self.videos {
                let mut kids = vec![n("Type", vec![s("Clip")], vec![])];
                if let Some(f) = &v.file {
                    kids.push(n("FileName", vec![s(f)], vec![]));
                }
                if let Some(r) = &v.rel {
                    kids.push(n("RelativeFilename", vec![s(r)], vec![]));
                }
                if let Some(c) = &v.content {
                    kids.push(n("Content", vec![P::R(c.clone())], vec![]));
                }
                objs.push(n(
                    "Video",
                    vec![
                        P::L(v.id),
                        P::Name(format!("v{}", v.id), "Video".into()),
                        s("Clip"),
                    ],
                    kids,
                ));
            }
            let mut conns: Vec<N> = self
                .conns
                .iter()
                .map(|(k, c, p, prop)| {
                    let mut props = vec![s(k), P::L(*c), P::L(*p)];
                    if let Some(x) = prop {
                        props.push(s(x));
                    }
                    n("C", props, vec![])
                })
                .collect();
            if let Some((geo, model)) = self.skin {
                let (skin, cluster, bone, pose) = (90_001, 90_002, 90_003, 90_004);
                let ident: Vec<f64> = (0..16)
                    .map(|i| if i % 5 == 0 { 1.0 } else { 0.0 })
                    .collect();
                objs.push(n(
                    "Model",
                    vec![
                        P::L(bone),
                        P::Name("Bone".into(), "Model".into()),
                        s("LimbNode"),
                    ],
                    vec![n(
                        "Properties70",
                        vec![],
                        vec![p70_vec("Lcl Rotation", "Lcl Rotation", [0.0, 0.0, 45.0])],
                    )],
                ));
                objs.push(n(
                    "Deformer",
                    vec![
                        P::L(skin),
                        P::Name("Skin".into(), "Deformer".into()),
                        s("Skin"),
                    ],
                    vec![n("Version", vec![P::I(101)], vec![])],
                ));
                let nv = self
                    .geos
                    .iter()
                    .find(|g| g.id == geo)
                    .map(|g| g.verts.len() / 3)
                    .unwrap_or(0);
                objs.push(n(
                    "Deformer",
                    vec![
                        P::L(cluster),
                        P::Name("Cluster".into(), "SubDeformer".into()),
                        s("Cluster"),
                    ],
                    vec![
                        n("Indexes", vec![P::ArrI((0..nv as i32).collect())], vec![]),
                        n("Weights", vec![P::ArrD(vec![1.0; nv])], vec![]),
                        n("Transform", vec![P::ArrD(ident.clone())], vec![]),
                        n("TransformLink", vec![P::ArrD(ident.clone())], vec![]),
                    ],
                ));
                objs.push(n(
                    "Pose",
                    vec![
                        P::L(pose),
                        P::Name("Pose".into(), "Pose".into()),
                        s("BindPose"),
                    ],
                    vec![
                        n("NbPoseNodes", vec![P::I(1)], vec![]),
                        n(
                            "PoseNode",
                            vec![],
                            vec![
                                n("Node", vec![P::L(model)], vec![]),
                                n("Matrix", vec![P::ArrD(ident)], vec![]),
                            ],
                        ),
                    ],
                ));
                for (c, p) in [(skin, geo), (cluster, skin), (bone, cluster), (bone, 0)] {
                    conns.push(n("C", vec![s("OO"), P::L(c), P::L(p)], vec![]));
                }
            }
            top.push(n("Objects", vec![], objs));
            top.push(n("Connections", vec![], conns));
            top
        }

        pub fn binary(&self, version: u32, zlib: bool) -> Vec<u8> {
            super::fbxw::binary(version, zlib, &self.nodes())
        }

        pub fn ascii(&self) -> Vec<u8> {
            super::fbxw::ascii(7400, &self.nodes()).into_bytes()
        }

        /// Binary 7400, 7400 zlib, 7500, 7500 zlib and ASCII 7400.
        pub fn encodings(&self) -> Vec<(&'static str, Vec<u8>)> {
            vec![
                ("bin7400", self.binary(7400, false)),
                ("bin7400z", self.binary(7400, true)),
                ("bin7500", self.binary(7500, false)),
                ("bin7500z", self.binary(7500, true)),
                ("ascii7400", self.ascii()),
            ]
        }
    }

    pub fn model(id: i64, name: &str) -> Model {
        Model {
            id,
            name: name.into(),
            ty: "Mesh",
            vecs: Vec::new(),
            rotation_order: None,
        }
    }

    pub fn material(id: i64, diffuse: [f64; 3]) -> Material {
        Material {
            id,
            diffuse,
            old_style: false,
            factor: None,
        }
    }

    pub fn geo(id: i64, verts: Vec<f64>, poly: Vec<i32>) -> Geo {
        Geo {
            id,
            verts,
            poly,
            normals: None,
            uvs: None,
            mats: None,
            f32_verts: false,
        }
    }

    /// An axis-aligned box `[-sx, sx] x [-sy, sy] x [-sz, sz]`: 8 vertices, 6 outward quads
    /// (counter-clockwise seen from outside), `ByPolygonVertex` / `IndexToDirect` normals and
    /// UVs.
    pub fn box_geo(id: i64, sx: f64, sy: f64, sz: f64) -> Geo {
        let v = [
            [-sx, -sy, -sz],
            [sx, -sy, -sz],
            [sx, sy, -sz],
            [-sx, sy, -sz],
            [-sx, -sy, sz],
            [sx, -sy, sz],
            [sx, sy, sz],
            [-sx, sy, sz],
        ];
        // faces: -z, +z, -y, +y, -x, +x
        let faces: [[i32; 4]; 6] = [
            [0, 3, 2, 1],
            [4, 5, 6, 7],
            [0, 1, 5, 4],
            [3, 7, 6, 2],
            [0, 4, 7, 3],
            [1, 2, 6, 5],
        ];
        let normals = [
            [0.0, 0.0, -1.0],
            [0.0, 0.0, 1.0],
            [0.0, -1.0, 0.0],
            [0.0, 1.0, 0.0],
            [-1.0, 0.0, 0.0],
            [1.0, 0.0, 0.0],
        ];
        let mut poly = Vec::new();
        let mut nidx = Vec::new();
        let mut uidx = Vec::new();
        for (fi, f) in faces.iter().enumerate() {
            for (k, vi) in f.iter().enumerate() {
                poly.push(if k == 3 { -vi - 1 } else { *vi });
                nidx.push(fi as i32);
                uidx.push(k as i32);
            }
        }
        Geo {
            id,
            verts: v.iter().flatten().copied().collect(),
            poly,
            normals: Some(Layer {
                mapping: "ByPolygonVertex",
                reference: "IndexToDirect",
                data: normals.iter().flatten().copied().collect(),
                index: Some(nidx),
            }),
            uvs: Some(Layer {
                mapping: "ByPolygonVertex",
                reference: "IndexToDirect",
                data: vec![0.0, 0.0, 1.0, 0.0, 1.0, 1.0, 0.0, 1.0],
                index: Some(uidx),
            }),
            mats: None,
            f32_verts: false,
        }
    }

    /// A quad in the XY plane facing +Z, `[x0, x1] x [-1, 1]`, UV (0,0) at bottom-left:
    /// `(vertices, uv)`.
    pub fn quad_xy(x0: f64, x1: f64) -> (Vec<f64>, Vec<f64>) {
        (
            vec![x0, -1.0, 0.0, x1, -1.0, 0.0, x1, 1.0, 0.0, x0, 1.0, 0.0],
            vec![0.0, 0.0, 1.0, 0.0, 1.0, 1.0, 0.0, 1.0],
        )
    }

    /// One mesh model `1000` with geometry `g` (and the model's connection to the root).
    pub fn single(g: Geo) -> Scene {
        let gid = g.id;
        Scene {
            geos: vec![g],
            models: vec![model(1000, "Mesh")],
            conns: vec![("OO", 1000, 0, None), ("OO", gid, 1000, None)],
            ..Default::default()
        }
    }
}

// ====================================================================== FBX acceptance scenes

/// The WP-76A1 acceptance scenes (shared by the facts golden and the renderer tests).
pub mod fixtures {
    use super::scene::{box_geo, geo, material, model, quad_xy, single, Layer, Scene, Tex, Video};

    pub const RED: [f64; 3] = [0.9, 0.05, 0.05];
    pub const BLUE: [f64; 3] = [0.05, 0.05, 0.9];

    /// A cube with `ByPolygonVertex` / `IndexToDirect` normals and UVs and one red material.
    pub fn cube() -> Scene {
        let mut sc = single(box_geo(2000, 1.0, 1.0, 1.0));
        sc.materials.push(material(3000, RED));
        sc.conns.push(("OO", 3000, 1000, None));
        sc
    }

    /// Two quads side by side in the XY plane (x < 0 and x > 0), materials `ByPolygon`: left
    /// red, right blue.
    pub fn two_materials() -> Scene {
        let (a, _) = quad_xy(-1.0, 0.0);
        let (b, _) = quad_xy(0.0, 1.0);
        let mut v = a;
        v.extend(b);
        let mut g = geo(2000, v, vec![0, 1, 2, -4, 4, 5, 6, -8]);
        g.mats = Some(("ByPolygon", vec![0, 1]));
        g.normals = Some(Layer {
            mapping: "AllSame",
            reference: "Direct",
            data: vec![0.0, 0.0, 1.0],
            index: None,
        });
        let mut sc = single(g);
        sc.materials.push(material(3000, RED));
        sc.materials.push(material(3001, BLUE));
        sc.conns.push(("OO", 3000, 1000, None));
        sc.conns.push(("OO", 3001, 1000, None));
        sc
    }

    /// A quad facing +Z with UVs over the whole texture, a white material and a texture named
    /// `textures/quad.png`, connected `OP ... "DiffuseColor"` through a `Video`; `content`
    /// embeds the image in the video.
    pub fn textured_quad(content: Option<Vec<u8>>) -> Scene {
        let (v, uv) = quad_xy(-1.0, 1.0);
        let mut g = geo(2000, v, vec![0, 1, 2, -4]);
        g.uvs = Some(Layer {
            mapping: "ByVertice",
            reference: "Direct",
            data: uv,
            index: None,
        });
        let mut sc = single(g);
        sc.materials.push(material(3000, [1.0, 1.0, 1.0]));
        sc.textures.push(Tex {
            id: 4000,
            rel: Some("textures/quad.png".into()),
            file: Some("C:\\art\\textures\\quad.png".into()),
        });
        sc.videos.push(Video {
            id: 5000,
            rel: Some("textures/quad.png".into()),
            file: Some("C:\\art\\textures\\quad.png".into()),
            content,
        });
        sc.conns.push(("OO", 3000, 1000, None));
        sc.conns.push(("OP", 4000, 3000, Some("DiffuseColor")));
        sc.conns.push(("OO", 5000, 4000, None));
        sc
    }

    /// One planar pentagon (3 fan triangles).
    pub fn pentagon() -> Scene {
        let mut v = Vec::new();
        for k in 0..5 {
            let a = std::f64::consts::TAU * k as f64 / 5.0;
            v.extend([a.cos(), a.sin(), 0.0]);
        }
        single(geo(2000, v, vec![0, 1, 2, 3, -5]))
    }

    /// A red cube at the origin (model 1000) and a blue cube (model 1001, local translation
    /// (0, 3, 0)) under a parent (model 1002, translation (4, 0, 0)) when `connected`.
    pub fn parent_chain(connected: bool) -> Scene {
        let mut sc = cube();
        sc.geos.push(box_geo(2001, 0.5, 0.5, 0.5));
        let mut child = model(1001, "Child");
        child.vecs.push(("Lcl Translation", [0.0, 3.0, 0.0]));
        let mut parent = model(1002, "Parent");
        parent.ty = "Null";
        parent.vecs.push(("Lcl Translation", [4.0, 0.0, 0.0]));
        sc.models.push(child);
        sc.models.push(parent);
        sc.materials.push(material(3001, BLUE));
        sc.conns.push(("OO", 2001, 1001, None));
        sc.conns.push(("OO", 3001, 1001, None));
        sc.conns.push(("OO", 1002, 0, None));
        sc.conns
            .push(("OO", 1001, if connected { 1002 } else { 0 }, None));
        sc
    }

    /// A 0.5 x 1 x 2 box with `Lcl Rotation` (90, 0, 90) and `RotationOrder` `order`.
    pub fn rotation(order: i32) -> Scene {
        let mut sc = single(box_geo(2000, 0.5, 1.0, 2.0));
        sc.models[0].vecs.push(("Lcl Rotation", [90.0, 0.0, 90.0]));
        sc.models[0].rotation_order = Some(order);
        sc
    }

    /// A box tall along Z with `PreRotation` (-90, 0, 0) when `pre` (tall along Y then).
    pub fn prerotation(pre: bool) -> Scene {
        let mut sc = single(box_geo(2000, 0.5, 0.5, 2.0));
        if pre {
            sc.models[0].vecs.push(("PreRotation", [-90.0, 0.0, 0.0]));
        }
        sc
    }

    /// A box tall along Z, with `GlobalSettings` `UpAxis` `axis` (sign +1).
    pub fn up_axis(axis: i32) -> Scene {
        let mut sc = single(box_geo(2000, 0.5, 0.5, 2.0));
        sc.up = Some((axis, 1));
        sc
    }

    /// The cube, skinned (deformer, cluster, bind pose, bone) or not.
    pub fn skinned(skin: bool) -> Scene {
        let mut sc = cube();
        if skin {
            sc.skin = Some((2000, 1000));
        }
        sc
    }

    /// A Unity-style export (KayKit `fbx(unity)`): Z-up geometry tall along Z, model rotation
    /// (-90, 0, 0) and scale 100, `UnitScaleFactor` 100, a texture under `..\Textures\`.
    pub fn unity_style() -> Scene {
        let mut sc = single(box_geo(2000, 0.005, 0.005, 0.02));
        sc.up = Some((1, 1));
        sc.unit = Some(100.0);
        sc.models[0].vecs.push(("Lcl Rotation", [-90.0, 0.0, 0.0]));
        sc.models[0]
            .vecs
            .push(("Lcl Scaling", [100.0, 100.0, 100.0]));
        sc.materials.push(material(3000, [0.8, 0.8, 0.8]));
        sc.textures.push(Tex {
            id: 4000,
            rel: Some("..\\Textures\\colormap.png".into()),
            file: Some("D:\\KayKit\\Textures\\colormap.png".into()),
        });
        sc.conns.push(("OO", 3000, 1000, None));
        sc.conns.push(("OP", 4000, 3000, Some("DiffuseColor")));
        sc
    }

    /// Every scene by name, in binary 7400/7500 (raw and zlib) and ASCII (`content` for the
    /// embedded-texture quad).
    pub fn all(content: Vec<u8>) -> Vec<(String, Vec<u8>)> {
        let scenes: Vec<(&str, Scene)> = vec![
            ("cube", cube()),
            ("two_materials", two_materials()),
            ("textured_fetch", textured_quad(None)),
            ("textured_embedded", textured_quad(Some(content))),
            ("pentagon", pentagon()),
            ("chain_on", parent_chain(true)),
            ("chain_off", parent_chain(false)),
            ("rot_xyz", rotation(0)),
            ("rot_zyx", rotation(5)),
            ("pre_on", prerotation(true)),
            ("pre_off", prerotation(false)),
            ("up_z", up_axis(2)),
            ("up_y", up_axis(1)),
            ("skin_on", skinned(true)),
            ("skin_off", skinned(false)),
            ("unity", unity_style()),
        ];
        let mut out = Vec::new();
        for (name, sc) in scenes {
            for (enc, bytes) in sc.encodings() {
                if enc == "ascii7400" && name == "textured_embedded" {
                    continue; // `Content` is binary only
                }
                out.push((format!("{name}.{enc}"), bytes));
            }
        }
        out
    }
}

// ====================================================================== .blend writer

pub mod blendw {
    use std::io::Write;

    /// Header layout.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum Layout {
        /// `BLENDER_v279`-style: 4-byte pointers (20-byte block heads).
        Legacy4 { big: bool, version: u32 },
        /// `BLENDER-v300`-style: 8-byte pointers (24-byte block heads).
        Legacy8 { big: bool, version: u32 },
        /// `BLENDER17-01v0500`: 32-byte block heads, little-endian.
        New { version: u32 },
    }

    impl Layout {
        pub fn header(&self) -> Vec<u8> {
            match *self {
                Layout::Legacy4 { big, version } => {
                    format!("BLENDER_{}{version:03}", if big { 'V' } else { 'v' }).into_bytes()
                }
                Layout::Legacy8 { big, version } => {
                    format!("BLENDER-{}{version:03}", if big { 'V' } else { 'v' }).into_bytes()
                }
                Layout::New { version } => format!("BLENDER17-01v{version:04}").into_bytes(),
            }
        }

        fn big(&self) -> bool {
            matches!(
                self,
                Layout::Legacy4 { big: true, .. } | Layout::Legacy8 { big: true, .. }
            )
        }

        fn i32b(&self, v: i32) -> [u8; 4] {
            if self.big() {
                v.to_be_bytes()
            } else {
                v.to_le_bytes()
            }
        }

        /// A block head with code `code` (padded with NULs) and data length `len`.
        pub fn bhead(&self, code: &[u8], len: i64) -> Vec<u8> {
            let mut c = [0u8; 4];
            let k = code.len().min(4);
            c[..k].copy_from_slice(&code[..k]);
            let mut v = c.to_vec();
            match *self {
                Layout::Legacy4 { .. } => {
                    v.extend(self.i32b(len as i32));
                    v.extend(self.i32b(0x1000)); // old (4-byte pointer)
                    v.extend(self.i32b(0)); // SDNAnr
                    v.extend(self.i32b(1)); // nr
                }
                Layout::Legacy8 { big, .. } => {
                    v.extend(self.i32b(len as i32));
                    v.extend(if big {
                        0x1000u64.to_be_bytes()
                    } else {
                        0x1000u64.to_le_bytes()
                    });
                    v.extend(self.i32b(0));
                    v.extend(self.i32b(1));
                }
                Layout::New { .. } => {
                    v.extend(0i32.to_le_bytes()); // SDNAnr
                    v.extend(0x1000u64.to_le_bytes()); // old
                    v.extend(len.to_le_bytes());
                    v.extend(1i64.to_le_bytes()); // nr
                }
            }
            v
        }

        /// A `TEST` block: width, height, then `w*h` RGBA pixels bottom-up (`rows_top_down` is
        /// given top-down and flipped here).
        pub fn test_block(&self, w: i32, h: i32, rows_top_down: &[u8]) -> Vec<u8> {
            let mut data = Vec::new();
            data.extend(self.i32b(w));
            data.extend(self.i32b(h));
            let row = (w.max(0) as usize) * 4;
            if row > 0 {
                for r in rows_top_down.chunks(row).rev() {
                    data.extend(r);
                }
            }
            let mut v = self.bhead(b"TEST", data.len() as i64);
            v.extend(data);
            v
        }

        pub fn block(&self, code: &[u8], data: &[u8]) -> Vec<u8> {
            let mut v = self.bhead(code, data.len() as i64);
            v.extend(data);
            v
        }
    }

    /// A plausible file: header, `REND`, optional `TEST`, `GLOB`, two `DATA`, `SC`, `DNA1`,
    /// `ENDB`.
    pub fn file(l: Layout, test: Option<(i32, i32, &[u8])>) -> Vec<u8> {
        let mut v = l.header();
        v.extend(l.block(b"REND", &[1u8; 72]));
        if let Some((w, h, px)) = test {
            v.extend(l.test_block(w, h, px));
        }
        v.extend(l.block(b"GLOB", &[2u8; 1104]));
        v.extend(l.block(b"DATA", &[3u8; 40]));
        v.extend(l.block(b"DATA", &[4u8; 16]));
        v.extend(l.block(b"SC", &[5u8; 8]));
        v.extend(l.block(b"DNA1", &[6u8; 300]));
        v.extend(l.bhead(b"ENDB", 0));
        v
    }

    /// `w x h` RGBA, top-down: each corner a distinct colour (TL red, TR green, BL blue, BR
    /// white), the rest mid grey.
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

    pub fn gzip(b: &[u8]) -> Vec<u8> {
        let mut e = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
        e.write_all(b).unwrap();
        e.finish().unwrap()
    }

    /// One zstd frame (RFC 8878) of Raw_Blocks of at most `block` bytes, window `2^log` bytes,
    /// no checksum and no content size.
    pub fn zstd_frame(b: &[u8], block: usize, log: u8) -> Vec<u8> {
        let mut v = vec![0x28, 0xB5, 0x2F, 0xFD];
        v.push(0x00); // FHD: no FCS, not single segment, no checksum, no dictionary
        v.push((log - 10) << 3); // Window_Descriptor: exponent, mantissa 0
        let block = block.clamp(1, 128 * 1024);
        let chunks: Vec<&[u8]> = if b.is_empty() {
            vec![&b[..0]]
        } else {
            b.chunks(block).collect()
        };
        for (i, c) in chunks.iter().enumerate() {
            let last = (i + 1 == chunks.len()) as u32;
            let hdr = last | (c.len() as u32) << 3; // Block_Type 0 = Raw_Block
            v.extend(&hdr.to_le_bytes()[..3]);
            v.extend(*c);
        }
        v
    }

    /// A skippable frame of `n` bytes.
    pub fn zstd_skippable(n: u32) -> Vec<u8> {
        let mut v = 0x184D_2A53u32.to_le_bytes().to_vec();
        v.extend(n.to_le_bytes());
        v.extend(vec![0xEEu8; n as usize]);
        v
    }

    /// `b` as three Raw_Block frames with a skippable frame between the first two.
    pub fn zstd_multi(b: &[u8]) -> Vec<u8> {
        let third = b.len() / 3;
        let mut v = zstd_frame(&b[..third], 97, 20);
        v.extend(zstd_skippable(33));
        v.extend(zstd_frame(&b[third..2 * third], 1000, 17));
        v.extend(zstd_frame(&b[2 * third..], 128 * 1024, 22));
        v
    }

    /// Gzip of `prefix` followed by `zero_mib` MiB of zeros, built from deflate blocks that end
    /// with a full flush, so one compressed MiB of zeros is repeated rather than recomputed.
    pub fn gzip_prefix_then_zeros(prefix: &[u8], zero_mib: usize) -> Vec<u8> {
        const MIB: usize = 1 << 20;
        fn deflate_full(b: &[u8]) -> Vec<u8> {
            let mut c = flate2::Compress::new(flate2::Compression::best(), false);
            let mut out = Vec::with_capacity(b.len() / 64 + 4096);
            loop {
                let done = c.total_in() as usize;
                c.compress_vec(&b[done..], &mut out, flate2::FlushCompress::Full)
                    .unwrap();
                if c.total_in() as usize == b.len() && out.len() < out.capacity() {
                    break;
                }
                out.reserve(64 * 1024);
            }
            out
        }
        let zeros = vec![0u8; MIB];
        let first = deflate_full(prefix);
        let unit = deflate_full(&zeros);
        let mut v = vec![0x1f, 0x8b, 8, 0, 0, 0, 0, 0, 0, 0xff];
        v.extend(&first);
        for _ in 0..zero_mib {
            v.extend(&unit);
        }
        v.extend([0x03, 0x00]); // final, fixed-Huffman, empty block
        let mut crc = flate2::Crc::new();
        crc.update(prefix);
        let mut zc = flate2::Crc::new();
        zc.update(&zeros);
        for _ in 0..zero_mib {
            crc.combine(&zc);
        }
        v.extend(crc.sum().to_le_bytes());
        v.extend(((prefix.len() + zero_mib * MIB) as u32).to_le_bytes());
        v
    }
}

// ====================================================================== hostile FBX

use fbxw::{n, s, N, P};

fn geometry(id: i64, kids: Vec<N>) -> N {
    n(
        "Geometry",
        vec![P::L(id), P::Name("G".into(), "Geometry".into()), s("Mesh")],
        kids,
    )
}

/// A mesh model and a geometry with `vertices` and `poly`, connected.
fn mesh_nodes(vertices: P, poly: P) -> Vec<N> {
    vec![
        n(
            "Objects",
            vec![],
            vec![
                geometry(
                    2,
                    vec![
                        n("Vertices", vec![vertices], vec![]),
                        n("PolygonVertexIndex", vec![poly], vec![]),
                    ],
                ),
                n(
                    "Model",
                    vec![P::L(1), P::Name("M".into(), "Model".into()), s("Mesh")],
                    vec![],
                ),
            ],
        ),
        n(
            "Connections",
            vec![],
            vec![
                n("C", vec![s("OO"), P::L(1), P::L(0)], vec![]),
                n("C", vec![s("OO"), P::L(2), P::L(1)], vec![]),
            ],
        ),
    ]
}

/// zlib `Vertices` claiming 100M elements with a 64-byte payload (ratio check).
pub fn fbx_zlib_100m() -> Vec<u8> {
    fbxw::binary(
        7400,
        false,
        &mesh_nodes(
            P::ArrRaw {
                kind: b'd',
                len: 100_000_000,
                enc: 1,
                clen: 64,
                data: vec![0x78; 64],
            },
            P::ArrI(vec![0, 1, -3]),
        ),
    )
}

/// zlib `Vertices` claiming 100M elements with a payload large enough for the ratio check, so
/// only the element budget stops it.
pub fn fbx_zlib_100m_budget() -> Vec<u8> {
    let clen = 800_000_000u32 / 1100 + 1;
    fbxw::binary(
        7400,
        false,
        &mesh_nodes(
            P::ArrRaw {
                kind: b'd',
                len: 100_000_000,
                enc: 1,
                clen,
                data: vec![0x78; clen as usize],
            },
            P::ArrI(vec![0, 1, -3]),
        ),
    )
}

/// `(raw, zlib)`: raw `Vertices` whose compressed-length field disagrees with `len * 8`, and a
/// zlib index array whose inflated size is not `len * 4`.
pub fn fbx_length_mismatch() -> (Vec<u8>, Vec<u8>) {
    let verts: Vec<u8> = [0.0f64, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0]
        .iter()
        .flat_map(|x| x.to_le_bytes())
        .collect();
    let raw = fbxw::binary(
        7400,
        false,
        &mesh_nodes(
            P::ArrRaw {
                kind: b'd',
                len: 9,
                enc: 0,
                clen: 40,
                data: verts,
            },
            P::ArrI(vec![0, 1, -3]),
        ),
    );
    let idx: Vec<u8> = [0i32, 1, -3, 7]
        .iter()
        .flat_map(|x| x.to_le_bytes())
        .collect();
    let z = zlib(&idx);
    let zl = fbxw::binary(
        7400,
        false,
        &mesh_nodes(
            P::ArrD(vec![0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0]),
            P::ArrRaw {
                kind: b'i',
                len: 3,
                enc: 1,
                clen: z.len() as u32,
                data: z,
            },
        ),
    );
    (raw, zl)
}

/// `depth` nested nodes named `N`, valid offsets (written iteratively).
pub fn fbx_deep(depth: usize) -> Vec<u8> {
    let mut v = b"Kaydara FBX Binary  \0\x1a\0".to_vec();
    v.extend(7400u32.to_le_bytes());
    let h = v.len() as u32;
    let d = depth as u32;
    for i in 0..d {
        let end = h + d * 14 + 13 * (d - 1 - i);
        v.extend(end.to_le_bytes());
        v.extend(0u32.to_le_bytes());
        v.extend(0u32.to_le_bytes());
        v.push(1);
        v.push(b'N');
    }
    v.extend(vec![0u8; 13 * (depth - 1)]);
    v.extend(vec![0u8; 13]);
    v
}

/// `count` empty top-level nodes (13 bytes each).
pub fn fbx_many_nodes(count: usize) -> Vec<u8> {
    let mut v = b"Kaydara FBX Binary  \0\x1a\0".to_vec();
    v.extend(7400u32.to_le_bytes());
    v.reserve(count * 13 + 13);
    for _ in 0..count {
        let end = v.len() as u32 + 13;
        v.extend(end.to_le_bytes());
        v.extend([0u8; 9]);
    }
    v.extend([0u8; 13]);
    v
}

/// Two mesh models parented to each other (a cycle), sharing one triangle.
pub fn fbx_cycle() -> Vec<u8> {
    let mut sc = scene::single(scene::geo(
        2000,
        vec![0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0],
        vec![0, 1, -3],
    ));
    let mut m2 = scene::model(1001, "Other");
    m2.vecs.push(("Lcl Translation", [2.0, 0.0, 0.0]));
    sc.models.push(m2);
    sc.conns = vec![
        ("OO", 1000, 1001, None),
        ("OO", 1001, 1000, None),
        ("OO", 2000, 1000, None),
        ("OO", 2000, 1001, None),
    ];
    sc.binary(7400, false)
}

/// Polygons with indices out of range (and one valid triangle).
pub fn fbx_index_oob() -> Vec<u8> {
    scene::single(scene::geo(
        2000,
        vec![0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0],
        vec![0, 1, -3, 0, 7, -3, 1_000_000, 2, -1, -2_000_000, 1, -3],
    ))
    .binary(7400, false)
}

/// ASCII `Vertices: *999999999` with a short payload.
pub fn fbx_ascii_huge_count() -> Vec<u8> {
    let top = mesh_nodes(
        P::ArrAscii {
            len: 999_999_999,
            payload: "0,0,0,1,0,0,0,1,0".into(),
        },
        P::ArrAscii {
            len: 3,
            payload: "0,1,-3".into(),
        },
    );
    fbxw::ascii(7400, &top).into_bytes()
}

// ====================================================================== hostile .blend

use blendw::Layout;

const L8: Layout = Layout::Legacy8 {
    big: false,
    version: 300,
};

/// `TEST` declaring 65535 x 65535 with a 64-byte payload.
pub fn blend_test_65535() -> Vec<u8> {
    let mut v = L8.header();
    let mut data = 65535i32.to_le_bytes().to_vec();
    data.extend(65535i32.to_le_bytes());
    data.extend([0u8; 64]);
    v.extend(L8.block(b"TEST", &data));
    v.extend(L8.bhead(b"ENDB", 0));
    v
}

/// `TEST` 4 x 4 one pixel short.
pub fn blend_test_len_mismatch() -> Vec<u8> {
    let mut v = L8.header();
    let mut data = 4i32.to_le_bytes().to_vec();
    data.extend(4i32.to_le_bytes());
    data.extend([255u8; 4 * 4 * 4 - 4]);
    v.extend(L8.block(b"TEST", &data));
    v.extend(L8.bhead(b"ENDB", 0));
    v
}

pub fn blend_bhead_negative() -> Vec<u8> {
    let mut v = L8.header();
    v.extend(L8.block(b"REND", &[0u8; 8]));
    v.extend(L8.bhead(b"DATA", -5));
    v.extend([0u8; 64]);
    v
}

pub fn blend_bhead_overlong() -> Vec<u8> {
    let new = Layout::New { version: 500 };
    let mut v = new.header();
    v.extend(new.block(b"REND", &[0u8; 8]));
    v.extend(new.bhead(b"DATA", i64::MAX));
    v.extend([0u8; 64]);
    v
}

/// A zstd frame declaring a 2 GiB window (Window_Descriptor exponent 21).
pub fn blend_zstd_window_2g() -> Vec<u8> {
    let inner = blendw::file(L8, None);
    blendw::zstd_frame(&inner, 128 * 1024, 31)
}

/// Header, one `DATA` block of 1 GiB, then 1 GiB of zeros, gzip-compressed (about 1 MB).
pub fn blend_gzip_1g_zeros() -> Vec<u8> {
    let mut prefix = L8.header();
    prefix.extend(L8.bhead(b"DATA", 1 << 30));
    blendw::gzip_prefix_then_zeros(&prefix, 1024)
}

/// 2M empty `DATA` blocks, then `ENDB`, gzip-compressed.
pub fn blend_blocks_2m() -> Vec<u8> {
    let head = L8.bhead(b"DATA", 0);
    let mut e = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
    e.write_all(&L8.header()).unwrap();
    let chunk: Vec<u8> = head.repeat(10_000);
    for _ in 0..200 {
        e.write_all(&chunk).unwrap();
    }
    e.write_all(&L8.bhead(b"ENDB", 0)).unwrap();
    e.finish().unwrap()
}

/// Every hostile file of this set.
pub fn all() -> Vec<Hostile> {
    let (len_raw, len_zlib) = fbx_length_mismatch();
    vec![
        // FBX (§19.26.2, §19.26.4)
        ("wp76_zlib_100m.fbx", fbx_zlib_100m(), true),
        ("wp76_zlib_100m_budget.fbx", fbx_zlib_100m_budget(), false),
        ("wp76_len_mismatch_raw.fbx", len_raw, false),
        ("wp76_len_mismatch_zlib.fbx", len_zlib, false),
        ("wp76_depth_10000.fbx", fbx_deep(10_000), true),
        ("wp76_nodes_3m.fbx", fbx_many_nodes(3_000_000), true),
        ("wp76_cycle.fbx", fbx_cycle(), false),
        ("wp76_index_oob.fbx", fbx_index_oob(), false),
        ("wp76_ascii_huge_count.fbx", fbx_ascii_huge_count(), false),
        // .blend (§19.26.3, §19.26.4)
        ("wp76_test_65535.blend", blend_test_65535(), false),
        (
            "wp76_test_len_mismatch.blend",
            blend_test_len_mismatch(),
            false,
        ),
        ("wp76_bhead_negative.blend", blend_bhead_negative(), true),
        ("wp76_bhead_overlong.blend", blend_bhead_overlong(), true),
        ("wp76_zstd_window_2g.blend", blend_zstd_window_2g(), true),
        ("wp76_gzip_1g_zeros.blend", blend_gzip_1g_zeros(), false),
        ("wp76_blocks_2m.blend", blend_blocks_2m(), false),
    ]
}
