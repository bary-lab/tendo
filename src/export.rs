//! Production animation exporters:
//! - Transparent Sprite Sheet PNG + frame metadata JSON
//! - Interactive zero-dependency single-file HTML5 Canvas Preview (`--formats html`)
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

use crate::animation::{AnimationClip, AnimationState, RigAsset, TrackEntry};
use crate::atlas::TextureAtlas;
#[cfg(feature = "apng")]
use crate::image::encode_apng;
use crate::image::RgbaImage;
use crate::json::JsonValue;
use crate::math::Vec2;
use crate::renderer::{RenderConfig, render_motion_blur_sequence_parallel, render_sequence_parallel};
use crate::skeleton::{Attachment, SkeletonData, SkeletonPose};
use crate::skinning::deform_mesh_vertices;

/// Compute the tight union alpha bounding box `(min_x, min_y, crop_w, crop_h)` across all frames.
/// Returns `(0, 0, src_w, src_h)` if all frames are completely transparent.
pub fn compute_union_alpha_bounds(frames: &[RgbaImage], alpha_threshold: u8) -> (u32, u32, u32, u32) {
    let Some(first) = frames.first() else {
        return (0, 0, 0, 0);
    };
    let src_w = first.width;
    let src_h = first.height;
    let mut min_x = src_w;
    let mut min_y = src_h;
    let mut max_x = 0u32;
    let mut max_y = 0u32;
    let mut found = false;

    for frame in frames {
        let fw = frame.width.min(src_w);
        let fh = frame.height.min(src_h);
        for y in 0..fh {
            let row = (y as usize) * (frame.width as usize) * 4;
            for x in 0..fw {
                let a = frame.data.get(row + (x as usize) * 4 + 3).copied().unwrap_or(0);
                if a >= alpha_threshold {
                    min_x = min_x.min(x);
                    min_y = min_y.min(y);
                    max_x = max_x.max(x);
                    max_y = max_y.max(y);
                    found = true;
                }
            }
        }
    }

    if !found {
        (0, 0, src_w, src_h)
    } else {
        (min_x, min_y, max_x - min_x + 1, max_y - min_y + 1)
    }
}

/// Export rendered frames as a tight transparent Sprite Sheet PNG + JSON frame manifest.
pub fn export_sprite_sheet(
    frames: &[RgbaImage],
    cols: usize,
    fps: f32,
    out_png: impl AsRef<Path>,
    out_json: impl AsRef<Path>,
) -> Result<(u32, u32), String> {
    export_sprite_sheet_ex(frames, cols, fps, false, out_png, out_json)
}

/// Pack frames into a single grid `RgbaImage` with optional union-alpha auto-cropping.
/// Returns `(sheet, rects, crop_x, crop_y, src_w, src_h, fw, fh)`.
#[allow(clippy::type_complexity)]
fn pack_sprite_sheet_grid(
    frames: &[RgbaImage],
    cols: usize,
    autocrop: bool,
) -> Result<(RgbaImage, Vec<(u32, u32, u32, u32)>, u32, u32, u32, u32, u32, u32), String> {
    if frames.is_empty() {
        return Err("sprite sheet export requires >= 1 frame".into());
    }
    let cols = cols.max(1).min(frames.len());
    let rows = frames.len().div_ceil(cols);
    let src_w = frames[0].width;
    let src_h = frames[0].height;
    let (crop_x, crop_y, fw, fh) = if autocrop {
        compute_union_alpha_bounds(frames, 1)
    } else {
        (0, 0, src_w, src_h)
    };
    let sw = cols as u32 * fw;
    let sh = rows as u32 * fh;
    let mut sheet = RgbaImage::new(sw, sh);
    let mut rects = Vec::with_capacity(frames.len());
    for (idx, frame) in frames.iter().enumerate() {
        let c = (idx % cols) as u32;
        let r = (idx / cols) as u32;
        let ox = c * fw;
        let oy = r * fh;
        for y in 0..fh {
            let sy = (crop_y + y) as usize;
            let src_row = (sy * (frame.width as usize) + (crop_x as usize)) * 4;
            let dst_row = (((oy + y) as usize) * (sw as usize) + (ox as usize)) * 4;
            let len = (fw as usize) * 4;
            if let (Some(src), Some(dst)) = (
                frame.data.get(src_row..src_row + len),
                sheet.data.get_mut(dst_row..dst_row + len),
            ) {
                dst.copy_from_slice(src);
            }
        }
        rects.push((ox, oy, fw, fh));
    }
    Ok((sheet, rects, crop_x, crop_y, src_w, src_h, fw, fh))
}

/// Export rendered frames as a transparent Sprite Sheet PNG + JSON manifest with optional
/// tight union-alpha auto-cropping (`autocrop = true`), recording TexturePacker / Godot / Unity
/// `sourceSize`, `spriteSourceSize`, and `pivot` metadata.
pub fn export_sprite_sheet_ex(
    frames: &[RgbaImage],
    cols: usize,
    fps: f32,
    autocrop: bool,
    out_png: impl AsRef<Path>,
    out_json: impl AsRef<Path>,
) -> Result<(u32, u32), String> {
    let (sheet, rects, crop_x, crop_y, src_w, src_h, fw, fh) =
        pack_sprite_sheet_grid(frames, cols, autocrop)?;
    let (sw, sh) = (sheet.width, sheet.height);
    let trimmed = fw < src_w || fh < src_h;
    let pivot_x = (src_w as f32 * 0.5 - crop_x as f32) / fw.max(1) as f32;
    let pivot_y = (src_h as f32 * 0.5 - crop_y as f32) / fh.max(1) as f32;

    let mut meta_frames = Vec::with_capacity(rects.len());
    for (idx, &(ox, oy, _, _)) in rects.iter().enumerate() {
        meta_frames.push(JsonValue::obj(vec![
            ("index", JsonValue::int(idx as i64)),
            ("x", JsonValue::int(ox as i64)),
            ("y", JsonValue::int(oy as i64)),
            ("w", JsonValue::int(fw as i64)),
            ("h", JsonValue::int(fh as i64)),
            ("trimmed", JsonValue::Bool(trimmed)),
            (
                "frame",
                JsonValue::obj(vec![
                    ("x", JsonValue::int(ox as i64)),
                    ("y", JsonValue::int(oy as i64)),
                    ("w", JsonValue::int(fw as i64)),
                    ("h", JsonValue::int(fh as i64)),
                ]),
            ),
            (
                "spriteSourceSize",
                JsonValue::obj(vec![
                    ("x", JsonValue::int(crop_x as i64)),
                    ("y", JsonValue::int(crop_y as i64)),
                    ("w", JsonValue::int(fw as i64)),
                    ("h", JsonValue::int(fh as i64)),
                ]),
            ),
            (
                "sourceSize",
                JsonValue::obj(vec![
                    ("w", JsonValue::int(src_w as i64)),
                    ("h", JsonValue::int(src_h as i64)),
                ]),
            ),
            (
                "pivot",
                JsonValue::obj(vec![
                    ("x", JsonValue::num(pivot_x)),
                    ("y", JsonValue::num(pivot_y)),
                ]),
            ),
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
        ("trimmed", JsonValue::Bool(trimmed)),
        (
            "sourceSize",
            JsonValue::obj(vec![
                ("w", JsonValue::int(src_w as i64)),
                ("h", JsonValue::int(src_h as i64)),
            ]),
        ),
        (
            "spriteSourceSize",
            JsonValue::obj(vec![
                ("x", JsonValue::int(crop_x as i64)),
                ("y", JsonValue::int(crop_y as i64)),
                ("w", JsonValue::int(fw as i64)),
                ("h", JsonValue::int(fh as i64)),
            ]),
        ),
        (
            "pivot",
            JsonValue::obj(vec![
                ("x", JsonValue::num(pivot_x)),
                ("y", JsonValue::num(pivot_y)),
            ]),
        ),
        ("fps", JsonValue::num(fps)),
        ("frames", JsonValue::Array(meta_frames)),
    ]);
    fs::write(out_json.as_ref(), meta.to_json_string(true))
        .map_err(|e| format!("write spritesheet json: {e}"))?;
    Ok((sw, sh))
}

/// Descriptor of one animation's contiguous frame range inside a packed sprite sheet
/// (used by TexturePacker `animations` and Aseprite `meta.frameTags`).
#[derive(Debug, Clone)]
pub struct SheetAnimTag {
    pub name: String,
    /// Inclusive start frame index (`0..total_frames`).
    pub from: usize,
    /// Inclusive end frame index (`from..total_frames`).
    pub to: usize,
    pub fps: f32,
}

/// Shared packed sprite-sheet layout passed to TexturePacker & Aseprite JSON serializers.
struct SheetLayout<'a> {
    image_filename: &'a str,
    sheet_w: u32,
    sheet_h: u32,
    rects: &'a [(u32, u32, u32, u32)],
    crop_x: u32,
    crop_y: u32,
    src_w: u32,
    src_h: u32,
    tags: &'a [SheetAnimTag],
    default_fps: f32,
}

fn resolve_sheet_tags(total_frames: usize, tags: &[SheetAnimTag], default_fps: f32) -> Vec<SheetAnimTag> {
    if !tags.is_empty() {
        return tags.to_vec();
    }
    if total_frames == 0 {
        return Vec::new();
    }
    vec![SheetAnimTag {
        name: "anim".into(),
        from: 0,
        to: total_frames - 1,
        fps: default_fps.max(1.0),
    }]
}

fn frame_tag_and_local_index(tags: &[SheetAnimTag], frame_idx: usize) -> (&str, usize, f32) {
    for t in tags {
        if frame_idx >= t.from && frame_idx <= t.to {
            return (&t.name, frame_idx - t.from, t.fps.max(1.0));
        }
    }
    ("frame", frame_idx, 60.0)
}

/// Generate a standards-compliant **TexturePacker JSON-Hash** manifest (native PixiJS /
/// Phaser 3 / Cocos Creator / Defold) with exact `spriteSourceSize`, `sourceSize`, `pivot`,
/// and `animations` frame-name arrays.
pub fn generate_texturepacker_json(
    image_filename: &str,
    sheet_w: u32,
    sheet_h: u32,
    rects: &[(u32, u32, u32, u32)],
    crop: (u32, u32, u32, u32),
    tags: &[SheetAnimTag],
    default_fps: f32,
) -> JsonValue {
    let layout = SheetLayout {
        image_filename,
        sheet_w,
        sheet_h,
        rects,
        crop_x: crop.0,
        crop_y: crop.1,
        src_w: crop.2,
        src_h: crop.3,
        tags,
        default_fps,
    };
    build_texturepacker_value(&layout)
}

fn sheet_frame_entry(
    l: &SheetLayout<'_>,
    rect: (u32, u32, u32, u32),
    extra: (&'static str, JsonValue),
) -> JsonValue {
    let (ox, oy, fw, fh) = rect;
    let trimmed = fw < l.src_w || fh < l.src_h;
    JsonValue::obj(vec![
        (
            "frame",
            JsonValue::obj(vec![
                ("x", JsonValue::int(ox as i64)),
                ("y", JsonValue::int(oy as i64)),
                ("w", JsonValue::int(fw as i64)),
                ("h", JsonValue::int(fh as i64)),
            ]),
        ),
        ("rotated", JsonValue::Bool(false)),
        ("trimmed", JsonValue::Bool(trimmed)),
        (
            "spriteSourceSize",
            JsonValue::obj(vec![
                ("x", JsonValue::int(l.crop_x as i64)),
                ("y", JsonValue::int(l.crop_y as i64)),
                ("w", JsonValue::int(fw as i64)),
                ("h", JsonValue::int(fh as i64)),
            ]),
        ),
        (
            "sourceSize",
            JsonValue::obj(vec![
                ("w", JsonValue::int(l.src_w as i64)),
                ("h", JsonValue::int(l.src_h as i64)),
            ]),
        ),
        extra,
    ])
}

fn sheet_meta_obj(l: &SheetLayout<'_>, frame_tags: Option<Vec<JsonValue>>) -> JsonValue {
    let mut fields = vec![
        ("app", JsonValue::String("https://github.com/bary-lab/tendo".into())),
        ("version", JsonValue::String(env!("CARGO_PKG_VERSION").into())),
        ("image", JsonValue::String(l.image_filename.into())),
        ("format", JsonValue::String("RGBA8888".into())),
        (
            "size",
            JsonValue::obj(vec![
                ("w", JsonValue::int(l.sheet_w as i64)),
                ("h", JsonValue::int(l.sheet_h as i64)),
            ]),
        ),
        ("scale", JsonValue::String("1".into())),
    ];
    if let Some(ft) = frame_tags {
        fields.push(("frameTags", JsonValue::Array(ft)));
    }
    JsonValue::obj(fields)
}

fn build_texturepacker_value(l: &SheetLayout<'_>) -> JsonValue {
    let tags = resolve_sheet_tags(l.rects.len(), l.tags, l.default_fps);
    let mut frames_obj: Vec<(String, JsonValue)> = Vec::with_capacity(l.rects.len());
    let mut anim_lists: Vec<(String, Vec<JsonValue>)> = tags
        .iter()
        .map(|t| (t.name.clone(), Vec::with_capacity(t.to.saturating_sub(t.from) + 1)))
        .collect();

    for (idx, &rect) in l.rects.iter().enumerate() {
        let (_, _, fw, fh) = rect;
        let pivot_x = (l.src_w as f32 * 0.5 - l.crop_x as f32) / fw.max(1) as f32;
        let pivot_y = (l.src_h as f32 * 0.5 - l.crop_y as f32) / fh.max(1) as f32;
        let (tname, local_i, _) = frame_tag_and_local_index(&tags, idx);
        let key = format!("{tname}_{local_i:04}.png");

        frames_obj.push((
            key.clone(),
            sheet_frame_entry(
                l,
                rect,
                (
                    "pivot",
                    JsonValue::obj(vec![
                        ("x", JsonValue::num(pivot_x)),
                        ("y", JsonValue::num(pivot_y)),
                    ]),
                ),
            ),
        ));
        if let Some((_, list)) = anim_lists.iter_mut().find(|(n, _)| n == tname) {
            list.push(JsonValue::String(key));
        }
    }

    let anims_obj = JsonValue::Object(
        anim_lists
            .into_iter()
            .map(|(n, arr)| (n, JsonValue::Array(arr)))
            .collect(),
    );
    JsonValue::obj(vec![
        ("frames", JsonValue::Object(frames_obj)),
        ("animations", anims_obj),
        ("meta", sheet_meta_obj(l, None)),
    ])
}

/// Generate a standards-compliant **Aseprite JSON** manifest (`frames` + `meta.frameTags`
/// with exact integer millisecond `duration` and `"direction": "forward"`).
pub fn generate_aseprite_json(
    image_filename: &str,
    sheet_w: u32,
    sheet_h: u32,
    rects: &[(u32, u32, u32, u32)],
    crop: (u32, u32, u32, u32),
    tags: &[SheetAnimTag],
    default_fps: f32,
) -> JsonValue {
    let layout = SheetLayout {
        image_filename,
        sheet_w,
        sheet_h,
        rects,
        crop_x: crop.0,
        crop_y: crop.1,
        src_w: crop.2,
        src_h: crop.3,
        tags,
        default_fps,
    };
    build_aseprite_value(&layout)
}

fn build_aseprite_value(l: &SheetLayout<'_>) -> JsonValue {
    let tags = resolve_sheet_tags(l.rects.len(), l.tags, l.default_fps);
    let mut frames_obj: Vec<(String, JsonValue)> = Vec::with_capacity(l.rects.len());

    for (idx, &rect) in l.rects.iter().enumerate() {
        let (tname, local_i, tfps) = frame_tag_and_local_index(&tags, idx);
        let dur_ms = ((1000.0 / tfps.max(1.0)).round() as i64).max(1);
        let key = format!("{tname} {local_i}.aseprite");
        frames_obj.push((key, sheet_frame_entry(l, rect, ("duration", JsonValue::int(dur_ms)))));
    }

    let frame_tags: Vec<JsonValue> = tags
        .iter()
        .map(|t| {
            JsonValue::obj(vec![
                ("name", JsonValue::String(t.name.clone())),
                ("from", JsonValue::int(t.from as i64)),
                ("to", JsonValue::int(t.to as i64)),
                ("direction", JsonValue::String("forward".into())),
            ])
        })
        .collect();

    JsonValue::obj(vec![
        ("frames", JsonValue::Object(frames_obj)),
        ("meta", sheet_meta_obj(l, Some(frame_tags))),
    ])
}

/// Export a packed Sprite Sheet PNG plus optional TexturePacker and/or Aseprite JSON manifests.
#[allow(clippy::too_many_arguments)]
pub fn export_engine_sprite_sheets(
    frames: &[RgbaImage],
    cols: usize,
    fps: f32,
    autocrop: bool,
    tags: &[SheetAnimTag],
    out_png: impl AsRef<Path>,
    out_texturepacker_json: Option<&Path>,
    out_aseprite_json: Option<&Path>,
) -> Result<(u32, u32), String> {
    let (sheet, rects, crop_x, crop_y, src_w, src_h, _, _) =
        pack_sprite_sheet_grid(frames, cols, autocrop)?;
    let (sw, sh) = (sheet.width, sheet.height);
    sheet.save_png(&out_png)?;
    let img_name = out_png
        .as_ref()
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("spritesheet.png");
    let crop = (crop_x, crop_y, src_w, src_h);
    if let Some(tp_path) = out_texturepacker_json {
        let j = generate_texturepacker_json(img_name, sw, sh, &rects, crop, tags, fps);
        write_file_bytes(tp_path, j.to_json_string(true).as_bytes())?;
    }
    if let Some(as_path) = out_aseprite_json {
        let j = generate_aseprite_json(img_name, sw, sh, &rects, crop, tags, fps);
        write_file_bytes(as_path, j.to_json_string(true).as_bytes())?;
    }
    Ok((sw, sh))
}

/// Generate a zero-plugin Godot 4 `SpriteFrames` (`.tres`, `format=3`) resource string
/// containing one or more animations referencing shared `[sub_resource type="AtlasTexture"]` entries.
/// Each entry in `anims` is `(name, from_frame_inclusive, to_frame_inclusive, fps, looped)`.
pub fn generate_godot_spriteframes_tres_multi(
    image_filename: &str,
    frame_rects: &[(u32, u32, u32, u32)],
    margin: Option<(u32, u32, u32, u32)>,
    anims: &[(&str, usize, usize, f32, bool)],
) -> String {
    use std::fmt::Write as _;
    let load_steps = frame_rects.len() + 2;
    let safe_img = image_filename.replace('\\', "/").replace('"', "\\\"");
    let mut s = String::with_capacity(frame_rects.len() * 140 + anims.len() * 128 + 256);

    let _ = write!(
        s,
        "[gd_resource type=\"SpriteFrames\" load_steps={load_steps} format=3]\n\n[ext_resource type=\"Texture2D\" path=\"res://{safe_img}\" id=\"1_atlas\"]\n\n"
    );
    for (i, &(x, y, w, h)) in frame_rects.iter().enumerate() {
        let _ = write!(
            s,
            "[sub_resource type=\"AtlasTexture\" id=\"AtlasTexture_{i:04}\"]\natlas = ExtResource(\"1_atlas\")\nregion = Rect2({x}, {y}, {w}, {h})\n"
        );
        if let Some((mx, my, mw, mh)) = margin
            && (mx > 0 || my > 0 || mw > 0 || mh > 0)
        {
            let _ = writeln!(s, "margin = Rect2({mx}, {my}, {mw}, {mh})");
        }
        s.push('\n');
    }

    s.push_str("[resource]\nanimations = [");
    for (ai, &(anim_name, from, to, fps, looped)) in anims.iter().enumerate() {
        if ai > 0 {
            s.push_str(", ");
        }
        let safe_anim = anim_name.replace('"', "\\\"");
        s.push_str("{\n\"frames\": [");
        let hi = if frame_rects.is_empty() {
            0
        } else {
            to.min(frame_rects.len() - 1)
        };
        if !frame_rects.is_empty() && from <= hi {
            for (k, fi) in (from..=hi).enumerate() {
                if k > 0 {
                    s.push_str(", ");
                }
                let _ = write!(
                    s,
                    "{{\n\"duration\": 1.0,\n\"texture\": SubResource(\"AtlasTexture_{fi:04}\")\n}}"
                );
            }
        }
        let _ = write!(
            s,
            "],\n\"loop\": {},\n\"name\": &\"{safe_anim}\",\n\"speed\": {:.2}\n}}",
            if looped { "true" } else { "false" },
            fps.max(1.0)
        );
    }
    s.push_str("]\n");
    s
}

/// Generate a zero-plugin Godot 4 `SpriteFrames` (`.tres`, `format=3`) resource string
/// referencing `image_filename` via `[sub_resource type="AtlasTexture"]` entries.
/// Optional `margin = Some((crop_x, crop_y, w_loss, h_loss))` preserves exact original pivot
/// alignment in Godot 4 `AnimatedSprite2D` when `--autocrop` trims transparent borders.
pub fn generate_godot_spriteframes_tres(
    image_filename: &str,
    anim_name: &str,
    frame_rects: &[(u32, u32, u32, u32)],
    margin: Option<(u32, u32, u32, u32)>,
    fps: f32,
    looped: bool,
) -> String {
    let last = frame_rects.len().saturating_sub(1);
    generate_godot_spriteframes_tres_multi(
        image_filename,
        frame_rects,
        margin,
        &[(anim_name, 0, last, fps, looped)],
    )
}

/// Output manifest selector for [`export_master_sprite_sheet`] / `tendo sheet`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MasterSheetFormat {
    #[default]
    All,
    Aseprite,
    TexturePacker,
    Godot,
    Unity,
}

impl MasterSheetFormat {
    pub fn parse(s: &str) -> Result<Self, String> {
        if s.eq_ignore_ascii_case("all") {
            Ok(Self::All)
        } else if s.eq_ignore_ascii_case("aseprite") {
            Ok(Self::Aseprite)
        } else if s.eq_ignore_ascii_case("texturepacker") || s.eq_ignore_ascii_case("tp") {
            Ok(Self::TexturePacker)
        } else if s.eq_ignore_ascii_case("godot") {
            Ok(Self::Godot)
        } else if s.eq_ignore_ascii_case("unity") {
            Ok(Self::Unity)
        } else {
            Err(format!(
                "unknown --format '{s}' (expected all|aseprite|texturepacker|godot|unity)"
            ))
        }
    }
}

/// Configuration for batching multiple animations into one shared `master_sheet.png`.
#[derive(Debug, Clone)]
pub struct MasterSheetConfig {
    /// Specific clip names to bake (empty = all animations in the rig).
    pub clips: Vec<String>,
    pub fps: f32,
    pub size: u32,
    pub ssaa: u32,
    /// Grid columns (`0` chooses a balanced near-square column count).
    pub cols: usize,
    pub autocrop: bool,
    /// Optional alpha-edge RGB bleed radius in pixels (`0` = disabled).
    pub bleed: usize,
    /// Optional conversion to GPU premultiplied alpha (`rgb' = round(rgb * a / 255)`).
    pub premultiply: bool,
    pub format: MasterSheetFormat,
}

impl Default for MasterSheetConfig {
    fn default() -> Self {
        Self {
            clips: Vec::new(),
            fps: 24.0,
            size: 256,
            ssaa: 1,
            cols: 0,
            autocrop: false,
            bleed: 0,
            premultiply: false,
            format: MasterSheetFormat::All,
        }
    }
}

/// Summary report emitted by [`export_master_sprite_sheet`] / `tendo sheet`.
#[derive(Debug, Clone)]
pub struct MasterSheetReport {
    pub sheet_width: u32,
    pub sheet_height: u32,
    pub frame_width: u32,
    pub frame_height: u32,
    pub total_frames: usize,
    /// `(clip_name, from_frame_inclusive, to_frame_inclusive)` entries.
    pub clips: Vec<(String, usize, usize)>,
    pub files: Vec<String>,
}

impl MasterSheetReport {
    pub fn to_json(&self) -> JsonValue {
        JsonValue::obj(vec![
            ("sheetWidth", JsonValue::int(self.sheet_width as i64)),
            ("sheetHeight", JsonValue::int(self.sheet_height as i64)),
            ("frameWidth", JsonValue::int(self.frame_width as i64)),
            ("frameHeight", JsonValue::int(self.frame_height as i64)),
            ("totalFrames", JsonValue::int(self.total_frames as i64)),
            (
                "clips",
                JsonValue::Array(
                    self.clips
                        .iter()
                        .map(|(name, from, to)| {
                            JsonValue::obj(vec![
                                ("name", JsonValue::String(name.clone())),
                                ("from", JsonValue::int(*from as i64)),
                                ("to", JsonValue::int(*to as i64)),
                                ("frames", JsonValue::int((to - from + 1) as i64)),
                            ])
                        })
                        .collect(),
                ),
            ),
            (
                "files",
                JsonValue::Array(
                    self.files
                        .iter()
                        .map(|f| JsonValue::String(f.clone()))
                        .collect(),
                ),
            ),
        ])
    }

    pub fn format_human(&self) -> String {
        format!(
            "{}x{} ({} frames @ {}x{}, {} clip(s), {} file(s))",
            self.sheet_width,
            self.sheet_height,
            self.total_frames,
            self.frame_width,
            self.frame_height,
            self.clips.len(),
            self.files.len()
        )
    }
}

/// Bake multiple (or all) animations of `rig` into a single shared `master_sheet.png`
/// with unified multi-animation Aseprite JSON, TexturePacker JSON-Hash, and/or Godot 4
/// `SpriteFrames` `.tres` metadata.
pub fn export_master_sprite_sheet(
    rig: &RigAsset,
    atlas: &TextureAtlas,
    cfg: &MasterSheetConfig,
    out_dir: impl AsRef<Path>,
) -> Result<MasterSheetReport, String> {
    use crate::animation::{AnimationState, TrackEntry};
    use crate::renderer::render_sequence_parallel;

    if rig.animations.is_empty() {
        return Err("rig contains no animations to export into master sprite sheet".into());
    }
    let fps = cfg.fps.max(1.0);
    let size = cfg.size.max(16);
    let ssaa = cfg.ssaa.clamp(1, 4);

    let clip_indices: Vec<usize> = if cfg.clips.is_empty() {
        (0..rig.animations.len()).collect()
    } else {
        let mut out = Vec::with_capacity(cfg.clips.len());
        for name in &cfg.clips {
            let idx = rig
                .find_animation(name)
                .ok_or_else(|| format!("animation '{name}' not found"))?;
            out.push(idx);
        }
        out
    };

    let render_cfg = RenderConfig {
        width: size,
        height: size,
        ssaa,
        camera_center: Vec2::ZERO,
        zoom: size as f32 / rig.skeleton.width.max(rig.skeleton.height).max(64.0),
        background: [0, 0, 0, 0],
        ground_shadow: None,
    };

    let has_phys = !rig.physics_chains.is_empty() || !rig.constraints.physics.is_empty();
    let mut all_frames: Vec<RgbaImage> = Vec::new();
    let mut tags: Vec<SheetAnimTag> = Vec::with_capacity(clip_indices.len());
    let mut looped_flags: Vec<bool> = Vec::with_capacity(clip_indices.len());

    for ci in clip_indices {
        let Some(clip) = rig.animations.get(ci) else {
            continue;
        };
        let frame_count = ((clip.duration * fps).round() as usize).max(1);
        let warmup = if clip.looped && has_phys { 2 } else { 0 };
        let mut st = AnimationState::default();
        st.set_track(TrackEntry::new(0, ci));
        let (poses, _) = rig.bake_sequence(&st, clip.duration, frame_count, warmup, false);
        let rendered = render_sequence_parallel(
            &rig.skeleton,
            &poses,
            atlas,
            &render_cfg,
            None,
            None,
            None,
        );
        let from = all_frames.len();
        all_frames.extend(rendered);
        let to = all_frames.len().saturating_sub(1);
        tags.push(SheetAnimTag {
            name: clip.name.clone(),
            from,
            to,
            fps,
        });
        looped_flags.push(clip.looped);
    }

    let cols = if cfg.cols > 0 {
        cfg.cols
    } else {
        (all_frames.len() as f32).sqrt().ceil().max(1.0) as usize
    };
    let (mut sheet, rects, crop_x, crop_y, src_w, src_h, fw, fh) =
        pack_sprite_sheet_grid(&all_frames, cols, cfg.autocrop)?;
    if cfg.bleed > 0 {
        sheet.bleed_alpha_edges(cfg.bleed);
    }
    if cfg.premultiply {
        sheet.premultiply_alpha();
    }
    let (sw, sh) = (sheet.width, sheet.height);

    let out_p = out_dir.as_ref();
    fs::create_dir_all(out_p).map_err(|e| format!("mkdir {}: {e}", out_p.display()))?;
    let png_name = "master_sheet.png";
    let png_path = out_p.join(png_name);
    sheet.save_png(&png_path)?;

    let mut files = vec![png_name.to_string()];
    let crop = (crop_x, crop_y, src_w, src_h);
    let want_all = cfg.format == MasterSheetFormat::All;

    if want_all || cfg.format == MasterSheetFormat::Aseprite {
        let f = "master_sheet_aseprite.json";
        let j = generate_aseprite_json(png_name, sw, sh, &rects, crop, &tags, fps);
        write_file_bytes(&out_p.join(f), j.to_json_string(true).as_bytes())?;
        files.push(f.to_string());
    }
    if want_all || cfg.format == MasterSheetFormat::TexturePacker {
        let f = "master_sheet_texturepacker.json";
        let j = generate_texturepacker_json(png_name, sw, sh, &rects, crop, &tags, fps);
        write_file_bytes(&out_p.join(f), j.to_json_string(true).as_bytes())?;
        files.push(f.to_string());
    }
    if want_all || cfg.format == MasterSheetFormat::Godot {
        let f = "master_sheet_godot.tres";
        let margin = if fw < src_w || fh < src_h {
            Some((crop_x, crop_y, src_w - fw, src_h - fh))
        } else {
            None
        };
        let godot_anims: Vec<(&str, usize, usize, f32, bool)> = tags
            .iter()
            .zip(looped_flags.iter())
            .map(|(t, &lp)| (t.name.as_str(), t.from, t.to, t.fps, lp))
            .collect();
        let tres = generate_godot_spriteframes_tres_multi(png_name, &rects, margin, &godot_anims);
        write_file_bytes(&out_p.join(f), tres.as_bytes())?;
        files.push(f.to_string());
    }
    if want_all || cfg.format == MasterSheetFormat::Unity {
        let f = "master_sheet.png.meta";
        let px = (src_w as f32 * 0.5 - crop_x as f32) / fw.max(1) as f32;
        let py_unity = 1.0 - (src_h as f32 * 0.5 - crop_y as f32) / fh.max(1) as f32;
        let mut names = Vec::with_capacity(rects.len());
        for t in &tags {
            for fi in t.from..=t.to {
                names.push(format!("{}_{:04}", t.name, fi - t.from));
            }
        }
        let yaml = generate_unity_sprite_meta_named("master_sheet", sh, &rects, &names, (px, py_unity));
        write_file_bytes(&out_p.join(f), yaml.as_bytes())?;
        files.push(f.to_string());
    }

    Ok(MasterSheetReport {
        sheet_width: sw,
        sheet_height: sh,
        frame_width: fw,
        frame_height: fh,
        total_frames: all_frames.len(),
        clips: tags.into_iter().map(|t| (t.name, t.from, t.to)).collect(),
        files,
    })
}

fn write_file_bytes(path: &Path, bytes: &[u8]) -> Result<(), String> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent).map_err(|e| format!("mkdir {}: {e}", parent.display()))?;
    }
    fs::write(path, bytes).map_err(|e| format!("write {}: {e}", path.display()))
}

