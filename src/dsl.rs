//! AI-native declarative `.tendo` 2D rigging & animation DSL parser and compiler.
//!
//! Enables indie developers and AI agents to define a complete bone hierarchy, automatic CDT
//! mesh + geodesic heat-diffusion skinning, 2-Bone/FABRIK IK, Transform constraints, Spring/Verlet
//! secondary physics chains, and multi-clip Bézier animations in ~15 readable lines.

use std::path::Path;

use crate::animation::{
    AnimationClip, AttachmentKeyframe, Curve, DrawOrderKeyframe, RigAsset, ScalarKeyframe,
    Vec2Keyframe,
};
use crate::atlas::{TextureAtlas, pack_atlas};
use crate::constraints::{
    ConstraintRig, FabrikConstraintData, IkConstraintData, TransformConstraintData,
};
use crate::deformer::{WarpDeformer, WarpInterpolation};
use crate::image::{LayerImage, load_png_folder};
use crate::math::{Color, Vec2};
use crate::mesh_gen::{MeshGenConfig, generate_mesh_from_image};
use crate::param_rig::{BoneDelta, KeyformPose, MeshFfdDelta, ParamDef, ParamGrid2D, WarpCageDelta};
use crate::physics::{CollisionCapsule, PhysicsChainData, PhysicsSolver};
#[cfg(feature = "psd")]
use crate::psd::load_psd;
use crate::skeleton::{
    Attachment, BlendMode, BoneData, BoneWeight, BoundingBoxAttachment, ClippingAttachment,
    InheritMode, MeshAttachment, PointAttachment, SkeletonData, SkinningMode, SlotData,
};
use crate::skinning::{
    AutoBindConfig, CapsuleWeightConfig, auto_bind_weights, auto_weight_rig_slot,
    bind_clipping_to_bone, bind_rigid_to_bone, parse_subdivide_spec,
};

#[derive(Debug, Clone)]
pub struct DslRigSpec {
    pub name: String,
    pub width: f32,
    pub height: f32,
    pub fps: f32,
    pub source: Option<String>,
    pub bones: Vec<DslBone>,
    pub slots: Vec<DslSlot>,
    pub iks: Vec<DslIk>,
    pub fabriks: Vec<DslFabrik>,
    pub transforms: Vec<DslTransform>,
    pub paths: Vec<DslPathDef>,
    pub path_constraints: Vec<DslPathConstraint>,
    pub blendshapes: Vec<DslBlendShape>,
    pub clippings: Vec<DslClipping>,
    pub hitboxes: Vec<DslHitbox>,
    pub points: Vec<DslPoint>,
    pub capsules: Vec<DslCapsule>,
    pub physics: Vec<DslPhysics>,
    pub warp_deformers: Vec<DslWarpDeformer>,
    pub param_grids: Vec<DslParamGrid>,
    pub auto_weights: Vec<DslAutoWeight>,
    pub anims: Vec<DslAnim>,
}

#[derive(Debug, Clone)]
pub struct DslAutoWeight {
    pub slot: String,
    pub bones: Vec<String>,
    pub subdivide: Option<(usize, usize)>,
    pub falloff: f32,
    pub max_influences: usize,
}

#[derive(Debug, Clone)]
pub struct DslWarpDeformer {
    pub name: String,
    pub cols: usize,
    pub rows: usize,
    pub min: Vec2,
    pub max: Vec2,
    pub targets: Vec<String>,
    pub interpolation: WarpInterpolation,
}

#[derive(Debug, Clone)]
pub struct DslParamGrid {
    pub param_x: ParamDef,
    pub param_y: Option<ParamDef>,
    pub entries: Vec<(f32, f32, KeyformPose)>,
}

#[derive(Debug, Clone)]
pub struct DslClipping {
    pub name: String,
    pub bone: String,
    pub end_slot: String,
    pub before_slot: Option<String>,
    pub vertices: Vec<Vec2>,
}

#[derive(Debug, Clone)]
pub struct DslCapsule {
    pub physics_name: String,
    pub bone: String,
    pub local_a: Vec2,
    pub local_b: Vec2,
    pub radius: f32,
}

#[derive(Debug, Clone)]
pub struct DslPathDef {
    pub name: String,
    pub bone: String,
    pub knots: Vec<Vec2>,
    pub closed: bool,
}

#[derive(Debug, Clone)]
pub struct DslPathConstraint {
    pub name: String,
    pub bones: Vec<String>,
    pub target: String,
    pub position: f32,
    pub spacing: f32,
}

#[derive(Debug, Clone)]
pub struct DslBlendShape {
    pub slot: String,
    pub name: String,
    pub kind: String,
}

#[derive(Debug, Clone)]
pub struct DslBone {
    pub name: String,
    pub parent: Option<String>,
    pub x: f32,
    pub y: f32,
    pub length: f32,
    pub rotation: f32,
    pub scale_x: f32,
    pub scale_y: f32,
    pub inherit: InheritMode,
}

#[derive(Debug, Clone)]
pub struct DslSlot {
    pub name: String,
    pub bone: String,
    pub layer: String,
    pub bind_bones: Vec<String>,
    pub skinning: SkinningMode,
    pub blend: BlendMode,
    pub mesh_spacing: f32,
    /// Optional explicit world-space center placement `(x, y)` for the layer mesh.
    pub at: Option<Vec2>,
}

#[derive(Debug, Clone)]
pub struct DslIk {
    pub name: String,
    pub bones: Vec<String>,
    pub target: String,
    pub bend_positive: bool,
    pub softness: f32,
    pub stretch: bool,
    pub mix: f32,
}

#[derive(Debug, Clone)]
pub struct DslFabrik {
    pub name: String,
    pub bones: Vec<String>,
    pub target: String,
    pub max_angle_deg: Option<f32>,
    pub mix: f32,
}

#[derive(Debug, Clone)]
pub struct DslTransform {
    pub name: String,
    pub bones: Vec<String>,
    pub target: String,
    pub rotate_mix: f32,
    pub translate_mix: f32,
}

#[derive(Debug, Clone)]
pub struct DslPhysics {
    pub name: String,
    pub bones: Vec<String>,
    pub solver: PhysicsSolver,
    pub inertia: f32,
    pub stiffness: f32,
    pub damping: f32,
    pub gravity: f32,
    pub wind_x: f32,
    pub wind_gust: f32,
    pub wind_freq: f32,
    pub max_angle_deg: f32,
}

#[derive(Debug, Clone)]
pub struct DslHitbox {
    pub slot: String,
    pub name: String,
    pub bone: Option<String>,
    pub bind_bones: Vec<String>,
    pub vertices: Vec<Vec2>,
}

#[derive(Debug, Clone)]
pub struct DslPoint {
    pub slot: String,
    pub name: String,
    pub bone: Option<String>,
    pub x: f32,
    pub y: f32,
    pub rotation: f32,
}

#[derive(Debug, Clone)]
pub struct DslAttachKey {
    pub slot: String,
    pub time: f32,
    pub attachment: Option<String>,
}

