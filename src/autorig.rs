//! Zero-DSL automatic rigging & starter animation inference (`tendo auto-rig`).
//!
//! Analyzes layered PNG folders or Adobe PSD files (layer bounding boxes, alpha-weighted
//! centroids, overlap adjacency, and semantic layer names) to synthesize a clean, compilable
//! `.tendo` DSL file containing:
//! - Hierarchical topologically ordered skeleton (`root -> hips -> torso -> head / limbs`)
//! - CDT mesh slots with automatic DQS bone binding & blend mode preservation
//! - 2-bone secondary physics chains (`spring` on hair, `verlet` on cape/ribbon/tail/cloth)
//! - Smooth looping breathing `idle` starter animation

use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;
use std::path::Path;

use crate::dsl::load_layers_from_source;
use crate::image::LayerImage;
use crate::math::{Affine2D, RAD_TO_DEG, Vec2, wrap_angle_deg};
use crate::skeleton::BlendMode;

/// Semantic body-part role inferred from layer name and geometry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SemanticRole {
    Torso,
    Head,
    FaceFeature,
    Hair,
    ClothTail,
    ArmLeft,
    ArmRight,
    LegLeft,
    LegRight,
    Wing,
    Weapon,
    Accessory,
}

impl SemanticRole {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Torso => "torso",
            Self::Head => "head",
            Self::FaceFeature => "face_feature",
            Self::Hair => "hair",
            Self::ClothTail => "cloth_tail",
            Self::ArmLeft => "arm_l",
            Self::ArmRight => "arm_r",
            Self::LegLeft => "leg_l",
            Self::LegRight => "leg_r",
            Self::Wing => "wing",
            Self::Weapon => "weapon",
            Self::Accessory => "accessory",
        }
    }
}

/// Configuration for automatic rig inference.
#[derive(Debug, Clone)]
pub struct AutoRigConfig {
    pub name: String,
    pub fps: f32,
    /// Optional `source=...` path written into the `.tendo` header (forward slashes for portability).
    pub source_hint: Option<String>,
    /// Optional per-layer blend mode overrides (e.g. extracted from PSD `PsdLayerMeta`).
    pub blend_overrides: HashMap<String, BlendMode>,
}

impl Default for AutoRigConfig {
    fn default() -> Self {
        Self {
            name: "auto_rig".into(),
            fps: 60.0,
            source_hint: None,
            blend_overrides: HashMap::new(),
        }
    }
}

/// Result of `infer_auto_rig` containing ready-to-compile `.tendo` DSL and summary stats.
#[derive(Debug, Clone)]
pub struct AutoRigReport {
    pub dsl: String,
    pub width: u32,
    pub height: u32,
    pub bone_count: usize,
    pub slot_count: usize,
    pub physics_chains: usize,
    pub semantic_roles: Vec<(String, SemanticRole)>,
}

struct AnalyzedLayer {
    raw_name: String,
    id: String,
    role: SemanticRole,
    blend: BlendMode,
    /// World-space AABB (Y-up centered on canvas).
    min: Vec2,
    max: Vec2,
    /// Alpha-weighted centroid in skeleton world coordinates (Y-up).
    centroid: Vec2,
    width: f32,
    height: f32,
}

impl AnalyzedLayer {
    fn overlap_area(&self, other: &Self) -> f32 {
        let ox = (self.max.x.min(other.max.x) - self.min.x.max(other.min.x)).max(0.0);
        let oy = (self.max.y.min(other.max.y) - self.min.y.max(other.min.y)).max(0.0);
        ox * oy
    }
}

fn sanitize_ident(raw: &str, used: &mut HashSet<String>) -> String {
    let mut base: String = raw
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' {
                c.to_ascii_lowercase()
            } else {
                '_'
            }
        })
        .collect();
    while base.contains("__") {
        base = base.replace("__", "_");
    }
    let base = base.trim_matches('_').to_string();
    let base = if base.is_empty() || base.as_bytes()[0].is_ascii_digit() {
        format!("part_{base}")
    } else {
        base
    };
    let mut cand = base.clone();
    let mut n = 2usize;
    while !used.insert(cand.clone()) {
        cand = format!("{base}_{n}");
        n += 1;
    }
    cand
}

