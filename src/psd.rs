//! Lightweight pure-Rust Adobe PSD (`8BPS`) layered reader & writer.
//!
//! Supports 8-bit RGB/RGBA PSD files with Raw (`0`) and PackBits RLE (`1`) compressed layer channels,
//! preserving per-layer names, canvas bounding rects, opacity, and visibility.

use std::fs;
use std::path::Path;

use crate::image::{LayerImage, RgbaImage};

#[derive(Debug, Clone)]
pub struct PsdDocument {
    pub width: u32,
    pub height: u32,
    pub layers: Vec<LayerImage>,
}

struct Cursor<'a> {
    buf: &'a [u8],
    pos: usize,
}

impl<'a> Cursor<'a> {
    fn new(buf: &'a [u8]) -> Self {
        Self { buf, pos: 0 }
    }

    fn read_bytes(&mut self, n: usize) -> Result<&'a [u8], String> {
        if self.pos + n > self.buf.len() {
            return Err(format!("PSD unexpected EOF at byte {}", self.pos));
        }
        let s = &self.buf[self.pos..self.pos + n];
        self.pos += n;
        Ok(s)
    }

    fn read_u8(&mut self) -> Result<u8, String> {
        Ok(self.read_bytes(1)?[0])
    }

    fn read_u16(&mut self) -> Result<u16, String> {
        Ok(u16::from_be_bytes(self.read_bytes(2)?.try_into().unwrap()))
    }

    fn read_i16(&mut self) -> Result<i16, String> {
        Ok(i16::from_be_bytes(self.read_bytes(2)?.try_into().unwrap()))
    }

    fn read_u32(&mut self) -> Result<u32, String> {
        Ok(u32::from_be_bytes(self.read_bytes(4)?.try_into().unwrap()))
    }

    fn read_i32(&mut self) -> Result<i32, String> {
        Ok(i32::from_be_bytes(self.read_bytes(4)?.try_into().unwrap()))
    }

    fn skip(&mut self, n: usize) -> Result<(), String> {
        let _ = self.read_bytes(n)?;
        Ok(())
    }
}

/// Decompress Adobe PackBits RLE stream into `expected_len` bytes.
fn decode_packbits(src: &[u8], expected_len: usize) -> Result<Vec<u8>, String> {
    let mut out = Vec::with_capacity(expected_len);
    let mut i = 0usize;
    while i < src.len() && out.len() < expected_len {
        let hdr = src[i] as i8;
        i += 1;
        if hdr >= 0 {
            let count = (hdr as usize) + 1;
            if i + count > src.len() {
                return Err("PackBits literal overrun".into());
            }
            out.extend_from_slice(&src[i..i + count]);
            i += count;
        } else if hdr != -128 {
            let count = (1 - (hdr as i32)) as usize;
            if i >= src.len() {
                return Err("PackBits repeat overrun".into());
            }
            let val = src[i];
            i += 1;
            out.resize((out.len() + count).min(expected_len), val);
        }
    }
    if out.len() < expected_len {
        out.resize(expected_len, 0);
    }
    Ok(out)
}