/// Export a zero-plugin Godot 4 `SpriteFrames` bundle: packed transparent sprite sheet PNG
/// (`out_png`) + standards-compliant Godot 4 `.tres` resource (`out_tres`), honoring `autocrop`.
#[allow(clippy::too_many_arguments)]
pub fn export_godot_spriteframes_tres(
    frames: &[RgbaImage],
    cols: usize,
    fps: f32,
    looped: bool,
    anim_name: &str,
    autocrop: bool,
    out_png: impl AsRef<Path>,
    out_tres: impl AsRef<Path>,
) -> Result<(u32, u32), String> {
    let (sheet, rects, crop_x, crop_y, src_w, src_h, fw, fh) =
        pack_sprite_sheet_grid(frames, cols, autocrop)?;
    let (sw, sh) = (sheet.width, sheet.height);
    sheet.save_png(&out_png)?;
    let img_name = out_png
        .as_ref()
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("spritesheet.png");
    let margin = if fw < src_w || fh < src_h {
        Some((crop_x, crop_y, src_w - fw, src_h - fh))
    } else {
        None
    };
    let tres = generate_godot_spriteframes_tres(img_name, anim_name, &rects, margin, fps, looped);
    write_file_bytes(out_tres.as_ref(), tres.as_bytes())?;
    Ok((sw, sh))
}

fn deterministic_guid(seed: &str) -> String {
    let fnv = |init: u64, salt: u8| -> u64 {
        let mut h = init ^ (salt as u64);
        for &b in seed.as_bytes() {
            h ^= b as u64;
            h = h.wrapping_mul(1_099_511_628_211);
        }
        h
    };
    let hi = fnv(0xcbf2_9ce4_8422_2325, 0x31);
    let lo = fnv(0x8422_2325_cbf2_9ce4, 0x7a);
    format!("{hi:016x}{lo:016x}")
}

/// Generate a zero-plugin Unity 2D `TextureImporter` `.png.meta` YAML slicing frames with
/// custom per-frame slice names (`names`) in Unity bottom-left Y-up coordinates.
pub fn generate_unity_sprite_meta_named(
    base_name: &str,
    sheet_height: u32,
    frame_rects: &[(u32, u32, u32, u32)],
    names: &[String],
    pivot: (f32, f32),
) -> String {
    use std::fmt::Write as _;
    let file_guid = deterministic_guid(&format!("unity_file:{base_name}"));
    let mut s = String::with_capacity(frame_rects.len() * 240 + 320);
    let _ = write!(
        s,
        "fileFormatVersion: 2\nguid: {file_guid}\nTextureImporter:\n  internalIDToNameTable: []\n  externalObjects: {{}}\n  serializedVersion: 12\n  textureType: 8\n  spriteMode: 2\n  spritePixelsToUnits: 100\n  alphaIsTransparency: 1\n  spriteSheet:\n    serializedVersion: 2\n    sprites:\n"
    );
    for (i, &(ox, oy, fw, fh)) in frame_rects.iter().enumerate() {
        let uy = sheet_height.saturating_sub(oy.saturating_add(fh));
        let sid = deterministic_guid(&format!("unity_sprite:{base_name}:{i}"));
        let fallback;
        let sname: &str = match names.get(i) {
            Some(n) if !n.is_empty() => n.as_str(),
            _ => {
                fallback = format!("{base_name}_{i:04}");
                &fallback
            }
        };
        let _ = write!(
            s,
            "    - serializedVersion: 2\n      name: {sname}\n      rect:\n        serializedVersion: 2\n        x: {ox}\n        y: {uy}\n        width: {fw}\n        height: {fh}\n      alignment: 9\n      pivot: {{x: {:.6}, y: {:.6}}}\n      border: {{x: 0, y: 0, z: 0, w: 0}}\n      spriteID: {sid}\n",
            pivot.0, pivot.1
        );
    }
    s
}

/// Generate a zero-plugin Unity 2D `TextureImporter` `.png.meta` YAML slicing every frame
/// in Unity bottom-left Y-up coordinates (`spriteMode: 2`, `alignment: 9`, exact `pivot`).
pub fn generate_unity_sprite_meta(
    base_name: &str,
    sheet_height: u32,
    frame_rects: &[(u32, u32, u32, u32)],
    pivot: (f32, f32),
) -> String {
    generate_unity_sprite_meta_named(base_name, sheet_height, frame_rects, &[], pivot)
}

/// Export a zero-plugin Unity 2D sprite sheet PNG + auto-sliced `.png.meta` YAML,
/// honoring `--autocrop` with exact bottom-left Y-up rect & pivot coordinates.
pub fn export_unity_sprite_meta(
    frames: &[RgbaImage],
    cols: usize,
    base_name: &str,
    autocrop: bool,
    out_png: impl AsRef<Path>,
    out_meta: impl AsRef<Path>,
) -> Result<(u32, u32), String> {
    let (sheet, rects, crop_x, crop_y, src_w, src_h, fw, fh) =
        pack_sprite_sheet_grid(frames, cols, autocrop)?;
    let (sw, sh) = (sheet.width, sheet.height);
    let px = (src_w as f32 * 0.5 - crop_x as f32) / fw.max(1) as f32;
    let py_top = (src_h as f32 * 0.5 - crop_y as f32) / fh.max(1) as f32;
    let py_unity = 1.0 - py_top;

    sheet.save_png(&out_png)?;
    let yaml = generate_unity_sprite_meta(base_name, sh, &rects, (px, py_unity));
    write_file_bytes(out_meta.as_ref(), yaml.as_bytes())?;
    Ok((sw, sh))
}

