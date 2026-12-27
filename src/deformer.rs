//! Live2D Cubism-class 2D `WarpDeformer` lattice cage (`M × N` control-point mesh).
//!
//! Supports exact-identity **Bilinear**, smooth $C^1$ **Bicubic Catmull-Rom** (with reflected
//! boundary phantom points for exact linear reproduction), and $C^\infty$ **Bernstein-Bézier**
//! tensor-product surface deformation. Nested mesh/clipping slots deform smoothly as continuous
//! volumetric sheets driven by `ParamRig` (`ParamAngleX`, `ParamAngleY`, `ParamBreath`, etc.).

use crate::math::Vec2;

/// Spatial surface interpolation mode for a `WarpDeformer` lattice cage.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum WarpInterpolation {
    Bilinear,
    /// Smooth $C^1$ bicubic Catmull-Rom tensor-product spline (default, Live2D-class feel).
    #[default]
    Bicubic,
    /// Global $C^\infty$ tensor-product Bernstein-Bézier surface over the `M × N` cage.
    Bernstein,
}

impl WarpInterpolation {
    pub fn from_str_loose(s: &str) -> Self {
        match s.to_ascii_lowercase().as_str() {
            "bilinear" | "linear" => Self::Bilinear,
            "bernstein" | "bezier" => Self::Bernstein,
            _ => Self::Bicubic,
        }
    }
}

/// Configurable `M × N` (`cols × rows`) 2D Warp Deformer lattice cage.
#[derive(Debug, Clone)]
pub struct WarpDeformer {
    pub name: String,
    /// Number of control point columns `M >= 2` (e.g., `3` for 3×3 or `4` for 4×4).
    pub cols: usize,
    /// Number of control point rows `N >= 2`.
    pub rows: usize,
    /// Bottom-left corner of rest cage bounds in skeleton world coordinates (Y-up).
    pub min: Vec2,
    /// Top-right corner of rest cage bounds in skeleton world coordinates (Y-up).
    pub max: Vec2,
    /// Slot names nested inside this warp deformer (receive smooth volumetric deformation).
    pub targets: Vec<String>,
    pub interpolation: WarpInterpolation,
    /// Static/rest per-control-point offsets (length `cols * rows`, row-major `row * cols + col`).
    pub rest_offsets: Vec<Vec2>,
}

impl WarpDeformer {
    pub fn new(
        name: impl Into<String>,
        cols: usize,
        rows: usize,
        min: Vec2,
        max: Vec2,
        targets: Vec<String>,
    ) -> Self {
        let cols = cols.max(2);
        let rows = rows.max(2);
        let lo = Vec2::new(min.x.min(max.x), min.y.min(max.y));
        let hi = Vec2::new(min.x.max(max.x), min.y.max(max.y));
        Self {
            name: name.into(),
            cols,
            rows,
            min: lo,
            max: hi,
            targets,
            interpolation: WarpInterpolation::Bicubic,
            rest_offsets: vec![Vec2::ZERO; cols * rows],
        }
    }

    pub fn with_interpolation(mut self, interp: WarpInterpolation) -> Self {
        self.interpolation = interp;
        self
    }

    pub fn control_point_count(&self) -> usize {
        self.cols * self.rows
    }

    /// World-space rest position of control point `(col, row)`.
    pub fn rest_control_point(&self, col: usize, row: usize) -> Vec2 {
        let u = col as f32 / (self.cols - 1).max(1) as f32;
        let v = row as f32 / (self.rows - 1).max(1) as f32;
        Vec2::new(
            self.min.x + (self.max.x - self.min.x) * u,
            self.min.y + (self.max.y - self.min.y) * v,
        )
    }

    /// Evaluate the 2D displacement offset at point `p` given active control-point `offsets`
    /// (row-major `row * cols + col`). Returns `Vec2::ZERO` identically when all offsets are zero.
    pub fn sample_offset(&self, p: Vec2, offsets: &[Vec2]) -> Vec2 {
        let expected = self.cols * self.rows;
        if offsets.len() < expected {
            return Vec2::ZERO;
        }
        let span_x = (self.max.x - self.min.x).max(1e-5);
        let span_y = (self.max.y - self.min.y).max(1e-5);
        let u = ((p.x - self.min.x) / span_x).clamp(0.0, 1.0);
        let v = ((p.y - self.min.y) / span_y).clamp(0.0, 1.0);

        match self.interpolation {
            WarpInterpolation::Bilinear => self.eval_bilinear(u, v, offsets),
            WarpInterpolation::Bicubic => self.eval_bicubic_catmull_rom(u, v, offsets),
            WarpInterpolation::Bernstein => self.eval_bernstein(u, v, offsets),
        }
    }

