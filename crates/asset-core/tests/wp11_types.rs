use asset_core::types::*;
use std::str::FromStr;

fn ok<T: FromStr>(s: &str) -> T
where
    T::Err: std::fmt::Debug,
{
    s.parse().unwrap_or_else(|e| panic!("{s}: {e:?}"))
}
fn bad<T: FromStr>(s: &str) {
    assert!(T::from_str(s).is_err(), "{s:?} should be rejected");
}

#[test]
fn pack_id() {
    let _: PackId = ok("kaykit-adventurers");
    let _: PackId = ok("a1");
    let _: PackId = ok(&format!("a{}", "b".repeat(47)));
    for s in ["", "a", "-ab", "Ab", "a_b", "a b", "a/b", "\u{e9}a"] {
        bad::<PackId>(s);
    }
    bad::<PackId>(&format!("a{}", "b".repeat(48)));
}

#[test]
fn subpack_id() {
    let _: SubpackId = ok("_root");
    let _: SubpackId = ok("a");
    let _: SubpackId = ok(&format!("a{}", "b".repeat(63)));
    for s in ["", "-a", "_a", "_ROOT", "A"] {
        bad::<SubpackId>(s);
    }
    bad::<SubpackId>(&format!("a{}", "b".repeat(64)));
}

#[test]
fn release_version_lowercases() {
    let v: ReleaseVersion = ok("V6.1-RC+Build_2");
    assert_eq!(v.as_str(), "v6.1-rc+build_2");
    let _: ReleaseVersion = ok("0");
    for s in ["", ".1", "+1", "-1", "_a", "a b", "a/b", "\u{212a}"] {
        bad::<ReleaseVersion>(s);
    } // Kelvin sign is not ASCII-lowercased
    bad::<ReleaseVersion>(&"a".repeat(33));
    let _: ReleaseVersion = ok(&"a".repeat(32));
}

#[test]
fn asset_id() {
    let _: AssetId = ok("ast_0123abcd");
    for s in [
        "",
        "ast_",
        "ast_0123abc",
        "ast_0123abcde",
        "ast_0123ABCD",
        "ast_0123abci",
        "ast_0123abcl",
        "ast_0123abco",
        "ast_0123abcu",
        "AST_0123abcd",
        "0123abcd",
    ] {
        bad::<AssetId>(s);
    }
    assert_eq!(ok::<AssetId>("ast_0123abcd").suffix4(), "abcd");
}

#[test]
fn handle() {
    let h: Handle = ok("kaykit/root/chest_large.v2");
    assert_eq!(
        (h.pack(), h.alias(), h.name()),
        ("kaykit", "root", "chest_large.v2")
    );
    for s in [
        "",
        "a/b",
        "a/b/c/d",
        "a//c",
        "/b/c",
        "a/b/",
        "A/b/c",
        "a/b_/c",
        "a/b/C",
        "a/b/c d",
        "a/b/\u{e9}",
    ] {
        bad::<Handle>(s);
    }
    bad::<Handle>(&format!("a/b/{}", "c".repeat(97)));
    let _: Handle = ok(&format!("a/b/{}", "c".repeat(96)));
    let p: PackId = ok("kaykit");
    assert_eq!(
        Handle::new(&p, "root", "x").unwrap().to_string(),
        "kaykit/root/x"
    );
    assert!(Handle::new(&p, "ro/ot", "x").is_err());
}

#[test]
fn format_and_kind() {
    for s in ["fbx", "fbx-unity", "glb", "png", "7z"] {
        let _: FormatId = ok(s);
    }
    for s in ["", "FBX", "a b", "-x", "a/b"] {
        bad::<FormatId>(s);
    }
    for s in ["model", "sprite", "animation"] {
        let _: KindId = ok(s);
    }
    for s in ["", "Model", "1a", "a b"] {
        bad::<KindId>(s);
    }
}

#[test]
fn hashes() {
    let h = BlobHash::of(b"hello");
    let t = h.to_string();
    assert!(t.starts_with("b3:") && t.len() == 67);
    assert_eq!(t[3..], blake3::hash(b"hello").to_hex().to_string());
    assert_eq!(t.parse::<BlobHash>().unwrap(), h);
    assert_eq!(BlobHash::from_hex(&h.to_hex()).unwrap(), h);
    let mut hasher = blake3::Hasher::new();
    hasher.update(b"hel");
    hasher.update(b"lo");
    assert_eq!(BlobHash::from_hasher(hasher), h);
    for s in [
        "",
        "b3:",
        &t.to_uppercase(),
        &t[..66],
        &format!("{t}0"),
        &t.replace("b3:", "sha256:"),
        &h.to_hex(),
        &format!("b3:{}g", &t[3..66]),
    ] {
        bad::<BlobHash>(s);
    }
    let s = Sha256Hash([0xab; 32]);
    assert_eq!(s.to_hex(), "ab".repeat(32));
    assert_eq!(s.to_ledger(), format!("sha256:{}", "ab".repeat(32)));
    assert_eq!(Sha256Hash::from_hex(&s.to_hex()).unwrap(), s);
    assert_eq!(Sha256Hash::from_ledger(&s.to_ledger()).unwrap(), s);
    assert_eq!(s.to_string().parse::<Sha256Hash>().unwrap(), s);
    assert!(Sha256Hash::from_hex(&s.to_ledger()).is_err());
    assert!(Sha256Hash::from_ledger(&s.to_hex()).is_err());
    assert!(Sha256Hash::from_hex(&"AB".repeat(32)).is_err());
    for c in [ContentHash::B3(h), ContentHash::Sha256(s)] {
        assert_eq!(c.to_string().parse::<ContentHash>().unwrap(), c);
    }
    bad::<ContentHash>("md5:00");
}

#[test]
fn serde_through_string_form() {
    fn rt<T: serde::Serialize + serde::de::DeserializeOwned + PartialEq + std::fmt::Debug>(
        v: T,
        text: &str,
    ) {
        let j = serde_json::to_string(&v).unwrap();
        assert_eq!(j, format!("\"{text}\""));
        assert_eq!(serde_json::from_str::<T>(&j).unwrap(), v);
    }
    rt(ok::<PackId>("kaykit"), "kaykit");
    rt(ok::<SubpackId>("_root"), "_root");
    rt(ok::<ReleaseVersion>("v1.0"), "v1.0");
    rt(ok::<AssetId>("ast_0123abcd"), "ast_0123abcd");
    rt(ok::<Handle>("a/b/c"), "a/b/c");
    rt(ok::<FormatId>("fbx"), "fbx");
    rt(ok::<KindId>("model"), "model");
    let h = BlobHash::of(b"x");
    rt(h, &h.to_string());
    rt(ContentHash::B3(h), &h.to_string());
    let s = Sha256Hash([1; 32]);
    rt(s, &s.to_string());
    // Deserialization validates, and lowercases versions.
    assert!(serde_json::from_str::<PackId>("\"BAD\"").is_err());
    assert!(serde_json::from_str::<AssetId>("\"ast_x\"").is_err());
    assert!(serde_json::from_str::<PackId>("1").is_err());
    assert_eq!(
        serde_json::from_str::<ReleaseVersion>("\"V2\"")
            .unwrap()
            .as_str(),
        "v2"
    );
}
