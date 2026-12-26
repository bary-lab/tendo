# Tendo Iteration Log

Every release below is locally verified with `RUSTFLAGS="-D warnings" cargo test` and `cargo clippy --all-targets -- -D warnings`, tagged locally in Git.

---

## v0.1.0 — Project Initialization, Competitor Analysis & 2D Math Core
- Researched Spine 2D (v4.2 JSON & `.atlas`), Live2D Cubism, DragonBones, Rive, Blender Grease Pencil/Rigify, and Rust ecosystem (`rusty_spine`, `Inox2D`, `rusty_dragonbones`, `SkelForm`); documented findings in `COMPETITOR_ANALYSIS.md`.
- Selected unique uncollided project name **`tendo`** and initialized local Git repository.
- Configured `Cargo.toml` with single minimal pure-Rust dependency (`miniz_oxide`), `lite` / `full` feature gates, and `release` / `release-lite` (`opt-level = "z"`, `lto = "fat"`, `strip = true`, `panic = "abort"`).
- Implemented `src/math.rs`: `Vec2`, `Affine2D` (TRS+Shear), `DualQuat2D` (planar SE(2) dual quaternion blending preserving volume under 160° bends), `Aabb`, `Color`, cubic Bézier easing solver (Newton-Raphson + bisection), and `orient2d` / `incircle` geometric predicates.
- Tests: 4/4 passing, 0 warnings, clippy clean.

## v0.2.0 — Hierarchical Skeleton, Spine 4.2 Transform Inheritance & Slots
- Implemented `src/skeleton.rs`: `BoneData`, `BonePose`, `InheritMode` (`Normal`, `OnlyTranslation`, `NoRotationOrReflection`, `NoScale`, `NoScaleOrReflection`), `SlotData`/`SlotPose`, `BlendMode` (`Normal`, `Additive`, `Multiply`, `Screen`), `Skin`, `RegionAttachment`, `MeshAttachment` (with `SkinningMode::Lbs` / `Dqs` & `BlendShape`), `PathAttachment`, and `SkeletonData`/`SkeletonPose`.
- Implemented bind-pose & inverse bind-pose precomputation (both `Affine2D` and `DualQuat2D`) and subtree world-transform propagation.
- Tests: 6/6 passing, 0 warnings, clippy clean.

## v0.3.0 — Kinematic Constraints: 2-Bone Analytic IK, FABRIK, Transform & Path
- Implemented `src/constraints.rs`:
  - 1-Bone & 2-Bone Analytic IK (`solve_ik_1bone`, `solve_ik_2bone`) with bend polarity, Spine-compatible exponential softness, compress/stretch, and convergence error `< 1e-4`.
  - Multi-segment FABRIK IK (`solve_fabrik`) with collinear singularity perturbation, optional joint angle limits, and `< 1e-4` error on 6-bone chains.
  - World & local `TransformConstraintData` (TRS+shear mixes and offsets).
  - Arc-length parameterized cubic Bézier `PathConstraintData` (`Fixed`/`Percent` position, `Length`/`Fixed`/`Percent` spacing, `Tangent`/`Chain`/`ChainScale` rotation).
  - Unified ordered `ConstraintRig::apply_all`.
- Tests: 9/9 passing, 0 warnings, clippy clean.
