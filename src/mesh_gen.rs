//! Automatic 2D mesh generation from transparent RGBA layers:
//! 1. Alpha mask extraction + anti-clipping morphological dilation
//! 2. Marching Squares closed contour tracing
//! 3. Closed-polygon Ramer-Douglas-Peucker (RDP) simplification + boundary resampling
//! 4. Hexagonal interior Steiner point generation
//! 5. Bowyer-Watson Delaunay triangulation + Sloan constraint edge recovery (CDT) + exterior pruning

use crate::image::RgbaImage;
use crate::math::{
    Aabb, RAD_TO_DEG, Vec2, incircle, orient2d, point_segment_distance, segments_properly_intersect,
};

#[derive(Debug, Clone)]
pub struct MeshGenConfig {
    /// Minimum alpha value `[0..=255]` considered opaque.
    pub alpha_threshold: u8,
    /// Dilate opaque mask by this many pixels to enclose semi-transparent AA fringes.
    pub dilate_px: u32,
    /// RDP simplification tolerance in pixels.
    pub rdp_epsilon: f32,
    /// Maximum boundary edge length in pixels (subdivides long straight spans for smooth bending).
    pub max_edge_len: f32,
    /// Interior hexagonal grid spacing in pixels.
    pub interior_spacing: f32,
}

impl Default for MeshGenConfig {
    fn default() -> Self {
        Self {
            alpha_threshold: 12,
            dilate_px: 2,
            rdp_epsilon: 2.0,
            max_edge_len: 18.0,
            interior_spacing: 18.0,
        }
    }
}

/// Generated CDT mesh in pixel coordinates `(0..width, 0..height)` with top-left origin.
#[derive(Debug, Clone)]
pub struct GeneratedMesh {
    /// Vertex positions in image pixel coordinates (`0..hull_len` are outer hull vertices, CCW).
    pub vertices: Vec<Vec2>,
    /// Normalized UVs in `[0, 1]` (top-left origin).
    pub uvs: Vec<Vec2>,
    /// CCW triangle indices.
    pub triangles: Vec<[u32; 3]>,
    /// Count of outer boundary hull vertices at the front of `vertices`.
    pub hull_len: usize,
}

/// Quantitative CDT quality metrics for unit testing and `eval`.
#[derive(Debug, Clone)]
pub struct MeshQuality {
    pub vertex_count: usize,
    pub triangle_count: usize,
    pub hull_len: usize,
    pub min_angle_deg: f32,
    pub inverted_triangles: usize,
    pub missing_hull_edges: usize,
    pub total_area: f32,
}

impl GeneratedMesh {
    pub fn evaluate_quality(&self) -> MeshQuality {
        let mut min_angle = 180.0f32;
        let mut inverted = 0usize;
        let mut total_area = 0.0f32;
        let mut edge_set: Vec<(u32, u32)> = Vec::with_capacity(self.triangles.len() * 3);

        for &[i0, i1, i2] in &self.triangles {
            let a = self.vertices[i0 as usize];
            let b = self.vertices[i1 as usize];
            let c = self.vertices[i2 as usize];
            let area2 = orient2d(a, b, c);
            if area2 <= 1e-6 {
                inverted += 1;
            }
            total_area += (area2.abs() * 0.5) as f32;

            for &(u, v) in &[(i0, i1), (i1, i2), (i2, i0)] {
                edge_set.push((u.min(v), u.max(v)));
            }

            let ang = |p: Vec2, q: Vec2, r: Vec2| -> f32 {
                let u = (q - p).normalized();
                let v = (r - p).normalized();
                u.dot(v).clamp(-1.0, 1.0).acos() * RAD_TO_DEG
            };
            min_angle = min_angle
                .min(ang(a, b, c))
                .min(ang(b, c, a))
                .min(ang(c, a, b));
        }

        crate::math::compact_sort(&mut edge_set);
        edge_set.dedup();
        let mut missing_hull = 0usize;
        if self.hull_len >= 3 {
            for i in 0..self.hull_len {
                let u = i as u32;
                let v = ((i + 1) % self.hull_len) as u32;
                if edge_set.binary_search(&(u.min(v), u.max(v))).is_err() {
                    missing_hull += 1;
                }
            }
        }

        MeshQuality {
            vertex_count: self.vertices.len(),
            triangle_count: self.triangles.len(),
            hull_len: self.hull_len,
            min_angle_deg: if self.triangles.is_empty() { 0.0 } else { min_angle },
            inverted_triangles: inverted,
            missing_hull_edges: missing_hull,
            total_area,
        }
    }
}

