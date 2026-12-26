//! High-craft anti-aliased 2D SDF vector drawing canvas for built-in layered character
//! & procedural vector component synthesis (cel-shading, gradients, ink outlines,
//! tapered Bézier ribbons, alpha-clipped shading, and glow effects).

use crate::image::RgbaImage;
use crate::math::{Color, Vec2, point_segment_distance};

/// Fill shader evaluated at canvas pixel coordinate `p`.
#[derive(Debug, Clone)]
pub enum Brush {
    Solid(Color),
    LinearGradient {
        a: Vec2,
        b: Vec2,
        c0: Color,
        c1: Color,
    },
    RadialGradient {
        center: Vec2,
        radius: f32,
        inner: Color,
        outer: Color,
    },
}

impl Brush {
    #[inline]
    pub fn sample(&self, p: Vec2) -> Color {
        match *self {
            Self::Solid(c) => c,
            Self::LinearGradient { a, b, c0, c1 } => {
                let ab = b - a;
                let len2 = ab.length_sq().max(1e-6);
                let t = ((p - a).dot(ab) / len2).clamp(0.0, 1.0);
                c0.lerp(c1, t)
            }
            Self::RadialGradient {
                center,
                radius,
                inner,
                outer,
            } => {
                let t = (p.distance(center) / radius.max(1e-4)).clamp(0.0, 1.0);
                inner.lerp(outer, t)
            }
        }
    }
}

/// Optional ink outline around any SDF shape.
#[derive(Debug, Clone, Copy)]
pub struct Stroke {
    pub width: f32,
    pub color: Color,
}

impl Stroke {
    pub const fn new(width: f32, color: Color) -> Self {
        Self { width, color }
    }
}

/// Anti-aliased SDF vector canvas in top-left pixel coordinates.
#[derive(Debug, Clone)]
pub struct VectorCanvas {
    pub width: u32,
    pub height: u32,
    /// Premultiplied linear-ish float RGBA buffer for clean multi-layer compositing.
    px: Vec<[f32; 4]>,
}

impl VectorCanvas {
    pub fn new(width: u32, height: u32) -> Self {
        Self {
            width,
            height,
            px: vec![[0.0; 4]; (width as usize) * (height as usize)],
        }
    }

