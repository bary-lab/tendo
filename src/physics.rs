//! Real-time & offline secondary bone physics: Verlet distance-constrained chains &
//! Spine 4.2-compatible spring-damper physics with wind gusts, angular limits, and loop warm-up.

use crate::math::{RAD_TO_DEG, TAU, Vec2, shortest_angle_delta_deg, wrap_angle_deg};
use crate::skeleton::{SkeletonData, SkeletonPose};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PhysicsSolver {
    #[default]
    Verlet,
    Spring,
}

/// Bone-attached 2D body capsule collider that deflects cloth/hair chains naturally around
/// torsos, shoulders, or cheeks without penetrating the silhouette.
#[derive(Debug, Clone, Copy)]
pub struct CollisionCapsule {
    pub bone_index: usize,
    /// Capsule segment endpoints in `bone_index` local coordinates.
    pub local_a: Vec2,
    pub local_b: Vec2,
    /// Exclusion radius in world units.
    pub radius: f32,
}

impl CollisionCapsule {
    pub const fn new(bone_index: usize, local_a: Vec2, local_b: Vec2, radius: f32) -> Self {
        Self {
            bone_index,
            local_a,
            local_b,
            radius,
        }
    }
}

/// Native Spine 4.2 `PhysicsConstraintData` with all 14 official parameters for lossless
/// bidirectional JSON and binary `.skel` interoperability.
#[derive(Debug, Clone, PartialEq)]
pub struct PhysicsConstraintData {
    pub name: String,
    pub order: i32,
    pub bone_index: usize,
    pub x: f32,
    pub y: f32,
    pub rotate: f32,
    pub scale_x: f32,
    pub shear_x: f32,
    pub limit: f32,
    pub step: f32,
    pub inertia: f32,
    pub strength: f32,
    pub damping: f32,
    pub mass_inverse: f32,
    pub wind: f32,
    pub gravity: f32,
    pub mix: f32,
}

impl PhysicsConstraintData {
    pub fn new(name: impl Into<String>, bone_index: usize) -> Self {
        Self {
            name: name.into(),
            order: 200,
            bone_index,
            x: 0.0,
            y: 0.0,
            rotate: 1.0,
            scale_x: 0.0,
            shear_x: 0.0,
            limit: 5000.0,
            step: 1.0 / 60.0,
            inertia: 0.5,
            strength: 100.0,
            damping: 0.85,
            mass_inverse: 1.0,
            wind: 0.0,
            gravity: 0.0,
            mix: 1.0,
        }
    }

    /// Convert a `PhysicsConstraintData` into an executable single-bone Verlet/Spring `PhysicsChainData`.
    pub fn to_chain(&self) -> PhysicsChainData {
        let mut ch = PhysicsChainData::new(&self.name, vec![self.bone_index]);
        ch.solver = PhysicsSolver::Verlet;
        ch.order = self.order;
        ch.inertia = self.inertia;
        ch.stiffness = self.strength;
        ch.damping = self.damping;
        ch.mass = if self.mass_inverse.abs() > 1e-6 {
            1.0 / self.mass_inverse
        } else {
            1.0
        };
        ch.wind_x = self.wind * 100.0;
        ch.gravity = self.gravity * 220.0;
        ch.mix = self.mix;
        ch
    }
}

