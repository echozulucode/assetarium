//! Decoded SWF bodies and timelines per blob (FE-8 M1). Owner: WP-77C.
//!
//! An LZMA (`ZWS`) file is inflated once per blob and the result kept in a small process-wide LRU
//! (at most [`MAX_ENTRIES`] entries and [`MAX_BYTES`] of bodies), so the timeline, the thumbnail,
//! the view sizes and every scrubber frame of one SWF share a single decode instead of paying it
//! per request (twice per frame before an analysis row existed). The body is kept as the `FWS`
//! file it decodes to (header included), which `asset_render::swf` reads like any uncompressed
//! SWF: the same `swfraw` code inflates it (`unlzma` here, `open` in the renderer) and the same
//! `swf::decompress_swf` reads the header, so frames drawn from it are the frames drawn from the
//! original file.
//!
//! Limits: `swfraw::head` refuses an input over `swfraw::MAX_COMPRESSED` (64 MiB), and an `FWS`
//! body is its own input, so a decoded body over 64 MiB (a `ZWS` declares up to 128 MiB) is kept
//! as the `CWS` file it re-compresses to (zlib level 1, once): the renderer inflates `CWS` with the
//! `swf` crate's own zlib path, several times faster than LZMA. When even that is over 64 MiB
//! (nearly incompressible content) only the timeline is kept and each frame decodes the file once
//! (no longer twice). Timelines of `FWS`/`CWS` files are kept too (no body).
//!
//! Results are keyed by content hash and depend on nothing else, so failures are kept as well:
//! a broken stream is not inflated again for every frame request. Two threads that want the same
//! blob at once share one decode (the second waits for the first).

use std::collections::{HashSet, VecDeque};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, LazyLock};

use asset_render::swf::Timeline;
use asset_render::RenderError;
use parking_lot::{Condvar, Mutex};

/// Container checks and the capped LZMA decoder shared with `asset-analyze` and `asset-render`.
#[allow(dead_code)]
#[path = "../../../asset-analyze/src/parse/swfraw.rs"]
mod swfraw;

/// Most blobs kept.
pub(crate) const MAX_ENTRIES: usize = 4;
/// Most bytes of decoded bodies kept (each body is at most `swfraw::MAX_COMPRESSED`, 64 MiB).
pub(crate) const MAX_BYTES: usize = 256 << 20;

/// What one SWF blob gives: its timeline, and for a `ZWS` file, an SWF the renderer reads
/// without LZMA.
#[derive(Debug)]
pub(crate) struct Entry {
    /// The decoded `FWS` file (header included), or for a body over `swfraw::MAX_COMPRESSED` its
    /// `CWS` re-compression; `None` for `FWS`/`CWS` files and when neither fits.
    pub fws: Option<Arc<Vec<u8>>>,
    /// The timeline (contract v5 §19.26.5), or why it cannot be read.
    pub timeline: Result<Timeline, RenderError>,
}

impl Entry {
    fn bytes(&self) -> usize {
        self.fws.as_ref().map_or(0, |b| b.len())
    }
}

#[derive(Default)]
struct State {
    /// Most recently used first.
    lru: VecDeque<(String, Arc<Entry>)>,
    bytes: usize,
    /// Blobs being decoded now.
    busy: HashSet<String>,
}

impl State {
    fn hit(&mut self, blob: &str) -> Option<Arc<Entry>> {
        let k = self.lru.iter().position(|(b, _)| b == blob)?;
        let item = self.lru.remove(k)?;
        let e = item.1.clone();
        self.lru.push_front(item);
        Some(e)
    }

    fn put(&mut self, blob: &str, e: Arc<Entry>) {
        if let Some(k) = self.lru.iter().position(|(b, _)| b == blob) {
            if let Some((_, old)) = self.lru.remove(k) {
                self.bytes -= old.bytes();
            }
        }
        self.bytes += e.bytes();
        self.lru.push_front((blob.to_owned(), e));
        while self.lru.len() > MAX_ENTRIES || (self.bytes > MAX_BYTES && self.lru.len() > 1) {
            if let Some((_, old)) = self.lru.pop_back() {
                self.bytes -= old.bytes();
            }
        }
    }
}

