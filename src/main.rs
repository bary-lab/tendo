//! `tendo` CLI — Pure-Rust AI-native headless 2D skeletal mesh deformation & animation engine.

use std::path::Path;
use std::process::ExitCode;

use tendo::animation::{
    AnimationState, ApplyParams, MixBlend, ProceduralAnimConfig, ProceduralAnimKind, PruneOptions,
    RenameSpec, TrackEntry, add_procedural_clip, apply_additive_clip, bake_all_constraints,
    bake_ik_to_fk, bake_physics_to_keyframes, bake_transition_clip, compose_skins, concat_clips,
    count_clip_keyframes, event_cue_sheet_to_json, export_hitboxes_json, extract_additive_clip,
    extract_event_cue_sheet, extract_frame_hitboxes, extract_pose_clip, filter_clips,
    format_event_cue_sheet_csv, heal_loop_seam, merge_clips, mirror_rig_x, optimize_rig,
    prune_rig_assets, rename_rig_symbols, retarget_animation, retime_clip, scale_rig, slice_clip,
};
use tendo::atlas::{RepackAtlasConfig, repack_rig_atlas, scale_atlas, unpack_atlas_file};
use tendo::autorig::infer_auto_rig_from_path;
use tendo::dsl::{
    compile_dsl, export_tendo_dsl, format_tendo_dsl, load_layers_from_source, parse_dsl,
};
use tendo::eval::{
    audit_draw_calls, audit_motion_qa, diff_rigs, estimate_rig_budget, evaluate_and_autofix,
    evaluate_rig, inspect_rig_with_atlas,
};
#[cfg(feature = "apng")]
use tendo::export::export_apng_file;
#[cfg(feature = "gif")]
use tendo::export::export_gif_file;
#[cfg(feature = "mp4")]
use tendo::export::export_video_ffmpeg;
#[cfg(feature = "vector-synth")]
use tendo::export::export_sprite_sheet;
use tendo::export::{
    BindingLang, MasterSheetConfig, MasterSheetFormat, SheetAnimTag, build_html_inspector_bundle,
    export_css_sprite_animation, export_engine_sprite_sheets, export_godot_spriteframes_tres,
    export_html_preview_with_params, export_master_sprite_sheet, export_png_sequence,
    export_rig_svg, export_sprite_sheet_ex, export_unity_sprite_meta, generate_bindings,
};
use tendo::lipsync::{
    LipSyncConfig, generate_lipsync_clip, lipsync_to_json, lipsync_to_tendo_dsl,
};
#[cfg(feature = "mcp")]
use tendo::mcp::McpServer;
use tendo::renderer::{
    DebugOverlayConfig, RenderConfig, apply_onion_skin_sequence, compose_contact_sheet,
    export_contact_sheet_ex, render_frame, render_motion_blur_sequence_parallel,
    render_sequence_parallel,
};
use tendo::skinning::{
    CapsuleWeightConfig, TightMeshConfig, auto_weight_rig_slot, optimize_rig_tight_meshes,
    parse_subdivide_spec, trace_alpha_hull_mesh,
};
use tendo::spine_io::{
    export_spine_38_json, export_spine_bundle_versioned, export_spine_json_value,
};
use tendo::spine_skel::{export_spine_skel, export_spine_skel_bundle, import_spine_skel};
use tendo::svg_io::{SvgImportConfig, export_svg_layers_to_dir, import_svg_file};

#[inline(never)]
fn print_help() {
    println!(
        "tendo v{} — Pure-Rust AI-Native Headless 2D Skeletal Mesh & Animation Engine
(<in> accepts .tendo|.json|.skel; <out> accepts .json|.skel; most rig cmds support --spine-version 3.8|4.2 --json)

USAGE:
  tendo build        <in> --out <dir> [--source <dir|psd>] [--anim <n>] [--skin <A,B>] [--fps 60] [--ssaa 2] [--motion-blur 1] [--onion-skin 0..3] [--autocrop] [--sheet-format texturepacker|aseprite|all] [--formats spine,skel,sheet,godot,unity,css,html,apng,gif,mp4,contact,wireframe] [--autofix]
  tendo auto-rig     <dir|psd> --out <rig.tendo> [--name <n>] [--fps 60]
  tendo import-svg   <in.svg> --out <dir> [--size 512] [--auto-rig] [--rig-out <rig.tendo>] [--fps 60]
  tendo lipsync      <in.wav> --out <out.tendo|json> [--fps 60] [--slot mouth] [--jaw <bone>] [--anim lipsync]
  tendo render-spine <in.json|skel> --atlas <a.atlas> --out <dir> [--anim <n>] [--skin <A,B>] [--fps 60] [--onion-skin 0..3] [--autocrop] [--sheet-format ...] [--formats ...] [--autofix]
  tendo eval         <rig.tendo> [--source <dir|psd>] [--autofix] [--json]
  tendo inspect      <in> [--atlas <a.atlas>] [--source <dir|psd>] [--json]
  tendo validate     <file|dir> [--max-draw-calls <N>] [--strict] [--json]
  tendo diff         <old> <new> [--json]
  tendo mirror       <in> --out <out> [--source <dir|psd>]
  tendo blend        <in> --from <A> --to <B> [--duration 0.25] [--fps 30] [--mask-bone <b>] --out <out>
  tendo skin-bake    <in> --skins <A,B,...> [--name combined] [--prune] --out <out>
  tendo optimize     <in> --out <out> [--tolerance 0.001] [--json]
  tendo retime       <in> [--clip <n>] [--speed <f>|--duration <s>] [--reverse] [--heal-loop] --out <out>
  tendo retarget     <src> --onto <dst> [--clip <n>] [--map <a=b,...>] [--scale-translations] --out <out>
  tendo scale        <in> --factor <0.5> [--atlas <a.atlas>] --out <out>
  tendo bake-physics <in> [--clip <n>] [--fps 30] [--warmup 2] [--tolerance 0.05] [--strip-physics] --out <out>
  tendo bake-ik      <in> [--clip <n>] [--fps 30] [--tolerance 0.05] [--strip-ik] --out <out>
  tendo bake-all     <in> [--clip <n>] [--fps 30] [--warmup 2] [--tolerance 0.05] --out <out>
  tendo merge-clips  <base> --from <extra>... [--overwrite] [--keep <a,b>] [--drop <c>] --out <out>
  tendo auto-weight  <in> --slot <s> --bones <b1,b2,...> [--subdivide 4x8] [--falloff 2.5] [--max-influences 4] --out <out>
  tendo auto-anim    <in> --kind idle|walk|run|jump|attack|sway [--name <c>] [--duration 1.2] [--amplitude 1.0] [--chain <b>] --out <out>
  tendo prune        <in> [--keep-dead-bones] [--keep-empty-slots] [--keep-unused-events] --out <out>
  tendo slice        <in> --clip <n> --start <s> --end <s> --name <new> [--only] --out <out>
  tendo concat       <in> --clips <a,b,c> [--crossfade 0.0] --name <combo> [--only] --out <out>
  tendo additive     <in> --base <clip> --overlay <clip> [--weight 1.0] [--ref-time <s>] [--fps 30] --name <n> [--only] --out <out>
  tendo fmt          <file.tendo> [--check] [-w|--write]
  tendo pose         <in> --clip <n> --time <s> [--name <p>] [--out <out>] [--png <p.png> --autocrop]
  tendo sheet        <in> [--clips a,b] [--fps 24] [--size 256] [--autocrop] [--bleed <px>] [--premultiply] [--format all|aseprite|texturepacker|godot|unity] --out <dir>
  tendo rename       <in> [--bones a=b] [--slots a=b] [--clips a=b] [--skins a=b] --out <out>
  tendo batch        <in_dir> --out <out_dir> [--prune] [--optimize <tol>] [--scale <f>] [--format json|skel] [--json]
  tendo atlas-fix    <in.png> --out <out.png> [--bleed 2] [--premultiply]
  tendo atlas-repack <in> --atlas <in.atlas> --out <out.atlas> [--padding 2] [--bleed 0] [--premultiply] [--json]
  tendo trace-mesh   <in.png> [--threshold 10] [--padding 2] [--max-verts 10] [--out mesh.json] [--json]
  tendo tight-mesh   <in> --atlas <a.atlas> [--threshold 10] [--padding 2] [--max-verts 10] [--min-savings 10] --out <out>
  tendo budget       <file|dir> [--atlas <a.atlas>] [--max-vram-kb <N>] [--max-ram-kb <N>] [--json]
  tendo codegen      <in> --lang rust|ts|csharp|gdscript [--name <Prefix>] [--out <file>]
  tendo convert      <in> --out <out.json|skel|tendo> [--spine-version 3.8|4.2] [--optimize <tol>] [--json]
  tendo rig-svg      <in> [--clip <n>] [--time 0.0] --out <rig.svg>
  tendo events       <in> [--clip <n>] [--fps 60] [--format json|csv]
  tendo hitboxes     <in> [--clip <n>] [--fps 30] [--out hitboxes.json]
  tendo atlas-unpack <a.atlas> --out <dir> [--restore-offsets]
  tendo psd-unpack   <in.psd> --out <dir>
  tendo psd-pack     <png_dir> --out <out.psd>
  tendo showcase     <ronin|leviathan|lumina|all> --out <dir> [--fps 60] [--media]
  tendo bench        [--frames 120] [--size 512]
  tendo mcp          Start Slim 5-tool JSON-RPC 2.0 MCP Server over stdio
  tendo --version | --help",
        env!("CARGO_PKG_VERSION")
    );
}

#[inline(never)]
fn flag_value<'a>(args: &'a [String], key: &str) -> Option<&'a str> {
    args.iter()
        .zip(args.iter().skip(1))
        .find(|(k, _)| k.as_str() == key)
        .map(|(_, v)| v.as_str())
}

#[inline(never)]
fn req_input<'a>(args: &'a [String], cmd: &str) -> Result<&'a str, String> {
    args.first()
        .map(String::as_str)
        .ok_or_else(|| format!("missing input for `tendo {cmd}` (run `tendo --help`)"))
}

#[inline(never)]
fn flag_req<'a>(args: &'a [String], key: &str) -> Result<&'a str, String> {
    flag_value(args, key).ok_or_else(|| format!("missing {key}"))
}

#[inline(never)]
fn flag_f32_req(args: &[String], key: &str) -> Result<f32, String> {
    flag_req(args, key)?
        .parse()
        .map_err(|_| format!("invalid {key} value"))
}

