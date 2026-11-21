//! The `.blend` reader (contract v5 §19.26.3, §19.26.4), shared by the `blend` analyzer and the
//! thumbnail renderer (`asset-render`, `#[path]`). std, flate2 and ruzstd only. Owner: WP-76A1.
//!
//! - Container: `1F 8B` gzip (one member), `28 B5 2F FD` zstd (frames in sequence, skippable
//!   frames of at most 1 MiB skipped, at most a 64 MiB window per frame), otherwise
//!   uncompressed. Decoding is a stream: nothing holds the decompressed file, block data is
//!   skipped through a small buffer, and the stream is cut at [`Opts::max_bytes`].
//! - Header: legacy 12 bytes (`BLENDER` + `_`/`-` + `v`/`V` + 3 digits) or new 17 bytes
//!   (`BLENDER17-01v` + 4 digits: 8-byte pointers, little-endian).
//! - Block heads: 20 bytes (4-byte pointers), 24 (8-byte, legacy) or 32 (format 1), in the
//!   file's byte order. `ENDB` ends the walk.
//! - `TEST`: i32 width, i32 height, then `w*h` RGBA rows bottom-up; accepted only when
//!   `1 <= w, h <= 1024` and `len == 8 + 4*w*h`.
//!
//! Everything in the file is untrusted data; block codes are reported, never interpreted.

use std::collections::BTreeMap;
use std::io::{self, BufRead, BufReader, Read};

/// Largest accepted `TEST` side.
pub const MAX_THUMB_SIDE: i64 = 1024;
/// Largest zstd window accepted per frame.
pub const MAX_ZSTD_WINDOW: u64 = 64 * 1024 * 1024;
/// Largest skippable zstd frame skipped.
pub const MAX_SKIPPABLE: u32 = 1024 * 1024;
/// Distinct block codes counted.
pub const MAX_CODES: usize = 64;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Compression {
    None,
    Gzip,
    Zstd,
}

