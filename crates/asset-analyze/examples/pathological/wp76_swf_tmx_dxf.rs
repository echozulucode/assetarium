//! WP-76 hostile files: ZWS/SWF frames, TMX projections and binary DXF (WP-76A2, contract v5 §19.26.4-§19.26.7). Generated, never copied. Used by `gen_pathological` (and so by
//! `just datasets`). Stub until the owning work package fills it.

/// `(file name, bytes, must end failed/partial)`.
pub type Hostile = (&'static str, Vec<u8>, bool);

/// Every hostile file of this set (none yet).
pub fn all() -> Vec<Hostile> {
    Vec::new()
}