fn classify_role(name: &str, centroid_x: f32, ref_center_x: f32) -> SemanticRole {
    let s = name.to_ascii_lowercase();
    let has = |keys: &[&str]| keys.iter().any(|k| s.contains(k));

    let is_left_hint = s.ends_with("_l")
        || s.contains("_l_")
        || s.contains("left")
        || s.contains("back")
        || s.starts_with("l_");
    let is_right_hint = s.ends_with("_r")
        || s.contains("_r_")
        || s.contains("right")
        || s.contains("front")
        || s.starts_with("r_");

    if has(&[
        "eye", "sclera", "iris", "eyelid", "brow", "mouth", "nose", "blush", "glasses", "visor",
    ]) {
        return SemanticRole::FaceFeature;
    }
    if has(&[
        "hair", "bangs", "ahoge", "ponytail", "braid", "twintail", "lock",
    ]) {
        return SemanticRole::Hair;
    }
    if has(&[
        "cape", "cloak", "scarf", "ribbon", "tail", "sash", "tassel", "skirt", "coat", "tent",
        "flag",
    ]) {
        return SemanticRole::ClothTail;
    }
    if has(&[
        "weapon", "sword", "katana", "blade", "staff", "wand", "bow", "shield", "spear", "gun",
        "axe", "dagger", "lance",
    ]) {
        return SemanticRole::Weapon;
    }
    if has(&["wing", "feather", "fin"]) {
        return SemanticRole::Wing;
    }
    if has(&["head", "face", "skull", "helmet", "hood", "neck", "crown"]) {
        return SemanticRole::Head;
    }
    if has(&[
        "torso", "body", "chest", "core", "waist", "hips", "pelvis", "armor", "suit", "dress",
        "shirt", "shoulder",
    ]) {
        return SemanticRole::Torso;
    }
    if has(&["arm", "hand", "sleeve", "gauntlet", "glove", "elbow"]) {
        if is_left_hint && !is_right_hint {
            return SemanticRole::ArmLeft;
        }
        if is_right_hint && !is_left_hint {
            return SemanticRole::ArmRight;
        }
        return if centroid_x < ref_center_x {
            SemanticRole::ArmLeft
        } else {
            SemanticRole::ArmRight
        };
    }
    if has(&["leg", "thigh", "shin", "foot", "feet", "boot", "shoe", "knee"]) {
        if is_left_hint && !is_right_hint {
            return SemanticRole::LegLeft;
        }
        if is_right_hint && !is_left_hint {
            return SemanticRole::LegRight;
        }
        return if centroid_x < ref_center_x {
            SemanticRole::LegLeft
        } else {
            SemanticRole::LegRight
        };
    }
    SemanticRole::Accessory
}

struct PlannedBone {
    name: String,
    parent: Option<String>,
    local_x: f32,
    local_y: f32,
    local_rot: f32,
    length: f32,
    world_pos: Vec2,
    world_rot: f32,
    world_xform: Affine2D,
}

fn add_world_bone(
    bones: &mut Vec<PlannedBone>,
    bone_map: &mut HashMap<String, usize>,
    name: String,
    parent: Option<&str>,
    world_pos: Vec2,
    world_rot: f32,
    length: f32,
) {
    let (local_x, local_y, local_rot) = if let Some(pname) = parent
        && let Some(&pi) = bone_map.get(pname)
    {
        let p = &bones[pi];
        let inv = p.world_xform.inverse().unwrap_or(Affine2D::IDENTITY);
        let lp = inv.transform_point(world_pos);
        (lp.x, lp.y, wrap_angle_deg(world_rot - p.world_rot))
    } else {
        (world_pos.x, world_pos.y, world_rot)
    };
    let world_xform = Affine2D::from_trs_shear(world_pos.x, world_pos.y, world_rot, 1.0, 1.0, 0.0, 0.0);
    let idx = bones.len();
    bone_map.insert(name.clone(), idx);
    bones.push(PlannedBone {
        name,
        parent: parent.map(String::from),
        local_x,
        local_y,
        local_rot,
        length: length.max(12.0),
        world_pos,
        world_rot,
        world_xform,
    });
}

