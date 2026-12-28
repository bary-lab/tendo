//! Pure-Rust zero-dependency SVG vector layer importer (`src/svg_io.rs` + `tendo import-svg`).
//!
//! Parses SVG XML documents (`<svg viewBox=...>`, named `<g id="...">` layer groups,
//! `<path d="M/m/L/l/H/h/V/v/C/c/S/s/Q/q/T/t/Z/z">`, `<rect>`, `<circle>`, `<ellipse>`,
//! `<polygon>`, `<polyline>`, `<line>`, hex/rgb `fill`, `stroke`, `stroke-width`, `opacity`,
//! inline `style="..."`, and `transform="translate/scale/rotate/skew/matrix"`) and rasterizes
//! each top-level group or named element into an aligned transparent RGBA `LayerImage` using
//! `tendo`'s anti-aliased cubic Bézier & SDF `VectorCanvas`.

use std::fs;
use std::path::{Path, PathBuf};

use crate::image::{LayerImage, RgbaImage};
use crate::math::{Affine2D, Color, DEG_TO_RAD, Vec2, point_segment_distance};
use crate::vector::{BezierPath, Brush, PaintBlend, Stroke, VectorCanvas};

/// Maximum XML element nesting depth to guard against malicious inputs.
const MAX_XML_DEPTH: usize = 64;
/// Maximum number of XML nodes parsed from a single SVG document.
const MAX_XML_NODES: usize = 32_768;
/// Maximum raster canvas dimension in pixels.
const MAX_CANVAS_DIM: u32 = 4096;

/// Configuration for SVG rasterization into riggable transparent RGBA layers.
#[derive(Debug, Clone)]
pub struct SvgImportConfig {
    /// Maximum output canvas dimension (preserves `viewBox` aspect ratio). Default: `512`.
    pub max_size: u32,
    /// Tessellation subdivisions per cubic/quadratic Bézier curve segment. Default: `16`.
    pub curve_steps: usize,
}

impl Default for SvgImportConfig {
    fn default() -> Self {
        Self {
            max_size: 512,
            curve_steps: 16,
        }
    }
}

/// Rasterized layered SVG document ready for PNG export, `auto-rig`, or direct `compile_dsl`.
#[derive(Debug, Clone)]
pub struct SvgDocument {
    pub width: u32,
    pub height: u32,
    pub layers: Vec<LayerImage>,
}

// ============================================================================
// Minimal Zero-Dep XML DOM Parser (Zero-Panic)
// ============================================================================

#[derive(Debug, Clone, Default)]
struct SmallAttrMap(Vec<(String, String)>);

impl SmallAttrMap {
    fn new() -> Self {
        Self(Vec::new())
    }
    fn insert(&mut self, k: String, v: String) {
        if let Some((_, val)) = self.0.iter_mut().find(|(ek, _)| *ek == k) {
            *val = v;
        } else {
            self.0.push((k, v));
        }
    }
    fn get(&self, k: &str) -> Option<&String> {
        self.0.iter().find(|(ek, _)| ek == k).map(|(_, v)| v)
    }
}

#[derive(Debug, Clone)]
struct XmlNode {
    tag: String,
    attrs: SmallAttrMap,
    children: Vec<XmlNode>,
}

struct XmlCursor<'a> {
    bytes: &'a [u8],
    src: &'a str,
    pos: usize,
    node_count: usize,
}

impl<'a> XmlCursor<'a> {
    fn new(src: &'a str) -> Self {
        Self {
            bytes: src.as_bytes(),
            src,
            pos: 0,
            node_count: 0,
        }
    }

    fn skip_ws(&mut self) {
        while let Some(&b) = self.bytes.get(self.pos) {
            if b.is_ascii_whitespace() {
                self.pos += 1;
            } else {
                break;
            }
        }
    }

    fn starts_with(&self, pat: &[u8]) -> bool {
        self.bytes
            .get(self.pos..self.pos.saturating_add(pat.len()))
            == Some(pat)
    }

    fn skip_to(&mut self, pat: &[u8]) {
        if pat.is_empty() {
            return;
        }
        while self.pos + pat.len() <= self.bytes.len() {
            if self.starts_with(pat) {
                self.pos += pat.len();
                return;
            }
            self.pos += 1;
        }
        self.pos = self.bytes.len();
    }

    fn skip_trivia(&mut self) {
        loop {
            self.skip_ws();
            if self.starts_with(b"<!--") {
                self.pos += 4;
                self.skip_to(b"-->");
            } else if self.starts_with(b"<?") {
                self.pos += 2;
                self.skip_to(b"?>");
            } else if self.starts_with(b"<![CDATA[") {
                self.pos += 9;
                self.skip_to(b"]]>");
            } else if self.starts_with(b"<!") {
                self.pos += 2;
                let mut depth = 1usize;
                while let Some(&b) = self.bytes.get(self.pos) {
                    self.pos += 1;
                    if b == b'<' {
                        depth += 1;
                    } else if b == b'>' {
                        depth = depth.saturating_sub(1);
                        if depth == 0 {
                            break;
                        }
                    }
                }
            } else {
                break;
            }
        }
    }

