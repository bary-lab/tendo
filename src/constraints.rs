//! Kinematic constraints: 1-Bone & 2-Bone Analytic IK, Multi-Bone FABRIK IK,
//! Transform Constraints, and Cubic-Bezier Path Constraints (Spine 4.2 compatible).

use crate::math::{DEG_TO_RAD, PI, RAD_TO_DEG, Vec2, shortest_angle_delta_deg, wrap_angle_deg};
use crate::physics::PhysicsConstraintData;
use crate::skeleton::{Attachment, PathAttachment, SkeletonData, SkeletonPose};

/// Spine 4.2 compatible 1-bone or 2-bone analytic IK constraint.
#[derive(Debug, Clone)]
pub struct IkConstraintData {
    pub name: String,
    pub order: i32,
    /// 1 or 2 bone indices (parent first, child second).
    pub bones: Vec<usize>,
    pub target_bone: usize,
    pub mix: f32,
    pub softness: f32,
    pub bend_positive: bool,
    pub compress: bool,
    pub stretch: bool,
}

impl IkConstraintData {
    pub fn two_bone(
        name: impl Into<String>,
        upper: usize,
        lower: usize,
        target: usize,
        bend_positive: bool,
    ) -> Self {
        Self {
            name: name.into(),
            order: 0,
            bones: vec![upper, lower],
            target_bone: target,
            mix: 1.0,
            softness: 0.0,
            bend_positive,
            compress: false,
            stretch: false,
        }
    }
}

/// Multi-segment FABRIK IK chain (for 3+ bones: tentacles, tails, whips, spines).
#[derive(Debug, Clone)]
pub struct FabrikConstraintData {
    pub name: String,
    pub order: i32,
    /// Ordered bone chain from root-most to tip-most (length >= 2).
    pub bones: Vec<usize>,
    pub target_bone: usize,
    pub mix: f32,
    pub max_iterations: usize,
    pub tolerance: f32,
    /// Optional maximum relative bend per joint in degrees (None = unrestricted).
    pub max_joint_angle_deg: Option<f32>,
}

impl FabrikConstraintData {
    pub fn new(name: impl Into<String>, bones: Vec<usize>, target_bone: usize) -> Self {
        Self {
            name: name.into(),
            order: 0,
            bones,
            target_bone,
            mix: 1.0,
            max_iterations: 48,
            tolerance: 1e-5,
            max_joint_angle_deg: None,
        }
    }
}

/// Transform constraint copying target TRS+shear onto constrained bones.
#[derive(Debug, Clone)]
pub struct TransformConstraintData {
    pub name: String,
    pub order: i32,
    pub bones: Vec<usize>,
    pub target_bone: usize,
    pub rotate_mix: f32,
    pub translate_mix_x: f32,
    pub translate_mix_y: f32,
    pub scale_mix_x: f32,
    pub scale_mix_y: f32,
    pub shear_mix_y: f32,
    pub offset_rotation: f32,
    pub offset_x: f32,
    pub offset_y: f32,
    pub offset_scale_x: f32,
    pub offset_scale_y: f32,
    pub offset_shear_y: f32,
    pub local: bool,
    pub relative: bool,
}

