//! Compact Texture Atlas Packer (MaxRects Best-Short-Side-Fit) with edge extrusion padding
//! to prevent UV bleeding, plus Spine 4.2 `.atlas` serializer & parser.

use std::path::Path;

use crate::image::{LayerImage, RgbaImage};
use crate::math::Vec2;

/// A single packed sub-texture inside an atlas page.
#[derive(Debug, Clone)]
pub struct AtlasRegion {
    pub name: String,
    /// Position of the trimmed region inside the atlas page (in pixels, top-left origin).
    pub x: u32,
    pub y: u32,
    /// Trimmed region dimensions inside the atlas (before optional 90-deg rotation).
    pub width: u32,
    pub height: u32,
    /// Whether the region is rotated 90° CCW in the atlas page.
    pub rotated: bool,
    /// Original untrimmed image dimensions.
    pub orig_width: u32,
    pub orig_height: u32,
    /// Offset of trimmed region inside original image (from left, top).
    pub offset_x: u32,
    pub offset_y: u32,
    /// Canvas placement offset from source layer (if imported from PSD/multi-layer canvas).
    pub canvas_x: i32,
    pub canvas_y: i32,
}

impl AtlasRegion {
    /// Map a region-normalized UV `(u, v) in [0, 1]` (top-left origin) to atlas page UV `[0, 1]`.
    #[inline]
    pub fn to_atlas_uv(&self, uv: Vec2, atlas_w: u32, atlas_h: u32) -> Vec2 {
        let aw = atlas_w.max(1) as f32;
        let ah = atlas_h.max(1) as f32;
        if !self.rotated {
            Vec2::new(
                (self.x as f32 + uv.x * self.width as f32) / aw,
                (self.y as f32 + uv.y * self.height as f32) / ah,
            )
        } else {
            // 90° CCW rotation in Spine atlas convention:
            // packed width = self.height, packed height = self.width
            let px = self.x as f32 + uv.y * self.height as f32;
            let py = self.y as f32 + (1.0 - uv.x) * self.width as f32;
            Vec2::new(px / aw, py / ah)
        }
    }
}

/// Complete packed single-page texture atlas.
#[derive(Debug, Clone)]
pub struct TextureAtlas {
    pub page_name: String,
    pub image: RgbaImage,
    pub padding: u32,
    pub regions: Vec<AtlasRegion>,
}

impl TextureAtlas {
    pub fn empty(page_name: impl Into<String>) -> Self {
        Self {
            page_name: page_name.into(),
            image: RgbaImage::new(1, 1),
            regions: Vec::new(),
            padding: 0,
        }
    }

    pub fn get_region(&self, name: &str) -> Option<&AtlasRegion> {
        self.regions.iter().find(|r| r.name == name)
    }

    /// Fraction of atlas area occupied by actual trimmed pixel data (0.0..=1.0).
    pub fn fill_ratio(&self) -> f32 {
        let total = (self.image.width as f64) * (self.image.height as f64);
        if total <= 0.0 {
            return 0.0;
        }
        let used: f64 = self
            .regions
            .iter()
            .map(|r| (r.width as f64) * (r.height as f64))
            .sum();
        (used / total) as f32
    }

    /// Format as standard Spine 4.2 `.atlas` text file.
    pub fn to_spine_atlas_text(&self) -> String {
        let mut s = String::with_capacity(self.regions.len() * 120 + 128);
        s.push('\n');
        s.push_str(&self.page_name);
        s.push('\n');
        s.push_str(&format!("size:{},{}\n", self.image.width, self.image.height));
        s.push_str("format:RGBA8888\n");
        s.push_str("filter:Linear,Linear\n");
        s.push_str("pma:false\n");

        for r in &self.regions {
            s.push_str(&r.name);
            s.push('\n');
            if r.rotated {
                s.push_str("rotate:90\n");
            }
            s.push_str(&format!("bounds:{},{},{},{}\n", r.x, r.y, r.width, r.height));
            if r.orig_width != r.width || r.orig_height != r.height || r.offset_x != 0 || r.offset_y != 0 {
                // Spine offset Y is from bottom edge
                let bottom_off = r
                    .orig_height
                    .saturating_sub(r.offset_y + r.height);
                s.push_str(&format!(
                    "offsets:{},{},{},{}\n",
                    r.offset_x, bottom_off, r.orig_width, r.orig_height
                ));
            }
        }
        s
    }

    /// Save `<dir>/<page_name>` PNG and `<dir>/<stem>.atlas`.
    pub fn save(&self, dir: impl AsRef<Path>, atlas_filename: &str) -> Result<(), String> {
        self.save_path(dir.as_ref(), atlas_filename)
    }

    fn save_path(&self, dir: &Path, atlas_filename: &str) -> Result<(), String> {
        std::fs::create_dir_all(dir).map_err(|e| format!("create atlas dir: {e}"))?;
        self.image.save_png(dir.join(&self.page_name))?;
        std::fs::write(dir.join(atlas_filename), self.to_spine_atlas_text())
            .map_err(|e| format!("write .atlas failed: {e}"))
    }

    /// Parse a Spine 4.2 `.atlas` text file and load its companion page PNG from `base_dir`.
    pub fn load_spine_atlas(atlas_path: impl AsRef<Path>) -> Result<Self, String> {
        Self::load_spine_atlas_path(atlas_path.as_ref())
    }

    fn load_spine_atlas_path(path: &Path) -> Result<Self, String> {
        let text = std::fs::read_to_string(path).map_err(|e| format!("read .atlas failed: {e}"))?;
        let base_dir = path.parent().unwrap_or_else(|| Path::new("."));
        Self::parse_spine_atlas(&text, |page_file| RgbaImage::load_png(base_dir.join(page_file)))
    }

    /// Parse a Spine 4.2 `.atlas` text buffer + raw PNG bytes completely in memory (WASM-friendly).
    pub fn from_spine_atlas_memory(text: &str, page_png: &[u8]) -> Result<Self, String> {
        Self::parse_spine_atlas(text, |_| RgbaImage::decode_png(page_png))
    }

    /// Parse Spine 4.2 `.atlas` text given a page loader closure (first page).
    pub fn parse_spine_atlas<F>(text: &str, load_page: F) -> Result<Self, String>
    where
        F: FnMut(&str) -> Result<RgbaImage, String>,
    {
        let mut pages = Self::parse_spine_atlas_pages(text, load_page)?;
        pages
            .drain(..1)
            .next()
            .ok_or_else(|| "empty .atlas file: missing page image name".to_string())
    }