/// Generate a high-quality Constrained Delaunay Triangulated mesh from a transparent RGBA image.
pub fn generate_mesh_from_image(img: &RgbaImage, cfg: &MeshGenConfig) -> GeneratedMesh {
    let w = img.width as usize;
    let h = img.height as usize;
    if w < 2 || h < 2 {
        return fallback_quad_mesh(img.width as f32, img.height as f32);
    }

    // 1. Build padded binary mask and dilate
    let pad = (cfg.dilate_px as usize) + 2;
    let mw = w + pad * 2;
    let mh = h + pad * 2;
    let mut mask = vec![false; mw * mh];
    let mut any_opaque = false;
    for y in 0..h {
        for x in 0..w {
            if img.get_pixel(x as u32, y as u32)[3] > cfg.alpha_threshold {
                mask[(y + pad) * mw + (x + pad)] = true;
                any_opaque = true;
            }
        }
    }
    if !any_opaque {
        return fallback_quad_mesh(img.width as f32, img.height as f32);
    }

    // Dilate mask (Chebyshev/octagonal dilation) to keep AA edges inside silhouette
    for _ in 0..cfg.dilate_px {
        let prev = mask.clone();
        for y in 1..(mh - 1) {
            for x in 1..(mw - 1) {
                if prev[y * mw + x] {
                    continue;
                }
                let hit = prev[(y - 1) * mw + x]
                    || prev[(y + 1) * mw + x]
                    || prev[y * mw + (x - 1)]
                    || prev[y * mw + (x + 1)]
                    || prev[(y - 1) * mw + (x - 1)]
                    || prev[(y - 1) * mw + (x + 1)]
                    || prev[(y + 1) * mw + (x - 1)]
                    || prev[(y + 1) * mw + (x + 1)];
                if hit {
                    mask[y * mw + x] = true;
                }
            }
        }
    }

    // 2. Marching Squares contour extraction (preserving ALL disconnected outer islands!)
    let loops = marching_squares_contours(&mask, mw, mh);
    if loops.is_empty() {
        return fallback_quad_mesh(img.width as f32, img.height as f32);
    }

    // Collect positive-area outer island loops sorted largest-first, discarding tiny speckle
    // dust (< 12 px^2) and hole contours enclosed inside a larger island.
    let mut islands: Vec<(f64, Vec<Vec2>)> = loops
        .into_iter()
        .filter_map(|lp| {
            let a = polygon_signed_area(&lp);
            if a >= 12.0 { Some((a, lp)) } else { None }
        })
        .collect();
    crate::math::compact_sort_by(&mut islands, |a, b| b.0.total_cmp(&a.0));

    let mut outer_islands: Vec<Vec<Vec2>> = Vec::new();
    for (_area, lp) in islands {
        let probe = lp[0];
        let enclosed = outer_islands
            .iter()
            .any(|parent| point_in_polygon(probe, parent));
        if !enclosed {
            outer_islands.push(lp);
            if outer_islands.len() >= 12 {
                break;
            }
        }
    }
    if outer_islands.is_empty() {
        return fallback_quad_mesh(img.width as f32, img.height as f32);
    }

    // 3 & 4. Triangulate EACH disconnected island independently with curvature-adaptive CDT
    // and merge into one unified mesh — ZERO empty-space bridge triangles between islands!
    let mut all_verts: Vec<Vec2> = Vec::new();
    let mut all_tris: Vec<[u32; 3]> = Vec::new();
    let mut primary_hull_len = 0usize;

    for (island_idx, mut contour) in outer_islands.into_iter().enumerate() {
        for p in &mut contour {
            p.x = (p.x - pad as f32).clamp(0.0, img.width as f32);
            p.y = (p.y - pad as f32).clamp(0.0, img.height as f32);
        }
        if polygon_signed_area(&contour) < 0.0 {
            contour.reverse();
        }
        let mut hull = rdp_simplify_closed(&contour, cfg.rdp_epsilon);
        hull = clean_polygon(&hull, 0.75, true);
        hull = subdivide_polygon_adaptive(&hull, cfg.max_edge_len.max(4.0));
        hull = clean_polygon(&hull, 0.5, false);

        if hull.len() < 3 || polygon_signed_area(&hull).abs() < 4.0 {
            continue;
        }
        if polygon_signed_area(&hull) < 0.0 {
            hull.reverse();
        }
        if polygon_has_self_intersection(&hull) {
            hull = subdivide_polygon_adaptive(&convex_hull_ccw(&hull), cfg.max_edge_len.max(4.0));
        }

        let (iverts, itris, ihull_len) = triangulate_polygon_cdt(&hull, cfg.interior_spacing);
        if itris.is_empty() {
            continue;
        }

        let base = all_verts.len() as u32;
        if island_idx == 0 {
            primary_hull_len = ihull_len;
        }
        all_verts.extend(iverts);
        for [a, b, c] in itris {
            all_tris.push([base + a, base + b, base + c]);
        }
    }

    if all_tris.is_empty() {
        return fallback_quad_mesh(img.width as f32, img.height as f32);
    }

    let inv_w = 1.0 / (img.width.max(1) as f32);
    let inv_h = 1.0 / (img.height.max(1) as f32);
    let uvs = all_verts
        .iter()
        .map(|&p| Vec2::new((p.x * inv_w).clamp(0.0, 1.0), (p.y * inv_h).clamp(0.0, 1.0)))
        .collect();

    GeneratedMesh {
        vertices: all_verts,
        uvs,
        triangles: all_tris,
        hull_len: primary_hull_len,
    }
}

