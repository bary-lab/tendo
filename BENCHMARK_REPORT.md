# Tendo v4.5.0 — Benchmark & Binary Footprint Report

> **Host Hardware**: Apple M1 (8 CPU cores, 16 GB RAM, macOS arm64 / NEON; cross-platform x86_64 SSE2 5-mode SIMD parity & `wasm32-unknown-unknown` verified)  
> **Toolchain**: `rustc 1.97.1`, `edition = "2024"`, sole external crate `miniz_oxide 0.8.9`  
> **Release Profile**: `opt-level = "z"`, `lto = "fat"`, `codegen-units = 1`, `panic = "abort"`, `strip = true`  
> **Date**: 2026-12-27

---

## 1. Single-Binary Footprint

| Build Tier | Cargo Command | Stripped Size | Target Budget | Margin |
| :--- | :--- | ---: | ---: | ---: |
| **`release-lite`** (Pure CPU Core: PNG + SVG Vector Layer Importer + Atlas + Zero-DSL Auto-Rig + Pure-Rust WAV Lip-Sync + Live2D `WarpDeformer` Lattice Cages & 2.5D Param Grid + WASM `WasmSession` API + Multi-Island CDT + DQS/LBS + Multi-Track Cross-Fade & Additive Layering + IK/FABRIK + Capsule Physics + ARM64 NEON & x86_64 SSE2 5-Mode Blend SIMD Renderer + Spine JSON/`.skel` w/ Named Skins, Events, Two-Color Tint & 14-Field Physics + Upgraded HTML5 Live2D/Spine Inspector w/ Bones/Mesh/Warp Overlays, Named Skins, Events & 2.5D Sliders + DSL v3 + Eval) | `cargo build --profile release-lite --no-default-features --features lite` | **800 KB** (`819,232 B`) | `<= 820 KB` | **2.4% under** |
| **`release`** (Full Stack: All above + 8/16-bit PSD Unpack/Pack + APNG + GIF89a + MP4/WebM + Slim 5-Tool MCP w/ Auto-Rig, SVG & WAV Lip-Sync + Bézier Illustration Engine + 3 HD Showcases) | `cargo build --release` | **980 KB** (`1,003,680 B`) | `<= 1.05 MB` | **8.8% under** |

> Zero Electron, zero JVM, zero Python runtime, zero external C/C++ shared libraries, and **0 production `.unwrap()/.expect()` across 100% of `src/**/*.rs`**.  
> Automated CI builds & tests on **Linux x86_64**, **macOS arm64**, and **Windows x86_64**; tagged releases automatically publish all 6 binaries + `SHA256SUMS.txt`.

---

## 2. Multi-Core 60fps Offline Rendering & Simulation Throughput (`512×512`, 120 Frames, 8 Cores)

Measured via `./target/release/tendo bench --frames 120 --size 512` using **cross-platform 4-lane SIMD (ARM64 NEON / x86_64 SSE2) across all 5 premultiplied W3C blend modes (`Normal`, `Additive`, `Multiply`, `Screen`, `Overlay`) + analytical scanline span clipping + shared `PremulAtlas` + 2×2 SIMD SSAA downsample**:

| Character Rig | Rig Complexity | `512×512` Render (SSAA 1×) | `512×512` Render (SSAA 2×) | Pose + IK + Physics | Spine 4.2 JSON vs `.skel` | `eval` Score |
| :--- | :--- | ---: | ---: | ---: | ---: | :---: |
| **Cyber Ronin** (`slash` / `guard_parry`) | 27 bones, 11 multi-island DQS CDT meshes, **1,056 tris**, 3× 2-Bone IK, 3× Hybrid Verlet+Spring + torso capsule | **1,217.1 fps** (`20.3×` 60fps) | **351.1 fps** (`5.9×` 60fps) | **103,617 poses/s** | `99.9 KB` -> **`38.2 KB`** (`2.6×` smaller) | **100 / 100** |
| **Aether Leviathan** (`fly` / `glide_surge`) | 24 bones, 8 multi-island DQS CDT meshes, **1,121 tris**, 4-bone FABRIK, 3× Verlet chains | **1,331.9 fps** (`22.2×` 60fps) | **397.9 fps** (`6.6×` 60fps) | **31,318 poses/s** | `96.1 KB` -> **`37.3 KB`** (`2.6×` smaller) | **100 / 100** |
| **Lumina Portrait** (`express` / `lipsync_aiueo`) | 21 bones, 16 HD Bézier layers + **2 animated `Clipping` masks + Live2D 2.5D `ParamRig`**, **2,052 tris**, independent iris bones, A/I/U/E/O FFD, 5× hair physics + face capsule | **597.9 fps** (`10.0×` 60fps) | **170.3 fps** (`2.8×` 60fps) | **68,831 poses/s** | `195.6 KB` -> **`74.4 KB`** (`2.6×` smaller) | **100 / 100** |

---

## 3. Texture Atlas Packing & Compression Efficiency

| Character | Source Layers (Raw RGBA) | Packed Atlas Size | MaxRects Fill Ratio | Atlas Raw RGBA | Atlas PNG Size | Compression vs Layered RGBA |
| :--- | ---: | :---: | ---: | ---: | ---: | ---: |
| **Cyber Ronin** | 11 layers (`440×440`, `8.32 MB`) | `500 × 512` | **64.7%** | `1,000.0 KB` | **106.4 KB** | **78.2×** |
| **Aether Leviathan** | 8 layers (`440×440`, `6.05 MB`) | `496 × 476` | **68.2%** | `922.2 KB` | **114.6 KB** | **52.8×** |
| **Lumina Portrait** | 16 HD layers (`640×640`, `25.0 MB`) | `1,012 × 508` | **82.1%** | `2,008.2 KB` | **211.6 KB** | **121.0×** |

---

## 4. Verification & Stress-Test Summary (`v4.5.0`)

- **Full Suite**: **76 / 76 passing** (`62` library unit tests + `5` E2E integration tests + `9` randomized mathematical stress & fuzz-hardening suites).
- **Lite Suite**: **62 / 62 passing** (`54` library unit tests + `8` stress & fuzz-hardening suites) in `< 0.4s`.
- **Zero-Unwrap Guarantee**: Static scan confirms **`0` production `.unwrap()/.expect()` calls across 100% of `src/**/*.rs`**.
- **WASM Target**: `RUSTFLAGS="-D warnings" cargo check --lib --target wasm32-unknown-unknown --no-default-features --features lite` passes with **0 warnings**.
- **Static Quality**: `RUSTFLAGS="-D warnings"` and `cargo clippy --all-targets -- -D clippy::needless_range_loop -D warnings` pass with **0 warnings** on both `full` and `lite` feature configurations.