    /// Parse a single- or multi-page Spine 3.8 / 4.2 `.atlas` file given a page loader closure.
    pub fn parse_spine_atlas_pages<F>(text: &str, mut load_page: F) -> Result<Vec<Self>, String>
    where
        F: FnMut(&str) -> Result<RgbaImage, String>,
    {
        let mut pages = Vec::new();
        let mut lines = text.lines().map(str::trim).peekable();

        loop {
            while lines.peek().is_some_and(|l| l.is_empty()) {
                lines.next();
            }
            let Some(page_name) = lines.next().map(str::to_string) else {
                break;
            };

            // Parse page header key:val lines
            while let Some(&l) = lines.peek() {
                if l.is_empty() || !l.contains(':') {
                    break;
                }
                lines.next();
            }

            let image = load_page(&page_name)?;
            let mut regions = Vec::new();

            while let Some(&peek) = lines.peek() {
                // A blank line ends this page and starts the next page block in Spine `.atlas`!
                if peek.is_empty() {
                    lines.next();
                    break;
                }
                let Some(line) = lines.next() else {
                    break;
                };
                let rname = line.to_string();
                let mut x = 0u32;
                let mut y = 0u32;
                let mut w = 0u32;
                let mut h = 0u32;
                let mut rotated = false;
                let mut orig_w = 0u32;
                let mut orig_h = 0u32;
                let mut off_x = 0u32;
                let mut off_y_bot = 0u32;
                let mut has_offsets = false;

                while let Some(&kv) = lines.peek() {
                    if kv.is_empty() || !kv.contains(':') {
                        break;
                    }
                    let Some(kv) = lines.next() else {
                        break;
                    };
                    if let Some((k, v)) = kv.split_once(':') {
                        let k = k.trim();
                        let v = v.trim();
                        match k {
                            "bounds" => {
                                let nums: Vec<u32> = v
                                    .split(',')
                                    .filter_map(|s| s.trim().parse().ok())
                                    .collect();
                                if nums.len() == 4 {
                                    x = nums[0];
                                    y = nums[1];
                                    w = nums[2];
                                    h = nums[3];
                                }
                            }
                            "xy" => {
                                let nums: Vec<u32> = v
                                    .split(',')
                                    .filter_map(|s| s.trim().parse().ok())
                                    .collect();
                                if nums.len() == 2 {
                                    x = nums[0];
                                    y = nums[1];
                                }
                            }
                            "size" => {
                                let nums: Vec<u32> = v
                                    .split(',')
                                    .filter_map(|s| s.trim().parse().ok())
                                    .collect();
                                if nums.len() == 2 {
                                    w = nums[0];
                                    h = nums[1];
                                }
                            }
                            "offsets" => {
                                let nums: Vec<u32> = v
                                    .split(',')
                                    .filter_map(|s| s.trim().parse().ok())
                                    .collect();
                                if nums.len() == 4 {
                                    off_x = nums[0];
                                    off_y_bot = nums[1];
                                    orig_w = nums[2];
                                    orig_h = nums[3];
                                    has_offsets = true;
                                }
                            }
                            "orig" => {
                                let nums: Vec<u32> = v
                                    .split(',')
                                    .filter_map(|s| s.trim().parse().ok())
                                    .collect();
                                if nums.len() == 2 {
                                    orig_w = nums[0];
                                    orig_h = nums[1];
                                    has_offsets = true;
                                }
                            }
                            "offset" => {
                                let nums: Vec<u32> = v
                                    .split(',')
                                    .filter_map(|s| s.trim().parse().ok())
                                    .collect();
                                if nums.len() == 2 {
                                    off_x = nums[0];
                                    off_y_bot = nums[1];
                                    has_offsets = true;
                                }
                            }
                            "rotate" => {
                                rotated = v == "90" || v.eq_ignore_ascii_case("true");
                            }
                            _ => {}
                        }
                    }
                }

                if !has_offsets || orig_w == 0 || orig_h == 0 {
                    orig_w = w;
                    orig_h = h;
                }
                let off_y = orig_h.saturating_sub(off_y_bot + h);
                regions.push(AtlasRegion {
                    name: rname,
                    x,
                    y,
                    width: w,
                    height: h,
                    rotated,
                    orig_width: orig_w,
                    orig_height: orig_h,
                    offset_x: off_x,
                    offset_y: off_y,
                    canvas_x: off_x as i32,
                    canvas_y: off_y as i32,
                });
            }

            pages.push(Self {
                page_name,
                image,
                padding: 2,
                regions,
            });
        }

        if pages.is_empty() {
            return Err("empty .atlas file: missing page image name".into());
        }
        Ok(pages)
    }

    /// Extract a single region's exact RGBA pixels (inverting any 90° CCW packing rotation and
    /// optionally restoring transparent trimmed margins to `orig_width x orig_height`).
    pub fn extract_region_image(&self, region: &AtlasRegion, restore_offsets: bool) -> RgbaImage {
        let (out_w, out_h, dst_ox, dst_oy) = if restore_offsets {
            (
                region.orig_width.max(region.offset_x + region.width).max(1),
                region
                    .orig_height
                    .max(region.offset_y + region.height)
                    .max(1),
                region.offset_x,
                region.offset_y,
            )
        } else {
            (region.width.max(1), region.height.max(1), 0, 0)
        };
        let mut dst = RgbaImage::new(out_w, out_h);
        for sy in 0..region.height {
            for sx in 0..region.width {
                let (ax, ay) = if !region.rotated {
                    (region.x + sx, region.y + sy)
                } else {
                    (region.x + sy, region.y + (region.width - 1 - sx))
                };
                if ax < self.image.width && ay < self.image.height {
                    let px = self.image.get_pixel(ax, ay);
                    dst.set_pixel(dst_ox + sx, dst_oy + sy, px);
                }
            }
        }
        dst
    }
}

/// Metadata record emitted into `manifest.json` by `unpack_atlas_file` / `tendo atlas-unpack`.
#[derive(Debug, Clone)]
pub struct AtlasUnpackEntry {
    pub name: String,
    pub file: String,
    pub page: String,
    pub width: u32,
    pub height: u32,
    pub orig_width: u32,
    pub orig_height: u32,
    pub offset_x: u32,
    pub offset_y: u32,
    pub rotated: bool,
}

/// Summary report returned by `unpack_atlas_file` / `unpack_atlas_pages_to_dir`.
#[derive(Debug, Clone)]
pub struct AtlasUnpackReport {
    pub page_count: usize,
    pub restore_offsets: bool,
    pub entries: Vec<AtlasUnpackEntry>,
}

fn sanitize_region_rel_path(name: &str) -> String {
    let segs: Vec<&str> = name
        .split(['/', '\\'])
        .map(str::trim)
        .filter(|s| !s.is_empty() && *s != "." && *s != "..")
        .collect();
    if segs.is_empty() {
        "region".to_string()
    } else {
        segs.join("/")
    }
}

