//! Showcase 3: **Lumina Portrait** — Live2D-class anime bust portrait featuring:
//! - 12 high-craft anime layers (flowing back hair, cyber-sailor collar + ribbon, sculpted face
//!   with soft cheek blush, detailed dual-catchlight anime eyes, brows, mouth, framing cheek locks,
//!   translucent bangs with hairpins & halo shine, and bouncy top ahoge)
//! - Genuine vertex-level **FFD / Blendshapes** on CDT eye & mouth meshes (`blink`, `happy_squint`,
//!   `mouth_a`, `mouth_o`, `mouth_smile`) exported natively to Spine 4.2 `deform` timelines
//! - 2.5D head-turn parallax + Spring/Verlet secondary physics on cheek locks, back hair & ahoge

use crate::animation::{AnimationClip, Curve, RigAsset, ScalarKeyframe, Vec2Keyframe};
use crate::constraints::ConstraintRig;
use crate::image::LayerImage;
use crate::math::{Color, Vec2};
use crate::physics::{PhysicsChainData, PhysicsSolver};
use crate::showcase::{ShowcaseAsset, attach_cdt_layer, pack_showcase_atlas};
use crate::skeleton::{
    Attachment, BlendMode, BlendShape, BoneData, SkeletonData, SkinningMode,
};
use crate::vector::{Brush, Stroke, VectorCanvas, sample_smooth_ribbon};

const CANVAS: u32 = 440;
const HALF: f32 = 220.0;

#[inline]
fn w2c(wx: f32, wy: f32) -> Vec2 {
    Vec2::new(HALF + wx, HALF - wy)
}

