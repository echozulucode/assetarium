//! WAV / OGG Vorbis / MP3 / FLAC facts and waveform peaks (§19.2.4, §19.3.5). Owner: WP-41.

use serde::{Deserialize, Serialize};

use crate::{AnalysisEnvelope, Limits};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct AudioFacts {
    pub codec: String,
    pub sample_rate: u32,
    pub channels: u16,
    pub duration_ms: u64,
    /// Peak and RMS over the decoded signal, dBFS.
    pub peak_dbfs: Option<f32>,
    pub rms_dbfs: Option<f32>,
    /// Loop points from WAV `smpl` or OGG `LOOPSTART`/`LOOPLENGTH` comments, in samples.
    pub loop_points: Option<[u64; 2]>,
    /// The file was decoded only up to `max_audio_seconds`.
    pub truncated: bool,
}

pub fn analyze_audio(bytes: &[u8], ext: &str, limits: &Limits) -> AnalysisEnvelope {
    let _ = (bytes, ext, limits);
    todo!("WP-41")
}

/// Min/max per column of the mixed-down signal, `columns` in 16..=4096, values in -1..=1.
/// Deterministic for identical bytes (§19.3.5).
pub fn peaks(
    bytes: &[u8],
    ext: &str,
    columns: u32,
    limits: &Limits,
) -> Result<Vec<[f32; 2]>, String> {
    let _ = (bytes, ext, columns, limits);
    todo!("WP-41")
}