fn fallback_quad_mesh(w: f32, h: f32) -> GeneratedMesh {
    let vertices = vec![
        Vec2::new(0.0, 0.0),
        Vec2::new(w, 0.0),
        Vec2::new(w, h),
        Vec2::new(0.0, h),
    ];
    let uvs = vec![
        Vec2::new(0.0, 0.0),
        Vec2::new(1.0, 0.0),
        Vec2::new(1.0, 1.0),
        Vec2::new(0.0, 1.0),
    ];
    let triangles = vec![[0, 1, 2], [0, 2, 3]];
    GeneratedMesh {
        vertices,
        uvs,
        triangles,
        hull_len: 4,
    }
}

/// Extract closed contours from a binary grid using Marching Squares.
pub fn marching_squares_contours(mask: &[bool], w: usize, h: usize) -> Vec<Vec<Vec2>> {
    // Directed edge segments on cell borders (quantized to half-integer coordinates * 2)
    // Edge midpoints:
    // Top:    (2x+1, 2y)
    // Right:  (2x+2, 2y+1)
    // Bottom: (2x+1, 2y+2)
    // Left:   (2x,   2y+1)
    type GridPt = (i32, i32);
    let mut segs: Vec<(GridPt, GridPt)> = Vec::new();

    let mut add_seg = |a: GridPt, b: GridPt| {
        segs.push((a, b));
    };

    for y in 0..(h - 1) {
        for x in 0..(w - 1) {
            let tl = mask[y * w + x] as u8;
            let tr = mask[y * w + (x + 1)] as u8;
            let br = mask[(y + 1) * w + (x + 1)] as u8;
            let bl = mask[(y + 1) * w + x] as u8;
            let code = (tl << 3) | (tr << 2) | (br << 1) | bl;
            if code == 0 || code == 15 {
                continue;
            }
            let xi = x as i32;
            let yi = y as i32;
            let top = (2 * xi + 1, 2 * yi);
            let right = (2 * xi + 2, 2 * yi + 1);
            let bot = (2 * xi + 1, 2 * yi + 2);
            let left = (2 * xi, 2 * yi + 1);

            // Keep solid interior to the LEFT of directed segments (CCW in Y-down image coordinates).
            match code {
                1 => add_seg(left, bot),
                2 => add_seg(bot, right),
                3 => add_seg(left, right),
                4 => add_seg(right, top),
                5 => {
                    add_seg(left, top);
                    add_seg(right, bot);
                }
                6 => add_seg(bot, top),
                7 => add_seg(left, top),
                8 => add_seg(top, left),
                9 => add_seg(top, bot),
                10 => {
                    add_seg(top, right);
                    add_seg(bot, left);
                }
                11 => add_seg(top, right),
                12 => add_seg(right, left),
                13 => add_seg(right, bot),
                14 => add_seg(bot, left),
                _ => {}
            }
        }
    }

    crate::math::compact_sort(&mut segs);
    let n_segs = segs.len();
    let mut visited = vec![false; n_segs];
    let mut loops = Vec::new();

    for start_i in 0..n_segs {
        if visited.get(start_i).copied().unwrap_or(true) {
            continue;
        }
        let Some(&(start, first_next)) = segs.get(start_i) else {
            continue;
        };
        let mut poly = Vec::new();
        let mut cur_idx = start_i;
        let mut cur = start;
        let mut nxt = first_next;
        let max_steps = n_segs + 8;
        for _ in 0..max_steps {
            if let Some(v) = visited.get_mut(cur_idx) {
                *v = true;
            }
            poly.push(Vec2::new(cur.0 as f32 * 0.5, cur.1 as f32 * 0.5));
            if nxt == start {
                break;
            }
            cur = nxt;
            let mut idx = segs.partition_point(|&(a, _)| a < cur);
            let mut found = None;
            while let Some(&(a, b)) = segs.get(idx) {
                if a != cur {
                    break;
                }
                if !visited.get(idx).copied().unwrap_or(true) {
                    found = Some((idx, b));
                    break;
                }
                idx += 1;
            }
            if let Some((ni, cand)) = found {
                cur_idx = ni;
                nxt = cand;
            } else {
                break;
            }
        }
        if poly.len() >= 3 {
            loops.push(poly);
        }
    }
    loops
}

pub fn polygon_signed_area(poly: &[Vec2]) -> f64 {
    let n = poly.len();
    if n < 3 {
        return 0.0;
    }
    let mut sum = 0.0f64;
    for i in 0..n {
        let a = poly[i];
        let b = poly[(i + 1) % n];
        sum += (a.x as f64) * (b.y as f64) - (b.x as f64) * (a.y as f64);
    }
    sum * 0.5
}

