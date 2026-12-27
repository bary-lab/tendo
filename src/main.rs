//! `tendo` CLI — Pure-Rust AI-native headless 2D skeletal mesh deformation & animation engine.

use std::path::Path;
use std::process::ExitCode;

use tendo::animation::{AnimationState, TrackEntry};
use tendo::autorig::infer_auto_rig_from_path;
use tendo::dsl::{compile_dsl, load_layers_from_source, parse_dsl};
use tendo::eval::{evaluate_and_autofix, evaluate_rig};
#[cfg(feature = "apng")]
use tendo::export::export_apng_file;
#[cfg(feature = "gif")]
use tendo::export::export_gif_file;
#[cfg(feature = "mp4")]
use tendo::export::export_video_ffmpeg;
use tendo::export::{
    HtmlParamGrid2D, HtmlParamPanel, HtmlParamSlider1D, export_html_preview,
    export_html_preview_with_params, export_png_sequence, export_sprite_sheet,
};
use tendo::lipsync::{
    LipSyncConfig, generate_lipsync_clip, lipsync_to_json, lipsync_to_tendo_dsl,
};
#[cfg(feature = "mcp")]
use tendo::mcp::McpServer;
use tendo::renderer::{
    DebugOverlayConfig, RenderConfig, compose_contact_sheet, render_motion_blur_sequence_parallel,
    render_sequence_parallel,
};
use tendo::spine_io::export_spine_bundle;
use tendo::spine_skel::{export_spine_skel_bundle, import_spine_skel};

fn print_help() {
    println!(
        "tendo v{} — Pure-Rust AI-Native Headless 2D Skeletal Mesh & Animation Engine

USAGE:
  tendo build        <rig.tendo> --out <dir> [--source <layers_or_psd>] [--anim <name>]
                     [--fps 60] [--ssaa 2] [--motion-blur 1] [--formats spine,skel,sheet,html,apng,gif,mp4,contact,wireframe] [--autofix]
  tendo auto-rig     <layers_dir_or_psd> --out <rig.tendo> [--name <rig_name>] [--fps 60]
  tendo lipsync      <audio.wav> --out <lipsync.tendo|json> [--fps 60] [--slot mouth] [--jaw <bone>] [--anim lipsync]
  tendo render-spine <skel.json|skel.skel> --atlas <file.atlas> --out <dir> [--anim <name>] [--fps 60]
                     [--formats contact,wireframe,sheet,html,apng,gif,mp4] [--autofix]
  tendo eval         <rig.tendo> [--source <layers_or_psd>] [--autofix] [--json]
  tendo psd-unpack   <in.psd> --out <dir>
  tendo psd-pack     <png_dir> --out <out.psd>
  tendo showcase     <ronin|leviathan|lumina|all> --out <dir> [--fps 60] [--media]
  tendo bench        [--frames 120] [--size 512]
  tendo mcp          Start Slim 5-tool JSON-RPC 2.0 MCP Server over stdio
  tendo --version | --help",
        env!("CARGO_PKG_VERSION")
    );
}

fn flag_value<'a>(args: &'a [String], key: &str) -> Option<&'a str> {
    args.windows(2)
        .find(|w| w[0] == key)
        .map(|w| w[1].as_str())
}

fn has_flag(args: &[String], key: &str) -> bool {
    args.iter().any(|a| a == key)
}