    fn read_name(&mut self) -> &'a str {
        let start = self.pos;
        while let Some(&b) = self.bytes.get(self.pos) {
            if b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b':' | b'.') {
                self.pos += 1;
            } else {
                break;
            }
        }
        self.src.get(start..self.pos).unwrap_or("")
    }

    fn read_attr_value(&mut self) -> String {
        self.skip_ws();
        let Some(&quote) = self.bytes.get(self.pos) else {
            return String::new();
        };
        if quote == b'"' || quote == b'\'' {
            self.pos += 1;
            let start = self.pos;
            while let Some(&b) = self.bytes.get(self.pos) {
                if b == quote {
                    let raw = self.src.get(start..self.pos).unwrap_or("");
                    self.pos += 1;
                    return decode_xml_entities(raw);
                }
                self.pos += 1;
            }
            decode_xml_entities(self.src.get(start..self.pos).unwrap_or(""))
        } else {
            let start = self.pos;
            while let Some(&b) = self.bytes.get(self.pos) {
                if b.is_ascii_whitespace() || b == b'>' || b == b'/' {
                    break;
                }
                self.pos += 1;
            }
            decode_xml_entities(self.src.get(start..self.pos).unwrap_or(""))
        }
    }

    fn parse_element(&mut self, depth: usize) -> Option<XmlNode> {
        if depth > MAX_XML_DEPTH || self.node_count >= MAX_XML_NODES {
            return None;
        }
        self.skip_trivia();
        if self.bytes.get(self.pos) != Some(&b'<') {
            return None;
        }
        if self.starts_with(b"</") {
            return None;
        }
        self.pos += 1; // '<'
        let raw_tag = self.read_name();
        if raw_tag.is_empty() {
            self.skip_to(b">");
            return None;
        }
        // Strip optional XML namespace prefix (e.g. `svg:path` -> `path`)
        let tag = raw_tag
            .rsplit(':')
            .next()
            .unwrap_or(raw_tag)
            .to_ascii_lowercase();
        self.node_count += 1;

        let mut attrs = SmallAttrMap::new();
        let mut self_closing = false;
        while self.pos < self.bytes.len() {
            self.skip_ws();
            if self.starts_with(b"/>") {
                self.pos += 2;
                self_closing = true;
                break;
            }
            if self.bytes.get(self.pos) == Some(&b'>') {
                self.pos += 1;
                break;
            }
            let attr_name = self.read_name();
            if attr_name.is_empty() {
                self.pos += 1;
                continue;
            }
            self.skip_ws();
            let val = if self.bytes.get(self.pos) == Some(&b'=') {
                self.pos += 1;
                self.read_attr_value()
            } else {
                String::new()
            };
            attrs.insert(attr_name.to_ascii_lowercase(), val);
        }

        let mut children = Vec::new();
        if !self_closing {
            while self.pos < self.bytes.len() {
                self.skip_trivia();
                if self.pos >= self.bytes.len() {
                    break;
                }
                if self.starts_with(b"</") {
                    self.pos += 2;
                    let _ = self.read_name();
                    self.skip_to(b">");
                    break;
                }
                if self.bytes.get(self.pos) == Some(&b'<') {
                    let before = self.pos;
                    if let Some(child) = self.parse_element(depth + 1) {
                        children.push(child);
                    } else if self.pos == before {
                        // Guarantee forward progress on malformed markup
                        self.pos += 1;
                    }
                } else {
                    // Skip text content until next '<'
                    while let Some(&b) = self.bytes.get(self.pos) {
                        if b == b'<' {
                            break;
                        }
                        self.pos += 1;
                    }
                }
            }
        }

        Some(XmlNode {
            tag,
            attrs,
            children,
        })
    }
}

fn decode_xml_entities(s: &str) -> String {
    if !s.contains('&') {
        return s.to_string();
    }
    s.replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&amp;", "&")
}

fn find_svg_root(svg_text: &str) -> Option<XmlNode> {
    let mut cur = XmlCursor::new(svg_text);
    while cur.pos < cur.bytes.len() {
        cur.skip_trivia();
        if cur.pos >= cur.bytes.len() {
            break;
        }
        if cur.bytes.get(cur.pos) == Some(&b'<') && !cur.starts_with(b"</") {
            let before = cur.pos;
            if let Some(node) = cur.parse_element(0) {
                if node.tag == "svg" {
                    return Some(node);
                }
                if let Some(found) = find_svg_in_tree(&node) {
                    return Some(found);
                }
            } else if cur.pos == before {
                cur.pos += 1;
            }
        } else {
            cur.pos += 1;
        }
    }
    None
}

fn find_svg_in_tree(node: &XmlNode) -> Option<XmlNode> {
    if node.tag == "svg" {
        return Some(node.clone());
    }
    for ch in &node.children {
        if let Some(found) = find_svg_in_tree(ch) {
            return Some(found);
        }
    }
    None
}

// ============================================================================
// SVG Attributes: Numbers, Colors, Inline Style & Transforms
// ============================================================================

fn parse_f32_len(s: &str) -> Option<f32> {
    let t = s.trim();
    if t.is_empty() {
        return None;
    }
    let stripped = t
        .trim_end_matches("px")
        .trim_end_matches("pt")
        .trim_end_matches("mm")
        .trim_end_matches("cm")
        .trim_end_matches("em")
        .trim();
    let v: f32 = stripped.parse().ok()?;
    if v.is_finite() { Some(v) } else { None }
}

fn parse_number_list(s: &str) -> Vec<f32> {
    let mut out = Vec::new();
    let bytes = s.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        // Skip delimiters
        while let Some(&b) = bytes.get(i) {
            if b.is_ascii_whitespace() || b == b',' || b == b';' {
                i += 1;
            } else {
                break;
            }
        }
        if i >= bytes.len() {
            break;
        }
        if let Some((val, next)) = scan_svg_number(s, i) {
            out.push(val);
            i = next;
        } else {
            i += 1;
        }
    }
    out
}

/// Scan a single SVG floating-point number starting at `start`, handling chained signs (`10-20`),
/// chained decimal dots (`.5.5`), and scientific notation (`1.2e-3`).
fn scan_svg_number(s: &str, start: usize) -> Option<(f32, usize)> {
    let bytes = s.as_bytes();
    let mut i = start;
    if matches!(bytes.get(i), Some(b'+' | b'-')) {
        i += 1;
    }
    let mut has_digit = false;
    while let Some(&b) = bytes.get(i) {
        if b.is_ascii_digit() {
            has_digit = true;
            i += 1;
        } else {
            break;
        }
    }
    if bytes.get(i) == Some(&b'.') {
        i += 1;
        while let Some(&b) = bytes.get(i) {
            if b.is_ascii_digit() {
                has_digit = true;
                i += 1;
            } else {
                break;
            }
        }
    }
    if !has_digit {
        return None;
    }
    if matches!(bytes.get(i), Some(b'e' | b'E')) {
        let exp_start = i;
        i += 1;
        if matches!(bytes.get(i), Some(b'+' | b'-')) {
            i += 1;
        }
        let mut exp_digits = false;
        while let Some(&b) = bytes.get(i) {
            if b.is_ascii_digit() {
                exp_digits = true;
                i += 1;
            } else {
                break;
            }
        }
        if !exp_digits {
            i = exp_start;
        }
    }
    let slice = s.get(start..i)?;
    let val: f32 = slice.parse().ok()?;
    if val.is_finite() { Some((val, i)) } else { None }
}

