//! Tiled TMX/TSX parser shared by `asset-analyze` (facts) and `asset-render` (map drawing)
//! (contract v5 §19.25.2). Owner: WP-72A. Self-contained (std + flate2): `asset-render` includes
//! this file with `#[path]`.
//!
//! The XML scanner is the atlas scanner's rules (a DOCTYPE is skipped whole and never
//! interpreted; only the five predefined entities are decoded) plus the text between tags, which
//! `<data>` needs. Every count is bounded before anything is allocated for it.

use std::io::Read;

/// Most cells of one tile layer (sum over its chunks for infinite maps).
pub const MAX_LAYER_CELLS: u64 = 4_194_304;
/// Most cells decoded over all layers of one map (keeps a 256-layer map within the time bar).
pub const MAX_TOTAL_CELLS: u64 = 16_777_216;
/// Most layers (any kind, groups included).
pub const MAX_LAYERS: usize = 256;
/// Most tilesets.
pub const MAX_TILESETS: usize = 64;
/// Most chunks of one layer.
pub const MAX_CHUNKS: usize = 65_536;
/// Largest inflated layer (or chunk) data.
pub const MAX_INFLATED: u64 = 64 * 1024 * 1024;
/// Most XML tags read.
pub const MAX_TAGS: u64 = 5_000_000;
/// Deepest element nesting of a `.tmx` (WP-74A, FE-7 L2: the open-element stack).
pub const MAX_OPEN_DEPTH: usize = 256;
/// Largest group nesting.
const MAX_GROUP_DEPTH: usize = 64;

pub const FLIP_H: u32 = 0x8000_0000;
pub const FLIP_V: u32 = 0x4000_0000;
pub const FLIP_D: u32 = 0x2000_0000;
/// Every flag bit (the fourth is the hexagonal 120° rotation).
pub const GID_MASK: u32 = 0x0FFF_FFFF;

// ------------------------------------------------------------------ XML scanner

pub struct Tag {
    pub name: String,
    pub attrs: Vec<(String, String)>,
    pub empty: bool,
}

impl Tag {
    pub fn attr(&self, key: &str) -> Option<&str> {
        self.attrs
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.as_str())
    }
}