/// Generate a pure CSS `@keyframes` zero-JS sprite animation stylesheet and minimal drop-in HTML snippet.
/// Uses `steps(N)` for single-row strips and exact `steps(1, end)` per-frame coordinates for multi-row grids.
pub fn generate_css_sprite_animation(
    image_filename: &str,
    class_name: &str,
    sheet_w: u32,
    frame_rects: &[(u32, u32, u32, u32)],
    fps: f32,
    looped: bool,
) -> (String, String) {
    use std::fmt::Write as _;
    let n = frame_rects.len().max(1);
    let (fw, fh) = frame_rects.first().map_or((64, 64), |r| (r.2, r.3));
    let dur = (n as f32 / fps.max(1.0)).max(0.05);
    let iter_mode = if looped { "infinite" } else { "1 forwards" };
    let safe_cls: String = class_name
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '-' })
        .collect();
    let cls = if safe_cls.is_empty() { "tendo-sprite".to_string() } else { safe_cls };
    let safe_img = image_filename.replace('\\', "/").replace('"', "\\\"");
    let single_row = frame_rects.iter().all(|r| r.1 == 0);

    let mut css = String::with_capacity(n * 48 + 256);
    if single_row {
        let _ = write!(
            css,
            "@keyframes {cls}-play {{\n  from {{ background-position: 0px 0px; }}\n  to {{ background-position: -{sheet_w}px 0px; }}\n}}\n.{cls} {{\n  width: {fw}px;\n  height: {fh}px;\n  background-image: url(\"{safe_img}\");\n  background-repeat: no-repeat;\n  animation: {cls}-play {dur:.3}s steps({n}) {iter_mode};\n}}\n"
        );
    } else {
        let _ = writeln!(css, "@keyframes {cls}-play {{");
        for (i, &(x, y, _, _)) in frame_rects.iter().enumerate() {
            let pct = (i as f32 / n as f32) * 100.0;
            let _ = writeln!(css, "  {pct:.2}% {{ background-position: -{x}px -{y}px; }}");
        }
        if let Some(&(lx, ly, _, _)) = frame_rects.last() {
            let _ = writeln!(css, "  100% {{ background-position: -{lx}px -{ly}px; }}");
        }
        let _ = write!(
            css,
            "}}\n.{cls} {{\n  width: {fw}px;\n  height: {fh}px;\n  background-image: url(\"{safe_img}\");\n  background-repeat: no-repeat;\n  animation: {cls}-play {dur:.3}s steps(1, end) {iter_mode};\n}}\n"
        );
    }

    let html = format!(
        "<!DOCTYPE html>\n<html lang=\"en\">\n<head>\n<meta charset=\"utf-8\">\n<title>{cls}</title>\n<link rel=\"stylesheet\" href=\"{cls}.css\">\n</head>\n<body style=\"background:#141822;display:grid;place-items:center;min-height:100vh;margin:0\">\n  <div class=\"{cls}\"></div>\n</body>\n</html>\n"
    );
    (css, html)
}

/// Export a pure CSS `@keyframes` zero-JS sprite bundle: sprite sheet PNG + `.css` + minimal `.html`.
#[allow(clippy::too_many_arguments)]
pub fn export_css_sprite_animation(
    frames: &[RgbaImage],
    cols: usize,
    fps: f32,
    looped: bool,
    class_name: &str,
    autocrop: bool,
    out_png: impl AsRef<Path>,
    out_css: impl AsRef<Path>,
    out_html: impl AsRef<Path>,
) -> Result<(u32, u32), String> {
    let (sheet, rects, _, _, _, _, _, _) = pack_sprite_sheet_grid(frames, cols, autocrop)?;
    let (sw, sh) = (sheet.width, sheet.height);
    sheet.save_png(&out_png)?;
    let img_name = out_png
        .as_ref()
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("spritesheet.png");
    let (css, mut html) =
        generate_css_sprite_animation(img_name, class_name, sw, &rects, fps, looped);
    if let Some(css_name) = out_css.as_ref().file_name().and_then(|s| s.to_str()) {
        let default_href = format!("href=\"{class_name}.css\"");
        let actual_href = format!("href=\"{css_name}\"");
        html = html.replace(&default_href, &actual_href);
    }
    write_file_bytes(out_css.as_ref(), css.as_bytes())?;
    write_file_bytes(out_html.as_ref(), html.as_bytes())?;
    Ok((sw, sh))
}

/// Encode arbitrary bytes into standard RFC 4648 Base64 (zero external dependencies).
pub fn base64_encode(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = if chunk.len() > 1 { chunk[1] as u32 } else { 0 };
        let b2 = if chunk.len() > 2 { chunk[2] as u32 } else { 0 };
        let triple = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((triple >> 18) & 0x3F) as usize] as char);
        out.push(TABLE[((triple >> 12) & 0x3F) as usize] as char);
        out.push(if chunk.len() > 1 {
            TABLE[((triple >> 6) & 0x3F) as usize] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            TABLE[(triple & 0x3F) as usize] as char
        } else {
            '='
        });
    }
    out
}

fn html_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(ch),
        }
    }
    out
}

/// Interactive 2D parameter grid descriptor embedded into the HTML5 Canvas inspector.
#[derive(Debug, Clone)]
pub struct HtmlParamGrid2D {
    pub name_x: String,
    pub min_x: f32,
    pub max_x: f32,
    pub default_x: f32,
    pub steps_x: usize,
    pub name_y: String,
    pub min_y: f32,
    pub max_y: f32,
    pub default_y: f32,
    pub steps_y: usize,
    /// Starting frame index in the packed sprite sheet for the `steps_x * steps_y` row-major frames.
    pub frame_offset: usize,
}

/// Interactive 1D parameter slider descriptor embedded into the HTML5 Canvas inspector.
#[derive(Debug, Clone)]
pub struct HtmlParamSlider1D {
    pub name: String,
    pub min: f32,
    pub max: f32,
    pub default: f32,
    /// Starting frame index in the packed sprite sheet for `steps` frames spanning `min..=max`.
    pub frame_offset: usize,
    pub steps: usize,
}

/// Deformed `WarpDeformer` lattice cage overlay for a single HTML5 preview frame.
#[derive(Debug, Clone)]
pub struct HtmlWarpCageOverlay {
    pub name: String,
    pub cols: usize,
    pub rows: usize,
    /// Deformed control-point positions in frame pixel coordinates (row-major `cols * rows`).
    pub pts: Vec<[f32; 2]>,
}

/// Per-frame Skeleton Bone + CDT Mesh Wireframe + WarpDeformer Cage + Hitbox + Socket Points overlay data.
#[derive(Debug, Clone, Default)]
pub struct HtmlFrameOverlay {
    /// Bone segments `[x0, y0, x1, y1]` in frame pixel coordinates.
    pub bones: Vec<[f32; 4]>,
    /// Deduplicated CDT mesh wireframe edges `[x0, y0, x1, y1]` in frame pixel coordinates.
    pub mesh_edges: Vec<[f32; 4]>,
    /// Active `WarpDeformer` lattice cages in frame pixel coordinates.
    pub warp_cages: Vec<HtmlWarpCageOverlay>,
    /// Active `Attachment::BoundingBox` polygon hitboxes/hurtboxes in frame pixel coordinates.
    pub hitboxes: Vec<Vec<[f32; 2]>>,
    /// Active `Attachment::Point` VFX/weapon socket points `[px, py, world_rot_deg]`.
    pub points: Vec<[f32; 3]>,
}

/// Named Skin track descriptor embedded in the HTML5 Canvas inspector.
#[derive(Debug, Clone)]
pub struct HtmlSkinTrack {
    pub name: String,
    /// Starting frame index in the packed sprite sheet for this skin's animation track.
    pub frame_offset: usize,
    /// Number of frames in this skin's animation track.
    pub frame_count: usize,
}

/// Timed Animation Event descriptor that fires a floating toast + event log entry in HTML5.
#[derive(Debug, Clone)]
pub struct HtmlAnimEvent {
    /// Frame index (`0..anim_frame_count`) where the event triggers.
    pub frame: usize,
    /// Event timestamp in seconds.
    pub time: f32,
    pub name: String,
    pub detail: String,
}

/// Optional 2.5D Live2D/Spine interactive inspector bundle embedded into an HTML5 preview.
#[derive(Debug, Clone, Default)]
pub struct HtmlParamPanel {
    /// Number of leading frames that belong to the animation timeline (`0..anim_frame_count`).
    pub anim_frame_count: usize,
    pub grid_2d: Option<HtmlParamGrid2D>,
    pub sliders_1d: Vec<HtmlParamSlider1D>,
    /// Optional per-frame Skeleton Bone + CDT Mesh Wireframe + WarpDeformer Cage overlays.
    pub overlays: Vec<HtmlFrameOverlay>,
    /// Optional Named Skin selector tracks (`default` + custom skins).
    pub skins: Vec<HtmlSkinTrack>,
    /// Optional multi-animation selector tracks (enables live Crossfade switching in HTML5).
    pub anims: Vec<HtmlSkinTrack>,
    /// Optional timed Animation Events that fire floating toasts + live event log entries.
    pub events: Vec<HtmlAnimEvent>,
}

#[inline]
fn round1(v: f32) -> f32 {
    (v * 10.0).round() * 0.1
}

/// Extract per-frame Skeleton Bone, CDT Mesh Wireframe, and WarpDeformer Cage overlays
/// projected into frame pixel coordinates matching `RenderConfig`.
pub fn extract_html_frame_overlay(
    skel: &SkeletonData,
    pose: &SkeletonPose,
    cfg: &RenderConfig,
) -> HtmlFrameOverlay {
    let hw = cfg.width as f32 * 0.5;
    let hh = cfg.height as f32 * 0.5;
    let to_px = |p: Vec2| -> [f32; 2] {
        [
            round1(hw + (p.x - cfg.camera_center.x) * cfg.zoom),
            round1(hh - (p.y - cfg.camera_center.y) * cfg.zoom),
        ]
    };

    // 1. Bones
    let mut bones = Vec::with_capacity(skel.bones.len());
    for (bi, bdata) in skel.bones.iter().enumerate() {
        let Some(bpose) = pose.bones.get(bi) else {
            continue;
        };
        let wmat = bpose.world;
        let p0 = to_px(Vec2::new(wmat.tx, wmat.ty));
        let tip_world = if bdata.length > 0.5 {
            wmat.transform_point(Vec2::new(bdata.length, 0.0))
        } else {
            Vec2::new(wmat.tx, wmat.ty)
        };
        let p1 = to_px(tip_world);
        bones.push([p0[0], p0[1], p1[0], p1[1]]);
    }

    // 2. Deduplicated CDT Mesh Wireframe edges
    let mut mesh_edges = Vec::new();
    for (si, slot) in skel.slots.iter().enumerate() {
        let Some(spose) = pose.slots.get(si) else {
            continue;
        };
        let Some(att_name) = spose.attachment.as_deref() else {
            continue;
        };
        let Some(Attachment::Mesh(mesh)) =
            skel.get_attachment(pose.active_skin.as_deref(), &slot.name, att_name)
        else {
            continue;
        };
        let deformed = deform_mesh_vertices(skel, pose, &slot.name, slot.bone_index, mesh);
        let mut edges: Vec<(u32, u32)> = Vec::with_capacity(mesh.triangles.len() * 3);
        for &[a, b, c] in &mesh.triangles {
            for (u, v) in [(a, b), (b, c), (c, a)] {
                edges.push(if u < v { (u, v) } else { (v, u) });
            }
        }
        crate::math::compact_sort(&mut edges);
        edges.dedup();
        for (u, v) in edges {
            if let (Some(&va), Some(&vb)) = (deformed.get(u as usize), deformed.get(v as usize)) {
                let pa = to_px(va);
                let pb = to_px(vb);
                mesh_edges.push([pa[0], pa[1], pb[0], pb[1]]);
            }
        }
    }

    // 3. WarpDeformer lattice cages
    let mut warp_cages = Vec::with_capacity(skel.warp_deformers.len());
    for wd in &skel.warp_deformers {
        let dyn_off = pose.warp_offsets.get(&wd.name);
        let mut pts = Vec::with_capacity(wd.cols * wd.rows);
        for r in 0..wd.rows {
            for c in 0..wd.cols {
                let idx = r * wd.cols + c;
                let mut wp = wd.rest_control_point(c, r);
                if let Some(&ro) = wd.rest_offsets.get(idx) {
                    wp += ro;
                }
                if let Some(d) = dyn_off.and_then(|v| v.get(idx)) {
                    wp += *d;
                }
                pts.push(to_px(wp));
            }
        }
        warp_cages.push(HtmlWarpCageOverlay {
            name: wd.name.clone(),
            cols: wd.cols,
            rows: wd.rows,
            pts,
        });
    }

    // 4. Active Spine 4.2 BoundingBox hitboxes/hurtboxes
    let hitboxes: Vec<Vec<[f32; 2]>> = skel
        .compute_world_hitboxes(pose)
        .into_iter()
        .map(|hb| hb.vertices.into_iter().map(to_px).collect())
        .collect();

    // 5. Active Spine 4.2 Point socket crosshairs
    let points: Vec<[f32; 3]> = skel
        .compute_world_points(pose)
        .into_iter()
        .map(|wp| {
            let px = to_px(wp.position);
            [px[0], px[1], round1(wp.rotation)]
        })
        .collect();

    HtmlFrameOverlay {
        bones,
        mesh_edges,
        warp_cages,
        hitboxes,
        points,
    }
}

/// Extract timed Animation Events mapped to frame indices for the HTML5 inspector toast & log.
pub fn extract_html_anim_events(clip: &AnimationClip, anim_frame_count: usize) -> Vec<HtmlAnimEvent> {
    if anim_frame_count == 0 || clip.events.is_empty() {
        return Vec::new();
    }
    let dur = clip.duration.max(1e-4);
    let max_idx = anim_frame_count.saturating_sub(1);
    let mut out: Vec<HtmlAnimEvent> = clip
        .events
        .iter()
        .map(|ev| {
            let t_norm = (ev.time / dur).clamp(0.0, 1.0);
            let frame = ((t_norm * max_idx as f32).round() as usize).min(max_idx);
            let mut parts = Vec::new();
            if !ev.string_value.is_empty() {
                parts.push(ev.string_value.clone());
            }
            if ev.int_value != 0 {
                parts.push(format!("int={}", ev.int_value));
            }
            if ev.float_value.abs() > 1e-4 {
                parts.push(format!("float={:.2}", ev.float_value));
            }
            HtmlAnimEvent {
                frame,
                time: ev.time,
                name: ev.name.clone(),
                detail: parts.join(" · "),
            }
        })
        .collect();
    crate::math::compact_sort_stable_by(&mut out, |a, b| {
        a.frame.cmp(&b.frame).then_with(|| a.time.total_cmp(&b.time))
    });
    out
}

/// Build a full interactive HTML5 Live2D/Spine inspector frame bundle from a `RigAsset`:
/// includes main animation frames, per-frame Bones/Mesh/Warp overlays, Named Skin tracks,
/// 2.5D ParamRig grid/slider poses, and timed Animation Events.
pub fn build_html_inspector_bundle(
    rig: &RigAsset,
    atlas: &TextureAtlas,
    anim_idx: usize,
    cfg: &RenderConfig,
    fps: f32,
    motion_blur: usize,
) -> Result<(Vec<RgbaImage>, HtmlParamPanel), String> {
    let clip = rig
        .animations
        .get(anim_idx)
        .ok_or("animation index out of range for HTML5 inspector")?;
    let n_frames = ((clip.duration * fps.max(1.0)).round() as usize).clamp(4, 300);

    let mut st = AnimationState::default();
    st.set_track(TrackEntry::new(0, anim_idx));
    let (base_poses, _) = rig.bake_sequence(&st, clip.duration, n_frames, 2, false);
    let base_frames = if motion_blur > 1 {
        render_motion_blur_sequence_parallel(rig, &st, atlas, clip.duration, n_frames, motion_blur, cfg)
    } else {
        render_sequence_parallel(
            &rig.skeleton,
            &base_poses,
            atlas,
            cfg,
            Some(&rig.constraints),
            None,
            None,
        )
    };

    let mut all_frames = base_frames;
    let mut overlays: Vec<HtmlFrameOverlay> = base_poses
        .iter()
        .map(|p| extract_html_frame_overlay(&rig.skeleton, p, cfg))
        .collect();

    // Named Skins (render each extra named skin track if skeleton defines named skins)
    let mut skins = Vec::new();
    if !rig.skeleton.skins.is_empty() {
        skins.push(HtmlSkinTrack {
            name: "default".into(),
            frame_offset: 0,
            frame_count: n_frames,
        });
        let mut skin_names: Vec<String> = rig.skeleton.skins.iter().map(|s| s.name.clone()).collect();
        crate::math::compact_sort(&mut skin_names);
        for sname in skin_names {
            let off = all_frames.len();
            let skin_poses: Vec<SkeletonPose> = base_poses
                .iter()
                .map(|p| {
                    let mut sp = p.clone();
                    sp.active_skin = Some(sname.clone());
                    sp
                })
                .collect();
            let sframes = render_sequence_parallel(
                &rig.skeleton,
                &skin_poses,
                atlas,
                cfg,
                Some(&rig.constraints),
                None,
                None,
            );
            for sp in &skin_poses {
                overlays.push(extract_html_frame_overlay(&rig.skeleton, sp, cfg));
            }
            all_frames.extend(sframes);
            skins.push(HtmlSkinTrack {
                name: sname,
                frame_offset: off,
                frame_count: n_frames,
            });
        }
    }

    // Multi-animation tracks (up to 4 clips for smooth Crossfade switching in HTML5 inspector)
    let mut anims = Vec::new();
    if rig.animations.len() > 1 {
        anims.push(HtmlSkinTrack {
            name: clip.name.clone(),
            frame_offset: 0,
            frame_count: n_frames,
        });
        for (other_i, other) in rig.animations.iter().enumerate() {
            if other_i == anim_idx || anims.len() >= 4 {
                continue;
            }
            let off = all_frames.len();
            let on_frames = ((other.duration * fps.max(1.0)).round() as usize).clamp(4, 120);
            let mut ost = AnimationState::default();
            ost.set_track(TrackEntry::new(0, other_i));
            let (oposes, _) = rig.bake_sequence(&ost, other.duration, on_frames, 1, false);
            let oframes = render_sequence_parallel(
                &rig.skeleton,
                &oposes,
                atlas,
                cfg,
                Some(&rig.constraints),
                None,
                None,
            );
            for op in &oposes {
                overlays.push(extract_html_frame_overlay(&rig.skeleton, op, cfg));
            }
            all_frames.extend(oframes);
            anims.push(HtmlSkinTrack {
                name: other.name.clone(),
                frame_offset: off,
                frame_count: on_frames,
            });
        }
    }

    // 2.5D ParamRig sliders / 2D parameter grid
    let mut panel = HtmlParamPanel {
        anim_frame_count: n_frames,
        grid_2d: None,
        sliders_1d: Vec::new(),
        overlays,
        skins,
        anims,
        events: extract_html_anim_events(clip, n_frames),
    };

    if !rig.skeleton.param_rig.is_empty() {
        let mut sample_poses = Vec::new();
        for grid in &rig.skeleton.param_rig.grids {
            if let Some(py) = &grid.param_y
                && panel.grid_2d.is_none()
            {
                let sx = 3usize;
                let sy = 3usize;
                let off = all_frames.len() + sample_poses.len();
                for iy in 0..sy {
                    let vy = py.min + (py.max - py.min) * (iy as f32 / (sy - 1) as f32);
                    for ix in 0..sx {
                        let vx = grid.param_x.min
                            + (grid.param_x.max - grid.param_x.min)
                                * (ix as f32 / (sx - 1) as f32);
                        let mut p = SkeletonPose::from_data(&rig.skeleton);
                        let vals = crate::math::SmallMap::from([
                            (grid.param_x.name.clone(), vx),
                            (py.name.clone(), vy),
                        ]);
                        rig.evaluate_params(&mut p, &vals);
                        sample_poses.push(p);
                    }
                }
                panel.grid_2d = Some(HtmlParamGrid2D {
                    name_x: grid.param_x.name.clone(),
                    min_x: grid.param_x.min,
                    max_x: grid.param_x.max,
                    default_x: grid.param_x.default,
                    steps_x: sx,
                    name_y: py.name.clone(),
                    min_y: py.min,
                    max_y: py.max,
                    default_y: py.default,
                    steps_y: sy,
                    frame_offset: off,
                });
            } else if grid.param_y.is_none() {
                let steps = 5usize;
                let off = all_frames.len() + sample_poses.len();
                for i in 0..steps {
                    let vx = grid.param_x.min
                        + (grid.param_x.max - grid.param_x.min) * (i as f32 / (steps - 1) as f32);
                    let mut p = SkeletonPose::from_data(&rig.skeleton);
                    let vals = crate::math::SmallMap::from([(grid.param_x.name.clone(), vx)]);
                    rig.evaluate_params(&mut p, &vals);
                    sample_poses.push(p);
                }
                panel.sliders_1d.push(HtmlParamSlider1D {
                    name: grid.param_x.name.clone(),
                    min: grid.param_x.min,
                    max: grid.param_x.max,
                    default: grid.param_x.default,
                    frame_offset: off,
                    steps,
                });
            }
        }
        if !sample_poses.is_empty() {
            let pframes = render_sequence_parallel(
                &rig.skeleton,
                &sample_poses,
                atlas,
                cfg,
                Some(&rig.constraints),
                None,
                None,
            );
            for sp in &sample_poses {
                panel
                    .overlays
                    .push(extract_html_frame_overlay(&rig.skeleton, sp, cfg));
            }
            all_frames.extend(pframes);
        }
    }

    Ok((all_frames, panel))
}

