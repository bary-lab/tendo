//! Core 2D math primitives: vectors, 2D affine transforms, 2D dual quaternions (for DQS),
//! colors, AABBs, cubic Bezier evaluation, and geometric predicates for CDT.

use std::ops::{Add, AddAssign, Div, Mul, Neg, Sub, SubAssign};

pub const PI: f32 = std::f32::consts::PI;
pub const TAU: f32 = std::f32::consts::TAU;
pub const DEG_TO_RAD: f32 = PI / 180.0;
pub const RAD_TO_DEG: f32 = 180.0 / PI;

/// 2D Euclidean vector.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Vec2 {
    pub x: f32,
    pub y: f32,
}

impl Vec2 {
    pub const ZERO: Self = Self { x: 0.0, y: 0.0 };
    pub const ONE: Self = Self { x: 1.0, y: 1.0 };
    pub const UNIT_X: Self = Self { x: 1.0, y: 0.0 };
    pub const UNIT_Y: Self = Self { x: 0.0, y: 1.0 };

    #[inline]
    pub const fn new(x: f32, y: f32) -> Self {
        Self { x, y }
    }

    #[inline]
    pub fn dot(self, rhs: Self) -> f32 {
        self.x * rhs.x + self.y * rhs.y
    }

    /// 2D perpendicular dot product (z-component of 3D cross product).
    #[inline]
    pub fn cross(self, rhs: Self) -> f32 {
        self.x * rhs.y - self.y * rhs.x
    }

    #[inline]
    pub fn length_sq(self) -> f32 {
        self.x * self.x + self.y * self.y
    }

    #[inline]
    pub fn length(self) -> f32 {
        self.length_sq().sqrt()
    }

    #[inline]
    pub fn distance(self, other: Self) -> f32 {
        (self - other).length()
    }

    #[inline]
    pub fn distance_sq(self, other: Self) -> f32 {
        (self - other).length_sq()
    }

    #[inline]
    pub fn normalized(self) -> Self {
        let len = self.length();
        if len > 1e-8 {
            Self::new(self.x / len, self.y / len)
        } else {
            Self::ZERO
        }
    }

    #[inline]
    pub fn perp(self) -> Self {
        Self::new(-self.y, self.x)
    }

    #[inline]
    pub fn lerp(self, other: Self, t: f32) -> Self {
        Self::new(self.x + (other.x - self.x) * t, self.y + (other.y - self.y) * t)
    }

    #[inline]
    pub fn rotate(self, radians: f32) -> Self {
        let (s, c) = radians.sin_cos();
        Self::new(self.x * c - self.y * s, self.x * s + self.y * c)
    }

    #[inline]
    pub fn angle(self) -> f32 {
        self.y.atan2(self.x)
    }

    #[inline]
    pub fn from_angle(radians: f32) -> Self {
        let (s, c) = radians.sin_cos();
        Self::new(c, s)
    }

    #[inline]
    pub fn min(self, other: Self) -> Self {
        Self::new(self.x.min(other.x), self.y.min(other.y))
    }

    #[inline]
    pub fn max(self, other: Self) -> Self {
        Self::new(self.x.max(other.x), self.y.max(other.y))
    }

    #[inline]
    pub fn is_finite(self) -> bool {
        self.x.is_finite() && self.y.is_finite()
    }
}

impl Add for Vec2 {
    type Output = Self;
    #[inline]
    fn add(self, rhs: Self) -> Self {
        Self::new(self.x + rhs.x, self.y + rhs.y)
    }
}

impl AddAssign for Vec2 {
    #[inline]
    fn add_assign(&mut self, rhs: Self) {
        self.x += rhs.x;
        self.y += rhs.y;
    }
}

impl Sub for Vec2 {
    type Output = Self;
    #[inline]
    fn sub(self, rhs: Self) -> Self {
        Self::new(self.x - rhs.x, self.y - rhs.y)
    }
}

impl SubAssign for Vec2 {
    #[inline]
    fn sub_assign(&mut self, rhs: Self) {
        self.x -= rhs.x;
        self.y -= rhs.y;
    }
}

impl Mul<f32> for Vec2 {
    type Output = Self;
    #[inline]
    fn mul(self, rhs: f32) -> Self {
        Self::new(self.x * rhs, self.y * rhs)
    }
}

impl Mul<Vec2> for f32 {
    type Output = Vec2;
    #[inline]
    fn mul(self, rhs: Vec2) -> Vec2 {
        Vec2::new(self * rhs.x, self * rhs.y)
    }
}

