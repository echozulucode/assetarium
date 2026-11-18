//! WAV / OGG Vorbis / MP3 / FLAC facts and waveform peaks (§19.2.4, §19.3.5). Owner: WP-41.

use serde::{Deserialize, Serialize};

use crate::{AnalysisEnvelope, AnalysisStatus, IndexFacts, Limits};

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

/// Upper bound on packets read (a hostile stream of empty packets must end).
const MAX_PACKETS: u64 = 4_000_000;
/// Decode errors tolerated before the file is given up on.
const MAX_DECODE_ERRORS: u32 = 256;

struct Scan {
    codec: String,
    rate: u32,
    channels: u16,
    frames: u64,
    /// Frames the container header declares (not trusted for anything but the truncated case).
    header_frames: Option<u64>,
    truncated: bool,
    errors: u32,
}

/// Most frames decoded: `max_audio_seconds` at the declared rate clamped to 8-192 kHz.
fn frame_cap(limits: &Limits, rate: u32) -> u64 {
    limits.max_audio_seconds as u64 * u64::from(rate.clamp(8_000, 192_000))
}

/// Probe, decode (up to `max_audio_seconds`) and hand each decoded block, mixed to interleaved
/// f32, to `sink(samples, channels)`.
fn scan(
    bytes: &[u8],
    ext: &str,
    limits: &Limits,
    mut sink: impl FnMut(&[f32], usize),
) -> Result<Scan, String> {
    use symphonia::core::codecs::audio::AudioDecoderOptions;
    use symphonia::core::errors::Error;
    use symphonia::core::formats::probe::Hint;
    use symphonia::core::formats::{FormatOptions, TrackType};
    use symphonia::core::io::{MediaSourceStream, MediaSourceStreamOptions};
    use symphonia::core::meta::MetadataOptions;

    let mss = MediaSourceStream::new(
        Box::new(std::io::Cursor::new(bytes)),
        MediaSourceStreamOptions::default(),
    );
    let mut hint = Hint::new();
    if !ext.is_empty() {
        hint.with_extension(ext);
    }
    let mut format = symphonia::default::get_probe()
        .probe(
            &hint,
            mss,
            FormatOptions::default(),
            MetadataOptions::default(),
        )
        .map_err(|_| "unsupported".to_string())?;
    let (track_id, params, header_frames) = {
        let track = format
            .default_track(TrackType::Audio)
            .ok_or_else(|| "unsupported:no_audio_track".to_string())?;
        let params = track
            .codec_params
            .as_ref()
            .and_then(|c| c.audio())
            .ok_or_else(|| "unsupported:no_codec_params".to_string())?
            .clone();
        (track.id, params, track.num_frames)
    };
    let codec = symphonia::default::get_codecs()
        .get_audio_decoder(params.codec)
        .map(|r| r.codec.info.short_name.to_owned())
        .unwrap_or_else(|| "unknown".into());
    let mut decoder = symphonia::default::get_codecs()
        .make_audio_decoder(&params, &AudioDecoderOptions::default())
        .map_err(|_| "unsupported:codec".to_string())?;

    let mut rate = params.sample_rate.unwrap_or(0);
    let mut channels = params.channels.as_ref().map(|c| c.count()).unwrap_or(0);
    let mut frames = 0u64;
    let mut errors = 0u32;
    let mut packets = 0u64;
    let mut truncated = false;
    let mut buf: Vec<f32> = Vec::new();
    loop {
        if packets >= MAX_PACKETS {
            truncated = true;
            break;
        }
        let packet = match format.next_packet() {
            Ok(Some(p)) => p,
            Ok(None) => break,
            Err(Error::ResetRequired) => break,
            Err(_) => {
                errors += 1;
                break;
            }
        };
        packets += 1;
        if packet.track_id != track_id {
            continue;
        }
        match decoder.decode(&packet) {
            Ok(audio) => {
                let spec = audio.spec();
                if rate == 0 {
                    rate = spec.rate();
                }
                let ch = spec.channels().count();
                if channels == 0 {
                    channels = ch;
                }
                if ch == 0 {
                    continue;
                }
                buf.clear();
                audio.copy_to_vec_interleaved(&mut buf);
                frames += (buf.len() / ch) as u64;
                sink(&buf, ch);
                // The cap uses a clamped rate: a header that says 0 or 4 billion Hz must not
                // lift or inflate the decode bound (FE-4 M2).
                if frames >= frame_cap(limits, rate) {
                    truncated = true;
                    break;
                }
            }
            Err(Error::DecodeError(_)) | Err(Error::IoError(_)) => {
                errors += 1;
                if errors > MAX_DECODE_ERRORS {
                    break;
                }
            }
            Err(_) => {
                errors += 1;
                break;
            }
        }
    }
    Ok(Scan {
        codec,
        rate,
        channels: channels.min(u16::MAX as usize) as u16,
        frames,
        header_frames,
        truncated,
        errors,
    })
}

