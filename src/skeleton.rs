//! Hierarchical 2D skeleton, Spine 4.2 transform inheritance modes, slots, skins, and attachments.

use crate::deformer::WarpDeformer;
use crate::math::{Aabb, Affine2D, Color, DEG_TO_RAD, DualQuat2D, RAD_TO_DEG, SmallMap, Vec2};
use crate::param_rig::ParamRig;

/// Spine 4.2 bone transform inheritance mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum InheritMode {
    #[default]
    Normal,
    OnlyTranslation,
    NoRotationOrReflection,
    NoScale,
    NoScaleOrReflection,
}

impl InheritMode {
    pub fn as_spine_str(self) -> &'static str {
        match self {
            Self::Normal => "normal",
            Self::OnlyTranslation => "onlyTranslation",
            Self::NoRotationOrReflection => "noRotationOrReflection",
            Self::NoScale => "noScale",
            Self::NoScaleOrReflection => "noScaleOrReflection",
        }
    }

    pub fn from_str_loose(s: &str) -> Self {
        match s.to_ascii_lowercase().as_str() {
            "onlytranslation" | "only_translation" => Self::OnlyTranslation,
            "norotationorreflection" | "no_rotation_or_reflection" => Self::NoRotationOrReflection,
            "noscale" | "no_scale" => Self::NoScale,
            "noscaleorreflection" | "no_scale_or_reflection" => Self::NoScaleOrReflection,
            _ => Self::Normal,
        }
    }
}

/// Slot blending mode matching Spine 4.2 + Photoshop `Overlay`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum BlendMode {
    #[default]
    Normal,
    Additive,
    Multiply,
    Screen,
    Overlay,
}

impl BlendMode {
    pub fn as_spine_str(self) -> &'static str {
        match self {
            Self::Normal => "normal",
            Self::Additive => "additive",
            Self::Multiply => "multiply",
            Self::Screen => "screen",
            Self::Overlay => "overlay",
        }
    }

    pub fn from_str_loose(s: &str) -> Self {
        match s.to_ascii_lowercase().as_str() {
            "additive" | "add" => Self::Additive,
            "multiply" | "mul" => Self::Multiply,
            "screen" => Self::Screen,
            "overlay" => Self::Overlay,
            _ => Self::Normal,
        }
    }
}

/// Skinning algorithm for weighted meshes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SkinningMode {
    /// Linear Blend Skinning (standard Spine compatibility).
    Lbs,
    /// 2D Dual-Quaternion Skinning (volume-preserving at sharp bends).
    #[default]
    Dqs,
}

/// Static setup-pose definition of a bone.
#[derive(Debug, Clone)]
pub struct BoneData {
    pub name: String,
    pub parent: Option<usize>,
    pub length: f32,
    pub x: f32,
    pub y: f32,
    pub rotation: f32,
    pub scale_x: f32,
    pub scale_y: f32,
    pub shear_x: f32,
    pub shear_y: f32,
    pub inherit: InheritMode,
    pub color: Color,
}

impl BoneData {
    pub fn new(name: impl Into<String>, parent: Option<usize>) -> Self {
        Self {
            name: name.into(),
            parent,
            length: 0.0,
            x: 0.0,
            y: 0.0,
            rotation: 0.0,
            scale_x: 1.0,
            scale_y: 1.0,
            shear_x: 0.0,
            shear_y: 0.0,
            inherit: InheritMode::Normal,
            color: Color::from_rgba8(155, 155, 155, 255),
        }
    }

    pub fn with_length(mut self, length: f32) -> Self {
        self.length = length;
        self
    }

    pub fn with_pos(mut self, x: f32, y: f32) -> Self {
        self.x = x;
        self.y = y;
        self
    }

    pub fn with_rotation(mut self, deg: f32) -> Self {
        self.rotation = deg;
        self
    }

    pub fn with_scale(mut self, sx: f32, sy: f32) -> Self {
        self.scale_x = sx;
        self.scale_y = sy;
        self
    }

    pub fn with_shear(mut self, shx: f32, shy: f32) -> Self {
        self.shear_x = shx;
        self.shear_y = shy;
        self
    }

    pub fn with_inherit(mut self, inherit: InheritMode) -> Self {
        self.inherit = inherit;
        self
    }
}

/// Runtime posed state of a bone.
#[derive(Debug, Clone)]
pub struct BonePose {
    pub x: f32,
    pub y: f32,
    pub rotation: f32,
    pub scale_x: f32,
    pub scale_y: f32,
    pub shear_x: f32,
    pub shear_y: f32,
    pub world: Affine2D,
}

impl BonePose {
    pub fn from_data(data: &BoneData) -> Self {
        Self {
            x: data.x,
            y: data.y,
            rotation: data.rotation,
            scale_x: data.scale_x,
            scale_y: data.scale_y,
            shear_x: data.shear_x,
            shear_y: data.shear_y,
            world: Affine2D::IDENTITY,
        }
    }

    pub fn reset_to(&mut self, data: &BoneData) {
        self.x = data.x;
        self.y = data.y;
        self.rotation = data.rotation;
        self.scale_x = data.scale_x;
        self.scale_y = data.scale_y;
        self.shear_x = data.shear_x;
        self.shear_y = data.shear_y;
    }

    #[inline]
    pub fn world_origin(&self) -> Vec2 {
        self.world.translation()
    }

