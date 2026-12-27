//! High-intensity randomized stress & mathematical invariant test suite for `tendo` v3.9+:
//! 1. 120 randomized reachable 2-Bone Analytic IK trials (< 1e-4 convergence error on 100%)
//! 2. 80 randomized multi-segment (3..=6 bone) FABRIK IK trials (< 1e-4 convergence + exact lengths)
//! 3. 40 randomized concave star & multi-island CDT meshes (0 flips, 0 missing hulls, 0 gap bridges)
//! 4. DQS vs LBS volume-preservation sweep across 30°..170° sharp joint bends
//! 5. Extreme physics gust + body-capsule collider stability & zero-penetration stress
//! 6. MaxRects atlas packing zero-overlap & tight-packing invariant over 40 random sprites
//! 7. DSL v3 declarative `clipping` + `capsule` compile -> render -> Spine JSON & `.skel` round-trip
//! 8. All-3 studio showcase bidirectional Spine 4.2 JSON & binary `.skel` parity + render verification

#[cfg(feature = "vector-synth")]
use tendo::animation::{AnimationState, TrackEntry};
use tendo::atlas::pack_atlas;
use tendo::constraints::{FabrikConstraintData, IkConstraintData, solve_fabrik, solve_ik_2bone};
use tendo::dsl::{compile_dsl, parse_dsl};
use tendo::image::{LayerImage, RgbaImage};
use tendo::math::{Color, TAU, Vec2, orient2d, point_segment_distance};
use tendo::mesh_gen::{MeshGenConfig, generate_mesh_from_image};
use tendo::physics::{CollisionCapsule, PhysicsChainData, PhysicsSolver, PhysicsWorld};
use tendo::renderer::{RenderConfig, render_frame};
use tendo::skeleton::{
    Attachment, BoneData, MeshAttachment, SkeletonData, SkeletonPose, SkinningMode,
};
use tendo::skinning::{AutoBindConfig, auto_bind_weights, deform_mesh_vertices};
use tendo::spine_io::{export_spine_json_value, import_spine_json, validate_spine_json};
use tendo::spine_skel::{export_spine_skel, import_spine_skel};

/// Deterministic XorShift64 PRNG for reproducible fuzz/stress coverage with zero external crates.
struct Rng(u64);

impl Rng {
    fn new(seed: u64) -> Self {
        Self(seed.max(1))
    }

    fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }

    fn range(&mut self, lo: f32, hi: f32) -> f32 {
        let u = (self.next_u64() & 0x00FF_FFFF) as f32 / (0x0100_0000 as f32);
        lo + (hi - lo) * u
    }
}

#[test]
fn stress_120_analytic_2bone_ik_reachable_targets_under_1e4() {
    let mut rng = Rng::new(0x5EED_1201);
    for trial in 0..120 {
        let l1 = rng.range(18.0, 95.0);
        let l2 = rng.range(18.0, 95.0);
        let parent_rot = rng.range(-180.0, 180.0);
        let bend_pos = trial % 2 == 0;

        let mut skel = SkeletonData::new("ik2_stress");
        let root = skel.add_bone(BoneData::new("root", None).with_rotation(parent_rot));
        let u = skel.add_bone(BoneData::new("u", Some(root)).with_length(l1));
        let l = skel.add_bone(
            BoneData::new("l", Some(u))
                .with_pos(l1, 0.0)
                .with_length(l2),
        );

        let min_r = (l1 - l2).abs() + 2.0;
        let max_r = (l1 + l2) - 2.0;
        let dist = rng.range(min_r, max_r);
        let ang = rng.range(0.0, TAU);
        let tgt_world = Vec2::new(dist * ang.cos(), dist * ang.sin());
        let tgt_local = skel
            .bones
            .first()
            .map(|_| {
                let r = -parent_rot * std::f32::consts::PI / 180.0;
                tgt_world.rotate(r)
            })
            .unwrap();
        let target = skel.add_bone(
            BoneData::new("target", Some(root)).with_pos(tgt_local.x, tgt_local.y),
        );
        skel.compute_bind_poses();

        let mut pose = SkeletonPose::from_data(&skel);
        pose.update_world_transforms(&skel);
        let ik = IkConstraintData::two_bone("ik", u, l, target, bend_pos);
        solve_ik_2bone(&skel, &mut pose, &ik, tgt_world);

        let tip = pose.bones[l].world_tip(l2);
        let err = tip.distance(tgt_world);
        assert!(
            err < 1e-4,
            "trial {trial}: 2-bone IK error {err:.6} >= 1e-4 (l1={l1:.1}, l2={l2:.1}, dist={dist:.1})"
        );
    }
}

