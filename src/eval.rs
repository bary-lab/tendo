//! Automated animation quality diagnostics & self-healing (`eval --autofix`).
//!
//! Detects and fixes 6 core 2D rigging & animation production defects:
//! 1. Mesh triangle inversion / hull self-intersection
//! 2. Skinning tearing / pinching (edge length stretch/collapse ratio) & unnormalized weights
//! 3. Extreme bone hyper-stretching / scale collapse
//! 4. Loop seam discontinuities (frame 0 vs frame N pop)
//! 5. Texture UV out-of-bounds & insufficient atlas anti-bleed padding
//! 6. Secondary physics instability / under-damped oscillation

use crate::animation::{
    AnimationState, Curve, RigAsset, ScalarKeyframe, TrackEntry, Vec2Keyframe, sample_scalar,
    sample_vec2,
};
use crate::atlas::TextureAtlas;
use crate::json::JsonValue;
use crate::math::{orient2d, segments_properly_intersect, shortest_angle_delta_deg};
use crate::skeleton::{Attachment, SkinningMode};
use crate::skinning::{deform_mesh_vertices, smooth_mesh_weights};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Severity {
    Warning,
    Error,
}

impl Severity {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Warning => "warning",
            Self::Error => "error",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IssueKind {
    MeshFlipOrSelfIntersect,
    SkinningTear,
    BoneHyperStretch,
    LoopSeamPop,
    AngularVelocitySpike,
    TextureBleedOrUvOob,
    PhysicsUnstable,
}

impl IssueKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::MeshFlipOrSelfIntersect => "mesh_flip_or_self_intersect",
            Self::SkinningTear => "skinning_tear",
            Self::BoneHyperStretch => "bone_hyper_stretch",
            Self::LoopSeamPop => "loop_seam_pop",
            Self::AngularVelocitySpike => "angular_velocity_spike",
            Self::TextureBleedOrUvOob => "texture_bleed_or_uv_oob",
            Self::PhysicsUnstable => "physics_unstable",
        }
    }
}

/// Detected loop seam discontinuity between `t = 0` and `t = duration` on a looped clip.
#[derive(Debug, Clone)]
pub struct LoopSeamIssue {
    pub animation: String,
    pub bone: String,
    pub pos_delta_px: f32,
    pub rot_delta_deg: f32,
}

/// Detected high angular velocity / IK knee-flip spike (`> 90°/step`) between consecutive frames.
#[derive(Debug, Clone)]
pub struct AngularSpikeIssue {
    pub animation: String,
    pub bone: String,
    pub time: f32,
    pub delta_deg: f32,
}

/// Comprehensive Motion QA audit report (loop seam pops, angular/IK spikes, dead bones & empty slots).
#[derive(Debug, Clone, Default)]
pub struct MotionQaReport {
    pub loop_pop: bool,
    pub loop_seam_issues: Vec<LoopSeamIssue>,
    pub angular_spikes: Vec<AngularSpikeIssue>,
    pub dead_bones: Vec<String>,
    pub empty_slots: Vec<String>,
}

impl MotionQaReport {
    pub fn to_json(&self) -> JsonValue {
        let seams = JsonValue::Array(
            self.loop_seam_issues
                .iter()
                .map(|s| {
                    JsonValue::obj(vec![
                        ("animation", JsonValue::String(s.animation.clone())),
                        ("bone", JsonValue::String(s.bone.clone())),
                        ("posDeltaPx", JsonValue::num(s.pos_delta_px)),
                        ("rotDeltaDeg", JsonValue::num(s.rot_delta_deg)),
                    ])
                })
                .collect(),
        );
        let spikes = JsonValue::Array(
            self.angular_spikes
                .iter()
                .map(|s| {
                    JsonValue::obj(vec![
                        ("animation", JsonValue::String(s.animation.clone())),
                        ("bone", JsonValue::String(s.bone.clone())),
                        ("time", JsonValue::num(s.time)),
                        ("deltaDeg", JsonValue::num(s.delta_deg)),
                    ])
                })
                .collect(),
        );
        let dead = JsonValue::Array(
            self.dead_bones
                .iter()
                .cloned()
                .map(JsonValue::String)
                .collect(),
        );
        let empty = JsonValue::Array(
            self.empty_slots
                .iter()
                .cloned()
                .map(JsonValue::String)
                .collect(),
        );
        JsonValue::obj(vec![
            ("loopPop", JsonValue::Bool(self.loop_pop)),
            ("loopSeamIssues", seams),
            ("angularSpikes", spikes),
            ("deadBones", dead),
            ("emptySlots", empty),
        ])
    }
}

/// Run Motion QA diagnostics across all animations, bones, and slots of `rig`:
/// - Loop Seam Pop (`t=0` vs `t=duration` world position `> 2.0 px` or rotation `> 5.0°`)
/// - Angular Velocity / IK Flip Spike (`> 90°/step` between consecutive sampled frames)
/// - Dead leaf bones (unreferenced by slots, weights, constraints, physics, or animations) & empty slots
pub fn audit_motion_qa(rig: &RigAsset) -> MotionQaReport {
    use crate::animation::{ApplyParams, MixBlend};
    use crate::skeleton::SkeletonPose;

    let skel = &rig.skeleton;
    let n_bones = skel.bones.len();
    let mut rep = MotionQaReport::default();

    let eval_at = |clip_idx: usize, t: f32| -> SkeletonPose {
        let mut p = SkeletonPose::from_data(skel);
        let mut c = rig.constraints.clone();
        rig.animations[clip_idx].apply(
            skel,
            &mut p,
            Some(&mut c),
            ApplyParams {
                time: t,
                alpha: 1.0,
                blend: MixBlend::Replace,
                bone_mask: None,
            },
        );
        p.update_world_transforms(skel);
        c.apply_all(skel, &mut p);
        p
    };

    for (ci, clip) in rig.animations.iter().enumerate() {
        if clip.duration <= 1e-4 {
            continue;
        }
        // 1. Loop seam check (compare world pose at exact t=0 vs t=duration)
        if clip.looped {
            let mut p0 = SkeletonPose::from_data(skel);
            let mut p1 = SkeletonPose::from_data(skel);
            let mut c0 = rig.constraints.clone();
            let mut c1 = rig.constraints.clone();
            let mut non_loop = clip.clone();
            non_loop.looped = false;
            non_loop.apply(
                skel,
                &mut p0,
                Some(&mut c0),
                ApplyParams { time: 0.0, alpha: 1.0, blend: MixBlend::Replace, bone_mask: None },
            );
            non_loop.apply(
                skel,
                &mut p1,
                Some(&mut c1),
                ApplyParams { time: clip.duration, alpha: 1.0, blend: MixBlend::Replace, bone_mask: None },
            );
            p0.update_world_transforms(skel);
            p1.update_world_transforms(skel);
            c0.apply_all(skel, &mut p0);
            c1.apply_all(skel, &mut p1);

            for bi in 0..n_bones {
                let dpos = p0.bones[bi].world_origin().distance(p1.bones[bi].world_origin());
                let r0 = p0.bones[bi].world.world_rotation_x_deg();
                let r1 = p1.bones[bi].world.world_rotation_x_deg();
                let drot = shortest_angle_delta_deg(r0, r1).abs();
                if dpos > 2.0 || drot > 5.0 {
                    rep.loop_pop = true;
                    rep.loop_seam_issues.push(LoopSeamIssue {
                        animation: clip.name.clone(),
                        bone: skel.bones[bi].name.clone(),
                        pos_delta_px: dpos,
                        rot_delta_deg: drot,
                    });
                }
            }
        }

        // 2. Angular velocity / IK flip spike check (> 90 deg/step at 60 FPS cadence)
        let steps = ((clip.duration * 60.0).ceil() as usize).clamp(24, 180);
        let mut prev_rots: Vec<f32> = eval_at(ci, 0.0)
            .bones
            .iter()
            .map(|b| b.world.world_rotation_x_deg())
            .collect();
        let mut worst_spike: Vec<Option<(f32, f32)>> = vec![None; n_bones];
        for s in 1..=steps {
            let t = clip.duration * (s as f32 / steps as f32);
            let p = if s == steps && clip.looped {
                eval_at(ci, (clip.duration - 1e-4).max(0.0))
            } else {
                eval_at(ci, t)
            };
            for (bi, bp) in p.bones.iter().enumerate() {
                let cur_r = bp.world.world_rotation_x_deg();
                let delta = shortest_angle_delta_deg(prev_rots[bi], cur_r).abs();
                prev_rots[bi] = cur_r;
                if delta > 90.0 && worst_spike[bi].is_none_or(|(_, best_d)| delta > best_d) {
                    worst_spike[bi] = Some((t, delta));
                }
            }
        }
        for (bi, sp) in worst_spike.into_iter().enumerate() {
            if let Some((time, delta_deg)) = sp {
                rep.angular_spikes.push(AngularSpikeIssue {
                    animation: clip.name.clone(),
                    bone: skel.bones[bi].name.clone(),
                    time,
                    delta_deg,
                });
            }
        }
    }

    // 3. Dead leaf bones & empty slots
    let mut bone_used = vec![false; n_bones];
    let mut mark = |bi: usize| {
        if let Some(u) = bone_used.get_mut(bi) {
            *u = true;
        }
    };
    mark(0);
    for b in &skel.bones {
        if let Some(pi) = b.parent {
            mark(pi);
        }
    }
    for s in &skel.slots {
        mark(s.bone_index);
    }
    for skin in std::iter::once(&skel.default_skin).chain(skel.skins.iter()) {
        for att in skin.attachments.values() {
            let ws: &[Vec<crate::skeleton::BoneWeight>] = match att {
                Attachment::Mesh(m) => &m.weights,
                Attachment::BoundingBox(bb) => &bb.weights,
                Attachment::Clipping(c) => &c.weights,
                _ => &[],
            };
            for vw in ws {
                for bw in vw {
                    mark(bw.bone_index);
                }
            }
        }
    }
    for ik in &rig.constraints.ik {
        for &bi in &ik.bones {
            mark(bi);
        }
        mark(ik.target_bone);
    }
    for fb in &rig.constraints.fabrik {
        for &bi in &fb.bones {
            mark(bi);
        }
        mark(fb.target_bone);
    }
    for tc in &rig.constraints.transform {
        for &bi in &tc.bones {
            mark(bi);
        }
        mark(tc.target_bone);
    }
    for pc in &rig.constraints.path {
        for &bi in &pc.bones {
            mark(bi);
        }
    }
    for ph in &rig.constraints.physics {
        mark(ph.bone_index);
    }
    for ch in &rig.physics_chains {
        for &bi in &ch.bones {
            mark(bi);
        }
    }
    for clip in &rig.animations {
        for tl in &clip.bone_rotate {
            mark(tl.bone_index);
        }
        for tl in &clip.bone_translate {
            mark(tl.bone_index);
        }
        for tl in &clip.bone_scale {
            mark(tl.bone_index);
        }
        for tl in &clip.bone_shear {
            mark(tl.bone_index);
        }
    }
    for (bone, &used) in skel.bones.iter().zip(bone_used.iter()) {
        if !used {
            rep.dead_bones.push(bone.name.clone());
        }
    }

    for (si, sd) in skel.slots.iter().enumerate() {
        let has_skin_att = std::iter::once(&skel.default_skin)
            .chain(skel.skins.iter())
            .any(|sk| sk.attachments.keys().any(|(s, _)| s == &sd.name));
        let has_anim_att = rig.animations.iter().any(|c| {
            c.slot_attachment
                .iter()
                .any(|tl| tl.slot_index == si && tl.frames.iter().any(|k| k.attachment.is_some()))
        });
        if sd.attachment.is_none() && !has_skin_att && !has_anim_att {
            rep.empty_slots.push(sd.name.clone());
        }
    }

    rep
}

