//! Automatic bone-heat / geodesic skinning weights, multi-bone LBS & 2D Dual-Quaternion
//! Skinning (DQS), and FFD / Blendshape vertex deformation.

use std::cmp::Ordering;
use std::collections::BinaryHeap;

use crate::math::{DualQuat2D, Vec2, point_segment_distance};
use crate::skeleton::{
    BoneWeight, ClippingAttachment, MeshAttachment, SkeletonData, SkeletonPose, SkinningMode,
};

/// Configuration for automatic geodesic + heat-diffusion bone weight binding.
#[derive(Debug, Clone)]
pub struct AutoBindConfig {
    /// Maximum bone influences kept per vertex (typically 4).
    pub max_influences: usize,
    /// Heat-diffusion smoothness iterations (higher = smoother joint transitions).
    pub diffusion_iters: usize,
    /// Distance falloff power for initial geodesic affinity.
    pub falloff_power: f32,
    /// Minimum weight threshold before pruning and re-normalizing.
    pub min_weight: f32,
}

impl Default for AutoBindConfig {
    fn default() -> Self {
        Self {
            max_influences: 4,
            diffusion_iters: 28,
            falloff_power: 2.5,
            min_weight: 0.01,
        }
    }
}

#[derive(Clone, Copy)]
struct HeapState {
    cost: f32,
    node: usize,
}

impl PartialEq for HeapState {
    fn eq(&self, other: &Self) -> bool {
        self.cost.to_bits() == other.cost.to_bits() && self.node == other.node
    }
}
impl Eq for HeapState {}