    #[inline]
    pub fn world_tip(&self, length: f32) -> Vec2 {
        self.world.transform_point(Vec2::new(length, 0.0))
    }

    #[inline]
    pub fn world_to_local(&self, world_p: Vec2) -> Vec2 {
        self.world
            .inverse()
            .map(|inv| inv.transform_point(world_p))
            .unwrap_or(Vec2::ZERO)
    }

    #[inline]
    pub fn local_to_world(&self, local_p: Vec2) -> Vec2 {
        self.world.transform_point(local_p)
    }
}

/// Slot connecting an attachment to a bone in draw order.
#[derive(Debug, Clone)]
pub struct SlotData {
    pub name: String,
    pub bone_index: usize,
    pub color: Color,
    /// Optional Spine 4.2 Two-Color Tint (`dark` / TintBlack) RGB color.
    pub dark_color: Option<Color>,
    pub blend: BlendMode,
    pub attachment: Option<String>,
}

impl SlotData {
    pub fn new(name: impl Into<String>, bone_index: usize) -> Self {
        let name = name.into();
        let attachment = Some(name.clone());
        Self {
            name,
            bone_index,
            color: Color::WHITE,
            dark_color: None,
            blend: BlendMode::Normal,
            attachment,
        }
    }

    pub fn with_dark_color(mut self, dark: Color) -> Self {
        self.dark_color = Some(dark);
        self
    }
}

#[derive(Debug, Clone)]
pub struct SlotPose {
    pub color: Color,
    pub dark_color: Option<Color>,
    pub attachment: Option<String>,
}

impl SlotPose {
    pub fn from_data(data: &SlotData) -> Self {
        Self {
            color: data.color,
            dark_color: data.dark_color,
            attachment: data.attachment.clone(),
        }
    }
}

/// A single bone weight influence for a vertex.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BoneWeight {
    pub bone_index: usize,
    /// Vertex position expressed in the bone's bind-pose local space.
    pub bind_local: Vec2,
    pub weight: f32,
}

/// A named blendshape / morph target (offset per vertex in bind-space or local space).
#[derive(Debug, Clone)]
pub struct BlendShape {
    pub name: String,
    /// Per-vertex 2D displacement deltas (length == mesh vertex count).
    pub deltas: Vec<Vec2>,
}

/// Textured rectangular region attachment in bone-local coordinates.
#[derive(Debug, Clone)]
pub struct RegionAttachment {
    pub name: String,
    pub region_name: String,
    pub x: f32,
    pub y: f32,
    pub rotation: f32,
    pub scale_x: f32,
    pub scale_y: f32,
    pub width: f32,
    pub height: f32,
    pub color: Color,
}

/// Triangulated deformable mesh attachment (CDT output + weights + FFD/blendshapes).
#[derive(Debug, Clone)]
pub struct MeshAttachment {
    pub name: String,
    pub region_name: String,
    pub width: f32,
    pub height: f32,
    /// Bind-pose vertex positions in skeleton world coordinates (or slot-bone local if unweighted).
    pub vertices: Vec<Vec2>,
    /// Normalized `[0, 1]` region UVs per vertex (matching Spine `uvs` order: top-left `(0,0)`).
    pub uvs: Vec<Vec2>,
    /// Triangle index triplets `[i0, i1, i2, ...]`.
    pub triangles: Vec<[u32; 3]>,
    /// Number of outer hull vertices (first `hull_len` entries of `vertices`).
    pub hull_len: usize,
    /// Per-vertex bone influences. Empty => unweighted (rigidly attached to slot bone).
    pub weights: Vec<Vec<BoneWeight>>,
    pub skinning: SkinningMode,
    pub blendshapes: Vec<BlendShape>,
    pub color: Color,
}

impl MeshAttachment {
    pub fn is_weighted(&self) -> bool {
        !self.weights.is_empty()
    }
}

/// Cubic Bézier path attachment for Path Constraints (Spine 4.2 compatible).
/// Vertices layout: `[in0, knot0, out0, in1, knot1, out1, ...]`.
#[derive(Debug, Clone)]
pub struct PathAttachment {
    pub name: String,
    pub closed: bool,
    pub constant_speed: bool,
    /// Control points in slot-bone local coordinates (length is a multiple of 3).
    pub vertices: Vec<Vec2>,
    pub lengths: Vec<f32>,
}

/// Spine 4.2 / Live2D-class polygon stencil clipping mask attachment.
/// Clips all slots drawn after this slot up to and including `end_slot`!
/// Supports optional bone weights and FFD BlendShapes (e.g., animated sclera blink mask).
#[derive(Debug, Clone)]
pub struct ClippingAttachment {
    pub name: String,
    /// Name of the final slot included in the clipped region (inclusive).
    pub end_slot: String,
    /// Polygon vertices in slot-bone local space (if unweighted) or bind world space (if weighted).
    pub vertices: Vec<Vec2>,
    /// Optional skeletal weights matching `vertices.len()`.
    pub weights: Vec<Vec<BoneWeight>>,
    /// Optional vertex-level FFD BlendShapes (e.g., `blink`, `happy_squint`).
    pub blendshapes: Vec<BlendShape>,
}

