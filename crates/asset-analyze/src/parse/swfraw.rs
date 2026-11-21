//! SWF container checks and a raw tag walker shared by `asset-analyze` (facts) and `asset-render`
//! (frames) (contract v5 §19.25.2, §19.26.4, §19.26.5). Owner: WP-72A, WP-76A2. Self-contained
//! (std, the `swf` crate and `lzma-rs`, which both crates depend on): `asset-render` includes this
//! file with `#[path]`.
//!
//! Sizes are checked before anything is inflated: compressed <= 64 MiB, declared uncompressed
//! <= 128 MiB. LZMA (`ZWS`) bodies are inflated here, never by the `swf` crate (built without its
//! `lzma` feature, whose decoder has no output cap): `lzma-rs` gets the provided unpacked size
//! `declared - 8`, a dictionary memory limit of the same size and a writer that refuses one byte
//! more, so a small hostile file cannot expand past its declared length (<= [`ZWS_MAX_UNCOMPRESSED`]).
//! Tags are walked by their headers (an explicit stack for DefineSprite, nesting <= 8, <= 200,000
//! tags in all) before the `swf` crate parses any single tag, so its recursive sprite reader
//! never meets a deep or huge tag list.

pub const MAX_COMPRESSED: usize = 64 * 1024 * 1024;
pub const MAX_UNCOMPRESSED: u64 = 128 * 1024 * 1024;
pub const MAX_TAGS: u64 = 200_000;
pub const MAX_SPRITE_DEPTH: usize = 8;
/// Largest declared length of an LZMA (`ZWS`) file (§19.26.4): 32 MiB, the contract's floor.
/// FE-8 M1: the WP-76A2 gate measured zeros (128 MiB in ~0.6 s), but a literal-heavy stream
/// decodes one literal per byte in lzma-rs, ~18 MB/s on the 2-core reference VM under load
/// (110 MB: 6.1 s; 32 MB: 1.66 s; liblzma takes 0.64 s for the same 32 MB). At 128 MiB one decode
/// took ~7 s, so the cap comes down to the floor.
pub const ZWS_MAX_UNCOMPRESSED: u64 = 32 * 1024 * 1024;
/// Most frames counted on the main timeline (§19.26.5).
pub const MAX_FRAMES: u32 = 65_535;
/// Most frames sampled for the scrubber (§19.26.5).
pub const MAX_SAMPLES: u32 = 120;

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
    if declared_len as u64 > MAX_UNCOMPRESSED
        || (sig == b"ZWS" && declared_len as u64 > ZWS_MAX_UNCOMPRESSED)
    {
        return Err("limit:uncompressed".into());
    }
    Ok(Head {
        signature: String::from_utf8_lossy(sig).into_owned(),
        version,
        declared_len,
    })
}

/// Inflate (FWS/CWS/ZWS) and read the header: stage, frame rate, frame count, the tag data.
pub fn open(bytes: &[u8]) -> Result<::swf::SwfBuf, String> {
    let h = head(bytes)?;
    if h.signature == "ZWS" {
        // The decoded blocks are released as the `swf` crate copies them, so its copy does
        // not double the peak.
        let fws = unlzma_blocks(bytes, &h)?;
        return ::swf::decompress_swf(fws).map_err(|_| "malformed:header".to_owned());
    }
    ::swf::decompress_swf(bytes).map_err(|_| "malformed:header".to_owned())
}

/// Block size of [`Blocks`]: above glibc's largest mmap threshold (32 MiB), so a released block
/// goes back to the system at once.
const BLOCK: usize = 33 << 20;

/// A byte queue of at most `cap` bytes in blocks: a writer that fails on one byte more, then a
/// reader that releases each block once read.
struct Blocks {
    blocks: std::collections::VecDeque<Vec<u8>>,
    len: usize,
    cap: usize,
    /// Read position in the front block.
    pos: usize,
}

