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
use crate::physics::{CollisionCapsule, PhysicsChainData, PhysicsSolver};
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

/// Build the 11-layer high-craft Bézier cyberpunk samurai artwork for Cyber Ronin in bind pose.
fn synthesize_ronin_layers() -> Vec<LayerImage> {
    let dark_ink = Stroke::new(1.85, Color::from_rgba8(18, 20, 38, 245));
    let thin_ink = Stroke::new(1.3, Color::from_rgba8(22, 24, 46, 235));
    let crimson_ink = Stroke::new(1.5, Color::from_rgba8(54, 14, 28, 240));
    let hair_ink = Stroke::new(1.5, Color::from_rgba8(20, 24, 52, 240));

    // ========================================================================
    // 1. Flowing Crimson & Gold Haori Battle Cape (Sculpted Bézier Cloth Folds!)
    // ========================================================================
    let mut cape_cv = VectorCanvas::new(CANVAS, CANVAS);
    let cape_sil = BezierPath::new()
        .move_to(w2c(-4.0, 63.0))
        .cubic_to(w2c(-28.0, 58.0), w2c(-56.0, 24.0), w2c(-76.0, -34.0), 14)
        .cubic_to(w2c(-92.0, -76.0), w2c(-102.0, -106.0), w2c(-108.0, -124.0), 12)
        // Dramatic windswept tattered samurai cape hem
        .cubic_to(w2c(-86.0, -112.0), w2c(-72.0, -106.0), w2c(-64.0, -112.0), 8)
        .cubic_to(w2c(-58.0, -126.0), w2c(-52.0, -134.0), w2c(-46.0, -136.0), 8)
        .cubic_to(w2c(-32.0, -122.0), w2c(-22.0, -112.0), w2c(-14.0, -114.0), 8)
        .cubic_to(w2c(-8.0, -72.0), w2c(4.0, -14.0), w2c(12.0, 56.0), 14)
        .close();
    let cape_grad = Brush::MultiLinear {
        a: w2c(-10.0, 64.0),
        b: w2c(-98.0, -132.0),
        stops: vec![
            (0.0, Color::from_rgba8(236, 46, 78, 255)),
            (0.45, Color::from_rgba8(184, 24, 56, 255)),
            (0.85, Color::from_rgba8(116, 14, 38, 255)),
            (1.0, Color::from_rgba8(78, 10, 30, 255)),
        ],
    };
    cape_cv.polygon(&cape_sil, 0.0, Some(&cape_grad), Some(crimson_ink), false);

    // Sculpted deep velvet cloth fold shadows (Multiply)
    let fold1 = BezierPath::new()
        .move_to(w2c(-16.0, 50.0))
        .cubic_to(w2c(-44.0, -8.0), w2c(-64.0, -68.0), w2c(-70.0, -116.0), 14)
        .line_to(w2c(-42.0, -132.0))
        .cubic_to(w2c(-34.0, -74.0), w2c(-18.0, -16.0), w2c(-2.0, 44.0), 14)
        .close();
    cape_cv.polygon_ex(
        &fold1,
        0.0,
        5.0,
        Some(&Brush::Solid(Color::from_rgba8(98, 18, 44, 155))),
        None,
        true,
        PaintBlend::Multiply,
    );
    // Double gilded cyber-samurai trim along hem
    for &dy in &[0.0f32, 7.0f32] {
        let trim = BezierPath::new()
            .move_to(w2c(-102.0, -118.0 + dy))
            .cubic_to(w2c(-78.0, -106.0 + dy), w2c(-64.0, -108.0 + dy), w2c(-48.0, -128.0 + dy), 14)
            .cubic_to(w2c(-34.0, -114.0 + dy), w2c(-24.0, -108.0 + dy), w2c(-14.0, -110.0 + dy), 10)
            .open();
        let gold = Brush::LinearGradient {
            a: w2c(-102.0, -118.0),
            b: w2c(-14.0, -110.0),
            c0: Color::from_rgba8(255, 224, 128, 240),
            c1: Color::from_rgba8(216, 158, 54, 240),
        };
        cape_cv.stroke_tapered(
            &trim,
            if dy < 1.0 { 2.4 } else { 1.1 },
            if dy < 1.0 { 2.6 } else { 1.2 },
            if dy < 1.0 { 2.0 } else { 0.9 },
            &gold,
            true,
            PaintBlend::Normal,
        );
    }
    // Cool cyan rim light catching top windswept edge of cape
    let rim = BezierPath::new()
        .move_to(w2c(-12.0, 60.0))
        .cubic_to(w2c(-36.0, 48.0), w2c(-62.0, 14.0), w2c(-82.0, -48.0), 14)
        .open();
    cape_cv.stroke_tapered(
        &rim,
        1.0,
        3.2,
        0.6,
        &Brush::Solid(Color::from_rgba8(135, 228, 255, 130)),
        true,
        PaintBlend::Screen,
    );

    // ========================================================================
    // 2. Razor-Sharp Silver-Indigo -> Ice-Cyan Layered Samurai Ponytail
    // ========================================================================
    let mut hair_cv = VectorCanvas::new(CANVAS, CANVAS);
    let hair_grad = Brush::MultiLinear {
        a: w2c(-16.0, 112.0),
        b: w2c(-116.0, 14.0),
        stops: vec![
            (0.0, Color::from_rgba8(54, 66, 118, 255)),
            (0.50, Color::from_rgba8(28, 34, 72, 255)),
            (0.84, Color::from_rgba8(44, 118, 178, 255)),
            (1.0, Color::from_rgba8(116, 232, 255, 255)),
        ],
    };
    let tail_main = BezierPath::new()
        .move_to(w2c(-14.0, 108.0))
        .cubic_to(w2c(-46.0, 112.0), w2c(-86.0, 88.0), w2c(-116.0, 22.0), 16)
        .cubic_to(w2c(-94.0, 42.0), w2c(-76.0, 56.0), w2c(-62.0, 62.0), 10)
        .cubic_to(w2c(-74.0, 50.0), w2c(-86.0, 34.0), w2c(-98.0, 16.0), 10)
        .cubic_to(w2c(-72.0, 42.0), w2c(-44.0, 74.0), w2c(-18.0, 96.0), 14)
        .close();
    hair_cv.polygon(&tail_main, 0.0, Some(&hair_grad), Some(hair_ink), false);

    let tail_upper = BezierPath::new()
        .move_to(w2c(-20.0, 107.0))
        .cubic_to(w2c(-56.0, 118.0), w2c(-92.0, 106.0), w2c(-118.0, 74.0), 14)
        .cubic_to(w2c(-88.0, 92.0), w2c(-56.0, 96.0), w2c(-22.0, 98.0), 14)
        .close();
    hair_cv.polygon(&tail_upper, 0.0, Some(&hair_grad), Some(thin_ink), false);

    // Crisp cyan specular strand highlight
    let h_shine = BezierPath::new()
        .move_to(w2c(-24.0, 108.0))
        .cubic_to(w2c(-52.0, 104.0), w2c(-74.0, 88.0), w2c(-92.0, 62.0), 12)
        .open();
    hair_cv.stroke_tapered(
        &h_shine,
        0.6,
        2.6,
        0.4,
        &Brush::Solid(Color::from_rgba8(135, 242, 255, 185)),
        true,
        PaintBlend::Screen,
    );
    // Crimson & gold samurai hair clasp
    hair_cv.rounded_box(
        w2c(-17.0, 106.0),
        Vec2::new(5.5, 9.5),
        2.5,
        0.28,
        Some(&Brush::LinearGradient {
            a: w2c(-22.0, 114.0),
            b: w2c(-12.0, 98.0),
            c0: Color::from_rgba8(245, 58, 92, 255),
            c1: Color::from_rgba8(146, 20, 46, 255),
        }),
        Some(thin_ink),
    );
    hair_cv.tapered_capsule(
        w2c(-19.0, 113.0),
        w2c(-15.0, 99.0),
        1.2,
        1.2,
        Some(&Brush::Solid(Color::from_rgba8(255, 214, 102, 245))),
        None,
    );

    // ========================================================================
    // 3 & 6. Sleek Armored Samurai Legs (Pleated Hakama Thigh + Faceted Cyber Greave!)
    // ========================================================================
    let build_leg = |hip: Vec2, knee: Vec2, ankle: Vec2, is_front: bool| -> VectorCanvas {
        let mut cv = VectorCanvas::new(CANVAS, CANVAS);
        let sh = if is_front { 1.0f32 } else { 0.76f32 };
        let col = |r: u8, g: u8, b: u8, a: u8| {
            Color::from_rgba8((r as f32 * sh) as u8, (g as f32 * sh) as u8, (b as f32 * sh) as u8, a)
        };

        // Pleated wide samurai hakama thigh silhouette (flared upper, crisp taper to knee!)
        let thigh_dir = (knee - hip).normalized();
        let thigh_n = Vec2::new(-thigh_dir.y, thigh_dir.x);
        let hakama = BezierPath::new()
            .move_to(w2c(hip.x + thigh_n.x * 18.0, hip.y + thigh_n.y * 18.0))
            .cubic_to(
                w2c(hip.x * 0.55 + knee.x * 0.45 + thigh_n.x * 22.0, hip.y * 0.55 + knee.y * 0.45 + thigh_n.y * 22.0),
                w2c(knee.x + thigh_n.x * 16.0, knee.y + thigh_n.y * 16.0),
                w2c(knee.x + thigh_n.x * 11.0, knee.y + thigh_n.y * 11.0),
                12,
            )
            .line_to(w2c(knee.x - thigh_n.x * 11.0, knee.y - thigh_n.y * 11.0))
            .cubic_to(
                w2c(knee.x - thigh_n.x * 17.0, knee.y - thigh_n.y * 17.0),
                w2c(hip.x * 0.55 + knee.x * 0.45 - thigh_n.x * 20.0, hip.y * 0.55 + knee.y * 0.45 - thigh_n.y * 20.0),
                w2c(hip.x - thigh_n.x * 16.0, hip.y - thigh_n.y * 16.0),
                12,
            )
            .close();
        cv.polygon(
            &hakama,
            0.0,
            Some(&Brush::MultiLinear {
                a: w2c(hip.x + 14.0, hip.y),
                b: w2c(knee.x - 14.0, knee.y),
                stops: vec![
                    (0.0, col(58, 66, 102, 255)),
                    (0.5, col(34, 40, 68, 255)),
                    (1.0, col(20, 24, 44, 255)),
                ],
            }),
            Some(dark_ink),
            false,
        );
        // Hakama vertical crease shadow
        let pleat = BezierPath::new()
            .move_to(w2c(hip.x + 2.0, hip.y - 4.0))
            .quad_to(w2c((hip.x + knee.x) * 0.5 + 3.0, (hip.y + knee.y) * 0.5), w2c(knee.x + 1.0, knee.y + 8.0), 10)
            .open();
        cv.stroke_tapered(&pleat, 0.7, 2.0, 0.5, &Brush::Solid(col(18, 22, 42, 175)), true, PaintBlend::Multiply);

        // Faceted metallic cyber shin greave
        let shin_sil = BezierPath::new()
            .move_to(w2c(knee.x - 11.0, knee.y + 4.0))
            .line_to(w2c(knee.x + 12.0, knee.y + 6.0))
            .cubic_to(w2c(knee.x + 14.0, (knee.y + ankle.y) * 0.5), w2c(ankle.x + 11.0, ankle.y + 12.0), w2c(ankle.x + 8.5, ankle.y - 2.0), 12)
            .line_to(w2c(ankle.x - 9.5, ankle.y - 2.0))
            .cubic_to(w2c(ankle.x - 12.0, (knee.y + ankle.y) * 0.5), w2c(knee.x - 13.0, knee.y - 8.0), w2c(knee.x - 11.0, knee.y + 4.0), 12)
            .close();
        cv.polygon(
            &shin_sil,
            0.0,
            Some(&Brush::MultiLinear {
                a: w2c(knee.x + 12.0, knee.y),
                b: w2c(ankle.x - 12.0, ankle.y),
                stops: vec![
                    (0.0, col(128, 146, 192, 255)),
                    (0.35, col(74, 88, 130, 255)),
                    (1.0, col(28, 34, 58, 255)),
                ],
            }),
            Some(dark_ink),
            false,
        );
        // Sharp angular hexagonal knee armor plate with gold rivet
        let kpad = [
            w2c(knee.x - 5.0, knee.y + 10.0),
            w2c(knee.x + 11.0, knee.y + 11.0),
            w2c(knee.x + 16.0, knee.y + 1.0),
            w2c(knee.x + 10.0, knee.y - 10.0),
            w2c(knee.x - 5.0, knee.y - 8.0),
        ];
        cv.polygon(
            &kpad,
            1.2,
            Some(&Brush::LinearGradient {
                a: w2c(knee.x + 12.0, knee.y + 10.0),
                b: w2c(knee.x - 6.0, knee.y - 10.0),
                c0: col(152, 172, 218, 255),
                c1: col(48, 58, 94, 255),
            }),
            Some(thin_ink),
            false,
        );
        // Sleek split-toe cyber tabi combat boot
        let boot = BezierPath::new()
            .move_to(w2c(ankle.x - 10.0, ankle.y + 5.0))
            .line_to(w2c(ankle.x + 9.0, ankle.y + 4.0))
            .cubic_to(w2c(ankle.x + 20.0, ankle.y - 2.0), w2c(ankle.x + 28.0, ankle.y - 8.0), w2c(ankle.x + 27.0, ankle.y - 14.0), 10)
            .line_to(w2c(ankle.x + 18.0, ankle.y - 16.5))
            .line_to(w2c(ankle.x - 11.0, ankle.y - 16.0))
            .close();
        cv.polygon(
            &boot,
            0.0,
            Some(&Brush::LinearGradient {
                a: w2c(ankle.x + 10.0, ankle.y + 4.0),
                b: w2c(ankle.x, ankle.y - 16.0),
                c0: col(58, 68, 102, 255),
                c1: col(20, 24, 42, 255),
            }),
            Some(dark_ink),
            false,
        );
        // Glowing neon cyan energy rail down shin + ankle highlight
        let rail = BezierPath::new()
            .move_to(w2c(knee.x + 7.0, knee.y - 12.0))
            .quad_to(w2c((knee.x + ankle.x) * 0.5 + 7.0, (knee.y + ankle.y) * 0.5), w2c(ankle.x + 6.0, ankle.y + 6.0), 8)
            .open();
        cv.stroke_tapered(&rail, 1.8, 2.0, 1.2, &Brush::Solid(col(80, 246, 255, 245)), false, PaintBlend::Normal);
        cv
    };

    let leg_back_cv = build_leg(Vec2::new(12.0, -24.0), Vec2::new(16.0, -84.0), Vec2::new(12.0, -142.0), false);
    let leg_front_cv = build_leg(Vec2::new(-12.0, -24.0), Vec2::new(-10.0, -84.0), Vec2::new(-16.0, -142.0), true);

    // ========================================================================
    // 4. Back Arm (Shaded Metallic Gauntlet)
    // ========================================================================
    let mut arm_back_cv = VectorCanvas::new(CANVAS, CANVAS);
    arm_back_cv.tapered_capsule(
        w2c(18.0, 52.0),
        w2c(32.0, 16.0),
        10.5,
        8.5,
        Some(&Brush::LinearGradient {
            a: w2c(26.0, 52.0),
            b: w2c(22.0, 16.0),
            c0: Color::from_rgba8(54, 64, 98, 255),
            c1: Color::from_rgba8(24, 28, 48, 255),
        }),
        Some(dark_ink),
    );
    arm_back_cv.tapered_capsule(
        w2c(32.0, 16.0),
        w2c(46.0, -16.0),
        9.0,
        7.0,
        Some(&Brush::LinearGradient {
            a: w2c(42.0, 16.0),
            b: w2c(38.0, -16.0),
            c0: Color::from_rgba8(72, 84, 124, 255),
            c1: Color::from_rgba8(30, 36, 58, 255),
        }),
        Some(dark_ink),
    );
    arm_back_cv.circle(w2c(48.0, -20.0), 7.2, Some(&Brush::Solid(Color::from_rgba8(36, 42, 64, 255))), Some(thin_ink));

    // ========================================================================
    // 5. Tapered V-Shape Cyber-Samurai Cuirass + Kusazuri Waist Tassets + Core!
    // ========================================================================
    let mut torso_cv = VectorCanvas::new(CANVAS, CANVAS);
    // Athletic V-taper armored torso silhouette
    let chest_sil = BezierPath::new()
        .move_to(w2c(-28.0, 62.0))
        .line_to(w2c(27.0, 62.0))
        .cubic_to(w2c(30.0, 34.0), w2c(26.0, 6.0), w2c(19.0, -16.0), 12)
        .line_to(w2c(24.0, -34.0))
        .line_to(w2c(-26.0, -34.0))
        .line_to(w2c(-21.0, -16.0))
        .cubic_to(w2c(-27.0, 6.0), w2c(-31.0, 34.0), w2c(-28.0, 62.0), 12)
        .close();
    torso_cv.polygon(
        &chest_sil,
        0.0,
        Some(&Brush::MultiLinear {
            a: w2c(24.0, 62.0),
            b: w2c(-26.0, -26.0),
            stops: vec![
                (0.0, Color::from_rgba8(108, 126, 174, 255)),
                (0.45, Color::from_rgba8(52, 62, 98, 255)),
                (1.0, Color::from_rgba8(20, 24, 44, 255)),
            ],
        }),
        Some(dark_ink),
        false,
    );
    // Sculpted layered titanium chest plates with razor metallic specular edge!
    let pec_plate = [
        w2c(-16.0, 56.0),
        w2c(24.0, 56.0),
        w2c(26.0, 26.0),
        w2c(10.0, 18.0),
        w2c(-18.0, 28.0),
    ];
    torso_cv.polygon(
        &pec_plate,
        1.8,
        Some(&Brush::MultiLinear {
            a: w2c(18.0, 56.0),
            b: w2c(-14.0, 20.0),
            stops: vec![
                (0.0, Color::from_rgba8(146, 168, 218, 255)),
                (0.45, Color::from_rgba8(78, 94, 140, 255)),
                (1.0, Color::from_rgba8(34, 42, 72, 255)),
            ],
        }),
        Some(thin_ink),
        false,
    );
    // Metallic rim highlight along chest bevel
    let chest_rim = BezierPath::new()
        .move_to(w2c(-14.0, 53.0))
        .line_to(w2c(22.0, 53.0))
        .line_to(w2c(24.0, 28.0))
        .open();
    torso_cv.stroke_tapered(
        &chest_rim,
        0.6,
        1.6,
        0.5,
        &Brush::Solid(Color::from_rgba8(206, 232, 255, 165)),
        true,
        PaintBlend::Screen,
    );
    // Glowing diamond arc reactor core + star sparkle
    torso_cv.paint_glow_bounded(
        |p| p.distance(w2c(9.0, 38.0)) - 4.5,
        Some((w2c(-12.0, 58.0), w2c(30.0, 18.0))),
        Color::from_rgba8(40, 240, 255, 200),
        12.0,
    );
    let core_dia = [
        w2c(9.0, 45.0),
        w2c(16.0, 38.0),
        w2c(9.0, 31.0),
        w2c(2.0, 38.0),
    ];
    torso_cv.polygon(
        &core_dia,
        0.5,
        Some(&Brush::RadialGradient {
            center: w2c(9.0, 38.0),
            radius: 7.5,
            inner: Color::from_rgba8(240, 255, 255, 255),
            outer: Color::from_rgba8(20, 215, 255, 255),
        }),
        Some(Stroke::new(1.1, Color::from_rgba8(14, 30, 58, 245))),
        false,
    );
    // Layered crimson & gold kusazuri waist armor skirt plates!
    for &(tx, ty, tw) in &[(-15.0f32, -24.0f32, 10.5f32), (1.0, -25.0, 11.5), (16.0, -23.0, 9.5)] {
        let tasset = [
            w2c(tx - tw, ty + 10.0),
            w2c(tx + tw, ty + 10.0),
            w2c(tx + tw + 2.0, ty - 12.0),
            w2c(tx - tw - 2.0, ty - 12.0),
        ];
        torso_cv.polygon(
            &tasset,
            1.4,
            Some(&Brush::LinearGradient {
                a: w2c(tx, ty + 10.0),
                b: w2c(tx, ty - 12.0),
                c0: Color::from_rgba8(198, 34, 62, 255),
                c1: Color::from_rgba8(98, 16, 36, 255),
            }),
            Some(crimson_ink),
            false,
        );
        torso_cv.tapered_capsule(
            w2c(tx - tw, ty - 9.0),
            w2c(tx + tw, ty - 9.0),
            1.2,
            1.2,
            Some(&Brush::Solid(Color::from_rgba8(248, 206, 98, 235))),
            None,
        );
    }
    // Tactical crimson waist obi + metallic gold clasp
    torso_cv.rounded_box(
        w2c(0.0, -9.0),
        Vec2::new(23.5, 8.5),
        3.5,
        0.0,
        Some(&Brush::MultiLinear {
            a: w2c(-22.0, -4.0),
            b: w2c(22.0, -16.0),
            stops: vec![
                (0.0, Color::from_rgba8(232, 46, 78, 255)),
                (0.5, Color::from_rgba8(168, 22, 48, 255)),
                (1.0, Color::from_rgba8(102, 14, 34, 255)),
            ],
        }),
        Some(crimson_ink),
    );
    torso_cv.rounded_box(
        w2c(6.0, -9.0),
        Vec2::new(7.5, 5.5),
        1.8,
        0.0,
        Some(&Brush::LinearGradient {
            a: w2c(0.0, -4.0),
            b: w2c(12.0, -14.0),
            c0: Color::from_rgba8(255, 236, 152, 255),
            c1: Color::from_rgba8(198, 146, 48, 255),
        }),
        Some(thin_ink),
    );
    // High wrapped crimson ronin neck scarf collar with folded pleats
    let scarf_collar = BezierPath::new()
        .move_to(w2c(-27.0, 68.0))
        .cubic_to(w2c(-8.0, 76.0), w2c(12.0, 74.0), w2c(26.0, 66.0), 12)
        .cubic_to(w2c(28.0, 56.0), w2c(16.0, 50.0), w2c(0.0, 52.0), 10)
        .cubic_to(w2c(-16.0, 52.0), w2c(-28.0, 56.0), w2c(-27.0, 68.0), 10)
        .close();
    torso_cv.polygon(
        &scarf_collar,
        0.0,
        Some(&Brush::MultiLinear {
            a: w2c(-18.0, 74.0),
            b: w2c(16.0, 52.0),
            stops: vec![
                (0.0, Color::from_rgba8(240, 52, 86, 255)),
                (0.55, Color::from_rgba8(178, 22, 54, 255)),
                (1.0, Color::from_rgba8(110, 14, 36, 255)),
            ],
        }),
        Some(crimson_ink),
        false,
    );

    // ========================================================================
    // 7. Sleek Cyber-Ronin Head: Angular Oni Half-Mask, Glowing Holographic Visor & Razor Hair!
    // ========================================================================
    let mut head_cv = VectorCanvas::new(CANVAS, CANVAS);
    head_cv.tapered_capsule(
        w2c(0.0, 64.0),
        w2c(2.0, 82.0),
        7.8,
        7.0,
        Some(&Brush::Solid(Color::from_rgba8(224, 182, 166, 255))),
        Some(thin_ink),
    );
    // Sharp sculpted anime samurai jawline
    let face_sil = BezierPath::new()
        .move_to(w2c(-18.0, 114.0))
        .line_to(w2c(19.0, 114.0))
        .cubic_to(w2c(24.0, 102.0), w2c(24.0, 86.0), w2c(17.0, 74.0), 10)
        .cubic_to(w2c(11.0, 66.0), w2c(4.0, 65.0), w2c(-12.0, 75.0), 10)
        .cubic_to(w2c(-22.0, 84.0), w2c(-22.0, 102.0), w2c(-18.0, 114.0), 10)
        .close();
    head_cv.polygon(
        &face_sil,
        0.0,
        Some(&Brush::LinearGradient {
            a: w2c(14.0, 112.0),
            b: w2c(-16.0, 68.0),
            c0: Color::from_rgba8(255, 232, 218, 255),
            c1: Color::from_rgba8(220, 174, 160, 255),
        }),
        Some(dark_ink),
        false,
    );
    // Angular cyber Oni half-mask with metallic bevel & glowing crimson-cyan respirator vents!
    let mask_poly = [
        w2c(-14.0, 86.0),
        w2c(23.0, 87.0),
        w2c(19.0, 73.0),
        w2c(7.0, 65.5),
        w2c(-14.0, 76.0),
    ];
    head_cv.polygon(
        &mask_poly,
        1.8,
        Some(&Brush::MultiLinear {
            a: w2c(18.0, 87.0),
            b: w2c(-12.0, 66.0),
            stops: vec![
                (0.0, Color::from_rgba8(96, 112, 156, 255)),
                (0.45, Color::from_rgba8(44, 52, 84, 255)),
                (1.0, Color::from_rgba8(18, 22, 42, 255)),
            ],
        }),
        Some(thin_ink),
        false,
    );
    // Crimson cyber cheek fang accent + dual cyan respirator vents
    head_cv.tapered_capsule(
        w2c(4.0, 82.0),
        w2c(16.0, 81.0),
        1.1,
        1.0,
        Some(&Brush::Solid(Color::from_rgba8(64, 246, 255, 240))),
        None,
    );
    head_cv.tapered_capsule(
        w2c(6.0, 76.5),
        w2c(14.0, 75.5),
        1.0,
        0.9,
        Some(&Brush::Solid(Color::from_rgba8(255, 62, 108, 235))),
        None,
    );
    // Razor-sharp aggressive holographic visor with luminous bloom
    head_cv.paint_glow_bounded(
        |p| {
            let q = p - w2c(10.0, 96.0);
            (q.x.abs() - 16.0).max(q.y.abs() - 4.5).max(0.0)
        },
        Some((w2c(-18.0, 114.0), w2c(38.0, 78.0))),
        Color::from_rgba8(28, 238, 255, 225),
        14.0,
    );
    let visor_poly = [
        w2c(-10.0, 103.5),
        w2c(26.5, 99.5),
        w2c(27.5, 92.0),
        w2c(5.0, 89.5),
        w2c(-10.0, 94.5),
    ];
    head_cv.polygon(
        &visor_poly,
        1.5,
        Some(&Brush::MultiLinear {
            a: w2c(-6.0, 103.0),
            b: w2c(26.0, 90.0),
            stops: vec![
                (0.0, Color::from_rgba8(230, 255, 255, 255)),
                (0.4, Color::from_rgba8(55, 235, 255, 255)),
                (1.0, Color::from_rgba8(0, 146, 228, 255)),
            ],
        }),
        Some(Stroke::new(1.5, Color::from_rgba8(14, 20, 42, 255))),
        false,
    );
    // Crisp gleaming white eye-glint flare on visor
    head_cv.star4(w2c(16.0, 96.5), 7.5, 3.2, 0.22, Color::from_rgba8(255, 255, 255, 250), 3.0);

    // Sculpted windswept cyber-samurai hair crown + razor bangs (Cubic Bézier!)
    let crown_grad = Brush::MultiLinear {
        a: w2c(8.0, 138.0),
        b: w2c(-24.0, 90.0),
        stops: vec![
            (0.0, Color::from_rgba8(82, 98, 158, 255)),
            (0.5, Color::from_rgba8(38, 46, 88, 255)),
            (1.0, Color::from_rgba8(18, 22, 48, 255)),
        ],
    };
    let hair_sil = BezierPath::new()
        .move_to(w2c(-28.0, 96.0))
        .cubic_to(w2c(-34.0, 120.0), w2c(-14.0, 140.0), w2c(8.0, 138.0), 14)
        .cubic_to(w2c(26.0, 134.0), w2c(34.0, 118.0), w2c(38.0, 96.0), 12)
        // Sharp layered bangs tips sweeping over visor
        .cubic_to(w2c(28.0, 108.0), w2c(20.0, 114.0), w2c(14.0, 112.0), 8)
        .cubic_to(w2c(16.0, 102.0), w2c(16.0, 94.0), w2c(12.0, 88.0), 8)
        .cubic_to(w2c(6.0, 100.0), w2c(0.0, 108.0), w2c(-6.0, 108.0), 8)
        .cubic_to(w2c(-12.0, 96.0), w2c(-14.0, 84.0), w2c(-16.0, 70.0), 10)
        .cubic_to(w2c(-24.0, 82.0), w2c(-26.0, 90.0), w2c(-28.0, 96.0), 8)
        .close();
    head_cv.polygon(&hair_sil, 0.0, Some(&crown_grad), Some(hair_ink), false);

    // Swept-back cyber hair crest spike + metallic forehead hachigane headband
    let crest = BezierPath::new()
        .move_to(w2c(-10.0, 130.0))
        .cubic_to(w2c(-24.0, 140.0), w2c(-36.0, 138.0), w2c(-44.0, 130.0), 10)
        .cubic_to(w2c(-30.0, 128.0), w2c(-20.0, 124.0), w2c(-12.0, 122.0), 10)
        .close();
    head_cv.polygon(&crest, 0.0, Some(&crown_grad), Some(thin_ink), false);

    // Sharp cyan-white hair specular streak
    let h_arc = BezierPath::new()
        .move_to(w2c(-16.0, 124.0))
        .quad_to(w2c(4.0, 130.0), w2c(22.0, 120.0), 12)
        .open();
    head_cv.stroke_tapered(
        &h_arc,
        0.6,
        2.8,
        0.5,
        &Brush::Solid(Color::from_rgba8(145, 240, 255, 190)),
        true,
        PaintBlend::Screen,
    );

    // ========================================================================
    // 8. High-Frequency Plasma Tachi Katana (Razor Hamon Edge + Star Flare Tip!)
    // ========================================================================
    let mut katana_cv = VectorCanvas::new(CANVAS, CANVAS);
    let hilt_end = Vec2::new(12.0, -14.0);
    let guard = Vec2::new(40.0, 7.0);
    let mid = Vec2::new(98.0, 48.0);
    let tip = Vec2::new(162.0, 102.0);
    let blade_spine = sample_smooth_ribbon(
        &[(w2c(guard.x, guard.y), 3.6), (w2c(mid.x, mid.y), 3.2), (w2c(tip.x, tip.y), 1.0)],
        8,
    );
    katana_cv.paint_glow_bounded(
        |p| {
            let mut d = f32::INFINITY;
            for w in blade_spine.windows(2) {
                d = d.min(crate::vector::sd_tapered_capsule(p, w[0].0, w[1].0, w[0].1, w[1].1));
            }
            d
        },
        Some((w2c(30.0, 114.0), w2c(176.0, -4.0))),
        Color::from_rgba8(32, 238, 255, 220),
        13.0,
    );
    let blade_sil = BezierPath::new()
        .move_to(w2c(guard.x - 1.5, guard.y + 4.4))
        .quad_to(w2c(mid.x - 3.0, mid.y + 4.8), w2c(tip.x - 8.0, tip.y + 2.8), 14)
        .line_to(w2c(tip.x + 3.0, tip.y + 2.0))
        .line_to(w2c(tip.x - 3.0, tip.y - 4.0))
        .quad_to(w2c(mid.x + 2.5, mid.y - 3.0), w2c(guard.x + 2.8, guard.y - 3.2), 14)
        .close();
    katana_cv.polygon(
        &blade_sil,
        0.0,
        Some(&Brush::MultiLinear {
            a: w2c(guard.x, guard.y + 6.0),
            b: w2c(tip.x, tip.y - 6.0),
            stops: vec![
                (0.0, Color::from_rgba8(244, 252, 255, 255)),
                (0.55, Color::from_rgba8(178, 212, 242, 255)),
                (1.0, Color::from_rgba8(116, 242, 255, 255)),
            ],
        }),
        Some(Stroke::new(1.2, Color::from_rgba8(18, 28, 52, 245))),
        false,
    );
    // Razor white-cyan incandescent plasma cutting edge
    let edge_curve = BezierPath::new()
        .move_to(w2c(guard.x + 2.0, guard.y - 2.0))
        .quad_to(w2c(mid.x + 1.8, mid.y - 1.8), w2c(tip.x, tip.y - 0.5), 14)
        .open();
    katana_cv.stroke_tapered(
        &edge_curve,
        1.5,
        2.0,
        0.9,
        &Brush::Solid(Color::from_rgba8(215, 255, 255, 255)),
        false,
        PaintBlend::Additive,
    );
    katana_cv.star4(w2c(tip.x + 1.0, tip.y + 1.0), 9.0, 9.0, 0.20, Color::from_rgba8(240, 255, 255, 250), 4.0);
    // Diamond-wrapped tsuka hilt + ornate golden tsuba guard
    katana_cv.tapered_capsule(
        w2c(hilt_end.x, hilt_end.y),
        w2c(guard.x, guard.y),
        4.2,
        4.6,
        Some(&Brush::LinearGradient {
            a: w2c(hilt_end.x, hilt_end.y),
            b: w2c(guard.x, guard.y),
            c0: Color::from_rgba8(26, 22, 42, 255),
            c1: Color::from_rgba8(54, 24, 46, 255),
        }),
        Some(thin_ink),
    );
    katana_cv.circle(w2c(hilt_end.x, hilt_end.y), 4.5, Some(&Brush::Solid(Color::from_rgba8(248, 204, 82, 255))), Some(thin_ink));
    katana_cv.rounded_box(
        w2c(guard.x, guard.y),
        Vec2::new(3.4, 12.5),
        1.5,
        -0.64,
        Some(&Brush::LinearGradient {
            a: w2c(guard.x - 6.0, guard.y + 12.0),
            b: w2c(guard.x + 6.0, guard.y - 12.0),
            c0: Color::from_rgba8(255, 234, 148, 255),
            c1: Color::from_rgba8(196, 140, 44, 255),
        }),
        Some(thin_ink),
    );

    // ========================================================================
    // 9. Front Sword Arm + Layered 3-Tier Samurai Crimson-Gold Sode Pauldron!
    // ========================================================================
    let mut arm_front_cv = VectorCanvas::new(CANVAS, CANVAS);
    arm_front_cv.tapered_capsule(
        w2c(-18.0, 52.0),
        w2c(-2.0, 14.0),
        11.8,
        9.8,
        Some(&Brush::MultiLinear {
            a: w2c(-24.0, 56.0),
            b: w2c(6.0, 12.0),
            stops: vec![
                (0.0, Color::from_rgba8(102, 118, 166, 255)),
                (0.55, Color::from_rgba8(52, 62, 98, 255)),
                (1.0, Color::from_rgba8(24, 30, 52, 255)),
            ],
        }),
        Some(dark_ink),
    );
    arm_front_cv.tapered_capsule(
        w2c(-2.0, 14.0),
        w2c(34.0, 4.0),
        10.2,
        8.2,
        Some(&Brush::MultiLinear {
            a: w2c(0.0, 22.0),
            b: w2c(34.0, -4.0),
            stops: vec![
                (0.0, Color::from_rgba8(126, 144, 194, 255)),
                (0.5, Color::from_rgba8(64, 76, 116, 255)),
                (1.0, Color::from_rgba8(28, 34, 58, 255)),
            ],
        }),
        Some(dark_ink),
    );
    // 3-Tier overlapping crimson-gold samurai sode shoulder pauldron!
    for &(dy, dx, half_w) in &[(-8.0f32, 2.0f32, 13.5f32), (0.0, 0.0, 15.0), (8.0, -2.0, 15.5)] {
        arm_front_cv.rounded_box(
            w2c(-20.0 + dx, 54.0 + dy),
            Vec2::new(half_w, 5.2),
            2.4,
            0.24,
            Some(&Brush::LinearGradient {
                a: w2c(-30.0, 62.0 + dy),
                b: w2c(-10.0, 46.0 + dy),
                c0: Color::from_rgba8(228, 48, 78, 255),
                c1: Color::from_rgba8(116, 18, 40, 255),
            }),
            Some(crimson_ink),
        );
    }
    // Gold filigree stripe on top pauldron
    arm_front_cv.tapered_capsule(
        w2c(-33.0, 59.5),
        w2c(-10.0, 64.5),
        1.3,
        1.3,
        Some(&Brush::Solid(Color::from_rgba8(255, 224, 122, 240))),
        None,
    );
    // Glowing gauntlet trim & armored grip hand
    arm_front_cv.tapered_capsule(
        w2c(4.0, 14.0),
        w2c(26.0, 7.5),
        1.9,
        1.6,
        Some(&Brush::Solid(Color::from_rgba8(80, 248, 255, 245))),
        None,
    );
    arm_front_cv.circle(w2c(35.0, 4.0), 8.0, Some(&Brush::Solid(Color::from_rgba8(34, 40, 62, 255))), Some(thin_ink));

    // ========================================================================
    // 10. Multi-Layer High-Impact Plasma Slash Arc (Incandescent Core + Speed Streaks + Sparks!)
    // ========================================================================
    let mut slash_cv = VectorCanvas::new(CANVAS, CANVAS);
    let outer_crescent = BezierPath::new()
        .move_to(w2c(26.0, 142.0))
        .cubic_to(w2c(114.0, 132.0), w2c(166.0, 66.0), w2c(156.0, -18.0), 18)
        .cubic_to(w2c(150.0, -56.0), w2c(126.0, -82.0), w2c(92.0, -90.0), 12)
        .cubic_to(w2c(116.0, -68.0), w2c(130.0, -34.0), w2c(130.0, 8.0), 14)
        .cubic_to(w2c(130.0, 68.0), w2c(94.0, 118.0), w2c(26.0, 142.0), 18)
        .close();
    slash_cv.paint_glow_bounded(
        |p| crate::vector::sd_polygon(p, &outer_crescent),
        Some((w2c(16.0, 152.0), w2c(176.0, -100.0))),
        Color::from_rgba8(245, 52, 178, 175),
        20.0,
    );
    slash_cv.polygon_ex(
        &outer_crescent,
        0.0,
        2.5,
        Some(&Brush::MultiLinear {
            a: w2c(36.0, 138.0),
            b: w2c(142.0, -84.0),
            stops: vec![
                (0.0, Color::from_rgba8(85, 248, 255, 195)),
                (0.45, Color::from_rgba8(148, 182, 255, 225)),
                (1.0, Color::from_rgba8(255, 74, 198, 230)),
            ],
        }),
        None,
        false,
        PaintBlend::Additive,
    );
    // Razor-sharp pure incandescent white-cyan blade core arc
    let inner_core = BezierPath::new()
        .move_to(w2c(46.0, 132.0))
        .cubic_to(w2c(118.0, 118.0), w2c(156.0, 56.0), w2c(146.0, -18.0), 16)
        .cubic_to(w2c(140.0, -48.0), w2c(122.0, -70.0), w2c(100.0, -78.0), 10)
        .cubic_to(w2c(122.0, -56.0), w2c(136.0, -24.0), w2c(138.0, 16.0), 12)
        .cubic_to(w2c(140.0, 68.0), w2c(106.0, 110.0), w2c(46.0, 132.0), 16)
        .close();
    slash_cv.polygon_ex(
        &inner_core,
        0.0,
        1.2,
        Some(&Brush::Solid(Color::from_rgba8(245, 255, 255, 250))),
        None,
        false,
        PaintBlend::Additive,
    );
    // Speed wind-shear streaks + sparkling impact star motes!
    let streak = BezierPath::new()
        .move_to(w2c(66.0, 112.0))
        .cubic_to(w2c(114.0, 92.0), w2c(126.0, 42.0), w2c(118.0, -16.0), 14)
        .open();
    slash_cv.stroke_tapered(
        &streak,
        0.4,
        2.2,
        0.4,
        &Brush::Solid(Color::from_rgba8(140, 252, 255, 210)),
        false,
        PaintBlend::Additive,
    );
    for &(sx, sy, sr) in &[(156.0f32, 34.0f32, 8.5f32), (144.0, -26.0, 7.0), (118.0, 96.0, 6.5)] {
        slash_cv.star4(w2c(sx, sy), sr, sr, 0.22, Color::from_rgba8(255, 255, 255, 245), 4.0);
    }

    // ========================================================================
    // 11. Flowing Dual-Tone Crimson & Gold Neck Scarf Tail (3-Bone Spring Physics!)
    // ========================================================================
    let mut scarf_cv = VectorCanvas::new(CANVAS, CANVAS);
    let scarf_sil = BezierPath::new()
        .move_to(w2c(-12.0, 67.0))
        .cubic_to(w2c(-48.0, 66.0), w2c(-86.0, 52.0), w2c(-134.0, 22.0), 16)
        .line_to(w2c(-122.0, 17.0))
        .line_to(w2c(-130.0, 10.0))
        .cubic_to(w2c(-84.0, 34.0), w2c(-48.0, 48.0), w2c(-14.0, 55.0), 16)
        .close();
    scarf_cv.polygon(
        &scarf_sil,
        0.0,
        Some(&Brush::MultiLinear {
            a: w2c(-12.0, 66.0),
            b: w2c(-134.0, 14.0),
            stops: vec![
                (0.0, Color::from_rgba8(245, 56, 92, 255)),
                (0.6, Color::from_rgba8(186, 26, 58, 255)),
                (1.0, Color::from_rgba8(126, 16, 42, 255)),
            ],
        }),
        Some(crimson_ink),
        false,
    );
    // Gold sash trim stripes near scarf tip
    scarf_cv.tapered_capsule(
        w2c(-104.0, 32.0),
        w2c(-122.0, 22.0),
        3.2,
        2.0,
        Some(&Brush::Solid(Color::from_rgba8(255, 218, 104, 240))),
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
    let slash_slot = skel.find_slot("sword_slash").unwrap_or(0);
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
    // Torso body-capsule collider keeps cape smoothly draped outside chest & hips!
    cape_phys.colliders.push(CollisionCapsule::new(
        hips,
        Vec2::new(6.0, -8.0),
        Vec2::new(72.0, -8.0),
        20.0,
    ));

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
    scarf_phys.inertia = 0.86;
    scarf_phys.stiffness = 16.0;
    scarf_phys.damping = 0.21;
    scarf_phys.gravity = 95.0;
    scarf_phys.wind_x = -290.0;
    scarf_phys.wind_gust = 155.0;
    scarf_phys.wind_freq = 2.4;
    scarf_phys.max_angle_deg = 28.0;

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
