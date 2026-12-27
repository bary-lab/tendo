//! # Tendo
//!
//! Pure-Rust AI-native headless 2D skeletal mesh rigging, deformation, physics & animation engine.

pub mod animation;
pub mod atlas;
pub mod autorig;
pub mod constraints;
pub mod deformer;
pub mod dsl;
pub mod eval;
pub mod export;
pub mod image;
pub mod json;
pub mod lipsync;
pub mod math;
#[cfg(feature = "mcp")]
pub mod mcp;
pub mod mesh_gen;
pub mod param_rig;
pub mod physics;
#[cfg(feature = "psd")]
pub mod psd;
pub mod renderer;
#[cfg(feature = "vector-synth")]
pub mod showcase;
pub mod skeleton;
pub mod skinning;
pub mod spine_io;
pub mod spine_skel;
#[cfg(feature = "vector-synth")]
pub mod vector;
pub mod wasm_api;
