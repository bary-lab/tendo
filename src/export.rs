//! Production animation exporters:
//! - Transparent Sprite Sheet PNG + frame metadata JSON
//! - 60fps PNG image sequence
//! - Native Animated PNG (APNG)
//! - Pure-Rust transparent animated GIF89a (median-cut 255-color quantizer + LZW)
//! - MP4 / WebM video via system `ffmpeg` (auto-detected)

use std::fs;
#[cfg(feature = "mp4")]
use std::io::Write;
use std::path::Path;
#[cfg(feature = "mp4")]
use std::process::{Command, Stdio};

#[cfg(feature = "apng")]
use crate::image::encode_apng;
use crate::image::RgbaImage;
use crate::json::JsonValue;

/// Export rendered frames as a tight transparent Sprite Sheet PNG + JSON frame manifest.
pub fn export_sprite_sheet(
    frames: &[RgbaImage],
    cols: usize,
    fps: f32,
    out_png: impl AsRef<Path>,
    out_json: impl AsRef<Path>,
) -> Result<(u32, u32), String> {
    if frames.is_empty() {
        return Err("export_sprite_sheet requires >= 1 frame".into());
    }
    let cols = cols.max(1).min(frames.len());
    let rows = frames.len().div_ceil(cols);
    let fw = frames[0].width;
    let fh = frames[0].height;
    let sw = cols as u32 * fw;
    let sh = rows as u32 * fh;
    let mut sheet = RgbaImage::new(sw, sh);

    let mut meta_frames = Vec::with_capacity(frames.len());
    for (idx, frame) in frames.iter().enumerate() {
        let c = (idx % cols) as u32;
        let r = (idx / cols) as u32;
        let ox = c * fw;
        let oy = r * fh;
        for y in 0..fh {
            let src_row = (y as usize) * (fw as usize) * 4;
            let dst_row = (((oy + y) as usize) * (sw as usize) + (ox as usize)) * 4;
            sheet.data[dst_row..dst_row + (fw as usize) * 4]
                .copy_from_slice(&frame.data[src_row..src_row + (fw as usize) * 4]);
        }
        meta_frames.push(JsonValue::obj(vec![
            ("index", JsonValue::int(idx as i64)),
            ("x", JsonValue::int(ox as i64)),
            ("y", JsonValue::int(oy as i64)),
            ("w", JsonValue::int(fw as i64)),
            ("h", JsonValue::int(fh as i64)),
            ("durationMs", JsonValue::num(1000.0 / fps.max(1.0))),
        ]));
    }

    sheet.save_png(&out_png)?;
    let meta = JsonValue::obj(vec![
        (
            "image",
            JsonValue::String(
                out_png
                    .as_ref()
                    .file_name()
                    .and_then(|s| s.to_str())
                    .unwrap_or("spritesheet.png")
                    .into(),
            ),
        ),
        ("sheetWidth", JsonValue::int(sw as i64)),
        ("sheetHeight", JsonValue::int(sh as i64)),
        ("frameWidth", JsonValue::int(fw as i64)),
        ("frameHeight", JsonValue::int(fh as i64)),
        ("fps", JsonValue::num(fps)),
        ("frames", JsonValue::Array(meta_frames)),
    ]);
    fs::write(out_json.as_ref(), meta.to_json_string(true))
        .map_err(|e| format!("write spritesheet json: {e}"))?;
    Ok((sw, sh))
}

/// Export a numbered PNG sequence (`frame_0000.png`, `frame_0001.png`, ...).
pub fn export_png_sequence(frames: &[RgbaImage], out_dir: impl AsRef<Path>) -> Result<(), String> {
    let dir = out_dir.as_ref();
    fs::create_dir_all(dir).map_err(|e| format!("create seq dir: {e}"))?;
    for (i, frame) in frames.iter().enumerate() {
        frame.save_png(dir.join(format!("frame_{i:04}.png")))?;
    }
    Ok(())
}

/// Export an animated APNG file.
#[cfg(feature = "apng")]
pub fn export_apng_file(
    frames: &[RgbaImage],
    fps: u16,
    out_path: impl AsRef<Path>,
) -> Result<usize, String> {
    let bytes = encode_apng(frames, fps, 0)?;
    if let Some(parent) = out_path.as_ref().parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent).map_err(|e| format!("create apng dir: {e}"))?;
    }
    fs::write(out_path.as_ref(), &bytes).map_err(|e| format!("write apng: {e}"))?;
    Ok(bytes.len())
}