fn parse_svg_color(raw: &str) -> Option<Option<Color>> {
    let s = raw.trim().to_ascii_lowercase();
    if s.is_empty() {
        return None;
    }
    if s == "none" || s == "transparent" {
        return Some(None);
    }
    if let Some(hex) = s.strip_prefix('#') {
        let bytes = hex.as_bytes();
        let hex_u8 = |b: u8| -> Option<u8> {
            match b {
                b'0'..=b'9' => Some(b - b'0'),
                b'a'..=b'f' => Some(b - b'a' + 10),
                _ => None,
            }
        };
        let pair = |hi: u8, lo: u8| -> Option<u8> { Some((hex_u8(hi)? << 4) | hex_u8(lo)?) };
        return match bytes.len() {
            3 => {
                let r = hex_u8(bytes[0])? * 17;
                let g = hex_u8(bytes[1])? * 17;
                let b = hex_u8(bytes[2])? * 17;
                Some(Some(Color::from_rgba8(r, g, b, 255)))
            }
            4 => {
                let r = hex_u8(bytes[0])? * 17;
                let g = hex_u8(bytes[1])? * 17;
                let b = hex_u8(bytes[2])? * 17;
                let a = hex_u8(bytes[3])? * 17;
                Some(Some(Color::from_rgba8(r, g, b, a)))
            }
            6 => {
                let r = pair(bytes[0], bytes[1])?;
                let g = pair(bytes[2], bytes[3])?;
                let b = pair(bytes[4], bytes[5])?;
                Some(Some(Color::from_rgba8(r, g, b, 255)))
            }
            8 => {
                let r = pair(bytes[0], bytes[1])?;
                let g = pair(bytes[2], bytes[3])?;
                let b = pair(bytes[4], bytes[5])?;
                let a = pair(bytes[6], bytes[7])?;
                Some(Some(Color::from_rgba8(r, g, b, a)))
            }
            _ => None,
        };
    }
    if let Some(inner) = s
        .strip_prefix("rgba(")
        .or_else(|| s.strip_prefix("rgb("))
        .and_then(|rest| rest.strip_suffix(')'))
    {
        let parts: Vec<&str> = inner
            .split([',', ' ', '/'])
            .filter(|t| !t.is_empty())
            .collect();
        if parts.len() >= 3 {
            let parse_ch = |tok: &str| -> Option<f32> {
                let t = tok.trim();
                if let Some(pct) = t.strip_suffix('%') {
                    let v: f32 = pct.parse().ok()?;
                    v.is_finite().then_some((v / 100.0).clamp(0.0, 1.0))
                } else {
                    let v: f32 = t.parse().ok()?;
                    v.is_finite().then_some((v / 255.0).clamp(0.0, 1.0))
                }
            };
            let r = parse_ch(parts[0])?;
            let g = parse_ch(parts[1])?;
            let b = parse_ch(parts[2])?;
            let a = if let Some(&pa) = parts.get(3) {
                let t = pa.trim();
                if let Some(pct) = t.strip_suffix('%') {
                    pct.parse::<f32>()
                        .ok()
                        .filter(|v| v.is_finite())
                        .map_or(1.0, |v| (v / 100.0).clamp(0.0, 1.0))
                } else {
                    t.parse::<f32>()
                        .ok()
                        .filter(|v| v.is_finite())
                        .map_or(1.0, |v| v.clamp(0.0, 1.0))
                }
            } else {
                1.0
            };
            return Some(Some(Color::new(r, g, b, a)));
        }
        return None;
    }

    let named = match s.as_str() {
        "black" => Some((0, 0, 0)),
        "white" => Some((255, 255, 255)),
        "red" => Some((255, 0, 0)),
        "green" => Some((0, 128, 0)),
        "lime" => Some((0, 255, 0)),
        "blue" => Some((0, 0, 255)),
        "yellow" => Some((255, 255, 0)),
        "cyan" | "aqua" => Some((0, 255, 255)),
        "magenta" | "fuchsia" => Some((255, 0, 255)),
        "gray" | "grey" => Some((128, 128, 128)),
        "silver" => Some((192, 192, 192)),
        "orange" => Some((255, 165, 0)),
        "purple" => Some((128, 0, 128)),
        "pink" => Some((255, 192, 203)),
        "brown" => Some((165, 42, 42)),
        "gold" => Some((255, 215, 0)),
        "navy" => Some((0, 0, 128)),
        "teal" => Some((0, 128, 128)),
        "maroon" => Some((128, 0, 0)),
        "olive" => Some((128, 128, 0)),
        _ => None,
    };
    named.map(|(r, g, b)| Some(Color::from_rgba8(r, g, b, 255)))
}

fn parse_inline_style(style: &str) -> SmallAttrMap {
    let mut map = SmallAttrMap::new();
    for decl in style.split(';') {
        if let Some((k, v)) = decl.split_once(':') {
            let key = k.trim().to_ascii_lowercase();
            let val = v.trim().to_string();
            if !key.is_empty() && !val.is_empty() {
                map.insert(key, val);
            }
        }
    }
    map
}

fn parse_svg_transform(raw: &str) -> Affine2D {
    let mut acc = Affine2D::IDENTITY;
    let mut rest = raw.trim();
    while !rest.is_empty() {
        let Some(open) = rest.find('(') else { break };
        let fn_name = rest[..open]
            .trim_start_matches(|c: char| c.is_ascii_whitespace() || c == ',')
            .trim()
            .to_ascii_lowercase();
        let after_open = &rest[open + 1..];
        let Some(close) = after_open.find(')') else { break };
        let args = parse_number_list(&after_open[..close]);
        let m = match fn_name.as_str() {
            "translate" => {
                let tx = args.first().copied().unwrap_or(0.0);
                let ty = args.get(1).copied().unwrap_or(0.0);
                Affine2D::new(1.0, 0.0, 0.0, 1.0, tx, ty)
            }
            "scale" => {
                let sx = args.first().copied().unwrap_or(1.0);
                let sy = args.get(1).copied().unwrap_or(sx);
                Affine2D::new(sx, 0.0, 0.0, sy, 0.0, 0.0)
            }
            "rotate" => {
                let deg = args.first().copied().unwrap_or(0.0);
                let (s, c) = (deg * DEG_TO_RAD).sin_cos();
                let rot = Affine2D::new(c, -s, s, c, 0.0, 0.0);
                if args.len() >= 3 {
                    let cx = args[1];
                    let cy = args[2];
                    let t1 = Affine2D::new(1.0, 0.0, 0.0, 1.0, cx, cy);
                    let t2 = Affine2D::new(1.0, 0.0, 0.0, 1.0, -cx, -cy);
                    t1.mul_affine(rot).mul_affine(t2)
                } else {
                    rot
                }
            }
            "skewx" => {
                let deg = args.first().copied().unwrap_or(0.0);
                Affine2D::new(1.0, (deg * DEG_TO_RAD).tan(), 0.0, 1.0, 0.0, 0.0)
            }
            "skewy" => {
                let deg = args.first().copied().unwrap_or(0.0);
                Affine2D::new(1.0, 0.0, (deg * DEG_TO_RAD).tan(), 1.0, 0.0, 0.0)
            }
            "matrix" if args.len() >= 6 => {
                // SVG matrix(a, b, c, d, e, f) maps (x,y) -> (a*x + c*y + e, b*x + d*y + f)
                Affine2D::new(args[0], args[2], args[1], args[3], args[4], args[5])
            }
            _ => Affine2D::IDENTITY,
        };
        acc = acc.mul_affine(m);
        rest = after_open[close + 1..].trim();
    }
    acc
}