fn db(x: f64) -> Option<f32> {
    if x > 0.0 && x.is_finite() {
        Some((20.0 * x.log10()) as f32)
    } else {
        None
    }
}

fn find_ci(hay: &[u8], needle: &[u8]) -> Option<usize> {
    hay.windows(needle.len())
        .position(|w| w.eq_ignore_ascii_case(needle))
}

fn parse_u64_after(hay: &[u8], at: usize) -> Option<u64> {
    let digits: Vec<u8> = hay[at..]
        .iter()
        .take(20)
        .take_while(|b| b.is_ascii_digit())
        .copied()
        .collect();
    std::str::from_utf8(&digits).ok()?.parse().ok()
}

/// WAV `fact` chunk sample count (the true length of block-coded audio such as IMA ADPCM).
fn wav_fact_frames(bytes: &[u8]) -> Option<u64> {
    if bytes.len() < 12 || &bytes[0..4] != b"RIFF" || &bytes[8..12] != b"WAVE" {
        return None;
    }
    let mut p = 12usize;
    for _ in 0..4096 {
        let id = bytes.get(p..p + 4)?;
        let size = u32::from_le_bytes(bytes.get(p + 4..p + 8)?.try_into().ok()?) as usize;
        if id == b"fact" {
            return Some(u32::from_le_bytes(bytes.get(p + 8..p + 12)?.try_into().ok()?) as u64);
        }
        p = (p + 8).checked_add(size)?.checked_add(size & 1)?;
    }
    None
}

fn loop_points(bytes: &[u8], ext: &str) -> Option<[u64; 2]> {
    match ext {
        "wav" => {
            if bytes.len() < 12 || &bytes[0..4] != b"RIFF" || &bytes[8..12] != b"WAVE" {
                return None;
            }
            let mut p = 12usize;
            for _ in 0..4096 {
                let id = bytes.get(p..p + 4)?;
                let size = u32::from_le_bytes(bytes.get(p + 4..p + 8)?.try_into().ok()?) as usize;
                let body = p + 8;
                if id == b"smpl" {
                    let d = bytes.get(body..body.checked_add(size)?.min(bytes.len()))?;
                    let n = u32::from_le_bytes(d.get(28..32)?.try_into().ok()?);
                    if n == 0 {
                        return None;
                    }
                    let l = d.get(36..60)?;
                    let start = u32::from_le_bytes(l[8..12].try_into().ok()?) as u64;
                    let end = u32::from_le_bytes(l[12..16].try_into().ok()?) as u64;
                    return Some([start, end]);
                }
                p = body.checked_add(size)?.checked_add(size & 1)?;
            }
            None
        }
        "ogg" => {
            let head = &bytes[..bytes.len().min(256 * 1024)];
            let s = find_ci(head, b"LOOPSTART=")?;
            let start = parse_u64_after(head, s + 10)?;
            let len = find_ci(head, b"LOOPLENGTH=").and_then(|l| parse_u64_after(head, l + 11));
            Some([start, start.saturating_add(len?)])
        }
        _ => None,
    }
}