/// Spine 4.2 animated polygon Hitbox / Hurtbox (`Attachment::BoundingBox`).
/// Supports both rigid bone-attached (`weights.is_empty()`, vertices in slot-bone local space)
/// and weighted/skinned deformable hitboxes (`weights.len() == vertices.len()`).
#[derive(Debug, Clone)]
pub struct BoundingBoxAttachment {
    pub name: String,
    /// Polygon vertices in slot-bone local space (if unweighted) or bind world space (if weighted).
    pub vertices: Vec<Vec2>,
    /// Optional skeletal weights matching `vertices.len()`.
    pub weights: Vec<Vec<BoneWeight>>,
}

impl BoundingBoxAttachment {
    pub fn is_weighted(&self) -> bool {
        !self.weights.is_empty() && self.weights.len() == self.vertices.len()
    }
}

/// World-space evaluated polygon hitbox / hurtbox ready for gameplay collision queries.
#[derive(Debug, Clone)]
pub struct WorldHitbox {
    pub slot_name: String,
    pub attachment_name: String,
    pub vertices: Vec<Vec2>,
    pub aabb: Aabb,
}

impl WorldHitbox {
    pub fn contains_point(&self, p: Vec2) -> bool {
        if !self.aabb.is_valid()
            || p.x < self.aabb.min.x
            || p.x > self.aabb.max.x
            || p.y < self.aabb.min.y
            || p.y > self.aabb.max.y
        {
            return false;
        }
        point_in_polygon(p, &self.vertices)
    }

    pub fn overlaps_aabb(&self, other: Aabb) -> bool {
        aabb_overlap(self.aabb, other)
    }

    pub fn overlaps_hitbox(&self, other: &WorldHitbox) -> bool {
        if !aabb_overlap(self.aabb, other.aabb) {
            return false;
        }
        if self.vertices.iter().any(|&v| other.contains_point(v))
            || other.vertices.iter().any(|&v| self.contains_point(v))
        {
            return true;
        }
        let na = self.vertices.len();
        let nb = other.vertices.len();
        if na < 2 || nb < 2 {
            return false;
        }
        for i in 0..na {
            let a0 = self.vertices[i];
            let a1 = self.vertices[(i + 1) % na];
            for j in 0..nb {
                let b0 = other.vertices[j];
                let b1 = other.vertices[(j + 1) % nb];
                if segments_intersect_2d(a0, a1, b0, b1) {
                    return true;
                }
            }
        }
        false
    }
}

/// Exact even-odd ray-casting point-in-polygon collision test.
pub fn point_in_polygon(p: Vec2, poly: &[Vec2]) -> bool {
    let n = poly.len();
    if n < 3 {
        return false;
    }
    let mut inside = false;
    let mut j = n - 1;
    for i in 0..n {
        let a = poly[i];
        let b = poly[j];
        if (a.y > p.y) != (b.y > p.y) {
            let x_int = (b.x - a.x) * (p.y - a.y) / (b.y - a.y) + a.x;
            if p.x < x_int {
                inside = !inside;
            }
        }
        j = i;
    }
    inside
}

/// Axis-aligned bounding-box overlap test (returns `false` if either AABB is empty/invalid).
#[inline]
pub fn aabb_overlap(a: Aabb, b: Aabb) -> bool {
    a.is_valid()
        && b.is_valid()
        && a.min.x <= b.max.x
        && a.max.x >= b.min.x
        && a.min.y <= b.max.y
        && a.max.y >= b.min.y
}

fn segments_intersect_2d(a: Vec2, b: Vec2, c: Vec2, d: Vec2) -> bool {
    let ccw = |p: Vec2, q: Vec2, r: Vec2| (q - p).cross(r - p);
    let d1 = ccw(a, b, c);
    let d2 = ccw(a, b, d);
    let d3 = ccw(c, d, a);
    let d4 = ccw(c, d, b);
    ((d1 > 0.0 && d2 < 0.0) || (d1 < 0.0 && d2 > 0.0))
        && ((d3 > 0.0 && d4 < 0.0) || (d3 < 0.0 && d4 > 0.0))
}

/// Spine 4.2 VFX / Weapon / Camera socket point (`Attachment::Point`).
#[derive(Debug, Clone, PartialEq)]
pub struct PointAttachment {
    pub name: String,
    pub x: f32,
    pub y: f32,
    pub rotation: f32,
}

impl PointAttachment {
    pub fn new(name: impl Into<String>, x: f32, y: f32, rotation: f32) -> Self {
        Self {
            name: name.into(),
            x,
            y,
            rotation,
        }
    }
}

/// World-space evaluated VFX / weapon socket point.
#[derive(Debug, Clone, PartialEq)]
pub struct WorldPoint {
    pub slot_name: String,
    pub attachment_name: String,
    pub position: Vec2,
    pub rotation: f32,
}

#[derive(Debug, Clone)]
pub enum Attachment {
    Region(RegionAttachment),
    Mesh(MeshAttachment),
    Path(PathAttachment),
    Clipping(ClippingAttachment),
    BoundingBox(BoundingBoxAttachment),
    Point(PointAttachment),
}

impl Attachment {
    pub fn name(&self) -> &str {
        match self {
            Self::Region(r) => &r.name,
            Self::Mesh(m) => &m.name,
            Self::Path(p) => &p.name,
            Self::Clipping(c) => &c.name,
            Self::BoundingBox(b) => &b.name,
            Self::Point(p) => &p.name,
        }
    }
}

