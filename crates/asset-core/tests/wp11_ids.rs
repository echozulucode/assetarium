use asset_core::clock::{format_rfc3339_utc, Clock, SystemClock};
use asset_core::id::IdMinter;
use asset_core::slug::{handle_name, next_free_handle, slugify};
use asset_core::types::{AssetId, Handle, PackId};
use std::cell::RefCell;
use std::collections::HashSet;

fn none(_: &AssetId) -> bool {
    false
}

#[test]
fn seeded_is_reproducible_and_snapshot() {
    let mut a = IdMinter::seeded(42);
    let mut b = IdMinter::seeded(42);
    let first: Vec<String> = (0..5).map(|_| a.mint(&none).to_string()).collect();
    let again: Vec<String> = (0..5).map(|_| b.mint(&none).to_string()).collect();
    assert_eq!(first, again);
    assert_eq!(first, SNAPSHOT_SEED_42);
    let other: Vec<String> = {
        let mut m = IdMinter::seeded(43);
        (0..5).map(|_| m.mint(&none).to_string()).collect()
    };
    assert_ne!(first, other);
}
const SNAPSHOT_SEED_42: [&str; 5] = [
    "ast_rqpcvz7q",
    "ast_y0jmfsx8",
    "ast_9v4ax4rc",
    "ast_h1pa2ea3",
    "ast_y4z5hpzs",
];

#[test]
fn alphabet_length_and_uniqueness_over_10000() {
    let mut m = IdMinter::seeded(7);
    let mut seen = HashSet::new();
    for _ in 0..10_000 {
        let id = m.mint(&none);
        let s = id.as_str();
        assert_eq!(s.len(), 12);
        let tail = s.strip_prefix("ast_").unwrap();
        assert!(
            tail.bytes()
                .all(|b| b"0123456789abcdefghjkmnpqrstvwxyz".contains(&b)),
            "{s}"
        );
        assert_eq!(s.parse::<AssetId>().unwrap(), id);
        seen.insert(id);
    }
    assert_eq!(seen.len(), 10_000);
}

#[test]
fn collision_retry_skips_taken() {
    // Learn the first three candidates, then declare the first two taken.
    let mut probe = IdMinter::seeded(9);
    let c: Vec<AssetId> = (0..3).map(|_| probe.mint(&none)).collect();
    let taken: HashSet<AssetId> = c[..2].iter().cloned().collect();
    let calls = RefCell::new(0);
    let mut m = IdMinter::seeded(9);
    let got = m.mint(&|id: &AssetId| {
        *calls.borrow_mut() += 1;
        taken.contains(id)
    });
    assert_eq!(got, c[2]);
    assert_eq!(*calls.borrow(), 3);
    // The counter advanced past the retries: the next mint is the 4th candidate.
    let next = m.mint(&none);
    let fourth = probe.mint(&none);
    assert_eq!(next, fourth);
}

#[test]
fn os_rng_minter_differs_between_instances() {
    let a = IdMinter::from_os_rng().unwrap().mint(&none);
    let b = IdMinter::from_os_rng().unwrap().mint(&none);
    assert_ne!(a, b); // 1 in 1.1e12 chance of a false failure
}

#[test]
fn slugify_rules() {
    assert_eq!(
        slugify("KayKit - Adventurers (v2.1)"),
        "kaykit-adventurers-v2-1"
    );
    assert_eq!(slugify("--Hello___World--"), "hello-world");
    assert_eq!(slugify("Caf\u{e9}"), "caf"); // non-ASCII is outside [a-z0-9]
    assert_eq!(slugify("Cafe\u{301}"), slugify("Caf\u{e9}")); // NFC first
    assert_eq!(slugify("!!!"), "");
    assert_eq!(slugify(""), "");
}

#[test]
fn handle_name_rules() {
    assert_eq!(
        handle_name("Chest_Large.v2", "ast_abcd1234"),
        "chest_large.v2"
    );
    assert_eq!(
        handle_name("My Chest (Gold)", "ast_abcd1234"),
        "my-chest-gold"
    );
    assert_eq!(handle_name("  --a--b--  ", "ast_abcd1234"), "a--b");
    assert_eq!(handle_name("Caf\u{e9}", "ast_abcd1234"), "caf");
    assert_eq!(handle_name("a\u{1F600}\u{1F600}b", "ast_abcd1234"), "a-b");
    // Empty fallback uses the last 4 chars of the ID.
    assert_eq!(handle_name("\u{4e2d}\u{6587}", "ast_abcd1234"), "a-1234");
    assert_eq!(handle_name("", "ast_abcd1234"), "a-1234");
    assert_eq!(handle_name("---", "ast_abcd1234"), "a-1234");
}

#[test]
fn handle_name_truncates_at_92_on_char_boundary() {
    assert_eq!(handle_name(&"a".repeat(200), "ast_abcd1234").len(), 92);
    assert_eq!(handle_name(&"a".repeat(92), "ast_abcd1234").len(), 92);
    assert_eq!(handle_name(&"a".repeat(91), "ast_abcd1234").len(), 91);
    // Multi-byte input: 100 x 'é' (2 bytes) then more; non-ASCII becomes '-' so the result is
    // all ASCII; the cut must not panic and must stay within 92 characters.
    let s = format!("{}{}", "\u{e9}".repeat(100), "abc");
    let n = handle_name(&s, "ast_abcd1234");
    assert_eq!(n, "-abc".trim_matches('-')); // one run of '-', trimmed
    let mixed = format!("{}\u{1F600}{}", "a".repeat(91), "b".repeat(10));
    let n = handle_name(&mixed, "ast_abcd1234");
    assert_eq!(n.chars().count(), 91); // cut lands on the '-' (char 92), which is then trimmed
    assert!(n.chars().all(|c| c == 'a'));
    // Truncation never leaves a trailing '-'.
    let t = format!("{}-{}", "a".repeat(91), "b".repeat(5));
    assert_eq!(handle_name(&t, "ast_abcd1234"), "a".repeat(91));
    // Results always form a valid Handle.
    let pack: PackId = "kaykit".parse().unwrap();
    assert!(Handle::new(
        &pack,
        "root",
        &handle_name(&"x".repeat(500), "ast_abcd1234")
    )
    .is_ok());
}

#[test]
fn next_free_handle_suffixing() {
    let issued: HashSet<&str> = ["p/a/chest", "p/a/chest-2", "p/a/chest-3", "p/a/other-2"]
        .into_iter()
        .collect();
    let f = |h: &str| issued.contains(h);
    assert_eq!(next_free_handle("p/a/chest", &f), "p/a/chest-4");
    assert_eq!(next_free_handle("p/a/new", &f), "p/a/new");
    assert_eq!(next_free_handle("p/a/other", &f), "p/a/other");
}

#[test]
fn clock_format() {
    assert_eq!(format_rfc3339_utc(0), "1970-01-01T00:00:00Z");
    assert_eq!(format_rfc3339_utc(951_782_400), "2000-02-29T00:00:00Z");
    assert_eq!(format_rfc3339_utc(1_700_000_000), "2023-11-14T22:13:20Z");
    assert_eq!(format_rfc3339_utc(4_102_444_799), "2099-12-31T23:59:59Z");
    assert_eq!(format_rfc3339_utc(-1), "1969-12-31T23:59:59Z");
    let now = SystemClock.now_utc();
    assert_eq!(now.len(), 20);
    assert!(now.ends_with('Z') && &now[10..11] == "T" && now.starts_with("20"));
}
