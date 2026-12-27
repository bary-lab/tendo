//! Pure-Rust RIFF/WAVE PCM audio decoder & A/I/U/E/O/Silence lip-sync keyframe generator.
//!
//! Zero external dependencies: decodes 8-bit unsigned PCM, 16-bit signed LE PCM, and 32-bit
//! IEEE float WAV files (mono or stereo/multi-channel), extracts Hann-windowed RMS energy,
//! Zero-Crossing Rate (ZCR), and 7-band Goertzel formant energies, and emits smooth
//! hysteresis-filtered A/I/U/E/O mouth BlendShape & jaw rotation timelines.

use std::fmt::Write as _;

use crate::animation::{AnimationClip, BlendShapeTimeline, Curve, ScalarKeyframe};
use crate::json::JsonValue;
use crate::math::TAU;

/// Decoded mono floating-point audio buffer (`samples` normalized to `[-1.0, 1.0]`).
#[derive(Debug, Clone)]
pub struct WavAudio {
    pub sample_rate: u32,
    pub channels: u16,
    pub bits_per_sample: u16,
    pub samples: Vec<f32>,
    pub duration: f32,
}

/// Lip-sync viseme class compatible with standard Live2D / anime A-I-U-E-O mouth rigs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Viseme {
    Silence,
    A,
    I,
    U,
    E,
    O,
}

impl Viseme {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Silence => "silence",
            Self::A => "A",
            Self::I => "I",
            Self::U => "U",
            Self::E => "E",
            Self::O => "O",
        }
    }

    pub fn vowel_index(self) -> Option<usize> {
        match self {
            Self::A => Some(0),
            Self::I => Some(1),
            Self::U => Some(2),
            Self::E => Some(3),
            Self::O => Some(4),
            Self::Silence => None,
        }
    }

    pub fn jaw_openness(self) -> f32 {
        match self {
            Self::Silence => 0.0,
            Self::A => 1.0,
            Self::O => 0.78,
            Self::E => 0.58,
            Self::U => 0.42,
            Self::I => 0.30,
        }
    }
}

/// Single analyzed audio frame with dominant viseme and smoothed `[A, I, U, E, O]` weights.
#[derive(Debug, Clone, Copy)]
pub struct LipSyncFrame {
    pub time: f32,
    pub viseme: Viseme,
    pub energy: f32,
    /// Smoothed BlendShape weights `[A, I, U, E, O]` in `[0.0, 1.0]`.
    pub weights: [f32; 5],
}

/// Configuration for `generate_lipsync_clip`.
#[derive(Debug, Clone)]
pub struct LipSyncConfig {
    pub clip_name: String,
    pub fps: f32,
    pub slot_name: String,
    pub attachment_name: String,
    /// Optional jaw bone index driven by vowel openness (`-14 deg` at full open `A`).
    pub jaw_bone_index: Option<usize>,
    /// Maximum jaw open angle in degrees (default `-14.0`).
    pub jaw_max_deg: f32,
    /// RMS threshold separating silence from voiced speech (default `0.02`).
    pub silence_threshold: f32,
}

impl Default for LipSyncConfig {
    fn default() -> Self {
        Self {
            clip_name: "lipsync".into(),
            fps: 60.0,
            slot_name: "mouth".into(),
            attachment_name: "mouth".into(),
            jaw_bone_index: None,
            jaw_max_deg: -14.0,
            silence_threshold: 0.02,
        }
    }
}

/// Complete lip-sync analysis output including per-frame visemes and a ready-to-play `AnimationClip`.
#[derive(Debug, Clone)]
pub struct LipSyncResult {
    pub duration: f32,
    pub fps: f32,
    pub frames: Vec<LipSyncFrame>,
    pub clip: AnimationClip,
}