/// A named skin mapping `(slot_name, attachment_name) -> Attachment` plus optional
/// Spine 4.2 skin-required bone & constraint dependency names.
#[derive(Debug, Clone, Default)]
pub struct Skin {
    pub name: String,
    pub attachments: SmallMap<(String, String), Attachment>,
    /// Optional Spine 4.2 skin-required bone names activated by this skin.
    pub bones: Vec<String>,
    /// Optional Spine 4.2 skin-required constraint names (IK/Transform/Path/Physics).
    pub constraints: Vec<String>,
}

impl Skin {
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            attachments: SmallMap::new(),
            bones: Vec::new(),
            constraints: Vec::new(),
        }
    }

    pub fn insert(&mut self, slot: impl Into<String>, att: Attachment) {
        let att_name = att.name().to_string();
        self.attachments.insert((slot.into(), att_name), att);
    }

    pub fn get(&self, slot: &str, att_name: &str) -> Option<&Attachment> {
        self.attachments
            .iter()
            .find(|((s, a), _)| s == slot && a == att_name)
            .map(|(_, v)| v)
    }

    pub fn get_mut(&mut self, slot: &str, att_name: &str) -> Option<&mut Attachment> {
        self.attachments
            .iter_mut()
            .find(|((s, a), _)| s == slot && a == att_name)
            .map(|(_, v)| v)
    }
}

/// Setup-pose definition of a Spine 4.2 animation event (SFX, VFX trigger, hit-frame).
#[derive(Debug, Clone, PartialEq)]
pub struct EventData {
    pub name: String,
    pub int_value: i32,
    pub float_value: f32,
    pub string_value: String,
    pub audio_path: Option<String>,
    pub volume: f32,
    pub balance: f32,
}

impl EventData {
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            int_value: 0,
            float_value: 0.0,
            string_value: String::new(),
            audio_path: None,
            volume: 1.0,
            balance: 0.0,
        }
    }
}

/// Complete static skeleton data (immutable rig asset).
#[derive(Debug, Clone)]
pub struct SkeletonData {
    pub name: String,
    pub width: f32,
    pub height: f32,
    pub fps: f32,
    pub bones: Vec<BoneData>,
    pub slots: Vec<SlotData>,
    pub default_skin: Skin,
    /// Additional named skins beyond `"default"` (Spine 4.2 multi-skin support).
    pub skins: Vec<Skin>,
    /// Named animation event definitions (Spine 4.2 `events`).
    pub events: Vec<EventData>,
    /// Live2D-class 2.5D parameter space deformation rig (`ParamAngleX/Y`, `ParamBreath`, etc.).
    pub param_rig: ParamRig,
    /// Live2D Cubism-class 2D `WarpDeformer` lattice cages nesting mesh/clipping slots.
    pub warp_deformers: Vec<WarpDeformer>,
    /// Cached bind-pose world matrices per bone.
    pub bind_world: Vec<Affine2D>,
    /// Cached inverse bind-pose world matrices per bone.
    pub inv_bind_world: Vec<Affine2D>,
    /// Cached inverse bind-pose dual quaternions per bone.
    pub inv_bind_dq: Vec<DualQuat2D>,
}

