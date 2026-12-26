//! Showcase 2: **Aether Leviathan** — Bioluminescent fantasy winged creature with
//! articulated flexible gossamer wings and 4 flowing multi-segment tentacles.
//!
//! Highlights:
//! - Articulated 3-bone deformable DQS gossamer wings (near + far with depth shading)
//! - 4 multi-segment flexible tentacles (FABRIK IK + Verlet physics coupling)
//! - Additive pulsing astral aura & glowing core rings
//! - Seamless `fly` and `glide_surge` looping animations

use crate::animation::{
    AnimationClip, ColorKeyframe, Curve, RigAsset, ScalarKeyframe, SlotColorTimeline, Vec2Keyframe,
};
use crate::constraints::{ConstraintRig, FabrikConstraintData};
use crate::image::LayerImage;
use crate::math::{Color, Vec2};
use crate::physics::{PhysicsChainData, PhysicsSolver};
use crate::showcase::{ShowcaseAsset, attach_cdt_layer, pack_showcase_atlas};
use crate::skeleton::{BlendMode, BoneData, SkeletonData, SkinningMode};
use crate::vector::{Brush, Stroke, VectorCanvas, sample_smooth_ribbon};

const CANVAS: u32 = 440;
const HALF: f32 = 220.0;

#[inline]
fn w2c(wx: f32, wy: f32) -> Vec2 {
    Vec2::new(HALF + wx, HALF - wy)
}

fn deep_ink() -> Color {
    Color::from_rgba8(14, 10, 34, 255)
}

fn make_layer(name: &str, cv: VectorCanvas) -> LayerImage {
    LayerImage {
        name: name.to_string(),
        offset_x: 0,
        offset_y: 0,
        opacity: 1.0,
        visible: true,
        image: cv.into_image(),
    }
}

/// Synthesize a flowing bioluminescent tapered tentacle along `pts` with glowing suction nodes.
fn build_tentacle_canvas(pts: &[(Vec2, f32)], front: bool) -> VectorCanvas {
    let mut cv = VectorCanvas::new(CANVAS, CANVAS);
    let shade = if front { 1.0 } else { 0.72 };
    let ribbon: Vec<(Vec2, f32)> = sample_smooth_ribbon(
        &pts.iter()
            .map(|&(p, r)| (w2c(p.x, p.y), r))
            .collect::<Vec<_>>(),
        7,
    );
    let grad = Brush::LinearGradient {
        a: w2c(pts[0].0.x, pts[0].0.y),
        b: w2c(pts.last().unwrap().0.x, pts.last().unwrap().0.y),
        c0: Color::from_rgba8(
            (62.0 * shade) as u8,
            (40.0 * shade) as u8,
            (132.0 * shade) as u8,
            255,
        ),
        c1: Color::from_rgba8(
            (195.0 * shade) as u8,
            (68.0 * shade) as u8,
            (235.0 * shade) as u8,
            245,
        ),
    };
    cv.tapered_ribbon(
        &ribbon,
        Some(&grad),
        Some(Stroke::new(2.0, deep_ink())),
        false,
        false,
    );

    // Bioluminescent aqua ridge line running along tentacle spine
    let glow_spine: Vec<(Vec2, f32)> = ribbon
        .iter()
        .map(|&(p, r)| (p + Vec2::new(0.0, -r * 0.25), (r * 0.28).max(0.8)))
        .collect();
    cv.tapered_ribbon(
        &glow_spine,
        Some(&Brush::Solid(Color::from_rgba8(
            (70.0 * shade) as u8,
            (245.0 * shade) as u8,
            (235.0 * shade) as u8,
            210,
        ))),
        None,
        true,
        true,
    );

    // Glowing node beads along lower edge
    for &(p, r) in pts.iter().skip(1).take(pts.len().saturating_sub(2)) {
        cv.circle(
            w2c(p.x, p.y - r * 0.45),
            (r * 0.34).max(1.8),
            Some(&Brush::Solid(Color::from_rgba8(
                (140.0 * shade) as u8,
                (255.0 * shade) as u8,
                (245.0 * shade) as u8,
                235,
            ))),
            None,
        );
    }
    cv
}

