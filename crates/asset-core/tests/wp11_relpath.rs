use asset_core::error::PathError;
use asset_core::RelPath;
use std::path::Path;

fn err(s: &str) -> PathError {
    RelPath::parse(s).expect_err(s)
}

/// Decode `%XX` like the S3 pack protocol (once, per whole string here).
fn dec(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' {
            out.push(u8::from_str_radix(&s[i + 1..i + 3], 16).unwrap());
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8(out).unwrap()
}

/// The part of a probe after the pack segment `/p1/`, decoded.
fn probe(raw: &str) -> String {
    dec(raw.strip_prefix("/p1/").unwrap_or(raw))
}

#[test]
fn probe_table_dot_segments() {
    for raw in [
        "/p1/..%2fsecret.png",
        "/p1/../secret.png",
        "/p1/%2e%2e/secret.png",
        "/p1/%2E%2e/secret.png",
    ] {
        assert!(matches!(err(&probe(raw)), PathError::DotSegment), "{raw}");
    }
    assert_eq!(dec("..%2fsecret.png"), "../secret.png");
    assert!(matches!(err("."), PathError::DotSegment));
    assert!(matches!(err("a/./b"), PathError::DotSegment));
}

#[test]
fn probe_table_backslash() {
    for raw in [
        "/p1/%5c..%5csecret.png",
        "/p1/%5c..",
        "/p1/%5c%5cserver%5cshare",
    ] {
        assert!(matches!(err(&probe(raw)), PathError::Backslash), "{raw}");
    }
}

#[test]
fn probe_table_colon() {
    for raw in [
        "/p1/C:%5cWindows",
        "/p1/C:/Windows/win.ini",
        "/p1/x.bin::$DATA",
    ] {
        assert!(matches!(err(&probe(raw)), PathError::Colon), "{raw}");
    }
}

#[test]
fn probe_table_empty_segment() {
    // `/p1/x.bin/` keeps an empty final segment after decoding.
    assert!(matches!(err(&probe("/p1/x.bin/")), PathError::EmptySegment));
    assert!(matches!(err("a//b"), PathError::EmptySegment));
    // `/p1//x.bin` joins to "/x.bin" (empty first segment): leading '/' is Absolute, still a 403.
    assert!(matches!(err(&probe("/p1//x.bin")), PathError::Absolute));
    // `//x/y`: the RelPath string "/x/y" has a leading '/', so Absolute wins over EmptySegment
    // (and the whole-path forms `//x/y` and `/` are Absolute).
    assert!(matches!(err("//x/y"), PathError::Absolute));
    assert!(matches!(err("/"), PathError::Absolute));
    // `/p1/` leaves an empty remainder: Empty.
    assert!(matches!(err(&probe("/p1/")), PathError::Empty));
}

#[test]
fn probe_table_nul() {
    for raw in ["/p1/x.bin%00.png", "/p1/%00"] {
        assert!(matches!(err(&probe(raw)), PathError::Nul), "{raw}");
    }
}

#[test]
fn probe_table_trailing_dot_or_space() {
    for raw in ["/p1/x.bin.", "/p1/x.bin%20"] {
        assert!(
            matches!(err(&probe(raw)), PathError::TrailingDotOrSpace),
            "{raw}"
        );
    }
    assert!(matches!(err("dir./x.png"), PathError::TrailingDotOrSpace));
    assert!(matches!(err("dir /x.png"), PathError::TrailingDotOrSpace));
}

#[test]
fn probe_table_device_names() {
    for raw in ["/p1/CON", "/p1/nul.png"] {
        assert!(
            matches!(err(&probe(raw)), PathError::DeviceName(_)),
            "{raw}"
        );
    }
}

#[test]
fn encoded_slash_decodes_to_a_valid_relpath() {
    // `a%2fb` is rejected by the pack protocol (a decoded segment may not contain '/'), not by
    // RelPath: the decoded string "a/b" is a two-segment relative path. WP-15 owns that check.
    assert_eq!(RelPath::parse(&dec("a%2fb")).unwrap().as_str(), "a/b");
}

