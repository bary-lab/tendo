//! Showcase 3: **Lumina Portrait** — Commercial Live2D-class anime bust portrait (`640×640` HD):
//! - 16 hand-crafted Cubic Bézier & multi-stop shaded anime layers (voluminous wavy starlit back
//!   hair, Starlight Academy navy/gold collar + silk ribbon bow + sapphire star brooch, sculpted
//!   anime face with subsurface cheek blush, ears & star earrings, soft bangs forehead cast shadow,
//!   SEPARATE sclera + true Spine 4.2 `Attachment::Clipping` eye masks + independent floating
//!   gemstone `iris_l`/`iris_r` bones + sweeping multi-lash upper eyelids, delicate brows, glossy
//!   lips/mouth, S-curved cheek-framing hair locks, translucent subsurface-lit wispy bangs with
//!   broken angel-ring halo & golden star hairpin, and springy twin ahoge)
//! - Genuine Live2D eye rigging: animated `ClippingAttachment` sclera masks (`blink`, `happy_squint`)
//!   clipping independent translating `iris_l`/`iris_r` bones for distortion-free 360° gaze tracking
//! - Full 5-vowel anime lip-sync (`A/I/U/E/O`) + `mouth_smile` FFD BlendShapes baked to Spine 4.2
//! - 2.5D head-turn parallax + 4 Verlet hair chains + 1 Spring ahoge chain

use crate::animation::{AnimationClip, Curve, RigAsset, ScalarKeyframe, Vec2Keyframe};
use crate::constraints::ConstraintRig;
use crate::image::LayerImage;
use crate::math::{Color, Vec2};
use crate::physics::{CollisionCapsule, PhysicsChainData, PhysicsSolver};
use crate::showcase::{ShowcaseAsset, attach_cdt_layer, pack_showcase_atlas};
use crate::skeleton::{
    Attachment, BlendMode, BlendShape, BoneData, ClippingAttachment, SkeletonData, SkinningMode,
    SlotData,
};
use crate::skinning::bind_clipping_to_bone;
use crate::vector::{BezierPath, Brush, PaintBlend, Stroke, VectorCanvas, sample_smooth_ribbon};

const CANVAS: u32 = 640;
const HALF: f32 = 320.0;

#[inline]
fn w2c(wx: f32, wy: f32) -> Vec2 {
    Vec2::new(HALF + wx, HALF - wy)
}

// ============================================================================
// Refined Starlight Silver-Violet Anime Palette (Colored Lineart, Zero Harsh Black)
// ============================================================================

fn skin_ink() -> Color {
    Color::from_rgba8(152, 92, 88, 225)
}

fn hair_ink() -> Color {
    Color::from_rgba8(62, 48, 104, 232)
}

fn cloth_ink() -> Color {
    Color::from_rgba8(44, 46, 86, 235)
}