/// Synthesize a layered gossamer dragon-manta wing extending from shoulder `(sx, sy)` outward.
fn build_wing_canvas(shoulder: Vec2, dir_x: f32, is_front: bool) -> VectorCanvas {
    let mut cv = VectorCanvas::new(CANVAS, CANVAS);
    let shade = if is_front { 1.0 } else { 0.74 };
    let sx = shoulder.x;
    let sy = shoulder.y;
    let d = dir_x; // -1 for left-sweeping wing, +1 for right-sweeping wing

    let p_root = Vec2::new(sx, sy);
    let p_mid = Vec2::new(sx + d * 68.0, sy + 56.0);
    let p_tip = Vec2::new(sx + d * 144.0, sy + 88.0);
    let p_sc1 = Vec2::new(sx + d * 116.0, sy + 24.0);
    let p_sc2 = Vec2::new(sx + d * 78.0, sy - 6.0);
    let p_sc3 = Vec2::new(sx + d * 32.0, sy - 24.0);

    // Soft bioluminescent wing-tip glow
    cv.paint_glow(
        |p| crate::vector::sd_tapered_capsule(p, w2c(p_mid.x, p_mid.y), w2c(p_tip.x, p_tip.y), 10.0, 4.0),
        Color::from_rgba8((180.0 * shade) as u8, (90.0 * shade) as u8, (255.0 * shade) as u8, 120),
        14.0,
    );

    // Translucent iridescent wing membrane
    let membrane = vec![
        w2c(p_root.x, p_root.y + 8.0),
        w2c(p_mid.x, p_mid.y + 8.0),
        w2c(p_tip.x, p_tip.y),
        w2c(p_sc1.x, p_sc1.y),
        w2c(p_sc2.x + d * 10.0, p_sc2.y + 8.0),
        w2c(p_sc2.x, p_sc2.y),
        w2c(p_sc3.x + d * 10.0, p_sc3.y + 10.0),
        w2c(p_sc3.x, p_sc3.y),
        w2c(p_root.x, p_root.y - 12.0),
    ];
    let mem_grad = Brush::LinearGradient {
        a: w2c(p_root.x, p_root.y),
        b: w2c(p_tip.x, p_tip.y),
        c0: Color::from_rgba8(
            (58.0 * shade) as u8,
            (46.0 * shade) as u8,
            (158.0 * shade) as u8,
            230,
        ),
        c1: Color::from_rgba8(
            (62.0 * shade) as u8,
            (238.0 * shade) as u8,
            (232.0 * shade) as u8,
            215,
        ),
    };
    cv.polygon(
        &membrane,
        3.5,
        Some(&mem_grad),
        Some(Stroke::new(2.0, deep_ink())),
        false,
    );

    // Iridescent magenta inner glow patch clipped to wing membrane
    cv.ellipse_clipped(
        w2c(sx + d * 78.0, sy + 32.0),
        52.0,
        24.0,
        d * -0.45,
        &Brush::RadialGradient {
            center: w2c(sx + d * 88.0, sy + 38.0),
            radius: 56.0,
            inner: Color::from_rgba8(
                (235.0 * shade) as u8,
                (75.0 * shade) as u8,
                (255.0 * shade) as u8,
                160,
            ),
            outer: Color::from_rgba8(80, 40, 180, 0),
        },
        true,
    );

    // Leading-edge wing spar bone (armored violet ridge)
    let spar = sample_smooth_ribbon(
        &[
            (w2c(p_root.x, p_root.y + 5.0), 7.5),
            (w2c(p_mid.x, p_mid.y + 5.0), 5.5),
            (w2c(p_tip.x, p_tip.y), 2.0),
        ],
        8,
    );
    cv.tapered_ribbon(
        &spar,
        Some(&Brush::LinearGradient {
            a: w2c(p_root.x, p_root.y),
            b: w2c(p_tip.x, p_tip.y),
            c0: Color::from_rgba8(
                (44.0 * shade) as u8,
                (34.0 * shade) as u8,
                (106.0 * shade) as u8,
                255,
            ),
            c1: Color::from_rgba8(
                (120.0 * shade) as u8,
                (240.0 * shade) as u8,
                (255.0 * shade) as u8,
                255,
            ),
        }),
        Some(Stroke::new(1.8, deep_ink())),
        false,
        false,
    );

    // Glowing aqua wing membrane veins branching from the mid-joint
    for &end_p in &[p_sc1, p_sc2, p_sc3] {
        cv.tapered_capsule(
            w2c(p_mid.x, p_mid.y),
            w2c(end_p.x, end_p.y),
            2.4,
            0.9,
            Some(&Brush::Solid(Color::from_rgba8(
                (150.0 * shade) as u8,
                (255.0 * shade) as u8,
                (248.0 * shade) as u8,
                220,
            ))),
            None,
        );
    }
    cv
}