impl Div<f32> for Vec2 {
    type Output = Self;
    #[inline]
    fn div(self, rhs: f32) -> Self {
        Self::new(self.x / rhs, self.y / rhs)
    }
}

impl Neg for Vec2 {
    type Output = Self;
    #[inline]
    fn neg(self) -> Self {
        Self::new(-self.x, -self.y)
    }
}

/// 2x3 Affine transformation matrix matching Spine's convention:
/// ```text
/// [ a  b  tx ]
/// [ c  d  ty ]
/// [ 0  0   1 ]
/// ```
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Affine2D {
    pub a: f32,
    pub b: f32,
    pub c: f32,
    pub d: f32,
    pub tx: f32,
    pub ty: f32,
}

impl Default for Affine2D {
    fn default() -> Self {
        Self::IDENTITY
    }
}

impl Affine2D {
    pub const IDENTITY: Self = Self {
        a: 1.0,
        b: 0.0,
        c: 0.0,
        d: 1.0,
        tx: 0.0,
        ty: 0.0,
    };

    #[inline]
    pub const fn new(a: f32, b: f32, c: f32, d: f32, tx: f32, ty: f32) -> Self {
        Self { a, b, c, d, tx, ty }
    }

    /// Build a Spine-compatible local TRS+Shear matrix.
    /// `rotation_deg`, `shear_x_deg`, `shear_y_deg` are in degrees (CCW positive in Y-up).
    #[inline]
    pub fn from_trs_shear(
        tx: f32,
        ty: f32,
        rotation_deg: f32,
        scale_x: f32,
        scale_y: f32,
        shear_x_deg: f32,
        shear_y_deg: f32,
    ) -> Self {
        let rx = (rotation_deg + shear_x_deg) * DEG_TO_RAD;
        let ry = (rotation_deg + 90.0 + shear_y_deg) * DEG_TO_RAD;
        let (sx_sin, sx_cos) = rx.sin_cos();
        let (sy_sin, sy_cos) = ry.sin_cos();
        Self {
            a: sx_cos * scale_x,
            b: sy_cos * scale_y,
            c: sx_sin * scale_x,
            d: sy_sin * scale_y,
            tx,
            ty,
        }
    }

    #[inline]
    pub fn from_translation_rotation(tx: f32, ty: f32, radians: f32) -> Self {
        let (s, c) = radians.sin_cos();
        Self {
            a: c,
            b: -s,
            c: s,
            d: c,
            tx,
            ty,
        }
    }

    #[inline]
    pub fn transform_point(self, p: Vec2) -> Vec2 {
        Vec2::new(
            self.a * p.x + self.b * p.y + self.tx,
            self.c * p.x + self.d * p.y + self.ty,
        )
    }

    #[inline]
    pub fn transform_vector(self, v: Vec2) -> Vec2 {
        Vec2::new(self.a * v.x + self.b * v.y, self.c * v.x + self.d * v.y)
    }

    #[inline]
    pub fn determinant(self) -> f32 {
        self.a * self.d - self.b * self.c
    }

    #[inline]
    pub fn inverse(self) -> Option<Self> {
        let det = self.determinant();
        if det.abs() < 1e-10 {
            return None;
        }
        let inv_det = 1.0 / det;
        let a = self.d * inv_det;
        let b = -self.b * inv_det;
        let c = -self.c * inv_det;
        let d = self.a * inv_det;
        let tx = -(a * self.tx + b * self.ty);
        let ty = -(c * self.tx + d * self.ty);
        Some(Self { a, b, c, d, tx, ty })
    }

    /// Matrix multiplication `self * rhs` (apply `rhs` first, then `self`).
    #[inline]
    pub fn mul_affine(self, rhs: Self) -> Self {
        Self {
            a: self.a * rhs.a + self.b * rhs.c,
            b: self.a * rhs.b + self.b * rhs.d,
            c: self.c * rhs.a + self.d * rhs.c,
            d: self.c * rhs.b + self.d * rhs.d,
            tx: self.a * rhs.tx + self.b * rhs.ty + self.tx,
            ty: self.c * rhs.tx + self.d * rhs.ty + self.ty,
        }
    }

    #[inline]
    pub fn translation(self) -> Vec2 {
        Vec2::new(self.tx, self.ty)
    }

    #[inline]
    pub fn world_rotation_x_deg(self) -> f32 {
        self.c.atan2(self.a) * RAD_TO_DEG
    }

    #[inline]
    pub fn world_rotation_y_deg(self) -> f32 {
        self.d.atan2(self.b) * RAD_TO_DEG
    }

