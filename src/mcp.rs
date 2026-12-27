//! Slim 5-tool Model Context Protocol (MCP) JSON-RPC 2.0 server over stdio.
//!
//! Exposes exactly 5 high-value tools for AI agents:
//! 1. `tendo_compile_dsl`   — Parse & compile `.tendo` DSL + PNG folder / PSD layers
//! 2. `tendo_inspect_rig`   — Inspect bone hierarchy, CDT quality, constraints & clips
//! 3. `tendo_eval_and_fix`  — Run automated QA diagnostics & optional `--autofix`
//! 4. `tendo_render_preview`— Render high-res Contact Sheet + bone/CDT wireframe preview PNGs
//! 5. `tendo_export_assets` — Export Spine 4.2 JSON+atlas, SpriteSheet, APNG, GIF & MP4

use std::collections::HashMap;
use std::io::{BufRead, Write};
use std::path::Path;

use crate::animation::{AnimationState, RigAsset, TrackEntry};
use crate::atlas::TextureAtlas;
use crate::autorig::infer_auto_rig_from_path;
use crate::dsl::{compile_dsl, load_layers_from_source, parse_dsl};
use crate::eval::{evaluate_and_autofix, evaluate_rig};
use crate::export::{
    build_html_inspector_bundle, export_apng_file, export_gif_file,
    export_html_preview_with_params, export_sprite_sheet, export_video_ffmpeg,
};
use crate::json::{JsonValue, parse_json};
use crate::lipsync::{LipSyncConfig, generate_lipsync_clip};
use crate::renderer::{
    DebugOverlayConfig, RenderConfig, compose_contact_sheet, render_sequence_parallel,
};
use crate::skeleton::Attachment;
use crate::spine_io::export_spine_bundle;

/// Stateful MCP session holding compiled rigs in memory keyed by `rig_id`.
#[derive(Default)]
pub struct McpServer {
    rigs: HashMap<String, (RigAsset, TextureAtlas)>,
}

impl McpServer {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn insert_rig(&mut self, id: impl Into<String>, rig: RigAsset, atlas: TextureAtlas) {
        self.rigs.insert(id.into(), (rig, atlas));
    }

    /// Handle a single JSON-RPC 2.0 request string and return an optional response JSON string.
    pub fn handle_message(&mut self, raw: &str) -> Option<String> {
        let req = match parse_json(raw) {
            Ok(v) => v,
            Err(e) => {
                return Some(
                    jsonrpc_error(JsonValue::Null, -32700, &format!("Parse error: {e}"))
                        .to_json_string(false),
                );
            }
        };

        let id = req.get("id").cloned();
        let method = req.get("method").and_then(|v| v.as_str()).unwrap_or("");
        let params = req.get("params");

        // Notifications have no `id` and expect no response
        let id = id?;

        let resp = match method {
            "initialize" => jsonrpc_ok(
                id,
                JsonValue::obj(vec![
                    ("protocolVersion", JsonValue::String("2024-11-05".into())),
                    (
                        "capabilities",
                        JsonValue::obj(vec![("tools", JsonValue::obj(Vec::<(&str, JsonValue)>::new()))]),
                    ),
                    (
                        "serverInfo",
                        JsonValue::obj(vec![
                            ("name", JsonValue::String("tendo".into())),
                            ("version", JsonValue::String(env!("CARGO_PKG_VERSION").into())),
                        ]),
                    ),
                ]),
            ),
            "ping" => jsonrpc_ok(id, JsonValue::obj(Vec::<(&str, JsonValue)>::new())),
            "tools/list" => jsonrpc_ok(id, JsonValue::obj(vec![("tools", slim_5_tool_schemas())])),
            "tools/call" => {
                let tool_name = params
                    .and_then(|p| p.get("name"))
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                let args = params.and_then(|p| p.get("arguments"));
                match self.dispatch_tool(tool_name, args) {
                    Ok(payload) => jsonrpc_ok(
                        id,
                        JsonValue::obj(vec![
                            (
                                "content",
                                JsonValue::Array(vec![JsonValue::obj(vec![
                                    ("type", JsonValue::String("text".into())),
                                    ("text", JsonValue::String(payload.to_json_string(true))),
                                ])]),
                            ),
                            ("isError", JsonValue::Bool(false)),
                        ]),
                    ),
                    Err(err_msg) => jsonrpc_ok(
                        id,
                        JsonValue::obj(vec![
                            (
                                "content",
                                JsonValue::Array(vec![JsonValue::obj(vec![
                                    ("type", JsonValue::String("text".into())),
                                    ("text", JsonValue::String(err_msg)),
                                ])]),
                            ),
                            ("isError", JsonValue::Bool(true)),
                        ]),
                    ),
                }
            }
            _ => jsonrpc_error(id, -32601, &format!("Method not found: {method}")),
        };

        Some(resp.to_json_string(false))
    }

