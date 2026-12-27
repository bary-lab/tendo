# Tendo — AI-Native Headless 2D Skeletal Mesh Deformation & Animation Engine

> **English** | [简体中文](./README.zh-CN.md)

**`tendo` v4.2.0** is a pure-Rust, ultra-lightweight (**719 KB lite / 899 KB full**), AI-native headless 2D skeletal rigging, multi-island Constrained Delaunay Triangulation (CDT) mesh skinning, Live2D-class polygon Clipping mask, IK/physics, and cross-platform **ARM64 NEON + x86_64 SSE2** 5-mode SIMD-accelerated 60fps rendering engine — engineered as a programmable, zero-license-cliff alternative to **Spine 2D Pro ($389+)** and **Live2D Cubism**.

Feed `tendo` a folder of transparent PNG layers, a layered 8-bit/16-bit Adobe `.psd` file (with blend modes, opacity, visibility & group dividers), or procedural Cubic Bézier illustration layers — either **zero-DSL via `tendo auto-rig`**, alongside a concise ~15-line `.tendo` DSL file, or via its **Slim 5-tool MCP server** — and it autonomously infers/compiles a hierarchical skeleton, packs a bleed-free texture atlas, extracts multi-island alpha contours, builds curvature-adaptive CDT meshes, solves geodesic heat-diffusion weights, simulates Dual-Quaternion Skinning (DQS) + multi-track pose cross-fading (`mix_duration`) & additive layering (`MixBlend::Add`) + IK/FABRIK + native Spine 4.2 `physics` & capsule-collided Verlet/Spring physics + animated stencil Clipping masks + Named Skins + Animation Events + Two-Color Tint, audits defects via `eval --autofix`, and exports **Spine 4.2-compatible JSON & compact binary `.skel` + `.atlas` + PNG** alongside transparent **Sprite Sheets, zero-dep single-file HTML5 Canvas previews, 60fps PNG sequences, APNG, GIF89a, motion-blurred renders, and MP4/WebM**.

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

- **Tiny Single Binary, Zero Heavy Runtimes**: Pure Rust (`miniz_oxide` is the sole external crate). Zero Electron, zero JVM, zero Python. Automated CI & Release binaries for **macOS arm64, Linux x86_64, and Windows x86_64**.
  - **`release-lite` (Pure CPU Core)**: **719 KB** (`<= 780 KB`), **~3.5–5 ms** cold start.
  - **`release` (Full Stack + Auto-Rig + Spine JSON/`.skel` + 8/16-bit PSD CLI + HTML5 Preview + APNG/GIF/MP4 + MCP + Bézier Synth + 3 Showcases)**: **899 KB** (`<= 990 KB`), **~4–5 ms** cold start.
- **Zero-DSL `tendo auto-rig` + Production 8/16-bit Layered PSD Input + Compact Atlas Packing**:
  - **`tendo auto-rig <dir|psd> --out <rig.tendo>`** (and MCP `auto_rig: true`) infers bone hierarchy, CDT mesh slots, secondary physics chains (`hair`/`cape`/`ribbon`/`tail`), and a breathing `idle` starter clip automatically from layer bounds, alpha centroids, overlap adjacency, and semantic names.
  - Imports transparent PNG folders, **8-bit & 16-bit per channel Adobe PSD (`8BPS`, Raw & PackBits RLE)** with automatic 16->8-bit rounding, per-layer **opacity, visibility, blend mode (`Normal`/`Multiply`/`Screen`/`Overlay`/`Additive`), Unicode `luni` names, and `lsct`/`lsdk` group divider tracking**, or built-in Cubic Bézier vector canvases.
  - Auto-trims and packs via **MaxRects Best-Short-Side-Fit** with extruded edge-bleed padding gutters (`64.7%–82.1%` atlas fill ratio, up to **121×** smaller than raw layered RGBA).
- **Multi-Island Adaptive CDT Meshing, DQS Skinning & Spine 4.2 / Live2D Fidelity**:
  - Alpha dilation + **Marching Squares** + closed **RDP** + **curvature-adaptive subdivision** + **independent multi-island CDT triangulation** (zero empty-space bridge triangles!) + hexagonal Steiner refinement + Laplacian smoothing.
  - Mesh-graph **Dijkstra geodesic distance + discrete heat-diffusion (Pinocchio 2D)** bone weighting.
  - **LBS** & **2D Dual-Quaternion Skinning (DQS)** (zero candy-wrapper collapse across `30°–165°` bends), vertex-level **FFD / Blendshapes**, **Spine 4.2 / Live2D `Attachment::Clipping`** animated polygon stencil masks, **Named Skins**, **Animation Events** (runtime stepping + loop wrap-around), and **Two-Color Tint (`dark` / `rgba2`)**!
