//! Pure-Rust RGBA8 image buffer, PNG encoder/decoder (all 5 filters + color types),
//! and APNG animated PNG writer backed solely by `miniz_oxide`.

use std::fs;
use std::path::Path;

use miniz_oxide::deflate::compress_to_vec_zlib;
use miniz_oxide::inflate::decompress_to_vec_zlib;

const PNG_SIGNATURE: [u8; 8] = [137, 80, 78, 71, 13, 10, 26, 10];

/// Straight-alpha 8-bit RGBA image stored in row-major top-to-bottom order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RgbaImage {
    pub width: u32,
    pub height: u32,
    /// Length = `width * height * 4`.
    pub data: Vec<u8>,
}

/// A named artwork layer positioned on a shared canvas.
#[derive(Debug, Clone)]
pub struct LayerImage {
    pub name: String,
    /// Offset in canvas pixels from top-left `(0, 0)`.
    pub offset_x: i32,
    pub offset_y: i32,
    pub opacity: f32,
    pub visible: bool,
    pub image: RgbaImage,
}

impl RgbaImage {
    pub fn new(width: u32, height: u32) -> Self {
        Self {
            width,
            height,
            data: vec![0u8; (width as usize) * (height as usize) * 4],
        }
    }

    pub fn from_rgba(width: u32, height: u32, data: Vec<u8>) -> Result<Self, String> {
        let expected = (width as usize) * (height as usize) * 4;
        if data.len() != expected {
            return Err(format!(
                "RgbaImage size mismatch: expected {expected}, got {}",
                data.len()
            ));
        }
        Ok(Self {
            width,
            height,
            data,
        })
    }

    pub fn fill(&mut self, rgba: [u8; 4]) {
        for px in self.data.chunks_exact_mut(4) {
            px.copy_from_slice(&rgba);
        }
    }

    #[inline]
    pub fn get_pixel(&self, x: u32, y: u32) -> [u8; 4] {
        let idx = ((y as usize) * (self.width as usize) + (x as usize)) * 4;
        if let Some(&[r, g, b, a]) = self.data.get(idx..idx + 4) {
            [r, g, b, a]
        } else {
            [0; 4]
        }
    }

    #[inline]
    pub fn set_pixel(&mut self, x: u32, y: u32, rgba: [u8; 4]) {
        if x < self.width && y < self.height {
            let idx = ((y as usize) * (self.width as usize) + (x as usize)) * 4;
            if let Some([r, g, b, a]) = self.data.get_mut(idx..idx + 4) {
                *r = rgba[0];
                *g = rgba[1];
                *b = rgba[2];
                *a = rgba[3];
            }
        }
    }

    /// Bilinear texture lookup in normalized UVs `(u, v) in [0, 1]`, top-left origin.
    /// Returns premultiplied-ready float RGBA `[0, 1]` (straight channels).
    #[inline]
    pub fn sample_bilinear(&self, u: f32, v: f32) -> [f32; 4] {
        if self.width == 0 || self.height == 0 {
            return [0.0; 4];
        }
        let fx = (u * self.width as f32 - 0.5).clamp(0.0, (self.width - 1) as f32);
        let fy = (v * self.height as f32 - 0.5).clamp(0.0, (self.height - 1) as f32);
        let x0 = fx.floor() as u32;
        let y0 = fy.floor() as u32;
        let x1 = (x0 + 1).min(self.width - 1);
        let y1 = (y0 + 1).min(self.height - 1);
        let tx = fx - x0 as f32;
        let ty = fy - y0 as f32;

        // Interpolate in premultiplied space to eliminate dark fringes around transparent borders!
        let p00 = premul_f32(self.get_pixel(x0, y0));
        let p10 = premul_f32(self.get_pixel(x1, y0));
        let p01 = premul_f32(self.get_pixel(x0, y1));
        let p11 = premul_f32(self.get_pixel(x1, y1));

        let w00 = (1.0 - tx) * (1.0 - ty);
        let w10 = tx * (1.0 - ty);
        let w01 = (1.0 - tx) * ty;
        let w11 = tx * ty;

        let pr = p00[0] * w00 + p10[0] * w10 + p01[0] * w01 + p11[0] * w11;
        let pg = p00[1] * w00 + p10[1] * w10 + p01[1] * w01 + p11[1] * w11;
        let pb = p00[2] * w00 + p10[2] * w10 + p01[2] * w01 + p11[2] * w11;
        let pa = p00[3] * w00 + p10[3] * w10 + p01[3] * w01 + p11[3] * w11;
        [pr, pg, pb, pa]
    }

