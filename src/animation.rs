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
        sorted.sort_by_key(|&(slot_idx, _)| slot_idx);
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
        offsets.sort_by_key(|&(slot_idx, _)| slot_idx);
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
            draw_order: Vec::new(),
            events: Vec::new(),
        }
    }

    pub fn add_path_position(&mut self, path_index: usize, mut frames: Vec<ScalarKeyframe>) {
        frames.sort_by(|a, b| a.time.total_cmp(&b.time));
        self.path_position
            .push(PathPositionTimeline { path_index, frames });
    }

    pub fn add_path_spacing(&mut self, path_index: usize, mut frames: Vec<ScalarKeyframe>) {
        frames.sort_by(|a, b| a.time.total_cmp(&b.time));
        self.path_spacing
            .push(PathSpacingTimeline { path_index, frames });
    }

    pub fn add_path_mix(&mut self, path_index: usize, mut frames: Vec<PathMixKeyframe>) {
        frames.sort_by(|a, b| a.time.total_cmp(&b.time));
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
            existing.frames.sort_by(|a, b| a.time.total_cmp(&b.time));
        } else {
            frames.sort_by(|a, b| a.time.total_cmp(&b.time));
            self.slot_attachment
                .push(SlotAttachmentTimeline { slot_index, frames });
        }
    }

    pub fn add_draw_order(&mut self, kf: DrawOrderKeyframe) {
        self.draw_order.push(kf);
        self.draw_order.sort_by(|a, b| a.time.total_cmp(&b.time));
    }

    pub fn add_event(&mut self, ev: EventKeyframe) {
        self.events.push(ev);
        self.events.sort_by(|a, b| a.time.total_cmp(&b.time));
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
            self.tracks.sort_by_key(|t| t.track_index);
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

/// Interpolate `out` smoothly between `from` and `to` at `alpha in [0, 1]`:
/// shortest-arc bone rotation, linear translation/scale/shear/slot color/two-color/blendshapes/FFD.
fn blend_poses_shortest_arc(
    out: &mut SkeletonPose,
    from: &SkeletonPose,
    to: &SkeletonPose,
    alpha: f32,
) {
    let a = alpha.clamp(0.0, 1.0);
    for (dst, (b0, b1)) in out
        .bones
        .iter_mut()
        .zip(from.bones.iter().zip(to.bones.iter()))
    {
        dst.x = lerp_f32(b0.x, b1.x, a);
        dst.y = lerp_f32(b0.y, b1.y, a);
        let d_rot = shortest_angle_delta_deg(b0.rotation, b1.rotation);
        dst.rotation = wrap_angle_deg(b0.rotation + d_rot * a);
        dst.scale_x = lerp_f32(b0.scale_x, b1.scale_x, a);
        dst.scale_y = lerp_f32(b0.scale_y, b1.scale_y, a);
        dst.shear_x = lerp_f32(b0.shear_x, b1.shear_x, a);
        dst.shear_y = lerp_f32(b0.shear_y, b1.shear_y, a);
    }

    for (dst, (s0, s1)) in out
        .slots
        .iter_mut()
        .zip(from.slots.iter().zip(to.slots.iter()))
    {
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
        values: &std::collections::HashMap<String, f32>,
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
        let mut physics = PhysicsWorld::new(self.physics_chains.clone());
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
        };

        // Adaptive periodic warm-up: run up to `max_cycles` cycles until physics tip orbit converges
        // below 0.35 world units between consecutive cycle seams (mathematically pop-free loops!)
        if warmup_cycles > 0 && !self.physics_chains.is_empty() {
            let max_cycles = warmup_cycles.max(4);
            let mut prev_tips: Option<Vec<Vec2>> = None;
            for cycle in 0..max_cycles {
                for _ in 0..frames {
                    pose.set_to_setup_pose(&self.skeleton);
                    reset_constraints(&mut rig_constraints, &self.constraints);
                    state.apply(&self.skeleton, &self.animations, &mut pose, Some(&mut rig_constraints));
                    pose.update_world_transforms(&self.skeleton);
                    rig_constraints.apply_all(&self.skeleton, &mut pose);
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
        for _ in 0..frames {
            pose.set_to_setup_pose(&self.skeleton);
            reset_constraints(&mut rig_constraints, &self.constraints);
            state.apply(&self.skeleton, &self.animations, &mut pose, Some(&mut rig_constraints));
            pose.update_world_transforms(&self.skeleton);
            rig_constraints.apply_all(&self.skeleton, &mut pose);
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
    }

    out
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
        let ffd = &pose.ffd_offsets[&("body".to_string(), "body".to_string())];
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
}
