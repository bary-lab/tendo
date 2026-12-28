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
        JsonValue::obj(vec![
            ("slot", JsonValue::String(self.slot.clone())),
            ("attachment", JsonValue::String(self.attachment.clone())),
            (
                "convertedFromRegion",
                JsonValue::Bool(self.converted_from_region),
            ),
            ("vertices", JsonValue::int(self.vertex_count as i64)),
            ("triangles", JsonValue::int(self.triangle_count as i64)),
            ("hullLen", JsonValue::int(self.hull_len as i64)),
            ("bones", JsonValue::int(self.bone_count as i64)),
            ("maxInfluences", JsonValue::int(self.max_influences as i64)),
            ("avgInfluences", JsonValue::num(self.avg_influences)),
        ])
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
}