#[derive(Debug, Clone)]
pub struct DslDrawOrderKey {
    pub time: f32,
    /// Ordered slot names (`empty` means reset to setup draw order).
    pub slots: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct DslAnim {
    pub name: String,
    pub duration: f32,
    pub looped: bool,
    pub keys: Vec<DslKeyTrack>,
    pub draw_orders: Vec<DslDrawOrderKey>,
    pub attachments: Vec<DslAttachKey>,
}

#[derive(Debug, Clone)]
pub enum DslKeyTrack {
    Rotate {
        bone: String,
        frames: Vec<ScalarKeyframe>,
    },
    Translate {
        bone: String,
        frames: Vec<Vec2Keyframe>,
    },
    Scale {
        bone: String,
        frames: Vec<Vec2Keyframe>,
    },
    Shear {
        bone: String,
        frames: Vec<Vec2Keyframe>,
    },
    BlendShape {
        slot: String,
        shape: String,
        frames: Vec<ScalarKeyframe>,
    },
    PathPosition {
        constraint: String,
        frames: Vec<ScalarKeyframe>,
    },
    PathSpacing {
        constraint: String,
        frames: Vec<ScalarKeyframe>,
    },
    PathMix {
        constraint: String,
        frames: Vec<crate::animation::PathMixKeyframe>,
    },
    Physics {
        constraint: String,
        property: crate::animation::PhysicsProperty,
        frames: Vec<ScalarKeyframe>,
    },
}

/// Parse a declarative `.tendo` DSL script into a typed `DslRigSpec`.
fn line_err(line_no: usize, msg: &str) -> String {
    format!("line {line_no}: {msg}")
}

fn line_err_arg(line_no: usize, msg: &str, arg: &str) -> String {
    format!("line {line_no}: {msg} '{arg}'")
}

pub fn parse_dsl(src: &str) -> Result<DslRigSpec, String> {
    let mut spec = DslRigSpec {
        name: "character".into(),
        width: 512.0,
        height: 512.0,
        fps: 60.0,
        source: None,
        bones: Vec::new(),
        slots: Vec::new(),
        iks: Vec::new(),
        fabriks: Vec::new(),
        transforms: Vec::new(),
        paths: Vec::new(),
        path_constraints: Vec::new(),
        blendshapes: Vec::new(),
        clippings: Vec::new(),
        hitboxes: Vec::new(),
        points: Vec::new(),
        capsules: Vec::new(),
        physics: Vec::new(),
        warp_deformers: Vec::new(),
        param_grids: Vec::new(),
        auto_weights: Vec::new(),
        anims: Vec::new(),
    };

    let mut active_grid: Option<DslParamGrid> = None;

    for (line_idx, raw_line) in src.lines().enumerate() {
        let line_no = line_idx + 1;
        let line = raw_line.split('#').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }

        // Inside a `param_grid ... { ... }` block
        if let Some(grid) = active_grid.as_mut() {
            if line == "}" {
                if let Some(done) = active_grid.take() {
                    spec.param_grids.push(done);
                }
                continue;
            }
            let (entry_line, closes_here) = if let Some(stripped) = line.strip_suffix('}') {
                (stripped.trim(), true)
            } else {
                (line, false)
            };
            if !entry_line.is_empty() {
                let (xk, yk, kf) =
                    parse_param_grid_entry(entry_line, grid.param_y.is_some(), line_no)?;
                grid.entries.push((xk, yk, kf));
            }
            if closes_here && let Some(done) = active_grid.take() {
                spec.param_grids.push(done);
            }
            continue;
        }

        let tokens: Vec<&str> = line.split_whitespace().collect();
        if tokens.is_empty() {
            continue;
        }

        match tokens[0] {
            "warp_deformer" => {
                if tokens.len() < 2 {
                    return Err(line_err(line_no, "expected warp_deformer name"));
                }
                let name = tokens[1].to_string();
                let kv = parse_kv(&tokens[2..]);
                let (cols, rows) = if let Some(g) = kv.get("grid")
                    && let Some((c, r)) = g.split_once('x').or_else(|| g.split_once('X'))
                {
                    (
                        c.parse::<usize>().map_err(|_| line_err_arg(line_no, "bad grid cols", c))?.max(2),
                        r.parse::<usize>().map_err(|_| line_err_arg(line_no, "bad grid rows", r))?.max(2),
                    )
                } else {
                    (3, 3)
                };
                let (min, max) = if let Some(b) = kv.get("bounds") {
                    let clean = b.trim_matches(|c| c == '(' || c == ')' || c == '[' || c == ']');
                    let vals: Result<Vec<f32>, _> = clean
                        .split(',')
                        .map(|s| parse_f32(s.trim(), line_no))
                        .collect();
                    let v = vals?;
                    if v.len() != 4 {
                        return Err(line_err(line_no, "warp_deformer bounds expects 4 numbers (x0,y0,x1,y1)"));
                    }
                    (Vec2::new(v[0], v[1]), Vec2::new(v[2], v[3]))
                } else {
                    (Vec2::new(-100.0, -100.0), Vec2::new(100.0, 100.0))
                };
                let targets: Vec<String> = kv
                    .get("targets")
                    .map(|t| {
                        t.trim_matches(|c| c == '[' || c == ']' || c == '(' || c == ')')
                            .split(',')
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                            .map(String::from)
                            .collect()
                    })
                    .unwrap_or_default();
                let interpolation = kv
                    .get("interp")
                    .map(|s| WarpInterpolation::from_str_loose(s))
                    .unwrap_or(WarpInterpolation::Bicubic);
                spec.warp_deformers.push(DslWarpDeformer {
                    name,
                    cols,
                    rows,
                    min,
                    max,
                    targets,
                    interpolation,
                });
            }
            "param_grid" => {
                let header = line
                    .strip_prefix("param_grid")
                    .unwrap_or("")
                    .trim()
                    .trim_end_matches('{')
                    .trim();
                let (px, py) = parse_param_grid_header(header, line_no)?;
                active_grid = Some(DslParamGrid {
                    param_x: px,
                    param_y: py,
                    entries: Vec::new(),
                });
            }
            "rig" => {
                if tokens.len() < 2 {
                    return Err(line_err(line_no, "expected rig name"));
                }
                spec.name = tokens[1].to_string();
                let kv = parse_kv(&tokens[2..]);
                if let Some(sz) = kv.get("size")
                    && let Some((w, h)) = sz.split_once('x')
                {
                    spec.width = parse_f32(w, line_no)?;
                    spec.height = parse_f32(h, line_no)?;
                }
                if let Some(fps) = kv.get("fps") {
                    spec.fps = parse_f32(fps, line_no)?;
                }
                if let Some(src_path) = kv.get("source") {
                    spec.source = Some((*src_path).to_string());
                }
            }
            "bone" => {
                if tokens.len() < 2 {
                    return Err(line_err(line_no, "expected bone name"));
                }
                let name = tokens[1].to_string();
                let mut parent = None;
                let mut x = 0.0f32;
                let mut y = 0.0f32;
                let mut length = 0.0f32;
                let mut rotation = 0.0f32;
                let mut scale_x = 1.0f32;
                let mut scale_y = 1.0f32;
                let mut inherit = InheritMode::Normal;

                let mut i = 2;
                while i < tokens.len() {
                    if tokens[i] == "at" && i + 1 < tokens.len() {
                        let (px, py) = parse_pair(tokens[i + 1], line_no)?;
                        x = px;
                        y = py;
                        i += 2;
                        continue;
                    }
                    if let Some((k, v)) = tokens[i].split_once('=') {
                        match k {
                            "parent" => parent = Some(v.to_string()),
                            "len" | "length" => length = parse_f32(v, line_no)?,
                            "rot" | "rotation" => rotation = parse_f32(v, line_no)?,
                            "scale" => {
                                let (sx, sy) = parse_pair(v, line_no)?;
                                scale_x = sx;
                                scale_y = sy;
                            }
                            "inherit" => inherit = InheritMode::from_str_loose(v),
                            "at" => {
                                let (px, py) = parse_pair(v, line_no)?;
                                x = px;
                                y = py;
                            }
                            _ => {}
                        }
                    }
                    i += 1;
                }
                spec.bones.push(DslBone {
                    name,
                    parent,
                    x,
                    y,
                    length,
                    rotation,
                    scale_x,
                    scale_y,
                    inherit,
                });
            }
            "slot" => {
                if tokens.len() < 2 {
                    return Err(line_err(line_no, "expected slot name"));
                }
                let name = tokens[1].to_string();
                let kv = parse_kv(&tokens[2..]);
                let bone = kv
                    .get("bone")
                    .ok_or_else(|| format!("line {line_no}: slot '{name}' missing bone=..."))?
                    .to_string();
                let layer = kv.get("layer").copied().unwrap_or(&name).to_string();
                let bind_bones: Vec<String> = kv
                    .get("bind")
                    .map(|s| s.split(',').filter(|x| !x.is_empty()).map(String::from).collect())
                    .unwrap_or_else(|| vec![bone.clone()]);
                let skinning = match kv.get("skin").copied().unwrap_or("dqs") {
                    "lbs" => SkinningMode::Lbs,
                    _ => SkinningMode::Dqs,
                };
                let blend = kv
                    .get("blend")
                    .map(|b| BlendMode::from_str_loose(b))
                    .unwrap_or(BlendMode::Normal);
                let mesh_spacing = kv
                    .get("spacing")
                    .map(|s| parse_f32(s, line_no))
                    .transpose()?
                    .unwrap_or(16.0);
                let at = if let Some(v) = kv.get("at") {
                    let (ax, ay) = parse_pair(v, line_no)?;
                    Some(Vec2::new(ax, ay))
                } else {
                    None
                };

                spec.slots.push(DslSlot {
                    name,
                    bone,
                    layer,
                    bind_bones,
                    skinning,
                    blend,
                    mesh_spacing,
                    at,
                });
            }
            "ik" => {
                if tokens.len() < 2 {
                    return Err(line_err(line_no, "expected ik name"));
                }
                let name = tokens[1].to_string();
                let kv = parse_kv(&tokens[2..]);
                let bones: Vec<String> = kv
                    .get("bones")
                    .ok_or_else(|| line_err(line_no, "ik missing bones=..."))?
                    .split(',')
                    .map(String::from)
                    .collect();
                let target = kv
                    .get("target")
                    .ok_or_else(|| line_err(line_no, "ik missing target=..."))?
                    .to_string();
                let bend_positive = kv.get("bend").copied().unwrap_or("+") != "-";
                let softness = kv
                    .get("softness")
                    .map(|s| parse_f32(s, line_no))
                    .transpose()?
                    .unwrap_or(0.0);
                let stretch = kv.get("stretch").copied() == Some("true");
                let mix = kv
                    .get("mix")
                    .map(|s| parse_f32(s, line_no))
                    .transpose()?
                    .unwrap_or(1.0);
                spec.iks.push(DslIk {
                    name,
                    bones,
                    target,
                    bend_positive,
                    softness,
                    stretch,
                    mix,
                });
            }
            "fabrik" => {
                if tokens.len() < 2 {
                    return Err(line_err(line_no, "expected fabrik name"));
                }
                let name = tokens[1].to_string();
                let kv = parse_kv(&tokens[2..]);
                let bones: Vec<String> = kv
                    .get("bones")
                    .ok_or_else(|| line_err(line_no, "fabrik missing bones=..."))?
                    .split(',')
                    .map(String::from)
                    .collect();
                let target = kv
                    .get("target")
                    .ok_or_else(|| line_err(line_no, "fabrik missing target=..."))?
                    .to_string();
                let max_angle_deg = kv
                    .get("max_angle")
                    .map(|s| parse_f32(s, line_no))
                    .transpose()?;
                let mix = kv
                    .get("mix")
                    .map(|s| parse_f32(s, line_no))
                    .transpose()?
                    .unwrap_or(1.0);
                spec.fabriks.push(DslFabrik {
                    name,
                    bones,
                    target,
                    max_angle_deg,
                    mix,
                });
            }
            "transform" => {
                if tokens.len() < 2 {
                    return Err(line_err(line_no, "expected transform name"));
                }
                let name = tokens[1].to_string();
                let kv = parse_kv(&tokens[2..]);
                let bones: Vec<String> = kv
                    .get("bones")
                    .ok_or_else(|| line_err(line_no, "transform missing bones=..."))?
                    .split(',')
                    .map(String::from)
                    .collect();
                let target = kv
                    .get("target")
                    .ok_or_else(|| line_err(line_no, "transform missing target=..."))?
                    .to_string();
                let rotate_mix = kv
                    .get("rot_mix")
                    .map(|s| parse_f32(s, line_no))
                    .transpose()?
                    .unwrap_or(1.0);
                let translate_mix = kv
                    .get("trans_mix")
                    .map(|s| parse_f32(s, line_no))
                    .transpose()?
                    .unwrap_or(1.0);
                spec.transforms.push(DslTransform {
                    name,
                    bones,
                    target,
                    rotate_mix,
                    translate_mix,
                });
            }
            "path" => {
                if tokens.len() < 2 {
                    return Err(line_err(line_no, "expected path name"));
                }
                let name = tokens[1].to_string();
                let kv = parse_kv(&tokens[2..]);
                let bone = kv.get("bone").copied().unwrap_or("root").to_string();
                let closed = kv.get("closed").copied() == Some("true");
                let pts_str = kv
                    .get("pts")
                    .ok_or_else(|| line_err(line_no, "path missing pts=x0,y0;x1,y1;..."))?;
                let mut knots = Vec::new();
                for pair in pts_str.split(';').filter(|s| !s.is_empty()) {
                    let (px, py) = parse_pair(pair, line_no)?;
                    knots.push(Vec2::new(px, py));
                }
                if knots.len() < 2 {
                    return Err(line_err(line_no, "path requires >= 2 knots"));
                }
                spec.paths.push(DslPathDef {
                    name,
                    bone,
                    knots,
                    closed,
                });
            }
            "path_constraint" => {
                if tokens.len() < 2 {
                    return Err(line_err(line_no, "expected path_constraint name"));
                }
                let name = tokens[1].to_string();
                let kv = parse_kv(&tokens[2..]);
                let bones: Vec<String> = kv
                    .get("bones")
                    .ok_or_else(|| line_err(line_no, "path_constraint missing bones=..."))?
                    .split(',')
                    .map(String::from)
                    .collect();
                let target = kv
                    .get("target")
                    .ok_or_else(|| line_err(line_no, "path_constraint missing target=..."))?
                    .to_string();
                let position = kv.get("pos").map(|s| parse_f32(s, line_no)).transpose()?.unwrap_or(0.0);
                let spacing = kv.get("spacing").map(|s| parse_f32(s, line_no)).transpose()?.unwrap_or(0.0);
                spec.path_constraints.push(DslPathConstraint {
                    name,
                    bones,
                    target,
                    position,
                    spacing,
                });
            }
            "blendshape" => {
                if tokens.len() < 2 {
                    return Err(line_err(line_no, "expected blendshape <slot>.<name>"));
                }
                let (slot, name) = tokens[1]
                    .split_once('.')
                    .ok_or_else(|| line_err(line_no, "expected '<slot>.<shape_name>'"))?;
                let kv = parse_kv(&tokens[2..]);
                let kind = kv.get("kind").copied().unwrap_or(name).to_string();
                spec.blendshapes.push(DslBlendShape {
                    slot: slot.to_string(),
                    name: name.to_string(),
                    kind,
                });
            }
            "clipping" => {
                if tokens.len() < 2 {
                    return Err(line_err(line_no, "expected clipping mask name"));
                }
                let name = tokens[1].to_string();
                let kv = parse_kv(&tokens[2..]);
                let bone = kv.get("bone").copied().unwrap_or("root").to_string();
                let end_slot = kv
                    .get("end")
                    .ok_or_else(|| line_err(line_no, "clipping missing end=<slot>"))?
                    .to_string();
                let before_slot = kv.get("before").map(|s| (*s).to_string());
                let pts_str = kv
                    .get("pts")
                    .ok_or_else(|| line_err(line_no, "clipping missing pts=x0,y0;x1,y1;..."))?;
                let mut vertices = Vec::new();
                for pair in pts_str.split(';').filter(|s| !s.is_empty()) {
                    let (px, py) = parse_pair(pair, line_no)?;
                    vertices.push(Vec2::new(px, py));
                }
                if vertices.len() < 3 {
                    return Err(line_err(line_no, "clipping requires >= 3 polygon vertices"));
                }
                spec.clippings.push(DslClipping {
                    name,
                    bone,
                    end_slot,
                    before_slot,
                    vertices,
                });
            }
            "capsule" => {
                if tokens.len() < 2 {
                    return Err(line_err(line_no, "expected target physics chain name"));
                }
                let physics_name = tokens[1].to_string();
                let kv = parse_kv(&tokens[2..]);
                let bone = kv.get("bone").copied().unwrap_or("root").to_string();
                let (ax, ay) = parse_pair(
                    kv.get("a")
                        .ok_or_else(|| line_err(line_no, "capsule missing a=x,y"))?,
                    line_no,
                )?;
                let (bx, by) = parse_pair(
                    kv.get("b")
                        .ok_or_else(|| line_err(line_no, "capsule missing b=x,y"))?,
                    line_no,
                )?;
                let radius = kv
                    .get("r")
                    .map(|s| parse_f32(s, line_no))
                    .transpose()?
                    .unwrap_or(16.0);
                spec.capsules.push(DslCapsule {
                    physics_name,
                    bone,
                    local_a: Vec2::new(ax, ay),
                    local_b: Vec2::new(bx, by),
                    radius,
                });
            }
            "physics" => {
                if tokens.len() < 2 {
                    return Err(line_err(line_no, "expected physics chain name"));
                }
                let name = tokens[1].to_string();
                let kv = parse_kv(&tokens[2..]);
                let bones: Vec<String> = kv
                    .get("bones")
                    .ok_or_else(|| line_err(line_no, "physics missing bones=..."))?
                    .split(',')
                    .map(String::from)
                    .collect();
                let solver = match kv.get("solver").copied().unwrap_or("verlet") {
                    "spring" => PhysicsSolver::Spring,
                    _ => PhysicsSolver::Verlet,
                };
                spec.physics.push(DslPhysics {
                    name,
                    bones,
                    solver,
                    inertia: kv.get("inertia").map(|s| parse_f32(s, line_no)).transpose()?.unwrap_or(0.85),
                    stiffness: kv.get("stiffness").map(|s| parse_f32(s, line_no)).transpose()?.unwrap_or(14.0),
                    damping: kv.get("damping").map(|s| parse_f32(s, line_no)).transpose()?.unwrap_or(0.14),
                    gravity: kv.get("gravity").map(|s| parse_f32(s, line_no)).transpose()?.unwrap_or(220.0),
                    wind_x: kv.get("wind").map(|s| parse_f32(s, line_no)).transpose()?.unwrap_or(0.0),
                    wind_gust: kv.get("gust").map(|s| parse_f32(s, line_no)).transpose()?.unwrap_or(0.0),
                    wind_freq: kv.get("freq").map(|s| parse_f32(s, line_no)).transpose()?.unwrap_or(1.6),
                    max_angle_deg: kv.get("max_angle").map(|s| parse_f32(s, line_no)).transpose()?.unwrap_or(65.0),
                });
            }
            "hitbox" => {
                if tokens.len() < 3 {
                    return Err(format!(
                        "line {line_no}: expected `hitbox <slot> pts=[(x,y),...] [bone=<bone>] [bind=b1,b2]`"
                    ));
                }
                let slot = tokens[1].to_string();
                let (pts, remainder) = parse_hitbox_pts(line, line_no)?;
                if pts.len() < 3 {
                    return Err(line_err(line_no, "hitbox requires >= 3 polygon points"));
                }
                let rem_tokens: Vec<&str> = remainder.split_whitespace().collect();
                let kv = parse_kv(&rem_tokens);
                let name = kv.get("name").copied().unwrap_or(&slot).to_string();
                let bone = kv.get("bone").map(|s| (*s).to_string());
                let bind_bones = kv
                    .get("bind")
                    .map(|s| {
                        s.split(',')
                            .map(str::trim)
                            .filter(|x| !x.is_empty())
                            .map(String::from)
                            .collect()
                    })
                    .unwrap_or_default();
                spec.hitboxes.push(DslHitbox {
                    slot,
                    name,
                    bone,
                    bind_bones,
                    vertices: pts,
                });
            }
            "auto_weight" => {
                if tokens.len() < 3 {
                    return Err(line_err(
                        line_no,
                        "expected `auto_weight <slot> bones=b1,b2 [subdivide=4x8] [falloff=2.5] [max_influences=4]`",
                    ));
                }
                let slot = tokens[1].to_string();
                let kv = parse_kv(&tokens[2..]);
                let raw_bones = kv
                    .get("bones")
                    .ok_or_else(|| line_err(line_no, "auto_weight missing bones=..."))?;
                let bones: Vec<String> = raw_bones
                    .trim_matches(|c| c == '[' || c == ']')
                    .split(',')
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(String::from)
                    .collect();
                if bones.is_empty() {
                    return Err(line_err(line_no, "auto_weight requires >= 1 bone"));
                }
                let subdivide = kv
                    .get("subdivide")
                    .map(|s| parse_subdivide_spec(s).map_err(|e| line_err_arg(line_no, &e, s)))
                    .transpose()?;
                let falloff = kv
                    .get("falloff")
                    .map(|s| parse_f32(s, line_no))
                    .transpose()?
                    .unwrap_or(2.5);
                let max_influences = kv
                    .get("max_influences")
                    .and_then(|s| s.parse::<usize>().ok())
                    .unwrap_or(4);
                spec.auto_weights.push(DslAutoWeight {
                    slot,
                    bones,
                    subdivide,
                    falloff,
                    max_influences,
                });
            }
            "point" => {
                if tokens.len() < 3 {
                    return Err(format!(
                        "line {line_no}: expected `point <slot> at=(x,y) [rot=deg] [bone=<bone>]`"
                    ));
                }
                let slot = tokens[1].to_string();
                let kv = parse_kv(&tokens[2..]);
                let name = kv.get("name").copied().unwrap_or(&slot).to_string();
                let bone = kv.get("bone").map(|s| (*s).to_string());
                let (x, y) = if let Some(at_s) = kv.get("at") {
                    let clean = at_s.trim_matches(|c| c == '(' || c == ')');
                    parse_pair(clean, line_no)?
                } else {
                    (0.0, 0.0)
                };
                let rotation = kv
                    .get("rot")
                    .or_else(|| kv.get("rotation"))
                    .map(|s| parse_f32(s, line_no))
                    .transpose()?
                    .unwrap_or(0.0);
                spec.points.push(DslPoint {
                    slot,
                    name,
                    bone,
                    x,
                    y,
                    rotation,
                });
            }
            "anim" => {
                if tokens.len() < 2 {
                    return Err(line_err(line_no, "expected animation name"));
                }
                let name = tokens[1].to_string();
                let kv = parse_kv(&tokens[2..]);
                let duration = kv
                    .get("duration")
                    .map(|s| parse_f32(s, line_no))
                    .transpose()?
                    .unwrap_or(1.0);
                let looped = kv.get("loop").copied().unwrap_or("true") != "false";
                spec.anims.push(DslAnim {
                    name,
                    duration,
                    looped,
                    keys: Vec::new(),
                    draw_orders: Vec::new(),
                    attachments: Vec::new(),
                });
            }
            "attach" => {
                let anim = spec
                    .anims
                    .last_mut()
                    .ok_or_else(|| line_err(line_no, "'attach' outside 'anim' block"))?;
                if tokens.len() < 4 {
                    return Err(format!(
                        "line {line_no}: expected `attach <slot> t=<time> \"<name>\"|null`"
                    ));
                }
                let slot = tokens[1].to_string();
                let time_tok = tokens[2]
                    .strip_prefix("t=")
                    .or_else(|| tokens[2].strip_prefix("time="))
                    .unwrap_or(tokens[2]);
                let time = parse_f32(time_tok, line_no)?;
                let raw_att = tokens[3].trim();
                let attachment = if raw_att.eq_ignore_ascii_case("null")
                    || raw_att.eq_ignore_ascii_case("none")
                {
                    None
                } else {
                    let unq = raw_att.trim_matches(|c| c == '"' || c == '\'');
                    if unq.is_empty() {
                        None
                    } else {
                        Some(unq.to_string())
                    }
                };
                anim.attachments.push(DslAttachKey {
                    slot,
                    time,
                    attachment,
                });
            }
            "draw_order" => {
                let anim = spec
                    .anims
                    .last_mut()
                    .ok_or_else(|| line_err(line_no, "'draw_order' outside 'anim' block"))?;
                if tokens.len() < 3 {
                    return Err(format!(
                        "line {line_no}: expected `draw_order t=<time> [slot_a, slot_b, ...]`"
                    ));
                }
                let time_tok = tokens[1]
                    .strip_prefix("t=")
                    .or_else(|| tokens[1].strip_prefix("time="))
                    .unwrap_or(tokens[1]);
                let time = parse_f32(time_tok, line_no)?;
                let rest = tokens[2..].join(" ");
                let rest_trim = rest.trim();
                let slots = if rest_trim.eq_ignore_ascii_case("reset") || rest_trim == "[]" {
                    Vec::new()
                } else {
                    let inner = rest_trim
                        .strip_prefix('[')
                        .and_then(|s| s.strip_suffix(']'))
                        .unwrap_or(rest_trim);
                    inner
                        .split([',', ' '])
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(String::from)
                        .collect()
                };
                anim.draw_orders.push(DslDrawOrderKey { time, slots });
            }
            "key" => {
                let anim = spec
                    .anims
                    .last_mut()
                    .ok_or_else(|| line_err(line_no, "'key' outside 'anim' block"))?;
                if tokens.len() < 3 {
                    return Err(line_err(line_no, "malformed key track"));
                }
                let target = tokens[1];
                let (obj, prop) = target
                    .split_once('.')
                    .ok_or_else(|| line_err(line_no, "expected '<target>.<prop>'"))?;

                let mut curve = Curve::Linear;
                let mut key_tokens = Vec::new();
                for &tok in &tokens[2..] {
                    if let Some(c) = tok.strip_prefix("curve=") {
                        curve = parse_curve(c, line_no)?;
                    } else if tok.contains('=') {
                        key_tokens.push(tok);
                    }
                }

                let split_curve = |raw: &str| -> Result<(String, Curve), String> {
                    if let Some((val_s, c_s)) = raw.split_once('@') {
                        Ok((val_s.to_string(), parse_curve(c_s, line_no)?))
                    } else {
                        Ok((raw.to_string(), curve))
                    }
                };

                if prop == "rotate" {
                    let mut frames = Vec::new();
                    for tok in key_tokens {
                        let Some((ts, vs)) = tok.split_once('=') else {
                            return Err(line_err_arg(line_no, "expected time=value keyframe, got", tok));
                        };
                        let (vs_clean, kcurve) = split_curve(vs)?;
                        frames.push(ScalarKeyframe::new(
                            parse_f32(ts, line_no)?,
                            parse_f32(&vs_clean, line_no)?,
                            kcurve,
                        ));
                    }
                    anim.keys.push(DslKeyTrack::Rotate {
                        bone: obj.to_string(),
                        frames,
                    });
                } else if prop == "translate" || prop == "scale" || prop == "shear" {
                    let mut frames = Vec::new();
                    for tok in key_tokens {
                        let Some((ts, vs)) = tok.split_once('=') else {
                            return Err(line_err_arg(line_no, "expected time=(x,y) keyframe, got", tok));
                        };
                        let (vs_clean, kcurve) = split_curve(vs)?;
                        let clean = vs_clean.trim_matches(|c| c == '(' || c == ')');
                        let (x, y) = parse_pair(clean, line_no)?;
                        frames.push(Vec2Keyframe::new(parse_f32(ts, line_no)?, x, y, kcurve));
                    }
                    let tr = match prop {
                        "translate" => DslKeyTrack::Translate {
                            bone: obj.to_string(),
                            frames,
                        },
                        "scale" => DslKeyTrack::Scale {
                            bone: obj.to_string(),
                            frames,
                        },
                        _ => DslKeyTrack::Shear {
                            bone: obj.to_string(),
                            frames,
                        },
                    };
                    anim.keys.push(tr);
                } else if let Some(shape) = prop.strip_prefix("blendshape:") {
                    let mut frames = Vec::new();
                    for tok in key_tokens {
                        let Some((ts, vs)) = tok.split_once('=') else {
                            return Err(line_err_arg(line_no, "expected time=weight keyframe, got", tok));
                        };
                        frames.push(ScalarKeyframe::new(
                            parse_f32(ts, line_no)?,
                            parse_f32(vs, line_no)?,
                            curve,
                        ));
                    }
                    anim.keys.push(DslKeyTrack::BlendShape {
                        slot: obj.to_string(),
                        shape: shape.to_string(),
                        frames,
                    });
                } else if prop == "position"
                    || prop == "path_position"
                    || prop == "spacing"
                    || prop == "path_spacing"
                {
                    let mut frames = Vec::new();
                    for tok in key_tokens {
                        let Some((ts, vs)) = tok.split_once('=') else {
                            return Err(format!(
                                "line {line_no}: expected time=value keyframe, got '{tok}'"
                            ));
                        };
                        frames.push(ScalarKeyframe::new(
                            parse_f32(ts, line_no)?,
                            parse_f32(vs, line_no)?,
                            curve,
                        ));
                    }
                    if prop == "position" || prop == "path_position" {
                        anim.keys.push(DslKeyTrack::PathPosition {
                            constraint: obj.to_string(),
                            frames,
                        });
                    } else {
                        anim.keys.push(DslKeyTrack::PathSpacing {
                            constraint: obj.to_string(),
                            frames,
                        });
                    }
                } else if prop == "mix" || prop == "path_mix" {
                    let mut frames = Vec::new();
                    for tok in key_tokens {
                        let Some((ts, vs)) = tok.split_once('=') else {
                            return Err(format!(
                                "line {line_no}: expected time=(rot,x,y) keyframe, got '{tok}'"
                            ));
                        };
                        let clean = vs.trim_matches(|c| c == '(' || c == ')');
                        let parts: Vec<&str> = clean.split(',').map(str::trim).collect();
                        let (mr, mx, my) = match parts.as_slice() {
                            [a] => {
                                let v = parse_f32(a, line_no)?;
                                (v, v, v)
                            }
                            [a, b] => {
                                let r = parse_f32(a, line_no)?;
                                let xy = parse_f32(b, line_no)?;
                                (r, xy, xy)
                            }
                            [a, b, c] => (
                                parse_f32(a, line_no)?,
                                parse_f32(b, line_no)?,
                                parse_f32(c, line_no)?,
                            ),
                            _ => {
                                return Err(format!(
                                    "line {line_no}: expected 1..3 comma-separated floats for path mix, got '{vs}'"
                                ));
                            }
                        };
                        frames.push(crate::animation::PathMixKeyframe::new(
                            parse_f32(ts, line_no)?,
                            mr,
                            mx,
                            my,
                            curve,
                        ));
                    }
                    anim.keys.push(DslKeyTrack::PathMix {
                        constraint: obj.to_string(),
                        frames,
                    });
                } else if let Some(prop_phys) = crate::animation::PhysicsProperty::from_spine_key(prop) {
                    let mut frames = Vec::new();
                    for tok in key_tokens {
                        if let Some((ts, vs)) = tok.split_once('=') {
                            let (t_str, v_val) = if prop_phys == crate::animation::PhysicsProperty::Reset
                                && (ts == "t" || ts == "time")
                            {
                                (vs, 0.0)
                            } else {
                                (ts, parse_f32(vs, line_no)?)
                            };
                            frames.push(ScalarKeyframe::new(
                                parse_f32(t_str, line_no)?,
                                v_val,
                                if prop_phys == crate::animation::PhysicsProperty::Reset {
                                    Curve::Stepped
                                } else {
                                    curve
                                },
                            ));
                        } else if prop_phys == crate::animation::PhysicsProperty::Reset {
                            frames.push(ScalarKeyframe::new(
                                parse_f32(tok, line_no)?,
                                0.0,
                                Curve::Stepped,
                            ));
                        } else {
                            return Err(format!(
                                "line {line_no}: expected time=value keyframe, got '{tok}'"
                            ));
                        }
                    }
                    anim.keys.push(DslKeyTrack::Physics {
                        constraint: obj.to_string(),
                        property: prop_phys,
                        frames,
                    });
                } else {
                    return Err(line_err_arg(line_no, "unknown key property", prop));
                }
            }
            other => {
                return Err(line_err_arg(line_no, "unknown DSL directive", other));
            }
        }
    }