/// Mobile GPU draw-call batch-break telemetry computed along visible slot draw order.
#[derive(Debug, Clone, Default)]
pub struct DrawCallAudit {
    pub estimated_draw_calls: usize,
    pub blend_mode_switches: usize,
    pub clipping_count: usize,
    pub total_mesh_vertices: usize,
    pub break_slots: Vec<String>,
}

impl DrawCallAudit {
    pub fn to_json(&self) -> JsonValue {
        JsonValue::obj(vec![
            ("estimatedDrawCalls", JsonValue::int(self.estimated_draw_calls as i64)),
            ("blendModeSwitches", JsonValue::int(self.blend_mode_switches as i64)),
            ("clippingCount", JsonValue::int(self.clipping_count as i64)),
            ("totalMeshVertices", JsonValue::int(self.total_mesh_vertices as i64)),
            (
                "breakSlots",
                JsonValue::Array(self.break_slots.iter().cloned().map(JsonValue::String).collect()),
            ),
        ])
    }
}

/// Audit mobile GPU draw-call batching along setup slot draw order: counts blend-mode state
/// switches (`Normal`/`Additive`/`Multiply`/`Screen`/`Overlay`), stencil `Clipping` mask breaks,
/// and total drawable mesh vertices.
pub fn audit_draw_calls(rig: &RigAsset) -> DrawCallAudit {
    let skel = &rig.skeleton;
    let mut rep = DrawCallAudit::default();
    let mut active_blend: Option<crate::skeleton::BlendMode> = None;
    let mut active_clip_end: Option<&str> = None;

    for slot in &skel.slots {
        let att = slot
            .attachment
            .as_deref()
            .and_then(|an| skel.get_attachment(None, &slot.name, an));
        match att {
            Some(Attachment::Clipping(cl)) => {
                rep.clipping_count += 1;
                rep.estimated_draw_calls += 1;
                rep.break_slots.push(slot.name.clone());
                active_blend = None;
                active_clip_end = Some(cl.end_slot.as_str());
            }
            Some(Attachment::Mesh(m)) => {
                rep.total_mesh_vertices += m.vertices.len();
                match active_blend {
                    None => {
                        rep.estimated_draw_calls += 1;
                        active_blend = Some(slot.blend);
                    }
                    Some(prev) if prev != slot.blend => {
                        rep.blend_mode_switches += 1;
                        rep.estimated_draw_calls += 1;
                        rep.break_slots.push(slot.name.clone());
                        active_blend = Some(slot.blend);
                    }
                    _ => {}
                }
            }
            Some(Attachment::Region(_)) => match active_blend {
                None => {
                    rep.estimated_draw_calls += 1;
                    active_blend = Some(slot.blend);
                }
                Some(prev) if prev != slot.blend => {
                    rep.blend_mode_switches += 1;
                    rep.estimated_draw_calls += 1;
                    rep.break_slots.push(slot.name.clone());
                    active_blend = Some(slot.blend);
                }
                _ => {}
            },
            _ => {}
        }
        if active_clip_end == Some(slot.name.as_str()) {
            active_clip_end = None;
            active_blend = None;
        }
    }
    rep
}

#[derive(Debug, Clone)]
pub struct EvalIssue {
    pub kind: IssueKind,
    pub severity: Severity,
    pub target: String,
    pub message: String,
}

#[derive(Debug, Clone)]
pub struct EvalReport {
    pub score: u32,
    pub passed: bool,
    pub issues: Vec<EvalIssue>,
    pub fixes_applied: Vec<String>,
    pub motion_qa: MotionQaReport,
    pub draw_calls: DrawCallAudit,
}

impl EvalReport {
    pub fn to_json(&self) -> JsonValue {
        let issues_arr: Vec<JsonValue> = self
            .issues
            .iter()
            .map(|i| {
                JsonValue::obj(vec![
                    ("kind", JsonValue::String(i.kind.as_str().into())),
                    ("severity", JsonValue::String(i.severity.as_str().into())),
                    ("target", JsonValue::String(i.target.clone())),
                    ("message", JsonValue::String(i.message.clone())),
                ])
            })
            .collect();
        let fixes_arr: Vec<JsonValue> = self
            .fixes_applied
            .iter()
            .map(|f| JsonValue::String(f.clone()))
            .collect();
        JsonValue::obj(vec![
            ("score", JsonValue::int(self.score as i64)),
            ("passed", JsonValue::Bool(self.passed)),
            ("issueCount", JsonValue::int(self.issues.len() as i64)),
            ("issues", JsonValue::Array(issues_arr)),
            ("fixesApplied", JsonValue::Array(fixes_arr)),
            ("motionQa", self.motion_qa.to_json()),
            ("drawCalls", self.draw_calls.to_json()),
        ])
    }
}

/// Evaluate a rigged asset + texture atlas across all clips for geometric, skinning,
/// bone-stretch, loop-seam, UV/atlas-bleed, and physics anomalies.
pub fn evaluate_rig(rig: &RigAsset, atlas: &TextureAtlas, sample_frames: usize) -> EvalReport {
    let mut issues = Vec::new();
    let skel = &rig.skeleton;
    let samples = sample_frames.clamp(8, 60);

    // 1. Check atlas padding & region overlap (Texture bleeding)
    if atlas.padding < 2 {
        issues.push(EvalIssue {
            kind: IssueKind::TextureBleedOrUvOob,
            severity: Severity::Warning,
            target: atlas.page_name.clone(),
            message: format!(
                "atlas padding is {}px (< 2px recommended to prevent bilinear bleeding)",
                atlas.padding
            ),
        });
    }
    for i in 0..atlas.regions.len() {
        let a = &atlas.regions[i];
        if a.x + a.width > atlas.image.width || a.y + a.height > atlas.image.height {
            issues.push(EvalIssue {
                kind: IssueKind::TextureBleedOrUvOob,
                severity: Severity::Error,
                target: a.name.clone(),
                message: "atlas region extends outside atlas texture dimensions".into(),
            });
        }
        for b in &atlas.regions[(i + 1)..] {
            let ox = a.x < b.x + b.width && a.x + a.width > b.x;
            let oy = a.y < b.y + b.height && a.y + a.height > b.y;
            if ox && oy {
                issues.push(EvalIssue {
                    kind: IssueKind::TextureBleedOrUvOob,
                    severity: Severity::Error,
                    target: format!("{} / {}", a.name, b.name),
                    message: "atlas regions overlap and will bleed".into(),
                });
            }
        }
    }

    // 2. Static mesh UV bounds & weight normalization checks
    for ((sname, aname), att) in &skel.default_skin.attachments {
        if let Attachment::Mesh(m) = att {
            let mut oob_uvs = 0usize;
            for &uv in &m.uvs {
                if uv.x < -1e-4 || uv.x > 1.0001 || uv.y < -1e-4 || uv.y > 1.0001 {
                    oob_uvs += 1;
                }
            }
            if oob_uvs > 0 {
                issues.push(EvalIssue {
                    kind: IssueKind::TextureBleedOrUvOob,
                    severity: Severity::Error,
                    target: format!("{sname}/{aname}"),
                    message: format!("{oob_uvs} mesh UVs out of [0, 1] range"),
                });
            }
            if m.is_weighted() {
                let mut bad_w = 0usize;
                for infs in &m.weights {
                    let sum: f32 = infs.iter().map(|b| b.weight).sum();
                    if (sum - 1.0).abs() > 0.02 {
                        bad_w += 1;
                    }
                }
                if bad_w > 0 {
                    issues.push(EvalIssue {
                        kind: IssueKind::SkinningTear,
                        severity: Severity::Error,
                        target: format!("{sname}/{aname}"),
                        message: format!("{bad_w} vertices have unnormalized bone weight sums != 1.0"),
                    });
                }
            }
        }
    }

    // 3. Physics stability checks
    for ch in &rig.physics_chains {
        if ch.damping < 0.04 || ch.damping > 0.96 {
            issues.push(EvalIssue {
                kind: IssueKind::PhysicsUnstable,
                severity: Severity::Warning,
                target: ch.name.clone(),
                message: format!(
                    "physics damping {:.3} outside safe range [0.04, 0.96]",
                    ch.damping
                ),
            });
        }
        if ch.stiffness > 120.0 {
            issues.push(EvalIssue {
                kind: IssueKind::PhysicsUnstable,
                severity: Severity::Warning,
                target: ch.name.clone(),
                message: format!("physics stiffness {:.1} may cause stiff jitter", ch.stiffness),
            });
        }
    }

    // 4. Per-animation dynamic evaluation (loop seams, bone stretch, mesh flip/self-intersect, skinning tear)
    for (anim_idx, clip) in rig.animations.iter().enumerate() {
        // Loop seam continuity check
        if clip.looped {
            for tl in &clip.bone_rotate {
                if let (Some(v0), Some(v1)) = (
                    sample_scalar(&tl.frames, 0.0),
                    sample_scalar(&tl.frames, clip.duration),
                ) {
                    let d = shortest_angle_delta_deg(v0, v1).abs();
                    if d > 2.0 {
                        issues.push(EvalIssue {
                            kind: IssueKind::LoopSeamPop,
                            severity: Severity::Error,
                            target: format!("{}.{}", clip.name, skel.bones[tl.bone_index].name),
                            message: format!("loop rotation seam jump of {d:.2}° (start={v0:.1}°, end={v1:.1}°)"),
                        });
                    }
                }
            }
            for tl in &clip.bone_translate {
                if let (Some((x0, y0)), Some((x1, y1))) = (
                    sample_vec2(&tl.frames, 0.0),
                    sample_vec2(&tl.frames, clip.duration),
                ) {
                    let dist = (x1 - x0).hypot(y1 - y0);
                    if dist > 1.5 {
                        issues.push(EvalIssue {
                            kind: IssueKind::LoopSeamPop,
                            severity: Severity::Error,
                            target: format!("{}.{}", clip.name, skel.bones[tl.bone_index].name),
                            message: format!("loop translation seam jump of {dist:.2}px"),
                        });
                    }
                }
            }
            for tl in &clip.blendshapes {
                if let (Some(v0), Some(v1)) = (
                    sample_scalar(&tl.frames, 0.0),
                    sample_scalar(&tl.frames, clip.duration),
                ) && (v1 - v0).abs() > 0.05
                {
                    issues.push(EvalIssue {
                        kind: IssueKind::LoopSeamPop,
                        severity: Severity::Warning,
                        target: format!("{}.{}:{}", clip.name, tl.slot_name, tl.shape_name),
                        message: format!("loop blendshape seam jump ({v0:.2} -> {v1:.2})"),
                    });
                }
            }
        }

        // Bake frames with warm-up
        let mut state = AnimationState::default();
        state.set_track(TrackEntry::new(0, anim_idx));
        let (poses, _) = rig.bake_sequence(&state, clip.duration, samples, 1, false);

        // Track worst metrics per slot/bone across frames to avoid spamming duplicate issues
        let mut stretched_bones: Vec<bool> = vec![false; skel.bones.len()];
        let mut flipped_slots: Vec<bool> = vec![false; skel.slots.len()];
        let mut torn_slots: Vec<bool> = vec![false; skel.slots.len()];

        for (fi, pose) in poses.iter().enumerate() {
            // Check extreme bone stretching/collapse
            for (bi, bp) in pose.bones.iter().enumerate() {
                if stretched_bones[bi] {
                    continue;
                }
                let sx = bp.world.world_scale_x();
                let sy = bp.world.world_scale_y();
                if !sx.is_finite()
                    || !sy.is_finite()
                    || sx > 2.2
                    || sy > 2.2
                    || sx < 0.35
                    || sy < 0.35
                {
                    stretched_bones[bi] = true;
                    issues.push(EvalIssue {
                        kind: IssueKind::BoneHyperStretch,
                        severity: Severity::Error,
                        target: format!("{}.{}", clip.name, skel.bones[bi].name),
                        message: format!(
                            "extreme bone scale ({sx:.2}, {sy:.2}) at frame {fi}"
                        ),
                    });
                }
            }

            // Check deformed mesh quality (flips, hull self-intersections, edge tearing)
            for (si, sd) in skel.slots.iter().enumerate() {
                let Some(att_name) = pose.slots[si].attachment.as_deref() else {
                    continue;
                };
                let Some(Attachment::Mesh(m)) = skel.default_skin.get(&sd.name, att_name) else {
                    continue;
                };
                let def = deform_mesh_vertices(skel, pose, &sd.name, sd.bone_index, m);

                if !flipped_slots[si] {
                    let mut flipped = 0usize;
                    for &[i0, i1, i2] in &m.triangles {
                        let (a, b, c) = (i0 as usize, i1 as usize, i2 as usize);
                        let bind_sign = orient2d(m.vertices[a], m.vertices[b], m.vertices[c]);
                        let def_sign = orient2d(def[a], def[b], def[c]);
                        if bind_sign.abs() > 1e-3 && bind_sign * def_sign <= 0.0 {
                            flipped += 1;
                        }
                    }
                    let mut hull_cross = false;
                    if m.hull_len >= 4 {
                        let n = m.hull_len;
                        'outer: for i in 0..n {
                            let a = def[i];
                            let b = def[(i + 1) % n];
                            for j in (i + 2)..n {
                                if i == 0 && j == n - 1 {
                                    continue;
                                }
                                if segments_properly_intersect(a, b, def[j], def[(j + 1) % n]) {
                                    hull_cross = true;
                                    break 'outer;
                                }
                            }
                        }
                    }
                    if flipped > 0 || hull_cross {
                        flipped_slots[si] = true;
                        issues.push(EvalIssue {
                            kind: IssueKind::MeshFlipOrSelfIntersect,
                            severity: Severity::Error,
                            target: format!("{}.{}", clip.name, sd.name),
                            message: format!(
                                "frame {fi}: {flipped} inverted triangles, hull_self_intersect={hull_cross}"
                            ),
                        });
                    }
                }

                if !torn_slots[si] {
                    let has_active_morph = !m.blendshapes.is_empty()
                        && pose.blendshape_weights.iter().any(|((sn, an, _), &w)| {
                            sn == &sd.name && an == att_name && w.abs() > 0.05
                        });
                    let min_allowed = if has_active_morph { 0.08 } else { 0.25 };
                    let max_allowed = if has_active_morph { 3.2 } else { 2.4 };
                    let mut max_ratio = 1.0f32;
                    let mut min_ratio = 1.0f32;
                    for &[i0, i1, i2] in &m.triangles {
                        for &(u, v) in &[(i0, i1), (i1, i2), (i2, i0)] {
                            let bl = m.vertices[u as usize].distance(m.vertices[v as usize]);
                            if bl < 2.0 {
                                continue;
                            }
                            let dl = def[u as usize].distance(def[v as usize]);
                            let r = dl / bl;
                            max_ratio = max_ratio.max(r);
                            min_ratio = min_ratio.min(r);
                        }
                    }
                    if max_ratio > max_allowed || min_ratio < min_allowed {
                        torn_slots[si] = true;
                        issues.push(EvalIssue {
                            kind: IssueKind::SkinningTear,
                            severity: Severity::Warning,
                            target: format!("{}.{}", clip.name, sd.name),
                            message: format!(
                                "frame {fi}: edge stretch ratio [{min_ratio:.2}x .. {max_ratio:.2}x] indicates skinning tear/pinch"
                            ),
                        });
                    }
                }
            }
        }
    }

    let motion_qa = audit_motion_qa(rig);
    for sp in &motion_qa.angular_spikes {
        issues.push(EvalIssue {
            kind: IssueKind::AngularVelocitySpike,
            severity: Severity::Warning,
            target: format!("{}.{}", sp.animation, sp.bone),
            message: format!(
                "angular velocity / IK flip spike {:.1} deg/step at t={:.2}s",
                sp.delta_deg, sp.time
            ),
        });
    }

    let mut penalty = 0u32;
    let mut has_error = false;
    for iss in &issues {
        match iss.severity {
            Severity::Error => {
                penalty += 15;
                has_error = true;
            }
            Severity::Warning => penalty += 5,
        }
    }
    let score = 100u32.saturating_sub(penalty);
    EvalReport {
        score,
        passed: !has_error && score >= 85,
        issues,
        fixes_applied: Vec::new(),
        motion_qa,
        draw_calls: audit_draw_calls(rig),
    }
}

