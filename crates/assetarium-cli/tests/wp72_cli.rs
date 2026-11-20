//! WP-72S (contract v5 §19.25.6): CLI `taxonomy` lists formats alphabetically with the hidden ones
//! marked, in text and `--json`; CLI `search` stays unchanged (no hidden-format filtering, no new
//! fields), for scripts and oracles. Catalog built through the binary from generated files.

#[path = "fixtures/wp21/env.rs"]
mod env;
#[path = "../../asset-catalog/tests/fixtures/wp72/formats.rs"]
mod fx;
#[path = "fixtures/wp72/pack.rs"]
mod pack;

use env::*;
use serde_json::json;

#[test]
fn taxonomy_lists_formats_alphabetically_with_hidden() {
    let e = Env::new();
    pack::add_mixed_pack(&e);
    // No `[search] hidden_formats` key: the default (meta, url, xml; §19.25.8 item 3).
    if !pack::hidden_formats_default(&e) {
        return;
    }
    let o = e.run(&["taxonomy", "--json"]);
    assert_eq!(o.code, 0, "{}", o.stderr);
    let v = o.json();
    let formats = v["formats"].as_array().expect("formats").clone();
    let names: Vec<String> = formats
        .iter()
        .map(|f| f["name"].as_str().unwrap().to_owned())
        .collect();
    let mut sorted = names.clone();
    sorted.sort_by_key(|n| (n.to_lowercase(), n.clone()));
    assert_eq!(names, sorted);
    for f in &formats {
        let n = f["name"].as_str().unwrap();
        assert_eq!(f["hidden"], json!(pack::DEFAULT_HIDDEN.contains(&n)), "{f}");
        assert!(f["count"].as_u64().unwrap() > 0, "{f}");
    }

    // Text: one `format` line per format, same order, `hidden` marked.
    let o = e.run(&["taxonomy"]);
    assert_eq!(o.code, 0, "{}", o.stderr);
    let lines: Vec<&str> = o
        .stdout
        .lines()
        .filter(|l| l.starts_with("format "))
        .collect();
    assert_eq!(lines.len(), formats.len(), "{}", o.stdout);
    for (line, f) in lines.iter().zip(&formats) {
        let want = format!(
            "format {}  {}{}",
            f["name"].as_str().unwrap(),
            f["count"],
            if f["hidden"] == true { "  hidden" } else { "" }
        );
        assert_eq!(*line, want, "{}", o.stdout);
    }
    assert!(lines.contains(&"format url  2  hidden"), "{}", o.stdout);
    assert!(lines.contains(&"format meta  1  hidden"), "{}", o.stdout);
    assert!(lines.contains(&"format svg  1"), "{}", o.stdout);

    // With a facet only that facet is listed.
    let o = e.run(&["taxonomy", "--facet", "style", "--json"]);
    assert_eq!(o.code, 0, "{}", o.stderr);
    assert!(o.json().get("formats").is_none(), "{}", o.stdout);
    let o = e.run(&["taxonomy", "--facet", "style"]);
    assert!(!o.stdout.contains("\nformat "), "{}", o.stdout);
}

#[test]
fn cli_search_is_unchanged_by_hidden_formats() {
    let e = Env::new();
    pack::add_mixed_pack(&e);
    // Whatever this machine hides, CLI search shows every format and adds no field.
    let o = e.run(&["search", "--json", "--limit", "100", "-p", "mx"]);
    assert_eq!(o.code, 0, "{}", o.stderr);
    let v = o.json();
    let names: Vec<&str> = v["hits"]
        .as_array()
        .unwrap()
        .iter()
        .map(|h| h["name"].as_str().unwrap())
        .collect();
    for h in pack::HIDDEN_BY_DEFAULT {
        assert!(names.contains(&h), "{h} in {names:?}");
    }
    assert!(v.get("hiddenFormats").is_none(), "{v}");
    assert!(v.get("hiddenExcluded").is_none(), "{v}");
    let o = e.run(&["search", "atlas"]);
    assert_eq!(o.code, 0, "{}", o.stderr);
    assert!(o.stdout.contains("atlas"), "{}", o.stdout);
    assert!(!o.stdout.contains("hidden"), "{}", o.stdout);
}