/// Ramer-Douglas-Peucker simplification for a closed polygon.
pub fn rdp_simplify_closed(poly: &[Vec2], epsilon: f32) -> Vec<Vec2> {
    let n = poly.len();
    if n <= 4 || epsilon <= 0.0 {
        return poly.to_vec();
    }
    // Split closed loop at the farthest pair of vertices for symmetric simplification
    let mut best_a = 0usize;
    let mut best_b = n / 2;
    let mut max_d2 = -1.0f32;
    for i in 0..n {
        let d2 = poly[0].distance_sq(poly[i]);
        if d2 > max_d2 {
            max_d2 = d2;
            best_a = i;
        }
    }
    max_d2 = -1.0;
    for i in 0..n {
        let d2 = poly[best_a].distance_sq(poly[i]);
        if d2 > max_d2 {
            max_d2 = d2;
            best_b = i;
        }
    }
    if best_a == best_b {
        return poly.to_vec();
    }
    let (i0, i1) = if best_a < best_b {
        (best_a, best_b)
    } else {
        (best_b, best_a)
    };

    let chain1: Vec<Vec2> = poly[i0..=i1].to_vec();
    let mut chain2: Vec<Vec2> = poly[i1..].to_vec();
    chain2.extend_from_slice(&poly[..=i0]);

    let s1 = rdp_open(&chain1, epsilon);
    let s2 = rdp_open(&chain2, epsilon);

    let mut out = Vec::with_capacity(s1.len() + s2.len());
    out.extend_from_slice(&s1[..s1.len().saturating_sub(1)]);
    out.extend_from_slice(&s2[..s2.len().saturating_sub(1)]);
    out
}

fn rdp_open(pts: &[Vec2], eps: f32) -> Vec<Vec2> {
    if pts.len() <= 2 {
        return pts.to_vec();
    }
    let a = pts[0];
    let b = pts[pts.len() - 1];
    let mut max_d = -1.0f32;
    let mut max_idx = 0usize;
    for (i, &p) in pts.iter().enumerate().take(pts.len() - 1).skip(1) {
        let d = point_segment_distance(p, a, b);
        if d > max_d {
            max_d = d;
            max_idx = i;
        }
    }
    if max_d > eps {
        let mut left = rdp_open(&pts[..=max_idx], eps);
        let right = rdp_open(&pts[max_idx..], eps);
        left.pop();
        left.extend_from_slice(&right);
        left
    } else {
        vec![a, b]
    }
}

fn clean_polygon(poly: &[Vec2], min_dist: f32, drop_collinear: bool) -> Vec<Vec2> {
    let mut out: Vec<Vec2> = Vec::with_capacity(poly.len());
    for &p in poly {
        if out.last().is_none_or(|&prev| prev.distance(p) >= min_dist) {
            out.push(p);
        }
    }
    while out.len() > 2
        && let (Some(&first), Some(&last)) = (out.first(), out.last())
        && first.distance(last) < min_dist
    {
        out.pop();
    }
    if !drop_collinear {
        return out;
    }
    // Remove strictly collinear spikes
    let mut cleaned = Vec::with_capacity(out.len());
    let n = out.len();
    for i in 0..n {
        let prev = out[(i + n - 1) % n];
        let cur = out[i];
        let next = out[(i + 1) % n];
        if orient2d(prev, cur, next).abs() > 1e-4 {
            cleaned.push(cur);
        }
    }
    cleaned
}

/// Curvature-adaptive boundary subdivision: refines edges adjacent to sharp bends (`> 32°`)
/// to `0.65 * max_len` for silky bending joints while keeping flat spans economical.
fn subdivide_polygon_adaptive(poly: &[Vec2], max_len: f32) -> Vec<Vec2> {
    let n = poly.len();
    if n < 3 {
        return poly.to_vec();
    }
    // Estimate turning angle at each vertex
    let mut turn_deg = vec![0.0f32; n];
    for i in 0..n {
        let prev = poly[(i + n - 1) % n];
        let cur = poly[i];
        let next = poly[(i + 1) % n];
        let e0 = (cur - prev).normalized();
        let e1 = (next - cur).normalized();
        let dot = e0.dot(e1).clamp(-1.0, 1.0);
        turn_deg[i] = dot.acos() * RAD_TO_DEG;
    }

    let mut out = Vec::with_capacity(n * 2);
    for i in 0..n {
        let j = (i + 1) % n;
        let a = poly[i];
        let b = poly[j];
        out.push(a);
        let d = a.distance(b);
        let sharp = turn_deg[i].max(turn_deg[j]) > 32.0;
        let limit = if sharp {
            (max_len * 0.65).max(3.5)
        } else {
            max_len
        };
        if d > limit {
            let segs = (d / limit).ceil() as usize;
            for k in 1..segs {
                out.push(a.lerp(b, k as f32 / segs as f32));
            }
        }
    }
    out
}

#[inline(never)]
pub(crate) fn convex_hull_ccw(points: &[Vec2]) -> Vec<Vec2> {
    if points.len() <= 3 {
        return points.to_vec();
    }
    let mut pts = points.to_vec();
    crate::math::compact_sort_by(&mut pts, |a, b| {
        a.x.total_cmp(&b.x).then_with(|| a.y.total_cmp(&b.y))
    });
    pts.dedup_by(|a, b| a.distance_sq(*b) < 1e-6);
    if pts.len() <= 3 {
        return pts;
    }

    let mut lower: Vec<Vec2> = Vec::new();
    for &p in &pts {
        while lower.len() >= 2
            && orient2d(lower[lower.len() - 2], lower[lower.len() - 1], p) <= 1e-7
        {
            lower.pop();
        }
        lower.push(p);
    }
    let mut upper: Vec<Vec2> = Vec::new();
    for &p in pts.iter().rev() {
        while upper.len() >= 2
            && orient2d(upper[upper.len() - 2], upper[upper.len() - 1], p) <= 1e-7
        {
            upper.pop();
        }
        upper.push(p);
    }
    lower.pop();
    upper.pop();
    lower.extend(upper);
    lower
}

