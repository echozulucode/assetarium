//! Rig signatures (§19.2.5, plan §6). Owner: WP-41.
//!
//! Normalization, one way for every source (glTF joint node names, FBX `LimbNode` names,
//! three.js): NFC; strip any `Namespace:` prefix (text up to the last `:`); remove every character
//! that is not ASCII alphanumeric or `_` (this removes the dots three.js strips); lowercase; drop
//! empty names; sort; deduplicate. Signature = `rig:` + first 16 hex of BLAKE3 of the names joined
//! with `\n`. No joints → `None`.

/// Normalized joint name.
pub fn normalize_joint(name: &str) -> String {
    use unicode_normalization::UnicodeNormalization;
    let nfc: String = name.nfc().collect();
    let tail = match nfc.rfind(':') {
        Some(i) => &nfc[i + 1..],
        None => &nfc[..],
    };
    tail.chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '_')
        .map(|c| c.to_ascii_lowercase())
        .collect()
}

pub fn rig_signature<'a>(joints: impl IntoIterator<Item = &'a str>) -> Option<String> {
    let mut names: Vec<String> = joints
        .into_iter()
        .map(normalize_joint)
        .filter(|n| !n.is_empty())
        .collect();
    names.sort();
    names.dedup();
    if names.is_empty() {
        return None;
    }
    let hash = blake3::hash(names.join("\n").as_bytes());
    Some(format!("rig:{}", &hash.to_hex()[..16]))
}