    /// Crop transparent margins (pixels with `alpha <= threshold`), returning
    /// `(trimmed_image, crop_x, crop_y)`.
    pub fn trim_transparent(&self, alpha_threshold: u8) -> (RgbaImage, u32, u32) {
        let mut min_x = self.width;
        let mut min_y = self.height;
        let mut max_x = 0u32;
        let mut max_y = 0u32;
        let mut any = false;

        for y in 0..self.height {
            for x in 0..self.width {
                let a = self.get_pixel(x, y)[3];
                if a > alpha_threshold {
                    any = true;
                    min_x = min_x.min(x);
                    min_y = min_y.min(y);
                    max_x = max_x.max(x);
                    max_y = max_y.max(y);
                }
            }
        }
        if !any {
            return (RgbaImage::new(1, 1), 0, 0);
        }
        let w = max_x - min_x + 1;
        let h = max_y - min_y + 1;
        let mut out = RgbaImage::new(w, h);
        for y in 0..h {
            let src_row = (((min_y + y) as usize) * (self.width as usize) + (min_x as usize)) * 4;
            let dst_row = (y as usize) * (w as usize) * 4;
            out.data[dst_row..dst_row + (w as usize) * 4]
                .copy_from_slice(&self.data[src_row..src_row + (w as usize) * 4]);
        }
        (out, min_x, min_y)
    }

    /// Blit another image onto `self` at `(dst_x, dst_y)` using Porter-Duff src-over.
    pub fn blit_over(&mut self, src: &RgbaImage, dst_x: i32, dst_y: i32) {
        for sy in 0..src.height as i32 {
            let dy = dst_y + sy;
            if dy < 0 || dy >= self.height as i32 {
                continue;
            }
            for sx in 0..src.width as i32 {
                let dx = dst_x + sx;
                if dx < 0 || dx >= self.width as i32 {
                    continue;
                }
                let sp = src.get_pixel(sx as u32, sy as u32);
                if sp[3] == 0 {
                    continue;
                }
                if sp[3] == 255 {
                    self.set_pixel(dx as u32, dy as u32, sp);
                    continue;
                }
                let dp = self.get_pixel(dx as u32, dy as u32);
                let sa = sp[3] as f32 / 255.0;
                let da = dp[3] as f32 / 255.0;
                let out_a = sa + da * (1.0 - sa);
                if out_a <= 1e-6 {
                    continue;
                }
                let blend = |sc: u8, dc: u8| -> u8 {
                    let v = ((sc as f32 / 255.0) * sa + (dc as f32 / 255.0) * da * (1.0 - sa))
                        / out_a;
                    (v.clamp(0.0, 1.0) * 255.0 + 0.5) as u8
                };
                self.set_pixel(
                    dx as u32,
                    dy as u32,
                    [
                        blend(sp[0], dp[0]),
                        blend(sp[1], dp[1]),
                        blend(sp[2], dp[2]),
                        (out_a.clamp(0.0, 1.0) * 255.0 + 0.5) as u8,
                    ],
                );
            }
        }
    }

    /// Downsample image by integer factor `factor` (e.g. 2 for 2x2 SSAA) in premultiplied space.
    pub fn downsample_box(&self, factor: u32) -> RgbaImage {
        if factor <= 1 {
            return self.clone();
        }
        let w = (self.width / factor).max(1);
        let h = (self.height / factor).max(1);
        let mut out = RgbaImage::new(w, h);
        let inv_n = 1.0 / ((factor * factor) as f32);

        for y in 0..h {
            for x in 0..w {
                let mut pr = 0.0f32;
                let mut pg = 0.0f32;
                let mut pb = 0.0f32;
                let mut pa = 0.0f32;
                for fy in 0..factor {
                    for fx in 0..factor {
                        let p = premul_f32(self.get_pixel(x * factor + fx, y * factor + fy));
                        pr += p[0];
                        pg += p[1];
                        pb += p[2];
                        pa += p[3];
                    }
                }
                pr *= inv_n;
                pg *= inv_n;
                pb *= inv_n;
                pa *= inv_n;
                if pa > 1e-6 {
                    let inv_a = 1.0 / pa;
                    out.set_pixel(
                        x,
                        y,
                        [
                            ((pr * inv_a).clamp(0.0, 1.0) * 255.0 + 0.5) as u8,
                            ((pg * inv_a).clamp(0.0, 1.0) * 255.0 + 0.5) as u8,
                            ((pb * inv_a).clamp(0.0, 1.0) * 255.0 + 0.5) as u8,
                            (pa.clamp(0.0, 1.0) * 255.0 + 0.5) as u8,
                        ],
                    );
                }
            }
        }
        out
    }

