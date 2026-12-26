//! `tendo` CLI — Pure-Rust AI-native headless 2D skeletal mesh deformation & animation engine.

use std::path::Path;
use std::process::ExitCode;

use tendo::animation::{AnimationState, TrackEntry};
use tendo::dsl::{compile_dsl, load_layers_from_source, parse_dsl};
use tendo::eval::{evaluate_and_autofix, evaluate_rig};
use tendo::export::{
    export_apng_file, export_gif_file, export_png_sequence, export_sprite_sheet,
    export_video_ffmpeg,
};
use tendo::mcp::McpServer;
use tendo::renderer::{
    DebugOverlayConfig, RenderConfig, compose_contact_sheet, render_sequence_parallel,
};
use tendo::spine_io::export_spine_bundle;

fn print_help() {
    println!(
        "tendo v{} — Pure-Rust AI-Native Headless 2D Skeletal Mesh & Animation Engine

USAGE:
  tendo build <rig.tendo> --out <dir> [--source <layers_or_psd>] [--anim <name>]
              [--fps 60] [--ssaa 2] [--formats spine,sheet,apng,gif,mp4,contact,wireframe] [--autofix]
  tendo eval  <rig.tendo> [--source <layers_or_psd>] [--autofix] [--json]
  tendo mcp   Start Slim 5-tool JSON-RPC 2.0 MCP Server over stdio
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

        if want("sheet") || want("seq") || want("apng") || want("gif") || want("mp4") {
            let n_frames = ((clip.duration * fps as f32).round() as usize).clamp(4, 300);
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
                let spng = out_p.join(format!("{}_{}_spritesheet.png", rig.skeleton.name, clip.name));
                let sjson = out_p.join(format!("{}_{}_spritesheet.json", rig.skeleton.name, clip.name));
                export_sprite_sheet(&frames, 8, fps as f32, &spng, &sjson)?;
                println!("  exported Sprite Sheet -> {}", spng.display());
            }
            if want("seq") {
                let dir = out_p.join(format!("{}_{}_frames", rig.skeleton.name, clip.name));
                export_png_sequence(&frames, &dir)?;
                println!("  exported PNG sequence ({n_frames}F) -> {}", dir.display());
            }
            if want("apng") {
                let p = out_p.join(format!("{}_{}.apng", rig.skeleton.name, clip.name));
                export_apng_file(&frames, fps, &p)?;
                println!("  exported APNG -> {}", p.display());
            }
            if want("gif") {
                let p = out_p.join(format!("{}_{}.gif", rig.skeleton.name, clip.name));
                export_gif_file(&frames, fps, &p)?;
                println!("  exported GIF -> {}", p.display());
            }
            if want("mp4") {
                let p = out_p.join(format!("{}_{}.mp4", rig.skeleton.name, clip.name));
                export_video_ffmpeg(&frames, fps, &p)?;
                println!("  exported MP4 -> {}", p.display());
            }
        }
    }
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
        "eval" => run_eval(&args[1..]),
        "mcp" => McpServer::new().run_stdio(),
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