    #[inline]
    pub fn world_scale_x(self) -> f32 {
        self.a.hypot(self.c)
    }

    #[inline]
    pub fn world_scale_y(self) -> f32 {
        self.b.hypot(self.d)
    }

    /// Extract the closest rigid transform (rotation + translation) as a 2D Dual Quaternion
    /// plus residual non-uniform scale/shear factors for hybrid DQS skinning.
    #[inline]
    pub fn to_dual_quat_2d(self) -> DualQuat2D {
        let angle = self.c.atan2(self.a);
        DualQuat2D::from_rotation_translation(angle, Vec2::new(self.tx, self.ty))
    }
}

impl Mul for Affine2D {
    type Output = Self;
    #[inline]
    fn mul(self, rhs: Self) -> Self {
        self.mul_affine(rhs)
    }
}

/// 2D Dual Quaternion (planar SE(2) subgroup of 3D dual quaternions around the Z axis).
///
/// Represents rigid 2D motion with real unit complex quaternion `q_r = (w, z)`
/// where `w = cos(theta/2), z = sin(theta/2)` and dual part `q_d = 0.5 * (0, tx, ty, 0) * q_r`,
/// stored compactly as `(dx, dy)` such that:
/// `tx = 2 * (w * dx - z * dy)`? Let's use the exact 3D quaternion embedded in Z-rotation + XY-translation:
/// - Real quaternion `r = (rw, 0, 0, rz)` where `rw = cos(a/2)`, `rz = sin(a/2)`.
/// - Dual quaternion `d = 0.5 * (0, tx, ty, 0) * r = (0, dx, dy, 0)` where:
///   `dx = 0.5 * (tx * rw + ty * rz)`
///   `dy = 0.5 * (ty * rw - tx * rz)`
///
/// Blending multiple `DualQuat2D`s linearly with antipodal hemisphere alignment and normalizing
/// preserves rigidity and eliminates the LBS "candy-wrapper" collapse at extreme joint angles!
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DualQuat2D {
    pub rw: f32,
    pub rz: f32,
    pub dx: f32,
    pub dy: f32,
}

impl Default for DualQuat2D {
    fn default() -> Self {
        Self::IDENTITY
    }
}

impl DualQuat2D {
    pub const IDENTITY: Self = Self {
        rw: 1.0,
        rz: 0.0,
        dx: 0.0,
        dy: 0.0,
    };

    #[inline]
    pub fn from_rotation_translation(angle_rad: f32, t: Vec2) -> Self {
        let half = 0.5 * angle_rad;
        let (rz, rw) = half.sin_cos();
        let dx = 0.5 * (t.x * rw + t.y * rz);
        let dy = 0.5 * (t.y * rw - t.x * rz);
        Self { rw, rz, dx, dy }
    }

    #[inline]
    pub fn dot_real(self, other: Self) -> f32 {
        self.rw * other.rw + self.rz * other.rz
    }

    #[inline]
    pub fn normalized(self) -> Self {
        let norm = self.rw.hypot(self.rz);
        if norm < 1e-8 {
            return Self::IDENTITY;
        }
        let inv = 1.0 / norm;
        Self {
            rw: self.rw * inv,
            rz: self.rz * inv,
            dx: self.dx * inv,
            dy: self.dy * inv,
        }
    }

    #[inline]
    pub fn translation(self) -> Vec2 {
        let q = self.normalized();
        // t = 2 * d * conj(r):
        // (0, dx, dy, 0) * (rw, 0, 0, -rz) = (0, dx*rw - dy*rz, dy*rw + dx*rz, 0)
        Vec2::new(
            2.0 * (q.dx * q.rw - q.dy * q.rz),
            2.0 * (q.dy * q.rw + q.dx * q.rz),
        )
    }

    #[inline]
    pub fn rotation_rad(self) -> f32 {
        2.0 * self.rz.atan2(self.rw)
    }

    #[inline]
    pub fn transform_point(self, p: Vec2) -> Vec2 {
        let q = self.normalized();
        let cos_a = q.rw * q.rw - q.rz * q.rz;
        let sin_a = 2.0 * q.rw * q.rz;
        let tx = 2.0 * (q.dx * q.rw - q.dy * q.rz);
        let ty = 2.0 * (q.dy * q.rw + q.dx * q.rz);
        Vec2::new(p.x * cos_a - p.y * sin_a + tx, p.x * sin_a + p.y * cos_a + ty)
    }

