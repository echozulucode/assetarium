//! Decoded SWF files per blob (FE-8 M1; contract v5 §19.26.15). Owner: WP-77C.
//!
//! An SWF is inflated once per blob into an `asset_render::swf::DecodedSwf` (zlib for `CWS`, LZMA
//! for `ZWS`, the costly part) and kept in a small process-wide LRU (at most [`MAX_ENTRIES`]
//! blobs, weighted by `DecodedSwf::heap_bytes`, at most [`MAX_BYTES`] in all), so the timeline,
//! the thumbnail, the view sizes and every scrubber frame of one SWF share a single decode instead
//! of paying it per request (twice per frame before an analysis row existed). The pixels and errors
//! are those of `asset_render::swf::{timeline, render_swf_frame}`, which are built on the same type.
//!
//! Results are keyed by content hash and depend on nothing else, so failures are kept as well: a
//! broken stream is not inflated again for every frame request. Threads that want the same blob at
//! once share one decode: the first decodes, the others wait for its result.

use std::collections::{HashSet, VecDeque};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, LazyLock};

use asset_render::swf::DecodedSwf;
use asset_render::RenderError;
use parking_lot::{Condvar, Mutex};

/// Most blobs kept.
pub(crate) const MAX_ENTRIES: usize = 4;
/// Most bytes of decoded SWF data kept (one decode is at most 128 MiB, §19.25.2).
pub(crate) const MAX_BYTES: usize = 256 << 20;

/// One blob's decode, or why it failed.
pub(crate) type Decoded = Result<Arc<DecodedSwf>, RenderError>;

fn weight(d: &Decoded) -> usize {
    d.as_ref().map_or(0, |d| d.heap_bytes())
}

#[derive(Default)]
struct State {
    /// Most recently used first.
    lru: VecDeque<(String, Decoded)>,
    bytes: usize,
    /// Blobs being decoded now.
    busy: HashSet<String>,
}

impl State {
    fn hit(&mut self, blob: &str) -> Option<Decoded> {
        let k = self.lru.iter().position(|(b, _)| b == blob)?;
        let item = self.lru.remove(k)?;
        let d = item.1.clone();
        self.lru.push_front(item);
        Some(d)
    }

    fn put(&mut self, blob: &str, d: Decoded) {
        self.put_within(blob, d, MAX_ENTRIES, MAX_BYTES);
    }

    fn put_within(&mut self, blob: &str, d: Decoded, max_entries: usize, max_bytes: usize) {
        if let Some(k) = self.lru.iter().position(|(b, _)| b == blob) {
            if let Some((_, old)) = self.lru.remove(k) {
                self.bytes -= weight(&old);
            }
        }
        self.bytes += weight(&d);
        self.lru.push_front((blob.to_owned(), d));
        while self.lru.len() > max_entries || (self.bytes > max_bytes && self.lru.len() > 1) {
            if let Some((_, old)) = self.lru.pop_back() {
                self.bytes -= weight(&old);
            }
        }
    }
}

static STATE: LazyLock<(Mutex<State>, Condvar)> =
    LazyLock::new(|| (Mutex::new(State::default()), Condvar::new()));

/// SWF decodes done by the catalog in this process (tests and probes).
static DECODES: AtomicU64 = AtomicU64::new(0);

/// SWF files the catalog has decoded so far (FE-8 M1; a process-wide counter for tests).
pub(crate) fn decodes() -> u64 {
    DECODES.load(Ordering::Relaxed)
}

/// The decode of `blob` when it is cached; reads nothing.
pub(crate) fn cached(blob: &str) -> Option<Decoded> {
    STATE.0.lock().hit(blob)
}

/// The decode of `blob`, whose file is `bytes`: from the cache, else decoded now and kept. When
/// another thread is decoding it, waits for that result instead of decoding again.
pub(crate) fn load(blob: &str, bytes: &[u8]) -> Decoded {
    let (lock, cv) = &*STATE;
    {
        let mut st = lock.lock();
        loop {
            if let Some(d) = st.hit(blob) {
                return d;
            }
            if !st.busy.contains(blob) {
                break;
            }
            cv.wait(&mut st);
        }
        st.busy.insert(blob.to_owned());
    }
    // Clears `busy` (and wakes the waiters) even if the decode panics.
    struct Busy<'a>(&'a str);
    impl Drop for Busy<'_> {
        fn drop(&mut self) {
            let (lock, cv) = &*STATE;
            lock.lock().busy.remove(self.0);
            cv.notify_all();
        }
    }
    let busy = Busy(blob);
    DECODES.fetch_add(1, Ordering::Relaxed);
    let d: Decoded = DecodedSwf::decode(bytes).map(Arc::new);
    lock.lock().put(blob, d.clone());
    drop(busy);
    d
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A tiny movie with `n` frames (empty stage), padded with an unknown tag of `pad` bytes.
    fn fws(n: u8, pad: usize) -> Vec<u8> {
        let mut v = b"FWS\x0a\0\0\0\0".to_vec();
        v.push(0); // RECT with 0-bit fields
        v.extend([0, 24, n, 0]); // 24 fps, n frames
        if pad > 0 {
            v.extend(((200u16 << 6) | 0x3F).to_le_bytes());
            v.extend((pad as u32).to_le_bytes());
            v.extend(std::iter::repeat_n(7u8, pad));
        }
        for _ in 0..n {
            v.extend([0x40, 0x00]); // ShowFrame
        }
        v.extend([0, 0]); // End
        let len = v.len() as u32;
        v[4..8].copy_from_slice(&len.to_le_bytes());
        v
    }

    fn decoded(pad: usize) -> Decoded {
        DecodedSwf::decode(&fws(2, pad)).map(Arc::new)
    }

    #[test]
    fn lru_is_bounded_by_entries_and_weight() {
        let mut st = State::default();
        for k in 0..6 {
            st.put(&format!("b{k}"), Err(RenderError::Empty));
        }
        assert_eq!(st.lru.len(), MAX_ENTRIES);
        assert!(st.hit("b0").is_none() && st.hit("b5").is_some());
        // Weighted by the decoded bytes: with room for two 1 MiB decodes, a third evicts the
        // least recently used one.
        let mib = 1 << 20;
        let mut st = State::default();
        let cap = 2 * mib + mib / 2;
        st.put_within("x", decoded(mib), 4, cap);
        st.put_within("y", decoded(mib), 4, cap);
        assert!(st.bytes >= 2 * mib && st.bytes <= cap, "{}", st.bytes);
        assert!(st.hit("x").is_some(), "x is now the most recent");
        st.put_within("z", decoded(mib), 4, cap);
        assert!(st.bytes <= cap, "{}", st.bytes);
        assert!(st.hit("y").is_none(), "the least recently used decode went");
        assert!(st.hit("x").is_some() && st.hit("z").is_some());
        // Replacing an entry keeps the weight right.
        let w = weight(&st.hit("x").unwrap());
        st.put_within("z", Err(RenderError::Empty), 4, cap);
        assert_eq!(st.bytes, w);
    }

    #[test]
    fn a_decode_is_shared_and_kept_with_its_failure() {
        let blob = "b3:swfbody-unit-test";
        let a = load(blob, &fws(3, 0)).unwrap();
        assert_eq!(a.timeline().frames, 3);
        let b = load(blob, b"not an swf").unwrap();
        assert!(Arc::ptr_eq(&a, &b), "the second load is the cached decode");
        let bad = "b3:swfbody-unit-test-bad";
        assert!(load(bad, b"FWS").is_err());
        assert!(cached(bad).unwrap().is_err(), "the failure is kept");
    }
}