/// Inherited SVG paint & transform state while walking down `<g>` groups.
#[derive(Debug, Clone)]
struct PaintState {
    transform: Affine2D,
    fill: Option<Color>,
    stroke: Option<Color>,
    stroke_width: f32,
    opacity: f32,
    fill_opacity: f32,
    stroke_opacity: f32,
    visible: bool,
}

impl PaintState {
    fn root(view_xform: Affine2D) -> Self {
        Self {
            transform: view_xform,
            fill: Some(Color::from_rgba8(0, 0, 0, 255)),
            stroke: None,
            stroke_width: 1.0,
            opacity: 1.0,
            fill_opacity: 1.0,
            stroke_opacity: 1.0,
            visible: true,
        }
    }

    fn derive(&self, node: &XmlNode) -> Self {
        let mut next = self.clone();
        let style_map = node
            .attrs
            .get("style")
            .map(|s| parse_inline_style(s))
            .unwrap_or_default();
        let get_prop = |k: &str| -> Option<&str> {
            style_map
                .get(k)
                .or_else(|| node.attrs.get(k))
                .map(String::as_str)
        };

        if let Some(d) = get_prop("display")
            && d.eq_ignore_ascii_case("none")
        {
            next.visible = false;
        }
        if let Some(v) = get_prop("visibility")
            && (v.eq_ignore_ascii_case("hidden") || v.eq_ignore_ascii_case("collapse"))
        {
            next.visible = false;
        }
        if let Some(tf) = node.attrs.get("transform") {
            let local = parse_svg_transform(tf);
            next.transform = self.transform.mul_affine(local);
        }
        if let Some(fill_str) = get_prop("fill")
            && let Some(parsed) = parse_svg_color(fill_str)
        {
            next.fill = parsed;
        }
        if let Some(stroke_str) = get_prop("stroke")
            && let Some(parsed) = parse_svg_color(stroke_str)
        {
            next.stroke = parsed;
        }
        if let Some(sw) = get_prop("stroke-width").and_then(parse_f32_len) {
            next.stroke_width = sw.max(0.0);
        }
        if let Some(op) = get_prop("opacity").and_then(parse_f32_len) {
            next.opacity = (next.opacity * op.clamp(0.0, 1.0)).clamp(0.0, 1.0);
        }
        if let Some(fo) = get_prop("fill-opacity").and_then(parse_f32_len) {
            next.fill_opacity = fo.clamp(0.0, 1.0);
        }
        if let Some(so) = get_prop("stroke-opacity").and_then(parse_f32_len) {
            next.stroke_opacity = so.clamp(0.0, 1.0);
        }
        next
    }

    fn effective_fill(&self) -> Option<Color> {
        let c = self.fill?;
        let a = (c.a * self.opacity * self.fill_opacity).clamp(0.0, 1.0);
        (a > 1e-4).then_some(Color::new(c.r, c.g, c.b, a))
    }

    fn effective_stroke(&self) -> Option<Stroke> {
        let c = self.stroke?;
        let a = (c.a * self.opacity * self.stroke_opacity).clamp(0.0, 1.0);
        if a <= 1e-4 || self.stroke_width <= 1e-4 {
            return None;
        }
        let sx = Vec2::new(self.transform.a, self.transform.c).length();
        let sy = Vec2::new(self.transform.b, self.transform.d).length();
        let avg_scale = ((sx + sy) * 0.5).max(1e-3);
        let w = (self.stroke_width * avg_scale).clamp(0.5, 256.0);
        Some(Stroke::new(w, Color::new(c.r, c.g, c.b, a)))
    }
}

// ============================================================================
// SVG Path `d="..."` Parser & Shape Tessellation
// ============================================================================

struct Subpath {
    pts: Vec<Vec2>,
    closed: bool,
}