impl Compression {
    pub fn as_str(&self) -> &'static str {
        match self {
            Compression::None => "none",
            Compression::Gzip => "gzip",
            Compression::Zstd => "zstd",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Header {
    /// 300 for `v300`, 500 for `v0500`.
    pub file_version: u32,
    /// 0 legacy, 1 `BLENDER17-01`.
    pub header_format: u8,
    pub pointer_size: u8,
    pub big_endian: bool,
}

impl Header {
    /// `"3.0"`, `"2.79"`, `"5.0"` (major, then the remaining digits as a number).
    pub fn version_string(&self) -> String {
        format!("{}.{}", self.file_version / 100, self.file_version % 100)
    }

    fn bhead_len(&self) -> usize {
        match (self.header_format, self.pointer_size) {
            (1, _) => 32,
            (_, 4) => 20,
            _ => 24,
        }
    }
}

/// What to read.
#[derive(Clone, Copy, Debug)]
pub struct Opts {
    /// Decompressed bytes read at most (header included).
    pub max_bytes: u64,
    /// Blocks counted at most (`ENDB` excluded).
    pub max_blocks: u64,
    /// Stop after the first `TEST` block (the renderer).
    pub stop_after_test: bool,
    /// Keep the `TEST` pixels.
    pub keep_pixels: bool,
}

/// The analyzer's walk: 256 MiB, 1,000,000 blocks, no pixels.
pub const FACTS: Opts = Opts {
    max_bytes: 256 * 1024 * 1024,
    max_blocks: 1_000_000,
    stop_after_test: false,
    keep_pixels: false,
};

/// The renderer's walk: up to the `TEST` block or 64 MiB.
pub const THUMB: Opts = Opts {
    max_bytes: 64 * 1024 * 1024,
    max_blocks: u64::MAX,
    stop_after_test: true,
    keep_pixels: true,
};

/// A `TEST` thumbnail: size, and the pixels (RGBA, bottom-up, as stored) when asked for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Thumb {
    pub width: u32,
    pub height: u32,
    pub rgba_bottom_up: Option<Vec<u8>>,
}

#[derive(Clone, Debug)]
pub struct Walk {
    pub compression: Compression,
    pub header: Header,
    pub blocks: u64,
    /// Count by code (4 printable ASCII chars with trailing NULs cut, else `?`).
    pub counts: BTreeMap<String, u64>,
    /// `max_bytes` or `max_blocks` reached before `ENDB`.
    pub truncated: bool,
    pub thumbnail: Option<Thumb>,
    pub warnings: Vec<String>,
    /// Why the walk stopped early: `malformed:block` or `malformed:compression`.
    pub stopped: Option<String>,
}

/// Read a `.blend`. `Err`: no header could be read (`malformed:header`, or
/// `malformed:compression` when the container failed first).
pub fn walk(bytes: &[u8], o: &Opts) -> Result<Walk, String> {
    let (compression, inner): (Compression, Box<dyn Read + '_>) =
        if bytes.starts_with(&[0x1F, 0x8B]) {
            (
                Compression::Gzip,
                Box::new(flate2::read::GzDecoder::new(bytes)),
            )
        } else if bytes.starts_with(&[0x28, 0xB5, 0x2F, 0xFD]) {
            (Compression::Zstd, Box::new(ZstdFrames::new(bytes)))
        } else {
            (Compression::None, Box::new(bytes))
        };
    // Block heads are small reads: buffer them (the cap and the flags stay in `Capped`).
    let mut r = BufReader::with_capacity(
        64 * 1024,
        Capped {
            inner,
            left: o.max_bytes,
            hit_cap: false,
            failed: false,
        },
    );
    let header = read_header(&mut r)?;
    let mut w = Walk {
        compression,
        header,
        blocks: 0,
        counts: BTreeMap::new(),
        truncated: false,
        thumbnail: None,
        warnings: Vec::new(),
        stopped: None,
    };
    let hl = header.bhead_len();
    let mut head = [0u8; 32];
    let mut seen_test = false;
    // The last code and its name: runs of one code (`DATA`) count without allocating.
    let mut last: Option<([u8; 4], String)> = None;
    loop {
        if !fill(&mut r, &mut head[..hl]) {
            w.stop(&r);
            break;
        }
        let code: [u8; 4] = [head[0], head[1], head[2], head[3]];
        if &code == b"ENDB" {
            break;
        }
        let len = block_len(&header, &head[..hl]);
        if len < 0 {
            w.stopped = Some("malformed:block".into());
            break;
        }
        if w.blocks >= o.max_blocks {
            w.truncated = true;
            break;
        }
        w.blocks += 1;
        let name = match &last {
            Some((c, n)) if *c == code => n,
            _ => &last.insert((code, code_name(&code))).1,
        };
        if let Some(c) = w.counts.get_mut(name) {
            *c += 1;
        } else if w.counts.len() < MAX_CODES {
            w.counts.insert(name.clone(), 1);
        } else {
            w.warn("block_codes_capped");
        }
        let len = len as u64;
        if &code == b"TEST" && !seen_test {
            seen_test = true;
            match read_test(&mut r, &header, len, o.keep_pixels) {
                Ok(Some(t)) => w.thumbnail = Some(t),
                Ok(None) => w.warn("thumbnail_malformed"),
                Err(Short) => {
                    w.stop(&r);
                    break;
                }
            }
            if o.stop_after_test {
                break;
            }
            continue;
        }
        if skip(&mut r, len).is_err() {
            w.stop(&r);
            break;
        }
    }
    Ok(w)
}

impl Walk {
    fn warn(&mut self, s: &str) {
        if !self.warnings.iter().any(|x| x == s) {
            self.warnings.push(s.to_owned());
        }
    }

    /// The stream ended, failed or reached the cap inside a block head or block.
    fn stop(&mut self, r: &BufReader<Capped<'_>>) {
        let r = r.get_ref();
        if r.failed {
            self.stopped = Some("malformed:compression".into());
        } else if r.hit_cap {
            self.truncated = true;
        } else {
            self.stopped = Some("malformed:block".into());
        }
    }
}

fn code_name(code: &[u8; 4]) -> String {
    let mut n = 4;
    while n > 0 && code[n - 1] == 0 {
        n -= 1;
    }
    let c = &code[..n];
    if !c.is_empty() && c.iter().all(|b| (0x20..0x7F).contains(b)) {
        String::from_utf8_lossy(c).into_owned()
    } else {
        "?".into()
    }
}

fn i32_at(h: &Header, b: &[u8]) -> i32 {
    let a = [b[0], b[1], b[2], b[3]];
    if h.big_endian {
        i32::from_be_bytes(a)
    } else {
        i32::from_le_bytes(a)
    }
}

fn block_len(h: &Header, head: &[u8]) -> i64 {
    if h.header_format == 1 {
        i64::from_le_bytes([
            head[16], head[17], head[18], head[19], head[20], head[21], head[22], head[23],
        ])
    } else {
        i32_at(h, &head[4..8]) as i64
    }
}

fn read_header(r: &mut BufReader<Capped<'_>>) -> Result<Header, String> {
    let bad = |r: &BufReader<Capped<'_>>| {
        if r.get_ref().failed {
            "malformed:compression".to_string()
        } else {
            "malformed:header".to_string()
        }
    };
    let mut h = [0u8; 17];
    if !fill(r, &mut h[..12]) {
        return Err(bad(r));
    }
    if &h[..7] != b"BLENDER" {
        return Err("malformed:header".into());
    }
    let digits = |s: &[u8]| -> Option<u32> {
        if s.iter().all(u8::is_ascii_digit) {
            std::str::from_utf8(s).ok()?.parse().ok()
        } else {
            None
        }
    };
    if &h[7..10] == b"17-" {
        if !fill(r, &mut h[12..17]) {
            return Err(bad(r));
        }
        if &h[10..13] != b"01v" {
            return Err("malformed:header".into());
        }
        let v = digits(&h[13..17]).ok_or("malformed:header")?;
        return Ok(Header {
            file_version: v,
            header_format: 1,
            pointer_size: 8,
            big_endian: false,
        });
    }
    let pointer_size = match h[7] {
        b'_' => 4,
        b'-' => 8,
        _ => return Err("malformed:header".into()),
    };
    let big_endian = match h[8] {
        b'v' => false,
        b'V' => true,
        _ => return Err("malformed:header".into()),
    };
    let v = digits(&h[9..12]).ok_or("malformed:header")?;
    Ok(Header {
        file_version: v,
        header_format: 0,
        pointer_size,
        big_endian,
    })
}

/// A `TEST` block of `len` bytes. `Ok(None)`: malformed (the rest of the block was skipped).
fn read_test(
    r: &mut BufReader<Capped<'_>>,
    h: &Header,
    len: u64,
    keep: bool,
) -> Result<Option<Thumb>, Short> {
    if len < 8 {
        skip(r, len)?;
        return Ok(None);
    }
    let mut wh = [0u8; 8];
    if !fill(r, &mut wh) {
        return Err(Short);
    }
    let (w, ht) = (i32_at(h, &wh[..4]) as i64, i32_at(h, &wh[4..]) as i64);
    let ok = (1..=MAX_THUMB_SIDE).contains(&w)
        && (1..=MAX_THUMB_SIDE).contains(&ht)
        && len == 8 + 4 * (w * ht) as u64;
    if !ok {
        skip(r, len - 8)?;
        return Ok(None);
    }
    let n = (4 * w * ht) as usize;
    let px = if keep {
        let mut px = vec![0u8; n];
        if !fill(r, &mut px) {
            return Err(Short);
        }
        Some(px)
    } else {
        skip(r, n as u64)?;
        None
    };
    Ok(Some(Thumb {
        width: w as u32,
        height: ht as u32,
        rgba_bottom_up: px,
    }))
}

/// The stream ended (or failed, or reached the cap) before a read was complete; the reader's
/// flags say which.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Short;

/// Fill `buf` completely; false when the stream stopped first.
fn fill(r: &mut impl Read, buf: &mut [u8]) -> bool {
    let mut at = 0;
    while at < buf.len() {
        match r.read(&mut buf[at..]) {
            Ok(0) | Err(_) => return false,
            Ok(k) => at += k,
        }
    }
    true
}

fn skip(r: &mut impl BufRead, mut n: u64) -> Result<(), Short> {
    while n > 0 {
        let k = match r.fill_buf() {
            Ok(b) if !b.is_empty() => (b.len() as u64).min(n) as usize,
            _ => return Err(Short),
        };
        r.consume(k);
        n -= k as u64;
    }
    Ok(())
}

/// The decompressed stream, cut at `left` bytes; records whether the cap or a decoder error
/// ended it.
struct Capped<'a> {
    inner: Box<dyn Read + 'a>,
    left: u64,
    hit_cap: bool,
    failed: bool,
}