fn run_build(args: &[String]) -> Result<(), String> {
    let dsl_path = args
        .first()
        .ok_or("usage: tendo build <rig.tendo> --out <dir>")?;
    let out_dir = flag_value(args, "--out").unwrap_or("./tendo_out");
    let fps: u16 = flag_value(args, "--fps")
        .and_then(|s| s.parse().ok())
        .unwrap_or(60);
    let ssaa: u32 = flag_value(args, "--ssaa")
        .and_then(|s| s.parse().ok())
        .unwrap_or(2);
    let motion_blur: usize = flag_value(args, "--motion-blur")
        .and_then(|s| s.parse().ok())
        .unwrap_or(1);
    let formats = flag_value(args, "--formats").unwrap_or("spine,sheet,contact,wireframe");
    let autofix = has_flag(args, "--autofix");

    let dsl_text = std::fs::read_to_string(dsl_path).map_err(|e| format!("read {dsl_path}: {e}"))?;
    let spec = parse_dsl(&dsl_text)?;
    let src_str = flag_value(args, "--source")
        .or(spec.source.as_deref())
        .ok_or("missing artwork source: set `source=...` in DSL or pass --source <dir|psd>")?;
    let layers = load_layers_from_source(Path::new(src_str))?;
    let (mut rig, atlas) = compile_dsl(&spec, &layers)?;

    if autofix {
        let rep = evaluate_and_autofix(&mut rig, &atlas, 16);
        println!(
            "[eval --autofix] score={}/100 passed={} fixes={}",
            rep.score,
            rep.passed,
            rep.fixes_applied.len()
        );
    }

    let out_p = Path::new(out_dir);
    std::fs::create_dir_all(out_p).map_err(|e| format!("mkdir {out_dir}: {e}"))?;

    let want = |k: &str| formats.split(',').any(|f| f.trim().eq_ignore_ascii_case(k));

    if want("spine") {
        export_spine_bundle(&rig, &atlas, out_p, &rig.skeleton.name)?;
        println!(
            "  exported Spine 4.2 bundle -> {}/{}.json + .atlas + .png",
            out_dir, rig.skeleton.name
        );
    }
    if want("skel") {
        let sz = export_spine_skel_bundle(&rig, &atlas, out_p, &rig.skeleton.name)?;
        println!(
            "  exported Spine 4.2 binary -> {}/{}.skel ({} KB)",
            out_dir,
            rig.skeleton.name,
            sz / 1024
        );
    }

    if !rig.animations.is_empty() {
        let anim_idx = flag_value(args, "--anim")
            .and_then(|n| rig.find_animation(n))
            .unwrap_or(0);
        let clip = &rig.animations[anim_idx];
        let cfg = RenderConfig {
            width: rig.skeleton.width as u32,
            height: rig.skeleton.height as u32,
            ssaa,
            ..Default::default()
        };

        if want("contact") || want("wireframe") {
            let mut st = AnimationState::default();
            st.set_track(TrackEntry::new(0, anim_idx));
            let (poses, trails) = rig.bake_sequence(&st, clip.duration, 8, 2, true);
            let title = format!("{} | {}", rig.skeleton.name, clip.name);
            if want("contact") {
                let frames = render_sequence_parallel(
                    &rig.skeleton,
                    &poses,
                    &atlas,
                    &cfg,
                    Some(&rig.constraints),
                    None,
                    None,
                );
                let sheet = compose_contact_sheet(&frames, 4, &title, 8.0 / clip.duration);
                let p = out_p.join(format!("{}_{}_contact.png", rig.skeleton.name, clip.name));
                sheet.save_png(&p)?;
                println!("  exported Contact Sheet -> {}", p.display());
            }
            if want("wireframe") {
                let ov = DebugOverlayConfig::all();
                let frames = render_sequence_parallel(
                    &rig.skeleton,
                    &poses,
                    &atlas,
                    &cfg,
                    Some(&rig.constraints),
                    Some(&trails),
                    Some(&ov),
                );
                let sheet = compose_contact_sheet(
                    &frames,
                    4,
                    &format!("{title} [CDT + BONES]"),
                    8.0 / clip.duration,
                );
                let p = out_p.join(format!("{}_{}_wireframe.png", rig.skeleton.name, clip.name));
                sheet.save_png(&p)?;
                println!("  exported Wireframe Sheet -> {}", p.display());
            }
        }

        if want("sheet") || want("html") || want("seq") || want("apng") || want("gif") || want("mp4") {
            let n_frames = ((clip.duration * fps as f32).round() as usize).clamp(4, 300);
            let mut st = AnimationState::default();
            st.set_track(TrackEntry::new(0, anim_idx));
            let frames = render_motion_blur_sequence_parallel(
                &rig,
                &st,
                &atlas,
                clip.duration,
                n_frames,
                motion_blur,
                &cfg,
            );
            if want("sheet") {
                let spng = out_p.join(format!("{}_{}_spritesheet.png", rig.skeleton.name, clip.name));
                let sjson = out_p.join(format!("{}_{}_spritesheet.json", rig.skeleton.name, clip.name));
                export_sprite_sheet(&frames, 8, fps as f32, &spng, &sjson)?;
                println!("  exported Sprite Sheet -> {}", spng.display());
            }
            if want("html") {
                let hpath = out_p.join(format!("{}_{}_preview.html", rig.skeleton.name, clip.name));
                let sz = if rig.skeleton.param_rig.is_empty() {
                    export_html_preview(
                        &frames,
                        8,
                        fps as f32,
                        &format!("{} | {}", rig.skeleton.name, clip.name),
                        &hpath,
                    )?
                } else {
                    let mut all_frames = frames.clone();
                    let mut panel = HtmlParamPanel {
                        anim_frame_count: frames.len(),
                        grid_2d: None,
                        sliders_1d: Vec::new(),
                    };
                    let mut sample_poses = Vec::new();
                    for grid in &rig.skeleton.param_rig.grids {
                        if let Some(py) = &grid.param_y
                            && panel.grid_2d.is_none()
                        {
                            let sx = 3usize;
                            let sy = 3usize;
                            let off = all_frames.len() + sample_poses.len();
                            for iy in 0..sy {
                                let vy = grid.param_y.as_ref().map_or(0.0, |p| {
                                    p.min + (p.max - p.min) * (iy as f32 / (sy - 1) as f32)
                                });
                                for ix in 0..sx {
                                    let vx = grid.param_x.min
                                        + (grid.param_x.max - grid.param_x.min)
                                            * (ix as f32 / (sx - 1) as f32);
                                    let mut p = tendo::skeleton::SkeletonPose::from_data(&rig.skeleton);
                                    let vals = std::collections::HashMap::from([
                                        (grid.param_x.name.clone(), vx),
                                        (py.name.clone(), vy),
                                    ]);
                                    rig.evaluate_params(&mut p, &vals);
                                    sample_poses.push(p);
                                }
                            }
                            panel.grid_2d = Some(HtmlParamGrid2D {
                                name_x: grid.param_x.name.clone(),
                                min_x: grid.param_x.min,
                                max_x: grid.param_x.max,
                                default_x: grid.param_x.default,
                                steps_x: sx,
                                name_y: py.name.clone(),
                                min_y: py.min,
                                max_y: py.max,
                                default_y: py.default,
                                steps_y: sy,
                                frame_offset: off,
                            });
                        } else if grid.param_y.is_none() {
                            let steps = 5usize;
                            let off = all_frames.len() + sample_poses.len();
                            for i in 0..steps {
                                let vx = grid.param_x.min
                                    + (grid.param_x.max - grid.param_x.min)
                                        * (i as f32 / (steps - 1) as f32);
                                let mut p = tendo::skeleton::SkeletonPose::from_data(&rig.skeleton);
                                let vals = std::collections::HashMap::from([(
                                    grid.param_x.name.clone(),
                                    vx,
                                )]);
                                rig.evaluate_params(&mut p, &vals);
                                sample_poses.push(p);
                            }
                            panel.sliders_1d.push(HtmlParamSlider1D {
                                name: grid.param_x.name.clone(),
                                min: grid.param_x.min,
                                max: grid.param_x.max,
                                default: grid.param_x.default,
                                frame_offset: off,
                                steps,
                            });
                        }
                    }
                    if !sample_poses.is_empty() {
                        let pframes = render_sequence_parallel(
                            &rig.skeleton,
                            &sample_poses,
                            &atlas,
                            &cfg,
                            Some(&rig.constraints),
                            None,
                            None,
                        );
                        all_frames.extend(pframes);
                    }
                    export_html_preview_with_params(
                        &all_frames,
                        8,
                        fps as f32,
                        &format!("{} | {}", rig.skeleton.name, clip.name),
                        Some(&panel),
                        &hpath,
                    )?
                };
                println!(
                    "  exported HTML5 Preview -> {} ({:.1} KB)",
                    hpath.display(),
                    sz as f64 / 1024.0
                );
            }
            if want("seq") {
                let dir = out_p.join(format!("{}_{}_frames", rig.skeleton.name, clip.name));
                export_png_sequence(&frames, &dir)?;
                println!("  exported PNG sequence ({n_frames}F) -> {}", dir.display());
            }
            #[cfg(feature = "apng")]
            if want("apng") {
                let p = out_p.join(format!("{}_{}.apng", rig.skeleton.name, clip.name));
                export_apng_file(&frames, fps, &p)?;
                println!("  exported APNG -> {}", p.display());
            }
            #[cfg(feature = "gif")]
            if want("gif") {
                let p = out_p.join(format!("{}_{}.gif", rig.skeleton.name, clip.name));
                export_gif_file(&frames, fps, &p)?;
                println!("  exported GIF -> {}", p.display());
            }
            #[cfg(feature = "mp4")]
            if want("mp4") {
                let p = out_p.join(format!("{}_{}.mp4", rig.skeleton.name, clip.name));
                export_video_ffmpeg(&frames, fps, &p)?;
                println!("  exported MP4 -> {}", p.display());
            }
        }
    }
    Ok(())
}

