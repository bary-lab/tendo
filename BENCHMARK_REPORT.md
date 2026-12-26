# Tendo v3.0.0 — Benchmark & Binary Footprint Report

> **Host Hardware**: Apple M1 (8 CPU cores, 16 GB RAM, macOS arm64)  
> **Toolchain**: `rustc 1.97.1`, `edition = "2024"`, sole crate dependency `miniz_oxide 0.8.9`  
> **Release Profile**: `opt-level = "z"`, `lto = "fat"`, `codegen-units = 1`, `panic = "abort"`, `strip = true`  
> **Date**: 2026-12-27

---

## 1. Single-Binary Footprint & Cold-Start Latency

| Build Tier | Cargo Command | Stripped Size | Target Budget | Margin | Cold Start (Min / Median) |
| :--- | :--- | ---: | ---: | ---: | ---: |
| **`release-lite`** (Pure CPU Core) | `cargo build --profile release-lite --no-default-features --features lite` | **688 KB** (`704,416 B`) | `<= 1.4 MB` | **50.9% under** | **4.42 ms / 5.31 ms** |
| **`release`** (Full Stack: Spine 4.2 Bidirectional I/O + PSD Unpack/Pack + DSL v2 + Slim 5-Tool MCP + Vector Synth + 3 Showcases) | `cargo build --release` | **753 KB** (`770,944 B`) | `<= 2.5 MB` | **69.9% under** | **3.75 ms / 5.58 ms** |

> Zero Electron, zero JVM, zero Python runtime, zero external C/C++ shared libraries.

---

## 2. Multi-Core 60fps Offline Rendering & Simulation Throughput (`512×512`, 120 Frames, 8 Cores)

Measured via `./target/release/tendo bench --frames 120 --size 512` using shared pre-converted premultiplied `PremulAtlas` across threads + hoisted affine UV scanline gradients:

| Character Rig | Rig Complexity | Pose + IK + Physics Throughput | `512×512` Render (SSAA 1×) | `512×512` Render (SSAA 2×) | Spine 4.2 Export + Validate | `eval` Score |
| :--- | :--- | ---: | ---: | ---: | ---: | :---: |
| **Cyber Ronin** (`guard_parry` / `slash`) | 27 bones, 11 DQS CDT meshes, **962 tris**, 3× 2-Bone IK, 3× Hybrid Verlet+Spring chains | **173,606 poses/s** | **995.7 fps** (`16.6×` 60fps) | **269.2 fps** (`4.5×` 60fps) | **3.01 ms** (`66.1 KB`) | **100 / 100** |
| **Aether Leviathan** (`fly` / `glide_surge`) | 24 bones, 8 DQS CDT meshes, **1,005 tris**, 4-bone FABRIK, 3× Verlet chains | **60,580 poses/s** | **1,110.1 fps** (`18.5×` 60fps) | **353.3 fps** (`5.9×` 60fps) | **3.15 ms** (`62.4 KB`) | **100 / 100** |
| **Lumina Portrait** (`express` / `lipsync_aiueo`) | 19 bones, 12 dense Live2D CDT meshes, **1,873 tris**, 10× FFD BlendShapes (gaze + A/I/U/E/O), 5× hair physics | **126,826 poses/s** | **341.2 fps** (`5.7×` 60fps) | **112.8 fps** (`1.9×` 60fps) | **5.64 ms** (`130.2 KB`) | **100 / 100** |

### Key Takeaways
- Even at **2×2 SSAA supersampled anti-aliasing** (internal `1024×1024` premultiplied floating-point framebuffer downsampled to `512×512`), `tendo` runs **1.9× to 5.9× faster than 60fps real-time** on pure CPU.
- At `512×512` SSAA 1×, `tendo` achieves **341–1,110 fps** — equivalent to rendering **5 to 18 animated characters simultaneously at 60fps** on CPU alone.
- Kinematics + secondary physics (`pose + IK + FABRIK + Verlet/Spring`) runs at **60k–173k poses/second** on a single core.

---

## 3. Texture Atlas Packing & Compression Efficiency

All 3 characters were auto-trimmed, packed via MaxRects Best-Short-Side-Fit with `3px` extruded anti-bleed padding gutters, and encoded with adaptive Paeth/Sub PNG filtering:

| Character | Source Layers (Raw RGBA) | Packed Atlas Size | MaxRects Fill Ratio | Atlas Raw RGBA | Atlas PNG Size | Compression vs Layered RGBA |
| :--- | ---: | :---: | ---: | ---: | ---: | ---: |
| **Cyber Ronin** | 11 layers (`8.32 MB`) | `468 × 500` | **69.5%** | `914.1 KB` | **91.3 KB** | **91.1×** |
| **Aether Leviathan** | 8 layers (`6.05 MB`) | `512 × 500` | **58.7%** | `1,000.0 KB` | **103.9 KB** | **58.2×** |
| **Lumina Portrait** | 12 layers (`9.08 MB`) | `576 × 504` | **82.3%** | `1,134.0 KB` | **95.3 KB** | **95.2×** |