/// Decode a RIFF/WAVE PCM/Float buffer (8-bit u8, 16-bit i16 LE, 32-bit f32 LE, mono/multi-channel).
pub fn decode_wav(bytes: &[u8]) -> Result<WavAudio, String> {
    if bytes.len() < 12 || &bytes[0..4] != b"RIFF" || &bytes[8..12] != b"WAVE" {
        return Err("invalid WAV header (expected RIFF/WAVE)".into());
    }

    let mut pos = 12usize;
    let mut audio_format = 0u16;
    let mut channels = 0u16;
    let mut sample_rate = 0u32;
    let mut bits_per_sample = 0u16;
    let mut has_fmt = false;
    let mut data_slice: Option<&[u8]> = None;

    while let Some(hdr_end) = pos.checked_add(8) {
        if hdr_end > bytes.len() {
            break;
        }
        let cid = &bytes[pos..pos + 4];
        let clen = u32::from_le_bytes([
            bytes[pos + 4],
            bytes[pos + 5],
            bytes[pos + 6],
            bytes[pos + 7],
        ]) as usize;
        let payload_start = hdr_end;
        let payload_end = payload_start
            .checked_add(clen)
            .ok_or("WAV chunk size overflow")?;
        if payload_end > bytes.len() {
            return Err(format!("truncated WAV chunk starting at byte {pos}"));
        }
        let payload = &bytes[payload_start..payload_end];

        if cid == b"fmt " {
            if payload.len() < 16 {
                return Err("WAV fmt chunk shorter than 16 bytes".into());
            }
            audio_format = u16::from_le_bytes([payload[0], payload[1]]);
            channels = u16::from_le_bytes([payload[2], payload[3]]);
            sample_rate = u32::from_le_bytes([payload[4], payload[5], payload[6], payload[7]]);
            bits_per_sample = u16::from_le_bytes([payload[14], payload[15]]);
            has_fmt = true;
        } else if cid == b"data" {
            data_slice = Some(payload);
        }

        // RIFF chunks are word-aligned (padded to even byte count)
        let advance = clen.checked_add(clen & 1).ok_or("WAV chunk pad overflow")?;
        pos = match payload_start.checked_add(advance) {
            Some(next) => next,
            None => break,
        };
    }

    if !has_fmt {
        return Err("WAV missing fmt chunk".into());
    }
    if channels == 0 || sample_rate == 0 {
        return Err("WAV has zero channels or zero sample rate".into());
    }
    let data = data_slice.ok_or("WAV missing data chunk")?;

    let bytes_per_sample = match (audio_format, bits_per_sample) {
        (1, 8) => 1usize,
        (1, 16) => 2usize,
        (3, 32) => 4usize,
        _ => {
            return Err(format!(
                "unsupported WAV format={audio_format} bits={bits_per_sample} (expected PCM 8/16 or Float 32)"
            ));
        }
    };

    let ch_n = channels as usize;
    let frame_bytes = bytes_per_sample
        .checked_mul(ch_n)
        .ok_or("WAV frame size overflow")?;
    if frame_bytes == 0 {
        return Err("invalid WAV frame stride".into());
    }
    let frame_count = data.len() / frame_bytes;
    let inv_ch = 1.0 / (ch_n as f32);
    let mut samples = Vec::with_capacity(frame_count);

    for frame in data.chunks_exact(frame_bytes) {
        let mut acc = 0.0f32;
        for ch_bytes in frame.chunks_exact(bytes_per_sample) {
            let s = match (audio_format, bits_per_sample) {
                (1, 8) => (ch_bytes[0] as f32 - 128.0) / 128.0,
                (1, 16) => i16::from_le_bytes([ch_bytes[0], ch_bytes[1]]) as f32 / 32768.0,
                (3, 32) => {
                    let v = f32::from_le_bytes([
                        ch_bytes[0],
                        ch_bytes[1],
                        ch_bytes[2],
                        ch_bytes[3],
                    ]);
                    if v.is_finite() {
                        v.clamp(-1.0, 1.0)
                    } else {
                        0.0
                    }
                }
                _ => 0.0,
            };
            acc += s;
        }
        samples.push(acc * inv_ch);
    }

    let duration = samples.len() as f32 / sample_rate as f32;
    Ok(WavAudio {
        sample_rate,
        channels,
        bits_per_sample,
        samples,
        duration,
    })
}

