//! Production animation exporters:
//! - Transparent Sprite Sheet PNG + frame metadata JSON
//! - Interactive zero-dependency single-file HTML5 Canvas Preview (`--formats html`)
//! - 60fps PNG image sequence
//! - Native Animated PNG (APNG)
//! - Pure-Rust transparent animated GIF89a (median-cut 255-color quantizer + LZW)
//! - MP4 / WebM video via system `ffmpeg` (auto-detected)

use std::fs;
#[cfg(feature = "mp4")]
use std::io::Write;
use std::path::Path;
#[cfg(feature = "mp4")]
use std::process::{Command, Stdio};

#[cfg(feature = "apng")]
use crate::image::encode_apng;
use crate::image::RgbaImage;
use crate::json::JsonValue;

/// Export rendered frames as a tight transparent Sprite Sheet PNG + JSON frame manifest.
pub fn export_sprite_sheet(
    frames: &[RgbaImage],
    cols: usize,
    fps: f32,
    out_png: impl AsRef<Path>,
    out_json: impl AsRef<Path>,
) -> Result<(u32, u32), String> {
    if frames.is_empty() {
        return Err("export_sprite_sheet requires >= 1 frame".into());
    }
    let cols = cols.max(1).min(frames.len());
    let rows = frames.len().div_ceil(cols);
    let fw = frames[0].width;
    let fh = frames[0].height;
    let sw = cols as u32 * fw;
    let sh = rows as u32 * fh;
    let mut sheet = RgbaImage::new(sw, sh);

    let mut meta_frames = Vec::with_capacity(frames.len());
    for (idx, frame) in frames.iter().enumerate() {
        let c = (idx % cols) as u32;
        let r = (idx / cols) as u32;
        let ox = c * fw;
        let oy = r * fh;
        for y in 0..fh {
            let src_row = (y as usize) * (fw as usize) * 4;
            let dst_row = (((oy + y) as usize) * (sw as usize) + (ox as usize)) * 4;
            sheet.data[dst_row..dst_row + (fw as usize) * 4]
                .copy_from_slice(&frame.data[src_row..src_row + (fw as usize) * 4]);
        }
        meta_frames.push(JsonValue::obj(vec![
            ("index", JsonValue::int(idx as i64)),
            ("x", JsonValue::int(ox as i64)),
            ("y", JsonValue::int(oy as i64)),
            ("w", JsonValue::int(fw as i64)),
            ("h", JsonValue::int(fh as i64)),
            ("durationMs", JsonValue::num(1000.0 / fps.max(1.0))),
        ]));
    }

    sheet.save_png(&out_png)?;
    let meta = JsonValue::obj(vec![
        (
            "image",
            JsonValue::String(
                out_png
                    .as_ref()
                    .file_name()
                    .and_then(|s| s.to_str())
                    .unwrap_or("spritesheet.png")
                    .into(),
            ),
        ),
        ("sheetWidth", JsonValue::int(sw as i64)),
        ("sheetHeight", JsonValue::int(sh as i64)),
        ("frameWidth", JsonValue::int(fw as i64)),
        ("frameHeight", JsonValue::int(fh as i64)),
        ("fps", JsonValue::num(fps)),
        ("frames", JsonValue::Array(meta_frames)),
    ]);
    fs::write(out_json.as_ref(), meta.to_json_string(true))
        .map_err(|e| format!("write spritesheet json: {e}"))?;
    Ok((sw, sh))
}

/// Encode arbitrary bytes into standard RFC 4648 Base64 (zero external dependencies).
pub fn base64_encode(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = if chunk.len() > 1 { chunk[1] as u32 } else { 0 };
        let b2 = if chunk.len() > 2 { chunk[2] as u32 } else { 0 };
        let triple = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((triple >> 18) & 0x3F) as usize] as char);
        out.push(TABLE[((triple >> 12) & 0x3F) as usize] as char);
        out.push(if chunk.len() > 1 {
            TABLE[((triple >> 6) & 0x3F) as usize] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            TABLE[(triple & 0x3F) as usize] as char
        } else {
            '='
        });
    }
    out
}

fn html_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(ch),
        }
    }
    out
}

/// Interactive 2D parameter grid descriptor embedded into the HTML5 Canvas inspector.
#[derive(Debug, Clone)]
pub struct HtmlParamGrid2D {
    pub name_x: String,
    pub min_x: f32,
    pub max_x: f32,
    pub default_x: f32,
    pub steps_x: usize,
    pub name_y: String,
    pub min_y: f32,
    pub max_y: f32,
    pub default_y: f32,
    pub steps_y: usize,
    /// Starting frame index in the packed sprite sheet for the `steps_x * steps_y` row-major frames.
    pub frame_offset: usize,
}

/// Interactive 1D parameter slider descriptor embedded into the HTML5 Canvas inspector.
#[derive(Debug, Clone)]
pub struct HtmlParamSlider1D {
    pub name: String,
    pub min: f32,
    pub max: f32,
    pub default: f32,
    /// Starting frame index in the packed sprite sheet for `steps` frames spanning `min..=max`.
    pub frame_offset: usize,
    pub steps: usize,
}