fn parse_svg_path_d(d: &str, curve_steps: usize) -> Vec<Subpath> {
    let bytes = d.as_bytes();
    let mut i = 0usize;
    let mut subpaths: Vec<Subpath> = Vec::new();
    let mut cur_path: Option<BezierPath> = None;
    let mut cur_pt = Vec2::ZERO;
    let mut start_pt = Vec2::ZERO;
    let mut last_ctrl_cubic: Option<Vec2> = None;
    let mut last_ctrl_quad: Option<Vec2> = None;
    let mut cmd: u8 = 0;

    let skip_sep = |idx: &mut usize| {
        while let Some(&b) = bytes.get(*idx) {
            if b.is_ascii_whitespace() || b == b',' {
                *idx += 1;
            } else {
                break;
            }
        }
    };

    let next_num = |idx: &mut usize| -> Option<f32> {
        skip_sep(idx);
        let (v, next) = scan_svg_number(d, *idx)?;
        *idx = next;
        Some(v)
    };

    let flush_open = |cur: &mut Option<BezierPath>, out: &mut Vec<Subpath>| {
        if let Some(bp) = cur.take() {
            let pts = bp.open();
            if pts.len() >= 2 {
                out.push(Subpath { pts, closed: false });
            }
        }
    };

    while i < bytes.len() {
        skip_sep(&mut i);
        let Some(&b) = bytes.get(i) else { break };
        if b.is_ascii_alphabetic() {
            cmd = b;
            i += 1;
        } else if cmd == 0 {
            i += 1;
            continue;
        }

        let before = i;
        match cmd {
            b'M' | b'm' => {
                let (Some(x), Some(y)) = (next_num(&mut i), next_num(&mut i)) else {
                    break;
                };
                flush_open(&mut cur_path, &mut subpaths);
                let p = if cmd == b'm' {
                    cur_pt + Vec2::new(x, y)
                } else {
                    Vec2::new(x, y)
                };
                cur_pt = p;
                start_pt = p;
                cur_path = Some(BezierPath::new().move_to(p));
                last_ctrl_cubic = None;
                last_ctrl_quad = None;
                // Per SVG spec, subsequent coordinate pairs after M/m are implicit L/l
                cmd = if cmd == b'm' { b'l' } else { b'L' };
            }
            b'L' | b'l' => {
                let (Some(x), Some(y)) = (next_num(&mut i), next_num(&mut i)) else {
                    break;
                };
                let p = if cmd == b'l' {
                    cur_pt + Vec2::new(x, y)
                } else {
                    Vec2::new(x, y)
                };
                cur_pt = p;
                let bp = cur_path
                    .take()
                    .unwrap_or_else(|| BezierPath::new().move_to(start_pt));
                cur_path = Some(bp.line_to(p));
                last_ctrl_cubic = None;
                last_ctrl_quad = None;
            }
            b'H' | b'h' => {
                let Some(x) = next_num(&mut i) else { break };
                let p = if cmd == b'h' {
                    Vec2::new(cur_pt.x + x, cur_pt.y)
                } else {
                    Vec2::new(x, cur_pt.y)
                };
                cur_pt = p;
                let bp = cur_path
                    .take()
                    .unwrap_or_else(|| BezierPath::new().move_to(start_pt));
                cur_path = Some(bp.line_to(p));
                last_ctrl_cubic = None;
                last_ctrl_quad = None;
            }
            b'V' | b'v' => {
                let Some(y) = next_num(&mut i) else { break };
                let p = if cmd == b'v' {
                    Vec2::new(cur_pt.x, cur_pt.y + y)
                } else {
                    Vec2::new(cur_pt.x, y)
                };
                cur_pt = p;
                let bp = cur_path
                    .take()
                    .unwrap_or_else(|| BezierPath::new().move_to(start_pt));
                cur_path = Some(bp.line_to(p));
                last_ctrl_cubic = None;
                last_ctrl_quad = None;
            }
            b'C' | b'c' => {
                let (Some(x1), Some(y1), Some(x2), Some(y2), Some(x), Some(y)) = (
                    next_num(&mut i),
                    next_num(&mut i),
                    next_num(&mut i),
                    next_num(&mut i),
                    next_num(&mut i),
                    next_num(&mut i),
                ) else {
                    break;
                };
                let (c1, c2, end) = if cmd == b'c' {
                    (
                        cur_pt + Vec2::new(x1, y1),
                        cur_pt + Vec2::new(x2, y2),
                        cur_pt + Vec2::new(x, y),
                    )
                } else {
                    (Vec2::new(x1, y1), Vec2::new(x2, y2), Vec2::new(x, y))
                };
                let bp = cur_path
                    .take()
                    .unwrap_or_else(|| BezierPath::new().move_to(cur_pt));
                cur_path = Some(bp.cubic_to(c1, c2, end, curve_steps));
                last_ctrl_cubic = Some(c2);
                last_ctrl_quad = None;
                cur_pt = end;
            }
            b'S' | b's' => {
                let (Some(x2), Some(y2), Some(x), Some(y)) = (
                    next_num(&mut i),
                    next_num(&mut i),
                    next_num(&mut i),
                    next_num(&mut i),
                ) else {
                    break;
                };
                let c1 = last_ctrl_cubic.map_or(cur_pt, |prev| cur_pt * 2.0 - prev);
                let (c2, end) = if cmd == b's' {
                    (cur_pt + Vec2::new(x2, y2), cur_pt + Vec2::new(x, y))
                } else {
                    (Vec2::new(x2, y2), Vec2::new(x, y))
                };
                let bp = cur_path
                    .take()
                    .unwrap_or_else(|| BezierPath::new().move_to(cur_pt));
                cur_path = Some(bp.cubic_to(c1, c2, end, curve_steps));
                last_ctrl_cubic = Some(c2);
                last_ctrl_quad = None;
                cur_pt = end;
            }
            b'Q' | b'q' => {
                let (Some(x1), Some(y1), Some(x), Some(y)) = (
                    next_num(&mut i),
                    next_num(&mut i),
                    next_num(&mut i),
                    next_num(&mut i),
                ) else {
                    break;
                };
                let (ctrl, end) = if cmd == b'q' {
                    (cur_pt + Vec2::new(x1, y1), cur_pt + Vec2::new(x, y))
                } else {
                    (Vec2::new(x1, y1), Vec2::new(x, y))
                };
                let bp = cur_path
                    .take()
                    .unwrap_or_else(|| BezierPath::new().move_to(cur_pt));
                cur_path = Some(bp.quad_to(ctrl, end, curve_steps));
                last_ctrl_quad = Some(ctrl);
                last_ctrl_cubic = None;
                cur_pt = end;
            }
            b'T' | b't' => {
                let (Some(x), Some(y)) = (next_num(&mut i), next_num(&mut i)) else {
                    break;
                };
                let ctrl = last_ctrl_quad.map_or(cur_pt, |prev| cur_pt * 2.0 - prev);
                let end = if cmd == b't' {
                    cur_pt + Vec2::new(x, y)
                } else {
                    Vec2::new(x, y)
                };
                let bp = cur_path
                    .take()
                    .unwrap_or_else(|| BezierPath::new().move_to(cur_pt));
                cur_path = Some(bp.quad_to(ctrl, end, curve_steps));
                last_ctrl_quad = Some(ctrl);
                last_ctrl_cubic = None;
                cur_pt = end;
            }
            b'A' | b'a' => {
                // Consume 7 arc parameters safely and connect to endpoint so real-world SVGs never break.
                let (Some(_rx), Some(_ry), Some(_rot), Some(_la), Some(_sw), Some(x), Some(y)) = (
                    next_num(&mut i),
                    next_num(&mut i),
                    next_num(&mut i),
                    next_num(&mut i),
                    next_num(&mut i),
                    next_num(&mut i),
                    next_num(&mut i),
                ) else {
                    break;
                };
                let end = if cmd == b'a' {
                    cur_pt + Vec2::new(x, y)
                } else {
                    Vec2::new(x, y)
                };
                let bp = cur_path
                    .take()
                    .unwrap_or_else(|| BezierPath::new().move_to(cur_pt));
                cur_path = Some(bp.line_to(end));
                cur_pt = end;
                last_ctrl_cubic = None;
                last_ctrl_quad = None;
            }
            b'Z' | b'z' => {
                if let Some(bp) = cur_path.take() {
                    let pts = bp.close();
                    if pts.len() >= 3 {
                        subpaths.push(Subpath { pts, closed: true });
                    }
                }
                cur_pt = start_pt;
                last_ctrl_cubic = None;
                last_ctrl_quad = None;
                cmd = 0;
            }
            _ => {
                cmd = 0;
            }
        }
        if i == before && !matches!(cmd, b'Z' | b'z' | 0) {
            i += 1;
        }
    }
    flush_open(&mut cur_path, &mut subpaths);
    subpaths
}

fn tessellate_ellipse(cx: f32, cy: f32, rx: f32, ry: f32, segs: usize) -> Vec<Vec2> {
    let n = segs.clamp(12, 96);
    let mut pts = Vec::with_capacity(n);
    for i in 0..n {
        let a = std::f32::consts::TAU * (i as f32 / n as f32);
        let (s, c) = a.sin_cos();
        pts.push(Vec2::new(cx + rx * c, cy + ry * s));
    }
    pts
}