#[inline(never)]
fn split_csv(raw: &str) -> Vec<&str> {
    raw.split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect()
}

#[inline(never)]
fn has_flag(args: &[String], key: &str) -> bool {
    args.iter().any(|a| a == key)
}

#[inline(never)]
fn flag_f32(args: &[String], key: &str, def: f32) -> f32 {
    flag_value(args, key).and_then(|s| s.parse().ok()).unwrap_or(def)
}

#[inline(never)]
fn flag_usize(args: &[String], key: &str, def: usize) -> usize {
    flag_value(args, key).and_then(|s| s.parse().ok()).unwrap_or(def)
}

#[inline(never)]
fn parse_spine_v38(args: &[String]) -> Result<bool, String> {
    match flag_value(args, "--spine-version") {
        None | Some("4.2") => Ok(false),
        Some("3.8") => Ok(true),
        Some(v) => Err(format!("unsupported --spine-version '{v}' (expected 3.8|4.2)")),
    }
}

#[inline(never)]
fn flag_opt_f32(args: &[String], key: &str) -> Option<f32> {
    flag_value(args, key).and_then(|s| s.parse().ok())
}

#[inline(never)]
fn parse_opt_kv(args: &[String], flag: &str) -> Result<Vec<(String, String)>, String> {
    match flag_value(args, flag) {
        Some(raw) => parse_kv_pairs(raw, flag),
        None => Ok(Vec::new()),
    }
}

#[inline(never)]
fn json_one_or_array(mut vals: Vec<tendo::json::JsonValue>) -> tendo::json::JsonValue {
    if vals.len() == 1 {
        vals.remove(0)
    } else {
        tendo::json::JsonValue::Array(vals)
    }
}

#[inline(never)]
fn write_text_file(path: &str, text: &str) -> Result<(), String> {
    std::fs::write(path, text).map_err(|e| format!("write {path}: {e}"))
}

#[inline(never)]
fn finish_rig_cmd(
    cmd: &str,
    rig: &tendo::animation::RigAsset,
    out_path: &str,
    v38: bool,
    as_json: bool,
    json: tendo::json::JsonValue,
    human: &str,
) -> Result<(), String> {
    let sz = write_rig_output_ver(rig, out_path, v38)?;
    if as_json {
        println!("{}", json.to_json_string(true));
    } else {
        println!("{cmd} -> {out_path} ({human}, {sz} B)");
    }
    Ok(())
}

#[inline(never)]
fn select_clip_names(
    rig: &tendo::animation::RigAsset,
    clip_filter: Option<&str>,
) -> Result<Vec<String>, String> {
    let names: Vec<String> = if let Some(cn) = clip_filter {
        vec![cn.to_string()]
    } else {
        rig.animations.iter().map(|a| a.name.clone()).collect()
    };
    if names.is_empty() {
        Err("rig contains no animations".into())
    } else {
        Ok(names)
    }
}

#[inline(never)]
fn upsert_clip(rig: &mut tendo::animation::RigAsset, clip: tendo::animation::AnimationClip, only: bool) {
    if only {
        rig.animations = vec![clip];
    } else if let Some(existing) = rig.animations.iter_mut().find(|a| a.name == clip.name) {
        *existing = clip;
    } else {
        rig.animations.push(clip);
    }
}

fn run_build(args: &[String]) -> Result<(), String> {
    let dsl_path = req_input(args, "build")?;
    let out_dir = flag_value(args, "--out").unwrap_or("./tendo_out");
    let fps = flag_usize(args, "--fps", 60) as u16;
    let ssaa = flag_usize(args, "--ssaa", 2) as u32;
    let motion_blur = flag_usize(args, "--motion-blur", 1);
    let onion_skin = flag_usize(args, "--onion-skin", 0).min(3);
    let formats = flag_value(args, "--formats").unwrap_or("spine,sheet,contact,wireframe");
    let sheet_fmt = flag_value(args, "--sheet-format");
    let autofix = has_flag(args, "--autofix");
    let autocrop = has_flag(args, "--autocrop");

    let (mut rig, atlas) = if dsl_path.ends_with(".json") || dsl_path.ends_with(".skel") {
        let (r, maybe_atlas) = load_rig_for_inspection(dsl_path, args)?;
        let a = if let Some(at) = maybe_atlas {
            at
        } else if let Some(src_str) = flag_value(args, "--source") {
            let layers = load_layers_from_source(Path::new(src_str))?;
            tendo::atlas::pack_atlas(format!("{}.png", r.skeleton.name), &layers, 2, true, false)?
        } else {
            tendo::atlas::TextureAtlas::empty(format!("{}.png", r.skeleton.name))
        };
        (r, a)
    } else {
        let dsl_text =
            std::fs::read_to_string(dsl_path).map_err(|e| format!("read {dsl_path}: {e}"))?;
        let spec = parse_dsl(&dsl_text)?;
        let src_str = flag_value(args, "--source")
            .or(spec.source.as_deref())
            .ok_or("missing artwork source: set `source=...` in DSL or pass --source <dir|psd>")?;
        let layers = load_layers_from_source(Path::new(src_str))?;
        compile_dsl(&spec, &layers)?
    };
    if let Some(skin_spec) = flag_value(args, "--skin") {
        apply_skin_flag(&mut rig, skin_spec)?;
    }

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
        let v38 = parse_spine_v38(args)?;
        export_spine_bundle_versioned(&rig, &atlas, out_p, &rig.skeleton.name, v38)?;
        println!(
            "  exported Spine {} bundle -> {}/{}.json + .atlas + .png",
            if v38 { "3.8" } else { "4.2" },
            out_dir,
            rig.skeleton.name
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

        export_clip_outputs(
            &rig,
            &atlas,
            anim_idx,
            &rig.skeleton.name,
            &format!("{} | {}", rig.skeleton.name, clip.name),
            &cfg,
            ClipExportOpts {
                out_p,
                formats,
                sheet_fmt,
                fps,
                motion_blur,
                onion_skin,
                autocrop,
                min_frames: 4,
                max_frames: 300,
                verbose: true,
            },
        )?;
    }
    Ok(())
}

struct ClipExportOpts<'a> {
    out_p: &'a Path,
    formats: &'a str,
    sheet_fmt: Option<&'a str>,
    fps: u16,
    motion_blur: usize,
    onion_skin: usize,
    autocrop: bool,
    min_frames: usize,
    max_frames: usize,
    verbose: bool,
}