fn synthesize_leviathan_layers() -> Vec<LayerImage> {
    let ink = Stroke::new(2.3, deep_ink());
    let thin = Stroke::new(1.5, deep_ink());

    // 1. Far wing (sweeping up-right behind torso)
    let wing_back = build_wing_canvas(Vec2::new(12.0, 26.0), 1.0, false);

    // 2. Back tentacles (2 tentacles sweeping down-left from rear mantle)
    let tent_back_a = build_tentacle_canvas(
        &[
            (Vec2::new(-18.0, -8.0), 9.5),
            (Vec2::new(-58.0, -28.0), 7.5),
            (Vec2::new(-98.0, -44.0), 5.5),
            (Vec2::new(-136.0, -56.0), 3.4),
            (Vec2::new(-168.0, -64.0), 1.2),
        ],
        false,
    );
    let tent_back_b = build_tentacle_canvas(
        &[
            (Vec2::new(-10.0, -24.0), 9.0),
            (Vec2::new(-44.0, -54.0), 7.0),
            (Vec2::new(-80.0, -82.0), 5.0),
            (Vec2::new(-116.0, -104.0), 3.2),
            (Vec2::new(-146.0, -120.0), 1.1),
        ],
        false,
    );

    // 3. Astral glowing mantle & pelagic dragon head-body (facing right-upward)
    let mut body_cv = VectorCanvas::new(CANVAS, CANVAS);
    // Soft aqua outer bioluminescence
    body_cv.paint_glow(
        |p| p.distance(w2c(16.0, 14.0)) - 22.0,
        Color::from_rgba8(40, 240, 235, 130),
        18.0,
    );
    // Sculpted streamlined leviathan mantle + horned crest
    let body_poly = vec![
        w2c(-38.0, 6.0),
        w2c(-24.0, 38.0),
        w2c(6.0, 56.0),
        w2c(40.0, 54.0),
        w2c(66.0, 32.0),
        w2c(74.0, 14.0),
        w2c(52.0, -6.0),
        w2c(20.0, -24.0),
        w2c(-18.0, -30.0),
        w2c(-42.0, -16.0),
    ];
    body_cv.polygon(
        &body_poly,
        8.0,
        Some(&Brush::LinearGradient {
            a: w2c(46.0, 56.0),
            b: w2c(-30.0, -28.0),
            c0: Color::from_rgba8(72, 54, 168, 255),
            c1: Color::from_rgba8(24, 18, 66, 255),
        }),
        Some(ink),
        false,
    );
    // Clipped underbelly bioluminescent teal glow
    body_cv.ellipse_clipped(
        w2c(12.0, -12.0),
        42.0,
        18.0,
        -0.25,
        &Brush::RadialGradient {
            center: w2c(16.0, -8.0),
            radius: 44.0,
            inner: Color::from_rgba8(68, 248, 235, 200),
            outer: Color::from_rgba8(35, 110, 190, 0),
        },
        true,
    );
    // Curved royal astral crown horns
    let horn_upper = sample_smooth_ribbon(
        &[
            (w2c(18.0, 48.0), 7.0),
            (w2c(-4.0, 66.0), 5.0),
            (w2c(-32.0, 74.0), 1.4),
        ],
        6,
    );
    let horn_lower = sample_smooth_ribbon(
        &[
            (w2c(8.0, 42.0), 5.5),
            (w2c(-18.0, 52.0), 3.6),
            (w2c(-46.0, 54.0), 1.2),
        ],
        6,
    );
    let horn_grad = Brush::LinearGradient {
        a: w2c(20.0, 48.0),
        b: w2c(-44.0, 72.0),
        c0: Color::from_rgba8(245, 210, 120, 255),
        c1: Color::from_rgba8(110, 250, 245, 255),
    };
    body_cv.tapered_ribbon(&horn_lower, Some(&horn_grad), Some(thin), false, false);
    body_cv.tapered_ribbon(&horn_upper, Some(&horn_grad), Some(thin), false, false);
    // Glowing golden-cyan astral eye + crystalline forehead jewel
    body_cv.paint_glow(
        |p| p.distance(w2c(46.0, 24.0)) - 4.0,
        Color::from_rgba8(255, 225, 95, 210),
        9.0,
    );
    body_cv.ellipse(
        w2c(46.0, 24.0),
        7.5,
        4.6,
        -0.25,
        Some(&Brush::Solid(Color::from_rgba8(255, 242, 160, 255))),
        Some(thin),
    );
    body_cv.ellipse(
        w2c(47.0, 24.0),
        2.0,
        3.8,
        -0.1,
        Some(&Brush::Solid(Color::from_rgba8(32, 18, 65, 255))),
        None,
    );
    body_cv.circle(
        w2c(49.0, 26.0),
        1.6,
        Some(&Brush::Solid(Color::WHITE)),
        None,
    );
    // Glowing rib spots along side of mantle
    for &(rx, ry, rr) in &[(18.0, 14.0, 4.2), (2.0, 8.0, 3.6), (-14.0, 2.0, 3.0)] {
        body_cv.circle(
            w2c(rx, ry),
            rr,
            Some(&Brush::Solid(Color::from_rgba8(135, 255, 248, 235))),
            None,
        );
    }

    // 4. Front tentacles (2 foreground tentacles — primary & lower ribbon)
    let tent_front_a = build_tentacle_canvas(
        &[
            (Vec2::new(-22.0, -14.0), 11.5),
            (Vec2::new(-64.0, -34.0), 9.0),
            (Vec2::new(-106.0, -48.0), 6.5),
            (Vec2::new(-146.0, -56.0), 3.8),
            (Vec2::new(-180.0, -60.0), 1.3),
        ],
        true,
    );
    let tent_front_b = build_tentacle_canvas(
        &[
            (Vec2::new(-6.0, -26.0), 10.0),
            (Vec2::new(-38.0, -60.0), 7.8),
            (Vec2::new(-72.0, -90.0), 5.5),
            (Vec2::new(-108.0, -114.0), 3.4),
            (Vec2::new(-138.0, -132.0), 1.2),
        ],
        true,
    );

    // 5. Near primary wing (sweeping up-left in foreground)
    let wing_front = build_wing_canvas(Vec2::new(-4.0, 22.0), -1.0, true);

    // 6. Additive pulsing astral halo + drifting bioluminescent star motes
    let mut aura_cv = VectorCanvas::new(CANVAS, CANVAS);
    aura_cv.paint_sdf(
        |p| (p.distance(w2c(10.0, 18.0)) - 58.0).abs() - 2.2,
        Some(&Brush::Solid(Color::from_rgba8(105, 252, 248, 170))),
        None,
        false,
        true,
    );
    aura_cv.paint_glow(
        |p| (p.distance(w2c(10.0, 18.0)) - 58.0).abs() - 2.0,
        Color::from_rgba8(180, 90, 255, 130),
        12.0,
    );
    // Sparkling astral energy motes around halo
    for &(mx, my, mr) in &[
        (-54.0, 56.0, 4.0),
        (68.0, 48.0, 3.5),
        (-68.0, -24.0, 3.2),
        (58.0, -34.0, 3.8),
        (12.0, 82.0, 3.4),
    ] {
        aura_cv.paint_glow(
            |p| p.distance(w2c(mx, my)) - mr * 0.5,
            Color::from_rgba8(120, 255, 250, 180),
            8.0,
        );
        aura_cv.circle(
            w2c(mx, my),
            mr,
            Some(&Brush::Solid(Color::from_rgba8(230, 255, 255, 235))),
            None,
        );
    }

    vec![
        make_layer("aura", aura_cv),
        make_layer("wing_back", wing_back),
        make_layer("tent_back_a", tent_back_a),
        make_layer("tent_back_b", tent_back_b),
        make_layer("body", body_cv),
        make_layer("tent_front_a", tent_front_a),
        make_layer("tent_front_b", tent_front_b),
        make_layer("wing_front", wing_front),
    ]
}

