# Tendo — AI-Native Headless 2D Skeletal Mesh Deformation & Animation Engine

> **English** | [简体中文](./README.zh-CN.md)

**`tendo` v4.5.31** is a pure-Rust, ultra-lightweight (**946 KB lite / 1,126 KB full** — **-32 KB lossless Mach-O slimming** via deflate-9 embedded assets, `JsonObj` builder & type-erased sort, zero `HashMap`/`hashbrown`!, **224 Full / 170 Lite tests**), AI-native headless 2D skeletal rigging, multi-island Constrained Delaunay Triangulation (CDT) mesh skinning, **2D mesh skinning QA auditor & GPU 4-bone weight auto-fixer (`audit_skinning_qa` / `fix_mesh_weights` / `tendo fix-weights` + `tendo validate` CI gate + `WasmSession::audit_skinning_json`: detects & heals unnormalized/NaN/negative/OOB weights, >4-bone GPU over-influences, orphan vertices, and degenerate/OOB triangles to 0 defects!)**, **additive animation layer extractor & weighted compositor (`extract_additive_clip` / `apply_additive_clip` / `tendo additive`: layers recoil/flinch/aim overlays linearly with exact 2:1 weight fidelity while leaving untouched lower-body timelines 100% intact!)**, **canonical `.tendo` DSL formatter & CI gate (`format_tendo_dsl` / `tendo fmt --check -w`: strictly idempotent `fmt(fmt(x)) == fmt(x)`)**, **dead-region atlas pruner & compact VRAM repacker (`repack_rig_atlas` / `tendo atlas-repack`: prunes unreferenced orphan regions after `skin-bake`/`prune`, supports 90°-rotated packing, `--bleed`/`--premultiply`, slashes 50%+ atlas VRAM with 0-pixel visible render diff!)**, **Spine 4.2 / DragonBones → human-readable `.tendo` DSL decompiler (`export_tendo_dsl` / `tendo convert --out *.tendo`: full bidirectional roundtrip `< 1e-3` pose parity!)**, **rig-wide tight alpha-hull GPU fill-rate optimizer (`optimize_rig_tight_meshes` / `tendo tight-mesh`: upgrades eligible `RegionAttachment`s across default & named skins using `.atlas` sub-images — incl. 90°-rotated regions & reflected winding — to conservative Spine 4.2 `MeshAttachment`s with `> 20%` overdraw savings & 0 clipped pixels!)**, **conservative transparent-PNG overdraw-cutting hull mesh tracer (`trace_alpha_hull_mesh` / `tendo trace-mesh`: Andrew Monotone Chain + outward padding + conservative outer simplification enclosing 100% of opaque pixels while slashing 15%–50%+ GPU fill-rate overdraw!)**, **universal all-constraint-to-FK baker (`bake_all_constraints` / `tendo bake-all`: IK + FABRIK + Transform + Path + Physics → 0-constraint 100% deterministic pure FK `< 0.2°` parity, Spine 3.8/4.2/`.skel` ready)**, **GPU anti-fringe alpha-edge RGB color bleeder & premultiplied-alpha processor (`bleed_alpha_edges` / `premultiply_alpha` / `tendo atlas-fix` + `tendo sheet --bleed --premultiply`)**, **2-Bone IK & FABRIK to deterministic pure-FK keyframe baker (`bake_ik_to_fk` / `tendo bake-ik --strip-ik`, `< 0.1°` parity)**, **studio directory batch character pipeline (`tendo batch` w/ `--prune`, `--optimize`, `--scale` & `batch_report.json`)**, **all-clip 4-engine grand-slam master sprite-sheet batcher (`export_master_sprite_sheet` / `tendo sheet` — single shared `master_sheet.png` + unified Aseprite `frameTags`, TexturePacker `animations`, multi-animation Godot 4 `SpriteFrames .tres` & Unity 2D `.png.meta`)**, **safe rig symbol renamer & refactorer (`rename_rig_symbols` / `tendo rename` — simultaneous swaps, conflict rejection, 0 dangling refs & `< 1e-5` pose preservation)**, **single-frame static pose library extractor & HD transparent portrait snapshot (`extract_pose_clip` / `tendo pose --png --autocrop`, exact constraint-solved world-matrix decomposition `< 1e-4` including reflection & shear)**, **multi-clip combo/cutscene sequencer (`concat_clips` / `tendo concat` with exact `slice_clip` inverse & shortest-arc `--crossfade` bridges)**, **mobile runtime RAM & GPU VRAM (RGBA8 / 1.33× Mipmap / ASTC 4×4) budget auditor & CI gate (`estimate_rig_budget` / `tendo budget --max-vram-kb`)**, **multi-engine strongly-typed rig/animation/skin/event/socket constant code generator (`generate_bindings` / `tendo codegen`: Rust, TypeScript, Unity C#, Godot 4 GDScript)**, **exact de Casteljau Bézier sub-clip interval slicer (`slice_clip` / `tendo slice`)**, **lossless dead-bone / empty-slot / unused-event rig sweeper (`prune_rig_assets` / `tendo prune`)**, **zero-manual procedural 6-action game animation synthesizer (`generate_procedural_clip` / `tendo auto-anim`: `idle`, `walk`, `run`, `jump` squash-and-stretch, `attack` + automatic `"hit"` event, `sway` traveling wave)**, **universal cross-format rig converter (`tendo convert`: `.tendo` / DragonBones 5.5 / Spine 4.2 JSON / Spine 3.8 JSON / binary `.skel` + optional `--optimize`)**, **static Region/quad mesh subdivision + smooth bone-segment capsule auto-skinning (`subdivide_region_to_mesh` / `auto_weight_mesh` / `tendo auto-weight`)**, pure-Rust **SVG vector layer importer (`tendo import-svg`)**, **DragonBones 5.5 (`*_ske.json`) native importer & 1-command migration**, **classic Spine 3.8 runtime backward-compatible exporter (`export_spine_38_json` / `--spine-version 3.8|4.2`)**, **multi-animator collaborative clip merger & DLC subpack pruner (`merge_clips` / `filter_clips` / `tendo merge-clips`)**, **GPU Draw-Call batch-break auditor (`audit_draw_calls`) & studio CI validation gate (`tendo validate --max-draw-calls --strict --json`)**, **Motion QA Auditor (`audit_motion_qa` / `motionQa`) + closed-loop animation retimer, exact Bézier reverser & automatic loop-seam healer (`retime_clip` / `heal_loop_seam` / `tendo retime`)**, **cross-skeleton proportional animation retargeting (`retarget_animation` / `tendo retarget`)**, **multi-tier `@0.5x`/`@0.25x` LOD skeleton & premultiplied-alpha atlas scaler (`scale_rig` / `scale_atlas` / `tendo scale`)**, **deterministic warm-up physics-to-keyframe baker (`bake_physics_to_keyframes` / `tendo bake-physics`)**, **vector SVG skeleton & constraint topology diagram exporter (`export_rig_svg` / `tendo rig-svg`)**, **frame-accurate Audio/VFX Event Cue Sheet (`tendo events`) & fighting/action game frame-by-frame Hitbox + Socket Point Table exporter (`extract_frame_hitboxes` / `tendo hitboxes`)**, **Spine `.atlas` reverse unpacker (`tendo atlas-unpack`)**, **lossless RDP keyframe optimizer (`tendo optimize`)**, **shortest-arc cross-fade & subtree bone-mask layering (`tendo blend`)**, **RPG multi-skin composition & orphan pruning (`tendo skin-bake` / `--skin A,B`)**, Live2D-class **`WarpDeformer` lattice cage** & 2.5D parameter grid & polygon Clipping mask, pure-Rust WAV audio lip-sync, browser-ready **WASM direct framebuffer API** (with live `crossfade` / `eval_blended_pose` / `set_track_bone_mask` / `inspect_json` / `world_hitboxes_json` / `world_points_json`), **animator Onion-Skin motion-arc ghosting (`--onion-skin 1..3`)**, **automated horizontal rig & animation mirroring (`tendo mirror`)**, IK/Path/Physics timelines, and cross-platform **ARM64 NEON + x86_64 SSE2** 5-mode SIMD-accelerated 60fps rendering engine — engineered as a programmable, zero-license-cliff alternative to **Spine 2D Pro ($389+)** and **Live2D Cubism**.

Feed `tendo` a folder of transparent PNG layers, a layered 8-bit/16-bit Adobe `.psd` file (with blend modes, opacity, visibility & group dividers), an **Illustrator/Figma `.svg` vector character (`tendo import-svg --auto-rig`)**, a **DragonBones 5.5 `*_ske.json` asset** (auto-detected by `tendo build` / `inspect` / `diff` / `render-spine` for 1-command migration to Spine 4.2 JSON / `.skel` / Godot / Unity / HTML5), a `.wav` voice track (`tendo lipsync`), or procedural Cubic Bézier illustration layers — either **zero-DSL via `tendo auto-rig`**, alongside a concise ~15-line `.tendo` DSL file (with `warp_deformer`, `param_grid`, `draw_order`, `attach`, `hitbox`, `point`, animated `path` & `physics` timelines), via its **Slim 5-tool MCP server**, or directly in browser WebAssembly (`WasmSession`) — and it autonomously infers/compiles a hierarchical skeleton, packs a bleed-free texture atlas (or unpacks any multi-page Spine `.atlas` back into lossless rotated/offset-restored PNGs via `tendo atlas-unpack`), extracts multi-island alpha contours, builds curvature-adaptive CDT meshes, solves geodesic heat-diffusion weights, simulates Dual-Quaternion Skinning (DQS) + Live2D `WarpDeformer` bicubic/Bernstein cages & 2.5D bilinear parameter grids (`ParamAngleX/Y`, `ParamBodyAngleX`, `ParamEyeBallX/Y`, `ParamBreath`) + **shortest-arc pose cross-fading (`blend_local_poses` / `bake_transition_clip` / `tendo blend`) with hierarchical `BoneMask` upper/lower body layering** & additive layering (`MixBlend::Add`) + IK/FABRIK + **animated Spine 4.2 Path Constraint timelines (`position`/`spacing`/`mix`) & Physics Constraint timelines (`wind`/`gravity`/`mix`/`strength`/`damping`/`inertia`/`mass`/`reset`)** + native Spine 4.2 `physics` & capsule-collided Verlet/Spring physics + animated stencil Clipping masks + **animated `drawOrder` slot swapping, `SlotAttachmentTimeline` sprite/mesh swapping, `Attachment::BoundingBox` deformable polygon hitboxes/hurtboxes & `Attachment::Point` VFX/weapon sockets** + **Named Skins & RPG multi-skin composition (`compose_skins` / `tendo skin-bake --prune`)** + Animation Events + Two-Color Tint, inspects (with built-in **`motionQa`** loop-seam pop, 60 FPS angular velocity / IK flip spike, dead-bone & empty-slot audit), mirrors, blends, bakes skins, losslessly optimizes keyframes (`tendo optimize`) & semantically diffs revisions instantaneously via `tendo inspect` / `tendo mirror` / `tendo blend` / `tendo skin-bake` / `tendo optimize` / `tendo diff --json`, audits defects via `eval --autofix`, and exports **Spine 4.2-compatible JSON & compact binary `.skel` + `.atlas` + PNG** alongside transparent **Sprite Sheets (with `--autocrop` and `--sheet-format texturepacker|aseprite|all` for PixiJS / Phaser 3 / Cocos / Aseprite), zero-plugin Godot 4 `SpriteFrames` (`.tres`, `--formats godot`), Unity 2D auto-sliced `.png.meta` (`--formats unity`), zero-JS pure CSS `@keyframes` (`--formats css`), zero-CDN single-file interactive HTML5 Live2D/Spine Inspector (multi-animation selector w/ adjustable Crossfade, 2.5D sliders, live Bones/CDT Mesh/WarpDeformer/Hitbox/Points/Onion-Skin toggles, Named Skin selector & Animation Event toast/log), 60fps PNG sequences, APNG, GIF89a, onion-skinned & motion-blurred renders, and MP4/WebM**.

---

## Visual Showcases (100% Synthesized, CDT-Meshed, Skinned & Rendered by `tendo`)

### 1. Lumina Portrait — Commercial Live2D-Class Anime Bust (`640×640` HD, True Animated `Clipping` Eye Masks + Independent Iris Bones + A/I/U/E/O Lip-Sync + Face-Capsule Hair Physics)
![Lumina Portrait Express 12F Contact Sheet](./docs/previews/lumina_portrait_express_contact.png)
![Lumina Portrait A/I/U/E/O Lip-Sync + Gaze Sweep](./docs/previews/lumina_portrait_lipsync_aiueo_contact.png)
![Lumina Portrait CDT + Bones + Physics Wireframe](./docs/previews/lumina_portrait_express_wireframe.png)

### 2. Cyber Ronin ("Kurogane") — Faceted Samurai Armor + 2-Bone IK + 3-Layer Hybrid Verlet/Spring Physics + Torso Capsule Collider + 4× Shutter Motion Blur
![Cyber Ronin Slash Contact Sheet](./docs/previews/cyber_ronin_slash_contact.png)
![Cyber Ronin 4x Shutter Motion-Blur Slash](./docs/previews/cyber_ronin_slash_motionblur_contact.png)
![Cyber Ronin Guard Parry Contact Sheet](./docs/previews/cyber_ronin_guard_parry_contact.png)
![Cyber Ronin Multi-Track Run+Slash](./docs/previews/cyber_ronin_run_slash_contact.png)
![Cyber Ronin CDT + Bones + IK + Physics Wireframe](./docs/previews/cyber_ronin_slash_wireframe.png)

### 3. Aether Leviathan — Celestial Pearl-Sapphire Dragon Spirit (Stained-Glass Seraph Wings + 4 FABRIK/Verlet Aurora Ribbons + Astrolabe Halo)
![Aether Leviathan Fly 12F Contact Sheet](./docs/previews/aether_leviathan_fly_contact.png)
![Aether Leviathan Glide Surge 12F Contact Sheet](./docs/previews/aether_leviathan_glide_surge_contact.png)
![Aether Leviathan Wireframe](./docs/previews/aether_leviathan_fly_wireframe.png)

---

## Core Capabilities

- **Tiny Single Binary, Browser-Ready WASM API & Total Zero-Unwrap Hardening**: Pure Rust (`miniz_oxide` is the sole external crate) with **0 production `.unwrap()/.expect()` across 100% of `src/**/*.rs`** (fuzz-hardened against corrupt PSD/PNG/SVG/WAV/`.skel` and malformed DSL). Includes zero-dep **`WasmSession`** (`src/wasm_api.rs`, verified on `wasm32-unknown-unknown`) for zero-copy RGBA8 browser framebuffer rendering, live `set_param`, and timeline stepping. Automated CI & Release binaries for **macOS arm64, Linux x86_64, and Windows x86_64**.
  - **`release-lite` (Pure CPU Core)**: **946 KB** (`968,960 B`, **`-32.9 KB` / -2 Mach-O pages** vs `v4.5.30` via `-Wl,-map`-guided deflate-9 assets, `JsonObj` builder, type-erased sort & cross-module deduplication, `<= 955 KB`, zero `HashMap`/`hashbrown`/`SipHash`), **~3.5–5 ms** cold start.
  - **`release` (Full Stack + `tendo fix-weights` 2D Mesh Skinning QA Auditor & GPU 4-Bone Auto-Fixer + `tendo additive` Weighted Additive Animation Layers + `tendo fmt` Canonical `.tendo` Formatter & CI Gate + `tendo atlas-repack` Dead-Region Atlas Pruner & VRAM Repacker + `export_tendo_dsl` Spine/DragonBones → `.tendo` DSL Decompiler + `tendo tight-mesh` Rig-Wide Overdraw-Cutting Tight Mesh Optimizer + `tendo trace-mesh` GPU Overdraw-Cutting Alpha Hull Mesh Tracer + `tendo bake-all` Universal IK+FABRIK+Transform+Path+Physics→FK Baker + `tendo atlas-fix` GPU Alpha-Edge RGB Bleed & PMA Processor + `tendo bake-ik` Deterministic IK→FK Baker + `tendo batch` Studio Batch Pipeline + `tendo sheet` 4-Engine Grand-Slam Master Sheet Batcher w/ `--bleed`/`--premultiply` & Aseprite/TexturePacker/Godot `.tres`/Unity `.png.meta` + `tendo rename` Safe Symbol Refactorer + `tendo pose` Single-Frame Pose Library & HD Portrait Snapshot + `tendo concat` Multi-Clip Sequencer w/ Shortest-Arc Crossfade + `tendo budget` RAM/RGBA8/ASTC4x4 VRAM CI Auditor + `tendo codegen` Rust/TS/C#/GDScript Typed Bindings + `tendo slice` Exact Bézier Sub-Clip Slicer + `tendo prune` Dead-Bone/Empty-Slot/Unused-Event Sweeper + `tendo auto-anim` 6-Action Procedural Synthesizer + `tendo convert` Universal Cross-Format Converter + `tendo auto-weight` Region Subdivision & Capsule Auto-Skinning + `tendo merge-clips` Collaborative Clip Merger & Pruner + Spine 3.8 Exporter `--spine-version 3.8` + GPU Draw-Call Auditor & `tendo validate` CI Gate + `tendo bake-physics` Deterministic Loop Physics Baker + `tendo rig-svg` Vector Topology Blueprint + `tendo scale` Multi-LOD Rig & Atlas Scaler + `tendo retarget` Cross-Skeleton Proportional Retargeting + `tendo hitboxes` Frame-by-Frame Hitbox/Socket Table + `tendo retime` Speed/Reverse/Loop-Seam Healer + `tendo events` Cue Sheet + DragonBones 5.5 Importer + Motion QA Auditor + `tendo skin-bake` + TexturePacker/Aseprite JSON + `tendo blend` Shortest-Arc & `BoneMask` + Physics Timelines + `tendo optimize` + Path Timelines + `tendo atlas-unpack` + Onion-Skin `--onion-skin` + `tendo mirror` + SVG Importer + Animated `drawOrder` & `SlotAttachment` + `BoundingBox` Hitboxes + `Point` Sockets + `tendo inspect`/`diff` + Godot 4 `.tres` + Unity `.png.meta` + CSS `@keyframes` + `--autocrop` Sprite Sheets + WarpDeformer + WASM API w/ Crossfade, Skinning QA & Live Hitbox/Point Queries + Auto-Rig + WAV Lip-Sync + 2.5D Param Grid + Spine JSON/`.skel` + 8/16-bit PSD CLI + Upgraded HTML5 Inspector w/ Crossfade + APNG/GIF/MP4 + MCP + Bézier Synth + 3 Showcases)**: **1,126 KB** (`1,153,232 B`, **`-32.9 KB` vs `v4.5.30`**, `1.10 MB <= 1,130 KB`), **~4–5 ms** cold start.
- **Pure-Rust SVG Vector Importer, Zero-DSL `tendo auto-rig`, WAV Lip-Sync & 8/16-bit PSD Input**:
  - **`tendo import-svg <character.svg> --out <layers_dir> [--size 512] [--auto-rig]`** (`src/svg_io.rs`) parses `<svg viewBox>`, named `<g id="...">` groups, `<path d="M/m/L/l/H/h/V/v/C/c/S/s/Q/q/T/t/Z/z">`, `<rect>`, `<circle>`, `<ellipse>`, `<polygon>`, hex/rgb `fill`/`stroke`/`stroke-width`/`opacity`, and `transform="translate/scale/rotate"` into aligned transparent RGBA PNGs — and optionally chains directly into `auto-rig` for **1-command `.svg` → layered PNGs → CDT rigged `.tendo` + idle animation**!
  - **`tendo auto-rig <dir|psd|svg> --out <rig.tendo>`** (and MCP `auto_rig: true`) infers bone hierarchy, CDT mesh slots, secondary physics chains (`hair`/`cape`/`ribbon`/`tail`), and a breathing `idle` starter clip automatically from layer bounds, alpha centroids, overlap adjacency, and semantic names.
  - **`tendo lipsync <audio.wav> --out <lipsync.tendo|json>`** decodes 8-bit/16-bit PCM & 32-bit float RIFF/WAVE audio (mono/stereo) with zero extra deps, runs Goertzel 7-formant spectral analysis + RMS/ZCR hysteresis, and generates smooth **A / I / U / E / O / Silence** mouth BlendShape & jaw animation keyframes.
  - Imports transparent PNG folders, **8-bit & 16-bit per channel Adobe PSD (`8BPS`, Raw & PackBits RLE)** with automatic 16->8-bit rounding, per-layer **opacity, visibility, blend mode (`Normal`/`Multiply`/`Screen`/`Overlay`/`Additive`), Unicode `luni` names, and `lsct`/`lsdk` group divider tracking**, or built-in Cubic Bézier vector canvases.
  - Auto-trims and packs via **MaxRects Best-Short-Side-Fit** with extruded edge-bleed padding gutters (`64.7%–82.1%` atlas fill ratio, up to **121×** smaller than raw layered RGBA).
- **Live2D-Class `WarpDeformer` Lattice Cages, 2.5D Parameter Grids, CDT Meshing & Spine 4.2 Fidelity**:
  - **`WarpDeformer` Lattice Cages (`src/deformer.rs` / DSL `warp_deformer`)**: configurable $M \times N$ control-point cages (`3×3`, `4×4`, etc.) with exact-identity **Bilinear**, smooth $C^1$ **Bicubic Catmull-Rom**, and $C^\infty$ **Bernstein-Bézier** surface interpolation — nesting meshes/clipping masks and driven directly by `ParamRig`!
  - **2D Bilinear Parameter Space Deformer (`ParamRig` / DSL `param_grid`)**: maps continuous parameters (`ParamAngleX`, `ParamAngleY`, `ParamBodyAngleX`, `ParamEyeBallX/Y`, `ParamBreath`) onto 1D/2D keyform grids of bone transforms + FFD mesh vertex offsets + `WarpDeformer` cage offsets, with live interactive sliders embedded in `--formats html`!
  - Alpha dilation + **Marching Squares** + closed **RDP** + **curvature-adaptive subdivision** + **independent multi-island CDT triangulation** + geodesic heat-diffusion bone weights + **LBS / 2D DQS** skinning + **Spine 4.2 / Live2D `Attachment::Clipping`** masks + **Animated Slot `drawOrder` & `SlotAttachmentTimeline` (`attach <slot> t=... "<name>"|null`)** + **Deformable Polygon Hitboxes (`Attachment::BoundingBox` / DSL `hitbox`) & VFX/Weapon Socket Points (`Attachment::Point` / DSL `point` / `compute_world_points`)** + **Named Skins**, **Animation Events**, and **Two-Color Tint (`dark` / `rgba2`)**!
- **Full Kinematics, Native Spine 4.2 Physics, Multi-Track Cross-Fading & Additive Layering**:
  - Spine 4.2 bone hierarchy with all 5 `InheritMode`s, **1-Bone & 2-Bone Analytic IK**, **Multi-Segment FABRIK IK**, **Transform Constraints**, and arc-length **Cubic-Bézier Path Constraints with full animated `position` / `spacing` / `mix` timelines** (bidirectional in `.tendo` DSL, Spine 4.2 JSON & binary `.skel`).
  - **True Shortest-Arc Pose Cross-Fading (`blend_local_poses` / `bake_transition_clip` / `set_animation_with_mix` / `tendo blend`)** with strict `(-180°, 180°]` rotation wrapping, hierarchical subtree **`BoneMask`** upper/lower body layering, linear TRS/shear/color/FFD interpolation, plus **true Additive Track Layering (`MixBlend::Add`)**.
  - **Native Spine 4.2 `PhysicsConstraintData`** (all 14 parameters + full animated **`wind` / `gravity` / `mix` / `strength` / `damping` / `inertia` / `mass` / `reset` timelines** bidirectional in `.tendo` DSL, JSON & `.skel`) + **Verlet & Spring-Damper Secondary Physics** with **bone-attached `CollisionCapsule` body colliders** and **adaptive periodic warm-up convergence** (`< 0.35 px` loop seam).
- **Cross-Platform 5-Mode SIMD Compositor (ARM64 NEON + x86_64 SSE2) & Full-Stack Production Export**:
  - Bidirectional **Spine 4.2 JSON & compact binary `.skel` (`2.6×` smaller)** + `.atlas` + PNG (including Named Skins, Events, Two-Color Tint & Native 14-Field Physics; strictly schema-validated for Godot / Unity / Unreal / PixiJS / Bevy).
  - Multi-core CPU renderer with **ARM64 NEON + x86_64 SSE2 4-lane SIMD** for all 5 premultiplied W3C blend modes (`Normal`, `Additive`, `Multiply`, `Screen`, `Overlay`), analytical scanline span clipping, 2×2 SSAA, **animator Onion-Skin motion-arc ghosting (`--onion-skin 1..3`, cyan past / magenta future frames)**, and multi-subframe `--motion-blur` hitting **598–1,332 fps** (`512×512` 1×) and **170–398 fps** (`512×512` 2× SSAA) on Apple M1!
  - Exports transparent **Sprite Sheets + JSON** (with `--autocrop` tight union-alpha trimming & TexturePacker/Godot/Unity `sourceSize` + `spriteSourceSize` + `pivot` metadata), **zero-plugin Godot 4 `SpriteFrames` (`.tres`, `format=3`, `--formats godot`)** with automatic `AtlasTexture` `region` + `--autocrop` `margin` alignment, **zero-plugin Unity 2D `.png.meta` auto-slicer (`--formats unity`, `spriteMode: 2`, Y-up bottom-left rects & exact `--autocrop` pivots)**, **zero-JS pure CSS `@keyframes` (`--formats css`, `steps(N)` + HTML snippet)**, **zero-CDN single-file interactive HTML5 Live2D/Spine Inspector (`--formats html`)** with play/pause, timeline scrubber, FPS toggle, background switcher, zoom, live **Skeleton Bone + CDT Mesh Wireframe + WarpDeformer Cage + Dashed Green Hitbox + Socket Points crosshair + Onion-Skin motion-arc toggles**, **Named Skin selector**, **2.5D parameter sliders**, and **Animation Event firing toast & log**, **60fps PNG sequences**, **APNG**, **Transparent GIF89a**, and **MP4 / WebM** (via `ffmpeg`).
- **AI-Native Closed Loop**:
  - Declarative **`.tendo` DSL v3** (~15 lines define skeleton, CDT slots, `clipping` masks, IK/FABRIK/Path, `physics` + `capsule` colliders, `blendshape`s & Bézier animations).
  - **`eval --autofix`** QA auditor & self-healer + **Slim 5-Tool MCP Server (`tendo mcp`)**.

---

## Quick Start

### Build
```bash
# Full binary (1,126 KB stripped: tendo fix-weights, tendo additive, tendo fmt, tendo atlas-repack, export_tendo_dsl, tendo tight-mesh, tendo trace-mesh, tendo bake-all, tendo atlas-fix, tendo bake-ik, tendo batch, tendo sheet 4-engine grand slam, tendo rename, tendo pose, tendo concat, tendo budget, tendo codegen, tendo slice, tendo prune, tendo auto-anim 6-action, tendo convert, tendo auto-weight, tendo merge-clips, Spine 3.8 Exporter, GPU Draw-Call Auditor & tendo validate CI Gate, tendo bake-physics, tendo rig-svg, tendo scale, tendo retarget, tendo hitboxes, tendo retime, tendo events, DragonBones 5.5 Importer, Motion QA Auditor, tendo skin-bake, TexturePacker & Aseprite JSON, tendo blend + BoneMask, Physics Timelines, tendo optimize, Path Timelines, atlas-unpack, Onion-Skin, tendo mirror, SVG Importer, drawOrder, SlotAttachment, BoundingBox Hitboxes, Point Sockets, tendo inspect/diff, Godot 4 .tres, Unity .png.meta, CSS @keyframes, --autocrop, Auto-Rig, WAV Lip-Sync, WarpDeformer, 2.5D Param Grid, WASM API, Spine JSON/.skel, 8/16-bit PSD, Upgraded HTML5 Inspector w/ Crossfade, APNG, GIF, MP4, MCP, Bézier synth & showcases)
cargo build --release

# Ultra-compact pure-CPU lite binary (946 KB stripped, zero HashMap/hashbrown)
cargo build --profile release-lite --no-default-features --features lite
```

### Run Built-in Showcases & Benchmarks
```bash
# Render all Contact Sheets, Motion-Blur Slash, Wireframes, Spine 4.2 JSON + .skel, PSDs, SpriteSheets, APNG, GIF & MP4
./target/release/tendo showcase all --out ./showcase_out --fps 60 --media

# Run real 8-core 512x512 NEON throughput benchmark
./target/release/tendo bench --frames 120 --size 512
```

### Auto-Rig, Build, Inspect & Render External Spine 4.2 Assets
```bash
# Single-command Illustrator/Figma .svg -> layered RGBA PNGs -> CDT rigged .tendo + breathing idle!
./target/release/tendo import-svg character.svg --out ./svg_layers --size 512 --auto-rig

# Zero-DSL automatic rigging from a layered PSD, SVG, or PNG folder (infers bones, physics & idle animation!)
./target/release/tendo auto-rig character.psd --out ./character.tendo --name hero

# Pure-Rust WAV audio -> A/I/U/E/O lip-sync keyframes (.tendo DSL or .json)
./target/release/tendo lipsync dialogue.wav --out ./lipsync.tendo --fps 60 --slot mouth --jaw jaw

# Instant zero-render rig telemetry (with motionQa loop-seam & IK flip audit), DragonBones 5.5 1-command migration, mirroring, masked blending, RPG multi-skin baking, lossless optimization & semantic diff
./target/release/tendo inspect examples/samurai_bot.tendo --json
./target/release/tendo build dragon_ske.json --out ./migrated_spine --formats spine,skel
./target/release/tendo mirror hero_right.skel --out hero_left.skel
./target/release/tendo blend hero.skel --from run --to slash --duration 0.25 --mask-bone chest --out hero_blended.skel
./target/release/tendo skin-bake rpg.skel --skins "knight_armor,fire_weapon" --name paladin --prune --out paladin.skel
./target/release/tendo optimize baked_60fps.skel --out baked_opt.skel --tolerance 0.001 --json
./target/release/tendo retime hero.skel --clip walk --speed 1.5 --reverse --heal-loop --out hero_retimed.skel
./target/release/tendo retarget knight.skel --onto goblin.skel --clip run --map "sword_arm=dagger_arm" --scale-translations --out goblin_run.skel --json
./target/release/tendo scale hero_hd.skel --factor 0.5 --atlas hero_hd.atlas --out hero_mobile.skel
./target/release/tendo bake-physics cape_hero.skel --clip run --fps 30 --warmup 2 --tolerance 0.05 --strip-physics --spine-version 3.8 --out cape_38.json --json
./target/release/tendo bake-ik ik_hero.skel --fps 30 --tolerance 0.05 --strip-ik --out ik_hero_fk.skel --json
./target/release/tendo bake-all complex_hero.skel --fps 30 --warmup 2 --tolerance 0.05 --out pure_fk.skel --json
./target/release/tendo atlas-fix sprite_atlas.png --bleed 2 --out sprite_atlas_clean.png
./target/release/tendo atlas-repack hero_pruned.skel --atlas bloated.atlas --out compact.atlas --padding 2 --json
./target/release/tendo trace-mesh weapon.png --threshold 10 --padding 2 --max-verts 10 --out weapon_mesh.json --json
./target/release/tendo tight-mesh hero.skel --atlas hero.atlas --min-savings 10 --out hero_tight.skel --json
./target/release/tendo fix-weights hero_raw.json --max-influences 4 --out hero_fixed.skel --json
./target/release/tendo batch ./assets/characters --out ./dist/rigs --prune --optimize 0.01 --scale 0.5 --format skel --json
./target/release/tendo merge-clips hero_base.skel --from hero_locomotion.skel --from hero_combat.skel --drop debug_test --out hero_merged.skel --json
./target/release/tendo auto-weight cape_hero.json --slot cape --bones cape_1,cape_2,cape_3 --subdivide 4x8 --falloff 2.5 --out cape_weighted.skel --json
./target/release/tendo auto-anim hero.skel --kind attack --duration 0.8 --out hero_attack.skel --json
./target/release/tendo prune dirty_hero.skel --out clean_hero.skel --json
./target/release/tendo slice reel.skel --clip combo_reel --start 0.5 --end 2.0 --name strike --only --out strike.skel
./target/release/tendo concat hero.skel --clips windup,slash_1,slash_2 --crossfade 0.12 --name combo --out combo.skel
./target/release/tendo additive hero.skel --base run --overlay recoil --weight 0.8 --name run_recoil --out hero_add.skel
./target/release/tendo fmt examples/samurai_bot.tendo --check
./target/release/tendo pose hero.skel --clip slash --time 0.35 --name victory --out victory.skel --png victory_card.png --autocrop
./target/release/tendo sheet hero.skel --fps 24 --size 256 --autocrop --format all --out ./master_sheet
./target/release/tendo rename outsource.json --bones "ArmL=arm_l,ArmR=arm_r" --clips "Anim_01=idle" --out hero_clean.skel --json
./target/release/tendo budget ./assets/characters --max-vram-kb 2048 --json
./target/release/tendo codegen hero.skel --lang ts --out hero_rig.ts
./target/release/tendo convert dragon_ske.json --optimize 0.001 --out hero.skel --json
./target/release/tendo convert hero.skel --out hero_decompiled.tendo --json
./target/release/tendo validate ./assets/characters --max-draw-calls 4 --strict --json
./target/release/tendo rig-svg hero.skel --clip idle --time 0.25 --out hero_blueprint.svg
./target/release/tendo events hero.skel --fps 60 --format csv
./target/release/tendo hitboxes fighter.skel --clip slash --fps 30 --out hitboxes.json
./target/release/tendo diff hero_v1.skel hero_v2.skel --json

# Build Spine 4.2 JSON + .skel + TexturePacker/PixiJS/Aseprite + Godot 4 (.tres) + Unity (.png.meta) + CSS (@keyframes) + HTML5 Inspector
./target/release/tendo build examples/samurai_bot.tendo --out ./dist --motion-blur 3 --onion-skin 2 --autocrop \
  --sheet-format all --formats spine,skel,sheet,godot,unity,css,html,apng,gif,mp4,contact,wireframe --autofix

# Directly render any external Spine 4.2 .json OR binary .skel + .atlas bundle (including single-file HTML5 inspector)
./target/release/tendo render-spine character.skel --atlas character.atlas --out ./preview \
  --formats contact,wireframe,html,apng --autofix

# Reverse-unpack any single- or multi-page Spine .atlas (inverting 90-deg rotations & restoring trimmed offsets + manifest.json)
./target/release/tendo atlas-unpack character.atlas --out ./unpacked_layers --restore-offsets

# Pure-Rust PSD <-> layered PNG utilities
./target/release/tendo psd-unpack character.psd --out ./layers
./target/release/tendo psd-pack ./layers --out ./repacked.psd

# Start Slim 5-Tool MCP Server over stdio
./target/release/tendo mcp
```

---

## Documentation & Reports
- [Competitor Analysis (`COMPETITOR_ANALYSIS.md`)](./COMPETITOR_ANALYSIS.md)
- [Benchmark & Footprint Report (`BENCHMARK_REPORT.md`)](./BENCHMARK_REPORT.md)
- [Version Iteration Log (`ITERATION_LOG.md`)](./ITERATION_LOG.md)

## License
MIT