pub(crate) fn polygon_has_self_intersection(poly: &[Vec2]) -> bool {
    let n = poly.len();
    for i in 0..n {
        let a = poly[i];
        let b = poly[(i + 1) % n];
        for j in (i + 2)..n {
            if i == 0 && j == n - 1 {
                continue;
            }
            let c = poly[j];
            let d = poly[(j + 1) % n];
            if segments_properly_intersect(a, b, c, d) {
                return true;
            }
        }
    }
    false
}

/// Robust even-odd ray-casting point-in-polygon test.
pub fn point_in_polygon(p: Vec2, poly: &[Vec2]) -> bool {
    let n = poly.len();
    let mut inside = false;
    let mut j = n - 1;
    for i in 0..n {
        let pi = poly[i];
        let pj = poly[j];
        let cond = (pi.y > p.y) != (pj.y > p.y);
        if cond {
            let x_int = (pj.x - pi.x) * (p.y - pi.y) / (pj.y - pi.y) + pi.x;
            if p.x < x_int {
                inside = !inside;
            }
        }
        j = i;
    }
    inside
}

/// Full Constrained Delaunay Triangulation (CDT) of a simple CCW polygon with hexagonal Steiner
/// interior point refinement. Returns `(vertices, triangles, hull_len)`.
pub fn triangulate_polygon_cdt(
    hull_ccw: &[Vec2],
    interior_spacing: f32,
) -> (Vec<Vec2>, Vec<[u32; 3]>, usize) {
    let hull_len = hull_ccw.len();
    if hull_len < 3 {
        return (Vec::new(), Vec::new(), 0);
    }

    let mut vertices = hull_ccw.to_vec();

    // Generate well-spaced hexagonal Steiner interior points inside the polygon
    if interior_spacing > 2.0 {
        let mut aabb = Aabb::EMPTY;
        for &p in hull_ccw {
            aabb.include(p);
        }
        let step_x = interior_spacing;
        let step_y = interior_spacing * 0.866_025_4;
        let min_clear = interior_spacing * 0.42;

        let mut row = 0usize;
        let mut y = aabb.min.y + step_y * 0.5;
        while y < aabb.max.y {
            let x_off = if row % 2 == 1 { step_x * 0.5 } else { 0.0 };
            let mut x = aabb.min.x + step_x * 0.5 + x_off;
            while x < aabb.max.x {
                let p = Vec2::new(x, y);
                if point_in_polygon(p, hull_ccw) {
                    let mut too_close = false;
                    for i in 0..hull_len {
                        let a = hull_ccw[i];
                        let b = hull_ccw[(i + 1) % hull_len];
                        if point_segment_distance(p, a, b) < min_clear {
                            too_close = true;
                            break;
                        }
                    }
                    if !too_close {
                        vertices.push(p);
                    }
                }
                x += step_x;
            }
            y += step_y;
            row += 1;
        }
    }

    // 1. Bowyer-Watson unconstrained Delaunay triangulation
    let mut tris = bowyer_watson(&vertices);

    // 2. Sorted constraint edge list (all hull polygon edges)
    let mut constrained_edges: Vec<(u32, u32)> = Vec::with_capacity(hull_len);
    for i in 0..hull_len {
        let u = i as u32;
        let v = ((i + 1) % hull_len) as u32;
        constrained_edges.push((u.min(v), u.max(v)));
    }
    crate::math::compact_sort(&mut constrained_edges);
    constrained_edges.dedup();

    // 3. Sloan's edge-flip recovery for any missing hull constraint edges
    for i in 0..hull_len {
        let u = i as u32;
        let v = ((i + 1) % hull_len) as u32;
        enforce_constraint_edge(&vertices, &mut tris, u, v, &constrained_edges);
    }

    // 4. Prune exterior triangles whose centroids lie outside the hull polygon
    let mut interior_tris: Vec<[u32; 3]> = Vec::with_capacity(tris.len());
    for mut t in tris {
        let a = vertices[t[0] as usize];
        let b = vertices[t[1] as usize];
        let c = vertices[t[2] as usize];
        let area2 = orient2d(a, b, c);
        if area2.abs() < 1e-6 {
            continue;
        }
        if area2 < 0.0 {
            t.swap(1, 2);
        }
        let centroid = (a + b + c) * (1.0 / 3.0);
        if point_in_polygon(centroid, hull_ccw) {
            interior_tris.push(t);
        }
    }

    // 5. Laplacian interior smoothing + constrained Delaunay legalization for high min-angle
    smooth_interior_vertices(&mut vertices, &interior_tris, hull_len, 2);
    legalize_interior_edges(&vertices, &mut interior_tris, &constrained_edges);

    (vertices, interior_tris, hull_len)
}