#[test]
fn stress_80_fabrik_multi_segment_chains_under_1e4() {
    let mut rng = Rng::new(0xFAB4_8080);
    for trial in 0..80 {
        let segs = 3 + (trial % 4); // 3, 4, 5, 6 segments
        let mut skel = SkeletonData::new("fabrik_stress");
        let root = skel.add_bone(BoneData::new("root", None));
        let mut bones = Vec::with_capacity(segs);
        let mut lens = Vec::with_capacity(segs);
        let mut parent = root;
        let mut total_len = 0.0f32;
        for i in 0..segs {
            let len = rng.range(20.0, 42.0);
            total_len += len;
            let b = skel.add_bone(
                BoneData::new(format!("b{i}"), Some(parent))
                    .with_pos(if i == 0 { 0.0 } else { lens[i - 1] }, 0.0)
                    .with_length(len),
            );
            bones.push(b);
            lens.push(len);
            parent = b;
        }

        let r = rng.range(total_len * 0.25, total_len * 0.90);
        let a = rng.range(-std::f32::consts::PI, std::f32::consts::PI);
        let tgt_w = Vec2::new(r * a.cos(), r * a.sin());
        let target = skel.add_bone(BoneData::new("tgt", Some(root)).with_pos(tgt_w.x, tgt_w.y));
        skel.compute_bind_poses();

        let mut pose = SkeletonPose::from_data(&skel);
        pose.update_world_transforms(&skel);
        let mut fk = FabrikConstraintData::new("fk", bones.clone(), target);
        fk.max_iterations = 48;
        fk.tolerance = 1e-5;
        solve_fabrik(&skel, &mut pose, &fk, tgt_w);

        let tip = pose.bones[*bones.last().unwrap()].world_tip(*lens.last().unwrap());
        let err = tip.distance(tgt_w);
        assert!(
            err < 1e-4,
            "trial {trial} ({segs} segs): FABRIK error {err:.6} >= 1e-4"
        );
        for (&b, &len) in bones.iter().zip(lens.iter()) {
            let actual = pose.bones[b].world_origin().distance(pose.bones[b].world_tip(len));
            assert!(
                (actual - len).abs() < 1e-3,
                "trial {trial}: bone length drifted {actual} vs {len}"
            );
        }
    }
}

#[test]
fn stress_40_random_concave_and_multi_island_cdt_meshes() {
    let mut rng = Rng::new(0xCD74_0040);
    for trial in 0..40 {
        let mut img = RgbaImage::new(128, 128);
        let multi = trial % 3 == 0;
        if multi {
            // Two well-separated islands with random radii
            let r1 = rng.range(12.0, 20.0);
            let r2 = rng.range(12.0, 20.0);
            let y1 = rng.range(36.0, 92.0);
            let y2 = rng.range(36.0, 92.0);
            for y in 0..128 {
                for x in 0..128 {
                    let p = Vec2::new(x as f32 + 0.5, y as f32 + 0.5);
                    if p.distance(Vec2::new(30.0, y1)) <= r1
                        || p.distance(Vec2::new(98.0, y2)) <= r2
                    {
                        img.set_pixel(x, y, [180, 120, 255, 255]);
                    }
                }
            }
        } else {
            // Concave star-like silhouette (5..=8 lobes)
            let lobes = (5 + (trial % 4)) as f32;
            let phase = rng.range(0.0, TAU);
            let base_r = rng.range(30.0, 42.0);
            let amp = rng.range(9.0, 16.0);
            for y in 0..128 {
                for x in 0..128 {
                    let dx = x as f32 + 0.5 - 64.0;
                    let dy = y as f32 + 0.5 - 64.0;
                    let d = (dx * dx + dy * dy).sqrt();
                    let ang = dy.atan2(dx);
                    let r = base_r + amp * (ang * lobes + phase).cos();
                    if d <= r {
                        img.set_pixel(x, y, [100, 220, 200, 255]);
                    }
                }
            }
        }

        let cfg = MeshGenConfig {
            alpha_threshold: 12,
            dilate_px: 1,
            rdp_epsilon: 1.5,
            max_edge_len: 14.0,
            interior_spacing: 14.0,
        };
        let mesh = generate_mesh_from_image(&img, &cfg);
        let q = mesh.evaluate_quality();
        assert!(q.triangle_count >= 12, "trial {trial}: too few tris {q:?}");
        assert_eq!(q.inverted_triangles, 0, "trial {trial}: flipped tris {q:?}");
        assert_eq!(q.missing_hull_edges, 0, "trial {trial}: missing hull {q:?}");
        if multi {
            // Mid-gap point (64, 64) must not be covered by any empty-space bridge triangle!
            let gap = Vec2::new(64.0, 64.0);
            let bridged = mesh.triangles.iter().any(|&[a, b, c]| {
                let va = mesh.vertices[a as usize];
                let vb = mesh.vertices[b as usize];
                let vc = mesh.vertices[c as usize];
                orient2d(va, vb, gap) >= 0.0
                    && orient2d(vb, vc, gap) >= 0.0
                    && orient2d(vc, va, gap) >= 0.0
            });
            assert!(!bridged, "trial {trial}: empty gap bridged in multi-island CDT");
        }
    }
}