    pub fn encode_png(&self) -> Vec<u8> {
        encode_png_rgba(self.width, self.height, &self.data, 6)
    }

    pub fn save_png(&self, path: impl AsRef<Path>) -> Result<(), String> {
        self.save_png_path(path.as_ref())
    }

    fn save_png_path(&self, path: &Path) -> Result<(), String> {
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            fs::create_dir_all(parent).map_err(|e| format!("create_dir_all failed: {e}"))?;
        }
        fs::write(path, self.encode_png()).map_err(|e| format!("write png failed: {e}"))
    }

    pub fn decode_png(bytes: &[u8]) -> Result<Self, String> {
        decode_png_rgba(bytes)
    }

    pub fn load_png(path: impl AsRef<Path>) -> Result<Self, String> {
        Self::load_png_path(path.as_ref())
    }

    fn load_png_path(path: &Path) -> Result<Self, String> {
        let bytes = fs::read(path).map_err(|e| format!("read png failed: {e}"))?;
        Self::decode_png(&bytes)
    }

    /// Dilate RGB color from opaque/semi-transparent pixels outward into fully transparent
    /// (`alpha == 0`) neighbors by `radius` pixels while keeping `alpha == 0` strictly intact
    /// and never modifying pixels with `alpha > 0`. Eliminates dark-halo fringing under GPU
    /// bilinear texture filtering.
    pub fn bleed_alpha_edges(&mut self, radius: usize) {
        let w = self.width as usize;
        let h = self.height as usize;
        if radius == 0 || w == 0 || h == 0 || self.data.len() < w * h * 4 {
            return;
        }
        let n = w * h;
        let mut filled = vec![false; n];
        for (i, px) in self.data.chunks_exact(4).take(n).enumerate() {
            if px[3] > 0
                && let Some(slot) = filled.get_mut(i)
            {
                *slot = true;
            }
        }
        let mut updates: Vec<(usize, [u8; 3])> = Vec::new();
        for _ in 0..radius {
            updates.clear();
            for y in 0..h {
                let y0 = y.saturating_sub(1);
                let y1 = (y + 1).min(h - 1);
                for x in 0..w {
                    let idx = y * w + x;
                    if filled.get(idx).copied().unwrap_or(true) {
                        continue;
                    }
                    let x0 = x.saturating_sub(1);
                    let x1 = (x + 1).min(w - 1);
                    let mut sr = 0u32;
                    let mut sg = 0u32;
                    let mut sb = 0u32;
                    let mut cnt = 0u32;
                    for ny in y0..=y1 {
                        for nx in x0..=x1 {
                            let ni = ny * w + nx;
                            if filled.get(ni).copied().unwrap_or(false)
                                && let Some(px) = self.data.get(ni * 4..ni * 4 + 4)
                            {
                                sr += px[0] as u32;
                                sg += px[1] as u32;
                                sb += px[2] as u32;
                                cnt += 1;
                            }
                        }
                    }
                    if cnt > 0 {
                        let half = cnt / 2;
                        updates.push((
                            idx,
                            [
                                ((sr + half) / cnt) as u8,
                                ((sg + half) / cnt) as u8,
                                ((sb + half) / cnt) as u8,
                            ],
                        ));
                    }
                }
            }
            if updates.is_empty() {
                break;
            }
            for &(idx, rgb) in &updates {
                if let Some(dst) = self.data.get_mut(idx * 4..idx * 4 + 4) {
                    dst[0] = rgb[0];
                    dst[1] = rgb[1];
                    dst[2] = rgb[2];
                    dst[3] = 0;
                }
                if let Some(slot) = filled.get_mut(idx) {
                    *slot = true;
                }
            }
        }
    }

    /// Convert straight-alpha RGBA8 pixels in place to GPU premultiplied-alpha (PMA):
    /// `rgb' = round(rgb * a / 255)` for every pixel.
    pub fn premultiply_alpha(&mut self) {
        for px in self.data.chunks_exact_mut(4) {
            let a = px[3] as u16;
            px[0] = ((px[0] as u16 * a + 127) / 255) as u8;
            px[1] = ((px[1] as u16 * a + 127) / 255) as u8;
            px[2] = ((px[2] as u16 * a + 127) / 255) as u8;
        }
    }

    /// Resize image in premultiplied-alpha space (area box filter when downscaling, bilinear when upscaling).
    pub fn resize_premul(&self, new_w: u32, new_h: u32) -> Self {
        let nw = new_w.max(1);
        let nh = new_h.max(1);
        if nw == self.width && nh == self.height {
            return self.clone();
        }
        let mut out = Self::new(nw, nh);
        let sw = self.width.max(1) as f32;
        let sh = self.height.max(1) as f32;
        let scale_x = sw / nw as f32;
        let scale_y = sh / nh as f32;

        if scale_x >= 1.0 && scale_y >= 1.0 {
            // Exact area-weighted box filter in premultiplied alpha space for crisp LOD downsampling
            for dy in 0..nh {
                let y0 = dy as f32 * scale_y;
                let y1 = (y0 + scale_y).min(sh);
                let iy0 = (y0.floor() as u32).min(self.height.saturating_sub(1));
                let iy1 = (y1.ceil() as u32).min(self.height);
                for dx in 0..nw {
                    let x0 = dx as f32 * scale_x;
                    let x1 = (x0 + scale_x).min(sw);
                    let ix0 = (x0.floor() as u32).min(self.width.saturating_sub(1));
                    let ix1 = (x1.ceil() as u32).min(self.width);
                    let mut acc = [0.0f32; 4];
                    let mut wsum = 0.0f32;
                    for sy in iy0..iy1 {
                        let wy = ((sy as f32 + 1.0).min(y1) - (sy as f32).max(y0)).max(0.0);
                        for sx in ix0..ix1 {
                            let wx = ((sx as f32 + 1.0).min(x1) - (sx as f32).max(x0)).max(0.0);
                            let w = wx * wy;
                            if w > 0.0 {
                                let p = premul_f32(self.get_pixel(sx, sy));
                                acc[0] += p[0] * w;
                                acc[1] += p[1] * w;
                                acc[2] += p[2] * w;
                                acc[3] += p[3] * w;
                                wsum += w;
                            }
                        }
                    }
                    if wsum > 1e-6 {
                        let inv = 1.0 / wsum;
                        let a = (acc[3] * inv).clamp(0.0, 1.0);
                        let (r, g, b) = if a > 1e-5 {
                            (
                                (acc[0] * inv / a).clamp(0.0, 1.0),
                                (acc[1] * inv / a).clamp(0.0, 1.0),
                                (acc[2] * inv / a).clamp(0.0, 1.0),
                            )
                        } else {
                            (0.0, 0.0, 0.0)
                        };
                        out.set_pixel(
                            dx,
                            dy,
                            [
                                (r * 255.0).round() as u8,
                                (g * 255.0).round() as u8,
                                (b * 255.0).round() as u8,
                                (a * 255.0).round() as u8,
                            ],
                        );
                    }
                }
            }
        } else {
            for dy in 0..nh {
                let v = (dy as f32 + 0.5) / nh as f32;
                for dx in 0..nw {
                    let u = (dx as f32 + 0.5) / nw as f32;
                    let p = self.sample_bilinear(u, v);
                    let a = p[3].clamp(0.0, 1.0);
                    let (r, g, b) = if a > 1e-5 {
                        (
                            (p[0] / a).clamp(0.0, 1.0),
                            (p[1] / a).clamp(0.0, 1.0),
                            (p[2] / a).clamp(0.0, 1.0),
                        )
                    } else {
                        (0.0, 0.0, 0.0)
                    };
                    out.set_pixel(
                        dx,
                        dy,
                        [
                            (r * 255.0).round() as u8,
                            (g * 255.0).round() as u8,
                            (b * 255.0).round() as u8,
                            (a * 255.0).round() as u8,
                        ],
                    );
                }
            }
        }
        out
    }
}

