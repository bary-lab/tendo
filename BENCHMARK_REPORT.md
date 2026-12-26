# Tendo v2.0.0 — Benchmark & Binary Footprint Report

> **Host Hardware**: Apple M1 (8 CPU cores, 16 GB RAM, macOS arm64)  
> **Toolchain**: `rustc 1.97.1`, `edition = "2024"`, sole crate dependency `miniz_oxide 0.8.9`  
> **Release Profile**: `opt-level = "z"`, `lto = "fat"`, `codegen-units = 1`, `panic = "abort"`, `strip = true`  
> **Date**: 2026-12-27

---

## 1. Single-Binary Footprint & Cold-Start Latency

| Build Tier | Cargo Command | Stripped Size | Target Budget | Margin | Cold Start (Min / Median) |
| :--- | :--- | ---: | ---: | ---: | ---: |
| **`release-lite`** (Pure CPU Core) | `cargo build --profile release-lite --no-default-features --features lite` | **655 KB** (`671,136 B`) | `<= 1.4 MB` | **53.2% under** | **4.13 ms / 5.75 ms** |
| **`release`** (Full Stack + MCP + Vector Synth + 3 Showcases) | `cargo build --release` | **720 KB** (`737,648 B`) | `<= 2.5 MB` | **71.2% under** | **3.99 ms / 4.93 ms** |

> Zero Electron, zero JVM, zero Python runtime, zero external C/C++ shared libraries.

---

## 2. Multi-Core 60fps Offline Rendering & Simulation Throughput (`512×512`, 120 Frames, 8 Cores)

Measured via `./target/release/tendo bench --frames 120 --size 512` after hot-path optimizations (shared pre-converted premultiplied `PremulAtlas` across threads + hoisted affine UV gradients `du/dx, dv/dx` in triangle rasterization):

| Character Rig | Rig Complexity | Pose + IK + Physics Throughput | `512×512` Render (SSAA 1×) | `512×512` Render (SSAA 2×) | Spine 4.2 Export + Validate | `eval` Score |
| :--- | :--- | ---: | ---: | ---: | ---: | :---: |
| **Cyber Ronin** (`slash`) | 24 bones, 10 DQS CDT meshes, **906 tris**, 3× 2-Bone IK, 2× Verlet chains | **198,977 poses/s** | **1,032.1 fps** (`17.2×` 60fps) | **319.7 fps** (`5.3×` 60fps) | **2.55 ms** (`60.1 KB`) | **100 / 100** |
| **Aether Leviathan** (`fly`) | 24 bones, 8 DQS CDT meshes, **987 tris**, 4-bone FABRIK, 3× Verlet chains | **63,980 poses/s** | **1,305.7 fps** (`21.8×` 60fps) | **404.4 fps** (`6.7×` 60fps) | **2.56 ms** (`59.9 KB`) | **100 / 100** |
| **Lumina Portrait** (`express`) | 19 bones, 12 dense Live2D CDT meshes, **1,813 tris**, 5× FFD BlendShapes, 5× Verlet/Spring chains | **132,007 poses/s** | **495.7 fps** (`8.3×` 60fps) | **149.7 fps** (`2.5×` 60fps) | **4.46 ms** (`109.2 KB`) | **100 / 100** |

### Key Takeaways
- Even at **2×2 SSAA supersampled anti-aliasing** (internal `1024×1024` floating-point premultiplied framebuffer downsampled to `512×512`), `tendo` renders **2.5× to 6.7× faster than 60fps real-time** on pure CPU — exporting a full 60-frame 1-second 60fps animation takes **150–400 ms**!
- At `512×512` SSAA 1×, `tendo` achieves **495–1,305 fps** — equivalent to rendering **8 to 21 animated characters simultaneously at 60fps** on CPU alone.
- Kinematics + secondary physics (`pose + IK + FABRIK + Verlet/Spring`) runs at **64k–199k poses/second** on a single thread.

---

## 3. Texture Atlas Packing & Compression Efficiency

All 3 characters were auto-trimmed, packed via MaxRects Best-Short-Side-Fit with `3px` extruded anti-bleed padding gutters, and encoded using adaptive Paeth/Sub PNG filtering:

| Character | Source Layers (Raw RGBA) | Packed Atlas Size | MaxRects Fill Ratio | Atlas Raw RGBA | Atlas PNG Size | Total Compression vs Layered RGBA |
| :--- | ---: | :---: | ---: | ---: | ---: | ---: |
| **Cyber Ronin** | 10 layers (`7.57 MB`) | `468 × 500` | **66.3%** | `914.1 KB` | **87.3 KB** | **86.7×** |
| **Aether Leviathan** | 8 layers (`6.05 MB`) | `512 × 508` | **56.9%** | `1,016.0 KB` | **96.0 KB** | **63.0×** |
| **Lumina Portrait** | 12 layers (`9.08 MB`) | `576 × 504` | **82.3%** | `1,134.0 KB` | **95.3 KB** | **95.2×** |

---

## 4. Full-Stack Export Artifacts Verified (`tendo showcase all --fps 60 --media`)

| Character | Spine 4.2 `.json` + `.atlas` + `.png` | Transparent Sprite Sheet (60fps) | Native APNG (60fps) | Transparent GIF89a | H.264 MP4 (`ffmpeg`) | Layered `.psd` |
| :--- | :--- | :--- | :--- | :--- | :--- | :--- |
| **Cyber Ronin** | `83 KB` / `604 B` / `87 KB` | `2.9 MB` + `6.7 KB` json | `3.1 MB` | `680 KB` | `111 KB` | `8.1 MB` |
| **Aether Leviathan** | `80 KB` / `516 B` / `96 KB` | `3.2 MB` + `7.5 KB` json | `3.4 MB` | `814 KB` | `102 KB` | `6.6 MB` |
| **Lumina Portrait** | `140 KB` / `720 B` / `95 KB` | `5.7 MB` + `11 KB` json | `6.2 MB` | `1.7 MB` | `101 KB` | `9.6 MB` |