fn run_render_spine(args: &[String]) -> Result<(), String> {
    let json_path = args
        .first()
        .ok_or("usage: tendo render-spine <skel.json> --atlas <file.atlas> --out <dir>")?;
    let atlas_path = flag_value(args, "--atlas")
        .ok_or("missing --atlas <file.atlas> argument")?;
    let out_dir = flag_value(args, "--out").unwrap_or("./spine_render_out");
    let fps: u16 = flag_value(args, "--fps")
        .and_then(|s| s.parse().ok())
        .unwrap_or(60);
    let ssaa: u32 = flag_value(args, "--ssaa")
        .and_then(|s| s.parse().ok())
        .unwrap_or(2);
    let formats = flag_value(args, "--formats").unwrap_or("contact,wireframe");
    let autofix = has_flag(args, "--autofix");

    let stem = Path::new(json_path)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("spine_rig");
    let mut rig = if json_path.ends_with(".skel") {
        let bytes = std::fs::read(json_path).map_err(|e| format!("read {json_path}: {e}"))?;
        import_spine_skel(&bytes, stem)?
    } else {
        let json_text =
            std::fs::read_to_string(json_path).map_err(|e| format!("read {json_path}: {e}"))?;
        tendo::spine_io::import_spine_json(&json_text, stem)?
    };
    let atlas = tendo::atlas::TextureAtlas::load_spine_atlas(atlas_path)?;

    if autofix {
        let rep = evaluate_and_autofix(&mut rig, &atlas, 16);
        println!(
            "[render-spine eval --autofix] score={}/100 passed={} fixes={}",
            rep.score,
            rep.passed,
            rep.fixes_applied.len()
        );
    }

    let out_p = Path::new(out_dir);
    std::fs::create_dir_all(out_p).map_err(|e| format!("mkdir {out_dir}: {e}"))?;
    let want = |k: &str| formats.split(',').any(|f| f.trim().eq_ignore_ascii_case(k));

    let anim_idx = flag_value(args, "--anim")
        .and_then(|n| rig.find_animation(n))
        .unwrap_or(0);
    let clip = rig
        .animations
        .get(anim_idx)
        .ok_or("imported Spine JSON contains no animations")?;

    let side = rig.skeleton.width.max(rig.skeleton.height).clamp(256.0, 512.0) as u32;
    let cfg = RenderConfig {
        width: side,
        height: side,
        ssaa,
        ..Default::default()
    };

    if want("contact") || want("wireframe") {
        let mut st = AnimationState::default();
        st.set_track(TrackEntry::new(0, anim_idx));
        let (poses, trails) = rig.bake_sequence(&st, clip.duration, 8, 2, true);
        let title = format!("SPINE | {} :: {}", stem.to_uppercase(), clip.name.to_uppercase());
        if want("contact") {
            let frames = render_sequence_parallel(
                &rig.skeleton,
                &poses,
                &atlas,
                &cfg,
                Some(&rig.constraints),
                None,
                None,
            );
            let sheet = compose_contact_sheet(&frames, 4, &title, 8.0 / clip.duration);
            sheet.save_png(out_p.join(format!("{stem}_{}_contact.png", clip.name)))?;
        }
        if want("wireframe") {
            let ov = DebugOverlayConfig::all();
            let frames = render_sequence_parallel(
                &rig.skeleton,
                &poses,
                &atlas,
                &cfg,
                Some(&rig.constraints),
                Some(&trails),
                Some(&ov),
            );
            let sheet = compose_contact_sheet(&frames, 4, &format!("{title} [CDT+BONES]"), 8.0 / clip.duration);
            sheet.save_png(out_p.join(format!("{stem}_{}_wireframe.png", clip.name)))?;
        }
    }

    if want("sheet") || want("html") || want("apng") || want("gif") || want("mp4") {
        let n_frames = ((clip.duration * fps as f32).round() as usize).clamp(8, 240);
        let mut st = AnimationState::default();
        st.set_track(TrackEntry::new(0, anim_idx));
        let (poses, _) = rig.bake_sequence(&st, clip.duration, n_frames, 2, false);
        let frames = render_sequence_parallel(
            &rig.skeleton,
            &poses,
            &atlas,
            &cfg,
            Some(&rig.constraints),
            None,
            None,
        );
        if want("sheet") {
            export_sprite_sheet(
                &frames,
                8,
                fps as f32,
                out_p.join(format!("{stem}_{}_spritesheet.png", clip.name)),
                out_p.join(format!("{stem}_{}_spritesheet.json", clip.name)),
            )?;
        }
        if want("html") {
            let hpath = out_p.join(format!("{stem}_{}_preview.html", clip.name));
            export_html_preview(
                &frames,
                8,
                fps as f32,
                &format!("{stem} | {}", clip.name),
                &hpath,
            )?;
        }
        #[cfg(feature = "apng")]
        if want("apng") {
            export_apng_file(&frames, fps, out_p.join(format!("{stem}_{}.apng", clip.name)))?;
        }
        #[cfg(feature = "gif")]
        if want("gif") {
            export_gif_file(&frames, fps, out_p.join(format!("{stem}_{}.gif", clip.name)))?;
        }
        #[cfg(feature = "mp4")]
        if want("mp4") {
            export_video_ffmpeg(&frames, fps, out_p.join(format!("{stem}_{}.mp4", clip.name)))?;
        }
    }
    Ok(())
}