// ============================================================================
// Pure-Rust Transparent Animated GIF89a Encoder (Median-Cut Palette + LZW)
// ============================================================================

/// Encode frames as a looping transparent **GIF89a** using a global 255-color median-cut palette
/// (index 255 reserved for transparency) and standard variable-width GIF LZW compression.
#[cfg(feature = "gif")]
pub fn encode_gif(frames: &[RgbaImage], fps: u16) -> Result<Vec<u8>, String> {
    if frames.is_empty() {
        return Err("encode_gif requires >= 1 frame".into());
    }
    let w = frames[0].width;
    let h = frames[0].height;
    if w > u16::MAX as u32 || h > u16::MAX as u32 {
        return Err("GIF dimensions exceed 65535".into());
    }

    // Build shared 255-color palette by sampling opaque pixels across all frames
    let palette = build_median_cut_palette(frames, 255);
    let transparent_idx: u8 = 255;

    let mut out = Vec::with_capacity(frames.len() * (w as usize * h as usize / 3) + 1024);

    // Header + Logical Screen Descriptor
    out.extend_from_slice(b"GIF89a");
    out.extend_from_slice(&(w as u16).to_le_bytes());
    out.extend_from_slice(&(h as u16).to_le_bytes());
    // Global Color Table Flag (1) | Color Res (7<<4) | Sort (0) | Size of GCT (7 => 256 entries)
    out.push(0xF7);
    out.push(transparent_idx); // background color index
    out.push(0); // pixel aspect ratio

    // Global Color Table (256 * 3 bytes)
    for i in 0..256 {
        let rgb = palette.get(i).copied().unwrap_or([0, 0, 0]);
        out.extend_from_slice(&rgb);
    }

    // NETSCAPE2.0 Infinite Loop Application Extension
    out.extend_from_slice(&[
        0x21, 0xFF, 0x0B, b'N', b'E', b'T', b'S', b'C', b'A', b'P', b'E', b'2', b'.', b'0', 0x03,
        0x01, 0x00, 0x00, 0x00,
    ]);

    // GIF delay is in centiseconds (1/100 s), minimum 2 cs for browser compatibility
    let delay_cs = ((100.0 / fps.max(1) as f32).round() as u16).max(2);

    // Precompute fast RGB555 -> palette LUT for O(1) quantization
    let mut lut = vec![0u8; 32 * 32 * 32];
    for r5 in 0..32u8 {
        let r = (r5 << 3) | (r5 >> 2);
        for g5 in 0..32u8 {
            let g = (g5 << 3) | (g5 >> 2);
            for b5 in 0..32u8 {
                let b = (b5 << 3) | (b5 >> 2);
                let mut best_i = 0u8;
                let mut best_d = u32::MAX;
                for (pi, &[pr, pg, pb]) in palette.iter().enumerate() {
                    let dr = r as i32 - pr as i32;
                    let dg = g as i32 - pg as i32;
                    let db = b as i32 - pb as i32;
                    let d = (dr * dr + dg * dg + db * db) as u32;
                    if d < best_d {
                        best_d = d;
                        best_i = pi as u8;
                    }
                }
                lut[((r5 as usize) << 10) | ((g5 as usize) << 5) | (b5 as usize)] = best_i;
            }
        }
    }

    let mut indices = vec![0u8; (w as usize) * (h as usize)];
    for frame in frames {
        // Graphic Control Extension (dispose = restore to background, transparent = true)
        out.extend_from_slice(&[0x21, 0xF9, 0x04, 0x09]);
        out.extend_from_slice(&delay_cs.to_le_bytes());
        out.push(transparent_idx);
        out.push(0x00);

        // Image Descriptor
        out.push(0x2C);
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&(w as u16).to_le_bytes());
        out.extend_from_slice(&(h as u16).to_le_bytes());
        out.push(0x00); // no local color table

        // Quantize frame pixels
        for (i, px) in frame.data.chunks_exact(4).enumerate() {
            if px[3] < 64 {
                indices[i] = transparent_idx;
            } else {
                let key = (((px[0] >> 3) as usize) << 10)
                    | (((px[1] >> 3) as usize) << 5)
                    | ((px[2] >> 3) as usize);
                indices[i] = lut[key];
            }
        }

        // LZW Image Data (minimum code size = 8)
        out.push(8);
        let lzw = gif_lzw_compress(&indices, 8);
        for chunk in lzw.chunks(255) {
            out.push(chunk.len() as u8);
            out.extend_from_slice(chunk);
        }
        out.push(0x00); // block terminator
    }

    out.push(0x3B); // GIF trailer
    Ok(out)
}