#[inline]
fn premul_f32(rgba: [u8; 4]) -> [f32; 4] {
    let a = rgba[3] as f32 / 255.0;
    [
        (rgba[0] as f32 / 255.0) * a,
        (rgba[1] as f32 / 255.0) * a,
        (rgba[2] as f32 / 255.0) * a,
        a,
    ]
}

/// Load a folder of transparent PNGs as `Vec<LayerImage>`, sorted lexicographically by stem.
pub fn load_png_folder(dir: impl AsRef<Path>) -> Result<Vec<LayerImage>, String> {
    load_png_folder_path(dir.as_ref())
}

fn load_png_folder_path(dir: &Path) -> Result<Vec<LayerImage>, String> {
    let mut paths: Vec<std::path::PathBuf> = fs::read_dir(dir)
        .map_err(|e| format!("read_dir failed: {e}"))?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| {
            p.extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| e.eq_ignore_ascii_case("png"))
        })
        .collect();
    crate::math::compact_sort(&mut paths);

    let mut layers = Vec::with_capacity(paths.len());
    for p in paths {
        let name = p
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("layer")
            .to_string();
        let img = RgbaImage::load_png(&p)?;
        layers.push(LayerImage {
            name,
            offset_x: 0,
            offset_y: 0,
            opacity: 1.0,
            visible: true,
            image: img,
        });
    }
    Ok(layers)
}