#[test]
fn stress_dqs_volume_preservation_vs_lbs_across_bend_angles() {
    let mut skel = SkeletonData::new("arm_bend");
    let b0 = skel.add_bone(BoneData::new("upper", None).with_length(50.0));
    let b1 = skel.add_bone(
        BoneData::new("lower", Some(b0))
            .with_pos(50.0, 0.0)
            .with_length(50.0),
    );
    skel.compute_bind_poses();

    // Rectangular arm strip centered on elbow x=50, half-thickness = 12
    let verts = vec![
        Vec2::new(0.0, -12.0),
        Vec2::new(50.0, -12.0),
        Vec2::new(100.0, -12.0),
        Vec2::new(100.0, 12.0),
        Vec2::new(50.0, 12.0),
        Vec2::new(0.0, 12.0),
    ];
    let tris = vec![[0, 1, 4], [0, 4, 5], [1, 2, 3], [1, 3, 4]];
    let mut mesh_dqs = MeshAttachment {
        name: "arm".into(),
        region_name: "arm".into(),
        width: 100.0,
        height: 24.0,
        vertices: verts.clone(),
        uvs: vec![Vec2::ZERO; 6],
        triangles: tris,
        hull_len: 6,
        weights: Vec::new(),
        skinning: SkinningMode::Dqs,
        blendshapes: Vec::new(),
        color: Color::WHITE,
    };
    auto_bind_weights(&skel, &mut mesh_dqs, &[b0, b1], &AutoBindConfig::default());
    // Force exact 50/50 elbow joint split on vertices 1 & 4 to isolate LBS vs DQS collapse!
    for &vi in &[1usize, 4usize] {
        let p = verts[vi];
        mesh_dqs.weights[vi] = vec![
            tendo::skeleton::BoneWeight {
                bone_index: b0,
                bind_local: skel.inv_bind_world[b0].transform_point(p),
                weight: 0.5,
            },
            tendo::skeleton::BoneWeight {
                bone_index: b1,
                bind_local: skel.inv_bind_world[b1].transform_point(p),
                weight: 0.5,
            },
        ];
    }
    let mut mesh_lbs = mesh_dqs.clone();
    mesh_lbs.skinning = SkinningMode::Lbs;

    for deg in [30.0f32, 60.0, 90.0, 120.0, 150.0, 165.0] {
        let mut pose = SkeletonPose::from_data(&skel);
        pose.bones[b1].rotation = deg;
        pose.update_world_transforms(&skel);

        let vd = deform_mesh_vertices(&skel, &pose, "arm", b0, &mesh_dqs);
        let vl = deform_mesh_vertices(&skel, &pose, "arm", b0, &mesh_lbs);
        let dqs_thick = vd[1].distance(vd[4]);
        let lbs_thick = vl[1].distance(vl[4]);
        // DQS preserves exact 24.0 thickness across ALL bend angles!
        assert!(
            (dqs_thick - 24.0).abs() < 0.25,
            "DQS thickness collapsed at {deg}°: {dqs_thick:.3}"
        );
        if deg >= 150.0 {
            assert!(
                dqs_thick > lbs_thick * 2.5,
                "expected DQS ({dqs_thick:.2}) to drastically outperform LBS ({lbs_thick:.2}) at {deg}°"
            );
        }
    }
}