/// Unpack one or more parsed `TextureAtlas` pages into individual lossless PNGs + `manifest.json`.
pub fn unpack_atlas_pages_to_dir(
    pages: &[TextureAtlas],
    out_dir: impl AsRef<Path>,
    restore_offsets: bool,
) -> Result<AtlasUnpackReport, String> {
    use crate::json::JsonValue;

    let out_dir = out_dir.as_ref();
    std::fs::create_dir_all(out_dir).map_err(|e| format!("create unpack dir: {e}"))?;

    let mut entries = Vec::new();
    let mut used_paths: Vec<(String, usize)> = Vec::new();

    for page in pages {
        for r in &page.regions {
            let base = sanitize_region_rel_path(&r.name);
            let count = if let Some((_, c)) = used_paths.iter_mut().find(|(k, _)| k == &base) {
                let prev = *c;
                *c += 1;
                prev
            } else {
                used_paths.push((base.clone(), 1));
                0
            };
            let rel_png = if count == 0 {
                format!("{base}.png")
            } else {
                format!("{base}_{count}.png")
            };

            let img = page.extract_region_image(r, restore_offsets);
            let out_path = out_dir.join(&rel_png);
            if let Some(parent) = out_path.parent() {
                std::fs::create_dir_all(parent)
                    .map_err(|e| format!("create region subdir: {e}"))?;
            }
            img.save_png(&out_path)?;

            entries.push(AtlasUnpackEntry {
                name: r.name.clone(),
                file: rel_png,
                page: page.page_name.clone(),
                width: img.width,
                height: img.height,
                orig_width: r.orig_width,
                orig_height: r.orig_height,
                offset_x: r.offset_x,
                offset_y: r.offset_y,
                rotated: r.rotated,
            });
        }
    }

    let manifest = JsonValue::obj(vec![
        ("pageCount", JsonValue::int(pages.len() as i64)),
        ("regionCount", JsonValue::int(entries.len() as i64)),
        ("restoreOffsets", JsonValue::Bool(restore_offsets)),
        (
            "regions",
            JsonValue::Array(
                entries
                    .iter()
                    .map(|e| {
                        JsonValue::obj(vec![
                            ("name", JsonValue::String(e.name.clone())),
                            ("file", JsonValue::String(e.file.clone())),
                            ("page", JsonValue::String(e.page.clone())),
                            ("width", JsonValue::int(e.width as i64)),
                            ("height", JsonValue::int(e.height as i64)),
                            ("origWidth", JsonValue::int(e.orig_width as i64)),
                            ("origHeight", JsonValue::int(e.orig_height as i64)),
                            ("offsetX", JsonValue::int(e.offset_x as i64)),
                            ("offsetY", JsonValue::int(e.offset_y as i64)),
                            ("rotated", JsonValue::Bool(e.rotated)),
                        ])
                    })
                    .collect(),
            ),
        ),
    ]);
    std::fs::write(out_dir.join("manifest.json"), manifest.to_json_string(true))
        .map_err(|e| format!("write manifest.json: {e}"))?;

    Ok(AtlasUnpackReport {
        page_count: pages.len(),
        restore_offsets,
        entries,
    })
}

/// Unpack a single- or multi-page Spine `.atlas` file on disk into individual PNG layers + `manifest.json`.
pub fn unpack_atlas_file(
    atlas_path: impl AsRef<Path>,
    out_dir: impl AsRef<Path>,
    restore_offsets: bool,
) -> Result<AtlasUnpackReport, String> {
    let path = atlas_path.as_ref();
    let text = std::fs::read_to_string(path).map_err(|e| format!("read .atlas failed: {e}"))?;
    let base_dir = path.parent().unwrap_or_else(|| Path::new("."));
    let pages = TextureAtlas::parse_spine_atlas_pages(&text, |page_file| {
        RgbaImage::load_png(base_dir.join(page_file))
    })?;
    unpack_atlas_pages_to_dir(&pages, out_dir, restore_offsets)
}

#[derive(Debug, Clone, Copy)]
struct RectU32 {
    x: u32,
    y: u32,
    w: u32,
    h: u32,
}

impl RectU32 {
    fn intersects(&self, o: &RectU32) -> bool {
        self.x < o.x + o.w && self.x + self.w > o.x && self.y < o.y + o.h && self.y + self.h > o.y
    }

    fn contains(&self, o: &RectU32) -> bool {
        o.x >= self.x && o.y >= self.y && o.x + o.w <= self.x + self.w && o.y + o.h <= self.y + self.h
    }
}

struct MaxRectsBin {
    free: Vec<RectU32>,
}

impl MaxRectsBin {
    fn new(w: u32, h: u32) -> Self {
        Self {
            free: vec![RectU32 { x: 0, y: 0, w, h }],
        }
    }

    /// Best-Short-Side-Fit insertion; returns `(x, y, rotated)` if it fits.
    fn insert(&mut self, rw: u32, rh: u32, allow_rotate: bool) -> Option<(u32, u32, bool)> {
        let mut best_rect = RectU32 { x: 0, y: 0, w: 0, h: 0 };
        let mut best_short = u32::MAX;
        let mut best_long = u32::MAX;
        let mut best_rot = false;
        let mut found = false;

        for &f in &self.free {
            if f.w >= rw && f.h >= rh {
                let left_x = f.w - rw;
                let left_y = f.h - rh;
                let short = left_x.min(left_y);
                let long = left_x.max(left_y);
                if short < best_short || (short == best_short && long < best_long) {
                    best_rect = RectU32 { x: f.x, y: f.y, w: rw, h: rh };
                    best_short = short;
                    best_long = long;
                    best_rot = false;
                    found = true;
                }
            }
            if allow_rotate && rw != rh && f.w >= rh && f.h >= rw {
                let left_x = f.w - rh;
                let left_y = f.h - rw;
                let short = left_x.min(left_y);
                let long = left_x.max(left_y);
                if short < best_short || (short == best_short && long < best_long) {
                    best_rect = RectU32 { x: f.x, y: f.y, w: rh, h: rw };
                    best_short = short;
                    best_long = long;
                    best_rot = true;
                    found = true;
                }
            }
        }
        if !found {
            return None;
        }
        self.place(best_rect);
        Some((best_rect.x, best_rect.y, best_rot))
    }

    fn place(&mut self, used: RectU32) {
        let mut i = 0;
        let mut new_rects = Vec::new();
        while i < self.free.len() {
            let f = self.free[i];
            if !f.intersects(&used) {
                i += 1;
                continue;
            }
            self.free.swap_remove(i);
            if used.x > f.x && used.x < f.x + f.w {
                new_rects.push(RectU32 {
                    x: f.x,
                    y: f.y,
                    w: used.x - f.x,
                    h: f.h,
                });
            }
            if used.x + used.w < f.x + f.w {
                new_rects.push(RectU32 {
                    x: used.x + used.w,
                    y: f.y,
                    w: (f.x + f.w) - (used.x + used.w),
                    h: f.h,
                });
            }
            if used.y > f.y && used.y < f.y + f.h {
                new_rects.push(RectU32 {
                    x: f.x,
                    y: f.y,
                    w: f.w,
                    h: used.y - f.y,
                });
            }
            if used.y + used.h < f.y + f.h {
                new_rects.push(RectU32 {
                    x: f.x,
                    y: used.y + used.h,
                    w: f.w,
                    h: (f.y + f.h) - (used.y + used.h),
                });
            }
        }
        self.free.extend(new_rects);
        // Prune redundant free rectangles contained within others
        let mut keep = vec![true; self.free.len()];
        for a in 0..self.free.len() {
            if !keep[a] {
                continue;
            }
            for b in (a + 1)..self.free.len() {
                if !keep[b] {
                    continue;
                }
                if self.free[a].contains(&self.free[b]) {
                    keep[b] = false;
                } else if self.free[b].contains(&self.free[a]) {
                    keep[a] = false;
                    break;
                }
            }
        }
        let mut idx = 0;
        self.free.retain(|_| {
            let k = keep[idx];
            idx += 1;
            k
        });
    }
}