// ============================================================================
// CRC32 + PNG Chunk Helpers
// ============================================================================

fn crc32(data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &b in data {
        crc ^= b as u32;
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
        }
    }
    !crc
}

fn write_chunk(out: &mut Vec<u8>, chunk_type: &[u8; 4], payload: &[u8]) {
    out.extend_from_slice(&(payload.len() as u32).to_be_bytes());
    let crc_start = out.len();
    out.extend_from_slice(chunk_type);
    out.extend_from_slice(payload);
    let c = crc32(&out[crc_start..]);
    out.extend_from_slice(&c.to_be_bytes());
}

#[inline]
fn paeth(a: u8, b: u8, c: u8) -> u8 {
    let a = a as i32;
    let b = b as i32;
    let c = c as i32;
    let p = a + b - c;
    let pa = (p - a).abs();
    let pb = (p - b).abs();
    let pc = (p - c).abs();
    if pa <= pb && pa <= pc {
        a as u8
    } else if pb <= pc {
        b as u8
    } else {
        c as u8
    }
}

/// Filter RGBA scanlines with adaptive Paeth/Sub heuristic for compact PNG compression.
fn filter_rgba_scanlines(width: u32, height: u32, rgba: &[u8]) -> Vec<u8> {
    let stride = (width as usize) * 4;
    let mut raw = Vec::with_capacity((stride + 1) * (height as usize));
    let zero_row = vec![0u8; stride];

    for y in 0..height as usize {
        let row = &rgba[y * stride..(y + 1) * stride];
        let prev = if y == 0 {
            &zero_row[..]
        } else {
            &rgba[(y - 1) * stride..y * stride]
        };

        // Pick best filter among None(0), Sub(1), Up(2), Paeth(4) by minimum sum of abs signed diffs
        let mut best_filter = 0u8;
        let mut best_score = usize::MAX;
        let mut best_buf = vec![0u8; stride];
        let mut cand = vec![0u8; stride];

        for &ftype in &[0u8, 1u8, 2u8, 4u8] {
            let mut score = 0usize;
            for i in 0..stride {
                let x = row[i];
                let a = if i >= 4 { row[i - 4] } else { 0 };
                let b = prev[i];
                let c = if i >= 4 { prev[i - 4] } else { 0 };
                let f = match ftype {
                    0 => x,
                    1 => x.wrapping_sub(a),
                    2 => x.wrapping_sub(b),
                    _ => x.wrapping_sub(paeth(a, b, c)),
                };
                cand[i] = f;
                score += (f as i8).unsigned_abs() as usize;
            }
            if score < best_score {
                best_score = score;
                best_filter = ftype;
                best_buf.copy_from_slice(&cand);
            }
        }
        raw.push(best_filter);
        raw.extend_from_slice(&best_buf);
    }
    raw
}