#[cfg(feature = "gif")]
pub fn export_gif_file(
    frames: &[RgbaImage],
    fps: u16,
    out_path: impl AsRef<Path>,
) -> Result<usize, String> {
    let bytes = encode_gif(frames, fps)?;
    if let Some(parent) = out_path.as_ref().parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent).map_err(|e| format!("create gif dir: {e}"))?;
    }
    fs::write(out_path.as_ref(), &bytes).map_err(|e| format!("write gif: {e}"))?;
    Ok(bytes.len())
}

#[cfg(feature = "gif")]
fn build_median_cut_palette(frames: &[RgbaImage], max_colors: usize) -> Vec<[u8; 3]> {
    let mut samples: Vec<[u8; 3]> = Vec::new();
    let total_px: usize = frames.iter().map(|f| (f.width * f.height) as usize).sum();
    let stride = (total_px / 32_000).max(1);

    let mut counter = 0usize;
    for f in frames {
        for px in f.data.chunks_exact(4) {
            counter += 1;
            if counter.is_multiple_of(stride) && px[3] >= 64 {
                samples.push([px[0], px[1], px[2]]);
            }
        }
    }
    if samples.is_empty() {
        return vec![[0, 0, 0]];
    }

    let mut buckets = vec![samples];
    while buckets.len() < max_colors {
        // Split bucket with largest channel range
        let mut best_idx = None;
        let mut best_range = 0u8;
        let mut best_ch = 0usize;

        for (i, b) in buckets.iter().enumerate() {
            if b.len() < 2 {
                continue;
            }
            let (mut min_c, mut max_c) = ([255u8; 3], [0u8; 3]);
            for &rgb in b {
                for ch in 0..3 {
                    min_c[ch] = min_c[ch].min(rgb[ch]);
                    max_c[ch] = max_c[ch].max(rgb[ch]);
                }
            }
            for ch in 0..3 {
                let r = max_c[ch] - min_c[ch];
                if r > best_range {
                    best_range = r;
                    best_idx = Some(i);
                    best_ch = ch;
                }
            }
        }

        let Some(idx) = best_idx else { break };
        if best_range == 0 {
            break;
        }
        let mut bucket = buckets.swap_remove(idx);
        bucket.sort_unstable_by_key(|rgb| rgb[best_ch]);
        let mid = bucket.len() / 2;
        let right = bucket.split_off(mid);
        buckets.push(bucket);
        buckets.push(right);
    }

    buckets
        .into_iter()
        .map(|b| {
            let (mut sr, mut sg, mut sb) = (0u64, 0u64, 0u64);
            let n = b.len().max(1) as u64;
            for rgb in b {
                sr += rgb[0] as u64;
                sg += rgb[1] as u64;
                sb += rgb[2] as u64;
            }
            [(sr / n) as u8, (sg / n) as u8, (sb / n) as u8]
        })
        .collect()
}

