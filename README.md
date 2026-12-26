# Tendo — AI-Native Headless 2D Skeletal Mesh Deformation & Animation Engine

> **English** | [简体中文](./README.zh-CN.md)

**`tendo`** is a pure-Rust, ultra-lightweight (**688 KB lite / 753 KB full**), AI-native headless 2D skeletal rigging, Constrained Delaunay Triangulation (CDT) mesh skinning, IK/physics, and 60fps offline rendering engine — engineered as a programmable, zero-license-cliff alternative to **Spine 2D Pro ($389+)** and **Live2D Cubism**.

Feed `tendo` a folder of transparent PNG layers, a layered Adobe `.psd` file, or procedural SDF vector components alongside a concise ~15-line `.tendo` DSL file (or drive it via its **Slim 5-tool MCP server**), and it autonomously packs a bleed-free texture atlas, extracts alpha contours, generates quality CDT triangle meshes, solves geodesic heat-diffusion weights, simulates Dual-Quaternion Skinning (DQS) + IK + Spring/Verlet secondary physics, audits defects via `eval --autofix`, and exports **Spine 4.2-compatible JSON + `.atlas` + PNG** alongside transparent **Sprite Sheets, 60fps PNG sequences, APNG, GIF89a, and MP4**.

---

## Visual Showcases (100% Synthesized, CDT-Meshed, Skinned & Rendered by `tendo`)

### 1. Cyber Ronin ("Kurogane") — 2-Bone IK + 3-Layer Hybrid Verlet/Spring Physics + Multi-Track Run & Slash + Parry
![Cyber Ronin Slash Contact Sheet](./docs/previews/cyber_ronin_slash_contact.png)
![Cyber Ronin Guard Parry Contact Sheet](./docs/previews/cyber_ronin_guard_parry_contact.png)
![Cyber Ronin Multi-Track Run+Slash](./docs/previews/cyber_ronin_run_slash_contact.png)
![Cyber Ronin CDT + Bones + IK + Physics Wireframe](./docs/previews/cyber_ronin_slash_wireframe.png)

### 2. Aether Leviathan — Articulated DQS Gossamer Wings + 4 FABRIK/Verlet Tentacles (`fly` & `glide_surge`)
![Aether Leviathan Fly 12F Contact Sheet](./docs/previews/aether_leviathan_fly_contact.png)
![Aether Leviathan Glide Surge 12F Contact Sheet](./docs/previews/aether_leviathan_glide_surge_contact.png)
![Aether Leviathan Wireframe](./docs/previews/aether_leviathan_fly_wireframe.png)

### 3. Lumina Portrait — Live2D-Class Anime Bust (FFD Blink, Iris Gaze Tracking, 5-Vowel A/I/U/E/O Lip-Sync & Hair Physics)
![Lumina Portrait Express 12F Contact Sheet](./docs/previews/lumina_portrait_express_contact.png)
![Lumina Portrait A/I/U/E/O Lip-Sync + Gaze Sweep](./docs/previews/lumina_portrait_lipsync_aiueo_contact.png)
![Lumina Portrait Wireframe](./docs/previews/lumina_portrait_express_wireframe.png)

---

## Core Capabilities

- **Tiny Single Binary, Zero Heavy Runtimes**: Pure Rust (`miniz_oxide` is the sole external crate). Zero Electron, zero JVM, zero Python.
  - **`release-lite` (CPU Core)**: **688 KB** (`<= 1.4 MB`), **4.4 ms** min / **5.3 ms** median cold start.
  - **`release` (Full Stack + Bidirectional Spine 4.2 + PSD CLI + MCP + Showcases)**: **753 KB** (`<= 2.5 MB`), **3.8 ms** min / **5.6 ms** median cold start.
- **Layered Raster & Vector Input + Compact Atlas Packing**:
  - Imports transparent PNG folders, lightweight layered **Adobe PSD (`8BPS`, Raw & PackBits RLE)**, or built-in anti-aliased SDF cel-shaded vector components.
  - Auto-trims and packs via **MaxRects Best-Short-Side-Fit** with extruded edge-bleed padding gutters (`56.9%–82.3%` atlas fill ratio, `63×–95×` smaller than raw layered RGBA).
- **Automatic CDT Meshing & Anti-Collapse Skinning**:
  - Alpha mask dilation + **Marching Squares** + closed **Ramer-Douglas-Peucker** simplification + hexagonal Steiner point insertion + **Bowyer-Watson + Sloan Constrained Delaunay Triangulation (CDT)** + Laplacian interior smoothing.
  - Automatic mesh-graph **Dijkstra geodesic distance + discrete heat-diffusion (Pinocchio 2D)** bone weighting.
  - Both **LBS** and **2D Dual-Quaternion Skinning (DQS)** to prevent candy-wrapper joint collapse at sharp bends, plus vertex-level **FFD / Blendshapes** (baked directly into Spine 4.2 `"deform"` timelines!).