fn export_clip_outputs(
    rig: &tendo::animation::RigAsset,
    atlas: &tendo::atlas::TextureAtlas,
    anim_idx: usize,
    stem: &str,
    title: &str,
    cfg: &RenderConfig,
    opts: ClipExportOpts<'_>,
) -> Result<(), String> {
    let clip = &rig.animations[anim_idx];
    let prefix = format!("{stem}_{}", clip.name);
    let want = |k: &str| opts.formats.split(',').any(|f| f.trim().eq_ignore_ascii_case(k));
    let out_p = opts.out_p;

    if want("contact") || want("wireframe") {
        let mut st = AnimationState::default();
        st.set_track(TrackEntry::new(0, anim_idx));
        let (poses, trails) = rig.bake_sequence(&st, clip.duration, 8, 2, true);
        if want("contact") {
            let frames = render_sequence_parallel(
                &rig.skeleton,
                &poses,
                atlas,
                cfg,
                Some(&rig.constraints),
                None,
                None,
            );
            let sheet = export_contact_sheet_ex(
                &frames,
                4,
                title,
                8.0 / clip.duration,
                opts.onion_skin,
                clip.looped,
            );
            let p = out_p.join(format!("{prefix}_contact.png"));
            sheet.save_png(&p)?;
            if opts.verbose {
                println!("  exported Contact Sheet -> {}", p.display());
            }
        }
        if want("wireframe") {
            let ov = DebugOverlayConfig::all();
            let frames = render_sequence_parallel(
                &rig.skeleton,
                &poses,
                atlas,
                cfg,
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
            let p = out_p.join(format!("{prefix}_wireframe.png"));
            sheet.save_png(&p)?;
            if opts.verbose {
                println!("  exported Wireframe Sheet -> {}", p.display());
            }
        }
    }

    let need_seq = want("sheet")
        || opts.sheet_fmt.is_some()
        || want("godot")
        || want("unity")
        || want("css")
        || want("html")
        || want("seq")
        || want("apng")
        || want("gif")
        || want("mp4");
    if !need_seq {
        return Ok(());
    }

    let n_frames = ((clip.duration * opts.fps as f32).round() as usize)
        .clamp(opts.min_frames, opts.max_frames);
    let mut st = AnimationState::default();
    st.set_track(TrackEntry::new(0, anim_idx));
    let frames = if opts.motion_blur > 1 {
        render_motion_blur_sequence_parallel(
            rig,
            &st,
            atlas,
            clip.duration,
            n_frames,
            opts.motion_blur,
            cfg,
        )
    } else {
        let (poses, _) = rig.bake_sequence(&st, clip.duration, n_frames, 2, false);
        render_sequence_parallel(
            &rig.skeleton,
            &poses,
            atlas,
            cfg,
            Some(&rig.constraints),
            None,
            None,
        )
    };

    if want("sheet") || opts.sheet_fmt.is_some() {
        export_cli_sheet_formats(
            &frames,
            opts.fps as f32,
            opts.autocrop,
            &clip.name,
            &prefix,
            out_p,
            opts.sheet_fmt,
            want("sheet"),
        )?;
    }
    if want("godot") {
        let gpng = out_p.join(format!("{prefix}_spritesheet.png"));
        let gtres = out_p.join(format!("{prefix}_spriteframes.tres"));
        let (sw, sh) = export_godot_spriteframes_tres(
            &frames,
            8,
            opts.fps as f32,
            clip.looped,
            &clip.name,
            opts.autocrop,
            &gpng,
            &gtres,
        )?;
        if opts.verbose {
            println!("  exported Godot 4 -> {} ({sw}x{sh})", gtres.display());
        }
    }
    if want("unity") {
        let upng = out_p.join(format!("{prefix}_spritesheet.png"));
        let umeta = out_p.join(format!("{prefix}_spritesheet.png.meta"));
        let (sw, sh) =
            export_unity_sprite_meta(&frames, 8, &prefix, opts.autocrop, &upng, &umeta)?;
        if opts.verbose {
            println!("  exported Unity 2D -> {} ({sw}x{sh})", umeta.display());
        }
    }
    if want("css") {
        let cpng = out_p.join(format!("{prefix}_strip.png"));
        let ccss = out_p.join(format!("{prefix}.css"));
        let chtm = out_p.join(format!("{prefix}_css.html"));
        let cls = format!("{stem}-{}", clip.name);
        let (sw, sh) = export_css_sprite_animation(
            &frames,
            frames.len(),
            opts.fps as f32,
            clip.looped,
            &cls,
            opts.autocrop,
            &cpng,
            &ccss,
            &chtm,
        )?;
        if opts.verbose {
            println!("  exported CSS -> {} ({sw}x{sh})", ccss.display());
        }
    }
    if want("html") {
        let hpath = out_p.join(format!("{prefix}_preview.html"));
        let (all_frames, panel) = build_html_inspector_bundle(
            rig,
            atlas,
            anim_idx,
            cfg,
            opts.fps as f32,
            opts.motion_blur,
        )?;
        let sz = export_html_preview_with_params(
            &all_frames,
            8,
            opts.fps as f32,
            &format!("{stem} | {}", clip.name),
            Some(&panel),
            &hpath,
        )?;
        if opts.verbose {
            println!("  exported HTML5 -> {} ({:.1} KB)", hpath.display(), sz as f64 / 1024.0);
        }
    }
    let onion_frames = if opts.onion_skin > 0 && (want("seq") || want("apng") || want("gif")) {
        Some(apply_onion_skin_sequence(&frames, opts.onion_skin, clip.looped))
    } else {
        None
    };
    let media_frames = onion_frames.as_deref().unwrap_or(&frames);
    if want("seq") {
        let dir = out_p.join(format!("{prefix}_frames"));
        export_png_sequence(media_frames, &dir)?;
    }
    #[cfg(feature = "apng")]
    if want("apng") {
        export_apng_file(media_frames, opts.fps, out_p.join(format!("{prefix}.apng")))?;
    }
    #[cfg(feature = "gif")]
    if want("gif") {
        export_gif_file(media_frames, opts.fps, out_p.join(format!("{prefix}.gif")))?;
    }
    #[cfg(feature = "mp4")]
    if want("mp4") {
        export_video_ffmpeg(&frames, opts.fps, out_p.join(format!("{prefix}.mp4")))?;
    }
    Ok(())
}

fn run_render_spine(args: &[String]) -> Result<(), String> {
    let json_path = req_input(args, "render-spine")?;
    let atlas_path = flag_req(args, "--atlas")?;
    let out_dir = flag_value(args, "--out").unwrap_or("./spine_render_out");
    let fps = flag_usize(args, "--fps", 60) as u16;
    let ssaa = flag_usize(args, "--ssaa", 2) as u32;
    let onion_skin = flag_usize(args, "--onion-skin", 0).min(3);
    let formats = flag_value(args, "--formats").unwrap_or("contact,wireframe");
    let sheet_fmt = flag_value(args, "--sheet-format");
    let autofix = has_flag(args, "--autofix");
    let autocrop = has_flag(args, "--autocrop");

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
    if let Some(skin_spec) = flag_value(args, "--skin") {
        apply_skin_flag(&mut rig, skin_spec)?;
    }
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
    let title = format!("SPINE | {} :: {}", stem.to_ascii_uppercase(), clip.name.to_ascii_uppercase());
    export_clip_outputs(
        &rig,
        &atlas,
        anim_idx,
        stem,
        &title,
        &cfg,
        ClipExportOpts {
            out_p,
            formats,
            sheet_fmt,
            fps,
            motion_blur: 1,
            onion_skin,
            autocrop,
            min_frames: 8,
            max_frames: 240,
            verbose: false,
        },
    )
}

fn run_auto_rig(args: &[String]) -> Result<(), String> {
    let src_path = req_input(args, "auto-rig")?;
    let out_dsl = flag_value(args, "--out").unwrap_or("./auto_rig.tendo");
    let name_opt = flag_value(args, "--name");
    let fps = flag_f32(args, "--fps", 60.0);

    let report = infer_auto_rig_from_path(Path::new(src_path), Some(Path::new(out_dsl)), name_opt, fps)?;
    println!(
        "auto-rig -> {} ({}x{}, {} bones, {} slots, {} physics chains)",
        out_dsl, report.width, report.height, report.bone_count, report.slot_count, report.physics_chains
    );
    Ok(())
}

fn run_import_svg(args: &[String]) -> Result<(), String> {
    let svg_path = req_input(args, "import-svg")?;
    let out_dir = flag_value(args, "--out").unwrap_or("./svg_layers");
    let size = flag_usize(args, "--size", 512) as u32;
    let do_auto_rig = has_flag(args, "--auto-rig");
    let fps = flag_f32(args, "--fps", 60.0);

    let cfg = SvgImportConfig {
        max_size: size,
        ..Default::default()
    };
    let doc = import_svg_file(svg_path, &cfg)?;
    let out_p = Path::new(out_dir);
    let written = export_svg_layers_to_dir(&doc, out_p)?;
    println!(
        "import-svg -> {} ({}x{}, {} PNG layers)",
        out_dir,
        doc.width,
        doc.height,
        written.len()
    );

    if do_auto_rig {
        let stem = Path::new(svg_path)
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("svg_rig");
        let default_rig = out_p.join(format!("{stem}.tendo"));
        let rig_out = flag_value(args, "--rig-out")
            .map(Path::new)
            .unwrap_or(default_rig.as_path());
        let name_opt = flag_value(args, "--name").or(Some(stem));
        let report = infer_auto_rig_from_path(out_p, Some(rig_out), name_opt, fps)?;
        println!(
            "  auto-rig -> {} ({} bones, {} slots, {} physics chains)",
            rig_out.display(),
            report.bone_count,
            report.slot_count,
            report.physics_chains
        );
    }
    Ok(())
}

fn run_lipsync(args: &[String]) -> Result<(), String> {
    let wav_path = req_input(args, "lipsync")?;
    let out_path = flag_value(args, "--out").unwrap_or("./lipsync.tendo");
    let fps = flag_f32(args, "--fps", 60.0);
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
    let dsl_path = req_input(args, "eval")?;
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

fn load_rig_for_inspection(
    input_path: &str,
    args: &[String],
) -> Result<(tendo::animation::RigAsset, Option<tendo::atlas::TextureAtlas>), String> {
    let p = Path::new(input_path);
    let stem = p.file_stem().and_then(|s| s.to_str()).unwrap_or("rig");
    let ext = p
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();

    match ext.as_str() {
        "skel" => {
            let bytes = std::fs::read(p).map_err(|e| format!("read {input_path}: {e}"))?;
            let rig = import_spine_skel(&bytes, stem)?;
            let atlas = resolve_inspect_atlas(args, p);
            Ok((rig, atlas))
        }
        "json" => {
            let text = std::fs::read_to_string(p).map_err(|e| format!("read {input_path}: {e}"))?;
            let rig = tendo::spine_io::import_spine_json(&text, stem)?;
            let atlas = resolve_inspect_atlas(args, p);
            Ok((rig, atlas))
        }
        _ => {
            let dsl_text =
                std::fs::read_to_string(p).map_err(|e| format!("read {input_path}: {e}"))?;
            let spec = parse_dsl(&dsl_text)?;
            let src_opt = flag_value(args, "--source").or(spec.source.as_deref());
            let (layers, has_layers) = if let Some(s) = src_opt
                && Path::new(s).exists()
            {
                (load_layers_from_source(Path::new(s))?, true)
            } else {
                (Vec::new(), false)
            };
            let (rig, atlas) = compile_dsl(&spec, &layers)?;
            Ok((rig, has_layers.then_some(atlas)))
        }
    }
}

fn run_inspect(args: &[String]) -> Result<(), String> {
    let input_path = req_input(args, "inspect")?;
    let as_json = has_flag(args, "--json");
    let (rig, atlas_opt) = load_rig_for_inspection(input_path, args)?;
    let info = inspect_rig_with_atlas(&rig, atlas_opt.as_ref());
    if as_json {
        println!("{}", info.to_json().to_json_string(true));
    } else {
        print!("{}", info.format_human());
    }
    Ok(())
}

fn run_diff(args: &[String]) -> Result<(), String> {
    let positional: Vec<&str> = args
        .iter()
        .filter(|a| !a.starts_with('-'))
        .map(String::as_str)
        .collect();
    if positional.len() < 2 {
        return Err("usage: tendo diff <old.tendo|json|skel> <new.tendo|json|skel> [--json]".into());
    }
    let as_json = has_flag(args, "--json");
    let (old_rig, _) = load_rig_for_inspection(positional[0], &[])?;
    let (new_rig, _) = load_rig_for_inspection(positional[1], &[])?;
    let d = diff_rigs(&old_rig, &new_rig);
    if as_json {
        println!("{}", d.to_json().to_json_string(true));
    } else {
        print!("{}", d.format_human());
    }
    Ok(())
}

fn write_rig_output(rig: &tendo::animation::RigAsset, out_path: &str) -> Result<usize, String> {
    write_rig_output_ver(rig, out_path, false)
}

fn write_rig_output_ver(
    rig: &tendo::animation::RigAsset,
    out_path: &str,
    v38: bool,
) -> Result<usize, String> {
    let out_p = Path::new(out_path);
    if let Some(parent) = out_p.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent).map_err(|e| format!("mkdir out: {e}"))?;
    }
    if out_path.ends_with(".skel") {
        if v38 {
            return Err("--spine-version 3.8 only supports JSON output (.json)".into());
        }
        let bytes = export_spine_skel(rig);
        std::fs::write(out_p, &bytes).map_err(|e| format!("write {out_path}: {e}"))?;
        Ok(bytes.len())
    } else if out_path.ends_with(".tendo") {
        let dsl = export_tendo_dsl(rig);
        std::fs::write(out_p, dsl.as_bytes()).map_err(|e| format!("write {out_path}: {e}"))?;
        Ok(dsl.len())
    } else {
        let json = if v38 {
            export_spine_38_json(rig)
        } else {
            export_spine_json_value(rig).to_json_string(true)
        };
        std::fs::write(out_p, json.as_bytes()).map_err(|e| format!("write {out_path}: {e}"))?;
        Ok(json.len())
    }
}

fn run_mirror(args: &[String]) -> Result<(), String> {
    let input_path = req_input(args, "mirror")?;
    let out_path = flag_req(args, "--out")?;
    let (rig, _) = load_rig_for_inspection(input_path, args)?;
    let mirrored = mirror_rig_x(&rig);
    let sz = write_rig_output(&mirrored, out_path)?;
    println!("mirror -> {out_path} ({sz} B)");
    Ok(())
}