/// Analyze transparent artwork layers and synthesize a ready-to-compile `.tendo` DSL rig + idle animation.
pub fn infer_auto_rig(
    layers: &[LayerImage],
    canvas_size: Option<(u32, u32)>,
    cfg: &AutoRigConfig,
) -> Result<AutoRigReport, String> {
    let active_layers: Vec<&LayerImage> = {
        let vis: Vec<&LayerImage> = layers.iter().filter(|l| l.visible).collect();
        if vis.is_empty() {
            layers.iter().collect()
        } else {
            vis
        }
    };
    if active_layers.is_empty() {
        return Err("auto-rig requires at least 1 artwork layer".into());
    }

    // Determine shared canvas size
    let (cw, ch) = canvas_size.unwrap_or_else(|| {
        let mut max_r = 64i32;
        let mut max_b = 64i32;
        for l in &active_layers {
            max_r = max_r.max(l.offset_x + l.image.width as i32);
            max_b = max_b.max(l.offset_y + l.image.height as i32);
        }
        (max_r.max(64) as u32, max_b.max(64) as u32)
    });
    let cwf = cw as f32;
    let chf = ch as f32;

    // Pass 1: extract trimmed bounds & alpha-weighted centroids
    struct RawStats<'a> {
        layer: &'a LayerImage,
        min: Vec2,
        max: Vec2,
        centroid: Vec2,
        w: f32,
        h: f32,
    }
    let mut raw_stats = Vec::with_capacity(active_layers.len());
    let mut all_min = Vec2::new(f32::INFINITY, f32::INFINITY);
    let mut all_max = Vec2::new(f32::NEG_INFINITY, f32::NEG_INFINITY);

    for l in &active_layers {
        let (trimmed, off_x, off_y) = l.image.trim_transparent(2);
        let tw = trimmed.width as f32;
        let th = trimmed.height as f32;
        let left_px = l.offset_x as f32 + off_x as f32;
        let top_px = l.offset_y as f32 + off_y as f32;

        // Compute alpha-weighted centroid inside trimmed image
        let mut sum_a = 0.0f64;
        let mut sum_x = 0.0f64;
        let mut sum_y = 0.0f64;
        for y in 0..trimmed.height {
            for x in 0..trimmed.width {
                let a = trimmed.get_pixel(x, y)[3] as f64;
                if a > 10.0 {
                    sum_a += a;
                    sum_x += (x as f64 + 0.5) * a;
                    sum_y += (y as f64 + 0.5) * a;
                }
            }
        }
        let (cx_local, cy_local) = if sum_a > 1.0 {
            ((sum_x / sum_a) as f32, (sum_y / sum_a) as f32)
        } else {
            (tw * 0.5, th * 0.5)
        };

        let min_w = Vec2::new(left_px - cwf * 0.5, chf * 0.5 - (top_px + th));
        let max_w = Vec2::new(left_px + tw - cwf * 0.5, chf * 0.5 - top_px);
        let centroid = Vec2::new(
            left_px + cx_local - cwf * 0.5,
            chf * 0.5 - (top_px + cy_local),
        );
        all_min = all_min.min(min_w);
        all_max = all_max.max(max_w);
        raw_stats.push(RawStats {
            layer: l,
            min: min_w,
            max: max_w,
            centroid,
            w: tw,
            h: th,
        });
    }

    let global_center_x = (all_min.x + all_max.x) * 0.5;
    let total_h = (all_max.y - all_min.y).max(32.0);

    // Pass 2: semantic classification + sanitized identifiers
    let mut used_ids: HashSet<String> = HashSet::from([
        "root".into(),
        "hips".into(),
        "chest".into(),
        "head".into(),
    ]);
    let mut analyzed = Vec::with_capacity(raw_stats.len());
    for rs in raw_stats {
        let role = classify_role(&rs.layer.name, rs.centroid.x, global_center_x);
        let id = sanitize_ident(&rs.layer.name, &mut used_ids);
        let blend = cfg
            .blend_overrides
            .get(&rs.layer.name)
            .copied()
            .unwrap_or(BlendMode::Normal);
        analyzed.push(AnalyzedLayer {
            raw_name: rs.layer.name.clone(),
            id,
            role,
            blend,
            min: rs.min,
            max: rs.max,
            centroid: rs.centroid,
            width: rs.w,
            height: rs.h,
        });
    }

    // Locate anchor landmarks from torso & head (falling back to overall silhouette proportions)
    let torso_idx = analyzed.iter().position(|a| a.role == SemanticRole::Torso);
    let head_idx = analyzed.iter().position(|a| a.role == SemanticRole::Head);

    let root_pos = Vec2::new(global_center_x, all_min.y);
    let (hips_pos, chest_pos, chest_len) = if let Some(ti) = torso_idx {
        let t = &analyzed[ti];
        let hp = Vec2::new(t.centroid.x, t.min.y + t.height * 0.28);
        let cp = Vec2::new(t.centroid.x, t.min.y + t.height * 0.62);
        let cl = (t.height * 0.36).max(20.0);
        (hp, cp, cl)
    } else {
        let hp = Vec2::new(global_center_x, all_min.y + total_h * 0.38);
        let cp = Vec2::new(global_center_x, all_min.y + total_h * 0.58);
        let cl = (total_h * 0.20).max(20.0);
        (hp, cp, cl)
    };
    let (head_pos, head_len) = if let Some(hi) = head_idx {
        let h = &analyzed[hi];
        (
            Vec2::new(h.centroid.x, h.min.y + h.height * 0.15),
            (h.height * 0.72).max(20.0),
        )
    } else {
        (
            Vec2::new(chest_pos.x, chest_pos.y + chest_len),
            (total_h * 0.22).max(20.0),
        )
    };

    // Build core spine hierarchy: root -> hips -> chest -> head
    let mut bones: Vec<PlannedBone> = Vec::new();
    let mut bone_map: HashMap<String, usize> = HashMap::new();

    add_world_bone(&mut bones, &mut bone_map, "root".into(), None, root_pos, 0.0, 20.0);
    let hips_len = hips_pos.distance(chest_pos).max(18.0);
    add_world_bone(
        &mut bones,
        &mut bone_map,
        "hips".into(),
        Some("root"),
        hips_pos,
        90.0,
        hips_len,
    );
    add_world_bone(
        &mut bones,
        &mut bone_map,
        "chest".into(),
        Some("hips"),
        chest_pos,
        90.0,
        chest_len,
    );
    add_world_bone(
        &mut bones,
        &mut bone_map,
        "head".into(),
        Some("chest"),
        head_pos,
        90.0,
        head_len,
    );

    // Track per-layer bone bindings & secondary physics chains
    struct SlotPlan {
        name: String,
        layer: String,
        bone: String,
        bind: Vec<String>,
        blend: BlendMode,
        spacing: f32,
    }
    struct PhysPlan {
        name: String,
        bones: Vec<String>,
        solver: &'static str,
        gravity: f32,
        wind: f32,
        gust: f32,
        damping: f32,
    }

    let mut slot_plans: Vec<SlotPlan> = Vec::with_capacity(analyzed.len());
    let mut phys_plans: Vec<PhysPlan> = Vec::new();
    let mut arm_bones: Vec<(usize, String)> = Vec::new(); // (layer_idx, bone_name)
    let mut wing_bones: Vec<String> = Vec::new();
    let mut weapon_bones: Vec<String> = Vec::new();

    // First create bones for limbs/wings/hair/cloth so weapons & accessories can attach to them!
    let mut layer_primary_bone: Vec<String> = vec!["chest".into(); analyzed.len()];
    let mut layer_bind_bones: Vec<Vec<String>> = vec![vec!["chest".into()]; analyzed.len()];

    for (idx, al) in analyzed.iter().enumerate() {
        match al.role {
            SemanticRole::Torso => {
                layer_primary_bone[idx] = "hips".into();
                layer_bind_bones[idx] = vec!["hips".into(), "chest".into()];
            }
            SemanticRole::Head => {
                layer_primary_bone[idx] = "head".into();
                layer_bind_bones[idx] = vec!["head".into()];
            }
            SemanticRole::FaceFeature => {
                let bname = format!("b_{}", al.id);
                add_world_bone(
                    &mut bones,
                    &mut bone_map,
                    bname.clone(),
                    Some("head"),
                    al.centroid,
                    0.0,
                    (al.width.max(al.height) * 0.4).max(12.0),
                );
                layer_primary_bone[idx] = bname.clone();
                layer_bind_bones[idx] = vec![bname];
            }
            SemanticRole::ArmLeft | SemanticRole::ArmRight => {
                let bname = format!("b_{}", al.id);
                let pivot = Vec2::new(
                    if al.role == SemanticRole::ArmLeft {
                        al.max.x - al.width * 0.25
                    } else {
                        al.min.x + al.width * 0.25
                    },
                    al.max.y - al.height * 0.15,
                );
                let tip = Vec2::new(
                    if al.role == SemanticRole::ArmLeft {
                        al.min.x + al.width * 0.2
                    } else {
                        al.max.x - al.width * 0.2
                    },
                    al.min.y + al.height * 0.15,
                );
                let dir = tip - pivot;
                let angle = dir.y.atan2(dir.x) * RAD_TO_DEG;
                let len = dir.length().max(20.0);
                add_world_bone(
                    &mut bones,
                    &mut bone_map,
                    bname.clone(),
                    Some("chest"),
                    pivot,
                    angle,
                    len,
                );
                arm_bones.push((idx, bname.clone()));
                layer_primary_bone[idx] = bname.clone();
                layer_bind_bones[idx] = vec!["chest".into(), bname];
            }
            SemanticRole::LegLeft | SemanticRole::LegRight => {
                let bname = format!("b_{}", al.id);
                let pivot = Vec2::new(al.centroid.x, al.max.y - al.height * 0.12);
                let len = (al.height * 0.8).max(20.0);
                add_world_bone(
                    &mut bones,
                    &mut bone_map,
                    bname.clone(),
                    Some("hips"),
                    pivot,
                    -90.0,
                    len,
                );
                layer_primary_bone[idx] = bname.clone();
                layer_bind_bones[idx] = vec!["hips".into(), bname];
            }
            SemanticRole::Wing => {
                let bname = format!("b_{}", al.id);
                let is_left = al.centroid.x < chest_pos.x;
                let pivot = Vec2::new(
                    if is_left { al.max.x - al.width * 0.15 } else { al.min.x + al.width * 0.15 },
                    al.centroid.y,
                );
                let tip = Vec2::new(
                    if is_left { al.min.x + al.width * 0.1 } else { al.max.x - al.width * 0.1 },
                    al.max.y - al.height * 0.25,
                );
                let dir = tip - pivot;
                let angle = dir.y.atan2(dir.x) * RAD_TO_DEG;
                add_world_bone(
                    &mut bones,
                    &mut bone_map,
                    bname.clone(),
                    Some("chest"),
                    pivot,
                    angle,
                    dir.length().max(24.0),
                );
                wing_bones.push(bname.clone());
                layer_primary_bone[idx] = bname.clone();
                layer_bind_bones[idx] = vec!["chest".into(), bname];
            }
            SemanticRole::Hair | SemanticRole::ClothTail => {
                let is_hair = al.role == SemanticRole::Hair;
                let parent_bone = if is_hair { "head" } else { "chest" };
                let b0 = format!("{}_0", al.id);
                let b1 = format!("{}_1", al.id);
                let start = Vec2::new(al.centroid.x, al.max.y - al.height * 0.12);
                let end = Vec2::new(al.centroid.x, al.min.y + al.height * 0.1);
                let mid = start.lerp(end, 0.5);
                let seg_len = (start.distance(end) * 0.5).max(16.0);
                let dir = end - start;
                let angle = if dir.length() > 1.0 {
                    dir.y.atan2(dir.x) * RAD_TO_DEG
                } else {
                    -90.0
                };
                add_world_bone(
                    &mut bones,
                    &mut bone_map,
                    b0.clone(),
                    Some(parent_bone),
                    start,
                    angle,
                    seg_len,
                );
                add_world_bone(
                    &mut bones,
                    &mut bone_map,
                    b1.clone(),
                    Some(&b0),
                    mid,
                    angle,
                    seg_len,
                );
                phys_plans.push(PhysPlan {
                    name: format!("{}_phys", al.id),
                    bones: vec![b0.clone(), b1.clone()],
                    solver: if is_hair { "spring" } else { "verlet" },
                    gravity: if is_hair { 140.0 } else { 210.0 },
                    wind: if is_hair { -35.0 } else { -85.0 },
                    gust: if is_hair { 25.0 } else { 55.0 },
                    damping: if is_hair { 0.22 } else { 0.16 },
                });
                layer_primary_bone[idx] = b0.clone();
                layer_bind_bones[idx] = vec![parent_bone.into(), b0, b1];
            }
            SemanticRole::Weapon | SemanticRole::Accessory => {}
        }
    }

    // Second pass: attach weapons (preferring overlapping/nearest arm) & accessories by overlap adjacency
    for (idx, al) in analyzed.iter().enumerate() {
        match al.role {
            SemanticRole::Weapon => {
                let parent_bone = arm_bones
                    .iter()
                    .max_by(|(li_a, _), (li_b, _)| {
                        let ov_a = al.overlap_area(&analyzed[*li_a]);
                        let ov_b = al.overlap_area(&analyzed[*li_b]);
                        let score_a = ov_a - al.centroid.distance(analyzed[*li_a].centroid) * 0.25;
                        let score_b = ov_b - al.centroid.distance(analyzed[*li_b].centroid) * 0.25;
                        score_a.total_cmp(&score_b)
                    })
                    .map(|(_, bn)| bn.as_str())
                    .unwrap_or("chest");
                let bname = format!("b_{}", al.id);
                let len = al.width.hypot(al.height).clamp(20.0, 120.0);
                let angle = if al.height >= al.width { 90.0 } else { 0.0 };
                add_world_bone(
                    &mut bones,
                    &mut bone_map,
                    bname.clone(),
                    Some(parent_bone),
                    al.centroid,
                    angle,
                    len,
                );
                weapon_bones.push(bname.clone());
                layer_primary_bone[idx] = bname.clone();
                layer_bind_bones[idx] = vec![bname];
            }
            SemanticRole::Accessory => {
                // Attach to structurally closest / highest-overlap landmark bone
                let candidates = ["head", "chest", "hips"];
                let parent_bone = candidates
                    .iter()
                    .copied()
                    .min_by(|&a, &b| {
                        let da = al.centroid.distance(bones[bone_map[a]].world_pos);
                        let db = al.centroid.distance(bones[bone_map[b]].world_pos);
                        da.total_cmp(&db)
                    })
                    .unwrap_or("chest");
                let bname = format!("b_{}", al.id);
                add_world_bone(
                    &mut bones,
                    &mut bone_map,
                    bname.clone(),
                    Some(parent_bone),
                    al.centroid,
                    0.0,
                    (al.width.max(al.height) * 0.5).max(14.0),
                );
                layer_primary_bone[idx] = bname.clone();
                layer_bind_bones[idx] = vec![bname];
            }
            _ => {}
        }
    }

    for (idx, al) in analyzed.iter().enumerate() {
        let dim = al.width.max(al.height);
        let spacing = (dim / 6.5).clamp(10.0, 22.0).round();
        slot_plans.push(SlotPlan {
            name: al.id.clone(),
            layer: al.raw_name.clone(),
            bone: layer_primary_bone[idx].clone(),
            bind: layer_bind_bones[idx].clone(),
            blend: al.blend,
            spacing,
        });
    }

    // Emit clean, human-readable `.tendo` DSL
    let mut dsl = String::with_capacity(2048);
    let _ = writeln!(dsl, "# Auto-generated by `tendo auto-rig`");
    if let Some(src) = &cfg.source_hint {
        let safe_src = src.replace('\\', "/");
        let _ = writeln!(
            dsl,
            "rig {} size={}x{} fps={} source={}",
            cfg.name, cw, ch, cfg.fps as u32, safe_src
        );
    } else {
        let _ = writeln!(
            dsl,
            "rig {} size={}x{} fps={}",
            cfg.name, cw, ch, cfg.fps as u32
        );
    }
    dsl.push('\n');

    for b in &bones {
        if let Some(p) = &b.parent {
            let _ = writeln!(
                dsl,
                "bone {} parent={} at {:.1},{:.1} len={:.1} rot={:.1}",
                b.name, p, b.local_x, b.local_y, b.length, b.local_rot
            );
        } else {
            let _ = writeln!(
                dsl,
                "bone {} at {:.1},{:.1} len={:.1} rot={:.1}",
                b.name, b.local_x, b.local_y, b.length, b.local_rot
            );
        }
    }
    dsl.push('\n');

    for s in &slot_plans {
        let bind_csv = s.bind.join(",");
        let blend_part = if s.blend != BlendMode::Normal {
            format!(" blend={}", s.blend.as_spine_str())
        } else {
            String::new()
        };
        let layer_part = if s.layer != s.name {
            format!(" layer={}", s.layer)
        } else {
            String::new()
        };
        let _ = writeln!(
            dsl,
            "slot {} bone={}{} bind={} skin=dqs{} spacing={:.0}",
            s.name, s.bone, layer_part, bind_csv, blend_part, s.spacing
        );
    }

    if !phys_plans.is_empty() {
        dsl.push('\n');
        for p in &phys_plans {
            let _ = writeln!(
                dsl,
                "physics {} bones={} solver={} gravity={:.0} wind={:.0} gust={:.0} damping={:.2}",
                p.name,
                p.bones.join(","),
                p.solver,
                p.gravity,
                p.wind,
                p.gust,
                p.damping
            );
        }
    }

    // Starter breathing idle animation
    let bob = (total_h * 0.015).clamp(2.0, 6.0);
    dsl.push('\n');
    let _ = writeln!(dsl, "anim idle duration=1.6 loop=true");
    let _ = writeln!(
        dsl,
        "  key hips.translate 0.0=(0,0) 0.8=(0,{bob:.1}) 1.6=(0,0) curve=ease"
    );
    let _ = writeln!(
        dsl,
        "  key chest.rotate 0.0=0 0.8=2.2 1.6=0 curve=ease"
    );
    let _ = writeln!(
        dsl,
        "  key head.rotate 0.0=0 0.8=-3.0 1.6=0 curve=ease"
    );
    for (_, bn) in &arm_bones {
        let _ = writeln!(dsl, "  key {bn}.rotate 0.0=0 0.8=4.5 1.6=0 curve=ease");
    }
    for bn in &wing_bones {
        let _ = writeln!(dsl, "  key {bn}.rotate 0.0=-8 0.8=10 1.6=-8 curve=ease");
    }
    for bn in &weapon_bones {
        let _ = writeln!(dsl, "  key {bn}.rotate 0.0=0 0.8=-3.5 1.6=0 curve=ease");
    }

    let semantic_roles = analyzed.into_iter().map(|a| (a.raw_name, a.role)).collect();
    Ok(AutoRigReport {
        dsl,
        width: cw,
        height: ch,
        bone_count: bones.len(),
        slot_count: slot_plans.len(),
        physics_chains: phys_plans.len(),
        semantic_roles,
    })
}

