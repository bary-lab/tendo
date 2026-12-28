//! Multi-core anti-aliased CPU software renderer for deformed CDT skeletal meshes,
//! supporting premultiplied alpha, SSAA supersampling, Spine 4.2 blend modes,
//! bone/wireframe/IK/physics diagnostic overlays, and studio Contact Sheet generation.

use crate::animation::{AnimationState, RigAsset};
use crate::atlas::TextureAtlas;
use crate::constraints::ConstraintRig;
use crate::image::RgbaImage;
use crate::math::{Affine2D, Color, Vec2};
use crate::skeleton::{Attachment, BlendMode, RegionAttachment, SkeletonData, SkeletonPose};
use crate::skinning::{deform_clipping_vertices, deform_mesh_vertices};

/// Soft elliptical ground contact shadow rendered beneath a standing/running character.
#[derive(Debug, Clone, Copy)]
pub struct GroundShadow {
    /// Center position in skeleton world coordinates (Y-up).
    pub center: Vec2,
    pub radius_x: f32,
    pub radius_y: f32,
    pub opacity: f32,
}

/// Camera / viewport configuration mapping skeleton world coords (Y-up) into image pixels (Y-down).
#[derive(Debug, Clone)]
pub struct RenderConfig {
    pub width: u32,
    pub height: u32,
    /// Supersampling factor (`1` = fast, `2` = crisp 2x2 SSAA anti-aliasing).
    pub ssaa: u32,
    /// World point mapped to canvas center `(width/2, height/2)`.
    pub camera_center: Vec2,
    /// Pixels per world unit (`1.0` = 1:1).
    pub zoom: f32,
    /// Optional opaque/tinted studio backdrop; `[0,0,0,0]` for transparent alpha export.
    pub background: [u8; 4],
    /// Optional soft radial ground shadow rendered beneath the character.
    pub ground_shadow: Option<GroundShadow>,
}

impl Default for RenderConfig {
    fn default() -> Self {
        Self {
            width: 512,
            height: 512,
            ssaa: 2,
            camera_center: Vec2::ZERO,
            zoom: 1.0,
            background: [0, 0, 0, 0],
            ground_shadow: None,
        }
    }
}

/// Optional visual diagnostic overlay drawn atop rendered frames.
#[derive(Debug, Clone, Default)]
pub struct DebugOverlayConfig {
    pub draw_wireframe: bool,
    pub draw_hull: bool,
    pub draw_bones: bool,
    pub draw_ik_targets: bool,
    pub draw_physics_trails: bool,
}

impl DebugOverlayConfig {
    pub fn all() -> Self {
        Self {
            draw_wireframe: true,
            draw_hull: true,
            draw_bones: true,
            draw_ik_targets: true,
            draw_physics_trails: true,
        }
    }

    pub fn any(&self) -> bool {
        self.draw_wireframe
            || self.draw_hull
            || self.draw_bones
            || self.draw_ik_targets
            || self.draw_physics_trails
    }
}

// ============================================================================
// Cross-Platform 4-Lane SIMD Pixel Helpers (ARM64 NEON + x86_64 SSE2 + Scalar)
// ============================================================================

#[inline(always)]
#[allow(dead_code)]
fn bilinear_blend4_scalar(
    p00: [f32; 4],
    p10: [f32; 4],
    p01: [f32; 4],
    p11: [f32; 4],
    w: [f32; 4],
) -> [f32; 4] {
    [
        p00[0] * w[0] + p10[0] * w[1] + p01[0] * w[2] + p11[0] * w[3],
        p00[1] * w[0] + p10[1] * w[1] + p01[1] * w[2] + p11[1] * w[3],
        p00[2] * w[0] + p10[2] * w[1] + p01[2] * w[2] + p11[2] * w[3],
        p00[3] * w[0] + p10[3] * w[1] + p01[3] * w[2] + p11[3] * w[3],
    ]
}

#[inline(always)]
fn bilinear_blend4(
    p00: [f32; 4],
    p10: [f32; 4],
    p01: [f32; 4],
    p11: [f32; 4],
    w: [f32; 4],
) -> [f32; 4] {
    #[cfg(target_arch = "aarch64")]
    unsafe {
        use std::arch::aarch64::{vfmaq_n_f32, vld1q_f32, vmulq_n_f32, vst1q_f32};
        let mut acc = vmulq_n_f32(vld1q_f32(p00.as_ptr()), w[0]);
        acc = vfmaq_n_f32(acc, vld1q_f32(p10.as_ptr()), w[1]);
        acc = vfmaq_n_f32(acc, vld1q_f32(p01.as_ptr()), w[2]);
        acc = vfmaq_n_f32(acc, vld1q_f32(p11.as_ptr()), w[3]);
        let mut out = [0.0f32; 4];
        vst1q_f32(out.as_mut_ptr(), acc);
        out
    }
    #[cfg(target_arch = "x86_64")]
    unsafe {
        use std::arch::x86_64::{_mm_add_ps, _mm_loadu_ps, _mm_mul_ps, _mm_set1_ps, _mm_storeu_ps};
        let a0 = _mm_mul_ps(_mm_loadu_ps(p00.as_ptr()), _mm_set1_ps(w[0]));
        let a1 = _mm_mul_ps(_mm_loadu_ps(p10.as_ptr()), _mm_set1_ps(w[1]));
        let a2 = _mm_mul_ps(_mm_loadu_ps(p01.as_ptr()), _mm_set1_ps(w[2]));
        let a3 = _mm_mul_ps(_mm_loadu_ps(p11.as_ptr()), _mm_set1_ps(w[3]));
        let sum = _mm_add_ps(_mm_add_ps(a0, a1), _mm_add_ps(a2, a3));
        let mut out = [0.0f32; 4];
        _mm_storeu_ps(out.as_mut_ptr(), sum);
        out
    }
    #[cfg(not(any(target_arch = "aarch64", target_arch = "x86_64")))]
    {
        bilinear_blend4_scalar(p00, p10, p01, p11, w)
    }
}

#[inline(always)]
#[allow(dead_code)]
fn blend_normal_scalar(dst: &mut [f32; 4], src: [f32; 4]) {
    let inv = 1.0 - src[3].clamp(0.0, 1.0);
    dst[0] = src[0] + dst[0] * inv;
    dst[1] = src[1] + dst[1] * inv;
    dst[2] = src[2] + dst[2] * inv;
    dst[3] = src[3] + dst[3] * inv;
}

#[inline(always)]
fn blend_normal_simd(dst: &mut [f32; 4], src: [f32; 4]) {
    let inv = 1.0 - src[3].clamp(0.0, 1.0);
    #[cfg(target_arch = "aarch64")]
    unsafe {
        use std::arch::aarch64::{vfmaq_n_f32, vld1q_f32, vst1q_f32};
        let res = vfmaq_n_f32(vld1q_f32(src.as_ptr()), vld1q_f32(dst.as_ptr()), inv);
        vst1q_f32(dst.as_mut_ptr(), res);
    }
    #[cfg(target_arch = "x86_64")]
    unsafe {
        use std::arch::x86_64::{_mm_add_ps, _mm_loadu_ps, _mm_mul_ps, _mm_set1_ps, _mm_storeu_ps};
        let s = _mm_loadu_ps(src.as_ptr());
        let d = _mm_loadu_ps(dst.as_ptr());
        let res = _mm_add_ps(s, _mm_mul_ps(d, _mm_set1_ps(inv)));
        _mm_storeu_ps(dst.as_mut_ptr(), res);
    }
    #[cfg(not(any(target_arch = "aarch64", target_arch = "x86_64")))]
    {
        let _ = inv;
        blend_normal_scalar(dst, src);
    }
}

#[inline(always)]
#[allow(dead_code)]
fn blend_additive_scalar(dst: &mut [f32; 4], src: [f32; 4]) {
    let sa = src[3].clamp(0.0, 1.0);
    let da = dst[3].clamp(0.0, 1.0);
    dst[0] = (dst[0] + src[0]).clamp(0.0, 1.0);
    dst[1] = (dst[1] + src[1]).clamp(0.0, 1.0);
    dst[2] = (dst[2] + src[2]).clamp(0.0, 1.0);
    dst[3] = (da + sa * (1.0 - da)).clamp(0.0, 1.0);
}

#[inline(always)]
fn blend_additive_simd(dst: &mut [f32; 4], src: [f32; 4]) {
    let sa = src[3].clamp(0.0, 1.0);
    let da = dst[3].clamp(0.0, 1.0);
    let out_a = (da + sa * (1.0 - da)).clamp(0.0, 1.0);
    #[cfg(target_arch = "aarch64")]
    unsafe {
        use std::arch::aarch64::{vaddq_f32, vdupq_n_f32, vld1q_f32, vmaxq_f32, vminq_f32, vst1q_f32};
        let sum = vaddq_f32(vld1q_f32(dst.as_ptr()), vld1q_f32(src.as_ptr()));
        let clamped = vminq_f32(vmaxq_f32(sum, vdupq_n_f32(0.0)), vdupq_n_f32(1.0));
        vst1q_f32(dst.as_mut_ptr(), clamped);
        dst[3] = out_a;
    }
    #[cfg(target_arch = "x86_64")]
    unsafe {
        use std::arch::x86_64::{_mm_add_ps, _mm_loadu_ps, _mm_max_ps, _mm_min_ps, _mm_set1_ps, _mm_storeu_ps};
        let sum = _mm_add_ps(_mm_loadu_ps(dst.as_ptr()), _mm_loadu_ps(src.as_ptr()));
        let clamped = _mm_min_ps(_mm_max_ps(sum, _mm_set1_ps(0.0)), _mm_set1_ps(1.0));
        _mm_storeu_ps(dst.as_mut_ptr(), clamped);
        dst[3] = out_a;
    }
    #[cfg(not(any(target_arch = "aarch64", target_arch = "x86_64")))]
    {
        let _ = out_a;
        blend_additive_scalar(dst, src);
    }
}

#[inline(always)]
#[allow(dead_code)]
fn blend_multiply_scalar(dst: &mut [f32; 4], src: [f32; 4]) {
    let sa = src[3].clamp(0.0, 1.0);
    let da = dst[3].clamp(0.0, 1.0);
    let inv_sa = 1.0 - sa;
    let inv_da = 1.0 - da;
    dst[0] = (src[0] * dst[0] + src[0] * inv_da + dst[0] * inv_sa).clamp(0.0, 1.0);
    dst[1] = (src[1] * dst[1] + src[1] * inv_da + dst[1] * inv_sa).clamp(0.0, 1.0);
    dst[2] = (src[2] * dst[2] + src[2] * inv_da + dst[2] * inv_sa).clamp(0.0, 1.0);
    dst[3] = (sa + da * inv_sa).clamp(0.0, 1.0);
}