impl Read for Capped<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.failed {
            return Ok(0);
        }
        if self.left == 0 {
            if !buf.is_empty() {
                self.hit_cap = true;
            }
            return Ok(0);
        }
        let want = buf.len().min(self.left.min(usize::MAX as u64) as usize);
        match self.inner.read(&mut buf[..want]) {
            Ok(k) => {
                self.left -= k as u64;
                Ok(k)
            }
            Err(e) => {
                self.failed = true;
                Err(e)
            }
        }
    }
}

/// Zstd frames in sequence (RFC 8878 §3.1): data frames through ruzstd's `FrameDecoder` with a
/// 64 MiB window limit, skippable frames (`0x184D2A50`-`5F`, at most 1 MiB) skipped. ruzstd's
/// `StreamingDecoder` reads one frame only, hence this loop.
struct ZstdFrames<'a> {
    src: &'a [u8],
    dec: ruzstd::decoding::FrameDecoder,
    active: bool,
}

impl<'a> ZstdFrames<'a> {
    fn new(src: &'a [u8]) -> ZstdFrames<'a> {
        let mut dec = ruzstd::decoding::FrameDecoder::new();
        dec.set_max_window_size(MAX_ZSTD_WINDOW);
        ZstdFrames {
            src,
            dec,
            active: false,
        }
    }
}

fn bad_data(msg: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, msg.to_owned())
}

