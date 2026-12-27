# Tendo — AI-Native Headless 2D Skeletal Mesh Deformation & Animation Engine

> **English** | [简体中文](./README.zh-CN.md)

**`tendo` v4.0.0** is a pure-Rust, ultra-lightweight (**670 KB lite / 834 KB full**), AI-native headless 2D skeletal rigging, multi-island Constrained Delaunay Triangulation (CDT) mesh skinning, Live2D-class polygon Clipping mask, IK/physics, and ARM64 NEON-accelerated 60fps rendering engine — engineered as a programmable, zero-license-cliff alternative to **Spine 2D Pro ($389+)** and **Live2D Cubism**.

Feed `tendo` a folder of transparent PNG layers, a layered Adobe `.psd` file, or procedural Cubic Bézier illustration layers alongside a concise ~15-line `.tendo` DSL file (or drive it via its **Slim 5-tool MCP server**), and it autonomously packs a bleed-free texture atlas, extracts multi-island alpha contours, builds curvature-adaptive CDT meshes, solves geodesic heat-diffusion weights, simulates Dual-Quaternion Skinning (DQS) + IK/FABRIK + capsule-collided Verlet/Spring physics + animated stencil Clipping masks, audits defects via `eval --autofix`, and exports **Spine 4.2-compatible JSON & compact binary `.skel` + `.atlas` + PNG** alongside transparent **Sprite Sheets, 60fps PNG sequences, APNG, GIF89a, motion-blurred renders, and MP4/WebM**.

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

- **Tiny Single Binary, Zero Heavy Runtimes**: Pure Rust (`miniz_oxide` is the sole external crate). Zero Electron, zero JVM, zero Python.
  - **`release-lite` (Pure CPU Core)**: **670 KB** (`<= 1.4 MB`), **3.5 ms** min / **5.0 ms** median cold start.
  - **`release` (Full Stack + Spine JSON/`.skel` + PSD CLI + APNG/GIF/MP4 + MCP + Bézier Synth + 3 Showcases)**: **834 KB** (`<= 2.5 MB`), **3.9 ms** min / **5.2 ms** median cold start.
- **Layered Raster & Illustration-Grade Bézier Input + Compact Atlas Packing**:
  - Imports transparent PNG folders, lightweight layered **Adobe PSD (`8BPS`, Raw & PackBits RLE)**, or built-in Cubic Bézier / multi-stop gradient / `Multiply` & `Screen` / tapered colored-lineart vector canvases.
  - Auto-trims and packs via **MaxRects Best-Short-Side-Fit** with extruded edge-bleed padding gutters (`64.7%–82.1%` atlas fill ratio, up to **121×** smaller than raw layered RGBA).
- **Multi-Island Adaptive CDT Meshing, DQS Skinning & Live2D Clipping Masks**:
  - Alpha dilation + **Marching Squares** + closed **RDP** + **curvature-adaptive subdivision** + **independent multi-island CDT triangulation** (zero empty-space bridge triangles!) + hexagonal Steiner refinement + Laplacian smoothing.
  - Mesh-graph **Dijkstra geodesic distance + discrete heat-diffusion (Pinocchio 2D)** bone weighting.
  - **LBS** & **2D Dual-Quaternion Skinning (DQS)** (zero candy-wrapper collapse across `30°–165°` bends), vertex-level **FFD / Blendshapes**, and **Spine 4.2 / Live2D `Attachment::Clipping`** animated polygon stencil masks!
- **Full Kinematics, Capsule-Collided Physics & Multi-Track State Machine**:
  - Spine 4.2 bone hierarchy with all 5 `InheritMode`s.
  - **1-Bone & 2-Bone Analytic IK**, **Multi-Segment FABRIK IK** (verified `< 1e-4` error across 200 randomized stress trials), **Transform Constraints**, and arc-length **Cubic-Bézier Path Constraints**.
  - **Verlet & Spring-Damper Secondary Physics** with **bone-attached `CollisionCapsule` body colliders** (keeps capes/hair draped naturally outside torso/cheeks) and **adaptive periodic warm-up convergence** (`< 0.35 px` loop seam).
- **Blazing Multi-Core NEON SIMD Renderer & Full-Stack Production Export**:
  - Bidirectional **Spine 4.2 JSON & compact binary `.skel` (`2.6×` smaller)** + `.atlas` + PNG (strictly schema-validated for Godot / Unity / Unreal / PixiJS / Bevy).
  - Multi-core CPU renderer with **ARM64 NEON SIMD + analytical scanline span clipping + 2×2 SSAA + multi-subframe `--motion-blur`** hitting **690–1,755 fps** (`512×512` 1×) and **199–438 fps** (`512×512` 2× SSAA) on Apple M1!
  - Exports transparent **Sprite Sheets + JSON**, **60fps PNG sequences**, **APNG**, **Transparent GIF89a**, and **MP4 / WebM** (via `ffmpeg`).
- **AI-Native Closed Loop**:
  - Declarative **`.tendo` DSL v3** (~15 lines define skeleton, CDT slots, `clipping` masks, IK/FABRIK/Path, `physics` + `capsule` colliders, `blendshape`s & Bézier animations).
  - **`eval --autofix`** QA auditor & self-healer + **Slim 5-Tool MCP Server (`tendo mcp`)**.

---

## Quick Start

### Build
```bash
# Full binary (834 KB stripped: Spine JSON/.skel, PSD, APNG, GIF, MP4, MCP, Bézier synth & showcases)
cargo build --release

# Ultra-compact pure-CPU lite binary (670 KB stripped)
cargo build --profile release-lite --no-default-features --features lite
```

### Run Built-in Showcases & Benchmarks
```bash
# Render all Contact Sheets, Motion-Blur Slash, Wireframes, Spine 4.2 JSON + .skel, PSDs, SpriteSheets, APNG, GIF & MP4
./target/release/tendo showcase all --out ./showcase_out --fps 60 --media

# Run real 8-core 512x512 NEON throughput benchmark
./target/release/tendo bench --frames 120 --size 512
```

### Build, Inspect & Render External Spine 4.2 Assets
```bash
# Evaluate & auto-heal defects
./target/release/tendo eval examples/samurai_bot.tendo --autofix --json

# Build Spine 4.2 JSON + binary .skel + Motion-Blurred SpriteSheet + APNG + GIF + MP4
./target/release/tendo build examples/samurai_bot.tendo --out ./dist --motion-blur 3 \
  --formats spine,skel,sheet,apng,gif,mp4,contact,wireframe --autofix

# Directly render any external Spine 4.2 .json OR binary .skel + .atlas bundle
./target/release/tendo render-spine character.skel --atlas character.atlas --out ./preview \
  --formats contact,wireframe,apng --autofix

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