- **Full Kinematics, Native Spine 4.2 Physics, Multi-Track Cross-Fading & Additive Layering**:
  - Spine 4.2 bone hierarchy with all 5 `InheritMode`s, **1-Bone & 2-Bone Analytic IK**, **Multi-Segment FABRIK IK** (verified `< 1e-4` error across 200 randomized stress trials), **Transform Constraints**, and arc-length **Cubic-Bézier Path Constraints**.
  - **True Pose-Level Cross-Fading (`set_animation_with_mix`)** with shortest-arc rotation + linear TRS/shear/color/FFD interpolation, plus **true Additive Track Layering (`MixBlend::Add`)**.
  - **Native Spine 4.2 `PhysicsConstraintData`** (all 14 parameters bidirectional in JSON & `.skel`) + **Verlet & Spring-Damper Secondary Physics** with **bone-attached `CollisionCapsule` body colliders** and **adaptive periodic warm-up convergence** (`< 0.35 px` loop seam).
- **Cross-Platform 5-Mode SIMD Compositor (ARM64 NEON + x86_64 SSE2) & Full-Stack Production Export**:
  - Bidirectional **Spine 4.2 JSON & compact binary `.skel` (`2.6×` smaller)** + `.atlas` + PNG (including Named Skins, Events, Two-Color Tint & Native 14-Field Physics; strictly schema-validated for Godot / Unity / Unreal / PixiJS / Bevy).
  - Multi-core CPU renderer with **ARM64 NEON + x86_64 SSE2 4-lane SIMD** for all 5 premultiplied W3C blend modes (`Normal`, `Additive`, `Multiply`, `Screen`, `Overlay`), analytical scanline span clipping, 2×2 SSAA, and multi-subframe `--motion-blur` hitting **433–1,045+ fps** (`512×512` 1×) and **71–194+ fps** (`512×512` 2× SSAA) on Apple M1!
  - Exports transparent **Sprite Sheets + JSON**, **zero-dep single-file interactive HTML5 Canvas previews (`--formats html`)** with play/pause, timeline scrubber, FPS toggle, background switcher & zoom, **60fps PNG sequences**, **APNG**, **Transparent GIF89a**, and **MP4 / WebM** (via `ffmpeg`).
- **AI-Native Closed Loop**:
  - Declarative **`.tendo` DSL v3** (~15 lines define skeleton, CDT slots, `clipping` masks, IK/FABRIK/Path, `physics` + `capsule` colliders, `blendshape`s & Bézier animations).
  - **`eval --autofix`** QA auditor & self-healer + **Slim 5-Tool MCP Server (`tendo mcp`)**.

---

## Quick Start

### Build
```bash
# Full binary (899 KB stripped: Auto-Rig, Spine JSON/.skel, 8/16-bit PSD, HTML5 preview, APNG, GIF, MP4, MCP, Bézier synth & showcases)
cargo build --release

# Ultra-compact pure-CPU lite binary (719 KB stripped)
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
# Zero-DSL automatic rigging from a layered PSD or PNG folder (infers bones, physics & idle animation!)
./target/release/tendo auto-rig character.psd --out ./character.tendo --name hero

# Evaluate & auto-heal defects
./target/release/tendo eval examples/samurai_bot.tendo --autofix --json

# Build Spine 4.2 JSON + binary .skel + Interactive HTML5 Preview + Motion-Blurred SpriteSheet + APNG + GIF + MP4
./target/release/tendo build examples/samurai_bot.tendo --out ./dist --motion-blur 3 \
  --formats spine,skel,sheet,html,apng,gif,mp4,contact,wireframe --autofix

# Directly render any external Spine 4.2 .json OR binary .skel + .atlas bundle (including single-file HTML5 inspector)
./target/release/tendo render-spine character.skel --atlas character.atlas --out ./preview \
  --formats contact,wireframe,html,apng --autofix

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