pub fn analyze_audio(bytes: &[u8], ext: &str, limits: &Limits) -> AnalysisEnvelope {
    let ext = ext.to_ascii_lowercase();
    let (mut peak, mut sumsq, mut count) = (0f32, 0f64, 0u64);
    let r = scan(bytes, &ext, limits, |samples, _| {
        for &x in samples {
            let a = x.abs();
            if a.is_finite() {
                peak = peak.max(a);
                sumsq += (a as f64) * (a as f64);
            }
        }
        count += samples.len() as u64;
    });
    let sc = match r {
        Ok(s) => s,
        Err(reason) => return crate::failed("audio", crate::versions::AUDIO, reason),
    };
    if sc.frames == 0 {
        return crate::failed("audio", crate::versions::AUDIO, "decode_failed");
    }
    let duration_ms = if sc.rate == 0 {
        0
    } else if sc.truncated {
        // Longer than the decode limit: the container header knows the length.
        let n = sc
            .header_frames
            .filter(|n| *n >= sc.frames)
            .unwrap_or(sc.frames);
        n.saturating_mul(1000) / sc.rate as u64
    } else {
        // The header count excludes encoder padding (ADPCM blocks, MP3 delay); a count larger
        // than what decoded is a lie or a truncated file, and the decoded count wins.
        let n = [sc.header_frames, wav_fact_frames(bytes)]
            .into_iter()
            .flatten()
            .filter(|n| *n > 0 && *n <= sc.frames)
            .min()
            .unwrap_or(sc.frames);
        n.saturating_mul(1000) / sc.rate as u64
    };
    let facts = AudioFacts {
        codec: sc.codec,
        sample_rate: sc.rate,
        channels: sc.channels,
        duration_ms,
        peak_dbfs: db(peak as f64),
        rms_dbfs: if count > 0 {
            db((sumsq / count as f64).sqrt())
        } else {
            None
        },
        loop_points: loop_points(bytes, &ext),
        truncated: sc.truncated,
    };
    let index = IndexFacts {
        duration_ms: Some(duration_ms),
        channels: Some(sc.channels),
        ..Default::default()
    };
    let (status, reason) = if sc.truncated {
        (
            AnalysisStatus::Partial,
            Some("limit:audio_seconds".to_owned()),
        )
    } else if sc.errors > 0 {
        (AnalysisStatus::Partial, Some("decode_errors".to_owned()))
    } else {
        (AnalysisStatus::Ok, None)
    };
    crate::limits::envelope(
        "audio",
        crate::versions::AUDIO,
        status,
        reason,
        index,
        &facts,
    )
}

/// Min/max per column of the mixed-down signal, `columns` in 16..=4096, values in -1..=1.
/// Deterministic for identical bytes (§19.3.5).
pub fn peaks(
    bytes: &[u8],
    ext: &str,
    columns: u32,
    limits: &Limits,
) -> Result<Vec<[f32; 2]>, String> {
    if !(16..=4096).contains(&columns) {
        return Err("columns must be in 16..=4096".into());
    }
    if bytes.len() as u64 > limits.max_file_bytes {
        return Err("limit:file_bytes".into());
    }
    let ext = ext.to_ascii_lowercase();
    // Block size: fine enough for `columns` (about 4 blocks per column) when the header says how
    // long the file is, else a fixed 64 frames. Fixed per input, hence deterministic.
    let hint_frames = header_frames(bytes, &ext, limits).unwrap_or(0);
    let block = if hint_frames > 0 {
        (hint_frames / (columns as u64 * 4)).clamp(1, 4096) as usize
    } else {
        64
    };
    let mut acc = PeakBlocks::new(block, columns as usize * 64);
    let sc = scan(bytes, &ext, limits, |samples, ch| {
        for frame in samples.chunks_exact(ch) {
            let m = frame.iter().sum::<f32>() / ch as f32;
            acc.push(if m.is_finite() {
                m.clamp(-1.0, 1.0)
            } else {
                0.0
            });
        }
    })?;
    let blocks = acc.finish();
    if sc.frames == 0 || blocks.is_empty() {
        return Ok(vec![[0.0, 0.0]; columns as usize]);
    }
    let nb = blocks.len() as u64;
    let mut out = Vec::with_capacity(columns as usize);
    for c in 0..columns as u64 {
        let a = (c * nb / columns as u64).min(nb - 1);
        let b = ((c + 1) * nb / columns as u64).clamp(a + 1, nb);
        let (mut lo, mut hi) = (f32::MAX, f32::MIN);
        for blk in &blocks[a as usize..b as usize] {
            lo = lo.min(blk[0]);
            hi = hi.max(blk[1]);
        }
        out.push([lo.clamp(-1.0, 1.0), hi.clamp(-1.0, 1.0)]);
    }
    Ok(out)
}