pub fn encode_png_rgba(width: u32, height: u32, rgba: &[u8], level: u8) -> Vec<u8> {
    let mut out = Vec::with_capacity(rgba.len() / 2 + 128);
    out.extend_from_slice(&PNG_SIGNATURE);

    let mut ihdr = [0u8; 13];
    ihdr[0..4].copy_from_slice(&width.to_be_bytes());
    ihdr[4..8].copy_from_slice(&height.to_be_bytes());
    ihdr[8] = 8; // bit depth
    ihdr[9] = 6; // RGBA
    ihdr[10] = 0; // deflate
    ihdr[11] = 0; // adaptive filter
    ihdr[12] = 0; // no interlace
    write_chunk(&mut out, b"IHDR", &ihdr);

    let raw = filter_rgba_scanlines(width, height, rgba);
    let compressed = compress_to_vec_zlib(&raw, level);
    write_chunk(&mut out, b"IDAT", &compressed);
    write_chunk(&mut out, b"IEND", &[]);
    out
}

/// Encode a sequence of equal-sized RGBA frames as a standard looping **APNG** (Animated PNG).
pub fn encode_apng(frames: &[RgbaImage], fps: u16, loops: u32) -> Result<Vec<u8>, String> {
    if frames.is_empty() {
        return Err("encode_apng requires at least one frame".into());
    }
    let width = frames[0].width;
    let height = frames[0].height;
    for (i, f) in frames.iter().enumerate() {
        if f.width != width || f.height != height {
            return Err(format!("APNG frame {i} dimension mismatch"));
        }
    }

    let mut out = Vec::with_capacity(frames.len() * (width as usize * height as usize / 2) + 256);
    out.extend_from_slice(&PNG_SIGNATURE);

    let mut ihdr = [0u8; 13];
    ihdr[0..4].copy_from_slice(&width.to_be_bytes());
    ihdr[4..8].copy_from_slice(&height.to_be_bytes());
    ihdr[8] = 8;
    ihdr[9] = 6;
    write_chunk(&mut out, b"IHDR", &ihdr);

    // acTL: num_frames, num_plays (0 = infinite)
    let mut actl = [0u8; 8];
    actl[0..4].copy_from_slice(&(frames.len() as u32).to_be_bytes());
    actl[4..8].copy_from_slice(&loops.to_be_bytes());
    write_chunk(&mut out, b"acTL", &actl);

    let delay_num: u16 = 1;
    let delay_den: u16 = fps.max(1);
    let mut seq_num = 0u32;

    for (idx, frame) in frames.iter().enumerate() {
        // fcTL (26 bytes)
        let mut fctl = [0u8; 26];
        fctl[0..4].copy_from_slice(&seq_num.to_be_bytes());
        seq_num += 1;
        fctl[4..8].copy_from_slice(&width.to_be_bytes());
        fctl[8..12].copy_from_slice(&height.to_be_bytes());
        // x_offset=0, y_offset=0
        fctl[20..22].copy_from_slice(&delay_num.to_be_bytes());
        fctl[22..24].copy_from_slice(&delay_den.to_be_bytes());
        fctl[24] = 1; // APNG_DISPOSE_OP_BACKGROUND
        fctl[25] = 0; // APNG_BLEND_OP_SOURCE
        write_chunk(&mut out, b"fcTL", &fctl);

        let raw = filter_rgba_scanlines(width, height, &frame.data);
        let compressed = compress_to_vec_zlib(&raw, 6);
        if idx == 0 {
            write_chunk(&mut out, b"IDAT", &compressed);
        } else {
            let mut fdat = Vec::with_capacity(4 + compressed.len());
            fdat.extend_from_slice(&seq_num.to_be_bytes());
            seq_num += 1;
            fdat.extend_from_slice(&compressed);
            write_chunk(&mut out, b"fdAT", &fdat);
        }
    }

    write_chunk(&mut out, b"IEND", &[]);
    Ok(out)
}