    if let Some(done) = active_grid.take() {
        spec.param_grids.push(done);
    }

    if spec.bones.is_empty() {
        return Err("DSL rig must define at least one bone".into());
    }
    Ok(spec)
}

fn parse_hitbox_pts(line: &str, line_no: usize) -> Result<(Vec<Vec2>, String), String> {
    let idx = line
        .find("pts=")
        .ok_or_else(|| line_err(line_no, "hitbox missing pts=[(x,y),...]"))?;
    let after = &line[idx + 4..];
    let (pts_slice, rest_after) = if let Some(after_lb) = after.strip_prefix('[') {
        let end_rb = after_lb
            .find(']')
            .ok_or_else(|| line_err(line_no, "unclosed '[' in hitbox pts="))?;
        (&after_lb[..end_rb], &after_lb[end_rb + 1..])
    } else {
        let end_ws = after.find(|c: char| c.is_ascii_whitespace()).unwrap_or(after.len());
        (&after[..end_ws], &after[end_ws..])
    };

    let mut pts = Vec::new();
    if pts_slice.contains('(') {
        let mut s = pts_slice;
        while let Some(open) = s.find('(') {
            let after_open = &s[open + 1..];
            let close = after_open
                .find(')')
                .ok_or_else(|| line_err(line_no, "unclosed '(' in hitbox pts="))?;
            let (x, y) = parse_pair(&after_open[..close], line_no)?;
            pts.push(Vec2::new(x, y));
            s = &after_open[close + 1..];
        }
    } else {
        for pair in pts_slice.split(';').filter(|p| !p.trim().is_empty()) {
            let (x, y) = parse_pair(pair.trim(), line_no)?;
            pts.push(Vec2::new(x, y));
        }
    }
    let remainder = format!("{} {}", &line[..idx], rest_after);
    Ok((pts, remainder))
}

fn parse_param_def_token(tok: &str, line_no: usize) -> Result<ParamDef, String> {
    let open = tok
        .find('(')
        .ok_or_else(|| line_err_arg(line_no, "expected ParamName(min..max), got", tok))?;
    let close = tok
        .rfind(')')
        .ok_or_else(|| line_err_arg(line_no, "missing ')' in", tok))?;
    let name = tok[..open].trim();
    let range_str = tok[open + 1..close].trim();
    let (lo_s, hi_s) = range_str
        .split_once("..")
        .ok_or_else(|| line_err_arg(line_no, "expected min..max range in", tok))?;
    let lo = parse_f32(lo_s.trim(), line_no)?;
    let hi = parse_f32(hi_s.trim(), line_no)?;
    let def = if lo <= 0.0 && 0.0 <= hi { 0.0 } else { lo };
    Ok(ParamDef::new(name, lo, hi, def))
}

fn parse_param_grid_header(
    header: &str,
    line_no: usize,
) -> Result<(ParamDef, Option<ParamDef>), String> {
    if let Some((left, right)) = header.split_once(" x ").or_else(|| header.split_once(" X ")) {
        Ok((
            parse_param_def_token(left.trim(), line_no)?,
            Some(parse_param_def_token(right.trim(), line_no)?),
        ))
    } else {
        Ok((parse_param_def_token(header.trim(), line_no)?, None))
    }
}

