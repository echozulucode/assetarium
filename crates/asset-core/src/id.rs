//! Asset ID minting. Owner: WP-11. Contract: implementation-plan §3 (AssetId minting, handles).

use crate::error::CoreError;
use crate::types::AssetId;

const ALPHABET: &[u8; 32] = b"0123456789abcdefghjkmnpqrstvwxyz";

/// True for a lowercase Crockford base32 byte (no `i l o u`).
pub(crate) fn is_crockford(b: u8) -> bool {
    ALPHABET.contains(&b)
}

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
        Self::new(*blake3::hash(&seed.to_le_bytes()).as_bytes())
    }
    /// Production minter: a fresh 32-byte key from the OS random source.
    pub fn from_os_rng() -> Result<Self, CoreError> {
        let mut key = [0u8; 32];
        getrandom::fill(&mut key)
            .map_err(|e| CoreError::Other(format!("os random source: {e}")))?;
        Ok(Self::new(key))
    }

    fn candidate(&mut self) -> AssetId {
        let mut h = blake3::Hasher::new_keyed(&self.key);
        h.update(&self.counter.to_le_bytes());
        self.counter += 1;
        let mut b = [0u8; 5];
        h.finalize_xof().fill(&mut b);
        let v = b.iter().fold(0u64, |a, &x| a << 8 | u64::from(x)); // 40 bits
        let mut s = String::with_capacity(12);
        s.push_str("ast_");
        for i in (0..8).rev() {
            s.push(ALPHABET[((v >> (5 * i)) & 31) as usize] as char);
        }
        AssetId::from_valid(s)
    }

    /// Retries on collision with any ID in any pack ledger, active or tombstoned.
    pub fn mint(&mut self, taken: &impl Fn(&AssetId) -> bool) -> AssetId {
        loop {
            let id = self.candidate();
            if !taken(&id) {
                return id;
            }
        }
    }
}