/// Evaluate and automatically repair detected defects in `rig`, then re-evaluate to confirm healing!
pub fn evaluate_and_autofix(
    rig: &mut RigAsset,
    atlas: &TextureAtlas,
    sample_frames: usize,
) -> EvalReport {
    let initial = evaluate_rig(rig, atlas, sample_frames);
    if initial.issues.is_empty() {
        return initial;
    }

    let mut fixes = Vec::new();
    let has_kind = |k: IssueKind| initial.issues.iter().any(|i| i.kind == k);

    // Fix 1: Clamp out-of-bounds UVs & re-normalize / smooth weights + upgrade LBS -> DQS
    if has_kind(IssueKind::TextureBleedOrUvOob)
        || has_kind(IssueKind::SkinningTear)
        || has_kind(IssueKind::MeshFlipOrSelfIntersect)
    {
        let skel_clone = rig.skeleton.clone();
        for ((sname, aname), att) in &mut rig.skeleton.default_skin.attachments {
            if let Attachment::Mesh(m) = att {
                let mut fixed_uv = false;
                for uv in &mut m.uvs {
                    let nx = uv.x.clamp(0.0, 1.0);
                    let ny = uv.y.clamp(0.0, 1.0);
                    if (nx - uv.x).abs() > 1e-6 || (ny - uv.y).abs() > 1e-6 {
                        uv.x = nx;
                        uv.y = ny;
                        fixed_uv = true;
                    }
                }
                if fixed_uv {
                    fixes.push(format!("clamped out-of-bounds UVs on {sname}/{aname}"));
                }

                if m.is_weighted() {
                    let mut fixed_norm = false;
                    for infs in &mut m.weights {
                        let sum: f32 = infs.iter().map(|b| b.weight).sum();
                        if (sum - 1.0).abs() > 1e-4 && sum > 1e-6 {
                            for b in infs.iter_mut() {
                                b.weight /= sum;
                            }
                            fixed_norm = true;
                        }
                    }
                    if fixed_norm {
                        fixes.push(format!("re-normalized bone weights on {sname}/{aname}"));
                    }
                    if m.skinning == SkinningMode::Lbs
                        && (has_kind(IssueKind::MeshFlipOrSelfIntersect)
                            || has_kind(IssueKind::SkinningTear))
                    {
                        m.skinning = SkinningMode::Dqs;
                        fixes.push(format!(
                            "upgraded {sname}/{aname} from LBS to DQS to eliminate joint collapse/flip"
                        ));
                    }
                    if has_kind(IssueKind::SkinningTear)
                        || has_kind(IssueKind::MeshFlipOrSelfIntersect)
                    {
                        smooth_mesh_weights(&skel_clone, m, 3);
                        fixes.push(format!(
                            "applied 3-pass Laplacian weight smoothing on {sname}/{aname}"
                        ));
                    }
                }
            }
        }
    }

    // Fix 2: Clamp extreme bone scale timelines
    if has_kind(IssueKind::BoneHyperStretch) {
        for clip in &mut rig.animations {
            for tl in &mut clip.bone_scale {
                let mut clamped = false;
                for kf in &mut tl.frames {
                    let nx = kf.x.clamp(0.5, 1.8);
                    let ny = kf.y.clamp(0.5, 1.8);
                    if (nx - kf.x).abs() > 1e-4 || (ny - kf.y).abs() > 1e-4 {
                        kf.x = nx;
                        kf.y = ny;
                        clamped = true;
                    }
                }
                if clamped {
                    fixes.push(format!(
                        "clamped hyper-stretched scale keyframes in '{}' on bone '{}'",
                        clip.name, rig.skeleton.bones[tl.bone_index].name
                    ));
                }
            }
        }
    }

    // Fix 3: Stitch loop seam discontinuities cleanly
    if has_kind(IssueKind::LoopSeamPop) {
        for clip in &mut rig.animations {
            if !clip.looped {
                continue;
            }
            let dur = clip.duration;
            for tl in &mut clip.bone_rotate {
                if let (Some(v0), Some(v1)) = (
                    sample_scalar(&tl.frames, 0.0),
                    sample_scalar(&tl.frames, dur),
                ) && shortest_angle_delta_deg(v0, v1).abs() > 2.0
                {
                    if let Some(last) = tl.frames.last_mut()
                        && (last.time - dur).abs() < 1e-3
                    {
                        last.value = v0;
                    } else {
                        tl.frames.push(ScalarKeyframe::new(dur, v0, Curve::EASE_IN_OUT));
                    }
                    fixes.push(format!(
                        "stitched loop rotation seam in '{}' on bone '{}'",
                        clip.name, rig.skeleton.bones[tl.bone_index].name
                    ));
                }
            }
            for tl in &mut clip.bone_translate {
                if let (Some((x0, y0)), Some((x1, y1))) =
                    (sample_vec2(&tl.frames, 0.0), sample_vec2(&tl.frames, dur))
                    && (x1 - x0).hypot(y1 - y0) > 1.5
                {
                    if let Some(last) = tl.frames.last_mut()
                        && (last.time - dur).abs() < 1e-3
                    {
                        last.x = x0;
                        last.y = y0;
                    } else {
                        tl.frames.push(Vec2Keyframe::new(dur, x0, y0, Curve::EASE_IN_OUT));
                    }
                    fixes.push(format!(
                        "stitched loop translation seam in '{}' on bone '{}'",
                        clip.name, rig.skeleton.bones[tl.bone_index].name
                    ));
                }
            }
            for tl in &mut clip.blendshapes {
                if let (Some(v0), Some(v1)) = (
                    sample_scalar(&tl.frames, 0.0),
                    sample_scalar(&tl.frames, dur),
                ) && (v1 - v0).abs() > 0.05
                {
                    if let Some(last) = tl.frames.last_mut()
                        && (last.time - dur).abs() < 1e-3
                    {
                        last.value = v0;
                    } else {
                        tl.frames.push(ScalarKeyframe::new(dur, v0, Curve::EASE_IN_OUT));
                    }
                    fixes.push(format!(
                        "stitched loop blendshape seam in '{}' on {}:{}",
                        clip.name, tl.slot_name, tl.shape_name
                    ));
                }
            }
        }
    }

    // Fix 4: Stabilize physics chains
    if has_kind(IssueKind::PhysicsUnstable) {
        for ch in &mut rig.physics_chains {
            let old_d = ch.damping;
            let old_s = ch.stiffness;
            ch.damping = ch.damping.clamp(0.08, 0.85);
            ch.stiffness = ch.stiffness.min(90.0);
            if (ch.damping - old_d).abs() > 1e-4 || (ch.stiffness - old_s).abs() > 1e-4 {
                fixes.push(format!(
                    "stabilized physics chain '{}' (damping {:.2}->{:.2}, stiffness {:.1}->{:.1})",
                    ch.name, old_d, ch.damping, old_s, ch.stiffness
                ));
            }
        }
    }

    let mut final_report = evaluate_rig(rig, atlas, sample_frames);
    final_report.fixes_applied = fixes;
    final_report
}

// ============================================================================
// Instant Zero-Render Structural Rig Telemetry (`inspect_rig` / `tendo inspect`)
// ============================================================================