static STATE: LazyLock<(Mutex<State>, Condvar)> =
    LazyLock::new(|| (Mutex::new(State::default()), Condvar::new()));

/// `ZWS` inflations done by this process (tests and probes).
static DECODES: AtomicU64 = AtomicU64::new(0);

/// `ZWS` bodies inflated by the catalog so far (FE-8 M1; a process-wide counter for tests).
pub(crate) fn decodes() -> u64 {
    DECODES.load(Ordering::Relaxed)
}

/// The entry of `blob` when it is cached; reads nothing.
pub(crate) fn cached(blob: &str) -> Option<Arc<Entry>> {
    STATE.0.lock().hit(blob)
}

/// The file is an LZMA (`ZWS`) SWF.
pub(crate) fn is_zws(bytes: &[u8]) -> bool {
    bytes.starts_with(b"ZWS")
}

/// The entry of `blob`, whose file is `bytes`: from the cache, else computed now and kept. When
/// another thread is computing it, waits for that result instead of decoding again.
pub(crate) fn load(blob: &str, bytes: &[u8]) -> Arc<Entry> {
    let (lock, cv) = &*STATE;
    {
        let mut st = lock.lock();
        loop {
            if let Some(e) = st.hit(blob) {
                return e;
            }
            if !st.busy.contains(blob) {
                break;
            }
            cv.wait(&mut st);
        }
        st.busy.insert(blob.to_owned());
    }
    // Clears `busy` (and wakes the waiters) even if `compute` panics.
    struct Busy<'a>(&'a str);
    impl Drop for Busy<'_> {
        fn drop(&mut self) {
            let (lock, cv) = &*STATE;
            lock.lock().busy.remove(self.0);
            cv.notify_all();
        }
    }
    let busy = Busy(blob);
    let e = Arc::new(compute(bytes));
    {
        let mut st = lock.lock();
        st.put(blob, e.clone());
    }
    drop(busy);
    e
}

/// The renderer's mapping of `swfraw` error codes (`asset_render::swf`).
fn open_err(e: String) -> RenderError {
    if e.starts_with("limit:") {
        RenderError::Limit(format!("SWF {e}"))
    } else if e.starts_with("unsupported:") {
        RenderError::Unsupported(format!("SWF {e}"))
    } else {
        RenderError::Malformed(format!("SWF {e}"))
    }
}

fn compute(bytes: &[u8]) -> Entry {
    let failed = |e: RenderError| Entry {
        fws: None,
        timeline: Err(e),
    };
    if !is_zws(bytes) {
        // `FWS`/`CWS`: the renderer's own timeline (it inflates `CWS` itself).
        return Entry {
            fws: None,
            timeline: asset_render::swf::timeline(bytes),
        };
    }
    let head = match swfraw::head(bytes) {
        Ok(h) => h,
        Err(e) => return failed(open_err(e)),
    };
    DECODES.fetch_add(1, Ordering::Relaxed);
    let fws = match std::panic::catch_unwind(|| swfraw::unlzma(bytes, &head)) {
        Ok(Ok(v)) => v,
        Ok(Err(e)) => return failed(open_err(e)),
        Err(_) => {
            return failed(RenderError::Malformed(
                "renderer panicked on this file".into(),
            ))
        }
    };
    if fws.len() <= swfraw::MAX_COMPRESSED {
        Entry {
            timeline: asset_render::swf::timeline(&fws),
            fws: Some(Arc::new(fws)),
        }
    } else {
        Entry {
            timeline: big_timeline(&fws),
            fws: as_cws(&fws).map(Arc::new),
        }
    }
}