fn run_blend(args: &[String]) -> Result<(), String> {
    let input_path = req_input(args, "blend")?;
    let from_anim = flag_req(args, "--from")?;
    let to_anim = flag_req(args, "--to")?;
    let out_path = flag_req(args, "--out")?;
    let duration = flag_f32(args, "--duration", 0.25);
    let fps = flag_f32(args, "--fps", 30.0);
    let mask_bone = flag_value(args, "--mask-bone");
    let default_name = format!("{from_anim}_to_{to_anim}");
    let out_name = flag_value(args, "--name").unwrap_or(&default_name);

    let (mut rig, _) = load_rig_for_inspection(input_path, args)?;
    let clip = bake_transition_clip(&rig, from_anim, to_anim, duration, fps, out_name, mask_bone)?;
    if let Some(existing) = rig.animations.iter_mut().find(|a| a.name == clip.name) {
        *existing = clip;
    } else {
        rig.animations.push(clip);
    }
    let sz = write_rig_output(&rig, out_path)?;
    println!("blend -> {out_path} ({out_name}, {sz} B)");
    Ok(())
}

fn apply_skin_flag(rig: &mut tendo::animation::RigAsset, skin_spec: &str) -> Result<(), String> {
    let mut names = split_csv(skin_spec);
    if names.is_empty() {
        return Ok(());
    }
    if !names.contains(&"default") {
        names.insert(0, "default");
    }
    *rig = compose_skins(rig, &names, "default", true)?;
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn export_cli_sheet_formats(
    frames: &[tendo::image::RgbaImage],
    fps: f32,
    autocrop: bool,
    anim_name: &str,
    prefix: &str,
    out_p: &Path,
    sheet_fmt: Option<&str>,
    want_default_sheet: bool,
) -> Result<(), String> {
    let spng = out_p.join(format!("{prefix}_spritesheet.png"));
    let sjson = out_p.join(format!("{prefix}_spritesheet.json"));
    let fmt = sheet_fmt.unwrap_or("");
    let want_tp = fmt.eq_ignore_ascii_case("texturepacker") || fmt.eq_ignore_ascii_case("all");
    let want_ase = fmt.eq_ignore_ascii_case("aseprite") || fmt.eq_ignore_ascii_case("all");
    if !fmt.is_empty() && !want_tp && !want_ase {
        return Err(format!("unknown --sheet-format '{fmt}' (expected texturepacker|aseprite|all)"));
    }
    if want_default_sheet && (fmt.is_empty() || fmt.eq_ignore_ascii_case("all")) {
        export_sprite_sheet_ex(frames, 8, fps, autocrop, &spng, &sjson)?;
    }
    if want_tp || want_ase {
        let tag = SheetAnimTag {
            name: anim_name.to_string(),
            from: 0,
            to: frames.len().saturating_sub(1),
            fps,
        };
        let tp_path = out_p.join(format!("{prefix}_texturepacker.json"));
        let as_path = out_p.join(format!("{prefix}_aseprite.json"));
        export_engine_sprite_sheets(
            frames,
            8,
            fps,
            autocrop,
            &[tag],
            &spng,
            want_tp.then_some(tp_path.as_path()),
            want_ase.then_some(as_path.as_path()),
        )?;
    }
    Ok(())
}

fn run_skin_bake(args: &[String]) -> Result<(), String> {
    let input_path = req_input(args, "skin-bake")?;
    let skins_str = flag_req(args, "--skins")?;
    let out_path = flag_req(args, "--out")?;
    let out_name = flag_value(args, "--name").unwrap_or("combined");
    let prune = has_flag(args, "--prune");
    let names = split_csv(skins_str);
    let (rig, _) = load_rig_for_inspection(input_path, args)?;
    let baked = compose_skins(&rig, &names, out_name, prune)?;
    let sz = write_rig_output(&baked, out_path)?;
    println!("skin-bake -> {out_path} ({out_name}, {sz} B)");
    Ok(())
}

fn run_optimize(args: &[String]) -> Result<(), String> {
    let input_path = req_input(args, "optimize")?;
    let out_path = flag_req(args, "--out")?;
    let tol = flag_f32(args, "--tolerance", 0.001);
    let as_json = has_flag(args, "--json");
    let v38 = parse_spine_v38(args)?;
    let (rig, _) = load_rig_for_inspection(input_path, args)?;
    let (opt, report) = optimize_rig(&rig, tol);
    finish_rig_cmd(
        "optimize",
        &opt,
        out_path,
        v38,
        as_json,
        report.to_json(),
        &report.format_human(),
    )
}

fn run_retime(args: &[String]) -> Result<(), String> {
    let input_path = req_input(args, "retime")?;
    let out_path = flag_req(args, "--out")?;
    let clip_filter = flag_value(args, "--clip");
    let speed = flag_opt_f32(args, "--speed");
    let target_dur = flag_opt_f32(args, "--duration");
    let reverse = has_flag(args, "--reverse");
    let heal_loop = has_flag(args, "--heal-loop");
    let tail = flag_f32(args, "--tail", 0.2);

    let (mut rig, _) = load_rig_for_inspection(input_path, args)?;
    let target_names = select_clip_names(&rig, clip_filter)?;
    for cn in &target_names {
        if rig.find_animation(cn).is_none() {
            return Err(format!("animation '{cn}' not found"));
        }
    }

    for cname in &target_names {
        if let Some(idx) = rig.find_animation(cname) {
            let clip = &mut rig.animations[idx];
            let scale = if let Some(d) = target_dur {
                if d <= 1e-4 {
                    return Err("--duration must be > 0".into());
                }
                d / clip.duration.max(1e-4)
            } else if let Some(sp) = speed {
                if sp <= 1e-4 {
                    return Err("--speed must be > 0".into());
                }
                1.0 / sp
            } else {
                1.0
            };
            if (scale - 1.0).abs() > 1e-6 || reverse {
                retime_clip(clip, scale, reverse);
            }
        }
        if heal_loop {
            rig = heal_loop_seam(&rig, cname, tail)?;
        }
    }

    let sz = write_rig_output(&rig, out_path)?;
    println!("retime -> {out_path} ({} clip(s), {sz} B)", target_names.len());
    Ok(())
}

fn run_events(args: &[String]) -> Result<(), String> {
    let input_path = req_input(args, "events")?;
    let clip_filter = flag_value(args, "--clip");
    let fps = flag_f32(args, "--fps", 60.0);
    let fmt = flag_value(args, "--format").unwrap_or("json");
    let (rig, _) = load_rig_for_inspection(input_path, args)?;
    let cues = extract_event_cue_sheet(&rig, fps, clip_filter);
    let text = if fmt.eq_ignore_ascii_case("csv") {
        format_event_cue_sheet_csv(&cues)
    } else if fmt.eq_ignore_ascii_case("json") {
        event_cue_sheet_to_json(&cues, fps).to_json_string(true)
    } else {
        return Err(format!("unknown --format '{fmt}' (expected json|csv)"));
    };
    if let Some(out_path) = flag_value(args, "--out") {
        write_text_file(out_path, &text)?;
    } else {
        print!("{text}");
        if !text.ends_with('\n') {
            println!();
        }
    }
    Ok(())
}

fn run_retarget(args: &[String]) -> Result<(), String> {
    let src_path = req_input(args, "retarget")?;
    let dst_path = flag_req(args, "--onto")?;
    let out_path = flag_req(args, "--out")?;
    let clip_filter = flag_value(args, "--clip");
    let scale_trans = has_flag(args, "--scale-translations");
    let as_json = has_flag(args, "--json");
    let bone_remap = parse_opt_kv(args, "--map")?;

    let (src_rig, _) = load_rig_for_inspection(src_path, args)?;
    let (mut dst_rig, _) = load_rig_for_inspection(dst_path, args)?;
    let clip_names = select_clip_names(&src_rig, clip_filter)?;
    let mut reports = Vec::with_capacity(clip_names.len());
    for cn in &clip_names {
        let (next, rep) = retarget_animation(&src_rig, &dst_rig, cn, &bone_remap, scale_trans)?;
        dst_rig = next;
        reports.push(rep);
    }
    let val = json_one_or_array(reports.iter().map(|r| r.to_json()).collect());
    let human = format!("{} clip(s), {}", reports.len(), reports[0].format_human());
    finish_rig_cmd("retarget", &dst_rig, out_path, false, as_json, val, &human)
}

fn run_hitboxes(args: &[String]) -> Result<(), String> {
    let input_path = req_input(args, "hitboxes")?;
    let clip_filter = flag_value(args, "--clip");
    let fps = flag_f32(args, "--fps", 30.0);
    let (rig, _) = load_rig_for_inspection(input_path, args)?;
    let names = select_clip_names(&rig, clip_filter).unwrap_or_default();
    let mut tables = Vec::with_capacity(names.len());
    for cn in &names {
        tables.push(extract_frame_hitboxes(&rig, cn, fps)?);
    }
    let text = export_hitboxes_json(&tables).to_json_string(true);
    if let Some(out_path) = flag_value(args, "--out") {
        write_text_file(out_path, &text)?;
        println!("hitboxes -> {out_path} ({} clip(s))", tables.len());
    } else {
        println!("{text}");
    }
    Ok(())
}

fn run_scale(args: &[String]) -> Result<(), String> {
    let input_path = req_input(args, "scale")?;
    let out_path = flag_req(args, "--out")?;
    let factor = flag_f32_req(args, "--factor")?;
    let (rig, maybe_atlas) = load_rig_for_inspection(input_path, args)?;
    let scaled = scale_rig(&rig, factor)?;
    let sz = write_rig_output(&scaled, out_path)?;
    if let Some(atlas) = maybe_atlas.filter(|a| !a.regions.is_empty()) {
        let mut s_atlas = scale_atlas(&atlas, factor)?;
        let op = Path::new(out_path);
        let dir = op.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or_else(|| Path::new("."));
        let stem = op.file_stem().and_then(|s| s.to_str()).unwrap_or("scaled");
        s_atlas.page_name = format!("{stem}.png");
        s_atlas.save(dir, &format!("{stem}.atlas"))?;
        println!(
            "scale -> {out_path} ({factor}x, {sz} B) + {stem}.atlas ({}x{})",
            s_atlas.image.width, s_atlas.image.height
        );
    } else {
        println!("scale -> {out_path} ({factor}x, {sz} B)");
    }
    Ok(())
}

#[derive(Copy, Clone)]
enum BakeCmdKind {
    Physics,
    Ik,
    All,
}

fn run_bake_cmd(args: &[String], cmd: &str, kind: BakeCmdKind) -> Result<(), String> {
    let input_path = req_input(args, cmd)?;
    let out_path = flag_req(args, "--out")?;
    let clip_filter = flag_value(args, "--clip");
    let fps = flag_f32(args, "--fps", 30.0);
    let warmup = flag_usize(args, "--warmup", 2);
    let tol = flag_f32(args, "--tolerance", 0.05);
    let strip = match kind {
        BakeCmdKind::Physics => has_flag(args, "--strip-physics"),
        BakeCmdKind::Ik => has_flag(args, "--strip-ik"),
        BakeCmdKind::All => !has_flag(args, "--keep-constraints"),
    };
    let as_json = has_flag(args, "--json");
    let v38 = parse_spine_v38(args)?;

    let (mut rig, _) = load_rig_for_inspection(input_path, args)?;
    let names = select_clip_names(&rig, clip_filter)?;
    let mut jsons = Vec::with_capacity(names.len());
    let mut first_human = String::new();
    for (i, cn) in names.iter().enumerate() {
        let do_strip = strip && i + 1 == names.len();
        let (next, j, h) = match kind {
            BakeCmdKind::Physics => {
                let (n, r) = bake_physics_to_keyframes(&rig, cn, fps, warmup, tol, do_strip)?;
                (n, r.to_json(), r.format_human())
            }
            BakeCmdKind::Ik => {
                let (n, r) = bake_ik_to_fk(&rig, cn, fps, tol, do_strip)?;
                (n, r.to_json(), r.format_human())
            }
            BakeCmdKind::All => {
                let (n, r) = bake_all_constraints(&rig, cn, fps, warmup, tol, do_strip)?;
                (n, r.to_json(), r.format_human())
            }
        };
        if i == 0 {
            first_human = h;
        }
        rig = next;
        jsons.push(j);
    }
    let val = json_one_or_array(jsons);
    finish_rig_cmd(cmd, &rig, out_path, v38, as_json, val, &first_human)
}

fn run_merge_clips(args: &[String]) -> Result<(), String> {
    let base_path = req_input(args, "merge-clips")?;
    let out_path = flag_req(args, "--out")?;
    let overwrite = has_flag(args, "--overwrite");
    let as_json = has_flag(args, "--json");
    let v38 = parse_spine_v38(args)?;

    let from_paths: Vec<&str> = args
        .iter()
        .zip(args.iter().skip(1))
        .filter(|(k, _)| k.as_str() == "--from")
        .map(|(_, v)| v.as_str())
        .collect();
    let keep = flag_value(args, "--keep").map(split_csv).unwrap_or_default();
    let drop = flag_value(args, "--drop").map(split_csv).unwrap_or_default();

    let (base_rig, _) = load_rig_for_inspection(base_path, args)?;
    let mut donor_rigs = Vec::with_capacity(from_paths.len());
    for fp in &from_paths {
        let (r, _) = load_rig_for_inspection(fp, args)?;
        donor_rigs.push(r);
    }
    let donor_refs: Vec<&tendo::animation::RigAsset> = donor_rigs.iter().collect();
    let (mut merged, mut report) = merge_clips(&base_rig, &donor_refs, overwrite)?;
    if !keep.is_empty() || !drop.is_empty() {
        merged = filter_clips(&merged, &keep, &drop)?;
        report.total_clips = merged.animations.len();
    }
    finish_rig_cmd(
        "merge-clips",
        &merged,
        out_path,
        v38,
        as_json,
        report.to_json(),
        &report.format_human(),
    )
}

fn run_auto_weight(args: &[String]) -> Result<(), String> {
    let input_path = req_input(args, "auto-weight")?;
    let slot_name = flag_req(args, "--slot")?;
    let bones_raw = flag_req(args, "--bones")?;
    let out_path = flag_req(args, "--out")?;
    let subdivide = flag_value(args, "--subdivide")
        .map(parse_subdivide_spec)
        .transpose()?;
    let falloff = flag_f32(args, "--falloff", 2.5);
    let max_influences = flag_usize(args, "--max-influences", 4);
    let as_json = has_flag(args, "--json");
    let v38 = parse_spine_v38(args)?;

    let bone_names = split_csv(bones_raw);
    let (mut rig, _) = load_rig_for_inspection(input_path, args)?;
    let report = auto_weight_rig_slot(
        &mut rig,
        slot_name,
        &bone_names,
        &CapsuleWeightConfig {
            falloff,
            epsilon: 1.0,
            max_influences,
            subdivide,
        },
    )?;
    finish_rig_cmd(
        "auto-weight",
        &rig,
        out_path,
        v38,
        as_json,
        report.to_json(),
        &report.format_human(),
    )
}

fn run_auto_anim(args: &[String]) -> Result<(), String> {
    let input_path = req_input(args, "auto-anim")?;
    let kind_str = flag_req(args, "--kind")?;
    let out_path = flag_req(args, "--out")?;
    let kind = ProceduralAnimKind::parse(kind_str)?;
    let default_dur = match kind {
        ProceduralAnimKind::Run => 0.7,
        ProceduralAnimKind::Attack => 0.8,
        ProceduralAnimKind::Jump => 0.9,
        _ => 1.2,
    };
    let duration = flag_f32(args, "--duration", default_dur);
    let amplitude = flag_f32(args, "--amplitude", 1.0);
    let clip_name = flag_value(args, "--name").unwrap_or(kind.as_str()).to_string();
    let chain_root = flag_value(args, "--chain").map(String::from);
    let as_json = has_flag(args, "--json");
    let v38 = parse_spine_v38(args)?;

    let (mut rig, _) = load_rig_for_inspection(input_path, args)?;
    let mut cfg = ProceduralAnimConfig::new(kind);
    cfg.clip_name = clip_name;
    cfg.duration = duration;
    cfg.amplitude = amplitude;
    cfg.chain_root = chain_root;
    let report = add_procedural_clip(&mut rig, &cfg)?;
    finish_rig_cmd(
        "auto-anim",
        &rig,
        out_path,
        v38,
        as_json,
        report.to_json(),
        &report.format_human(),
    )
}

fn run_prune(args: &[String]) -> Result<(), String> {
    let input_path = req_input(args, "prune")?;
    let out_path = flag_req(args, "--out")?;
    let opts = PruneOptions {
        prune_dead_bones: !has_flag(args, "--keep-dead-bones"),
        prune_empty_slots: !has_flag(args, "--keep-empty-slots"),
        prune_unused_events: !has_flag(args, "--keep-unused-events"),
    };
    let as_json = has_flag(args, "--json");
    let v38 = parse_spine_v38(args)?;

    let (rig, _) = load_rig_for_inspection(input_path, args)?;
    let (pruned, report) = prune_rig_assets(&rig, opts);
    finish_rig_cmd(
        "prune",
        &pruned,
        out_path,
        v38,
        as_json,
        report.to_json(),
        &report.format_human(),
    )
}

#[inline(never)]
fn finish_clip_cmd(
    cmd: &str,
    rig: &mut tendo::animation::RigAsset,
    clip: tendo::animation::AnimationClip,
    only: bool,
    out_path: &str,
    v38: bool,
) -> Result<(), String> {
    let name = clip.name.clone();
    let dur = clip.duration;
    upsert_clip(rig, clip, only);
    let sz = write_rig_output_ver(rig, out_path, v38)?;
    println!("{cmd} -> {out_path} ({name}, {dur:.3}s, {sz} B)");
    Ok(())
}

fn run_slice(args: &[String]) -> Result<(), String> {
    let input_path = req_input(args, "slice")?;
    let clip_name = flag_req(args, "--clip")?;
    let start_s = flag_f32_req(args, "--start")?;
    let end_s = flag_f32_req(args, "--end")?;
    let out_name = flag_req(args, "--name")?;
    let out_path = flag_req(args, "--out")?;
    let only = has_flag(args, "--only");
    let v38 = parse_spine_v38(args)?;

    let (mut rig, _) = load_rig_for_inspection(input_path, args)?;
    let sliced = slice_clip(&rig, clip_name, start_s, end_s, out_name)?;
    finish_clip_cmd("slice", &mut rig, sliced, only, out_path, v38)
}

fn run_concat(args: &[String]) -> Result<(), String> {
    let input_path = req_input(args, "concat")?;
    let clips_raw = flag_req(args, "--clips")?;
    let out_name = flag_value(args, "--name").unwrap_or("combo");
    let out_path = flag_req(args, "--out")?;
    let crossfade = flag_f32(args, "--crossfade", 0.0);
    let only = has_flag(args, "--only");
    let v38 = parse_spine_v38(args)?;

    let names = split_csv(clips_raw);
    let (mut rig, _) = load_rig_for_inspection(input_path, args)?;
    let combined = concat_clips(&rig, &names, crossfade, out_name)?;
    finish_clip_cmd("concat", &mut rig, combined, only, out_path, v38)
}

fn run_additive(args: &[String]) -> Result<(), String> {
    let input_path = req_input(args, "additive")?;
    let base_name = flag_req(args, "--base")?;
    let overlay_name = flag_req(args, "--overlay")?;
    let out_path = flag_req(args, "--out")?;
    let weight = flag_f32(args, "--weight", 1.0);
    let ref_time = flag_opt_f32(args, "--ref-time");
    let fps = flag_f32(args, "--fps", 30.0);
    let default_name = format!("{base_name}_plus_{overlay_name}");
    let out_name = flag_value(args, "--name").unwrap_or(&default_name);
    let only = has_flag(args, "--only");
    let v38 = parse_spine_v38(args)?;

    let (mut rig, _) = load_rig_for_inspection(input_path, args)?;
    let eff_overlay = if let Some(rt) = ref_time {
        let tmp_name = format!("__add_{overlay_name}");
        let extracted = extract_additive_clip(&rig, overlay_name, Some(rt), &tmp_name)?;
        upsert_clip(&mut rig, extracted, false);
        tmp_name
    } else {
        overlay_name.to_string()
    };
    let layered = apply_additive_clip(&rig, base_name, &eff_overlay, weight, fps, out_name)?;
    if ref_time.is_some() {
        rig.animations.retain(|a| a.name != eff_overlay);
    }
    finish_clip_cmd("additive", &mut rig, layered, only, out_path, v38)
}

fn run_fmt(args: &[String]) -> Result<(), String> {
    let path = req_input(args, "fmt")?;
    let check = has_flag(args, "--check");
    let write = has_flag(args, "-w") || has_flag(args, "--write");
    let orig = std::fs::read_to_string(path).map_err(|e| format!("read {path}: {e}"))?;
    let formatted = format_tendo_dsl(&orig)?;
    if check {
        if orig == formatted {
            println!("ok: {path}");
            Ok(())
        } else {
            Err(format!("needs formatting: {path}"))
        }
    } else if write {
        if orig != formatted {
            write_text_file(path, &formatted)?;
            println!("formatted: {path}");
        } else {
            println!("unchanged: {path}");
        }
        Ok(())
    } else {
        print!("{formatted}");
        Ok(())
    }
}

fn run_pose(args: &[String]) -> Result<(), String> {
    let input_path = req_input(args, "pose")?;
    let clip_name = flag_req(args, "--clip")?;
    let time_sec = flag_f32_req(args, "--time")?;
    let default_name = format!("{clip_name}_pose");
    let pose_name = flag_value(args, "--name").unwrap_or(&default_name);
    let out_rig = flag_value(args, "--out");
    let out_png = flag_value(args, "--png");
    if out_rig.is_none() && out_png.is_none() {
        return Err("tendo pose requires at least one of --out <rig> or --png <portrait.png>".into());
    }
    let autocrop = has_flag(args, "--autocrop");
    let size = flag_usize(args, "--size", 512) as u32;
    let ssaa = flag_usize(args, "--ssaa", 2) as u32;
    let v38 = parse_spine_v38(args)?;

    let (mut rig, maybe_atlas) = load_rig_for_inspection(input_path, args)?;
    let pose_clip = extract_pose_clip(&rig, clip_name, time_sec, pose_name)?;

    if let Some(png_path) = out_png {
        let atlas = maybe_atlas.ok_or(
            "tendo pose --png requires a sibling or --atlas <file.atlas> texture atlas",
        )?;
        let mut pose = tendo::skeleton::SkeletonPose::from_data(&rig.skeleton);
        pose_clip.apply(
            &rig.skeleton,
            &mut pose,
            None,
            ApplyParams {
                time: 0.0,
                alpha: 1.0,
                blend: MixBlend::Replace,
                bone_mask: None,
            },
        );
        pose.update_world_transforms(&rig.skeleton);
        let cfg = RenderConfig {
            width: size,
            height: size,
            ssaa: ssaa.clamp(1, 4),
            camera_center: tendo::math::Vec2::ZERO,
            zoom: size as f32 / rig.skeleton.width.max(rig.skeleton.height).max(64.0),
            background: [0, 0, 0, 0],
            ground_shadow: None,
        };
        let rendered = render_frame(&rig.skeleton, &pose, &atlas, &cfg, None, None, None);
        let final_img = if autocrop {
            rendered.trim_transparent(2).0
        } else {
            rendered
        };
        final_img.save_png(png_path)?;
        println!(
            "pose png -> {png_path} ({}x{}, autocrop={autocrop})",
            final_img.width, final_img.height
        );
    }

    if let Some(out_path) = out_rig {
        upsert_clip(&mut rig, pose_clip, has_flag(args, "--only"));
        let sz = write_rig_output_ver(&rig, out_path, v38)?;
        println!("pose -> {out_path} ({pose_name}, {sz} B)");
    }
    Ok(())
}

#[inline(never)]
fn parse_kv_pairs(raw: &str, flag: &str) -> Result<Vec<(String, String)>, String> {
    let mut out = Vec::new();
    for pair in split_csv(raw) {
        let (s, d) = pair
            .split_once('=')
            .ok_or_else(|| format!("invalid {flag} entry '{pair}' (expected old=new)"))?;
        out.push((s.trim().to_string(), d.trim().to_string()));
    }
    Ok(out)
}

#[inline(never)]
fn run_sheet(args: &[String]) -> Result<(), String> {
    let input_path = req_input(args, "sheet")?;
    let out_dir = flag_req(args, "--out")?;
    let clips = flag_value(args, "--clips")
        .map(|s| split_csv(s).into_iter().map(String::from).collect())
        .unwrap_or_default();
    let fps = flag_f32(args, "--fps", 24.0);
    let size = flag_usize(args, "--size", 256) as u32;
    let ssaa = flag_usize(args, "--ssaa", 1) as u32;
    let cols = flag_usize(args, "--cols", 0);
    let autocrop = has_flag(args, "--autocrop");
    let bleed = flag_usize(args, "--bleed", 0);
    let premultiply = has_flag(args, "--premultiply");
    let format = MasterSheetFormat::parse(flag_value(args, "--format").unwrap_or("all"))?;
    let as_json = has_flag(args, "--json");

    let (rig, maybe_atlas) = load_rig_for_inspection(input_path, args)?;
    let atlas = maybe_atlas.ok_or(
        "tendo sheet requires a sibling or --atlas <file.atlas> texture atlas",
    )?;
    let cfg = MasterSheetConfig {
        clips,
        fps,
        size,
        ssaa,
        cols,
        autocrop,
        bleed,
        premultiply,
        format,
    };
    let rep = export_master_sprite_sheet(&rig, &atlas, &cfg, out_dir)?;
    if as_json {
        println!("{}", rep.to_json().to_json_string(true));
    } else {
        println!("sheet -> {out_dir} ({})", rep.format_human());
    }
    Ok(())
}

#[inline(never)]
fn run_rename(args: &[String]) -> Result<(), String> {
    let input_path = req_input(args, "rename")?;
    let out_path = flag_req(args, "--out")?;
    let v38 = parse_spine_v38(args)?;
    let as_json = has_flag(args, "--json");

    let spec = RenameSpec {
        bones: parse_opt_kv(args, "--bones")?,
        slots: parse_opt_kv(args, "--slots")?,
        clips: parse_opt_kv(args, "--clips")?,
        skins: parse_opt_kv(args, "--skins")?,
    };
    let (rig, _) = load_rig_for_inspection(input_path, args)?;
    let (renamed, rep) = rename_rig_symbols(&rig, &spec)?;
    finish_rig_cmd(
        "rename",
        &renamed,
        out_path,
        v38,
        as_json,
        rep.to_json(),
        &rep.format_human(),
    )
}

#[inline(never)]
fn run_tight_mesh(args: &[String]) -> Result<(), String> {
    let input_path = req_input(args, "tight-mesh")?;
    let out_path = flag_req(args, "--out")?;
    let cfg = TightMeshConfig {
        alpha_threshold: flag_usize(args, "--threshold", 10).min(255) as u8,
        padding_px: flag_f32(args, "--padding", 2.0),
        max_verts: flag_usize(args, "--max-verts", 10),
        min_savings_pct: flag_f32(args, "--min-savings", 10.0),
    };
    let as_json = has_flag(args, "--json");
    let v38 = parse_spine_v38(args)?;

    let (rig, maybe_atlas) = load_rig_for_inspection(input_path, args)?;
    let atlas = maybe_atlas.ok_or(
        "tendo tight-mesh requires a sibling or --atlas <file.atlas> (or --source <dir|psd>)",
    )?;
    let (opt, report) = optimize_rig_tight_meshes(&rig, &atlas, &cfg);
    finish_rig_cmd(
        "tight-mesh",
        &opt,
        out_path,
        v38,
        as_json,
        report.to_json(),
        &report.format_human(),
    )
}

#[inline(never)]
fn run_atlas_repack(args: &[String]) -> Result<(), String> {
    let input_path = req_input(args, "atlas-repack")?;
    let out_atlas = flag_req(args, "--out")?;
    let cfg = RepackAtlasConfig {
        padding: flag_usize(args, "--padding", 2) as u32,
        bleed: flag_usize(args, "--bleed", 0),
        premultiply: has_flag(args, "--premultiply"),
        allow_rotate: !has_flag(args, "--no-rotate"),
    };
    let as_json = has_flag(args, "--json");

    let (rig, maybe_atlas) = load_rig_for_inspection(input_path, args)?;
    let atlas = maybe_atlas.ok_or(
        "tendo atlas-repack requires a sibling or --atlas <in.atlas> texture atlas",
    )?;
    let (mut repacked, report) = repack_rig_atlas(&rig, &atlas, &cfg)?;

    let out_p = Path::new(out_atlas);
    let out_dir = out_p
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let stem = out_p
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("repacked");
    let atlas_fname = out_p
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("repacked.atlas");
    repacked.page_name = format!("{stem}.png");
    repacked.save(out_dir, atlas_fname)?;

    if as_json {
        println!("{}", report.to_json().to_json_string(true));
    } else {
        println!("atlas-repack -> {out_atlas} ({})", report.format_human());
    }
    Ok(())
}

#[inline(never)]
fn run_atlas_fix(args: &[String]) -> Result<(), String> {
    let in_png = req_input(args, "atlas-fix")?;
    let out_png = flag_req(args, "--out")?;
    let premul = has_flag(args, "--premultiply");
    let bleed_opt = flag_value(args, "--bleed");
    let bleed: usize = match bleed_opt {
        Some(v) => v
            .parse()
            .map_err(|_| format!("invalid --bleed value '{v}'"))?,
        None => if premul { 0 } else { 2 },
    };

    let mut img = tendo::image::RgbaImage::load_png(in_png)?;
    if bleed > 0 {
        img.bleed_alpha_edges(bleed);
    }
    if premul {
        img.premultiply_alpha();
    }
    img.save_png(out_png)?;
    println!(
        "atlas-fix -> {out_png} ({}x{}, bleed={bleed}, premultiply={premul})",
        img.width, img.height
    );
    Ok(())
}

#[inline(never)]
fn run_trace_mesh(args: &[String]) -> Result<(), String> {
    let in_png = req_input(args, "trace-mesh")?;
    let threshold = flag_usize(args, "--threshold", 10).min(255) as u8;
    let padding = flag_f32(args, "--padding", 2.0);
    let max_verts = flag_usize(args, "--max-verts", 10);
    let as_json = has_flag(args, "--json");

    let img = tendo::image::RgbaImage::load_png(in_png)?;
    let traced = trace_alpha_hull_mesh(&img, threshold, padding, max_verts)?;
    let stem = Path::new(in_png)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("mesh");
    let json_text = traced.to_spine_json(stem).to_json_string(true);
    if let Some(out_path) = flag_value(args, "--out") {
        write_text_file(out_path, &json_text)?;
        if as_json {
            println!("{json_text}");
        } else {
            println!("trace-mesh -> {out_path} ({})", traced.format_human());
        }
    } else if as_json {
        println!("{json_text}");
    } else {
        println!("trace-mesh {in_png}: {}", traced.format_human());
    }
    Ok(())
}

#[inline(never)]
fn run_batch(args: &[String]) -> Result<(), String> {
    use std::time::Instant;
    use tendo::json::JsonValue;

    let in_dir = req_input(args, "batch")?;
    let out_dir = flag_req(args, "--out")?;
    let do_prune = has_flag(args, "--prune");
    let opt_tol = flag_opt_f32(args, "--optimize");
    let scale_f = flag_opt_f32(args, "--scale");
    let fmt = flag_value(args, "--format").unwrap_or("skel");
    if !fmt.eq_ignore_ascii_case("skel") && !fmt.eq_ignore_ascii_case("json") {
        return Err(format!("unsupported --format '{fmt}' (expected json|skel)"));
    }
    let v38 = parse_spine_v38(args)?;
    let as_json = has_flag(args, "--json");

    let mut files = Vec::new();
    collect_rig_files(Path::new(in_dir), &mut files)?;
    if files.is_empty() {
        return Err(format!("no .tendo/.json/.skel rig files found in '{in_dir}'"));
    }
    let out_p = Path::new(out_dir);
    std::fs::create_dir_all(out_p).map_err(|e| format!("mkdir {out_dir}: {e}"))?;

    let ext = if fmt.eq_ignore_ascii_case("json") { "json" } else { "skel" };
    let mut used_stems: Vec<(String, usize)> = Vec::new();
    let mut results = Vec::with_capacity(files.len());
    let mut ok_count = 0usize;
    let mut fail_count = 0usize;
    let t_total = Instant::now();

    for f in &files {
        let fstr = f.to_string_lossy().into_owned();
        let t0 = Instant::now();
        let base_stem = f
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("rig")
            .to_string();
        let stem = if let Some((_, c)) = used_stems.iter_mut().find(|(k, _)| k == &base_stem) {
            *c += 1;
            format!("{base_stem}_{}", *c)
        } else {
            used_stems.push((base_stem.clone(), 1));
            base_stem
        };
        let target_path = out_p.join(format!("{stem}.{ext}"));
        let target_str = target_path.to_string_lossy().into_owned();

        let step = (|| -> Result<JsonValue, String> {
            let (mut rig, atlas) = load_rig_for_inspection(&fstr, args)?;
            let keys_before: usize = rig.animations.iter().map(count_clip_keyframes).sum();
            let mut pruned_bones = 0usize;
            if do_prune {
                let (pruned, prep) = prune_rig_assets(&rig, PruneOptions::default());
                pruned_bones = prep.removed_bones.len();
                rig = pruned;
            }
            if let Some(sf) = scale_f {
                rig = scale_rig(&rig, sf)?;
            }
            if let Some(tol) = opt_tol {
                let (opt, _) = optimize_rig(&rig, tol);
                rig = opt;
            }
            let keys_after: usize = rig.animations.iter().map(count_clip_keyframes).sum();
            let out_bytes = write_rig_output_ver(&rig, &target_str, v38)?;
            let dc = audit_draw_calls(&rig);
            let qa = audit_motion_qa(&rig);
            let budget = estimate_rig_budget(&rig, atlas.as_ref());
            let elapsed_ms = t0.elapsed().as_secs_f32() * 1000.0;
            Ok(JsonValue::obj(vec![
                ("input", JsonValue::String(fstr.clone())),
                ("output", JsonValue::String(target_str.clone())),
                ("ok", JsonValue::Bool(true)),
                ("elapsedMs", JsonValue::num(elapsed_ms)),
                ("keysBefore", JsonValue::int(keys_before as i64)),
                ("keysAfter", JsonValue::int(keys_after as i64)),
                ("prunedBones", JsonValue::int(pruned_bones as i64)),
                ("outBytes", JsonValue::int(out_bytes as i64)),
                ("drawCalls", JsonValue::int(dc.estimated_draw_calls as i64)),
                ("ramBytes", JsonValue::int(budget.total_ram_bytes as i64)),
                ("vramRgba8Bytes", JsonValue::int(budget.vram_rgba8_bytes as i64)),
                ("qaIssues", JsonValue::int((qa.loop_seam_issues.len() + qa.angular_spikes.len()) as i64)),
            ]))
        })();

        match step {
            Ok(entry) => {
                ok_count += 1;
                if !as_json {
                    println!("[OK]   {fstr} -> {target_str}");
                }
                results.push(entry);
            }
            Err(err) => {
                fail_count += 1;
                let elapsed_ms = t0.elapsed().as_secs_f32() * 1000.0;
                if !as_json {
                    println!("[FAIL] {fstr} | {err}");
                }
                results.push(JsonValue::obj(vec![
                    ("input", JsonValue::String(fstr)),
                    ("ok", JsonValue::Bool(false)),
                    ("elapsedMs", JsonValue::num(elapsed_ms)),
                    ("error", JsonValue::String(err)),
                ]));
            }
        }
    }

    let summary = JsonValue::obj(vec![
        ("passed", JsonValue::Bool(fail_count == 0)),
        ("total", JsonValue::int(files.len() as i64)),
        ("succeeded", JsonValue::int(ok_count as i64)),
        ("failed", JsonValue::int(fail_count as i64)),
        ("elapsedMs", JsonValue::num(t_total.elapsed().as_secs_f32() * 1000.0)),
        ("results", JsonValue::Array(results)),
    ]);
    let report_json = summary.to_json_string(true);
    let report_path = out_p.join("batch_report.json");
    std::fs::write(&report_path, &report_json)
        .map_err(|e| format!("write {}: {e}", report_path.display()))?;
    if as_json {
        println!("{report_json}");
    } else {
        println!(
            "batch -> {out_dir} ({ok_count}/{} succeeded, report={})",
            files.len(),
            report_path.display()
        );
    }
    if fail_count > 0 {
        Err(format!("batch completed with {fail_count}/{} failure(s)", files.len()))
    } else {
        Ok(())
    }
}

fn run_budget(args: &[String]) -> Result<(), String> {
    use tendo::json::JsonValue;
    let target = req_input(args, "budget")?;
    let max_vram_kb = flag_opt_f32(args, "--max-vram-kb");
    let max_ram_kb = flag_opt_f32(args, "--max-ram-kb");
    let as_json = has_flag(args, "--json");

    let mut files = Vec::new();
    collect_rig_files(Path::new(target), &mut files)?;
    if files.is_empty() {
        return Err(format!("no .tendo/.json/.skel rig files found in '{target}'"));
    }

    let mut failed = 0usize;
    let mut results = Vec::with_capacity(files.len());
    for f in &files {
        let fstr = f.to_string_lossy().into_owned();
        let (rig, atlas) = load_rig_for_inspection(&fstr, args)?;
        let budget = estimate_rig_budget(&rig, atlas.as_ref());
        let mut violations = Vec::new();
        if let Some(lim) = max_vram_kb
            && (budget.vram_rgba8_bytes as f32 / 1024.0) > lim
        {
            violations.push(format!(
                "RGBA8 VRAM {:.1} KB exceeds --max-vram-kb {lim:.1} KB",
                budget.vram_rgba8_bytes as f32 / 1024.0
            ));
        }
        if let Some(lim) = max_ram_kb
            && (budget.total_ram_bytes as f32 / 1024.0) > lim
        {
            violations.push(format!(
                "RAM {:.1} KB exceeds --max-ram-kb {lim:.1} KB",
                budget.total_ram_bytes as f32 / 1024.0
            ));
        }
        let ok = violations.is_empty();
        if !ok {
            failed += 1;
        }
        if !as_json {
            let tag = if ok { "PASS" } else { "FAIL" };
            println!("[{tag}] {fstr} | {}", budget.format_human());
            for v in &violations {
                println!("       - {v}");
            }
        }
        results.push(JsonValue::obj(vec![
            ("file", JsonValue::String(fstr)),
            ("passed", JsonValue::Bool(ok)),
            ("budget", budget.to_json()),
            (
                "violations",
                JsonValue::Array(violations.into_iter().map(JsonValue::String).collect()),
            ),
        ]));
    }
    if as_json {
        let out = JsonValue::obj(vec![
            ("passed", JsonValue::Bool(failed == 0)),
            ("checked", JsonValue::int(files.len() as i64)),
            ("failed", JsonValue::int(failed as i64)),
            ("results", JsonValue::Array(results)),
        ]);
        println!("{}", out.to_json_string(true));
    }
    if failed > 0 {
        Err(format!("budget gate failed: {failed}/{} rig(s) over budget", files.len()))
    } else {
        Ok(())
    }
}

fn run_codegen(args: &[String]) -> Result<(), String> {
    let input_path = req_input(args, "codegen")?;
    let lang = BindingLang::parse(flag_req(args, "--lang")?)?;
    let prefix = flag_value(args, "--name");
    let (rig, _) = load_rig_for_inspection(input_path, args)?;
    let code = generate_bindings(&rig, lang, prefix);
    if let Some(out_path) = flag_value(args, "--out") {
        write_text_file(out_path, &code)?;
        println!("codegen -> {out_path} ({} B)", code.len());
    } else {
        print!("{code}");
    }
    Ok(())
}

fn detect_input_format(path: &str) -> &'static str {
    let p = Path::new(path);
    match p.extension().and_then(|e| e.to_str()) {
        Some(e) if e.eq_ignore_ascii_case("tendo") => "tendo-dsl",
        Some(e) if e.eq_ignore_ascii_case("skel") => "spine-skel",
        Some(e) if e.eq_ignore_ascii_case("json") => {
            if std::fs::read_to_string(p)
                .map(|s| s.contains("\"armature\""))
                .unwrap_or(false)
            {
                "dragonbones-5.5"
            } else {
                "spine-json"
            }
        }
        _ => "unknown",
    }
}