/// Optional texture atlas utilization telemetry attached to `RigInspection`.
#[derive(Debug, Clone)]
pub struct AtlasTelemetry {
    pub width: u32,
    pub height: u32,
    pub region_count: usize,
    pub fill_ratio: f32,
}

/// Complete zero-render structural inspection telemetry for a `RigAsset`.
#[derive(Debug, Clone)]
pub struct RigInspection {
    pub name: String,
    pub width: f32,
    pub height: f32,
    pub fps: f32,
    pub bone_count: usize,
    pub max_bone_depth: usize,
    pub slot_count: usize,
    pub mesh_count: usize,
    pub region_count: usize,
    pub total_vertices: usize,
    pub total_triangles: usize,
    pub clipping_count: usize,
    pub hitbox_count: usize,
    pub point_count: usize,
    pub ik_count: usize,
    pub fabrik_count: usize,
    pub transform_count: usize,
    pub path_count: usize,
    pub native_physics_count: usize,
    pub secondary_physics_count: usize,
    pub skin_names: Vec<String>,
    pub animations: Vec<(String, f32, bool)>,
    pub path_timeline_count: usize,
    pub physics_timeline_count: usize,
    pub event_count: usize,
    pub param_grid_count: usize,
    pub warp_deformer_count: usize,
    pub atlas: Option<AtlasTelemetry>,
    pub motion_qa: MotionQaReport,
    pub draw_calls: DrawCallAudit,
    pub budget: RigBudgetReport,
}

impl RigInspection {
    pub fn to_json(&self) -> JsonValue {
        let anims: Vec<JsonValue> = self
            .animations
            .iter()
            .map(|(n, dur, looped)| {
                JsonValue::obj(vec![
                    ("name", JsonValue::String(n.clone())),
                    ("duration", JsonValue::num(*dur)),
                    ("looped", JsonValue::Bool(*looped)),
                ])
            })
            .collect();
        let skins: Vec<JsonValue> = self
            .skin_names
            .iter()
            .map(|s| JsonValue::String(s.clone()))
            .collect();
        let atlas_val = match &self.atlas {
            Some(a) => JsonValue::obj(vec![
                ("width", JsonValue::int(a.width as i64)),
                ("height", JsonValue::int(a.height as i64)),
                ("regions", JsonValue::int(a.region_count as i64)),
                ("fillRatio", JsonValue::num(a.fill_ratio)),
            ]),
            None => JsonValue::Null,
        };
        JsonValue::obj(vec![
            ("name", JsonValue::String(self.name.clone())),
            ("width", JsonValue::num(self.width)),
            ("height", JsonValue::num(self.height)),
            ("fps", JsonValue::num(self.fps)),
            ("bones", JsonValue::int(self.bone_count as i64)),
            ("maxBoneDepth", JsonValue::int(self.max_bone_depth as i64)),
            ("slots", JsonValue::int(self.slot_count as i64)),
            ("meshes", JsonValue::int(self.mesh_count as i64)),
            ("regions", JsonValue::int(self.region_count as i64)),
            ("vertices", JsonValue::int(self.total_vertices as i64)),
            ("triangles", JsonValue::int(self.total_triangles as i64)),
            ("clippings", JsonValue::int(self.clipping_count as i64)),
            ("hitboxes", JsonValue::int(self.hitbox_count as i64)),
            ("points", JsonValue::int(self.point_count as i64)),
            (
                "constraints",
                JsonValue::obj(vec![
                    ("ik", JsonValue::int(self.ik_count as i64)),
                    ("fabrik", JsonValue::int(self.fabrik_count as i64)),
                    ("transform", JsonValue::int(self.transform_count as i64)),
                    ("path", JsonValue::int(self.path_count as i64)),
                    ("physics", JsonValue::int(self.native_physics_count as i64)),
                    (
                        "secondaryPhysics",
                        JsonValue::int(self.secondary_physics_count as i64),
                    ),
                ]),
            ),
            ("skins", JsonValue::Array(skins)),
            ("animations", JsonValue::Array(anims)),
            ("pathTimelines", JsonValue::int(self.path_timeline_count as i64)),
            (
                "physicsTimelines",
                JsonValue::int(self.physics_timeline_count as i64),
            ),
            ("events", JsonValue::int(self.event_count as i64)),
            ("paramGrids", JsonValue::int(self.param_grid_count as i64)),
            ("warpDeformers", JsonValue::int(self.warp_deformer_count as i64)),
            ("atlas", atlas_val),
            ("motionQa", self.motion_qa.to_json()),
            ("drawCalls", self.draw_calls.to_json()),
            ("budget", self.budget.to_json()),
        ])
    }

    pub fn format_human(&self) -> String {
        use std::fmt::Write as _;
        let mut s = String::with_capacity(512);
        let anim_desc = if self.animations.is_empty() {
            "(none)".to_string()
        } else {
            self.animations
                .iter()
                .map(|(n, d, l)| format!("{n} ({d:.2}s{})", if *l { " loop" } else { "" }))
                .collect::<Vec<_>>()
                .join(", ")
        };
        let _ = write!(
            s,
            "tendo inspect: {} ({:.0}x{:.0} @ {:.0}fps)\n  skeleton:   {} bones (max depth {}), {} slots\n  geometry:   {} meshes ({} verts, {} tris), {} regions, {} clippings\n  gameplay:   {} hitboxes, {} socket points, {} events, {} path / {} physics timelines\n  kinematics: IK={}, FABRIK={}, Transform={}, Path={}, Physics={}, SecondaryPhys={}\n  live2d:     {} param grids, {} warp deformers\n  skins:      [{}]\n  animations: {}\n",
            self.name,
            self.width,
            self.height,
            self.fps,
            self.bone_count,
            self.max_bone_depth,
            self.slot_count,
            self.mesh_count,
            self.total_vertices,
            self.total_triangles,
            self.region_count,
            self.clipping_count,
            self.hitbox_count,
            self.point_count,
            self.event_count,
            self.path_timeline_count,
            self.physics_timeline_count,
            self.ik_count,
            self.fabrik_count,
            self.transform_count,
            self.path_count,
            self.native_physics_count,
            self.secondary_physics_count,
            self.param_grid_count,
            self.warp_deformer_count,
            self.skin_names.join(", "),
            anim_desc,
        );
        if let Some(a) = &self.atlas {
            let _ = writeln!(
                s,
                "  atlas:      {}x{} ({} regions, {:.1}% fill)",
                a.width,
                a.height,
                a.region_count,
                a.fill_ratio * 100.0
            );
        }
        let _ = writeln!(
            s,
            "  motionQa:   loopPop={}, seams={}, spikes={}, deadBones={}, emptySlots={}\n  drawCalls:  est={}, blendSwitches={}, clippings={}, meshVerts={}",
            self.motion_qa.loop_pop,
            self.motion_qa.loop_seam_issues.len(),
            self.motion_qa.angular_spikes.len(),
            self.motion_qa.dead_bones.len(),
            self.motion_qa.empty_slots.len(),
            self.draw_calls.estimated_draw_calls,
            self.draw_calls.blend_mode_switches,
            self.draw_calls.clipping_count,
            self.draw_calls.total_mesh_vertices
        );
        s
    }
}

/// Instant zero-render structural inspection of a `RigAsset`.
pub fn inspect_rig(rig: &RigAsset) -> RigInspection {
    inspect_rig_with_atlas(rig, None)
}

/// Mobile/Switch runtime RAM & GPU VRAM budget telemetry for a rigged character + optional atlas.
#[derive(Debug, Clone, Default)]
pub struct RigBudgetReport {
    pub skeleton_ram_bytes: usize,
    pub animation_ram_bytes: usize,
    pub total_ram_bytes: usize,
    pub max_mesh_vertices: usize,
    pub max_mesh_triangles: usize,
    pub estimated_draw_calls: usize,
    pub atlas_width: u32,
    pub atlas_height: u32,
    pub vram_rgba8_bytes: usize,
    pub vram_rgba8_mipmap_bytes: usize,
    pub vram_astc4x4_bytes: usize,
}

impl RigBudgetReport {
    pub fn to_json(&self) -> JsonValue {
        JsonValue::obj(vec![
            ("skeletonRamBytes", JsonValue::int(self.skeleton_ram_bytes as i64)),
            ("animationRamBytes", JsonValue::int(self.animation_ram_bytes as i64)),
            ("totalRamBytes", JsonValue::int(self.total_ram_bytes as i64)),
            ("maxMeshVertices", JsonValue::int(self.max_mesh_vertices as i64)),
            ("maxMeshTriangles", JsonValue::int(self.max_mesh_triangles as i64)),
            ("estimatedDrawCalls", JsonValue::int(self.estimated_draw_calls as i64)),
            ("atlasWidth", JsonValue::int(self.atlas_width as i64)),
            ("atlasHeight", JsonValue::int(self.atlas_height as i64)),
            ("vramRgba8Bytes", JsonValue::int(self.vram_rgba8_bytes as i64)),
            ("vramRgba8MipmapBytes", JsonValue::int(self.vram_rgba8_mipmap_bytes as i64)),
            ("vramAstc4x4Bytes", JsonValue::int(self.vram_astc4x4_bytes as i64)),
        ])
    }

    pub fn format_human(&self) -> String {
        format!(
            "RAM={:.1}KB (skel={:.1}KB anim={:.1}KB) mesh={}v/{}t dc={} VRAM(RGBA8={:.1}KB mip={:.1}KB ASTC4x4={:.1}KB)",
            self.total_ram_bytes as f32 / 1024.0,
            self.skeleton_ram_bytes as f32 / 1024.0,
            self.animation_ram_bytes as f32 / 1024.0,
            self.max_mesh_vertices,
            self.max_mesh_triangles,
            self.estimated_draw_calls,
            self.vram_rgba8_bytes as f32 / 1024.0,
            self.vram_rgba8_mipmap_bytes as f32 / 1024.0,
            self.vram_astc4x4_bytes as f32 / 1024.0
        )
    }
}