/// The `CWS` file with the same header and body as the `FWS` file `fws` (zlib level 1), when it
/// is at most `swfraw::MAX_COMPRESSED`; `None` as soon as the output passes it.
fn as_cws(fws: &[u8]) -> Option<Vec<u8>> {
    use std::io::Write;
    let mut head = b"CWS".to_vec();
    head.extend_from_slice(fws.get(3..8)?);
    let mut z = flate2::write::ZlibEncoder::new(head, flate2::Compression::fast());
    for chunk in fws.get(8..)?.chunks(1 << 20) {
        z.write_all(chunk).ok()?;
        if z.get_ref().len() > swfraw::MAX_COMPRESSED {
            return None;
        }
    }
    let out = z.finish().ok()?;
    (out.len() <= swfraw::MAX_COMPRESSED).then_some(out)
}

/// `asset_render::swf::timeline` of a decoded `FWS` file over `swfraw::MAX_COMPRESSED`, which
/// `swfraw::head` would refuse as an input: the same steps after the inflate.
fn big_timeline(fws: &[u8]) -> Result<Timeline, RenderError> {
    let r = std::panic::catch_unwind(|| {
        let buf = ::swf::decompress_swf(fws).map_err(|_| open_err("malformed:header".into()))?;
        let frames = swfraw::frame_count(&buf.data);
        Ok(Timeline {
            frames,
            frame_rate: swfraw::frame_rate(buf.header.frame_rate().to_f32()),
            sample: swfraw::sample_frames(frames),
        })
    });
    r.unwrap_or_else(|_| {
        Err(RenderError::Malformed(
            "renderer panicked on this file".into(),
        ))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(n: usize) -> Arc<Entry> {
        Arc::new(Entry {
            fws: (n > 0).then(|| Arc::new(vec![0u8; n])),
            timeline: Err(RenderError::Empty),
        })
    }

    /// A body over 64 MiB is kept as `CWS`: the same header and body, so the same timeline and
    /// frames (shown here on a small movie: three frames, empty stage).
    #[test]
    fn cws_twin_reads_like_the_fws() {
        let mut fws = b"FWS\x0a\0\0\0\0".to_vec();
        fws.push(0); // RECT with 0-bit fields
        fws.extend([0, 24, 3, 0]); // 24 fps, 3 frames
        for _ in 0..3 {
            fws.extend([0x40, 0x00]); // ShowFrame
        }
        fws.extend([0, 0]); // End
        let n = fws.len() as u32;
        fws[4..8].copy_from_slice(&n.to_le_bytes());
        let cws = as_cws(&fws).unwrap();
        assert_eq!(&cws[..3], b"CWS");
        assert_eq!(&cws[3..8], &fws[3..8]);
        let a = asset_render::swf::timeline(&fws).unwrap();
        assert_eq!(a, asset_render::swf::timeline(&cws).unwrap());
        assert_eq!(a.frames, 3);
        assert_eq!(a, big_timeline(&fws).unwrap());
    }

    #[test]
    fn lru_is_bounded_by_entries_and_bytes() {
        let mut st = State::default();
        for k in 0..6 {
            st.put(&format!("b{k}"), entry(0));
        }
        assert_eq!(st.lru.len(), MAX_ENTRIES);
        assert!(st.hit("b0").is_none() && st.hit("b5").is_some());
        let big = 100 << 20;
        st.put("x", entry(big));
        st.put("y", entry(big));
        assert_eq!(st.bytes, 2 * big);
        st.put("z", entry(big));
        assert!(st.bytes <= MAX_BYTES, "{}", st.bytes);
        assert!(st.hit("x").is_none(), "the least recently used body went");
        assert!(st.hit("y").is_some() && st.hit("z").is_some());
        // Replacing an entry keeps the count right.
        st.put("z", entry(1));
        assert_eq!(st.bytes, big + 1);
    }
}
