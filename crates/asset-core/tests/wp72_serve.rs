//! WP-72C (contract v5 §19.25, §19.14): the `pack` probe table for the new display formats. STL and
//! 3DS are served (the 3D viewer loads their bytes); SVG, SWF, TMX, TSX, MAT and DXF are never
//! served raw (415): viewers show their rasterizations. Synthetic files only.
use asset_core::paths::{serve_pack_request, Roots};
use asset_core::types::PackId;
use http::{header, Request, Response};

const ORIGIN: &str = "http://tauri.localhost";

fn call(roots: &Roots, method: &str, path: &str) -> Response<Vec<u8>> {
    let req = Request::builder()
        .method(method)
        .uri(format!("http://pack.localhost{path}"))
        .body(vec![])
        .unwrap();
    serve_pack_request(roots, ORIGIN, req)
}

#[test]
fn pack_probe_table_for_display_formats() {
    let td = tempfile::tempdir().unwrap();
    let pack = td.path().canonicalize().unwrap().join("pack");
    std::fs::create_dir_all(pack.join("F")).unwrap();
    // (file, expected status, expected MIME for 200)
    let table: [(&str, u16, Option<&str>); 10] = [
        ("F/a.stl", 200, Some("model/stl")),
        ("F/A.STL", 200, Some("model/stl")),
        ("F/b.3ds", 200, Some("application/octet-stream")),
        ("F/c.svg", 415, None),
        ("F/d.swf", 415, None),
        ("F/e.tmx", 415, None),
        ("F/f.tsx", 415, None),
        ("F/g.mat", 415, None),
        ("F/h.dxf", 415, None),
        ("F/i.SVG", 415, None),
    ];
    for (rel, _, _) in &table {
        std::fs::write(pack.join(rel), b"synthetic bytes").unwrap();
    }
    let roots = Roots::from_map([("p1".parse::<PackId>().unwrap(), pack)]);
    for (rel, status, mime) in table {
        for m in ["GET", "HEAD"] {
            let r = call(&roots, m, &format!("/p1/{rel}"));
            assert_eq!(r.status().as_u16(), status, "{m} {rel}");
            let ct = r
                .headers()
                .get(header::CONTENT_TYPE)
                .and_then(|v| v.to_str().ok());
            if let Some(mime) = mime {
                assert_eq!(ct, Some(mime), "{rel}");
                if m == "GET" {
                    assert_eq!(r.body(), b"synthetic bytes");
                }
            } else {
                assert!(r.body().len() < 64, "{rel}: no file bytes in a refusal");
                assert_ne!(r.body().as_slice(), b"synthetic bytes", "{rel}");
            }
            assert_eq!(
                r.headers()
                    .get(header::X_CONTENT_TYPE_OPTIONS)
                    .and_then(|v| v.to_str().ok()),
                Some("nosniff"),
                "{rel}"
            );
        }
    }
}