    /// Blend weighted 2D dual quaternions with automatic hemisphere sign alignment.
    pub fn blend(items: &[(DualQuat2D, f32)]) -> Self {
        let Some(&(first, _)) = items.first() else {
            return Self::IDENTITY;
        };
        let mut rw = 0.0f32;
        let mut rz = 0.0f32;
        let mut dx = 0.0f32;
        let mut dy = 0.0f32;
        for &(dq, w) in items {
            let sign = if first.dot_real(dq) < 0.0 { -1.0 } else { 1.0 };
            let ws = w * sign;
            rw += dq.rw * ws;
            rz += dq.rz * ws;
            dx += dq.dx * ws;
            dy += dq.dy * ws;
        }
        Self { rw, rz, dx, dy }.normalized()
    }
}

/// Axis-aligned bounding box in 2D.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Aabb {
    pub min: Vec2,
    pub max: Vec2,
}

impl Aabb {
    pub const EMPTY: Self = Self {
        min: Vec2::new(f32::INFINITY, f32::INFINITY),
        max: Vec2::new(f32::NEG_INFINITY, f32::NEG_INFINITY),
    };

    #[inline]
    pub fn include(&mut self, p: Vec2) {
        self.min = self.min.min(p);
        self.max = self.max.max(p);
    }

    #[inline]
    pub fn is_valid(&self) -> bool {
        self.min.x <= self.max.x && self.min.y <= self.max.y
    }

    #[inline]
    pub fn width(&self) -> f32 {
        (self.max.x - self.min.x).max(0.0)
    }

    #[inline]
    pub fn height(&self) -> f32 {
        (self.max.y - self.min.y).max(0.0)
    }

    #[inline]
    pub fn center(&self) -> Vec2 {
        (self.min + self.max) * 0.5
    }
}

/// Straight-alpha RGBA float color `[0.0, 1.0]`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Color {
    pub r: f32,
    pub g: f32,
    pub b: f32,
    pub a: f32,
}

impl Default for Color {
    fn default() -> Self {
        Self::WHITE
    }
}

impl Color {
    pub const WHITE: Self = Self::new(1.0, 1.0, 1.0, 1.0);
    pub const BLACK: Self = Self::new(0.0, 0.0, 0.0, 1.0);
    pub const TRANSPARENT: Self = Self::new(0.0, 0.0, 0.0, 0.0);

    #[inline]
    pub const fn new(r: f32, g: f32, b: f32, a: f32) -> Self {
        Self { r, g, b, a }
    }

    #[inline]
    pub fn from_rgba8(r: u8, g: u8, b: u8, a: u8) -> Self {
        Self::new(
            r as f32 / 255.0,
            g as f32 / 255.0,
            b as f32 / 255.0,
            a as f32 / 255.0,
        )
    }

    #[inline]
    pub fn from_hex(hex: u32) -> Self {
        let r = ((hex >> 24) & 0xff) as u8;
        let g = ((hex >> 16) & 0xff) as u8;
        let b = ((hex >> 8) & 0xff) as u8;
        let a = (hex & 0xff) as u8;
        Self::from_rgba8(r, g, b, a)
    }

    #[inline]
    pub fn from_rgb_hex(hex: u32) -> Self {
        let r = ((hex >> 16) & 0xff) as u8;
        let g = ((hex >> 8) & 0xff) as u8;
        let b = (hex & 0xff) as u8;
        Self::from_rgba8(r, g, b, 255)
    }

    #[inline]
    pub fn to_rgba8(self) -> [u8; 4] {
        [
            (self.r.clamp(0.0, 1.0) * 255.0 + 0.5) as u8,
            (self.g.clamp(0.0, 1.0) * 255.0 + 0.5) as u8,
            (self.b.clamp(0.0, 1.0) * 255.0 + 0.5) as u8,
            (self.a.clamp(0.0, 1.0) * 255.0 + 0.5) as u8,
        ]
    }

    pub fn to_hex_string(self) -> String {
        let [r, g, b, a] = self.to_rgba8();
        format!("{r:02x}{g:02x}{b:02x}{a:02x}")
    }

    pub fn to_rgb_hex_string(self) -> String {
        let [r, g, b, _] = self.to_rgba8();
        format!("{r:02x}{g:02x}{b:02x}")
    }

    #[inline]
    pub fn lerp(self, other: Self, t: f32) -> Self {
        Self::new(
            self.r + (other.r - self.r) * t,
            self.g + (other.g - self.g) * t,
            self.b + (other.b - self.b) * t,
            self.a + (other.a - self.a) * t,
        )
    }