fn lash_ink() -> Color {
    Color::from_rgba8(34, 24, 62, 255)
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

/// Shared anime almond eye contour in world coordinates (used identically for sclera & Clipping mask!).
fn eye_almond_world(center: Vec2, is_left: bool) -> Vec<Vec2> {
    let s = if is_left { -1.0 } else { 1.0 }; // -1 = viewer-left (outer is -X), +1 = viewer-right (outer is +X)
    let cx = center.x;
    let cy = center.y;
    // Outer corner slightly higher & sharper, inner corner gently tapered, full luminous lower arc
    BezierPath::new()
        .move_to(Vec2::new(cx + s * 25.0, cy + 4.5))
        .cubic_to(
            Vec2::new(cx + s * 17.0, cy + 20.5),
            Vec2::new(cx - s * 10.0, cy + 21.5),
            Vec2::new(cx - s * 23.0, cy + 1.5),
            12,
        )
        .cubic_to(
            Vec2::new(cx - s * 14.0, cy - 16.5),
            Vec2::new(cx + s * 14.0, cy - 17.5),
            Vec2::new(cx + s * 25.0, cy + 4.5),
            12,
        )
        .close()
}

/// Draw luminous anime eye sclera (soft shaded white + upper lid shadow + warm inner tear duct + lower lid arc).
fn build_sclera_canvas(center: Vec2, is_left: bool) -> VectorCanvas {
    let mut cv = VectorCanvas::new(CANVAS, CANVAS);
    let s = if is_left { -1.0 } else { 1.0 };
    let cx = center.x;
    let cy = center.y;

    let poly_c: Vec<Vec2> = eye_almond_world(center, is_left)
        .into_iter()
        .map(|p| w2c(p.x, p.y))
        .collect();

    // Base luminous sclera gradient (cool lavender-white shadow on top -> warm ivory-white below)
    cv.polygon(
        &poly_c,
        0.0,
        Some(&Brush::MultiLinear {
            a: w2c(cx, cy + 21.0),
            b: w2c(cx, cy - 16.0),
            stops: vec![
                (0.0, Color::from_rgba8(198, 198, 228, 255)),
                (0.32, Color::from_rgba8(242, 240, 252, 255)),
                (1.0, Color::from_rgba8(255, 253, 255, 255)),
            ],
        }),
        None,
        false,
    );

    // Soft lavender-grey cast shadow from upper eyelashes
    cv.ellipse_clipped_ex(
        w2c(cx, cy + 19.0),
        30.0,
        12.0,
        0.0,
        4.5,
        &Brush::Solid(Color::from_rgba8(146, 140, 192, 130)),
        PaintBlend::Multiply,
    );

    // Subtle warm rose tint at inner corner (tear-duct life)
    cv.ellipse_clipped_ex(
        w2c(cx - s * 21.0, cy + 1.0),
        7.5,
        5.5,
        0.0,
        4.0,
        &Brush::Solid(Color::from_rgba8(248, 165, 178, 135)),
        PaintBlend::Normal,
    );

    // Delicate warm brown-plum lower eyelid curve + subtle aegyo-sal (under-eye) shadow
    let lower_arc = BezierPath::new()
        .move_to(w2c(cx - s * 18.0, cy - 8.5))
        .cubic_to(
            w2c(cx - s * 7.0, cy - 16.5),
            w2c(cx + s * 10.0, cy - 16.5),
            w2c(cx + s * 22.0, cy - 6.0),
            16,
        )
        .open();
    cv.stroke_tapered(
        &lower_arc,
        0.6,
        1.55,
        1.0,
        &Brush::Solid(Color::from_rgba8(102, 66, 94, 210)),
        false,
        PaintBlend::Normal,
    );

    // Soft rose-peach under-eye glow line
    let aegyo = BezierPath::new()
        .move_to(w2c(cx - s * 12.0, cy - 20.5))
        .quad_to(w2c(cx + s * 1.0, cy - 24.0), w2c(cx + s * 15.0, cy - 19.0), 12)
        .open();
    cv.stroke_tapered(
        &aegyo,
        0.4,
        1.1,
        0.4,
        &Brush::Solid(Color::from_rgba8(224, 152, 154, 125)),
        false,
        PaintBlend::Normal,
    );

    cv
}

/// Draw a jewel-like multi-layered anime iris (rendered inside Clipping mask on its own bone!).
fn build_iris_canvas(center: Vec2) -> VectorCanvas {
    let mut cv = VectorCanvas::new(CANVAS, CANVAS);
    let cx = center.x;
    let cy = center.y - 1.5;

    // 1. Deep sapphire outer iris ring
    cv.ellipse(
        w2c(cx, cy),
        17.8,
        19.6,
        0.0,
        Some(&Brush::MultiLinear {
            a: w2c(cx, cy + 20.0),
            b: w2c(cx, cy - 20.0),
            stops: vec![
                (0.0, Color::from_rgba8(26, 28, 92, 255)),
                (0.38, Color::from_rgba8(54, 78, 196, 255)),
                (0.72, Color::from_rgba8(74, 186, 246, 255)),
                (1.0, Color::from_rgba8(152, 242, 255, 255)),
            ],
        }),
        Some(Stroke::new(2.0, Color::from_rgba8(30, 26, 86, 255))),
    );

    // 2. Rich violet-indigo mid-ring depth
    cv.ellipse_clipped_ex(
        w2c(cx, cy + 5.5),
        17.5,
        13.0,
        0.0,
        3.5,
        &Brush::MultiLinear {
            a: w2c(cx, cy + 18.0),
            b: w2c(cx, cy - 4.0),
            stops: vec![
                (0.0, Color::from_rgba8(24, 22, 82, 220)),
                (0.65, Color::from_rgba8(68, 48, 148, 165)),
                (1.0, Color::from_rgba8(95, 70, 195, 0)),
            ],
        },
        PaintBlend::Normal,
    );

    // 3. Radiant aquamarine-cyan lower crescent refraction (signature jewel anime eye!)
    let crescent = BezierPath::new()
        .move_to(w2c(cx - 13.0, cy - 5.5))
        .cubic_to(
            w2c(cx - 7.5, cy - 17.5),
            w2c(cx + 7.5, cy - 17.5),
            w2c(cx + 13.0, cy - 5.5),
            12,
        )
        .cubic_to(
            w2c(cx + 6.5, cy - 11.2),
            w2c(cx - 6.5, cy - 11.2),
            w2c(cx - 13.0, cy - 5.5),
            12,
        )
        .close();
    cv.polygon_ex(
        &crescent,
        0.0,
        2.0,
        Some(&Brush::RadialGradient {
            center: w2c(cx, cy - 12.5),
            radius: 15.0,
            inner: Color::from_rgba8(232, 255, 255, 245),
            outer: Color::from_rgba8(98, 226, 255, 90),
        }),
        None,
        true,
        PaintBlend::Screen,
    );

    // 4. Soft magenta-lavender inner aura halo around pupil
    cv.ellipse_clipped_ex(
        w2c(cx, cy - 1.0),
        11.2,
        12.2,
        0.0,
        3.0,
        &Brush::RadialGradient {
            center: w2c(cx, cy - 1.0),
            radius: 11.5,
            inner: Color::from_rgba8(178, 118, 255, 130),
            outer: Color::from_rgba8(70, 120, 245, 0),
        },
        PaintBlend::Screen,
    );

    // 5. Deep starlit vertical oval pupil
    cv.ellipse_clipped_ex(
        w2c(cx, cy + 1.0),
        6.2,
        7.8,
        0.0,
        1.2,
        &Brush::RadialGradient {
            center: w2c(cx, cy + 1.0),
            radius: 8.0,
            inner: Color::from_rgba8(18, 14, 54, 255),
            outer: Color::from_rgba8(40, 32, 108, 235),
        },
        PaintBlend::Normal,
    );

    // 6. Luminous upper-left waterdrop main catchlight + subtle sakura rim
    cv.ellipse(
        w2c(cx - 7.8, cy + 7.2),
        5.8,
        4.6,
        -0.42,
        Some(&Brush::Solid(Color::from_rgba8(255, 255, 255, 252))),
        None,
    );
    // 7. Crisp right-lower 4-point star sparkle + twin micro catchlights!
    cv.star4(
        w2c(cx + 7.2, cy - 6.8),
        5.2,
        5.2,
        0.24,
        Color::from_rgba8(245, 254, 255, 250),
        3.0,
    );
    cv.circle(
        w2c(cx + 8.8, cy + 5.2),
        2.1,
        Some(&Brush::Solid(Color::from_rgba8(255, 244, 255, 235))),
        None,
    );
    cv.circle(
        w2c(cx - 9.2, cy - 7.5),
        1.5,
        Some(&Brush::Solid(Color::from_rgba8(215, 252, 255, 220))),
        None,
    );

    cv
}

/// Draw sweeping winged anime upper eyelash arch, delicate pastel eyeshadow, and double-eyelid crease.
fn build_eyelid_canvas(center: Vec2, is_left: bool) -> VectorCanvas {
    let mut cv = VectorCanvas::new(CANVAS, CANVAS);
    let s = if is_left { -1.0 } else { 1.0 }; // outer side direction
    let cx = center.x;
    let cy = center.y;

    // 1. Soft rose-lavender upper eyelid eyeshadow blush
    cv.ellipse_clipped_ex(
        w2c(cx + s * 4.0, cy + 19.5),
        26.0,
        8.0,
        s * 0.14,
        5.0,
        &Brush::Solid(Color::from_rgba8(246, 174, 198, 95)),
        PaintBlend::Normal,
    );
    // Draw unclipped soft eyeshadow smudge smoothly above lash line
    let shadow_path = BezierPath::new()
        .move_to(w2c(cx - s * 20.0, cy + 7.5))
        .cubic_to(
            w2c(cx - s * 8.0, cy + 22.0),
            w2c(cx + s * 14.0, cy + 24.0),
            w2c(cx + s * 28.0, cy + 10.0),
            14,
        )
        .cubic_to(
            w2c(cx + s * 15.0, cy + 16.5),
            w2c(cx - s * 6.0, cy + 16.0),
            w2c(cx - s * 20.0, cy + 7.5),
            14,
        )
        .close();
    cv.polygon_ex(
        &shadow_path,
        0.0,
        4.5,
        Some(&Brush::Solid(Color::from_rgba8(236, 156, 186, 95))),
        None,
        false,
        PaintBlend::Normal,
    );

    // 2. Sculpted thick-to-thin sweeping upper eyelash crescent (Bézier silhouette, NOT sausage!)
    let lash_body = BezierPath::new()
        .move_to(w2c(cx - s * 24.5, cy + 1.5))
        .cubic_to(
            w2c(cx - s * 13.0, cy + 23.0),
            w2c(cx + s * 15.0, cy + 25.5),
            w2c(cx + s * 32.5, cy + 9.5), // elegant winged outer lash tip!
            18,
        )
        .cubic_to(
            w2c(cx + s * 26.5, cy + 5.0),
            w2c(cx + s * 23.0, cy + 2.5),
            w2c(cx + s * 25.0, cy + 2.0),
            8,
        )
        .cubic_to(
            w2c(cx + s * 14.0, cy + 18.0),
            w2c(cx - s * 10.0, cy + 18.2),
            w2c(cx - s * 24.5, cy + 1.5),
            18,
        )
        .close();
    cv.polygon(
        &lash_body,
        0.0,
        Some(&Brush::MultiLinear {
            a: w2c(cx - s * 20.0, cy + 10.0),
            b: w2c(cx + s * 30.0, cy + 14.0),
            stops: vec![
                (0.0, Color::from_rgba8(54, 34, 78, 255)),
                (0.45, lash_ink()),
                (0.85, Color::from_rgba8(48, 30, 74, 255)),
                (1.0, Color::from_rgba8(118, 62, 108, 240)), // warm plum lash tip!
            ],
        }),
        None,
        false,
    );

    // Delicate inner lavender sheen highlight tucked inside the center of the upper eyelash
    let lash_sheen = BezierPath::new()
        .move_to(w2c(cx - s * 8.0, cy + 19.2))
        .quad_to(w2c(cx + s * 4.0, cy + 21.8), w2c(cx + s * 16.0, cy + 17.8), 10)
        .open();
    cv.stroke_tapered(
        &lash_sheen,
        0.3,
        1.2,
        0.3,
        &Brush::Solid(Color::from_rgba8(168, 134, 218, 175)),
        true,
        PaintBlend::Screen,
    );

    // Two dainty wispy outer lash flicks!
    let flick1 = BezierPath::new()
        .move_to(w2c(cx + s * 22.5, cy + 13.5))
        .quad_to(w2c(cx + s * 29.0, cy + 15.5), w2c(cx + s * 34.0, cy + 19.5), 8)
        .open();
    cv.stroke_tapered(&flick1, 1.5, 1.0, 0.25, &Brush::Solid(lash_ink()), false, PaintBlend::Normal);

    let flick2 = BezierPath::new()
        .move_to(w2c(cx + s * 25.0, cy + 6.0))
        .quad_to(w2c(cx + s * 30.0, cy + 4.0), w2c(cx + s * 33.5, cy + 1.5), 8)
        .open();
    cv.stroke_tapered(
        &flick2,
        1.1,
        0.75,
        0.2,
        &Brush::Solid(Color::from_rgba8(72, 46, 92, 225)),
        false,
        PaintBlend::Normal,
    );

    // Delicate double-eyelid crease line above eye (colored soft caramel-brown!)
    let crease = BezierPath::new()
        .move_to(w2c(cx - s * 19.0, cy + 16.0))
        .cubic_to(
            w2c(cx - s * 7.0, cy + 28.5),
            w2c(cx + s * 12.0, cy + 29.5),
            w2c(cx + s * 24.5, cy + 19.5),
            16,
        )
        .open();
    cv.stroke_tapered(
        &crease,
        0.4,
        1.05,
        0.45,
        &Brush::Solid(Color::from_rgba8(148, 92, 96, 185)),
        false,
        PaintBlend::Normal,
    );

    cv
}

fn synthesize_lumina_layers() -> Vec<LayerImage> {
    let h_stroke = Stroke::new(1.8, hair_ink());
    let s_stroke = Stroke::new(1.5, skin_ink());
    let c_stroke = Stroke::new(1.7, cloth_ink());

    // Signature Starlight Silver-Lavender -> Mist Indigo -> Aurora Cyan-Sakura hair gradient
    let hair_main_grad = Brush::MultiLinear {
        a: w2c(0.0, 215.0),
        b: w2c(0.0, -235.0),
        stops: vec![
            (0.0, Color::from_rgba8(168, 158, 228, 255)),
            (0.28, Color::from_rgba8(126, 114, 198, 255)),
            (0.62, Color::from_rgba8(90, 82, 162, 255)),
            (0.86, Color::from_rgba8(116, 140, 214, 255)),
            (1.0, Color::from_rgba8(166, 214, 248, 255)),
        ],
    };
    let bangs_grad = Brush::MultiLinear {
        a: w2c(0.0, 205.0),
        b: w2c(0.0, 20.0),
        stops: vec![
            (0.0, Color::from_rgba8(166, 154, 226, 255)),
            (0.45, Color::from_rgba8(128, 118, 204, 255)),
            (0.82, Color::from_rgba8(110, 102, 186, 255)),
            (1.0, Color::from_rgba8(152, 144, 218, 255)),
        ],
    };
    let side_grad = Brush::MultiLinear {
        a: w2c(0.0, 145.0),
        b: w2c(0.0, -210.0),
        stops: vec![
            (0.0, Color::from_rgba8(146, 136, 214, 255)),
            (0.45, Color::from_rgba8(114, 106, 190, 255)),
            (0.80, Color::from_rgba8(128, 148, 222, 255)),
            (1.0, Color::from_rgba8(184, 226, 252, 255)),
        ],
    };

    // ========================================================================
    // 1. Voluminous Flowing Wavy Anime Back Hair (Smooth Cubic Bézier Silhouette!)
    // ========================================================================
    let mut hair_back_cv = VectorCanvas::new(CANVAS, CANVAS);
    let back_sil = BezierPath::new()
        .move_to(w2c(0.0, 200.0))
        // Right crown & soft voluminous shoulder cascade
        .cubic_to(w2c(94.0, 200.0), w2c(150.0, 140.0), w2c(164.0, 48.0), 18)
        .cubic_to(w2c(178.0, -34.0), w2c(190.0, -120.0), w2c(180.0, -206.0), 16)
        // Flowing wavy pointed hair locks along bottom hem
        .cubic_to(w2c(164.0, -234.0), w2c(144.0, -252.0), w2c(124.0, -256.0), 10)
        .cubic_to(w2c(122.0, -224.0), w2c(106.0, -210.0), w2c(96.0, -220.0), 8)
        .cubic_to(w2c(84.0, -244.0), w2c(66.0, -260.0), w2c(44.0, -264.0), 10)
        .cubic_to(w2c(32.0, -238.0), w2c(14.0, -230.0), w2c(0.0, -250.0), 10)
        .cubic_to(w2c(-14.0, -230.0), w2c(-32.0, -238.0), w2c(-44.0, -264.0), 10)
        .cubic_to(w2c(-66.0, -260.0), w2c(-84.0, -244.0), w2c(-96.0, -220.0), 8)
        .cubic_to(w2c(-106.0, -210.0), w2c(-122.0, -224.0), w2c(-124.0, -256.0), 10)
        .cubic_to(w2c(-144.0, -252.0), w2c(-164.0, -234.0), w2c(-180.0, -206.0), 10)
        // Left sweep back up to crown
        .cubic_to(w2c(-190.0, -120.0), w2c(-178.0, -34.0), w2c(-164.0, 48.0), 16)
        .cubic_to(w2c(-150.0, 140.0), w2c(-94.0, 200.0), w2c(0.0, 200.0), 18)
        .close();
    hair_back_cv.polygon(&back_sil, 0.0, Some(&hair_main_grad), Some(h_stroke), false);

    // Inner ambient dark-indigo hair depth behind neck & face
    hair_back_cv.ellipse_clipped_ex(
        w2c(0.0, -45.0),
        126.0,
        158.0,
        0.0,
        26.0,
        &Brush::Solid(Color::from_rgba8(62, 48, 128, 175)),
        PaintBlend::Multiply,
    );
    // Luminous aurora-sakura ombré glow along bottom wavy hair tips
    hair_back_cv.ellipse_clipped_ex(
        w2c(0.0, -242.0),
        205.0,
        82.0,
        0.0,
        28.0,
        &Brush::MultiRadial {
            center: w2c(0.0, -250.0),
            radius: 205.0,
            stops: vec![
                (0.0, Color::from_rgba8(176, 236, 255, 175)),
                (0.55, Color::from_rgba8(226, 176, 255, 120)),
                (1.0, Color::from_rgba8(120, 100, 200, 0)),
            ],
        },
        PaintBlend::Screen,
    );
    // Flowing internal hair strand shadow & silk highlight grooves!
    for &(sx, mx, ex) in &[
        (-142.0f32, -160.0f32, -148.0f32),
        (-106.0, -122.0, -110.0),
        (106.0, 122.0, 110.0),
        (142.0, 160.0, 148.0),
    ] {
        let groove = BezierPath::new()
            .move_to(w2c(sx, 62.0))
            .cubic_to(w2c(mx, -26.0), w2c(mx * 1.04, -122.0), w2c(ex, -220.0), 16)
            .open();
        hair_back_cv.stroke_tapered(
            &groove,
            0.7,
            2.6,
            0.6,
            &Brush::Solid(Color::from_rgba8(58, 44, 120, 145)),
            true,
            PaintBlend::Multiply,
        );
    }
    // Soft outer lavender rim-light on cascading back hair silhouette
    for &sign in &[-1.0f32, 1.0f32] {
        let rim = BezierPath::new()
            .move_to(w2c(sign * 144.0, 96.0))
            .cubic_to(w2c(sign * 168.0, 14.0), w2c(sign * 178.0, -88.0), w2c(sign * 168.0, -184.0), 16)
            .open();
        hair_back_cv.stroke_tapered(
            &rim,
            0.8,
            4.5,
            1.2,
            &Brush::Solid(Color::from_rgba8(216, 224, 255, 95)),
            true,
            PaintBlend::Screen,
        );
    }

    // ========================================================================
    // 2. Graceful Neck, Clavicles & Starlight Academy Silk Uniform + Ribbon Bow
    // ========================================================================
    let mut shoulders_cv = VectorCanvas::new(CANVAS, CANVAS);
    // Graceful slender neck & upper chest skin (smooth Bézier contour!)
    let neck_chest = BezierPath::new()
        .move_to(w2c(-22.0, -42.0))
        .cubic_to(w2c(-21.0, -78.0), w2c(-24.0, -96.0), w2c(-62.0, -116.0), 12)
        .line_to(w2c(0.0, -168.0))
        .line_to(w2c(62.0, -116.0))
        .cubic_to(w2c(24.0, -96.0), w2c(21.0, -78.0), w2c(22.0, -42.0), 12)
        .close();
    shoulders_cv.polygon(
        &neck_chest,
        0.0,
        Some(&Brush::MultiLinear {
            a: w2c(0.0, -52.0),
            b: w2c(0.0, -145.0),
            stops: vec![
                (0.0, Color::from_rgba8(240, 198, 190, 255)),
                (0.42, Color::from_rgba8(255, 238, 230, 255)),
                (1.0, Color::from_rgba8(255, 244, 238, 255)),
            ],
        }),
        Some(s_stroke),
        false,
    );
    // Warm chin cast shadow curved delicately onto neck
    shoulders_cv.ellipse_clipped_ex(
        w2c(0.0, -54.0),
        34.0,
        24.0,
        0.0,
        5.0,
        &Brush::Solid(Color::from_rgba8(216, 152, 148, 155)),
        PaintBlend::Multiply,
    );
    // Delicate clavicle accent lines!
    for &sign in &[-1.0f32, 1.0f32] {
        let clav = BezierPath::new()
            .move_to(w2c(sign * 10.0, -114.0))
            .quad_to(w2c(sign * 30.0, -111.0), w2c(sign * 50.0, -116.0), 10)
            .open();
        shoulders_cv.stroke_tapered(
            &clav,
            0.35,
            1.1,
            0.35,
            &Brush::Solid(Color::from_rgba8(184, 122, 118, 165)),
            true,
            PaintBlend::Normal,
        );
    }

    // Soft draped pearl-white blouse shoulders & torso
    let blouse = BezierPath::new()
        .move_to(w2c(-46.0, -108.0))
        .cubic_to(w2c(-108.0, -116.0), w2c(-142.0, -144.0), w2c(-158.0, -252.0), 16)
        .line_to(w2c(158.0, -252.0))
        .cubic_to(w2c(142.0, -144.0), w2c(108.0, -116.0), w2c(46.0, -108.0), 16)
        .cubic_to(w2c(26.0, -138.0), w2c(12.0, -158.0), w2c(0.0, -166.0), 10)
        .cubic_to(w2c(-12.0, -158.0), w2c(-26.0, -138.0), w2c(-46.0, -108.0), 10)
        .close();
    shoulders_cv.polygon(
        &blouse,
        0.0,
        Some(&Brush::MultiLinear {
            a: w2c(0.0, -105.0),
            b: w2c(0.0, -252.0),
            stops: vec![
                (0.0, Color::from_rgba8(254, 253, 255, 255)),
                (0.55, Color::from_rgba8(236, 238, 252, 255)),
                (1.0, Color::from_rgba8(206, 212, 240, 255)),
            ],
        }),
        Some(c_stroke),
        false,
    );
    // Soft cloth fold shadows on blouse sleeves
    for &sign in &[-1.0f32, 1.0f32] {
        let fold = BezierPath::new()
            .move_to(w2c(sign * 88.0, -148.0))
            .quad_to(w2c(sign * 102.0, -196.0), w2c(sign * 116.0, -248.0), 12)
            .open();
        shoulders_cv.stroke_tapered(
            &fold,
            0.8,
            3.6,
            1.4,
            &Brush::Solid(Color::from_rgba8(178, 186, 224, 145)),
            true,
            PaintBlend::Multiply,
        );
    }

    // Midnight Starlight Navy Academy Sailor Collar (curved velvet lapels!)
    let collar = BezierPath::new()
        .move_to(w2c(-36.0, -100.0))
        .cubic_to(w2c(-76.0, -110.0), w2c(-104.0, -128.0), w2c(-114.0, -166.0), 14)
        .cubic_to(w2c(-76.0, -196.0), w2c(-30.0, -208.0), w2c(0.0, -214.0), 14)
        .cubic_to(w2c(30.0, -208.0), w2c(76.0, -196.0), w2c(114.0, -166.0), 14)
        .cubic_to(w2c(104.0, -128.0), w2c(76.0, -110.0), w2c(36.0, -100.0), 14)
        .cubic_to(w2c(26.0, -138.0), w2c(10.0, -166.0), w2c(0.0, -176.0), 10)
        .cubic_to(w2c(-10.0, -166.0), w2c(-26.0, -138.0), w2c(-36.0, -100.0), 10)
        .close();
    shoulders_cv.polygon(
        &collar,
        0.0,
        Some(&Brush::MultiLinear {
            a: w2c(0.0, -100.0),
            b: w2c(0.0, -215.0),
            stops: vec![
                (0.0, Color::from_rgba8(54, 62, 118, 255)),
                (0.55, Color::from_rgba8(34, 40, 88, 255)),
                (1.0, Color::from_rgba8(22, 26, 64, 255)),
            ],
        }),
        Some(c_stroke),
        false,
    );
    // Double champagne-gold braided trim stripes along sailor collar!
    for &dy in &[0.0f32, 7.5f32] {
        let trim_l = BezierPath::new()
            .move_to(w2c(-104.0, -161.0 + dy))
            .cubic_to(
                w2c(-68.0, -187.0 + dy),
                w2c(-28.0, -197.0 + dy),
                w2c(0.0, -202.0 + dy),
                14,
            )
            .open();
        let trim_r = BezierPath::new()
            .move_to(w2c(104.0, -161.0 + dy))
            .cubic_to(
                w2c(68.0, -187.0 + dy),
                w2c(28.0, -197.0 + dy),
                w2c(0.0, -202.0 + dy),
                14,
            )
            .open();
        let gold_trim = Brush::LinearGradient {
            a: w2c(-104.0, -160.0),
            b: w2c(0.0, -202.0),
            c0: Color::from_rgba8(248, 224, 152, 235),
            c1: Color::from_rgba8(216, 178, 92, 240),
        };
        let w_line = if dy < 1.0 { 1.4 } else { 0.85 };
        shoulders_cv.stroke_tapered(&trim_l, w_line, w_line, w_line, &gold_trim, true, PaintBlend::Normal);
        shoulders_cv.stroke_tapered(&trim_r, w_line, w_line, w_line, &gold_trim, true, PaintBlend::Normal);
    }

    // Layered Silk Crimson-Berry Ribbon Bow + Flowing Tails + Golden Star Sapphire Brooch!
    let bow_grad = Brush::MultiLinear {
        a: w2c(0.0, -154.0),
        b: w2c(0.0, -242.0),
        stops: vec![
            (0.0, Color::from_rgba8(232, 86, 134, 255)),
            (0.5, Color::from_rgba8(186, 46, 102, 255)),
            (1.0, Color::from_rgba8(124, 28, 74, 255)),
        ],
    };
    let bow_stroke = Stroke::new(1.5, Color::from_rgba8(78, 22, 54, 245));
    // Two graceful curved ribbon tails first
    for &(sign, len_y) in &[(-1.0f32, -246.0f32), (1.0f32, -238.0f32)] {
        let tail = BezierPath::new()
            .move_to(w2c(sign * 5.0, -178.0))
            .cubic_to(w2c(sign * 16.0, -206.0), w2c(sign * 26.0, -226.0), w2c(sign * 34.0, len_y), 12)
            .line_to(w2c(sign * 18.0, len_y + 10.0))
            .line_to(w2c(sign * 10.0, len_y - 2.0))
            .cubic_to(w2c(sign * 6.0, -214.0), w2c(sign * 2.0, -196.0), w2c(0.0, -178.0), 10)
            .close();
        shoulders_cv.polygon(&tail, 0.0, Some(&bow_grad), Some(bow_stroke), false);
    }
    // Rounded sculptural bow wings (left & right)
    for &sign in &[-1.0f32, 1.0f32] {
        let wing = BezierPath::new()
            .move_to(w2c(0.0, -174.0))
            .cubic_to(w2c(sign * 26.0, -152.0), w2c(sign * 56.0, -150.0), w2c(sign * 54.0, -176.0), 14)
            .cubic_to(w2c(sign * 52.0, -200.0), w2c(sign * 24.0, -196.0), w2c(0.0, -178.0), 14)
            .close();
        shoulders_cv.polygon(&wing, 0.0, Some(&bow_grad), Some(bow_stroke), false);
        // Inner pinch fold line on each bow wing
        let pinch = BezierPath::new()
            .move_to(w2c(sign * 10.0, -175.0))
            .quad_to(w2c(sign * 26.0, -172.0), w2c(sign * 38.0, -174.0), 8)
            .open();
        shoulders_cv.stroke_tapered(
            &pinch,
            1.4,
            1.0,
            0.3,
            &Brush::Solid(Color::from_rgba8(98, 22, 58, 195)),
            false,
            PaintBlend::Normal,
        );
    }
    // Golden filigree frame + glowing sapphire crystal brooch at bow knot
    shoulders_cv.circle(
        w2c(0.0, -176.0),
        12.5,
        Some(&Brush::RadialGradient {
            center: w2c(-3.0, -172.0),
            radius: 13.0,
            inner: Color::from_rgba8(255, 240, 178, 255),
            outer: Color::from_rgba8(194, 146, 58, 255),
        }),
        Some(Stroke::new(1.4, Color::from_rgba8(102, 68, 28, 245))),
    );
    shoulders_cv.circle(
        w2c(0.0, -176.0),
        7.8,
        Some(&Brush::RadialGradient {
            center: w2c(-2.0, -173.0),
            radius: 8.5,
            inner: Color::from_rgba8(165, 246, 255, 255),
            outer: Color::from_rgba8(42, 92, 220, 255),
        }),
        None,
    );
    shoulders_cv.star4(
        w2c(-2.0, -173.5),
        4.5,
        4.5,
        0.24,
        Color::from_rgba8(255, 255, 255, 245),
        2.5,
    );

    // ========================================================================
    // 3. Sculpted Anime Face + Delicate Ears + Star Earrings + Forehead Bangs Shadow
    // ========================================================================
    let mut face_cv = VectorCanvas::new(CANVAS, CANVAS);

    // Dainty anime ears with inner blush + dangling golden star sapphire earrings!
    for &sign in &[-1.0f32, 1.0f32] {
        let ear = BezierPath::new()
            .move_to(w2c(sign * 82.0, 34.0))
            .cubic_to(w2c(sign * 102.0, 34.0), w2c(sign * 104.0, 4.0), w2c(sign * 94.0, -14.0), 12)
            .cubic_to(w2c(sign * 88.0, -24.0), w2c(sign * 78.0, -22.0), w2c(sign * 76.0, -12.0), 8)
            .close();
        face_cv.polygon(
            &ear,
            0.0,
            Some(&Brush::LinearGradient {
                a: w2c(sign * 80.0, 28.0),
                b: w2c(sign * 98.0, -18.0),
                c0: Color::from_rgba8(255, 236, 228, 255),
                c1: Color::from_rgba8(244, 198, 188, 255),
            }),
            Some(s_stroke),
            false,
        );
        // Inner ear contour
        let inner_ear = BezierPath::new()
            .move_to(w2c(sign * 84.0, 20.0))
            .quad_to(w2c(sign * 94.0, 12.0), w2c(sign * 87.0, -6.0), 8)
            .open();
        face_cv.stroke_tapered(
            &inner_ear,
            0.6,
            1.1,
            0.4,
            &Brush::Solid(Color::from_rgba8(192, 126, 122, 175)),
            false,
            PaintBlend::Normal,
        );
        // Delicate gold chain & crystal star earring
        face_cv.tapered_capsule(
            w2c(sign * 89.0, -18.0),
            w2c(sign * 90.0, -34.0),
            1.0,
            1.0,
            Some(&Brush::Solid(Color::from_rgba8(248, 214, 122, 250))),
            None,
        );
        face_cv.star4(
            w2c(sign * 90.0, -39.0),
            7.0,
            8.5,
            0.28,
            Color::from_rgba8(164, 242, 255, 255),
            3.5,
        );
    }

    // Golden-ratio sculpted anime oval-chin face silhouette (pure Cubic Bézier!)
    let face_sil = BezierPath::new()
        .move_to(w2c(0.0, 146.0))
        .cubic_to(w2c(58.0, 146.0), w2c(90.0, 108.0), w2c(88.0, 48.0), 16)
        .cubic_to(w2c(88.0, 10.0), w2c(84.0, -24.0), w2c(58.0, -48.0), 16)
        .cubic_to(w2c(36.0, -66.0), w2c(14.0, -72.0), w2c(0.0, -72.0), 14)
        .cubic_to(w2c(-14.0, -72.0), w2c(-36.0, -66.0), w2c(-58.0, -48.0), 14)
        .cubic_to(w2c(-84.0, -24.0), w2c(-88.0, 10.0), w2c(-88.0, 48.0), 16)
        .cubic_to(w2c(-90.0, 108.0), w2c(-58.0, 146.0), w2c(0.0, 146.0), 16)
        .close();
    face_cv.polygon(
        &face_sil,
        0.0,
        Some(&Brush::MultiRadial {
            center: w2c(0.0, 26.0),
            radius: 132.0,
            stops: vec![
                (0.0, Color::from_rgba8(255, 247, 242, 255)),
                (0.68, Color::from_rgba8(255, 236, 226, 255)),
                (1.0, Color::from_rgba8(246, 212, 200, 255)),
            ],
        }),
        Some(s_stroke),
        false,
    );

    // Subtle soft lilac-peach forehead cast shadow from bangs (instant 3D anime depth!)
    let bangs_cast = BezierPath::new()
        .move_to(w2c(-86.0, 92.0))
        .line_to(w2c(86.0, 92.0))
        .line_to(w2c(84.0, 46.0))
        .cubic_to(w2c(58.0, 56.0), w2c(40.0, 44.0), w2c(26.0, 62.0), 10)
        .cubic_to(w2c(10.0, 40.0), w2c(-10.0, 40.0), w2c(-26.0, 62.0), 10)
        .cubic_to(w2c(-42.0, 44.0), w2c(-60.0, 56.0), w2c(-84.0, 46.0), 10)
        .close();
    face_cv.polygon_ex(
        &bangs_cast,
        0.0,
        6.0,
        Some(&Brush::Solid(Color::from_rgba8(204, 178, 210, 105))),
        None,
        true,
        PaintBlend::Multiply,
    );

    // Soft airbrushed peach-pink anime cheek blush + twin glossy diagonal cheek highlights!
    for &bx in &[-50.0f32, 50.0f32] {
        face_cv.ellipse_clipped_ex(
            w2c(bx, -6.0),
            24.0,
            13.5,
            0.0,
            10.0,
            &Brush::RadialGradient {
                center: w2c(bx, -6.0),
                radius: 25.0,
                inner: Color::from_rgba8(255, 146, 166, 138),
                outer: Color::from_rgba8(255, 162, 178, 0),
            },
            PaintBlend::Normal,
        );
        // Cute dainty anime blush highlight slashes
        for &ox in &[-4.0f32, 4.5f32] {
            let slash = BezierPath::new()
                .move_to(w2c(bx + ox - 2.5, -8.0))
                .line_to(w2c(bx + ox + 2.5, -2.5))
                .open();
            face_cv.stroke_tapered(
                &slash,
                0.5,
                1.1,
                0.5,
                &Brush::Solid(Color::from_rgba8(255, 248, 250, 185)),
                true,
                PaintBlend::Screen,
            );
        }
    }

    // Subtle lower-chin peach glow shadow
    face_cv.ellipse_clipped_ex(
        w2c(0.0, -68.0),
        32.0,
        11.0,
        0.0,
        6.0,
        &Brush::Solid(Color::from_rgba8(242, 182, 178, 105)),
        PaintBlend::Multiply,
    );

    // Delicate anime nose dot shadow + soft bridge highlight
    face_cv.tapered_capsule(
        w2c(-1.5, -4.5),
        w2c(-2.5, -8.5),
        1.25,
        0.75,
        Some(&Brush::Solid(Color::from_rgba8(186, 122, 118, 190))),
        None,
    );
    face_cv.ellipse(
        w2c(1.5, -4.0),
        1.6,
        2.6,
        0.15,
        Some(&Brush::Solid(Color::from_rgba8(255, 253, 252, 210))),
        None,
    );

    // ========================================================================
    // 4-9. True Live2D Separated Eyes: Sclera + Iris (Clipped!) + Sweeping Eyelids
    // ========================================================================
    let eye_l_pos = Vec2::new(-41.0, 22.0);
    let eye_r_pos = Vec2::new(41.0, 22.0);
    let sclera_l_cv = build_sclera_canvas(eye_l_pos, true);
    let sclera_r_cv = build_sclera_canvas(eye_r_pos, false);
    let iris_l_cv = build_iris_canvas(eye_l_pos);
    let iris_r_cv = build_iris_canvas(eye_r_pos);
    let eyelid_l_cv = build_eyelid_canvas(eye_l_pos, true);
    let eyelid_r_cv = build_eyelid_canvas(eye_r_pos, false);

    // ========================================================================
    // 10 & 11. Slender Expressive Anime Eyebrows (Soft Lavender-Plum, Gently Closer)
    // ========================================================================
    let build_brow = |is_left: bool| -> VectorCanvas {
        let mut cv = VectorCanvas::new(CANVAS, CANVAS);
        let s = if is_left { -1.0 } else { 1.0 };
        let path = BezierPath::new()
            .move_to(w2c(s * 17.0, 52.0))
            .cubic_to(
                w2c(s * 34.0, 58.0),
                w2c(s * 51.0, 57.5),
                w2c(s * 66.0, 50.0),
                14,
            )
            .open();
        cv.stroke_tapered(
            &path,
            1.4,
            2.0,
            0.6,
            &Brush::LinearGradient {
                a: w2c(s * 17.0, 52.0),
                b: w2c(s * 66.0, 50.0),
                c0: Color::from_rgba8(102, 80, 146, 230),
                c1: Color::from_rgba8(78, 60, 122, 220),
            },
            false,
            PaintBlend::Normal,
        );
        cv
    };
    let brow_l_cv = build_brow(true);
    let brow_r_cv = build_brow(false);

    // ========================================================================
    // 12. Glossy Anime Cherry Mouth (Ready for 5-Vowel A/I/U/E/O + Smile FFD!)
    // ========================================================================
    let mut mouth_cv = VectorCanvas::new(CANVAS, CANVAS);
    let my = -34.0;
    // Soft coral-rose inner mouth almond (cleanly deforms on vowel FFD)
    let mouth_shape = BezierPath::new()
        .move_to(w2c(-14.5, my + 2.5))
        .cubic_to(w2c(-6.0, my + 5.8), w2c(6.0, my + 5.8), w2c(14.5, my + 2.5), 10)
        .cubic_to(w2c(10.0, my - 7.5), w2c(-10.0, my - 7.5), w2c(-14.5, my + 2.5), 10)
        .close();
    mouth_cv.polygon(
        &mouth_shape,
        0.0,
        Some(&Brush::MultiLinear {
            a: w2c(0.0, my + 6.0),
            b: w2c(0.0, my - 8.0),
            stops: vec![
                (0.0, Color::from_rgba8(172, 62, 88, 255)),
                (0.45, Color::from_rgba8(226, 98, 126, 255)),
                (1.0, Color::from_rgba8(255, 152, 174, 255)),
            ],
        }),
        Some(Stroke::new(1.3, Color::from_rgba8(146, 62, 80, 235))),
        false,
    );
    // Subtle pearly upper teeth glimpse & soft tongue glow
    mouth_cv.ellipse_clipped_ex(
        w2c(0.0, my + 4.8),
        10.0,
        2.5,
        0.0,
        1.0,
        &Brush::Solid(Color::from_rgba8(255, 250, 252, 230)),
        PaintBlend::Normal,
    );
    mouth_cv.ellipse_clipped_ex(
        w2c(0.0, my - 4.8),
        8.5,
        3.5,
        0.0,
        1.5,
        &Brush::Solid(Color::from_rgba8(255, 178, 196, 210)),
        PaintBlend::Normal,
    );
    // Crisp cupid's bow upper lip line + glossy lower-lip shine dot
    let upper_lip = BezierPath::new()
        .move_to(w2c(-15.5, my + 3.0))
        .cubic_to(w2c(-6.0, my + 5.6), w2c(6.0, my + 5.6), w2c(15.5, my + 3.0), 10)
        .open();
    mouth_cv.stroke_tapered(
        &upper_lip,
        0.5,
        1.35,
        0.5,
        &Brush::Solid(Color::from_rgba8(136, 54, 74, 240)),
        false,
        PaintBlend::Normal,
    );
    mouth_cv.ellipse(
        w2c(3.0, my - 7.8),
        3.2,
        1.2,
        -0.1,
        Some(&Brush::Solid(Color::from_rgba8(255, 242, 246, 190))),
        None,
    );

    // ========================================================================
    // 13 & 14. Graceful S-Curved Face-Framing Cheek Hair Locks (Verlet Physics!)
    // ========================================================================
    let build_side_lock = |side: f32| -> VectorCanvas {
        let mut cv = VectorCanvas::new(CANVAS, CANVAS);
        // Main voluminous S-curved side lock hugging cheek then sweeping gently outward to a fine point
        let main_lock = BezierPath::new()
            .move_to(w2c(side * 86.0, 146.0))
            .cubic_to(w2c(side * 124.0, 92.0), w2c(side * 130.0, 12.0), w2c(side * 116.0, -76.0), 18)
            .cubic_to(w2c(side * 108.0, -138.0), w2c(side * 120.0, -184.0), w2c(side * 134.0, -220.0), 16)
            .cubic_to(w2c(side * 104.0, -200.0), w2c(side * 84.0, -158.0), w2c(side * 84.0, -96.0), 16)
            .cubic_to(w2c(side * 84.0, -32.0), w2c(side * 96.0, 42.0), w2c(side * 76.0, 122.0), 16)
            .close();
        cv.polygon(&main_lock, 0.0, Some(&side_grad), Some(h_stroke), false);

        // Delicate inner wispy lock hugging closer to the jawline!
        let inner_wisp = BezierPath::new()
            .move_to(w2c(side * 82.0, 96.0))
            .cubic_to(w2c(side * 96.0, 34.0), w2c(side * 94.0, -24.0), w2c(side * 74.0, -86.0), 16)
            .cubic_to(w2c(side * 68.0, -104.0), w2c(side * 60.0, -124.0), w2c(side * 54.0, -134.0), 10)
            .cubic_to(w2c(side * 74.0, -102.0), w2c(side * 86.0, -56.0), w2c(side * 84.0, 14.0), 14)
            .cubic_to(w2c(side * 82.0, 52.0), w2c(side * 78.0, 78.0), w2c(side * 82.0, 96.0), 10)
            .close();
        cv.polygon(&inner_wisp, 0.0, Some(&side_grad), Some(Stroke::new(1.3, hair_ink())), false);

        // Soft vertical hair shadow + translucent specular silk strand
        let depth_line = BezierPath::new()
            .move_to(w2c(side * 98.0, 96.0))
            .cubic_to(w2c(side * 106.0, 16.0), w2c(side * 98.0, -76.0), w2c(side * 108.0, -172.0), 16)
            .open();
        cv.stroke_tapered(
            &depth_line,
            0.6,
            2.4,
            0.5,
            &Brush::Solid(Color::from_rgba8(62, 48, 122, 130)),
            true,
            PaintBlend::Multiply,
        );
        let silk_shine = BezierPath::new()
            .move_to(w2c(side * 108.0, 62.0))
            .cubic_to(w2c(side * 116.0, 14.0), w2c(side * 110.0, -34.0), w2c(side * 102.0, -74.0), 12)
            .open();
        cv.stroke_tapered(
            &silk_shine,
            0.5,
            3.2,
            0.5,
            &Brush::Solid(Color::from_rgba8(232, 224, 255, 135)),
            true,
            PaintBlend::Screen,
        );
        cv
    };
    let side_hair_l = build_side_lock(-1.0);
    let side_hair_r = build_side_lock(1.0);

    // ========================================================================
    // 15. Airy Layered Anime Bangs (Varied Width Organic Sweeping Locks + Cel Volume!)
    // ========================================================================
    let mut bangs_cv = VectorCanvas::new(CANVAS, CANVAS);

    // Sculpted natural anime crown (slightly lower, fuller temples) + asymmetric varied-width
    // softly sweeping bangs (broad central-left & central-right drapes + dainty airy wisps!)
    let bangs_sil = BezierPath::new()
        // Left temple voluminous wrap
        .move_to(w2c(-118.0, 56.0))
        // Natural rounded anime crown dome (harmonious head proportion)
        .cubic_to(w2c(-122.0, 144.0), w2c(-72.0, 200.0), w2c(0.0, 202.0), 18)
        .cubic_to(w2c(72.0, 200.0), w2c(122.0, 144.0), w2c(118.0, 56.0), 18)
        // Right temple framing drape hugging cheek softly
        .cubic_to(w2c(112.0, 14.0), w2c(102.0, -14.0), w2c(92.0, -24.0), 12)
        .cubic_to(w2c(92.0, 10.0), w2c(94.0, 50.0), w2c(86.0, 74.0), 12)
        // Right outer broad sweeping lock curving gently over right brow
        .cubic_to(w2c(80.0, 48.0), w2c(68.0, 32.0), w2c(54.0, 24.0), 12)
        .cubic_to(w2c(56.0, 42.0), w2c(54.0, 60.0), w2c(48.0, 74.0), 10)
        // Right-center graceful curved lock
        .cubic_to(w2c(42.0, 48.0), w2c(30.0, 34.0), w2c(18.0, 28.0), 10)
        .cubic_to(w2c(22.0, 46.0), w2c(20.0, 64.0), w2c(14.0, 78.0), 10)
        // Center signature airy sweeping fringe lock (gracefully asymmetrical S-dip!)
        .cubic_to(w2c(8.0, 48.0), w2c(0.0, 28.0), w2c(-10.0, 18.0), 12)
        .cubic_to(w2c(-8.0, 42.0), w2c(-12.0, 62.0), w2c(-18.0, 78.0), 10)
        // Left-center airy wisp + broad soft drape
        .cubic_to(w2c(-24.0, 52.0), w2c(-34.0, 36.0), w2c(-44.0, 28.0), 10)
        .cubic_to(w2c(-44.0, 46.0), w2c(-48.0, 60.0), w2c(-54.0, 72.0), 10)
        // Left outer sweeping lock mirroring softly
        .cubic_to(w2c(-64.0, 46.0), w2c(-76.0, 32.0), w2c(-86.0, 26.0), 12)
        .cubic_to(w2c(-88.0, 48.0), w2c(-92.0, 64.0), w2c(-92.0, 74.0), 10)
        // Left temple framing drape
        .cubic_to(w2c(-98.0, 42.0), w2c(-102.0, 10.0), w2c(-94.0, -20.0), 12)
        .cubic_to(w2c(-108.0, 4.0), w2c(-116.0, 30.0), w2c(-118.0, 56.0), 12)
        .close();
    bangs_cv.polygon(&bangs_sil, 0.0, Some(&bangs_grad), Some(h_stroke), false);

    // Sculpted anime cel-shading volume shadow bands on hair crown & temples (3D form!)
    for &(cx, cy, rx, ry, rot) in &[
        (-86.0f32, 118.0f32, 34.0f32, 74.0f32, 0.24f32),
        (86.0, 118.0, 34.0, 74.0, -0.24),
        (0.0, 186.0, 88.0, 28.0, 0.0),
    ] {
        bangs_cv.ellipse_clipped_ex(
            w2c(cx, cy),
            rx,
            ry,
            rot,
            16.0,
            &Brush::Solid(Color::from_rgba8(82, 70, 152, 95)),
            PaintBlend::Multiply,
        );
    }

    // Translucent skin-subsurface warmth glowing gently through thin anime bang tips!
    bangs_cv.ellipse_clipped_ex(
        w2c(0.0, 34.0),
        94.0,
        32.0,
        0.0,
        14.0,
        &Brush::RadialGradient {
            center: w2c(0.0, 26.0),
            radius: 92.0,
            inner: Color::from_rgba8(255, 224, 218, 128),
            outer: Color::from_rgba8(255, 224, 218, 0),
        },
        PaintBlend::Normal,
    );

    // Subtle sculpted curved hair lock shading strands converging gently toward hair crown part
    for &(x0, y0, cx1, cy1, x1, y1, w_mid) in &[
        (-84.0f32, 64.0f32, -74.0f32, 116.0f32, -38.0f32, 162.0f32, 2.2f32),
        (-54.0, 72.0, -48.0, 118.0, -22.0, 168.0, 1.5),
        (-18.0, 78.0, -14.0, 122.0, -4.0, 174.0, 1.6),
        (14.0, 78.0, 12.0, 122.0, 4.0, 174.0, 1.6),
        (48.0, 74.0, 44.0, 118.0, 24.0, 168.0, 1.5),
        (84.0, 68.0, 76.0, 116.0, 42.0, 162.0, 2.2),
    ] {
        let part = BezierPath::new()
            .move_to(w2c(x0, y0))
            .quad_to(w2c(cx1, cy1), w2c(x1, y1), 12)
            .open();
        bangs_cv.stroke_tapered(
            &part,
            1.4,
            w_mid,
            0.35,
            &Brush::Solid(Color::from_rgba8(64, 50, 130, 150)),
            true,
            PaintBlend::Multiply,
        );
    }

    // Broken crystalline anime "Angel Ring" hair highlights (faceted diamond sheen!)
    let halo_arcs: &[&[(f32, f32, f32)]] = &[
        &[(-88.0, 108.0, 1.4), (-64.0, 122.0, 5.2), (-40.0, 128.0, 2.0)],
        &[(-26.0, 130.0, 2.2), (-6.0, 135.0, 5.8), (12.0, 133.0, 2.4)],
        &[(26.0, 130.0, 2.0), (52.0, 124.0, 5.2), (80.0, 112.0, 1.5)],
    ];
    for seg in halo_arcs {
        let pts: Vec<(Vec2, f32)> = seg.iter().map(|&(x, y, r)| (w2c(x, y), r)).collect();
        let rib = sample_smooth_ribbon(&pts, 6);
        bangs_cv.tapered_ribbon_ex(
            &rib,
            2.8,
            Some(&Brush::Solid(Color::from_rgba8(226, 224, 255, 140))),
            None,
            true,
            PaintBlend::Screen,
        );
        let thin_pts: Vec<(Vec2, f32)> = seg
            .iter()
            .map(|&(x, y, r)| (w2c(x, y + 3.5), (r * 0.36).max(0.8)))
            .collect();
        let thin_rib = sample_smooth_ribbon(&thin_pts, 6);
        bangs_cv.tapered_ribbon_ex(
            &thin_rib,
            0.9,
            Some(&Brush::Solid(Color::from_rgba8(255, 252, 255, 215))),
            None,
            true,
            PaintBlend::Screen,
        );
    }

    // Refined Golden Starlight Hairpin on right temple (twin gold bars + sparkling ice-cyan star gem!)
    let gold_pin = Brush::LinearGradient {
        a: w2c(58.0, 114.0),
        b: w2c(88.0, 90.0),
        c0: Color::from_rgba8(255, 240, 182, 255),
        c1: Color::from_rgba8(210, 162, 68, 255),
    };
    let pin_ink = Stroke::new(1.1, Color::from_rgba8(116, 76, 36, 235));
    bangs_cv.rounded_box(w2c(74.0, 102.0), Vec2::new(18.0, 2.9), 1.5, 0.36, Some(&gold_pin), Some(pin_ink));
    bangs_cv.rounded_box(w2c(72.0, 92.0), Vec2::new(15.0, 2.5), 1.3, 0.44, Some(&gold_pin), Some(pin_ink));
    bangs_cv.star4(
        w2c(66.0, 104.0),
        9.5,
        9.5,
        0.26,
        Color::from_rgba8(180, 248, 255, 255),
        4.0,
    );
    bangs_cv.star4(
        w2c(66.0, 104.0),
        5.0,
        5.0,
        0.25,
        Color::from_rgba8(255, 255, 255, 255),
        1.5,
    );

    // ========================================================================
    // 16. Graceful Playful Twin Ahoge (Spring Physics, Anchored Cleanly on Crown!)
    // ========================================================================
    let mut ahoge_cv = VectorCanvas::new(CANVAS, CANVAS);
    let ahoge_main = BezierPath::new()
        .move_to(w2c(-6.0, 192.0))
        .cubic_to(w2c(16.0, 240.0), w2c(58.0, 254.0), w2c(82.0, 226.0), 16)
        .cubic_to(w2c(52.0, 240.0), w2c(22.0, 224.0), w2c(8.0, 190.0), 16)
        .close();
    ahoge_cv.polygon(&ahoge_main, 0.0, Some(&bangs_grad), Some(Stroke::new(1.5, hair_ink())), false);
    let ahoge_sub = BezierPath::new()
        .move_to(w2c(-4.0, 194.0))
        .cubic_to(w2c(-18.0, 224.0), w2c(-38.0, 232.0), w2c(-46.0, 216.0), 12)
        .cubic_to(w2c(-30.0, 222.0), w2c(-14.0, 212.0), w2c(2.0, 192.0), 12)
        .close();
    ahoge_cv.polygon(&ahoge_sub, 0.0, Some(&bangs_grad), Some(Stroke::new(1.3, hair_ink())), false);

    vec![
        make_layer("hair_back", hair_back_cv),
        make_layer("shoulders", shoulders_cv),
        make_layer("face", face_cv),
        make_layer("sclera_l", sclera_l_cv),
        make_layer("sclera_r", sclera_r_cv),
        make_layer("iris_l", iris_l_cv),
        make_layer("iris_r", iris_r_cv),
        make_layer("eyelid_l", eyelid_l_cv),
        make_layer("eyelid_r", eyelid_r_cv),
        make_layer("brow_left", brow_l_cv),
        make_layer("brow_right", brow_r_cv),
        make_layer("mouth", mouth_cv),
        make_layer("side_hair_l", side_hair_l),
        make_layer("side_hair_r", side_hair_r),
        make_layer("bangs", bangs_cv),
        make_layer("ahoge", ahoge_cv),
    ]
}

/// Compute synchronized eye `blink` and `happy_squint` BlendShapes.
/// - `is_eyelid = true`: keeps lush dark closed eyelash thickness (`0.34x`) for a crisp serene closed-eye curve.
/// - `is_mask = true`: collapses clipping stencil completely (`0.01x`) so zero iris leaks during blink!
fn compute_eye_blink_shapes(
    verts: &[Vec2],
    eye_center: Vec2,
    is_eyelid: bool,
    is_mask: bool,
) -> Vec<BlendShape> {
    let mut blink_deltas = Vec::with_capacity(verts.len());
    let mut happy_deltas = Vec::with_capacity(verts.len());
    let closed_y = eye_center.y - 3.5;
    let blink_scale = if is_mask {
        0.01
    } else if is_eyelid {
        0.34
    } else {
        0.09
    };

    for &v in verts {
        let dx = ((v.x - eye_center.x) / 32.0).clamp(-1.3, 1.3);
        let dy = v.y - eye_center.y;
        // Serene downward-curved closed lash arch (zero iris bleed, crisp dark lash line!)
        let arch = -(1.0 - dx * dx).max(0.0) * 4.4;
        let target_y = if is_eyelid {
            // Pull upper lash arch gently down to closed_y while preserving crisp lash thickness
            closed_y + arch + (dy - 14.0) * blink_scale + 1.5
        } else {
            closed_y + arch + dy * blink_scale
        };
        blink_deltas.push(Vec2::new(0.0, target_y - v.y));

        // Cheerful upward crescent smile squint (lower lid rises joyfully, upper lash arches bright!)
        let smile_arch = (1.0 - dx * dx).max(0.0) * 6.5;
        let happy_dy = if is_eyelid {
            smile_arch * 0.52 - 1.2
        } else if dy < 0.0 {
            -dy * 0.58 + smile_arch * 0.72
        } else {
            smile_arch * 0.32 - dy * 0.04
        };
        happy_deltas.push(Vec2::new(0.0, happy_dy));
    }
    vec![
        BlendShape {
            name: "blink".into(),
            deltas: blink_deltas,
        },
        BlendShape {
            name: "happy_squint".into(),
            deltas: happy_deltas,
        },
    ]
}

/// Attach `blink` & `happy_squint` to a mesh slot (`sclera_*` or `eyelid_*`).
fn attach_eye_mesh_shapes(skel: &mut SkeletonData, slot_name: &str, eye_center: Vec2, is_eyelid: bool) {
    let Some(Attachment::Mesh(mesh)) = skel.default_skin.get_mut(slot_name, slot_name) else {
        return;
    };
    mesh.blendshapes = compute_eye_blink_shapes(&mesh.vertices, eye_center, is_eyelid, false);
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

        // "A" (Ah): cheerful open vowel
        let a_dy = if dy < 0.0 { dy * 1.15 - 5.5 } else { dy * 0.25 + 1.2 };
        deltas_a.push(Vec2::new(dx * 0.10, a_dy));

        // "I" (Ee): wide bright smile vowel
        deltas_i.push(Vec2::new(dx * 0.38, -dy * 0.28));

        // "U" (Oo): dainty pursed vowel
        deltas_u.push(Vec2::new(-dx * 0.44, dy * 0.14 - 1.2));

        // "E" (Eh): moderately open wide vowel
        let e_dy = if dy < 0.0 { dy * 0.65 - 2.6 } else { dy * 0.22 + 0.7 };
        deltas_e.push(Vec2::new(dx * 0.26, e_dy));

        // "O" (Oh): cute round open vowel
        let o_dy = if dy < 0.0 { dy * 0.85 - 3.6 } else { dy * 0.45 + 1.4 };
        deltas_o.push(Vec2::new(-dx * 0.34, o_dy));

        // Sweet curved anime smile
        let corner_lift = (dx.abs() / 16.0).powi(2) * 6.5;
        deltas_smile.push(Vec2::new(dx * 0.28, corner_lift - dy * 0.22));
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

/// Build Showcase 3: Lumina Portrait (Commercial Live2D-class anime portrait with real Clipping masks!).
pub fn build_lumina_portrait() -> ShowcaseAsset {
    let layers = synthesize_lumina_layers();
    let atlas = pack_showcase_atlas("lumina_portrait", &layers);

    let mut skel = SkeletonData::new("lumina_portrait");
    skel.width = CANVAS as f32;
    skel.height = CANVAS as f32;
    skel.fps = 60.0;

    let root = skel.add_bone(BoneData::new("root", None).with_pos(0.0, -230.0));
    let body = skel.add_bone(
        BoneData::new("body", Some(root))
            .with_pos(0.0, 90.0) // world (0, -140)
            .with_length(82.0)
            .with_rotation(90.0),
    );
    let head = skel.add_bone(
        BoneData::new("head", Some(body))
            .with_pos(82.0, 0.0) // world (0, -58) neck pivot
            .with_length(168.0)
            .with_rotation(0.0),
    );
    // 2.5D parallax face-features & bangs rig children
    // Head points +Y (world rot = +90°), so local +X = world +Y (up), local +Y = world -X (left)
    let features = skel.add_bone(BoneData::new("features", Some(head)).with_pos(80.0, 0.0));
    let iris_l_b = skel.add_bone(BoneData::new("iris_l", Some(features)).with_pos(0.0, 41.0));
    let iris_r_b = skel.add_bone(BoneData::new("iris_r", Some(features)).with_pos(0.0, -41.0));
    let bangs_b = skel.add_bone(BoneData::new("bangs_rig", Some(head)).with_pos(170.0, 0.0));
    let brow_l_b = skel.add_bone(BoneData::new("brow_l", Some(features)).with_pos(38.0, 42.0));
    let brow_r_b = skel.add_bone(BoneData::new("brow_r", Some(features)).with_pos(38.0, -42.0));

    // Back hair physics bones (left & right cascading curtain)
    let bh_l0 = skel.add_bone(
        BoneData::new("bh_l0", Some(head))
            .with_pos(118.0, 108.0) // world (-108, 60)
            .with_length(138.0)
            .with_rotation(184.0),
    );
    let bh_l1 = skel.add_bone(
        BoneData::new("bh_l1", Some(bh_l0))
            .with_pos(138.0, 0.0)
            .with_length(142.0),
    );
    let bh_r0 = skel.add_bone(
        BoneData::new("bh_r0", Some(head))
            .with_pos(118.0, -108.0) // world (108, 60)
            .with_length(138.0)
            .with_rotation(176.0),
    );
    let bh_r1 = skel.add_bone(
        BoneData::new("bh_r1", Some(bh_r0))
            .with_pos(138.0, 0.0)
            .with_length(142.0),
    );

    // Cheek framing S-curved side-hair chains (3 bones each, Verlet physics!)
    let sh_l0 = skel.add_bone(
        BoneData::new("sh_l0", Some(head))
            .with_pos(196.0, 96.0) // world (-96, 138)
            .with_length(112.0)
            .with_rotation(172.0),
    );
    let sh_l1 = skel.add_bone(
        BoneData::new("sh_l1", Some(sh_l0))
            .with_pos(112.0, 0.0)
            .with_length(112.0)
            .with_rotation(12.0),
    );
    let sh_l2 = skel.add_bone(
        BoneData::new("sh_l2", Some(sh_l1))
            .with_pos(112.0, 0.0)
            .with_length(110.0)
            .with_rotation(6.0),
    );

    let sh_r0 = skel.add_bone(
        BoneData::new("sh_r0", Some(head))
            .with_pos(196.0, -96.0) // world (96, 138)
            .with_length(112.0)
            .with_rotation(-172.0),
    );
    let sh_r1 = skel.add_bone(
        BoneData::new("sh_r1", Some(sh_r0))
            .with_pos(112.0, 0.0)
            .with_length(112.0)
            .with_rotation(-12.0),
    );
    let sh_r2 = skel.add_bone(
        BoneData::new("sh_r2", Some(sh_r1))
            .with_pos(112.0, 0.0)
            .with_length(110.0)
            .with_rotation(-6.0),
    );

    // Springy playful twin ahoge on crown!
    let ahoge0 = skel.add_bone(
        BoneData::new("ahoge0", Some(head))
            .with_pos(250.0, 0.0) // world (0, 192)
            .with_length(44.0)
            .with_rotation(-36.0),
    );
    let ahoge1 = skel.add_bone(
        BoneData::new("ahoge1", Some(ahoge0))
            .with_pos(44.0, 0.0)
            .with_length(42.0)
            .with_rotation(-34.0),
    );

    skel.compute_bind_poses();

    let cw = CANVAS as f32;
    let ch = CANVAS as f32;
    let layer_by = |n: &str| layers.iter().find(|l| l.name == n).unwrap_or(&layers[0]);

    // Draw order: back hair -> uniform -> face -> [L eye: sclera -> MASK -> iris -> eyelid]
    // -> [R eye: sclera -> MASK -> iris -> eyelid] -> brows -> mouth -> side locks -> bangs -> ahoge!
    attach_cdt_layer(&mut skel, &atlas, layer_by("hair_back"), cw, ch, "hair_back", head, &[head, bh_l0, bh_l1, bh_r0, bh_r1], SkinningMode::Dqs, BlendMode::Normal, 24.0);
    attach_cdt_layer(&mut skel, &atlas, layer_by("shoulders"), cw, ch, "shoulders", body, &[body], SkinningMode::Dqs, BlendMode::Normal, 22.0);
    attach_cdt_layer(&mut skel, &atlas, layer_by("face"), cw, ch, "face", head, &[head], SkinningMode::Dqs, BlendMode::Normal, 20.0);

    // Left eye assembly with true polygon Clipping mask!
    let eye_l_pos = Vec2::new(-41.0, 22.0);
    attach_cdt_layer(&mut skel, &atlas, layer_by("sclera_l"), cw, ch, "sclera_l", features, &[features], SkinningMode::Dqs, BlendMode::Normal, 10.0);
    {
        skel.add_slot(SlotData::new("eye_mask_l", features));
        let verts = eye_almond_world(eye_l_pos, true);
        let shapes = compute_eye_blink_shapes(&verts, eye_l_pos, false, true);
        let mut clip = ClippingAttachment {
            name: "eye_mask_l".into(),
            end_slot: "iris_l".into(),
            vertices: verts,
            weights: Vec::new(),
            blendshapes: shapes,
        };
        bind_clipping_to_bone(&skel, &mut clip, features);
        skel.default_skin.insert("eye_mask_l", Attachment::Clipping(clip));
    }
    attach_cdt_layer(&mut skel, &atlas, layer_by("iris_l"), cw, ch, "iris_l", iris_l_b, &[iris_l_b], SkinningMode::Dqs, BlendMode::Normal, 12.0);
    attach_cdt_layer(&mut skel, &atlas, layer_by("eyelid_l"), cw, ch, "eyelid_l", features, &[features], SkinningMode::Dqs, BlendMode::Normal, 10.0);

    // Right eye assembly with true polygon Clipping mask!
    let eye_r_pos = Vec2::new(41.0, 22.0);
    attach_cdt_layer(&mut skel, &atlas, layer_by("sclera_r"), cw, ch, "sclera_r", features, &[features], SkinningMode::Dqs, BlendMode::Normal, 10.0);
    {
        skel.add_slot(SlotData::new("eye_mask_r", features));
        let verts = eye_almond_world(eye_r_pos, false);
        let shapes = compute_eye_blink_shapes(&verts, eye_r_pos, false, true);
        let mut clip = ClippingAttachment {
            name: "eye_mask_r".into(),
            end_slot: "iris_r".into(),
            vertices: verts,
            weights: Vec::new(),
            blendshapes: shapes,
        };
        bind_clipping_to_bone(&skel, &mut clip, features);
        skel.default_skin.insert("eye_mask_r", Attachment::Clipping(clip));
    }
    attach_cdt_layer(&mut skel, &atlas, layer_by("iris_r"), cw, ch, "iris_r", iris_r_b, &[iris_r_b], SkinningMode::Dqs, BlendMode::Normal, 12.0);
    attach_cdt_layer(&mut skel, &atlas, layer_by("eyelid_r"), cw, ch, "eyelid_r", features, &[features], SkinningMode::Dqs, BlendMode::Normal, 10.0);

    // Brows, mouth, framing cheek locks, bangs, and ahoge
    attach_cdt_layer(&mut skel, &atlas, layer_by("brow_left"), cw, ch, "brow_left", brow_l_b, &[brow_l_b], SkinningMode::Dqs, BlendMode::Normal, 12.0);
    attach_cdt_layer(&mut skel, &atlas, layer_by("brow_right"), cw, ch, "brow_right", brow_r_b, &[brow_r_b], SkinningMode::Dqs, BlendMode::Normal, 12.0);
    attach_cdt_layer(&mut skel, &atlas, layer_by("mouth"), cw, ch, "mouth", features, &[features], SkinningMode::Dqs, BlendMode::Normal, 8.0);
    attach_cdt_layer(&mut skel, &atlas, layer_by("side_hair_l"), cw, ch, "side_hair_l", sh_l0, &[sh_l0, sh_l1, sh_l2], SkinningMode::Dqs, BlendMode::Normal, 18.0);
    attach_cdt_layer(&mut skel, &atlas, layer_by("side_hair_r"), cw, ch, "side_hair_r", sh_r0, &[sh_r0, sh_r1, sh_r2], SkinningMode::Dqs, BlendMode::Normal, 18.0);
    attach_cdt_layer(&mut skel, &atlas, layer_by("bangs"), cw, ch, "bangs", bangs_b, &[bangs_b], SkinningMode::Dqs, BlendMode::Normal, 18.0);
    attach_cdt_layer(&mut skel, &atlas, layer_by("ahoge"), cw, ch, "ahoge", ahoge0, &[ahoge0, ahoge1], SkinningMode::Dqs, BlendMode::Normal, 14.0);

    // Synchronized eye blink & happy squint BlendShapes on sclera + eyelids (masks already attached!)
    attach_eye_mesh_shapes(&mut skel, "sclera_l", eye_l_pos, false);
    attach_eye_mesh_shapes(&mut skel, "eyelid_l", eye_l_pos, true);
    attach_eye_mesh_shapes(&mut skel, "sclera_r", eye_r_pos, false);
    attach_eye_mesh_shapes(&mut skel, "eyelid_r", eye_r_pos, true);
    attach_mouth_blendshapes(&mut skel, Vec2::new(0.0, -34.0));

    // Secondary Physics: gentle silky hair sway (Verlet) + springy bouncing ahoge (Spring)!
    let make_hair_chain = |name: &str, bones: Vec<usize>, stiff: f32, gust: f32| -> PhysicsChainData {
        let mut p = PhysicsChainData::new(name, bones);
        p.solver = PhysicsSolver::Verlet;
        p.inertia = 0.85;
        p.stiffness = stiff;
        p.damping = 0.22;
        p.gravity = 260.0;
        p.wind_x = 0.0;
        p.wind_gust = gust;
        p.wind_freq = 0.8;
        p.max_angle_deg = 20.0;
        p
    };
    let mut ahoge_phys = PhysicsChainData::new("ahoge_spring", vec![ahoge0, ahoge1]);
    ahoge_phys.solver = PhysicsSolver::Spring;
    ahoge_phys.inertia = 0.90;
    ahoge_phys.stiffness = 28.0;
    ahoge_phys.damping = 0.16;
    ahoge_phys.gravity = 38.0;
    ahoge_phys.wind_gust = 48.0;
    ahoge_phys.wind_freq = 1.2;
    ahoge_phys.max_angle_deg = 30.0;

    // Soft cheek/jaw collision capsule keeps flowing side hair draping naturally outside face!
    let mut side_l = make_hair_chain("side_hair_l_flow", vec![sh_l0, sh_l1, sh_l2], 16.0, 50.0);
    let mut side_r = make_hair_chain("side_hair_r_flow", vec![sh_r0, sh_r1, sh_r2], 16.0, 50.0);
    let face_capsule = CollisionCapsule::new(head, Vec2::new(30.0, 0.0), Vec2::new(115.0, 0.0), 68.0);
    side_l.colliders.push(face_capsule);
    side_r.colliders.push(face_capsule);

    let physics_chains = vec![
        side_l,
        side_r,
        make_hair_chain("back_hair_l_flow", vec![bh_l0, bh_l1], 24.0, 32.0),
        make_hair_chain("back_hair_r_flow", vec![bh_r0, bh_r1], 24.0, 32.0),
        ahoge_phys,
    ];

    // ========================================================================
    // Animation 1: `express` (2.0s Live2D showcase: glance -> blink -> speak A/O -> radiant smile)
    // ========================================================================
    let mut express = AnimationClip::new("express", 2.0, true);

    // Gentle breathing
    express.add_translate(
        body,
        vec![
            Vec2Keyframe::new(0.0, 0.0, 0.0, Curve::EASE_IN_OUT),
            Vec2Keyframe::new(1.0, 0.0, 6.0, Curve::EASE_IN_OUT),
            Vec2Keyframe::new(2.0, 0.0, 0.0, Curve::Linear),
        ],
    );

    // Graceful Live2D head tilt
    express.add_rotate(
        head,
        vec![
            ScalarKeyframe::new(0.0, 0.0, Curve::EASE_IN_OUT),
            ScalarKeyframe::new(0.5, -7.5, Curve::EASE_IN_OUT),
            ScalarKeyframe::new(1.1, 2.5, Curve::EASE_IN_OUT),
            ScalarKeyframe::new(1.55, 8.0, Curve::EASE_IN_OUT),
            ScalarKeyframe::new(2.0, 0.0, Curve::Linear),
        ],
    );

    // 2.5D head-turn parallax on face features & bangs
    express.add_translate(
        features,
        vec![
            Vec2Keyframe::new(0.0, 0.0, 0.0, Curve::EASE_IN_OUT),
            Vec2Keyframe::new(0.5, -2.5, -7.0, Curve::EASE_IN_OUT),
            Vec2Keyframe::new(1.1, 3.0, 2.5, Curve::EASE_IN_OUT),
            Vec2Keyframe::new(1.55, 2.0, 7.5, Curve::EASE_IN_OUT),
            Vec2Keyframe::new(2.0, 0.0, 0.0, Curve::Linear),
        ],
    );
    express.add_translate(
        bangs_b,
        vec![
            Vec2Keyframe::new(0.0, 0.0, 0.0, Curve::EASE_IN_OUT),
            Vec2Keyframe::new(0.5, -3.0, -9.5, Curve::EASE_IN_OUT),
            Vec2Keyframe::new(1.1, 3.5, 3.0, Curve::EASE_IN_OUT),
            Vec2Keyframe::new(1.55, 2.5, 10.0, Curve::EASE_IN_OUT),
            Vec2Keyframe::new(2.0, 0.0, 0.0, Curve::Linear),
        ],
    );

    // True distortion-free Iris bone gaze sweep inside the Clipping masks!
    // (head/features local +X = world +Y up, local +Y = world -X left)
    for &iris_b in &[iris_l_b, iris_r_b] {
        express.add_translate(
            iris_b,
            vec![
                Vec2Keyframe::new(0.0, 0.0, 0.0, Curve::EASE_IN_OUT),
                Vec2Keyframe::new(0.25, 1.5, -7.0, Curve::EASE_IN_OUT), // glance viewer-right & up
                Vec2Keyframe::new(0.85, 3.2, 6.5, Curve::EASE_IN_OUT),  // glance viewer-left & up
                Vec2Keyframe::new(1.52, 3.5, -1.5, Curve::EASE_IN_OUT), // lift brightly on happy smile!
                Vec2Keyframe::new(2.0, 0.0, 0.0, Curve::Linear),
            ],
        );
    }

    // Expressive eyebrows
    for &(brow, sign) in &[(brow_l_b, 1.0f32), (brow_r_b, -1.0f32)] {
        express.add_translate(
            brow,
            vec![
                Vec2Keyframe::new(0.0, 0.0, 0.0, Curve::EASE_IN_OUT),
                Vec2Keyframe::new(0.48, -5.5, 0.0, Curve::EASE_IN_OUT),
                Vec2Keyframe::new(0.95, 6.5, 0.0, Curve::EASE_IN_OUT),
                Vec2Keyframe::new(1.52, 4.5, 0.0, Curve::EASE_IN_OUT),
                Vec2Keyframe::new(2.0, 0.0, 0.0, Curve::Linear),
            ],
        );
        express.add_rotate(
            brow,
            vec![
                ScalarKeyframe::new(0.0, 0.0, Curve::EASE_IN_OUT),
                ScalarKeyframe::new(0.95, sign * -6.5, Curve::EASE_IN_OUT),
                ScalarKeyframe::new(1.52, sign * 5.5, Curve::EASE_IN_OUT),
                ScalarKeyframe::new(2.0, 0.0, Curve::Linear),
            ],
        );
    }

    // Synchronized Blink & Happy Squint across sclera, Clipping mask, AND eyelids!
    for eye_part in &[
        "sclera_l",
        "eye_mask_l",
        "eyelid_l",
        "sclera_r",
        "eye_mask_r",
        "eyelid_r",
    ] {
        express.add_blendshape(
            *eye_part,
            *eye_part,
            "blink",
            vec![
                ScalarKeyframe::new(0.0, 0.0, Curve::Linear),
                ScalarKeyframe::new(0.32, 0.0, Curve::EASE_IN),
                ScalarKeyframe::new(0.50, 0.98, Curve::EASE_OUT),
                ScalarKeyframe::new(0.68, 0.0, Curve::Linear),
                ScalarKeyframe::new(2.0, 0.0, Curve::Linear),
            ],
        );
        express.add_blendshape(
            *eye_part,
            *eye_part,
            "happy_squint",
            vec![
                ScalarKeyframe::new(0.0, 0.0, Curve::Linear),
                ScalarKeyframe::new(1.22, 0.0, Curve::EASE_IN_OUT),
                ScalarKeyframe::new(1.52, 0.85, Curve::EASE_IN_OUT),
                ScalarKeyframe::new(1.86, 0.0, Curve::Linear),
                ScalarKeyframe::new(2.0, 0.0, Curve::Linear),
            ],
        );
    }

    // Lip-Sync & Micro-Expressions: "Ah" -> "Oh" -> Joyful Smile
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
            ScalarKeyframe::new(1.15, 0.95, Curve::EASE_IN_OUT),
            ScalarKeyframe::new(1.34, 0.0, Curve::Linear),
            ScalarKeyframe::new(2.0, 0.0, Curve::Linear),
        ],
    );
    express.add_blendshape(
        "mouth",
        "mouth",
        "mouth_smile",
        vec![
            ScalarKeyframe::new(0.0, 0.25, Curve::Linear),
            ScalarKeyframe::new(1.25, 0.12, Curve::EASE_IN_OUT),
            ScalarKeyframe::new(1.52, 1.0, Curve::EASE_IN_OUT),
            ScalarKeyframe::new(1.85, 0.25, Curve::Linear),
            ScalarKeyframe::new(2.0, 0.25, Curve::Linear),
        ],
    );

    // ========================================================================
    // Animation 2: `lipsync_aiueo` (2.0s 5-vowel dialogue A -> I -> U -> E -> O + gaze + blink)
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
    for &iris_b in &[iris_l_b, iris_r_b] {
        aiueo.add_translate(
            iris_b,
            vec![
                Vec2Keyframe::new(0.0, 0.0, 6.0, Curve::EASE_IN_OUT),
                Vec2Keyframe::new(1.0, 0.0, -6.5, Curve::EASE_IN_OUT),
                Vec2Keyframe::new(2.0, 0.0, 6.0, Curve::Linear),
            ],
        );
    }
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
    for eye_part in &[
        "sclera_l",
        "eye_mask_l",
        "eyelid_l",
        "sclera_r",
        "eye_mask_r",
        "eyelid_r",
    ] {
        aiueo.add_blendshape(
            *eye_part,
            *eye_part,
            "blink",
            vec![
                ScalarKeyframe::new(0.0, 0.0, Curve::Linear),
                ScalarKeyframe::new(1.02, 0.0, Curve::EASE_IN),
                ScalarKeyframe::new(1.17, 0.98, Curve::EASE_OUT),
                ScalarKeyframe::new(1.32, 0.0, Curve::Linear),
                ScalarKeyframe::new(2.0, 0.0, Curve::Linear),
            ],
        );
    }

    skel.param_rig = crate::param_rig::ParamRig::standard_live2d_preset(
        "head",
        "body",
        &["iris_l", "iris_r"],
        Some("face"),
    );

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
        default_camera_center: Vec2::new(0.0, 12.0),
        default_zoom: 1.08,
        default_ground_shadow: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::eval::evaluate_rig;
    use crate::spine_io::{export_spine_json_value, validate_spine_json};
    use crate::spine_skel::{export_spine_skel, import_spine_skel};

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
        assert_eq!(val.mesh_count, 16);
        assert!(json.contains("\"deform\""), "Spine JSON must contain baked deform timelines");
        assert!(json.contains("\"clipping\""), "Spine JSON must export real eye Clipping masks");

        let skel_bytes = export_spine_skel(&asset.rig);
        let rt = import_spine_skel(&skel_bytes, "lumina_rt").expect("valid .skel round-trip");
        assert_eq!(rt.skeleton.slots.len(), asset.rig.skeleton.slots.len());
    }
}