fn parse_param_grid_entry(
    line: &str,
    is_2d: bool,
    line_no: usize,
) -> Result<(f32, f32, KeyformPose), String> {
    let (coord_part, body) = line
        .split_once(':')
        .ok_or_else(|| line_err(line_no, "param_grid entry missing ':'"))?;
    let clean_coord = coord_part
        .trim()
        .trim_matches(|c| c == '(' || c == ')')
        .trim();
    let (xk, yk) = if is_2d {
        let (xs, ys) = clean_coord
            .split_once(',')
            .ok_or_else(|| line_err_arg(line_no, "expected (x, y) in", clean_coord))?;
        (parse_f32(xs.trim(), line_no)?, parse_f32(ys.trim(), line_no)?)
    } else {
        (parse_f32(clean_coord, line_no)?, 0.0)
    };

    let mut kf = KeyformPose::default();
    for tok in body.split_whitespace() {
        let Some((lhs, rhs)) = tok.split_once('=') else {
            continue;
        };
        let Some((target, prop)) = lhs.split_once('.') else {
            continue;
        };
        let clean_v = rhs.trim_matches(|c| c == '(' || c == ')');
        if prop == "ffd" {
            let (dx, dy) = parse_pair(clean_v, line_no)?;
            kf.ffd_deltas.push(MeshFfdDelta {
                slot_name: target.to_string(),
                attachment_name: target.to_string(),
                offsets: Vec::new(),
                uniform_shift: Some(Vec2::new(dx, dy)),
            });
            continue;
        }
        if prop == "skew" {
            let (dx, dy) = parse_pair(clean_v, line_no)?;
            kf.warp_deltas.push(WarpCageDelta {
                deformer_name: target.to_string(),
                point_deltas: Vec::new(),
                perspective_skew: Some(Vec2::new(dx, dy)),
            });
            continue;
        }
        if prop == "warp" {
            // Format: `<deformer>.warp=(col,row:dx,dy)`
            let (idx_s, off_s) = clean_v
                .split_once(':')
                .ok_or_else(|| line_err_arg(line_no, "warp expects (col,row:dx,dy), got", rhs))?;
            let (cs, rs) = idx_s
                .split_once(',')
                .ok_or_else(|| line_err_arg(line_no, "warp expects col,row in", idx_s))?;
            let col: usize = cs
                .trim()
                .parse()
                .map_err(|_| line_err_arg(line_no, "invalid warp col", cs))?;
            let row: usize = rs
                .trim()
                .parse()
                .map_err(|_| line_err_arg(line_no, "invalid warp row", rs))?;
            let (dx, dy) = parse_pair(off_s.trim(), line_no)?;
            kf.warp_deltas.push(WarpCageDelta {
                deformer_name: target.to_string(),
                point_deltas: vec![(col, row, Vec2::new(dx, dy))],
                perspective_skew: None,
            });
            continue;
        }
        let idx = if let Some(i) = kf.bone_deltas.iter().position(|b| b.bone_name == target) {
            i
        } else {
            let i = kf.bone_deltas.len();
            kf.bone_deltas.push(BoneDelta {
                bone_name: target.to_string(),
                ..Default::default()
            });
            i
        };
        let bd = &mut kf.bone_deltas[idx];
        match prop {
            "pos" | "translate" => {
                let (dx, dy) = parse_pair(clean_v, line_no)?;
                bd.dx += dx;
                bd.dy += dy;
            }
            "rot" | "rotate" => {
                bd.drot += parse_f32(clean_v, line_no)?;
            }
            "scale" => {
                let (dsx, dsy) = parse_pair(clean_v, line_no)?;
                bd.dsx += dsx;
                bd.dsy += dsy;
            }
            _ => {}
        }
    }
    Ok((xk, yk, kf))
}

struct KvMap<'a>(Vec<(&'a str, &'a str)>);

impl<'a> KvMap<'a> {
    fn get(&self, key: &str) -> Option<&&'a str> {
        self.0.iter().rev().find(|(k, _)| *k == key).map(|(_, v)| v)
    }
}

fn parse_kv<'a>(tokens: &[&'a str]) -> KvMap<'a> {
    let mut m = Vec::with_capacity(tokens.len());
    for &t in tokens {
        if let Some((k, v)) = t.split_once('=') {
            m.push((k, v));
        }
    }
    KvMap(m)
}

fn parse_f32(s: &str, line_no: usize) -> Result<f32, String> {
    s.parse::<f32>()
        .map_err(|_| line_err_arg(line_no, "invalid float", s))
}

fn parse_pair(s: &str, line_no: usize) -> Result<(f32, f32), String> {
    let (a, b) = s
        .split_once(',')
        .ok_or_else(|| line_err_arg(line_no, "expected 'x,y' pair, got", s))?;
    Ok((parse_f32(a, line_no)?, parse_f32(b, line_no)?))
}

fn parse_curve(s: &str, line_no: usize) -> Result<Curve, String> {
    match s {
        "linear" => Ok(Curve::Linear),
        "stepped" | "step" => Ok(Curve::Stepped),
        "ease" | "ease_in_out" => Ok(Curve::EASE_IN_OUT),
        "ease_in" => Ok(Curve::EASE_IN),
        "ease_out" => Ok(Curve::EASE_OUT),
        "snappy" => Ok(Curve::SNAPPY),
        other => {
            let parts: Vec<&str> = other.split(',').collect();
            if parts.len() == 4 {
                Ok(Curve::Bezier(
                    parse_f32(parts[0], line_no)?,
                    parse_f32(parts[1], line_no)?,
                    parse_f32(parts[2], line_no)?,
                    parse_f32(parts[3], line_no)?,
                ))
            } else {
                Err(line_err_arg(line_no, "invalid curve", other))
            }
        }
    }
}