fn run_convert(args: &[String]) -> Result<(), String> {
    use tendo::json::JsonValue;
    let input_path = req_input(args, "convert")?;
    let out_path = flag_req(args, "--out")?;
    let v38 = parse_spine_v38(args)?;
    let opt_tol = flag_opt_f32(args, "--optimize");
    let as_json = has_flag(args, "--json");

    let in_fmt = detect_input_format(input_path);
    let in_bytes = std::fs::metadata(input_path).map(|m| m.len() as usize).unwrap_or(0);
    let (mut rig, _) = load_rig_for_inspection(input_path, args)?;
    let keys_before: usize = rig.animations.iter().map(count_clip_keyframes).sum();
    if let Some(tol) = opt_tol {
        let (opt, _) = optimize_rig(&rig, tol);
        rig = opt;
    }
    let keys_after: usize = rig.animations.iter().map(count_clip_keyframes).sum();
    let out_bytes = write_rig_output_ver(&rig, out_path, v38)?;
    let out_fmt = if Path::new(out_path)
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("skel"))
    {
        "spine-4.2-skel"
    } else if Path::new(out_path)
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("tendo"))
    {
        "tendo-dsl"
    } else if v38 {
        "spine-3.8-json"
    } else {
        "spine-4.2-json"
    };
    let ratio = if in_bytes > 0 {
        out_bytes as f32 / in_bytes as f32
    } else {
        1.0
    };

    if as_json {
        let jv = JsonValue::obj(vec![
            ("inputFormat", JsonValue::String(in_fmt.into())),
            ("outputFormat", JsonValue::String(out_fmt.into())),
            ("inputBytes", JsonValue::int(in_bytes as i64)),
            ("outputBytes", JsonValue::int(out_bytes as i64)),
            ("sizeRatio", JsonValue::num(ratio)),
            ("keyframesBefore", JsonValue::int(keys_before as i64)),
            ("keyframesAfter", JsonValue::int(keys_after as i64)),
        ]);
        println!("{}", jv.to_json_string(true));
    } else {
        println!(
            "convert {in_fmt} ({in_bytes} B) -> {out_fmt} ({out_bytes} B, {:.1}% of input, keys {keys_before}->{keys_after})",
            ratio * 100.0
        );
    }
    Ok(())
}