/// Safe Laplacian smoothing on interior vertices only (`hull_len..vertices.len()`),
/// rejecting any move that would invert or degenerate an incident triangle.
fn smooth_interior_vertices(
    verts: &mut [Vec2],
    tris: &[[u32; 3]],
    hull_len: usize,
    passes: usize,
) {
    let n = verts.len();
    if n <= hull_len {
        return;
    }
    let mut adj_verts: Vec<Vec<usize>> = vec![Vec::new(); n];
    let mut adj_tris: Vec<Vec<usize>> = vec![Vec::new(); n];
    for (ti, &[a, b, c]) in tris.iter().enumerate() {
        let (ia, ib, ic) = (a as usize, b as usize, c as usize);
        for &(u, v) in &[(ia, ib), (ib, ic), (ic, ia)] {
            if !adj_verts[u].contains(&v) {
                adj_verts[u].push(v);
            }
            if !adj_verts[v].contains(&u) {
                adj_verts[v].push(u);
            }
        }
        adj_tris[ia].push(ti);
        adj_tris[ib].push(ti);
        adj_tris[ic].push(ti);
    }

    for _ in 0..passes {
        for vi in hull_len..n {
            if adj_verts[vi].is_empty() {
                continue;
            }
            let mut avg = Vec2::ZERO;
            for &nb in &adj_verts[vi] {
                avg += verts[nb];
            }
            avg = avg * (1.0 / adj_verts[vi].len() as f32);
            let old = verts[vi];
            let cand = old.lerp(avg, 0.5);
            verts[vi] = cand;
            let valid = adj_tris[vi].iter().all(|&ti| {
                let [a, b, c] = tris[ti];
                orient2d(verts[a as usize], verts[b as usize], verts[c as usize]) > 1e-3
            });
            if !valid {
                verts[vi] = old;
            }
        }
    }
}

/// Bowyer-Watson incremental 2D Delaunay triangulation returning CCW triangles.
fn bowyer_watson(points: &[Vec2]) -> Vec<[u32; 3]> {
    let n = points.len();
    if n < 3 {
        return Vec::new();
    }
    let mut aabb = Aabb::EMPTY;
    for &p in points {
        aabb.include(p);
    }
    let cx = (aabb.min.x + aabb.max.x) * 0.5;
    let cy = (aabb.min.y + aabb.max.y) * 0.5;
    let span = aabb.width().max(aabb.height()).max(10.0) * 10.0;

    // Super-triangle vertices appended at indices n, n+1, n+2
    let mut all_pts = points.to_vec();
    let s0 = n as u32;
    let s1 = (n + 1) as u32;
    let s2 = (n + 2) as u32;
    all_pts.push(Vec2::new(cx - 2.0 * span, cy - span));
    all_pts.push(Vec2::new(cx + 2.0 * span, cy - span));
    all_pts.push(Vec2::new(cx, cy + 2.5 * span));

    let mut tris: Vec<[u32; 3]> = vec![[s0, s1, s2]];

    for p_idx in 0..n {
        let p = all_pts[p_idx];
        let mut bad = Vec::new();
        for (ti, &[a, b, c]) in tris.iter().enumerate() {
            if incircle(all_pts[a as usize], all_pts[b as usize], all_pts[c as usize], p) > 1e-9 {
                bad.push(ti);
            }
        }
        if bad.is_empty() {
            continue;
        }

        // Count undirected edges of bad triangles to find the cavity boundary polygon
        let mut edge_counts: Vec<((u32, u32), usize)> = Vec::with_capacity(bad.len() * 3);
        for &ti in &bad {
            let [a, b, c] = tris[ti];
            for &(u, v) in &[(a, b), (b, c), (c, a)] {
                let key = (u.min(v), u.max(v));
                if let Some((_, cnt)) = edge_counts.iter_mut().find(|(k, _)| *k == key) {
                    *cnt += 1;
                } else {
                    edge_counts.push((key, 1));
                }
            }
        }
        let mut boundary_edges = Vec::new();
        for &ti in &bad {
            let [a, b, c] = tris[ti];
            for &(u, v) in &[(a, b), (b, c), (c, a)] {
                let key = (u.min(v), u.max(v));
                if edge_counts.iter().any(|&(k, cnt)| k == key && cnt == 1) {
                    boundary_edges.push((u, v));
                }
            }
        }

        // Remove bad triangles in descending order
        for &ti in bad.iter().rev() {
            tris.swap_remove(ti);
        }

        // Re-triangulate cavity with point p_idx
        for (u, v) in boundary_edges {
            let mut t = [u, v, p_idx as u32];
            if orient2d(all_pts[t[0] as usize], all_pts[t[1] as usize], all_pts[t[2] as usize]) < 0.0
            {
                t.swap(1, 2);
            }
            tris.push(t);
        }
    }

    // Strip any triangle referencing super-triangle vertices
    let limit = n as u32;
    tris.retain(|&[a, b, c]| a < limit && b < limit && c < limit);
    tris
}

