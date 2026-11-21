//! WP-43: `analyze`, `thumbs`, `preview` and `show --analysis` through the real binary.

#[path = "fixtures/wp43/env.rs"]
mod env;

use env::Env;

#[test]
fn analyze_budget_exit_6_then_completes() {
    let e = Env::new();
    e.build();
    let o = e.run(&["analyze", "--budget-secs", "0", "--json"]);
    assert_eq!(o.code, 6, "{} {}", o.stdout, o.stderr);
    let j = o.json();
    assert_eq!(j["complete"], false);
    assert_eq!(j["packs"][0]["analyzed"], 0);
    let o = e.run(&["analyze", "--json"]);
    assert_eq!(o.code, 0, "{} {}", o.stdout, o.stderr);
    let j = o.json();
    assert_eq!(j["complete"], true);
    let p = &j["packs"][0];
    assert_eq!(p["analyzed"], p["blobs"]);
    let o = e.run(&["analyze", "--json"]);
    assert_eq!(o.json()["packs"][0]["analyzed"], 0);
    assert_eq!(o.json()["packs"][0]["cached"], p["blobs"]);
    // text mode, unknown pack
    let o = e.run(&["analyze"]);
    assert_eq!(o.code, 0);
    assert!(o.stdout.contains("complete"), "{}", o.stdout);
    assert_eq!(e.run(&["analyze", "nope"]).code, 3);
}

#[test]
fn analyze_triggers_index_sync_and_show_analysis() {
    let e = Env::new();
    e.build();
    let rigged = |e: &Env| {
        e.run(&["search", "--rigged", "--json"]).json()["total"]
            .as_u64()
            .unwrap()
    };
    assert_eq!(rigged(&e), 0);
    assert_eq!(e.run(&["analyze"]).code, 0);
    assert_eq!(rigged(&e), 1);
    let id = e.id_of("rigged");
    let o = e.run(&["show", &id, "--analysis", "--json"]);
    assert_eq!(o.code, 0, "{}", o.stderr);
    let a = &o.json()["analysis"];
    assert_eq!(a["truncated"], false);
    assert_eq!(a["reps"][0]["status"], "ok");
    assert!(a["reps"][0]["facts"]["index"]["rig"]
        .as_str()
        .unwrap()
        .starts_with("rig:"));
    let t = e.run(&["show", &id, "--analysis"]);
    assert!(t.stdout.contains("analysis glb ok"), "{}", t.stdout);
    assert!(!e.run(&["show", &id, "--json"]).stdout.contains("analysis"));
}

#[test]
fn cli_thumbs_report() {
    let e = Env::new();
    e.build();
    let o = e.run(&["thumbs", "--budget-secs", "0", "--json"]);
    assert_eq!(o.code, 6, "{} {}", o.stdout, o.stderr);
    assert_eq!(o.json()["complete"], false);
    let o = e.run(&["thumbs", "--size", "128", "--size", "256", "--json"]);
    assert_eq!(o.code, 0, "{} {}", o.stdout, o.stderr);
    let j = o.json();
    for k in [
        "complete",
        "assets",
        "rendered",
        "cached",
        "placeholders",
        "failed",
        "bytesWritten",
        "p50Ms",
        "p95Ms",
        "elapsedMs",
    ] {
        assert!(j.get(k).is_some(), "missing {k}: {j}");
    }
    assert_eq!(j["assets"], 6);
    // one count per asset (WP-34): 5 rendered + 1 failed = 6 assets (the FBX-only junk file is
    // rendered since WP-76, contract v5 §19.26.2, and fails)
    assert_eq!(j["rendered"], 5);
    assert_eq!(j["placeholders"], 0);
    assert_eq!(j["failed"], 1);
    let again = e
        .run(&["thumbs", "--size", "128", "--size", "256", "--json"])
        .json();
    assert_eq!(
        (again["rendered"].as_u64(), again["cached"].as_u64()),
        (Some(0), Some(5))
    );
    assert_eq!(e.run(&["thumbs", "--size", "0"]).code, 2);
    assert_eq!(e.run(&["thumbs", "nope"]).code, 3);
}

#[test]
fn cli_preview_json_and_png() {
    let e = Env::new();
    e.build();
    let (a, b, f) = (e.id_of("tile_a"), e.id_of("plain"), e.id_of("only"));
    let o = e.run(&[
        "preview",
        &a,
        &b,
        &f,
        "ast_zzzzzzzz",
        "-o",
        "x.png",
        "--json",
        "--cell",
        "96",
    ]);
    assert_eq!(o.code, 0, "{} {}", o.stdout, o.stderr);
    assert!(
        !o.stdout.contains('\u{0}') && !o.stdout.contains("PNG"),
        "no binary on stdout"
    );
    let l = o.json();
    assert_eq!(l["cells"].as_array().unwrap().len(), 3);
    assert_eq!(l["missing"][0], "ast_zzzzzzzz");
    let png = std::fs::read(e.root.join("x.png")).unwrap();
    assert_eq!(&png[1..4], b"PNG");
    let w = u32::from_be_bytes(png[16..20].try_into().unwrap());
    let h = u32::from_be_bytes(png[20..24].try_into().unwrap());
    assert_eq!(
        (w as u64, h as u64),
        (l["width"].as_u64().unwrap(), l["height"].as_u64().unwrap())
    );
    // default file name, text mode, exit codes
    let t = e.run(&["preview", &a]);
    assert_eq!(t.code, 0);
    assert!(e.root.join("preview.png").is_file());
    assert!(t.stdout.contains("1. "), "{}", t.stdout);
    assert_eq!(e.run(&["preview", "ast_zzzzzzzz"]).code, 3);
    let many: Vec<String> = (0..49).map(|_| a.clone()).collect();
    let mut args = vec!["preview"];
    args.extend(many.iter().map(String::as_str));
    assert_eq!(e.run(&args).code, 2);
    assert_eq!(e.run(&["preview", &a, "--background", "plaid"]).code, 2);
}