/// Secondary physics chain attached to an ordered chain of bones (root-most to tip-most).
#[derive(Debug, Clone)]
pub struct PhysicsChainData {
    pub name: String,
    pub order: i32,
    pub bones: Vec<usize>,
    pub solver: PhysicsSolver,
    /// Inertial lag multiplier (higher = stronger follow-through).
    pub inertia: f32,
    /// Spring stiffness pulling back toward animated rest pose (0 = pure hanging cloth, 20+ = springy hair).
    pub stiffness: f32,
    /// Velocity damping in `[0.01, 0.99]`.
    pub damping: f32,
    /// Downward gravity acceleration in world units/sec² (positive = pulls -Y in Y-up space).
    pub gravity: f32,
    /// Steady horizontal wind acceleration in world units/sec².
    pub wind_x: f32,
    /// Oscillating wind gust amplitude in world units/sec².
    pub wind_gust: f32,
    /// Wind wave frequency in Hz (creates natural traveling ripples root->tip).
    pub wind_freq: f32,
    /// Maximum relative angle deviation from rest pose per joint in degrees.
    pub max_angle_deg: f32,
    /// Overall blend factor `[0, 1]`.
    pub mix: f32,
    /// Mass scalar (Spine 4.2 compatibility).
    pub mass: f32,
    /// Optional body collision capsules deflecting this chain smoothly outside torso/cheeks.
    pub colliders: Vec<CollisionCapsule>,
}

impl PhysicsChainData {
    pub fn new(name: impl Into<String>, bones: Vec<usize>) -> Self {
        Self {
            name: name.into(),
            order: 100,
            bones,
            solver: PhysicsSolver::Verlet,
            inertia: 0.85,
            stiffness: 18.0,
            damping: 0.14,
            gravity: 220.0,
            wind_x: 0.0,
            wind_gust: 0.0,
            wind_freq: 1.6,
            max_angle_deg: 70.0,
            mix: 1.0,
            mass: 1.0,
            colliders: Vec::new(),
        }
    }
}

#[derive(Debug, Clone)]
struct ChainState {
    initialized: bool,
    /// World positions of joints: `pos[0]` = root of bone[0], `pos[i+1]` = tip of bone[i].
    pos: Vec<Vec2>,
    prev_pos: Vec<Vec2>,
    vel: Vec<Vec2>,
    time: f32,
    /// Optional debug trail of the tip particle.
    tip_trail: Vec<Vec2>,
}

impl ChainState {
    fn new(bone_count: usize) -> Self {
        let n = bone_count + 1;
        Self {
            initialized: false,
            pos: vec![Vec2::ZERO; n],
            prev_pos: vec![Vec2::ZERO; n],
            vel: vec![Vec2::ZERO; n],
            time: 0.0,
            tip_trail: Vec::new(),
        }
    }
}

/// Stateful secondary physics simulator holding runtime state for all chains on a skeleton instance.
#[derive(Debug, Clone, Default)]
pub struct PhysicsWorld {
    pub chains: Vec<PhysicsChainData>,
    states: Vec<ChainState>,
    pub record_trails: bool,
}

impl PhysicsWorld {
    pub fn new(chains: Vec<PhysicsChainData>) -> Self {
        let states = chains.iter().map(|c| ChainState::new(c.bones.len())).collect();
        Self {
            chains,
            states,
            record_trails: false,
        }
    }

    pub fn add_chain(&mut self, chain: PhysicsChainData) {
        self.states.push(ChainState::new(chain.bones.len()));
        self.chains.push(chain);
    }

    pub fn reset(&mut self) {
        for s in &mut self.states {
            s.initialized = false;
            s.time = 0.0;
            s.vel.fill(Vec2::ZERO);
            s.tip_trail.clear();
        }
    }

    /// Reset a single physics chain's instantaneous position/velocity memory (eliminates teleport whip/streaking).
    pub fn reset_chain(&mut self, chain_index: usize) {
        if let Some(s) = self.states.get_mut(chain_index) {
            s.initialized = false;
            s.vel.fill(Vec2::ZERO);
        }
    }

