//! Live2D-Class 2.5D Parameter Space Deformer (`ParamAngleX`, `ParamAngleY`, `ParamBodyAngleX`,
//! `ParamEyeBallX/Y`, `ParamBreath`).
//!
//! Maps continuous 1D or 2D parameter coordinates onto grids of bone transform deltas and
//! FFD mesh vertex offsets using exact bilinear interpolation across the 4 bracketing keyforms.

use crate::math::{SmallMap, Vec2, wrap_angle_deg};
use crate::skeleton::{Attachment, SkeletonData, SkeletonPose};

/// Continuous parameter definition (e.g. `ParamAngleX` in `[-30, 30]`, default `0`).
#[derive(Debug, Clone, PartialEq)]
pub struct ParamDef {
    pub name: String,
    pub min: f32,
    pub max: f32,
    pub default: f32,
}

impl ParamDef {
    pub fn new(name: impl Into<String>, min: f32, max: f32, default: f32) -> Self {
        let (lo, hi) = if min <= max { (min, max) } else { (max, min) };
        Self {
            name: name.into(),
            min: lo,
            max: hi,
            default: default.clamp(lo, hi),
        }
    }
}

/// Additive bone transform delta stored inside a parameter keyform cell.
#[derive(Debug, Clone, Default)]
pub struct BoneDelta {
    pub bone_name: String,
    pub dx: f32,
    pub dy: f32,
    pub drot: f32,
    pub dsx: f32,
    pub dsy: f32,
}

/// Additive FFD mesh vertex delta stored inside a parameter keyform cell.
#[derive(Debug, Clone)]
pub struct MeshFfdDelta {
    pub slot_name: String,
    pub attachment_name: String,
    /// Optional per-vertex 2D offsets (length == mesh vertex count).
    pub offsets: Vec<Vec2>,
    /// Optional uniform 2D perspective shift applied across all vertices of the mesh.
    pub uniform_shift: Option<Vec2>,
}

/// Additive `WarpDeformer` control-point cage offsets stored inside a parameter keyform cell.
#[derive(Debug, Clone)]
pub struct WarpCageDelta {
    pub deformer_name: String,
    /// Per-control-point `(col, row, delta)` offsets applied onto the warp cage.
    pub point_deltas: Vec<(usize, usize, Vec2)>,
    /// Optional 2.5D perspective skew `(dx, dy)` shifting top rows by `+d` and bottom rows by `-d`.
    pub perspective_skew: Option<Vec2>,
}

/// Combined bone + FFD mesh + WarpDeformer lattice cage deformation at a keyform coordinate.
#[derive(Debug, Clone, Default)]
pub struct KeyformPose {
    pub bone_deltas: Vec<BoneDelta>,
    pub ffd_deltas: Vec<MeshFfdDelta>,
    pub warp_deltas: Vec<WarpCageDelta>,
}

/// 1D linear or 2D bilinear parameter space deformation grid (Live2D Cubism-style keyform table).
#[derive(Debug, Clone)]
pub struct ParamGrid2D {
    pub param_x: ParamDef,
    pub param_y: Option<ParamDef>,
    /// Sorted X keyform coordinates (e.g. `[-30.0, 0.0, 30.0]`).
    pub x_keys: Vec<f32>,
    /// Sorted Y keyform coordinates (`[0.0]` for 1D grids, or `[-30.0, 0.0, 30.0]` for 2D grids).
    pub y_keys: Vec<f32>,
    /// Row-major cells indexed by `yi * x_keys.len() + xi`.
    pub cells: Vec<KeyformPose>,
}

impl ParamGrid2D {
    /// Construct a 1D parameter grid along `param_x`.
    pub fn new_1d(param_x: ParamDef, x_keys: Vec<f32>, cells: Vec<KeyformPose>) -> Self {
        Self {
            param_x,
            param_y: None,
            x_keys,
            y_keys: vec![0.0],
            cells,
        }
    }

    /// Construct a 2D bilinear parameter grid along `param_x × param_y`.
    pub fn new_2d(
        param_x: ParamDef,
        param_y: ParamDef,
        x_keys: Vec<f32>,
        y_keys: Vec<f32>,
        cells: Vec<KeyformPose>,
    ) -> Self {
        Self {
            param_x,
            param_y: Some(param_y),
            x_keys,
            y_keys,
            cells,
        }
    }

    fn bracket(keys: &[f32], val: f32) -> (usize, usize, f32) {
        if keys.len() <= 1 {
            return (0, 0, 0.0);
        }
        if val <= keys[0] {
            return (0, 0, 0.0);
        }
        let last = keys.len() - 1;
        if val >= keys[last] {
            return (last, last, 0.0);
        }
        let idx = keys.partition_point(|&k| k <= val).saturating_sub(1);
        let i0 = idx.min(last - 1);
        let i1 = i0 + 1;
        let span = (keys[i1] - keys[i0]).max(1e-6);
        let t = ((val - keys[i0]) / span).clamp(0.0, 1.0);
        (i0, i1, t)
    }