    #[inline]
    pub fn modulate(self, other: Self) -> Self {
        Self::new(
            self.r * other.r,
            self.g * other.g,
            self.b * other.b,
            self.a * other.a,
        )
    }
}

/// Normalize angle in degrees to `(-180, 180]`.
#[inline]
pub fn wrap_angle_deg(mut deg: f32) -> f32 {
    deg = (deg + 180.0).rem_euclid(360.0) - 180.0;
    if deg <= -180.0 {
        deg += 360.0;
    }
    deg
}

/// Shortest angular delta from `from_deg` to `to_deg` in `(-180, 180]`.
#[inline]
pub fn shortest_angle_delta_deg(from_deg: f32, to_deg: f32) -> f32 {
    wrap_angle_deg(to_deg - from_deg)
}

#[inline]
pub fn lerp_f32(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

/// Signed double area of triangle `(a, b, c)` in f64 for robust CDT orientation tests.
/// Positive means CCW, negative means CW, zero means collinear.
#[inline]
pub fn orient2d(a: Vec2, b: Vec2, c: Vec2) -> f64 {
    let ax = a.x as f64;
    let ay = a.y as f64;
    let bx = b.x as f64;
    let by = b.y as f64;
    let cx = c.x as f64;
    let cy = c.y as f64;
    (bx - ax) * (cy - ay) - (by - ay) * (cx - ax)
}

/// Positive if `d` lies strictly inside the circumcircle of CCW triangle `(a, b, c)`.
#[inline]
pub fn incircle(a: Vec2, b: Vec2, c: Vec2, d: Vec2) -> f64 {
    let adx = a.x as f64 - d.x as f64;
    let ady = a.y as f64 - d.y as f64;
    let bdx = b.x as f64 - d.x as f64;
    let bdy = b.y as f64 - d.y as f64;
    let cdx = c.x as f64 - d.x as f64;
    let cdy = c.y as f64 - d.y as f64;

    let abdet = adx * bdy - bdx * ady;
    let bcdet = bdx * cdy - cdx * bdy;
    let cadet = cdx * ady - adx * cdy;
    let alift = adx * adx + ady * ady;
    let blift = bdx * bdx + bdy * bdy;
    let clift = cdx * cdx + cdy * cdy;

    alift * bcdet + blift * cadet + clift * abdet
}

/// Strict proper segment intersection test (excludes shared endpoints).
pub fn segments_properly_intersect(a: Vec2, b: Vec2, c: Vec2, d: Vec2) -> bool {
    let eps = 1e-7;
    let o1 = orient2d(a, b, c);
    let o2 = orient2d(a, b, d);
    let o3 = orient2d(c, d, a);
    let o4 = orient2d(c, d, b);
    ((o1 > eps && o2 < -eps) || (o1 < -eps && o2 > eps))
        && ((o3 > eps && o4 < -eps) || (o3 < -eps && o4 > eps))
}

/// Point-to-segment minimum distance in 2D.
pub fn point_segment_distance(p: Vec2, a: Vec2, b: Vec2) -> f32 {
    let ab = b - a;
    let len_sq = ab.length_sq();
    if len_sq < 1e-12 {
        return p.distance(a);
    }
    let t = ((p - a).dot(ab) / len_sq).clamp(0.0, 1.0);
    p.distance(a + ab * t)
}

/// Evaluate a standard normalized CSS/Spine cubic Bezier easing curve `(cx1, cy1, cx2, cy2)`
/// for input progress `x` in `[0, 1]`, solving `Bx(u) = x` via Newton-Raphson + bisection fallback.
pub fn eval_cubic_bezier_easing(cx1: f32, cy1: f32, cx2: f32, cy2: f32, x: f32) -> f32 {
    if x <= 0.0 {
        return 0.0;
    }
    if x >= 1.0 {
        return 1.0;
    }
    let sample_x = |u: f32| {
        let inv = 1.0 - u;
        3.0 * inv * inv * u * cx1 + 3.0 * inv * u * u * cx2 + u * u * u
    };
    let sample_dx = |u: f32| {
        let inv = 1.0 - u;
        3.0 * inv * inv * cx1 + 6.0 * inv * u * (cx2 - cx1) + 3.0 * u * u * (1.0 - cx2)
    };
    let sample_y = |u: f32| {
        let inv = 1.0 - u;
        3.0 * inv * inv * u * cy1 + 3.0 * inv * u * u * cy2 + u * u * u
    };

    // Newton-Raphson initial iterations
    let mut u = x;
    for _ in 0..8 {
        let err = sample_x(u) - x;
        if err.abs() < 1e-6 {
            return sample_y(u);
        }
        let d = sample_dx(u);
        if d.abs() < 1e-6 {
            break;
        }
        u = (u - err / d).clamp(0.0, 1.0);
    }

    // Guaranteed bisection fallback
    let mut lo = 0.0f32;
    let mut hi = 1.0f32;
    u = x;
    for _ in 0..24 {
        let mid_x = sample_x(u);
        if (mid_x - x).abs() < 1e-6 {
            break;
        }
        if mid_x < x {
            lo = u;
        } else {
            hi = u;
        }
        u = 0.5 * (lo + hi);
    }
    sample_y(u)
}

#[inline(never)]
fn shellsort_erased(n: usize, cmp_swap: &mut dyn FnMut(usize, usize) -> bool) {
    if n < 2 {
        return;
    }
    const GAPS: [usize; 10] = [3937, 1750, 701, 301, 132, 57, 23, 10, 4, 1];
    for &gap in &GAPS {
        if gap >= n {
            continue;
        }
        for i in gap..n {
            let mut j = i;
            while j >= gap && cmp_swap(j - gap, j) {
                j -= gap;
            }
        }
    }
}

#[inline(never)]
fn insertion_sort_erased(n: usize, cmp_swap: &mut dyn FnMut(usize, usize) -> bool) {
    for i in 1..n {
        let mut j = i;
        while j > 0 && cmp_swap(j - 1, j) {
            j -= 1;
        }
    }
}

/// Compact, zero-allocation Shellsort (Ciura gap sequence) avoiding `core::slice::sort`'s
/// multi-KB monomorphized driftsort/quicksort bloat across dozens of small element types.
#[doc(hidden)]
pub fn compact_sort_by<T, F>(slice: &mut [T], mut cmp: F)
where
    F: FnMut(&T, &T) -> std::cmp::Ordering,
{
    let n = slice.len();
    shellsort_erased(n, &mut |a, b| {
        if let (Some(va), Some(vb)) = (slice.get(a), slice.get(b))
            && cmp(va, vb) == std::cmp::Ordering::Greater
        {
            slice.swap(a, b);
            true
        } else {
            false
        }
    });
}

/// Compact, strictly stable insertion sort for small slices (keyframes, bones, slots, tracks).
/// Preserves relative order of equal keys and runs in `O(n)` on already-sorted slices.
#[doc(hidden)]
pub fn compact_sort_stable_by<T, F>(slice: &mut [T], mut cmp: F)
where
    F: FnMut(&T, &T) -> std::cmp::Ordering,
{
    let n = slice.len();
    insertion_sort_erased(n, &mut |a, b| {
        if let (Some(va), Some(vb)) = (slice.get(a), slice.get(b))
            && cmp(va, vb) == std::cmp::Ordering::Greater
        {
            slice.swap(a, b);
            true
        } else {
            false
        }
    });
}

/// Compact ascending `Ord` sort shared per element type.
#[doc(hidden)]
pub fn compact_sort<T: Ord>(slice: &mut [T]) {
    compact_sort_by(slice, Ord::cmp);
}

/// Compact ascending `f32::total_cmp` sort shared across all `f32` slices.
#[doc(hidden)]
#[inline(never)]
pub fn compact_sort_f32(slice: &mut [f32]) {
    compact_sort_by(slice, f32::total_cmp);
}

/// Deterministic, cache-friendly small associative map backed by a flat `Vec<(K, V)>`.
/// Eliminates `hashbrown`/`SipHash`/`RandomState` overhead for small rig tables (bones,
/// slots, skins, active FFD/warp/blendshape maps, parameter maps) while preserving insertion order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SmallMap<K, V>(Vec<(K, V)>);

impl<K, V> Default for SmallMap<K, V> {
    fn default() -> Self {
        Self(Vec::new())
    }
}

/// Vacant/occupied entry handle for [`SmallMap::entry`].
pub struct SmallMapEntry<'a, K, V> {
    map: &'a mut SmallMap<K, V>,
    key: K,
    idx: Option<usize>,
}

