//! Browser-ready zero-dependency WASM direct framebuffer runtime API (`WasmSession`).
//!
//! Compiles cleanly on `wasm32-unknown-unknown` (as well as native targets) with zero external
//! crates beyond `miniz_oxide`, enabling direct in-browser RGBA8 frame rendering, Live2D 2.5D
//! parameter updates (`set_param`), multi-track cross-fading (`set_animation`), and zero-copy
//! linear-memory framebuffer access.

use crate::animation::{
    AnimationState, ApplyParams, BoneMask, EventKeyframe, MixBlend, RigAsset, TrackEntry,
    blend_poses_masked,
};
use crate::atlas::TextureAtlas;
use crate::constraints::ConstraintRig;
use crate::eval::inspect_rig_with_atlas;
use crate::json::JsonValue;
use crate::math::{SmallMap, Vec2};
use crate::physics::PhysicsWorld;
use crate::renderer::{RenderConfig, render_frame};
use crate::skeleton::SkeletonPose;
use crate::spine_io::import_spine_json;
use crate::spine_skel::import_spine_skel;

/// Self-contained browser/WASM interactive animation & rendering session.
pub struct WasmSession {
    pub rig: RigAsset,
    pub atlas: TextureAtlas,
    pub state: AnimationState,
    pub pose: SkeletonPose,
    pub constraints: ConstraintRig,
    pub physics: PhysicsWorld,
    pub params: SmallMap<String, f32>,
    pub render_cfg: RenderConfig,
    framebuffer: Vec<u8>,
}

impl WasmSession {
    /// Construct a new session from an already-loaded `RigAsset` and `TextureAtlas`.
    pub fn from_rig(rig: RigAsset, atlas: TextureAtlas, width: u32, height: u32) -> Self {
        let w = width.max(1);
        let h = height.max(1);
        let mut state = AnimationState::default();
        if !rig.animations.is_empty() {
            state.set_track(TrackEntry::new(0, 0));
        }
        let pose = SkeletonPose::from_data(&rig.skeleton);
        let constraints = rig.constraints.clone();
        let physics = PhysicsWorld::new(rig.physics_chains.clone());
        let zoom = (w.min(h) as f32) / rig.skeleton.width.max(rig.skeleton.height).max(1.0);
        let render_cfg = RenderConfig {
            width: w,
            height: h,
            ssaa: 1,
            camera_center: Vec2::ZERO,
            zoom,
            background: [0, 0, 0, 0],
            ground_shadow: None,
        };
        let mut params = SmallMap::new();
        for p in &rig.skeleton.param_rig.params {
            params.insert(p.name.clone(), p.default);
        }
        Self {
            rig,
            atlas,
            state,
            pose,
            constraints,
            physics,
            params,
            render_cfg,
            framebuffer: vec![0u8; (w as usize) * (h as usize) * 4],
        }
    }

    /// Load a Spine 4.2 JSON + `.atlas` + PNG bundle completely in memory (zero filesystem I/O).
    pub fn from_spine_json(
        json_str: &str,
        atlas_str: &str,
        png_bytes: &[u8],
        width: u32,
        height: u32,
    ) -> Result<Self, String> {
        let rig = import_spine_json(json_str, "wasm_rig")?;
        let atlas = TextureAtlas::from_spine_atlas_memory(atlas_str, png_bytes)?;
        Ok(Self::from_rig(rig, atlas, width, height))
    }

    /// Load a compact Spine 4.2 binary `.skel` + `.atlas` + PNG bundle completely in memory.
    pub fn from_spine_skel(
        skel_bytes: &[u8],
        atlas_str: &str,
        png_bytes: &[u8],
        width: u32,
        height: u32,
    ) -> Result<Self, String> {
        let rig = import_spine_skel(skel_bytes, "wasm_rig")?;
        let atlas = TextureAtlas::from_spine_atlas_memory(atlas_str, png_bytes)?;
        Ok(Self::from_rig(rig, atlas, width, height))
    }