/// Estimate mobile/console runtime CPU RAM (skeleton + animations) and GPU VRAM
/// (uncompressed RGBA8, 1.33x mipmapped RGBA8, and 8 bpp ASTC 4x4) for `rig` + optional `atlas`.
pub fn estimate_rig_budget(rig: &RigAsset, atlas: Option<&TextureAtlas>) -> RigBudgetReport {
    let skel = &rig.skeleton;
    let mut total_verts = 0usize;
    let mut total_tris = 0usize;
    let mut total_weights = 0usize;
    let mut total_shapes = 0usize;

    for skin in std::iter::once(&skel.default_skin).chain(skel.skins.iter()) {
        for att in skin.attachments.values() {
            match att {
                Attachment::Mesh(m) => {
                    total_verts += m.vertices.len();
                    total_tris += m.triangles.len();
                    total_weights += m.weights.iter().map(Vec::len).sum::<usize>();
                    total_shapes += m.blendshapes.iter().map(|b| b.deltas.len()).sum::<usize>();
                }
                Attachment::BoundingBox(b) => {
                    total_verts += b.vertices.len();
                    total_weights += b.weights.iter().map(Vec::len).sum::<usize>();
                }
                Attachment::Clipping(c) => {
                    total_verts += c.vertices.len();
                    total_weights += c.weights.iter().map(Vec::len).sum::<usize>();
                }
                Attachment::Path(p) => total_verts += p.vertices.len(),
                _ => {}
            }
        }
    }

    // Worst-case active mesh vertices & triangles across default + every named skin
    let eval_skin_geom = |skin_name: Option<&str>| -> (usize, usize) {
        let mut v = 0usize;
        let mut t = 0usize;
        for sd in &skel.slots {
            if let Some(an) = sd.attachment.as_deref()
                && let Some(Attachment::Mesh(m)) = skel.get_attachment(skin_name, &sd.name, an)
            {
                v += m.vertices.len();
                t += m.triangles.len();
            }
        }
        (v, t)
    };
    let (mut max_v, mut max_t) = eval_skin_geom(None);
    for sk in &skel.skins {
        let (sv, st) = eval_skin_geom(Some(&sk.name));
        max_v = max_v.max(sv);
        max_t = max_t.max(st);
    }

    let constraint_cnt = rig.constraints.ik.len()
        + rig.constraints.fabrik.len()
        + rig.constraints.transform.len()
        + rig.constraints.path.len()
        + rig.constraints.physics.len()
        + rig.physics_chains.len();
    let skeleton_ram_bytes = skel.bones.len() * 96
        + skel.slots.len() * 48
        + total_verts * 32
        + total_tris * 12
        + total_weights * 16
        + total_shapes * 8
        + constraint_cnt * 96
        + skel.warp_deformers.len() * 256
        + skel.param_rig.grids.len() * 256;

    let mut animation_ram_bytes = 0usize;
    for clip in &rig.animations {
        let kf_cnt = crate::animation::count_clip_keyframes(clip);
        let deform_verts: usize = clip
            .deforms
            .iter()
            .flat_map(|d| d.frames.iter())
            .map(|f| f.offsets.len())
            .sum();
        animation_ram_bytes += 64 + kf_cnt * 28 + deform_verts * 8;
    }

    let (atlas_width, atlas_height, vram_rgba8_bytes, vram_rgba8_mipmap_bytes, vram_astc4x4_bytes) =
        if let Some(a) = atlas {
            let w = a.image.width;
            let h = a.image.height;
            let rgba8 = (w as usize) * (h as usize) * 4;
            let mip = (rgba8 * 4) / 3;
            let astc = ((w as usize).div_ceil(4)) * ((h as usize).div_ceil(4)) * 16;
            (w, h, rgba8, mip, astc)
        } else {
            (0, 0, 0, 0, 0)
        };

    RigBudgetReport {
        skeleton_ram_bytes,
        animation_ram_bytes,
        total_ram_bytes: skeleton_ram_bytes + animation_ram_bytes,
        max_mesh_vertices: max_v,
        max_mesh_triangles: max_t,
        estimated_draw_calls: audit_draw_calls(rig).estimated_draw_calls,
        atlas_width,
        atlas_height,
        vram_rgba8_bytes,
        vram_rgba8_mipmap_bytes,
        vram_astc4x4_bytes,
    }
}

/// Instant zero-render structural inspection of a `RigAsset` with optional `TextureAtlas` metrics.
pub fn inspect_rig_with_atlas(rig: &RigAsset, atlas: Option<&TextureAtlas>) -> RigInspection {
    let skel = &rig.skeleton;
    let n_bones = skel.bones.len();
    let mut depths = vec![0usize; n_bones];
    let mut max_bone_depth = 0usize;
    for i in 0..n_bones {
        let mut d = 1usize;
        let mut cur = skel.bones[i].parent;
        let mut guard = 0usize;
        while let Some(pi) = cur {
            if pi < i {
                d = depths[pi] + 1;
                break;
            }
            if pi >= n_bones || guard > n_bones {
                break;
            }
            d += 1;
            guard += 1;
            cur = skel.bones[pi].parent;
        }
        depths[i] = d;
        max_bone_depth = max_bone_depth.max(d);
    }

    let mut mesh_count = 0usize;
    let mut region_count = 0usize;
    let mut total_vertices = 0usize;
    let mut total_triangles = 0usize;
    let mut clipping_count = 0usize;
    let mut hitbox_count = 0usize;
    let mut point_count = 0usize;

    let all_skins = std::iter::once(&skel.default_skin).chain(skel.skins.iter());
    for skin in all_skins {
        for att in skin.attachments.values() {
            match att {
                Attachment::Mesh(m) => {
                    mesh_count += 1;
                    total_vertices += m.vertices.len();
                    total_triangles += m.triangles.len();
                }
                Attachment::Region(_) => region_count += 1,
                Attachment::Clipping(_) => clipping_count += 1,
                Attachment::BoundingBox(_) => hitbox_count += 1,
                Attachment::Point(_) => point_count += 1,
                Attachment::Path(_) => {}
            }
        }
    }

    let mut skin_names = vec![skel.default_skin.name.clone()];
    for s in &skel.skins {
        skin_names.push(s.name.clone());
    }

    let mut unique_events: Vec<&str> = skel.events.iter().map(|e| e.name.as_str()).collect();
    for clip in &rig.animations {
        for ev in &clip.events {
            unique_events.push(ev.name.as_str());
        }
    }
    crate::math::compact_sort(&mut unique_events);
    unique_events.dedup();

    let animations = rig
        .animations
        .iter()
        .map(|a| (a.name.clone(), a.duration, a.looped))
        .collect();
    let path_timeline_count = rig.animations.iter().map(|a| a.path_timeline_count()).sum();
    let physics_timeline_count = rig
        .animations
        .iter()
        .map(|a| a.physics_timeline_count())
        .sum();

    let atlas_tel = atlas.map(|a| AtlasTelemetry {
        width: a.image.width,
        height: a.image.height,
        region_count: a.regions.len(),
        fill_ratio: a.fill_ratio(),
    });

    RigInspection {
        name: skel.name.clone(),
        width: skel.width,
        height: skel.height,
        fps: skel.fps,
        bone_count: n_bones,
        max_bone_depth,
        slot_count: skel.slots.len(),
        mesh_count,
        region_count,
        total_vertices,
        total_triangles,
        clipping_count,
        hitbox_count,
        point_count,
        ik_count: rig.constraints.ik.len(),
        fabrik_count: rig.constraints.fabrik.len(),
        transform_count: rig.constraints.transform.len(),
        path_count: rig.constraints.path.len(),
        native_physics_count: rig.constraints.physics.len(),
        secondary_physics_count: rig.physics_chains.len(),
        skin_names,
        animations,
        path_timeline_count,
        physics_timeline_count,
        event_count: unique_events.len(),
        param_grid_count: skel.param_rig.grids.len(),
        warp_deformer_count: skel.warp_deformers.len(),
        atlas: atlas_tel,
        motion_qa: audit_motion_qa(rig),
        draw_calls: audit_draw_calls(rig),
        budget: estimate_rig_budget(rig, atlas),
    }
}

// ============================================================================
// Semantic Rig & Animation Revision Diff (`diff_rigs` / `tendo diff`)
// ============================================================================

/// Semantic change record for a bone present in both old and new rigs.
#[derive(Debug, Clone, PartialEq)]
pub struct BoneDiff {
    pub name: String,
    pub parent_changed: Option<(Option<String>, Option<String>)>,
    pub transform_changed: bool,
}

/// Semantic change record for a slot present in both old and new rigs.
#[derive(Debug, Clone, PartialEq)]
pub struct SlotDiff {
    pub name: String,
    pub attachment_changed: Option<(Option<String>, Option<String>)>,
    pub blend_changed: Option<(String, String)>,
}

/// Mesh geometry vertex/triangle count delta on a `(slot, attachment)` pair.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MeshDelta {
    pub slot: String,
    pub attachment: String,
    pub old_verts: usize,
    pub new_verts: usize,
    pub old_tris: usize,
    pub new_tris: usize,
}

/// Animation clip duration or loop-flag change record.
#[derive(Debug, Clone, PartialEq)]
pub struct AnimDurationDelta {
    pub name: String,
    pub old_duration: f32,
    pub new_duration: f32,
    pub old_looped: bool,
    pub new_looped: bool,
}

/// Semantic structural diff between two rig revisions (`old` -> `new`).
#[derive(Debug, Clone)]
pub struct RigDiff {
    pub old_name: String,
    pub new_name: String,
    pub bones_added: Vec<String>,
    pub bones_removed: Vec<String>,
    pub bones_modified: Vec<BoneDiff>,
    pub slots_added: Vec<String>,
    pub slots_removed: Vec<String>,
    pub slots_modified: Vec<SlotDiff>,
    pub mesh_deltas: Vec<MeshDelta>,
    pub vertex_delta: isize,
    pub triangle_delta: isize,
    pub constraints_added: Vec<String>,
    pub constraints_removed: Vec<String>,
    pub skins_added: Vec<String>,
    pub skins_removed: Vec<String>,
    pub anims_added: Vec<String>,
    pub anims_removed: Vec<String>,
    pub anims_modified: Vec<AnimDurationDelta>,
    pub hitboxes_delta: isize,
    pub points_delta: isize,
    pub events_delta: isize,
    pub path_timelines_delta: isize,
    pub physics_timelines_delta: isize,
    pub param_grids_delta: isize,
    pub warp_deformers_delta: isize,
}

impl RigDiff {
    pub fn is_empty(&self) -> bool {
        self.bones_added.is_empty()
            && self.bones_removed.is_empty()
            && self.bones_modified.is_empty()
            && self.slots_added.is_empty()
            && self.slots_removed.is_empty()
            && self.slots_modified.is_empty()
            && self.mesh_deltas.is_empty()
            && self.vertex_delta == 0
            && self.triangle_delta == 0
            && self.constraints_added.is_empty()
            && self.constraints_removed.is_empty()
            && self.skins_added.is_empty()
            && self.skins_removed.is_empty()
            && self.anims_added.is_empty()
            && self.anims_removed.is_empty()
            && self.anims_modified.is_empty()
            && self.hitboxes_delta == 0
            && self.points_delta == 0
            && self.events_delta == 0
            && self.path_timelines_delta == 0
            && self.physics_timelines_delta == 0
            && self.param_grids_delta == 0
            && self.warp_deformers_delta == 0
    }