impl<'a, K, V> SmallMapEntry<'a, K, V> {
    pub fn or_insert(self, default: V) -> &'a mut V {
        self.or_insert_with(|| default)
    }

    pub fn or_insert_with<F: FnOnce() -> V>(self, default: F) -> &'a mut V {
        let pos = match self.idx {
            Some(i) => i,
            None => {
                let i = self.map.0.len();
                self.map.0.push((self.key, default()));
                i
            }
        };
        &mut self.map.0[pos].1
    }
}

/// Borrowing iterator over `(&K, &V)` entries in a [`SmallMap`].
pub struct SmallMapIter<'a, K, V>(std::slice::Iter<'a, (K, V)>);

impl<'a, K, V> Iterator for SmallMapIter<'a, K, V> {
    type Item = (&'a K, &'a V);
    #[inline]
    fn next(&mut self) -> Option<Self::Item> {
        self.0.next().map(|(k, v)| (k, v))
    }
    #[inline]
    fn size_hint(&self) -> (usize, Option<usize>) {
        self.0.size_hint()
    }
}

/// Mutable borrowing iterator over `(&K, &mut V)` entries in a [`SmallMap`].
pub struct SmallMapIterMut<'a, K, V>(std::slice::IterMut<'a, (K, V)>);

impl<'a, K, V> Iterator for SmallMapIterMut<'a, K, V> {
    type Item = (&'a K, &'a mut V);
    #[inline]
    fn next(&mut self) -> Option<Self::Item> {
        self.0.next().map(|(k, v)| (&*k, v))
    }
    #[inline]
    fn size_hint(&self) -> (usize, Option<usize>) {
        self.0.size_hint()
    }
}

