//! Production pure-Rust Adobe PSD (`8BPS`) layered reader & writer.
//!
//! Supports **8-bit and 16-bit per channel** RGB/RGBA PSD files (automatically downsampling
//! 16-bit channels to 8-bit RGBA with exact rounding) with Raw (`0`) and PackBits RLE (`1`)
//! compressed layer channels. Parses and exposes per-layer **opacity**, **visibility**,
//! **blend mode** (`Normal`, `Multiply`, `Screen`, `Overlay`, `Additive`), Unicode `luni` names,
//! and Photoshop layer group dividers (`lsct`/`lsdk`) cleanly without corrupting layer extraction.

use std::fs;
use std::path::Path;

use crate::image::{LayerImage, RgbaImage};
use crate::skeleton::BlendMode;

/// Layer blend mode parsed from Adobe PSD `8BIM` blend keys.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PsdBlendMode {
    #[default]
    Normal,
    Multiply,
    Screen,
    Overlay,
    Additive,
}

impl PsdBlendMode {
    pub fn from_psd_key(key: &[u8]) -> Self {
        match key {
            b"mul " => Self::Multiply,
            b"scrn" => Self::Screen,
            b"over" => Self::Overlay,
            b"lddg" | b"lite" => Self::Additive,
            _ => Self::Normal,
        }
    }

    pub fn to_psd_key(self) -> &'static [u8; 4] {
        match self {
            Self::Normal => b"norm",
            Self::Multiply => b"mul ",
            Self::Screen => b"scrn",
            Self::Overlay => b"over",
            Self::Additive => b"lddg",
        }
    }

    /// Map PSD blend mode onto slot `BlendMode`.
    pub fn to_spine_blend(self) -> BlendMode {
        match self {
            Self::Normal => BlendMode::Normal,
            Self::Multiply => BlendMode::Multiply,
            Self::Screen => BlendMode::Screen,
            Self::Overlay => BlendMode::Overlay,
            Self::Additive => BlendMode::Additive,
        }
    }
}

/// Photoshop `lsct` / `lsdk` section divider classification.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PsdDividerType {
    /// Regular drawable artwork layer.
    #[default]
    Layer,
    /// Open folder group start (`type == 1`).
    OpenFolder,
    /// Closed folder group start (`type == 2`).
    ClosedFolder,
    /// Hidden bounding section divider marking group end (`type == 3`, `</Layer group>`).
    BoundingDivider,
}

impl PsdDividerType {
    pub fn is_group_divider(self) -> bool {
        !matches!(self, Self::Layer)
    }

    fn from_u32(v: u32) -> Self {
        match v {
            1 => Self::OpenFolder,
            2 => Self::ClosedFolder,
            3 => Self::BoundingDivider,
            _ => Self::Layer,
        }
    }

    fn to_u32(self) -> u32 {
        match self {
            Self::Layer => 0,
            Self::OpenFolder => 1,
            Self::ClosedFolder => 2,
            Self::BoundingDivider => 3,
        }
    }
}

/// Rich per-layer metadata preserved from Adobe PSD headers and `8BIM` additional info blocks.
#[derive(Debug, Clone, PartialEq)]
pub struct PsdLayerMeta {
    pub name: String,
    pub opacity: f32,
    pub visible: bool,
    pub blend_mode: PsdBlendMode,
    pub divider: PsdDividerType,
    /// Reconstructed enclosing Photoshop folder hierarchy (outermost -> innermost).
    pub group_path: Vec<String>,
}

/// Parsed Adobe PSD document containing clean drawable layers plus full metadata & group dividers.
#[derive(Debug, Clone)]
pub struct PsdDocument {
    pub width: u32,
    pub height: u32,
    /// Source channel bit depth (`8` or `16`).
    pub depth: u16,
    /// Clean drawable artwork layers (group divider pseudo-layers excluded).
    pub layers: Vec<LayerImage>,
    /// 1:1 rich metadata matching `layers` (opacity, visibility, blend mode, group path).
    pub layer_meta: Vec<PsdLayerMeta>,
    /// Preserved Photoshop `lsct`/`lsdk` group folder & bounding divider records.
    pub group_dividers: Vec<PsdLayerMeta>,
}