fn run_rig_svg(args: &[String]) -> Result<(), String> {
    let input_path = req_input(args, "rig-svg")?;
    let out_path = flag_value(args, "--out").unwrap_or("./rig.svg");
    let clip = flag_value(args, "--clip");
    let time = flag_f32(args, "--time", 0.0);
    let (rig, _) = load_rig_for_inspection(input_path, args)?;
    let sz = export_rig_svg(&rig, clip, time, out_path)?;
    println!("rig-svg -> {out_path} ({sz} B)");
    Ok(())
}

fn collect_rig_files(p: &Path, out: &mut Vec<std::path::PathBuf>) -> Result<(), String> {
    if p.is_file() {
        out.push(p.to_path_buf());
        return Ok(());
    }
    if !p.is_dir() {
        return Err(format!("path '{}' does not exist", p.display()));
    }
    let mut entries: Vec<std::path::PathBuf> = std::fs::read_dir(p)
        .map_err(|e| format!("read_dir {}: {e}", p.display()))?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .collect();
    tendo::math::compact_sort(&mut entries);
    for entry in entries {
        if entry.is_dir() {
            collect_rig_files(&entry, out)?;
        } else if let Some(ext) = entry.extension().and_then(|s| s.to_str()) {
            if ext.eq_ignore_ascii_case("tendo") || ext.eq_ignore_ascii_case("skel") {
                out.push(entry);
            } else if ext.eq_ignore_ascii_case("json")
                && let Ok(txt) = std::fs::read_to_string(&entry)
                && (txt.contains("\"skeleton\"") || txt.contains("\"armature\""))
            {
                out.push(entry);
            }
        }
    }
    Ok(())
}