    fn dispatch_tool(
        &mut self,
        name: &str,
        args: Option<&JsonValue>,
    ) -> Result<JsonValue, String> {
        match name {
            "tendo_compile_dsl" => self.tool_compile_dsl(args),
            "tendo_inspect_rig" => self.tool_inspect_rig(args),
            "tendo_eval_and_fix" => self.tool_eval_and_fix(args),
            "tendo_render_preview" => self.tool_render_preview(args),
            "tendo_export_assets" => self.tool_export_assets(args),
            _ => Err(format!("unknown tool '{name}'")),
        }
    }

    fn tool_compile_dsl(&mut self, args: Option<&JsonValue>) -> Result<JsonValue, String> {
        let args = args.ok_or("missing arguments")?;
        let use_auto_rig = args
            .get("auto_rig")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        let dsl_src = if let Some(inline) = args.get("dsl").and_then(|v| v.as_str()) {
            inline.to_string()
        } else if let Some(path) = args.get("dsl_path").and_then(|v| v.as_str()) {
            std::fs::read_to_string(path).map_err(|e| format!("read dsl_path: {e}"))?
        } else if use_auto_rig || args.get("source_path").and_then(|v| v.as_str()).is_some() {
            let src = args
                .get("source_path")
                .and_then(|v| v.as_str())
                .ok_or("auto_rig requires 'source_path' (PNG folder or .psd file)")?;
            let rig_name = args.get("rig_id").and_then(|v| v.as_str());
            let rep = infer_auto_rig_from_path(Path::new(src), None, rig_name, 60.0)?;
            rep.dsl
        } else {
            return Err("provide 'dsl', 'dsl_path', or 'source_path' with auto_rig=true".into());
        };

        let spec = parse_dsl(&dsl_src)?;
        let src_path = args
            .get("source_path")
            .and_then(|v| v.as_str())
            .or(spec.source.as_deref())
            .ok_or("missing 'source_path' (PNG folder or .psd file)")?;

        let layers = load_layers_from_source(Path::new(src_path))?;
        let (mut rig, atlas) = compile_dsl(&spec, &layers)?;
        if let Some(wav_path) = args.get("lipsync_wav").and_then(|v| v.as_str()) {
            let wav_bytes =
                std::fs::read(wav_path).map_err(|e| format!("read lipsync_wav: {e}"))?;
            let ls_slot = args
                .get("lipsync_slot")
                .and_then(|v| v.as_str())
                .unwrap_or("mouth");
            let ls_cfg = LipSyncConfig {
                clip_name: "lipsync".into(),
                fps: rig.skeleton.fps,
                slot_name: ls_slot.into(),
                attachment_name: ls_slot.into(),
                jaw_bone_index: rig.skeleton.find_bone("jaw"),
                ..Default::default()
            };
            let ls_res = generate_lipsync_clip(&wav_bytes, &ls_cfg)?;
            rig.animations.push(ls_res.clip);
        }
        let rig_id = args
            .get("rig_id")
            .and_then(|v| v.as_str())
            .unwrap_or(&spec.name)
            .to_string();

        let summary = rig_summary_json(&rig_id, &rig, &atlas);
        self.rigs.insert(rig_id, (rig, atlas));
        Ok(summary)
    }