fn run_auto_rig(args: &[String]) -> Result<(), String> {
    let src_path = args
        .first()
        .ok_or("usage: tendo auto-rig <layers_dir_or_psd> --out <rig.tendo> [--name <rig_name>] [--fps 60]")?;
    let out_dsl = flag_value(args, "--out").unwrap_or("./auto_rig.tendo");
    let name_opt = flag_value(args, "--name");
    let fps: f32 = flag_value(args, "--fps")
        .and_then(|s| s.parse().ok())
        .unwrap_or(60.0);

    let report = infer_auto_rig_from_path(Path::new(src_path), Some(Path::new(out_dsl)), name_opt, fps)?;
    println!(
        "auto-rig -> {} ({}x{}, {} bones, {} slots, {} physics chains)",
        out_dsl, report.width, report.height, report.bone_count, report.slot_count, report.physics_chains
    );
    Ok(())
}

fn run_lipsync(args: &[String]) -> Result<(), String> {
    let wav_path = args
        .first()
        .ok_or("usage: tendo lipsync <audio.wav> --out <lipsync.tendo|json> [--fps 60] [--slot mouth] [--jaw <bone>] [--anim lipsync]")?;
    let out_path = flag_value(args, "--out").unwrap_or("./lipsync.tendo");
    let fps: f32 = flag_value(args, "--fps")
        .and_then(|s| s.parse().ok())
        .unwrap_or(60.0);
    let slot = flag_value(args, "--slot").unwrap_or("mouth");
    let jaw = flag_value(args, "--jaw");
    let anim = flag_value(args, "--anim").unwrap_or("lipsync");

    let wav_bytes = std::fs::read(wav_path).map_err(|e| format!("read {wav_path}: {e}"))?;
    let cfg = LipSyncConfig {
        clip_name: anim.into(),
        fps,
        slot_name: slot.into(),
        attachment_name: slot.into(),
        jaw_bone_index: jaw.map(|_| 0),
        ..Default::default()
    };
    let res = generate_lipsync_clip(&wav_bytes, &cfg)?;
    let out_p = Path::new(out_path);
    if let Some(parent) = out_p.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent).map_err(|e| format!("mkdir lipsync out: {e}"))?;
    }
    let payload = if out_path.ends_with(".json") {
        lipsync_to_json(&res).to_json_string(true)
    } else {
        lipsync_to_tendo_dsl(&res, anim, slot, jaw)
    };
    std::fs::write(out_p, payload).map_err(|e| format!("write {out_path}: {e}"))?;
    println!(
        "lipsync -> {} ({:.2}s, {} frames @ {:.0}fps, {} vowel tracks)",
        out_path,
        res.duration,
        res.frames.len(),
        res.fps,
        res.clip.blendshapes.len()
    );
    Ok(())
}