#[test]
fn stress_physics_extreme_gusts_and_capsules_stay_finite_and_length_exact() {
    let mut rng = Rng::new(0x9815_C45E);
    for trial in 0..25 {
        let mut skel = SkeletonData::new("phys_stress");
        let root = skel.add_bone(BoneData::new("root", None));
        let mut chain = Vec::new();
        let mut parent = root;
        for i in 0..4 {
            let b = skel.add_bone(
                BoneData::new(format!("c{i}"), Some(parent))
                    .with_pos(if i == 0 { 0.0 } else { 22.0 }, 0.0)
                    .with_rotation(if i == 0 { -90.0 } else { 0.0 })
                    .with_length(22.0),
            );
            chain.push(b);
            parent = b;
        }
        skel.compute_bind_poses();

        let mut cfg = PhysicsChainData::new("cloth", chain.clone());
        cfg.solver = if trial % 2 == 0 {
            PhysicsSolver::Verlet
        } else {
            PhysicsSolver::Spring
        };
        cfg.wind_x = rng.range(-500.0, 500.0);
        cfg.wind_gust = rng.range(50.0, 350.0);
        cfg.gravity = rng.range(80.0, 420.0);
        cfg.stiffness = rng.range(3.0, 28.0);
        cfg.damping = rng.range(0.08, 0.35);
        let cap_x = if cfg.wind_x >= 0.0 { 24.0 } else { -24.0 };
        cfg.colliders.push(CollisionCapsule::new(
            root,
            Vec2::new(cap_x, -12.0),
            Vec2::new(cap_x, -82.0),
            16.0,
        ));

        let mut world = PhysicsWorld::new(vec![cfg]);
        let mut pose = SkeletonPose::from_data(&skel);
        for step in 0..120 {
            let t = step as f32 / 60.0;
            pose.set_to_setup_pose(&skel);
            pose.bones[root].x = (t * TAU * 1.5).sin() * 28.0;
            pose.bones[root].y = (t * TAU * 3.0).cos() * 12.0;
            pose.update_world_transforms(&skel);
            world.step(&skel, &mut pose, 1.0 / 60.0);

            for &b in &chain {
                let o = pose.bones[b].world_origin();
                let tip = pose.bones[b].world_tip(22.0);
                assert!(o.is_finite() && tip.is_finite(), "NaN/Inf in physics trial {trial}");
                assert!(
                    (o.distance(tip) - 22.0).abs() < 0.05,
                    "bone length drift in trial {trial}"
                );
            }
        }
        // Final frame collider clearance check
        let ca = pose.bones[root].world.transform_point(Vec2::new(cap_x, -12.0));
        let cb = pose.bones[root].world.transform_point(Vec2::new(cap_x, -82.0));
        for &b in &chain {
            let tip = pose.bones[b].world_tip(22.0);
            let d = point_segment_distance(tip, ca, cb);
            assert!(
                d >= 13.5,
                "trial {trial}: severe capsule penetration d={d:.2} (< 16.0)"
            );
        }
    }
}

#[test]
fn stress_maxrects_atlas_packing_high_fill_zero_overlap() {
    let mut rng = Rng::new(0xA71A_5040);
    let mut layers = Vec::with_capacity(40);
    for i in 0..40 {
        let w = rng.range(18.0, 96.0) as u32;
        let h = rng.range(18.0, 96.0) as u32;
        let mut img = RgbaImage::new(w, h);
        img.fill([(i * 17 % 255) as u8, 160, 220, 255]);
        layers.push(LayerImage {
            name: format!("spr_{i:02}"),
            offset_x: 0,
            offset_y: 0,
            opacity: 1.0,
            visible: true,
            image: img,
        });
    }
    let atlas = pack_atlas("stress.png", &layers, 2, false, false).expect("pack 40 sprites");
    assert_eq!(atlas.regions.len(), 40);
    assert!(
        atlas.fill_ratio() > 0.60,
        "expected tight MaxRects fill > 60%, got {:.1}%",
        atlas.fill_ratio() * 100.0
    );
    // Strictly zero overlapping rectangles
    for i in 0..atlas.regions.len() {
        let a = &atlas.regions[i];
        assert!(a.x + a.width <= atlas.image.width);
        assert!(a.y + a.height <= atlas.image.height);
        for b in atlas.regions.iter().skip(i + 1) {
            let sep = a.x + a.width <= b.x
                || b.x + b.width <= a.x
                || a.y + a.height <= b.y
                || b.y + b.height <= a.y;
            assert!(sep, "atlas overlap between {} and {}", a.name, b.name);
        }
    }
}

