# Tendo v4.2.0 — Benchmark & Binary Footprint Report

> **Host Hardware**: Apple M1 (8 CPU cores, 16 GB RAM, macOS arm64 / NEON; cross-platform x86_64 SSE2 5-mode SIMD parity verified)  
> **Toolchain**: `rustc 1.97.1`, `edition = "2024"`, sole external crate `miniz_oxide 0.8.9`  
> **Release Profile**: `opt-level = "z"`, `lto = "fat"`, `codegen-units = 1`, `panic = "abort"`, `strip = true`  
> **Date**: 2026-12-27

---

## 1. Single-Binary Footprint

| Build Tier | Cargo Command | Stripped Size | Target Budget | Margin |
| :--- | :--- | ---: | ---: | ---: |
| **`release-lite`** (Pure CPU Core: PNG + Atlas + Zero-DSL Auto-Rig + Multi-Island CDT + DQS/LBS + Multi-Track Cross-Fade & Additive Layering + IK/FABRIK + Capsule Physics + ARM64 NEON & x86_64 SSE2 5-Mode Blend SIMD Renderer + Spine JSON/`.skel` w/ Named Skins, Events, Two-Color Tint & 14-Field Physics + HTML5 Preview + DSL v3 + Eval) | `cargo build --profile release-lite --no-default-features --features lite` | **719 KB** (`736,064 B`) | `<= 780 KB` | **7.8% under** |
| **`release`** (Full Stack: All above + 8/16-bit PSD Unpack/Pack + APNG + GIF89a + MP4/WebM + Slim 5-Tool MCP w/ Auto-Rig + Bézier Illustration Engine + 3 HD Showcases) | `cargo build --release` | **899 KB** (`920,480 B`) | `<= 990 KB` | **9.2% under** |

> Zero Electron, zero JVM, zero Python runtime, zero external C/C++ shared libraries.  
> Automated CI builds & tests on **Linux x86_64**, **macOS arm64**, and **Windows x86_64**; tagged releases automatically publish all 6 binaries + `SHA256SUMS.txt`.

---

## 2. Multi-Core 60fps Offline Rendering & Simulation Throughput (`512×512`, 120 Frames, 8 Cores)

Measured via `./target/release/tendo bench --frames 120 --size 512` using **cross-platform 4-lane SIMD (ARM64 NEON / x86_64 SSE2) across all 5 premultiplied W3C blend modes (`Normal`, `Additive`, `Multiply`, `Screen`, `Overlay`) + analytical scanline span clipping + shared `PremulAtlas` + 2×2 SIMD SSAA downsample**:

| Character Rig | Rig Complexity | `512×512` Render (SSAA 1×) | `512×512` Render (SSAA 2×) | Pose + IK + Physics | Spine 4.2 JSON vs `.skel` | `eval` Score |
| :--- | :--- | ---: | ---: | ---: | ---: | :---: |
| **Cyber Ronin** (`slash` / `guard_parry`) | 27 bones, 11 multi-island DQS CDT meshes, **1,056 tris**, 3× 2-Bone IK, 3× Hybrid Verlet+Spring + torso capsule | **1,044.6 fps** (`17.4×` 60fps) | **181.7 fps** (`3.0×` 60fps) | **99,046 poses/s** | `99.9 KB` -> **`38.2 KB`** (`2.6×` smaller) | **100 / 100** |
| **Aether Leviathan** (`fly` / `glide_surge`) | 24 bones, 8 multi-island DQS CDT meshes, **1,121 tris**, 4-bone FABRIK, 3× Verlet chains | **801.0 fps** (`13.4×` 60fps) | **193.7 fps** (`3.2×` 60fps) | **11,198 poses/s** | `96.1 KB` -> **`37.3 KB`** (`2.6×` smaller) | **100 / 100** |
| **Lumina Portrait** (`express` / `lipsync_aiueo`) | 21 bones, 16 HD Bézier layers + **2 animated `Clipping` masks**, **2,052 tris**, independent iris bones, A/I/U/E/O FFD, 5× hair physics + face capsule | **432.5 fps** (`7.2×` 60fps) | **70.7 fps** (`1.2×` 60fps) | **34,525 poses/s** | `195.6 KB` -> **`74.4 KB`** (`2.6×` smaller) | **100 / 100** |

### Key Takeaways
- Cross-platform 5-mode SIMD compositor parity: `blend_normal_simd`, `blend_additive_simd`, `blend_multiply_simd`, `blend_screen_simd`, `blend_overlay_simd`, `bilinear_blend4`, `avg4_simd`, and `tint_two_color_simd` all ship native fast-paths on **ARM64 NEON** and **x86_64 SSE2** (baseline SSE/SSE2 requiring zero `-C target-feature` flags), plus a portable scalar fallback verified on `wasm32-unknown-unknown`, all proven `< 1e-5` equivalent to scalar reference in unit tests.
- Zero-DSL `tendo auto-rig` inferred a 16-bone, 11-slot, 3-physics-chain rig + breathing idle animation from an 11-layer PSD and compiled Spine 4.2 JSON + 25 KB `.skel` + HTML5 preview end-to-end in `< 0.4s`.

---

## 3. Texture Atlas Packing & Compression Efficiency

| Character | Source Layers (Raw RGBA) | Packed Atlas Size | MaxRects Fill Ratio | Atlas Raw RGBA | Atlas PNG Size | Compression vs Layered RGBA |
| :--- | ---: | :---: | ---: | ---: | ---: | ---: |
| **Cyber Ronin** | 11 layers (`440×440`, `8.32 MB`) | `500 × 512` | **64.7%** | `1,000.0 KB` | **106.4 KB** | **78.2×** |
| **Aether Leviathan** | 8 layers (`440×440`, `6.05 MB`) | `496 × 476` | **68.2%** | `922.2 KB` | **114.6 KB** | **52.8×** |
| **Lumina Portrait** | 16 HD layers (`640×640`, `25.0 MB`) | `1,012 × 508` | **82.1%** | `2,008.2 KB` | **211.6 KB** | **121.0×** |

---

## 4. Verification & Stress-Test Summary (`v4.2.0`)

- **Full Suite**: **62 / 62 passing** (`50` library unit tests + `4` E2E integration tests + `8` randomized mathematical stress suites).
- **Lite Suite**: **48 / 48 passing** (`41` library unit tests + `7` stress suites) in `< 0.4s`.
- **Portable Fallback**: `cargo check --lib --target wasm32-unknown-unknown --no-default-features --features lite` passes with **0 warnings**.
- **Static Quality**: `RUSTFLAGS="-D warnings"` and `cargo clippy --all-targets -- -D clippy::needless_range_loop -D warnings` pass with **0 warnings** on both `full` and `lite` feature configurations.