/// Parse an 8-bit RGB/RGBA Adobe PSD byte buffer into canvas dimensions + `LayerImage`s.
pub fn parse_psd(bytes: &[u8]) -> Result<PsdDocument, String> {
    let mut c = Cursor::new(bytes);

    // 1. File Header (26 bytes)
    let sig = c.read_bytes(4)?;
    if sig != b"8BPS" {
        return Err("invalid PSD signature (expected 8BPS)".into());
    }
    let version = c.read_u16()?;
    if version != 1 {
        return Err(format!("unsupported PSD version {version} (expected 1)"));
    }
    c.skip(6)?; // reserved
    let _channels = c.read_u16()?;
    let height = c.read_u32()?;
    let width = c.read_u32()?;
    let depth = c.read_u16()?;
    let color_mode = c.read_u16()?;
    if depth != 8 {
        return Err(format!("unsupported PSD bit depth {depth} (expected 8)"));
    }
    if color_mode != 3 {
        return Err(format!(
            "unsupported PSD color mode {color_mode} (expected 3 = RGB)"
        ));
    }

    // 2. Color Mode Data Section
    let color_len = c.read_u32()? as usize;
    c.skip(color_len)?;

    // 3. Image Resources Section
    let res_len = c.read_u32()? as usize;
    c.skip(res_len)?;

    // 4. Layer and Mask Information Section
    let layer_mask_len = c.read_u32()? as usize;
    if layer_mask_len == 0 {
        return Ok(PsdDocument {
            width,
            height,
            layers: Vec::new(),
        });
    }
    let layer_info_len = c.read_u32()? as usize;
    if layer_info_len == 0 {
        return Ok(PsdDocument {
            width,
            height,
            layers: Vec::new(),
        });
    }

    let raw_count = c.read_i16()?;
    let layer_count = raw_count.unsigned_abs() as usize;

    struct LayerMeta {
        top: i32,
        left: i32,
        bottom: i32,
        right: i32,
        channels: Vec<(i16, usize)>,
        opacity: u8,
        visible: bool,
        name: String,
    }

    let mut metas = Vec::with_capacity(layer_count);
    for idx in 0..layer_count {
        let top = c.read_i32()?;
        let left = c.read_i32()?;
        let bottom = c.read_i32()?;
        let right = c.read_i32()?;
        let ch_count = c.read_u16()? as usize;
        let mut channels = Vec::with_capacity(ch_count);
        for _ in 0..ch_count {
            let ch_id = c.read_i16()?;
            let ch_len = c.read_u32()? as usize;
            channels.push((ch_id, ch_len));
        }
        let blend_sig = c.read_bytes(4)?;
        if blend_sig != b"8BIM" {
            return Err(format!("invalid PSD blend signature on layer {idx}"));
        }
        c.skip(4)?; // blend mode key
        let opacity = c.read_u8()?;
        let _clipping = c.read_u8()?;
        let flags = c.read_u8()?;
        let visible = (flags & 0x02) == 0;
        let _filler = c.read_u8()?;

        let extra_len = c.read_u32()? as usize;
        let extra_start = c.pos;
        let mask_len = c.read_u32()? as usize;
        c.skip(mask_len)?;
        let ranges_len = c.read_u32()? as usize;
        c.skip(ranges_len)?;

        // Pascal string padded to multiple of 4 bytes
        let name_len = c.read_u8()? as usize;
        let name_bytes = c.read_bytes(name_len)?;
        let name = String::from_utf8_lossy(name_bytes).trim().to_string();
        let pascal_total = 1 + name_len;
        let pad = (4 - (pascal_total % 4)) % 4;
        c.skip(pad)?;

        // Skip any remaining extra data (e.g. Unicode layer name blocks)
        let consumed = c.pos - extra_start;
        if extra_len > consumed {
            c.skip(extra_len - consumed)?;
        }

        metas.push(LayerMeta {
            top,
            left,
            bottom,
            right,
            channels,
            opacity,
            visible,
            name: if name.is_empty() {
                format!("layer_{idx}")
            } else {
                name
            },
        });
    }

    let mut layers = Vec::with_capacity(layer_count);
    for meta in metas {
        let lw = (meta.right - meta.left).max(0) as usize;
        let lh = (meta.bottom - meta.top).max(0) as usize;
        let px_count = lw * lh;

        let mut ch_r = vec![0u8; px_count];
        let mut ch_g = vec![0u8; px_count];
        let mut ch_b = vec![0u8; px_count];
        let mut ch_a = vec![255u8; px_count];

        for &(ch_id, ch_len) in &meta.channels {
            let ch_bytes = c.read_bytes(ch_len)?;
            if ch_len < 2 || px_count == 0 {
                continue;
            }
            let compression = u16::from_be_bytes([ch_bytes[0], ch_bytes[1]]);
            let decoded = match compression {
                0 => {
                    let data = &ch_bytes[2..];
                    let mut v = vec![0u8; px_count];
                    let copy_n = data.len().min(px_count);
                    v[..copy_n].copy_from_slice(&data[..copy_n]);
                    v
                }
                1 => {
                    // PackBits: preceded by lh * 2 bytes of per-scanline byte counts
                    let header_bytes = 2 + lh * 2;
                    if ch_bytes.len() < header_bytes {
                        return Err("truncated PackBits scanline table".into());
                    }
                    let mut out = Vec::with_capacity(px_count);
                    let mut offset = header_bytes;
                    for row in 0..lh {
                        let row_len = u16::from_be_bytes([
                            ch_bytes[2 + row * 2],
                            ch_bytes[2 + row * 2 + 1],
                        ]) as usize;
                        if offset + row_len > ch_bytes.len() {
                            return Err("truncated PackBits scanline payload".into());
                        }
                        let row_dec = decode_packbits(&ch_bytes[offset..offset + row_len], lw)?;
                        out.extend_from_slice(&row_dec);
                        offset += row_len;
                    }
                    out
                }
                _ => return Err(format!("unsupported PSD channel compression {compression}")),
            };
            match ch_id {
                0 => ch_r = decoded,
                1 => ch_g = decoded,
                2 => ch_b = decoded,
                -1 => ch_a = decoded,
                _ => {}
            }
        }

        let mut rgba = vec![0u8; px_count * 4];
        for i in 0..px_count {
            rgba[i * 4] = ch_r[i];
            rgba[i * 4 + 1] = ch_g[i];
            rgba[i * 4 + 2] = ch_b[i];
            rgba[i * 4 + 3] = ch_a[i];
        }
        let img = if lw == 0 || lh == 0 {
            RgbaImage::new(1, 1)
        } else {
            RgbaImage {
                width: lw as u32,
                height: lh as u32,
                data: rgba,
            }
        };
        layers.push(LayerImage {
            name: meta.name,
            offset_x: meta.left,
            offset_y: meta.top,
            opacity: meta.opacity as f32 / 255.0,
            visible: meta.visible,
            image: img,
        });
    }

    Ok(PsdDocument {
        width,
        height,
        layers,
    })
}

