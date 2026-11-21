//! SVG pre-scan shared by `asset-analyze` (facts) and `asset-render` (refusal before usvg runs)
//! (contract v5 §19.25.2, §19.25.4). Owner: WP-72A. Self-contained (std only): `asset-render`
//! includes this file with `#[path]`.
//!
//! A linear scan over the bytes, before any XML parser sees them: any `<!ENTITY` or a DOCTYPE with
//! an internal subset is refused (`refused:dtd`); nesting depth, element count and `<use` count are
//! bounded. Nothing is expanded, fetched or run.

/// Deepest element nesting accepted.
pub const MAX_DEPTH: u32 = 256;
/// Most elements.
pub const MAX_ELEMENTS: u64 = 500_000;
/// Most `<use>` elements.
pub const MAX_USES: u64 = 20_000;
/// Largest SVG file accepted.
pub const MAX_BYTES: usize = 16 * 1024 * 1024;
/// Distinct element names counted (the rest go to `other`).
pub const MAX_NAMES: usize = 64;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ScanError {
    /// `refused:dtd`
    Dtd,
    /// `limit:depth`, `limit:elements`, `limit:use`, `limit:file_bytes`
    Limit(&'static str),
    /// `unsupported:svgz`
    Svgz,
    /// `malformed:...`
    Malformed(&'static str),
}

impl ScanError {
    pub fn reason(&self) -> String {
        match self {
            ScanError::Dtd => "refused:dtd".into(),
            ScanError::Limit(l) => format!("limit:{l}"),
            ScanError::Svgz => "unsupported:svgz".into(),
            ScanError::Malformed(m) => format!("malformed:{m}"),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Scan {
    pub elements: u64,
    pub max_depth: u32,
    pub uses: u64,
    /// Element counts by local name, first-seen order, at most [`MAX_NAMES`].
    pub counts: Vec<(String, u64)>,
    /// Elements whose name did not fit in `counts`.
    pub other: u64,
    pub text: u64,
    pub images_data: u64,
    pub images_external: u64,
    /// `<script>` elements or `on*` event attributes (recorded, never run).
    pub has_script: bool,
    pub has_foreign_object: bool,
    /// Attributes of the root `<svg>` element (values as written, cut).
    pub root: Vec<(String, String)>,
    /// Byte ranges in the scanned bytes of every `href` value (quotes excluded) on an `<image>`
    /// or `<feImage>` element that is a `data:` URI or holds a reference (`&`, which may spell
    /// one), in file order (WP-74A: the renderer decodes each distinct one once).
    pub data_hrefs: Vec<(usize, usize)>,
}

fn find(h: &[u8], n: &[u8]) -> Option<usize> {
    if n.is_empty() || h.len() < n.len() {
        return None;
    }
    h.windows(n.len()).position(|w| w == n)
}

fn local(name: &str) -> &str {
    name.rsplit(':').next().unwrap_or(name)
}

/// Scan `bytes` (§19.25.2 limits).
pub fn scan(bytes: &[u8]) -> Result<Scan, ScanError> {
    if bytes.len() > MAX_BYTES {
        return Err(ScanError::Limit("file_bytes"));
    }
    if bytes.starts_with(&[0x1f, 0x8b]) {
        return Err(ScanError::Svgz);
    }
    if find(bytes, b"<!ENTITY").is_some() {
        return Err(ScanError::Dtd);
    }
    let b = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF][..]).unwrap_or(bytes);
    let bom = bytes.len() - b.len();
    let mut s = Scan::default();
    let mut depth = 0u32;
    let mut seen_root = false;
    let mut i = 0usize;
    while i < b.len() {
        let Some(off) = b[i..].iter().position(|c| *c == b'<') else {
            break;
        };
        i += off;
        let rest = &b[i..];
        if rest.starts_with(b"<!--") {
            match find(&rest[4..], b"-->") {
                Some(e) => i += 4 + e + 3,
                None => return Err(ScanError::Malformed("comment")),
            }
            continue;
        }
        if rest.starts_with(b"<![CDATA[") {
            match find(&rest[9..], b"]]>") {
                Some(e) => i += 9 + e + 3,
                None => return Err(ScanError::Malformed("cdata")),
            }
            continue;
        }
        if rest.starts_with(b"<?") {
            match find(rest, b"?>") {
                Some(e) => i += e + 2,
                None => return Err(ScanError::Malformed("pi")),
            }
            continue;
        }
        if rest.starts_with(b"<!") {
            // DOCTYPE: an external identifier alone is harmless (never fetched); an internal
            // subset can declare entities and attribute defaults, so it is refused.
            let mut j = 2usize;
            let mut q = 0u8;
            while j < rest.len() {
                let c = rest[j];
                if q != 0 {
                    if c == q {
                        q = 0;
                    }
                } else if c == b'"' || c == b'\'' {
                    q = c;
                } else if c == b'[' {
                    return Err(ScanError::Dtd);
                } else if c == b'>' {
                    break;
                }
                j += 1;
            }
            i += j + 1;
            continue;
        }
        if rest.get(1) == Some(&b'/') {
            match rest.iter().position(|c| *c == b'>') {
                Some(e) => i += e + 1,
                None => return Err(ScanError::Malformed("end_tag")),
            }
            depth = depth.saturating_sub(1);
            continue;
        }
        // Start tag: name, attributes, end (quotes respected).
        let mut j = 1usize;
        while j < rest.len() && !rest[j].is_ascii_whitespace() && rest[j] != b'/' && rest[j] != b'>'
        {
            j += 1;
        }
        let name = String::from_utf8_lossy(&rest[1..j]).into_owned();
        if name.is_empty() {
            i += 1;
            continue;
        }
        let mut attrs: Vec<(String, String)> = Vec::new();
        let mut data_hrefs: Vec<(usize, usize)> = Vec::new();
        let mut self_closing = false;
        loop {
            while j < rest.len() && rest[j].is_ascii_whitespace() {
                j += 1;
            }
            if j >= rest.len() {
                return Err(ScanError::Malformed("start_tag"));
            }
            if rest[j] == b'>' {
                j += 1;
                break;
            }
            if rest[j] == b'/' {
                self_closing = true;
                j += 1;
                continue;
            }
            let ks = j;
            while j < rest.len()
                && !rest[j].is_ascii_whitespace()
                && rest[j] != b'='
                && rest[j] != b'>'
                && rest[j] != b'/'
            {
                j += 1;
            }
            let key = String::from_utf8_lossy(&rest[ks..j]).into_owned();
            while j < rest.len() && rest[j].is_ascii_whitespace() {
                j += 1;
            }
            let mut val = String::new();
            if j < rest.len() && rest[j] == b'=' {
                j += 1;
                while j < rest.len() && rest[j].is_ascii_whitespace() {
                    j += 1;
                }
                if j < rest.len() && (rest[j] == b'"' || rest[j] == b'\'') {
                    let q = rest[j];
                    let vs = j + 1;
                    let ve = rest[vs..]
                        .iter()
                        .position(|c| *c == q)
                        .map(|e| vs + e)
                        .ok_or(ScanError::Malformed("attribute"))?;
                    // Only short values are kept (sizes, hrefs' first bytes).
                    val = String::from_utf8_lossy(&rest[vs..ve.min(vs + 256)]).into_owned();
                    let head = val.trim_start();
                    if local(&key) == "href"
                        && ((head.len() >= 5
                            && head.as_bytes()[..5].eq_ignore_ascii_case(b"data:"))
                            || rest[vs..ve].contains(&b'&'))
                    {
                        data_hrefs.push((bom + i + vs, bom + i + ve));
                    }
                    j = ve + 1;
                } else {
                    return Err(ScanError::Malformed("attribute"));
                }
            }
            if attrs.len() < 64 {
                attrs.push((key, val));
            }
        }
        i += j;
        s.elements += 1;
        if s.elements > MAX_ELEMENTS {
            return Err(ScanError::Limit("elements"));
        }
        if !self_closing {
            depth += 1;
        }
        let d = depth.max(1);
        if d > MAX_DEPTH {
            return Err(ScanError::Limit("depth"));
        }
        s.max_depth = s.max_depth.max(d);
        let ln = local(&name).to_owned();
        if !seen_root {
            if ln != "svg" {
                return Err(ScanError::Malformed("not_svg"));
            }
            seen_root = true;
            s.root = attrs
                .iter()
                .map(|(k, v)| (k.clone(), v.chars().take(128).collect()))
                .collect();
        }
        match ln.as_str() {
            "use" => {
                s.uses += 1;
                if s.uses > MAX_USES {
                    return Err(ScanError::Limit("use"));
                }
            }
            "text" => s.text += 1,
            "script" => s.has_script = true,
            "foreignObject" => s.has_foreign_object = true,
            "image" => {
                let href = attrs
                    .iter()
                    .find(|(k, _)| local(k) == "href")
                    .map(|(_, v)| v.trim_start());
                match href {
                    Some(h) if h.len() >= 5 && h.as_bytes()[..5].eq_ignore_ascii_case(b"data:") => {
                        s.images_data += 1
                    }
                    Some(_) => s.images_external += 1,
                    None => {}
                }
            }
            _ => {}
        }
        if ln == "image" || ln == "feImage" {
            s.data_hrefs.extend(data_hrefs);
        }
        if attrs
            .iter()
            .any(|(k, _)| k.len() > 2 && k.as_bytes()[..2].eq_ignore_ascii_case(b"on"))
        {
            s.has_script = true;
        }
        let key: String = ln.chars().take(32).collect();
        if let Some(c) = s.counts.iter_mut().find(|(n, _)| *n == key) {
            c.1 += 1;
        } else if s.counts.len() < MAX_NAMES {
            s.counts.push((key, 1));
        } else {
            s.other += 1;
        }
    }
    if !seen_root {
        return Err(ScanError::Malformed("not_svg"));
    }
    Ok(s)
}

/// A length in px (`px`, `pt`, `pc`, `mm`, `cm`, `in`, unitless); `None` for `%`, `em` or junk.
pub fn length_px(v: &str) -> Option<f64> {
    let v = v.trim();
    let split = v
        .find(|c: char| !(c.is_ascii_digit() || c == '.' || c == '-' || c == '+' || c == 'e'))
        .unwrap_or(v.len());
    let (num, unit) = v.split_at(split);
    let n: f64 = num.parse().ok()?;
    let k = match unit.trim() {
        "" | "px" => 1.0,
        "pt" => 4.0 / 3.0,
        "pc" => 16.0,
        "mm" => 96.0 / 25.4,
        "cm" => 96.0 / 2.54,
        "in" => 96.0,
        _ => return None,
    };
    let px = n * k;
    (px.is_finite() && px > 0.0).then_some(px)
}

/// `viewBox` as `[min-x, min-y, width, height]` (width and height > 0).
pub fn view_box(v: &str) -> Option<[f64; 4]> {
    let n: Vec<f64> = v
        .split(|c: char| c.is_ascii_whitespace() || c == ',')
        .filter(|t| !t.is_empty())
        .map(|t| t.parse::<f64>().ok().filter(|f| f.is_finite()))
        .collect::<Option<Vec<f64>>>()?;
    (n.len() == 4 && n[2] > 0.0 && n[3] > 0.0).then(|| [n[0], n[1], n[2], n[3]])
}

/// Intrinsic size: `width`/`height` in px, else the viewBox size (aspect kept when only one of
/// the two is given).
pub fn intrinsic_size(root: &[(String, String)]) -> Option<(f64, f64)> {
    let get = |k: &str| root.iter().find(|(n, _)| n == k).map(|(_, v)| v.as_str());
    let w = get("width").and_then(length_px);
    let h = get("height").and_then(length_px);
    let vb = get("viewBox").and_then(view_box);
    match (w, h, vb) {
        (Some(w), Some(h), _) => Some((w, h)),
        (Some(w), None, Some(vb)) => Some((w, w * vb[3] / vb[2])),
        (None, Some(h), Some(vb)) => Some((h * vb[2] / vb[3], h)),
        (None, None, Some(vb)) => Some((vb[2], vb[3])),
        _ => None,
    }
}