/// Encode mono float samples `[-1.0, 1.0]` as standard 16-bit signed LE PCM RIFF/WAVE bytes.
pub fn encode_wav_pcm16(sample_rate: u32, samples: &[f32]) -> Vec<u8> {
    let data_bytes = (samples.len() * 2) as u32;
    let riff_size = 36u32.saturating_add(data_bytes);
    let mut out = Vec::with_capacity(44 + samples.len() * 2);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&riff_size.to_le_bytes());
    out.extend_from_slice(b"WAVE");
    out.extend_from_slice(b"fmt ");
    out.extend_from_slice(&16u32.to_le_bytes()); // PCM fmt length
    out.extend_from_slice(&1u16.to_le_bytes()); // PCM
    out.extend_from_slice(&1u16.to_le_bytes()); // mono
    out.extend_from_slice(&sample_rate.to_le_bytes());
    out.extend_from_slice(&(sample_rate * 2).to_le_bytes()); // byte rate
    out.extend_from_slice(&2u16.to_le_bytes()); // block align
    out.extend_from_slice(&16u16.to_le_bytes()); // bits per sample
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_bytes.to_le_bytes());
    for &s in samples {
        let q = (s.clamp(-1.0, 1.0) * 32767.0).round() as i16;
        out.extend_from_slice(&q.to_le_bytes());
    }
    out
}

/// Compute single-frequency spectral power via Goertzel resonator over a windowed frame.
#[inline]
fn goertzel_power(windowed: &[f32], freq_hz: f32, sample_rate: f32) -> f32 {
    if freq_hz >= sample_rate * 0.49 || windowed.is_empty() {
        return 0.0;
    }
    let omega = TAU * freq_hz / sample_rate;
    let coeff = 2.0 * omega.cos();
    let mut s1 = 0.0f32;
    let mut s2 = 0.0f32;
    for &x in windowed {
        let s0 = x + coeff * s1 - s2;
        s2 = s1;
        s1 = s0;
    }
    let power = s1 * s1 + s2 * s2 - coeff * s1 * s2;
    power.max(0.0) / ((windowed.len() as f32).powi(2).max(1.0))
}

fn classify_frame_viseme(
    windowed: &[f32],
    raw_slice: &[f32],
    sample_rate: f32,
) -> Viseme {
    // Zero-Crossing Rate (Hz)
    let mut zc = 0u32;
    for pair in raw_slice.windows(2) {
        if (pair[0] >= 0.0) != (pair[1] >= 0.0) {
            zc += 1;
        }
    }
    let zcr_hz = (zc as f32 / raw_slice.len().max(1) as f32) * sample_rate * 0.5;

    // 7 canonical vowel formant probes (Hz): F1 low/mid/open + F2 back/central/front-E/front-I
    const PROBES: [f32; 7] = [300.0, 500.0, 750.0, 950.0, 1250.0, 1950.0, 2350.0];
    let mut e = [0.0f32; 7];
    let mut total = 1e-12f32;
    for (dst, &hz) in e.iter_mut().zip(PROBES.iter()) {
        let p = goertzel_power(windowed, hz, sample_rate).sqrt();
        *dst = p;
        total += p;
    }
    for v in &mut e {
        *v /= total;
    }

    let zcr_front = ((zcr_hz - 1100.0) / 3000.0).clamp(0.0, 0.22);
    let scores = [
        // A: F1 ~750, F2 ~1250
        e[2] + e[4] - 0.45 * e[6] - 0.35 * e[0],
        // I: F1 ~300, F2 ~2350
        e[0] + e[6] - 0.45 * e[2] - 0.35 * e[3] + zcr_front,
        // U: F1 ~300, F2 ~950
        e[0] + e[3] - 0.55 * e[5] - 0.55 * e[6] - 0.35 * e[2],
        // E: F1 ~500, F2 ~1950
        e[1] + e[5] - 0.40 * e[3] - 0.35 * e[0] + 0.4 * zcr_front,
        // O: F1 ~500, F2 ~950
        e[1] + e[3] - 0.50 * e[5] - 0.50 * e[6] - 0.30 * e[0],
    ];

    let vowels = [Viseme::A, Viseme::I, Viseme::U, Viseme::E, Viseme::O];
    let mut best_idx = 0usize;
    let mut best_score = f32::NEG_INFINITY;
    for (i, &sc) in scores.iter().enumerate() {
        if sc > best_score {
            best_score = sc;
            best_idx = i;
        }
    }
    vowels[best_idx]
}