impl SkeletonData {
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            width: 512.0,
            height: 512.0,
            fps: 60.0,
            bones: Vec::new(),
            slots: Vec::new(),
            default_skin: Skin::new("default"),
            skins: Vec::new(),
            events: Vec::new(),
            param_rig: ParamRig::default(),
            warp_deformers: Vec::new(),
            bind_world: Vec::new(),
            inv_bind_world: Vec::new(),
            inv_bind_dq: Vec::new(),
        }
    }

    pub fn add_bone(&mut self, bone: BoneData) -> usize {
        let idx = self.bones.len();
        self.bones.push(bone);
        idx
    }

    pub fn add_slot(&mut self, slot: SlotData) -> usize {
        let idx = self.slots.len();
        self.slots.push(slot);
        idx
    }

    pub fn add_skin(&mut self, skin: Skin) {
        if skin.name == "default" {
            self.default_skin = skin;
        } else if let Some(existing) = self.skins.iter_mut().find(|s| s.name == skin.name) {
            *existing = skin;
        } else {
            self.skins.push(skin);
        }
    }

    pub fn find_skin(&self, name: &str) -> Option<&Skin> {
        if name == "default" {
            Some(&self.default_skin)
        } else {
            self.skins.iter().find(|s| s.name == name)
        }
    }

    pub fn find_skin_mut(&mut self, name: &str) -> Option<&mut Skin> {
        if name == "default" {
            Some(&mut self.default_skin)
        } else {
            self.skins.iter_mut().find(|s| s.name == name)
        }
    }

    /// Resolve an attachment using Spine 4.2 precedence: active named skin first, then `default_skin`.
    #[inline(never)]
    pub fn get_attachment(
        &self,
        skin_name: Option<&str>,
        slot: &str,
        att_name: &str,
    ) -> Option<&Attachment> {
        if let Some(sname) = skin_name
            && sname != "default"
            && let Some(skin) = self.skins.iter().find(|s| s.name == sname)
            && let Some(att) = skin.get(slot, att_name)
        {
            return Some(att);
        }
        self.default_skin.get(slot, att_name)
    }

    pub fn add_event(&mut self, event: EventData) -> usize {
        if let Some(idx) = self.find_event(&event.name) {
            self.events[idx] = event;
            return idx;
        }
        let idx = self.events.len();
        self.events.push(event);
        idx
    }

    #[inline(never)]
    pub fn find_event(&self, name: &str) -> Option<usize> {
        self.events.iter().position(|e| e.name == name)
    }

    #[inline(never)]
    pub fn find_bone(&self, name: &str) -> Option<usize> {
        self.bones.iter().position(|b| b.name == name)
    }

    #[inline(never)]
    pub fn find_slot(&self, name: &str) -> Option<usize> {
        self.slots.iter().position(|s| s.name == name)
    }

    pub fn add_warp_deformer(&mut self, deformer: WarpDeformer) -> usize {
        let idx = self.warp_deformers.len();
        self.warp_deformers.push(deformer);
        idx
    }

    pub fn find_warp_deformer(&self, name: &str) -> Option<usize> {
        self.warp_deformers.iter().position(|w| w.name == name)
    }

    /// Evaluate Live2D-class 2.5D parameter grids onto `pose` for the supplied parameter values.
    pub fn evaluate_params(&self, pose: &mut SkeletonPose, values: &SmallMap<String, f32>) {
        self.param_rig.evaluate_params(self, pose, values);
    }

    /// Evaluate all currently active `Attachment::BoundingBox` hitboxes/hurtboxes in world space.
    pub fn compute_world_hitboxes(&self, pose: &SkeletonPose) -> Vec<WorldHitbox> {
        let mut out = Vec::new();
        for &si in &pose.draw_order {
            let (Some(slot), Some(spose)) = (self.slots.get(si), pose.slots.get(si)) else {
                continue;
            };
            let Some(att_name) = spose.attachment.as_deref() else {
                continue;
            };
            let Some(Attachment::BoundingBox(bb)) =
                self.get_attachment(pose.active_skin.as_deref(), &slot.name, att_name)
            else {
                continue;
            };
            if bb.vertices.is_empty() {
                continue;
            }
            let ffd = pose
                .ffd_offsets
                .get(&(slot.name.clone(), bb.name.clone()));
            let mut world_verts = Vec::with_capacity(bb.vertices.len());
            if bb.is_weighted() {
                for (vi, infs) in bb.weights.iter().enumerate() {
                    let delta = ffd
                        .and_then(|v| v.get(vi))
                        .copied()
                        .unwrap_or(Vec2::ZERO);
                    let mut p = Vec2::ZERO;
                    for bw in infs {
                        if let Some(bp) = pose.bones.get(bw.bone_index) {
                            p += bp.world.transform_point(bw.bind_local + delta) * bw.weight;
                        }
                    }
                    world_verts.push(p);
                }
            } else {
                let bone_m = pose
                    .bones
                    .get(slot.bone_index)
                    .map(|b| b.world)
                    .unwrap_or(Affine2D::IDENTITY);
                for (vi, &v) in bb.vertices.iter().enumerate() {
                    let delta = ffd
                        .and_then(|o| o.get(vi))
                        .copied()
                        .unwrap_or(Vec2::ZERO);
                    world_verts.push(bone_m.transform_point(v + delta));
                }
            }
            // Apply any nested WarpDeformer lattice cages targeting this hitbox slot
            crate::skinning::apply_warp_deformers(self, pose, &slot.name, &mut world_verts);
            let mut aabb = Aabb::EMPTY;
            for &v in &world_verts {
                aabb.include(v);
            }
            out.push(WorldHitbox {
                slot_name: slot.name.clone(),
                attachment_name: bb.name.clone(),
                vertices: world_verts,
                aabb,
            });
        }
        out
    }

    /// Evaluate all currently active `Attachment::Point` VFX/weapon sockets in world space.
    pub fn compute_world_points(&self, pose: &SkeletonPose) -> Vec<WorldPoint> {
        let mut out = Vec::new();
        for &si in &pose.draw_order {
            let (Some(slot), Some(spose)) = (self.slots.get(si), pose.slots.get(si)) else {
                continue;
            };
            let Some(att_name) = spose.attachment.as_deref() else {
                continue;
            };
            let Some(Attachment::Point(pt)) =
                self.get_attachment(pose.active_skin.as_deref(), &slot.name, att_name)
            else {
                continue;
            };
            let bone_m = pose
                .bones
                .get(slot.bone_index)
                .map(|b| b.world)
                .unwrap_or(Affine2D::IDENTITY);
            let position = bone_m.transform_point(Vec2::new(pt.x, pt.y));
            let (s, c) = (pt.rotation * DEG_TO_RAD).sin_cos();
            let dir = bone_m.transform_vector(Vec2::new(c, s));
            let rotation = dir.y.atan2(dir.x) * RAD_TO_DEG;
            out.push(WorldPoint {
                slot_name: slot.name.clone(),
                attachment_name: pt.name.clone(),
                position,
                rotation,
            });
        }
        out
    }

    /// Recompute bind-pose world transforms and their inverses.
    /// Must be called after finishing bone additions/edits.
    pub fn compute_bind_poses(&mut self) {
        let mut pose = SkeletonPose::from_data(self);
        pose.update_world_transforms(self);
        self.bind_world = pose.bones.iter().map(|b| b.world).collect();
        self.inv_bind_world = self
            .bind_world
            .iter()
            .map(|m| m.inverse().unwrap_or(Affine2D::IDENTITY))
            .collect();
        self.inv_bind_dq = self
            .inv_bind_world
            .iter()
            .map(|m| m.to_dual_quat_2d())
            .collect();
    }
}