/// Record specification for writing custom/16-bit/grouped PSD files.
#[derive(Debug, Clone)]
pub struct PsdWriteRecord {
    pub layer: Option<LayerImage>,
    pub name: String,
    pub opacity: f32,
    pub visible: bool,
    pub blend_mode: PsdBlendMode,
    pub divider: PsdDividerType,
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
        let end = self
            .pos
            .checked_add(n)
            .ok_or_else(|| format!("PSD offset overflow at byte {}", self.pos))?;
        if end > self.buf.len() {
            return Err(format!("PSD unexpected EOF at byte {}", self.pos));
        }
        let s = &self.buf[self.pos..end];
        self.pos = end;
        Ok(s)
    }

    fn read_u8(&mut self) -> Result<u8, String> {
        Ok(self.read_bytes(1)?[0])
    }

    fn read_u16(&mut self) -> Result<u16, String> {
        let b = self.read_bytes(2)?;
        Ok(u16::from_be_bytes([b[0], b[1]]))
    }

    fn read_i16(&mut self) -> Result<i16, String> {
        let b = self.read_bytes(2)?;
        Ok(i16::from_be_bytes([b[0], b[1]]))
    }

    fn read_u32(&mut self) -> Result<u32, String> {
        let b = self.read_bytes(4)?;
        Ok(u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
    }

    fn read_i32(&mut self) -> Result<i32, String> {
        let b = self.read_bytes(4)?;
        Ok(i32::from_be_bytes([b[0], b[1], b[2], b[3]]))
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

#[inline]
fn downsample_u16_to_u8(v: u16) -> u8 {
    ((u32::from(v) * 255 + 32767) / 65535) as u8
}

fn downsample_channel_16_to_8(raw16: &[u8], px_count: usize) -> Vec<u8> {
    let mut out = vec![0u8; px_count];
    for (dst, pair) in out.iter_mut().zip(raw16.chunks_exact(2)) {
        *dst = downsample_u16_to_u8(u16::from_be_bytes([pair[0], pair[1]]));
    }
    out
}

/// Parse an 8-bit or 16-bit RGB/RGBA Adobe PSD byte buffer into canvas dimensions,
/// clean drawable `LayerImage`s, rich `PsdLayerMeta`, and preserved `lsct`/`lsdk` group dividers.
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
    if depth != 8 && depth != 16 {
        return Err(format!(
            "unsupported PSD bit depth {depth} (expected 8 or 16)"
        ));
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
            depth,
            layers: Vec::new(),
            layer_meta: Vec::new(),
            group_dividers: Vec::new(),
        });
    }
    let layer_info_len = c.read_u32()? as usize;
    if layer_info_len == 0 {
        return Ok(PsdDocument {
            width,
            height,
            depth,
            layers: Vec::new(),
            layer_meta: Vec::new(),
            group_dividers: Vec::new(),
        });
    }

    let raw_count = c.read_i16()?;
    let layer_count = raw_count.unsigned_abs() as usize;
    if layer_count > 4096 {
        return Err(format!("PSD layer count {layer_count} exceeds safety limit (4096)"));
    }

    struct RawLayerMeta {
        top: i32,
        left: i32,
        bottom: i32,
        right: i32,
        channels: Vec<(i16, usize)>,
        opacity: u8,
        visible: bool,
        blend_mode: PsdBlendMode,
        divider: PsdDividerType,
        name: String,
    }

    let mut metas = Vec::with_capacity(layer_count);
    for idx in 0..layer_count {
        let top = c.read_i32()?;
        let left = c.read_i32()?;
        let bottom = c.read_i32()?;
        let right = c.read_i32()?;
        let ch_count = c.read_u16()? as usize;
        if ch_count > 64 {
            return Err(format!("PSD layer {idx} channel count {ch_count} exceeds safety limit"));
        }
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
        let blend_key = c.read_bytes(4)?;
        let mut blend_mode = PsdBlendMode::from_psd_key(blend_key);
        let opacity = c.read_u8()?;
        let _clipping = c.read_u8()?;
        let flags = c.read_u8()?;
        let visible = (flags & 0x02) == 0;
        let _filler = c.read_u8()?;

        let extra_len = c.read_u32()? as usize;
        let extra_start = c.pos;
        let extra_end = extra_start
            .checked_add(extra_len)
            .ok_or("PSD extra_len overflow")?;
        if extra_end > bytes.len() {
            return Err("PSD layer extra data exceeds EOF".into());
        }
        let mask_len = c.read_u32()? as usize;
        c.skip(mask_len)?;
        let ranges_len = c.read_u32()? as usize;
        c.skip(ranges_len)?;

        // Pascal string padded to multiple of 4 bytes
        let name_len = c.read_u8()? as usize;
        let name_bytes = c.read_bytes(name_len)?;
        let mut name = String::from_utf8_lossy(name_bytes).trim().to_string();
        let pascal_total = 1 + name_len;
        let pad = (4 - (pascal_total % 4)) % 4;
        c.skip(pad)?;

        // Scan Additional Layer Information tagged blocks (`luni`, `lsct`, `lsdk`, ...)
        let mut divider = PsdDividerType::Layer;
        while c.pos.checked_add(12).is_some_and(|e| e <= extra_end) {
            let sig = &bytes[c.pos..c.pos + 4];
            if sig != b"8BIM" && sig != b"8B64" {
                break;
            }
            let key = &bytes[c.pos + 4..c.pos + 8];
            let blk_len = u32::from_be_bytes([
                bytes[c.pos + 8],
                bytes[c.pos + 9],
                bytes[c.pos + 10],
                bytes[c.pos + 11],
            ]) as usize;
            c.pos += 12;
            if c.pos.checked_add(blk_len).is_none_or(|e| e > extra_end) {
                break;
            }
            let blk = &bytes[c.pos..c.pos + blk_len];
            match key {
                b"lsct" | b"lsdk" if blk.len() >= 4 => {
                    let div_val = u32::from_be_bytes([blk[0], blk[1], blk[2], blk[3]]);
                    divider = PsdDividerType::from_u32(div_val);
                    if blk.len() >= 12 && &blk[4..8] == b"8BIM" {
                        let group_key = &blk[8..12];
                        if group_key != b"pass" {
                            blend_mode = PsdBlendMode::from_psd_key(group_key);
                        }
                    }
                }
                b"luni" if blk.len() >= 4 => {
                    let utf16_len = u32::from_be_bytes([blk[0], blk[1], blk[2], blk[3]]) as usize;
                    if 4 + utf16_len * 2 <= blk.len() {
                        let units: Vec<u16> = blk[4..4 + utf16_len * 2]
                            .chunks_exact(2)
                            .map(|p| u16::from_be_bytes([p[0], p[1]]))
                            .collect();
                        let decoded = String::from_utf16_lossy(&units)
                            .trim_end_matches('\0')
                            .trim()
                            .to_string();
                        if !decoded.is_empty() {
                            name = decoded;
                        }
                    }
                }
                _ => {}
            }
            c.pos += blk_len;
            // Additional layer info blocks are padded to even (2-byte) or 4-byte boundary.
            if blk_len % 2 == 1 && c.pos < extra_end {
                c.pos += 1;
            }
            if c.pos + 6 <= extra_end
                && &bytes[c.pos..c.pos + 4] != b"8BIM"
                && &bytes[c.pos..c.pos + 4] != b"8B64"
                && (&bytes[c.pos + 2..c.pos + 6] == b"8BIM"
                    || &bytes[c.pos + 2..c.pos + 6] == b"8B64")
            {
                c.pos += 2;
            }
        }

        // Advance cleanly to exact end of extra data
        if c.pos < extra_end {
            c.skip(extra_end - c.pos)?;
        }

        metas.push(RawLayerMeta {
            top,
            left,
            bottom,
            right,
            channels,
            opacity,
            visible,
            blend_mode,
            divider,
            name: if name.is_empty() {
                format!("layer_{idx}")
            } else {
                name
            },
        });
    }

    // Reconstruct Photoshop group hierarchy paths (PSD records are bottom-to-top, so scan top-to-bottom).
    let mut group_paths: Vec<Vec<String>> = vec![Vec::new(); metas.len()];
    let mut group_stack: Vec<String> = Vec::new();
    for i in (0..metas.len()).rev() {
        match metas[i].divider {
            PsdDividerType::OpenFolder | PsdDividerType::ClosedFolder => {
                group_paths[i] = group_stack.clone();
                group_stack.push(metas[i].name.clone());
            }
            PsdDividerType::BoundingDivider => {
                group_stack.pop();
                group_paths[i] = group_stack.clone();
            }
            PsdDividerType::Layer => {
                group_paths[i] = group_stack.clone();
            }
        }
    }

    let bytes_per_sample = (depth / 8) as usize;
    let mut layers = Vec::with_capacity(layer_count);
    let mut layer_meta = Vec::with_capacity(layer_count);
    let mut group_dividers = Vec::new();

    for (idx, meta) in metas.into_iter().enumerate() {
        let lw = meta.right.saturating_sub(meta.left).max(0) as usize;
        let lh = meta.bottom.saturating_sub(meta.top).max(0) as usize;
        if lw > 16_384 || lh > 16_384 {
            return Err(format!("PSD layer '{idx}' dimensions {lw}x{lh} exceed 16384 limit"));
        }
        let px_count = lw
            .checked_mul(lh)
            .ok_or("PSD layer pixel count overflow")?;
        let is_divider = meta.divider.is_group_divider();

        let mut ch_r = if is_divider { Vec::new() } else { vec![0u8; px_count] };
        let mut ch_g = if is_divider { Vec::new() } else { vec![0u8; px_count] };
        let mut ch_b = if is_divider { Vec::new() } else { vec![0u8; px_count] };
        let mut ch_a = if is_divider { Vec::new() } else { vec![255u8; px_count] };

        for &(ch_id, ch_len) in &meta.channels {
            let ch_bytes = c.read_bytes(ch_len)?;
            if is_divider || ch_len < 2 || px_count == 0 {
                continue;
            }
            let compression = u16::from_be_bytes([ch_bytes[0], ch_bytes[1]]);
            let expected_bytes = px_count * bytes_per_sample;
            let raw_decoded = match compression {
                0 => {
                    let data = &ch_bytes[2..];
                    let mut v = vec![0u8; expected_bytes];
                    let copy_n = data.len().min(expected_bytes);
                    v[..copy_n].copy_from_slice(&data[..copy_n]);
                    v
                }
                1 => {
                    // PackBits: preceded by lh * 2 bytes of per-scanline byte counts
                    let header_bytes = 2 + lh * 2;
                    if ch_bytes.len() < header_bytes {
                        return Err("truncated PackBits scanline table".into());
                    }
                    let row_bytes = lw * bytes_per_sample;
                    let mut out = Vec::with_capacity(expected_bytes);
                    let mut offset = header_bytes;
                    for row in 0..lh {
                        let row_len = u16::from_be_bytes([
                            ch_bytes[2 + row * 2],
                            ch_bytes[2 + row * 2 + 1],
                        ]) as usize;
                        if offset + row_len > ch_bytes.len() {
                            return Err("truncated PackBits scanline payload".into());
                        }
                        let row_dec = decode_packbits(&ch_bytes[offset..offset + row_len], row_bytes)?;
                        out.extend_from_slice(&row_dec);
                        offset += row_len;
                    }
                    out
                }
                _ => return Err(format!("unsupported PSD channel compression {compression}")),
            };
            let decoded_8 = if depth == 16 {
                downsample_channel_16_to_8(&raw_decoded, px_count)
            } else {
                raw_decoded
            };
            match ch_id {
                0 => ch_r = decoded_8,
                1 => ch_g = decoded_8,
                2 => ch_b = decoded_8,
                -1 => ch_a = decoded_8,
                _ => {}
            }
        }

        let rich_meta = PsdLayerMeta {
            name: meta.name.clone(),
            opacity: meta.opacity as f32 / 255.0,
            visible: meta.visible,
            blend_mode: meta.blend_mode,
            divider: meta.divider,
            group_path: std::mem::take(&mut group_paths[idx]),
        };

        if is_divider {
            group_dividers.push(rich_meta);
            continue;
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
            opacity: rich_meta.opacity,
            visible: rich_meta.visible,
            image: img,
        });
        layer_meta.push(rich_meta);
    }

    Ok(PsdDocument {
        width,
        height,
        depth,
        layers,
        layer_meta,
        group_dividers,
    })
}