    /// Evaluate this parameter grid for `values` and accumulate bilinearly weighted deltas onto `pose`.
    pub fn evaluate(
        &self,
        skel: &SkeletonData,
        pose: &mut SkeletonPose,
        values: &SmallMap<String, f32>,
    ) {
        let nx = self.x_keys.len();
        let ny = self.y_keys.len();
        if nx == 0 || ny == 0 || self.cells.len() < nx * ny {
            return;
        }

        let vx = values
            .get(&self.param_x.name)
            .copied()
            .unwrap_or(self.param_x.default)
            .clamp(self.param_x.min, self.param_x.max);
        let (ix0, ix1, tx) = Self::bracket(&self.x_keys, vx);

        if let Some(py) = &self.param_y {
            let vy = values
                .get(&py.name)
                .copied()
                .unwrap_or(py.default)
                .clamp(py.min, py.max);
            let (iy0, iy1, ty) = Self::bracket(&self.y_keys, vy);

            let w00 = (1.0 - tx) * (1.0 - ty);
            let w10 = tx * (1.0 - ty);
            let w01 = (1.0 - tx) * ty;
            let w11 = tx * ty;

            for &(cell_idx, w) in &[
                (iy0 * nx + ix0, w00),
                (iy0 * nx + ix1, w10),
                (iy1 * nx + ix0, w01),
                (iy1 * nx + ix1, w11),
            ] {
                if w > 1e-6 {
                    apply_keyform_weighted(skel, pose, &self.cells[cell_idx], w);
                }
            }
        } else {
            let w0 = 1.0 - tx;
            let w1 = tx;
            if w0 > 1e-6 {
                apply_keyform_weighted(skel, pose, &self.cells[ix0], w0);
            }
            if w1 > 1e-6 {
                apply_keyform_weighted(skel, pose, &self.cells[ix1], w1);
            }
        }
    }
}

fn apply_keyform_weighted(
    skel: &SkeletonData,
    pose: &mut SkeletonPose,
    kf: &KeyformPose,
    weight: f32,
) {
    for bd in &kf.bone_deltas {
        if let Some(bi) = skel.find_bone(&bd.bone_name)
            && bi < pose.bones.len()
        {
            let bp = &mut pose.bones[bi];
            bp.x += bd.dx * weight;
            bp.y += bd.dy * weight;
            bp.rotation = wrap_angle_deg(bp.rotation + bd.drot * weight);
            bp.scale_x += bd.dsx * weight;
            bp.scale_y += bd.dsy * weight;
        }
    }

    for fd in &kf.ffd_deltas {
        let key = (fd.slot_name.clone(), fd.attachment_name.clone());
        if !fd.offsets.is_empty() {
            let entry = pose
                .ffd_offsets
                .entry(key)
                .or_insert_with(|| vec![Vec2::ZERO; fd.offsets.len()]);
            if entry.len() < fd.offsets.len() {
                entry.resize(fd.offsets.len(), Vec2::ZERO);
            }
            for (dst, &delta) in entry.iter_mut().zip(fd.offsets.iter()) {
                *dst += delta * weight;
            }
        } else if let Some(shift) = fd.uniform_shift {
            let v_count = match skel.get_attachment(
                pose.active_skin.as_deref(),
                &fd.slot_name,
                &fd.attachment_name,
            ) {
                Some(Attachment::Mesh(m)) => m.vertices.len(),
                Some(Attachment::Clipping(c)) => c.vertices.len(),
                _ => 0,
            };
            if v_count > 0 {
                let entry = pose
                    .ffd_offsets
                    .entry(key)
                    .or_insert_with(|| vec![Vec2::ZERO; v_count]);
                if entry.len() < v_count {
                    entry.resize(v_count, Vec2::ZERO);
                }
                let d = shift * weight;
                for dst in entry.iter_mut() {
                    *dst += d;
                }
            }
        }
    }

    for wd_delta in &kf.warp_deltas {
        if let Some(wi) = skel.find_warp_deformer(&wd_delta.deformer_name) {
            let wd = &skel.warp_deformers[wi];
            let count = wd.cols * wd.rows;
            let entry = pose
                .warp_offsets
                .entry(wd_delta.deformer_name.clone())
                .or_insert_with(|| wd.rest_offsets.clone());
            if entry.len() < count {
                entry.resize(count, Vec2::ZERO);
            }
            for &(col, row, delta) in &wd_delta.point_deltas {
                if col < wd.cols && row < wd.rows {
                    entry[row * wd.cols + col] += delta * weight;
                }
            }
            if let Some(skew) = wd_delta.perspective_skew {
                for r in 0..wd.rows {
                    let v = if wd.rows > 1 {
                        (r as f32 / (wd.rows - 1) as f32) * 2.0 - 1.0
                    } else {
                        0.0
                    };
                    let d = skew * (v * weight);
                    for c in 0..wd.cols {
                        entry[r * wd.cols + c] += d;
                    }
                }
            }
        }
    }
}