/// Mutable runtime pose of a skeleton instance.
#[derive(Debug, Clone)]
pub struct SkeletonPose {
    pub x: f32,
    pub y: f32,
    pub scale_x: f32,
    pub scale_y: f32,
    /// Optional active named skin (`None` uses `"default"`).
    pub active_skin: Option<String>,
    pub bones: Vec<BonePose>,
    pub slots: Vec<SlotPose>,
    /// Runtime draw order (indices into `SkeletonData::slots`).
    pub draw_order: Vec<usize>,
    /// Active FFD vertex offsets keyed by `(slot_name, attachment_name)`.
    pub ffd_offsets: SmallMap<(String, String), Vec<Vec2>>,
    /// Active blendshape weights keyed by `(slot_name, attachment_name, shape_name)`.
    pub blendshape_weights: SmallMap<(String, String, String), f32>,
    /// Active `WarpDeformer` lattice control-point offsets keyed by deformer name (`cols * rows`).
    pub warp_offsets: SmallMap<String, Vec<Vec2>>,
}

impl SkeletonPose {
    pub fn from_data(data: &SkeletonData) -> Self {
        let bones = data.bones.iter().map(BonePose::from_data).collect();
        let slots = data.slots.iter().map(SlotPose::from_data).collect();
        let draw_order = (0..data.slots.len()).collect();
        Self {
            x: 0.0,
            y: 0.0,
            scale_x: 1.0,
            scale_y: 1.0,
            active_skin: None,
            bones,
            slots,
            draw_order,
            ffd_offsets: SmallMap::new(),
            blendshape_weights: SmallMap::new(),
            warp_offsets: SmallMap::new(),
        }
    }

    pub fn set_skin(&mut self, skin_name: Option<impl Into<String>>) {
        self.active_skin = skin_name.map(Into::into);
    }

    /// Set a single control-point offset `(col, row)` on a named `WarpDeformer`.
    pub fn set_warp_offset(
        &mut self,
        data: &SkeletonData,
        deformer_name: &str,
        col: usize,
        row: usize,
        offset: Vec2,
    ) {
        if let Some(wi) = data.find_warp_deformer(deformer_name) {
            let wd = &data.warp_deformers[wi];
            if col < wd.cols && row < wd.rows {
                let entry = self
                    .warp_offsets
                    .entry(deformer_name.to_string())
                    .or_insert_with(|| wd.rest_offsets.clone());
                if entry.len() < wd.cols * wd.rows {
                    entry.resize(wd.cols * wd.rows, Vec2::ZERO);
                }
                entry[row * wd.cols + col] = offset;
            }
        }
    }

    pub fn set_to_setup_pose(&mut self, data: &SkeletonData) {
        for (bp, bd) in self.bones.iter_mut().zip(data.bones.iter()) {
            bp.reset_to(bd);
        }
        for (sp, sd) in self.slots.iter_mut().zip(data.slots.iter()) {
            sp.color = sd.color;
            sp.dark_color = sd.dark_color;
            sp.attachment = sd.attachment.clone();
        }
        self.draw_order.clear();
        self.draw_order.extend(0..data.slots.len());
        self.ffd_offsets.clear();
        self.blendshape_weights.clear();
        self.warp_offsets.clear();
    }

    pub fn set_blendshape(&mut self, slot: &str, att: &str, shape: &str, weight: f32) {
        self.blendshape_weights.insert(
            (slot.to_string(), att.to_string(), shape.to_string()),
            weight,
        );
    }

    /// Update world transform for a single bone given its parent's already-updated world matrix.
    pub fn update_bone_world(&mut self, data: &SkeletonData, idx: usize) {
        let bd = &data.bones[idx];
        let bp = &self.bones[idx];
        let local = Affine2D::from_trs_shear(
            bp.x,
            bp.y,
            bp.rotation,
            bp.scale_x,
            bp.scale_y,
            bp.shear_x,
            bp.shear_y,
        );

        let world = match bd.parent {
            None => {
                let root = Affine2D::new(self.scale_x, 0.0, 0.0, self.scale_y, self.x, self.y);
                root.mul_affine(local)
            }
            Some(pidx) => {
                let p = self.bones[pidx].world;
                let tx = p.a * bp.x + p.b * bp.y + p.tx;
                let ty = p.c * bp.x + p.d * bp.y + p.ty;

                match bd.inherit {
                    InheritMode::Normal => p.mul_affine(local),
                    InheritMode::OnlyTranslation => {
                        let rx = (bp.rotation + bp.shear_x) * DEG_TO_RAD;
                        let ry = (bp.rotation + 90.0 + bp.shear_y) * DEG_TO_RAD;
                        let (sxs, sxc) = rx.sin_cos();
                        let (sys, syc) = ry.sin_cos();
                        Affine2D::new(
                            sxc * bp.scale_x * self.scale_x,
                            syc * bp.scale_y * self.scale_x,
                            sxs * bp.scale_x * self.scale_y,
                            sys * bp.scale_y * self.scale_y,
                            tx,
                            ty,
                        )
                    }
                    InheritMode::NoRotationOrReflection => {
                        let s = p.a * p.a + p.c * p.c;
                        let prx = if s > 0.0001 {
                            let s2 = (p.a * p.d - p.b * p.c).abs() / s;
                            let pc = p.c * s2;
                            let pa = p.a * s2;
                            let _ = (pa, pc);
                            p.c.atan2(p.a) * RAD_TO_DEG
                        } else {
                            0.0
                        };
                        let psx = p.world_scale_x();
                        let psy = p.world_scale_y();
                        let _ = prx;
                        let m = Affine2D::from_trs_shear(
                            0.0,
                            0.0,
                            bp.rotation,
                            bp.scale_x * psx,
                            bp.scale_y * psy,
                            bp.shear_x,
                            bp.shear_y,
                        );
                        Affine2D::new(m.a, m.b, m.c, m.d, tx, ty)
                    }
                    InheritMode::NoScale | InheritMode::NoScaleOrReflection => {
                        let (s, c) = (bp.rotation * DEG_TO_RAD).sin_cos();
                        let mut za = p.a * c + p.b * s;
                        let mut zc = p.c * c + p.d * s;
                        let len = za.hypot(zc);
                        if len > 1e-6 {
                            za /= len;
                            zc /= len;
                        } else {
                            za = 1.0;
                            zc = 0.0;
                        }
                        let mut zb = -zc;
                        let mut zd = za;
                        if bd.inherit == InheritMode::NoScale && p.determinant() < 0.0 {
                            zb = -zb;
                            zd = -zd;
                        }
                        let ls = Affine2D::from_trs_shear(
                            0.0,
                            0.0,
                            0.0,
                            bp.scale_x,
                            bp.scale_y,
                            bp.shear_x,
                            bp.shear_y,
                        );
                        let basis = Affine2D::new(za, zb, zc, zd, tx, ty);
                        basis.mul_affine(ls)
                    }
                }
            }
        };
        self.bones[idx].world = world;
    }