fn run_validate(args: &[String]) -> Result<(), String> {
    use tendo::json::JsonValue;
    let target = req_input(args, "validate")?;
    let max_dc: Option<usize> = flag_value(args, "--max-draw-calls").and_then(|s| s.parse().ok());
    let strict = has_flag(args, "--strict");
    let as_json = has_flag(args, "--json");

    let mut files = Vec::new();
    collect_rig_files(Path::new(target), &mut files)?;
    if files.is_empty() {
        return Err(format!("no .tendo/.json/.skel rig files found in '{target}'"));
    }

    let mut failed = 0usize;
    let mut results_json = Vec::with_capacity(files.len());
    for f in &files {
        let fstr = f.to_string_lossy().into_owned();
        let mut violations: Vec<String> = Vec::new();
        let mut draw_calls = 0usize;
        match load_rig_for_inspection(&fstr, args) {
            Err(e) => violations.push(format!("load error: {e}")),
            Ok((rig, atlas)) => {
                let info = inspect_rig_with_atlas(&rig, atlas.as_ref());
                draw_calls = info.draw_calls.estimated_draw_calls;
                if info.bone_count == 0 {
                    violations.push("skeleton has 0 bones".into());
                }
                if let Some(lim) = max_dc
                    && draw_calls > lim
                {
                    violations.push(format!(
                        "draw calls {draw_calls} exceed --max-draw-calls {lim} (breaks: [{}])",
                        info.draw_calls.break_slots.join(", ")
                    ));
                }
                if info.motion_qa.loop_pop {
                    violations.push(format!(
                        "loop seam pop detected ({} issue(s))",
                        info.motion_qa.loop_seam_issues.len()
                    ));
                }
                if !info.motion_qa.angular_spikes.is_empty() {
                    violations.push(format!(
                        "angular velocity / IK flip spikes ({})",
                        info.motion_qa.angular_spikes.len()
                    ));
                }
                if strict && !info.motion_qa.dead_bones.is_empty() {
                    violations.push(format!(
                        "strict: dead bones [{}]",
                        info.motion_qa.dead_bones.join(", ")
                    ));
                }
                if strict && !info.motion_qa.empty_slots.is_empty() {
                    violations.push(format!(
                        "strict: empty slots [{}]",
                        info.motion_qa.empty_slots.join(", ")
                    ));
                }
            }
        }
        let ok = violations.is_empty();
        if !ok {
            failed += 1;
        }
        if !as_json {
            let tag = if ok { "PASS" } else { "FAIL" };
            println!("[{tag}] {fstr} (draw_calls={draw_calls})");
            for v in &violations {
                println!("       - {v}");
            }
        }
        results_json.push(JsonValue::obj(vec![
            ("file", JsonValue::String(fstr)),
            ("passed", JsonValue::Bool(ok)),
            ("drawCalls", JsonValue::int(draw_calls as i64)),
            (
                "violations",
                JsonValue::Array(violations.into_iter().map(JsonValue::String).collect()),
            ),
        ]));
    }

    if as_json {
        let out = JsonValue::obj(vec![
            ("passed", JsonValue::Bool(failed == 0)),
            ("checked", JsonValue::int(files.len() as i64)),
            ("failed", JsonValue::int(failed as i64)),
            ("results", JsonValue::Array(results_json)),
        ]);
        println!("{}", out.to_json_string(true));
    } else {
        println!(
            "validate summary: {}/{} passed ({failed} failed)",
            files.len() - failed,
            files.len()
        );
    }

    if failed > 0 {
        Err(format!("validation failed: {failed}/{} rig(s) violated CI gates", files.len()))
    } else {
        Ok(())
    }
}

