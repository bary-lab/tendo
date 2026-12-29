//! Automatic bone-heat / geodesic skinning weights, multi-bone LBS & 2D Dual-Quaternion
//! Skinning (DQS), and FFD / Blendshape vertex deformation.

use std::cmp::Ordering;
use std::collections::BinaryHeap;

use crate::animation::RigAsset;
use crate::json::JsonValue;
use crate::math::{Affine2D, DualQuat2D, Vec2, orient2d, point_segment_distance};
use crate::skeleton::{
    Attachment, BoneWeight, ClippingAttachment, MeshAttachment, RegionAttachment, SkeletonData,
    SkeletonPose, SkinningMode,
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

/// Configuration for smooth bone-segment capsule inverse-distance auto-skinning
/// (`w_i ∝ (d_i + epsilon)^(-falloff)`).
#[derive(Debug, Clone)]
pub struct CapsuleWeightConfig {
    /// Inverse-distance falloff exponent `p` (default `2.5`).
    pub falloff: f32,
    /// Distance regularization constant in pixels preventing zero-division (default `1.0`).
    pub epsilon: f32,
    /// Maximum bone influences retained per vertex (default `4`).
    pub max_influences: usize,
    /// Optional grid subdivision `(cols, rows)` applied when converting a `Region` or quad mesh.
    pub subdivide: Option<(usize, usize)>,
}

impl Default for CapsuleWeightConfig {
    fn default() -> Self {
        Self {
            falloff: 2.5,
            epsilon: 1.0,
            max_influences: 4,
            subdivide: None,
        }
    }
}

/// Summary telemetry returned by [`auto_weight_mesh`] and [`auto_weight_rig_slot`].
#[derive(Debug, Clone)]
pub struct AutoWeightReport {
    pub slot: String,
    pub attachment: String,
    pub converted_from_region: bool,
    pub vertex_count: usize,
    pub triangle_count: usize,
    pub hull_len: usize,
    pub bone_count: usize,
    pub max_influences: usize,
    pub avg_influences: f32,
}

impl AutoWeightReport {
    pub fn to_json(&self) -> JsonValue {
        { let mut __o = crate::json::JsonObj::new(); __o.str("slot", &self.slot); __o.str("attachment", &self.attachment); __o.bool("convertedFromRegion", self.converted_from_region); __o.int("vertices", self.vertex_count as i64); __o.int("triangles", self.triangle_count as i64); __o.int("hullLen", self.hull_len as i64); __o.int("bones", self.bone_count as i64); __o.int("maxInfluences", self.max_influences as i64); __o.num("avgInfluences", self.avg_influences); __o.finish() }
    }

    pub fn format_human(&self) -> String {
        format!(
            "slot={} verts={} tris={} hull={} bones={} avg_inf={:.2}",
            self.slot,
            self.vertex_count,
            self.triangle_count,
            self.hull_len,
            self.bone_count,
            self.avg_influences
        )
    }
}

/// Parse a grid subdivision spec such as `"4x8"`, `"4X8"`, or `"4,8"` into `(cols, rows)`.
pub fn parse_subdivide_spec(spec: &str) -> Result<(usize, usize), String> {
    let trimmed = spec.trim();
    let (a, b) = trimmed
        .split_once(['x', 'X', ','])
        .ok_or_else(|| format!("invalid subdivide spec '{spec}' (expected COLSxROWS, e.g. 4x8)"))?;
    let cols: usize = a
        .trim()
        .parse()
        .map_err(|_| format!("invalid subdivide cols in '{spec}'"))?;
    let rows: usize = b
        .trim()
        .parse()
        .map_err(|_| format!("invalid subdivide rows in '{spec}'"))?;
    if cols == 0 || rows == 0 || cols > 128 || rows > 128 {
        return Err(format!(
            "subdivide dimensions must be within 1..=128 (got {cols}x{rows})"
        ));
    }
    Ok((cols, rows))
}

/// Build perimeter-first regular grid `(vertices, uvs, triangles, hull_len)` from a corner sampler
/// `sample(u, v) -> (pos, uv)` where `u, v in [0, 1]`. Guarantees all triangles are strictly CCW
/// (`orient2d > 0`) and the first `hull_len = 2 * (cols + rows)` vertices trace the outer boundary.
fn build_subdivided_grid<F>(
    cols: usize,
    rows: usize,
    mut sample: F,
) -> (Vec<Vec2>, Vec<Vec2>, Vec<[u32; 3]>, usize)
where
    F: FnMut(f32, f32) -> (Vec2, Vec2),
{
    let cols = cols.max(1);
    let rows = rows.max(1);
    let total = (cols + 1) * (rows + 1);
    let hull_len = 2 * (cols + rows);
    let mut vertices = Vec::with_capacity(total);
    let mut uvs = Vec::with_capacity(total);
    let mut grid_idx = vec![0u32; total];
    let stride = cols + 1;

    let mut push_cell = |c: usize, r: usize| {
        let idx = vertices.len() as u32;
        let u = c as f32 / cols as f32;
        let v = r as f32 / rows as f32;
        let (pt, uv) = sample(u, v);
        vertices.push(pt);
        uvs.push(Vec2::new(uv.x.clamp(0.0, 1.0), uv.y.clamp(0.0, 1.0)));
        if let Some(slot) = grid_idx.get_mut(r * stride + c) {
            *slot = idx;
        }
    };

    // Perimeter first (top -> right -> bottom -> left) to match Spine 4.2 hull layout
    for c in 0..=cols {
        push_cell(c, 0);
    }
    for r in 1..=rows {
        push_cell(cols, r);
    }
    for c in (0..cols).rev() {
        push_cell(c, rows);
    }
    for r in (1..rows).rev() {
        push_cell(0, r);
    }
    // Interior vertices
    for r in 1..rows {
        for c in 1..cols {
            push_cell(c, r);
        }
    }

    // Check first cell winding to ensure strictly positive CCW orientation
    let flip = match (
        grid_idx.first().and_then(|&i| vertices.get(i as usize)),
        grid_idx.get(stride).and_then(|&i| vertices.get(i as usize)),
        grid_idx.get(stride + 1).and_then(|&i| vertices.get(i as usize)),
    ) {
        (Some(&tl), Some(&bl), Some(&br)) => orient2d(tl, bl, br) < 0.0,
        _ => false,
    };

    let mut triangles = Vec::with_capacity(cols * rows * 2);
    for r in 0..rows {
        for c in 0..cols {
            let tl = grid_idx.get(r * stride + c).copied().unwrap_or(0);
            let tr = grid_idx.get(r * stride + c + 1).copied().unwrap_or(0);
            let bl = grid_idx.get((r + 1) * stride + c).copied().unwrap_or(0);
            let br = grid_idx.get((r + 1) * stride + c + 1).copied().unwrap_or(0);
            if flip {
                triangles.push([tl, br, bl]);
                triangles.push([tl, tr, br]);
            } else {
                triangles.push([tl, bl, br]);
                triangles.push([tl, br, tr]);
            }
        }
    }

    (vertices, uvs, triangles, hull_len)
}

/// Subdivide a static [`RegionAttachment`] into a regular `cols × rows` triangulated deformable
/// [`MeshAttachment`] in slot-bone local space with exact `[0, 1]` UV mapping, perimeter-first
/// `hull_len = 2 * (cols + rows)`, and strictly CCW triangle winding.
pub fn subdivide_region_to_mesh(
    region: &RegionAttachment,
    cols: usize,
    rows: usize,
) -> MeshAttachment {
    let local = Affine2D::from_trs_shear(
        region.x,
        region.y,
        region.rotation,
        region.scale_x,
        region.scale_y,
        0.0,
        0.0,
    );
    let hw = region.width * 0.5;
    let hh = region.height * 0.5;
    let (vertices, uvs, triangles, hull_len) = build_subdivided_grid(cols, rows, |u, v| {
        let p = local.transform_point(Vec2::new(-hw + u * region.width, hh - v * region.height));
        (p, Vec2::new(u, v))
    });
    MeshAttachment {
        name: region.name.clone(),
        region_name: region.region_name.clone(),
        width: region.width,
        height: region.height,
        vertices,
        uvs,
        triangles,
        hull_len,
        weights: Vec::new(),
        skinning: SkinningMode::Dqs,
        blendshapes: Vec::new(),
        color: region.color,
    }
}

/// Subdivide a 4-vertex quad [`MeshAttachment`] via bilinear interpolation of its 4 UV corners
/// `(TL, TR, BR, BL)` into a regular `cols × rows` triangulated mesh.
pub fn subdivide_quad_mesh(mesh: &MeshAttachment, cols: usize, rows: usize) -> MeshAttachment {
    if mesh.vertices.len() != 4 || mesh.uvs.len() != 4 {
        return mesh.clone();
    }
    let targets = [
        Vec2::new(0.0, 0.0), // TL
        Vec2::new(1.0, 0.0), // TR
        Vec2::new(1.0, 1.0), // BR
        Vec2::new(0.0, 1.0), // BL
    ];
    let mut corners_p = [Vec2::ZERO; 4];
    let mut corners_uv = [Vec2::ZERO; 4];
    for ((target_uv, cp), cuv) in targets
        .iter()
        .zip(corners_p.iter_mut())
        .zip(corners_uv.iter_mut())
    {
        let mut best_d = f32::INFINITY;
        for (&pt, &uv) in mesh.vertices.iter().zip(mesh.uvs.iter()) {
            let d = uv.distance_sq(*target_uv);
            if d < best_d {
                best_d = d;
                *cp = pt;
                *cuv = uv;
            }
        }
    }
    let [p_tl, p_tr, p_br, p_bl] = corners_p;
    let [uv_tl, uv_tr, uv_br, uv_bl] = corners_uv;

    let (vertices, uvs, triangles, hull_len) = build_subdivided_grid(cols, rows, |u, v| {
        let top_p = p_tl.lerp(p_tr, u);
        let bot_p = p_bl.lerp(p_br, u);
        let top_uv = uv_tl.lerp(uv_tr, u);
        let bot_uv = uv_bl.lerp(uv_br, u);
        (top_p.lerp(bot_p, v), top_uv.lerp(bot_uv, v))
    });

    MeshAttachment {
        name: mesh.name.clone(),
        region_name: mesh.region_name.clone(),
        width: mesh.width,
        height: mesh.height,
        vertices,
        uvs,
        triangles,
        hull_len,
        weights: Vec::new(),
        skinning: mesh.skinning,
        blendshapes: Vec::new(),
        color: mesh.color,
    }
}

/// Automatically compute smooth world-space bone-segment capsule weights
/// (`w_i ∝ (d_i + eps)^(-falloff)`, top-K truncated and strictly normalized to `sum(w) == 1.0`)
/// and write Spine 4.2 `BoneWeight` local bind coordinates onto `mesh`.
///
/// If `mesh` is currently unweighted (`!mesh.is_weighted()`), its vertices are first transformed
/// from `slot_bone` local space into bind world space via `skel.bind_world[slot_bone]`.
pub fn auto_weight_mesh(
    skel: &SkeletonData,
    slot_bone: usize,
    mesh: &mut MeshAttachment,
    bone_indices: &[usize],
    cfg: &CapsuleWeightConfig,
) -> Result<AutoWeightReport, String> {
    auto_weight_mesh_inner(skel, slot_bone, mesh, bone_indices, cfg, mesh.is_weighted())
}

fn auto_weight_mesh_inner(
    skel: &SkeletonData,
    slot_bone: usize,
    mesh: &mut MeshAttachment,
    bone_indices: &[usize],
    cfg: &CapsuleWeightConfig,
    vertices_in_world: bool,
) -> Result<AutoWeightReport, String> {
    if bone_indices.is_empty() {
        return Err("auto_weight_mesh requires at least one candidate bone".into());
    }
    if mesh.vertices.is_empty() {
        return Err(format!("mesh '{}' has 0 vertices", mesh.name));
    }
    for &bi in bone_indices {
        if bi >= skel.bones.len() {
            return Err(format!("bone index {bi} out of bounds"));
        }
    }

    if !vertices_in_world {
        let slot_world = skel
            .bind_world
            .get(slot_bone)
            .copied()
            .unwrap_or(Affine2D::IDENTITY);
        for v in &mut mesh.vertices {
            *v = slot_world.transform_point(*v);
        }
    }

    let segments: Vec<(usize, Vec2, Vec2)> = bone_indices
        .iter()
        .filter_map(|&bi| {
            let bw = *skel.bind_world.get(bi)?;
            let bdata = skel.bones.get(bi)?;
            let start = bw.translation();
            let end = if bdata.length > 1e-3 {
                bw.transform_point(Vec2::new(bdata.length, 0.0))
            } else {
                start
            };
            Some((bi, start, end))
        })
        .collect();

    let falloff = cfg.falloff.max(0.1);
    let eps = cfg.epsilon.max(1e-3);
    let max_k = cfg.max_influences.clamp(1, 16);

    mesh.weights.clear();
    mesh.weights.reserve(mesh.vertices.len());
    let mut total_infs = 0usize;
    let mut max_seen_infs = 0usize;
    let mut pairs: Vec<(usize, f32)> = Vec::with_capacity(segments.len());

    for &p in &mesh.vertices {
        pairs.clear();
        for &(bi, a, b) in &segments {
            let d = point_segment_distance(p, a, b);
            let raw = 1.0 / (d + eps).powf(falloff);
            pairs.push((bi, raw));
        }
        crate::math::compact_sort_stable_by(&mut pairs, |a, b| b.1.total_cmp(&a.1));
        pairs.truncate(max_k);
        let peak = pairs.first().map(|x| x.1).unwrap_or(0.0);
        if peak > 0.0 && pairs.len() > 1 {
            let cutoff = peak * 1e-5;
            pairs.retain(|&(_, w)| w >= cutoff);
            if pairs.is_empty()
                && let Some(&first_bi) = bone_indices.first()
            {
                pairs.push((first_bi, 1.0));
            }
        }
        let sum: f32 = pairs.iter().map(|&(_, w)| w).sum();
        let inv_sum = if sum > 1e-12 { 1.0 / sum } else { 1.0 };

        let mut infs = Vec::with_capacity(pairs.len());
        for &(bi, w) in &pairs {
            let inv_bw = skel
                .inv_bind_world
                .get(bi)
                .copied()
                .unwrap_or(Affine2D::IDENTITY);
            infs.push(BoneWeight {
                bone_index: bi,
                bind_local: inv_bw.transform_point(p),
                weight: w * inv_sum,
            });
        }
        total_infs += infs.len();
        max_seen_infs = max_seen_infs.max(infs.len());
        mesh.weights.push(infs);
    }

    Ok(AutoWeightReport {
        slot: String::new(),
        attachment: mesh.name.clone(),
        converted_from_region: false,
        vertex_count: mesh.vertices.len(),
        triangle_count: mesh.triangles.len(),
        hull_len: mesh.hull_len,
        bone_count: segments.len(),
        max_influences: max_seen_infs,
        avg_influences: total_infs as f32 / mesh.vertices.len().max(1) as f32,
    })
}

/// One-shot production pipeline on a [`RigAsset`] slot: if the slot holds a static [`RegionAttachment`],
/// automatically subdivides it into a `cols × rows` (default `4 × 8`) triangulated mesh; if it holds a
/// 4-corner quad mesh and `cfg.subdivide` is specified, subdivides it as well; then computes smooth
/// capsule bone weights across `bone_names` and writes Spine 4.2 weighted vertices back into `rig`.
pub fn auto_weight_rig_slot(
    rig: &mut RigAsset,
    slot_name: &str,
    bone_names: &[&str],
    cfg: &CapsuleWeightConfig,
) -> Result<AutoWeightReport, String> {
    rig.skeleton.compute_bind_poses();
    let slot_data = rig
        .skeleton
        .slots
        .iter()
        .find(|s| s.name == slot_name)
        .ok_or_else(|| format!("slot '{slot_name}' not found in skeleton"))?;
    let slot_bone = slot_data.bone_index;
    let slot_default_att = slot_data.attachment.clone();

    let mut bone_indices = Vec::new();
    for &bname in bone_names {
        let trimmed = bname.trim();
        if trimmed.is_empty() {
            continue;
        }
        let bi = rig
            .skeleton
            .find_bone(trimmed)
            .ok_or_else(|| format!("bone '{trimmed}' not found in skeleton"))?;
        if !bone_indices.contains(&bi) {
            bone_indices.push(bi);
        }
    }
    if bone_indices.is_empty() {
        return Err("auto_weight requires at least one valid bone name".into());
    }

    let att_key = slot_default_att
        .filter(|an| rig.skeleton.default_skin.get(slot_name, an).is_some())
        .or_else(|| {
            rig.skeleton
                .default_skin
                .attachments
                .keys()
                .find(|(sn, _)| sn == slot_name)
                .map(|(_, an)| an.clone())
        })
        .ok_or_else(|| format!("slot '{slot_name}' has no attachment in default skin"))?;

    let existing = rig
        .skeleton
        .default_skin
        .get(slot_name, &att_key)
        .cloned()
        .ok_or_else(|| format!("attachment '{slot_name}/{att_key}' not found"))?;

    let (mut mesh, converted_from_region, verts_in_world) = match existing {
        Attachment::Region(r) => {
            let (cols, rows) = cfg.subdivide.unwrap_or((4, 8));
            (subdivide_region_to_mesh(&r, cols, rows), true, false)
        }
        Attachment::Mesh(m) => {
            let was_weighted = m.is_weighted();
            let sub = if let Some((cols, rows)) = cfg.subdivide
                && m.vertices.len() == 4
            {
                subdivide_quad_mesh(&m, cols, rows)
            } else {
                m
            };
            (sub, false, was_weighted)
        }
        _ => {
            return Err(format!(
                "slot '{slot_name}' attachment '{att_key}' is neither Region nor Mesh"
            ));
        }
    };

    let mut report = auto_weight_mesh_inner(
        &rig.skeleton,
        slot_bone,
        &mut mesh,
        &bone_indices,
        cfg,
        verts_in_world,
    )?;
    report.slot = slot_name.to_string();
    report.attachment = att_key.clone();
    report.converted_from_region = converted_from_region;

    rig.skeleton
        .default_skin
        .attachments
        .insert((slot_name.to_string(), att_key), Attachment::Mesh(mesh));
    Ok(report)
}

/// Tight conservative convex hull mesh traced from a transparent RGBA PNG to eliminate
/// wasted GPU transparent overdraw (fill-rate savings).
#[derive(Debug, Clone)]
pub struct TracedHullMesh {
    pub width: u32,
    pub height: u32,
    /// Spine Y-up local vertices centered at `(width/2, height/2)` in strict CCW order.
    pub vertices: Vec<Vec2>,
    /// Normalized `[0, 1]` UV coordinates corresponding 1:1 with `vertices`.
    pub uvs: Vec<Vec2>,
    /// Strict CCW fan triangle indices `(a, b, c)`.
    pub triangles: Vec<[u32; 3]>,
    pub hull_area: f32,
    pub rect_area: f32,
    /// Percentage of rectangle area saved vs a full quad: `100 * (1 - hull_area / rect_area)`.
    pub overdraw_savings_pct: f32,
}

impl TracedHullMesh {
    /// Convert this traced hull into a ready-to-bind Spine 4.2 [`MeshAttachment`].
    pub fn to_mesh_attachment(
        &self,
        name: impl Into<String>,
        region_name: impl Into<String>,
    ) -> MeshAttachment {
        MeshAttachment {
            name: name.into(),
            region_name: region_name.into(),
            width: self.width as f32,
            height: self.height as f32,
            vertices: self.vertices.clone(),
            uvs: self.uvs.clone(),
            triangles: self.triangles.clone(),
            hull_len: self.vertices.len(),
            weights: Vec::new(),
            skinning: SkinningMode::Lbs,
            blendshapes: Vec::new(),
            color: crate::math::Color::WHITE,
        }
    }

    /// Serialize this traced mesh as a Spine 4.2 `"type": "mesh"` attachment JSON object
    /// augmented with overdraw savings telemetry.
    pub fn to_spine_json(&self, name: &str) -> crate::json::JsonValue {
        use crate::json::JsonValue;
        let mut uvs = Vec::with_capacity(self.uvs.len() * 2);
        for uv in &self.uvs {
            uvs.push(JsonValue::num(uv.x));
            uvs.push(JsonValue::num(uv.y));
        }
        let mut verts = Vec::with_capacity(self.vertices.len() * 2);
        for v in &self.vertices {
            verts.push(JsonValue::num(v.x));
            verts.push(JsonValue::num(v.y));
        }
        let mut tris = Vec::with_capacity(self.triangles.len() * 3);
        for &[a, b, c] in &self.triangles {
            tris.push(JsonValue::int(a as i64));
            tris.push(JsonValue::int(b as i64));
            tris.push(JsonValue::int(c as i64));
        }
        { let mut __o = crate::json::JsonObj::new(); __o.str("name", name); __o.str("type", "mesh"); __o.int("width", self.width as i64); __o.int("height", self.height as i64); __o.int("vertexCount", self.vertices.len() as i64); __o.int("triangleCount", self.triangles.len() as i64); __o.int("hull", self.vertices.len() as i64); __o.num("hullArea", self.hull_area); __o.num("rectArea", self.rect_area); __o.num("overdrawSavingsPct", self.overdraw_savings_pct); __o.kv("uvs", JsonValue::Array(uvs)); __o.kv("triangles", JsonValue::Array(tris)); __o.kv("vertices", JsonValue::Array(verts)); __o.finish() }
    }

    pub fn format_human(&self) -> String {
        format!(
            "{}x{} verts={} tris={} overdraw_savings={:.1}% (area {:.0}/{:.0})",
            self.width,
            self.height,
            self.vertices.len(),
            self.triangles.len(),
            self.overdraw_savings_pct,
            self.hull_area,
            self.rect_area
        )
    }
}

fn line_intersect_2d(p1: Vec2, d1: Vec2, p2: Vec2, d2: Vec2) -> Option<Vec2> {
    let denom = d1.cross(d2);
    if denom.abs() < 1e-6 {
        return None;
    }
    let t = (p2 - p1).cross(d2) / denom;
    let q = p1 + d1 * t;
    if q.x.is_finite() && q.y.is_finite() {
        Some(q)
    } else {
        None
    }
}

/// Sutherland-Hodgman clip of a convex polygon against `[0, w] x [0, h]`.
fn clip_poly_to_rect(poly: &[Vec2], w: f32, h: f32) -> Vec<Vec2> {
    fn clip_axis(input: &[Vec2], is_x: bool, keep_ge: bool, bound: f32) -> Vec<Vec2> {
        let mut out = Vec::with_capacity(input.len() + 2);
        let n = input.len();
        for i in 0..n {
            let (Some(&a), Some(&b)) = (input.get(i), input.get((i + 1) % n)) else {
                continue;
            };
            let va = if is_x { a.x } else { a.y };
            let vb = if is_x { b.x } else { b.y };
            let ia = if keep_ge { va >= bound } else { va <= bound };
            let ib = if keep_ge { vb >= bound } else { vb <= bound };
            let isect = || {
                let d = vb - va;
                let t = if d.abs() > 1e-6 {
                    ((bound - va) / d).clamp(0.0, 1.0)
                } else {
                    0.0
                };
                if is_x {
                    Vec2::new(bound, a.y + (b.y - a.y) * t)
                } else {
                    Vec2::new(a.x + (b.x - a.x) * t, bound)
                }
            };
            if ia && ib {
                out.push(b);
            } else if ia {
                out.push(isect());
            } else if ib {
                out.push(isect());
                out.push(b);
            }
        }
        out
    }
    let s1 = clip_axis(poly, true, true, 0.0);
    let s2 = clip_axis(&s1, true, false, w);
    let s3 = clip_axis(&s2, false, true, 0.0);
    let mut s4 = clip_axis(&s3, false, false, h);
    s4.dedup_by(|a, b| a.distance(*b) < 1e-4);
    if s4.len() >= 2
        && let (Some(&f), Some(&l)) = (s4.first(), s4.last())
        && f.distance(l) < 1e-4
    {
        s4.pop();
    }
    s4
}

fn polygon_area_unsigned(poly: &[Vec2]) -> f32 {
    let n = poly.len();
    if n < 3 {
        return 0.0;
    }
    let mut sum = 0.0f32;
    for i in 0..n {
        if let (Some(&a), Some(&b)) = (poly.get(i), poly.get((i + 1) % n)) {
            sum += a.cross(b);
        }
    }
    sum.abs() * 0.5
}

/// Trace a tight, strictly conservative convex polygon mesh around all pixels with
/// `alpha >= alpha_threshold` in `img`, expanding outward by `padding_px` (clamped to image
/// bounds so UVs stay strictly in `[0, 1]`) and simplifying conservatively down to `<= max_verts`
/// vertices so **100% of opaque pixels remain strictly enclosed** with zero clipping loss.
pub fn trace_alpha_hull_mesh(
    img: &crate::image::RgbaImage,
    alpha_threshold: u8,
    padding_px: f32,
    max_verts: usize,
) -> Result<TracedHullMesh, String> {
    let w = img.width as usize;
    let h = img.height as usize;
    if w == 0 || h == 0 || img.data.len() < w * h * 4 {
        return Err("cannot trace alpha hull on empty image".into());
    }
    let thr = alpha_threshold.max(1);
    let wf = img.width as f32;
    let hf = img.height as f32;
    let pad = padding_px.max(0.0);
    let limit = max_verts.max(3);

    // 1. Collect per-row leftmost & rightmost opaque pixel square corners (exact O(W*H))
    let mut candidates: Vec<Vec2> = Vec::with_capacity(h * 4);
    let mut min_x = wf;
    let mut min_y = hf;
    let mut max_x = 0.0f32;
    let mut max_y = 0.0f32;

    for y in 0..h {
        let row_base = y * w * 4;
        let mut left = None;
        let mut right = 0usize;
        for x in 0..w {
            let a = img.data.get(row_base + x * 4 + 3).copied().unwrap_or(0);
            if a >= thr {
                if left.is_none() {
                    left = Some(x);
                }
                right = x;
            }
        }
        if let Some(lx) = left {
            let x0 = lx as f32;
            let x1 = (right + 1) as f32;
            let y0 = y as f32;
            let y1 = (y + 1) as f32;
            min_x = min_x.min(x0);
            min_y = min_y.min(y0);
            max_x = max_x.max(x1);
            max_y = max_y.max(y1);
            candidates.push(Vec2::new(x0, y0));
            candidates.push(Vec2::new(x0, y1));
            candidates.push(Vec2::new(x1, y0));
            candidates.push(Vec2::new(x1, y1));
        }
    }
    if candidates.is_empty() {
        return Err(format!(
            "image contains no pixels with alpha >= {thr}"
        ));
    }

    // 2. Andrew's Monotone Chain convex hull (CCW in image coordinates)
    let mut hull = crate::mesh_gen::convex_hull_ccw(&candidates);
    if hull.len() < 3 {
        return Err("degenerate alpha hull (< 3 vertices)".into());
    }

    // 3. Outward half-plane offset by `padding_px`, then clip to [0, wf] x [0, hf]
    if pad > 1e-4 {
        let n = hull.len();
        let mut lines: Vec<(Vec2, Vec2)> = Vec::with_capacity(n);
        for i in 0..n {
            if let (Some(&a), Some(&b)) = (hull.get(i), hull.get((i + 1) % n)) {
                let e = b - a;
                let len = e.length();
                if len > 1e-6 {
                    let dir = e / len;
                    let outward = Vec2::new(dir.y, -dir.x);
                    lines.push((a + outward * pad, dir));
                }
            }
        }
        if lines.len() >= 3 {
            let mut offset_pts = Vec::with_capacity(lines.len());
            let m = lines.len();
            for i in 0..m {
                let (p0, d0) = lines[(i + m - 1) % m];
                let (p1, d1) = lines[i];
                if let Some(q) = line_intersect_2d(p0, d0, p1, d1) {
                    offset_pts.push(q);
                } else {
                    offset_pts.push(p1);
                }
            }
            let clipped = clip_poly_to_rect(&offset_pts, wf, hf);
            if clipped.len() >= 3 {
                hull = clipped;
            }
        }
    }

    // 4. Conservative outer simplification: collapse edge with minimum outward triangle area
    //    whose extended-neighbor intersection stays strictly inside [0, wf] x [0, hf].
    while hull.len() > limit {
        let n = hull.len();
        let mut best: Option<(usize, f32, Vec2)> = None;
        for i in 0..n {
            let (Some(&p_prev), Some(&p0), Some(&p1), Some(&p_next)) = (
                hull.get((i + n - 1) % n),
                hull.get(i),
                hull.get((i + 1) % n),
                hull.get((i + 2) % n),
            ) else {
                continue;
            };
            let d_prev = p0 - p_prev;
            let d_next = p_next - p1;
            // Edges converge outward iff d_prev.cross(d_next) > 0 for CCW polygon
            if d_prev.cross(d_next) <= 1e-5 {
                continue;
            }
            if let Some(q) = line_intersect_2d(p_prev, d_prev, p1, d_next)
                && q.x >= -1e-3
                && q.x <= wf + 1e-3
                && q.y >= -1e-3
                && q.y <= hf + 1e-3
            {
                let q_clamped = Vec2::new(q.x.clamp(0.0, wf), q.y.clamp(0.0, hf));
                // Verify q lies on the outward side of edge (p0 -> p1)
                if (p1 - p0).cross(q_clamped - p0) < -1e-5 {
                    let added_area = (p1 - p0).cross(q_clamped - p0).abs() * 0.5;
                    if best.is_none_or(|(_, ba, _)| added_area < ba) {
                        best = Some((i, added_area, q_clamped));
                    }
                }
            }
        }
        if let Some((idx, _, q)) = best {
            let next_idx = (idx + 1) % n;
            if let Some(slot) = hull.get_mut(idx) {
                *slot = q;
            }
            hull.remove(next_idx);
        } else {
            // Fallback when canvas boundaries prevent in-bounds outward merges:
            // use tight padded AABB (4 vertices, 100% conservative) if it reduces vertex count.
            if limit >= 4 && hull.len() > 4 {
                let ax0 = (min_x - pad).clamp(0.0, wf);
                let ay0 = (min_y - pad).clamp(0.0, hf);
                let ax1 = (max_x + pad).clamp(0.0, wf);
                let ay1 = (max_y + pad).clamp(0.0, hf);
                hull = vec![
                    Vec2::new(ax0, ay0),
                    Vec2::new(ax1, ay0),
                    Vec2::new(ax1, ay1),
                    Vec2::new(ax0, ay1),
                ];
            }
            break;
        }
    }

    // 5. Convert image Y-down CCW -> Spine Y-up CCW by reversing vertex order
    let hull_area = polygon_area_unsigned(&hull);
    let rect_area = (wf * hf).max(1.0);
    let overdraw_savings_pct = (100.0 * (1.0 - hull_area / rect_area)).clamp(0.0, 100.0);

    let mut vertices = Vec::with_capacity(hull.len());
    let mut uvs = Vec::with_capacity(hull.len());
    for &p in hull.iter().rev() {
        vertices.push(Vec2::new(p.x - wf * 0.5, hf * 0.5 - p.y));
        uvs.push(Vec2::new((p.x / wf).clamp(0.0, 1.0), (p.y / hf).clamp(0.0, 1.0)));
    }
    let mut triangles = Vec::with_capacity(vertices.len().saturating_sub(2));
    for i in 1..vertices.len().saturating_sub(1) {
        triangles.push([0, i as u32, (i + 1) as u32]);
    }

    Ok(TracedHullMesh {
        width: img.width,
        height: img.height,
        vertices,
        uvs,
        triangles,
        hull_area,
        rect_area,
        overdraw_savings_pct,
    })
}

/// Configuration for rig-wide `RegionAttachment` → tight overdraw-cutting `MeshAttachment` optimization.
#[derive(Debug, Clone, Copy)]
pub struct TightMeshConfig {
    pub alpha_threshold: u8,
    pub padding_px: f32,
    pub max_verts: usize,
    /// Minimum overdraw area savings percentage (`0..100`) required to upgrade a region to a mesh.
    pub min_savings_pct: f32,
}

impl Default for TightMeshConfig {
    fn default() -> Self {
        Self {
            alpha_threshold: 10,
            padding_px: 2.0,
            max_verts: 10,
            min_savings_pct: 10.0,
        }
    }
}

/// Summary telemetry emitted by [`optimize_rig_tight_meshes`] / `tendo tight-mesh`.
#[derive(Debug, Clone, Default)]
pub struct TightMeshReport {
    pub scanned_regions: usize,
    pub converted_regions: usize,
    pub skipped_regions: usize,
    pub total_overdraw_savings_pct: f32,
    pub added_triangles: usize,
}

impl TightMeshReport {
    pub fn to_json(&self) -> crate::json::JsonValue {
        { let mut __o = crate::json::JsonObj::new(); __o.int("scannedRegions", self.scanned_regions as i64); __o.int("convertedRegions", self.converted_regions as i64); __o.int("skippedRegions", self.skipped_regions as i64); __o.num("totalOverdrawSavingsPct", self.total_overdraw_savings_pct); __o.int("addedTriangles", self.added_triangles as i64); __o.finish() }
    }

    pub fn format_human(&self) -> String {
        format!(
            "scanned={} converted={} skipped={} overdraw_savings={:.1}% (+{} tris)",
            self.scanned_regions,
            self.converted_regions,
            self.skipped_regions,
            self.total_overdraw_savings_pct,
            self.added_triangles
        )
    }
}

/// Scan every `RegionAttachment` across `rig`'s default and named skins, extract its exact
/// unrotated sub-image from `atlas`, trace a strictly conservative alpha-hull mesh, and upgrade
/// regions whose GPU overdraw savings meet `cfg.min_savings_pct` in-place to standard Spine 4.2
/// `MeshAttachment`s (preserving exact TRS, color, UV alignment, and 0 clipped pixels!).
pub fn optimize_rig_tight_meshes(
    rig: &RigAsset,
    atlas: &crate::atlas::TextureAtlas,
    cfg: &TightMeshConfig,
) -> (RigAsset, TightMeshReport) {
    let mut out = rig.clone();
    let mut rep = TightMeshReport::default();
    let mut total_rect_area = 0.0f32;
    let mut total_final_area = 0.0f32;

    for skin in std::iter::once(&mut out.skeleton.default_skin).chain(out.skeleton.skins.iter_mut())
    {
        for att in skin.attachments.values_mut() {
            let Attachment::Region(r) = att else {
                continue;
            };
            rep.scanned_regions += 1;
            let quad_area = (r.width * r.height * r.scale_x.abs() * r.scale_y.abs()).max(1.0);
            total_rect_area += quad_area;

            let Some(atlas_reg) = atlas.get_region(&r.region_name) else {
                rep.skipped_regions += 1;
                total_final_area += quad_area;
                continue;
            };
            let sub_img = atlas.extract_region_image(atlas_reg, false);
            let Ok(traced) = trace_alpha_hull_mesh(
                &sub_img,
                cfg.alpha_threshold,
                cfg.padding_px,
                cfg.max_verts,
            ) else {
                rep.skipped_regions += 1;
                total_final_area += quad_area;
                continue;
            };

            if traced.overdraw_savings_pct < cfg.min_savings_pct {
                rep.skipped_regions += 1;
                total_final_area += quad_area;
                continue;
            }

            let local_m = Affine2D::from_trs_shear(
                r.x,
                r.y,
                r.rotation,
                r.scale_x,
                r.scale_y,
                0.0,
                0.0,
            );
            let mut vertices = Vec::with_capacity(traced.uvs.len());
            for &uv in &traced.uvs {
                let lp = Vec2::new((uv.x - 0.5) * r.width, (0.5 - uv.y) * r.height);
                vertices.push(local_m.transform_point(lp));
            }
            let mut triangles = traced.triangles;
            if local_m.determinant() < 0.0 {
                for tri in &mut triangles {
                    tri.swap(1, 2);
                }
            }

            let area_ratio = (traced.hull_area / traced.rect_area.max(1.0)).clamp(0.0, 1.0);
            total_final_area += quad_area * area_ratio;
            rep.converted_regions += 1;
            rep.added_triangles += triangles.len().saturating_sub(2);

            *att = Attachment::Mesh(MeshAttachment {
                name: r.name.clone(),
                region_name: r.region_name.clone(),
                width: r.width,
                height: r.height,
                vertices,
                uvs: traced.uvs,
                triangles,
                hull_len: traced.vertices.len(),
                weights: Vec::new(),
                skinning: SkinningMode::Lbs,
                blendshapes: Vec::new(),
                color: r.color,
            });
        }
    }

    if total_rect_area > 1e-4 {
        rep.total_overdraw_savings_pct =
            (100.0 * (1.0 - total_final_area / total_rect_area)).clamp(0.0, 100.0);
    }
    (out, rep)
}

/// Telemetry returned by [`audit_skinning_qa`] — detects GPU skinning & mesh topology defects
/// across all `MeshAttachment`s in a rig's default and named skins.
#[derive(Debug, Clone, Default)]
pub struct SkinningQaReport {
    pub max_influences: usize,
    pub scanned_meshes: usize,
    pub unnormalized_vertices: usize,
    pub orphan_vertices: usize,
    pub invalid_weight_values: usize,
    pub over_influence_vertices: usize,
    pub oob_bone_indices: usize,
    pub degenerate_triangles: usize,
    pub oob_triangle_indices: usize,
    pub issues: Vec<String>,
    pub passed: bool,
}

impl SkinningQaReport {
    pub fn total_defects(&self) -> usize {
        self.unnormalized_vertices
            + self.orphan_vertices
            + self.invalid_weight_values
            + self.over_influence_vertices
            + self.oob_bone_indices
            + self.degenerate_triangles
            + self.oob_triangle_indices
    }

    pub fn to_json(&self) -> crate::json::JsonValue {
        use crate::json::JsonValue;
        { let mut __o = crate::json::JsonObj::new(); __o.bool("passed", self.passed); __o.int("maxInfluences", self.max_influences as i64); __o.int("scannedMeshes", self.scanned_meshes as i64); __o.int("unnormalizedVertices", self.unnormalized_vertices as i64); __o.int("orphanVertices", self.orphan_vertices as i64); __o.int("invalidWeightValues", self.invalid_weight_values as i64); __o.int("overInfluenceVertices", self.over_influence_vertices as i64); __o.int("oobBoneIndices", self.oob_bone_indices as i64); __o.int("degenerateTriangles", self.degenerate_triangles as i64); __o.int("oobTriangleIndices", self.oob_triangle_indices as i64); __o.kv("issues", JsonValue::Array(self.issues.iter().cloned().map(JsonValue::String).collect())); __o.finish() }
    }

    pub fn format_human(&self) -> String {
        format!(
            "passed={} meshes={} unnorm={} orphan={} invalid={} over_inf={} oob_bone={} degen_tri={} oob_tri={}",
            self.passed,
            self.scanned_meshes,
            self.unnormalized_vertices,
            self.orphan_vertices,
            self.invalid_weight_values,
            self.over_influence_vertices,
            self.oob_bone_indices,
            self.degenerate_triangles,
            self.oob_triangle_indices
        )
    }
}

/// Summary returned by [`fix_mesh_weights`] / `tendo fix-weights`.
#[derive(Debug, Clone, Default)]
pub struct SkinningFixSummary {
    pub max_influences: usize,
    pub fixed_meshes: usize,
    pub pruned_invalid_weights: usize,
    pub capped_over_influence_vertices: usize,
    pub renormalized_vertices: usize,
    pub rebound_orphan_vertices: usize,
    pub removed_degenerate_triangles: usize,
    pub removed_oob_triangles: usize,
}

impl SkinningFixSummary {
    pub fn to_json(&self) -> crate::json::JsonValue {
        { let mut __o = crate::json::JsonObj::new(); __o.int("maxInfluences", self.max_influences as i64); __o.int("fixedMeshes", self.fixed_meshes as i64); __o.int("prunedInvalidWeights", self.pruned_invalid_weights as i64); __o.int("cappedOverInfluenceVertices", self.capped_over_influence_vertices as i64); __o.int("renormalizedVertices", self.renormalized_vertices as i64); __o.int("reboundOrphanVertices", self.rebound_orphan_vertices as i64); __o.int("removedDegenerateTriangles", self.removed_degenerate_triangles as i64); __o.int("removedOobTriangles", self.removed_oob_triangles as i64); __o.finish() }
    }

    pub fn format_human(&self) -> String {
        format!(
            "fixed_meshes={} pruned_invalid={} capped_over_inf={} renorm={} rebound_orphan={} rm_degen_tri={} rm_oob_tri={}",
            self.fixed_meshes,
            self.pruned_invalid_weights,
            self.capped_over_influence_vertices,
            self.renormalized_vertices,
            self.rebound_orphan_vertices,
            self.removed_degenerate_triangles,
            self.removed_oob_triangles
        )
    }
}

#[inline]
fn tri_area_2d(a: Vec2, b: Vec2, c: Vec2) -> f32 {
    0.5 * ((b.x - a.x) * (c.y - a.y) - (b.y - a.y) * (c.x - a.x)).abs()
}

/// Audit all `MeshAttachment`s across `rig`'s default & named skins for GPU skinning & mesh defects:
/// unnormalized weights (`|sum - 1| > 1e-3`), zero-weight orphan vertices, NaN/negative weights,
/// vertices exceeding `max_influences` (default 4 for GPU skinning), out-of-bounds bone indices,
/// degenerate zero-area triangles (`area < 1e-6`), and out-of-bounds triangle indices.
pub fn audit_skinning_qa(rig: &RigAsset, max_influences: usize) -> SkinningQaReport {
    let max_k = max_influences.max(1);
    let n_bones = rig.skeleton.bones.len();
    let mut rep = SkinningQaReport {
        max_influences: max_k,
        ..Default::default()
    };

    for skin in std::iter::once(&rig.skeleton.default_skin).chain(rig.skeleton.skins.iter()) {
        for ((slot_name, att_name), att) in &skin.attachments {
            let Attachment::Mesh(mesh) = att else {
                continue;
            };
            rep.scanned_meshes += 1;
            let v_cnt = mesh.vertices.len();

            let mut m_unnorm = 0usize;
            let mut m_orphan = 0usize;
            let mut m_invalid = 0usize;
            let mut m_over = 0usize;
            let mut m_oob_b = 0usize;
            let mut m_degen = 0usize;
            let mut m_oob_t = 0usize;

            if !mesh.weights.is_empty() {
                for infs in &mesh.weights {
                    if infs.is_empty() {
                        m_orphan += 1;
                        continue;
                    }
                    if infs.len() > max_k {
                        m_over += 1;
                    }
                    let mut sum = 0.0f32;
                    let mut valid_pos = 0usize;
                    let mut bad_val = false;
                    for bw in infs {
                        if bw.bone_index >= n_bones {
                            m_oob_b += 1;
                        }
                        if !bw.weight.is_finite() || bw.weight < 0.0 {
                            m_invalid += 1;
                            bad_val = true;
                        } else if bw.weight > 0.0 {
                            sum += bw.weight;
                            valid_pos += 1;
                        }
                    }
                    if valid_pos == 0 {
                        m_orphan += 1;
                    } else if !bad_val && (sum - 1.0).abs() > 1e-3 {
                        m_unnorm += 1;
                    }
                }
            }

            for &[i0, i1, i2] in &mesh.triangles {
                let (u0, u1, u2) = (i0 as usize, i1 as usize, i2 as usize);
                if u0 >= v_cnt || u1 >= v_cnt || u2 >= v_cnt {
                    m_oob_t += 1;
                } else if u0 == u1
                    || u1 == u2
                    || u0 == u2
                    || tri_area_2d(mesh.vertices[u0], mesh.vertices[u1], mesh.vertices[u2]) < 1e-6
                {
                    m_degen += 1;
                }
            }

            rep.unnormalized_vertices += m_unnorm;
            rep.orphan_vertices += m_orphan;
            rep.invalid_weight_values += m_invalid;
            rep.over_influence_vertices += m_over;
            rep.oob_bone_indices += m_oob_b;
            rep.degenerate_triangles += m_degen;
            rep.oob_triangle_indices += m_oob_t;

            if m_unnorm + m_orphan + m_invalid + m_over + m_oob_b + m_degen + m_oob_t > 0 {
                rep.issues.push(format!(
                    "{}/{}/{}: unnorm={m_unnorm} orphan={m_orphan} invalid={m_invalid} over_inf={m_over} oob_bone={m_oob_b} degen_tri={m_degen} oob_tri={m_oob_t}",
                    skin.name, slot_name, att_name
                ));
            }
        }
    }

    rep.passed = rep.total_defects() == 0;
    rep
}

/// Automatically repair GPU skinning & mesh topology defects across all `MeshAttachment`s in `rig`:
/// prunes out-of-bounds / NaN / non-positive weights, caps each vertex to top-`max_influences`
/// bones, renormalizes weights to `|sum - 1.0| < 1e-6`, rebinds orphan zero-weight vertices onto
/// their owning slot's parent bone (`weight = 1.0`), and strips OOB & degenerate zero-area triangles.
pub fn fix_mesh_weights(rig: &mut RigAsset, max_influences: usize) -> SkinningFixSummary {
    let max_k = max_influences.max(1);
    rig.skeleton.compute_bind_poses();
    let n_bones = rig.skeleton.bones.len();
    let inv_bind = rig.skeleton.inv_bind_world.clone();
    let slot_bones: Vec<(String, usize)> = rig
        .skeleton
        .slots
        .iter()
        .map(|s| (s.name.clone(), s.bone_index))
        .collect();

    let mut summary = SkinningFixSummary {
        max_influences: max_k,
        ..Default::default()
    };

    let fix_skin = |skin: &mut crate::skeleton::Skin, summary: &mut SkinningFixSummary| {
        for ((slot_name, _), att) in &mut skin.attachments {
            let Attachment::Mesh(mesh) = att else {
                continue;
            };
            let fallback_bone = slot_bones
                .iter()
                .find(|(sn, _)| sn == slot_name)
                .map(|(_, bi)| *bi)
                .filter(|&bi| bi < n_bones)
                .unwrap_or(0);
            let mut touched = false;

            if !mesh.weights.is_empty() && n_bones > 0 {
                let v_len = mesh.vertices.len();
                for (vi, infs) in mesh.weights.iter_mut().enumerate() {
                    let before_len = infs.len();
                    infs.retain(|bw| {
                        bw.bone_index < n_bones && bw.weight.is_finite() && bw.weight > 0.0
                    });
                    if infs.len() < before_len {
                        summary.pruned_invalid_weights += before_len - infs.len();
                        touched = true;
                    }

                    // Merge duplicate bone entries on the same vertex
                    if infs.len() > 1 {
                        let mut merged: Vec<BoneWeight> = Vec::with_capacity(infs.len());
                        for bw in infs.iter() {
                            if let Some(ex) = merged.iter_mut().find(|m| m.bone_index == bw.bone_index) {
                                let w_tot = ex.weight + bw.weight;
                                if w_tot > 1e-12 {
                                    ex.bind_local = (ex.bind_local * ex.weight + bw.bind_local * bw.weight) * (1.0 / w_tot);
                                }
                                ex.weight = w_tot;
                                touched = true;
                            } else {
                                merged.push(*bw);
                            }
                        }
                        *infs = merged;
                    }

                    if infs.len() > max_k {
                        crate::math::compact_sort_stable_by(infs, |a, b| b.weight.total_cmp(&a.weight));
                        infs.truncate(max_k);
                        summary.capped_over_influence_vertices += 1;
                        touched = true;
                    }

                    if infs.is_empty() {
                        let world_v = if vi < v_len { mesh.vertices[vi] } else { Vec2::ZERO };
                        let inv_m = inv_bind.get(fallback_bone).copied().unwrap_or(Affine2D::IDENTITY);
                        infs.push(BoneWeight {
                            bone_index: fallback_bone,
                            bind_local: inv_m.transform_point(world_v),
                            weight: 1.0,
                        });
                        summary.rebound_orphan_vertices += 1;
                        touched = true;
                    } else {
                        let sum: f32 = infs.iter().map(|b| b.weight).sum();
                        if (sum - 1.0).abs() > 1e-6 && sum > 1e-12 {
                            let inv = 1.0 / sum;
                            for bw in infs.iter_mut() {
                                bw.weight *= inv;
                            }
                            summary.renormalized_vertices += 1;
                            touched = true;
                        }
                    }
                }
            }

            let v_cnt = mesh.vertices.len();
            let orig_tris = mesh.triangles.len();
            let mut clean_tris = Vec::with_capacity(orig_tris);
            for &tri in &mesh.triangles {
                let (u0, u1, u2) = (tri[0] as usize, tri[1] as usize, tri[2] as usize);
                if u0 >= v_cnt || u1 >= v_cnt || u2 >= v_cnt {
                    summary.removed_oob_triangles += 1;
                    touched = true;
                } else if u0 == u1
                    || u1 == u2
                    || u0 == u2
                    || tri_area_2d(mesh.vertices[u0], mesh.vertices[u1], mesh.vertices[u2]) < 1e-6
                {
                    summary.removed_degenerate_triangles += 1;
                    touched = true;
                } else {
                    clean_tris.push(tri);
                }
            }
            if clean_tris.len() != orig_tris {
                mesh.triangles = clean_tris;
            }
            if touched {
                summary.fixed_meshes += 1;
            }
        }
    };

    fix_skin(&mut rig.skeleton.default_skin, &mut summary);
    for skin in &mut rig.skeleton.skins {
        fix_skin(skin, &mut summary);
    }
    summary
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

    #[test]
    fn subdivide_region_to_mesh_generates_ccw_triangles_exact_uvs_and_hull_perimeter() {
        let reg = RegionAttachment {
            name: "cape".into(),
            region_name: "cape_tex".into(),
            x: 10.0,
            y: -40.0,
            rotation: 15.0,
            scale_x: 1.0,
            scale_y: 1.0,
            width: 40.0,
            height: 80.0,
            color: crate::math::Color::WHITE,
        };
        let mesh = subdivide_region_to_mesh(&reg, 4, 8);
        assert_eq!(mesh.vertices.len(), 5 * 9);
        assert_eq!(mesh.uvs.len(), 45);
        assert_eq!(mesh.triangles.len(), 4 * 8 * 2);
        assert_eq!(mesh.hull_len, 2 * (4 + 8));

        for &uv in &mesh.uvs {
            assert!(
                (0.0..=1.0).contains(&uv.x) && (0.0..=1.0).contains(&uv.y),
                "UV out of [0,1]: {uv:?}"
            );
        }
        for &[i0, i1, i2] in &mesh.triangles {
            let area2 = orient2d(
                mesh.vertices[i0 as usize],
                mesh.vertices[i1 as usize],
                mesh.vertices[i2 as usize],
            );
            assert!(area2 > 1e-3, "triangle must be strictly CCW, got {area2}");
        }
        // Check exact 4 corners match RegionAttachment local box corners
        let local = Affine2D::from_trs_shear(reg.x, reg.y, reg.rotation, 1.0, 1.0, 0.0, 0.0);
        let expected_tl = local.transform_point(Vec2::new(-20.0, 40.0));
        let expected_tr = local.transform_point(Vec2::new(20.0, 40.0));
        let expected_br = local.transform_point(Vec2::new(20.0, -40.0));
        let expected_bl = local.transform_point(Vec2::new(-20.0, -40.0));
        assert!(mesh.vertices[0].distance(expected_tl) < 1e-4);
        assert!(mesh.vertices[4].distance(expected_tr) < 1e-4);
        assert!(mesh.vertices[12].distance(expected_br) < 1e-4);
        assert!(mesh.vertices[16].distance(expected_bl) < 1e-4);
    }

    #[test]
    fn auto_weight_mesh_capsule_weights_sum_to_one_focus_on_nearest_bone_and_bend_smoothly() {
        use crate::constraints::ConstraintRig;
        use crate::skeleton::{BoneData, SlotData};
        use crate::spine_io::{export_spine_json_value, import_spine_json};
        use crate::spine_skel::{export_spine_skel, import_spine_skel};

        let mut skel = SkeletonData::new("ribbon_rig");
        let root = skel.add_bone(BoneData::new("root", None));
        let b1 = skel.add_bone(BoneData::new("seg1", Some(root)).with_length(50.0));
        let b2 = skel.add_bone(
            BoneData::new("seg2", Some(b1))
                .with_pos(50.0, 0.0)
                .with_length(50.0),
        );
        skel.compute_bind_poses();

        let slot = SlotData::new("ribbon", b1);
        skel.add_slot(slot);
        skel.default_skin.insert(
            "ribbon",
            Attachment::Region(RegionAttachment {
                name: "ribbon".into(),
                region_name: "ribbon_tex".into(),
                x: 50.0,
                y: 0.0,
                rotation: 0.0,
                scale_x: 1.0,
                scale_y: 1.0,
                width: 100.0,
                height: 20.0,
                color: crate::math::Color::WHITE,
            }),
        );

        let mut rig = RigAsset {
            skeleton: skel,
            constraints: ConstraintRig::default(),
            physics_chains: Vec::new(),
            animations: Vec::new(),
        };
        let cfg = CapsuleWeightConfig {
            falloff: 2.5,
            epsilon: 1.0,
            max_influences: 4,
            subdivide: Some((8, 4)),
        };
        let rep = auto_weight_rig_slot(&mut rig, "ribbon", &["seg1", "seg2"], &cfg)
            .expect("auto_weight_rig_slot");
        assert!(rep.converted_from_region);
        assert_eq!(rep.vertex_count, 9 * 5);
        assert_eq!(rep.triangle_count, 8 * 4 * 2);
        assert_eq!(rep.hull_len, 2 * (8 + 4));
        assert!(rep.max_influences <= 4);

        let Attachment::Mesh(mesh) = rig.skeleton.default_skin.get("ribbon", "ribbon").unwrap()
        else {
            panic!("expected Mesh after auto_weight");
        };
        let mesh = mesh.clone();

        // 1. Every vertex has |sum(w) - 1.0| < 1e-5 and <= max_influences
        for (vi, infs) in mesh.weights.iter().enumerate() {
            assert!(!infs.is_empty() && infs.len() <= 4);
            let sum: f32 = infs.iter().map(|bw| bw.weight).sum();
            assert!((sum - 1.0).abs() < 1e-5, "vert {vi} weight sum={sum}");
            // Vertices along seg1 interior (x <= 25) must give > 85% weight to seg1
            let p = mesh.vertices[vi];
            if p.x <= 25.0 {
                let w1: f32 = infs
                    .iter()
                    .filter(|bw| bw.bone_index == b1)
                    .map(|bw| bw.weight)
                    .sum();
                assert!(w1 > 0.85, "vertex {p:?} near seg1 had only w1={w1}");
            }
        }

        // 2. Bind pose renders with zero shift (< 1e-4)
        let mut bind_pose = SkeletonPose::from_data(&rig.skeleton);
        bind_pose.update_world_transforms(&rig.skeleton);
        let def_bind = deform_mesh_vertices(&rig.skeleton, &bind_pose, "ribbon", b1, &mesh);
        for (a, b) in mesh.vertices.iter().zip(def_bind.iter()) {
            assert!(a.distance(*b) < 1e-4, "bind shift: {a:?} vs {b:?}");
        }

        // 3. Bending child bone seg2 by +60 deg smoothly lifts the right tip (+Y) while base stays anchored
        let mut bent = SkeletonPose::from_data(&rig.skeleton);
        bent.bones[b2].rotation = 60.0;
        bent.update_world_transforms(&rig.skeleton);
        let def_bent = deform_mesh_vertices(&rig.skeleton, &bent, "ribbon", b1, &mesh);
        let base_idx = mesh
            .vertices
            .iter()
            .enumerate()
            .min_by(|(_, a), (_, b)| a.x.total_cmp(&b.x))
            .map(|(i, _)| i)
            .unwrap();
        let tip_idx = mesh
            .vertices
            .iter()
            .enumerate()
            .max_by(|(_, a), (_, b)| a.x.total_cmp(&b.x))
            .map(|(i, _)| i)
            .unwrap();
        assert!(def_bent[base_idx].distance(mesh.vertices[base_idx]) < 2.0);
        assert!(
            def_bent[tip_idx].y > 30.0,
            "tip should bend upward smoothly, got {:?}",
            def_bent[tip_idx]
        );

        // 4. Lossless Spine 4.2 JSON & binary .skel roundtrip!
        let jstr = export_spine_json_value(&rig).to_json_string(false);
        let rt_json = import_spine_json(&jstr, "rt_j").expect("import json");
        let skel_bytes = export_spine_skel(&rig);
        let rt_skel = import_spine_skel(&skel_bytes, "rt_s").expect("import skel");
        for rt in [&rt_json, &rt_skel] {
            let Some(Attachment::Mesh(rm)) = rt.skeleton.default_skin.get("ribbon", "ribbon") else {
                panic!("roundtrip missing weighted mesh");
            };
            assert_eq!(rm.vertices.len(), mesh.vertices.len());
            assert_eq!(rm.triangles.len(), mesh.triangles.len());
            assert_eq!(rm.weights.len(), mesh.weights.len());
            let mut rp = SkeletonPose::from_data(&rt.skeleton);
            rp.bones[b2].rotation = 60.0;
            rp.update_world_transforms(&rt.skeleton);
            let rdef = deform_mesh_vertices(&rt.skeleton, &rp, "ribbon", b1, rm);
            for (u, v) in def_bent.iter().zip(rdef.iter()) {
                assert!(u.distance(*v) < 1e-2, "roundtrip mismatch: {u:?} vs {v:?}");
            }
        }
    }

    #[test]
    fn auto_weight_rig_slot_subdivides_quad_mesh_and_validates_errors() {
        use crate::constraints::ConstraintRig;
        use crate::skeleton::{BoneData, SlotData};

        let mut skel = SkeletonData::new("quad_rig");
        let root = skel.add_bone(BoneData::new("root", None).with_length(40.0));
        let tip = skel.add_bone(BoneData::new("tip", Some(root)).with_pos(40.0, 0.0).with_length(40.0));
        skel.compute_bind_poses();
        skel.add_slot(SlotData::new("scarf", root));
        let quad = subdivide_region_to_mesh(
            &RegionAttachment {
                name: "scarf".into(),
                region_name: "scarf_tex".into(),
                x: 40.0,
                y: 0.0,
                rotation: 0.0,
                scale_x: 1.0,
                scale_y: 1.0,
                width: 80.0,
                height: 16.0,
                color: crate::math::Color::WHITE,
            },
            1,
            1,
        );
        assert_eq!(quad.vertices.len(), 4);
        skel.default_skin.insert("scarf", Attachment::Mesh(quad));

        let mut rig = RigAsset {
            skeleton: skel,
            constraints: ConstraintRig::default(),
            physics_chains: Vec::new(),
            animations: Vec::new(),
        };
        let rep = auto_weight_rig_slot(
            &mut rig,
            "scarf",
            &["root", "tip"],
            &CapsuleWeightConfig {
                subdivide: Some((4, 2)),
                ..Default::default()
            },
        )
        .expect("subdivide quad + auto weight");
        assert!(!rep.converted_from_region);
        assert_eq!(rep.vertex_count, 5 * 3);
        assert_eq!(rep.triangle_count, 4 * 2 * 2);

        // Missing slot/bone returns clean Err (zero panic)
        assert!(auto_weight_rig_slot(&mut rig, "missing", &["root"], &CapsuleWeightConfig::default()).is_err());
        assert!(auto_weight_rig_slot(&mut rig, "scarf", &["ghost_bone"], &CapsuleWeightConfig::default()).is_err());
        let _ = tip;
    }

    fn point_in_mesh_triangles(p: Vec2, verts: &[Vec2], tris: &[[u32; 3]]) -> bool {
        for &[a, b, c] in tris {
            let va = verts[a as usize];
            let vb = verts[b as usize];
            let vc = verts[c as usize];
            let e0 = (vb - va).cross(p - va);
            let e1 = (vc - vb).cross(p - vb);
            let e2 = (va - vc).cross(p - vc);
            if e0 >= -1e-3 && e1 >= -1e-3 && e2 >= -1e-3 {
                return true;
            }
        }
        false
    }

    #[test]
    fn trace_alpha_hull_mesh_diamond_encloses_100pct_pixels_and_saves_over_35pct_overdraw() {
        let mut img = RgbaImage::new(100, 100);
        for y in 0..100i32 {
            for x in 0..100i32 {
                if (x - 50).abs() + (y - 50).abs() <= 44 {
                    img.set_pixel(x as u32, y as u32, [255, 180, 60, 255]);
                }
            }
        }
        let traced = trace_alpha_hull_mesh(&img, 10, 1.5, 8).expect("trace diamond");
        assert!(traced.vertices.len() <= 8 && traced.vertices.len() >= 4);
        assert!(
            traced.overdraw_savings_pct > 35.0,
            "expected > 35% overdraw savings on diamond, got {:.2}%",
            traced.overdraw_savings_pct
        );
        // Every triangle is strictly CCW (positive area) and all UVs in [0, 1]
        for &[a, b, c] in &traced.triangles {
            let area2 = (traced.vertices[b as usize] - traced.vertices[a as usize])
                .cross(traced.vertices[c as usize] - traced.vertices[a as usize]);
            assert!(area2 > 1e-3, "non-CCW or degenerate triangle: {area2}");
        }
        for uv in &traced.uvs {
            assert!(uv.x >= 0.0 && uv.x <= 1.0 && uv.y >= 0.0 && uv.y <= 1.0);
        }
        // 100% of opaque pixel centers lie strictly inside traced mesh triangles (0 clipped pixels!)
        for y in 0..100 {
            for x in 0..100 {
                if img.get_pixel(x, y)[3] >= 10 {
                    let sp = Vec2::new((x as f32 + 0.5) - 50.0, 50.0 - (y as f32 + 0.5));
                    assert!(
                        point_in_mesh_triangles(sp, &traced.vertices, &traced.triangles),
                        "opaque pixel ({x},{y}) clipped outside traced mesh!"
                    );
                }
            }
        }
    }

    #[test]
    fn trace_alpha_hull_mesh_circle_encloses_100pct_pixels_and_saves_over_15pct_overdraw() {
        let mut img = RgbaImage::new(100, 100);
        for y in 0..100i32 {
            for x in 0..100i32 {
                let dx = x - 50;
                let dy = y - 50;
                if dx * dx + dy * dy <= 44 * 44 {
                    img.set_pixel(x as u32, y as u32, [60, 210, 255, 255]);
                }
            }
        }
        let traced = trace_alpha_hull_mesh(&img, 10, 1.0, 8).expect("trace circle");
        assert!(traced.vertices.len() <= 8 && traced.vertices.len() >= 6);
        assert!(
            traced.overdraw_savings_pct > 15.0,
            "expected > 15% overdraw savings on circle, got {:.2}%",
            traced.overdraw_savings_pct
        );
        for y in 0..100 {
            for x in 0..100 {
                if img.get_pixel(x, y)[3] >= 10 {
                    let sp = Vec2::new((x as f32 + 0.5) - 50.0, 50.0 - (y as f32 + 0.5));
                    assert!(
                        point_in_mesh_triangles(sp, &traced.vertices, &traced.triangles),
                        "circle pixel ({x},{y}) clipped!"
                    );
                }
            }
        }
    }

    #[test]
    fn trace_alpha_hull_mesh_handles_transparent_empty_and_single_pixel_edge_cases() {
        let empty = RgbaImage::new(32, 32);
        assert!(trace_alpha_hull_mesh(&empty, 10, 2.0, 10).is_err());

        let mut dot = RgbaImage::new(32, 32);
        dot.set_pixel(16, 16, [255, 255, 255, 255]);
        let traced = trace_alpha_hull_mesh(&dot, 10, 1.0, 8).expect("single pixel trace");
        assert_eq!(traced.vertices.len(), 4);
        assert_eq!(traced.triangles.len(), 2);
        assert!(traced.overdraw_savings_pct > 90.0);
        let sp = Vec2::new(16.5 - 16.0, 16.0 - 16.5);
        assert!(point_in_mesh_triangles(sp, &traced.vertices, &traced.triangles));

        let att = traced.to_mesh_attachment("dot", "dot");
        assert_eq!(att.hull_len, 4);
        let j = traced.to_spine_json("dot");
        assert_eq!(j.get("type").and_then(|v| v.as_str()), Some("mesh"));
        assert_eq!(j.get("vertexCount").and_then(|v| v.as_i64()), Some(4));
    }

    #[test]
    fn trace_alpha_hull_mesh_padding_clamps_strictly_within_uv_unit_bounds() {
        let mut img = RgbaImage::new(40, 40);
        // Touch top-left and bottom-right canvas boundaries
        for y in 0..20 {
            for x in 0..20 {
                img.set_pixel(x, y, [255, 80, 120, 255]);
            }
        }
        let traced = trace_alpha_hull_mesh(&img, 10, 6.0, 6).expect("corner padded trace");
        for uv in &traced.uvs {
            assert!(uv.x >= 0.0 && uv.x <= 1.0 && uv.y >= 0.0 && uv.y <= 1.0);
        }
        for y in 0..20 {
            for x in 0..20 {
                let sp = Vec2::new((x as f32 + 0.5) - 20.0, 20.0 - (y as f32 + 0.5));
                assert!(point_in_mesh_triangles(sp, &traced.vertices, &traced.triangles));
            }
        }
    }

    #[test]
    fn optimize_rig_tight_meshes_converts_diamond_and_circle_regions_saves_over_20pct_with_zero_pixel_loss() {
        use crate::atlas::pack_atlas;
        use crate::constraints::ConstraintRig;
        use crate::image::LayerImage;
        use crate::renderer::{RenderConfig, render_frame};
        use crate::skeleton::SlotData;

        let mut diamond = RgbaImage::new(80, 80);
        for y in 0..80i32 {
            for x in 0..80i32 {
                if (x - 40).abs() + (y - 40).abs() <= 34 {
                    diamond.set_pixel(x as u32, y as u32, [250, 180, 50, 255]);
                }
            }
        }
        let mut circle = RgbaImage::new(80, 80);
        for y in 0..80i32 {
            for x in 0..80i32 {
                let (dx, dy) = (x - 40, y - 40);
                if dx * dx + dy * dy <= 34 * 34 {
                    circle.set_pixel(x as u32, y as u32, [70, 200, 255, 255]);
                }
            }
        }
        let atlas = pack_atlas(
            "tight.png",
            &[
                LayerImage { name: "gem".into(), offset_x: 0, offset_y: 0, opacity: 1.0, visible: true, image: diamond },
                LayerImage { name: "orb".into(), offset_x: 0, offset_y: 0, opacity: 1.0, visible: true, image: circle },
            ],
            2,
            false,
            true,
        )
        .unwrap();

        let mut s = SkeletonData::new("tight_hero");
        s.width = 200.0;
        s.height = 200.0;
        let root = s.add_bone(BoneData::new("root", None));
        let b1 = s.add_bone(BoneData::new("b1", Some(root)).with_pos(-40.0, 0.0));
        let b2 = s.add_bone(BoneData::new("b2", Some(root)).with_pos(40.0, 0.0).with_rotation(25.0));
        s.add_slot(SlotData::new("gem", b1));
        s.add_slot(SlotData::new("orb", b2));
        s.default_skin.insert(
            "gem",
            Attachment::Region(RegionAttachment {
                name: "gem".into(),
                region_name: "gem".into(),
                x: 0.0, y: 0.0, rotation: 15.0, scale_x: 1.0, scale_y: 1.0,
                width: 80.0, height: 80.0, color: Color::WHITE,
            }),
        );
        s.default_skin.insert(
            "orb",
            Attachment::Region(RegionAttachment {
                name: "orb".into(),
                region_name: "orb".into(),
                x: 5.0, y: -3.0, rotation: -10.0, scale_x: 1.0, scale_y: 1.0,
                width: 80.0, height: 80.0, color: Color::WHITE,
            }),
        );
        s.compute_bind_poses();
        let rig = RigAsset {
            skeleton: s,
            constraints: ConstraintRig::default(),
            physics_chains: Vec::new(),
            animations: Vec::new(),
        };

        let (opt, rep) = optimize_rig_tight_meshes(&rig, &atlas, &TightMeshConfig::default());
        assert_eq!(rep.scanned_regions, 2);
        assert_eq!(rep.converted_regions, 2);
        assert_eq!(rep.skipped_regions, 0);
        assert!(
            rep.total_overdraw_savings_pct > 20.0,
            "expected > 20% rig overdraw savings, got {:.2}%",
            rep.total_overdraw_savings_pct
        );

        // Render BEFORE and AFTER and verify 0 visible pixels lost!
        let mut p0 = SkeletonPose::from_data(&rig.skeleton);
        p0.update_world_transforms(&rig.skeleton);
        let mut p1 = SkeletonPose::from_data(&opt.skeleton);
        p1.update_world_transforms(&opt.skeleton);
        let rcfg = RenderConfig {
            width: 200,
            height: 200,
            ssaa: 1,
            camera_center: Vec2::ZERO,
            zoom: 1.0,
            background: [0, 0, 0, 0],
            ground_shadow: None,
        };
        let img0 = render_frame(&rig.skeleton, &p0, &atlas, &rcfg, None, None, None);
        let img1 = render_frame(&opt.skeleton, &p1, &atlas, &rcfg, None, None, None);
        let mut clipped_pixels = 0usize;
        let mut max_rgb_diff = 0i32;
        for (a, b) in img0.data.chunks_exact(4).zip(img1.data.chunks_exact(4)) {
            if a[3] > 20 && b[3] == 0 {
                clipped_pixels += 1;
            }
            for ch in 0..4 {
                max_rgb_diff = max_rgb_diff.max((a[ch] as i32 - b[ch] as i32).abs());
            }
        }
        assert_eq!(clipped_pixels, 0, "tight mesh clipped visible pixels!");
        assert!(max_rgb_diff <= 2, "unexpected rendered pixel diff={max_rgb_diff}");
    }

    #[test]
    fn optimize_rig_tight_meshes_respects_min_savings_skips_solid_quad_and_updates_named_skins() {
        use crate::atlas::pack_atlas;
        use crate::constraints::ConstraintRig;
        use crate::image::LayerImage;
        use crate::skeleton::{Skin, SlotData};

        let mut solid = RgbaImage::new(40, 40);
        solid.fill([120, 120, 120, 255]);
        let mut diamond = RgbaImage::new(60, 60);
        for y in 0..60i32 {
            for x in 0..60i32 {
                if (x - 30).abs() + (y - 30).abs() <= 24 {
                    diamond.set_pixel(x as u32, y as u32, [255, 80, 120, 255]);
                }
            }
        }
        let atlas = pack_atlas(
            "sk.png",
            &[
                LayerImage { name: "box".into(), offset_x: 0, offset_y: 0, opacity: 1.0, visible: true, image: solid },
                LayerImage { name: "gem".into(), offset_x: 0, offset_y: 0, opacity: 1.0, visible: true, image: diamond },
            ],
            2,
            false,
            false,
        )
        .unwrap();

        let mut s = SkeletonData::new("skins_test");
        let r = s.add_bone(BoneData::new("root", None));
        s.add_slot(SlotData::new("main", r));
        s.add_slot(SlotData::new("missing_slot", r));
        s.default_skin.insert(
            "main",
            Attachment::Region(RegionAttachment {
                name: "box".into(), region_name: "box".into(),
                x: 0.0, y: 0.0, rotation: 0.0, scale_x: 1.0, scale_y: 1.0,
                width: 40.0, height: 40.0, color: Color::WHITE,
            }),
        );
        s.default_skin.insert(
            "missing_slot",
            Attachment::Region(RegionAttachment {
                name: "ghost".into(), region_name: "not_in_atlas".into(),
                x: 0.0, y: 0.0, rotation: 0.0, scale_x: 1.0, scale_y: 1.0,
                width: 40.0, height: 40.0, color: Color::WHITE,
            }),
        );
        let mut alt = Skin::new("alt");
        alt.insert(
            "main",
            Attachment::Region(RegionAttachment {
                name: "gem".into(), region_name: "gem".into(),
                x: 0.0, y: 0.0, rotation: 0.0, scale_x: 1.0, scale_y: 1.0,
                width: 60.0, height: 60.0, color: Color::WHITE,
            }),
        );
        s.add_skin(alt);
        s.compute_bind_poses();
        let rig = RigAsset {
            skeleton: s,
            constraints: ConstraintRig::default(),
            physics_chains: Vec::new(),
            animations: Vec::new(),
        };

        let (opt, rep) = optimize_rig_tight_meshes(&rig, &atlas, &TightMeshConfig::default());
        assert_eq!(rep.scanned_regions, 3);
        assert_eq!(rep.converted_regions, 1);
        assert_eq!(rep.skipped_regions, 2);
        assert!(matches!(opt.skeleton.default_skin.get("main", "box"), Some(Attachment::Region(_))));
        assert!(matches!(opt.skeleton.skins[0].get("main", "gem"), Some(Attachment::Mesh(_))));
    }

    #[test]
    fn optimize_rig_tight_meshes_preserves_ccw_winding_on_reflected_regions() {
        use crate::atlas::pack_atlas;
        use crate::constraints::ConstraintRig;
        use crate::image::LayerImage;
        use crate::skeleton::SlotData;

        let mut diamond = RgbaImage::new(60, 60);
        for y in 0..60i32 {
            for x in 0..60i32 {
                if (x - 30).abs() + (y - 30).abs() <= 24 {
                    diamond.set_pixel(x as u32, y as u32, [100, 255, 140, 255]);
                }
            }
        }
        let atlas = pack_atlas(
            "ref.png",
            &[LayerImage { name: "gem".into(), offset_x: 0, offset_y: 0, opacity: 1.0, visible: true, image: diamond }],
            2,
            false,
            false,
        )
        .unwrap();

        let mut s = SkeletonData::new("reflected");
        let r = s.add_bone(BoneData::new("root", None));
        s.add_slot(SlotData::new("gem", r));
        s.default_skin.insert(
            "gem",
            Attachment::Region(RegionAttachment {
                name: "gem".into(), region_name: "gem".into(),
                x: 10.0, y: -5.0, rotation: 30.0, scale_x: -1.2, scale_y: 0.9,
                width: 60.0, height: 60.0, color: Color::WHITE,
            }),
        );
        s.compute_bind_poses();
        let rig = RigAsset {
            skeleton: s,
            constraints: ConstraintRig::default(),
            physics_chains: Vec::new(),
            animations: Vec::new(),
        };

        let (opt, rep) = optimize_rig_tight_meshes(&rig, &atlas, &TightMeshConfig::default());
        assert_eq!(rep.converted_regions, 1);
        let Some(Attachment::Mesh(m)) = opt.skeleton.default_skin.get("gem", "gem") else {
            panic!("expected mesh");
        };
        for &[a, b, c] in &m.triangles {
            let area2 = (m.vertices[b as usize] - m.vertices[a as usize])
                .cross(m.vertices[c as usize] - m.vertices[a as usize]);
            assert!(area2 > 1e-3, "reflected region produced CW/degenerate tri: {area2}");
        }
    }

    #[test]
    fn optimize_rig_tight_meshes_roundtrips_through_spine_json_and_skel() {
        use crate::atlas::pack_atlas;
        use crate::constraints::ConstraintRig;
        use crate::image::LayerImage;
        use crate::skeleton::SlotData;
        use crate::spine_io::{export_spine_json_value, import_spine_json};
        use crate::spine_skel::{export_spine_skel, import_spine_skel};

        let mut diamond = RgbaImage::new(60, 60);
        for y in 0..60i32 {
            for x in 0..60i32 {
                if (x - 30).abs() + (y - 30).abs() <= 24 {
                    diamond.set_pixel(x as u32, y as u32, [200, 140, 255, 255]);
                }
            }
        }
        let atlas = pack_atlas(
            "rt.png",
            &[LayerImage { name: "gem".into(), offset_x: 0, offset_y: 0, opacity: 1.0, visible: true, image: diamond }],
            2,
            false,
            false,
        )
        .unwrap();
        let mut s = SkeletonData::new("rt_tight");
        let r = s.add_bone(BoneData::new("root", None));
        s.add_slot(SlotData::new("gem", r));
        s.default_skin.insert(
            "gem",
            Attachment::Region(RegionAttachment {
                name: "gem".into(), region_name: "gem".into(),
                x: 0.0, y: 0.0, rotation: 0.0, scale_x: 1.0, scale_y: 1.0,
                width: 60.0, height: 60.0, color: Color::WHITE,
            }),
        );
        s.compute_bind_poses();
        let rig = RigAsset {
            skeleton: s,
            constraints: ConstraintRig::default(),
            physics_chains: Vec::new(),
            animations: Vec::new(),
        };

        let (opt, _) = optimize_rig_tight_meshes(&rig, &atlas, &TightMeshConfig::default());
        let rt_j = import_spine_json(&export_spine_json_value(&opt).to_json_string(false), "j").unwrap();
        let rt_s = import_spine_skel(&export_spine_skel(&opt), "s").unwrap();
        for rt in [&rt_j, &rt_s] {
            let Some(Attachment::Mesh(m)) = rt.skeleton.default_skin.get("gem", "gem") else {
                panic!("roundtrip lost tight mesh");
            };
            assert!(m.vertices.len() >= 4 && m.triangles.len() >= 2);
        }
    }

    #[test]
    fn audit_skinning_qa_detects_all_defect_classes_and_fix_mesh_weights_heals_to_zero() {
        use crate::constraints::ConstraintRig;
        use crate::skeleton::SlotData;

        let mut s = SkeletonData::new("broken_rig");
        for i in 0..6 {
            let parent = if i == 0 { None } else { Some(i - 1) };
            s.add_bone(BoneData::new(format!("b{i}"), parent).with_pos(10.0, 0.0).with_length(10.0));
        }
        s.add_slot(SlotData::new("cloak", 1));
        s.compute_bind_poses();

        // Construct pathological mesh exhibiting ALL 6 defect classes:
        // v0: 6 bone influences (exceeds GPU limit 4) & unnormalized sum != 1
        // v1: OOB bone_index=99 + negative/NaN weights + valid weight unnormalized
        // v2: orphan empty weights
        // v3: all-zero weights (orphan)
        // triangles: 1 valid, 1 zero-area collinear degenerate, 1 duplicate-vertex degenerate, 1 OOB index
        let mesh = MeshAttachment {
            name: "cloak".into(),
            region_name: "cloak".into(),
            width: 40.0,
            height: 40.0,
            vertices: vec![
                Vec2::new(0.0, 0.0),
                Vec2::new(20.0, 0.0),
                Vec2::new(20.0, 20.0),
                Vec2::new(10.0, 0.0), // collinear with v0-v1
            ],
            uvs: vec![Vec2::ZERO, Vec2::new(1.0, 0.0), Vec2::new(1.0, 1.0), Vec2::new(0.5, 0.0)],
            triangles: vec![
                [0, 1, 2],  // valid
                [0, 3, 1],  // degenerate zero-area collinear
                [0, 0, 2],  // degenerate duplicate vertex
                [0, 1, 99], // OOB triangle index
            ],
            hull_len: 4,
            weights: vec![
                vec![
                    BoneWeight { bone_index: 0, bind_local: Vec2::ZERO, weight: 0.40 },
                    BoneWeight { bone_index: 1, bind_local: Vec2::ZERO, weight: 0.30 },
                    BoneWeight { bone_index: 2, bind_local: Vec2::ZERO, weight: 0.25 },
                    BoneWeight { bone_index: 3, bind_local: Vec2::ZERO, weight: 0.20 },
                    BoneWeight { bone_index: 4, bind_local: Vec2::ZERO, weight: 0.10 },
                    BoneWeight { bone_index: 5, bind_local: Vec2::ZERO, weight: 0.05 },
                ],
                vec![
                    BoneWeight { bone_index: 99, bind_local: Vec2::ZERO, weight: 0.5 },
                    BoneWeight { bone_index: 1, bind_local: Vec2::ZERO, weight: -0.2 },
                    BoneWeight { bone_index: 2, bind_local: Vec2::ZERO, weight: f32::NAN },
                    BoneWeight { bone_index: 0, bind_local: Vec2::ZERO, weight: 0.4 },
                ],
                vec![],
                vec![BoneWeight { bone_index: 1, bind_local: Vec2::ZERO, weight: 0.0 }],
            ],
            skinning: SkinningMode::Dqs,
            blendshapes: Vec::new(),
            color: Color::WHITE,
        };
        s.default_skin.insert("cloak", Attachment::Mesh(mesh));
        let mut rig = RigAsset {
            skeleton: s,
            constraints: ConstraintRig::default(),
            physics_chains: Vec::new(),
            animations: Vec::new(),
        };

        let qa_before = audit_skinning_qa(&rig, 4);
        assert!(!qa_before.passed);
        assert_eq!(qa_before.scanned_meshes, 1);
        assert_eq!(qa_before.over_influence_vertices, 1);
        assert_eq!(qa_before.unnormalized_vertices, 1);
        assert_eq!(qa_before.oob_bone_indices, 1);
        assert_eq!(qa_before.invalid_weight_values, 2);
        assert_eq!(qa_before.orphan_vertices, 2);
        assert_eq!(qa_before.degenerate_triangles, 2);
        assert_eq!(qa_before.oob_triangle_indices, 1);

        let fix = fix_mesh_weights(&mut rig, 4);
        assert_eq!(fix.fixed_meshes, 1);
        assert_eq!(fix.capped_over_influence_vertices, 1);
        assert_eq!(fix.rebound_orphan_vertices, 2);
        assert_eq!(fix.removed_degenerate_triangles, 2);
        assert_eq!(fix.removed_oob_triangles, 1);
        assert!(fix.pruned_invalid_weights >= 4);

        let qa_after = audit_skinning_qa(&rig, 4);
        assert!(qa_after.passed, "post-fix QA must pass: {}", qa_after.format_human());
        assert_eq!(qa_after.total_defects(), 0);

        let Some(Attachment::Mesh(fixed_m)) = rig.skeleton.default_skin.get("cloak", "cloak") else {
            panic!("mesh missing");
        };
        assert_eq!(fixed_m.triangles, vec![[0, 1, 2]]);
        for infs in &fixed_m.weights {
            assert!(!infs.is_empty() && infs.len() <= 4);
            let sum: f32 = infs.iter().map(|b| b.weight).sum();
            assert!((sum - 1.0).abs() < 1e-6, "sum={sum}");
            for bw in infs {
                assert!(bw.bone_index < 6 && bw.weight > 0.0 && bw.weight.is_finite());
            }
        }
        // Orphan v2 & v3 must be rebound onto owning slot's parent bone (bone 1)
        assert_eq!(fixed_m.weights[2][0].bone_index, 1);
        assert_eq!(fixed_m.weights[3][0].bone_index, 1);
    }

    #[test]
    fn fix_mesh_weights_heals_named_skins_and_merges_duplicate_bone_entries() {
        use crate::constraints::ConstraintRig;
        use crate::skeleton::{Skin, SlotData};

        let mut s = SkeletonData::new("multi_skin");
        let b0 = s.add_bone(BoneData::new("root", None));
        let b1 = s.add_bone(BoneData::new("arm", Some(b0)).with_pos(15.0, 0.0));
        s.add_slot(SlotData::new("sleeve", b1));
        s.compute_bind_poses();

        let mut alt = Skin::new("alt");
        alt.insert(
            "sleeve",
            Attachment::Mesh(MeshAttachment {
                name: "sleeve_alt".into(),
                region_name: "sleeve_alt".into(),
                width: 20.0,
                height: 20.0,
                vertices: vec![Vec2::new(0.0, 0.0), Vec2::new(20.0, 0.0), Vec2::new(10.0, 20.0)],
                uvs: vec![Vec2::ZERO, Vec2::new(1.0, 0.0), Vec2::new(0.5, 1.0)],
                triangles: vec![[0, 1, 2]],
                hull_len: 3,
                weights: vec![
                    // Duplicate bone_index=1 entries summing to 0.5 -> merge & normalize to 1.0
                    vec![
                        BoneWeight { bone_index: b1, bind_local: Vec2::new(2.0, 0.0), weight: 0.25 },
                        BoneWeight { bone_index: b1, bind_local: Vec2::new(4.0, 0.0), weight: 0.25 },
                    ],
                    vec![BoneWeight { bone_index: b0, bind_local: Vec2::ZERO, weight: 2.0 }],
                    vec![BoneWeight { bone_index: b1, bind_local: Vec2::ZERO, weight: 1.0 }],
                ],
                skinning: SkinningMode::Lbs,
                blendshapes: Vec::new(),
                color: Color::WHITE,
            }),
        );
        s.add_skin(alt);
        let mut rig = RigAsset {
            skeleton: s,
            constraints: ConstraintRig::default(),
            physics_chains: Vec::new(),
            animations: Vec::new(),
        };

        assert!(!audit_skinning_qa(&rig, 4).passed);
        let fix = fix_mesh_weights(&mut rig, 4);
        assert_eq!(fix.fixed_meshes, 1);
        assert!(audit_skinning_qa(&rig, 4).passed);
        let Some(Attachment::Mesh(m)) = rig.skeleton.skins[0].get("sleeve", "sleeve_alt") else {
            panic!("missing named skin mesh");
        };
        assert_eq!(m.weights[0].len(), 1);
        assert!((m.weights[0][0].weight - 1.0).abs() < 1e-6);
        assert!((m.weights[0][0].bind_local.x - 3.0).abs() < 1e-5);
    }

    #[test]
    fn audit_skinning_qa_passes_clean_mesh_and_serializes_json() {
        use crate::constraints::ConstraintRig;
        use crate::skeleton::SlotData;

        let (mut s, m) = make_bar_mesh_and_two_bone_rig(SkinningMode::Dqs);
        s.add_slot(SlotData::new("bar", 0));
        s.default_skin.insert("bar", Attachment::Mesh(m));
        let rig = RigAsset {
            skeleton: s,
            constraints: ConstraintRig::default(),
            physics_chains: Vec::new(),
            animations: Vec::new(),
        };
        let qa = audit_skinning_qa(&rig, 4);
        assert!(qa.passed, "clean CDT+heat mesh must pass QA: {}", qa.format_human());
        let j = qa.to_json().to_json_string(false);
        assert!(j.contains("\"passed\":true"));
        assert!(j.contains("\"maxInfluences\":4"));
    }
}
