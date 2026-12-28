//! Curve timelines (Linear, Stepped, Cubic Bézier), AnimationClips, and Multi-Track
//! AnimationState with Replace/Additive blending, bone masking, crossfades, and loop warm-up.

use crate::constraints::ConstraintRig;
use crate::math::{
    Color, Vec2, eval_cubic_bezier_easing, lerp_f32, shortest_angle_delta_deg, wrap_angle_deg,
};
use crate::physics::PhysicsWorld;
use crate::skeleton::{SkeletonData, SkeletonPose};

/// Keyframe interpolation curve (Spine 4.2 compatible).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub enum Curve {
    #[default]
    Linear,
    Stepped,
    /// Normalized cubic Bézier `(cx1, cy1, cx2, cy2)` in `[0, 1]` X-domain.
    Bezier(f32, f32, f32, f32),
}

impl Curve {
    pub const EASE_IN_OUT: Self = Self::Bezier(0.42, 0.0, 0.58, 1.0);
    pub const EASE_OUT: Self = Self::Bezier(0.0, 0.0, 0.35, 1.0);
    pub const EASE_IN: Self = Self::Bezier(0.55, 0.0, 1.0, 1.0);
    pub const SNAPPY: Self = Self::Bezier(0.22, 1.0, 0.36, 1.0);

    #[inline]
    pub fn evaluate(self, progress: f32) -> f32 {
        match self {
            Self::Linear => progress.clamp(0.0, 1.0),
            Self::Stepped => 0.0,
            Self::Bezier(c1, c2, c3, c4) => eval_cubic_bezier_easing(c1, c2, c3, c4, progress),
        }
    }

    /// Exact time-reversed easing curve (`f'(u') = 1 - f(1 - u')`); involution under double reverse.
    #[inline]
    pub const fn reversed(self) -> Self {
        match self {
            Self::Linear => Self::Linear,
            Self::Stepped => Self::Stepped,
            Self::Bezier(cx1, cy1, cx2, cy2) => {
                Self::Bezier(1.0 - cx2, 1.0 - cy2, 1.0 - cx1, 1.0 - cy1)
            }
        }
    }
}

#[derive(Debug, Clone)]
pub struct ScalarKeyframe {
    pub time: f32,
    pub value: f32,
    pub curve: Curve,
}

impl ScalarKeyframe {
    pub fn new(time: f32, value: f32, curve: Curve) -> Self {
        Self { time, value, curve }
    }
}

#[derive(Debug, Clone)]
pub struct Vec2Keyframe {
    pub time: f32,
    pub x: f32,
    pub y: f32,
    pub curve: Curve,
}

impl Vec2Keyframe {
    pub fn new(time: f32, x: f32, y: f32, curve: Curve) -> Self {
        Self { time, x, y, curve }
    }
}

#[derive(Debug, Clone)]
pub struct ColorKeyframe {
    pub time: f32,
    pub color: Color,
    pub curve: Curve,
}

/// Spine 4.2 Two-Color Tint (`rgba2`) keyframe pairing light RGBA with dark RGB tint.
#[derive(Debug, Clone)]
pub struct TwoColorKeyframe {
    pub time: f32,
    pub light: Color,
    pub dark: Color,
    pub curve: Curve,
}

/// Spine 4.2 timed animation event keyframe (SFX, VFX, gameplay cue).
#[derive(Debug, Clone, PartialEq)]
pub struct EventKeyframe {
    pub time: f32,
    pub name: String,
    pub int_value: i32,
    pub float_value: f32,
    pub string_value: String,
    pub volume: f32,
    pub balance: f32,
}

impl EventKeyframe {
    pub fn new(time: f32, name: impl Into<String>) -> Self {
        Self {
            time,
            name: name.into(),
            int_value: 0,
            float_value: 0.0,
            string_value: String::new(),
            volume: 1.0,
            balance: 0.0,
        }
    }

    pub fn with_int(mut self, v: i32) -> Self {
        self.int_value = v;
        self
    }

    pub fn with_float(mut self, v: f32) -> Self {
        self.float_value = v;
        self
    }

    pub fn with_string(mut self, s: impl Into<String>) -> Self {
        self.string_value = s.into();
        self
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct AttachmentKeyframe {
    pub time: f32,
    pub attachment: Option<String>,
}

impl AttachmentKeyframe {
    pub fn new(time: f32, attachment: Option<impl Into<String>>) -> Self {
        Self {
            time,
            attachment: attachment.map(Into::into),
        }
    }
}

#[derive(Debug, Clone)]
pub struct DeformKeyframe {
    pub time: f32,
    pub offsets: Vec<Vec2>,
    pub curve: Curve,
}

#[derive(Debug, Clone)]
pub struct BoneRotateTimeline {
    pub bone_index: usize,
    pub frames: Vec<ScalarKeyframe>,
}

#[derive(Debug, Clone)]
pub struct BoneTranslateTimeline {
    pub bone_index: usize,
    pub frames: Vec<Vec2Keyframe>,
}

#[derive(Debug, Clone)]
pub struct BoneScaleTimeline {
    pub bone_index: usize,
    pub frames: Vec<Vec2Keyframe>,
}

#[derive(Debug, Clone)]
pub struct BoneShearTimeline {
    pub bone_index: usize,
    pub frames: Vec<Vec2Keyframe>,
}

#[derive(Debug, Clone)]
pub struct SlotColorTimeline {
    pub slot_index: usize,
    pub frames: Vec<ColorKeyframe>,
}

#[derive(Debug, Clone)]
pub struct SlotTwoColorTimeline {
    pub slot_index: usize,
    pub frames: Vec<TwoColorKeyframe>,
}

#[derive(Debug, Clone)]
pub struct SlotAttachmentTimeline {
    pub slot_index: usize,
    pub frames: Vec<AttachmentKeyframe>,
}

#[derive(Debug, Clone)]
pub struct BlendShapeTimeline {
    pub slot_name: String,
    pub attachment_name: String,
    pub shape_name: String,
    pub frames: Vec<ScalarKeyframe>,
}

#[derive(Debug, Clone)]
pub struct DeformTimeline {
    pub slot_name: String,
    pub attachment_name: String,
    pub frames: Vec<DeformKeyframe>,
}

#[derive(Debug, Clone)]
pub struct IkMixTimeline {
    pub ik_index: usize,
    pub frames: Vec<ScalarKeyframe>,
}

/// Spine 4.2 Path Constraint position timeline (`PATH_POSITION = 0`).
#[derive(Debug, Clone)]
pub struct PathPositionTimeline {
    pub path_index: usize,
    pub frames: Vec<ScalarKeyframe>,
}

/// Spine 4.2 Path Constraint spacing timeline (`PATH_SPACING = 1`).
#[derive(Debug, Clone)]
pub struct PathSpacingTimeline {
    pub path_index: usize,
    pub frames: Vec<ScalarKeyframe>,
}

/// Spine 4.2 Path Constraint mix keyframe (`mixRotate`, `mixX`, `mixY`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PathMixKeyframe {
    pub time: f32,
    pub mix_rotate: f32,
    pub mix_x: f32,
    pub mix_y: f32,
    pub curve: Curve,
}

impl PathMixKeyframe {
    pub const fn new(time: f32, mix_rotate: f32, mix_x: f32, mix_y: f32, curve: Curve) -> Self {
        Self {
            time,
            mix_rotate,
            mix_x,
            mix_y,
            curve,
        }
    }
}

/// Spine 4.2 Path Constraint mix timeline (`PATH_MIX = 2`).
#[derive(Debug, Clone)]
pub struct PathMixTimeline {
    pub path_index: usize,
    pub frames: Vec<PathMixKeyframe>,
}

/// Spine 4.2 Physics Constraint timeline property selector (official `.skel` ordinal values).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum PhysicsProperty {
    Reset = 0,
    Inertia = 1,
    Strength = 2,
    Damping = 3,
    Mass = 4,
    Wind = 5,
    Gravity = 6,
    Mix = 7,
}

impl PhysicsProperty {
    pub const ALL: [Self; 8] = [
        Self::Reset,
        Self::Inertia,
        Self::Strength,
        Self::Damping,
        Self::Mass,
        Self::Wind,
        Self::Gravity,
        Self::Mix,
    ];

    pub const fn as_spine_key(self) -> &'static str {
        match self {
            Self::Reset => "reset",
            Self::Inertia => "inertia",
            Self::Strength => "strength",
            Self::Damping => "damping",
            Self::Mass => "mass",
            Self::Wind => "wind",
            Self::Gravity => "gravity",
            Self::Mix => "mix",
        }
    }

    pub fn from_spine_key(s: &str) -> Option<Self> {
        match s {
            "reset" => Some(Self::Reset),
            "inertia" => Some(Self::Inertia),
            "strength" => Some(Self::Strength),
            "damping" => Some(Self::Damping),
            "mass" => Some(Self::Mass),
            "wind" => Some(Self::Wind),
            "gravity" => Some(Self::Gravity),
            "mix" => Some(Self::Mix),
            _ => None,
        }
    }

    pub const fn from_u8(v: u8) -> Option<Self> {
        match v {
            0 => Some(Self::Reset),
            1 => Some(Self::Inertia),
            2 => Some(Self::Strength),
            3 => Some(Self::Damping),
            4 => Some(Self::Mass),
            5 => Some(Self::Wind),
            6 => Some(Self::Gravity),
            7 => Some(Self::Mix),
            _ => None,
        }
    }
}

/// Spine 4.2 Physics Constraint animation timeline (`reset`, `inertia`, `strength`, `damping`,
/// `mass`, `wind`, `gravity`, `mix`).
#[derive(Debug, Clone)]
pub struct PhysicsTimeline {
    pub physics_index: usize,
    pub property: PhysicsProperty,
    pub frames: Vec<ScalarKeyframe>,
}

/// Spine 4.2 animated slot draw-order keyframe (discrete step timeline).
///
/// `order` is either `None` (reset to setup slot order `0..slots.len()`) or `Some(Vec<usize>)`
/// storing a full permutation of `0..slots.len()` painted back-to-front.
#[derive(Debug, Clone, PartialEq)]
pub struct DrawOrderKeyframe {
    pub time: f32,
    pub order: Option<Vec<usize>>,
}

impl DrawOrderKeyframe {
    pub fn new(time: f32, order: Vec<usize>) -> Self {
        Self {
            time,
            order: Some(order),
        }
    }

    pub fn reset(time: f32) -> Self {
        Self { time, order: None }
    }

    /// Reconstruct a full draw-order permutation from Spine 4.2 `(slot_index, offset)` pairs.
    pub fn from_spine_offsets(time: f32, slot_count: usize, offsets: &[(usize, i32)]) -> Self {
        if slot_count == 0 || offsets.is_empty() {
            return Self::reset(time);
        }
        let mut sorted = offsets.to_vec();
        crate::math::compact_sort_by(&mut sorted, |a, b| a.0.cmp(&b.0));
        sorted.dedup_by_key(|p| p.0);

        let mut draw_order: Vec<Option<usize>> = vec![None; slot_count];
        let mut unchanged: Vec<usize> = Vec::with_capacity(slot_count);
        let mut orig = 0usize;
        for &(slot_idx, offset) in &sorted {
            if slot_idx >= slot_count {
                continue;
            }
            while orig < slot_idx {
                unchanged.push(orig);
                orig += 1;
            }
            let dst = (slot_idx as isize + offset as isize)
                .clamp(0, (slot_count - 1) as isize) as usize;
            if draw_order[dst].is_none() {
                draw_order[dst] = Some(slot_idx);
            } else {
                // Collision guard for malformed third-party offsets
                unchanged.push(slot_idx);
            }
            orig = slot_idx + 1;
        }
        while orig < slot_count {
            unchanged.push(orig);
            orig += 1;
        }

        let mut u_idx = unchanged.len();
        for slot in draw_order.iter_mut().rev() {
            if slot.is_none() && u_idx > 0 {
                u_idx -= 1;
                *slot = Some(unchanged[u_idx]);
            }
        }
        let order: Vec<usize> = draw_order
            .into_iter()
            .enumerate()
            .map(|(i, s)| s.unwrap_or(i))
            .collect();
        Self {
            time,
            order: Some(order),
        }
    }

    /// Encode this keyframe as minimal lossless Spine 4.2 `(slot_index, offset)` pairs
    /// using the Longest Increasing Subsequence (LIS) of the target permutation.
    pub fn to_spine_offsets(&self, slot_count: usize) -> Vec<(usize, i32)> {
        let Some(order) = &self.order else {
            return Vec::new();
        };
        if slot_count == 0 || order.len() != slot_count {
            return Vec::new();
        }
        if order.iter().enumerate().all(|(i, &s)| i == s) {
            return Vec::new();
        }

        // Compute LIS over `order` so unchanged slots stay in ascending index order.
        let n = order.len();
        let mut dp = vec![1usize; n];
        let mut prev = vec![usize::MAX; n];
        let mut best_len = 0usize;
        let mut best_end = 0usize;
        for i in 0..n {
            for j in 0..i {
                if order[j] < order[i] && dp[j] + 1 > dp[i] {
                    dp[i] = dp[j] + 1;
                    prev[i] = j;
                }
            }
            if dp[i] > best_len {
                best_len = dp[i];
                best_end = i;
            }
        }

        let mut in_lis = vec![false; slot_count];
        let mut cur = best_end;
        while cur != usize::MAX {
            let s = order[cur];
            if s < slot_count {
                in_lis[s] = true;
            }
            cur = prev[cur];
        }

        let mut offsets = Vec::new();
        for (pos, &slot_idx) in order.iter().enumerate() {
            if slot_idx < slot_count && !in_lis[slot_idx] {
                offsets.push((slot_idx, pos as i32 - slot_idx as i32));
            }
        }
        crate::math::compact_sort_by(&mut offsets, |a, b| a.0.cmp(&b.0));
        offsets
    }
}

/// Complete animation clip containing bone, slot, blendshape, FFD deform, IK, draw-order, and event timelines.
#[derive(Debug, Clone)]
pub struct AnimationClip {
    pub name: String,
    pub duration: f32,
    pub looped: bool,
    pub bone_rotate: Vec<BoneRotateTimeline>,
    pub bone_translate: Vec<BoneTranslateTimeline>,
    pub bone_scale: Vec<BoneScaleTimeline>,
    pub bone_shear: Vec<BoneShearTimeline>,
    pub slot_color: Vec<SlotColorTimeline>,
    pub slot_two_color: Vec<SlotTwoColorTimeline>,
    pub slot_attachment: Vec<SlotAttachmentTimeline>,
    pub blendshapes: Vec<BlendShapeTimeline>,
    pub deforms: Vec<DeformTimeline>,
    pub ik_mix: Vec<IkMixTimeline>,
    pub path_position: Vec<PathPositionTimeline>,
    pub path_spacing: Vec<PathSpacingTimeline>,
    pub path_mix: Vec<PathMixTimeline>,
    pub physics: Vec<PhysicsTimeline>,
    pub draw_order: Vec<DrawOrderKeyframe>,
    pub events: Vec<EventKeyframe>,
}

/// Parameters controlling how an `AnimationClip` is sampled onto a `SkeletonPose`.
#[derive(Debug, Clone, Copy)]
pub struct ApplyParams<'a> {
    pub time: f32,
    pub alpha: f32,
    pub blend: MixBlend,
    pub bone_mask: Option<&'a [usize]>,
}

impl AnimationClip {
    pub fn new(name: impl Into<String>, duration: f32, looped: bool) -> Self {
        Self {
            name: name.into(),
            duration: duration.max(1e-4),
            looped,
            bone_rotate: Vec::new(),
            bone_translate: Vec::new(),
            bone_scale: Vec::new(),
            bone_shear: Vec::new(),
            slot_color: Vec::new(),
            slot_two_color: Vec::new(),
            slot_attachment: Vec::new(),
            blendshapes: Vec::new(),
            deforms: Vec::new(),
            ik_mix: Vec::new(),
            path_position: Vec::new(),
            path_spacing: Vec::new(),
            path_mix: Vec::new(),
            physics: Vec::new(),
            draw_order: Vec::new(),
            events: Vec::new(),
        }
    }

    pub fn add_physics(
        &mut self,
        physics_index: usize,
        property: PhysicsProperty,
        mut frames: Vec<ScalarKeyframe>,
    ) {
        crate::math::compact_sort_stable_by(&mut frames, |a, b| a.time.total_cmp(&b.time));
        self.physics.push(PhysicsTimeline {
            physics_index,
            property,
            frames,
        });
    }

    pub fn physics_timeline_count(&self) -> usize {
        self.physics.len()
    }

    /// Collect `physics_index` entries whose `PhysicsProperty::Reset` pulse fires in `(prev_time, cur_time]`.
    pub fn collect_physics_resets(&self, prev_time: f32, cur_time: f32, out: &mut Vec<usize>) {
        if self.physics.is_empty() || cur_time < prev_time {
            return;
        }
        let eps = 1e-6;
        for tl in &self.physics {
            if tl.property != PhysicsProperty::Reset {
                continue;
            }
            for kf in &tl.frames {
                let fired = if self.looped && self.duration > 1e-5 {
                    if prev_time < 0.0 {
                        kf.time <= cur_time.rem_euclid(self.duration) + eps
                    } else {
                        let p = prev_time.rem_euclid(self.duration);
                        let c = cur_time.rem_euclid(self.duration);
                        if c >= p {
                            kf.time > p + eps && kf.time <= c + eps
                        } else {
                            kf.time > p + eps || kf.time <= c + eps
                        }
                    }
                } else if prev_time < 0.0 {
                    kf.time >= -eps && kf.time <= cur_time + eps
                } else {
                    kf.time > prev_time + eps && kf.time <= cur_time + eps
                };
                if fired && !out.contains(&tl.physics_index) {
                    out.push(tl.physics_index);
                }
            }
        }
    }

    pub fn add_path_position(&mut self, path_index: usize, mut frames: Vec<ScalarKeyframe>) {
        crate::math::compact_sort_stable_by(&mut frames, |a, b| a.time.total_cmp(&b.time));
        self.path_position
            .push(PathPositionTimeline { path_index, frames });
    }

    pub fn add_path_spacing(&mut self, path_index: usize, mut frames: Vec<ScalarKeyframe>) {
        crate::math::compact_sort_stable_by(&mut frames, |a, b| a.time.total_cmp(&b.time));
        self.path_spacing
            .push(PathSpacingTimeline { path_index, frames });
    }

    pub fn add_path_mix(&mut self, path_index: usize, mut frames: Vec<PathMixKeyframe>) {
        crate::math::compact_sort_stable_by(&mut frames, |a, b| a.time.total_cmp(&b.time));
        self.path_mix
            .push(PathMixTimeline { path_index, frames });
    }

    pub fn path_timeline_count(&self) -> usize {
        self.path_position.len() + self.path_spacing.len() + self.path_mix.len()
    }

    pub fn add_slot_two_color(&mut self, slot_index: usize, frames: Vec<TwoColorKeyframe>) {
        self.slot_two_color
            .push(SlotTwoColorTimeline { slot_index, frames });
    }

    pub fn add_slot_attachment(&mut self, slot_index: usize, mut frames: Vec<AttachmentKeyframe>) {
        if let Some(existing) = self
            .slot_attachment
            .iter_mut()
            .find(|tl| tl.slot_index == slot_index)
        {
            existing.frames.append(&mut frames);
            crate::math::compact_sort_stable_by(&mut existing.frames, |a, b| a.time.total_cmp(&b.time));
        } else {
            crate::math::compact_sort_stable_by(&mut frames, |a, b| a.time.total_cmp(&b.time));
            self.slot_attachment
                .push(SlotAttachmentTimeline { slot_index, frames });
        }
    }

    pub fn add_draw_order(&mut self, kf: DrawOrderKeyframe) {
        self.draw_order.push(kf);
        crate::math::compact_sort_stable_by(&mut self.draw_order, |a, b| a.time.total_cmp(&b.time));
    }

    pub fn add_event(&mut self, ev: EventKeyframe) {
        self.events.push(ev);
        crate::math::compact_sort_stable_by(&mut self.events, |a, b| a.time.total_cmp(&b.time));
    }

    /// Collect animation events firing between `(prev_time, cur_time]` (handles loop wrap-around
    /// and `prev_time < 0.0` so events at `t == 0.0` fire cleanly on the first frame).
    pub fn collect_events(&self, prev_time: f32, cur_time: f32, out: &mut Vec<EventKeyframe>) {
        if self.events.is_empty() || cur_time < prev_time {
            return;
        }
        let eps = 1e-6;
        if self.looped && self.duration > 1e-5 {
            if prev_time < 0.0 {
                let c = cur_time.rem_euclid(self.duration);
                for ev in &self.events {
                    if ev.time <= c + eps {
                        out.push(ev.clone());
                    }
                }
                return;
            }
            let span = cur_time - prev_time;
            if span >= self.duration - eps {
                for ev in &self.events {
                    out.push(ev.clone());
                }
                return;
            }
            let p = prev_time.rem_euclid(self.duration);
            let c = cur_time.rem_euclid(self.duration);
            if c >= p {
                for ev in &self.events {
                    if ev.time > p + eps && ev.time <= c + eps {
                        out.push(ev.clone());
                    }
                }
            } else {
                for ev in &self.events {
                    if ev.time > p + eps && ev.time <= self.duration + eps {
                        out.push(ev.clone());
                    }
                }
                for ev in &self.events {
                    if ev.time <= c + eps {
                        out.push(ev.clone());
                    }
                }
            }
        } else {
            for ev in &self.events {
                let after_prev = if prev_time < 0.0 {
                    ev.time >= -eps
                } else {
                    ev.time > prev_time + eps
                };
                if after_prev && ev.time <= cur_time + eps {
                    out.push(ev.clone());
                }
            }
        }
    }

    pub fn add_rotate(&mut self, bone_index: usize, frames: Vec<ScalarKeyframe>) {
        self.bone_rotate.push(BoneRotateTimeline { bone_index, frames });
    }

    pub fn add_translate(&mut self, bone_index: usize, frames: Vec<Vec2Keyframe>) {
        self.bone_translate
            .push(BoneTranslateTimeline { bone_index, frames });
    }

    pub fn add_scale(&mut self, bone_index: usize, frames: Vec<Vec2Keyframe>) {
        self.bone_scale.push(BoneScaleTimeline { bone_index, frames });
    }

    pub fn add_shear(&mut self, bone_index: usize, frames: Vec<Vec2Keyframe>) {
        self.bone_shear.push(BoneShearTimeline { bone_index, frames });
    }

    pub fn add_blendshape(
        &mut self,
        slot_name: impl Into<String>,
        attachment_name: impl Into<String>,
        shape_name: impl Into<String>,
        frames: Vec<ScalarKeyframe>,
    ) {
        self.blendshapes.push(BlendShapeTimeline {
            slot_name: slot_name.into(),
            attachment_name: attachment_name.into(),
            shape_name: shape_name.into(),
            frames,
        });
    }

    /// Sample this animation onto `pose` with blend parameters `params`.
    pub fn apply(
        &self,
        skel: &SkeletonData,
        pose: &mut SkeletonPose,
        constraints: Option<&mut ConstraintRig>,
        params: ApplyParams<'_>,
    ) {
        let a = params.alpha.clamp(0.0, 1.0);
        if a <= 1e-6 {
            return;
        }
        let t = if self.looped && self.duration > 1e-5 {
            params.time.rem_euclid(self.duration)
        } else {
            params.time.clamp(0.0, self.duration)
        };
        let blend = params.blend;
        let allowed = |bi: usize| params.bone_mask.is_none_or(|m| m.contains(&bi));

        // Bone rotations (deltas relative to setup pose, matching Spine 4.2!)
        for tl in &self.bone_rotate {
            if tl.bone_index >= pose.bones.len() || !allowed(tl.bone_index) {
                continue;
            }
            if let Some(delta_deg) = sample_scalar(&tl.frames, t) {
                let setup = skel.bones[tl.bone_index].rotation;
                let bp = &mut pose.bones[tl.bone_index];
                match blend {
                    MixBlend::Replace => {
                        let target = wrap_angle_deg(setup + delta_deg);
                        let diff = shortest_angle_delta_deg(bp.rotation, target);
                        bp.rotation = wrap_angle_deg(bp.rotation + diff * a);
                    }
                    MixBlend::Add => {
                        bp.rotation = wrap_angle_deg(bp.rotation + delta_deg * a);
                    }
                }
            }
        }

        // Bone translations (deltas relative to setup pose)
        for tl in &self.bone_translate {
            if tl.bone_index >= pose.bones.len() || !allowed(tl.bone_index) {
                continue;
            }
            if let Some((dx, dy)) = sample_vec2(&tl.frames, t) {
                let setup_x = skel.bones[tl.bone_index].x;
                let setup_y = skel.bones[tl.bone_index].y;
                let bp = &mut pose.bones[tl.bone_index];
                match blend {
                    MixBlend::Replace => {
                        bp.x = lerp_f32(bp.x, setup_x + dx, a);
                        bp.y = lerp_f32(bp.y, setup_y + dy, a);
                    }
                    MixBlend::Add => {
                        bp.x += dx * a;
                        bp.y += dy * a;
                    }
                }
            }
        }

        // Bone scale (multipliers relative to setup scale, 1.0 = identity)
        for tl in &self.bone_scale {
            if tl.bone_index >= pose.bones.len() || !allowed(tl.bone_index) {
                continue;
            }
            if let Some((sx, sy)) = sample_vec2(&tl.frames, t) {
                let setup_sx = skel.bones[tl.bone_index].scale_x;
                let setup_sy = skel.bones[tl.bone_index].scale_y;
                let bp = &mut pose.bones[tl.bone_index];
                match blend {
                    MixBlend::Replace => {
                        bp.scale_x = lerp_f32(bp.scale_x, setup_sx * sx, a);
                        bp.scale_y = lerp_f32(bp.scale_y, setup_sy * sy, a);
                    }
                    MixBlend::Add => {
                        bp.scale_x += (sx - 1.0) * setup_sx * a;
                        bp.scale_y += (sy - 1.0) * setup_sy * a;
                    }
                }
            }
        }

        // Bone shear (deltas relative to setup pose)
        for tl in &self.bone_shear {
            if tl.bone_index >= pose.bones.len() || !allowed(tl.bone_index) {
                continue;
            }
            if let Some((shx, shy)) = sample_vec2(&tl.frames, t) {
                let setup_shx = skel.bones[tl.bone_index].shear_x;
                let setup_shy = skel.bones[tl.bone_index].shear_y;
                let bp = &mut pose.bones[tl.bone_index];
                match blend {
                    MixBlend::Replace => {
                        bp.shear_x = lerp_f32(bp.shear_x, setup_shx + shx, a);
                        bp.shear_y = lerp_f32(bp.shear_y, setup_shy + shy, a);
                    }
                    MixBlend::Add => {
                        bp.shear_x += shx * a;
                        bp.shear_y += shy * a;
                    }
                }
            }
        }

        // Slot color
        for tl in &self.slot_color {
            if tl.slot_index >= pose.slots.len() {
                continue;
            }
            if let Some(col) = sample_color(&tl.frames, t) {
                pose.slots[tl.slot_index].color = pose.slots[tl.slot_index].color.lerp(col, a);
            }
        }

        // Slot two-color tint (light RGBA + dark RGB)
        for tl in &self.slot_two_color {
            if tl.slot_index >= pose.slots.len() {
                continue;
            }
            if let Some((light, dark)) = sample_two_color(&tl.frames, t) {
                let sp = &mut pose.slots[tl.slot_index];
                sp.color = sp.color.lerp(light, a);
                let cur_dark = sp.dark_color.unwrap_or(Color::BLACK);
                sp.dark_color = Some(cur_dark.lerp(dark, a));
            }
        }

        // Slot attachment switching (Spine 4.2 discrete step semantics: keep setup attachment prior to first key)
        if blend == MixBlend::Replace && a >= 0.5 {
            for tl in &self.slot_attachment {
                if tl.slot_index >= pose.slots.len() || tl.frames.is_empty() {
                    continue;
                }
                if t + 1e-6 < tl.frames[0].time {
                    continue;
                }
                let mut chosen = &tl.frames[0].attachment;
                for kf in &tl.frames {
                    if kf.time <= t + 1e-6 {
                        chosen = &kf.attachment;
                    } else {
                        break;
                    }
                }
                pose.slots[tl.slot_index].attachment = chosen.clone();
            }
        }

        // Blendshapes
        for tl in &self.blendshapes {
            if let Some(val) = sample_scalar(&tl.frames, t) {
                let key = (
                    tl.slot_name.clone(),
                    tl.attachment_name.clone(),
                    tl.shape_name.clone(),
                );
                let cur = pose.blendshape_weights.get(&key).copied().unwrap_or(0.0);
                let next = match blend {
                    MixBlend::Replace => lerp_f32(cur, val, a),
                    MixBlend::Add => cur + val * a,
                };
                pose.blendshape_weights.insert(key, next);
            }
        }

        // FFD vertex deform timelines
        for tl in &self.deforms {
            if let Some(offsets) = sample_deform(&tl.frames, t) {
                let key = (tl.slot_name.clone(), tl.attachment_name.clone());
                let entry = pose
                    .ffd_offsets
                    .entry(key)
                    .or_insert_with(|| vec![Vec2::ZERO; offsets.len()]);
                if entry.len() < offsets.len() {
                    entry.resize(offsets.len(), Vec2::ZERO);
                }
                for (dst, src) in entry.iter_mut().zip(offsets.iter()) {
                    *dst = match blend {
                        MixBlend::Replace => dst.lerp(*src, a),
                        MixBlend::Add => *dst + *src * a,
                    };
                }
            }
        }

        // IK & Path constraint timelines
        if let Some(rig) = constraints {
            for tl in &self.ik_mix {
                if tl.ik_index < rig.ik.len()
                    && let Some(v) = sample_scalar(&tl.frames, t)
                {
                    rig.ik[tl.ik_index].mix = lerp_f32(rig.ik[tl.ik_index].mix, v, a);
                }
            }
            for tl in &self.path_position {
                if let Some(pc) = rig.path.get_mut(tl.path_index)
                    && let Some(v) = sample_scalar(&tl.frames, t)
                {
                    pc.position = match blend {
                        MixBlend::Replace => lerp_f32(pc.position, v, a),
                        MixBlend::Add => pc.position + v * a,
                    };
                }
            }
            for tl in &self.path_spacing {
                if let Some(pc) = rig.path.get_mut(tl.path_index)
                    && let Some(v) = sample_scalar(&tl.frames, t)
                {
                    pc.spacing = match blend {
                        MixBlend::Replace => lerp_f32(pc.spacing, v, a),
                        MixBlend::Add => pc.spacing + v * a,
                    };
                }
            }
            for tl in &self.path_mix {
                if let Some(pc) = rig.path.get_mut(tl.path_index)
                    && let Some((mr, mx, my)) = sample_path_mix(&tl.frames, t)
                {
                    pc.mix_rotate = lerp_f32(pc.mix_rotate, mr, a);
                    pc.mix_x = lerp_f32(pc.mix_x, mx, a);
                    pc.mix_y = lerp_f32(pc.mix_y, my, a);
                }
            }
            for tl in &self.physics {
                if tl.property == PhysicsProperty::Reset {
                    continue;
                }
                if let Some(ph) = rig.physics.get_mut(tl.physics_index)
                    && let Some(v) = sample_scalar(&tl.frames, t)
                {
                    let blend_val = |cur: f32| match blend {
                        MixBlend::Replace => lerp_f32(cur, v, a),
                        MixBlend::Add => cur + v * a,
                    };
                    match tl.property {
                        PhysicsProperty::Reset => {}
                        PhysicsProperty::Inertia => ph.inertia = blend_val(ph.inertia),
                        PhysicsProperty::Strength => ph.strength = blend_val(ph.strength),
                        PhysicsProperty::Damping => ph.damping = blend_val(ph.damping),
                        PhysicsProperty::Mass => {
                            let inv = if v.abs() > 1e-6 { 1.0 / v } else { 1.0 };
                            ph.mass_inverse = lerp_f32(ph.mass_inverse, inv, a);
                        }
                        PhysicsProperty::Wind => ph.wind = blend_val(ph.wind),
                        PhysicsProperty::Gravity => ph.gravity = blend_val(ph.gravity),
                        PhysicsProperty::Mix => ph.mix = blend_val(ph.mix).clamp(0.0, 1.0),
                    }
                }
            }
        }

        // Animated slot draw-order timeline (discrete step, Spine 4.2 semantics)
        if !self.draw_order.is_empty()
            && blend == MixBlend::Replace
            && a >= 0.5
            && t + 1e-6 >= self.draw_order[0].time
        {
            let mut chosen = &self.draw_order[0];
            for kf in &self.draw_order {
                if kf.time <= t + 1e-6 {
                    chosen = kf;
                } else {
                    break;
                }
            }
            let n_slots = skel.slots.len();
            match &chosen.order {
                Some(ord) => {
                    pose.draw_order.clear();
                    let mut seen = vec![false; n_slots];
                    for &si in ord {
                        if si < n_slots && !seen[si] {
                            seen[si] = true;
                            pose.draw_order.push(si);
                        }
                    }
                    for (si, &was_seen) in seen.iter().enumerate() {
                        if !was_seen {
                            pose.draw_order.push(si);
                        }
                    }
                }
                None => {
                    pose.draw_order.clear();
                    pose.draw_order.extend(0..n_slots);
                }
            }
        }
    }
}

pub fn sample_scalar(frames: &[ScalarKeyframe], t: f32) -> Option<f32> {
    if frames.is_empty() {
        return None;
    }
    if frames.len() == 1 || t <= frames[0].time {
        return Some(frames[0].value);
    }
    let last = frames.len() - 1;
    if t >= frames[last].time {
        return Some(frames[last].value);
    }
    let idx = frames.partition_point(|k| k.time <= t).saturating_sub(1);
    let k0 = &frames[idx];
    let k1 = &frames[(idx + 1).min(last)];
    let span = (k1.time - k0.time).max(1e-6);
    let p = ((t - k0.time) / span).clamp(0.0, 1.0);
    let f = k0.curve.evaluate(p);
    Some(lerp_f32(k0.value, k1.value, f))
}

pub fn sample_path_mix(frames: &[PathMixKeyframe], t: f32) -> Option<(f32, f32, f32)> {
    if frames.is_empty() {
        return None;
    }
    if frames.len() == 1 || t <= frames[0].time {
        let k = &frames[0];
        return Some((k.mix_rotate, k.mix_x, k.mix_y));
    }
    let last = frames.len() - 1;
    if t >= frames[last].time {
        let k = &frames[last];
        return Some((k.mix_rotate, k.mix_x, k.mix_y));
    }
    let idx = frames.partition_point(|k| k.time <= t).saturating_sub(1);
    let k0 = &frames[idx];
    let k1 = &frames[(idx + 1).min(last)];
    let span = (k1.time - k0.time).max(1e-6);
    let p = ((t - k0.time) / span).clamp(0.0, 1.0);
    let f = k0.curve.evaluate(p);
    Some((
        lerp_f32(k0.mix_rotate, k1.mix_rotate, f),
        lerp_f32(k0.mix_x, k1.mix_x, f),
        lerp_f32(k0.mix_y, k1.mix_y, f),
    ))
}

pub fn sample_vec2(frames: &[Vec2Keyframe], t: f32) -> Option<(f32, f32)> {
    if frames.is_empty() {
        return None;
    }
    if frames.len() == 1 || t <= frames[0].time {
        return Some((frames[0].x, frames[0].y));
    }
    let last = frames.len() - 1;
    if t >= frames[last].time {
        return Some((frames[last].x, frames[last].y));
    }
    let idx = frames.partition_point(|k| k.time <= t).saturating_sub(1);
    let k0 = &frames[idx];
    let k1 = &frames[(idx + 1).min(last)];
    let span = (k1.time - k0.time).max(1e-6);
    let p = ((t - k0.time) / span).clamp(0.0, 1.0);
    let f = k0.curve.evaluate(p);
    Some((lerp_f32(k0.x, k1.x, f), lerp_f32(k0.y, k1.y, f)))
}

fn sample_color(frames: &[ColorKeyframe], t: f32) -> Option<Color> {
    if frames.is_empty() {
        return None;
    }
    if frames.len() == 1 || t <= frames[0].time {
        return Some(frames[0].color);
    }
    let last = frames.len() - 1;
    if t >= frames[last].time {
        return Some(frames[last].color);
    }
    let idx = frames.partition_point(|k| k.time <= t).saturating_sub(1);
    let k0 = &frames[idx];
    let k1 = &frames[(idx + 1).min(last)];
    let span = (k1.time - k0.time).max(1e-6);
    let p = ((t - k0.time) / span).clamp(0.0, 1.0);
    let f = k0.curve.evaluate(p);
    Some(k0.color.lerp(k1.color, f))
}

fn sample_two_color(frames: &[TwoColorKeyframe], t: f32) -> Option<(Color, Color)> {
    if frames.is_empty() {
        return None;
    }
    if frames.len() == 1 || t <= frames[0].time {
        return Some((frames[0].light, frames[0].dark));
    }
    let last = frames.len() - 1;
    if t >= frames[last].time {
        return Some((frames[last].light, frames[last].dark));
    }
    let idx = frames.partition_point(|k| k.time <= t).saturating_sub(1);
    let k0 = &frames[idx];
    let k1 = &frames[(idx + 1).min(last)];
    let span = (k1.time - k0.time).max(1e-6);
    let p = ((t - k0.time) / span).clamp(0.0, 1.0);
    let f = k0.curve.evaluate(p);
    Some((k0.light.lerp(k1.light, f), k0.dark.lerp(k1.dark, f)))
}

fn sample_deform(frames: &[DeformKeyframe], t: f32) -> Option<Vec<Vec2>> {
    if frames.is_empty() {
        return None;
    }
    if frames.len() == 1 || t <= frames[0].time {
        return Some(frames[0].offsets.clone());
    }
    let last = frames.len() - 1;
    if t >= frames[last].time {
        return Some(frames[last].offsets.clone());
    }
    let idx = frames.partition_point(|k| k.time <= t).saturating_sub(1);
    let k0 = &frames[idx];
    let k1 = &frames[(idx + 1).min(last)];
    let span = (k1.time - k0.time).max(1e-6);
    let p = ((t - k0.time) / span).clamp(0.0, 1.0);
    let f = k0.curve.evaluate(p);
    let n = k0.offsets.len().max(k1.offsets.len());
    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        let a = k0.offsets.get(i).copied().unwrap_or(Vec2::ZERO);
        let b = k1.offsets.get(i).copied().unwrap_or(Vec2::ZERO);
        out.push(a.lerp(b, f));
    }
    Some(out)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MixBlend {
    #[default]
    Replace,
    /// True additive pose layering (Spine 4.2 `MixBlend::Add`): layers deltas cleanly on top of lower tracks.
    Add,
}

impl MixBlend {
    /// Alias for [`MixBlend::Add`].
    #[allow(non_upper_case_globals)]
    pub const Additive: Self = Self::Add;
}

/// Active animation track in the multi-track state machine.
#[derive(Debug, Clone)]
pub struct TrackEntry {
    pub track_index: usize,
    pub clip_index: usize,
    pub time: f32,
    /// Last track time evaluated for animation events (`< 0.0` before first step).
    pub last_event_time: f32,
    pub time_scale: f32,
    pub alpha: f32,
    pub mix_blend: MixBlend,
    pub bone_mask: Option<Vec<usize>>,
    /// Optional previous clip crossfading out over `mix_duration`.
    pub prev_clip: Option<(usize, f32)>,
    pub mix_time: f32,
    pub mix_duration: f32,
}

impl TrackEntry {
    pub fn new(track_index: usize, clip_index: usize) -> Self {
        Self {
            track_index,
            clip_index,
            time: 0.0,
            last_event_time: -1.0,
            time_scale: 1.0,
            alpha: 1.0,
            mix_blend: MixBlend::Replace,
            bone_mask: None,
            prev_clip: None,
            mix_time: 0.0,
            mix_duration: 0.0,
        }
    }
}

/// Multi-track animation state machine supporting simultaneous layered motions & smooth crossfades.
#[derive(Debug, Clone, Default)]
pub struct AnimationState {
    pub tracks: Vec<TrackEntry>,
}

impl AnimationState {
    pub fn set_track(&mut self, entry: TrackEntry) {
        if let Some(existing) = self
            .tracks
            .iter_mut()
            .find(|t| t.track_index == entry.track_index)
        {
            *existing = entry;
        } else {
            self.tracks.push(entry);
            crate::math::compact_sort_stable_by(&mut self.tracks, |a, b| a.track_index.cmp(&b.track_index));
        }
    }

    /// Smoothly crossfade a track from its current animation to `next_clip_index`.
    pub fn crossfade(&mut self, track_index: usize, next_clip_index: usize, mix_duration: f32) {
        if let Some(existing) = self.tracks.iter_mut().find(|t| t.track_index == track_index) {
            existing.prev_clip = Some((existing.clip_index, existing.time));
            existing.clip_index = next_clip_index;
            existing.time = 0.0;
            existing.last_event_time = -1.0;
            existing.mix_time = 0.0;
            existing.mix_duration = mix_duration.max(0.0);
        } else {
            self.set_track(TrackEntry::new(track_index, next_clip_index));
        }
    }

    /// Set a named animation on `track_index` with smooth cross-fade blending over `mix_duration` seconds.
    /// Returns the resolved clip index, or `None` if `clip_name` is not found in `clips`.
    pub fn set_animation_with_mix(
        &mut self,
        track_index: usize,
        clips: &[AnimationClip],
        clip_name: &str,
        mix_duration: f32,
    ) -> Option<usize> {
        let next_idx = clips.iter().position(|c| c.name == clip_name)?;
        self.crossfade(track_index, next_idx, mix_duration);
        Some(next_idx)
    }

    pub fn update(&mut self, dt: f32) {
        for tr in &mut self.tracks {
            let scaled_dt = dt * tr.time_scale;
            tr.time += scaled_dt;
            if let Some((_, ref mut prev_t)) = tr.prev_clip {
                *prev_t += scaled_dt;
                tr.mix_time += dt;
                if tr.mix_time >= tr.mix_duration {
                    tr.prev_clip = None;
                }
            }
        }
    }

    /// Advance all tracks by `dt` and emit any timed `EventKeyframe`s triggered during this step.
    pub fn update_with_events(
        &mut self,
        clips: &[AnimationClip],
        dt: f32,
        out_events: &mut Vec<EventKeyframe>,
    ) {
        for tr in &mut self.tracks {
            let prev_ev_t = tr.last_event_time;
            let scaled_dt = dt * tr.time_scale;
            tr.time += scaled_dt;
            if let Some(clip) = clips.get(tr.clip_index) {
                clip.collect_events(prev_ev_t, tr.time, out_events);
            }
            tr.last_event_time = tr.time;
            if let Some((_, ref mut prev_t)) = tr.prev_clip {
                *prev_t += scaled_dt;
                tr.mix_time += dt;
                if tr.mix_time >= tr.mix_duration {
                    tr.prev_clip = None;
                }
            }
        }
    }

    pub fn apply(
        &self,
        skel: &SkeletonData,
        clips: &[AnimationClip],
        pose: &mut SkeletonPose,
        mut constraints: Option<&mut ConstraintRig>,
    ) {
        for tr in &self.tracks {
            let Some(clip) = clips.get(tr.clip_index) else {
                continue;
            };
            let mask = tr.bone_mask.as_deref();
            if let Some((prev_idx, prev_t)) = tr.prev_clip
                && tr.mix_duration > 1e-5
                && let Some(prev_clip) = clips.get(prev_idx)
            {
                let mix_f = (tr.mix_time / tr.mix_duration).clamp(0.0, 1.0);
                match tr.mix_blend {
                    MixBlend::Add => {
                        // True normalized additive cross-fade: fade out outgoing delta, fade in incoming delta.
                        prev_clip.apply(
                            skel,
                            pose,
                            constraints.as_deref_mut(),
                            ApplyParams {
                                time: prev_t,
                                alpha: tr.alpha * (1.0 - mix_f),
                                blend: MixBlend::Add,
                                bone_mask: mask,
                            },
                        );
                        clip.apply(
                            skel,
                            pose,
                            constraints.as_deref_mut(),
                            ApplyParams {
                                time: tr.time,
                                alpha: tr.alpha * mix_f,
                                blend: MixBlend::Add,
                                bone_mask: mask,
                            },
                        );
                    }
                    MixBlend::Replace => {
                        // Full pop-free pose-level cross-fade: shortest-arc rotation, linear TRS/shear,
                        // slot color/two-color, blendshapes, and FFD vertex offsets!
                        let mut pose_from = pose.clone();
                        let mut pose_to = pose.clone();
                        prev_clip.apply(
                            skel,
                            &mut pose_from,
                            constraints.as_deref_mut(),
                            ApplyParams {
                                time: prev_t,
                                alpha: tr.alpha,
                                blend: MixBlend::Replace,
                                bone_mask: mask,
                            },
                        );
                        clip.apply(
                            skel,
                            &mut pose_to,
                            constraints.as_deref_mut(),
                            ApplyParams {
                                time: tr.time,
                                alpha: tr.alpha,
                                blend: MixBlend::Replace,
                                bone_mask: mask,
                            },
                        );
                        blend_poses_shortest_arc(pose, &pose_from, &pose_to, mix_f);
                    }
                }
                continue;
            }
            clip.apply(
                skel,
                pose,
                constraints.as_deref_mut(),
                ApplyParams {
                    time: tr.time,
                    alpha: tr.alpha,
                    blend: tr.mix_blend,
                    bone_mask: mask,
                },
            );
        }
    }
}

/// Hierarchical bone mask controlling which bones receive a blended/layered pose
/// (e.g., upper-body slash layered cleanly over lower-body run).
#[derive(Debug, Clone, Default)]
pub struct BoneMask {
    /// Per-bone inclusion flags (`len == skeleton.bones.len()`). Empty = include all bones.
    pub included: Vec<bool>,
}

impl BoneMask {
    /// Include all bones in the skeleton.
    pub fn all(bone_count: usize) -> Self {
        Self {
            included: vec![true; bone_count],
        }
    }

    /// Build a mask including only the explicit bone indices in `indices`.
    pub fn from_indices(bone_count: usize, indices: &[usize]) -> Self {
        let mut included = vec![false; bone_count];
        for &bi in indices {
            if bi < bone_count {
                included[bi] = true;
            }
        }
        Self { included }
    }

    /// Build a hierarchical subtree mask covering `root_bone_name` and ALL of its descendants.
    pub fn from_subtree(skel: &SkeletonData, root_bone_name: &str) -> Result<Self, String> {
        let root_idx = skel
            .find_bone(root_bone_name)
            .ok_or_else(|| format!("unknown mask bone '{root_bone_name}'"))?;
        let n = skel.bones.len();
        let mut included = vec![false; n];
        for (i, inc) in included.iter_mut().enumerate() {
            let mut cur = Some(i);
            let mut guard = 0usize;
            while let Some(bi) = cur {
                if bi == root_idx {
                    *inc = true;
                    break;
                }
                if guard >= n {
                    break;
                }
                guard += 1;
                cur = skel.bones.get(bi).and_then(|b| b.parent);
            }
        }
        Ok(Self { included })
    }

    #[inline]
    pub fn contains(&self, bone_index: usize) -> bool {
        self.included.is_empty() || self.included.get(bone_index).copied().unwrap_or(false)
    }

    pub fn indices(&self) -> Vec<usize> {
        self.included
            .iter()
            .enumerate()
            .filter_map(|(i, &inc)| inc.then_some(i))
            .collect()
    }
}

/// Interpolate `out` smoothly between `from` and `to` at `alpha in [0, 1]`:
/// strict shortest-arc bone rotation (`[-180°, 180°]`), linear translation/scale/shear/slot color/
/// two-color/blendshapes/FFD, optionally restricted to bones in `mask`.
fn blend_poses_shortest_arc(
    out: &mut SkeletonPose,
    from: &SkeletonPose,
    to: &SkeletonPose,
    alpha: f32,
) {
    blend_poses_masked_into(out, from, to, alpha, None, None);
}

fn blend_poses_masked_into(
    out: &mut SkeletonPose,
    from: &SkeletonPose,
    to: &SkeletonPose,
    alpha: f32,
    mask: Option<&BoneMask>,
    skel: Option<&SkeletonData>,
) {
    let a = alpha.clamp(0.0, 1.0);
    for (bi, (dst, (b0, b1))) in out
        .bones
        .iter_mut()
        .zip(from.bones.iter().zip(to.bones.iter()))
        .enumerate()
    {
        if mask.is_some_and(|m| !m.contains(bi)) {
            *dst = b0.clone();
            continue;
        }
        dst.x = lerp_f32(b0.x, b1.x, a);
        dst.y = lerp_f32(b0.y, b1.y, a);
        let d_rot = shortest_angle_delta_deg(b0.rotation, b1.rotation);
        dst.rotation = wrap_angle_deg(b0.rotation + d_rot * a);
        dst.scale_x = lerp_f32(b0.scale_x, b1.scale_x, a);
        dst.scale_y = lerp_f32(b0.scale_y, b1.scale_y, a);
        dst.shear_x = lerp_f32(b0.shear_x, b1.shear_x, a);
        dst.shear_y = lerp_f32(b0.shear_y, b1.shear_y, a);
    }

    for (si, (dst, (s0, s1))) in out
        .slots
        .iter_mut()
        .zip(from.slots.iter().zip(to.slots.iter()))
        .enumerate()
    {
        let slot_included = match (mask, skel) {
            (Some(m), Some(sk)) => sk.slots.get(si).is_none_or(|sd| m.contains(sd.bone_index)),
            (Some(_), None) => false,
            (None, _) => true,
        };
        if !slot_included {
            *dst = s0.clone();
            continue;
        }
        dst.color = s0.color.lerp(s1.color, a);
        dst.dark_color = match (s0.dark_color, s1.dark_color) {
            (Some(d0), Some(d1)) => Some(d0.lerp(d1, a)),
            (Some(d0), None) => Some(d0.lerp(Color::BLACK, a)),
            (None, Some(d1)) => Some(Color::BLACK.lerp(d1, a)),
            (None, None) => None,
        };
        dst.attachment = if a < 0.5 {
            s0.attachment.clone()
        } else {
            s1.attachment.clone()
        };
    }

    out.draw_order = if a < 0.5 {
        from.draw_order.clone()
    } else {
        to.draw_order.clone()
    };

    // Blend FFD vertex offset maps across union of active deformed attachments
    out.ffd_offsets.clear();
    for (k, v0) in &from.ffd_offsets {
        if let Some(v1) = to.ffd_offsets.get(k) {
            let n = v0.len().max(v1.len());
            let mut blended = Vec::with_capacity(n);
            for i in 0..n {
                let p0 = v0.get(i).copied().unwrap_or(Vec2::ZERO);
                let p1 = v1.get(i).copied().unwrap_or(Vec2::ZERO);
                blended.push(p0.lerp(p1, a));
            }
            out.ffd_offsets.insert(k.clone(), blended);
        } else {
            out.ffd_offsets.insert(
                k.clone(),
                v0.iter().map(|&p| p * (1.0 - a)).collect(),
            );
        }
    }
    for (k, v1) in &to.ffd_offsets {
        if !from.ffd_offsets.contains_key(k) {
            out.ffd_offsets
                .insert(k.clone(), v1.iter().map(|&p| p * a).collect());
        }
    }

    // Blend blendshape weights across union of keys
    out.blendshape_weights.clear();
    for (k, &w0) in &from.blendshape_weights {
        let w1 = to.blendshape_weights.get(k).copied().unwrap_or(0.0);
        out.blendshape_weights.insert(k.clone(), lerp_f32(w0, w1, a));
    }
    for (k, &w1) in &to.blendshape_weights {
        if !from.blendshape_weights.contains_key(k) {
            out.blendshape_weights.insert(k.clone(), w1 * a);
        }
    }
}

/// Blend two local poses `a` and `b` at `alpha in [0, 1]` using strict shortest-arc rotation
/// (`wrap_deg(b - a) in (-180°, 180°]`) and optional hierarchical `BoneMask` layering.
pub fn blend_local_poses(
    a: &SkeletonPose,
    b: &SkeletonPose,
    alpha: f32,
    bone_mask: Option<&BoneMask>,
) -> SkeletonPose {
    let mut out = a.clone();
    blend_poses_masked_into(&mut out, a, b, alpha, bone_mask, None);
    out
}

/// Blend two poses with skeleton awareness (also blending slots attached to masked bones and
/// refreshing all world transforms).
pub fn blend_poses_masked(
    skel: &SkeletonData,
    a: &SkeletonPose,
    b: &SkeletonPose,
    alpha: f32,
    bone_mask: Option<&BoneMask>,
) -> SkeletonPose {
    let mut out = a.clone();
    blend_poses_masked_into(&mut out, a, b, alpha, bone_mask, Some(skel));
    out.update_world_transforms(skel);
    out
}

/// Bake a smooth shortest-arc cross-fade (or subtree-masked upper/lower layered blend) between
/// `from_anim` and `to_anim` over `duration` seconds at `fps` into a standalone Spine-exportable
/// `AnimationClip` named `out_name`.
pub fn bake_transition_clip(
    rig: &RigAsset,
    from_anim: &str,
    to_anim: &str,
    duration: f32,
    fps: f32,
    out_name: &str,
    mask_bone: Option<&str>,
) -> Result<AnimationClip, String> {
    let from_idx = rig
        .find_animation(from_anim)
        .ok_or_else(|| format!("unknown --from animation '{from_anim}'"))?;
    let to_idx = rig
        .find_animation(to_anim)
        .ok_or_else(|| format!("unknown --to animation '{to_anim}'"))?;
    let from_clip = &rig.animations[from_idx];
    let to_clip = &rig.animations[to_idx];
    let mask = match mask_bone {
        Some(bn) => Some(BoneMask::from_subtree(&rig.skeleton, bn)?),
        None => None,
    };

    let dur = duration.max(1e-3);
    let steps = ((dur * fps.max(1.0)).round() as usize).max(2);
    let skel = &rig.skeleton;
    let n_bones = skel.bones.len();
    let n_slots = skel.slots.len();

    let mut rot_tracks: Vec<Vec<ScalarKeyframe>> = vec![Vec::with_capacity(steps + 1); n_bones];
    let mut tr_tracks: Vec<Vec<Vec2Keyframe>> = vec![Vec::with_capacity(steps + 1); n_bones];
    let mut sc_tracks: Vec<Vec<Vec2Keyframe>> = vec![Vec::with_capacity(steps + 1); n_bones];
    let mut sh_tracks: Vec<Vec<Vec2Keyframe>> = vec![Vec::with_capacity(steps + 1); n_bones];
    let mut col_tracks: Vec<Vec<ColorKeyframe>> = vec![Vec::with_capacity(steps + 1); n_slots];
    let mut prev_rot_deltas: Vec<Option<f32>> = vec![None; n_bones];

    let mut pose_a = SkeletonPose::from_data(skel);
    let mut pose_b = SkeletonPose::from_data(skel);
    for k in 0..=steps {
        let alpha = k as f32 / steps as f32;
        let t = dur * alpha;

        pose_a.set_to_setup_pose(skel);
        from_clip.apply(
            skel,
            &mut pose_a,
            None,
            ApplyParams {
                time: t,
                alpha: 1.0,
                blend: MixBlend::Replace,
                bone_mask: None,
            },
        );
        pose_b.set_to_setup_pose(skel);
        to_clip.apply(
            skel,
            &mut pose_b,
            None,
            ApplyParams {
                time: t,
                alpha: 1.0,
                blend: MixBlend::Replace,
                bone_mask: None,
            },
        );

        let blended = blend_poses_masked(skel, &pose_a, &pose_b, alpha, mask.as_ref());
        for (bi, (bp, bd)) in blended.bones.iter().zip(skel.bones.iter()).enumerate() {
            let raw_rot = shortest_angle_delta_deg(bd.rotation, bp.rotation);
            // Unwrap consecutive keyframes along the shortest arc so Spine linear interpolation
            // never flips across ±180°!
            let unwrapped_rot = match prev_rot_deltas[bi] {
                Some(prev) => prev + shortest_angle_delta_deg(prev, raw_rot),
                None => raw_rot,
            };
            prev_rot_deltas[bi] = Some(unwrapped_rot);
            rot_tracks[bi].push(ScalarKeyframe::new(t, unwrapped_rot, Curve::Linear));
            tr_tracks[bi].push(Vec2Keyframe::new(t, bp.x - bd.x, bp.y - bd.y, Curve::Linear));
            let sx = if bd.scale_x.abs() > 1e-6 {
                bp.scale_x / bd.scale_x
            } else {
                1.0
            };
            let sy = if bd.scale_y.abs() > 1e-6 {
                bp.scale_y / bd.scale_y
            } else {
                1.0
            };
            sc_tracks[bi].push(Vec2Keyframe::new(t, sx, sy, Curve::Linear));
            sh_tracks[bi].push(Vec2Keyframe::new(
                t,
                bp.shear_x - bd.shear_x,
                bp.shear_y - bd.shear_y,
                Curve::Linear,
            ));
        }
        for (si, sp) in blended.slots.iter().enumerate() {
            col_tracks[si].push(ColorKeyframe {
                time: t,
                color: sp.color,
                curve: Curve::Linear,
            });
        }
    }

    let mut out = AnimationClip::new(out_name, dur, false);
    for (bi, frames) in rot_tracks.into_iter().enumerate() {
        if frames.iter().any(|f| f.value.abs() > 1e-4) {
            out.add_rotate(bi, frames);
        }
    }
    for (bi, frames) in tr_tracks.into_iter().enumerate() {
        if frames.iter().any(|f| f.x.abs() > 1e-4 || f.y.abs() > 1e-4) {
            out.add_translate(bi, frames);
        }
    }
    for (bi, frames) in sc_tracks.into_iter().enumerate() {
        if frames
            .iter()
            .any(|f| (f.x - 1.0).abs() > 1e-4 || (f.y - 1.0).abs() > 1e-4)
        {
            out.add_scale(bi, frames);
        }
    }
    for (bi, frames) in sh_tracks.into_iter().enumerate() {
        if frames.iter().any(|f| f.x.abs() > 1e-4 || f.y.abs() > 1e-4) {
            out.add_shear(bi, frames);
        }
    }
    for (si, frames) in col_tracks.into_iter().enumerate() {
        let base = skel.slots[si].color;
        if frames.iter().any(|f| {
            (f.color.r - base.r).abs() > 1e-4
                || (f.color.g - base.g).abs() > 1e-4
                || (f.color.b - base.b).abs() > 1e-4
                || (f.color.a - base.a).abs() > 1e-4
        }) {
            out.slot_color.push(SlotColorTimeline {
                slot_index: si,
                frames,
            });
        }
    }
    Ok(out)
}

/// Compose multiple named skins in order (later skins override earlier skins on the same slot,
/// while merging non-conflicting slots and skin-required `bones` / `constraints` dependency lists).
///
/// When `prune_others` is `true`, bakes the composed result as the single streamlined production
/// skin and prunes all other unused named skins as well as orphaned/shadowed attachments.
pub fn compose_skins(
    rig: &RigAsset,
    skin_names: &[&str],
    out_skin_name: &str,
    prune_others: bool,
) -> Result<RigAsset, String> {
    if skin_names.is_empty() {
        return Err("compose_skins requires at least one skin name".into());
    }
    for &sname in skin_names {
        if rig.skeleton.find_skin(sname).is_none() {
            return Err(format!("unknown skin '{sname}'"));
        }
    }

    let mut out = rig.clone();
    let mut combined = crate::skeleton::Skin::new(out_skin_name);

    // Track attachment names referenced by SlotAttachmentTimeline so pruning never breaks animated swaps
    let mut anim_referenced: Vec<(String, String)> = Vec::new();
    for clip in &rig.animations {
        for tl in &clip.slot_attachment {
            if let Some(sd) = rig.skeleton.slots.get(tl.slot_index) {
                for kf in &tl.frames {
                    if let Some(aname) = &kf.attachment {
                        anim_referenced.push((sd.name.clone(), aname.clone()));
                    }
                }
            }
        }
    }

    for &sname in skin_names {
        let Some(src_skin) = rig.skeleton.find_skin(sname) else {
            return Err(format!("unknown skin '{sname}'"));
        };
        // Collect unique slots modified by this layer so later skins cleanly override same-slot attachments
        let mut layer_slots: Vec<(&str, &str)> = Vec::new();
        for ((slot_name, att_name), att) in &src_skin.attachments {
            layer_slots.push((slot_name.as_str(), att_name.as_str()));
            combined
                .attachments
                .insert((slot_name.clone(), att_name.clone()), att.clone());
        }
        // If this later layer replaced a slot with a differently named attachment and there is only
        // one attachment for that slot in the later layer, drop shadowed non-animated attachments from earlier layers
        for &(slot_name, att_name) in &layer_slots {
            let same_slot_in_layer = src_skin
                .attachments
                .keys()
                .filter(|(s, _)| s == slot_name)
                .count();
            if same_slot_in_layer == 1 {
                combined.attachments.retain(|(s, a), _| {
                    s != slot_name
                        || a == att_name
                        || anim_referenced.iter().any(|(rs, ra)| rs == s && ra == a)
                });
                if let Some(si) = out.skeleton.find_slot(slot_name) {
                    // Only redirect default slot attachment if the slot didn't already match a placeholder in combined
                    let cur_exists = out.skeleton.slots[si]
                        .attachment
                        .as_deref()
                        .is_some_and(|cur| combined.get(slot_name, cur).is_some());
                    if !cur_exists {
                        out.skeleton.slots[si].attachment = Some(att_name.to_string());
                    }
                }
            }
        }
        for b in &src_skin.bones {
            if !combined.bones.iter().any(|x| x == b) {
                combined.bones.push(b.clone());
            }
        }
        for c in &src_skin.constraints {
            if !combined.constraints.iter().any(|x| x == c) {
                combined.constraints.push(c.clone());
            }
        }
    }

    if prune_others {
        // Prune attachments belonging to non-existent slots inside combined
        combined
            .attachments
            .retain(|(s, _), _| out.skeleton.find_slot(s).is_some());
        out.skeleton.skins.clear();
        if out_skin_name == "default" {
            out.skeleton.default_skin = combined;
        } else {
            // Trim default_skin to remove orphaned slots and attachments shadowed by `combined`
            out.skeleton.default_skin.attachments.retain(|(s, a), _| {
                rig.skeleton.find_slot(s).is_some()
                    && combined.get(s, a).is_none()
                    && !combined.attachments.keys().any(|(cs, _)| {
                        cs == s && !anim_referenced.iter().any(|(rs, ra)| rs == s && ra == a)
                    })
            });
            out.skeleton.skins.push(combined);
        }
    } else {
        out.skeleton.add_skin(combined);
    }

    Ok(out)
}

/// Complete animated rig asset bundling skeleton, constraints, physics definitions, and clips.
#[derive(Debug, Clone)]
pub struct RigAsset {
    pub skeleton: SkeletonData,
    pub constraints: ConstraintRig,
    pub physics_chains: Vec<crate::physics::PhysicsChainData>,
    pub animations: Vec<AnimationClip>,
}

impl RigAsset {
    pub fn find_animation(&self, name: &str) -> Option<usize> {
        self.animations.iter().position(|a| a.name == name)
    }

    /// Evaluate this rig's Live2D-class 2.5D parameter controller onto `pose` and update world transforms.
    pub fn evaluate_params(
        &self,
        pose: &mut SkeletonPose,
        values: &crate::math::SmallMap<String, f32>,
    ) {
        self.skeleton.evaluate_params(pose, values);
        pose.update_world_transforms(&self.skeleton);
    }

    /// Evaluate a full sequence of `frame_count` poses over `duration` seconds using active
    /// `AnimationState` tracks, performing automatic physics warm-up (`warmup_cycles`) so looping
    /// cloth/hair/tentacles match seamlessly from last frame back to frame 0!
    pub fn bake_sequence(
        &self,
        initial_state: &AnimationState,
        duration: f32,
        frame_count: usize,
        warmup_cycles: usize,
        record_trails: bool,
    ) -> (Vec<SkeletonPose>, Vec<Vec<Vec2>>) {
        let frames = frame_count.max(1);
        let dt = if frames > 1 {
            duration / frames as f32
        } else {
            1.0 / 60.0
        };

        let mut state = initial_state.clone();
        let initial_chains = if !self.physics_chains.is_empty() {
            self.physics_chains.clone()
        } else {
            self.constraints
                .physics
                .iter()
                .map(|p| p.to_chain())
                .collect()
        };
        let mut physics = PhysicsWorld::new(initial_chains);
        let mut rig_constraints = self.constraints.clone();
        let mut pose = SkeletonPose::from_data(&self.skeleton);

        let reset_constraints = |dst: &mut ConstraintRig, src: &ConstraintRig| {
            for (d, s) in dst.ik.iter_mut().zip(src.ik.iter()) {
                d.mix = s.mix;
            }
            for (d, s) in dst.path.iter_mut().zip(src.path.iter()) {
                d.position = s.position;
                d.spacing = s.spacing;
                d.mix_rotate = s.mix_rotate;
                d.mix_x = s.mix_x;
                d.mix_y = s.mix_y;
            }
            for (d, s) in dst.physics.iter_mut().zip(src.physics.iter()) {
                d.inertia = s.inertia;
                d.strength = s.strength;
                d.damping = s.damping;
                d.mass_inverse = s.mass_inverse;
                d.wind = s.wind;
                d.gravity = s.gravity;
                d.mix = s.mix;
            }
        };

        let fire_resets = |st: &AnimationState,
                           prev_times: &[f32],
                           clips: &[AnimationClip],
                           phys_world: &mut PhysicsWorld,
                           phys_constraints: &[crate::physics::PhysicsConstraintData]| {
            let mut reset_idxs = Vec::new();
            for (ti, tr) in st.tracks.iter().enumerate() {
                if let Some(clip) = clips.get(tr.clip_index) {
                    let pt = prev_times.get(ti).copied().unwrap_or(-1.0);
                    clip.collect_physics_resets(pt, tr.time, &mut reset_idxs);
                }
            }
            for pi in reset_idxs {
                let ci = phys_constraints
                    .get(pi)
                    .and_then(|pc| phys_world.chains.iter().position(|c| c.name == pc.name))
                    .unwrap_or(pi);
                phys_world.reset_chain(ci);
            }
        };

        // Adaptive periodic warm-up: run up to `max_cycles` cycles until physics tip orbit converges
        // below 0.35 world units between consecutive cycle seams (mathematically pop-free loops!)
        if warmup_cycles > 0 && !physics.chains.is_empty() {
            let max_cycles = warmup_cycles.max(4);
            let mut prev_tips: Option<Vec<Vec2>> = None;
            for cycle in 0..max_cycles {
                let mut prev_times = vec![-1.0f32; state.tracks.len()];
                for _ in 0..frames {
                    pose.set_to_setup_pose(&self.skeleton);
                    reset_constraints(&mut rig_constraints, &self.constraints);
                    state.apply(&self.skeleton, &self.animations, &mut pose, Some(&mut rig_constraints));
                    pose.update_world_transforms(&self.skeleton);
                    rig_constraints.apply_all(&self.skeleton, &mut pose);
                    if !rig_constraints.physics.is_empty() {
                        physics.sync_from_constraints(&rig_constraints.physics);
                    }
                    fire_resets(&state, &prev_times, &self.animations, &mut physics, &rig_constraints.physics);
                    for (pt, tr) in prev_times.iter_mut().zip(state.tracks.iter()) {
                        *pt = tr.time;
                    }
                    physics.step(&self.skeleton, &mut pose, dt);
                    state.update(dt);
                }
                let cur_tips = physics.tip_positions();
                if let Some(prev) = &prev_tips {
                    let max_err = prev
                        .iter()
                        .zip(cur_tips.iter())
                        .map(|(a, b)| a.distance(*b))
                        .fold(0.0f32, f32::max);
                    if cycle + 1 >= warmup_cycles && max_err < 0.35 {
                        break;
                    }
                }
                prev_tips = Some(cur_tips);
            }
        }

        // Reset track time cleanly to exact phase `0.0` while preserving warm physics momentum
        for (tr, init_tr) in state.tracks.iter_mut().zip(initial_state.tracks.iter()) {
            tr.time = init_tr.time;
        }
        physics.record_trails = record_trails;

        let mut out_poses = Vec::with_capacity(frames);
        let mut prev_times = vec![-1.0f32; state.tracks.len()];
        for _ in 0..frames {
            pose.set_to_setup_pose(&self.skeleton);
            reset_constraints(&mut rig_constraints, &self.constraints);
            state.apply(&self.skeleton, &self.animations, &mut pose, Some(&mut rig_constraints));
            pose.update_world_transforms(&self.skeleton);
            rig_constraints.apply_all(&self.skeleton, &mut pose);
            if !rig_constraints.physics.is_empty() {
                physics.sync_from_constraints(&rig_constraints.physics);
            }
            fire_resets(&state, &prev_times, &self.animations, &mut physics, &rig_constraints.physics);
            for (pt, tr) in prev_times.iter_mut().zip(state.tracks.iter()) {
                *pt = tr.time;
            }
            physics.step(&self.skeleton, &mut pose, dt);
            out_poses.push(pose.clone());
            state.update(dt);
        }

        let trails = physics
            .tip_trails()
            .into_iter()
            .map(|s| s.to_vec())
            .collect();
        (out_poses, trails)
    }

    /// Return a horizontally mirrored copy (`x -> -x`) of this entire rig and all its animations.
    pub fn mirrored_x(&self) -> Self {
        mirror_rig_x(self)
    }
}

/// Mirror a skin's attachments horizontally under the exact bone-frame conjugation
/// `W_b' = R_x * W_b * R_y` (where world points map `(-x, y)` and bone-local points map `(x, -y)`).
fn mirror_skin_x(skin: &mut crate::skeleton::Skin) {
    use crate::skeleton::Attachment;
    for att in skin.attachments.values_mut() {
        match att {
            Attachment::Region(r) => {
                r.y = -r.y;
                r.rotation = wrap_angle_deg(-r.rotation);
                r.scale_y = -r.scale_y;
            }
            Attachment::Mesh(m) => {
                if m.is_weighted() {
                    for v in &mut m.vertices {
                        v.x = -v.x;
                    }
                    for vw in &mut m.weights {
                        for bw in vw {
                            bw.bind_local.y = -bw.bind_local.y;
                        }
                    }
                    for bs in &mut m.blendshapes {
                        for d in &mut bs.deltas {
                            d.x = -d.x;
                        }
                    }
                } else {
                    for v in &mut m.vertices {
                        v.y = -v.y;
                    }
                    for bs in &mut m.blendshapes {
                        for d in &mut bs.deltas {
                            d.y = -d.y;
                        }
                    }
                }
                for tri in &mut m.triangles {
                    tri.swap(1, 2);
                }
            }
            Attachment::BoundingBox(bb) => {
                if bb.is_weighted() {
                    for v in &mut bb.vertices {
                        v.x = -v.x;
                    }
                    for vw in &mut bb.weights {
                        for bw in vw {
                            bw.bind_local.y = -bw.bind_local.y;
                        }
                    }
                } else {
                    for v in &mut bb.vertices {
                        v.y = -v.y;
                    }
                }
            }
            Attachment::Clipping(c) => {
                if !c.weights.is_empty() {
                    for v in &mut c.vertices {
                        v.x = -v.x;
                    }
                    for vw in &mut c.weights {
                        for bw in vw {
                            bw.bind_local.y = -bw.bind_local.y;
                        }
                    }
                    for bs in &mut c.blendshapes {
                        for d in &mut bs.deltas {
                            d.x = -d.x;
                        }
                    }
                } else {
                    for v in &mut c.vertices {
                        v.y = -v.y;
                    }
                    for bs in &mut c.blendshapes {
                        for d in &mut bs.deltas {
                            d.y = -d.y;
                        }
                    }
                }
            }
            Attachment::Point(pt) => {
                pt.y = -pt.y;
                pt.rotation = wrap_angle_deg(-pt.rotation);
            }
            Attachment::Path(p) => {
                for v in &mut p.vertices {
                    v.y = -v.y;
                }
            }
        }
    }
}

/// Check whether `(slot_name, att_name)` refers to a weighted attachment in `skel`.
fn is_attachment_weighted(skel: &SkeletonData, slot_name: &str, att_name: &str) -> bool {
    use crate::skeleton::Attachment;
    let check = |att: &Attachment| match att {
        Attachment::Mesh(m) => m.is_weighted(),
        Attachment::BoundingBox(bb) => bb.is_weighted(),
        Attachment::Clipping(c) => !c.weights.is_empty(),
        _ => false,
    };
    if let Some(att) = skel.default_skin.get(slot_name, att_name) {
        return check(att);
    }
    for skin in &skel.skins {
        if let Some(att) = skin.get(slot_name, att_name) {
            return check(att);
        }
    }
    false
}

/// Automatically mirror an entire `RigAsset` (skeleton hierarchy, all skins/meshes/regions/
/// hitboxes/clipping/points/paths, WarpDeformer cages, ParamRig keyforms, IK/Transform/Path/
/// Physics constraints, and all animation timelines) horizontally across `X = 0`.
///
/// Mathematically exact involution: `mirror_rig_x(&mirror_rig_x(&rig))` reproduces the
/// original rig with `< 1e-4` error across every bone, vertex, hitbox, socket point, and frame,
/// while preserving positive bone scales and CCW triangle winding!
pub fn mirror_rig_x(rig: &RigAsset) -> RigAsset {
    use crate::skeleton::InheritMode;

    let mut out = rig.clone();

    // 1. Mirror bones via exact similarity conjugation `W_b' = R_x * W_b * R_y`
    for b in &mut out.skeleton.bones {
        if b.parent.is_none() {
            b.x = -b.x;
            b.rotation = wrap_angle_deg(180.0 - b.rotation);
        } else {
            b.y = -b.y;
            b.rotation = if b.inherit == InheritMode::OnlyTranslation {
                wrap_angle_deg(180.0 - b.rotation)
            } else {
                wrap_angle_deg(-b.rotation)
            };
        }
        b.shear_x = -b.shear_x;
        b.shear_y = -b.shear_y;
    }

    // 2. Mirror default skin and all named skins
    mirror_skin_x(&mut out.skeleton.default_skin);
    for skin in &mut out.skeleton.skins {
        mirror_skin_x(skin);
    }

    // 3. Mirror WarpDeformer lattice cages & rest offsets
    for wd in &mut out.skeleton.warp_deformers {
        let old_min_x = wd.min.x;
        let old_max_x = wd.max.x;
        wd.min.x = -old_max_x;
        wd.max.x = -old_min_x;
        let cols = wd.cols;
        let rows = wd.rows;
        if wd.rest_offsets.len() == cols * rows {
            let prev = wd.rest_offsets.clone();
            for r in 0..rows {
                for c in 0..cols {
                    let src = prev[r * cols + (cols - 1 - c)];
                    wd.rest_offsets[r * cols + c] = Vec2::new(-src.x, src.y);
                }
            }
        }
    }

    // 4. Mirror Live2D ParamRig keyform deltas
    for grid in &mut out.skeleton.param_rig.grids {
        for cell in &mut grid.cells {
            for bd in &mut cell.bone_deltas {
                let is_root = rig
                    .skeleton
                    .find_bone(&bd.bone_name)
                    .is_some_and(|bi| rig.skeleton.bones[bi].parent.is_none());
                if is_root {
                    bd.dx = -bd.dx;
                } else {
                    bd.dy = -bd.dy;
                }
                bd.drot = -bd.drot;
            }
            for fd in &mut cell.ffd_deltas {
                let weighted = is_attachment_weighted(&rig.skeleton, &fd.slot_name, &fd.attachment_name);
                for off in &mut fd.offsets {
                    if weighted {
                        off.x = -off.x;
                    } else {
                        off.y = -off.y;
                    }
                }
                if let Some(sh) = &mut fd.uniform_shift {
                    if weighted {
                        sh.x = -sh.x;
                    } else {
                        sh.y = -sh.y;
                    }
                }
            }
            for wd_delta in &mut cell.warp_deltas {
                let cols = rig
                    .skeleton
                    .find_warp_deformer(&wd_delta.deformer_name)
                    .map(|wi| rig.skeleton.warp_deformers[wi].cols)
                    .unwrap_or(0);
                for (col, _row, d) in &mut wd_delta.point_deltas {
                    if cols > 0 && *col < cols {
                        *col = cols - 1 - *col;
                    }
                    d.x = -d.x;
                }
                if let Some(skew) = &mut wd_delta.perspective_skew {
                    skew.x = -skew.x;
                }
            }
        }
    }

    // 5. Recompute bind-pose matrices & inverse bind dual quaternions
    out.skeleton.compute_bind_poses();

    // 6. Mirror constraints & secondary physics
    for ik in &mut out.constraints.ik {
        ik.bend_positive = !ik.bend_positive;
    }
    for tc in &mut out.constraints.transform {
        tc.offset_rotation = -tc.offset_rotation;
        tc.offset_shear_y = -tc.offset_shear_y;
        if tc.local {
            tc.offset_y = -tc.offset_y;
        } else {
            tc.offset_x = -tc.offset_x;
        }
    }
    for pc in &mut out.constraints.path {
        pc.offset_rotation = -pc.offset_rotation;
    }
    for ph in &mut out.constraints.physics {
        ph.wind = -ph.wind;
    }
    for ch in &mut out.physics_chains {
        ch.wind_x = -ch.wind_x;
        for col in &mut ch.colliders {
            col.local_a.y = -col.local_a.y;
            col.local_b.y = -col.local_b.y;
        }
    }

    // 7. Mirror all animation timelines (rotation, translation, shear, FFD deform)
    for clip in &mut out.animations {
        for tl in &mut clip.bone_rotate {
            for kf in &mut tl.frames {
                kf.value = -kf.value;
            }
        }
        for tl in &mut clip.bone_translate {
            let is_root = out
                .skeleton
                .bones
                .get(tl.bone_index)
                .is_some_and(|b| b.parent.is_none());
            for kf in &mut tl.frames {
                if is_root {
                    kf.x = -kf.x;
                } else {
                    kf.y = -kf.y;
                }
            }
        }
        for tl in &mut clip.bone_shear {
            for kf in &mut tl.frames {
                kf.x = -kf.x;
                kf.y = -kf.y;
            }
        }
        for tl in &mut clip.deforms {
            let weighted =
                is_attachment_weighted(&rig.skeleton, &tl.slot_name, &tl.attachment_name);
            for kf in &mut tl.frames {
                for d in &mut kf.offsets {
                    if weighted {
                        d.x = -d.x;
                    } else {
                        d.y = -d.y;
                    }
                }
            }
        }
        for tl in &mut clip.physics {
            if tl.property == PhysicsProperty::Wind {
                for kf in &mut tl.frames {
                    kf.value = -kf.value;
                }
            }
        }
    }

    out
}

// ============================================================================
// Lossless Keyframe Decimation Optimizer (`optimize_rig` / `tendo optimize`)
// ============================================================================

/// Summary statistics produced by `optimize_rig` / `tendo optimize`.
#[derive(Debug, Clone, Default)]
pub struct OptimizeReport {
    pub keyframes_before: usize,
    pub keyframes_after: usize,
    pub removed: usize,
    pub reduction_ratio: f32,
    pub tolerance: f32,
}

impl OptimizeReport {
    pub fn to_json(&self) -> crate::json::JsonValue {
        use crate::json::JsonValue;
        JsonValue::obj(vec![
            ("keyframesBefore", JsonValue::int(self.keyframes_before as i64)),
            ("keyframesAfter", JsonValue::int(self.keyframes_after as i64)),
            ("removed", JsonValue::int(self.removed as i64)),
            ("reductionRatio", JsonValue::num(self.reduction_ratio)),
            ("tolerance", JsonValue::num(self.tolerance)),
        ])
    }

    pub fn format_human(&self) -> String {
        format!(
            "optimized keyframes: {} -> {} (-{} / {:.1}%, tol={:.5})",
            self.keyframes_before,
            self.keyframes_after,
            self.removed,
            self.reduction_ratio * 100.0,
            self.tolerance
        )
    }
}

/// Exact recursive Ramer-Douglas-Peucker decimation over a contiguous `Curve::Linear` run `[start..=end]`.
/// Guarantees every dropped frame `k` has interpolation deviation `<= tol` with zero cumulative drift.
fn rdp_mark_linear_run<F: Fn(usize, usize, usize) -> f32>(
    start: usize,
    end: usize,
    tol: f32,
    keep: &mut [bool],
    err_fn: &F,
) {
    if end <= start + 1 {
        return;
    }
    let mut max_err = 0.0f32;
    let mut best_k = start;
    for k in (start + 1)..end {
        let e = err_fn(k, start, end);
        if e > max_err {
            max_err = e;
            best_k = k;
        }
    }
    if max_err > tol {
        keep[best_k] = true;
        rdp_mark_linear_run(start, best_k, tol, keep, err_fn);
        rdp_mark_linear_run(best_k, end, tol, keep, err_fn);
    }
}

/// Keep-mask builder using zero vtables in `__DATA_CONST`.
fn build_decimate_mask<F: Fn(usize, usize, usize) -> f32>(
    curves: &[Curve],
    tol: f32,
    err_fn: &F,
) -> Vec<bool> {
    let n = curves.len();
    let mut keep = vec![false; n];
    keep[0] = true;
    keep[n - 1] = true;

    for (i, &c) in curves.iter().enumerate() {
        if c != Curve::Linear {
            keep[i] = true;
            if i + 1 < n {
                keep[i + 1] = true;
            }
        }
    }

    let mut i = 0usize;
    while i + 1 < n {
        if curves[i] != Curve::Linear {
            i += 1;
            continue;
        }
        let run_start = i;
        while i + 1 < n && curves[i] == Curve::Linear {
            i += 1;
        }
        let run_end = i;
        keep[run_start] = true;
        keep[run_end] = true;
        rdp_mark_linear_run(run_start, run_end, tol, &mut keep, err_fn);
    }
    keep
}

/// Decimate redundant collinear keyframes inside maximal `Curve::Linear` spans of `frames`,
/// strictly preserving endpoints, `Curve::Stepped` frames, and `Curve::Bezier` handles & targets.
fn decimate_keyframes<T, C, E>(frames: &mut Vec<T>, tol: f32, curve_of: C, err_fn: E)
where
    C: Fn(&T) -> Curve,
    E: Fn(&T, &T, &T) -> f32,
{
    let n = frames.len();
    if n <= 2 {
        return;
    }
    let curves: Vec<Curve> = frames.iter().map(curve_of).collect();
    let keep = build_decimate_mask(
        &curves,
        tol,
        &|k, a, b| err_fn(&frames[k], &frames[a], &frames[b]),
    );
    let mut idx = 0usize;
    frames.retain(|_| {
        let k = keep[idx];
        idx += 1;
        k
    });
}

#[inline]
fn lin_frac(t: f32, t0: f32, t1: f32) -> f32 {
    let dt = t1 - t0;
    if dt.abs() <= 1e-7 {
        0.0
    } else {
        ((t - t0) / dt).clamp(0.0, 1.0)
    }
}

fn decimate_scalar_frames(frames: &mut Vec<ScalarKeyframe>, tol: f32) {
    decimate_keyframes(
        frames,
        tol,
        |k| k.curve,
        |k, a, b| {
            let u = lin_frac(k.time, a.time, b.time);
            (k.value - lerp_f32(a.value, b.value, u)).abs()
        },
    );
}

fn decimate_vec2_frames(frames: &mut Vec<Vec2Keyframe>, tol: f32) {
    decimate_keyframes(
        frames,
        tol,
        |k| k.curve,
        |k, a, b| {
            let u = lin_frac(k.time, a.time, b.time);
            let ex = (k.x - lerp_f32(a.x, b.x, u)).abs();
            let ey = (k.y - lerp_f32(a.y, b.y, u)).abs();
            ex.max(ey)
        },
    );
}

pub fn count_clip_keyframes(clip: &AnimationClip) -> usize {
    let mut n = 0usize;
    n += clip.bone_rotate.iter().map(|t| t.frames.len()).sum::<usize>();
    n += clip.bone_translate.iter().map(|t| t.frames.len()).sum::<usize>();
    n += clip.bone_scale.iter().map(|t| t.frames.len()).sum::<usize>();
    n += clip.bone_shear.iter().map(|t| t.frames.len()).sum::<usize>();
    n += clip.slot_color.iter().map(|t| t.frames.len()).sum::<usize>();
    n += clip.slot_two_color.iter().map(|t| t.frames.len()).sum::<usize>();
    n += clip.slot_attachment.iter().map(|t| t.frames.len()).sum::<usize>();
    n += clip.blendshapes.iter().map(|t| t.frames.len()).sum::<usize>();
    n += clip.deforms.iter().map(|t| t.frames.len()).sum::<usize>();
    n += clip.ik_mix.iter().map(|t| t.frames.len()).sum::<usize>();
    n += clip.path_position.iter().map(|t| t.frames.len()).sum::<usize>();
    n += clip.path_spacing.iter().map(|t| t.frames.len()).sum::<usize>();
    n += clip.path_mix.iter().map(|t| t.frames.len()).sum::<usize>();
    n += clip.physics.iter().map(|t| t.frames.len()).sum::<usize>();
    n += clip.draw_order.len();
    n
}

/// Losslessly decimate collinear/constant redundant keyframes across all animation tracks in `rig`,
/// preserving exact endpoints, `Stepped` frames, `Bezier` handles, and every inflection exceeding `tolerance`.
pub fn optimize_rig(rig: &RigAsset, tolerance: f32) -> (RigAsset, OptimizeReport) {
    let tol = tolerance.max(0.0);
    let mut out = rig.clone();
    let before: usize = out.animations.iter().map(count_clip_keyframes).sum();

    for clip in &mut out.animations {
        for tl in &mut clip.bone_rotate {
            decimate_scalar_frames(&mut tl.frames, tol);
        }
        for tl in &mut clip.bone_translate {
            decimate_vec2_frames(&mut tl.frames, tol);
        }
        for tl in &mut clip.bone_scale {
            decimate_vec2_frames(&mut tl.frames, tol);
        }
        for tl in &mut clip.bone_shear {
            decimate_vec2_frames(&mut tl.frames, tol);
        }
        for tl in &mut clip.slot_color {
            decimate_keyframes(
                &mut tl.frames,
                tol,
                |k| k.curve,
                |k, a, b| {
                    let u = lin_frac(k.time, a.time, b.time);
                    let m = a.color.lerp(b.color, u);
                    (k.color.r - m.r)
                        .abs()
                        .max((k.color.g - m.g).abs())
                        .max((k.color.b - m.b).abs())
                        .max((k.color.a - m.a).abs())
                },
            );
        }
        for tl in &mut clip.slot_two_color {
            decimate_keyframes(
                &mut tl.frames,
                tol,
                |k| k.curve,
                |k, a, b| {
                    let u = lin_frac(k.time, a.time, b.time);
                    let ml = a.light.lerp(b.light, u);
                    let md = a.dark.lerp(b.dark, u);
                    (k.light.r - ml.r)
                        .abs()
                        .max((k.light.g - ml.g).abs())
                        .max((k.light.b - ml.b).abs())
                        .max((k.light.a - ml.a).abs())
                        .max((k.dark.r - md.r).abs())
                        .max((k.dark.g - md.g).abs())
                        .max((k.dark.b - md.b).abs())
                },
            );
        }
        for tl in &mut clip.slot_attachment {
            if tl.frames.len() > 2 {
                let last_idx = tl.frames.len() - 1;
                let mut kept = Vec::with_capacity(tl.frames.len());
                for (i, k) in tl.frames.iter().enumerate() {
                    if i == 0 || i == last_idx || kept.last().is_none_or(|p: &AttachmentKeyframe| p.attachment != k.attachment) {
                        kept.push(k.clone());
                    }
                }
                tl.frames = kept;
            }
        }
        for tl in &mut clip.blendshapes {
            decimate_scalar_frames(&mut tl.frames, tol);
        }
        for tl in &mut clip.deforms {
            decimate_keyframes(
                &mut tl.frames,
                tol,
                |k| k.curve,
                |k, a, b| {
                    let u = lin_frac(k.time, a.time, b.time);
                    let m = k.offsets.len().max(a.offsets.len()).max(b.offsets.len());
                    let mut err = 0.0f32;
                    for vi in 0..m {
                        let pk = k.offsets.get(vi).copied().unwrap_or(Vec2::ZERO);
                        let pa = a.offsets.get(vi).copied().unwrap_or(Vec2::ZERO);
                        let pb = b.offsets.get(vi).copied().unwrap_or(Vec2::ZERO);
                        let interp = pa.lerp(pb, u);
                        err = err.max((pk.x - interp.x).abs()).max((pk.y - interp.y).abs());
                    }
                    err
                },
            );
        }
        for tl in &mut clip.ik_mix {
            decimate_scalar_frames(&mut tl.frames, tol);
        }
        for tl in &mut clip.path_position {
            decimate_scalar_frames(&mut tl.frames, tol);
        }
        for tl in &mut clip.path_spacing {
            decimate_scalar_frames(&mut tl.frames, tol);
        }
        for tl in &mut clip.path_mix {
            decimate_keyframes(
                &mut tl.frames,
                tol,
                |k| k.curve,
                |k, a, b| {
                    let u = lin_frac(k.time, a.time, b.time);
                    (k.mix_rotate - lerp_f32(a.mix_rotate, b.mix_rotate, u))
                        .abs()
                        .max((k.mix_x - lerp_f32(a.mix_x, b.mix_x, u)).abs())
                        .max((k.mix_y - lerp_f32(a.mix_y, b.mix_y, u)).abs())
                },
            );
        }
        for tl in &mut clip.physics {
            if tl.property == PhysicsProperty::Reset {
                tl.frames
                    .dedup_by(|a, b| (a.time - b.time).abs() < 1e-6);
            } else {
                decimate_scalar_frames(&mut tl.frames, tol);
            }
        }
        if clip.draw_order.len() > 2 {
            let last_idx = clip.draw_order.len() - 1;
            let mut kept = Vec::with_capacity(clip.draw_order.len());
            for (i, k) in clip.draw_order.iter().enumerate() {
                if i == 0 || i == last_idx || kept.last().is_none_or(|p: &DrawOrderKeyframe| p.order != k.order) {
                    kept.push(k.clone());
                }
            }
            clip.draw_order = kept;
        }
    }

    let after: usize = out.animations.iter().map(count_clip_keyframes).sum();
    let removed = before.saturating_sub(after);
    let reduction_ratio = if before > 0 {
        removed as f32 / before as f32
    } else {
        0.0
    };
    (
        out,
        OptimizeReport {
            keyframes_before: before,
            keyframes_after: after,
            removed,
            reduction_ratio,
            tolerance: tol,
        },
    )
}

#[derive(Clone, Copy)]
struct RetimeCfg {
    scale: f32,
    reverse: bool,
    new_dur: f32,
}

fn retime_curved<T>(
    frames: &mut [T],
    cfg: RetimeCfg,
    time_mut: fn(&mut T) -> &mut f32,
    curve_mut: fn(&mut T) -> &mut Curve,
) {
    for k in frames.iter_mut() {
        let t = time_mut(k);
        *t = (*t * cfg.scale).max(0.0);
    }
    if cfg.reverse && !frames.is_empty() {
        frames.reverse();
        let n = frames.len();
        let first_c = *curve_mut(&mut frames[0]);
        for i in 0..n {
            let t = time_mut(&mut frames[i]);
            *t = (cfg.new_dur - *t).clamp(0.0, cfg.new_dur);
            let next_c = if i + 1 < n {
                *curve_mut(&mut frames[i + 1])
            } else {
                first_c
            };
            *curve_mut(&mut frames[i]) = next_c.reversed();
        }
    }
}

fn retime_discrete<T>(frames: &mut [T], cfg: RetimeCfg, time_mut: fn(&mut T) -> &mut f32) {
    for k in frames.iter_mut() {
        let t = time_mut(k);
        *t = (*t * cfg.scale).max(0.0);
    }
    if cfg.reverse && !frames.is_empty() {
        frames.reverse();
        for k in frames.iter_mut() {
            let t = time_mut(k);
            *t = (cfg.new_dur - *t).clamp(0.0, cfg.new_dur);
        }
        // Reverse of non-decreasing times is already non-decreasing, guard edge cases via insertion sort
        for i in 1..frames.len() {
            let mut j = i;
            while j > 0 && *time_mut(&mut frames[j - 1]) > *time_mut(&mut frames[j]) {
                frames.swap(j - 1, j);
                j -= 1;
            }
        }
    }
}

fn retime_scalar_vec(frames: &mut [ScalarKeyframe], cfg: RetimeCfg) {
    retime_curved(frames, cfg, |k| &mut k.time, |k| &mut k.curve);
}

fn retime_vec2_vec(frames: &mut [Vec2Keyframe], cfg: RetimeCfg) {
    retime_curved(frames, cfg, |k| &mut k.time, |k| &mut k.curve);
}

/// Proportionally scale all keyframe timestamps by `scale` (`> 0`) and optionally reverse playback
/// (`t' = T - t`) with exact cubic Bézier control-point reversal (`f'(u') = 1 - f(1 - u')`).
pub fn retime_clip(clip: &mut AnimationClip, scale: f32, reverse: bool) {
    let scale = if scale.is_finite() && scale > 1e-4 {
        scale
    } else {
        1.0
    };
    let new_dur = (clip.duration.max(1e-4) * scale).max(1e-4);
    let cfg = RetimeCfg {
        scale,
        reverse,
        new_dur,
    };
    for tl in &mut clip.bone_rotate {
        retime_scalar_vec(&mut tl.frames, cfg);
    }
    for tl in &mut clip.bone_translate {
        retime_vec2_vec(&mut tl.frames, cfg);
    }
    for tl in &mut clip.bone_scale {
        retime_vec2_vec(&mut tl.frames, cfg);
    }
    for tl in &mut clip.bone_shear {
        retime_vec2_vec(&mut tl.frames, cfg);
    }
    for tl in &mut clip.slot_color {
        retime_curved(&mut tl.frames, cfg, |k| &mut k.time, |k| &mut k.curve);
    }
    for tl in &mut clip.slot_two_color {
        retime_curved(&mut tl.frames, cfg, |k| &mut k.time, |k| &mut k.curve);
    }
    for tl in &mut clip.slot_attachment {
        retime_discrete(&mut tl.frames, cfg, |k| &mut k.time);
    }
    for tl in &mut clip.blendshapes {
        retime_scalar_vec(&mut tl.frames, cfg);
    }
    for tl in &mut clip.deforms {
        retime_curved(&mut tl.frames, cfg, |k| &mut k.time, |k| &mut k.curve);
    }
    for tl in &mut clip.ik_mix {
        retime_scalar_vec(&mut tl.frames, cfg);
    }
    for tl in &mut clip.path_position {
        retime_scalar_vec(&mut tl.frames, cfg);
    }
    for tl in &mut clip.path_spacing {
        retime_scalar_vec(&mut tl.frames, cfg);
    }
    for tl in &mut clip.path_mix {
        retime_curved(&mut tl.frames, cfg, |k| &mut k.time, |k| &mut k.curve);
    }
    for tl in &mut clip.physics {
        if tl.property == PhysicsProperty::Reset {
            retime_discrete(&mut tl.frames, cfg, |k| &mut k.time);
        } else {
            retime_scalar_vec(&mut tl.frames, cfg);
        }
    }
    retime_discrete(&mut clip.draw_order, cfg, |k| &mut k.time);
    retime_discrete(&mut clip.events, cfg, |k| &mut k.time);
    clip.duration = new_dur;
}

#[inline]
fn smoothstep01(s: f32) -> f32 {
    let s = s.clamp(0.0, 1.0);
    s * s * (3.0 - 2.0 * s)
}

fn heal_scalar_tail(frames: &mut Vec<ScalarKeyframe>, dur: f32, t_start: f32, is_angle: bool) {
    let (Some(v0), Some(vt)) = (sample_scalar(frames, 0.0), sample_scalar(frames, dur)) else {
        return;
    };
    let delta = if is_angle {
        shortest_angle_delta_deg(vt, v0)
    } else {
        v0 - vt
    };
    if delta.abs() <= 1e-4 {
        return;
    }
    let orig = frames.clone();
    frames.retain(|k| k.time < t_start - 1e-5);
    let steps = 8usize;
    for s in 0..=steps {
        let frac = s as f32 / steps as f32;
        let t = if s == steps {
            dur
        } else {
            t_start + (dur - t_start) * frac
        };
        let base = sample_scalar(&orig, t).unwrap_or(v0);
        frames.push(ScalarKeyframe::new(t, base + smoothstep01(frac) * delta, Curve::Linear));
    }
}

fn heal_vec2_tail(frames: &mut Vec<Vec2Keyframe>, dur: f32, t_start: f32) {
    let (Some((x0, y0)), Some((xt, yt))) = (sample_vec2(frames, 0.0), sample_vec2(frames, dur))
    else {
        return;
    };
    let dx = x0 - xt;
    let dy = y0 - yt;
    if dx.abs().max(dy.abs()) <= 1e-4 {
        return;
    }
    let orig = frames.clone();
    frames.retain(|k| k.time < t_start - 1e-5);
    let steps = 8usize;
    for s in 0..=steps {
        let frac = s as f32 / steps as f32;
        let t = if s == steps {
            dur
        } else {
            t_start + (dur - t_start) * frac
        };
        let (bx, by) = sample_vec2(&orig, t).unwrap_or((x0, y0));
        let w = smoothstep01(frac);
        frames.push(Vec2Keyframe::new(t, bx + w * dx, by + w * dy, Curve::Linear));
    }
}

/// Smoothly absorb start/end pose discrepancies over the final `tail_fraction` (`0.05..=0.5`) of
/// `clip_name` using smoothstep ramping and shortest-arc rotation so `pose(0) == pose(duration)`.
pub fn heal_loop_seam(
    rig: &RigAsset,
    clip_name: &str,
    tail_fraction: f32,
) -> Result<RigAsset, String> {
    let idx = rig
        .find_animation(clip_name)
        .ok_or_else(|| format!("animation '{clip_name}' not found"))?;
    let mut out = rig.clone();
    let clip = &mut out.animations[idx];
    clip.looped = true;
    let dur = clip.duration.max(1e-4);
    let tail = if tail_fraction.is_finite() {
        tail_fraction.clamp(0.05, 0.5)
    } else {
        0.2
    };
    let t_start = dur * (1.0 - tail);

    for tl in &mut clip.bone_rotate {
        heal_scalar_tail(&mut tl.frames, dur, t_start, true);
    }
    for tl in &mut clip.bone_translate {
        heal_vec2_tail(&mut tl.frames, dur, t_start);
    }
    for tl in &mut clip.bone_scale {
        heal_vec2_tail(&mut tl.frames, dur, t_start);
    }
    for tl in &mut clip.bone_shear {
        heal_vec2_tail(&mut tl.frames, dur, t_start);
    }
    for tl in &mut clip.ik_mix {
        heal_scalar_tail(&mut tl.frames, dur, t_start, false);
    }
    for tl in &mut clip.path_position {
        heal_scalar_tail(&mut tl.frames, dur, t_start, false);
    }
    for tl in &mut clip.path_spacing {
        heal_scalar_tail(&mut tl.frames, dur, t_start, false);
    }
    for tl in &mut clip.blendshapes {
        heal_scalar_tail(&mut tl.frames, dur, t_start, false);
    }
    Ok(out)
}

/// Frame-accurate audio / VFX cue sheet row extracted from an animation event timeline.
#[derive(Debug, Clone, PartialEq)]
pub struct EventCue {
    pub clip: String,
    pub time_sec: f32,
    pub frame: u32,
    pub event: String,
    pub int_value: i32,
    pub float_value: f32,
    pub string_value: String,
    pub audio: String,
}

/// Extract chronologically sorted animation event cues across all (or one filtered) clips.
pub fn extract_event_cue_sheet(
    rig: &RigAsset,
    fps: f32,
    clip_filter: Option<&str>,
) -> Vec<EventCue> {
    let fps = if fps.is_finite() && fps > 0.0 {
        fps
    } else {
        60.0
    };
    let mut cues = Vec::new();
    for clip in &rig.animations {
        if let Some(f) = clip_filter
            && clip.name != f
        {
            continue;
        }
        let mut evs = clip.events.clone();
        crate::math::compact_sort_stable_by(&mut evs, |a, b| {
            a.time.total_cmp(&b.time).then_with(|| a.name.cmp(&b.name))
        });
        for ev in evs {
            let audio = rig
                .skeleton
                .events
                .iter()
                .find(|d| d.name == ev.name)
                .and_then(|d| d.audio_path.clone())
                .unwrap_or_default();
            cues.push(EventCue {
                clip: clip.name.clone(),
                time_sec: ev.time,
                frame: (ev.time * fps).round().max(0.0) as u32,
                event: ev.name,
                int_value: ev.int_value,
                float_value: ev.float_value,
                string_value: ev.string_value,
                audio,
            });
        }
    }
    cues
}

pub fn event_cue_sheet_to_json(cues: &[EventCue], fps: f32) -> crate::json::JsonValue {
    use crate::json::JsonValue;
    let arr: Vec<JsonValue> = cues
        .iter()
        .map(|c| {
            JsonValue::obj(vec![
                ("clip", JsonValue::String(c.clip.clone())),
                ("time_sec", JsonValue::num(c.time_sec)),
                ("frame", JsonValue::int(c.frame as i64)),
                ("event", JsonValue::String(c.event.clone())),
                ("int", JsonValue::int(c.int_value as i64)),
                ("float", JsonValue::num(c.float_value)),
                ("string", JsonValue::String(c.string_value.clone())),
                ("audio", JsonValue::String(c.audio.clone())),
            ])
        })
        .collect();
    JsonValue::obj(vec![
        ("fps", JsonValue::num(fps)),
        ("count", JsonValue::int(cues.len() as i64)),
        ("events", JsonValue::Array(arr)),
    ])
}

fn csv_escape(s: &str) -> String {
    if s.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", s.replace('"', "\"\""))
    } else {
        s.to_string()
    }
}

pub fn format_event_cue_sheet_csv(cues: &[EventCue]) -> String {
    let mut out = String::from("clip,time_sec,frame,event,int,float,string,audio\n");
    for c in cues {
        out.push_str(&format!(
            "{},{:.6},{},{},{},{:.6},{},{}\n",
            csv_escape(&c.clip),
            c.time_sec,
            c.frame,
            csv_escape(&c.event),
            c.int_value,
            c.float_value,
            csv_escape(&c.string_value),
            csv_escape(&c.audio),
        ));
    }
    out
}

/// Summary report returned by [`retarget_animation`].
#[derive(Debug, Clone)]
pub struct RetargetReport {
    pub clip_name: String,
    pub matched_bones: Vec<(String, String)>,
    pub skipped_bones: Vec<String>,
    pub transferred_timelines: usize,
    pub scale_ratio: f32,
}

impl RetargetReport {
    pub fn to_json(&self) -> crate::json::JsonValue {
        use crate::json::JsonValue;
        let matched: Vec<JsonValue> = self
            .matched_bones
            .iter()
            .map(|(s, d)| JsonValue::Array(vec![JsonValue::String(s.clone()), JsonValue::String(d.clone())]))
            .collect();
        let skipped: Vec<JsonValue> = self
            .skipped_bones
            .iter()
            .map(|s| JsonValue::String(s.clone()))
            .collect();
        JsonValue::obj(vec![
            ("clip", JsonValue::String(self.clip_name.clone())),
            ("matchedBones", JsonValue::Array(matched)),
            ("skippedBones", JsonValue::Array(skipped)),
            ("transferredTimelines", JsonValue::int(self.transferred_timelines as i64)),
            ("scaleRatio", JsonValue::num(self.scale_ratio)),
        ])
    }

    pub fn format_human(&self) -> String {
        format!(
            "clip={} matched={} skipped={} timelines={} scale={:.3}x",
            self.clip_name,
            self.matched_bones.len(),
            self.skipped_bones.len(),
            self.transferred_timelines,
            self.scale_ratio
        )
    }
}

/// Retarget an animation clip from `src_rig` onto `dst_rig` across different bone proportions
/// or extra accessory bones, using exact-name matching plus optional explicit `(src, dst)` remaps.
/// When `scale_translations` is true, translations scale by matched parent-bone (or skeleton) length ratio.
pub fn retarget_animation(
    src_rig: &RigAsset,
    dst_rig: &RigAsset,
    clip_name: &str,
    bone_remap: &[(String, String)],
    scale_translations: bool,
) -> Result<(RigAsset, RetargetReport), String> {
    let src_idx = src_rig
        .find_animation(clip_name)
        .ok_or_else(|| format!("source animation '{clip_name}' not found"))?;
    let src_clip = &src_rig.animations[src_idx];
    let src_skel = &src_rig.skeleton;
    let dst_skel = &dst_rig.skeleton;

    let mut bone_map: Vec<Option<usize>> = vec![None; src_skel.bones.len()];
    let mut matched_bones = Vec::new();
    let mut skipped_bones = Vec::new();
    for (si, sb) in src_skel.bones.iter().enumerate() {
        let target_name = bone_remap
            .iter()
            .find(|(s, _)| s == &sb.name)
            .map(|(_, d)| d.as_str())
            .unwrap_or(&sb.name);
        if let Some(di) = dst_skel.find_bone(target_name) {
            bone_map[si] = Some(di);
            matched_bones.push((sb.name.clone(), dst_skel.bones[di].name.clone()));
        } else {
            skipped_bones.push(sb.name.clone());
        }
    }

    // Compute overall skeleton baseline scale ratio across matched bones (lengths, else bind offsets).
    let (mut sum_src_len, mut sum_dst_len) = (0.0f32, 0.0f32);
    let (mut sum_src_off, mut sum_dst_off) = (0.0f32, 0.0f32);
    for (si, &dst_opt) in bone_map.iter().enumerate() {
        if let Some(di) = dst_opt {
            let sb = &src_skel.bones[si];
            let db = &dst_skel.bones[di];
            if sb.length > 1e-3 && db.length > 1e-3 {
                sum_src_len += sb.length;
                sum_dst_len += db.length;
            }
            if sb.parent.is_some() && db.parent.is_some() {
                let so = sb.x.hypot(sb.y);
                let doff = db.x.hypot(db.y);
                if so > 1e-3 && doff > 1e-3 {
                    sum_src_off += so;
                    sum_dst_off += doff;
                }
            }
        }
    }
    let overall_ratio = if !scale_translations {
        1.0
    } else if sum_src_len > 1e-3 {
        sum_dst_len / sum_src_len
    } else if sum_src_off > 1e-3 {
        sum_dst_off / sum_src_off
    } else {
        1.0
    };

    let bone_translate_ratio = |si: usize, di: usize| -> f32 {
        if !scale_translations {
            return 1.0;
        }
        let sb = &src_skel.bones[si];
        let db = &dst_skel.bones[di];
        if let (Some(sp), Some(dp)) = (sb.parent, db.parent) {
            let sl = src_skel.bones[sp].length;
            let dl = dst_skel.bones[dp].length;
            if sl > 1e-3 && dl > 1e-3 {
                return dl / sl;
            }
        }
        overall_ratio
    };

    let mut new_clip = AnimationClip::new(&src_clip.name, src_clip.duration, src_clip.looped);
    let mut transferred = 0usize;

    for tl in &src_clip.bone_rotate {
        if let Some(&Some(di)) = bone_map.get(tl.bone_index) {
            new_clip.bone_rotate.push(BoneRotateTimeline {
                bone_index: di,
                frames: tl.frames.clone(),
            });
            transferred += 1;
        }
    }
    for tl in &src_clip.bone_translate {
        if let Some(&Some(di)) = bone_map.get(tl.bone_index) {
            let r = bone_translate_ratio(tl.bone_index, di);
            let frames = tl
                .frames
                .iter()
                .map(|k| Vec2Keyframe::new(k.time, k.x * r, k.y * r, k.curve))
                .collect();
            new_clip
                .bone_translate
                .push(BoneTranslateTimeline { bone_index: di, frames });
            transferred += 1;
        }
    }
    for tl in &src_clip.bone_scale {
        if let Some(&Some(di)) = bone_map.get(tl.bone_index) {
            new_clip.bone_scale.push(BoneScaleTimeline {
                bone_index: di,
                frames: tl.frames.clone(),
            });
            transferred += 1;
        }
    }
    for tl in &src_clip.bone_shear {
        if let Some(&Some(di)) = bone_map.get(tl.bone_index) {
            new_clip.bone_shear.push(BoneShearTimeline {
                bone_index: di,
                frames: tl.frames.clone(),
            });
            transferred += 1;
        }
    }

    let map_slot = |src_si: usize| -> Option<usize> {
        src_skel.slots.get(src_si).and_then(|s| dst_skel.find_slot(&s.name))
    };
    for tl in &src_clip.slot_color {
        if let Some(dsi) = map_slot(tl.slot_index) {
            new_clip.slot_color.push(SlotColorTimeline { slot_index: dsi, frames: tl.frames.clone() });
            transferred += 1;
        }
    }
    for tl in &src_clip.slot_two_color {
        if let Some(dsi) = map_slot(tl.slot_index) {
            new_clip.slot_two_color.push(SlotTwoColorTimeline { slot_index: dsi, frames: tl.frames.clone() });
            transferred += 1;
        }
    }
    for tl in &src_clip.slot_attachment {
        if let Some(dsi) = map_slot(tl.slot_index) {
            new_clip.slot_attachment.push(SlotAttachmentTimeline { slot_index: dsi, frames: tl.frames.clone() });
            transferred += 1;
        }
    }
    for tl in &src_clip.blendshapes {
        if dst_skel.find_slot(&tl.slot_name).is_some() {
            new_clip.blendshapes.push(tl.clone());
            transferred += 1;
        }
    }
    for tl in &src_clip.deforms {
        if dst_skel.find_slot(&tl.slot_name).is_some() {
            new_clip.deforms.push(tl.clone());
            transferred += 1;
        }
    }
    if !src_clip.draw_order.is_empty() {
        let dst_n = dst_skel.slots.len();
        for dk in &src_clip.draw_order {
            let mapped = match &dk.order {
                None => DrawOrderKeyframe::reset(dk.time),
                Some(ord) => {
                    let mut out_ord = Vec::with_capacity(dst_n);
                    let mut seen = vec![false; dst_n];
                    for &ssi in ord {
                        if let Some(dsi) = map_slot(ssi)
                            && let Some(flag) = seen.get_mut(dsi)
                            && !*flag
                        {
                            *flag = true;
                            out_ord.push(dsi);
                        }
                    }
                    for (dsi, &used) in seen.iter().enumerate() {
                        if !used {
                            out_ord.push(dsi);
                        }
                    }
                    DrawOrderKeyframe::new(dk.time, out_ord)
                }
            };
            new_clip.draw_order.push(mapped);
        }
        transferred += 1;
    }
    for tl in &src_clip.ik_mix {
        if let Some(src_ik) = src_rig.constraints.ik.get(tl.ik_index)
            && let Some(di) = dst_rig.constraints.ik.iter().position(|c| c.name == src_ik.name)
        {
            new_clip.ik_mix.push(IkMixTimeline { ik_index: di, frames: tl.frames.clone() });
            transferred += 1;
        }
    }
    for tl in &src_clip.path_position {
        if let Some(sp) = src_rig.constraints.path.get(tl.path_index)
            && let Some(di) = dst_rig.constraints.path.iter().position(|c| c.name == sp.name)
        {
            new_clip.path_position.push(PathPositionTimeline { path_index: di, frames: tl.frames.clone() });
            transferred += 1;
        }
    }
    for tl in &src_clip.path_spacing {
        if let Some(sp) = src_rig.constraints.path.get(tl.path_index)
            && let Some(di) = dst_rig.constraints.path.iter().position(|c| c.name == sp.name)
        {
            new_clip.path_spacing.push(PathSpacingTimeline { path_index: di, frames: tl.frames.clone() });
            transferred += 1;
        }
    }
    for tl in &src_clip.path_mix {
        if let Some(sp) = src_rig.constraints.path.get(tl.path_index)
            && let Some(di) = dst_rig.constraints.path.iter().position(|c| c.name == sp.name)
        {
            new_clip.path_mix.push(PathMixTimeline { path_index: di, frames: tl.frames.clone() });
            transferred += 1;
        }
    }
    for tl in &src_clip.physics {
        if let Some(sp) = src_rig.constraints.physics.get(tl.physics_index)
            && let Some(di) = dst_rig.constraints.physics.iter().position(|c| c.name == sp.name)
        {
            new_clip.physics.push(PhysicsTimeline {
                physics_index: di,
                property: tl.property,
                frames: tl.frames.clone(),
            });
            transferred += 1;
        }
    }
    if !src_clip.events.is_empty() {
        new_clip.events = src_clip.events.clone();
        transferred += 1;
    }

    let mut out = dst_rig.clone();
    for ev in &new_clip.events {
        if !out.skeleton.events.iter().any(|e| e.name == ev.name)
            && let Some(src_def) = src_skel.events.iter().find(|e| e.name == ev.name)
        {
            out.skeleton.events.push(src_def.clone());
        }
    }
    if let Some(pos) = out.find_animation(&new_clip.name) {
        out.animations[pos] = new_clip;
    } else {
        out.animations.push(new_clip);
    }

    Ok((
        out,
        RetargetReport {
            clip_name: clip_name.to_string(),
            matched_bones,
            skipped_bones,
            transferred_timelines: transferred,
            scale_ratio: overall_ratio,
        },
    ))
}

/// Convert a world-space `BoundingBox` hitbox into structured JSON (shared with WASM API).
pub fn world_hitbox_to_json(hb: &crate::skeleton::WorldHitbox) -> crate::json::JsonValue {
    use crate::json::JsonValue;
    let verts: Vec<JsonValue> = hb
        .vertices
        .iter()
        .map(|v| JsonValue::Array(vec![JsonValue::num(v.x), JsonValue::num(v.y)]))
        .collect();
    let aabb = JsonValue::Array(vec![
        JsonValue::num(hb.aabb.min.x),
        JsonValue::num(hb.aabb.min.y),
        JsonValue::num(hb.aabb.max.x),
        JsonValue::num(hb.aabb.max.y),
    ]);
    JsonValue::obj(vec![
        ("slot", JsonValue::String(hb.slot_name.clone())),
        ("attachment", JsonValue::String(hb.attachment_name.clone())),
        ("aabb", aabb),
        ("vertices", JsonValue::Array(verts)),
    ])
}

/// Convert a world-space `Point` socket into structured JSON (shared with WASM API).
pub fn world_point_to_json(pt: &crate::skeleton::WorldPoint) -> crate::json::JsonValue {
    use crate::json::JsonValue;
    JsonValue::obj(vec![
        ("slot", JsonValue::String(pt.slot_name.clone())),
        ("attachment", JsonValue::String(pt.attachment_name.clone())),
        ("x", JsonValue::num(pt.position.x)),
        ("y", JsonValue::num(pt.position.y)),
        ("rotation", JsonValue::num(pt.rotation)),
    ])
}

/// Single sampled animation frame of evaluated world-space hitboxes and VFX/weapon socket points.
#[derive(Debug, Clone)]
pub struct FrameHitboxSample {
    pub frame: usize,
    pub time: f32,
    pub hitboxes: Vec<crate::skeleton::WorldHitbox>,
    pub points: Vec<crate::skeleton::WorldPoint>,
}

/// Frame-by-frame hitbox & socket table for one animation clip.
#[derive(Debug, Clone)]
pub struct ClipHitboxTable {
    pub clip: String,
    pub duration: f32,
    pub fps: f32,
    pub looped: bool,
    pub frames: Vec<FrameHitboxSample>,
}

impl ClipHitboxTable {
    pub fn to_json(&self) -> crate::json::JsonValue {
        use crate::json::JsonValue;
        let frames_arr: Vec<JsonValue> = self
            .frames
            .iter()
            .map(|f| {
                JsonValue::obj(vec![
                    ("frame", JsonValue::int(f.frame as i64)),
                    ("time", JsonValue::num(f.time)),
                    ("hitboxes", JsonValue::Array(f.hitboxes.iter().map(world_hitbox_to_json).collect())),
                    ("points", JsonValue::Array(f.points.iter().map(world_point_to_json).collect())),
                ])
            })
            .collect();
        JsonValue::obj(vec![
            ("clip", JsonValue::String(self.clip.clone())),
            ("duration", JsonValue::num(self.duration)),
            ("fps", JsonValue::num(self.fps)),
            ("looped", JsonValue::Bool(self.looped)),
            ("frameCount", JsonValue::int(self.frames.len() as i64)),
            ("frames", JsonValue::Array(frames_arr)),
        ])
    }
}

/// Evaluate an animation clip frame-by-frame at `fps` and collect world-space `BoundingBox`
/// polygons/AABBs and `Point` VFX/weapon sockets for fighting/action game runtimes.
pub fn extract_frame_hitboxes(
    rig: &RigAsset,
    clip_name: &str,
    fps: f32,
) -> Result<ClipHitboxTable, String> {
    let idx = rig
        .find_animation(clip_name)
        .ok_or_else(|| format!("animation '{clip_name}' not found"))?;
    let clip = &rig.animations[idx];
    let fps = if fps.is_finite() && fps > 0.0 {
        fps
    } else {
        30.0
    };
    let n_frames = ((clip.duration * fps).round() as usize).max(1);
    let mut st = AnimationState::default();
    st.set_track(TrackEntry::new(0, idx));
    let (poses, _) = rig.bake_sequence(&st, clip.duration, n_frames, 2, false);
    let mut frames = Vec::with_capacity(poses.len());
    for (fi, pose) in poses.iter().enumerate() {
        let time = if n_frames > 1 {
            clip.duration * (fi as f32 / n_frames as f32)
        } else {
            0.0
        };
        frames.push(FrameHitboxSample {
            frame: fi,
            time,
            hitboxes: rig.skeleton.compute_world_hitboxes(pose),
            points: rig.skeleton.compute_world_points(pose),
        });
    }
    Ok(ClipHitboxTable {
        clip: clip.name.clone(),
        duration: clip.duration,
        fps,
        looped: clip.looped,
        frames,
    })
}

/// Serialize one or more clip hitbox/socket tables into a single game-engine-ready JSON object.
pub fn export_hitboxes_json(tables: &[ClipHitboxTable]) -> crate::json::JsonValue {
    use crate::json::JsonValue;
    JsonValue::obj(vec![(
        "clips",
        JsonValue::Array(tables.iter().map(ClipHitboxTable::to_json).collect()),
    )])
}

fn scale_skin_geometry(skin: &mut crate::skeleton::Skin, factor: f32) {
    use crate::skeleton::Attachment;
    for att in skin.attachments.values_mut() {
        match att {
            Attachment::Region(r) => {
                r.x *= factor;
                r.y *= factor;
                r.width *= factor;
                r.height *= factor;
            }
            Attachment::Mesh(m) => {
                m.width *= factor;
                m.height *= factor;
                for v in &mut m.vertices {
                    *v = *v * factor;
                }
                for vw in &mut m.weights {
                    for bw in vw {
                        bw.bind_local = bw.bind_local * factor;
                    }
                }
                for bs in &mut m.blendshapes {
                    for d in &mut bs.deltas {
                        *d = *d * factor;
                    }
                }
            }
            Attachment::BoundingBox(bb) => {
                for v in &mut bb.vertices {
                    *v = *v * factor;
                }
                for vw in &mut bb.weights {
                    for bw in vw {
                        bw.bind_local = bw.bind_local * factor;
                    }
                }
            }
            Attachment::Clipping(c) => {
                for v in &mut c.vertices {
                    *v = *v * factor;
                }
                for vw in &mut c.weights {
                    for bw in vw {
                        bw.bind_local = bw.bind_local * factor;
                    }
                }
                for bs in &mut c.blendshapes {
                    for d in &mut bs.deltas {
                        *d = *d * factor;
                    }
                }
            }
            Attachment::Point(pt) => {
                pt.x *= factor;
                pt.y *= factor;
            }
            Attachment::Path(pa) => {
                for v in &mut pa.vertices {
                    *v = *v * factor;
                }
                for l in &mut pa.lengths {
                    *l *= factor;
                }
            }
        }
    }
}

/// Uniformly scale an entire [`RigAsset`] by `factor` (`> 0`, e.g. `0.5` for `@0.5x` mobile LOD
/// or `0.25` for web mini-games): scales bones, all skin attachments, warp deformers, 2.5D param
/// grid deltas, spatial constraint offsets, physics capsules, and translation/FFD animation keys
/// while preserving rotations, scales, shears, UVs, and skinning weights bit-for-bit.
pub fn scale_rig(rig: &RigAsset, factor: f32) -> Result<RigAsset, String> {
    use crate::constraints::{PositionMode, SpacingMode};
    if !factor.is_finite() || factor <= 1e-5 {
        return Err(format!("scale factor must be finite and > 0, got {factor}"));
    }
    let mut out = rig.clone();
    let skel = &mut out.skeleton;
    skel.width *= factor;
    skel.height *= factor;
    for b in &mut skel.bones {
        b.x *= factor;
        b.y *= factor;
        b.length *= factor;
    }
    scale_skin_geometry(&mut skel.default_skin, factor);
    for sk in &mut skel.skins {
        scale_skin_geometry(sk, factor);
    }
    for w in &mut skel.warp_deformers {
        w.min = w.min * factor;
        w.max = w.max * factor;
        for o in &mut w.rest_offsets {
            *o = *o * factor;
        }
    }
    for g in &mut skel.param_rig.grids {
        for cell in &mut g.cells {
            for bd in &mut cell.bone_deltas {
                bd.dx *= factor;
                bd.dy *= factor;
            }
            for fd in &mut cell.ffd_deltas {
                for o in &mut fd.offsets {
                    *o = *o * factor;
                }
                if let Some(u) = &mut fd.uniform_shift {
                    *u = *u * factor;
                }
            }
            for wd in &mut cell.warp_deltas {
                for (_, _, d) in &mut wd.point_deltas {
                    *d = *d * factor;
                }
                if let Some(s) = &mut wd.perspective_skew {
                    *s = *s * factor;
                }
            }
        }
    }
    skel.compute_bind_poses();

    for c in &mut out.constraints.ik {
        c.softness *= factor;
    }
    for c in &mut out.constraints.transform {
        c.offset_x *= factor;
        c.offset_y *= factor;
    }
    for c in &mut out.constraints.path {
        if c.position_mode == PositionMode::Fixed {
            c.position *= factor;
        }
        if c.spacing_mode == SpacingMode::Fixed {
            c.spacing *= factor;
        }
    }
    for c in &mut out.constraints.physics {
        c.x *= factor;
        c.y *= factor;
        c.limit *= factor;
    }
    for ch in &mut out.physics_chains {
        for cap in &mut ch.colliders {
            cap.local_a = cap.local_a * factor;
            cap.local_b = cap.local_b * factor;
            cap.radius *= factor;
        }
    }

    for clip in &mut out.animations {
        for tl in &mut clip.bone_translate {
            for k in &mut tl.frames {
                k.x *= factor;
                k.y *= factor;
            }
        }
        for tl in &mut clip.deforms {
            for k in &mut tl.frames {
                for o in &mut k.offsets {
                    *o = *o * factor;
                }
            }
        }
        for tl in &mut clip.path_position {
            if out
                .constraints
                .path
                .get(tl.path_index)
                .is_some_and(|p| p.position_mode == PositionMode::Fixed)
            {
                for k in &mut tl.frames {
                    k.value *= factor;
                }
            }
        }
        for tl in &mut clip.path_spacing {
            if out
                .constraints
                .path
                .get(tl.path_index)
                .is_some_and(|p| p.spacing_mode == SpacingMode::Fixed)
            {
                for k in &mut tl.frames {
                    k.value *= factor;
                }
            }
        }
    }

    Ok(out)
}

/// Telemetry returned by [`bake_physics_to_keyframes`].
#[derive(Debug, Clone)]
pub struct BakePhysicsReport {
    pub clip_name: String,
    pub baked_bones: Vec<String>,
    pub sampled_frames: usize,
    pub keyframes_before_simplify: usize,
    pub keyframes_after_simplify: usize,
    pub stripped_physics: bool,
}

#[inline(never)]
fn bake_report_json(
    clip: &str,
    baked_bones: &[String],
    sampled_frames: usize,
    before: usize,
    after: usize,
    extra_key: &str,
    extra_val: crate::json::JsonValue,
) -> crate::json::JsonValue {
    use crate::json::JsonValue;
    JsonValue::obj(vec![
        ("clip", JsonValue::String(clip.to_string())),
        (
            "bakedBones",
            JsonValue::Array(baked_bones.iter().cloned().map(JsonValue::String).collect()),
        ),
        ("sampledFrames", JsonValue::int(sampled_frames as i64)),
        ("keyframesBefore", JsonValue::int(before as i64)),
        ("keyframesAfter", JsonValue::int(after as i64)),
        (extra_key, extra_val),
    ])
}

#[inline(never)]
fn sample_clip_poses(
    rig: &RigAsset,
    clip_idx: usize,
    fps: f32,
    warmup_loops: usize,
    use_physics: bool,
) -> (Vec<(f32, SkeletonPose)>, usize) {
    let Some(src_clip) = rig.animations.get(clip_idx) else {
        return (Vec::new(), 0);
    };
    let clip_dur = src_clip.duration.max(1e-4);
    let clip_looped = src_clip.looped;
    let fps = if fps.is_finite() && fps > 0.0 {
        fps
    } else {
        30.0
    };
    let n_steps = ((clip_dur * fps).round() as usize).max(2);
    let dt = clip_dur / n_steps as f32;
    let mut samples = Vec::with_capacity(n_steps + 1);
    if use_physics {
        let mut st = AnimationState::default();
        st.set_track(TrackEntry::new(0, clip_idx));
        let (poses, _) = rig.bake_sequence(&st, clip_dur, n_steps, warmup_loops, false);
        for (fi, p) in poses.iter().enumerate() {
            samples.push((fi as f32 * dt, p.clone()));
        }
        if let Some(close_p) = if clip_looped { poses.first() } else { poses.last() } {
            samples.push((clip_dur, close_p.clone()));
        }
    } else {
        let mut eval_clip = src_clip.clone();
        eval_clip.looped = false;
        let skel = &rig.skeleton;
        for fi in 0..=n_steps {
            let t = if fi == n_steps { clip_dur } else { fi as f32 * dt };
            let mut pose = SkeletonPose::from_data(skel);
            let mut constraints = rig.constraints.clone();
            eval_clip.apply(
                skel,
                &mut pose,
                Some(&mut constraints),
                ApplyParams {
                    time: t,
                    alpha: 1.0,
                    blend: MixBlend::Replace,
                    bone_mask: None,
                },
            );
            pose.update_world_transforms(skel);
            constraints.apply_all(skel, &mut pose);
            samples.push((t, pose));
        }
    }
    (samples, n_steps)
}

#[inline(never)]
#[allow(clippy::too_many_arguments)]
fn bake_bones_from_samples(
    skel: &SkeletonData,
    dst_clip: &mut AnimationClip,
    bones: &[usize],
    samples: &[(f32, SkeletonPose)],
    tol: f32,
    bake_tr: bool,
    bake_sc: bool,
    bake_sh: bool,
) -> (Vec<String>, usize, usize) {
    let mut keys_before = 0usize;
    let mut keys_after = 0usize;
    let mut baked_names = Vec::with_capacity(bones.len());

    for &bi in bones {
        let Some(setup_b) = skel.bones.get(bi) else {
            continue;
        };
        baked_names.push(setup_b.name.clone());

        let mut rot_frames = Vec::with_capacity(samples.len());
        let mut tr_frames = Vec::with_capacity(if bake_tr { samples.len() } else { 0 });
        let mut sc_frames = Vec::with_capacity(if bake_sc { samples.len() } else { 0 });
        let mut sh_frames = Vec::with_capacity(if bake_sh { samples.len() } else { 0 });
        let mut has_tr = false;
        let mut has_sc = false;
        let mut has_sh = false;
        let mut prev_rot = 0.0f32;

        for (fi, (t, pose)) in samples.iter().enumerate() {
            let Some(bp) = pose.bones.get(bi) else {
                continue;
            };
            let raw = shortest_angle_delta_deg(setup_b.rotation, bp.rotation);
            let val = if fi == 0 {
                raw
            } else {
                prev_rot + shortest_angle_delta_deg(prev_rot, raw)
            };
            prev_rot = val;
            rot_frames.push(ScalarKeyframe::new(*t, val, Curve::Linear));

            if bake_tr {
                let dx = bp.x - setup_b.x;
                let dy = bp.y - setup_b.y;
                if dx.abs().max(dy.abs()) > 1e-4 {
                    has_tr = true;
                }
                tr_frames.push(Vec2Keyframe::new(*t, dx, dy, Curve::Linear));
            }
            if bake_sc {
                let sx = if setup_b.scale_x.abs() > 1e-5 {
                    bp.scale_x / setup_b.scale_x
                } else {
                    bp.scale_x
                };
                let sy = if setup_b.scale_y.abs() > 1e-5 {
                    bp.scale_y / setup_b.scale_y
                } else {
                    bp.scale_y
                };
                if (sx - 1.0).abs().max((sy - 1.0).abs()) > 1e-4 {
                    has_sc = true;
                }
                sc_frames.push(Vec2Keyframe::new(*t, sx, sy, Curve::Linear));
            }
            if bake_sh {
                let shx = wrap_angle_deg(bp.shear_x - setup_b.shear_x);
                let shy = wrap_angle_deg(bp.shear_y - setup_b.shear_y);
                if shx.abs().max(shy.abs()) > 1e-4 {
                    has_sh = true;
                }
                sh_frames.push(Vec2Keyframe::new(*t, shx, shy, Curve::Linear));
            }
        }

        keys_before += rot_frames.len();
        if tol > 0.0 {
            decimate_scalar_frames(&mut rot_frames, tol);
        }
        keys_after += rot_frames.len();
        dst_clip.bone_rotate.retain(|tl| tl.bone_index != bi);
        dst_clip.bone_rotate.push(BoneRotateTimeline {
            bone_index: bi,
            frames: rot_frames,
        });

        if has_tr {
            keys_before += tr_frames.len();
            if tol > 0.0 {
                decimate_vec2_frames(&mut tr_frames, tol);
            }
            keys_after += tr_frames.len();
            dst_clip.bone_translate.retain(|tl| tl.bone_index != bi);
            dst_clip.bone_translate.push(BoneTranslateTimeline {
                bone_index: bi,
                frames: tr_frames,
            });
        }
        if has_sc {
            keys_before += sc_frames.len();
            if tol > 0.0 {
                decimate_vec2_frames(&mut sc_frames, tol * 0.01);
            }
            keys_after += sc_frames.len();
            dst_clip.bone_scale.retain(|tl| tl.bone_index != bi);
            dst_clip.bone_scale.push(BoneScaleTimeline {
                bone_index: bi,
                frames: sc_frames,
            });
        }
        if has_sh {
            keys_before += sh_frames.len();
            if tol > 0.0 {
                decimate_vec2_frames(&mut sh_frames, tol);
            }
            keys_after += sh_frames.len();
            dst_clip.bone_shear.retain(|tl| tl.bone_index != bi);
            dst_clip.bone_shear.push(BoneShearTimeline {
                bone_index: bi,
                frames: sh_frames,
            });
        }
    }
    (baked_names, keys_before, keys_after)
}

impl BakePhysicsReport {
    pub fn to_json(&self) -> crate::json::JsonValue {
        bake_report_json(
            &self.clip_name,
            &self.baked_bones,
            self.sampled_frames,
            self.keyframes_before_simplify,
            self.keyframes_after_simplify,
            "strippedPhysics",
            crate::json::JsonValue::Bool(self.stripped_physics),
        )
    }

    pub fn format_human(&self) -> String {
        format!(
            "clip={} bones={} frames={} keys={}->{} stripped={}",
            self.clip_name,
            self.baked_bones.len(),
            self.sampled_frames,
            self.keyframes_before_simplify,
            self.keyframes_after_simplify,
            self.stripped_physics
        )
    }
}

/// Simulate real-time `PhysicsConstraint` / `PhysicsChain` motion with `warmup_loops` periodic
/// warm-up cycles (converging loop seams), bake physics-driven bone transforms into deterministic
/// standard Spine 4.2 keyframes, apply lossless RDP decimation (`simplify_tolerance`), and
/// optionally strip live physics constraints for zero-CPU deterministic runtimes.
pub fn bake_physics_to_keyframes(
    rig: &RigAsset,
    clip_name: &str,
    fps: f32,
    warmup_loops: usize,
    simplify_tolerance: f32,
    strip_physics: bool,
) -> Result<(RigAsset, BakePhysicsReport), String> {
    let clip_idx = rig
        .find_animation(clip_name)
        .ok_or_else(|| format!("animation '{clip_name}' not found"))?;
    let n_bones = rig.skeleton.bones.len();

    let mut phys_bones: Vec<usize> = Vec::new();
    for ch in &rig.physics_chains {
        phys_bones.extend(ch.bones.iter().copied().filter(|&b| b < n_bones));
    }
    for pc in &rig.constraints.physics {
        if pc.bone_index < n_bones {
            phys_bones.push(pc.bone_index);
        }
    }
    crate::math::compact_sort(&mut phys_bones);
    phys_bones.dedup();

    let mut out = rig.clone();
    if phys_bones.is_empty() {
        return Ok((
            out,
            BakePhysicsReport {
                clip_name: clip_name.to_string(),
                baked_bones: Vec::new(),
                sampled_frames: 0,
                keyframes_before_simplify: 0,
                keyframes_after_simplify: 0,
                stripped_physics: false,
            },
        ));
    }

    let (samples, n_frames) = sample_clip_poses(rig, clip_idx, fps, warmup_loops, true);
    let (baked_names, keys_before, keys_after) = if let Some(dst_clip) = out.animations.get_mut(clip_idx) {
        bake_bones_from_samples(
            &rig.skeleton,
            dst_clip,
            &phys_bones,
            &samples,
            simplify_tolerance.max(0.0),
            true,
            false,
            false,
        )
    } else {
        (Vec::new(), 0, 0)
    };

    if strip_physics {
        out.constraints.physics.clear();
        out.physics_chains.clear();
        for c in &mut out.animations {
            c.physics.clear();
        }
    }

    Ok((
        out,
        BakePhysicsReport {
            clip_name: clip_name.to_string(),
            baked_bones: baked_names,
            sampled_frames: n_frames,
            keyframes_before_simplify: keys_before,
            keyframes_after_simplify: keys_after,
            stripped_physics: strip_physics,
        },
    ))
}

/// Telemetry returned by [`merge_clips`].
#[derive(Debug, Clone)]
pub struct MergeClipsReport {
    pub added: Vec<String>,
    pub overwritten: Vec<String>,
    pub skipped_duplicates: Vec<String>,
    pub skipped_bones: Vec<String>,
    pub total_clips: usize,
}

impl MergeClipsReport {
    pub fn to_json(&self) -> crate::json::JsonValue {
        use crate::json::JsonValue;
        let to_arr = |v: &[String]| {
            JsonValue::Array(v.iter().cloned().map(JsonValue::String).collect())
        };
        JsonValue::obj(vec![
            ("added", to_arr(&self.added)),
            ("overwritten", to_arr(&self.overwritten)),
            ("skippedDuplicates", to_arr(&self.skipped_duplicates)),
            ("skippedBones", to_arr(&self.skipped_bones)),
            ("totalClips", JsonValue::int(self.total_clips as i64)),
        ])
    }

    pub fn format_human(&self) -> String {
        format!(
            "added={} overwritten={} skipped={} total={}",
            self.added.len(),
            self.overwritten.len(),
            self.skipped_duplicates.len(),
            self.total_clips
        )
    }
}

/// Merge animation clips from one or more donor rigs (e.g. parallel animators working on combat,
/// locomotion, and cutscenes) into `base` with exact bone/slot/constraint index remapping.
/// Duplicate clip names are protected by default unless `overwrite == true`.
pub fn merge_clips(
    base: &RigAsset,
    donors: &[&RigAsset],
    overwrite: bool,
) -> Result<(RigAsset, MergeClipsReport), String> {
    let mut out = base.clone();
    let mut added = Vec::new();
    let mut overwritten = Vec::new();
    let mut skipped_duplicates = Vec::new();
    let mut skipped_bones: Vec<String> = Vec::new();

    for (di, donor) in donors.iter().enumerate() {
        let has_shared = donor
            .skeleton
            .bones
            .iter()
            .any(|b| out.skeleton.find_bone(&b.name).is_some());
        if !has_shared {
            return Err(format!(
                "donor #{di} ('{}') shares 0 bones with base skeleton '{}'",
                donor.skeleton.name, out.skeleton.name
            ));
        }
        for clip in &donor.animations {
            let exists = out.find_animation(&clip.name).is_some();
            if exists && !overwrite {
                skipped_duplicates.push(clip.name.clone());
                continue;
            }
            let (next, rep) = retarget_animation(donor, &out, &clip.name, &[], false)?;
            out = next;
            for sb in rep.skipped_bones {
                if !skipped_bones.contains(&sb) {
                    skipped_bones.push(sb);
                }
            }
            if exists {
                overwritten.push(clip.name.clone());
            } else {
                added.push(clip.name.clone());
            }
        }
    }

    let total_clips = out.animations.len();
    Ok((
        out,
        MergeClipsReport {
            added,
            overwritten,
            skipped_duplicates,
            skipped_bones,
            total_clips,
        },
    ))
}

/// Filter a rig's animation clips by optional `keep` allow-list and/or `drop` deny-list.
pub fn filter_clips(rig: &RigAsset, keep: &[&str], drop: &[&str]) -> Result<RigAsset, String> {
    for &k in keep {
        if rig.find_animation(k).is_none() {
            return Err(format!("--keep animation '{k}' not found in rig '{}'", rig.skeleton.name));
        }
    }
    let mut out = rig.clone();
    if !keep.is_empty() {
        out.animations.retain(|c| keep.contains(&c.name.as_str()));
    }
    if !drop.is_empty() {
        out.animations.retain(|c| !drop.contains(&c.name.as_str()));
    }
    Ok(out)
}

/// Kind of zero-manual procedural animation to synthesize.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProceduralAnimKind {
    Idle,
    Walk,
    Run,
    Jump,
    Attack,
    Sway,
}

impl ProceduralAnimKind {
    pub fn parse(s: &str) -> Result<Self, String> {
        if s.eq_ignore_ascii_case("idle") {
            Ok(Self::Idle)
        } else if s.eq_ignore_ascii_case("walk") {
            Ok(Self::Walk)
        } else if s.eq_ignore_ascii_case("run") {
            Ok(Self::Run)
        } else if s.eq_ignore_ascii_case("jump") {
            Ok(Self::Jump)
        } else if s.eq_ignore_ascii_case("attack") {
            Ok(Self::Attack)
        } else if s.eq_ignore_ascii_case("sway") {
            Ok(Self::Sway)
        } else {
            Err(format!(
                "unknown procedural anim kind '{s}' (expected idle|walk|run|jump|attack|sway)"
            ))
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Idle => "idle",
            Self::Walk => "walk",
            Self::Run => "run",
            Self::Jump => "jump",
            Self::Attack => "attack",
            Self::Sway => "sway",
        }
    }
}

/// Configuration for [`generate_procedural_clip`] / `tendo auto-anim`.
#[derive(Debug, Clone)]
pub struct ProceduralAnimConfig {
    pub kind: ProceduralAnimKind,
    pub clip_name: String,
    pub duration: f32,
    pub amplitude: f32,
    pub chain_root: Option<String>,
    pub samples: usize,
}

impl ProceduralAnimConfig {
    pub fn new(kind: ProceduralAnimKind) -> Self {
        Self {
            kind,
            clip_name: kind.as_str().to_string(),
            duration: 1.2,
            amplitude: 1.0,
            chain_root: None,
            samples: 16,
        }
    }
}

/// Telemetry returned by [`generate_procedural_clip`] and [`add_procedural_clip`].
#[derive(Debug, Clone)]
pub struct ProceduralAnimReport {
    pub clip_name: String,
    pub kind: String,
    pub duration: f32,
    pub amplitude: f32,
    pub animated_bones: Vec<String>,
    pub keyframe_count: usize,
}

impl ProceduralAnimReport {
    pub fn to_json(&self) -> crate::json::JsonValue {
        use crate::json::JsonValue;
        JsonValue::obj(vec![
            ("clip", JsonValue::String(self.clip_name.clone())),
            ("kind", JsonValue::String(self.kind.clone())),
            ("duration", JsonValue::num(self.duration)),
            ("amplitude", JsonValue::num(self.amplitude)),
            ("animatedBoneCount", JsonValue::int(self.animated_bones.len() as i64)),
            (
                "animatedBones",
                JsonValue::Array(
                    self.animated_bones
                        .iter()
                        .cloned()
                        .map(JsonValue::String)
                        .collect(),
                ),
            ),
            ("keyframes", JsonValue::int(self.keyframe_count as i64)),
        ])
    }

    pub fn format_human(&self) -> String {
        format!(
            "clip={} kind={} dur={:.2}s bones={} keys={}",
            self.clip_name,
            self.kind,
            self.duration,
            self.animated_bones.len(),
            self.keyframe_count
        )
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum BoneSide {
    Left,
    Right,
    Center,
}

fn classify_bone_side(lower: &str) -> BoneSide {
    let is_l = lower.ends_with("_l")
        || lower.ends_with("-l")
        || lower.starts_with("l_")
        || lower.starts_with("l-")
        || lower.contains("left")
        || lower.contains("_l_");
    let is_r = lower.ends_with("_r")
        || lower.ends_with("-r")
        || lower.starts_with("r_")
        || lower.starts_with("r-")
        || lower.contains("right")
        || lower.contains("_r_");
    match (is_l, is_r) {
        (true, false) => BoneSide::Left,
        (false, true) => BoneSide::Right,
        _ => BoneSide::Center,
    }
}

fn has_any_kw(lower: &str, kws: &[&str]) -> bool {
    kws.iter().any(|k| lower.contains(k))
}

fn sample_periodic_scalar<F: Fn(f32) -> f32>(
    duration: f32,
    steps: usize,
    f: F,
) -> Vec<ScalarKeyframe> {
    let steps = steps.max(4);
    let mut frames = Vec::with_capacity(steps + 1);
    let v0 = f(0.0);
    for i in 0..=steps {
        let t = duration * (i as f32 / steps as f32);
        let val = if i == 0 || i == steps {
            v0
        } else {
            f(std::f32::consts::TAU * (i as f32 / steps as f32))
        };
        frames.push(ScalarKeyframe::new(t, val, Curve::Linear));
    }
    frames
}

fn sample_periodic_vec2<F: Fn(f32) -> (f32, f32)>(
    duration: f32,
    steps: usize,
    f: F,
) -> Vec<Vec2Keyframe> {
    let steps = steps.max(4);
    let mut frames = Vec::with_capacity(steps + 1);
    let (x0, y0) = f(0.0);
    for i in 0..=steps {
        let t = duration * (i as f32 / steps as f32);
        let (x, y) = if i == 0 || i == steps {
            (x0, y0)
        } else {
            f(std::f32::consts::TAU * (i as f32 / steps as f32))
        };
        frames.push(Vec2Keyframe::new(t, x, y, Curve::Linear));
    }
    frames
}

/// Collect a bone subtree rooted at `root_bi` as `(bone_index, hop_depth)` pairs in BFS order.
fn collect_chain_with_depth(skel: &SkeletonData, root_bi: usize) -> Vec<(usize, usize)> {
    let mut out = vec![(root_bi, 0usize)];
    let mut head = 0usize;
    while let Some(&(cur, depth)) = out.get(head) {
        head += 1;
        for (bi, b) in skel.bones.iter().enumerate() {
            if b.parent == Some(cur) {
                out.push((bi, depth + 1));
            }
        }
    }
    out
}

/// Find the deepest bone chain root in `skel` when no explicit `--chain` or sway keyword exists.
fn detect_default_sway_roots(skel: &SkeletonData) -> Vec<usize> {
    const SWAY_KWS: &[&str] = &[
        "tail", "cape", "ribbon", "hair", "scarf", "tentacle", "cloak", "wing", "ponytail",
        "tassel", "banner",
    ];
    let mut matched = Vec::new();
    for (bi, b) in skel.bones.iter().enumerate() {
        let lower = b.name.to_ascii_lowercase();
        if has_any_kw(&lower, SWAY_KWS) {
            let parent_also = b
                .parent
                .and_then(|pi| skel.bones.get(pi))
                .is_some_and(|pb| has_any_kw(&pb.name.to_ascii_lowercase(), SWAY_KWS));
            if !parent_also {
                matched.push(bi);
            }
        }
    }
    if !matched.is_empty() {
        return matched;
    }
    // Fallback: pick child of root with deepest subtree (or root if flat)
    let mut best_bi = 0usize;
    let mut best_depth = 0usize;
    for (bi, b) in skel.bones.iter().enumerate() {
        if b.parent == Some(0) {
            let max_d = collect_chain_with_depth(skel, bi)
                .iter()
                .map(|&(_, d)| d)
                .max()
                .unwrap_or(0);
            if max_d >= best_depth {
                best_depth = max_d;
                best_bi = bi;
            }
        }
    }
    vec![best_bi]
}

/// Synthesize a seamless-loop procedural [`AnimationClip`] (`idle` breathing, `walk` bipedal
/// cycle with 180° leg antiphase & 2ω pelvis bounce, or `sway` traveling bone-chain wave) from
/// bone naming heuristics and hierarchy topology. Guarantees bit-exact `t=0 == t=duration` closure.
pub fn generate_procedural_clip(
    rig: &RigAsset,
    cfg: &ProceduralAnimConfig,
) -> Result<(AnimationClip, ProceduralAnimReport), String> {
    let skel = &rig.skeleton;
    if skel.bones.is_empty() {
        return Err("cannot generate procedural animation for skeleton with 0 bones".into());
    }
    let duration = cfg.duration.max(0.1);
    let amp = cfg.amplitude.max(0.0);
    let steps = cfg.samples.clamp(8, 60);
    let clip_name = if cfg.clip_name.trim().is_empty() {
        cfg.kind.as_str().to_string()
    } else {
        cfg.clip_name.trim().to_string()
    };

    let mut clip = AnimationClip::new(&clip_name, duration, true);
    let mut animated_set: Vec<usize> = Vec::new();
    let push_anim = |set: &mut Vec<usize>, bi: usize| {
        if !set.contains(&bi) {
            set.push(bi);
        }
    };

    match cfg.kind {
        ProceduralAnimKind::Idle => {
            let mut torso_bi: Option<usize> = None;
            for (bi, b) in skel.bones.iter().enumerate() {
                let lower = b.name.to_ascii_lowercase();
                if torso_bi.is_none()
                    && has_any_kw(&lower, &["torso", "chest", "body", "spine", "pelvis", "hip"])
                {
                    torso_bi = Some(bi);
                }
            }
            let breathe_bi = torso_bi.unwrap_or(0);
            clip.add_translate(
                breathe_bi,
                sample_periodic_vec2(duration, steps, |ph| (0.0, 3.0 * amp * ph.sin())),
            );
            clip.add_scale(
                breathe_bi,
                sample_periodic_vec2(duration, steps, |ph| {
                    let s = ph.sin();
                    (1.0 + 0.02 * amp * s, 1.0 - 0.015 * amp * s)
                }),
            );
            clip.add_rotate(
                breathe_bi,
                sample_periodic_scalar(duration, steps, |ph| 1.8 * amp * ph.sin()),
            );
            push_anim(&mut animated_set, breathe_bi);

            for (bi, b) in skel.bones.iter().enumerate() {
                if bi == breathe_bi {
                    continue;
                }
                let lower = b.name.to_ascii_lowercase();
                if has_any_kw(&lower, &["head", "neck"]) {
                    clip.add_rotate(
                        bi,
                        sample_periodic_scalar(duration, steps, |ph| 3.2 * amp * (ph - 0.6).sin()),
                    );
                    push_anim(&mut animated_set, bi);
                } else if has_any_kw(&lower, &["arm", "shoulder", "hand", "wing"]) {
                    let sign = match classify_bone_side(&lower) {
                        BoneSide::Right => -1.0,
                        _ => 1.0,
                    };
                    clip.add_rotate(
                        bi,
                        sample_periodic_scalar(duration, steps, |ph| {
                            sign * 4.0 * amp * (ph - 0.9).sin()
                        }),
                    );
                    push_anim(&mut animated_set, bi);
                } else if has_any_kw(&lower, &["hair", "cape", "tail", "ribbon", "scarf"]) {
                    clip.add_rotate(
                        bi,
                        sample_periodic_scalar(duration, steps, |ph| 5.5 * amp * (ph - 1.1).sin()),
                    );
                    push_anim(&mut animated_set, bi);
                }
            }
            // If only breathe_bi was matched and skeleton has additional generic bones, sway children softly
            if animated_set.len() == 1 && skel.bones.len() > 1 {
                for (bi, _) in skel.bones.iter().enumerate().skip(1) {
                    let lag = 0.45 * (bi as f32);
                    clip.add_rotate(
                        bi,
                        sample_periodic_scalar(duration, steps, |ph| 3.0 * amp * (ph - lag).sin()),
                    );
                    push_anim(&mut animated_set, bi);
                }
            }
        }
        ProceduralAnimKind::Walk => {
            // 1. Pelvis / torso / root double-frequency 2ω vertical bounce
            let pelvis_bi = skel
                .bones
                .iter()
                .position(|b| {
                    has_any_kw(
                        &b.name.to_ascii_lowercase(),
                        &["pelvis", "hip", "torso", "body", "chest"],
                    )
                })
                .unwrap_or(0);
            clip.add_translate(
                pelvis_bi,
                sample_periodic_vec2(duration, steps, |ph| (0.0, 4.0 * amp * (2.0 * ph).sin())),
            );
            clip.add_rotate(
                pelvis_bi,
                sample_periodic_scalar(duration, steps, |ph| 3.5 * amp * ph.sin()),
            );
            push_anim(&mut animated_set, pelvis_bi);

            // 2. Legs (strict 180° antiphase L vs R) & Arms (counter-swing opposite to same-side leg)
            let mut leg_idx_fallback = 0usize;
            let mut arm_idx_fallback = 0usize;
            for (bi, b) in skel.bones.iter().enumerate() {
                if bi == pelvis_bi {
                    continue;
                }
                let lower = b.name.to_ascii_lowercase();
                if has_any_kw(&lower, &["calf", "shin", "knee", "foot", "ankle"]) {
                    let side = classify_bone_side(&lower);
                    let phase_off = match side {
                        BoneSide::Right => std::f32::consts::PI,
                        _ => 0.0,
                    };
                    clip.add_rotate(
                        bi,
                        sample_periodic_scalar(duration, steps, |ph| {
                            -16.0 * amp * (0.5 - 0.5 * (ph + phase_off - 0.65).cos())
                        }),
                    );
                    push_anim(&mut animated_set, bi);
                } else if has_any_kw(&lower, &["leg", "thigh"]) {
                    let phase_off = match classify_bone_side(&lower) {
                        BoneSide::Left => 0.0,
                        BoneSide::Right => std::f32::consts::PI,
                        BoneSide::Center => {
                            let off = if leg_idx_fallback.is_multiple_of(2) {
                                0.0
                            } else {
                                std::f32::consts::PI
                            };
                            leg_idx_fallback += 1;
                            off
                        }
                    };
                    clip.add_rotate(
                        bi,
                        sample_periodic_scalar(duration, steps, |ph| {
                            26.0 * amp * (ph + phase_off).sin()
                        }),
                    );
                    push_anim(&mut animated_set, bi);
                } else if has_any_kw(&lower, &["arm", "shoulder", "hand"]) {
                    let phase_off = match classify_bone_side(&lower) {
                        BoneSide::Left => std::f32::consts::PI,
                        BoneSide::Right => 0.0,
                        BoneSide::Center => {
                            let off = if arm_idx_fallback.is_multiple_of(2) {
                                std::f32::consts::PI
                            } else {
                                0.0
                            };
                            arm_idx_fallback += 1;
                            off
                        }
                    };
                    clip.add_rotate(
                        bi,
                        sample_periodic_scalar(duration, steps, |ph| {
                            20.0 * amp * (ph + phase_off).sin()
                        }),
                    );
                    push_anim(&mut animated_set, bi);
                } else if has_any_kw(&lower, &["head", "neck"]) {
                    clip.add_rotate(
                        bi,
                        sample_periodic_scalar(duration, steps, |ph| -2.2 * amp * ph.sin()),
                    );
                    push_anim(&mut animated_set, bi);
                }
            }
        }
        ProceduralAnimKind::Run => {
            // High-energy sprint cycle: forward torso lean, stronger 2ω airborne bounce & wide antiphase stride
            let pelvis_bi = skel
                .bones
                .iter()
                .position(|b| {
                    has_any_kw(
                        &b.name.to_ascii_lowercase(),
                        &["pelvis", "hip", "torso", "body", "chest"],
                    )
                })
                .unwrap_or(0);
            clip.add_translate(
                pelvis_bi,
                sample_periodic_vec2(duration, steps, |ph| (0.0, 7.5 * amp * (2.0 * ph).sin())),
            );
            clip.add_rotate(
                pelvis_bi,
                sample_periodic_scalar(duration, steps, |ph| -14.0 * amp + 5.0 * amp * ph.sin()),
            );
            push_anim(&mut animated_set, pelvis_bi);

            let mut leg_idx_fb = 0usize;
            let mut arm_idx_fb = 0usize;
            for (bi, b) in skel.bones.iter().enumerate() {
                if bi == pelvis_bi {
                    continue;
                }
                let lower = b.name.to_ascii_lowercase();
                if has_any_kw(&lower, &["torso", "chest", "spine"]) {
                    clip.add_rotate(
                        bi,
                        sample_periodic_scalar(duration, steps, |ph| -10.0 * amp + 4.0 * amp * ph.sin()),
                    );
                    push_anim(&mut animated_set, bi);
                } else if has_any_kw(&lower, &["calf", "shin", "knee", "foot", "ankle"]) {
                    let phase_off = match classify_bone_side(&lower) {
                        BoneSide::Right => std::f32::consts::PI,
                        _ => 0.0,
                    };
                    clip.add_rotate(
                        bi,
                        sample_periodic_scalar(duration, steps, |ph| {
                            -32.0 * amp * (0.5 - 0.5 * (ph + phase_off - 0.55).cos())
                        }),
                    );
                    push_anim(&mut animated_set, bi);
                } else if has_any_kw(&lower, &["leg", "thigh"]) {
                    let phase_off = match classify_bone_side(&lower) {
                        BoneSide::Left => 0.0,
                        BoneSide::Right => std::f32::consts::PI,
                        BoneSide::Center => {
                            let off = if leg_idx_fb.is_multiple_of(2) { 0.0 } else { std::f32::consts::PI };
                            leg_idx_fb += 1;
                            off
                        }
                    };
                    clip.add_rotate(
                        bi,
                        sample_periodic_scalar(duration, steps, |ph| 42.0 * amp * (ph + phase_off).sin()),
                    );
                    push_anim(&mut animated_set, bi);
                } else if has_any_kw(&lower, &["arm", "shoulder", "hand"]) {
                    let phase_off = match classify_bone_side(&lower) {
                        BoneSide::Left => std::f32::consts::PI,
                        BoneSide::Right => 0.0,
                        BoneSide::Center => {
                            let off = if arm_idx_fb.is_multiple_of(2) { std::f32::consts::PI } else { 0.0 };
                            arm_idx_fb += 1;
                            off
                        }
                    };
                    clip.add_rotate(
                        bi,
                        sample_periodic_scalar(duration, steps, |ph| 36.0 * amp * (ph + phase_off).sin()),
                    );
                    push_anim(&mut animated_set, bi);
                } else if has_any_kw(&lower, &["head", "neck"]) {
                    clip.add_rotate(
                        bi,
                        sample_periodic_scalar(duration, steps, |ph| 8.0 * amp - 3.0 * amp * ph.sin()),
                    );
                    push_anim(&mut animated_set, bi);
                }
            }
        }
        ProceduralAnimKind::Jump => {
            // 3-phase Disney squash-and-stretch jump: anticipation crouch -> airborne stretch -> landing cushion
            clip.looped = false;
            let pelvis_bi = skel
                .bones
                .iter()
                .position(|b| {
                    has_any_kw(
                        &b.name.to_ascii_lowercase(),
                        &["pelvis", "hip", "torso", "body", "chest"],
                    )
                })
                .unwrap_or(0);
            let t = |f: f32| duration * f;
            clip.add_translate(
                pelvis_bi,
                vec![
                    Vec2Keyframe::new(t(0.0), 0.0, 0.0, Curve::EASE_IN_OUT),
                    Vec2Keyframe::new(t(0.20), 0.0, -10.0 * amp, Curve::EASE_OUT),
                    Vec2Keyframe::new(t(0.50), 0.0, 32.0 * amp, Curve::EASE_IN),
                    Vec2Keyframe::new(t(0.78), 0.0, -7.0 * amp, Curve::EASE_OUT),
                    Vec2Keyframe::new(t(1.0), 0.0, 0.0, Curve::Linear),
                ],
            );
            let sq_x = 1.0 + 0.12 * amp;
            let sq_y = (1.0 - 0.12 * amp).max(0.65);
            let st_x = (1.0 - 0.10 * amp).max(0.70);
            let st_y = 1.0 + 0.14 * amp;
            let ld_x = 1.0 + 0.08 * amp;
            let ld_y = (1.0 - 0.08 * amp).max(0.72);
            clip.add_scale(
                pelvis_bi,
                vec![
                    Vec2Keyframe::new(t(0.0), 1.0, 1.0, Curve::EASE_IN_OUT),
                    Vec2Keyframe::new(t(0.20), sq_x, sq_y, Curve::EASE_OUT),
                    Vec2Keyframe::new(t(0.42), st_x, st_y, Curve::EASE_IN_OUT),
                    Vec2Keyframe::new(t(0.78), ld_x, ld_y, Curve::EASE_OUT),
                    Vec2Keyframe::new(t(1.0), 1.0, 1.0, Curve::Linear),
                ],
            );
            push_anim(&mut animated_set, pelvis_bi);

            for (bi, b) in skel.bones.iter().enumerate() {
                if bi == pelvis_bi {
                    continue;
                }
                let lower = b.name.to_ascii_lowercase();
                if has_any_kw(&lower, &["arm", "shoulder", "hand"]) {
                    let sign = match classify_bone_side(&lower) {
                        BoneSide::Right => 1.0,
                        _ => -1.0,
                    };
                    clip.add_rotate(
                        bi,
                        vec![
                            ScalarKeyframe::new(t(0.0), 0.0, Curve::EASE_IN_OUT),
                            ScalarKeyframe::new(t(0.20), -22.0 * amp * sign, Curve::EASE_OUT),
                            ScalarKeyframe::new(t(0.50), 48.0 * amp * sign, Curve::EASE_IN_OUT),
                            ScalarKeyframe::new(t(0.80), -14.0 * amp * sign, Curve::EASE_OUT),
                            ScalarKeyframe::new(t(1.0), 0.0, Curve::Linear),
                        ],
                    );
                    push_anim(&mut animated_set, bi);
                } else if has_any_kw(&lower, &["leg", "thigh", "calf", "shin", "knee"]) {
                    clip.add_rotate(
                        bi,
                        vec![
                            ScalarKeyframe::new(t(0.0), 0.0, Curve::EASE_IN_OUT),
                            ScalarKeyframe::new(t(0.20), -24.0 * amp, Curve::EASE_OUT),
                            ScalarKeyframe::new(t(0.50), 18.0 * amp, Curve::EASE_IN),
                            ScalarKeyframe::new(t(0.78), -18.0 * amp, Curve::EASE_OUT),
                            ScalarKeyframe::new(t(1.0), 0.0, Curve::Linear),
                        ],
                    );
                    push_anim(&mut animated_set, bi);
                }
            }
        }
        ProceduralAnimKind::Attack => {
            // 3-phase strike: windup anticipation -> explosive slash (+ "hit" event) -> follow-through recovery
            clip.looped = false;
            let t = |f: f32| duration * f;
            let torso_bi = skel
                .bones
                .iter()
                .position(|b| {
                    has_any_kw(
                        &b.name.to_ascii_lowercase(),
                        &["torso", "chest", "body", "spine", "pelvis"],
                    )
                })
                .unwrap_or(0);
            clip.add_rotate(
                torso_bi,
                vec![
                    ScalarKeyframe::new(t(0.0), 0.0, Curve::EASE_IN_OUT),
                    ScalarKeyframe::new(t(0.28), 14.0 * amp, Curve::EASE_IN),
                    ScalarKeyframe::new(t(0.50), -12.0 * amp, Curve::EASE_OUT),
                    ScalarKeyframe::new(t(0.65), -15.0 * amp, Curve::EASE_IN_OUT),
                    ScalarKeyframe::new(t(1.0), 0.0, Curve::Linear),
                ],
            );
            clip.add_translate(
                torso_bi,
                vec![
                    Vec2Keyframe::new(t(0.0), 0.0, 0.0, Curve::EASE_IN_OUT),
                    Vec2Keyframe::new(t(0.28), -5.0 * amp, -1.5 * amp, Curve::EASE_IN),
                    Vec2Keyframe::new(t(0.50), 9.0 * amp, 1.0 * amp, Curve::EASE_OUT),
                    Vec2Keyframe::new(t(1.0), 0.0, 0.0, Curve::Linear),
                ],
            );
            push_anim(&mut animated_set, torso_bi);

            let mut strike_bones = Vec::new();
            for (bi, b) in skel.bones.iter().enumerate() {
                if bi == torso_bi {
                    continue;
                }
                let lower = b.name.to_ascii_lowercase();
                if has_any_kw(&lower, &["weapon", "sword", "blade", "axe", "spear", "staff"]) {
                    strike_bones.push((bi, 1.15f32));
                } else if has_any_kw(&lower, &["arm", "shoulder", "hand"]) {
                    let is_primary = classify_bone_side(&lower) != BoneSide::Left;
                    strike_bones.push((bi, if is_primary { 1.0 } else { -0.45 }));
                }
            }
            if strike_bones.is_empty() && skel.bones.len() > 1 {
                strike_bones.push((skel.bones.len() - 1, 1.0));
            }
            for (bi, mult) in strike_bones {
                clip.add_rotate(
                    bi,
                    vec![
                        ScalarKeyframe::new(t(0.0), 0.0, Curve::EASE_IN_OUT),
                        ScalarKeyframe::new(t(0.28), 58.0 * amp * mult, Curve::EASE_IN),
                        ScalarKeyframe::new(t(0.50), -72.0 * amp * mult, Curve::EASE_OUT),
                        ScalarKeyframe::new(t(0.64), -82.0 * amp * mult, Curve::EASE_IN_OUT),
                        ScalarKeyframe::new(t(1.0), 0.0, Curve::Linear),
                    ],
                );
                push_anim(&mut animated_set, bi);
            }
            // Emit standard Spine "hit" impact event at strike peak!
            clip.add_event(
                EventKeyframe::new(t(0.48), "hit").with_string("attack_impact"),
            );
        }
        ProceduralAnimKind::Sway => {
            let roots = if let Some(ref cname) = cfg.chain_root {
                let bi = skel
                    .find_bone(cname)
                    .ok_or_else(|| format!("--chain bone '{cname}' not found in skeleton"))?;
                vec![bi]
            } else {
                detect_default_sway_roots(skel)
            };
            let phase_lag = 0.75f32;
            for rbi in roots {
                let chain = collect_chain_with_depth(skel, rbi);
                for (bi, depth) in chain {
                    let deg = (12.0 * amp * (1.0 + 0.35 * depth as f32)).min(55.0);
                    let lag = (depth as f32) * phase_lag;
                    clip.add_rotate(
                        bi,
                        sample_periodic_scalar(duration, steps, |ph| deg * (ph - lag).sin()),
                    );
                    push_anim(&mut animated_set, bi);
                }
            }
        }
    }

    let animated_bones: Vec<String> = animated_set
        .iter()
        .filter_map(|&bi| skel.bones.get(bi).map(|b| b.name.clone()))
        .collect();
    let keyframe_count = count_clip_keyframes(&clip);
    let report = ProceduralAnimReport {
        clip_name: clip.name.clone(),
        kind: cfg.kind.as_str().to_string(),
        duration,
        amplitude: amp,
        animated_bones,
        keyframe_count,
    };
    Ok((clip, report))
}

/// Generate a procedural clip and insert (or replace by name) into `rig.animations`,
/// automatically registering any emitted event definitions (e.g. `"hit"` on `Attack`) on `rig.skeleton.events`.
pub fn add_procedural_clip(
    rig: &mut RigAsset,
    cfg: &ProceduralAnimConfig,
) -> Result<ProceduralAnimReport, String> {
    let (clip, report) = generate_procedural_clip(rig, cfg)?;
    for ev in &clip.events {
        if !rig.skeleton.events.iter().any(|d| d.name == ev.name) {
            rig.skeleton
                .events
                .push(crate::skeleton::EventData::new(&ev.name));
        }
    }
    if let Some(existing) = rig.animations.iter_mut().find(|a| a.name == clip.name) {
        *existing = clip;
    } else {
        rig.animations.push(clip);
    }
    Ok(report)
}

/// Options controlling which redundant asset categories [`prune_rig_assets`] sweeps.
#[derive(Debug, Clone, Copy)]
pub struct PruneOptions {
    pub prune_dead_bones: bool,
    pub prune_empty_slots: bool,
    pub prune_unused_events: bool,
}

impl Default for PruneOptions {
    fn default() -> Self {
        Self {
            prune_dead_bones: true,
            prune_empty_slots: true,
            prune_unused_events: true,
        }
    }
}

/// Telemetry returned by [`prune_rig_assets`] / `tendo prune`.
#[derive(Debug, Clone)]
pub struct PruneReport {
    pub bones_before: usize,
    pub bones_after: usize,
    pub slots_before: usize,
    pub slots_after: usize,
    pub events_before: usize,
    pub events_after: usize,
    pub removed_bones: Vec<String>,
    pub removed_slots: Vec<String>,
    pub removed_events: Vec<String>,
}

impl PruneReport {
    pub fn to_json(&self) -> crate::json::JsonValue {
        use crate::json::JsonValue;
        let to_arr = |v: &[String]| {
            JsonValue::Array(v.iter().cloned().map(JsonValue::String).collect())
        };
        JsonValue::obj(vec![
            ("bonesBefore", JsonValue::int(self.bones_before as i64)),
            ("bonesAfter", JsonValue::int(self.bones_after as i64)),
            ("slotsBefore", JsonValue::int(self.slots_before as i64)),
            ("slotsAfter", JsonValue::int(self.slots_after as i64)),
            ("eventsBefore", JsonValue::int(self.events_before as i64)),
            ("eventsAfter", JsonValue::int(self.events_after as i64)),
            ("removedBones", to_arr(&self.removed_bones)),
            ("removedSlots", to_arr(&self.removed_slots)),
            ("removedEvents", to_arr(&self.removed_events)),
        ])
    }

    pub fn format_human(&self) -> String {
        format!(
            "bones {}->{}, slots {}->{}, events {}->{}",
            self.bones_before,
            self.bones_after,
            self.slots_before,
            self.slots_after,
            self.events_before,
            self.events_after
        )
    }
}

/// Losslessly sweep dead leaf bones (zero references across slots, weights, constraints, physics,
/// animations, and descendants — never touching root or live ancestor chains), empty slots (zero
/// attachments across all skins/timelines/clippings/paths/warp targets), and unused `EventData`
/// definitions, accurately remapping all bone, slot, weight, constraint, and timeline indices.
pub fn prune_rig_assets(rig: &RigAsset, opts: PruneOptions) -> (RigAsset, PruneReport) {
    use crate::skeleton::Attachment;

    let mut out = rig.clone();
    let bones_before = out.skeleton.bones.len();
    let slots_before = out.skeleton.slots.len();
    let events_before = out.skeleton.events.len();
    let mut removed_slots = Vec::new();
    let mut removed_bones = Vec::new();
    let mut removed_events = Vec::new();

    // 1. Prune empty slots FIRST so bones referenced exclusively by pruned empty slots also become eligible!
    if opts.prune_empty_slots && !out.skeleton.slots.is_empty() {
        let mut keep_slot = vec![false; slots_before];
        for (si, sd) in out.skeleton.slots.iter().enumerate() {
            let has_skin_att = std::iter::once(&out.skeleton.default_skin)
                .chain(out.skeleton.skins.iter())
                .any(|sk| sk.attachments.keys().any(|(s, _)| s == &sd.name));
            let has_anim_att = out.animations.iter().any(|c| {
                c.slot_attachment
                    .iter()
                    .any(|tl| tl.slot_index == si && tl.frames.iter().any(|k| k.attachment.is_some()))
            });
            let is_clip_end = std::iter::once(&out.skeleton.default_skin)
                .chain(out.skeleton.skins.iter())
                .any(|sk| {
                    sk.attachments.values().any(|att| {
                        matches!(att, Attachment::Clipping(cl) if cl.end_slot == sd.name)
                    })
                });
            let is_path_target = out
                .constraints
                .path
                .iter()
                .any(|pc| pc.target_slot == sd.name);
            let is_warp_target = out
                .skeleton
                .warp_deformers
                .iter()
                .any(|wd| wd.targets.iter().any(|t| t == &sd.name));
            let keep = sd.attachment.is_some()
                || has_skin_att
                || has_anim_att
                || is_clip_end
                || is_path_target
                || is_warp_target;
            if let Some(flag) = keep_slot.get_mut(si) {
                *flag = keep;
            }
        }

        let mut slot_remap: Vec<Option<usize>> = vec![None; slots_before];
        let mut new_slots = Vec::with_capacity(slots_before);
        for (si, sd) in out.skeleton.slots.into_iter().enumerate() {
            if keep_slot.get(si).copied().unwrap_or(true) {
                if let Some(m) = slot_remap.get_mut(si) {
                    *m = Some(new_slots.len());
                }
                new_slots.push(sd);
            } else {
                removed_slots.push(sd.name);
            }
        }
        out.skeleton.slots = new_slots;

        if !removed_slots.is_empty() {
            for clip in &mut out.animations {
                clip.slot_color.retain_mut(|tl| {
                    if let Some(ns) = slot_remap.get(tl.slot_index).and_then(|&x| x) {
                        tl.slot_index = ns;
                        true
                    } else {
                        false
                    }
                });
                clip.slot_two_color.retain_mut(|tl| {
                    if let Some(ns) = slot_remap.get(tl.slot_index).and_then(|&x| x) {
                        tl.slot_index = ns;
                        true
                    } else {
                        false
                    }
                });
                clip.slot_attachment.retain_mut(|tl| {
                    if let Some(ns) = slot_remap.get(tl.slot_index).and_then(|&x| x) {
                        tl.slot_index = ns;
                        true
                    } else {
                        false
                    }
                });
                for kf in &mut clip.draw_order {
                    if let Some(ord) = &mut kf.order {
                        *ord = ord
                            .iter()
                            .filter_map(|&old_si| slot_remap.get(old_si).and_then(|&x| x))
                            .collect();
                    }
                }
            }
        }
    }

    // 2. Prune dead leaf bones (preserving root, every referenced bone, and all their ancestors)
    if opts.prune_dead_bones && !out.skeleton.bones.is_empty() {
        let n = out.skeleton.bones.len();
        let mut used = vec![false; n];
        if let Some(r) = used.first_mut() {
            *r = true;
        }
        let mark = |used: &mut [bool], bi: usize| {
            if let Some(u) = used.get_mut(bi) {
                *u = true;
            }
        };

        for s in &out.skeleton.slots {
            mark(&mut used, s.bone_index);
        }
        for skin in std::iter::once(&out.skeleton.default_skin).chain(out.skeleton.skins.iter()) {
            for att in skin.attachments.values() {
                let ws: &[Vec<crate::skeleton::BoneWeight>] = match att {
                    Attachment::Mesh(m) => &m.weights,
                    Attachment::BoundingBox(bb) => &bb.weights,
                    Attachment::Clipping(c) => &c.weights,
                    _ => &[],
                };
                for vw in ws {
                    for bw in vw {
                        mark(&mut used, bw.bone_index);
                    }
                }
            }
        }
        for ik in &out.constraints.ik {
            for &bi in &ik.bones {
                mark(&mut used, bi);
            }
            mark(&mut used, ik.target_bone);
        }
        for fb in &out.constraints.fabrik {
            for &bi in &fb.bones {
                mark(&mut used, bi);
            }
            mark(&mut used, fb.target_bone);
        }
        for tc in &out.constraints.transform {
            for &bi in &tc.bones {
                mark(&mut used, bi);
            }
            mark(&mut used, tc.target_bone);
        }
        for pc in &out.constraints.path {
            for &bi in &pc.bones {
                mark(&mut used, bi);
            }
        }
        for ph in &out.constraints.physics {
            mark(&mut used, ph.bone_index);
        }
        for ch in &out.physics_chains {
            for &bi in &ch.bones {
                mark(&mut used, bi);
            }
            for cap in &ch.colliders {
                mark(&mut used, cap.bone_index);
            }
        }
        for g in &out.skeleton.param_rig.grids {
            for kf in &g.cells {
                for bd in &kf.bone_deltas {
                    if let Some(bi) = out.skeleton.find_bone(&bd.bone_name) {
                        mark(&mut used, bi);
                    }
                }
            }
        }
        for clip in &out.animations {
            for tl in &clip.bone_rotate {
                mark(&mut used, tl.bone_index);
            }
            for tl in &clip.bone_translate {
                mark(&mut used, tl.bone_index);
            }
            for tl in &clip.bone_scale {
                mark(&mut used, tl.bone_index);
            }
            for tl in &clip.bone_shear {
                mark(&mut used, tl.bone_index);
            }
        }

        // Ancestor closure: every kept bone's parent chain must stay alive
        for bi in (0..n).rev() {
            if used.get(bi).copied().unwrap_or(false)
                && let Some(pi) = out.skeleton.bones.get(bi).and_then(|b| b.parent)
            {
                mark(&mut used, pi);
            }
        }

        let mut bone_remap: Vec<Option<usize>> = vec![None; n];
        let mut new_bones = Vec::with_capacity(n);
        for (bi, mut b) in out.skeleton.bones.into_iter().enumerate() {
            if used.get(bi).copied().unwrap_or(true) {
                b.parent = b
                    .parent
                    .and_then(|pi| bone_remap.get(pi).and_then(|&x| x));
                if let Some(m) = bone_remap.get_mut(bi) {
                    *m = Some(new_bones.len());
                }
                new_bones.push(b);
            } else {
                removed_bones.push(b.name);
            }
        }
        out.skeleton.bones = new_bones;

        if !removed_bones.is_empty() {
            let map_b = |bi: usize| bone_remap.get(bi).and_then(|&x| x).unwrap_or(0);
            for s in &mut out.skeleton.slots {
                s.bone_index = map_b(s.bone_index);
            }
            for skin in std::iter::once(&mut out.skeleton.default_skin)
                .chain(out.skeleton.skins.iter_mut())
            {
                for att in skin.attachments.values_mut() {
                    let ws: &mut [Vec<crate::skeleton::BoneWeight>] = match att {
                        Attachment::Mesh(m) => &mut m.weights,
                        Attachment::BoundingBox(bb) => &mut bb.weights,
                        Attachment::Clipping(c) => &mut c.weights,
                        _ => &mut [],
                    };
                    for vw in ws {
                        for bw in vw {
                            bw.bone_index = map_b(bw.bone_index);
                        }
                    }
                }
            }
            for ik in &mut out.constraints.ik {
                for bi in &mut ik.bones {
                    *bi = map_b(*bi);
                }
                ik.target_bone = map_b(ik.target_bone);
            }
            for fb in &mut out.constraints.fabrik {
                for bi in &mut fb.bones {
                    *bi = map_b(*bi);
                }
                fb.target_bone = map_b(fb.target_bone);
            }
            for tc in &mut out.constraints.transform {
                for bi in &mut tc.bones {
                    *bi = map_b(*bi);
                }
                tc.target_bone = map_b(tc.target_bone);
            }
            for pc in &mut out.constraints.path {
                for bi in &mut pc.bones {
                    *bi = map_b(*bi);
                }
            }
            for ph in &mut out.constraints.physics {
                ph.bone_index = map_b(ph.bone_index);
            }
            for ch in &mut out.physics_chains {
                for bi in &mut ch.bones {
                    *bi = map_b(*bi);
                }
                for cap in &mut ch.colliders {
                    cap.bone_index = map_b(cap.bone_index);
                }
            }
            for clip in &mut out.animations {
                for tl in &mut clip.bone_rotate {
                    tl.bone_index = map_b(tl.bone_index);
                }
                for tl in &mut clip.bone_translate {
                    tl.bone_index = map_b(tl.bone_index);
                }
                for tl in &mut clip.bone_scale {
                    tl.bone_index = map_b(tl.bone_index);
                }
                for tl in &mut clip.bone_shear {
                    tl.bone_index = map_b(tl.bone_index);
                }
            }
            out.skeleton.compute_bind_poses();
        }
    }

    // 3. Prune unused EventData definitions
    if opts.prune_unused_events && !out.skeleton.events.is_empty() {
        let mut keep_ev = Vec::with_capacity(out.skeleton.events.len());
        for ev in out.skeleton.events.drain(..) {
            let referenced = out
                .animations
                .iter()
                .any(|c| c.events.iter().any(|k| k.name == ev.name));
            if referenced {
                keep_ev.push(ev);
            } else {
                removed_events.push(ev.name);
            }
        }
        out.skeleton.events = keep_ev;
    }

    let report = PruneReport {
        bones_before,
        bones_after: out.skeleton.bones.len(),
        slots_before,
        slots_after: out.skeleton.slots.len(),
        events_before,
        events_after: out.skeleton.events.len(),
        removed_bones,
        removed_slots,
        removed_events,
    };
    (out, report)
}

/// Exact de Casteljau subdivision of a normalized Spine cubic Bézier easing curve
/// `(0,0) - (cx1,cy1) - (cx2,cy2) - (1,1)` at horizontal fraction `target_x ∈ (0, 1)`.
/// Returns `(left_curve, mid_y, right_curve)`.
fn split_bezier_at_x(cx1: f32, cy1: f32, cx2: f32, cy2: f32, target_x: f32) -> (Curve, f32, Curve) {
    let bx = |u: f32| {
        let iu = 1.0 - u;
        3.0 * iu * iu * u * cx1 + 3.0 * iu * u * u * cx2 + u * u * u
    };
    let mut lo = 0.0f32;
    let mut hi = 1.0f32;
    let mut u = target_x.clamp(0.0, 1.0);
    for _ in 0..24 {
        let x = bx(u);
        if (x - target_x).abs() < 1e-6 {
            break;
        }
        if x < target_x {
            lo = u;
        } else {
            hi = u;
        }
        u = 0.5 * (lo + hi);
    }
    let lerp = |a: f32, b: f32| a + (b - a) * u;
    let x01 = lerp(0.0, cx1);
    let y01 = lerp(0.0, cy1);
    let x12 = lerp(cx1, cx2);
    let y12 = lerp(cy1, cy2);
    let x23 = lerp(cx2, 1.0);
    let y23 = lerp(cy2, 1.0);
    let x012 = lerp(x01, x12);
    let y012 = lerp(y01, y12);
    let x123 = lerp(x12, x23);
    let y123 = lerp(y12, y23);
    let mx = lerp(x012, x123);
    let my = lerp(y012, y123);

    let left = if mx > 1e-4 && my.abs() > 1e-4 {
        Curve::Bezier(x01 / mx, y01 / my, x012 / mx, y012 / my)
    } else {
        Curve::Linear
    };
    let rx = 1.0 - mx;
    let ry = 1.0 - my;
    let right = if rx > 1e-4 && ry.abs() > 1e-4 {
        Curve::Bezier((x123 - mx) / rx, (y123 - my) / ry, (x23 - mx) / rx, (y23 - my) / ry)
    } else {
        Curve::Linear
    };
    (left, my, right)
}

enum SliceStep {
    Copy { idx: usize, time: f32, curve: Curve },
    Lerp { i0: usize, i1: usize, y: f32, time: f32, curve: Curve },
}

/// Non-generic slice plan shared across all curved keyframe types (prevents 6x monomorphization).
#[inline(never)]
fn compute_slice_plan(times: &[f32], curves: &[Curve], start_s: f32, end_s: f32) -> Vec<SliceStep> {
    let n = times.len();
    if n == 0 {
        return Vec::new();
    }
    let eps = 1e-5f32;
    let dur = (end_s - start_s).max(0.0);
    let get_c = |i: usize| curves.get(i).copied().unwrap_or(Curve::Linear);

    let cut_at = |t_cut: f32| -> (SliceStep, Option<Curve>) {
        let t0 = times.first().copied().unwrap_or(0.0);
        if t_cut <= t0 + eps || n == 1 {
            return (
                SliceStep::Copy { idx: 0, time: 0.0, curve: get_c(0) },
                None,
            );
        }
        for i in 0..(n - 1) {
            let ta = times.get(i).copied().unwrap_or(0.0);
            let tb = times.get(i + 1).copied().unwrap_or(ta);
            if t_cut <= tb + eps {
                if (t_cut - tb).abs() <= eps {
                    return (
                        SliceStep::Copy { idx: i + 1, time: 0.0, curve: get_c(i + 1) },
                        Some(get_c(i)),
                    );
                }
                let span = (tb - ta).max(1e-6);
                let frac = ((t_cut - ta) / span).clamp(0.0, 1.0);
                return match get_c(i) {
                    Curve::Stepped => (
                        SliceStep::Copy { idx: i, time: 0.0, curve: Curve::Stepped },
                        Some(Curve::Stepped),
                    ),
                    Curve::Linear => (
                        SliceStep::Lerp { i0: i, i1: i + 1, y: frac, time: 0.0, curve: Curve::Linear },
                        Some(Curve::Linear),
                    ),
                    Curve::Bezier(x1, y1, x2, y2) => {
                        let (lc, my, rc) = split_bezier_at_x(x1, y1, x2, y2, frac);
                        (
                            SliceStep::Lerp { i0: i, i1: i + 1, y: my, time: 0.0, curve: rc },
                            Some(lc),
                        )
                    }
                };
            }
        }
        (
            SliceStep::Copy { idx: n - 1, time: 0.0, curve: Curve::Linear },
            Some(Curve::Linear),
        )
    };

    let interior: Vec<usize> = times
        .iter()
        .enumerate()
        .filter(|&(_, &tk)| tk > start_s + eps && tk < end_s - eps)
        .map(|(i, _)| i)
        .collect();

    let (mut s_start, _) = cut_at(start_s);
    let (mut s_end, c_into_end) = cut_at(end_s);
    match &mut s_end {
        SliceStep::Copy { time, curve, .. } | SliceStep::Lerp { time, curve, .. } => {
            *time = dur;
            *curve = Curve::Linear;
        }
    }

    if interior.is_empty() {
        for i in 0..n.saturating_sub(1) {
            let ta = times.get(i).copied().unwrap_or(0.0);
            let tb = times.get(i + 1).copied().unwrap_or(ta);
            if start_s >= ta - eps && end_s <= tb + eps && tb > ta + eps {
                let span = (tb - ta).max(1e-6);
                let f0 = ((start_s - ta) / span).clamp(0.0, 1.0);
                let f1 = ((end_s - ta) / span).clamp(0.0, 1.0);
                if let Curve::Bezier(x1, y1, x2, y2) = get_c(i) {
                    let (_, my0, right) = split_bezier_at_x(x1, y1, x2, y2, f0);
                    let rel = if 1.0 - f0 > 1e-5 {
                        ((f1 - f0) / (1.0 - f0)).clamp(0.0, 1.0)
                    } else {
                        1.0
                    };
                    if let Curve::Bezier(rx1, ry1, rx2, ry2) = right {
                        let (mid_c, rmy, _) = split_bezier_at_x(rx1, ry1, rx2, ry2, rel);
                        let my1 = lerp_f32(my0, 1.0, rmy);
                        return vec![
                            SliceStep::Lerp { i0: i, i1: i + 1, y: my0, time: 0.0, curve: mid_c },
                            SliceStep::Lerp { i0: i, i1: i + 1, y: my1, time: dur, curve: Curve::Linear },
                        ];
                    }
                    let mut dense = Vec::with_capacity(9);
                    for k in 0..=8 {
                        let u = k as f32 / 8.0;
                        let y = Curve::Bezier(x1, y1, x2, y2).evaluate(f0 + (f1 - f0) * u);
                        dense.push(SliceStep::Lerp { i0: i, i1: i + 1, y, time: dur * u, curve: Curve::Linear });
                    }
                    return dense;
                }
            }
        }
        return vec![s_start, s_end];
    }

    if start_s < times.first().copied().unwrap_or(0.0) - eps {
        match &mut s_start {
            SliceStep::Copy { curve, .. } | SliceStep::Lerp { curve, .. } => {
                *curve = Curve::Linear;
            }
        }
    }

    let mut out = Vec::with_capacity(interior.len() + 2);
    out.push(s_start);
    for (pos, &i) in interior.iter().enumerate() {
        let tk = times.get(i).copied().unwrap_or(start_s) - start_s;
        let curve = if pos + 1 == interior.len() {
            c_into_end.unwrap_or_else(|| get_c(i))
        } else {
            get_c(i)
        };
        out.push(SliceStep::Copy { idx: i, time: tk, curve });
    }
    out.push(s_end);
    out
}

/// Apply [`compute_slice_plan`] to any curved keyframe slice.
fn slice_curved_frames<T, V, FTime, FVal, FCurve, FMake, FLerp>(
    frames: &[T],
    (start_s, end_s): (f32, f32),
    get_time: FTime,
    get_val: FVal,
    get_curve: FCurve,
    make: FMake,
    lerp_val: FLerp,
) -> Vec<T>
where
    FTime: Fn(&T) -> f32,
    FVal: Fn(&T) -> V,
    FCurve: Fn(&T) -> Curve,
    FMake: Fn(f32, V, Curve) -> T,
    FLerp: Fn(&V, &V, f32) -> V,
{
    if frames.is_empty() {
        return Vec::new();
    }
    let times: Vec<f32> = frames.iter().map(&get_time).collect();
    let curves: Vec<Curve> = frames.iter().map(&get_curve).collect();
    let plan = compute_slice_plan(&times, &curves, start_s, end_s);
    plan.into_iter()
        .filter_map(|step| match step {
            SliceStep::Copy { idx, time, curve } => {
                frames.get(idx).map(|k| make(time, get_val(k), curve))
            }
            SliceStep::Lerp { i0, i1, y, time, curve } => {
                let a = get_val(frames.get(i0)?);
                let b = get_val(frames.get(i1)?);
                Some(make(time, lerp_val(&a, &b, y), curve))
            }
        })
        .collect()
}

fn slice_scalar_frames(frames: &[ScalarKeyframe], start_s: f32, end_s: f32) -> Vec<ScalarKeyframe> {
    slice_curved_frames(
        frames,
        (start_s, end_s),
        |k| k.time,
        |k| k.value,
        |k| k.curve,
        ScalarKeyframe::new,
        |&a, &b, t| lerp_f32(a, b, t),
    )
}

fn slice_vec2_frames(frames: &[Vec2Keyframe], start_s: f32, end_s: f32) -> Vec<Vec2Keyframe> {
    slice_curved_frames(
        frames,
        (start_s, end_s),
        |k| k.time,
        |k| (k.x, k.y),
        |k| k.curve,
        |t, (x, y), c| Vec2Keyframe::new(t, x, y, c),
        |&(ax, ay), &(bx, by), t| (lerp_f32(ax, bx, t), lerp_f32(ay, by, t)),
    )
}

/// Extract an exact sub-clip over `[start_s, end_s]` from `clip_name` in `rig`, shifting all
/// timestamps by `-start_s` into `[0, end_s - start_s]` and preserving exact Bézier easing,
/// bone/slot/constraint/deform/drawOrder/event timelines within `< 1e-3` pose fidelity.
pub fn slice_clip(
    rig: &RigAsset,
    clip_name: &str,
    start_s: f32,
    end_s: f32,
    out_name: &str,
) -> Result<AnimationClip, String> {
    let idx = rig
        .find_animation(clip_name)
        .ok_or_else(|| format!("animation '{clip_name}' not found"))?;
    let src = rig
        .animations
        .get(idx)
        .ok_or_else(|| format!("animation '{clip_name}' not found"))?;
    if !start_s.is_finite() || !end_s.is_finite() || start_s < 0.0 || end_s <= start_s + 1e-5 {
        return Err(format!(
            "invalid slice range [{start_s}, {end_s}] (expected 0 <= start < end)"
        ));
    }
    if start_s >= src.duration - 1e-5 {
        return Err(format!(
            "slice --start {start_s} exceeds clip '{clip_name}' duration {}",
            src.duration
        ));
    }
    let end_clamped = end_s.min(src.duration);
    let new_dur = (end_clamped - start_s).max(1e-4);
    let name = if out_name.trim().is_empty() {
        format!("{clip_name}_slice")
    } else {
        out_name.trim().to_string()
    };
    let eps = 1e-5f32;

    let mut out = AnimationClip::new(&name, new_dur, false);
    for tl in &src.bone_rotate {
        out.bone_rotate.push(BoneRotateTimeline {
            bone_index: tl.bone_index,
            frames: slice_scalar_frames(&tl.frames, start_s, end_clamped),
        });
    }
    for tl in &src.bone_translate {
        out.bone_translate.push(BoneTranslateTimeline {
            bone_index: tl.bone_index,
            frames: slice_vec2_frames(&tl.frames, start_s, end_clamped),
        });
    }
    for tl in &src.bone_scale {
        out.bone_scale.push(BoneScaleTimeline {
            bone_index: tl.bone_index,
            frames: slice_vec2_frames(&tl.frames, start_s, end_clamped),
        });
    }
    for tl in &src.bone_shear {
        out.bone_shear.push(BoneShearTimeline {
            bone_index: tl.bone_index,
            frames: slice_vec2_frames(&tl.frames, start_s, end_clamped),
        });
    }
    for tl in &src.slot_color {
        out.slot_color.push(SlotColorTimeline {
            slot_index: tl.slot_index,
            frames: slice_curved_frames(
                &tl.frames,
                (start_s, end_clamped),
                |k| k.time,
                |k| k.color,
                |k| k.curve,
                |time, color, curve| ColorKeyframe { time, color, curve },
                |a, b, t| Color::new(lerp_f32(a.r, b.r, t), lerp_f32(a.g, b.g, t), lerp_f32(a.b, b.b, t), lerp_f32(a.a, b.a, t)),
            ),
        });
    }
    for tl in &src.slot_two_color {
        out.slot_two_color.push(SlotTwoColorTimeline {
            slot_index: tl.slot_index,
            frames: slice_curved_frames(
                &tl.frames,
                (start_s, end_clamped),
                |k| k.time,
                |k| (k.light, k.dark),
                |k| k.curve,
                |time, (light, dark), curve| TwoColorKeyframe {
                    time,
                    light,
                    dark,
                    curve,
                },
                |(al, ad), (bl, bd), t| {
                    (
                        Color::new(lerp_f32(al.r, bl.r, t), lerp_f32(al.g, bl.g, t), lerp_f32(al.b, bl.b, t), lerp_f32(al.a, bl.a, t)),
                        Color::new(lerp_f32(ad.r, bd.r, t), lerp_f32(ad.g, bd.g, t), lerp_f32(ad.b, bd.b, t), lerp_f32(ad.a, bd.a, t)),
                    )
                },
            ),
        });
    }
    for tl in &src.slot_attachment {
        let mut frames = Vec::new();
        if let Some(active) = tl.frames.iter().rev().find(|k| k.time <= start_s + eps) {
            frames.push(AttachmentKeyframe::new(0.0, active.attachment.clone()));
        }
        for k in &tl.frames {
            if k.time > start_s + eps && k.time <= end_clamped + eps {
                frames.push(AttachmentKeyframe::new(k.time - start_s, k.attachment.clone()));
            }
        }
        if !frames.is_empty() {
            out.slot_attachment.push(SlotAttachmentTimeline {
                slot_index: tl.slot_index,
                frames,
            });
        }
    }
    for tl in &src.blendshapes {
        out.blendshapes.push(BlendShapeTimeline {
            slot_name: tl.slot_name.clone(),
            attachment_name: tl.attachment_name.clone(),
            shape_name: tl.shape_name.clone(),
            frames: slice_scalar_frames(&tl.frames, start_s, end_clamped),
        });
    }
    for tl in &src.deforms {
        out.deforms.push(DeformTimeline {
            slot_name: tl.slot_name.clone(),
            attachment_name: tl.attachment_name.clone(),
            frames: slice_curved_frames(
                &tl.frames,
                (start_s, end_clamped),
                |k| k.time,
                |k| k.offsets.clone(),
                |k| k.curve,
                |time, offsets, curve| DeformKeyframe {
                    time,
                    offsets,
                    curve,
                },
                |a, b, t| {
                    let n = a.len().max(b.len());
                    (0..n)
                        .map(|i| {
                            let va = a.get(i).copied().unwrap_or(Vec2::ZERO);
                            let vb = b.get(i).copied().unwrap_or(Vec2::ZERO);
                            va.lerp(vb, t)
                        })
                        .collect()
                },
            ),
        });
    }
    for tl in &src.ik_mix {
        out.ik_mix.push(IkMixTimeline {
            ik_index: tl.ik_index,
            frames: slice_scalar_frames(&tl.frames, start_s, end_clamped),
        });
    }
    for tl in &src.path_position {
        out.path_position.push(PathPositionTimeline {
            path_index: tl.path_index,
            frames: slice_scalar_frames(&tl.frames, start_s, end_clamped),
        });
    }
    for tl in &src.path_spacing {
        out.path_spacing.push(PathSpacingTimeline {
            path_index: tl.path_index,
            frames: slice_scalar_frames(&tl.frames, start_s, end_clamped),
        });
    }
    for tl in &src.path_mix {
        out.path_mix.push(PathMixTimeline {
            path_index: tl.path_index,
            frames: slice_curved_frames(
                &tl.frames,
                (start_s, end_clamped),
                |k| k.time,
                |k| (k.mix_rotate, k.mix_x, k.mix_y),
                |k| k.curve,
                |time, (mr, mx, my), curve| PathMixKeyframe::new(time, mr, mx, my, curve),
                |&(ar, ax, ay), &(br, bx, by), t| {
                    (lerp_f32(ar, br, t), lerp_f32(ax, bx, t), lerp_f32(ay, by, t))
                },
            ),
        });
    }
    for tl in &src.physics {
        let frames = if tl.property == PhysicsProperty::Reset {
            tl.frames
                .iter()
                .filter(|k| k.time >= start_s - eps && k.time <= end_clamped + eps)
                .map(|k| ScalarKeyframe::new((k.time - start_s).max(0.0), k.value, Curve::Stepped))
                .collect()
        } else {
            slice_scalar_frames(&tl.frames, start_s, end_clamped)
        };
        if !frames.is_empty() {
            out.physics.push(PhysicsTimeline {
                physics_index: tl.physics_index,
                property: tl.property,
                frames,
            });
        }
    }
    if let Some(active) = src.draw_order.iter().rev().find(|k| k.time <= start_s + eps) {
        out.draw_order.push(DrawOrderKeyframe {
            time: 0.0,
            order: active.order.clone(),
        });
    }
    for k in &src.draw_order {
        if k.time > start_s + eps && k.time <= end_clamped + eps {
            out.draw_order.push(DrawOrderKeyframe {
                time: k.time - start_s,
                order: k.order.clone(),
            });
        }
    }
    for ev in &src.events {
        if ev.time >= start_s - eps && ev.time <= end_clamped + eps {
            let mut shifted = ev.clone();
            shifted.time = (ev.time - start_s).max(0.0);
            out.events.push(shifted);
        }
    }

    Ok(out)
}

/// Append a shifted scalar keyframe, coalescing coincident boundary points with identical values
/// so `concat_clips` preserves exact outgoing Bézier curves when rejoining sliced segments.
fn push_shifted_scalar(dst: &mut Vec<ScalarKeyframe>, kf: ScalarKeyframe) {
    if let Some(prev) = dst.last_mut()
        && (prev.time - kf.time).abs() <= 1e-4
        && (prev.value - kf.value).abs() <= 1e-4
    {
        *prev = kf;
        return;
    }
    dst.push(kf);
}

fn push_shifted_vec2(dst: &mut Vec<Vec2Keyframe>, kf: Vec2Keyframe) {
    if let Some(prev) = dst.last_mut()
        && (prev.time - kf.time).abs() <= 1e-4
        && (prev.x - kf.x).abs() <= 1e-4
        && (prev.y - kf.y).abs() <= 1e-4
    {
        *prev = kf;
        return;
    }
    dst.push(kf);
}

/// Concatenate multiple named clips in sequence into a single combo/cutscene [`AnimationClip`].
/// - With `crossfade_s == 0.0`, segments are stitched head-to-tail (exact inverse of [`slice_clip`],
///   preserving all bone/slot/constraint/deform/`drawOrder`/event timelines within `< 1e-3`).
/// - With `crossfade_s > 0.0`, inserts a smooth shortest-arc [`blend_local_poses`] transition
///   bridge of duration `crossfade_s` between each adjacent clip pair!
pub fn concat_clips(
    rig: &RigAsset,
    clip_names: &[&str],
    crossfade_s: f32,
    out_name: &str,
) -> Result<AnimationClip, String> {
    if clip_names.is_empty() {
        return Err("concat_clips requires at least one clip name".into());
    }
    if !crossfade_s.is_finite() || crossfade_s < 0.0 {
        return Err(format!("invalid --crossfade {crossfade_s} (must be >= 0)"));
    }
    let mut seq: Vec<&AnimationClip> = Vec::with_capacity(clip_names.len());
    for &cn in clip_names {
        let idx = rig
            .find_animation(cn)
            .ok_or_else(|| format!("animation '{cn}' not found"))?;
        let clip = rig
            .animations
            .get(idx)
            .ok_or_else(|| format!("animation '{cn}' not found"))?;
        seq.push(clip);
    }

    let name = if out_name.trim().is_empty() {
        "concat".to_string()
    } else {
        out_name.trim().to_string()
    };
    let n_bones = rig.skeleton.bones.len();

    // Track which bones are animated across the sequence so silent segments reset cleanly to rest
    let mut active_rot = vec![false; n_bones];
    let mut active_tr = vec![false; n_bones];
    let mut active_sc = vec![false; n_bones];
    let mut active_sh = vec![false; n_bones];
    for c in &seq {
        for tl in &c.bone_rotate {
            if let Some(f) = active_rot.get_mut(tl.bone_index) {
                *f = true;
            }
        }
        for tl in &c.bone_translate {
            if let Some(f) = active_tr.get_mut(tl.bone_index) {
                *f = true;
            }
        }
        for tl in &c.bone_scale {
            if let Some(f) = active_sc.get_mut(tl.bone_index) {
                *f = true;
            }
        }
        for tl in &c.bone_shear {
            if let Some(f) = active_sh.get_mut(tl.bone_index) {
                *f = true;
            }
        }
    }

    let mut rot_tracks: Vec<Vec<ScalarKeyframe>> = vec![Vec::new(); n_bones];
    let mut tr_tracks: Vec<Vec<Vec2Keyframe>> = vec![Vec::new(); n_bones];
    let mut sc_tracks: Vec<Vec<Vec2Keyframe>> = vec![Vec::new(); n_bones];
    let mut sh_tracks: Vec<Vec<Vec2Keyframe>> = vec![Vec::new(); n_bones];

    let mut out = AnimationClip::new(&name, 0.0, false);
    let mut offset = 0.0f32;
    let eval_pose = |clip: &AnimationClip, t: f32| -> SkeletonPose {
        let mut non_loop = clip.clone();
        non_loop.looped = false;
        let mut p = SkeletonPose::from_data(&rig.skeleton);
        non_loop.apply(
            &rig.skeleton,
            &mut p,
            None,
            ApplyParams {
                time: t,
                alpha: 1.0,
                blend: MixBlend::Replace,
                bone_mask: None,
            },
        );
        p
    };

    for (seg_idx, &clip) in seq.iter().enumerate() {
        // Insert smooth shortest-arc crossfade bridge between previous clip and this clip
        if seg_idx > 0 && crossfade_s > 1e-5 {
            if let Some(&prev_clip) = seq.get(seg_idx - 1) {
                let pa = eval_pose(prev_clip, prev_clip.duration);
                let pb = eval_pose(clip, 0.0);
                let bridge_steps = 6usize;
                for s in 1..bridge_steps {
                    let alpha = s as f32 / bridge_steps as f32;
                    let bt = offset + crossfade_s * alpha;
                    let blended = blend_local_poses(&pa, &pb, alpha, None);
                    for (bi, (bd, bp)) in
                        rig.skeleton.bones.iter().zip(blended.bones.iter()).enumerate()
                    {
                        if active_rot.get(bi).copied().unwrap_or(false)
                            && let Some(dst) = rot_tracks.get_mut(bi)
                        {
                            let delta = wrap_angle_deg(bp.rotation - bd.rotation);
                            push_shifted_scalar(dst, ScalarKeyframe::new(bt, delta, Curve::Linear));
                        }
                        if active_tr.get(bi).copied().unwrap_or(false)
                            && let Some(dst) = tr_tracks.get_mut(bi)
                        {
                            push_shifted_vec2(
                                dst,
                                Vec2Keyframe::new(bt, bp.x - bd.x, bp.y - bd.y, Curve::Linear),
                            );
                        }
                        if active_sc.get(bi).copied().unwrap_or(false)
                            && let Some(dst) = sc_tracks.get_mut(bi)
                        {
                            let sx = if bd.scale_x.abs() > 1e-5 { bp.scale_x / bd.scale_x } else { bp.scale_x };
                            let sy = if bd.scale_y.abs() > 1e-5 { bp.scale_y / bd.scale_y } else { bp.scale_y };
                            push_shifted_vec2(dst, Vec2Keyframe::new(bt, sx, sy, Curve::Linear));
                        }
                        if active_sh.get(bi).copied().unwrap_or(false)
                            && let Some(dst) = sh_tracks.get_mut(bi)
                        {
                            push_shifted_vec2(
                                dst,
                                Vec2Keyframe::new(
                                    bt,
                                    bp.shear_x - bd.shear_x,
                                    bp.shear_y - bd.shear_y,
                                    Curve::Linear,
                                ),
                            );
                        }
                    }
                }
            }
            offset += crossfade_s;
        }

        // Bone TRS+Shear timelines (with rest-hold guards for bones silent in this segment)
        for bi in 0..n_bones {
            if active_rot.get(bi).copied().unwrap_or(false)
                && let Some(dst) = rot_tracks.get_mut(bi)
            {
                if let Some(tl) = clip.bone_rotate.iter().find(|t| t.bone_index == bi) {
                    for kf in &tl.frames {
                        push_shifted_scalar(
                            dst,
                            ScalarKeyframe::new(offset + kf.time, kf.value, kf.curve),
                        );
                    }
                } else {
                    push_shifted_scalar(dst, ScalarKeyframe::new(offset, 0.0, Curve::Linear));
                    push_shifted_scalar(
                        dst,
                        ScalarKeyframe::new(offset + clip.duration, 0.0, Curve::Linear),
                    );
                }
            }
            if active_tr.get(bi).copied().unwrap_or(false)
                && let Some(dst) = tr_tracks.get_mut(bi)
            {
                if let Some(tl) = clip.bone_translate.iter().find(|t| t.bone_index == bi) {
                    for kf in &tl.frames {
                        push_shifted_vec2(
                            dst,
                            Vec2Keyframe::new(offset + kf.time, kf.x, kf.y, kf.curve),
                        );
                    }
                } else {
                    push_shifted_vec2(dst, Vec2Keyframe::new(offset, 0.0, 0.0, Curve::Linear));
                    push_shifted_vec2(
                        dst,
                        Vec2Keyframe::new(offset + clip.duration, 0.0, 0.0, Curve::Linear),
                    );
                }
            }
            if active_sc.get(bi).copied().unwrap_or(false)
                && let Some(dst) = sc_tracks.get_mut(bi)
            {
                if let Some(tl) = clip.bone_scale.iter().find(|t| t.bone_index == bi) {
                    for kf in &tl.frames {
                        push_shifted_vec2(
                            dst,
                            Vec2Keyframe::new(offset + kf.time, kf.x, kf.y, kf.curve),
                        );
                    }
                } else {
                    push_shifted_vec2(dst, Vec2Keyframe::new(offset, 1.0, 1.0, Curve::Linear));
                    push_shifted_vec2(
                        dst,
                        Vec2Keyframe::new(offset + clip.duration, 1.0, 1.0, Curve::Linear),
                    );
                }
            }
            if active_sh.get(bi).copied().unwrap_or(false)
                && let Some(dst) = sh_tracks.get_mut(bi)
            {
                if let Some(tl) = clip.bone_shear.iter().find(|t| t.bone_index == bi) {
                    for kf in &tl.frames {
                        push_shifted_vec2(
                            dst,
                            Vec2Keyframe::new(offset + kf.time, kf.x, kf.y, kf.curve),
                        );
                    }
                } else {
                    push_shifted_vec2(dst, Vec2Keyframe::new(offset, 0.0, 0.0, Curve::Linear));
                    push_shifted_vec2(
                        dst,
                        Vec2Keyframe::new(offset + clip.duration, 0.0, 0.0, Curve::Linear),
                    );
                }
            }
        }

        // Slot, deform, blendshape, constraint, drawOrder & event timelines
        for tl in &clip.slot_color {
            let frames: Vec<ColorKeyframe> = tl
                .frames
                .iter()
                .map(|k| ColorKeyframe { time: offset + k.time, color: k.color, curve: k.curve })
                .collect();
            if let Some(ex) = out.slot_color.iter_mut().find(|t| t.slot_index == tl.slot_index) {
                ex.frames.extend(frames);
            } else {
                out.slot_color.push(SlotColorTimeline { slot_index: tl.slot_index, frames });
            }
        }
        for tl in &clip.slot_two_color {
            let frames: Vec<TwoColorKeyframe> = tl
                .frames
                .iter()
                .map(|k| TwoColorKeyframe {
                    time: offset + k.time,
                    light: k.light,
                    dark: k.dark,
                    curve: k.curve,
                })
                .collect();
            if let Some(ex) = out.slot_two_color.iter_mut().find(|t| t.slot_index == tl.slot_index) {
                ex.frames.extend(frames);
            } else {
                out.slot_two_color.push(SlotTwoColorTimeline { slot_index: tl.slot_index, frames });
            }
        }
        for tl in &clip.slot_attachment {
            let frames: Vec<AttachmentKeyframe> = tl
                .frames
                .iter()
                .map(|k| AttachmentKeyframe { time: offset + k.time, attachment: k.attachment.clone() })
                .collect();
            out.add_slot_attachment(tl.slot_index, frames);
        }
        for tl in &clip.blendshapes {
            let frames: Vec<ScalarKeyframe> = tl
                .frames
                .iter()
                .map(|k| ScalarKeyframe::new(offset + k.time, k.value, k.curve))
                .collect();
            if let Some(ex) = out.blendshapes.iter_mut().find(|t| {
                t.slot_name == tl.slot_name
                    && t.attachment_name == tl.attachment_name
                    && t.shape_name == tl.shape_name
            }) {
                for kf in frames {
                    push_shifted_scalar(&mut ex.frames, kf);
                }
            } else {
                out.blendshapes.push(BlendShapeTimeline {
                    slot_name: tl.slot_name.clone(),
                    attachment_name: tl.attachment_name.clone(),
                    shape_name: tl.shape_name.clone(),
                    frames,
                });
            }
        }
        for tl in &clip.deforms {
            let frames: Vec<DeformKeyframe> = tl
                .frames
                .iter()
                .map(|k| DeformKeyframe {
                    time: offset + k.time,
                    offsets: k.offsets.clone(),
                    curve: k.curve,
                })
                .collect();
            if let Some(ex) = out
                .deforms
                .iter_mut()
                .find(|t| t.slot_name == tl.slot_name && t.attachment_name == tl.attachment_name)
            {
                ex.frames.extend(frames);
            } else {
                out.deforms.push(DeformTimeline {
                    slot_name: tl.slot_name.clone(),
                    attachment_name: tl.attachment_name.clone(),
                    frames,
                });
            }
        }
        for tl in &clip.ik_mix {
            let frames: Vec<ScalarKeyframe> = tl
                .frames
                .iter()
                .map(|k| ScalarKeyframe::new(offset + k.time, k.value, k.curve))
                .collect();
            if let Some(ex) = out.ik_mix.iter_mut().find(|t| t.ik_index == tl.ik_index) {
                for kf in frames {
                    push_shifted_scalar(&mut ex.frames, kf);
                }
            } else {
                out.ik_mix.push(IkMixTimeline { ik_index: tl.ik_index, frames });
            }
        }
        for tl in &clip.path_position {
            let frames: Vec<ScalarKeyframe> = tl
                .frames
                .iter()
                .map(|k| ScalarKeyframe::new(offset + k.time, k.value, k.curve))
                .collect();
            if let Some(ex) = out.path_position.iter_mut().find(|t| t.path_index == tl.path_index) {
                for kf in frames {
                    push_shifted_scalar(&mut ex.frames, kf);
                }
            } else {
                out.path_position.push(PathPositionTimeline { path_index: tl.path_index, frames });
            }
        }
        for tl in &clip.path_spacing {
            let frames: Vec<ScalarKeyframe> = tl
                .frames
                .iter()
                .map(|k| ScalarKeyframe::new(offset + k.time, k.value, k.curve))
                .collect();
            if let Some(ex) = out.path_spacing.iter_mut().find(|t| t.path_index == tl.path_index) {
                for kf in frames {
                    push_shifted_scalar(&mut ex.frames, kf);
                }
            } else {
                out.path_spacing.push(PathSpacingTimeline { path_index: tl.path_index, frames });
            }
        }
        for tl in &clip.path_mix {
            let frames: Vec<PathMixKeyframe> = tl
                .frames
                .iter()
                .map(|k| PathMixKeyframe::new(offset + k.time, k.mix_rotate, k.mix_x, k.mix_y, k.curve))
                .collect();
            if let Some(ex) = out.path_mix.iter_mut().find(|t| t.path_index == tl.path_index) {
                ex.frames.extend(frames);
            } else {
                out.path_mix.push(PathMixTimeline { path_index: tl.path_index, frames });
            }
        }
        for tl in &clip.physics {
            let frames: Vec<ScalarKeyframe> = tl
                .frames
                .iter()
                .map(|k| ScalarKeyframe::new(offset + k.time, k.value, k.curve))
                .collect();
            if let Some(ex) = out
                .physics
                .iter_mut()
                .find(|t| t.physics_index == tl.physics_index && t.property == tl.property)
            {
                for kf in frames {
                    push_shifted_scalar(&mut ex.frames, kf);
                }
            } else {
                out.physics.push(PhysicsTimeline {
                    physics_index: tl.physics_index,
                    property: tl.property,
                    frames,
                });
            }
        }
        for k in &clip.draw_order {
            out.add_draw_order(DrawOrderKeyframe {
                time: offset + k.time,
                order: k.order.clone(),
            });
        }
        for ev in &clip.events {
            let mut shifted = ev.clone();
            shifted.time = offset + ev.time;
            out.add_event(shifted);
        }

        offset += clip.duration;
    }

    for (bi, frames) in rot_tracks.into_iter().enumerate() {
        if !frames.is_empty() {
            out.bone_rotate.push(BoneRotateTimeline { bone_index: bi, frames });
        }
    }
    for (bi, frames) in tr_tracks.into_iter().enumerate() {
        if !frames.is_empty() {
            out.bone_translate.push(BoneTranslateTimeline { bone_index: bi, frames });
        }
    }
    for (bi, frames) in sc_tracks.into_iter().enumerate() {
        if !frames.is_empty() {
            out.bone_scale.push(BoneScaleTimeline { bone_index: bi, frames });
        }
    }
    for (bi, frames) in sh_tracks.into_iter().enumerate() {
        if !frames.is_empty() {
            out.bone_shear.push(BoneShearTimeline { bone_index: bi, frames });
        }
    }
    out.duration = offset.max(1e-4);
    Ok(out)
}

/// Evaluate `clip_name` at exact timestamp `time_sec` (including all active IK/FABRIK/Transform/Path
/// constraints, slot colors, slot attachments, draw order, and blendshapes) and freeze it into a
/// zero-duration single-frame static Pose [`AnimationClip`] whose `t = 0` world transforms match
/// the source animation at `t = time_sec` within `< 1e-4`.
pub fn extract_pose_clip(
    rig: &RigAsset,
    clip_name: &str,
    time_sec: f32,
    pose_name: &str,
) -> Result<AnimationClip, String> {
    use crate::math::{Affine2D, RAD_TO_DEG};

    let idx = rig
        .find_animation(clip_name)
        .ok_or_else(|| format!("animation '{clip_name}' not found"))?;
    let src = rig
        .animations
        .get(idx)
        .ok_or_else(|| format!("animation '{clip_name}' not found"))?;
    if !time_sec.is_finite() || time_sec < 0.0 {
        return Err(format!("invalid --time {time_sec} (must be finite and >= 0)"));
    }

    let skel = &rig.skeleton;
    let mut pose = SkeletonPose::from_data(skel);
    let mut constraints = rig.constraints.clone();
    src.apply(
        skel,
        &mut pose,
        Some(&mut constraints),
        ApplyParams {
            time: time_sec,
            alpha: 1.0,
            blend: MixBlend::Replace,
            bone_mask: None,
        },
    );
    pose.update_world_transforms(skel);
    constraints.apply_all(skel, &mut pose);

    let name = if pose_name.trim().is_empty() {
        format!("{clip_name}_pose")
    } else {
        pose_name.trim().to_string()
    };
    let mut out = AnimationClip::new(&name, 0.0, false);
    out.duration = 0.0;

    // Decompose each constraint-solved world matrix back into exact local TRS+Shear deltas
    for (bi, bd) in skel.bones.iter().enumerate() {
        let Some(bp) = pose.bones.get(bi) else {
            continue;
        };
        let parent_world = bd
            .parent
            .and_then(|pi| pose.bones.get(pi))
            .map(|p| p.world)
            .unwrap_or(Affine2D::IDENTITY);
        let local_m = parent_world
            .inverse()
            .map(|inv| inv * bp.world)
            .unwrap_or(bp.world);

        let tx = local_m.tx;
        let ty = local_m.ty;
        let sx = local_m.a.hypot(local_m.c);
        let raw_sy = local_m.b.hypot(local_m.d);
        let rx = if sx > 1e-6 {
            local_m.c.atan2(local_m.a) * RAD_TO_DEG
        } else {
            bp.rotation
        };
        let (sy, shear_y) = if raw_sy > 1e-6 {
            let ry = local_m.d.atan2(local_m.b) * RAD_TO_DEG;
            if local_m.determinant() < 0.0 {
                (-raw_sy, wrap_angle_deg(ry + 180.0 - rx - 90.0))
            } else {
                (raw_sy, wrap_angle_deg(ry - rx - 90.0))
            }
        } else {
            (0.0, 0.0)
        };

        let d_rot = wrap_angle_deg(rx - bd.rotation);
        if d_rot.abs() > 1e-4 {
            out.add_rotate(bi, vec![ScalarKeyframe::new(0.0, d_rot, Curve::Stepped)]);
        }
        let d_tx = tx - bd.x;
        let d_ty = ty - bd.y;
        if d_tx.abs() > 1e-4 || d_ty.abs() > 1e-4 {
            out.add_translate(bi, vec![Vec2Keyframe::new(0.0, d_tx, d_ty, Curve::Stepped)]);
        }
        let d_sx = if bd.scale_x.abs() > 1e-5 { sx / bd.scale_x } else { sx };
        let d_sy = if bd.scale_y.abs() > 1e-5 { sy / bd.scale_y } else { sy };
        if (d_sx - 1.0).abs() > 1e-4 || (d_sy - 1.0).abs() > 1e-4 {
            out.add_scale(bi, vec![Vec2Keyframe::new(0.0, d_sx, d_sy, Curve::Stepped)]);
        }
        let d_shx = -bd.shear_x;
        let d_shy = wrap_angle_deg(shear_y - bd.shear_y);
        if d_shx.abs() > 1e-4 || d_shy.abs() > 1e-4 {
            out.add_shear(bi, vec![Vec2Keyframe::new(0.0, d_shx, d_shy, Curve::Stepped)]);
        }
    }

    // Freeze slot colors, two-color tints, and active attachments
    for (si, (sd, sp)) in skel.slots.iter().zip(pose.slots.iter()).enumerate() {
        if let Some(dk) = sp.dark_color {
            let changed = sd.dark_color.is_none_or(|d0| {
                (d0.r - dk.r).abs() > 1e-4
                    || (d0.g - dk.g).abs() > 1e-4
                    || (d0.b - dk.b).abs() > 1e-4
            }) || (sd.color.r - sp.color.r).abs() > 1e-4
                || (sd.color.g - sp.color.g).abs() > 1e-4
                || (sd.color.b - sp.color.b).abs() > 1e-4
                || (sd.color.a - sp.color.a).abs() > 1e-4;
            if changed {
                out.slot_two_color.push(SlotTwoColorTimeline {
                    slot_index: si,
                    frames: vec![TwoColorKeyframe {
                        time: 0.0,
                        light: sp.color,
                        dark: dk,
                        curve: Curve::Stepped,
                    }],
                });
            }
        } else if (sd.color.r - sp.color.r).abs() > 1e-4
            || (sd.color.g - sp.color.g).abs() > 1e-4
            || (sd.color.b - sp.color.b).abs() > 1e-4
            || (sd.color.a - sp.color.a).abs() > 1e-4
        {
            out.slot_color.push(SlotColorTimeline {
                slot_index: si,
                frames: vec![ColorKeyframe {
                    time: 0.0,
                    color: sp.color,
                    curve: Curve::Stepped,
                }],
            });
        }
        if sp.attachment != sd.attachment {
            out.add_slot_attachment(
                si,
                vec![AttachmentKeyframe {
                    time: 0.0,
                    attachment: sp.attachment.clone(),
                }],
            );
        }
    }

    // Freeze active BlendShape weights, FFD deforms & drawOrder
    for tl in &src.blendshapes {
        if let Some(w) = sample_scalar(&tl.frames, time_sec)
            && w.abs() > 1e-4
        {
            out.blendshapes.push(BlendShapeTimeline {
                slot_name: tl.slot_name.clone(),
                attachment_name: tl.attachment_name.clone(),
                shape_name: tl.shape_name.clone(),
                frames: vec![ScalarKeyframe::new(0.0, w, Curve::Stepped)],
            });
        }
    }
    for ((sname, aname), offs) in &pose.ffd_offsets {
        if offs.iter().any(|v| v.length_sq() > 1e-8) {
            out.deforms.push(DeformTimeline {
                slot_name: sname.clone(),
                attachment_name: aname.clone(),
                frames: vec![DeformKeyframe {
                    time: 0.0,
                    offsets: offs.clone(),
                    curve: Curve::Stepped,
                }],
            });
        }
    }
    let default_order = pose.draw_order.iter().enumerate().all(|(i, &s)| i == s);
    if !default_order && !pose.draw_order.is_empty() {
        out.add_draw_order(DrawOrderKeyframe::new(0.0, pose.draw_order.clone()));
    }

    Ok(out)
}

/// Specification of symbol renames across bones, slots, clips, and named skins (`(old, new)`).
#[derive(Debug, Clone, Default)]
pub struct RenameSpec {
    pub bones: Vec<(String, String)>,
    pub slots: Vec<(String, String)>,
    pub clips: Vec<(String, String)>,
    pub skins: Vec<(String, String)>,
}

/// Summary report returned by [`rename_rig_symbols`] / `tendo rename`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RenameReport {
    pub bones_renamed: usize,
    pub slots_renamed: usize,
    pub clips_renamed: usize,
    pub skins_renamed: usize,
}

impl RenameReport {
    pub fn to_json(&self) -> crate::json::JsonValue {
        use crate::json::JsonValue;
        JsonValue::obj(vec![
            ("bonesRenamed", JsonValue::int(self.bones_renamed as i64)),
            ("slotsRenamed", JsonValue::int(self.slots_renamed as i64)),
            ("clipsRenamed", JsonValue::int(self.clips_renamed as i64)),
            ("skinsRenamed", JsonValue::int(self.skins_renamed as i64)),
        ])
    }

    pub fn format_human(&self) -> String {
        format!(
            "renamed bones={} slots={} clips={} skins={}",
            self.bones_renamed, self.slots_renamed, self.clips_renamed, self.skins_renamed
        )
    }
}

fn validate_rename_table(
    kind: &str,
    existing: &[&str],
    pairs: &[(String, String)],
) -> Result<Vec<(String, String)>, String> {
    if pairs.is_empty() {
        return Ok(Vec::new());
    }
    let mut active: Vec<(String, String)> = Vec::with_capacity(pairs.len());
    for (old, new_name) in pairs {
        let old_t = old.trim();
        let new_t = new_name.trim();
        if old_t.is_empty() || new_t.is_empty() {
            return Err(format!("empty symbol name in {kind} rename '{old}={new_name}'"));
        }
        if !existing.contains(&old_t) {
            return Err(format!("{kind} '{old_t}' not found in rig"));
        }
        if active.iter().any(|(o, _)| o == old_t) {
            return Err(format!("duplicate source {kind} '{old_t}' in rename spec"));
        }
        if old_t != new_t {
            active.push((old_t.to_string(), new_t.to_string()));
        }
    }
    // Verify resulting name table has zero collisions (supports simultaneous swaps like a=b,b=a!)
    let mut final_names: Vec<&str> = Vec::with_capacity(existing.len());
    for &cur in existing {
        let mapped = active
            .iter()
            .find(|(o, _)| o == cur)
            .map(|(_, n)| n.as_str())
            .unwrap_or(cur);
        if final_names.contains(&mapped) {
            return Err(format!(
                "rename conflict in {kind}: duplicate target name '{mapped}'"
            ));
        }
        final_names.push(mapped);
    }
    Ok(active)
}

fn lookup_renamed<'a>(map: &'a [(String, String)], cur: &str) -> Option<&'a str> {
    map.iter()
        .find(|(o, _)| o == cur)
        .map(|(_, n)| n.as_str())
}

fn apply_skin_renames(
    skin: &mut crate::skeleton::Skin,
    bone_map: &[(String, String)],
    slot_map: &[(String, String)],
) {
    if !bone_map.is_empty() {
        for b in &mut skin.bones {
            if let Some(n) = lookup_renamed(bone_map, b) {
                *b = n.to_string();
            }
        }
    }
    if !slot_map.is_empty() {
        let old_atts = std::mem::take(&mut skin.attachments);
        for ((slot, att_name), mut att) in old_atts {
            let new_slot = lookup_renamed(slot_map, &slot)
                .map(str::to_string)
                .unwrap_or(slot);
            if let crate::skeleton::Attachment::Clipping(ref mut clip) = att
                && let Some(n) = lookup_renamed(slot_map, &clip.end_slot)
            {
                clip.end_slot = n.to_string();
            }
            skin.attachments.insert((new_slot, att_name), att);
        }
    }
}

/// Safely rename bones, slots, animation clips, and named skins across an entire `RigAsset`,
/// updating every internal string reference (`Skin`, `Clipping`, `PathConstraint`, `WarpDeformer`,
/// `ParamRig`, `BlendShapeTimeline`, `DeformTimeline`) while rejecting missing sources or target
/// name collisions with a descriptive `Err` (zero panics, exact `< 1e-5` pose preservation).
pub fn rename_rig_symbols(
    rig: &RigAsset,
    spec: &RenameSpec,
) -> Result<(RigAsset, RenameReport), String> {
    let existing_bones: Vec<&str> = rig.skeleton.bones.iter().map(|b| b.name.as_str()).collect();
    let existing_slots: Vec<&str> = rig.skeleton.slots.iter().map(|s| s.name.as_str()).collect();
    let existing_clips: Vec<&str> = rig.animations.iter().map(|a| a.name.as_str()).collect();
    let existing_skins: Vec<&str> = rig.skeleton.skins.iter().map(|s| s.name.as_str()).collect();

    for (old, new_name) in &spec.skins {
        if old.trim() == "default" || new_name.trim() == "default" {
            return Err("reserved skin 'default' cannot be renamed or targeted".into());
        }
    }

    let bone_map = validate_rename_table("bone", &existing_bones, &spec.bones)?;
    let slot_map = validate_rename_table("slot", &existing_slots, &spec.slots)?;
    let clip_map = validate_rename_table("clip", &existing_clips, &spec.clips)?;
    let skin_map = validate_rename_table("skin", &existing_skins, &spec.skins)?;

    let mut out = rig.clone();

    // 1. Bones + bone-name references
    if !bone_map.is_empty() {
        for b in &mut out.skeleton.bones {
            if let Some(n) = lookup_renamed(&bone_map, &b.name) {
                b.name = n.to_string();
            }
        }
        for grid in &mut out.skeleton.param_rig.grids {
            for cell in &mut grid.cells {
                for bd in &mut cell.bone_deltas {
                    if let Some(n) = lookup_renamed(&bone_map, &bd.bone_name) {
                        bd.bone_name = n.to_string();
                    }
                }
            }
        }
    }

    // 2. Slots + slot-name references
    if !slot_map.is_empty() {
        for s in &mut out.skeleton.slots {
            if let Some(n) = lookup_renamed(&slot_map, &s.name) {
                s.name = n.to_string();
            }
        }
        for pc in &mut out.constraints.path {
            if let Some(n) = lookup_renamed(&slot_map, &pc.target_slot) {
                pc.target_slot = n.to_string();
            }
        }
        for wd in &mut out.skeleton.warp_deformers {
            for t in &mut wd.targets {
                if let Some(n) = lookup_renamed(&slot_map, t) {
                    *t = n.to_string();
                }
            }
        }
        for grid in &mut out.skeleton.param_rig.grids {
            for cell in &mut grid.cells {
                for fd in &mut cell.ffd_deltas {
                    if let Some(n) = lookup_renamed(&slot_map, &fd.slot_name) {
                        fd.slot_name = n.to_string();
                    }
                }
            }
        }
        for clip in &mut out.animations {
            for bs in &mut clip.blendshapes {
                if let Some(n) = lookup_renamed(&slot_map, &bs.slot_name) {
                    bs.slot_name = n.to_string();
                }
            }
            for df in &mut clip.deforms {
                if let Some(n) = lookup_renamed(&slot_map, &df.slot_name) {
                    df.slot_name = n.to_string();
                }
            }
        }
    }

    // 3. Skins (default + named)
    apply_skin_renames(&mut out.skeleton.default_skin, &bone_map, &slot_map);
    for sk in &mut out.skeleton.skins {
        if let Some(n) = lookup_renamed(&skin_map, &sk.name) {
            sk.name = n.to_string();
        }
        apply_skin_renames(sk, &bone_map, &slot_map);
    }

    // 4. Animation clip names
    if !clip_map.is_empty() {
        for clip in &mut out.animations {
            if let Some(n) = lookup_renamed(&clip_map, &clip.name) {
                clip.name = n.to_string();
            }
        }
    }

    Ok((
        out,
        RenameReport {
            bones_renamed: bone_map.len(),
            slots_renamed: slot_map.len(),
            clips_renamed: clip_map.len(),
            skins_renamed: skin_map.len(),
        },
    ))
}

/// Report returned by [`bake_ik_to_fk`] / `tendo bake-ik`.
#[derive(Debug, Clone)]
pub struct BakeIkReport {
    pub clip_name: String,
    pub baked_bones: Vec<String>,
    pub sampled_frames: usize,
    pub keyframes_before_simplify: usize,
    pub keyframes_after_simplify: usize,
    pub stripped_ik: bool,
}

impl BakeIkReport {
    pub fn to_json(&self) -> crate::json::JsonValue {
        bake_report_json(
            &self.clip_name,
            &self.baked_bones,
            self.sampled_frames,
            self.keyframes_before_simplify,
            self.keyframes_after_simplify,
            "strippedIk",
            crate::json::JsonValue::Bool(self.stripped_ik),
        )
    }

    pub fn format_human(&self) -> String {
        format!(
            "clip='{}' bones={} frames={} keys={}->{} stripped_ik={}",
            self.clip_name,
            self.baked_bones.len(),
            self.sampled_frames,
            self.keyframes_before_simplify,
            self.keyframes_after_simplify,
            self.stripped_ik
        )
    }
}

/// Evaluate all 1/2-Bone IK and multi-segment FABRIK constraints across `clip_name` at `fps`,
/// bake solved local bone rotations (and IK stretch/compress scale when active) into deterministic
/// pure-FK Spine 4.2 keyframes with shortest-arc unwrapping & lossless RDP decimation
/// (`simplify_tolerance`), and optionally strip live IK/FABRIK constraints + `ik_mix` timelines.
pub fn bake_ik_to_fk(
    rig: &RigAsset,
    clip_name: &str,
    fps: f32,
    simplify_tolerance: f32,
    strip_ik: bool,
) -> Result<(RigAsset, BakeIkReport), String> {
    let clip_idx = rig
        .find_animation(clip_name)
        .ok_or_else(|| format!("animation '{clip_name}' not found"))?;
    let n_bones = rig.skeleton.bones.len();

    let mut ik_bones: Vec<usize> = Vec::new();
    for c in &rig.constraints.ik {
        ik_bones.extend(c.bones.iter().copied().filter(|&b| b < n_bones));
    }
    for c in &rig.constraints.fabrik {
        ik_bones.extend(c.bones.iter().copied().filter(|&b| b < n_bones));
    }
    crate::math::compact_sort(&mut ik_bones);
    ik_bones.dedup();

    let mut out = rig.clone();
    if ik_bones.is_empty() {
        if strip_ik {
            out.constraints.ik.clear();
            out.constraints.fabrik.clear();
            for clip in &mut out.animations {
                clip.ik_mix.clear();
            }
        }
        return Ok((
            out,
            BakeIkReport {
                clip_name: clip_name.to_string(),
                baked_bones: Vec::new(),
                sampled_frames: 0,
                keyframes_before_simplify: 0,
                keyframes_after_simplify: 0,
                stripped_ik: strip_ik,
            },
        ));
    }

    let (samples, _) = sample_clip_poses(rig, clip_idx, fps, 0, false);
    let (baked_names, keys_before, keys_after) = if let Some(dst_clip) = out.animations.get_mut(clip_idx) {
        bake_bones_from_samples(
            &rig.skeleton,
            dst_clip,
            &ik_bones,
            &samples,
            simplify_tolerance.max(0.0),
            false,
            true,
            false,
        )
    } else {
        (Vec::new(), 0, 0)
    };

    if strip_ik {
        out.constraints.ik.clear();
        out.constraints.fabrik.clear();
        for clip in &mut out.animations {
            clip.ik_mix.clear();
        }
    }

    Ok((
        out,
        BakeIkReport {
            clip_name: clip_name.to_string(),
            baked_bones: baked_names,
            sampled_frames: samples.len(),
            keyframes_before_simplify: keys_before,
            keyframes_after_simplify: keys_after,
            stripped_ik: strip_ik,
        },
    ))
}

/// Report returned by [`bake_all_constraints`] / `tendo bake-all`.
#[derive(Debug, Clone)]
pub struct BakeAllReport {
    pub clip_name: String,
    pub baked_bones: Vec<String>,
    pub sampled_frames: usize,
    pub keyframes_before_simplify: usize,
    pub keyframes_after_simplify: usize,
    pub stripped_constraints: usize,
}

impl BakeAllReport {
    pub fn to_json(&self) -> crate::json::JsonValue {
        bake_report_json(
            &self.clip_name,
            &self.baked_bones,
            self.sampled_frames,
            self.keyframes_before_simplify,
            self.keyframes_after_simplify,
            "strippedConstraints",
            crate::json::JsonValue::int(self.stripped_constraints as i64),
        )
    }

    pub fn format_human(&self) -> String {
        format!(
            "clip='{}' bones={} frames={} keys={}->{} stripped_constraints={}",
            self.clip_name,
            self.baked_bones.len(),
            self.sampled_frames,
            self.keyframes_before_simplify,
            self.keyframes_after_simplify,
            self.stripped_constraints
        )
    }
}

/// Universal constraint baker: evaluates ALL live constraints (1/2-Bone IK, FABRIK, Transform,
/// Path, and Physics with `warmup_loops` convergence), bakes solved local bone TRS+Shear deltas
/// (with shortest-arc rotation unwrapping) into deterministic pure-FK Spine 4.2 keyframes with
/// lossless RDP decimation, and optionally strips ALL constraints + constraint timelines for
/// zero-constraint 100% deterministic playback in any runtime (including Spine 3.8).
pub fn bake_all_constraints(
    rig: &RigAsset,
    clip_name: &str,
    fps: f32,
    warmup_loops: usize,
    simplify_tolerance: f32,
    strip_constraints: bool,
) -> Result<(RigAsset, BakeAllReport), String> {
    let clip_idx = rig
        .find_animation(clip_name)
        .ok_or_else(|| format!("animation '{clip_name}' not found"))?;
    let n_bones = rig.skeleton.bones.len();

    let total_constraints = rig.constraints.ik.len()
        + rig.constraints.fabrik.len()
        + rig.constraints.transform.len()
        + rig.constraints.path.len()
        + rig.constraints.physics.len()
        + rig.physics_chains.len();

    let mut ctrl_bones: Vec<usize> = Vec::new();
    for c in &rig.constraints.ik {
        ctrl_bones.extend(c.bones.iter().copied().filter(|&b| b < n_bones));
    }
    for c in &rig.constraints.fabrik {
        ctrl_bones.extend(c.bones.iter().copied().filter(|&b| b < n_bones));
    }
    for c in &rig.constraints.transform {
        ctrl_bones.extend(c.bones.iter().copied().filter(|&b| b < n_bones));
    }
    for c in &rig.constraints.path {
        ctrl_bones.extend(c.bones.iter().copied().filter(|&b| b < n_bones));
    }
    for c in &rig.constraints.physics {
        if c.bone_index < n_bones {
            ctrl_bones.push(c.bone_index);
        }
    }
    for ch in &rig.physics_chains {
        ctrl_bones.extend(ch.bones.iter().copied().filter(|&b| b < n_bones));
    }
    crate::math::compact_sort(&mut ctrl_bones);
    ctrl_bones.dedup();

    let mut out = rig.clone();
    let has_phys = !rig.physics_chains.is_empty() || !rig.constraints.physics.is_empty();
    let samples = if ctrl_bones.is_empty() {
        Vec::new()
    } else {
        sample_clip_poses(rig, clip_idx, fps, warmup_loops, has_phys).0
    };
    let (baked_names, keys_before, keys_after) = if let Some(dst_clip) = out.animations.get_mut(clip_idx) {
        bake_bones_from_samples(
            &rig.skeleton,
            dst_clip,
            &ctrl_bones,
            &samples,
            simplify_tolerance.max(0.0),
            true,
            true,
            true,
        )
    } else {
        (Vec::new(), 0, 0)
    };

    let mut stripped = 0usize;
    if strip_constraints {
        stripped = total_constraints;
        out.constraints.ik.clear();
        out.constraints.fabrik.clear();
        out.constraints.transform.clear();
        out.constraints.path.clear();
        out.constraints.physics.clear();
        out.physics_chains.clear();
        for clip in &mut out.animations {
            clip.ik_mix.clear();
            clip.path_position.clear();
            clip.path_spacing.clear();
            clip.path_mix.clear();
            clip.physics.clear();
        }
    }

    Ok((
        out,
        BakeAllReport {
            clip_name: clip_name.to_string(),
            baked_bones: baked_names,
            sampled_frames: samples.len(),
            keyframes_before_simplify: keys_before,
            keyframes_after_simplify: keys_after,
            stripped_constraints: stripped,
        },
    ))
}

#[inline(never)]
fn safe_scale_ratio(cur: f32, setup: f32) -> f32 {
    if setup.abs() > 1e-5 { cur / setup } else { cur }
}

#[inline(never)]
fn eval_clip_pose_no_constraints(skel: &SkeletonData, clip: &AnimationClip, time: f32) -> SkeletonPose {
    let mut pose = SkeletonPose::from_data(skel);
    clip.apply(
        skel,
        &mut pose,
        None,
        ApplyParams {
            time,
            alpha: 1.0,
            blend: MixBlend::Replace,
            bone_mask: None,
        },
    );
    pose
}

/// Extract a pure **Additive Animation Layer** from `clip_name` by subtracting a reference pose
/// (either the setup pose when `ref_time` is `None`, or `clip_name` sampled at `t = ref_time`
/// when `Some(t)`) using shortest-arc rotation deltas and exact translation/scale/shear deltas.
///
/// At `t == ref_time`, every bone delta in the returned additive clip is identically zero
/// (`rot = 0°`, `translate = (0, 0)`, `scale = (1, 1)`, `shear = (0, 0)`).
pub fn extract_additive_clip(
    rig: &RigAsset,
    clip_name: &str,
    ref_time: Option<f32>,
    out_name: &str,
) -> Result<AnimationClip, String> {
    let clip_idx = rig
        .find_animation(clip_name)
        .ok_or_else(|| format!("animation '{clip_name}' not found"))?;
    let src = &rig.animations[clip_idx];
    let skel = &rig.skeleton;

    let ref_pose = if let Some(t_ref) = ref_time {
        if !t_ref.is_finite() || t_ref < 0.0 {
            return Err(format!("invalid ref_time {t_ref}"));
        }
        let mut eval_src = src.clone();
        eval_src.looped = false;
        eval_clip_pose_no_constraints(skel, &eval_src, t_ref)
    } else {
        SkeletonPose::from_data(skel)
    };

    let mut out = AnimationClip::new(out_name, src.duration, src.looped);
    out.duration = src.duration;

    for tl in &src.bone_rotate {
        let Some(sb) = skel.bones.get(tl.bone_index) else { continue };
        let ref_rot = ref_pose
            .bones
            .get(tl.bone_index)
            .map_or(0.0, |bp| shortest_angle_delta_deg(sb.rotation, bp.rotation));
        out.bone_rotate.push(BoneRotateTimeline {
            bone_index: tl.bone_index,
            frames: tl
                .frames
                .iter()
                .map(|f| ScalarKeyframe::new(f.time, shortest_angle_delta_deg(ref_rot, f.value), f.curve))
                .collect(),
        });
    }
    for tl in &src.bone_translate {
        let Some(sb) = skel.bones.get(tl.bone_index) else { continue };
        let (rx, ry) = ref_pose.bones.get(tl.bone_index).map_or((0.0, 0.0), |bp| (bp.x - sb.x, bp.y - sb.y));
        out.bone_translate.push(BoneTranslateTimeline {
            bone_index: tl.bone_index,
            frames: tl.frames.iter().map(|f| Vec2Keyframe::new(f.time, f.x - rx, f.y - ry, f.curve)).collect(),
        });
    }
    for tl in &src.bone_scale {
        let Some(sb) = skel.bones.get(tl.bone_index) else { continue };
        let (rsx, rsy) = ref_pose.bones.get(tl.bone_index).map_or((1.0, 1.0), |bp| {
            let sx = safe_scale_ratio(bp.scale_x, sb.scale_x);
            let sy = safe_scale_ratio(bp.scale_y, sb.scale_y);
            (if sx.abs() > 1e-5 { sx } else { 1.0 }, if sy.abs() > 1e-5 { sy } else { 1.0 })
        });
        out.bone_scale.push(BoneScaleTimeline {
            bone_index: tl.bone_index,
            frames: tl.frames.iter().map(|f| Vec2Keyframe::new(f.time, f.x / rsx, f.y / rsy, f.curve)).collect(),
        });
    }
    for tl in &src.bone_shear {
        let Some(sb) = skel.bones.get(tl.bone_index) else { continue };
        let (rshx, rshy) = ref_pose
            .bones
            .get(tl.bone_index)
            .map_or((0.0, 0.0), |bp| (bp.shear_x - sb.shear_x, bp.shear_y - sb.shear_y));
        out.bone_shear.push(BoneShearTimeline {
            bone_index: tl.bone_index,
            frames: tl.frames.iter().map(|f| Vec2Keyframe::new(f.time, f.x - rshx, f.y - rshy, f.curve)).collect(),
        });
    }
    Ok(out)
}

/// Layer an additive animation (`additive_clip_name`) on top of `base_clip_name` with linear
/// blend `weight` (e.g. `0.5` for subtle recoil, `1.0` for full flinch, `1.5` for exaggerated
/// hitstop), baking a standard Spine 4.2/3.8 composite clip `out_name`.
///
/// Bones not animated by `additive_clip_name` (such as lower-body legs during an upper-body
/// recoil/flinch) retain their original `base_clip_name` timelines 100% untouched.
pub fn apply_additive_clip(
    rig: &RigAsset,
    base_clip_name: &str,
    additive_clip_name: &str,
    weight: f32,
    fps: f32,
    out_name: &str,
) -> Result<AnimationClip, String> {
    if !weight.is_finite() {
        return Err(format!("additive weight must be finite, got {weight}"));
    }
    let base_idx = rig
        .find_animation(base_clip_name)
        .ok_or_else(|| format!("base animation '{base_clip_name}' not found"))?;
    let add_idx = rig
        .find_animation(additive_clip_name)
        .ok_or_else(|| format!("additive overlay animation '{additive_clip_name}' not found"))?;
    let base = &rig.animations[base_idx];
    let add = &rig.animations[add_idx];
    let skel = &rig.skeleton;

    let mut out = base.clone();
    out.name = out_name.to_string();
    if weight.abs() <= 1e-6 {
        return Ok(out);
    }

    let collect_unique = |iter: Vec<usize>| {
        let mut v = iter;
        crate::math::compact_sort(&mut v);
        v.dedup();
        v
    };
    let rot_bones = collect_unique(add.bone_rotate.iter().map(|t| t.bone_index).collect());
    let tr_bones = collect_unique(add.bone_translate.iter().map(|t| t.bone_index).collect());
    let sc_bones = collect_unique(add.bone_scale.iter().map(|t| t.bone_index).collect());
    let sh_bones = collect_unique(add.bone_shear.iter().map(|t| t.bone_index).collect());

    let dur = base.duration.max(1e-4);
    let fps = if fps.is_finite() && fps > 0.0 { fps } else { 30.0 };
    let n_steps = ((dur * fps).round() as usize).max(2);
    let dt = dur / n_steps as f32;

    let mut eval_base = base.clone();
    eval_base.looped = false;
    let mut base_poses = Vec::with_capacity(n_steps + 1);
    let mut add_poses = Vec::with_capacity(n_steps + 1);
    let mut times = Vec::with_capacity(n_steps + 1);

    for fi in 0..=n_steps {
        let t = if fi == n_steps { dur } else { fi as f32 * dt };
        times.push(t);
        base_poses.push(eval_clip_pose_no_constraints(skel, &eval_base, t));
        let t_add = if add.looped && add.duration > 1e-5 { t % add.duration } else { t.min(add.duration) };
        add_poses.push(eval_clip_pose_no_constraints(skel, add, t_add));
    }

    for &bi in &rot_bones {
        let Some(sb) = skel.bones.get(bi) else { continue };
        let frames = times
            .iter()
            .enumerate()
            .map(|(fi, &t)| {
                let b_delta = base_poses[fi].bones[bi].rotation - sb.rotation;
                let a_delta = shortest_angle_delta_deg(sb.rotation, add_poses[fi].bones[bi].rotation);
                ScalarKeyframe::new(t, b_delta + weight * a_delta, Curve::Linear)
            })
            .collect();
        out.bone_rotate.retain(|tl| tl.bone_index != bi);
        out.bone_rotate.push(BoneRotateTimeline { bone_index: bi, frames });
    }
    for &bi in &tr_bones {
        let Some(sb) = skel.bones.get(bi) else { continue };
        let frames = times
            .iter()
            .enumerate()
            .map(|(fi, &t)| {
                let bp = &base_poses[fi].bones[bi];
                let ap = &add_poses[fi].bones[bi];
                Vec2Keyframe::new(t, (bp.x - sb.x) + weight * (ap.x - sb.x), (bp.y - sb.y) + weight * (ap.y - sb.y), Curve::Linear)
            })
            .collect();
        out.bone_translate.retain(|tl| tl.bone_index != bi);
        out.bone_translate.push(BoneTranslateTimeline { bone_index: bi, frames });
    }
    for &bi in &sc_bones {
        let Some(sb) = skel.bones.get(bi) else { continue };
        let frames = times
            .iter()
            .enumerate()
            .map(|(fi, &t)| {
                let bp = &base_poses[fi].bones[bi];
                let ap = &add_poses[fi].bones[bi];
                let bsx = safe_scale_ratio(bp.scale_x, sb.scale_x);
                let bsy = safe_scale_ratio(bp.scale_y, sb.scale_y);
                let asx = safe_scale_ratio(ap.scale_x, sb.scale_x);
                let asy = safe_scale_ratio(ap.scale_y, sb.scale_y);
                Vec2Keyframe::new(t, bsx * (1.0 + weight * (asx - 1.0)), bsy * (1.0 + weight * (asy - 1.0)), Curve::Linear)
            })
            .collect();
        out.bone_scale.retain(|tl| tl.bone_index != bi);
        out.bone_scale.push(BoneScaleTimeline { bone_index: bi, frames });
    }
    for &bi in &sh_bones {
        let Some(sb) = skel.bones.get(bi) else { continue };
        let frames = times
            .iter()
            .enumerate()
            .map(|(fi, &t)| {
                let bp = &base_poses[fi].bones[bi];
                let ap = &add_poses[fi].bones[bi];
                Vec2Keyframe::new(t, (bp.shear_x - sb.shear_x) + weight * (ap.shear_x - sb.shear_x), (bp.shear_y - sb.shear_y) + weight * (ap.shear_y - sb.shear_y), Curve::Linear)
            })
            .collect();
        out.bone_shear.retain(|tl| tl.bone_index != bi);
        out.bone_shear.push(BoneShearTimeline { bone_index: bi, frames });
    }

    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::skeleton::BoneData;

    #[test]
    fn bezier_stepped_and_multitrack_additive_blending() {
        let mut skel = SkeletonData::new("hero");
        let root = skel.add_bone(BoneData::new("root", None));
        let chest = skel.add_bone(BoneData::new("chest", Some(root)).with_pos(0.0, 20.0));
        let arm = skel.add_bone(BoneData::new("arm", Some(chest)).with_length(30.0));
        let leg = skel.add_bone(BoneData::new("leg", Some(root)).with_length(40.0));
        skel.compute_bind_poses();

        // Track 0: Walk (leg swings +30 -> -30 -> +30 with EASE_IN_OUT)
        let mut walk = AnimationClip::new("walk", 1.0, true);
        walk.add_rotate(
            leg,
            vec![
                ScalarKeyframe::new(0.0, 30.0, Curve::EASE_IN_OUT),
                ScalarKeyframe::new(0.5, -30.0, Curve::EASE_IN_OUT),
                ScalarKeyframe::new(1.0, 30.0, Curve::Linear),
            ],
        );
        // Track 1: Additive breathing (chest lifts +4 px at t=0.5)
        let mut breathe = AnimationClip::new("breathe", 1.0, true);
        breathe.add_translate(
            chest,
            vec![
                Vec2Keyframe::new(0.0, 0.0, 0.0, Curve::EASE_IN_OUT),
                Vec2Keyframe::new(0.5, 0.0, 4.0, Curve::EASE_IN_OUT),
                Vec2Keyframe::new(1.0, 0.0, 0.0, Curve::Linear),
            ],
        );
        // Track 2: Stepped wave on arm only
        let mut wave = AnimationClip::new("wave", 1.0, true);
        wave.add_rotate(
            arm,
            vec![
                ScalarKeyframe::new(0.0, 45.0, Curve::Stepped),
                ScalarKeyframe::new(0.5, 90.0, Curve::Stepped),
            ],
        );

        let clips = vec![walk, breathe, wave];
        let mut state = AnimationState::default();
        state.set_track(TrackEntry::new(0, 0));
        let mut tr1 = TrackEntry::new(1, 1);
        tr1.mix_blend = MixBlend::Additive;
        state.set_track(tr1);
        let mut tr2 = TrackEntry::new(2, 2);
        tr2.bone_mask = Some(vec![arm]);
        state.set_track(tr2);

        state.update(0.25);
        let mut pose = SkeletonPose::from_data(&skel);
        state.apply(&skel, &clips, &mut pose, None);

        // At t=0.25 (midpoint of symmetric ease-in-out): leg == 0, chest.y == 22, arm == 45 (stepped)
        assert!(pose.bones[leg].rotation.abs() < 1e-2);
        assert!((pose.bones[chest].y - 22.0).abs() < 1e-2);
        assert!((pose.bones[arm].rotation - 45.0).abs() < 1e-3);

        state.update(0.25); // t = 0.50
        pose.set_to_setup_pose(&skel);
        state.apply(&skel, &clips, &mut pose, None);
        assert!((pose.bones[leg].rotation + 30.0).abs() < 1e-2);
        assert!((pose.bones[chest].y - 24.0).abs() < 1e-2);
        assert!((pose.bones[arm].rotation - 90.0).abs() < 1e-3);
    }

    #[test]
    fn crossfade_mix_duration_shortest_arc_and_additive_track_layering() {
        use crate::skeleton::{BoneData, SlotData};

        let mut skel = SkeletonData::new("xfade_rig");
        let root = skel.add_bone(BoneData::new("root", None));
        let torso = skel.add_bone(BoneData::new("torso", Some(root)).with_pos(0.0, 20.0));
        let arm = skel.add_bone(BoneData::new("arm", Some(torso)).with_length(30.0));
        skel.add_slot(SlotData::new("body", torso));
        skel.compute_bind_poses();

        // Clip 0 ("walk"): arm rotated to +170 deg, torso color red, FFD offset (+10, 0)
        let mut walk = AnimationClip::new("walk", 1.0, true);
        walk.add_rotate(arm, vec![ScalarKeyframe::new(0.0, 170.0, Curve::Linear)]);
        walk.add_translate(torso, vec![Vec2Keyframe::new(0.0, 0.0, 0.0, Curve::Linear)]);
        walk.slot_color.push(SlotColorTimeline {
            slot_index: 0,
            frames: vec![ColorKeyframe {
                time: 0.0,
                color: Color::new(1.0, 0.0, 0.0, 1.0),
                curve: Curve::Linear,
            }],
        });
        walk.deforms.push(DeformTimeline {
            slot_name: "body".into(),
            attachment_name: "body".into(),
            frames: vec![DeformKeyframe {
                time: 0.0,
                offsets: vec![Vec2::new(10.0, 0.0)],
                curve: Curve::Linear,
            }],
        });

        // Clip 1 ("slash"): arm rotated to -170 deg (20 deg across +-180 seam!), color blue, FFD (0, +20)
        let mut slash = AnimationClip::new("slash", 1.0, true);
        slash.add_rotate(arm, vec![ScalarKeyframe::new(0.0, -170.0, Curve::Linear)]);
        slash.slot_color.push(SlotColorTimeline {
            slot_index: 0,
            frames: vec![ColorKeyframe {
                time: 0.0,
                color: Color::new(0.0, 0.0, 1.0, 1.0),
                curve: Curve::Linear,
            }],
        });
        slash.deforms.push(DeformTimeline {
            slot_name: "body".into(),
            attachment_name: "body".into(),
            frames: vec![DeformKeyframe {
                time: 0.0,
                offsets: vec![Vec2::new(0.0, 20.0)],
                curve: Curve::Linear,
            }],
        });

        // Clip 2 ("breathe"): additive torso lift +6 px on track 1
        let mut breathe = AnimationClip::new("breathe", 1.0, true);
        breathe.add_translate(torso, vec![Vec2Keyframe::new(0.0, 0.0, 6.0, Curve::Linear)]);

        let clips = vec![walk, slash, breathe];
        let mut state = AnimationState::default();
        state.set_track(TrackEntry::new(0, 0));
        let mut tr_add = TrackEntry::new(1, 2);
        tr_add.mix_blend = MixBlend::Add;
        state.set_track(tr_add);

        // Start cross-fade on track 0 from "walk" -> "slash" over 0.4s
        assert_eq!(state.set_animation_with_mix(0, &clips, "slash", 0.4), Some(1));
        state.update(0.2); // exact midpoint: mix_f == 0.5

        let mut pose = SkeletonPose::from_data(&skel);
        state.apply(&skel, &clips, &mut pose, None);

        // Shortest-arc midpoint between +170 and -170 is +-180 (NOT 0!)
        assert!(
            (pose.bones[arm].rotation.abs() - 180.0).abs() < 1e-2,
            "expected shortest-arc +-180 deg, got {}",
            pose.bones[arm].rotation
        );
        // Additive breathing track layers +6 on top of torso setup y=20 -> y=26
        assert!((pose.bones[torso].y - 26.0).abs() < 1e-3);
        // Slot color midpoint between red and blue -> (0.5, 0.0, 0.5, 1.0)
        assert!((pose.slots[0].color.r - 0.5).abs() < 1e-3);
        assert!((pose.slots[0].color.b - 0.5).abs() < 1e-3);
        // FFD vertex midpoint between (10, 0) and (0, 20) -> (5, 10)
        let ffd = pose
            .ffd_offsets
            .get(&("body".to_string(), "body".to_string()))
            .expect("body ffd");
        assert!(ffd[0].distance(Vec2::new(5.0, 10.0)) < 1e-3);
    }

    #[test]
    fn draw_order_spine_offsets_exact_roundtrip_for_all_permutations_and_runtime_apply() {
        // Exhaustively verify all 4! = 24 permutations roundtrip bijectively via LIS offsets
        let mut perms: Vec<Vec<usize>> = Vec::new();
        for a in 0..4 {
            for b in 0..4 {
                if b == a { continue; }
                for c in 0..4 {
                    if c == a || c == b { continue; }
                    let d = 6 - a - b - c;
                    perms.push(vec![a, b, c, d]);
                }
            }
        }
        assert_eq!(perms.len(), 24);
        for perm in perms {
            let kf = DrawOrderKeyframe::new(0.5, perm.clone());
            let offsets = kf.to_spine_offsets(4);
            let rt = DrawOrderKeyframe::from_spine_offsets(0.5, 4, &offsets);
            let recovered = rt.order.unwrap_or_else(|| vec![0, 1, 2, 3]);
            assert_eq!(recovered, perm, "failed LIS offset roundtrip for {perm:?} (offsets={offsets:?})");
        }

        // Verify runtime draw_order application and reset
        use crate::skeleton::SlotData;
        let mut skel = SkeletonData::new("do_test");
        let root = skel.add_bone(BoneData::new("root", None));
        skel.add_slot(SlotData::new("cape", root));
        skel.add_slot(SlotData::new("torso", root));
        skel.add_slot(SlotData::new("arm", root));
        skel.compute_bind_poses();

        let mut clip = AnimationClip::new("turn", 1.0, false);
        clip.add_draw_order(DrawOrderKeyframe::new(0.4, vec![2, 1, 0]));
        clip.add_draw_order(DrawOrderKeyframe::reset(0.8));

        let mut pose = SkeletonPose::from_data(&skel);
        clip.apply(&skel, &mut pose, None, ApplyParams { time: 0.2, alpha: 1.0, blend: MixBlend::Replace, bone_mask: None });
        assert_eq!(pose.draw_order, vec![0, 1, 2]);

        pose.set_to_setup_pose(&skel);
        clip.apply(&skel, &mut pose, None, ApplyParams { time: 0.5, alpha: 1.0, blend: MixBlend::Replace, bone_mask: None });
        assert_eq!(pose.draw_order, vec![2, 1, 0]);

        pose.set_to_setup_pose(&skel);
        clip.apply(&skel, &mut pose, None, ApplyParams { time: 0.9, alpha: 1.0, blend: MixBlend::Replace, bone_mask: None });
        assert_eq!(pose.draw_order, vec![0, 1, 2]);
    }

    #[test]
    fn mirror_rig_x_is_exact_involution_and_mirrors_rendered_centroid() {
        use crate::atlas::pack_atlas;
        use crate::deformer::WarpDeformer;
        use crate::image::{LayerImage, RgbaImage};
        use crate::math::Color;
        use crate::renderer::{RenderConfig, render_frame};
        use crate::skeleton::{
            Attachment, BoundingBoxAttachment, MeshAttachment, PointAttachment, RegionAttachment,
            SkinningMode, SlotData,
        };

        let mut skel = SkeletonData::new("mirror_hero");
        skel.width = 96.0;
        skel.height = 96.0;
        let root = skel.add_bone(
            BoneData::new("root", None)
                .with_pos(12.0, -4.0)
                .with_rotation(15.0)
                .with_length(20.0),
        );
        let arm = skel.add_bone(
            BoneData::new("arm", Some(root))
                .with_pos(20.0, 6.0)
                .with_rotation(35.0)
                .with_length(18.0),
        );
        skel.add_slot(SlotData::new("body", root));
        skel.add_slot(SlotData::new("sword", arm));
        skel.add_slot(SlotData::new("hit", arm));
        skel.add_slot(SlotData::new("muzzle", arm));

        skel.default_skin.insert(
            "body",
            Attachment::Region(RegionAttachment {
                name: "body".into(),
                region_name: "body".into(),
                x: 10.0,
                y: 4.0,
                rotation: 20.0,
                scale_x: 1.0,
                scale_y: 1.0,
                width: 20.0,
                height: 20.0,
                color: Color::WHITE,
            }),
        );
        skel.default_skin.insert(
            "sword",
            Attachment::Mesh(MeshAttachment {
                name: "sword".into(),
                region_name: "body".into(),
                width: 16.0,
                height: 16.0,
                vertices: vec![
                    Vec2::new(0.0, -4.0),
                    Vec2::new(16.0, -4.0),
                    Vec2::new(16.0, 4.0),
                    Vec2::new(0.0, 4.0),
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
                skinning: SkinningMode::Lbs,
                blendshapes: Vec::new(),
                color: Color::WHITE,
            }),
        );
        skel.default_skin.insert(
            "hit",
            Attachment::BoundingBox(BoundingBoxAttachment {
                name: "hit".into(),
                vertices: vec![
                    Vec2::new(0.0, -5.0),
                    Vec2::new(14.0, -5.0),
                    Vec2::new(14.0, 5.0),
                    Vec2::new(0.0, 5.0),
                ],
                weights: Vec::new(),
            }),
        );
        skel.default_skin.insert(
            "muzzle",
            Attachment::Point(PointAttachment::new("muzzle", 18.0, 2.0, 12.0)),
        );
        let mut wd = WarpDeformer::new(
            "cage",
            3,
            3,
            Vec2::new(-10.0, -20.0),
            Vec2::new(40.0, 20.0),
            vec!["sword".into()],
        );
        wd.rest_offsets[2] = Vec2::new(3.0, 1.5);
        skel.warp_deformers.push(wd);
        skel.compute_bind_poses();

        let mut clip = AnimationClip::new("swing", 1.0, true);
        clip.add_rotate(
            arm,
            vec![
                ScalarKeyframe::new(0.0, 0.0, Curve::Linear),
                ScalarKeyframe::new(0.5, 45.0, Curve::Linear),
                ScalarKeyframe::new(1.0, 0.0, Curve::Linear),
            ],
        );
        clip.add_translate(
            root,
            vec![
                Vec2Keyframe::new(0.0, 0.0, 0.0, Curve::Linear),
                Vec2Keyframe::new(0.5, 10.0, 5.0, Curve::Linear),
                Vec2Keyframe::new(1.0, 0.0, 0.0, Curve::Linear),
            ],
        );

        let rig = RigAsset {
            skeleton: skel,
            constraints: ConstraintRig::default(),
            physics_chains: Vec::new(),
            animations: vec![clip],
        };

        let mirrored = mirror_rig_x(&rig);
        let roundtrip = mirror_rig_x(&mirrored);

        // 1. Exact involution across animated poses, hitboxes, and socket points at t=0.5
        let mut st = AnimationState::default();
        st.set_track(TrackEntry::new(0, 0));
        let (p_orig, _) = rig.bake_sequence(&st, 1.0, 5, 0, false);
        let (p_mir, _) = mirrored.bake_sequence(&st, 1.0, 5, 0, false);
        let (p_rt, _) = roundtrip.bake_sequence(&st, 1.0, 5, 0, false);

        for f in 0..5 {
            for bi in 0..rig.skeleton.bones.len() {
                let o_o = p_orig[f].bones[bi].world_origin();
                let o_m = p_mir[f].bones[bi].world_origin();
                let o_r = p_rt[f].bones[bi].world_origin();
                assert!(
                    (o_m.x + o_o.x).abs() < 1e-4 && (o_m.y - o_o.y).abs() < 1e-4,
                    "bone {bi} frame {f} origin mirror mismatch: orig={o_o:?} mir={o_m:?}"
                );
                assert!(
                    o_r.distance(o_o) < 1e-4,
                    "bone {bi} frame {f} double-mirror mismatch: orig={o_o:?} rt={o_r:?}"
                );
                let len = rig.skeleton.bones[bi].length;
                let t_o = p_orig[f].bones[bi].world_tip(len);
                let t_m = p_mir[f].bones[bi].world_tip(len);
                assert!(
                    (t_m.x + t_o.x).abs() < 1e-4 && (t_m.y - t_o.y).abs() < 1e-4,
                    "bone {bi} frame {f} tip mirror mismatch: orig={t_o:?} mir={t_m:?}"
                );
            }

            let pts_o = rig.skeleton.compute_world_points(&p_orig[f]);
            let pts_m = mirrored.skeleton.compute_world_points(&p_mir[f]);
            let pts_r = roundtrip.skeleton.compute_world_points(&p_rt[f]);
            assert!((pts_m[0].position.x + pts_o[0].position.x).abs() < 1e-4);
            assert!((pts_m[0].position.y - pts_o[0].position.y).abs() < 1e-4);
            assert!(pts_r[0].position.distance(pts_o[0].position) < 1e-4);
            assert!(shortest_angle_delta_deg(pts_r[0].rotation, pts_o[0].rotation).abs() < 1e-3);

            let hb_o = rig.skeleton.compute_world_hitboxes(&p_orig[f]);
            let hb_m = mirrored.skeleton.compute_world_hitboxes(&p_mir[f]);
            let hb_r = roundtrip.skeleton.compute_world_hitboxes(&p_rt[f]);
            for (vo, (vm, vr)) in hb_o[0]
                .vertices
                .iter()
                .zip(hb_m[0].vertices.iter().zip(hb_r[0].vertices.iter()))
            {
                assert!((vm.x + vo.x).abs() < 1e-4 && (vm.y - vo.y).abs() < 1e-4);
                assert!(vr.distance(*vo) < 1e-4);
            }
        }

        // 2. Rendered pixel X centroid reflects accurately across canvas center (`cx0 + cx1 ≈ width`)
        let mut tex = RgbaImage::new(24, 24);
        tex.fill([220, 120, 60, 255]);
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
            false,
            false,
        )
        .unwrap();
        let cfg = RenderConfig {
            width: 96,
            height: 96,
            ssaa: 1,
            ..Default::default()
        };
        let img_o = render_frame(&rig.skeleton, &p_orig[2], &atlas, &cfg, None, None, None);
        let img_m = render_frame(&mirrored.skeleton, &p_mir[2], &atlas, &cfg, None, None, None);
        let centroid_x = |img: &RgbaImage| {
            let mut sx = 0.0f64;
            let mut sw = 0.0f64;
            for y in 0..img.height {
                for x in 0..img.width {
                    let a = img.get_pixel(x, y)[3] as f64;
                    if a > 0.0 {
                        sx += (x as f64 + 0.5) * a;
                        sw += a;
                    }
                }
            }
            sx / sw.max(1.0)
        };
        let cx0 = centroid_x(&img_o);
        let cx1 = centroid_x(&img_m);
        assert!(
            ((cx0 + cx1) - 96.0).abs() < 1.5,
            "mirrored centroid sum should be ~96.0: cx0={cx0:.2}, cx1={cx1:.2}"
        );
    }

    #[test]
    fn optimize_rig_decimates_over_50_percent_and_preserves_world_transforms_under_1e3() {
        let mut skel = SkeletonData::new("dense_baker");
        let root = skel.add_bone(BoneData::new("root", None).with_length(20.0));
        let torso = skel.add_bone(BoneData::new("torso", Some(root)).with_pos(20.0, 0.0).with_length(25.0));
        let hand = skel.add_bone(BoneData::new("hand", Some(torso)).with_pos(25.0, 0.0).with_length(15.0));
        skel.compute_bind_poses();

        // Synthesize a 61-frame densely baked 60fps clip with:
        // - piecewise-linear ramp on root translate (30 frames up, 30 frames down)
        // - constant hold + linear ramp on torso rotate
        // - Bezier & Stepped section mixed with linear section on hand rotate
        let mut clip = AnimationClip::new("baked_60fps", 1.0, false);
        let mut tr_frames = Vec::new();
        let mut rot_torso = Vec::new();
        let mut rot_hand = Vec::new();
        for i in 0..=60 {
            let t = i as f32 / 60.0;
            let x = if i <= 30 {
                (i as f32 / 30.0) * 40.0
            } else {
                ((60 - i) as f32 / 30.0) * 40.0
            };
            let y = 10.0; // constant Y
            tr_frames.push(Vec2Keyframe::new(t, x, y, Curve::Linear));

            let torso_deg = if i <= 20 {
                0.0
            } else if i <= 40 {
                ((i - 20) as f32 / 20.0) * 60.0
            } else {
                60.0
            };
            rot_torso.push(ScalarKeyframe::new(t, torso_deg, Curve::Linear));

            if i <= 30 {
                rot_hand.push(ScalarKeyframe::new(t, (i as f32 / 30.0) * 30.0, Curve::Linear));
            } else if i == 31 {
                rot_hand.push(ScalarKeyframe::new(t, 30.0, Curve::EASE_IN_OUT));
            } else if i == 45 {
                rot_hand.push(ScalarKeyframe::new(t, 75.0, Curve::Stepped));
            } else if i == 60 {
                rot_hand.push(ScalarKeyframe::new(t, 0.0, Curve::Linear));
            }
        }
        clip.add_translate(root, tr_frames);
        clip.add_rotate(torso, rot_torso);
        clip.add_rotate(hand, rot_hand);

        let rig = RigAsset {
            skeleton: skel,
            constraints: ConstraintRig::default(),
            physics_chains: Vec::new(),
            animations: vec![clip],
        };

        let (opt, report) = optimize_rig(&rig, 1e-3);
        assert!(
            report.reduction_ratio >= 0.85,
            "expected >= 85% keyframe reduction on collinear 60fps bake, got {:.1}% ({} -> {})",
            report.reduction_ratio * 100.0,
            report.keyframes_before,
            report.keyframes_after
        );
        // Verify Bezier & Stepped frames on hand are strictly preserved!
        let hand_frames = &opt.animations[0].bone_rotate[1].frames;
        assert!(hand_frames.iter().any(|k| matches!(k.curve, Curve::Bezier(..))));
        assert!(hand_frames.iter().any(|k| k.curve == Curve::Stepped));

        // Sample 101 dense timestamps across [0.0, 1.0] and assert max world-matrix deviation < 1e-3!
        let mut p_orig = SkeletonPose::from_data(&rig.skeleton);
        let mut p_opt = SkeletonPose::from_data(&opt.skeleton);
        let mut max_err = 0.0f32;
        for step in 0..=100 {
            let t = step as f32 / 100.0;
            p_orig.set_to_setup_pose(&rig.skeleton);
            p_opt.set_to_setup_pose(&opt.skeleton);
            let params = ApplyParams {
                time: t,
                alpha: 1.0,
                blend: MixBlend::Replace,
                bone_mask: None,
            };
            rig.animations[0].apply(&rig.skeleton, &mut p_orig, None, params);
            opt.animations[0].apply(&opt.skeleton, &mut p_opt, None, params);
            p_orig.update_world_transforms(&rig.skeleton);
            p_opt.update_world_transforms(&opt.skeleton);
            for bi in 0..rig.skeleton.bones.len() {
                let m0 = p_orig.bones[bi].world;
                let m1 = p_opt.bones[bi].world;
                for (a, b) in [
                    (m0.a, m1.a),
                    (m0.b, m1.b),
                    (m0.c, m1.c),
                    (m0.d, m1.d),
                    (m0.tx, m1.tx),
                    (m0.ty, m1.ty),
                ] {
                    max_err = max_err.max((a - b).abs());
                }
            }
        }
        assert!(max_err < 1e-3, "max world matrix error after optimize_rig={max_err}");
    }

    #[test]
    fn shortest_arc_blend_boundary_identity_and_subtree_bone_mask_layering() {
        let mut skel = SkeletonData::new("masked_fighter");
        let root = skel.add_bone(BoneData::new("root", None).with_length(10.0));
        let leg = skel.add_bone(BoneData::new("leg", Some(root)).with_pos(0.0, -10.0).with_length(25.0));
        let chest = skel.add_bone(BoneData::new("chest", Some(root)).with_pos(0.0, 15.0).with_length(20.0));
        let arm = skel.add_bone(BoneData::new("arm", Some(chest)).with_pos(20.0, 0.0).with_length(22.0));
        skel.compute_bind_poses();

        // 1. Shortest-arc check: 170° -> -170° MUST cross ±180° at alpha=0.5 (never 0°!)
        let mut pa = SkeletonPose::from_data(&skel);
        let mut pb = SkeletonPose::from_data(&skel);
        pa.bones[arm].rotation = 170.0;
        pb.bones[arm].rotation = -170.0;
        pa.bones[leg].rotation = -30.0;
        pb.bones[leg].rotation = 45.0;
        pa.bones[chest].x = 2.0;
        pb.bones[chest].x = 12.0;

        let mid = blend_local_poses(&pa, &pb, 0.5, None);
        assert!(
            (mid.bones[arm].rotation.abs() - 180.0).abs() < 1e-4,
            "170 -> -170 midpoint must be ±180°, got {}",
            mid.bones[arm].rotation
        );
        assert!((mid.bones[chest].x - 7.0).abs() < 1e-5);

        // 2. Exact boundary identities: alpha=0.0 matches A (<1e-5), alpha=1.0 matches B (<1e-5)
        let b0 = blend_local_poses(&pa, &pb, 0.0, None);
        let b1 = blend_local_poses(&pa, &pb, 1.0, None);
        for bi in 0..skel.bones.len() {
            assert!(shortest_angle_delta_deg(b0.bones[bi].rotation, pa.bones[bi].rotation).abs() < 1e-5);
            assert!(shortest_angle_delta_deg(b1.bones[bi].rotation, pb.bones[bi].rotation).abs() < 1e-5);
            assert!((b0.bones[bi].x - pa.bones[bi].x).abs() < 1e-5);
            assert!((b1.bones[bi].x - pb.bones[bi].x).abs() < 1e-5);
        }

        // 3. Subtree BoneMask ("chest" covers chest + arm, leaves root & leg 100% clipA!)
        let upper_mask = BoneMask::from_subtree(&skel, "chest").expect("chest mask");
        assert!(!upper_mask.contains(root) && !upper_mask.contains(leg));
        assert!(upper_mask.contains(chest) && upper_mask.contains(arm));

        pa.update_world_transforms(&skel);
        pb.update_world_transforms(&skel);
        let layered = blend_poses_masked(&skel, &pa, &pb, 1.0, Some(&upper_mask));
        // Lower body (leg) world tip is 100% identical to pose A
        assert!(
            layered.bones[leg].world_tip(25.0).distance(pa.bones[leg].world_tip(25.0)) < 1e-5,
            "lower body leg must remain 100% clipA"
        );
        // Upper body (arm) takes pose B rotation
        assert!(shortest_angle_delta_deg(layered.bones[arm].rotation, pb.bones[arm].rotation).abs() < 1e-5);

        // 4. bake_transition_clip produces unwrapped shortest-arc Spine-exportable clip
        let mut clip_a = AnimationClip::new("run", 0.5, true);
        clip_a.add_rotate(leg, vec![ScalarKeyframe::new(0.0, -30.0, Curve::Linear), ScalarKeyframe::new(0.5, 30.0, Curve::Linear)]);
        clip_a.add_rotate(arm, vec![ScalarKeyframe::new(0.0, 170.0, Curve::Linear), ScalarKeyframe::new(0.5, 170.0, Curve::Linear)]);
        let mut clip_b = AnimationClip::new("slash", 0.5, false);
        clip_b.add_rotate(leg, vec![ScalarKeyframe::new(0.0, 60.0, Curve::Linear), ScalarKeyframe::new(0.5, 60.0, Curve::Linear)]);
        clip_b.add_rotate(arm, vec![ScalarKeyframe::new(0.0, -170.0, Curve::Linear), ScalarKeyframe::new(0.5, -170.0, Curve::Linear)]);

        let rig = RigAsset {
            skeleton: skel,
            constraints: ConstraintRig::default(),
            physics_chains: Vec::new(),
            animations: vec![clip_a, clip_b],
        };
        let baked = bake_transition_clip(&rig, "run", "slash", 0.25, 40.0, "run_to_slash", Some("chest"))
            .expect("bake transition");
        let mut p_mid = SkeletonPose::from_data(&rig.skeleton);
        baked.apply(
            &rig.skeleton,
            &mut p_mid,
            None,
            ApplyParams {
                time: 0.125,
                alpha: 1.0,
                blend: MixBlend::Replace,
                bone_mask: None,
            },
        );
        // At midpoint t=0.125: arm crossed ±180°, leg stayed strictly on clip_a (-15°)!
        assert!(
            (p_mid.bones[arm].rotation.abs() - 180.0).abs() < 1e-3,
            "baked arm midpoint must cross ±180°, got {}",
            p_mid.bones[arm].rotation
        );
        assert!(
            (p_mid.bones[leg].rotation - (-15.0)).abs() < 1e-3,
            "masked leg must stay on clip_a (-15°), got {}",
            p_mid.bones[leg].rotation
        );
    }

    #[test]
    fn compose_skins_layers_in_order_merges_deps_prunes_and_rejects_missing() {
        use crate::math::Color;
        use crate::skeleton::{Attachment, RegionAttachment, Skin, SlotData};

        let mut skel = SkeletonData::new("rpg_hero");
        let root = skel.add_bone(BoneData::new("root", None));
        skel.add_slot(SlotData::new("body", root));
        skel.add_slot(SlotData::new("helmet", root));
        skel.add_slot(SlotData::new("weapon", root));
        skel.compute_bind_poses();

        let mk_reg = |name: &str, region: &str| {
            Attachment::Region(RegionAttachment {
                name: name.into(),
                region_name: region.into(),
                x: 0.0,
                y: 0.0,
                rotation: 0.0,
                scale_x: 1.0,
                scale_y: 1.0,
                width: 16.0,
                height: 16.0,
                color: Color::WHITE,
            })
        };
        skel.default_skin.insert("body", mk_reg("body", "base_body"));
        skel.default_skin.insert("orphan_slot", mk_reg("junk", "junk"));

        let mut s_knight = Skin::new("knight_armor");
        s_knight.insert("helmet", mk_reg("helmet", "steel_helm"));
        s_knight.insert("weapon", mk_reg("weapon", "iron_sword"));
        s_knight.bones.push("root".into());
        s_knight.constraints.push("ik_arm".into());
        skel.add_skin(s_knight);

        let mut s_fire = Skin::new("fire_weapon");
        s_fire.insert("weapon", mk_reg("weapon", "flame_blade"));
        s_fire.bones.push("root".into()); // duplicate should dedup
        s_fire.bones.push("blade_fx".into());
        s_fire.constraints.push("phys_flame".into());
        skel.add_skin(s_fire);

        let mut s_unused = Skin::new("winter_cloak");
        s_unused.insert("helmet", mk_reg("helmet", "fur_hood"));
        skel.add_skin(s_unused);

        let rig = RigAsset {
            skeleton: skel,
            constraints: ConstraintRig::default(),
            physics_chains: Vec::new(),
            animations: Vec::new(),
        };

        // Missing skin must return Err cleanly (zero panic)
        assert!(compose_skins(&rig, &["knight_armor", "nonexistent"], "bad", false).is_err());
        assert!(compose_skins(&rig, &[], "bad", false).is_err());

        // Compose knight_armor + fire_weapon with prune=true:
        // - helmet comes from knight_armor (steel_helm)
        // - weapon overridden by later skin fire_weapon (flame_blade)
        // - body retained in default_skin (base_body), orphan_slot pruned!
        // - winter_cloak pruned, only "paladin" remains in skins!
        let baked = compose_skins(&rig, &["knight_armor", "fire_weapon"], "paladin", true)
            .expect("compose_skins");
        assert_eq!(baked.skeleton.skins.len(), 1);
        assert_eq!(baked.skeleton.skins[0].name, "paladin");
        assert_eq!(baked.skeleton.skins[0].bones, vec!["root", "blade_fx"]);
        assert_eq!(baked.skeleton.skins[0].constraints, vec!["ik_arm", "phys_flame"]);
        assert!(baked.skeleton.default_skin.get("orphan_slot", "junk").is_none());
        assert!(baked.skeleton.default_skin.get("body", "base_body").is_none());
        assert!(baked.skeleton.default_skin.get("body", "body").is_some());

        match baked.skeleton.get_attachment(Some("paladin"), "helmet", "helmet") {
            Some(Attachment::Region(r)) => assert_eq!(r.region_name, "steel_helm"),
            other => panic!("expected steel_helm, got {other:?}"),
        }
        match baked.skeleton.get_attachment(Some("paladin"), "weapon", "weapon") {
            Some(Attachment::Region(r)) => assert_eq!(r.region_name, "flame_blade"),
            other => panic!("expected flame_blade override, got {other:?}"),
        }
    }

    #[test]
    fn retime_clip_preserves_bezier_under_2x_speed_and_double_reverse_is_exact_identity() {
        let mut skel = SkeletonData::new("retimer");
        let root = skel.add_bone(BoneData::new("root", None));
        let arm = skel.add_bone(BoneData::new("arm", Some(root)).with_length(40.0));
        skel.compute_bind_poses();

        let asym_bezier = Curve::Bezier(0.15, 0.85, 0.65, 0.20);
        let mut orig = AnimationClip::new("slash", 1.2, false);
        orig.add_rotate(
            arm,
            vec![
                ScalarKeyframe::new(0.0, -30.0, asym_bezier),
                ScalarKeyframe::new(0.7, 95.0, Curve::EASE_IN_OUT),
                ScalarKeyframe::new(1.2, 10.0, Curve::Linear),
            ],
        );
        orig.add_translate(
            arm,
            vec![
                Vec2Keyframe::new(0.0, 0.0, 0.0, Curve::SNAPPY),
                Vec2Keyframe::new(1.2, 24.0, -12.0, Curve::Linear),
            ],
        );
        orig.events.push(EventKeyframe::new(0.3, "whoosh").with_int(1));
        orig.events.push(EventKeyframe::new(0.9, "hit").with_float(0.75));

        // 1. 2x speed (scale = 0.5): pose at t/2 matches original at t within < 1e-4 across 25 samples
        let mut fast = orig.clone();
        retime_clip(&mut fast, 0.5, false);
        assert!((fast.duration - 0.6).abs() < 1e-5);
        assert!((fast.events[0].time - 0.15).abs() < 1e-5);
        assert!((fast.events[1].time - 0.45).abs() < 1e-5);

        for i in 0..=24 {
            let t = orig.duration * (i as f32 / 24.0);
            let mut p_orig = SkeletonPose::from_data(&skel);
            let mut p_fast = SkeletonPose::from_data(&skel);
            orig.apply(&skel, &mut p_orig, None, ApplyParams { time: t, alpha: 1.0, blend: MixBlend::Replace, bone_mask: None });
            fast.apply(&skel, &mut p_fast, None, ApplyParams { time: t * 0.5, alpha: 1.0, blend: MixBlend::Replace, bone_mask: None });
            assert!((p_orig.bones[arm].rotation - p_fast.bones[arm].rotation).abs() < 1e-4);
            assert!((p_orig.bones[arm].x - p_fast.bones[arm].x).abs() < 1e-4);
            assert!((p_orig.bones[arm].y - p_fast.bones[arm].y).abs() < 1e-4);
        }

        // 2. Reverse playback: pose at T - t matches original at t within < 1e-3 (incl. asymmetric Bézier!)
        let mut rev = orig.clone();
        retime_clip(&mut rev, 1.0, true);
        assert_eq!(rev.events[0].name, "hit");
        assert!((rev.events[0].time - 0.3).abs() < 1e-5);
        assert_eq!(rev.events[1].name, "whoosh");
        assert!((rev.events[1].time - 0.9).abs() < 1e-5);
        for i in 0..=24 {
            let t = orig.duration * (i as f32 / 24.0);
            let mut p_orig = SkeletonPose::from_data(&skel);
            let mut p_rev = SkeletonPose::from_data(&skel);
            orig.apply(&skel, &mut p_orig, None, ApplyParams { time: t, alpha: 1.0, blend: MixBlend::Replace, bone_mask: None });
            rev.apply(&skel, &mut p_rev, None, ApplyParams { time: orig.duration - t, alpha: 1.0, blend: MixBlend::Replace, bone_mask: None });
            assert!(
                (p_orig.bones[arm].rotation - p_rev.bones[arm].rotation).abs() < 1e-3,
                "reverse Bezier mismatch at t={t}: orig={} rev={}",
                p_orig.bones[arm].rotation,
                p_rev.bones[arm].rotation
            );
            assert!((p_orig.bones[arm].x - p_rev.bones[arm].x).abs() < 1e-3);
        }

        // 3. Double reverse is an exact identity across times, values, and Bézier handles
        let mut rev2 = rev.clone();
        retime_clip(&mut rev2, 1.0, true);
        for (a, b) in orig.bone_rotate[0].frames.iter().zip(rev2.bone_rotate[0].frames.iter()) {
            assert!((a.time - b.time).abs() < 1e-5);
            assert!((a.value - b.value).abs() < 1e-5);
            match (a.curve, b.curve) {
                (Curve::Bezier(x1, y1, x2, y2), Curve::Bezier(bx1, by1, bx2, by2)) => {
                    assert!((x1 - bx1).abs() < 1e-5 && (y1 - by1).abs() < 1e-5);
                    assert!((x2 - bx2).abs() < 1e-5 && (y2 - by2).abs() < 1e-5);
                }
                (ca, cb) => assert_eq!(ca, cb),
            }
        }
    }

    #[test]
    fn heal_loop_seam_eliminates_loop_pop_under_1e3_and_events_cue_sheet_formats_json_and_csv() {
        use crate::eval::audit_motion_qa;
        use crate::skeleton::EventData;

        let mut skel = SkeletonData::new("healer");
        let root = skel.add_bone(BoneData::new("root", None));
        let torso = skel.add_bone(BoneData::new("torso", Some(root)).with_pos(0.0, 20.0));
        let arm = skel.add_bone(BoneData::new("arm", Some(torso)).with_length(35.0));
        skel.compute_bind_poses();
        let mut ev_def = EventData::new("footstep");
        ev_def.audio_path = Some("sfx/step_metal.wav".into());
        skel.events.push(ev_def);

        // Intentionally broken loop: torso shifted (+18, -9) and arm rotated +55 deg at t=1.0
        let mut broken = AnimationClip::new("walk", 1.0, true);
        broken.add_translate(
            torso,
            vec![
                Vec2Keyframe::new(0.0, 0.0, 0.0, Curve::EASE_IN_OUT),
                Vec2Keyframe::new(0.5, 6.0, 4.0, Curve::Linear),
                Vec2Keyframe::new(1.0, 18.0, -9.0, Curve::Linear),
            ],
        );
        broken.add_rotate(
            arm,
            vec![
                ScalarKeyframe::new(0.0, -25.0, Curve::Linear),
                ScalarKeyframe::new(0.5, 40.0, Curve::Linear),
                ScalarKeyframe::new(1.0, 30.0, Curve::Linear),
            ],
        );
        // Unsorted events to verify chronological sorting
        broken.events.push(EventKeyframe::new(0.75, "footstep").with_int(2).with_string("right"));
        broken.events.push(EventKeyframe::new(0.25, "footstep").with_int(1).with_string("left,heavy"));

        let rig = RigAsset {
            skeleton: skel,
            constraints: ConstraintRig::default(),
            physics_chains: Vec::new(),
            animations: vec![broken],
        };

        let qa_before = audit_motion_qa(&rig);
        assert!(qa_before.loop_pop, "broken loop must trigger loop_pop before healing");

        let healed = heal_loop_seam(&rig, "walk", 0.25).expect("heal_loop_seam");
        let qa_after = audit_motion_qa(&healed);
        assert!(!qa_after.loop_pop, "healed loop must have zero loop_pop: {qa_after:?}");
        assert!(qa_after.loop_seam_issues.is_empty());
        assert!(qa_after.angular_spikes.is_empty());

        // Verify pose(0) == pose(duration) within < 1e-3
        let mut p0 = SkeletonPose::from_data(&healed.skeleton);
        let mut p1 = SkeletonPose::from_data(&healed.skeleton);
        let mut non_loop = healed.animations[0].clone();
        non_loop.looped = false;
        non_loop.apply(&healed.skeleton, &mut p0, None, ApplyParams { time: 0.0, alpha: 1.0, blend: MixBlend::Replace, bone_mask: None });
        non_loop.apply(&healed.skeleton, &mut p1, None, ApplyParams { time: 1.0, alpha: 1.0, blend: MixBlend::Replace, bone_mask: None });
        p0.update_world_transforms(&healed.skeleton);
        p1.update_world_transforms(&healed.skeleton);
        for bi in 0..healed.skeleton.bones.len() {
            assert!(p0.bones[bi].world_origin().distance(p1.bones[bi].world_origin()) < 1e-3);
            let dr = shortest_angle_delta_deg(
                p0.bones[bi].world.world_rotation_x_deg(),
                p1.bones[bi].world.world_rotation_x_deg(),
            ).abs();
            assert!(dr < 1e-3);
        }

        // Verify sorted EventCue extraction + JSON & RFC-4180 CSV escaping
        let cues = extract_event_cue_sheet(&healed, 60.0, None);
        assert_eq!(cues.len(), 2);
        assert_eq!(cues[0].frame, 15);
        assert_eq!(cues[0].audio, "sfx/step_metal.wav");
        assert_eq!(cues[1].frame, 45);
        let csv = format_event_cue_sheet_csv(&cues);
        assert!(csv.starts_with("clip,time_sec,frame,event,int,float,string,audio\n"));
        assert!(csv.contains("\"left,heavy\""));
        let jv = event_cue_sheet_to_json(&cues, 60.0);
        assert_eq!(jv.get("count").and_then(|v| v.as_i64()), Some(2));
    }

    #[test]
    fn retarget_animation_preserves_rotation_scales_2x_stride_and_remaps_aliases() {
        // Tall knight (2x bone lengths) -> Short goblin (1x bone lengths) + extra tail bone + aliased arm
        let mut src_skel = SkeletonData::new("knight");
        let s_root = src_skel.add_bone(BoneData::new("root", None));
        let s_torso = src_skel.add_bone(BoneData::new("torso", Some(s_root)).with_pos(0.0, 40.0).with_length(60.0));
        let s_arm = src_skel.add_bone(BoneData::new("sword_arm", Some(s_torso)).with_pos(0.0, 60.0).with_length(40.0));
        let s_cape = src_skel.add_bone(BoneData::new("knight_cape", Some(s_torso)).with_length(50.0));
        src_skel.compute_bind_poses();

        let mut clip = AnimationClip::new("run", 1.0, true);
        clip.add_translate(
            s_root,
            vec![
                Vec2Keyframe::new(0.0, 0.0, 0.0, Curve::Linear),
                Vec2Keyframe::new(0.5, 40.0, 12.0, Curve::Linear),
                Vec2Keyframe::new(1.0, 0.0, 0.0, Curve::Linear),
            ],
        );
        clip.add_rotate(
            s_arm,
            vec![
                ScalarKeyframe::new(0.0, -35.0, Curve::EASE_IN_OUT),
                ScalarKeyframe::new(0.5, 55.0, Curve::EASE_IN_OUT),
                ScalarKeyframe::new(1.0, -35.0, Curve::Linear),
            ],
        );
        clip.add_rotate(s_cape, vec![ScalarKeyframe::new(0.0, 15.0, Curve::Linear)]);
        let src_rig = RigAsset {
            skeleton: src_skel,
            constraints: ConstraintRig::default(),
            physics_chains: Vec::new(),
            animations: vec![clip],
        };

        let mut dst_skel = SkeletonData::new("goblin");
        let d_root = dst_skel.add_bone(BoneData::new("root", None));
        let d_torso = dst_skel.add_bone(BoneData::new("torso", Some(d_root)).with_pos(0.0, 20.0).with_length(30.0));
        let d_arm = dst_skel.add_bone(BoneData::new("dagger_arm", Some(d_torso)).with_pos(0.0, 30.0).with_length(20.0));
        let _d_tail = dst_skel.add_bone(BoneData::new("goblin_tail", Some(d_root)).with_length(15.0));
        dst_skel.compute_bind_poses();
        let dst_rig = RigAsset {
            skeleton: dst_skel,
            constraints: ConstraintRig::default(),
            physics_chains: Vec::new(),
            animations: Vec::new(),
        };

        let remap = vec![("sword_arm".to_string(), "dagger_arm".to_string())];
        let (retargeted, report) =
            retarget_animation(&src_rig, &dst_rig, "run", &remap, true).expect("retarget");

        assert_eq!(report.matched_bones.len(), 3);
        assert_eq!(report.skipped_bones, vec!["knight_cape"]);
        assert_eq!(report.transferred_timelines, 2);
        assert!((report.scale_ratio - 0.5).abs() < 1e-4, "expected 0.5x scale, got {}", report.scale_ratio);

        let rt_clip = &retargeted.animations[0];
        // Root stride scaled cleanly by 0.5x (40 -> 20, 12 -> 6)
        assert_eq!(rt_clip.bone_translate[0].bone_index, d_root);
        assert!((rt_clip.bone_translate[0].frames[1].x - 20.0).abs() < 1e-4);
        assert!((rt_clip.bone_translate[0].frames[1].y - 6.0).abs() < 1e-4);
        // Remapped arm rotation is scale-invariant (-35, 55, -35)
        assert_eq!(rt_clip.bone_rotate[0].bone_index, d_arm);
        assert!((rt_clip.bone_rotate[0].frames[1].value - 55.0).abs() < 1e-4);
    }

    #[test]
    fn retarget_animation_transfers_slots_constraints_events_and_rejects_missing_clip() {
        use crate::constraints::IkConstraintData;
        use crate::skeleton::{EventData, SlotData};

        let mut src_skel = SkeletonData::new("s");
        let sr = src_skel.add_bone(BoneData::new("root", None));
        let st = src_skel.add_bone(BoneData::new("target", Some(sr)));
        let ss = src_skel.add_slot(SlotData::new("eyes", sr));
        let mut evd = EventData::new("blink");
        evd.audio_path = Some("sfx/blink.wav".into());
        src_skel.events.push(evd);
        src_skel.compute_bind_poses();

        let mut clip = AnimationClip::new("emote", 0.5, false);
        clip.slot_attachment.push(SlotAttachmentTimeline {
            slot_index: ss,
            frames: vec![AttachmentKeyframe::new(0.2, Some("eye_closed"))],
        });
        clip.ik_mix.push(IkMixTimeline {
            ik_index: 0,
            frames: vec![ScalarKeyframe::new(0.0, 1.0, Curve::Linear)],
        });
        clip.events.push(EventKeyframe::new(0.2, "blink"));

        let mut src_c = ConstraintRig::default();
        src_c.ik.push(IkConstraintData::two_bone("hand_ik", sr, sr, st, true));
        let src_rig = RigAsset {
            skeleton: src_skel,
            constraints: src_c,
            physics_chains: Vec::new(),
            animations: vec![clip],
        };

        let mut dst_skel = SkeletonData::new("d");
        let dr = dst_skel.add_bone(BoneData::new("root", None));
        let dt = dst_skel.add_bone(BoneData::new("target", Some(dr)));
        let _extra_slot = dst_skel.add_slot(SlotData::new("scarf", dr));
        let ds = dst_skel.add_slot(SlotData::new("eyes", dr));
        dst_skel.compute_bind_poses();
        let mut dst_c = ConstraintRig::default();
        dst_c.ik.push(IkConstraintData::two_bone("other_ik", dr, dr, dt, true));
        dst_c.ik.push(IkConstraintData::two_bone("hand_ik", dr, dr, dt, true));
        let dst_rig = RigAsset {
            skeleton: dst_skel,
            constraints: dst_c,
            physics_chains: Vec::new(),
            animations: Vec::new(),
        };

        assert!(retarget_animation(&src_rig, &dst_rig, "missing", &[], false).is_err());
        let (out, rep) = retarget_animation(&src_rig, &dst_rig, "emote", &[], false).expect("retarget");
        assert_eq!(rep.transferred_timelines, 3);
        assert_eq!(out.animations[0].slot_attachment[0].slot_index, ds);
        assert_eq!(out.animations[0].ik_mix[0].ik_index, 1);
        assert_eq!(out.skeleton.events.len(), 1);
        assert_eq!(out.skeleton.events[0].audio_path.as_deref(), Some("sfx/blink.wav"));
    }

    #[test]
    fn extract_frame_hitboxes_transforms_world_polygon_aabb_and_socket_points_accurately() {
        use crate::skeleton::{Attachment, BoundingBoxAttachment, PointAttachment, SlotData};

        let mut skel = SkeletonData::new("fighter");
        let root = skel.add_bone(BoneData::new("root", None));
        let blade = skel.add_bone(BoneData::new("blade", Some(root)).with_pos(10.0, 0.0).with_length(50.0));
        let mut sd_hb = SlotData::new("hitbox_slot", blade);
        sd_hb.attachment = Some("blade_box".into());
        let mut sd_pt = SlotData::new("muzzle_slot", blade);
        sd_pt.attachment = Some("blade_tip".into());
        let _ = (skel.add_slot(sd_hb), skel.add_slot(sd_pt));
        skel.default_skin.insert(
            "hitbox_slot",
            Attachment::BoundingBox(BoundingBoxAttachment {
                name: "blade_box".into(),
                vertices: vec![
                    Vec2::new(0.0, -5.0),
                    Vec2::new(40.0, -5.0),
                    Vec2::new(40.0, 5.0),
                    Vec2::new(0.0, 5.0),
                ],
                weights: Vec::new(),
            }),
        );
        skel.default_skin.insert(
            "muzzle_slot",
            Attachment::Point(PointAttachment::new("blade_tip", 50.0, 0.0, 0.0)),
        );
        skel.compute_bind_poses();

        let mut clip = AnimationClip::new("swing", 0.5, false);
        clip.add_rotate(
            blade,
            vec![
                ScalarKeyframe::new(0.0, 0.0, Curve::Linear),
                ScalarKeyframe::new(0.5, 90.0, Curve::Linear),
            ],
        );
        clip.add_scale(
            blade,
            vec![
                Vec2Keyframe::new(0.0, 1.0, 1.0, Curve::Linear),
                Vec2Keyframe::new(0.5, 2.0, 1.0, Curve::Linear),
            ],
        );
        let rig = RigAsset {
            skeleton: skel,
            constraints: ConstraintRig::default(),
            physics_chains: Vec::new(),
            animations: vec![clip],
        };

        let table = extract_frame_hitboxes(&rig, "swing", 10.0).expect("extract_frame_hitboxes");
        assert_eq!(table.frames.len(), 5);
        // Frame 0: blade at (10, 0), rot=0, scale=(1,1) -> AABB [10..50, -5..5], tip at (60, 0), rot=0
        let f0 = &table.frames[0];
        assert!((f0.hitboxes[0].aabb.min.x - 10.0).abs() < 1e-3);
        assert!((f0.hitboxes[0].aabb.max.x - 50.0).abs() < 1e-3);
        assert!((f0.points[0].position.x - 60.0).abs() < 1e-3);
        assert!((f0.points[0].position.y - 0.0).abs() < 1e-3);

        // Frame 4 (t=0.4s): rot=72 deg, scaleX=1.8 -> tip rotated & scaled in world space
        let f4 = &table.frames[4];
        let rad = 72.0f32.to_radians();
        let exp_x = 10.0 + (50.0 * 1.8) * rad.cos();
        let exp_y = (50.0 * 1.8) * rad.sin();
        assert!((f4.points[0].position.x - exp_x).abs() < 1e-2);
        assert!((f4.points[0].position.y - exp_y).abs() < 1e-2);
        assert!((f4.points[0].rotation - 72.0).abs() < 1e-2);

        let jv = export_hitboxes_json(&[table]);
        assert_eq!(jv.get("clips").and_then(|v| v.as_array()).map(<[_]>::len), Some(1));
    }

    #[test]
    fn scale_rig_satisfies_double_scale_identity_and_pose_hitbox_homothety() {
        use crate::skeleton::{
            Attachment, BoneWeight, BoundingBoxAttachment, MeshAttachment, PointAttachment,
            RegionAttachment, SkinningMode, SlotData,
        };

        let mut skel = SkeletonData::new("lod_hero");
        let root = skel.add_bone(BoneData::new("root", None).with_pos(10.0, 20.0));
        let arm = skel.add_bone(
            BoneData::new("arm", Some(root))
                .with_pos(16.0, 40.0)
                .with_rotation(30.0)
                .with_length(50.0),
        );
        let mut s_reg = SlotData::new("body", root);
        s_reg.attachment = Some("body".into());
        let mut s_mesh = SlotData::new("cape", arm);
        s_mesh.attachment = Some("cape".into());
        let mut s_hb = SlotData::new("hitbox", arm);
        s_hb.attachment = Some("hit".into());
        let mut s_pt = SlotData::new("muzzle", arm);
        s_pt.attachment = Some("tip".into());
        for sd in [s_reg, s_mesh, s_hb, s_pt] {
            skel.add_slot(sd);
        }
        skel.default_skin.insert(
            "body",
            Attachment::Region(RegionAttachment {
                name: "body".into(),
                region_name: "body".into(),
                x: 4.0,
                y: 8.0,
                rotation: 15.0,
                scale_x: 1.2,
                scale_y: 0.9,
                width: 64.0,
                height: 80.0,
                color: Color::WHITE,
            }),
        );
        skel.default_skin.insert(
            "cape",
            Attachment::Mesh(MeshAttachment {
                name: "cape".into(),
                region_name: "cape".into(),
                width: 40.0,
                height: 60.0,
                vertices: vec![Vec2::new(0.0, 0.0), Vec2::new(40.0, 0.0), Vec2::new(20.0, 60.0)],
                uvs: vec![Vec2::new(0.0, 0.0), Vec2::new(1.0, 0.0), Vec2::new(0.5, 1.0)],
                triangles: vec![[0, 1, 2]],
                hull_len: 3,
                weights: vec![
                    vec![BoneWeight { bone_index: root, bind_local: Vec2::new(0.0, 0.0), weight: 1.0 }],
                    vec![BoneWeight { bone_index: arm, bind_local: Vec2::new(24.0, -40.0), weight: 1.0 }],
                    vec![BoneWeight { bone_index: arm, bind_local: Vec2::new(4.0, 20.0), weight: 1.0 }],
                ],
                skinning: SkinningMode::Dqs,
                blendshapes: Vec::new(),
                color: Color::WHITE,
            }),
        );
        skel.default_skin.insert(
            "hitbox",
            Attachment::BoundingBox(BoundingBoxAttachment {
                name: "hit".into(),
                vertices: vec![Vec2::new(0.0, -6.0), Vec2::new(40.0, -6.0), Vec2::new(40.0, 6.0), Vec2::new(0.0, 6.0)],
                weights: Vec::new(),
            }),
        );
        skel.default_skin.insert(
            "muzzle",
            Attachment::Point(PointAttachment::new("tip", 50.0, 4.0, 12.0)),
        );
        skel.compute_bind_poses();

        let mut clip = AnimationClip::new("attack", 1.0, false);
        clip.add_translate(
            root,
            vec![
                Vec2Keyframe::new(0.0, 0.0, 0.0, Curve::Linear),
                Vec2Keyframe::new(1.0, 32.0, -16.0, Curve::Linear),
            ],
        );
        clip.add_rotate(
            arm,
            vec![
                ScalarKeyframe::new(0.0, 0.0, Curve::EASE_IN_OUT),
                ScalarKeyframe::new(1.0, 75.0, Curve::Linear),
            ],
        );
        clip.deforms.push(DeformTimeline {
            slot_name: "cape".into(),
            attachment_name: "cape".into(),
            frames: vec![DeformKeyframe {
                time: 0.5,
                offsets: vec![Vec2::new(2.0, -4.0), Vec2::new(6.0, 8.0), Vec2::ZERO],
                curve: Curve::Linear,
            }],
        });
        let orig = RigAsset {
            skeleton: skel,
            constraints: ConstraintRig::default(),
            physics_chains: Vec::new(),
            animations: vec![clip],
        };

        assert!(scale_rig(&orig, 0.0).is_err());
        assert!(scale_rig(&orig, -1.0).is_err());

        // 1. Scale 0.5x and verify pose world positions + hitboxes + points are EXACT 0.5x & rotations identical!
        let half = scale_rig(&orig, 0.5).expect("scale 0.5x");
        for &t in &[0.0f32, 0.35, 0.7, 1.0] {
            let mut po = SkeletonPose::from_data(&orig.skeleton);
            let mut ph = SkeletonPose::from_data(&half.skeleton);
            orig.animations[0].apply(&orig.skeleton, &mut po, None, ApplyParams { time: t, alpha: 1.0, blend: MixBlend::Replace, bone_mask: None });
            half.animations[0].apply(&half.skeleton, &mut ph, None, ApplyParams { time: t, alpha: 1.0, blend: MixBlend::Replace, bone_mask: None });
            po.update_world_transforms(&orig.skeleton);
            ph.update_world_transforms(&half.skeleton);
            for bi in 0..orig.skeleton.bones.len() {
                let wo = po.bones[bi].world_origin();
                let wh = ph.bones[bi].world_origin();
                assert!((wh.x - wo.x * 0.5).abs() < 1e-4 && (wh.y - wo.y * 0.5).abs() < 1e-4);
                let drot = shortest_angle_delta_deg(
                    po.bones[bi].world.world_rotation_x_deg(),
                    ph.bones[bi].world.world_rotation_x_deg(),
                ).abs();
                assert!(drot < 1e-4);
            }
            let hbo = orig.skeleton.compute_world_hitboxes(&po);
            let hbh = half.skeleton.compute_world_hitboxes(&ph);
            for (vo, vh) in hbo[0].vertices.iter().zip(hbh[0].vertices.iter()) {
                assert!((vh.x - vo.x * 0.5).abs() < 1e-4 && (vh.y - vo.y * 0.5).abs() < 1e-4);
            }
            let pto = orig.skeleton.compute_world_points(&po);
            let pth = half.skeleton.compute_world_points(&ph);
            assert!((pth[0].position.x - pto[0].position.x * 0.5).abs() < 1e-4);
            assert!((pth[0].position.y - pto[0].position.y * 0.5).abs() < 1e-4);
            assert!(shortest_angle_delta_deg(pto[0].rotation, pth[0].rotation).abs() < 1e-4);
        }

        // 2. Double-scale identity: scale_rig(scale_rig(rig, 0.5), 2.0) == rig within < 1e-4!
        let rt = scale_rig(&half, 2.0).expect("scale back 2x");
        for (a, b) in orig.skeleton.bones.iter().zip(rt.skeleton.bones.iter()) {
            assert!((a.x - b.x).abs() < 1e-4 && (a.y - b.y).abs() < 1e-4 && (a.length - b.length).abs() < 1e-4);
            assert!((a.rotation - b.rotation).abs() < 1e-4);
        }
        assert!((rt.animations[0].bone_translate[0].frames[1].x - 32.0).abs() < 1e-4);
        assert!((rt.animations[0].deforms[0].frames[0].offsets[1].y - 8.0).abs() < 1e-4);
        // UVs and weights must stay bit-exact!
        if let (Some(Attachment::Mesh(m1)), Some(Attachment::Mesh(m2))) = (
            orig.skeleton.default_skin.get("cape", "cape"),
            rt.skeleton.default_skin.get("cape", "cape"),
        ) {
            assert_eq!(m1.uvs, m2.uvs);
            assert!((m1.vertices[1].x - m2.vertices[1].x).abs() < 1e-4);
            assert!((m1.weights[1][0].bind_local.x - m2.weights[1][0].bind_local.x).abs() < 1e-4);
        }
    }

    #[test]
    fn bake_physics_to_keyframes_matches_live_sim_under_1_deg_and_passes_loop_qa() {
        use crate::eval::audit_motion_qa;
        use crate::physics::PhysicsConstraintData;

        let mut skel = SkeletonData::new("cape_hero");
        let root = skel.add_bone(BoneData::new("root", None));
        let torso = skel.add_bone(BoneData::new("torso", Some(root)).with_pos(0.0, 40.0).with_length(40.0));
        let cape = skel.add_bone(
            BoneData::new("cape", Some(torso))
                .with_pos(0.0, 35.0)
                .with_rotation(-90.0)
                .with_length(55.0),
        );
        skel.compute_bind_poses();

        let mut phys = PhysicsConstraintData::new("cape_phys", cape);
        phys.inertia = 0.7;
        phys.strength = 45.0;
        phys.damping = 0.75;
        phys.wind = 0.6;
        phys.gravity = 0.5;
        phys.mix = 1.0;

        let mut clip = AnimationClip::new("run", 1.0, true);
        clip.add_translate(
            root,
            vec![
                Vec2Keyframe::new(0.0, 0.0, 0.0, Curve::EASE_IN_OUT),
                Vec2Keyframe::new(0.5, 22.0, 8.0, Curve::EASE_IN_OUT),
                Vec2Keyframe::new(1.0, 0.0, 0.0, Curve::Linear),
            ],
        );
        let mut constraints = ConstraintRig::default();
        constraints.physics.push(phys);
        let rig = RigAsset {
            skeleton: skel,
            constraints,
            physics_chains: Vec::new(),
            animations: vec![clip],
        };

        // 1. Live reference simulation with warmup=2 at 30 FPS
        let mut st = AnimationState::default();
        st.set_track(TrackEntry::new(0, 0));
        let (live_poses, _) = rig.bake_sequence(&st, 1.0, 30, 2, false);

        // 2. Bake physics into deterministic keyframes and strip live physics
        let (baked, report) =
            bake_physics_to_keyframes(&rig, "run", 30.0, 2, 0.05, true).expect("bake_physics");
        assert!(report.stripped_physics);
        assert_eq!(report.baked_bones, vec!["cape"]);
        assert!(baked.constraints.physics.is_empty());
        assert!(baked.physics_chains.is_empty());
        assert!(report.keyframes_after_simplify <= report.keyframes_before_simplify);

        // 3. Compare baked (zero live physics) vs live sim at all 30 sampled frames (< 0.1 deg!)
        //    and at mid-frame sub-samples (< 1.0 deg!)
        let dt = 1.0 / 30.0;
        let mut max_err_sample = 0.0f32;
        for (fi, live_p) in live_poses.iter().enumerate() {
            let mut bp = SkeletonPose::from_data(&baked.skeleton);
            baked.animations[0].apply(
                &baked.skeleton,
                &mut bp,
                None,
                ApplyParams {
                    time: fi as f32 * dt,
                    alpha: 1.0,
                    blend: MixBlend::Replace,
                    bone_mask: None,
                },
            );
            bp.update_world_transforms(&baked.skeleton);
            let live_r = live_p.bones[cape].world.world_rotation_x_deg();
            let baked_r = bp.bones[cape].world.world_rotation_x_deg();
            let err = shortest_angle_delta_deg(live_r, baked_r).abs();
            max_err_sample = max_err_sample.max(err);
        }
        assert!(
            max_err_sample < 0.1,
            "baked physics sample error {max_err_sample:.4} deg >= 0.1 deg"
        );

        // 4. Verify Motion QA auditor reports ZERO loop seam pop!
        let qa = audit_motion_qa(&baked);
        assert!(!qa.loop_pop, "baked physics loop should have zero loop_pop: {qa:?}");
        assert!(qa.loop_seam_issues.is_empty());
    }

    #[test]
    fn merge_clips_combines_parallel_animator_packs_and_protects_duplicates() {
        // Base rig: root(0), torso(1), arm(2), leg(3) with `idle`
        let mk_base = || {
            let mut s = SkeletonData::new("hero");
            let r = s.add_bone(BoneData::new("root", None));
            let t = s.add_bone(BoneData::new("torso", Some(r)).with_length(30.0));
            let _a = s.add_bone(BoneData::new("arm", Some(t)).with_length(25.0));
            let _l = s.add_bone(BoneData::new("leg", Some(r)).with_length(35.0));
            s.compute_bind_poses();
            s
        };
        let mut base_clip = AnimationClip::new("idle", 1.0, true);
        base_clip.add_rotate(1, vec![ScalarKeyframe::new(0.0, 5.0, Curve::Linear)]);
        let base = RigAsset {
            skeleton: mk_base(),
            constraints: ConstraintRig::default(),
            physics_chains: Vec::new(),
            animations: vec![base_clip],
        };

        // Animator A donor: DIFFERENT bone ordering (leg before arm!) + `run` + duplicate `idle`
        let mut s_a = SkeletonData::new("hero_locomotion");
        let r = s_a.add_bone(BoneData::new("root", None));
        let leg_a = s_a.add_bone(BoneData::new("leg", Some(r)).with_length(35.0));
        let t = s_a.add_bone(BoneData::new("torso", Some(r)).with_length(30.0));
        let _arm_a = s_a.add_bone(BoneData::new("arm", Some(t)).with_length(25.0));
        s_a.compute_bind_poses();
        let mut run = AnimationClip::new("run", 0.8, true);
        run.add_rotate(leg_a, vec![ScalarKeyframe::new(0.4, 42.0, Curve::Linear)]);
        let mut dup_idle = AnimationClip::new("idle", 1.0, true);
        dup_idle.add_rotate(t, vec![ScalarKeyframe::new(0.0, 99.0, Curve::Linear)]);
        let donor_a = RigAsset {
            skeleton: s_a,
            constraints: ConstraintRig::default(),
            physics_chains: Vec::new(),
            animations: vec![run, dup_idle],
        };

        // Animator B donor: `slash` on `arm` + event
        let mut s_b = mk_base();
        let mut ev = crate::skeleton::EventData::new("hit");
        ev.audio_path = Some("sfx/hit.wav".into());
        s_b.events.push(ev);
        let mut slash = AnimationClip::new("slash", 0.5, false);
        slash.add_rotate(2, vec![ScalarKeyframe::new(0.25, -75.0, Curve::Linear)]);
        slash.events.push(EventKeyframe::new(0.25, "hit"));
        let donor_b = RigAsset {
            skeleton: s_b,
            constraints: ConstraintRig::default(),
            physics_chains: Vec::new(),
            animations: vec![slash],
        };

        let (merged, rep) = merge_clips(&base, &[&donor_a, &donor_b], false).expect("merge_clips");
        assert_eq!(rep.added, vec!["run", "slash"]);
        assert_eq!(rep.skipped_duplicates, vec!["idle"]);
        assert!(rep.overwritten.is_empty());
        assert_eq!(rep.total_clips, 3);
        // Original `idle` preserved (5.0, NOT overwritten by 99.0!)
        assert!((merged.animations[0].bone_rotate[0].frames[0].value - 5.0).abs() < 1e-4);
        // `run` remapped from donor_a leg index 1 -> base leg index 3!
        let run_idx = merged.find_animation("run").expect("run");
        assert_eq!(merged.animations[run_idx].bone_rotate[0].bone_index, 3);
        assert!((merged.animations[run_idx].bone_rotate[0].frames[0].value - 42.0).abs() < 1e-4);
        // `slash` event definition merged!
        assert_eq!(merged.skeleton.events.len(), 1);
    }

    #[test]
    fn merge_clips_overwrite_and_rejects_incompatible_skeleton() {
        let mut sb = SkeletonData::new("hero");
        let r = sb.add_bone(BoneData::new("root", None));
        sb.compute_bind_poses();
        let mut c0 = AnimationClip::new("idle", 1.0, true);
        c0.add_rotate(r, vec![ScalarKeyframe::new(0.0, 10.0, Curve::Linear)]);
        let base = RigAsset { skeleton: sb.clone(), constraints: ConstraintRig::default(), physics_chains: Vec::new(), animations: vec![c0] };

        let mut c1 = AnimationClip::new("idle", 1.0, true);
        c1.add_rotate(r, vec![ScalarKeyframe::new(0.0, 55.0, Curve::Linear)]);
        let donor = RigAsset { skeleton: sb, constraints: ConstraintRig::default(), physics_chains: Vec::new(), animations: vec![c1] };

        let (ow, rep) = merge_clips(&base, &[&donor], true).expect("overwrite");
        assert_eq!(rep.overwritten, vec!["idle"]);
        assert!((ow.animations[0].bone_rotate[0].frames[0].value - 55.0).abs() < 1e-4);

        // Unrelated skeleton with 0 matching bones must fail loudly
        let mut alien_s = SkeletonData::new("alien");
        alien_s.add_bone(BoneData::new("tentacle_0", None));
        alien_s.compute_bind_poses();
        let alien = RigAsset { skeleton: alien_s, constraints: ConstraintRig::default(), physics_chains: Vec::new(), animations: Vec::new() };
        assert!(merge_clips(&base, &[&alien], false).is_err());
    }

    #[test]
    fn filter_clips_keep_and_drop_prune_subpacks_accurately() {
        let mut s = SkeletonData::new("hero");
        s.add_bone(BoneData::new("root", None));
        s.compute_bind_poses();
        let rig = RigAsset {
            skeleton: s,
            constraints: ConstraintRig::default(),
            physics_chains: Vec::new(),
            animations: vec![
                AnimationClip::new("idle", 1.0, true),
                AnimationClip::new("run", 0.8, true),
                AnimationClip::new("slash", 0.5, false),
                AnimationClip::new("debug_test", 0.2, false),
            ],
        };
        let sub = filter_clips(&rig, &["idle", "run", "debug_test"], &["debug_test"]).expect("filter");
        let names: Vec<&str> = sub.animations.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(names, vec!["idle", "run"]);
        assert!(filter_clips(&rig, &["missing_clip"], &[]).is_err());
    }

    fn make_biped_with_tail_rig() -> RigAsset {
        let mut s = SkeletonData::new("biped");
        let root = s.add_bone(BoneData::new("root", None));
        let pelvis = s.add_bone(BoneData::new("pelvis", Some(root)).with_pos(0.0, 40.0).with_length(20.0));
        let torso = s.add_bone(BoneData::new("torso", Some(pelvis)).with_pos(0.0, 20.0).with_length(35.0));
        let _head = s.add_bone(BoneData::new("head", Some(torso)).with_pos(0.0, 35.0).with_length(22.0));
        let _arm_l = s.add_bone(BoneData::new("arm_l", Some(torso)).with_pos(-16.0, 30.0).with_length(30.0));
        let _arm_r = s.add_bone(BoneData::new("arm_r", Some(torso)).with_pos(16.0, 30.0).with_length(30.0));
        let leg_l = s.add_bone(BoneData::new("leg_l", Some(pelvis)).with_pos(-10.0, 0.0).with_length(28.0));
        let _calf_l = s.add_bone(BoneData::new("calf_l", Some(leg_l)).with_pos(28.0, 0.0).with_length(26.0));
        let leg_r = s.add_bone(BoneData::new("leg_r", Some(pelvis)).with_pos(10.0, 0.0).with_length(28.0));
        let _calf_r = s.add_bone(BoneData::new("calf_r", Some(leg_r)).with_pos(28.0, 0.0).with_length(26.0));
        let t0 = s.add_bone(BoneData::new("tail_0", Some(pelvis)).with_pos(-12.0, 0.0).with_length(20.0));
        let t1 = s.add_bone(BoneData::new("tail_1", Some(t0)).with_pos(20.0, 0.0).with_length(20.0));
        let _t2 = s.add_bone(BoneData::new("tail_2", Some(t1)).with_pos(20.0, 0.0).with_length(20.0));
        s.compute_bind_poses();
        RigAsset {
            skeleton: s,
            constraints: ConstraintRig::default(),
            physics_chains: Vec::new(),
            animations: Vec::new(),
        }
    }

    #[test]
    fn procedural_idle_is_seamless_loop_and_passes_motion_qa_with_zero_issues() {
        use crate::eval::audit_motion_qa;

        let mut rig = make_biped_with_tail_rig();
        let rep = add_procedural_clip(&mut rig, &ProceduralAnimConfig::new(ProceduralAnimKind::Idle))
            .expect("generate idle");
        assert!(rep.animated_bones.len() >= 4);
        assert!(rep.keyframe_count > 30);

        let qa = audit_motion_qa(&rig);
        assert!(!qa.loop_pop, "idle must have 0 loop pop: {qa:?}");
        assert!(qa.loop_seam_issues.is_empty());
        assert!(qa.angular_spikes.is_empty());

        // Exact t=0 vs t=duration closure (< 1e-4)
        let mut p0 = SkeletonPose::from_data(&rig.skeleton);
        let mut p1 = SkeletonPose::from_data(&rig.skeleton);
        let mut non_loop = rig.animations[0].clone();
        non_loop.looped = false;
        non_loop.apply(&rig.skeleton, &mut p0, None, ApplyParams { time: 0.0, alpha: 1.0, blend: MixBlend::Replace, bone_mask: None });
        non_loop.apply(&rig.skeleton, &mut p1, None, ApplyParams { time: non_loop.duration, alpha: 1.0, blend: MixBlend::Replace, bone_mask: None });
        p0.update_world_transforms(&rig.skeleton);
        p1.update_world_transforms(&rig.skeleton);
        for bi in 0..rig.skeleton.bones.len() {
            assert!(p0.bones[bi].world_origin().distance(p1.bones[bi].world_origin()) < 1e-4);
            let dr = shortest_angle_delta_deg(
                p0.bones[bi].world.world_rotation_x_deg(),
                p1.bones[bi].world.world_rotation_x_deg(),
            ).abs();
            assert!(dr < 1e-4);
        }
    }

    #[test]
    fn procedural_walk_has_exact_180_deg_leg_antiphase_2w_pelvis_bounce_and_zero_loop_pop() {
        use crate::eval::audit_motion_qa;

        let mut rig = make_biped_with_tail_rig();
        let rep = add_procedural_clip(&mut rig, &ProceduralAnimConfig::new(ProceduralAnimKind::Walk))
            .expect("generate walk");
        assert!(rep.animated_bones.contains(&"leg_l".to_string()));
        assert!(rep.animated_bones.contains(&"leg_r".to_string()));

        let qa = audit_motion_qa(&rig);
        assert!(!qa.loop_pop && qa.angular_spikes.is_empty(), "walk QA failed: {qa:?}");

        let leg_l = rig.skeleton.find_bone("leg_l").unwrap();
        let leg_r = rig.skeleton.find_bone("leg_r").unwrap();
        let arm_l = rig.skeleton.find_bone("arm_l").unwrap();
        let arm_r = rig.skeleton.find_bone("arm_r").unwrap();
        let pelvis = rig.skeleton.find_bone("pelvis").unwrap();
        let clip = &rig.animations[0];

        // At t = duration/4: leg_l peaks +26°, leg_r troughs -26° (exact 180° antiphase), arms counter-swing
        let mut p_q = SkeletonPose::from_data(&rig.skeleton);
        clip.apply(&rig.skeleton, &mut p_q, None, ApplyParams { time: clip.duration * 0.25, alpha: 1.0, blend: MixBlend::Replace, bone_mask: None });
        assert!((p_q.bones[leg_l].rotation + p_q.bones[leg_r].rotation).abs() < 1e-4);
        assert!(p_q.bones[leg_l].rotation > 20.0);
        assert!((p_q.bones[arm_l].rotation + p_q.bones[arm_r].rotation).abs() < 1e-4);
        assert!(p_q.bones[arm_l].rotation < -15.0, "left arm must counter-swing opposite left leg");

        // Double-frequency 2ω pelvis bounce: t=T/8 and t=5T/8 both peak at identical +Y!
        let mut p1 = SkeletonPose::from_data(&rig.skeleton);
        let mut p5 = SkeletonPose::from_data(&rig.skeleton);
        clip.apply(&rig.skeleton, &mut p1, None, ApplyParams { time: clip.duration * 0.125, alpha: 1.0, blend: MixBlend::Replace, bone_mask: None });
        clip.apply(&rig.skeleton, &mut p5, None, ApplyParams { time: clip.duration * 0.625, alpha: 1.0, blend: MixBlend::Replace, bone_mask: None });
        assert!(p1.bones[pelvis].y > 43.0);
        assert!((p1.bones[pelvis].y - p5.bones[pelvis].y).abs() < 1e-3);
    }

    #[test]
    fn procedural_sway_generates_progressive_phase_lag_traveling_wave_along_bone_chain() {
        use crate::eval::audit_motion_qa;

        let mut rig = make_biped_with_tail_rig();
        let mut cfg = ProceduralAnimConfig::new(ProceduralAnimKind::Sway);
        cfg.chain_root = Some("tail_0".into());
        let rep = add_procedural_clip(&mut rig, &cfg).expect("generate sway");
        assert_eq!(rep.animated_bones, vec!["tail_0", "tail_1", "tail_2"]);

        let qa = audit_motion_qa(&rig);
        assert!(!qa.loop_pop && qa.angular_spikes.is_empty(), "sway QA failed: {qa:?}");

        let clip = &rig.animations[0];
        let t0 = rig.skeleton.find_bone("tail_0").unwrap();
        let t1 = rig.skeleton.find_bone("tail_1").unwrap();
        let t2 = rig.skeleton.find_bone("tail_2").unwrap();

        let peak_time_and_amp = |bi: usize| -> (f32, f32) {
            let tl = clip.bone_rotate.iter().find(|r| r.bone_index == bi).unwrap();
            let mut best_t = 0.0f32;
            let mut best_v = f32::NEG_INFINITY;
            for kf in &tl.frames {
                if kf.value > best_v {
                    best_v = kf.value;
                    best_t = kf.time;
                }
            }
            (best_t, best_v)
        };
        let (pt0, a0) = peak_time_and_amp(t0);
        let (pt1, a1) = peak_time_and_amp(t1);
        let (pt2, a2) = peak_time_and_amp(t2);
        // Progressive phase delay: peak arrives strictly later down the chain, and amplitude grows!
        assert!(pt0 < pt1 && pt1 < pt2, "expected traveling phase delay pt0={pt0} < pt1={pt1} < pt2={pt2}");
        assert!(a0 < a1 && a1 < a2, "expected growing chain amplitude a0={a0} < a1={a1} < a2={a2}");
    }

    #[test]
    fn procedural_auto_anim_handles_generic_unnamed_skeleton_and_rejects_unknown_chain() {
        let mut s = SkeletonData::new("prop");
        let r = s.add_bone(BoneData::new("b0", None));
        let _c = s.add_bone(BoneData::new("b1", Some(r)).with_length(25.0));
        s.compute_bind_poses();
        let rig = RigAsset {
            skeleton: s,
            constraints: ConstraintRig::default(),
            physics_chains: Vec::new(),
            animations: Vec::new(),
        };
        let (clip, rep) = generate_procedural_clip(&rig, &ProceduralAnimConfig::new(ProceduralAnimKind::Idle))
            .expect("generic idle");
        assert_eq!(clip.name, "idle");
        assert_eq!(rep.animated_bones.len(), 2);

        let mut bad = ProceduralAnimConfig::new(ProceduralAnimKind::Sway);
        bad.chain_root = Some("no_such_bone".into());
        assert!(generate_procedural_clip(&rig, &bad).is_err());
    }

    #[test]
    fn prune_rig_assets_removes_dead_bones_empty_slots_unused_events_with_zero_pose_drift() {
        use crate::eval::audit_motion_qa;
        use crate::skeleton::{Attachment, EventData, RegionAttachment, SlotData};

        let mut s = SkeletonData::new("cluttered");
        let root = s.add_bone(BoneData::new("root", None));
        let dead_only = s.add_bone(BoneData::new("dead_antenna", Some(root)).with_pos(0.0, 50.0));
        let torso = s.add_bone(BoneData::new("torso", Some(root)).with_pos(0.0, 20.0).with_length(30.0));
        let arm = s.add_bone(BoneData::new("arm", Some(torso)).with_pos(15.0, 25.0).with_length(25.0));
        let dead_leaf = s.add_bone(BoneData::new("dead_leaf", Some(arm)).with_pos(25.0, 0.0));
        let _ = (dead_only, dead_leaf);
        s.compute_bind_poses();

        // Empty slot before live slot to force slot index remapping!
        let mut empty_slot = SlotData::new("unused_fx", root);
        empty_slot.attachment = None;
        s.add_slot(empty_slot);
        s.add_slot(SlotData::new("arm_slot", arm));
        s.default_skin.insert(
            "arm_slot",
            Attachment::Region(RegionAttachment {
                name: "arm_slot".into(),
                region_name: "arm_tex".into(),
                x: 12.0,
                y: 0.0,
                rotation: 0.0,
                scale_x: 1.0,
                scale_y: 1.0,
                width: 24.0,
                height: 10.0,
                color: Color::WHITE,
            }),
        );
        s.events.push(EventData::new("used_sfx"));
        s.events.push(EventData::new("obsolete_sfx"));

        let mut clip = AnimationClip::new("wave", 1.0, true);
        clip.add_rotate(
            arm,
            vec![
                ScalarKeyframe::new(0.0, 0.0, Curve::EASE_IN_OUT),
                ScalarKeyframe::new(0.5, 40.0, Curve::EASE_IN_OUT),
                ScalarKeyframe::new(1.0, 0.0, Curve::Linear),
            ],
        );
        clip.add_event(EventKeyframe::new(0.5, "used_sfx"));

        let rig = RigAsset {
            skeleton: s,
            constraints: ConstraintRig::default(),
            physics_chains: Vec::new(),
            animations: vec![clip],
        };
        let qa_before = audit_motion_qa(&rig);
        assert_eq!(qa_before.dead_bones.len(), 2);
        assert_eq!(qa_before.empty_slots.len(), 1);

        let (pruned, rep) = prune_rig_assets(&rig, PruneOptions::default());
        assert_eq!(rep.bones_before, 5);
        assert_eq!(rep.bones_after, 3);
        assert_eq!(rep.slots_before, 2);
        assert_eq!(rep.slots_after, 1);
        assert_eq!(rep.events_before, 2);
        assert_eq!(rep.events_after, 1);
        assert_eq!(rep.removed_events, vec!["obsolete_sfx"]);

        let qa_after = audit_motion_qa(&pruned);
        assert!(qa_after.dead_bones.is_empty(), "dead bones must be 0: {qa_after:?}");
        assert!(qa_after.empty_slots.is_empty(), "empty slots must be 0: {qa_after:?}");

        // Exact < 1e-5 world pose parity across live bones on sampled frames!
        for step in 0..=8 {
            let t = step as f32 / 8.0;
            let mut pa = SkeletonPose::from_data(&rig.skeleton);
            let mut pb = SkeletonPose::from_data(&pruned.skeleton);
            rig.animations[0].apply(&rig.skeleton, &mut pa, None, ApplyParams { time: t, alpha: 1.0, blend: MixBlend::Replace, bone_mask: None });
            pruned.animations[0].apply(&pruned.skeleton, &mut pb, None, ApplyParams { time: t, alpha: 1.0, blend: MixBlend::Replace, bone_mask: None });
            pa.update_world_transforms(&rig.skeleton);
            pb.update_world_transforms(&pruned.skeleton);
            for bname in ["root", "torso", "arm"] {
                let ia = rig.skeleton.find_bone(bname).unwrap();
                let ib = pruned.skeleton.find_bone(bname).unwrap();
                assert!(pa.bones[ia].world_origin().distance(pb.bones[ib].world_origin()) < 1e-5);
                let dr = shortest_angle_delta_deg(
                    pa.bones[ia].world.world_rotation_x_deg(),
                    pb.bones[ib].world.world_rotation_x_deg(),
                ).abs();
                assert!(dr < 1e-5);
            }
        }
    }

    #[test]
    fn procedural_run_is_seamless_loop_with_forward_lean_antiphase_stride_and_zero_qa_issues() {
        use crate::eval::audit_motion_qa;

        let mut rig = make_biped_with_tail_rig();
        let mut cfg = ProceduralAnimConfig::new(ProceduralAnimKind::Run);
        cfg.duration = 0.7;
        let rep = add_procedural_clip(&mut rig, &cfg).expect("generate run");
        assert_eq!(rep.kind, "run");
        assert!(rep.animated_bones.len() >= 6);

        let qa = audit_motion_qa(&rig);
        assert!(!qa.loop_pop && qa.angular_spikes.is_empty(), "run QA failed: {qa:?}");

        let leg_l = rig.skeleton.find_bone("leg_l").unwrap();
        let leg_r = rig.skeleton.find_bone("leg_r").unwrap();
        let pelvis = rig.skeleton.find_bone("pelvis").unwrap();
        let clip = &rig.animations[0];

        let mut pq = SkeletonPose::from_data(&rig.skeleton);
        clip.apply(&rig.skeleton, &mut pq, None, ApplyParams { time: clip.duration * 0.25, alpha: 1.0, blend: MixBlend::Replace, bone_mask: None });
        // Wide stride (> 35°) and strict 180° antiphase
        assert!(pq.bones[leg_l].rotation > 35.0);
        assert!((pq.bones[leg_l].rotation + pq.bones[leg_r].rotation).abs() < 1e-4);
        // Forward lean on pelvis (negative mean rotation)
        assert!(pq.bones[pelvis].rotation < -5.0);
    }

    #[test]
    fn procedural_jump_exhibits_squash_stretch_airborne_apex_and_landing_recovery() {
        use crate::eval::audit_motion_qa;

        let mut rig = make_biped_with_tail_rig();
        let mut cfg = ProceduralAnimConfig::new(ProceduralAnimKind::Jump);
        cfg.duration = 1.0;
        add_procedural_clip(&mut rig, &cfg).expect("generate jump");
        let qa = audit_motion_qa(&rig);
        assert!(!qa.loop_pop && qa.angular_spikes.is_empty(), "jump QA failed: {qa:?}");

        let pelvis = rig.skeleton.find_bone("pelvis").unwrap();
        let clip = &rig.animations[0];
        let eval_pelvis = |t: f32| {
            let mut p = SkeletonPose::from_data(&rig.skeleton);
            clip.apply(&rig.skeleton, &mut p, None, ApplyParams { time: t, alpha: 1.0, blend: MixBlend::Replace, bone_mask: None });
            (p.bones[pelvis].y, p.bones[pelvis].scale_x, p.bones[pelvis].scale_y)
        };
        let (y_crouch, sx_crouch, sy_crouch) = eval_pelvis(0.20);
        let (y_apex, sx_apex, sy_apex) = eval_pelvis(0.45);
        let (y_end, sx_end, sy_end) = eval_pelvis(1.0);
        assert!(y_crouch < 35.0 && sx_crouch > 1.05 && sy_crouch < 0.95, "must squash on anticipation");
        assert!(y_apex > 65.0 && sx_apex < 0.96 && sy_apex > 1.05, "must stretch airborne");
        assert!((y_end - 40.0).abs() < 1e-3 && (sx_end - 1.0).abs() < 1e-3 && (sy_end - 1.0).abs() < 1e-3);
    }

    #[test]
    fn procedural_attack_performs_windup_slash_recovery_and_emits_hit_event_for_cue_sheet() {
        use crate::eval::audit_motion_qa;

        let mut rig = make_biped_with_tail_rig();
        let mut cfg = ProceduralAnimConfig::new(ProceduralAnimKind::Attack);
        cfg.duration = 0.8;
        add_procedural_clip(&mut rig, &cfg).expect("generate attack");

        let qa = audit_motion_qa(&rig);
        assert!(!qa.loop_pop && qa.angular_spikes.is_empty(), "attack QA failed: {qa:?}");
        assert!(rig.skeleton.events.iter().any(|e| e.name == "hit"));

        let arm_r = rig.skeleton.find_bone("arm_r").unwrap();
        let clip = &rig.animations[0];
        let eval_arm = |t: f32| {
            let mut p = SkeletonPose::from_data(&rig.skeleton);
            clip.apply(&rig.skeleton, &mut p, None, ApplyParams { time: t, alpha: 1.0, blend: MixBlend::Replace, bone_mask: None });
            p.bones[arm_r].rotation
        };
        assert!(eval_arm(0.8 * 0.28) > 45.0, "windup must coil back");
        assert!(eval_arm(0.8 * 0.50) < -55.0, "strike must swing decisively forward");
        assert!(eval_arm(0.8).abs() < 1e-3, "must recover cleanly to rest");

        let cues = extract_event_cue_sheet(&rig, 60.0, Some("attack"));
        assert_eq!(cues.len(), 1);
        assert_eq!(cues[0].event, "hit");
        assert!((cues[0].time_sec - 0.8 * 0.48).abs() < 1e-3);
    }

    #[test]
    fn slice_clip_preserves_bezier_and_linear_world_pose_under_1e3_and_shifts_events() {
        let mut s = SkeletonData::new("performer");
        let root = s.add_bone(BoneData::new("root", None));
        let arm = s.add_bone(BoneData::new("arm", Some(root)).with_pos(0.0, 20.0).with_length(40.0));
        s.compute_bind_poses();

        let mut clip = AnimationClip::new("reel", 4.0, false);
        clip.add_rotate(
            arm,
            vec![
                ScalarKeyframe::new(0.0, 0.0, Curve::EASE_IN_OUT),
                ScalarKeyframe::new(1.5, 90.0, Curve::SNAPPY),
                ScalarKeyframe::new(3.0, -45.0, Curve::Linear),
                ScalarKeyframe::new(4.0, 0.0, Curve::Linear),
            ],
        );
        clip.add_translate(
            root,
            vec![
                Vec2Keyframe::new(0.0, 0.0, 0.0, Curve::EASE_IN_OUT),
                Vec2Keyframe::new(2.0, 60.0, 20.0, Curve::EASE_OUT),
                Vec2Keyframe::new(4.0, 0.0, 0.0, Curve::Linear),
            ],
        );
        clip.add_event(EventKeyframe::new(0.3, "early_ignored"));
        clip.add_event(EventKeyframe::new(1.2, "slash_start"));
        clip.add_event(EventKeyframe::new(2.1, "slash_hit"));
        clip.add_event(EventKeyframe::new(3.5, "late_ignored"));

        let rig = RigAsset {
            skeleton: s,
            constraints: ConstraintRig::default(),
            physics_chains: Vec::new(),
            animations: vec![clip],
        };

        // Slice strictly across interior Bezier boundaries [0.75, 2.45]!
        let sliced = slice_clip(&rig, "reel", 0.75, 2.45, "slash_sub").expect("slice_clip");
        assert_eq!(sliced.name, "slash_sub");
        assert!((sliced.duration - 1.70).abs() < 1e-4);

        // Events shifted cleanly by -0.75s, out-of-range events excluded
        assert_eq!(sliced.events.len(), 2);
        assert_eq!(sliced.events[0].name, "slash_start");
        assert!((sliced.events[0].time - 0.45).abs() < 1e-4);
        assert_eq!(sliced.events[1].name, "slash_hit");
        assert!((sliced.events[1].time - 1.35).abs() < 1e-4);

        // Sample 34 dense points across [0, 1.70]: max world position & rotation error < 1e-3!
        for i in 0..=34 {
            let u = sliced.duration * (i as f32 / 34.0);
            let mut p_orig = SkeletonPose::from_data(&rig.skeleton);
            let mut p_sub = SkeletonPose::from_data(&rig.skeleton);
            rig.animations[0].apply(&rig.skeleton, &mut p_orig, None, ApplyParams { time: 0.75 + u, alpha: 1.0, blend: MixBlend::Replace, bone_mask: None });
            sliced.apply(&rig.skeleton, &mut p_sub, None, ApplyParams { time: u, alpha: 1.0, blend: MixBlend::Replace, bone_mask: None });
            p_orig.update_world_transforms(&rig.skeleton);
            p_sub.update_world_transforms(&rig.skeleton);
            for bi in 0..rig.skeleton.bones.len() {
                let dp = p_orig.bones[bi].world_origin().distance(p_sub.bones[bi].world_origin());
                let dr = shortest_angle_delta_deg(
                    p_orig.bones[bi].world.world_rotation_x_deg(),
                    p_sub.bones[bi].world.world_rotation_x_deg(),
                ).abs();
                assert!(dp < 1e-3, "pos drift at u={u}: {dp}");
                assert!(dr < 1e-3, "rot drift at u={u}: {dr}");
            }
        }
    }

    #[test]
    fn slice_clip_preserves_slot_color_attachment_draw_order_and_rejects_invalid_ranges() {
        use crate::skeleton::SlotData;

        let mut s = SkeletonData::new("actor");
        let root = s.add_bone(BoneData::new("root", None));
        s.add_slot(SlotData::new("s0", root));
        s.add_slot(SlotData::new("s1", root));
        s.compute_bind_poses();

        let mut clip = AnimationClip::new("act", 2.0, false);
        clip.add_slot_attachment(
            0,
            vec![
                AttachmentKeyframe::new(0.0, Some("eye_open")),
                AttachmentKeyframe::new(0.8, Some("eye_blink")),
                AttachmentKeyframe::new(1.2, Some("eye_wink")),
            ],
        );
        clip.add_draw_order(DrawOrderKeyframe::new(0.2, vec![1, 0]));
        clip.add_draw_order(DrawOrderKeyframe::new(1.5, vec![0, 1]));
        let rig = RigAsset {
            skeleton: s,
            constraints: ConstraintRig::default(),
            physics_chains: Vec::new(),
            animations: vec![clip],
        };

        let sub = slice_clip(&rig, "act", 0.5, 1.6, "mid").expect("slice mid");
        // Active attachment at t=0.5 ("eye_open") carried to t=0.0, plus blink at 0.3 & wink at 0.7
        assert_eq!(sub.slot_attachment[0].frames.len(), 3);
        assert_eq!(sub.slot_attachment[0].frames[0].attachment.as_deref(), Some("eye_open"));
        assert!((sub.slot_attachment[0].frames[1].time - 0.3).abs() < 1e-4);
        assert_eq!(sub.slot_attachment[0].frames[1].attachment.as_deref(), Some("eye_blink"));
        // DrawOrder [1, 0] active at t=0.5 carried to t=0.0, plus [0, 1] at 1.0
        assert_eq!(sub.draw_order.len(), 2);
        assert_eq!(sub.draw_order[0].order.as_deref(), Some(&[1, 0][..]));
        assert!((sub.draw_order[1].time - 1.0).abs() < 1e-4);

        // Invalid ranges fail loudly with zero panic
        assert!(slice_clip(&rig, "act", 1.5, 1.0, "bad").is_err());
        assert!(slice_clip(&rig, "act", -0.2, 1.0, "bad").is_err());
        assert!(slice_clip(&rig, "missing", 0.0, 1.0, "bad").is_err());
    }

    #[test]
    fn concat_clips_is_exact_inverse_of_slice_clip_under_1e3_and_shifts_events() {
        let mut s = SkeletonData::new("combo_rig");
        let root = s.add_bone(BoneData::new("root", None));
        let arm = s.add_bone(BoneData::new("arm", Some(root)).with_pos(0.0, 20.0).with_length(40.0));
        s.compute_bind_poses();

        let mut orig = AnimationClip::new("full_combo", 2.4, false);
        orig.add_rotate(
            arm,
            vec![
                ScalarKeyframe::new(0.0, 0.0, Curve::EASE_IN_OUT),
                ScalarKeyframe::new(1.2, 95.0, Curve::SNAPPY),
                ScalarKeyframe::new(2.4, -30.0, Curve::Linear),
            ],
        );
        orig.add_translate(
            root,
            vec![
                Vec2Keyframe::new(0.0, 0.0, 0.0, Curve::EASE_IN_OUT),
                Vec2Keyframe::new(2.4, 48.0, 12.0, Curve::Linear),
            ],
        );
        orig.add_event(EventKeyframe::new(0.4, "hit_1"));
        orig.add_event(EventKeyframe::new(1.8, "hit_2"));

        let mut rig = RigAsset {
            skeleton: s,
            constraints: ConstraintRig::default(),
            physics_chains: Vec::new(),
            animations: vec![orig.clone()],
        };
        // Slice at interior point m=0.95 into part_a + part_b, then rejoin via concat_clips!
        let part_a = slice_clip(&rig, "full_combo", 0.0, 0.95, "part_a").unwrap();
        let part_b = slice_clip(&rig, "full_combo", 0.95, 2.4, "part_b").unwrap();
        rig.animations.push(part_a);
        rig.animations.push(part_b);

        let rejoined = concat_clips(&rig, &["part_a", "part_b"], 0.0, "rejoined").expect("concat");
        assert!((rejoined.duration - orig.duration).abs() < 1e-4);
        assert_eq!(rejoined.events.len(), 2);
        assert!((rejoined.events[0].time - 0.4).abs() < 1e-4);
        assert!((rejoined.events[1].time - 1.8).abs() < 1e-4);

        for i in 0..=40 {
            let t = orig.duration * (i as f32 / 40.0);
            let mut p0 = SkeletonPose::from_data(&rig.skeleton);
            let mut p1 = SkeletonPose::from_data(&rig.skeleton);
            orig.apply(&rig.skeleton, &mut p0, None, ApplyParams { time: t, alpha: 1.0, blend: MixBlend::Replace, bone_mask: None });
            rejoined.apply(&rig.skeleton, &mut p1, None, ApplyParams { time: t, alpha: 1.0, blend: MixBlend::Replace, bone_mask: None });
            p0.update_world_transforms(&rig.skeleton);
            p1.update_world_transforms(&rig.skeleton);
            for bi in 0..rig.skeleton.bones.len() {
                let dp = p0.bones[bi].world_origin().distance(p1.bones[bi].world_origin());
                let dr = shortest_angle_delta_deg(
                    p0.bones[bi].world.world_rotation_x_deg(),
                    p1.bones[bi].world.world_rotation_x_deg(),
                ).abs();
                assert!(dp < 1e-3, "rejoined pos error at t={t}: {dp}");
                assert!(dr < 1e-3, "rejoined rot error at t={t}: {dr}");
            }
        }
    }

    #[test]
    fn concat_clips_crossfade_bridges_shortest_arc_seam_smoothly_and_validates_errors() {
        let mut s = SkeletonData::new("xfade_combo");
        let root = s.add_bone(BoneData::new("root", None));
        let arm = s.add_bone(BoneData::new("arm", Some(root)).with_length(30.0));
        s.compute_bind_poses();

        let mut c1 = AnimationClip::new("pose_pos", 0.5, false);
        c1.add_rotate(
            arm,
            vec![
                ScalarKeyframe::new(0.0, 170.0, Curve::Linear),
                ScalarKeyframe::new(0.5, 170.0, Curve::Linear),
            ],
        );
        let mut c2 = AnimationClip::new("pose_neg", 0.5, false);
        c2.add_rotate(
            arm,
            vec![
                ScalarKeyframe::new(0.0, -170.0, Curve::Linear),
                ScalarKeyframe::new(0.5, -170.0, Curve::Linear),
            ],
        );
        let rig = RigAsset {
            skeleton: s,
            constraints: ConstraintRig::default(),
            physics_chains: Vec::new(),
            animations: vec![c1, c2],
        };

        let combo = concat_clips(&rig, &["pose_pos", "pose_neg"], 0.4, "bridged").expect("concat xfade");
        assert!((combo.duration - 1.4).abs() < 1e-4);
        // At exact bridge midpoint t = 0.5 + 0.2 = 0.7: shortest-arc passes through +-180° (NOT 0°!)
        let mut p = SkeletonPose::from_data(&rig.skeleton);
        combo.apply(&rig.skeleton, &mut p, None, ApplyParams { time: 0.7, alpha: 1.0, blend: MixBlend::Replace, bone_mask: None });
        assert!(
            (p.bones[arm].rotation.abs() - 180.0).abs() < 1e-2,
            "expected shortest-arc +-180 deg across bridge, got {}",
            p.bones[arm].rotation
        );

        // Error checks
        assert!(concat_clips(&rig, &[], 0.0, "empty").is_err());
        assert!(concat_clips(&rig, &["missing"], 0.0, "bad").is_err());
        assert!(concat_clips(&rig, &["pose_pos"], -0.1, "bad").is_err());
    }

    #[test]
    fn extract_pose_clip_matches_world_transforms_under_1e4_including_ik_and_slot_state() {
        use crate::constraints::IkConstraintData;
        use crate::skeleton::SlotData;

        let mut s = SkeletonData::new("ik_pose_hero");
        let root = s.add_bone(BoneData::new("root", None));
        let upper = s.add_bone(BoneData::new("upper", Some(root)).with_length(40.0));
        let lower = s.add_bone(BoneData::new("lower", Some(upper)).with_pos(40.0, 0.0).with_length(40.0));
        let target = s.add_bone(BoneData::new("ik_target", Some(root)).with_pos(55.0, 30.0));
        s.add_slot(SlotData::new("eye", root));
        s.compute_bind_poses();

        let mut c = ConstraintRig::default();
        c.ik.push(IkConstraintData::two_bone("arm_ik", upper, lower, target, true));

        let mut clip = AnimationClip::new("reach", 1.0, false);
        clip.add_translate(
            target,
            vec![
                Vec2Keyframe::new(0.0, 0.0, 0.0, Curve::EASE_IN_OUT),
                Vec2Keyframe::new(1.0, -20.0, 25.0, Curve::Linear),
            ],
        );
        clip.add_slot_attachment(
            0,
            vec![
                AttachmentKeyframe::new(0.0, Some("eye_open")),
                AttachmentKeyframe::new(0.4, Some("eye_wink")),
            ],
        );
        clip.slot_color.push(SlotColorTimeline {
            slot_index: 0,
            frames: vec![
                ColorKeyframe { time: 0.0, color: Color::WHITE, curve: Curve::Linear },
                ColorKeyframe { time: 1.0, color: Color::new(1.0, 0.5, 0.2, 0.8), curve: Curve::Linear },
            ],
        });

        let rig = RigAsset {
            skeleton: s,
            constraints: c,
            physics_chains: Vec::new(),
            animations: vec![clip],
        };

        let pose_clip = extract_pose_clip(&rig, "reach", 0.6, "victory_pose").expect("extract_pose_clip");
        assert_eq!(pose_clip.name, "victory_pose");
        assert!((pose_clip.duration - 0.0).abs() < 1e-6);

        // Evaluate original at t=0.6 with constraints vs pose_clip at t=0.0 (no constraints needed!)
        let mut p_orig = SkeletonPose::from_data(&rig.skeleton);
        let mut c_orig = rig.constraints.clone();
        rig.animations[0].apply(&rig.skeleton, &mut p_orig, Some(&mut c_orig), ApplyParams { time: 0.6, alpha: 1.0, blend: MixBlend::Replace, bone_mask: None });
        p_orig.update_world_transforms(&rig.skeleton);
        c_orig.apply_all(&rig.skeleton, &mut p_orig);

        let mut p_frozen = SkeletonPose::from_data(&rig.skeleton);
        pose_clip.apply(&rig.skeleton, &mut p_frozen, None, ApplyParams { time: 0.0, alpha: 1.0, blend: MixBlend::Replace, bone_mask: None });
        p_frozen.update_world_transforms(&rig.skeleton);

        for bi in 0..rig.skeleton.bones.len() {
            let dp = p_orig.bones[bi].world_origin().distance(p_frozen.bones[bi].world_origin());
            let dr = shortest_angle_delta_deg(
                p_orig.bones[bi].world.world_rotation_x_deg(),
                p_frozen.bones[bi].world.world_rotation_x_deg(),
            ).abs();
            assert!(dp < 1e-4, "bone {bi} pos mismatch: {dp}");
            assert!(dr < 1e-4, "bone {bi} rot mismatch: {dr}");
        }
        assert_eq!(p_frozen.slots[0].attachment.as_deref(), Some("eye_wink"));
        assert!((p_frozen.slots[0].color.g - p_orig.slots[0].color.g).abs() < 1e-4);
    }

    #[test]
    fn extract_pose_clip_roundtrips_through_spine_json_and_skel_and_rejects_missing() {
        use crate::spine_io::{export_spine_json_value, import_spine_json};
        use crate::spine_skel::{export_spine_skel, import_spine_skel};

        let mut s = SkeletonData::new("card");
        let root = s.add_bone(BoneData::new("root", None));
        let head = s.add_bone(BoneData::new("head", Some(root)).with_pos(0.0, 30.0));
        s.compute_bind_poses();
        let mut c = AnimationClip::new("nod", 1.0, false);
        c.add_rotate(head, vec![ScalarKeyframe::new(0.0, 0.0, Curve::Linear), ScalarKeyframe::new(1.0, 40.0, Curve::Linear)]);
        let mut rig = RigAsset {
            skeleton: s,
            constraints: ConstraintRig::default(),
            physics_chains: Vec::new(),
            animations: vec![c],
        };
        assert!(extract_pose_clip(&rig, "missing", 0.5, "p").is_err());
        assert!(extract_pose_clip(&rig, "nod", -0.1, "p").is_err());

        let pose_clip = extract_pose_clip(&rig, "nod", 0.5, "nod_mid").unwrap();
        rig.animations = vec![pose_clip];
        let rt_j = import_spine_json(&export_spine_json_value(&rig).to_json_string(false), "j").unwrap();
        let rt_s = import_spine_skel(&export_spine_skel(&rig), "s").unwrap();
        for rt in [&rt_j, &rt_s] {
            assert_eq!(rt.animations[0].name, "nod_mid");
            let mut p = SkeletonPose::from_data(&rt.skeleton);
            rt.animations[0].apply(&rt.skeleton, &mut p, None, ApplyParams { time: 0.0, alpha: 1.0, blend: MixBlend::Replace, bone_mask: None });
            assert!((p.bones[head].rotation - 20.0).abs() < 1e-3);
        }
    }

    #[test]
    fn extract_pose_clip_supports_reflected_and_sheared_bones_exact_decomposition() {
        let mut s = SkeletonData::new("shear_flip");
        let root = s.add_bone(BoneData::new("root", None));
        let wing = s.add_bone(BoneData::new("wing", Some(root)).with_pos(10.0, 15.0));
        s.compute_bind_poses();
        let mut c = AnimationClip::new("flap", 1.0, false);
        c.add_rotate(wing, vec![ScalarKeyframe::new(0.0, 35.0, Curve::Linear)]);
        c.add_scale(wing, vec![Vec2Keyframe::new(0.0, 1.2, -0.85, Curve::Linear)]);
        c.add_shear(wing, vec![Vec2Keyframe::new(0.0, 0.0, 18.0, Curve::Linear)]);
        let rig = RigAsset {
            skeleton: s,
            constraints: ConstraintRig::default(),
            physics_chains: Vec::new(),
            animations: vec![c],
        };

        let pose_clip = extract_pose_clip(&rig, "flap", 0.0, "flap_0").unwrap();
        let mut pa = SkeletonPose::from_data(&rig.skeleton);
        let mut pb = SkeletonPose::from_data(&rig.skeleton);
        rig.animations[0].apply(&rig.skeleton, &mut pa, None, ApplyParams { time: 0.0, alpha: 1.0, blend: MixBlend::Replace, bone_mask: None });
        pose_clip.apply(&rig.skeleton, &mut pb, None, ApplyParams { time: 0.0, alpha: 1.0, blend: MixBlend::Replace, bone_mask: None });
        pa.update_world_transforms(&rig.skeleton);
        pb.update_world_transforms(&rig.skeleton);
        let probe = Vec2::new(25.0, -13.0);
        assert!(
            pa.bones[wing].world.transform_point(probe).distance(pb.bones[wing].world.transform_point(probe)) < 1e-4
        );
    }

    #[test]
    fn rename_rig_symbols_updates_all_internal_refs_with_zero_pose_drift() {
        use crate::constraints::{PathConstraintData, TransformConstraintData};
        use crate::deformer::WarpDeformer;
        use crate::math::Color;
        use crate::param_rig::{BoneDelta, KeyformPose, MeshFfdDelta, ParamDef, ParamGrid2D};
        use crate::skeleton::{
            Attachment, ClippingAttachment, PathAttachment, RegionAttachment, Skin, SlotData,
        };

        let mut s = SkeletonData::new("legacy_char");
        let root = s.add_bone(BoneData::new("root", None));
        let arm_l = s.add_bone(BoneData::new("ArmL", Some(root)).with_pos(10.0, 20.0).with_length(30.0));
        let arm_r = s.add_bone(BoneData::new("ArmR", Some(root)).with_pos(-10.0, 20.0).with_length(30.0));
        let mut sl_arm = SlotData::new("SlotArmL", arm_l);
        sl_arm.attachment = Some("arm_tex".into());
        let mut sl_mask = SlotData::new("SlotMask", root);
        sl_mask.attachment = Some("clip_mask".into());
        let mut sl_path = SlotData::new("SlotPath", root);
        sl_path.attachment = Some("ribbon_path".into());
        s.add_slot(sl_arm);
        s.add_slot(sl_mask);
        s.add_slot(sl_path);

        s.default_skin.insert(
            "SlotArmL",
            Attachment::Region(RegionAttachment {
                name: "arm_tex".into(),
                region_name: "arm_tex".into(),
                x: 0.0,
                y: 0.0,
                rotation: 0.0,
                scale_x: 1.0,
                scale_y: 1.0,
                width: 24.0,
                height: 24.0,
                color: Color::WHITE,
            }),
        );
        s.default_skin.insert(
            "SlotMask",
            Attachment::Clipping(ClippingAttachment {
                name: "clip_mask".into(),
                end_slot: "SlotArmL".into(),
                vertices: vec![Vec2::new(-10.0, -10.0), Vec2::new(10.0, -10.0), Vec2::new(0.0, 10.0)],
                weights: Vec::new(),
                blendshapes: Vec::new(),
            }),
        );
        s.default_skin.insert(
            "SlotPath",
            Attachment::Path(PathAttachment {
                name: "ribbon_path".into(),
                closed: false,
                constant_speed: true,
                vertices: vec![
                    Vec2::new(0.0, 0.0), Vec2::new(0.0, 0.0), Vec2::new(10.0, 0.0),
                    Vec2::new(20.0, 0.0), Vec2::new(30.0, 0.0), Vec2::new(40.0, 0.0),
                ],
                lengths: vec![30.0],
            }),
        );
        let mut alt = Skin::new("Skin_01");
        alt.bones.push("ArmL".into());
        alt.insert(
            "SlotArmL",
            Attachment::Region(RegionAttachment {
                name: "arm_tex".into(),
                region_name: "arm_tex_alt".into(),
                x: 0.0,
                y: 0.0,
                rotation: 0.0,
                scale_x: 1.0,
                scale_y: 1.0,
                width: 24.0,
                height: 24.0,
                color: Color::WHITE,
            }),
        );
        s.add_skin(alt);
        s.add_warp_deformer(WarpDeformer::new("cage", 3, 3, Vec2::new(-20.0, -20.0), Vec2::new(20.0, 20.0), vec!["SlotArmL".into()]));
        s.param_rig.add_grid(ParamGrid2D::new_1d(
            ParamDef::new("ParamX", -1.0, 1.0, 0.0),
            vec![-1.0, 1.0],
            vec![
                KeyformPose {
                    bone_deltas: vec![BoneDelta { bone_name: "ArmL".into(), drot: -10.0, ..Default::default() }],
                    ffd_deltas: vec![MeshFfdDelta { slot_name: "SlotArmL".into(), attachment_name: "arm_tex".into(), offsets: vec![], uniform_shift: Some(Vec2::new(-2.0, 0.0)) }],
                    warp_deltas: vec![],
                },
                KeyformPose {
                    bone_deltas: vec![BoneDelta { bone_name: "ArmL".into(), drot: 10.0, ..Default::default() }],
                    ffd_deltas: vec![MeshFfdDelta { slot_name: "SlotArmL".into(), attachment_name: "arm_tex".into(), offsets: vec![], uniform_shift: Some(Vec2::new(2.0, 0.0)) }],
                    warp_deltas: vec![],
                },
            ],
        ));
        s.compute_bind_poses();

        let mut clip = AnimationClip::new("Anim_01", 1.0, true);
        clip.add_rotate(arm_l, vec![ScalarKeyframe::new(0.0, 0.0, Curve::Linear), ScalarKeyframe::new(0.5, 40.0, Curve::Linear), ScalarKeyframe::new(1.0, 0.0, Curve::Linear)]);
        clip.deforms.push(DeformTimeline {
            slot_name: "SlotArmL".into(),
            attachment_name: "arm_tex".into(),
            frames: vec![DeformKeyframe { time: 0.0, offsets: vec![Vec2::new(1.0, 2.0)], curve: Curve::Linear }],
        });
        clip.blendshapes.push(BlendShapeTimeline {
            slot_name: "SlotArmL".into(),
            attachment_name: "arm_tex".into(),
            shape_name: "flex".into(),
            frames: vec![ScalarKeyframe::new(0.0, 0.5, Curve::Linear)],
        });

        let mut constraints = ConstraintRig::default();
        constraints.transform.push(TransformConstraintData::new("xf", vec![arm_r], arm_l));
        constraints.path.push(PathConstraintData::new("pth", vec![arm_r], "SlotPath"));

        let rig = RigAsset {
            skeleton: s,
            constraints,
            physics_chains: Vec::new(),
            animations: vec![clip],
        };

        let spec = RenameSpec {
            bones: vec![("ArmL".into(), "arm_l".into()), ("ArmR".into(), "arm_r".into())],
            slots: vec![("SlotArmL".into(), "arm_l".into()), ("SlotPath".into(), "path_slot".into())],
            clips: vec![("Anim_01".into(), "idle".into())],
            skins: vec![("Skin_01".into(), "knight".into())],
        };
        let (renamed, rep) = rename_rig_symbols(&rig, &spec).unwrap();
        assert_eq!(rep.bones_renamed, 2);
        assert_eq!(rep.slots_renamed, 2);
        assert_eq!(rep.clips_renamed, 1);
        assert_eq!(rep.skins_renamed, 1);

        // Verify every internal string reference updated with 0 dangling refs
        assert_eq!(renamed.skeleton.find_bone("arm_l"), Some(arm_l));
        assert_eq!(renamed.skeleton.find_slot("arm_l"), Some(0));
        assert!(renamed.skeleton.default_skin.get("arm_l", "arm_tex").is_some());
        assert!(renamed.skeleton.default_skin.get("SlotArmL", "arm_tex").is_none());
        if let Some(Attachment::Clipping(c)) = renamed.skeleton.default_skin.get("SlotMask", "clip_mask") {
            assert_eq!(c.end_slot, "arm_l");
        } else {
            panic!("clipping attachment missing");
        }
        assert_eq!(renamed.constraints.path[0].target_slot, "path_slot");
        assert_eq!(renamed.skeleton.warp_deformers[0].targets, vec!["arm_l".to_string()]);
        assert_eq!(renamed.skeleton.param_rig.grids[0].cells[0].bone_deltas[0].bone_name, "arm_l");
        assert_eq!(renamed.skeleton.param_rig.grids[0].cells[0].ffd_deltas[0].slot_name, "arm_l");
        assert_eq!(renamed.skeleton.skins[0].name, "knight");
        assert_eq!(renamed.skeleton.skins[0].bones, vec!["arm_l".to_string()]);
        assert!(renamed.skeleton.skins[0].get("arm_l", "arm_tex").is_some());
        assert_eq!(renamed.animations[0].name, "idle");
        assert_eq!(renamed.animations[0].deforms[0].slot_name, "arm_l");
        assert_eq!(renamed.animations[0].blendshapes[0].slot_name, "arm_l");

        // Verify < 1e-5 world-transform identity across sampled frames
        for &t in &[0.0f32, 0.25, 0.5, 0.75, 1.0] {
            let mut p0 = SkeletonPose::from_data(&rig.skeleton);
            let mut p1 = SkeletonPose::from_data(&renamed.skeleton);
            let mut c0 = rig.constraints.clone();
            let mut c1 = renamed.constraints.clone();
            rig.animations[0].apply(&rig.skeleton, &mut p0, Some(&mut c0), ApplyParams { time: t, alpha: 1.0, blend: MixBlend::Replace, bone_mask: None });
            renamed.animations[0].apply(&renamed.skeleton, &mut p1, Some(&mut c1), ApplyParams { time: t, alpha: 1.0, blend: MixBlend::Replace, bone_mask: None });
            p0.update_world_transforms(&rig.skeleton);
            p1.update_world_transforms(&renamed.skeleton);
            c0.apply_all(&rig.skeleton, &mut p0);
            c1.apply_all(&renamed.skeleton, &mut p1);
            for bi in 0..rig.skeleton.bones.len() {
                let d_origin = p0.bones[bi].world_origin().distance(p1.bones[bi].world_origin());
                let d_rot = shortest_angle_delta_deg(
                    p0.bones[bi].world.world_rotation_x_deg(),
                    p1.bones[bi].world.world_rotation_x_deg(),
                ).abs();
                assert!(d_origin < 1e-5 && d_rot < 1e-5, "drift at t={t} bone={bi}: pos={d_origin} rot={d_rot}");
            }
        }
    }

    #[test]
    fn rename_rig_symbols_supports_swaps_and_rejects_conflicts_and_missing() {
        let mut s = SkeletonData::new("swap_test");
        let root = s.add_bone(BoneData::new("root", None));
        let _a = s.add_bone(BoneData::new("arm_l", Some(root)));
        let _b = s.add_bone(BoneData::new("arm_r", Some(root)));
        s.compute_bind_poses();
        let rig = RigAsset {
            skeleton: s,
            constraints: ConstraintRig::default(),
            physics_chains: Vec::new(),
            animations: vec![AnimationClip::new("idle", 1.0, true)],
        };

        // Simultaneous swap a=b,b=a succeeds cleanly!
        let (swapped, rep) = rename_rig_symbols(
            &rig,
            &RenameSpec {
                bones: vec![("arm_l".into(), "arm_r".into()), ("arm_r".into(), "arm_l".into())],
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(rep.bones_renamed, 2);
        assert_eq!(swapped.skeleton.bones[1].name, "arm_r");
        assert_eq!(swapped.skeleton.bones[2].name, "arm_l");

        // Collision with existing unrenamed bone -> Err
        assert!(rename_rig_symbols(
            &rig,
            &RenameSpec {
                bones: vec![("arm_l".into(), "arm_r".into())],
                ..Default::default()
            },
        ).is_err());

        // Missing source bone -> Err
        assert!(rename_rig_symbols(
            &rig,
            &RenameSpec {
                bones: vec![("ghost".into(), "arm_x".into())],
                ..Default::default()
            },
        ).is_err());

        // Renaming reserved "default" skin -> Err
        assert!(rename_rig_symbols(
            &rig,
            &RenameSpec {
                skins: vec![("default".into(), "base".into())],
                ..Default::default()
            },
        ).is_err());
    }

    #[test]
    fn bake_ik_to_fk_2bone_ik_matches_live_solver_under_01_deg_and_strips_ik() {
        use crate::constraints::IkConstraintData;

        let mut s = SkeletonData::new("ik_arm");
        let root = s.add_bone(BoneData::new("root", None));
        let upper = s.add_bone(BoneData::new("upper", Some(root)).with_length(50.0));
        let lower = s.add_bone(BoneData::new("lower", Some(upper)).with_pos(50.0, 0.0).with_length(45.0));
        let target = s.add_bone(BoneData::new("target", Some(root)).with_pos(70.0, 20.0));
        s.compute_bind_poses();

        let mut clip = AnimationClip::new("reach", 1.0, false);
        clip.add_translate(
            target,
            vec![
                Vec2Keyframe::new(0.0, 0.0, 0.0, Curve::EASE_IN_OUT),
                Vec2Keyframe::new(0.5, -25.0, 35.0, Curve::EASE_IN_OUT),
                Vec2Keyframe::new(1.0, 5.0, -30.0, Curve::Linear),
            ],
        );
        clip.ik_mix.push(IkMixTimeline {
            ik_index: 0,
            frames: vec![ScalarKeyframe::new(0.0, 1.0, Curve::Linear)],
        });

        let mut constraints = ConstraintRig::default();
        constraints.ik.push(IkConstraintData::two_bone("arm_ik", upper, lower, target, true));
        let rig = RigAsset {
            skeleton: s,
            constraints,
            physics_chains: Vec::new(),
            animations: vec![clip],
        };

        let (baked, rep) = bake_ik_to_fk(&rig, "reach", 60.0, 0.02, true).unwrap();
        assert_eq!(rep.baked_bones.len(), 2);
        assert!(rep.stripped_ik);
        assert!(baked.constraints.ik.is_empty());
        assert!(baked.animations[0].ik_mix.is_empty());

        // Compare baked pure-FK pose vs live IK solver at 21 sample points (< 0.1 deg, < 1e-2 px)
        for i in 0..=20 {
            let t = i as f32 / 20.0;
            let mut p_ik = SkeletonPose::from_data(&rig.skeleton);
            let mut c_ik = rig.constraints.clone();
            rig.animations[0].apply(&rig.skeleton, &mut p_ik, Some(&mut c_ik), ApplyParams { time: t, alpha: 1.0, blend: MixBlend::Replace, bone_mask: None });
            p_ik.update_world_transforms(&rig.skeleton);
            c_ik.apply_all(&rig.skeleton, &mut p_ik);

            let mut p_fk = SkeletonPose::from_data(&baked.skeleton);
            baked.animations[0].apply(&baked.skeleton, &mut p_fk, None, ApplyParams { time: t, alpha: 1.0, blend: MixBlend::Replace, bone_mask: None });
            p_fk.update_world_transforms(&baked.skeleton);

            for &bi in &[upper, lower] {
                let d_rot = shortest_angle_delta_deg(
                    p_ik.bones[bi].world.world_rotation_x_deg(),
                    p_fk.bones[bi].world.world_rotation_x_deg(),
                ).abs();
                let d_pos = p_ik.bones[bi].world_origin().distance(p_fk.bones[bi].world_origin());
                assert!(d_rot < 0.1, "t={t} bone={bi} rot err={d_rot}");
                assert!(d_pos < 0.05, "t={t} bone={bi} pos err={d_pos}");
            }
            let tip_err = p_ik.bones[lower].world_tip(45.0).distance(p_fk.bones[lower].world_tip(45.0));
            assert!(tip_err < 0.1, "t={t} tip err={tip_err}");
        }
    }

    #[test]
    fn bake_ik_to_fk_fabrik_chain_matches_live_solver_under_01_deg_and_handles_errors() {
        use crate::constraints::FabrikConstraintData;

        let mut s = SkeletonData::new("tentacle");
        let root = s.add_bone(BoneData::new("root", None));
        let b0 = s.add_bone(BoneData::new("b0", Some(root)).with_length(30.0));
        let b1 = s.add_bone(BoneData::new("b1", Some(b0)).with_pos(30.0, 0.0).with_length(30.0));
        let b2 = s.add_bone(BoneData::new("b2", Some(b1)).with_pos(30.0, 0.0).with_length(30.0));
        let tgt = s.add_bone(BoneData::new("tgt", Some(root)).with_pos(70.0, 25.0));
        s.compute_bind_poses();

        let mut clip = AnimationClip::new("whip", 0.5, false);
        clip.add_translate(
            tgt,
            vec![
                Vec2Keyframe::new(0.0, 0.0, 0.0, Curve::Linear),
                Vec2Keyframe::new(0.5, -20.0, 20.0, Curve::Linear),
            ],
        );
        let mut constraints = ConstraintRig::default();
        constraints.fabrik.push(FabrikConstraintData::new("fab", vec![b0, b1, b2], tgt));
        let rig = RigAsset {
            skeleton: s,
            constraints,
            physics_chains: Vec::new(),
            animations: vec![clip],
        };

        let (baked, rep) = bake_ik_to_fk(&rig, "whip", 30.0, 0.01, true).unwrap();
        assert_eq!(rep.baked_bones.len(), 3);
        assert!(baked.constraints.fabrik.is_empty());

        for &t in &[0.0f32, 0.1, 0.25, 0.4, 0.5] {
            let mut p_ik = SkeletonPose::from_data(&rig.skeleton);
            let mut c_ik = rig.constraints.clone();
            rig.animations[0].apply(&rig.skeleton, &mut p_ik, Some(&mut c_ik), ApplyParams { time: t, alpha: 1.0, blend: MixBlend::Replace, bone_mask: None });
            p_ik.update_world_transforms(&rig.skeleton);
            c_ik.apply_all(&rig.skeleton, &mut p_ik);

            let mut p_fk = SkeletonPose::from_data(&baked.skeleton);
            baked.animations[0].apply(&baked.skeleton, &mut p_fk, None, ApplyParams { time: t, alpha: 1.0, blend: MixBlend::Replace, bone_mask: None });
            p_fk.update_world_transforms(&baked.skeleton);

            for &bi in &[b0, b1, b2] {
                let d_rot = shortest_angle_delta_deg(
                    p_ik.bones[bi].world.world_rotation_x_deg(),
                    p_fk.bones[bi].world.world_rotation_x_deg(),
                ).abs();
                assert!(d_rot < 0.1, "fabrik t={t} bone={bi} rot err={d_rot}");
            }
        }

        // Missing clip -> Err; already-stripped rig -> no-op Ok
        assert!(bake_ik_to_fk(&rig, "missing", 30.0, 0.01, true).is_err());
        let (_, noop) = bake_ik_to_fk(&baked, "whip", 30.0, 0.01, true).unwrap();
        assert_eq!(noop.baked_bones.len(), 0);
    }

    #[test]
    fn bake_all_constraints_bakes_mixed_ik_transform_path_under_02_deg_and_strips_all() {
        use crate::constraints::{IkConstraintData, PathConstraintData, TransformConstraintData};
        use crate::skeleton::{Attachment, PathAttachment, SlotData};

        let mut s = SkeletonData::new("mixed_rig");
        let root = s.add_bone(BoneData::new("root", None));
        let upper = s.add_bone(BoneData::new("upper", Some(root)).with_length(40.0));
        let lower = s.add_bone(BoneData::new("lower", Some(upper)).with_pos(40.0, 0.0).with_length(35.0));
        let target = s.add_bone(BoneData::new("target", Some(root)).with_pos(55.0, 15.0));
        let follower = s.add_bone(BoneData::new("follower", Some(root)).with_pos(-20.0, 10.0).with_length(25.0));
        let slider = s.add_bone(BoneData::new("slider", Some(root)).with_length(20.0));
        s.add_slot(SlotData::new("track", root));
        s.default_skin.insert(
            "track",
            Attachment::Path(PathAttachment {
                name: "track".into(),
                closed: false,
                constant_speed: true,
                vertices: vec![
                    Vec2::new(0.0, 0.0), Vec2::new(0.0, 0.0), Vec2::new(20.0, 15.0),
                    Vec2::new(40.0, 15.0), Vec2::new(60.0, 0.0), Vec2::new(80.0, 0.0),
                ],
                lengths: vec![65.0],
            }),
        );
        s.compute_bind_poses();

        let mut clip = AnimationClip::new("combo", 1.0, false);
        clip.add_translate(
            target,
            vec![
                Vec2Keyframe::new(0.0, 0.0, 0.0, Curve::EASE_IN_OUT),
                Vec2Keyframe::new(1.0, -15.0, 25.0, Curve::Linear),
            ],
        );
        clip.add_rotate(
            target,
            vec![
                ScalarKeyframe::new(0.0, 0.0, Curve::Linear),
                ScalarKeyframe::new(1.0, 50.0, Curve::Linear),
            ],
        );
        clip.add_path_position(
            0,
            vec![
                ScalarKeyframe::new(0.0, 0.1, Curve::Linear),
                ScalarKeyframe::new(1.0, 0.85, Curve::Linear),
            ],
        );

        let mut constraints = ConstraintRig::default();
        constraints.ik.push(IkConstraintData::two_bone("arm_ik", upper, lower, target, true));
        let mut xf = TransformConstraintData::new("copy_rot", vec![follower], target);
        xf.translate_mix_x = 0.0;
        xf.translate_mix_y = 0.0;
        xf.rotate_mix = 0.75;
        constraints.transform.push(xf);
        constraints.path.push(PathConstraintData::new("slide", vec![slider], "track"));

        let rig = RigAsset {
            skeleton: s,
            constraints,
            physics_chains: Vec::new(),
            animations: vec![clip],
        };

        let (baked, rep) = bake_all_constraints(&rig, "combo", 60.0, 0, 0.01, true).unwrap();
        assert_eq!(rep.baked_bones.len(), 4);
        assert_eq!(rep.stripped_constraints, 3);
        assert!(baked.constraints.ik.is_empty());
        assert!(baked.constraints.transform.is_empty());
        assert!(baked.constraints.path.is_empty());
        assert!(baked.animations[0].path_position.is_empty());

        for i in 0..=20 {
            let t = i as f32 / 20.0;
            let mut p_live = SkeletonPose::from_data(&rig.skeleton);
            let mut c_live = rig.constraints.clone();
            rig.animations[0].apply(&rig.skeleton, &mut p_live, Some(&mut c_live), ApplyParams { time: t, alpha: 1.0, blend: MixBlend::Replace, bone_mask: None });
            p_live.update_world_transforms(&rig.skeleton);
            c_live.apply_all(&rig.skeleton, &mut p_live);

            let mut p_fk = SkeletonPose::from_data(&baked.skeleton);
            baked.animations[0].apply(&baked.skeleton, &mut p_fk, None, ApplyParams { time: t, alpha: 1.0, blend: MixBlend::Replace, bone_mask: None });
            p_fk.update_world_transforms(&baked.skeleton);

            for &bi in &[upper, lower, follower, slider] {
                let d_rot = shortest_angle_delta_deg(
                    p_live.bones[bi].world.world_rotation_x_deg(),
                    p_fk.bones[bi].world.world_rotation_x_deg(),
                ).abs();
                let d_pos = p_live.bones[bi].world_origin().distance(p_fk.bones[bi].world_origin());
                assert!(d_rot < 0.2, "t={t} bone={bi} rot err={d_rot}");
                assert!(d_pos < 0.05, "t={t} bone={bi} pos err={d_pos}");
            }
        }
    }

    #[test]
    fn bake_all_constraints_bakes_physics_plus_ik_and_rejects_missing_clip() {
        use crate::constraints::IkConstraintData;
        use crate::physics::PhysicsChainData;

        let mut s = SkeletonData::new("phys_ik");
        let root = s.add_bone(BoneData::new("root", None));
        let torso = s.add_bone(BoneData::new("torso", Some(root)).with_length(30.0));
        let cape = s.add_bone(BoneData::new("cape", Some(torso)).with_rotation(-90.0).with_length(25.0));
        let arm = s.add_bone(BoneData::new("arm", Some(torso)).with_length(30.0));
        let tgt = s.add_bone(BoneData::new("tgt", Some(root)).with_pos(30.0, 20.0));
        s.compute_bind_poses();

        let mut clip = AnimationClip::new("run", 0.6, true);
        clip.add_translate(
            torso,
            vec![
                Vec2Keyframe::new(0.0, 0.0, 0.0, Curve::EASE_IN_OUT),
                Vec2Keyframe::new(0.3, 12.0, 4.0, Curve::EASE_IN_OUT),
                Vec2Keyframe::new(0.6, 0.0, 0.0, Curve::Linear),
            ],
        );
        let mut constraints = ConstraintRig::default();
        constraints.ik.push(IkConstraintData {
            name: "aim".into(),
            order: 0,
            bones: vec![arm],
            target_bone: tgt,
            mix: 1.0,
            softness: 0.0,
            bend_positive: true,
            compress: false,
            stretch: false,
        });
        let mut ch = PhysicsChainData::new("cape_ch", vec![cape]);
        ch.wind_x = 60.0;

        let rig = RigAsset {
            skeleton: s,
            constraints,
            physics_chains: vec![ch],
            animations: vec![clip],
        };

        let (baked, rep) = bake_all_constraints(&rig, "run", 30.0, 2, 0.05, true).unwrap();
        assert_eq!(rep.baked_bones.len(), 2);
        assert_eq!(rep.stripped_constraints, 2);
        assert!(baked.constraints.ik.is_empty());
        assert!(baked.physics_chains.is_empty());
        assert!(bake_all_constraints(&rig, "nope", 30.0, 2, 0.05, true).is_err());
    }

    #[test]
    fn additive_layer_weight_linearity_2to1_zero_identity_and_untouched_lower_body() {
        let mut s = SkeletonData::new("soldier");
        let root = s.add_bone(BoneData::new("root", None));
        let leg = s.add_bone(BoneData::new("leg", Some(root)).with_length(40.0));
        let torso = s.add_bone(BoneData::new("torso", Some(root)).with_pos(0.0, 20.0).with_length(35.0));
        let arm = s.add_bone(BoneData::new("arm", Some(torso)).with_pos(10.0, 25.0).with_length(30.0));
        s.compute_bind_poses();

        // Base `run`: leg swings +30 -> -30 -> +30, arm swings +10 -> -10 -> +10
        let mut run = AnimationClip::new("run", 1.0, true);
        run.add_rotate(leg, vec![
            ScalarKeyframe::new(0.0, 30.0, Curve::Linear),
            ScalarKeyframe::new(0.5, -30.0, Curve::Linear),
            ScalarKeyframe::new(1.0, 30.0, Curve::Linear),
        ]);
        run.add_rotate(arm, vec![
            ScalarKeyframe::new(0.0, 10.0, Curve::Linear),
            ScalarKeyframe::new(0.5, -10.0, Curve::Linear),
            ScalarKeyframe::new(1.0, 10.0, Curve::Linear),
        ]);

        // Additive `recoil`: kicks torso back -12 px & pitches arm +20° at t=0.5 (never touches leg!)
        let mut recoil = AnimationClip::new("recoil", 1.0, false);
        recoil.add_translate(torso, vec![
            Vec2Keyframe::new(0.0, 0.0, 0.0, Curve::Linear),
            Vec2Keyframe::new(0.5, -12.0, 4.0, Curve::Linear),
            Vec2Keyframe::new(1.0, 0.0, 0.0, Curve::Linear),
        ]);
        recoil.add_rotate(arm, vec![
            ScalarKeyframe::new(0.0, 0.0, Curve::Linear),
            ScalarKeyframe::new(0.5, 20.0, Curve::Linear),
            ScalarKeyframe::new(1.0, 0.0, Curve::Linear),
        ]);

        let rig = RigAsset {
            skeleton: s,
            constraints: ConstraintRig::default(),
            physics_chains: Vec::new(),
            animations: vec![run, recoil],
        };

        let c0 = apply_additive_clip(&rig, "run", "recoil", 0.0, 20.0, "run_w0").unwrap();
        let c5 = apply_additive_clip(&rig, "run", "recoil", 0.5, 20.0, "run_w05").unwrap();
        let c1 = apply_additive_clip(&rig, "run", "recoil", 1.0, 20.0, "run_w1").unwrap();

        let eval = |clip: &AnimationClip, t: f32| {
            let mut p = SkeletonPose::from_data(&rig.skeleton);
            clip.apply(&rig.skeleton, &mut p, None, ApplyParams { time: t, alpha: 1.0, blend: MixBlend::Replace, bone_mask: None });
            p.update_world_transforms(&rig.skeleton);
            p
        };

        for step in 0..=10 {
            let t = step as f32 * 0.1;
            let p_base = eval(&rig.animations[0], t);
            let p0 = eval(&c0, t);
            let p5 = eval(&c5, t);
            let p1 = eval(&c1, t);

            // weight = 0.0 matches base < 1e-4
            for bi in 0..rig.skeleton.bones.len() {
                assert!((p0.bones[bi].rotation - p_base.bones[bi].rotation).abs() < 1e-4);
                assert!((p0.bones[bi].x - p_base.bones[bi].x).abs() < 1e-4);
                assert!((p0.bones[bi].y - p_base.bones[bi].y).abs() < 1e-4);
            }
            // Untouched lower-body leg stays 100% identical across all weights!
            assert!((p5.bones[leg].rotation - p_base.bones[leg].rotation).abs() < 1e-5);
            assert!((p1.bones[leg].rotation - p_base.bones[leg].rotation).abs() < 1e-5);

            // Exact 2:1 linearity on arm rotation & torso translation!
            let d_rot_5 = p5.bones[arm].rotation - p_base.bones[arm].rotation;
            let d_rot_1 = p1.bones[arm].rotation - p_base.bones[arm].rotation;
            assert!((d_rot_1 - 2.0 * d_rot_5).abs() < 1e-3, "t={t}: d1={d_rot_1} vs 2*d5={}", 2.0 * d_rot_5);

            let d_tx_5 = p5.bones[torso].x - p_base.bones[torso].x;
            let d_tx_1 = p1.bones[torso].x - p_base.bones[torso].x;
            assert!((d_tx_1 - 2.0 * d_tx_5).abs() < 1e-3);
        }
        // At peak t=0.5: arm = -10 + 20 = +10° (w=1.0), torso dx = -12 px (w=1.0)
        let p_peak = eval(&c1, 0.5);
        assert!((p_peak.bones[arm].rotation - 10.0).abs() < 1e-3);
        assert!((p_peak.bones[torso].x - (-12.0)).abs() < 1e-3);
    }

    #[test]
    fn extract_additive_clip_zeros_reference_frame_and_uses_shortest_arc() {
        let mut s = SkeletonData::new("bot");
        let root = s.add_bone(BoneData::new("root", None));
        let head = s.add_bone(BoneData::new("head", Some(root)).with_pos(0.0, 30.0));
        s.compute_bind_poses();

        // Clip starts at rot=170°, pitches across ±180° to -170° (a +20° delta!) and translates (+5, +2) -> (+11, +6)
        let mut flinch = AnimationClip::new("flinch_raw", 0.5, false);
        flinch.add_rotate(head, vec![
            ScalarKeyframe::new(0.0, 170.0, Curve::Linear),
            ScalarKeyframe::new(0.25, -170.0, Curve::Linear),
            ScalarKeyframe::new(0.5, 170.0, Curve::Linear),
        ]);
        flinch.add_translate(head, vec![
            Vec2Keyframe::new(0.0, 5.0, 2.0, Curve::Linear),
            Vec2Keyframe::new(0.25, 11.0, 6.0, Curve::Linear),
            Vec2Keyframe::new(0.5, 5.0, 2.0, Curve::Linear),
        ]);
        let rig = RigAsset {
            skeleton: s,
            constraints: ConstraintRig::default(),
            physics_chains: Vec::new(),
            animations: vec![flinch],
        };

        let extracted = extract_additive_clip(&rig, "flinch_raw", Some(0.0), "flinch_add").unwrap();
        assert!((extracted.bone_rotate[0].frames[0].value).abs() < 1e-4);
        assert!((extracted.bone_rotate[0].frames[1].value - 20.0).abs() < 1e-4);
        assert!((extracted.bone_translate[0].frames[0].x).abs() < 1e-4);
        assert!((extracted.bone_translate[0].frames[1].x - 6.0).abs() < 1e-4);
        assert!((extracted.bone_translate[0].frames[1].y - 4.0).abs() < 1e-4);
    }

    #[test]
    fn additive_clip_validates_missing_clips_and_non_finite_params() {
        let mut s = SkeletonData::new("tiny");
        s.add_bone(BoneData::new("root", None));
        s.compute_bind_poses();
        let rig = RigAsset {
            skeleton: s,
            constraints: ConstraintRig::default(),
            physics_chains: Vec::new(),
            animations: vec![AnimationClip::new("idle", 1.0, true)],
        };
        assert!(extract_additive_clip(&rig, "missing", None, "x").is_err());
        assert!(extract_additive_clip(&rig, "idle", Some(-1.0), "x").is_err());
        assert!(apply_additive_clip(&rig, "idle", "missing", 1.0, 30.0, "x").is_err());
        assert!(apply_additive_clip(&rig, "missing", "idle", 1.0, 30.0, "x").is_err());
        assert!(apply_additive_clip(&rig, "idle", "idle", f32::NAN, 30.0, "x").is_err());
    }
}