/// Complete Live2D-class 2.5D parameter controller bundled on a `RigAsset`.
#[derive(Debug, Clone, Default)]
pub struct ParamRig {
    pub params: Vec<ParamDef>,
    pub grids: Vec<ParamGrid2D>,
}

impl ParamRig {
    pub fn is_empty(&self) -> bool {
        self.grids.is_empty()
    }

    pub fn add_grid(&mut self, grid: ParamGrid2D) {
        if !self.params.iter().any(|p| p.name == grid.param_x.name) {
            self.params.push(grid.param_x.clone());
        }
        if let Some(py) = &grid.param_y
            && !self.params.iter().any(|p| p.name == py.name)
        {
            self.params.push(py.clone());
        }
        self.grids.push(grid);
    }

    /// Evaluate all parameter grids for the given `values` map and deform `pose` in place.
    pub fn evaluate_params(
        &self,
        skel: &SkeletonData,
        pose: &mut SkeletonPose,
        values: &SmallMap<String, f32>,
    ) {
        for grid in &self.grids {
            grid.evaluate(skel, pose, values);
        }
    }

    /// Build a standard Live2D Cubism 2.5D head/body/eye/breath parameter rig:
    /// - 3×3 `ParamAngleX` (-30..30) × `ParamAngleY` (-30..30)
    /// - 1D `ParamBodyAngleX` (-10..10)
    /// - 2×2 `ParamEyeBallX` (-1..1) × `ParamEyeBallY` (-1..1)
    /// - 1D `ParamBreath` (0..1)
    pub fn standard_live2d_preset(
        head_bone: &str,
        body_bone: &str,
        eye_bones: &[&str],
        face_slot: Option<&str>,
    ) -> Self {
        let mut rig = Self::default();

        // 1. 3x3 Head XY turn grid
        let px = ParamDef::new("ParamAngleX", -30.0, 30.0, 0.0);
        let py = ParamDef::new("ParamAngleY", -30.0, 30.0, 0.0);
        let x_keys = vec![-30.0, 0.0, 30.0];
        let y_keys = vec![-30.0, 0.0, 30.0];
        let mut cells = Vec::with_capacity(9);
        for &yk in &y_keys {
            for &xk in &x_keys {
                let nx = xk / 30.0;
                let ny = yk / 30.0;
                let mut kf = KeyformPose::default();
                kf.bone_deltas.push(BoneDelta {
                    bone_name: head_bone.into(),
                    dx: nx * 10.0,
                    dy: ny * 7.0,
                    drot: -nx * 9.0,
                    dsx: -nx.abs() * 0.06,
                    dsy: -ny.abs() * 0.04,
                });
                if let Some(fslot) = face_slot {
                    kf.ffd_deltas.push(MeshFfdDelta {
                        slot_name: fslot.into(),
                        attachment_name: fslot.into(),
                        offsets: Vec::new(),
                        uniform_shift: Some(Vec2::new(nx * 6.0, ny * 4.5)),
                    });
                }
                cells.push(kf);
            }
        }
        rig.add_grid(ParamGrid2D::new_2d(px, py, x_keys, y_keys, cells));

        // 2. Body Angle X
        let pb = ParamDef::new("ParamBodyAngleX", -10.0, 10.0, 0.0);
        rig.add_grid(ParamGrid2D::new_1d(
            pb,
            vec![-10.0, 0.0, 10.0],
            vec![
                KeyformPose {
                    bone_deltas: vec![BoneDelta {
                        bone_name: body_bone.into(),
                        dx: -4.0,
                        dy: 0.0,
                        drot: 6.0,
                        dsx: 0.0,
                        dsy: 0.0,
                    }],
                    ..Default::default()
                },
                KeyformPose::default(),
                KeyformPose {
                    bone_deltas: vec![BoneDelta {
                        bone_name: body_bone.into(),
                        dx: 4.0,
                        dy: 0.0,
                        drot: -6.0,
                        dsx: 0.0,
                        dsy: 0.0,
                    }],
                    ..Default::default()
                },
            ],
        ));

        // 3. EyeBall XY
        if !eye_bones.is_empty() {
            let ex = ParamDef::new("ParamEyeBallX", -1.0, 1.0, 0.0);
            let ey = ParamDef::new("ParamEyeBallY", -1.0, 1.0, 0.0);
            let mut e_cells = Vec::with_capacity(4);
            for &yk in &[-1.0f32, 1.0f32] {
                for &xk in &[-1.0f32, 1.0f32] {
                    let deltas = eye_bones
                        .iter()
                        .map(|&eb| BoneDelta {
                            bone_name: eb.into(),
                            dx: xk * 5.0,
                            dy: yk * 3.5,
                            drot: 0.0,
                            dsx: 0.0,
                            dsy: 0.0,
                        })
                        .collect();
                    e_cells.push(KeyformPose {
                        bone_deltas: deltas,
                        ..Default::default()
                    });
                }
            }
            rig.add_grid(ParamGrid2D::new_2d(
                ex,
                ey,
                vec![-1.0, 1.0],
                vec![-1.0, 1.0],
                e_cells,
            ));
        }

        // 4. ParamBreath
        let pbr = ParamDef::new("ParamBreath", 0.0, 1.0, 0.0);
        rig.add_grid(ParamGrid2D::new_1d(
            pbr,
            vec![0.0, 1.0],
            vec![
                KeyformPose::default(),
                KeyformPose {
                    bone_deltas: vec![BoneDelta {
                        bone_name: body_bone.into(),
                        dx: 0.0,
                        dy: 4.5,
                        drot: 0.0,
                        dsx: 0.02,
                        dsy: 0.03,
                    }],
                    ..Default::default()
                },
            ],
        ));

        rig
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::math::Color;
    use crate::skeleton::{BoneData, MeshAttachment, SkinningMode, SlotData};

    #[test]
    fn bilinear_2d_param_grid_interpolates_bones_and_ffd_accurately() {
        let mut skel = SkeletonData::new("live2d_head");
        let root = skel.add_bone(BoneData::new("root", None));
        let body = skel.add_bone(BoneData::new("body", Some(root)).with_pos(0.0, 10.0));
        let head = skel.add_bone(BoneData::new("head", Some(body)).with_pos(0.0, 40.0));
        let iris_l = skel.add_bone(BoneData::new("iris_l", Some(head)).with_pos(-12.0, 5.0));
        skel.add_slot(SlotData::new("face", head));
        skel.default_skin.insert(
            "face",
            Attachment::Mesh(MeshAttachment {
                name: "face".into(),
                region_name: "face".into(),
                width: 40.0,
                height: 40.0,
                vertices: vec![Vec2::new(-10.0, -10.0), Vec2::new(10.0, -10.0), Vec2::new(0.0, 10.0)],
                uvs: vec![Vec2::new(0.0, 1.0), Vec2::new(1.0, 1.0), Vec2::new(0.5, 0.0)],
                triangles: vec![[0, 1, 2]],
                hull_len: 3,
                weights: Vec::new(),
                skinning: SkinningMode::Dqs,
                blendshapes: Vec::new(),
                color: Color::WHITE,
            }),
        );
        skel.compute_bind_poses();

        let param_rig = ParamRig::standard_live2d_preset("head", "body", &["iris_l"], Some("face"));
        assert_eq!(param_rig.params.len(), 6);

        let mut pose = SkeletonPose::from_data(&skel);
        let vals = SmallMap::from([
            ("ParamAngleX".into(), 15.0),     // half right -> dx = +5, drot = -4.5, ffd.x = +3
            ("ParamAngleY".into(), -15.0),    // half down  -> dy = -3.5, ffd.y = -2.25
            ("ParamBodyAngleX".into(), 10.0), // full right -> body.dx = +4, drot = -6
            ("ParamEyeBallX".into(), 0.5),    // iris_l.dx = +2.5
            ("ParamEyeBallY".into(), -1.0),   // iris_l.dy = -3.5
            ("ParamBreath".into(), 1.0),      // body.dy = +4.5
        ]);
        param_rig.evaluate_params(&skel, &mut pose, &vals);

        assert!((pose.bones[head].x - 5.0).abs() < 1e-3);
        assert!((pose.bones[head].y - 36.5).abs() < 1e-3);
        assert!((pose.bones[head].rotation + 4.5).abs() < 1e-3);
        assert!((pose.bones[body].x - 4.0).abs() < 1e-3);
        assert!((pose.bones[body].y - 14.5).abs() < 1e-3);
        assert!((pose.bones[iris_l].x - (-9.5)).abs() < 1e-3);
        assert!((pose.bones[iris_l].y - 1.5).abs() < 1e-3);

        let ffd = pose
            .ffd_offsets
            .get(&("face".to_string(), "face".to_string()))
            .expect("face ffd");
        assert_eq!(ffd.len(), 3);
        assert!(ffd[0].distance(Vec2::new(3.0, -2.25)) < 1e-3);
    }
}