    /// Update viewport size, camera framing, and SSAA factor (`1` or `2`).
    pub fn set_viewport(&mut self, width: u32, height: u32, camera_center: Vec2, zoom: f32, ssaa: u32) {
        let w = width.max(1);
        let h = height.max(1);
        self.render_cfg.width = w;
        self.render_cfg.height = h;
        self.render_cfg.camera_center = camera_center;
        self.render_cfg.zoom = zoom.max(1e-3);
        self.render_cfg.ssaa = ssaa.clamp(1, 2);
        self.framebuffer.resize((w as usize) * (h as usize) * 4, 0);
    }

    /// Smoothly transition `track` to named animation `name` over `mix_duration` seconds.
    pub fn set_animation(&mut self, track: usize, name: &str, mix_duration: f32) -> bool {
        self.state
            .set_animation_with_mix(track, &self.rig.animations, name, mix_duration)
            .is_some()
    }

    /// Smoothly cross-fade `track` into `anim_name` over `mix_duration` seconds (shortest-arc).
    pub fn crossfade(&mut self, track: usize, anim_name: &str, mix_duration: f32) -> bool {
        self.set_animation(track, anim_name, mix_duration)
    }

    /// Restrict `track` to a hierarchical bone subtree rooted at `root_bone_name` (`None` clears mask).
    pub fn set_track_bone_mask(
        &mut self,
        track: usize,
        root_bone_name: Option<&str>,
    ) -> Result<(), String> {
        let mask_indices = match root_bone_name {
            Some(bn) => Some(BoneMask::from_subtree(&self.rig.skeleton, bn)?.indices()),
            None => None,
        };
        if let Some(tr) = self.state.tracks.iter_mut().find(|t| t.track_index == track) {
            tr.bone_mask = mask_indices;
        }
        Ok(())
    }

    /// Directly evaluate a shortest-arc blended pose between `from_anim` (`from_time`) and
    /// `to_anim` (`to_time`) at weight `alpha in [0, 1]` with optional subtree `mask_bone`,
    /// writing the result into `self.pose` (ready for `render_rgba_frame` / hitbox / point queries).
    pub fn eval_blended_pose(
        &mut self,
        from_anim: &str,
        to_anim: &str,
        from_time: f32,
        to_time: f32,
        alpha: f32,
        mask_bone: Option<&str>,
    ) -> Result<(), String> {
        let fi = self
            .rig
            .find_animation(from_anim)
            .ok_or_else(|| format!("unknown animation '{from_anim}'"))?;
        let ti = self
            .rig
            .find_animation(to_anim)
            .ok_or_else(|| format!("unknown animation '{to_anim}'"))?;
        let mask = match mask_bone {
            Some(bn) => Some(BoneMask::from_subtree(&self.rig.skeleton, bn)?),
            None => None,
        };
        let mut pa = SkeletonPose::from_data(&self.rig.skeleton);
        self.rig.animations[fi].apply(
            &self.rig.skeleton,
            &mut pa,
            None,
            ApplyParams {
                time: from_time,
                alpha: 1.0,
                blend: MixBlend::Replace,
                bone_mask: None,
            },
        );
        let mut pb = SkeletonPose::from_data(&self.rig.skeleton);
        self.rig.animations[ti].apply(
            &self.rig.skeleton,
            &mut pb,
            None,
            ApplyParams {
                time: to_time,
                alpha: 1.0,
                blend: MixBlend::Replace,
                bone_mask: None,
            },
        );
        self.pose = blend_poses_masked(&self.rig.skeleton, &pa, &pb, alpha, mask.as_ref());
        self.constraints.apply_all(&self.rig.skeleton, &mut self.pose);
        Ok(())
    }

    /// Set a Live2D 2.5D parameter value (e.g., `"ParamAngleX"`, `"ParamAngleY"`, `"ParamBreath"`).
    pub fn set_param(&mut self, name: &str, value: f32) {
        self.params.insert(name.to_string(), value);
    }