pub fn load_psd(path: impl AsRef<Path>) -> Result<PsdDocument, String> {
    let bytes = fs::read(path.as_ref()).map_err(|e| format!("read psd failed: {e}"))?;
    parse_psd(&bytes)
}

/// Write a standard 8-bit RGBA Adobe PSD file from `LayerImage`s (useful for round-trip testing & asset export).
pub fn encode_psd(width: u32, height: u32, layers: &[LayerImage]) -> Vec<u8> {
    let records: Vec<PsdWriteRecord> = layers
        .iter()
        .map(|l| PsdWriteRecord {
            layer: Some(l.clone()),
            name: l.name.clone(),
            opacity: l.opacity,
            visible: l.visible,
            blend_mode: PsdBlendMode::Normal,
            divider: PsdDividerType::Layer,
        })
        .collect();
    encode_psd_records(width, height, 8, &records)
}

/// Write an 8-bit or 16-bit RGBA Adobe PSD file with explicit blend modes, opacity, visibility,
/// and optional `lsct` group divider records.
pub fn encode_psd_records(
    width: u32,
    height: u32,
    depth: u16,
    records: &[PsdWriteRecord],
) -> Vec<u8> {
    let bit_depth: u16 = if depth == 16 { 16 } else { 8 };
    let bps = (bit_depth / 8) as usize;

    let mut out = Vec::new();
    // 1. Header
    out.extend_from_slice(b"8BPS");
    out.extend_from_slice(&1u16.to_be_bytes());
    out.extend_from_slice(&[0u8; 6]);
    out.extend_from_slice(&4u16.to_be_bytes()); // RGBA
    out.extend_from_slice(&height.to_be_bytes());
    out.extend_from_slice(&width.to_be_bytes());
    out.extend_from_slice(&bit_depth.to_be_bytes());
    out.extend_from_slice(&3u16.to_be_bytes()); // RGB mode

    // 2. Color Mode Data (empty) + 3. Image Resources (empty)
    out.extend_from_slice(&0u32.to_be_bytes());
    out.extend_from_slice(&0u32.to_be_bytes());

    // 4. Build Layer Info section
    let mut layer_info = Vec::new();
    layer_info.extend_from_slice(&(records.len() as i16).to_be_bytes());

    let mut channel_payloads: Vec<Vec<u8>> = Vec::new();
    for rec in records {
        let (top, left, bottom, right, px_count) = match &rec.layer {
            Some(l) if !rec.divider.is_group_divider() => {
                let top = l.offset_y;
                let left = l.offset_x;
                let bottom = top + l.image.height as i32;
                let right = left + l.image.width as i32;
                let px = (l.image.width as usize) * (l.image.height as usize);
                (top, left, bottom, right, px)
            }
            _ => (0, 0, 0, 0, 0),
        };
        let ch_len = (2 + px_count * bps) as u32; // raw compression header (2) + pixel bytes

        layer_info.extend_from_slice(&top.to_be_bytes());
        layer_info.extend_from_slice(&left.to_be_bytes());
        layer_info.extend_from_slice(&bottom.to_be_bytes());
        layer_info.extend_from_slice(&right.to_be_bytes());
        layer_info.extend_from_slice(&4u16.to_be_bytes()); // A, R, G, B

        for &ch_id in &[-1i16, 0i16, 1i16, 2i16] {
            layer_info.extend_from_slice(&ch_id.to_be_bytes());
            layer_info.extend_from_slice(&ch_len.to_be_bytes());
        }

        layer_info.extend_from_slice(b"8BIM");
        layer_info.extend_from_slice(rec.blend_mode.to_psd_key());
        let opacity = (rec.opacity.clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
        let flags = if rec.visible { 0u8 } else { 0x02u8 };
        layer_info.extend_from_slice(&[opacity, 0, flags, 0]);

        // Extra data: mask(4)=0, blending ranges(4)=0, padded Pascal name, optional `lsct` block
        let name_bytes = rec.name.as_bytes();
        let name_len = name_bytes.len().min(255);
        let pascal_len = 1 + name_len;
        let pad = (4 - (pascal_len % 4)) % 4;
        let lsct_len = if rec.divider.is_group_divider() { 12 + 4 } else { 0 };
        let extra_len = (4 + 4 + pascal_len + pad + lsct_len) as u32;
        layer_info.extend_from_slice(&extra_len.to_be_bytes());
        layer_info.extend_from_slice(&0u32.to_be_bytes());
        layer_info.extend_from_slice(&0u32.to_be_bytes());
        layer_info.push(name_len as u8);
        layer_info.extend_from_slice(&name_bytes[..name_len]);
        layer_info.extend(std::iter::repeat_n(0u8, pad));
        if rec.divider.is_group_divider() {
            layer_info.extend_from_slice(b"8BIMlsct");
            layer_info.extend_from_slice(&4u32.to_be_bytes());
            layer_info.extend_from_slice(&rec.divider.to_u32().to_be_bytes());
        }

        // Channel payloads: A, R, G, B (raw compression = 0)
        for &src_idx in &[3usize, 0usize, 1usize, 2usize] {
            let mut buf = Vec::with_capacity(2 + px_count * bps);
            buf.extend_from_slice(&0u16.to_be_bytes());
            if let Some(l) = &rec.layer
                && px_count > 0
            {
                for i in 0..px_count {
                    let v8 = l.image.data[i * 4 + src_idx];
                    if bit_depth == 16 {
                        let v16 = (u16::from(v8) << 8) | u16::from(v8);
                        buf.extend_from_slice(&v16.to_be_bytes());
                    } else {
                        buf.push(v8);
                    }
                }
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
    out.resize(out.len() + total_px * 4 * bps, 0);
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
        assert_eq!(parsed.depth, 8);
        assert_eq!(parsed.layers.len(), 2);
        assert_eq!(parsed.layers[0].name, "cape");
        assert_eq!(parsed.layers[0].offset_x, 10);
        assert_eq!(parsed.layers[0].offset_y, 20);
        assert_eq!(parsed.layers[0].image, cape);
        assert_eq!(parsed.layers[1].name, "head");
        assert_eq!(parsed.layers[1].image, head);
    }

    #[test]
    fn psd_16bit_opacity_visibility_blend_modes_and_group_dividers_roundtrip() {
        let mut glow = RgbaImage::new(16, 16);
        glow.fill([240, 160, 32, 220]);
        let mut shadow = RgbaImage::new(16, 16);
        shadow.fill([30, 50, 90, 180]);
        let mut overlay_fx = RgbaImage::new(12, 12);
        overlay_fx.fill([128, 255, 64, 255]);

        // Photoshop bottom-to-top record order:
        // BoundingDivider (</Layer group>) -> child layers -> OpenFolder ("Effects")
        let records = vec![
            PsdWriteRecord {
                layer: None,
                name: "</Layer group>".into(),
                opacity: 1.0,
                visible: true,
                blend_mode: PsdBlendMode::Normal,
                divider: PsdDividerType::BoundingDivider,
            },
            PsdWriteRecord {
                layer: Some(LayerImage {
                    name: "shadow_mul".into(),
                    offset_x: 4,
                    offset_y: 8,
                    opacity: 0.5,
                    visible: false,
                    image: shadow.clone(),
                }),
                name: "shadow_mul".into(),
                opacity: 0.5,
                visible: false,
                blend_mode: PsdBlendMode::Multiply,
                divider: PsdDividerType::Layer,
            },
            PsdWriteRecord {
                layer: Some(LayerImage {
                    name: "glow_add".into(),
                    offset_x: 12,
                    offset_y: 6,
                    opacity: 0.75,
                    visible: true,
                    image: glow.clone(),
                }),
                name: "glow_add".into(),
                opacity: 0.75,
                visible: true,
                blend_mode: PsdBlendMode::Additive,
                divider: PsdDividerType::Layer,
            },
            PsdWriteRecord {
                layer: Some(LayerImage {
                    name: "fx_overlay".into(),
                    offset_x: 0,
                    offset_y: 0,
                    opacity: 0.8,
                    visible: true,
                    image: overlay_fx.clone(),
                }),
                name: "fx_overlay".into(),
                opacity: 0.8,
                visible: true,
                blend_mode: PsdBlendMode::Overlay,
                divider: PsdDividerType::Layer,
            },
            PsdWriteRecord {
                layer: None,
                name: "Effects".into(),
                opacity: 1.0,
                visible: true,
                blend_mode: PsdBlendMode::Screen,
                divider: PsdDividerType::OpenFolder,
            },
        ];

        // Encode as 16-bit per channel PSD!
        let psd16 = encode_psd_records(64, 64, 16, &records);
        let doc = parse_psd(&psd16).expect("parse 16-bit PSD");
        assert_eq!(doc.depth, 16);
        assert_eq!(doc.width, 64);
        assert_eq!(doc.height, 64);

        // Group dividers must NOT corrupt drawable layers list!
        assert_eq!(doc.layers.len(), 3);
        assert_eq!(doc.layer_meta.len(), 3);
        assert_eq!(doc.group_dividers.len(), 2);
        assert_eq!(doc.group_dividers[0].divider, PsdDividerType::BoundingDivider);
        assert_eq!(doc.group_dividers[1].divider, PsdDividerType::OpenFolder);
        assert_eq!(doc.group_dividers[1].name, "Effects");
        assert_eq!(doc.group_dividers[1].blend_mode, PsdBlendMode::Screen);

        // Verify exact 16-bit -> 8-bit downsampling + opacity + visibility + blend modes + group path
        assert_eq!(doc.layers[0].name, "shadow_mul");
        assert_eq!(doc.layers[0].image, shadow);
        assert!(!doc.layers[0].visible);
        assert!((doc.layers[0].opacity - 0.5).abs() < 0.01);
        assert_eq!(doc.layer_meta[0].blend_mode, PsdBlendMode::Multiply);
        assert_eq!(doc.layer_meta[0].group_path, vec!["Effects".to_string()]);

        assert_eq!(doc.layers[1].name, "glow_add");
        assert_eq!(doc.layers[1].image, glow);
        assert!(doc.layers[1].visible);
        assert!((doc.layers[1].opacity - 0.75).abs() < 0.01);
        assert_eq!(doc.layer_meta[1].blend_mode, PsdBlendMode::Additive);
        assert_eq!(doc.layer_meta[1].blend_mode.to_spine_blend(), BlendMode::Additive);
        assert_eq!(doc.layer_meta[1].group_path, vec!["Effects".to_string()]);

        assert_eq!(doc.layers[2].name, "fx_overlay");
        assert_eq!(doc.layers[2].image, overlay_fx);
        assert_eq!(doc.layer_meta[2].blend_mode, PsdBlendMode::Overlay);
    }

    #[test]
    fn psd_16bit_packbits_rle_and_lsdk_divider_parse_cleanly() {
        // Construct a 16-bit 4x2 PSD with PackBits RLE (compression = 1) + a nested `lsdk` folder
        let mut out = Vec::new();
        out.extend_from_slice(b"8BPS");
        out.extend_from_slice(&1u16.to_be_bytes());
        out.extend_from_slice(&[0u8; 6]);
        out.extend_from_slice(&4u16.to_be_bytes());
        out.extend_from_slice(&2u32.to_be_bytes()); // height
        out.extend_from_slice(&4u32.to_be_bytes()); // width
        out.extend_from_slice(&16u16.to_be_bytes()); // 16-bit
        out.extend_from_slice(&3u16.to_be_bytes()); // RGB
        out.extend_from_slice(&0u32.to_be_bytes()); // color mode
        out.extend_from_slice(&0u32.to_be_bytes()); // image resources

        // Encode 1 row of 4 16-bit pixels = 8 bytes via PackBits literal: [7, b0..b7]
        let make_rle_channel = |val16: u16| -> Vec<u8> {
            let [hi, lo] = val16.to_be_bytes();
            let row = [7u8, hi, lo, hi, lo, hi, lo, hi, lo]; // 9 bytes per scanline
            let mut buf = Vec::new();
            buf.extend_from_slice(&1u16.to_be_bytes()); // compression = PackBits RLE
            buf.extend_from_slice(&(row.len() as u16).to_be_bytes()); // row 0 len
            buf.extend_from_slice(&(row.len() as u16).to_be_bytes()); // row 1 len
            buf.extend_from_slice(&row);
            buf.extend_from_slice(&row);
            buf
        };
        let ch_a = make_rle_channel(0xFFFF);
        let ch_r = make_rle_channel(0xC0C0);
        let ch_g = make_rle_channel(0x4040);
        let ch_b = make_rle_channel(0x8080);

        let mut layer_info = Vec::new();
        layer_info.extend_from_slice(&2i16.to_be_bytes()); // 2 records: 1 drawable + 1 lsdk folder

        // Record 0: drawable 4x2 layer
        for &v in &[0i32, 0i32, 2i32, 4i32] {
            layer_info.extend_from_slice(&v.to_be_bytes());
        }
        layer_info.extend_from_slice(&4u16.to_be_bytes());
        for &(id, len) in &[(-1i16, ch_a.len()), (0, ch_r.len()), (1, ch_g.len()), (2, ch_b.len())] {
            layer_info.extend_from_slice(&id.to_be_bytes());
            layer_info.extend_from_slice(&(len as u32).to_be_bytes());
        }
        layer_info.extend_from_slice(b"8BIMscrn");
        layer_info.extend_from_slice(&[204, 0, 0, 0]); // opacity ~0.8, visible
        let extra0 = 4 + 4 + 8; // mask + ranges + pascal("rle16" len=5 => 1+5+2=8)
        layer_info.extend_from_slice(&(extra0 as u32).to_be_bytes());
        layer_info.extend_from_slice(&0u32.to_be_bytes());
        layer_info.extend_from_slice(&0u32.to_be_bytes());
        layer_info.push(5);
        layer_info.extend_from_slice(b"rle16");
        layer_info.extend_from_slice(&[0, 0]);

        // Record 1: nested `lsdk` ClosedFolder
        for &v in &[0i32; 4] {
            layer_info.extend_from_slice(&v.to_be_bytes());
        }
        layer_info.extend_from_slice(&4u16.to_be_bytes());
        for &id in &[-1i16, 0, 1, 2] {
            layer_info.extend_from_slice(&id.to_be_bytes());
            layer_info.extend_from_slice(&2u32.to_be_bytes());
        }
        layer_info.extend_from_slice(b"8BIMnorm");
        layer_info.extend_from_slice(&[255, 0, 0, 0]);
        let extra1 = 4 + 4 + 8 + 16; // mask + ranges + pascal("SubGrp" len=6 => 8) + 8BIMlsdk(16)
        layer_info.extend_from_slice(&(extra1 as u32).to_be_bytes());
        layer_info.extend_from_slice(&0u32.to_be_bytes());
        layer_info.extend_from_slice(&0u32.to_be_bytes());
        layer_info.push(6);
        layer_info.extend_from_slice(b"SubGrp");
        layer_info.push(0);
        layer_info.extend_from_slice(b"8BIMlsdk");
        layer_info.extend_from_slice(&4u32.to_be_bytes());
        layer_info.extend_from_slice(&2u32.to_be_bytes()); // ClosedFolder

        // Payloads for Record 0 then Record 1
        layer_info.extend_from_slice(&ch_a);
        layer_info.extend_from_slice(&ch_r);
        layer_info.extend_from_slice(&ch_g);
        layer_info.extend_from_slice(&ch_b);
        for _ in 0..4 {
            layer_info.extend_from_slice(&0u16.to_be_bytes());
        }
        if layer_info.len() % 2 == 1 {
            layer_info.push(0);
        }

        out.extend_from_slice(&((4 + layer_info.len()) as u32).to_be_bytes());
        out.extend_from_slice(&(layer_info.len() as u32).to_be_bytes());
        out.extend_from_slice(&layer_info);
        out.extend_from_slice(&0u16.to_be_bytes());

        let doc = parse_psd(&out).expect("parse 16-bit PackBits PSD");
        assert_eq!(doc.depth, 16);
        assert_eq!(doc.layers.len(), 1);
        assert_eq!(doc.group_dividers.len(), 1);
        assert_eq!(doc.group_dividers[0].divider, PsdDividerType::ClosedFolder);
        assert_eq!(doc.layers[0].image.get_pixel(0, 0), [0xC0, 0x40, 0x80, 0xFF]);
        assert_eq!(doc.layer_meta[0].blend_mode, PsdBlendMode::Screen);
        assert_eq!(doc.layer_meta[0].group_path, vec!["SubGrp".to_string()]);
    }
}