/// Standard GIF LZW compressor (variable code size up to 12 bits, LSB-first packing).
#[cfg(feature = "gif")]
fn gif_lzw_compress(indices: &[u8], min_code_size: u8) -> Vec<u8> {
    let clear_code: u16 = 1 << min_code_size;
    let eoi_code: u16 = clear_code + 1;

    let mut out = Vec::with_capacity(indices.len() / 2 + 16);
    let mut bit_buf: u32 = 0;
    let mut bit_cnt: u8 = 0;

    let mut emit = |code: u16, code_size: u8, buf: &mut Vec<u8>| {
        bit_buf |= (code as u32) << bit_cnt;
        bit_cnt += code_size;
        while bit_cnt >= 8 {
            buf.push((bit_buf & 0xFF) as u8);
            bit_buf >>= 8;
            bit_cnt -= 8;
        }
    };

    // Fast flat hash table `(prefix << 8) | suffix -> code`
    const HASH_SIZE: usize = 8192;
    let mut ht_keys = vec![u32::MAX; HASH_SIZE];
    let mut ht_vals = vec![0u16; HASH_SIZE];

    let mut code_size = min_code_size + 1;
    let mut next_code = eoi_code + 1;

    emit(clear_code, code_size, &mut out);
    if indices.is_empty() {
        emit(eoi_code, code_size, &mut out);
        if bit_cnt > 0 {
            out.push((bit_buf & 0xFF) as u8);
        }
        return out;
    }

    let mut prefix = indices[0] as u16;
    for &sym in &indices[1..] {
        let key = ((prefix as u32) << 8) | (sym as u32);
        let mut slot = ((key.wrapping_mul(2_654_435_761)) as usize) & (HASH_SIZE - 1);
        let mut hit = None;
        while ht_keys[slot] != u32::MAX {
            if ht_keys[slot] == key {
                hit = Some(ht_vals[slot]);
                break;
            }
            slot = (slot + 1) & (HASH_SIZE - 1);
        }

        if let Some(c) = hit {
            prefix = c;
        } else {
            emit(prefix, code_size, &mut out);
            if next_code < 4096 {
                ht_keys[slot] = key;
                ht_vals[slot] = next_code;
                next_code += 1;
                if next_code > (1 << code_size) && code_size < 12 {
                    code_size += 1;
                }
            } else {
                emit(clear_code, code_size, &mut out);
                ht_keys.fill(u32::MAX);
                code_size = min_code_size + 1;
                next_code = eoi_code + 1;
            }
            prefix = sym as u16;
        }
    }

    emit(prefix, code_size, &mut out);
    emit(eoi_code, code_size, &mut out);
    if bit_cnt > 0 {
        out.push((bit_buf & 0xFF) as u8);
    }
    out
}

/// Export frames to MP4 (H.264) or WebM (VP9 alpha) by piping raw RGBA directly to system `ffmpeg`.
#[cfg(feature = "mp4")]
pub fn export_video_ffmpeg(
    frames: &[RgbaImage],
    fps: u16,
    out_path: impl AsRef<Path>,
) -> Result<(), String> {
    if frames.is_empty() {
        return Err("export_video_ffmpeg requires >= 1 frame".into());
    }
    let w = frames[0].width;
    let h = frames[0].height;
    let path = out_path.as_ref();
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent).map_err(|e| format!("create video dir: {e}"))?;
    }

    let is_webm = path
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("webm"));

    let mut cmd = Command::new("ffmpeg");
    cmd.args([
        "-y",
        "-f",
        "rawvideo",
        "-pix_fmt",
        "rgba",
        "-s",
        &format!("{w}x{h}"),
        "-r",
        &fps.max(1).to_string(),
        "-i",
        "-",
    ]);
    if is_webm {
        cmd.args([
            "-c:v",
            "libvpx-vp9",
            "-pix_fmt",
            "yuva420p",
            "-crf",
            "22",
            "-b:v",
            "0",
        ]);
    } else {
        cmd.args([
            "-c:v",
            "libx264",
            "-pix_fmt",
            "yuv420p",
            "-crf",
            "18",
            "-preset",
            "fast",
            "-movflags",
            "+faststart",
        ]);
    }
    cmd.arg(path)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped());

    let mut child = cmd
        .spawn()
        .map_err(|e| format!("ffmpeg unavailable or failed to spawn: {e}"))?;
    {
        let stdin = child.stdin.as_mut().ok_or("failed to open ffmpeg stdin")?;
        for f in frames {
            stdin
                .write_all(&f.data)
                .map_err(|e| format!("pipe frame to ffmpeg: {e}"))?;
        }
    }
    let output = child
        .wait_with_output()
        .map_err(|e| format!("ffmpeg wait failed: {e}"))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(format!("ffmpeg exited with error: {stderr}"));
    }
    Ok(())
}

#[cfg(all(test, feature = "gif"))]
mod tests {
    use super::*;

    #[test]
    fn gif_lzw_and_transparent_frames_encode_valid_gif89a() {
        let mut f0 = RgbaImage::new(32, 32);
        let mut f1 = RgbaImage::new(32, 32);
        for y in 6..26 {
            for x in 6..26 {
                f0.set_pixel(x, y, [255, 80, 40, 255]);
                f1.set_pixel(x, y, [40, 200, 255, 255]);
            }
        }
        let gif = encode_gif(&[f0, f1], 24).expect("encode gif");
        assert!(gif.starts_with(b"GIF89a"));
        assert_eq!(*gif.last().unwrap(), 0x3B);
        assert!(gif.len() > 800);
    }
}
