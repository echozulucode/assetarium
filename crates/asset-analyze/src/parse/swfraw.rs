//! SWF container checks and a raw tag walker shared by `asset-analyze` (facts) and `asset-render`
//! (frame 1) (contract v5 §19.25.2). Owner: WP-72A. Self-contained (std + the `swf` crate, which
//! both crates depend on): `asset-render` includes this file with `#[path]`.
//!
//! Sizes are checked before anything is inflated: compressed <= 64 MiB, declared uncompressed
//! <= 128 MiB. LZMA (`ZWS`) bodies are never inflated: `lzma-rs`, as the `swf` crate calls it,
//! has no output cap, so a small hostile file could expand without bound (header facts only).
//! Tags are walked by their headers (an explicit stack for DefineSprite, nesting <= 8, <= 200,000
//! tags in all) before the `swf` crate parses any single tag, so its recursive sprite reader
//! never meets a deep or huge tag list.

pub const MAX_COMPRESSED: usize = 64 * 1024 * 1024;
pub const MAX_UNCOMPRESSED: u64 = 128 * 1024 * 1024;
pub const MAX_TAGS: u64 = 200_000;
pub const MAX_SPRITE_DEPTH: usize = 8;

pub const TAG_END: u16 = 0;
pub const TAG_SHOW_FRAME: u16 = 1;
pub const TAG_DEFINE_SPRITE: u16 = 39;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Head {
    /// `FWS`, `CWS` or `ZWS`.
    pub signature: String,
    pub version: u8,
    /// Uncompressed length from the header (header included).
    pub declared_len: u32,
}

/// Signature, version and declared length, with the size limits (§19.25.2).
pub fn head(bytes: &[u8]) -> Result<Head, String> {
    if bytes.len() < 8 {
        return Err("malformed:not_swf".into());
    }
    let sig = &bytes[..3];
    if sig != b"FWS" && sig != b"CWS" && sig != b"ZWS" {
        return Err("malformed:not_swf".into());
    }
    if bytes.len() > MAX_COMPRESSED {
        return Err("limit:file_bytes".into());
    }
    let version = bytes[3];
    let declared_len = u32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]);
    if version == 0 || declared_len < 8 + 5 {
        return Err("malformed:header".into());
    }
    if declared_len as u64 > MAX_UNCOMPRESSED {
        return Err("limit:uncompressed".into());
    }
    Ok(Head {
        signature: String::from_utf8_lossy(sig).into_owned(),
        version,
        declared_len,
    })
}

/// Inflate (FWS/CWS) and read the header: stage, frame rate, frame count, the tag data.
pub fn open(bytes: &[u8]) -> Result<::swf::SwfBuf, String> {
    let h = head(bytes)?;
    if h.signature == "ZWS" {
        return Err("unsupported:lzma".into());
    }
    ::swf::decompress_swf(bytes).map_err(|_| "malformed:header".to_owned())
}

/// `(code, header length, body length)` of the tag at the start of `b`.
pub fn tag_header(b: &[u8]) -> Option<(u16, usize, usize)> {
    if b.len() < 2 {
        return None;
    }
    let v = u16::from_le_bytes([b[0], b[1]]);
    let code = v >> 6;
    let short = (v & 0x3f) as usize;
    if short == 0x3f {
        if b.len() < 6 {
            return None;
        }
        let len = u32::from_le_bytes([b[2], b[3], b[4], b[5]]) as usize;
        Some((code, 6, len))
    } else {
        Some((code, 2, short))
    }
}

/// One tag met by [`walk`].
pub struct RawTag<'a> {
    pub code: u16,
    /// Header and body (what `swf::read::Reader::read_tag` reads).
    pub full: &'a [u8],
    pub body: &'a [u8],
    /// 0 for the top level, 1 inside a DefineSprite, ...
    pub depth: usize,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WalkStats {
    pub tags: u64,
    /// `limit:...` / `malformed:...` when the walk stopped early.
    pub stopped: Option<String>,
}

/// Walk every tag (sprites' tags too, depth-first, in file order). `on` returns false to stop.
pub fn walk<'a>(data: &'a [u8], mut on: impl FnMut(&RawTag<'a>) -> bool) -> WalkStats {
    let mut st = WalkStats::default();
    // (remaining bytes of a tag list, depth)
    let mut stack: Vec<(&'a [u8], usize)> = vec![(data, 0)];
    while let Some((cur, depth)) = stack.pop() {
        let Some((code, hl, bl)) = tag_header(cur) else {
            continue;
        };
        if hl + bl > cur.len() {
            st.stopped = Some("malformed:tag_length".into());
            break;
        }
        if code == TAG_END {
            // the end of this list
            continue;
        }
        st.tags += 1;
        if st.tags > MAX_TAGS {
            st.tags = MAX_TAGS;
            st.stopped = Some("limit:tags".into());
            break;
        }
        let full = &cur[..hl + bl];
        let body = &cur[hl..hl + bl];
        let rest = &cur[hl + bl..];
        if !on(&RawTag {
            code,
            full,
            body,
            depth,
        }) {
            break;
        }
        stack.push((rest, depth));
        if code == TAG_DEFINE_SPRITE && body.len() >= 4 {
            if depth + 1 > MAX_SPRITE_DEPTH {
                st.stopped = Some("limit:sprite_depth".into());
                break;
            }
            stack.push((&body[4..], depth + 1));
        }
    }
    st
}

/// The deepest DefineSprite nesting inside `sprite_body` (0 for none), stopping past `max`.
pub fn sprite_depth(sprite_body: &[u8], max: usize) -> usize {
    let mut deepest = 0usize;
    let mut stack: Vec<(&[u8], usize)> = vec![(sprite_body.get(4..).unwrap_or(&[]), 0)];
    let mut n = 0u64;
    while let Some((cur, depth)) = stack.pop() {
        let Some((code, hl, bl)) = tag_header(cur) else {
            continue;
        };
        if hl + bl > cur.len() {
            continue;
        }
        n += 1;
        if n > MAX_TAGS {
            return max + 1;
        }
        stack.push((&cur[hl + bl..], depth));
        if code == TAG_DEFINE_SPRITE && bl >= 4 {
            deepest = deepest.max(depth + 1);
            if deepest > max {
                return deepest;
            }
            stack.push((&cur[hl + 4..hl + bl], depth + 1));
        }
    }
    deepest
}