/// Compile a parsed `DslRigSpec` together with layered artwork into a fully packed, CDT-meshed,
/// geodesic-weighted `(RigAsset, TextureAtlas)`!
pub fn compile_dsl(
    spec: &DslRigSpec,
    layers: &[LayerImage],
) -> Result<(RigAsset, TextureAtlas), String> {
    let mut skel = SkeletonData::new(&spec.name);
    skel.width = spec.width;
    skel.height = spec.height;
    skel.fps = spec.fps;

    // 1. Build bones in topological order
    for b in &spec.bones {
        let parent = match &b.parent {
            Some(pname) => Some(
                skel.find_bone(pname)
                    .ok_or_else(|| format!("bone '{}' references unknown parent '{}'", b.name, pname))?,
            ),
            None => None,
        };
        skel.add_bone(
            BoneData::new(&b.name, parent)
                .with_pos(b.x, b.y)
                .with_length(b.length)
                .with_rotation(b.rotation)
                .with_scale(b.scale_x, b.scale_y)
                .with_inherit(b.inherit),
        );
    }
    skel.compute_bind_poses();

    // 2. Pack layers into compact anti-bleed TextureAtlas
    let atlas = pack_atlas(format!("{}.png", spec.name), layers, 2, true, false)?;

    // 3. Build slots + auto-CDT meshes + geodesic heat-diffusion bone weights
    for s in &spec.slots {
        let bone_idx = skel
            .find_bone(&s.bone)
            .ok_or_else(|| format!("slot '{}' references unknown bone '{}'", s.name, s.bone))?;
        let mut slot = SlotData::new(&s.name, bone_idx);
        slot.blend = s.blend;
        skel.add_slot(slot);

        let Some(layer) = layers.iter().find(|l| l.name == s.layer) else {
            continue;
        };
        let Some(region) = atlas.get_region(&s.layer) else {
            continue;
        };

        // Trim image identically to atlas region and run Marching Squares + CDT
        let (trimmed, off_x, off_y) = layer.image.trim_transparent(2);
        let mesh_cfg = MeshGenConfig {
            alpha_threshold: 10,
            dilate_px: 2,
            rdp_epsilon: 1.8,
            max_edge_len: s.mesh_spacing.max(6.0),
            interior_spacing: s.mesh_spacing.max(6.0),
        };
        let generated = generate_mesh_from_image(&trimmed, &mesh_cfg);

        // Map trimmed pixel coords into skeleton world coordinates (Y-up centered on canvas or slot `at`)
        let center_world = s.at.unwrap_or_else(|| {
            let cx = layer.offset_x as f32 + off_x as f32 + trimmed.width as f32 * 0.5
                - spec.width * 0.5;
            let cy = spec.height * 0.5
                - (layer.offset_y as f32 + off_y as f32 + trimmed.height as f32 * 0.5);
            Vec2::new(cx, cy)
        });
        let world_verts: Vec<Vec2> = generated
            .vertices
            .iter()
            .map(|&p| {
                Vec2::new(
                    center_world.x + (p.x - trimmed.width as f32 * 0.5),
                    center_world.y + (trimmed.height as f32 * 0.5 - p.y),
                )
            })
            .collect();

        let mut mesh = MeshAttachment {
            name: s.name.clone(),
            region_name: region.name.clone(),
            width: trimmed.width as f32,
            height: trimmed.height as f32,
            vertices: world_verts,
            uvs: generated.uvs,
            triangles: generated.triangles,
            hull_len: generated.hull_len,
            weights: Vec::new(),
            skinning: s.skinning,
            blendshapes: Vec::new(),
            color: Color::WHITE,
        };

        let mut bind_indices = Vec::new();
        for bn in &s.bind_bones {
            if let Some(bi) = skel.find_bone(bn) {
                bind_indices.push(bi);
            }
        }
        if bind_indices.len() <= 1 {
            bind_rigid_to_bone(&skel, &mut mesh, bind_indices.first().copied().unwrap_or(bone_idx));
        } else {
            auto_bind_weights(&skel, &mut mesh, &bind_indices, &AutoBindConfig::default());
        }
        skel.default_skin.insert(&s.name, Attachment::Mesh(mesh));
    }

    // 3b. Attach procedural parametric BlendShapes declared in DSL (`blink`, `mouth_a`, `mouth_o`, `mouth_smile`, `look_x`)
    for bs in &spec.blendshapes {
        if let Some(Attachment::Mesh(mesh)) = skel.default_skin.get_mut(&bs.slot, &bs.slot) {
            let mut center = Vec2::ZERO;
            for &v in &mesh.vertices {
                center += v;
            }
            if !mesh.vertices.is_empty() {
                center = center * (1.0 / mesh.vertices.len() as f32);
            }
            let mut deltas = Vec::with_capacity(mesh.vertices.len());
            for (vi, &v) in mesh.vertices.iter().enumerate() {
                let dx = v.x - center.x;
                let dy = v.y - center.y;
                let d = match bs.kind.as_str() {
                    "blink" | "eyelid_close" => Vec2::new(0.0, -dy * 0.85),
                    "mouth_a" => Vec2::new(dx * 0.12, if dy < 0.0 { dy * 1.1 - 3.0 } else { dy * 0.3 + 1.0 }),
                    "mouth_o" => Vec2::new(-dx * 0.35, if dy < 0.0 { dy * 0.8 - 1.8 } else { dy * 0.5 + 1.0 }),
                    "mouth_smile" => Vec2::new(dx * 0.30, (dx.abs() / 14.0).powi(2) * 4.5 - dy * 0.15),
                    "look_x" => {
                        let w = if vi < mesh.hull_len { 0.0 } else { (1.0 - (v.distance(center) / 17.0).powi(2)).clamp(0.0, 1.0) };
                        Vec2::new(4.0 * w, 0.0)
                    }
                    _ => Vec2::new(0.0, dy * 0.25),
                };
                deltas.push(d);
            }
            mesh.blendshapes.push(crate::skeleton::BlendShape {
                name: bs.name.clone(),
                deltas,
            });
        }
    }

    // 3c. Build PathAttachments declared via `path` directive
    for pdef in &spec.paths {
        let bidx = skel
            .find_bone(&pdef.bone)
            .ok_or_else(|| format!("path '{}' unknown bone '{}'", pdef.name, pdef.bone))?;
        skel.add_slot(SlotData::new(&pdef.name, bidx));
        let k = pdef.knots.len();
        let mut verts = Vec::with_capacity(k * 3);
        let mut lengths = Vec::with_capacity(k);
        for i in 0..k {
            let cur = pdef.knots[i];
            let prev = if i > 0 { pdef.knots[i - 1] } else { cur };
            let next = if i + 1 < k { pdef.knots[i + 1] } else { cur };
            let tan = (next - prev) * 0.2;
            verts.push(cur - tan); // in-handle
            verts.push(cur);       // knot
            verts.push(cur + tan); // out-handle
            if i + 1 < k {
                lengths.push(cur.distance(next));
            }
        }
        skel.default_skin.insert(
            &pdef.name,
            Attachment::Path(crate::skeleton::PathAttachment {
                name: pdef.name.clone(),
                closed: pdef.closed,
                constant_speed: true,
                vertices: verts,
                lengths,
            }),
        );
    }

    // 4. Build constraints
    let mut constraints = ConstraintRig::default();
    for (idx, ik) in spec.iks.iter().enumerate() {
        let mut b_idxs = Vec::new();
        for bn in &ik.bones {
            b_idxs.push(
                skel.find_bone(bn)
                    .ok_or_else(|| format!("ik '{}' unknown bone '{}'", ik.name, bn))?,
            );
        }
        let target = skel
            .find_bone(&ik.target)
            .ok_or_else(|| format!("ik '{}' unknown target '{}'", ik.name, ik.target))?;
        constraints.ik.push(IkConstraintData {
            name: ik.name.clone(),
            order: idx as i32,
            bones: b_idxs,
            target_bone: target,
            mix: ik.mix,
            softness: ik.softness,
            bend_positive: ik.bend_positive,
            compress: false,
            stretch: ik.stretch,
        });
    }
    for (idx, fk) in spec.fabriks.iter().enumerate() {
        let mut b_idxs = Vec::new();
        for bn in &fk.bones {
            b_idxs.push(
                skel.find_bone(bn)
                    .ok_or_else(|| format!("fabrik '{}' unknown bone '{}'", fk.name, bn))?,
            );
        }
        let target = skel
            .find_bone(&fk.target)
            .ok_or_else(|| format!("fabrik '{}' unknown target '{}'", fk.name, fk.target))?;
        let mut f = FabrikConstraintData::new(&fk.name, b_idxs, target);
        f.order = 50 + idx as i32;
        f.mix = fk.mix;
        f.max_joint_angle_deg = fk.max_angle_deg;
        constraints.fabrik.push(f);
    }
    for (idx, tc) in spec.transforms.iter().enumerate() {
        let mut b_idxs = Vec::new();
        for bn in &tc.bones {
            b_idxs.push(
                skel.find_bone(bn)
                    .ok_or_else(|| format!("transform '{}' unknown bone '{}'", tc.name, bn))?,
            );
        }
        let target = skel
            .find_bone(&tc.target)
            .ok_or_else(|| format!("transform '{}' unknown target '{}'", tc.name, tc.target))?;
        let mut t = TransformConstraintData::new(&tc.name, b_idxs, target);
        t.order = 80 + idx as i32;
        t.rotate_mix = tc.rotate_mix;
        t.translate_mix_x = tc.translate_mix;
        t.translate_mix_y = tc.translate_mix;
        constraints.transform.push(t);
    }
    for (idx, pc) in spec.path_constraints.iter().enumerate() {
        let mut b_idxs = Vec::new();
        for bn in &pc.bones {
            b_idxs.push(
                skel.find_bone(bn)
                    .ok_or_else(|| format!("path_constraint '{}' unknown bone '{}'", pc.name, bn))?,
            );
        }
        let mut c = crate::constraints::PathConstraintData::new(&pc.name, b_idxs, &pc.target);
        c.order = 90 + idx as i32;
        c.position = pc.position;
        c.spacing = pc.spacing;
        constraints.path.push(c);
    }

    // 4b. Attach declarative Clipping stencil masks (DSL v3)
    for dc in &spec.clippings {
        let bone_idx = skel
            .find_bone(&dc.bone)
            .ok_or_else(|| format!("clipping '{}' unknown bone '{}'", dc.name, dc.bone))?;
        let slot = SlotData::new(&dc.name, bone_idx);
        if let Some(before) = &dc.before_slot
            && let Some(pos) = skel.find_slot(before)
        {
            skel.slots.insert(pos, slot);
        } else {
            skel.add_slot(slot);
        }
        let mut clip = ClippingAttachment {
            name: dc.name.clone(),
            end_slot: dc.end_slot.clone(),
            vertices: dc.vertices.clone(),
            weights: Vec::new(),
            blendshapes: Vec::new(),
        };
        bind_clipping_to_bone(&skel, &mut clip, bone_idx);
        skel.default_skin
            .insert(&dc.name, Attachment::Clipping(clip));
    }

    // 4d. Compile Spine 4.2 animated polygon hitboxes (`hitbox <slot> pts=[...]`)
    for hb in &spec.hitboxes {
        let bone_idx = if let Some(bname) = &hb.bone {
            skel.find_bone(bname)
                .ok_or_else(|| format!("hitbox '{}' references unknown bone '{bname}'", hb.slot))?
        } else if let Some(si) = skel.find_slot(&hb.slot) {
            skel.slots[si].bone_index
        } else {
            0
        };
        if let Some(si) = skel.find_slot(&hb.slot) {
            if skel.slots[si].attachment.is_none() {
                skel.slots[si].attachment = Some(hb.name.clone());
            }
        } else {
            let mut slot = SlotData::new(&hb.slot, bone_idx);
            slot.attachment = Some(hb.name.clone());
            skel.add_slot(slot);
        }

        let mut bind_indices = Vec::new();
        for bn in &hb.bind_bones {
            if let Some(bi) = skel.find_bone(bn) {
                bind_indices.push(bi);
            }
        }
        let weights = if bind_indices.len() >= 2 {
            let mut all_w = Vec::with_capacity(hb.vertices.len());
            for &v in &hb.vertices {
                let mut inv_ds = Vec::with_capacity(bind_indices.len());
                let mut sum = 0.0f32;
                for &bi in &bind_indices {
                    let bpos = Vec2::new(skel.bind_world[bi].tx, skel.bind_world[bi].ty);
                    let d = v.distance(bpos).max(1.0);
                    let w = 1.0 / (d * d);
                    inv_ds.push((bi, w));
                    sum += w;
                }
                let infs = inv_ds
                    .into_iter()
                    .map(|(bi, w)| BoneWeight {
                        bone_index: bi,
                        bind_local: skel.inv_bind_world[bi].transform_point(v),
                        weight: w / sum.max(1e-6),
                    })
                    .collect();
                all_w.push(infs);
            }
            all_w
        } else {
            Vec::new()
        };
        skel.default_skin.insert(
            &hb.slot,
            Attachment::BoundingBox(BoundingBoxAttachment {
                name: hb.name.clone(),
                vertices: hb.vertices.clone(),
                weights,
            }),
        );
    }

    // 4e. Compile Spine 4.2 VFX / weapon socket points (`point <slot> at=(x,y) [rot=deg] [bone=<bone>]`)
    for dp in &spec.points {
        let bone_idx = if let Some(bname) = &dp.bone {
            skel.find_bone(bname)
                .ok_or_else(|| format!("point '{}' references unknown bone '{bname}'", dp.slot))?
        } else if let Some(si) = skel.find_slot(&dp.slot) {
            skel.slots[si].bone_index
        } else {
            0
        };
        if let Some(si) = skel.find_slot(&dp.slot) {
            if skel.slots[si].attachment.is_none() {
                skel.slots[si].attachment = Some(dp.name.clone());
            }
        } else {
            let mut slot = SlotData::new(&dp.slot, bone_idx);
            slot.attachment = Some(dp.name.clone());
            skel.add_slot(slot);
        }
        skel.default_skin.insert(
            &dp.slot,
            Attachment::Point(PointAttachment::new(&dp.name, dp.x, dp.y, dp.rotation)),
        );
    }

    // 5. Secondary physics chains
    let mut physics_chains = Vec::new();
    for (idx, pc) in spec.physics.iter().enumerate() {
        let mut b_idxs = Vec::new();
        for bn in &pc.bones {
            b_idxs.push(
                skel.find_bone(bn)
                    .ok_or_else(|| format!("physics '{}' unknown bone '{}'", pc.name, bn))?,
            );
        }
        physics_chains.push(PhysicsChainData {
            name: pc.name.clone(),
            order: 100 + idx as i32,
            bones: b_idxs,
            solver: pc.solver,
            inertia: pc.inertia,
            stiffness: pc.stiffness,
            damping: pc.damping,
            gravity: pc.gravity,
            wind_x: pc.wind_x,
            wind_gust: pc.wind_gust,
            wind_freq: pc.wind_freq,
            max_angle_deg: pc.max_angle_deg,
            mix: 1.0,
            mass: 1.0,
            colliders: Vec::new(),
        });
    }

    // 5b. Attach body collision capsules (DSL v3)
    for cap in &spec.capsules {
        let bone_idx = skel
            .find_bone(&cap.bone)
            .ok_or_else(|| format!("capsule unknown bone '{}'", cap.bone))?;
        let chain = physics_chains
            .iter_mut()
            .find(|c| c.name == cap.physics_name)
            .ok_or_else(|| {
                format!(
                    "capsule references unknown physics chain '{}'",
                    cap.physics_name
                )
            })?;
        chain.colliders.push(CollisionCapsule::new(
            bone_idx,
            cap.local_a,
            cap.local_b,
            cap.radius,
        ));
    }

    // 5a. Compile Live2D Cubism-class `warp_deformer` lattice cages
    for dw in &spec.warp_deformers {
        let wd = WarpDeformer::new(
            &dw.name,
            dw.cols,
            dw.rows,
            dw.min,
            dw.max,
            dw.targets.clone(),
        )
        .with_interpolation(dw.interpolation);
        skel.add_warp_deformer(wd);
    }

    // 5b. Compile Live2D-class 2.5D parameter grids (`param_grid ... { ... }`)
    for dg in &spec.param_grids {
        if dg.entries.is_empty() {
            continue;
        }
        let mut x_keys: Vec<f32> = dg.entries.iter().map(|(x, _, _)| *x).collect();
        crate::math::compact_sort_f32(&mut x_keys);
        x_keys.dedup_by(|a, b| (*a - *b).abs() < 1e-4);

        let mut y_keys: Vec<f32> = if dg.param_y.is_some() {
            dg.entries.iter().map(|(_, y, _)| *y).collect()
        } else {
            vec![0.0]
        };
        crate::math::compact_sort_f32(&mut y_keys);
        y_keys.dedup_by(|a, b| (*a - *b).abs() < 1e-4);

        let nx = x_keys.len();
        let ny = y_keys.len();
        let mut cells = vec![KeyformPose::default(); nx * ny];
        for (xk, yk, kf) in &dg.entries {
            if let (Some(xi), Some(yi)) = (
                x_keys.iter().position(|&v| (v - *xk).abs() < 1e-4),
                y_keys.iter().position(|&v| (v - *yk).abs() < 1e-4),
            ) {
                cells[yi * nx + xi] = kf.clone();
            }
        }
        let grid = if let Some(py) = &dg.param_y {
            ParamGrid2D::new_2d(dg.param_x.clone(), py.clone(), x_keys, y_keys, cells)
        } else {
            ParamGrid2D::new_1d(dg.param_x.clone(), x_keys, cells)
        };
        skel.param_rig.add_grid(grid);
    }

    // 6. Animations
    let mut animations = Vec::new();
    for da in &spec.anims {
        let mut clip = AnimationClip::new(&da.name, da.duration, da.looped);
        for track in &da.keys {
            match track {
                DslKeyTrack::Rotate { bone, frames } => {
                    if let Some(bi) = skel.find_bone(bone) {
                        clip.add_rotate(bi, frames.clone());
                    }
                }
                DslKeyTrack::Translate { bone, frames } => {
                    if let Some(bi) = skel.find_bone(bone) {
                        clip.add_translate(bi, frames.clone());
                    }
                }
                DslKeyTrack::Scale { bone, frames } => {
                    if let Some(bi) = skel.find_bone(bone) {
                        clip.add_scale(bi, frames.clone());
                    }
                }
                DslKeyTrack::Shear { bone, frames } => {
                    if let Some(bi) = skel.find_bone(bone) {
                        clip.add_shear(bi, frames.clone());
                    }
                }
                DslKeyTrack::BlendShape {
                    slot,
                    shape,
                    frames,
                } => {
                    clip.add_blendshape(slot, slot, shape, frames.clone());
                }
                DslKeyTrack::PathPosition { constraint, frames } => {
                    if let Some(pi) = constraints.path.iter().position(|c| c.name == *constraint) {
                        clip.add_path_position(pi, frames.clone());
                    } else {
                        return Err(format!(
                            "anim '{}' references unknown path constraint '{}'",
                            da.name, constraint
                        ));
                    }
                }
                DslKeyTrack::PathSpacing { constraint, frames } => {
                    if let Some(pi) = constraints.path.iter().position(|c| c.name == *constraint) {
                        clip.add_path_spacing(pi, frames.clone());
                    } else {
                        return Err(format!(
                            "anim '{}' references unknown path constraint '{}'",
                            da.name, constraint
                        ));
                    }
                }
                DslKeyTrack::PathMix { constraint, frames } => {
                    if let Some(pi) = constraints.path.iter().position(|c| c.name == *constraint) {
                        clip.add_path_mix(pi, frames.clone());
                    } else if let Some(pi) = ensure_physics_constraint(
                        constraint,
                        &mut constraints.physics,
                        &physics_chains,
                    ) {
                        let s_frames: Vec<ScalarKeyframe> = frames
                            .iter()
                            .map(|k| ScalarKeyframe::new(k.time, k.mix_rotate, k.curve))
                            .collect();
                        clip.add_physics(pi, crate::animation::PhysicsProperty::Mix, s_frames);
                    } else {
                        return Err(format!(
                            "anim '{}' references unknown path/physics constraint '{}'",
                            da.name, constraint
                        ));
                    }
                }
                DslKeyTrack::Physics {
                    constraint,
                    property,
                    frames,
                } => {
                    let Some(pi) = ensure_physics_constraint(
                        constraint,
                        &mut constraints.physics,
                        &physics_chains,
                    ) else {
                        return Err(format!(
                            "anim '{}' references unknown physics constraint '{}'",
                            da.name, constraint
                        ));
                    };
                    clip.add_physics(pi, *property, frames.clone());
                }
            }
        }
        for dk in &da.draw_orders {
            if dk.slots.is_empty() {
                clip.add_draw_order(DrawOrderKeyframe::reset(dk.time));
            } else {
                let mut order = Vec::with_capacity(skel.slots.len());
                let mut seen = vec![false; skel.slots.len()];
                for sname in &dk.slots {
                    let si = skel.find_slot(sname).ok_or_else(|| {
                        format!(
                            "anim '{}' draw_order references unknown slot '{}'",
                            da.name, sname
                        )
                    })?;
                    if !seen[si] {
                        seen[si] = true;
                        order.push(si);
                    }
                }
                for (si, &was_seen) in seen.iter().enumerate() {
                    if !was_seen {
                        order.push(si);
                    }
                }
                clip.add_draw_order(DrawOrderKeyframe::new(dk.time, order));
            }
        }
        // Compile `attach <slot> t=<time> "<name>"|null` keyframes, auto-meshing alternate layers!
        let mut att_groups: Vec<(usize, Vec<AttachmentKeyframe>)> = Vec::new();
        for ak in &da.attachments {
            let si = skel.find_slot(&ak.slot).ok_or_else(|| {
                format!(
                    "anim '{}' attach references unknown slot '{}'",
                    da.name, ak.slot
                )
            })?;
            if let Some(aname) = &ak.attachment
                && skel.default_skin.get(&ak.slot, aname).is_none()
                && let Some(alt_layer) = layers.iter().find(|l| l.name == *aname)
                && let Some(region) = atlas.get_region(aname)
            {
                let slot_spec = spec.slots.iter().find(|s| s.name == ak.slot);
                let bone_idx = skel.slots[si].bone_index;
                let spacing = slot_spec.map_or(14.0, |s| s.mesh_spacing).max(6.0);
                let skinning = slot_spec.map_or(SkinningMode::Dqs, |s| s.skinning);
                let (trimmed, off_x, off_y) = alt_layer.image.trim_transparent(2);
                let generated = generate_mesh_from_image(
                    &trimmed,
                    &MeshGenConfig {
                        alpha_threshold: 10,
                        dilate_px: 2,
                        rdp_epsilon: 1.8,
                        max_edge_len: spacing,
                        interior_spacing: spacing,
                    },
                );
                let center_world = slot_spec.and_then(|s| s.at).unwrap_or_else(|| {
                    let cx = alt_layer.offset_x as f32 + off_x as f32 + trimmed.width as f32 * 0.5
                        - spec.width * 0.5;
                    let cy = spec.height * 0.5
                        - (alt_layer.offset_y as f32 + off_y as f32 + trimmed.height as f32 * 0.5);
                    Vec2::new(cx, cy)
                });
                let world_verts: Vec<Vec2> = generated
                    .vertices
                    .iter()
                    .map(|&p| {
                        Vec2::new(
                            center_world.x + (p.x - trimmed.width as f32 * 0.5),
                            center_world.y + (trimmed.height as f32 * 0.5 - p.y),
                        )
                    })
                    .collect();
                let mut mesh = MeshAttachment {
                    name: aname.clone(),
                    region_name: region.name.clone(),
                    width: trimmed.width as f32,
                    height: trimmed.height as f32,
                    vertices: world_verts,
                    uvs: generated.uvs,
                    triangles: generated.triangles,
                    hull_len: generated.hull_len,
                    weights: Vec::new(),
                    skinning,
                    blendshapes: Vec::new(),
                    color: Color::WHITE,
                };
                let mut bind_indices = Vec::new();
                if let Some(ss) = slot_spec {
                    for bn in &ss.bind_bones {
                        if let Some(bi) = skel.find_bone(bn) {
                            bind_indices.push(bi);
                        }
                    }
                }
                if bind_indices.len() <= 1 {
                    bind_rigid_to_bone(
                        &skel,
                        &mut mesh,
                        bind_indices.first().copied().unwrap_or(bone_idx),
                    );
                } else {
                    auto_bind_weights(&skel, &mut mesh, &bind_indices, &AutoBindConfig::default());
                }
                skel.default_skin.insert(&ak.slot, Attachment::Mesh(mesh));
            }
            let kf = AttachmentKeyframe::new(ak.time, ak.attachment.clone());
            if let Some((_, list)) = att_groups.iter_mut().find(|(s, _)| *s == si) {
                list.push(kf);
            } else {
                att_groups.push((si, vec![kf]));
            }
        }
        crate::math::compact_sort_by(&mut att_groups, |a, b| a.0.cmp(&b.0));
        for (si, frames) in att_groups {
            clip.add_slot_attachment(si, frames);
        }
        animations.push(clip);
    }

    let mut rig = RigAsset {
        skeleton: skel,
        constraints,
        physics_chains,
        animations,
    };
    for aw in &spec.auto_weights {
        let bone_refs: Vec<&str> = aw.bones.iter().map(String::as_str).collect();
        auto_weight_rig_slot(
            &mut rig,
            &aw.slot,
            &bone_refs,
            &CapsuleWeightConfig {
                falloff: aw.falloff,
                epsilon: 1.0,
                max_influences: aw.max_influences,
                subdivide: aw.subdivide,
            },
        )?;
    }

    Ok((rig, atlas))
}

