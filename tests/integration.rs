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