fn tessellate_rect(x: f32, y: f32, w: f32, h: f32, rx: f32, ry: f32, curve_steps: usize) -> Vec<Vec2> {
    if rx <= 1e-3 && ry <= 1e-3 {
        return vec![
            Vec2::new(x, y),
            Vec2::new(x + w, y),
            Vec2::new(x + w, y + h),
            Vec2::new(x, y + h),
        ];
    }
    let rx = rx.min(w * 0.5).max(0.0);
    let ry = ry.min(h * 0.5).max(0.0);
    const K: f32 = 0.552_284_8;
    let kx = rx * K;
    let ky = ry * K;
    let steps = (curve_steps / 2).clamp(4, 12);
    BezierPath::new()
        .move_to(Vec2::new(x + rx, y))
        .line_to(Vec2::new(x + w - rx, y))
        .cubic_to(
            Vec2::new(x + w - rx + kx, y),
            Vec2::new(x + w, y + ry - ky),
            Vec2::new(x + w, y + ry),
            steps,
        )
        .line_to(Vec2::new(x + w, y + h - ry))
        .cubic_to(
            Vec2::new(x + w, y + h - ry + ky),
            Vec2::new(x + w - rx + kx, y + h),
            Vec2::new(x + w - rx, y + h),
            steps,
        )
        .line_to(Vec2::new(x + rx, y + h))
        .cubic_to(
            Vec2::new(x + rx - kx, y + h),
            Vec2::new(x, y + h - ry + ky),
            Vec2::new(x, y + h - ry),
            steps,
        )
        .line_to(Vec2::new(x, y + ry))
        .cubic_to(
            Vec2::new(x, y + ry - ky),
            Vec2::new(x + rx - kx, y),
            Vec2::new(x + rx, y),
            steps,
        )
        .close()
}

/// Multi-contour even-odd signed distance field for compound SVG paths (including holes!).
fn sd_multi_polygon(p: Vec2, contours: &[Vec<Vec2>]) -> f32 {
    let mut min_d = f32::INFINITY;
    let mut inside = false;
    for poly in contours {
        let n = poly.len();
        if n < 3 {
            continue;
        }
        let mut j = n - 1;
        for i in 0..n {
            let a = poly[i];
            let b = poly[j];
            min_d = min_d.min(point_segment_distance(p, a, b));
            if (a.y > p.y) != (b.y > p.y) {
                let x_int = (b.x - a.x) * (p.y - a.y) / (b.y - a.y) + a.x;
                if p.x < x_int {
                    inside = !inside;
                }
            }
            j = i;
        }
    }
    if inside { -min_d } else { min_d }
}

fn paint_subpaths(canvas: &mut VectorCanvas, subpaths: &[Subpath], state: &PaintState) {
    let fill = state.effective_fill();
    let stroke = state.effective_stroke();
    if fill.is_none() && stroke.is_none() {
        return;
    }

    let mut fill_contours: Vec<Vec<Vec2>> = Vec::new();
    let mut open_strokes: Vec<Vec<Vec2>> = Vec::new();
    let mut closed_strokes: Vec<Vec<Vec2>> = Vec::new();

    for sp in subpaths {
        let transformed: Vec<Vec2> = sp
            .pts
            .iter()
            .map(|&p| state.transform.transform_point(p))
            .filter(|p| p.is_finite())
            .collect();
        if transformed.len() >= 3 && (sp.closed || fill.is_some()) {
            fill_contours.push(transformed.clone());
        }
        if stroke.is_some() {
            if sp.closed && transformed.len() >= 3 {
                closed_strokes.push(transformed);
            } else if transformed.len() >= 2 {
                open_strokes.push(transformed);
            }
        }
    }

    // 1. Fill closed/fillable contours using exact multi-contour SDF
    if let Some(fill_col) = fill
        && !fill_contours.is_empty()
    {
        let mut mn = Vec2::new(f32::INFINITY, f32::INFINITY);
        let mut mx = Vec2::new(f32::NEG_INFINITY, f32::NEG_INFINITY);
        for c in &fill_contours {
            for &p in c {
                mn = mn.min(p);
                mx = mx.max(p);
            }
        }
        if mn.is_finite() && mx.is_finite() {
            let brush = Brush::Solid(fill_col);
            let combined_stroke = if open_strokes.is_empty() && closed_strokes.len() == fill_contours.len() {
                stroke
            } else {
                None
            };
            canvas.paint_sdf_ex(
                |p| sd_multi_polygon(p, &fill_contours),
                Some((mn, mx)),
                0.75,
                Some(&brush),
                combined_stroke,
                false,
                PaintBlend::Normal,
            );
            if combined_stroke.is_some() {
                return;
            }
        }
    }

    // 2. Stroke closed contours (if fill was None or mixed open+closed subpaths)
    if let Some(st) = stroke {
        let half_w = (st.width * 0.5).max(0.4);
        let sbrush = Brush::Solid(st.color);
        for poly in &closed_strokes {
            let mut knots: Vec<(Vec2, f32)> = poly.iter().map(|&p| (p, half_w)).collect();
            if let Some(&first) = poly.first() {
                knots.push((first, half_w));
            }
            canvas.tapered_ribbon_ex(&knots, 0.75, Some(&sbrush), None, false, PaintBlend::Normal);
        }
        for line in &open_strokes {
            let knots: Vec<(Vec2, f32)> = line.iter().map(|&p| (p, half_w)).collect();
            canvas.tapered_ribbon_ex(&knots, 0.75, Some(&sbrush), None, false, PaintBlend::Normal);
        }
    }
}

fn is_non_drawable_container(tag: &str) -> bool {
    matches!(
        tag,
        "defs" | "style" | "metadata" | "title" | "desc" | "clippath" | "mask" | "lineargradient" | "radialgradient" | "filter" | "pattern"
    )
}