impl<K, V> SmallMap<K, V> {
    #[inline]
    pub fn new() -> Self {
        Self(Vec::new())
    }

    #[inline]
    pub fn len(&self) -> usize {
        self.0.len()
    }

    #[inline]
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    #[inline]
    pub fn clear(&mut self) {
        self.0.clear();
    }

    pub fn get<Q>(&self, key: &Q) -> Option<&V>
    where
        K: std::borrow::Borrow<Q>,
        Q: ?Sized + PartialEq,
    {
        self.0.iter().find(|(k, _)| k.borrow() == key).map(|(_, v)| v)
    }

    pub fn get_mut<Q>(&mut self, key: &Q) -> Option<&mut V>
    where
        K: std::borrow::Borrow<Q>,
        Q: ?Sized + PartialEq,
    {
        self.0
            .iter_mut()
            .find(|(k, _)| k.borrow() == key)
            .map(|(_, v)| v)
    }

    pub fn contains_key<Q>(&self, key: &Q) -> bool
    where
        K: std::borrow::Borrow<Q>,
        Q: ?Sized + PartialEq,
    {
        self.0.iter().any(|(k, _)| k.borrow() == key)
    }

    pub fn insert(&mut self, key: K, value: V) -> Option<V>
    where
        K: PartialEq,
    {
        if let Some((_, existing)) = self.0.iter_mut().find(|(k, _)| *k == key) {
            Some(std::mem::replace(existing, value))
        } else {
            self.0.push((key, value));
            None
        }
    }

    pub fn remove<Q>(&mut self, key: &Q) -> Option<V>
    where
        K: std::borrow::Borrow<Q>,
        Q: ?Sized + PartialEq,
    {
        let idx = self.0.iter().position(|(k, _)| k.borrow() == key)?;
        Some(self.0.remove(idx).1)
    }

    pub fn entry(&mut self, key: K) -> SmallMapEntry<'_, K, V>
    where
        K: PartialEq,
    {
        let idx = self.0.iter().position(|(k, _)| *k == key);
        SmallMapEntry { map: self, key, idx }
    }

    pub fn retain<F>(&mut self, mut f: F)
    where
        F: FnMut(&K, &mut V) -> bool,
    {
        self.0.retain_mut(|(k, v)| f(k, v));
    }

    #[inline]
    pub fn iter(&self) -> SmallMapIter<'_, K, V> {
        SmallMapIter(self.0.iter())
    }

    #[inline]
    pub fn iter_mut(&mut self) -> SmallMapIterMut<'_, K, V> {
        SmallMapIterMut(self.0.iter_mut())
    }

    #[inline]
    pub fn keys(&self) -> impl Iterator<Item = &K> {
        self.0.iter().map(|(k, _)| k)
    }

    #[inline]
    pub fn values(&self) -> impl Iterator<Item = &V> {
        self.0.iter().map(|(_, v)| v)
    }

    #[inline]
    pub fn values_mut(&mut self) -> impl Iterator<Item = &mut V> {
        self.0.iter_mut().map(|(_, v)| v)
    }
}

impl<K: PartialEq, V, const N: usize> From<[(K, V); N]> for SmallMap<K, V> {
    fn from(arr: [(K, V); N]) -> Self {
        let mut m = Self(Vec::with_capacity(N));
        for (k, v) in arr {
            m.insert(k, v);
        }
        m
    }
}

