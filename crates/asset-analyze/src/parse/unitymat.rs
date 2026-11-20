//! Unity YAML material parser shared by `asset-analyze` (facts) and `asset-render` (swatch)
//! (contract v5 §19.25.2). Owner: WP-72A. Self-contained (std only): `asset-render` includes this
//! file with `#[path]`.
//!
//! Not a YAML parser: a line reader for the shape Unity writes (`%YAML 1.1`, `--- !u!21`,
//! `Material:`, `m_SavedProperties` with `m_TexEnvs` / `m_Floats` / `m_Colors`), in both the old
//! (`- first: {name: _X}` / `second: ...`) and the new (`- _X: ...`) list layouts. Values are
//! data; nothing is resolved but `unity-guid:` references through the caller's fetch.

/// Largest `.mat` file accepted.
pub const MAX_BYTES: usize = 1024 * 1024;
/// Most lines read.
pub const MAX_LINES: usize = 100_000;
/// Most properties kept per list (`m_TexEnvs`, `m_Floats`, `m_Colors`, keywords).
pub const MAX_PROPS: usize = 512;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Texture {
    pub name: String,
    /// 32 lowercase hex digits, when the texture has a non-zero GUID.
    pub guid: Option<String>,
    pub file_id: Option<i64>,
    pub scale: [f32; 2],
    pub offset: [f32; 2],
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct UnityMat {
    pub name: String,
    pub shader_file_id: Option<i64>,
    pub shader_guid: Option<String>,
    pub keywords: Vec<String>,
    pub colors: Vec<(String, [f32; 4])>,
    pub floats: Vec<(String, f32)>,
    pub textures: Vec<Texture>,
    /// A list was cut at [`MAX_PROPS`].
    pub truncated: bool,
}

impl UnityMat {
    pub fn color(&self, name: &str) -> Option<[f32; 4]> {
        self.colors.iter().find(|(n, _)| n == name).map(|(_, c)| *c)
    }

    pub fn float(&self, name: &str) -> Option<f32> {
        self.floats.iter().find(|(n, _)| n == name).map(|(_, v)| *v)
    }

    pub fn texture(&self, name: &str) -> Option<&Texture> {
        self.textures.iter().find(|t| t.name == name)
    }

    pub fn has_keyword(&self, k: &str) -> bool {
        self.keywords.iter().any(|x| x == k)
    }
}

/// `unity-guid:<32 hex>` for a texture GUID.
pub fn guid_uri(guid: &str) -> String {
    format!("unity-guid:{guid}")
}

fn unquote(v: &str) -> &str {
    let v = v.trim();
    if v.len() >= 2
        && ((v.starts_with('"') && v.ends_with('"')) || (v.starts_with('\'') && v.ends_with('\'')))
    {
        &v[1..v.len() - 1]
    } else {
        v
    }
}

fn clean(v: &str, max: usize) -> String {
    unquote(v)
        .chars()
        .filter(|c| !c.is_control())
        .take(max)
        .collect()
}

/// `{a: 1, b: x}` as key/value pairs (no nesting, as Unity writes it).
pub fn flow_map(v: &str) -> Vec<(String, String)> {
    let v = v.trim();
    let Some(inner) = v.strip_prefix('{').and_then(|r| r.strip_suffix('}')) else {
        return Vec::new();
    };
    inner
        .split(',')
        .take(16)
        .filter_map(|kv| {
            let (k, val) = kv.split_once(':')?;
            Some((k.trim().to_owned(), val.trim().to_owned()))
        })
        .collect()
}

fn num(v: &str) -> Option<f64> {
    v.trim().parse::<f64>().ok().filter(|f| f.is_finite())
}

/// A finite `f32` (values past the `f32` range are dropped, not turned into infinities).
fn num32(v: &str) -> Option<f32> {
    num(v).map(|f| f as f32).filter(|f| f.is_finite())
}

fn guid_of(v: &str) -> Option<String> {
    let g = v.trim().to_ascii_lowercase();
    (g.len() == 32 && g.bytes().all(|c| c.is_ascii_hexdigit()) && g.bytes().any(|c| c != b'0'))
        .then_some(g)
}

fn indent(l: &str) -> usize {
    l.len() - l.trim_start_matches(' ').len()
}

#[derive(Clone, Copy, PartialEq)]
enum List {
    None,
    TexEnvs,
    Floats,
    Colors,
    Keywords,
}

/// One list entry being read: its name, inline value and nested `key: value` lines.
#[derive(Default)]
struct Entry {
    name: Option<String>,
    value: Option<String>,
    nested: Vec<(String, String)>,
}

/// Parse a Unity material. `Err("not_unity_material")` unless the file starts with `%YAML` and
/// has a top-level `Material:` (in a `!u!21` document when documents are tagged).
pub fn parse(bytes: &[u8]) -> Result<UnityMat, String> {
    if bytes.len() > MAX_BYTES {
        return Err("limit:file_bytes".into());
    }
    let text = String::from_utf8_lossy(bytes);
    let text = text.strip_prefix('\u{feff}').unwrap_or(&text);
    if !text.trim_start().starts_with("%YAML") {
        return Err("not_unity_material".into());
    }
    let mut out = UnityMat::default();
    let mut in_material = false;
    let mut found_material = false;
    let mut doc_tag_ok = true;
    let mut list = List::None;
    let mut list_indent = 0usize;
    let mut item_indent: Option<usize> = None;
    let mut entry: Option<Entry> = None;
    let mut in_props = false;
    for (n, raw) in text.lines().enumerate() {
        if n >= MAX_LINES {
            return Err("limit:lines".into());
        }
        let line = raw.trim_end_matches('\r');
        if line.starts_with("---") {
            flush(&mut entry, list, &mut out);
            list = List::None;
            in_material = false;
            in_props = false;
            doc_tag_ok = line.contains("!u!21") || !line.contains("!u!");
            continue;
        }
        if line.trim().is_empty() || line.trim_start().starts_with('#') || line.starts_with('%') {
            continue;
        }
        let ind = indent(line);
        let body = line.trim_start();
        if ind == 0 {
            flush(&mut entry, list, &mut out);
            list = List::None;
            in_props = false;
            in_material = body == "Material:" && doc_tag_ok && !found_material;
            if in_material {
                found_material = true;
            }
            continue;
        }
        if !in_material {
            continue;
        }
        // Inside a list: a `- ` line at the list's indent starts an entry; deeper lines belong
        // to it; anything at or above the list's indent that is not `- ` ends the list.
        if list != List::None {
            let item = body.starts_with("- ");
            if (ind == list_indent && item) || ind > list_indent {
                if item && item_indent.is_none_or(|i| i == ind) {
                    item_indent = Some(ind);
                    flush(&mut entry, list, &mut out);
                    let item = body[2..].trim();
                    let mut e = Entry::default();
                    if list == List::Keywords {
                        e.name = Some(clean(item, 128));
                    } else if let Some(rest) = item.strip_prefix("first:") {
                        // old layout: `- first:` then `name: _X` on the next line
                        let r = rest.trim();
                        if let Some(nm) = flow_map(r).into_iter().find(|(k, _)| k == "name") {
                            e.name = Some(clean(&nm.1, 128));
                        }
                    } else if let Some((k, v)) = item.split_once(':') {
                        e.name = Some(clean(k, 128));
                        let v = v.trim();
                        if !v.is_empty() {
                            e.value = Some(v.to_owned());
                        }
                    }
                    entry = Some(e);
                } else if let Some(e) = entry.as_mut() {
                    if let Some((k, v)) = body.split_once(':') {
                        let (k, v) = (k.trim(), v.trim());
                        match k {
                            "name" if e.name.is_none() => e.name = Some(clean(v, 128)),
                            "second" if !v.is_empty() => e.value = Some(v.to_owned()),
                            _ => {
                                if e.nested.len() < 16 {
                                    e.nested.push((k.to_owned(), v.to_owned()));
                                }
                            }
                        }
                    }
                }
                continue;
            }
            flush(&mut entry, list, &mut out);
            list = List::None;
        }
        let Some((key, val)) = body.split_once(':') else {
            continue;
        };
        let (key, val) = (key.trim(), val.trim());
        match key {
            "m_Name" if ind == 2 => out.name = clean(val, 128),
            "m_Shader" if ind == 2 => {
                for (k, v) in flow_map(val) {
                    match k.as_str() {
                        "fileID" => out.shader_file_id = num(&v).map(|f| f as i64),
                        "guid" => out.shader_guid = guid_of(&v),
                        _ => {}
                    }
                }
            }
            "m_ShaderKeywords" if ind == 2 => {
                for k in unquote(val).split_whitespace() {
                    push_keyword(&mut out, k);
                }
            }
            "m_ValidKeywords" if ind == 2 => {
                if val.starts_with('[') {
                    for k in val.trim_matches(|c| c == '[' || c == ']').split(',') {
                        push_keyword(&mut out, k.trim());
                    }
                } else {
                    list = List::Keywords;
                    list_indent = ind;
                    item_indent = None;
                }
            }
            "m_SavedProperties" => in_props = true,
            "m_TexEnvs" | "m_Floats" | "m_Colors" if in_props => {
                list = match key {
                    "m_TexEnvs" => List::TexEnvs,
                    "m_Floats" => List::Floats,
                    _ => List::Colors,
                };
                list_indent = ind;
                item_indent = None;
            }
            _ => {}
        }
    }
    flush(&mut entry, list, &mut out);
    if !found_material {
        return Err("not_unity_material".into());
    }
    Ok(out)
}

fn push_keyword(out: &mut UnityMat, k: &str) {
    let k = clean(k, 128);
    if k.is_empty() || out.keywords.contains(&k) {
        return;
    }
    if out.keywords.len() >= MAX_PROPS {
        out.truncated = true;
    } else {
        out.keywords.push(k);
    }
}

fn xy(v: &str, default: f32) -> [f32; 2] {
    let m = flow_map(v);
    let get = |k: &str| {
        m.iter()
            .find(|(n, _)| n == k)
            .and_then(|(_, v)| num32(v))
            .unwrap_or(default)
    };
    [get("x"), get("y")]
}

fn flush(entry: &mut Option<Entry>, list: List, out: &mut UnityMat) {
    let Some(e) = entry.take() else {
        return;
    };
    let Some(name) = e.name.filter(|n| !n.is_empty()) else {
        return;
    };
    match list {
        List::None => {}
        List::Keywords => push_keyword(out, &name),
        List::Floats => {
            if let Some(v) = e.value.as_deref().and_then(num32) {
                if out.floats.len() >= MAX_PROPS {
                    out.truncated = true;
                } else {
                    out.floats.push((name, v));
                }
            }
        }
        List::Colors => {
            if let Some(v) = &e.value {
                let m = flow_map(v);
                let get = |k: &str| m.iter().find(|(n, _)| n == k).and_then(|(_, v)| num32(v));
                if let (Some(r), Some(g), Some(b)) = (get("r"), get("g"), get("b")) {
                    let a = get("a").unwrap_or(1.0);
                    if out.colors.len() >= MAX_PROPS {
                        out.truncated = true;
                    } else {
                        out.colors.push((name, [r, g, b, a]));
                    }
                }
            }
        }
        List::TexEnvs => {
            let mut t = Texture {
                name,
                scale: [1.0, 1.0],
                offset: [0.0, 0.0],
                ..Texture::default()
            };
            for (k, v) in &e.nested {
                match k.as_str() {
                    "m_Texture" => {
                        for (fk, fv) in flow_map(v) {
                            match fk.as_str() {
                                "fileID" => t.file_id = num(&fv).map(|f| f as i64),
                                "guid" => t.guid = guid_of(&fv),
                                _ => {}
                            }
                        }
                    }
                    "m_Scale" => t.scale = xy(v, 1.0),
                    "m_Offset" => t.offset = xy(v, 0.0),
                    _ => {}
                }
            }
            if out.textures.len() >= MAX_PROPS {
                out.truncated = true;
            } else {
                out.textures.push(t);
            }
        }
    }
}

/// Albedo texture names, in the order they are looked for (built-in, URP, HDRP).
pub const ALBEDO_TEXTURES: [&str; 3] = ["_MainTex", "_BaseMap", "_BaseColorMap"];
/// Albedo colour names, in the order they are looked for.
pub const ALBEDO_COLORS: [&str; 2] = ["_Color", "_BaseColor"];

impl UnityMat {
    /// The albedo texture the swatch uses: the first of [`ALBEDO_TEXTURES`] with a GUID.
    pub fn albedo_texture(&self) -> Option<&Texture> {
        ALBEDO_TEXTURES
            .iter()
            .find_map(|n| self.texture(n).filter(|t| t.guid.is_some()))
    }

    /// The albedo colour: the first of [`ALBEDO_COLORS`] present.
    pub fn albedo_color(&self) -> Option<[f32; 4]> {
        ALBEDO_COLORS.iter().find_map(|n| self.color(n))
    }
}

/// The URIs the renderer requests: the albedo texture's `unity-guid:` URI, if any.
pub fn texture_uris(m: &UnityMat) -> Vec<String> {
    m.albedo_texture()
        .and_then(|t| t.guid.as_deref())
        .map(guid_uri)
        .into_iter()
        .collect()
}

/// `unity-guid:` URIs of every texture with a GUID, de-duplicated, in file order.
pub fn all_texture_uris(m: &UnityMat) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for t in &m.textures {
        if let Some(g) = &t.guid {
            let u = guid_uri(g);
            if !out.contains(&u) {
                out.push(u);
            }
        }
    }
    out
}