pub fn load_psd(path: impl AsRef<Path>) -> Result<PsdDocument, String> {
    let bytes = fs::read(path.as_ref()).map_err(|e| format!("read psd failed: {e}"))?;
    parse_psd(&bytes)
}

/// Write a standard 8-bit RGBA Adobe PSD file from `LayerImage`s (useful for round-trip testing & asset export).
pub fn encode_psd(width: u32, height: u32, layers: &[LayerImage]) -> Vec<u8> {
    let mut out = Vec::new();
    // 1. Header
    out.extend_from_slice(b"8BPS");
    out.extend_from_slice(&1u16.to_be_bytes());
    out.extend_from_slice(&[0u8; 6]);
    out.extend_from_slice(&4u16.to_be_bytes()); // RGBA
    out.extend_from_slice(&height.to_be_bytes());
    out.extend_from_slice(&width.to_be_bytes());
    out.extend_from_slice(&8u16.to_be_bytes()); // 8-bit
    out.extend_from_slice(&3u16.to_be_bytes()); // RGB mode

    // 2. Color Mode Data (empty) + 3. Image Resources (empty)
    out.extend_from_slice(&0u32.to_be_bytes());
    out.extend_from_slice(&0u32.to_be_bytes());

    // 4. Build Layer Info section
    let mut layer_info = Vec::new();
    layer_info.extend_from_slice(&(layers.len() as i16).to_be_bytes());

    let mut channel_payloads: Vec<Vec<u8>> = Vec::new();
    for layer in layers {
        let top = layer.offset_y;
        let left = layer.offset_x;
        let bottom = top + layer.image.height as i32;
        let right = left + layer.image.width as i32;
        let px_count = (layer.image.width as usize) * (layer.image.height as usize);
        let ch_len = (2 + px_count) as u32; // raw compression header (2) + pixels

        layer_info.extend_from_slice(&top.to_be_bytes());
        layer_info.extend_from_slice(&left.to_be_bytes());
        layer_info.extend_from_slice(&bottom.to_be_bytes());
        layer_info.extend_from_slice(&right.to_be_bytes());
        layer_info.extend_from_slice(&4u16.to_be_bytes()); // A, R, G, B

        for &ch_id in &[-1i16, 0i16, 1i16, 2i16] {
            layer_info.extend_from_slice(&ch_id.to_be_bytes());
            layer_info.extend_from_slice(&ch_len.to_be_bytes());
        }

        layer_info.extend_from_slice(b"8BIMnorm");
        let opacity = (layer.opacity.clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
        let flags = if layer.visible { 0u8 } else { 0x02u8 };
        layer_info.extend_from_slice(&[opacity, 0, flags, 0]);

        // Extra data: mask(4)=0, blending ranges(4)=0, padded Pascal name
        let name_bytes = layer.name.as_bytes();
        let name_len = name_bytes.len().min(255);
        let pascal_len = 1 + name_len;
        let pad = (4 - (pascal_len % 4)) % 4;
        let extra_len = (4 + 4 + pascal_len + pad) as u32;
        layer_info.extend_from_slice(&extra_len.to_be_bytes());
        layer_info.extend_from_slice(&0u32.to_be_bytes());
        layer_info.extend_from_slice(&0u32.to_be_bytes());
        layer_info.push(name_len as u8);
        layer_info.extend_from_slice(&name_bytes[..name_len]);
        layer_info.extend(std::iter::repeat_n(0u8, pad));

        // Channel payloads: A, R, G, B (raw compression = 0)
        for &src_idx in &[3usize, 0usize, 1usize, 2usize] {
            let mut buf = Vec::with_capacity(2 + px_count);
            buf.extend_from_slice(&0u16.to_be_bytes());
            for i in 0..px_count {
                buf.push(layer.image.data[i * 4 + src_idx]);
            }
            channel_payloads.push(buf);
        }
    }

    for payload in channel_payloads {
        layer_info.extend_from_slice(&payload);
    }
    if layer_info.len() % 2 == 1 {
        layer_info.push(0);
    }

    let layer_mask_len = (4 + layer_info.len()) as u32;
    out.extend_from_slice(&layer_mask_len.to_be_bytes());
    out.extend_from_slice(&(layer_info.len() as u32).to_be_bytes());
    out.extend_from_slice(&layer_info);

    // 5. Composite Image Data (minimal raw blank canvas)
    out.extend_from_slice(&0u16.to_be_bytes());
    let total_px = (width as usize) * (height as usize);
    out.resize(out.len() + total_px * 4, 0);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn psd_layered_encode_and_parse_roundtrip() {
        let mut head = RgbaImage::new(24, 24);
        head.fill([220, 180, 150, 255]);
        let mut cape = RgbaImage::new(32, 48);
        cape.fill([180, 20, 40, 200]);

        let layers = vec![
            LayerImage {
                name: "cape".into(),
                offset_x: 10,
                offset_y: 20,
                opacity: 0.9,
                visible: true,
                image: cape.clone(),
            },
            LayerImage {
                name: "head".into(),
                offset_x: 16,
                offset_y: 4,
                opacity: 1.0,
                visible: true,
                image: head.clone(),
            },
        ];

        let psd_bytes = encode_psd(128, 128, &layers);
        let parsed = parse_psd(&psd_bytes).expect("parse psd");
        assert_eq!(parsed.width, 128);
        assert_eq!(parsed.height, 128);
        assert_eq!(parsed.layers.len(), 2);
        assert_eq!(parsed.layers[0].name, "cape");
        assert_eq!(parsed.layers[0].offset_x, 10);
        assert_eq!(parsed.layers[0].offset_y, 20);
        assert_eq!(parsed.layers[0].image, cape);
        assert_eq!(parsed.layers[1].name, "head");
        assert_eq!(parsed.layers[1].image, head);
    }
}