    /// Switch active Spine 4.2 named skin (`None` resets to `"default"`).
    pub fn set_skin(&mut self, skin: Option<&str>) {
        self.pose.set_skin(skin);
    }

    /// Advance animation timelines by `dt` seconds, evaluate 2.5D parameters, IK/constraints, and physics.
    /// Returns any Spine 4.2 `EventKeyframe`s triggered during this step.
    pub fn step(&mut self, dt: f32) -> Vec<EventKeyframe> {
        let mut fired = Vec::new();
        self.state
            .update_with_events(&self.rig.animations, dt.max(0.0), &mut fired);
        self.pose.set_to_setup_pose(&self.rig.skeleton);
        self.state.apply(
            &self.rig.skeleton,
            &self.rig.animations,
            &mut self.pose,
            Some(&mut self.constraints),
        );
        if !self.rig.skeleton.param_rig.is_empty() {
            self.rig
                .skeleton
                .evaluate_params(&mut self.pose, &self.params);
        }
        self.pose.update_world_transforms(&self.rig.skeleton);
        self.constraints.apply_all(&self.rig.skeleton, &mut self.pose);
        if dt > 0.0 && !self.physics.chains.is_empty() {
            self.physics.step(&self.rig.skeleton, &mut self.pose, dt);
        }
        fired
    }

    /// Render the current posed skeleton into the internal reusable RGBA8 framebuffer and
    /// return a zero-copy byte slice ready for HTML5 Canvas `ImageData` / WebGL texture upload.
    pub fn render_rgba_frame(&mut self) -> &[u8] {
        let img = render_frame(
            &self.rig.skeleton,
            &self.pose,
            &self.atlas,
            &self.render_cfg,
            Some(&self.constraints),
            None,
            None,
        );
        let expected = img.data.len();
        if self.framebuffer.len() != expected {
            self.framebuffer.resize(expected, 0);
        }
        self.framebuffer.copy_from_slice(&img.data);
        &self.framebuffer
    }

    #[inline]
    pub fn framebuffer(&self) -> &[u8] {
        &self.framebuffer
    }

    #[inline]
    pub fn width(&self) -> u32 {
        self.render_cfg.width
    }

    #[inline]
    pub fn height(&self) -> u32 {
        self.render_cfg.height
    }

    /// Return zero-render structural inspection telemetry JSON for the loaded rig & atlas.
    pub fn inspect_json(&self) -> String {
        inspect_rig_with_atlas(&self.rig, Some(&self.atlas))
            .to_json()
            .to_json_string(false)
    }

    /// Return live world-space evaluated `Attachment::BoundingBox` hitboxes/hurtboxes as JSON.
    pub fn world_hitboxes_json(&self) -> String {
        let items: Vec<JsonValue> = self
            .rig
            .skeleton
            .compute_world_hitboxes(&self.pose)
            .iter()
            .map(crate::animation::world_hitbox_to_json)
            .collect();
        JsonValue::Array(items).to_json_string(false)
    }

    /// Return live world-space evaluated `Attachment::Point` VFX/weapon sockets as JSON.
    pub fn world_points_json(&self) -> String {
        let items: Vec<JsonValue> = self
            .rig
            .skeleton
            .compute_world_points(&self.pose)
            .iter()
            .map(crate::animation::world_point_to_json)
            .collect();
        JsonValue::Array(items).to_json_string(false)
    }

    /// Run 2D mesh skinning QA audit (weight normalization, GPU max-influence limit,
    /// orphan vertices, OOB bones, degenerate triangles) and return compact JSON telemetry.
    pub fn audit_skinning_json(&self, max_influences: usize) -> String {
        tendo_audit_skinning_json(&self.rig, max_influences)
    }
}

/// Standalone lightweight skinning QA JSON serializer for WASM / JS runtimes.
pub fn tendo_audit_skinning_json(rig: &RigAsset, max_influences: usize) -> String {
    crate::skinning::audit_skinning_qa(rig, max_influences)
        .to_json()
        .to_json_string(false)
}