/// Pack layered artwork into a compact texture atlas with edge-extruded anti-bleed padding.
pub fn pack_atlas(
    page_name: impl Into<String>,
    layers: &[LayerImage],
    padding: u32,
    trim: bool,
    allow_rotate: bool,
) -> Result<TextureAtlas, String> {
    let page_name = page_name.into();
    let pad = padding.max(1);

    struct Prep<'a> {
        layer: &'a LayerImage,
        img: RgbaImage,
        off_x: u32,
        off_y: u32,
    }

    let mut preps: Vec<Prep<'_>> = Vec::with_capacity(layers.len());
    let mut total_area = 0u64;
    for l in layers {
        if !l.visible {
            continue;
        }
        let (img, off_x, off_y) = if trim {
            l.image.trim_transparent(2)
        } else {
            (l.image.clone(), 0, 0)
        };
        total_area += ((img.width + pad * 2) as u64) * ((img.height + pad * 2) as u64);
        preps.push(Prep {
            layer: l,
            img,
            off_x,
            off_y,
        });
    }

    // Sort largest area / longest edge first for tighter MaxRects packing
    crate::math::compact_sort_by(&mut preps, |a, b| {
        let sa = (a.img.width.max(a.img.height), a.img.width * a.img.height);
        let sb = (b.img.width.max(b.img.height), b.img.width * b.img.height);
        sb.cmp(&sa)
    });

    // Try progressively larger candidate dimensions (power-of-two and compact rectangles)
    let min_side = (total_area as f64).sqrt().ceil() as u32;
    let mut candidates = Vec::new();
    for pow in 6..=12 {
        let s = 1u32 << pow;
        if s >= min_side / 2 {
            candidates.push((s, s));
            if s <= 2048 {
                candidates.push((s * 2, s));
                candidates.push((s, s * 2));
            }
        }
    }
    crate::math::compact_sort_by(&mut candidates, |&(aw, ah), &(bw, bh)| {
        ((aw as u64) * (ah as u64)).cmp(&((bw as u64) * (bh as u64)))
    });

    type Placement = (usize, u32, u32, bool);
    let mut chosen: Option<(u32, u32, Vec<Placement>)> = None;
    for &(cw, ch) in &candidates {
        let mut bin = MaxRectsBin::new(cw, ch);
        let mut placements = Vec::with_capacity(preps.len());
        let mut ok = true;
        for (i, p) in preps.iter().enumerate() {
            let need_w = p.img.width + pad * 2;
            let need_h = p.img.height + pad * 2;
            if let Some((px, py, rot)) = bin.insert(need_w, need_h, allow_rotate) {
                placements.push((i, px, py, rot));
            } else {
                ok = false;
                break;
            }
        }
        if ok {
            chosen = Some((cw, ch, placements));
            break;
        }
    }

    let (atlas_w, atlas_h, placements) =
        chosen.ok_or_else(|| "layers exceed maximum 4096x4096 single-page atlas".to_string())?;

    // Shrink tight canvas bounds if non-power-of-two yields better compactness? Keep clean multiples of 4!
    let mut max_used_x = 4u32;
    let mut max_used_y = 4u32;
    for &(i, px, py, rot) in &placements {
        let p = &preps[i];
        let bw = if rot { p.img.height } else { p.img.width } + pad * 2;
        let bh = if rot { p.img.width } else { p.img.height } + pad * 2;
        max_used_x = max_used_x.max(px + bw);
        max_used_y = max_used_y.max(py + bh);
    }
    let final_w = ((max_used_x + 3) & !3).min(atlas_w);
    let final_h = ((max_used_y + 3) & !3).min(atlas_h);

    let mut atlas_img = RgbaImage::new(final_w, final_h);
    let mut regions = Vec::with_capacity(placements.len());

    for (i, px, py, rot) in placements {
        let p = &preps[i];
        let inner_x = px + pad;
        let inner_y = py + pad;
        let (pw, ph) = if rot {
            (p.img.height, p.img.width)
        } else {
            (p.img.width, p.img.height)
        };

        // Copy pixels (applying optional 90-deg CCW rotation)
        for sy in 0..p.img.height {
            for sx in 0..p.img.width {
                let rgba = p.img.get_pixel(sx, sy);
                let (dx, dy) = if !rot {
                    (inner_x + sx, inner_y + sy)
                } else {
                    (inner_x + sy, inner_y + (p.img.width - 1 - sx))
                };
                atlas_img.set_pixel(dx, dy, rgba);
            }
        }

        // Extrude border pixels into padding gutter to eliminate bilinear texture bleeding!
        for k in 1..=pad {
            for dx in 0..pw {
                let top = atlas_img.get_pixel(inner_x + dx, inner_y);
                let bot = atlas_img.get_pixel(inner_x + dx, inner_y + ph - 1);
                atlas_img.set_pixel(inner_x + dx, inner_y - k, top);
                atlas_img.set_pixel(inner_x + dx, inner_y + ph - 1 + k, bot);
            }
            for dy in 0..ph {
                let left = atlas_img.get_pixel(inner_x, inner_y + dy);
                let right = atlas_img.get_pixel(inner_x + pw - 1, inner_y + dy);
                atlas_img.set_pixel(inner_x - k, inner_y + dy, left);
                atlas_img.set_pixel(inner_x + pw - 1 + k, inner_y + dy, right);
            }
            // Corners
            let tl = atlas_img.get_pixel(inner_x, inner_y);
            let tr = atlas_img.get_pixel(inner_x + pw - 1, inner_y);
            let bl = atlas_img.get_pixel(inner_x, inner_y + ph - 1);
            let br = atlas_img.get_pixel(inner_x + pw - 1, inner_y + ph - 1);
            for ky in 1..=pad {
                atlas_img.set_pixel(inner_x - k, inner_y - ky, tl);
                atlas_img.set_pixel(inner_x + pw - 1 + k, inner_y - ky, tr);
                atlas_img.set_pixel(inner_x - k, inner_y + ph - 1 + ky, bl);
                atlas_img.set_pixel(inner_x + pw - 1 + k, inner_y + ph - 1 + ky, br);
            }
        }

        regions.push(AtlasRegion {
            name: p.layer.name.clone(),
            x: inner_x,
            y: inner_y,
            width: p.img.width,
            height: p.img.height,
            rotated: rot,
            orig_width: p.layer.image.width,
            orig_height: p.layer.image.height,
            offset_x: p.off_x,
            offset_y: p.off_y,
            canvas_x: p.layer.offset_x + p.off_x as i32,
            canvas_y: p.layer.offset_y + p.off_y as i32,
        });
    }

    Ok(TextureAtlas {
        page_name,
        image: atlas_img,
        padding: pad,
        regions,
    })
}