impl Read for ZstdFrames<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        loop {
            if self.active {
                while self.dec.can_collect() == 0 && !self.dec.is_finished() {
                    self.dec
                        .decode_blocks(
                            &mut self.src,
                            ruzstd::decoding::BlockDecodingStrategy::UptoBlocks(1),
                        )
                        .map_err(io::Error::other)?;
                }
                let k = Read::read(&mut self.dec, buf)?;
                if k > 0 {
                    return Ok(k);
                }
                if self.dec.is_finished() && self.dec.can_collect() == 0 {
                    self.active = false;
                    continue;
                }
                return Err(bad_data("zstd: no progress"));
            }
            if self.src.is_empty() {
                return Ok(0);
            }
            if self.src.len() < 4 {
                return Err(bad_data("zstd: truncated frame"));
            }
            let magic = u32::from_le_bytes([self.src[0], self.src[1], self.src[2], self.src[3]]);
            if (0x184D_2A50..=0x184D_2A5F).contains(&magic) {
                if self.src.len() < 8 {
                    return Err(bad_data("zstd: truncated skippable frame"));
                }
                let n = u32::from_le_bytes([self.src[4], self.src[5], self.src[6], self.src[7]]);
                if n > MAX_SKIPPABLE || self.src.len() - 8 < n as usize {
                    return Err(bad_data("zstd: skippable frame too large"));
                }
                self.src = &self.src[8 + n as usize..];
                continue;
            }
            self.dec.reset(&mut self.src).map_err(io::Error::other)?;
            self.active = true;
        }
    }
}