fn ensure_physics_constraint(
    name: &str,
    phys_constraints: &mut Vec<crate::physics::PhysicsConstraintData>,
    chains: &[PhysicsChainData],
) -> Option<usize> {
    if let Some(idx) = phys_constraints.iter().position(|c| c.name == name) {
        return Some(idx);
    }
    let ch = chains.iter().find(|c| c.name == name)?;
    let bidx = ch.bones.first().copied().unwrap_or(0);
    let mut pc = crate::physics::PhysicsConstraintData::new(&ch.name, bidx);
    pc.order = ch.order;
    pc.inertia = ch.inertia;
    pc.strength = ch.stiffness;
    pc.damping = ch.damping;
    pc.mass_inverse = 1.0 / ch.mass.max(1e-4);
    pc.wind = ch.wind_x / 100.0;
    pc.gravity = ch.gravity / 220.0;
    pc.mix = ch.mix;
    let idx = phys_constraints.len();
    phys_constraints.push(pc);
    Some(idx)
}

/// Load artwork layers referenced by a `.tendo` DSL file's `source=` (PNG folder or `.psd` file).
pub fn load_layers_from_source(source: &Path) -> Result<Vec<LayerImage>, String> {
    if source.is_dir() {
        load_png_folder(source)
    } else if source
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("psd"))
    {
        #[cfg(feature = "psd")]
        {
            Ok(load_psd(source)?.layers)
        }
        #[cfg(not(feature = "psd"))]
        {
            Err("PSD loading requires the `psd` feature (rebuild without `--features lite`)".into())
        }
    } else if source
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("svg"))
    {
        Ok(crate::svg_io::import_svg_file(source, &crate::svg_io::SvgImportConfig::default())?.layers)
    } else {
        Err(format!(
            "unsupported source '{}': expected PNG folder, .psd, or .svg file",
            source.display()
        ))
    }
}

/// Format a float cleanly without noisy trailing zeros for readable `.tendo` DSL export.
fn dsl_num(v: f32) -> String {
    let clean = if v.abs() < 1e-5 { 0.0 } else { v };
    let s = format!("{clean:.4}");
    let trimmed = s.trim_end_matches('0').trim_end_matches('.');
    if trimmed.is_empty() || trimmed == "-0" {
        "0".to_string()
    } else {
        trimmed.to_string()
    }
}

fn dsl_ident(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for c in raw.chars() {
        if c.is_ascii_whitespace() || c == '#' || c == '=' {
            out.push('_');
        } else {
            out.push(c);
        }
    }
    if out.is_empty() {
        "unnamed".to_string()
    } else {
        out
    }
}

fn dsl_curve_token(c: Curve) -> Option<String> {
    match c {
        Curve::Linear => None,
        Curve::Stepped => Some("stepped".to_string()),
        Curve::Bezier(a, b, c2, d) => {
            if (a - 0.42).abs() < 1e-3 && b.abs() < 1e-3 && (c2 - 0.58).abs() < 1e-3 && (d - 1.0).abs() < 1e-3 {
                Some("ease_in_out".to_string())
            } else {
                Some(format!("{},{},{},{}", dsl_num(a), dsl_num(b), dsl_num(c2), dsl_num(d)))
            }
        }
    }
}

fn write_scalar_key_line(out: &mut String, target: &str, frames: &[ScalarKeyframe]) {
    use std::fmt::Write as _;
    if frames.is_empty() {
        return;
    }
    let first_c = frames[0].curve;
    let uniform = frames.iter().all(|f| f.curve == first_c);
    let _ = write!(out, "  key {target}");
    for f in frames {
        let _ = write!(out, " {}={}", dsl_num(f.time), dsl_num(f.value));
        if !uniform
            && let Some(ct) = dsl_curve_token(f.curve)
        {
            let _ = write!(out, "@{ct}");
        }
    }
    if uniform && let Some(ct) = dsl_curve_token(first_c) {
        let _ = write!(out, " curve={ct}");
    }
    out.push('\n');
}

fn write_vec2_key_line(out: &mut String, target: &str, frames: &[Vec2Keyframe]) {
    use std::fmt::Write as _;
    if frames.is_empty() {
        return;
    }
    let first_c = frames[0].curve;
    let uniform = frames.iter().all(|f| f.curve == first_c);
    let _ = write!(out, "  key {target}");
    for f in frames {
        let _ = write!(out, " {}=({},{})", dsl_num(f.time), dsl_num(f.x), dsl_num(f.y));
        if !uniform
            && let Some(ct) = dsl_curve_token(f.curve)
        {
            let _ = write!(out, "@{ct}");
        }
    }
    if uniform && let Some(ct) = dsl_curve_token(first_c) {
        let _ = write!(out, " curve={ct}");
    }
    out.push('\n');
}

/// Decompile any [`RigAsset`] (imported from Spine 4.2 JSON / `.skel`, DragonBones 5.5, or `.tendo`)
/// into a clean, human-readable `.tendo` DSL script that re-parses and compiles cleanly back into
/// an equivalent skeleton hierarchy, slots, constraints, and animations.
pub fn export_tendo_dsl(rig: &RigAsset) -> String {
    use std::fmt::Write as _;
    let skel = &rig.skeleton;
    let mut out = String::with_capacity(2048);

    let _ = writeln!(
        out,
        "rig {} size={}x{} fps={}",
        dsl_ident(&skel.name),
        dsl_num(skel.width.max(64.0)),
        dsl_num(skel.height.max(64.0)),
        dsl_num(skel.fps.max(1.0)),
    );

    if !skel.skins.is_empty() {
        let skin_names: Vec<String> = skel.skins.iter().map(|s| dsl_ident(&s.name)).collect();
        let _ = writeln!(out, "# skins: {}", skin_names.join(", "));
    }

    // 1. Bones
    for b in &skel.bones {
        let _ = write!(out, "bone {}", dsl_ident(&b.name));
        if let Some(pi) = b.parent
            && let Some(pb) = skel.bones.get(pi)
        {
            let _ = write!(out, " parent={}", dsl_ident(&pb.name));
        }
        let _ = write!(out, " at {},{}", dsl_num(b.x), dsl_num(b.y));
        if b.length.abs() > 1e-4 {
            let _ = write!(out, " len={}", dsl_num(b.length));
        }
        if b.rotation.abs() > 1e-4 {
            let _ = write!(out, " rot={}", dsl_num(b.rotation));
        }
        if (b.scale_x - 1.0).abs() > 1e-4 || (b.scale_y - 1.0).abs() > 1e-4 {
            let _ = write!(out, " scale={},{}", dsl_num(b.scale_x), dsl_num(b.scale_y));
        }
        if b.inherit != InheritMode::Normal {
            let _ = write!(out, " inherit={}", b.inherit.as_spine_str());
        }
        out.push('\n');
    }

    // 2. Slots & special attachments
    for slot in &skel.slots {
        let bname = skel
            .bones
            .get(slot.bone_index)
            .map(|b| dsl_ident(&b.name))
            .unwrap_or_else(|| "root".to_string());
        let sname = dsl_ident(&slot.name);
        let active_att = slot
            .attachment
            .as_deref()
            .and_then(|an| skel.default_skin.get(&slot.name, an));

        match active_att {
            Some(Attachment::BoundingBox(bb)) if bb.vertices.len() >= 3 => {
                let pts: Vec<String> = bb
                    .vertices
                    .iter()
                    .map(|p| format!("({},{})", dsl_num(p.x), dsl_num(p.y)))
                    .collect();
                let _ = writeln!(
                    out,
                    "hitbox {sname} pts=[{}] bone={bname} name={}",
                    pts.join(","),
                    dsl_ident(&bb.name)
                );
            }
            Some(Attachment::Point(pt)) => {
                let _ = writeln!(
                    out,
                    "point {sname} at=({},{}) rot={} bone={bname} name={}",
                    dsl_num(pt.x),
                    dsl_num(pt.y),
                    dsl_num(pt.rotation),
                    dsl_ident(&pt.name)
                );
            }
            Some(Attachment::Path(pa)) if pa.vertices.len() >= 6 => {
                let mut knots = Vec::new();
                let mut i = 1;
                while i < pa.vertices.len() {
                    let p = pa.vertices[i];
                    knots.push(format!("{},{}", dsl_num(p.x), dsl_num(p.y)));
                    i += 3;
                }
                if knots.len() >= 2 {
                    let _ = write!(out, "path {sname} bone={bname} pts={}", knots.join(";"));
                    if pa.closed {
                        out.push_str(" closed=true");
                    }
                    out.push('\n');
                }
            }
            _ => {
                let _ = write!(out, "slot {sname} bone={bname}");
                match active_att {
                    Some(Attachment::Region(r)) => {
                        let rn = if r.region_name.is_empty() { &r.name } else { &r.region_name };
                        if dsl_ident(rn) != sname {
                            let _ = write!(out, " layer={}", dsl_ident(rn));
                        }
                    }
                    Some(Attachment::Mesh(m)) => {
                        let rn = if m.region_name.is_empty() { &m.name } else { &m.region_name };
                        if dsl_ident(rn) != sname {
                            let _ = write!(out, " layer={}", dsl_ident(rn));
                        }
                        if m.skinning == SkinningMode::Lbs {
                            out.push_str(" skin=lbs");
                        }
                    }
                    _ => {}
                }
                if slot.blend != BlendMode::Normal {
                    let _ = write!(out, " blend={}", slot.blend.as_spine_str());
                }
                out.push('\n');
            }
        }
    }

    // 3. Constraints
    let bone_list = |idxs: &[usize]| -> String {
        idxs.iter()
            .filter_map(|&bi| skel.bones.get(bi).map(|b| dsl_ident(&b.name)))
            .collect::<Vec<_>>()
            .join(",")
    };
    for ik in &rig.constraints.ik {
        let bl = bone_list(&ik.bones);
        if let Some(tb) = skel.bones.get(ik.target_bone)
            && !bl.is_empty()
        {
            let _ = write!(
                out,
                "ik {} bones={bl} target={} bend={} mix={}",
                dsl_ident(&ik.name),
                dsl_ident(&tb.name),
                if ik.bend_positive { "+" } else { "-" },
                dsl_num(ik.mix)
            );
            if ik.softness > 1e-4 {
                let _ = write!(out, " softness={}", dsl_num(ik.softness));
            }
            if ik.stretch {
                out.push_str(" stretch=true");
            }
            out.push('\n');
        }
    }
    for fb in &rig.constraints.fabrik {
        let bl = bone_list(&fb.bones);
        if let Some(tb) = skel.bones.get(fb.target_bone)
            && !bl.is_empty()
        {
            let _ = write!(
                out,
                "fabrik {} bones={bl} target={} mix={}",
                dsl_ident(&fb.name),
                dsl_ident(&tb.name),
                dsl_num(fb.mix)
            );
            if let Some(ma) = fb.max_joint_angle_deg {
                let _ = write!(out, " max_angle={}", dsl_num(ma));
            }
            out.push('\n');
        }
    }
    for tc in &rig.constraints.transform {
        let bl = bone_list(&tc.bones);
        if let Some(tb) = skel.bones.get(tc.target_bone)
            && !bl.is_empty()
        {
            let _ = writeln!(
                out,
                "transform {} bones={bl} target={} rot_mix={} trans_mix={}",
                dsl_ident(&tc.name),
                dsl_ident(&tb.name),
                dsl_num(tc.rotate_mix),
                dsl_num(tc.translate_mix_x)
            );
        }
    }
    for pc in &rig.constraints.path {
        let bl = bone_list(&pc.bones);
        if !bl.is_empty() && !pc.target_slot.is_empty() {
            let _ = writeln!(
                out,
                "path_constraint {} bones={bl} target={} pos={} spacing={}",
                dsl_ident(&pc.name),
                dsl_ident(&pc.target_slot),
                dsl_num(pc.position),
                dsl_num(pc.spacing)
            );
        }
    }
    for ch in &rig.physics_chains {
        let bl = bone_list(&ch.bones);
        if !bl.is_empty() {
            let solver = match ch.solver {
                PhysicsSolver::Spring => "spring",
                PhysicsSolver::Verlet => "verlet",
            };
            let _ = writeln!(
                out,
                "physics {} bones={bl} solver={solver} inertia={} stiffness={} damping={} gravity={} wind={} gust={} freq={} max_angle={}",
                dsl_ident(&ch.name),
                dsl_num(ch.inertia),
                dsl_num(ch.stiffness),
                dsl_num(ch.damping),
                dsl_num(ch.gravity),
                dsl_num(ch.wind_x),
                dsl_num(ch.wind_gust),
                dsl_num(ch.wind_freq),
                dsl_num(ch.max_angle_deg)
            );
            for cap in &ch.colliders {
                if let Some(cb) = skel.bones.get(cap.bone_index) {
                    let _ = writeln!(
                        out,
                        "capsule {} bone={} a={},{} b={},{} r={}",
                        dsl_ident(&ch.name),
                        dsl_ident(&cb.name),
                        dsl_num(cap.local_a.x),
                        dsl_num(cap.local_a.y),
                        dsl_num(cap.local_b.x),
                        dsl_num(cap.local_b.y),
                        dsl_num(cap.radius)
                    );
                }
            }
        }
    }
    for ph in &rig.constraints.physics {
        if let Some(b) = skel.bones.get(ph.bone_index)
            && !rig.physics_chains.iter().any(|c| c.name == ph.name)
        {
            let _ = writeln!(
                out,
                "physics {} bones={} solver=spring inertia={} stiffness={} damping={} gravity={} wind={}",
                dsl_ident(&ph.name),
                dsl_ident(&b.name),
                dsl_num(ph.inertia),
                dsl_num(ph.strength),
                dsl_num(ph.damping),
                dsl_num(ph.gravity),
                dsl_num(ph.wind)
            );
        }
    }
    for wd in &skel.warp_deformers {
        let targets: Vec<String> = wd.targets.iter().map(|s| dsl_ident(s)).collect();
        let _ = writeln!(
            out,
            "warp_deformer {} grid={}x{} bounds=({},{},{},{}) targets=[{}]",
            dsl_ident(&wd.name),
            wd.cols,
            wd.rows,
            dsl_num(wd.min.x),
            dsl_num(wd.min.y),
            dsl_num(wd.max.x),
            dsl_num(wd.max.y),
            targets.join(",")
        );
    }

    // 4. Animations
    for clip in &rig.animations {
        let _ = writeln!(
            out,
            "\nanim {} duration={} loop={}",
            dsl_ident(&clip.name),
            dsl_num(clip.duration),
            if clip.looped { "true" } else { "false" }
        );
        for tl in &clip.bone_rotate {
            if let Some(b) = skel.bones.get(tl.bone_index) {
                write_scalar_key_line(&mut out, &format!("{}.rotate", dsl_ident(&b.name)), &tl.frames);
            }
        }
        for tl in &clip.bone_translate {
            if let Some(b) = skel.bones.get(tl.bone_index) {
                write_vec2_key_line(&mut out, &format!("{}.translate", dsl_ident(&b.name)), &tl.frames);
            }
        }
        for tl in &clip.bone_scale {
            if let Some(b) = skel.bones.get(tl.bone_index) {
                write_vec2_key_line(&mut out, &format!("{}.scale", dsl_ident(&b.name)), &tl.frames);
            }
        }
        for tl in &clip.bone_shear {
            if let Some(b) = skel.bones.get(tl.bone_index) {
                write_vec2_key_line(&mut out, &format!("{}.shear", dsl_ident(&b.name)), &tl.frames);
            }
        }
        for tl in &clip.path_position {
            if let Some(pc) = rig.constraints.path.get(tl.path_index) {
                write_scalar_key_line(&mut out, &format!("{}.position", dsl_ident(&pc.name)), &tl.frames);
            }
        }
        for tl in &clip.path_spacing {
            if let Some(pc) = rig.constraints.path.get(tl.path_index) {
                write_scalar_key_line(&mut out, &format!("{}.spacing", dsl_ident(&pc.name)), &tl.frames);
            }
        }
        for tl in &clip.slot_attachment {
            if let Some(s) = skel.slots.get(tl.slot_index) {
                let sn = dsl_ident(&s.name);
                for f in &tl.frames {
                    match &f.attachment {
                        Some(an) => {
                            let _ = writeln!(out, "  attach {sn} t={} \"{}\"", dsl_num(f.time), dsl_ident(an));
                        }
                        None => {
                            let _ = writeln!(out, "  attach {sn} t={} null", dsl_num(f.time));
                        }
                    }
                }
            }
        }
        for dkf in &clip.draw_order {
            match &dkf.order {
                None => {
                    let _ = writeln!(out, "  draw_order t={} reset", dsl_num(dkf.time));
                }
                Some(ord) if ord.is_empty() => {
                    let _ = writeln!(out, "  draw_order t={} reset", dsl_num(dkf.time));
                }
                Some(ord) => {
                    let snames: Vec<String> = ord
                        .iter()
                        .filter_map(|&si| skel.slots.get(si).map(|s| dsl_ident(&s.name)))
                        .collect();
                    let _ = writeln!(out, "  draw_order t={} [{}]", dsl_num(dkf.time), snames.join(", "));
                }
            }
        }
    }

    out
}