    fn tool_inspect_rig(&self, args: Option<&JsonValue>) -> Result<JsonValue, String> {
        let rig_id = args
            .and_then(|a| a.get("rig_id"))
            .and_then(|v| v.as_str())
            .ok_or("missing 'rig_id'")?;
        let (rig, atlas) = self
            .rigs
            .get(rig_id)
            .ok_or_else(|| format!("unknown rig_id '{rig_id}'"))?;
        Ok(rig_summary_json(rig_id, rig, atlas))
    }

    fn tool_eval_and_fix(&mut self, args: Option<&JsonValue>) -> Result<JsonValue, String> {
        let args = args.ok_or("missing arguments")?;
        let rig_id = args
            .get("rig_id")
            .and_then(|v| v.as_str())
            .ok_or("missing 'rig_id'")?;
        let autofix = args
            .get("autofix")
            .and_then(|v| v.as_bool())
            .unwrap_or(true);
        let samples = args
            .get("sample_frames")
            .and_then(|v| v.as_i64())
            .unwrap_or(16) as usize;

        let (rig, atlas) = self
            .rigs
            .get_mut(rig_id)
            .ok_or_else(|| format!("unknown rig_id '{rig_id}'"))?;
        let report = if autofix {
            evaluate_and_autofix(rig, atlas, samples)
        } else {
            evaluate_rig(rig, atlas, samples)
        };
        Ok(report.to_json())
    }

    fn tool_render_preview(&self, args: Option<&JsonValue>) -> Result<JsonValue, String> {
        let args = args.ok_or("missing arguments")?;
        let rig_id = args
            .get("rig_id")
            .and_then(|v| v.as_str())
            .ok_or("missing 'rig_id'")?;
        let out_path = args
            .get("out_path")
            .and_then(|v| v.as_str())
            .ok_or("missing 'out_path'")?;
        let anim_name = args.get("animation").and_then(|v| v.as_str());
        let frame_count = args.get("frames").and_then(|v| v.as_i64()).unwrap_or(8) as usize;
        let wireframe = args
            .get("wireframe")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        let size = args.get("size").and_then(|v| v.as_i64()).unwrap_or(320) as u32;

        let (rig, atlas) = self
            .rigs
            .get(rig_id)
            .ok_or_else(|| format!("unknown rig_id '{rig_id}'"))?;
        let anim_idx = match anim_name {
            Some(n) => rig
                .find_animation(n)
                .ok_or_else(|| format!("unknown animation '{n}'"))?,
            None => 0,
        };
        let clip = rig
            .animations
            .get(anim_idx)
            .ok_or("rig has no animations")?;

        let mut state = AnimationState::default();
        state.set_track(TrackEntry::new(0, anim_idx));
        let (poses, trails) = rig.bake_sequence(&state, clip.duration, frame_count, 2, wireframe);

        let cfg = RenderConfig {
            width: size,
            height: size,
            ssaa: 2,
            ..Default::default()
        };
        let ov = if wireframe {
            Some(DebugOverlayConfig::all())
        } else {
            None
        };
        let frames = render_sequence_parallel(
            &rig.skeleton,
            &poses,
            atlas,
            &cfg,
            Some(&rig.constraints),
            Some(&trails),
            ov.as_ref(),
        );
        let cols = if frame_count <= 6 { 3 } else { 4 };
        let title = format!("{} | {} ({}F)", rig.skeleton.name, clip.name, frame_count);
        let sheet = compose_contact_sheet(
            &frames,
            cols,
            &title,
            frame_count as f32 / clip.duration.max(1e-4),
        );
        sheet.save_png(out_path)?;

        Ok(JsonValue::obj(vec![
            ("path", JsonValue::String(out_path.into())),
            ("width", JsonValue::int(sheet.width as i64)),
            ("height", JsonValue::int(sheet.height as i64)),
            ("frames", JsonValue::int(frame_count as i64)),
        ]))
    }