/// Optional 2.5D Live2D-style interactive parameter panel bundled into an HTML5 preview.
#[derive(Debug, Clone, Default)]
pub struct HtmlParamPanel {
    /// Number of leading frames that belong to the animation timeline (`0..anim_frame_count`).
    pub anim_frame_count: usize,
    pub grid_2d: Option<HtmlParamGrid2D>,
    pub sliders_1d: Vec<HtmlParamSlider1D>,
}

/// Generate a self-contained single-file HTML5 Canvas animation preview embedding the packed
/// atlas PNG as base64 + frame metadata, with Play/Pause, timeline scrubber, FPS toggle,
/// checkerboard/dark/light background switcher, and zoom controls (zero external CDN deps).
pub fn generate_html_preview(
    frames: &[RgbaImage],
    cols: usize,
    fps: f32,
    title: &str,
) -> Result<String, String> {
    generate_html_preview_with_params(frames, cols, fps, title, None)
}

/// Generate a self-contained single-file HTML5 Canvas preview with optional interactive
/// Live2D-style 2.5D parameter sliders (`ParamAngleX`, `ParamAngleY`, `ParamBreath`, etc.).
pub fn generate_html_preview_with_params(
    frames: &[RgbaImage],
    cols: usize,
    fps: f32,
    title: &str,
    params: Option<&HtmlParamPanel>,
) -> Result<String, String> {
    if frames.is_empty() {
        return Err("generate_html_preview requires >= 1 frame".into());
    }
    let cols = cols.max(1).min(frames.len());
    let rows = frames.len().div_ceil(cols);
    let fw = frames[0].width;
    let fh = frames[0].height;
    let sw = cols as u32 * fw;
    let sh = rows as u32 * fh;
    let mut sheet = RgbaImage::new(sw, sh);

    let mut meta_frames = Vec::with_capacity(frames.len());
    for (idx, frame) in frames.iter().enumerate() {
        let c = (idx % cols) as u32;
        let r = (idx / cols) as u32;
        let ox = c * fw;
        let oy = r * fh;
        for y in 0..fh {
            let src_row = (y as usize) * (fw as usize) * 4;
            let dst_row = (((oy + y) as usize) * (sw as usize) + (ox as usize)) * 4;
            sheet.data[dst_row..dst_row + (fw as usize) * 4]
                .copy_from_slice(&frame.data[src_row..src_row + (fw as usize) * 4]);
        }
        meta_frames.push(JsonValue::obj(vec![
            ("i", JsonValue::int(idx as i64)),
            ("x", JsonValue::int(ox as i64)),
            ("y", JsonValue::int(oy as i64)),
            ("w", JsonValue::int(fw as i64)),
            ("h", JsonValue::int(fh as i64)),
        ]));
    }

    let anim_count = params
        .map(|p| p.anim_frame_count.clamp(1, frames.len()))
        .unwrap_or(frames.len());

    let params_json = if let Some(panel) = params {
        let g2 = match &panel.grid_2d {
            Some(g) => JsonValue::obj(vec![
                ("nx", JsonValue::String(g.name_x.clone())),
                ("minX", JsonValue::num(g.min_x)),
                ("maxX", JsonValue::num(g.max_x)),
                ("defX", JsonValue::num(g.default_x)),
                ("sx", JsonValue::int(g.steps_x as i64)),
                ("ny", JsonValue::String(g.name_y.clone())),
                ("minY", JsonValue::num(g.min_y)),
                ("maxY", JsonValue::num(g.max_y)),
                ("defY", JsonValue::num(g.default_y)),
                ("sy", JsonValue::int(g.steps_y as i64)),
                ("off", JsonValue::int(g.frame_offset as i64)),
            ]),
            None => JsonValue::Null,
        };
        let s1: Vec<JsonValue> = panel
            .sliders_1d
            .iter()
            .map(|s| {
                JsonValue::obj(vec![
                    ("name", JsonValue::String(s.name.clone())),
                    ("min", JsonValue::num(s.min)),
                    ("max", JsonValue::num(s.max)),
                    ("def", JsonValue::num(s.default)),
                    ("off", JsonValue::int(s.frame_offset as i64)),
                    ("steps", JsonValue::int(s.steps as i64)),
                ])
            })
            .collect();
        JsonValue::obj(vec![("grid2d", g2), ("sliders1d", JsonValue::Array(s1))])
    } else {
        JsonValue::Null
    };

    let png_b64 = base64_encode(&sheet.encode_png());
    let meta_json = JsonValue::obj(vec![
        ("title", JsonValue::String(title.to_string())),
        ("fps", JsonValue::num(fps.max(1.0))),
        ("animCount", JsonValue::int(anim_count as i64)),
        ("frameWidth", JsonValue::int(fw as i64)),
        ("frameHeight", JsonValue::int(fh as i64)),
        ("sheetWidth", JsonValue::int(sw as i64)),
        ("sheetHeight", JsonValue::int(sh as i64)),
        ("frames", JsonValue::Array(meta_frames)),
        ("params", params_json),
    ])
    .to_json_string(false);

    let safe_title = html_escape(title);
    let default_fps = fps.max(1.0).round() as u32;

    Ok(format!(
        r##"<!DOCTYPE html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width,initial-scale=1">
<title>{safe_title} — Tendo HTML5 Preview</title>
<style>
*{{box-sizing:border-box;margin:0;padding:0}}
body{{background:#0f1219;color:#e4ebf7;font-family:ui-sans-serif,system-ui,-apple-system,sans-serif;display:flex;flex-direction:column;min-height:100vh}}
header{{display:flex;align-items:center;justify-content:space-between;padding:12px 18px;background:#171c28;border-bottom:1px solid #283146;gap:12px;flex-wrap:wrap}}
header h1{{font-size:15px;font-weight:600;letter-spacing:.3px}}
.badge{{font-size:12px;color:#8fa6cc;font-family:ui-monospace,SFMono-Regular,monospace}}
main{{flex:1;display:flex;align-items:center;justify-content:center;overflow:auto;padding:24px;gap:20px;flex-wrap:wrap}}
.stage{{position:relative;border-radius:10px;overflow:hidden;box-shadow:0 14px 40px rgba(0,0,0,.45);border:1px solid #2a344a}}
.stage.bg-checker{{background-color:#262c3a;background-image:linear-gradient(45deg,#333b4e 25%,transparent 25%),linear-gradient(-45deg,#333b4e 25%,transparent 25%),linear-gradient(45deg,transparent 75%,#333b4e 75%),linear-gradient(-45deg,transparent 75%,#333b4e 75%);background-size:24px 24px;background-position:0 0,0 12px,12px -12px,-12px 0}}
.stage.bg-dark{{background:#121620}}
.stage.bg-light{{background:#f0f3f8}}
canvas{{display:block;image-rendering:auto}}
.param-panel{{display:none;flex-direction:column;gap:10px;background:#171c28;border:1px solid #283146;border-radius:10px;padding:14px 16px;min-width:240px}}
.param-panel.visible{{display:flex}}
.param-panel h2{{font-size:12px;color:#9bb3d9;text-transform:uppercase;letter-spacing:.7px;display:flex;justify-content:space-between;align-items:center}}
.param-row{{display:flex;flex-direction:column;gap:4px}}
.param-row label{{font-size:12px;display:flex;justify-content:space-between;font-family:ui-monospace,SFMono-Regular,monospace;color:#cddcf5}}
.param-row input{{width:100%;accent-color:#58a6ff;cursor:pointer}}
footer{{background:#171c28;border-top:1px solid #283146;padding:12px 18px;display:flex;flex-direction:column;gap:10px}}
.row{{display:flex;align-items:center;gap:10px;flex-wrap:wrap}}
.scrubber{{flex:1;min-width:180px;accent-color:#58a6ff;cursor:pointer}}
button{{background:#232b3e;color:#e4ebf7;border:1px solid #35425e;border-radius:6px;padding:5px 11px;font-size:12px;cursor:pointer;transition:background .12s}}
button:hover{{background:#2e3952}}
button.active{{background:#3b82f6;border-color:#60a5fa;color:#fff}}
.grp{{display:flex;align-items:center;gap:4px}}
.lbl{{font-size:11px;color:#8fa6cc;text-transform:uppercase;letter-spacing:.6px;margin-right:4px}}
#status{{font-family:ui-monospace,SFMono-Regular,monospace;font-size:12px;color:#b8cae6;min-width:155px;text-align:right}}
</style>
</head>
<body>
<header>
  <h1>{safe_title}</h1>
  <span class="badge" id="meta-info"></span>
</header>
<main>
  <div class="stage bg-checker" id="stage"><canvas id="cv"></canvas></div>
  <aside class="param-panel" id="param-panel">
    <h2><span>2.5D Parameters</span><button id="btn-param-reset">Reset</button></h2>
    <div id="param-sliders"></div>
  </aside>
</main>
<footer>
  <div class="row">
    <div class="grp">
      <button id="btn-play" class="active">Pause</button>
      <button id="btn-prev" title="Previous frame">&lsaquo;</button>
      <button id="btn-next" title="Next frame">&rsaquo;</button>
    </div>
    <input class="scrubber" id="scrub" type="range" min="0" max="0" value="0" step="1">
    <span id="status">F01 / 01 &middot; 0.00s</span>
  </div>
  <div class="row" style="justify-content:space-between">
    <div class="grp" id="fps-grp"><span class="lbl">FPS</span></div>
    <div class="grp" id="bg-grp">
      <span class="lbl">BG</span>
      <button data-bg="bg-checker" class="active">Checker</button>
      <button data-bg="bg-dark">Dark</button>
      <button data-bg="bg-light">Light</button>
    </div>
    <div class="grp" id="zoom-grp">
      <span class="lbl">Zoom</span>
      <button data-zoom="0.5">0.5&times;</button>
      <button data-zoom="1" class="active">1&times;</button>
      <button data-zoom="1.5">1.5&times;</button>
      <button data-zoom="2">2&times;</button>
      <button data-zoom="3">3&times;</button>
    </div>
  </div>
</footer>
<script>
const META={meta_json};
const ATLAS_URI="data:image/png;base64,{png_b64}";
const cv=document.getElementById("cv"),ctx=cv.getContext("2d"),stage=document.getElementById("stage");
const scrub=document.getElementById("scrub"),statusEl=document.getElementById("status"),btnPlay=document.getElementById("btn-play");
const metaInfo=document.getElementById("meta-info");
const img=new Image();
const animN=META.animCount||META.frames.length;
let playing=true,curFrame=0,paramFrame=null,curFps=META.fps||60,zoom=1,accum=0,lastTs=0;
scrub.max=Math.max(0,animN-1);
metaInfo.textContent=META.frameWidth+"x"+META.frameHeight+" | "+animN+" anim frames | Atlas "+META.sheetWidth+"x"+META.sheetHeight;
const fpsPresets=[...new Set([12,24,30,60,{default_fps}])].sort((a,b)=>a-b);
const fpsGrp=document.getElementById("fps-grp");
fpsPresets.forEach(f=>{{
  const b=document.createElement("button");
  b.textContent=f+"fps";
  if(Math.abs(f-curFps)<0.5)b.classList.add("active");
  b.onclick=()=>{{curFps=f;fpsGrp.querySelectorAll("button").forEach(x=>x.classList.toggle("active",x===b));}};
  fpsGrp.appendChild(b);
}});
document.querySelectorAll("#bg-grp button").forEach(b=>{{
  b.onclick=()=>{{
    stage.className="stage "+b.dataset.bg;
    document.querySelectorAll("#bg-grp button").forEach(x=>x.classList.toggle("active",x===b));
  }};
}});
function applyZoom(z){{
  zoom=Math.max(0.25,Math.min(6,z));
  cv.width=Math.round(META.frameWidth*zoom);
  cv.height=Math.round(META.frameHeight*zoom);
  document.querySelectorAll("#zoom-grp button").forEach(x=>x.classList.toggle("active",Math.abs(parseFloat(x.dataset.zoom)-zoom)<0.05));
  draw();
}}
document.querySelectorAll("#zoom-grp button").forEach(b=>{{b.onclick=()=>applyZoom(parseFloat(b.dataset.zoom));}});
stage.addEventListener("wheel",e=>{{e.preventDefault();applyZoom(zoom+(e.deltaY<0?0.25:-0.25));}},{{passive:false}});
function draw(){{
  if(!img.complete||!META.frames.length)return;
  const idx=paramFrame!==null?paramFrame:curFrame;
  const f=META.frames[Math.max(0,Math.min(META.frames.length-1,idx))];
  ctx.clearRect(0,0,cv.width,cv.height);
  ctx.imageSmoothingEnabled=zoom<2;
  ctx.drawImage(img,f.x,f.y,f.w,f.h,0,0,cv.width,cv.height);
  scrub.value=curFrame;
  const pad=n=>String(n).padStart(2,"0");
  statusEl.textContent=paramFrame!==null?"PARAM POSE #"+(paramFrame-animN+1):"F"+pad(curFrame+1)+" / "+pad(animN)+" \u00b7 "+(curFrame/curFps).toFixed(2)+"s";
}}
function setPlaying(p){{playing=p;if(p)paramFrame=null;btnPlay.textContent=p?"Pause":"Play";btnPlay.classList.toggle("active",p);draw();}}
btnPlay.onclick=()=>setPlaying(!playing);
document.getElementById("btn-prev").onclick=()=>{{paramFrame=null;setPlaying(false);curFrame=(curFrame-1+animN)%animN;draw();}};
document.getElementById("btn-next").onclick=()=>{{paramFrame=null;setPlaying(false);curFrame=(curFrame+1)%animN;draw();}};
scrub.oninput=()=>{{paramFrame=null;setPlaying(false);curFrame=parseInt(scrub.value,10)||0;draw();}};
if(META.params){{
  const panel=document.getElementById("param-panel"),wrap=document.getElementById("param-sliders");
  const inputs=[];
  const mkSlider=(name,min,max,def,onChange)=>{{
    const row=document.createElement("div");row.className="param-row";
    const lbl=document.createElement("label");
    const spN=document.createElement("span");spN.textContent=name;
    const spV=document.createElement("span");spV.textContent=def.toFixed(1);
    lbl.append(spN,spV);
    const inp=document.createElement("input");
    inp.type="range";inp.min=min;inp.max=max;inp.step=(max-min)/40;inp.value=def;
    inp.oninput=()=>{{const v=parseFloat(inp.value);spV.textContent=v.toFixed(1);onChange(v);}};
    row.append(lbl,inp);wrap.appendChild(row);inputs.push({{inp,spV,def}});
    return inp;
  }};
  if(META.params.grid2d){{
    const g=META.params.grid2d;let vx=g.defX,vy=g.defY;
    const update2d=()=>{{
      const tx=(vx-g.minX)/Math.max(1e-5,g.maxX-g.minX),ty=(vy-g.minY)/Math.max(1e-5,g.maxY-g.minY);
      const ix=Math.max(0,Math.min(g.sx-1,Math.round(tx*(g.sx-1))));
      const iy=Math.max(0,Math.min(g.sy-1,Math.round(ty*(g.sy-1))));
      setPlaying(false);paramFrame=g.off+iy*g.sx+ix;draw();
    }};
    mkSlider(g.nx,g.minX,g.maxX,g.defX,v=>{{vx=v;update2d();}});
    mkSlider(g.ny,g.minY,g.maxY,g.defY,v=>{{vy=v;update2d();}});
  }}
  (META.params.sliders1d||[]).forEach(s=>{{
    mkSlider(s.name,s.min,s.max,s.def,v=>{{
      const t=(v-s.min)/Math.max(1e-5,s.max-s.min);
      const i=Math.max(0,Math.min(s.steps-1,Math.round(t*(s.steps-1))));
      setPlaying(false);paramFrame=s.off+i;draw();
    }});
  }});
  if(inputs.length){{
    panel.classList.add("visible");
    document.getElementById("btn-param-reset").onclick=()=>{{
      inputs.forEach(x=>{{x.inp.value=x.def;x.spV.textContent=x.def.toFixed(1);}});
      paramFrame=null;setPlaying(true);
    }};
  }}
}}
window.addEventListener("keydown",e=>{{
  if(e.code==="Space"){{e.preventDefault();setPlaying(!playing);}}
  else if(e.code==="ArrowLeft"){{paramFrame=null;setPlaying(false);curFrame=(curFrame-1+animN)%animN;draw();}}
  else if(e.code==="ArrowRight"){{paramFrame=null;setPlaying(false);curFrame=(curFrame+1)%animN;draw();}}
}});
function tick(ts){{
  if(lastTs&&playing){{
    const dt=(ts-lastTs)/1000;
    accum+=dt;
    const step=1/Math.max(1,curFps);
    if(accum>=step){{
      const adv=Math.floor(accum/step);
      accum-=adv*step;
      curFrame=(curFrame+adv)%animN;
      draw();
    }}
  }}
  lastTs=ts;
  requestAnimationFrame(tick);
}}
img.onload=()=>{{applyZoom(1);requestAnimationFrame(tick);}};
img.src=ATLAS_URI;
</script>
</body>
</html>
"##
    ))
}

/// Export a self-contained single-file HTML5 Canvas animation inspector to `out_html`.
pub fn export_html_preview(
    frames: &[RgbaImage],
    cols: usize,
    fps: f32,
    title: &str,
    out_html: impl AsRef<Path>,
) -> Result<usize, String> {
    export_html_preview_with_params(frames, cols, fps, title, None, out_html)
}

/// Export a self-contained single-file HTML5 Canvas inspector with optional 2.5D parameter sliders.
pub fn export_html_preview_with_params(
    frames: &[RgbaImage],
    cols: usize,
    fps: f32,
    title: &str,
    params: Option<&HtmlParamPanel>,
    out_html: impl AsRef<Path>,
) -> Result<usize, String> {
    let html = generate_html_preview_with_params(frames, cols, fps, title, params)?;
    if let Some(parent) = out_html.as_ref().parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent).map_err(|e| format!("create html dir: {e}"))?;
    }
    fs::write(out_html.as_ref(), html.as_bytes()).map_err(|e| format!("write html preview: {e}"))?;
    Ok(html.len())
}

/// Export a numbered PNG sequence (`frame_0000.png`, `frame_0001.png`, ...).
pub fn export_png_sequence(frames: &[RgbaImage], out_dir: impl AsRef<Path>) -> Result<(), String> {
    let dir = out_dir.as_ref();
    fs::create_dir_all(dir).map_err(|e| format!("create seq dir: {e}"))?;
    for (i, frame) in frames.iter().enumerate() {
        frame.save_png(dir.join(format!("frame_{i:04}.png")))?;
    }
    Ok(())
}

/// Export an animated APNG file.
#[cfg(feature = "apng")]
pub fn export_apng_file(
    frames: &[RgbaImage],
    fps: u16,
    out_path: impl AsRef<Path>,
) -> Result<usize, String> {
    let bytes = encode_apng(frames, fps, 0)?;
    if let Some(parent) = out_path.as_ref().parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent).map_err(|e| format!("create apng dir: {e}"))?;
    }
    fs::write(out_path.as_ref(), &bytes).map_err(|e| format!("write apng: {e}"))?;
    Ok(bytes.len())
}

// ============================================================================
// Pure-Rust Transparent Animated GIF89a Encoder (Median-Cut Palette + LZW)
// ============================================================================

/// Encode frames as a looping transparent **GIF89a** using a global 255-color median-cut palette
/// (index 255 reserved for transparency) and standard variable-width GIF LZW compression.
#[cfg(feature = "gif")]
pub fn encode_gif(frames: &[RgbaImage], fps: u16) -> Result<Vec<u8>, String> {
    if frames.is_empty() {
        return Err("encode_gif requires >= 1 frame".into());
    }
    let w = frames[0].width;
    let h = frames[0].height;
    if w > u16::MAX as u32 || h > u16::MAX as u32 {
        return Err("GIF dimensions exceed 65535".into());
    }

    // Build shared 255-color palette by sampling opaque pixels across all frames
    let palette = build_median_cut_palette(frames, 255);
    let transparent_idx: u8 = 255;

    let mut out = Vec::with_capacity(frames.len() * (w as usize * h as usize / 3) + 1024);

    // Header + Logical Screen Descriptor
    out.extend_from_slice(b"GIF89a");
    out.extend_from_slice(&(w as u16).to_le_bytes());
    out.extend_from_slice(&(h as u16).to_le_bytes());
    // Global Color Table Flag (1) | Color Res (7<<4) | Sort (0) | Size of GCT (7 => 256 entries)
    out.push(0xF7);
    out.push(transparent_idx); // background color index
    out.push(0); // pixel aspect ratio

    // Global Color Table (256 * 3 bytes)
    for i in 0..256 {
        let rgb = palette.get(i).copied().unwrap_or([0, 0, 0]);
        out.extend_from_slice(&rgb);
    }

    // NETSCAPE2.0 Infinite Loop Application Extension
    out.extend_from_slice(&[
        0x21, 0xFF, 0x0B, b'N', b'E', b'T', b'S', b'C', b'A', b'P', b'E', b'2', b'.', b'0', 0x03,
        0x01, 0x00, 0x00, 0x00,
    ]);

    // GIF delay is in centiseconds (1/100 s), minimum 2 cs for browser compatibility
    let delay_cs = ((100.0 / fps.max(1) as f32).round() as u16).max(2);

    // Precompute fast RGB555 -> palette LUT for O(1) quantization
    let mut lut = vec![0u8; 32 * 32 * 32];
    for r5 in 0..32u8 {
        let r = (r5 << 3) | (r5 >> 2);
        for g5 in 0..32u8 {
            let g = (g5 << 3) | (g5 >> 2);
            for b5 in 0..32u8 {
                let b = (b5 << 3) | (b5 >> 2);
                let mut best_i = 0u8;
                let mut best_d = u32::MAX;
                for (pi, &[pr, pg, pb]) in palette.iter().enumerate() {
                    let dr = r as i32 - pr as i32;
                    let dg = g as i32 - pg as i32;
                    let db = b as i32 - pb as i32;
                    let d = (dr * dr + dg * dg + db * db) as u32;
                    if d < best_d {
                        best_d = d;
                        best_i = pi as u8;
                    }
                }
                lut[((r5 as usize) << 10) | ((g5 as usize) << 5) | (b5 as usize)] = best_i;
            }
        }
    }

    let mut indices = vec![0u8; (w as usize) * (h as usize)];
    for frame in frames {
        // Graphic Control Extension (dispose = restore to background, transparent = true)
        out.extend_from_slice(&[0x21, 0xF9, 0x04, 0x09]);
        out.extend_from_slice(&delay_cs.to_le_bytes());
        out.push(transparent_idx);
        out.push(0x00);

        // Image Descriptor
        out.push(0x2C);
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&(w as u16).to_le_bytes());
        out.extend_from_slice(&(h as u16).to_le_bytes());
        out.push(0x00); // no local color table

        // Quantize frame pixels
        for (i, px) in frame.data.chunks_exact(4).enumerate() {
            if px[3] < 64 {
                indices[i] = transparent_idx;
            } else {
                let key = (((px[0] >> 3) as usize) << 10)
                    | (((px[1] >> 3) as usize) << 5)
                    | ((px[2] >> 3) as usize);
                indices[i] = lut[key];
            }
        }

        // LZW Image Data (minimum code size = 8)
        out.push(8);
        let lzw = gif_lzw_compress(&indices, 8);
        for chunk in lzw.chunks(255) {
            out.push(chunk.len() as u8);
            out.extend_from_slice(chunk);
        }
        out.push(0x00); // block terminator
    }

    out.push(0x3B); // GIF trailer
    Ok(out)
}

#[cfg(feature = "gif")]
pub fn export_gif_file(
    frames: &[RgbaImage],
    fps: u16,
    out_path: impl AsRef<Path>,
) -> Result<usize, String> {
    let bytes = encode_gif(frames, fps)?;
    if let Some(parent) = out_path.as_ref().parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent).map_err(|e| format!("create gif dir: {e}"))?;
    }
    fs::write(out_path.as_ref(), &bytes).map_err(|e| format!("write gif: {e}"))?;
    Ok(bytes.len())
}

#[cfg(feature = "gif")]
fn build_median_cut_palette(frames: &[RgbaImage], max_colors: usize) -> Vec<[u8; 3]> {
    let mut samples: Vec<[u8; 3]> = Vec::new();
    let total_px: usize = frames.iter().map(|f| (f.width * f.height) as usize).sum();
    let stride = (total_px / 32_000).max(1);

    let mut counter = 0usize;
    for f in frames {
        for px in f.data.chunks_exact(4) {
            counter += 1;
            if counter.is_multiple_of(stride) && px[3] >= 64 {
                samples.push([px[0], px[1], px[2]]);
            }
        }
    }
    if samples.is_empty() {
        return vec![[0, 0, 0]];
    }

    let mut buckets = vec![samples];
    while buckets.len() < max_colors {
        // Split bucket with largest channel range
        let mut best_idx = None;
        let mut best_range = 0u8;
        let mut best_ch = 0usize;

        for (i, b) in buckets.iter().enumerate() {
            if b.len() < 2 {
                continue;
            }
            let (mut min_c, mut max_c) = ([255u8; 3], [0u8; 3]);
            for &rgb in b {
                for ch in 0..3 {
                    min_c[ch] = min_c[ch].min(rgb[ch]);
                    max_c[ch] = max_c[ch].max(rgb[ch]);
                }
            }
            for ch in 0..3 {
                let r = max_c[ch] - min_c[ch];
                if r > best_range {
                    best_range = r;
                    best_idx = Some(i);
                    best_ch = ch;
                }
            }
        }

        let Some(idx) = best_idx else { break };
        if best_range == 0 {
            break;
        }
        let mut bucket = buckets.swap_remove(idx);
        bucket.sort_unstable_by_key(|rgb| rgb[best_ch]);
        let mid = bucket.len() / 2;
        let right = bucket.split_off(mid);
        buckets.push(bucket);
        buckets.push(right);
    }

    buckets
        .into_iter()
        .map(|b| {
            let (mut sr, mut sg, mut sb) = (0u64, 0u64, 0u64);
            let n = b.len().max(1) as u64;
            for rgb in b {
                sr += rgb[0] as u64;
                sg += rgb[1] as u64;
                sb += rgb[2] as u64;
            }
            [(sr / n) as u8, (sg / n) as u8, (sb / n) as u8]
        })
        .collect()
}

/// Standard GIF LZW compressor (variable code size up to 12 bits, LSB-first packing).
#[cfg(feature = "gif")]
fn gif_lzw_compress(indices: &[u8], min_code_size: u8) -> Vec<u8> {
    let clear_code: u16 = 1 << min_code_size;
    let eoi_code: u16 = clear_code + 1;

    let mut out = Vec::with_capacity(indices.len() / 2 + 16);
    let mut bit_buf: u32 = 0;
    let mut bit_cnt: u8 = 0;

    let mut emit = |code: u16, code_size: u8, buf: &mut Vec<u8>| {
        bit_buf |= (code as u32) << bit_cnt;
        bit_cnt += code_size;
        while bit_cnt >= 8 {
            buf.push((bit_buf & 0xFF) as u8);
            bit_buf >>= 8;
            bit_cnt -= 8;
        }
    };

    // Fast flat hash table `(prefix << 8) | suffix -> code`
    const HASH_SIZE: usize = 8192;
    let mut ht_keys = vec![u32::MAX; HASH_SIZE];
    let mut ht_vals = vec![0u16; HASH_SIZE];

    let mut code_size = min_code_size + 1;
    let mut next_code = eoi_code + 1;

    emit(clear_code, code_size, &mut out);
    if indices.is_empty() {
        emit(eoi_code, code_size, &mut out);
        if bit_cnt > 0 {
            out.push((bit_buf & 0xFF) as u8);
        }
        return out;
    }

    let mut prefix = indices[0] as u16;
    for &sym in &indices[1..] {
        let key = ((prefix as u32) << 8) | (sym as u32);
        let mut slot = ((key.wrapping_mul(2_654_435_761)) as usize) & (HASH_SIZE - 1);
        let mut hit = None;
        while ht_keys[slot] != u32::MAX {
            if ht_keys[slot] == key {
                hit = Some(ht_vals[slot]);
                break;
            }
            slot = (slot + 1) & (HASH_SIZE - 1);
        }

        if let Some(c) = hit {
            prefix = c;
        } else {
            emit(prefix, code_size, &mut out);
            if next_code < 4096 {
                ht_keys[slot] = key;
                ht_vals[slot] = next_code;
                next_code += 1;
                if next_code > (1 << code_size) && code_size < 12 {
                    code_size += 1;
                }
            } else {
                emit(clear_code, code_size, &mut out);
                ht_keys.fill(u32::MAX);
                code_size = min_code_size + 1;
                next_code = eoi_code + 1;
            }
            prefix = sym as u16;
        }
    }

    emit(prefix, code_size, &mut out);
    emit(eoi_code, code_size, &mut out);
    if bit_cnt > 0 {
        out.push((bit_buf & 0xFF) as u8);
    }
    out
}

/// Export frames to MP4 (H.264) or WebM (VP9 alpha) by piping raw RGBA directly to system `ffmpeg`.
#[cfg(feature = "mp4")]
pub fn export_video_ffmpeg(
    frames: &[RgbaImage],
    fps: u16,
    out_path: impl AsRef<Path>,
) -> Result<(), String> {
    if frames.is_empty() {
        return Err("export_video_ffmpeg requires >= 1 frame".into());
    }
    let w = frames[0].width;
    let h = frames[0].height;
    let path = out_path.as_ref();
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent).map_err(|e| format!("create video dir: {e}"))?;
    }

    let is_webm = path
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("webm"));

    let mut cmd = Command::new("ffmpeg");
    cmd.args([
        "-y",
        "-f",
        "rawvideo",
        "-pix_fmt",
        "rgba",
        "-s",
        &format!("{w}x{h}"),
        "-r",
        &fps.max(1).to_string(),
        "-i",
        "-",
    ]);
    if is_webm {
        cmd.args([
            "-c:v",
            "libvpx-vp9",
            "-pix_fmt",
            "yuva420p",
            "-crf",
            "22",
            "-b:v",
            "0",
        ]);
    } else {
        cmd.args([
            "-c:v",
            "libx264",
            "-pix_fmt",
            "yuv420p",
            "-crf",
            "18",
            "-preset",
            "fast",
            "-movflags",
            "+faststart",
        ]);
    }
    cmd.arg(path)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped());

    let mut child = cmd
        .spawn()
        .map_err(|e| format!("ffmpeg unavailable or failed to spawn: {e}"))?;
    {
        let stdin = child.stdin.as_mut().ok_or("failed to open ffmpeg stdin")?;
        for f in frames {
            stdin
                .write_all(&f.data)
                .map_err(|e| format!("pipe frame to ffmpeg: {e}"))?;
        }
    }
    let output = child
        .wait_with_output()
        .map_err(|e| format!("ffmpeg wait failed: {e}"))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(format!("ffmpeg exited with error: {stderr}"));
    }
    Ok(())
}

#[cfg(test)]
mod html_tests {
    use super::*;

    #[test]
    fn html_preview_embeds_base64_png_and_interactive_controls() {
        let mut f0 = RgbaImage::new(24, 24);
        f0.fill([220, 80, 60, 255]);
        let mut f1 = RgbaImage::new(24, 24);
        f1.fill([60, 180, 240, 255]);

        let html = generate_html_preview(&[f0, f1], 2, 30.0, "Ronin <Slash>").expect("gen html");
        assert!(html.starts_with("<!DOCTYPE html>"));
        assert!(html.contains("Ronin &lt;Slash&gt;"));
        assert!(html.contains("data:image/png;base64,iVBOR"));
        assert!(html.contains("btn-play"));
        assert!(html.contains("bg-checker"));
        assert!(html.contains("bg-dark"));
        assert!(html.contains("bg-light"));
        assert!(html.contains("fps-grp"));
        assert!(html.contains("zoom-grp"));
        assert!(html.contains("scrub"));
        // Strict zero-CDN check: no external http(s) script/stylesheet links
        assert!(!html.contains("http://") && !html.contains("https://"));
    }

    #[test]
    fn html_preview_with_25d_param_sliders_embeds_panel_and_zero_cdn() {
        let frames: Vec<RgbaImage> = (0..13)
            .map(|i| {
                let mut f = RgbaImage::new(16, 16);
                f.fill([(i * 18) as u8, 120, 220, 255]);
                f
            })
            .collect();
        let panel = HtmlParamPanel {
            anim_frame_count: 4,
            grid_2d: Some(HtmlParamGrid2D {
                name_x: "ParamAngleX".into(),
                min_x: -30.0,
                max_x: 30.0,
                default_x: 0.0,
                steps_x: 3,
                name_y: "ParamAngleY".into(),
                min_y: -30.0,
                max_y: 30.0,
                default_y: 0.0,
                steps_y: 3,
                frame_offset: 4,
            }),
            sliders_1d: vec![],
        };
        let html =
            generate_html_preview_with_params(&frames, 4, 60.0, "Lumina 2.5D", Some(&panel))
                .expect("gen html w/ params");
        assert!(html.contains("ParamAngleX"));
        assert!(html.contains("ParamAngleY"));
        assert!(html.contains("param-panel"));
        assert!(html.contains("btn-param-reset"));
        assert!(!html.contains("http://") && !html.contains("https://"));
    }
}

#[cfg(all(test, feature = "gif"))]
mod tests {
    use super::*;

    #[test]
    fn gif_lzw_and_transparent_frames_encode_valid_gif89a() {
        let mut f0 = RgbaImage::new(32, 32);
        let mut f1 = RgbaImage::new(32, 32);
        for y in 6..26 {
            for x in 6..26 {
                f0.set_pixel(x, y, [255, 80, 40, 255]);
                f1.set_pixel(x, y, [40, 200, 255, 255]);
            }
        }
        let gif = encode_gif(&[f0, f1], 24).expect("encode gif");
        assert!(gif.starts_with(b"GIF89a"));
        assert_eq!(*gif.last().unwrap(), 0x3B);
        assert!(gif.len() > 800);
    }
}