fn run_eval(args: &[String]) -> Result<(), String> {
    let dsl_path = args
        .first()
        .ok_or("usage: tendo eval <rig.tendo> [--source <dir|psd>] [--autofix] [--json]")?;
    let autofix = has_flag(args, "--autofix");
    let as_json = has_flag(args, "--json");

    let dsl_text = std::fs::read_to_string(dsl_path).map_err(|e| format!("read {dsl_path}: {e}"))?;
    let spec = parse_dsl(&dsl_text)?;
    let src_str = flag_value(args, "--source")
        .or(spec.source.as_deref())
        .ok_or("missing artwork source")?;
    let layers = load_layers_from_source(Path::new(src_str))?;
    let (mut rig, atlas) = compile_dsl(&spec, &layers)?;

    let report = if autofix {
        evaluate_and_autofix(&mut rig, &atlas, 16)
    } else {
        evaluate_rig(&rig, &atlas, 16)
    };

    if as_json {
        println!("{}", report.to_json().to_json_string(true));
    } else {
        println!(
            "tendo eval: score={}/100 passed={} issues={} fixes={}",
            report.score,
            report.passed,
            report.issues.len(),
            report.fixes_applied.len()
        );
        for iss in &report.issues {
            println!("  [{}] ({}) {}: {}", iss.severity.as_str(), iss.kind.as_str(), iss.target, iss.message);
        }
        for fx in &report.fixes_applied {
            println!("  [autofix] {fx}");
        }
    }
    if report.passed {
        Ok(())
    } else {
        Err("evaluation did not pass".into())
    }
}