fn resolve_inspect_atlas(args: &[String], rig_path: &Path) -> Option<tendo::atlas::TextureAtlas> {
    if let Some(ap) = flag_value(args, "--atlas") {
        return tendo::atlas::TextureAtlas::load_spine_atlas(ap).ok();
    }
    let sibling = rig_path.with_extension("atlas");
    if sibling.exists() {
        return tendo::atlas::TextureAtlas::load_spine_atlas(&sibling).ok();
    }
    None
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
    let json_str = export_spine_bundle_versioned(&asset.rig, &asset.atlas, &char_dir, name, false)?;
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
            name.to_ascii_uppercase(),
            clip.name.to_ascii_uppercase(),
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
    let fps = flag_usize(args, "--fps", 60) as u16;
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
    let frames_n = flag_usize(args, "--frames", 120);
    let size = flag_usize(args, "--size", 512) as u32;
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

fn run_atlas_unpack(args: &[String]) -> Result<(), String> {
    let atlas_path = req_input(args, "atlas-unpack")?;
    let out_dir = flag_value(args, "--out").unwrap_or("./atlas_layers");
    let restore_offsets = has_flag(args, "--restore-offsets");
    let report = unpack_atlas_file(atlas_path, out_dir, restore_offsets)?;
    println!("atlas-unpack -> {out_dir} ({} regions)", report.entries.len());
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
    let png_dir = req_input(args, "psd-pack")?;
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
        "import-svg" => run_import_svg(&args[1..]),
        "lipsync" => run_lipsync(&args[1..]),
        "render-spine" => run_render_spine(&args[1..]),
        "eval" => run_eval(&args[1..]),
        "inspect" => run_inspect(&args[1..]),
        "validate" => run_validate(&args[1..]),
        "diff" => run_diff(&args[1..]),
        "mirror" => run_mirror(&args[1..]),
        "blend" => run_blend(&args[1..]),
        "skin-bake" => run_skin_bake(&args[1..]),
        "optimize" => run_optimize(&args[1..]),
        "retime" => run_retime(&args[1..]),
        "retarget" => run_retarget(&args[1..]),
        "scale" => run_scale(&args[1..]),
        "bake-physics" => run_bake_cmd(&args[1..], "bake-physics", BakeCmdKind::Physics),
        "bake-ik" => run_bake_cmd(&args[1..], "bake-ik", BakeCmdKind::Ik),
        "bake-all" => run_bake_cmd(&args[1..], "bake-all", BakeCmdKind::All),
        "merge-clips" => run_merge_clips(&args[1..]),
        "auto-weight" => run_auto_weight(&args[1..]),
        "auto-anim" => run_auto_anim(&args[1..]),
        "prune" => run_prune(&args[1..]),
        "slice" => run_slice(&args[1..]),
        "concat" => run_concat(&args[1..]),
        "additive" => run_additive(&args[1..]),
        "fmt" => run_fmt(&args[1..]),
        "pose" => run_pose(&args[1..]),
        "sheet" => run_sheet(&args[1..]),
        "rename" => run_rename(&args[1..]),
        "batch" => run_batch(&args[1..]),
        "atlas-fix" => run_atlas_fix(&args[1..]),
        "atlas-repack" => run_atlas_repack(&args[1..]),
        "trace-mesh" => run_trace_mesh(&args[1..]),
        "tight-mesh" => run_tight_mesh(&args[1..]),
        "budget" => run_budget(&args[1..]),
        "codegen" => run_codegen(&args[1..]),
        "convert" => run_convert(&args[1..]),
        "rig-svg" => run_rig_svg(&args[1..]),
        "events" => run_events(&args[1..]),
        "hitboxes" => run_hitboxes(&args[1..]),
        "atlas-unpack" => run_atlas_unpack(&args[1..]),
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