/// Generate a self-contained single-file HTML5 Canvas animation preview embedding the packed
/// atlas PNG as base64 + frame metadata, with Play/Pause, timeline scrubber, FPS toggle,
/// checkerboard/dark/light background switcher, and zoom controls (zero external CDN deps).
pub fn generate_html_preview(
    frames: &[RgbaImage],
    cols: usize,
    fps: f32,
    title: &str,
) -> Result<String, String> {
    generate_html_preview_with_params(frames, cols, fps, title, None)
}

/// Generate a self-contained single-file HTML5 Canvas preview with optional interactive
/// Live2D-style 2.5D parameter sliders, Skeleton Bone + CDT Mesh + WarpDeformer Cage overlays,
/// Named Skin selector, and Animation Event firing toast & log (100% zero-CDN offline HTML5).
pub fn generate_html_preview_with_params(
    frames: &[RgbaImage],
    cols: usize,
    fps: f32,
    title: &str,
    params: Option<&HtmlParamPanel>,
) -> Result<String, String> {
    if frames.is_empty() {
        return Err("generate_html_preview requires >= 1 frame".into());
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
            ("i", JsonValue::int(idx as i64)),
            ("x", JsonValue::int(ox as i64)),
            ("y", JsonValue::int(oy as i64)),
            ("w", JsonValue::int(fw as i64)),
            ("h", JsonValue::int(fh as i64)),
        ]));
    }

    let anim_count = params
        .map(|p| {
            if p.anim_frame_count == 0 {
                frames.len()
            } else {
                p.anim_frame_count.clamp(1, frames.len())
            }
        })
        .unwrap_or(frames.len());

    let params_json = if let Some(panel) = params
        && (panel.grid_2d.is_some() || !panel.sliders_1d.is_empty())
    {
        let g2 = match &panel.grid_2d {
            Some(g) => JsonValue::obj(vec![
                ("nx", JsonValue::String(g.name_x.clone())),
                ("minX", JsonValue::num(g.min_x)),
                ("maxX", JsonValue::num(g.max_x)),
                ("defX", JsonValue::num(g.default_x)),
                ("sx", JsonValue::int(g.steps_x as i64)),
                ("ny", JsonValue::String(g.name_y.clone())),
                ("minY", JsonValue::num(g.min_y)),
                ("maxY", JsonValue::num(g.max_y)),
                ("defY", JsonValue::num(g.default_y)),
                ("sy", JsonValue::int(g.steps_y as i64)),
                ("off", JsonValue::int(g.frame_offset as i64)),
            ]),
            None => JsonValue::Null,
        };
        let s1: Vec<JsonValue> = panel
            .sliders_1d
            .iter()
            .map(|s| {
                JsonValue::obj(vec![
                    ("name", JsonValue::String(s.name.clone())),
                    ("min", JsonValue::num(s.min)),
                    ("max", JsonValue::num(s.max)),
                    ("def", JsonValue::num(s.default)),
                    ("off", JsonValue::int(s.frame_offset as i64)),
                    ("steps", JsonValue::int(s.steps as i64)),
                ])
            })
            .collect();
        JsonValue::obj(vec![("grid2d", g2), ("sliders1d", JsonValue::Array(s1))])
    } else {
        JsonValue::Null
    };

    let overlays_json = if let Some(panel) = params
        && !panel.overlays.is_empty()
    {
        let arr: Vec<JsonValue> = panel
            .overlays
            .iter()
            .map(|ov| {
                let mut bflat = Vec::with_capacity(ov.bones.len() * 4);
                for seg in &ov.bones {
                    for &v in seg {
                        bflat.push(JsonValue::num(v));
                    }
                }
                let mut mflat = Vec::with_capacity(ov.mesh_edges.len() * 4);
                for seg in &ov.mesh_edges {
                    for &v in seg {
                        mflat.push(JsonValue::num(v));
                    }
                }
                let cages: Vec<JsonValue> = ov
                    .warp_cages
                    .iter()
                    .map(|w| {
                        let mut pflat = Vec::with_capacity(w.pts.len() * 2);
                        for pt in &w.pts {
                            pflat.push(JsonValue::num(pt[0]));
                            pflat.push(JsonValue::num(pt[1]));
                        }
                        JsonValue::obj(vec![
                            ("n", JsonValue::String(w.name.clone())),
                            ("c", JsonValue::int(w.cols as i64)),
                            ("r", JsonValue::int(w.rows as i64)),
                            ("p", JsonValue::Array(pflat)),
                        ])
                    })
                    .collect();
                let hboxes: Vec<JsonValue> = ov
                    .hitboxes
                    .iter()
                    .map(|poly| {
                        let mut pflat = Vec::with_capacity(poly.len() * 2);
                        for pt in poly {
                            pflat.push(JsonValue::num(pt[0]));
                            pflat.push(JsonValue::num(pt[1]));
                        }
                        JsonValue::Array(pflat)
                    })
                    .collect();
                let mut ptflat = Vec::with_capacity(ov.points.len() * 3);
                for pt in &ov.points {
                    ptflat.push(JsonValue::num(pt[0]));
                    ptflat.push(JsonValue::num(pt[1]));
                    ptflat.push(JsonValue::num(pt[2]));
                }
                JsonValue::obj(vec![
                    ("b", JsonValue::Array(bflat)),
                    ("m", JsonValue::Array(mflat)),
                    ("w", JsonValue::Array(cages)),
                    ("h", JsonValue::Array(hboxes)),
                    ("pt", JsonValue::Array(ptflat)),
                ])
            })
            .collect();
        JsonValue::Array(arr)
    } else {
        JsonValue::Null
    };

    let serialize_tracks = |tracks: &[HtmlSkinTrack]| -> JsonValue {
        if tracks.is_empty() {
            JsonValue::Null
        } else {
            JsonValue::Array(
                tracks
                    .iter()
                    .map(|tr| {
                        JsonValue::obj(vec![
                            ("name", JsonValue::String(tr.name.clone())),
                            ("off", JsonValue::int(tr.frame_offset as i64)),
                            ("cnt", JsonValue::int(tr.frame_count as i64)),
                        ])
                    })
                    .collect(),
            )
        }
    };
    let skins_json = params.map_or(JsonValue::Null, |p| serialize_tracks(&p.skins));
    let anims_json = params.map_or(JsonValue::Null, |p| serialize_tracks(&p.anims));

    let events_json = if let Some(panel) = params
        && !panel.events.is_empty()
    {
        JsonValue::Array(
            panel
                .events
                .iter()
                .map(|ev| {
                    JsonValue::obj(vec![
                        ("f", JsonValue::int(ev.frame as i64)),
                        ("t", JsonValue::num(ev.time)),
                        ("name", JsonValue::String(ev.name.clone())),
                        ("detail", JsonValue::String(ev.detail.clone())),
                    ])
                })
                .collect(),
        )
    } else {
        JsonValue::Null
    };

    let png_b64 = base64_encode(&sheet.encode_png());
    let meta_json = JsonValue::obj(vec![
        ("title", JsonValue::String(title.to_string())),
        ("fps", JsonValue::num(fps.max(1.0))),
        ("animCount", JsonValue::int(anim_count as i64)),
        ("frameWidth", JsonValue::int(fw as i64)),
        ("frameHeight", JsonValue::int(fh as i64)),
        ("sheetWidth", JsonValue::int(sw as i64)),
        ("sheetHeight", JsonValue::int(sh as i64)),
        ("frames", JsonValue::Array(meta_frames)),
        ("params", params_json),
        ("overlays", overlays_json),
        ("skins", skins_json),
        ("anims", anims_json),
        ("events", events_json),
    ])
    .to_json_string(false);

    let safe_title = html_escape(title);
    let default_fps = fps.max(1.0).round() as u32;

    Ok(format!(
        r##"<!DOCTYPE html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width,initial-scale=1">
<title>{safe_title} — Tendo HTML5 Preview</title>
<style>*{{box-sizing:border-box;margin:0;padding:0}}body{{background:#0f1219;color:#e4ebf7;font-family:system-ui,sans-serif;display:flex;flex-direction:column;min-height:100vh}}header{{display:flex;align-items:center;justify-content:space-between;padding:12px 18px;background:#171c28;border-bottom:1px solid #283146;gap:12px;flex-wrap:wrap}}header h1{{font-size:15px;font-weight:600;letter-spacing:.3px}}.hdr-right,.row{{display:flex;align-items:center;gap:10px;flex-wrap:wrap}}.badge,.evt-toast,.param-row label,.evt-log,#status{{font-family:ui-monospace,monospace}}.badge{{font-size:12px;color:#8fa6cc}}select,button{{background:#232b3e;color:#e4ebf7;border:1px solid #35425e;border-radius:6px;padding:4px 9px;font-size:12px;cursor:pointer}}button:hover{{background:#2e3952}}button.active{{background:#3b82f6;border-color:#60a5fa;color:#fff}}main{{flex:1;display:flex;align-items:center;justify-content:center;overflow:auto;padding:24px;gap:20px;flex-wrap:wrap}}.stage{{position:relative;border-radius:10px;overflow:hidden;box-shadow:0 14px 40px rgba(0,0,0,.45);border:1px solid #2a344a}}.stage.bg-checker{{background-color:#262c3a;background-image:linear-gradient(45deg,#333b4e 25%,transparent 25%),linear-gradient(-45deg,#333b4e 25%,transparent 25%),linear-gradient(45deg,transparent 75%,#333b4e 75%),linear-gradient(-45deg,transparent 75%,#333b4e 75%);background-size:24px 24px;background-position:0 0,0 12px,12px -12px,-12px 0}}.stage.bg-dark{{background:#121620}}.stage.bg-light{{background:#f0f3f8}}canvas{{display:block}}.evt-toast{{position:absolute;top:10px;left:50%;transform:translateX(-50%) translateY(-6px);background:rgba(20,27,42,.92);color:#ffd479;border:1px solid #f59e0b;border-radius:999px;padding:4px 12px;font-size:12px;pointer-events:none;opacity:0;transition:opacity .18s,transform .18s;white-space:nowrap}}.evt-toast.show{{opacity:1;transform:translateX(-50%) translateY(0)}}.inspector-col{{display:flex;flex-direction:column;gap:14px}}.param-panel,.evt-panel{{display:none;flex-direction:column;gap:10px;background:#171c28;border:1px solid #283146;border-radius:10px;padding:14px 16px;min-width:250px;max-width:300px}}.param-panel.visible,.evt-panel.visible{{display:flex}}.param-panel h2,.evt-panel h2{{font-size:12px;color:#9bb3d9;text-transform:uppercase;letter-spacing:.7px;display:flex;justify-content:space-between;align-items:center}}.param-row{{display:flex;flex-direction:column;gap:4px}}.param-row label{{font-size:12px;display:flex;justify-content:space-between;color:#cddcf5}}.param-row input,.scrubber{{accent-color:#58a6ff;cursor:pointer}}.param-row input{{width:100%}}.evt-log{{max-height:170px;overflow-y:auto;display:flex;flex-direction:column;gap:4px;font-size:11px}}.evt-row{{background:#1f2738;border-left:2px solid #f59e0b;padding:4px 7px;border-radius:4px;color:#dbe7fa;cursor:pointer}}.evt-row .t{{color:#8fa6cc;margin-right:6px}}footer{{background:#171c28;border-top:1px solid #283146;padding:12px 18px;display:flex;flex-direction:column;gap:10px}}.scrubber{{flex:1;min-width:180px}}.grp{{display:flex;align-items:center;gap:4px}}.lbl{{font-size:11px;color:#8fa6cc;text-transform:uppercase;letter-spacing:.6px;margin-right:4px}}#status{{font-size:12px;color:#b8cae6;min-width:155px;text-align:right}}</style></head><body>
<header><h1>{safe_title}</h1><div class="hdr-right">
<div class="grp" id="anim-grp" style="display:none"><span class="lbl">Anim</span><select id="anim-select"></select></div>
<div class="grp" id="xf-grp"><span class="lbl">Crossfade</span><select id="xf-select"><option value="0">0ms</option><option value="150">150ms</option><option value="250" selected>250ms</option><option value="400">400ms</option></select></div>
<div class="grp" id="skin-grp" style="display:none"><span class="lbl">Skin</span><select id="skin-select"></select></div>
<span class="badge" id="meta-info"></span></div></header>
<main><div class="stage bg-checker" id="stage"><canvas id="cv"></canvas><div class="evt-toast" id="evt-toast"></div></div>
<div class="inspector-col">
<aside class="param-panel" id="param-panel"><h2><span>2.5D Parameters</span><button id="btn-param-reset">Reset</button></h2><div id="param-sliders"></div></aside>
<aside class="evt-panel" id="evt-panel"><h2><span id="evt-title">Events</span><button id="btn-evt-clear">Clear</button></h2><div class="evt-log" id="evt-log"></div></aside>
</div></main>
<footer><div class="row"><div class="grp"><button id="btn-play" class="active">Pause</button><button id="btn-prev" title="Previous frame">&lsaquo;</button><button id="btn-next" title="Next frame">&rsaquo;</button></div>
<input class="scrubber" id="scrub" type="range" min="0" max="0" value="0" step="1"><span id="status">F01 / 01 &middot; 0.00s</span></div>
<div class="row" style="justify-content:space-between">
<div class="grp" id="ov-grp" style="display:none"><span class="lbl">Overlay</span><button id="ov-bones">Bones</button><button id="ov-mesh">Mesh</button><button id="ov-warp">Warp</button><button id="ov-hitbox">Hitbox</button><button id="ov-points">Points</button><button id="ov-onion">Onion</button></div>
<div class="grp" id="fps-grp"><span class="lbl">FPS</span></div>
<div class="grp" id="bg-grp"><span class="lbl">BG</span><button data-bg="bg-checker" class="active">Checker</button><button data-bg="bg-dark">Dark</button><button data-bg="bg-light">Light</button></div>
<div class="grp" id="zoom-grp"><span class="lbl">Zoom</span><button data-zoom="0.5">0.5&times;</button><button data-zoom="1" class="active">1&times;</button><button data-zoom="1.5">1.5&times;</button><button data-zoom="2">2&times;</button><button data-zoom="3">3&times;</button></div>
</div></footer>
<script>
const META={meta_json},ATLAS_URI="data:image/png;base64,{png_b64}",$=id=>document.getElementById(id),$$=s=>document.querySelectorAll(s);
const cv=$("cv"),ctx=cv.getContext("2d"),stage=$("stage"),scrub=$("scrub"),statusEl=$("status"),btnPlay=$("btn-play"),metaInfo=$("meta-info"),evtToast=$("evt-toast"),evtLog=$("evt-log"),img=new Image();
let animN=META.animCount||META.frames.length,skinOff=0,xfPrev=-1,xfT=0,xfDur=0.25,playing=true,curFrame=0,lastEvtFrame=-1,paramFrame=null,curFps=META.fps||60,zoom=1,accum=0,lastTs=0,toastTimer=0;
let showBones=false,showMesh=false,showWarp=false,showHitbox=false,showPoints=false,showOnion=false;
const ghostCv=document.createElement("canvas"),ghostCtx=ghostCv.getContext("2d");
$("xf-select").onchange=e=>{{xfDur=(parseInt(e.target.value,10)||0)/1000;}};
function startXfade(p){{if(xfDur>0){{xfPrev=p;xfT=0;}}else xfPrev=-1;}}
scrub.max=Math.max(0,animN-1);
metaInfo.textContent=META.frameWidth+"x"+META.frameHeight+" | "+animN+" anim frames | Atlas "+META.sheetWidth+"x"+META.sheetHeight;
const fpsGrp=$("fps-grp");
[...new Set([12,24,30,60,{default_fps}])].sort((a,b)=>a-b).forEach(f=>{{const b=document.createElement("button");b.textContent=f+"fps";if(Math.abs(f-curFps)<0.5)b.classList.add("active");b.onclick=()=>{{curFps=f;fpsGrp.querySelectorAll("button").forEach(x=>x.classList.toggle("active",x===b));}};fpsGrp.appendChild(b);}});
$$("#bg-grp button").forEach(b=>{{b.onclick=()=>{{stage.className="stage "+b.dataset.bg;$$("#bg-grp button").forEach(x=>x.classList.toggle("active",x===b));}};}});
function bindTrackSel(list,gid,sid,reset){{if(!list||!list.length)return;const g=$(gid),s=$(sid);g.style.display="flex";list.forEach((tr,i)=>{{const o=document.createElement("option");o.value=i;o.textContent=tr.name;s.appendChild(o);}});s.onchange=()=>{{const prev=skinOff+curFrame,tr=list[parseInt(s.value,10)||0];skinOff=tr.off||0;animN=tr.cnt||animN;scrub.max=Math.max(0,animN-1);curFrame=reset?0:curFrame%animN;paramFrame=null;if(reset)lastEvtFrame=-1;startXfade(prev);draw();}};}}
bindTrackSel(META.anims,"anim-grp","anim-select",true);
bindTrackSel(META.skins,"skin-grp","skin-select",false);
if((META.overlays&&META.overlays.length)||animN>1){{$("ov-grp").style.display="flex";const bindOv=(id,g,s)=>{{const b=$(id);b.onclick=()=>{{s(!g());b.classList.toggle("active",g());draw();}};}};bindOv("ov-bones",()=>showBones,v=>showBones=v);bindOv("ov-mesh",()=>showMesh,v=>showMesh=v);bindOv("ov-warp",()=>showWarp,v=>showWarp=v);bindOv("ov-hitbox",()=>showHitbox,v=>showHitbox=v);bindOv("ov-points",()=>showPoints,v=>showPoints=v);bindOv("ov-onion",()=>showOnion,v=>showOnion=v);}}
const evtsByFrame=new Map();
if(META.events&&META.events.length){{$("evt-panel").classList.add("visible");$("evt-title").textContent="Events ("+META.events.length+")";META.events.forEach(ev=>{{if(!evtsByFrame.has(ev.f))evtsByFrame.set(ev.f,[]);evtsByFrame.get(ev.f).push(ev);}});$("btn-evt-clear").onclick=()=>{{evtLog.innerHTML="";}};}}
function fireEventsForFrame(fi){{if(!evtsByFrame.has(fi)||fi===lastEvtFrame)return;lastEvtFrame=fi;const list=evtsByFrame.get(fi);evtToast.textContent="\u26a1 "+list.map(e=>e.detail?e.name+" ("+e.detail+")":e.name).join(" | ");evtToast.classList.add("show");clearTimeout(toastTimer);toastTimer=setTimeout(()=>evtToast.classList.remove("show"),950);list.forEach(e=>{{const row=document.createElement("div");row.className="evt-row";row.innerHTML="<span class='t'>F"+String(e.f+1).padStart(2,"0")+" "+e.t.toFixed(2)+"s</span><b>"+e.name+"</b>"+(e.detail?" "+e.detail:"");row.onclick=()=>{{paramFrame=null;setPlaying(false);curFrame=e.f;lastEvtFrame=-1;draw();}};evtLog.prepend(row);while(evtLog.children.length>24)evtLog.lastChild.remove();}});}}
function drawOverlay(idx){{if(!META.overlays||(!showBones&&!showMesh&&!showWarp&&!showHitbox&&!showPoints))return;const ov=META.overlays[idx];if(!ov)return;ctx.save();ctx.scale(zoom,zoom);
if(showMesh&&ov.m&&ov.m.length){{ctx.strokeStyle="rgba(56,232,180,0.58)";ctx.lineWidth=0.9/zoom;ctx.beginPath();for(let i=0;i+3<ov.m.length;i+=4){{ctx.moveTo(ov.m[i],ov.m[i+1]);ctx.lineTo(ov.m[i+2],ov.m[i+3]);}}ctx.stroke();}}
if(showWarp&&ov.w&&ov.w.length){{ctx.strokeStyle="rgba(220,120,255,0.88)";ctx.fillStyle="#f0a8ff";ctx.lineWidth=1.2/zoom;ov.w.forEach(w=>{{const c=w.c,r=w.r,p=w.p,pt=(ci,ri)=>[p[(ri*c+ci)*2],p[(ri*c+ci)*2+1]];ctx.beginPath();for(let ri=0;ri<r;ri++)for(let ci=0;ci<c-1;ci++){{const a=pt(ci,ri),b=pt(ci+1,ri);ctx.moveTo(a[0],a[1]);ctx.lineTo(b[0],b[1]);}}for(let ci=0;ci<c;ci++)for(let ri=0;ri<r-1;ri++){{const a=pt(ci,ri),b=pt(ci,ri+1);ctx.moveTo(a[0],a[1]);ctx.lineTo(b[0],b[1]);}}ctx.stroke();for(let i=0;i+1<p.length;i+=2){{ctx.beginPath();ctx.arc(p[i],p[i+1],2.4/zoom,0,6.2832);ctx.fill();}}}});}}
if(showHitbox&&ov.h&&ov.h.length){{ctx.save();ctx.strokeStyle="rgba(74,245,130,0.94)";ctx.fillStyle="rgba(74,245,130,0.14)";ctx.lineWidth=1.5/zoom;ctx.setLineDash([5/zoom,3/zoom]);ov.h.forEach(poly=>{{if(poly.length<6)return;ctx.beginPath();ctx.moveTo(poly[0],poly[1]);for(let i=2;i+1<poly.length;i+=2)ctx.lineTo(poly[i],poly[i+1]);ctx.closePath();ctx.fill();ctx.stroke();}});ctx.restore();}}
if(showPoints&&ov.pt&&ov.pt.length){{ctx.strokeStyle="#38e8ff";ctx.fillStyle="#ffb84d";ctx.lineWidth=1.4/zoom;const arm=6/zoom;for(let i=0;i+2<ov.pt.length;i+=3){{const x=ov.pt[i],y=ov.pt[i+1],rad=-ov.pt[i+2]*0.01745329;ctx.beginPath();ctx.moveTo(x-arm,y);ctx.lineTo(x+arm,y);ctx.moveTo(x,y-arm);ctx.lineTo(x,y+arm);ctx.stroke();ctx.beginPath();ctx.moveTo(x,y);ctx.lineTo(x+Math.cos(rad)*arm*1.7,y+Math.sin(rad)*arm*1.7);ctx.stroke();ctx.beginPath();ctx.arc(x,y,2.2/zoom,0,6.2832);ctx.fill();}}}}
if(showBones&&ov.b&&ov.b.length){{ctx.strokeStyle="rgba(255,208,86,0.92)";ctx.fillStyle="#60d5ff";ctx.lineWidth=1.6/zoom;for(let i=0;i+3<ov.b.length;i+=4){{const x0=ov.b[i],y0=ov.b[i+1];ctx.beginPath();ctx.moveTo(x0,y0);ctx.lineTo(ov.b[i+2],ov.b[i+3]);ctx.stroke();ctx.beginPath();ctx.arc(x0,y0,2.5/zoom,0,6.2832);ctx.fill();}}}}
ctx.restore();}}
function applyZoom(z){{zoom=Math.max(0.25,Math.min(6,z));cv.width=Math.round(META.frameWidth*zoom);cv.height=Math.round(META.frameHeight*zoom);$$("#zoom-grp button").forEach(x=>x.classList.toggle("active",Math.abs(parseFloat(x.dataset.zoom)-zoom)<0.05));draw();}}
$$("#zoom-grp button").forEach(b=>{{b.onclick=()=>applyZoom(parseFloat(b.dataset.zoom));}});
stage.addEventListener("wheel",e=>{{e.preventDefault();applyZoom(zoom+(e.deltaY<0?0.25:-0.25));}},{{passive:false}});
function drawOnionGhost(fi,tint,alpha){{const gf=META.frames[Math.max(0,Math.min(META.frames.length-1,fi))];if(!gf)return;if(ghostCv.width!==gf.w||ghostCv.height!==gf.h){{ghostCv.width=gf.w;ghostCv.height=gf.h;}}ghostCtx.globalCompositeOperation="source-over";ghostCtx.clearRect(0,0,gf.w,gf.h);ghostCtx.drawImage(img,gf.x,gf.y,gf.w,gf.h,0,0,gf.w,gf.h);ghostCtx.globalCompositeOperation="source-in";ghostCtx.fillStyle=tint;ghostCtx.fillRect(0,0,gf.w,gf.h);ctx.save();ctx.globalAlpha=alpha;ctx.drawImage(ghostCv,0,0,gf.w,gf.h,0,0,cv.width,cv.height);ctx.restore();}}
function draw(){{if(!img.complete||!META.frames.length)return;const idx=paramFrame!==null?paramFrame:(skinOff+curFrame),safeIdx=Math.max(0,Math.min(META.frames.length-1,idx)),f=META.frames[safeIdx];ctx.clearRect(0,0,cv.width,cv.height);ctx.imageSmoothingEnabled=zoom<2;
if(showOnion&&paramFrame===null&&animN>1){{drawOnionGhost(skinOff+(curFrame-2+animN*2)%animN,"#26e4ff",0.15);drawOnionGhost(skinOff+(curFrame-1+animN)%animN,"#26e4ff",0.30);drawOnionGhost(skinOff+(curFrame+2)%animN,"#ff48c4",0.13);drawOnionGhost(skinOff+(curFrame+1)%animN,"#ff48c4",0.26);}}
if(xfPrev>=0&&xfDur>0&&xfT<xfDur){{const p=Math.max(0,Math.min(1,xfT/xfDur)),pf=META.frames[Math.max(0,Math.min(META.frames.length-1,xfPrev))];ctx.save();ctx.globalAlpha=1-p;ctx.drawImage(img,pf.x,pf.y,pf.w,pf.h,0,0,cv.width,cv.height);ctx.globalAlpha=p;ctx.drawImage(img,f.x,f.y,f.w,f.h,0,0,cv.width,cv.height);ctx.restore();}}else ctx.drawImage(img,f.x,f.y,f.w,f.h,0,0,cv.width,cv.height);
drawOverlay(safeIdx);if(paramFrame===null)fireEventsForFrame(curFrame);scrub.value=curFrame;const pad=n=>String(n).padStart(2,"0");statusEl.textContent=paramFrame!==null?"PARAM POSE #"+(paramFrame-animN+1):"F"+pad(curFrame+1)+" / "+pad(animN)+" \u00b7 "+(curFrame/curFps).toFixed(2)+"s";}}
function setPlaying(p){{playing=p;if(p)paramFrame=null;btnPlay.textContent=p?"Pause":"Play";btnPlay.classList.toggle("active",p);draw();}}
btnPlay.onclick=()=>setPlaying(!playing);
const stepF=d=>{{paramFrame=null;setPlaying(false);curFrame=(curFrame+d+animN)%animN;lastEvtFrame=-1;draw();}};
$("btn-prev").onclick=()=>stepF(-1);$("btn-next").onclick=()=>stepF(1);
scrub.oninput=()=>{{paramFrame=null;setPlaying(false);curFrame=parseInt(scrub.value,10)||0;lastEvtFrame=-1;draw();}};
if(META.params){{const panel=$("param-panel"),wrap=$("param-sliders"),inputs=[];const mkSlider=(name,min,max,def,onChange)=>{{const row=document.createElement("div");row.className="param-row";const lbl=document.createElement("label"),spN=document.createElement("span"),spV=document.createElement("span"),inp=document.createElement("input");spN.textContent=name;spV.textContent=def.toFixed(1);lbl.append(spN,spV);inp.type="range";inp.min=min;inp.max=max;inp.step=(max-min)/40;inp.value=def;inp.oninput=()=>{{const v=parseFloat(inp.value);spV.textContent=v.toFixed(1);onChange(v);}};row.append(lbl,inp);wrap.appendChild(row);inputs.push({{inp,spV,def}});return inp;}};
if(META.params.grid2d){{const g=META.params.grid2d;let vx=g.defX,vy=g.defY;const update2d=()=>{{const tx=(vx-g.minX)/Math.max(1e-5,g.maxX-g.minX),ty=(vy-g.minY)/Math.max(1e-5,g.maxY-g.minY),ix=Math.max(0,Math.min(g.sx-1,Math.round(tx*(g.sx-1)))),iy=Math.max(0,Math.min(g.sy-1,Math.round(ty*(g.sy-1))));setPlaying(false);paramFrame=g.off+iy*g.sx+ix;draw();}};mkSlider(g.nx,g.minX,g.maxX,g.defX,v=>{{vx=v;update2d();}});mkSlider(g.ny,g.minY,g.maxY,g.defY,v=>{{vy=v;update2d();}});}}
(META.params.sliders1d||[]).forEach(s=>{{mkSlider(s.name,s.min,s.max,s.def,v=>{{const t=(v-s.min)/Math.max(1e-5,s.max-s.min),i=Math.max(0,Math.min(s.steps-1,Math.round(t*(s.steps-1))));setPlaying(false);paramFrame=s.off+i;draw();}});}});
if(inputs.length){{panel.classList.add("visible");$("btn-param-reset").onclick=()=>{{inputs.forEach(x=>{{x.inp.value=x.def;x.spV.textContent=x.def.toFixed(1);}});paramFrame=null;setPlaying(true);}};}}}}
window.addEventListener("keydown",e=>{{if(e.code==="Space"){{e.preventDefault();setPlaying(!playing);}}else if(e.code==="ArrowLeft")stepF(-1);else if(e.code==="ArrowRight")stepF(1);}});
function tick(ts){{if(lastTs){{const dt=(ts-lastTs)/1000;let dirty=false;if(xfPrev>=0&&xfDur>0){{xfT+=dt;dirty=true;if(xfT>=xfDur)xfPrev=-1;}}if(playing){{accum+=dt;const step=1/Math.max(1,curFps);if(accum>=step){{const adv=Math.floor(accum/step);accum-=adv*step;const next=(curFrame+adv)%animN;if(next<curFrame)lastEvtFrame=-1;curFrame=next;dirty=true;}}}}if(dirty)draw();}}lastTs=ts;requestAnimationFrame(tick);}}
img.onload=()=>{{applyZoom(1);requestAnimationFrame(tick);}};img.src=ATLAS_URI;
</script></body></html>"##
    ))
}

/// Export a self-contained single-file HTML5 Canvas animation inspector to `out_html`.
pub fn export_html_preview(
    frames: &[RgbaImage],
    cols: usize,
    fps: f32,
    title: &str,
    out_html: impl AsRef<Path>,
) -> Result<usize, String> {
    export_html_preview_with_params(frames, cols, fps, title, None, out_html)
}

/// Export a self-contained single-file HTML5 Canvas inspector with optional 2.5D parameter sliders.
pub fn export_html_preview_with_params(
    frames: &[RgbaImage],
    cols: usize,
    fps: f32,
    title: &str,
    params: Option<&HtmlParamPanel>,
    out_html: impl AsRef<Path>,
) -> Result<usize, String> {
    let html = generate_html_preview_with_params(frames, cols, fps, title, params)?;
    write_file_bytes(out_html.as_ref(), html.as_bytes())?;
    Ok(html.len())
}

/// Generate a crisp pure-Rust vector SVG engineering diagram of a rig's bone hierarchy,
/// IK/FABRIK/Transform/Path/Physics constraints, `BoundingBox` hitboxes, and `Point` sockets.
pub fn generate_rig_svg(
    rig: &RigAsset,
    clip_name: Option<&str>,
    time: f32,
) -> Result<String, String> {
    use std::fmt::Write as _;
    use crate::animation::{ApplyParams, MixBlend};
    use crate::skeleton::Attachment;

    let skel = &rig.skeleton;
    let mut pose = SkeletonPose::from_data(skel);
    let mut constraints = rig.constraints.clone();
    let active_label = if let Some(cn) = clip_name {
        let idx = rig
            .find_animation(cn)
            .ok_or_else(|| format!("animation '{cn}' not found"))?;
        if let Some(clip) = rig.animations.get(idx) {
            clip.apply(
                skel,
                &mut pose,
                Some(&mut constraints),
                ApplyParams {
                    time,
                    alpha: 1.0,
                    blend: MixBlend::Replace,
                    bone_mask: None,
                },
            );
        }
        format!("{cn} @ {time:.2}s")
    } else {
        "setup pose".to_string()
    };
    pose.update_world_transforms(skel);
    constraints.apply_all(skel, &mut pose);

    let hitboxes = skel.compute_world_hitboxes(&pose);
    let points = skel.compute_world_points(&pose);

    // Collect world-space bounds across bones, hitboxes, points, and paths
    let mut min_x = f32::INFINITY;
    let mut max_x = f32::NEG_INFINITY;
    let mut min_y = f32::INFINITY;
    let mut max_y = f32::NEG_INFINITY;
    let mut expand = |p: Vec2| {
        if p.x.is_finite() && p.y.is_finite() {
            min_x = min_x.min(p.x);
            max_x = max_x.max(p.x);
            min_y = min_y.min(p.y);
            max_y = max_y.max(p.y);
        }
    };
    let mut bone_segs: Vec<(Vec2, Vec2, &str)> = Vec::with_capacity(skel.bones.len());
    for (bdata, bpose) in skel.bones.iter().zip(pose.bones.iter()) {
        let p0 = bpose.world.transform_point(Vec2::ZERO);
        let p1 = if bdata.length > 0.5 {
            bpose.world.transform_point(Vec2::new(bdata.length, 0.0))
        } else {
            p0
        };
        expand(p0);
        expand(p1);
        bone_segs.push((p0, p1, &bdata.name));
    }
    for hb in &hitboxes {
        for &v in &hb.vertices {
            expand(v);
        }
    }
    for pt in &points {
        expand(pt.position);
    }
    if !min_x.is_finite() {
        min_x = -60.0;
        max_x = 60.0;
        min_y = -60.0;
        max_y = 60.0;
    }
    let span = (max_x - min_x).max(max_y - min_y).max(100.0);
    let pad = span * 0.22;
    let cx = (min_x + max_x) * 0.5;
    let cy = (min_y + max_y) * 0.5;
    let view = 800.0f32;
    let scale = (view - 80.0) / (span + pad * 2.0);
    let map = |p: Vec2| -> (f32, f32) {
        (
            view * 0.5 + (p.x - cx) * scale,
            view * 0.5 - (p.y - cy) * scale,
        )
    };

    let mut svg = String::with_capacity(4096);
    let (ox, oy) = map(Vec2::ZERO);
    let c_total = constraints.ik.len()
        + constraints.fabrik.len()
        + constraints.transform.len()
        + constraints.path.len()
        + constraints.physics.len();
    let _ = write!(
        svg,
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 800 800\" width=\"800\" height=\"800\">\n\
         <rect width=\"800\" height=\"800\" fill=\"#0d111a\"/>\n\
         <g stroke=\"#1f293d\" stroke-width=\"1\"><line x1=\"0\" y1=\"{oy:.1}\" x2=\"800\" y2=\"{oy:.1}\"/><line x1=\"{ox:.1}\" y1=\"0\" x2=\"{ox:.1}\" y2=\"800\"/></g>\n\
         <text x=\"16\" y=\"26\" fill=\"#9bb3d9\" font-family=\"monospace\" font-size=\"13\">{} | bones={} constraints={} | {}</text>\n",
        html_escape(&skel.name),
        skel.bones.len(),
        c_total,
        html_escape(&active_label)
    );

    // 1. Path attachments
    svg.push_str("<g id=\"paths\" fill=\"none\" stroke=\"#38bdf8\" stroke-width=\"1.6\" stroke-dasharray=\"6 4\">\n");
    for slot in &skel.slots {
        if let Some(att_name) = slot.attachment.as_deref()
            && let Some(Attachment::Path(pa)) = skel.get_attachment(None, &slot.name, att_name)
            && let Some(bp) = pose.bones.get(slot.bone_index)
        {
            let mut pts_s = String::new();
            for &v in &pa.vertices {
                let (x, y) = map(bp.world.transform_point(v));
                let _ = write!(pts_s, "{x:.1},{y:.1} ");
            }
            if !pts_s.is_empty() {
                let _ = writeln!(svg, "  <polyline points=\"{}\"/>", pts_s.trim_end());
            }
        }
    }
    svg.push_str("</g>\n");

    // 2. BoundingBox hitboxes
    svg.push_str("<g id=\"hitboxes\" fill=\"rgba(74,245,130,0.16)\" stroke=\"#4af582\" stroke-width=\"1.6\" stroke-dasharray=\"5 3\">\n");
    for hb in &hitboxes {
        let mut pts_s = String::new();
        for &v in &hb.vertices {
            let (x, y) = map(v);
            let _ = write!(pts_s, "{x:.1},{y:.1} ");
        }
        if !pts_s.is_empty() {
            let _ = writeln!(svg, "  <polygon points=\"{}\"/>", pts_s.trim_end());
        }
    }
    svg.push_str("</g>\n");

    // 3. Constraint links (IK/FABRIK orange, Transform/Physics violet)
    svg.push_str("<g id=\"constraints\" fill=\"none\" stroke-width=\"1.4\" stroke-dasharray=\"4 3\">\n");
    let mut draw_link = |from_b: usize, to_b: usize, color: &str, label: &str| {
        if let (Some(a), Some(b)) = (pose.bones.get(from_b), pose.bones.get(to_b)) {
            let (x0, y0) = map(a.world.transform_point(Vec2::ZERO));
            let (x1, y1) = map(b.world.transform_point(Vec2::ZERO));
            let _ = writeln!(
                svg,
                "  <line x1=\"{x0:.1}\" y1=\"{y0:.1}\" x2=\"{x1:.1}\" y2=\"{y1:.1}\" stroke=\"{color}\"/>"
            );
            let _ = writeln!(
                svg,
                "  <text x=\"{:.1}\" y=\"{:.1}\" fill=\"{color}\" font-family=\"monospace\" font-size=\"10\">{}</text>",
                (x0 + x1) * 0.5 + 4.0,
                (y0 + y1) * 0.5 - 4.0,
                html_escape(label)
            );
        }
    };
    for ik in &constraints.ik {
        if let Some(&b) = ik.bones.last() {
            draw_link(b, ik.target_bone, "#fb923c", &format!("IK:{}", ik.name));
        }
    }
    for fb in &constraints.fabrik {
        if let Some(&b) = fb.bones.last() {
            draw_link(b, fb.target_bone, "#fb923c", &format!("FABRIK:{}", fb.name));
        }
    }
    for tc in &constraints.transform {
        if let Some(&b) = tc.bones.first() {
            draw_link(b, tc.target_bone, "#c084fc", &format!("XF:{}", tc.name));
        }
    }
    for ph in &constraints.physics {
        if let Some(bp) = pose.bones.get(ph.bone_index) {
            let (x, y) = map(bp.world.transform_point(Vec2::ZERO));
            let _ = writeln!(
                svg,
                "  <circle cx=\"{x:.1}\" cy=\"{y:.1}\" r=\"10\" stroke=\"#c084fc\"/><text x=\"{:.1}\" y=\"{:.1}\" fill=\"#c084fc\" font-family=\"monospace\" font-size=\"10\">PHYS:{}</text>",
                x + 12.0,
                y - 8.0,
                html_escape(&ph.name)
            );
        }
    }
    svg.push_str("</g>\n");

    // 4. Tapered directional bone wedges + joints + labels
    svg.push_str("<g id=\"bones\">\n");
    for &(p0, p1, name) in &bone_segs {
        let (x0, y0) = map(p0);
        let (x1, y1) = map(p1);
        let dx = x1 - x0;
        let dy = y1 - y0;
        let len = dx.hypot(dy);
        if len > 2.0 {
            let hw = (len * 0.08).clamp(3.0, 9.0);
            let nx = -dy / len * hw;
            let ny = dx / len * hw;
            let mx = x0 + dx * 0.16;
            let my = y0 + dy * 0.16;
            let _ = writeln!(
                svg,
                "  <polygon points=\"{x0:.1},{y0:.1} {:.1},{:.1} {x1:.1},{y1:.1} {:.1},{:.1}\" fill=\"rgba(255,208,86,0.28)\" stroke=\"#ffd056\" stroke-width=\"1.5\"/>",
                mx + nx,
                my + ny,
                mx - nx,
                my - ny
            );
        }
        let _ = writeln!(
            svg,
            "  <circle cx=\"{x0:.1}\" cy=\"{y0:.1}\" r=\"3.8\" fill=\"#60d5ff\" stroke=\"#0d111a\" stroke-width=\"1\"/><text x=\"{:.1}\" y=\"{:.1}\" fill=\"#dbe7fa\" font-family=\"monospace\" font-size=\"10\">{}</text>",
            x0 + 6.0,
            y0 + 3.0,
            html_escape(name)
        );
    }
    svg.push_str("</g>\n");

    // 5. Point VFX/weapon sockets
    svg.push_str("<g id=\"points\">\n");
    for pt in &points {
        let (x, y) = map(pt.position);
        let rad = -pt.rotation * crate::math::DEG_TO_RAD;
        let (s, c) = rad.sin_cos();
        let _ = writeln!(
            svg,
            "  <line x1=\"{:.1}\" y1=\"{y:.1}\" x2=\"{:.1}\" y2=\"{y:.1}\" stroke=\"#38e8ff\" stroke-width=\"1.5\"/><line x1=\"{x:.1}\" y1=\"{:.1}\" x2=\"{x:.1}\" y2=\"{:.1}\" stroke=\"#38e8ff\" stroke-width=\"1.5\"/><line x1=\"{x:.1}\" y1=\"{y:.1}\" x2=\"{:.1}\" y2=\"{:.1}\" stroke=\"#ffb84d\" stroke-width=\"1.6\"/><circle cx=\"{x:.1}\" cy=\"{y:.1}\" r=\"2.8\" fill=\"#ffb84d\"/><text x=\"{:.1}\" y=\"{:.1}\" fill=\"#38e8ff\" font-family=\"monospace\" font-size=\"10\">{}</text>",
            x - 7.0,
            x + 7.0,
            y - 7.0,
            y + 7.0,
            x + c * 14.0,
            y + s * 14.0,
            x + 8.0,
            y - 5.0,
            html_escape(&pt.attachment_name)
        );
    }
    svg.push_str("</g>\n</svg>\n");
    Ok(svg)
}

/// Export a vector SVG engineering topology diagram of a rig to `out_svg`.
pub fn export_rig_svg(
    rig: &RigAsset,
    clip_name: Option<&str>,
    time: f32,
    out_svg: impl AsRef<Path>,
) -> Result<usize, String> {
    let svg = generate_rig_svg(rig, clip_name, time)?;
    write_file_bytes(out_svg.as_ref(), svg.as_bytes())?;
    Ok(svg.len())
}

/// Target language for strongly-typed rig/animation/skin/event/socket constant code generation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BindingLang {
    Rust,
    TypeScript,
    CSharp,
    GdScript,
}