fn anime_ink() -> Color {
    Color::from_rgba8(44, 30, 56, 255)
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

/// Draw one detailed anime eye (sclera, multi-stop sapphire-cyan iris, pupil, dual catchlights,
/// curved upper eyelash, crease fold, and subtle lower lash) centered at `center`.
fn build_eye_canvas(center: Vec2, is_left: bool) -> VectorCanvas {
    let mut cv = VectorCanvas::new(CANVAS, CANVAS);
    let sign = if is_left { -1.0 } else { 1.0 }; // -1 = viewer-left eye, +1 = viewer-right eye
    let cx = center.x;
    let cy = center.y;

    // 1. Soft white sclera almond
    let sclera = vec![
        w2c(cx - 21.0, cy - 2.0),
        w2c(cx - 12.0, cy + 13.0),
        w2c(cx + 12.0, cy + 13.0),
        w2c(cx + 21.0, cy - 2.0),
        w2c(cx + 13.0, cy - 12.0),
        w2c(cx - 13.0, cy - 12.0),
    ];
    cv.polygon(
        &sclera,
        4.0,
        Some(&Brush::LinearGradient {
            a: w2c(cx, cy + 14.0),
            b: w2c(cx, cy - 12.0),
            c0: Color::from_rgba8(224, 222, 240, 255),
            c1: Color::from_rgba8(255, 253, 255, 255),
        }),
        None,
        false,
    );

    // 2. Large expressive sapphire -> cyan -> warm glow anime iris clipped inside sclera!
    cv.ellipse_clipped(
        w2c(cx + sign * 1.0, cy - 0.5),
        13.5,
        14.2,
        0.0,
        &Brush::LinearGradient {
            a: w2c(cx, cy + 14.0),
            b: w2c(cx, cy - 14.0),
            c0: Color::from_rgba8(32, 38, 128, 255),
            c1: Color::from_rgba8(55, 215, 252, 255),
        },
        false,
    );
    // Lower luminous aquamarine crescent inside iris
    cv.ellipse_clipped(
        w2c(cx + sign * 1.0, cy - 6.5),
        9.5,
        6.0,
        0.0,
        &Brush::RadialGradient {
            center: w2c(cx + sign * 1.0, cy - 7.0),
            radius: 10.0,
            inner: Color::from_rgba8(185, 255, 252, 235),
            outer: Color::from_rgba8(60, 200, 250, 0),
        },
        true,
    );
    // Deep indigo upper iris shadow + pupil
    cv.ellipse_clipped(
        w2c(cx + sign * 1.0, cy + 6.0),
        13.5,
        7.5,
        0.0,
        &Brush::Solid(Color::from_rgba8(24, 24, 78, 175)),
        false,
    );
    cv.ellipse_clipped(
        w2c(cx + sign * 1.0, cy + 0.5),
        5.5,
        6.8,
        0.0,
        &Brush::Solid(Color::from_rgba8(22, 18, 58, 245)),
        false,
    );
    // Dual anime catchlights (large upper-left sparkle + tiny lower-right rim dot)
    cv.circle(
        w2c(cx - 5.2, cy + 6.0),
        4.4,
        Some(&Brush::Solid(Color::from_rgba8(255, 255, 255, 252))),
        None,
    );
    cv.circle(
        w2c(cx + 5.8, cy - 4.5),
        2.1,
        Some(&Brush::Solid(Color::from_rgba8(245, 252, 255, 240))),
        None,
    );

    // 3. Thick sweeping anime upper eyelash arch with winged outer corner!
    let lash_knots = if is_left {
        vec![
            (w2c(cx - 26.0, cy + 1.0), 2.0),
            (w2c(cx - 16.0, cy + 12.5), 4.2),
            (w2c(cx, cy + 15.8), 4.6),
            (w2c(cx + 15.0, cy + 12.0), 3.6),
            (w2c(cx + 22.0, cy + 3.0), 1.4),
        ]
    } else {
        vec![
            (w2c(cx - 22.0, cy + 3.0), 1.4),
            (w2c(cx - 15.0, cy + 12.0), 3.6),
            (w2c(cx, cy + 15.8), 4.6),
            (w2c(cx + 16.0, cy + 12.5), 4.2),
            (w2c(cx + 26.0, cy + 1.0), 2.0),
        ]
    };
    let upper_lash = sample_smooth_ribbon(&lash_knots, 6);
    cv.tapered_ribbon(
        &upper_lash,
        Some(&Brush::Solid(Color::from_rgba8(32, 22, 48, 255))),
        None,
        false,
        false,
    );
    // Delicate lower lash accent
    let lower_lash = sample_smooth_ribbon(
        &[
            (w2c(cx - 14.0, cy - 11.5), 1.0),
            (w2c(cx, cy - 13.2), 1.4),
            (w2c(cx + 14.0, cy - 11.5), 1.0),
        ],
        5,
    );
    cv.tapered_ribbon(
        &lower_lash,
        Some(&Brush::Solid(Color::from_rgba8(68, 46, 78, 200))),
        None,
        false,
        false,
    );
    // Subtle double-eyelid crease line above eye
    let crease = sample_smooth_ribbon(
        &[
            (w2c(cx - 14.0, cy + 20.0), 0.9),
            (w2c(cx, cy + 23.0), 1.1),
            (w2c(cx + 14.0, cy + 20.0), 0.9),
        ],
        4,
    );
    cv.tapered_ribbon(
        &crease,
        Some(&Brush::Solid(Color::from_rgba8(145, 98, 102, 165))),
        None,
        false,
        false,
    );
    cv
}

fn synthesize_lumina_layers() -> Vec<LayerImage> {
    let ink = Stroke::new(2.2, anime_ink());
    let soft_ink = Stroke::new(1.6, Color::from_rgba8(58, 38, 72, 235));

    let hair_grad_v = Brush::LinearGradient {
        a: w2c(0.0, 155.0),
        b: w2c(0.0, -165.0),
        c0: Color::from_rgba8(98, 78, 168, 255),
        c1: Color::from_rgba8(54, 42, 108, 255),
    };
    let hair_tip_grad = Brush::LinearGradient {
        a: w2c(0.0, 100.0),
        b: w2c(0.0, -155.0),
        c0: Color::from_rgba8(108, 86, 182, 255),
        c1: Color::from_rgba8(178, 112, 212, 255),
    };

    // 1. Lush curved cascading anime back hair (smooth curved dome + flowing wavy tips)
    let mut hair_back_cv = VectorCanvas::new(CANVAS, CANVAS);
    let back_mass = vec![
        w2c(-76.0, 122.0),
        w2c(-46.0, 152.0),
        w2c(0.0, 162.0),
        w2c(46.0, 152.0),
        w2c(76.0, 122.0),
        w2c(104.0, 62.0),
        w2c(118.0, -32.0),
        w2c(122.0, -124.0),
        w2c(86.0, -162.0),
        w2c(52.0, -142.0),
        w2c(26.0, -168.0),
        w2c(0.0, -148.0),
        w2c(-26.0, -168.0),
        w2c(-52.0, -142.0),
        w2c(-86.0, -162.0),
        w2c(-122.0, -124.0),
        w2c(-118.0, -32.0),
        w2c(-104.0, 62.0),
    ];
    hair_back_cv.polygon(&back_mass, 14.0, Some(&hair_grad_v), Some(ink), false);
    // Clipped sakura-violet ombré glow on lower hair tips
    hair_back_cv.ellipse_clipped(
        w2c(0.0, -135.0),
        132.0,
        74.0,
        0.0,
        &Brush::RadialGradient {
            center: w2c(0.0, -150.0),
            radius: 138.0,
            inner: Color::from_rgba8(230, 138, 248, 175),
            outer: Color::from_rgba8(90, 60, 160, 0),
        },
        false,
    );
    // Soft ambient shadow behind neck & shoulders
    hair_back_cv.ellipse_clipped(
        w2c(0.0, -68.0),
        74.0,
        58.0,
        0.0,
        &Brush::Solid(Color::from_rgba8(28, 20, 62, 165)),
        false,
    );

    // 2. Neck, clavicles & cyber-sailor jacket shoulders + glowing cyan ribbon bow
    let mut shoulders_cv = VectorCanvas::new(CANVAS, CANVAS);
    // Neck
    shoulders_cv.tapered_capsule(
        w2c(0.0, -24.0),
        w2c(0.0, -76.0),
        18.0,
        20.0,
        Some(&Brush::LinearGradient {
            a: w2c(0.0, -24.0),
            b: w2c(0.0, -78.0),
            c0: Color::from_rgba8(228, 178, 164, 255),
            c1: Color::from_rgba8(255, 226, 212, 255),
        }),
        Some(soft_ink),
    );
    // Shoulders & blazer silhouette
    let torso_poly = vec![
        w2c(-24.0, -70.0),
        w2c(24.0, -70.0),
        w2c(88.0, -96.0),
        w2c(112.0, -182.0),
        w2c(-112.0, -182.0),
        w2c(-88.0, -96.0),
    ];
    shoulders_cv.polygon(
        &torso_poly,
        10.0,
        Some(&Brush::LinearGradient {
            a: w2c(0.0, -70.0),
            b: w2c(0.0, -182.0),
            c0: Color::from_rgba8(248, 250, 255, 255),
            c1: Color::from_rgba8(205, 214, 236, 255),
        }),
        Some(ink),
        false,
    );
    // Navy sailor collar lapel V-shape
    let collar_poly = vec![
        w2c(-56.0, -82.0),
        w2c(-20.0, -70.0),
        w2c(0.0, -124.0),
        w2c(20.0, -70.0),
        w2c(56.0, -82.0),
        w2c(68.0, -136.0),
        w2c(0.0, -158.0),
        w2c(-68.0, -136.0),
    ];
    shoulders_cv.polygon(
        &collar_poly,
        4.0,
        Some(&Brush::LinearGradient {
            a: w2c(0.0, -74.0),
            b: w2c(0.0, -156.0),
            c0: Color::from_rgba8(44, 52, 98, 255),
            c1: Color::from_rgba8(24, 28, 62, 255),
        }),
        Some(soft_ink),
        false,
    );
    // Cyan collar trim stripes
    shoulders_cv.tapered_capsule(
        w2c(-58.0, -130.0),
        w2c(0.0, -148.0),
        2.0,
        2.0,
        Some(&Brush::Solid(Color::from_rgba8(75, 235, 255, 230))),
        None,
    );
    shoulders_cv.tapered_capsule(
        w2c(58.0, -130.0),
        w2c(0.0, -148.0),
        2.0,
        2.0,
        Some(&Brush::Solid(Color::from_rgba8(75, 235, 255, 230))),
        None,
    );
    // Vibrant rose-magenta chest ribbon bow + gold emblem
    let bow_l = vec![w2c(0.0, -116.0), w2c(-34.0, -102.0), w2c(-36.0, -130.0)];
    let bow_r = vec![w2c(0.0, -116.0), w2c(34.0, -102.0), w2c(36.0, -130.0)];
    let bow_grad = Brush::Solid(Color::from_rgba8(238, 62, 128, 255));
    shoulders_cv.polygon(&bow_l, 4.0, Some(&bow_grad), Some(soft_ink), false);
    shoulders_cv.polygon(&bow_r, 4.0, Some(&bow_grad), Some(soft_ink), false);
    shoulders_cv.tapered_capsule(
        w2c(-4.0, -118.0),
        w2c(-18.0, -162.0),
        5.5,
        4.0,
        Some(&bow_grad),
        Some(soft_ink),
    );
    shoulders_cv.tapered_capsule(
        w2c(4.0, -118.0),
        w2c(18.0, -162.0),
        5.5,
        4.0,
        Some(&bow_grad),
        Some(soft_ink),
    );
    shoulders_cv.circle(
        w2c(0.0, -116.0),
        7.5,
        Some(&Brush::Solid(Color::from_rgba8(255, 212, 92, 255))),
        Some(soft_ink),
    );

    // 3. Sculpted Anime Face + Ears + Airbrushed Blush + Delicate Nose
    let mut face_cv = VectorCanvas::new(CANVAS, CANVAS);
    // Cute side ears
    face_cv.ellipse(
        w2c(-72.0, 20.0),
        11.0,
        17.0,
        0.15,
        Some(&Brush::Solid(Color::from_rgba8(250, 215, 200, 255))),
        Some(soft_ink),
    );
    face_cv.ellipse(
        w2c(72.0, 20.0),
        11.0,
        17.0,
        -0.15,
        Some(&Brush::Solid(Color::from_rgba8(250, 215, 200, 255))),
        Some(soft_ink),
    );
    // Classic anime face heart/V-jaw shape
    let face_poly = vec![
        w2c(-68.0, 88.0),
        w2c(0.0, 114.0),
        w2c(68.0, 88.0),
        w2c(72.0, 22.0),
        w2c(56.0, -18.0),
        w2c(16.0, -44.0),
        w2c(0.0, -48.0),
        w2c(-16.0, -44.0),
        w2c(-56.0, -18.0),
        w2c(-72.0, 22.0),
    ];
    face_cv.polygon(
        &face_poly,
        10.0,
        Some(&Brush::RadialGradient {
            center: w2c(0.0, 28.0),
            radius: 105.0,
            inner: Color::from_rgba8(255, 236, 226, 255),
            outer: Color::from_rgba8(245, 206, 192, 255),
        }),
        Some(soft_ink),
        false,
    );
    // Soft airbrushed rose cheek blush (clipped inside face!)
    for &bx in &[-40.0f32, 40.0f32] {
        face_cv.ellipse_clipped(
            w2c(bx, 1.0),
            18.0,
            10.5,
            0.0,
            &Brush::RadialGradient {
                center: w2c(bx, 1.0),
                radius: 18.0,
                inner: Color::from_rgba8(255, 130, 158, 135),
                outer: Color::from_rgba8(255, 145, 165, 0),
            },
            false,
        );
    }
    // Delicate anime nose highlight & tiny shadow
    face_cv.tapered_capsule(
        w2c(-1.0, 6.0),
        w2c(-2.0, 2.0),
        1.2,
        0.9,
        Some(&Brush::Solid(Color::from_rgba8(185, 128, 118, 175))),
        None,
    );

    // 4 & 5. Left and Right Anime Eyes (for FFD Blink & Happy Squint!)
    let eye_left_cv = build_eye_canvas(Vec2::new(-32.0, 24.0), true);
    let eye_right_cv = build_eye_canvas(Vec2::new(32.0, 24.0), false);

    // 6 & 7. Left and Right Tapered Eyebrows
    let build_brow = |is_left: bool| -> VectorCanvas {
        let mut cv = VectorCanvas::new(CANVAS, CANVAS);
        let s = if is_left { -1.0 } else { 1.0 };
        let knots = sample_smooth_ribbon(
            &[
                (w2c(s * 14.0, 52.0), 2.5),
                (w2c(s * 32.0, 56.5), 2.8),
                (w2c(s * 50.0, 51.0), 1.3),
            ],
            5,
        );
        cv.tapered_ribbon(
            &knots,
            Some(&Brush::Solid(Color::from_rgba8(68, 48, 108, 245))),
            None,
            false,
            false,
        );
        cv
    };
    let brow_left_cv = build_brow(true);
    let brow_right_cv = build_brow(false);

    // 8. Anime Mouth (soft coral lips + inner rose cavity for FFD phoneme morphing!)
    let mut mouth_cv = VectorCanvas::new(CANVAS, CANVAS);
    // Warm inner mouth oval (compact at rest, expands naturally on `mouth_a` / `mouth_o` FFD!)
    mouth_cv.ellipse(
        w2c(0.0, -21.0),
        12.5,
        6.2,
        0.0,
        Some(&Brush::LinearGradient {
            a: w2c(0.0, -15.0),
            b: w2c(0.0, -28.0),
            c0: Color::from_rgba8(168, 52, 82, 255),
            c1: Color::from_rgba8(245, 125, 148, 255),
        }),
        Some(Stroke::new(1.6, Color::from_rgba8(118, 46, 68, 245))),
    );
    // Cute glossy upper lip highlight & lower tongue tint
    mouth_cv.ellipse_clipped(
        w2c(0.0, -24.5),
        8.5,
        3.5,
        0.0,
        &Brush::Solid(Color::from_rgba8(255, 155, 175, 210)),
        false,
    );
    mouth_cv.tapered_capsule(
        w2c(-12.5, -18.5),
        w2c(12.5, -18.5),
        1.2,
        1.2,
        Some(&Brush::Solid(Color::from_rgba8(110, 42, 65, 220))),
        None,
    );

    // 9 & 10. Face-framing Left & Right Cheek Hair Locks (Verlet physics chains, hand-painted sheen!)
    let build_side_lock = |side: f32| -> VectorCanvas {
        let mut cv = VectorCanvas::new(CANVAS, CANVAS);
        let lock = sample_smooth_ribbon(
            &[
                (w2c(side * 66.0, 102.0), 15.0),
                (w2c(side * 82.0, 36.0), 16.5),
                (w2c(side * 84.0, -38.0), 13.0),
                (w2c(side * 72.0, -104.0), 7.2),
                (w2c(side * 60.0, -144.0), 1.6),
            ],
            8,
        );
        cv.tapered_ribbon(&lock, Some(&hair_tip_grad), Some(ink), false, false);
        // Subtle translucent specular sheen (refined width & alpha)
        let shine = sample_smooth_ribbon(
            &[
                (w2c(side * 76.0, 54.0), 1.8),
                (w2c(side * 84.0, 12.0), 2.4),
                (w2c(side * 80.0, -38.0), 1.4),
            ],
            6,
        );
        cv.tapered_ribbon(
            &shine,
            Some(&Brush::Solid(Color::from_rgba8(230, 205, 255, 85))),
            None,
            true,
            true,
        );
        cv
    };
    let side_hair_l = build_side_lock(-1.0);
    let side_hair_r = build_side_lock(1.0);

    // 11. Unified Seamless Forehead Anime Bangs + Segmented Angel-Ring Highlight + Cyber Hairpin!
    let mut bangs_cv = VectorCanvas::new(CANVAS, CANVAS);
    // Unified crown + parted fringe silhouette as ONE seamless SDF polygon (zero sausage top seams!)
    let bangs_unified = vec![
        w2c(-82.0, 66.0),
        w2c(-76.0, 114.0),
        w2c(-46.0, 146.0),
        w2c(0.0, 158.0),
        w2c(46.0, 146.0),
        w2c(76.0, 114.0),
        w2c(82.0, 66.0),
        w2c(66.0, 38.0),
        w2c(52.0, 74.0),
        w2c(34.0, 40.0),
        w2c(16.0, 76.0),
        w2c(-2.0, 44.0),
        w2c(-18.0, 78.0),
        w2c(-38.0, 40.0),
        w2c(-54.0, 74.0),
        w2c(-68.0, 42.0),
    ];
    bangs_cv.polygon(&bangs_unified, 3.0, Some(&hair_grad_v), Some(ink), false);
    // Clipped subtle lower fringe ombré & inner strand depth shadows (no hard top loops!)
    bangs_cv.ellipse_clipped(
        w2c(0.0, 46.0),
        88.0,
        36.0,
        0.0,
        &Brush::RadialGradient {
            center: w2c(0.0, 38.0),
            radius: 90.0,
            inner: Color::from_rgba8(195, 132, 235, 95),
            outer: Color::from_rgba8(85, 65, 150, 0),
        },
        false,
    );
    // Delicate inner hair parting lines (tapered softly from mid-fringe upward)
    for &(x0, y0, x1, y1) in &[
        (-52.0, 74.0, -44.0, 114.0),
        (-18.0, 78.0, -14.0, 118.0),
        (16.0, 76.0, 14.0, 118.0),
        (52.0, 74.0, 44.0, 114.0),
    ] {
        bangs_cv.tapered_capsule(
            w2c(x0, y0),
            w2c(x1, y1),
            1.3,
            0.5,
            Some(&Brush::Solid(Color::from_rgba8(52, 34, 86, 175))),
            None,
        );
    }
    // Segmented anime angel-ring hair highlights (delicate broken arcs, not one solid bar!)
    let halo_segs: &[&[(f32, f32, f32)]] = &[
        &[(-52.0, 94.0, 1.8), (-36.0, 102.0, 3.8), (-22.0, 104.0, 2.2)],
        &[(-12.0, 106.0, 2.4), (0.0, 108.0, 4.4), (12.0, 106.0, 2.4)],
        &[(22.0, 104.0, 2.2), (36.0, 102.0, 3.8), (52.0, 94.0, 1.8)],
    ];
    for seg in halo_segs {
        let pts: Vec<(Vec2, f32)> = seg.iter().map(|&(x, y, r)| (w2c(x, y), r)).collect();
        let rib = sample_smooth_ribbon(&pts, 5);
        bangs_cv.tapered_ribbon(
            &rib,
            Some(&Brush::Solid(Color::from_rgba8(236, 222, 255, 160))),
            None,
            true,
            true,
        );
    }
    // Cute glowing cyan & sakura cyber-X hairpin on right temple!
    bangs_cv.rounded_box(
        w2c(48.0, 82.0),
        Vec2::new(11.0, 3.0),
        1.5,
        0.42,
        Some(&Brush::Solid(Color::from_rgba8(85, 248, 255, 255))),
        Some(Stroke::new(1.2, anime_ink())),
    );
    bangs_cv.rounded_box(
        w2c(48.0, 82.0),
        Vec2::new(11.0, 3.0),
        1.5,
        -0.42,
        Some(&Brush::Solid(Color::from_rgba8(255, 120, 210, 255))),
        Some(Stroke::new(1.2, anime_ink())),
    );

    // 12. Playful top cowlick Ahoge (driven by Spring physics!)
    let mut ahoge_cv = VectorCanvas::new(CANVAS, CANVAS);
    let ahoge_rib = sample_smooth_ribbon(
        &[
            (w2c(0.0, 148.0), 6.2),
            (w2c(16.0, 174.0), 5.6),
            (w2c(42.0, 184.0), 3.8),
            (w2c(58.0, 174.0), 1.3),
        ],
        7,
    );
    ahoge_cv.tapered_ribbon(&ahoge_rib, Some(&hair_grad_v), Some(soft_ink), false, false);

    vec![
        make_layer("hair_back", hair_back_cv),
        make_layer("shoulders", shoulders_cv),
        make_layer("face", face_cv),
        make_layer("eye_left", eye_left_cv),
        make_layer("eye_right", eye_right_cv),
        make_layer("brow_left", brow_left_cv),
        make_layer("brow_right", brow_right_cv),
        make_layer("mouth", mouth_cv),
        make_layer("side_hair_l", side_hair_l),
        make_layer("side_hair_r", side_hair_r),
        make_layer("bangs", bangs_cv),
        make_layer("ahoge", ahoge_cv),
    ]
}

/// Add Live2D-grade eye FFD BlendShapes (`blink`, `happy_squint`, `look_x`, `look_y`)
/// directly onto an eye CDT mesh. `look_x`/`look_y` shift interior iris vertices while keeping
/// the outer almond sclera/lash hull fixed — zero iris spillover!
fn attach_eye_blendshapes(skel: &mut SkeletonData, slot_name: &str, eye_center: Vec2) {
    let Some(Attachment::Mesh(mesh)) = skel.default_skin.get_mut(slot_name, slot_name) else {
        return;
    };
    let n = mesh.vertices.len();
    let mut blink_deltas = Vec::with_capacity(n);
    let mut happy_deltas = Vec::with_capacity(n);
    let mut look_x_deltas = Vec::with_capacity(n);
    let mut look_y_deltas = Vec::with_capacity(n);

    let closed_y = eye_center.y - 4.5;
    for (vi, &v) in mesh.vertices.iter().enumerate() {
        let dx = (v.x - eye_center.x) / 24.0;
        let dy = v.y - eye_center.y;
        let arch = (1.0 - dx * dx).max(0.0) * 2.2;
        let target_y = closed_y + arch + dy * 0.12;
        blink_deltas.push(Vec2::new(0.0, target_y - v.y));

        let happy_dy = if dy < 0.0 { -dy * 0.48 } else { -dy * 0.10 };
        happy_deltas.push(Vec2::new(0.0, happy_dy));

        // Smooth Gaussian interior falloff for iris gaze tracking (outer hull locked = 0.0)
        let is_hull = vi < mesh.hull_len;
        let r = v.distance(eye_center);
        let gaze_w = if is_hull {
            0.0
        } else {
            (1.0 - (r / 17.0).powi(2)).clamp(0.0, 1.0)
        };
        look_x_deltas.push(Vec2::new(4.2 * gaze_w, 0.0));
        look_y_deltas.push(Vec2::new(0.0, 2.8 * gaze_w));
    }

    mesh.blendshapes.push(BlendShape {
        name: "blink".into(),
        deltas: blink_deltas,
    });
    mesh.blendshapes.push(BlendShape {
        name: "happy_squint".into(),
        deltas: happy_deltas,
    });
    mesh.blendshapes.push(BlendShape {
        name: "look_x".into(),
        deltas: look_x_deltas,
    });
    mesh.blendshapes.push(BlendShape {
        name: "look_y".into(),
        deltas: look_y_deltas,
    });
}

/// Add complete 5-vowel anime lip-sync (`mouth_a`, `mouth_i`, `mouth_u`, `mouth_e`, `mouth_o`)
/// plus `mouth_smile` FFD BlendShapes directly onto the mouth CDT mesh.
fn attach_mouth_blendshapes(skel: &mut SkeletonData, mouth_center: Vec2) {
    let Some(Attachment::Mesh(mesh)) = skel.default_skin.get_mut("mouth", "mouth") else {
        return;
    };
    let n = mesh.vertices.len();
    let mut deltas_a = Vec::with_capacity(n);
    let mut deltas_i = Vec::with_capacity(n);
    let mut deltas_u = Vec::with_capacity(n);
    let mut deltas_e = Vec::with_capacity(n);
    let mut deltas_o = Vec::with_capacity(n);
    let mut deltas_smile = Vec::with_capacity(n);

    for &v in &mesh.vertices {
        let dx = v.x - mouth_center.x;
        let dy = v.y - mouth_center.y;

        // "A" (Ah): wide vertical open
        let a_dy = if dy < 0.0 { dy * 1.15 - 3.5 } else { dy * 0.35 + 1.0 };
        deltas_a.push(Vec2::new(dx * 0.12, a_dy));

        // "I" (Ee): wide stretched horizontal vowel
        deltas_i.push(Vec2::new(dx * 0.42, -dy * 0.32));

        // "U" (Oo): compact pursed center vowel
        deltas_u.push(Vec2::new(-dx * 0.48, dy * 0.15 - 0.8));

        // "E" (Eh): moderately wide & half-open
        let e_dy = if dy < 0.0 { dy * 0.65 - 1.8 } else { dy * 0.25 + 0.6 };
        deltas_e.push(Vec2::new(dx * 0.30, e_dy));

        // "O" (Oh): narrow horizontal, tall round vertical
        let o_dy = if dy < 0.0 { dy * 0.85 - 2.0 } else { dy * 0.55 + 1.2 };
        deltas_o.push(Vec2::new(-dx * 0.38, o_dy));

        // Joyful smile: wide upturned corners
        let corner_lift = (dx.abs() / 13.0).powi(2) * 5.2;
        deltas_smile.push(Vec2::new(dx * 0.32, corner_lift - dy * 0.18));
    }

    for (name, deltas) in [
        ("mouth_a", deltas_a),
        ("mouth_i", deltas_i),
        ("mouth_u", deltas_u),
        ("mouth_e", deltas_e),
        ("mouth_o", deltas_o),
        ("mouth_smile", deltas_smile),
    ] {
        mesh.blendshapes.push(BlendShape {
            name: name.into(),
            deltas,
        });
    }
}

/// Build Showcase 3: Lumina Portrait (Live2D-class anime portrait with FFD blink/lip-sync + physics hair).
pub fn build_lumina_portrait() -> ShowcaseAsset {
    let layers = synthesize_lumina_layers();
    let atlas = pack_showcase_atlas("lumina_portrait", &layers);

    let mut skel = SkeletonData::new("lumina_portrait");
    skel.width = CANVAS as f32;
    skel.height = CANVAS as f32;
    skel.fps = 60.0;

    let root = skel.add_bone(BoneData::new("root", None).with_pos(0.0, -160.0));
    let body = skel.add_bone(
        BoneData::new("body", Some(root))
            .with_pos(0.0, 60.0) // world (0, -100)
            .with_length(55.0)
            .with_rotation(90.0),
    );
    let head = skel.add_bone(
        BoneData::new("head", Some(body))
            .with_pos(55.0, 0.0) // world (0, -45) neck pivot
            .with_length(120.0)
            .with_rotation(0.0),
    );
    // 2.5D parallax face-features & bangs rig children (translate slightly with head yaw!)
    let features = skel.add_bone(BoneData::new("features", Some(head)).with_pos(60.0, 0.0));
    let bangs_b = skel.add_bone(BoneData::new("bangs_rig", Some(head)).with_pos(125.0, 0.0));
    let brow_l_b = skel.add_bone(BoneData::new("brow_l", Some(features)).with_pos(38.0, 32.0));
    let brow_r_b = skel.add_bone(BoneData::new("brow_r", Some(features)).with_pos(38.0, -32.0));

    // Back hair physics bones (left & right lower curtain sway)
    let bh_l0 = skel.add_bone(
        BoneData::new("bh_l0", Some(head))
            .with_pos(85.0, 68.0) // world (-68, 40)
            .with_length(92.0)
            .with_rotation(182.0), // straight down
    );
    let bh_l1 = skel.add_bone(
        BoneData::new("bh_l1", Some(bh_l0))
            .with_pos(92.0, 0.0)
            .with_length(95.0),
    );
    let bh_r0 = skel.add_bone(
        BoneData::new("bh_r0", Some(head))
            .with_pos(85.0, -68.0) // world (68, 40)
            .with_length(92.0)
            .with_rotation(178.0),
    );
    let bh_r1 = skel.add_bone(
        BoneData::new("bh_r1", Some(bh_r0))
            .with_pos(92.0, 0.0)
            .with_length(95.0),
    );

    // Cheek framing side-hair chains (3 bones each, Verlet physics!)
    let sh_l0 = skel.add_bone(
        BoneData::new("sh_l0", Some(head))
            .with_pos(138.0, 66.0) // world (-66, 93)
            .with_length(74.0)
            .with_rotation(170.0),
    );
    let sh_l1 = skel.add_bone(
        BoneData::new("sh_l1", Some(sh_l0))
            .with_pos(74.0, 0.0)
            .with_length(78.0)
            .with_rotation(14.0),
    );
    let sh_l2 = skel.add_bone(
        BoneData::new("sh_l2", Some(sh_l1))
            .with_pos(78.0, 0.0)
            .with_length(76.0)
            .with_rotation(8.0),
    );

    let sh_r0 = skel.add_bone(
        BoneData::new("sh_r0", Some(head))
            .with_pos(138.0, -66.0) // world (66, 93)
            .with_length(74.0)
            .with_rotation(-170.0),
    );
    let sh_r1 = skel.add_bone(
        BoneData::new("sh_r1", Some(sh_r0))
            .with_pos(74.0, 0.0)
            .with_length(78.0)
            .with_rotation(-14.0),
    );
    let sh_r2 = skel.add_bone(
        BoneData::new("sh_r2", Some(sh_r1))
            .with_pos(78.0, 0.0)
            .with_length(76.0)
            .with_rotation(-8.0),
    );

    // Springy bouncy cowlick ahoge on crown!
    let ahoge0 = skel.add_bone(
        BoneData::new("ahoge0", Some(head))
            .with_pos(193.0, 0.0) // world (0, 148)
            .with_length(34.0)
            .with_rotation(-42.0), // world +48° up-right
    );
    let ahoge1 = skel.add_bone(
        BoneData::new("ahoge1", Some(ahoge0))
            .with_pos(34.0, 0.0)
            .with_length(32.0)
            .with_rotation(-36.0),
    );

    skel.compute_bind_poses();

    let cw = CANVAS as f32;
    let ch = CANVAS as f32;
    let layer_by = |n: &str| layers.iter().find(|l| l.name == n).unwrap();

    attach_cdt_layer(&mut skel, &atlas, layer_by("hair_back"), cw, ch, "hair_back", head, &[head, bh_l0, bh_l1, bh_r0, bh_r1], SkinningMode::Dqs, BlendMode::Normal, 18.0);
    attach_cdt_layer(&mut skel, &atlas, layer_by("shoulders"), cw, ch, "shoulders", body, &[body], SkinningMode::Dqs, BlendMode::Normal, 18.0);
    attach_cdt_layer(&mut skel, &atlas, layer_by("face"), cw, ch, "face", head, &[head], SkinningMode::Dqs, BlendMode::Normal, 16.0);
    attach_cdt_layer(&mut skel, &atlas, layer_by("eye_left"), cw, ch, "eye_left", features, &[features], SkinningMode::Dqs, BlendMode::Normal, 9.0);
    attach_cdt_layer(&mut skel, &atlas, layer_by("eye_right"), cw, ch, "eye_right", features, &[features], SkinningMode::Dqs, BlendMode::Normal, 9.0);
    attach_cdt_layer(&mut skel, &atlas, layer_by("brow_left"), cw, ch, "brow_left", brow_l_b, &[brow_l_b], SkinningMode::Dqs, BlendMode::Normal, 10.0);
    attach_cdt_layer(&mut skel, &atlas, layer_by("brow_right"), cw, ch, "brow_right", brow_r_b, &[brow_r_b], SkinningMode::Dqs, BlendMode::Normal, 10.0);
    attach_cdt_layer(&mut skel, &atlas, layer_by("mouth"), cw, ch, "mouth", features, &[features], SkinningMode::Dqs, BlendMode::Normal, 6.0);
    attach_cdt_layer(&mut skel, &atlas, layer_by("side_hair_l"), cw, ch, "side_hair_l", sh_l0, &[sh_l0, sh_l1, sh_l2], SkinningMode::Dqs, BlendMode::Normal, 13.0);
    attach_cdt_layer(&mut skel, &atlas, layer_by("side_hair_r"), cw, ch, "side_hair_r", sh_r0, &[sh_r0, sh_r1, sh_r2], SkinningMode::Dqs, BlendMode::Normal, 13.0);
    attach_cdt_layer(&mut skel, &atlas, layer_by("bangs"), cw, ch, "bangs", bangs_b, &[bangs_b], SkinningMode::Dqs, BlendMode::Normal, 14.0);
    attach_cdt_layer(&mut skel, &atlas, layer_by("ahoge"), cw, ch, "ahoge", ahoge0, &[ahoge0, ahoge1], SkinningMode::Dqs, BlendMode::Normal, 10.0);

    // Attach vertex-level FFD BlendShapes for eyes & mouth!
    attach_eye_blendshapes(&mut skel, "eye_left", Vec2::new(-32.0, 24.0));
    attach_eye_blendshapes(&mut skel, "eye_right", Vec2::new(32.0, 24.0));
    attach_mouth_blendshapes(&mut skel, Vec2::new(0.0, -21.0));

    // Secondary Physics: gentle silky hair sway (Verlet) + springy bouncing ahoge (Spring)!
    let make_hair_chain = |name: &str, bones: Vec<usize>, stiff: f32, gust: f32| -> PhysicsChainData {
        let mut p = PhysicsChainData::new(name, bones);
        p.solver = PhysicsSolver::Verlet;
        p.inertia = 0.85;
        p.stiffness = stiff;
        p.damping = 0.20;
        p.gravity = 260.0;
        p.wind_x = 0.0;
        p.wind_gust = gust;
        p.wind_freq = 0.8;
        p.max_angle_deg = 22.0;
        p
    };
    let mut ahoge_phys = PhysicsChainData::new("ahoge_spring", vec![ahoge0, ahoge1]);
    ahoge_phys.solver = PhysicsSolver::Spring;
    ahoge_phys.inertia = 0.90;
    ahoge_phys.stiffness = 28.0;
    ahoge_phys.damping = 0.16;
    ahoge_phys.gravity = 40.0;
    ahoge_phys.wind_gust = 45.0;
    ahoge_phys.wind_freq = 1.2;
    ahoge_phys.max_angle_deg = 32.0;

    let physics_chains = vec![
        make_hair_chain("side_hair_l_flow", vec![sh_l0, sh_l1, sh_l2], 14.0, 55.0),
        make_hair_chain("side_hair_r_flow", vec![sh_r0, sh_r1, sh_r2], 14.0, 55.0),
        make_hair_chain("back_hair_l_flow", vec![bh_l0, bh_l1], 22.0, 35.0),
        make_hair_chain("back_hair_r_flow", vec![bh_r0, bh_r1], 22.0, 35.0),
        ahoge_phys,
    ];

    // ========================================================================
    // Animation: `express` (2.0s seamless showcase: blink -> talk A/O -> happy smile -> tilt)
    // ========================================================================
    let mut express = AnimationClip::new("express", 2.0, true);

    // Subtle chest breathing
    express.add_translate(
        body,
        vec![
            Vec2Keyframe::new(0.0, 0.0, 0.0, Curve::EASE_IN_OUT),
            Vec2Keyframe::new(1.0, 0.0, 4.5, Curve::EASE_IN_OUT),
            Vec2Keyframe::new(2.0, 0.0, 0.0, Curve::Linear),
        ],
    );

    // Graceful Live2D head tilt right -> center -> tilt left -> center
    express.add_rotate(
        head,
        vec![
            ScalarKeyframe::new(0.0, 0.0, Curve::EASE_IN_OUT),
            ScalarKeyframe::new(0.5, -8.5, Curve::EASE_IN_OUT),
            ScalarKeyframe::new(1.1, 2.5, Curve::EASE_IN_OUT),
            ScalarKeyframe::new(1.55, 9.0, Curve::EASE_IN_OUT),
            ScalarKeyframe::new(2.0, 0.0, Curve::Linear),
        ],
    );

    // 2.5D head-turn parallax on face features & forehead bangs!
    // Remember head points +Y (rotation=90), so local +Y is world -X (left), local -Y is world +X (right)
    express.add_translate(
        features,
        vec![
            Vec2Keyframe::new(0.0, 0.0, 0.0, Curve::EASE_IN_OUT),
            Vec2Keyframe::new(0.5, -2.0, -5.5, Curve::EASE_IN_OUT),
            Vec2Keyframe::new(1.1, 2.5, 2.0, Curve::EASE_IN_OUT),
            Vec2Keyframe::new(1.55, 1.5, 6.0, Curve::EASE_IN_OUT),
            Vec2Keyframe::new(2.0, 0.0, 0.0, Curve::Linear),
        ],
    );
    express.add_translate(
        bangs_b,
        vec![
            Vec2Keyframe::new(0.0, 0.0, 0.0, Curve::EASE_IN_OUT),
            Vec2Keyframe::new(0.5, -2.5, -7.5, Curve::EASE_IN_OUT),
            Vec2Keyframe::new(1.1, 3.0, 2.5, Curve::EASE_IN_OUT),
            Vec2Keyframe::new(1.55, 2.0, 8.0, Curve::EASE_IN_OUT),
            Vec2Keyframe::new(2.0, 0.0, 0.0, Curve::Linear),
        ],
    );

    // Expressive eyebrows: dip on blink, lift on speaking surprise, soften on smile!
    for &(brow, sign) in &[(brow_l_b, 1.0f32), (brow_r_b, -1.0f32)] {
        express.add_translate(
            brow,
            vec![
                Vec2Keyframe::new(0.0, 0.0, 0.0, Curve::EASE_IN_OUT),
                Vec2Keyframe::new(0.45, -4.5, 0.0, Curve::EASE_IN_OUT),
                Vec2Keyframe::new(0.95, 5.5, 0.0, Curve::EASE_IN_OUT),
                Vec2Keyframe::new(1.50, 3.5, 0.0, Curve::EASE_IN_OUT),
                Vec2Keyframe::new(2.0, 0.0, 0.0, Curve::Linear),
            ],
        );
        express.add_rotate(
            brow,
            vec![
                ScalarKeyframe::new(0.0, 0.0, Curve::EASE_IN_OUT),
                ScalarKeyframe::new(0.95, sign * -7.0, Curve::EASE_IN_OUT),
                ScalarKeyframe::new(1.50, sign * 6.0, Curve::EASE_IN_OUT),
                ScalarKeyframe::new(2.0, 0.0, Curve::Linear),
            ],
        );
    }

    // FFD Eye Blink, Happy Squint & Live2D Iris Gaze Sweep!
    for eye in &["eye_left", "eye_right"] {
        express.add_blendshape(
            *eye,
            *eye,
            "blink",
            vec![
                ScalarKeyframe::new(0.0, 0.0, Curve::Linear),
                ScalarKeyframe::new(0.28, 0.0, Curve::EASE_IN),
                ScalarKeyframe::new(0.46, 0.96, Curve::EASE_OUT),
                ScalarKeyframe::new(0.66, 0.0, Curve::Linear),
                ScalarKeyframe::new(2.0, 0.0, Curve::Linear),
            ],
        );
        express.add_blendshape(
            *eye,
            *eye,
            "happy_squint",
            vec![
                ScalarKeyframe::new(0.0, 0.0, Curve::Linear),
                ScalarKeyframe::new(1.22, 0.0, Curve::EASE_IN_OUT),
                ScalarKeyframe::new(1.52, 0.85, Curve::EASE_IN_OUT),
                ScalarKeyframe::new(1.86, 0.0, Curve::Linear),
                ScalarKeyframe::new(2.0, 0.0, Curve::Linear),
            ],
        );
        express.add_blendshape(
            *eye,
            *eye,
            "look_x",
            vec![
                ScalarKeyframe::new(0.0, 0.0, Curve::EASE_IN_OUT),
                ScalarKeyframe::new(0.25, 0.9, Curve::EASE_IN_OUT),
                ScalarKeyframe::new(0.85, -0.85, Curve::EASE_IN_OUT),
                ScalarKeyframe::new(1.45, 0.35, Curve::EASE_IN_OUT),
                ScalarKeyframe::new(2.0, 0.0, Curve::Linear),
            ],
        );
        express.add_blendshape(
            *eye,
            *eye,
            "look_y",
            vec![
                ScalarKeyframe::new(0.0, 0.0, Curve::EASE_IN_OUT),
                ScalarKeyframe::new(0.85, 0.65, Curve::EASE_IN_OUT),
                ScalarKeyframe::new(1.50, -0.35, Curve::EASE_IN_OUT),
                ScalarKeyframe::new(2.0, 0.0, Curve::Linear),
            ],
        );
    }

    // FFD Mouth Lip-Sync & Micro-Expressions: "Ah" (t=0.83s) -> "Oh" (t=1.12s) -> Joyful Smile (t=1.52s)
    express.add_blendshape(
        "mouth",
        "mouth",
        "mouth_a",
        vec![
            ScalarKeyframe::new(0.0, 0.0, Curve::Linear),
            ScalarKeyframe::new(0.66, 0.0, Curve::EASE_IN_OUT),
            ScalarKeyframe::new(0.84, 1.0, Curve::EASE_IN_OUT),
            ScalarKeyframe::new(1.02, 0.1, Curve::EASE_IN_OUT),
            ScalarKeyframe::new(1.26, 0.0, Curve::Linear),
            ScalarKeyframe::new(2.0, 0.0, Curve::Linear),
        ],
    );
    express.add_blendshape(
        "mouth",
        "mouth",
        "mouth_o",
        vec![
            ScalarKeyframe::new(0.0, 0.0, Curve::Linear),
            ScalarKeyframe::new(0.95, 0.0, Curve::EASE_IN_OUT),
            ScalarKeyframe::new(1.14, 0.95, Curve::EASE_IN_OUT),
            ScalarKeyframe::new(1.34, 0.0, Curve::Linear),
            ScalarKeyframe::new(2.0, 0.0, Curve::Linear),
        ],
    );
    express.add_blendshape(
        "mouth",
        "mouth",
        "mouth_smile",
        vec![
            ScalarKeyframe::new(0.0, 0.2, Curve::Linear),
            ScalarKeyframe::new(1.25, 0.1, Curve::EASE_IN_OUT),
            ScalarKeyframe::new(1.52, 1.0, Curve::EASE_IN_OUT),
            ScalarKeyframe::new(1.85, 0.2, Curve::Linear),
            ScalarKeyframe::new(2.0, 0.2, Curve::Linear),
        ],
    );

    // ========================================================================
    // Animation 2: `lipsync_aiueo` (2.0s full 5-vowel anime dialogue cycle: A -> I -> U -> E -> O)
    // ========================================================================
    let mut aiueo = AnimationClip::new("lipsync_aiueo", 2.0, true);
    aiueo.add_rotate(
        head,
        vec![
            ScalarKeyframe::new(0.0, -3.0, Curve::EASE_IN_OUT),
            ScalarKeyframe::new(0.65, 4.5, Curve::EASE_IN_OUT),
            ScalarKeyframe::new(1.35, -4.0, Curve::EASE_IN_OUT),
            ScalarKeyframe::new(2.0, -3.0, Curve::Linear),
        ],
    );
    let vowel_peaks: [(&str, f32); 5] = [
        ("mouth_a", 0.25),
        ("mouth_i", 0.62),
        ("mouth_u", 1.00),
        ("mouth_e", 1.38),
        ("mouth_o", 1.72),
    ];
    for (vname, peak) in vowel_peaks {
        let t_start = (peak - 0.22).max(0.0);
        let t_end = (peak + 0.22).min(2.0);
        aiueo.add_blendshape(
            "mouth",
            "mouth",
            vname,
            vec![
                ScalarKeyframe::new(0.0, 0.0, Curve::Linear),
                ScalarKeyframe::new(t_start, 0.0, Curve::EASE_IN_OUT),
                ScalarKeyframe::new(peak, 0.95, Curve::EASE_IN_OUT),
                ScalarKeyframe::new(t_end, 0.0, Curve::Linear),
                ScalarKeyframe::new(2.0, 0.0, Curve::Linear),
            ],
        );
    }
    for eye in &["eye_left", "eye_right"] {
        aiueo.add_blendshape(
            *eye,
            *eye,
            "look_x",
            vec![
                ScalarKeyframe::new(0.0, -0.7, Curve::EASE_IN_OUT),
                ScalarKeyframe::new(1.0, 0.85, Curve::EASE_IN_OUT),
                ScalarKeyframe::new(2.0, -0.7, Curve::Linear),
            ],
        );
        aiueo.add_blendshape(
            *eye,
            *eye,
            "blink",
            vec![
                ScalarKeyframe::new(0.0, 0.0, Curve::Linear),
                ScalarKeyframe::new(0.95, 0.0, Curve::EASE_IN),
                ScalarKeyframe::new(1.08, 0.92, Curve::EASE_OUT),
                ScalarKeyframe::new(1.22, 0.0, Curve::Linear),
                ScalarKeyframe::new(2.0, 0.0, Curve::Linear),
            ],
        );
    }

    let rig = RigAsset {
        skeleton: skel,
        constraints: ConstraintRig::default(),
        physics_chains,
        animations: vec![express, aiueo],
    };

    ShowcaseAsset {
        rig,
        atlas,
        layers,
        default_camera_center: Vec2::new(0.0, 8.0),
        default_zoom: 1.05,
        default_ground_shadow: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::eval::evaluate_rig;
    use crate::spine_io::{export_spine_json_value, validate_spine_json};

    #[test]
    fn lumina_portrait_passes_eval_and_exports_deform_timelines_to_spine() {
        let asset = build_lumina_portrait();
        let report = evaluate_rig(&asset.rig, &asset.atlas, 16);
        assert!(
            report.passed,
            "Lumina Portrait should pass eval cleanly: {report:?}"
        );
        let json = export_spine_json_value(&asset.rig).to_json_string(false);
        let val = validate_spine_json(&json).expect("valid Spine 4.2 JSON");
        assert_eq!(val.mesh_count, 12);
        // Verify BlendShapes were baked cleanly into Spine 4.2 deform timelines!
        assert!(json.contains("\"deform\""), "Spine JSON must contain baked deform timelines");
    }
}
