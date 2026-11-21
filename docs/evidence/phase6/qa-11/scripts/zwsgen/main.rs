// QA-11 scratch: writes recipes the repo's gen_pathological does not emit, using the repo's own
// generator code (#[path], read-only). usage: zwsgen zws OUTDIR | zwsgen kaykit OUTDIR
#![allow(dead_code)]
#[path = "/work/assetarium/crates/asset-analyze/examples/pathological/wp76_fbx_blend.rs"]
mod wp76_fbx_blend;
#[path = "/work/assetarium/crates/asset-analyze/examples/pathological/wp77_fe8.rs"]
mod wp77_fe8;
#[path = "/work/assetarium/crates/asset-catalog/tests/fixtures/wp71/rigs.rs"]
mod rigs;
fn main() {
    let mode = std::env::args().nth(1).unwrap();
    let out = std::path::PathBuf::from(std::env::args().nth(2).unwrap());
    if mode == "kaykit" {
        for (rel, b) in rigs::kaykit_like() {
            let p = out.join(&rel); std::fs::create_dir_all(p.parent().unwrap()).unwrap(); std::fs::write(&p, &b).unwrap(); println!("{rel} {}", b.len());
        }
        return;
    }
    let w = |name: &str, b: Vec<u8>| { std::fs::create_dir_all(out.join(name)).unwrap(); std::fs::write(out.join(name).join("f.swf"), &b).unwrap(); println!("{name} {}", b.len()); };
    let cap: u64 = 32 * 1024 * 1024;
    w("q-zws-literal-at-cap", wp77_fe8::zws_literal(wp77_fe8::zws_payload_for(cap), None));
    w("q-zws-literal-cap-plus1", wp77_fe8::zws_literal(wp77_fe8::zws_payload_for(cap + 1), Some(1 << 16)));
    w("q-swf-scan-128m", wp77_fe8::swf_scan_128m());
}