impl Ord for HeapState {
    fn cmp(&self, other: &Self) -> Ordering {
        other
            .cost
            .total_cmp(&self.cost)
            .then_with(|| self.node.cmp(&other.node))
    }
}
impl PartialOrd for HeapState {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

/// Build vertex adjacency list `(neighbor_idx, edge_length)` from mesh triangles.
fn build_mesh_graph(verts: &[Vec2], tris: &[[u32; 3]]) -> Vec<Vec<(usize, f32)>> {
    let n = verts.len();
    let mut adj: Vec<Vec<(usize, f32)>> = vec![Vec::new(); n];
    for &[a, b, c] in tris {
        let ia = a as usize;
        let ib = b as usize;
        let ic = c as usize;
        for &(u, v) in &[(ia, ib), (ib, ic), (ic, ia)] {
            let d = verts[u].distance(verts[v]).max(1e-4);
            if !adj[u].iter().any(|&(nb, _)| nb == v) {
                adj[u].push((v, d));
            }
            if !adj[v].iter().any(|&(nb, _)| nb == u) {
                adj[v].push((u, d));
            }
        }
    }
    adj
}

/// Multi-source Dijkstra geodesic distance over the mesh graph initialized with per-vertex seed distances.
fn geodesic_distances(adj: &[Vec<(usize, f32)>], seed_dists: &[f32]) -> Vec<f32> {
    let n = adj.len();
    let mut dist = seed_dists.to_vec();
    let mut heap = BinaryHeap::with_capacity(n);
    for (i, &d) in dist.iter().enumerate() {
        if d.is_finite() {
            heap.push(HeapState { cost: d, node: i });
        }
    }
    while let Some(HeapState { cost, node }) = heap.pop() {
        if cost > dist[node] + 1e-6 {
            continue;
        }
        for &(nb, w) in &adj[node] {
            let next = cost + w;
            if next + 1e-6 < dist[nb] {
                dist[nb] = next;
                heap.push(HeapState {
                    cost: next,
                    node: nb,
                });
            }
        }
    }
    dist
}

/// Automatically bind `mesh` vertices (assumed to be in skeleton world bind-pose coordinates)
/// to `bone_indices` using geodesic distance + discrete mesh heat diffusion (Pinocchio 2D).
pub fn auto_bind_weights(
    skel: &SkeletonData,
    mesh: &mut MeshAttachment,
    bone_indices: &[usize],
    cfg: &AutoBindConfig,
) {
    let v_count = mesh.vertices.len();
    let b_count = bone_indices.len();
    if v_count == 0 || b_count == 0 {
        return;
    }

    if b_count == 1 {
        bind_rigid_to_bone(skel, mesh, bone_indices[0]);
        return;
    }

    // Bone segments in bind world space
    let segments: Vec<(Vec2, Vec2)> = bone_indices
        .iter()
        .map(|&bi| {
            let bw = skel.bind_world[bi];
            let p0 = bw.translation();
            let len = skel.bones[bi].length.max(1.0);
            let p1 = bw.transform_point(Vec2::new(len, 0.0));
            (p0, p1)
        })
        .collect();

    let adj = build_mesh_graph(&mesh.vertices, &mesh.triangles);

    // Step 1: Compute Euclidean distance to each bone segment AND geodesic distance across mesh
    let mut euclid = vec![vec![0.0f32; v_count]; b_count];
    let mut min_euclid = vec![f32::INFINITY; v_count];
    let mut nearest_bone = vec![0usize; v_count];

    for vi in 0..v_count {
        let p = mesh.vertices[vi];
        for (k, &(a, b)) in segments.iter().enumerate() {
            let d = point_segment_distance(p, a, b);
            euclid[k][vi] = d;
            if d < min_euclid[vi] {
                min_euclid[vi] = d;
                nearest_bone[vi] = k;
            }
        }
    }

    // Seed geodesic propagation from vertices owned by each bone (nearest bone) so distance
    // strictly respects mesh topology and never jumps across concave gaps between limbs!
    let mut geo = vec![vec![f32::INFINITY; v_count]; b_count];
    for k in 0..b_count {
        let mut seeds = vec![f32::INFINITY; v_count];
        let mut any_seed = false;
        for vi in 0..v_count {
            if nearest_bone[vi] == k {
                seeds[vi] = euclid[k][vi];
                any_seed = true;
            }
        }
        if !any_seed {
            // Fallback: pick single closest vertex to bone k
            let mut best_v = 0;
            let mut best_d = f32::INFINITY;
            for (vi, &d) in euclid[k].iter().enumerate() {
                if d < best_d {
                    best_d = d;
                    best_v = vi;
                }
            }
            seeds[best_v] = best_d;
        }
        geo[k] = geodesic_distances(&adj, &seeds);
    }

    // Step 2: Initial inverse-geodesic affinity weights + discrete heat diffusion
    // Solve (-L + H) w_k = H * p_k via damped Jacobi iterations.
    let mut w_table = vec![vec![0.0f32; v_count]; b_count];
    let mut h_diag = vec![0.0f32; v_count];

    // Characteristic bone scale for well-conditioned heat conductivity
    let mean_edge: f32 = {
        let mut sum = 0.0f32;
        let mut cnt = 0usize;
        for nbs in &adj {
            for &(_, l) in nbs {
                sum += l;
                cnt += 1;
            }
        }
        if cnt > 0 { sum / cnt as f32 } else { 10.0 }
    };
    let eps = (mean_edge * 0.35).max(1.0);

    for vi in 0..v_count {
        let mut row_sum = 0.0f32;
        let mut best_g = f32::INFINITY;
        for k in 0..b_count {
            let g = if geo[k][vi].is_finite() {
                geo[k][vi]
            } else {
                euclid[k][vi] * 4.0
            };
            best_g = best_g.min(g);
            let aff = 1.0 / (g + eps).powf(cfg.falloff_power);
            w_table[k][vi] = aff;
            row_sum += aff;
        }
        if row_sum > 1e-12 {
            for row in &mut w_table {
                row[vi] /= row_sum;
            }
        } else {
            w_table[nearest_bone[vi]][vi] = 1.0;
        }
        // Stronger thermal anchor when vertex sits directly on a bone segment
        let norm_d = (best_g / mean_edge.max(1.0)).max(0.15);
        h_diag[vi] = 0.35 / (norm_d * norm_d);
    }

    let p_target = w_table.clone();

    // Heat diffusion passes on mesh graph
    let mut next_buf = vec![0.0f32; v_count];
    for _iter in 0..cfg.diffusion_iters {
        for k in 0..b_count {
            for vi in 0..v_count {
                let nbs = &adj[vi];
                if nbs.is_empty() {
                    next_buf[vi] = w_table[k][vi];
                    continue;
                }
                let mut lap_sum = 0.0f32;
                let mut w_sum = 0.0f32;
                for &(nb, len) in nbs {
                    let ew = 1.0 / len.max(1e-3);
                    lap_sum += ew * w_table[k][nb];
                    w_sum += ew;
                }
                let h = h_diag[vi] * w_sum;
                next_buf[vi] = (lap_sum + h * p_target[k][vi]) / (w_sum + h);
            }
            w_table[k].copy_from_slice(&next_buf);
        }
    }

    // Step 3: Prune to top-K influences per vertex, re-normalize strictly to sum == 1.0,
    // and precompute vertex bind coordinates in each influencing bone's local space.
    mesh.weights.clear();
    mesh.weights.reserve(v_count);
    let max_k = cfg.max_influences.max(1);

    for vi in 0..v_count {
        let p_world = mesh.vertices[vi];
        let mut pairs: Vec<(usize, f32)> = (0..b_count)
            .map(|k| (bone_indices[k], w_table[k][vi]))
            .filter(|&(_, w)| w >= cfg.min_weight)
            .collect();
        if pairs.is_empty() {
            pairs.push((bone_indices[nearest_bone[vi]], 1.0));
        }
        crate::math::compact_sort_stable_by(&mut pairs, |a, b| b.1.total_cmp(&a.1));
        pairs.truncate(max_k);

        let sum: f32 = pairs.iter().map(|&(_, w)| w).sum();
        let inv_sum = if sum > 1e-8 { 1.0 / sum } else { 1.0 };

        let mut influences = Vec::with_capacity(pairs.len());
        for (bi, w) in pairs {
            let bind_local = skel.inv_bind_world[bi].transform_point(p_world);
            influences.push(BoneWeight {
                bone_index: bi,
                bind_local,
                weight: w * inv_sum,
            });
        }
        mesh.weights.push(influences);
    }
}

/// Bind every vertex of a `ClippingAttachment` (assumed in bind world space) rigidly to `bone_idx`.
pub fn bind_clipping_to_bone(
    skel: &SkeletonData,
    clip: &mut ClippingAttachment,
    bone_idx: usize,
) {
    let inv = skel.inv_bind_world[bone_idx];
    clip.weights = clip
        .vertices
        .iter()
        .map(|&p| {
            vec![BoneWeight {
                bone_index: bone_idx,
                bind_local: inv.transform_point(p),
                weight: 1.0,
            }]
        })
        .collect();
}

/// Apply all `WarpDeformer` lattice cages targeting `slot_name` to world-space vertex slice `points`.
pub(crate) fn apply_warp_deformers(
    skel: &SkeletonData,
    pose: &SkeletonPose,
    slot_name: &str,
    points: &mut [Vec2],
) {
    for wd in &skel.warp_deformers {
        if !wd.targets.iter().any(|t| t == slot_name) {
            continue;
        }
        let offsets = pose
            .warp_offsets
            .get(&wd.name)
            .map(Vec::as_slice)
            .unwrap_or(&wd.rest_offsets);
        wd.deform_points_in_place(points, offsets);
    }
}

/// Deform a `ClippingAttachment`'s polygon vertices into world space for `pose`,
/// supporting FFD offsets, BlendShapes (e.g., blinking eye sclera mask), and skeletal weights.
pub fn deform_clipping_vertices(
    skel: &SkeletonData,
    pose: &SkeletonPose,
    slot_name: &str,
    slot_bone: usize,
    clip: &ClippingAttachment,
) -> Vec<Vec2> {
    let n = clip.vertices.len();
    if n < 3 {
        return Vec::new();
    }
    let mut morph_deltas = vec![Vec2::ZERO; n];
    let mut has_morph = false;

    if let Some(ffd) = pose
        .ffd_offsets
        .get(&(slot_name.to_string(), clip.name.clone()))
    {
        for (i, d) in ffd.iter().take(n).enumerate() {
            if d.length_sq() > 1e-10 {
                morph_deltas[i] += *d;
                has_morph = true;
            }
        }
    }
    for shape in &clip.blendshapes {
        let key = (
            slot_name.to_string(),
            clip.name.clone(),
            shape.name.clone(),
        );
        if let Some(&w) = pose.blendshape_weights.get(&key)
            && w.abs() > 1e-6
        {
            has_morph = true;
            for (i, &d) in shape.deltas.iter().take(n).enumerate() {
                morph_deltas[i] += d * w;
            }
        }
    }

    if clip.weights.len() != n {
        let m = pose.bones[slot_bone].world;
        let mut out: Vec<Vec2> = clip
            .vertices
            .iter()
            .enumerate()
            .map(|(i, &v)| m.transform_point(if has_morph { v + morph_deltas[i] } else { v }))
            .collect();
        apply_warp_deformers(skel, pose, slot_name, &mut out);
        return out;
    }

    let mut out = Vec::with_capacity(n);
    for (vi, &delta) in morph_deltas.iter().enumerate() {
        let mut acc = Vec2::ZERO;
        let mut wsum = 0.0f32;
        for bw in &clip.weights[vi] {
            let p_local = if has_morph {
                skel.inv_bind_world[bw.bone_index].transform_point(clip.vertices[vi] + delta)
            } else {
                bw.bind_local
            };
            acc += pose.bones[bw.bone_index].world.transform_point(p_local) * bw.weight;
            wsum += bw.weight;
        }
        if wsum > 1e-6 && (wsum - 1.0).abs() > 1e-4 {
            acc = acc * (1.0 / wsum);
        }
        out.push(acc);
    }
    apply_warp_deformers(skel, pose, slot_name, &mut out);
    out
}

/// Bind every vertex of `mesh` rigidly (weight 1.0) to a single bone.
pub fn bind_rigid_to_bone(skel: &SkeletonData, mesh: &mut MeshAttachment, bone_idx: usize) {
    let inv = skel.inv_bind_world[bone_idx];
    mesh.weights = mesh
        .vertices
        .iter()
        .map(|&p| {
            vec![BoneWeight {
                bone_index: bone_idx,
                bind_local: inv.transform_point(p),
                weight: 1.0,
            }]
        })
        .collect();
}

/// Smooth existing mesh weights along the mesh graph (used by `eval --autofix` to heal skinning tears).
pub fn smooth_mesh_weights(skel: &SkeletonData, mesh: &mut MeshAttachment, passes: usize) {
    if !mesh.is_weighted() || mesh.vertices.is_empty() {
        return;
    }
    let adj = build_mesh_graph(&mesh.vertices, &mesh.triangles);
    let n = mesh.vertices.len();

    for _ in 0..passes {
        let prev = mesh.weights.clone();
        for vi in 0..n {
            if adj[vi].is_empty() {
                continue;
            }
            let mut accum: Vec<(usize, f32)> = Vec::new();
            let add = |acc: &mut Vec<(usize, f32)>, bi: usize, w: f32| {
                if let Some(entry) = acc.iter_mut().find(|e| e.0 == bi) {
                    entry.1 += w;
                } else {
                    acc.push((bi, w));
                }
            };
            // Keep 55% self + 45% neighbor average
            for bw in &prev[vi] {
                add(&mut accum, bw.bone_index, bw.weight * 0.55);
            }
            let nb_factor = 0.45 / (adj[vi].len() as f32);
            for &(nb, _) in &adj[vi] {
                for bw in &prev[nb] {
                    add(&mut accum, bw.bone_index, bw.weight * nb_factor);
                }
            }
            crate::math::compact_sort_stable_by(&mut accum, |a, b| b.1.total_cmp(&a.1));
            accum.truncate(4);
            let sum: f32 = accum.iter().map(|&(_, w)| w).sum();
            let inv_sum = if sum > 1e-8 { 1.0 / sum } else { 1.0 };

            let p_world = mesh.vertices[vi];
            mesh.weights[vi] = accum
                .into_iter()
                .map(|(bi, w)| BoneWeight {
                    bone_index: bi,
                    bind_local: skel.inv_bind_world[bi].transform_point(p_world),
                    weight: w * inv_sum,
                })
                .collect();
        }
    }
}

/// Deform a `MeshAttachment`'s vertices into world space for the current `SkeletonPose`,
/// applying Blendshapes + FFD offsets + either LBS or 2D Dual-Quaternion Skinning (DQS).
pub fn deform_mesh_vertices(
    skel: &SkeletonData,
    pose: &SkeletonPose,
    slot_name: &str,
    slot_bone: usize,
    mesh: &MeshAttachment,
) -> Vec<Vec2> {
    let n = mesh.vertices.len();
    if n == 0 {
        return Vec::new();
    }

    // 1. Collect combined FFD + Blendshape displacements in bind space
    let mut morph_deltas = vec![Vec2::ZERO; n];
    let mut has_morph = false;

    if let Some(ffd) = pose
        .ffd_offsets
        .get(&(slot_name.to_string(), mesh.name.clone()))
    {
        for (i, d) in ffd.iter().take(n).enumerate() {
            if d.length_sq() > 1e-10 {
                morph_deltas[i] += *d;
                has_morph = true;
            }
        }
    }
    for shape in &mesh.blendshapes {
        let key = (
            slot_name.to_string(),
            mesh.name.clone(),
            shape.name.clone(),
        );
        if let Some(&w) = pose.blendshape_weights.get(&key)
            && w.abs() > 1e-6
        {
            has_morph = true;
            for (i, &d) in shape.deltas.iter().take(n).enumerate() {
                morph_deltas[i] += d * w;
            }
        }
    }

    // 2. Unweighted mesh: rigidly transformed by slot bone
    if !mesh.is_weighted() {
        let m = pose.bones[slot_bone].world;
        let mut out: Vec<Vec2> = mesh
            .vertices
            .iter()
            .enumerate()
            .map(|(i, &v)| m.transform_point(if has_morph { v + morph_deltas[i] } else { v }))
            .collect();
        apply_warp_deformers(skel, pose, slot_name, &mut out);
        return out;
    }

    // 3. Weighted mesh: LBS or 2D Dual-Quaternion Skinning (DQS)
    let mut out = Vec::with_capacity(n);
    match mesh.skinning {
        SkinningMode::Lbs => {
            for (vi, &delta) in morph_deltas.iter().enumerate() {
                let infs = &mesh.weights[vi];
                if infs.is_empty() {
                    let v = mesh.vertices[vi] + delta;
                    out.push(pose.bones[slot_bone].world.transform_point(v));
                    continue;
                }
                let mut pos = Vec2::ZERO;
                for bw in infs {
                    let local_p = if has_morph {
                        let world_m = mesh.vertices[vi] + delta;
                        skel.inv_bind_world[bw.bone_index].transform_point(world_m)
                    } else {
                        bw.bind_local
                    };
                    let wp = pose.bones[bw.bone_index].world.transform_point(local_p);
                    pos += wp * bw.weight;
                }
                out.push(pos);
            }
        }
        SkinningMode::Dqs => {
            // Precompute relative bone dual quaternions Delta_i = M_world_i * M_bind_inv_i
            // plus scale factors so non-uniform bone scaling still applies cleanly!
            let b_count = skel.bones.len();
            let mut bone_dqs = vec![DualQuat2D::IDENTITY; b_count];
            let mut bone_scales = vec![Vec2::ONE; b_count];
            let mut bone_non_rigid = vec![false; b_count];

            for bi in 0..b_count {
                let delta = pose.bones[bi].world * skel.inv_bind_world[bi];
                let sx = delta.world_scale_x();
                let sy = delta.world_scale_y();
                let det = delta.determinant();
                // Check if reflection or strong shear/non-uniform scaling is active
                let non_rigid = det < 0.0 || (sx - 1.0).abs() > 0.02 || (sy - 1.0).abs() > 0.02;
                bone_non_rigid[bi] = non_rigid;
                bone_scales[bi] = Vec2::new(sx, sy);
                bone_dqs[bi] = delta.to_dual_quat_2d();
            }

            let mut dq_buf: Vec<(DualQuat2D, f32)> = Vec::with_capacity(4);
            for (vi, &delta) in morph_deltas.iter().enumerate() {
                let infs = &mesh.weights[vi];
                let bind_v = if has_morph {
                    mesh.vertices[vi] + delta
                } else {
                    mesh.vertices[vi]
                };
                if infs.is_empty() {
                    out.push(pose.bones[slot_bone].world.transform_point(bind_v));
                    continue;
                }
                // Fast exact path for single bone or mirrored/scaled bone
                if infs.len() == 1 || infs.iter().any(|bw| bone_non_rigid[bw.bone_index]) {
                    let mut pos = Vec2::ZERO;
                    for bw in infs {
                        let local_p = if has_morph {
                            skel.inv_bind_world[bw.bone_index].transform_point(bind_v)
                        } else {
                            bw.bind_local
                        };
                        pos += pose.bones[bw.bone_index].world.transform_point(local_p) * bw.weight;
                    }
                    out.push(pos);
                    continue;
                }

                dq_buf.clear();
                for bw in infs {
                    dq_buf.push((bone_dqs[bw.bone_index], bw.weight));
                }
                let blended = DualQuat2D::blend(&dq_buf);
                out.push(blended.transform_point(bind_v));
            }
        }
    }
    apply_warp_deformers(skel, pose, slot_name, &mut out);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::image::RgbaImage;
    use crate::math::Color;
    use crate::mesh_gen::{MeshGenConfig, generate_mesh_from_image};
    use crate::skeleton::{BlendShape, BoneData};

    fn make_bar_mesh_and_two_bone_rig(skinning: SkinningMode) -> (SkeletonData, MeshAttachment) {
        // Horizontal 120x32 limb centered vertically at y=0, spanning x=[0..120]
        let mut img = RgbaImage::new(120, 32);
        for y in 4..28 {
            for x in 4..116 {
                img.set_pixel(x, y, [180, 140, 120, 255]);
            }
        }
        let generated = generate_mesh_from_image(
            &img,
            &MeshGenConfig {
                alpha_threshold: 10,
                dilate_px: 1,
                rdp_epsilon: 1.5,
                max_edge_len: 14.0,
                interior_spacing: 12.0,
            },
        );
        // Map image pixels into skeleton world coords: x in [0,120], y in [-16, +16]
        let verts: Vec<Vec2> = generated
            .vertices
            .iter()
            .map(|&p| Vec2::new(p.x, 16.0 - p.y))
            .collect();

        let mut skel = SkeletonData::new("limb");
        let b0 = skel.add_bone(BoneData::new("upper", None).with_length(60.0));
        let b1 = skel.add_bone(
            BoneData::new("lower", Some(b0))
                .with_pos(60.0, 0.0)
                .with_length(56.0),
        );
        skel.compute_bind_poses();

        let mut mesh = MeshAttachment {
            name: "limb_mesh".into(),
            region_name: "limb".into(),
            width: 120.0,
            height: 32.0,
            vertices: verts,
            uvs: generated.uvs,
            triangles: generated.triangles,
            hull_len: generated.hull_len,
            weights: Vec::new(),
            skinning,
            blendshapes: Vec::new(),
            color: Color::WHITE,
        };
        auto_bind_weights(&skel, &mut mesh, &[b0, b1], &AutoBindConfig::default());
        (skel, mesh)
    }

    #[test]
    fn heat_diffusion_weights_sum_to_one_and_bind_pose_is_exact() {
        for &mode in &[SkinningMode::Lbs, SkinningMode::Dqs] {
            let (skel, mesh) = make_bar_mesh_and_two_bone_rig(mode);
            for (vi, infs) in mesh.weights.iter().enumerate() {
                assert!(!infs.is_empty());
                let sum: f32 = infs.iter().map(|b| b.weight).sum();
                assert!((sum - 1.0).abs() < 1e-4, "vertex {vi} weight sum={sum}");
            }
            let mut pose = SkeletonPose::from_data(&skel);
            pose.update_world_transforms(&skel);
            let deformed = deform_mesh_vertices(&skel, &pose, "limb", 0, &mesh);
            for (a, b) in deformed.iter().zip(mesh.vertices.iter()) {
                assert!(
                    a.distance(*b) < 1e-3,
                    "rest pose drift {:?} vs {:?} ({mode:?})",
                    a,
                    b
                );
            }
        }
    }

    #[test]
    fn dqs_prevents_candy_wrapper_collapse_at_sharp_bend() {
        let (skel, mesh_lbs) = make_bar_mesh_and_two_bone_rig(SkinningMode::Lbs);
        let mut mesh_dqs = mesh_lbs.clone();
        mesh_dqs.skinning = SkinningMode::Dqs;

        // Bend elbow sharply by 145 degrees!
        let mut pose = SkeletonPose::from_data(&skel);
        pose.bones[1].rotation = 145.0;
        pose.update_world_transforms(&skel);

        let def_lbs = deform_mesh_vertices(&skel, &pose, "limb", 0, &mesh_lbs);
        let def_dqs = deform_mesh_vertices(&skel, &pose, "limb", 0, &mesh_dqs);

        // Measure radial distance from elbow joint (60, 0) for vertices right above the elbow
        let joint = Vec2::new(60.0, 0.0);
        let mut lbs_min_r = f32::INFINITY;
        let mut dqs_min_r = f32::INFINITY;
        for (i, &bv) in mesh_lbs.vertices.iter().enumerate() {
            if (bv.x - 60.0).abs() < 8.0 && bv.y.abs() > 8.0 {
                lbs_min_r = lbs_min_r.min(def_lbs[i].distance(joint));
                dqs_min_r = dqs_min_r.min(def_dqs[i].distance(joint));
            }
        }
        assert!(
            dqs_min_r > lbs_min_r * 1.4,
            "DQS should resist collapse vs LBS: dqs={dqs_min_r}, lbs={lbs_min_r}"
        );
    }

    #[test]
    fn blendshape_superposition_rides_on_bone_rotation() {
        let (skel, mut mesh) = make_bar_mesh_and_two_bone_rig(SkinningMode::Dqs);
        let n = mesh.vertices.len();
        mesh.blendshapes.push(BlendShape {
            name: "puff".into(),
            deltas: vec![Vec2::new(0.0, 4.0); n],
        });

        let mut pose = SkeletonPose::from_data(&skel);
        pose.bones[0].rotation = 90.0; // rotate entire limb 90 deg CCW
        pose.set_blendshape("limb", "limb_mesh", "puff", 1.0);
        pose.update_world_transforms(&skel);

        let def_puff = deform_mesh_vertices(&skel, &pose, "limb", 0, &mesh);
        pose.blendshape_weights.clear();
        let def_base = deform_mesh_vertices(&skel, &pose, "limb", 0, &mesh);

        // +Y morph delta rotated by +90° becomes -X displacement of length ~4.0!
        let delta0 = def_puff[0] - def_base[0];
        assert!(
            delta0.distance(Vec2::new(-4.0, 0.0)) < 1e-2,
            "delta0={delta0:?}"
        );
    }
}
