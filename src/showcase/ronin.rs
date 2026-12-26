//! Showcase 1: **Cyber Ronin "Kurogane"** — Layered cyberpunk samurai character
//! featuring:
//! - 10 high-craft cel-shaded SDF layers (crimson battle cape, twin-ribbon ponytail, armored legs,
//!   cyber armor torso + scarf knot, visor head, plasma katana, armored arms, additive slash arc)
//! - 2-Bone Analytic IK on both legs + sword arm
//! - Verlet secondary physics chains on 4-segment cape + 3-segment ponytail
//! - 3 clips (`idle`, `run`, `slash`) + multi-track `run_slash` combo

use crate::animation::{
    AnimationClip, AnimationState, ColorKeyframe, Curve, MixBlend, RigAsset, ScalarKeyframe,
    SlotColorTimeline, TrackEntry, Vec2Keyframe,
};
use crate::constraints::{ConstraintRig, IkConstraintData};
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

fn ink() -> Color {
    Color::from_rgba8(14, 16, 28, 255)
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

/// Build the 10-layer cel-shaded artwork for Cyber Ronin in bind pose.
fn synthesize_ronin_layers() -> Vec<LayerImage> {
    let dark_ink = Stroke::new(2.4, ink());
    let thin_ink = Stroke::new(1.8, ink());

    // 1. Flowing crimson battle cape (sweeping down-left from shoulders (-12, 58) down to (-96, -125))
    let mut cape_cv = VectorCanvas::new(CANVAS, CANVAS);
    let cape_poly = vec![
        w2c(-6.0, 62.0),
        w2c(-28.0, 56.0),
        w2c(-56.0, 18.0),
        w2c(-82.0, -42.0),
        w2c(-102.0, -118.0),
        w2c(-68.0, -108.0),
        w2c(-50.0, -132.0),
        w2c(-18.0, -112.0),
        w2c(-10.0, -56.0),
        w2c(8.0, 12.0),
        w2c(10.0, 56.0),
    ];
    let cape_grad = Brush::LinearGradient {
        a: w2c(-12.0, 60.0),
        b: w2c(-88.0, -125.0),
        c0: Color::from_rgba8(225, 36, 68, 255),
        c1: Color::from_rgba8(118, 12, 36, 255),
    };
    cape_cv.polygon(&cape_poly, 4.0, Some(&cape_grad), Some(dark_ink), false);
    // Clipped cel-shading fold shadows & neon trim along cape hem
    cape_cv.polygon(
        &[w2c(-18.0, 48.0), w2c(-54.0, -28.0), w2c(-64.0, -115.0), w2c(-38.0, -118.0), w2c(-12.0, -24.0)],
        2.0,
        Some(&Brush::Solid(Color::from_rgba8(82, 8, 26, 140))),
        None,
        true,
    );
    let hem_trim = sample_smooth_ribbon(
        &[
            (w2c(-98.0, -114.0), 3.0),
            (w2c(-68.0, -104.0), 3.0),
            (w2c(-50.0, -126.0), 3.0),
            (w2c(-20.0, -108.0), 2.8),
        ],
        6,
    );
    cape_cv.tapered_ribbon(
        &hem_trim,
        Some(&Brush::Solid(Color::from_rgba8(255, 195, 75, 220))),
        None,
        true,
        false,
    );
    // Specular rim along top shoulder edge of cape
    cape_cv.ellipse_clipped(
        w2c(-22.0, 42.0),
        24.0,
        10.0,
        0.5,
        &Brush::Solid(Color::from_rgba8(255, 125, 145, 110)),
        false,
    );

    // 2. Flowing midnight-indigo samurai ponytail (hanging from back of head (-18, 108) to (-106, 24))
    let mut hair_cv = VectorCanvas::new(CANVAS, CANVAS);
    let hair_main = sample_smooth_ribbon(
        &[
            (w2c(-16.0, 106.0), 11.5),
            (w2c(-46.0, 96.0), 14.5),
            (w2c(-76.0, 72.0), 11.5),
            (w2c(-102.0, 38.0), 5.0),
            (w2c(-114.0, 16.0), 1.4),
        ],
        8,
    );
    let hair_grad = Brush::LinearGradient {
        a: w2c(-18.0, 112.0),
        b: w2c(-108.0, 20.0),
        c0: Color::from_rgba8(42, 48, 86, 255),
        c1: Color::from_rgba8(18, 20, 44, 255),
    };
    hair_cv.tapered_ribbon(&hair_main, Some(&hair_grad), Some(dark_ink), false, false);
    // Secondary fluttering strand
    let hair_sub = sample_smooth_ribbon(
        &[
            (w2c(-22.0, 102.0), 6.5),
            (w2c(-56.0, 104.0), 7.0),
            (w2c(-90.0, 88.0), 4.2),
            (w2c(-112.0, 68.0), 1.2),
        ],
        6,
    );
    hair_cv.tapered_ribbon(&hair_sub, Some(&hair_grad), Some(thin_ink), false, false);
    // Cyan cyber rim sheen on hair
    let hair_shine = sample_smooth_ribbon(
        &[
            (w2c(-28.0, 106.0), 3.0),
            (w2c(-55.0, 95.0), 3.4),
            (w2c(-78.0, 76.0), 2.0),
        ],
        6,
    );
    hair_cv.tapered_ribbon(
        &hair_shine,
        Some(&Brush::Solid(Color::from_rgba8(90, 225, 255, 130))),
        None,
        true,
        true,
    );
    // Red hair tie band
    hair_cv.rounded_box(
        w2c(-18.0, 106.0),
        Vec2::new(6.0, 10.0),
        3.0,
        0.3,
        Some(&Brush::Solid(Color::from_rgba8(230, 45, 75, 255))),
        Some(thin_ink),
    );

    // Helper to synthesize an armored samurai leg (hip -> knee -> ankle + boot)
    let build_leg = |hip: Vec2, knee: Vec2, ankle: Vec2, is_front: bool| -> VectorCanvas {
        let mut cv = VectorCanvas::new(CANVAS, CANVAS);
        let shade = if is_front { 1.0 } else { 0.78 };
        let pants_top = Color::from_rgba8((42.0 * shade) as u8, (48.0 * shade) as u8, (74.0 * shade) as u8, 255);
        let pants_bot = Color::from_rgba8((24.0 * shade) as u8, (28.0 * shade) as u8, (46.0 * shade) as u8, 255);
        let armor_hi = Color::from_rgba8((78.0 * shade) as u8, (92.0 * shade) as u8, (130.0 * shade) as u8, 255);
        let armor_lo = Color::from_rgba8((30.0 * shade) as u8, (36.0 * shade) as u8, (58.0 * shade) as u8, 255);

        // Thigh hakama trousers
        cv.tapered_capsule(
            w2c(hip.x, hip.y),
            w2c(knee.x, knee.y),
            16.5,
            13.5,
            Some(&Brush::LinearGradient {
                a: w2c(hip.x - 10.0, hip.y),
                b: w2c(knee.x + 10.0, knee.y),
                c0: pants_top,
                c1: pants_bot,
            }),
            Some(dark_ink),
        );
        // Shin armored greave
        cv.tapered_capsule(
            w2c(knee.x, knee.y),
            w2c(ankle.x, ankle.y),
            12.5,
            9.5,
            Some(&Brush::LinearGradient {
                a: w2c(knee.x + 8.0, knee.y),
                b: w2c(ankle.x - 8.0, ankle.y),
                c0: armor_hi,
                c1: armor_lo,
            }),
            Some(dark_ink),
        );
        // Cyber knee pad
        cv.rounded_box(
            w2c(knee.x + 3.0, knee.y),
            Vec2::new(11.0, 9.0),
            4.5,
            -0.1,
            Some(&Brush::Solid(armor_hi)),
            Some(thin_ink),
        );
        // Cyber-tabi boot
        let boot_poly = vec![
            w2c(ankle.x - 10.0, ankle.y + 6.0),
            w2c(ankle.x + 10.0, ankle.y + 4.0),
            w2c(ankle.x + 25.0, ankle.y - 10.0),
            w2c(ankle.x + 22.0, ankle.y - 16.0),
            w2c(ankle.x - 11.0, ankle.y - 16.0),
        ];
        cv.polygon(
            &boot_poly,
            2.5,
            Some(&Brush::Solid(Color::from_rgba8(
                (28.0 * shade) as u8,
                (32.0 * shade) as u8,
                (50.0 * shade) as u8,
                255,
            ))),
            Some(dark_ink),
            false,
        );
        // Glowing cyan shin strip
        cv.tapered_capsule(
            w2c(knee.x + 4.0, knee.y - 12.0),
            w2c(ankle.x + 4.0, ankle.y + 8.0),
            2.0,
            1.8,
            Some(&Brush::Solid(Color::from_rgba8(
                (40.0 * shade) as u8,
                (235.0 * shade) as u8,
                (255.0 * shade) as u8,
                235,
            ))),
            None,
        );
        cv
    };

    // 3. Back leg: hip (12, -24) -> knee (16, -84) -> ankle (12, -142)
    let leg_back_cv = build_leg(Vec2::new(12.0, -24.0), Vec2::new(16.0, -84.0), Vec2::new(12.0, -142.0), false);
    // 6. Front leg: hip (-12, -24) -> knee (-10, -84) -> ankle (-16, -142)
    let leg_front_cv = build_leg(Vec2::new(-12.0, -24.0), Vec2::new(-10.0, -84.0), Vec2::new(-16.0, -142.0), true);

    // 4. Back arm: shoulder (18, 52) -> elbow (32, 16) -> wrist (46, -16)
    let mut arm_back_cv = VectorCanvas::new(CANVAS, CANVAS);
    arm_back_cv.tapered_capsule(
        w2c(18.0, 52.0),
        w2c(32.0, 16.0),
        11.0,
        9.0,
        Some(&Brush::Solid(Color::from_rgba8(32, 38, 60, 255))),
        Some(dark_ink),
    );
    arm_back_cv.tapered_capsule(
        w2c(32.0, 16.0),
        w2c(46.0, -16.0),
        9.5,
        7.5,
        Some(&Brush::Solid(Color::from_rgba8(48, 56, 86, 255))),
        Some(dark_ink),
    );
    arm_back_cv.circle(
        w2c(48.0, -20.0),
        7.5,
        Some(&Brush::Solid(Color::from_rgba8(36, 40, 58, 255))),
        Some(thin_ink),
    );

    // 5. Torso armor + crimson waist obi + glowing cyan tech core + scarf collar
    let mut torso_cv = VectorCanvas::new(CANVAS, CANVAS);
    let chest_poly = vec![
        w2c(-24.0, 62.0),
        w2c(24.0, 62.0),
        w2c(26.0, 14.0),
        w2c(20.0, -28.0),
        w2c(-22.0, -28.0),
        w2c(-26.0, 14.0),
    ];
    let armor_grad = Brush::LinearGradient {
        a: w2c(18.0, 62.0),
        b: w2c(-20.0, -24.0),
        c0: Color::from_rgba8(68, 82, 122, 255),
        c1: Color::from_rgba8(22, 26, 44, 255),
    };
    torso_cv.polygon(&chest_poly, 6.0, Some(&armor_grad), Some(dark_ink), false);
    // Clipped chest shadow on left
    torso_cv.ellipse_clipped(
        w2c(-18.0, 18.0),
        18.0,
        46.0,
        0.05,
        &Brush::Solid(Color::from_rgba8(12, 15, 28, 130)),
        false,
    );
    // Armored pectoral plates
    torso_cv.rounded_box(
        w2c(6.0, 38.0),
        Vec2::new(15.0, 12.0),
        4.0,
        0.08,
        Some(&Brush::Solid(Color::from_rgba8(82, 98, 142, 255))),
        Some(thin_ink),
    );
    // Crimson waist obi sash
    torso_cv.rounded_box(
        w2c(0.0, -10.0),
        Vec2::new(24.0, 11.0),
        4.0,
        0.0,
        Some(&Brush::LinearGradient {
            a: w2c(-20.0, -6.0),
            b: w2c(20.0, -18.0),
            c0: Color::from_rgba8(220, 38, 68, 255),
            c1: Color::from_rgba8(130, 16, 40, 255),
        }),
        Some(thin_ink),
    );
    // Gold obi buckle
    torso_cv.rounded_box(
        w2c(6.0, -10.0),
        Vec2::new(7.0, 6.0),
        2.0,
        0.0,
        Some(&Brush::Solid(Color::from_rgba8(248, 198, 78, 255))),
        Some(thin_ink),
    );
    // Glowing cyan cyber chest core
    torso_cv.paint_glow(
        |p| p.distance(w2c(8.0, 36.0)) - 4.0,
        Color::from_rgba8(40, 240, 255, 190),
        10.0,
    );
    torso_cv.circle(
        w2c(8.0, 36.0),
        4.2,
        Some(&Brush::Solid(Color::from_rgba8(190, 252, 255, 255))),
        Some(Stroke::new(1.2, Color::from_rgba8(0, 185, 225, 255))),
    );
    // Crimson neck scarf wrap
    torso_cv.rounded_box(
        w2c(-2.0, 64.0),
        Vec2::new(24.0, 10.0),
        7.0,
        -0.06,
        Some(&Brush::LinearGradient {
            a: w2c(-16.0, 72.0),
            b: w2c(16.0, 56.0),
            c0: Color::from_rgba8(232, 42, 74, 255),
            c1: Color::from_rgba8(140, 16, 42, 255),
        }),
        Some(dark_ink),
    );

    // 7. Head: refined anime cyber-ronin head, angular jawline, sweeping forehead bangs & glowing visor
    let mut head_cv = VectorCanvas::new(CANVAS, CANVAS);
    // Neck stem
    head_cv.tapered_capsule(
        w2c(0.0, 65.0),
        w2c(2.0, 82.0),
        8.2,
        7.5,
        Some(&Brush::Solid(Color::from_rgba8(224, 180, 162, 255))),
        Some(thin_ink),
    );
    // Sharper anime jawline silhouette
    let face_poly = vec![
        w2c(-18.0, 114.0),
        w2c(19.0, 114.0),
        w2c(24.0, 93.0),
        w2c(17.0, 74.0),
        w2c(7.0, 67.0),
        w2c(-14.0, 76.0),
        w2c(-21.0, 96.0),
    ];
    head_cv.polygon(
        &face_poly,
        4.5,
        Some(&Brush::LinearGradient {
            a: w2c(12.0, 112.0),
            b: w2c(-14.0, 70.0),
            c0: Color::from_rgba8(255, 224, 206, 255),
            c1: Color::from_rgba8(222, 174, 155, 255),
        }),
        Some(dark_ink),
        false,
    );
    // Sleek cyber half-mask covering mouth/chin with metallic bevel & cyan vent lines
    let mask_poly = vec![
        w2c(-12.0, 84.0),
        w2c(22.0, 85.0),
        w2c(17.0, 73.0),
        w2c(7.0, 67.0),
        w2c(-14.0, 76.0),
    ];
    head_cv.polygon(
        &mask_poly,
        2.5,
        Some(&Brush::LinearGradient {
            a: w2c(12.0, 85.0),
            b: w2c(-10.0, 68.0),
            c0: Color::from_rgba8(54, 64, 98, 255),
            c1: Color::from_rgba8(18, 22, 40, 255),
        }),
        Some(thin_ink),
        false,
    );
    // Cyan respirator vent slits on mask
    head_cv.tapered_capsule(
        w2c(8.0, 78.0),
        w2c(16.0, 77.0),
        1.2,
        1.1,
        Some(&Brush::Solid(Color::from_rgba8(60, 245, 255, 220))),
        None,
    );
    // Glowing cyber visor across eyes with sharp aggressive slant
    head_cv.paint_glow(
        |p| {
            let q = p - w2c(10.0, 96.0);
            (q.x.abs() - 16.0).max(q.y.abs() - 4.5).max(0.0)
        },
        Color::from_rgba8(20, 235, 255, 210),
        13.0,
    );
    let visor_poly = vec![
        w2c(-8.0, 102.0),
        w2c(25.0, 99.0),
        w2c(26.0, 92.0),
        w2c(6.0, 90.0),
        w2c(-8.0, 94.0),
    ];
    head_cv.polygon(
        &visor_poly,
        2.0,
        Some(&Brush::LinearGradient {
            a: w2c(-4.0, 102.0),
            b: w2c(25.0, 90.0),
            c0: Color::from_rgba8(210, 255, 255, 255),
            c1: Color::from_rgba8(0, 200, 248, 255),
        }),
        Some(Stroke::new(1.8, Color::from_rgba8(12, 20, 40, 255))),
        false,
    );
    // Bright white visor specular streak
    head_cv.tapered_capsule(
        w2c(6.0, 98.0),
        w2c(22.0, 96.5),
        1.8,
        1.0,
        Some(&Brush::Solid(Color::from_rgba8(255, 255, 255, 245))),
        None,
    );
    // Hair crown base
    let hair_cap = vec![
        w2c(-25.0, 94.0),
        w2c(-28.0, 114.0),
        w2c(-16.0, 132.0),
        w2c(6.0, 135.0),
        w2c(25.0, 124.0),
        w2c(29.0, 106.0),
        w2c(16.0, 108.0),
        w2c(-10.0, 106.0),
    ];
    let crown_grad = Brush::LinearGradient {
        a: w2c(4.0, 136.0),
        b: w2c(-22.0, 94.0),
        c0: Color::from_rgba8(54, 62, 108, 255),
        c1: Color::from_rgba8(18, 22, 46, 255),
    };
    head_cv.polygon(&hair_cap, 3.0, Some(&crown_grad), Some(dark_ink), false);
    // Razor-sharp anime bangs & windswept spikes over visor + sideburn lock!
    let bang1 = sample_smooth_ribbon(
        &[(w2c(12.0, 126.0), 6.5), (w2c(24.0, 112.0), 4.2), (w2c(34.0, 98.0), 1.0)],
        6,
    );
    let bang2 = sample_smooth_ribbon(
        &[(w2c(2.0, 124.0), 6.0), (w2c(10.0, 108.0), 3.8), (w2c(16.0, 93.0), 0.9)],
        6,
    );
    let bang3 = sample_smooth_ribbon(
        &[(w2c(-12.0, 116.0), 6.2), (w2c(-18.0, 96.0), 4.2), (w2c(-15.0, 74.0), 1.1)],
        6,
    );
    let crest_spike = sample_smooth_ribbon(
        &[(w2c(-10.0, 128.0), 6.0), (w2c(-24.0, 134.0), 3.6), (w2c(-38.0, 131.0), 1.0)],
        6,
    );
    head_cv.tapered_ribbon(&crest_spike, Some(&crown_grad), Some(thin_ink), false, false);
    head_cv.tapered_ribbon(&bang3, Some(&crown_grad), Some(thin_ink), false, false);
    head_cv.tapered_ribbon(&bang1, Some(&crown_grad), Some(thin_ink), false, false);
    head_cv.tapered_ribbon(&bang2, Some(&crown_grad), Some(thin_ink), false, false);
    // Crisp cyan anime hair halo highlight
    let halo = sample_smooth_ribbon(
        &[(w2c(-12.0, 124.0), 2.2), (w2c(4.0, 126.0), 2.8), (w2c(18.0, 119.0), 1.8)],
        6,
    );
    head_cv.tapered_ribbon(
        &halo,
        Some(&Brush::Solid(Color::from_rgba8(120, 232, 255, 165))),
        None,
        true,
        true,
    );

    // 8. Curved Plasma Tachi Katana (hilt at hand (36, 4), graceful curved blade to (156, 94))
    let mut katana_cv = VectorCanvas::new(CANVAS, CANVAS);
    let hilt_end = Vec2::new(12.0, -14.0);
    let guard = Vec2::new(40.0, 7.0);
    let mid = Vec2::new(98.0, 48.0);
    let tip = Vec2::new(158.0, 98.0);
    // Cyan plasma glow aura along curved blade
    let blade_spine = sample_smooth_ribbon(
        &[(w2c(guard.x, guard.y), 4.0), (w2c(mid.x, mid.y), 3.6), (w2c(tip.x, tip.y), 1.2)],
        8,
    );
    katana_cv.paint_glow(
        |p| {
            let mut d = f32::INFINITY;
            for w in blade_spine.windows(2) {
                d = d.min(crate::vector::sd_tapered_capsule(p, w[0].0, w[1].0, w[0].1, w[1].1));
            }
            d
        },
        Color::from_rgba8(30, 235, 255, 205),
        11.0,
    );
    // Curved blade polygon
    let blade_poly = vec![
        w2c(guard.x - 2.0, guard.y + 4.8),
        w2c(mid.x - 2.0, mid.y + 4.5),
        w2c(tip.x - 8.0, tip.y + 2.5),
        w2c(tip.x + 2.0, tip.y + 1.5),
        w2c(tip.x - 3.0, tip.y - 4.2),
        w2c(mid.x + 3.0, mid.y - 3.2),
        w2c(guard.x + 3.0, guard.y - 3.4),
    ];
    katana_cv.polygon(
        &blade_poly,
        0.7,
        Some(&Brush::LinearGradient {
            a: w2c(guard.x, guard.y + 6.0),
            b: w2c(tip.x, tip.y - 6.0),
            c0: Color::from_rgba8(238, 248, 255, 255),
            c1: Color::from_rgba8(116, 148, 186, 255),
        }),
        Some(Stroke::new(1.5, ink())),
        false,
    );
    // Glowing plasma cutting edge + white tip flare
    let edge_ribbon = sample_smooth_ribbon(
        &[
            (w2c(guard.x + 2.0, guard.y - 2.2), 2.1),
            (w2c(mid.x + 2.0, mid.y - 2.0), 1.9),
            (w2c(tip.x - 1.0, tip.y - 1.2), 1.1),
        ],
        8,
    );
    katana_cv.tapered_ribbon(
        &edge_ribbon,
        Some(&Brush::Solid(Color::from_rgba8(155, 255, 255, 255))),
        None,
        false,
        true,
    );
    katana_cv.circle(
        w2c(tip.x, tip.y),
        3.2,
        Some(&Brush::Solid(Color::from_rgba8(255, 255, 255, 230))),
        None,
    );
    // Hilt tsuka + gold tsuba handguard + pommel
    katana_cv.tapered_capsule(
        w2c(hilt_end.x, hilt_end.y),
        w2c(guard.x, guard.y),
        4.4,
        4.8,
        Some(&Brush::Solid(Color::from_rgba8(32, 20, 36, 255))),
        Some(thin_ink),
    );
    katana_cv.circle(
        w2c(hilt_end.x, hilt_end.y),
        4.6,
        Some(&Brush::Solid(Color::from_rgba8(238, 186, 68, 255))),
        Some(thin_ink),
    );
    katana_cv.rounded_box(
        w2c(guard.x, guard.y),
        Vec2::new(3.6, 12.0),
        1.5,
        -0.64,
        Some(&Brush::Solid(Color::from_rgba8(248, 198, 72, 255))),
        Some(thin_ink),
    );

    // 9. Front sword-wielding arm: shoulder (-18, 52) -> elbow (-2, 14) -> hand (34, 4)
    let mut arm_front_cv = VectorCanvas::new(CANVAS, CANVAS);
    arm_front_cv.tapered_capsule(
        w2c(-18.0, 52.0),
        w2c(-2.0, 14.0),
        12.5,
        10.5,
        Some(&Brush::LinearGradient {
            a: w2c(-24.0, 56.0),
            b: w2c(6.0, 12.0),
            c0: Color::from_rgba8(64, 78, 116, 255),
            c1: Color::from_rgba8(28, 34, 56, 255),
        }),
        Some(dark_ink),
    );
    arm_front_cv.tapered_capsule(
        w2c(-2.0, 14.0),
        w2c(34.0, 4.0),
        10.5,
        8.5,
        Some(&Brush::LinearGradient {
            a: w2c(0.0, 22.0),
            b: w2c(34.0, -4.0),
            c0: Color::from_rgba8(82, 98, 142, 255),
            c1: Color::from_rgba8(32, 38, 62, 255),
        }),
        Some(dark_ink),
    );
    // Layered samurai shoulder pauldron (sode)
    arm_front_cv.rounded_box(
        w2c(-20.0, 54.0),
        Vec2::new(15.0, 11.5),
        5.5,
        0.25,
        Some(&Brush::LinearGradient {
            a: w2c(-28.0, 64.0),
            b: w2c(-12.0, 42.0),
            c0: Color::from_rgba8(210, 40, 68, 255),
            c1: Color::from_rgba8(110, 16, 36, 255),
        }),
        Some(dark_ink),
    );
    // Glowing gauntlet trim & gloved hand
    arm_front_cv.tapered_capsule(
        w2c(6.0, 13.0),
        w2c(26.0, 7.0),
        2.0,
        1.8,
        Some(&Brush::Solid(Color::from_rgba8(50, 240, 255, 235))),
        None,
    );
    arm_front_cv.circle(
        w2c(35.0, 4.0),
        8.2,
        Some(&Brush::Solid(Color::from_rgba8(34, 40, 58, 255))),
        Some(thin_ink),
    );

    // 10. Additive Plasma Slash Energy Crescent Arc (fades in during sword cleave!)
    let mut slash_cv = VectorCanvas::new(CANVAS, CANVAS);
    let arc_knots = sample_smooth_ribbon(
        &[
            (w2c(30.0, 138.0), 2.5),
            (w2c(98.0, 115.0), 12.0),
            (w2c(144.0, 52.0), 18.0),
            (w2c(142.0, -24.0), 13.0),
            (w2c(98.0, -82.0), 3.0),
        ],
        8,
    );
    slash_cv.paint_glow(
        |p| {
            let mut d = f32::INFINITY;
            for w in arc_knots.windows(2) {
                d = d.min(crate::vector::sd_tapered_capsule(p, w[0].0, w[1].0, w[0].1 * 0.7, w[1].1 * 0.7));
            }
            d
        },
        Color::from_rgba8(255, 45, 165, 175),
        18.0,
    );
    slash_cv.tapered_ribbon(
        &arc_knots,
        Some(&Brush::LinearGradient {
            a: w2c(40.0, 135.0),
            b: w2c(140.0, -60.0),
            c0: Color::from_rgba8(90, 250, 255, 220),
            c1: Color::from_rgba8(255, 70, 185, 230),
        }),
        None,
        false,
        true,
    );
    let core_knots = sample_smooth_ribbon(
        &[
            (w2c(46.0, 128.0), 1.5),
            (w2c(104.0, 108.0), 5.5),
            (w2c(144.0, 48.0), 7.5),
            (w2c(138.0, -22.0), 4.5),
            (w2c(104.0, -72.0), 1.2),
        ],
        8,
    );
    slash_cv.tapered_ribbon(
        &core_knots,
        Some(&Brush::Solid(Color::from_rgba8(245, 255, 255, 245))),
        None,
        false,
        true,
    );

    // 11. Fluttering crimson neck scarf ribbon tail (3-bone Spring physics trailing behind collar!)
    let mut scarf_cv = VectorCanvas::new(CANVAS, CANVAS);
    let scarf_rib = sample_smooth_ribbon(
        &[
            (w2c(-14.0, 62.0), 7.2),
            (w2c(-46.0, 56.0), 8.2),
            (w2c(-78.0, 42.0), 7.6),
            (w2c(-112.0, 26.0), 5.6),
            (w2c(-132.0, 18.0), 2.2),
        ],
        8,
    );
    let scarf_grad = Brush::LinearGradient {
        a: w2c(-14.0, 64.0),
        b: w2c(-132.0, 18.0),
        c0: Color::from_rgba8(245, 52, 86, 255),
        c1: Color::from_rgba8(172, 22, 52, 255),
    };
    scarf_cv.tapered_ribbon(&scarf_rib, Some(&scarf_grad), Some(thin_ink), false, false);
    // Gold glowing end stripe on scarf tail
    scarf_cv.tapered_capsule(
        w2c(-110.0, 27.0),
        w2c(-126.0, 20.0),
        4.2,
        2.0,
        Some(&Brush::Solid(Color::from_rgba8(255, 204, 82, 235))),
        None,
    );

    vec![
        make_layer("cape", cape_cv),
        make_layer("hair_back", hair_cv),
        make_layer("scarf_tail", scarf_cv),
        make_layer("leg_back", leg_back_cv),
        make_layer("arm_back", arm_back_cv),
        make_layer("torso", torso_cv),
        make_layer("leg_front", leg_front_cv),
        make_layer("head", head_cv),
        make_layer("katana", katana_cv),
        make_layer("arm_front", arm_front_cv),
        make_layer("sword_slash", slash_cv),
    ]
}

/// Build the complete Cyber Ronin `ShowcaseAsset` (layered artwork, packed atlas, CDT meshes,
/// geodesic heat-diffusion DQS weights, 2-bone IK, Verlet physics, and 3 rich animation clips).
pub fn build_cyber_ronin() -> ShowcaseAsset {
    let layers = synthesize_ronin_layers();
    let atlas = pack_showcase_atlas("cyber_ronin", &layers);

    let mut skel = SkeletonData::new("cyber_ronin");
    skel.width = CANVAS as f32;
    skel.height = CANVAS as f32;
    skel.fps = 60.0;

    // Hierarchy: root at ground (0, -155)
    let root = skel.add_bone(BoneData::new("root", None).with_pos(0.0, -155.0));
    let hips = skel.add_bone(
        BoneData::new("hips", Some(root))
            .with_pos(0.0, 131.0) // world (0, -24)
            .with_length(30.0)
            .with_rotation(90.0),
    );
    let chest = skel.add_bone(
        BoneData::new("chest", Some(hips))
            .with_pos(30.0, 0.0) // world (0, 6)
            .with_length(56.0)
            .with_rotation(0.0), // world (0, 62)
    );
    let head = skel.add_bone(
        BoneData::new("head", Some(chest))
            .with_pos(58.0, 0.0) // world (0, 64)
            .with_length(56.0)
            .with_rotation(0.0),
    );

    // Ponytail physics chain (3 segments starting at (-16, 106), angle ~ -140 deg)
    let hair0 = skel.add_bone(
        BoneData::new("hair0", Some(head))
            .with_pos(42.0, 16.0) // local in head(+Y=+90): world (-16, 106)
            .with_length(34.0)
            .with_rotation(112.0), // world 202 deg (down-left)
    );
    let hair1 = skel.add_bone(
        BoneData::new("hair1", Some(hair0))
            .with_pos(34.0, 0.0)
            .with_length(36.0)
            .with_rotation(18.0),
    );
    let hair2 = skel.add_bone(
        BoneData::new("hair2", Some(hair1))
            .with_pos(36.0, 0.0)
            .with_length(36.0)
            .with_rotation(12.0),
    );

    // Crimson battle cape physics chain (4 segments starting from shoulder (-14, 56))
    let cape0 = skel.add_bone(
        BoneData::new("cape0", Some(chest))
            .with_pos(50.0, 14.0) // world (-14, 56)
            .with_length(46.0)
            .with_rotation(150.0), // world 240 deg (down-left)
    );
    let cape1 = skel.add_bone(
        BoneData::new("cape1", Some(cape0))
            .with_pos(46.0, 0.0)
            .with_length(48.0)
            .with_rotation(6.0),
    );
    let cape2 = skel.add_bone(
        BoneData::new("cape2", Some(cape1))
            .with_pos(48.0, 0.0)
            .with_length(48.0)
            .with_rotation(4.0),
    );
    let cape3 = skel.add_bone(
        BoneData::new("cape3", Some(cape2))
            .with_pos(48.0, 0.0)
            .with_length(44.0)
            .with_rotation(4.0),
    );

    // Flowing crimson scarf ribbon physics chain (3 segments trailing behind collar (-14, 62))
    let scarf0 = skel.add_bone(
        BoneData::new("scarf0", Some(chest))
            .with_pos(56.0, 14.0) // world (-14, 62)
            .with_length(38.0)
            .with_rotation(102.0), // world 192 deg (sweeping left-down)
    );
    let scarf1 = skel.add_bone(
        BoneData::new("scarf1", Some(scarf0))
            .with_pos(38.0, 0.0)
            .with_length(40.0)
            .with_rotation(12.0),
    );
    let scarf2 = skel.add_bone(
        BoneData::new("scarf2", Some(scarf1))
            .with_pos(40.0, 0.0)
            .with_length(42.0)
            .with_rotation(6.0),
    );

    // Back arm (shoulder at world (18, 52))
    let arm_b_u = skel.add_bone(
        BoneData::new("arm_b_u", Some(chest))
            .with_pos(46.0, -18.0)
            .with_length(38.0)
            .with_rotation(-158.0), // world -68 deg
    );
    let arm_b_l = skel.add_bone(
        BoneData::new("arm_b_l", Some(arm_b_u))
            .with_pos(38.0, 0.0)
            .with_length(36.0)
            .with_rotation(4.0),
    );

    // Front sword arm: shoulder world (-18, 52) -> elbow (-2, 14) [len=41.2, ang=-67.2°] -> hand (34, 4) [len=37.4, ang=-15.5°]
    let arm_f_u = skel.add_bone(
        BoneData::new("arm_f_u", Some(chest))
            .with_pos(46.0, 18.0)
            .with_length(41.2)
            .with_rotation(-157.2), // world -67.2 deg
    );
    let arm_f_l = skel.add_bone(
        BoneData::new("arm_f_l", Some(arm_f_u))
            .with_pos(41.2, 0.0)
            .with_length(37.4)
            .with_rotation(51.7), // world -15.5 deg
    );
    let hand_f = skel.add_bone(
        BoneData::new("hand_f", Some(arm_f_l))
            .with_pos(37.4, 0.0)
            .with_length(24.0)
            .with_rotation(52.0), // aims katana blade up-right ~36.5°
    );
    let hand_f_ik = skel.add_bone(
        BoneData::new("hand_f_ik", Some(root)).with_pos(34.0, 159.0), // world (34, 4)
    );

    // Back leg: hip world (12, -24) -> knee (16, -84) [len=60.1, ang=-86.2°] -> ankle (12, -142) [len=58.1, ang=-93.9°]
    let thigh_b = skel.add_bone(
        BoneData::new("thigh_b", Some(hips))
            .with_pos(0.0, -12.0)
            .with_length(60.1)
            .with_rotation(-176.2), // world -86.2 deg
    );
    let shin_b = skel.add_bone(
        BoneData::new("shin_b", Some(thigh_b))
            .with_pos(60.1, 0.0)
            .with_length(58.1)
            .with_rotation(-7.7),
    );
    let foot_b_ik = skel.add_bone(
        BoneData::new("foot_b_ik", Some(root)).with_pos(12.0, 13.0), // world (12, -142)
    );

    // Front leg: hip world (-12, -24) -> knee (-10, -84) [len=60.0, ang=-88.1°] -> ankle (-16, -142) [len=58.3, ang=-95.9°]
    let thigh_f = skel.add_bone(
        BoneData::new("thigh_f", Some(hips))
            .with_pos(0.0, 12.0)
            .with_length(60.0)
            .with_rotation(-178.1), // world -88.1 deg
    );
    let shin_f = skel.add_bone(
        BoneData::new("shin_f", Some(thigh_f))
            .with_pos(60.0, 0.0)
            .with_length(58.3)
            .with_rotation(-7.8),
    );
    let foot_f_ik = skel.add_bone(
        BoneData::new("foot_f_ik", Some(root)).with_pos(-16.0, 13.0), // world (-16, -142)
    );

    // Slash VFX anchor attached to chest
    let slash_bone = skel.add_bone(BoneData::new("slash_vfx", Some(chest)).with_pos(20.0, 0.0));

    skel.compute_bind_poses();

    // Attach all 10 layers as CDT meshes with geodesic heat-diffusion DQS weights
    let cw = CANVAS as f32;
    let ch = CANVAS as f32;
    type SlotSpec<'a> = (&'a str, usize, &'a [usize], SkinningMode, BlendMode, f32);
    let specs: &[SlotSpec<'_>] = &[
        ("cape", cape0, &[cape0, cape1, cape2, cape3], SkinningMode::Dqs, BlendMode::Normal, 16.0),
        ("hair_back", hair0, &[hair0, hair1, hair2], SkinningMode::Dqs, BlendMode::Normal, 13.0),
        ("scarf_tail", scarf0, &[scarf0, scarf1, scarf2], SkinningMode::Dqs, BlendMode::Normal, 12.0),
        ("leg_back", thigh_b, &[thigh_b, shin_b], SkinningMode::Dqs, BlendMode::Normal, 14.0),
        ("arm_back", arm_b_u, &[arm_b_u, arm_b_l], SkinningMode::Dqs, BlendMode::Normal, 12.0),
        ("torso", hips, &[hips, chest], SkinningMode::Dqs, BlendMode::Normal, 14.0),
        ("leg_front", thigh_f, &[thigh_f, shin_f], SkinningMode::Dqs, BlendMode::Normal, 14.0),
        ("head", head, &[head], SkinningMode::Dqs, BlendMode::Normal, 15.0),
        ("katana", hand_f, &[hand_f], SkinningMode::Dqs, BlendMode::Normal, 16.0),
        ("arm_front", arm_f_u, &[arm_f_u, arm_f_l], SkinningMode::Dqs, BlendMode::Normal, 13.0),
        ("sword_slash", slash_bone, &[slash_bone], SkinningMode::Dqs, BlendMode::Additive, 18.0),
    ];

    for &(name, sbone, bind, skin, blend, spacing) in specs {
        if let Some(layer) = layers.iter().find(|l| l.name == name) {
            attach_cdt_layer(
                &mut skel, &atlas, layer, cw, ch, name, sbone, bind, skin, blend, spacing,
            );
        }
    }

    // Hide sword_slash by default in setup pose (alpha = 0); illuminated only during slash strike!
    let slash_slot = skel.find_slot("sword_slash").unwrap();
    skel.slots[slash_slot].color = Color::new(1.0, 1.0, 1.0, 0.0);

    // Constraints: 3 two-bone Analytic IK chains (knees bend forward = bend_positive false, elbow bends up = true)
    let mut constraints = ConstraintRig::default();
    let mut leg_f_ik = IkConstraintData::two_bone("leg_front_ik", thigh_f, shin_f, foot_f_ik, false);
    leg_f_ik.order = 0;
    leg_f_ik.softness = 6.0;
    let mut leg_b_ik = IkConstraintData::two_bone("leg_back_ik", thigh_b, shin_b, foot_b_ik, false);
    leg_b_ik.order = 1;
    leg_b_ik.softness = 6.0;
    let mut arm_ik = IkConstraintData::two_bone("sword_arm_ik", arm_f_u, arm_f_l, hand_f_ik, true);
    arm_ik.order = 2;
    arm_ik.softness = 5.0;
    constraints.ik = vec![leg_f_ik, leg_b_ik, arm_ik];

    // Secondary Physics: expressive billowing Verlet cape + wind-whipped ponytail
    let mut cape_phys = PhysicsChainData::new("cape_flow", vec![cape0, cape1, cape2, cape3]);
    cape_phys.solver = PhysicsSolver::Verlet;
    cape_phys.inertia = 0.90;
    cape_phys.stiffness = 5.4;
    cape_phys.damping = 0.13;
    cape_phys.gravity = 210.0;
    cape_phys.wind_x = -290.0;
    cape_phys.wind_gust = 220.0;
    cape_phys.wind_freq = 2.0;
    cape_phys.max_angle_deg = 62.0;

    let mut hair_phys = PhysicsChainData::new("ponytail_flow", vec![hair0, hair1, hair2]);
    hair_phys.solver = PhysicsSolver::Verlet;
    hair_phys.inertia = 0.84;
    hair_phys.stiffness = 12.0;
    hair_phys.damping = 0.19;
    hair_phys.gravity = 165.0;
    hair_phys.wind_x = -255.0;
    hair_phys.wind_gust = 155.0;
    hair_phys.wind_freq = 2.2;
    hair_phys.max_angle_deg = 40.0;

    let mut scarf_phys = PhysicsChainData::new("scarf_ribbon", vec![scarf0, scarf1, scarf2]);
    scarf_phys.solver = PhysicsSolver::Spring;
    scarf_phys.inertia = 0.88;
    scarf_phys.stiffness = 11.0;
    scarf_phys.damping = 0.16;
    scarf_phys.gravity = 95.0;
    scarf_phys.wind_x = -310.0;
    scarf_phys.wind_gust = 195.0;
    scarf_phys.wind_freq = 2.6;
    scarf_phys.max_angle_deg = 46.0;

    let physics_chains = vec![cape_phys, hair_phys, scarf_phys];

    // ========================================================================
    // Animation 1: `idle` (1.2s loop — breathing stance + poised katana)
    // ========================================================================
    let mut idle = AnimationClip::new("idle", 1.2, true);
    idle.add_translate(
        hips,
        vec![
            Vec2Keyframe::new(0.0, 0.0, 0.0, Curve::EASE_IN_OUT),
            Vec2Keyframe::new(0.6, 0.0, -5.0, Curve::EASE_IN_OUT),
            Vec2Keyframe::new(1.2, 0.0, 0.0, Curve::Linear),
        ],
    );
    idle.add_rotate(
        chest,
        vec![
            ScalarKeyframe::new(0.0, -2.0, Curve::EASE_IN_OUT),
            ScalarKeyframe::new(0.6, 3.0, Curve::EASE_IN_OUT),
            ScalarKeyframe::new(1.2, -2.0, Curve::Linear),
        ],
    );
    idle.add_rotate(
        head,
        vec![
            ScalarKeyframe::new(0.0, 2.0, Curve::EASE_IN_OUT),
            ScalarKeyframe::new(0.6, -3.5, Curve::EASE_IN_OUT),
            ScalarKeyframe::new(1.2, 2.0, Curve::Linear),
        ],
    );
    idle.add_translate(
        hand_f_ik,
        vec![
            Vec2Keyframe::new(0.0, 0.0, 0.0, Curve::EASE_IN_OUT),
            Vec2Keyframe::new(0.6, 4.0, -5.0, Curve::EASE_IN_OUT),
            Vec2Keyframe::new(1.2, 0.0, 0.0, Curve::Linear),
        ],
    );
    idle.add_rotate(
        hand_f,
        vec![
            ScalarKeyframe::new(0.0, 0.0, Curve::EASE_IN_OUT),
            ScalarKeyframe::new(0.6, -6.0, Curve::EASE_IN_OUT),
            ScalarKeyframe::new(1.2, 0.0, Curve::Linear),
        ],
    );

    // ========================================================================
    // Animation 2: `run` (0.8s loop — full-stride cyberpunk dash with IK feet)
    // ========================================================================
    let mut run = AnimationClip::new("run", 0.8, true);
    run.add_translate(
        hips,
        vec![
            Vec2Keyframe::new(0.0, 0.0, -14.0, Curve::EASE_IN_OUT),
            Vec2Keyframe::new(0.2, 2.0, -2.0, Curve::EASE_IN_OUT),
            Vec2Keyframe::new(0.4, 0.0, -14.0, Curve::EASE_IN_OUT),
            Vec2Keyframe::new(0.6, 2.0, -2.0, Curve::EASE_IN_OUT),
            Vec2Keyframe::new(0.8, 0.0, -14.0, Curve::Linear),
        ],
    );
    run.add_rotate(
        hips,
        vec![
            ScalarKeyframe::new(0.0, -12.0, Curve::EASE_IN_OUT),
            ScalarKeyframe::new(0.4, -15.0, Curve::EASE_IN_OUT),
            ScalarKeyframe::new(0.8, -12.0, Curve::Linear),
        ],
    );
    run.add_rotate(
        chest,
        vec![
            ScalarKeyframe::new(0.0, -7.0, Curve::EASE_IN_OUT),
            ScalarKeyframe::new(0.2, -3.0, Curve::EASE_IN_OUT),
            ScalarKeyframe::new(0.4, -8.0, Curve::EASE_IN_OUT),
            ScalarKeyframe::new(0.6, -3.0, Curve::EASE_IN_OUT),
            ScalarKeyframe::new(0.8, -7.0, Curve::Linear),
        ],
    );
    run.add_rotate(
        head,
        vec![
            ScalarKeyframe::new(0.0, 15.0, Curve::EASE_IN_OUT),
            ScalarKeyframe::new(0.4, 18.0, Curve::EASE_IN_OUT),
            ScalarKeyframe::new(0.8, 15.0, Curve::Linear),
        ],
    );
    // Front foot IK cycle (heroic wider athletic stride)
    run.add_translate(
        foot_f_ik,
        vec![
            Vec2Keyframe::new(0.0, 58.0, 6.0, Curve::EASE_IN_OUT),
            Vec2Keyframe::new(0.2, 6.0, 0.0, Curve::Linear),
            Vec2Keyframe::new(0.4, -50.0, 18.0, Curve::EASE_OUT),
            Vec2Keyframe::new(0.6, 12.0, 34.0, Curve::EASE_IN_OUT),
            Vec2Keyframe::new(0.8, 58.0, 6.0, Curve::Linear),
        ],
    );
    // Back foot IK cycle (opposite phase by 0.4s)
    run.add_translate(
        foot_b_ik,
        vec![
            Vec2Keyframe::new(0.0, -54.0, 18.0, Curve::EASE_OUT),
            Vec2Keyframe::new(0.2, -4.0, 34.0, Curve::EASE_IN_OUT),
            Vec2Keyframe::new(0.4, 52.0, 6.0, Curve::EASE_IN_OUT),
            Vec2Keyframe::new(0.6, -4.0, 0.0, Curve::Linear),
            Vec2Keyframe::new(0.8, -54.0, 18.0, Curve::Linear),
        ],
    );
    // Trailing katana dash stance (clean elbow clearance, no crease fold)
    run.add_translate(
        hand_f_ik,
        vec![
            Vec2Keyframe::new(0.0, -16.0, -6.0, Curve::EASE_IN_OUT),
            Vec2Keyframe::new(0.4, -6.0, 4.0, Curve::EASE_IN_OUT),
            Vec2Keyframe::new(0.8, -16.0, -6.0, Curve::Linear),
        ],
    );
    run.add_rotate(
        hand_f,
        vec![
            ScalarKeyframe::new(0.0, -48.0, Curve::EASE_IN_OUT),
            ScalarKeyframe::new(0.4, -36.0, Curve::EASE_IN_OUT),
            ScalarKeyframe::new(0.8, -48.0, Curve::Linear),
        ],
    );
    run.add_rotate(
        arm_b_u,
        vec![
            ScalarKeyframe::new(0.0, 35.0, Curve::EASE_IN_OUT),
            ScalarKeyframe::new(0.4, -25.0, Curve::EASE_IN_OUT),
            ScalarKeyframe::new(0.8, 35.0, Curve::Linear),
        ],
    );

    // ========================================================================
    // Animation 3: `slash` (0.9s loop — explosive iaijutsu katana cleave + plasma arc!)
    // ========================================================================
    let mut slash = AnimationClip::new("slash", 0.9, true);
    slash.add_translate(
        hips,
        vec![
            Vec2Keyframe::new(0.0, 0.0, -6.0, Curve::EASE_OUT),
            Vec2Keyframe::new(0.25, -18.0, -14.0, Curve::EASE_IN),
            Vec2Keyframe::new(0.45, 22.0, -18.0, Curve::SNAPPY),
            Vec2Keyframe::new(0.68, 12.0, -10.0, Curve::EASE_IN_OUT),
            Vec2Keyframe::new(0.9, 0.0, -6.0, Curve::Linear),
        ],
    );
    slash.add_rotate(
        chest,
        vec![
            ScalarKeyframe::new(0.0, 0.0, Curve::EASE_OUT),
            ScalarKeyframe::new(0.25, 20.0, Curve::EASE_IN),
            ScalarKeyframe::new(0.45, -24.0, Curve::SNAPPY),
            ScalarKeyframe::new(0.68, -14.0, Curve::EASE_IN_OUT),
            ScalarKeyframe::new(0.9, 0.0, Curve::Linear),
        ],
    );
    slash.add_rotate(
        head,
        vec![
            ScalarKeyframe::new(0.0, 0.0, Curve::EASE_OUT),
            ScalarKeyframe::new(0.25, -14.0, Curve::EASE_IN),
            ScalarKeyframe::new(0.45, 22.0, Curve::SNAPPY),
            ScalarKeyframe::new(0.9, 0.0, Curve::Linear),
        ],
    );
    // Wide lunging stance with IK legs planted firmly
    slash.add_translate(
        foot_f_ik,
        vec![
            Vec2Keyframe::new(0.0, 12.0, 0.0, Curve::EASE_OUT),
            Vec2Keyframe::new(0.25, 0.0, 0.0, Curve::EASE_IN),
            Vec2Keyframe::new(0.45, 38.0, 0.0, Curve::SNAPPY),
            Vec2Keyframe::new(0.9, 12.0, 0.0, Curve::Linear),
        ],
    );
    slash.add_translate(
        foot_b_ik,
        vec![
            Vec2Keyframe::new(0.0, -14.0, 0.0, Curve::EASE_OUT),
            Vec2Keyframe::new(0.25, -24.0, 0.0, Curve::EASE_IN),
            Vec2Keyframe::new(0.45, -30.0, 0.0, Curve::SNAPPY),
            Vec2Keyframe::new(0.9, -14.0, 0.0, Curve::Linear),
        ],
    );
    // Overhead wind-up (0.22s) -> blazing forward cleave (0.42s) -> low follow-through (0.56s) -> recovery!
    slash.add_translate(
        hand_f_ik,
        vec![
            Vec2Keyframe::new(0.0, 0.0, 4.0, Curve::EASE_OUT),
            Vec2Keyframe::new(0.22, -40.0, 62.0, Curve::EASE_IN),
            Vec2Keyframe::new(0.36, 36.0, 22.0, Curve::SNAPPY),
            Vec2Keyframe::new(0.48, 46.0, -28.0, Curve::EASE_OUT),
            Vec2Keyframe::new(0.68, 28.0, -14.0, Curve::EASE_IN_OUT),
            Vec2Keyframe::new(0.9, 0.0, 4.0, Curve::Linear),
        ],
    );
    slash.add_rotate(
        hand_f,
        vec![
            ScalarKeyframe::new(0.0, 0.0, Curve::EASE_OUT),
            ScalarKeyframe::new(0.22, 82.0, Curve::EASE_IN),
            ScalarKeyframe::new(0.36, 10.0, Curve::SNAPPY),
            ScalarKeyframe::new(0.48, -74.0, Curve::EASE_OUT),
            ScalarKeyframe::new(0.68, -40.0, Curve::EASE_IN_OUT),
            ScalarKeyframe::new(0.9, 0.0, Curve::Linear),
        ],
    );
    slash.add_rotate(
        arm_b_u,
        vec![
            ScalarKeyframe::new(0.0, 0.0, Curve::EASE_IN_OUT),
            ScalarKeyframe::new(0.22, 32.0, Curve::EASE_IN),
            ScalarKeyframe::new(0.45, -44.0, Curve::SNAPPY),
            ScalarKeyframe::new(0.9, 0.0, Curve::Linear),
        ],
    );
    // Sync additive plasma crescent EXACTLY to blade cleave frames (F04 0.34s .. F06 0.56s)!
    slash.add_rotate(
        slash_bone,
        vec![
            ScalarKeyframe::new(0.0, 12.0, Curve::Linear),
            ScalarKeyframe::new(0.34, 14.0, Curve::EASE_OUT),
            ScalarKeyframe::new(0.56, -12.0, Curve::Linear),
            ScalarKeyframe::new(0.9, 12.0, Curve::Linear),
        ],
    );
    slash.slot_color.push(SlotColorTimeline {
        slot_index: slash_slot,
        frames: vec![
            ColorKeyframe { time: 0.0, color: Color::new(1.0, 1.0, 1.0, 0.0), curve: Curve::Stepped },
            ColorKeyframe { time: 0.32, color: Color::new(1.0, 1.0, 1.0, 0.0), curve: Curve::EASE_OUT },
            ColorKeyframe { time: 0.38, color: Color::new(1.0, 1.0, 1.0, 0.92), curve: Curve::Linear },
            ColorKeyframe { time: 0.48, color: Color::new(1.0, 1.0, 1.0, 0.98), curve: Curve::EASE_IN },
            ColorKeyframe { time: 0.62, color: Color::new(1.0, 1.0, 1.0, 0.0), curve: Curve::Linear },
            ColorKeyframe { time: 0.9, color: Color::new(1.0, 1.0, 1.0, 0.0), curve: Curve::Linear },
        ],
    });

    // ========================================================================
    // Animation 4: `guard_parry` (0.9s loop — defensive katana parry & crisp counter-deflect)
    // ========================================================================
    let mut parry = AnimationClip::new("guard_parry", 0.9, true);
    parry.add_translate(
        hips,
        vec![
            Vec2Keyframe::new(0.0, 0.0, -8.0, Curve::EASE_IN_OUT),
            Vec2Keyframe::new(0.32, -10.0, -18.0, Curve::SNAPPY),
            Vec2Keyframe::new(0.58, 8.0, -10.0, Curve::EASE_OUT),
            Vec2Keyframe::new(0.9, 0.0, -8.0, Curve::Linear),
        ],
    );
    parry.add_rotate(
        chest,
        vec![
            ScalarKeyframe::new(0.0, 4.0, Curve::EASE_IN_OUT),
            ScalarKeyframe::new(0.32, 14.0, Curve::SNAPPY),
            ScalarKeyframe::new(0.58, -10.0, Curve::EASE_OUT),
            ScalarKeyframe::new(0.9, 4.0, Curve::Linear),
        ],
    );
    parry.add_translate(
        hand_f_ik,
        vec![
            Vec2Keyframe::new(0.0, 10.0, 14.0, Curve::EASE_IN_OUT),
            Vec2Keyframe::new(0.32, 22.0, 34.0, Curve::SNAPPY),
            Vec2Keyframe::new(0.58, 36.0, 18.0, Curve::EASE_OUT),
            Vec2Keyframe::new(0.9, 10.0, 14.0, Curve::Linear),
        ],
    );
    parry.add_rotate(
        hand_f,
        vec![
            ScalarKeyframe::new(0.0, 28.0, Curve::EASE_IN_OUT),
            ScalarKeyframe::new(0.32, 54.0, Curve::SNAPPY),
            ScalarKeyframe::new(0.58, -12.0, Curve::EASE_OUT),
            ScalarKeyframe::new(0.9, 28.0, Curve::Linear),
        ],
    );

    let rig = RigAsset {
        skeleton: skel,
        constraints,
        physics_chains,
        animations: vec![idle, run, slash, parry],
    };

    ShowcaseAsset {
        rig,
        atlas,
        layers,
        default_camera_center: Vec2::new(8.0, -6.0),
        default_zoom: 1.02,
        default_ground_shadow: Some(crate::renderer::GroundShadow {
            center: Vec2::new(4.0, -158.0),
            radius_x: 68.0,
            radius_y: 13.0,
            opacity: 0.55,
        }),
    }
}

/// Build a multi-track `AnimationState` demonstrating layered mixing:
/// Track 0 = `run` (legs/hips), Track 1 = `slash` (upper body masked), Track 2 = `idle` breathing (additive).
pub fn ronin_multitrack_run_slash(rig: &RigAsset) -> AnimationState {
    let mut st = AnimationState::default();
    st.set_track(TrackEntry::new(0, 1)); // run

    let mut upper_slash = TrackEntry::new(1, 2); // slash
    upper_slash.alpha = 0.92;
    let upper_bones: Vec<usize> = ["chest", "head", "arm_f_u", "arm_f_l", "hand_f", "hand_f_ik", "arm_b_u"]
        .iter()
        .filter_map(|n| rig.skeleton.find_bone(n))
        .collect();
    upper_slash.bone_mask = Some(upper_bones);
    st.set_track(upper_slash);

    let mut breathe = TrackEntry::new(2, 0); // idle additive
    breathe.mix_blend = MixBlend::Additive;
    breathe.alpha = 0.35;
    st.set_track(breathe);
    st
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::eval::evaluate_rig;
    use crate::spine_io::{export_spine_json_value, validate_spine_json};

    #[test]
    fn cyber_ronin_passes_eval_and_spine_4_2_schema() {
        let asset = build_cyber_ronin();
        let report = evaluate_rig(&asset.rig, &asset.atlas, 12);
        assert!(
            report.passed,
            "Cyber Ronin should pass eval cleanly: {report:?}"
        );
        let json = export_spine_json_value(&asset.rig).to_json_string(false);
        let val = validate_spine_json(&json).expect("valid Spine 4.2 JSON");
        assert!(val.bone_count >= 26);
        assert_eq!(val.mesh_count, 11);
        assert_eq!(val.animation_count, 4);
    }
}