    /// Apply this warp deformer to a single point `p` with active control-point `offsets`.
    #[inline]
    pub fn deform_point(&self, p: Vec2, offsets: &[Vec2]) -> Vec2 {
        p + self.sample_offset(p, offsets)
    }

    /// Deform a slice of points in place using `offsets`.
    pub fn deform_points_in_place(&self, points: &mut [Vec2], offsets: &[Vec2]) {
        if offsets.iter().all(|d| d.length_sq() <= 1e-12) {
            return;
        }
        for p in points.iter_mut() {
            *p += self.sample_offset(*p, offsets);
        }
    }

    fn eval_bilinear(&self, u: f32, v: f32, offsets: &[Vec2]) -> Vec2 {
        let sx = u * (self.cols - 1) as f32;
        let sy = v * (self.rows - 1) as f32;
        let ix0 = (sx.floor() as usize).min(self.cols - 2);
        let iy0 = (sy.floor() as usize).min(self.rows - 2);
        let tx = (sx - ix0 as f32).clamp(0.0, 1.0);
        let ty = (sy - iy0 as f32).clamp(0.0, 1.0);

        let d00 = offsets[iy0 * self.cols + ix0];
        let d10 = offsets[iy0 * self.cols + ix0 + 1];
        let d01 = offsets[(iy0 + 1) * self.cols + ix0];
        let d11 = offsets[(iy0 + 1) * self.cols + ix0 + 1];

        let top = d00.lerp(d10, tx);
        let bot = d01.lerp(d11, tx);
        top.lerp(bot, ty)
    }

    fn eval_bicubic_catmull_rom(&self, u: f32, v: f32, offsets: &[Vec2]) -> Vec2 {
        let sx = u * (self.cols - 1) as f32;
        let sy = v * (self.rows - 1) as f32;
        let ix = (sx.floor() as usize).min(self.cols - 2);
        let iy = (sy.floor() as usize).min(self.rows - 2);
        let tx = (sx - ix as f32).clamp(0.0, 1.0);
        let ty = (sy - iy as f32).clamp(0.0, 1.0);

        let wx = catmull_rom_weights(tx);
        let wy = catmull_rom_weights(ty);

        let mut acc = Vec2::ZERO;
        for (kj, &wyj) in wy.iter().enumerate() {
            let gy = iy as isize + (kj as isize - 1);
            let mut row_acc = Vec2::ZERO;
            for (ki, &wxi) in wx.iter().enumerate() {
                let gx = ix as isize + (ki as isize - 1);
                let sample = self.sample_grid_reflected(gx, gy, offsets);
                row_acc += sample * wxi;
            }
            acc += row_acc * wyj;
        }
        acc
    }

    /// Sample control point `(gx, gy)` with linear phantom boundary reflection so Catmull-Rom
    /// reproduces affine fields exactly and maintains $C^1$ smoothness up to all 4 edges.
    fn sample_grid_reflected(&self, gx: isize, gy: isize, offsets: &[Vec2]) -> Vec2 {
        let sample_row = |r: usize| -> Vec2 {
            let max_c = (self.cols - 1) as isize;
            if gx < 0 {
                let p0 = offsets[r * self.cols];
                let p1 = offsets[r * self.cols + 1];
                p0 * 2.0 - p1
            } else if gx > max_c {
                let pn = offsets[r * self.cols + (self.cols - 1)];
                let pm = offsets[r * self.cols + (self.cols - 2)];
                pn * 2.0 - pm
            } else {
                offsets[r * self.cols + gx as usize]
            }
        };

        let max_r = (self.rows - 1) as isize;
        if gy < 0 {
            sample_row(0) * 2.0 - sample_row(1)
        } else if gy > max_r {
            sample_row(self.rows - 1) * 2.0 - sample_row(self.rows - 2)
        } else {
            sample_row(gy as usize)
        }
    }

    fn eval_bernstein(&self, u: f32, v: f32, offsets: &[Vec2]) -> Vec2 {
        let bx = bernstein_basis(self.cols - 1, u);
        let by = bernstein_basis(self.rows - 1, v);
        let mut acc = Vec2::ZERO;
        for (r, &wy) in by.iter().enumerate() {
            let row_off = r * self.cols;
            let mut row_sum = Vec2::ZERO;
            for (c, &wx) in bx.iter().enumerate() {
                row_sum += offsets[row_off + c] * wx;
            }
            acc += row_sum * wy;
        }
        acc
    }
}

/// Standard uniform Catmull-Rom cubic basis weights for `t in [0, 1]`.
#[inline]
fn catmull_rom_weights(t: f32) -> [f32; 4] {
    let t2 = t * t;
    let t3 = t2 * t;
    [
        0.5 * (-t + 2.0 * t2 - t3),
        0.5 * (2.0 - 5.0 * t2 + 3.0 * t3),
        0.5 * (t + 4.0 * t2 - 3.0 * t3),
        0.5 * (-t2 + t3),
    ]
}