pub enum Ev<'a> {
    Start(Tag),
    End(&'a [u8]),
    Text(&'a [u8]),
}

fn decode_entities(v: &str) -> String {
    if !v.contains('&') {
        return v.to_owned();
    }
    let mut out = String::with_capacity(v.len());
    let mut rest = v;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        rest = &rest[i..];
        let rep = [
            ("&amp;", '&'),
            ("&lt;", '<'),
            ("&gt;", '>'),
            ("&quot;", '"'),
            ("&apos;", '\''),
        ]
        .iter()
        .find(|(e, _)| rest.starts_with(e));
        match rep {
            Some((e, c)) => {
                out.push(*c);
                rest = &rest[e.len()..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

fn find(h: &[u8], n: &[u8]) -> Option<usize> {
    if h.len() < n.len() {
        return None;
    }
    h.windows(n.len()).position(|w| w == n)
}

/// Scan `bytes`, calling `on` for every start tag, end tag and text run (CDATA is text). Returns
/// `Err` when `on` stops the scan (its message) or the tag limit is passed.
pub fn scan(bytes: &[u8], mut on: impl FnMut(Ev<'_>) -> Result<(), String>) -> Result<(), String> {
    let b = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF][..]).unwrap_or(bytes);
    let mut i = 0usize;
    let mut tags = 0u64;
    while i < b.len() {
        let next = b[i..].iter().position(|c| *c == b'<');
        let text_end = next.map(|o| i + o).unwrap_or(b.len());
        if text_end > i {
            on(Ev::Text(&b[i..text_end]))?;
        }
        let Some(off) = next else {
            break;
        };
        i += off;
        let rest = &b[i..];
        if rest.starts_with(b"<!--") {
            match find(&rest[4..], b"-->") {
                Some(e) => i += 4 + e + 3,
                None => break,
            }
            continue;
        }
        if rest.starts_with(b"<![CDATA[") {
            match find(&rest[9..], b"]]>") {
                Some(e) => {
                    on(Ev::Text(&rest[9..9 + e]))?;
                    i += 9 + e + 3;
                }
                None => break,
            }
            continue;
        }
        if rest.starts_with(b"<?") {
            match find(rest, b"?>") {
                Some(e) => i += e + 2,
                None => break,
            }
            continue;
        }
        if rest.starts_with(b"<!") {
            // DOCTYPE (with an optional internal subset): skipped whole, never expanded.
            let (mut depth, mut j, mut q) = (0i32, 2usize, 0u8);
            while j < rest.len() {
                let c = rest[j];
                if q != 0 {
                    if c == q {
                        q = 0;
                    }
                } else if c == b'"' || c == b'\'' {
                    q = c;
                } else if c == b'[' {
                    depth += 1;
                } else if c == b']' {
                    depth -= 1;
                } else if c == b'>' && depth <= 0 {
                    break;
                }
                j += 1;
            }
            i += j + 1;
            continue;
        }
        if rest.get(1) == Some(&b'/') {
            match rest.iter().position(|c| *c == b'>') {
                Some(e) => {
                    on(Ev::End(rest[2..e].trim_ascii()))?;
                    i += e + 1;
                }
                None => break,
            }
            continue;
        }
        tags += 1;
        if tags > MAX_TAGS {
            return Err("limit:tags".into());
        }
        let mut j = 1usize;
        while j < rest.len() && !rest[j].is_ascii_whitespace() && rest[j] != b'/' && rest[j] != b'>'
        {
            j += 1;
        }
        let name = String::from_utf8_lossy(&rest[1..j]).into_owned();
        let mut attrs = Vec::new();
        let mut empty = false;
        loop {
            while j < rest.len() && rest[j].is_ascii_whitespace() {
                j += 1;
            }
            if j >= rest.len() {
                break;
            }
            if rest[j] == b'>' {
                j += 1;
                break;
            }
            if rest[j] == b'/' {
                empty = true;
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
                        .unwrap_or(rest.len());
                    let raw = String::from_utf8_lossy(&rest[vs..ve.min(vs + 4096)]);
                    if attrs.len() < 32 {
                        attrs.push((key, decode_entities(&raw).chars().take(1024).collect()));
                    }
                    j = (ve + 1).min(rest.len());
                } else {
                    while j < rest.len() && !rest[j].is_ascii_whitespace() && rest[j] != b'>' {
                        j += 1;
                    }
                }
            }
        }
        i += j;
        on(Ev::Start(Tag { name, attrs, empty }))?;
    }
    Ok(())
}

// ------------------------------------------------------------------ model

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Image {
    pub source: String,
    pub width: Option<u32>,
    pub height: Option<u32>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Tileset {
    pub name: String,
    pub tile_width: u32,
    pub tile_height: u32,
    pub tile_count: u32,
    pub columns: u32,
    pub margin: u32,
    pub spacing: u32,
    pub image: Option<Image>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct TilesetRef {
    pub firstgid: u32,
    /// External `.tsx` as written.
    pub source: Option<String>,
    /// Embedded tileset (also filled in by the caller after fetching `source`).
    pub tileset: Option<Tileset>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Chunk {
    pub x: i64,
    pub y: i64,
    pub w: u32,
    pub h: u32,
    /// Row-major GIDs with flag bits (empty when not decoded).
    pub gids: Vec<u32>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Layer {
    pub name: String,
    /// `tile`, `object`, `image`, `group`.
    pub kind: &'static str,
    pub encoding: Option<String>,
    pub compression: Option<String>,
    /// Own flag (the facts) and the effective flag/opacity including enclosing groups.
    pub visible: bool,
    pub effective_visible: bool,
    pub opacity: f32,
    pub width: u32,
    pub height: u32,
    pub chunks: Vec<Chunk>,
    /// `unsupported:zstd`, `malformed:...`, `limit:...` when the data was not decoded.
    pub problem: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Map {
    pub orientation: String,
    pub width: u32,
    pub height: u32,
    pub tile_width: u32,
    pub tile_height: u32,
    pub infinite: bool,
    pub layers: Vec<Layer>,
    pub tilesets: Vec<TilesetRef>,
    pub objects: u64,
    /// Why parsing stopped early or a limit was met (`limit:...`).
    pub stopped: Option<String>,
}

fn u32a(t: &Tag, k: &str) -> u32 {
    t.attr(k)
        .and_then(|v| v.trim().parse::<f64>().ok())
        .filter(|f| f.is_finite() && *f >= 0.0)
        .map(|f| f.min(u32::MAX as f64) as u32)
        .unwrap_or(0)
}

fn i64a(t: &Tag, k: &str) -> i64 {
    t.attr(k)
        .and_then(|v| v.trim().parse::<i64>().ok())
        .unwrap_or(0)
        .clamp(-(1 << 40), 1 << 40)
}

fn tileset_from(t: &Tag) -> Tileset {
    Tileset {
        name: t.attr("name").unwrap_or("").chars().take(128).collect(),
        tile_width: u32a(t, "tilewidth"),
        tile_height: u32a(t, "tileheight"),
        tile_count: u32a(t, "tilecount"),
        columns: u32a(t, "columns"),
        margin: u32a(t, "margin"),
        spacing: u32a(t, "spacing"),
        image: None,
    }
}

fn image_from(t: &Tag) -> Image {
    let n = |k| {
        let v = u32a(t, k);
        (v > 0).then_some(v)
    };
    Image {
        source: t.attr("source").unwrap_or("").to_owned(),
        width: n("width"),
        height: n("height"),
    }
}

/// Parse a `.tsx` tileset (root `<tileset>`).
pub fn parse_tsx(bytes: &[u8]) -> Result<Tileset, String> {
    let mut ts: Option<Tileset> = None;
    let mut depth = 0usize;
    let mut done = false;
    let r = scan(bytes, |ev| {
        match ev {
            Ev::Start(t) => {
                if done {
                    return Err("done".into());
                }
                if ts.is_none() {
                    if t.name != "tileset" {
                        return Err("malformed:not_tsx".into());
                    }
                    ts = Some(tileset_from(&t));
                } else if t.name == "image" && depth == 1 {
                    if let Some(ts) = ts.as_mut() {
                        if ts.image.is_none() {
                            ts.image = Some(image_from(&t));
                        }
                    }
                }
                if !t.empty {
                    depth += 1;
                }
            }
            Ev::End(_) => {
                depth = depth.saturating_sub(1);
                if depth == 0 && ts.is_some() {
                    done = true;
                }
            }
            Ev::Text(_) => {}
        }
        Ok(())
    });
    match (r, ts) {
        (Err(e), _) if e != "done" => Err(e),
        (_, Some(t)) => Ok(t),
        (_, None) => Err("malformed:not_tsx".into()),
    }
}

/// Options for [`parse_tmx`].
#[derive(Clone, Copy)]
pub struct DecodeOpts {
    /// Keep decoded GIDs (the renderer) or only validate them (the analyzer).
    pub keep: bool,
}

struct DataState {
    layer: usize,
    encoding: Option<String>,
    compression: Option<String>,
    text: Vec<u8>,
    tiles: Vec<u32>,
    chunk: Option<Chunk>,
    cells: u64,
}

/// Parse a `.tmx` map, decoding (or validating) its tile layers.
pub fn parse_tmx(bytes: &[u8], opts: DecodeOpts) -> Result<Map, String> {
    let mut map: Option<Map> = None;
    // Group stack: (visible, opacity) of enclosing groups.
    let mut groups: Vec<(bool, f32)> = Vec::new();
    // Open elements (name, and the tile layer it pushed), for context; at most MAX_OPEN_DEPTH.
    let mut open: Vec<(String, Option<usize>)> = Vec::new();
    let mut data: Option<DataState> = None;
    let mut total_cells = 0u64;
    let mut tileset_open: Option<usize> = None;
    let r = scan(bytes, |ev| {
        match ev {
            Ev::Start(t) => {
                let Some(m) = map.as_mut() else {
                    if t.name != "map" {
                        return Err("malformed:not_tmx".into());
                    }
                    map = Some(Map {
                        orientation: t
                            .attr("orientation")
                            .unwrap_or("orthogonal")
                            .chars()
                            .take(32)
                            .collect(),
                        width: u32a(&t, "width"),
                        height: u32a(&t, "height"),
                        tile_width: u32a(&t, "tilewidth"),
                        tile_height: u32a(&t, "tileheight"),
                        infinite: t.attr("infinite") == Some("1"),
                        ..Map::default()
                    });
                    if !t.empty {
                        open.push((t.name, None));
                    }
                    return Ok(());
                };
                if !t.empty && open.len() >= MAX_OPEN_DEPTH {
                    m.stopped = Some("limit:depth".into());
                    return Err("stop".into());
                }
                let (parent, parent_layer) = open
                    .last()
                    .map(|(n, l)| (n.as_str(), *l))
                    .unwrap_or(("", None));
                // The tile layer this element pushes (a `<data>` inside it belongs to it).
                let mut tile_layer: Option<usize> = None;
                let (gv, go) = groups
                    .iter()
                    .fold((true, 1.0f32), |(v, o), g| (v && g.0, o * g.1));
                let layer_like = matches!(
                    t.name.as_str(),
                    "layer" | "objectgroup" | "imagelayer" | "group"
                ) && matches!(parent, "map" | "group");
                if layer_like {
                    if m.layers.len() >= MAX_LAYERS {
                        m.stopped = Some("limit:layers".into());
                        return Err("stop".into());
                    }
                    let visible = t.attr("visible") != Some("0");
                    let opacity = t
                        .attr("opacity")
                        .and_then(|v| v.trim().parse::<f32>().ok())
                        .filter(|f| f.is_finite())
                        .unwrap_or(1.0)
                        .clamp(0.0, 1.0);
                    let kind = match t.name.as_str() {
                        "layer" => "tile",
                        "objectgroup" => "object",
                        "imagelayer" => "image",
                        _ => "group",
                    };
                    m.layers.push(Layer {
                        name: t.attr("name").unwrap_or("").chars().take(128).collect(),
                        kind,
                        visible,
                        effective_visible: visible && gv,
                        opacity: opacity * go,
                        width: u32a(&t, "width"),
                        height: u32a(&t, "height"),
                        ..Layer::default()
                    });
                    if kind == "tile" {
                        tile_layer = Some(m.layers.len() - 1);
                    }
                    if kind == "group" && !t.empty {
                        if groups.len() >= MAX_GROUP_DEPTH {
                            m.stopped = Some("limit:group_depth".into());
                            return Err("stop".into());
                        }
                        groups.push((visible, opacity));
                    }
                } else if t.name == "tileset" && parent == "map" {
                    if m.tilesets.len() >= MAX_TILESETS {
                        m.stopped = Some("limit:tilesets".into());
                        return Err("stop".into());
                    }
                    let source = t.attr("source").map(str::to_owned);
                    m.tilesets.push(TilesetRef {
                        firstgid: u32a(&t, "firstgid"),
                        tileset: source.is_none().then(|| tileset_from(&t)),
                        source,
                    });
                    tileset_open = (!t.empty).then(|| m.tilesets.len() - 1);
                } else if t.name == "image" && parent == "tileset" {
                    if let Some(ts) = tileset_open
                        .and_then(|i| m.tilesets.get_mut(i))
                        .and_then(|r| r.tileset.as_mut())
                    {
                        if ts.image.is_none() {
                            ts.image = Some(image_from(&t));
                        }
                    }
                } else if t.name == "object" {
                    m.objects += 1;
                } else if let (true, Some(li)) = (t.name == "data", parent_layer) {
                    // Only inside a `<layer>` that was read as one (FE-7 L1: a `<layer>` that
                    // is not under `<map>`/`<group>` pushed nothing, so its data is ignored).
                    let l = &mut m.layers[li];
                    l.encoding = t.attr("encoding").map(|s| s.chars().take(16).collect());
                    l.compression = t.attr("compression").map(|s| s.chars().take(16).collect());
                    let cells = l.width as u64 * l.height as u64;
                    if !m.infinite && cells > MAX_LAYER_CELLS {
                        l.problem = Some("limit:cells".into());
                    } else if !m.infinite && total_cells + cells > MAX_TOTAL_CELLS {
                        l.problem = Some("limit:total_cells".into());
                    } else if l.compression.as_deref() == Some("zstd") {
                        l.problem = Some("unsupported:zstd".into());
                    } else if l
                        .compression
                        .as_deref()
                        .is_some_and(|c| c != "zlib" && c != "gzip")
                        || l.encoding
                            .as_deref()
                            .is_some_and(|e| e != "csv" && e != "base64")
                    {
                        l.problem = Some("unsupported:encoding".into());
                    } else {
                        if !m.infinite {
                            total_cells += cells;
                        }
                        data = Some(DataState {
                            layer: li,
                            encoding: l.encoding.clone(),
                            compression: l.compression.clone(),
                            text: Vec::new(),
                            tiles: Vec::new(),
                            chunk: None,
                            cells: 0,
                        });
                    }
                } else if t.name == "chunk" && parent == "data" {
                    let mut drop_data = false;
                    if let Some(d) = data.as_mut() {
                        let l = &mut m.layers[d.layer];
                        let (w, h) = (u32a(&t, "width"), u32a(&t, "height"));
                        let cells = w as u64 * h as u64;
                        if l.chunks.len() >= MAX_CHUNKS {
                            l.problem = Some("limit:chunks".into());
                            drop_data = true;
                        } else if d.cells + cells > MAX_LAYER_CELLS {
                            l.problem = Some("limit:cells".into());
                            drop_data = true;
                        } else if total_cells + cells > MAX_TOTAL_CELLS {
                            l.problem = Some("limit:total_cells".into());
                            drop_data = true;
                        } else {
                            d.cells += cells;
                            total_cells += cells;
                            d.chunk = Some(Chunk {
                                x: i64a(&t, "x"),
                                y: i64a(&t, "y"),
                                w,
                                h,
                                gids: Vec::new(),
                            });
                            d.text.clear();
                            d.tiles.clear();
                        }
                    }
                    if drop_data {
                        data = None;
                    }
                } else if t.name == "tile" && (parent == "data" || parent == "chunk") {
                    if let Some(d) = data.as_mut() {
                        if (d.tiles.len() as u64) < MAX_LAYER_CELLS {
                            d.tiles.push(
                                t.attr("gid")
                                    .and_then(|v| v.trim().parse::<u32>().ok())
                                    .unwrap_or(0),
                            );
                        }
                    }
                }
                if !t.empty {
                    open.push((t.name, tile_layer));
                }
            }
            Ev::Text(x) => {
                let mut over = None;
                if let Some(d) = data.as_mut() {
                    if d.text.len() as u64 + x.len() as u64 > 4 * MAX_INFLATED {
                        over = Some(d.layer);
                    } else {
                        d.text.extend_from_slice(x);
                    }
                }
                if let (Some(li), Some(m)) = (over, map.as_mut()) {
                    m.layers[li].problem = Some("limit:data_bytes".into());
                    data = None;
                }
            }
            Ev::End(name) => {
                open.pop();
                let Some(m) = map.as_mut() else {
                    return Ok(());
                };
                match name {
                    b"group" => {
                        groups.pop();
                    }
                    b"tileset" => tileset_open = None,
                    b"chunk" => {
                        if let Some(d) = data.as_mut() {
                            if let Some(mut c) = d.chunk.take() {
                                match decode(d, c.w, c.h, opts) {
                                    Ok(g) => {
                                        c.gids = g;
                                        m.layers[d.layer].chunks.push(c);
                                    }
                                    Err(e) => m.layers[d.layer].problem = Some(e),
                                }
                            }
                            d.text.clear();
                            d.tiles.clear();
                        }
                    }
                    b"data" => {
                        // Infinite maps pushed their chunks as they closed.
                        if let Some(mut d) = data.take() {
                            if !m.infinite {
                                let (w, h) = (m.layers[d.layer].width, m.layers[d.layer].height);
                                match decode(&mut d, w, h, opts) {
                                    Ok(g) => m.layers[d.layer].chunks.push(Chunk {
                                        x: 0,
                                        y: 0,
                                        w,
                                        h,
                                        gids: g,
                                    }),
                                    Err(e) => m.layers[d.layer].problem = Some(e),
                                }
                            }
                        }
                    }
                    _ => {}
                }
            }
        }
        Ok(())
    });
    match (r, map) {
        (Err(e), Some(m)) if e == "stop" => Ok(m),
        (Err(e), Some(mut m)) if e.starts_with("limit:") => {
            m.stopped = Some(e);
            Ok(m)
        }
        (Err(e), _) => Err(e),
        (Ok(()), Some(m)) => Ok(m),
        (Ok(()), None) => Err("malformed:not_tmx".into()),
    }
}

fn b64_val(c: u8) -> Option<u8> {
    Some(match c {
        b'A'..=b'Z' => c - b'A',
        b'a'..=b'z' => c - b'a' + 26,
        b'0'..=b'9' => c - b'0' + 52,
        b'+' => 62,
        b'/' => 63,
        _ => return None,
    })
}

/// Standard base64, whitespace ignored, padding optional.
pub fn base64_decode(s: &[u8]) -> Result<Vec<u8>, String> {
    let mut out = Vec::with_capacity(s.len() / 4 * 3);
    let (mut acc, mut n) = (0u32, 0u32);
    for &c in s {
        if c.is_ascii_whitespace() {
            continue;
        }
        if c == b'=' {
            break;
        }
        let v = b64_val(c).ok_or_else(|| "malformed:base64".to_owned())?;
        acc = (acc << 6) | v as u32;
        n += 1;
        if n == 4 {
            out.extend_from_slice(&[(acc >> 16) as u8, (acc >> 8) as u8, acc as u8]);
            acc = 0;
            n = 0;
        }
    }
    match n {
        0 => {}
        2 => out.push((acc >> 4) as u8),
        3 => out.extend_from_slice(&[(acc >> 10) as u8, (acc >> 2) as u8]),
        _ => return Err("malformed:base64".into()),
    }
    Ok(out)
}

fn inflate(r: impl Read, expect: u64) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    r.take(expect + 1)
        .read_to_end(&mut out)
        .map_err(|_| "malformed:inflate".to_owned())?;
    Ok(out)
}

fn decode(d: &mut DataState, w: u32, h: u32, opts: DecodeOpts) -> Result<Vec<u32>, String> {
    let cells = w as u64 * h as u64;
    let gids: Vec<u32> = match d.encoding.as_deref() {
        None => {
            // `<tile gid>` children: missing trailing tiles are empty.
            let mut g = std::mem::take(&mut d.tiles);
            if g.len() as u64 > cells {
                return Err("malformed:cell_count".into());
            }
            g.resize(cells as usize, 0);
            g
        }
        Some("csv") => {
            let mut g = Vec::with_capacity(if opts.keep { cells as usize } else { 0 });
            let mut n = 0u64;
            for tok in d.text.split(|c| *c == b',') {
                let tok = tok.trim_ascii();
                if tok.is_empty() {
                    continue;
                }
                n += 1;
                if n > cells {
                    return Err("malformed:cell_count".into());
                }
                let v = std::str::from_utf8(tok)
                    .ok()
                    .and_then(|s| s.parse::<u32>().ok())
                    .ok_or_else(|| "malformed:csv".to_owned())?;
                if opts.keep {
                    g.push(v);
                }
            }
            if n != cells {
                return Err("malformed:cell_count".into());
            }
            g
        }
        Some(_) => {
            let raw = base64_decode(&d.text)?;
            let expect = 4 * cells;
            if expect > MAX_INFLATED {
                return Err("limit:inflated".into());
            }
            let bytes = match d.compression.as_deref() {
                None => raw,
                Some("zlib") => inflate(flate2::read::ZlibDecoder::new(&raw[..]), expect)?,
                Some("gzip") => inflate(flate2::read::GzDecoder::new(&raw[..]), expect)?,
                Some(_) => return Err("unsupported:compression".into()),
            };
            if bytes.len() as u64 != expect {
                return Err("malformed:data_length".into());
            }
            if opts.keep {
                bytes
                    .chunks_exact(4)
                    .map(|c| u32::from_le_bytes([c[0], c[1], c[2], c[3]]))
                    .collect()
            } else {
                Vec::new()
            }
        }
    };
    d.text.clear();
    Ok(if opts.keep { gids } else { Vec::new() })
}

// ------------------------------------------------------------------ references

/// A reference the renderer may hand to `fetch`: no absolute path, drive letter, UNC path, URL
/// scheme or NUL; at most 1,024 bytes. `..` is left to the fetcher (allowed inside the pack).
pub fn ref_ok(name: &str) -> bool {
    let t = name.trim();
    if t.is_empty() || t.len() > 1024 || t.contains('\0') {
        return false;
    }
    let b = t.as_bytes();
    if b[0] == b'/' || b[0] == b'\\' || (b.len() >= 2 && b[1] == b':') {
        return false;
    }
    match t.find(':') {
        Some(i) if i >= 2 => {
            let s = &t[..i];
            !(s.starts_with(|c: char| c.is_ascii_alphabetic())
                && s.chars()
                    .all(|c| c.is_ascii_alphanumeric() || "+.-".contains(c)))
        }
        _ => true,
    }
}

/// `target` joined to the folder of `base` (both relative, `/` separators), with `.` removed and
/// `x/..` collapsed; leading `..` are kept for the fetcher to judge.
pub fn join(base: &str, target: &str) -> String {
    let base = base.replace('\\', "/");
    let target = target.trim().replace('\\', "/");
    let dir = match base.rsplit_once('/') {
        Some((d, _)) => d,
        None => "",
    };
    let mut parts: Vec<&str> = Vec::new();
    for seg in dir.split('/').chain(target.split('/')) {
        match seg {
            "" | "." => {}
            ".." => {
                if parts.last().is_some_and(|p| *p != "..") {
                    parts.pop();
                } else {
                    parts.push("..");
                }
            }
            s => parts.push(s),
        }
    }
    parts.join("/")
}

/// The URIs a map or tileset needs without fetching anything: TMX external tileset sources and
/// embedded tileset images; TSX image. De-duplicated, in file order, only [`ref_ok`] ones.
pub fn first_level_uris(bytes: &[u8], ext: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut add = |u: &str| {
        let u = u.trim();
        if ref_ok(u) && !out.iter().any(|x| x == u) {
            out.push(u.to_owned());
        }
    };
    if ext == "tsx" {
        if let Ok(ts) = parse_tsx(bytes) {
            if let Some(img) = ts.image {
                add(&img.source);
            }
        }
    } else if let Ok(m) = parse_tmx(bytes, DecodeOpts { keep: false }) {
        for r in &m.tilesets {
            match (&r.source, &r.tileset) {
                (Some(s), _) => add(s),
                (None, Some(ts)) => {
                    if let Some(img) = &ts.image {
                        add(&img.source);
                    }
                }
                _ => {}
            }
        }
    }
    out
}