/// Optional zero-dep C-ABI exports compiled on `wasm32` targets for direct JS `WebAssembly.Instance` interop.
#[cfg(target_arch = "wasm32")]
pub mod ffi {
    use super::*;

    #[unsafe(no_mangle)]
    pub extern "C" fn tendo_wasm_alloc(len: usize) -> *mut u8 {
        let mut buf = Vec::<u8>::with_capacity(len);
        let ptr = buf.as_mut_ptr();
        std::mem::forget(buf);
        ptr
    }

    /// # Safety
    /// `ptr` must have been allocated by `tendo_wasm_alloc(len)`.
    #[unsafe(no_mangle)]
    pub unsafe extern "C" fn tendo_wasm_free(ptr: *mut u8, len: usize) {
        if !ptr.is_null() {
            let _ = unsafe { Vec::from_raw_parts(ptr, 0, len) };
        }
    }

    /// # Safety
    /// All input pointers must reference valid UTF-8 / binary slices of their respective lengths.
    #[unsafe(no_mangle)]
    pub unsafe extern "C" fn tendo_wasm_create_from_skel(
        skel_ptr: *const u8,
        skel_len: usize,
        atlas_ptr: *const u8,
        atlas_len: usize,
        png_ptr: *const u8,
        png_len: usize,
        width: u32,
        height: u32,
    ) -> *mut WasmSession {
        if skel_ptr.is_null() || atlas_ptr.is_null() || png_ptr.is_null() {
            return std::ptr::null_mut();
        }
        let skel = unsafe { std::slice::from_raw_parts(skel_ptr, skel_len) };
        let atlas_bytes = unsafe { std::slice::from_raw_parts(atlas_ptr, atlas_len) };
        let png = unsafe { std::slice::from_raw_parts(png_ptr, png_len) };
        let Ok(atlas_str) = std::str::from_utf8(atlas_bytes) else {
            return std::ptr::null_mut();
        };
        match WasmSession::from_spine_skel(skel, atlas_str, png, width, height) {
            Ok(session) => Box::into_raw(Box::new(session)),
            Err(_) => std::ptr::null_mut(),
        }
    }

    /// # Safety
    /// `handle` must be a valid pointer returned by `tendo_wasm_create_from_skel`.
    #[unsafe(no_mangle)]
    pub unsafe extern "C" fn tendo_wasm_set_param(
        handle: *mut WasmSession,
        name_ptr: *const u8,
        name_len: usize,
        value: f32,
    ) {
        if handle.is_null() || name_ptr.is_null() {
            return;
        }
        let session = unsafe { &mut *handle };
        let name_bytes = unsafe { std::slice::from_raw_parts(name_ptr, name_len) };
        if let Ok(name) = std::str::from_utf8(name_bytes) {
            session.set_param(name, value);
        }
    }

    /// # Safety
    /// `handle` must be a valid pointer returned by `tendo_wasm_create_from_skel`.
    #[unsafe(no_mangle)]
    pub unsafe extern "C" fn tendo_wasm_step_and_render(
        handle: *mut WasmSession,
        dt: f32,
    ) -> *const u8 {
        if handle.is_null() {
            return std::ptr::null();
        }
        let session = unsafe { &mut *handle };
        let _ = session.step(dt);
        session.render_rgba_frame().as_ptr()
    }

    /// # Safety
    /// `handle` must be a valid pointer returned by `tendo_wasm_create_from_skel`.
    #[unsafe(no_mangle)]
    pub unsafe extern "C" fn tendo_wasm_fb_len(handle: *const WasmSession) -> usize {
        if handle.is_null() {
            return 0;
        }
        unsafe { (*handle).framebuffer().len() }
    }

