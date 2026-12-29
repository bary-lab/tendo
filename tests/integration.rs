//! End-to-end integration tests covering:
//! 1. All 3 studio showcase rigs scoring 100/100 with zero issues & valid Spine 4.2 round-trips
//! 2. PSD -> DSL -> CDT/DQS -> Eval/Autofix -> Spine + SpriteSheet + APNG + GIF + MP4 export
//! 3. Full Slim 5-tool MCP server session workflow

#![cfg(feature = "vector-synth")]

use std::fs;
use std::path::PathBuf;

use tendo::animation::{AnimationState, TrackEntry};
use tendo::autorig::infer_auto_rig_from_path;
use tendo::dsl::{compile_dsl, load_layers_from_source, parse_dsl};
use tendo::eval::evaluate_rig;
use tendo::export::{
    export_apng_file, export_gif_file, export_html_preview, export_png_sequence,
    export_sprite_sheet, export_video_ffmpeg,
};
use tendo::image::RgbaImage;
use tendo::json::parse_json;
use tendo::mcp::McpServer;
use tendo::psd::encode_psd;
use tendo::renderer::{RenderConfig, render_sequence_parallel};
use tendo::showcase::leviathan::build_aether_leviathan;
use tendo::showcase::lumina::build_lumina_portrait;
use tendo::showcase::ronin::build_cyber_ronin;
use tendo::spine_io::{export_spine_bundle, validate_spine_json};