/// Thin redundant flat scalar keyframes while preserving transitions and endpoints.
fn thin_scalar_keyframes(raw: &[ScalarKeyframe], eps: f32) -> Vec<ScalarKeyframe> {
    if raw.len() <= 2 {
        return raw.to_vec();
    }
    let mut out = Vec::with_capacity(raw.len());
    out.push(raw[0].clone());
    for i in 1..(raw.len() - 1) {
        let prev = &raw[i - 1];
        let cur = &raw[i];
        let next = &raw[i + 1];
        if (cur.value - prev.value).abs() > eps || (next.value - cur.value).abs() > eps {
            out.push(cur.clone());
        }
    }
    if let Some(last) = raw.last() {
        out.push(last.clone());
    }
    out
}

/// Analyze a WAV audio buffer and generate smoothed A/I/U/E/O/Silence lip-sync frames
/// plus a ready-to-play `AnimationClip` driving mouth BlendShapes and optional jaw rotation.
pub fn generate_lipsync_clip(
    wav_bytes: &[u8],
    cfg: &LipSyncConfig,
) -> Result<LipSyncResult, String> {
    let audio = decode_wav(wav_bytes)?;
    let fps = cfg.fps.clamp(10.0, 120.0);
    let duration = audio.duration.max(1.0 / fps);
    let num_frames = ((duration * fps).ceil() as usize).max(1);
    let sr = audio.sample_rate as f32;
    let win_len = ((sr * 0.025) as usize).clamp(64, 2048);

    // Precompute Hann window
    let hann: Vec<f32> = (0..win_len)
        .map(|i| 0.5 * (1.0 - (TAU * i as f32 / (win_len.saturating_sub(1).max(1) as f32)).cos()))
        .collect();
    let mut windowed = vec![0.0f32; win_len];

    // Attack/release envelope coefficients & dual-threshold Schmitt hysteresis
    let dt = 1.0 / fps;
    let attack_a = 1.0 - (-dt / 0.012).exp();
    let release_a = 1.0 - (-dt / 0.025).exp();
    let open_thresh = cfg.silence_threshold.max(1e-4);
    let close_thresh = open_thresh * 0.65;

    let mut env = 0.0f32;
    let mut voiced = false;
    let mut cur_viseme = Viseme::Silence;
    let mut pending_viseme = Viseme::Silence;
    let mut pending_streak = 0u32;
    let mut weights = [0.0f32; 5];

    let mut frames = Vec::with_capacity(num_frames);

    for fi in 0..num_frames {
        let t = (fi as f32 / fps).min(duration);
        let center = (t * sr) as usize;
        let half = win_len / 2;
        let start = center.saturating_sub(half);
        let end = (start + win_len).min(audio.samples.len());
        let raw_slice = if start < end {
            &audio.samples[start..end]
        } else {
            &[]
        };

        // RMS energy
        let rms = if raw_slice.is_empty() {
            0.0
        } else {
            let sum_sq: f32 = raw_slice.iter().map(|&x| x * x).sum();
            (sum_sq / raw_slice.len() as f32).sqrt()
        };

        // Smooth attack/release envelope
        let coef = if rms > env { attack_a } else { release_a };
        env += (rms - env) * coef;

        // Hysteresis voicing gate
        if voiced {
            if env < close_thresh {
                voiced = false;
            }
        } else if env > open_thresh {
            voiced = true;
        }

        let raw_viseme = if !voiced || raw_slice.len() < 16 {
            Viseme::Silence
        } else {
            windowed.fill(0.0);
            for ((dst, &s), &w) in windowed.iter_mut().zip(raw_slice.iter()).zip(hann.iter()) {
                *dst = s * w;
            }
            classify_frame_viseme(&windowed, raw_slice, sr)
        };

        // Debounce rapid single-frame flicker (require >= 2 consecutive frames to switch non-silence)
        if raw_viseme == cur_viseme {
            pending_viseme = raw_viseme;
            pending_streak = 0;
        } else if raw_viseme == Viseme::Silence || cur_viseme == Viseme::Silence {
            cur_viseme = raw_viseme;
            pending_viseme = raw_viseme;
            pending_streak = 0;
        } else if raw_viseme == pending_viseme {
            pending_streak += 1;
            if pending_streak >= 1 {
                cur_viseme = raw_viseme;
                pending_streak = 0;
            }
        } else {
            pending_viseme = raw_viseme;
            pending_streak = 0;
        }

        let gain = ((env - close_thresh) / (open_thresh * 4.0)).clamp(0.0, 1.0);
        let mut target = [0.0f32; 5];
        if let Some(vi) = cur_viseme.vowel_index() {
            target[vi] = (0.35 + 0.65 * gain).clamp(0.0, 1.0);
        }
        for (w, &tgt) in weights.iter_mut().zip(target.iter()) {
            let k = if tgt > *w { 0.55 } else { 0.35 };
            *w += (tgt - *w) * k;
            if *w < 1e-3 {
                *w = 0.0;
            }
        }

        frames.push(LipSyncFrame {
            time: t,
            viseme: cur_viseme,
            energy: env,
            weights,
        });
    }

    // Build ready-to-play AnimationClip (5 mouth BlendShapes + optional jaw rotate)
    let mut clip = AnimationClip::new(&cfg.clip_name, duration, false);
    const SHAPE_NAMES: [&str; 5] = ["mouth_a", "mouth_i", "mouth_u", "mouth_e", "mouth_o"];
    for (si, &shape) in SHAPE_NAMES.iter().enumerate() {
        let raw_kf: Vec<ScalarKeyframe> = frames
            .iter()
            .map(|f| ScalarKeyframe::new(f.time, f.weights[si], Curve::Linear))
            .collect();
        let thinned = thin_scalar_keyframes(&raw_kf, 0.02);
        if thinned.iter().any(|k| k.value > 0.01) {
            clip.blendshapes.push(BlendShapeTimeline {
                slot_name: cfg.slot_name.clone(),
                attachment_name: cfg.attachment_name.clone(),
                shape_name: shape.into(),
                frames: thinned,
            });
        }
    }

    if let Some(jaw_bi) = cfg.jaw_bone_index {
        let raw_jaw: Vec<ScalarKeyframe> = frames
            .iter()
            .map(|f| {
                let open = f.viseme.jaw_openness() * (f.weights.iter().copied().fold(0.0f32, f32::max));
                ScalarKeyframe::new(f.time, cfg.jaw_max_deg * open, Curve::Linear)
            })
            .collect();
        let thinned = thin_scalar_keyframes(&raw_jaw, 0.25);
        clip.add_rotate(jaw_bi, thinned);
    }

    Ok(LipSyncResult {
        duration,
        fps,
        frames,
        clip,
    })
}