#[cfg(feature = "vector-synth")]
fn export_one_showcase(
    asset: &tendo::showcase::ShowcaseAsset,
    out_dir: &Path,
    fps: u16,
    full_media: bool,
) -> Result<(), String> {
    let name = &asset.rig.skeleton.name;
    let char_dir = out_dir.join(name);
    std::fs::create_dir_all(&char_dir).map_err(|e| format!("mkdir {}: {e}", char_dir.display()))?;

    // 1. Run QA eval
    let report = evaluate_rig(&asset.rig, &asset.atlas, 16);
    println!(
        "[{name}] eval: score={}/100 passed={} issues={} atlas={}x{} fill={:.1}%",
        report.score,
        report.passed,
        report.issues.len(),
        asset.atlas.image.width,
        asset.atlas.image.height,
        asset.atlas.fill_ratio() * 100.0
    );

    // 2. Export Spine 4.2 runtime bundles (.json + .skel + .atlas + .png)
    let json_str = export_spine_bundle(&asset.rig, &asset.atlas, &char_dir, name)?;
    let skel_sz = export_spine_skel_bundle(&asset.rig, &asset.atlas, &char_dir, name)?;
    println!(
        "[{name}] spine4.2: json={:.1} KB vs binary .skel={:.1} KB ({:.1}x smaller)",
        json_str.len() as f64 / 1024.0,
        skel_sz as f64 / 1024.0,
        json_str.len() as f64 / skel_sz.max(1) as f64
    );

    // 3. Export source layered PSD (for verifying real PSD round-trip!)
    let psd_bytes = tendo::psd::encode_psd(
        asset.rig.skeleton.width as u32,
        asset.rig.skeleton.height as u32,
        &asset.layers,
    );
    std::fs::write(char_dir.join(format!("{name}_layers.psd")), psd_bytes)
        .map_err(|e| format!("write psd: {e}"))?;

    // 4. Render 8/12-frame Contact Sheet + CDT/Bone Wireframe Diagnostic Sheet for every animation clip
    let preview_cfg = RenderConfig {
        width: 384,
        height: 384,
        ssaa: 2,
        camera_center: asset.default_camera_center,
        zoom: asset.default_zoom * (384.0 / asset.rig.skeleton.width.max(1.0)),
        background: [0, 0, 0, 0],
        ground_shadow: asset.default_ground_shadow,
    };

    for (ai, clip) in asset.rig.animations.iter().enumerate() {
        let sheet_frames = if name == "aether_leviathan" || name == "lumina_portrait" {
            12
        } else {
            8
        };
        let mut st = AnimationState::default();
        st.set_track(TrackEntry::new(0, ai));
        let (poses, trails) = asset.rig.bake_sequence(&st, clip.duration, sheet_frames, 2, true);
        let frames = render_sequence_parallel(
            &asset.rig.skeleton,
            &poses,
            &asset.atlas,
            &preview_cfg,
            Some(&asset.rig.constraints),
            None,
            None,
        );
        let title = format!(
            "{} | {} ({}F SSAA2X)",
            name.to_uppercase(),
            clip.name.to_uppercase(),
            sheet_frames
        );
        let sheet = compose_contact_sheet(&frames, 4, &title, sheet_frames as f32 / clip.duration);
        sheet.save_png(char_dir.join(format!("{name}_{}_contact.png", clip.name)))?;

        let ov = DebugOverlayConfig::all();
        let wire_frames = render_sequence_parallel(
            &asset.rig.skeleton,
            &poses,
            &asset.atlas,
            &preview_cfg,
            Some(&asset.rig.constraints),
            Some(&trails),
            Some(&ov),
        );
        let wire_sheet = compose_contact_sheet(
            &wire_frames,
            4,
            &format!("{title} [CDT+BONES+IK+PHYS]"),
            sheet_frames as f32 / clip.duration,
        );
        wire_sheet.save_png(char_dir.join(format!("{name}_{}_wireframe.png", clip.name)))?;

        if full_media && ai == asset.rig.animations.len() - 1 {
            let n_frames = ((clip.duration * fps as f32).round() as usize).clamp(16, 90);
            let mut st_full = AnimationState::default();
            st_full.set_track(TrackEntry::new(0, ai));
            let (full_poses, _) = asset.rig.bake_sequence(&st_full, clip.duration, n_frames, 2, false);
            let full_cfg = RenderConfig {
                width: 384,
                height: 384,
                ssaa: 2,
                camera_center: asset.default_camera_center,
                zoom: asset.default_zoom * (384.0 / asset.rig.skeleton.width.max(1.0)),
                background: [0, 0, 0, 0],
                ground_shadow: asset.default_ground_shadow,
            };
            let full_frames = render_sequence_parallel(
                &asset.rig.skeleton,
                &full_poses,
                &asset.atlas,
                &full_cfg,
                Some(&asset.rig.constraints),
                None,
                None,
            );
            export_sprite_sheet(
                &full_frames,
                8,
                fps as f32,
                char_dir.join(format!("{name}_{}_spritesheet.png", clip.name)),
                char_dir.join(format!("{name}_{}_spritesheet.json", clip.name)),
            )?;
            export_apng_file(
                &full_frames,
                fps,
                char_dir.join(format!("{name}_{}.apng", clip.name)),
            )?;
            export_gif_file(
                &full_frames,
                fps,
                char_dir.join(format!("{name}_{}.gif", clip.name)),
            )?;
            let _ = export_video_ffmpeg(
                &full_frames,
                fps,
                char_dir.join(format!("{name}_{}.mp4", clip.name)),
            );
        }
    }
    Ok(())
}