fn temp_test_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("tendo_it_{}_{}", tag, std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn portable_path(p: &std::path::Path) -> String {
    p.to_string_lossy().replace('\\', "/")
}

#[test]
fn all_three_showcase_rigs_score_100_and_validate_spine_4_2() {
    let assets = [
        build_cyber_ronin(),
        build_aether_leviathan(),
        build_lumina_portrait(),
    ];
    let dir = temp_test_dir("showcases");

    for asset in &assets {
        let name = &asset.rig.skeleton.name;
        let rep = evaluate_rig(&asset.rig, &asset.atlas, 16);
        assert_eq!(
            rep.score, 100,
            "{name} expected 100/100 eval score, got {rep:?}"
        );
        assert!(rep.passed && rep.issues.is_empty());

        let json_str = export_spine_bundle(&asset.rig, &asset.atlas, &dir, name)
            .expect("export spine bundle");
        let val = validate_spine_json(&json_str).expect("round-trip validate spine");
        assert!(val.bone_count >= 18);
        assert!(val.mesh_count >= 8);
        assert!(dir.join(format!("{name}.atlas")).exists());
        assert!(dir.join(&asset.atlas.page_name).exists());
    }
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn psd_to_dsl_to_all_export_formats_and_mcp_five_tool_flow() {
    let dir = temp_test_dir("psd_mcp");
    let ronin = build_cyber_ronin();

    // 1. Write a real multi-layer PSD file from Ronin's layers
    let psd_path = dir.join("ronin.psd");
    let psd_bytes = encode_psd(440, 440, &ronin.layers);
    fs::write(&psd_path, psd_bytes).unwrap();

    // 2. Compile a concise 15-line DSL reading straight from the .psd file!
    let dsl_script = format!(
        r#"
rig psd_ronin size=440x440 fps=30 source={}
bone root at 0,-155
bone hips parent=root at 0,131 len=30 rot=90
bone chest parent=hips at 30,0 len=56
bone head parent=chest at 58,0 len=56
bone cape0 parent=chest at 50,14 len=46 rot=150
bone cape1 parent=cape0 at 46,0 len=48 rot=6
slot cape bone=cape0 bind=cape0,cape1 skin=dqs spacing=18
slot torso bone=hips bind=hips,chest skin=dqs spacing=16
slot head bone=head bind=head skin=dqs spacing=16
physics cape_phys bones=cape0,cape1 solver=verlet gravity=200 wind=-180 gust=80 damping=0.16
anim idle duration=0.4 loop=true
  key hips.translate 0.0=(0,0) 0.2=(0,-4) 0.4=(0,0) curve=ease
  key head.rotate 0.0=0 0.2=6 0.4=0 curve=ease
"#,
        portable_path(&psd_path)
    );

    let spec = parse_dsl(&dsl_script).expect("parse dsl");
    let layers = load_layers_from_source(&psd_path).expect("load psd layers");
    assert_eq!(layers.len(), ronin.layers.len());
    let (rig, atlas) = compile_dsl(&spec, &layers).expect("compile dsl from psd");

    // 3. Render 8 frames and test ALL production exporters: SpriteSheet, PNG seq, APNG, GIF, MP4
    let mut st = AnimationState::default();
    st.set_track(TrackEntry::new(0, 0));
    let (poses, _) = rig.bake_sequence(&st, 0.4, 8, 1, false);
    let cfg = RenderConfig {
        width: 128,
        height: 128,
        ssaa: 1,
        zoom: 128.0 / 440.0,
        ..Default::default()
    };
    let frames = render_sequence_parallel(&rig.skeleton, &poses, &atlas, &cfg, None, None, None);
    assert_eq!(frames.len(), 8);

    let sheet_png = dir.join("sheet.png");
    let sheet_json = dir.join("sheet.json");
    let (sw, sh) = export_sprite_sheet(&frames, 4, 30.0, &sheet_png, &sheet_json).unwrap();
    assert_eq!((sw, sh), (512, 256));
    assert!(RgbaImage::load_png(&sheet_png).is_ok());

    let seq_dir = dir.join("seq");
    export_png_sequence(&frames, &seq_dir).unwrap();
    assert!(seq_dir.join("frame_0007.png").exists());

    let html_path = dir.join("preview.html");
    let html_sz = export_html_preview(&frames, 4, 30.0, "PSD Ronin Idle", &html_path).unwrap();
    assert!(html_sz > 2000);
    let html_text = fs::read_to_string(&html_path).unwrap();
    assert!(html_text.contains("data:image/png;base64,"));

    let apng_path = dir.join("anim.apng");
    assert!(export_apng_file(&frames, 30, &apng_path).unwrap() > 1000);

    let gif_path = dir.join("anim.gif");
    assert!(export_gif_file(&frames, 30, &gif_path).unwrap() > 1000);

    // MP4 export via ffmpeg (if ffmpeg is installed on this host, verify real MP4 creation!)
    let mp4_path = dir.join("anim.mp4");
    if let Ok(()) = export_video_ffmpeg(&frames, 30, &mp4_path) {
        let meta = fs::metadata(&mp4_path).unwrap();
        assert!(meta.len() > 500, "MP4 output unexpectedly tiny");
    }

    // 4. Drive all 5 MCP tools end-to-end via JSON-RPC 2.0
    let mut mcp = McpServer::new();
    let dsl_path = dir.join("bot.tendo");
    fs::write(&dsl_path, &dsl_script).unwrap();

    let call = |srv: &mut McpServer, id: i32, tool: &str, args_json: &str| {
        let msg = format!(
            r#"{{"jsonrpc":"2.0","id":{id},"method":"tools/call","params":{{"name":"{tool}","arguments":{args_json}}}}}"#
        );
        let resp = srv.handle_message(&msg).expect("mcp response");
        let v = parse_json(&resp).expect("valid json response");
        assert_eq!(
            v.get("result").unwrap().get("isError").unwrap().as_bool(),
            Some(false),
            "tool {tool} failed: {resp}"
        );
    };

    call(
        &mut mcp,
        1,
        "tendo_compile_dsl",
        &format!(
            r#"{{"rig_id":"bot","dsl_path":"{}","source_path":"{}"}}"#,
            portable_path(&dsl_path),
            portable_path(&psd_path)
        ),
    );
    call(&mut mcp, 2, "tendo_inspect_rig", r#"{"rig_id":"bot"}"#);
    call(
        &mut mcp,
        3,
        "tendo_eval_and_fix",
        r#"{"rig_id":"bot","autofix":true}"#,
    );
    let preview_png = dir.join("mcp_preview.png");
    call(
        &mut mcp,
        4,
        "tendo_render_preview",
        &format!(
            r#"{{"rig_id":"bot","out_path":"{}","frames":4,"wireframe":true,"size":160}}"#,
            portable_path(&preview_png)
        ),
    );
    assert!(preview_png.exists());

    let mcp_export_dir = dir.join("mcp_out");
    call(
        &mut mcp,
        5,
        "tendo_export_assets",
        &format!(
            r#"{{"rig_id":"bot","out_dir":"{}","formats":"spine,html,apng,gif","fps":24}}"#,
            portable_path(&mcp_export_dir)
        ),
    );
    assert!(mcp_export_dir.join("psd_ronin.json").exists());
    assert!(mcp_export_dir.join("psd_ronin_idle_preview.html").exists());
    assert!(mcp_export_dir.join("psd_ronin_idle.apng").exists());
    assert!(mcp_export_dir.join("psd_ronin_idle.gif").exists());

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn spine_4_2_export_reimport_and_render_roundtrip() {
    let dir = temp_test_dir("spine_rt");
    let ronin = build_cyber_ronin();
    let json_str = export_spine_bundle(&ronin.rig, &ronin.atlas, &dir, "cyber_ronin")
        .expect("export spine bundle");

    let imported_rig = tendo::spine_io::import_spine_json(&json_str, "cyber_ronin_rt")
        .expect("import spine 4.2 json");
    let imported_atlas =
        tendo::atlas::TextureAtlas::load_spine_atlas(dir.join("cyber_ronin.atlas"))
            .expect("load spine .atlas");

    assert_eq!(imported_rig.skeleton.bones.len(), ronin.rig.skeleton.bones.len());
    assert_eq!(imported_rig.skeleton.slots.len(), ronin.rig.skeleton.slots.len());
    assert_eq!(imported_atlas.regions.len(), ronin.atlas.regions.len());

    let mut st = AnimationState::default();
    st.set_track(TrackEntry::new(0, 2)); // slash
    let (poses, _) = imported_rig.bake_sequence(&st, 0.9, 4, 1, false);
    let cfg = RenderConfig {
        width: 128,
        height: 128,
        ssaa: 1,
        zoom: 128.0 / 440.0,
        ..Default::default()
    };
    let frames = render_sequence_parallel(
        &imported_rig.skeleton,
        &poses,
        &imported_atlas,
        &cfg,
        Some(&imported_rig.constraints),
        None,
        None,
    );
    assert_eq!(frames.len(), 4);
    let opaque_px = frames[0]
        .data
        .chunks_exact(4)
        .filter(|p| p[3] > 200)
        .count();
    assert!(opaque_px > 500, "re-imported Spine rig rendered empty frame: {opaque_px}");

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn auto_rig_end_to_end_on_png_folder_psd_and_mcp() {
    let dir = temp_test_dir("autorig_e2e");
    let ronin = build_cyber_ronin();

    // 1. Auto-rig directly from a layered PSD file
    let psd_path = dir.join("ronin.psd");
    fs::write(&psd_path, encode_psd(440, 440, &ronin.layers)).unwrap();
    let psd_dsl = dir.join("from_psd.tendo");
    let psd_rep =
        infer_auto_rig_from_path(&psd_path, Some(&psd_dsl), Some("ronin_auto"), 60.0).unwrap();
    assert!(psd_dsl.exists());
    assert!(psd_rep.bone_count >= 10);
    assert!(psd_rep.physics_chains >= 2, "expected cape/hair/scarf physics");
    let spec_psd = parse_dsl(&psd_rep.dsl).expect("parse auto-rig PSD DSL");
    let layers_psd = load_layers_from_source(&psd_path).unwrap();
    let (rig_psd, atlas_psd) = compile_dsl(&spec_psd, &layers_psd).expect("compile PSD auto-rig");
    let mut st = AnimationState::default();
    st.set_track(TrackEntry::new(0, 0));
    let (poses, _) = rig_psd.bake_sequence(&st, 1.6, 4, 1, false);
    let frames = render_sequence_parallel(
        &rig_psd.skeleton,
        &poses,
        &atlas_psd,
        &RenderConfig {
            width: 128,
            height: 128,
            ssaa: 1,
            zoom: 128.0 / 440.0,
            ..Default::default()
        },
        None,
        None,
        None,
    );
    let opaque = frames[0].data.chunks_exact(4).filter(|p| p[3] > 180).count();
    assert!(opaque > 300, "auto-rigged PSD rendered empty frame: {opaque}");

    // 2. Auto-rig directly from a PNG folder
    let png_dir = dir.join("png_layers");
    fs::create_dir_all(&png_dir).unwrap();
    for layer in &ronin.layers {
        layer
            .image
            .save_png(png_dir.join(format!("{}.png", layer.name)))
            .unwrap();
    }
    let png_dsl = dir.join("from_png.tendo");
    let png_rep = infer_auto_rig_from_path(&png_dir, Some(&png_dsl), None, 30.0).unwrap();
    assert!(png_dsl.exists());
    assert_eq!(png_rep.slot_count, ronin.layers.len());
    let spec_png = parse_dsl(&png_rep.dsl).expect("parse auto-rig PNG DSL");
    let layers_png = load_layers_from_source(&png_dir).unwrap();
    let (rig_png, _atlas_png) = compile_dsl(&spec_png, &layers_png).expect("compile PNG auto-rig");
    assert_eq!(rig_png.skeleton.slots.len(), ronin.layers.len());

    // 3. Zero-DSL MCP `tendo_compile_dsl` with `auto_rig: true`
    let mut mcp = McpServer::new();
    let msg = format!(
        r#"{{"jsonrpc":"2.0","id":10,"method":"tools/call","params":{{"name":"tendo_compile_dsl","arguments":{{"rig_id":"zero_dsl","source_path":"{}","auto_rig":true}}}}}}"#,
        portable_path(&psd_path)
    );
    let resp = mcp.handle_message(&msg).expect("mcp auto-rig response");
    let v = parse_json(&resp).expect("valid mcp json");
    assert_eq!(
        v.get("result").unwrap().get("isError").unwrap().as_bool(),
        Some(false),
        "MCP auto_rig failed: {resp}"
    );

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn svg_import_auto_rig_and_upgraded_html5_inspector_end_to_end() {
    let dir = temp_test_dir("svg_e2e");
    let svg_path = dir.join("hero.svg");
    let svg_src = r##"<?xml version="1.0" encoding="UTF-8"?>
<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 200 220">
  <g id="cape">
    <path d="M 65 90 L 135 90 Q 152 150 140 200 H 60 Q 48 150 65 90 Z" fill="#992244" stroke="#220810" stroke-width="2"/>
  </g>
  <g id="torso" transform="translate(100,120)">
    <rect x="-24" y="-30" width="48" height="66" rx="8" fill="#3a6ea5" stroke="#182a44" stroke-width="2"/>
  </g>
  <g id="head">
    <circle cx="100" cy="60" r="24" fill="rgb(245,212,188)" stroke="#4c2e1f" stroke-width="2"/>
  </g>
  <g id="hair">
    <path d="M 74 56 C 78 28 122 28 126 56 Q 100 44 74 56 Z" fill="#2e3b7a"/>
  </g>
</svg>"##;
    fs::write(&svg_path, svg_src).unwrap();

    // 1. Import SVG -> export numbered PNG layers -> auto-rig -> compile DSL
    let layers_dir = dir.join("layers");
    let doc = tendo::svg_io::import_svg_file(
        &svg_path,
        &tendo::svg_io::SvgImportConfig {
            max_size: 220,
            curve_steps: 10,
        },
    )
    .expect("import svg file");
    assert_eq!(doc.layers.len(), 4);
    let written = tendo::svg_io::export_svg_layers_to_dir(&doc, &layers_dir).expect("export pngs");
    assert_eq!(written.len(), 4);

    let rig_dsl = dir.join("hero.tendo");
    let report =
        infer_auto_rig_from_path(&layers_dir, Some(&rig_dsl), Some("svg_hero"), 30.0).expect("auto-rig");
    assert!(rig_dsl.exists());
    assert_eq!(report.slot_count, 4);
    assert!(report.physics_chains >= 2);

    let spec = parse_dsl(&report.dsl).expect("parse svg auto-rig DSL");
    let disk_layers = load_layers_from_source(&layers_dir).expect("reload exported PNGs");
    let (mut rig, atlas) = compile_dsl(&spec, &disk_layers).expect("compile svg rig");
    rig.animations[0]
        .events
        .push(tendo::animation::EventKeyframe::new(0.4, "breath_peak").with_string("inhale"));

    // 2. Build upgraded HTML5 inspector with Bones/Mesh/Warp overlay + Events
    let cfg = RenderConfig {
        width: 128,
        height: 128,
        ssaa: 1,
        zoom: 128.0 / 220.0,
        ..Default::default()
    };
    let (frames, panel) =
        tendo::export::build_html_inspector_bundle(&rig, &atlas, 0, &cfg, 12.0, 1).expect("html bundle");
    let html_path = dir.join("hero_preview.html");
    tendo::export::export_html_preview_with_params(
        &frames,
        4,
        12.0,
        "SVG Hero Inspector",
        Some(&panel),
        &html_path,
    )
    .expect("write html");
    let html = fs::read_to_string(&html_path).unwrap();
    assert!(html.contains("ov-bones"));
    assert!(html.contains("ov-mesh"));
    assert!(html.contains("ov-warp"));
    assert!(html.contains("breath_peak"));
    assert!(!html.contains("http://") && !html.contains("https://"));

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn draw_order_spine_json_skel_render_and_autocrop_sheet_end_to_end() {
    let dir = temp_test_dir("draw_order_e2e");
    let mut back = RgbaImage::new(80, 80);
    let mut front = RgbaImage::new(80, 80);
    for y in 24..56 {
        for x in 24..56 {
            back.set_pixel(x, y, [240, 40, 40, 255]);
            front.set_pixel(x, y, [40, 90, 245, 255]);
        }
    }
    let layers = vec![
        tendo::image::LayerImage { name: "red_layer".into(), offset_x: 0, offset_y: 0, opacity: 1.0, visible: true, image: back },
        tendo::image::LayerImage { name: "blue_layer".into(), offset_x: 0, offset_y: 0, opacity: 1.0, visible: true, image: front },
    ];
    let dsl = "
        rig occlusion_e2e size=80x80 fps=60
        bone root at 0,0 len=12
        slot red_layer bone=root bind=root spacing=16
        slot blue_layer bone=root bind=root spacing=16
        anim turn duration=1.0 loop=false
          key root.rotate 0.0=0 1.0=0
          draw_order t=0.5 [blue_layer, red_layer]
    ";
    let spec = parse_dsl(dsl).expect("parse dsl");
    let (rig, atlas) = compile_dsl(&spec, &layers).expect("compile dsl");

    // Roundtrip through both Spine 4.2 JSON and binary .skel
    let json_str = export_spine_bundle(&rig, &atlas, &dir, "occ").expect("export json");
    let rt_json = tendo::spine_io::import_spine_json(&json_str, "occ_json").expect("import json");
    let skel_bytes = tendo::spine_skel::export_spine_skel(&rig);
    let rt_skel = tendo::spine_skel::import_spine_skel(&skel_bytes, "occ_skel").expect("import skel");

    let cfg = RenderConfig { width: 80, height: 80, ssaa: 1, ..Default::default() };
    for rt in [&rt_json, &rt_skel] {
        let mut st = AnimationState::default();
        st.set_track(TrackEntry::new(0, 0));
        let (poses, _) = rt.bake_sequence(&st, 1.0, 4, 0, false);
        let frames = render_sequence_parallel(&rt.skeleton, &poses, &atlas, &cfg, None, None, None);
        // Frame 0 (t=0.0): blue in front; Frame 3 (t=0.75): red in front
        let px_before = frames[0].get_pixel(40, 40);
        let px_after = frames[3].get_pixel(40, 40);
        assert!(px_before[2] > 200 && px_before[0] < 60, "before={px_before:?}");
        assert!(px_after[0] > 200 && px_after[2] < 60, "after={px_after:?}");

        // Tight alpha auto-crop sprite sheet trims 80x80 down to ~36x36 per frame
        let spng = dir.join("occ_crop.png");
        let sjson = dir.join("occ_crop.json");
        let (sw, sh) =
            tendo::export::export_sprite_sheet_ex(&frames, 4, 24.0, true, &spng, &sjson)
                .expect("autocrop sheet");
        assert!(sw < 80 * 4 && sh < 80, "expected autocrop to shrink sheet, got {sw}x{sh}");
        let raw = fs::read_to_string(&sjson).unwrap();
        assert!(raw.contains("\"sourceSize\"") && raw.contains("\"spriteSourceSize\"") && raw.contains("\"pivot\""));
    }

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn slot_attachment_switch_bounding_box_and_html5_hitbox_end_to_end() {
    let dir = temp_test_dir("att_hb_e2e");
    let mut idle_img = RgbaImage::new(64, 64);
    let mut slash_img = RgbaImage::new(64, 64);
    for y in 20..44 {
        for x in 20..44 {
            idle_img.set_pixel(x, y, [50, 200, 120, 255]);
            slash_img.set_pixel(x, y, [245, 70, 160, 255]);
        }
    }
    let layers = vec![
        tendo::image::LayerImage { name: "weapon".into(), offset_x: 0, offset_y: 0, opacity: 1.0, visible: true, image: idle_img },
        tendo::image::LayerImage { name: "weapon_slash".into(), offset_x: 0, offset_y: 0, opacity: 1.0, visible: true, image: slash_img },
    ];
    let dsl = r#"
        rig fighter size=64x64 fps=60
        bone root at 0,0 len=10
        bone arm parent=root at 0,0 len=20
        slot weapon bone=arm bind=arm spacing=16
        hitbox blade_hb bone=arm pts=[(-8,-8),(8,-8),(8,8),(-8,8)]
        anim strike duration=1.0 loop=false
          key arm.translate 0.0=(0,0) 0.5=(12,0) 1.0=(12,0)
          attach weapon t=0.25 "weapon_slash"
          attach weapon t=0.60 null
    "#;
    let spec = parse_dsl(dsl).expect("parse fighter DSL");
    let (rig, atlas) = compile_dsl(&spec, &layers).expect("compile fighter DSL");

    // Roundtrip through BOTH Spine 4.2 JSON and binary .skel
    let json_str = export_spine_bundle(&rig, &atlas, &dir, "fighter").expect("export json");
    let rt_json = tendo::spine_io::import_spine_json(&json_str, "fighter_json").expect("import json");
    let skel_bytes = tendo::spine_skel::export_spine_skel(&rig);
    let rt_skel = tendo::spine_skel::import_spine_skel(&skel_bytes, "fighter_skel").expect("import skel");

    let cfg = RenderConfig { width: 64, height: 64, ssaa: 1, ..Default::default() };
    for rt in [&rt_json, &rt_skel] {
        // t=0.1 -> idle green; t=0.4 -> slash magenta; t=0.8 -> hidden (alpha == 0)
        let mut p0 = tendo::skeleton::SkeletonPose::from_data(&rt.skeleton);
        rt.animations[0].apply(&rt.skeleton, &mut p0, None, tendo::animation::ApplyParams { time: 0.1, alpha: 1.0, blend: tendo::animation::MixBlend::Replace, bone_mask: None });
        p0.update_world_transforms(&rt.skeleton);
        let c0 = tendo::renderer::render_frame(&rt.skeleton, &p0, &atlas, &cfg, None, None, None).get_pixel(32, 32);
        assert!(c0[1] > 170 && c0[0] < 90, "expected green idle at t=0.1, got {c0:?}");

        let mut p1 = tendo::skeleton::SkeletonPose::from_data(&rt.skeleton);
        rt.animations[0].apply(&rt.skeleton, &mut p1, None, tendo::animation::ApplyParams { time: 0.4, alpha: 1.0, blend: tendo::animation::MixBlend::Replace, bone_mask: None });
        p1.update_world_transforms(&rt.skeleton);
        let c1 = tendo::renderer::render_frame(&rt.skeleton, &p1, &atlas, &cfg, None, None, None).get_pixel(40, 32);
        assert!(c1[0] > 200 && c1[2] > 120, "expected magenta slash at t=0.4, got {c1:?}");

        let mut p2 = tendo::skeleton::SkeletonPose::from_data(&rt.skeleton);
        rt.animations[0].apply(&rt.skeleton, &mut p2, None, tendo::animation::ApplyParams { time: 0.8, alpha: 1.0, blend: tendo::animation::MixBlend::Replace, bone_mask: None });
        p2.update_world_transforms(&rt.skeleton);
        let img2 = tendo::renderer::render_frame(&rt.skeleton, &p2, &atlas, &cfg, None, None, None);
        assert!(img2.data.chunks_exact(4).all(|px| px[3] == 0), "expected hidden weapon at t=0.8");

        let hbs = rt.skeleton.compute_world_hitboxes(&p2);
        assert_eq!(hbs.len(), 1);
        assert!(hbs[0].contains_point(tendo::math::Vec2::new(12.0, 0.0)));
        assert!(!hbs[0].contains_point(tendo::math::Vec2::new(-10.0, 0.0)));
    }

    // HTML5 inspector embeds dashed green Hitbox overlay with zero CDN
    let (frames, panel) =
        tendo::export::build_html_inspector_bundle(&rig, &atlas, 0, &cfg, 12.0, 1).expect("html bundle");
    assert!(panel.overlays.iter().all(|ov| ov.hitboxes.len() == 1));
    let html = tendo::export::generate_html_preview_with_params(&frames, 4, 12.0, "Fighter", Some(&panel))
        .expect("gen html");
    assert!(html.contains("ov-hitbox") && html.contains("setLineDash"));
    assert!(!html.contains("http://") && !html.contains("https://"));

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn point_attachment_and_cli_inspect_json_across_tendo_json_and_skel() {
    use std::process::Command;

    let dir = temp_test_dir("inspect_pt_e2e");
    let dsl_text = r#"
        rig turret size=128x128 fps=60
        bone root at 0,0 len=10
        bone barrel parent=root at 12,8 len=24
        hitbox hull_hb bone=root pts=[(-10,-10),(10,-10),(10,10),(-10,10)]
        point muzzle bone=barrel at=(24,0) rot=30
        anim fire duration=0.8 loop=false
          key barrel.rotate 0.0=0 0.4=90 0.8=90
    "#;
    let dsl_path = dir.join("turret.tendo");
    fs::write(&dsl_path, dsl_text).unwrap();

    let spec = parse_dsl(dsl_text).expect("parse turret");
    let (rig, atlas) = compile_dsl(&spec, &[]).expect("compile turret");

    // Verify rotated PointAttachment world coordinates & HTML5 Points overlay
    let mut pose = tendo::skeleton::SkeletonPose::from_data(&rig.skeleton);
    rig.animations[0].apply(
        &rig.skeleton,
        &mut pose,
        None,
        tendo::animation::ApplyParams {
            time: 0.4,
            alpha: 1.0,
            blend: tendo::animation::MixBlend::Replace,
            bone_mask: None,
        },
    );
    pose.update_world_transforms(&rig.skeleton);
    let pts = rig.skeleton.compute_world_points(&pose);
    assert_eq!(pts.len(), 1);
    assert!(pts[0].position.distance(tendo::math::Vec2::new(12.0, 32.0)) < 1e-3);
    assert!((pts[0].rotation - 120.0).abs() < 1e-2);

    let cfg = RenderConfig { width: 64, height: 64, ssaa: 1, ..Default::default() };
    let (frames, panel) =
        tendo::export::build_html_inspector_bundle(&rig, &atlas, 0, &cfg, 12.0, 1).expect("html");
    assert!(panel.overlays.iter().all(|ov| ov.points.len() == 1));
    let html = tendo::export::generate_html_preview_with_params(&frames, 4, 12.0, "Turret", Some(&panel))
        .expect("gen html");
    assert!(html.contains("ov-points"));
    assert!(!html.contains("http://") && !html.contains("https://"));

    // Export Spine 4.2 JSON and binary .skel
    export_spine_bundle(&rig, &atlas, &dir, "turret").expect("export spine json");
    tendo::spine_skel::export_spine_skel_bundle(&rig, &atlas, &dir, "turret").expect("export skel");

    // Execute real CLI `tendo inspect <file> --json` on .tendo, .json, and .skel!
    let bin = env!("CARGO_BIN_EXE_tendo");
    for file in [
        dsl_path,
        dir.join("turret.json"),
        dir.join("turret.skel"),
    ] {
        let out = Command::new(bin)
            .args(["inspect", file.to_str().unwrap(), "--json"])
            .output()
            .expect("run tendo inspect");
        assert!(
            out.status.success(),
            "tendo inspect failed on {}: {}",
            file.display(),
            String::from_utf8_lossy(&out.stderr)
        );
        let stdout = String::from_utf8_lossy(&out.stdout);
        let v = parse_json(&stdout).expect("valid inspect json");
        assert_eq!(v.get("bones").and_then(|x| x.as_i64()), Some(2));
        assert_eq!(v.get("maxBoneDepth").and_then(|x| x.as_i64()), Some(2));
        assert_eq!(v.get("hitboxes").and_then(|x| x.as_i64()), Some(1));
        assert_eq!(v.get("points").and_then(|x| x.as_i64()), Some(1));
        assert_eq!(
            v.get("animations").and_then(|x| x.as_array()).map(|a| a.len()),
            Some(1)
        );
    }

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn cli_diff_and_godot_spriteframes_tres_export_end_to_end() {
    use std::process::Command;

    let dir = temp_test_dir("diff_godot_e2e");
    let v1_dsl = r#"
        rig hero_v1 size=64x64 fps=30
        bone root at 0,0 len=10
        bone torso parent=root at 0,10 len=20
        anim idle duration=1.0 loop=true
          key torso.rotate 0.0=0 0.5=5 1.0=0
    "#;
    let v2_dsl = r#"
        rig hero_v2 size=64x64 fps=30
        bone root at 0,0 len=10
        bone torso parent=root at 0,12 len=20
        bone head parent=torso at 0,22 len=14
        point vfx bone=head at=(0,14) rot=0
        anim idle duration=1.4 loop=true
          key torso.rotate 0.0=0 0.7=6 1.4=0
        anim attack duration=0.6 loop=false
          key head.rotate 0.0=0 0.3=-12 0.6=0
    "#;
    let p1 = dir.join("v1.tendo");
    let p2 = dir.join("v2.tendo");
    fs::write(&p1, v1_dsl).unwrap();
    fs::write(&p2, v2_dsl).unwrap();

    // Also export v1 to .json and v2 to .skel to verify cross-format `tendo diff`!
    let (r1, a1) = compile_dsl(&parse_dsl(v1_dsl).unwrap(), &[]).unwrap();
    let (r2, a2) = compile_dsl(&parse_dsl(v2_dsl).unwrap(), &[]).unwrap();
    export_spine_bundle(&r1, &a1, &dir, "v1").unwrap();
    tendo::spine_skel::export_spine_skel_bundle(&r2, &a2, &dir, "v2").unwrap();

    let bin = env!("CARGO_BIN_EXE_tendo");
    for (old_p, new_p) in [
        (p1.clone(), p2.clone()),
        (dir.join("v1.json"), dir.join("v2.skel")),
    ] {
        let out = Command::new(bin)
            .args(["diff", old_p.to_str().unwrap(), new_p.to_str().unwrap(), "--json"])
            .output()
            .expect("run tendo diff");
        assert!(
            out.status.success(),
            "tendo diff failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        let v = parse_json(&String::from_utf8_lossy(&out.stdout)).expect("valid diff json");
        assert_eq!(v.get("identical").and_then(|x| x.as_bool()), Some(false));
        assert_eq!(v.get("pointsDelta").and_then(|x| x.as_i64()), Some(1));
        assert_eq!(
            v.get("bones")
                .and_then(|b| b.get("added"))
                .and_then(|a| a.as_array())
                .map(|a| a.len()),
            Some(1)
        );
        assert_eq!(
            v.get("animations")
                .and_then(|a| a.get("added"))
                .and_then(|a| a.as_array())
                .map(|a| a.len()),
            Some(1)
        );
    }

    // Build with `--formats godot --autocrop` via real CLI!
    let layers_dir = dir.join("layers");
    fs::create_dir_all(&layers_dir).unwrap();
    let mut img = RgbaImage::new(64, 64);
    for y in 16..48 {
        for x in 16..48 {
            img.set_pixel(x, y, [80, 190, 250, 255]);
        }
    }
    img.save_png(layers_dir.join("body.png")).unwrap();
    let godot_dsl = dir.join("godot_bot.tendo");
    fs::write(
        &godot_dsl,
        format!(
            "rig gbot size=64x64 fps=24 source={}\nbone root at 0,0 len=12\nslot body bone=root bind=root spacing=16\nanim walk duration=0.5 loop=true\n  key root.rotate 0.0=0 0.25=10 0.5=0\n",
            portable_path(&layers_dir)
        ),
    )
    .unwrap();
    let out_dir = dir.join("godot_out");
    let build_out = Command::new(bin)
        .args([
            "build",
            godot_dsl.to_str().unwrap(),
            "--out",
            out_dir.to_str().unwrap(),
            "--fps",
            "12",
            "--ssaa",
            "1",
            "--autocrop",
            "--formats",
            "godot",
        ])
        .output()
        .expect("run tendo build --formats godot");
    assert!(
        build_out.status.success(),
        "tendo build --formats godot failed: {}",
        String::from_utf8_lossy(&build_out.stderr)
    );
    let tres_path = out_dir.join("gbot_walk_spriteframes.tres");
    let png_path = out_dir.join("gbot_walk_spritesheet.png");
    assert!(tres_path.exists() && png_path.exists());
    let tres = fs::read_to_string(&tres_path).unwrap();
    assert!(tres.contains("[gd_resource type=\"SpriteFrames\""));
    assert!(tres.contains("format=3]"));
    assert!(tres.contains("path=\"res://gbot_walk_spritesheet.png\""));
    assert!(tres.contains("\"name\": &\"walk\""));
    assert!(tres.contains("\"speed\": 12.00"));
    assert!(tres.contains("margin = Rect2("));

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn cli_unity_meta_and_css_keyframes_export_end_to_end() {
    use std::process::Command;

    let dir = temp_test_dir("unity_css_e2e");
    let layers_dir = dir.join("layers");
    fs::create_dir_all(&layers_dir).unwrap();
    let mut img = RgbaImage::new(64, 64);
    for y in 12..44 {
        for x in 12..44 {
            img.set_pixel(x, y, [240, 120, 60, 255]);
        }
    }
    img.save_png(layers_dir.join("badge.png")).unwrap();
    let dsl_path = dir.join("badge.tendo");
    fs::write(
        &dsl_path,
        format!(
            "rig mascot size=64x64 fps=24 source={}\nbone root at 0,0 len=12\nslot badge bone=root bind=root spacing=16\nanim bounce duration=0.5 loop=true\n  key root.translate 0.0=(0,0) 0.25=(0,4) 0.5=(0,0)\n",
            portable_path(&layers_dir)
        ),
    )
    .unwrap();

    let out_dir = dir.join("dist");
    let bin = env!("CARGO_BIN_EXE_tendo");
    let out = Command::new(bin)
        .args([
            "build",
            dsl_path.to_str().unwrap(),
            "--out",
            out_dir.to_str().unwrap(),
            "--fps",
            "12",
            "--ssaa",
            "1",
            "--autocrop",
            "--formats",
            "unity,css",
        ])
        .output()
        .expect("run tendo build --formats unity,css");
    assert!(
        out.status.success(),
        "unity,css build failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );

    let meta_p = out_dir.join("mascot_bounce_spritesheet.png.meta");
    let css_p = out_dir.join("mascot_bounce.css");
    let html_p = out_dir.join("mascot_bounce_css.html");
    assert!(meta_p.exists() && css_p.exists() && html_p.exists());

    let meta = fs::read_to_string(&meta_p).unwrap();
    assert!(meta.contains("spriteMode: 2") && meta.contains("alignment: 9"));
    assert!(meta.contains("name: mascot_bounce_0000"));
    assert!(meta.contains("pivot: {x:"));

    let css = fs::read_to_string(&css_p).unwrap();
    assert!(css.contains("@keyframes mascot-bounce-play"));
    assert!(css.contains("mascot_bounce_strip.png"));
    assert!(css.contains("steps(6) infinite"));
    let html = fs::read_to_string(&html_p).unwrap();
    assert!(html.contains("mascot_bounce.css") && !html.contains("<script"));

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn cli_mirror_roundtrip_and_onion_skin_contact_html5_end_to_end() {
    use std::process::Command;

    let dir = temp_test_dir("mirror_onion_e2e");
    let layers_dir = dir.join("layers");
    fs::create_dir_all(&layers_dir).unwrap();
    let mut img = RgbaImage::new(64, 64);
    // Asymmetric right-shifted block so horizontal mirroring shifts centroid visibly!
    for y in 20..44 {
        for x in 38..56 {
            img.set_pixel(x, y, [240, 80, 60, 255]);
        }
    }
    img.save_png(layers_dir.join("arm.png")).unwrap();
    let dsl_path = dir.join("swinger.tendo");
    fs::write(
        &dsl_path,
        format!(
            "rig swinger size=64x64 fps=24 source={}\nbone root at 0,0 len=10\nbone arm parent=root at 14,0 len=18 rot=15\nslot arm bone=arm bind=arm spacing=12\npoint tip bone=arm at=(18,0) rot=20\nanim wave duration=0.5 loop=true\n  key arm.rotate 0.0=-15 0.25=25 0.5=-15\n",
            portable_path(&layers_dir)
        ),
    )
    .unwrap();

    let bin = env!("CARGO_BIN_EXE_tendo");
    let mir_json = dir.join("swinger_mir.json");
    let twice_skel = dir.join("swinger_twice.skel");

    // 1. CLI mirror: .tendo -> mirrored .json -> double-mirrored .skel
    let m1 = Command::new(bin)
        .args(["mirror", dsl_path.to_str().unwrap(), "--out", mir_json.to_str().unwrap()])
        .output()
        .expect("run mirror 1");
    assert!(m1.status.success(), "mirror 1 failed: {}", String::from_utf8_lossy(&m1.stderr));
    let m2 = Command::new(bin)
        .args(["mirror", mir_json.to_str().unwrap(), "--out", twice_skel.to_str().unwrap()])
        .output()
        .expect("run mirror 2");
    assert!(m2.status.success(), "mirror 2 failed: {}", String::from_utf8_lossy(&m2.stderr));

    // Confirm double-mirror is semantically identical to original via `tendo diff --json`!
    let orig_json = dir.join("swinger_orig.json");
    let (orig_rig, orig_atlas) = compile_dsl(
        &parse_dsl(&fs::read_to_string(&dsl_path).unwrap()).unwrap(),
        &load_layers_from_source(&layers_dir).unwrap(),
    )
    .unwrap();
    fs::write(&orig_json, tendo::spine_io::export_spine_json_value(&orig_rig).to_json_string(true)).unwrap();

    let diff_out = Command::new(bin)
        .args(["diff", orig_json.to_str().unwrap(), twice_skel.to_str().unwrap(), "--json"])
        .output()
        .expect("run diff");
    assert!(diff_out.status.success());
    let dv = parse_json(&String::from_utf8_lossy(&diff_out.stdout)).expect("parse diff");
    assert_eq!(dv.get("identical").and_then(|v| v.as_bool()), Some(true), "double mirror diff={dv:?}");

    // Confirm single-mirrored rig renders on the mirrored side of X!
    let mir_rig = tendo::spine_io::import_spine_json(&fs::read_to_string(&mir_json).unwrap(), "mir").unwrap();
    let cfg = RenderConfig { width: 64, height: 64, ssaa: 1, ..Default::default() };
    let cx = |r: &tendo::animation::RigAsset| -> f32 {
        let mut p = tendo::skeleton::SkeletonPose::from_data(&r.skeleton);
        p.update_world_transforms(&r.skeleton);
        let f = tendo::renderer::render_frame(&r.skeleton, &p, &orig_atlas, &cfg, None, None, None);
        let (mut sx, mut cnt) = (0.0f32, 0.0f32);
        for y in 0..64 {
            for x in 0..64 {
                if f.get_pixel(x, y)[3] > 128 {
                    sx += x as f32 + 0.5;
                    cnt += 1.0;
                }
            }
        }
        sx / cnt.max(1.0)
    };
    let cx0 = cx(&orig_rig);
    let cx1 = cx(&mir_rig);
    assert!(((cx0 + cx1) - 64.0).abs() < 1.5, "cx0={cx0:.2}, cx1={cx1:.2}");

    // 2. Build with `--onion-skin 2 --formats contact,html`
    let out_dir = dir.join("onion_out");
    let b_out = Command::new(bin)
        .args([
            "build",
            dsl_path.to_str().unwrap(),
            "--out",
            out_dir.to_str().unwrap(),
            "--fps",
            "12",
            "--ssaa",
            "1",
            "--onion-skin",
            "2",
            "--formats",
            "contact,html",
        ])
        .output()
        .expect("run build --onion-skin 2");
    assert!(b_out.status.success(), "onion build failed: {}", String::from_utf8_lossy(&b_out.stderr));
    assert!(out_dir.join("swinger_wave_contact.png").exists());
    let html = fs::read_to_string(out_dir.join("swinger_wave_preview.html")).unwrap();
    assert!(html.contains("ov-onion") && !html.contains("http://") && !html.contains("https://"));

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn cli_path_timelines_roundtrip_inspect_diff_and_atlas_unpack_end_to_end() {
    use std::process::Command;
    use tendo::atlas::pack_atlas;
    use tendo::image::{LayerImage, RgbaImage};
    use tendo::json::parse_json;

    let bin = env!("CARGO_BIN_EXE_tendo");
    let dir = std::env::temp_dir().join("tendo_v457_e2e");
    let _ = fs::remove_dir_all(&dir);
    let layers_dir = dir.join("layers");
    fs::create_dir_all(&layers_dir).unwrap();

    // Create 2 distinct non-square layers with transparent margins
    let mut seg_img = RgbaImage::new(40, 24);
    for y in 4..18 {
        for x in 6..34 {
            seg_img.set_pixel(x, y, [((x * 7) & 255) as u8, ((y * 11) & 255) as u8, 210, 255]);
        }
    }
    seg_img.save_png(layers_dir.join("seg.png")).unwrap();

    let mut tail_img = RgbaImage::new(20, 44);
    for y in 5..39 {
        for x in 3..15 {
            tail_img.set_pixel(x, y, [240, ((x * 15) & 255) as u8, ((y * 5) & 255) as u8, 255]);
        }
    }
    tail_img.save_png(layers_dir.join("tail.png")).unwrap();

    // 1. DSL with path, path_constraint, and animated path position/spacing/mix timelines
    let dsl_with_path_tl = format!(
        "rig serpent 128x128 fps=24 source={}
bone root 0,0
bone s0 parent=root 0,0 len=20
bone s1 parent=s0 20,0 len=20
slot seg bone=s0 layer=seg bind=s0,s1
path rail bone=root closed=false pts=0,0;40,25;80,-25;120,0
path_constraint slither bones=s0,s1 target=rail pos=0.0 spacing=20.0
anim glide duration=1.0 loop=false
  key slither.position 0=0.05 1.0=0.80 curve=ease_in_out
  key slither.spacing 0=18.0 0.5=26.0 curve=stepped
  key slither.mix 0=(1.0,1.0,1.0) 1.0=(0.5,0.7,0.9) curve=linear
",
        layers_dir.to_string_lossy().replace('\\', "/")
    );
    let dsl_no_path_tl = format!(
        "rig serpent 128x128 fps=24 source={}
bone root 0,0
bone s0 parent=root 0,0 len=20
bone s1 parent=s0 20,0 len=20
slot seg bone=s0 layer=seg bind=s0,s1
path rail bone=root closed=false pts=0,0;40,25;80,-25;120,0
path_constraint slither bones=s0,s1 target=rail pos=0.0 spacing=20.0
anim glide duration=1.0 loop=false
  key s0.rotate 0=0 1.0=10
",
        layers_dir.to_string_lossy().replace('\\', "/")
    );
    let dsl1 = dir.join("serpent_v1.tendo");
    let dsl2 = dir.join("serpent_v2.tendo");
    fs::write(&dsl1, dsl_no_path_tl).unwrap();
    fs::write(&dsl2, dsl_with_path_tl).unwrap();

    // Build v2 to Spine 4.2 JSON + .skel
    let build_dir = dir.join("dist");
    let b_out = Command::new(bin)
        .args([
            "build",
            dsl2.to_str().unwrap(),
            "--out",
            build_dir.to_str().unwrap(),
            "--formats",
            "spine,skel",
        ])
        .output()
        .expect("run build");
    assert!(b_out.status.success(), "build failed: {}", String::from_utf8_lossy(&b_out.stderr));

    let json_path = build_dir.join("serpent.json");
    let skel_path = build_dir.join("serpent.skel");
    assert!(json_path.exists() && skel_path.exists());

    // Inspect both JSON and .skel -> pathTimelines == 3!
    for p in [&json_path, &skel_path] {
        let ins = Command::new(bin)
            .args(["inspect", p.to_str().unwrap(), "--json"])
            .output()
            .expect("run inspect");
        assert!(ins.status.success(), "inspect failed: {}", String::from_utf8_lossy(&ins.stderr));
        let iv = parse_json(&String::from_utf8_lossy(&ins.stdout)).expect("parse inspect json");
        assert_eq!(iv.get("pathTimelines").and_then(|v| v.as_i64()), Some(3), "pathTimelines mismatch in {p:?}: {iv:?}");
    }

    // Diff v1 (0 path timelines) -> v2 .skel (3 path timelines) -> pathTimelinesDelta == +3!
    let diff_out = Command::new(bin)
        .args(["diff", dsl1.to_str().unwrap(), skel_path.to_str().unwrap(), "--json"])
        .output()
        .expect("run diff");
    assert!(diff_out.status.success(), "diff failed: {}", String::from_utf8_lossy(&diff_out.stderr));
    let dv = parse_json(&String::from_utf8_lossy(&diff_out.stdout)).expect("parse diff json");
    assert_eq!(dv.get("pathTimelinesDelta").and_then(|v| v.as_i64()), Some(3));
    assert_eq!(dv.get("identical").and_then(|v| v.as_bool()), Some(false));

    // Verify re-imported .skel actually slides bone s0 forward along the Bezier rail!
    let skel_bytes = fs::read(&skel_path).unwrap();
    let rt = tendo::spine_skel::import_spine_skel(&skel_bytes, "serpent_rt").unwrap();
    let mut st = tendo::animation::AnimationState::default();
    st.set_track(tendo::animation::TrackEntry::new(0, 0));
    let (poses, _) = rt.bake_sequence(&st, 1.0, 5, 0, false);
    let s0_idx = rt.skeleton.find_bone("s0").unwrap();
    let x0 = poses[0].bones[s0_idx].world_origin().x;
    let x4 = poses[4].bones[s0_idx].world_origin().x;
    assert!(x4 > x0 + 40.0, "expected .skel path slide: x0={x0:.2}, x4={x4:.2}");

    // 2. CLI `tendo atlas-unpack --restore-offsets` pixel-exact verification (0 pixel error!)
    let packed = pack_atlas(
        "pack.png",
        &[
            LayerImage {
                name: "seg".into(),
                offset_x: 0,
                offset_y: 0,
                opacity: 1.0,
                visible: true,
                image: seg_img.clone(),
            },
            LayerImage {
                name: "tail".into(),
                offset_x: 0,
                offset_y: 0,
                opacity: 1.0,
                visible: true,
                image: tail_img.clone(),
            },
        ],
        2,
        true,
        true,
    )
    .unwrap();
    let atlas_dir = dir.join("atlas_src");
    packed.save(&atlas_dir, "pack.atlas").unwrap();

    let unpack_dir = dir.join("atlas_unpacked");
    let u_out = Command::new(bin)
        .args([
            "atlas-unpack",
            atlas_dir.join("pack.atlas").to_str().unwrap(),
            "--out",
            unpack_dir.to_str().unwrap(),
            "--restore-offsets",
        ])
        .output()
        .expect("run atlas-unpack");
    assert!(u_out.status.success(), "atlas-unpack failed: {}", String::from_utf8_lossy(&u_out.stderr));
    let m_text = fs::read_to_string(unpack_dir.join("manifest.json")).unwrap();
    let mv = parse_json(&m_text).expect("parse manifest.json");
    assert_eq!(mv.get("regionCount").and_then(|v| v.as_i64()), Some(2));
    assert_eq!(mv.get("restoreOffsets").and_then(|v| v.as_bool()), Some(true));

    let got_seg = RgbaImage::load_png(unpack_dir.join("seg.png")).unwrap();
    let got_tail = RgbaImage::load_png(unpack_dir.join("tail.png")).unwrap();
    assert_eq!((got_seg.width, got_seg.height), (seg_img.width, seg_img.height));
    assert_eq!(got_seg.data, seg_img.data);
    assert_eq!((got_tail.width, got_tail.height), (tail_img.width, tail_img.height));
    assert_eq!(got_tail.data, tail_img.data);

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn cli_physics_timelines_and_lossless_keyframe_optimizer_end_to_end() {
    use std::process::Command;
    use tendo::animation::{AnimationClip, ApplyParams, Curve, MixBlend, RigAsset, ScalarKeyframe};
    use tendo::constraints::ConstraintRig;
    use tendo::image::RgbaImage;
    use tendo::json::parse_json;
    use tendo::skeleton::{BoneData, SkeletonData, SkeletonPose};

    let bin = env!("CARGO_BIN_EXE_tendo");
    let dir = std::env::temp_dir().join("tendo_v458_e2e");
    let _ = fs::remove_dir_all(&dir);
    let layers_dir = dir.join("layers");
    fs::create_dir_all(&layers_dir).unwrap();

    let mut cape_img = RgbaImage::new(24, 48);
    cape_img.fill([200, 50, 70, 255]);
    cape_img.save_png(layers_dir.join("cape.png")).unwrap();

    // 1. DSL with physics chain + animated wind/gravity/mix/reset timelines
    let dsl_base = format!(
        "rig mage 128x128 fps=30 source={}
bone root 0,20
bone cape0 parent=root 0,0 len=24 rot=-90
bone cape1 parent=cape0 24,0 len=24 rot=0
slot cape bone=cape0 layer=cape bind=cape0,cape1
physics cloak bones=cape0,cape1 solver=verlet inertia=0.8 stiffness=10 damping=0.18 gravity=180
anim cast duration=1.0 loop=false
  key root.rotate 0=0 1.0=5
",
        layers_dir.to_string_lossy().replace('\\', "/")
    );
    let dsl_phys = format!(
        "{dsl_base}  key cloak.wind 0=0.0 0.4=16.0 1.0=0.0 curve=ease_out
  key cloak.gravity 0=1.0 0.5=0.2 curve=linear
  key cloak.mix 0=1.0 0.8=0.5 curve=stepped
  key cloak.reset t=0.65
"
    );
    let p_base = dir.join("mage_v1.tendo");
    let p_phys = dir.join("mage_v2.tendo");
    fs::write(&p_base, &dsl_base).unwrap();
    fs::write(&p_phys, &dsl_phys).unwrap();

    let dist = dir.join("dist");
    let b = Command::new(bin)
        .args(["build", p_phys.to_str().unwrap(), "--out", dist.to_str().unwrap(), "--formats", "spine,skel"])
        .output()
        .expect("build physics timelines");
    assert!(b.status.success(), "build failed: {}", String::from_utf8_lossy(&b.stderr));

    let j_path = dist.join("mage.json");
    let s_path = dist.join("mage.skel");
    for p in [&j_path, &s_path] {
        let ins = Command::new(bin)
            .args(["inspect", p.to_str().unwrap(), "--json"])
            .output()
            .expect("inspect");
        assert!(ins.status.success());
        let iv = parse_json(&String::from_utf8_lossy(&ins.stdout)).expect("parse inspect");
        assert_eq!(iv.get("physicsTimelines").and_then(|v| v.as_i64()), Some(4));
    }
    let diff = Command::new(bin)
        .args(["diff", p_base.to_str().unwrap(), s_path.to_str().unwrap(), "--json"])
        .output()
        .expect("diff");
    assert!(diff.status.success());
    let dv = parse_json(&String::from_utf8_lossy(&diff.stdout)).expect("parse diff");
    assert_eq!(dv.get("physicsTimelinesDelta").and_then(|v| v.as_i64()), Some(4));

    // 2. CLI `tendo optimize` on a dense 60fps baked rig -> shrinks >= 50% with < 1e-3 transform error!
    let mut skel = SkeletonData::new("dense_cli");
    let r = skel.add_bone(BoneData::new("root", None).with_length(20.0));
    let arm = skel.add_bone(BoneData::new("arm", Some(r)).with_pos(20.0, 0.0).with_length(24.0));
    skel.compute_bind_poses();
    let mut clip = AnimationClip::new("swing", 1.0, false);
    let mut r_frames = Vec::new();
    for i in 0..=60 {
        let t = i as f32 / 60.0;
        let deg = if i <= 30 {
            (i as f32 / 30.0) * 90.0
        } else {
            ((60 - i) as f32 / 30.0) * 90.0
        };
        r_frames.push(ScalarKeyframe::new(t, deg, Curve::Linear));
    }
    clip.add_rotate(arm, r_frames);
    let dense_rig = RigAsset {
        skeleton: skel,
        constraints: ConstraintRig::default(),
        physics_chains: Vec::new(),
        animations: vec![clip],
    };
    let dense_skel = dir.join("dense.skel");
    let opt_skel = dir.join("opt.skel");
    let raw_bytes = tendo::spine_skel::export_spine_skel(&dense_rig);
    fs::write(&dense_skel, &raw_bytes).unwrap();

    let opt_out = Command::new(bin)
        .args([
            "optimize",
            dense_skel.to_str().unwrap(),
            "--out",
            opt_skel.to_str().unwrap(),
            "--tolerance",
            "0.001",
            "--json",
        ])
        .output()
        .expect("run optimize");
    assert!(opt_out.status.success(), "optimize failed: {}", String::from_utf8_lossy(&opt_out.stderr));
    let ov = parse_json(&String::from_utf8_lossy(&opt_out.stdout)).expect("parse optimize json");
    let ratio = ov.get("reductionRatio").and_then(|v| v.as_f64()).unwrap_or(0.0);
    assert!(ratio >= 0.90, "expected >= 90% reduction on dense linear bake, got {ratio}");
    let opt_bytes = fs::read(&opt_skel).unwrap();
    assert!(opt_bytes.len() < raw_bytes.len(), "optimized .skel must be smaller");

    let opt_rig = tendo::spine_skel::import_spine_skel(&opt_bytes, "opt_rt").unwrap();
    let mut p0 = SkeletonPose::from_data(&dense_rig.skeleton);
    let mut p1 = SkeletonPose::from_data(&opt_rig.skeleton);
    for step in 0..=24 {
        let t = step as f32 / 24.0;
        p0.set_to_setup_pose(&dense_rig.skeleton);
        p1.set_to_setup_pose(&opt_rig.skeleton);
        let ap = ApplyParams { time: t, alpha: 1.0, blend: MixBlend::Replace, bone_mask: None };
        dense_rig.animations[0].apply(&dense_rig.skeleton, &mut p0, None, ap);
        opt_rig.animations[0].apply(&opt_rig.skeleton, &mut p1, None, ap);
        p0.update_world_transforms(&dense_rig.skeleton);
        p1.update_world_transforms(&opt_rig.skeleton);
        assert!(
            p0.bones[arm].world_tip(24.0).distance(p1.bones[arm].world_tip(24.0)) < 1e-3,
            "transform mismatch at t={t}"
        );
    }

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn cli_blend_shortest_arc_subtree_mask_and_html5_crossfade_end_to_end() {
    use std::process::Command;
    use tendo::animation::{ApplyParams, MixBlend};
    use tendo::image::RgbaImage;
    use tendo::math::shortest_angle_delta_deg;
    use tendo::skeleton::SkeletonPose;

    let bin = env!("CARGO_BIN_EXE_tendo");
    let dir = std::env::temp_dir().join("tendo_v459_e2e");
    let _ = fs::remove_dir_all(&dir);
    let layers = dir.join("layers");
    fs::create_dir_all(&layers).unwrap();

    let mut body_img = RgbaImage::new(24, 24);
    body_img.fill([90, 180, 240, 255]);
    body_img.save_png(layers.join("body.png")).unwrap();

    let dsl = format!(
        "rig knight 96x96 fps=30 source={}
bone root 0,0 len=10
bone leg parent=root 0,-10 len=20
bone chest parent=root 0,12 len=16
bone arm parent=chest 16,0 len=18
slot body bone=chest layer=body
anim run duration=0.5 loop=true
  key leg.rotate 0=-30 0.5=30
  key arm.rotate 0=170 0.5=170
anim slash duration=0.5 loop=false
  key leg.rotate 0=60 0.5=60
  key arm.rotate 0=-170 0.5=-170
",
        layers.to_string_lossy().replace('\\', "/")
    );
    let dsl_path = dir.join("knight.tendo");
    fs::write(&dsl_path, &dsl).unwrap();

    // 1. CLI `tendo blend --from run --to slash --duration 0.25 --fps 40 --mask-bone chest --out blended.skel`
    let out_skel = dir.join("blended.skel");
    let b_out = Command::new(bin)
        .args([
            "blend",
            dsl_path.to_str().unwrap(),
            "--from",
            "run",
            "--to",
            "slash",
            "--duration",
            "0.25",
            "--fps",
            "40",
            "--mask-bone",
            "chest",
            "--out",
            out_skel.to_str().unwrap(),
        ])
        .output()
        .expect("run tendo blend");
    assert!(b_out.status.success(), "blend failed: {}", String::from_utf8_lossy(&b_out.stderr));

    let rt = tendo::spine_skel::import_spine_skel(&fs::read(&out_skel).unwrap(), "knight_rt").unwrap();
    let bi = rt.find_animation("run_to_slash").expect("run_to_slash present");
    let leg_i = rt.skeleton.find_bone("leg").unwrap();
    let arm_i = rt.skeleton.find_bone("arm").unwrap();

    // Sample midpoint t=0.125: arm crossed ±180° (shortest arc), leg stayed strictly on `run` (-15°)!
    let mut pose = SkeletonPose::from_data(&rt.skeleton);
    rt.animations[bi].apply(
        &rt.skeleton,
        &mut pose,
        None,
        ApplyParams { time: 0.125, alpha: 1.0, blend: MixBlend::Replace, bone_mask: None },
    );
    assert!(
        (pose.bones[arm_i].rotation.abs() - 180.0).abs() < 1e-2,
        "CLI blended arm midpoint must cross ±180°, got {}",
        pose.bones[arm_i].rotation
    );
    assert!(
        shortest_angle_delta_deg(pose.bones[leg_i].rotation, -15.0).abs() < 1e-2,
        "CLI masked leg must stay on run (-15°), got {}",
        pose.bones[leg_i].rotation
    );

    // 2. HTML5 preview on multi-anim rig embeds anim selector + Crossfade control (zero CDN!)
    let html_dir = dir.join("html_out");
    let h_out = Command::new(bin)
        .args(["build", dsl_path.to_str().unwrap(), "--out", html_dir.to_str().unwrap(), "--anim", "run", "--fps", "12", "--ssaa", "1", "--formats", "html"])
        .output()
        .expect("build html");
    assert!(h_out.status.success(), "html build failed: {}", String::from_utf8_lossy(&h_out.stderr));
    let html = fs::read_to_string(html_dir.join("knight_run_preview.html")).unwrap();
    assert!(html.contains("anim-select") && html.contains("xf-select") && html.contains("\"slash\""));
    assert!(!html.contains("http://") && !html.contains("https://"));

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn cli_skin_bake_multi_skin_render_and_texturepacker_aseprite_sheets_end_to_end() {
    use std::process::Command;
    use tendo::animation::{AnimationClip, Curve, RigAsset, ScalarKeyframe};
    use tendo::atlas::pack_atlas;
    use tendo::constraints::ConstraintRig;
    use tendo::image::{LayerImage, RgbaImage};
    use tendo::json::parse_json;
    use tendo::math::Color;
    use tendo::skeleton::{Attachment, BoneData, RegionAttachment, SkeletonData, Skin, SlotData};

    let bin = env!("CARGO_BIN_EXE_tendo");
    let dir = std::env::temp_dir().join("tendo_v4510_e2e");
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();

    // Build an RPG hero with base body + 3 named equipment skins (red_helm, gold_sword, blue_sword)
    let mk_img = |col: [u8; 4]| {
        let mut im = RgbaImage::new(24, 24);
        im.fill(col);
        im
    };
    let layers = vec![
        LayerImage { name: "body".into(), offset_x: 0, offset_y: 0, opacity: 1.0, visible: true, image: mk_img([90, 90, 90, 255]) },
        LayerImage { name: "red_helm".into(), offset_x: 0, offset_y: 0, opacity: 1.0, visible: true, image: mk_img([235, 45, 45, 255]) },
        LayerImage { name: "blue_sword".into(), offset_x: 0, offset_y: 0, opacity: 1.0, visible: true, image: mk_img([40, 120, 245, 255]) },
        LayerImage { name: "gold_sword".into(), offset_x: 0, offset_y: 0, opacity: 1.0, visible: true, image: mk_img([245, 210, 40, 255]) },
    ];
    let atlas = pack_atlas("rpg.png", &layers, 2, false, false).unwrap();
    atlas.save(&dir, "rpg.atlas").unwrap();

    let mut skel = SkeletonData::new("rpg");
    skel.width = 64.0;
    skel.height = 64.0;
    let root = skel.add_bone(BoneData::new("root", None).with_length(16.0));
    skel.add_slot(SlotData::new("body", root));
    skel.add_slot(SlotData::new("helm", root));
    skel.add_slot(SlotData::new("weapon", root));
    let mk_reg = |name: &str, region: &str, x: f32, y: f32| {
        Attachment::Region(RegionAttachment {
            name: name.into(),
            region_name: region.into(),
            x,
            y,
            rotation: 0.0,
            scale_x: 1.0,
            scale_y: 1.0,
            width: 16.0,
            height: 16.0,
            color: Color::WHITE,
        })
    };
    skel.default_skin.insert("body", mk_reg("body", "body", 0.0, 0.0));
    let mut s_helm = Skin::new("helm_pack");
    s_helm.insert("helm", mk_reg("helm", "red_helm", 0.0, 18.0));
    s_helm.insert("weapon", mk_reg("weapon", "blue_sword", 18.0, 0.0));
    skel.add_skin(s_helm);
    let mut s_gold = Skin::new("gold_pack");
    s_gold.insert("weapon", mk_reg("weapon", "gold_sword", 18.0, 0.0));
    skel.add_skin(s_gold);
    let mut s_extra = Skin::new("unused_pack");
    s_extra.insert("helm", mk_reg("helm", "blue_sword", 0.0, 18.0));
    skel.add_skin(s_extra);
    skel.compute_bind_poses();

    let mut clip = AnimationClip::new("idle", 0.4, true);
    clip.add_rotate(root, vec![ScalarKeyframe::new(0.0, 0.0, Curve::Linear), ScalarKeyframe::new(0.4, 10.0, Curve::Linear)]);
    let rig = RigAsset {
        skeleton: skel,
        constraints: ConstraintRig::default(),
        physics_chains: Vec::new(),
        animations: vec![clip],
    };
    let in_json = dir.join("rpg.json");
    fs::write(&in_json, tendo::spine_io::export_spine_json_value(&rig).to_json_string(true)).unwrap();

    // 1. CLI `tendo skin-bake --skins "helm_pack,gold_pack" --name paladin --prune --out baked.skel`
    let baked_skel = dir.join("baked.skel");
    let sb = Command::new(bin)
        .args([
            "skin-bake",
            in_json.to_str().unwrap(),
            "--skins",
            "helm_pack,gold_pack",
            "--name",
            "paladin",
            "--prune",
            "--out",
            baked_skel.to_str().unwrap(),
        ])
        .output()
        .expect("run skin-bake");
    assert!(sb.status.success(), "skin-bake failed: {}", String::from_utf8_lossy(&sb.stderr));
    let rt = tendo::spine_skel::import_spine_skel(&fs::read(&baked_skel).unwrap(), "rpg_rt").unwrap();
    assert_eq!(rt.skeleton.skins.len(), 1);
    assert_eq!(rt.skeleton.skins[0].name, "paladin");
    match rt.skeleton.get_attachment(Some("paladin"), "weapon", "weapon") {
        Some(Attachment::Region(r)) => assert_eq!(r.region_name, "gold_sword"),
        other => panic!("expected gold_sword override, got {other:?}"),
    }

    // 2. CLI `tendo render-spine --skin "helm_pack,gold_pack" --autocrop --sheet-format all`
    let render_dir = dir.join("render_out");
    let rs = Command::new(bin)
        .args([
            "render-spine",
            in_json.to_str().unwrap(),
            "--atlas",
            dir.join("rpg.atlas").to_str().unwrap(),
            "--out",
            render_dir.to_str().unwrap(),
            "--skin",
            "helm_pack,gold_pack",
            "--fps",
            "20",
            "--ssaa",
            "1",
            "--autocrop",
            "--sheet-format",
            "all",
            "--formats",
            "sheet",
        ])
        .output()
        .expect("run render-spine --skin --sheet-format all");
    assert!(rs.status.success(), "render-spine failed: {}", String::from_utf8_lossy(&rs.stderr));

    let tp_text = fs::read_to_string(render_dir.join("rpg_idle_texturepacker.json")).unwrap();
    let ase_text = fs::read_to_string(render_dir.join("rpg_idle_aseprite.json")).unwrap();
    let tp_v = parse_json(&tp_text).expect("parse texturepacker");
    let ase_v = parse_json(&ase_text).expect("parse aseprite");
    assert!(tp_v.get("frames").and_then(|v| v.get("idle_0000.png")).is_some());
    assert!(tp_v.get("animations").and_then(|v| v.get("idle")).is_some());
    let ftags = ase_v.get("meta").and_then(|v| v.get("frameTags")).and_then(|v| v.as_array()).unwrap();
    assert_eq!(ftags.len(), 1);
    assert_eq!(ftags[0].get("name").and_then(|v| v.as_str()), Some("idle"));

    // Confirm rendered spritesheet actually contains golden pixels from gold_sword AND red pixels from red_helm!
    let sheet_img = RgbaImage::load_png(render_dir.join("rpg_idle_spritesheet.png")).unwrap();
    let mut has_gold = false;
    let mut has_red = false;
    for px in sheet_img.data.chunks_exact(4) {
        if px[3] > 200 && px[0] > 200 && px[1] > 170 && px[2] < 90 {
            has_gold = true;
        }
        if px[3] > 200 && px[0] > 200 && px[1] < 90 && px[2] < 90 {
            has_red = true;
        }
    }
    assert!(has_gold && has_red, "multi-skin render must contain both red_helm and gold_sword pixels");

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn cli_dragonbones_5_5_migration_and_motion_qa_audit_end_to_end() {
    use std::process::Command;
    use tendo::json::parse_json;

    let bin = env!("CARGO_BIN_EXE_tendo");
    let dir = std::env::temp_dir().join("tendo_v4511_e2e");
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();

    // Multi-bone DragonBones 5.5 asset with intentional loop seam pop + dead leaf bone
    let db_json = r#"{
        "frameRate": 30,
        "name": "mecha_db",
        "version": "5.5",
        "armature": [{
            "type": "Armature",
            "frameRate": 30,
            "name": "mecha_bot",
            "aabb": { "x": -64, "y": -64, "width": 128, "height": 128 },
            "bone": [
                { "name": "root", "transform": { "x": 0, "y": 12 } },
                { "name": "arm", "parent": "root", "length": 36, "transform": { "x": 10, "y": -15, "skX": 45, "skY": 45 } },
                { "name": "dead_antenna", "parent": "root", "length": 8, "transform": { "x": 0, "y": -30 } }
            ],
            "slot": [
                { "name": "arm_slot", "parent": "arm", "displayIndex": 0 }
            ],
            "skin": [{
                "name": "",
                "slot": [{
                    "name": "arm_slot",
                    "display": [{ "name": "arm_tex", "type": "image", "transform": { "x": 18, "y": 4 } }]
                }]
            }],
            "animation": [{
                "duration": 30,
                "playTimes": 0,
                "name": "punch_pop",
                "bone": [{
                    "name": "arm",
                    "rotateFrame": [
                        { "duration": 15, "tweenEasing": 0, "rotate": 0 },
                        { "duration": 15, "tweenEasing": 0, "rotate": 60 },
                        { "duration": 0, "rotate": 60 }
                    ]
                }]
            }]
        }]
    }"#;
    let db_path = dir.join("mecha_ske.json");
    fs::write(&db_path, db_json).unwrap();

    // 1. `tendo inspect` auto-detects DragonBones 5.5 & emits `motionQa` with loopPop=true + deadBones=["dead_antenna"]
    let ins = Command::new(bin)
        .args(["inspect", db_path.to_str().unwrap(), "--json"])
        .output()
        .expect("inspect dragonbones");
    assert!(ins.status.success(), "inspect failed: {}", String::from_utf8_lossy(&ins.stderr));
    let iv = parse_json(&String::from_utf8_lossy(&ins.stdout)).expect("parse inspect json");
    assert_eq!(iv.get("name").and_then(|v| v.as_str()), Some("mecha_bot"));
    assert_eq!(iv.get("bones").and_then(|v| v.as_i64()), Some(3));
    let qa = iv.get("motionQa").expect("motionQa present");
    assert_eq!(qa.get("loopPop").and_then(|v| v.as_bool()), Some(true));
    let dead = qa.get("deadBones").and_then(|v| v.as_array()).expect("deadBones");
    assert_eq!(dead.len(), 1);
    assert_eq!(dead[0].as_str(), Some("dead_antenna"));

    // 2. 1-command migration via `tendo build mecha_ske.json --formats spine,skel`
    let dist = dir.join("migrated");
    let b_out = Command::new(bin)
        .args(["build", db_path.to_str().unwrap(), "--out", dist.to_str().unwrap(), "--formats", "spine,skel"])
        .output()
        .expect("migrate dragonbones");
    assert!(b_out.status.success(), "build dragonbones failed: {}", String::from_utf8_lossy(&b_out.stderr));

    let sp_json = fs::read_to_string(dist.join("mecha_bot.json")).unwrap();
    tendo::spine_io::validate_spine_json(&sp_json).expect("migrated Spine JSON valid");
    let rt = tendo::spine_skel::import_spine_skel(&fs::read(dist.join("mecha_bot.skel")).unwrap(), "rt").unwrap();
    // Exact Y-up + CCW verification: root y=-12, arm y=+15 & rot=-45, keyframe t=0.5s rot=-60
    assert!((rt.skeleton.bones[0].y - (-12.0)).abs() < 1e-4);
    assert!((rt.skeleton.bones[1].y - 15.0).abs() < 1e-4);
    assert!((rt.skeleton.bones[1].rotation - (-45.0)).abs() < 1e-4);
    assert!((rt.animations[0].bone_rotate[0].frames[1].time - 0.5).abs() < 1e-4);
    assert!((rt.animations[0].bone_rotate[0].frames[1].value - (-60.0)).abs() < 1e-4);

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn cli_retime_speed_reverse_heal_loop_and_events_cue_sheet_end_to_end() {
    use std::process::Command;
    use tendo::animation::{AnimationClip, EventKeyframe, RigAsset, ScalarKeyframe, Vec2Keyframe, Curve};
    use tendo::constraints::ConstraintRig;
    use tendo::json::parse_json;
    use tendo::skeleton::{BoneData, EventData, SkeletonData};
    use tendo::spine_io::export_spine_json_value;

    let bin = env!("CARGO_BIN_EXE_tendo");
    let dir = std::env::temp_dir().join("tendo_e2e_v4512_retime_events");
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();

    let mut skel = SkeletonData::new("ninja");
    let root = skel.add_bone(BoneData::new("root", None));
    let sword = skel.add_bone(BoneData::new("sword", Some(root)).with_length(48.0));
    skel.compute_bind_poses();
    let mut ev_hit = EventData::new("slash_hit");
    ev_hit.audio_path = Some("sfx/blade_cut.wav".into());
    skel.events.push(ev_hit);

    let mut clip = AnimationClip::new("combo", 1.0, true);
    clip.add_rotate(
        sword,
        vec![
            ScalarKeyframe::new(0.0, -40.0, Curve::EASE_IN_OUT),
            ScalarKeyframe::new(0.5, 80.0, Curve::Linear),
            ScalarKeyframe::new(1.0, 25.0, Curve::Linear), // intentional 65 deg loop pop!
        ],
    );
    clip.add_translate(
        sword,
        vec![
            Vec2Keyframe::new(0.0, 0.0, 0.0, Curve::Linear),
            Vec2Keyframe::new(1.0, 14.0, -6.0, Curve::Linear), // intentional pos pop!
        ],
    );
    clip.events.push(EventKeyframe::new(0.25, "slash_hit").with_int(42).with_string("crit"));
    clip.events.push(EventKeyframe::new(0.75, "slash_hit").with_int(99).with_string("finisher"));

    let rig = RigAsset {
        skeleton: skel,
        constraints: ConstraintRig::default(),
        physics_chains: Vec::new(),
        animations: vec![clip],
    };
    let in_json = dir.join("ninja.json");
    fs::write(&in_json, export_spine_json_value(&rig).to_json_string(true)).unwrap();

    // 1. `tendo retime --speed 2 --reverse --heal-loop` -> `.skel`
    let out_skel = dir.join("ninja_retimed.skel");
    let rt_out = Command::new(bin)
        .args([
            "retime",
            in_json.to_str().unwrap(),
            "--clip",
            "combo",
            "--speed",
            "2",
            "--reverse",
            "--heal-loop",
            "--out",
            out_skel.to_str().unwrap(),
        ])
        .output()
        .expect("run tendo retime");
    assert!(rt_out.status.success(), "retime failed: {}", String::from_utf8_lossy(&rt_out.stderr));

    // 2. `tendo inspect --json` confirms duration=0.5s AND healed loopPop=false!
    let ins = Command::new(bin)
        .args(["inspect", out_skel.to_str().unwrap(), "--json"])
        .output()
        .expect("inspect retimed skel");
    assert!(ins.status.success(), "inspect failed: {}", String::from_utf8_lossy(&ins.stderr));
    let iv = parse_json(&String::from_utf8_lossy(&ins.stdout)).expect("parse inspect json");
    let anims = iv.get("animations").and_then(|v| v.as_array()).unwrap();
    let dur = anims[0].get("duration").and_then(|v| v.as_f64()).unwrap();
    assert!((dur - 0.5).abs() < 1e-4, "expected 0.5s duration, got {dur}");
    let qa = iv.get("motionQa").unwrap();
    assert_eq!(qa.get("loopPop").and_then(|v| v.as_bool()), Some(false));

    // 3. `tendo events --fps 60 --format json` & `--format csv` on retimed+reversed `.skel`
    // Original events at 0.25 ("crit") & 0.75 ("finisher") scaled 0.5 -> 0.125 & 0.375, reversed -> 0.125 ("finisher") & 0.375 ("crit")
    let ev_json = Command::new(bin)
        .args(["events", out_skel.to_str().unwrap(), "--fps", "60", "--format", "json"])
        .output()
        .expect("run tendo events json");
    assert!(ev_json.status.success(), "events json failed: {}", String::from_utf8_lossy(&ev_json.stderr));
    let ej = parse_json(&String::from_utf8_lossy(&ev_json.stdout)).expect("parse events json");
    assert_eq!(ej.get("count").and_then(|v| v.as_i64()), Some(2));
    let rows = ej.get("events").and_then(|v| v.as_array()).unwrap();
    assert_eq!(rows[0].get("string").and_then(|v| v.as_str()), Some("finisher"));
    assert_eq!(rows[0].get("frame").and_then(|v| v.as_i64()), Some(8)); // round(0.125 * 60) = 8
    assert_eq!(rows[0].get("audio").and_then(|v| v.as_str()), Some("sfx/blade_cut.wav"));
    assert_eq!(rows[1].get("string").and_then(|v| v.as_str()), Some("crit"));
    assert_eq!(rows[1].get("frame").and_then(|v| v.as_i64()), Some(23)); // round(0.375 * 60) = 23

    let ev_csv = Command::new(bin)
        .args(["events", out_skel.to_str().unwrap(), "--fps", "60", "--format", "csv"])
        .output()
        .expect("run tendo events csv");
    assert!(ev_csv.status.success());
    let csv_s = String::from_utf8_lossy(&ev_csv.stdout);
    assert!(csv_s.starts_with("clip,time_sec,frame,event,int,float,string,audio\n"));
    assert!(csv_s.contains("combo,0.125000,8,slash_hit,99,0.000000,finisher,sfx/blade_cut.wav"));
    assert!(csv_s.contains("combo,0.375000,23,slash_hit,42,0.000000,crit,sfx/blade_cut.wav"));

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn cli_retarget_cross_proportion_and_hitboxes_table_end_to_end() {
    use std::process::Command;
    use tendo::animation::{AnimationClip, Curve, RigAsset, ScalarKeyframe, Vec2Keyframe};
    use tendo::constraints::ConstraintRig;
    use tendo::json::parse_json;
    use tendo::math::Vec2;
    use tendo::skeleton::{
        Attachment, BoneData, BoundingBoxAttachment, PointAttachment, SkeletonData, SlotData,
    };
    use tendo::spine_io::export_spine_json_value;

    let bin = env!("CARGO_BIN_EXE_tendo");
    let dir = std::env::temp_dir().join("tendo_e2e_v4513_retarget_hitboxes");
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();

    // Source rig: short hero (length 25) with walk stride + arm swing + extra cloak bone
    let mut src_skel = SkeletonData::new("short_hero");
    let sr = src_skel.add_bone(BoneData::new("root", None));
    let sa = src_skel.add_bone(BoneData::new("arm_r", Some(sr)).with_pos(0.0, 20.0).with_length(25.0));
    let sc = src_skel.add_bone(BoneData::new("extra_cloak", Some(sr)).with_length(20.0));
    src_skel.compute_bind_poses();
    let mut clip = AnimationClip::new("strike", 0.5, false);
    clip.add_translate(
        sr,
        vec![
            Vec2Keyframe::new(0.0, 0.0, 0.0, Curve::Linear),
            Vec2Keyframe::new(0.5, 10.0, 4.0, Curve::Linear),
        ],
    );
    clip.add_rotate(
        sa,
        vec![
            ScalarKeyframe::new(0.0, 0.0, Curve::Linear),
            ScalarKeyframe::new(0.5, 90.0, Curve::Linear),
        ],
    );
    clip.add_rotate(sc, vec![ScalarKeyframe::new(0.0, 20.0, Curve::Linear)]);
    let src_rig = RigAsset {
        skeleton: src_skel,
        constraints: ConstraintRig::default(),
        physics_chains: Vec::new(),
        animations: vec![clip],
    };

    // Destination rig: 2x taller giant (length 50) with renamed weapon_arm + BoundingBox + Point socket
    let mut dst_skel = SkeletonData::new("giant_boss");
    let dr = dst_skel.add_bone(BoneData::new("root", None));
    let da = dst_skel.add_bone(BoneData::new("weapon_arm", Some(dr)).with_pos(0.0, 40.0).with_length(50.0));
    let mut sd_hb = SlotData::new("axe_hitbox", da);
    sd_hb.attachment = Some("axe_poly".into());
    let mut sd_pt = SlotData::new("axe_tip", da);
    sd_pt.attachment = Some("tip_pt".into());
    dst_skel.add_slot(sd_hb);
    dst_skel.add_slot(sd_pt);
    dst_skel.default_skin.insert(
        "axe_hitbox",
        Attachment::BoundingBox(BoundingBoxAttachment {
            name: "axe_poly".into(),
            vertices: vec![
                Vec2::new(0.0, -10.0),
                Vec2::new(50.0, -10.0),
                Vec2::new(50.0, 10.0),
                Vec2::new(0.0, 10.0),
            ],
            weights: Vec::new(),
        }),
    );
    dst_skel.default_skin.insert(
        "axe_tip",
        Attachment::Point(PointAttachment::new("tip_pt", 50.0, 0.0, 0.0)),
    );
    dst_skel.compute_bind_poses();
    let dst_rig = RigAsset {
        skeleton: dst_skel,
        constraints: ConstraintRig::default(),
        physics_chains: Vec::new(),
        animations: Vec::new(),
    };

    let src_json = dir.join("src.json");
    let dst_json = dir.join("dst.json");
    let out_skel = dir.join("giant_strike.skel");
    let hb_json = dir.join("hitboxes.json");
    fs::write(&src_json, export_spine_json_value(&src_rig).to_json_string(true)).unwrap();
    fs::write(&dst_json, export_spine_json_value(&dst_rig).to_json_string(true)).unwrap();

    // 1. `tendo retarget` with `--map arm_r=weapon_arm --scale-translations --json`
    let rt_out = Command::new(bin)
        .args([
            "retarget",
            src_json.to_str().unwrap(),
            "--onto",
            dst_json.to_str().unwrap(),
            "--clip",
            "strike",
            "--map",
            "arm_r=weapon_arm",
            "--scale-translations",
            "--out",
            out_skel.to_str().unwrap(),
            "--json",
        ])
        .output()
        .expect("run tendo retarget");
    assert!(rt_out.status.success(), "retarget failed: {}", String::from_utf8_lossy(&rt_out.stderr));
    let rv = parse_json(&String::from_utf8_lossy(&rt_out.stdout)).expect("parse retarget json");
    assert!((rv.get("scaleRatio").and_then(|v| v.as_f64()).unwrap() - 2.0).abs() < 1e-4);
    assert_eq!(rv.get("skippedBones").and_then(|v| v.as_array()).map(<[_]>::len), Some(1));

    // Verify binary `.skel` has 2x root translation (20, 8) and 90 deg weapon_arm rotation
    let loaded = tendo::spine_skel::import_spine_skel(&fs::read(&out_skel).unwrap(), "rt").unwrap();
    assert!((loaded.animations[0].bone_translate[0].frames[1].x - 20.0).abs() < 1e-4);
    assert!((loaded.animations[0].bone_translate[0].frames[1].y - 8.0).abs() < 1e-4);
    assert!((loaded.animations[0].bone_rotate[0].frames[1].value - 90.0).abs() < 1e-4);

    // 2. `tendo hitboxes` on retargeted `.skel` -> verify world hitbox AABB + socket point
    let hb_out = Command::new(bin)
        .args([
            "hitboxes",
            out_skel.to_str().unwrap(),
            "--clip",
            "strike",
            "--fps",
            "20",
            "--out",
            hb_json.to_str().unwrap(),
        ])
        .output()
        .expect("run tendo hitboxes");
    assert!(hb_out.status.success(), "hitboxes failed: {}", String::from_utf8_lossy(&hb_out.stderr));
    let hv = parse_json(&fs::read_to_string(&hb_json).unwrap()).expect("parse hitboxes json");
    let clips = hv.get("clips").and_then(|v| v.as_array()).unwrap();
    assert_eq!(clips.len(), 1);
    let frames = clips[0].get("frames").and_then(|v| v.as_array()).unwrap();
    assert_eq!(frames.len(), 10);
    // Frame 0: root=(0,0), weapon_arm=(0,40), rot=0 -> aabb=[0, 30, 50, 50], tip=(50, 40, rot=0)
    let f0_hb = &frames[0].get("hitboxes").and_then(|v| v.as_array()).unwrap()[0];
    let aabb = f0_hb.get("aabb").and_then(|v| v.as_array()).unwrap();
    assert!((aabb[0].as_f64().unwrap() - 0.0).abs() < 1e-3);
    assert!((aabb[1].as_f64().unwrap() - 30.0).abs() < 1e-3);
    assert!((aabb[2].as_f64().unwrap() - 50.0).abs() < 1e-3);
    assert!((aabb[3].as_f64().unwrap() - 50.0).abs() < 1e-3);
    let f0_pt = &frames[0].get("points").and_then(|v| v.as_array()).unwrap()[0];
    assert!((f0_pt.get("x").and_then(|v| v.as_f64()).unwrap() - 50.0).abs() < 1e-3);
    assert!((f0_pt.get("y").and_then(|v| v.as_f64()).unwrap() - 40.0).abs() < 1e-3);

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn cli_scale_lod_rig_and_atlas_homothety_and_roundtrip_end_to_end() {
    use std::process::Command;
    use tendo::animation::{AnimationClip, Curve, RigAsset, ScalarKeyframe, Vec2Keyframe};
    use tendo::atlas::pack_atlas;
    use tendo::constraints::ConstraintRig;
    use tendo::image::{LayerImage, RgbaImage};
    use tendo::math::{Color, Vec2};
    use tendo::skeleton::{
        Attachment, BoneData, BoundingBoxAttachment, RegionAttachment, SkeletonData, SlotData,
    };
    use tendo::spine_io::export_spine_json_value;

    let bin = env!("CARGO_BIN_EXE_tendo");
    let dir = std::env::temp_dir().join("tendo_e2e_v4514_scale_lod");
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();

    let mut img = RgbaImage::new(64, 64);
    for y in 8..56 {
        for x in 12..52 {
            img.set_pixel(x, y, [80, 180, 240, 255]);
        }
    }
    let atlas = pack_atlas(
        "hero.png",
        &[LayerImage { name: "torso".into(), offset_x: 0, offset_y: 0, opacity: 1.0, visible: true, image: img }],
        4,
        true,
        false,
    )
    .unwrap();
    atlas.save(&dir, "hero.atlas").unwrap();

    let mut skel = SkeletonData::new("hero");
    let root = skel.add_bone(BoneData::new("root", None).with_pos(20.0, 10.0));
    let upper = skel.add_bone(BoneData::new("upper", Some(root)).with_pos(0.0, 40.0).with_rotation(45.0).with_length(60.0));
    let mut s_reg = SlotData::new("torso", upper);
    s_reg.attachment = Some("torso".into());
    let mut s_hb = SlotData::new("hb", upper);
    s_hb.attachment = Some("box".into());
    skel.add_slot(s_reg);
    skel.add_slot(s_hb);
    skel.default_skin.insert(
        "torso",
        Attachment::Region(RegionAttachment {
            name: "torso".into(),
            region_name: "torso".into(),
            x: 10.0,
            y: 4.0,
            rotation: 0.0,
            scale_x: 1.0,
            scale_y: 1.0,
            width: 40.0,
            height: 48.0,
            color: Color::WHITE,
        }),
    );
    skel.default_skin.insert(
        "hb",
        Attachment::BoundingBox(BoundingBoxAttachment {
            name: "box".into(),
            vertices: vec![Vec2::new(0.0, -8.0), Vec2::new(60.0, -8.0), Vec2::new(60.0, 8.0), Vec2::new(0.0, 8.0)],
            weights: Vec::new(),
        }),
    );
    skel.compute_bind_poses();
    let mut clip = AnimationClip::new("dash", 1.0, false);
    clip.add_translate(root, vec![Vec2Keyframe::new(0.0, 0.0, 0.0, Curve::Linear), Vec2Keyframe::new(1.0, 100.0, 20.0, Curve::Linear)]);
    clip.add_rotate(upper, vec![ScalarKeyframe::new(0.0, 0.0, Curve::Linear), ScalarKeyframe::new(1.0, 30.0, Curve::Linear)]);
    let rig = RigAsset { skeleton: skel, constraints: ConstraintRig::default(), physics_chains: Vec::new(), animations: vec![clip] };

    let in_json = dir.join("hero.json");
    let half_skel = dir.join("hero_05x.skel");
    let back_json = dir.join("hero_10x.json");
    fs::write(&in_json, export_spine_json_value(&rig).to_json_string(true)).unwrap();

    // 1. Scale 0.5x (both rig -> .skel AND atlas -> hero_05x.atlas + hero_05x.png)
    let out1 = Command::new(bin)
        .args([
            "scale",
            in_json.to_str().unwrap(),
            "--factor",
            "0.5",
            "--atlas",
            dir.join("hero.atlas").to_str().unwrap(),
            "--out",
            half_skel.to_str().unwrap(),
        ])
        .output()
        .expect("run tendo scale 0.5");
    assert!(out1.status.success(), "scale 0.5 failed: {}", String::from_utf8_lossy(&out1.stderr));
    assert!(dir.join("hero_05x.atlas").exists());
    assert!(dir.join("hero_05x.png").exists());

    let loaded_atlas = tendo::atlas::TextureAtlas::load_spine_atlas(dir.join("hero_05x.atlas")).unwrap();
    assert_eq!(loaded_atlas.image.width, (atlas.image.width as f32 * 0.5).round() as u32);
    assert_eq!(loaded_atlas.get_region("torso").unwrap().orig_width, 32);

    // 2. Scale 2.0x back from binary .skel -> JSON and confirm exact roundtrip identity (< 1e-4)
    let out2 = Command::new(bin)
        .args([
            "scale",
            half_skel.to_str().unwrap(),
            "--factor",
            "2.0",
            "--out",
            back_json.to_str().unwrap(),
        ])
        .output()
        .expect("run tendo scale 2.0");
    assert!(out2.status.success(), "scale 2.0 failed: {}", String::from_utf8_lossy(&out2.stderr));
    let back_rig = tendo::spine_io::import_spine_json(&fs::read_to_string(&back_json).unwrap(), "back").unwrap();
    assert!((back_rig.skeleton.bones[0].x - 20.0).abs() < 1e-4);
    assert!((back_rig.skeleton.bones[1].length - 60.0).abs() < 1e-4);
    assert!((back_rig.skeleton.bones[1].rotation - 45.0).abs() < 1e-4);
    assert!((back_rig.animations[0].bone_translate[0].frames[1].x - 100.0).abs() < 1e-4);

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn cli_bake_physics_deterministic_loop_and_rig_svg_diagram_end_to_end() {
    use std::process::Command;
    use tendo::animation::{AnimationClip, Curve, RigAsset, Vec2Keyframe};
    use tendo::constraints::ConstraintRig;
    use tendo::json::parse_json;
    use tendo::math::Vec2;
    use tendo::physics::PhysicsConstraintData;
    use tendo::skeleton::{
        Attachment, BoneData, BoundingBoxAttachment, PointAttachment, SkeletonData, SlotData,
    };
    use tendo::spine_io::export_spine_json_value;

    let bin = env!("CARGO_BIN_EXE_tendo");
    let dir = std::env::temp_dir().join("tendo_e2e_v4515_bake_physics_rig_svg");
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();

    let mut skel = SkeletonData::new("cloak_knight");
    let root = skel.add_bone(BoneData::new("root", None));
    let torso = skel.add_bone(BoneData::new("torso", Some(root)).with_pos(0.0, 35.0).with_length(40.0));
    let cloak = skel.add_bone(BoneData::new("cloak", Some(torso)).with_pos(0.0, 30.0).with_rotation(-90.0).with_length(50.0));
    let mut s_hb = SlotData::new("cloak_box", cloak);
    s_hb.attachment = Some("hb".into());
    let mut s_pt = SlotData::new("cloak_tip", cloak);
    s_pt.attachment = Some("tip".into());
    skel.add_slot(s_hb);
    skel.add_slot(s_pt);
    skel.default_skin.insert(
        "cloak_box",
        Attachment::BoundingBox(BoundingBoxAttachment {
            name: "hb".into(),
            vertices: vec![Vec2::new(0.0, -5.0), Vec2::new(45.0, -5.0), Vec2::new(45.0, 5.0)],
            weights: Vec::new(),
        }),
    );
    skel.default_skin.insert(
        "cloak_tip",
        Attachment::Point(PointAttachment::new("tip", 50.0, 0.0, 0.0)),
    );
    skel.compute_bind_poses();

    let mut phys = PhysicsConstraintData::new("cloak_wind", cloak);
    phys.inertia = 0.65;
    phys.strength = 50.0;
    phys.damping = 0.75;
    phys.wind = 0.7;
    phys.gravity = 0.4;
    let mut clip = AnimationClip::new("stride", 1.0, true);
    clip.add_translate(
        root,
        vec![
            Vec2Keyframe::new(0.0, 0.0, 0.0, Curve::EASE_IN_OUT),
            Vec2Keyframe::new(0.5, 24.0, 6.0, Curve::EASE_IN_OUT),
            Vec2Keyframe::new(1.0, 0.0, 0.0, Curve::Linear),
        ],
    );
    let mut c = ConstraintRig::default();
    c.physics.push(phys);
    let rig = RigAsset {
        skeleton: skel,
        constraints: c,
        physics_chains: Vec::new(),
        animations: vec![clip],
    };

    let in_json = dir.join("knight.json");
    let baked_skel = dir.join("knight_baked.skel");
    let out_svg = dir.join("knight_rig.svg");
    fs::write(&in_json, export_spine_json_value(&rig).to_json_string(true)).unwrap();

    // 1. `tendo rig-svg` emits clean vector blueprint on original physics rig
    let svg_out = Command::new(bin)
        .args(["rig-svg", in_json.to_str().unwrap(), "--clip", "stride", "--time", "0.25", "--out", out_svg.to_str().unwrap()])
        .output()
        .expect("run tendo rig-svg");
    assert!(svg_out.status.success(), "rig-svg failed: {}", String::from_utf8_lossy(&svg_out.stderr));
    let svg = fs::read_to_string(&out_svg).unwrap();
    assert!(svg.starts_with("<svg "));
    assert!(svg.contains("PHYS:cloak_wind"));
    assert!(svg.contains("<polygon "));
    assert!(svg.contains("tip"));

    // 2. `tendo bake-physics --strip-physics --json` -> deterministic `.skel`
    let bp_out = Command::new(bin)
        .args([
            "bake-physics",
            in_json.to_str().unwrap(),
            "--clip",
            "stride",
            "--fps",
            "30",
            "--warmup",
            "2",
            "--tolerance",
            "0.05",
            "--strip-physics",
            "--out",
            baked_skel.to_str().unwrap(),
            "--json",
        ])
        .output()
        .expect("run tendo bake-physics");
    assert!(bp_out.status.success(), "bake-physics failed: {}", String::from_utf8_lossy(&bp_out.stderr));
    let bpj = parse_json(&String::from_utf8_lossy(&bp_out.stdout)).expect("parse bake-physics json");
    assert_eq!(bpj.get("strippedPhysics").and_then(|v| v.as_bool()), Some(true));

    // 3. `tendo inspect --json` confirms 0 physics constraints left AND loopPop=false!
    let ins = Command::new(bin)
        .args(["inspect", baked_skel.to_str().unwrap(), "--json"])
        .output()
        .expect("inspect baked skel");
    assert!(ins.status.success());
    let iv = parse_json(&String::from_utf8_lossy(&ins.stdout)).unwrap();
    assert_eq!(iv.get("constraints").and_then(|v| v.get("physics")).and_then(|v| v.as_i64()), Some(0));
    assert_eq!(iv.get("motionQa").and_then(|v| v.get("loopPop")).and_then(|v| v.as_bool()), Some(false));

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn cli_spine_38_export_and_validate_ci_gate_end_to_end() {
    use std::process::Command;
    use tendo::animation::{AnimationClip, Curve, RigAsset, ScalarKeyframe};
    use tendo::constraints::ConstraintRig;
    use tendo::json::parse_json;
    use tendo::math::Color;
    use tendo::physics::PhysicsConstraintData;
    use tendo::skeleton::{Attachment, BlendMode, BoneData, RegionAttachment, SkeletonData, SlotData};
    use tendo::spine_io::export_spine_json_value;

    let bin = env!("CARGO_BIN_EXE_tendo");
    let dir = std::env::temp_dir().join("tendo_e2e_v4516_spine38_validate");
    let _ = fs::remove_dir_all(&dir);
    let scan_dir = dir.join("rigs");
    fs::create_dir_all(&scan_dir).unwrap();

    let mk_reg = |n: &str| {
        Attachment::Region(RegionAttachment {
            name: n.into(),
            region_name: n.into(),
            x: 0.0,
            y: 0.0,
            rotation: 0.0,
            scale_x: 1.0,
            scale_y: 1.0,
            width: 20.0,
            height: 20.0,
            color: Color::WHITE,
        })
    };

    // Rig A: Clean 1-draw-call looped rig with physics -> bake-physics --strip-physics --spine-version 3.8!
    let mut s_good = SkeletonData::new("good_hero");
    let gr = s_good.add_bone(BoneData::new("root", None).with_length(20.0));
    let ga = s_good.add_bone(BoneData::new("cape", Some(gr)).with_length(35.0));
    let mut gs = SlotData::new("cape_slot", ga);
    gs.attachment = Some("cape_img".into());
    s_good.add_slot(gs);
    s_good.default_skin.insert("cape_slot", mk_reg("cape_img"));
    s_good.compute_bind_poses();
    let mut gclip = AnimationClip::new("idle", 1.0, true);
    gclip.add_rotate(
        gr,
        vec![
            ScalarKeyframe::new(0.0, 0.0, Curve::EASE_IN_OUT),
            ScalarKeyframe::new(0.5, 12.0, Curve::EASE_IN_OUT),
            ScalarKeyframe::new(1.0, 0.0, Curve::Linear),
        ],
    );
    let mut gc = ConstraintRig::default();
    gc.physics.push(PhysicsConstraintData::new("cape_phys", ga));
    let good_rig = RigAsset { skeleton: s_good, constraints: gc, physics_chains: Vec::new(), animations: vec![gclip] };
    let good_in = dir.join("good_in.json");
    let good_38 = scan_dir.join("good_38.json");
    fs::write(&good_in, export_spine_json_value(&good_rig).to_json_string(true)).unwrap();

    let bp38 = Command::new(bin)
        .args([
            "bake-physics",
            good_in.to_str().unwrap(),
            "--clip",
            "idle",
            "--strip-physics",
            "--spine-version",
            "3.8",
            "--out",
            good_38.to_str().unwrap(),
        ])
        .output()
        .expect("bake-physics --spine-version 3.8");
    assert!(bp38.status.success(), "bake-physics 3.8 failed: {}", String::from_utf8_lossy(&bp38.stderr));
    let j38 = parse_json(&fs::read_to_string(&good_38).unwrap()).unwrap();
    assert_eq!(j38.get("skeleton").and_then(|s| s.get("spine")).and_then(|v| v.as_str()), Some("3.8.99"));
    assert!(j38.get("physics").is_none());

    // Validate passing single file -> exit 0!
    let val_ok = Command::new(bin)
        .args(["validate", good_38.to_str().unwrap(), "--max-draw-calls", "2", "--strict", "--json"])
        .output()
        .expect("validate ok");
    assert!(val_ok.status.success(), "validate should pass: {}", String::from_utf8_lossy(&val_ok.stdout));
    let vok = parse_json(&String::from_utf8_lossy(&val_ok.stdout)).unwrap();
    assert_eq!(vok.get("passed").and_then(|v| v.as_bool()), Some(true));

    // Rig B: 5-draw-call blend-mode ping-pong + loop seam pop -> validate directory MUST exit non-zero!
    let mut s_bad = SkeletonData::new("heavy_boss");
    let br = s_bad.add_bone(BoneData::new("root", None).with_length(20.0));
    for (i, bm) in [BlendMode::Normal, BlendMode::Additive, BlendMode::Normal, BlendMode::Multiply, BlendMode::Screen].iter().enumerate() {
        let nm = format!("s{i}");
        let mut sd = SlotData::new(&nm, br);
        sd.blend = *bm;
        sd.attachment = Some(nm.clone());
        s_bad.add_slot(sd);
        s_bad.default_skin.insert(&nm, mk_reg(&nm));
    }
    s_bad.compute_bind_poses();
    let mut bclip = AnimationClip::new("bad_loop", 1.0, true);
    bclip.add_rotate(br, vec![ScalarKeyframe::new(0.0, 0.0, Curve::Linear), ScalarKeyframe::new(1.0, 40.0, Curve::Linear)]);
    let bad_rig = RigAsset { skeleton: s_bad, constraints: ConstraintRig::default(), physics_chains: Vec::new(), animations: vec![bclip] };
    fs::write(scan_dir.join("bad_boss.json"), export_spine_json_value(&bad_rig).to_json_string(true)).unwrap();

    let val_fail = Command::new(bin)
        .args(["validate", scan_dir.to_str().unwrap(), "--max-draw-calls", "3", "--json"])
        .output()
        .expect("validate dir fail");
    assert!(!val_fail.status.success(), "validate dir must exit non-zero on budget + loop violations");
    let vfj = parse_json(&String::from_utf8_lossy(&val_fail.stdout)).unwrap();
    assert_eq!(vfj.get("checked").and_then(|v| v.as_i64()), Some(2));
    assert_eq!(vfj.get("failed").and_then(|v| v.as_i64()), Some(1));
    assert_eq!(vfj.get("passed").and_then(|v| v.as_bool()), Some(false));

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn cli_merge_clips_multi_from_overwrite_keep_drop_end_to_end() {
    use std::process::Command;
    use tendo::animation::{AnimationClip, Curve, RigAsset, ScalarKeyframe};
    use tendo::constraints::ConstraintRig;
    use tendo::json::parse_json;
    use tendo::skeleton::{BoneData, SkeletonData};
    use tendo::spine_io::export_spine_json_value;

    let bin = env!("CARGO_BIN_EXE_tendo");
    let dir = std::env::temp_dir().join("tendo_e2e_v4517_merge_clips");
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();

    let mk_skel = |swap: bool| {
        let mut s = SkeletonData::new("hero");
        let r = s.add_bone(BoneData::new("root", None));
        if swap {
            s.add_bone(BoneData::new("leg", Some(r)).with_length(30.0));
            s.add_bone(BoneData::new("arm", Some(r)).with_length(25.0));
        } else {
            s.add_bone(BoneData::new("arm", Some(r)).with_length(25.0));
            s.add_bone(BoneData::new("leg", Some(r)).with_length(30.0));
        }
        s.compute_bind_poses();
        s
    };

    let mut c_idle = AnimationClip::new("idle", 1.0, true);
    c_idle.add_rotate(1, vec![ScalarKeyframe::new(0.0, 5.0, Curve::Linear)]);
    let base_rig = RigAsset { skeleton: mk_skel(false), constraints: ConstraintRig::default(), physics_chains: Vec::new(), animations: vec![c_idle] };

    // Animator 1 (swapped bone order!): `run` on leg(1->base 2) + duplicate `idle`
    let mut c_run = AnimationClip::new("run", 0.8, true);
    c_run.add_rotate(1, vec![ScalarKeyframe::new(0.4, 35.0, Curve::Linear)]);
    let mut c_dup = AnimationClip::new("idle", 1.0, true);
    c_dup.add_rotate(2, vec![ScalarKeyframe::new(0.0, 88.0, Curve::Linear)]);
    let loco_rig = RigAsset { skeleton: mk_skel(true), constraints: ConstraintRig::default(), physics_chains: Vec::new(), animations: vec![c_run, c_dup] };

    // Animator 2: `slash` + `debug_temp`
    let mut c_slash = AnimationClip::new("slash", 0.5, false);
    c_slash.add_rotate(1, vec![ScalarKeyframe::new(0.25, -60.0, Curve::Linear)]);
    let c_dbg = AnimationClip::new("debug_temp", 0.2, false);
    let combat_rig = RigAsset { skeleton: mk_skel(false), constraints: ConstraintRig::default(), physics_chains: Vec::new(), animations: vec![c_slash, c_dbg] };

    let base_p = dir.join("base.json");
    let loco_p = dir.join("loco.json");
    let combat_p = dir.join("combat.json");
    let out_skel = dir.join("merged.skel");
    fs::write(&base_p, export_spine_json_value(&base_rig).to_json_string(true)).unwrap();
    fs::write(&loco_p, export_spine_json_value(&loco_rig).to_json_string(true)).unwrap();
    fs::write(&combat_p, export_spine_json_value(&combat_rig).to_json_string(true)).unwrap();

    let out = Command::new(bin)
        .args([
            "merge-clips",
            base_p.to_str().unwrap(),
            "--from",
            loco_p.to_str().unwrap(),
            "--from",
            combat_p.to_str().unwrap(),
            "--drop",
            "debug_temp",
            "--out",
            out_skel.to_str().unwrap(),
            "--json",
        ])
        .output()
        .expect("run tendo merge-clips");
    assert!(out.status.success(), "merge-clips failed: {}", String::from_utf8_lossy(&out.stderr));
    let jv = parse_json(&String::from_utf8_lossy(&out.stdout)).unwrap();
    assert_eq!(jv.get("totalClips").and_then(|v| v.as_i64()), Some(3));
    assert_eq!(jv.get("skippedDuplicates").and_then(|v| v.as_array()).map(<[_]>::len), Some(1));

    let loaded = tendo::spine_skel::import_spine_skel(&fs::read(&out_skel).unwrap(), "m").unwrap();
    assert_eq!(loaded.animations.len(), 3);
    assert!(loaded.find_animation("debug_temp").is_none());
    let run_i = loaded.find_animation("run").unwrap();
    // Remapped to base `leg` (index 2)!
    assert_eq!(loaded.animations[run_i].bone_rotate[0].bone_index, 2);
    assert!((loaded.animations[run_i].bone_rotate[0].frames[0].value - 35.0).abs() < 1e-4);
    // Original `idle` protected (5.0, not 88.0)
    let idle_i = loaded.find_animation("idle").unwrap();
    assert!((loaded.animations[idle_i].bone_rotate[0].frames[0].value - 5.0).abs() < 1e-4);

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn cli_auto_weight_region_to_smooth_skinned_mesh_and_skel_roundtrip_end_to_end() {
    use std::process::Command;
    use tendo::animation::RigAsset;
    use tendo::constraints::ConstraintRig;
    use tendo::json::parse_json;
    use tendo::math::Color;
    use tendo::skeleton::{
        Attachment, BoneData, RegionAttachment, SkeletonData, SkeletonPose, SlotData,
    };
    use tendo::skinning::deform_mesh_vertices;
    use tendo::spine_io::export_spine_json_value;

    let bin = env!("CARGO_BIN_EXE_tendo");
    let dir = std::env::temp_dir().join("tendo_e2e_v4518_auto_weight");
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();

    // Build a 3-bone cape rig with a static RegionAttachment
    let mut skel = SkeletonData::new("cape_hero");
    let root = skel.add_bone(BoneData::new("root", None));
    let c1 = skel.add_bone(BoneData::new("cape_1", Some(root)).with_length(40.0));
    let c2 = skel.add_bone(BoneData::new("cape_2", Some(c1)).with_pos(40.0, 0.0).with_length(40.0));
    let _c3 = skel.add_bone(BoneData::new("cape_3", Some(c2)).with_pos(40.0, 0.0).with_length(40.0));
    skel.compute_bind_poses();
    skel.add_slot(SlotData::new("cape", c1));
    skel.default_skin.insert(
        "cape",
        Attachment::Region(RegionAttachment {
            name: "cape".into(),
            region_name: "cape_tex".into(),
            x: 60.0,
            y: 0.0,
            rotation: 0.0,
            scale_x: 1.0,
            scale_y: 1.0,
            width: 120.0,
            height: 36.0,
            color: Color::WHITE,
        }),
    );

    let rig = RigAsset {
        skeleton: skel,
        constraints: ConstraintRig::default(),
        physics_chains: Vec::new(),
        animations: Vec::new(),
    };
    let in_json = dir.join("cape_in.json");
    let out_skel = dir.join("cape_weighted.skel");
    fs::write(&in_json, export_spine_json_value(&rig).to_json_string(true)).unwrap();

    let out = Command::new(bin)
        .args([
            "auto-weight",
            in_json.to_str().unwrap(),
            "--slot",
            "cape",
            "--bones",
            "cape_1,cape_2,cape_3",
            "--subdivide",
            "4x8",
            "--falloff",
            "2.5",
            "--max-influences",
            "4",
            "--out",
            out_skel.to_str().unwrap(),
            "--json",
        ])
        .output()
        .expect("run tendo auto-weight");
    assert!(
        out.status.success(),
        "auto-weight failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );

    let jv = parse_json(&String::from_utf8_lossy(&out.stdout)).expect("parse auto-weight json");
    assert_eq!(jv.get("convertedFromRegion").and_then(|v| v.as_bool()), Some(true));
    assert_eq!(jv.get("vertices").and_then(|v| v.as_i64()), Some(45));
    assert_eq!(jv.get("triangles").and_then(|v| v.as_i64()), Some(64));
    assert_eq!(jv.get("hullLen").and_then(|v| v.as_i64()), Some(24));

    let loaded = tendo::spine_skel::import_spine_skel(&fs::read(&out_skel).unwrap(), "rt").unwrap();
    let Some(Attachment::Mesh(mesh)) = loaded.skeleton.default_skin.get("cape", "cape") else {
        panic!("exported .skel must hold subdivided weighted Mesh");
    };
    assert_eq!(mesh.vertices.len(), 45);
    assert_eq!(mesh.triangles.len(), 64);
    for infs in &mesh.weights {
        assert!(!infs.is_empty() && infs.len() <= 4);
        let sum: f32 = infs.iter().map(|b| b.weight).sum();
        assert!((sum - 1.0).abs() < 1e-5, "weight sum={sum}");
    }
    // Bend cape_2 by 45 deg and confirm smooth upward deflection of cape tip
    let mut pose = SkeletonPose::from_data(&loaded.skeleton);
    pose.bones[c2].rotation = 45.0;
    pose.update_world_transforms(&loaded.skeleton);
    let def = deform_mesh_vertices(&loaded.skeleton, &pose, "cape", c1, mesh);
    let max_y = def.iter().map(|p| p.y).fold(f32::NEG_INFINITY, f32::max);
    assert!(max_y > 40.0, "bent cape should sweep smoothly upward, max_y={max_y}");

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn cli_auto_anim_idle_walk_sway_passes_motion_qa_and_skel_roundtrip_end_to_end() {
    use std::process::Command;
    use tendo::animation::RigAsset;
    use tendo::constraints::ConstraintRig;
    use tendo::eval::audit_motion_qa;
    use tendo::json::parse_json;
    use tendo::skeleton::{BoneData, SkeletonData};
    use tendo::spine_io::export_spine_json_value;

    let bin = env!("CARGO_BIN_EXE_tendo");
    let dir = std::env::temp_dir().join("tendo_e2e_v4519_auto_anim");
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();

    let mut s = SkeletonData::new("runner");
    let root = s.add_bone(BoneData::new("root", None));
    let pelvis = s.add_bone(BoneData::new("pelvis", Some(root)).with_pos(0.0, 40.0));
    let torso = s.add_bone(BoneData::new("torso", Some(pelvis)).with_pos(0.0, 20.0));
    let _head = s.add_bone(BoneData::new("head", Some(torso)).with_pos(0.0, 30.0));
    let _leg_l = s.add_bone(BoneData::new("leg_l", Some(pelvis)).with_pos(-10.0, 0.0).with_length(30.0));
    let _leg_r = s.add_bone(BoneData::new("leg_r", Some(pelvis)).with_pos(10.0, 0.0).with_length(30.0));
    let _arm_l = s.add_bone(BoneData::new("arm_l", Some(torso)).with_pos(-14.0, 24.0).with_length(25.0));
    let _arm_r = s.add_bone(BoneData::new("arm_r", Some(torso)).with_pos(14.0, 24.0).with_length(25.0));
    let t0 = s.add_bone(BoneData::new("tail_0", Some(pelvis)).with_length(20.0));
    let _t1 = s.add_bone(BoneData::new("tail_1", Some(t0)).with_pos(20.0, 0.0).with_length(20.0));
    s.compute_bind_poses();

    let rig = RigAsset {
        skeleton: s,
        constraints: ConstraintRig::default(),
        physics_chains: Vec::new(),
        animations: Vec::new(),
    };
    let in_p = dir.join("runner.json");
    let step1 = dir.join("runner_walk.skel");
    let step2 = dir.join("runner_walk_sway.skel");
    fs::write(&in_p, export_spine_json_value(&rig).to_json_string(true)).unwrap();

    let o1 = Command::new(bin)
        .args([
            "auto-anim",
            in_p.to_str().unwrap(),
            "--kind",
            "walk",
            "--duration",
            "0.8",
            "--amplitude",
            "1.0",
            "--out",
            step1.to_str().unwrap(),
            "--json",
        ])
        .output()
        .expect("run auto-anim walk");
    assert!(o1.status.success(), "auto-anim walk failed: {}", String::from_utf8_lossy(&o1.stderr));
    let j1 = parse_json(&String::from_utf8_lossy(&o1.stdout)).unwrap();
    assert_eq!(j1.get("kind").and_then(|v| v.as_str()), Some("walk"));

    let o2 = Command::new(bin)
        .args([
            "auto-anim",
            step1.to_str().unwrap(),
            "--kind",
            "sway",
            "--chain",
            "tail_0",
            "--name",
            "tail_wave",
            "--out",
            step2.to_str().unwrap(),
            "--json",
        ])
        .output()
        .expect("run auto-anim sway");
    assert!(o2.status.success(), "auto-anim sway failed: {}", String::from_utf8_lossy(&o2.stderr));

    let loaded = tendo::spine_skel::import_spine_skel(&fs::read(&step2).unwrap(), "rt").unwrap();
    assert!(loaded.find_animation("walk").is_some());
    assert!(loaded.find_animation("tail_wave").is_some());
    let qa = audit_motion_qa(&loaded);
    assert!(!qa.loop_pop && qa.angular_spikes.is_empty(), "QA failed: {qa:?}");

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn cli_convert_dragonbones_to_skel_and_spine_38_with_optimize_reports_compression_end_to_end() {
    use std::process::Command;
    use tendo::json::parse_json;

    let bin = env!("CARGO_BIN_EXE_tendo");
    let dir = std::env::temp_dir().join("tendo_e2e_v4519_convert");
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();

    // DragonBones 5.5 JSON with collinear intermediate keyframes -> convert to .skel w/ --optimize and Spine 3.8 JSON
    let db = r#"{
        "frameRate": 30,
        "name": "slime_db",
        "version": "5.5",
        "armature": [{
            "type": "Armature",
            "frameRate": 30,
            "name": "slime",
            "aabb": { "x": -32, "y": -32, "width": 64, "height": 64 },
            "bone": [
                { "name": "root" },
                { "name": "body", "parent": "root", "length": 30, "transform": { "x": 0, "y": -10 } }
            ],
            "slot": [{ "name": "body_slot", "parent": "body", "displayIndex": 0 }],
            "skin": [{
                "name": "",
                "slot": [{ "name": "body_slot", "display": [{ "name": "slime_tex", "type": "image" }] }]
            }],
            "animation": [{
                "duration": 30,
                "playTimes": 0,
                "name": "bounce",
                "bone": [{
                    "name": "body",
                    "rotateFrame": [
                        { "duration": 10, "tweenEasing": 0, "rotate": 0 },
                        { "duration": 10, "tweenEasing": 0, "rotate": 10 },
                        { "duration": 10, "tweenEasing": 0, "rotate": 20 },
                        { "duration": 0, "rotate": 30 }
                    ]
                }]
            }]
        }]
    }"#;
    let db_p = dir.join("slime_ske.json");
    let out_skel = dir.join("slime.skel");
    let out_38 = dir.join("slime_38.json");
    fs::write(&db_p, db).unwrap();

    let c1 = Command::new(bin)
        .args([
            "convert",
            db_p.to_str().unwrap(),
            "--optimize",
            "0.01",
            "--out",
            out_skel.to_str().unwrap(),
            "--json",
        ])
        .output()
        .expect("convert db->skel");
    assert!(c1.status.success(), "convert failed: {}", String::from_utf8_lossy(&c1.stderr));
    let j1 = parse_json(&String::from_utf8_lossy(&c1.stdout)).unwrap();
    assert_eq!(j1.get("inputFormat").and_then(|v| v.as_str()), Some("dragonbones-5.5"));
    assert_eq!(j1.get("outputFormat").and_then(|v| v.as_str()), Some("spine-4.2-skel"));
    let in_b = j1.get("inputBytes").and_then(|v| v.as_i64()).unwrap();
    let out_b = j1.get("outputBytes").and_then(|v| v.as_i64()).unwrap();
    assert!(out_b > 0 && out_b < in_b, "binary .skel should be much smaller: {out_b} vs {in_b}");
    let kb = j1.get("keyframesBefore").and_then(|v| v.as_i64()).unwrap();
    let ka = j1.get("keyframesAfter").and_then(|v| v.as_i64()).unwrap();
    assert!(ka < kb, "optimize should drop collinear frames: {kb} -> {ka}");

    let c2 = Command::new(bin)
        .args([
            "convert",
            out_skel.to_str().unwrap(),
            "--spine-version",
            "3.8",
            "--out",
            out_38.to_str().unwrap(),
            "--json",
        ])
        .output()
        .expect("convert skel->3.8");
    assert!(c2.status.success(), "convert 3.8 failed: {}", String::from_utf8_lossy(&c2.stderr));
    let j2 = parse_json(&String::from_utf8_lossy(&c2.stdout)).unwrap();
    assert_eq!(j2.get("inputFormat").and_then(|v| v.as_str()), Some("spine-skel"));
    assert_eq!(j2.get("outputFormat").and_then(|v| v.as_str()), Some("spine-3.8-json"));
    let txt38 = fs::read_to_string(&out_38).unwrap();
    assert!(txt38.contains("\"3.8.99\""));

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn cli_prune_sweeps_dead_bones_empty_slots_unused_events_and_passes_strict_validate_end_to_end() {
    use std::process::Command;
    use tendo::animation::{AnimationClip, Curve, RigAsset, ScalarKeyframe};
    use tendo::constraints::ConstraintRig;
    use tendo::json::parse_json;
    use tendo::math::Color;
    use tendo::skeleton::{Attachment, BoneData, EventData, RegionAttachment, SkeletonData, SlotData};
    use tendo::spine_io::export_spine_json_value;

    let bin = env!("CARGO_BIN_EXE_tendo");
    let dir = std::env::temp_dir().join("tendo_e2e_v4520_prune");
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();

    let mut s = SkeletonData::new("dirty_hero");
    let root = s.add_bone(BoneData::new("root", None));
    let _dead = s.add_bone(BoneData::new("dead_helper", Some(root)).with_pos(20.0, 20.0));
    let body = s.add_bone(BoneData::new("body", Some(root)).with_length(40.0));
    s.compute_bind_poses();
    let mut empty = SlotData::new("empty_slot", root);
    empty.attachment = None;
    s.add_slot(empty);
    s.add_slot(SlotData::new("body_slot", body));
    s.default_skin.insert(
        "body_slot",
        Attachment::Region(RegionAttachment {
            name: "body_slot".into(),
            region_name: "body_tex".into(),
            x: 0.0,
            y: 0.0,
            rotation: 0.0,
            scale_x: 1.0,
            scale_y: 1.0,
            width: 30.0,
            height: 40.0,
            color: Color::WHITE,
        }),
    );
    s.events.push(EventData::new("stale_event"));

    let mut clip = AnimationClip::new("idle", 1.0, true);
    clip.add_rotate(
        body,
        vec![
            ScalarKeyframe::new(0.0, 0.0, Curve::EASE_IN_OUT),
            ScalarKeyframe::new(0.5, 5.0, Curve::EASE_IN_OUT),
            ScalarKeyframe::new(1.0, 0.0, Curve::Linear),
        ],
    );
    let rig = RigAsset {
        skeleton: s,
        constraints: ConstraintRig::default(),
        physics_chains: Vec::new(),
        animations: vec![clip],
    };
    let in_p = dir.join("dirty.json");
    let out_p = dir.join("clean.skel");
    fs::write(&in_p, export_spine_json_value(&rig).to_json_string(true)).unwrap();

    // Before prune: `validate --strict` fails due to dead_helper + empty_slot
    let v_before = Command::new(bin)
        .args(["validate", in_p.to_str().unwrap(), "--strict"])
        .output()
        .expect("validate before");
    assert!(!v_before.status.success(), "dirty rig must fail --strict validate");

    // Run `tendo prune`
    let pr = Command::new(bin)
        .args(["prune", in_p.to_str().unwrap(), "--out", out_p.to_str().unwrap(), "--json"])
        .output()
        .expect("run prune");
    assert!(pr.status.success(), "prune failed: {}", String::from_utf8_lossy(&pr.stderr));
    let jv = parse_json(&String::from_utf8_lossy(&pr.stdout)).unwrap();
    assert_eq!(jv.get("bonesBefore").and_then(|v| v.as_i64()), Some(3));
    assert_eq!(jv.get("bonesAfter").and_then(|v| v.as_i64()), Some(2));
    assert_eq!(jv.get("slotsAfter").and_then(|v| v.as_i64()), Some(1));
    assert_eq!(jv.get("eventsAfter").and_then(|v| v.as_i64()), Some(0));

    // After prune: `validate --strict` passes cleanly!
    let v_after = Command::new(bin)
        .args(["validate", out_p.to_str().unwrap(), "--strict"])
        .output()
        .expect("validate after");
    assert!(v_after.status.success(), "pruned rig must pass --strict validate: {}", String::from_utf8_lossy(&v_after.stdout));

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn cli_auto_anim_run_jump_attack_emits_hit_cue_and_passes_motion_qa_end_to_end() {
    use std::process::Command;
    use tendo::animation::RigAsset;
    use tendo::constraints::ConstraintRig;
    use tendo::json::parse_json;
    use tendo::skeleton::{BoneData, SkeletonData};
    use tendo::spine_io::export_spine_json_value;

    let bin = env!("CARGO_BIN_EXE_tendo");
    let dir = std::env::temp_dir().join("tendo_e2e_v4520_auto_anim_6");
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();

    let mut s = SkeletonData::new("fighter");
    let root = s.add_bone(BoneData::new("root", None));
    let pelvis = s.add_bone(BoneData::new("pelvis", Some(root)).with_pos(0.0, 40.0));
    let torso = s.add_bone(BoneData::new("torso", Some(pelvis)).with_pos(0.0, 20.0));
    let _leg_l = s.add_bone(BoneData::new("leg_l", Some(pelvis)).with_length(30.0));
    let _leg_r = s.add_bone(BoneData::new("leg_r", Some(pelvis)).with_length(30.0));
    let _arm_l = s.add_bone(BoneData::new("arm_l", Some(torso)).with_length(25.0));
    let _arm_r = s.add_bone(BoneData::new("arm_r", Some(torso)).with_length(25.0));
    s.compute_bind_poses();
    let rig = RigAsset {
        skeleton: s,
        constraints: ConstraintRig::default(),
        physics_chains: Vec::new(),
        animations: Vec::new(),
    };
    let p0 = dir.join("f0.json");
    let p1 = dir.join("f1.skel");
    let p2 = dir.join("f2.skel");
    let p3 = dir.join("f3.skel");
    fs::write(&p0, export_spine_json_value(&rig).to_json_string(true)).unwrap();

    for (src, kind, dst) in [(&p0, "run", &p1), (&p1, "jump", &p2), (&p2, "attack", &p3)] {
        let o = Command::new(bin)
            .args(["auto-anim", src.to_str().unwrap(), "--kind", kind, "--out", dst.to_str().unwrap()])
            .output()
            .expect("run auto-anim");
        assert!(o.status.success(), "auto-anim {kind} failed: {}", String::from_utf8_lossy(&o.stderr));
    }

    // Export events via `tendo events` and verify automatic "hit" impact cue on attack!
    let ev = Command::new(bin)
        .args(["events", p3.to_str().unwrap(), "--clip", "attack", "--fps", "60", "--format", "json"])
        .output()
        .expect("run events");
    assert!(ev.status.success());
    let ej = parse_json(&String::from_utf8_lossy(&ev.stdout)).unwrap();
    assert_eq!(ej.get("count").and_then(|v| v.as_i64()), Some(1));
    let cues = ej.get("events").and_then(|v| v.as_array()).unwrap();
    assert_eq!(cues[0].get("event").and_then(|v| v.as_str()), Some("hit"));

    // Confirm all 3 procedural clips pass `tendo validate` (0 loop pop, 0 angular spikes)
    let val = Command::new(bin)
        .args(["validate", p3.to_str().unwrap()])
        .output()
        .expect("validate fighter");
    assert!(val.status.success(), "validate failed: {}", String::from_utf8_lossy(&val.stdout));

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn cli_codegen_emits_rust_ts_csharp_and_gdscript_bindings_end_to_end() {
    use std::process::Command;
    use tendo::animation::{AnimationClip, RigAsset};
    use tendo::constraints::ConstraintRig;
    use tendo::skeleton::{Attachment, BoneData, EventData, PointAttachment, SkeletonData, Skin, SlotData};
    use tendo::spine_io::export_spine_json_value;

    let bin = env!("CARGO_BIN_EXE_tendo");
    let dir = std::env::temp_dir().join("tendo_e2e_v4521_codegen");
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();

    let mut s = SkeletonData::new("valkyrie");
    let root = s.add_bone(BoneData::new("root", None));
    let lance = s.add_bone(BoneData::new("lance", Some(root)));
    s.add_slot(SlotData::new("lance_slot", lance));
    s.default_skin.insert("lance_slot", Attachment::Point(PointAttachment::new("lance_tip", 50.0, 0.0, 0.0)));
    s.skins.push(Skin::new("dark_valkyrie"));
    s.events.push(EventData::new("thrust_hit"));
    s.compute_bind_poses();
    let rig = RigAsset {
        skeleton: s,
        constraints: ConstraintRig::default(),
        physics_chains: Vec::new(),
        animations: vec![AnimationClip::new("lance_thrust", 0.75, false)],
    };
    let in_p = dir.join("valkyrie.json");
    fs::write(&in_p, export_spine_json_value(&rig).to_json_string(true)).unwrap();

    for (lang, ext, needle) in [
        ("rust", "rs", "pub const LANCE_THRUST: &str = \"lance_thrust\";"),
        ("ts", "ts", "export const VALKYRIE_ANIMS = {"),
        ("csharp", "cs", "public static class ValkyrieRig {"),
        ("gdscript", "gd", "class_name ValkyrieRig"),
    ] {
        let out_p = dir.join(format!("valkyrie.{ext}"));
        let o = Command::new(bin)
            .args(["codegen", in_p.to_str().unwrap(), "--lang", lang, "--out", out_p.to_str().unwrap()])
            .output()
            .expect("run codegen");
        assert!(o.status.success(), "codegen {lang} failed: {}", String::from_utf8_lossy(&o.stderr));
        let txt = fs::read_to_string(&out_p).unwrap();
        assert!(txt.contains(needle), "codegen {lang} missing expected symbol");
        assert!(txt.contains("DARK_VALKYRIE") && txt.contains("THRUST_HIT") && txt.contains("LANCE_TIP"));
    }

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn cli_slice_extracts_exact_subclip_with_only_flag_and_skel_roundtrip_end_to_end() {
    use std::process::Command;
    use tendo::animation::{AnimationClip, ApplyParams, Curve, EventKeyframe, MixBlend, RigAsset, ScalarKeyframe};
    use tendo::constraints::ConstraintRig;
    use tendo::skeleton::{BoneData, EventData, SkeletonData, SkeletonPose};
    use tendo::spine_io::export_spine_json_value;

    let bin = env!("CARGO_BIN_EXE_tendo");
    let dir = std::env::temp_dir().join("tendo_e2e_v4521_slice");
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();

    let mut s = SkeletonData::new("slicer");
    let root = s.add_bone(BoneData::new("root", None));
    let arm = s.add_bone(BoneData::new("arm", Some(root)).with_length(30.0));
    s.events.push(EventData::new("hit"));
    s.compute_bind_poses();
    let mut full_clip = AnimationClip::new("combo_reel", 3.0, false);
    full_clip.add_rotate(
        arm,
        vec![
            ScalarKeyframe::new(0.0, 0.0, Curve::EASE_IN_OUT),
            ScalarKeyframe::new(1.5, 120.0, Curve::EASE_IN_OUT),
            ScalarKeyframe::new(3.0, 0.0, Curve::Linear),
        ],
    );
    full_clip.add_event(EventKeyframe::new(1.25, "hit"));
    let rig = RigAsset {
        skeleton: s,
        constraints: ConstraintRig::default(),
        physics_chains: Vec::new(),
        animations: vec![full_clip],
    };
    let in_p = dir.join("reel.json");
    let out_skel = dir.join("strike_only.skel");
    fs::write(&in_p, export_spine_json_value(&rig).to_json_string(true)).unwrap();

    let o = Command::new(bin)
        .args([
            "slice",
            in_p.to_str().unwrap(),
            "--clip",
            "combo_reel",
            "--start",
            "0.5",
            "--end",
            "2.0",
            "--name",
            "strike",
            "--only",
            "--out",
            out_skel.to_str().unwrap(),
        ])
        .output()
        .expect("run slice");
    assert!(o.status.success(), "slice failed: {}", String::from_utf8_lossy(&o.stderr));

    let loaded = tendo::spine_skel::import_spine_skel(&fs::read(&out_skel).unwrap(), "rt").unwrap();
    assert_eq!(loaded.animations.len(), 1);
    assert_eq!(loaded.animations[0].name, "strike");
    assert!((loaded.animations[0].duration - 1.5).abs() < 1e-4);
    assert_eq!(loaded.animations[0].events.len(), 1);
    assert!((loaded.animations[0].events[0].time - 0.75).abs() < 1e-4);

    // Compare midpoint pose u=0.5 (orig t=1.0)
    let mut p_orig = SkeletonPose::from_data(&rig.skeleton);
    let mut p_sub = SkeletonPose::from_data(&loaded.skeleton);
    rig.animations[0].apply(&rig.skeleton, &mut p_orig, None, ApplyParams { time: 1.0, alpha: 1.0, blend: MixBlend::Replace, bone_mask: None });
    loaded.animations[0].apply(&loaded.skeleton, &mut p_sub, None, ApplyParams { time: 0.5, alpha: 1.0, blend: MixBlend::Replace, bone_mask: None });
    assert!((p_orig.bones[arm].rotation - p_sub.bones[arm].rotation).abs() < 1e-3);

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn cli_concat_rejoins_sliced_clips_and_builds_crossfaded_combo_end_to_end() {
    use std::process::Command;
    use tendo::animation::{AnimationClip, Curve, RigAsset, ScalarKeyframe};
    use tendo::constraints::ConstraintRig;
    use tendo::skeleton::{BoneData, SkeletonData};
    use tendo::spine_io::export_spine_json_value;

    let bin = env!("CARGO_BIN_EXE_tendo");
    let dir = std::env::temp_dir().join("tendo_e2e_v4522_concat");
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();

    let mut s = SkeletonData::new("combo_cli");
    let root = s.add_bone(BoneData::new("root", None));
    let arm = s.add_bone(BoneData::new("arm", Some(root)).with_length(30.0));
    s.compute_bind_poses();
    let mut a = AnimationClip::new("windup", 0.4, false);
    a.add_rotate(arm, vec![ScalarKeyframe::new(0.0, 0.0, Curve::Linear), ScalarKeyframe::new(0.4, 60.0, Curve::Linear)]);
    let mut b = AnimationClip::new("slash", 0.6, false);
    b.add_rotate(arm, vec![ScalarKeyframe::new(0.0, -50.0, Curve::Linear), ScalarKeyframe::new(0.6, 0.0, Curve::Linear)]);
    let rig = RigAsset {
        skeleton: s,
        constraints: ConstraintRig::default(),
        physics_chains: Vec::new(),
        animations: vec![a, b],
    };
    let in_p = dir.join("in.json");
    let out_skel = dir.join("combo.skel");
    fs::write(&in_p, export_spine_json_value(&rig).to_json_string(true)).unwrap();

    let o = Command::new(bin)
        .args([
            "concat",
            in_p.to_str().unwrap(),
            "--clips",
            "windup,slash",
            "--crossfade",
            "0.2",
            "--name",
            "full_attack",
            "--only",
            "--out",
            out_skel.to_str().unwrap(),
        ])
        .output()
        .expect("run concat");
    assert!(o.status.success(), "concat failed: {}", String::from_utf8_lossy(&o.stderr));

    let loaded = tendo::spine_skel::import_spine_skel(&fs::read(&out_skel).unwrap(), "rt").unwrap();
    assert_eq!(loaded.animations.len(), 1);
    assert_eq!(loaded.animations[0].name, "full_attack");
    assert!((loaded.animations[0].duration - 1.2).abs() < 1e-4);

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn cli_budget_enforces_max_vram_kb_ci_gate_and_emits_json_end_to_end() {
    use std::process::Command;
    use tendo::animation::RigAsset;
    use tendo::atlas::TextureAtlas;
    use tendo::constraints::ConstraintRig;
    use tendo::image::RgbaImage;
    use tendo::json::parse_json;
    use tendo::skeleton::{BoneData, SkeletonData};
    use tendo::spine_io::export_spine_json_value;

    let bin = env!("CARGO_BIN_EXE_tendo");
    let dir = std::env::temp_dir().join("tendo_e2e_v4522_budget");
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();

    let mut s = SkeletonData::new("budget_hero");
    s.add_bone(BoneData::new("root", None));
    s.compute_bind_poses();
    let rig = RigAsset {
        skeleton: s,
        constraints: ConstraintRig::default(),
        physics_chains: Vec::new(),
        animations: Vec::new(),
    };
    let in_p = dir.join("hero.json");
    fs::write(&in_p, export_spine_json_value(&rig).to_json_string(true)).unwrap();
    // Sibling 512x256 atlas -> 512 KB RGBA8 VRAM, 128 KB ASTC 4x4 VRAM
    let mut atlas = TextureAtlas::empty("hero.png");
    atlas.image = RgbaImage::new(512, 256);
    atlas.save(&dir, "hero.atlas").unwrap();

    // Generous budget (1024 KB) -> PASS
    let ok = Command::new(bin)
        .args(["budget", in_p.to_str().unwrap(), "--max-vram-kb", "1024", "--json"])
        .output()
        .expect("run budget pass");
    assert!(ok.status.success(), "budget pass failed: {}", String::from_utf8_lossy(&ok.stderr));
    let jv = parse_json(&String::from_utf8_lossy(&ok.stdout)).unwrap();
    assert_eq!(jv.get("passed").and_then(|v| v.as_bool()), Some(true));
    let r0 = &jv.get("results").and_then(|v| v.as_array()).unwrap()[0];
    let bj = r0.get("budget").unwrap();
    assert_eq!(bj.get("vramRgba8Bytes").and_then(|v| v.as_i64()), Some(512 * 256 * 4));
    assert_eq!(bj.get("vramAstc4x4Bytes").and_then(|v| v.as_i64()), Some(128 * 64 * 16));

    // Tight budget (256 KB < 512 KB) -> FAIL with non-zero exit code!
    let fail = Command::new(bin)
        .args(["budget", in_p.to_str().unwrap(), "--max-vram-kb", "256", "--json"])
        .output()
        .expect("run budget fail");
    assert!(!fail.status.success(), "over-budget rig must return non-zero exit code");

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn cli_pose_exports_single_frame_skel_and_autocropped_rgba_png_portrait_end_to_end() {
    use std::process::Command;
    use tendo::animation::{AnimationClip, Curve, RigAsset, ScalarKeyframe};
    use tendo::atlas::pack_atlas;
    use tendo::constraints::ConstraintRig;
    use tendo::image::{LayerImage, RgbaImage};
    use tendo::math::Color;
    use tendo::skeleton::{Attachment, BoneData, RegionAttachment, SkeletonData, SlotData};
    use tendo::spine_io::export_spine_json_value;

    let bin = env!("CARGO_BIN_EXE_tendo");
    let dir = std::env::temp_dir().join("tendo_e2e_v4523_pose");
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();

    let mut tex = RgbaImage::new(40, 40);
    for y in 4..36 {
        for x in 4..36 {
            tex.set_pixel(x, y, [40, 190, 255, 255]);
        }
    }
    let atlas = pack_atlas(
        "portrait.png",
        &[LayerImage {
            name: "gem".into(),
            offset_x: 0,
            offset_y: 0,
            opacity: 1.0,
            visible: true,
            image: tex,
        }],
        2,
        true,
        true,
    )
    .unwrap();
    atlas.save(&dir, "portrait.atlas").unwrap();

    let mut s = SkeletonData::new("portrait");
    s.width = 128.0;
    s.height = 128.0;
    let root = s.add_bone(BoneData::new("root", None));
    let body = s.add_bone(BoneData::new("body", Some(root)).with_length(30.0));
    s.add_slot(SlotData::new("gem", body));
    s.default_skin.insert(
        "gem",
        Attachment::Region(RegionAttachment {
            name: "gem".into(),
            region_name: "gem".into(),
            x: 0.0,
            y: 0.0,
            rotation: 0.0,
            scale_x: 1.0,
            scale_y: 1.0,
            width: 36.0,
            height: 36.0,
            color: Color::WHITE,
        }),
    );
    s.compute_bind_poses();
    let mut c = AnimationClip::new("spin", 1.0, true);
    c.add_rotate(body, vec![ScalarKeyframe::new(0.0, 0.0, Curve::Linear), ScalarKeyframe::new(1.0, 90.0, Curve::Linear)]);
    let rig = RigAsset {
        skeleton: s,
        constraints: ConstraintRig::default(),
        physics_chains: Vec::new(),
        animations: vec![c],
    };
    let in_p = dir.join("portrait.json");
    let out_skel = dir.join("pose_mid.skel");
    let out_png = dir.join("portrait_mid.png");
    fs::write(&in_p, export_spine_json_value(&rig).to_json_string(true)).unwrap();

    let o = Command::new(bin)
        .args([
            "pose",
            in_p.to_str().unwrap(),
            "--clip",
            "spin",
            "--time",
            "0.5",
            "--name",
            "victory",
            "--only",
            "--out",
            out_skel.to_str().unwrap(),
            "--png",
            out_png.to_str().unwrap(),
            "--autocrop",
            "--size",
            "256",
        ])
        .output()
        .expect("run tendo pose");
    assert!(o.status.success(), "pose failed: {}", String::from_utf8_lossy(&o.stderr));

    let loaded = tendo::spine_skel::import_spine_skel(&fs::read(&out_skel).unwrap(), "rt").unwrap();
    assert_eq!(loaded.animations.len(), 1);
    assert_eq!(loaded.animations[0].name, "victory");
    assert!(!loaded.animations[0].bone_rotate.is_empty());
    for tl in &loaded.animations[0].bone_rotate {
        assert_eq!(tl.frames.len(), 1);
        assert!(tl.frames[0].time.abs() < 1e-6);
    }

    let img = RgbaImage::load_png(&out_png).expect("load portrait png");
    assert!(img.width > 10 && img.width < 200, "autocrop should trim 256px margin, got {}x{}", img.width, img.height);
    assert!(img.data.chunks_exact(4).any(|px| px[3] > 200 && px[2] > 200), "portrait must contain visible gem pixels");

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn cli_sheet_batches_multi_clip_master_sheet_aseprite_tp_and_godot_end_to_end() {
    use std::process::Command;
    use tendo::animation::{AnimationClip, Curve, RigAsset, ScalarKeyframe};
    use tendo::atlas::pack_atlas;
    use tendo::constraints::ConstraintRig;
    use tendo::image::{LayerImage, RgbaImage};
    use tendo::json::parse_json;
    use tendo::math::Color;
    use tendo::skeleton::{Attachment, BoneData, RegionAttachment, SkeletonData, SlotData};
    use tendo::spine_io::export_spine_json_value;

    let bin = env!("CARGO_BIN_EXE_tendo");
    let dir = std::env::temp_dir().join("tendo_e2e_v4524_sheet");
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();

    let mut tex = RgbaImage::new(32, 32);
    for y in 4..28 {
        for x in 4..28 {
            tex.set_pixel(x, y, [255, 90, 160, 255]);
        }
    }
    let atlas = pack_atlas(
        "hero.png",
        &[LayerImage {
            name: "core".into(),
            offset_x: 0,
            offset_y: 0,
            opacity: 1.0,
            visible: true,
            image: tex,
        }],
        2,
        true,
        true,
    )
    .unwrap();
    atlas.save(&dir, "hero.atlas").unwrap();

    let mut s = SkeletonData::new("hero");
    s.width = 128.0;
    s.height = 128.0;
    let root = s.add_bone(BoneData::new("root", None));
    let body = s.add_bone(BoneData::new("body", Some(root)).with_length(24.0));
    s.add_slot(SlotData::new("core", body));
    s.default_skin.insert(
        "core",
        Attachment::Region(RegionAttachment {
            name: "core".into(),
            region_name: "core".into(),
            x: 0.0,
            y: 0.0,
            rotation: 0.0,
            scale_x: 1.0,
            scale_y: 1.0,
            width: 32.0,
            height: 32.0,
            color: Color::WHITE,
        }),
    );
    s.compute_bind_poses();

    let mk = |name: &str, dur: f32, looped: bool, deg: f32| {
        let mut c = AnimationClip::new(name, dur, looped);
        c.add_rotate(
            body,
            vec![
                ScalarKeyframe::new(0.0, 0.0, Curve::Linear),
                ScalarKeyframe::new(dur, deg, Curve::Linear),
            ],
        );
        c
    };
    let rig = RigAsset {
        skeleton: s,
        constraints: ConstraintRig::default(),
        physics_chains: Vec::new(),
        animations: vec![
            mk("idle", 0.25, true, 10.0),
            mk("walk", 0.25, true, 30.0),
            mk("slash", 0.25, false, -80.0),
        ],
    };

    let in_json = dir.join("hero.json");
    fs::write(&in_json, export_spine_json_value(&rig).to_json_string(true)).unwrap();
    let out_dir = dir.join("master_out");

    let o = Command::new(bin)
        .args([
            "sheet",
            in_json.to_str().unwrap(),
            "--fps",
            "12",
            "--size",
            "128",
            "--autocrop",
            "--format",
            "all",
            "--out",
            out_dir.to_str().unwrap(),
            "--json",
        ])
        .output()
        .expect("run tendo sheet");
    assert!(o.status.success(), "sheet failed: {}", String::from_utf8_lossy(&o.stderr));

    let rep = parse_json(&String::from_utf8_lossy(&o.stdout)).expect("parse sheet json");
    assert_eq!(rep.get("totalFrames").and_then(|v| v.as_i64()), Some(9));
    assert_eq!(rep.get("clips").and_then(|v| v.as_array()).map(|a| a.len()), Some(3));

    let png = RgbaImage::load_png(out_dir.join("master_sheet.png")).unwrap();
    assert!(png.data.chunks_exact(4).any(|px| px[3] > 200));

    let ase = parse_json(&fs::read_to_string(out_dir.join("master_sheet_aseprite.json")).unwrap()).unwrap();
    assert_eq!(
        ase.get("meta").unwrap().get("frameTags").unwrap().as_array().unwrap().len(),
        3
    );
    let tp = parse_json(&fs::read_to_string(out_dir.join("master_sheet_texturepacker.json")).unwrap()).unwrap();
    assert!(tp.get("animations").unwrap().get("slash").is_some());
    let tres = fs::read_to_string(out_dir.join("master_sheet_godot.tres")).unwrap();
    assert!(tres.contains("\"name\": &\"idle\"") && tres.contains("\"name\": &\"walk\"") && tres.contains("\"name\": &\"slash\""));

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn cli_rename_refactors_symbols_passes_validate_and_rejects_conflicts_end_to_end() {
    use std::process::Command;
    use tendo::animation::{AnimationClip, Curve, RigAsset, ScalarKeyframe};
    use tendo::constraints::ConstraintRig;
    use tendo::math::Color;
    use tendo::skeleton::{Attachment, BoneData, RegionAttachment, SkeletonData, Skin, SlotData};
    use tendo::spine_io::export_spine_json_value;

    let bin = env!("CARGO_BIN_EXE_tendo");
    let dir = std::env::temp_dir().join("tendo_e2e_v4524_rename");
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();

    let mut s = SkeletonData::new("outsource");
    let root = s.add_bone(BoneData::new("root", None));
    let arm_l = s.add_bone(BoneData::new("ArmL", Some(root)).with_length(30.0));
    let mut sl_arm = SlotData::new("SlotArmL", arm_l);
    sl_arm.attachment = Some("arm".into());
    s.add_slot(sl_arm);
    s.default_skin.insert(
        "SlotArmL",
        Attachment::Region(RegionAttachment {
            name: "arm".into(),
            region_name: "arm".into(),
            x: 0.0,
            y: 0.0,
            rotation: 0.0,
            scale_x: 1.0,
            scale_y: 1.0,
            width: 24.0,
            height: 24.0,
            color: Color::WHITE,
        }),
    );
    let mut alt = Skin::new("Skin_A");
    alt.bones.push("ArmL".into());
    s.add_skin(alt);
    s.compute_bind_poses();

    let mut c = AnimationClip::new("Anim_01", 1.0, true);
    c.add_rotate(
        arm_l,
        vec![
            ScalarKeyframe::new(0.0, 0.0, Curve::Linear),
            ScalarKeyframe::new(0.5, 25.0, Curve::Linear),
            ScalarKeyframe::new(1.0, 0.0, Curve::Linear),
        ],
    );
    let rig = RigAsset {
        skeleton: s,
        constraints: ConstraintRig::default(),
        physics_chains: Vec::new(),
        animations: vec![c],
    };

    let in_p = dir.join("in.json");
    let out_p = dir.join("clean.skel");
    fs::write(&in_p, export_spine_json_value(&rig).to_json_string(true)).unwrap();

    let o = Command::new(bin)
        .args([
            "rename",
            in_p.to_str().unwrap(),
            "--bones",
            "ArmL=arm_l",
            "--slots",
            "SlotArmL=arm_l",
            "--clips",
            "Anim_01=idle",
            "--skins",
            "Skin_A=knight",
            "--out",
            out_p.to_str().unwrap(),
            "--json",
        ])
        .output()
        .expect("run tendo rename");
    assert!(o.status.success(), "rename failed: {}", String::from_utf8_lossy(&o.stderr));

    let rt = tendo::spine_skel::import_spine_skel(&fs::read(&out_p).unwrap(), "rt").unwrap();
    assert_eq!(rt.skeleton.find_bone("arm_l"), Some(1));
    assert_eq!(rt.skeleton.find_slot("arm_l"), Some(0));
    assert!(rt.skeleton.default_skin.get("arm_l", "arm").is_some());
    assert_eq!(rt.skeleton.skins[0].name, "knight");
    assert_eq!(rt.skeleton.skins[0].bones, vec!["arm_l".to_string()]);
    assert_eq!(rt.animations[0].name, "idle");

    // Passes `tendo validate --strict` with 0 dangling refs or QA errors!
    let val = Command::new(bin)
        .args(["validate", out_p.to_str().unwrap(), "--strict"])
        .output()
        .expect("run tendo validate");
    assert!(val.status.success(), "validate failed: {}", String::from_utf8_lossy(&val.stderr));

    // Conflict rename fails cleanly with non-zero exit code (zero panic)
    let bad = Command::new(bin)
        .args([
            "rename",
            in_p.to_str().unwrap(),
            "--bones",
            "ArmL=root",
            "--out",
            out_p.to_str().unwrap(),
        ])
        .output()
        .expect("run conflicting rename");
    assert!(!bad.status.success());

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn cli_bake_ik_exports_deterministic_fk_skel_and_sheet_unity_grand_slam_end_to_end() {
    use std::process::Command;
    use tendo::animation::{AnimationClip, ApplyParams, Curve, MixBlend, RigAsset, Vec2Keyframe};
    use tendo::atlas::pack_atlas;
    use tendo::constraints::{ConstraintRig, IkConstraintData};
    use tendo::image::{LayerImage, RgbaImage};
    use tendo::math::{Color, shortest_angle_delta_deg};
    use tendo::skeleton::{
        Attachment, BoneData, RegionAttachment, SkeletonData, SkeletonPose, SlotData,
    };
    use tendo::spine_io::export_spine_json_value;

    let bin = env!("CARGO_BIN_EXE_tendo");
    let dir = std::env::temp_dir().join("tendo_e2e_v4525_bake_ik_sheet");
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();

    let mut tex = RgbaImage::new(28, 28);
    for y in 4..24 {
        for x in 4..24 {
            tex.set_pixel(x, y, [70, 210, 255, 255]);
        }
    }
    let atlas = pack_atlas(
        "ik_hero.png",
        &[LayerImage {
            name: "arm".into(),
            offset_x: 0,
            offset_y: 0,
            opacity: 1.0,
            visible: true,
            image: tex,
        }],
        2,
        true,
        true,
    )
    .unwrap();
    atlas.save(&dir, "ik_hero.atlas").unwrap();

    let mut s = SkeletonData::new("ik_hero");
    s.width = 160.0;
    s.height = 160.0;
    let root = s.add_bone(BoneData::new("root", None));
    let upper = s.add_bone(BoneData::new("upper", Some(root)).with_length(40.0));
    let lower = s.add_bone(BoneData::new("lower", Some(upper)).with_pos(40.0, 0.0).with_length(35.0));
    let target = s.add_bone(BoneData::new("target", Some(root)).with_pos(55.0, 20.0));
    s.add_slot(SlotData::new("arm", lower));
    s.default_skin.insert(
        "arm",
        Attachment::Region(RegionAttachment {
            name: "arm".into(),
            region_name: "arm".into(),
            x: 15.0,
            y: 0.0,
            rotation: 0.0,
            scale_x: 1.0,
            scale_y: 1.0,
            width: 28.0,
            height: 28.0,
            color: Color::WHITE,
        }),
    );
    s.compute_bind_poses();

    let mut clip = AnimationClip::new("aim", 0.5, false);
    clip.add_translate(
        target,
        vec![
            Vec2Keyframe::new(0.0, 0.0, 0.0, Curve::Linear),
            Vec2Keyframe::new(0.5, -15.0, 25.0, Curve::Linear),
        ],
    );
    let mut constraints = ConstraintRig::default();
    constraints.ik.push(IkConstraintData::two_bone("arm_ik", upper, lower, target, true));
    let rig = RigAsset {
        skeleton: s,
        constraints,
        physics_chains: Vec::new(),
        animations: vec![clip],
    };

    let in_json = dir.join("ik_hero.json");
    let out_skel = dir.join("ik_baked.skel");
    fs::write(&in_json, export_spine_json_value(&rig).to_json_string(true)).unwrap();

    let o = Command::new(bin)
        .args([
            "bake-ik",
            in_json.to_str().unwrap(),
            "--fps",
            "60",
            "--tolerance",
            "0.02",
            "--strip-ik",
            "--out",
            out_skel.to_str().unwrap(),
            "--json",
        ])
        .output()
        .expect("run tendo bake-ik");
    assert!(o.status.success(), "bake-ik failed: {}", String::from_utf8_lossy(&o.stderr));

    let baked = tendo::spine_skel::import_spine_skel(&fs::read(&out_skel).unwrap(), "rt").unwrap();
    assert!(baked.constraints.ik.is_empty());

    let mut p_ik = SkeletonPose::from_data(&rig.skeleton);
    let mut c_ik = rig.constraints.clone();
    rig.animations[0].apply(&rig.skeleton, &mut p_ik, Some(&mut c_ik), ApplyParams { time: 0.25, alpha: 1.0, blend: MixBlend::Replace, bone_mask: None });
    p_ik.update_world_transforms(&rig.skeleton);
    c_ik.apply_all(&rig.skeleton, &mut p_ik);

    let mut p_fk = SkeletonPose::from_data(&baked.skeleton);
    baked.animations[0].apply(&baked.skeleton, &mut p_fk, None, ApplyParams { time: 0.25, alpha: 1.0, blend: MixBlend::Replace, bone_mask: None });
    p_fk.update_world_transforms(&baked.skeleton);
    for &bi in &[upper, lower] {
        let err = shortest_angle_delta_deg(
            p_ik.bones[bi].world.world_rotation_x_deg(),
            p_fk.bones[bi].world.world_rotation_x_deg(),
        ).abs();
        assert!(err < 0.1, "CLI bake-ik angle drift={err}");
    }

    // 4-Engine Grand Slam `tendo sheet --format all` (Aseprite + TexturePacker + Godot + Unity!)
    let sheet_dir = dir.join("grand_slam");
    let sh = Command::new(bin)
        .args([
            "sheet",
            in_json.to_str().unwrap(),
            "--fps",
            "10",
            "--size",
            "96",
            "--autocrop",
            "--format",
            "all",
            "--out",
            sheet_dir.to_str().unwrap(),
        ])
        .output()
        .expect("run tendo sheet grand slam");
    assert!(sh.status.success(), "sheet failed: {}", String::from_utf8_lossy(&sh.stderr));
    assert!(sheet_dir.join("master_sheet.png").exists());
    assert!(sheet_dir.join("master_sheet_aseprite.json").exists());
    assert!(sheet_dir.join("master_sheet_texturepacker.json").exists());
    assert!(sheet_dir.join("master_sheet_godot.tres").exists());
    let meta = fs::read_to_string(sheet_dir.join("master_sheet.png.meta")).unwrap();
    assert!(meta.contains("spriteMode: 2") && meta.contains("name: aim_0000"));

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn cli_batch_processes_directory_writes_batch_report_and_handles_corrupt_file_gracefully_end_to_end() {
    use std::process::Command;
    use tendo::animation::{AnimationClip, Curve, RigAsset, ScalarKeyframe};
    use tendo::constraints::ConstraintRig;
    use tendo::json::parse_json;
    use tendo::skeleton::{BoneData, SkeletonData};
    use tendo::spine_io::export_spine_json_value;

    let bin = env!("CARGO_BIN_EXE_tendo");
    let dir = std::env::temp_dir().join("tendo_e2e_v4525_batch");
    let _ = fs::remove_dir_all(&dir);
    let in_clean = dir.join("clean_in");
    let out_clean = dir.join("clean_out");
    fs::create_dir_all(&in_clean).unwrap();

    for name in ["alpha", "beta"] {
        let mut s = SkeletonData::new(name);
        let root = s.add_bone(BoneData::new("root", None));
        let torso = s.add_bone(BoneData::new("torso", Some(root)).with_length(20.0));
        let _dead = s.add_bone(BoneData::new("unused_leaf", Some(root)));
        s.compute_bind_poses();
        let mut c = AnimationClip::new("idle", 1.0, true);
        let mut frames = Vec::new();
        for i in 0..=10 {
            let t = i as f32 * 0.1;
            frames.push(ScalarKeyframe::new(t, if t <= 0.5 { t * 20.0 } else { (1.0 - t) * 20.0 }, Curve::Linear));
        }
        c.add_rotate(torso, frames);
        let rig = RigAsset {
            skeleton: s,
            constraints: ConstraintRig::default(),
            physics_chains: Vec::new(),
            animations: vec![c],
        };
        fs::write(
            in_clean.join(format!("{name}.json")),
            export_spine_json_value(&rig).to_json_string(true),
        )
        .unwrap();
    }

    // 1. Clean directory -> exits 0, prunes dead bones, optimizes keyframes, writes batch_report.json
    let o1 = Command::new(bin)
        .args([
            "batch",
            in_clean.to_str().unwrap(),
            "--out",
            out_clean.to_str().unwrap(),
            "--prune",
            "--optimize",
            "0.01",
            "--scale",
            "0.5",
            "--format",
            "skel",
            "--json",
        ])
        .output()
        .expect("run tendo batch clean");
    assert!(o1.status.success(), "clean batch failed: {}", String::from_utf8_lossy(&o1.stderr));
    let rep1 = parse_json(&fs::read_to_string(out_clean.join("batch_report.json")).unwrap()).unwrap();
    assert_eq!(rep1.get("passed").and_then(|v| v.as_bool()), Some(true));
    assert_eq!(rep1.get("succeeded").and_then(|v| v.as_i64()), Some(2));
    assert!(out_clean.join("alpha.skel").exists() && out_clean.join("beta.skel").exists());

    // 2. Inject corrupt .skel file -> batch must NOT panic, processes valid rigs, records error, exits non-zero
    fs::write(in_clean.join("corrupt.skel"), b"\xFF\xFF\x00bad_binary").unwrap();
    let out_mixed = dir.join("mixed_out");
    let o2 = Command::new(bin)
        .args([
            "batch",
            in_clean.to_str().unwrap(),
            "--out",
            out_mixed.to_str().unwrap(),
            "--format",
            "skel",
        ])
        .output()
        .expect("run tendo batch mixed");
    assert!(!o2.status.success(), "mixed batch with corrupt file must exit non-zero");
    let rep2 = parse_json(&fs::read_to_string(out_mixed.join("batch_report.json")).unwrap()).unwrap();
    assert_eq!(rep2.get("passed").and_then(|v| v.as_bool()), Some(false));
    assert_eq!(rep2.get("succeeded").and_then(|v| v.as_i64()), Some(2));
    assert_eq!(rep2.get("failed").and_then(|v| v.as_i64()), Some(1));

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn cli_bake_all_exports_zero_constraint_fk_skel_and_spine_38_end_to_end() {
    use std::process::Command;
    use tendo::animation::{AnimationClip, ApplyParams, Curve, MixBlend, RigAsset, ScalarKeyframe, Vec2Keyframe};
    use tendo::constraints::{ConstraintRig, IkConstraintData, PathConstraintData, TransformConstraintData};
    use tendo::math::{Vec2, shortest_angle_delta_deg};
    use tendo::skeleton::{Attachment, BoneData, PathAttachment, SkeletonData, SkeletonPose, SlotData};
    use tendo::spine_io::export_spine_json_value;

    let bin = env!("CARGO_BIN_EXE_tendo");
    let dir = std::env::temp_dir().join("tendo_e2e_v4526_bake_all");
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();

    let mut s = SkeletonData::new("all_c");
    let root = s.add_bone(BoneData::new("root", None));
    let upper = s.add_bone(BoneData::new("upper", Some(root)).with_length(40.0));
    let lower = s.add_bone(BoneData::new("lower", Some(upper)).with_pos(40.0, 0.0).with_length(35.0));
    let target = s.add_bone(BoneData::new("target", Some(root)).with_pos(55.0, 15.0));
    let follower = s.add_bone(BoneData::new("follower", Some(root)).with_pos(-20.0, 10.0).with_length(25.0));
    let slider = s.add_bone(BoneData::new("slider", Some(root)).with_length(20.0));
    s.add_slot(SlotData::new("track", root));
    s.default_skin.insert(
        "track",
        Attachment::Path(PathAttachment {
            name: "track".into(),
            closed: false,
            constant_speed: true,
            vertices: vec![
                Vec2::new(0.0, 0.0), Vec2::new(0.0, 0.0), Vec2::new(20.0, 10.0),
                Vec2::new(40.0, 10.0), Vec2::new(60.0, 0.0), Vec2::new(80.0, 0.0),
            ],
            lengths: vec![62.0],
        }),
    );
    s.compute_bind_poses();

    let mut clip = AnimationClip::new("act", 0.5, false);
    clip.add_translate(target, vec![Vec2Keyframe::new(0.0, 0.0, 0.0, Curve::Linear), Vec2Keyframe::new(0.5, -10.0, 20.0, Curve::Linear)]);
    clip.add_rotate(target, vec![ScalarKeyframe::new(0.0, 0.0, Curve::Linear), ScalarKeyframe::new(0.5, 40.0, Curve::Linear)]);
    clip.add_path_position(0, vec![ScalarKeyframe::new(0.0, 0.1, Curve::Linear), ScalarKeyframe::new(0.5, 0.8, Curve::Linear)]);

    let mut constraints = ConstraintRig::default();
    constraints.ik.push(IkConstraintData::two_bone("arm_ik", upper, lower, target, true));
    let mut xf = TransformConstraintData::new("xf", vec![follower], target);
    xf.translate_mix_x = 0.0;
    xf.translate_mix_y = 0.0;
    constraints.transform.push(xf);
    constraints.path.push(PathConstraintData::new("pth", vec![slider], "track"));

    let rig = RigAsset {
        skeleton: s,
        constraints,
        physics_chains: Vec::new(),
        animations: vec![clip],
    };

    let in_json = dir.join("in.json");
    let out_skel = dir.join("pure_fk.skel");
    let out_38 = dir.join("pure_fk_38.json");
    fs::write(&in_json, export_spine_json_value(&rig).to_json_string(true)).unwrap();

    let o1 = Command::new(bin)
        .args(["bake-all", in_json.to_str().unwrap(), "--fps", "60", "--tolerance", "0.01", "--out", out_skel.to_str().unwrap(), "--json"])
        .output()
        .expect("run tendo bake-all skel");
    assert!(o1.status.success(), "bake-all failed: {}", String::from_utf8_lossy(&o1.stderr));

    let baked = tendo::spine_skel::import_spine_skel(&fs::read(&out_skel).unwrap(), "rt").unwrap();
    assert!(baked.constraints.ik.is_empty());
    assert!(baked.constraints.transform.is_empty());
    assert!(baked.constraints.path.is_empty());

    let mut p_live = SkeletonPose::from_data(&rig.skeleton);
    let mut c_live = rig.constraints.clone();
    rig.animations[0].apply(&rig.skeleton, &mut p_live, Some(&mut c_live), ApplyParams { time: 0.25, alpha: 1.0, blend: MixBlend::Replace, bone_mask: None });
    p_live.update_world_transforms(&rig.skeleton);
    c_live.apply_all(&rig.skeleton, &mut p_live);

    let mut p_fk = SkeletonPose::from_data(&baked.skeleton);
    baked.animations[0].apply(&baked.skeleton, &mut p_fk, None, ApplyParams { time: 0.25, alpha: 1.0, blend: MixBlend::Replace, bone_mask: None });
    p_fk.update_world_transforms(&baked.skeleton);

    for &bi in &[upper, lower, follower, slider] {
        let d_rot = shortest_angle_delta_deg(p_live.bones[bi].world.world_rotation_x_deg(), p_fk.bones[bi].world.world_rotation_x_deg()).abs();
        let d_pos = p_live.bones[bi].world_origin().distance(p_fk.bones[bi].world_origin());
        assert!(d_rot < 0.2 && d_pos < 0.05, "bone {bi}: rot={d_rot} pos={d_pos}");
    }

    // Also verify `--spine-version 3.8` pure-FK export
    let o2 = Command::new(bin)
        .args(["bake-all", in_json.to_str().unwrap(), "--spine-version", "3.8", "--out", out_38.to_str().unwrap()])
        .output()
        .expect("run tendo bake-all 3.8");
    assert!(o2.status.success());
    let s38 = fs::read_to_string(&out_38).unwrap();
    assert!(s38.contains("3.8.99"));

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn cli_atlas_fix_and_sheet_bleed_premultiply_end_to_end() {
    use std::process::Command;
    use tendo::animation::{AnimationClip, RigAsset};
    use tendo::atlas::pack_atlas;
    use tendo::constraints::ConstraintRig;
    use tendo::image::{LayerImage, RgbaImage};
    use tendo::math::Color;
    use tendo::skeleton::{Attachment, BoneData, RegionAttachment, SkeletonData, SlotData};
    use tendo::spine_io::export_spine_json_value;

    let bin = env!("CARGO_BIN_EXE_tendo");
    let dir = std::env::temp_dir().join("tendo_e2e_v4526_atlas_fix");
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();

    // 1. Standalone `tendo atlas-fix --bleed 2` & `--premultiply`
    let mut raw = RgbaImage::new(11, 11);
    raw.set_pixel(5, 5, [200, 100, 50, 255]);
    raw.set_pixel(6, 5, [200, 100, 50, 128]);
    let in_png = dir.join("sprite.png");
    let bled_png = dir.join("sprite_bled.png");
    let pma_png = dir.join("sprite_pma.png");
    raw.save_png(&in_png).unwrap();

    let o_bleed = Command::new(bin)
        .args(["atlas-fix", in_png.to_str().unwrap(), "--out", bled_png.to_str().unwrap(), "--bleed", "2"])
        .output()
        .expect("run tendo atlas-fix bleed");
    assert!(o_bleed.status.success(), "atlas-fix failed: {}", String::from_utf8_lossy(&o_bleed.stderr));
    let bled = RgbaImage::load_png(&bled_png).unwrap();
    assert_eq!(bled.get_pixel(5, 5), [200, 100, 50, 255]);
    assert_eq!(bled.get_pixel(4, 5), [200, 100, 50, 0]);
    assert_eq!(bled.get_pixel(3, 5), [200, 100, 50, 0]);
    assert_eq!(bled.get_pixel(2, 5), [0, 0, 0, 0]);

    let o_pma = Command::new(bin)
        .args(["atlas-fix", in_png.to_str().unwrap(), "--out", pma_png.to_str().unwrap(), "--premultiply"])
        .output()
        .expect("run tendo atlas-fix pma");
    assert!(o_pma.status.success());
    let pma = RgbaImage::load_png(&pma_png).unwrap();
    assert_eq!(pma.get_pixel(5, 5), [200, 100, 50, 255]);
    assert_eq!(pma.get_pixel(6, 5), [100, 50, 25, 128]);
    assert_eq!(pma.get_pixel(0, 0), [0, 0, 0, 0]);

    // 2. `tendo sheet --bleed 2` produces transparent halo with non-zero bled RGB
    let mut tex = RgbaImage::new(24, 24);
    for y in 6..18 {
        for x in 6..18 {
            tex.set_pixel(x, y, [220, 60, 180, 255]);
        }
    }
    let atlas = pack_atlas(
        "bleed_rig.png",
        &[LayerImage {
            name: "gem".into(),
            offset_x: 0,
            offset_y: 0,
            opacity: 1.0,
            visible: true,
            image: tex,
        }],
        2,
        true,
        true,
    )
    .unwrap();
    atlas.save(&dir, "bleed_rig.atlas").unwrap();
    let mut s = SkeletonData::new("bleed_rig");
    s.width = 64.0;
    s.height = 64.0;
    let r = s.add_bone(BoneData::new("root", None));
    s.add_slot(SlotData::new("gem", r));
    s.default_skin.insert(
        "gem",
        Attachment::Region(RegionAttachment {
            name: "gem".into(),
            region_name: "gem".into(),
            x: 0.0,
            y: 0.0,
            rotation: 0.0,
            scale_x: 1.0,
            scale_y: 1.0,
            width: 24.0,
            height: 24.0,
            color: Color::WHITE,
        }),
    );
    s.compute_bind_poses();
    let rig = RigAsset {
        skeleton: s,
        constraints: ConstraintRig::default(),
        physics_chains: Vec::new(),
        animations: vec![AnimationClip::new("idle", 0.2, true)],
    };
    let rig_json = dir.join("bleed_rig.json");
    fs::write(&rig_json, export_spine_json_value(&rig).to_json_string(true)).unwrap();
    let sheet_out = dir.join("sheet_bled");
    let o_sh = Command::new(bin)
        .args([
            "sheet",
            rig_json.to_str().unwrap(),
            "--fps",
            "10",
            "--size",
            "64",
            "--bleed",
            "2",
            "--format",
            "unity",
            "--out",
            sheet_out.to_str().unwrap(),
        ])
        .output()
        .expect("run tendo sheet --bleed");
    assert!(o_sh.status.success(), "sheet --bleed failed: {}", String::from_utf8_lossy(&o_sh.stderr));
    let sh_img = RgbaImage::load_png(sheet_out.join("master_sheet.png")).unwrap();
    assert!(
        sh_img.data.chunks_exact(4).any(|px| px[3] == 0 && (px[0] > 0 || px[1] > 0 || px[2] > 0)),
        "master_sheet.png with --bleed 2 must contain alpha==0 pixels with bled RGB"
    );

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn cli_trace_mesh_outputs_spine_42_mesh_json_and_overdraw_savings_end_to_end() {
    use std::process::Command;
    use tendo::image::RgbaImage;
    use tendo::json::parse_json;

    let bin = env!("CARGO_BIN_EXE_tendo");
    let dir = std::env::temp_dir().join("tendo_e2e_v4527_trace_mesh");
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();

    let mut diamond = RgbaImage::new(100, 100);
    for y in 0..100i32 {
        for x in 0..100i32 {
            if (x - 50).abs() + (y - 50).abs() <= 42 {
                diamond.set_pixel(x as u32, y as u32, [255, 200, 50, 255]);
            }
        }
    }
    let in_png = dir.join("gem.png");
    let out_json = dir.join("gem_mesh.json");
    diamond.save_png(&in_png).unwrap();

    let o = Command::new(bin)
        .args([
            "trace-mesh",
            in_png.to_str().unwrap(),
            "--threshold",
            "10",
            "--padding",
            "2",
            "--max-verts",
            "8",
            "--out",
            out_json.to_str().unwrap(),
            "--json",
        ])
        .output()
        .expect("run tendo trace-mesh");
    assert!(o.status.success(), "trace-mesh failed: {}", String::from_utf8_lossy(&o.stderr));

    let j = parse_json(&fs::read_to_string(&out_json).unwrap()).unwrap();
    assert_eq!(j.get("type").and_then(|v| v.as_str()), Some("mesh"));
    let vcnt = j.get("vertexCount").and_then(|v| v.as_i64()).unwrap_or(0);
    assert!((4..=8).contains(&vcnt));
    let savings = j.get("overdrawSavingsPct").and_then(|v| v.as_f64()).unwrap_or(0.0);
    assert!(savings > 35.0, "expected >35% savings, got {savings}");

    // Empty transparent PNG fails cleanly with non-zero exit
    let blank = dir.join("blank.png");
    RgbaImage::new(32, 32).save_png(&blank).unwrap();
    let bad = Command::new(bin)
        .args(["trace-mesh", blank.to_str().unwrap()])
        .output()
        .expect("run trace-mesh blank");
    assert!(!bad.status.success());

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn cli_end_to_end_pipeline_auto_anim_bake_all_optimize_slice_concat_validate() {
    use std::process::Command;
    use tendo::animation::RigAsset;
    use tendo::constraints::{ConstraintRig, IkConstraintData};
    use tendo::skeleton::{BoneData, SkeletonData, SlotData};
    use tendo::spine_io::export_spine_json_value;

    let bin = env!("CARGO_BIN_EXE_tendo");
    let dir = std::env::temp_dir().join("tendo_e2e_v4527_full_pipeline");
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();

    let mut s = SkeletonData::new("runner");
    let root = s.add_bone(BoneData::new("root", None));
    let hips = s.add_bone(BoneData::new("hips", Some(root)).with_pos(0.0, 20.0).with_length(15.0));
    let torso = s.add_bone(BoneData::new("torso", Some(hips)).with_pos(0.0, 15.0).with_length(30.0));
    let leg_l = s.add_bone(BoneData::new("leg_l", Some(hips)).with_pos(-8.0, 0.0).with_length(28.0));
    let leg_r = s.add_bone(BoneData::new("leg_r", Some(hips)).with_pos(8.0, 0.0).with_length(28.0));
    let arm_l = s.add_bone(BoneData::new("arm_l", Some(torso)).with_pos(-12.0, 24.0).with_length(22.0));
    let hand_tgt = s.add_bone(BoneData::new("hand_tgt", Some(root)).with_pos(-30.0, 45.0));
    s.add_slot(SlotData::new("body", torso));
    s.compute_bind_poses();
    let mut constraints = ConstraintRig::default();
    constraints.ik.push(IkConstraintData {
        name: "aim_l".into(),
        order: 0,
        bones: vec![arm_l],
        target_bone: hand_tgt,
        mix: 1.0,
        softness: 0.0,
        bend_positive: true,
        compress: false,
        stretch: false,
    });
    let _ = (leg_l, leg_r);
    let rig = RigAsset {
        skeleton: s,
        constraints,
        physics_chains: Vec::new(),
        animations: Vec::new(),
    };
    let p0 = dir.join("0_base.json");
    let p1 = dir.join("1_walk.skel");
    let p2 = dir.join("2_fk.skel");
    let p3 = dir.join("3_opt.skel");
    let p4a = dir.join("4a_half1.skel");
    let p4b = dir.join("4b_half2.skel");
    let p5 = dir.join("5_merged.skel");
    let p6 = dir.join("6_rejoined.skel");
    fs::write(&p0, export_spine_json_value(&rig).to_json_string(true)).unwrap();

    let run = |args: &[&str]| {
        let o = Command::new(bin).args(args).output().expect("run tendo");
        assert!(o.status.success(), "cmd {:?} failed: {}", args, String::from_utf8_lossy(&o.stderr));
    };

    run(&["auto-anim", p0.to_str().unwrap(), "--kind", "walk", "--duration", "1.0", "--out", p1.to_str().unwrap()]);
    run(&["bake-all", p1.to_str().unwrap(), "--fps", "30", "--tolerance", "0.02", "--out", p2.to_str().unwrap()]);
    run(&["optimize", p2.to_str().unwrap(), "--tolerance", "0.05", "--out", p3.to_str().unwrap()]);
    run(&["slice", p3.to_str().unwrap(), "--clip", "walk", "--start", "0.0", "--end", "0.5", "--name", "part1", "--only", "--out", p4a.to_str().unwrap()]);
    run(&["slice", p3.to_str().unwrap(), "--clip", "walk", "--start", "0.5", "--end", "1.0", "--name", "part2", "--only", "--out", p4b.to_str().unwrap()]);
    run(&["merge-clips", p4a.to_str().unwrap(), "--from", p4b.to_str().unwrap(), "--out", p5.to_str().unwrap()]);
    run(&["concat", p5.to_str().unwrap(), "--clips", "part1,part2", "--name", "walk_rebuilt", "--only", "--out", p6.to_str().unwrap()]);
    run(&["validate", p6.to_str().unwrap()]);

    let final_rig = tendo::spine_skel::import_spine_skel(&fs::read(&p6).unwrap(), "fin").unwrap();
    assert!(final_rig.constraints.ik.is_empty());
    assert_eq!(final_rig.animations.len(), 1);
    assert_eq!(final_rig.animations[0].name, "walk_rebuilt");
    assert!((final_rig.animations[0].duration - 1.0).abs() < 1e-2);

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn cli_pose_rename_scale_and_diff_regression_end_to_end() {
    use std::process::Command;
    use tendo::animation::{AnimationClip, Curve, RigAsset, ScalarKeyframe};
    use tendo::constraints::ConstraintRig;
    use tendo::json::parse_json;
    use tendo::skeleton::{BoneData, SkeletonData};
    use tendo::spine_io::export_spine_json_value;

    let bin = env!("CARGO_BIN_EXE_tendo");
    let dir = std::env::temp_dir().join("tendo_e2e_v4527_cross_tools");
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();

    let mut s = SkeletonData::new("hero");
    let root = s.add_bone(BoneData::new("root", None));
    let arm = s.add_bone(BoneData::new("OldArm", Some(root)).with_pos(10.0, 20.0).with_length(40.0));
    s.compute_bind_poses();
    let mut c = AnimationClip::new("Swing_01", 1.0, false);
    c.add_rotate(arm, vec![ScalarKeyframe::new(0.0, 0.0, Curve::Linear), ScalarKeyframe::new(1.0, 60.0, Curve::Linear)]);
    let rig = RigAsset {
        skeleton: s,
        constraints: ConstraintRig::default(),
        physics_chains: Vec::new(),
        animations: vec![c],
    };
    let p0 = dir.join("base.json");
    let p1 = dir.join("renamed.skel");
    let p2 = dir.join("scaled.skel");
    let p3 = dir.join("posed.skel");
    fs::write(&p0, export_spine_json_value(&rig).to_json_string(true)).unwrap();

    for args in [
        vec!["rename", p0.to_str().unwrap(), "--bones", "OldArm=arm_r", "--clips", "Swing_01=slash", "--out", p1.to_str().unwrap()],
        vec!["scale", p1.to_str().unwrap(), "--factor", "0.5", "--out", p2.to_str().unwrap()],
        vec!["pose", p2.to_str().unwrap(), "--clip", "slash", "--time", "0.5", "--name", "mid_slash", "--out", p3.to_str().unwrap()],
    ] {
        let o = Command::new(bin).args(&args).output().expect("run cli");
        assert!(o.status.success(), "{:?} failed: {}", args, String::from_utf8_lossy(&o.stderr));
    }

    let diff = Command::new(bin)
        .args(["diff", p2.to_str().unwrap(), p3.to_str().unwrap(), "--json"])
        .output()
        .expect("run diff");
    assert!(diff.status.success());
    let dj = parse_json(&String::from_utf8_lossy(&diff.stdout)).unwrap();
    assert_eq!(dj.get("identical").and_then(|v| v.as_bool()), Some(false));
    assert_eq!(
        dj.get("animations")
            .and_then(|a| a.get("added"))
            .and_then(|v| v.as_array())
            .map(|a| a.len()),
        Some(1)
    );

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn cli_tight_mesh_optimizes_rig_passes_validate_and_preserves_rendered_pixels_end_to_end() {
    use std::process::Command;
    use tendo::animation::RigAsset;
    use tendo::atlas::pack_atlas;
    use tendo::constraints::ConstraintRig;
    use tendo::image::{LayerImage, RgbaImage};
    use tendo::json::parse_json;
    use tendo::math::{Color, Vec2};
    use tendo::renderer::{RenderConfig, render_frame};
    use tendo::skeleton::{
        Attachment, BoneData, RegionAttachment, SkeletonData, SkeletonPose, SlotData,
    };
    use tendo::spine_io::export_spine_json_value;

    let bin = env!("CARGO_BIN_EXE_tendo");
    let dir = std::env::temp_dir().join("tendo_e2e_v4528_tight_mesh");
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();

    let mut diamond = RgbaImage::new(80, 80);
    for y in 0..80i32 {
        for x in 0..80i32 {
            if (x - 40).abs() + (y - 40).abs() <= 34 {
                diamond.set_pixel(x as u32, y as u32, [255, 190, 40, 255]);
            }
        }
    }
    let mut circle = RgbaImage::new(80, 80);
    for y in 0..80i32 {
        for x in 0..80i32 {
            let (dx, dy) = (x - 40, y - 40);
            if dx * dx + dy * dy <= 32 * 32 {
                circle.set_pixel(x as u32, y as u32, [60, 220, 255, 255]);
            }
        }
    }
    let atlas = pack_atlas(
        "hero.png",
        &[
            LayerImage { name: "gem".into(), offset_x: 0, offset_y: 0, opacity: 1.0, visible: true, image: diamond },
            LayerImage { name: "orb".into(), offset_x: 0, offset_y: 0, opacity: 1.0, visible: true, image: circle },
        ],
        2,
        false,
        true,
    )
    .unwrap();
    atlas.save(&dir, "hero.atlas").unwrap();

    let mut s = SkeletonData::new("hero");
    s.width = 200.0;
    s.height = 200.0;
    let root = s.add_bone(BoneData::new("root", None));
    let b1 = s.add_bone(BoneData::new("b1", Some(root)).with_pos(-42.0, 0.0));
    let b2 = s.add_bone(BoneData::new("b2", Some(root)).with_pos(42.0, 0.0));
    s.add_slot(SlotData::new("gem", b1));
    s.add_slot(SlotData::new("orb", b2));
    s.default_skin.insert(
        "gem",
        Attachment::Region(RegionAttachment {
            name: "gem".into(), region_name: "gem".into(),
            x: 0.0, y: 0.0, rotation: 0.0, scale_x: 1.0, scale_y: 1.0,
            width: 80.0, height: 80.0, color: Color::WHITE,
        }),
    );
    s.default_skin.insert(
        "orb",
        Attachment::Region(RegionAttachment {
            name: "orb".into(), region_name: "orb".into(),
            x: 0.0, y: 0.0, rotation: 20.0, scale_x: 1.0, scale_y: 1.0,
            width: 80.0, height: 80.0, color: Color::WHITE,
        }),
    );
    s.compute_bind_poses();
    let rig = RigAsset {
        skeleton: s,
        constraints: ConstraintRig::default(),
        physics_chains: Vec::new(),
        animations: Vec::new(),
    };

    let in_json = dir.join("hero.json");
    let atlas_p = dir.join("hero.atlas");
    let out_skel = dir.join("hero_tight.skel");
    fs::write(&in_json, export_spine_json_value(&rig).to_json_string(true)).unwrap();

    let o = Command::new(bin)
        .args([
            "tight-mesh",
            in_json.to_str().unwrap(),
            "--atlas",
            atlas_p.to_str().unwrap(),
            "--threshold",
            "10",
            "--padding",
            "2",
            "--max-verts",
            "10",
            "--min-savings",
            "10",
            "--out",
            out_skel.to_str().unwrap(),
            "--json",
        ])
        .output()
        .expect("run tendo tight-mesh");
    assert!(o.status.success(), "tight-mesh failed: {}", String::from_utf8_lossy(&o.stderr));

    let rep = parse_json(&String::from_utf8_lossy(&o.stdout)).expect("parse tight-mesh json");
    assert_eq!(rep.get("convertedRegions").and_then(|v| v.as_i64()), Some(2));
    let savings = rep.get("totalOverdrawSavingsPct").and_then(|v| v.as_f64()).unwrap_or(0.0);
    assert!(savings > 20.0, "expected >20% overdraw savings, got {savings}");

    // Passes `tendo validate` cleanly
    let val = Command::new(bin)
        .args(["validate", out_skel.to_str().unwrap()])
        .output()
        .expect("run validate");
    assert!(val.status.success(), "validate failed: {}", String::from_utf8_lossy(&val.stderr));

    // Visual pixel parity check (0 clipped visible pixels!)
    let opt = tendo::spine_skel::import_spine_skel(&fs::read(&out_skel).unwrap(), "opt").unwrap();
    let mut p0 = SkeletonPose::from_data(&rig.skeleton);
    p0.update_world_transforms(&rig.skeleton);
    let mut p1 = SkeletonPose::from_data(&opt.skeleton);
    p1.update_world_transforms(&opt.skeleton);
    let rcfg = RenderConfig {
        width: 200,
        height: 200,
        ssaa: 1,
        camera_center: Vec2::ZERO,
        zoom: 1.0,
        background: [0, 0, 0, 0],
        ground_shadow: None,
    };
    let img0 = render_frame(&rig.skeleton, &p0, &atlas, &rcfg, None, None, None);
    let img1 = render_frame(&opt.skeleton, &p1, &atlas, &rcfg, None, None, None);
    for (a, b) in img0.data.chunks_exact(4).zip(img1.data.chunks_exact(4)) {
        assert!(!(a[3] > 20 && b[3] == 0), "CLI tight-mesh clipped a visible pixel!");
    }

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn cli_atlas_repack_prunes_dead_regions_and_convert_exports_tendo_dsl_end_to_end() {
    use std::process::Command;
    use tendo::animation::{ApplyParams, MixBlend, RigAsset};
    use tendo::atlas::{TextureAtlas, pack_atlas};
    use tendo::dsl::{compile_dsl, parse_dsl};
    use tendo::image::{LayerImage, RgbaImage};
    use tendo::json::parse_json;
    use tendo::math::Vec2;
    use tendo::renderer::{RenderConfig, render_frame};
    use tendo::skeleton::{Attachment, BoneData, RegionAttachment, SkeletonData, SkeletonPose, SlotData};
    use tendo::spine_io::export_spine_json_value;

    let bin = env!("CARGO_BIN_EXE_tendo");
    let dir = std::env::temp_dir().join("tendo_e2e_v4529_repack_dsl");
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();

    // 1. Create 2 live regions + 4 large dead regions -> verify `tendo atlas-repack` prunes all 4 & renders pixel-identically
    let make_layer = |name: &str, w: u32, h: u32, c: [u8; 4]| {
        let mut img = RgbaImage::new(w, h);
        for y in 2..(h - 2) {
            for x in 2..(w - 2) {
                img.set_pixel(x, y, [c[0], c[1].saturating_add((x % 15) as u8), c[2], c[3]]);
            }
        }
        LayerImage { name: name.into(), offset_x: 0, offset_y: 0, opacity: 1.0, visible: true, image: img }
    };
    let layers = vec![
        make_layer("torso_tex", 44, 52, [210, 80, 90, 255]),
        make_layer("head_tex", 34, 34, [90, 180, 230, 255]),
        make_layer("orphan_1", 112, 112, [60, 60, 60, 255]),
        make_layer("orphan_2", 112, 112, [70, 70, 70, 255]),
        make_layer("orphan_3", 112, 112, [80, 80, 80, 255]),
        make_layer("orphan_4", 112, 112, [90, 90, 90, 255]),
    ];
    let atlas = pack_atlas("bloated.png", &layers, 2, false, true).expect("pack bloated");
    atlas.save(&dir, "bloated.atlas").expect("save bloated atlas");

    let mut skel = SkeletonData::new("paladin");
    let root = skel.add_bone(BoneData::new("root", None));
    let torso = skel.add_bone(BoneData::new("torso", Some(root)).with_pos(0.0, 10.0).with_length(45.0).with_rotation(90.0));
    let head = skel.add_bone(BoneData::new("head", Some(torso)).with_pos(45.0, 0.0).with_length(25.0));
    skel.add_slot(SlotData::new("torso", torso));
    skel.add_slot(SlotData::new("head", head));
    let mk_r = |name: &str, rname: &str, w: f32, h: f32| RegionAttachment {
        name: name.into(),
        region_name: rname.into(),
        x: 0.0,
        y: 0.0,
        rotation: 0.0,
        scale_x: 1.0,
        scale_y: 1.0,
        width: w,
        height: h,
        color: tendo::math::Color::WHITE,
    };
    skel.default_skin.insert("torso", Attachment::Region(mk_r("torso", "torso_tex", 44.0, 52.0)));
    skel.default_skin.insert("head", Attachment::Region(mk_r("head", "head_tex", 34.0, 34.0)));
    skel.compute_bind_poses();
    let mut rig = RigAsset {
        skeleton: skel,
        constraints: tendo::constraints::ConstraintRig::default(),
        physics_chains: Vec::new(),
        animations: Vec::new(),
    };
    let mut clip = tendo::animation::AnimationClip::new("nod", 1.0, true);
    clip.add_rotate(
        head,
        vec![
            tendo::animation::ScalarKeyframe::new(0.0, 0.0, tendo::animation::Curve::EASE_IN_OUT),
            tendo::animation::ScalarKeyframe::new(0.5, 22.0, tendo::animation::Curve::EASE_IN_OUT),
            tendo::animation::ScalarKeyframe::new(1.0, 0.0, tendo::animation::Curve::Linear),
        ],
    );
    rig.animations.push(clip);

    let in_json = dir.join("paladin.json");
    let out_atlas_p = dir.join("compact.atlas");
    fs::write(&in_json, export_spine_json_value(&rig).to_json_string(true)).unwrap();

    let o_repack = Command::new(bin)
        .args([
            "atlas-repack",
            in_json.to_str().unwrap(),
            "--atlas",
            dir.join("bloated.atlas").to_str().unwrap(),
            "--out",
            out_atlas_p.to_str().unwrap(),
            "--padding",
            "2",
            "--json",
        ])
        .output()
        .expect("run atlas-repack");
    assert!(o_repack.status.success(), "atlas-repack failed: {}", String::from_utf8_lossy(&o_repack.stderr));
    let rep_j = parse_json(&String::from_utf8_lossy(&o_repack.stdout)).expect("parse repack json");
    assert_eq!(rep_j.get("beforeRegions").and_then(|v| v.as_i64()), Some(6));
    assert_eq!(rep_j.get("afterRegions").and_then(|v| v.as_i64()), Some(2));
    assert_eq!(rep_j.get("droppedRegions").and_then(|v| v.as_i64()), Some(4));
    let vram_sav = rep_j.get("vramSavingsPct").and_then(|v| v.as_f64()).unwrap_or(0.0);
    assert!(vram_sav > 50.0, "expected >50% VRAM savings, got {vram_sav}");

    let compact_atlas = TextureAtlas::load_spine_atlas(&out_atlas_p).expect("load compact atlas");
    let mut pose = SkeletonPose::from_data(&rig.skeleton);
    pose.update_world_transforms(&rig.skeleton);
    let rcfg = RenderConfig {
        width: 160,
        height: 160,
        ssaa: 1,
        camera_center: Vec2::ZERO,
        zoom: 1.0,
        background: [0, 0, 0, 0],
        ground_shadow: None,
    };
    let img_old = render_frame(&rig.skeleton, &pose, &atlas, &rcfg, None, None, None);
    let img_new = render_frame(&rig.skeleton, &pose, &compact_atlas, &rcfg, None, None, None);
    let mut visible_px = 0usize;
    for (a, b) in img_old.data.chunks_exact(4).zip(img_new.data.chunks_exact(4)) {
        assert_eq!(a[3], b[3], "CLI repacked atlas alpha mismatch");
        if a[3] > 0 {
            visible_px += 1;
            assert_eq!(a, b, "CLI repacked atlas visible pixel mismatch");
        }
    }
    assert!(visible_px > 2000);

    // 2. `tendo convert paladin.json --out paladin.tendo` -> reparse & recompile & verify pose parity < 1e-3!
    let out_dsl = dir.join("paladin.tendo");
    let o_conv = Command::new(bin)
        .args([
            "convert",
            in_json.to_str().unwrap(),
            "--out",
            out_dsl.to_str().unwrap(),
            "--json",
        ])
        .output()
        .expect("run convert -> .tendo");
    assert!(o_conv.status.success(), "convert -> .tendo failed: {}", String::from_utf8_lossy(&o_conv.stderr));
    let conv_j = parse_json(&String::from_utf8_lossy(&o_conv.stdout)).expect("parse convert json");
    assert_eq!(conv_j.get("outputFormat").and_then(|v| v.as_str()), Some("tendo-dsl"));

    let dsl_text = fs::read_to_string(&out_dsl).expect("read .tendo");
    let (rebuilt, _) = compile_dsl(&parse_dsl(&dsl_text).expect("reparse .tendo"), &[]).expect("recompile .tendo");
    assert_eq!(rebuilt.skeleton.bones.len(), rig.skeleton.bones.len());
    assert_eq!(rebuilt.animations.len(), 1);

    for step in 0..=4 {
        let t = step as f32 * 0.25;
        let mut pa = SkeletonPose::from_data(&rig.skeleton);
        rig.animations[0].apply(&rig.skeleton, &mut pa, None, ApplyParams { time: t, alpha: 1.0, blend: MixBlend::Replace, bone_mask: None });
        pa.update_world_transforms(&rig.skeleton);
        let mut pb = SkeletonPose::from_data(&rebuilt.skeleton);
        rebuilt.animations[0].apply(&rebuilt.skeleton, &mut pb, None, ApplyParams { time: t, alpha: 1.0, blend: MixBlend::Replace, bone_mask: None });
        pb.update_world_transforms(&rebuilt.skeleton);
        for (a, b) in pa.bones.iter().zip(pb.bones.iter()) {
            assert!(a.world.translation().distance(b.world.translation()) < 1e-3);
            assert!((a.rotation - b.rotation).abs() < 1e-3);
        }
    }

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn cli_additive_layer_and_fmt_check_write_idempotence_end_to_end() {
    use std::process::Command;
    use tendo::animation::{ApplyParams, MixBlend};
    use tendo::skeleton::SkeletonPose;

    let bin = env!("CARGO_BIN_EXE_tendo");
    let dir = std::env::temp_dir().join("tendo_e2e_v4530_additive_fmt");
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();

    let messy_dsl = r#"
        rig   trooper   size=256x256   fps=60
        bone   root   at   0,0   len=10
        bone   leg    parent=root   at 0,0   len=40
        bone   arm    parent=root   at 0,20  len=30
        anim   run   duration=1.0   loop=true
            key leg.rotate 0=25 0.5=-25 1=25
            key arm.rotate 0=10 0.5=-10 1=10
        anim   flinch   duration=1.0   loop=false
            key arm.rotate 0=0 0.5=24 1=0
    "#;
    let dsl_p = dir.join("trooper.tendo");
    fs::write(&dsl_p, messy_dsl).unwrap();

    // 1. `tendo fmt --check` fails on unformatted file, `-w` formats it, second `--check` succeeds!
    let c1 = Command::new(bin)
        .args(["fmt", dsl_p.to_str().unwrap(), "--check"])
        .output()
        .expect("run fmt --check 1");
    assert!(!c1.status.success(), "unformatted file must fail --check");

    let w1 = Command::new(bin)
        .args(["fmt", dsl_p.to_str().unwrap(), "-w"])
        .output()
        .expect("run fmt -w");
    assert!(w1.status.success(), "fmt -w failed: {}", String::from_utf8_lossy(&w1.stderr));

    let c2 = Command::new(bin)
        .args(["fmt", dsl_p.to_str().unwrap(), "--check"])
        .output()
        .expect("run fmt --check 2");
    assert!(c2.status.success(), "formatted file must pass --check");

    // 2. `tendo additive` at weight=0.5 & weight=1.0 -> verify exact 2:1 linearity & untouched leg!
    let out_half = dir.join("run_flinch_half.skel");
    let out_full = dir.join("run_flinch_full.skel");
    for (w, out_p) in [("0.5", &out_half), ("1.0", &out_full)] {
        let o = Command::new(bin)
            .args([
                "additive",
                dsl_p.to_str().unwrap(),
                "--base",
                "run",
                "--overlay",
                "flinch",
                "--weight",
                w,
                "--fps",
                "20",
                "--name",
                "run_flinch",
                "--out",
                out_p.to_str().unwrap(),
            ])
            .output()
            .expect("run tendo additive");
        assert!(o.status.success(), "additive w={w} failed: {}", String::from_utf8_lossy(&o.stderr));
    }

    let r_half = tendo::spine_skel::import_spine_skel(&fs::read(&out_half).unwrap(), "h").unwrap();
    let r_full = tendo::spine_skel::import_spine_skel(&fs::read(&out_full).unwrap(), "f").unwrap();
    let leg_i = r_full.skeleton.find_bone("leg").unwrap();
    let arm_i = r_full.skeleton.find_bone("arm").unwrap();
    let eval_at = |rig: &tendo::animation::RigAsset, clip: &str, t: f32| {
        let ci = rig.find_animation(clip).unwrap();
        let mut p = SkeletonPose::from_data(&rig.skeleton);
        rig.animations[ci].apply(&rig.skeleton, &mut p, None, ApplyParams { time: t, alpha: 1.0, blend: MixBlend::Replace, bone_mask: None });
        p
    };
    let pb = eval_at(&r_full, "run", 0.5);
    let ph = eval_at(&r_half, "run_flinch", 0.5);
    let pf = eval_at(&r_full, "run_flinch", 0.5);
    // Untouched leg remains -25° exactly!
    assert!((ph.bones[leg_i].rotation - pb.bones[leg_i].rotation).abs() < 1e-4);
    assert!((pf.bones[leg_i].rotation - pb.bones[leg_i].rotation).abs() < 1e-4);
    // Arm: base -10°, w=0.5 -> +2° (+12 delta), w=1.0 -> +14° (+24 delta)
    assert!((ph.bones[arm_i].rotation - 2.0).abs() < 1e-2);
    assert!((pf.bones[arm_i].rotation - 14.0).abs() < 1e-2);

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn cli_validate_catches_skinning_defects_and_fix_weights_heals_end_to_end() {
    use std::process::Command;
    use tendo::animation::RigAsset;
    use tendo::constraints::ConstraintRig;
    use tendo::json::parse_json;
    use tendo::math::{Color, Vec2};
    use tendo::skeleton::{Attachment, BoneData, BoneWeight, MeshAttachment, SkeletonData, SkinningMode, SlotData};
    use tendo::skinning::audit_skinning_qa;
    use tendo::spine_io::export_spine_json_value;

    let bin = env!("CARGO_BIN_EXE_tendo");
    let dir = std::env::temp_dir().join("tendo_e2e_v4531_fix_weights");
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();

    let mut s = SkeletonData::new("cloak_hero");
    for i in 0..6 {
        let p = if i == 0 { None } else { Some(i - 1) };
        s.add_bone(BoneData::new(format!("b{i}"), p).with_pos(10.0, 0.0).with_length(10.0));
    }
    s.add_slot(SlotData::new("cape", 1));
    s.compute_bind_poses();
    // Weighted mesh with 6-bone vertex, unnormalized weight, orphan vertex & degenerate triangle
    let bad_mesh = MeshAttachment {
        name: "cape".into(),
        region_name: "cape".into(),
        width: 40.0,
        height: 40.0,
        vertices: vec![Vec2::ZERO, Vec2::new(20.0, 0.0), Vec2::new(20.0, 20.0), Vec2::new(10.0, 0.0)],
        uvs: vec![Vec2::ZERO, Vec2::new(1.0, 0.0), Vec2::new(1.0, 1.0), Vec2::new(0.5, 0.0)],
        triangles: vec![[0, 1, 2], [0, 3, 2]],
        hull_len: 4,
        weights: vec![
            vec![
                BoneWeight { bone_index: 0, bind_local: Vec2::ZERO, weight: 0.3 },
                BoneWeight { bone_index: 1, bind_local: Vec2::ZERO, weight: 0.3 },
                BoneWeight { bone_index: 2, bind_local: Vec2::ZERO, weight: 0.2 },
                BoneWeight { bone_index: 3, bind_local: Vec2::ZERO, weight: 0.2 },
                BoneWeight { bone_index: 4, bind_local: Vec2::ZERO, weight: 0.1 },
                BoneWeight { bone_index: 5, bind_local: Vec2::ZERO, weight: 0.1 },
            ],
            vec![BoneWeight { bone_index: 1, bind_local: Vec2::new(20.0, 20.0), weight: 0.5 }],
            vec![],
            vec![BoneWeight { bone_index: 0, bind_local: Vec2::ZERO, weight: 1.0 }],
        ],
        skinning: SkinningMode::Dqs,
        blendshapes: Vec::new(),
        color: Color::WHITE,
    };
    s.default_skin.insert("cape", Attachment::Mesh(bad_mesh));
    let rig = RigAsset {
        skeleton: s,
        constraints: ConstraintRig::default(),
        physics_chains: Vec::new(),
        animations: Vec::new(),
    };
    let in_json = dir.join("bad_cape.json");
    let fixed_skel = dir.join("fixed_cape.skel");
    fs::write(&in_json, export_spine_json_value(&rig).to_json_string(true)).unwrap();

    // 1. `tendo validate` must FAIL and report skinning QA violation
    let v1 = Command::new(bin)
        .args(["validate", in_json.to_str().unwrap()])
        .output()
        .expect("run validate on bad mesh");
    assert!(!v1.status.success(), "validate must fail on defective skinning mesh");
    assert!(String::from_utf8_lossy(&v1.stdout).contains("skinning QA"));

    // 2. `tendo fix-weights` repairs and exports valid Spine 4.2 `.skel`
    let f1 = Command::new(bin)
        .args([
            "fix-weights",
            in_json.to_str().unwrap(),
            "--max-influences",
            "4",
            "--out",
            fixed_skel.to_str().unwrap(),
            "--json",
        ])
        .output()
        .expect("run fix-weights");
    assert!(f1.status.success(), "fix-weights failed: {}", String::from_utf8_lossy(&f1.stderr));
    let fj = parse_json(&String::from_utf8_lossy(&f1.stdout)).expect("parse fix-weights json");
    assert_eq!(fj.get("fixedMeshes").and_then(|v| v.as_i64()), Some(1));
    assert_eq!(fj.get("cappedOverInfluenceVertices").and_then(|v| v.as_i64()), Some(1));
    assert_eq!(fj.get("reboundOrphanVertices").and_then(|v| v.as_i64()), Some(1));
    assert_eq!(fj.get("removedDegenerateTriangles").and_then(|v| v.as_i64()), Some(1));

    // 3. Re-validate repaired `.skel`: strictly PASSES both CLI `validate` and `audit_skinning_qa`!
    let v2 = Command::new(bin)
        .args(["validate", fixed_skel.to_str().unwrap()])
        .output()
        .expect("run validate on fixed mesh");
    assert!(v2.status.success(), "validate must pass after fix-weights: {}", String::from_utf8_lossy(&v2.stdout));
    let rt = tendo::spine_skel::import_spine_skel(&fs::read(&fixed_skel).unwrap(), "rt").unwrap();
    assert!(audit_skinning_qa(&rt, 4).passed);

    let _ = fs::remove_dir_all(&dir);
}