fn render_node(node: &XmlNode, parent_state: &PaintState, canvas: &mut VectorCanvas, curve_steps: usize) {
    if is_non_drawable_container(&node.tag) {
        return;
    }
    let state = parent_state.derive(node);
    if !state.visible {
        return;
    }

    match node.tag.as_str() {
        "g" | "svg" | "a" | "switch" => {
            for child in &node.children {
                render_node(child, &state, canvas, curve_steps);
            }
        }
        "path" => {
            if let Some(d) = node.attrs.get("d") {
                let subs = parse_svg_path_d(d, curve_steps);
                paint_subpaths(canvas, &subs, &state);
            }
        }
        "rect" => {
            let x = node.attrs.get("x").and_then(|s| parse_f32_len(s)).unwrap_or(0.0);
            let y = node.attrs.get("y").and_then(|s| parse_f32_len(s)).unwrap_or(0.0);
            let w = node.attrs.get("width").and_then(|s| parse_f32_len(s)).unwrap_or(0.0);
            let h = node.attrs.get("height").and_then(|s| parse_f32_len(s)).unwrap_or(0.0);
            if w > 0.0 && h > 0.0 {
                let rx_opt = node.attrs.get("rx").and_then(|s| parse_f32_len(s));
                let ry_opt = node.attrs.get("ry").and_then(|s| parse_f32_len(s));
                let rx = rx_opt.or(ry_opt).unwrap_or(0.0).max(0.0);
                let ry = ry_opt.or(rx_opt).unwrap_or(0.0).max(0.0);
                let pts = tessellate_rect(x, y, w, h, rx, ry, curve_steps);
                paint_subpaths(canvas, &[Subpath { pts, closed: true }], &state);
            }
        }
        "circle" => {
            let cx = node.attrs.get("cx").and_then(|s| parse_f32_len(s)).unwrap_or(0.0);
            let cy = node.attrs.get("cy").and_then(|s| parse_f32_len(s)).unwrap_or(0.0);
            let r = node.attrs.get("r").and_then(|s| parse_f32_len(s)).unwrap_or(0.0);
            if r > 0.0 {
                let pts = tessellate_ellipse(cx, cy, r, r, (curve_steps * 2).max(24));
                paint_subpaths(canvas, &[Subpath { pts, closed: true }], &state);
            }
        }
        "ellipse" => {
            let cx = node.attrs.get("cx").and_then(|s| parse_f32_len(s)).unwrap_or(0.0);
            let cy = node.attrs.get("cy").and_then(|s| parse_f32_len(s)).unwrap_or(0.0);
            let rx = node.attrs.get("rx").and_then(|s| parse_f32_len(s)).unwrap_or(0.0);
            let ry = node.attrs.get("ry").and_then(|s| parse_f32_len(s)).unwrap_or(0.0);
            if rx > 0.0 && ry > 0.0 {
                let pts = tessellate_ellipse(cx, cy, rx, ry, (curve_steps * 2).max(24));
                paint_subpaths(canvas, &[Subpath { pts, closed: true }], &state);
            }
        }
        "polygon" | "polyline" => {
            if let Some(pts_str) = node.attrs.get("points") {
                let nums = parse_number_list(pts_str);
                let pts: Vec<Vec2> = nums
                    .chunks_exact(2)
                    .map(|c| Vec2::new(c[0], c[1]))
                    .collect();
                let closed = node.tag == "polygon";
                if pts.len() >= if closed { 3 } else { 2 } {
                    paint_subpaths(canvas, &[Subpath { pts, closed }], &state);
                }
            }
        }
        "line" => {
            let x1 = node.attrs.get("x1").and_then(|s| parse_f32_len(s)).unwrap_or(0.0);
            let y1 = node.attrs.get("y1").and_then(|s| parse_f32_len(s)).unwrap_or(0.0);
            let x2 = node.attrs.get("x2").and_then(|s| parse_f32_len(s)).unwrap_or(0.0);
            let y2 = node.attrs.get("y2").and_then(|s| parse_f32_len(s)).unwrap_or(0.0);
            let pts = vec![Vec2::new(x1, y1), Vec2::new(x2, y2)];
            paint_subpaths(canvas, &[Subpath { pts, closed: false }], &state);
        }
        _ => {}
    }
}

fn sanitize_layer_name(raw: &str, fallback_idx: usize, used: &mut Vec<String>) -> String {
    let mut cleaned: String = raw
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' || c == '-' {
                c.to_ascii_lowercase()
            } else {
                '_'
            }
        })
        .collect();
    while cleaned.contains("__") {
        cleaned = cleaned.replace("__", "_");
    }
    let base = cleaned.trim_matches(['_', '-']).to_string();
    let base = if base.is_empty() {
        format!("layer_{fallback_idx:02}")
    } else {
        base
    };
    let mut cand = base.clone();
    let mut n = 2usize;
    while used.contains(&cand) {
        cand = format!("{base}_{n}");
        n += 1;
    }
    used.push(cand.clone());
    cand
}

fn has_visible_pixels(img: &RgbaImage) -> bool {
    img.data.chunks_exact(4).any(|px| px[3] > 2)
}

/// Parse an SVG XML document and rasterize each top-level `<g id="...">` or drawable element
/// into an independent aligned transparent RGBA `LayerImage`.
pub fn import_svg_layers(svg_text: &str, cfg: &SvgImportConfig) -> Result<SvgDocument, String> {
    let root = find_svg_root(svg_text).ok_or("no <svg> root element found in input")?;

    let max_dim = cfg.max_size.clamp(16, MAX_CANVAS_DIM);
    let curve_steps = cfg.curve_steps.clamp(4, 48);

    // Resolve viewBox or width/height
    let (vb_x, vb_y, vb_w, vb_h) = if let Some(vb) = root.attrs.get("viewbox") {
        let nums = parse_number_list(vb);
        if nums.len() >= 4 && nums[2] > 1e-4 && nums[3] > 1e-4 {
            (nums[0], nums[1], nums[2], nums[3])
        } else {
            return Err("invalid SVG viewBox dimensions".into());
        }
    } else {
        let w = root
            .attrs
            .get("width")
            .and_then(|s| parse_f32_len(s))
            .filter(|&v| v > 1e-4)
            .unwrap_or(max_dim as f32);
        let h = root
            .attrs
            .get("height")
            .and_then(|s| parse_f32_len(s))
            .filter(|&v| v > 1e-4)
            .unwrap_or(max_dim as f32);
        (0.0, 0.0, w, h)
    };

    let scale = (max_dim as f32) / vb_w.max(vb_h).max(1e-4);
    let out_w = ((vb_w * scale).round() as u32).clamp(1, MAX_CANVAS_DIM);
    let out_h = ((vb_h * scale).round() as u32).clamp(1, MAX_CANVAS_DIM);
    let sx = out_w as f32 / vb_w;
    let sy = out_h as f32 / vb_h;
    let view_xform = Affine2D::new(sx, 0.0, 0.0, sy, -vb_x * sx, -vb_y * sy);
    let root_state = PaintState::root(view_xform).derive(&root);

    let mut used_names = Vec::new();
    let mut layers = Vec::new();

    for (idx, child) in root.children.iter().enumerate() {
        if is_non_drawable_container(&child.tag) {
            continue;
        }
        let child_state = root_state.derive(child);
        if !child_state.visible {
            continue;
        }
        let raw_name = child
            .attrs
            .get("id")
            .or_else(|| child.attrs.get("data-name"))
            .or_else(|| child.attrs.get("inkscape:label"))
            .map(String::as_str)
            .unwrap_or(&child.tag);

        let mut canvas = VectorCanvas::new(out_w, out_h);
        render_node(child, &root_state, &mut canvas, curve_steps);
        let img = canvas.into_image();
        if has_visible_pixels(&img) {
            let name = sanitize_layer_name(raw_name, idx, &mut used_names);
            layers.push(LayerImage {
                name,
                offset_x: 0,
                offset_y: 0,
                opacity: 1.0,
                visible: true,
                image: img,
            });
        }
    }

    if layers.is_empty() {
        return Err("SVG document produced zero visible vector layers".into());
    }

    Ok(SvgDocument {
        width: out_w,
        height: out_h,
        layers,
    })
}