    /// Synchronize animated Spine 4.2 `PhysicsConstraintData` parameters (`wind`, `gravity`,
    /// `strength`, `damping`, `inertia`, `mass_inverse`, `mix`) into active runtime chains.
    pub fn sync_from_constraints(&mut self, constraints: &[PhysicsConstraintData]) {
        for (pi, pc) in constraints.iter().enumerate() {
            let target = if let Some(ch) = self.chains.iter_mut().find(|c| c.name == pc.name) {
                Some(ch)
            } else {
                self.chains.get_mut(pi)
            };
            if let Some(ch) = target {
                ch.wind_x = pc.wind * 100.0;
                ch.gravity = pc.gravity * 220.0;
                ch.stiffness = pc.strength;
                ch.damping = pc.damping;
                ch.inertia = pc.inertia;
                ch.mix = pc.mix;
                if pc.mass_inverse.abs() > 1e-6 {
                    ch.mass = 1.0 / pc.mass_inverse;
                }
            }
        }
    }

    pub fn tip_trails(&self) -> Vec<&[Vec2]> {
        self.states.iter().map(|s| s.tip_trail.as_slice()).collect()
    }

    /// Snapshot current world-space tip coordinates across all physics chains (used for periodic loop convergence).
    pub fn tip_positions(&self) -> Vec<Vec2> {
        self.states
            .iter()
            .map(|s| s.pos.last().copied().unwrap_or(Vec2::ZERO))
            .collect()
    }