/// Resample a packed [`TextureAtlas`] page by `factor` (e.g. `0.5` for `@0.5x` mobile LOD or
/// `0.25` for web mini-games) in premultiplied-alpha space and proportionally scale all
/// `.atlas` `size` / `bounds` / `offsets` / `orig` metadata coordinates.
pub fn scale_atlas(atlas: &TextureAtlas, factor: f32) -> Result<TextureAtlas, String> {
    if !factor.is_finite() || factor <= 1e-5 {
        return Err(format!("atlas scale factor must be finite and > 0, got {factor}"));
    }
    let nw = ((atlas.image.width as f32 * factor).round() as u32).max(1);
    let nh = ((atlas.image.height as f32 * factor).round() as u32).max(1);
    let image = atlas.image.resize_premul(nw, nh);

    let mut regions = Vec::with_capacity(atlas.regions.len());
    for r in &atlas.regions {
        let mut x = ((r.x as f32 * factor).round() as u32).min(nw.saturating_sub(1));
        let mut y = ((r.y as f32 * factor).round() as u32).min(nh.saturating_sub(1));
        let mut width = ((r.width as f32 * factor).round() as u32).max(1);
        let mut height = ((r.height as f32 * factor).round() as u32).max(1);
        let (pw, ph) = if r.rotated {
            (height, width)
        } else {
            (width, height)
        };
        if x + pw > nw {
            if pw <= nw {
                x = nw - pw;
            } else if r.rotated {
                height = nw.saturating_sub(x).max(1);
            } else {
                width = nw.saturating_sub(x).max(1);
            }
        }
        if y + ph > nh {
            if ph <= nh {
                y = nh - ph;
            } else if r.rotated {
                width = nh.saturating_sub(y).max(1);
            } else {
                height = nh.saturating_sub(y).max(1);
            }
        }
        let orig_width = ((r.orig_width as f32 * factor).round() as u32).max(width);
        let orig_height = ((r.orig_height as f32 * factor).round() as u32).max(height);
        let offset_x = ((r.offset_x as f32 * factor).round() as u32)
            .min(orig_width.saturating_sub(width));
        let offset_y = ((r.offset_y as f32 * factor).round() as u32)
            .min(orig_height.saturating_sub(height));
        regions.push(AtlasRegion {
            name: r.name.clone(),
            x,
            y,
            width,
            height,
            rotated: r.rotated,
            orig_width,
            orig_height,
            offset_x,
            offset_y,
            canvas_x: (r.canvas_x as f32 * factor).round() as i32,
            canvas_y: (r.canvas_y as f32 * factor).round() as i32,
        });
    }

    Ok(TextureAtlas {
        page_name: atlas.page_name.clone(),
        image,
        padding: (atlas.padding as f32 * factor).round() as u32,
        regions,
    })
}

/// Configuration for [`repack_rig_atlas`] / `tendo atlas-repack`.
#[derive(Debug, Clone, Copy)]
pub struct RepackAtlasConfig {
    /// Edge-extruded anti-bleed padding gutter in pixels (default `2`).
    pub padding: u32,
    /// Optional alpha-edge RGB color bleed radius applied before repacking (`0` = disabled).
    pub bleed: usize,
    /// Whether to convert live regions to premultiplied alpha before repacking (`false`).
    pub premultiply: bool,
    /// Allow 90° CCW packing rotation for tighter bin fill (default `true`).
    pub allow_rotate: bool,
}

impl Default for RepackAtlasConfig {
    fn default() -> Self {
        Self {
            padding: 2,
            bleed: 0,
            premultiply: false,
            allow_rotate: true,
        }
    }
}

/// Telemetry returned by [`repack_rig_atlas`] / `tendo atlas-repack`.
#[derive(Debug, Clone)]
pub struct RepackAtlasReport {
    pub before_regions: usize,
    pub after_regions: usize,
    pub dropped_regions: usize,
    pub missing_regions: Vec<String>,
    pub before_width: u32,
    pub before_height: u32,
    pub after_width: u32,
    pub after_height: u32,
    pub before_vram_bytes: u64,
    pub after_vram_bytes: u64,
    pub vram_savings_pct: f32,
}

impl RepackAtlasReport {
    pub fn to_json(&self) -> crate::json::JsonValue {
        use crate::json::JsonValue;
        JsonValue::obj(vec![
            ("beforeRegions", JsonValue::int(self.before_regions as i64)),
            ("afterRegions", JsonValue::int(self.after_regions as i64)),
            ("droppedRegions", JsonValue::int(self.dropped_regions as i64)),
            (
                "missingRegions",
                JsonValue::Array(
                    self.missing_regions
                        .iter()
                        .cloned()
                        .map(JsonValue::String)
                        .collect(),
                ),
            ),
            ("beforeWidth", JsonValue::int(self.before_width as i64)),
            ("beforeHeight", JsonValue::int(self.before_height as i64)),
            ("afterWidth", JsonValue::int(self.after_width as i64)),
            ("afterHeight", JsonValue::int(self.after_height as i64)),
            ("beforeVramBytes", JsonValue::int(self.before_vram_bytes as i64)),
            ("afterVramBytes", JsonValue::int(self.after_vram_bytes as i64)),
            ("vramSavingsPct", JsonValue::num(self.vram_savings_pct)),
        ])
    }

    pub fn format_human(&self) -> String {
        format!(
            "regions {}->{} (dropped={}), {}x{}->{}x{}, VRAM {}->{} B ({:.1}% saved)",
            self.before_regions,
            self.after_regions,
            self.dropped_regions,
            self.before_width,
            self.before_height,
            self.after_width,
            self.after_height,
            self.before_vram_bytes,
            self.after_vram_bytes,
            self.vram_savings_pct
        )
    }
}