    /// Propagate all bone world transforms in topological order.
    pub fn update_world_transforms(&mut self, data: &SkeletonData) {
        for i in 0..data.bones.len() {
            self.update_bone_world(data, i);
        }
    }

    /// Update world transforms starting from `bone_idx` and all its descendants.
    pub fn update_subtree_world_transforms(&mut self, data: &SkeletonData, root_idx: usize) {
        self.update_bone_world(data, root_idx);
        // Because bones are topologically ordered (parent < child), a single forward scan suffices.
        let mut dirty = vec![false; data.bones.len()];
        dirty[root_idx] = true;
        for i in (root_idx + 1)..data.bones.len() {
            if let Some(p) = data.bones[i].parent
                && dirty[p]
            {
                dirty[i] = true;
                self.update_bone_world(data, i);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hierarchy_propagation_and_bind_inverse() {
        let mut skel = SkeletonData::new("chain");
        let root = skel.add_bone(BoneData::new("root", None).with_pos(10.0, 20.0));
        let b1 = skel.add_bone(
            BoneData::new("upper", Some(root))
                .with_length(50.0)
                .with_rotation(90.0),
        );
        let b2 = skel.add_bone(
            BoneData::new("lower", Some(b1))
                .with_pos(50.0, 0.0)
                .with_length(40.0)
                .with_rotation(-90.0),
        );
        skel.compute_bind_poses();

        let mut pose = SkeletonPose::from_data(&skel);
        pose.update_world_transforms(&skel);

        // b1 origin = (10,20), tip = (10,70)
        // b2 origin = (10,70), rotated back to 0 deg => tip = (50, 70)
        let tip = pose.bones[b2].world_tip(skel.bones[b2].length);
        assert!(tip.distance(Vec2::new(50.0, 70.0)) < 1e-4, "tip={tip:?}");

        // bind_world * inv_bind_world == IDENTITY
        let id = skel.bind_world[b2] * skel.inv_bind_world[b2];
        assert!((id.a - 1.0).abs() < 1e-5 && (id.d - 1.0).abs() < 1e-5);
        assert!(id.tx.abs() < 1e-4 && id.ty.abs() < 1e-4);
    }

    #[test]
    fn inherit_modes_behave_as_specified() {
        let mut skel = SkeletonData::new("inherit_test");
        let p = skel.add_bone(
            BoneData::new("parent", None)
                .with_pos(10.0, 0.0)
                .with_rotation(45.0)
                .with_scale(2.0, 2.0),
        );
        let only_t = skel.add_bone(
            BoneData::new("only_t", Some(p))
                .with_pos(10.0, 0.0)
                .with_inherit(InheritMode::OnlyTranslation),
        );
        let no_scale = skel.add_bone(
            BoneData::new("no_scale", Some(p))
                .with_pos(10.0, 0.0)
                .with_inherit(InheritMode::NoScale),
        );
        let no_rot = skel.add_bone(
            BoneData::new("no_rot", Some(p))
                .with_pos(10.0, 0.0)
                .with_inherit(InheritMode::NoRotationOrReflection),
        );
        skel.compute_bind_poses();
        let mut pose = SkeletonPose::from_data(&skel);
        pose.update_world_transforms(&skel);

        // OnlyTranslation: world rotation = 0, world scale = 1
        assert!(pose.bones[only_t].world.world_rotation_x_deg().abs() < 1e-4);
        assert!((pose.bones[only_t].world.world_scale_x() - 1.0).abs() < 1e-4);

        // NoScale: inherits 45 deg rotation, scale stays 1
        assert!((pose.bones[no_scale].world.world_rotation_x_deg() - 45.0).abs() < 1e-3);
        assert!((pose.bones[no_scale].world.world_scale_x() - 1.0).abs() < 1e-4);

        // NoRotationOrReflection: world rotation = 0, inherits scale 2
        assert!(pose.bones[no_rot].world.world_rotation_x_deg().abs() < 1e-4);
        assert!((pose.bones[no_rot].world.world_scale_x() - 2.0).abs() < 1e-4);
    }

    #[test]
    fn bounding_box_rigid_and_weighted_deformation_and_collision_queries() {
        let mut skel = SkeletonData::new("hb_test");
        let b0 = skel.add_bone(BoneData::new("b0", None).with_length(40.0));
        let b1 = skel.add_bone(BoneData::new("b1", Some(b0)).with_pos(40.0, 0.0).with_length(40.0));
        skel.add_slot(SlotData::new("rigid_box", b0));
        skel.add_slot(SlotData::new("skinned_box", b0));
        skel.compute_bind_poses();

        // Rigid box attached to b0: [-5, 5] x [-5, 5]
        skel.default_skin.insert(
            "rigid_box",
            Attachment::BoundingBox(BoundingBoxAttachment {
                name: "rigid_box".into(),
                vertices: vec![
                    Vec2::new(-5.0, -5.0),
                    Vec2::new(5.0, -5.0),
                    Vec2::new(5.0, 5.0),
                    Vec2::new(-5.0, 5.0),
                ],
                weights: Vec::new(),
            }),
        );

        // Weighted box spanning b0 (left) and b1 (right): x in [0..60], y in [-10..10]
        let w_verts = vec![
            Vec2::new(0.0, -10.0),
            Vec2::new(60.0, -10.0),
            Vec2::new(60.0, 10.0),
            Vec2::new(0.0, 10.0),
        ];
        let w_weights = vec![
            vec![BoneWeight { bone_index: b0, bind_local: skel.inv_bind_world[b0].transform_point(w_verts[0]), weight: 1.0 }],
            vec![BoneWeight { bone_index: b1, bind_local: skel.inv_bind_world[b1].transform_point(w_verts[1]), weight: 1.0 }],
            vec![BoneWeight { bone_index: b1, bind_local: skel.inv_bind_world[b1].transform_point(w_verts[2]), weight: 1.0 }],
            vec![BoneWeight { bone_index: b0, bind_local: skel.inv_bind_world[b0].transform_point(w_verts[3]), weight: 1.0 }],
        ];
        skel.default_skin.insert(
            "skinned_box",
            Attachment::BoundingBox(BoundingBoxAttachment {
                name: "skinned_box".into(),
                vertices: w_verts,
                weights: w_weights,
            }),
        );

        let mut pose = SkeletonPose::from_data(&skel);
        pose.bones[b0].x = 10.0;
        pose.bones[b1].rotation = 90.0; // bends the right side straight up to (50, 20)!
        pose.update_world_transforms(&skel);

        let hbs = skel.compute_world_hitboxes(&pose);
        assert_eq!(hbs.len(), 2);

        // Rigid hitbox moved by +10 on X -> centered at (10, 0)
        assert!(hbs[0].contains_point(Vec2::new(10.0, 0.0)));
        assert!(!hbs[0].contains_point(Vec2::new(0.0, 0.0)));

        // Weighted hitbox right tip bent to ~(50, 20)
        assert!(hbs[1].contains_point(Vec2::new(45.0, 15.0)));
        assert!(!hbs[1].contains_point(Vec2::new(68.0, 0.0)));
        assert!(hbs[0].overlaps_hitbox(&hbs[1]));
        assert!(aabb_overlap(hbs[0].aabb, hbs[1].aabb));
    }

    #[test]
    fn point_attachment_world_position_and_rotation_under_transform() {
        let mut skel = SkeletonData::new("pt_test");
        let root = skel.add_bone(BoneData::new("root", None).with_pos(10.0, 20.0));
        let hand = skel.add_bone(
            BoneData::new("hand", Some(root))
                .with_pos(30.0, 0.0)
                .with_rotation(90.0),
        );
        skel.add_slot(SlotData::new("muzzle", hand));
        skel.default_skin.insert(
            "muzzle",
            Attachment::Point(PointAttachment::new("muzzle", 10.0, 0.0, 30.0)),
        );
        skel.compute_bind_poses();

        let mut pose = SkeletonPose::from_data(&skel);
        pose.update_world_transforms(&skel);
        let pts = skel.compute_world_points(&pose);
        assert_eq!(pts.len(), 1);
        // root(10,20) + hand(30,0) = (40,20); local (10,0) rotated 90° -> (0,10) => world (40,30)!
        assert!(pts[0].position.distance(Vec2::new(40.0, 30.0)) < 1e-3, "pos={:?}", pts[0].position);
        // bone rot 90° + local point rot 30° = 120°
        assert!((pts[0].rotation - 120.0).abs() < 1e-2, "rot={}", pts[0].rotation);

        // Rotate hand by another +45° -> 135° total, point rot = 165°
        pose.bones[hand].rotation = 135.0;
        pose.update_world_transforms(&skel);
        let pts2 = skel.compute_world_points(&pose);
        let expected_p = Vec2::new(40.0, 20.0) + Vec2::from_angle(135.0 * DEG_TO_RAD) * 10.0;
        assert!(pts2[0].position.distance(expected_p) < 1e-3);
        assert!((pts2[0].rotation - 165.0).abs() < 1e-2, "rot2={}", pts2[0].rotation);
    }
}
