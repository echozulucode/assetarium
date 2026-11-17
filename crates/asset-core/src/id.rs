//! Asset ID minting. Owner: WP-11. Contract: implementation-plan §3 (AssetId minting, handles).

use crate::types::AssetId;

/// BLAKE3-keyed XOF in counter mode, 40 bits per candidate, 8 Crockford characters.
pub struct IdMinter {
    key: [u8; 32],
    counter: u64,
}

impl IdMinter {
    pub fn new(key: [u8; 32]) -> Self {
        Self { key, counter: 0 }
    }
    /// Byte-reproducible minter for tests: key = BLAKE3 of the seed.
    pub fn seeded(seed: u64) -> Self {
        todo!("WP-11")
    }
    /// Retries on collision with any ID in any pack ledger, active or tombstoned.
    pub fn mint(&mut self, taken: &impl Fn(&AssetId) -> bool) -> AssetId {
        todo!("WP-11")
    }
}