    fn tool_export_assets(&self, args: Option<&JsonValue>) -> Result<JsonValue, String> {
        let args = args.ok_or("missing arguments")?;
        let rig_id = args
            .get("rig_id")
            .and_then(|v| v.as_str())
            .ok_or("missing 'rig_id'")?;
        let out_dir = args
            .get("out_dir")
            .and_then(|v| v.as_str())
            .ok_or("missing 'out_dir'")?;
        let formats = args
            .get("formats")
            .and_then(|v| v.as_str())
            .unwrap_or("spine,spritesheet,apng");
        let fps = args.get("fps").and_then(|v| v.as_i64()).unwrap_or(60) as u16;
        let anim_name = args.get("animation").and_then(|v| v.as_str());

        let (rig, atlas) = self
            .rigs
            .get(rig_id)
            .ok_or_else(|| format!("unknown rig_id '{rig_id}'"))?;
        let out_p = Path::new(out_dir);
        std::fs::create_dir_all(out_p).map_err(|e| format!("create out_dir: {e}"))?;

        let mut written = Vec::new();
        let want = |k: &str| formats.split(',').any(|f| f.trim().eq_ignore_ascii_case(k));

        if want("spine") {
            export_spine_bundle(rig, atlas, out_p, &rig.skeleton.name)?;
            written.push(format!("{}/{}.json", out_dir, rig.skeleton.name));
            written.push(format!("{}/{}.atlas", out_dir, rig.skeleton.name));
            written.push(format!("{}/{}", out_dir, atlas.page_name));
        }

        if (want("spritesheet") || want("html") || want("apng") || want("gif") || want("mp4"))
            && !rig.animations.is_empty()
        {
            let anim_idx = anim_name
                .and_then(|n| rig.find_animation(n))
                .unwrap_or(0);
            let clip = &rig.animations[anim_idx];
            let frame_count = ((clip.duration * fps as f32).round() as usize).clamp(4, 300);
            let mut state = AnimationState::default();
            state.set_track(TrackEntry::new(0, anim_idx));
            let (poses, _) = rig.bake_sequence(&state, clip.duration, frame_count, 2, false);
            let cfg = RenderConfig {
                width: rig.skeleton.width as u32,
                height: rig.skeleton.height as u32,
                ssaa: 2,
                ..Default::default()
            };
            let frames = render_sequence_parallel(
                &rig.skeleton,
                &poses,
                atlas,
                &cfg,
                Some(&rig.constraints),
                None,
                None,
            );

            if want("spritesheet") {
                let spng = out_p.join(format!("{}_{}_sheet.png", rig.skeleton.name, clip.name));
                let sjson = out_p.join(format!("{}_{}_sheet.json", rig.skeleton.name, clip.name));
                export_sprite_sheet(&frames, 8, fps as f32, &spng, &sjson)?;
                written.push(spng.display().to_string());
                written.push(sjson.display().to_string());
            }
            if want("html") {
                let p = out_p.join(format!("{}_{}_preview.html", rig.skeleton.name, clip.name));
                let (all_frames, panel) =
                    build_html_inspector_bundle(rig, atlas, anim_idx, &cfg, fps as f32, 1)?;
                export_html_preview_with_params(
                    &all_frames,
                    8,
                    fps as f32,
                    &format!("{} | {}", rig.skeleton.name, clip.name),
                    Some(&panel),
                    &p,
                )?;
                written.push(p.display().to_string());
            }
            if want("apng") {
                let p = out_p.join(format!("{}_{}.apng", rig.skeleton.name, clip.name));
                export_apng_file(&frames, fps, &p)?;
                written.push(p.display().to_string());
            }
            if want("gif") {
                let p = out_p.join(format!("{}_{}.gif", rig.skeleton.name, clip.name));
                export_gif_file(&frames, fps, &p)?;
                written.push(p.display().to_string());
            }
            if want("mp4") {
                let p = out_p.join(format!("{}_{}.mp4", rig.skeleton.name, clip.name));
                export_video_ffmpeg(&frames, fps, &p)?;
                written.push(p.display().to_string());
            }
        }

        Ok(JsonValue::obj(vec![
            ("rigId", JsonValue::String(rig_id.into())),
            (
                "files",
                JsonValue::Array(written.into_iter().map(JsonValue::String).collect()),
            ),
        ]))
    }