fn add_bone_chain(
    skel: &mut SkeletonData,
    prefix: &str,
    parent: usize,
    pts: &[Vec2],
) -> Vec<usize> {
    let mut out = Vec::new();
    let mut tmp_pose = crate::skeleton::SkeletonPose::from_data(skel);
    tmp_pose.update_world_transforms(skel);
    let mut cur_parent = parent;
    let mut prev_world_deg = tmp_pose.bones[parent].world.world_rotation_x_deg();

    for i in 0..(pts.len() - 1) {
        let a = pts[i];
        let b = pts[i + 1];
        let seg = b - a;
        let len = seg.length().max(1.0);
        let world_deg = seg.angle() * crate::math::RAD_TO_DEG;

        let local_pos = if i == 0 {
            tmp_pose.bones[cur_parent].world_to_local(a)
        } else {
            Vec2::new(skel.bones[cur_parent].length, 0.0)
        };
        let local_rot = crate::math::shortest_angle_delta_deg(prev_world_deg, world_deg);

        let bi = skel.add_bone(
            BoneData::new(format!("{prefix}_{i}"), Some(cur_parent))
                .with_pos(local_pos.x, local_pos.y)
                .with_length(len)
                .with_rotation(local_rot),
        );
        out.push(bi);
        cur_parent = bi;
        prev_world_deg = world_deg;
    }
    out
}