impl TransformConstraintData {
    pub fn new(name: impl Into<String>, bones: Vec<usize>, target_bone: usize) -> Self {
        Self {
            name: name.into(),
            order: 0,
            bones,
            target_bone,
            rotate_mix: 1.0,
            translate_mix_x: 1.0,
            translate_mix_y: 1.0,
            scale_mix_x: 0.0,
            scale_mix_y: 0.0,
            shear_mix_y: 0.0,
            offset_rotation: 0.0,
            offset_x: 0.0,
            offset_y: 0.0,
            offset_scale_x: 0.0,
            offset_scale_y: 0.0,
            offset_shear_y: 0.0,
            local: false,
            relative: false,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PositionMode {
    Fixed,
    #[default]
    Percent,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SpacingMode {
    #[default]
    Length,
    Fixed,
    Percent,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum RotateMode {
    #[default]
    Tangent,
    Chain,
    ChainScale,
}

/// Path constraint placing and rotating bones along a cubic Bézier `PathAttachment`.
#[derive(Debug, Clone)]
pub struct PathConstraintData {
    pub name: String,
    pub order: i32,
    pub bones: Vec<usize>,
    /// Slot name holding the `PathAttachment`.
    pub target_slot: String,
    pub position_mode: PositionMode,
    pub spacing_mode: SpacingMode,
    pub rotate_mode: RotateMode,
    pub offset_rotation: f32,
    pub position: f32,
    pub spacing: f32,
    pub mix_rotate: f32,
    pub mix_x: f32,
    pub mix_y: f32,
}

impl PathConstraintData {
    pub fn new(
        name: impl Into<String>,
        bones: Vec<usize>,
        target_slot: impl Into<String>,
    ) -> Self {
        Self {
            name: name.into(),
            order: 0,
            bones,
            target_slot: target_slot.into(),
            position_mode: PositionMode::Percent,
            spacing_mode: SpacingMode::Length,
            rotate_mode: RotateMode::Tangent,
            offset_rotation: 0.0,
            position: 0.0,
            spacing: 0.0,
            mix_rotate: 1.0,
            mix_x: 1.0,
            mix_y: 1.0,
        }
    }
}

/// Solve 1-bone analytic IK aiming `bone_idx`'s local X-axis toward `target_world`.
pub fn solve_ik_1bone(
    skel: &SkeletonData,
    pose: &mut SkeletonPose,
    bone_idx: usize,
    target_world: Vec2,
    mix: f32,
    compress: bool,
    stretch: bool,
) {
    if mix <= 0.0 {
        return;
    }
    let (Some(bdata), Some(bpose)) = (skel.bones.get(bone_idx), pose.bones.get_mut(bone_idx)) else {
        return;
    };
    let origin = bpose.world_origin();
    let dir = target_world - origin;
    let dist = dir.length();
    if dist < 1e-6 {
        return;
    }

    let desired_world_deg = dir.angle() * RAD_TO_DEG;
    let current_world_deg = bpose.world.world_rotation_x_deg();
    let delta = shortest_angle_delta_deg(current_world_deg, desired_world_deg) * mix.clamp(0.0, 1.0);
    bpose.rotation = wrap_angle_deg(bpose.rotation + delta);

    let len = bdata.length;
    if len > 1e-5 {
        let cur_len = bpose.world.world_scale_x() * len;
        if (compress && dist < cur_len) || (stretch && dist > cur_len) {
            let ratio = dist / cur_len.max(1e-5);
            bpose.scale_x *= 1.0 + (ratio - 1.0) * mix;
        }
    }
    pose.update_subtree_world_transforms(skel, bone_idx);
}

/// Solve 2-bone analytic IK (exact law of cosines with softness, compress, stretch).
pub fn solve_ik_2bone(
    skel: &SkeletonData,
    pose: &mut SkeletonPose,
    c: &IkConstraintData,
    target_world: Vec2,
) {
    if c.mix <= 0.0 {
        return;
    }
    let Some(&parent_idx) = c.bones.first() else {
        return;
    };
    let Some(&child_idx) = c.bones.get(1) else {
        solve_ik_1bone(
            skel,
            pose,
            parent_idx,
            target_world,
            c.mix,
            c.compress,
            c.stretch,
        );
        return;
    };
    let mix = c.mix.clamp(0.0, 1.0);

    let (Some(p_pose), Some(c_pose), Some(c_data)) = (
        pose.bones.get(parent_idx),
        pose.bones.get(child_idx),
        skel.bones.get(child_idx),
    ) else {
        return;
    };
    let p_origin = p_pose.world_origin();
    let c_origin = c_pose.world_origin();
    let l1 = p_origin.distance(c_origin);
    let l2 = c_data.length * c_pose.world.world_scale_x();
    if l1 < 1e-5 || l2 < 1e-5 {
        solve_ik_1bone(skel, pose, parent_idx, target_world, mix, c.compress, c.stretch);
        return;
    }

    let mut to_target = target_world - p_origin;
    let mut dist = to_target.length();
    if dist < 1e-6 {
        return;
    }

    // Apply Spine-style softness when approaching full extension
    let max_reach = l1 + l2;
    let min_reach = (l1 - l2).abs();
    if c.softness > 1e-5 && dist > max_reach - c.softness {
        let soft = c.softness;
        let d0 = max_reach - soft;
        let excess = dist - d0;
        let damped = d0 + soft * (1.0 - (-excess / soft).exp());
        to_target = to_target * (damped / dist);
        dist = damped;
    }

    // Optional stretch / compress
    let mut scale_factor = 1.0f32;
    if c.stretch && dist > max_reach {
        scale_factor = dist / max_reach;
    } else if c.compress && dist < min_reach && min_reach > 1e-5 {
        scale_factor = dist / min_reach;
    }

    let eff_l1 = l1 * scale_factor;
    let eff_l2 = l2 * scale_factor;
    let clamped_d = dist.clamp((eff_l1 - eff_l2).abs() + 1e-6, (eff_l1 + eff_l2) - 1e-6);

    // Law of cosines for interior triangle angles
    let cos_a = ((eff_l1 * eff_l1 + clamped_d * clamped_d - eff_l2 * eff_l2)
        / (2.0 * eff_l1 * clamped_d))
        .clamp(-1.0, 1.0);
    let cos_b = ((eff_l1 * eff_l1 + eff_l2 * eff_l2 - clamped_d * clamped_d)
        / (2.0 * eff_l1 * eff_l2))
        .clamp(-1.0, 1.0);

    let alpha = cos_a.acos(); // shoulder offset magnitude
    let beta = cos_b.acos(); // interior elbow angle (PI when straight)

    let target_angle = to_target.angle();
    let bend_sign = if c.bend_positive { 1.0 } else { -1.0 };

    // When bend_positive is true, the child rotates in the +CCW direction relative to parent:
    // parent aims at target_angle - alpha, child bends by +(PI - beta).
    let desired_p_world_deg = (target_angle - bend_sign * alpha) * RAD_TO_DEG;
    let desired_c_world_deg = (target_angle - bend_sign * alpha + bend_sign * (PI - beta)) * RAD_TO_DEG;

    // Apply parent rotation delta
    if let Some(pp) = pose.bones.get_mut(parent_idx) {
        let cur_p_world_deg = pp.world.world_rotation_x_deg();
        let dp = shortest_angle_delta_deg(cur_p_world_deg, desired_p_world_deg) * mix;
        pp.rotation = wrap_angle_deg(pp.rotation + dp);
        if (scale_factor - 1.0).abs() > 1e-5 {
            let s = 1.0 + (scale_factor - 1.0) * mix;
            pp.scale_x *= s;
            if let Some(cp) = pose.bones.get_mut(child_idx) {
                cp.scale_x *= s;
            }
        }
    }
    pose.update_subtree_world_transforms(skel, parent_idx);

    // Apply child rotation delta
    if let Some(cp) = pose.bones.get_mut(child_idx) {
        let cur_c_world_deg = cp.world.world_rotation_x_deg();
        let dc = shortest_angle_delta_deg(cur_c_world_deg, desired_c_world_deg) * mix;
        cp.rotation = wrap_angle_deg(cp.rotation + dc);
    }
    pose.update_subtree_world_transforms(skel, child_idx);
}

/// Multi-segment FABRIK IK solver (Forward And Backward Reaching Inverse Kinematics).
/// Returns final end-effector distance error to target.
pub fn solve_fabrik(
    skel: &SkeletonData,
    pose: &mut SkeletonPose,
    c: &FabrikConstraintData,
    target_world: Vec2,
) -> f32 {
    let n = c.bones.len();
    if n < 2 || c.mix <= 0.0 {
        return 0.0;
    }
    let Some(&last_bone) = c.bones.last() else {
        return 0.0;
    };
    let mix = c.mix.clamp(0.0, 1.0);

    // Build joint positions P[0..=n] where P[i] = origin of bones[i], P[n] = tip of bones[n-1]
    let mut joints = Vec::with_capacity(n + 1);
    for &b in &c.bones {
        let Some(bp) = pose.bones.get(b) else {
            return 0.0;
        };
        joints.push(bp.world_origin());
    }
    let (Some(lb_pose), Some(lb_data)) = (pose.bones.get(last_bone), skel.bones.get(last_bone)) else {
        return 0.0;
    };
    joints.push(lb_pose.world_tip(lb_data.length));

    let mut lengths = Vec::with_capacity(n);
    let mut total_len = 0.0f32;
    for pair in joints.windows(2) {
        if let [a, b] = *pair {
            let l = a.distance(b).max(1e-5);
            lengths.push(l);
            total_len += l;
        }
    }

    let root = joints.first().copied().unwrap_or(Vec2::ZERO);
    let root_to_target = target_world - root;
    let dist_to_target = root_to_target.length();

    if dist_to_target >= total_len {
        let dir = if dist_to_target > 1e-6 {
            root_to_target / dist_to_target
        } else {
            Vec2::UNIT_X
        };
        let mut cur = root;
        for (j, &len) in joints.iter_mut().zip(lengths.iter()) {
            *j = cur;
            cur += dir * len;
        }
        if let Some(last) = joints.last_mut() {
            *last = cur;
        }
    } else {
        let target_dir = if dist_to_target > 1e-6 {
            root_to_target / dist_to_target
        } else {
            Vec2::UNIT_X
        };
        let perp = target_dir.perp();
        let max_dev = joints
            .get(1..n)
            .unwrap_or(&[])
            .iter()
            .map(|&p| (p - root).cross(target_dir).abs())
            .fold(0.0f32, f32::max);
        if max_dev < 1e-2 * total_len {
            for (i, j) in joints.iter_mut().enumerate().take(n).skip(1) {
                let arch = (std::f32::consts::PI * (i as f32) / (n as f32)).sin();
                *j += perp * (0.15 * total_len * arch);
            }
        }

        let max_angle_rad = c.max_joint_angle_deg.map(|d| d * DEG_TO_RAD);
        let max_iters = c.max_iterations.max(64);

        for _ in 0..max_iters {
            if joints.last().copied().unwrap_or(Vec2::ZERO).distance(target_world) <= c.tolerance {
                break;
            }
            // Forward pass: pull tip to target
            if let Some(last) = joints.last_mut() {
                *last = target_world;
            }
            for i in (0..n).rev() {
                if let (Some(&ji), Some(&jnext), Some(&len)) =
                    (joints.get(i), joints.get(i + 1), lengths.get(i))
                {
                    let dir = (ji - jnext).normalized();
                    let dir = if dir.length_sq() < 1e-8 { Vec2::UNIT_X } else { dir };
                    if let Some(slot) = joints.get_mut(i) {
                        *slot = jnext + dir * len;
                    }
                }
            }
            // Backward pass: pin root back
            if let Some(first) = joints.first_mut() {
                *first = root;
            }
            for i in 0..n {
                if let (Some(&ji), Some(&jnext), Some(&len)) =
                    (joints.get(i), joints.get(i + 1), lengths.get(i))
                {
                    let mut dir = (jnext - ji).normalized();
                    if dir.length_sq() < 1e-8 {
                        dir = Vec2::UNIT_X;
                    }
                    if let Some(limit) = max_angle_rad
                        && let Some(prev_idx) = i.checked_sub(1)
                        && let Some(&jprev) = joints.get(prev_idx)
                    {
                        let prev_dir = (ji - jprev).normalized();
                        let rel = prev_dir.cross(dir).atan2(prev_dir.dot(dir));
                        if rel.abs() > limit {
                            dir = prev_dir.rotate(rel.clamp(-limit, limit));
                        }
                    }
                    if let Some(slot) = joints.get_mut(i + 1) {
                        *slot = ji + dir * len;
                    }
                }
            }
        }
    }

    // Apply solved joint angles to skeleton hierarchy with `mix`
    for (&b, pair) in c.bones.iter().zip(joints.windows(2)) {
        let [j0, j1] = *pair else { continue };
        let seg = j1 - j0;
        if seg.length_sq() < 1e-10 {
            continue;
        }
        let desired_world_deg = seg.angle() * RAD_TO_DEG;
        if let Some(bp) = pose.bones.get_mut(b) {
            let cur_world_deg = bp.world.world_rotation_x_deg();
            let delta = shortest_angle_delta_deg(cur_world_deg, desired_world_deg) * mix;
            bp.rotation = wrap_angle_deg(bp.rotation + delta);
        }
        pose.update_subtree_world_transforms(skel, b);
    }

    pose.bones
        .get(last_bone)
        .zip(skel.bones.get(last_bone))
        .map_or(0.0, |(bp, bd)| bp.world_tip(bd.length).distance(target_world))
}

/// Apply a Transform Constraint copying target TRS+shear onto constrained bones.
pub fn apply_transform_constraint(
    skel: &SkeletonData,
    pose: &mut SkeletonPose,
    c: &TransformConstraintData,
) {
    let Some(tb_snapshot) = pose.bones.get(c.target_bone).cloned() else {
        return;
    };
    let tw = tb_snapshot.world;
    let t_rot = tw.world_rotation_x_deg();
    let t_pos = tw.translation();
    let t_sx = tw.world_scale_x();
    let t_sy = tw.world_scale_y();
    let t_shear_y = tw.world_rotation_y_deg() - t_rot - 90.0;

    for &b_idx in &c.bones {
        if c.local {
            let Some(bp) = pose.bones.get_mut(b_idx) else {
                continue;
            };
            let tb = &tb_snapshot;
            if c.rotate_mix > 0.0 {
                let target_r = if c.relative {
                    bp.rotation + tb.rotation + c.offset_rotation
                } else {
                    tb.rotation + c.offset_rotation
                };
                bp.rotation = wrap_angle_deg(
                    bp.rotation + shortest_angle_delta_deg(bp.rotation, target_r) * c.rotate_mix,
                );
            }
            if c.translate_mix_x > 0.0 {
                let tx = if c.relative { bp.x + tb.x + c.offset_x } else { tb.x + c.offset_x };
                bp.x += (tx - bp.x) * c.translate_mix_x;
            }
            if c.translate_mix_y > 0.0 {
                let ty = if c.relative { bp.y + tb.y + c.offset_y } else { tb.y + c.offset_y };
                bp.y += (ty - bp.y) * c.translate_mix_y;
            }
            if c.scale_mix_x > 0.0 {
                let sx = tb.scale_x + c.offset_scale_x;
                bp.scale_x += (sx - bp.scale_x) * c.scale_mix_x;
            }
            if c.scale_mix_y > 0.0 {
                let sy = tb.scale_y + c.offset_scale_y;
                bp.scale_y += (sy - bp.scale_y) * c.scale_mix_y;
            }
            if c.shear_mix_y > 0.0 {
                let shy = tb.shear_y + c.offset_shear_y;
                bp.shear_y += (shy - bp.shear_y) * c.shear_mix_y;
            }
            pose.update_subtree_world_transforms(skel, b_idx);
        } else {
            // World-space constraint
            if c.translate_mix_x > 0.0 || c.translate_mix_y > 0.0 {
                let cur_pos = match pose.bones.get(b_idx) {
                    Some(bp) => bp.world_origin(),
                    None => continue,
                };
                let desired_world = Vec2::new(
                    cur_pos.x + (t_pos.x + c.offset_x - cur_pos.x) * c.translate_mix_x,
                    cur_pos.y + (t_pos.y + c.offset_y - cur_pos.y) * c.translate_mix_y,
                );
                let local_pos = match skel.bones.get(b_idx).and_then(|b| b.parent) {
                    Some(p) => pose
                        .bones
                        .get(p)
                        .map_or(desired_world, |pp| pp.world_to_local(desired_world)),
                    None => desired_world,
                };
                if let Some(bp) = pose.bones.get_mut(b_idx) {
                    bp.x = local_pos.x;
                    bp.y = local_pos.y;
                }
                pose.update_subtree_world_transforms(skel, b_idx);
            }
            if c.rotate_mix > 0.0 {
                if let Some(bp) = pose.bones.get_mut(b_idx) {
                    let cur_rot = bp.world.world_rotation_x_deg();
                    let target_r = if c.relative {
                        cur_rot + t_rot + c.offset_rotation
                    } else {
                        t_rot + c.offset_rotation
                    };
                    let delta = shortest_angle_delta_deg(cur_rot, target_r) * c.rotate_mix;
                    bp.rotation = wrap_angle_deg(bp.rotation + delta);
                }
                pose.update_subtree_world_transforms(skel, b_idx);
            }
            if c.scale_mix_x > 0.0 {
                if let Some(bp) = pose.bones.get_mut(b_idx) {
                    let cur_sx = bp.world.world_scale_x().max(1e-5);
                    let target_sx = (t_sx + c.offset_scale_x).max(1e-5);
                    bp.scale_x *= 1.0 + (target_sx / cur_sx - 1.0) * c.scale_mix_x;
                }
                pose.update_subtree_world_transforms(skel, b_idx);
            }
            if c.scale_mix_y > 0.0 {
                if let Some(bp) = pose.bones.get_mut(b_idx) {
                    let cur_sy = bp.world.world_scale_y().max(1e-5);
                    let target_sy = (t_sy + c.offset_scale_y).max(1e-5);
                    bp.scale_y *= 1.0 + (target_sy / cur_sy - 1.0) * c.scale_mix_y;
                }
                pose.update_subtree_world_transforms(skel, b_idx);
            }
            if c.shear_mix_y > 0.0 {
                if let Some(bp) = pose.bones.get_mut(b_idx) {
                    bp.shear_y += (t_shear_y + c.offset_shear_y - bp.shear_y) * c.shear_mix_y;
                }
                pose.update_subtree_world_transforms(skel, b_idx);
            }
        }
    }
}

/// Evaluate a cubic Bézier curve segment `(p0, p1, p2, p3)` at `t in [0, 1]`.
#[inline]
pub fn eval_cubic_bezier_2d(p0: Vec2, p1: Vec2, p2: Vec2, p3: Vec2, t: f32) -> (Vec2, Vec2) {
    let u = 1.0 - t;
    let uu = u * u;
    let tt = t * t;
    let pos = p0 * (uu * u) + p1 * (3.0 * uu * t) + p2 * (3.0 * u * tt) + p3 * (tt * t);
    let tan = (p1 - p0) * (3.0 * uu) + (p2 - p1) * (6.0 * u * t) + (p3 - p2) * (3.0 * tt);
    (pos, tan)
}

/// Sample a `PathAttachment` in world space using an arc-length LUT.
pub struct PathSampler {
    samples: Vec<(f32, Vec2, Vec2)>, // (cum_dist, pos, unit_tangent)
    pub total_length: f32,
    pub closed: bool,
}

impl PathSampler {
    pub fn build(path: &PathAttachment, slot_world: crate::math::Affine2D, steps_per_seg: usize) -> Self {
        let knots = path.vertices.len() / 3;
        if knots < 2 {
            return Self {
                samples: Vec::new(),
                total_length: 0.0,
                closed: path.closed,
            };
        }
        let seg_count = if path.closed { knots } else { knots - 1 };
        let steps = steps_per_seg.max(4);
        let mut samples = Vec::with_capacity(seg_count * steps + 1);
        let mut cum = 0.0f32;
        let mut prev_pos = Vec2::ZERO;

        for seg in 0..seg_count {
            let next_knot = (seg + 1) % knots;
            let (Some(&v0), Some(&v1), Some(&v2), Some(&v3)) = (
                path.vertices.get(seg * 3 + 1),
                path.vertices.get(seg * 3 + 2),
                path.vertices.get(next_knot * 3),
                path.vertices.get(next_knot * 3 + 1),
            ) else {
                continue;
            };
            let p0 = slot_world.transform_point(v0);
            let p1 = slot_world.transform_point(v1);
            let p2 = slot_world.transform_point(v2);
            let p3 = slot_world.transform_point(v3);

            let start_s = if seg == 0 { 0 } else { 1 };
            for s in start_s..=steps {
                let t = s as f32 / steps as f32;
                let (pos, tan) = eval_cubic_bezier_2d(p0, p1, p2, p3, t);
                if !samples.is_empty() {
                    cum += pos.distance(prev_pos);
                }
                let unit_tan = if tan.length_sq() > 1e-10 {
                    tan.normalized()
                } else {
                    (pos - prev_pos).normalized()
                };
                samples.push((cum, pos, unit_tan));
                prev_pos = pos;
            }
        }
        Self {
            samples,
            total_length: cum,
            closed: path.closed,
        }
    }

    /// Sample `(world_position, tangent_angle_rad)` at arc-length `dist`.
    pub fn sample_at_distance(&self, mut dist: f32) -> (Vec2, f32) {
        let Some(&first) = self.samples.first() else {
            return (Vec2::ZERO, 0.0);
        };
        if self.total_length <= 1e-6 || self.samples.len() < 2 {
            return (first.1, first.2.angle());
        }
        if self.closed {
            dist = dist.rem_euclid(self.total_length);
        } else {
            dist = dist.clamp(0.0, self.total_length);
        }
        let idx = self
            .samples
            .partition_point(|&(d, _, _)| d < dist)
            .clamp(1, self.samples.len() - 1);
        let (Some(&(d0, p0, t0)), Some(&(d1, p1, t1))) =
            (self.samples.get(idx - 1), self.samples.get(idx))
        else {
            return (first.1, first.2.angle());
        };
        let span = (d1 - d0).max(1e-6);
        let f = ((dist - d0) / span).clamp(0.0, 1.0);
        let pos = p0.lerp(p1, f);
        let tan = t0.lerp(t1, f);
        let angle = if tan.length_sq() > 1e-8 {
            tan.angle()
        } else {
            (p1 - p0).angle()
        };
        (pos, angle)
    }
}

/// Apply a Path Constraint moving and orienting a chain of bones along a `PathAttachment`.
pub fn apply_path_constraint(
    skel: &SkeletonData,
    pose: &mut SkeletonPose,
    c: &PathConstraintData,
) {
    let Some(slot_idx) = skel.find_slot(&c.target_slot) else {
        return;
    };
    let Some(att_name) = pose.slots.get(slot_idx).and_then(|s| s.attachment.clone()) else {
        return;
    };
    let Some(Attachment::Path(path)) =
        skel.get_attachment(pose.active_skin.as_deref(), &c.target_slot, &att_name)
    else {
        return;
    };

    let Some(slot_world) = skel
        .slots
        .get(slot_idx)
        .and_then(|s| pose.bones.get(s.bone_index))
        .map(|b| b.world)
    else {
        return;
    };
    let sampler = PathSampler::build(path, slot_world, 24);
    if sampler.total_length <= 1e-5 {
        return;
    }

    let mut dist = match c.position_mode {
        PositionMode::Fixed => c.position,
        PositionMode::Percent => c.position * sampler.total_length,
    };

    for (i, &b_idx) in c.bones.iter().enumerate() {
        let len = skel
            .bones
            .get(b_idx)
            .zip(pose.bones.get(b_idx))
            .map_or(0.0, |(bd, bp)| bd.length * bp.world.world_scale_x());
        let (p0, tan_rad) = sampler.sample_at_distance(dist);

        // Translate bone origin onto path
        if c.mix_x > 0.0 || c.mix_y > 0.0 {
            let cur = match pose.bones.get(b_idx) {
                Some(bp) => bp.world_origin(),
                None => continue,
            };
            let desired_world = Vec2::new(
                cur.x + (p0.x - cur.x) * c.mix_x,
                cur.y + (p0.y - cur.y) * c.mix_y,
            );
            let local_pos = match skel.bones.get(b_idx).and_then(|b| b.parent) {
                Some(p) => pose
                    .bones
                    .get(p)
                    .map_or(desired_world, |pp| pp.world_to_local(desired_world)),
                None => desired_world,
            };
            if let Some(bp) = pose.bones.get_mut(b_idx) {
                bp.x = local_pos.x;
                bp.y = local_pos.y;
            }
            pose.update_subtree_world_transforms(skel, b_idx);
        }

        // Orient bone along path tangent or chord
        if c.mix_rotate > 0.0 {
            let desired_angle_rad = match c.rotate_mode {
                RotateMode::Tangent => tan_rad,
                RotateMode::Chain | RotateMode::ChainScale => {
                    let (p1, _) = sampler.sample_at_distance(dist + len.max(1.0));
                    let chord = p1 - p0;
                    if c.rotate_mode == RotateMode::ChainScale
                        && len > 1e-4
                        && let Some(bp) = pose.bones.get_mut(b_idx)
                    {
                        let ratio = chord.length() / len;
                        bp.scale_x *= 1.0 + (ratio - 1.0) * c.mix_rotate;
                    }
                    if chord.length_sq() > 1e-8 {
                        chord.angle()
                    } else {
                        tan_rad
                    }
                }
            };
            let desired_deg = desired_angle_rad * RAD_TO_DEG + c.offset_rotation;
            if let Some(bp) = pose.bones.get_mut(b_idx) {
                let cur_deg = bp.world.world_rotation_x_deg();
                let delta = shortest_angle_delta_deg(cur_deg, desired_deg) * c.mix_rotate;
                bp.rotation = wrap_angle_deg(bp.rotation + delta);
            }
            pose.update_subtree_world_transforms(skel, b_idx);
        }

        // Advance distance along path for next bone
        if i + 1 < c.bones.len() {
            let step = match c.spacing_mode {
                SpacingMode::Length => len + c.spacing,
                SpacingMode::Fixed => c.spacing,
                SpacingMode::Percent => c.spacing * sampler.total_length,
            };
            dist += step;
        }
    }
}

/// Ordered collection of kinematic & native Spine 4.2 physics constraints belonging to a rig.
#[derive(Debug, Clone, Default)]
pub struct ConstraintRig {
    pub ik: Vec<IkConstraintData>,
    pub fabrik: Vec<FabrikConstraintData>,
    pub transform: Vec<TransformConstraintData>,
    pub path: Vec<PathConstraintData>,
    /// Native Spine 4.2 `PhysicsConstraintData` definitions (all 14 Spine 4.2 fields).
    pub physics: Vec<PhysicsConstraintData>,
}

impl ConstraintRig {
    /// Evaluate all constraints in ascending `order` sequence.
    pub fn apply_all(&self, skel: &SkeletonData, pose: &mut SkeletonPose) {
        enum Entry {
            Ik(usize),
            Fabrik(usize),
            Transform(usize),
            Path(usize),
        }
        let mut ordered: Vec<(i32, Entry)> = Vec::new();
        for (i, c) in self.ik.iter().enumerate() {
            ordered.push((c.order, Entry::Ik(i)));
        }
        for (i, c) in self.fabrik.iter().enumerate() {
            ordered.push((c.order, Entry::Fabrik(i)));
        }
        for (i, c) in self.transform.iter().enumerate() {
            ordered.push((c.order, Entry::Transform(i)));
        }
        for (i, c) in self.path.iter().enumerate() {
            ordered.push((c.order, Entry::Path(i)));
        }
        crate::math::compact_sort_stable_by(&mut ordered, |a, b| a.0.cmp(&b.0));

        for (_, entry) in ordered {
            match entry {
                Entry::Ik(i) => {
                    if let Some(c) = self.ik.get(i)
                        && let Some(tb) = pose.bones.get(c.target_bone)
                    {
                        solve_ik_2bone(skel, pose, c, tb.world_origin());
                    }
                }
                Entry::Fabrik(i) => {
                    if let Some(c) = self.fabrik.get(i)
                        && let Some(tb) = pose.bones.get(c.target_bone)
                    {
                        solve_fabrik(skel, pose, c, tb.world_origin());
                    }
                }
                Entry::Transform(i) => {
                    if let Some(c) = self.transform.get(i) {
                        apply_transform_constraint(skel, pose, c);
                    }
                }
                Entry::Path(i) => {
                    if let Some(c) = self.path.get(i) {
                        apply_path_constraint(skel, pose, c);
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::skeleton::{BoneData, SlotData};

    #[test]
    fn analytic_two_bone_ik_converges_under_1e4() {
        let mut skel = SkeletonData::new("arm");
        let root = skel.add_bone(BoneData::new("root", None));
        let upper = skel.add_bone(BoneData::new("upper", Some(root)).with_length(60.0));
        let lower = skel.add_bone(
            BoneData::new("lower", Some(upper))
                .with_pos(60.0, 0.0)
                .with_length(50.0),
        );
        let target = skel.add_bone(BoneData::new("target", Some(root)).with_pos(70.0, 45.0));
        skel.compute_bind_poses();

        for &bend_pos in &[true, false] {
            let mut pose = SkeletonPose::from_data(&skel);
            pose.update_world_transforms(&skel);
            let ik = IkConstraintData::two_bone("arm_ik", upper, lower, target, bend_pos);
            let target_pos = pose.bones[target].world_origin();
            solve_ik_2bone(&skel, &mut pose, &ik, target_pos);

            let tip = pose.bones[lower].world_tip(skel.bones[lower].length);
            let err = tip.distance(target_pos);
            assert!(
                err < 1e-4,
                "2-Bone IK error must be < 1e-4, got {err} (bend_pos={bend_pos})"
            );
        }
    }

    #[test]
    fn fabrik_multi_bone_converges_under_1e4() {
        let mut skel = SkeletonData::new("tentacle");
        let root = skel.add_bone(BoneData::new("root", None));
        let mut chain = Vec::new();
        let mut parent = root;
        for i in 0..6 {
            let b = skel.add_bone(
                BoneData::new(format!("seg_{i}"), Some(parent))
                    .with_pos(if i == 0 { 0.0 } else { 25.0 }, 0.0)
                    .with_length(25.0),
            );
            chain.push(b);
            parent = b;
        }
        let target = skel.add_bone(BoneData::new("target", Some(root)).with_pos(85.0, 65.0));
        skel.compute_bind_poses();

        let mut pose = SkeletonPose::from_data(&skel);
        pose.update_world_transforms(&skel);

        let fabrik = FabrikConstraintData::new("tentacle_ik", chain.clone(), target);
        let target_pos = pose.bones[target].world_origin();
        let err = solve_fabrik(&skel, &mut pose, &fabrik, target_pos);
        assert!(err < 1e-4, "FABRIK 6-bone convergence error={err}");
    }

    #[test]
    fn transform_and_path_constraints_align_bones() {
        let mut skel = SkeletonData::new("path_rig");
        let root = skel.add_bone(BoneData::new("root", None));
        let b0 = skel.add_bone(BoneData::new("b0", Some(root)).with_length(20.0));
        let b1 = skel.add_bone(BoneData::new("b1", Some(root)).with_length(20.0));
        let target = skel.add_bone(
            BoneData::new("target", Some(root))
                .with_pos(30.0, 40.0)
                .with_rotation(35.0),
        );
        let follower = skel.add_bone(BoneData::new("follower", Some(root)));

        skel.add_slot(SlotData::new("ribbon_path", root));
        // Straight horizontal path from (0,0) to (100,0)
        let path = PathAttachment {
            name: "ribbon_path".to_string(),
            closed: false,
            constant_speed: true,
            vertices: vec![
                Vec2::new(-10.0, 0.0),
                Vec2::new(0.0, 0.0),
                Vec2::new(33.3, 0.0),
                Vec2::new(66.6, 0.0),
                Vec2::new(100.0, 0.0),
                Vec2::new(110.0, 0.0),
            ],
            lengths: vec![100.0],
        };
        skel.default_skin.insert("ribbon_path", Attachment::Path(path));
        skel.compute_bind_poses();

        let mut pose = SkeletonPose::from_data(&skel);
        pose.update_world_transforms(&skel);

        let mut rig = ConstraintRig::default();
        rig.transform
            .push(TransformConstraintData::new("follow", vec![follower], target));
        let mut pc = PathConstraintData::new("ribbon", vec![b0, b1], "ribbon_path");
        pc.position = 0.25; // 25 units along 100-unit line
        rig.path.push(pc);

        rig.apply_all(&skel, &mut pose);

        assert!(pose.bones[follower].world_origin().distance(Vec2::new(30.0, 40.0)) < 1e-4);
        assert!((pose.bones[follower].world.world_rotation_x_deg() - 35.0).abs() < 1e-3);
        assert!(pose.bones[b0].world_origin().distance(Vec2::new(25.0, 0.0)) < 1e-3);
        assert!(pose.bones[b1].world_origin().distance(Vec2::new(45.0, 0.0)) < 1e-3);
    }
}