#[cfg(feature = "vector-synth")]
fn run_showcase(args: &[String]) -> Result<(), String> {
    let target = args.first().map(String::as_str).unwrap_or("all");
    let out_dir = Path::new(flag_value(args, "--out").unwrap_or("./showcase_out"));
    let fps: u16 = flag_value(args, "--fps")
        .and_then(|s| s.parse().ok())
        .unwrap_or(60);
    let full_media = has_flag(args, "--media");

    if target == "ronin" || target == "all" {
        let asset = tendo::showcase::ronin::build_cyber_ronin();
        export_one_showcase(&asset, out_dir, fps, full_media)?;
        // Also export multi-track run+slash combo contact sheet!
        let st = tendo::showcase::ronin::ronin_multitrack_run_slash(&asset.rig);
        let (poses, _) = asset.rig.bake_sequence(&st, 0.9, 8, 2, false);
        let cfg = RenderConfig {
            width: 384,
            height: 384,
            ssaa: 2,
            camera_center: asset.default_camera_center,
            zoom: asset.default_zoom * (384.0 / asset.rig.skeleton.width.max(1.0)),
            background: [0, 0, 0, 0],
            ground_shadow: asset.default_ground_shadow,
        };
        let frames = render_sequence_parallel(
            &asset.rig.skeleton,
            &poses,
            &asset.atlas,
            &cfg,
            Some(&asset.rig.constraints),
            None,
            None,
        );
        let sheet = compose_contact_sheet(&frames, 4, "CYBER_RONIN | MULTITRACK RUN+SLASH", 8.0 / 0.9);
        sheet.save_png(out_dir.join("cyber_ronin/cyber_ronin_run_slash_contact.png"))?;

        // Also export cinematic 4-subframe temporal Motion-Blur Slash contact sheet!
        if let Some(slash_idx) = asset.rig.find_animation("slash") {
            let mut st_mb = AnimationState::default();
            st_mb.set_track(TrackEntry::new(0, slash_idx));
            let dur = asset.rig.animations[slash_idx].duration;
            let mb_frames = render_motion_blur_sequence_parallel(
                &asset.rig,
                &st_mb,
                &asset.atlas,
                dur,
                8,
                4,
                &cfg,
            );
            let mb_sheet = compose_contact_sheet(
                &mb_frames,
                4,
                "CYBER_RONIN | SLASH (4X SHUTTER MOTION BLUR)",
                8.0 / dur,
            );
            mb_sheet.save_png(out_dir.join("cyber_ronin/cyber_ronin_slash_motionblur_contact.png"))?;
        }
    }
    if target == "leviathan" || target == "all" {
        let asset = tendo::showcase::leviathan::build_aether_leviathan();
        export_one_showcase(&asset, out_dir, fps, full_media)?;
    }
    if target == "lumina" || target == "all" {
        let asset = tendo::showcase::lumina::build_lumina_portrait();
        export_one_showcase(&asset, out_dir, fps, full_media)?;
    }
    Ok(())
}

#[cfg(feature = "vector-synth")]
fn run_bench(args: &[String]) -> Result<(), String> {
    use std::time::Instant;
    let frames_n: usize = flag_value(args, "--frames")
        .and_then(|s| s.parse().ok())
        .unwrap_or(120);
    let size: u32 = flag_value(args, "--size")
        .and_then(|s| s.parse().ok())
        .unwrap_or(512);
    let threads = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(1);

    println!(
        "=== tendo v{} Benchmark ({} CPU cores, {}x{}, {} frames) ===",
        env!("CARGO_PKG_VERSION"),
        threads,
        size,
        size,
        frames_n
    );

    type BenchBuilder = (&'static str, fn() -> tendo::showcase::ShowcaseAsset);
    let builders: [BenchBuilder; 3] = [
        ("cyber_ronin", tendo::showcase::ronin::build_cyber_ronin),
        ("aether_leviathan", tendo::showcase::leviathan::build_aether_leviathan),
        ("lumina_portrait", tendo::showcase::lumina::build_lumina_portrait),
    ];

    for (label, build_fn) in builders {
        let t0 = Instant::now();
        let asset = build_fn();
        let build_ms = t0.elapsed().as_secs_f64() * 1000.0;

        let raw_layers_bytes: usize = asset.layers.iter().map(|l| l.image.data.len()).sum();
        let atlas_raw_bytes = asset.atlas.image.data.len();
        let atlas_png_bytes = asset.atlas.image.encode_png().len();
        let mut tris = 0usize;
        let mut verts = 0usize;
        for att in asset.rig.skeleton.default_skin.attachments.values() {
            if let tendo::skeleton::Attachment::Mesh(m) = att {
                tris += m.triangles.len();
                verts += m.vertices.len();
            }
        }

        // Pose + IK + Physics baking throughput
        let anim_idx = asset.rig.animations.len().saturating_sub(1);
        let dur = asset.rig.animations[anim_idx].duration;
        let mut st = AnimationState::default();
        st.set_track(TrackEntry::new(0, anim_idx));
        let t_pose = Instant::now();
        let (poses, _) = asset.rig.bake_sequence(&st, dur, frames_n, 2, false);
        let pose_ms = t_pose.elapsed().as_secs_f64() * 1000.0;
        let total_poses = frames_n * 3; // 2 warmup + 1 baked
        let poses_per_sec = total_poses as f64 / (pose_ms / 1000.0);

        // Multi-core SSAA=1x & SSAA=2x rendering throughput
        let cfg1 = RenderConfig {
            width: size,
            height: size,
            ssaa: 1,
            camera_center: asset.default_camera_center,
            zoom: asset.default_zoom * (size as f32 / asset.rig.skeleton.width.max(1.0)),
            background: [0, 0, 0, 0],
            ground_shadow: None,
        };
        let t_r1 = Instant::now();
        let _f1 = render_sequence_parallel(&asset.rig.skeleton, &poses, &asset.atlas, &cfg1, None, None, None);
        let r1_s = t_r1.elapsed().as_secs_f64();
        let fps_1x = frames_n as f64 / r1_s;

        let cfg2 = RenderConfig { ssaa: 2, ..cfg1 };
        let t_r2 = Instant::now();
        let _f2 = render_sequence_parallel(&asset.rig.skeleton, &poses, &asset.atlas, &cfg2, None, None, None);
        let r2_s = t_r2.elapsed().as_secs_f64();
        let fps_2x = frames_n as f64 / r2_s;

        // Spine 4.2 export + schema roundtrip validation
        let t_sp = Instant::now();
        let sp_json = tendo::spine_io::export_spine_json_value(&asset.rig).to_json_string(false);
        let _ = tendo::spine_io::validate_spine_json(&sp_json)?;
        let sp_ms = t_sp.elapsed().as_secs_f64() * 1000.0;

        println!(
            "[{label}] bones={} meshes={} verts={} tris={} | build={:.1}ms | atlas={}x{} fill={:.1}% raw={:.1}KB->png={:.1}KB ({:.1}x vs layers) | pose+IK+phys={:.0} poses/s | render_1x={:.1} fps ({:.1}x 60fps) | render_2x_SSAA={:.1} fps ({:.1}x 60fps) | spine4.2+validate={:.2}ms (json={:.1}KB)",
            asset.rig.skeleton.bones.len(),
            asset.rig.skeleton.slots.len(),
            verts,
            tris,
            build_ms,
            asset.atlas.image.width,
            asset.atlas.image.height,
            asset.atlas.fill_ratio() * 100.0,
            atlas_raw_bytes as f64 / 1024.0,
            atlas_png_bytes as f64 / 1024.0,
            raw_layers_bytes as f64 / atlas_png_bytes.max(1) as f64,
            poses_per_sec,
            fps_1x,
            fps_1x / 60.0,
            fps_2x,
            fps_2x / 60.0,
            sp_ms,
            sp_json.len() as f64 / 1024.0,
        );
    }
    Ok(())
}

#[cfg(feature = "psd")]
fn run_psd_unpack(args: &[String]) -> Result<(), String> {
    let psd_path = args
        .first()
        .ok_or("usage: tendo psd-unpack <in.psd> --out <dir>")?;
    let out_dir = Path::new(flag_value(args, "--out").unwrap_or("./psd_layers"));
    let doc = tendo::psd::load_psd(psd_path)?;
    std::fs::create_dir_all(out_dir).map_err(|e| format!("mkdir {}: {e}", out_dir.display()))?;
    for (i, layer) in doc.layers.iter().enumerate() {
        let safe: String = layer
            .name
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() || c == '_' || c == '-' { c } else { '_' })
            .collect();
        let fname = format!("{i:02}_{safe}.png");
        layer.image.save_png(out_dir.join(&fname))?;
    }
    println!(
        "unpacked {} layers ({}x{}) -> {}",
        doc.layers.len(),
        doc.width,
        doc.height,
        out_dir.display()
    );
    Ok(())
}