/// Compute Bernstein polynomial basis `B_{i, n}(t)` for `i = 0..=n` via stable recurrence.
fn bernstein_basis(degree: usize, t: f32) -> Vec<f32> {
    let mut b = vec![0.0f32; degree + 1];
    b[0] = 1.0;
    let u = 1.0 - t;
    for j in 1..=degree {
        let mut saved = 0.0f32;
        for slot in b.iter_mut().take(j) {
            let temp = *slot;
            *slot = saved + u * temp;
            saved = t * temp;
        }
        b[j] = saved;
    }
    b
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn warp_deformer_exact_identity_and_corner_tracking_across_all_modes() {
        for mode in [
            WarpInterpolation::Bilinear,
            WarpInterpolation::Bicubic,
            WarpInterpolation::Bernstein,
        ] {
            let wd = WarpDeformer::new(
                "face_cage",
                3,
                3,
                Vec2::new(-50.0, -50.0),
                Vec2::new(50.0, 50.0),
                vec!["face".into()],
            )
            .with_interpolation(mode);

            // 1. Undisturbed zero offsets must yield bit-exact identity everywhere
            let zero = vec![Vec2::ZERO; 9];
            for &(x, y) in &[(-50.0, -50.0), (0.0, 0.0), (23.5, -17.2), (50.0, 50.0)] {
                let p = Vec2::new(x, y);
                assert_eq!(wd.deform_point(p, &zero), p);
            }

            // 2. Corner offsets must track corners exactly across Bilinear, Bicubic, and Bernstein!
            let mut offs = vec![Vec2::ZERO; 9];
            offs[0] = Vec2::new(-6.0, -4.0); // bottom-left (0, 0)
            offs[2] = Vec2::new(7.0, -3.0);  // bottom-right (2, 0)
            offs[6] = Vec2::new(-5.0, 8.0);  // top-left (0, 2)
            offs[8] = Vec2::new(9.0, 11.0);  // top-right (2, 2)
            assert!(wd.sample_offset(Vec2::new(-50.0, -50.0), &offs).distance(offs[0]) < 1e-5);
            assert!(wd.sample_offset(Vec2::new(50.0, -50.0), &offs).distance(offs[2]) < 1e-5);
            assert!(wd.sample_offset(Vec2::new(-50.0, 50.0), &offs).distance(offs[6]) < 1e-5);
            assert!(wd.sample_offset(Vec2::new(50.0, 50.0), &offs).distance(offs[8]) < 1e-5);

            // 3. Linear shear field must be reproduced EXACTLY by all 3 modes!
            let mut linear_offs = Vec::with_capacity(9);
            for r in 0..3 {
                for c in 0..3 {
                    let cp = wd.rest_control_point(c, r);
                    linear_offs.push(Vec2::new(cp.y * 0.2 + 3.0, cp.x * 0.1 - 1.5));
                }
            }
            let probe = Vec2::new(17.5, -22.5);
            let expected = Vec2::new(probe.y * 0.2 + 3.0, probe.x * 0.1 - 1.5);
            let got = wd.sample_offset(probe, &linear_offs);
            assert!(
                got.distance(expected) < 1e-4,
                "{mode:?} linear reproduction failed: got={got:?} expected={expected:?}"
            );
        }
    }

    #[test]
    fn bicubic_warp_deformer_is_c1_smooth_across_interior_cell_boundary() {
        let wd = WarpDeformer::new(
            "bangs_cage",
            4,
            4,
            Vec2::new(-60.0, -60.0),
            Vec2::new(60.0, 60.0),
            vec!["bangs".into()],
        )
        .with_interpolation(WarpInterpolation::Bicubic);

        let mut offs = vec![Vec2::ZERO; 16];
        offs[5] = Vec2::new(12.0, -8.0);  // interior control point (1, 1)
        offs[10] = Vec2::new(-9.0, 14.0); // interior control point (2, 2)

        // Check C1 derivative continuity across cell seam x = -20.0 (u = 1/3)
        let h = 0.05f32;
        let seam_x = -20.0f32;
        let y = 10.0f32;
        let left_deriv = (wd.sample_offset(Vec2::new(seam_x, y), &offs)
            - wd.sample_offset(Vec2::new(seam_x - h, y), &offs))
            * (1.0 / h);
        let right_deriv = (wd.sample_offset(Vec2::new(seam_x + h, y), &offs)
            - wd.sample_offset(Vec2::new(seam_x, y), &offs))
            * (1.0 / h);
        assert!(
            left_deriv.distance(right_deriv) < 0.05,
            "Catmull-Rom seam not C1 smooth: left={left_deriv:?} right={right_deriv:?}"
        );
    }
}
