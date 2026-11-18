//! WP-45 (FE-4 M2): a header that lies about the sample rate must not lift the decode bound.

use asset_analyze::{analyze, AnalysisStatus, Limits};

/// 8-bit mono PCM WAV with an arbitrary declared sample rate.
fn wav8(rate: u32, frames: usize) -> Vec<u8> {
    let data: Vec<u8> = (0..frames)
        .map(|i| 128u8.wrapping_add((i % 50) as u8))
        .collect();
    let mut v = Vec::new();
    v.extend_from_slice(b"RIFF");
    v.extend_from_slice(&(36 + data.len() as u32).to_le_bytes());
    v.extend_from_slice(b"WAVEfmt ");
    v.extend_from_slice(&16u32.to_le_bytes());
    v.extend_from_slice(&1u16.to_le_bytes()); // PCM
    v.extend_from_slice(&1u16.to_le_bytes()); // mono
    v.extend_from_slice(&rate.to_le_bytes());
    v.extend_from_slice(&rate.to_le_bytes()); // byte rate
    v.extend_from_slice(&1u16.to_le_bytes()); // block align
    v.extend_from_slice(&8u16.to_le_bytes()); // bits
    v.extend_from_slice(b"data");
    v.extend_from_slice(&(data.len() as u32).to_le_bytes());
    v.extend_from_slice(&data);
    v
}

#[test]
fn huge_declared_rate_still_hits_the_seconds_cap() {
    let limits = Limits {
        max_audio_seconds: 1,
        ..Limits::default()
    };
    // 300k frames; a 4 GHz header would have made the cap 4e9 frames (no truncation).
    let wav = wav8(4_000_000_000, 300_000);
    let env = analyze("wav", "x", &wav, &|_: &str| Err("none".to_owned()), &limits)
        .expect("wav has an analyzer");
    assert_eq!(env.status, AnalysisStatus::Partial, "{env:?}");
    assert_eq!(env.reason.as_deref(), Some("limit:audio_seconds"));
}

#[test]
fn normal_rate_is_not_truncated() {
    let limits = Limits::default();
    let env = analyze(
        "wav",
        "x",
        &wav8(8_000, 16_000),
        &|_: &str| Err("none".to_owned()),
        &limits,
    )
    .unwrap();
    assert_eq!(env.status, AnalysisStatus::Ok, "{env:?}");
}
