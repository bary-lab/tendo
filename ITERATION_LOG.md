# Tendo Iteration Log

Every release below is locally verified with `RUSTFLAGS="-D warnings" cargo test` and `cargo clippy --all-targets -- -D warnings`, tagged locally in Git.

---

## v0.1.0 — Project Initialization, Competitor Analysis & 2D Math Core
- Researched Spine 2D (v4.2 JSON & `.atlas`), Live2D Cubism, DragonBones, Rive, Blender Grease Pencil/Rigify, and Rust ecosystem (`rusty_spine`, `Inox2D`, `rusty_dragonbones`, `SkelForm`); documented findings in `COMPETITOR_ANALYSIS.md`.
- Selected unique uncollided project name **`tendo`** and initialized local Git repository.
- Configured `Cargo.toml` with single minimal pure-Rust dependency (`miniz_oxide`), `lite` / `full` feature gates, and `release` / `release-lite` (`opt-level = "z"`, `lto = "fat"`, `strip = true`, `panic = "abort"`).
- Implemented `src/math.rs`: `Vec2`, `Affine2D` (TRS+Shear), `DualQuat2D` (planar SE(2) dual quaternion blending preserving volume under 160° bends), `Aabb`, `Color`, cubic Bézier easing solver (Newton-Raphson + bisection), and `orient2d` / `incircle` geometric predicates.
- Tests: 4/4 passing, 0 warnings, clippy clean.