/// Decode a standard non-interlaced 8-bit PNG (Gray, RGB, Indexed+tRNS, Gray+A, RGBA).
pub fn decode_png_rgba(bytes: &[u8]) -> Result<RgbaImage, String> {
    if bytes.len() < 8 || bytes[..8] != PNG_SIGNATURE {
        return Err("invalid PNG signature".into());
    }
    let mut pos = 8usize;
    let mut width = 0u32;
    let mut height = 0u32;
    let mut bit_depth = 0u8;
    let mut color_type = 0u8;
    let mut interlace = 0u8;
    let mut idat = Vec::new();
    let mut palette: Vec<[u8; 3]> = Vec::new();
    let mut trns: Vec<u8> = Vec::new();

    while let Some(hdr) = bytes.get(pos..pos + 8) {
        let [l0, l1, l2, l3, t0, t1, t2, t3] = *hdr else {
            break;
        };
        let len = u32::from_be_bytes([l0, l1, l2, l3]) as usize;
        let ctype = [t0, t1, t2, t3];
        let chunk_end = pos
            .checked_add(12)
            .and_then(|v| v.checked_add(len))
            .ok_or("PNG chunk length overflow")?;
        let Some(payload) = bytes.get(pos + 8..pos + 8 + len) else {
            return Err("truncated PNG chunk".into());
        };
        if chunk_end > bytes.len() {
            return Err("truncated PNG chunk".into());
        }
        pos = chunk_end;

        match &ctype {
            b"IHDR" => {
                let [w0, w1, w2, w3, h0, h1, h2, h3, bd, ct, _, _, il] = *payload else {
                    return Err("invalid IHDR length".into());
                };
                width = u32::from_be_bytes([w0, w1, w2, w3]);
                height = u32::from_be_bytes([h0, h1, h2, h3]);
                if width > 16_384 || height > 16_384 {
                    return Err(format!("PNG dimensions {width}x{height} exceed 16384 safety limit"));
                }
                bit_depth = bd;
                color_type = ct;
                interlace = il;
            }
            b"PLTE" => {
                for rgb in payload.chunks_exact(3) {
                    if let [r, g, b] = *rgb {
                        palette.push([r, g, b]);
                    }
                }
            }
            b"tRNS" => {
                trns.extend_from_slice(payload);
            }
            b"IDAT" => {
                idat.extend_from_slice(payload);
            }
            b"IEND" => break,
            _ => {}
        }
    }

    if width == 0 || height == 0 {
        return Err("PNG missing valid IHDR".into());
    }
    if bit_depth != 8 {
        return Err(format!("unsupported PNG bit depth {bit_depth} (only 8-bit supported)"));
    }
    if interlace != 0 {
        return Err("Adam7 interlaced PNG not supported".into());
    }
    let bpp: usize = match color_type {
        0 => 1,
        2 => 3,
        3 => 1,
        4 => 2,
        6 => 4,
        _ => return Err(format!("unsupported PNG color type {color_type}")),
    };

    let inflated = decompress_to_vec_zlib(&idat).map_err(|e| format!("PNG zlib decode: {e:?}"))?;
    let stride = (width as usize) * bpp;
    let expected = (stride + 1) * (height as usize);
    if inflated.len() < expected {
        return Err(format!(
            "PNG inflated size {} < expected {}",
            inflated.len(),
            expected
        ));
    }

    let mut recon = vec![0u8; stride * (height as usize)];
    for (y, scan) in inflated.chunks_exact(stride + 1).take(height as usize).enumerate() {
        let Some((&ftype, src)) = scan.split_first() else {
            continue;
        };
        let row_off = y * stride;
        for (i, &x) in src.iter().enumerate() {
            let a = if i >= bpp {
                recon.get(row_off + i - bpp).copied().unwrap_or(0)
            } else {
                0
            };
            let b = if y > 0 {
                recon.get(row_off - stride + i).copied().unwrap_or(0)
            } else {
                0
            };
            let c = if y > 0 && i >= bpp {
                recon.get(row_off - stride + i - bpp).copied().unwrap_or(0)
            } else {
                0
            };
            let v = match ftype {
                0 => x,
                1 => x.wrapping_add(a),
                2 => x.wrapping_add(b),
                3 => x.wrapping_add((((a as u16) + (b as u16)) / 2) as u8),
                4 => x.wrapping_add(paeth(a, b, c)),
                _ => return Err(format!("invalid PNG filter byte {ftype}")),
            };
            if let Some(dst) = recon.get_mut(row_off + i) {
                *dst = v;
            }
        }
    }

    let mut rgba = vec![0u8; (width as usize) * (height as usize) * 4];
    match color_type {
        0 => {
            for (dst, &g) in rgba.chunks_exact_mut(4).zip(recon.iter()) {
                if let [r, gr, b, a] = dst {
                    *r = g; *gr = g; *b = g; *a = 255;
                }
            }
        }
        2 => {
            for (dst, src) in rgba.chunks_exact_mut(4).zip(recon.chunks_exact(3)) {
                if let ([r, g, b, a], &[sr, sg, sb]) = (dst, src) {
                    *r = sr; *g = sg; *b = sb; *a = 255;
                }
            }
        }
        3 => {
            for (dst, &idx_u8) in rgba.chunks_exact_mut(4).zip(recon.iter()) {
                let idx = idx_u8 as usize;
                let [pr, pg, pb] = palette.get(idx).copied().unwrap_or([0, 0, 0]);
                let pa = trns.get(idx).copied().unwrap_or(255);
                if let [r, g, b, a] = dst {
                    *r = pr; *g = pg; *b = pb; *a = pa;
                }
            }
        }
        4 => {
            for (dst, src) in rgba.chunks_exact_mut(4).zip(recon.chunks_exact(2)) {
                if let ([r, g, b, a], &[sg, sa]) = (dst, src) {
                    *r = sg; *g = sg; *b = sg; *a = sa;
                }
            }
        }
        6 => rgba.copy_from_slice(&recon),
        _ => {}
    }
    Ok(RgbaImage {
        width,
        height,
        data: rgba,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn png_encode_decode_lossless_roundtrip() {
        let mut img = RgbaImage::new(37, 29);
        for y in 0..img.height {
            for x in 0..img.width {
                img.set_pixel(
                    x,
                    y,
                    [
                        ((x * 7) % 256) as u8,
                        ((y * 9) % 256) as u8,
                        (((x + y) * 5) % 256) as u8,
                        if (x + y) % 3 == 0 { 180 } else { 255 },
                    ],
                );
            }
        }
        let encoded = img.encode_png();
        let decoded = RgbaImage::decode_png(&encoded).expect("decode png");
        assert_eq!(img, decoded);
    }

    #[test]
    fn apng_encodes_valid_header_and_frames() {
        let mut f0 = RgbaImage::new(16, 16);
        f0.fill([255, 0, 0, 255]);
        let mut f1 = RgbaImage::new(16, 16);
        f1.fill([0, 255, 0, 128]);
        let apng = encode_apng(&[f0.clone(), f1], 30, 0).expect("apng");
        assert!(apng.windows(4).any(|w| w == b"acTL"));
        assert!(apng.windows(4).any(|w| w == b"fcTL"));
        assert!(apng.windows(4).any(|w| w == b"fdAT"));
        // First frame must also decode cleanly as a standard PNG
        let first = RgbaImage::decode_png(&apng).expect("fallback png");
        assert_eq!(first, f0);
    }

    #[test]
    fn bleed_alpha_edges_fills_transparent_halo_preserving_alpha_zero_and_opaque_pixels() {
        let mut img = RgbaImage::new(9, 9);
        img.set_pixel(4, 4, [240, 120, 60, 255]);
        img.bleed_alpha_edges(2);

        // Opaque center untouched
        assert_eq!(img.get_pixel(4, 4), [240, 120, 60, 255]);
        // Ring 1 & ring 2 transparent neighbors inherit RGB while keeping alpha == 0
        assert_eq!(img.get_pixel(3, 4), [240, 120, 60, 0]);
        assert_eq!(img.get_pixel(5, 5), [240, 120, 60, 0]);
        assert_eq!(img.get_pixel(2, 4), [240, 120, 60, 0]);
        assert_eq!(img.get_pixel(6, 6), [240, 120, 60, 0]);
        // Beyond radius (distance 3) remains [0, 0, 0, 0]
        assert_eq!(img.get_pixel(1, 4), [0, 0, 0, 0]);
        assert_eq!(img.get_pixel(0, 0), [0, 0, 0, 0]);
    }

    #[test]
    fn premultiply_alpha_exact_rounding_across_all_alpha_values() {
        let cases: [([u8; 4], [u8; 4]); 6] = [
            ([200, 100, 50, 0], [0, 0, 0, 0]),
            ([255, 128, 64, 1], [1, 1, 0, 1]),
            ([255, 200, 100, 127], [127, 100, 50, 127]),
            ([255, 200, 100, 128], [128, 100, 50, 128]),
            ([200, 150, 50, 200], [157, 118, 39, 200]),
            ([213, 147, 89, 255], [213, 147, 89, 255]),
        ];
        let mut img = RgbaImage::new(cases.len() as u32, 1);
        for (x, &(src, _)) in cases.iter().enumerate() {
            img.set_pixel(x as u32, 0, src);
        }
        img.premultiply_alpha();
        for (x, &(_, expected)) in cases.iter().enumerate() {
            assert_eq!(img.get_pixel(x as u32, 0), expected, "pixel x={x}");
        }
    }
}