    pub fn to_json(&self) -> JsonValue {
        let str_arr = |xs: &[String]| {
            JsonValue::Array(xs.iter().map(|s| JsonValue::String(s.clone())).collect())
        };
        let opt_str = |o: &Option<String>| {
            o.as_ref()
                .map_or(JsonValue::Null, |s| JsonValue::String(s.clone()))
        };
        let bones_mod = JsonValue::Array(
            self.bones_modified
                .iter()
                .map(|b| {
                    let mut f = vec![
                        ("name", JsonValue::String(b.name.clone())),
                        ("transformChanged", JsonValue::Bool(b.transform_changed)),
                    ];
                    if let Some((op, np)) = &b.parent_changed {
                        f.push((
                            "parentChanged",
                            JsonValue::obj(vec![("old", opt_str(op)), ("new", opt_str(np))]),
                        ));
                    }
                    JsonValue::obj(f)
                })
                .collect(),
        );
        let slots_mod = JsonValue::Array(
            self.slots_modified
                .iter()
                .map(|s| {
                    let mut f = vec![("name", JsonValue::String(s.name.clone()))];
                    if let Some((oa, na)) = &s.attachment_changed {
                        f.push((
                            "attachmentChanged",
                            JsonValue::obj(vec![("old", opt_str(oa)), ("new", opt_str(na))]),
                        ));
                    }
                    if let Some((ob, nb)) = &s.blend_changed {
                        f.push((
                            "blendChanged",
                            JsonValue::obj(vec![
                                ("old", JsonValue::String(ob.clone())),
                                ("new", JsonValue::String(nb.clone())),
                            ]),
                        ));
                    }
                    JsonValue::obj(f)
                })
                .collect(),
        );
        let meshes = JsonValue::Array(
            self.mesh_deltas
                .iter()
                .map(|m| {
                    JsonValue::obj(vec![
                        ("slot", JsonValue::String(m.slot.clone())),
                        ("attachment", JsonValue::String(m.attachment.clone())),
                        ("oldVerts", JsonValue::int(m.old_verts as i64)),
                        ("newVerts", JsonValue::int(m.new_verts as i64)),
                        ("oldTris", JsonValue::int(m.old_tris as i64)),
                        ("newTris", JsonValue::int(m.new_tris as i64)),
                    ])
                })
                .collect(),
        );
        let anims_mod = JsonValue::Array(
            self.anims_modified
                .iter()
                .map(|a| {
                    JsonValue::obj(vec![
                        ("name", JsonValue::String(a.name.clone())),
                        ("oldDuration", JsonValue::num(a.old_duration)),
                        ("newDuration", JsonValue::num(a.new_duration)),
                        ("oldLooped", JsonValue::Bool(a.old_looped)),
                        ("newLooped", JsonValue::Bool(a.new_looped)),
                    ])
                })
                .collect(),
        );

        JsonValue::obj(vec![
            ("oldName", JsonValue::String(self.old_name.clone())),
            ("newName", JsonValue::String(self.new_name.clone())),
            ("identical", JsonValue::Bool(self.is_empty())),
            (
                "bones",
                JsonValue::obj(vec![
                    ("added", str_arr(&self.bones_added)),
                    ("removed", str_arr(&self.bones_removed)),
                    ("modified", bones_mod),
                ]),
            ),
            (
                "slots",
                JsonValue::obj(vec![
                    ("added", str_arr(&self.slots_added)),
                    ("removed", str_arr(&self.slots_removed)),
                    ("modified", slots_mod),
                ]),
            ),
            (
                "geometry",
                JsonValue::obj(vec![
                    ("vertexDelta", JsonValue::int(self.vertex_delta as i64)),
                    ("triangleDelta", JsonValue::int(self.triangle_delta as i64)),
                    ("meshDeltas", meshes),
                ]),
            ),
            (
                "constraints",
                JsonValue::obj(vec![
                    ("added", str_arr(&self.constraints_added)),
                    ("removed", str_arr(&self.constraints_removed)),
                ]),
            ),
            (
                "skins",
                JsonValue::obj(vec![
                    ("added", str_arr(&self.skins_added)),
                    ("removed", str_arr(&self.skins_removed)),
                ]),
            ),
            (
                "animations",
                JsonValue::obj(vec![
                    ("added", str_arr(&self.anims_added)),
                    ("removed", str_arr(&self.anims_removed)),
                    ("modified", anims_mod),
                ]),
            ),
            ("hitboxesDelta", JsonValue::int(self.hitboxes_delta as i64)),
            ("pointsDelta", JsonValue::int(self.points_delta as i64)),
            ("eventsDelta", JsonValue::int(self.events_delta as i64)),
            (
                "pathTimelinesDelta",
                JsonValue::int(self.path_timelines_delta as i64),
            ),
            (
                "physicsTimelinesDelta",
                JsonValue::int(self.physics_timelines_delta as i64),
            ),
            ("paramGridsDelta", JsonValue::int(self.param_grids_delta as i64)),
            (
                "warpDeformersDelta",
                JsonValue::int(self.warp_deformers_delta as i64),
            ),
        ])
    }

    pub fn format_human(&self) -> String {
        use std::fmt::Write as _;
        let mut s = format!("tendo diff: {} -> {}\n", self.old_name, self.new_name);
        if self.is_empty() {
            s.push_str("  (no semantic changes)\n");
            return s;
        }
        let push_list = |out: &mut String, prefix: &str, items: &[String]| {
            for it in items {
                out.push_str(prefix);
                out.push_str(it);
                out.push('\n');
            }
        };
        if !self.bones_added.is_empty()
            || !self.bones_removed.is_empty()
            || !self.bones_modified.is_empty()
        {
            let _ = writeln!(
                s,
                "  bones: +{} -{} ~{}",
                self.bones_added.len(),
                self.bones_removed.len(),
                self.bones_modified.len()
            );
            push_list(&mut s, "    + bone ", &self.bones_added);
            push_list(&mut s, "    - bone ", &self.bones_removed);
            for bm in &self.bones_modified {
                let _ = writeln!(s, "    ~ bone {}", bm.name);
            }
        }
        if !self.slots_added.is_empty()
            || !self.slots_removed.is_empty()
            || !self.slots_modified.is_empty()
        {
            let _ = writeln!(
                s,
                "  slots: +{} -{} ~{}",
                self.slots_added.len(),
                self.slots_removed.len(),
                self.slots_modified.len()
            );
            push_list(&mut s, "    + slot ", &self.slots_added);
            push_list(&mut s, "    - slot ", &self.slots_removed);
            for sm in &self.slots_modified {
                let _ = writeln!(s, "    ~ slot {}", sm.name);
            }
        }
        if self.vertex_delta != 0 || self.triangle_delta != 0 || !self.mesh_deltas.is_empty() {
            let _ = writeln!(
                s,
                "  geometry: verts {:+}, tris {:+} ({} meshes)",
                self.vertex_delta,
                self.triangle_delta,
                self.mesh_deltas.len()
            );
        }
        if !self.constraints_added.is_empty() || !self.constraints_removed.is_empty() {
            push_list(&mut s, "  + constraint ", &self.constraints_added);
            push_list(&mut s, "  - constraint ", &self.constraints_removed);
        }
        if !self.skins_added.is_empty() || !self.skins_removed.is_empty() {
            push_list(&mut s, "  + skin ", &self.skins_added);
            push_list(&mut s, "  - skin ", &self.skins_removed);
        }
        if !self.anims_added.is_empty()
            || !self.anims_removed.is_empty()
            || !self.anims_modified.is_empty()
        {
            push_list(&mut s, "  + anim ", &self.anims_added);
            push_list(&mut s, "  - anim ", &self.anims_removed);
            for am in &self.anims_modified {
                let _ = writeln!(
                    s,
                    "  ~ anim {} ({:.2}s -> {:.2}s)",
                    am.name, am.old_duration, am.new_duration
                );
            }
        }
        if self.hitboxes_delta != 0
            || self.points_delta != 0
            || self.events_delta != 0
            || self.path_timelines_delta != 0
            || self.physics_timelines_delta != 0
            || self.param_grids_delta != 0
            || self.warp_deformers_delta != 0
        {
            let _ = writeln!(
                s,
                "  extras: hitboxes {:+}, points {:+}, events {:+}, pathTimelines {:+}, physicsTimelines {:+}, paramGrids {:+}, warpDeformers {:+}",
                self.hitboxes_delta,
                self.points_delta,
                self.events_delta,
                self.path_timelines_delta,
                self.physics_timelines_delta,
                self.param_grids_delta,
                self.warp_deformers_delta
            );
        }
        s
    }
}

fn collect_constraint_labels(rig: &RigAsset) -> Vec<String> {
    let mut v = Vec::new();
    for c in &rig.constraints.ik {
        v.push(format!("ik:{}", c.name));
    }
    for c in &rig.constraints.fabrik {
        v.push(format!("fabrik:{}", c.name));
    }
    for c in &rig.constraints.transform {
        v.push(format!("transform:{}", c.name));
    }
    for c in &rig.constraints.path {
        v.push(format!("path:{}", c.name));
    }
    for c in &rig.constraints.physics {
        v.push(format!("physics:{}", c.name));
    }
    for c in &rig.physics_chains {
        v.push(format!("secondary_physics:{}", c.name));
    }
    crate::math::compact_sort(&mut v);
    v.dedup();
    v
}

fn collect_mesh_counts(rig: &RigAsset) -> Vec<(&str, &str, usize, usize)> {
    let mut out = Vec::new();
    for ((slot, att), a) in &rig.skeleton.default_skin.attachments {
        if let Attachment::Mesh(m) = a {
            out.push((slot.as_str(), att.as_str(), m.vertices.len(), m.triangles.len()));
        }
    }
    crate::math::compact_sort_by(&mut out, |a, b| (a.0, a.1).cmp(&(b.0, b.1)));
    out
}