impl BindingLang {
    pub fn parse(s: &str) -> Result<Self, String> {
        if s.eq_ignore_ascii_case("rust") || s.eq_ignore_ascii_case("rs") {
            Ok(Self::Rust)
        } else if s.eq_ignore_ascii_case("ts") || s.eq_ignore_ascii_case("typescript") {
            Ok(Self::TypeScript)
        } else if s.eq_ignore_ascii_case("csharp") || s.eq_ignore_ascii_case("cs") {
            Ok(Self::CSharp)
        } else if s.eq_ignore_ascii_case("gdscript") || s.eq_ignore_ascii_case("gd") {
            Ok(Self::GdScript)
        } else {
            Err(format!(
                "unknown --lang '{s}' (expected rust|ts|csharp|gdscript)"
            ))
        }
    }
}

fn sanitize_ident_parts(raw: &str) -> Vec<String> {
    let mut parts = Vec::new();
    let mut cur = String::new();
    let mut prev_lower = false;
    for ch in raw.chars() {
        if ch.is_ascii_alphanumeric() {
            if ch.is_ascii_uppercase() && prev_lower && !cur.is_empty() {
                parts.push(std::mem::take(&mut cur));
            }
            cur.push(ch);
            prev_lower = ch.is_ascii_lowercase();
        } else {
            if !cur.is_empty() {
                parts.push(std::mem::take(&mut cur));
            }
            prev_lower = false;
        }
    }
    if !cur.is_empty() {
        parts.push(cur);
    }
    parts
}

