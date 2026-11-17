//! Lead check: ledger line serialization matches implementation-plan §4.4 key order.
use asset_core::ledger::{LedgerEntry, LedgerFile, LedgerStatus};
use std::collections::BTreeMap;

#[test]
fn ledger_entry_key_order_matches_contract() {
    let mut reps = BTreeMap::new();
    reps.insert(
        "gltf".to_string(),
        LedgerFile {
            p: "Pack/Assets/gltf/a.gltf".into(),
            h: format!("b3:{}", "ab".repeat(32)).parse().unwrap(),
        },
    );
    let e = LedgerEntry {
        id: "ast_7k3f9q2m".parse().unwrap(),
        handle: "kaykit-complete/dungeon/a".parse().unwrap(),
        subpack: "kaykit-dungeon-1-1".parse().unwrap(),
        key: "assets/a".into(),
        name: "a".into(),
        media: "model".into(),
        reps,
        companions: BTreeMap::new(),
        first_seen: "5.0.0".parse().unwrap(),
        last_seen: "6.1.0".parse().unwrap(),
        changed_in: None,
        status: LedgerStatus::Active,
        old_handles: vec![],
        parent: None,
        region: None,
        rig: None,
    };
    let s = serde_json::to_string(&e).unwrap();
    let keys = [
        "\"id\"",
        "\"handle\"",
        "\"subpack\"",
        "\"key\"",
        "\"name\"",
        "\"media\"",
        "\"reps\"",
        "\"companions\"",
        "\"first_seen\"",
        "\"last_seen\"",
        "\"changed_in\"",
        "\"status\"",
    ];
    let pos: Vec<usize> = keys.iter().map(|k| s.find(k).unwrap()).collect();
    assert!(pos.windows(2).all(|w| w[0] < w[1]), "{s}");
    assert!(s.ends_with("\"status\":\"active\"}"), "{s}");
    let back: LedgerEntry = serde_json::from_str(&s).unwrap();
    assert_eq!(back, e);
}