/// Premultiplied W3C Multiply in 4 lanes: `src * dst + src * (1 - da) + dst * (1 - sa)`.
/// Note: for lane 3, `sa*da + sa*(1-da) + da*(1-sa) == sa + da*(1-sa)` identically!
#[inline(always)]
fn blend_multiply_simd(dst: &mut [f32; 4], src: [f32; 4]) {
    let inv_sa = 1.0 - src[3].clamp(0.0, 1.0);
    let inv_da = 1.0 - dst[3].clamp(0.0, 1.0);
    #[cfg(target_arch = "aarch64")]
    unsafe {
        use std::arch::aarch64::{
            vdupq_n_f32, vfmaq_n_f32, vld1q_f32, vmaxq_f32, vminq_f32, vmulq_f32, vst1q_f32,
        };
        let s = vld1q_f32(src.as_ptr());
        let d = vld1q_f32(dst.as_ptr());
        let mut acc = vmulq_f32(s, d);
        acc = vfmaq_n_f32(acc, s, inv_da);
        acc = vfmaq_n_f32(acc, d, inv_sa);
        let clamped = vminq_f32(vmaxq_f32(acc, vdupq_n_f32(0.0)), vdupq_n_f32(1.0));
        vst1q_f32(dst.as_mut_ptr(), clamped);
    }
    #[cfg(target_arch = "x86_64")]
    unsafe {
        use std::arch::x86_64::{
            _mm_add_ps, _mm_loadu_ps, _mm_max_ps, _mm_min_ps, _mm_mul_ps, _mm_set1_ps, _mm_storeu_ps,
        };
        let s = _mm_loadu_ps(src.as_ptr());
        let d = _mm_loadu_ps(dst.as_ptr());
        let prod = _mm_mul_ps(s, d);
        let t1 = _mm_mul_ps(s, _mm_set1_ps(inv_da));
        let t2 = _mm_mul_ps(d, _mm_set1_ps(inv_sa));
        let acc = _mm_add_ps(_mm_add_ps(prod, t1), t2);
        let clamped = _mm_min_ps(_mm_max_ps(acc, _mm_set1_ps(0.0)), _mm_set1_ps(1.0));
        _mm_storeu_ps(dst.as_mut_ptr(), clamped);
    }
    #[cfg(not(any(target_arch = "aarch64", target_arch = "x86_64")))]
    {
        let _ = (inv_sa, inv_da);
        blend_multiply_scalar(dst, src);
    }
}

#[inline(always)]
#[allow(dead_code)]
fn blend_screen_scalar(dst: &mut [f32; 4], src: [f32; 4]) {
    dst[0] = (src[0] + dst[0] - src[0] * dst[0]).clamp(0.0, 1.0);
    dst[1] = (src[1] + dst[1] - src[1] * dst[1]).clamp(0.0, 1.0);
    dst[2] = (src[2] + dst[2] - src[2] * dst[2]).clamp(0.0, 1.0);
    dst[3] = (src[3] + dst[3] - src[3] * dst[3]).clamp(0.0, 1.0);
}

/// Premultiplied W3C Screen in 4 lanes: `clamp(src + dst - src * dst, 0, 1)`.
/// Identical across RGB and Alpha lanes!
#[inline(always)]
fn blend_screen_simd(dst: &mut [f32; 4], src: [f32; 4]) {
    #[cfg(target_arch = "aarch64")]
    unsafe {
        use std::arch::aarch64::{
            vaddq_f32, vdupq_n_f32, vld1q_f32, vmaxq_f32, vminq_f32, vmulq_f32, vst1q_f32,
            vsubq_f32,
        };
        let s = vld1q_f32(src.as_ptr());
        let d = vld1q_f32(dst.as_ptr());
        let res = vsubq_f32(vaddq_f32(s, d), vmulq_f32(s, d));
        let clamped = vminq_f32(vmaxq_f32(res, vdupq_n_f32(0.0)), vdupq_n_f32(1.0));
        vst1q_f32(dst.as_mut_ptr(), clamped);
    }
    #[cfg(target_arch = "x86_64")]
    unsafe {
        use std::arch::x86_64::{
            _mm_add_ps, _mm_loadu_ps, _mm_max_ps, _mm_min_ps, _mm_mul_ps, _mm_set1_ps,
            _mm_storeu_ps, _mm_sub_ps,
        };
        let s = _mm_loadu_ps(src.as_ptr());
        let d = _mm_loadu_ps(dst.as_ptr());
        let res = _mm_sub_ps(_mm_add_ps(s, d), _mm_mul_ps(s, d));
        let clamped = _mm_min_ps(_mm_max_ps(res, _mm_set1_ps(0.0)), _mm_set1_ps(1.0));
        _mm_storeu_ps(dst.as_mut_ptr(), clamped);
    }
    #[cfg(not(any(target_arch = "aarch64", target_arch = "x86_64")))]
    {
        blend_screen_scalar(dst, src);
    }
}

#[inline(always)]
#[allow(dead_code)]
fn blend_overlay_scalar(dst: &mut [f32; 4], src: [f32; 4]) {
    let sa = src[3].clamp(0.0, 1.0);
    let da = dst[3].clamp(0.0, 1.0);
    let inv_sa = 1.0 - sa;
    let inv_da = 1.0 - da;
    let sada = sa * da;
    for i in 0..3 {
        let sc = src[i];
        let dc = dst[i];
        let v = if 2.0 * dc <= da {
            2.0 * sc * dc + sc * inv_da + dc * inv_sa
        } else {
            sc * (1.0 + da) + dc * (1.0 + sa) - sada - 2.0 * sc * dc
        };
        dst[i] = v.clamp(0.0, 1.0);
    }
    dst[3] = (sa + da * inv_sa).clamp(0.0, 1.0);
}

/// Premultiplied W3C Overlay in 4 lanes: branchless SIMD select per channel (`2*dst > da`).
#[inline(always)]
fn blend_overlay_simd(dst: &mut [f32; 4], src: [f32; 4]) {
    let sa = src[3].clamp(0.0, 1.0);
    let da = dst[3].clamp(0.0, 1.0);
    let inv_sa = 1.0 - sa;
    let inv_da = 1.0 - da;
    let out_a = (sa + da * inv_sa).clamp(0.0, 1.0);
    #[cfg(target_arch = "aarch64")]
    unsafe {
        use std::arch::aarch64::{
            vaddq_f32, vbslq_f32, vcgtq_f32, vdupq_n_f32, vfmaq_n_f32, vld1q_f32, vmaxq_f32,
            vminq_f32, vmulq_f32, vmulq_n_f32, vst1q_f32, vsubq_f32,
        };
        let s = vld1q_f32(src.as_ptr());
        let d = vld1q_f32(dst.as_ptr());
        let two_sd = vmulq_n_f32(vmulq_f32(s, d), 2.0);
        let dark = vfmaq_n_f32(vfmaq_n_f32(two_sd, s, inv_da), d, inv_sa);
        let light = vsubq_f32(
            vsubq_f32(
                vaddq_f32(vmulq_n_f32(s, 1.0 + da), vmulq_n_f32(d, 1.0 + sa)),
                vdupq_n_f32(sa * da),
            ),
            two_sd,
        );
        let mask = vcgtq_f32(vmulq_n_f32(d, 2.0), vdupq_n_f32(da));
        let sel = vbslq_f32(mask, light, dark);
        let clamped = vminq_f32(vmaxq_f32(sel, vdupq_n_f32(0.0)), vdupq_n_f32(1.0));
        vst1q_f32(dst.as_mut_ptr(), clamped);
        dst[3] = out_a;
    }
    #[cfg(target_arch = "x86_64")]
    unsafe {
        use std::arch::x86_64::{
            _mm_add_ps, _mm_and_ps, _mm_andnot_ps, _mm_cmpgt_ps, _mm_loadu_ps, _mm_max_ps,
            _mm_min_ps, _mm_mul_ps, _mm_or_ps, _mm_set1_ps, _mm_storeu_ps, _mm_sub_ps,
        };
        let s = _mm_loadu_ps(src.as_ptr());
        let d = _mm_loadu_ps(dst.as_ptr());
        let two = _mm_set1_ps(2.0);
        let two_sd = _mm_mul_ps(two, _mm_mul_ps(s, d));
        let dark = _mm_add_ps(
            _mm_add_ps(two_sd, _mm_mul_ps(s, _mm_set1_ps(inv_da))),
            _mm_mul_ps(d, _mm_set1_ps(inv_sa)),
        );
        let light = _mm_sub_ps(
            _mm_sub_ps(
                _mm_add_ps(
                    _mm_mul_ps(s, _mm_set1_ps(1.0 + da)),
                    _mm_mul_ps(d, _mm_set1_ps(1.0 + sa)),
                ),
                _mm_set1_ps(sa * da),
            ),
            two_sd,
        );
        let mask = _mm_cmpgt_ps(_mm_mul_ps(two, d), _mm_set1_ps(da));
        let sel = _mm_or_ps(_mm_and_ps(mask, light), _mm_andnot_ps(mask, dark));
        let clamped = _mm_min_ps(_mm_max_ps(sel, _mm_set1_ps(0.0)), _mm_set1_ps(1.0));
        _mm_storeu_ps(dst.as_mut_ptr(), clamped);
        dst[3] = out_a;
    }
    #[cfg(not(any(target_arch = "aarch64", target_arch = "x86_64")))]
    {
        let _ = (inv_da, out_a);
        blend_overlay_scalar(dst, src);
    }
}

#[inline(always)]
#[allow(dead_code)]
fn avg4_scalar(a: [f32; 4], b: [f32; 4], c: [f32; 4], d: [f32; 4]) -> [f32; 4] {
    [
        (a[0] + b[0] + c[0] + d[0]) * 0.25,
        (a[1] + b[1] + c[1] + d[1]) * 0.25,
        (a[2] + b[2] + c[2] + d[2]) * 0.25,
        (a[3] + b[3] + c[3] + d[3]) * 0.25,
    ]
}

#[inline(always)]
fn avg4_simd(a: [f32; 4], b: [f32; 4], c: [f32; 4], d: [f32; 4]) -> [f32; 4] {
    #[cfg(target_arch = "aarch64")]
    unsafe {
        use std::arch::aarch64::{vaddq_f32, vld1q_f32, vmulq_n_f32, vst1q_f32};
        let s0 = vaddq_f32(vld1q_f32(a.as_ptr()), vld1q_f32(b.as_ptr()));
        let s1 = vaddq_f32(vld1q_f32(c.as_ptr()), vld1q_f32(d.as_ptr()));
        let avg = vmulq_n_f32(vaddq_f32(s0, s1), 0.25);
        let mut out = [0.0f32; 4];
        vst1q_f32(out.as_mut_ptr(), avg);
        out
    }
    #[cfg(target_arch = "x86_64")]
    unsafe {
        use std::arch::x86_64::{_mm_add_ps, _mm_loadu_ps, _mm_mul_ps, _mm_set1_ps, _mm_storeu_ps};
        let s0 = _mm_add_ps(_mm_loadu_ps(a.as_ptr()), _mm_loadu_ps(b.as_ptr()));
        let s1 = _mm_add_ps(_mm_loadu_ps(c.as_ptr()), _mm_loadu_ps(d.as_ptr()));
        let avg = _mm_mul_ps(_mm_add_ps(s0, s1), _mm_set1_ps(0.25));
        let mut out = [0.0f32; 4];
        _mm_storeu_ps(out.as_mut_ptr(), avg);
        out
    }
    #[cfg(not(any(target_arch = "aarch64", target_arch = "x86_64")))]
    {
        avg4_scalar(a, b, c, d)
    }
}

/// Spine 4.2 Two-Color Tint (`TintBlack`) in premultiplied RGBA space (zero alpha division):
/// `out_rgb = tex_rgb * light_rgb + (tex_a - tex_rgb) * dark_rgb`, `out_a = tex_a * light_a`.
#[inline(always)]
#[allow(dead_code)]
fn tint_two_color_scalar(tex: [f32; 4], light: [f32; 4], dark: [f32; 4]) -> [f32; 4] {
    let a = tex[3];
    [
        (tex[0] * light[0] + (a - tex[0]) * dark[0]).clamp(0.0, 1.0),
        (tex[1] * light[1] + (a - tex[1]) * dark[1]).clamp(0.0, 1.0),
        (tex[2] * light[2] + (a - tex[2]) * dark[2]).clamp(0.0, 1.0),
        (a * light[3]).clamp(0.0, 1.0),
    ]
}