fn to_upper_snake_unique(names: &[String]) -> Vec<(String, String)> {
    const RESERVED: &[&str] = &[
        "TYPE", "MATCH", "CLASS", "CONST", "ENUM", "STATIC", "PUBLIC", "DEFAULT", "IN", "SELF",
        "SUPER", "FN", "LET", "VAR", "VOID", "NULL", "TRUE", "FALSE", "RETURN", "FOR", "IF",
    ];
    let mut used: Vec<String> = Vec::with_capacity(names.len());
    let mut out = Vec::with_capacity(names.len());
    for raw in names {
        let parts = sanitize_ident_parts(raw);
        let mut ident = if parts.is_empty() {
            "ITEM".to_string()
        } else {
            parts
                .iter()
                .map(|p| p.to_ascii_uppercase())
                .collect::<Vec<_>>()
                .join("_")
        };
        if ident.as_bytes().first().is_some_and(|b| b.is_ascii_digit()) {
            ident.insert(0, '_');
        }
        if RESERVED.contains(&ident.as_str()) {
            ident.push('_');
        }
        if used.contains(&ident) {
            let base = ident.clone();
            let mut k = 2usize;
            while used.contains(&format!("{base}_{k}")) {
                k += 1;
            }
            ident = format!("{base}_{k}");
        }
        used.push(ident.clone());
        out.push((ident, raw.clone()));
    }
    out
}

fn to_pascal_ident(raw: &str) -> String {
    let parts = sanitize_ident_parts(raw);
    let mut out = String::new();
    for p in parts {
        let mut chars = p.chars();
        if let Some(first) = chars.next() {
            out.push(first.to_ascii_uppercase());
            for c in chars {
                out.push(c.to_ascii_lowercase());
            }
        }
    }
    if out.is_empty() {
        out.push_str("Rig");
    } else if out.as_bytes().first().is_some_and(|b| b.is_ascii_digit()) {
        out.insert(0, '_');
    }
    out
}

fn to_snake_ident(raw: &str) -> String {
    let parts = sanitize_ident_parts(raw);
    let mut out = if parts.is_empty() {
        "rig".to_string()
    } else {
        parts
            .iter()
            .map(|p| p.to_ascii_lowercase())
            .collect::<Vec<_>>()
            .join("_")
    };
    if out.as_bytes().first().is_some_and(|b| b.is_ascii_digit()) {
        out.insert(0, '_');
    }
    if matches!(
        out.as_str(),
        "type" | "match" | "mod" | "fn" | "self" | "super" | "crate" | "in" | "ref"
    ) {
        out.push('_');
    }
    out
}

fn escape_code_str(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            _ => out.push(c),
        }
    }
    out
}

