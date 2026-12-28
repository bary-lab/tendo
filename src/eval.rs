//! Automated animation quality diagnostics & self-healing (`eval --autofix`).
//!
//! Detects and fixes 6 core 2D rigging & animation production defects:
//! 1. Mesh triangle inversion / hull self-intersection
//! 2. Skinning tearing / pinching (edge length stretch/collapse ratio) & unnormalized weights
//! 3. Extreme bone hyper-stretching / scale collapse
//! 4. Loop seam discontinuities (frame 0 vs frame N pop)
//! 5. Texture UV out-of-bounds & insufficient atlas anti-bleed padding
//! 6. Secondary physics instability / under-damped oscillation

use std::collections::HashSet;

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
            Self::TextureBleedOrUvOob => "texture_bleed_or_uv_oob",
            Self::PhysicsUnstable => "physics_unstable",
        }
    }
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
    pub event_count: usize,
    pub param_grid_count: usize,
    pub warp_deformer_count: usize,
    pub atlas: Option<AtlasTelemetry>,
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
            ("events", JsonValue::int(self.event_count as i64)),
            ("paramGrids", JsonValue::int(self.param_grid_count as i64)),
            ("warpDeformers", JsonValue::int(self.warp_deformer_count as i64)),
            ("atlas", atlas_val),
        ])
    }

    pub fn format_human(&self) -> String {
        use std::fmt::Write as _;
        let mut s = String::with_capacity(512);
        let _ = writeln!(
            s,
            "tendo inspect: {} ({:.0}x{:.0} @ {:.0}fps)",
            self.name, self.width, self.height, self.fps
        );
        let _ = writeln!(
            s,
            "  skeleton:   {} bones (max depth {}), {} slots",
            self.bone_count, self.max_bone_depth, self.slot_count
        );
        let _ = writeln!(
            s,
            "  geometry:   {} meshes ({} verts, {} tris), {} regions, {} clippings",
            self.mesh_count,
            self.total_vertices,
            self.total_triangles,
            self.region_count,
            self.clipping_count
        );
        let _ = writeln!(
            s,
            "  gameplay:   {} hitboxes, {} socket points, {} events",
            self.hitbox_count, self.point_count, self.event_count
        );
        let _ = writeln!(
            s,
            "  kinematics: IK={}, FABRIK={}, Transform={}, Path={}, Physics={}, SecondaryPhys={}",
            self.ik_count,
            self.fabrik_count,
            self.transform_count,
            self.path_count,
            self.native_physics_count,
            self.secondary_physics_count
        );
        let _ = writeln!(
            s,
            "  live2d:     {} param grids, {} warp deformers",
            self.param_grid_count, self.warp_deformer_count
        );
        let _ = writeln!(s, "  skins:      [{}]", self.skin_names.join(", "));
        if self.animations.is_empty() {
            let _ = writeln!(s, "  animations: (none)");
        } else {
            let anim_desc: Vec<String> = self
                .animations
                .iter()
                .map(|(n, d, l)| format!("{n} ({d:.2}s{})", if *l { " loop" } else { "" }))
                .collect();
            let _ = writeln!(s, "  animations: {}", anim_desc.join(", "));
        }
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
        s
    }
}

/// Instant zero-render structural inspection of a `RigAsset`.
pub fn inspect_rig(rig: &RigAsset) -> RigInspection {
    inspect_rig_with_atlas(rig, None)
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

    let mut unique_events: HashSet<&str> = skel.events.iter().map(|e| e.name.as_str()).collect();
    for clip in &rig.animations {
        for ev in &clip.events {
            unique_events.insert(ev.name.as_str());
        }
    }

    let animations = rig
        .animations
        .iter()
        .map(|a| (a.name.clone(), a.duration, a.looped))
        .collect();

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
        event_count: unique_events.len(),
        param_grid_count: skel.param_rig.grids.len(),
        warp_deformer_count: skel.warp_deformers.len(),
        atlas: atlas_tel,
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
}