#[inline(always)]
fn tint_two_color_simd(tex: [f32; 4], light: [f32; 4], dark: [f32; 4]) -> [f32; 4] {
    #[cfg(target_arch = "aarch64")]
    unsafe {
        use std::arch::aarch64::{
            vdupq_n_f32, vfmaq_f32, vld1q_f32, vmaxq_f32, vminq_f32, vmulq_f32, vst1q_f32,
            vsubq_f32,
        };
        let t = vld1q_f32(tex.as_ptr());
        let l = vld1q_f32(light.as_ptr());
        let d = vld1q_f32(dark.as_ptr());
        let inv_t = vsubq_f32(vdupq_n_f32(tex[3]), t);
        let raw = vfmaq_f32(vmulq_f32(t, l), inv_t, d);
        let clamped = vminq_f32(vmaxq_f32(raw, vdupq_n_f32(0.0)), vdupq_n_f32(1.0));
        let mut out = [0.0f32; 4];
        vst1q_f32(out.as_mut_ptr(), clamped);
        out
    }
    #[cfg(target_arch = "x86_64")]
    unsafe {
        use std::arch::x86_64::{
            _mm_add_ps, _mm_loadu_ps, _mm_max_ps, _mm_min_ps, _mm_mul_ps, _mm_set1_ps,
            _mm_storeu_ps, _mm_sub_ps,
        };
        let t = _mm_loadu_ps(tex.as_ptr());
        let l = _mm_loadu_ps(light.as_ptr());
        let d = _mm_loadu_ps(dark.as_ptr());
        let inv_t = _mm_sub_ps(_mm_set1_ps(tex[3]), t);
        let raw = _mm_add_ps(_mm_mul_ps(t, l), _mm_mul_ps(inv_t, d));
        let clamped = _mm_min_ps(_mm_max_ps(raw, _mm_set1_ps(0.0)), _mm_set1_ps(1.0));
        let mut out = [0.0f32; 4];
        _mm_storeu_ps(out.as_mut_ptr(), clamped);
        out
    }
    #[cfg(not(any(target_arch = "aarch64", target_arch = "x86_64")))]
    {
        tint_two_color_scalar(tex, light, dark)
    }
}

/// Floating-point premultiplied RGBA framebuffer for artifact-free compositing.
struct FbPremul {
    w: usize,
    h: usize,
    px: Vec<[f32; 4]>,
}

impl FbPremul {
    fn new(w: usize, h: usize, bg: [u8; 4]) -> Self {
        let a = bg[3] as f32 / 255.0;
        let fill = [
            (bg[0] as f32 / 255.0) * a,
            (bg[1] as f32 / 255.0) * a,
            (bg[2] as f32 / 255.0) * a,
            a,
        ];
        Self {
            w,
            h,
            px: vec![fill; w * h],
        }
    }

    #[inline(always)]
    fn blend_pixel(&mut self, x: usize, y: usize, src: [f32; 4], mode: BlendMode) {
        if src[3] <= 1e-5 && src[0] <= 1e-5 && src[1] <= 1e-5 && src[2] <= 1e-5 {
            return;
        }
        let dst = &mut self.px[y * self.w + x];
        match mode {
            BlendMode::Normal => blend_normal_simd(dst, src),
            BlendMode::Additive => blend_additive_simd(dst, src),
            BlendMode::Multiply => blend_multiply_simd(dst, src),
            BlendMode::Screen => blend_screen_simd(dst, src),
            BlendMode::Overlay => blend_overlay_simd(dst, src),
        }
    }