fn edge_exists(tris: &[[u32; 3]], u: u32, v: u32) -> bool {
    let key = (u.min(v), u.max(v));
    tris.iter().any(|&[a, b, c]| {
        (a.min(b), a.max(b)) == key
            || (b.min(c), b.max(c)) == key
            || (c.min(a), c.max(a)) == key
    })
}

fn find_adjacent_pair(tris: &[[u32; 3]], e0: u32, e1: u32) -> Option<(usize, u32, usize, u32)> {
    let key = (e0.min(e1), e0.max(e1));
    let mut found: Vec<(usize, u32)> = Vec::with_capacity(2);
    for (ti, &[a, b, c]) in tris.iter().enumerate() {
        if (a.min(b), a.max(b)) == key {
            found.push((ti, c));
        } else if (b.min(c), b.max(c)) == key {
            found.push((ti, a));
        } else if (c.min(a), c.max(a)) == key {
            found.push((ti, b));
        }
    }
    if found.len() == 2 {
        Some((found[0].0, found[0].1, found[1].0, found[1].1))
    } else {
        None
    }
}

fn is_strictly_convex_quad(pts: &[Vec2], e0: u32, e1: u32, opp0: u32, opp1: u32) -> bool {
    // Diagonal (opp0, opp1) must strictly intersect (e0, e1)
    segments_properly_intersect(
        pts[e0 as usize],
        pts[e1 as usize],
        pts[opp0 as usize],
        pts[opp1 as usize],
    )
}

fn make_ccw_tri(pts: &[Vec2], a: u32, b: u32, c: u32) -> [u32; 3] {
    if orient2d(pts[a as usize], pts[b as usize], pts[c as usize]) >= 0.0 {
        [a, b, c]
    } else {
        [a, c, b]
    }
}

/// Sloan's algorithm: recover missing constrained edge `(u, v)` by flipping intersecting diagonals.
fn enforce_constraint_edge(
    pts: &[Vec2],
    tris: &mut [[u32; 3]],
    u: u32,
    v: u32,
    constrained: &[(u32, u32)],
) {
    if edge_exists(tris, u, v) {
        return;
    }
    let pu = pts[u as usize];
    let pv = pts[v as usize];

    // Collect all triangulation edges properly crossing segment (u, v)
    let mut crossing: Vec<(u32, u32)> = Vec::new();
    let mut seen: Vec<(u32, u32)> = Vec::new();
    for &[a, b, c] in tris.iter() {
        for &(e0, e1) in &[(a, b), (b, c), (c, a)] {
            let key = (e0.min(e1), e0.max(e1));
            if !seen.contains(&key) {
                seen.push(key);
                if constrained.binary_search(&key).is_err()
                    && e0 != u
                    && e0 != v
                    && e1 != u
                    && e1 != v
                    && segments_properly_intersect(pu, pv, pts[e0 as usize], pts[e1 as usize])
                {
                    crossing.push(key);
                }
            }
        }
    }

    let mut guard = 0usize;
    let max_iters = crossing.len() * crossing.len() + 64;
    while !crossing.is_empty() && guard < max_iters {
        guard += 1;
        let (e0, e1) = crossing.remove(0);
        let Some((t0, opp0, t1, opp1)) = find_adjacent_pair(tris, e0, e1) else {
            continue;
        };
        if !is_strictly_convex_quad(pts, e0, e1, opp0, opp1) {
            crossing.push((e0, e1));
            continue;
        }
        // Flip diagonal (e0, e1) -> (opp0, opp1)
        tris[t0] = make_ccw_tri(pts, opp0, opp1, e0);
        tris[t1] = make_ccw_tri(pts, opp0, opp1, e1);

        if opp0 != u
            && opp0 != v
            && opp1 != u
            && opp1 != v
            && segments_properly_intersect(pu, pv, pts[opp0 as usize], pts[opp1 as usize])
        {
            crossing.push((opp0.min(opp1), opp0.max(opp1)));
        }
    }
}