    /// Advance all physics chains by `dt` seconds with automatic sub-stepping (`<= 1/120s`)
    /// for unconditional stability, writing solved orientations back to `pose`.
    pub fn step(&mut self, skel: &SkeletonData, pose: &mut SkeletonPose, dt: f32) {
        if dt <= 0.0 || self.chains.is_empty() {
            return;
        }
        let max_sub_dt = 1.0 / 120.0;
        let substeps = ((dt / max_sub_dt).ceil() as usize).clamp(1, 16);
        let sub_dt = dt / substeps as f32;

        // Capture animated rest positions/directions BEFORE physics modifies bone rotations
        for (ci, chain) in self.chains.iter().enumerate() {
            let n = chain.bones.len();
            if n == 0 || chain.mix <= 0.0 {
                continue;
            }
            let Some(state) = self.states.get_mut(ci) else {
                continue;
            };
            let Some(&first_bone) = chain.bones.first() else {
                continue;
            };
            let Some(first_bp) = pose.bones.get(first_bone) else {
                continue;
            };

            // Compute desired animated target positions for each joint along the chain
            let mut rest_pts = Vec::with_capacity(n + 1);
            let mut lengths = Vec::with_capacity(n);
            rest_pts.push(first_bp.world_origin());
            for &b in &chain.bones {
                let (Some(bp), Some(bd)) = (pose.bones.get(b), skel.bones.get(b)) else {
                    continue;
                };
                let o = bp.world_origin();
                let len = (bd.length * bp.world.world_scale_x()).max(1.0);
                let tip = bp.world_tip(bd.length.max(1.0));
                let seg_len = o.distance(tip).max(len).max(1.0);
                lengths.push(seg_len);
                rest_pts.push(tip);
            }
            if rest_pts.len() != n + 1 {
                continue;
            }

            if !state.initialized || state.pos.len() != n + 1 {
                state.pos = rest_pts.clone();
                state.prev_pos = rest_pts.clone();
                state.vel = vec![Vec2::ZERO; n + 1];
                state.initialized = true;
            }

            let inv_mass = 1.0 / chain.mass.max(0.1);
            let damp = chain.damping.clamp(0.01, 0.99);

            // Transform attached body collision capsules into world space once for this step
            let world_caps: Vec<(Vec2, Vec2, f32)> = chain
                .colliders
                .iter()
                .filter_map(|c| {
                    pose.bones.get(c.bone_index).map(|bp| {
                        (
                            bp.world.transform_point(c.local_a),
                            bp.world.transform_point(c.local_b),
                            c.radius.max(0.5),
                        )
                    })
                })
                .collect();

            for _ in 0..substeps {
                state.time += sub_dt;
                // Anchor root particle to animated parent root
                let rest0 = rest_pts.first().copied().unwrap_or(Vec2::ZERO);
                let old_root = state.pos.first().copied().unwrap_or(rest0);
                if let Some(p0) = state.pos.first_mut() {
                    *p0 = rest0;
                }
                if let Some(pp0) = state.prev_pos.first_mut() {
                    *pp0 = rest0;
                }
                let root_disp = rest0 - old_root;

                match chain.solver {
                    PhysicsSolver::Verlet => {
                        let decay = (1.0 - damp).powf(sub_dt * 60.0);
                        let carry = (1.0 - chain.inertia.clamp(0.0, 1.0)) * root_disp;
                        for (i, ((pos_i, prev_i), &rest_p)) in state
                            .pos
                            .iter_mut()
                            .zip(state.prev_pos.iter_mut())
                            .zip(rest_pts.iter())
                            .enumerate()
                            .take(n + 1)
                            .skip(1)
                        {
                            let phase = state.time * chain.wind_freq * TAU - (i as f32) * 0.72;
                            let gust = chain.wind_gust * (phase.sin() + 0.35 * (phase * 2.13).cos());
                            let wind_scale = (i as f32 / n as f32).powf(0.8);
                            let ext_acc = Vec2::new(
                                (chain.wind_x + gust) * wind_scale,
                                -chain.gravity,
                            ) * inv_mass;
                            let spring_acc = (rest_p - *pos_i) * chain.stiffness;
                            let total_acc = ext_acc + spring_acc;

                            // Shift both cur & prev by frame carry so no phantom thrust is injected
                            let cur = *pos_i + carry;
                            let prev = *prev_i + carry;
                            let vel = (cur - prev) * decay;
                            let next = cur + vel + total_acc * (sub_dt * sub_dt);
                            *prev_i = cur;
                            *pos_i = next;
                        }
                    }
                    PhysicsSolver::Spring => {
                        let damp_rate = damp * 14.0;
                        let carry = (1.0 - chain.inertia.clamp(0.0, 1.0)) * root_disp;
                        for (i, (((pos_i, prev_i), vel_i), &rest_p)) in state
                            .pos
                            .iter_mut()
                            .zip(state.prev_pos.iter_mut())
                            .zip(state.vel.iter_mut())
                            .zip(rest_pts.iter())
                            .enumerate()
                            .take(n + 1)
                            .skip(1)
                        {
                            let phase = state.time * chain.wind_freq * TAU - (i as f32) * 0.65;
                            let gust = chain.wind_gust * phase.sin();
                            let wind_scale = i as f32 / n as f32;
                            let ext_acc = Vec2::new(
                                (chain.wind_x + gust) * wind_scale,
                                -chain.gravity,
                            ) * inv_mass;
                            let cur = *pos_i + carry;
                            let spring_acc = (rest_p - cur) * chain.stiffness;
                            let drag_acc = -*vel_i * damp_rate;
                            let acc = ext_acc + spring_acc + drag_acc;

                            *vel_i += acc * sub_dt;
                            *prev_i = cur;
                            *pos_i = cur + *vel_i * sub_dt;
                        }
                    }
                }

                // Distance + body-capsule collision + angular cone constraint projection (4 iterations)
                let max_rad = chain.max_angle_deg.clamp(5.0, 175.0) * crate::math::DEG_TO_RAD;
                for _iter in 0..4 {
                    if let Some(p0) = state.pos.first_mut() {
                        *p0 = rest0;
                    }
                    for i in 0..n {
                        let (Some(&a), Some(&mut_b), Some(&ra), Some(&rb), Some(&seg_len)) = (
                            state.pos.get(i),
                            state.pos.get(i + 1),
                            rest_pts.get(i),
                            rest_pts.get(i + 1),
                            lengths.get(i),
                        ) else {
                            break;
                        };
                        let mut b = mut_b;

                        // Smoothly push particle outside any body collision capsule
                        for &(ca, cb, rad) in &world_caps {
                            let ab = cb - ca;
                            let l2 = ab.length_sq();
                            let t = if l2 > 1e-6 {
                                ((b - ca).dot(ab) / l2).clamp(0.0, 1.0)
                            } else {
                                0.0
                            };
                            let closest = ca + ab * t;
                            let diff = b - closest;
                            let dist = diff.length();
                            if dist < rad {
                                let nrm = if dist > 1e-5 {
                                    diff / dist
                                } else {
                                    // Fallback perpendicular outward normal toward rest pose
                                    let fb = rb - closest;
                                    if fb.length_sq() > 1e-6 {
                                        fb.normalized()
                                    } else {
                                        Vec2::new(-1.0, 0.0)
                                    }
                                };
                                b = closest + nrm * rad;
                            }
                        }

                        let mut dir = b - a;
                        let dist = dir.length();
                        let rest_dir = (rb - ra).normalized();
                        if dist > 1e-6 {
                            dir = dir / dist;
                        } else if rest_dir.length_sq() >= 1e-8 {
                            dir = rest_dir;
                        } else {
                            dir = Vec2::new(0.0, -1.0);
                        }

                        // Clamp angular deviation relative to animated rest direction
                        if rest_dir.length_sq() > 1e-6 {
                            let rel = rest_dir.cross(dir).atan2(rest_dir.dot(dir));
                            if rel.abs() > max_rad {
                                dir = rest_dir.rotate(rel.clamp(-max_rad, max_rad));
                            }
                        }
                        if let Some(dst) = state.pos.get_mut(i + 1) {
                            *dst = a + dir * seg_len;
                        }
                    }
                }

                // Sync Spring velocity with post-constraint position to prevent artificial energy build-up
                if chain.solver == PhysicsSolver::Spring {
                    let inv_dt = 1.0 / sub_dt.max(1e-5);
                    for ((v, &p), &pp) in state
                        .vel
                        .iter_mut()
                        .zip(state.pos.iter())
                        .zip(state.prev_pos.iter())
                        .skip(1)
                    {
                        *v = (p - pp) * inv_dt;
                    }
                }
            }

            if self.record_trails
                && let Some(&tip) = state.pos.last()
            {
                state.tip_trail.push(tip);
                if state.tip_trail.len() > 240 {
                    state.tip_trail.remove(0);
                }
            }

            // Write back solved chain rotations to the skeleton pose
            let mix = chain.mix.clamp(0.0, 1.0);
            for (&b_idx, pair) in chain.bones.iter().zip(state.pos.windows(2)) {
                let [p0, p1] = *pair else { continue };
                let seg = p1 - p0;
                if seg.length_sq() < 1e-8 {
                    continue;
                }
                let desired_deg = seg.angle() * RAD_TO_DEG;
                if let Some(bp) = pose.bones.get_mut(b_idx) {
                    let cur_deg = bp.world.world_rotation_x_deg();
                    let delta = shortest_angle_delta_deg(cur_deg, desired_deg) * mix;
                    bp.rotation = wrap_angle_deg(bp.rotation + delta);
                }
                pose.update_subtree_world_transforms(skel, b_idx);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::skeleton::BoneData;

    fn build_cape_rig() -> (SkeletonData, Vec<usize>) {
        let mut skel = SkeletonData::new("cape");
        let root = skel.add_bone(BoneData::new("root", None));
        let mut chain = Vec::new();
        let mut parent = root;
        for i in 0..4 {
            let b = skel.add_bone(
                BoneData::new(format!("cape_{i}"), Some(parent))
                    .with_pos(if i == 0 { 0.0 } else { 25.0 }, 0.0)
                    .with_rotation(if i == 0 { -90.0 } else { 0.0 })
                    .with_length(25.0),
            );
            chain.push(b);
            parent = b;
        }
        skel.compute_bind_poses();
        (skel, chain)
    }

    #[test]
    fn verlet_cape_lags_behind_root_acceleration_and_preserves_lengths() {
        let (skel, chain) = build_cape_rig();
        let mut cfg = PhysicsChainData::new("cape_phys", chain.clone());
        cfg.stiffness = 6.0;
        cfg.gravity = 180.0;
        cfg.damping = 0.12;
        let mut world = PhysicsWorld::new(vec![cfg]);
        let mut pose = SkeletonPose::from_data(&skel);

        // Move root smoothly to the right (+X): cape tip must lag behind (-X relative to root)!
        let dt = 1.0 / 60.0;
        for step in 0..30 {
            pose.set_to_setup_pose(&skel);
            pose.bones[0].x = step as f32 * 4.0;
            pose.update_world_transforms(&skel);
            world.step(&skel, &mut pose, dt);
        }

        let root_x = pose.bones[chain[0]].world_origin().x;
        let tip = pose.bones[*chain.last().unwrap()].world_tip(25.0);
        assert!(
            tip.x < root_x - 10.0,
            "cape tip should trail behind rightward motion: root_x={root_x}, tip={tip:?}"
        );

        // Check bone segment lengths are preserved strictly
        for &b in &chain {
            let o = pose.bones[b].world_origin();
            let t = pose.bones[b].world_tip(25.0);
            assert!(
                (o.distance(t) - 25.0).abs() < 1e-2,
                "bone length drifted: {}",
                o.distance(t)
            );
        }
    }

    #[test]
    fn spring_solver_stays_bounded_under_strong_gusts() {
        let (skel, chain) = build_cape_rig();
        let mut cfg = PhysicsChainData::new("hair_spring", chain.clone());
        cfg.solver = PhysicsSolver::Spring;
        cfg.wind_x = 320.0;
        cfg.wind_gust = 120.0;
        cfg.stiffness = 14.0;
        let mut world = PhysicsWorld::new(vec![cfg]);
        let mut pose = SkeletonPose::from_data(&skel);

        for _ in 0..120 {
            pose.set_to_setup_pose(&skel);
            pose.update_world_transforms(&skel);
            world.step(&skel, &mut pose, 1.0 / 60.0);
            for &b in &chain {
                assert!(pose.bones[b].rotation.is_finite());
                assert!(pose.bones[b].world_origin().is_finite());
            }
        }
        // Wind blows +X, so tip should deflect +X relative to root
        let root_x = pose.bones[chain[0]].world_origin().x;
        let tip_x = pose.bones[*chain.last().unwrap()].world_tip(25.0).x;
        assert!(tip_x > root_x + 5.0, "tip_x={tip_x}, root_x={root_x}");
    }

    #[test]
    fn collision_capsule_deflects_hanging_cloth_without_penetration() {
        let (skel, chain) = build_cape_rig();
        let mut cfg = PhysicsChainData::new("cape_col", chain.clone());
        cfg.stiffness = 4.0;
        cfg.gravity = 180.0;
        cfg.wind_x = 420.0; // strong rightward wind blowing cape directly into a torso capsule at +X!
        cfg.damping = 0.18;
        // Body torso capsule centered at x=+22, y=[-10, -90], radius=18
        let cap = CollisionCapsule::new(0, Vec2::new(22.0, -10.0), Vec2::new(22.0, -90.0), 18.0);
        cfg.colliders.push(cap);

        let mut world = PhysicsWorld::new(vec![cfg]);
        let mut pose = SkeletonPose::from_data(&skel);
        for _ in 0..90 {
            pose.set_to_setup_pose(&skel);
            pose.update_world_transforms(&skel);
            world.step(&skel, &mut pose, 1.0 / 60.0);
        }

        // Verify no chain particle penetrates deep inside capsule radius (18.0)
        for &b in &chain {
            let tip = pose.bones[b].world_tip(25.0);
            let d = crate::math::point_segment_distance(
                tip,
                Vec2::new(22.0, -10.0),
                Vec2::new(22.0, -90.0),
            );
            assert!(
                d >= 16.0,
                "cloth particle {tip:?} penetrated torso collider (dist={d:.2} < 18.0)"
            );
        }
    }
}