    fn to_rgba_image_downsampled(&self, ssaa: usize) -> RgbaImage {
        let ss = ssaa.max(1);
        let out_w = (self.w / ss).max(1);
        let out_h = (self.h / ss).max(1);
        let mut img = RgbaImage::new(out_w as u32, out_h as u32);

        if ss == 1 {
            for (&[pr, pg, pb, pa], dst) in self.px.iter().zip(img.data.chunks_exact_mut(4)) {
                if pa > 1e-5
                    && let [r, g, b, a] = dst
                {
                    let inv_a = 1.0 / pa;
                    *r = ((pr * inv_a).clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
                    *g = ((pg * inv_a).clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
                    *b = ((pb * inv_a).clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
                    *a = (pa.clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
                }
            }
            return img;
        }

        if ss == 2 {
            let stride = self.w;
            for (oy, out_row) in img.data.chunks_exact_mut(out_w * 4).enumerate() {
                let r0 = (oy * 2) * stride;
                let r1 = r0 + stride;
                if let (Some(row0), Some(row1)) = (self.px.get(r0..r0 + out_w * 2), self.px.get(r1..r1 + out_w * 2)) {
                    for ((p0, p1), dst) in row0
                        .chunks_exact(2)
                        .zip(row1.chunks_exact(2))
                        .zip(out_row.chunks_exact_mut(4))
                    {
                        if let (&[a0, a1], &[b0, b1], [r, g, b, a]) = (p0, p1, dst) {
                            let avg = avg4_simd(a0, a1, b0, b1);
                            if avg[3] > 1e-5 {
                                let inv_a = 1.0 / avg[3];
                                *r = ((avg[0] * inv_a).clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
                                *g = ((avg[1] * inv_a).clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
                                *b = ((avg[2] * inv_a).clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
                                *a = (avg[3].clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
                            }
                        }
                    }
                }
            }
            return img;
        }

        let inv_n = 1.0 / ((ss * ss) as f32);
        for oy in 0..out_h {
            for ox in 0..out_w {
                let mut pr = 0.0f32;
                let mut pg = 0.0f32;
                let mut pb = 0.0f32;
                let mut pa = 0.0f32;
                for fy in 0..ss {
                    let row = (oy * ss + fy) * self.w + ox * ss;
                    for fx in 0..ss {
                        let p = self.px[row + fx];
                        pr += p[0];
                        pg += p[1];
                        pb += p[2];
                        pa += p[3];
                    }
                }
                pr *= inv_n;
                pg *= inv_n;
                pb *= inv_n;
                pa *= inv_n;

                if pa > 1e-5 {
                    let inv_a = 1.0 / pa;
                    img.set_pixel(
                        ox as u32,
                        oy as u32,
                        [
                            ((pr * inv_a).clamp(0.0, 1.0) * 255.0 + 0.5) as u8,
                            ((pg * inv_a).clamp(0.0, 1.0) * 255.0 + 0.5) as u8,
                            ((pb * inv_a).clamp(0.0, 1.0) * 255.0 + 0.5) as u8,
                            (pa.clamp(0.0, 1.0) * 255.0 + 0.5) as u8,
                        ],
                    );
                }
            }
        }
        img
    }
}

#[inline]
fn world_to_screen(p: Vec2, cfg: &RenderConfig, scale: f32) -> Vec2 {
    let hw = (cfg.width as f32 * scale) * 0.5;
    let hh = (cfg.height as f32 * scale) * 0.5;
    let z = cfg.zoom * scale;
    Vec2::new(
        hw + (p.x - cfg.camera_center.x) * z,
        hh - (p.y - cfg.camera_center.y) * z,
    )
}

#[inline]
fn edge_fn(a: Vec2, b: Vec2, p: Vec2) -> f32 {
    (b.x - a.x) * (p.y - a.y) - (b.y - a.y) * (p.x - a.x)
}

/// Pre-converted premultiplied linear-alpha atlas buffer shared read-only across render threads
/// to eliminate per-pixel u8->f32 divisions and premultiplication in the inner triangle loop.
struct PremulAtlas {
    w: u32,
    h: u32,
    wf: f32,
    hf: f32,
    max_x: f32,
    max_y: f32,
    px: Vec<[f32; 4]>,
}

impl PremulAtlas {
    fn from_image(img: &RgbaImage) -> Self {
        let mut px = Vec::with_capacity((img.width as usize) * (img.height as usize));
        let inv255 = 1.0 / 255.0;
        for c in img.data.chunks_exact(4) {
            let a = c[3] as f32 * inv255;
            let k = a * inv255;
            px.push([c[0] as f32 * k, c[1] as f32 * k, c[2] as f32 * k, a]);
        }
        Self {
            w: img.width,
            h: img.height,
            wf: img.width as f32,
            hf: img.height as f32,
            max_x: img.width.saturating_sub(1) as f32,
            max_y: img.height.saturating_sub(1) as f32,
            px,
        }
    }

    #[inline(always)]
    fn sample_bilinear(&self, u: f32, v: f32) -> [f32; 4] {
        if self.w == 0 || self.h == 0 {
            return [0.0; 4];
        }
        let fx = (u * self.wf - 0.5).clamp(0.0, self.max_x);
        let fy = (v * self.hf - 0.5).clamp(0.0, self.max_y);
        let x0 = fx as u32;
        let y0 = fy as u32;
        let x1 = (x0 + 1).min(self.w - 1);
        let y1 = (y0 + 1).min(self.h - 1);
        let tx = fx - x0 as f32;
        let ty = fy - y0 as f32;
        let itx = 1.0 - tx;
        let ity = 1.0 - ty;
        let w00 = itx * ity;
        let w10 = tx * ity;
        let w01 = itx * ty;
        let w11 = tx * ty;

        let row0 = (y0 as usize) * (self.w as usize);
        let row1 = (y1 as usize) * (self.w as usize);
        bilinear_blend4(
            self.px[row0 + x0 as usize],
            self.px[row0 + x1 as usize],
            self.px[row1 + x0 as usize],
            self.px[row1 + x1 as usize],
            [w00, w10, w01, w11],
        )
    }
}

/// Scanline even-odd rasterization of a screen-space clipping polygon into a 1-byte stencil mask.
fn rasterize_clip_mask(poly: &[Vec2], w: usize, h: usize, mask: &mut Vec<u8>) {
    mask.clear();
    mask.resize(w * h, 0);
    if poly.len() < 3 || w == 0 || h == 0 {
        return;
    }
    let mut min_y = f32::INFINITY;
    let mut max_y = f32::NEG_INFINITY;
    for &p in poly {
        min_y = min_y.min(p.y);
        max_y = max_y.max(p.y);
    }
    let y0 = (min_y.floor().max(0.0) as usize).min(h);
    let y1 = ((max_y.ceil().max(0.0) as usize) + 1).min(h);
    let mut xs: Vec<f32> = Vec::with_capacity(16);
    let n = poly.len();

    for y in y0..y1 {
        let py = y as f32 + 0.5;
        xs.clear();
        let mut j = n - 1;
        for i in 0..n {
            let a = poly[i];
            let b = poly[j];
            if (a.y > py) != (b.y > py) {
                let x_int = a.x + (py - a.y) * (b.x - a.x) / (b.y - a.y);
                xs.push(x_int);
            }
            j = i;
        }
        if xs.len() < 2 {
            continue;
        }
        crate::math::compact_sort_f32(&mut xs);
        let row = y * w;
        for pair in xs.chunks_exact(2) {
            let x_start = (pair[0].floor().max(0.0) as usize).min(w);
            let x_end = (pair[1].ceil().max(0.0) as usize).min(w);
            mask[row + x_start..row + x_end].fill(1);
        }
    }
}

/// Rasterize a single textured triangle into `fb` using incremental barycentric edge stepping,
/// incremental UV stepping, optional stencil clipping mask, premultiplied bilinear lookup,
/// and crack-free fill rule.
#[allow(clippy::too_many_arguments)]
fn rasterize_triangle(
    fb: &mut FbPremul,
    atlas_img: &PremulAtlas,
    p0: Vec2,
    p1: Vec2,
    p2: Vec2,
    uv0: Vec2,
    uv1: Vec2,
    uv2: Vec2,
    tint: Color,
    dark_tint: Option<Color>,
    mode: BlendMode,
    stencil: Option<&[u8]>,
) {
    let a = p0;
    let mut b = p1;
    let mut c = p2;
    let ta = uv0;
    let mut tb = uv1;
    let mut tc = uv2;

    let mut area = edge_fn(a, b, c);
    if area.abs() < 1e-4 {
        return;
    }
    if area < 0.0 {
        std::mem::swap(&mut b, &mut c);
        std::mem::swap(&mut tb, &mut tc);
        area = -area;
    }
    let inv_area = 1.0 / area;

    let min_x = a.x.min(b.x).min(c.x).floor().max(0.0) as usize;
    let max_x = (a.x.max(b.x).max(c.x).ceil() as isize).min(fb.w as isize - 1);
    let min_y = a.y.min(b.y).min(c.y).floor().max(0.0) as usize;
    let max_y = (a.y.max(b.y).max(c.y).ceil() as isize).min(fb.h as isize - 1);
    if max_x < min_x as isize || max_y < min_y as isize {
        return;
    }
    let max_x = max_x as usize;
    let max_y = max_y as usize;

    let eps = -1e-4 * area;

    let dx0 = b.y - c.y;
    let dy0 = c.x - b.x;
    let dx1 = c.y - a.y;
    let dy1 = a.x - c.x;
    let dx2 = a.y - b.y;
    let dy2 = b.x - a.x;

    // Precompute affine UV gradients across X and Y (hoisted out of inner pixel loop!)
    let du_dx = (ta.x * dx0 + tb.x * dx1 + tc.x * dx2) * inv_area;
    let du_dy = (ta.x * dy0 + tb.x * dy1 + tc.x * dy2) * inv_area;
    let dv_dx = (ta.y * dx0 + tb.y * dx1 + tc.y * dx2) * inv_area;
    let dv_dy = (ta.y * dy0 + tb.y * dy1 + tc.y * dy2) * inv_area;

    let tr = tint.r * tint.a;
    let tg = tint.g * tint.a;
    let tb_c = tint.b * tint.a;
    let ta_c = tint.a;
    let light_vec = [tr, tg, tb_c, ta_c];
    let dark_vec = dark_tint.and_then(|dc| {
        if dc.r > 1e-4 || dc.g > 1e-4 || dc.b > 1e-4 {
            Some([dc.r * ta_c, dc.g * ta_c, dc.b * ta_c, 0.0])
        } else {
            None
        }
    });
    let is_white_tint = dark_vec.is_none()
        && (tr - 1.0).abs() < 1e-4
        && (tg - 1.0).abs() < 1e-4
        && (tb_c - 1.0).abs() < 1e-4
        && (ta_c - 1.0).abs() < 1e-4;

    let start_p = Vec2::new(min_x as f32 + 0.5, min_y as f32 + 0.5);
    let mut row_w0 = edge_fn(b, c, start_p);
    let mut row_w1 = edge_fn(c, a, start_p);
    let mut row_w2 = edge_fn(a, b, start_p);
    let mut row_u = (ta.x * row_w0 + tb.x * row_w1 + tc.x * row_w2) * inv_area;
    let mut row_v = (ta.y * row_w0 + tb.y * row_w1 + tc.y * row_w2) * inv_area;

    // Hoist reciprocal edge X-slopes for exact scanline span clipping (zero per-pixel edge tests!)
    let span_f = (max_x - min_x) as f32;
    let inv_dx0 = if dx0.abs() > 1e-7 { 1.0 / dx0 } else { 0.0 };
    let inv_dx1 = if dx1.abs() > 1e-7 { 1.0 / dx1 } else { 0.0 };
    let inv_dx2 = if dx2.abs() > 1e-7 { 1.0 / dx2 } else { 0.0 };

    for y in min_y..=max_y {
        // Exact analytical X-span intersection of the 3 edge half-planes w_i(x) >= eps!
        let mut t_lo = 0.0f32;
        let mut t_hi = span_f;
        let mut empty = false;

        for &(w, dx, inv_dx) in &[
            (row_w0, dx0, inv_dx0),
            (row_w1, dx1, inv_dx1),
            (row_w2, dx2, inv_dx2),
        ] {
            if dx > 1e-7 {
                t_lo = t_lo.max((eps - w) * inv_dx);
            } else if dx < -1e-7 {
                t_hi = t_hi.min((eps - w) * inv_dx);
            } else if w < eps {
                empty = true;
                break;
            }
        }

        if !empty && t_lo <= t_hi {
            let lx0 = t_lo.ceil().max(0.0) as usize;
            let lx1 = (t_hi.floor() as isize).min(max_x as isize - min_x as isize);
            if lx1 >= lx0 as isize {
                let x_start = min_x + lx0;
                let x_end = min_x + lx1 as usize;
                let mut u = row_u + (lx0 as f32) * du_dx;
                let mut v = row_v + (lx0 as f32) * dv_dx;
                let row_off = y * fb.w;

                if let Some(mask) = stencil {
                    for x in x_start..=x_end {
                        if mask[row_off + x] != 0 {
                            let mut tex = atlas_img.sample_bilinear(u, v);
                            if tex[3] > 1e-5 {
                                if let Some(dv) = dark_vec {
                                    tex = tint_two_color_simd(tex, light_vec, dv);
                                } else if !is_white_tint {
                                    tex[0] *= tr;
                                    tex[1] *= tg;
                                    tex[2] *= tb_c;
                                    tex[3] *= ta_c;
                                }
                                fb.blend_pixel(x, y, tex, mode);
                            }
                        }
                        u += du_dx;
                        v += dv_dx;
                    }
                } else if is_white_tint && mode == BlendMode::Normal {
                    // Ultra-hot branchless fast path: unmasked opaque/alpha Normal sprite rendering!
                    for x in x_start..=x_end {
                        let tex = atlas_img.sample_bilinear(u, v);
                        if tex[3] > 1e-5 {
                            blend_normal_simd(&mut fb.px[row_off + x], tex);
                        }
                        u += du_dx;
                        v += dv_dx;
                    }
                } else {
                    for x in x_start..=x_end {
                        let mut tex = atlas_img.sample_bilinear(u, v);
                        if tex[3] > 1e-5 {
                            if let Some(dv) = dark_vec {
                                tex = tint_two_color_simd(tex, light_vec, dv);
                            } else if !is_white_tint {
                                tex[0] *= tr;
                                tex[1] *= tg;
                                tex[2] *= tb_c;
                                tex[3] *= ta_c;
                            }
                            fb.blend_pixel(x, y, tex, mode);
                        }
                        u += du_dx;
                        v += dv_dx;
                    }
                }
            }
        }
        row_w0 += dy0;
        row_w1 += dy1;
        row_w2 += dy2;
        row_u += du_dy;
        row_v += dv_dy;
    }
}

fn region_quad_world(r: &RegionAttachment, bone_world: Affine2D) -> [Vec2; 4] {
    let local = Affine2D::from_trs_shear(r.x, r.y, r.rotation, r.scale_x, r.scale_y, 0.0, 0.0);
    let m = bone_world * local;
    let hw = r.width * 0.5;
    let hh = r.height * 0.5;
    [
        m.transform_point(Vec2::new(-hw, hh)),  // TL
        m.transform_point(Vec2::new(hw, hh)),   // TR
        m.transform_point(Vec2::new(hw, -hh)),  // BR
        m.transform_point(Vec2::new(-hw, -hh)), // BL
    ]
}

type DebugMesh = (Vec<Vec2>, Vec<[u32; 3]>, usize);

/// Render a single posed skeleton frame to an `RgbaImage`, optionally overlaying bone/CDT diagnostics.
pub fn render_frame(
    skel: &SkeletonData,
    pose: &SkeletonPose,
    atlas: &TextureAtlas,
    cfg: &RenderConfig,
    constraints: Option<&ConstraintRig>,
    trails: Option<&[Vec<Vec2>]>,
    overlay: Option<&DebugOverlayConfig>,
) -> RgbaImage {
    let premul = PremulAtlas::from_image(&atlas.image);
    render_frame_cached(skel, pose, atlas, &premul, cfg, constraints, trails, overlay)
}

#[allow(clippy::too_many_arguments)]
fn render_frame_cached(
    skel: &SkeletonData,
    pose: &SkeletonPose,
    atlas: &TextureAtlas,
    premul: &PremulAtlas,
    cfg: &RenderConfig,
    constraints: Option<&ConstraintRig>,
    trails: Option<&[Vec<Vec2>]>,
    overlay: Option<&DebugOverlayConfig>,
) -> RgbaImage {
    let ss = cfg.ssaa.clamp(1, 4) as usize;
    let scale = ss as f32;
    let mut fb = FbPremul::new(cfg.width as usize * ss, cfg.height as usize * ss, cfg.background);

    // Optional grounded contact shadow ellipse beneath character feet
    if let Some(sh) = cfg.ground_shadow {
        let sc = world_to_screen(sh.center, cfg, scale);
        let rx = (sh.radius_x * cfg.zoom * scale).max(2.0);
        let ry = (sh.radius_y * cfg.zoom * scale).max(1.0);
        let min_x = (sc.x - rx * 1.4).floor().max(0.0) as usize;
        let max_x = ((sc.x + rx * 1.4).ceil() as usize).min(fb.w.saturating_sub(1));
        let min_y = (sc.y - ry * 1.4).floor().max(0.0) as usize;
        let max_y = ((sc.y + ry * 1.4).ceil() as usize).min(fb.h.saturating_sub(1));
        for y in min_y..=max_y {
            let dy = (y as f32 + 0.5 - sc.y) / ry;
            for x in min_x..=max_x {
                let dx = (x as f32 + 0.5 - sc.x) / rx;
                let r2 = dx * dx + dy * dy;
                if r2 < 1.96 {
                    let falloff = (-r2 * 2.1).exp() * sh.opacity.clamp(0.0, 1.0);
                    fb.blend_pixel(
                        x,
                        y,
                        [0.02 * falloff, 0.03 * falloff, 0.07 * falloff, falloff],
                        BlendMode::Normal,
                    );
                }
            }
        }
    }

    let aw = atlas.image.width;
    let ah = atlas.image.height;

    // Store deformed screen-space meshes for optional wireframe overlay
    let mut debug_meshes: Vec<DebugMesh> = Vec::new();
    let collect_mesh_debug = overlay.is_some_and(|o| o.draw_wireframe || o.draw_hull);

    // Active polygon stencil clipping mask state (Spine 4.2 / Live2D ClippingAttachment)
    let mut stencil_buf: Vec<u8> = Vec::new();
    let mut clip_end_slot: Option<String> = None;

    for &slot_idx in &pose.draw_order {
        if slot_idx >= skel.slots.len() {
            continue;
        }
        let sd = &skel.slots[slot_idx];
        let sp = &pose.slots[slot_idx];
        let end_this_slot = clip_end_slot.as_deref() == Some(sd.name.as_str());

        if sp.color.a > 1e-4
            && let Some(att_name) = sp.attachment.as_deref()
            && let Some(att) = skel.get_attachment(pose.active_skin.as_deref(), &sd.name, att_name)
        {
            let active_stencil = clip_end_slot.as_ref().map(|_| stencil_buf.as_slice());
            match att {
                Attachment::Clipping(clip) => {
                    let world_poly =
                        deform_clipping_vertices(skel, pose, &sd.name, sd.bone_index, clip);
                    let screen_poly: Vec<Vec2> = world_poly
                        .iter()
                        .map(|&p| world_to_screen(p, cfg, scale))
                        .collect();
                    rasterize_clip_mask(&screen_poly, fb.w, fb.h, &mut stencil_buf);
                    clip_end_slot = Some(clip.end_slot.clone());
                }
                Attachment::Region(r) => {
                    if let Some(region) = atlas.get_region(&r.region_name) {
                        let corners = region_quad_world(r, pose.bones[sd.bone_index].world);
                        let s: [Vec2; 4] = corners.map(|p| world_to_screen(p, cfg, scale));
                        let uvs = [
                            region.to_atlas_uv(Vec2::new(0.0, 0.0), aw, ah),
                            region.to_atlas_uv(Vec2::new(1.0, 0.0), aw, ah),
                            region.to_atlas_uv(Vec2::new(1.0, 1.0), aw, ah),
                            region.to_atlas_uv(Vec2::new(0.0, 1.0), aw, ah),
                        ];
                        let tint = sp.color.modulate(r.color);
                        rasterize_triangle(
                            &mut fb,
                            premul,
                            s[0],
                            s[1],
                            s[2],
                            uvs[0],
                            uvs[1],
                            uvs[2],
                            tint,
                            sp.dark_color,
                            sd.blend,
                            active_stencil,
                        );
                        rasterize_triangle(
                            &mut fb,
                            premul,
                            s[0],
                            s[2],
                            s[3],
                            uvs[0],
                            uvs[2],
                            uvs[3],
                            tint,
                            sp.dark_color,
                            sd.blend,
                            active_stencil,
                        );
                    }
                }
                Attachment::Mesh(m) => {
                    if let Some(region) = atlas.get_region(&m.region_name) {
                        let world_verts =
                            deform_mesh_vertices(skel, pose, &sd.name, sd.bone_index, m);
                        let screen_verts: Vec<Vec2> = world_verts
                            .iter()
                            .map(|&p| world_to_screen(p, cfg, scale))
                            .collect();
                        let atlas_uvs: Vec<Vec2> = m
                            .uvs
                            .iter()
                            .map(|&uv| region.to_atlas_uv(uv, aw, ah))
                            .collect();
                        let tint = sp.color.modulate(m.color);

                        for &[i0, i1, i2] in &m.triangles {
                            let (a, b, c) = (i0 as usize, i1 as usize, i2 as usize);
                            rasterize_triangle(
                                &mut fb,
                                premul,
                                screen_verts[a],
                                screen_verts[b],
                                screen_verts[c],
                                atlas_uvs[a],
                                atlas_uvs[b],
                                atlas_uvs[c],
                                tint,
                                sp.dark_color,
                                sd.blend,
                                active_stencil,
                            );
                        }

                        if collect_mesh_debug {
                            let screen_1x: Vec<Vec2> = world_verts
                                .iter()
                                .map(|&p| world_to_screen(p, cfg, 1.0))
                                .collect();
                            debug_meshes.push((screen_1x, m.triangles.clone(), m.hull_len));
                        }
                    }
                }
                Attachment::Path(_) | Attachment::BoundingBox(_) | Attachment::Point(_) => {}
            }
        }

        if end_this_slot {
            clip_end_slot = None;
        }
    }

    let mut out = fb.to_rgba_image_downsampled(ss);

    if let Some(ov) = overlay
        && ov.any()
    {
        draw_debug_overlays(
            &mut out,
            skel,
            pose,
            cfg,
            constraints,
            trails,
            &debug_meshes,
            ov,
        );
    }

    out
}

/// Render an entire sequence of poses across all CPU cores using `std::thread::scope`,
/// sharing one pre-converted premultiplied atlas buffer across all worker threads.
pub fn render_sequence_parallel(
    skel: &SkeletonData,
    poses: &[SkeletonPose],
    atlas: &TextureAtlas,
    cfg: &RenderConfig,
    constraints: Option<&ConstraintRig>,
    trails: Option<&[Vec<Vec2>]>,
    overlay: Option<&DebugOverlayConfig>,
) -> Vec<RgbaImage> {
    let premul = PremulAtlas::from_image(&atlas.image);
    if poses.len() <= 1 {
        return poses
            .iter()
            .map(|p| render_frame_cached(skel, p, atlas, &premul, cfg, constraints, trails, overlay))
            .collect();
    }

    let threads = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(4)
        .min(poses.len());
    let chunk_size = poses.len().div_ceil(threads);
    let mut results: Vec<Option<RgbaImage>> = (0..poses.len()).map(|_| None).collect();
    let premul_ref = &premul;

    std::thread::scope(|scope| {
        for (chunk_idx, out_chunk) in results.chunks_mut(chunk_size).enumerate() {
            let start = chunk_idx * chunk_size;
            let end = (start + out_chunk.len()).min(poses.len());
            let pose_slice = &poses[start..end];
            scope.spawn(move || {
                for (local_i, p) in pose_slice.iter().enumerate() {
                    out_chunk[local_i] = Some(render_frame_cached(
                        skel,
                        p,
                        atlas,
                        premul_ref,
                        cfg,
                        constraints,
                        trails,
                        overlay,
                    ));
                }
            });
        }
    });

    results.into_iter().flatten().collect()
}

/// Premultiplied temporal motion-blur accumulator blending multiple shutter sub-frames
/// (`frames.len() == weights.len()`) into a single crisp anti-aliased RGBA frame.
pub fn blend_motion_blur(frames: &[RgbaImage], weights: &[f32]) -> RgbaImage {
    if frames.is_empty() {
        return RgbaImage::new(1, 1);
    }
    if frames.len() == 1 {
        return frames[0].clone();
    }
    let w = frames[0].width;
    let h = frames[0].height;
    let count = (w as usize) * (h as usize);
    let w_sum: f32 = weights.iter().take(frames.len()).sum::<f32>().max(1e-6);
    let norm_w: Vec<f32> = weights.iter().take(frames.len()).map(|&x| x / w_sum).collect();

    let mut out = RgbaImage::new(w, h);
    let inv255 = 1.0 / 255.0;
    for (i, dst) in out.data.chunks_exact_mut(4).enumerate().take(count) {
        let mut pr = 0.0f32;
        let mut pg = 0.0f32;
        let mut pb = 0.0f32;
        let mut pa = 0.0f32;
        let base = i * 4;
        for (frame, &wt) in frames.iter().zip(norm_w.iter()) {
            if let Some(&[r, g, b, a_u8]) = frame.data.get(base..base + 4) {
                let a = a_u8 as f32 * inv255;
                let k = a * inv255 * wt;
                pr += r as f32 * k;
                pg += g as f32 * k;
                pb += b as f32 * k;
                pa += a * wt;
            }
        }
        if pa > 1e-5
            && let [r, g, b, a] = dst
        {
            let inv_a = 1.0 / pa;
            *r = ((pr * inv_a).clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
            *g = ((pg * inv_a).clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
            *b = ((pb * inv_a).clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
            *a = (pa.clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
        }
    }
    out
}

/// Render an animation sequence with real multi-subframe temporal shutter motion blur!
/// Bakes `num_frames * subframes` continuous physics-coupled poses, rasterizes all subframes in
/// parallel across CPU cores, and composites each shutter window with trailing exposure weights.
pub fn render_motion_blur_sequence_parallel(
    rig: &RigAsset,
    state: &AnimationState,
    atlas: &TextureAtlas,
    duration: f32,
    num_frames: usize,
    subframes: usize,
    cfg: &RenderConfig,
) -> Vec<RgbaImage> {
    let nf = num_frames.max(1);
    let sf = subframes.clamp(1, 8);
    if sf == 1 {
        let (poses, _) = rig.bake_sequence(state, duration, nf, 2, false);
        return render_sequence_parallel(
            &rig.skeleton,
            &poses,
            atlas,
            cfg,
            Some(&rig.constraints),
            None,
            None,
        );
    }

    let total = nf * sf;
    let (all_poses, _) = rig.bake_sequence(state, duration, total, 2, false);
    let all_frames = render_sequence_parallel(
        &rig.skeleton,
        &all_poses,
        atlas,
        cfg,
        Some(&rig.constraints),
        None,
        None,
    );

    let weights: Vec<f32> = (0..sf)
        .map(|i| {
            let t = (i + 1) as f32 / sf as f32;
            t * t
        })
        .collect();

    let mut out = Vec::with_capacity(nf);
    for fi in 0..nf {
        let center = fi * sf;
        let mut window: Vec<RgbaImage> = Vec::with_capacity(sf);
        for k in (0..sf).rev() {
            let idx = (center + total - k) % total;
            window.push(all_frames[idx].clone());
        }
        out.push(blend_motion_blur(&window, &weights));
    }
    out
}

// ============================================================================
// Diagnostic Vector Overlay Drawing (Anti-Aliased Lines, Bones, IK, Trails)
// ============================================================================

#[allow(clippy::too_many_arguments)]
fn draw_debug_overlays(
    img: &mut RgbaImage,
    skel: &SkeletonData,
    pose: &SkeletonPose,
    cfg: &RenderConfig,
    constraints: Option<&ConstraintRig>,
    trails: Option<&[Vec<Vec2>]>,
    meshes: &[DebugMesh],
    ov: &DebugOverlayConfig,
) {
    // 1. CDT triangle mesh wireframe & outer hull
    if ov.draw_wireframe || ov.draw_hull {
        for (verts, tris, hull_len) in meshes {
            if ov.draw_wireframe {
                for &[a, b, c] in tris {
                    let pa = verts[a as usize];
                    let pb = verts[b as usize];
                    let pc = verts[c as usize];
                    draw_line_aa(img, pa, pb, [120, 235, 255, 115]);
                    draw_line_aa(img, pb, pc, [120, 235, 255, 115]);
                    draw_line_aa(img, pc, pa, [120, 235, 255, 115]);
                }
            }
            if ov.draw_hull && *hull_len >= 3 {
                for i in 0..*hull_len {
                    let pa = verts[i];
                    let pb = verts[(i + 1) % *hull_len];
                    draw_line_aa(img, pa, pb, [50, 255, 195, 210]);
                }
            }
        }
    }

    // 2. Physics tip motion trails
    if ov.draw_physics_trails
        && let Some(trails) = trails
    {
        for trail in trails {
            if trail.len() < 2 {
                continue;
            }
            for i in 1..trail.len() {
                let a = world_to_screen(trail[i - 1], cfg, 1.0);
                let b = world_to_screen(trail[i], cfg, 1.0);
                let alpha = (60.0 + 180.0 * (i as f32 / trail.len() as f32)) as u8;
                draw_line_aa(img, a, b, [255, 110, 230, alpha]);
            }
        }
    }

    // 3. Skeleton bones (classic Spine teardrop diamond wedges + joint hubs)
    if ov.draw_bones {
        for (bi, bd) in skel.bones.iter().enumerate() {
            let origin = world_to_screen(pose.bones[bi].world_origin(), cfg, 1.0);
            if bd.length > 2.0 {
                let tip = world_to_screen(pose.bones[bi].world_tip(bd.length), cfg, 1.0);
                let dir = tip - origin;
                let len = dir.length();
                if len > 2.0 {
                    let u = dir / len;
                    let n = u.perp();
                    let shoulder = origin + u * (len * 0.22).min(9.0);
                    let half_w = (len * 0.11).clamp(2.5, 6.5);
                    let left = shoulder + n * half_w;
                    let right = shoulder - n * half_w;
                    let col = [255, 210, 60, 235];
                    draw_line_aa(img, origin, left, col);
                    draw_line_aa(img, left, tip, col);
                    draw_line_aa(img, tip, right, col);
                    draw_line_aa(img, right, origin, col);
                }
            }
            draw_circle_aa(img, origin, 3.2, [255, 95, 70, 245]);
        }
    }

    // 4. IK Target Crosshairs
    if ov.draw_ik_targets
        && let Some(rig) = constraints
    {
        for c in &rig.ik {
            let p = world_to_screen(pose.bones[c.target_bone].world_origin(), cfg, 1.0);
            draw_crosshair(img, p, 7.0, [255, 165, 30, 255]);
        }
        for c in &rig.fabrik {
            let p = world_to_screen(pose.bones[c.target_bone].world_origin(), cfg, 1.0);
            draw_crosshair(img, p, 7.0, [80, 255, 130, 255]);
        }
    }
}

#[inline]
fn blend_over_pixel(img: &mut RgbaImage, x: i32, y: i32, col: [u8; 4], cov: f32) {
    if x < 0 || y < 0 || x >= img.width as i32 || y >= img.height as i32 {
        return;
    }
    let sa = (col[3] as f32 / 255.0) * cov.clamp(0.0, 1.0);
    if sa <= 1e-4 {
        return;
    }
    let dp = img.get_pixel(x as u32, y as u32);
    let da = dp[3] as f32 / 255.0;
    let out_a = sa + da * (1.0 - sa);
    if out_a <= 1e-5 {
        return;
    }
    let mix = |sc: u8, dc: u8| -> u8 {
        let v = ((sc as f32 / 255.0) * sa + (dc as f32 / 255.0) * da * (1.0 - sa)) / out_a;
        (v.clamp(0.0, 1.0) * 255.0 + 0.5) as u8
    };
    img.set_pixel(
        x as u32,
        y as u32,
        [
            mix(col[0], dp[0]),
            mix(col[1], dp[1]),
            mix(col[2], dp[2]),
            (out_a.clamp(0.0, 1.0) * 255.0 + 0.5) as u8,
        ],
    );
}

/// Anti-aliased line drawing using exact point-to-segment distance field.
pub fn draw_line_aa(img: &mut RgbaImage, a: Vec2, b: Vec2, col: [u8; 4]) {
    let min_x = (a.x.min(b.x).floor() as i32 - 2).max(0);
    let max_x = (a.x.max(b.x).ceil() as i32 + 2).min(img.width as i32 - 1);
    let min_y = (a.y.min(b.y).floor() as i32 - 2).max(0);
    let max_y = (a.y.max(b.y).ceil() as i32 + 2).min(img.height as i32 - 1);
    let ab = b - a;
    let len_sq = ab.length_sq();

    for y in min_y..=max_y {
        for x in min_x..=max_x {
            let p = Vec2::new(x as f32 + 0.5, y as f32 + 0.5);
            let d = if len_sq < 1e-6 {
                p.distance(a)
            } else {
                let t = ((p - a).dot(ab) / len_sq).clamp(0.0, 1.0);
                p.distance(a + ab * t)
            };
            let cov = (1.15 - d).clamp(0.0, 1.0);
            if cov > 0.0 {
                blend_over_pixel(img, x, y, col, cov);
            }
        }
    }
}

pub fn draw_circle_aa(img: &mut RgbaImage, center: Vec2, radius: f32, col: [u8; 4]) {
    let r_i = (radius.ceil() as i32) + 2;
    let cx = center.x as i32;
    let cy = center.y as i32;
    for y in (cy - r_i)..=(cy + r_i) {
        for x in (cx - r_i)..=(cx + r_i) {
            let d = Vec2::new(x as f32 + 0.5, y as f32 + 0.5).distance(center);
            let cov = (radius + 0.6 - d).clamp(0.0, 1.0);
            if cov > 0.0 {
                blend_over_pixel(img, x, y, col, cov);
            }
        }
    }
}

fn draw_crosshair(img: &mut RgbaImage, p: Vec2, r: f32, col: [u8; 4]) {
    draw_line_aa(img, Vec2::new(p.x - r, p.y), Vec2::new(p.x + r, p.y), col);
    draw_line_aa(img, Vec2::new(p.x, p.y - r), Vec2::new(p.x, p.y + r), col);
    draw_circle_aa(img, p, 2.2, col);
}

// ============================================================================
// Studio Contact Sheet (Action Filmstrip) Composer + Minimal 5x7 Pixel Font
// ============================================================================

/// Compose rendered frames into a clean studio Contact Sheet PNG with title bar,
/// dark subtle checkerboard/grid backdrop, frame separators, and crisp frame labels.
pub fn compose_contact_sheet(
    frames: &[RgbaImage],
    cols: usize,
    title: &str,
    fps: f32,
) -> RgbaImage {
    if frames.is_empty() {
        return RgbaImage::new(64, 64);
    }
    let cols = cols.max(1).min(frames.len());
    let rows = frames.len().div_ceil(cols);
    let fw = frames[0].width;
    let fh = frames[0].height;
    let header_h = 38u32;
    let pad = 6u32;

    let total_w = cols as u32 * (fw + pad) + pad;
    let total_h = header_h + rows as u32 * (fh + pad) + pad;
    let mut sheet = RgbaImage::new(total_w, total_h);
    sheet.fill([18, 21, 28, 255]);

    // Header bar
    for y in 0..header_h {
        for x in 0..total_w {
            sheet.set_pixel(x, y, [26, 30, 42, 255]);
        }
    }
    draw_text_5x7(&mut sheet, 12, 12, title, 2, [235, 242, 255, 255]);

    for (idx, frame) in frames.iter().enumerate() {
        let r = (idx / cols) as u32;
        let c = (idx % cols) as u32;
        let ox = pad + c * (fw + pad);
        let oy = header_h + pad + r * (fh + pad);

        // Subtle studio dark backdrop with subtle grid/gradient inside each cell
        for y in 0..fh {
            let grad = (24.0 + 10.0 * (y as f32 / fh.max(1) as f32)) as u8;
            for x in 0..fw {
                let checker = (((x / 16) + (y / 16)) % 2) as u8 * 4;
                sheet.set_pixel(ox + x, oy + y, [grad + checker, grad + 3 + checker, grad + 10 + checker, 255]);
            }
        }

        // Composite frame over cell backdrop
        sheet.blit_over(frame, ox as i32, oy as i32);

        // Cell border
        for x in 0..fw {
            sheet.set_pixel(ox + x, oy, [55, 65, 85, 255]);
            sheet.set_pixel(ox + x, oy + fh - 1, [55, 65, 85, 255]);
        }
        for y in 0..fh {
            sheet.set_pixel(ox, oy + y, [55, 65, 85, 255]);
            sheet.set_pixel(ox + fw - 1, oy + y, [55, 65, 85, 255]);
        }

        let t_sec = idx as f32 / fps.max(1.0);
        let label = format!("F{:02} {:.2}s", idx + 1, t_sec);
        draw_text_5x7(&mut sheet, ox + 8, oy + 8, &label, 1, [195, 225, 255, 230]);
    }

    sheet
}

/// Composite a color-tinted translucent onion-skin ghost (`src`) onto `dst` (straight alpha over).
fn blit_tinted_ghost(dst: &mut RgbaImage, src: &RgbaImage, tint_rgb: [f32; 3], opacity: f32) {
    let w = dst.width.min(src.width) as usize;
    let h = dst.height.min(src.height) as usize;
    let op = opacity.clamp(0.0, 1.0);
    if w == 0 || h == 0 || op <= 1e-4 {
        return;
    }
    let dst_stride = dst.width as usize * 4;
    let src_stride = src.width as usize * 4;
    for y in 0..h {
        let drow = &mut dst.data[y * dst_stride..y * dst_stride + w * 4];
        let srow = &src.data[y * src_stride..y * src_stride + w * 4];
        for (dp, sp) in drow.chunks_exact_mut(4).zip(srow.chunks_exact(4)) {
            let sa_u8 = sp[3];
            if sa_u8 == 0 {
                continue;
            }
            let sa = (sa_u8 as f32 / 255.0) * op;
            let lum = (0.299 * sp[0] as f32 + 0.587 * sp[1] as f32 + 0.114 * sp[2] as f32) / 255.0;
            let shade = 0.35 + 0.65 * lum;
            let sr = (tint_rgb[0] * shade).clamp(0.0, 1.0);
            let sg = (tint_rgb[1] * shade).clamp(0.0, 1.0);
            let sb = (tint_rgb[2] * shade).clamp(0.0, 1.0);

            let da = dp[3] as f32 / 255.0;
            let out_a = sa + da * (1.0 - sa);
            if out_a <= 1e-6 {
                continue;
            }
            let inv = 1.0 / out_a;
            let dr = dp[0] as f32 / 255.0;
            let dg = dp[1] as f32 / 255.0;
            let db = dp[2] as f32 / 255.0;
            dp[0] = (((sr * sa + dr * da * (1.0 - sa)) * inv) * 255.0 + 0.5).clamp(0.0, 255.0) as u8;
            dp[1] = (((sg * sa + dg * da * (1.0 - sa)) * inv) * 255.0 + 0.5).clamp(0.0, 255.0) as u8;
            dp[2] = (((sb * sa + db * da * (1.0 - sa)) * inv) * 255.0 + 0.5).clamp(0.0, 255.0) as u8;
            dp[3] = (out_a * 255.0 + 0.5).clamp(0.0, 255.0) as u8;
        }
    }
}

/// Composite an animator Onion-Skin frame at index `idx`:
/// cyan-tinted previous frames (`idx - 1 .. idx - radius`) and magenta-tinted next frames
/// (`idx + 1 .. idx + radius`) layered cleanly behind the crisp current frame.
pub fn render_onion_skin_frame(
    frames: &[RgbaImage],
    idx: usize,
    radius: usize,
    looped: bool,
) -> RgbaImage {
    if frames.is_empty() {
        return RgbaImage::new(1, 1);
    }
    let n = frames.len();
    let cur_idx = idx.min(n - 1);
    let cur = &frames[cur_idx];
    let r = radius.min(3);
    if r == 0 || n <= 1 {
        return cur.clone();
    }

    let mut out = RgbaImage::new(cur.width, cur.height);
    // Past ghosts (cyan), farthest first so closer frames read stronger
    for step in (1..=r).rev() {
        let prev_idx = if looped {
            Some((cur_idx + n - (step % n)) % n)
        } else if cur_idx >= step {
            Some(cur_idx - step)
        } else {
            None
        };
        if let Some(pi) = prev_idx
            && pi != cur_idx
        {
            let opacity = (0.42 / step as f32).clamp(0.10, 0.42);
            blit_tinted_ghost(&mut out, &frames[pi], [0.12, 0.88, 1.0], opacity);
        }
    }
    // Future ghosts (magenta), farthest first
    for step in (1..=r).rev() {
        let next_idx = if looped {
            Some((cur_idx + step) % n)
        } else if cur_idx + step < n {
            Some(cur_idx + step)
        } else {
            None
        };
        if let Some(ni) = next_idx
            && ni != cur_idx
        {
            let opacity = (0.38 / step as f32).clamp(0.10, 0.38);
            blit_tinted_ghost(&mut out, &frames[ni], [1.0, 0.24, 0.78], opacity);
        }
    }
    out.blit_over(cur, 0, 0);
    out
}

/// Apply animator Onion-Skin ghosting (`radius` in `0..=3`) across an entire frame sequence.
pub fn apply_onion_skin_sequence(
    frames: &[RgbaImage],
    radius: usize,
    looped: bool,
) -> Vec<RgbaImage> {
    if radius == 0 || frames.len() <= 1 {
        return frames.to_vec();
    }
    (0..frames.len())
        .map(|i| render_onion_skin_frame(frames, i, radius, looped))
        .collect()
}

/// Compose a studio Contact Sheet with optional Onion-Skin motion-arc ghosting (`onion_skin` in `0..=3`).
pub fn export_contact_sheet_ex(
    frames: &[RgbaImage],
    cols: usize,
    title: &str,
    fps: f32,
    onion_skin: usize,
    looped: bool,
) -> RgbaImage {
    let r = onion_skin.min(3);
    if r == 0 || frames.len() <= 1 {
        return compose_contact_sheet(frames, cols, title, fps);
    }
    let ghosted = apply_onion_skin_sequence(frames, r, looped);
    let label = format!("{title} [ONION {r}]");
    compose_contact_sheet(&ghosted, cols, &label, fps)
}

/// Crisp tiny 5x7 uppercase/numeric bitmap text renderer (zero font dependencies!).
pub fn draw_text_5x7(img: &mut RgbaImage, x0: u32, y0: u32, text: &str, scale: u32, col: [u8; 4]) {
    let s = scale.max(1);
    let mut cx = x0;
    for ch in text.chars() {
        let glyph = glyph_5x7(ch.to_ascii_uppercase());
        for (row, &bits) in glyph.iter().enumerate() {
            for col_i in 0..5u32 {
                if (bits >> (4 - col_i)) & 1 != 0 {
                    for sy in 0..s {
                        for sx in 0..s {
                            blend_over_pixel(
                                img,
                                (cx + col_i * s + sx) as i32,
                                (y0 + row as u32 * s + sy) as i32,
                                col,
                                1.0,
                            );
                        }
                    }
                }
            }
        }
        cx += 6 * s;
    }
}

fn glyph_5x7(ch: char) -> [u8; 7] {
    match ch {
        '0' => [0x0E, 0x11, 0x13, 0x15, 0x19, 0x11, 0x0E],
        '1' => [0x04, 0x0C, 0x04, 0x04, 0x04, 0x04, 0x0E],
        '2' => [0x0E, 0x11, 0x01, 0x02, 0x04, 0x08, 0x1F],
        '3' => [0x1F, 0x02, 0x04, 0x02, 0x01, 0x11, 0x0E],
        '4' => [0x02, 0x06, 0x0A, 0x12, 0x1F, 0x02, 0x02],
        '5' => [0x1F, 0x10, 0x1E, 0x01, 0x01, 0x11, 0x0E],
        '6' => [0x06, 0x08, 0x10, 0x1E, 0x11, 0x11, 0x0E],
        '7' => [0x1F, 0x01, 0x02, 0x04, 0x08, 0x08, 0x08],
        '8' => [0x0E, 0x11, 0x11, 0x0E, 0x11, 0x11, 0x0E],
        '9' => [0x0E, 0x11, 0x11, 0x0F, 0x01, 0x02, 0x0C],
        'A' => [0x0E, 0x11, 0x11, 0x1F, 0x11, 0x11, 0x11],
        'B' => [0x1E, 0x11, 0x11, 0x1E, 0x11, 0x11, 0x1E],
        'C' => [0x0E, 0x11, 0x10, 0x10, 0x10, 0x11, 0x0E],
        'D' => [0x1C, 0x12, 0x11, 0x11, 0x11, 0x12, 0x1C],
        'E' => [0x1F, 0x10, 0x10, 0x1E, 0x10, 0x10, 0x1F],
        'F' => [0x1F, 0x10, 0x10, 0x1E, 0x10, 0x10, 0x10],
        'G' => [0x0E, 0x11, 0x10, 0x17, 0x11, 0x11, 0x0F],
        'H' => [0x11, 0x11, 0x11, 0x1F, 0x11, 0x11, 0x11],
        'I' => [0x0E, 0x04, 0x04, 0x04, 0x04, 0x04, 0x0E],
        'J' => [0x07, 0x02, 0x02, 0x02, 0x02, 0x12, 0x0C],
        'K' => [0x11, 0x12, 0x14, 0x18, 0x14, 0x12, 0x11],
        'L' => [0x10, 0x10, 0x10, 0x10, 0x10, 0x10, 0x1F],
        'M' => [0x11, 0x1B, 0x15, 0x15, 0x11, 0x11, 0x11],
        'N' => [0x11, 0x11, 0x19, 0x15, 0x13, 0x11, 0x11],
        'O' => [0x0E, 0x11, 0x11, 0x11, 0x11, 0x11, 0x0E],
        'P' => [0x1E, 0x11, 0x11, 0x1E, 0x10, 0x10, 0x10],
        'Q' => [0x0E, 0x11, 0x11, 0x11, 0x15, 0x12, 0x0D],
        'R' => [0x1E, 0x11, 0x11, 0x1E, 0x14, 0x12, 0x11],
        'S' => [0x0F, 0x10, 0x10, 0x0E, 0x01, 0x01, 0x1E],
        'T' => [0x1F, 0x04, 0x04, 0x04, 0x04, 0x04, 0x04],
        'U' => [0x11, 0x11, 0x11, 0x11, 0x11, 0x11, 0x0E],
        'V' => [0x11, 0x11, 0x11, 0x11, 0x11, 0x0A, 0x04],
        'W' => [0x11, 0x11, 0x11, 0x15, 0x15, 0x1B, 0x11],
        'X' => [0x11, 0x11, 0x0A, 0x04, 0x0A, 0x11, 0x11],
        'Y' => [0x11, 0x11, 0x0A, 0x04, 0x04, 0x04, 0x04],
        'Z' => [0x1F, 0x01, 0x02, 0x04, 0x08, 0x10, 0x1F],
        '.' => [0x00, 0x00, 0x00, 0x00, 0x00, 0x0C, 0x0C],
        ':' => [0x00, 0x0C, 0x0C, 0x00, 0x0C, 0x0C, 0x00],
        '-' => [0x00, 0x00, 0x00, 0x1F, 0x00, 0x00, 0x00],
        '+' => [0x00, 0x04, 0x04, 0x1F, 0x04, 0x04, 0x00],
        '/' => [0x01, 0x02, 0x02, 0x04, 0x08, 0x08, 0x10],
        '|' => [0x04, 0x04, 0x04, 0x04, 0x04, 0x04, 0x04],
        '(' => [0x02, 0x04, 0x08, 0x08, 0x08, 0x04, 0x02],
        ')' => [0x08, 0x04, 0x02, 0x02, 0x02, 0x04, 0x08],
        '_' => [0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x1F],
        _ => [0x00; 7],
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::atlas::pack_atlas;
    use crate::image::LayerImage;
    use crate::skeleton::{BoneData, SlotData};

    #[test]
    fn parallel_renderer_and_contact_sheet_produce_visible_pixels() {
        let mut tex = RgbaImage::new(40, 40);
        tex.fill([240, 90, 60, 255]);
        let layers = vec![LayerImage {
            name: "box".into(),
            offset_x: 0,
            offset_y: 0,
            opacity: 1.0,
            visible: true,
            image: tex,
        }];
        let atlas = pack_atlas("test.png", &layers, 2, false, false).unwrap();

        let mut skel = SkeletonData::new("box_rig");
        let root = skel.add_bone(BoneData::new("root", None).with_length(30.0));
        skel.add_slot(SlotData::new("box", root));
        skel.default_skin.insert(
            "box",
            Attachment::Region(RegionAttachment {
                name: "box".into(),
                region_name: "box".into(),
                x: 0.0,
                y: 0.0,
                rotation: 0.0,
                scale_x: 1.0,
                scale_y: 1.0,
                width: 40.0,
                height: 40.0,
                color: Color::WHITE,
            }),
        );
        skel.compute_bind_poses();

        let mut poses = Vec::new();
        for i in 0..8 {
            let mut p = SkeletonPose::from_data(&skel);
            p.bones[root].rotation = i as f32 * 15.0;
            p.update_world_transforms(&skel);
            poses.push(p);
        }

        let cfg = RenderConfig {
            width: 96,
            height: 96,
            ssaa: 2,
            ..Default::default()
        };
        let frames = render_sequence_parallel(
            &skel,
            &poses,
            &atlas,
            &cfg,
            None,
            None,
            Some(&DebugOverlayConfig::all()),
        );
        assert_eq!(frames.len(), 8);
        // Center pixel of frame 0 should be solid red-orange
        let center = frames[0].get_pixel(48, 48);
        assert!(center[0] > 180 && center[3] == 255, "center={center:?}");

        let sheet = compose_contact_sheet(&frames, 4, "TEST SHEET", 60.0);
        assert!(sheet.width > 380 && sheet.height > 200);

        // Verify ground shadow & motion blur blending
        let cfg_sh = RenderConfig {
            ground_shadow: Some(GroundShadow {
                center: Vec2::new(0.0, -30.0),
                radius_x: 24.0,
                radius_y: 8.0,
                opacity: 0.55,
            }),
            ..cfg
        };
        let sh_f = render_frame(&skel, &poses[0], &atlas, &cfg_sh, None, None, None);
        // Shadow center at world (0, -30) -> screen (48, 78) must have soft alpha > 80
        let sh_px = sh_f.get_pixel(48, 78);
        assert!(sh_px[3] > 80 && sh_px[3] < 200, "shadow px={sh_px:?}");

        let blurred = blend_motion_blur(&frames[0..3], &[0.2, 0.3, 0.5]);
        assert_eq!((blurred.width, blurred.height), (96, 96));
        assert!(blurred.get_pixel(48, 48)[3] > 200);
    }

    #[test]
    fn clipping_mask_clips_interior_and_releases_after_end_slot() {
        use crate::atlas::pack_atlas;
        use crate::image::LayerImage;
        use crate::skeleton::{BoneData, ClippingAttachment, SlotData};

        let mut tex = RgbaImage::new(32, 32);
        tex.fill([40, 180, 255, 255]);
        let layer = LayerImage {
            name: "blue".into(),
            offset_x: 0,
            offset_y: 0,
            opacity: 1.0,
            visible: true,
            image: tex,
        };
        let atlas = pack_atlas("clip_atlas", &[layer], 2, false, false).unwrap();

        let mut skel = SkeletonData::new("clip_test");
        let root = skel.add_bone(BoneData::new("root", None));
        let mut s_mask = SlotData::new("mask", root);
        s_mask.attachment = Some("mask".into());
        skel.add_slot(s_mask);
        let mut s_clipped = SlotData::new("iris", root);
        s_clipped.attachment = Some("iris".into());
        skel.add_slot(s_clipped);
        let mut s_unclipped = SlotData::new("badge", root);
        s_unclipped.attachment = Some("badge".into());
        skel.add_slot(s_unclipped);

        // Clipping square [-10, 10] x [-10, 10] ending at slot "iris"
        skel.default_skin.insert(
            "mask",
            Attachment::Clipping(ClippingAttachment {
                name: "mask".into(),
                end_slot: "iris".into(),
                vertices: vec![
                    Vec2::new(-10.0, -10.0),
                    Vec2::new(10.0, -10.0),
                    Vec2::new(10.0, 10.0),
                    Vec2::new(-10.0, 10.0),
                ],
                weights: Vec::new(),
                blendshapes: Vec::new(),
            }),
        );
        // Large iris 60x60 centered at (0, 0) — must be clipped outside [-10, 10]
        skel.default_skin.insert(
            "iris",
            Attachment::Region(RegionAttachment {
                name: "iris".into(),
                region_name: "blue".into(),
                x: 0.0,
                y: 0.0,
                rotation: 0.0,
                scale_x: 1.0,
                scale_y: 1.0,
                width: 60.0,
                height: 60.0,
                color: Color::WHITE,
            }),
        );
        // Unclipped badge at (+25, 0) drawn AFTER end_slot — must render visibly!
        skel.default_skin.insert(
            "badge",
            Attachment::Region(RegionAttachment {
                name: "badge".into(),
                region_name: "blue".into(),
                x: 25.0,
                y: 0.0,
                rotation: 0.0,
                scale_x: 1.0,
                scale_y: 1.0,
                width: 10.0,
                height: 10.0,
                color: Color::WHITE,
            }),
        );
        skel.compute_bind_poses();

        let mut pose = SkeletonPose::from_data(&skel);
        pose.update_world_transforms(&skel);
        let cfg = RenderConfig {
            width: 80,
            height: 80,
            ssaa: 1,
            ..Default::default()
        };
        let img = render_frame(&skel, &pose, &atlas, &cfg, None, None, None);
        // Inside mask (world 0,0 -> screen 40,40): solid blue
        assert_eq!(img.get_pixel(40, 40)[3], 255);
        // Outside mask but inside 60x60 iris (world -20,0 -> screen 20,40): clipped to transparent!
        assert_eq!(img.get_pixel(20, 40)[3], 0);
        // After end_slot at badge (world +25,0 -> screen 65,40): unclipped and visible!
        assert_eq!(img.get_pixel(65, 40)[3], 255);
    }

    #[test]
    fn simd_kernels_match_scalar_reference_within_1e5() {
        let mut seed = 0x1234_5678u64;
        let mut next_f = || -> f32 {
            seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
            ((seed >> 33) as f32) / ((1u64 << 31) as f32)
        };

        for _ in 0..64 {
            let p00 = [next_f(), next_f(), next_f(), next_f()];
            let p10 = [next_f(), next_f(), next_f(), next_f()];
            let p01 = [next_f(), next_f(), next_f(), next_f()];
            let p11 = [next_f(), next_f(), next_f(), next_f()];
            let tx = next_f();
            let ty = next_f();
            let w = [(1.0 - tx) * (1.0 - ty), tx * (1.0 - ty), (1.0 - tx) * ty, tx * ty];

            let b_simd = bilinear_blend4(p00, p10, p01, p11, w);
            let b_ref = bilinear_blend4_scalar(p00, p10, p01, p11, w);
            for i in 0..4 {
                assert!((b_simd[i] - b_ref[i]).abs() < 1e-5, "bilinear mismatch lane {i}");
            }

            let mut dst_simd = p00;
            let mut dst_ref = p00;
            blend_normal_simd(&mut dst_simd, p10);
            blend_normal_scalar(&mut dst_ref, p10);
            for i in 0..4 {
                assert!((dst_simd[i] - dst_ref[i]).abs() < 1e-5, "blend_normal mismatch lane {i}");
            }

            // Premultiplied valid inputs for all 5 blend modes
            let da = next_f();
            let sa = next_f();
            let d_pm = [next_f() * da, next_f() * da, next_f() * da, da];
            let s_pm = [next_f() * sa, next_f() * sa, next_f() * sa, sa];
            for (name, f_simd, f_ref) in [
                ("additive", blend_additive_simd as fn(&mut [f32; 4], [f32; 4]), blend_additive_scalar as fn(&mut [f32; 4], [f32; 4])),
                ("multiply", blend_multiply_simd, blend_multiply_scalar),
                ("screen", blend_screen_simd, blend_screen_scalar),
                ("overlay", blend_overlay_simd, blend_overlay_scalar),
            ] {
                let mut o_simd = d_pm;
                let mut o_ref = d_pm;
                f_simd(&mut o_simd, s_pm);
                f_ref(&mut o_ref, s_pm);
                for i in 0..4 {
                    assert!(
                        (o_simd[i] - o_ref[i]).abs() < 1e-5,
                        "blend_{name} mismatch lane {i}: {} vs {}",
                        o_simd[i],
                        o_ref[i]
                    );
                }
            }

            let a_simd = avg4_simd(p00, p10, p01, p11);
            let a_ref = avg4_scalar(p00, p10, p01, p11);
            for i in 0..4 {
                assert!((a_simd[i] - a_ref[i]).abs() < 1e-5, "avg4 mismatch lane {i}");
            }

            let tex_a = next_f();
            let tex = [next_f() * tex_a, next_f() * tex_a, next_f() * tex_a, tex_a];
            let light = [next_f(), next_f(), next_f(), next_f()];
            let dark = [next_f(), next_f(), next_f(), 0.0];
            let tc_simd = tint_two_color_simd(tex, light, dark);
            let tc_ref = tint_two_color_scalar(tex, light, dark);
            for i in 0..4 {
                assert!((tc_simd[i] - tc_ref[i]).abs() < 1e-5, "two_color mismatch lane {i}");
            }
        }
    }

    #[test]
    fn two_color_tint_and_named_skin_rendering() {
        use crate::skeleton::Skin;

        let mut black_tex = RgbaImage::new(24, 24);
        black_tex.fill([0, 0, 0, 255]);
        let mut white_tex = RgbaImage::new(24, 24);
        white_tex.fill([255, 255, 255, 255]);

        let layers = vec![
            LayerImage {
                name: "dark_base".into(),
                offset_x: 0,
                offset_y: 0,
                opacity: 1.0,
                visible: true,
                image: black_tex,
            },
            LayerImage {
                name: "gold_alt".into(),
                offset_x: 0,
                offset_y: 0,
                opacity: 1.0,
                visible: true,
                image: white_tex,
            },
        ];
        let atlas = pack_atlas("tint_skin.png", &layers, 2, false, false).unwrap();

        let mut skel = SkeletonData::new("tint_rig");
        let root = skel.add_bone(BoneData::new("root", None));
        let mut slot = SlotData::new("armor", root);
        slot.color = Color::from_rgba8(40, 120, 255, 255); // light tint = blue
        slot.dark_color = Some(Color::from_rgba8(240, 50, 20, 255)); // dark tint = red-orange
        skel.add_slot(slot);
        skel.default_skin.insert(
            "armor",
            Attachment::Region(RegionAttachment {
                name: "armor".into(),
                region_name: "dark_base".into(),
                x: 0.0,
                y: 0.0,
                rotation: 0.0,
                scale_x: 1.0,
                scale_y: 1.0,
                width: 24.0,
                height: 24.0,
                color: Color::WHITE,
            }),
        );
        let mut alt_skin = Skin::new("gold_armor");
        alt_skin.insert(
            "armor",
            Attachment::Region(RegionAttachment {
                name: "armor".into(),
                region_name: "gold_alt".into(),
                x: 0.0,
                y: 0.0,
                rotation: 0.0,
                scale_x: 1.0,
                scale_y: 1.0,
                width: 24.0,
                height: 24.0,
                color: Color::WHITE,
            }),
        );
        skel.add_skin(alt_skin);
        skel.compute_bind_poses();

        let cfg = RenderConfig {
            width: 48,
            height: 48,
            ssaa: 1,
            ..Default::default()
        };

        // 1. Default skin uses black texture -> dark_color (red-orange) dominates!
        let mut pose = SkeletonPose::from_data(&skel);
        pose.update_world_transforms(&skel);
        let img_default = render_frame(&skel, &pose, &atlas, &cfg, None, None, None);
        let px_def = img_default.get_pixel(24, 24);
        assert!(
            px_def[0] > 220 && px_def[2] < 40 && px_def[3] == 255,
            "black texture with dark tint should map to red-orange, got {px_def:?}"
        );

        // 2. Named skin "gold_armor" swaps to white texture -> light color (blue) dominates!
        pose.set_skin(Some("gold_armor"));
        let img_alt = render_frame(&skel, &pose, &atlas, &cfg, None, None, None);
        let px_alt = img_alt.get_pixel(24, 24);
        assert!(
            px_alt[2] > 220 && px_alt[0] < 60 && px_alt[3] == 255,
            "white texture on named skin should map to light blue tint, got {px_alt:?}"
        );
    }

    #[test]
    fn blend_modes_multiply_screen_overlay_additive_exact_math() {
        // Exact analytical W3C premultiplied color checks on opaque & semi-transparent inputs
        // 1. Multiply: (0.5, 0.8, 0.25, 1.0) over (0.4, 0.5, 0.8, 1.0) -> (0.2, 0.4, 0.2, 1.0)
        let mut d = [0.4, 0.5, 0.8, 1.0];
        blend_multiply_simd(&mut d, [0.5, 0.8, 0.25, 1.0]);
        assert!((d[0] - 0.2).abs() < 1e-5 && (d[1] - 0.4).abs() < 1e-5 && (d[2] - 0.2).abs() < 1e-5);

        // 2. Screen: (0.5, 0.25, 0.0, 1.0) over (0.5, 0.5, 0.4, 1.0) -> (0.75, 0.625, 0.4, 1.0)
        let mut d = [0.5, 0.5, 0.4, 1.0];
        blend_screen_simd(&mut d, [0.5, 0.25, 0.0, 1.0]);
        assert!((d[0] - 0.75).abs() < 1e-5 && (d[1] - 0.625).abs() < 1e-5 && (d[2] - 0.4).abs() < 1e-5);

        // 3. Overlay: dark backdrop d=0.25 (2*0.25*0.6=0.30) & light backdrop d=0.75 (1-2*0.25*0.4=0.80)
        let mut d = [0.25, 0.75, 0.5, 1.0];
        blend_overlay_simd(&mut d, [0.6, 0.6, 0.6, 1.0]);
        assert!((d[0] - 0.30).abs() < 1e-5, "overlay dark branch: {}", d[0]);
        assert!((d[1] - 0.80).abs() < 1e-5, "overlay light branch: {}", d[1]);
        assert!((d[2] - 0.60).abs() < 1e-5, "overlay midpoint: {}", d[2]);

        // 4. Additive: (0.6, 0.5, 0.2, 0.5) over (0.5, 0.3, 0.1, 1.0) -> (1.0, 0.8, 0.3, 1.0)
        let mut d = [0.5, 0.3, 0.1, 1.0];
        blend_additive_simd(&mut d, [0.6, 0.5, 0.2, 0.5]);
        assert!((d[0] - 1.0).abs() < 1e-5 && (d[1] - 0.8).abs() < 1e-5 && (d[2] - 0.3).abs() < 1e-5);
    }

    #[test]
    fn onion_skin_composites_cyan_prev_and_magenta_next_ghosts_behind_current() {
        // 3 frames: a white 8x8 square moving left -> center -> right
        let make_frame = |x0: u32| {
            let mut img = RgbaImage::new(48, 24);
            for y in 8..16 {
                for x in x0..(x0 + 8) {
                    img.set_pixel(x, y, [245, 245, 245, 255]);
                }
            }
            img
        };
        let frames = vec![make_frame(4), make_frame(20), make_frame(36)];
        let mid = render_onion_skin_frame(&frames, 1, 1, false);

        // Previous ghost at x=8 -> cyan-dominant (B & G >> R), translucent
        let prev_px = mid.get_pixel(8, 12);
        assert!(
            prev_px[3] > 60 && prev_px[3] < 160 && prev_px[2] > prev_px[0] + 80 && prev_px[1] > prev_px[0] + 60,
            "prev ghost must be translucent cyan, got {prev_px:?}"
        );
        // Current frame at x=24 -> crisp opaque white on top
        let cur_px = mid.get_pixel(24, 12);
        assert_eq!(cur_px, [245, 245, 245, 255]);
        // Next ghost at x=40 -> magenta-dominant (R & B >> G), translucent
        let next_px = mid.get_pixel(40, 12);
        assert!(
            next_px[3] > 60 && next_px[3] < 160 && next_px[0] > next_px[1] + 80 && next_px[2] > next_px[1] + 50,
            "next ghost must be translucent magenta, got {next_px:?}"
        );

        // Contact sheet ex with onion_skin=2 preserves exact sheet dimensions
        let seq = apply_onion_skin_sequence(&frames, 2, true);
        assert_eq!(seq.len(), 3);
        let sheet = export_contact_sheet_ex(&frames, 3, "ARC", 24.0, 2, true);
        assert!(sheet.width > 140 && sheet.height > 60);
    }
}