/// Generate strongly-typed animation (with durations), skin, slot, bone, event, and socket point
/// constants for Rust (Bevy/Macroquad), TypeScript (PixiJS/Phaser 3), Unity C#, or Godot 4 GDScript.
pub fn generate_bindings(rig: &RigAsset, lang: BindingLang, prefix_override: Option<&str>) -> String {
    use crate::skeleton::Attachment;
    use std::fmt::Write as _;

    let base_name = prefix_override
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(&rig.skeleton.name);
    let anim_names: Vec<String> = rig.animations.iter().map(|a| a.name.clone()).collect();
    let mut skins = vec!["default".to_string()];
    for sk in &rig.skeleton.skins {
        if !skins.contains(&sk.name) {
            skins.push(sk.name.clone());
        }
    }
    let slots: Vec<String> = rig.skeleton.slots.iter().map(|s| s.name.clone()).collect();
    let bones: Vec<String> = rig.skeleton.bones.iter().map(|b| b.name.clone()).collect();
    let mut events: Vec<String> = rig.skeleton.events.iter().map(|e| e.name.clone()).collect();
    for clip in &rig.animations {
        for ev in &clip.events {
            if !events.contains(&ev.name) {
                events.push(ev.name.clone());
            }
        }
    }
    let mut points: Vec<String> = Vec::new();
    for skin in std::iter::once(&rig.skeleton.default_skin).chain(rig.skeleton.skins.iter()) {
        for att in skin.attachments.values() {
            if let Attachment::Point(pt) = att
                && !points.contains(&pt.name)
            {
                points.push(pt.name.clone());
            }
        }
    }
    crate::math::compact_sort(&mut points);

    let anim_pairs = to_upper_snake_unique(&anim_names);
    let skin_pairs = to_upper_snake_unique(&skins);
    let slot_pairs = to_upper_snake_unique(&slots);
    let bone_pairs = to_upper_snake_unique(&bones);
    let event_pairs = to_upper_snake_unique(&events);
    let point_pairs = to_upper_snake_unique(&points);

    let mut out = String::with_capacity(2048);
    let pascal = to_pascal_ident(base_name);
    let upper_prefix = to_upper_snake_unique(&[base_name.to_string()])
        .into_iter()
        .next()
        .map(|(id, _)| id)
        .unwrap_or_else(|| "RIG".into());

    match lang {
        BindingLang::Rust => {
            let mod_name = to_snake_ident(base_name);
            let _ = writeln!(out, "// Auto-generated by tendo codegen for rig \"{}\"", escape_code_str(&rig.skeleton.name));
            let _ = writeln!(out, "#[allow(dead_code)]");
            let _ = writeln!(out, "pub mod {mod_name} {{");
            let write_mod = |buf: &mut String, mname: &str, pairs: &[(String, String)], extra: Option<&[f32]>| {
                let _ = writeln!(buf, "    pub mod {mname} {{");
                for (id, raw) in pairs {
                    let _ = writeln!(buf, "        pub const {id}: &str = \"{}\";", escape_code_str(raw));
                }
                if let Some(durs) = extra {
                    let _ = writeln!(buf, "        pub fn duration(name: &str) -> Option<f32> {{");
                    let _ = writeln!(buf, "            match name {{");
                    for ((_, raw), &d) in pairs.iter().zip(durs.iter()) {
                        let _ = writeln!(buf, "                \"{}\" => Some({d:.6}_f32),", escape_code_str(raw));
                    }
                    let _ = writeln!(buf, "                _ => None,");
                    let _ = writeln!(buf, "            }}");
                    let _ = writeln!(buf, "        }}");
                }
                let _ = writeln!(buf, "    }}");
            };
            let durs: Vec<f32> = rig.animations.iter().map(|a| a.duration).collect();
            write_mod(&mut out, "anims", &anim_pairs, Some(&durs));
            write_mod(&mut out, "skins", &skin_pairs, None);
            write_mod(&mut out, "slots", &slot_pairs, None);
            write_mod(&mut out, "bones", &bone_pairs, None);
            write_mod(&mut out, "events", &event_pairs, None);
            write_mod(&mut out, "points", &point_pairs, None);
            let _ = writeln!(out, "}}");
        }
        BindingLang::TypeScript => {
            let _ = writeln!(out, "// Auto-generated by tendo codegen for rig \"{}\"", escape_code_str(&rig.skeleton.name));
            let write_ts_obj = |buf: &mut String, suffix: &str, type_suffix: &str, pairs: &[(String, String)]| {
                let _ = writeln!(buf, "export const {upper_prefix}_{suffix} = {{");
                for (id, raw) in pairs {
                    let _ = writeln!(buf, "  {id}: \"{}\",", escape_code_str(raw));
                }
                let _ = writeln!(buf, "}} as const;");
                let _ = writeln!(
                    buf,
                    "export type {pascal}{type_suffix} = (typeof {upper_prefix}_{suffix})[keyof typeof {upper_prefix}_{suffix}];"
                );
            };
            write_ts_obj(&mut out, "ANIMS", "Anim", &anim_pairs);
            let _ = writeln!(out, "export const {upper_prefix}_ANIM_DURATIONS: Record<string, number> = {{");
            for a in &rig.animations {
                let _ = writeln!(out, "  \"{}\": {:.6},", escape_code_str(&a.name), a.duration);
            }
            let _ = writeln!(out, "}};");
            write_ts_obj(&mut out, "SKINS", "Skin", &skin_pairs);
            write_ts_obj(&mut out, "SLOTS", "Slot", &slot_pairs);
            write_ts_obj(&mut out, "BONES", "Bone", &bone_pairs);
            write_ts_obj(&mut out, "EVENTS", "Event", &event_pairs);
            write_ts_obj(&mut out, "POINTS", "Point", &point_pairs);
        }
        BindingLang::CSharp => {
            let _ = writeln!(out, "// Auto-generated by tendo codegen for rig \"{}\"", escape_code_str(&rig.skeleton.name));
            let _ = writeln!(out, "using System.Collections.Generic;\n");
            let _ = writeln!(out, "public static class {pascal}Rig {{");
            let write_cs_cls = |buf: &mut String, cname: &str, pairs: &[(String, String)]| {
                let _ = writeln!(buf, "    public static class {cname} {{");
                for (id, raw) in pairs {
                    let _ = writeln!(buf, "        public const string {id} = \"{}\";", escape_code_str(raw));
                }
                let _ = writeln!(buf, "    }}");
            };
            write_cs_cls(&mut out, "Anims", &anim_pairs);
            let _ = writeln!(out, "    public static readonly IReadOnlyDictionary<string, float> AnimDurations = new Dictionary<string, float> {{");
            for a in &rig.animations {
                let _ = writeln!(out, "        {{ \"{}\", {:.6}f }},", escape_code_str(&a.name), a.duration);
            }
            let _ = writeln!(out, "    }};");
            write_cs_cls(&mut out, "Skins", &skin_pairs);
            write_cs_cls(&mut out, "Slots", &slot_pairs);
            write_cs_cls(&mut out, "Bones", &bone_pairs);
            write_cs_cls(&mut out, "Events", &event_pairs);
            write_cs_cls(&mut out, "Points", &point_pairs);
            let _ = writeln!(out, "}}");
        }
        BindingLang::GdScript => {
            let _ = writeln!(out, "# Auto-generated by tendo codegen for rig \"{}\"", escape_code_str(&rig.skeleton.name));
            let _ = writeln!(out, "class_name {pascal}Rig\n");
            let write_gd_dict = |buf: &mut String, dname: &str, pairs: &[(String, String)]| {
                let _ = writeln!(buf, "const {dname} := {{");
                for (id, raw) in pairs {
                    let _ = writeln!(buf, "\t\"{id}\": \"{}\",", escape_code_str(raw));
                }
                let _ = writeln!(buf, "}}");
            };
            write_gd_dict(&mut out, "ANIMS", &anim_pairs);
            let _ = writeln!(out, "const ANIM_DURATIONS := {{");
            for a in &rig.animations {
                let _ = writeln!(out, "\t\"{}\": {:.6},", escape_code_str(&a.name), a.duration);
            }
            let _ = writeln!(out, "}}");
            write_gd_dict(&mut out, "SKINS", &skin_pairs);
            write_gd_dict(&mut out, "SLOTS", &slot_pairs);
            write_gd_dict(&mut out, "BONES", &bone_pairs);
            write_gd_dict(&mut out, "EVENTS", &event_pairs);
            write_gd_dict(&mut out, "POINTS", &point_pairs);
        }
    }
    out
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
    write_file_bytes(out_path.as_ref(), &bytes)?;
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
        crate::math::compact_sort_by(&mut bucket, |a, b| a[best_ch].cmp(&b[best_ch]));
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

#[cfg(test)]
mod html_tests {
    use super::*;

    #[test]
    fn html_preview_embeds_base64_png_and_interactive_controls() {
        let mut f0 = RgbaImage::new(24, 24);
        f0.fill([220, 80, 60, 255]);
        let mut f1 = RgbaImage::new(24, 24);
        f1.fill([60, 180, 240, 255]);

        let html = generate_html_preview(&[f0, f1], 2, 30.0, "Ronin <Slash>").expect("gen html");
        assert!(html.starts_with("<!DOCTYPE html>"));
        assert!(html.contains("Ronin &lt;Slash&gt;"));
        assert!(html.contains("data:image/png;base64,iVBOR"));
        assert!(html.contains("btn-play"));
        assert!(html.contains("bg-checker"));
        assert!(html.contains("bg-dark"));
        assert!(html.contains("bg-light"));
        assert!(html.contains("fps-grp"));
        assert!(html.contains("zoom-grp"));
        assert!(html.contains("scrub"));
        // Strict zero-CDN check: no external http(s) script/stylesheet links
        assert!(!html.contains("http://") && !html.contains("https://"));
    }

    #[test]
    fn html_preview_with_25d_param_sliders_embeds_panel_and_zero_cdn() {
        let frames: Vec<RgbaImage> = (0..13)
            .map(|i| {
                let mut f = RgbaImage::new(16, 16);
                f.fill([(i * 18) as u8, 120, 220, 255]);
                f
            })
            .collect();
        let panel = HtmlParamPanel {
            anim_frame_count: 4,
            grid_2d: Some(HtmlParamGrid2D {
                name_x: "ParamAngleX".into(),
                min_x: -30.0,
                max_x: 30.0,
                default_x: 0.0,
                steps_x: 3,
                name_y: "ParamAngleY".into(),
                min_y: -30.0,
                max_y: 30.0,
                default_y: 0.0,
                steps_y: 3,
                frame_offset: 4,
            }),
            sliders_1d: vec![],
            overlays: vec![HtmlFrameOverlay {
                bones: vec![[8.0, 12.0, 8.0, 4.0]],
                mesh_edges: vec![[2.0, 2.0, 14.0, 2.0], [14.0, 2.0, 8.0, 14.0]],
                warp_cages: vec![HtmlWarpCageOverlay {
                    name: "face_cage".into(),
                    cols: 2,
                    rows: 2,
                    pts: vec![[2.0, 2.0], [14.0, 2.0], [2.0, 14.0], [14.0, 14.0]],
                }],
                hitboxes: vec![vec![[4.0, 4.0], [12.0, 4.0], [12.0, 12.0], [4.0, 12.0]]],
                points: vec![[8.0, 8.0, 45.0]],
            }],
            skins: vec![
                HtmlSkinTrack {
                    name: "default".into(),
                    frame_offset: 0,
                    frame_count: 4,
                },
                HtmlSkinTrack {
                    name: "cyber_gold".into(),
                    frame_offset: 0,
                    frame_count: 4,
                },
            ],
            anims: vec![],
            events: vec![HtmlAnimEvent {
                frame: 2,
                time: 0.35,
                name: "slash_hit".into(),
                detail: "sfx_katana · int=1".into(),
            }],
        };
        let html =
            generate_html_preview_with_params(&frames, 4, 60.0, "Lumina 2.5D", Some(&panel))
                .expect("gen html w/ params");
        assert!(html.contains("ParamAngleX"));
        assert!(html.contains("ParamAngleY"));
        assert!(html.contains("param-panel"));
        assert!(html.contains("btn-param-reset"));
        assert!(html.contains("ov-bones"));
        assert!(html.contains("ov-mesh"));
        assert!(html.contains("ov-warp"));
        assert!(html.contains("ov-hitbox"));
        assert!(html.contains("ov-points"));
        assert!(html.contains("ov-onion"));
        assert!(html.contains("xf-select"));
        assert!(html.contains("anim-select"));
        assert!(html.contains("setLineDash"));
        assert!(html.contains("face_cage"));
        assert!(html.contains("skin-select"));
        assert!(html.contains("cyber_gold"));
        assert!(html.contains("evt-toast"));
        assert!(html.contains("evt-log"));
        assert!(html.contains("slash_hit"));
        assert!(!html.contains("http://") && !html.contains("https://"));
    }

    #[test]
    fn build_html_inspector_bundle_extracts_overlays_skins_and_events() {
        use crate::animation::{AnimationClip, EventKeyframe};
        use crate::atlas::pack_atlas;
        use crate::deformer::WarpDeformer;
        use crate::image::LayerImage;
        use crate::math::Color;
        use crate::skeleton::{BoneData, MeshAttachment, Skin, SkinningMode, SlotData};

        let mut tex_a = RgbaImage::new(24, 24);
        tex_a.fill([220, 80, 60, 255]);
        let mut tex_b = RgbaImage::new(24, 24);
        tex_b.fill([80, 200, 255, 255]);
        let layers = vec![
            LayerImage {
                name: "body".into(),
                offset_x: 0,
                offset_y: 0,
                opacity: 1.0,
                visible: true,
                image: tex_a,
            },
            LayerImage {
                name: "body_alt".into(),
                offset_x: 0,
                offset_y: 0,
                opacity: 1.0,
                visible: true,
                image: tex_b,
            },
        ];
        let atlas = pack_atlas("test.png", &layers, 2, false, false).expect("pack");

        let mut skel = SkeletonData::new("inspector_rig");
        skel.width = 48.0;
        skel.height = 48.0;
        let root = skel.add_bone(BoneData::new("root", None).with_length(20.0));
        skel.add_slot(SlotData::new("body", root));
        let mk_mesh = |region: &str| {
            Attachment::Mesh(MeshAttachment {
                name: "body".into(),
                region_name: region.into(),
                width: 24.0,
                height: 24.0,
                vertices: vec![
                    Vec2::new(-12.0, -12.0),
                    Vec2::new(12.0, -12.0),
                    Vec2::new(12.0, 12.0),
                    Vec2::new(-12.0, 12.0),
                ],
                uvs: vec![
                    Vec2::new(0.0, 1.0),
                    Vec2::new(1.0, 1.0),
                    Vec2::new(1.0, 0.0),
                    Vec2::new(0.0, 0.0),
                ],
                triangles: vec![[0, 1, 2], [0, 2, 3]],
                hull_len: 4,
                weights: Vec::new(),
                skinning: SkinningMode::Dqs,
                blendshapes: Vec::new(),
                color: Color::WHITE,
            })
        };
        skel.default_skin.insert("body", mk_mesh("body"));
        let mut alt = Skin::new("neon_blue");
        alt.insert("body", mk_mesh("body_alt"));
        skel.add_skin(alt);
        skel.add_warp_deformer(WarpDeformer::new(
            "body_cage",
            3,
            3,
            Vec2::new(-14.0, -14.0),
            Vec2::new(14.0, 14.0),
            vec!["body".into()],
        ));
        skel.compute_bind_poses();

        let mut clip = AnimationClip::new("attack", 0.5, true);
        clip.events
            .push(EventKeyframe::new(0.25, "impact").with_string("hit_fx").with_int(42));
        let rig = RigAsset {
            skeleton: skel,
            constraints: crate::constraints::ConstraintRig::default(),
            physics_chains: Vec::new(),
            animations: vec![clip],
        };
        let cfg = RenderConfig {
            width: 48,
            height: 48,
            ssaa: 1,
            ..Default::default()
        };
        let (frames, panel) =
            build_html_inspector_bundle(&rig, &atlas, 0, &cfg, 12.0, 1).expect("bundle");
        assert_eq!(panel.skins.len(), 2);
        assert_eq!(panel.events.len(), 1);
        assert_eq!(panel.overlays.len(), frames.len());
        assert!(!panel.overlays[0].bones.is_empty());
        assert_eq!(panel.overlays[0].mesh_edges.len(), 5);
        assert_eq!(panel.overlays[0].warp_cages.len(), 1);

        let html = generate_html_preview_with_params(&frames, 4, 12.0, "Inspector", Some(&panel))
            .expect("html");
        assert!(html.contains("neon_blue"));
        assert!(html.contains("body_cage"));
        assert!(html.contains("impact"));
        assert!(!html.contains("http://") && !html.contains("https://"));
    }

    #[test]
    fn sprite_sheet_autocrop_trims_union_bounds_and_emits_standard_metadata() {
        let mut f0 = RgbaImage::new(64, 64);
        let mut f1 = RgbaImage::new(64, 64);
        for y in 14..38 {
            for x in 10..30 {
                f0.set_pixel(x, y, [240, 80, 50, 255]);
            }
        }
        for y in 12..34 {
            for x in 16..42 {
                f1.set_pixel(x, y, [60, 180, 240, 255]);
            }
        }
        let bounds = compute_union_alpha_bounds(&[f0.clone(), f1.clone()], 1);
        assert_eq!(bounds, (10, 12, 32, 26));

        let tmp = std::env::temp_dir().join(format!(
            "tendo_autocrop_test_{}",
            std::process::id()
        ));
        let _ = fs::create_dir_all(&tmp);
        let png_p = tmp.join("sheet.png");
        let json_p = tmp.join("sheet.json");
        let (sw, sh) =
            export_sprite_sheet_ex(&[f0, f1], 2, 24.0, true, &png_p, &json_p).expect("autocrop");
        assert_eq!((sw, sh), (64, 26));

        let sheet_img = RgbaImage::load_png(&png_p).expect("load sheet png");
        assert_eq!((sheet_img.width, sheet_img.height), (64, 26));
        // Frame 0 red pixel at original (10, 14) -> cropped (0, 2)
        assert_eq!(sheet_img.get_pixel(0, 2), [240, 80, 50, 255]);
        // Frame 1 blue pixel at original (41, 12) -> cropped (32 + 31, 0) = (63, 0)
        assert_eq!(sheet_img.get_pixel(63, 0), [60, 180, 240, 255]);

        let raw_json = fs::read_to_string(&json_p).expect("read json");
        let v = crate::json::parse_json(&raw_json).expect("parse json");
        assert_eq!(v.get("trimmed").and_then(|x| x.as_bool()), Some(true));
        let src_sz = v.get("sourceSize").expect("sourceSize");
        assert_eq!(src_sz.get("w").and_then(|x| x.as_i64()), Some(64));
        assert_eq!(src_sz.get("h").and_then(|x| x.as_i64()), Some(64));
        let sss = v.get("spriteSourceSize").expect("spriteSourceSize");
        assert_eq!(sss.get("x").and_then(|x| x.as_i64()), Some(10));
        assert_eq!(sss.get("y").and_then(|x| x.as_i64()), Some(12));
        assert_eq!(sss.get("w").and_then(|x| x.as_i64()), Some(32));
        assert_eq!(sss.get("h").and_then(|x| x.as_i64()), Some(26));
        let pv = v.get("pivot").expect("pivot");
        let px = pv.get("x").and_then(|x| x.as_f64()).expect("pivot.x");
        let py = pv.get("y").and_then(|x| x.as_f64()).expect("pivot.y");
        assert!((px - (32.0 - 10.0) / 32.0).abs() < 1e-4, "pivot.x={px}");
        assert!((py - (32.0 - 12.0) / 26.0).abs() < 1e-4, "pivot.y={py}");

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn godot_spriteframes_tres_emits_valid_format3_regions_margin_and_fps() {
        let mut f0 = RgbaImage::new(48, 48);
        let mut f1 = RgbaImage::new(48, 48);
        for y in 8..32 {
            for x in 12..36 {
                f0.set_pixel(x, y, [220, 90, 60, 255]);
                f1.set_pixel(x, y, [60, 180, 230, 255]);
            }
        }
        let tmp = std::env::temp_dir().join(format!("tendo_godot_test_{}", std::process::id()));
        let _ = fs::create_dir_all(&tmp);
        let png_p = tmp.join("hero_idle.png");
        let tres_p = tmp.join("hero_idle.tres");
        let (sw, sh) = export_godot_spriteframes_tres(
            &[f0, f1],
            2,
            24.0,
            true,
            "idle",
            true,
            &png_p,
            &tres_p,
        )
        .expect("export godot tres");
        assert_eq!((sw, sh), (48, 24));
        let tres = fs::read_to_string(&tres_p).expect("read tres");
        assert!(tres.contains("[gd_resource type=\"SpriteFrames\" load_steps=4 format=3]"));
        assert!(tres.contains("path=\"res://hero_idle.png\""));
        assert!(tres.contains("region = Rect2(0, 0, 24, 24)"));
        assert!(tres.contains("region = Rect2(24, 0, 24, 24)"));
        assert!(tres.contains("margin = Rect2(12, 8, 24, 24)"));
        assert!(tres.contains("\"name\": &\"idle\""));
        assert!(tres.contains("\"loop\": true"));
        assert!(tres.contains("\"speed\": 24.00"));
        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn unity_sprite_meta_y_up_rects_and_autocrop_pivot_math() {
        let mut f0 = RgbaImage::new(64, 64);
        let mut f1 = RgbaImage::new(64, 64);
        // Sprite sits in top-left quadrant: x in [0..32), y in [0..32)
        for y in 0..32 {
            for x in 0..32 {
                f0.set_pixel(x, y, [240, 80, 50, 255]);
                f1.set_pixel(x, y, [50, 180, 240, 255]);
            }
        }
        let tmp = std::env::temp_dir().join(format!("tendo_unity_test_{}", std::process::id()));
        let _ = fs::create_dir_all(&tmp);
        let png_p = tmp.join("hero.png");
        let meta_p = tmp.join("hero.png.meta");

        // 1. With autocrop=true (1 col x 2 rows => 32x64 sheet; crop=(0,0,32,32))
        // Original center (32, 32) is at right-bottom corner of cropped (0..32, 0..32) -> Unity pivot (1.0, 0.0)!
        let (sw, sh) =
            export_unity_sprite_meta(&[f0.clone(), f1.clone()], 1, "hero", true, &png_p, &meta_p)
                .expect("unity autocrop");
        assert_eq!((sw, sh), (32, 64));
        let yaml = fs::read_to_string(&meta_p).expect("read meta");
        assert!(yaml.contains("spriteMode: 2"));
        assert!(yaml.contains("alignment: 9"));
        // Frame 0 (top row oy=0, fh=32) -> Unity bottom-left y = 64 - 0 - 32 = 32
        assert!(yaml.contains("name: hero_0000") && yaml.contains("y: 32"));
        // Frame 1 (bottom row oy=32, fh=32) -> Unity bottom-left y = 64 - 32 - 32 = 0
        assert!(yaml.contains("name: hero_0001") && yaml.contains("y: 0"));
        assert!(yaml.contains("pivot: {x: 1.000000, y: 0.000000}"));

        // 2. Without autocrop (pivot must be exact center 0.5, 0.5)
        let (_, _) =
            export_unity_sprite_meta(&[f0, f1], 2, "hero_raw", false, &png_p, &meta_p)
                .expect("unity raw");
        let yaml_raw = fs::read_to_string(&meta_p).expect("read raw meta");
        assert!(yaml_raw.contains("pivot: {x: 0.500000, y: 0.500000}"));
        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn css_keyframes_single_row_and_multi_row_syntax() {
        let rects_1row = vec![(0, 0, 32, 32), (32, 0, 32, 32), (64, 0, 32, 32)];
        let (css1, html1) =
            generate_css_sprite_animation("badge.png", "hero-badge", 96, &rects_1row, 12.0, true);
        assert!(css1.contains("@keyframes hero-badge-play"));
        assert!(css1.contains("steps(3) infinite"));
        assert!(css1.contains("background-position: -96px 0px"));
        assert!(html1.contains("<div class=\"hero-badge\"></div>") && !html1.contains("<script"));

        let rects_2row = vec![(0, 0, 32, 32), (32, 0, 32, 32), (0, 32, 32, 32)];
        let (css2, _) =
            generate_css_sprite_animation("grid.png", "grid-bot", 64, &rects_2row, 10.0, false);
        assert!(css2.contains("steps(1, end) 1 forwards"));
        assert!(css2.contains("background-position: -0px -32px"));
    }

    #[test]
    fn texturepacker_and_aseprite_json_honor_autocrop_and_multi_anim_tags() {
        // 4 frames (2 idle + 2 attack) on 64x64 canvas with content strictly inside (10..42, 8..48)
        let mut frames = Vec::new();
        for i in 0..4u8 {
            let mut img = RgbaImage::new(64, 64);
            for y in 8..48 {
                for x in 10..42 {
                    img.set_pixel(x, y, [50 + i * 40, 120, 220, 255]);
                }
            }
            frames.push(img);
        }
        let tags = vec![
            SheetAnimTag { name: "idle".into(), from: 0, to: 1, fps: 10.0 },
            SheetAnimTag { name: "attack".into(), from: 2, to: 3, fps: 20.0 },
        ];
        let tmp = std::env::temp_dir().join("tendo_v4510_sheets");
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(&tmp).unwrap();
        let png = tmp.join("hero.png");
        let tp_p = tmp.join("hero_tp.json");
        let as_p = tmp.join("hero_aseprite.json");

        let (sw, sh) = export_engine_sprite_sheets(
            &frames,
            4,
            24.0,
            true,
            &tags,
            &png,
            Some(&tp_p),
            Some(&as_p),
        )
        .expect("export sheets");
        // Cropped width=32, height=40; 4 cols -> 128x40
        assert_eq!((sw, sh), (128, 40));

        // Verify TexturePacker JSON-Hash
        let tp = crate::json::parse_json(&fs::read_to_string(&tp_p).unwrap()).unwrap();
        let tp_f0 = tp.get("frames").and_then(|v| v.get("idle_0000.png")).expect("idle_0000.png");
        assert_eq!(tp_f0.get("trimmed").and_then(|v| v.as_bool()), Some(true));
        let sss = tp_f0.get("spriteSourceSize").unwrap();
        assert_eq!(sss.get("x").and_then(|v| v.as_i64()), Some(10));
        assert_eq!(sss.get("y").and_then(|v| v.as_i64()), Some(8));
        assert_eq!(sss.get("w").and_then(|v| v.as_i64()), Some(32));
        assert_eq!(sss.get("h").and_then(|v| v.as_i64()), Some(40));
        let ss = tp_f0.get("sourceSize").unwrap();
        assert_eq!(ss.get("w").and_then(|v| v.as_i64()), Some(64));
        assert_eq!(ss.get("h").and_then(|v| v.as_i64()), Some(64));
        let tp_anims = tp.get("animations").unwrap();
        assert_eq!(tp_anims.get("idle").and_then(|v| v.as_array()).map(|a| a.len()), Some(2));
        assert_eq!(tp_anims.get("attack").and_then(|v| v.as_array()).map(|a| a.len()), Some(2));

        // Verify Aseprite JSON + contiguous frameTags + per-tag duration ms
        let ase = crate::json::parse_json(&fs::read_to_string(&as_p).unwrap()).unwrap();
        let a_idle0 = ase.get("frames").and_then(|v| v.get("idle 0.aseprite")).expect("idle 0");
        let a_atk0 = ase.get("frames").and_then(|v| v.get("attack 0.aseprite")).expect("attack 0");
        assert_eq!(a_idle0.get("duration").and_then(|v| v.as_i64()), Some(100)); // 10fps -> 100ms
        assert_eq!(a_atk0.get("duration").and_then(|v| v.as_i64()), Some(50));   // 20fps -> 50ms
        let ftags = ase.get("meta").and_then(|v| v.get("frameTags")).and_then(|v| v.as_array()).unwrap();
        assert_eq!(ftags.len(), 2);
        assert_eq!(ftags[0].get("from").and_then(|v| v.as_i64()), Some(0));
        assert_eq!(ftags[0].get("to").and_then(|v| v.as_i64()), Some(1));
        assert_eq!(ftags[1].get("from").and_then(|v| v.as_i64()), Some(2));
        assert_eq!(ftags[1].get("to").and_then(|v| v.as_i64()), Some(3));
        assert_eq!(ftags[1].get("direction").and_then(|v| v.as_str()), Some("forward"));

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn generate_rig_svg_emits_bones_constraints_hitboxes_and_points() {
        use crate::constraints::{ConstraintRig, IkConstraintData};
        use crate::physics::PhysicsConstraintData;
        use crate::skeleton::{
            Attachment, BoneData, BoundingBoxAttachment, PointAttachment, SkeletonData, SlotData,
        };

        let mut skel = SkeletonData::new("mecha_diagram");
        let root = skel.add_bone(BoneData::new("root", None));
        let arm = skel.add_bone(BoneData::new("arm", Some(root)).with_pos(0.0, 20.0).with_length(45.0));
        let target = skel.add_bone(BoneData::new("ik_target", Some(root)).with_pos(50.0, 40.0));
        let mut s_hb = SlotData::new("shield", arm);
        s_hb.attachment = Some("shield_box".into());
        let mut s_pt = SlotData::new("muzzle", arm);
        s_pt.attachment = Some("barrel_tip".into());
        skel.add_slot(s_hb);
        skel.add_slot(s_pt);
        skel.default_skin.insert(
            "shield",
            Attachment::BoundingBox(BoundingBoxAttachment {
                name: "shield_box".into(),
                vertices: vec![Vec2::new(0.0, -8.0), Vec2::new(30.0, -8.0), Vec2::new(30.0, 8.0)],
                weights: Vec::new(),
            }),
        );
        skel.default_skin.insert(
            "muzzle",
            Attachment::Point(PointAttachment::new("barrel_tip", 45.0, 0.0, 0.0)),
        );
        skel.compute_bind_poses();
        let mut c = ConstraintRig::default();
        c.ik.push(IkConstraintData::two_bone("arm_ik", arm, arm, target, true));
        c.physics.push(PhysicsConstraintData::new("antenna_phys", arm));
        let rig = RigAsset {
            skeleton: skel,
            constraints: c,
            physics_chains: Vec::new(),
            animations: Vec::new(),
        };

        let svg = generate_rig_svg(&rig, None, 0.0).expect("generate_rig_svg");
        assert!(svg.starts_with("<svg xmlns=\"http://www.w3.org/2000/svg\""));
        assert!(svg.ends_with("</svg>\n"));
        assert!(svg.contains("<g id=\"bones\">"));
        assert!(svg.contains("<g id=\"constraints\""));
        assert!(svg.contains("<g id=\"hitboxes\""));
        assert!(svg.contains("<g id=\"points\">"));
        assert!(svg.contains("IK:arm_ik"));
        assert!(svg.contains("PHYS:antenna_phys"));
        assert!(svg.contains("barrel_tip"));
    }

    #[test]
    fn generate_bindings_emits_idiomatic_rust_ts_csharp_and_gdscript_with_durations() {
        use crate::animation::AnimationClip;
        use crate::constraints::ConstraintRig;
        use crate::skeleton::{
            Attachment, BoneData, EventData, PointAttachment, SkeletonData, Skin, SlotData,
        };

        let mut skel = SkeletonData::new("cyber_hero");
        let root = skel.add_bone(BoneData::new("root", None));
        let arm = skel.add_bone(BoneData::new("sword_arm", Some(root)));
        skel.add_slot(SlotData::new("weapon", arm));
        skel.default_skin.insert(
            "weapon",
            Attachment::Point(PointAttachment::new("blade_tip", 40.0, 0.0, 0.0)),
        );
        skel.skins.push(Skin::new("gold_armor"));
        skel.events.push(EventData::new("hit_spark"));
        skel.compute_bind_poses();
        let rig = RigAsset {
            skeleton: skel,
            constraints: ConstraintRig::default(),
            physics_chains: Vec::new(),
            animations: vec![
                AnimationClip::new("idle", 1.25, true),
                AnimationClip::new("attack_slash", 0.6, false),
            ],
        };

        let rs = generate_bindings(&rig, BindingLang::Rust, None);
        assert!(rs.contains("pub mod cyber_hero {"));
        assert!(rs.contains("pub const ATTACK_SLASH: &str = \"attack_slash\";"));
        assert!(rs.contains("\"idle\" => Some(1.250000_f32),"));
        assert!(rs.contains("pub const GOLD_ARMOR: &str = \"gold_armor\";"));
        assert!(rs.contains("pub const HIT_SPARK: &str = \"hit_spark\";"));
        assert!(rs.contains("pub const BLADE_TIP: &str = \"blade_tip\";"));

        let ts = generate_bindings(&rig, BindingLang::TypeScript, None);
        assert!(ts.contains("export const CYBER_HERO_ANIMS = {"));
        assert!(ts.contains("} as const;"));
        assert!(ts.contains("export type CyberHeroAnim ="));
        assert!(ts.contains("CYBER_HERO_ANIM_DURATIONS"));

        let cs = generate_bindings(&rig, BindingLang::CSharp, None);
        assert!(cs.contains("public static class CyberHeroRig {"));
        assert!(cs.contains("public const string ATTACK_SLASH = \"attack_slash\";"));
        assert!(cs.contains("public static readonly IReadOnlyDictionary<string, float> AnimDurations"));

        let gd = generate_bindings(&rig, BindingLang::GdScript, None);
        assert!(gd.contains("class_name CyberHeroRig"));
        assert!(gd.contains("const ANIMS := {"));
        assert!(gd.contains("const ANIM_DURATIONS := {"));
    }

    #[test]
    fn generate_bindings_sanitizes_keywords_digits_and_collisions_safely() {
        use crate::animation::AnimationClip;
        use crate::constraints::ConstraintRig;
        use crate::skeleton::{BoneData, SkeletonData};

        let mut skel = SkeletonData::new("123-match");
        skel.add_bone(BoneData::new("root", None));
        skel.compute_bind_poses();
        let rig = RigAsset {
            skeleton: skel,
            constraints: ConstraintRig::default(),
            physics_chains: Vec::new(),
            animations: vec![
                AnimationClip::new("match", 0.5, false),
                AnimationClip::new("2nd-hit", 0.5, false),
                AnimationClip::new("foo-bar", 0.5, false),
                AnimationClip::new("foo_bar", 0.5, false),
            ],
        };
        let rs = generate_bindings(&rig, BindingLang::Rust, None);
        assert!(rs.contains("pub mod _123_match {"));
        assert!(rs.contains("pub const MATCH_: &str = \"match\";"));
        assert!(rs.contains("pub const _2ND_HIT: &str = \"2nd-hit\";"));
        assert!(rs.contains("pub const FOO_BAR: &str = \"foo-bar\";"));
        assert!(rs.contains("pub const FOO_BAR_2: &str = \"foo_bar\";"));
    }

    #[test]
    fn export_master_sprite_sheet_packs_3_clips_with_contiguous_tags_and_unified_manifests() {
        use crate::animation::{AnimationClip, Curve, RigAsset, ScalarKeyframe};
        use crate::atlas::pack_atlas;
        use crate::constraints::ConstraintRig;
        use crate::image::LayerImage;
        use crate::json::parse_json;
        use crate::math::Color;
        use crate::skeleton::{Attachment, BoneData, RegionAttachment, SkeletonData, SlotData};

        let mut tex = RgbaImage::new(32, 32);
        for y in 4..28 {
            for x in 4..28 {
                tex.set_pixel(x, y, [80, 220, 140, 255]);
            }
        }
        let atlas = pack_atlas(
            "m.png",
            &[LayerImage {
                name: "body".into(),
                offset_x: 0,
                offset_y: 0,
                opacity: 1.0,
                visible: true,
                image: tex,
            }],
            2,
            true,
            true,
        )
        .unwrap();

        let mut s = SkeletonData::new("multi");
        s.width = 128.0;
        s.height = 128.0;
        let root = s.add_bone(BoneData::new("root", None));
        let body = s.add_bone(BoneData::new("body", Some(root)).with_length(24.0));
        s.add_slot(SlotData::new("body", body));
        s.default_skin.insert(
            "body",
            Attachment::Region(RegionAttachment {
                name: "body".into(),
                region_name: "body".into(),
                x: 0.0,
                y: 0.0,
                rotation: 0.0,
                scale_x: 1.0,
                scale_y: 1.0,
                width: 32.0,
                height: 32.0,
                color: Color::WHITE,
            }),
        );
        s.compute_bind_poses();

        let mk = |name: &str, dur: f32, looped: bool, ang: f32| {
            let mut c = AnimationClip::new(name, dur, looped);
            c.add_rotate(
                body,
                vec![
                    ScalarKeyframe::new(0.0, 0.0, Curve::Linear),
                    ScalarKeyframe::new(dur, ang, Curve::Linear),
                ],
            );
            c
        };
        let rig = RigAsset {
            skeleton: s,
            constraints: ConstraintRig::default(),
            physics_chains: Vec::new(),
            animations: vec![
                mk("idle", 0.25, true, 15.0),
                mk("walk", 0.5, true, 45.0),
                mk("attack", 0.25, false, -90.0),
            ],
        };

        let dir = std::env::temp_dir().join("tendo_unit_v4524_master_sheet");
        let _ = fs::remove_dir_all(&dir);
        let cfg = MasterSheetConfig {
            clips: Vec::new(),
            fps: 12.0,
            size: 96,
            ssaa: 1,
            cols: 4,
            autocrop: true,
            format: MasterSheetFormat::All,
            ..Default::default()
        };
        let rep = export_master_sprite_sheet(&rig, &atlas, &cfg, &dir).unwrap();
        // idle: 3f [0..=2], walk: 6f [3..=8], attack: 3f [9..=11] -> total 12 frames
        assert_eq!(rep.total_frames, 12);
        assert_eq!(
            rep.clips,
            vec![
                ("idle".into(), 0, 2),
                ("walk".into(), 3, 8),
                ("attack".into(), 9, 11),
            ]
        );
        assert!(rep.frame_width < 96 && rep.frame_height < 96);

        // Verify Aseprite frameTags are contiguous and non-overlapping
        let ase = parse_json(&fs::read_to_string(dir.join("master_sheet_aseprite.json")).unwrap()).unwrap();
        let tags = ase.get("meta").unwrap().get("frameTags").unwrap().as_array().unwrap();
        assert_eq!(tags.len(), 3);
        assert_eq!(tags[0].get("from").unwrap().as_i64(), Some(0));
        assert_eq!(tags[0].get("to").unwrap().as_i64(), Some(2));
        assert_eq!(tags[1].get("from").unwrap().as_i64(), Some(3));
        assert_eq!(tags[1].get("to").unwrap().as_i64(), Some(8));
        assert_eq!(tags[2].get("from").unwrap().as_i64(), Some(9));
        assert_eq!(tags[2].get("to").unwrap().as_i64(), Some(11));

        // Verify TexturePacker animations dictionary maps all 3 clips
        let tp = parse_json(&fs::read_to_string(dir.join("master_sheet_texturepacker.json")).unwrap()).unwrap();
        let anims = tp.get("animations").unwrap();
        assert_eq!(anims.get("idle").unwrap().as_array().unwrap().len(), 3);
        assert_eq!(anims.get("walk").unwrap().as_array().unwrap().len(), 6);
        assert_eq!(anims.get("attack").unwrap().as_array().unwrap().len(), 3);

        // Verify single Godot 4 SpriteFrames .tres embeds all 3 animations + loop flags
        let tres = fs::read_to_string(dir.join("master_sheet_godot.tres")).unwrap();
        assert!(tres.contains("[gd_resource type=\"SpriteFrames\" load_steps=14 format=3]"));
        assert!(tres.contains("\"name\": &\"idle\""));
        assert!(tres.contains("\"name\": &\"walk\""));
        assert!(tres.contains("\"name\": &\"attack\""));
        assert!(tres.contains("\"loop\": true"));
        assert!(tres.contains("\"loop\": false"));
        assert!(tres.contains("AtlasTexture_0011"));

        // Verify missing clip returns clean Err
        let bad = MasterSheetConfig {
            clips: vec!["nonexistent".into()],
            ..cfg
        };
        assert!(export_master_sprite_sheet(&rig, &atlas, &bad, &dir).is_err());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn master_sheet_format_filter_and_clip_subset_emit_only_requested_outputs() {
        use crate::animation::{AnimationClip, RigAsset};
        use crate::atlas::pack_atlas;
        use crate::constraints::ConstraintRig;
        use crate::image::LayerImage;
        use crate::math::Color;
        use crate::skeleton::{Attachment, BoneData, RegionAttachment, SkeletonData, SlotData};

        assert_eq!(MasterSheetFormat::parse("all").unwrap(), MasterSheetFormat::All);
        assert_eq!(MasterSheetFormat::parse("aseprite").unwrap(), MasterSheetFormat::Aseprite);
        assert_eq!(MasterSheetFormat::parse("texturepacker").unwrap(), MasterSheetFormat::TexturePacker);
        assert_eq!(MasterSheetFormat::parse("godot").unwrap(), MasterSheetFormat::Godot);
        assert!(MasterSheetFormat::parse("unknown").is_err());

        let mut tex = RgbaImage::new(24, 24);
        for y in 4..20 {
            for x in 4..20 {
                tex.set_pixel(x, y, [250, 140, 60, 255]);
            }
        }
        let atlas = pack_atlas(
            "sub.png",
            &[LayerImage {
                name: "dot".into(),
                offset_x: 0,
                offset_y: 0,
                opacity: 1.0,
                visible: true,
                image: tex,
            }],
            2,
            true,
            true,
        )
        .unwrap();
        let mut s = SkeletonData::new("sub");
        s.width = 64.0;
        s.height = 64.0;
        let r = s.add_bone(BoneData::new("root", None));
        s.add_slot(SlotData::new("dot", r));
        s.default_skin.insert(
            "dot",
            Attachment::Region(RegionAttachment {
                name: "dot".into(),
                region_name: "dot".into(),
                x: 0.0,
                y: 0.0,
                rotation: 0.0,
                scale_x: 1.0,
                scale_y: 1.0,
                width: 20.0,
                height: 20.0,
                color: Color::WHITE,
            }),
        );
        s.compute_bind_poses();
        let rig = RigAsset {
            skeleton: s,
            constraints: ConstraintRig::default(),
            physics_chains: Vec::new(),
            animations: vec![
                AnimationClip::new("idle", 0.2, true),
                AnimationClip::new("jump", 0.3, false),
            ],
        };

        let dir = std::env::temp_dir().join("tendo_unit_v4524_subset_godot");
        let _ = fs::remove_dir_all(&dir);
        let cfg = MasterSheetConfig {
            clips: vec!["jump".into()],
            fps: 10.0,
            size: 64,
            ssaa: 1,
            cols: 0,
            autocrop: false,
            format: MasterSheetFormat::Godot,
            ..Default::default()
        };
        let rep = export_master_sprite_sheet(&rig, &atlas, &cfg, &dir).unwrap();
        assert_eq!(rep.total_frames, 3);
        assert_eq!(rep.clips, vec![("jump".into(), 0, 2)]);
        assert!(dir.join("master_sheet.png").exists());
        assert!(dir.join("master_sheet_godot.tres").exists());
        assert!(!dir.join("master_sheet_aseprite.json").exists());
        assert!(!dir.join("master_sheet_texturepacker.json").exists());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn master_sheet_unity_meta_emits_named_per_clip_slices_with_y_up_and_autocrop_pivot() {
        use crate::animation::{AnimationClip, RigAsset};
        use crate::atlas::pack_atlas;
        use crate::constraints::ConstraintRig;
        use crate::image::LayerImage;
        use crate::math::Color;
        use crate::skeleton::{Attachment, BoneData, RegionAttachment, SkeletonData, SlotData};

        assert_eq!(MasterSheetFormat::parse("unity").unwrap(), MasterSheetFormat::Unity);
        let mut tex = RgbaImage::new(24, 24);
        for y in 4..20 {
            for x in 4..20 {
                tex.set_pixel(x, y, [80, 160, 255, 255]);
            }
        }
        let atlas = pack_atlas(
            "u.png",
            &[LayerImage {
                name: "dot".into(),
                offset_x: 0,
                offset_y: 0,
                opacity: 1.0,
                visible: true,
                image: tex,
            }],
            2,
            true,
            true,
        )
        .unwrap();
        let mut s = SkeletonData::new("u");
        s.width = 64.0;
        s.height = 64.0;
        let r = s.add_bone(BoneData::new("root", None));
        s.add_slot(SlotData::new("dot", r));
        s.default_skin.insert(
            "dot",
            Attachment::Region(RegionAttachment {
                name: "dot".into(),
                region_name: "dot".into(),
                x: 0.0,
                y: 0.0,
                rotation: 0.0,
                scale_x: 1.0,
                scale_y: 1.0,
                width: 20.0,
                height: 20.0,
                color: Color::WHITE,
            }),
        );
        s.compute_bind_poses();
        let rig = RigAsset {
            skeleton: s,
            constraints: ConstraintRig::default(),
            physics_chains: Vec::new(),
            animations: vec![
                AnimationClip::new("idle", 0.2, true),
                AnimationClip::new("run", 0.2, true),
            ],
        };

        let dir = std::env::temp_dir().join("tendo_unit_v4525_unity_sheet");
        let _ = fs::remove_dir_all(&dir);
        let cfg = MasterSheetConfig {
            clips: Vec::new(),
            fps: 10.0,
            size: 64,
            ssaa: 1,
            cols: 2,
            autocrop: true,
            format: MasterSheetFormat::Unity,
            ..Default::default()
        };
        let rep = export_master_sprite_sheet(&rig, &atlas, &cfg, &dir).unwrap();
        assert_eq!(rep.total_frames, 4);
        assert!(dir.join("master_sheet.png.meta").exists());
        assert!(!dir.join("master_sheet_godot.tres").exists());
        let meta = fs::read_to_string(dir.join("master_sheet.png.meta")).unwrap();
        assert!(meta.contains("spriteMode: 2"));
        assert!(meta.contains("name: idle_0000"));
        assert!(meta.contains("name: idle_0001"));
        assert!(meta.contains("name: run_0000"));
        assert!(meta.contains("name: run_0001"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn generate_unity_sprite_meta_named_validates_guids_and_y_up_rects() {
        let rects = vec![(0, 0, 32, 32), (32, 0, 32, 32), (0, 32, 32, 32)];
        let names = vec!["slash_0000".into(), "slash_0001".into(), "idle_0000".into()];
        let a = generate_unity_sprite_meta_named("hero", 64, &rects, &names, (0.5, 0.25));
        let b = generate_unity_sprite_meta_named("hero", 64, &rects, &names, (0.5, 0.25));
        assert_eq!(a, b);
        assert!(a.contains("name: slash_0000"));
        assert!(a.contains("name: idle_0000"));
        // Top row (oy=0, fh=32) in 64px sheet -> Unity bottom-left y = 64 - 32 = 32
        assert!(a.contains("y: 32"));
        // Bottom row (oy=32, fh=32) -> Unity bottom-left y = 0
        assert!(a.contains("y: 0"));
        assert!(a.contains("pivot: {x: 0.500000, y: 0.250000}"));
    }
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