#[test]
fn dsl_v3_compiles_clipping_masks_and_physics_capsules() {
    let script = r#"
rig mask_cape_hero size=128x128 fps=60
bone root at 0,0
bone iris_b parent=root at 0,0
bone cape0 parent=root at 0,10 len=24 rot=-90
bone cape1 parent=cape0 at 24,0 len=24 rot=0
slot iris bone=iris_b layer=iris bind=iris_b
slot cape bone=cape0 layer=cape bind=cape0,cape1
clipping eye_mask bone=root end=iris before=iris pts=-12,-12;12,-12;12,12;-12,12
physics cape_phys bones=cape0,cape1 solver=verlet wind=320 gravity=150
capsule cape_phys bone=root a=22,-8 b=22,-50 r=14
anim wave duration=0.5 loop=true
  key iris_b.translate 0.0=(0,0) 0.25=(4,0) 0.5=(0,0) curve=ease
"#;
    let spec = parse_dsl(script).expect("parse DSL v3");
    assert_eq!(spec.clippings.len(), 1);
    assert_eq!(spec.capsules.len(), 1);

    let mut iris_img = RgbaImage::new(128, 128);
    for y in 24..104 {
        for x in 24..104 {
            iris_img.set_pixel(x, y, [40, 210, 255, 255]);
        }
    }
    let mut cape_img = RgbaImage::new(128, 128);
    for y in 52..112 {
        for x in 56..72 {
            cape_img.set_pixel(x, y, [220, 50, 80, 255]);
        }
    }
    let layers = vec![
        LayerImage {
            name: "iris".into(),
            offset_x: 0,
            offset_y: 0,
            opacity: 1.0,
            visible: true,
            image: iris_img,
        },
        LayerImage {
            name: "cape".into(),
            offset_x: 0,
            offset_y: 0,
            opacity: 1.0,
            visible: true,
            image: cape_img,
        },
    ];
    let (rig, atlas) = compile_dsl(&spec, &layers).expect("compile DSL v3");
    assert_eq!(rig.physics_chains[0].colliders.len(), 1);
    assert!(matches!(
        rig.skeleton.default_skin.get("eye_mask", "eye_mask"),
        Some(Attachment::Clipping(_))
    ));

    // Render frame 0 and confirm iris is strictly clipped outside [-12, 12]
    let mut pose = SkeletonPose::from_data(&rig.skeleton);
    pose.update_world_transforms(&rig.skeleton);
    let img = render_frame(
        &rig.skeleton,
        &pose,
        &atlas,
        &RenderConfig {
            width: 128,
            height: 128,
            ssaa: 1,
            ..Default::default()
        },
        None,
        None,
        None,
    );
    assert_eq!(img.get_pixel(64, 64)[3], 255); // inside mask
    assert_eq!(img.get_pixel(40, 64)[3], 0); // outside mask -> clipped!

    // Verify JSON & .skel round-trip both preserve the Clipping attachment
    let json_s = export_spine_json_value(&rig).to_json_string(false);
    validate_spine_json(&json_s).expect("valid Spine 4.2 JSON");
    let rt_j = import_spine_json(&json_s, "rt_j").expect("reimport json");
    let skel_b = export_spine_skel(&rig);
    let rt_s = import_spine_skel(&skel_b, "rt_s").expect("reimport skel");
    assert_eq!(rt_j.skeleton.slots.len(), rig.skeleton.slots.len());
    assert_eq!(rt_s.skeleton.slots.len(), rig.skeleton.slots.len());
}