/// Read an `.svg` file from disk and rasterize its top-level named layers.
pub fn import_svg_file(path: impl AsRef<Path>, cfg: &SvgImportConfig) -> Result<SvgDocument, String> {
    let text = fs::read_to_string(path.as_ref())
        .map_err(|e| format!("read svg '{}': {e}", path.as_ref().display()))?;
    import_svg_layers(&text, cfg)
}

/// Export all rasterized SVG layers to numbered transparent PNGs (`00_<name>.png`, ...) inside `out_dir`.
pub fn export_svg_layers_to_dir(
    doc: &SvgDocument,
    out_dir: impl AsRef<Path>,
) -> Result<Vec<PathBuf>, String> {
    let dir = out_dir.as_ref();
    fs::create_dir_all(dir).map_err(|e| format!("create svg layers dir: {e}"))?;
    let mut paths = Vec::with_capacity(doc.layers.len());
    for (i, layer) in doc.layers.iter().enumerate() {
        let fname = format!("{i:02}_{}.png", layer.name);
        let p = dir.join(fname);
        layer.image.save_png(&p)?;
        paths.push(p);
    }
    Ok(paths)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::autorig::{AutoRigConfig, infer_auto_rig};
    use crate::dsl::{compile_dsl, parse_dsl};

    const SAMPLE_CHARACTER_SVG: &str = r##"<?xml version="1.0" encoding="UTF-8"?>
<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 200 240">
  <defs><style>.unused{fill:red}</style></defs>
  <!-- Background hidden group must be skipped -->
  <g id="hidden_guide" display="none">
    <rect x="0" y="0" width="200" height="240" fill="#ff00ff"/>
  </g>
  <g id="cape" opacity="0.95">
    <path d="M 70 95 L 130 95 Q 150 155 142 215 H 58 Q 50 155 70 95 Z" fill="#8e244d" stroke="#311022" stroke-width="3"/>
  </g>
  <g id="torso" transform="translate(100, 125)">
    <rect x="-26" y="-32" width="52" height="72" rx="10" ry="10" fill="rgb(68, 114, 196)" stroke="#1b2640" stroke-width="2.5"/>
  </g>
  <g id="arm_l" transform="translate(58, 120) rotate(-12)">
    <polygon points="-10,-22 10,-22 12,34 -8,34" fill="#e8be9e" stroke="#4a2e20" stroke-width="2"/>
  </g>
  <g id="arm_r" transform="translate(142, 120) scale(1, 1.05)">
    <path d="M -10 -20 l 20 0 v 52 h -20 z" fill="#e8be9e" stroke="#4a2e20" stroke-width="2"/>
  </g>
  <g id="head">
    <circle cx="100" cy="64" r="26" fill="#f7d5bc" stroke="#533224" stroke-width="2.5"/>
    <ellipse cx="91" cy="63" rx="4" ry="5" fill="#2244aa"/>
    <ellipse cx="109" cy="63" rx="4" ry="5" fill="#2244aa"/>
  </g>
  <g id="hair_front">
    <path d="M 72 60 C 74 30, 126 30, 128 60 c -10 -12, -20 -10, -28 -2 q -14 -8 -28 2 Z" fill="#3a4c8c" stroke="#182040" stroke-width="2"/>
  </g>
</svg>"##;

    #[test]
    fn svg_imports_named_layers_primitives_transforms_and_chains_to_auto_rig() {
        let doc = import_svg_layers(
            SAMPLE_CHARACTER_SVG,
            &SvgImportConfig {
                max_size: 240,
                curve_steps: 12,
            },
        )
        .expect("import svg");

        assert_eq!(doc.width, 200);
        assert_eq!(doc.height, 240);
        let names: Vec<&str> = doc.layers.iter().map(|l| l.name.as_str()).collect();
        assert_eq!(
            names,
            vec!["cape", "torso", "arm_l", "arm_r", "head", "hair_front"]
        );

        // Verify every layer has distinct non-empty opaque pixels in expected regions
        for layer in &doc.layers {
            let opaque = layer.image.data.chunks_exact(4).filter(|p| p[3] > 200).count();
            assert!(opaque > 100, "layer '{}' had too few opaque px: {opaque}", layer.name);
        }

        // Verify head center pixel is warm skin tone from <circle>
        let head = &doc.layers[4].image;
        let center_px = head.get_pixel(100, 64);
        assert!(center_px[3] > 240 && center_px[0] > 200, "head center={center_px:?}");

        // Chain straight into auto-rig -> parse_dsl -> compile_dsl!
        let report = infer_auto_rig(&doc.layers, Some((doc.width, doc.height)), &AutoRigConfig::default())
            .expect("auto-rig from svg layers");
        assert_eq!(report.slot_count, 6);
        assert!(report.physics_chains >= 2, "expected cape + hair physics");
        let spec = parse_dsl(&report.dsl).expect("parse auto-rigged DSL");
        let (rig, atlas) = compile_dsl(&spec, &doc.layers).expect("compile auto-rigged SVG");
        assert_eq!(rig.skeleton.slots.len(), 6);
        assert_eq!(atlas.regions.len(), 6);
    }

    #[test]
    fn svg_corrupt_and_malformed_inputs_never_panic() {
        let deep_open = "<svg viewBox='0 0 100 100'>".to_string()
            + &"<g>".repeat(150)
            + "<circle cx='50' cy='50' r='10'/>"
            + &"</g>".repeat(150)
            + "</svg>";

        let cases = [
            "",
            "not xml at all",
            "<svg></svg>",
            "<svg viewBox='0 0 0 0'><rect width='10' height='10'/></svg>",
            "<svg viewBox='NaN Inf -10 -20'><path d='M NaN Inf L 1e309 0 Z'/></svg>",
            "<svg viewBox='0 0 100 100'><path d='M 10 10 C 1 2 3 Z Q L H V S T A ??? 999999999'/></svg>",
            "<svg><g transform='rotate(abc) scale() matrix(1,2)'><polygon points='1,2,3'/></g>",
            "<svg viewBox='0 0 50 50'><rect x='0' y='0' width='50' height='50' fill='#zzzzzz' stroke='rgb(,,)'/></svg>",
            &deep_open,
        ];

        let cfg = SvgImportConfig {
            max_size: 64,
            curve_steps: 8,
        };
        for c in cases {
            let _ = import_svg_layers(c, &cfg);
        }
    }
}