/// Build Showcase 2: Aether Leviathan (articulated gossamer wings + 4 FABRIK/Verlet tentacles).
pub fn build_aether_leviathan() -> ShowcaseAsset {
    let layers = synthesize_leviathan_layers();
    let atlas = pack_showcase_atlas("aether_leviathan", &layers);

    let mut skel = SkeletonData::new("aether_leviathan");
    skel.width = CANVAS as f32;
    skel.height = CANVAS as f32;
    skel.fps = 60.0;

    let root = skel.add_bone(BoneData::new("root", None));
    let body = skel.add_bone(BoneData::new("body", Some(root)).with_length(55.0));
    let aura_bone = skel.add_bone(BoneData::new("aura_ring", Some(body)).with_pos(10.0, 18.0));

    // Articulated 2-segment wings (shoulder -> mid -> tip)
    let wing_f = add_bone_chain(
        &mut skel,
        "wing_f",
        body,
        &[
            Vec2::new(-4.0, 22.0),
            Vec2::new(-72.0, 78.0),
            Vec2::new(-148.0, 110.0),
        ],
    );
    let wing_b = add_bone_chain(
        &mut skel,
        "wing_b",
        body,
        &[
            Vec2::new(12.0, 26.0),
            Vec2::new(80.0, 82.0),
            Vec2::new(156.0, 114.0),
        ],
    );

    // 4 multi-segment flexible tentacles (4 bones each!)
    let t_ba = add_bone_chain(
        &mut skel,
        "t_ba",
        body,
        &[
            Vec2::new(-18.0, -8.0),
            Vec2::new(-58.0, -28.0),
            Vec2::new(-98.0, -44.0),
            Vec2::new(-136.0, -56.0),
            Vec2::new(-168.0, -64.0),
        ],
    );
    let t_bb = add_bone_chain(
        &mut skel,
        "t_bb",
        body,
        &[
            Vec2::new(-10.0, -24.0),
            Vec2::new(-44.0, -54.0),
            Vec2::new(-80.0, -82.0),
            Vec2::new(-116.0, -104.0),
            Vec2::new(-146.0, -120.0),
        ],
    );
    let t_fa = add_bone_chain(
        &mut skel,
        "t_fa",
        body,
        &[
            Vec2::new(-22.0, -14.0),
            Vec2::new(-64.0, -34.0),
            Vec2::new(-106.0, -48.0),
            Vec2::new(-146.0, -56.0),
            Vec2::new(-180.0, -60.0),
        ],
    );
    let t_fb = add_bone_chain(
        &mut skel,
        "t_fb",
        body,
        &[
            Vec2::new(-6.0, -26.0),
            Vec2::new(-38.0, -60.0),
            Vec2::new(-72.0, -90.0),
            Vec2::new(-108.0, -114.0),
            Vec2::new(-138.0, -132.0),
        ],
    );

    // FABRIK target driving the foreground primary tentacle tip for graceful figure-8 undulation
    let t_fa_target = skel.add_bone(
        BoneData::new("t_fa_ik", Some(root)).with_pos(-168.0, -56.0),
    );

    skel.compute_bind_poses();

    let cw = CANVAS as f32;
    let ch = CANVAS as f32;
    let layer_by = |n: &str| layers.iter().find(|l| l.name == n).unwrap();

    attach_cdt_layer(&mut skel, &atlas, layer_by("aura"), cw, ch, "aura", aura_bone, &[aura_bone], SkinningMode::Dqs, BlendMode::Additive, 18.0);
    attach_cdt_layer(&mut skel, &atlas, layer_by("wing_back"), cw, ch, "wing_back", wing_b[0], &wing_b, SkinningMode::Dqs, BlendMode::Normal, 14.0);
    attach_cdt_layer(&mut skel, &atlas, layer_by("tent_back_a"), cw, ch, "tent_back_a", t_ba[0], &t_ba, SkinningMode::Dqs, BlendMode::Normal, 10.0);
    attach_cdt_layer(&mut skel, &atlas, layer_by("tent_back_b"), cw, ch, "tent_back_b", t_bb[0], &t_bb, SkinningMode::Dqs, BlendMode::Normal, 10.0);
    attach_cdt_layer(&mut skel, &atlas, layer_by("body"), cw, ch, "body", body, &[body], SkinningMode::Dqs, BlendMode::Normal, 14.0);
    attach_cdt_layer(&mut skel, &atlas, layer_by("tent_front_a"), cw, ch, "tent_front_a", t_fa[0], &t_fa, SkinningMode::Dqs, BlendMode::Normal, 10.0);
    attach_cdt_layer(&mut skel, &atlas, layer_by("tent_front_b"), cw, ch, "tent_front_b", t_fb[0], &t_fb, SkinningMode::Dqs, BlendMode::Normal, 10.0);
    attach_cdt_layer(&mut skel, &atlas, layer_by("wing_front"), cw, ch, "wing_front", wing_f[0], &wing_f, SkinningMode::Dqs, BlendMode::Normal, 14.0);

    // Constraints: smooth FABRIK 4-bone chain on primary tentacle (tight per-joint curvature limit for silky curve!)
    let mut constraints = ConstraintRig::default();
    let mut fk = FabrikConstraintData::new("tentacle_fabrik", t_fa.clone(), t_fa_target);
    fk.mix = 0.72;
    fk.max_joint_angle_deg = Some(22.0);
    constraints.fabrik.push(fk);

    // Verlet physics chains: strictly streamwise aerial flow (no gust reversal or vertical snap!)
    let make_tent_phys = |name: &str, bones: Vec<usize>, freq: f32, gust: f32| -> PhysicsChainData {
        let mut p = PhysicsChainData::new(name, bones);
        p.solver = PhysicsSolver::Verlet;
        p.inertia = 0.78;
        p.stiffness = 16.0;
        p.damping = 0.22;
        p.gravity = 28.0;
        p.wind_x = -245.0;
        p.wind_gust = gust;
        p.wind_freq = freq;
        p.max_angle_deg = 24.0;
        p
    };
    let physics_chains = vec![
        make_tent_phys("tent_ba_flow", t_ba.clone(), 1.0, 85.0),
        make_tent_phys("tent_bb_flow", t_bb.clone(), 1.0, 95.0),
        make_tent_phys("tent_fb_flow", t_fb.clone(), 1.0, 90.0),
    ];

    // ========================================================================
    // Animation 1: `fly` (1.0s seamless hover & sweeping wingbeat loop)
    // ========================================================================
    let mut fly = AnimationClip::new("fly", 1.0, true);
    fly.add_translate(
        body,
        vec![
            Vec2Keyframe::new(0.0, 0.0, 14.0, Curve::EASE_IN_OUT),
            Vec2Keyframe::new(0.5, 6.0, -16.0, Curve::EASE_IN_OUT),
            Vec2Keyframe::new(1.0, 0.0, 14.0, Curve::Linear),
        ],
    );
    fly.add_rotate(
        body,
        vec![
            ScalarKeyframe::new(0.0, -6.0, Curve::EASE_IN_OUT),
            ScalarKeyframe::new(0.5, 7.0, Curve::EASE_IN_OUT),
            ScalarKeyframe::new(1.0, -6.0, Curve::Linear),
        ],
    );
    // Front wing articulated flap (root drives sweep, tip lags behind for flexible feathering!)
    fly.add_rotate(
        wing_f[0],
        vec![
            ScalarKeyframe::new(0.0, -34.0, Curve::EASE_IN_OUT),
            ScalarKeyframe::new(0.45, 34.0, Curve::EASE_IN_OUT),
            ScalarKeyframe::new(1.0, -34.0, Curve::Linear),
        ],
    );
    fly.add_rotate(
        wing_f[1],
        vec![
            ScalarKeyframe::new(0.0, 18.0, Curve::EASE_IN_OUT),
            ScalarKeyframe::new(0.28, -28.0, Curve::EASE_IN_OUT),
            ScalarKeyframe::new(0.68, 26.0, Curve::EASE_IN_OUT),
            ScalarKeyframe::new(1.0, 18.0, Curve::Linear),
        ],
    );
    // Back wing slightly phase-shifted for 2.5D depth
    fly.add_rotate(
        wing_b[0],
        vec![
            ScalarKeyframe::new(0.0, 32.0, Curve::EASE_IN_OUT),
            ScalarKeyframe::new(0.48, -30.0, Curve::EASE_IN_OUT),
            ScalarKeyframe::new(1.0, 32.0, Curve::Linear),
        ],
    );
    fly.add_rotate(
        wing_b[1],
        vec![
            ScalarKeyframe::new(0.0, -16.0, Curve::EASE_IN_OUT),
            ScalarKeyframe::new(0.30, 26.0, Curve::EASE_IN_OUT),
            ScalarKeyframe::new(0.72, -24.0, Curve::EASE_IN_OUT),
            ScalarKeyframe::new(1.0, -16.0, Curve::Linear),
        ],
    );
    // FABRIK target traces a velvety smooth S-ribbon wave within comfortable reach (no elbow kink!)
    fly.add_translate(
        t_fa_target,
        vec![
            Vec2Keyframe::new(0.0, 2.0, 24.0, Curve::EASE_IN_OUT),
            Vec2Keyframe::new(0.25, 10.0, 0.0, Curve::EASE_IN_OUT),
            Vec2Keyframe::new(0.50, 0.0, -24.0, Curve::EASE_IN_OUT),
            Vec2Keyframe::new(0.75, 10.0, 2.0, Curve::EASE_IN_OUT),
            Vec2Keyframe::new(1.0, 2.0, 24.0, Curve::Linear),
        ],
    );
    // Harmonized traveling wave propagating smoothly across all 4 segments of each secondary tentacle!
    for &(chain, amp) in &[(&t_ba, 12.0f32), (&t_bb, -13.0f32), (&t_fb, 14.0f32)] {
        fly.add_rotate(
            chain[0],
            vec![
                ScalarKeyframe::new(0.0, amp, Curve::EASE_IN_OUT),
                ScalarKeyframe::new(0.5, -amp, Curve::EASE_IN_OUT),
                ScalarKeyframe::new(1.0, amp, Curve::Linear),
            ],
        );
        fly.add_rotate(
            chain[1],
            vec![
                ScalarKeyframe::new(0.0, -amp * 0.4, Curve::EASE_IN_OUT),
                ScalarKeyframe::new(0.25, amp * 0.85, Curve::EASE_IN_OUT),
                ScalarKeyframe::new(0.75, -amp * 0.85, Curve::EASE_IN_OUT),
                ScalarKeyframe::new(1.0, -amp * 0.4, Curve::Linear),
            ],
        );
        fly.add_rotate(
            chain[2],
            vec![
                ScalarKeyframe::new(0.0, -amp * 0.7, Curve::EASE_IN_OUT),
                ScalarKeyframe::new(0.5, amp * 0.7, Curve::EASE_IN_OUT),
                ScalarKeyframe::new(1.0, -amp * 0.7, Curve::Linear),
            ],
        );
    }
    // Pulsing additive aura brightness
    let aura_slot = skel.find_slot("aura").unwrap();
    fly.slot_color.push(SlotColorTimeline {
        slot_index: aura_slot,
        frames: vec![
            ColorKeyframe { time: 0.0, color: Color::new(1.0, 1.0, 1.0, 0.45), curve: Curve::EASE_IN_OUT },
            ColorKeyframe { time: 0.5, color: Color::new(1.0, 1.0, 1.0, 0.95), curve: Curve::EASE_IN_OUT },
            ColorKeyframe { time: 1.0, color: Color::new(1.0, 1.0, 1.0, 0.45), curve: Curve::Linear },
        ],
    });
    fly.add_scale(
        aura_bone,
        vec![
            Vec2Keyframe::new(0.0, 0.92, 0.92, Curve::EASE_IN_OUT),
            Vec2Keyframe::new(0.5, 1.12, 1.12, Curve::EASE_IN_OUT),
            Vec2Keyframe::new(1.0, 0.92, 0.92, Curve::Linear),
        ],
    );

    // ========================================================================
    // Animation 2: `glide_surge` (1.2s loop — sleek aerodynamic dive -> explosive lift-surge!)
    // ========================================================================
    let mut surge = AnimationClip::new("glide_surge", 1.2, true);
    surge.add_translate(
        body,
        vec![
            Vec2Keyframe::new(0.0, -18.0, 18.0, Curve::EASE_IN),
            Vec2Keyframe::new(0.45, 24.0, -24.0, Curve::SNAPPY),
            surge_v2(0.85, 8.0, 28.0),
            Vec2Keyframe::new(1.2, -18.0, 18.0, Curve::Linear),
        ],
    );
    surge.add_rotate(
        body,
        vec![
            ScalarKeyframe::new(0.0, -14.0, Curve::EASE_IN),
            ScalarKeyframe::new(0.45, 16.0, Curve::SNAPPY),
            ScalarKeyframe::new(0.85, -8.0, Curve::EASE_IN_OUT),
            ScalarKeyframe::new(1.2, -14.0, Curve::Linear),
        ],
    );
    // Tuck wings sleekly on dive (0.0..0.45s), then snap wide open for lift-surge (0.45..0.90s)!
    surge.add_rotate(
        wing_f[0],
        vec![
            ScalarKeyframe::new(0.0, -32.0, Curve::EASE_IN),
            ScalarKeyframe::new(0.42, 36.0, Curve::SNAPPY),
            ScalarKeyframe::new(0.82, -24.0, Curve::EASE_OUT),
            ScalarKeyframe::new(1.2, -32.0, Curve::Linear),
        ],
    );
    surge.add_rotate(
        wing_f[1],
        vec![
            ScalarKeyframe::new(0.0, 20.0, Curve::EASE_IN),
            ScalarKeyframe::new(0.42, -26.0, Curve::SNAPPY),
            ScalarKeyframe::new(0.82, 16.0, Curve::EASE_OUT),
            ScalarKeyframe::new(1.2, 20.0, Curve::Linear),
        ],
    );
    surge.add_rotate(
        wing_b[0],
        vec![
            ScalarKeyframe::new(0.0, 30.0, Curve::EASE_IN),
            ScalarKeyframe::new(0.45, -32.0, Curve::SNAPPY),
            ScalarKeyframe::new(0.85, 22.0, Curve::EASE_OUT),
            ScalarKeyframe::new(1.2, 30.0, Curve::Linear),
        ],
    );
    surge.add_rotate(
        wing_b[1],
        vec![
            ScalarKeyframe::new(0.0, -18.0, Curve::EASE_IN),
            ScalarKeyframe::new(0.45, 24.0, Curve::SNAPPY),
            ScalarKeyframe::new(0.85, -16.0, Curve::EASE_OUT),
            ScalarKeyframe::new(1.2, -18.0, Curve::Linear),
        ],
    );
    surge.add_translate(
        t_fa_target,
        vec![
            Vec2Keyframe::new(0.0, -14.0, 26.0, Curve::EASE_IN),
            Vec2Keyframe::new(0.45, 22.0, -18.0, Curve::SNAPPY),
            Vec2Keyframe::new(0.85, 4.0, 12.0, Curve::EASE_OUT),
            Vec2Keyframe::new(1.2, -14.0, 26.0, Curve::Linear),
        ],
    );
    surge.add_rotate(
        aura_bone,
        vec![
            ScalarKeyframe::new(0.0, 0.0, Curve::Linear),
            ScalarKeyframe::new(0.6, 180.0, Curve::Linear),
            ScalarKeyframe::new(1.2, 360.0, Curve::Linear),
        ],
    );
    surge.slot_color.push(SlotColorTimeline {
        slot_index: aura_slot,
        frames: vec![
            ColorKeyframe { time: 0.0, color: Color::new(1.0, 1.0, 1.0, 0.40), curve: Curve::EASE_IN },
            ColorKeyframe { time: 0.50, color: Color::new(1.0, 1.0, 1.0, 1.0), curve: Curve::EASE_OUT },
            ColorKeyframe { time: 1.2, color: Color::new(1.0, 1.0, 1.0, 0.40), curve: Curve::Linear },
        ],
    });

    let rig = RigAsset {
        skeleton: skel,
        constraints,
        physics_chains,
        animations: vec![fly, surge],
    };

    ShowcaseAsset {
        rig,
        atlas,
        layers,
        default_camera_center: Vec2::new(-18.0, -6.0),
        default_zoom: 0.92,
        default_ground_shadow: Some(crate::renderer::GroundShadow {
            center: Vec2::new(-16.0, -162.0),
            radius_x: 78.0,
            radius_y: 12.0,
            opacity: 0.35,
        }),
    }
}

fn surge_v2(t: f32, x: f32, y: f32) -> Vec2Keyframe {
    Vec2Keyframe::new(t, x, y, Curve::EASE_OUT)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::eval::evaluate_rig;
    use crate::spine_io::{export_spine_json_value, validate_spine_json};

    #[test]
    fn aether_leviathan_passes_eval_and_spine_4_2_schema() {
        let asset = build_aether_leviathan();
        let report = evaluate_rig(&asset.rig, &asset.atlas, 12);
        assert!(
            report.passed,
            "Aether Leviathan should pass eval: {report:?}"
        );
        let json = export_spine_json_value(&asset.rig).to_json_string(false);
        let val = validate_spine_json(&json).expect("valid Spine 4.2 JSON");
        assert!(val.bone_count >= 24);
        assert_eq!(val.mesh_count, 8);
    }
}
