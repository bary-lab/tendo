# Tendo v4.0.0 — Benchmark & Binary Footprint Report

> **Host Hardware**: Apple M1 (8 CPU cores, 16 GB RAM, macOS arm64 / NEON)  
> **Toolchain**: `rustc 1.97.1`, `edition = "2024"`, sole external crate `miniz_oxide 0.8.9`  
> **Release Profile**: `opt-level = "z"`, `lto = "fat"`, `codegen-units = 1`, `panic = "abort"`, `strip = true`  
> **Date**: 2026-12-27

---

## 1. Single-Binary Footprint & Cold-Start Latency

| Build Tier | Cargo Command | Stripped Size | Target Budget | Margin | Cold Start (Min / Median, 25 runs) |
| :--- | :--- | ---: | ---: | ---: | ---: |
| **`release-lite`** (Pure CPU Core: PNG + Atlas + Multi-Island CDT + DQS/LBS + IK/FABRIK + Capsule Physics + NEON Renderer + Spine JSON/`.skel` + DSL v3 + Eval) | `cargo build --profile release-lite --no-default-features --features lite` | **670 KB** (`686,256 B`) | `<= 1.4 MB` | **52.1% under** | **3.53 ms / 4.98 ms** |
| **`release`** (Full Stack: All above + PSD Unpack/Pack + APNG + GIF89a + MP4/WebM + Slim 5-Tool MCP + Bézier Illustration Engine + 3 HD Showcases) | `cargo build --release` | **834 KB** (`854,112 B`) | `<= 2.5 MB` | **66.6% under** | **3.91 ms / 5.22 ms** |

> Zero Electron, zero JVM, zero Python runtime, zero external C/C++ shared libraries.  
> Even after adding Spine 4.2 binary `.skel`, polygon Clipping masks, ARM64 NEON SIMD rasterization, multi-island CDT, and physics collision capsules, fine-grained feature gating shrank `release-lite` by 18 KB compared to `v3.0.0`!

---

## 2. Multi-Core 60fps Offline Rendering & Simulation Throughput (`512×512`, 120 Frames, 8 Cores)

Measured via `./target/release/tendo bench --frames 120 --size 512` using **ARM64 NEON SIMD (`vfmaq_n_f32` / `vaddq_f32`) + analytical scanline span clipping + shared `PremulAtlas` + 2×2 NEON SSAA downsample**:

| Character Rig | Rig Complexity | `512×512` Render (SSAA 1×) | `512×512` Render (SSAA 2×) | Speedup vs `v3.0.0` (1× / 2×) | Spine 4.2 JSON vs `.skel` | `eval` Score |
| :--- | :--- | ---: | ---: | :---: | ---: | :---: |
| **Cyber Ronin** (`slash` / `guard_parry`) | 27 bones, 11 multi-island DQS CDT meshes, **1,056 tris**, 3× 2-Bone IK, 3× Hybrid Verlet+Spring + torso capsule | **1,626.5 fps** (`27.1×` 60fps) | **424.9 fps** (`7.1×` 60fps) | **+63% / +58%** | `99.9 KB` -> **`38.2 KB`** (`2.6×` smaller) | **100 / 100** |
| **Aether Leviathan** (`fly` / `glide_surge`) | 24 bones, 8 multi-island DQS CDT meshes, **1,121 tris**, 4-bone FABRIK, 3× Verlet chains | **1,755.2 fps** (`29.3×` 60fps) | **438.3 fps** (`7.3×` 60fps) | **+58% / +24%** | `96.1 KB` -> **`37.3 KB`** (`2.6×` smaller) | **100 / 100** |
| **Lumina Portrait** (`express` / `lipsync_aiueo`) | 21 bones, 16 HD Bézier layers + **2 animated `Clipping` masks**, **2,052 tris**, independent iris bones, A/I/U/E/O FFD, 5× hair physics + face capsule | **690.1 fps** (`11.5×` 60fps) | **199.2 fps** (`3.3×` 60fps) | **+102% / +77%** | `195.6 KB` -> **`74.4 KB`** (`2.6×` smaller) | **100 / 100** |

### Key Takeaways
- At **2×2 SSAA supersampled anti-aliasing** (internal `1024×1024` premultiplied floating-point framebuffer + live stencil clipping downsampled to `512×512`), `tendo` renders **3.3× to 7.3× faster than 60fps real-time** on pure CPU.
- At `512×512` SSAA 1×, `tendo` achieves **690–1,755 fps** — equivalent to animating **11 to 29 simultaneous 2D skeletal characters at 60fps** on CPU alone.
- Kinematics + capsule-collided secondary physics runs at **32k–107k poses/second** on a single thread; Spine 4.2 export + strict schema round-trip validation finishes in **3.0–6.0 ms**.

---

## 3. Texture Atlas Packing & Compression Efficiency

All 3 characters were auto-trimmed, packed via MaxRects Best-Short-Side-Fit with `3px` extruded anti-bleed padding gutters, and encoded with adaptive Paeth/Sub PNG filtering:

| Character | Source Layers (Raw RGBA) | Packed Atlas Size | MaxRects Fill Ratio | Atlas Raw RGBA | Atlas PNG Size | Compression vs Layered RGBA |
| :--- | ---: | :---: | ---: | ---: | ---: | ---: |
| **Cyber Ronin** | 11 layers (`440×440`, `8.32 MB`) | `500 × 512` | **64.7%** | `1,000.0 KB` | **106.4 KB** | **78.2×** |
| **Aether Leviathan** | 8 layers (`440×440`, `6.05 MB`) | `496 × 476` | **68.2%** | `922.2 KB` | **114.6 KB** | **52.8×** |
| **Lumina Portrait** | 16 HD layers (`640×640`, `25.0 MB`) | `1,012 × 508` | **82.1%** | `2,008.2 KB` | **211.6 KB** | **121.0×** |

---

## 4. Verification & Stress-Test Summary (`v4.0.0`)

- **Full Suite**: **49 / 49 passing** (`38` library unit tests + `3` E2E integration tests + `8` randomized mathematical stress suites covering 120× 2-Bone IK `< 1e-4`, 80× 3–6 segment FABRIK `< 1e-4`, 40× concave & multi-island CDT zero-flip/zero-bridge checks, `30°–165°` DQS vs LBS volume invariants, 25× extreme physics+capsule collider trials, 40-sprite MaxRects packing, DSL v3, and Spine JSON/`.skel` parity).
- **Lite Suite**: **38 / 38 passing** in `< 0.3s`.
- **Static Quality**: `RUSTFLAGS="-D warnings"` and `cargo clippy --all-targets -- -D warnings` pass with **0 warnings** on both `full` and `lite` feature configurations.