/// Convenience entry point loading a PNG folder or `.psd` file, running `infer_auto_rig`,
/// and optionally writing the generated `.tendo` DSL to `out_dsl`.
pub fn infer_auto_rig_from_path(
    source: &Path,
    out_dsl: Option<&Path>,
    name_override: Option<&str>,
    fps: f32,
) -> Result<AutoRigReport, String> {
    #[cfg_attr(not(feature = "psd"), allow(unused_mut))]
    let mut cfg = AutoRigConfig {
        name: name_override
            .map(String::from)
            .unwrap_or_else(|| {
                let stem = source
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or("auto_rig");
                let mut tmp = HashSet::new();
                sanitize_ident(stem, &mut tmp)
            }),
        fps,
        source_hint: Some(source.to_string_lossy().replace('\\', "/")),
        blend_overrides: HashMap::new(),
    };

    #[cfg(feature = "psd")]
    let (layers, canvas_size) = if source
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("psd"))
    {
        let doc = crate::psd::load_psd(source)?;
        for m in &doc.layer_meta {
            cfg.blend_overrides
                .insert(m.name.clone(), m.blend_mode.to_spine_blend());
        }
        (doc.layers, Some((doc.width, doc.height)))
    } else {
        (load_layers_from_source(source)?, None)
    };

    #[cfg(not(feature = "psd"))]
    let (layers, canvas_size) = (load_layers_from_source(source)?, None);

    let report = infer_auto_rig(&layers, canvas_size, &cfg)?;
    if let Some(out_p) = out_dsl {
        if let Some(parent) = out_p.parent()
            && !parent.as_os_str().is_empty()
        {
            std::fs::create_dir_all(parent).map_err(|e| format!("create auto-rig dir: {e}"))?;
        }
        std::fs::write(out_p, &report.dsl).map_err(|e| format!("write auto-rig dsl: {e}"))?;
    }
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dsl::{compile_dsl, parse_dsl};
    use crate::image::RgbaImage;

    fn rect_layer(name: &str, x: i32, y: i32, w: u32, h: u32, rgba: [u8; 4]) -> LayerImage {
        let mut img = RgbaImage::new(w, h);
        img.fill(rgba);
        LayerImage {
            name: name.into(),
            offset_x: x,
            offset_y: y,
            opacity: 1.0,
            visible: true,
            image: img,
        }
    }

    #[test]
    fn auto_rig_infers_hierarchy_physics_and_compiles_cleanly() {
        let layers = vec![
            rect_layer("cape", 90, 120, 76, 130, [160, 30, 50, 255]),
            rect_layer("torso", 96, 110, 64, 96, [80, 110, 180, 255]),
            rect_layer("leg_l", 96, 200, 26, 70, [60, 70, 95, 255]),
            rect_layer("leg_r", 134, 200, 26, 70, [60, 70, 95, 255]),
            rect_layer("arm_l", 64, 115, 32, 72, [210, 180, 155, 255]),
            rect_layer("arm_r", 160, 115, 32, 72, [210, 180, 155, 255]),
            rect_layer("weapon_sword", 180, 70, 18, 95, [220, 230, 245, 255]),
            rect_layer("head", 102, 50, 52, 58, [245, 210, 190, 255]),
            rect_layer("hair_back", 94, 48, 68, 92, [50, 70, 130, 255]),
            rect_layer("eye_l", 112, 72, 10, 8, [40, 170, 255, 255]),
        ];

        let report = infer_auto_rig(&layers, Some((256, 300)), &AutoRigConfig::default())
            .expect("infer auto rig");
        assert!(report.bone_count >= 12, "bones={}", report.bone_count);
        assert_eq!(report.slot_count, layers.len());
        assert_eq!(report.physics_chains, 2, "expected cape + hair physics");
        assert!(report.dsl.contains("physics cape_phys"));
        assert!(report.dsl.contains("physics hair_back_phys"));
        assert!(report.dsl.contains("anim idle"));

        // Generated DSL must parse and compile into an executable RigAsset with zero errors!
        let spec = parse_dsl(&report.dsl).expect("parse generated DSL");
        let (rig, atlas) = compile_dsl(&spec, &layers).expect("compile generated DSL");
        assert_eq!(rig.skeleton.slots.len(), layers.len());
        assert_eq!(rig.physics_chains.len(), 2);
        assert_eq!(rig.animations.len(), 1);
        assert!(atlas.regions.len() == layers.len());
    }
}