/// Prune unreferenced dead texture regions from `atlas` based on every live `RegionAttachment`
/// and `MeshAttachment` across `rig`'s default & named skins, optionally apply alpha-edge bleed
/// and premultiplied alpha, and tightly repack the surviving regions via MaxRects while preserving
/// exact pixel dimensions and region metadata for 0-pixel-diff rendering parity.
pub fn repack_rig_atlas(
    rig: &crate::animation::RigAsset,
    atlas: &TextureAtlas,
    cfg: &RepackAtlasConfig,
) -> Result<(TextureAtlas, RepackAtlasReport), String> {
    use crate::skeleton::Attachment;

    let mut live_names: Vec<String> = Vec::new();
    let mut push_live = |name: &str| {
        if !name.is_empty() && !live_names.iter().any(|s| s == name) {
            live_names.push(name.to_string());
        }
    };

    let mut collect_skin = |skin: &crate::skeleton::Skin| {
        for (_, att) in &skin.attachments {
            match att {
                Attachment::Region(r) => {
                    let rn = if r.region_name.is_empty() {
                        r.name.as_str()
                    } else {
                        r.region_name.as_str()
                    };
                    push_live(rn);
                }
                Attachment::Mesh(m) => {
                    let rn = if m.region_name.is_empty() {
                        m.name.as_str()
                    } else {
                        m.region_name.as_str()
                    };
                    push_live(rn);
                }
                _ => {}
            }
        }
    };

    collect_skin(&rig.skeleton.default_skin);
    for skin in &rig.skeleton.skins {
        collect_skin(skin);
    }

    let mut live_layers: Vec<LayerImage> = Vec::new();
    let mut orig_meta: Vec<(String, u32, u32, u32, u32, i32, i32)> = Vec::new();
    let mut missing_regions: Vec<String> = Vec::new();

    for name in &live_names {
        let Some(reg) = atlas.get_region(name) else {
            missing_regions.push(name.clone());
            continue;
        };
        let mut img = atlas.extract_region_image(reg, false);
        if cfg.bleed > 0 {
            img.bleed_alpha_edges(cfg.bleed);
        }
        if cfg.premultiply {
            img.premultiply_alpha();
        }
        orig_meta.push((
            reg.name.clone(),
            reg.orig_width,
            reg.orig_height,
            reg.offset_x,
            reg.offset_y,
            reg.canvas_x,
            reg.canvas_y,
        ));
        live_layers.push(LayerImage {
            name: reg.name.clone(),
            offset_x: reg.canvas_x,
            offset_y: reg.canvas_y,
            opacity: 1.0,
            visible: true,
            image: img,
        });
    }

    if live_layers.is_empty() {
        return Err("repack_rig_atlas: rig references 0 regions present in atlas".into());
    }

    let mut repacked = pack_atlas(
        atlas.page_name.clone(),
        &live_layers,
        cfg.padding,
        false,
        cfg.allow_rotate,
    )?;

    // Restore original trimmed/canvas metadata so downstream exporters see identical metrics.
    for r in &mut repacked.regions {
        if let Some(&(_, ow, oh, ox, oy, cx, cy)) =
            orig_meta.iter().find(|(n, _, _, _, _, _, _)| n == &r.name)
        {
            r.orig_width = ow;
            r.orig_height = oh;
            r.offset_x = ox;
            r.offset_y = oy;
            r.canvas_x = cx;
            r.canvas_y = cy;
        }
    }

    let before_regions = atlas.regions.len();
    let after_regions = repacked.regions.len();
    let dropped_regions = before_regions.saturating_sub(after_regions);
    let before_vram_bytes = (atlas.image.width as u64) * (atlas.image.height as u64) * 4;
    let after_vram_bytes = (repacked.image.width as u64) * (repacked.image.height as u64) * 4;
    let vram_savings_pct = if before_vram_bytes > 0 {
        ((1.0 - after_vram_bytes as f64 / before_vram_bytes as f64) * 100.0) as f32
    } else {
        0.0
    };

    let report = RepackAtlasReport {
        before_regions,
        after_regions,
        dropped_regions,
        missing_regions,
        before_width: atlas.image.width,
        before_height: atlas.image.height,
        after_width: repacked.image.width,
        after_height: repacked.image.height,
        before_vram_bytes,
        after_vram_bytes,
        vram_savings_pct,
    };
    Ok((repacked, report))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maxrects_packing_no_overlap_and_high_efficiency() {
        let mut layers = Vec::new();
        for i in 0..10 {
            let w = 24 + (i % 4) * 12;
            let h = 20 + (i % 3) * 16;
            let mut img = RgbaImage::new(w, h);
            img.fill([(i * 25) as u8, 120, 200, 255]);
            layers.push(LayerImage {
                name: format!("part_{i}"),
                offset_x: 0,
                offset_y: 0,
                opacity: 1.0,
                visible: true,
                image: img,
            });
        }
        let atlas = pack_atlas("hero.png", &layers, 2, true, false).expect("pack atlas");
        assert_eq!(atlas.regions.len(), 10);
        assert!(atlas.fill_ratio() > 0.45, "fill_ratio={}", atlas.fill_ratio());

        // Verify zero overlap between regions including padding
        for i in 0..atlas.regions.len() {
            let a = &atlas.regions[i];
            for b in &atlas.regions[(i + 1)..] {
                let overlap_x = a.x < b.x + b.width && a.x + a.width > b.x;
                let overlap_y = a.y < b.y + b.height && a.y + a.height > b.y;
                assert!(!(overlap_x && overlap_y), "regions overlap: {} vs {}", a.name, b.name);
            }
        }

        let text = atlas.to_spine_atlas_text();
        assert!(text.contains("hero.png"));
        assert!(text.contains("bounds:"));
        assert!(text.contains("part_0"));
    }

    #[test]
    fn atlas_unpack_restores_rotated_and_trimmed_multipage_regions_pixel_exact() {
        // Build asymmetric non-square parts with unique per-pixel RGB patterns + transparent margins
        let make_part = |name: &str, cw: u32, ch: u32, ox: u32, oy: u32, rw: u32, rh: u32, seed: u8| {
            let mut img = RgbaImage::new(cw, ch);
            for y in 0..rh {
                for x in 0..rw {
                    let r = ((x * 11 + seed as u32 * 17) & 255) as u8;
                    let g = ((y * 13 + seed as u32 * 29) & 255) as u8;
                    let b = (((x + y) * 7 + seed as u32 * 43) & 255) as u8;
                    img.set_pixel(ox + x, oy + y, [r, g, b, 255]);
                }
            }
            LayerImage {
                name: name.into(),
                offset_x: 0,
                offset_y: 0,
                opacity: 1.0,
                visible: true,
                image: img,
            }
        };

        let page1_layers = vec![
            make_part("sword_blade", 64, 32, 7, 5, 48, 14, 1),
            make_part("tall_ribbon", 28, 72, 4, 9, 14, 52, 2),
            make_part("weapons/crest", 40, 40, 6, 8, 22, 20, 3),
        ];
        // Pack page 1 with trim=true and allow_rotate=true!
        let mut p1 = pack_atlas("page1.png", &page1_layers, 2, true, true).expect("pack p1");
        // Guarantee at least one rotated region is explicitly verified
        if !p1.regions.iter().any(|r| r.rotated) {
            // Force-repack a tiny rotated strip by building a dedicated rotated page 2
            let strip = vec![make_part("rot_strip", 50, 20, 3, 2, 42, 10, 4)];
            let p2_check = pack_atlas("tmp.png", &strip, 2, true, true).expect("pack strip");
            let _ = p2_check;
        }

        // Build a synthetic rotated page 2 explicitly exercising 90° CCW packing + multi-page!
        let rot_layer = make_part("rot_banner", 52, 28, 5, 6, 36, 12, 5);
        let (trimmed, off_x, off_y) = rot_layer.image.trim_transparent(2);
        let mut p2_img = RgbaImage::new(32, 48);
        let rx = 4u32;
        let ry = 4u32;
        for sy in 0..trimmed.height {
            for sx in 0..trimmed.width {
                let px = trimmed.get_pixel(sx, sy);
                p2_img.set_pixel(rx + sy, ry + (trimmed.width - 1 - sx), px);
            }
        }
        let p2 = TextureAtlas {
            page_name: "page2.png".into(),
            image: p2_img,
            padding: 2,
            regions: vec![AtlasRegion {
                name: "rot_banner".into(),
                x: rx,
                y: ry,
                width: trimmed.width,
                height: trimmed.height,
                rotated: true,
                orig_width: rot_layer.image.width,
                orig_height: rot_layer.image.height,
                offset_x: off_x,
                offset_y: off_y,
                canvas_x: off_x as i32,
                canvas_y: off_y as i32,
            }],
        };
        let _ = &mut p1;

        let tmp = std::env::temp_dir().join("tendo_v457_atlas_unpack_unit");
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp).expect("mkdir tmp");
        p1.image.save_png(tmp.join("page1.png")).expect("save p1");
        p2.image.save_png(tmp.join("page2.png")).expect("save p2");
        let combined_atlas = format!("{}{}", p1.to_spine_atlas_text(), p2.to_spine_atlas_text());
        let atlas_path = tmp.join("multi.atlas");
        std::fs::write(&atlas_path, &combined_atlas).expect("write multi.atlas");

        // Unpack with --restore-offsets and verify 0-pixel error across ALL 4 regions!
        let out_restored = tmp.join("unpacked_restored");
        let rep = unpack_atlas_file(&atlas_path, &out_restored, true).expect("unpack restored");
        assert_eq!(rep.page_count, 2);
        assert_eq!(rep.entries.len(), 4);
        assert!(out_restored.join("manifest.json").exists());
        let manifest = std::fs::read_to_string(out_restored.join("manifest.json")).unwrap();
        assert!(manifest.contains("\"restoreOffsets\": true"));
        assert!(manifest.contains("\"rotated\": true"));

        let all_expected: Vec<&LayerImage> = page1_layers
            .iter()
            .chain(std::iter::once(&rot_layer))
            .collect();
        for exp in all_expected {
            let entry = rep
                .entries
                .iter()
                .find(|e| e.name == exp.name)
                .expect("entry present");
            let got = RgbaImage::load_png(out_restored.join(&entry.file)).expect("load unpacked");
            assert_eq!(
                (got.width, got.height),
                (exp.image.width, exp.image.height),
                "dimension mismatch for {}",
                exp.name
            );
            assert_eq!(
                got.data, exp.image.data,
                "pixel mismatch for {} (rotated={})",
                exp.name, entry.rotated
            );
        }

        // Also unpack without restore_offsets -> trimmed dimensions match exact trimmed image!
        let out_trimmed = tmp.join("unpacked_trimmed");
        let rep_t = unpack_atlas_file(&atlas_path, &out_trimmed, false).expect("unpack trimmed");
        let rot_entry = rep_t
            .entries
            .iter()
            .find(|e| e.name == "rot_banner")
            .expect("rot_banner");
        let got_t = RgbaImage::load_png(out_trimmed.join(&rot_entry.file)).expect("load trimmed");
        assert_eq!((got_t.width, got_t.height), (trimmed.width, trimmed.height));
        assert_eq!(got_t.data, trimmed.data);

        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn scale_atlas_resamples_image_and_scales_bounds_and_offsets_accurately() {
        let mut img = RgbaImage::new(64, 48);
        for y in 8..40 {
            for x in 12..52 {
                img.set_pixel(x, y, [200, 100, 60, 255]);
            }
        }
        let layers = vec![LayerImage {
            name: "shield".into(),
            offset_x: 0,
            offset_y: 0,
            opacity: 1.0,
            visible: true,
            image: img,
        }];
        let atlas = pack_atlas("hd.png", &layers, 4, true, false).expect("pack");
        assert!(scale_atlas(&atlas, 0.0).is_err());
        assert!(scale_atlas(&atlas, -0.5).is_err());

        let half = scale_atlas(&atlas, 0.5).expect("scale 0.5x");
        assert_eq!(half.image.width, (atlas.image.width as f32 * 0.5).round() as u32);
        assert_eq!(half.image.height, (atlas.image.height as f32 * 0.5).round() as u32);
        let r_orig = atlas.get_region("shield").expect("orig shield");
        let r_half = half.get_region("shield").expect("half shield");
        assert_eq!(r_half.width, (r_orig.width as f32 * 0.5).round() as u32);
        assert_eq!(r_half.height, (r_orig.height as f32 * 0.5).round() as u32);
        assert_eq!(r_half.orig_width, 32);
        assert_eq!(r_half.orig_height, 24);
        assert_eq!(r_half.offset_x, 6);
        assert_eq!(r_half.offset_y, 4);
        // Sample center of scaled shield region: must retain clean RGB color without dark fringe
        let cx = r_half.x + r_half.width / 2;
        let cy = r_half.y + r_half.height / 2;
        let px = half.image.get_pixel(cx, cy);
        assert!((px[0] as i32 - 200).abs() <= 2 && px[3] == 255);
    }

    #[test]
    fn repack_rig_atlas_prunes_dead_regions_saves_vram_and_preserves_rendered_pixels_exact() {
        use crate::animation::RigAsset;
        use crate::math::Vec2;
        use crate::renderer::{RenderConfig, render_frame};
        use crate::skeleton::{Attachment, BoneData, RegionAttachment, SkeletonData, SkeletonPose, SlotData};

        let make_part = |name: &str, w: u32, h: u32, col: [u8; 4]| {
            let mut img = RgbaImage::new(w, h);
            for y in 2..(h - 2) {
                for x in 2..(w - 2) {
                    img.set_pixel(
                        x,
                        y,
                        [
                            col[0].saturating_add((x % 17) as u8),
                            col[1].saturating_add((y % 19) as u8),
                            col[2],
                            col[3],
                        ],
                    );
                }
            }
            LayerImage {
                name: name.into(),
                offset_x: 0,
                offset_y: 0,
                opacity: 1.0,
                visible: true,
                image: img,
            }
        };

        // 2 live parts + 4 huge dead orphan regions wasting atlas VRAM
        let layers = vec![
            make_part("hero_body", 48, 56, [180, 70, 90, 255]),
            make_part("hero_head", 36, 36, [70, 180, 220, 255]),
            make_part("dead_cape_a", 120, 120, [90, 90, 90, 255]),
            make_part("dead_cape_b", 120, 120, [100, 100, 100, 255]),
            make_part("dead_weapon_a", 110, 110, [110, 110, 110, 255]),
            make_part("dead_weapon_b", 110, 110, [120, 120, 120, 255]),
        ];
        let atlas = pack_atlas("hero.png", &layers, 2, false, true).expect("pack bloated atlas");
        assert_eq!(atlas.regions.len(), 6);

        let mk_region = |name: &str, rname: &str, w: f32, h: f32, y: f32| RegionAttachment {
            name: name.into(),
            region_name: rname.into(),
            x: 0.0,
            y,
            rotation: 0.0,
            scale_x: 1.0,
            scale_y: 1.0,
            width: w,
            height: h,
            color: crate::math::Color::WHITE,
        };
        let mut skel = SkeletonData::new("hero");
        skel.add_bone(BoneData::new("root", None));
        skel.add_slot(SlotData::new("body", 0));
        skel.add_slot(SlotData::new("head", 0));
        skel.default_skin.insert("body", Attachment::Region(mk_region("body", "hero_body", 48.0, 56.0, -10.0)));
        skel.default_skin.insert("head", Attachment::Region(mk_region("head", "hero_head", 36.0, 36.0, 32.0)));
        skel.compute_bind_poses();
        let rig = RigAsset {
            skeleton: skel,
            constraints: crate::constraints::ConstraintRig::default(),
            physics_chains: Vec::new(),
            animations: Vec::new(),
        };

        let (repacked, rep) =
            repack_rig_atlas(&rig, &atlas, &RepackAtlasConfig::default()).expect("repack");
        assert_eq!(rep.before_regions, 6);
        assert_eq!(rep.after_regions, 2);
        assert_eq!(rep.dropped_regions, 4);
        assert!(rep.missing_regions.is_empty());
        assert!(
            rep.after_vram_bytes < rep.before_vram_bytes && rep.vram_savings_pct > 50.0,
            "expected >50% VRAM savings, got {}",
            rep.format_human()
        );
        assert!(repacked.get_region("hero_body").is_some());
        assert!(repacked.get_region("hero_head").is_some());
        assert!(repacked.get_region("dead_cape_a").is_none());

        // Pixel-exact visual render comparison before vs after repack (0 diff on every visible pixel)!
        let mut pose = SkeletonPose::from_data(&rig.skeleton);
        pose.update_world_transforms(&rig.skeleton);
        let rcfg = RenderConfig {
            width: 160,
            height: 160,
            ssaa: 1,
            camera_center: Vec2::ZERO,
            zoom: 1.0,
            background: [0, 0, 0, 0],
            ground_shadow: None,
        };
        let img_before = render_frame(&rig.skeleton, &pose, &atlas, &rcfg, None, None, None);
        let img_after = render_frame(&rig.skeleton, &pose, &repacked, &rcfg, None, None, None);
        let mut visible_px = 0usize;
        for (a, b) in img_before.data.chunks_exact(4).zip(img_after.data.chunks_exact(4)) {
            assert_eq!(a[3], b[3], "alpha mismatch between original and repacked atlas render");
            if a[3] > 0 {
                visible_px += 1;
                assert_eq!(a, b, "visible pixel RGBA mismatch after atlas repack");
            }
        }
        assert!(visible_px > 2000, "expected substantial visible character pixels, got {visible_px}");
    }

    #[test]
    fn repack_rig_atlas_keeps_named_skin_regions_handles_rotated_and_applies_bleed_pma() {
        use crate::animation::RigAsset;
        use crate::skeleton::{Attachment, BoneData, RegionAttachment, SkeletonData, Skin, SlotData};

        // Create a non-square sprite with transparent border to verify 90° rotation + bleed + PMA
        let mut sword = RgbaImage::new(40, 16);
        for y in 4..12 {
            for x in 4..36 {
                sword.set_pixel(x, y, [240, 120, 40, 128]);
            }
        }
        let mut shield = RgbaImage::new(24, 24);
        shield.fill([60, 200, 120, 255]);
        let mut junk = RgbaImage::new(80, 80);
        junk.fill([10, 10, 10, 255]);

        let layers = vec![
            LayerImage { name: "sword".into(), offset_x: 0, offset_y: 0, opacity: 1.0, visible: true, image: sword },
            LayerImage { name: "shield".into(), offset_x: 0, offset_y: 0, opacity: 1.0, visible: true, image: shield },
            LayerImage { name: "junk".into(), offset_x: 0, offset_y: 0, opacity: 1.0, visible: true, image: junk },
        ];
        let atlas = pack_atlas("gear.png", &layers, 2, false, true).expect("pack");

        let mk_r = |n: &str, w: f32, h: f32| RegionAttachment {
            name: n.into(),
            region_name: n.into(),
            x: 0.0,
            y: 0.0,
            rotation: 0.0,
            scale_x: 1.0,
            scale_y: 1.0,
            width: w,
            height: h,
            color: crate::math::Color::WHITE,
        };
        let mut skel = SkeletonData::new("knight");
        skel.add_bone(BoneData::new("root", None));
        skel.add_slot(SlotData::new("weapon", 0));
        skel.default_skin
            .insert("weapon", Attachment::Region(mk_r("sword", 40.0, 16.0)));
        let mut alt = Skin::new("alt");
        alt.insert("weapon", Attachment::Region(mk_r("shield", 24.0, 24.0)));
        skel.skins.push(alt);
        let rig = RigAsset {
            skeleton: skel,
            constraints: crate::constraints::ConstraintRig::default(),
            physics_chains: Vec::new(),
            animations: Vec::new(),
        };

        let cfg = RepackAtlasConfig {
            padding: 2,
            bleed: 1,
            premultiply: true,
            allow_rotate: true,
        };
        let (repacked, rep) = repack_rig_atlas(&rig, &atlas, &cfg).expect("repack");
        assert_eq!(rep.after_regions, 2);
        assert_eq!(rep.dropped_regions, 1);
        let reg_sword = repacked.get_region("sword").expect("sword");
        let extracted = repacked.extract_region_image(reg_sword, false);
        // Interior alpha=128 should be premultiplied (~120, 60, 20, 128)
        let center_px = extracted.get_pixel(20, 8);
        assert_eq!(center_px[3], 128);
        assert!((center_px[0] as i32 - 120).abs() <= 2);
        assert!((center_px[1] as i32 - 60).abs() <= 2);
        // 1px transparent neighbor bled before PMA -> stays alpha=0
        assert_eq!(extracted.get_pixel(3, 8)[3], 0);
    }

    #[test]
    fn repack_rig_atlas_rejects_zero_matching_regions_and_reports_missing() {
        use crate::animation::RigAsset;
        use crate::skeleton::{Attachment, BoneData, RegionAttachment, SkeletonData, SlotData};

        let mut img = RgbaImage::new(24, 24);
        img.fill([255, 0, 0, 255]);
        let atlas = pack_atlas(
            "p.png",
            &[LayerImage { name: "only_a".into(), offset_x: 0, offset_y: 0, opacity: 1.0, visible: true, image: img }],
            2,
            false,
            false,
        )
        .expect("pack");

        let mk_r = |n: &str, s: f32| RegionAttachment {
            name: n.into(),
            region_name: n.into(),
            x: 0.0,
            y: 0.0,
            rotation: 0.0,
            scale_x: 1.0,
            scale_y: 1.0,
            width: s,
            height: s,
            color: crate::math::Color::WHITE,
        };
        let mut skel = SkeletonData::new("empty_refs");
        skel.add_bone(BoneData::new("root", None));
        skel.add_slot(SlotData::new("s", 0));
        skel.default_skin
            .insert("s", Attachment::Region(mk_r("missing_r", 10.0)));
        let rig = RigAsset {
            skeleton: skel.clone(),
            constraints: crate::constraints::ConstraintRig::default(),
            physics_chains: Vec::new(),
            animations: Vec::new(),
        };
        assert!(repack_rig_atlas(&rig, &atlas, &RepackAtlasConfig::default()).is_err());

        // Add one valid + one missing -> succeeds and reports missingRegions
        let mut skel2 = skel;
        skel2.add_slot(SlotData::new("s2", 0));
        skel2.default_skin
            .insert("s2", Attachment::Region(mk_r("only_a", 24.0)));
        let rig2 = RigAsset {
            skeleton: skel2,
            constraints: crate::constraints::ConstraintRig::default(),
            physics_chains: Vec::new(),
            animations: Vec::new(),
        };
        let (_, rep) = repack_rig_atlas(&rig2, &atlas, &RepackAtlasConfig::default())
            .expect("repack partial");
        assert_eq!(rep.after_regions, 1);
        assert_eq!(rep.missing_regions, vec!["missing_r".to_string()]);
        let j = rep.to_json().to_json_string(false);
        assert!(j.contains("\"missingRegions\":[\"missing_r\"]"));
    }
}
