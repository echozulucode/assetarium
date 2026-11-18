//! WP-56 (issue 21): `mcp --allow-import DIR` refuses a DIR that contains a pack root or the catalog.

#[path = "fixtures/wp21/env.rs"]
mod env;

use std::process::{Command, Stdio};

use env::*;

const BIN: &str = env!("CARGO_BIN_EXE_assetarium-cli");

#[test]
fn allow_import_of_an_ancestor_of_a_pack_or_the_catalog_is_refused() {
    let e = Env::new();
    e.build(false);
    for dir in [e.root.clone(), e.root.join("src")] {
        let mut c = Command::new(BIN);
        c.args(["mcp", "--allow-import", dir.to_str().unwrap()]);
        e.apply_env(&mut c);
        let o = c.stdin(Stdio::null()).output().unwrap();
        let err = String::from_utf8_lossy(&o.stderr);
        assert_eq!(o.status.code(), Some(2), "{}: {err}", dir.display());
        assert!(o.stdout.is_empty());
        assert!(
            err.contains("contains the root of pack fixture")
                || err.contains("contains the catalog"),
            "{err}"
        );
    }
}