/// Compute a semantic structural & animation revision diff between `old` and `new`.
pub fn diff_rigs(old: &RigAsset, new: &RigAsset) -> RigDiff {
    let old_info = inspect_rig(old);
    let new_info = inspect_rig(new);

    // 1. Bones (linear lookup avoids extra HashMap monomorphizations)
    let mut bones_added = Vec::new();
    let mut bones_removed = Vec::new();
    let mut bones_modified = Vec::new();
    for b in &new.skeleton.bones {
        if old.skeleton.find_bone(&b.name).is_none() {
            bones_added.push(b.name.clone());
        }
    }
    for ob in &old.skeleton.bones {
        let Some(ni) = new.skeleton.find_bone(&ob.name) else {
            bones_removed.push(ob.name.clone());
            continue;
        };
        let nb = &new.skeleton.bones[ni];
        let op = ob.parent.and_then(|pi| old.skeleton.bones.get(pi)).map(|p| p.name.clone());
        let np = nb.parent.and_then(|pi| new.skeleton.bones.get(pi)).map(|p| p.name.clone());
        let parent_changed = (op != np).then_some((op, np));
        let transform_changed = (ob.x - nb.x).abs() > 1e-3
            || (ob.y - nb.y).abs() > 1e-3
            || (ob.rotation - nb.rotation).abs() > 1e-3
            || (ob.length - nb.length).abs() > 1e-3
            || (ob.scale_x - nb.scale_x).abs() > 1e-3
            || (ob.scale_y - nb.scale_y).abs() > 1e-3;
        if parent_changed.is_some() || transform_changed {
            bones_modified.push(BoneDiff {
                name: ob.name.clone(),
                parent_changed,
                transform_changed,
            });
        }
    }

    // 2. Slots
    let mut slots_added = Vec::new();
    let mut slots_removed = Vec::new();
    let mut slots_modified = Vec::new();
    for s in &new.skeleton.slots {
        if old.skeleton.find_slot(&s.name).is_none() {
            slots_added.push(s.name.clone());
        }
    }
    for os in &old.skeleton.slots {
        let Some(ni) = new.skeleton.find_slot(&os.name) else {
            slots_removed.push(os.name.clone());
            continue;
        };
        let ns = &new.skeleton.slots[ni];
        let attachment_changed = (os.attachment != ns.attachment)
            .then_some((os.attachment.clone(), ns.attachment.clone()));
        let blend_changed = (os.blend != ns.blend).then_some((
            os.blend.as_spine_str().to_string(),
            ns.blend.as_spine_str().to_string(),
        ));
        if attachment_changed.is_some() || blend_changed.is_some() {
            slots_modified.push(SlotDiff {
                name: os.name.clone(),
                attachment_changed,
                blend_changed,
            });
        }
    }

    // 3. Mesh geometry deltas (sorted merge walk)
    let old_meshes = collect_mesh_counts(old);
    let new_meshes = collect_mesh_counts(new);
    let mut mesh_deltas = Vec::new();
    let (mut oi, mut ni) = (0usize, 0usize);
    while oi < old_meshes.len() || ni < new_meshes.len() {
        let take_old = match (old_meshes.get(oi), new_meshes.get(ni)) {
            (Some(a), Some(b)) => (a.0, a.1).cmp(&(b.0, b.1)),
            (Some(_), None) => std::cmp::Ordering::Less,
            (None, Some(_)) => std::cmp::Ordering::Greater,
            (None, None) => break,
        };
        match take_old {
            std::cmp::Ordering::Less => {
                let (s, a, ov, ot) = old_meshes[oi];
                mesh_deltas.push(MeshDelta {
                    slot: s.into(),
                    attachment: a.into(),
                    old_verts: ov,
                    new_verts: 0,
                    old_tris: ot,
                    new_tris: 0,
                });
                oi += 1;
            }
            std::cmp::Ordering::Greater => {
                let (s, a, nv, nt) = new_meshes[ni];
                mesh_deltas.push(MeshDelta {
                    slot: s.into(),
                    attachment: a.into(),
                    old_verts: 0,
                    new_verts: nv,
                    old_tris: 0,
                    new_tris: nt,
                });
                ni += 1;
            }
            std::cmp::Ordering::Equal => {
                let (s, a, ov, ot) = old_meshes[oi];
                let (_, _, nv, nt) = new_meshes[ni];
                if ov != nv || ot != nt {
                    mesh_deltas.push(MeshDelta {
                        slot: s.into(),
                        attachment: a.into(),
                        old_verts: ov,
                        new_verts: nv,
                        old_tris: ot,
                        new_tris: nt,
                    });
                }
                oi += 1;
                ni += 1;
            }
        }
    }

    // 4. Constraints
    let old_c = collect_constraint_labels(old);
    let new_c = collect_constraint_labels(new);
    let constraints_added: Vec<String> = new_c
        .iter()
        .filter(|x| old_c.binary_search(x).is_err())
        .cloned()
        .collect();
    let constraints_removed: Vec<String> = old_c
        .iter()
        .filter(|x| new_c.binary_search(x).is_err())
        .cloned()
        .collect();

    // 5. Skins
    let mut skins_added: Vec<String> = new_info
        .skin_names
        .iter()
        .filter(|s| !old_info.skin_names.contains(s))
        .cloned()
        .collect();
    let mut skins_removed: Vec<String> = old_info
        .skin_names
        .iter()
        .filter(|s| !new_info.skin_names.contains(s))
        .cloned()
        .collect();
    crate::math::compact_sort(&mut skins_added);
    crate::math::compact_sort(&mut skins_removed);

    // 6. Animations
    let mut anims_added = Vec::new();
    let mut anims_removed = Vec::new();
    let mut anims_modified = Vec::new();
    for a in &new.animations {
        if old.find_animation(&a.name).is_none() {
            anims_added.push(a.name.clone());
        }
    }
    for oa in &old.animations {
        let Some(ni) = new.find_animation(&oa.name) else {
            anims_removed.push(oa.name.clone());
            continue;
        };
        let na = &new.animations[ni];
        if (oa.duration - na.duration).abs() > 1e-3 || oa.looped != na.looped {
            anims_modified.push(AnimDurationDelta {
                name: oa.name.clone(),
                old_duration: oa.duration,
                new_duration: na.duration,
                old_looped: oa.looped,
                new_looped: na.looped,
            });
        }
    }

    RigDiff {
        old_name: old.skeleton.name.clone(),
        new_name: new.skeleton.name.clone(),
        bones_added,
        bones_removed,
        bones_modified,
        slots_added,
        slots_removed,
        slots_modified,
        mesh_deltas,
        vertex_delta: new_info.total_vertices as isize - old_info.total_vertices as isize,
        triangle_delta: new_info.total_triangles as isize - old_info.total_triangles as isize,
        constraints_added,
        constraints_removed,
        skins_added,
        skins_removed,
        anims_added,
        anims_removed,
        anims_modified,
        hitboxes_delta: new_info.hitbox_count as isize - old_info.hitbox_count as isize,
        points_delta: new_info.point_count as isize - old_info.point_count as isize,
        events_delta: new_info.event_count as isize - old_info.event_count as isize,
        path_timelines_delta: new_info.path_timeline_count as isize
            - old_info.path_timeline_count as isize,
        physics_timelines_delta: new_info.physics_timeline_count as isize
            - old_info.physics_timeline_count as isize,
        param_grids_delta: new_info.param_grid_count as isize - old_info.param_grid_count as isize,
        warp_deformers_delta: new_info.warp_deformer_count as isize
            - old_info.warp_deformer_count as isize,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::animation::AnimationClip;
    use crate::atlas::pack_atlas;
    use crate::image::{LayerImage, RgbaImage};
    use crate::math::{Color, Vec2};
    use crate::mesh_gen::{MeshGenConfig, generate_mesh_from_image};
    use crate::physics::PhysicsChainData;
    use crate::skeleton::{BoneData, MeshAttachment, SkeletonData, SlotData};
    use crate::skinning::bind_rigid_to_bone;

    #[test]
    fn eval_detects_loop_pop_uv_oob_hyper_stretch_and_autofix_heals_all() {
        let mut img = RgbaImage::new(64, 64);
        for y in 12..52 {
            for x in 12..52 {
                img.set_pixel(x, y, [120, 200, 240, 255]);
            }
        }
        let layers = vec![LayerImage {
            name: "part".into(),
            offset_x: 0,
            offset_y: 0,
            opacity: 1.0,
            visible: true,
            image: img.clone(),
        }];
        let atlas = pack_atlas("a.png", &layers, 2, true, false).unwrap();
        let (trimmed, _, _) = img.trim_transparent(2);
        let generated = generate_mesh_from_image(&trimmed, &MeshGenConfig::default());

        let mut skel = SkeletonData::new("buggy");
        let root = skel.add_bone(BoneData::new("root", None).with_length(30.0));
        skel.add_slot(SlotData::new("part", root));
        skel.compute_bind_poses();

        let mut uvs = generated.uvs;
        uvs[0] = Vec2::new(-0.2, 1.3); // deliberate UV out-of-bounds!
        let mut mesh = MeshAttachment {
            name: "part".into(),
            region_name: "part".into(),
            width: trimmed.width as f32,
            height: trimmed.height as f32,
            vertices: generated
                .vertices
                .iter()
                .map(|&p| Vec2::new(p.x - 20.0, 20.0 - p.y))
                .collect(),
            uvs,
            triangles: generated.triangles,
            hull_len: generated.hull_len,
            weights: Vec::new(),
            skinning: SkinningMode::Lbs,
            blendshapes: Vec::new(),
            color: Color::WHITE,
        };
        bind_rigid_to_bone(&skel, &mut mesh, root);
        skel.default_skin.insert("part", Attachment::Mesh(mesh));

        // Deliberate loop seam jump (0° -> 45°) and extreme bone stretch (scale=3.5)
        let mut broken_anim = AnimationClip::new("broken_loop", 1.0, true);
        broken_anim.add_rotate(
            root,
            vec![
                ScalarKeyframe::new(0.0, 0.0, Curve::Linear),
                ScalarKeyframe::new(1.0, 45.0, Curve::Linear),
            ],
        );
        broken_anim.add_scale(
            root,
            vec![
                Vec2Keyframe::new(0.0, 1.0, 1.0, Curve::Linear),
                Vec2Keyframe::new(0.5, 3.5, 1.0, Curve::Linear),
                Vec2Keyframe::new(1.0, 1.0, 1.0, Curve::Linear),
            ],
        );

        let mut phys = PhysicsChainData::new("bad_phys", vec![root]);
        phys.damping = 0.01; // deliberate instability

        let mut rig = RigAsset {
            skeleton: skel,
            constraints: Default::default(),
            physics_chains: vec![phys],
            animations: vec![broken_anim],
        };

        let before = evaluate_rig(&rig, &atlas, 12);
        assert!(!before.passed, "buggy rig should fail eval: {before:?}");
        assert!(before.issues.len() >= 4, "issues={:?}", before.issues);

        let after = evaluate_and_autofix(&mut rig, &atlas, 12);
        assert!(
            after.passed && after.score == 100,
            "autofix should heal all issues: {after:?}"
        );
        assert!(after.fixes_applied.len() >= 4);
    }

    #[test]
    fn inspect_rig_reports_complete_zero_render_telemetry() {
        use crate::deformer::WarpDeformer;
        use crate::skeleton::{BoundingBoxAttachment, PointAttachment, Skin};

        let mut skel = SkeletonData::new("hero_inspect");
        let root = skel.add_bone(BoneData::new("root", None));
        let torso = skel.add_bone(BoneData::new("torso", Some(root)));
        let arm = skel.add_bone(BoneData::new("arm", Some(torso)));
        let hand = skel.add_bone(BoneData::new("hand", Some(arm)));
        skel.add_slot(SlotData::new("hurtbox", torso));
        skel.add_slot(SlotData::new("muzzle", hand));
        skel.default_skin.insert(
            "hurtbox",
            Attachment::BoundingBox(BoundingBoxAttachment {
                name: "hurtbox".into(),
                vertices: vec![Vec2::ZERO, Vec2::new(10.0, 0.0), Vec2::new(5.0, 10.0)],
                weights: Vec::new(),
            }),
        );
        skel.default_skin.insert(
            "muzzle",
            Attachment::Point(PointAttachment::new("muzzle", 8.0, 0.0, 0.0)),
        );
        skel.add_skin(Skin::new("alt_gold"));
        skel.add_warp_deformer(WarpDeformer::new(
            "cape_cage",
            3,
            3,
            Vec2::new(-20.0, -20.0),
            Vec2::new(20.0, 20.0),
            vec!["hurtbox".into()],
        ));
        skel.compute_bind_poses();

        let mut clip = AnimationClip::new("idle", 1.2, true);
        clip.add_event(crate::animation::EventKeyframe::new(0.6, "step"));

        let rig = RigAsset {
            skeleton: skel,
            constraints: crate::constraints::ConstraintRig::default(),
            physics_chains: Vec::new(),
            animations: vec![clip],
        };
        let info = inspect_rig(&rig);
        assert_eq!(info.bone_count, 4);
        assert_eq!(info.max_bone_depth, 4);
        assert_eq!(info.hitbox_count, 1);
        assert_eq!(info.point_count, 1);
        assert_eq!(info.event_count, 1);
        assert_eq!(info.warp_deformer_count, 1);
        assert_eq!(info.skin_names, vec!["default", "alt_gold"]);
        let j = info.to_json();
        assert_eq!(j.get("maxBoneDepth").and_then(|v| v.as_i64()), Some(4));
        assert_eq!(j.get("points").and_then(|v| v.as_i64()), Some(1));
        assert_eq!(j.get("hitboxes").and_then(|v| v.as_i64()), Some(1));
        assert!(info.format_human().contains("hero_inspect"));
    }

    #[test]
    fn diff_rigs_detects_bone_slot_constraint_skin_anim_and_extra_deltas() {
        use crate::skeleton::{BlendMode, PointAttachment, Skin};

        let mut old_s = SkeletonData::new("hero_v1");
        let r1 = old_s.add_bone(BoneData::new("root", None));
        let t1 = old_s.add_bone(BoneData::new("torso", Some(r1)).with_pos(0.0, 20.0));
        let _old_only = old_s.add_bone(BoneData::new("tail", Some(r1)));
        old_s.add_slot(SlotData::new("body", t1));
        old_s.compute_bind_poses();
        let old_rig = RigAsset {
            skeleton: old_s,
            constraints: Default::default(),
            physics_chains: Vec::new(),
            animations: vec![AnimationClip::new("idle", 1.0, true)],
        };

        let mut new_s = SkeletonData::new("hero_v2");
        let r2 = new_s.add_bone(BoneData::new("root", None));
        let t2 = new_s.add_bone(BoneData::new("torso", Some(r2)).with_pos(0.0, 25.0)); // moved
        let h2 = new_s.add_bone(BoneData::new("head", Some(t2)).with_pos(0.0, 40.0)); // added
        let mut s_body = SlotData::new("body", t2);
        s_body.blend = BlendMode::Additive; // changed blend
        new_s.add_slot(s_body);
        new_s.add_slot(SlotData::new("muzzle", h2)); // added slot
        new_s.default_skin.insert(
            "muzzle",
            Attachment::Point(PointAttachment::new("muzzle", 5.0, 0.0, 0.0)),
        );
        new_s.add_skin(Skin::new("neon"));
        new_s.compute_bind_poses();
        let new_rig = RigAsset {
            skeleton: new_s,
            constraints: Default::default(),
            physics_chains: vec![PhysicsChainData::new("hair_phys", vec![h2])],
            animations: vec![
                AnimationClip::new("idle", 1.5, true), // duration shifted
                AnimationClip::new("slash", 0.8, false), // added anim
            ],
        };

        let d = diff_rigs(&old_rig, &new_rig);
        assert!(!d.is_empty());
        assert_eq!(d.bones_added, vec!["head"]);
        assert_eq!(d.bones_removed, vec!["tail"]);
        assert_eq!(d.bones_modified.len(), 1);
        assert!(d.bones_modified[0].transform_changed);
        assert_eq!(d.slots_added, vec!["muzzle"]);
        assert_eq!(d.slots_modified.len(), 1);
        assert_eq!(d.constraints_added, vec!["secondary_physics:hair_phys"]);
        assert_eq!(d.skins_added, vec!["neon"]);
        assert_eq!(d.anims_added, vec!["slash"]);
        assert_eq!(d.anims_modified.len(), 1);
        assert_eq!(d.points_delta, 1);

        let j = d.to_json();
        assert_eq!(j.get("identical").and_then(|v| v.as_bool()), Some(false));
        assert_eq!(j.get("pointsDelta").and_then(|v| v.as_i64()), Some(1));
        assert!(d.format_human().contains("+ bone head"));
        assert!(diff_rigs(&old_rig, &old_rig).is_empty());
    }

    #[test]
    fn motion_qa_auditor_passes_clean_loop_and_flags_seam_pop_spike_dead_bone_and_empty_slot() {
        let mut clean_s = SkeletonData::new("clean_runner");
        let root = clean_s.add_bone(BoneData::new("root", None).with_length(15.0));
        let leg = clean_s.add_bone(BoneData::new("leg", Some(root)).with_length(25.0));
        clean_s.add_slot(SlotData::new("leg_slot", leg));
        clean_s.compute_bind_poses();
        let mut clean_clip = AnimationClip::new("walk", 1.0, true);
        clean_clip.add_rotate(
            leg,
            vec![
                ScalarKeyframe::new(0.0, 20.0, Curve::EASE_IN_OUT),
                ScalarKeyframe::new(0.5, -20.0, Curve::EASE_IN_OUT),
                ScalarKeyframe::new(1.0, 20.0, Curve::Linear),
            ],
        );
        let clean_rig = RigAsset {
            skeleton: clean_s,
            constraints: Default::default(),
            physics_chains: Vec::new(),
            animations: vec![clean_clip],
        };
        let qa_clean = audit_motion_qa(&clean_rig);
        assert!(!qa_clean.loop_pop, "clean loop should have loop_pop == false");
        assert!(qa_clean.loop_seam_issues.is_empty());
        assert!(qa_clean.angular_spikes.is_empty());
        assert!(qa_clean.dead_bones.is_empty());
        assert!(qa_clean.empty_slots.is_empty());

        let mut bad_s = SkeletonData::new("buggy_rig");
        let r = bad_s.add_bone(BoneData::new("root", None).with_length(10.0));
        let arm = bad_s.add_bone(BoneData::new("arm", Some(r)).with_length(20.0));
        let _dead = bad_s.add_bone(BoneData::new("unused_leaf", Some(r)).with_length(10.0));
        let mut empty_sl = SlotData::new("ghost_slot", arm);
        empty_sl.attachment = None;
        bad_s.add_slot(empty_sl);
        bad_s.compute_bind_poses();

        let mut bad_clip = AnimationClip::new("glitch", 1.0, true);
        bad_clip.add_rotate(
            arm,
            vec![
                ScalarKeyframe::new(0.0, 0.0, Curve::Stepped),
                ScalarKeyframe::new(0.5, 140.0, Curve::Linear),
                ScalarKeyframe::new(1.0, 140.0, Curve::Linear),
            ],
        );
        let bad_rig = RigAsset {
            skeleton: bad_s,
            constraints: Default::default(),
            physics_chains: Vec::new(),
            animations: vec![bad_clip],
        };
        let qa_bad = audit_motion_qa(&bad_rig);
        assert!(qa_bad.loop_pop, "broken loop must trigger loop_pop == true");
        assert!(!qa_bad.loop_seam_issues.is_empty());
        assert!(!qa_bad.angular_spikes.is_empty(), "140° snap must trigger angular spike");
        assert_eq!(qa_bad.dead_bones, vec!["unused_leaf"]);
        assert_eq!(qa_bad.empty_slots, vec!["ghost_slot"]);

        let info = inspect_rig(&bad_rig).to_json();
        assert_eq!(
            info.get("motionQa").and_then(|m| m.get("loopPop")).and_then(|v| v.as_bool()),
            Some(true)
        );
    }

    #[test]
    fn audit_draw_calls_counts_blend_switches_clipping_breaks_and_vertices() {
        use crate::skeleton::{BlendMode, ClippingAttachment, RegionAttachment};
        let mk_reg = |n: &str| {
            Attachment::Region(RegionAttachment {
                name: n.into(),
                region_name: n.into(),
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

        let mut skel = SkeletonData::new("gpu_test");
        let root = skel.add_bone(BoneData::new("root", None));
        let specs = [
            ("bg", BlendMode::Normal),
            ("glow", BlendMode::Additive),
            ("body", BlendMode::Normal),
            ("mask", BlendMode::Normal),
            ("eye", BlendMode::Normal),
            ("hair", BlendMode::Normal),
        ];
        for (name, bm) in specs {
            let mut sd = SlotData::new(name, root);
            sd.blend = bm;
            sd.attachment = Some(name.into());
            skel.add_slot(sd);
            if name == "mask" {
                skel.default_skin.insert(
                    name,
                    Attachment::Clipping(ClippingAttachment {
                        name: name.into(),
                        end_slot: "eye".into(),
                        vertices: vec![Vec2::ZERO, Vec2::new(10.0, 0.0), Vec2::new(5.0, 10.0)],
                        weights: Vec::new(),
                        blendshapes: Vec::new(),
                    }),
                );
            } else {
                skel.default_skin.insert(name, mk_reg(name));
            }
        }
        skel.compute_bind_poses();
        let rig = RigAsset {
            skeleton: skel,
            constraints: Default::default(),
            physics_chains: Vec::new(),
            animations: Vec::new(),
        };

        let dc = audit_draw_calls(&rig);
        assert_eq!(dc.blend_mode_switches, 2); // Normal->Additive, Additive->Normal
        assert_eq!(dc.clipping_count, 1);
        // bg(1) + glow(2) + body(3) + mask(4) + eye(5) + hair(6)
        assert_eq!(dc.estimated_draw_calls, 6);
        assert_eq!(dc.break_slots, vec!["glow", "body", "mask"]);
    }

    #[test]
    fn estimate_rig_budget_computes_ram_rgba8_mipmap_and_astc4x4_vram_accurately() {
        use crate::animation::{AnimationClip, Curve, ScalarKeyframe};
        use crate::atlas::TextureAtlas;
        use crate::image::RgbaImage;
        use crate::math::{Color, Vec2};
        use crate::skeleton::{BoneData, MeshAttachment, SkeletonData, SkinningMode, SlotData};

        let mut skel = SkeletonData::new("mobile_hero");
        let root = skel.add_bone(BoneData::new("root", None));
        skel.add_slot(SlotData::new("body", root));
        skel.default_skin.insert(
            "body",
            Attachment::Mesh(MeshAttachment {
                name: "body".into(),
                region_name: "body".into(),
                width: 64.0,
                height: 64.0,
                vertices: vec![Vec2::ZERO, Vec2::new(64.0, 0.0), Vec2::new(64.0, 64.0), Vec2::new(0.0, 64.0)],
                uvs: vec![Vec2::ZERO, Vec2::new(1.0, 0.0), Vec2::new(1.0, 1.0), Vec2::new(0.0, 1.0)],
                triangles: vec![[0, 1, 2], [0, 2, 3]],
                hull_len: 4,
                weights: Vec::new(),
                skinning: SkinningMode::Lbs,
                blendshapes: Vec::new(),
                color: Color::WHITE,
            }),
        );
        skel.compute_bind_poses();
        let mut clip = AnimationClip::new("idle", 1.0, true);
        clip.add_rotate(root, vec![ScalarKeyframe::new(0.0, 0.0, Curve::Linear), ScalarKeyframe::new(1.0, 10.0, Curve::Linear)]);
        let rig = RigAsset {
            skeleton: skel,
            constraints: Default::default(),
            physics_chains: Vec::new(),
            animations: vec![clip],
        };
        let mut atlas = TextureAtlas::empty("hero.png");
        atlas.image = RgbaImage::new(512, 256);

        let b = estimate_rig_budget(&rig, Some(&atlas));
        assert!(b.skeleton_ram_bytes > 0 && b.animation_ram_bytes > 0);
        assert_eq!(b.total_ram_bytes, b.skeleton_ram_bytes + b.animation_ram_bytes);
        assert_eq!(b.max_mesh_vertices, 4);
        assert_eq!(b.max_mesh_triangles, 2);
        assert_eq!(b.estimated_draw_calls, 1);
        // 512x256 RGBA8 = 524,288 B; mipmap 4/3 = 699,050 B; ASTC 4x4 (128x64x16) = 131,072 B
        assert_eq!(b.vram_rgba8_bytes, 512 * 256 * 4);
        assert_eq!(b.vram_rgba8_mipmap_bytes, (512 * 256 * 4 * 4) / 3);
        assert_eq!(b.vram_astc4x4_bytes, 128 * 64 * 16);
    }

    #[test]
    fn inspect_rig_includes_budget_telemetry_and_worst_case_skin_mesh_counts() {
        use crate::math::{Color, Vec2};
        use crate::skeleton::{BoneData, MeshAttachment, SkeletonData, Skin, SkinningMode, SlotData};

        let mut skel = SkeletonData::new("skinned_budget");
        let root = skel.add_bone(BoneData::new("root", None));
        skel.add_slot(SlotData::new("armor", root));
        let mk_mesh = |nv: usize| {
            Attachment::Mesh(MeshAttachment {
                name: "armor".into(),
                region_name: "armor".into(),
                width: 32.0,
                height: 32.0,
                vertices: vec![Vec2::ZERO; nv],
                uvs: vec![Vec2::ZERO; nv],
                triangles: vec![[0, 1, 2]; nv.saturating_sub(2)],
                hull_len: 3,
                weights: Vec::new(),
                skinning: SkinningMode::Lbs,
                blendshapes: Vec::new(),
                color: Color::WHITE,
            })
        };
        skel.default_skin.insert("armor", mk_mesh(4));
        let mut heavy = Skin::new("heavy_plate");
        heavy.insert("armor", mk_mesh(18));
        skel.skins.push(heavy);
        skel.compute_bind_poses();
        let rig = RigAsset {
            skeleton: skel,
            constraints: Default::default(),
            physics_chains: Vec::new(),
            animations: Vec::new(),
        };

        let ins = inspect_rig_with_atlas(&rig, None);
        assert_eq!(ins.budget.max_mesh_vertices, 18);
        assert_eq!(ins.budget.max_mesh_triangles, 16);
        let jv = ins.to_json();
        let bj = jv.get("budget").expect("inspect JSON must contain budget field");
        assert_eq!(bj.get("maxMeshVertices").and_then(|v| v.as_i64()), Some(18));
    }

    #[test]
    fn inspect_and_budget_json_consistency_on_empty_rig() {
        let mut skel = SkeletonData::new("minimal");
        skel.add_bone(BoneData::new("root", None));
        skel.compute_bind_poses();
        let rig = RigAsset {
            skeleton: skel,
            constraints: Default::default(),
            physics_chains: Vec::new(),
            animations: Vec::new(),
        };
        let ins = inspect_rig_with_atlas(&rig, None);
        assert_eq!(ins.bone_count, 1);
        assert_eq!(ins.slot_count, 0);
        assert_eq!(ins.budget.vram_rgba8_bytes, 0);
        assert!(ins.budget.total_ram_bytes > 0);
        let j = ins.to_json();
        assert_eq!(j.get("bones").and_then(|v| v.as_i64()), Some(1));
        assert!(j.get("motionQa").is_some());
    }
}