/// Format lip-sync keyframes as an embeddable `.tendo` DSL `anim` block.
pub fn lipsync_to_tendo_dsl(
    res: &LipSyncResult,
    anim_name: &str,
    slot: &str,
    jaw_bone: Option<&str>,
) -> String {
    let mut out = String::with_capacity(1024);
    let _ = writeln!(
        out,
        "# Generated by `tendo lipsync` ({:.2}s @ {:.0}fps)",
        res.duration, res.fps
    );
    let _ = writeln!(out, "anim {anim_name} duration={:.3} loop=false", res.duration);
    for tl in &res.clip.blendshapes {
        let _ = write!(out, "  key {slot}.blendshape:{}", tl.shape_name);
        for kf in &tl.frames {
            let _ = write!(out, " {:.3}={:.2}", kf.time, kf.value);
        }
        out.push_str(" curve=linear\n");
    }
    if let (Some(jb), Some(jtl)) = (jaw_bone, res.clip.bone_rotate.first()) {
        let _ = write!(out, "  key {jb}.rotate");
        for kf in &jtl.frames {
            let _ = write!(out, " {:.3}={:.2}", kf.time, kf.value);
        }
        out.push_str(" curve=linear\n");
    }
    out
}

/// Serialize lip-sync frames and summary metadata as JSON.
pub fn lipsync_to_json(res: &LipSyncResult) -> JsonValue {
    let arr: Vec<JsonValue> = res
        .frames
        .iter()
        .map(|f| {
            JsonValue::obj(vec![
                ("time", JsonValue::num(f.time)),
                ("viseme", JsonValue::String(f.viseme.as_str().into())),
                ("energy", JsonValue::num(f.energy)),
                ("A", JsonValue::num(f.weights[0])),
                ("I", JsonValue::num(f.weights[1])),
                ("U", JsonValue::num(f.weights[2])),
                ("E", JsonValue::num(f.weights[3])),
                ("O", JsonValue::num(f.weights[4])),
            ])
        })
        .collect();
    JsonValue::obj(vec![
        ("duration", JsonValue::num(res.duration)),
        ("fps", JsonValue::num(res.fps)),
        ("frameCount", JsonValue::int(res.frames.len() as i64)),
        ("frames", JsonValue::Array(arr)),
    ])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn synth_vowel(sr: u32, secs: f32, f1: f32, f2: f32, amp: f32) -> Vec<f32> {
        let n = (sr as f32 * secs) as usize;
        (0..n)
            .map(|i| {
                let t = i as f32 / sr as f32;
                let s1 = (TAU * f1 * t).sin();
                let s2 = (TAU * f2 * t).sin();
                amp * (0.55 * s1 + 0.45 * s2)
            })
            .collect()
    }

    #[test]
    fn wav_decoder_supports_8bit_16bit_32bit_float_and_rejects_corrupt() {
        let sr = 16_000u32;
        let samples = synth_vowel(sr, 0.1, 750.0, 1250.0, 0.5);

        // 16-bit PCM round-trip
        let wav16 = encode_wav_pcm16(sr, &samples);
        let dec16 = decode_wav(&wav16).expect("decode 16-bit");
        assert_eq!(dec16.sample_rate, sr);
        assert_eq!(dec16.samples.len(), samples.len());
        assert!((dec16.samples[50] - samples[50]).abs() < 1e-3);

        // 8-bit unsigned stereo WAV
        let mut wav8 = Vec::new();
        let data_len = (samples.len() * 2) as u32;
        wav8.extend_from_slice(b"RIFF");
        wav8.extend_from_slice(&(36 + data_len).to_le_bytes());
        wav8.extend_from_slice(b"WAVEfmt ");
        wav8.extend_from_slice(&16u32.to_le_bytes());
        wav8.extend_from_slice(&1u16.to_le_bytes()); // PCM
        wav8.extend_from_slice(&2u16.to_le_bytes()); // stereo
        wav8.extend_from_slice(&sr.to_le_bytes());
        wav8.extend_from_slice(&(sr * 2).to_le_bytes());
        wav8.extend_from_slice(&2u16.to_le_bytes());
        wav8.extend_from_slice(&8u16.to_le_bytes());
        wav8.extend_from_slice(b"data");
        wav8.extend_from_slice(&data_len.to_le_bytes());
        for &s in &samples {
            let b = ((s * 127.0) + 128.0).clamp(0.0, 255.0) as u8;
            wav8.push(b);
            wav8.push(b);
        }
        let dec8 = decode_wav(&wav8).expect("decode 8-bit stereo");
        assert_eq!(dec8.channels, 2);
        assert_eq!(dec8.samples.len(), samples.len());

        // 32-bit IEEE float mono WAV
        let mut wav32 = Vec::new();
        let data32 = (samples.len() * 4) as u32;
        wav32.extend_from_slice(b"RIFF");
        wav32.extend_from_slice(&(36 + data32).to_le_bytes());
        wav32.extend_from_slice(b"WAVEfmt ");
        wav32.extend_from_slice(&16u32.to_le_bytes());
        wav32.extend_from_slice(&3u16.to_le_bytes()); // IEEE float
        wav32.extend_from_slice(&1u16.to_le_bytes());
        wav32.extend_from_slice(&sr.to_le_bytes());
        wav32.extend_from_slice(&(sr * 4).to_le_bytes());
        wav32.extend_from_slice(&4u16.to_le_bytes());
        wav32.extend_from_slice(&32u16.to_le_bytes());
        wav32.extend_from_slice(b"data");
        wav32.extend_from_slice(&data32.to_le_bytes());
        for &s in &samples {
            wav32.extend_from_slice(&s.to_le_bytes());
        }
        let dec32 = decode_wav(&wav32).expect("decode 32-bit float");
        assert!((dec32.samples[50] - samples[50]).abs() < 1e-5);

        // Corrupt/truncated inputs return Err without panicking
        assert!(decode_wav(b"").is_err());
        assert!(decode_wav(b"RIFF\xff\xff\xff\xffWAVEfmt ").is_err());
        assert!(decode_wav(&wav16[..20]).is_err());
    }

    #[test]
    fn lipsync_detects_silence_and_aiueo_formant_vowels_smoothly() {
        let sr = 16_000u32;
        // Sequence: Silence (0.2s) -> A -> I -> U -> E -> O -> Silence (0.2s), each 0.25s
        let mut pcm = Vec::new();
        pcm.extend(vec![0.0f32; (sr as f32 * 0.20) as usize]);
        pcm.extend(synth_vowel(sr, 0.25, 750.0, 1250.0, 0.55)); // A
        pcm.extend(synth_vowel(sr, 0.25, 300.0, 2350.0, 0.55)); // I
        pcm.extend(synth_vowel(sr, 0.25, 300.0, 950.0, 0.55));  // U
        pcm.extend(synth_vowel(sr, 0.25, 500.0, 1950.0, 0.55)); // E
        pcm.extend(synth_vowel(sr, 0.25, 500.0, 950.0, 0.55));  // O
        pcm.extend(vec![0.0f32; (sr as f32 * 0.20) as usize]);

        let wav = encode_wav_pcm16(sr, &pcm);
        let cfg = LipSyncConfig {
            fps: 60.0,
            jaw_bone_index: Some(0),
            ..Default::default()
        };
        let res = generate_lipsync_clip(&wav, &cfg).expect("lipsync");

        let viseme_at = |t_sec: f32| -> Viseme {
            let idx = ((t_sec * res.fps).round() as usize).min(res.frames.len() - 1);
            res.frames[idx].viseme
        };

        assert_eq!(viseme_at(0.08), Viseme::Silence);
        assert_eq!(viseme_at(0.32), Viseme::A);
        assert_eq!(viseme_at(0.57), Viseme::I);
        assert_eq!(viseme_at(0.82), Viseme::U);
        assert_eq!(viseme_at(1.07), Viseme::E);
        assert_eq!(viseme_at(1.32), Viseme::O);
        assert_eq!(viseme_at(1.58), Viseme::Silence);

        // Verify generated AnimationClip has all 5 vowel blendshape tracks + jaw rotation
        assert_eq!(res.clip.blendshapes.len(), 5);
        assert_eq!(res.clip.bone_rotate.len(), 1);
        let dsl = lipsync_to_tendo_dsl(&res, "speech", "mouth", Some("jaw"));
        assert!(dsl.contains("mouth.blendshape:mouth_a"));
        assert!(dsl.contains("jaw.rotate"));
    }
}