    /// Run blocking stdio JSON-RPC 2.0 MCP loop until EOF.
    pub fn run_stdio(&mut self) -> Result<(), String> {
        let stdin = std::io::stdin();
        let stdout = std::io::stdout();
        let mut reader = stdin.lock();
        let mut writer = stdout.lock();
        let mut line = String::new();

        loop {
            line.clear();
            let n = reader
                .read_line(&mut line)
                .map_err(|e| format!("mcp stdin read: {e}"))?;
            if n == 0 {
                break;
            }
            let trimmed = line.trim();
            if trimmed.is_empty() {
                continue;
            }

            // Support Content-Length LSP/MCP framing AND raw newline JSON-RPC
            let payload = if let Some(rest) = trimmed.strip_prefix("Content-Length:") {
                let len: usize = rest
                    .trim()
                    .parse()
                    .map_err(|_| "invalid Content-Length".to_string())?;
                // Consume header blank line
                loop {
                    line.clear();
                    let h = reader
                        .read_line(&mut line)
                        .map_err(|e| format!("mcp header read: {e}"))?;
                    if h == 0 || line.trim().is_empty() {
                        break;
                    }
                }
                let mut body = vec![0u8; len];
                std::io::Read::read_exact(&mut reader, &mut body)
                    .map_err(|e| format!("mcp body read: {e}"))?;
                let text = String::from_utf8(body).map_err(|_| "invalid utf8 body")?;
                if let Some(resp) = self.handle_message(&text) {
                    write!(writer, "Content-Length: {}\r\n\r\n{}", resp.len(), resp)
                        .map_err(|e| format!("mcp write: {e}"))?;
                    writer.flush().map_err(|e| format!("mcp flush: {e}"))?;
                }
                continue;
            } else {
                trimmed
            };

            if let Some(resp) = self.handle_message(payload) {
                writeln!(writer, "{resp}").map_err(|e| format!("mcp write: {e}"))?;
                writer.flush().map_err(|e| format!("mcp flush: {e}"))?;
            }
        }
        Ok(())
    }
}

fn rig_summary_json(rig_id: &str, rig: &RigAsset, atlas: &TextureAtlas) -> JsonValue {
    let mut total_verts = 0usize;
    let mut total_tris = 0usize;
    for att in rig.skeleton.default_skin.attachments.values() {
        if let Attachment::Mesh(m) = att {
            total_verts += m.vertices.len();
            total_tris += m.triangles.len();
        }
    }
    let anims: Vec<JsonValue> = rig
        .animations
        .iter()
        .map(|a| {
            JsonValue::obj(vec![
                ("name", JsonValue::String(a.name.clone())),
                ("duration", JsonValue::num(a.duration)),
                ("looped", JsonValue::Bool(a.looped)),
            ])
        })
        .collect();
    JsonValue::obj(vec![
        ("rigId", JsonValue::String(rig_id.into())),
        ("bones", JsonValue::int(rig.skeleton.bones.len() as i64)),
        ("slots", JsonValue::int(rig.skeleton.slots.len() as i64)),
        ("meshVertices", JsonValue::int(total_verts as i64)),
        ("meshTriangles", JsonValue::int(total_tris as i64)),
        ("ikConstraints", JsonValue::int(rig.constraints.ik.len() as i64)),
        (
            "fabrikChains",
            JsonValue::int(rig.constraints.fabrik.len() as i64),
        ),
        (
            "physicsChains",
            JsonValue::int(rig.physics_chains.len() as i64),
        ),
        (
            "atlasSize",
            JsonValue::String(format!("{}x{}", atlas.image.width, atlas.image.height)),
        ),
        ("atlasFillRatio", JsonValue::num(atlas.fill_ratio())),
        ("animations", JsonValue::Array(anims)),
    ])
}