/// Min/max blocks of fixed frame count. When more than `max_blocks` exist the resolution is
/// halved (pairs merged, block size doubled), so a header that understates the length cannot
/// make memory grow with the decoded frame count (FE-4 M2). Deterministic for identical input.
struct PeakBlocks {
    block: usize,
    max_blocks: usize,
    blocks: Vec<[f32; 2]>,
    cur: [f32; 2],
    in_cur: usize,
}

impl PeakBlocks {
    fn new(block: usize, max_blocks: usize) -> Self {
        PeakBlocks {
            block: block.max(1),
            max_blocks: max_blocks.max(2),
            blocks: Vec::new(),
            cur: [f32::MAX, f32::MIN],
            in_cur: 0,
        }
    }

    fn push(&mut self, m: f32) {
        self.cur[0] = self.cur[0].min(m);
        self.cur[1] = self.cur[1].max(m);
        self.in_cur += 1;
        if self.in_cur == self.block {
            self.blocks.push(self.cur);
            self.cur = [f32::MAX, f32::MIN];
            self.in_cur = 0;
            if self.blocks.len() >= self.max_blocks {
                self.blocks = self
                    .blocks
                    .chunks(2)
                    .map(|p| {
                        p.iter().fold([f32::MAX, f32::MIN], |a, b| {
                            [a[0].min(b[0]), a[1].max(b[1])]
                        })
                    })
                    .collect();
                self.block *= 2;
            }
        }
    }

    fn finish(mut self) -> Vec<[f32; 2]> {
        if self.in_cur > 0 {
            self.blocks.push(self.cur);
        }
        self.blocks
    }
}

/// Frames the container header declares, without decoding.
fn header_frames(bytes: &[u8], ext: &str, limits: &Limits) -> Option<u64> {
    use symphonia::core::formats::probe::Hint;
    use symphonia::core::formats::{FormatOptions, TrackType};
    use symphonia::core::io::{MediaSourceStream, MediaSourceStreamOptions};
    use symphonia::core::meta::MetadataOptions;
    let _ = limits;
    let mss = MediaSourceStream::new(
        Box::new(std::io::Cursor::new(bytes)),
        MediaSourceStreamOptions::default(),
    );
    let mut hint = Hint::new();
    hint.with_extension(ext);
    let format = symphonia::default::get_probe()
        .probe(
            &hint,
            mss,
            FormatOptions::default(),
            MetadataOptions::default(),
        )
        .ok()?;
    format.default_track(TrackType::Audio)?.num_frames
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn peak_blocks_stay_bounded_and_keep_extremes() {
        let mut acc = PeakBlocks::new(1, 128);
        for i in 0..1_000_000u32 {
            acc.push(if i == 777_777 {
                1.0
            } else {
                ((i % 7) as f32 - 3.0) / 10.0
            });
        }
        assert!(acc.blocks.len() < 128, "blocks {}", acc.blocks.len());
        let out = acc.finish();
        assert!(out.len() < 129);
        let hi = out.iter().map(|b| b[1]).fold(f32::MIN, f32::max);
        assert_eq!(hi, 1.0);
    }

    #[test]
    fn frame_cap_ignores_lying_rates() {
        let l = Limits::default();
        assert_eq!(frame_cap(&l, 0), 1_200 * 8_000);
        assert_eq!(frame_cap(&l, u32::MAX), 1_200 * 192_000);
        assert_eq!(frame_cap(&l, 44_100), 1_200 * 44_100);
    }
}
