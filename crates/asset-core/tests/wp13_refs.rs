//! WP-13: reference extraction and target resolution (implementation-plan §5.1).
use asset_core::refs::*;
use asset_core::RelPath;

fn rp(s: &str) -> RelPath {
    RelPath::parse(s).unwrap()
}
fn fx(name: &str) -> Vec<u8> {
    std::fs::read(format!(
        "{}/tests/fixtures/wp13/{name}",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap()
}
fn targets(r: &RefsResult) -> Vec<(RefKind, Option<String>, bool)> {
    r.refs
        .iter()
        .map(|x| (x.kind, x.target.clone(), x.embedded))
        .collect()
}

#[test]
fn gltf_uris_decoded_once_data_embedded_counts() {
    let r = extract(&rp("P/gltf/ok.gltf"), &fx("ok.gltf"));
    assert_eq!(r.error, None);
    assert_eq!(r.animations, Some(2));
    assert_eq!(r.skins, Some(1));
    assert_eq!(
        targets(&r),
        vec![
            (RefKind::GltfBuffer, Some("ok buf.bin".into()), false),
            (RefKind::GltfImage, Some("tex/a.png".into()), false),
            (RefKind::GltfImage, None, true),
            (RefKind::GltfImage, Some("../shared/b.png".into()), false),
        ]
    );
}

#[test]
fn glb_reads_only_the_json_chunk() {
    let json = br#"{"buffers":[{"uri":"x.bin"},{"byteLength":9}],"images":[]}"#;
    let mut pad = json.to_vec();
    while !pad.len().is_multiple_of(4) {
        pad.push(b' ');
    }
    let mut glb = b"glTF".to_vec();
    glb.extend(2u32.to_le_bytes());
    glb.extend(((20 + pad.len() + 8 + 4) as u32).to_le_bytes());
    glb.extend((pad.len() as u32).to_le_bytes());
    glb.extend(b"JSON");
    glb.extend(&pad);
    glb.extend(4u32.to_le_bytes());
    glb.extend(b"BIN\0");
    glb.extend([0u8; 4]);
    let r = extract(&rp("a.glb"), &glb);
    assert_eq!(r.error, None);
    assert_eq!(
        targets(&r),
        vec![(RefKind::GltfBuffer, Some("x.bin".into()), false)]
    );
    assert_eq!(
        extract(&rp("a.glb"), b"nope").error,
        Some(RefsError::Malformed)
    );
    // chunk length claims more than the file holds
    let mut bad = glb.clone();
    bad[12..16].copy_from_slice(&u32::MAX.to_le_bytes());
    assert!(extract(&rp("a.glb"), &bad).error.is_some());
}

#[test]
fn deep_json_rejected_before_parsing() {
    let deep = format!("{}{}", "[".repeat(200_000), "]".repeat(200_000));
    assert_eq!(
        extract(&rp("a.gltf"), deep.as_bytes()).error,
        Some(RefsError::TooDeep)
    );
    // exactly the limit is fine; brackets inside strings do not count
    let ok = format!(
        r#"{{"x":{}1{},"s":"[[[[[[[[["}}"#,
        "[".repeat(127),
        "]".repeat(127)
    );
    assert_eq!(extract(&rp("a.gltf"), ok.as_bytes()).error, None);
    let over = format!(r#"{{"x":{}1{}}}"#, "[".repeat(128), "]".repeat(128));
    assert_eq!(
        extract(&rp("a.gltf"), over.as_bytes()).error,
        Some(RefsError::TooDeep)
    );
}

#[test]
fn huge_gltf_rejected_by_size() {
    let big = vec![b' '; MAX_BYTES + 1];
    assert_eq!(
        extract(&rp("a.gltf"), &big).error,
        Some(RefsError::TooLarge)
    );
    // A GLB is bounded by its JSON chunk, not by the file (WP-18c L1): a JSON chunk over the cap
    // is too large, a huge file with a small JSON chunk is fine (see `large_glb_is_read_by_prefix`).
    let mut glb = b"glTF".to_vec();
    glb.extend(2u32.to_le_bytes());
    glb.extend(0u32.to_le_bytes());
    glb.extend(((MAX_BYTES + 1) as u32).to_le_bytes());
    glb.extend(b"JSON");
    assert_eq!(extract(&rp("a.glb"), &glb).error, Some(RefsError::TooLarge));
}

#[test]
fn more_than_4096_refs_truncate() {
    let items: Vec<String> = (0..5000)
        .map(|i| format!(r#"{{"uri":"i{i}.png"}}"#))
        .collect();
    let j = format!(r#"{{"images":[{}]}}"#, items.join(","));
    let r = extract(&rp("a.gltf"), j.as_bytes());
    assert_eq!(r.refs.len(), MAX_REFS);
    assert!(r.truncated);
    let obj: String = (0..5000).map(|i| format!("mtllib m{i}.mtl\n")).collect();
    let r = extract(&rp("a.obj"), obj.as_bytes());
    assert_eq!((r.refs.len(), r.truncated), (MAX_REFS, true));
}

#[test]
fn malformed_gltf_is_an_error_not_a_panic() {
    assert_eq!(
        extract(&rp("a.gltf"), b"{not json").error,
        Some(RefsError::Malformed)
    );
    assert_eq!(
        extract(&rp("a.gltf"), br#"{"buffers":[3]}"#).error,
        Some(RefsError::Malformed)
    );
    assert_eq!(
        extract(&rp("a.fbx"), b"x").error,
        Some(RefsError::Unsupported)
    );
}

#[test]
fn obj_mtllib_keeps_the_whole_line() {
    let r = extract(&rp("a.obj"), &fx("space.obj"));
    let t: Vec<_> = r.refs.iter().map(|x| x.target.clone().unwrap()).collect();
    assert_eq!(t, vec!["my materials.mtl", "a.mtl b.mtl"]);
    // no percent-decoding for OBJ
    let r = extract(&rp("a.obj"), b"mtllib a%20b.mtl\n");
    assert_eq!(r.refs[0].target.as_deref(), Some("a%20b.mtl"));
    // a key that merely starts with mtllib is not mtllib
    assert!(extract(&rp("a.obj"), b"mtllibx foo.mtl\n").refs.is_empty());
}

#[test]
fn mtl_options_skipped_by_arity_spaces_kept() {
    let r = extract(&rp("a.mtl"), &fx("options.mtl"));
    let t: Vec<_> = r.refs.iter().map(|x| x.target.clone().unwrap()).collect();
    // the map before any newmtl is ignored; duplicates are kept as separate rows
    assert_eq!(
        t,
        vec![
            "tex one.png",
            "bump.png",
            "spec.png",
            "plain.png",
            "plain.png"
        ]
    );
    assert!(r.refs.iter().all(|x| x.kind == RefKind::MtlMap));
    let r = extract(&rp("a.mtl"), b"newmtl a\nmap_Kd   -foo.png\nmap_Kd -s 1\n");
    assert_eq!(r.refs.len(), 1);
    assert_eq!(r.refs[0].target.as_deref(), Some("-foo.png"));
}

fn find_in<'a>(files: &'a [&'a str]) -> impl Fn(&str) -> Option<RelPath> + 'a {
    move |k| files.iter().map(|f| rp(f)).find(|p| p.key() == k)
}

#[test]
fn resolution_hostile_targets() {
    let files = [
        "P/gltf/a.gltf",
        "P/gltf/a.bin",
        "P/shared/b.png",
        "outside.bin",
    ];
    let find = find_in(&files);
    let src = rp("P/gltf/a.gltf");
    let res = |t: &str| resolve_target(&src, t, &find);
    assert_eq!(res("a.bin").unwrap().as_str(), "P/gltf/a.bin");
    assert_eq!(res("A.BIN").unwrap().as_str(), "P/gltf/a.bin"); // matched by key()
    assert_eq!(res("./x/../a.bin").unwrap().as_str(), "P/gltf/a.bin");
    assert_eq!(res("..\\shared\\b.png").unwrap().as_str(), "P/shared/b.png");
    assert_eq!(res("/etc/passwd"), Err(Unresolved::Absolute));
    assert_eq!(res("C:\\Windows\\x"), Err(Unresolved::Absolute));
    assert_eq!(res("c:/x"), Err(Unresolved::Absolute));
    assert_eq!(res("//server/share/x"), Err(Unresolved::Absolute));
    assert_eq!(res("http://e.example/x.bin"), Err(Unresolved::ExternalUri));
    assert_eq!(res("../../../outside.bin"), Err(Unresolved::EscapesPack));
    assert_eq!(res("../../outside.bin"), Ok(rp("outside.bin"))); // stays inside the pack
    assert_eq!(res("CON.png"), Err(Unresolved::InvalidPath));
    assert_eq!(res("missing.bin"), Err(Unresolved::NotFound));
    assert_eq!(res(""), Err(Unresolved::Empty));
    assert_eq!(res("a\0.bin"), Err(Unresolved::InvalidPath));
}

#[test]
fn hostile_fixture_extracts_without_resolving_anything_outside() {
    let r = extract(&rp("P/gltf/h.gltf"), &fx("hostile.gltf"));
    assert_eq!(r.error, None);
    assert_eq!(r.refs.len(), 9);
    assert!(r.refs[7].bad_encoding && r.refs[7].target.is_none());
    // percent-encoded dot-dot is decoded once, then treated as a normal escape attempt
    assert_eq!(r.refs[4].target.as_deref(), Some("../../outside.bin"));
    assert_eq!(r.refs[5].target.as_deref(), Some("../../x.bin"));
}