fn jsonrpc_ok(id: JsonValue, result: JsonValue) -> JsonValue {
    JsonValue::obj(vec![
        ("jsonrpc", JsonValue::String("2.0".into())),
        ("id", id),
        ("result", result),
    ])
}

fn jsonrpc_error(id: JsonValue, code: i64, message: &str) -> JsonValue {
    JsonValue::obj(vec![
        ("jsonrpc", JsonValue::String("2.0".into())),
        ("id", id),
        (
            "error",
            JsonValue::obj(vec![
                ("code", JsonValue::int(code)),
                ("message", JsonValue::String(message.into())),
            ]),
        ),
    ])
}

fn tool_schema(name: &str, desc: &str, props: Vec<(&str, &str)>, required: &[&str]) -> JsonValue {
    let prop_entries: Vec<(String, JsonValue)> = props
        .into_iter()
        .map(|(k, d)| {
            (
                k.into(),
                JsonValue::obj(vec![
                    ("type", JsonValue::String("string".into())),
                    ("description", JsonValue::String(d.into())),
                ]),
            )
        })
        .collect();
    JsonValue::obj(vec![
        ("name", JsonValue::String(name.into())),
        ("description", JsonValue::String(desc.into())),
        (
            "inputSchema",
            JsonValue::obj(vec![
                ("type", JsonValue::String("object".into())),
                ("properties", JsonValue::Object(prop_entries)),
                (
                    "required",
                    JsonValue::Array(
                        required
                            .iter()
                            .map(|&s| JsonValue::String(s.into()))
                            .collect(),
                    ),
                ),
            ]),
        ),
    ])
}