impl std::io::Write for Blocks {
    fn write(&mut self, mut b: &[u8]) -> std::io::Result<usize> {
        if self.len + b.len() > self.cap {
            return Err(std::io::Error::other("past the declared length"));
        }
        let n = b.len();
        while !b.is_empty() {
            let room = self
                .blocks
                .back()
                .map(|v| v.capacity() - v.len())
                .unwrap_or(0);
            if room == 0 {
                let size = BLOCK.min(self.cap - self.len);
                self.blocks.push_back(Vec::with_capacity(size));
                continue;
            }
            let k = room.min(b.len());
            if let Some(v) = self.blocks.back_mut() {
                v.extend_from_slice(&b[..k]);
            }
            self.len += k;
            b = &b[k..];
        }
        Ok(n)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl std::io::Read for Blocks {
    fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
        while let Some(front) = self.blocks.front() {
            if self.pos < front.len() {
                let k = (front.len() - self.pos).min(out.len());
                out[..k].copy_from_slice(&front[self.pos..self.pos + k]);
                self.pos += k;
                return Ok(k);
            }
            self.blocks.pop_front();
            self.pos = 0;
        }
        Ok(0)
    }
}

/// A `ZWS` file decoded into an `FWS` file (header included), §19.26.4: the input is
/// `bytes[12..]` (5 property bytes, then the stream; the compressed-length field is ignored, as
/// Flash does), the output exactly `declared - 8` bytes. A short or bad stream, or one that would
/// write past the declared length, is `malformed:lzma`.
pub fn unlzma(bytes: &[u8], h: &Head) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    std::io::Read::read_to_end(&mut unlzma_blocks(bytes, h)?, &mut out)
        .map_err(|_| "malformed:lzma".to_owned())?;
    Ok(out)
}

fn unlzma_blocks(bytes: &[u8], h: &Head) -> Result<Blocks, String> {
    let body = (h.declared_len as usize).saturating_sub(8);
    let input = bytes
        .get(12..)
        .filter(|b| b.len() > 5)
        .ok_or_else(|| "malformed:lzma".to_owned())?;
    let mut out = Blocks {
        blocks: std::collections::VecDeque::new(),
        len: 0,
        cap: 8 + body,
        pos: 0,
    };
    let mut fws_head = b"FWS".to_vec();
    fws_head.push(h.version);
    fws_head.extend_from_slice(&h.declared_len.to_le_bytes());
    std::io::Write::write_all(&mut out, &fws_head).map_err(|_| "malformed:lzma".to_owned())?;
    let opts = lzma_rs::decompress::Options {
        unpacked_size: lzma_rs::decompress::UnpackedSize::UseProvided(Some(body as u64)),
        memlimit: Some(body.max(1)),
        allow_incomplete: false,
    };
    let mut r = input;
    lzma_rs::lzma_decompress_with_options(&mut r, &mut out, &opts)
        .map_err(|_| "malformed:lzma".to_owned())?;
    if out.len != 8 + body {
        return Err("malformed:lzma".into());
    }
    Ok(out)
}

/// The number of top-level `ShowFrame` tags before `End` (at most [`MAX_FRAMES`]; 1 when there
/// is none), §19.26.5. Stops at a tag past the data. QA-10 D-5: not bounded by [`MAX_TAGS`] (a
/// 65,535-frame file with 3 other tags per frame counted 49,998 frames); this is a scan of tag
/// headers only, at least 2 bytes each, so its cost is bounded by the inflated length
/// (<= [`MAX_UNCOMPRESSED`]: ~67M headers, measured in `tests/wp77_fe8.rs`).
pub fn frame_count(data: &[u8]) -> u32 {
    let (mut pos, mut frames) = (0usize, 0u32);
    while pos < data.len() && frames < MAX_FRAMES {
        let Some((code, hl, bl)) = tag_header(&data[pos..]) else {
            break;
        };
        if hl + bl > data.len() - pos {
            break;
        }
        if code == TAG_END {
            break;
        }
        if code == TAG_SHOW_FRAME {
            frames += 1;
        }
        pos += hl + bl;
    }
    frames.max(1)
}

/// The scrubber's frame rate from the header's fixed-8.8 value (§19.26.5): 12 when it is not
/// finite or <= 0, clamped to [1, 60].
pub fn frame_rate(header_rate: f32) -> f32 {
    let r = if header_rate.is_finite() && header_rate > 0.0 {
        header_rate
    } else {
        12.0
    };
    r.clamp(1.0, 60.0)
}

/// The frames sampled for the scrubber (§19.26.5): `1..=n` when n <= 120, else
/// `1 + floor(i (n - 1) / 119)` for i = 0..=119 (strictly increasing, first 1, last n).
pub fn sample_frames(n: u32) -> Vec<u32> {
    let n = n.max(1);
    if n <= MAX_SAMPLES {
        return (1..=n).collect();
    }
    let k = u64::from(MAX_SAMPLES - 1);
    (0..u64::from(MAX_SAMPLES))
        .map(|i| 1 + (i * u64::from(n - 1) / k) as u32)
        .collect()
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