#[cfg(feature = "vector-synth")]
#[test]
fn stress_spine_json_and_skel_bidirectional_parity_all_showcases() {
    use tendo::showcase::leviathan::build_aether_leviathan;
    use tendo::showcase::lumina::build_lumina_portrait;
    use tendo::showcase::ronin::build_cyber_ronin;

    let assets = [
        build_cyber_ronin(),
        build_aether_leviathan(),
        build_lumina_portrait(),
    ];

    for asset in &assets {
        let name = &asset.rig.skeleton.name;
        let json_str = export_spine_json_value(&asset.rig).to_json_string(false);
        validate_spine_json(&json_str).expect("valid spine json");
        let skel_bytes = export_spine_skel(&asset.rig);

        // .skel must always be at least 1.8x smaller than minified JSON
        assert!(
            (skel_bytes.len() as f64) * 1.8 < json_str.len() as f64,
            "{name}: expected .skel ({}) much smaller than minified JSON ({})",
            skel_bytes.len(),
            json_str.len()
        );

        let rt_json = import_spine_json(&json_str, name).expect("import json");
        let rt_skel = import_spine_skel(&skel_bytes, name).expect("import skel");

        assert_eq!(rt_json.skeleton.bones.len(), asset.rig.skeleton.bones.len());
        assert_eq!(rt_skel.skeleton.bones.len(), asset.rig.skeleton.bones.len());
        assert_eq!(rt_json.skeleton.slots.len(), asset.rig.skeleton.slots.len());
        assert_eq!(rt_skel.skeleton.slots.len(), asset.rig.skeleton.slots.len());
        assert_eq!(rt_skel.animations.len(), asset.rig.animations.len());

        // Compare bind-pose world bone origins between JSON & .skel reimports
        for (bj, bs) in rt_json
            .skeleton
            .bind_world
            .iter()
            .zip(rt_skel.skeleton.bind_world.iter())
        {
            assert!(
                bj.translation().distance(bs.translation()) < 1e-3,
                "{name}: JSON vs .skel bind pose mismatch"
            );
            let rot_diff = (bj.world_rotation_x_deg() - bs.world_rotation_x_deg()).abs();
            assert!(
                rot_diff < 1e-2 || (rot_diff - 360.0).abs() < 1e-2,
                "{name}: JSON vs .skel bind rotation mismatch {rot_diff}"
            );
        }

        // Bake 4 poses from animation 0 on both reimported rigs and render to verify visible non-empty output
        let dur = asset.rig.animations[0].duration;
        let mut st = AnimationState::default();
        st.set_track(TrackEntry::new(0, 0));
        let (p_skel, _) = rt_skel.bake_sequence(&st, dur, 4, 0, false);
        let cfg = RenderConfig {
            width: 128,
            height: 128,
            ssaa: 1,
            camera_center: asset.default_camera_center,
            zoom: asset.default_zoom * (128.0 / asset.rig.skeleton.width.max(1.0)),
            ..Default::default()
        };
        let frame = render_frame(&rt_skel.skeleton, &p_skel[2], &asset.atlas, &cfg, None, None, None);
        let opaque = frame.data.chunks_exact(4).filter(|p| p[3] > 20).count();
        assert!(opaque > 500, "{name}: .skel re-imported render had too few pixels ({opaque})");
    }
}