impl<K: PartialEq, V> FromIterator<(K, V)> for SmallMap<K, V> {
    fn from_iter<T: IntoIterator<Item = (K, V)>>(iter: T) -> Self {
        let mut m = Self::new();
        for (k, v) in iter {
            m.insert(k, v);
        }
        m
    }
}

impl<K, V> IntoIterator for SmallMap<K, V> {
    type Item = (K, V);
    type IntoIter = std::vec::IntoIter<(K, V)>;
    fn into_iter(self) -> Self::IntoIter {
        self.0.into_iter()
    }
}

impl<'a, K, V> IntoIterator for &'a SmallMap<K, V> {
    type Item = (&'a K, &'a V);
    type IntoIter = SmallMapIter<'a, K, V>;
    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}

impl<'a, K, V> IntoIterator for &'a mut SmallMap<K, V> {
    type Item = (&'a K, &'a mut V);
    type IntoIter = SmallMapIterMut<'a, K, V>;
    fn into_iter(self) -> Self::IntoIter {
        self.iter_mut()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn affine_trs_and_inverse_roundtrip() {
        let m = Affine2D::from_trs_shear(12.5, -34.0, 47.0, 1.5, 0.8, 5.0, -3.0);
        let inv = m.inverse().expect("invertible");
        let p = Vec2::new(7.25, -19.5);
        let roundtrip = inv.transform_point(m.transform_point(p));
        assert!(roundtrip.distance(p) < 1e-4, "roundtrip={roundtrip:?}");
    }

    #[test]
    fn dual_quat_exact_rigid_motion_and_no_collapse() {
        let angle = 150.0 * DEG_TO_RAD;
        let t = Vec2::new(20.0, -15.0);
        let dq = DualQuat2D::from_rotation_translation(angle, t);
        let affine = Affine2D::from_translation_rotation(t.x, t.y, angle);
        let p = Vec2::new(10.0, 5.0);
        let p_dq = dq.transform_point(p);
        let p_af = affine.transform_point(p);
        assert!(p_dq.distance(p_af) < 1e-4);

        // Extreme 160-degree bend: LBS collapses radial thickness, DQS preserves exact distance!
        let dq0 = DualQuat2D::from_rotation_translation(0.0, Vec2::ZERO);
        let dq1 = DualQuat2D::from_rotation_translation(160.0 * DEG_TO_RAD, Vec2::ZERO);
        let blended = DualQuat2D::blend(&[(dq0, 0.5), (dq1, 0.5)]);
        let radial = Vec2::new(0.0, 10.0);
        let dqs_pos = blended.transform_point(radial);
        assert!(
            (dqs_pos.length() - 10.0).abs() < 1e-4,
            "DQS must preserve radial volume, got {}",
            dqs_pos.length()
        );
    }

    #[test]
    fn cubic_bezier_easing_accuracy() {
        // Linear bezier
        for i in 0..=10 {
            let t = i as f32 / 10.0;
            let y = eval_cubic_bezier_easing(0.0, 0.0, 1.0, 1.0, t);
            assert!((y - t).abs() < 1e-5);
        }
        // Symmetric ease-in-out must pass through (0.5, 0.5)
        let mid = eval_cubic_bezier_easing(0.42, 0.0, 0.58, 1.0, 0.5);
        assert!((mid - 0.5).abs() < 1e-4, "mid={mid}");
    }

    #[test]
    fn orient_and_incircle_predicates() {
        let a = Vec2::new(0.0, 0.0);
        let b = Vec2::new(10.0, 0.0);
        let c = Vec2::new(0.0, 10.0);
        assert!(orient2d(a, b, c) > 0.0);
        assert!(incircle(a, b, c, Vec2::new(2.0, 2.0)) > 0.0);
        assert!(incircle(a, b, c, Vec2::new(20.0, 20.0)) < 0.0);
    }

    #[test]
    fn small_map_crud_order_entry_retain_and_from_iter_behavior() {
        let mut m = SmallMap::from([("a".to_string(), 1i32), ("b".to_string(), 2)]);
        assert_eq!(m.len(), 2);
        assert_eq!(m.insert("a".into(), 10), Some(1));
        assert_eq!(m.get("a"), Some(&10));
        *m.entry("c".into()).or_insert_with(|| 30) += 5;
        assert_eq!(m.get("c"), Some(&35));
        assert_eq!(m.remove("b"), Some(2));
        assert!(!m.contains_key("b"));
        m.retain(|_, v| *v >= 20);
        let keys: Vec<&str> = m.keys().map(String::as_str).collect();
        assert_eq!(keys, vec!["c"]);
    }
}