    pub fn into_image(self) -> RgbaImage {
        let mut img = RgbaImage::new(self.width, self.height);
        for (i, &[pr, pg, pb, pa]) in self.px.iter().enumerate() {
            if pa > 1e-5 {
                let inv = 1.0 / pa;
                let dst = &mut img.data[i * 4..i * 4 + 4];
                dst[0] = ((pr * inv).clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
                dst[1] = ((pg * inv).clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
                dst[2] = ((pb * inv).clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
                dst[3] = (pa.clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
            }
        }
        img
    }

    #[inline]
    fn blend_over(&mut self, x: u32, y: u32, col: Color, cov: f32, clip_alpha: bool, additive: bool) {
        let idx = (y as usize) * (self.width as usize) + (x as usize);
        let dst = &mut self.px[idx];
        let mut sa = (col.a * cov).clamp(0.0, 1.0);
        if clip_alpha {
            sa *= dst[3].clamp(0.0, 1.0);
        }
        if sa <= 1e-5 {
            return;
        }
        let sr = col.r * sa;
        let sg = col.g * sa;
        let sb = col.b * sa;
        if additive {
            dst[0] = (dst[0] + sr).min(1.0);
            dst[1] = (dst[1] + sg).min(1.0);
            dst[2] = (dst[2] + sb).min(1.0);
            dst[3] = (dst[3] + sa * (1.0 - dst[3])).min(1.0);
        } else {
            let inv = 1.0 - sa;
            dst[0] = sr + dst[0] * inv;
            dst[1] = sg + dst[1] * inv;
            dst[2] = sb + dst[2] * inv;
            dst[3] = sa + dst[3] * inv;
        }
    }

    /// Paint any signed distance field `sdf(p) <= 0` inside with fill brush & optional ink stroke.
    pub fn paint_sdf<F: Fn(Vec2) -> f32>(
        &mut self,
        sdf: F,
        fill: Option<&Brush>,
        stroke: Option<Stroke>,
        clip_alpha: bool,
        additive: bool,
    ) {
        let aa = 0.85f32;
        for y in 0..self.height {
            for x in 0..self.width {
                let p = Vec2::new(x as f32 + 0.5, y as f32 + 0.5);
                let d = sdf(p);
                if let Some(brush) = fill {
                    let cov = smoothstep(aa, -aa, d);
                    if cov > 0.0 {
                        let col = brush.sample(p);
                        self.blend_over(x, y, col, cov, clip_alpha, additive);
                    }
                }
                if let Some(st) = stroke {
                    let half = st.width * 0.5;
                    let sd = d.abs() - half;
                    let cov = smoothstep(aa, -aa, sd);
                    if cov > 0.0 {
                        self.blend_over(x, y, st.color, cov, clip_alpha, additive);
                    }
                }
            }
        }
    }

    /// Paint a soft Gaussian-like glow around an SDF (`falloff` in pixels).
    pub fn paint_glow<F: Fn(Vec2) -> f32>(&mut self, sdf: F, color: Color, falloff: f32) {
        let f = falloff.max(1.0);
        for y in 0..self.height {
            for x in 0..self.width {
                let p = Vec2::new(x as f32 + 0.5, y as f32 + 0.5);
                let d = sdf(p).max(0.0);
                if d < f * 3.0 {
                    let g = (-d * d / (2.0 * (f * 0.55).powi(2))).exp();
                    if g > 1e-3 {
                        self.blend_over(x, y, color, g, false, true);
                    }
                }
            }
        }
    }

    /// Draw a filled & optionally stroked circle.
    pub fn circle(&mut self, center: Vec2, radius: f32, fill: Option<&Brush>, stroke: Option<Stroke>) {
        self.paint_sdf(|p| p.distance(center) - radius, fill, stroke, false, false);
    }

    /// Draw a rotated ellipse.
    pub fn ellipse(
        &mut self,
        center: Vec2,
        rx: f32,
        ry: f32,
        rot_rad: f32,
        fill: Option<&Brush>,
        stroke: Option<Stroke>,
    ) {
        let (s, c) = (-rot_rad).sin_cos();
        self.paint_sdf(
            |p| {
                let q = p - center;
                let lp = Vec2::new(q.x * c - q.y * s, q.x * s + q.y * c);
                sd_ellipse_approx(lp, rx.max(0.5), ry.max(0.5))
            },
            fill,
            stroke,
            false,
            false,
        );
    }

    /// Draw an alpha-clipped ellipse (for crisp cel-shading shadows, cheek blush, iris highlights).
    pub fn ellipse_clipped(
        &mut self,
        center: Vec2,
        rx: f32,
        ry: f32,
        rot_rad: f32,
        brush: &Brush,
        additive: bool,
    ) {
        let (s, c) = (-rot_rad).sin_cos();
        self.paint_sdf(
            |p| {
                let q = p - center;
                let lp = Vec2::new(q.x * c - q.y * s, q.x * s + q.y * c);
                sd_ellipse_approx(lp, rx.max(0.5), ry.max(0.5))
            },
            Some(brush),
            None,
            true,
            additive,
        );
    }

    /// Draw a rounded rectangle rotated by `rot_rad`.
    pub fn rounded_box(
        &mut self,
        center: Vec2,
        half_size: Vec2,
        radius: f32,
        rot_rad: f32,
        fill: Option<&Brush>,
        stroke: Option<Stroke>,
    ) {
        let (s, c) = (-rot_rad).sin_cos();
        let r = radius.min(half_size.x).min(half_size.y).max(0.0);
        self.paint_sdf(
            |p| {
                let q = p - center;
                let lp = Vec2::new(q.x * c - q.y * s, q.x * s + q.y * c);
                let d = Vec2::new(
                    lp.x.abs() - (half_size.x - r),
                    lp.y.abs() - (half_size.y - r),
                );
                d.max(Vec2::ZERO).length() + d.x.max(d.y).min(0.0) - r
            },
            fill,
            stroke,
            false,
            false,
        );
    }

    /// Draw a tapered capsule from `a` (radius `ra`) to `b` (radius `rb`).
    pub fn tapered_capsule(
        &mut self,
        a: Vec2,
        b: Vec2,
        ra: f32,
        rb: f32,
        fill: Option<&Brush>,
        stroke: Option<Stroke>,
    ) {
        self.paint_sdf(|p| sd_tapered_capsule(p, a, b, ra, rb), fill, stroke, false, false);
    }

    /// Draw a closed polygon with optional corner rounding (`round > 0`), fill, and ink stroke.
    pub fn polygon(
        &mut self,
        pts: &[Vec2],
        round: f32,
        fill: Option<&Brush>,
        stroke: Option<Stroke>,
        clip_alpha: bool,
    ) {
        if pts.len() < 3 {
            return;
        }
        self.paint_sdf(|p| sd_polygon(p, pts) - round, fill, stroke, clip_alpha, false);
    }

    /// Draw a smooth variable-width ribbon along a polyline of `(point, radius)` knots!
    /// Ideal for organic hair locks, flowing tentacles, eyelashes, eyebrows, and katana slashes!
    pub fn tapered_ribbon(
        &mut self,
        knots: &[(Vec2, f32)],
        fill: Option<&Brush>,
        stroke: Option<Stroke>,
        clip_alpha: bool,
        additive: bool,
    ) {
        if knots.len() < 2 {
            return;
        }
        self.paint_sdf(
            |p| {
                let mut d = f32::INFINITY;
                for w in knots.windows(2) {
                    let seg_d = sd_tapered_capsule(p, w[0].0, w[1].0, w[0].1, w[1].1);
                    d = d.min(seg_d);
                }
                d
            },
            fill,
            stroke,
            clip_alpha,
            additive,
        );
    }
}

#[inline]
fn smoothstep(e0: f32, e1: f32, x: f32) -> f32 {
    let t = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

#[inline]
fn sd_ellipse_approx(p: Vec2, rx: f32, ry: f32) -> f32 {
    let q = Vec2::new(p.x / rx, p.y / ry);
    let k0 = q.length();
    if k0 < 1e-6 {
        return -rx.min(ry);
    }
    let k1 = Vec2::new(p.x / (rx * rx), p.y / (ry * ry)).length();
    k0 * (k0 - 1.0) / k1.max(1e-6)
}

/// Exact distance field of a tapered capsule (line segment with linearly varying radius).
#[inline]
pub fn sd_tapered_capsule(p: Vec2, a: Vec2, b: Vec2, ra: f32, rb: f32) -> f32 {
    let ab = b - a;
    let len2 = ab.length_sq();
    if len2 < 1e-6 {
        return p.distance(a) - ra.max(rb);
    }
    let t = ((p - a).dot(ab) / len2).clamp(0.0, 1.0);
    let r = ra + (rb - ra) * t;
    p.distance(a + ab * t) - r
}

/// Exact signed distance to a simple closed polygon (negative inside, positive outside).
pub fn sd_polygon(p: Vec2, poly: &[Vec2]) -> f32 {
    let n = poly.len();
    let mut min_d = f32::INFINITY;
    let mut inside = false;
    let mut j = n - 1;
    for i in 0..n {
        let a = poly[i];
        let b = poly[j];
        min_d = min_d.min(point_segment_distance(p, a, b));
        let cond = (a.y > p.y) != (b.y > p.y);
        if cond {
            let x_int = (b.x - a.x) * (p.y - a.y) / (b.y - a.y) + a.x;
            if p.x < x_int {
                inside = !inside;
            }
        }
        j = i;
    }
    if inside { -min_d } else { min_d }
}

/// Sample a smooth Catmull-Rom spline through control `(point, radius)` knots into dense ribbon points.
pub fn sample_smooth_ribbon(ctrl: &[(Vec2, f32)], steps_per_seg: usize) -> Vec<(Vec2, f32)> {
    if ctrl.len() < 2 {
        return ctrl.to_vec();
    }
    let n = ctrl.len();
    let steps = steps_per_seg.max(2);
    let mut out = Vec::with_capacity((n - 1) * steps + 1);
    for i in 0..(n - 1) {
        let p0 = ctrl[i.saturating_sub(1)];
        let p1 = ctrl[i];
        let p2 = ctrl[i + 1];
        let p3 = ctrl[(i + 2).min(n - 1)];
        let start = if i == 0 { 0 } else { 1 };
        for s in start..=steps {
            let t = s as f32 / steps as f32;
            let t2 = t * t;
            let t3 = t2 * t;
            let cr = |a: f32, b: f32, c: f32, d: f32| {
                0.5 * ((2.0 * b)
                    + (-a + c) * t
                    + (2.0 * a - 5.0 * b + 4.0 * c - d) * t2
                    + (-a + 3.0 * b - 3.0 * c + d) * t3)
            };
            let pos = Vec2::new(
                cr(p0.0.x, p1.0.x, p2.0.x, p3.0.x),
                cr(p0.0.y, p1.0.y, p2.0.y, p3.0.y),
            );
            let r = cr(p0.1, p1.1, p2.1, p3.1).max(0.4);
            out.push((pos, r));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vector_canvas_draws_antialiased_cel_shaded_part() {
        let mut cv = VectorCanvas::new(64, 64);
        let fill = Brush::LinearGradient {
            a: Vec2::new(16.0, 10.0),
            b: Vec2::new(48.0, 54.0),
            c0: Color::from_rgba8(240, 70, 90, 255),
            c1: Color::from_rgba8(120, 20, 45, 255),
        };
        cv.tapered_capsule(
            Vec2::new(32.0, 14.0),
            Vec2::new(32.0, 50.0),
            12.0,
            6.0,
            Some(&fill),
            Some(Stroke::new(2.0, Color::from_rgba8(25, 15, 28, 255))),
        );
        let img = cv.into_image();
        let center = img.get_pixel(32, 32);
        let corner = img.get_pixel(2, 2);
        assert!(center[0] > 140 && center[3] == 255);
        assert_eq!(corner[3], 0);
    }
}
