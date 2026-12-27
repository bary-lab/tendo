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
use crate::vector::{BezierPath, Brush, PaintBlend, Stroke, VectorCanvas, sample_smooth_ribbon};

const CANVAS: u32 = 440;
const HALF: f32 = 220.0;

#[inline]
fn w2c(wx: f32, wy: f32) -> Vec2 {
    Vec2::new(HALF + wx, HALF - wy)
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

/// Synthesize a flowing celestial-silk aurora tail/tentacle ribbon with golden spine & star nodes.
fn build_tentacle_canvas(pts: &[(Vec2, f32)], front: bool) -> VectorCanvas {
    let mut cv = VectorCanvas::new(CANVAS, CANVAS);
    let sh = if front { 1.0f32 } else { 0.72f32 };
    let col = |r: u8, g: u8, b: u8, a: u8| {
        Color::from_rgba8((r as f32 * sh) as u8, (g as f32 * sh) as u8, (b as f32 * sh) as u8, a)
    };
    let ribbon: Vec<(Vec2, f32)> = sample_smooth_ribbon(
        &pts.iter()
            .map(|&(p, r)| (w2c(p.x, p.y), r))
            .collect::<Vec<_>>(),
        7,
    );
    let last_pt = pts.last().map_or(pts[0].0, |p| p.0);
    let grad = Brush::MultiLinear {
        a: w2c(pts[0].0.x, pts[0].0.y),
        b: w2c(last_pt.x, last_pt.y),
        stops: vec![
            (0.0, col(62, 54, 152, 255)),
            (0.45, col(88, 122, 224, 248)),
            (0.80, col(122, 226, 252, 238)),
            (1.0, col(224, 252, 255, 220)),
        ],
    };
    cv.tapered_ribbon(
        &ribbon,
        Some(&grad),
        Some(Stroke::new(1.5, col(24, 20, 62, 235))),
        false,
        false,
    );

    // Delicate golden star-thread filament along ribbon spine
    let glow_spine: Vec<(Vec2, f32)> = ribbon
        .iter()
        .map(|&(p, r)| (p + Vec2::new(0.0, -r * 0.18), (r * 0.22).max(0.7)))
        .collect();
    cv.tapered_ribbon_ex(
        &glow_spine,
        1.2,
        Some(&Brush::Solid(col(255, 232, 148, 220))),
        None,
        true,
        PaintBlend::Screen,
    );

    // Bioluminescent pearl star-beads along lower edge + sparkling tip star
    for &(p, r) in pts.iter().skip(1).take(pts.len().saturating_sub(2)) {
        cv.circle(
            w2c(p.x, p.y - r * 0.42),
            (r * 0.30).max(1.5),
            Some(&Brush::Solid(col(175, 255, 252, 235))),
            None,
        );
    }
    if let Some(&(tip, _)) = pts.last() {
        cv.star4(w2c(tip.x, tip.y), 5.0 * sh, 5.0 * sh, 0.24, col(220, 255, 255, 240), 3.0);
    }
    cv
}

/// Synthesize an iridescent celestial stained-glass butterfly-dragon wing with golden veins & aurora glow!
fn build_wing_canvas(shoulder: Vec2, dir_x: f32, is_front: bool) -> VectorCanvas {
    let mut cv = VectorCanvas::new(CANVAS, CANVAS);
    let sh = if is_front { 1.0f32 } else { 0.72f32 };
    let col = |r: u8, g: u8, b: u8, a: u8| {
        Color::from_rgba8((r as f32 * sh) as u8, (g as f32 * sh) as u8, (b as f32 * sh) as u8, a)
    };
    let sx = shoulder.x;
    let sy = shoulder.y;
    let d = dir_x;

    let p_root = Vec2::new(sx, sy);
    let p_mid = Vec2::new(sx + d * 70.0, sy + 58.0);
    let p_tip = Vec2::new(sx + d * 150.0, sy + 92.0);
    let p_sc1 = Vec2::new(sx + d * 124.0, sy + 24.0);
    let p_sc2 = Vec2::new(sx + d * 82.0, sy - 8.0);
    let p_sc3 = Vec2::new(sx + d * 34.0, sy - 26.0);

    // Dreamy outer aurora bloom along graceful wing tip
    cv.paint_glow_bounded(
        |p| crate::vector::sd_tapered_capsule(p, w2c(p_mid.x, p_mid.y), w2c(p_tip.x, p_tip.y), 10.0, 4.0),
        Some((w2c(sx.min(p_tip.x) - 24.0, p_tip.y + 24.0), w2c(sx.max(p_tip.x) + 24.0, p_sc3.y - 24.0))),
        col(116, 224, 255, 130),
        16.0,
    );

    // Graceful curved scalloped stained-glass seraph-dragon wing membrane (Cubic Bézier!)
    let membrane = BezierPath::new()
        .move_to(w2c(p_root.x, p_root.y + 8.0))
        .cubic_to(w2c(sx + d * 32.0, sy + 44.0), w2c(p_mid.x - d * 10.0, p_mid.y + 12.0), w2c(p_mid.x, p_mid.y + 8.0), 12)
        .cubic_to(w2c(sx + d * 108.0, sy + 82.0), w2c(sx + d * 136.0, sy + 96.0), w2c(p_tip.x, p_tip.y), 14)
        // Graceful curved petal scallops along trailing wing edge
        .cubic_to(w2c(sx + d * 144.0, sy + 54.0), w2c(sx + d * 136.0, sy + 36.0), w2c(p_sc1.x, p_sc1.y), 12)
        .cubic_to(w2c(sx + d * 106.0, sy + 22.0), w2c(sx + d * 94.0, sy + 8.0), w2c(p_sc2.x, p_sc2.y), 10)
        .cubic_to(w2c(sx + d * 64.0, sy + 0.0), w2c(sx + d * 48.0, sy - 14.0), w2c(p_sc3.x, p_sc3.y), 10)
        .cubic_to(w2c(sx + d * 18.0, sy - 20.0), w2c(sx + d * 8.0, sy - 16.0), w2c(p_root.x, p_root.y - 12.0), 10)
        .close();
    let mem_grad = Brush::MultiLinear {
        a: w2c(p_root.x, p_root.y - 10.0),
        b: w2c(p_tip.x, p_tip.y),
        stops: vec![
            (0.0, col(54, 46, 152, 238)),
            (0.38, col(96, 78, 206, 228)),
            (0.72, col(68, 206, 246, 218)),
            (1.0, col(196, 250, 255, 215)),
        ],
    };
    cv.polygon(&membrane, 0.0, Some(&mem_grad), Some(Stroke::new(1.5, col(28, 24, 72, 235))), false);

    // Opalescent sakura-violet refraction patch clipped inside wing membrane
    cv.ellipse_clipped_ex(
        w2c(sx + d * 82.0, sy + 34.0),
        58.0,
        24.0,
        d * -0.45,
        10.0,
        &Brush::RadialGradient {
            center: w2c(sx + d * 92.0, sy + 42.0),
            radius: 62.0,
            inner: col(238, 128, 255, 165),
            outer: col(80, 48, 190, 0),
        },
        PaintBlend::Screen,
    );

    // Ornate gilded leading-edge wing spar bone
    let spar = sample_smooth_ribbon(
        &[
            (w2c(p_root.x, p_root.y + 5.0), 6.2),
            (w2c(p_mid.x, p_mid.y + 5.0), 4.6),
            (w2c(p_tip.x, p_tip.y), 1.6),
        ],
        8,
    );
    cv.tapered_ribbon(
        &spar,
        Some(&Brush::MultiLinear {
            a: w2c(p_root.x, p_root.y),
            b: w2c(p_tip.x, p_tip.y),
            stops: vec![
                (0.0, col(242, 206, 118, 255)),
                (0.45, col(255, 242, 186, 255)),
                (1.0, col(162, 248, 255, 255)),
            ],
        }),
        Some(Stroke::new(1.3, col(42, 32, 82, 235))),
        false,
        false,
    );

    // Delicate luminous golden-aqua celestial veins & stardust specks inside wing!
    for &end_p in &[p_sc1, p_sc2, p_sc3] {
        let vein = BezierPath::new()
            .move_to(w2c(p_mid.x, p_mid.y + 2.0))
            .quad_to(w2c((p_mid.x + end_p.x) * 0.5 + d * 6.0, (p_mid.y + end_p.y) * 0.5 + 8.0), w2c(end_p.x, end_p.y), 10)
            .open();
        cv.stroke_tapered(&vein, 1.9, 1.3, 0.45, &Brush::Solid(col(255, 238, 164, 225)), true, PaintBlend::Screen);
    }
    // Starlight crest jewel at wing elbow + shimmering stardust on tip
    cv.star4(w2c(p_mid.x, p_mid.y + 4.0), 7.0 * sh, 7.0 * sh, 0.25, col(255, 248, 208, 245), 3.0);
    cv.star4(w2c(p_tip.x - d * 18.0, p_tip.y - 16.0), 5.5 * sh, 5.5 * sh, 0.25, col(215, 255, 255, 240), 2.5);
    cv
}

fn synthesize_leviathan_layers() -> Vec<LayerImage> {
    let ink = Stroke::new(1.75, Color::from_rgba8(26, 22, 66, 240));
    let thin = Stroke::new(1.2, Color::from_rgba8(32, 26, 76, 235));

    // 1. Far iridescent wing
    let wing_back = build_wing_canvas(Vec2::new(12.0, 26.0), 1.0, false);

    // 2. Back aurora tail ribbons
    let tent_back_a = build_tentacle_canvas(
        &[
            (Vec2::new(-18.0, -8.0), 9.0),
            (Vec2::new(-58.0, -28.0), 7.2),
            (Vec2::new(-98.0, -44.0), 5.2),
            (Vec2::new(-136.0, -56.0), 3.2),
            (Vec2::new(-168.0, -64.0), 1.1),
        ],
        false,
    );
    let tent_back_b = build_tentacle_canvas(
        &[
            (Vec2::new(-10.0, -24.0), 8.5),
            (Vec2::new(-44.0, -54.0), 6.8),
            (Vec2::new(-80.0, -82.0), 4.8),
            (Vec2::new(-116.0, -104.0), 3.0),
            (Vec2::new(-146.0, -120.0), 1.0),
        ],
        false,
    );

    // ========================================================================
    // 3. Sleek Pearl-Sapphire Celestial Dragon-Spirit Body + Golden Crown Horns!
    // ========================================================================
    let mut body_cv = VectorCanvas::new(CANVAS, CANVAS);
    body_cv.paint_glow_bounded(
        |p| p.distance(w2c(16.0, 14.0)) - 22.0,
        Some((w2c(-56.0, 86.0), w2c(98.0, -54.0))),
        Color::from_rgba8(95, 242, 255, 130),
        20.0,
    );
    // Streamlined noble celestial dragon-spirit silhouette (graceful snout, arched neck, sleek mantle!)
    let body_sil = BezierPath::new()
        .move_to(w2c(-44.0, -12.0))
        .cubic_to(w2c(-38.0, 24.0), w2c(-12.0, 52.0), w2c(22.0, 56.0), 14)
        // Noble dragon brow & sleek tapered snout
        .cubic_to(w2c(46.0, 56.0), w2c(68.0, 42.0), w2c(82.0, 22.0), 12)
        .cubic_to(w2c(74.0, 8.0), w2c(58.0, -2.0), w2c(42.0, -10.0), 10)
        // Graceful S-curve pearl underbelly
        .cubic_to(w2c(16.0, -28.0), w2c(-18.0, -34.0), w2c(-44.0, -12.0), 14)
        .close();
    body_cv.polygon(
        &body_sil,
        0.0,
        Some(&Brush::MultiLinear {
            a: w2c(52.0, 56.0),
            b: w2c(-32.0, -28.0),
            stops: vec![
                (0.0, Color::from_rgba8(226, 236, 255, 255)),
                (0.32, Color::from_rgba8(116, 146, 236, 255)),
                (0.70, Color::from_rgba8(62, 62, 168, 255)),
                (1.0, Color::from_rgba8(32, 26, 92, 255)),
            ],
        }),
        Some(ink),
        false,
    );
    // Pearl-aqua luminous underbelly & golden chest crest plate
    body_cv.ellipse_clipped_ex(
        w2c(16.0, -12.0),
        46.0,
        18.0,
        -0.25,
        8.0,
        &Brush::RadialGradient {
            center: w2c(20.0, -6.0),
            radius: 48.0,
            inner: Color::from_rgba8(178, 255, 252, 215),
            outer: Color::from_rgba8(72, 156, 235, 0),
        },
        PaintBlend::Screen,
    );
    // Delicate golden celestial collar filigree hugging dragon chest
    let crest_arc = BezierPath::new()
        .move_to(w2c(-6.0, 34.0))
        .cubic_to(w2c(10.0, 16.0), w2c(22.0, -4.0), w2c(30.0, -18.0), 12)
        .open();
    body_cv.stroke_tapered(
        &crest_arc,
        1.2,
        2.8,
        1.0,
        &Brush::LinearGradient {
            a: w2c(-6.0, 34.0),
            b: w2c(30.0, -18.0),
            c0: Color::from_rgba8(255, 238, 164, 245),
            c1: Color::from_rgba8(212, 162, 62, 245),
        },
        true,
        PaintBlend::Normal,
    );
    // Sweeping royal crescent golden-aurora dragon crown horns!
    let horn_grad = Brush::MultiLinear {
        a: w2c(26.0, 50.0),
        b: w2c(-46.0, 82.0),
        stops: vec![
            (0.0, Color::from_rgba8(255, 234, 152, 255)),
            (0.55, Color::from_rgba8(232, 178, 78, 255)),
            (1.0, Color::from_rgba8(168, 252, 255, 255)),
        ],
    };
    let horn_up = BezierPath::new()
        .move_to(w2c(26.0, 50.0))
        .cubic_to(w2c(4.0, 74.0), w2c(-24.0, 86.0), w2c(-44.0, 82.0), 14)
        .cubic_to(w2c(-20.0, 74.0), w2c(2.0, 62.0), w2c(14.0, 44.0), 12)
        .close();
    let horn_lo = BezierPath::new()
        .move_to(w2c(14.0, 44.0))
        .cubic_to(w2c(-12.0, 58.0), w2c(-34.0, 62.0), w2c(-52.0, 56.0), 12)
        .cubic_to(w2c(-30.0, 52.0), w2c(-10.0, 46.0), w2c(6.0, 36.0), 12)
        .close();
    body_cv.polygon(&horn_lo, 0.0, Some(&horn_grad), Some(thin), false);
    body_cv.polygon(&horn_up, 0.0, Some(&horn_grad), Some(thin), false);
    // Flowing golden celestial whisker streaming beneath snout!
    let whisker = BezierPath::new()
        .move_to(w2c(66.0, 14.0))
        .cubic_to(w2c(52.0, -4.0), w2c(34.0, -18.0), w2c(16.0, -16.0), 12)
        .open();
    body_cv.stroke_tapered(
        &whisker,
        1.6,
        1.1,
        0.3,
        &Brush::Solid(Color::from_rgba8(255, 232, 144, 235)),
        false,
        PaintBlend::Normal,
    );
    // Regal glowing golden slit dragon eye + forehead star sapphire gem!
    body_cv.paint_glow_bounded(
        |p| p.distance(w2c(50.0, 27.0)) - 4.0,
        Some((w2c(30.0, 47.0), w2c(70.0, 7.0))),
        Color::from_rgba8(255, 224, 102, 220),
        10.0,
    );
    let eye_sil = BezierPath::new()
        .move_to(w2c(40.0, 29.0))
        .quad_to(w2c(51.0, 34.0), w2c(61.0, 24.5), 10)
        .quad_to(w2c(50.0, 21.0), w2c(40.0, 29.0), 10)
        .close();
    body_cv.polygon(
        &eye_sil,
        0.0,
        Some(&Brush::RadialGradient {
            center: w2c(51.0, 27.0),
            radius: 10.0,
            inner: Color::from_rgba8(255, 252, 198, 255),
            outer: Color::from_rgba8(245, 168, 42, 255),
        }),
        Some(thin),
        false,
    );
    body_cv.ellipse(w2c(51.5, 27.2), 1.6, 4.0, -0.15, Some(&Brush::Solid(Color::from_rgba8(28, 16, 62, 255))), None);
    body_cv.circle(w2c(53.2, 29.2), 1.5, Some(&Brush::Solid(Color::WHITE)), None);
    // Forehead luminous star crystal
    body_cv.star4(w2c(44.0, 42.0), 6.0, 6.0, 0.25, Color::from_rgba8(178, 252, 255, 255), 3.0);

    // 4. Front aurora tail ribbons
    let tent_front_a = build_tentacle_canvas(
        &[
            (Vec2::new(-22.0, -14.0), 10.5),
            (Vec2::new(-64.0, -34.0), 8.2),
            (Vec2::new(-106.0, -48.0), 6.0),
            (Vec2::new(-146.0, -56.0), 3.5),
            (Vec2::new(-180.0, -60.0), 1.2),
        ],
        true,
    );
    let tent_front_b = build_tentacle_canvas(
        &[
            (Vec2::new(-6.0, -26.0), 9.4),
            (Vec2::new(-38.0, -60.0), 7.2),
            (Vec2::new(-72.0, -90.0), 5.2),
            (Vec2::new(-108.0, -114.0), 3.2),
            (Vec2::new(-138.0, -132.0), 1.1),
        ],
        true,
    );

    // 5. Near primary wing
    let wing_front = build_wing_canvas(Vec2::new(-4.0, 22.0), -1.0, true);

    // ========================================================================
    // 6. Dual-Ring Celestial Astrolabe Halo + Sparkling 4-Point Star Motes!
    // ========================================================================
    let mut aura_cv = VectorCanvas::new(CANVAS, CANVAS);
    let ac = w2c(10.0, 18.0);
    // Outer luminous aqua astrolabe ring
    aura_cv.paint_sdf_ex(
        |p| (p.distance(ac) - 62.0).abs() - 1.4,
        Some((ac - Vec2::new(74.0, 74.0), ac + Vec2::new(74.0, 74.0))),
        0.9,
        Some(&Brush::Solid(Color::from_rgba8(135, 250, 255, 195))),
        None,
        false,
        PaintBlend::Additive,
    );
    // Inner delicate golden rune halo
    aura_cv.paint_sdf_ex(
        |p| (p.distance(ac) - 52.0).abs() - 1.0,
        Some((ac - Vec2::new(64.0, 64.0), ac + Vec2::new(64.0, 64.0))),
        0.9,
        Some(&Brush::Solid(Color::from_rgba8(255, 228, 138, 165))),
        None,
        false,
        PaintBlend::Additive,
    );
    aura_cv.paint_glow_bounded(
        |p| (p.distance(ac) - 58.0).abs() - 2.0,
        Some((ac - Vec2::new(80.0, 80.0), ac + Vec2::new(80.0, 80.0))),
        Color::from_rgba8(146, 118, 255, 120),
        12.0,
    );
    // Sparkling 4-point celestial stars orbiting halo
    for &(mx, my, mr, is_gold) in &[
        (-54.0f32, 58.0f32, 9.0f32, false),
        (72.0, 48.0, 8.0, true),
        (-68.0, -24.0, 7.5, true),
        (60.0, -36.0, 8.5, false),
        (12.0, 84.0, 7.5, false),
    ] {
        let sc = if is_gold {
            Color::from_rgba8(255, 240, 172, 245)
        } else {
            Color::from_rgba8(206, 255, 255, 245)
        };
        aura_cv.star4(w2c(mx, my), mr, mr, 0.24, sc, 4.5);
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
    let layer_by = |n: &str| layers.iter().find(|l| l.name == n).unwrap_or(&layers[0]);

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
    let aura_slot = skel.find_slot("aura").unwrap_or(0);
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
