//! Built-in studio-grade original 2D character & creature showcases for visual QA,
//! benchmarks, and end-to-end demonstrations.

pub mod leviathan;
pub mod lumina;
pub mod ronin;

use crate::animation::RigAsset;
use crate::atlas::{TextureAtlas, pack_atlas};
use crate::image::LayerImage;
use crate::math::{Color, Vec2};
use crate::mesh_gen::{MeshGenConfig, generate_mesh_from_image};
use crate::skeleton::{Attachment, BlendMode, MeshAttachment, SkeletonData, SkinningMode, SlotData};
use crate::skinning::{AutoBindConfig, auto_bind_weights, bind_rigid_to_bone};

/// Helper: add a layered artwork piece to `skel` as an automatically CDT-meshed & skinned slot.
#[allow(clippy::too_many_arguments)]
pub fn attach_cdt_layer(
    skel: &mut SkeletonData,
    atlas: &TextureAtlas,
    layer: &LayerImage,
    canvas_w: f32,
    canvas_h: f32,
    slot_name: &str,
    slot_bone: usize,
    bind_bones: &[usize],
    skinning: SkinningMode,
    blend: BlendMode,
    spacing: f32,
) {
    let mut slot = SlotData::new(slot_name, slot_bone);
    slot.blend = blend;
    skel.add_slot(slot);

    let Some(region) = atlas.get_region(&layer.name) else {
        return;
    };
    let (trimmed, off_x, off_y) = layer.image.trim_transparent(2);
    let cfg = MeshGenConfig {
        alpha_threshold: 8,
        dilate_px: 2,
        rdp_epsilon: 1.4,
        max_edge_len: spacing,
        interior_spacing: spacing,
    };
    let generated = generate_mesh_from_image(&trimmed, &cfg);

    let cx = layer.offset_x as f32 + off_x as f32 + trimmed.width as f32 * 0.5 - canvas_w * 0.5;
    let cy = canvas_h * 0.5 - (layer.offset_y as f32 + off_y as f32 + trimmed.height as f32 * 0.5);

    let world_verts: Vec<Vec2> = generated
        .vertices
        .iter()
        .map(|&p| {
            Vec2::new(
                cx + (p.x - trimmed.width as f32 * 0.5),
                cy + (trimmed.height as f32 * 0.5 - p.y),
            )
        })
        .collect();

    let mut mesh = MeshAttachment {
        name: slot_name.to_string(),
        region_name: region.name.clone(),
        width: trimmed.width as f32,
        height: trimmed.height as f32,
        vertices: world_verts,
        uvs: generated.uvs,
        triangles: generated.triangles,
        hull_len: generated.hull_len,
        weights: Vec::new(),
        skinning,
        blendshapes: Vec::new(),
        color: Color::WHITE,
    };

    if bind_bones.len() <= 1 {
        let bi = bind_bones.first().copied().unwrap_or(slot_bone);
        bind_rigid_to_bone(skel, &mut mesh, bi);
    } else {
        auto_bind_weights(
            skel,
            &mut mesh,
            bind_bones,
            &AutoBindConfig {
                max_influences: 4,
                diffusion_iters: 36,
                falloff_power: 2.3,
                min_weight: 0.01,
            },
        );
    }

    skel.default_skin
        .insert(slot_name, Attachment::Mesh(mesh));
}

pub fn pack_showcase_atlas(name: &str, layers: &[LayerImage]) -> TextureAtlas {
    pack_atlas(format!("{name}.png"), layers, 3, true, false)
        .unwrap_or_else(|_| TextureAtlas::empty(format!("{name}.png")))
}

/// Container for a built showcase asset ready for rendering, eval, and export.
pub struct ShowcaseAsset {
    pub rig: RigAsset,
    pub atlas: TextureAtlas,
    pub layers: Vec<LayerImage>,
    pub default_camera_center: Vec2,
    pub default_zoom: f32,
    pub default_ground_shadow: Option<crate::renderer::GroundShadow>,
}