#[test]
fn every_device_name_any_case_and_extension() {
    let mut names: Vec<String> = ["CON", "PRN", "AUX", "NUL"]
        .iter()
        .map(|s| s.to_string())
        .collect();
    for p in ["COM", "LPT"] {
        for d in [
            "1", "2", "3", "4", "5", "6", "7", "8", "9", "\u{b9}", "\u{b2}", "\u{b3}",
        ] {
            names.push(format!("{p}{d}"));
        }
    }
    for n in &names {
        for form in [
            n.clone(),
            n.to_lowercase(),
            format!("{n}.txt"),
            format!("{}.tar.gz", n.to_lowercase()),
            format!("dir/{n}.png"),
        ] {
            assert!(matches!(err(&form), PathError::DeviceName(_)), "{form}");
        }
    }
    // Mixed case.
    assert!(matches!(err("Com1.png"), PathError::DeviceName(_)));
    assert!(matches!(err("LpT\u{b2}"), PathError::DeviceName(_)));
    // Not device names: the stem is longer, or the name only contains one.
    for ok in [
        "CONSOLE.png",
        "console",
        "COM0",
        "COM10",
        "LPT0",
        "aux_1.png",
        "x.con",
        "my.nul.png",
        "COM\u{2074}",
    ] {
        assert!(RelPath::parse(ok).is_ok(), "{ok}");
    }
}

#[test]
fn reserved_and_control_chars() {
    for c in ['<', '>', '"', '|', '?', '*'] {
        match err(&format!("a/b{c}c.png")) {
            PathError::Reserved(r) => assert_eq!(r, c),
            e => panic!("{c}: {e:?}"),
        }
    }
    for c in ['\u{1}', '\n', '\t', '\r', '\u{1f}'] {
        assert!(
            matches!(err(&format!("a{c}b")), PathError::Control),
            "{c:?}"
        );
    }
    assert!(RelPath::parse("a\u{20}b").is_ok());
}

#[test]
fn empty_and_absolute() {
    assert!(matches!(err(""), PathError::Empty));
    assert!(matches!(err("/a"), PathError::Absolute));
}

#[test]
fn length_limits_in_utf16_units() {
    // Segment: 255 units ok, 256 not.
    assert!(RelPath::parse(&"a".repeat(255)).is_ok());
    assert!(matches!(err(&"a".repeat(256)), PathError::TooLong));
    // Astral chars are 2 units each: 127 = 254 ok, 128 = 256 too long, although 128 chars < 255.
    assert!(RelPath::parse(&"\u{1F600}".repeat(127)).is_ok());
    assert!(matches!(err(&"\u{1F600}".repeat(128)), PathError::TooLong));
    // BMP multi-byte chars count as 1 unit although 3 bytes: 255 of them fit.
    assert!(RelPath::parse(&"\u{20AC}".repeat(255)).is_ok());
    // Path limit 1,024 units: 255*3 + 254 + 1 + 4 separators = 1024 ok; one more unit is too long.
    let seg = "a".repeat(255);
    let p1024 = format!("{seg}/{seg}/{seg}/{}/b", "a".repeat(254));
    assert_eq!(p1024.len(), 1024);
    assert!(RelPath::parse(&p1024).is_ok());
    let p1025 = format!("{seg}/{seg}/{seg}/{}/bb", "a".repeat(254));
    assert!(matches!(err(&p1025), PathError::TooLong));
    // The path limit counts UTF-16 units, not bytes: 3-byte chars, 4 x 255 chars = 1,020 units.
    let euro = "\u{20AC}".repeat(255);
    assert!(RelPath::parse(&format!("{euro}/{euro}/{euro}/{euro}")).is_ok());
}

#[test]
fn positive_cases() {
    for ok in [
        "a.png",
        "Sub Dir 2.0/My Model (final) #3 [v2].fbx",
        "dir/file.with.many.dots.tar.gz",
        ".gitkeep",
        "..hidden/x",
        "..a",
        "a/.b/c",
        "caf\u{e9}/\u{4e2d}\u{6587}.png",
        "cafe\u{301}/NFD name.png", // NFD
        "emoji \u{1F600}.png",
        "a&b=c;d,e+f@g!h$i%j'k`l~m^n{o}p.txt",
        "a/b",
    ] {
        let p = RelPath::parse(ok).unwrap();
        assert_eq!(p.as_str(), ok);
        assert_eq!(p.to_string(), ok);
    }
}

#[test]
fn accessors() {
    let p = RelPath::parse("Props/Chests/Chest.Large.FBX").unwrap();
    assert_eq!(p.top(), Some("Props"));
    assert_eq!(p.below_top(), "Chests/Chest.Large.FBX");
    assert_eq!(p.file_name(), "Chest.Large.FBX");
    assert_eq!(p.stem(), "Chest.Large");
    assert_eq!(p.ext_lower().as_deref(), Some("fbx"));

    let r = RelPath::parse("readme.md").unwrap();
    assert_eq!(r.top(), None);
    assert_eq!(r.below_top(), "readme.md");
    assert_eq!(r.file_name(), "readme.md");
    assert_eq!(r.stem(), "readme");

    let g = RelPath::parse("a/.gitkeep").unwrap();
    assert_eq!(g.stem(), ".gitkeep");
    assert_eq!(g.ext_lower(), None);
    let n = RelPath::parse("Makefile").unwrap();
    assert_eq!((n.stem(), n.ext_lower()), ("Makefile", None));
    let t = RelPath::parse("x/archive.tar.GZ").unwrap();
    assert_eq!(
        (t.stem(), t.ext_lower().as_deref()),
        ("archive.tar", Some("gz"))
    );
    let h = RelPath::parse("x/.hidden.txt").unwrap();
    assert_eq!(
        (h.stem(), h.ext_lower().as_deref()),
        (".hidden", Some("txt"))
    );
}