/// Edge-flip interior non-constrained diagonals violating the Delaunay empty-circumcircle test.
fn legalize_interior_edges(
    pts: &[Vec2],
    tris: &mut [[u32; 3]],
    constrained: &[(u32, u32)],
) {
    for _pass in 0..16 {
        let mut flipped = false;
        let mut checked: Vec<(u32, u32)> = Vec::new();
        let snapshot = tris.to_vec();
        for &[a, b, c] in &snapshot {
            for &(e0, e1) in &[(a, b), (b, c), (c, a)] {
                let key = (e0.min(e1), e0.max(e1));
                if constrained.binary_search(&key).is_ok() {
                    continue;
                }
                match checked.binary_search(&key) {
                    Ok(_) => continue,
                    Err(pos) => checked.insert(pos, key),
                }
                let Some((t0, opp0, t1, opp1)) = find_adjacent_pair(tris, e0, e1) else {
                    continue;
                };
                if !is_strictly_convex_quad(pts, e0, e1, opp0, opp1) {
                    continue;
                }
                let tri0 = tris[t0];
                let in_c = incircle(
                    pts[tri0[0] as usize],
                    pts[tri0[1] as usize],
                    pts[tri0[2] as usize],
                    pts[opp1 as usize],
                );
                if in_c > 1e-6 {
                    tris[t0] = make_ccw_tri(pts, opp0, opp1, e0);
                    tris[t1] = make_ccw_tri(pts, opp0, opp1, e1);
                    flipped = true;
                }
            }
        }
        if !flipped {
            break;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cdt_on_concave_l_shape_preserves_hull_and_zero_flips() {
        // Concave L-shaped silhouette in an 80x80 RGBA image
        let mut img = RgbaImage::new(80, 80);
        for y in 10..70 {
            for x in 10..70 {
                if x < 34 || y > 46 {
                    img.set_pixel(x, y, [200, 80, 90, 255]);
                }
            }
        }
        let cfg = MeshGenConfig {
            alpha_threshold: 16,
            dilate_px: 1,
            rdp_epsilon: 1.5,
            max_edge_len: 14.0,
            interior_spacing: 14.0,
        };
        let mesh = generate_mesh_from_image(&img, &cfg);
        let q = mesh.evaluate_quality();
        assert!(q.triangle_count >= 16, "too few triangles: {q:?}");
        assert_eq!(q.inverted_triangles, 0, "inverted triangles: {q:?}");
        assert_eq!(q.missing_hull_edges, 0, "missing hull edges: {q:?}");
        assert!(q.min_angle_deg > 10.0, "sliver triangle found: {q:?}");

        // Verify concave cutout region (x=55, y=22) is NOT covered by any triangle!
        let probe = Vec2::new(55.0, 22.0);
        let covered = mesh.triangles.iter().any(|&[i0, i1, i2]| {
            let a = mesh.vertices[i0 as usize];
            let b = mesh.vertices[i1 as usize];
            let c = mesh.vertices[i2 as usize];
            orient2d(a, b, probe) >= 0.0
                && orient2d(b, c, probe) >= 0.0
                && orient2d(c, a, probe) >= 0.0
        });
        assert!(!covered, "concave L cutout should not be bridged by CDT");
    }

    #[test]
    fn cdt_on_circle_has_high_min_angle_and_valid_uvs() {
        let mut img = RgbaImage::new(96, 96);
        for y in 0..96 {
            for x in 0..96 {
                let dx = x as f32 - 48.0;
                let dy = y as f32 - 48.0;
                if dx * dx + dy * dy <= 34.0 * 34.0 {
                    img.set_pixel(x, y, [90, 180, 255, 255]);
                }
            }
        }
        let mesh = generate_mesh_from_image(&img, &MeshGenConfig::default());
        let q = mesh.evaluate_quality();
        assert_eq!(q.inverted_triangles, 0);
        assert_eq!(q.missing_hull_edges, 0);
        assert!(q.min_angle_deg > 18.0, "min angle too small: {q:?}");
        for uv in &mesh.uvs {
            assert!((0.0..=1.0).contains(&uv.x) && (0.0..=1.0).contains(&uv.y));
        }
    }

    #[test]
    fn cdt_multi_island_has_zero_empty_bridge_triangles() {
        // Two completely disconnected opaque islands separated by a 50px transparent gap!
        let mut img = RgbaImage::new(140, 80);
        for y in 0..80 {
            for x in 0..140 {
                let d1 = ((x as f32 - 30.0).powi(2) + (y as f32 - 40.0).powi(2)).sqrt();
                let d2 = ((x as f32 - 110.0).powi(2) + (y as f32 - 40.0).powi(2)).sqrt();
                if d1 <= 18.0 || d2 <= 18.0 {
                    img.set_pixel(x, y, [120, 220, 255, 255]);
                }
            }
        }
        let cfg = MeshGenConfig {
            alpha_threshold: 12,
            dilate_px: 1,
            rdp_epsilon: 1.4,
            max_edge_len: 12.0,
            interior_spacing: 12.0,
        };
        let mesh = generate_mesh_from_image(&img, &cfg);
        let q = mesh.evaluate_quality();
        assert_eq!(q.inverted_triangles, 0, "multi-island flips: {q:?}");
        assert_eq!(q.missing_hull_edges, 0, "primary island hull missing: {q:?}");
        assert!(q.min_angle_deg > 18.0, "sliver in multi-island mesh: {q:?}");

        let covers = |pt: Vec2| -> bool {
            mesh.triangles.iter().any(|&[i0, i1, i2]| {
                let a = mesh.vertices[i0 as usize];
                let b = mesh.vertices[i1 as usize];
                let c = mesh.vertices[i2 as usize];
                orient2d(a, b, pt) >= 0.0
                    && orient2d(b, c, pt) >= 0.0
                    && orient2d(c, a, pt) >= 0.0
            })
        };
        // Both island centers MUST be covered
        assert!(covers(Vec2::new(30.0, 40.0)), "left island uncovered");
        assert!(covers(Vec2::new(110.0, 40.0)), "right island uncovered");
        // Empty 50px transparent gap at (70, 40) MUST have ZERO bridge triangles!
        assert!(
            !covers(Vec2::new(70.0, 40.0)),
            "transparent gap between disconnected islands must NOT be bridged"
        );
    }
}