#[cfg(test)]
mod tests {
    use crate::math::SmallMap;
    use super::*;
    use crate::image::RgbaImage;

    #[test]
    fn fifteen_line_dsl_compiles_rig_cdt_ik_physics_and_anims() {
        let script = r#"
rig mini_knight size=256x256 fps=60
bone root at 0,-60
bone torso parent=root at 0,20 len=60 rot=90
bone arm_u parent=torso at 50,0 len=36 rot=-115
bone arm_l parent=arm_u at 36,0 len=32 rot=25
bone hand_ik parent=root at 48,45
bone cape0 parent=torso at 55,-8 len=30 rot=165
bone cape1 parent=cape0 at 30,0 len=34 rot=-8
slot cape bone=cape0 bind=cape0,cape1 skin=dqs spacing=14
slot body bone=torso bind=torso,arm_u,arm_l skin=dqs spacing=14
ik sword_arm bones=arm_u,arm_l target=hand_ik bend=+
physics cape_flow bones=cape0,cape1 solver=verlet gravity=220 wind=-80 gust=35 damping=0.14
anim idle duration=1.0 loop=true
  key torso.translate 0.0=(0,0) 0.5=(0,5) 1.0=(0,0) curve=ease
  key hand_ik.translate 0.0=(0,0) 0.5=(10,12) 1.0=(0,0) curve=snappy
"#;
        let spec = parse_dsl(script).expect("parse dsl");
        assert_eq!(spec.bones.len(), 7);
        assert_eq!(spec.slots.len(), 2);
        assert_eq!(spec.iks.len(), 1);
        assert_eq!(spec.physics.len(), 1);
        assert_eq!(spec.anims.len(), 1);

        let mut body_img = RgbaImage::new(256, 256);
        for y in 70..190 {
            for x in 96..164 {
                body_img.set_pixel(x, y, [70, 95, 165, 255]);
            }
        }
        let mut cape_img = RgbaImage::new(256, 256);
        for y in 85..210 {
            for x in 68..126 {
                cape_img.set_pixel(x, y, [195, 40, 60, 255]);
            }
        }
        let layers = vec![
            LayerImage {
                name: "cape".into(),
                offset_x: 0,
                offset_y: 0,
                opacity: 1.0,
                visible: true,
                image: cape_img,
            },
            LayerImage {
                name: "body".into(),
                offset_x: 0,
                offset_y: 0,
                opacity: 1.0,
                visible: true,
                image: body_img,
            },
        ];

        let (rig, atlas) = compile_dsl(&spec, &layers).expect("compile dsl");
        assert_eq!(rig.skeleton.bones.len(), 7);
        assert_eq!(rig.constraints.ik.len(), 1);
        assert_eq!(rig.physics_chains.len(), 1);
        assert_eq!(atlas.regions.len(), 2);
    }

    #[test]
    fn dsl_v2_parses_and_compiles_blendshapes_and_path_constraints() {
        let script = r#"
rig anime_ribbon size=128x128 fps=60
bone root at 0,0
bone eye_b parent=root at 0,10 len=10
bone rib0 parent=root at 0,0 len=20
bone rib1 parent=rib0 at 20,0 len=20
slot eye bone=eye_b bind=eye_b skin=dqs spacing=10
blendshape eye.blink kind=blink
blendshape eye.look kind=look_x
path trail bone=root pts=-30,0;0,25;30,0
path_constraint rib_path bones=rib0,rib1 target=trail pos=0.1
anim test duration=1.0 loop=true
  key eye.blendshape:blink 0.0=0 0.5=1 1.0=0 curve=ease
"#;
        let spec = parse_dsl(script).expect("parse dsl v2");
        assert_eq!(spec.blendshapes.len(), 2);
        assert_eq!(spec.paths.len(), 1);
        assert_eq!(spec.path_constraints.len(), 1);

        let mut eye_img = RgbaImage::new(128, 128);
        for y in 44..84 {
            for x in 44..84 {
                eye_img.set_pixel(x, y, [80, 190, 255, 255]);
            }
        }
        let layers = vec![LayerImage {
            name: "eye".into(),
            offset_x: 0,
            offset_y: 0,
            opacity: 1.0,
            visible: true,
            image: eye_img,
        }];
        let (rig, _) = compile_dsl(&spec, &layers).expect("compile dsl v2");
        assert_eq!(rig.constraints.path.len(), 1);
        if let Some(Attachment::Mesh(m)) = rig.skeleton.default_skin.get("eye", "eye") {
            assert_eq!(m.blendshapes.len(), 2);
        } else {
            panic!("missing eye mesh");
        }
    }

    #[test]
    fn dsl_param_grid_parses_compiles_and_evaluates_live2d_25d_deform() {
        let script = r#"
rig portrait size=128x128 fps=60
bone root at 0,0
bone head parent=root at 0,20 len=30
slot face bone=head bind=head skin=dqs spacing=12
param_grid ParamAngleX(-30..30) x ParamAngleY(-30..30) {
  (-30, -30): head.pos=(-8,-4) head.rot=6 face.ffd=(-6,-3)
  (30, -30): head.pos=(8,-4) head.rot=-6 face.ffd=(6,-3)
  (-30, 30): head.pos=(-8,4) head.rot=6 face.ffd=(-6,3)
  (30, 30): head.pos=(8,4) head.rot=-6 face.ffd=(6,3)
}
param_grid ParamBreath(0..1) {
  (0): head.pos=(0,0)
  (1): head.pos=(0,4)
}
"#;
        let spec = parse_dsl(script).expect("parse param_grid dsl");
        assert_eq!(spec.param_grids.len(), 2);

        let mut face_img = RgbaImage::new(128, 128);
        for y in 40..88 {
            for x in 40..88 {
                face_img.set_pixel(x, y, [240, 200, 180, 255]);
            }
        }
        let layers = vec![LayerImage {
            name: "face".into(),
            offset_x: 0,
            offset_y: 0,
            opacity: 1.0,
            visible: true,
            image: face_img,
        }];
        let (rig, _) = compile_dsl(&spec, &layers).expect("compile param_grid dsl");
        assert_eq!(rig.skeleton.param_rig.params.len(), 3);

        let mut pose = crate::skeleton::SkeletonPose::from_data(&rig.skeleton);
        let vals = SmallMap::from([
            ("ParamAngleX".into(), 15.0),
            ("ParamAngleY".into(), 30.0),
            ("ParamBreath".into(), 0.5),
        ]);
        rig.evaluate_params(&mut pose, &vals);
        // head.x = 0 + 4.0 (ParamAngleX=15 is 0.75 between -30..30 => lerps -8..+8 to +4)
        // head.y = 20 + 4.0 (ParamAngleY=30) + 2.0 (ParamBreath=0.5) = 26.0
        assert!((pose.bones[1].x - 4.0).abs() < 1e-3, "x={}", pose.bones[1].x);
        assert!((pose.bones[1].y - 26.0).abs() < 1e-3, "y={}", pose.bones[1].y);
        assert!((pose.bones[1].rotation + 3.0).abs() < 1e-3);
        let ffd = pose
            .ffd_offsets
            .get(&("face".to_string(), "face".to_string()))
            .expect("face ffd");
        assert!(!ffd.is_empty());
        assert!(ffd[0].distance(Vec2::new(3.0, 3.0)) < 1e-3);
    }

    #[test]
    fn dsl_warp_deformer_bound_to_param_grid_deforms_nested_mesh_smoothly() {
        use crate::skinning::deform_mesh_vertices;

        let script = r#"
rig warp_bust size=128x128 fps=60
bone root at 0,0
bone head parent=root at 0,0 len=30
slot face bone=head bind=head skin=dqs spacing=10
warp_deformer face_cage grid=3x3 bounds=(-40,-40,40,40) targets=[face] interp=bicubic
param_grid ParamAngleX(-30..30) {
  (-30): face_cage.skew=(-10,0) face_cage.warp=(1,1:-4,0)
  (0): face_cage.skew=(0,0)
  (30): face_cage.skew=(10,0) face_cage.warp=(1,1:4,0)
}
"#;
        let spec = parse_dsl(script).expect("parse warp_deformer dsl");
        assert_eq!(spec.warp_deformers.len(), 1);
        assert_eq!(spec.warp_deformers[0].cols, 3);
        assert_eq!(spec.warp_deformers[0].rows, 3);
        assert_eq!(spec.warp_deformers[0].targets, vec!["face".to_string()]);

        let mut face_img = RgbaImage::new(128, 128);
        for y in 36..92 {
            for x in 36..92 {
                face_img.set_pixel(x, y, [240, 200, 180, 255]);
            }
        }
        let layers = vec![LayerImage {
            name: "face".into(),
            offset_x: 0,
            offset_y: 0,
            opacity: 1.0,
            visible: true,
            image: face_img,
        }];
        let (rig, _) = compile_dsl(&spec, &layers).expect("compile warp_deformer dsl");
        assert_eq!(rig.skeleton.warp_deformers.len(), 1);

        let Some(Attachment::Mesh(mesh)) = rig.skeleton.default_skin.get("face", "face") else {
            panic!("missing face mesh");
        };

        // At ParamAngleX = 0 -> exact identity vs rest pose
        let mut pose0 = crate::skeleton::SkeletonPose::from_data(&rig.skeleton);
        rig.evaluate_params(&mut pose0, &SmallMap::from([("ParamAngleX".into(), 0.0)]));
        let v0 = deform_mesh_vertices(&rig.skeleton, &pose0, "face", 1, mesh);

        // At ParamAngleX = 30 -> top vertices shear right (+x), bottom vertices shear left (-x)!
        let mut pose30 = crate::skeleton::SkeletonPose::from_data(&rig.skeleton);
        rig.evaluate_params(&mut pose30, &SmallMap::from([("ParamAngleX".into(), 30.0)]));
        let v30 = deform_mesh_vertices(&rig.skeleton, &pose30, "face", 1, mesh);

        let top_idx = v0
            .iter()
            .enumerate()
            .max_by(|a, b| a.1.y.total_cmp(&b.1.y))
            .map(|(i, _)| i)
            .unwrap_or(0);
        let bot_idx = v0
            .iter()
            .enumerate()
            .min_by(|a, b| a.1.y.total_cmp(&b.1.y))
            .map(|(i, _)| i)
            .unwrap_or(0);

        assert!(
            v30[top_idx].x > v0[top_idx].x + 4.0,
            "expected top vertex to warp right: {} -> {}",
            v0[top_idx].x,
            v30[top_idx].x
        );
        assert!(
            v30[bot_idx].x < v0[bot_idx].x - 4.0,
            "expected bottom vertex to warp left: {} -> {}",
            v0[bot_idx].x,
            v30[bot_idx].x
        );
    }