- **Full Kinematics, Secondary Physics & Multi-Track State Machine**:
  - Spine 4.2 bone hierarchy with all 5 `InheritMode`s (`Normal`, `OnlyTranslation`, `NoRotationOrReflection`, `NoScale`, `NoScaleOrReflection`).
  - **1-Bone & 2-Bone Analytic IK** (with softness, compress, stretch), **Multi-Segment FABRIK IK** (convergence error `< 1e-4`), **Transform Constraints**, and arc-length parameterized **Cubic-Bézier Path Constraints**.
  - **Verlet & Spring-Damper Secondary Physics** with inertial carry, gravity, traveling wind gusts, angular limits, and automatic loop warm-up for seamless cycling.
  - Cubic Bézier / Stepped / Linear timelines with multi-track `Replace` / `Additive` blending, bone masking, and smooth crossfades.
- **Full-Stack Production Export**:
  - **Spine 4.2 JSON + `.atlas` + PNG** (strictly schema-validated round-trip for Godot / Unity / Unreal / PixiJS / Bevy).
  - Multi-core CPU **SSAA 2×2** software renderer (`495–1,305 fps` @ `512×512` 1×; `150–404 fps` @ `512×512` 2× SSAA on 8-core M1) exporting **Transparent Sprite Sheets + JSON**, **60fps PNG sequences**, **APNG**, **Transparent GIF89a**, and **MP4 / WebM** (via `ffmpeg`).
- **AI-Native Closed Loop**:
  - Concise declarative **`.tendo` DSL** (~15 lines define skeleton, CDT slots, IK, physics & animated loops).
  - **`eval --autofix`** QA auditor detecting & repairing mesh flips/self-intersections, skinning tears, bone hyper-stretches, loop seam jumps, UV/atlas bleed, and unstable physics.
  - **Slim 5-Tool MCP Server (`tendo mcp`)** over stdio JSON-RPC 2.0 (`tendo_compile_dsl`, `tendo_inspect_rig`, `tendo_eval_and_fix`, `tendo_render_preview`, `tendo_export_assets`).

---

## Quick Start

### Build
```bash
# Full binary (720 KB stripped, includes vector synth, showcases, PSD, GIF, APNG, MP4, MCP)
cargo build --release

# Ultra-compact pure-CPU lite binary (655 KB stripped)
cargo build --profile release-lite --no-default-features --features lite
```

### Run Built-in Showcases & Benchmarks
```bash
# Render Contact Sheets, Wireframes, Spine 4.2 bundles, PSDs, SpriteSheets, APNG, GIF & MP4 for all 3 characters
./target/release/tendo showcase all --out ./showcase_out --fps 60 --media

# Run real 8-core 512x512 60fps throughput benchmark
./target/release/tendo bench --frames 120 --size 512
```

### Author a Rig in ~15 Lines of `.tendo` DSL
```tendo
rig samurai_bot size=440x440 fps=60 source=./showcase_out/cyber_ronin/cyber_ronin_layers.psd
bone root at 0,-155
bone hips parent=root at 0,131 len=30 rot=90
bone chest parent=hips at 30,0 len=56
bone head parent=chest at 58,0 len=56
bone cape0 parent=chest at 50,14 len=46 rot=150
bone cape1 parent=cape0 at 46,0 len=48 rot=6
bone arm_u parent=chest at 46,18 len=41 rot=-157
bone arm_l parent=arm_u at 41,0 len=37 rot=52
bone hand_ik parent=root at 34,159
slot cape bone=cape0 bind=cape0,cape1 skin=dqs spacing=16
slot torso bone=hips bind=hips,chest skin=dqs spacing=14
slot arm_front bone=arm_u bind=arm_u,arm_l skin=dqs spacing=13
ik sword_arm bones=arm_u,arm_l target=hand_ik bend=+ softness=5
physics cape_flow bones=cape0,cape1 solver=verlet gravity=210 wind=-240 gust=140 damping=0.14
anim attack duration=0.8 loop=true
  key chest.rotate 0.0=0 0.25=18 0.48=-20 0.8=0 curve=snappy
  key hand_ik.translate 0.0=(0,0) 0.25=(-35,55) 0.48=(42,-20) 0.8=(0,0) curve=snappy
```

```bash
# Evaluate & auto-heal defects
./target/release/tendo eval examples/samurai_bot.tendo --autofix --json

# Build Spine 4.2 + SpriteSheet + APNG + GIF + MP4 + Contact Sheet
./target/release/tendo build examples/samurai_bot.tendo --out ./dist --formats spine,sheet,apng,gif,mp4,contact,wireframe --autofix

# Render & autofix any external Spine 4.2 JSON + .atlas bundle directly
./target/release/tendo render-spine character.json --atlas character.atlas --out ./preview --formats contact,wireframe,apng --autofix

# Pure-Rust PSD <-> layered PNG utilities (zero Photoshop/Python)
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