    /// # Safety
    /// `handle` must be a valid pointer returned by `tendo_wasm_create_from_skel`.
    #[unsafe(no_mangle)]
    pub unsafe extern "C" fn tendo_wasm_destroy(handle: *mut WasmSession) {
        if !handle.is_null() {
            let _ = unsafe { Box::from_raw(handle) };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::atlas::pack_atlas;
    use crate::image::{LayerImage, RgbaImage};
    use crate::math::Color;
    use crate::param_rig::ParamRig;
    use crate::skeleton::{Attachment, BoneData, RegionAttachment, SkeletonData, SlotData};
    use crate::spine_skel::export_spine_skel;

    #[test]
    fn wasm_session_loads_in_memory_steps_params_and_renders_rgba8() {
        let mut tex = RgbaImage::new(32, 32);
        tex.fill([80, 190, 250, 255]);
        let atlas = pack_atlas(
            "wasm_page.png",
            &[LayerImage {
                name: "head".into(),
                offset_x: 0,
                offset_y: 0,
                opacity: 1.0,
                visible: true,
                image: tex,
            }],
            2,
            false,
            false,
        )
        .expect("pack atlas");

        let mut skel = SkeletonData::new("wasm_hero");
        let root = skel.add_bone(BoneData::new("root", None));
        let body = skel.add_bone(BoneData::new("body", Some(root)));
        let head = skel.add_bone(BoneData::new("head", Some(body)));
        skel.add_slot(SlotData::new("head", head));
        skel.default_skin.insert(
            "head",
            Attachment::Region(RegionAttachment {
                name: "head".into(),
                region_name: "head".into(),
                x: 0.0,
                y: 0.0,
                rotation: 0.0,
                scale_x: 1.0,
                scale_y: 1.0,
                width: 32.0,
                height: 32.0,
                color: Color::WHITE,
            }),
        );
        skel.compute_bind_poses();

        let rig = RigAsset {
            skeleton: skel,
            constraints: ConstraintRig::default(),
            physics_chains: Vec::new(),
            animations: Vec::new(),
        };

        let skel_bytes = export_spine_skel(&rig);
        let atlas_txt = atlas.to_spine_atlas_text();
        let png_bytes = atlas.image.encode_png();

        let mut session =
            WasmSession::from_spine_skel(&skel_bytes, &atlas_txt, &png_bytes, 64, 64)
                .expect("init wasm session");
        session.rig.skeleton.param_rig =
            ParamRig::standard_live2d_preset("head", "body", &[], None);
        session.set_viewport(64, 64, Vec2::ZERO, 1.0, 1);

        session.step(1.0 / 60.0);
        let fb0 = session.render_rgba_frame().to_vec();
        assert_eq!(fb0.len(), 64 * 64 * 4);
        // Center pixel (32, 32) should be solid sky-blue
        let c0 = &fb0[(32 * 64 + 32) * 4..(32 * 64 + 32) * 4 + 4];
        assert_eq!(c0[3], 255);
        assert!(c0[2] > 200);

        // Drive ParamAngleX = 30.0 -> head shifts right by +10 px, framebuffer updates!
        session.set_param("ParamAngleX", 30.0);
        session.step(1.0 / 60.0);
        let fb1 = session.render_rgba_frame();
        assert_ne!(fb0.as_slice(), fb1);
    }

    #[test]
    fn wasm_session_queries_inspect_live_hitboxes_and_socket_points_json() {
        use crate::animation::{AnimationClip, Curve, Vec2Keyframe};
        use crate::json::parse_json;
        use crate::skeleton::{BoundingBoxAttachment, PointAttachment};

        let mut skel = SkeletonData::new("wasm_combat");
        let root = skel.add_bone(BoneData::new("root", None));
        let arm = skel.add_bone(BoneData::new("arm", Some(root)).with_pos(10.0, 0.0));
        skel.add_slot(SlotData::new("hurtbox", arm));
        skel.add_slot(SlotData::new("muzzle", arm));
        skel.default_skin.insert(
            "hurtbox",
            Attachment::BoundingBox(BoundingBoxAttachment {
                name: "hurtbox".into(),
                vertices: vec![
                    Vec2::new(-5.0, -5.0),
                    Vec2::new(5.0, -5.0),
                    Vec2::new(5.0, 5.0),
                    Vec2::new(-5.0, 5.0),
                ],
                weights: Vec::new(),
            }),
        );
        skel.default_skin.insert(
            "muzzle",
            Attachment::Point(PointAttachment::new("muzzle", 12.0, 0.0, 25.0)),
        );
        skel.compute_bind_poses();

        let mut clip = AnimationClip::new("thrust", 1.0, false);
        clip.add_translate(
            arm,
            vec![
                Vec2Keyframe::new(0.0, 0.0, 0.0, Curve::Linear),
                Vec2Keyframe::new(0.5, 20.0, 0.0, Curve::Linear),
            ],
        );
        let rig = RigAsset {
            skeleton: skel,
            constraints: ConstraintRig::default(),
            physics_chains: Vec::new(),
            animations: vec![clip],
        };
        let mut session = WasmSession::from_rig(rig, TextureAtlas::empty("empty.png"), 64, 64);

        let insp = parse_json(&session.inspect_json()).expect("parse inspect_json");
        assert_eq!(insp.get("bones").and_then(|v| v.as_i64()), Some(2));
        assert_eq!(insp.get("hitboxes").and_then(|v| v.as_i64()), Some(1));
        assert_eq!(insp.get("points").and_then(|v| v.as_i64()), Some(1));

        session.step(0.5);
        let hbs = parse_json(&session.world_hitboxes_json()).expect("parse hitboxes json");
        let hb0 = &hbs.as_array().expect("hb array")[0];
        let aabb = hb0.get("aabb").and_then(|v| v.as_array()).expect("aabb");
        // arm setup x=10 + translate 20 = 30 -> hitbox x in [25, 35]
        assert!((aabb[0].as_f64().unwrap() - 25.0).abs() < 1e-3);
        assert!((aabb[2].as_f64().unwrap() - 35.0).abs() < 1e-3);

        let pts = parse_json(&session.world_points_json()).expect("parse points json");
        let pt0 = &pts.as_array().expect("pt array")[0];
        // arm x=30 + point local x=12 -> world x=42, rotation=25
        assert!((pt0.get("x").and_then(|v| v.as_f64()).unwrap() - 42.0).abs() < 1e-3);
        assert!((pt0.get("rotation").and_then(|v| v.as_f64()).unwrap() - 25.0).abs() < 1e-3);
    }

    #[test]
    fn wasm_session_crossfade_and_eval_blended_pose_shortest_arc_and_mask() {
        use crate::animation::{AnimationClip, Curve, ScalarKeyframe};
        use crate::math::shortest_angle_delta_deg;
        use crate::skeleton::{BoneData, SkeletonData};

        let mut skel = SkeletonData::new("wasm_blend");
        let root = skel.add_bone(BoneData::new("root", None).with_length(10.0));
        let leg = skel.add_bone(BoneData::new("leg", Some(root)).with_length(20.0));
        let chest = skel.add_bone(BoneData::new("chest", Some(root)).with_length(18.0));
        let arm = skel.add_bone(BoneData::new("arm", Some(chest)).with_length(16.0));
        skel.compute_bind_poses();

        let mut run = AnimationClip::new("run", 1.0, true);
        run.add_rotate(leg, vec![ScalarKeyframe::new(0.0, -25.0, Curve::Linear)]);
        run.add_rotate(arm, vec![ScalarKeyframe::new(0.0, 170.0, Curve::Linear)]);

        let mut slash = AnimationClip::new("slash", 1.0, false);
        slash.add_rotate(leg, vec![ScalarKeyframe::new(0.0, 50.0, Curve::Linear)]);
        slash.add_rotate(arm, vec![ScalarKeyframe::new(0.0, -170.0, Curve::Linear)]);

        let rig = RigAsset {
            skeleton: skel,
            constraints: ConstraintRig::default(),
            physics_chains: Vec::new(),
            animations: vec![run, slash],
        };
        let mut session = WasmSession::from_rig(rig, TextureAtlas::empty("e.png"), 32, 32);

        // 1. Direct shortest-arc masked blend: arm crosses ±180°, leg stays strictly on `run` (-25°)!
        session
            .eval_blended_pose("run", "slash", 0.0, 0.0, 0.5, Some("chest"))
            .expect("eval_blended_pose");
        assert!((session.pose.bones[arm].rotation.abs() - 180.0).abs() < 1e-4);
        assert!(shortest_angle_delta_deg(session.pose.bones[leg].rotation, -25.0).abs() < 1e-5);

        // 2. Live crossfade + track bone mask stepping
        assert!(session.crossfade(0, "slash", 0.4));
        session.set_track_bone_mask(0, Some("chest")).expect("mask");
        session.step(0.2);
        assert!((session.pose.bones[arm].rotation.abs() - 180.0).abs() < 1e-3);
    }

    #[test]
    fn wasm_session_edge_cases_missing_anim_unknown_param_and_zero_dt() {
        use crate::skeleton::{BoneData, SkeletonData};
        let mut skel = SkeletonData::new("edge");
        skel.add_bone(BoneData::new("root", None));
        skel.compute_bind_poses();
        let rig = RigAsset {
            skeleton: skel,
            constraints: ConstraintRig::default(),
            physics_chains: Vec::new(),
            animations: Vec::new(),
        };
        let mut session = WasmSession::from_rig(rig, TextureAtlas::empty("e.png"), 16, 16);
        assert!(!session.crossfade(0, "nonexistent", 0.2));
        assert!(session.eval_blended_pose("a", "b", 0.0, 0.0, 0.5, None).is_err());
        assert!(session.set_track_bone_mask(0, Some("missing_bone")).is_err());
        session.set_param("CustomParam", 0.75);
        assert_eq!(session.params.get("CustomParam"), Some(&0.75));
        session.step(0.0);
        assert_eq!(session.render_rgba_frame().len(), 16 * 16 * 4);
    }

    #[test]
    fn wasm_session_audit_skinning_json_reports_clean_and_defective_meshes() {
        use crate::math::{Color, Vec2};
        use crate::skeleton::{Attachment, BoneData, BoneWeight, MeshAttachment, SkeletonData, SkinningMode, SlotData};

        let mut skel = SkeletonData::new("wasm_qa");
        let b0 = skel.add_bone(BoneData::new("root", None));
        skel.add_slot(SlotData::new("m", b0));
        skel.compute_bind_poses();
        skel.default_skin.insert(
            "m",
            Attachment::Mesh(MeshAttachment {
                name: "m".into(),
                region_name: "m".into(),
                width: 20.0,
                height: 20.0,
                vertices: vec![Vec2::ZERO, Vec2::new(10.0, 0.0), Vec2::new(0.0, 10.0)],
                uvs: vec![Vec2::ZERO, Vec2::new(1.0, 0.0), Vec2::new(0.0, 1.0)],
                triangles: vec![[0, 1, 2]],
                hull_len: 3,
                weights: vec![
                    vec![BoneWeight { bone_index: 9, bind_local: Vec2::ZERO, weight: 0.5 }],
                    vec![],
                    vec![BoneWeight { bone_index: 0, bind_local: Vec2::ZERO, weight: 1.0 }],
                ],
                skinning: SkinningMode::Lbs,
                blendshapes: Vec::new(),
                color: Color::WHITE,
            }),
        );
        let rig = RigAsset {
            skeleton: skel,
            constraints: ConstraintRig::default(),
            physics_chains: Vec::new(),
            animations: Vec::new(),
        };
        let mut session = WasmSession::from_rig(rig, TextureAtlas::empty("e.png"), 16, 16);
        let j_bad = session.audit_skinning_json(4);
        assert!(j_bad.contains("\"passed\":false"));
        assert!(j_bad.contains("\"oobBoneIndices\":1"));
        assert!(j_bad.contains("\"orphanVertices\":1"));

        crate::skinning::fix_mesh_weights(&mut session.rig, 4);
        let j_ok = session.audit_skinning_json(4);
        assert!(j_ok.contains("\"passed\":true"));
    }
}