#[cfg(feature = "psd")]
fn run_psd_pack(args: &[String]) -> Result<(), String> {
    let png_dir = args
        .first()
        .ok_or("usage: tendo psd-pack <png_dir> --out <out.psd>")?;
    let out_psd = Path::new(flag_value(args, "--out").unwrap_or("./packed.psd"));
    let layers = tendo::image::load_png_folder(png_dir)?;
    if layers.is_empty() {
        return Err(format!("no PNG files found in '{png_dir}'"));
    }
    let w = layers.iter().map(|l| l.image.width).max().unwrap_or(64);
    let h = layers.iter().map(|l| l.image.height).max().unwrap_or(64);
    let bytes = tendo::psd::encode_psd(w, h, &layers);
    if let Some(parent) = out_psd.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent).map_err(|e| format!("mkdir psd out: {e}"))?;
    }
    std::fs::write(out_psd, bytes).map_err(|e| format!("write psd: {e}"))?;
    println!(
        "packed {} PNG layers ({w}x{h}) -> {}",
        layers.len(),
        out_psd.display()
    );
    Ok(())
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some(cmd) = args.first().map(String::as_str) else {
        print_help();
        return ExitCode::SUCCESS;
    };

    let res = match cmd {
        "--help" | "-h" | "help" => {
            print_help();
            Ok(())
        }
        "--version" | "-V" => {
            println!("tendo {}", env!("CARGO_PKG_VERSION"));
            Ok(())
        }
        "build" => run_build(&args[1..]),
        "auto-rig" => run_auto_rig(&args[1..]),
        "lipsync" => run_lipsync(&args[1..]),
        "render-spine" => run_render_spine(&args[1..]),
        "eval" => run_eval(&args[1..]),
        #[cfg(feature = "psd")]
        "psd-unpack" => run_psd_unpack(&args[1..]),
        #[cfg(feature = "psd")]
        "psd-pack" => run_psd_pack(&args[1..]),
        #[cfg(feature = "mcp")]
        "mcp" => McpServer::new().run_stdio(),
        #[cfg(feature = "vector-synth")]
        "showcase" => run_showcase(&args[1..]),
        #[cfg(feature = "vector-synth")]
        "bench" => run_bench(&args[1..]),
        other => Err(format!("unknown subcommand '{other}'. Run `tendo --help`.")),
    };

    match res {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}
