//! WP-71 synthetic rigs (contract v5 §19.24.2): skinned glTF files with named joints, written from
//! constants. KayKit-like names only; nothing is copied from a commercial pack.
#![allow(dead_code)]

/// The 21 joints of a KayKit-like medium mannequin (no hand slots).
pub const MEDIUM: [&str; 21] = [
    "root",
    "hips",
    "spine",
    "chest",
    "upperarm.l",
    "lowerarm.l",
    "wrist.l",
    "hand.l",
    "upperarm.r",
    "lowerarm.r",
    "wrist.r",
    "hand.r",
    "head",
    "upperleg.l",
    "lowerleg.l",
    "foot.l",
    "toes.l",
    "upperleg.r",
    "lowerleg.r",
    "foot.r",
    "toes.r",
];

/// The 23 joints of the large mannequin and of the medium animation rig: [`MEDIUM`] plus the two
/// hand slots, in another order (the signature ignores order).
pub fn large() -> Vec<&'static str> {
    let mut v = vec!["handslot.r"];
    v.extend(MEDIUM.iter().rev());
    v.insert(5, "handslot.l");
    v
}

pub fn base64(b: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for c in b.chunks(3) {
        let n = (u32::from(c[0]) << 16)
            | (u32::from(*c.get(1).unwrap_or(&0)) << 8)
            | u32::from(*c.get(2).unwrap_or(&0));
        for i in 0..4 {
            if i <= c.len() {
                out.push(T[(n >> (18 - 6 * i) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

/// A glTF whose one skin has `joints` (named nodes) and, with `clip`, an animation that moves the
/// first joint. The buffer is a data URI, so the file has no companions.
pub fn rig_gltf(joints: &[&str], clip: Option<&str>) -> Vec<u8> {
    let mut buf: Vec<u8> = Vec::new();
    for v in [0.0f32, 1.0] {
        buf.extend_from_slice(&v.to_le_bytes()); // key times
    }
    for v in [0.0f32, 0.0, 0.0, 0.0, 1.0, 0.0] {
        buf.extend_from_slice(&v.to_le_bytes()); // translations
    }
    let nodes: Vec<String> = joints
        .iter()
        .map(|j| format!(r#"{{"name":"{j}"}}"#))
        .chain(std::iter::once(r#"{"name":"Body","skin":0}"#.to_owned()))
        .collect();
    let all: Vec<String> = (0..=joints.len()).map(|i| i.to_string()).collect();
    let skin: Vec<String> = (0..joints.len()).map(|i| i.to_string()).collect();
    let anim = match clip {
        Some(name) => format!(
            r#","animations":[{{"name":"{name}","channels":[{{"sampler":0,"target":{{"node":0,"path":"translation"}}}}],"samplers":[{{"input":0,"output":1}}]}}]"#
        ),
        None => String::new(),
    };
    format!(
        r#"{{"asset":{{"version":"2.0"}},"scene":0,"scenes":[{{"nodes":[{all}]}}],"nodes":[{nodes}],"skins":[{{"joints":[{skin}]}}],"buffers":[{{"uri":"data:application/octet-stream;base64,{b64}","byteLength":32}}],"bufferViews":[{{"buffer":0,"byteOffset":0,"byteLength":8}},{{"buffer":0,"byteOffset":8,"byteLength":24}}],"accessors":[{{"bufferView":0,"componentType":5126,"count":2,"type":"SCALAR","min":[0],"max":[1]}},{{"bufferView":1,"componentType":5126,"count":2,"type":"VEC3"}}]{anim}}}"#,
        all = all.join(","),
        nodes = nodes.join(","),
        skin = skin.join(","),
        b64 = base64(&buf),
    )
    .into_bytes()
}

/// The `rig_kaykit_like` pack: (pack-relative path, bytes).
pub fn kaykit_like() -> Vec<(String, Vec<u8>)> {
    let large = large();
    let disjoint = ["tail_1", "tail_2", "tail_3", "tail_4", "tail_5"];
    vec![
        (
            "Characters/Mannequin_Medium.gltf".into(),
            rig_gltf(&MEDIUM, None),
        ),
        (
            "Characters/Mannequin_Large.gltf".into(),
            rig_gltf(&large, None),
        ),
        (
            "Animations/Rig_Medium_General.gltf".into(),
            rig_gltf(&large, Some("Idle")),
        ),
        (
            "Characters/Root_Only.gltf".into(),
            rig_gltf(&["root"], None),
        ),
        (
            "Creatures/Snake.gltf".into(),
            rig_gltf(&disjoint, Some("Slither")),
        ),
    ]
}