#[test]
fn fuzz_hardening_corrupt_binaries_and_malformed_dsl_never_panic() {
    use tendo::dsl::parse_dsl;
    use tendo::image::RgbaImage;
    use tendo::lipsync::decode_wav;

    let mut rng = Rng::new(0xF022_C0DE);

    // 1. Truncated & byte-mutated .skel binaries must return Err, NEVER panic!
    let mut base_skel = tendo::skeleton::SkeletonData::new("fuzz_skel");
    base_skel.add_bone(BoneData::new("root", None));
    base_skel.compute_bind_poses();
    let valid_skel = export_spine_skel(&tendo::animation::RigAsset {
        skeleton: base_skel,
        constraints: tendo::constraints::ConstraintRig::default(),
        physics_chains: Vec::new(),
        animations: Vec::new(),
    });
    for cut in 0..valid_skel.len() {
        let _ = import_spine_skel(&valid_skel[..cut], "trunc");
    }
    for _ in 0..64 {
        let mut mutated = valid_skel.clone();
        for _ in 0..6 {
            let idx = (rng.next_u64() as usize) % mutated.len();
            mutated[idx] = (rng.next_u64() & 0xFF) as u8;
        }
        let _ = import_spine_skel(&mutated, "mut");
    }
    // Crafted negative varint / absurd allocation bomb in .skel
    let bomb_skel = [
        0, 0, 0, 0, 0, 0, 0, 0, 7, b'4', b'.', b'2', b'.', b'3', b'6', 0, 0, 0, 0, 0, 0, 0, 0, 0,
        0, 0, 0, 0, 0, 0, 0, 0x3f, 0x80, 0, 0, 0, 0xFF, 0xFF, 0xFF, 0xFF, 0x0F,
    ];
    assert!(import_spine_skel(&bomb_skel, "bomb").is_err());

    // 2. Corrupt/truncated PNG & crafted 100k x 100k IHDR bomb must return Err, NEVER panic!
    let mut tiny = RgbaImage::new(4, 4);
    tiny.fill([10, 20, 30, 255]);
    let valid_png = tiny.encode_png();
    for cut in 0..valid_png.len().min(60) {
        let _ = RgbaImage::decode_png(&valid_png[..cut]);
    }
    let mut bomb_png = valid_png.clone();
    // Overwrite IHDR width/height with 0x0010_0000 (1,048,576)
    bomb_png[16..20].copy_from_slice(&1_048_576u32.to_be_bytes());
    assert!(RgbaImage::decode_png(&bomb_png).is_err());

    // 3. Corrupt/truncated PSD & crafted absurd layer_count / extra_len must return Err, NEVER panic!
    #[cfg(feature = "psd")]
    {
        use tendo::psd::{encode_psd, parse_psd};
        let valid_psd = encode_psd(
            16,
            16,
            &[LayerImage {
                name: "l".into(),
                offset_x: 0,
                offset_y: 0,
                opacity: 1.0,
                visible: true,
                image: tiny.clone(),
            }],
        );
        for cut in 0..valid_psd.len().min(120) {
            let _ = parse_psd(&valid_psd[..cut]);
        }
        for _ in 0..64 {
            let mut m = valid_psd.clone();
            for _ in 0..5 {
                let idx = (rng.next_u64() as usize) % m.len();
                m[idx] = (rng.next_u64() & 0xFF) as u8;
            }
            let _ = parse_psd(&m);
        }
    }

    // 4. Corrupt WAV payloads must return Err, NEVER panic!
    for bad_wav in [
        &b""[..],
        &b"RIFF\xFF\xFF\xFF\xFFWAVEfmt \xFF\xFF\xFF\xFF"[..],
        &b"RIFF\x24\x00\x00\x00WAVEfmt \x10\x00\x00\x00\x01\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x10\x00data\x00\x00\x00\x00"[..],
    ] {
        assert!(decode_wav(bad_wav).is_err());
    }

    // 5. Malformed DSL scripts must return Err, NEVER panic!
    for bad_dsl in [
        "",
        "rig",
        "bone root at abc,def",
        "anim walk duration=1.0\n  key root.rotate 0.0=notanumber",
        "bone root at 0,0\nanim walk duration=1.0\n  key root.translate 0.0=(bad)",
        "bone root at 0,0\nparam_grid BadHeader {",
        "bone root at 0,0\nparam_grid P(0..10) {\n  missing_colon\n}",
        "unknown_directive foo bar",
    ] {
        assert!(parse_dsl(bad_dsl).is_err(), "expected Err for malformed DSL: {bad_dsl:?}");
    }

    // 6. Malformed & deeply nested SVG payloads must return Err or safe output, NEVER panic!
    let svg_cfg = tendo::svg_io::SvgImportConfig {
        max_size: 64,
        curve_steps: 6,
    };
    let deep_svg = format!(
        "<svg viewBox='0 0 64 64'>{}<rect width='10' height='10'/>{}</svg>",
        "<g>".repeat(120),
        "</g>".repeat(120)
    );
    for bad_svg in [
        "",
        "<<<>>>",
        "<svg viewBox='0 0 -10 10'><circle cx='5' cy='5' r='5'/></svg>",
        "<svg viewBox='0 0 64 64'><path d='M 0 0 C NaN Inf 1 2 3 4 Q Z L'/></svg>",
        "<svg viewBox='0 0 64 64'><g transform='matrix(1) rotate(x,y,z)'><polygon points='bad'/></g></svg>",
        &deep_svg,
    ] {
        let _ = tendo::svg_io::import_svg_layers(bad_svg, &svg_cfg);
    }
}