fn slim_5_tool_schemas() -> JsonValue {
    JsonValue::Array(vec![
        tool_schema(
            "tendo_compile_dsl",
            "Compile a declarative .tendo DSL rig (or auto-infer one when auto_rig=true / dsl omitted) with a layered PNG folder or .psd source.",
            vec![
                ("rig_id", "Session identifier for the compiled rig"),
                ("dsl", "Inline .tendo DSL source text (optional if auto_rig=true)"),
                ("dsl_path", "Path to a .tendo DSL file on disk (optional if auto_rig=true)"),
                ("source_path", "Path to PNG layers directory or .psd file"),
                ("auto_rig", "Boolean: automatically infer skeleton, physics & idle animation from layers"),
                ("lipsync_wav", "Optional path to a .wav file to auto-generate and attach an A/I/U/E/O lipsync clip"),
            ],
            &[],
        ),
        tool_schema(
            "tendo_inspect_rig",
            "Inspect skeleton hierarchy, CDT mesh stats, constraints, physics chains, atlas fill ratio, and clips.",
            vec![("rig_id", "Compiled rig identifier")],
            &["rig_id"],
        ),
        tool_schema(
            "tendo_eval_and_fix",
            "Run automated animation QA diagnostics (mesh flips, skinning tears, bone stretch, loop pops, UV bleed, physics) and optionally autofix.",
            vec![
                ("rig_id", "Compiled rig identifier"),
                ("autofix", "Boolean: automatically repair detected issues (default true)"),
            ],
            &["rig_id"],
        ),
        tool_schema(
            "tendo_render_preview",
            "Render a multi-frame Contact Sheet PNG with optional bone/CDT wireframe/IK/physics diagnostic overlays.",
            vec![
                ("rig_id", "Compiled rig identifier"),
                ("out_path", "Output PNG file path"),
                ("animation", "Animation clip name (default first clip)"),
                ("frames", "Number of contact-sheet frames (default 8)"),
                ("wireframe", "Boolean: overlay CDT mesh & bone wireframes"),
            ],
            &["rig_id", "out_path"],
        ),
        tool_schema(
            "tendo_export_assets",
            "Export production runtime assets: Spine 4.2 JSON+.atlas+.png, SpriteSheet, interactive HTML5 preview, APNG, GIF, and MP4.",
            vec![
                ("rig_id", "Compiled rig identifier"),
                ("out_dir", "Destination output directory"),
                ("formats", "Comma-separated: spine,spritesheet,html,apng,gif,mp4"),
                ("fps", "Playback frame rate (default 60)"),
            ],
            &["rig_id", "out_dir"],
        ),
    ])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::animation::{AnimationClip, Curve, ScalarKeyframe};
    use crate::atlas::pack_atlas;
    use crate::image::{LayerImage, RgbaImage};
    use crate::skeleton::{BoneData, SkeletonData, SlotData};

    #[test]
    fn mcp_server_handshake_lists_exactly_5_tools_and_executes_eval() {
        let mut srv = McpServer::new();

        // 1. Initialize
        let init_resp = srv
            .handle_message(r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}"#)
            .unwrap();
        let init_v = parse_json(&init_resp).unwrap();
        assert_eq!(
            init_v.get("result").unwrap().get("serverInfo").unwrap().get("name").unwrap().as_str(),
            Some("tendo")
        );

        // 2. tools/list must expose Slim 5 tools
        let list_resp = srv
            .handle_message(r#"{"jsonrpc":"2.0","id":2,"method":"tools/list"}"#)
            .unwrap();
        let list_v = parse_json(&list_resp).unwrap();
        let tools = list_v.get("result").unwrap().get("tools").unwrap().as_array().unwrap();
        assert_eq!(tools.len(), 5, "Slim MCP must expose exactly 5 tools");

        // 3. Seed a tiny rig and invoke tendo_inspect_rig & tendo_eval_and_fix
        let mut img = RgbaImage::new(32, 32);
        img.fill([200, 120, 80, 255]);
        let atlas = pack_atlas(
            "mini.png",
            &[LayerImage {
                name: "p".into(),
                offset_x: 0,
                offset_y: 0,
                opacity: 1.0,
                visible: true,
                image: img,
            }],
            2,
            false,
            false,
        )
        .unwrap();
        let mut skel = SkeletonData::new("mini");
        let r = skel.add_bone(BoneData::new("root", None).with_length(20.0));
        skel.add_slot(SlotData::new("p", r));
        skel.compute_bind_poses();
        let mut clip = AnimationClip::new("idle", 1.0, true);
        clip.add_rotate(
            r,
            vec![
                ScalarKeyframe::new(0.0, 0.0, Curve::Linear),
                ScalarKeyframe::new(1.0, 0.0, Curve::Linear),
            ],
        );
        srv.insert_rig(
            "mini",
            RigAsset {
                skeleton: skel,
                constraints: Default::default(),
                physics_chains: Vec::new(),
                animations: vec![clip],
            },
            atlas,
        );

        let eval_resp = srv
            .handle_message(
                r#"{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"tendo_eval_and_fix","arguments":{"rig_id":"mini","autofix":true}}}"#,
            )
            .unwrap();
        let eval_v = parse_json(&eval_resp).unwrap();
        assert_eq!(
            eval_v.get("result").unwrap().get("isError").unwrap().as_bool(),
            Some(false)
        );
    }
}
