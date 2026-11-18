//! WP-56 (issue 26 D4): audit report omits a dimension without verdicts, lists verdict ids outside
//! the sample, and `audit accept` with no verdicts says so.

#[path = "fixtures/wp53/env.rs"]
mod env;

use std::fs;

use env::Env;
use serde_json::Value;

fn setup(e: &Env, source: &str) -> (String, std::path::PathBuf) {
    e.build();
    assert_eq!(e.run(&["classify"]).code, 0);
    if source == "llm" {
        let text = fs::read_to_string(e.catalog().join("packs/fixture/tags.rules.ndjson")).unwrap();
        let mut out = String::from(
            "{\"$tags\":1,\"pack\":\"fixture\",\"source\":\"llm\",\"model\":\"m\",\"prompt\":\"classify@1\",\"taxonomy\":\"1\",\"created\":\"2026-01-01T00:00:00Z\"}\n",
        );
        for l in text.lines().skip(1).filter(|l| l.contains("\"category\"")) {
            out.push_str(l);
            out.push('\n');
        }
        fs::write(e.catalog().join("packs/fixture/tags.llm.ndjson"), out).unwrap();
    }
    let a = e.run(&[
        "audit", "sample", "fixture", "--source", source, "--n", "6", "--seed", "1", "--json",
    ]);
    assert_eq!(a.code, 0, "{} {}", a.stdout, a.stderr);
    let id = a.json()["audit"].as_str().unwrap().to_owned();
    let v = e
        .catalog()
        .join(format!("packs/fixture/audits/{id}.verdicts.yaml"));
    (id, v)
}

#[test]
fn report_without_verdicts_has_no_zero_dimensions() {
    let e = Env::new();
    let (id, _) = setup(&e, "rules");
    let r = e.run(&["audit", "report", "fixture", &id]);
    assert_eq!(r.code, 0, "{} {}", r.stdout, r.stderr);
    assert!(
        !r.stdout.contains("0.0000: ") && !r.stdout.contains("kind: 0.0000"),
        "{}",
        r.stdout
    );
    assert!(
        !r.stdout.contains("  kind:") && !r.stdout.contains("  category:"),
        "{}",
        r.stdout
    );
    let j = e.run(&["audit", "report", "fixture", &id, "--json"]).json();
    assert_eq!(j["byField"].as_array().map(Vec::len), Some(0), "{j}");
}

#[test]
fn report_lists_verdict_ids_outside_the_sample() {
    let e = Env::new();
    let (id, v) = setup(&e, "rules");
    fs::write(&v, "assetarium: 1\nverdicts:\n  ast_zzzzzzzz: {ok: true}\n").unwrap();
    let r = e.run(&["audit", "report", "fixture", &id]);
    assert_eq!(r.code, 0, "{} {}", r.stdout, r.stderr);
    assert!(
        r.stderr.contains("not in the sample") && r.stderr.contains("ast_zzzzzzzz"),
        "{}",
        r.stderr
    );
    let j: Value = e.run(&["audit", "report", "fixture", &id, "--json"]).json();
    assert_eq!(j["unknownVerdicts"][0], "ast_zzzzzzzz", "{j}");
    assert_eq!(j["judged"], 0);
}

#[test]
fn accept_with_no_verdicts_says_so() {
    let e = Env::new();
    let (id, _) = setup(&e, "llm");
    let o = e.run(&["audit", "accept", "fixture", &id]);
    assert_eq!(o.code, 5, "{} {}", o.stdout, o.stderr);
    assert!(o.stderr.contains("no verdicts"), "{}", o.stderr);
}