    #[test]
    fn dsl_draw_order_swaps_rendered_front_back_occlusion_pixels() {
        use crate::animation::{ApplyParams, MixBlend};
        use crate::renderer::{RenderConfig, render_frame};
        use crate::skeleton::SkeletonPose;

        let mut red = RgbaImage::new(64, 64);
        let mut blue = RgbaImage::new(64, 64);
        for y in 16..48 {
            for x in 16..48 {
                red.set_pixel(x, y, [235, 30, 30, 255]);
                blue.set_pixel(x, y, [30, 70, 240, 255]);
            }
        }
        let layers = vec![
            LayerImage { name: "red_back".into(), offset_x: 0, offset_y: 0, opacity: 1.0, visible: true, image: red },
            LayerImage { name: "blue_front".into(), offset_x: 0, offset_y: 0, opacity: 1.0, visible: true, image: blue },
        ];
        let dsl = "
            rig swap_test size=64x64 fps=60
            bone root at 0,0 len=10
            slot red_back bone=root bind=root spacing=16
            slot blue_front bone=root bind=root spacing=16
            anim flip duration=1.0 loop=false
              draw_order t=0.5 [blue_front, red_back]
              draw_order t=0.9 reset
        ";
        let spec = parse_dsl(dsl).expect("parse draw_order DSL");
        let (rig, atlas) = compile_dsl(&spec, &layers).expect("compile draw_order DSL");
        let cfg = RenderConfig { width: 64, height: 64, ssaa: 1, ..Default::default() };

        // Before keyframe (t=0.2): setup order [red_back, blue_front] -> blue on top!
        let mut p0 = SkeletonPose::from_data(&rig.skeleton);
        rig.animations[0].apply(&rig.skeleton, &mut p0, None, ApplyParams { time: 0.2, alpha: 1.0, blend: MixBlend::Replace, bone_mask: None });
        p0.update_world_transforms(&rig.skeleton);
        let img0 = render_frame(&rig.skeleton, &p0, &atlas, &cfg, None, None, None);
        let c0 = img0.get_pixel(32, 32);
        assert!(c0[2] > 200 && c0[0] < 60, "expected blue on top before swap, got {c0:?}");

        // After keyframe (t=0.6): draw_order [blue_front, red_back] -> red on top!
        let mut p1 = SkeletonPose::from_data(&rig.skeleton);
        rig.animations[0].apply(&rig.skeleton, &mut p1, None, ApplyParams { time: 0.6, alpha: 1.0, blend: MixBlend::Replace, bone_mask: None });
        p1.update_world_transforms(&rig.skeleton);
        let img1 = render_frame(&rig.skeleton, &p1, &atlas, &cfg, None, None, None);
        let c1 = img1.get_pixel(32, 32);
        assert!(c1[0] > 200 && c1[2] < 60, "expected red on top after draw_order swap, got {c1:?}");

        // After reset keyframe (t=0.95): back to [red_back, blue_front] -> blue on top!
        let mut p2 = SkeletonPose::from_data(&rig.skeleton);
        rig.animations[0].apply(&rig.skeleton, &mut p2, None, ApplyParams { time: 0.95, alpha: 1.0, blend: MixBlend::Replace, bone_mask: None });
        p2.update_world_transforms(&rig.skeleton);
        let img2 = render_frame(&rig.skeleton, &p2, &atlas, &cfg, None, None, None);
        let c2 = img2.get_pixel(32, 32);
        assert!(c2[2] > 200 && c2[0] < 60, "expected blue on top after draw_order reset, got {c2:?}");
    }

    #[test]
    fn dsl_attach_switching_and_hitbox_collision_and_rendering() {
        use crate::animation::{ApplyParams, MixBlend};
        use crate::renderer::{RenderConfig, render_frame};
        use crate::skeleton::SkeletonPose;

        let mut open_img = RgbaImage::new(64, 64);
        let mut blink_img = RgbaImage::new(64, 64);
        for y in 20..44 {
            for x in 20..44 {
                open_img.set_pixel(x, y, [40, 210, 90, 255]); // green open eye
                blink_img.set_pixel(x, y, [240, 170, 30, 255]); // gold blink eye
            }
        }
        let layers = vec![
            LayerImage { name: "eye".into(), offset_x: 0, offset_y: 0, opacity: 1.0, visible: true, image: open_img },
            LayerImage { name: "eye_blink".into(), offset_x: 0, offset_y: 0, opacity: 1.0, visible: true, image: blink_img },
        ];
        let dsl = r#"
            rig face_box size=64x64 fps=60
            bone root at 0,0 len=10
            bone head parent=root at 0,0 len=20
            slot eye bone=head bind=head spacing=16
            hitbox hurtbox bone=head pts=[(-10,-10), (10,-10), (10,10), (-10,10)]
            anim blink duration=1.0 loop=false
              key head.translate 0.0=(0,0) 0.5=(15,0) 1.0=(15,0)
              attach eye t=0.25 "eye_blink"
              attach eye t=0.55 null
              attach eye t=0.80 "eye"
        "#;
        let spec = parse_dsl(dsl).expect("parse attach+hitbox DSL");
        let (rig, atlas) = compile_dsl(&spec, &layers).expect("compile attach+hitbox DSL");
        let cfg = RenderConfig { width: 64, height: 64, ssaa: 1, ..Default::default() };

        // t=0.1: setup "eye" (green), hitbox centered at (0,0)
        let mut p0 = SkeletonPose::from_data(&rig.skeleton);
        rig.animations[0].apply(&rig.skeleton, &mut p0, None, ApplyParams { time: 0.1, alpha: 1.0, blend: MixBlend::Replace, bone_mask: None });
        p0.update_world_transforms(&rig.skeleton);
        let c0 = render_frame(&rig.skeleton, &p0, &atlas, &cfg, None, None, None).get_pixel(32, 32);
        assert!(c0[1] > 180 && c0[0] < 80, "expected green open eye at t=0.1, got {c0:?}");

        // t=0.35: switched to "eye_blink" (gold)!
        let mut p1 = SkeletonPose::from_data(&rig.skeleton);
        rig.animations[0].apply(&rig.skeleton, &mut p1, None, ApplyParams { time: 0.35, alpha: 1.0, blend: MixBlend::Replace, bone_mask: None });
        p1.update_world_transforms(&rig.skeleton);
        let c1 = render_frame(&rig.skeleton, &p1, &atlas, &cfg, None, None, None).get_pixel(42, 32);
        assert!(c1[0] > 200 && c1[1] > 140 && c1[2] < 80, "expected gold blink eye at t=0.35, got {c1:?}");

        // t=0.65: null hides slot (transparent!) & head translated +15 -> hitbox contains (15,0), not (-8,0)
        let mut p2 = SkeletonPose::from_data(&rig.skeleton);
        rig.animations[0].apply(&rig.skeleton, &mut p2, None, ApplyParams { time: 0.65, alpha: 1.0, blend: MixBlend::Replace, bone_mask: None });
        p2.update_world_transforms(&rig.skeleton);
        let img2 = render_frame(&rig.skeleton, &p2, &atlas, &cfg, None, None, None);
        assert!(img2.data.chunks_exact(4).all(|px| px[3] == 0), "expected completely hidden slot at t=0.65");
        let hbs = rig.skeleton.compute_world_hitboxes(&p2);
        assert_eq!(hbs.len(), 1);
        assert!(hbs[0].contains_point(Vec2::new(15.0, 0.0)));
        assert!(!hbs[0].contains_point(Vec2::new(-8.0, 0.0)));
    }

    #[test]
    fn dsl_point_attachment_tracks_rotated_bone_in_world_space() {
        use crate::animation::{ApplyParams, MixBlend};
        use crate::skeleton::SkeletonPose;

        let dsl = r#"
            rig gunner size=128x128 fps=60
            bone root at 0,0 len=10
            bone arm parent=root at 10,5 len=20
            point muzzle bone=arm at=(20,0) rot=15
            anim aim duration=1.0 loop=false
              key arm.rotate 0.0=0 0.5=90 1.0=90
        "#;
        let spec = parse_dsl(dsl).expect("parse point DSL");
        let (rig, _atlas) = compile_dsl(&spec, &[]).expect("compile point DSL");

        let mut pose = SkeletonPose::from_data(&rig.skeleton);
        rig.animations[0].apply(
            &rig.skeleton,
            &mut pose,
            None,
            ApplyParams {
                time: 0.5,
                alpha: 1.0,
                blend: MixBlend::Replace,
                bone_mask: None,
            },
        );
        pose.update_world_transforms(&rig.skeleton);
        let pts = rig.skeleton.compute_world_points(&pose);
        assert_eq!(pts.len(), 1);
        // arm at (10,5) rotated 90° -> local (20,0) becomes world (10, 25), rot = 90 + 15 = 105°
        assert!(pts[0].position.distance(Vec2::new(10.0, 25.0)) < 1e-3);
        assert!((pts[0].rotation - 105.0).abs() < 1e-2);
    }

    #[test]
    fn dsl_auto_weight_directive_skins_slot_with_capsule_weights() {
        let mut banner = RgbaImage::new(64, 16);
        for y in 2..14 {
            for x in 2..62 {
                banner.set_pixel(x, y, [80, 180, 255, 255]);
            }
        }
        let layers = vec![LayerImage {
            name: "banner".into(),
            offset_x: 0,
            offset_y: 0,
            opacity: 1.0,
            visible: true,
            image: banner,
        }];
        let dsl = r#"
            rig pennant size=128x64 fps=60
            bone root at 0,0 len=10
            bone seg1 parent=root at -30,0 len=30
            bone seg2 parent=seg1 at 30,0 len=30
            slot banner bone=seg1 layer=banner at=0,0 spacing=16
            auto_weight banner bones=[seg1,seg2] falloff=2.5 max_influences=4
        "#;
        let spec = parse_dsl(dsl).expect("parse auto_weight DSL");
        let (rig, _atlas) = compile_dsl(&spec, &layers).expect("compile auto_weight DSL");
        let Some(Attachment::Mesh(m)) = rig.skeleton.default_skin.get("banner", "banner") else {
            panic!("expected weighted mesh on banner slot");
        };
        assert!(m.is_weighted());
        for infs in &m.weights {
            assert!(!infs.is_empty() && infs.len() <= 4);
            let sum: f32 = infs.iter().map(|b| b.weight).sum();
            assert!((sum - 1.0).abs() < 1e-5, "weight sum={sum}");
        }
    }

    #[test]
    fn export_tendo_dsl_roundtrips_spine_rig_topology_constraints_and_animation_under_1e3() {
        use crate::animation::{ApplyParams, MixBlend};
        use crate::skeleton::SkeletonPose;

        let src_dsl = r#"
            rig knight size=256x256 fps=60
            bone root at 0,0 len=10
            bone torso parent=root at 0,20 len=50 rot=90
            bone arm parent=torso at 45,10 len=40 rot=-25
            bone hand parent=arm at 40,0 len=15
            bone ik_target parent=root at 60,40
            slot torso_s bone=torso layer=torso
            slot arm_s bone=arm layer=arm blend=additive
            hitbox hurt bone=torso pts=[(-10,-10),(10,-10),(10,10),(-10,10)]
            point muzzle bone=hand at=(12,0) rot=15
            ik arm_ik bones=arm,hand target=ik_target bend=+ mix=0.8
            anim slash duration=1.0 loop=true
              key torso.rotate 0=0 0.5=18 1=0 curve=ease_in_out
              key arm.rotate 0=0@0.25,0.1,0.25,1 0.5=-45@stepped 1=0
              key ik_target.translate 0=(0,0) 0.5=(15,-12) 1=(0,0)
              attach arm_s t=0.5 null
              draw_order t=0.5 [arm_s, torso_s]
        "#;
        let (orig_rig, _) = compile_dsl(&parse_dsl(src_dsl).expect("parse src"), &[]).expect("compile src");
        // Roundtrip through Spine 4.2 JSON first, then decompile back to `.tendo` DSL!
        let spine_json = crate::spine_io::export_spine_json_value(&orig_rig).to_json_string(true);
        let imported = crate::spine_io::import_spine_json(&spine_json, "knight").expect("import spine");
        let decompiled = export_tendo_dsl(&imported);
        assert!(decompiled.contains("rig knight"));
        assert!(decompiled.contains("ik arm_ik"));
        assert!(decompiled.contains("anim slash"));

        let reparsed_spec = parse_dsl(&decompiled).expect("reparse exported .tendo DSL");
        let (rebuilt, _) = compile_dsl(&reparsed_spec, &[]).expect("recompile exported .tendo DSL");

        assert_eq!(rebuilt.skeleton.bones.len(), imported.skeleton.bones.len());
        assert_eq!(rebuilt.constraints.ik.len(), imported.constraints.ik.len());
        assert_eq!(rebuilt.animations.len(), imported.animations.len());

        // Compare bone world positions & rotations across sampled animation timestamps!
        for step in 0..=10 {
            let t = step as f32 * 0.1;
            let mut p_orig = SkeletonPose::from_data(&imported.skeleton);
            let mut c_orig = imported.constraints.clone();
            imported.animations[0].apply(
                &imported.skeleton,
                &mut p_orig,
                Some(&mut c_orig),
                ApplyParams { time: t, alpha: 1.0, blend: MixBlend::Replace, bone_mask: None },
            );
            p_orig.update_world_transforms(&imported.skeleton);
            c_orig.apply_all(&imported.skeleton, &mut p_orig);

            let mut p_reb = SkeletonPose::from_data(&rebuilt.skeleton);
            let mut c_reb = rebuilt.constraints.clone();
            rebuilt.animations[0].apply(
                &rebuilt.skeleton,
                &mut p_reb,
                Some(&mut c_reb),
                ApplyParams { time: t, alpha: 1.0, blend: MixBlend::Replace, bone_mask: None },
            );
            p_reb.update_world_transforms(&rebuilt.skeleton);
            c_reb.apply_all(&rebuilt.skeleton, &mut p_reb);

            for (bi, (a, b)) in p_orig.bones.iter().zip(p_reb.bones.iter()).enumerate() {
                let dpos = a.world.translation().distance(b.world.translation());
                assert!(dpos < 1e-2, "t={t} bone#{bi} pos drift {dpos}");
                let da = (a.rotation - b.rotation).abs();
                assert!(da < 1e-2, "t={t} bone#{bi} rot drift {da}");
            }
        }
    }

    #[test]
    fn export_tendo_dsl_decompiles_dragonbones_import_into_valid_recompilable_dsl() {
        let db_json = r#"{
          "frameRate": 24,
          "name": "dragon_hero",
          "armature": [{
            "name": "Armature",
            "bone": [
              { "name": "root" },
              { "name": "body", "parent": "root", "length": 40, "transform": { "x": 0, "y": -20, "skX": 15, "skY": 15 } },
              { "name": "arm", "parent": "body", "length": 30, "transform": { "x": 35, "y": 5, "skX": -10, "skY": -10 } }
            ],
            "slot": [
              { "name": "body_slot", "parent": "body" },
              { "name": "arm_slot", "parent": "arm" }
            ],
            "skin": [{
              "slot": [
                { "name": "body_slot", "display": [{ "name": "body_tex", "type": "image" }] },
                { "name": "arm_slot", "display": [{ "name": "arm_tex", "type": "image" }] }
              ]
            }],
            "animation": [{
              "name": "wave",
              "duration": 24,
              "playTimes": 0,
              "bone": [{
                "name": "arm",
                "rotateFrame": [
                  { "duration": 12, "rotate": 0 },
                  { "duration": 12, "rotate": 30 },
                  { "duration": 0, "rotate": 0 }
                ]
              }]
            }]
          }]
        }"#;
        let db_rig = crate::spine_io::import_spine_json(db_json, "dragon_hero").expect("import DB");
        let dsl_text = export_tendo_dsl(&db_rig);
        let spec = parse_dsl(&dsl_text).expect("parse decompiled DragonBones DSL");
        let (rebuilt, _) = compile_dsl(&spec, &[]).expect("compile decompiled DragonBones DSL");
        assert_eq!(rebuilt.skeleton.bones.len(), 3);
        assert_eq!(rebuilt.animations.len(), 1);
        assert_eq!(rebuilt.animations[0].name, "wave");
        assert!((rebuilt.animations[0].duration - 1.0).abs() < 1e-3);
    }
}