#[test]
fn key_nfc_vs_nfd_and_case() {
    let nfc = RelPath::parse("Caf\u{e9}/\u{c4}.PNG").unwrap();
    let nfd = RelPath::parse("Cafe\u{301}/A\u{308}.PNG").unwrap();
    assert_ne!(nfc, nfd); // on-disk spelling preserved
    assert_ne!(nfc.as_str(), nfd.as_str());
    assert_eq!(nfc.key(), nfd.key());
    assert_eq!(nfc.key(), "caf\u{e9}/\u{e4}.png");
    // to_lowercase, not casefold: sharp s stays.
    assert_eq!(RelPath::parse("Stra\u{df}e").unwrap().key(), "stra\u{df}e");
    assert_eq!(
        RelPath::parse("A/B").unwrap().key(),
        RelPath::parse("a/b").unwrap().key()
    );
}

#[test]
fn ordering_is_byte_order_of_stored_string() {
    let mut v: Vec<RelPath> = ["b", "a/b", "B", "a b", "a-b", "\u{e9}", "z", "a/a", "a.b"]
        .iter()
        .map(|s| RelPath::parse(s).unwrap())
        .collect();
    v.sort();
    let got: Vec<&str> = v.iter().map(|p| p.as_str()).collect();
    let mut want = got.clone();
    want.sort_by(|a, b| a.as_bytes().cmp(b.as_bytes()));
    assert_eq!(got, want);
    assert_eq!(
        got,
        ["B", "a b", "a-b", "a.b", "a/a", "a/b", "b", "z", "\u{e9}"]
    );
}

#[test]
fn from_fs_cases() {
    let root = Path::new("/packs/kay");
    let p = RelPath::from_fs(root, Path::new("/packs/kay/Sub Dir/a (1).png")).unwrap();
    assert_eq!(p.as_str(), "Sub Dir/a (1).png");
    assert!(matches!(
        RelPath::from_fs(root, Path::new("/elsewhere/a.png")),
        Err(PathError::OutsideRoot)
    ));
    assert!(matches!(
        RelPath::from_fs(root, root),
        Err(PathError::Empty)
    ));
    assert!(matches!(
        RelPath::from_fs(root, Path::new("/packs/kay/a/../b")),
        Err(PathError::DotSegment)
    ));
    assert!(matches!(
        RelPath::from_fs(root, Path::new("/packs/kay/CON.png")),
        Err(PathError::DeviceName(_))
    ));
    assert!(matches!(
        RelPath::from_fs(root, Path::new("/packs/kay/name:b")),
        Err(PathError::Colon)
    ));
    // Windows treats a backslash as a filesystem separator. Wire paths always reject it.
    assert!(matches!(RelPath::parse(r"a\b"), Err(PathError::Backslash)));
    #[cfg(windows)]
    assert_eq!(
        RelPath::from_fs(root, Path::new(r"/packs/kay/a\b"))
            .unwrap()
            .as_str(),
        "a/b"
    );
    #[cfg(not(windows))]
    assert!(matches!(
        RelPath::from_fs(root, Path::new("/packs/kay/a\\b")),
        Err(PathError::Backslash)
    ));
}

#[cfg(unix)]
#[test]
fn from_fs_non_utf8() {
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt;
    let root = Path::new("/packs/kay");
    let abs = root.join(OsStr::from_bytes(b"bad\xff.png"));
    assert!(matches!(
        RelPath::from_fs(root, &abs),
        Err(PathError::NotUtf8)
    ));
}

#[test]
fn serde_roundtrip() {
    let p = RelPath::parse("a/b c.png").unwrap();
    let j = serde_json::to_string(&p).unwrap();
    assert_eq!(j, "\"a/b c.png\"");
    assert_eq!(serde_json::from_str::<RelPath>(&j).unwrap(), p);
    assert!(serde_json::from_str::<RelPath>("\"../x\"").is_err());
}
